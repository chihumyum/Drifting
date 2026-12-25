//! The first book opened on a phone (the author's choice of 2026-12-25): the
//! paper moves a little to the right and back, then a little to the left and
//! back, by itself and without a word, and shows the edges of what lies under
//! it. Once on a device, remembered where the desktop's tour is.

use std::time::{Duration, Instant};

use dr_ui::{
    Theme,
    anim::{self, Tween},
    tokens::motion,
};
use gpui::{App, Context, Window};

use super::super::Workspace;
use super::stand::Stand;
use crate::Settings;

/// The guides this device has shown (`dr_view_sea::shell::SEEN_KEY`), and
/// this one's name among them.
const SEEN: &str = "guides.seen";
const NUDGE: &str = "phone-paper";

/// The workspace has stood still for this long before the paper moves.
const SETTLED: Duration = Duration::from_millis(500);
/// There and back on both sides.
const LASTS: Duration = Duration::from_millis(3400);
/// How far aside the paper goes, px.
const ASIDE: f32 = 50.0;
/// Where the paper is along the way: (share of [`LASTS`], share of
/// [`ASIDE`]); between two of them it eases.
const WAY: [(f32, f32); 7] = [
    (0.06, 0.0),
    (0.22, 1.0),
    (0.36, 1.0),
    (0.52, 0.0),
    (0.66, -1.0),
    (0.80, -1.0),
    (1.0, 0.0),
];
/// A finger that comes down finds the paper where it was for this long: a
/// tap lands on the word it was meant for.
const HELD: Duration = Duration::from_millis(400);

/// How far the paper has come with this.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::workspace) enum Nudge {
    /// A book has been opened; whether the device has seen it is not known
    /// yet.
    #[default]
    Unasked,
    /// It has not, and nothing has been in the way since then.
    Waits {
        since: Option<Instant>,
    },
    Moves {
        start: Instant,
    },
    /// A finger or something else stopped it: the paper goes back.
    Returns,
    Over,
}

/// How far right of its place the paper is `after` its start.
fn paper_at(after: Duration) -> f32 {
    let t = after.as_secs_f32() / LASTS.as_secs_f32();
    let Some(next) = WAY.iter().position(|(at, _)| t < *at) else {
        return 0.0;
    };
    let Some(before) = next.checked_sub(1) else {
        return 0.0;
    };
    let ((t0, x0), (t1, x1)) = (WAY[before], WAY[next]);
    let along = motion::STRUCTURAL.easing.at((t - t0) / (t1 - t0));
    ASIDE * (x0 + (x1 - x0) * along)
}

fn seen(cx: &App) -> Vec<String> {
    Settings::device_memory(cx, SEEN)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

impl Workspace {
    /// The paper is aside by itself, not over an open panel.
    pub(super) fn nudged(&self) -> bool {
        matches!(self.phone.nudge, Nudge::Moves { .. } | Nudge::Returns)
    }

    /// Moves the paper on, or lets it go, as the workspace is drawn.
    pub(super) fn nudge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = anim::now();
        if self.phone.nudge == Nudge::Unasked {
            self.phone.nudge = if seen(cx).iter().any(|g| g == NUDGE) {
                Nudge::Over
            } else {
                Nudge::Waits { since: None }
            };
        }
        match self.phone.nudge {
            Nudge::Unasked | Nudge::Over => {}
            Nudge::Waits { since } => {
                let free = !self.book.is_empty()
                    && !self.ebbing
                    && self.stand(cx) == Stand::Paper
                    && self.phone.pan.is_none()
                    && self.phone.paper.settled(now)
                    && !self.phone_held(window, cx)
                    && !Theme::of(window, cx).reduce_motion;
                if !free {
                    self.phone.nudge = Nudge::Waits { since: None };
                    return;
                }
                let since = since.unwrap_or(now);
                if now.duration_since(since) < SETTLED {
                    self.phone.nudge = Nudge::Waits { since: Some(since) };
                } else {
                    self.phone.nudge = Nudge::Moves { start: now };
                    let mut all = seen(cx);
                    all.push(NUDGE.to_owned());
                    Settings::set_device_memory(cx, SEEN, Some(all.into()));
                }
                anim::keep_going(true, window);
            }
            Nudge::Moves { start } => {
                let after = now.duration_since(start);
                if after >= LASTS {
                    self.phone.paper = Tween::still(0.0);
                    self.phone.nudge = Nudge::Over;
                } else if self.stand(cx) != Stand::Paper || self.phone_held(window, cx) {
                    self.stop_nudge(Duration::ZERO);
                } else {
                    self.phone.paper = Tween::still(paper_at(after));
                    anim::keep_going(true, window);
                }
            }
            Nudge::Returns => {
                if self.phone.paper.settled(now) {
                    self.phone.nudge = Nudge::Over;
                }
            }
        }
    }

    /// The paper stops where it is, and goes back to its place after `held`.
    fn stop_nudge(&mut self, held: Duration) {
        let now = anim::now();
        self.phone.nudge = Nudge::Returns;
        self.phone.paper = Tween {
            from: self.phone.paper_x(),
            to: 0.0,
            start: now + held,
            duration: motion::STRUCTURAL.duration,
            easing: motion::STRUCTURAL.easing,
        };
    }

    /// A finger takes the paper: how far aside it finds it.
    pub(super) fn take_nudged(&mut self) -> f32 {
        if !self.nudged() {
            return 0.0;
        }
        self.phone.nudge = Nudge::Over;
        self.phone.paper_x()
    }

    /// A finger (or a pointer's button) came down anywhere.
    pub(super) fn touched_while_nudged(&mut self, cx: &mut Context<Self>) {
        match self.phone.nudge {
            Nudge::Moves { .. } => {
                self.stop_nudge(HELD);
                cx.notify();
            }
            // Someone is at work already: another time.
            Nudge::Waits { since: Some(_) } => self.phone.nudge = Nudge::Over,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_right_then_left_and_ends_in_its_place() {
        let at = |t: f32| paper_at(LASTS.mul_f32(t));
        assert_eq!(at(0.0), 0.0);
        assert_eq!(at(0.3), ASIDE);
        assert_eq!(at(0.52), 0.0);
        assert_eq!(at(0.7), -ASIDE);
        assert_eq!(at(1.0), 0.0);
        let mut last = 0.0;
        for i in 0..=1000 {
            let x = at(i as f32 / 1000.0);
            assert!(x.abs() <= ASIDE);
            assert!((x - last).abs() < 3.0, "it jumps at {i}: {last} to {x}");
            last = x;
        }
    }
}
