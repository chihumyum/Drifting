//! The row of projects under a finger (docs/rust-rewrite/phone.md): pushed
//! up it goes back where it came from, along with the finger; its cards move
//! sideways as before. A tap below it puts it away on a phone as well.

use dr_ui::anim::{self, Tween};
use dr_ui::tokens::motion;
use dr_ui::touch;
use gpui::{
    Context, DispatchPhase, HitboxBehavior, IntoElement, ScrollDelta, ScrollEvent, ScrollSource,
    Styled as _, TouchPhase, Window, canvas,
};

use super::stand;
use crate::workspace::{PROJECTS_H, Workspace};

/// What the pan on the row is, once it has gone far enough to tell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::workspace) enum ProjectsPush {
    #[default]
    No,
    Waiting(f32, f32),
    /// Up and down: how far the finger has gone.
    Sheet(f32),
    /// Sideways: the cards'.
    Cards,
}

/// Laid over the row and what is below it, last: it hears of a pan before
/// the cards do.
pub(in crate::workspace) fn pushes_projects(cx: &Context<Workspace>) -> impl IntoElement + use<> {
    let entity = cx.entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let covered = !hitbox.should_handle_scroll(window);
                if entity.update(cx, |ws, cx| ws.push_projects(e, covered, window, cx)) {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

impl Workspace {
    /// Whether the pan is the sheet's.
    fn push_projects(
        &mut self,
        e: &ScrollEvent,
        covered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(e.delta, ScrollDelta::Lines(_)) {
            return false;
        }
        if e.touch_phase == TouchPhase::Started {
            self.projects_push = if covered {
                ProjectsPush::Cards
            } else {
                ProjectsPush::Waiting(0.0, 0.0)
            };
        }
        let d = touch::pan_delta(e);
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        self.projects_push = match self.projects_push {
            ProjectsPush::Waiting(x, y) => {
                let (x, y) = (x + dx, y + dy);
                let slop = if matches!(e.source, ScrollSource::Touch) {
                    0.0
                } else {
                    stand::SLOP
                };
                if x.hypot(y) <= slop {
                    ProjectsPush::Waiting(x, y)
                } else if y.abs() > x.abs() {
                    ProjectsPush::Sheet(y)
                } else {
                    ProjectsPush::Cards
                }
            }
            ProjectsPush::Sheet(y) => ProjectsPush::Sheet(y + dy),
            other => other,
        };
        let ProjectsPush::Sheet(y) = self.projects_push else {
            return false;
        };
        match e.touch_phase {
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.projects_push = ProjectsPush::No;
                if e.touch_phase == TouchPhase::Ended && y < -stand::NUDGE {
                    self.set_projects_open(false, window, cx);
                } else {
                    let reduce = self.reduce_motion(window, cx);
                    self.projects_reveal.retarget_motion(
                        1.0,
                        anim::now(),
                        motion::STRUCTURAL,
                        reduce,
                    );
                }
                if matches!(e.source, ScrollSource::Touch) {
                    touch::stop_coasting(window, cx);
                }
            }
            _ => self.projects_reveal = Tween::still((1.0 + y / PROJECTS_H).clamp(0.0, 1.0)),
        }
        cx.notify();
        true
    }
}
