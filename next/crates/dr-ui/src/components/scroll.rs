//! Scroll containers. One keeps the wheel to itself, so that nothing under
//! or round it moves along; one that lies in another shares it
//! ([`crate::wheel`]).

use gpui::{
    App, Bounds, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, point, px,
};

use crate::wheel::{self, SharesWheel as _};

/// Vertical scroll container that stops wheel propagation.
pub fn scroll_y(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_y_scroll()
        .on_scroll(|e, _, cx| {
            wheel::around(e, cx);
            cx.stop_propagation();
        })
}

/// A vertical scroll container in something that scrolls: with nowhere to go
/// it leaves the wheel to what is around it.
pub fn scroll_inside(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let id = id.into();
    let scroll = window
        .use_keyed_state(crate::style::child_id(&id, "scrolled"), cx, |_, _| {
            ScrollHandle::new()
        })
        .read(cx)
        .clone();
    div()
        .id(id)
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .shares_wheel(&scroll)
}

/// Keeps the caret of an editor inside the scroller `scroll` tracks in sight:
/// it goes right after that scroller, as its sibling. A row typed past the
/// scroller's foot, or a caret put half out of it, scrolls it there. Where
/// the scroller itself is half out of sight, what is around it is asked too.
pub fn keeps_caret(scroll: &ScrollHandle) -> impl IntoElement + use<> {
    let scroll = scroll.clone();
    canvas(
        move |_, window, _| {
            let Some(caret) = window.take_autoscroll() else {
                return;
            };
            // Something beside the scroller has the keyboard.
            let (view, middle) = (scroll.bounds(), caret.center().x);
            if middle < view.left() || middle > view.right() {
                return;
            }
            let by = caret_push(view, caret);
            let at = scroll.offset();
            let y = (at.y + by).clamp(-scroll.max_offset().y, px(0.0));
            if (y - at.y).abs() > px(0.5) {
                scroll.set_offset(point(at.x, y));
                window.request_animation_frame();
            }
            let caret = caret + point(px(0.0), y - at.y);
            let seen = window.content_mask().bounds;
            if caret_push(seen, caret).abs() > px(0.5) {
                window.request_autoscroll(caret);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

/// How far what is in `view` moves for `caret` to be whole in it: its foot
/// first, then its head, which counts when both do not fit.
pub fn caret_push(view: Bounds<Pixels>, caret: Bounds<Pixels>) -> Pixels {
    let up = (view.bottom() - caret.bottom()).min(px(0.0));
    up + (view.top() - (caret.top() + up)).max(px(0.0))
}

/// A [`scroll_inside`] no higher than `most`. On a phone it keeps its whole
/// height and the one around it scrolls: under a finger the inner of two
/// would take every push.
pub fn scroll_within(
    id: impl Into<ElementId>,
    most: f32,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    if crate::touch::is_phone(cx) {
        div().id(id.into()).flex_none()
    } else {
        scroll_inside(id, window, cx).max_h(px(most))
    }
}

/// Horizontal scroll container that stops wheel propagation. A wheel that
/// only turns up and down still moves it sideways; a finger that goes up and
/// down does not mean to ([`scroll_x_inside`]).
pub fn scroll_x(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    if crate::touch::is_phone(cx) {
        return scroll_x_inside(id, cx);
    }
    div()
        .id(id.into())
        .overflow_x_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// A horizontal scroll container in something that scrolls up and down: it
/// keeps only what goes sideways, and a push up or down over it is the
/// page's. On a phone its first child is its own ([`before_items`]): it sees
/// that a flick to the row's end is over there.
pub fn scroll_x_inside(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let id = id.into();
    let settles = crate::touch::is_phone(cx)
        .then(|| crate::touch::settles_sideways(SharedString::from(id.to_string())));
    div()
        .id(id)
        .children(settles)
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .on_scroll(|e, window, cx| {
            let by = e.delta.pixel_delta(window.line_height());
            if by.x.abs() > by.y.abs() {
                cx.stop_propagation();
            }
        })
}

/// How many children of a [`scroll_x`] come before its items, for
/// `ScrollHandle::scroll_to_item`.
pub fn before_items(cx: &App) -> usize {
    usize::from(crate::touch::is_phone(cx))
}

/// Two-axis scroll container that stops wheel propagation.
pub fn scroll_both(id: impl Into<ElementId>) -> Stateful<Div> {
    div().id(id.into()).overflow_scroll().on_scroll(|e, _, cx| {
        wheel::around(e, cx);
        cx.stop_propagation();
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn a_caret_out_of_the_view_moves_it_just_enough() {
        let at = |top: f32, h: f32| Bounds::new(point(px(0.0), px(top)), size(px(2.0), px(h)));
        let view = at(100.0, 80.0);
        assert_eq!(caret_push(view, at(120.0, 24.0)), px(0.0));
        assert_eq!(caret_push(view, at(170.0, 24.0)), px(-14.0));
        assert_eq!(caret_push(view, at(90.0, 24.0)), px(10.0));
        assert_eq!(caret_push(view, at(120.0, 90.0)), px(-20.0), "its head");
    }
}
