//! A row of pills between round buttons that stay where they are.
//!
//! The author, 2026-12-25: 「药丸行横向Overflow时，两侧的圆形按钮都有一个方形的
//! 背景，导致横向滚动的药丸被直边裁切，而不是和圆形按钮重叠交叠」. The pills
//! scroll on under the buttons: the scrolled box ends at each button's middle,
//! where the circle is as tall as a pill, so its straight edge is behind the
//! button and nothing comes out on the other side. A button is clear glass
//! while nothing is under it and has a round ground while something is. A
//! pill feels the pointer only where it shows beside the buttons. An end
//! without a button has nothing to go under: the pills fade out there.

use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, RenderOnce, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::{
    choice::{PILL_GAP, reveal_x_at},
    scroll_x,
};
use crate::{
    style::child_id,
    theme::Theme,
    tokens::{Density, Rgb},
};

/// How far the scrolled box reaches under a round button: to its middle.
fn under(cx: &App) -> f32 {
    let density = if crate::touch::is_phone(cx) {
        Density::Touch
    } else {
        Density::Standard
    };
    density.controls().round / 2.0
}

/// How long the pills take to fade out at an end without a button.
const FADE: f32 = 20.0;

#[derive(IntoElement)]
pub struct PillRow {
    id: ElementId,
    scroll: ScrollHandle,
    pills: AnyElement,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    before: f32,
    end: f32,
    there: f32,
    faded: f32,
    ground: Option<Rgb>,
}

impl PillRow {
    /// `pills` scrolled by `scroll`. The scrolled box is `<id>-scroll`.
    pub fn new(
        id: impl Into<ElementId>,
        scroll: &ScrollHandle,
        pills: impl IntoElement,
    ) -> PillRow {
        PillRow {
            id: id.into(),
            scroll: scroll.clone(),
            pills: pills.into_any_element(),
            leading: None,
            trailing: None,
            before: 0.0,
            end: 0.0,
            there: 1.0,
            faded: 1.0,
            ground: None,
        }
    }

    /// The round button before the pills.
    pub fn leading(mut self, button: Option<AnyElement>) -> Self {
        self.leading = button;
        self
    }

    /// The round button after them: right after the last, and at the row's
    /// end where they do not all fit.
    pub fn trailing(mut self, button: Option<AnyElement>) -> Self {
        self.trailing = button;
        self
    }

    /// Room before the first pill that scrolls away with it.
    pub fn before(mut self, room: f32) -> Self {
        self.before = room;
        self
    }

    /// What its owner has at the row's end past the button there: the pills
    /// go no further than that button.
    pub fn end(mut self, taken: f32) -> Self {
        self.end = taken;
        self
    }

    /// How far its buttons, and what is past them, are there: at 0 the pills
    /// have the whole row. They show `faded`.
    pub fn there(mut self, there: f32, faded: f32) -> Self {
        self.there = there;
        self.faded = faded;
        self
    }

    /// What the row stands on, where that is not the desk.
    pub fn ground(mut self, ground: Rgb) -> Self {
        self.ground = Some(ground);
        self
    }
}

/// Where a [`PillRow`] is to be scrolled for `pill` to show clear of the
/// buttons it has ([`super::reveal_x`]); nothing when it does already.
pub fn reveal_pill_at(
    scroll: &ScrollHandle,
    pill: Bounds<Pixels>,
    leading: bool,
    trailing: bool,
    cx: &App,
) -> Option<f32> {
    let under = |button: bool| if button { under(cx) } else { 0.0 };
    reveal_x_at(scroll, pill, under(leading), under(trailing))
}

impl RenderOnce for PillRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let desk = self
            .ground
            .unwrap_or_else(|| Theme::of(window, cx).palette.desk);
        let covers = covered(&self.scroll);
        let buttons = [self.leading, self.trailing];
        let [before, after] = [0, 1].map(|end| buttons[end].is_some());
        let there = self.there;
        let under = under(cx) * there;
        let room = |button: bool| {
            if button {
                under + PILL_GAP * there
            } else {
                0.0
            }
        };
        let scrolled = child_id(&self.id, "scroll");
        let selector = scrolled.to_string();
        let mut row = div()
            .relative()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .when(before, |el| el.pl(px(under)))
            .when(after, |el| el.pr(px(under + self.end * there)))
            .child(
                scroll_x(scrolled, cx)
                    // Where the pills show (tests).
                    .debug_selector(move || selector)
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_w_0()
                    .child(Beside {
                        child: Some(
                            div()
                                .flex_none()
                                .pl(px(room(before) + self.before * there))
                                .pr(px(room(after)))
                                .child(self.pills)
                                .into_any_element(),
                        ),
                        scroll: self.scroll.clone(),
                        inset: [before, after].map(|button| if button { under } else { 0.0 }),
                        covers,
                    }),
            );
        for (end, button) in buttons.into_iter().enumerate() {
            if button.is_some() && self.faded <= 0.0 {
                continue;
            }
            let Some(button) = button else {
                row = row.when(covers[end], |el| el.child(fade(end, desk)));
                continue;
            };
            row = row.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .map(|el| match end {
                        0 => el.left_0(),
                        _ => el.right(px(self.end)),
                    })
                    .flex()
                    .items_center()
                    .opacity(self.faded)
                    .child(
                        div()
                            .flex_none()
                            .rounded_full()
                            .when(covers[end], |el| el.bg(desk.solid()))
                            .child(button),
                    ),
            );
        }
        row
    }
}

fn fade(end: usize, desk: Rgb) -> impl IntoElement {
    let (near, far) = (desk.alpha(0.0), desk.solid());
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(FADE))
        .map(|el| if end == 0 { el.left_0() } else { el.right_0() })
        .bg(gpui::linear_gradient(
            if end == 0 { 270.0 } else { 90.0 },
            gpui::linear_color_stop(near, 0.0),
            gpui::linear_color_stop(far, 1.0),
        ))
}

/// Whether pills lie past the scrolled box's start and past its end.
fn covered(scroll: &ScrollHandle) -> [bool; 2] {
    let (x, most) = (scroll.offset().x, scroll.max_offset().x);
    [x < px(-0.5), x > px(0.5) - most]
}

/// The scrolled pills: drawn on under the buttons, but with no place there
/// for the pointer (a pill lit up under the button pointed at).
struct Beside {
    child: Option<AnyElement>,
    scroll: ScrollHandle,
    /// How much of the box's start and end lies under a button.
    inset: [f32; 2],
    /// What the buttons were drawn for this frame.
    covers: [bool; 2],
}

impl Element for Beside {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.child.take().expect("laid out once");
        (child.request_layout(window, cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Laid out just now: the pills may have come to overflow, or to fit.
        if covered(&self.scroll) != self.covers {
            window.request_animation_frame();
        }
        let mut bounds = self.scroll.bounds();
        let [start, end] = self.inset.map(px);
        bounds.origin.x += start;
        bounds.size.width = (bounds.size.width - start - end).max(px(0.0));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            child.prepaint(window, cx)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx)
    }
}
