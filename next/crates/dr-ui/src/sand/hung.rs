//! The mark under an attached entry's name (r1206).
//!
//! 2026-12-06 作者定：「层级砂笔框改为只有一种吧。挂着的不加细点了，左边也不要
//! 细点线。改为名称自己下面加一点标记代表是挂着的。」 Of the r1206 prototype's
//! three marks the supervisor took 乙 (Q3 第 1 题, as recommended while the
//! author slept): one short dry stroke under the name's first character,
//! 14 × 3 at the standard text size, in the frames' ink. It is cut from the
//! long underline (`ul.png`, 720 × 26): its first and last 45px, rows 4–21
//! where the ink is, put side by side, so both ends are as the brush left
//! them.
//!
//! Every attached name in the left column draws it through [`hung_mark`]:
//! a row's (`SandCell::hung`) and a name tile's. To try another mark, change
//! this file alone.

use gpui::{
    App, Bounds, ContentMask, Div, Hsla, ParentElement, Pixels, Styled, Window, canvas, div, point,
    px, size,
};

use super::{SandMask, paint_mask};
use crate::theme::Theme;

/// The stroke's size at the standard text size (16px body); it grows and
/// shrinks with the interface text.
pub const WIDTH: f32 = 14.0;
pub const HEIGHT: f32 = 3.0;

/// The mark under a name: laid out of the flow at the name box's bottom
/// left, just below its last line, so it takes no room (a row or a tile is
/// as tall with it as without). Put it in the name's box, which must be
/// `relative` and not clip (`truncate` clips: the mark goes beside the
/// truncated text, in a box round it).
pub fn hung_mark(window: &mut Window, cx: &mut App) -> Div {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let k = theme.scale.body / 16.0;
    let (w, h) = (WIDTH * k, HEIGHT * k);
    // The frames' ink: ink 3 as sand on the desk.
    let color = p.sand_on(p.ink(3), p.desk).alpha(1.0);
    div()
        .absolute()
        .left_0()
        .bottom(px(-h))
        .w(px(w))
        .h(px(h))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| paint_short_stroke(bounds, color, window, cx),
            )
            .size_full(),
        )
}

/// Paints the short stroke into `bounds`: the long underline's two ends,
/// each scaled into half of it.
pub fn paint_short_stroke(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &App) {
    // `ul.png`: 720 × 26, the ink in rows 4–21.
    const LONG: f32 = 720.0;
    const TALL: f32 = 26.0;
    const END: f32 = 45.0;
    const INK_TOP: f32 = 4.0;
    const INK: f32 = 18.0;
    let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let half = w / 2.0;
    let (sx, sy) = (half / END, h / INK);
    let whole = size(px(LONG * sx), px(TALL * sy));
    let top = y - INK_TOP * sy;
    // The left end, then the right end, each clipped to its half.
    for (from, at) in [(x, x), (x + half, x + w - LONG * sx)] {
        let clip = Bounds::new(point(px(from), px(y)), size(px(half), px(h)));
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            paint_mask(
                SandMask::Ul,
                Bounds::new(point(px(at), px(top)), whole),
                color,
                window,
                cx,
            );
        });
    }
}
