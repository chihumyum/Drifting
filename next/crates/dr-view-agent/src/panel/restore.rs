//! 「恢复」 beside what a turn changed.
//!
//! An entry has its history and Recently Deleted. A timeline view, a comment,
//! a memory, a fact, what is written for the Agent and an entry template have
//! neither: what a turn did to one of them is taken back here, from the undo
//! its calls recorded, as a change of the author's own (⌘Z brings the turn's
//! back). So is one of my project templates or modules a turn saved over;
//! they belong to no book, so ⌘Z does not reach them. What was written since
//! stays, as with any undo.
use super::*;

use dr_i18n::keys::{agent_turn, project_picker, shell_ui};
use dr_workspace::{Actor, Invocation};

pub(super) enum Restore {
    Running,
    /// `kept`: something of it was written again since and was left.
    Done {
        kept: bool,
    },
    Failed,
}

impl AgentPanel {
    /// What the buttons under the latest run's answer say it changed.
    pub fn change_labels(&self, cx: &App) -> Vec<SharedString> {
        let run = self.snapshot().and_then(|snapshot| snapshot.runs.last());
        run.into_iter()
            .flat_map(|run| data::change_targets(run, run.turn))
            .map(|target| self.change_target_label(&target, cx))
            .collect()
    }

    pub(super) fn restore_button(
        &self,
        key: String,
        target: &data::ChangeTarget,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if target.undo.is_empty() {
            return None;
        }
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let said = match self.restored.get(&key) {
            Some(Restore::Done { kept: true }) => Some(shell_ui::UNDO_KEPT),
            Some(Restore::Done { kept: false }) => Some(agent_turn::RESTORED),
            Some(Restore::Failed) => Some(project_picker::trash::RESTORE_FAILED),
            Some(Restore::Running) | None => None,
        };
        let running = matches!(self.restored.get(&key), Some(Restore::Running));
        let done = matches!(self.restored.get(&key), Some(Restore::Done { .. }));
        let selector = format!("agent-restore-{key}");
        let said_id = SharedString::from(format!("agent-restore-said-{key}"));
        let undo = target.undo.clone();
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .when(!done, |el| {
                    el.child(
                        div().debug_selector(move || selector).child(
                            Button::new(
                                SharedString::from(format!("agent-restore-{key}")),
                                t(cx, agent_turn::RESTORE),
                            )
                            .text()
                            .small()
                            .disabled(running)
                            .on_click(cx.listener(
                                move |panel, _, _, cx| panel.take_back(&key, undo.clone(), cx),
                            )),
                        ),
                    )
                })
                .children(said.map(|said| {
                    let said = t(cx, said);
                    div()
                        .id(said_id)
                        .role(gpui::Role::Status)
                        .aria_label(said.clone())
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(said)
                }))
                .into_any_element(),
        )
    }

    fn take_back(&mut self, key: &str, undo: Vec<Invocation>, cx: &mut Context<Self>) {
        let Some(controller) = self.controller.clone() else {
            return;
        };
        self.restored.insert(key.to_owned(), Restore::Running);
        cx.notify();
        let key = key.to_owned();
        let job = controller.workspace_job(move |ws| {
            let mut kept = false;
            for step in undo {
                kept |= ws
                    .call(&Actor::User, &step.command, step.input)
                    .map_err(|e| e.to_string())?["kept"]
                    == true;
            }
            Ok(kept)
        });
        cx.spawn(async move |this, cx| {
            let done = job.await;
            this.update(cx, |panel, cx| {
                let done = match done {
                    Ok(kept) => Restore::Done { kept },
                    Err(error) => {
                        log::warn!("a turn's change is not taken back: {error}");
                        Restore::Failed
                    }
                };
                panel.restored.insert(key, done);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
