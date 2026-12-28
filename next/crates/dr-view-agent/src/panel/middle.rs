//! What stands between the panel's head and its composer: the conversation,
//! an empty one's suggestions, 「历史」, or a draft in the narrow panel.
use super::*;

impl AgentPanel {
    /// The middle, turned to the page in front ([`super::turn`]).
    pub(super) fn transcript_area(
        &self,
        filled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let page = self.turned(
            "agent-page",
            false,
            move |panel, key, window, cx| panel.middle(key, filled, window, cx),
            cx,
        );
        let draft = self
            .aside
            .draft
            .as_ref()
            .is_some_and(|id| self.aside.drafts.iter().any(|draft| draft.id == *id));
        if draft {
            return div().relative().flex_1().min_h_0().w_full().child(page);
        }
        let r = Theme::of(window, cx).density.rail();
        let scrolled_up = !self.show_list
            && self.snapshot.is_some()
            && self.transcript_count > 4
            && !self.transcript_is_near_bottom();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            // The words' selection: a press in the transcript takes this
            // focus (as the workspace took it before), ⌘C copies the
            // selection there; a press outside the words clears it.
            .track_focus(self.selection.focus_handle())
            .on_action(cx.listener(|panel, _: &dr_shell::actions::Copy, _, cx| {
                if !panel.selection.copy(cx) {
                    cx.propagate();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|panel, _, _, cx| {
                    if panel.selection.selected_text().is_some() {
                        panel.selection.clear();
                        cx.notify();
                    }
                }),
            )
            .child(page)
            .when(scrolled_up, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(r.pad_y))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            dr_ui::components::IconButton::new(
                                SharedString::from(self.sel("agent-jump-latest")),
                                sand::Icon::ArrowDown,
                            )
                            .label(t(cx, k::JUMP_LATEST))
                            .tooltip(t(cx, k::JUMP_LATEST))
                            .on_click(cx.listener(
                                |panel, _, _, cx| {
                                    let end = panel.transcript_count;
                                    panel.transcript_list.scroll_to(ListOffset {
                                        item_ix: end,
                                        offset_in_item: px(0.),
                                    });
                                    panel.scroll.scroll_to_bottom();
                                    cx.notify();
                                },
                            )),
                        ),
                )
            })
    }

    /// One page of the middle.
    fn middle(
        &mut self,
        key: &SharedString,
        filled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let live = self.is_live(key);
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let empty = self
            .snapshot
            .as_ref()
            .is_none_or(|s| s.messages.is_empty() && s.runs.is_empty())
            && !(live && self.busy);
        if live {
            self.transcript_at_end = self.transcript_is_near_bottom();
        }
        // In the narrow panel a draft stands in the transcript's place.
        let draft_page = match self.aside.draft.clone() {
            Some(draft) => self.draft_page(&draft, true, window, cx),
            None => None,
        };
        let use_virtual_transcript = draft_page.is_none() && !self.show_list && !empty;
        let mut virtual_rows: Option<Rc<Vec<TranscriptRow>>> = None;
        let mut content = div().flex().flex_col().gap(px(r.card_gap)).min_w_0();
        if use_virtual_transcript {
            let show_unavailable = self.connections.read(cx).usable() == Some(false);
            let before = self.transcript_skip;
            let rows = self.build_transcript_rows(show_unavailable, cx);
            let count = rows.len();
            let conv_changed = self.transcript_conv != self.selected;
            if conv_changed {
                self.transcript_conv = self.selected.clone();
                self.transcript_list.reset(count);
                self.transcript_count = count;
                self.transcript_pin_bottom = true;
            } else if count != self.transcript_count || before != self.transcript_skip {
                let mut prev = self.transcript_count;
                // Items leave and join at the front, behind the header, as
                // the shown part of a long conversation moves; what is on
                // screen stays where it is.
                if prev >= 2 {
                    let skip = self.transcript_skip;
                    if skip > before {
                        let gone = (skip - before).min(prev - 2);
                        self.transcript_list.splice(1..1 + gone, 0);
                        prev -= gone;
                    } else if skip < before {
                        let came = before - skip;
                        // From the very top, where the button for them is,
                        // the first one shown so far stays in sight.
                        let top = self.transcript_list.logical_scroll_top().item_ix == 0;
                        self.transcript_list.splice(1..1, came);
                        if top && !self.transcript_at_end {
                            self.transcript_list.scroll_to(ListOffset {
                                item_ix: 1 + came,
                                offset_in_item: px(0.),
                            });
                        }
                        prev += came;
                    }
                }
                if prev >= 2 && count >= prev {
                    // Insert new items right before the trailing Continuation row.
                    self.transcript_list
                        .splice(prev - 1..prev - 1, count - prev);
                } else if prev > count && count >= 2 {
                    // Taken back from its end; what is on screen stays.
                    self.transcript_list.splice(count - 1..prev - 1, 0);
                } else {
                    self.transcript_list.reset(count);
                }
                self.transcript_count = count;
            }
            let goto = live
                .then(|| self.transcript_goto.take())
                .flatten()
                .and_then(|(session, turn)| {
                    let snapshot = self.snapshot.as_ref()?;
                    rows.iter().position(|row| match row {
                        TranscriptRow::Message { msg_ix, .. } => snapshot
                            .messages
                            .get(*msg_ix)
                            .is_some_and(|m| m.session == session && m.turn == turn),
                        TranscriptRow::Run {
                            run_ix, turn: at, ..
                        } => {
                            *at == turn
                                && snapshot
                                    .runs
                                    .get(*run_ix)
                                    .is_some_and(|run| run.session == session)
                        }
                        TranscriptRow::Header { .. } | TranscriptRow::Continuation => false,
                    })
                });
            if let Some(row) = goto {
                self.transcript_pin_bottom = false;
                self.transcript_at_end = false;
                self.transcript_list.scroll_to(ListOffset {
                    item_ix: row,
                    offset_in_item: px(0.),
                });
            } else if live && std::mem::take(&mut self.transcript_pin_bottom) && count > 0 {
                self.transcript_list.scroll_to(ListOffset {
                    item_ix: count,
                    offset_in_item: px(0.),
                });
            }
            virtual_rows = Some(Rc::new(rows));
        } else if draft_page.is_none() {
            if self.show_list {
                content = content.child(self.history(window, cx));
            } else if self.beside.is_some() {
                content = content.child(
                    EmptyState::new("side-agent-empty", t(cx, k::empty::START))
                        .icon(sand::Icon::Comment),
                );
            } else {
                match onboarding::resolve_view(
                    onboarding::step(cx),
                    self.connections.read(cx).usable(),
                    true,
                ) {
                    Some(onboarding::View::Connect) => {
                        content = content.child(self.connect.clone())
                    }
                    Some(onboarding::View::Suggest) => {
                        let prompts = self
                            .starters
                            .as_ref()
                            .map(onboarding::build_starter_prompts)
                            .unwrap_or_default();
                        // The empty conversation's first line sits right under
                        // the memory buttons: no cards and no switch there (HC).
                        if prompts.is_empty() {
                            content = content.child(
                                div()
                                    .debug_selector(|| "agent-empty".into())
                                    .w_full()
                                    .child(
                                        EmptyState::new(
                                            "agent-empty-state",
                                            t(cx, k::empty::START),
                                        )
                                        .icon(sand::Icon::Comment),
                                    ),
                            );
                        } else {
                            content = content.child(
                                div()
                                    .debug_selector(|| "agent-empty".into())
                                    .font_role(Role::Ui)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(3).solid())
                                    .child(t(cx, k::onboarding::TRY)),
                            );
                            for (index, prompt) in prompts.iter().enumerate() {
                                let args: Vec<Arg<'_>> = prompt
                                    .values
                                    .iter()
                                    .map(|(key, value)| (*key, value as &dyn std::fmt::Display))
                                    .collect();
                                let label = tf(cx, prompt.key, &args);
                                let send = label.to_string();
                                content = content.child(
                                    glass::glass_box(
                                        ("agent-starter", index),
                                        glass::Kind::Rest,
                                        glass::Mode::default(),
                                        false,
                                        glass::Spec::new(glass::Tone::Clear, radius::MD),
                                        window,
                                        cx,
                                    )
                                    .w_full()
                                    .min_w_0()
                                    .role(gpui::Role::Button)
                                    .aria_label(label.clone())
                                    .px(px(r.card_pad_x))
                                    .py(px(r.card_pad_y))
                                    .rounded(px(radius::MD))
                                    .cursor_pointer()
                                    .type_px(s.secondary, s.line_body)
                                    .text_color(p.ink(2).solid())
                                    .hover(move |style| style.text_color(p.ink(1).solid()))
                                    .child(text::wrapped(label))
                                    .on_click(cx.listener(
                                        move |panel, _, _, cx| {
                                            panel.linked.update(cx, |field, cx| {
                                                field.set_text(send.clone(), cx)
                                            });
                                            panel.send(cx);
                                        },
                                    )),
                                );
                            }
                        }
                    }
                    None => {
                        content = content.child(
                            div()
                                .debug_selector(|| "agent-empty".into())
                                .w_full()
                                .child(
                                    EmptyState::new("agent-empty-state", t(cx, k::empty::START))
                                        .icon(sand::Icon::Comment),
                                ),
                        )
                    }
                }
            }
        }
        if let Some(page) = draft_page {
            return page;
        }
        if let Some(rows_rc) = virtual_rows {
            let panel_weak = cx.weak_entity();
            let sized = cx.weak_entity();
            let snapshot_rc = self.snapshot.clone().map(Rc::new);
            let key = key.clone();
            div()
                .id("agent-transcript")
                .relative()
                .size_full()
                // Before the list, so that it is laid out where this says.
                .when(live, |el| {
                    el.child(
                        gpui::canvas(
                            move |bounds, _, cx| {
                                let _ = sized.update(cx, |p, _| p.size_transcript(bounds.size));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                })
                .child(
                    list(self.transcript_list.clone(), move |ix, window, cx| {
                        let Some(entity) = panel_weak.upgrade() else {
                            return div().into_any_element();
                        };
                        entity.update(cx, |panel, cx| {
                            let row = panel.in_page(&key, |panel| {
                                panel.render_transcript_row(
                                    &rows_rc[ix],
                                    snapshot_rc.as_deref(),
                                    window,
                                    cx,
                                )
                            });
                            let row = row.unwrap_or_else(|| div().into_any_element());
                            readable(row, filled)
                        })
                    })
                    .size_full(),
                )
                .into_any_element()
        } else {
            scroll_y("agent-transcript")
                .size_full()
                .track_scroll(&self.scroll)
                .px(px(r.pad_x))
                .pt(px(r.pad_x))
                .pb(px(r.pad_y))
                .child(readable(content.into_any_element(), filled))
                .into_any_element()
        }
    }
}
