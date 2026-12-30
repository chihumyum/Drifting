//! A row that slides under a finger where it is longer than the room it has
//! (a phone's Tabs, the ways a Tab is shown, the islands' own line): a pan on
//! it is its own, not the paper's, and what is cut by its right edge goes out
//! there.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Div, IntoElement, ParentElement as _, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, canvas, div, linear_color_stop, linear_gradient,
    px,
};

use crate::{Theme, touch};

/// How wide the end of the row goes out.
const FADE: f32 = 28.0;

/// How a row stands in its `scroll`, as it was last laid out.
pub struct Sliding {
    scroll: ScrollHandle,
    slides: bool,
    more: bool,
}

impl Sliding {
    pub fn of(scroll: &ScrollHandle) -> Self {
        let slides = scroll.max_offset().x > px(0.0);
        let more = slides && -scroll.offset().x < scroll.max_offset().x - px(1.0);
        Self {
            scroll: scroll.clone(),
            slides,
            more,
        }
    }

    /// `row`, whose scrolling `scroll` keeps, over the desk. The row lays its
    /// children out as a flex row, or it is never longer than its room.
    pub fn row(row: Stateful<Div>, scroll: &ScrollHandle, theme: &Theme) -> Div {
        let this = Self::of(scroll);
        div()
            .relative()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .children(this.pan())
            .child(row.track_scroll(scroll))
            .child(this.end(theme, 0.0))
    }

    /// Before the row, in what holds it (`relative`).
    pub fn pan(&self) -> Option<impl IntoElement> {
        self.slides.then(touch::pans_sideways)
    }

    /// Right after the row, `margin` from it: its end going out over the
    /// desk. A row learns whether it slides only once it is laid out: where
    /// that is not what it was drawn for, the view is drawn again.
    pub fn end(&self, theme: &Theme, margin: f32) -> AnyElement {
        let desk = theme.palette.desk;
        let (scroll, drawn) = (self.scroll.clone(), (self.slides, self.more));
        let look = canvas(
            move |_, window, cx| {
                let now = Self::of(&scroll);
                if (now.slides, now.more) != drawn {
                    let view = window.current_view();
                    window.defer(cx, move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .w_0()
            .h(px(theme.scale.control_height))
            .ml(px(margin))
            .child(look.absolute().size_0())
            .when(self.more, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(FADE))
                        .bg(linear_gradient(
                            90.0,
                            linear_color_stop(desk.alpha(0.0), 0.0),
                            linear_color_stop(desk.solid(), 1.0),
                        )),
                )
            })
            .into_any_element()
    }
}
