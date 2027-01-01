//! What the deletion of an account leaves to do in the library here (M35 「注销账号」),
//! and an import from 0.1 beside a local library that has books of the author's (M10).
//!
//! The moment an account is gone its library is the local one, in one write of
//! `libraries.json` (`dr_account::LibraryRegistry::close_account`); nothing here is
//! needed for the author to have their books. What remains is written down there as
//! `Settling` and done in the background, while that library is open:
//!
//! 1. it forgets the service it synced with (`dr_sync::forget_account`);
//! 2. the books of the local library there was before come in, one after another
//!    (`dr_export::book_file::copy_book`), with the project templates, modules and
//!    skills it had. A built-in sample nobody wrote in stays behind. An import's
//!    library begins with this one alone.
//!
//! A book comes in under its own ids, and with it what this device alone keeps beside it:
//! its Markdown folder, the conversations' names and images, the history points. Where one
//! of its ids is taken, all of them are new and the rest stays behind.
//!
//! Each book is noted before its first byte is written and again once it is in, so the
//! App may stop anywhere: the next start finds the book whole, or removes what there is
//! of it and copies it again. Nothing is ever taken out of the earlier library, and its
//! folder stays. A book that cannot be copied keeps its place in the notes and is tried
//! again at the next start; the author is told where it is.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dr_account::{LibraryRegistry, MoveIn, Moving, Settling, library_dir};
use dr_export::book_file;
use dr_i18n::keys;
use dr_model::id::BookId;
use dr_shell::notifications::{NoticeAction, Notifications, Source};
use dr_shell::strings::tf;
use dr_shell::t;
use dr_store::{Library, Origin, StoreError};
use dr_sync::SyncRuntime;
use futures::FutureExt as _;
use futures::future::{BoxFuture, Shared};
use gpui::{App, BorrowAppContext as _, Global};

/// [`settle`] at work in the open library, and how far it got in this launch.
#[derive(Default)]
struct Job {
    running: Option<(Arc<AtomicBool>, Shared<BoxFuture<'static, ()>>)>,
    /// What was still to do when it last ended: not tried again before the next start.
    left: Option<Settling>,
    told: BTreeSet<PathBuf>,
}

impl Global for Job {}

/// Call once at the start: the library is let go of when it is swapped, and at quitting.
pub(crate) fn init(cx: &mut App) {
    cx.set_global(Job::default());
    dr_shell::release::before_release(cx, |cx| {
        let running = cx.global_mut::<Job>().running.take();
        let job = running.map(|(stop, job)| {
            stop.store(true, Ordering::Relaxed);
            job
        });
        async move {
            if let Some(job) = job {
                job.await;
            }
            Ok(())
        }
        .boxed_local()
    });
}

/// Starts on what is left to do, if anything is, in the open library. `runtime` was told
/// just now to have nothing to do with it.
pub(crate) fn begin(runtime: &Arc<SyncRuntime>, cx: &mut App) {
    let Some((data, library)) = cx
        .try_global::<dr_view_account::Service>()
        .map(|service| service.inner.data_dir().to_path_buf())
        .zip(
            cx.try_global::<dr_shell::Services>()
                .and_then(|services| services.library.as_ref())
                .map(|ws| ws.library().clone()),
        )
    else {
        return;
    };
    let settling = LibraryRegistry::load_or_init(&data).map(|r| r.settling);
    let job = cx.default_global::<Job>();
    if job.running.is_some()
        || settling.is_err()
        || settling.is_ok_and(|s| s.is_done() || job.left.as_ref() == Some(&s))
    {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (runtime, stopped) = (Arc::clone(runtime), Arc::clone(&stop));
    let (tx, rx) = futures::channel::oneshot::channel();
    let work = cx.background_executor().spawn(async move {
        // Answers once the runtime has done what it was told before: let the library go.
        runtime.pause_for_release();
        let settled = if runtime.snapshot().attached {
            Err("sync has not let the library go".into())
        } else {
            settle(&data, &library, &stopped)
        };
        drop(library);
        let left = LibraryRegistry::load_or_init(&data).map(|r| r.settling);
        let _ = tx.send((settled, left));
    });
    cx.global_mut::<Job>().running = Some((Arc::clone(&stop), work.boxed().shared()));
    cx.spawn(async move |cx| {
        let Ok((settled, left)) = rx.await else {
            return;
        };
        cx.update(|cx| ended(settled, left, &stop, cx));
    })
    .detach();
}

fn ended(
    settled: Result<Settled, String>,
    left: Result<Settling, String>,
    stop: &AtomicBool,
    cx: &mut App,
) {
    // Stopped by a release, which has taken it: the library open after it begins again.
    if stop.load(Ordering::Relaxed) {
        return;
    }
    cx.update_global::<Job, _>(|job, _| {
        job.running = None;
        job.left = left.ok();
    });
    let settled = settled.unwrap_or_else(|error| {
        log::error!("the deleted account's library was not settled: {error}");
        Settled::default()
    });
    for from in settled.left {
        if cx.global_mut::<Job>().told.insert(from.clone()) {
            let path = from.display().to_string();
            let text = tf(cx, keys::auth::deletion::LEFT_BEHIND, &[("path", &path)]);
            // A phone's own folder cannot be opened.
            if dr_ui::touch::is_phone(cx) {
                Notifications::post(Source::Import, text, cx);
                continue;
            }
            let open = NoticeAction {
                label: t(cx, keys::settings::sync::projection::REVEAL),
                run: Rc::new(move |_, _, cx| cx.open_with_system(&from)),
            };
            Notifications::post_with(Source::Import, text, open, cx);
        }
    }
}

/// How [`settle`] ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// Libraries with books that did not come in.
    pub left: Vec<PathBuf>,
}

/// Does what is left to do in `library`, the open local library of the data folder
/// `data`, until it is done or `stop` is set. Runs on a background thread. No sync may be
/// at work on `library`.
pub(crate) fn settle(data: &Path, library: &Library, stop: &AtomicBool) -> Result<Settled, String> {
    let root = &library.paths().root;
    let mut settled = Settled::default();
    let registry = LibraryRegistry::load_or_init(data)?;
    if !registry.is_active_local() || registry.local_library_dir(data) != *root {
        return Ok(settled);
    }
    for path in &registry.settling.forget {
        // Another library named here was the local one for a while and only gives its
        // books away.
        if library_dir(data, path) == *root {
            dr_sync::forget_account(library).map_err(|e| e.to_string())?;
        }
        LibraryRegistry::update(data, |r| r.settling.forget.retain(|p| p != path))?;
    }
    for coming in registry.settling.move_in {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let from = library_dir(data, &coming.path);
        let moved = if from == *root || !from.join("library.sqlite").is_file() {
            Ok(Moved::All)
        } else {
            move_in(data, &from, &coming, library, stop)
        };
        match moved {
            Ok(Moved::All) => LibraryRegistry::update(data, |r| {
                r.settling.move_in.retain(|m| m.path != coming.path);
            })?,
            Ok(Moved::Stopped) => {}
            Ok(Moved::Some) => settled.left.push(from),
            Err(error) => {
                log::error!("the earlier local library's books did not come in: {error}");
                settled.left.push(from);
            }
        }
    }
    Ok(settled)
}

enum Moved {
    All,
    /// Some could not be brought in.
    Some,
    Stopped,
}

/// Brings the books of the library in `from` into `to`, those `coming` does not say are
/// in already.
fn move_in(
    data: &Path,
    from: &Path,
    coming: &MoveIn,
    to: &Library,
    stop: &AtomicBool,
) -> Result<Moved, String> {
    let note = |change: &dyn Fn(&mut MoveIn)| {
        LibraryRegistry::update(data, |r| {
            if let Some(m) = r
                .settling
                .move_in
                .iter_mut()
                .find(|m| m.path == coming.path)
            {
                change(m);
            }
        })
    };
    let mut done: BTreeSet<String> = coming.done.iter().cloned().collect();
    if let Some(doing) = &coming.doing {
        let into = BookId::parse(&doing.into).map_err(|e| e.to_string())?;
        if book_file::settle_copy(to, &into).map_err(|e| e.to_string())? {
            done.insert(doing.book.clone());
        } else {
            note(&|m| m.doing = None)?;
        }
    }
    let options = crate::library::options(data, &to.options().app_version);
    let earlier = Library::open(from, options).map_err(|e| e.to_string())?;
    if let Some(doing) = coming.doing.as_ref().filter(|d| done.contains(&d.book)) {
        carry_images(&earlier, to, &doing.into);
        note(&|m| {
            m.doing = None;
            m.done.push(doing.book.clone());
        })?;
    }
    let mut all = match bring_shared(&earlier, to) {
        Ok(()) => true,
        Err(error) => {
            log::error!("the earlier library's templates did not come in: {error}");
            false
        }
    };
    let mut untouched = None;
    // The author's own books first: telling whether a sample was written in takes a while.
    let mut books = books_of(&earlier).map_err(|e| e.to_string())?;
    books.sort_by_key(|book| dr_samples::is_sample(book));
    for book in books {
        if done.contains(&book) {
            continue;
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(Moved::Stopped);
        }
        if dr_samples::is_sample(&book)
            && untouched
                .get_or_insert_with(|| {
                    dr_samples::untouched(&earlier).unwrap_or_else(|error| {
                        log::warn!("the built-in samples count as the author's: {error}");
                        Vec::new()
                    })
                })
                .contains(&book)
        {
            continue;
        }
        // Its own id where nothing else has it, or had it.
        let taken = to
            .doc_info(&format!("book:{book}"))
            .map_err(|e| e.to_string())?
            .is_some()
            || to.book_purged(&book).map_err(|e| e.to_string())?;
        let into = BookId::parse(&book)
            .ok()
            .filter(|_| !taken)
            .unwrap_or_else(BookId::new_v7);
        note(&|m| {
            m.doing = Some(Moving {
                book: book.clone(),
                into: into.to_string(),
            });
        })?;
        match book_file::copy_book(&earlier, &book, to, &into, &|_| {}) {
            Ok(_) => {
                carry_images(&earlier, to, into.as_str());
                note(&|m| {
                    m.doing = None;
                    m.done.push(book.clone());
                })?;
            }
            Err(error) => {
                log::error!("a book of the earlier local library did not come in: {error}");
                all = false;
                // It could not even be taken out again: the note stays, and the next
                // start does it before anything else.
                if matches!(error, book_file::BookFileError::Rollback { .. }) {
                    return Ok(Moved::Some);
                }
                note(&|m| m.doing = None)?;
            }
        }
    }
    Ok(if all { Moved::All } else { Moved::Some })
}

fn carry_images(from: &Library, to: &Library, book: &str) {
    match dr_agent::images::carry(from, to, book) {
        Ok(0) => {}
        Ok(left) => log::warn!("{left} images of a book's conversations did not come in"),
        Err(error) => log::warn!("the images of a book's conversations did not come in: {error}"),
    }
}

/// The books on the shelf of `library` and in its Recently Deleted: not a project
/// template's working copy, nor a book of an earlier format, which no build shows.
fn books_of(library: &Library) -> dr_store::Result<Vec<String>> {
    let copies: BTreeSet<String> = library
        .local_books()?
        .into_iter()
        .map(|copy| copy.book_id)
        .collect();
    let mut books = Vec::new();
    for doc in library.docs(None, Some("book"))? {
        let Some(book) = doc.doc_id.strip_prefix("book:") else {
            continue;
        };
        let earlier_format = library
            .load_copy(&doc.doc_id)
            .is_ok_and(|raw| !dr_doc::v3::is_book_doc(&raw));
        if !copies.contains(book) && !earlier_format {
            books.push(book.to_owned());
        }
    }
    Ok(books)
}

/// Brings in what belongs to no book: the author's project templates, modules and
/// skills. They keep their ids, so bringing them in again adds nothing.
fn bring_shared(from: &Library, to: &Library) -> Result<(), String> {
    for doc in from.docs(None, None).map_err(|e| e.to_string())? {
        if doc.book_id.is_some() || doc.kind == "book" {
            continue;
        }
        let updates = from
            .load_copy(&doc.doc_id)
            .map_err(|e| e.to_string())?
            .export(loro::ExportMode::all_updates())
            .map_err(|e| e.to_string())?;
        match to.receive(&doc, vec![updates], Origin::Import) {
            // The author deleted it here for good, or the id is something else's.
            Ok(_) | Err(StoreError::Purged(_) | StoreError::OtherDocument(_)) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
