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
    pub(super) fn new(width: Pixels) -> Self {
        Self {
            half: f32::from(width) / 2.0,
            vertices: Vec::new(),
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
        let chord = (x2 - x0).hypot(y2 - y0);
        if chord <= f32::EPSILON && (cx - x0).hypot(cy - y0) <= f32::EPSILON {
            return;
        }
        // A piece of parameter length h strays at most h²·|B''|/8 from the
        // curve, and B'' = 2·(from − 2·ctrl + to).
        let bend = (x0 - 2.0 * cx + x2).hypot(y0 - 2.0 * cy + y2);
        let pieces = ((bend / (4.0 * TOLERANCE)).sqrt().ceil() as usize).clamp(1, MOST_PIECES);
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
            let (nx, ny) = (-ty / length * self.half, tx / length * self.half);
            let (left, right) = ((x + nx, y + ny), (x - nx, y - ny));
            if let Some((last_left, last_right)) = last {
                self.triangle(last_left, last_right, left);
                self.triangle(last_right, right, left);
            }
            last = Some((left, right));
        }
    }

    fn triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
        for (x, y) in [a, b, c] {
            self.min = (self.min.0.min(x), self.min.1.min(y));
            self.max = (self.max.0.max(x), self.max.1.max(y));
            self.vertices.push(PathVertex {
                xy_position: point(px(x), px(y)),
                // Solid, as `PathBuilder::build_path` marks a stroke's
                // triangles.
                st_position: point(0.0, 1.0),
                content_mask: Default::default(),
            });
        }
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
        let mut strokes = Strokes::new(px(width));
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

    #[test]
    fn a_curve_of_no_length_draws_nothing() {
        let mut strokes = Strokes::new(px(1.5));
        let at = point(px(40.0), px(40.0));
        strokes.curve(at, at, at);
        assert!(strokes.into_path().is_none());
    }
}
