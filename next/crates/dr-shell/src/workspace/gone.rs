//! What goes from under this window while it is open here (two devices, an
//! Agent, the command line): its pages close, and the author is told. The
//! page beside does not take the keyboard then: the rest of the sentence
//! would be written into another entry.

use dr_i18n::keys::notifications::gone as k;
use dr_store::Origin;
use dr_workspace::{NavTarget, Removed};
use gpui::Context;

use super::Workspace;
use crate::nav::Target;
use crate::notifications::{Notifications, Source};
use crate::{pages, strings};

/// Whose doing it is that something went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TakenBy {
    /// The author's, in this window: they see what they do.
    Author,
    Agent,
    AnotherDevice,
}

impl TakenBy {
    pub(super) fn of(origin: &Origin) -> TakenBy {
        match origin {
            Origin::Sync => TakenBy::AnotherDevice,
            Origin::Agent(_) => TakenBy::Agent,
            _ => TakenBy::Author,
        }
    }
}

impl Workspace {
    /// The open pages `removed` takes away when the author did not do it: of the
    /// entries themselves, and of what lives under one that went to Recently
    /// Deleted. A deletion for good names all it took: what it had not seen
    /// under them is moved to where it can be, and its page stays.
    pub(super) fn taken_elsewhere(&self, removed: &Removed) -> Vec<Target> {
        if TakenBy::of(&removed.origin) == TakenBy::Author {
            return Vec::new();
        }
        let went = |id: &str, itself: bool| {
            removed.entities.iter().any(|e| {
                matches!(&e.target, NavTarget::Entry { id: gone, module: None }
                    if gone.as_str() == id && (itself || !e.purged))
            })
        };
        let Some(book) = self.book.v3() else {
            return Vec::new();
        };
        let taken = |target: &Target| {
            let mut at = match target {
                Target::Entry { id, .. } | Target::Book(id) => Some(id.as_str()),
                _ => None,
            };
            for step in 0..=book.entries.len() {
                match at {
                    Some(id) if went(id, step == 0) => return true,
                    Some(id) => at = book.entry(id).and_then(|e| e.parent.as_deref()),
                    None => return false,
                }
            }
            false
        };
        let mut out = Vec::new();
        for leaf in self.nav.tabs().iter().flat_map(|tab| tab.leaves()) {
            if taken(&leaf.target) && !out.contains(&leaf.target) {
                out.push(leaf.target.clone());
            }
        }
        out
    }

    /// Says that `pages` went, `purged` for good.
    pub(super) fn tell_taken(
        &mut self,
        pages: &[Target],
        purged: bool,
        by: TakenBy,
        cx: &mut Context<Self>,
    ) {
        let titles: Vec<String> = pages
            .iter()
            .map(|page| match self.book.title(page).map(str::trim) {
                Some(title) if !title.is_empty() => title.to_owned(),
                _ => crate::t(cx, dr_i18n::keys::common::UNTITLED).to_string(),
            })
            .collect();
        self.tell_gone(&crate::Strings::get(cx).list(&titles), purged, by, cx);
    }

    fn tell_gone(&mut self, title: &str, purged: bool, by: TakenBy, cx: &mut Context<Self>) {
        let key = match (by, purged) {
            (TakenBy::Author, false) => k::TRASHED,
            (TakenBy::Author, true) => k::PURGED,
            (TakenBy::Agent, false) => k::TRASHED_BY_AGENT,
            (TakenBy::Agent, true) => k::PURGED_BY_AGENT,
            (TakenBy::AnotherDevice, false) => k::TRASHED_ELSEWHERE,
            (TakenBy::AnotherDevice, true) => k::PURGED_ELSEWHERE,
        };
        let text = strings::tf(cx, key, &[("title", &title)]);
        if by == TakenBy::AnotherDevice {
            Notifications::post(Source::Sync, text.clone(), cx);
        }
        self.toast_error(text, cx);
    }

    /// The open book went to Recently Deleted, or for good: there is nothing
    /// here to go on writing, or to come back to from All Projects.
    pub(super) fn leave_gone_book(&mut self, purged: bool, by: TakenBy, cx: &mut Context<Self>) {
        if !purged {
            self.store_layout(cx);
        }
        // From All Projects, it is the author's own doing on what they see.
        if !self.shelf_open || by != TakenBy::Author {
            let title = match self.book.name.trim() {
                "" => crate::t(cx, dr_i18n::keys::common::UNTITLED).to_string(),
                name => name.to_owned(),
            };
            self.tell_gone(&title, purged, by, cx);
        }
        self.let_go_of_pages(cx);
        self.page_panels.clear();
        self.page_tabs.clear();
        self.release_words(cx);
        self.focused_editor = None;
        self.book_id.clear();
        self.book = std::rc::Rc::new(crate::book::Book::default());
        self.sync_active_book();
        crate::sync::notify_holder_released(cx);
        if pages::has_shelf(cx) {
            self.shelf_wanted = true;
        } else {
            self.load_book(None, cx);
        }
        cx.notify();
    }
}
