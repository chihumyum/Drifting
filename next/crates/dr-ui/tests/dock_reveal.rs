//! The tab dock keeps the open tab's pill in view (the author, 2026-12-06:
//! 「现在打开某个编辑器，药丸行也不会定位露出当前编辑器所在的药丸」), under
//! GPUI's test platform, and keeps a press on it to itself (「双击顶部药丸会穿
//! 透到MacOS窗口的双击动作」).
//!
//! Ten pills of 80px in a dock 300px wide: only a few show at once. Opened
//! under the hand, the pills grow out of their marks; the open tab's pill is
//! in view once they have grown, not only on the first frame (when every
//! pill was still a mark's width and all of them fitted). Another open tab,
//! or a preview replaced in the open tab's place, comes into view too. The
//! host adds its own work to each pill (`map_pill`), as the shell does: until
//! 2026-12-06 that replaced the dock's, and nothing came into view at all.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_ui::{
    anim,
    components::{DockTab, Pill, TabDock},
    sand,
    tokens::motion::{dock::GROW, dwell::DOCK_COLLAPSE},
};
use gpui::{
    Bounds, Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, ScrollSource,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchPhase, VisualTestContext,
    Window, div, point, px,
};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// `d` passes: the dock's wait (the executor's clock) and its motion.
fn pass(cx: &mut VisualTestContext, d: Duration) {
    anim::freeze(Some(anim::now() + d));
    cx.executor().advance_clock(d);
    frame(cx);
}

const WIDTH: f32 = 300.0;
const ORIGIN: f32 = 40.0;
const AWAY: (f32, f32) = (700.0, 500.0);

struct Host {
    names: Vec<String>,
    active: usize,
    kept_open: bool,
    /// Presses and double clicks that reached the strip under the dock.
    under: Rc<Cell<(usize, usize)>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tabs = self
            .names
            .iter()
            .map(|name| {
                let selector = format!("pill-{name}");
                DockTab::new(
                    Pill::new(name.clone())
                        .key(name.clone())
                        .mark(sand::Kind::Element, None)
                        .content(move |_, _, _| {
                            let selector = selector.clone();
                            div()
                                .debug_selector(move || selector.clone())
                                .w(px(60.0))
                                .h(px(20.0))
                                .into_any_element()
                        }),
                )
            })
            .collect();
        let pressed = self.under.clone();
        let clicked = self.under.clone();
        div()
            .size_full()
            .relative()
            // A strip under the dock, as the window's caption strip lies
            // under the shell's.
            .child(
                div()
                    .id("strip")
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(ORIGIN * 2.0 + WIDTH))
                    .h(px(ORIGIN * 2.0))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        let (p, d) = pressed.get();
                        pressed.set((p + 1, d));
                    })
                    .on_click(move |e, _, _| {
                        if e.click_count() == 2 {
                            let (p, d) = clicked.get();
                            clicked.set((p, d + 1));
                        }
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(ORIGIN))
                    .left(px(ORIGIN))
                    .w(px(WIDTH))
                    .debug_selector(|| "room".into())
                    .flex()
                    .flex_row()
                    .child(
                        TabDock::new("dock", tabs, Some(self.active))
                            .open(self.kept_open)
                            .on_change(|_, _, _| {})
                            // As the shell's dock adds its double and middle
                            // clicks: the dock's own work on its pills stays.
                            .map_pill(|_, _, el| el.on_aux_click(|_, _, _| {})),
                    ),
            )
    }
}

fn host(cx: &mut TestAppContext, active: usize) -> (gpui::Entity<Host>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(move |_, _| Host {
        names: (0..10).map(|i| format!("t{i}")).collect(),
        active,
        kept_open: false,
        under: Rc::default(),
    });
    cx.update(|window, _| window.activate_window());
    anim::freeze(Some(Instant::now()));
    cx.simulate_mouse_move(point(px(AWAY.0), px(AWAY.1)), None, Modifiers::default());
    frame(cx);
    pass(cx, DOCK_COLLAPSE + Duration::from_millis(60));
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(selector)
}

/// Whether pill `name` lies wholly inside the scrolled row of pills.
fn shows(cx: &mut VisualTestContext, name: &str) -> bool {
    let (Some(pill), Some(row)) = (
        bounds(cx, &format!("pill-{name}")),
        bounds(cx, "dock-scroll"),
    ) else {
        return false;
    };
    pill.left() >= row.left() && pill.right() <= row.right()
}

/// Under the hand, grown into pills, and the frame the app asks for next.
fn open_it(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(
        point(px(ORIGIN + 10.0), px(ORIGIN + 11.0)),
        None,
        Modifiers::default(),
    );
    frame(cx);
    settle(cx);
}

/// The pills are grown and the row is where it goes.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..8 {
        pass(cx, Duration::from_millis(60));
    }
    frame(cx);
}

/// Before (2026-12-06) the open pill was brought into view on the dock's
/// first open frame, while every pill was still a mark's width and all of
/// them fitted: once they had grown, the last pill lay far past the row.
#[gpui::test]
fn the_open_pill_shows_once_the_pills_have_grown(cx: &mut TestAppContext) {
    let (_view, cx) = host(cx, 9);
    open_it(cx);
    let row = bounds(cx, "dock-scroll").expect("the pills are drawn");
    assert!(
        row.size.width < px(10.0 * 84.0),
        "the pills overflow: {row:?}"
    );
    assert!(shows(cx, "t9"), "the open tab's pill shows");
    assert!(!shows(cx, "t0"), "scrolled along to it");
}

/// Another open tab while the dock is folded comes into view when it opens;
/// another one while it is open, slid there; and a preview replaced in the open
/// tab's place (the same place, another tab) too. Before, only a change of
/// place counted, and nothing came into view while the dock was folded.
#[gpui::test]
fn a_new_open_tab_comes_into_view(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, 0);
    open_it(cx);
    assert!(shows(cx, "t0"));
    // Folded, then the last tab opened: in view once the dock opens again.
    cx.simulate_mouse_move(point(px(AWAY.0), px(AWAY.1)), None, Modifiers::default());
    frame(cx);
    pass(cx, DOCK_COLLAPSE + Duration::from_millis(60));
    view.update(cx, |h, cx| {
        h.active = 9;
        cx.notify();
    });
    frame(cx);
    open_it(cx);
    assert!(shows(cx, "t9"), "the open tab once the dock opened");

    // Open, another tab: the row slides there.
    let at = |cx: &mut VisualTestContext| bounds(cx, "pill-t9").expect("pill").left();
    let from = at(cx);
    view.update(cx, |h, cx| {
        h.active = 1;
        cx.notify();
    });
    frame(cx);
    pass(cx, Duration::from_millis(100));
    let part = at(cx);
    settle(cx);
    assert!(shows(cx, "t1"), "another open tab, while open");
    let there = at(cx);
    assert!(
        from + px(20.0) < part && part + px(20.0) < there,
        "{from:?} {part:?} {there:?}"
    );

    // Scrolled away by hand, then a preview replaced in the open tab's
    // place: it comes back into view.
    view.update(cx, |h, cx| {
        h.active = 9;
        cx.notify();
    });
    settle(cx);
    assert!(shows(cx, "t9"));
    let over = point(px(ORIGIN + WIDTH / 2.0), px(ORIGIN + 10.0));
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(2000.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    frame(cx);
    assert!(!shows(cx, "t9"), "scrolled back to the start by hand");
    assert!(shows(cx, "t0"));
    view.update(cx, |h, cx| {
        h.names[9] = "t9-replaced".into();
        cx.notify();
    });
    settle(cx);
    assert!(
        shows(cx, "t9-replaced"),
        "the preview in the open tab's place"
    );
}

/// At rest the open tab is a small pill by its name and the others their
/// marks (the author, 2026-12-27: 「保留当前打开的Entry药丸，只让其他药丸变成记
/// 号」); another open tab has its name come and the last one's go. Opened, it
/// grows, and it goes back the way it came.
#[gpui::test]
fn at_rest_the_open_tab_keeps_its_name(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, 1);
    pass(cx, GROW.duration);
    let named = |cx: &mut VisualTestContext| {
        (0..10)
            .filter(|i| bounds(cx, &format!("pill-t{i}")).is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(named(cx), [1]);
    let rest = bounds(cx, "pill-t1").expect("its name");
    // One mark before it, and its own padding.
    let row = bounds(cx, "dock-scroll").expect("the row");
    assert_eq!(rest.left() - row.left(), px(20.0 + 8.0));
    assert_eq!(row.size, gpui::size(px(9.0 * 20.0 + 76.0), px(22.0)));

    view.update(cx, |h, cx| {
        h.active = 4;
        cx.notify();
    });
    frame(cx);
    pass(cx, GROW.duration / 4);
    assert_eq!(named(cx), [1, 4], "one comes as the other goes");
    pass(cx, GROW.duration);
    frame(cx);
    assert_eq!(named(cx), [4]);
    assert_eq!(bounds(cx, "dock-scroll").unwrap().size, row.size);

    // Opened and let go again: from one to the other and back, through what
    // is between.
    let mut heights = vec![];
    for open in [true, false] {
        view.update(cx, |h, cx| {
            h.kept_open = open;
            cx.notify();
        });
        frame(cx);
        for _ in 0..4 {
            heights.push(f32::from(bounds(cx, "dock-scroll").unwrap().size.height));
            pass(cx, GROW.duration / 4);
        }
    }
    heights.push(f32::from(bounds(cx, "dock-scroll").unwrap().size.height));
    assert_eq!((heights[0], heights[4], heights[8]), (22.0, 28.0, 22.0));
    assert!(heights[..5].is_sorted(), "{heights:?}");
    assert!(heights[4..].is_sorted_by(|a, b| a >= b), "{heights:?}");
    assert!(heights[1] < 28.0 && heights[5] > 22.0, "{heights:?}");
    assert_eq!(named(cx), [4]);
}

/// A press on a pill, even a double click, is the dock's: the strip under it
/// hears nothing (the window's caption strip zoomed the window). A press on
/// the strip beside the dock is the strip's.
#[gpui::test]
fn a_press_on_the_dock_stays_the_docks(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, 0);
    view.update(cx, |h, cx| {
        h.kept_open = true;
        cx.notify();
    });
    frame(cx);
    frame(cx);
    let at = bounds(cx, "pill-t0").expect("pill").center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    frame(cx);
    for click_count in [1, 2] {
        let handled = cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count,
                    first_mouse: false,
                }),
                cx,
            )
        });
        assert!(
            !handled.propagate,
            "the dock keeps the press ({click_count})"
        );
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
        });
        frame(cx);
    }
    assert_eq!(view.read_with(cx, |h, _| h.under.get()), (0, 0));

    // Beside the dock, the strip's own.
    let bare = point(px(ORIGIN / 2.0), px(ORIGIN / 2.0));
    cx.simulate_mouse_move(bare, None, Modifiers::default());
    frame(cx);
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: bare,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: bare,
            modifiers: Modifiers::default(),
            click_count,
        });
        frame(cx);
    }
    assert_eq!(view.read_with(cx, |h, _| h.under.get()), (2, 1));
}
