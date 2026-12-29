//! Small controls under a finger: each is hit from a little outside itself.
//!
//! A switch is 18px high and a word of a choice 36: a finger that comes down
//! beside one missed it. [`reach`] in a control makes at least [`LEAST`] of
//! the ground round it the control's as well; nothing is drawn or laid out
//! otherwise. Where the grounds of two meet, a tap is the nearer one's, and
//! one on a control itself is always that control's.
//!
//! The tap is sent on to the control's own edge, where whatever it does
//! happens as if the finger had come down there. Only a phone's window does
//! this; a pointer hits what it points at.

use std::{cell::RefCell, rc::Rc};

use gpui::{
    App, Bounds, Global, Hitbox, HitboxBehavior, IntoElement, Pixels, Point, Styled as _, Window,
    canvas, px, size,
};

use super::is_phone;

/// How high and how wide what a finger has to hit is, at least.
pub const LEAST: f32 = 44.0;

struct Reached {
    own: Bounds<Pixels>,
    ground: Hitbox,
}

/// The controls of the frame being drawn, and the tap on its way to one.
#[derive(Clone, Default)]
struct Reaches {
    all: Rc<RefCell<Vec<Reached>>>,
    bound: Rc<RefCell<Option<Point<Pixels>>>>,
}

impl Global for Reaches {}

/// Laid in a control (`relative`) that answers to a tap.
pub fn reach() -> impl IntoElement {
    canvas(
        |bounds, window, cx| {
            if !is_phone(cx) || bounds.is_empty() {
                return;
            }
            let ground = Bounds::centered_at(
                bounds.center(),
                size(
                    bounds.size.width.max(px(LEAST)),
                    bounds.size.height.max(px(LEAST)),
                ),
            );
            let own = bounds.intersect(&window.content_mask().bounds);
            let ground = window.insert_hitbox(ground, HitboxBehavior::Normal);
            let all = cx.default_global::<Reaches>().all.clone();
            all.borrow_mut().push(Reached { own, ground });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A new frame: its controls say so anew as they are laid out.
pub(super) fn begin(cx: &mut App) {
    cx.default_global::<Reaches>().all.borrow_mut().clear();
}

/// Where on the control it means a tap at `at` goes, if beside one.
fn meant(all: &[Reached], at: Point<Pixels>, window: &Window) -> Option<Point<Pixels>> {
    let mut nearest: Option<(f32, Point<Pixels>)> = None;
    for r in all {
        if r.own.is_empty() || !r.ground.is_hovered(window) {
            continue;
        }
        if r.own.contains(&at) {
            return None;
        }
        // The nearest point of it, a little inside its edge.
        let inside = |v: Pixels, least: Pixels, most: Pixels| {
            let edge = px(1.0).min((most - least) / 2.0);
            v.clamp(least + edge, most - edge)
        };
        let to = Point {
            x: inside(at.x, r.own.left(), r.own.right()),
            y: inside(at.y, r.own.top(), r.own.bottom()),
        };
        let far = f32::from(at.x - to.x).hypot(f32::from(at.y - to.y));
        if nearest.is_none_or(|(d, _)| far < d) {
            nearest = Some((far, to));
        }
    }
    nearest.map(|(_, to)| to)
}

/// The press at `at`: whether it is on its way to a control beside it.
pub(super) fn down(at: Point<Pixels>, window: &Window, cx: &mut App) -> bool {
    let reaches = cx.default_global::<Reaches>().clone();
    let to = meant(&reaches.all.borrow(), at, window);
    *reaches.bound.borrow_mut() = to;
    to.is_some()
}

/// The release that ends it: where the tap goes.
pub(super) fn up(cx: &mut App) -> Option<Point<Pixels>> {
    cx.default_global::<Reaches>().bound.borrow_mut().take()
}
