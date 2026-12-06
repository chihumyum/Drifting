//! An entry's detail card beside a filled canvas (r1206).
//!
//! A click on an entry in a filled canvas (an island card, a board card, a
//! name in the right column's relation graph) opens a small card at the
//! canvas's top right: the entry's name and mark,
//! where it lives, its summary, its relations and what it is often named
//! with. 「编辑」 grows the card into a sheet holding the entry's real page
//! for a quick edit; the sheet's left edge drags its width. The card and the
//! sheet take the pointer: hovering, clicking and scrolling over them never
//! reach the canvas below.
//!
//! The canvas decides what opens the card and when, and builds the
//! [`Facts`]; this crate owns the card, the sheet, the sheet's width and the
//! page in it, and tells the canvas what the author did ([`PeekEvent`]).
//! See `docs/rust-rewrite/modules/m22-element-overview.md` 「共用详情卡」.

mod facts;
mod render;

use std::rc::Rc;

use dr_model::id::EntryId;
use dr_shell::nav::{Open, Target};
use dr_shell::pages::PageViewHost;
use dr_shell::v3::page::EntryPage;
use dr_ui::sand::Icon;
use futures::FutureExt as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, WeakEntity, Window,
};

pub use facts::{
    Facts, Graph, GraphRelation, PairDirection, Peer, Relation, companions, graph_relations,
    relations_of, summary_and_aliases,
};
pub use render::SheetResizeDrag;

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
    width_ratio: f32,
    sheet: Option<Sheet>,
    actions: Vec<PeekAction>,
}

impl EventEmitter<PeekEvent> for EntryPeek {}

/// The small card's width. Inter, the interface's Latin face since r1206,
/// runs wider than the face before it, so 268 cut names and pushed the
/// longest action past the card's edge.
pub const CARD_WIDTH: f32 = 300.0;

/// The sheet is never narrower than this, whatever its share of the canvas.
/// The entry's page inside keeps the main editor's gutters and its slips
/// their share of the page column (`SLIP_SHARE`), so at the share alone a
/// narrow canvas (the right column's filled relation graph, beside its
/// column of cards) left the 「基本属性」 slip about 280 wide and 「摘要」
/// wrapping every two or three words (r1206). The edge still drags the
/// sheet wider; below this it stays put.
pub const SHEET_MIN_WIDTH: f32 = 560.0;

/// How much of the canvas the sheet always leaves to its left. On a canvas
/// too narrow for [`SHEET_MIN_WIDTH`] (a narrow window with the left column
/// open, beside the relation graph's column of cards) the floor gives way to
/// this, rather than the sheet reaching past the canvas's left edge.
pub const SHEET_ROOM_LEFT: f32 = 24.0;

pub const WIDTH_MIN: f32 = 0.26;
pub const WIDTH_MAX: f32 = 0.62;

impl EntryPeek {
    pub fn new(host: Option<PageViewHost>, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        init(cx);
        cx.global_mut::<Registry>().peeks.push(weak);
        Self {
            host,
            facts: None,
            mode: PeekMode::Peek,
            width_ratio: 0.38,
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
            self.sheet = None;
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
            self.sheet = None;
        }
        if self.mode == PeekMode::Sheet && self.sheet.is_none() {
            self.open_sheet(cx);
        } else if new_snapshot && let Some(sheet) = &self.sheet {
            sheet.page.update(cx, |page, cx| page.refresh(book, cx));
        }
        cx.notify();
    }

    /// Opens the card on `facts`, or follows the card to another entry. An
    /// open sheet stays open and shows the new entry's page.
    pub fn show(&mut self, facts: Facts, cx: &mut Context<Self>) {
        let moved = self.sheet.as_ref().is_none_or(|s| s.entry != facts.id);
        self.facts = Some(facts);
        if moved && self.mode == PeekMode::Sheet {
            self.open_sheet(cx);
        }
        cx.notify();
    }

    /// Opens straight into the sheet on `facts`.
    pub fn show_sheet(&mut self, facts: Facts, cx: &mut Context<Self>) {
        self.show(facts, cx);
        self.grow(cx);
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
        if dr_shell::release::is_releasing(cx) || self.facts.is_none() {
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
        self.sheet = None;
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
        self.sheet = None;
        cx.notify();
    }

    pub(crate) fn close_by_author(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
        cx.emit(PeekEvent::Closed);
    }

    /// Esc: the sheet shrinks to the card, the card closes (without
    /// [`PeekEvent::Closed`]: the canvas asked). Whether there was a layer
    /// to take away.
    pub fn dismiss_one_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.facts.is_none() {
            return false;
        }
        if self.mode == PeekMode::Sheet {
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

    /// The sheet's width on a canvas `canvas` wide: its share, never less
    /// than [`SHEET_MIN_WIDTH`], and that floor never more than leaves
    /// [`SHEET_ROOM_LEFT`] to its left and 12 to its right.
    pub fn sheet_width(&self, canvas: f32) -> f32 {
        let floor = SHEET_MIN_WIDTH.min(canvas - SHEET_ROOM_LEFT - 12.0);
        (canvas * self.width_ratio).max(floor)
    }

    /// Whether the card or the sheet covers its top-right corner of the canvas.
    pub fn covers(&self) -> bool {
        self.facts
            .as_ref()
            .is_some_and(|f| f.card || self.mode == PeekMode::Sheet)
    }

    fn open_sheet(&mut self, cx: &mut Context<Self>) {
        self.sheet = None;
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
