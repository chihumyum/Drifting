//! A phone's page over the window ([`dr_ui::touch::Page`]) under a finger:
//! raw touches, read by GPUI's own recognizer.

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

use dr_ui::{
    anim,
    components::{Layer, Place, float, scroll_y},
    theme::ThemeSettings,
    touch::{self, Page},
};
use gpui::{
    App, Bounds, Context, Empty, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, PlatformInput, Render, RenderOnce, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, div,
    point, prelude::FluentBuilder as _, px, size,
};

const W: f32 = 393.0;
const H: f32 = 852.0;
/// How far a finger goes before a pan begins; what it moves lags by that.
const SLOP: f32 = 8.0;
/// The status bar's room, the foot row's, the home indicator's.
const ROOM: (f32, f32, f32) = (47.0, 72.0, 34.0);

/// How a page of the host's is made.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    FromEdge,
    Stays,
    /// Its head lies over the body, shown or not.
    Over(bool),
}

type Log = Rc<RefCell<Vec<&'static str>>>;
/// What [`touch::foot`] last was where.
type Feet = Rc<RefCell<HashMap<&'static str, f32>>>;

/// Reads the room at the foot when it is laid out, as a view of its own does.
#[derive(IntoElement)]
struct Reads(&'static str, Feet);

impl RenderOnce for Reads {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.1.borrow_mut().insert(self.0, touch::foot(cx));
        Empty
    }
}

/// A workspace, pages one on another, a card; `back` takes the top page away
/// unless it refuses.
struct Host {
    open: Vec<(&'static str, Kind)>,
    card: bool,
    /// Over the card, as a page opened from it is.
    upper: bool,
    refuses: bool,
    log: Log,
    feet: Feet,
    scroll: ScrollHandle,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        touch::set_room(ROOM.0, ROOM.1, ROOM.2, cx);
        self.feet
            .borrow_mut()
            .insert("workspace, inline", touch::foot(cx));
        let workspace = div()
            .id("workspace")
            .size_full()
            .on_click(cx.listener(|host, _, _, cx| {
                host.card = true;
                cx.notify();
            }))
            .child(Reads("workspace", self.feet.clone()));
        let mut root = div()
            .size_full()
            .child(touch::lifts())
            .child(touch::in_workspace(workspace));
        for (name, kind) in self.open.clone() {
            let (host, log) = (cx.entity(), self.log.clone());
            let page = Page::new(name, name, "返回", move |_, cx| {
                log.borrow_mut().push(name);
                host.update(cx, |host, cx| {
                    if !host.refuses {
                        host.open.pop();
                        cx.notify();
                    }
                })
            });
            let page = match kind {
                Kind::Plain => page,
                Kind::FromEdge => page.from_edge(30.0),
                Kind::Stays => page.stays(),
                Kind::Over(shown) => page.over(if shown { 1.0 } else { 0.0 }),
            };
            let body = div()
                .debug_selector(|| "body".into())
                .size_full()
                .flex()
                .flex_col()
                .child(Reads("page", self.feet.clone()))
                .child(
                    div()
                        .id("strip")
                        .relative()
                        .h(px(60.0))
                        .flex_none()
                        .overflow_x_scroll()
                        .child(div().w(px(900.0)).h_full())
                        .child(touch::pans_sideways()),
                )
                .child(
                    scroll_y("scroll")
                        .flex_1()
                        .min_h_0()
                        .track_scroll(&self.scroll)
                        .child(div().h(px(3000.0))),
                );
            root = root.child(page.render(body, window, cx));
        }
        root.when(self.card, |el| {
            let (host, log, rows) = (cx.entity(), self.log.clone(), self.log.clone());
            let card = div()
                .id("row")
                .h(px(100.0))
                .on_click(move |_, _, _| rows.borrow_mut().push("row"));
            let close = move |_: &mut Window, cx: &mut App| {
                log.borrow_mut().push("close");
                host.update(cx, |host, cx| {
                    host.card = false;
                    cx.notify();
                });
            };
            el.child(touch::sheet("card", card, Rc::new(close), window, cx))
        })
        .when(self.upper, |el| {
            let log = self.log.clone();
            let words = div().id("words").size_full().on_click(move |e, _, _| {
                log.borrow_mut().push(match e.click_count() {
                    1 => "one",
                    2 => "two",
                    _ => "more",
                })
            });
            let page = Page::new("upper", "upper", "返回", |_, _| {}).render(words, window, cx);
            el.child(float(
                Place::Window,
                Layer::Dialog,
                div().w(px(W)).h(px(H)).child(page),
            ))
        })
    }
}

fn host<'a>(
    cx: &'a mut TestAppContext,
    open: &[(&'static str, Kind)],
    still: bool,
) -> (Entity<Host>, Log, &'a mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(ThemeSettings {
            phone: true,
            reduce_motion: Some(still),
            ..Default::default()
        });
    });
    let log: Log = Rc::default();
    let (seen, open) = (log.clone(), open.to_vec());
    let (view, cx) = cx.add_window_view(move |_, _| Host {
        open: Vec::new(),
        card: false,
        upper: false,
        refuses: false,
        log: seen,
        feet: Feet::default(),
        scroll: ScrollHandle::new(),
    });
    let cx: &mut VisualTestContext = Box::leak(Box::new(cx));
    cx.simulate_resize(size(px(W), px(H)));
    view.update(cx, |host, cx| {
        host.open = open;
        cx.notify();
    });
    pump(cx);
    (view, log, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn touch_at(cx: &mut VisualTestContext, phase: TouchPhase, x: f32, y: f32) {
    send_touch(cx, phase, x, y);
    pump(cx);
}

/// Without the frame a touch is followed by.
fn send_touch(cx: &mut VisualTestContext, phase: TouchPhase, x: f32, y: f32) {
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
}

/// A finger down at `from` and moved by `by`, not lifted.
fn press(cx: &mut VisualTestContext, from: (f32, f32), by: (f32, f32)) {
    touch_at(cx, TouchPhase::Started, from.0, from.1);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        touch_at(cx, TouchPhase::Moved, from.0 + by.0 * t, from.1 + by.1 * t);
    }
}

/// The same, brought to rest and lifted.
fn drag(cx: &mut VisualTestContext, from: (f32, f32), by: (f32, f32)) {
    press(cx, from, by);
    std::thread::sleep(Duration::from_millis(60));
    touch_at(cx, TouchPhase::Ended, from.0 + by.0, from.1 + by.1);
}

fn tap(cx: &mut VisualTestContext, at: Bounds<Pixels>) {
    tap_at(cx, f32::from(at.center().x), f32::from(at.center().y));
}

fn tap_at(cx: &mut VisualTestContext, x: f32, y: f32) {
    touch_at(cx, TouchPhase::Started, x, y);
    touch_at(cx, TouchPhase::Ended, x, y);
}

fn at(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
    pump(cx);
    cx.debug_bounds(selector)
}

fn left(cx: &mut VisualTestContext, selector: &'static str) -> f32 {
    f32::from(at(cx, selector).expect(selector).left())
}

#[gpui::test]
fn a_page_let_go_past_the_line_leaves_and_goes_back_once(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    assert_eq!(left(cx, "one"), 0.0);
    // Anywhere on it.
    press(cx, (250.0, 500.0), (90.0 + SLOP, 10.0));
    assert_eq!(left(cx, "one"), 90.0, "it is under the finger");
    assert!(log.borrow().is_empty(), "not before the finger lifts");
    std::thread::sleep(Duration::from_millis(60));
    touch_at(cx, TouchPhase::Ended, 340.0 + SLOP, 510.0);
    assert!(at(cx, "one").is_none());
    assert_eq!(*log.borrow(), ["one"]);
}

#[gpui::test]
fn a_page_let_go_short_of_it_returns(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    drag(cx, (100.0, 500.0), (80.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    assert!(log.borrow().is_empty());
    // To the left there is nothing to lift.
    press(cx, (300.0, 500.0), (-120.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    touch_at(cx, TouchPhase::Ended, 180.0, 500.0);
    assert!(log.borrow().is_empty());
}

#[gpui::test]
fn a_flick_takes_a_page_that_is_not_far_yet(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    // GPUI takes a pan's speed from when its moves arrive: with a frame drawn
    // after each, a slow machine sees no flick in it, and the page goes back.
    for _ in 0..20 {
        touch_at(cx, TouchPhase::Started, 100.0, 500.0);
        for i in 1..=4 {
            std::thread::sleep(Duration::from_millis(8));
            send_touch(cx, TouchPhase::Moved, 100.0 + 15.0 * i as f32, 500.0);
        }
        touch_at(cx, TouchPhase::Ended, 160.0, 500.0);
        if at(cx, "one").is_none() {
            break;
        }
    }
    assert!(at(cx, "one").is_none());
    assert_eq!(*log.borrow(), ["one"]);
}

#[gpui::test]
fn a_pan_up_scrolls_the_body_and_lifts_nothing(cx: &mut TestAppContext) {
    let (view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    press(cx, (200.0, 700.0), (60.0, -300.0));
    assert_eq!(left(cx, "one"), 0.0);
    // Its direction is settled: turning sideways changes nothing.
    touch_at(cx, TouchPhase::Moved, 380.0, 400.0);
    assert_eq!(left(cx, "one"), 0.0);
    std::thread::sleep(Duration::from_millis(60));
    touch_at(cx, TouchPhase::Ended, 380.0, 400.0);
    let y = view.read_with(cx, |host, _| f32::from(host.scroll.offset().y));
    assert_eq!(y, SLOP - 300.0);
    assert!(log.borrow().is_empty());
}

#[gpui::test]
fn a_thing_that_moves_sideways_keeps_its_pan(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    let strip = at(cx, "one-back").unwrap().bottom() + px(20.0);
    press(cx, (100.0, f32::from(strip)), (150.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    touch_at(cx, TouchPhase::Ended, 250.0, f32::from(strip));
    assert!(log.borrow().is_empty());
    // The next one, off it, is the page's.
    drag(cx, (100.0, 500.0), (150.0, 0.0));
    assert_eq!(*log.borrow(), ["one"]);
}

#[gpui::test]
fn of_two_pages_only_the_top_one_moves(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Plain), ("two", Kind::Plain)], true);
    press(cx, (100.0, 500.0), (120.0, 0.0));
    assert_eq!(left(cx, "two"), 120.0 - SLOP);
    assert_eq!(left(cx, "one"), 0.0, "what is under it stays, and is drawn");
    std::thread::sleep(Duration::from_millis(60));
    touch_at(cx, TouchPhase::Ended, 220.0, 500.0);
    assert!(at(cx, "two").is_none());
    assert_eq!(*log.borrow(), ["two"]);
    assert_eq!(left(cx, "one"), 0.0);
    drag(cx, (100.0, 500.0), (120.0, 0.0));
    assert_eq!(*log.borrow(), ["two", "one"]);
    assert!(at(cx, "one").is_none());
}

#[gpui::test]
fn a_card_over_a_page_keeps_it_in_its_place(cx: &mut TestAppContext) {
    let (view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    view.update(cx, |host, cx| {
        host.card = true;
        cx.notify();
    });
    drag(cx, (100.0, 300.0), (200.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    assert!(log.borrow().is_empty());
}

#[gpui::test]
fn a_finger_the_system_takes_puts_the_page_back(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    press(cx, (100.0, 500.0), (200.0, 0.0));
    assert_eq!(left(cx, "one"), 200.0 - SLOP);
    touch_at(cx, TouchPhase::Cancelled, 300.0, 500.0);
    assert_eq!(left(cx, "one"), 0.0);
    assert!(log.borrow().is_empty());
}

#[gpui::test]
fn a_page_whose_back_is_refused_is_there_again(cx: &mut TestAppContext) {
    let (view, log, cx) = host(cx, &[("one", Kind::Plain)], true);
    view.update(cx, |host, _| host.refuses = true);
    drag(cx, (100.0, 500.0), (200.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    assert_eq!(*log.borrow(), ["one"]);
    // And can be asked again.
    let back = at(cx, "one-back").unwrap();
    tap(cx, back);
    assert_eq!(*log.borrow(), ["one", "one"]);
    assert_eq!(left(cx, "one"), 0.0);
}

#[gpui::test]
fn a_page_lifted_only_from_its_edge(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::FromEdge)], true);
    press(cx, (40.0, 500.0), (200.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    touch_at(cx, TouchPhase::Cancelled, 240.0, 500.0);
    // From there it is the page's even on a thing that moves sideways.
    let strip = f32::from(at(cx, "one-back").unwrap().bottom()) + 20.0;
    drag(cx, (20.0, strip), (200.0, 0.0));
    assert_eq!(*log.borrow(), ["one"]);
}

#[gpui::test]
fn a_page_that_stays_has_no_way_back(cx: &mut TestAppContext) {
    let (_view, log, cx) = host(cx, &[("one", Kind::Stays)], true);
    assert!(at(cx, "one-back").is_none());
    press(cx, (20.0, 500.0), (300.0, 0.0));
    assert_eq!(left(cx, "one"), 0.0);
    touch_at(cx, TouchPhase::Ended, 320.0, 500.0);
    assert!(log.borrow().is_empty());
}

/// With its motion: in from the right, out the same way, `back` once it is
/// out of the window.
#[gpui::test]
fn a_page_comes_in_and_goes_out_at_the_right(cx: &mut TestAppContext) {
    anim::freeze(Some(anim::now()));
    let (view, log, cx) = host(cx, &[("one", Kind::Plain)], false);
    let after = |cx: &mut VisualTestContext, ms: u64| {
        anim::freeze(Some(anim::now() + Duration::from_millis(ms)));
        cx.advance_clock(Duration::from_millis(ms));
        pump(cx);
    };
    let x = left(cx, "one");
    assert!(x > W - 1.0, "it begins outside the window: {x}");
    after(cx, 100);
    let x = left(cx, "one");
    assert!(x > 0.0 && x < W, "{x}");
    after(cx, 400);
    assert_eq!(left(cx, "one"), 0.0);

    let back = at(cx, "one-back").unwrap();
    tap(cx, back);
    after(cx, 20);
    let x = left(cx, "one");
    assert!(x > 0.0 && x < W, "{x}");
    assert!(
        log.borrow().is_empty(),
        "not while it is still in the window"
    );
    // A second tap changes nothing.
    let back = at(cx, "one-back").unwrap();
    tap(cx, back);
    after(cx, 300);
    assert_eq!(*log.borrow(), ["one"]);
    assert!(at(cx, "one").is_none());

    // Refused, it comes back in.
    view.update(cx, |host, cx| {
        host.open.push(("two", Kind::Plain));
        host.refuses = true;
        cx.notify();
    });
    after(cx, 0);
    after(cx, 500);
    assert_eq!(left(cx, "two"), 0.0);
    drag(cx, (100.0, 500.0), (200.0, 0.0));
    after(cx, 300);
    assert_eq!(*log.borrow(), ["one", "two"]);
    after(cx, 120);
    after(cx, 300);
    assert_eq!(left(cx, "two"), 0.0);
    after(cx, 1000);
    assert_eq!(*log.borrow(), ["one", "two"]);

    // Taken away by its owner on its way out, it asks for nothing.
    drag(cx, (100.0, 500.0), (200.0, 0.0));
    view.update(cx, |host, cx| {
        host.open.clear();
        cx.notify();
    });
    pump(cx);
    after(cx, 500);
    assert_eq!(*log.borrow(), ["one", "two"]);
    anim::freeze(None);
}

/// A page covers the shell's foot row: a card over it, and its own body, go
/// down to the window's edge, while the workspace under it keeps its room.
#[gpui::test]
fn what_is_on_a_page_reaches_the_windows_foot(cx: &mut TestAppContext) {
    let (view, _log, cx) = host(cx, &[], true);
    let feet = view.read_with(cx, |host, _| host.feet.clone());
    let foot = |name: &str| feet.borrow().get(name).copied();
    // One frame each: nothing is put right in the next.
    let draw = |cx: &mut VisualTestContext, f: fn(&mut Host)| {
        view.update(cx, |host, _| f(host));
        feet.borrow_mut().clear();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        f32::from(cx.debug_bounds("card-card").unwrap().bottom())
    };
    let (on_row, on_edge) = (H - ROOM.1 - 4.0, H - ROOM.2 - 4.0);

    assert_eq!(draw(cx, |host| host.card = true), on_row);
    assert_eq!(foot("workspace"), Some(ROOM.1));

    for open in [
        (|host| host.open.push(("one", Kind::Plain))) as fn(&mut Host),
        |host| host.open.push(("two", Kind::Plain)),
        |host| host.open.truncate(1),
    ] {
        assert_eq!(draw(cx, open), on_edge);
        assert_eq!(foot("page"), Some(ROOM.2));
        assert_eq!(foot("workspace"), Some(ROOM.1));
        assert_eq!(foot("workspace, inline"), Some(ROOM.1));
    }
    // What is asked between frames is asked by what is in front.
    assert_eq!(cx.update(|_, cx| touch::foot(cx)), ROOM.2);

    assert_eq!(draw(cx, |host| host.open.clear()), on_row);
    assert_eq!(foot("workspace"), Some(ROOM.1));
    assert_eq!(cx.update(|_, cx| touch::foot(cx)), ROOM.1);
}

/// Two quick taps on what opens a card: the second is not for the card.
#[gpui::test]
fn the_second_tap_on_what_opened_a_card_does_nothing(cx: &mut TestAppContext) {
    let (view, log, cx) = host(cx, &[], true);
    let up = |cx: &VisualTestContext| view.read_with(cx, |host, _| host.card);
    let on_card = H - ROOM.1 - 50.0;
    for y in [on_card, 300.0] {
        tap_at(cx, 200.0, y);
        assert!(up(cx));
        let card = at(cx, "card-card").unwrap();
        assert!(card.top() < px(on_card) && card.top() > px(300.0));
        tap_at(cx, 200.0, y);
        // A third goes on from the same two.
        tap_at(cx, 200.0, y);
        assert!(up(cx));
        assert!(log.borrow().is_empty(), "{:?}", log.borrow());
        // One of its own is answered however soon it comes.
        tap_at(cx, 100.0, 200.0);
        assert_eq!(*log.borrow(), ["close"]);
        assert!(!up(cx));
        log.borrow_mut().clear();
    }

    tap_at(cx, 200.0, on_card);
    tap_at(cx, 100.0, on_card);
    tap_at(cx, 100.0, on_card);
    assert_eq!(
        *log.borrow(),
        ["row", "row"],
        "two on the card are both its"
    );
}

/// The guard is the card's own: over it, on a page opened from it, two taps
/// are two (a word is picked with them).
#[gpui::test]
fn two_quick_taps_reach_a_page_over_a_card(cx: &mut TestAppContext) {
    let (view, log, cx) = host(cx, &[], true);
    view.update(cx, |host, cx| {
        (host.card, host.upper) = (true, true);
        cx.notify();
    });
    pump(cx);
    for y in [400.0, H - ROOM.1 - 50.0] {
        tap_at(cx, 200.0, y);
        tap_at(cx, 200.0, y);
        assert_eq!(*log.borrow(), ["one", "two"], "at {y}");
        log.borrow_mut().clear();
    }
}

#[gpui::test]
fn a_head_over_the_body_can_be_put_away(cx: &mut TestAppContext) {
    let (view, log, cx) = host(cx, &[("one", Kind::Over(true))], true);
    let page = at(cx, "one");
    assert_eq!(at(cx, "body"), page, "the body has all of it");
    let back = at(cx, "one-back").unwrap();
    view.update(cx, |host, cx| {
        host.open = vec![("one", Kind::Over(false))];
        cx.notify();
    });
    assert!(at(cx, "one-back").is_none());
    assert_eq!(at(cx, "body"), page, "and does not move");
    tap(cx, back);
    assert!(log.borrow().is_empty());
    drag(cx, (100.0, 500.0), (120.0, 0.0));
    assert_eq!(*log.borrow(), ["one"], "a finger still lifts it");
}

/// Android's Back is at no place in the window: what was drawn last goes,
/// one thing at a time, and a page with nowhere to go back to is not asked.
#[gpui::test]
fn the_systems_back_closes_what_lies_on_top(cx: &mut TestAppContext) {
    let open = [
        ("root", Kind::Stays),
        ("one", Kind::Plain),
        ("two", Kind::Plain),
    ];
    let (view, log, cx) = host(cx, &open, true);
    view.update(cx, |host, cx| {
        host.card = true;
        cx.notify();
    });
    pump(cx);
    let back = |cx: &mut VisualTestContext| {
        let closed = cx.update(touch::back);
        pump(cx);
        closed
    };
    for (gone, left) in [("close", 3), ("two", 2), ("one", 1)] {
        assert!(back(cx));
        assert_eq!(log.borrow_mut().pop(), Some(gone));
        assert!(log.borrow().is_empty(), "one press, one thing");
        assert_eq!(view.read_with(cx, |host, _| host.open.len()), left);
    }
    assert!(!back(cx));
    assert!(log.borrow().is_empty());
}
