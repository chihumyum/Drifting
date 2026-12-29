//! A place with only a keyboard ([`dr_ui::walk`], XPL-002): Tab goes round
//! its controls and nothing else's, the ring says where it is, Enter, Space
//! and the arrows do what the mouse does.

use dr_ui::{
    components::{Button, Choice, Segmented, Select, Switch},
    walk,
};
use gpui::{
    Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyUpEvent, Keystroke,
    ParentElement as _, Pixels, Render, Styled as _, TestAppContext, VisualTestContext, Window,
    div, px, size,
};

struct Host {
    place: FocusHandle,
    under: FocusHandle,
    did: Vec<String>,
    at: usize,
}

impl Host {
    fn did(&mut self, what: impl Into<String>, cx: &mut Context<Self>) {
        self.did.push(what.into());
        cx.notify();
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, cx: &mut Context<Self>| {
            let host = cx.entity();
            div().debug_selector(move || id.into()).child(
                Button::new(id, id)
                    .on_click(move |_, _, cx| host.update(cx, |h, cx| h.did(id, cx))),
            )
        };
        let (switch, choice, list) = (cx.entity(), cx.entity(), cx.entity());
        // Under the place, and a stop of its own: Tab in the place passes it.
        let under = self.under.clone().tab_index(0).tab_stop(true);
        let place = div()
            .id("place")
            .flex()
            .flex_col()
            .items_start()
            .gap(px(20.0))
            .child(button("first", cx))
            .child(div().debug_selector(|| "switch".into()).child(
                Switch::new("sw", false).on_change(move |on, _, cx| {
                    switch.update(cx, |h, cx| h.did(format!("switch {on}"), cx))
                }),
            ))
            .child(div().debug_selector(|| "choice".into()).child(
                Segmented::new("seg", ["one", "two", "three"], self.at).on_change(
                    move |to, _, cx| {
                        choice.update(cx, |h, cx| {
                            h.at = to;
                            h.did(format!("choice {to}"), cx)
                        })
                    },
                ),
            ))
            .child(div().debug_selector(|| "list".into()).child(
                Select::new("sel", ["ah", "beh", "ceh"].map(Choice::plain).into(), 0).on_change(
                    move |to, _, cx| {
                        list.update(cx, |h, cx| h.did(format!("list {to}"), cx));
                    },
                ),
            ))
            .child(button("last", cx));
        div()
            .size_full()
            .child(
                div()
                    .id("under")
                    .track_focus(&under)
                    .child(button("outside", cx)),
            )
            .child(walk::walk(place, &self.place))
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// A key pressed and let go: GPUI presses what has the keyboard as Enter or
/// Space comes up.
fn key(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_keystrokes(key);
    draw(cx);
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

/// What the ring is round.
fn ringed(cx: &mut VisualTestContext) -> Option<&'static str> {
    let ring: Bounds<Pixels> = cx.debug_bounds("keyboard-here")?;
    ["first", "switch", "choice", "list", "last", "outside"]
        .into_iter()
        .find(|name| {
            cx.debug_bounds(name)
                .is_some_and(|b| b.contains(&ring.center()))
        })
}

#[gpui::test]
fn tab_goes_round_the_place_and_the_keys_press(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| Host {
        place: cx.focus_handle(),
        under: cx.focus_handle(),
        did: Vec::new(),
        at: 0,
    });
    cx.simulate_resize(size(px(800.0), px(600.0)));
    draw(cx);
    let place = view.read_with(cx, |h, _| h.place.clone());
    cx.update(|window, cx| window.focus(&place, cx));
    draw(cx);
    assert_eq!(ringed(cx), None, "no ring before a key");

    let mut went = Vec::new();
    for _ in 0..6 {
        key(cx, "tab");
        went.push(ringed(cx).unwrap_or("nowhere"));
    }
    assert_eq!(went, ["first", "switch", "choice", "list", "last", "first"]);
    key(cx, "shift-tab");
    assert_eq!(ringed(cx), Some("last"));

    let did = |cx: &mut VisualTestContext| {
        view.update(cx, |h, _| std::mem::take(&mut h.did))
            .join(", ")
    };
    key(cx, "enter");
    assert_eq!(did(cx), "last");
    key(cx, "space");
    assert_eq!(did(cx), "last");
    // A list opens and stays open, goes by the arrows, and Tab leaves it.
    let listed = |cx: &mut VisualTestContext| cx.debug_bounds("select-choice-scroll").is_some();
    key(cx, "shift-tab");
    key(cx, "enter");
    assert!(listed(cx));
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(did(cx), "list 1");
    assert!(!listed(cx));
    key(cx, "space");
    assert!(listed(cx));
    key(cx, "shift-tab");
    assert!(!listed(cx));
    assert_eq!(did(cx), "");
    // The arrows choose; past the ends there is nothing.
    key(cx, "left");
    assert_eq!(did(cx), "");
    key(cx, "right");
    key(cx, "right");
    key(cx, "right");
    assert_eq!(did(cx), "choice 1, choice 2");
    key(cx, "home");
    assert_eq!(did(cx), "choice 0");
    assert_eq!(ringed(cx), Some("choice"));
    key(cx, "shift-tab");
    key(cx, "space");
    assert_eq!(did(cx), "switch true");

    // The mouse moves and the ring goes; the next Tab goes on from there.
    let at = cx.debug_bounds("outside").unwrap().center();
    cx.simulate_mouse_move(at, None, gpui::Modifiers::default());
    draw(cx);
    assert_eq!(ringed(cx), None);
    key(cx, "tab");
    assert_eq!(ringed(cx), Some("choice"));
}
