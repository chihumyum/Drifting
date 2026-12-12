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

/// Horizontal scroll container that stops wheel propagation.
pub fn scroll_x(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_x_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// Two-axis scroll container that stops wheel propagation.
pub fn scroll_both(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .overflow_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}
