//! The background catch-up of derived indexes (r1206 IX).
//!
//! An open document's holder derives its index when it has been idle for
//! [`crate::LibraryOptions::derive_idle`]. Two kinds of writes leave an
//! index behind with nobody to derive it:
//!
//! - a holder that closes before its idle spell came (the samples, a
//!   `.driftingproject`, a restore, a Markdown file written back, a prose
//!   slot the workspace let go of to open another): it hands its document
//!   here when it closes with its index behind;
//! - a document written with no holder at all (the new documents of
//!   [`crate::DocHandle::atomic_scoped`]): handed here once the transaction
//!   is committed.
//!
//! The library opening hands every stale document here too
//! ([`crate::LibraryOptions::rebuild_indexes_on_open`]).
//!
//! One thread per library, started when there is something to do and gone
//! when the queue is empty. It works as the rebuild on open always did:
//! a document at a time, derived from a copy loaded from SQLite, written
//! only after nobody else has written for
//! [`crate::LibraryOptions::background_quiet`] and never while anyone waits
//! to (the author's keystrokes do not queue behind it). It never takes a
//! handle: an open document is left to its holder, a `close` or a purge is
//! never refused for it. Between documents and while it waits it keeps no
//! hold on the library; [`crate::Library::close`] stops it (waiting for at
//! most the document in hand). A document already current when its turn
//! comes (sync and the 0.1 import index what they wrote themselves) is
//! passed over without being loaded.
//!
//! Every index write announces itself (`LocalChange` table `index`, key the
//! document) as any index write does. When a run has indexed text (the
//! deriver's [`crate::index::Deriver::holds_text`]: not a writing day or a
//! conversation), it also announces, once per book,
//! [`crate::index::INDEX_CAUGHT_UP`]: for readers that read a whole book's
//! derived data and would rather read it once than after every document.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::Library;
use crate::error::StoreError;
use crate::events::{LocalChange, LocalChangeKind, StoreEvent};
use crate::library::{Inner, Reindexed};

/// What the catch-up has still to do.
#[derive(Default)]
pub(crate) struct CatchUp {
    queue: VecDeque<String>,
    queued: HashSet<String>,
    /// List every stale document first (the library just opened).
    scan: bool,
    /// A catch-up thread is working.
    running: bool,
}

impl CatchUp {
    fn push(&mut self, doc: String) {
        if self.queued.insert(doc.clone()) {
            self.queue.push_back(doc);
        }
    }

    fn pop(&mut self) -> Option<String> {
        let doc = self.queue.pop_front()?;
        self.queued.remove(&doc);
        Some(doc)
    }

    fn idle(&self) -> bool {
        self.queue.is_empty() && !self.scan
    }
}

impl Inner {
    /// Hand documents whose index may be behind to the catch-up.
    pub(crate) fn catch_up(self: &Arc<Self>, docs: impl IntoIterator<Item = String>) {
        if self.options.deriver.is_none() || self.read_only {
            return;
        }
        let mut c = self.catch_up_state();
        for doc in docs {
            c.push(doc);
        }
        self.start_catch_up(&mut c);
    }

    /// Catch up every document whose index is behind (the library opened).
    pub(crate) fn catch_up_stale(self: &Arc<Self>) {
        if self.options.deriver.is_none() || self.read_only {
            return;
        }
        let mut c = self.catch_up_state();
        c.scan = true;
        self.start_catch_up(&mut c);
    }

    /// Ask background work to stop, for [`Library::close`]: under the
    /// catch-up's lock, so no thread starts after this.
    pub(crate) fn stop_background(&self) {
        let _c = self.catch_up_state();
        self.stopping.store(true, Ordering::SeqCst);
    }

    /// A refused close: the library stays in use, and so does background
    /// work (what was asked meanwhile is caught up now).
    pub(crate) fn resume_background(self: &Arc<Self>) {
        let mut c = self.catch_up_state();
        self.stopping.store(false, Ordering::SeqCst);
        self.start_catch_up(&mut c);
    }

    fn start_catch_up(self: &Arc<Self>, c: &mut CatchUp) {
        if c.running || c.idle() || self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("dr-store:index-catch-up".into())
            .spawn(move || run(weak));
        match spawned {
            Ok(thread) => {
                c.running = true;
                let mut closing = self.closing.lock().unwrap_or_else(|e| e.into_inner());
                // Joining a finished thread does nothing: let them go, so the
                // list does not grow with every run.
                closing.retain(|t| !t.is_finished());
                closing.push(thread);
            }
            Err(e) => log::warn!("could not start the index catch-up: {e}"),
        }
    }
}

/// The library, while it is open and not closing.
fn live(weak: &Weak<Inner>) -> Option<Library> {
    weak.upgrade()
        .filter(|inner| !inner.stopping.load(Ordering::SeqCst))
        .map(|inner| Library { inner })
}

/// Marks the catch-up as no longer working if its thread ends any other way
/// than by finding nothing left to do (a panic in a deriver, say), so the
/// next document handed over starts a new one.
struct Running {
    weak: Weak<Inner>,
    armed: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.armed
            && let Some(inner) = self.weak.upgrade()
        {
            inner.catch_up_state().running = false;
        }
    }
}

enum Next {
    Scan,
    Doc(String),
    Done,
}

fn run(weak: Weak<Inner>) {
    let mut running = Running {
        weak: weak.clone(),
        armed: true,
    };
    // The books (or `None`, a document of no book) this run indexed.
    let mut books: BTreeSet<Option<String>> = BTreeSet::new();
    loop {
        let Some(inner) = weak.upgrade() else { return };
        let next = {
            let mut c = inner.catch_up_state();
            if inner.stopping.load(Ordering::SeqCst) {
                // Closing: what is left is caught up when the library next
                // opens (it is stale in SQLite).
                c.running = false;
                running.armed = false;
                return;
            }
            if std::mem::take(&mut c.scan) {
                Next::Scan
            } else if let Some(doc) = c.pop() {
                Next::Doc(doc)
            } else {
                c.running = false;
                running.armed = false;
                Next::Done
            }
        };
        match next {
            Next::Scan => match (Library { inner }).stale_index_docs() {
                Ok(docs) => {
                    let lib = weak.upgrade();
                    if let Some(inner) = lib {
                        let mut c = inner.catch_up_state();
                        for doc in docs {
                            c.push(doc);
                        }
                    }
                }
                Err(e) => log::warn!("listing stale indexes failed: {e}"),
            },
            Next::Doc(doc) => {
                drop(inner);
                if let Some(book) = catch_up_one(&weak, &doc) {
                    books.insert(book);
                }
            }
            Next::Done => {
                for book in books {
                    inner.publish(&StoreEvent::Local(LocalChange::new(
                        crate::index::INDEX_CAUGHT_UP,
                        book.unwrap_or_default(),
                        LocalChangeKind::Update,
                    )));
                }
                return;
            }
        }
    }
}

/// Derive and write one document's index in a quiet moment. `Some(book)`
/// when something was written.
fn catch_up_one(weak: &Weak<Inner>, doc: &str) -> Option<Option<String>> {
    loop {
        let wait = live(weak)?.inner.quiet_remaining();
        if !wait.is_zero() {
            std::thread::sleep(wait.min(Duration::from_millis(25)));
            continue;
        }
        let lib = live(weak)?;
        match lib.reindex_as(doc, true) {
            Ok(Reindexed::Deferred) => continue,
            // Only text moves what a book's readers read: a writing day or
            // a conversation closing early announces nothing.
            Ok(Reindexed::Written) => {
                let text = (lib.inner.options.deriver.as_ref()).is_some_and(|d| d.holds_text(doc));
                return text.then(|| lib.doc_info(doc).ok().flatten().and_then(|i| i.book_id));
            }
            Ok(Reindexed::Unchanged) => return None,
            // Purged meanwhile.
            Err(StoreError::NotFound(_)) => return None,
            Err(e) => {
                // One document's failure does not hold up the others.
                log::warn!("catching up the index of {doc} failed: {e}");
                return None;
            }
        }
    }
}
