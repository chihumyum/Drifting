//! Shared right-side temporary editor sheet layout and frame.
//!
//! Used by filled canvases (Board, Islands, Relations via `dr-view-peek`,
//! Library via `dr-view-material`, and Review via `dr-view-review`) so the
//! sheet's place, width, resize handle, ground and border are the same across
//! the workspace.
//!
//! The sheet always stands beside its canvas, which gives way and lays its
//! cards out again in the width left (2026-12-23 作者定: 「那去掉浮动吧」).
//! Until then it could also float over the canvas's right edge, where the
//! board, the review and the library could not be scrolled out from under it.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, ElementId, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px, relative,
};

use crate::Theme;
use crate::glass::{self, Ground};
use crate::tokens::surface;

/// The least width of an entry's or a file's sheet: narrower, the page in it
/// wraps every few words (2026-12-06). It gives way on a narrow canvas, see
/// [`side_sheet_width`].
pub const SHEET_MIN_WIDTH: f32 = 560.0;

/// The least width of the narrower review sheet, giving way likewise.
pub const REVIEW_SHEET_MIN_WIDTH: f32 = 400.0;

/// What a sheet's least width leaves of a narrow canvas: as much as a
/// sidebar opens with, which its cards are laid out for too, or half where
/// even that is more. Only the author's drag makes a sheet wider.
pub const CANVAS_MIN_WIDTH: f32 = 300.0;

pub const WIDTH_MIN: f32 = 0.26;
pub const WIDTH_MAX: f32 = 0.62;
pub const DEFAULT_WIDTH_RATIO: f32 = 0.40;

pub fn clamp_width_ratio(ratio: f32) -> f32 {
    ratio.clamp(WIDTH_MIN, WIDTH_MAX)
}

/// How wide a sheet with the share `ratio` and the least width `floor` is
/// drawn beside its canvas, `total` wide together: its share, or its least
/// width where the share is less, which leaves [`CANVAS_MIN_WIDTH`].
pub fn side_sheet_width(total: f32, ratio: f32, floor: f32) -> f32 {
    (total * ratio).max(floor.min((total - CANVAS_MIN_WIDTH).max(total * 0.5)))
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

/// An open temporary editor sheet, for [`with_side_sheet`].
pub struct SideSheet {
    /// Its share of the canvas and itself together.
    pub ratio: f32,
    /// Its least width ([`SHEET_MIN_WIDTH`], [`REVIEW_SHEET_MIN_WIDTH`]).
    pub floor: f32,
    /// The sheet, from [`side_sheet_frame`].
    pub sheet: AnyElement,
    pub on_drag: OnSheetResize,
}

/// Lays out a filled canvas's `main` area with its temporary editor sheet,
/// when one is open, beside it ([`side_sheet_width`] says how wide).
pub fn with_side_sheet(main: AnyElement, sheet: Option<SideSheet>) -> AnyElement {
    let row = div()
        .id("peek-split-row")
        .debug_selector(|| "peek-split-row".into())
        .relative()
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_row()
        .child(super::reflow::second_click_layer());
    let area = div()
        .debug_selector(|| "peek-split-main".into())
        .min_w_0()
        .h_full()
        .relative()
        .overflow_hidden();
    let Some(SideSheet {
        ratio,
        floor,
        sheet,
        on_drag,
    }) = sheet
    else {
        return row.child(area.flex_1().child(main)).into_any_element();
    };
    row.on_drag_move(move |event: &DragMoveEvent<SheetResizeDrag>, window, cx| {
        on_drag(event, window, cx);
    })
    // `side_sheet_width`, as a row lays it out: the sheet has half, or its
    // share where that is more, and grows to its least width before the
    // canvas does from its own (all but alone, by the two factors).
    .child(
        area.flex_basis(px(CANVAS_MIN_WIDTH))
            .flex_grow_1()
            .flex_shrink_1()
            .child(main),
    )
    .child(
        div()
            .h_full()
            .flex_grow(1000.0)
            .flex_shrink_0()
            .flex_basis(relative(0.5))
            .max_w(px(floor))
            .min_w(relative(ratio))
            .child(sheet),
    )
    .into_any_element()
}

/// Renders the shared paper frame of a right-side temporary editor sheet with
/// its left resize handle, pointer occlusion, ground scope, header, and body.
pub fn side_sheet_frame(
    id: impl Into<ElementId>,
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
        .size_full()
        .min_w_0()
        .bg(p.paper.solid())
        .border_l(px(surface::HAIRLINE))
        .border_color(p.hairline())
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

/// The same sheet inside a tab of a column of its owner's: the header and
/// the page on the sheet's paper, without an edge of its own (the column
/// has one, [`column_edge`]).
pub fn side_sheet_page(
    id: impl Into<ElementId>,
    header: AnyElement,
    body: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let inner = div()
        .id(id)
        .debug_selector(|| "peek-sheet".into())
        .size_full()
        .min_w_0()
        .min_h_0()
        .bg(p.paper.solid())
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
        );
    glass::surface(Ground::flat(p.paper), inner).into_any_element()
}

/// The left edge of a column at the right of a filled view, which drags its
/// width: a [`SheetResizeDrag`] for the row's `on_drag_move`
/// ([`column_width_from_drag`]). It lies over the column's hairline and
/// takes no room.
pub fn column_edge(
    id: impl Into<ElementId>,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let id = id.into();
    let selector = id.clone();
    div()
        .id(id)
        .debug_selector(move || selector.to_string())
        .role(gpui::Role::Button)
        .aria_label(label)
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-3.0))
        .w(px(6.0))
        .occlude()
        .cursor_col_resize()
        .hover(|s| s.bg(p.hairline()))
        .on_drag(SheetResizeDrag, |drag, _, _, cx| cx.new(|_| *drag))
        .into_any_element()
}

/// How wide the drag of a [`column_edge`] makes the column, from the right
/// edge of the row it is in.
pub fn column_width_from_drag(event: &DragMoveEvent<SheetResizeDrag>) -> f32 {
    f32::from(event.bounds.right() - event.event.position.x)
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
