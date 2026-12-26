//! M30 in the companion: Project Memory, working memory and resuming a
//! saved run. The suggestion cards are on Project Home (HC,
//! `crate::home_cards`); 主动建议 is in 设置 → 智能 → Agent. It adds no model
//! tools.
use super::*;
use crate::controller::TaskView;
use dr_i18n::keys;

#[derive(Default)]
pub(super) struct Continuity {
    pub task: Option<TaskView>,
    pub project: Option<Entity<crate::project_memory::ProjectMemoryView>>,
    pub working: Option<Entity<crate::working_memory::WorkingMemoryView>>,
    pub shown: Option<bool>,
    /// Its window holds the keys: Esc closes it, nothing else is typed into.
    focus: Option<gpui::FocusHandle>,
}

impl AgentPanel {
    pub(super) fn close_memory(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.continuity.project.take() {
            view.update(cx, |v, cx| v.close(cx));
        }
        if let Some(view) = self.continuity.working.take() {
            view.update(cx, |v, cx| v.close(cx));
        }
        self.continuity.shown = None;
        self.navigation.retain(|_, req| !req.project_memory);
    }

    pub(super) fn reveal_project_memory(
        &mut self,
        id: dr_model::id::MemoryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<futures::channel::oneshot::Receiver<bool>> {
        self.memory(false, window, cx);
        let view = self.continuity.project.as_ref()?.clone();
        Some(view.update(cx, |v, cx| v.reveal(id, cx)))
    }

    pub(super) fn memory(&mut self, working: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        if !working && dr_ui::touch::is_phone(cx) {
            // A page over the window; the ring's card stays under it.
            if self.continuity.project.is_none() {
                let panel = cx.weak_entity();
                let back: dr_ui::touch::Close = Rc::new(move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.close_memory(cx));
                });
                self.continuity.project =
                    Some(crate::project_memory::ProjectMemoryView::open_page(
                        controller, book, back, window, cx,
                    ));
            }
            return;
        }
        if working {
            self.navigation.retain(|_, req| !req.project_memory);
            if let Some(project) = &self.continuity.project {
                project.update(cx, |v, cx| v.set_visible(false, cx));
            }
            if self.continuity.working.is_none() {
                self.continuity.working = Some(cx.new(|cx| {
                    crate::working_memory::WorkingMemoryView::new(controller, book, window, cx)
                }));
            } else if let Some(view) = &self.continuity.working {
                view.update(cx, |v, cx| v.set_visible(true, cx));
            }
        } else {
            if let Some(working_view) = &self.continuity.working {
                working_view.update(cx, |v, cx| v.set_visible(false, cx));
            }
            if self.continuity.project.is_none() {
                self.continuity.project = Some(cx.new(|cx| {
                    crate::project_memory::ProjectMemoryView::new(controller, book, window, cx)
                }));
            } else if let Some(view) = &self.continuity.project {
                view.update(cx, |v, cx| v.set_visible(true, cx));
            }
        }
        self.continuity.shown = Some(working);
        if dr_ui::touch::is_phone(cx) {
            // In the panel's card; the keyboard comes with a field.
            cx.notify();
            return;
        }
        let focus = self
            .continuity
            .focus
            .get_or_insert_with(|| cx.focus_handle());
        window.focus(focus, cx);
        cx.notify();
    }

    /// Whether an open memory has words being written: only the author's
    /// 「取消」 or × lets go of them.
    pub(super) fn memory_is_edited(&self, cx: &App) -> bool {
        match self.continuity.shown {
            Some(true) => {
                let view = self.continuity.working.as_ref();
                view.is_some_and(|view| view.read(cx).is_editing())
            }
            Some(false) => {
                let view = self.continuity.project.as_ref();
                view.is_some_and(|view| view.read(cx).is_editing())
            }
            None => false,
        }
    }

    /// Esc with a memory open.
    pub(super) fn dismiss_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.memory_is_edited(cx) {
            self.close_memory(cx);
            self.composer.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// The head's button of a memory: opens it, or closes it when it is the
    /// one open.
    pub fn toggle_memory(&mut self, working: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.continuity.shown == Some(working) {
            self.close_memory(cx);
            cx.notify();
        } else {
            self.memory(working, window, cx);
        }
    }

    /// Which memory floats over the window (`true`: the working one).
    pub fn memory_shown(&self) -> Option<bool> {
        self.continuity.shown
    }

    /// The open memory, in a window of its own over the workspace, filled
    /// or not: the conversation stays where it is under it.
    pub(super) fn memory_float(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let working = self.continuity.shown?;
        let focus = self.continuity.focus.clone()?;
        let (view, title, line) = if working {
            (
                self.continuity.working.clone()?.into_any_element(),
                t(cx, k::working_memory::TITLE),
                t(cx, k::working_memory::FILENAME),
            )
        } else {
            (
                self.continuity.project.clone()?.into_any_element(),
                t(cx, keys::project_memory::TITLE),
                t(cx, keys::project_memory::DESC),
            )
        };
        let height = (f32::from(window.viewport_size().height) * 0.5).clamp(220.0, 480.0);
        let (close, mist) = (cx.weak_entity(), cx.weak_entity());
        Some(
            Dialog::new("agent-memory", title)
                .subtitle(line)
                .width(640.0)
                .close_label(t(cx, keys::common::CLOSE))
                .on_close(move |window, cx| {
                    let _ = close.update(cx, |panel, cx| {
                        panel.close_memory(cx);
                        panel.composer.focus_handle(cx).focus(window, cx);
                        cx.notify();
                    });
                })
                .on_mist(move |window, cx| {
                    let _ = mist.update(cx, |panel, cx| panel.dismiss_memory(window, cx));
                })
                .body(
                    div()
                        .debug_selector(move || {
                            if working {
                                "agent-memory-working".into()
                            } else {
                                "agent-memory-project".into()
                            }
                        })
                        .track_focus(&focus)
                        .w_full()
                        .h(px(height))
                        .min_h_0()
                        .child(view),
                )
                .into_any_element(),
        )
    }

    fn resume(&mut self, cx: &mut Context<Self>) {
        let (Some(controller), Some(task), Some(conversation)) = (
            self.controller.clone(),
            self.continuity.task.as_ref(),
            self.selected.clone(),
        ) else {
            return;
        };
        let mut config = match self.connections.read(cx).run_config_or_say(cx) {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let (book, chain) = (task.snapshot.book.clone(), task.snapshot.chain.clone());
        if !self.agreed_or_ask(cx, |panel, cx| panel.resume(cx)) {
            return;
        }
        config.system_prompt = crate::prompt::system_prompt(book.as_str(), &self.name);
        let pending = controller.resume_job(conversation, chain, config, None);
        self.busy = true;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = pending.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.generation == generation {
                    panel.busy = false;
                    panel.error = result.err();
                    panel.refresh(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn plan_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let plan = self.continuity.task.as_ref()?.snapshot.plan.as_ref()?;
        if plan.steps.is_empty() {
            return None;
        }
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let completed = plan
            .steps
            .iter()
            .filter(|st| st.status == dr_agent::long_task::StepStatus::Completed)
            .count();
        let total = plan.steps.len();
        let mut inner = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(r.item_gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(r.item_gap))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(r.item_gap))
                            .min_w_0()
                            .child(
                                div()
                                    .font_role(Role::Index)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.accent.solid())
                                    .child(t(cx, k::todos::PLAN)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_role(Role::Ui)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(1).solid())
                                    .child(plan.objective.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(format!("{completed} / {total}")),
                    ),
            );
        for step in &plan.steps {
            let (icon, color) = match step.status {
                dr_agent::long_task::StepStatus::Completed => {
                    (sand::Icon::TaskDone, p.accent.solid())
                }
                dr_agent::long_task::StepStatus::InProgress => {
                    (sand::Icon::TaskDoing, p.accent.solid())
                }
                dr_agent::long_task::StepStatus::Pending => {
                    (sand::Icon::TaskTodo, p.ink(4).solid())
                }
                dr_agent::long_task::StepStatus::Blocked
                | dr_agent::long_task::StepStatus::Failed
                | dr_agent::long_task::StepStatus::Retired => {
                    (sand::Icon::StatusWarning, p.ink(3).solid())
                }
            };
            let note = step
                .note
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty());
            inner = inner.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(r.item_gap))
                    .min_w_0()
                    .child(
                        div()
                            .pt(px(2.0))
                            .flex_none()
                            .child(sand::icon(icon, 13.0, color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(
                                        if step.status == dr_agent::long_task::StepStatus::Completed
                                        {
                                            p.ink(3).solid()
                                        } else {
                                            p.ink(1).solid()
                                        },
                                    )
                                    .child(step.target.name.clone()),
                            )
                            .when_some(note, |el, n| {
                                el.child(
                                    div()
                                        .type_px((s.caption - 0.5).max(11.0), s.line_caption)
                                        .text_color(p.ink(4).solid())
                                        .child(n.to_owned()),
                                )
                            }),
                    ),
            );
        }
        Some(
            self.panel_card("agent-plan-card", false, inner, window, cx)
                .debug_selector(|| "agent-plan-card".into())
                .into_any_element(),
        )
    }

    pub(super) fn continuation_card(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let mut row = div().flex().flex_col().gap(px(r.row_gap));
        let resumable = self.active().is_none()
            && self.continuity.task.as_ref().is_some_and(|task| {
                task.snapshot
                    .plan
                    .as_ref()
                    .is_some_and(|p| !p.status.terminal())
                    || self
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.runs.last())
                        .is_some_and(|r| {
                            matches!(
                                r.state,
                                State::Checkpointed
                                    | State::Stopped
                                    | State::Aborted
                                    | State::Interrupted
                                    | State::Failed
                            )
                        })
            });
        if resumable {
            let full = self.over_context(cx);
            let settings = full.is_some().then(|| {
                Button::new("agent-context-settings", t(cx, k::setup::OPEN_SETTINGS))
                    .text()
                    .small()
                    .on_click(|_, window, cx| {
                        dr_shell::settings::open_section(
                            dr_shell::settings::registry::Section::Models,
                            window,
                            cx,
                        )
                    })
            });
            let ink = if full.is_some() { p.ink(2) } else { p.ink(3) };
            row = row
                .child(
                    div()
                        .debug_selector(|| "agent-paused".into())
                        .type_px(s.caption, s.line_caption)
                        .text_color(ink.solid())
                        .child(text::wrapped(
                            full.unwrap_or_else(|| t(cx, k::slice::PAUSED)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(r.item_gap))
                        .children(settings)
                        .child(
                            Button::new("agent-resume", t(cx, k::budget::CONTINUE))
                                .text()
                                .small()
                                .disabled(self.busy)
                                .on_click(cx.listener(|p, _, _, cx| p.resume(cx))),
                        ),
                );
        }
        row.into_any_element()
    }

    /// What the last run stopped at, when what the model must be sent does
    /// not fit its context: how long that is, and what makes going on work.
    /// The author writes the context of a model on their own server; one that
    /// wrote none is taken for 32K, which a whole project may not fit.
    fn over_context(&self, cx: &App) -> Option<SharedString> {
        let run = self.snapshot.as_ref()?.runs.last()?;
        let config = run.config.as_ref().filter(|_| run.over_context)?;
        // In the figures the settings' field is written in.
        let limit = dr_agent::context::context_window(config);
        Some(if config.route.provider == dr_agent::Provider::Local {
            let field = t(cx, keys::v3_settings::local_models::CONTEXT);
            tf(
                cx,
                keys::agent_stopped::OVER_CONTEXT_OWN,
                &[("limit", &limit), ("field", &field)],
            )
        } else {
            tf(cx, keys::agent_stopped::OVER_CONTEXT, &[("limit", &limit)])
        })
    }
}
