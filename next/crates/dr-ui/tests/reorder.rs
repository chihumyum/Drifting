//! A row whose arrangement changes ([`reorder::Glide`]): each thing in it is
//! shown sliding from where it was into where it is laid out now, on the
//! reorder's spring; only a new arrangement starts that, so the row moving
//! as a whole slides nothing; a thing can start from a point of its own
//! (a Tab let go: the copy in the hand).

use std::time::Instant;

use dr_ui::{anim, components::reorder, tokens::motion};
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render,
    SharedString, Styled as _, TestAppContext, VisualTestContext, Window, div, point, px,
};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

struct Row {
    order: Vec<&'static str>,
    arranged: u64,
    pad: f32,
    /// Where "a" starts this frame from, if anywhere.
    from: Option<Point<Pixels>>,
}

impl Render for Row {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().flex().flex_row().pl(px(self.pad)).pt(px(10.0));
        for name in &self.order {
            let name = *name;
            let state = reorder::use_glide(SharedString::from(format!("glide-{name}")), window, cx);
            let from = self.from.filter(|_| name == "a");
            row = row.child(
                reorder::glide(
                    state,
                    self.arranged,
                    div()
                        .debug_selector(move || format!("box-{name}"))
                        .w(px(50.0))
                        .h(px(20.0)),
                )
                .from(from),
            );
        }
        self.from = None;
        row
    }
}

fn x(cx: &mut VisualTestContext, name: &'static str) -> f32 {
    let selector: &'static str = Box::leak(format!("box-{name}").into_boxed_str());
    f32::from(cx.debug_bounds(selector).expect("drawn").origin.x)
}

#[gpui::test]
fn a_new_arrangement_glides_and_a_row_moving_as_a_whole_does_not(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Row {
        order: vec!["a", "b"],
        arranged: 0,
        pad: 0.0,
        from: None,
    });
    let t0 = Instant::now();
    anim::freeze(Some(t0));
    frame(cx);
    assert_eq!((x(cx, "a"), x(cx, "b")), (0.0, 50.0));

    // Swapped: laid out the other way round, each is still shown where it
    // was the moment it changes, half way a little later, home at the end.
    view.update(cx, |r, cx| {
        r.order.reverse();
        r.arranged += 1;
        cx.notify();
    });
    frame(cx);
    assert_eq!((x(cx, "a"), x(cx, "b")), (0.0, 50.0));
    anim::freeze(Some(t0 + motion::SPRING_DURATION / 5));
    frame(cx);
    let (a, b) = (x(cx, "a"), x(cx, "b"));
    assert!(a > 0.0 && a < 50.0, "on its way: {a}");
    assert!(b > 0.0 && b < 50.0, "on its way: {b}");
    anim::freeze(Some(t0 + motion::SPRING_DURATION));
    frame(cx);
    assert_eq!((x(cx, "a"), x(cx, "b")), (50.0, 0.0));

    // The whole row moves (its column opens): no new arrangement, nothing
    // slides.
    view.update(cx, |r, cx| {
        r.pad = 30.0;
        cx.notify();
    });
    frame(cx);
    assert_eq!((x(cx, "a"), x(cx, "b")), (80.0, 30.0));

    // Started from a point of its own: shown there, then home.
    view.update(cx, |r, cx| {
        r.from = Some(point(px(200.0), px(10.0)));
        cx.notify();
    });
    frame(cx);
    assert_eq!(x(cx, "a"), 200.0);
    anim::freeze(Some(t0 + motion::SPRING_DURATION * 2));
    frame(cx);
    assert_eq!(x(cx, "a"), 80.0);
    anim::freeze(None);
}
