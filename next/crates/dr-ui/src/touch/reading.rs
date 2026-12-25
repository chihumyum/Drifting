//! A chart under a finger: its parts are too fine to be hit one by one, so
//! it is asked where the finger is, not which part of it was.

use gpui::{
    App, Bounds, DispatchPhase, Global, HitboxBehavior, IntoElement, LongPressEvent, MouseButton,
    MouseUpEvent, Pixels, Point, SharedString, Styled as _, TouchPhase, Window, canvas, point,
};

use super::{hand_on, is_phone, nowhere};

/// The chart the finger that is held reads.
#[derive(Default)]
struct Reading(Option<SharedString>);

impl Global for Reading {}

/// Where `at` is in `bounds`, as a share of its width and of its height.
fn share(at: Point<Pixels>, bounds: Bounds<Pixels>) -> Point<f32> {
    let of = |at: Pixels, size: Pixels| {
        let share = f32::from(at) / f32::from(size).max(1.0);
        share.clamp(0.0, 1.0)
    };
    let from = at - bounds.origin;
    point(
        of(from.x, bounds.size.width),
        of(from.y, bounds.size.height),
    )
}

/// Laid in a chart (`relative`): `read` is told where the finger held on it
/// is, as shares of the chart's width and height (0 to 1), and again wherever
/// it goes until it lifts; `tap` where it was tapped. A page scrolled from
/// the chart is scrolled as from anywhere.
pub fn reads(
    name: impl Into<SharedString>,
    tap: impl Fn(Point<f32>, &mut Window, &mut App) + 'static,
    read: impl Fn(Point<f32>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let name = name.into();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            let over = hitbox.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && over.is_hovered(window)
                {
                    tap(share(e.position, bounds), window, cx);
                }
            });
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                let reading = &mut cx.default_global::<Reading>().0;
                match (e.phase, phase) {
                    (TouchPhase::Started, DispatchPhase::Capture) => *reading = None,
                    (TouchPhase::Started, DispatchPhase::Bubble) => {
                        if !hitbox.is_hovered(window) {
                            return;
                        }
                        *reading = Some(name.clone());
                        window.prevent_default();
                        cx.stop_propagation();
                        read(share(e.start_position, bounds), window, cx);
                    }
                    (_, DispatchPhase::Capture) if reading.as_ref() == Some(&name) => {
                        let lifted = e.phase != TouchPhase::Moved;
                        if lifted {
                            *reading = None;
                        }
                        cx.stop_propagation();
                        if lifted {
                            // Nothing stays lit where the finger was.
                            hand_on(nowhere(), window, cx);
                        } else {
                            read(share(e.position, bounds), window, cx);
                        }
                    }
                    _ => {}
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
