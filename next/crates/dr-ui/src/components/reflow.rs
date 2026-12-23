//! Keeping a card in its place while a change of width lays its canvas out
//! again.
//!
//! A filled canvas gives way to its side sheet by placing its cards in fewer
//! columns, so the card just clicked could land far down the canvas, out of
//! sight (2026-12-23). [`ReflowAnchor`] scrolls the canvas by as far as that
//! card moved, so it stays at the height it was clicked at, and back again
//! when the sheet closes.
//!
//! The second click of a double click can still land on another card, or on
//! the sheet itself, once the first has moved things: [`on_second_click`]
//! says what it does instead.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, DispatchPhase, Global, IntoElement, MouseButton, MouseDownEvent, Styled, Window, canvas,
};

/// Where a card stands in its canvas's content: its top and its bottom.
pub type Placed = (f32, f32);

#[derive(Debug)]
struct Held {
    id: String,
    top: f32,
    width: f32,
    /// Its place is not final yet: heights were still guessed.
    settling: bool,
    /// The open sheet's card, kept until the reflow its closing brings.
    subject: bool,
}

/// What one frame of the canvas was laid out from.
pub struct Reflow<'a> {
    pub width: f32,
    /// How far down the content the window begins, and how tall it is.
    pub view_top: f32,
    pub view_h: f32,
    /// The card the side sheet is open on.
    pub subject: Option<&'a str>,
    /// Some heights of this layout are guesses a later frame corrects.
    pub settling: bool,
}

/// The card a canvas holds in place, from one frame to the next.
#[derive(Debug, Default)]
pub struct ReflowAnchor {
    held: Option<Held>,
}

impl ReflowAnchor {
    /// Where the window should begin in this frame's layout: where it did,
    /// moved with the held card when the canvas's width changed. The card is
    /// the sheet's while it is in the window, else the first one in it.
    ///
    /// `find` places a card in this layout; `first_from` names the first
    /// card that reaches below a height.
    pub fn follow(
        &mut self,
        frame: Reflow<'_>,
        find: impl Fn(&str) -> Option<Placed>,
        first_from: impl FnOnce(f32) -> Option<String>,
    ) -> f32 {
        let mut view_top = frame.view_top;
        let mut moved = None;
        if let Some(held) = &self.held
            && (held.settling || (held.width - frame.width).abs() > 0.5)
            && let Some((top, _)) = find(&held.id)
        {
            view_top = (view_top + top - held.top).max(0.0);
            moved = Some(top);
        }
        if let (Some(top), true, Some(held)) = (moved, frame.settling, self.held.as_mut()) {
            held.top = top;
            held.width = frame.width;
            held.settling = true;
            return view_top;
        }
        let in_view = |id: &str| {
            find(id)
                .filter(|(top, bottom)| *bottom > view_top && *top < view_top + frame.view_h)
                .map(|(top, _)| (id.to_owned(), top))
        };
        let subject = frame.subject.and_then(in_view).or_else(|| {
            self.held
                .as_ref()
                .filter(|h| h.subject && moved.is_none())
                .and_then(|h| in_view(&h.id))
        });
        let is_subject = subject.is_some();
        self.held = subject
            .or_else(|| first_from(view_top).and_then(|id| in_view(&id)))
            .map(|(id, top)| Held {
                id,
                top,
                width: frame.width,
                settling: frame.settling,
                subject: is_subject,
            });
        view_top
    }

    /// Forgets the held card: the next frame moves nothing.
    pub fn clear(&mut self) {
        self.held = None;
    }
}

/// Longer than any system's double click takes.
const SECOND_CLICK: Duration = Duration::from_secs(2);

type Again = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
struct SecondClick {
    again: Option<(Again, Instant)>,
    /// The double click was taken: a third press is still part of it.
    taken: bool,
}

impl Global for SecondClick {}

/// For the handler of a click that opens, turns or closes a side sheet: what
/// a second click of the same double click does, wherever the cards stand by
/// then.
pub fn on_second_click(again: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) {
    let second = cx.default_global::<SecondClick>();
    second.again = Some((Rc::new(again), Instant::now()));
}

/// Takes that second press before anything under the pointer hears it.
pub(super) fn second_click_layer() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                    return;
                }
                let second = cx.default_global::<SecondClick>();
                if e.click_count < 2 {
                    *second = SecondClick::default();
                    return;
                }
                let again = second
                    .again
                    .take()
                    .filter(|(_, at)| at.elapsed() < SECOND_CLICK);
                if again.is_none() && !second.taken {
                    return;
                }
                second.taken = true;
                cx.stop_propagation();
                if let Some((again, _)) = again {
                    again(window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Twelve cards 100 tall, placed in rows of `columns`.
    fn place(columns: usize) -> impl Fn(&str) -> Option<Placed> + Copy {
        move |id| {
            let row = (id.parse::<usize>().ok()? / columns) as f32;
            Some((row * 100.0, row * 100.0 + 100.0))
        }
    }

    fn first(columns: usize) -> impl Fn(f32) -> Option<String> + Copy {
        move |top| {
            (0..12)
                .map(|i| i.to_string())
                .find(|id| place(columns)(id).is_some_and(|(_, bottom)| bottom > top))
        }
    }

    fn frame(width: f32, view_top: f32, subject: Option<&str>) -> Reflow<'_> {
        Reflow {
            width,
            view_top,
            view_h: 250.0,
            subject,
            settling: false,
        }
    }

    #[test]
    fn the_clicked_card_keeps_its_height_when_the_sheet_opens_and_closes() {
        let mut anchor = ReflowAnchor::default();
        assert_eq!(
            anchor.follow(frame(600.0, 0.0, None), place(6), first(6)),
            0.0
        );
        // Card 9 is clicked in the second of two rows: the sheet opens, the
        // canvas is not narrower until the next frame.
        assert_eq!(
            anchor.follow(frame(600.0, 0.0, Some("9")), place(6), first(6)),
            0.0
        );
        // Three columns: it is in the fourth row now, 200 further down.
        assert_eq!(
            anchor.follow(frame(300.0, 0.0, Some("9")), place(3), first(3)),
            200.0
        );
        assert_eq!(
            anchor.follow(frame(300.0, 200.0, Some("9")), place(3), first(3)),
            200.0,
            "nothing moves while the width stays"
        );
        // Closed: gone from the sheet a frame before the width is back.
        assert_eq!(
            anchor.follow(frame(300.0, 200.0, None), place(3), first(3)),
            200.0
        );
        assert_eq!(
            anchor.follow(frame(600.0, 200.0, None), place(6), first(6)),
            0.0
        );
    }

    #[test]
    fn a_card_scrolled_out_of_the_window_no_longer_holds_it() {
        let mut anchor = ReflowAnchor::default();
        anchor.follow(frame(300.0, 0.0, Some("0")), place(3), first(3));
        // The author scrolled on to the last row, then closed the sheet: the
        // row in the window stays, not the card far above.
        anchor.follow(frame(300.0, 300.0, Some("0")), place(3), first(3));
        assert_eq!(
            anchor.follow(frame(600.0, 300.0, None), place(6), first(6)),
            100.0,
            "card 9 from the fourth row to the second, at the window's top"
        );
    }

    #[test]
    fn a_card_whose_neighbours_are_still_being_measured_is_followed_to_the_end() {
        let mut anchor = ReflowAnchor::default();
        anchor.follow(frame(600.0, 0.0, Some("9")), place(6), first(6));
        let guess = |id: &str| place(3)(id).map(|(a, b)| (a * 2.0, b * 2.0));
        let settling = Reflow {
            settling: true,
            ..frame(300.0, 0.0, Some("9"))
        };
        assert_eq!(anchor.follow(settling, guess, first(3)), 500.0);
        assert_eq!(
            anchor.follow(frame(300.0, 500.0, Some("9")), place(3), first(3)),
            200.0
        );
    }
}
