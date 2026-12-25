//! Scroll containers with wheel propagation stopped by default so nested
//! scrollers never bleed into outer pages, sidebars, or sheets.

use gpui::{
    Div, ElementId, InteractiveElement as _, Stateful, StatefulInteractiveElement as _, div,
};

/// Vertical scroll container that stops wheel propagation.
pub fn scroll_y(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// Horizontal scroll container that stops wheel propagation. Under a
/// finger it keeps only what goes sideways: a pan up or down that began on
/// it is the page's.
pub fn scroll_x(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_x_scroll()
        .on_scroll(|e, window, cx| {
            let by = e.delta.pixel_delta(window.line_height());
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
