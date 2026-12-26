//! Two fingers, before GPUI follows the first of them. Not upstream's.
//!
//! GPUI's recognizer follows one touch and leaves the others out, but it has
//! an event for a pinch, which a Mac's trackpad sends it. [`Pinches`] reads
//! the same event out of two fingers: whatever answers to a trackpad's pinch
//! answers to them. Until they have moved apart or together by [`SLOP`] they
//! may be anything, and GPUI goes on with the first one; from then on they are
//! a pinch, and the touches GPUI has are cancelled, so that what one finger
//! had begun (a pan, a hold) ends there.

use gpui::{Modifiers, PinchEvent, Pixels, Point, TouchPhase, point, px};

/// How much nearer or further apart two fingers get before they are a pinch:
/// as far as one finger goes before it is a pan (`GestureTuning`).
const SLOP: Pixels = px(8.0);

/// What happened to the fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// One was put down; how many are down now is how many are given.
    Down,
    Moved,
    /// The one with this id is lifting; it is still among those given.
    Up(i32),
    Cancelled,
}

/// A finger's id, as long as it is down, and where it is in the window.
pub(crate) type Finger = (i32, Point<Pixels>);

/// What to do with the fingers of one event.
#[derive(Clone, Debug)]
pub(crate) enum Reading {
    /// They are touches like any others.
    Touches,
    /// They are a pinch, and this is its step. It has just begun when the
    /// step's phase is `Started`: cancel the touches given out before.
    Pinch(PinchEvent),
    /// They are a pinch in which nothing changed.
    Nothing,
}

/// Two fingers and how they stood last.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Two {
    ids: [i32; 2],
    apart: Pixels,
    middle: Point<Pixels>,
}

impl Two {
    fn of(ids: [i32; 2], fingers: &[Finger]) -> Option<Self> {
        let at = |id| Some(fingers.iter().find(|(of, _)| *of == id)?.1);
        let (a, b) = (at(ids[0])?, at(ids[1])?);
        let across = a - b;
        Some(Self {
            ids,
            apart: px(f32::from(across.x).hypot(f32::from(across.y))),
            middle: point((a.x + b.x) / 2.0, (a.y + b.y) / 2.0),
        })
    }
}

/// The two fingers followed, from the second put down to the first lifted.
#[derive(Debug, Default)]
pub(crate) enum Pinches {
    #[default]
    None,
    /// They were put down like this, and are no pinch yet.
    Maybe(Two),
    /// They are one, and stood like this at its last step.
    Going(Two),
}

impl Pinches {
    pub(crate) fn step(&mut self, change: Change, fingers: &[Finger]) -> Reading {
        match (&mut *self, change) {
            (Self::Going(last), Change::Cancelled) => {
                let over = step(last.middle, 0.0, TouchPhase::Cancelled);
                *self = Self::None;
                over
            }
            // Two fingers hardly ever lift together. Once one is off, the
            // other is no pinch: it is over where the two were last.
            (Self::Going(last), Change::Up(id)) if last.ids.contains(&id) => {
                let over = step(last.middle, 0.0, TouchPhase::Ended);
                *self = Self::None;
                over
            }
            (Self::Going(last), Change::Moved) => match Two::of(last.ids, fingers) {
                Some(now) if now.apart != last.apart || now.middle != last.middle => {
                    let by = now.apart.max(px(1.0)) / last.apart.max(px(1.0));
                    *last = now;
                    step(now.middle, by - 1.0, TouchPhase::Moved)
                }
                _ => Reading::Nothing,
            },
            (Self::Going(_), _) => Reading::Nothing,
            (Self::Maybe(first), Change::Moved) => match Two::of(first.ids, fingers) {
                Some(now) if (now.apart - first.apart).abs() > SLOP => {
                    // From where they are now, not from where they were put
                    // down: the page does not jump by the slop.
                    *self = Self::Going(now);
                    step(now.middle, 0.0, TouchPhase::Started)
                }
                _ => Reading::Touches,
            },
            (_, Change::Down) => {
                *self = match fingers {
                    [(a, _), (b, _)] => Two::of([*a, *b], fingers).map_or(Self::None, Self::Maybe),
                    _ => Self::None,
                };
                Reading::Touches
            }
            (Self::Maybe(first), Change::Up(id)) if !first.ids.contains(&id) => Reading::Touches,
            (Self::None, _) => Reading::Touches,
            (Self::Maybe(_), Change::Up(_) | Change::Cancelled) => {
                *self = Self::None;
                Reading::Touches
            }
        }
    }
}

fn step(position: Point<Pixels>, delta: f32, phase: TouchPhase) -> Reading {
    Reading::Pinch(PinchEvent {
        position,
        delta,
        modifiers: Modifiers::default(),
        phase,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    /// A finger down at 100, 200, and a second one 100 to its right.
    fn two_down() -> Pinches {
        let mut pinches = Pinches::default();
        let first = (4, at(100.0, 200.0));
        assert!(matches!(
            pinches.step(Change::Down, &[first]),
            Reading::Touches
        ));
        let second = (7, at(200.0, 200.0));
        assert!(matches!(
            pinches.step(Change::Down, &[first, second]),
            Reading::Touches
        ));
        pinches
    }

    fn pinch(reading: Reading) -> (TouchPhase, Point<Pixels>, f32) {
        match reading {
            Reading::Pinch(e) => (e.phase, e.position, e.delta),
            other => panic!("no pinch but {other:?}"),
        }
    }

    #[test]
    fn two_fingers_apart_are_a_pinch_about_their_middle() {
        let mut p = two_down();
        let near = [(4, at(97.0, 200.0)), (7, at(204.0, 200.0))];
        assert!(matches!(p.step(Change::Moved, &near), Reading::Touches));
        let begun = [(4, at(90.0, 200.0)), (7, at(210.0, 200.0))];
        assert_eq!(
            pinch(p.step(Change::Moved, &begun)),
            (TouchPhase::Started, at(150.0, 200.0), 0.0)
        );
        // Half as far again, and carried along: 120 apart becomes 180.
        let wider = [(4, at(70.0, 220.0)), (7, at(250.0, 220.0))];
        let (phase, middle, delta) = pinch(p.step(Change::Moved, &wider));
        assert_eq!((phase, middle), (TouchPhase::Moved, at(160.0, 220.0)));
        assert!((delta - 0.5).abs() < 1e-5, "{delta}");
        assert!(matches!(p.step(Change::Moved, &wider), Reading::Nothing));
        assert_eq!(
            pinch(p.step(Change::Up(7), &wider)),
            (TouchPhase::Ended, at(160.0, 220.0), 0.0)
        );
        // The finger left behind starts nothing.
        let left = [(4, at(20.0, 220.0))];
        assert!(matches!(p.step(Change::Moved, &left), Reading::Touches));
        assert!(matches!(p.step(Change::Up(4), &left), Reading::Touches));
    }

    #[test]
    fn two_fingers_side_by_side_are_left_to_gpui() {
        let mut p = two_down();
        for n in 1..40 {
            let y = 200.0 - n as f32 * 10.0;
            let moved = [(4, at(100.0, y)), (7, at(203.0, y))];
            assert!(matches!(p.step(Change::Moved, &moved), Reading::Touches));
        }
        let last = [(4, at(100.0, 0.0)), (7, at(200.0, 0.0))];
        assert!(matches!(p.step(Change::Up(4), &last), Reading::Touches));
        // One finger alone is never a pinch, however far it goes.
        assert!(matches!(
            p.step(Change::Moved, &[(7, at(600.0, 0.0))]),
            Reading::Touches
        ));
    }

    #[test]
    fn a_finger_put_down_again_begins_another() {
        let mut p = two_down();
        let begun = [(4, at(50.0, 200.0)), (7, at(250.0, 200.0))];
        p.step(Change::Moved, &begun);
        p.step(Change::Up(4), &begun);
        let again = [(4, at(150.0, 200.0)), (7, at(250.0, 200.0))];
        assert!(matches!(p.step(Change::Down, &again), Reading::Touches));
        let closer = [(4, at(180.0, 200.0)), (7, at(250.0, 200.0))];
        assert_eq!(pinch(p.step(Change::Moved, &closer)).0, TouchPhase::Started);
    }

    #[test]
    fn a_third_finger_changes_nothing() {
        let mut p = two_down();
        let begun = [(4, at(50.0, 200.0)), (7, at(250.0, 200.0))];
        p.step(Change::Moved, &begun);
        let three = [begun[0], begun[1], (9, at(0.0, 0.0))];
        assert!(matches!(p.step(Change::Down, &three), Reading::Nothing));
        assert!(matches!(p.step(Change::Up(9), &three), Reading::Nothing));
        let wider = [(4, at(0.0, 200.0)), (7, at(300.0, 200.0))];
        assert_eq!(pinch(p.step(Change::Moved, &wider)).2, 0.5);
    }

    #[test]
    fn the_system_takes_a_pinch_away() {
        let mut p = two_down();
        let begun = [(4, at(50.0, 200.0)), (7, at(250.0, 200.0))];
        p.step(Change::Moved, &begun);
        assert_eq!(
            pinch(p.step(Change::Cancelled, &begun)).0,
            TouchPhase::Cancelled
        );
        assert!(matches!(
            p.step(Change::Cancelled, &begun),
            Reading::Touches
        ));
    }

    /// Fingers on one spot divide by nothing.
    #[test]
    fn fingers_that_meet_stay_finite() {
        let mut p = two_down();
        let met = [(4, at(150.0, 200.0)), (7, at(150.0, 200.0))];
        p.step(Change::Moved, &met);
        let apart = [(4, at(100.0, 200.0)), (7, at(200.0, 200.0))];
        assert!(pinch(p.step(Change::Moved, &apart)).2.is_finite());
    }
}
