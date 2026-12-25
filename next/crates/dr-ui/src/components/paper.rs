//! The two papers on the desk (r1204, the entry page's 「纸片一摞」; the
//! project home lays its blocks the same way).
//!
//! - [`sheet`]: the raised white page, the one surface that is written on
//!   (an entry's 正文). The page's elevation, [`sheet_shadow`], is the one
//!   the middle column's paper has always had.
//! - [`slip`]: a slip of paper lying flat on the desk for everything else
//!   (a module that is not prose): a shade darker than the page, a hairline
//!   round it, no shadow, a share narrower than the sheet ([`SLIP_SHARE`]).
//! - [`label`]: a module's name, written on the desk above its paper.
//!
//! Neither tells anything apart by colour: the sheet is the page token,
//! the slip the paper token, as everywhere else.

use gpui::{
    AnyElement, BoxShadow, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, Styled, div, point, prelude::FluentBuilder as _,
    px, relative,
};

use crate::{
    fonts::{Role, weight},
    glass::{self, Ground, GroundScope},
    style::DrStyled as _,
    theme::Theme,
    tokens::{Palette, Rgb, radius, space, surface},
};

/// How much of the sheet's width a slip takes (576 of the prototype's 720
/// px page): the head, the slips and the switches under them are this
/// share of the column, centred; the sheet is all of it.
pub const SLIP_SHARE: f32 = 0.8;

/// The sheet's padding round what is written on it: none at the sides (the
/// editor's own gutter, 40 px, is the text's margin there), 32 px above and
/// under it. 2026-12-06, the author: 「内部和文字的Padding也很大。减少内部的
/// Padding」; it was 40 at the sides and the top and 44 under, the text
/// 104 px in from the sheet's edges.
pub const SHEET_PAD_X: f32 = 0.0;
pub const SHEET_PAD_TOP: f32 = 32.0;
pub const SHEET_PAD_BOTTOM: f32 = 32.0;

/// A slip's padding (16 px above and under, 18 px at the sides) and the gap
/// between what it holds.
pub const SLIP_PAD_X: f32 = 18.0;
pub const SLIP_PAD_Y: f32 = 16.0;
pub const SLIP_GAP: f32 = 12.0;

/// From a module's name down to its paper.
pub const LABEL_GAP: f32 = 7.0;

/// Between one module and the next, down the desk.
pub const STACK_GAP: f32 = 18.0;

/// The room a column leaves at each side of its sheet for the sheet's
/// shadow. GPUI clips a scrolling element on both axes, so a sheet as wide
/// as its scrolling column has its fall cut off in hard edges at the sides;
/// 32 px out (about 2.3 times the fall's 14 px blur) the fall is below 1 %
/// even in the dark palette.
pub const SHEET_REACH: f32 = 32.0;

/// A phone's page is one paper from edge to edge (the phone prototype's
/// `.doc`): the text and the slips on it stand this far in from the
/// window's sides, and there is no sheet of its own under the text.
pub const PHONE_INSET: f32 = 26.0;
/// A slip's side padding there, and from a module's name down to it.
pub const PHONE_SLIP_PAD_X: f32 = 16.0;

/// The raised page's elevation (`--page-elevation`): a one-pixel edge and
/// a soft fall under it.
pub fn sheet_shadow(p: &Palette) -> Vec<BoxShadow> {
    let (edge, fall) = p.page_shadow;
    vec![
        BoxShadow {
            color: p.shadow_ink.alpha(edge),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(1.0),
            inset: false,
        },
        BoxShadow {
            color: p.shadow_ink.alpha(fall),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(14.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// The raised white page `child` is written on, the whole column wide:
/// glass inside it rims against the page. On a phone the page itself is
/// that paper, and this adds nothing to it.
pub fn sheet(id: impl Into<ElementId>, theme: &Theme, child: impl IntoElement) -> GroundScope {
    let p = theme.palette;
    if theme.touch() {
        return glass::surface(
            Ground::flat(p.page),
            div().id(id.into()).w_full().min_w_0().child(child),
        );
    }
    glass::surface(
        Ground::flat(p.page),
        div()
            .id(id.into())
            .w_full()
            .min_w_0()
            .bg(p.page.solid())
            .rounded(px(surface::PAGE_RADIUS))
            .shadow(sheet_shadow(p))
            .pt(px(SHEET_PAD_TOP))
            .pb(px(SHEET_PAD_BOTTOM))
            .px(px(SHEET_PAD_X))
            .child(child),
    )
}

/// A slip lying flat on the desk, holding `child`: the paper token, a
/// hairline round it, no shadow. It fills what it is put in; [`narrow`]
/// gives it the slip's share of the column.
pub fn slip(id: impl Into<ElementId>, theme: &Theme, child: impl IntoElement) -> GroundScope {
    let p = theme.palette;
    glass::surface(
        Ground::flat(p.paper),
        slip_box(id, p)
            .px(px(if theme.touch() {
                PHONE_SLIP_PAD_X
            } else {
                SLIP_PAD_X
            }))
            .py(px(SLIP_PAD_Y))
            .child(child),
    )
}

/// A slip's paper with nothing in it and no padding: the paper token, the
/// hairline round it, the small corner.
pub fn slip_box(id: impl Into<ElementId>, p: &Palette) -> Stateful<Div> {
    div()
        .id(id.into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(SLIP_GAP))
        .bg(p.paper.solid())
        .border(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .rounded(px(surface::PAGE_RADIUS))
}

/// Paints `ground` as a solid flat background and declares it as the active
/// [`Ground`] for nested glass and sand controls in one step.
pub fn flat_surface<E: Styled + IntoElement>(ground: Rgb, el: E) -> GroundScope {
    glass::surface(Ground::flat(ground), el.bg(ground.solid()))
}

/// A flat paper-slip card with optional bold structure heading and trailing
/// control, wrapped in `glass::surface(Ground::flat(p.paper), ...)`. On a
/// phone a control the heading leaves no room for stands under it.
pub fn slip_card(
    id: impl Into<ElementId>,
    selector: Option<&'static str>,
    theme: &Theme,
    title: Option<SharedString>,
    trailing: Option<AnyElement>,
    body: impl IntoIterator<Item = AnyElement>,
) -> GroundScope {
    let (p, s) = (theme.palette, theme.scale);
    let pad = if theme.density == crate::tokens::Density::Dense {
        space::S5
    } else {
        space::S6
    };
    let mut card = div()
        .id(id.into())
        .when_some(selector, |el, sel| el.debug_selector(move || sel.into()))
        .w_full()
        .min_w_0()
        .p(px(pad))
        .rounded(px(radius::SM))
        .border(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .flex()
        .flex_col()
        .gap(px(space::S4));
    if title.is_some() || trailing.is_some() {
        let mut head = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .when(theme.touch(), |el| el.flex_wrap())
            .gap(px(space::S3));
        if let Some(t) = title {
            head = head.child(
                div()
                    .min_w_0()
                    .when(!theme.touch(), |el| el.truncate())
                    .font_role(Role::Structure)
                    .weight(weight::BOLD)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(t),
            );
        }
        if let Some(right) = trailing {
            head = head.child(div().flex_shrink_0().child(right));
        }
        card = card.child(head);
    }
    card = card.children(body);
    flat_surface(p.paper, card)
}

/// `el` at the slip's share of the column, centred in it.
pub fn narrow<E: Styled>(el: E) -> E {
    el.w(relative(SLIP_SHARE)).mx_auto()
}

/// `el` as wide as what is not the sheet is on `theme`'s page: [`narrow`],
/// or on a phone over the text ([`PHONE_INSET`]).
pub fn aside<E: Styled>(el: E, theme: &Theme) -> E {
    if theme.touch() {
        el.w_full().px(px(PHONE_INSET))
    } else {
        narrow(el)
    }
}

/// A module's name on the desk above its paper: the structure face, ink 3.
pub fn label(name: impl Into<SharedString>, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .font_role(Role::Structure)
        .type_px(s.secondary, s.secondary + 5.0)
        .text_color(p.ink(3).solid())
        .when(!theme.touch(), |el| el.px(px(2.0)))
        .child(name.into())
}
