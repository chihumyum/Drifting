//! V3 addresses keep the endpoint and module supplied by G1's parser.
use super::Workspace;
use crate::nav::{Lines, Target};
use dr_editor::v3_link::{Address, Endpoint};
use gpui::{Context, Window};

pub(super) struct PendingLink {
    address: Address,
    library: usize,
    book: String,
}

impl Workspace {
    pub(super) fn open_v3_link(
        &mut self,
        address: Address,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(library) = self.library.clone() else {
            return false;
        };
        if address
            .book
            .as_ref()
            .is_some_and(|book| !crate::book::live(&library, book.as_str()))
        {
            return false;
        }
        // Another book of this library opens first; a cold launch may still
        // be on the shelf with none, or reading the one it was left on.
        if let Some(book) = &address.book
            && book.as_str() != self.book_id
            && !(self.book_id.is_empty() && self.book_task.is_some())
        {
            self.open_book(book.as_str(), window, cx);
        }
        if self.book.is_empty() && self.book_task.is_some() {
            if self.pending_v3_links.len() == dr_platform::deep_link::MAX_QUEUED {
                self.pending_v3_links.remove(0);
            }
            self.pending_v3_links.push(PendingLink {
                address,
                library: library.library() as *const _ as usize,
                book: self.book_id.clone(),
            });
            self.shelf_open = false;
            cx.notify();
            return true;
        }
        if self.book.v3().is_none() {
            return false;
        }
        let target = match address.endpoint {
            Endpoint::Entry { id, module } => Target::Entry { id, module },
        };
        if !self.book.exists(&target) {
            return false;
        }
        let lines = address.lines.map(|(start, end)| Lines {
            start,
            end: (start != end).then_some(end),
        });
        self.shelf_open = false;
        self.exit_fill(window, cx);
        self.show_paper();
        self.nav.open_at(target.clone(), lines);
        self.visited_on_open_page(&target, cx);
        self.changed(cx);
        // The snapshots are of the page that was there: they go with it.
        // Another dialog may hold words, and keeps the keyboard.
        let snapshots = self.dialog.as_ref().is_some_and(|dialog| {
            (dialog.clone())
                .downcast::<dr_view_history::EntryHistoryDialog>()
                .is_ok_and(|dialog| !dialog.read(cx).is_busy())
        });
        if snapshots {
            self.dialog = None;
        }
        if self.top_layer().is_none() && !self.modal() {
            self.refocus(window, cx);
        }
        true
    }

    pub(super) fn open_pending_v3_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.book.is_empty() {
            return;
        }
        for pending in std::mem::take(&mut self.pending_v3_links) {
            let current_library = self
                .library
                .as_ref()
                .map(|l| l.library() as *const _ as usize);
            if current_library == Some(pending.library)
                && (pending.book.is_empty() || pending.book == self.book_id)
            {
                self.open_v3_link(pending.address, window, cx);
            }
        }
    }
}
