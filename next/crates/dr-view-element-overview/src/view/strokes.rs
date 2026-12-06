//! The islands' lines stroked straight into triangles (r1206 P).
//!
//! Every frame the islands pan or zoom, each visible 「正文同段」 pair and
//! relation arc is drawn again as a stroked quadratic curve. Handed to
//! `PathBuilder::stroke`, each went through lyon's general stroker (any
//! path, joins, caps) and GPUI's triangle-by-triangle `build_path`: 2–6 ms
//! a frame on a heavy book. These lines are always one gentle quadratic
//! with butt ends, so [`Strokes`] cuts each into as many straight pieces as
//! lyon's default tolerance (0.1 px) asks for and lays two triangles along
//! each piece, their sides offset half the width along the curve's own
//! normal. The pixels are lyon's to within that tolerance.

use gpui::{Bounds, Path, PathVertex, Pixels, Point, point, px};

/// How far a straight piece may stray from the curve, in pixels: lyon's
/// `StrokeOptions::DEFAULT_TOLERANCE`, which the lines were drawn with.
const TOLERANCE: f32 = 0.1;

/// Most straight pieces one curve is cut into.
const MOST_PIECES: usize = 64;

/// Stroked quadratic curves of one width, gathered into one [`Path`].
pub(super) struct Strokes {
    half: f32,
    vertices: Vec<PathVertex<Pixels>>,
    min: (f32, f32),
    max: (f32, f32),
}

impl Strokes {
    /// Strokes `width` wide, with room for curves of `pieces` straight pieces in all
    /// ([`pieces`]), so that gathering them never grows the vertices
    /// (r1206 P2: a heavy book's lines grew theirs by copying a few
    /// megabytes a frame).
    pub(super) fn with_room(width: Pixels, pieces: usize) -> Self {
        Self {
            half: f32::from(width) / 2.0,
            vertices: Vec::with_capacity(pieces * 6),
            min: (f32::INFINITY, f32::INFINITY),
            max: (f32::NEG_INFINITY, f32::NEG_INFINITY),
        }
    }

    /// Adds the quadratic curve from `from` to `to` bent towards `ctrl`
    /// (`PathBuilder::move_to(from)` then `curve_to(to, ctrl)`).
    pub(super) fn curve(&mut self, from: Point<Pixels>, ctrl: Point<Pixels>, to: Point<Pixels>) {
        let (x0, y0) = (f32::from(from.x), f32::from(from.y));
        let (cx, cy) = (f32::from(ctrl.x), f32::from(ctrl.y));
        let (x2, y2) = (f32::from(to.x), f32::from(to.y));
        let pieces = pieces(from, ctrl, to);
        if pieces == 0 {
            return;
        }
        // r1206 P2: room for the curve's triangles at once, and its bounds
        // from the sides of each cut (the triangles' corners are exactly
        // those) rather than corner by corner.
        self.vertices.reserve(pieces * 6);
        let (mut min, mut max) = (self.min, self.max);
        let mut last = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for i in 0..=pieces {
            let t = i as f32 / pieces as f32;
            let u = 1.0 - t;
            let x = u * u * x0 + 2.0 * u * t * cx + t * t * x2;
            let y = u * u * y0 + 2.0 * u * t * cy + t * t * y2;
            let (mut tx, mut ty) = (
                2.0 * (u * (cx - x0) + t * (x2 - cx)),
                2.0 * (u * (cy - y0) + t * (y2 - cy)),
            );
            let mut length = tx.hypot(ty);
            if length <= f32::EPSILON {
                (tx, ty, length) = (x2 - x0, y2 - y0, (x2 - x0).hypot(y2 - y0));
            }
            let (nx, ny) = (-ty / length * self.half, tx / length * self.half);
            let (lx, ly, rx, ry) = (x + nx, y + ny, x - nx, y - ny);
            min = (min.0.min(lx).min(rx), min.1.min(ly).min(ry));
            max = (max.0.max(lx).max(rx), max.1.max(ly).max(ry));
            if i > 0 {
                let (llx, lly, lrx, lry) = last;
                self.vertices.extend_from_slice(&[
                    vertex(llx, lly),
                    vertex(lrx, lry),
                    vertex(lx, ly),
                    vertex(lrx, lry),
                    vertex(rx, ry),
                    vertex(lx, ly),
                ]);
            }
            last = (lx, ly, rx, ry);
        }
        (self.min, self.max) = (min, max);
    }

    /// The path to paint, or `None` when there is nothing to draw.
    pub(super) fn into_path(self) -> Option<Path<Pixels>> {
        let first = self.vertices.first()?.xy_position;
        let mut path = Path::new(first);
        path.bounds = Bounds::from_corners(
            point(px(self.min.0), px(self.min.1)),
            point(px(self.max.0), px(self.max.1)),
        );
        path.vertices = self.vertices;
        Some(path)
    }
}

/// How many straight pieces [`Strokes::curve`] cuts the curve from `from`
/// to `to` bent towards `ctrl` into: none for a curve of no length.
pub(super) fn pieces(from: Point<Pixels>, ctrl: Point<Pixels>, to: Point<Pixels>) -> usize {
    let (x0, y0) = (f32::from(from.x), f32::from(from.y));
    let (cx, cy) = (f32::from(ctrl.x), f32::from(ctrl.y));
    let (x2, y2) = (f32::from(to.x), f32::from(to.y));
    let chord = (x2 - x0).hypot(y2 - y0);
    if chord <= f32::EPSILON && (cx - x0).hypot(cy - y0) <= f32::EPSILON {
        return 0;
    }
    // A piece of parameter length h strays at most h²·|B''|/8 from the
    // curve, and B'' = 2·(from − 2·ctrl + to).
    let bend = (x0 - 2.0 * cx + x2).hypot(y0 - 2.0 * cy + y2);
    ((bend / (4.0 * TOLERANCE)).sqrt().ceil() as usize).clamp(1, MOST_PIECES)
}

/// One corner of a stroke's triangle: solid, as `PathBuilder::build_path`
/// marks a stroke's triangles.
#[inline]
fn vertex(x: f32, y: f32) -> PathVertex<Pixels> {
    PathVertex {
        xy_position: point(px(x), px(y)),
        st_position: point(0.0, 1.0),
        content_mask: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use gpui::PathBuilder;

    use super::*;

    fn lyon(width: f32, from: (f32, f32), ctrl: (f32, f32), to: (f32, f32)) -> Path<Pixels> {
        let mut builder = PathBuilder::stroke(px(width));
        builder.move_to(point(px(from.0), px(from.1)));
        builder.curve_to(point(px(to.0), px(to.1)), point(px(ctrl.0), px(ctrl.1)));
        builder.build().expect("lyon strokes the curve")
    }

    fn ours(width: f32, from: (f32, f32), ctrl: (f32, f32), to: (f32, f32)) -> Path<Pixels> {
        let mut strokes = Strokes::with_room(px(width), 0);
        strokes.curve(
            point(px(from.0), px(from.1)),
            point(px(ctrl.0), px(ctrl.1)),
            point(px(to.0), px(to.1)),
        );
        strokes.into_path().expect("the curve draws")
    }

    /// The doubled area the triangles cover (they do not overlap on these
    /// gentle curves, and lyon's do not either).
    fn area(path: &Path<Pixels>) -> f32 {
        path.vertices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2]
                    .map(|i| (f32::from(t[i].xy_position.x), f32::from(t[i].xy_position.y)));
                ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs()
            })
            .sum()
    }

    #[test]
    fn a_curve_covers_what_lyon_strokes() {
        // The islands' lines: the chord's midpoint pushed aside by 0.08 of
        // its length, 1.2 to 3.2 px wide, from a few pixels to a screen.
        for (width, from, to) in [
            (1.5, (10.0, 20.0), (610.0, 420.0)),
            (3.2, (300.0, 40.0), (20.0, 900.0)),
            (1.2, (5.0, 5.0), (25.0, 9.0)),
            (2.2, (0.0, 0.0), (1600.0, 0.0)),
        ] {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let ctrl = (
                (from.0 + to.0) * 0.5 - dy * 0.08,
                (from.1 + to.1) * 0.5 + dx * 0.08,
            );
            let theirs = lyon(width, from, ctrl, to);
            let mine = ours(width, from, ctrl, to);
            assert_eq!(mine.vertices.len() % 3, 0);
            for (a, b) in [
                (mine.bounds.origin.x, theirs.bounds.origin.x),
                (mine.bounds.origin.y, theirs.bounds.origin.y),
                (mine.bounds.size.width, theirs.bounds.size.width),
                (mine.bounds.size.height, theirs.bounds.size.height),
            ] {
                assert!(
                    (f32::from(a) - f32::from(b)).abs() <= 2.0 * TOLERANCE,
                    "bounds {:?} against lyon's {:?}",
                    mine.bounds,
                    theirs.bounds
                );
            }
            let (a, b) = (area(&mine), area(&theirs));
            assert!(
                (a - b).abs() <= 0.01 * b,
                "covers {a} against lyon's {b} ({width} px, {from:?} to {to:?})"
            );
        }
    }

    /// The curve as r1206 P cut it, corner by corner (r1206 P2 kept its
    /// arithmetic and only changed how the corners are stored).
    fn as_p_cut_it(
        width: f32,
        from: (f32, f32),
        ctrl: (f32, f32),
        to: (f32, f32),
    ) -> Vec<(f32, f32)> {
        let half = width / 2.0;
        let ((x0, y0), (cx, cy), (x2, y2)) = (from, ctrl, to);
        let chord = (x2 - x0).hypot(y2 - y0);
        if chord <= f32::EPSILON && (cx - x0).hypot(cy - y0) <= f32::EPSILON {
            return Vec::new();
        }
        let bend = (x0 - 2.0 * cx + x2).hypot(y0 - 2.0 * cy + y2);
        let pieces = ((bend / (4.0 * TOLERANCE)).sqrt().ceil() as usize).clamp(1, MOST_PIECES);
        let mut out = Vec::new();
        let mut last: Option<((f32, f32), (f32, f32))> = None;
        for i in 0..=pieces {
            let t = i as f32 / pieces as f32;
            let u = 1.0 - t;
            let x = u * u * x0 + 2.0 * u * t * cx + t * t * x2;
            let y = u * u * y0 + 2.0 * u * t * cy + t * t * y2;
            let (mut tx, mut ty) = (
                2.0 * (u * (cx - x0) + t * (x2 - cx)),
                2.0 * (u * (cy - y0) + t * (y2 - cy)),
            );
            let mut length = tx.hypot(ty);
            if length <= f32::EPSILON {
                (tx, ty, length) = (x2 - x0, y2 - y0, chord);
            }
            let (nx, ny) = (-ty / length * half, tx / length * half);
            let (left, right) = ((x + nx, y + ny), (x - nx, y - ny));
            if let Some((last_left, last_right)) = last {
                out.extend([last_left, last_right, left, last_right, right, left]);
            }
            last = Some((left, right));
        }
        out
    }

    #[test]
    fn the_corners_are_bit_for_bit_those_r1206_p_cut() {
        // Many curves into one stroke, as the islands gather them: every
        // corner and the bounds exactly as before (no pixel moves).
        let mut seed = 0x2545_f491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 40_000) as f32 / 10.0 - 800.0
        };
        for width in [1.2, 1.5, 2.2, 3.2] {
            let mut strokes = Strokes::with_room(px(width), 0);
            let mut expected = Vec::new();
            for n in 0..200 {
                let from = (next(), next());
                let to = if n % 17 == 0 { from } else { (next(), next()) };
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let ctrl = if n % 23 == 0 {
                    (next(), next())
                } else {
                    (
                        (from.0 + to.0) * 0.5 - dy * 0.08,
                        (from.1 + to.1) * 0.5 + dx * 0.08,
                    )
                };
                strokes.curve(
                    point(px(from.0), px(from.1)),
                    point(px(ctrl.0), px(ctrl.1)),
                    point(px(to.0), px(to.1)),
                );
                expected.extend(as_p_cut_it(width, from, ctrl, to));
            }
            let path = strokes.into_path().expect("the curves draw");
            let corners: Vec<(u32, u32)> = path
                .vertices
                .iter()
                .map(|v| {
                    (
                        f32::from(v.xy_position.x).to_bits(),
                        f32::from(v.xy_position.y).to_bits(),
                    )
                })
                .collect();
            let wanted: Vec<(u32, u32)> = expected
                .iter()
                .map(|(x, y)| (x.to_bits(), y.to_bits()))
                .collect();
            assert_eq!(corners, wanted);
            assert!(
                path.vertices
                    .iter()
                    .all(|v| v.st_position == point(0.0, 1.0))
            );
            let (min_x, min_y, max_x, max_y) = expected.iter().fold(
                (
                    f32::INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                ),
                |(a, b, c, d), (x, y)| (a.min(*x), b.min(*y), c.max(*x), d.max(*y)),
            );
            assert_eq!(
                path.bounds,
                Bounds::from_corners(point(px(min_x), px(min_y)), point(px(max_x), px(max_y)))
            );
        }
    }

    #[test]
    fn room_for_the_pieces_is_room_enough() {
        let curves = [
            ((0.0, 0.0), (300.0, -40.0), (600.0, 0.0)),
            ((10.0, 900.0), (20.0, 450.0), (30.0, 0.0)),
            ((5.0, 5.0), (5.0, 5.0), (5.0, 5.0)),
        ];
        let at = |(x, y): (f32, f32)| point(px(x), px(y));
        let room: usize = curves
            .iter()
            .map(|(a, c, b)| pieces(at(*a), at(*c), at(*b)))
            .sum();
        let mut strokes = Strokes::with_room(px(1.5), room);
        let capacity = strokes.vertices.capacity();
        for (a, c, b) in curves {
            strokes.curve(at(a), at(c), at(b));
        }
        assert_eq!(strokes.vertices.len(), room * 6);
        assert_eq!(
            strokes.vertices.capacity(),
            capacity,
            "the vertices never grew"
        );
    }

    #[test]
    fn a_curve_of_no_length_draws_nothing() {
        let mut strokes = Strokes::with_room(px(1.5), 0);
        let at = point(px(40.0), px(40.0));
        strokes.curve(at, at, at);
        assert!(strokes.into_path().is_none());
    }
}
