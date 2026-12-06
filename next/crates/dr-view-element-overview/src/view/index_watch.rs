//! The shared paragraphs follow the text (r1206 IX).
//!
//! The islands' sand lines and mention weights come from the derived index
//! (`Workspace::entry_cooccurrences`). The book's snapshot does not move
//! when only prose changes, so the islands also listen for the index:
//! every body's index write (dr-store's `index` change, read through
//! `is_text_index`), and the end of a background catch-up run
//! (`caught_up_book`): the samples' bodies, an automatic-link backfill, a
//! Markdown file written back. A burst is read once, a little after it
//! settles, off the main thread. Off screen the islands only note that
//! their counts are behind and read them when they show again.

use std::time::Duration;

use dr_workspace::{EntryCooccurrenceGraph, WsEvent};
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Context, Task};

use super::ElementOverview;

/// How long a burst of index writes is let settle before the counts are
/// read again.
const SETTLE: Duration = Duration::from_millis(300);

pub(crate) struct IndexWatch {
    kick: UnboundedSender<()>,
    _events: dr_workspace::Subscription,
    _task: Task<()>,
}

/// Whether an event says shared paragraphs or mentions may have changed.
fn moves_counts(event: &WsEvent) -> bool {
    match event {
        WsEvent::Local(c) => {
            (dr_workspace::is_text_index(c) && c.key.starts_with("body:"))
                || dr_workspace::caught_up_book(c).is_some()
        }
        _ => false,
    }
}

impl ElementOverview {
    /// Listen to the library the islands read (again after a library swap).
    pub(crate) fn watch_index(&mut self, cx: &mut Context<Self>) {
        self.index_watch = None;
        let Some(lib) = self.lib.as_ref() else {
            return;
        };
        let weak_lib = lib.downgrade();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let sink = tx.clone();
        // Runs on a document holder or dr-store's catch-up: only enqueue.
        let events = lib.subscribe(move |event| {
            if moves_counts(event) {
                let _ = sink.unbounded_send(());
            }
        });
        let task = cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                cx.background_executor().timer(SETTLE).await;
                while rx.try_recv().is_ok() {}
                let Ok(book) = this.update(cx, |v, cx| {
                    v.cooccurrences_stale = true;
                    v.counts_wanted(cx).then(|| v.book_id.clone())
                }) else {
                    break;
                };
                let Some(book) = book else { continue };
                let weak_lib = weak_lib.clone();
                let read = book.clone();
                // The library is held only while the counts are read.
                let graph = cx
                    .background_executor()
                    .spawn(async move { weak_lib.upgrade().map(|l| l.entry_cooccurrences(&read)) })
                    .await;
                let Some(graph) = graph else { break };
                if this
                    .update(cx, |v, cx| v.take_cooccurrences(&book, graph, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        self.index_watch = Some(IndexWatch {
            kick: tx,
            _events: events,
            _task: task,
        });
    }

    /// The islands show again with their counts behind: read them.
    pub(crate) fn catch_up_counts(&self) {
        if self.cooccurrences_stale
            && let Some(w) = &self.index_watch
        {
            let _ = w.kick.unbounded_send(());
        }
    }

    /// Read the counts now only when the islands are on screen (or have no
    /// window to be on, as in tests) and not held for a library swap.
    fn counts_wanted(&self, cx: &App) -> bool {
        if crate::is_frozen(cx) || self.lib.is_none() || self.book_id.is_empty() {
            return false;
        }
        match self.ws.upgrade() {
            Some(ws) => self.on_screen(&ws, cx),
            None => true,
        }
    }

    fn take_cooccurrences(
        &mut self,
        book: &str,
        graph: dr_workspace::Result<EntryCooccurrenceGraph>,
        cx: &mut Context<Self>,
    ) {
        if self.book_id != book || crate::is_frozen(cx) {
            return;
        }
        match graph {
            Ok(graph) => {
                self.cooccurrences_stale = false;
                if self.cooccurrences != graph {
                    self.cooccurrences = graph;
                    self.rebuild_derived_caches();
                    self.sync_peek_facts(cx);
                    cx.notify();
                }
            }
            Err(e) => log::warn!("islands: paragraph counts of {book}: {e}"),
        }
    }
}
