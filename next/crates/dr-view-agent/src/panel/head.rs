//! The panel's head, the shell's header slot ([`PanelHead`]). At its right
//! end, filled or not: the context ring, the two memories and 「历史」 (and,
//! filled, the right column's button). Before them, in a filled panel, the
//! book's conversations as the workspace's pills, in the order they were
//! begun, the lately and much used ones deeper ([`depth`]); after the last,
//! the `+` that begins another. The `+` opens into that one's pill; nothing
//! said and another one shown, it folds back; the first message sent, it is
//! the conversation's own pill, and a `+` stands after it.
//!
//! The narrow panel has the conversation's name in a row of its own under
//! the head ([`AgentPanel::title_row`]).
use super::*;

use gpui::{Bounds, Pixels};

use dr_ui::{
    anim::{self, Tween},
    components::{
        IconButton, Pill, PillGroup, PillRow, RowGlide, overlay, reveal_pill_at, side_sheet_header,
    },
    tokens::motion,
};

/// How many conversations have a pill; the others are in 「历史」.
const PILLS: usize = 12;
/// How much of a conversation's name its pill shows.
const PILL_NAME: usize = 14;
/// What the head's buttons leave of a narrow filled panel for the pills.
const PILLS_LEAST: f32 = 220.0;
const DAY_MS: f64 = 86_400_000.0;

/// How deep a conversation's pill is, from 0 to 1: half as deep for every
/// three days since it was last talked in, and deeper the more was said.
fn depth(messages: usize, last_ms: i64, now_ms: i64) -> f32 {
    let days = (now_ms - last_ms).max(0) as f64 / DAY_MS;
    let fresh = 0.5_f64.powf(days / 3.0);
    let said = ((messages as f64).ln_1p() / 41.0_f64.ln()).min(1.0);
    (fresh * (0.6 + 0.4 * said)) as f32
}

/// The row of pills: where it is scrolled to, and the conversation (or the
/// new one) whose pill was last brought into view in it.
#[derive(Default)]
pub(super) struct Pills {
    scroll: ScrollHandle,
    revealed: Option<Revealed>,
    /// How far the `+` has opened into the new conversation's pill.
    opened: Option<Tween>,
    /// Where the row was scrolled to when the `+` was pressed.
    glide: Option<f32>,
    /// The row on its way to the pill of the conversation chosen.
    slide: RowGlide,
    /// The conversation the last message sent began: its pill takes the
    /// place of the new one's.
    pub begun: Option<ConversationId>,
}

/// A pill brought into view: its conversation, how wide it was and how wide
/// the row. In another width it may be out of view again.
#[derive(Clone, PartialEq)]
struct Revealed {
    of: Option<ConversationId>,
    pill: Pixels,
    row: Pixels,
}

/// What was written in a conversation and not sent, while another one is
/// shown.
pub(super) struct Unsent {
    draft: Draft,
    attached: Vec<images::Attached>,
}

/// The conversation something was written in: none for a new one, which the
/// side chat of a conversation (`true`) is, too, until it is begun.
pub(super) type UnsentIn = (Option<ConversationId>, bool);

pub(super) fn cut(name: &str, most: usize) -> SharedString {
    if name.chars().count() <= most {
        return name.to_owned().into();
    }
    let mut out: String = name.chars().take(most).collect();
    out.push('…');
    out.into()
}

/// About how wide `words` are at `size`: a full-width character is one em.
fn width_of(words: &str, size: f32) -> f32 {
    words
        .chars()
        .map(|c| if c.is_ascii() { 0.56 } else { 1.0 })
        .sum::<f32>()
        * size
}

impl Pills {
    /// Brings the pill of the conversation shown into view, once for each
    /// width: the author may scroll it out again. `trailing`: the `+` is at
    /// the row's end.
    fn reveal(
        &mut self,
        now: Revealed,
        pill: Bounds<Pixels>,
        trailing: bool,
        window: &mut Window,
        cx: &App,
    ) {
        if self.glide.is_some() || now.row <= px(0.0) || self.revealed.as_ref() == Some(&now) {
            return;
        }
        // Another one chosen in the row as it was: the row slides there.
        let chosen = (self.revealed.replace(now.clone())).is_some_and(|was| was.of != now.of);
        let Some(x) = reveal_pill_at(&self.scroll, pill, false, trailing, cx) else {
            return;
        };
        if chosen && !Theme::of(window, cx).reduce_motion {
            self.slide.go(&self.scroll, x);
        } else {
            self.slide.stop();
            self.scroll.set_offset(gpui::point(px(x), px(0.0)));
        }
        window.request_animation_frame();
    }
}

impl AgentPanel {
    /// The way back over the conversation shown: to the comment it was
    /// opened from, or, for a side chat in the narrow panel, to its
    /// conversation.
    fn way_back(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.return_to_review.is_some() {
            return Some(
                PanelIconButton::new("agent-back-to-review", sand::Icon::ArrowBack)
                    .label(t(cx, dr_i18n::keys::v3_review::BACK_TO_REVIEW))
                    .on_click(cx.listener(|panel, _, window, cx| panel.back_to_review(window, cx)))
                    .into_any_element(),
            );
        }
        self.main_of()?;
        Some(
            div()
                .flex_none()
                .debug_selector(|| "agent-back-to-main".into())
                .child(
                    PanelIconButton::new("agent-back-to-main", sand::Icon::ArrowBack)
                        .label(t(cx, dr_i18n::keys::auth::BACK))
                        .on_click(cx.listener(|panel, _, _, cx| panel.back_to_main(cx))),
                )
                .into_any_element(),
        )
    }

    /// The row over the narrow panel's conversation: its name and the `+`.
    pub(super) fn title_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, r) = (theme.palette, theme.density.rail());
        let name = match self.renaming_field() {
            Some(field) => field,
            None => self.name_line(window, cx),
        };
        div()
            .debug_selector(|| "agent-title-row".into())
            .w_full()
            .flex_none()
            .px(px(r.pad_x))
            .py(px(4.0))
            .border_b(px(surface::HAIRLINE))
            .border_color(p.subtle_hairline())
            .flex()
            .items_center()
            .gap(px(r.item_gap))
            .children(self.way_back(cx))
            .child(name)
            .children(self.promote_button(cx))
            .child(self.plus(cx))
            .into_any_element()
    }

    /// The filled panel's conversations, for the head: the pills up to where
    /// its buttons begin.
    fn conversations_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let r = Theme::of(window, cx).density.rail();
        let back = self.way_back(cx);
        let name = match self.renaming_field() {
            Some(field) => field,
            None if self.return_to_review.is_some() => self.name_line(window, cx),
            None => {
                // The pills scroll on to the column's edge.
                let before = if back.is_some() { 0.0 } else { r.pad_x };
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(-before))
                    .relative()
                    .flex()
                    .items_center()
                    .child(self.pills(before, window, cx))
                    .child(dr_ui::touch::pans_sideways())
                    .into_any_element()
            }
        };
        div()
            .debug_selector(|| "agent-conversations".into())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(r.item_gap))
            .children(back)
            .child(name)
            // A phone's row is the pills'; the ring's card has it.
            .when(!dr_ui::touch::is_phone(cx), |el| {
                el.children(self.promote_button(cx))
            })
            .into_any_element()
    }

    /// The name of the conversation being typed.
    fn renaming_field(&self) -> Option<AnyElement> {
        let field = self.renaming.as_ref()?.field.clone();
        Some(
            div()
                .flex_1()
                .min_w_0()
                .max_w(px(420.0))
                .child(field)
                .into_any_element(),
        )
    }

    /// The `+`: a new conversation.
    fn plus(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_none()
            .debug_selector(|| "agent-new-chat".into())
            .child(
                IconButton::new("agent-new-chat", sand::Icon::Plus)
                    .label(t(cx, k::toolbar::NEW_TITLE))
                    .on_click(cx.listener(|panel, _, window, cx| panel.begin_new(window, cx))),
            )
            .into_any_element()
    }

    /// A new conversation, ready to be typed in; what was written for one
    /// before is still there.
    fn begin_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_conversation(cx);
        self.linked.update(cx, |field, cx| field.focus(window, cx));
    }

    /// The conversation the composer writes in now.
    pub(super) fn unsent_in(&self) -> UnsentIn {
        match &self.selected {
            Some(_) => (self.selected.clone(), false),
            None => (self.side_of.clone(), self.side_of.is_some()),
        }
    }

    /// Another conversation is about to be shown: what was written in this
    /// one and not sent stays with it.
    pub(super) fn keep_unsent(&mut self, cx: &mut Context<Self>) {
        let draft = self.composer_draft(cx);
        let bare = self.attached.is_empty();
        // A page's own words are not the author's: they wait in whichever
        // conversation is shown.
        if bare && (draft.text.trim().is_empty() || self.offered.as_ref() == Some(&draft.text)) {
            return;
        }
        let kept = Unsent {
            draft,
            attached: std::mem::take(&mut self.attached),
        };
        self.unsent.insert(self.unsent_in(), kept);
        self.linked.update(cx, |field, cx| field.set_text("", cx));
        self.clear_attached();
    }

    /// `text` and `images`, written in `at`, were sent after all, while
    /// another conversation was shown.
    pub(super) fn sent_unseen(
        &mut self,
        at: &UnsentIn,
        text: &str,
        images: &[String],
        cx: &mut Context<Self>,
    ) {
        let sent = |words: &str, attached: &[images::Attached]| {
            words == text && attached.iter().all(|a| images.contains(&a.image.sha256))
        };
        if self
            .unsent
            .get(at)
            .is_some_and(|kept| sent(&kept.draft.text, &kept.attached))
        {
            self.unsent.remove(at);
        } else if self.unsent_in() == *at && sent(&self.composer.read(cx).text(), &self.attached) {
            self.linked.update(cx, |field, cx| field.set_text("", cx));
            self.clear_attached();
        }
    }

    /// Puts what [`Self::keep_unsent`] kept back in the composer.
    pub(super) fn restore_unsent(&mut self, cx: &mut Context<Self>) {
        let at = self.unsent_in();
        let Some(Unsent { draft, attached }) = self.unsent.remove(&at) else {
            return;
        };
        self.linked
            .update(cx, |field, cx| field.set_draft(draft, cx));
        self.add_attached(attached, cx);
    }

    /// 「转为正式对话」, for a side chat something was asked in.
    fn promote_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.promotable()?;
        let id = self.sel("agent-promote");
        let selector = id.clone();
        Some(
            div()
                .flex_none()
                .debug_selector(move || selector)
                .child(
                    Button::new(
                        SharedString::from(id),
                        t(cx, dr_i18n::keys::agent_aside::PROMOTE),
                    )
                    .text()
                    .small()
                    .disabled(self.busy)
                    .on_click(cx.listener(|panel, _, _, cx| panel.promote(cx))),
                )
                .into_any_element(),
        )
    }

    /// The line over a side chat in the right column, as over the other
    /// pages opened there; none before it was asked anything.
    pub(super) fn side_header(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let button = self.promote_button(cx)?;
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let name = div()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_none()
                    .child(sand::icon(sand::Icon::Comment, 13.0, p.ink(2).solid())),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.secondary, s.line_caption)
                    .weight(weight::BOLD)
                    .text_color(p.ink(1).solid())
                    .child(self.side_name(cx)),
            )
            .into_any_element();
        Some(side_sheet_header(name, vec![button], window, cx))
    }

    /// The conversation's name; a press renames it.
    fn name_line(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let name: SharedString = match &self.return_to_review {
            Some(ret) => ret.title.clone().into(),
            // Over the list, not a conversation.
            None if self.show_list => t(cx, k::toolbar::HISTORY_TITLE),
            None if self.selected.is_none() && self.side_of.is_some() => {
                t(cx, dr_i18n::keys::agent_aside::SIDE)
            }
            None => self.current_title(cx),
        };
        let id = self
            .selected
            .clone()
            .filter(|_| self.return_to_review.is_none() && !self.show_list);
        div()
            .id("agent-head-title")
            .debug_selector(|| "agent-head-title".into())
            .flex_1()
            .min_w_0()
            .truncate()
            .py(px(2.))
            .rounded(px(radius::SM))
            .font_role(Role::Ui)
            .type_px(s.secondary, s.line_body)
            .weight(weight::MEDIUM)
            .text_color(p.ink(1).solid())
            .when_some(id, |el, id| {
                let title = name.to_string();
                el.ml(px(-4.))
                    .px(px(4.))
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .tooltip(tooltip(t(cx, k::toolbar::RENAME_TITLE)))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.begin_rename(id.clone(), title.clone(), window, cx);
                    }))
            })
            .child(name)
            .into_any_element()
    }

    /// How far the `+` has opened into the new conversation's pill now, 0
    /// to 1: it opens while one nothing was sent in is shown, or while what
    /// was written for it is kept, and folds back otherwise. The pill of the
    /// conversation the first message began takes its place at once.
    fn new_pill(&mut self, wanted: bool, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let reduce = Theme::of(window, cx).reduce_motion;
        let now = anim::now();
        let to = if wanted { 1.0 } else { 0.0 };
        let opened = self.pills.opened.get_or_insert_with(|| Tween::still(to));
        if wanted && opened.to == 0.0 {
            self.pills.glide = Some(f32::from(self.pills.scroll.offset().x));
        }
        if !wanted && self.pills.begun.is_some() && self.pills.begun == self.selected {
            self.pills.begun = None;
            opened.set(0.0);
        } else {
            opened.retarget_motion(to, now, motion::DOCK_PILL, reduce);
        }
        let (t, moving) = (opened.value(now), !opened.settled(now));
        // The row goes along to where the pill opens, at its end.
        if let Some(from) = self.pills.glide {
            let end = -f32::from(self.pills.scroll.max_offset().x);
            let x = from + (end - from) * t;
            self.pills
                .scroll
                .set_offset(gpui::point(px(x.min(0.0)), px(0.0)));
            if !moving {
                self.pills.glide = None;
            }
        }
        anim::keep_going(moving, window);
        t
    }

    /// The conversations as pills, in the order they were begun: a press
    /// shows one, a press on the one shown renames it.
    fn pills(&mut self, before: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::of(window, cx).palette;
        let known = self
            .selected
            .as_ref()
            .is_some_and(|id| self.conversations.iter().any(|c| c.id == *id));
        // Before the list was read for the first time nothing is new.
        let opened = if self.loading && self.conversations.is_empty() {
            0.0
        } else {
            self.new_pill(
                !known || self.unsent.contains_key(&(None, false)),
                window,
                cx,
            )
        };
        let most = f32::from(self.pills.scroll.max_offset().x);
        let sliding = self.pills.slide.step(&self.pills.scroll, most);
        anim::keep_going(sliding, window);
        let now = chrono::Utc::now().timestamp_millis();
        let mut shown: Vec<&ConversationSummary> = self
            .conversations
            .iter()
            .filter(|c| !c.origin.as_ref().is_some_and(|o| o.side))
            .take(PILLS)
            .collect();
        // The one shown has its pill whatever it is.
        if let Some(id) = &self.selected
            && !shown.iter().any(|c| c.id == *id)
            && let Some(own) = self.conversations.iter().find(|c| c.id == *id)
        {
            shown.push(own);
        }
        // An id says when its conversation was begun (UUID v7).
        shown.sort_by(|a, b| a.id.cmp(&b.id));
        let mut selected = self
            .selected
            .as_ref()
            .and_then(|id| shown.iter().position(|c| c.id == *id));
        let mut pills = Vec::with_capacity(shown.len() + 1);
        let mut ids: Vec<Option<(ConversationId, String)>> = Vec::new();
        let mark = |pill: Pill, depth: f32| {
            let color = p.page.mix(p.ink(2), 0.3 + 0.7 * depth);
            pill.mark(sand::Kind::Chapter(0), Some(color))
        };
        for conversation in shown {
            let name = shown_title(conversation, usize::MAX, cx);
            let label = if name.is_empty() {
                t(cx, k::history::UNTITLED)
            } else {
                shown_title(conversation, PILL_NAME, cx)
            };
            let depth = depth(
                conversation.message_count,
                conversation.last_created_ms,
                now,
            );
            pills.push(mark(
                Pill::new(label).key(conversation.id.to_string()),
                depth,
            ));
            ids.push(Some((conversation.id.clone(), name.to_string())));
        }
        let new = opened > 0.0;
        if new {
            let name = if self.side_of.is_some() {
                dr_i18n::keys::agent_aside::SIDE
            } else {
                k::NEW_CONVERSATION
            };
            pills.push(mark(
                Pill::new(t(cx, name))
                    .key("new")
                    .out_of(sand::Icon::Plus, opened),
                1.0,
            ));
            ids.push(None);
            if !known {
                selected = Some(ids.len() - 1);
            }
        }
        let selected = selected.unwrap_or(usize::MAX);
        let panel = cx.weak_entity();
        let (scroll, shown) = (self.pills.scroll.clone(), panel.clone());
        let group = PillGroup::new("agent-sessions", pills, selected)
            .scrolled_by(&self.pills.scroll)
            .map_pill(move |i, pill, el| {
                let selector = format!(
                    "agent-session-{}",
                    pill.key.as_ref().map_or("", |key| key.as_ref())
                );
                let (scroll, panel) = (scroll.clone(), shown.clone());
                el.debug_selector(move || selector)
                    .when(i == selected, |el| {
                        el.child(
                            gpui::canvas(
                                move |bounds, window, cx| {
                                    let _ = panel.update(cx, |panel, cx| {
                                        panel.pills.reveal(
                                            Revealed {
                                                of: panel.selected.clone(),
                                                pill: bounds.size.width.round(),
                                                row: scroll.bounds().size.width.round(),
                                            },
                                            bounds,
                                            !new,
                                            window,
                                            cx,
                                        )
                                    });
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                    })
            })
            .on_change(move |i, window, cx| {
                let _ = panel.update(cx, |panel, cx| match ids[i].clone() {
                    Some((id, name)) if panel.selected.as_ref() == Some(&id) => {
                        panel.begin_rename(id, name, window, cx);
                    }
                    Some((id, _)) => panel.select_conversation(id, cx),
                    // The new one, left with something written for it.
                    None if panel.selected.is_some() => panel.begin_new(window, cx),
                    None => {}
                });
            });
        PillRow::new("agent-session-pills", &self.pills.scroll, group)
            .before(before)
            .trailing((!new).then(|| self.plus(cx)))
            .into_any_element()
    }
}

pub struct PanelHead {
    panel: Entity<AgentPanel>,
    _sub: Option<Subscription>,
}
impl PanelHead {
    pub fn new(panel: Entity<AgentPanel>) -> Self {
        Self { panel, _sub: None }
    }

    pub fn new_observed(panel: Entity<AgentPanel>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&panel, |_, _, cx| cx.notify());
        Self {
            panel,
            _sub: Some(sub),
        }
    }
}
impl Render for PanelHead {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // An opened 0.1 conversation: the back arrow and its title only.
        if let Some(head) = old::head(&self.panel, window, cx) {
            return head;
        }
        let theme = Theme::of(window, cx);
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let state = self.panel.read(cx);
        let metrics = state.context_metrics();
        let left_out = state.left_out(cx);
        let aside_shown = state.columns(cx).map(|columns| columns.aside.is_some());
        // A phone's head has the pills beside the paper too, and the ring,
        // whose card has the rest.
        let phone = theme.touch();
        let conversations = (phone || aside_shown.is_some()).then(|| {
            self.panel
                .update(cx, |panel, cx| panel.conversations_row(window, cx))
        });
        let panel = self.panel.clone();
        let ring_panel = self.panel.clone();
        let aside_panel = self.panel.clone();
        let history_tip = t(cx, k::toolbar::HISTORY_TITLE);
        let bounds = overlay::use_bounds("agent-head-bounds", window, cx);
        let room = bounds
            .read(cx)
            .map_or(f32::MAX, |b| f32::from(b.size.width));

        let metrics = metrics.or(phone.then_some((0, 32_768, 0, 4_096, 3_276)));
        let ring_el: Option<AnyElement> =
            metrics.map(|(used, limit, percent, output_res, safety)| {
                let ring_color = if percent >= 88 {
                    p.danger.solid()
                } else if percent >= 70 {
                    p.warning.solid()
                } else {
                    p.accent.solid()
                };
                let tip = tf(
                    cx,
                    k::context::TOOLTIP,
                    &[
                        ("used", &format_compact_tokens(used)),
                        ("limit", &format_compact_tokens(limit)),
                        ("percent", &percent),
                        ("output", &format_compact_tokens(output_res)),
                        ("safety", &format_compact_tokens(safety)),
                    ],
                );
                let tip = match &left_out {
                    Some(left_out) => format!(
                        "{tip}
{left_out}"
                    )
                    .into(),
                    None => tip,
                };
                div()
                    .id("agent-context-ring")
                    .debug_selector(|| "agent-context-ring".into())
                    .role(gpui::Role::Button)
                    .aria_label(t(cx, k::context::PROGRESS_ARIA))
                    .flex_none()
                    .size(px(if phone { HIT } else { 24.0 }))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .when(!phone, |el| el.tooltip(tooltip(tip)))
                    .on_click(move |_, window, cx| {
                        ring_panel.update(cx, |p, cx| match phone {
                            true => p.open_phone_card(phone::Card::Index, window, cx),
                            false => p.toggle_context(cx),
                        });
                    })
                    .child(paint_context_ring(percent, p.hairline(), ring_color))
                    .into_any_element()
            });

        let memories = [
            (
                false,
                "agent-project-memory",
                t(cx, dr_i18n::keys::project_memory::TITLE),
                sand::Icon::OpenBook,
            ),
            (
                true,
                "agent-working-memory",
                t(cx, k::working_memory::TITLE),
                sand::Icon::StickyNote,
            ),
        ];
        let history = t(cx, k::toolbar::HISTORY);
        // On a phone 「历史」 and the model are a press away, beside the ring
        // (the author, 2026-12-27).
        let marks = phone
            .then(|| self.panel.update(cx, |panel, cx| panel.phone_marks(cx)))
            .into_iter()
            .flatten();
        // Where the words of the row do not fit (a narrow column in a
        // language of long ones), the memories are their marks.
        let words: f32 = memories
            .iter()
            .map(|(_, _, name, _)| name)
            .chain([&history])
            .map(|name| width_of(name, s.caption) + 14.0 + rail.item_gap)
            .sum();
        let ring_width = ring_el.as_ref().map_or(0.0, |_| 24.0 + rail.item_gap);
        let toggle_width = aside_shown.map_or(0.0, |_| 24.0 + rail.item_gap);
        // A filled one's pills keep room for one of them.
        let pills = aside_shown.map_or(0.0, |_| PILLS_LEAST + rail.item_gap);
        let fits = words + ring_width + toggle_width + pills - rail.item_gap <= room;
        let memories = (!phone).then(|| {
            memories.map(|(working, id, name, icon)| {
                let panel = self.panel.clone();
                let open = move |window: &mut Window, cx: &mut App| {
                    panel.update(cx, |p, cx| p.toggle_memory(working, window, cx));
                };
                if fits {
                    Button::new(id, name)
                        .text()
                        .small()
                        .on_click(move |_, window, cx| open(window, cx))
                        .into_any_element()
                } else {
                    PanelIconButton::new(id, icon)
                        .label(name)
                        .on_click(move |_, window, cx| open(window, cx))
                        .into_any_element()
                }
            })
        });
        div()
            .debug_selector(|| "agent-panel-head".into())
            .relative()
            .size_full()
            .flex()
            .items_center()
            .gap(px(rail.item_gap))
            .min_w_0()
            .child(overlay::probe(bounds))
            .child(match conversations {
                Some(row) => row,
                None => div().flex_1().min_w_0().into_any_element(),
            })
            // The last one's words end on the line of what is under them; the
            // room a press answers in hangs over the edge.
            .child(
                div()
                    .debug_selector(|| "agent-head-buttons".into())
                    .flex_none()
                    .mr(px(match aside_shown {
                        _ if phone => -rail.pad_x,
                        Some(_) => -4.0,
                        None => -7.0,
                    }))
                    .flex()
                    .items_center()
                    // A phone's are as wide as a finger each.
                    .gap(px(if phone { 0.0 } else { rail.item_gap }))
                    .children(marks)
                    .children(ring_el)
                    .children(memories.into_iter().flatten())
                    .when(!phone, |el| {
                        el.child(
                            Button::new("agent-chat-list", history)
                                .text()
                                .small()
                                .tooltip(history_tip)
                                .on_click(move |_, _, cx| {
                                    panel.update(cx, |p, cx| p.show_history(!p.show_list, cx))
                                }),
                        )
                    })
                    // The right column of a filled panel.
                    .when_some(aside_shown, |el, shown| {
                        el.child(
                            PanelIconButton::new(
                                "agent-aside-toggle",
                                if shown {
                                    sand::Icon::MoonRight
                                } else {
                                    sand::Icon::MoonRightHollow
                                },
                            )
                            .label(t(cx, dr_i18n::keys::agent_aside::PANEL))
                            .on_click(move |_, _, cx| {
                                aside_panel.update(cx, |p, cx| p.toggle_aside(cx));
                            }),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pill_fades_with_time_and_deepens_with_talk() {
        let now = 100 * 86_400_000_i64;
        let ago = |days: i64| now - days * 86_400_000;
        assert!(depth(40, now, now) > 0.99);
        assert!(depth(40, now, now) > depth(2, now, now));
        assert!(depth(2, now, now) > depth(40, ago(6), now));
        assert!(depth(200, ago(30), now) < 0.01);
        // A conversation from another device has no time here.
        assert!(depth(40, 0, now) < 0.01);
    }
}
