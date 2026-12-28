//! An entry's detail card beside a filled canvas (r1206).
//!
//! A click on an entry in a filled canvas (an island card, a board card, a
//! name in the right column's relation graph) opens a small card at the
//! canvas's top right: the entry's name and mark,
//! where it lives, its summary, its relations and what it is often named
//! with. 「编辑」 grows the card into a sheet holding the entry's real page
//! for a quick edit, beside the canvas, which gives way to it; the sheet's
//! left edge drags its width. The card and the sheet take the pointer:
//! hovering, clicking and scrolling over them never reach the canvas.
//!
//! The canvas decides what opens the card and when, and builds the
//! [`Facts`]; this crate owns the card, the sheet, the sheet's width and the
//! page in it, and tells the canvas what the author did ([`PeekEvent`]).
//! See `docs/rust-rewrite/modules/m22-element-overview.md` 「共用详情卡」.
//!
//! On a phone the same tap brings up the entry's own card at the window's
//! foot, the one a held name has, and no page opens beside the canvas.

mod facts;
mod render;

use std::rc::Rc;

use dr_model::id::EntryId;
use dr_shell::nav::{Lines, Open, Target};
use dr_shell::pages::PageViewHost;
use dr_shell::v3::page::EntryPage;
use dr_ui::sand::Icon;
use futures::FutureExt as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, WeakEntity, Window,
};

pub use dr_ui::components::{SHEET_MIN_WIDTH, SheetResizeDrag, WIDTH_MAX, WIDTH_MIN};
pub use facts::{
    Facts, Graph, GraphRelation, PairDirection, Peer, Relation, companions, graph_relations,
    relations_of, summary_and_aliases,
};
pub use render::with_sheet;

/// Whether the small card or the sheet with the entry's page is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekMode {
    Peek,
    Sheet,
}

/// What the author did on the card, for the canvas to follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeekEvent {
    /// Picked another entry on the card: a relation's other end, a
    /// companion, a chip in the sheet. The canvas decides what that opens.
    Pick(String),
    /// Closed the card with its ×.
    Closed,
    /// The card grew into the sheet, or the sheet shrank back.
    Mode(PeekMode),
    /// Dragged the sheet's width.
    Resized,
}

/// What a [`PeekAction`] runs, with the peeked entry's id.
pub type PeekRun = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// A button a canvas adds to the card's row of buttons, before 「在标签页中打开」.
#[derive(Clone)]
pub struct PeekAction {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Option<Icon>,
    /// Called with the peeked entry's id.
    pub run: PeekRun,
}

struct Sheet {
    entry: String,
    page: Entity<EntryPage>,
}

/// The card and the sheet of one canvas.
pub struct EntryPeek {
    host: Option<PageViewHost>,
    facts: Option<Facts>,
    mode: PeekMode,
    direct_sheet: bool,
    /// Drawn inside a tab of its owner's, which has the name, the × and the
    /// width: the sheet has no edge to drag and no 「关闭」 of its own.
    in_tab: bool,
    width_ratio: f32,
    sheet: Option<Sheet>,
    actions: Vec<PeekAction>,
}

impl EventEmitter<PeekEvent> for EntryPeek {}

/// The small card's width. Inter, the interface's Latin face since r1206,
/// runs wider than the face before it, so 268 cut names and pushed the
/// longest action past the card's edge.
pub const CARD_WIDTH: f32 = 300.0;

impl EntryPeek {
    pub fn new(host: Option<PageViewHost>, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        init(cx);
        cx.global_mut::<Registry>().peeks.push(weak);
        Self {
            host,
            facts: None,
            mode: PeekMode::Peek,
            direct_sheet: true,
            in_tab: false,
            width_ratio: dr_ui::components::DEFAULT_WIDTH_RATIO,
            sheet: None,
            actions: Vec::new(),
        }
    }

    /// Follows the canvas's library and book. A new snapshot of the same
    /// book refreshes the page in the sheet; another library reopens it;
    /// another book, or a book without the entry, closes the card. `None`
    /// (the library is going away) drops the page and keeps the card.
    pub fn set_host(&mut self, host: Option<PageViewHost>, cx: &mut Context<Self>) {
        let Some(next) = host else {
            self.drop_sheet(cx);
            self.host = None;
            cx.notify();
            return;
        };
        let other_book = self
            .host
            .as_ref()
            .is_some_and(|h| h.book_id != next.book_id);
        let gone = self
            .facts
            .as_ref()
            .is_some_and(|f| next.book.v3().is_none_or(|v3| v3.entry(&f.id).is_none()));
        let same_library = self
            .host
            .as_ref()
            .is_some_and(|h| std::ptr::eq(h.library.library(), next.library.library()));
        let new_snapshot = self
            .host
            .as_ref()
            .is_none_or(|h| !Rc::ptr_eq(&h.book, &next.book));
        let book = next.book.clone();
        self.host = Some(next);
        if self.facts.is_some() && (other_book || gone) {
            self.close(cx);
            return;
        }
        if !same_library {
            self.drop_sheet(cx);
        }
        if self.mode == PeekMode::Sheet && self.sheet.is_none() {
            self.open_sheet(cx);
        } else if new_snapshot && let Some(sheet) = &self.sheet {
            sheet.page.update(cx, |page, cx| page.refresh(book, cx));
        }
        cx.notify();
    }

    /// Opens on `facts`, or follows to another entry. When [`Self::direct_sheet`]
    /// is enabled (default, 2026-12-09), opens straight into the temporary
    /// editor sheet instead of pausing on the small card.
    pub fn show(&mut self, facts: Facts, cx: &mut Context<Self>) {
        if self.direct_sheet {
            self.show_sheet(facts, cx);
            return;
        }
        let moved = self.sheet.as_ref().is_none_or(|s| s.entry != facts.id);
        self.facts = Some(facts);
        if moved && self.mode == PeekMode::Sheet {
            self.open_sheet(cx);
        }
        cx.notify();
    }

    /// Whether the entry's card comes up at a phone's foot instead: there is
    /// no room for a page beside the canvas.
    fn at_foot(&self, cx: &App) -> bool {
        !self.in_tab && dr_ui::touch::is_phone(cx)
    }

    /// Opens straight into the sheet on `facts`.
    pub fn show_sheet(&mut self, facts: Facts, cx: &mut Context<Self>) {
        if self.at_foot(cx) {
            self.facts = Some(facts);
            cx.notify();
            return;
        }
        let moved = self.sheet.as_ref().is_none_or(|s| s.entry != facts.id);
        self.facts = Some(facts);
        if self.mode != PeekMode::Sheet {
            self.mode = PeekMode::Sheet;
            if !dr_shell::release::is_releasing(cx) {
                self.open_sheet(cx);
            }
            cx.emit(PeekEvent::Mode(PeekMode::Sheet));
        } else if (moved || self.sheet.is_none()) && !dr_shell::release::is_releasing(cx) {
            self.open_sheet(cx);
        }
        cx.notify();
    }

    /// [`Self::show_sheet`], at one of the entry's modules or at lines of
    /// it.
    pub fn show_sheet_at(
        &mut self,
        facts: Facts,
        module: Option<String>,
        lines: Option<Lines>,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(facts, cx);
        let Some(sheet) = &self.sheet else {
            return;
        };
        sheet.page.update(cx, |page, cx| match (module, lines) {
            (module, Some(lines)) => page.reveal_in(module, lines, cx),
            (Some(module), None) => page.show_module(module, cx),
            (None, None) => {}
        });
    }

    /// New facts for the entry already shown (the book changed); `None`
    /// when it is gone, which closes the card.
    pub fn update_facts(&mut self, facts: Option<Facts>, cx: &mut Context<Self>) {
        match facts {
            Some(facts) if self.facts.as_ref().is_some_and(|f| f.id == facts.id) => {
                if self.facts.as_ref() != Some(&facts) {
                    self.facts = Some(facts);
                    cx.notify();
                }
            }
            Some(facts) => self.show(facts, cx),
            None if self.facts.is_some() => self.close(cx),
            None => {}
        }
    }

    /// Grows the card into the sheet with the entry's page.
    pub fn grow(&mut self, cx: &mut Context<Self>) {
        if dr_shell::release::is_releasing(cx) || self.facts.is_none() || self.at_foot(cx) {
            return;
        }
        if self.mode != PeekMode::Sheet {
            self.mode = PeekMode::Sheet;
            self.open_sheet(cx);
            cx.emit(PeekEvent::Mode(PeekMode::Sheet));
        } else if self.sheet.is_none() {
            self.open_sheet(cx);
        }
        cx.notify();
    }

    /// Shrinks the sheet back into the card.
    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        if self.mode == PeekMode::Peek {
            return;
        }
        self.mode = PeekMode::Peek;
        self.drop_sheet(cx);
        cx.emit(PeekEvent::Mode(PeekMode::Peek));
        cx.notify();
    }

    /// Closes the card and the sheet. The canvas closing it hears nothing
    /// back; [`PeekEvent::Closed`] is for the author's ×.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.facts.is_none() && self.mode == PeekMode::Peek {
            return;
        }
        self.facts = None;
        self.mode = PeekMode::Peek;
        self.drop_sheet(cx);
        cx.notify();
    }

    pub(crate) fn close_by_author(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
        cx.emit(PeekEvent::Closed);
    }

    /// Esc: in direct-sheet mode closes the sheet immediately; otherwise the
    /// sheet shrinks to the card and the card closes (without
    /// [`PeekEvent::Closed`]: the canvas asked). Whether there was a layer
    /// to take away.
    pub fn dismiss_one_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.facts.is_none() {
            return false;
        }
        if !self.direct_sheet && self.mode == PeekMode::Sheet {
            self.collapse(cx);
        } else {
            self.close(cx);
        }
        true
    }

    /// The canvas's own buttons on the card.
    pub fn set_actions(&mut self, actions: Vec<PeekAction>) {
        self.actions = actions;
    }

    /// Opens the peeked entry in a tab of its own.
    pub fn open_in_tab(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.subject() else {
            return;
        };
        let Ok(id) = id.parse::<EntryId>() else {
            return;
        };
        let Some(ws) = self.host.as_ref().and_then(|h| h.workspace.upgrade()) else {
            return;
        };
        ws.update(cx, |ws, cx| {
            ws.open(Target::Entry { id, module: None }, Open::KEEP, cx);
        });
    }

    pub fn subject(&self) -> Option<&str> {
        self.facts.as_ref().map(|f| f.id.as_str())
    }

    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }

    pub fn mode(&self) -> PeekMode {
        self.mode
    }

    /// Whether the sheet is open beside the canvas, which gives way to it.
    pub fn is_beside(&self) -> bool {
        self.facts.is_some() && self.mode == PeekMode::Sheet
    }

    pub fn direct_sheet(&self) -> bool {
        self.direct_sheet
    }

    pub fn set_direct_sheet(&mut self, direct: bool) {
        self.direct_sheet = direct;
    }

    /// Draws the sheet inside a tab of its owner's (the Agent's right
    /// column): the tab closes it and says how wide it is.
    pub fn in_tab(mut self) -> Self {
        self.in_tab = true;
        self
    }

    pub fn is_open(&self) -> bool {
        self.facts.is_some()
    }

    /// Whether the sheet holds the entry's page now.
    pub fn sheet_active(&self) -> bool {
        self.sheet.is_some()
    }

    /// The sheet's width as a share of the canvas's.
    pub fn width_ratio(&self) -> f32 {
        self.width_ratio
    }

    /// The width to open at: what the canvas kept from another sheet.
    pub fn set_width_ratio(&mut self, ratio: f32) {
        self.width_ratio = ratio.clamp(WIDTH_MIN, WIDTH_MAX);
    }

    /// The sheet's width beside a canvas, `total` wide together.
    pub fn sheet_width(&self, total: f32) -> f32 {
        dr_ui::components::side_sheet_width(total, self.width_ratio, SHEET_MIN_WIDTH)
    }

    /// Updates the sheet's width from a drag of its left edge across the
    /// canvas and the sheet together.
    pub fn resize_from_container(
        &mut self,
        event: &gpui::DragMoveEvent<SheetResizeDrag>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ratio) = dr_ui::components::resize_ratio_from_drag(event) {
            self.resize(ratio, cx);
        }
    }

    fn open_sheet(&mut self, cx: &mut Context<Self>) {
        self.drop_sheet(cx);
        let (Some(host), Some(facts)) = (self.host.clone(), self.facts.as_ref()) else {
            return;
        };
        let Ok(id) = facts.id.parse::<EntryId>() else {
            return;
        };
        let target = Target::Entry { id, module: None };
        let page = cx.new(|cx| EntryPage::new(host, target, cx));
        self.sheet = Some(Sheet {
            entry: facts.id.clone(),
            page,
        });
    }

    /// The sheet goes, once what is typed in its page's fields is stored:
    /// nothing leaves the field first when another card takes its place.
    fn drop_sheet(&mut self, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.take() {
            dr_shell::release::store_drafts_of(sheet.page, cx);
        }
    }

    /// Drops the page and the library before the library is replaced.
    fn release(&mut self, cx: &mut Context<Self>) {
        self.sheet = None;
        self.host = None;
        cx.notify();
    }

    fn resize(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let ratio = ratio.clamp(WIDTH_MIN, WIDTH_MAX);
        if (self.width_ratio - ratio).abs() > 0.002 {
            self.width_ratio = ratio;
            cx.emit(PeekEvent::Resized);
            cx.notify();
        }
    }
}

#[derive(Default)]
struct Registry {
    peeks: Vec<WeakEntity<EntryPeek>>,
    hooked: bool,
}

impl Global for Registry {}

/// Lets every card drop its page before the library is replaced. Called by
/// the canvases' own `init`; calling it again does nothing.
pub fn init(cx: &mut App) {
    if cx.try_global::<Registry>().is_some_and(|r| r.hooked) {
        return;
    }
    cx.default_global::<Registry>().hooked = true;
    dr_shell::release::before_release(cx, |cx| {
        let peeks = {
            let registry = cx.default_global::<Registry>();
            registry.peeks.retain(|p| p.upgrade().is_some());
            registry.peeks.clone()
        };
        let app = cx.to_async();
        async move {
            app.update(|cx| {
                for peek in &peeks {
                    if let Some(peek) = peek.upgrade() {
                        peek.update(cx, |peek, cx| peek.release(cx));
                    }
                }
            });
            Ok(())
        }
        .boxed_local()
    });
}
