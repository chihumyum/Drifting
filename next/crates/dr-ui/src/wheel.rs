//! Whose the wheel is where one thing that scrolls lies in another: a grid,
//! a list or a board in an entry's page.
//!
//! What is under the pointer scrolls as long as it has somewhere to go that
//! way; what has not leaves the wheel to what is around it (the author,
//! 2026-12-29: 「鼠标放情节规划器上面时，滚动会失灵」). The two never move at
//! once (2026-12-09), and whichever a turn of the wheel began with keeps it
//! to its end, as in a browser: a grid scrolled to its foot does not pull
//! the page along, and a page scrolled past a grid is not caught by it. The
//! next turn is weighed afresh.
//!
//! The one inside says [`SharesWheel::shares_wheel`]; the one around
//! ([`crate::components::scroll_y`], an entry's page) [`around`].
//!
//! A finger's push stays with what it began on: GPUI holds it there.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, DispatchPhase, Global, InteractiveElement, ListOffset, ListState, ParentElement,
    Pixels, Point, ScrollEvent, ScrollHandle, ScrollSource, Styled as _, TouchPhase, canvas, px,
};

/// Notches this far apart are two turns of a mouse's wheel, as in a browser.
/// A trackpad says when a turn begins.
const PAUSE: Duration = Duration::from_millis(500);
/// The pointer this far from where it was: a mouse's wheel turns over
/// something else now.
const STRAY: f32 = 10.0;

/// One turn of the wheel: from the first push to where it comes to rest.
#[derive(Default)]
struct Turn {
    whose: Option<Whose>,
    last: Option<(Instant, Point<Pixels>)>,
}

impl Global for Turn {}

/// Who a turn of the wheel began with.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    /// One that lies in another, by where it is in the window: it stays there
    /// while the wheel is its own.
    Inside(Bounds<Pixels>),
    Around,
}

/// Something that scrolls and lies in something that does.
pub trait Scrolls: Clone + 'static {
    /// How far it is scrolled.
    type At: Copy + 'static;
    fn at(&self) -> Self::At;
    fn back_to(&self, at: Self::At);
    /// Whether a push from `was` up (else down) moves it.
    fn moves(&self, was: Self::At, up: bool) -> bool;
    /// Where it is in the window.
    fn view(&self) -> Bounds<Pixels>;
}

impl Scrolls for ScrollHandle {
    type At = Point<Pixels>;
    fn at(&self) -> Self::At {
        self.offset()
    }
    fn back_to(&self, at: Self::At) {
        self.set_offset(at);
    }
    // GPUI adds the push as it is and keeps it within the ends at the next
    // layout: where it was says whether there was anywhere to go.
    fn moves(&self, was: Self::At, up: bool) -> bool {
        if up {
            was.y < px(-0.5)
        } else {
            was.y > px(0.5) - self.max_offset().y
        }
    }
    fn view(&self) -> Bounds<Pixels> {
        self.bounds()
    }
}

impl Scrolls for ListState {
    type At = ListOffset;
    fn at(&self) -> Self::At {
        self.logical_scroll_top()
    }
    fn back_to(&self, at: Self::At) {
        self.scroll_to(at);
    }
    // A list keeps within its ends at once: it moved or it did not.
    fn moves(&self, was: Self::At, _: bool) -> bool {
        let now = self.at();
        now.item_ix != was.item_ix || (now.offset_in_item - was.offset_in_item).abs() > px(0.5)
    }
    fn view(&self) -> Bounds<Pixels> {
        self.viewport_bounds()
    }
}

/// Says a push of the wheel came, before anything hears it.
fn heard(e: &ScrollEvent, cx: &mut App) {
    let now = cx.background_executor().now();
    let turn = cx.default_global::<Turn>();
    let goes_on = e.touch_phase != TouchPhase::Started
        && turn.last.is_some_and(|(at, place)| {
            let (dx, dy) = (e.position.x - place.x, e.position.y - place.y);
            now.saturating_duration_since(at) < PAUSE
                && (e.delta.precise() || dx.abs().max(dy.abs()) <= px(STRAY))
        })
        && !matches!(turn.whose, Some(Whose::Inside(view)) if !view.contains(&e.position));
    if !goes_on {
        turn.whose = None;
    }
    turn.last = Some((now, e.position));
}

/// Said by what scrolls round others as it takes a push of the wheel: the
/// turn is its own, whatever comes under the pointer.
pub fn around(e: &ScrollEvent, cx: &mut App) {
    if e.source != ScrollSource::Touch && e.delta.pixel_delta(px(1.0)).y != px(0.0) {
        cx.default_global::<Turn>()
            .whose
            .get_or_insert(Whose::Around);
    }
}

pub trait SharesWheel: ParentElement + InteractiveElement {
    /// It scrolls in something that scrolls up and down, and has the wheel as
    /// long as it has somewhere to go. On the element that scrolls itself
    /// (`scroll` is what it tracks), or on the one round a `list()`.
    fn shares_wheel<S: Scrolls>(self, scroll: &S) -> Self {
        let was = Rc::new(Cell::new(None));
        let (before, reads, scroll) = (was.clone(), scroll.clone(), scroll.clone());
        self.child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            heard(e, cx);
                            before.set(Some(reads.at()));
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_0(),
        )
        // GPUI has moved it by now: its own listener goes before this one.
        .on_scroll(move |e, window, cx| {
            let by = e.delta.pixel_delta(window.line_height());
            // What goes sideways ends here: a page, which only goes up and
            // down, would go down by it.
            if e.source == ScrollSource::Touch || by.x.abs() > by.y.abs() {
                cx.stop_propagation();
                return;
            }
            let Some(was) = was.get().filter(|_| by.y != px(0.0)) else {
                return;
            };
            let me = Whose::Inside(scroll.view());
            let turn = cx.default_global::<Turn>();
            let mine = match turn.whose {
                Some(whose) => whose == me,
                None => scroll.moves(was, by.y > px(0.0)),
            };
            if mine {
                turn.whose = Some(me);
                cx.stop_propagation();
            } else {
                scroll.back_to(was);
            }
        })
    }
}

impl<E: ParentElement + InteractiveElement> SharesWheel for E {}
