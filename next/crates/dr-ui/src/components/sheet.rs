//! Shared right-side temporary editor sheet layout and frame.
//!
//! Used by filled canvases (Board, Islands, Relations via `dr-view-peek`,
//! Library via `dr-view-material`, and Review via `dr-view-review`) so
//! Floating/Docked placement, resize handles, ground scoping, and borders
//! behave identically across the workspace.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, ElementId, Global,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, relative,
};

use crate::Theme;
use crate::glass::{self, Ground};
use crate::tokens::{radius, surface};

/// How a right-side temporary editor sheet sits relative to its filled canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetPlacement {
    /// Floats over the right edge of the canvas.
    #[default]
    Floating,
    /// Sits side by side with the canvas, narrowing the main area.
    Docked,
}

#[derive(Default)]
struct SheetPlacementGlobal {
    placement: SheetPlacement,
}

impl Global for SheetPlacementGlobal {}

/// Returns the shared default placement for temporary editor sheets.
pub fn sheet_placement(cx: &App) -> SheetPlacement {
    cx.try_global::<SheetPlacementGlobal>()
        .map_or(SheetPlacement::Floating, |g| g.placement)
}

/// Persists the shared placement for temporary editor sheets across canvases.
pub fn set_sheet_placement(placement: SheetPlacement, cx: &mut App) {
    if cx.has_global::<SheetPlacementGlobal>() {
        cx.global_mut::<SheetPlacementGlobal>().placement = placement;
    } else {
        cx.set_global(SheetPlacementGlobal { placement });
    }
}

pub fn toggle_sheet_placement(cx: &mut App) -> SheetPlacement {
    let next = match sheet_placement(cx) {
        SheetPlacement::Floating => SheetPlacement::Docked,
        SheetPlacement::Docked => SheetPlacement::Floating,
    };
    set_sheet_placement(next, cx);
    next
}

/// Default minimum width of a floating entry/media temporary editor sheet.
pub const SHEET_MIN_WIDTH: f32 = 560.0;

/// Minimum width of a narrower review/annotation temporary editor sheet.
pub const REVIEW_SHEET_MIN_WIDTH: f32 = 400.0;

/// Minimum left clearance kept for the canvas beside a floating sheet.
pub const SHEET_ROOM_LEFT: f32 = 24.0;

pub const DOCKED_MIN_WIDTH: f32 = 280.0;

pub const WIDTH_MIN: f32 = 0.26;
pub const WIDTH_MAX: f32 = 0.62;
pub const DEFAULT_WIDTH_RATIO: f32 = 0.40;

pub fn clamp_width_ratio(ratio: f32) -> f32 {
    ratio.clamp(WIDTH_MIN, WIDTH_MAX)
}

pub fn resize_ratio_from_drag(event: &DragMoveEvent<SheetResizeDrag>) -> Option<f32> {
    let width = f32::from(event.bounds.size.width);
    if width <= 1.0 {
        return None;
    }
    let from_right = f32::from(event.bounds.right() - event.event.position.x);
    Some(clamp_width_ratio(from_right / width))
}

/// Drag payload for resizing a temporary editor sheet from its left edge.
#[derive(Clone, Copy)]
pub struct SheetResizeDrag;

impl Render for SheetResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().w(px(1.0)).h(px(1.0))
    }
}

/// Callback run while dragging the left resize handle of a sheet.
pub type OnSheetResize = Rc<dyn Fn(&DragMoveEvent<SheetResizeDrag>, &mut Window, &mut App)>;

/// Lays out a filled canvas's `main` area alongside an optional temporary
/// editor sheet: side by side in [`SheetPlacement::Docked`], or floating over
/// the right edge in [`SheetPlacement::Floating`].
pub fn with_side_sheet(
    main: AnyElement,
    docked: Option<(f32, AnyElement, OnSheetResize)>,
    floating: Option<AnyElement>,
) -> AnyElement {
    if let Some((ratio, sheet, on_drag)) = docked {
        div()
            .id("peek-split-row")
            .debug_selector(|| "peek-split-row".into())
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_row()
            .on_drag_move(move |event: &DragMoveEvent<SheetResizeDrag>, window, cx| {
                on_drag(event, window, cx);
            })
            .child(
                div()
                    .debug_selector(|| "peek-split-main".into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .child(main),
            )
            .child(
                div()
                    .flex_none()
                    .h_full()
                    .w(relative(ratio))
                    .min_w(px(DOCKED_MIN_WIDTH))
                    .child(sheet),
            )
            .into_any_element()
    } else {
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(main)
            .children(floating)
            .into_any_element()
    }
}

pub fn docked_sheet_wrap(sheet: AnyElement) -> AnyElement {
    div()
        .id("peek-sheet-docked")
        .debug_selector(|| "peek-sheet-docked".into())
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_row()
        .child(sheet)
        .into_any_element()
}

/// Wraps a floating sheet over the right edge of its canvas, handling resize drags.
pub fn floating_sheet_area(
    on_drag: impl Fn(&DragMoveEvent<SheetResizeDrag>, &mut Window, &mut App) + 'static,
    sheet: AnyElement,
) -> AnyElement {
    div()
        .id("peek-sheet-area")
        .absolute()
        .inset_0()
        .flex()
        .flex_row()
        .justify_end()
        .py(px(12.0))
        .on_drag_move(on_drag)
        .child(sheet)
        .into_any_element()
}

/// Renders the shared paper frame of a right-side temporary editor sheet with
/// its left resize handle, pointer occlusion, ground scope, header, and body.
#[allow(clippy::too_many_arguments)]
pub fn side_sheet_frame(
    id: impl Into<ElementId>,
    docked: bool,
    width_ratio: f32,
    min_width: f32,
    resize_label: SharedString,
    header: AnyElement,
    body: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let inner = div()
        .id(id)
        .debug_selector(|| "peek-sheet".into())
        .h_full()
        .when(docked, |el| {
            el.w_full()
                .min_w_0()
                .bg(p.paper.solid())
                .border_l(px(surface::HAIRLINE))
                .border_color(p.hairline())
        })
        .when(!docked, |el| {
            el.flex_basis(px(min_width))
                .flex_shrink_1()
                .min_w(relative(width_ratio))
                .ml(px(SHEET_ROOM_LEFT))
                .mr(px(12.0))
                .rounded(px(radius::MD))
                .bg(p.paper.solid())
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline())
        })
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .flex()
        .flex_row()
        .overflow_hidden()
        .child(
            div()
                .id("se-sheet-resize-handle")
                .role(gpui::Role::Button)
                .aria_label(resize_label)
                .w(px(6.0))
                .h_full()
                .cursor_col_resize()
                .hover(|s| s.bg(p.hairline()))
                .on_drag(SheetResizeDrag, |drag, _, _, cx| cx.new(|_| *drag)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(header)
                .child(
                    div()
                        .id("se-sheet-editor-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(body),
                ),
        );
    glass::surface(Ground::flat(p.paper), inner).into_any_element()
}

/// Renders the shared top bar of a temporary editor sheet: leading title block
/// and trailing compact controls separated by a hairline rule below.
pub fn side_sheet_header(
    leading: AnyElement,
    actions: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    div()
        .px(px(12.0))
        .py(px(8.0))
        .border_b(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(leading),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .children(actions),
        )
        .into_any_element()
}
