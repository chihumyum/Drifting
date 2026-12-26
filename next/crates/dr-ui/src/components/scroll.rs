//! Scroll containers with wheel propagation stopped by default so nested
//! scrollers never bleed into outer pages, sidebars, or sheets.

use gpui::{
    App, Div, ElementId, InteractiveElement as _, Stateful, StatefulInteractiveElement as _,
    Styled as _, div, prelude::FluentBuilder as _, px,
};

/// Vertical scroll container that stops wheel propagation.
pub fn scroll_y(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// A [`scroll_y`] no higher than `most` inside something that scrolls. On a
/// phone it keeps its whole height and the one around it scrolls: under a
/// finger the inner of two would take every push.
pub fn scroll_within(id: impl Into<ElementId>, most: f32, cx: &App) -> Stateful<Div> {
    if crate::touch::is_phone(cx) {
        div().id(id.into()).flex_none()
    } else {
        scroll_y(id).max_h(px(most))
    }
}

/// Horizontal scroll container that stops wheel propagation. Under a
/// finger it keeps only what goes sideways: a pan up or down that began on
/// it is the page's.
pub fn scroll_x(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_x_scroll()
        // A wheel that only turns up and down still moves it sideways; a
        // finger that goes up and down does not mean to.
        .when(crate::touch::is_phone(cx), |el| {
            el.restrict_scroll_to_axis()
        })
        .on_scroll(|e, window, cx| {
            let by = e
                .delta
                .pixel_delta(window.line_height(), window.viewport_size());
            if !crate::touch::is_phone(cx) || by.x.abs() > by.y.abs() {
                cx.stop_propagation();
            }
        })
}

/// Two-axis scroll container that stops wheel propagation.
pub fn scroll_both(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}
