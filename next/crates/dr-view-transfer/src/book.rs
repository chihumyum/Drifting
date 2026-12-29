//! `.driftingproject` from the bookshelf (docs/book-transfer.md's 「What the
//! author sees」): the card's export icon asks where to save
//! `<book name>.driftingproject` and writes it; 「导入书（.driftingproject）」 asks
//! for a file and imports it as a new book while 「正在导入」 shows how
//! far it is. A failure names the reason and leaves the library as it was.

use std::path::{Path, PathBuf};

use dr_export::book_file::{self, BookFileError};
use dr_i18n::{Key, keys};
use dr_shell::sync::format_storage_bytes;
use dr_store::StoreError;
use dr_ui::files::{Chosen, Destination};
use dr_workspace::Workspace;
use futures::StreamExt as _;
use gpui::{App, Entity, PathPromptOptions, SharedString};

use crate::backup::{book_names, few, names_of};
use crate::dialog::{State, TransferDialog};

use keys::all_projects::transfer as project;
use keys::project_picker::book_transfer as reason;

/// Where the save panel starts: the author's home folder.
pub(crate) fn start_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// What the import dialog says for `e` (the 0.1 reasons, and 0.1's own
/// files). A 0.1 book file (`.driftingbook`: a CBOR map holding a 0.1 sync
/// package with its Yjs state) stays refused (2026-12-17): this client
/// reads no Yjs. Its sentence sends the author to 0.1's whole-library
/// backup, which 「选择备份…」 takes ([`crate::backup`]).
pub fn import_reason(e: &BookFileError) -> Key {
    match e {
        BookFileError::NotABook => project::NOT_PROJECT,
        BookFileError::Legacy => reason::LEGACY,
        BookFileError::Newer => project::NEWER,
        BookFileError::Older => reason::OLDER,
        BookFileError::TooLarge => project::TOO_LARGE,
        BookFileError::Damaged(_) => reason::INVALID,
        BookFileError::Store(StoreError::QuotaExceeded { .. }) => project::NO_ROOM,
        _ => project::IMPORT_FAILED,
    }
}

/// What the export dialog says for `e`.
pub fn export_reason(e: &BookFileError) -> Key {
    match e {
        BookFileError::Changing => project::EXPORT_CHANGING,
        _ => project::EXPORT_FAILED,
    }
}

/// 「导入书（.driftingproject）」: the file panel, then [`import_path`].
pub fn import(cx: &mut App) {
    dr_shell::workspace::with_workspace(cx, |ws, _, cx| {
        let Some(lib) = ws.library.clone() else {
            return;
        };
        let paths = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(dr_shell::t(cx, keys::all_projects::IMPORT_FILE)),
            },
            &[book_file::EXTENSION, book_file::LEGACY_EXTENSION],
            cx,
        );
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = paths.await {
                cx.update(|cx| {
                    import_path(lib, path, cx);
                });
            }
        })
        .detach();
    });
}

/// Imports the book at `path` into `lib` as a new book, showing how far it
/// is; the dialog goes when the book is in (the bookshelf reads again as it
/// lands) or says why it is not.
pub fn import_path(
    lib: Workspace,
    path: impl Into<Chosen>,
    cx: &mut App,
) -> Entity<TransferDialog> {
    let chosen = path.into();
    let name = chosen
        .first()
        .and_then(|path| path.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dialog = TransferDialog::show(
        State::Working {
            title: keys::project_picker::desk::IMPORTING,
            name,
            progress: Some(0.0),
        },
        cx,
    );
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<book_file::Progress>();
    let job = cx.background_executor().spawn(async move {
        let path = chosen.first().map_or(Path::new(""), PathBuf::as_path);
        let result = book_file::import_book(&lib, path, &move |p| {
            let _ = tx.unbounded_send(p);
        });
        let whole_library =
            matches!(result, Err(BookFileError::NotABook)) && dr_store::backup::is_backup(path);
        (result, whole_library)
    });
    let shown = dialog.clone();
    cx.spawn(async move |cx| {
        while let Some(p) = rx.next().await {
            shown.update(cx, |d, cx| d.progress(p.done, p.total, cx));
        }
    })
    .detach();
    let shown = dialog.clone();
    cx.spawn(async move |cx| {
        let (result, whole_library) = job.await;
        shown.update(cx, |d, cx| match result {
            Ok(_) => d.done(cx),
            Err(e) if whole_library => d.fail(
                reason::IMPORT_FAILED_TITLE,
                project::WHOLE_LIBRARY,
                e.to_string(),
                cx,
            ),
            Err(BookFileError::Store(StoreError::QuotaExceeded { used, quota })) => {
                log::warn!("transfer: no room for the project: {used} of {quota} bytes used");
                let text = dr_shell::strings::tf(
                    cx,
                    project::NO_ROOM,
                    &[
                        ("used", &format_storage_bytes(used)),
                        ("quota", &format_storage_bytes(quota)),
                    ],
                );
                d.failed(
                    reason::IMPORT_FAILED_TITLE,
                    project::NO_ROOM,
                    text.to_string(),
                    cx,
                );
            }
            Err(e) => d.fail(
                reason::IMPORT_FAILED_TITLE,
                import_reason(&e),
                e.to_string(),
                cx,
            ),
        });
    })
    .detach();
    dialog
}

#[derive(Default)]
struct Exporting(std::collections::HashSet<String>);

impl gpui::Global for Exporting {}

/// The card's export icon: the save panel, then [`export_path`].
pub fn export(book: String, cx: &mut App) {
    if cx.default_global::<Exporting>().0.contains(&book) {
        return;
    }
    dr_shell::workspace::with_workspace(cx, move |ws, _, cx| {
        let Some(lib) = ws.library.clone() else {
            return;
        };
        let title = book_file::book_title(&lib, &book).unwrap_or_default();
        let path =
            dr_ui::files::choose_new(&start_dir(), Some(&book_file::book_filename(&title)), cx);
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(to))) = path.await {
                cx.update(|cx| export_path(lib, book, to, cx));
            }
        })
        .detach();
    });
}

/// Writes book `book` of `lib` to `to` (whole or not at all); shows progress
/// in a transfer dialog, says when conversations with the Agent went along,
/// names the files that could not and reports any failure.
pub fn export_path(lib: Workspace, book: String, to: impl Into<Destination>, cx: &mut App) {
    if !cx.default_global::<Exporting>().0.insert(book.clone()) {
        return;
    }
    let to = to.into();
    let (name, path) = (to.name(), to.path().to_owned());
    let dialog = TransferDialog::show(
        State::Working {
            title: keys::manuscript_export::EXPORTING,
            name,
            progress: Some(0.0),
        },
        cx,
    );
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<book_file::Progress>();
    // The words of the last minute are counted, not stored yet.
    dr_view_stats::flush(cx);
    let book_key = book.clone();
    let job = cx.background_executor().spawn(async move {
        let written = book_file::export_book(&lib, &book, &path, &move |p| {
            let _ = tx.unbounded_send(p);
        })?;
        let left_out = names_of(&lib, &written.unreadable, &book_names(&lib));
        Ok::<_, BookFileError>((written, left_out))
    });
    let shown = dialog.clone();
    cx.spawn(async move |cx| {
        while let Some(p) = rx.next().await {
            shown.update(cx, |d, cx| d.progress(p.done, p.total, cx));
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let result = job.await;
        cx.update(|cx| {
            cx.default_global::<Exporting>().0.remove(&book_key);
            match result {
                Ok((written, left_out)) => {
                    dialog.update(cx, |d, cx| {
                        let mut lines: Vec<SharedString> = Vec::new();
                        // Whoever gets the file can read them.
                        if written.conversations > 0 {
                            lines.push(dr_shell::t(cx, project::WITH_CONVERSATIONS));
                        }
                        if !left_out.is_empty() {
                            lines.push(
                                d.i18n
                                    .fmt(
                                        project::UNREADABLE,
                                        &[("count", &left_out.len()), ("names", &few(&left_out))],
                                    )
                                    .into(),
                            );
                        }
                        if !written.missing.is_empty() {
                            let count = written.missing.len() as u64;
                            lines.push(dr_shell::tp(cx, project::MISSING_FILES, count, &[]));
                            lines.extend(written.missing.into_iter().map(Into::into));
                        }
                        if lines.is_empty() {
                            return d.done(cx);
                        }
                        let text = lines.join("\n");
                        d.set(
                            State::Done {
                                title: project::EXPORTED,
                                text,
                            },
                            cx,
                        )
                    });
                    to.finish(cx).detach();
                }
                Err(e) => dialog.update(cx, |d, cx| {
                    d.fail(
                        reason::EXPORT_FAILED_TITLE,
                        export_reason(&e),
                        e.to_string(),
                        cx,
                    )
                }),
            }
        });
    })
    .detach();
}

/// Whether `path` names a project file: `.driftingproject`, or the
/// `.driftingbook` it was called before.
pub fn is_book_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case(book_file::EXTENSION)
            || e.eq_ignore_ascii_case(book_file::LEGACY_EXTENSION)
    })
}
