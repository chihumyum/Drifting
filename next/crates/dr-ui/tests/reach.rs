//! Small controls under a finger ([`touch::reach`], X-jny-17): each is hit
//! from 44px round it, drawn and laid out as before; two near each other
//! share what is between them; a pointer hits what it points at.

use dr_ui::{
    components::{Button, Segmented, Switch},
    touch,
};
use gpui::{
    Bounds, Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels,
    PlatformInput, Point, Render, Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, Window, div, point, px, size,
};

#[derive(Default)]
struct Host {
    hit: Vec<&'static str>,
    covered: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = cx.weak_entity();
        let hit = move |what: &'static str| {
            let host = host.clone();
            move |cx: &mut gpui::App| {
                host.update(cx, |h, _| h.hit.push(what)).ok();
            }
        };
        let place = |top: f32, name: &'static str| {
            div()
                .absolute()
                .left(px(100.0))
                .top(px(top))
                .debug_selector(move || name.into())
        };
        let (upper, lower) = (hit("upper"), hit("lower"));
        let (word, press) = (hit("word"), hit("press"));
        div()
            .size_full()
            .child(touch::lifts())
            .child(
                place(100.0, "upper")
                    .child(Switch::new("s1", false).on_change(move |_, _, cx| upper(cx))),
            )
            .child(
                place(130.0, "lower")
                    .child(Switch::new("s2", false).on_change(move |_, _, cx| lower(cx))),
            )
            .child(
                place(300.0, "words").child(
                    Segmented::new("seg", ["a", "b"], 0).on_change(move |_, _, cx| word(cx)),
                ),
            )
            .child(
                place(500.0, "press").child(Button::new("b", "press").on_click(move |_, _, cx| {
                    press(cx);
                })),
            )
            .when_covered(self.covered)
    }
}

trait Cover {
    fn when_covered(self, covered: bool) -> Self;
}

impl Cover for gpui::Div {
    fn when_covered(self, covered: bool) -> Self {
        if !covered {
            return self;
        }
        self.child(div().id("cover").absolute().size_full().occlude())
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

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Touch(TouchEvent {
                    id: TouchId(1),
                    phase,
                    position: at,
                    ..Default::default()
                }),
                cx,
            );
        });
    }
    draw(cx);
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).unwrap()
}

#[gpui::test]
fn a_finger_beside_a_small_control_hits_it(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        touch::set_phone(true, cx);
    });
    let (view, cx) = cx.add_window_view(|_, _| Host::default());
    cx.simulate_resize(size(px(393.0), px(800.0)));
    draw(cx);
    let hits =
        |cx: &mut VisualTestContext| view.update(cx, |h, _| std::mem::take(&mut h.hit)).join(" ");

    let (upper, lower) = (at(cx, "upper"), at(cx, "lower"));
    assert_eq!(upper.size.height, px(18.0), "drawn as before");
    let x = upper.center().x;
    // 13px over it is still its own; further off is no one's.
    tap(cx, point(x, upper.top() - px(12.0)));
    assert_eq!(hits(cx), "upper");
    tap(cx, point(x, upper.top() - px(16.0)));
    assert_eq!(hits(cx), "");
    // The 12px between the two are shared, never both's.
    tap(cx, point(x, upper.bottom() + px(4.0)));
    assert_eq!(hits(cx), "upper");
    tap(cx, point(x, lower.top() - px(4.0)));
    assert_eq!(hits(cx), "lower");
    tap(cx, lower.center());
    assert_eq!(hits(cx), "lower");

    // The words of a choice, and a button.
    let words = at(cx, "words");
    let least = px(touch::LEAST);
    assert!(words.size.height < least);
    let over = (least - words.size.height) / 2.0 - px(1.0);
    tap(cx, point(words.right() - px(6.0), words.top() - over));
    assert_eq!(hits(cx), "word");
    let button = at(cx, "press");
    let over = (least - button.size.height) / 2.0 - px(1.0);
    assert!(over > px(0.0), "{button:?}");
    tap(cx, point(button.center().x, button.bottom() + over));
    assert_eq!(hits(cx), "press");

    // What lies over them all keeps the tap.
    view.update(cx, |h, cx| {
        h.covered = true;
        cx.notify();
    });
    draw(cx);
    tap(cx, point(x, upper.top() - px(12.0)));
    assert_eq!(hits(cx), "");
}

#[gpui::test]
fn a_pointer_hits_what_it_points_at(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
    });
    let (view, cx) = cx.add_window_view(|_, _| Host::default());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    draw(cx);
    let upper = at(cx, "upper");
    cx.simulate_click(
        point(upper.center().x, upper.top() - px(4.0)),
        Modifiers::default(),
    );
    draw(cx);
    assert!(view.read_with(cx, |h, _| h.hit.is_empty()));
    cx.simulate_click(upper.center(), Modifiers::default());
    draw(cx);
    assert_eq!(view.read_with(cx, |h, _| h.hit.clone()), ["upper"]);
}
