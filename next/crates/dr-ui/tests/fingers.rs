//! Two fingers on a canvas ([`touch::pinches`]) and one on a chart
//! ([`touch::reads`]): whose they are, and what they are told.

use std::time::Duration;

use dr_ui::{
    components::scroll_y,
    theme::ThemeSettings,
    touch::{self, Pinch},
};
use gpui::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, PinchEvent,
    PlatformInput, Point, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, div, point, px,
    size,
};

const W: f32 = 393.0;

/// Two canvases, one under the other, with a card over the first; a page
/// under them with a chart on it.
#[derive(Default)]
struct Host {
    upper: Vec<Pinch>,
    lower: Vec<Pinch>,
    read: Vec<Point<f32>>,
    tapped: Vec<Point<f32>>,
    scroll: ScrollHandle,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (upper, lower) = (cx.weak_entity(), cx.weak_entity());
        let (read, tapped) = (cx.weak_entity(), cx.weak_entity());
        div()
            .size_full()
            .child(
                div()
                    .relative()
                    .h(px(200.0))
                    .child(touch::pinches("upper", move |e, _, cx| {
                        upper.update(cx, |host, _| host.upper.push(e)).ok();
                    }))
                    .child(
                        div()
                            .id("card")
                            .absolute()
                            .left(px(20.0))
                            .top(px(20.0))
                            .size(px(100.0))
                            .occlude(),
                    ),
            )
            .child(
                div()
                    .relative()
                    .h(px(200.0))
                    .child(touch::pinches("lower", move |e, _, cx| {
                        lower.update(cx, |host, _| host.lower.push(e)).ok();
                    })),
            )
            .child(
                scroll_y("page")
                    .h(px(300.0))
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .relative()
                            .h(px(100.0))
                            .w(px(200.0))
                            .child(touch::reads(
                                "chart",
                                move |at, _, cx| {
                                    tapped.update(cx, |host, _| host.tapped.push(at)).ok();
                                },
                                move |at, _, cx| {
                                    read.update(cx, |host, _| host.read.push(at)).ok();
                                },
                            )),
                    )
                    .child(div().h(px(2000.0))),
            )
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn host(cx: &mut TestAppContext, phone: bool) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(ThemeSettings {
            phone,
            ..Default::default()
        });
    });
    let (view, cx) = cx.add_window_view(|_, _| Host::default());
    cx.simulate_resize(size(px(W), px(852.0)));
    pump(cx);
    (view, cx)
}

fn pinch(cx: &mut VisualTestContext, phase: TouchPhase, at: (f32, f32), delta: f32) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Pinch(PinchEvent {
                position: point(px(at.0), px(at.1)),
                delta,
                phase,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, at: (f32, f32)) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: point(px(at.0), px(at.1)),
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

#[gpui::test]
fn two_fingers_are_the_canvas_they_came_down_on(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, true);
    pinch(cx, TouchPhase::Started, (200.0, 100.0), 0.0);
    pinch(cx, TouchPhase::Moved, (210.0, 120.0), 0.1);
    // Their middle goes over the other canvas, and over the card.
    pinch(cx, TouchPhase::Moved, (210.0, 300.0), -0.2);
    pinch(cx, TouchPhase::Moved, (60.0, 60.0), 0.0);
    pinch(cx, TouchPhase::Ended, (60.0, 60.0), 0.0);
    view.read_with(cx, |host, _| {
        assert!(host.lower.is_empty());
        let by: Vec<f32> = host.upper.iter().map(|e| e.by).collect();
        assert_eq!(by, [1.0, 1.1, 0.8, 1.0, 1.0]);
        for (one, next) in host.upper.iter().zip(&host.upper[1..]) {
            assert_eq!(one.to, next.from, "each goes on from where the last was");
        }
        let over: Vec<bool> = host.upper.iter().map(|e| e.over).collect();
        assert_eq!(over, [false, false, false, false, true]);
    });
    // Off again: what comes without a beginning is no one's.
    pinch(cx, TouchPhase::Moved, (200.0, 100.0), 0.5);
    assert_eq!(view.read_with(cx, |host, _| host.upper.len()), 5);
}

#[gpui::test]
fn two_fingers_on_a_card_never_reach_the_canvas_under_it(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, true);
    pinch(cx, TouchPhase::Started, (60.0, 60.0), 0.0);
    pinch(cx, TouchPhase::Moved, (200.0, 150.0), 0.3);
    pinch(cx, TouchPhase::Ended, (200.0, 300.0), 0.0);
    view.read_with(cx, |host, _| {
        assert!(host.upper.is_empty() && host.lower.is_empty());
    });
}

#[gpui::test]
fn two_fingers_the_system_takes_are_over_and_nonsense_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, true);
    pinch(cx, TouchPhase::Started, (200.0, 300.0), 0.0);
    pinch(cx, TouchPhase::Moved, (200.0, 300.0), f32::NAN);
    pinch(cx, TouchPhase::Moved, (200.0, 300.0), -4.0);
    pinch(cx, TouchPhase::Moved, (200.0, 300.0), 90.0);
    pinch(cx, TouchPhase::Cancelled, (200.0, 300.0), 0.0);
    view.read_with(cx, |host, _| {
        let by: Vec<f32> = host.lower.iter().map(|e| e.by).collect();
        assert_eq!(by, [1.0, 1.0, 0.25, 4.0, 1.0]);
        assert!(host.lower.last().unwrap().over);
    });
    // Two others on the other canvas are its own.
    pinch(cx, TouchPhase::Started, (200.0, 100.0), 0.0);
    pinch(cx, TouchPhase::Moved, (200.0, 100.0), 0.1);
    view.read_with(cx, |host, _| {
        assert_eq!((host.upper.len(), host.lower.len()), (2, 5));
    });
}

#[gpui::test]
fn off_a_phone_neither_is_heard(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, false);
    pinch(cx, TouchPhase::Started, (200.0, 100.0), 0.0);
    pinch(cx, TouchPhase::Moved, (200.0, 100.0), 0.1);
    cx.simulate_click(point(px(100.0), px(450.0)), Default::default());
    view.read_with(cx, |host, _| {
        assert!(host.upper.is_empty() && host.tapped.is_empty());
    });
}

#[gpui::test]
fn a_chart_says_what_is_under_the_finger_that_is_held(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, true);
    // The chart is 200 by 100, from 400 down.
    finger(cx, TouchPhase::Started, (50.0, 425.0));
    assert!(view.read_with(cx, |host, _| host.read.is_empty()));
    cx.executor().advance_clock(Duration::from_millis(600));
    pump(cx);
    finger(cx, TouchPhase::Moved, (100.0, 450.0));
    // Off its end it is at its end, and the page has not moved.
    finger(cx, TouchPhase::Moved, (300.0, 380.0));
    finger(cx, TouchPhase::Ended, (300.0, 380.0));
    view.read_with(cx, |host, _| {
        assert_eq!(
            host.read,
            [point(0.25, 0.25), point(0.5, 0.5), point(1.0, 0.0)]
        );
        assert!(host.tapped.is_empty(), "held is not tapped");
        assert_eq!(host.scroll.offset().y, px(0.0));
    });

    finger(cx, TouchPhase::Started, (150.0, 475.0));
    finger(cx, TouchPhase::Ended, (150.0, 475.0));
    view.read_with(cx, |host, _| {
        assert_eq!(host.tapped, [point(0.75, 0.75)]);
        assert_eq!(host.read.len(), 3);
    });

    // A finger that goes at once scrolls the page.
    finger(cx, TouchPhase::Started, (50.0, 480.0));
    for y in [470.0, 450.0, 430.0] {
        finger(cx, TouchPhase::Moved, (50.0, y));
    }
    finger(cx, TouchPhase::Ended, (50.0, 430.0));
    view.read_with(cx, |host, _| {
        assert!(host.scroll.offset().y < px(-10.0));
        assert_eq!((host.read.len(), host.tapped.len()), (3, 1));
    });
}

/// The middle of the fingers jumps to the other one when the first lifts:
/// the picture must not go with it.
#[test]
fn fingers_that_lift_one_after_the_other_leave_the_picture_where_it_is() {
    let at = |x: f32| point(px(x), px(100.0));
    let mut fingers = touch::Fingers::default();
    let mut step = |phase, down, scale, x| {
        fingers
            .step(phase, down, scale, at(x))
            .map(|e| (e.phase, e.position, (e.delta * 100.0).round()))
    };
    use TouchPhase::*;
    assert_eq!(
        step(Started, 2, 1.0, 100.0),
        Some((Started, at(100.0), 0.0))
    );
    assert_eq!(step(Moved, 2, 1.5, 110.0), Some((Moved, at(110.0), 50.0)));
    assert_eq!(step(Moved, 2, 3.0, 120.0), Some((Moved, at(120.0), 100.0)));
    // One is off: it is over where the two of them were.
    assert_eq!(step(Moved, 1, 3.0, 220.0), Some((Ended, at(120.0), 0.0)));
    assert_eq!(step(Moved, 1, 3.0, 230.0), None);
    // It comes down again: another one, from there.
    assert_eq!(step(Moved, 2, 3.0, 200.0), Some((Started, at(200.0), 0.0)));
    assert_eq!(step(Moved, 2, 1.5, 200.0), Some((Moved, at(200.0), -50.0)));
    assert_eq!(step(Ended, 0, 1.5, 20.0), Some((Ended, at(200.0), 0.0)));
    assert_eq!(step(Ended, 0, 1.5, 20.0), None);
    // The system takes them.
    step(Started, 2, 1.0, 50.0);
    assert_eq!(
        step(Cancelled, 2, 1.0, 60.0),
        Some((Cancelled, at(50.0), 0.0))
    );
}
