//! A module's 一块 on a board card (r1205 B2; the author, 2026-12-05,
//! 「都按推荐」 to the left-column prototype's question 5): the card draws
//! an entry's page shrunk, each module as its 一块, so a module of the
//! author's own is drawn from its own box tree, by the same painter as the
//! page, with three changes:
//!
//! - **only what is filled**: a value with nothing kept, a list with no
//!   item that has one, a box holding no value are left out (fixed words
//!   and marks stay only beside a value);
//! - **smaller** ([`card_theme`]): type one size down, gaps and padding
//!   halved, fixed widths at [`WIDTH_SHARE`];
//! - **on the card's paper**: the outermost box's edge, ground and corner
//!   (and the padding they keep) are not drawn, the card being a slip
//!   already.
//!
//! A picture is drawn at the width of its cell, its own proportions kept, no
//! taller than [`PICTURE_HEIGHT`] ([`picture`]).

use std::path::PathBuf;

use dr_model::custom_module::{Background, Border, BoxDir, Column, Font, TextSize, Width};
use dr_ui::{Theme, tokens::surface};
use gpui::{Div, ObjectFit, ParentElement as _, Styled as _, StyledImage as _, div, img, px};

use crate::plan::{Content, PBox, PEach, PItem, PNode, PText, Plan, TextStyle};

/// The share of a fixed width (a grid's fixed column, a box's widest) a
/// card keeps.
pub const WIDTH_SHARE: f32 = 0.75;
/// The tallest a picture is drawn on a card.
pub const PICTURE_HEIGHT: f32 = 120.0;

/// `plan` as a card draws it, or `None` when nothing in it is filled.
pub fn card_plan(plan: &Plan) -> Option<Plan> {
    let (mut root, any) = filled(&plan.root)?;
    if !any {
        return None;
    }
    smaller(&mut root);
    if let PNode::Box(b) = &mut root
        && (b.border != Border::None || b.bg != Background::None || b.radius > 0.0)
    {
        b.border = Border::None;
        b.bg = Background::None;
        b.radius = 0.0;
        b.pad = 0.0;
    }
    Some(Plan {
        size: plan.size,
        own: plan.own,
        root,
    })
}

/// `theme` with the card's type: each of the look's four sizes one size
/// down (the prototype's 13/18, 12/17, 11/16 and 10.5/16 on the smallest
/// interface size, where the page has 16, 14, 13 and 12), growing with the
/// interface's text size as the page's do.
pub fn card_theme(theme: Theme) -> Theme {
    let mut t = theme;
    let s = &mut t.scale;
    s.heading -= 3.0;
    s.body -= 2.0;
    s.line_body -= 3.0;
    s.secondary -= 2.0;
    s.caption -= 1.5;
    t
}

/// A picture on a card: as wide as its cell, no wider than
/// [`PICTURE_HEIGHT`] at its own proportions (`ratio`, width over height)
/// allows, its height following its width.
pub fn picture(path: PathBuf, ratio: f32, theme: &Theme) -> Div {
    let ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    div()
        .flex_none()
        .w_full()
        .max_w(px(PICTURE_HEIGHT * ratio))
        .aspect_ratio(ratio)
        .rounded(px(1.0))
        .overflow_hidden()
        .border(px(surface::HAIRLINE))
        .border_color(theme.palette.hairline())
        .child(img(path).size_full().object_fit(ObjectFit::Cover))
}

/// Whether a value shows something kept.
fn is_filled(content: &Content) -> bool {
    match content {
        Content::Words(s) => !s.trim().is_empty(),
        Content::Missing => false,
        Content::Count(n) => *n > 0,
        Content::Choices(c) => !c.is_empty(),
        Content::Entries(e) => !e.is_empty(),
        // No dot filled in is a number nobody wrote.
        Content::Dots { filled, .. } => *filled > 0,
        // A switch nobody touched reads as off, the same as one turned off
        // ([`crate::plan::content`]), so only an on one goes on the card.
        // A fields module's own switch is not read through a plan and does
        // show an explicit off.
        Content::Toggle(on) => *on,
        Content::Mark(_) | Content::Image(_) => true,
    }
}

/// `n` with only what is filled, and whether it holds a value; `None`:
/// leave it out.
fn filled(n: &PNode) -> Option<(PNode, bool)> {
    match n {
        PNode::Value(v) => is_filled(&v.content).then(|| (n.clone(), true)),
        PNode::Text(_) | PNode::Mark(_) => Some((n.clone(), false)),
        PNode::Box(b) => filled_box(b).map(|(b, any)| (PNode::Box(b), any)),
        PNode::Each(e) => filled_each(e).map(|e| (PNode::Each(e), true)),
    }
}

fn filled_box(b: &PBox) -> Option<(PBox, bool)> {
    let mut kids = Vec::with_capacity(b.kids.len());
    let mut any = false;
    for kid in &b.kids {
        match filled(kid) {
            Some((kid, has)) => {
                any |= has;
                kids.push(kid);
            }
            // A grid keeps its cells where they are: one left out is an
            // empty cell.
            None if b.dir == BoxDir::Grid => kids.push(PNode::Text(PText {
                node: Vec::new(),
                text: String::new(),
                style: match kid {
                    PNode::Value(v) => v.style,
                    _ => TextStyle {
                        font: Font::Sans,
                        size: TextSize::Note,
                        ink: 4,
                    },
                },
                width: Width::Auto,
            })),
            None => {}
        }
    }
    if !any {
        return None;
    }
    // Words and marks stand beside a value; with every value gone they go.
    Some((PBox { kids, ..b.clone() }, true))
}

fn filled_each(e: &PEach) -> Option<PEach> {
    let items: Vec<_> = e
        .items
        .iter()
        .filter_map(|item| {
            let (body, any) = filled_box(&item.body)?;
            any.then(|| PItem {
                id: item.id.clone(),
                body,
            })
        })
        .collect();
    (!items.is_empty()).then(|| PEach { items, ..e.clone() })
}

/// Gaps and padding halved, fixed widths at [`WIDTH_SHARE`].
fn smaller(n: &mut PNode) {
    match n {
        PNode::Box(b) => smaller_box(b),
        PNode::Each(e) => {
            e.gap /= 2.0;
            for item in &mut e.items {
                smaller_box(&mut item.body);
            }
        }
        PNode::Value(_) | PNode::Text(_) | PNode::Mark(_) => {}
    }
}

fn smaller_box(b: &mut PBox) {
    b.gap /= 2.0;
    b.pad /= 2.0;
    b.max = b.max.map(|m| m * WIDTH_SHARE);
    for col in &mut b.cols {
        if let Column::Fixed(w) = col {
            *w = (f32::from(*w) * WIDTH_SHARE).round() as u16;
        }
    }
    for kid in &mut b.kids {
        smaller(kid);
    }
}
