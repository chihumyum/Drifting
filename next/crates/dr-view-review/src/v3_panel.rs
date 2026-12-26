//! Versioned host entry for the existing review card layout.

use std::rc::Rc;

use dr_i18n::{Locale, Platform};
use gpui::{AnyElement, App, IntoElement, Window};

use crate::agent_bridge::CompanionFocusRequest;
use crate::v3::{Snapshot, Target};

pub type Open = Rc<dyn Fn(Target, &mut Window, &mut App)>;
pub type OpenAgent = Rc<dyn Fn(CompanionFocusRequest, &mut Window, &mut App)>;
/// Asks the host to fill the column the panel is in ([`set_fill`]).
pub type Fill = Rc<dyn Fn(&mut Window, &mut App)>;
pub type Marks = Rc<dyn Fn(&Target) -> Option<dr_ui::sand::Kind>>;
pub type MarkColors = Rc<dyn Fn(&Target) -> Option<dr_ui::tokens::Rgb>>;

pub(crate) struct State {
    pub scope: Option<Target>,
    pub snapshot: Snapshot,
    pub open: Open,
    pub open_agent: Option<OpenAgent>,
    pub fill: Option<Fill>,
    pub marks: Marks,
    pub mark_colors: Option<MarkColors>,
}

/// Wires entry/material color lookup for group header `KindMark`s.
pub fn set_mark_colors(id: &str, mark_colors: Option<MarkColors>, cx: &mut App) {
    if let Some(view) = crate::ensure_view(id, cx) {
        view.update(cx, |v, _| v.set_mark_colors(mark_colors));
    }
}

/// Wires the host callback that switches a pane from Review to Agent for a comment's conversation.
pub fn set_open_agent(id: &str, open_agent: Option<OpenAgent>, cx: &mut App) {
    if let Some(view) = crate::ensure_view(id, cx) {
        view.update(cx, |v, _| v.set_open_agent(open_agent));
    }
}

/// Wires the host callback that fills the column: a phone's list has a
/// comment written in on its page ([`crate::ReviewView::edit`]).
pub fn set_fill(id: &str, fill: Option<Fill>, cx: &mut App) {
    if let Some(view) = crate::ensure_view(id, cx) {
        view.update(cx, |v, _| v.set_fill(fill));
    }
}

/// Widen the same review view when it fills, keeping its filters and drafts.
pub fn set_fill_width(id: &str, width: Option<f32>, cx: &mut App) {
    if let Some(view) = crate::ensure_view(id, cx) {
        view.update(cx, |view, cx| view.set_fill_width(width, cx));
    }
}

/// Closes an open in-place expanded card or side sheet, flushing pending edits first.
pub fn dismiss_sheet(id: &str, cx: &mut App) -> bool {
    crate::ensure_view(id, cx)
        .is_some_and(|view| view.update(cx, |view, cx| view.dismiss_sheet(cx)))
}

/// Ensures and configures a Hub-managed v3 [`crate::ReviewView`] so the sidebar
/// at every width shares the same partial
/// write path, failed-draft retention and source hover cards.
#[allow(clippy::too_many_arguments)]
pub fn ensure(
    id: &str,
    book: &str,
    target: Option<Target>,
    locale: Locale,
    platform: Platform,
    open: Open,
    marks: Marks,
    cx: &mut App,
) -> Option<gpui::Entity<crate::ReviewView>> {
    let view = crate::ensure_view(id, cx)?;
    view.update(cx, |v, cx| {
        v.show_v3(book, target, locale, platform, open, marks, cx);
    });
    Some(view)
}

/// `None` follows the book; Entry includes its module, Material its own note.
/// The host converts these targets directly, without `book::nav_target`.
/// Writes use the registry's v3 partial comment commands and retain failed drafts.
#[allow(clippy::too_many_arguments)]
pub fn panel(
    id: &str,
    book: &str,
    target: Option<Target>,
    locale: Locale,
    platform: Platform,
    open: Open,
    marks: Marks,
    cx: &mut App,
) -> AnyElement {
    match ensure(id, book, target, locale, platform, open, marks, cx) {
        Some(view) => view.into_any_element(),
        None => gpui::Empty.into_any_element(),
    }
}
