//! How a finger moves a [`super::Page`].
//!
//! A page comes in from the right over what is under it. A pan to the right
//! begun anywhere on it takes it along; let go past [`LINE`], or flicked, it
//! goes on out and its `back` runs; short of that it returns. A pan up or
//! down is the body's, and one begun on something that itself moves sideways
//! ([`super::pans_sideways`]) is that thing's. The round way back goes the
//! same way out.
//!
//! What is under a page is drawn all the while (it shows as the page is
//! moved) and takes no finger, so of pages one on another only the top one
//! moves.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::{
    App, Context, DispatchPhase, HitboxBehavior, IntoElement, ScrollDelta, ScrollEvent,
    ScrollSource, Styled as _, TouchPhase, WeakEntity, Window, canvas, px,
};

use super::{Close, Sideways, pan_delta, stop_coasting, take_sideways};
use crate::{
    Theme,
    anim::{self, Tween},
    tokens::motion,
};

/// A page let go this far from its place leaves.
const LINE: f32 = 84.0;
/// So does one let go nearer, but not nearer than this, at [`FLICK_SPEED`].
const FLICK: f32 = 24.0;
/// px a second.
const FLICK_SPEED: f32 = 500.0;
/// The last of the pan its speed is read from.
const FLICK_WINDOW: Duration = Duration::from_millis(100);
/// A finger that has not moved for this long is at rest.
const AT_REST: Duration = Duration::from_millis(40);
/// How far a trackpad's pan goes before it has a direction (a finger's has
/// one when GPUI first tells of it).
const SLOP: f32 = 9.0;
/// How long a page that is still drawn after its `back` ran waits, out of
/// the window, before it returns.
const REFUSED: Duration = Duration::from_millis(120);

/// Where a finger lifts a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lift {
    Anywhere,
    /// Within this many px of its left edge, whatever is there.
    Edge(f32),
    Never,
}

/// Laid over the whole page, last: hears of a pan after the things in the
/// page that move sideways themselves have said so, and before anything
/// scrolls.
pub(super) fn taken_along(lift: Lift, state: WeakEntity<Moving>, back: Close) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                // A wheel's notches lift nothing.
                if phase != DispatchPhase::Capture || matches!(e.delta, ScrollDelta::Lines(_)) {
                    return;
                }
                let Some(state) = state.upgrade() else { return };
                if e.touch_phase == TouchPhase::Started {
                    // Under another page or a card: not this one's.
                    let ours = hitbox.should_handle_scroll(window);
                    let sideways = take_sideways(cx);
                    let free = ours
                        && match lift {
                            Lift::Anywhere => !sideways,
                            Lift::Edge(edge) => e.position.x - hitbox.bounds.left() <= px(edge),
                            Lift::Never => false,
                        };
                    if ours {
                        // Nor the shell's, whatever becomes of it here.
                        cx.default_global::<Sideways>().0.set(true);
                    }
                    state.update(cx, |s, _| s.begin(free));
                }
                let reduce = Theme::of(window, cx).reduce_motion;
                let width = f32::from(hitbox.bounds.size.width);
                let step = state.update(cx, |s, cx| s.step(e, width, reduce, cx));
                if step == Step::Theirs {
                    return;
                }
                cx.stop_propagation();
                if e.touch_phase == TouchPhase::Ended && e.source == ScrollSource::Touch {
                    stop_coasting(window, cx);
                }
                if step == Step::Leaves {
                    leave(&state.downgrade(), &back, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Takes the page out of the window, then runs `back`, once.
pub(super) fn leave(state: &WeakEntity<Moving>, back: &Close, window: &mut Window, cx: &mut App) {
    let reduce = Theme::of(window, cx).reduce_motion;
    let width = f32::from(window.viewport_size().width);
    let goes = state.update(cx, |s, cx| {
        cx.notify();
        s.go(width, reduce)
    });
    if !goes.unwrap_or(false) {
        return;
    }
    let (state, back) = (state.clone(), back.clone());
    let done = move |window: &mut Window, cx: &mut App| {
        // Its owner has taken it away by itself in the meantime.
        if state.upgrade().is_none() {
            return;
        }
        back(window, cx);
        let returns = move |cx: &mut App| {
            state
                .update(cx, |s, cx| {
                    s.going = false;
                    s.rest(reduce);
                    cx.notify();
                })
                .ok();
        };
        if reduce {
            returns(cx);
            return;
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(REFUSED).await;
            cx.update(returns);
        })
        .detach();
    };
    if reduce {
        window.defer(cx, done);
        return;
    }
    window
        .spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(motion::PAGE_AWAY.duration)
                .await;
            cx.update(done).ok();
        })
        .detach();
}

/// What came of one step of a pan.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// It is the body's, or no one's.
    Theirs,
    /// The page took it.
    Ours,
    /// The page took it, and leaves.
    Leaves,
}

/// A pan begun on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pan {
    /// It has no direction yet.
    Waiting {
        moved: (f32, f32),
    },
    /// It takes the page along, from where the page then was.
    Ours {
        from: f32,
        moved: f32,
    },
    Theirs,
}

/// Where a page is, and the pan that moves it.
#[derive(Debug)]
pub(super) struct Moving {
    /// How far right of its place the page is, px.
    pub(super) x: Tween,
    pan: Option<Pan>,
    /// Where the finger was in the last [`FLICK_WINDOW`].
    trail: VecDeque<(Instant, f32)>,
    /// What is left of a pan the page took: the fling after the finger went.
    coasting: bool,
    /// It is on its way out.
    going: bool,
}

impl Moving {
    /// Coming in from the right of a window `width` wide.
    pub(super) fn coming(width: f32, reduce: bool) -> Moving {
        let mut x = Tween::still(width);
        x.retarget_motion(0.0, anim::now(), motion::STRUCTURAL, reduce);
        Moving {
            x,
            pan: None,
            trail: VecDeque::new(),
            coasting: false,
            going: false,
        }
    }

    fn begin(&mut self, free: bool) {
        self.coasting = false;
        self.trail.clear();
        self.pan = Some(if free && !self.going {
            Pan::Waiting { moved: (0.0, 0.0) }
        } else {
            Pan::Theirs
        });
    }

    fn step(&mut self, e: &ScrollEvent, width: f32, reduce: bool, cx: &mut Context<Self>) -> Step {
        if self.coasting {
            return Step::Ours;
        }
        let Some(pan) = self.pan else {
            return Step::Theirs;
        };
        let d = pan_delta(e);
        let d = (f32::from(d.x), f32::from(d.y));
        let over = matches!(e.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
        let pan = match pan {
            Pan::Waiting { moved } => {
                let moved = (moved.0 + d.0, moved.1 + d.1);
                let slop = if e.source == ScrollSource::Touch {
                    0.0
                } else {
                    SLOP
                };
                if moved.0.hypot(moved.1) <= slop {
                    Pan::Waiting { moved }
                } else if moved.0 > moved.1.abs() {
                    Pan::Ours {
                        from: self.x.value(anim::now()),
                        moved: moved.0,
                    }
                } else {
                    Pan::Theirs
                }
            }
            Pan::Ours { from, moved } => Pan::Ours {
                from,
                moved: moved + d.0,
            },
            Pan::Theirs => Pan::Theirs,
        };
        self.pan = (!over).then_some(pan);
        let Pan::Ours { from, moved } = pan else {
            return Step::Theirs;
        };
        cx.notify();
        let now = Instant::now();
        match e.touch_phase {
            TouchPhase::Ended => {
                self.coasting = true;
                if moved > LINE || (moved > FLICK && self.speed(now) > FLICK_SPEED) {
                    return Step::Leaves;
                }
                self.rest(reduce);
            }
            // The system took the finger: the page goes back.
            TouchPhase::Cancelled => self.rest(reduce),
            _ => {
                self.x = Tween::still((from + moved).clamp(0.0, width));
                self.trail.push_back((now, moved));
                while self
                    .trail
                    .front()
                    .is_some_and(|(at, _)| now.duration_since(*at) > FLICK_WINDOW)
                {
                    self.trail.pop_front();
                }
            }
        }
        Step::Ours
    }

    /// How fast the finger was going when it lifted at `now`, px a second to
    /// the right.
    fn speed(&self, now: Instant) -> f32 {
        let (Some((t0, x0)), Some((t1, x1))) = (self.trail.front(), self.trail.back()) else {
            return 0.0;
        };
        let dt = t1.duration_since(*t0).as_secs_f32();
        if dt <= 0.0 || now.duration_since(*t1) > AT_REST {
            return 0.0;
        }
        (x1 - x0) / dt
    }

    /// Back to its place, from wherever it is.
    fn rest(&mut self, reduce: bool) {
        self.x
            .retarget_motion(0.0, anim::now(), motion::PAGE_AWAY, reduce);
    }

    /// Out of the window; whether it was not on its way out already. With
    /// motion reduced it stays where it is until its owner takes it away.
    fn go(&mut self, width: f32, reduce: bool) -> bool {
        if std::mem::replace(&mut self.going, true) {
            return false;
        }
        self.pan = None;
        if !reduce {
            self.x
                .retarget_motion(width, anim::now(), motion::PAGE_AWAY, false);
        }
        true
    }
}
