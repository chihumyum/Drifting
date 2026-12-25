//! Two fingers on a canvas that can be looked at nearer.
//!
//! GPUI 0.3.0 follows one finger, so the phone's host reads two of them
//! itself and tells of them as it would of a trackpad's pinch
//! ([`PinchEvent`]): the place is the middle between the fingers, the change
//! is this step's, and the one finger GPUI followed is taken away first.

use gpui::{
    App, DispatchPhase, Global, HitboxBehavior, IntoElement, PinchEvent, Pixels, Point,
    SharedString, Styled as _, TouchPhase, Window, canvas,
};

use super::{hand_on, is_phone, nowhere};

/// The furthest one step goes: a phone that stood still for a moment still
/// catches up, and nonsense does nothing.
const STEP: (f32, f32) = (0.25, 4.0);

/// One step of two fingers on what [`pinches`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    /// How many times larger it gets: 1.1 is a tenth larger.
    pub by: f32,
    /// What was between the fingers, at `from` in the window, is at `to`.
    pub from: Point<Pixels>,
    pub to: Point<Pixels>,
    /// The fingers are off: what is worth keeping is kept now.
    pub over: bool,
}

/// What a phone's host makes of the system's own pinch: the steps a trackpad
/// would send. The system says how far apart the fingers are against how far
/// they were at the start, and where the middle of those still down is.
///
/// Two fingers hardly ever lift together, and once one is off that middle is
/// the other finger: the pinch is over there, where the middle of the two was
/// last. A finger put down again begins another.
#[derive(Default)]
pub struct Fingers(Option<(f64, Point<Pixels>)>);

impl Fingers {
    /// `scale` and `at` as the system gives them, with how many fingers are
    /// down; `phase` is the system's.
    pub fn step(
        &mut self,
        phase: TouchPhase,
        down: usize,
        scale: f64,
        at: Point<Pixels>,
    ) -> Option<PinchEvent> {
        let going = matches!(phase, TouchPhase::Started | TouchPhase::Moved) && down >= 2;
        let (phase, position, delta) = match (self.0, going) {
            (None, true) => (TouchPhase::Started, at, 0.0),
            (Some((before, _)), true) => (
                TouchPhase::Moved,
                at,
                scale / before.max(f64::EPSILON) - 1.0,
            ),
            (Some((_, last)), false) if phase == TouchPhase::Cancelled => {
                (TouchPhase::Cancelled, last, 0.0)
            }
            (Some((_, last)), false) => (TouchPhase::Ended, last, 0.0),
            (None, false) => return None,
        };
        self.0 = going.then_some((scale, at));
        Some(PinchEvent {
            position,
            delta: delta as f32,
            modifiers: Default::default(),
            phase,
        })
    }
}

/// The canvas two fingers were put down on, and where their middle was last.
#[derive(Default)]
struct Pinching(Option<(SharedString, Point<Pixels>)>);

impl Global for Pinching {}

/// Laid in a canvas that is drawn larger and smaller, under what floats over
/// it (`relative`): `step` is told of two fingers put down on it, and of
/// those alone, wherever they go until they lift. Two that came down on a
/// card, a menu or a button over it (what occludes it) never reach it.
pub fn pinches(
    name: impl Into<SharedString>,
    step: impl Fn(Pinch, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let name = name.into();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            window.on_mouse_event(move |e: &PinchEvent, phase, window, cx| {
                let pinching = &mut cx.default_global::<Pinching>().0;
                let from = match (e.phase, phase) {
                    // Whoever had the last ones: these are not theirs.
                    (TouchPhase::Started, DispatchPhase::Capture) => {
                        *pinching = None;
                        return;
                    }
                    (TouchPhase::Started, DispatchPhase::Bubble) => {
                        if !hitbox.is_hovered(window) {
                            return;
                        }
                        e.position
                    }
                    (_, DispatchPhase::Capture) => match pinching {
                        Some((of, last)) if *of == name => *last,
                        _ => return,
                    },
                    _ => return,
                };
                let over = matches!(e.phase, TouchPhase::Ended | TouchPhase::Cancelled);
                *pinching = (!over).then(|| (name.clone(), e.position));
                cx.stop_propagation();
                let by = 1.0 + e.delta;
                let by = if by.is_finite() { by } else { 1.0 };
                step(
                    Pinch {
                        by: by.clamp(STEP.0, STEP.1),
                        from,
                        to: e.position,
                        over,
                    },
                    window,
                    cx,
                );
                if over {
                    // Nothing stays lit where the fingers were.
                    hand_on(nowhere(), window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
