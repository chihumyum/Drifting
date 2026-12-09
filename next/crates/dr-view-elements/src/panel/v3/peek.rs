//! The board's detail card (r1206; the author: 「看板点击卡片在右侧打开详情卡，
//! 可以快速编辑，像群岛一样」).
//!
//! In the filled left column a click on a board card opens the shared card
//! (`dr_view_peek`) at the column's right, as a click on an island card
//! does: its relations, what it is often named with, 「编辑」 growing it
//! into a sheet with the entry's page. It behaves as the islands' does and
//! no more: a click on the same card closes it, Esc takes away one layer
//! (the sheet, then the card), a click on blank board leaves it open, a
//! drag is not a click. A double click still opens the entry in a tab.
use std::rc::Rc;

use dr_view_peek::{EntryPeek, Facts, Graph, PeekEvent, PeekMode};

use super::*;

pub(crate) struct BoardPeek {
    pub(crate) view: Entity<EntryPeek>,
    /// The relations and paragraph counts, read for this book snapshot.
    graph: Option<(Rc<Book>, Rc<Graph>)>,
    _sub: Subscription,
}

impl BoardPeek {
    /// The card of a board in the filled left column; `None` elsewhere.
    pub(crate) fn make(display: &LevelDisplay, cx: &mut Context<LevelDisplay>) -> Option<Self> {
        if display.display != Display::Board || !display.host.surface.is_sidebar() {
            return None;
        }
        let host = display.host.page.clone();
        let view = cx.new(|cx| EntryPeek::new(Some(host), cx));
        let sub = cx.subscribe(&view, |this: &mut LevelDisplay, _, event, cx| match event {
            PeekEvent::Pick(id) => this.show_peek(id, cx),
            // Back on the card: its relations and counts as they are now.
            PeekEvent::Mode(PeekMode::Peek) => this.refresh_peek(true, cx),
            PeekEvent::Mode(_)
            | PeekEvent::Placement(_)
            | PeekEvent::Resized
            | PeekEvent::Closed => cx.notify(),
        });
        Some(Self {
            view,
            graph: None,
            _sub: sub,
        })
    }
}

impl LevelDisplay {
    fn peek_facts(&mut self, id: &str, fresh: bool) -> Option<Facts> {
        let book = self.host.page.book.clone();
        let host = &self.host.page;
        let peek = self.board_peek.as_mut()?;
        let stale = peek
            .graph
            .as_ref()
            .is_none_or(|(read, _)| fresh && !Rc::ptr_eq(read, &book));
        if stale {
            let graph = Graph::load(&host.library, &host.book_id);
            peek.graph = Some((book.clone(), Rc::new(graph)));
        }
        let graph = peek.graph.as_ref().map(|(_, g)| g.clone())?;
        Facts::of(&book, id, &graph, &|_| true)
    }

    /// A single click on board card `id`: opens its card, or closes the
    /// card when it is already open on `id`.
    pub(crate) fn toggle_peek(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.board_peek.as_ref().map(|p| p.view.clone()) else {
            return;
        };
        let (subject, can_toggle_close) = {
            let peek = view.read(cx);
            (
                peek.subject().map(str::to_owned),
                peek.direct_sheet() || peek.mode() == PeekMode::Peek,
            )
        };
        if subject.as_deref() == Some(id) && can_toggle_close {
            view.update(cx, |peek, cx| peek.close(cx));
            cx.notify();
            return;
        }
        self.show_peek(id, cx);
    }

    /// Opens the card on `id` (the sheet, when it is open, follows).
    pub(crate) fn show_peek(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(facts) = self.peek_facts(id, true) else {
            return;
        };
        if let Some(peek) = &self.board_peek {
            peek.view.update(cx, |peek, cx| peek.show(facts, cx));
        }
        cx.notify();
    }

    /// The book changed: the card follows it. While the sheet is open the
    /// card is out of sight, so its counts are read again only once the
    /// sheet closes (`fresh`), not on every keystroke in the sheet.
    pub(crate) fn refresh_peek(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(view) = self.board_peek.as_ref().map(|p| p.view.clone()) else {
            return;
        };
        let host = self.host.page.clone();
        view.update(cx, |peek, cx| peek.set_host(Some(host), cx));
        let (subject, mode) = {
            let peek = view.read(cx);
            (peek.subject().map(str::to_owned), peek.mode())
        };
        let Some(id) = subject else {
            return;
        };
        let facts = self.peek_facts(&id, fresh && mode == PeekMode::Peek);
        view.update(cx, |peek, cx| peek.update_facts(facts, cx));
        cx.notify();
    }

    /// Esc on the filled column: the sheet shrinks to the card, the card
    /// closes. Whether there was one to take away.
    pub(crate) fn dismiss_peek(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.board_peek.as_ref().map(|p| p.view.clone()) else {
            return false;
        };
        let done = view.update(cx, |peek, cx| peek.dismiss_one_layer(cx));
        if done {
            cx.notify();
        }
        done
    }

    /// The entry the card is open on.
    pub fn peeked(&self, cx: &App) -> Option<String> {
        self.board_peek
            .as_ref()
            .and_then(|p| p.view.read(cx).subject().map(str::to_owned))
    }

    /// The board's card, for tests and the debug bridge.
    pub fn board_peek(&self) -> Option<&Entity<EntryPeek>> {
        self.board_peek.as_ref().map(|p| &p.view)
    }
}
