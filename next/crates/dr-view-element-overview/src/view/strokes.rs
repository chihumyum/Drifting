//! The islands' lines as outlines to fill (r1206 P).
//!
//! Every frame the islands pan or zoom, each visible 「正文同段」 pair and
//! relation arc is drawn again as a stroked quadratic curve. GPUI fills a
//! path from the curves of its outline, and works that outline out for
//! `PathBuilder::stroke` with a general stroker (any path, joins, caps),
//! which GPUI itself measured two to eight times slower than a fill of the
//! same shape (zed#66809). These lines are always one gentle quadratic with
//! butt ends, whose two sides are, within a hundredth of a pixel or so,
//! quadratics too: [`stroked`] writes them down and fills between them.
//!
//! Each line is a path of its own: a fill covers a pixel once however many
//! of the path's lines cross there, and where a bundle of lines crosses, the
//! lines add up.
//!
//! GPUI sorts every path it paints into a grid of cells laid over all of the
//! path, in sight or not. A line that runs far out of the canvas, as most do
//! once zoomed in, is cut to its part in sight first.

use gpui::{Bounds, FillOptions, FillRule, Path, PathBuilder, PathStyle, Pixels, Point, point, px};

/// The most a piece of the curve may turn, in radians, before its sides
/// stop being quadratics for our purposes: at 0.5 a side of the widest line
/// (3.2 px) is still within a hundredth of a pixel of where it belongs.
const MOST_TURN: f32 = 0.5;

/// Most pieces one curve is cut into.
const MOST_PIECES: usize = 8;

/// A quadratic curve: its start, its control point and its end.
type Quadratic = [(f32, f32); 3];

/// The part within `view` of the quadratic curve from `from` to `to` bent
/// towards `ctrl` (`PathBuilder::move_to(from)` then `curve_to(to, ctrl)`),
/// stroked `width` wide with butt ends. `None` when nothing of it is in
/// `view`, and for a curve of no length.
pub(super) fn stroked(
    width: Pixels,
    from: Point<Pixels>,
    ctrl: Point<Pixels>,
    to: Point<Pixels>,
    view: Bounds<Pixels>,
) -> Option<Path> {
    let curve = [from, ctrl, to].map(|p| (f32::from(p.x), f32::from(p.y)));
    let half = f32::from(width) / 2.0;
    // Far enough out that no end made by the cut shows.
    let curve = within(&curve, view.dilate(px(half + 1.0)))?;
    let pieces = pieces(&curve)?;
    let at = |(x, y): (f32, f32)| point(px(x), px(y));
    let mut outline = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }));
    for i in 0..pieces {
        let [start, ctrl, end] = side(&piece(&curve, i, pieces), half);
        if i == 0 {
            outline.move_to(at(start));
        }
        outline.curve_to(at(end), at(ctrl));
    }
    for i in (0..pieces).rev() {
        let [start, ctrl, end] = side(&piece(&curve, i, pieces), -half);
        if i + 1 == pieces {
            outline.line_to(at(end));
        }
        outline.curve_to(at(start), at(ctrl));
    }
    outline.close();
    outline.build().ok()
}

fn direction(from: (f32, f32), to: (f32, f32)) -> Option<(f32, f32)> {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let length = x.hypot(y);
    (length > f32::EPSILON).then(|| (x / length, y / length))
}

/// The curve's directions at its two ends; `None` when it has no length.
fn ends([from, ctrl, to]: &Quadratic) -> Option<((f32, f32), (f32, f32))> {
    let chord = direction(*from, *to);
    let first = direction(*from, *ctrl).or(chord)?;
    let last = direction(*ctrl, *to).or(chord)?;
    Some((first, last))
}

/// How many pieces the curve is cut into, none of which turns by more than
/// about [`MOST_TURN`]; `None` for a curve of no length.
fn pieces(curve: &Quadratic) -> Option<usize> {
    let (a, b) = ends(curve)?;
    let turn = (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1).abs();
    Some(((turn / MOST_TURN).ceil() as usize).clamp(1, MOST_PIECES))
}

/// Piece `i` of the curve cut into `pieces` of equal parameter length.
fn piece(curve: &Quadratic, i: usize, pieces: usize) -> Quadratic {
    if pieces == 1 {
        return *curve;
    }
    part(
        curve,
        i as f32 / pieces as f32,
        (i + 1) as f32 / pieces as f32,
    )
}

/// The curve from the first point of it in `view` to the last; `None` when
/// it is never in `view`.
fn within(curve: &Quadratic, view: Bounds<Pixels>) -> Option<Quadratic> {
    let [from, ctrl, to] = *curve;
    let (left, right) = (f32::from(view.left()), f32::from(view.right()));
    let (top, bottom) = (f32::from(view.top()), f32::from(view.bottom()));
    let xs = [from.0, ctrl.0, to.0];
    let ys = [from.1, ctrl.1, to.1];
    let least = |v: [f32; 3]| v[0].min(v[1]).min(v[2]);
    let most = |v: [f32; 3]| v[0].max(v[1]).max(v[2]);
    let (x0, x1, y0, y1) = (least(xs), most(xs), least(ys), most(ys));
    if x1 < left || x0 > right || y1 < top || y0 > bottom {
        return None;
    }
    if x0 >= left && x1 <= right && y0 >= top && y1 <= bottom {
        return Some(*curve);
    }
    // Between two neighbouring crossings of the view's four edges the curve
    // is either all in it or all out.
    let mut cuts = [1.0; 10];
    cuts[0] = 0.0;
    let mut n = 1;
    for (v, edge) in [(xs, left), (xs, right), (ys, top), (ys, bottom)] {
        for t in crossings(v, edge).into_iter().flatten() {
            cuts[n] = t;
            n += 1;
        }
    }
    let cuts = &mut cuts[..=n];
    cuts.sort_unstable_by(f32::total_cmp);
    let mut seen: Option<(f32, f32)> = None;
    for ends in cuts.windows(2) {
        let (x, y) = along(curve, (ends[0] + ends[1]) * 0.5);
        if x >= left && x <= right && y >= top && y <= bottom {
            seen = Some((seen.map_or(ends[0], |s| s.0), ends[1]));
        }
    }
    seen.map(|(s, t)| part(curve, s, t))
}

/// Where between its ends one coordinate of the curve is at `edge`.
fn crossings([from, ctrl, to]: [f32; 3], edge: f32) -> [Option<f32>; 2] {
    // at² + bt + c = 0
    let (a, b, c) = (from - 2.0 * ctrl + to, 2.0 * (ctrl - from), from - edge);
    let square = b * b - 4.0 * a * c;
    if square < 0.0 {
        return [None, None];
    }
    // The root whose terms add up, and the other from their product: a line
    // is nearly straight, and `a` next to nothing.
    let q = -0.5 * (b + square.sqrt().copysign(b));
    [q / a, c / q].map(|t| (t > 0.0 && t < 1.0).then_some(t))
}

fn along([from, ctrl, to]: &Quadratic, t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    (
        u * u * from.0 + 2.0 * u * t * ctrl.0 + t * t * to.0,
        u * u * from.1 + 2.0 * u * t * ctrl.1 + t * t * to.1,
    )
}

/// The curve between two of its parameters.
fn part(curve: &Quadratic, s: f32, t: f32) -> Quadratic {
    let blossom = |s: f32, t: f32| {
        let (a, b, c) = ((1.0 - s) * (1.0 - t), (1.0 - s) * t + s * (1.0 - t), s * t);
        let [p, q, r] = curve;
        (a * p.0 + b * q.0 + c * r.0, a * p.1 + b * q.1 + c * r.1)
    };
    [blossom(s, s), blossom(s, t), blossom(t, t)]
}

/// The curve moved `by` along its own normal: the ends exactly, and the
/// control point to where the moved ends' tangents meet.
fn side(curve: &Quadratic, by: f32) -> Quadratic {
    let Some((a, b)) = ends(curve) else {
        return *curve;
    };
    let (n0, n1) = ((-a.1, a.0), (-b.1, b.0));
    let reach = by / (1.0 + n0.0 * n1.0 + n0.1 * n1.1).max(f32::EPSILON);
    let [from, ctrl, to] = curve;
    [
        (from.0 + n0.0 * by, from.1 + n0.1 * by),
        (
            ctrl.0 + (n0.0 + n1.0) * reach,
            ctrl.1 + (n0.1 + n1.1) * reach,
        ),
        (to.0 + n1.0 * by, to.1 + n1.1 * by),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(curve: &Quadratic, n: usize) -> Vec<(f32, f32)> {
        (0..=n).map(|i| along(curve, i as f32 / n as f32)).collect()
    }

    /// How far `p` is from the line through `line`'s points.
    fn away(p: (f32, f32), line: &[(f32, f32)]) -> f32 {
        line.windows(2)
            .map(|w| {
                let (a, b) = (w[0], w[1]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let square = dx * dx + dy * dy;
                let t = if square > 0.0 {
                    (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / square).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
            })
            .fold(f32::INFINITY, f32::min)
    }

    fn bent(from: (f32, f32), to: (f32, f32), bend: f32) -> Quadratic {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let ctrl = (
            (from.0 + to.0) * 0.5 - dy * bend,
            (from.1 + to.1) * 0.5 + dx * bend,
        );
        [from, ctrl, to]
    }

    #[test]
    fn both_sides_keep_half_the_width_from_the_line() {
        // The islands' lines: the chord's midpoint pushed aside by 0.08 of
        // its length (「正文同段」) or more (several relations between two
        // entries), 1.2 to 3.2 px wide, from a few pixels to a screen.
        for (width, from, to) in [
            (1.5, (10.0, 20.0), (610.0, 420.0)),
            (3.2, (300.0, 40.0), (20.0, 900.0)),
            (1.2, (5.0, 5.0), (45.0, 9.0)),
            (2.2, (0.0, 0.0), (1600.0, 0.0)),
        ] {
            for bend in [0.0, 0.08, -0.08, 0.25, 0.5] {
                let curve = bent(from, to, bend);
                let line = samples(&curve, 4000);
                let pieces = pieces(&curve).expect("the curve has a length");
                for i in 0..pieces {
                    let part = piece(&curve, i, pieces);
                    for half in [width / 2.0, -width / 2.0] {
                        for p in samples(&side(&part, half), 64) {
                            let gap = away(p, &line) - width / 2.0;
                            assert!(
                                gap.abs() < 0.02,
                                "a side strays {gap} px ({width} px wide, bent {bend}, \
                                 {from:?} to {to:?}, piece {i} of {pieces})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_gentle_line_is_one_piece() {
        assert_eq!(pieces(&bent((0.0, 0.0), (900.0, 300.0), 0.08)), Some(1));
        assert_eq!(pieces(&bent((0.0, 0.0), (900.0, 300.0), 0.0)), Some(1));
        assert!(pieces(&bent((0.0, 0.0), (900.0, 300.0), 0.5)) > Some(1));
    }

    #[test]
    fn a_line_draws_unless_it_has_no_length() {
        let at = |x: f32, y: f32| point(px(x), px(y));
        let draws = |from, ctrl, to| {
            let view = Bounds::from_corners(at(-100.0, -100.0), at(1000.0, 1000.0));
            stroked(px(1.5), from, ctrl, to, view).is_some()
        };
        assert!(draws(at(0.0, 0.0), at(300.0, -40.0), at(600.0, 0.0)));
        // The ends apart and the control point on one of them, or the ends
        // together with the control point away.
        assert!(draws(at(0.0, 0.0), at(0.0, 0.0), at(600.0, 0.0)));
        assert!(draws(at(0.0, 0.0), at(300.0, 0.0), at(0.0, 0.0)));
        assert!(!draws(at(40.0, 40.0), at(40.0, 40.0), at(40.0, 40.0)));
        assert!(!draws(at(2000.0, 0.0), at(2300.0, 0.0), at(2600.0, 90.0)));
    }

    #[test]
    fn a_line_is_cut_to_its_part_in_sight() {
        let (left, top, right, bottom) = (100.0, 50.0, 900.0, 650.0);
        let view = Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)));
        let inside = |(x, y): (f32, f32), by: f32| {
            x >= left - by && x <= right + by && y >= top - by && y <= bottom + by
        };
        let mut cut = 0;
        // Ends all round the view and in it, near and far, bent both ways.
        let ends: Vec<(f32, f32)> = (0..12)
            .flat_map(|i| {
                let (y, x) = (i as f32 * std::f32::consts::TAU / 12.0).sin_cos();
                [90.0, 480.0, 5000.0].map(|r| (500.0 + r * x, 350.0 + r * y))
            })
            .collect();
        for &from in &ends {
            for &to in &ends {
                for bend in [0.0, 0.08, -0.25, 0.6] {
                    let curve = bent(from, to, bend);
                    let whole = samples(&curve, 2000);
                    let Some(part) = within(&curve, view) else {
                        assert!(
                            !whole.iter().any(|&p| inside(p, -0.1)),
                            "{curve:?} is in sight and was dropped"
                        );
                        continue;
                    };
                    if part == curve {
                        continue;
                    }
                    cut += 1;
                    // Nothing in sight is lost, what is left lies on the
                    // curve, and its ends are the curve's or on the edge.
                    let kept = samples(&part, 2000);
                    for &p in whole.iter().step_by(40).filter(|&&p| inside(p, 0.0)) {
                        assert!(away(p, &kept) < 0.02, "{curve:?} lost {p:?}");
                    }
                    for &p in kept.iter().step_by(200) {
                        assert!(away(p, &whole) < 0.05, "{part:?} is not on {curve:?}");
                    }
                    for (end, own) in [(part[0], curve[0]), (part[2], curve[2])] {
                        assert!(
                            end == own || inside(end, 0.05) && !inside(end, -0.05),
                            "{part:?} of {curve:?} ends at {end:?}"
                        );
                    }
                }
            }
        }
        assert!(cut > 1000, "{cut} lines were cut");
    }
}
