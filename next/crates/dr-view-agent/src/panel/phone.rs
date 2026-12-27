//! The panel on a phone (the prototype the author approved on 2026-12-25;
//! `docs/rust-rewrite/phone.md`). There is one column, beside the paper or
//! filled: the conversations' pills and the context ring over it, the
//! conversation, the composer in one row.
//!
//! What stands beside the conversation on a desktop is in the ring's card:
//! the context, what the conversation points at, its side chats and the two
//! memories. A row opens its page in the card, with a way back. 「历史」 and
//! the model have a button each beside the ring, and open in the same card.
//! What shows at a reply's end under a pointer is in the card of a held
//! message.
use std::cell::Cell;

use super::*;

use dr_i18n::keys::agent_aside as ka;
use dr_ui::components::{MenuItem, menu, scroll_y};
use dr_ui::touch;

/// A page of the ring's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Index,
    Context,
    References,
    Side,
    Project,
    Working,
    History,
    Model,
}

#[derive(Default)]
pub(super) struct PhoneAgent {
    card: Option<Card>,
    /// The turn whose message is held.
    held: Option<(String, u32)>,
    /// The composer past [`FIELD_ROWS`], and where its caret was brought
    /// into view last.
    field: ScrollHandle,
    caret: Cell<Option<usize>>,
}

/// The most of a long message the composer shows; the rest scrolls in it.
const FIELD_ROWS: f32 = 5.0;
/// The framed field's own room over and under its text.
const FIELD_PAD: f32 = 10.0;

impl AgentPanel {
    /// The page of the ring's card that is open: a memory whoever opened it.
    pub fn phone_card(&self) -> Option<Card> {
        match self.continuity.shown {
            Some(true) => Some(Card::Working),
            Some(false) => Some(Card::Project),
            None => self.phone.card,
        }
    }

    pub fn open_phone_card(&mut self, card: Card, window: &mut Window, cx: &mut Context<Self>) {
        match card {
            // The memories come and go with their views.
            Card::Project | Card::Working => self.memory(card == Card::Working, window, cx),
            Card::History => self.show_history(true, cx),
            _ => self.phone.card = Some(card),
        }
        cx.notify();
    }

    /// 「历史」 as its button opens and closes it elsewhere.
    pub(super) fn phone_history(&mut self, show: bool) {
        self.show_list = false;
        self.phone.card = show.then_some(Card::History);
    }

    /// The card goes; `false` while a memory in it is being written.
    pub(super) fn close_phone_card(&mut self, cx: &mut Context<Self>) -> bool {
        if self.memory_is_edited(cx) {
            return false;
        }
        if self.continuity.shown.is_some() {
            self.close_memory(cx);
        }
        self.phone.card = None;
        self.phone.held = None;
        cx.notify();
        true
    }

    /// From a page back to the card's rows.
    fn phone_back(&mut self, cx: &mut Context<Self>) {
        if self.close_phone_card(cx) {
            self.phone.card = Some(Card::Index);
        }
    }

    /// The card, on the page it is on.
    pub(super) fn phone_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !touch::is_phone(cx) {
            return None;
        }
        let (id, content) = if let Some((session, turn)) = self.phone.held.clone() {
            ("agent-held", self.held_rows(&session, turn, window, cx)?)
        } else {
            let content = match self.phone_card()? {
                Card::Index => self.phone_index(window, cx),
                card => self.phone_page(card, window, cx),
            };
            ("agent-card", content)
        };
        let panel = cx.weak_entity();
        let close: touch::Close = Rc::new(move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.close_phone_card(cx));
        });
        Some(touch::sheet(id, content, close, window, cx))
    }

    /// 「历史」 and 「模型与推理」, before the ring: a side chat runs with what
    /// its conversation is set to, and there is none while no model is
    /// connected.
    pub(super) fn phone_marks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut cards = vec![(Card::History, sand::Icon::Rotate, k::toolbar::HISTORY)];
        if self.beside.is_none() && self.model_name(cx).is_some() {
            cards.push((Card::Model, sand::Icon::DharmaWheel, k::config::TITLE));
        }
        let mark = |(card, icon, name)| {
            let id = match card {
                Card::Model => "agent-head-model",
                _ => "agent-head-history",
            };
            div()
                .debug_selector(move || id.into())
                .flex_none()
                .child(
                    // Bare, as the ring beside them is.
                    dr_ui::components::IconButton::new(id, icon)
                        .in_tray()
                        .across(HIT)
                        .label(t(cx, name))
                        .on_click(cx.listener(move |panel, _, window, cx| {
                            if card == Card::Model {
                                panel.ask_models(cx);
                            }
                            panel.open_phone_card(card, window, cx);
                        })),
                )
                .into_any_element()
        };
        cards.into_iter().map(mark).collect()
    }

    fn phone_index(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::of(window, cx).palette;
        self.want_references(cx);
        let percent = (self.context_metrics()).map(|(_, _, percent, _, _)| format!("{percent}%"));
        let count = |n: usize| (n > 0).then(|| n.to_string());
        let references = count(self.aside.rows.as_ref().map_or(0, |rows| rows.len()));
        let sides = self.side_chats().count();
        let no_side = sides == 0 && !self.can_have_side();
        let rows = [
            (
                Card::Context,
                sand::Icon::Layers,
                t(cx, ka::CONTEXT),
                percent,
            ),
            (
                Card::References,
                sand::Icon::KnotLinks,
                t(cx, ka::REFERENCES),
                references,
            ),
            (
                Card::Side,
                sand::Icon::Comment,
                t(cx, ka::SIDE),
                count(sides),
            ),
            (
                Card::Project,
                sand::Icon::Books,
                t(cx, dr_i18n::keys::project_memory::TITLE),
                None,
            ),
            (
                Card::Working,
                sand::Icon::FileText,
                t(cx, k::working_memory::TITLE),
                None,
            ),
        ];
        let mut list = div().py(px(6.0)).flex().flex_col();
        for (card, icon, name, trailing) in rows {
            let row = MenuItem::new(card_id(card), icon, name)
                .disabled(card == Card::Side && no_side)
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.open_phone_card(card, window, cx);
                }));
            list = list.child(match trailing {
                Some(words) => row.trailing(words),
                None => row,
            });
        }
        if self.promotable().is_some() {
            let row = MenuItem::new(
                "agent-card-promote",
                sand::Icon::SealFork,
                t(cx, ka::PROMOTE),
            )
            .disabled(self.busy)
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.close_phone_card(cx);
                panel.promote(cx);
            }));
            list = list.child(menu::separator(p)).child(row);
        }
        list.into_any_element()
    }

    fn phone_page(
        &mut self,
        card: Card,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let title = t(
            cx,
            match card {
                Card::Index | Card::Context => ka::CONTEXT,
                Card::References => ka::REFERENCES,
                Card::Side => ka::SIDE,
                Card::Project => dr_i18n::keys::project_memory::TITLE,
                Card::Working => k::working_memory::TITLE,
                Card::History => k::toolbar::HISTORY,
                Card::Model => k::config::TITLE,
            },
        );
        // Opened by a button of its own, it has nothing to go back to.
        let back = !matches!(card, Card::History | Card::Model);
        let head = div()
            .flex_none()
            .h(px(r.head_height))
            .px(px(if back { 6.0 } else { r.pad_x }))
            .flex()
            .items_center()
            .gap(px(r.item_gap))
            .when(back, |el| {
                el.child(
                    dr_ui::components::IconButton::new("agent-card-back", sand::Icon::ArrowBack)
                        .across(HIT)
                        .label(t(cx, dr_i18n::keys::auth::BACK))
                        .on_click(cx.listener(|panel, _, _, cx| panel.phone_back(cx))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.body, s.line_body)
                    .weight(weight::BOLD)
                    .text_color(p.ink(1).solid())
                    .child(title),
            );
        // The memories lay themselves out in a room they are given.
        let room = (f32::from(window.viewport_size().height)
            - touch::head(cx)
            - touch::foot(cx)
            - r.head_height
            - 24.0)
            .clamp(160.0, 480.0);
        let given = |view: AnyElement| {
            div()
                .w_full()
                .h(px(room))
                .min_h_0()
                .px(px(r.pad_x))
                .pb(px(r.pad_y))
                .child(view)
                .into_any_element()
        };
        let padded = |inner: AnyElement| {
            div()
                .px(px(r.pad_x))
                .pb(px(r.pad_y))
                .child(inner)
                .into_any_element()
        };
        let body = match card {
            Card::Index => div().into_any_element(),
            Card::Context if self.context_metrics().is_none() => padded(
                EmptyState::new("agent-context-empty", t(cx, ka::NO_CONTEXT))
                    .icon(sand::Icon::OpenBook)
                    .into_any_element(),
            ),
            Card::Context => padded(self.context_body(window, cx)),
            Card::References => self.render_references(window, cx),
            Card::Side => self.phone_sides(cx),
            Card::Project => self
                .continuity
                .project
                .clone()
                .map_or_else(|| div().into_any_element(), |v| given(v.into_any_element())),
            Card::Working => self
                .continuity
                .working
                .clone()
                .map_or_else(|| div().into_any_element(), |v| given(v.into_any_element())),
            Card::History => padded(self.history(window, cx)),
            Card::Model => self.model_page(&theme, cx),
        };
        let selector = format!("{}-page", card_id(card));
        div()
            .debug_selector(move || selector)
            .flex()
            .flex_col()
            .child(head)
            .child(body)
            .into_any_element()
    }

    /// The conversation's side chats, and another one.
    fn phone_sides(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().pb(px(6.0)).flex().flex_col();
        if self.can_have_side() {
            list = list.child(
                MenuItem::new(
                    "agent-card-new-side",
                    sand::Icon::CommentPlus,
                    t(cx, ka::NEW_SIDE),
                )
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.close_phone_card(cx);
                    panel.start_side(None, window, cx);
                })),
            );
        }
        let sides: Vec<_> = (self.side_chats())
            .map(|side| {
                let name = dr_shell::review_agent::clean_conversation_title(&side.title).trim();
                (side.id.clone(), name.to_owned())
            })
            .collect();
        for (id, name) in sides {
            let name = if name.is_empty() {
                t(cx, ka::SIDE)
            } else {
                name.into()
            };
            let row = SharedString::from(format!("agent-card-side-{id}"));
            list = list.child(MenuItem::new(row, sand::Icon::Comment, name).on_click(
                cx.listener(move |panel, _, _, cx| panel.select_conversation(id.clone(), cx)),
            ));
        }
        list.into_any_element()
    }

    /// Laid over what a turn that is over said: held, its card opens.
    pub(super) fn hold_turn(
        &self,
        session: &str,
        turn: u32,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !touch::is_phone(cx) {
            return None;
        }
        let over = self.snapshot.as_ref().is_none_or(|snapshot| {
            let mut runs = snapshot.runs.iter();
            !runs.any(|run| run.session == session && run.turn == turn && !run.state.is_terminal())
        });
        let (panel, at) = (cx.weak_entity(), (session.to_owned(), turn));
        over.then(|| {
            touch::on_hold(move |_, _, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.phone.held = Some(at.clone());
                    cx.notify();
                });
            })
        })
    }

    /// What can be done from the turn held, and what it took.
    fn held_rows(
        &self,
        session: &str,
        turn: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let ends = self.reply_ends(session, turn);
        let at = (session.to_owned(), turn);
        let mut list = div().py(px(6.0)).flex().flex_col();
        let mut any = false;
        let mut row = |name: &str, icon, label, run: ReplyAct| {
            any = true;
            let at = at.clone();
            MenuItem::new(
                SharedString::from(format!("agent-held-{name}")),
                icon,
                t(cx, label),
            )
            .on_click(cx.listener(move |panel, _, window, cx| {
                panel.phone.held = None;
                run(panel, at.clone(), window, cx);
                cx.notify();
            }))
        };
        if ends.branch {
            list = list.child(row(
                "branch",
                sand::Icon::SealFork,
                ka::BRANCH_HERE,
                |panel, (session, turn), _, cx| panel.branch_here(session, turn, cx),
            ));
        }
        if ends.rewind {
            list = list.child(row(
                "rewind",
                sand::Icon::Rotate,
                ka::REWIND_HERE,
                |panel, (session, turn), _, cx| panel.rewind_here(session, turn, cx),
            ));
        }
        if ends.branch {
            list = list.child(row(
                "side",
                sand::Icon::CommentPlus,
                ka::ASK_SIDE,
                |panel, at, window, cx| panel.start_side_at(Some(at), None, window, cx),
            ));
        }
        let took = (self.snapshot.as_ref())
            .and_then(|snapshot| {
                let mut runs = snapshot.runs.iter();
                runs.find(|run| run.session == session && run.turn == turn)
            })
            .and_then(|run| self.took(run, true, cx));
        if let Some(took) = took {
            if any {
                list = list.child(menu::separator(p));
            }
            any = true;
            list = list.child(
                div()
                    .debug_selector(|| "agent-held-usage".into())
                    .px(px(menu_inset()))
                    .py(px(10.0))
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(text::wrapped(took.line)),
            );
        }
        any.then(|| list.into_any_element())
    }

    /// The composer, no taller than [`FIELD_ROWS`]: a long message scrolls in
    /// it, along with its caret.
    pub(super) fn phone_field(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = Theme::of(window, cx).scale.line_body;
        let panel = cx.weak_entity();
        let follow = canvas(
            move |_, window, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    let field = panel.composer.read(cx);
                    let at = field.composer().cursor();
                    if panel.phone.caret.replace(Some(at)) == Some(at) {
                        return;
                    }
                    let (Some(caret), scroll) = (field.offset_bounds(at), &panel.phone.field)
                    else {
                        return;
                    };
                    let room = scroll.bounds();
                    let over = (room.top() + px(FIELD_PAD) - caret.top()).max(px(0.0));
                    let under = (caret.bottom() + px(FIELD_PAD) - room.bottom()).max(px(0.0));
                    if over > px(0.0) || under > px(0.0) {
                        let offset = scroll.offset();
                        scroll.set_offset(point(offset.x, offset.y + over - under));
                        window.request_animation_frame();
                    }
                });
            },
            |_, _, _, _| {},
        );
        scroll_y(SharedString::from(self.sel("agent-composer-scroll")))
            .w_full()
            .min_h(px(HIT))
            .max_h(px(row * FIELD_ROWS + FIELD_PAD * 2.0))
            .rounded(px(radius::SHEET))
            .track_scroll(&self.phone.field)
            .child(self.linked.clone())
            .child(follow.absolute().size_0())
            .into_any_element()
    }
}

type ReplyAct = fn(&mut AgentPanel, (String, u32), &mut Window, &mut Context<AgentPanel>);

fn menu_inset() -> f32 {
    use dr_ui::tokens::metrics::menu as m;
    m::ROW_INSET + m::ROW_PAD_X
}

fn card_id(card: Card) -> &'static str {
    match card {
        Card::Index => "agent-card-index",
        Card::Context => "agent-card-context",
        Card::References => "agent-card-references",
        Card::Side => "agent-card-side",
        Card::Project => "agent-card-project",
        Card::Working => "agent-card-working",
        Card::History => "agent-card-history",
        Card::Model => "agent-card-model",
    }
}
