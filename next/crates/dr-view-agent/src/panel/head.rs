//! The panel's two rows of heading. The first is the shell's header slot
//! ([`PanelHead`]): the two memories, then the context ring and 「历史」 (and,
//! filled, the right column's button). The second is the panel's own, over
//! the conversation: its name, or in a filled panel the book's conversations
//! as the workspace's pills, the lately and much used ones deeper
//! ([`depth`]); after them the `+` that begins another, as the workspace's.
use super::*;

use dr_ui::components::{
    IconButton, Pill, PillGroup, PillRow, overlay, reveal_pill, side_sheet_header,
};

/// How many conversations have a pill; the others are in 「历史」.
const PILLS: usize = 12;
/// How much of a conversation's name its pill shows.
const PILL_NAME: usize = 14;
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
    pub revealed: Option<Option<ConversationId>>,
}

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

    /// The row over the conversation.
    pub(super) fn title_row(
        &mut self,
        filled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, r) = (theme.palette, theme.density.rail());
        let back = self.way_back(cx);
        let renaming = self.renaming.as_ref().map(|r| r.field.clone());
        let pills = filled && renaming.is_none() && self.return_to_review.is_none();
        let name: AnyElement = if let Some(field) = renaming {
            div()
                .flex_1()
                .min_w_0()
                .max_w(px(420.0))
                .child(field)
                .into_any_element()
        } else if pills {
            // The `+` stands after the last pill, and at the end of the row
            // where they do not all fit.
            // The pills scroll on to the column's edge.
            let before = if back.is_some() { 0.0 } else { r.pad_x };
            div()
                .flex_1()
                .min_w_0()
                .ml(px(-before))
                .flex()
                .items_center()
                .child(self.pills(before, window, cx))
                .into_any_element()
        } else {
            self.name_line(window, cx)
        };
        div()
            .debug_selector(|| "agent-title-row".into())
            .w_full()
            .flex_none()
            .px(px(r.pad_x))
            .py(px(if filled { r.pad_y } else { 4.0 }))
            .border_b(px(surface::HAIRLINE))
            .border_color(if filled {
                p.hairline()
            } else {
                p.subtle_hairline()
            })
            .flex()
            .items_center()
            .gap(px(r.item_gap))
            .children(back)
            .child(name)
            .children(self.promote_button(cx))
            .when(!pills, |el| el.child(self.plus(cx)))
            .into_any_element()
    }

    /// The `+`: a new conversation.
    fn plus(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_none()
            .debug_selector(|| "agent-new-chat".into())
            .child(
                IconButton::new("agent-new-chat", sand::Icon::Plus)
                    .label(t(cx, k::toolbar::NEW_TITLE))
                    .on_click(cx.listener(|panel, _, _, cx| panel.new_conversation(cx))),
            )
            .into_any_element()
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

    /// The conversations as pills, the latest first: a press shows one, a
    /// press on the one shown renames it.
    fn pills(&self, before: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::of(window, cx).palette;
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
        let known = self
            .selected
            .as_ref()
            .and_then(|id| shown.iter().position(|c| c.id == *id));
        let mut pills = Vec::with_capacity(shown.len() + 1);
        let mut depths = Vec::with_capacity(shown.len() + 1);
        let mut ids: Vec<Option<(ConversationId, String)>> = Vec::new();
        // A conversation nothing was said in yet.
        if known.is_none() {
            let name = if self.side_of.is_some() {
                dr_i18n::keys::agent_aside::SIDE
            } else {
                k::NEW_CONVERSATION
            };
            pills.push(Pill::new(t(cx, name)).key("new"));
            depths.push(1.0);
            ids.push(None);
        }
        for conversation in shown {
            let name = shown_title(conversation, usize::MAX, cx);
            let label = if name.is_empty() {
                t(cx, k::history::UNTITLED)
            } else {
                shown_title(conversation, PILL_NAME, cx)
            };
            pills.push(Pill::new(label).key(conversation.id.to_string()));
            depths.push(depth(
                conversation.message_count,
                conversation.last_created_ms,
                now,
            ));
            ids.push(Some((conversation.id.clone(), name.to_string())));
        }
        let pills: Vec<Pill> = pills
            .into_iter()
            .zip(depths)
            .map(|(pill, depth)| {
                let color = p.page.mix(p.accent, 0.3 + 0.7 * depth);
                pill.mark(sand::Kind::Chapter(0), Some(color))
            })
            .collect();
        let selected = known.map_or(0, |at| if ids[0].is_none() { at + 1 } else { at });
        let panel = cx.weak_entity();
        let reveal = (self.pills.revealed.as_ref() != Some(&self.selected)).then(|| {
            let (scroll, panel) = (self.pills.scroll.clone(), cx.weak_entity());
            (scroll, panel, self.selected.clone())
        });
        let group = PillGroup::new("agent-sessions", pills, selected)
            .map_pill(move |i, pill, el| {
                let selector = format!(
                    "agent-session-{}",
                    pill.key.as_ref().map_or("", |key| key.as_ref())
                );
                el.debug_selector(move || selector).when_some(
                    reveal.clone().filter(|_| i == selected),
                    |el, (scroll, panel, id)| {
                        el.child(
                            gpui::canvas(
                                move |bounds, window, cx| {
                                    if reveal_pill(&scroll, bounds, false, true) {
                                        window.request_animation_frame();
                                    }
                                    if scroll.bounds().size.width > px(0.) {
                                        let _ = panel.update(cx, |panel, _| {
                                            panel.pills.revealed = Some(id);
                                        });
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                    },
                )
            })
            .on_change(move |i, window, cx| {
                let Some((id, name)) = ids[i].clone() else {
                    return;
                };
                let _ = panel.update(cx, |panel, cx| {
                    if panel.selected.as_ref() == Some(&id) {
                        panel.begin_rename(id, name, window, cx);
                    } else {
                        panel.select_conversation(id, cx);
                    }
                });
            });
        PillRow::new("agent-session-pills", &self.pills.scroll, group)
            .before(before)
            .trailing(Some(self.plus(cx)))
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
        let aside_shown = state.columns(cx).map(|columns| columns.aside.is_some());
        let panel = self.panel.clone();
        let ring_panel = self.panel.clone();
        let aside_panel = self.panel.clone();
        let history_tip = t(cx, k::toolbar::HISTORY_TITLE);
        let bounds = overlay::use_bounds("agent-head-bounds", window, cx);
        let room = bounds
            .read(cx)
            .map_or(f32::MAX, |b| f32::from(b.size.width));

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
                div()
                    .id("agent-context-ring")
                    .debug_selector(|| "agent-context-ring".into())
                    .role(gpui::Role::Button)
                    .aria_label(t(cx, k::context::PROGRESS_ARIA))
                    .flex_none()
                    .size(px(24.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .tooltip(tooltip(tip))
                    .on_click(move |_, _, cx| {
                        ring_panel.update(cx, |p, cx| p.toggle_context(cx));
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
        let fits = words + ring_width + toggle_width - rail.item_gap <= room;
        let memories = memories.map(|(working, id, name, icon)| {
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
            // Words stand on the line of what is under them; the room a
            // press answers in hangs over the edge.
            .child(
                div()
                    .flex_none()
                    .ml(px(if fits { -7.0 } else { -4.0 }))
                    .flex()
                    .items_center()
                    .gap(px(rail.item_gap))
                    .children(memories),
            )
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .flex_none()
                    .mr(px(if aside_shown.is_some() { -4.0 } else { -7.0 }))
                    .flex()
                    .items_center()
                    .gap(px(rail.item_gap))
                    .children(ring_el)
                    .child(
                        Button::new("agent-chat-list", history)
                            .text()
                            .small()
                            .tooltip(history_tip)
                            .on_click(move |_, _, cx| {
                                panel.update(cx, |p, cx| p.show_history(!p.show_list, cx))
                            }),
                    )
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
