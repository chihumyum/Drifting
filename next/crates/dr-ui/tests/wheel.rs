//! Whose the wheel is where one thing that scrolls lies in another
//! ([`dr_ui::wheel`]).

use std::time::Duration;

use dr_ui::{
    components::{scroll_x_inside, scroll_y},
    wheel::SharesWheel as _,
};
use gpui::{
    Context, InteractiveElement as _, IntoElement, ListAlignment, ListState, ParentElement as _,
    Pixels, Point, Render, ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchPhase, VisualTestContext,
    Window, div, list, point, px, size,
};

/// A page 400 high over a long column: a box 200 high and as wide as the page
/// with a grid `wide` × `tall` in it, a list of ten rows, a row that goes on
/// sideways, and blank paper.
struct Page {
    page: ScrollHandle,
    grid: ScrollHandle,
    rows: ListState,
    row: ScrollHandle,
    wide: f32,
    tall: f32,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        scroll_y("page")
            .size_full()
            .track_scroll(&self.page)
            .child(
                div()
                    .id("grid")
                    .debug_selector(|| "grid".into())
                    .w_full()
                    .h(px(200.0))
                    .overflow_scroll()
                    .track_scroll(&self.grid)
                    .shares_wheel(&self.grid)
                    .child(div().w(px(self.wide)).h(px(self.tall))),
            )
            .child(
                div()
                    .id("rows")
                    .debug_selector(|| "rows".into())
                    .w_full()
                    .h(px(100.0))
                    .shares_wheel(&self.rows)
                    .child(
                        list(self.rows.clone(), |_, _, _| {
                            div().w_full().h(px(20.0)).into_any_element()
                        })
                        .size_full(),
                    ),
            )
            .child(
                scroll_x_inside("row", cx)
                    .debug_selector(|| "row".into())
                    .w_full()
                    .h(px(40.0))
                    .track_scroll(&self.row)
                    .child(div().w(px(900.0)).h(px(40.0))),
            )
            .child(div().w_full().h(px(2000.0)))
    }
}

struct Turned {
    page: ScrollHandle,
    grid: ScrollHandle,
    rows: ListState,
    row: ScrollHandle,
}

impl Turned {
    fn page(&self) -> f32 {
        -f32::from(self.page.offset().y)
    }
    fn grid(&self) -> f32 {
        -f32::from(self.grid.offset().y)
    }
    fn rows(&self) -> f32 {
        let at = self.rows.logical_scroll_top();
        at.item_ix as f32 * 20.0 + f32::from(at.offset_in_item)
    }
}

fn open(cx: &mut TestAppContext, wide: f32, tall: f32) -> (Turned, &mut VisualTestContext) {
    let turned = Turned {
        page: ScrollHandle::new(),
        grid: ScrollHandle::new(),
        rows: ListState::new(10, ListAlignment::Top, px(400.0)),
        row: ScrollHandle::new(),
    };
    let page = Page {
        page: turned.page.clone(),
        grid: turned.grid.clone(),
        rows: turned.rows.clone(),
        row: turned.row.clone(),
        wide,
        tall,
    };
    let (_, vcx) = cx.add_window_view(|_, _| page);
    vcx.simulate_resize(size(px(400.0), px(400.0)));
    draw(vcx);
    (turned, vcx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Point<Pixels> {
    cx.debug_bounds(name).expect(name).center()
}

fn push(cx: &mut VisualTestContext, position: Point<Pixels>, by: (f32, f32), phase: TouchPhase) {
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(by.0), px(by.1))),
        touch_phase: phase,
        ..ScrollEvent::default()
    });
    draw(cx);
}

/// A trackpad's turn: it says when it begins.
fn turn(cx: &mut VisualTestContext, position: Point<Pixels>, by: &[(f32, f32)]) {
    push(cx, position, (0.0, 0.0), TouchPhase::Started);
    for by in by {
        push(cx, position, *by, TouchPhase::Moved);
    }
}

/// A mouse's wheel, notch by notch, `apart` from one another.
fn notches(cx: &mut VisualTestContext, position: Point<Pixels>, lines: &[f32], apart: Duration) {
    for lines in lines {
        cx.executor().advance_clock(apart);
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0.0, *lines)),
            touch_phase: TouchPhase::Moved,
            ..ScrollEvent::default()
        });
        draw(cx);
    }
}

const QUICK: Duration = Duration::from_millis(80);
const LATER: Duration = Duration::from_millis(700);

/// The author, 2026-12-29: 「鼠标放情节规划器上面时，滚动会失灵」. A grid with
/// all its rows in sight has no use for a wheel up or down.
#[gpui::test]
fn what_fits_leaves_the_wheel_to_the_page(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 900.0, 150.0);
    let over = at(cx, "grid");
    turn(cx, over, &[(0.0, -50.0), (4.0, -30.0)]);
    assert_eq!((turned.page(), turned.grid()), (80.0, 0.0));
}

#[gpui::test]
fn what_goes_further_scrolls_first_and_never_with_the_page(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 400.0, 300.0);
    let over = at(cx, "grid");
    turn(cx, over, &[(0.0, -60.0), (0.0, -60.0), (0.0, -60.0)]);
    assert_eq!(
        (turned.page(), turned.grid()),
        (0.0, 100.0),
        "at its foot the turn is still its own"
    );
    turn(cx, over, &[(0.0, -60.0)]);
    assert_eq!((turned.page(), turned.grid()), (60.0, 100.0), "the next");
    // The other way it has somewhere to go again.
    let over = at(cx, "grid");
    turn(cx, over, &[(0.0, 30.0)]);
    assert_eq!((turned.page(), turned.grid()), (60.0, 70.0));
}

/// The page's own turn goes on over a grid that comes under the pointer.
#[gpui::test]
fn a_page_scrolled_past_a_grid_is_not_caught_by_it(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 400.0, 900.0);
    turned.page.set_offset(point(px(0.0), px(-250.0)));
    draw(cx);
    // Paper under the pointer; the grid comes down to it.
    let still = point(px(200.0), px(120.0));
    turn(cx, still, &[(0.0, 100.0), (0.0, 80.0), (0.0, 30.0)]);
    assert_eq!((turned.page(), turned.grid()), (40.0, 0.0));
    let grid = cx.debug_bounds("grid").unwrap();
    assert!(grid.contains(&still), "it lies under the pointer");
    turn(cx, still, &[(0.0, -30.0)]);
    assert_eq!((turned.page(), turned.grid()), (40.0, 30.0));
}

/// A mouse's wheel does not say when a turn begins: a pause does.
#[gpui::test]
fn a_pause_begins_another_turn_of_a_mouses_wheel(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 400.0, 230.0);
    let over = at(cx, "grid");
    notches(cx, over, &[-3.0, -3.0, -3.0], QUICK);
    assert_eq!((turned.page(), turned.grid()), (0.0, 30.0));
    notches(cx, over, &[-3.0], LATER);
    assert!(turned.page() > 0.0);
    let page = turned.page();
    // The pointer gone elsewhere: the blank paper scrolls at once.
    turned.page.set_offset(point(px(0.0), px(0.0)));
    turned.grid.set_offset(point(px(0.0), px(0.0)));
    draw(cx);
    notches(cx, over, &[-3.0], LATER);
    notches(cx, point(px(200.0), px(380.0)), &[-3.0], QUICK);
    assert_eq!((turned.page(), turned.grid()), (page, 30.0));
}

/// A page goes up and down only, and GPUI has it go down by a push sideways:
/// one over a grid ends there.
#[gpui::test]
fn what_goes_sideways_stays(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 500.0, 150.0);
    let over = at(cx, "grid");
    turn(cx, over, &[(-60.0, 0.0), (-60.0, -10.0), (-60.0, 0.0)]);
    assert_eq!(turned.grid.offset().x, px(-100.0));
    assert_eq!(turned.page(), 0.0);
    // So does one over a row that only goes sideways; up and down is the
    // page's.
    let over = at(cx, "row");
    turn(cx, over, &[(-60.0, 0.0)]);
    assert_eq!((turned.row.offset().x, turned.page()), (px(-60.0), 0.0));
    turn(cx, over, &[(0.0, -30.0)]);
    assert_eq!((turned.row.offset().x, turned.page()), (px(-60.0), 30.0));
}

#[gpui::test]
fn a_list_shares_the_wheel_the_same_way(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 400.0, 150.0);
    let over = at(cx, "rows");
    turn(cx, over, &[(0.0, -70.0), (0.0, -70.0)]);
    assert_eq!((turned.page(), turned.rows()), (0.0, 100.0));
    turn(cx, over, &[(0.0, -40.0)]);
    assert_eq!((turned.page(), turned.rows()), (40.0, 100.0));
    // The page's turn leaves it where it is.
    let over = at(cx, "rows");
    turn(cx, over, &[(0.0, -10.0), (0.0, 20.0)]);
    assert_eq!((turned.page(), turned.rows()), (30.0, 100.0));
}

/// A finger's push stays with what it began on.
#[gpui::test]
fn a_finger_keeps_to_what_it_began_on(cx: &mut TestAppContext) {
    let (turned, cx) = open(cx, 400.0, 150.0);
    let position = at(cx, "grid");
    for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended] {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            touch_phase: phase,
            source: ScrollSource::Touch,
            ..ScrollEvent::default()
        });
        draw(cx);
    }
    assert_eq!((turned.page(), turned.grid()), (0.0, 0.0));
}
