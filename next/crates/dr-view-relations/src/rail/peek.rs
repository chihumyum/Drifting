//! The filled graph's detail card (r1206, the author's fifth point: 「右栏关系
//! 铺满时，点图上的名字，右侧弹出同一张详情卡、能按「编辑」展开成 sheet 快速
//! 编辑，和左栏白板、群岛一致」).
//!
//! While 「关系」 fills the workspace, a click on a name in the graph opens
//! the shared card (`dr_view_peek`) over the graph's top right, as a click
//! on a board or an island card does: its relations, what it is often named
//! with, 「编辑」 growing it into a sheet with the entry's page. It behaves
//! as theirs does: the same click closes it, a click on another name moves
//! it, blank paper leaves it open, Esc takes away one layer (the sheet,
//! then the card) before the fill, a double click opens the entry in a tab,
//! a drag is no click. The name it is open on is drawn selected. Leaving
//! the fill closes it.
use std::rc::Rc;

use dr_shell::book::Book;
use dr_shell::pages::PageViewHost;
use dr_view_peek::{EntryPeek, Facts, Graph, PeekEvent, PeekMode};
use gpui::{App, AppContext as _, Context, Entity, Subscription};

use super::{OpenEntry, RelationsRail};

pub(crate) struct RailPeek {
    pub(crate) view: Entity<EntryPeek>,
    /// The relations and paragraph counts, read for this book snapshot.
    graph: Option<(Rc<Book>, Rc<Graph>)>,
    _sub: Subscription,
}

impl RelationsRail {
    /// The library and book the card's sheet opens pages in.
    fn page_host(&self) -> Option<PageViewHost> {
        Some(PageViewHost {
            workspace: self.shell.clone(),
            library: self.lib.clone()?,
            book_id: self.book.id.clone(),
            book: self.book.clone(),
        })
    }

    /// The card of a rail with a library; `None` without one (a click on a
    /// name then opens the entry, as before).
    pub(super) fn make_peek(&self, cx: &mut Context<Self>) -> Option<RailPeek> {
        let host = self.page_host()?;
        let view = cx.new(|cx| EntryPeek::new(Some(host), cx));
        let sub = cx.subscribe(
            &view,
            |this: &mut RelationsRail, _, event, cx| match event {
                PeekEvent::Pick(id) => this.show_peek(id, cx),
                // Back on the card: its relations and counts as they are now.
                PeekEvent::Mode(PeekMode::Peek) => this.refresh_peek(true, cx),
                PeekEvent::Mode(_)
                | PeekEvent::Placement(_)
                | PeekEvent::Resized
                | PeekEvent::Closed => {
                    this.notify_graph(cx);
                    cx.notify();
                }
            },
        );
        Some(RailPeek {
            view,
            graph: None,
            _sub: sub,
        })
    }

    fn peek_facts(&mut self, id: &str, fresh: bool) -> Option<Facts> {
        let book = self.book.clone();
        let library = self.lib.clone()?;
        let peek = self.peek.as_mut()?;
        let stale = peek
            .graph
            .as_ref()
            .is_none_or(|(read, _)| fresh && !Rc::ptr_eq(read, &book));
        if stale {
            let graph = Graph::load(&library, &book.id);
            peek.graph = Some((book.clone(), Rc::new(graph)));
        }
        let graph = peek.graph.as_ref().map(|(_, g)| g.clone())?;
        Facts::of(&book, id, &graph, &|_| true)
    }

    /// What a single click on a name does: the card when the rail has one,
    /// else the entry opens. Checked against the book it was made for, as
    /// [`Self::entry_opener`].
    pub(crate) fn name_picker(&self, cx: &Context<Self>) -> OpenEntry {
        if self.peek.is_none() {
            return self.entry_opener(cx);
        }
        let rail = cx.weak_entity();
        let epoch = self.epoch;
        Rc::new(move |id, _, cx| {
            if let Some(rail) = rail.upgrade() {
                rail.update(cx, |rail, cx| {
                    if rail.epoch == epoch && rail.owns_shell(cx) {
                        rail.toggle_peek(id, cx);
                    }
                });
            }
        })
    }

    /// Defers notifying `RelationGraph` so clicks inside `RelationGraph`'s own
    /// mouse listener never trigger a re-entrant `Entity::update` panic.
    fn notify_graph(&self, cx: &mut Context<Self>) {
        let graph = self.graph.clone();
        cx.defer(move |cx| {
            graph.update(cx, |_, cx| cx.notify());
        });
    }

    /// A single click on name `id`: opens its card, or closes the card
    /// when it is already open on `id`.
    pub fn toggle_peek(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.peek.as_ref().map(|p| p.view.clone()) else {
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
            self.notify_graph(cx);
            cx.notify();
            return;
        }
        self.show_peek(id, cx);
    }

    /// Opens the card on `id` (the sheet, when it is open, follows).
    fn show_peek(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(facts) = self.peek_facts(id, true) else {
            return;
        };
        if let Some(peek) = &self.peek {
            peek.view.update(cx, |peek, cx| peek.show(facts, cx));
        }
        self.notify_graph(cx);
        cx.notify();
    }

    /// The book changed: the card follows it (another book closes it).
    /// While the sheet is open the card is out of sight, so its counts are
    /// read again only once the sheet closes (`fresh`), not on every
    /// keystroke in the sheet.
    pub(super) fn refresh_peek(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(view) = self.peek.as_ref().map(|p| p.view.clone()) else {
            return;
        };
        let host = self.page_host();
        view.update(cx, |peek, cx| peek.set_host(host, cx));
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

    /// Esc on the filled graph: the sheet shrinks to the card, the card
    /// closes. Whether there was one to take away.
    pub fn dismiss_peek(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.peek.as_ref().map(|p| p.view.clone()) else {
            return false;
        };
        let done = view.update(cx, |peek, cx| peek.dismiss_one_layer(cx));
        if done {
            self.notify_graph(cx);
            cx.notify();
        }
        done
    }

    /// The graph went (the fill left, or narrowed past it): so does the card.
    pub(super) fn close_peek(&mut self, cx: &mut Context<Self>) {
        if let Some(peek) = &self.peek {
            peek.view.update(cx, |peek, cx| peek.close(cx));
        }
    }

    /// The entry the graph's detail card is open on.
    pub fn peeked(&self, cx: &App) -> Option<String> {
        self.peek
            .as_ref()
            .and_then(|p| p.view.read(cx).subject().map(str::to_owned))
    }

    /// The graph's detail card, for the graph to draw and for tests.
    pub fn peek(&self) -> Option<&Entity<EntryPeek>> {
        self.peek.as_ref().map(|p| &p.view)
    }
}
