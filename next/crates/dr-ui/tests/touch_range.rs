//! The slider ([`dr_ui::components::Range`]) under a finger on a phone, on a
//! page that scrolls: raw touches, read by GPUI's own recognizer.

use std::time::Duration;

use dr_ui::{
    components::{Range, scroll_y},
    theme::ThemeSettings,
    touch::{self, Page},
};
use gpui::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, PlatformInput,
    Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchEvent,
    TouchId, TouchPhase, VisualTestContext, Window, div, point, px, size,
};

const W: f32 = 393.0;
const H: f32 = 852.0;

struct Host {
    value: f64,
    gone: bool,
    scroll: ScrollHandle,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (to, back) = (cx.entity(), cx.entity());
        let body =
            scroll_y("scroll")
                .size_full()
                .track_scroll(&self.scroll)
                .child(div().h(px(300.0)))
                .child(div().debug_selector(|| "row".into()).px(px(20.0)).child(
                    div().debug_selector(|| "slider".into()).flex().child(
                        Range::new("size", self.value, 0.0, 100.0).wide().on_change(
                            move |v, _, cx| {
                                to.update(cx, |host, cx| {
                                    host.value = v;
                                    cx.notify();
                                })
                            },
                        ),
                    ),
                ))
                .child(div().h(px(3000.0)));
        div().size_full().child(touch::lifts()).child(
            Page::new("page", "设置", "返回", move |_, cx| {
                back.update(cx, |host, _| host.gone = true)
            })
            .render(body, window, cx),
        )
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn host(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(ThemeSettings {
            phone: true,
            reduce_motion: Some(true),
            ..Default::default()
        });
    });
    let (view, cx) = cx.add_window_view(|_, _| Host {
        value: 50.0,
        gone: false,
        scroll: ScrollHandle::new(),
    });
    cx.simulate_resize(size(px(W), px(H)));
    pump(cx);
    (view, cx)
}

fn touch_at(cx: &mut VisualTestContext, phase: TouchPhase, x: f32, y: f32) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: point(px(x), px(y)),
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

fn press(cx: &mut VisualTestContext, from: (f32, f32), by: (f32, f32)) {
    touch_at(cx, TouchPhase::Started, from.0, from.1);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        touch_at(cx, TouchPhase::Moved, from.0 + by.0 * t, from.1 + by.1 * t);
    }
}

/// The slider's top, middle and bottom in the window.
fn slider(cx: &mut VisualTestContext) -> (f32, f32, f32) {
    pump(cx);
    let b = cx.debug_bounds("slider").expect("it is drawn");
    (b.top().into(), b.center().y.into(), b.bottom().into())
}

fn value(view: &Entity<Host>, cx: &VisualTestContext) -> f64 {
    view.read_with(cx, |host, _| host.value)
}

#[gpui::test]
fn a_finger_takes_the_knob_along_the_whole_track(cx: &mut TestAppContext) {
    let (view, cx) = host(cx);
    let (top, y, bottom) = slider(cx);
    assert!(bottom - top >= 40.0, "{}", bottom - top);
    // From its upper edge, to the right: the page is not lifted.
    press(cx, (100.0, top + 2.0), (120.0, 6.0));
    let part = f64::from((220.0 - 20.0 - 7.0) / (W - 40.0 - 14.0));
    assert_eq!(value(&view, cx), (part * 100.0).round());
    touch_at(cx, TouchPhase::Moved, W - 2.0, y);
    assert_eq!(value(&view, cx), 100.0);
    touch_at(cx, TouchPhase::Moved, 5.0, y);
    assert_eq!(value(&view, cx), 0.0);
    // The knob is the finger's until it lifts, wherever it goes.
    touch_at(cx, TouchPhase::Moved, W / 2.0, y + 200.0);
    assert_eq!(value(&view, cx), 50.0);
    touch_at(cx, TouchPhase::Ended, W / 2.0, y + 200.0);
    assert_eq!(value(&view, cx), 50.0);
    assert!(!view.read_with(cx, |host, _| host.gone));
    assert_eq!(
        cx.debug_bounds("page").map(|b| b.left()),
        Some(px(0.0)),
        "the page stayed"
    );
    assert_eq!(slider(cx).1, y, "and did not scroll");

    // A tap jumps there, and the next finger is not held by it.
    touch_at(cx, TouchPhase::Started, 20.0 + 7.0, y);
    touch_at(cx, TouchPhase::Ended, 20.0 + 7.0, y);
    assert_eq!(value(&view, cx), 0.0);
    press(cx, (100.0, y), (60.0, 0.0));
    assert!(value(&view, cx) > 30.0);
    touch_at(cx, TouchPhase::Ended, 160.0, y);
}

#[gpui::test]
fn a_finger_that_goes_up_from_it_scrolls_the_page(cx: &mut TestAppContext) {
    let (view, cx) = host(cx);
    let (_, y, _) = slider(cx);
    press(cx, (100.0, y), (20.0, -160.0));
    assert_eq!(slider(cx).1, y - 160.0);
    // Its direction is settled.
    touch_at(cx, TouchPhase::Moved, 300.0, y - 160.0);
    std::thread::sleep(Duration::from_millis(60));
    touch_at(cx, TouchPhase::Ended, 300.0, y - 160.0);
    assert_eq!(value(&view, cx), 50.0);
}

/// The touch that stops a flick of the page moves the knob if it goes
/// sideways; one that only stops it changes nothing.
#[gpui::test]
fn a_page_that_still_coasts_does_not_take_the_finger(cx: &mut TestAppContext) {
    let (view, cx) = host(cx);
    let (_, y, _) = slider(cx);
    press(cx, (100.0, 700.0), (0.0, -80.0));
    touch_at(cx, TouchPhase::Ended, 100.0, 620.0);
    let y = y - 80.0;
    assert_eq!(slider(cx).1, y);
    touch_at(cx, TouchPhase::Started, 300.0, y);
    touch_at(cx, TouchPhase::Ended, 300.0, y);
    assert_eq!(value(&view, cx), 50.0, "it stopped the page");

    press(cx, (100.0, 700.0), (0.0, -40.0));
    touch_at(cx, TouchPhase::Ended, 100.0, 660.0);
    let y = slider(cx).1;
    press(cx, (100.0, y), (400.0, 0.0));
    assert_eq!(value(&view, cx), 100.0);
    touch_at(cx, TouchPhase::Ended, 500.0, y);
}
