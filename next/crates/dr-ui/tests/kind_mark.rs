//! A kind mark is one canvas the size of its slot (r1206 P2). It was a box
//! of the slot's size holding a canvas as large; whatever it sits in, the
//! room it takes, and so where everything round it goes, is the box's.

use dr_ui::sand::{Kind, KindMark, MARK_SLOT};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, Window, div, px,
};

/// How the mark was built before r1206 P2: a box of the slot's size, the
/// canvas over all of it.
fn as_a_box(scale: f32, _: &'static str) -> AnyElement {
    div()
        .size(px(MARK_SLOT * scale))
        .flex_none()
        .relative()
        .child(div().absolute().top_0().left_0().size_full())
        .into_any_element()
}

fn mark(scale: f32, id: &'static str) -> AnyElement {
    KindMark::new(id, Kind::Element)
        .scale(scale)
        .into_any_element()
}

/// The places a mark sits in across the interface: a row with words after
/// it, a card's face centring a row, a block above words, and a row too
/// narrow for what it holds. `tag` names the probes after the mark.
fn places(
    tag: &'static str,
    scale: f32,
    mark: impl Fn(f32, &'static str) -> AnyElement,
) -> gpui::Div {
    let probe = move |at: &'static str| {
        div()
            .debug_selector(move || format!("{tag}-{at}"))
            .text_size(px(10.0))
            .child("名字")
    };
    div()
        .w(px(200.0))
        .flex()
        .flex_col()
        .child(
            div()
                .debug_selector(move || format!("{tag}-row"))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(mark(scale, "in-row"))
                .child(probe("after-in-row")),
        )
        .child(
            div()
                .h(px(13.0))
                .w(px(60.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    div()
                        .debug_selector(move || format!("{tag}-face"))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(mark(scale, "on-face")),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("{tag}-block"))
                .child(mark(scale, "in-block"))
                .child(probe("below-in-block")),
        )
        .child(
            div()
                .w(px(12.0))
                .flex()
                .flex_row()
                .child(mark(scale, "in-narrow-row"))
                .child(probe("after-in-narrow-row")),
        )
}

struct Host {
    scale: f32,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let scale = self.scale;
        div()
            .size_full()
            .flex()
            .flex_row()
            .items_start()
            .child(places("box", scale, as_a_box))
            .child(places("canvas", scale, mark))
    }
}

#[gpui::test]
fn a_mark_takes_the_room_its_box_did(cx: &mut TestAppContext) {
    for scale in [1.0, 7.0 / 14.0, 11.0 / 14.0, 15.0 / 14.0, 2.0] {
        let (_, cx) = cx.add_window_view(|_, _| Host { scale });
        cx.run_until_parked();
        // `debug_bounds` takes its selector for good: the pairs are spelt out.
        for (at, box_at, canvas_at) in [
            ("row", "box-row", "canvas-row"),
            ("after-in-row", "box-after-in-row", "canvas-after-in-row"),
            ("face", "box-face", "canvas-face"),
            ("block", "box-block", "canvas-block"),
            (
                "below-in-block",
                "box-below-in-block",
                "canvas-below-in-block",
            ),
            (
                "after-in-narrow-row",
                "box-after-in-narrow-row",
                "canvas-after-in-narrow-row",
            ),
        ] {
            let before = cx.debug_bounds(box_at).expect("drawn");
            let after = cx.debug_bounds(canvas_at).expect("drawn");
            assert_eq!(
                before.size, after.size,
                "{at} at {scale}: as large as beside the box"
            );
            assert_eq!(
                before.origin.y, after.origin.y,
                "{at} at {scale}: as far down"
            );
            assert_eq!(
                before.origin.x + px(200.0),
                after.origin.x,
                "{at} at {scale}: as far in"
            );
        }
    }
}
