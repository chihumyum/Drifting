//! What stands at the end of a reply: going another way from there, taking
//! the conversation back to it, asking about it on the side, and what the
//! reply took. All of it shows only while the pointer is near the reply's
//! end; its room is always there, so nothing moves.
use super::*;

use dr_i18n::keys::agent_aside as ka;
use dr_ui::components::PanelIconButton;

/// How far above the row the pointer brings it out.
const REACH: f32 = 72.0;
const ROW: f32 = 24.0;

/// What a reply took: the line's words, and more of it under the pointer.
pub(super) struct Took {
    pub line: String,
    pub more: Option<String>,
}

/// Which ways lead on from a reply's end.
pub(super) struct Ends {
    /// Another conversation from there, and a question on the side.
    pub branch: bool,
    /// Back to it.
    pub rewind: bool,
}

impl AgentPanel {
    /// What the end of the turn `turn` of `session` offers.
    pub(super) fn reply_ends(&self, session: &str, turn: u32) -> Ends {
        let side = self.beside.is_some() || self.main_of().is_some();
        let last = self
            .snapshot
            .as_ref()
            .and_then(|s| s.messages.last())
            .is_none_or(|m| m.session == session && m.turn == turn);
        let still = self.active().is_none() && !self.busy;
        Ends {
            branch: !side,
            rewind: !last && still,
        }
    }

    /// The row at the end of the turn `turn` of `session`, which is over.
    pub(super) fn reply_foot(
        &self,
        session: &str,
        turn: u32,
        took: Option<Took>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        // No pointer comes near it on a phone: a held message has a card.
        if dr_ui::touch::is_phone(cx) {
            return div().h(px(r.section_gap - r.row_gap)).into_any_element();
        }
        let of = format!("{session}-{turn}");
        let group = SharedString::from(format!("agent-reply-end-{of}"));
        let ends = self.reply_ends(session, turn);
        let at = || (session.to_owned(), turn);
        let button = |name: &str, icon, label| {
            let id = format!("agent-reply-{name}-{of}");
            let selector = id.clone();
            (
                div().debug_selector(move || selector),
                PanelIconButton::new(SharedString::from(id), icon).label(t(cx, label)),
            )
        };
        let mut row = div()
            .absolute()
            .left(px(-4.0))
            .right_0()
            .bottom_0()
            .h(px(ROW))
            .flex()
            .items_center()
            .gap(px(r.row_gap))
            .opacity(0.0)
            .group_hover(group.clone(), |st| st.opacity(1.0));
        if ends.branch {
            let (session, turn) = at();
            let (place, branch) = button("branch", sand::Icon::SealFork, ka::BRANCH_HERE);
            row = row.child(place.child(branch.on_click(
                cx.listener(move |panel, _, _, cx| panel.branch_here(session.clone(), turn, cx)),
            )));
        }
        if ends.rewind {
            let (session, turn) = at();
            let (place, rewind) = button("rewind", sand::Icon::Rotate, ka::REWIND_HERE);
            row = row.child(place.child(rewind.on_click(
                cx.listener(move |panel, _, _, cx| panel.rewind_here(session.clone(), turn, cx)),
            )));
        }
        if ends.branch {
            let at = at();
            let (place, ask) = button("side", sand::Icon::CommentPlus, ka::ASK_SIDE);
            row = row.child(
                place.child(ask.on_click(cx.listener(move |panel, _, window, cx| {
                    panel.start_side_at(Some(at.clone()), None, window, cx)
                }))),
            );
        }
        let took = took.map(|took| {
            div()
                .id(SharedString::from(format!("agent-usage-{session}")))
                .debug_selector(|| "agent-usage".into())
                .min_w_0()
                .truncate()
                .pl(px(r.row_gap))
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(4).solid())
                .child(took.line)
                .when_some(took.more, |el, more| el.tooltip(tooltip(more)))
        });
        let selector = group.to_string();
        div()
            .relative()
            .w_full()
            .h(px(ROW))
            .child(
                div()
                    .debug_selector(move || selector)
                    .group(group)
                    .absolute()
                    .top(px(-REACH))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(row.children(took)),
            )
            .into_any_element()
    }

    /// The model ended its turn without a word and without doing anything.
    pub(super) fn said_nothing(&self, run: &RunSnapshot, turn: u32) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let said = |message: &AssistantMessage| {
            message.blocks.iter().any(|block| match block {
                ContentBlock::Text { text, .. } => !text.trim().is_empty(),
                ContentBlock::ToolCall { .. } => true,
                _ => false,
            })
        };
        turn == run.turn
            && run.state == State::Completed
            && !(snapshot.messages.iter())
                .filter(|m| m.session == run.session && m.turn == turn)
                .any(|m| matches!(&m.content, MessageContent::Assistant { message } if said(message)))
    }

    /// 「撤回到这里」: the conversation goes back to the end of this turn. The
    /// first question taken back is in the composer again, when nothing else
    /// is there.
    pub(super) fn rewind_here(&mut self, session: String, turn: u32, cx: &mut Context<Self>) {
        let asked = self.snapshot.as_ref().and_then(|snapshot| {
            let at =
                (snapshot.messages.iter()).rposition(|m| m.session == session && m.turn == turn)?;
            (snapshot.messages[at + 1..].iter()).find_map(|m| match &m.content {
                MessageContent::User {
                    text,
                    images,
                    skills,
                } => Some(
                    images
                        .is_empty()
                        .then(|| skills::message_draft(text, skills)),
                ),
                _ => None,
            })?
        });
        self.write_record(
            move |controller, book, id| controller.rewind_conversation(book, id, (&session, turn)),
            move |panel, cx| {
                panel.asked_again = None;
                if let Some(asked) = asked
                    && panel.composer_draft(cx).text.trim().is_empty()
                {
                    panel.asked_again = Some(asked.text.clone());
                    panel
                        .linked
                        .update(cx, |field, cx| field.set_draft(asked, cx));
                }
            },
            cx,
        );
    }

    /// 「恢复」: what was taken back last is there again.
    fn restore(&mut self, rewound: String, cx: &mut Context<Self>) {
        self.write_record(
            move |controller, book, id| controller.restore_conversation(book, id, &rewound),
            |panel, cx| {
                let asked = panel.asked_again.take();
                if asked.is_some_and(|asked| asked == panel.composer_draft(cx).text) {
                    panel.linked.update(cx, |field, cx| field.set_text("", cx));
                }
            },
            cx,
        );
    }

    /// Writes in the conversation's record, then reads it again.
    fn write_record(
        &mut self,
        write: impl FnOnce(&AgentController, &BookId, &ConversationId) -> Result<(), String>
        + Send
        + 'static,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (Some(controller), Some(book), Some(id)) = (
            self.controller.clone(),
            self.book.clone(),
            self.selected.clone(),
        ) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        let generation = self.generation;
        let written = cx
            .background_executor()
            .spawn(async move { write(&controller, &book, &id) });
        cx.spawn(async move |this, cx| {
            let written = written.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                panel.busy = false;
                match written {
                    Ok(()) => then(panel, cx),
                    Err(error) => panel.error = Some(error),
                }
                panel.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Under the last turn left: how many were taken back, and the way back
    /// to them.
    pub(super) fn withdrawn_line(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let withdrawn = self.snapshot.as_ref()?.withdrawn.clone()?;
        if self.active().is_some() {
            return None;
        }
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let key = if withdrawn.changed {
            ka::WITHDRAWN_CHANGED
        } else {
            ka::WITHDRAWN
        };
        let line = dr_shell::strings::tp(cx, key, withdrawn.turns as u64, &[]);
        Some(
            div()
                .debug_selector(|| "agent-withdrawn".into())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(r.item_gap))
                .pb(px(r.section_gap))
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(line)
                .child(
                    div().debug_selector(|| "agent-restore".into()).child(
                        Button::new("agent-restore", t(cx, ka::RESTORE))
                            .text()
                            .small()
                            .disabled(self.busy)
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.restore(withdrawn.id.clone(), cx)
                            })),
                    ),
                )
                .into_any_element(),
        )
    }
}
