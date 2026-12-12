//! Project Home on the desk (r1204 H; the author on the 2026-12-03 whole-
//! window prototype, 题二乙「桌面分区」: 「三题整窗原型全部按照你的推荐来」).
//!
//! Home has no prose, so it has no white sheet (the shell draws none under
//! it, `dr-shell`'s `stage.rs`): the book's name, its synopsis and three
//! large numbers are written on the desk; under them two columns of slips
//! (继续写 and the Agent's cards on the left, 全书 and 作品设定 on the
//! right) and one slip the width of both (项目模板). A slip is a module's
//! piece of paper: the `paper` colour flat on the desk, a hairline round
//! it, no shadow, its module's name above it.
//!
//! The slip is Home's own for now. The entry page's slips (the same round's
//! E, 「纸片一摞」) are to share one piece with it in `dr-ui`.

use dr_ui::{
    Theme,
    components::{SectionHeader, paper},
    tokens::{Palette, radius, space, surface},
};
use gpui::{
    AnyElement, Div, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, prelude::FluentBuilder as _, px,
};

/// The column is the paper's width (720 by default) and the two columns of
/// slips side by side need at least this much of it; narrower (a narrow
/// window, or a narrower page in the settings), the slips are one column
/// in the same order: 继续写, the Agent's cards, 全书, 作品设定, 项目模板.
/// The prototype draws only the 720 column; this is the conservative fall-
/// back (r1204 H report).
pub const TWO_COLUMNS_MIN: f32 = 660.0;

/// Room kept on each side when the column is narrower than the page width
/// (the slips would otherwise touch the side columns).
pub const NARROW_GUTTER: f32 = 16.0;

/// What Home makes of its `width` (0 before its first frame: as wide as the
/// page) beside the page width setting: the room kept at each side, and
/// whether the slips are one column.
pub fn room(width: f32, page_width: f32) -> (f32, bool) {
    if width <= 0.0 {
        return (0.0, page_width < TWO_COLUMNS_MIN);
    }
    let gutter = if width < page_width - 0.5 {
        NARROW_GUTTER
    } else {
        0.0
    };
    (gutter, width - 2.0 * gutter < TWO_COLUMNS_MIN)
}

/// Standard gap between the head (name, synopsis, numbers) and the slips
/// (the prototype's 22).
pub const HEAD_GAP: f32 = 22.0;

/// Density-aware space between the head and the slips (22 standard, 16 dense).
pub fn head_gap(theme: &Theme) -> f32 {
    theme.density.page().section_gap.min(HEAD_GAP)
}

/// Density-aware space between stacked slips (18 standard, 14 dense).
pub fn slip_gap(theme: &Theme) -> f32 {
    theme.density.page().card_gap + 4.0
}

/// A module on the desk: its name (and, at the right, one action) above its
/// slip.
pub fn module(
    id: &'static str,
    name: SharedString,
    action: Option<AnyElement>,
    body: impl IntoElement,
    theme: &Theme,
) -> Div {
    let page = theme.density.page();
    let mut header = SectionHeader::new(name).structure().pad_x(space::S0);
    if let Some(action) = action {
        header = header.trailing(action);
    }
    div()
        .debug_selector(move || id.into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(page.slip_pad_top + 3.0))
        .child(div().min_h(px(22.0)).flex().items_center().child(header))
        .child(slip(body, theme))
}

/// A slip: the paper colour flat on the desk, a hairline round it. Glass
/// inside it (fields, buttons) lies on the paper. The same paper as the
/// entry page's slips (`dr_ui::components::paper`).
pub fn slip(body: impl IntoElement, theme: &Theme) -> impl IntoElement {
    let p = theme.palette;
    let page = theme.density.page();
    paper::flat_surface(
        p.paper,
        div()
            .w_full()
            .min_w_0()
            .rounded(px(surface::PAGE_RADIUS))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .px(px(page.slip_pad_x))
            .py(px(page.row_pad_y + 5.0))
            .flex()
            .flex_col()
            .gap(px(page.card_gap - 2.0))
            .child(body),
    )
}

/// One of 全书's tiles inside its slip: the page colour, a fainter
/// hairline.
pub fn tile(body: impl IntoElement, p: &Palette) -> impl IntoElement {
    paper::flat_surface(
        p.page,
        div()
            .min_w_0()
            .rounded(px(radius::SM))
            .overflow_hidden()
            .border(px(surface::HAIRLINE))
            .border_color(p.subtle_hairline())
            .child(body),
    )
}

/// The slips' two columns, or one when `stacked`: `left` then `right`, and
/// `wide` across both under them.
pub fn columns(
    stacked: bool,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
    wide: Option<AnyElement>,
    theme: &Theme,
) -> Div {
    let sgap = slip_gap(theme);
    let cgap = theme.density.page().card_gap;
    let column = |id: &'static str, items: Vec<AnyElement>| {
        div()
            .debug_selector(move || id.into())
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(sgap))
            .when(!stacked, |el| el.flex_1().flex_basis(px(0.0)))
            .children(items)
    };
    // Stacked, an empty column leaves no gap; side by side it keeps its
    // place (the other stays on its side). With neither, `wide` comes first.
    let any = !left.is_empty() || !right.is_empty();
    let pair = if stacked {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(sgap))
            .when(!left.is_empty(), |el| {
                el.child(column("v3-home-left", left))
            })
            .when(!right.is_empty(), |el| {
                el.child(column("v3-home-right", right))
            })
    } else {
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(cgap))
            .child(column("v3-home-left", left))
            .child(column("v3-home-right", right))
    };
    div()
        .debug_selector(|| "v3-home-slips".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(sgap))
        .when(any, |el| el.child(pair))
        .children(wide)
}
