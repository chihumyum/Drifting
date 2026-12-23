//! Agent Fill mode ("Agent Rewind"): chronological visual timeline of past
//! Agent turns, edited targets, and direct Snapshot History rewind actions
//! shown beside the active chat when the right sidebar fills the workspace.

use std::collections::HashMap;

use dr_agent::ContentBlock;
use dr_i18n::keys;
use dr_i18n::keys::agent_panel as k;
use dr_shell::strings::{t, tf};
use dr_ui::{
    Theme,
    components::{Button, EmptyState, PanelIconButton, SectionHeader, paper, scroll_y},
    fonts::{Role, weight},
    sand,
    style::DrStyled as _,
    tokens::{radius, surface},
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::{AgentPanel, format_compact_tokens, format_duration_ms};
use crate::{
    data::{self, ChangeTarget},
    state::{ConversationSummary, MessageContent, RunSnapshot},
};

struct RewindTurn {
    index: usize,
    session: String,
    turn: u32,
    prompt: String,
    reply: String,
    duration: Option<String>,
    tool_count: usize,
    tokens: u64,
    targets: Vec<ChangeTarget>,
}

fn excerpt(raw: &str, max_chars: usize) -> String {
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut out: String = first_line.chars().take(max_chars).collect();
    if first_line.chars().count() > max_chars {
        out.push('…');
    }
    out
}

impl AgentPanel {
    fn rewind_turns(&self) -> Vec<RewindTurn> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let runs_by_session: HashMap<&str, &RunSnapshot> = snapshot
            .runs
            .iter()
            .map(|r| (r.session.as_str(), r))
            .collect();

        // Collect chronological (session, turn) keys in order of appearance.
        let mut order: Vec<(String, u32)> = Vec::new();
        let mut prompts: HashMap<(String, u32), String> = HashMap::new();
        let mut replies: HashMap<(String, u32), String> = HashMap::new();

        for msg in &snapshot.messages {
            let key = (msg.session.clone(), msg.turn);
            if !order.contains(&key) {
                order.push(key.clone());
            }
            match &msg.content {
                MessageContent::User { text, .. } => {
                    let clean = dr_shell::review_agent::parse_comment_user_message(text)
                        .map(|(_, body)| if body.is_empty() { text.as_str() } else { body })
                        .unwrap_or(text.as_str());
                    prompts.entry(key).or_insert_with(|| excerpt(clean, 88));
                }
                MessageContent::Assistant { message } => {
                    let text = message
                        .blocks
                        .iter()
                        .find_map(|b| match b {
                            ContentBlock::Text { text, .. } if !text.trim().is_empty() => {
                                Some(text.as_str())
                            }
                            _ => None,
                        })
                        .unwrap_or("");
                    if !text.is_empty() {
                        let words = crate::markdown::without_links(text);
                        replies.insert(key, excerpt(&words, 108));
                    }
                }
                _ => {}
            }
        }
        for run in &snapshot.runs {
            let key = (run.session.clone(), run.turn);
            if !order.contains(&key) {
                order.push(key);
            }
        }

        order
            .into_iter()
            .enumerate()
            .map(|(idx, (session, turn))| {
                let run = runs_by_session.get(session.as_str()).copied();
                let targets = run
                    .map(|r| data::change_targets(r, turn))
                    .unwrap_or_default();
                let duration = run
                    .filter(|r| r.turn == turn)
                    .and_then(|r| r.started_ms.zip(r.finished_ms))
                    .filter(|(s, f)| f > s)
                    .map(|(s, f)| format_duration_ms((f - s) as u64));
                let tool_count = run
                    .filter(|r| r.turn == turn)
                    .map(|r| r.tools.len())
                    .unwrap_or(0);
                let tokens =
                    run.filter(|r| r.turn == turn)
                        .map(|r| {
                            let u = r.usage;
                            let inp = u.input_tokens.saturating_add(
                                if r.config.as_ref().is_some_and(|c| {
                                    c.route.provider == dr_agent::Provider::Anthropic
                                }) {
                                    u.cached_input_tokens.saturating_add(u.cache_write_tokens)
                                } else {
                                    0
                                },
                            );
                            inp.saturating_add(u.output_tokens)
                        })
                        .unwrap_or(0);
                let prompt = prompts.remove(&(session.clone(), turn)).unwrap_or_default();
                let reply = replies.remove(&(session.clone(), turn)).unwrap_or_default();
                RewindTurn {
                    index: idx + 1,
                    session,
                    turn,
                    prompt,
                    reply,
                    duration,
                    tool_count,
                    tokens,
                    targets,
                }
            })
            .collect()
    }

    /// A side chat under the turn it was opened at.
    fn side_row(
        &self,
        side: &ConversationSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let id = side.id.clone();
        let name = dr_shell::review_agent::clean_conversation_title(&side.title).trim();
        let name: SharedString = if name.is_empty() {
            t(cx, keys::agent_aside::SIDE)
        } else {
            name.to_owned().into()
        };
        let selector = format!("agent-rewind-side-{id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(gpui::Role::Button)
            .aria_label(name.clone())
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(r.row_gap))
            .px(px(5.0))
            .mx(px(-5.0))
            .py(px(2.0))
            .rounded(px(radius::SM))
            .cursor_pointer()
            .hover(|st| st.bg(p.wash_active()))
            .on_click(cx.listener(move |panel, _, window, cx| {
                cx.stop_propagation();
                panel.open_side(id.clone(), window, cx);
            }))
            .child(sand::icon(sand::Icon::Comment, 12.0, p.ink(3).solid()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(name),
            )
            .into_any_element()
    }

    /// Left timeline column rendered when the Agent panel enters Fill mode.
    pub(super) fn render_rewind_column(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let turns = self.rewind_turns();
        let running = self.active().map(|run| (run.session.as_str(), run.turn));
        let total_edits: usize = turns.iter().map(|turn| turn.targets.len()).sum();

        // Conversation switcher pills (top strip).
        let mut conv_strip = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(r.row_gap))
            .pt(px(r.item_gap));
        let own = self
            .conversations
            .iter()
            .filter(|c| !c.origin.as_ref().is_some_and(|o| o.side));
        for conv in own.take(6) {
            let active = self.selected.as_ref() == Some(&conv.id);
            let conv_id = conv.id.clone();
            let raw_title = dr_shell::review_agent::clean_conversation_title(&conv.title);
            let title: SharedString = if raw_title.trim().is_empty() {
                t(cx, k::NEW_CONVERSATION)
            } else {
                excerpt(raw_title, 20).into()
            };
            conv_strip = conv_strip.child(
                div()
                    .id(SharedString::from(format!("agent-rewind-conv-{}", conv.id)))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(radius::SM))
                    .border(px(surface::HAIRLINE))
                    .border_color(if active {
                        p.accent.alpha(0.45)
                    } else {
                        p.hairline()
                    })
                    .bg(if active {
                        p.wash_accent()
                    } else {
                        p.paper.alpha(0.55)
                    })
                    .cursor_pointer()
                    .hover(|st| st.bg(p.wash_hover()))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(if active {
                        p.ink(1).solid()
                    } else {
                        p.ink(3).solid()
                    })
                    .child(title)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.select_conversation(conv_id.clone(), cx);
                    })),
            );
        }

        let summary_text = if total_edits > 0 {
            format!(
                "#{} · {} {}",
                turns.len(),
                total_edits,
                t(cx, k::TURN_CHANGES)
            )
        } else {
            format!("#{}", turns.len())
        };
        let header = div()
            .flex_none()
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .border_b(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .gap(px(r.row_gap))
            .child(
                SectionHeader::new(t(cx, keys::snapshot_history::TITLE))
                    .structure()
                    .leading(sand::icon(sand::Icon::Rotate, 13.0, p.accent.solid()))
                    .trailing(
                        div()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(summary_text),
                    ),
            )
            .when(!self.conversations.is_empty(), |el| el.child(conv_strip));

        let mut timeline = scroll_y("agent-rewind-timeline")
            .debug_selector(|| "agent-rewind-timeline".into())
            .flex_1()
            .min_h_0()
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .flex()
            .flex_col()
            .gap(px(r.card_gap));

        if turns.is_empty() {
            timeline = timeline.child(
                EmptyState::new("agent-rewind-empty", t(cx, k::empty::START))
                    .icon(sand::Icon::Rotate),
            );
        } else {
            let last_idx = turns.len().saturating_sub(1);
            for (pos, item) in turns.into_iter().enumerate() {
                let has_changes = !item.targets.is_empty();
                let mut meta_parts: Vec<String> = Vec::new();
                if let Some(dur) = &item.duration {
                    meta_parts.push(tf(cx, k::usage::WORKED_FOR, &[("duration", dur)]).to_string());
                }
                if item.tool_count > 0 {
                    meta_parts.push(
                        tf(cx, k::usage::TOOLS_COUNT, &[("count", &item.tool_count)]).to_string(),
                    );
                }
                if item.tokens > 0 {
                    meta_parts.push(format_compact_tokens(item.tokens));
                }

                let mut targets_row = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .pt(px(4.0));

                for (t_idx, target) in item.targets.iter().enumerate() {
                    let doc = target.clone();
                    let label = self.change_target_label(target, cx);
                    targets_row = targets_row.child(
                        div()
                            .id(SharedString::from(format!(
                                "agent-rewind-open-{}-{}-{t_idx}",
                                item.session, item.turn
                            )))
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(radius::SM))
                            .bg(p.page.solid())
                            .border(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .cursor_pointer()
                            .hover(|st| st.bg(p.wash_hover()))
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(1).solid())
                            .child(label)
                            .on_click(cx.listener(move |panel, _, window, cx| {
                                cx.stop_propagation();
                                panel.change(&doc, false, window, cx);
                            })),
                    );
                    if target.history.is_some() {
                        let history = target.clone();
                        targets_row = targets_row.child(
                            Button::new(
                                SharedString::from(format!(
                                    "agent-rewind-history-{}-{}-{t_idx}",
                                    item.session, item.turn
                                )),
                                t(cx, k::onboarding::HISTORY),
                            )
                            .small()
                            .text()
                            .on_click(cx.listener(
                                move |panel, _, window, cx| {
                                    cx.stop_propagation();
                                    panel.change(&history, true, window, cx);
                                },
                            )),
                        );
                    }
                }

                // A turn still running has no end to begin from.
                let branches = running != Some((item.session.as_str(), item.turn));
                let card = div()
                    .flex_1()
                    .min_w_0()
                    .group_hover("agent-rewind-turn", |st| st.bg(p.wash_hover()))
                    .px(px(r.card_pad_x))
                    .py(px(r.card_pad_y))
                    .rounded(px(radius::MD))
                    .border(px(surface::HAIRLINE))
                    .border_color(if has_changes {
                        p.accent.alpha(0.28)
                    } else {
                        p.hairline()
                    })
                    .flex()
                    .flex_col()
                    .gap(px(r.row_gap))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(r.item_gap))
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.caption, s.line_caption)
                            .child(
                                div()
                                    .weight(weight::MEDIUM)
                                    .text_color(if has_changes {
                                        p.accent.solid()
                                    } else {
                                        p.ink(2).solid()
                                    })
                                    .child(format!("#{}", item.index)),
                            )
                            .when(!meta_parts.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_color(p.ink(4).solid())
                                        .truncate()
                                        // The branch button takes its place.
                                        .when(branches, |el| {
                                            el.group_hover("agent-rewind-turn", |st| {
                                                st.opacity(0.0)
                                            })
                                        })
                                        .child(meta_parts.join(" · ")),
                                )
                            }),
                    )
                    .when(!item.prompt.is_empty(), |el| {
                        el.child(
                            div()
                                .font_role(Role::Ui)
                                .weight(weight::MEDIUM)
                                .type_px(s.secondary, s.line_body)
                                .text_color(p.ink(1).solid())
                                .child(item.prompt),
                        )
                    })
                    .when(!item.reply.is_empty(), |el| {
                        el.child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(3).solid())
                                .child(item.reply),
                        )
                    })
                    .when(has_changes, |el| el.child(targets_row));

                // Outer timeline dot + hairline stem (never an inset card border).
                let stem = div()
                    .w(px(14.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(12.0))
                    .child(
                        div()
                            .size(px(8.0))
                            .rounded_full()
                            .border(px(surface::HAIRLINE))
                            .border_color(if has_changes {
                                p.accent.solid()
                            } else {
                                p.ink(4).solid()
                            })
                            .bg(if has_changes {
                                p.accent.solid()
                            } else {
                                p.paper.solid()
                            }),
                    )
                    .when(pos < last_idx, |el| {
                        el.child(div().w(px(1.0)).flex_1().mt(px(4.0)).bg(p.hairline()))
                    });

                // Its side chats, and going another way from here.
                let mut below: Vec<AnyElement> = Vec::new();
                for side in self.side_chats().filter(|c| {
                    c.origin
                        .as_ref()
                        .is_some_and(|o| o.session == item.session && o.turn == item.turn)
                }) {
                    below.push(self.side_row(side, window, cx));
                }
                let branch = branches.then(|| {
                    let (session, turn) = (item.session.clone(), item.turn);
                    let selector = format!("agent-rewind-branch-{session}-{turn}");
                    div()
                        .debug_selector(move || selector)
                        .absolute()
                        .top(px(r.card_pad_y - 2.0))
                        .right(px(r.card_pad_x - 2.0))
                        .opacity(0.0)
                        .group_hover("agent-rewind-turn", |st| st.opacity(1.0))
                        .child(
                            PanelIconButton::new(
                                SharedString::from(format!(
                                    "agent-rewind-branch-{}-{}",
                                    item.session, item.turn
                                )),
                                sand::Icon::SealFork,
                            )
                            .label(t(cx, keys::agent_aside::BRANCH_HERE))
                            .on_click(cx.listener(
                                move |panel, _, _, cx| {
                                    cx.stop_propagation();
                                    panel.branch_here(session.clone(), turn, cx);
                                },
                            )),
                        )
                });
                let card = card.relative().children(below).children(branch);

                let id = format!("agent-rewind-turn-{}-{}", item.session, item.turn);
                let selector = id.clone();
                let (session, turn) = (item.session, item.turn);
                timeline = timeline.child(
                    div()
                        .id(SharedString::from(id))
                        .debug_selector(move || selector)
                        .group("agent-rewind-turn")
                        .cursor_pointer()
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            panel.go_to_turn(&session, turn, cx);
                        }))
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .gap(px(8.0))
                        .child(stem)
                        .child(paper::flat_surface(p.paper, card)),
                );
            }
        }

        div()
            .id("agent-rewind-column")
            .debug_selector(|| "agent-rewind-column".into())
            .w(px(340.0))
            .flex_none()
            .h_full()
            .min_h_0()
            .border_r(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .bg(p.page.alpha(0.32))
            .flex()
            .flex_col()
            .child(header)
            .child(timeline)
            .into_any_element()
    }
}
