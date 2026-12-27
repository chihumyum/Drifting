//! Pills that scroll on under the round buttons at the two ends of their row
//! (the author, 2026-12-25: 「导致横向滚动的药丸被直边裁切，而不是和圆形按钮
//! 重叠交叠」): the scrolled box ends at each button's middle, a pill part way
//! under a button is the button's to press and to point at there, and the
//! first and the last pill can be scrolled clear of them.

use std::{cell::RefCell, rc::Rc};

use dr_ui::{
    components::{IconButton, PILL_GAP, PillRow, reveal_pill_at},
    sand::Icon,
};
use gpui::{
    Bounds, Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels,
    Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

const PILL: f32 = 80.0;

struct Host {
    pills: usize,
    scroll: ScrollHandle,
    /// What was pressed or pointed at, in order.
    heard: Rc<RefCell<Vec<String>>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let say = |what: String| {
            let heard = self.heard.clone();
            move || heard.borrow_mut().push(what.clone())
        };
        let button = |id: &'static str, icon| {
            let pressed = say(format!("press {id}"));
            IconButton::new(id, icon)
                .label(id)
                .on_click(move |_, _, _| pressed())
                .into_any_element()
        };
        let pills = (0..self.pills).map(|i| {
            let (pressed, pointed) = (say(format!("press {i}")), say(format!("over {i}")));
            div()
                .id(("pill", i))
                .debug_selector(move || format!("pill-{i}"))
                .flex_none()
                .w(px(PILL))
                .h(px(28.0))
                .on_click(move |_, _, _| pressed())
                .on_hover(move |over, _, _| {
                    if *over {
                        pointed()
                    }
                })
        });
        div().size_full().pl(px(40.0)).pt(px(40.0)).child(
            div().w(px(300.0)).flex().child(
                PillRow::new("row", &self.scroll, div().flex().children(pills))
                    .leading(Some(button("lead", Icon::Plus)))
                    .trailing(Some(button("plus", Icon::Plus))),
            ),
        )
    }
}

fn host(cx: &mut TestAppContext, pills: usize) -> (gpui::Entity<Host>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(move |_, _| Host {
        pills,
        scroll: ScrollHandle::new(),
        heard: Rc::default(),
    });
    cx.update(|window, _| window.activate_window());
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(selector).expect(selector)
}

fn scroll_to(view: &gpui::Entity<Host>, cx: &mut VisualTestContext, x: f32) {
    view.update(cx, |h, cx| {
        h.scroll.set_offset(point(px(x), px(0.0)));
        cx.notify();
    });
    frame(cx);
}

#[gpui::test]
fn the_plus_follows_the_last_pill(cx: &mut TestAppContext) {
    let (_view, cx) = host(cx, 2);
    let (lead, first) = (bounds(cx, "lead"), bounds(cx, "pill-0"));
    let (last, plus) = (bounds(cx, "pill-1"), bounds(cx, "plus"));
    assert_eq!(first.left() - lead.right(), px(PILL_GAP));
    assert_eq!(plus.left() - last.right(), px(PILL_GAP));
}

/// A finger's round button is larger, and no nearer to the pills.
#[gpui::test]
fn on_a_phone_the_plus_follows_the_last_pill(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::touch::set_phone(true, cx));
    let (_view, cx) = host(cx, 2);
    let (last, plus) = (bounds(cx, "pill-1"), bounds(cx, "plus"));
    assert_eq!(plus.size.width, px(40.0));
    assert_eq!(plus.left() - last.right(), px(PILL_GAP));
}

#[gpui::test]
fn pills_pass_under_the_buttons(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, 10);
    let (lead, plus) = (bounds(cx, "lead"), bounds(cx, "plus"));
    let row = bounds(cx, "row-scroll");
    assert_eq!(row.left(), lead.center().x);
    assert_eq!(row.right(), plus.center().x);
    assert_eq!(plus.right(), px(340.0), "at the row's end");

    // The first pill part way under the leading button.
    scroll_to(&view, cx, -20.0);
    let first = bounds(cx, "pill-0");
    assert!(first.left() < lead.right() && lead.right() < first.right());
    assert_eq!(bounds(cx, "lead"), lead, "the button stays");

    // Over both: the button's alone.
    let both = point(lead.right() - px(5.0), lead.center().y);
    assert!(row.contains(&both) && first.contains(&both));
    cx.simulate_click(both, Modifiers::default());
    frame(cx);
    let heard = view.read_with(cx, |h, _| h.heard.take());
    assert_eq!(heard, ["press lead"]);

    // Beside the button, the pill's.
    let beside = point(lead.right() + px(5.0), lead.center().y);
    cx.simulate_mouse_move(beside, None, Modifiers::default());
    frame(cx);
    cx.simulate_click(beside, Modifiers::default());
    let heard = view.read_with(cx, |h, _| h.heard.take());
    assert_eq!(heard, ["over 0", "press 0"]);
}

#[gpui::test]
fn a_revealed_pill_is_clear_of_the_buttons(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, 10);
    for i in [9, 0, 5] {
        let pill = bounds(cx, &format!("pill-{i}"));
        view.update(cx, |h, cx| {
            if let Some(x) = reveal_pill_at(&h.scroll, pill, true, true, cx) {
                h.scroll.set_offset(point(px(x), px(0.0)));
            }
            cx.notify();
        });
        frame(cx);
        let (lead, plus) = (bounds(cx, "lead"), bounds(cx, "plus"));
        let pill = bounds(cx, &format!("pill-{i}"));
        assert!(
            pill.left() >= lead.right() && pill.right() <= plus.left(),
            "{i}: {pill:?} between {lead:?} and {plus:?}"
        );
    }
}
