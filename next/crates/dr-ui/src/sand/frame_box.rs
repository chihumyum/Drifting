//! 0.1's frame box (`frame-box.png`, [`SandMask::FrameBox`]) nine-sliced
//! as its CSS had it (`mask-border: url(frame-box.png) 24 / 12px`): each
//! 24px corner of the 240px mask a 12px corner, the edges between repeated
//! so the stroke keeps one weight and grain at any size.
//!
//! A box can be painted a slice at a time ([`FrameSlice`]): a virtualized
//! list draws each of its rows on its own, and a frame round some of them
//! is drawn by each row it crosses, the top in the first, the bottom in the
//! last, the two sides in every one. The sides repeat from the box's top
//! ([`FrameSlice::phase`]), so the slices of one box meet without a seam.
//!
//! GPUI's `svg()` cannot draw part of an image; each piece is the whole mask
//! laid so the part lands where it goes, clipped to the piece. Nor does it
//! stretch one: a mask asked for wider than tall keeps its proportions round
//! the same middle. So the CSS's `round`, whole repeats stretched to fit, put
//! the top and bottom strokes outside their 12px bands at some widths, and
//! the last repeat is cut instead. The stroke lies level along the mask's
//! edge (within 0.3px), so the cut meets the corner.

use gpui::{App, Bounds, ContentMask, Hsla, Pixels, TransformationMatrix, Window, point, px, size};

use super::SandMask;

/// The mask's side, px.
const SOURCE: f32 = 240.0;
/// A corner's side in the mask (the CSS slice).
const SLICE: f32 = 24.0;
/// A corner's side as drawn (the CSS border width).
pub const BORDER: f32 = 12.0;
/// How the mask is scaled at the corners and along the sides.
const SCALE: f32 = BORDER / SLICE;
/// One repeat of a side as drawn: the mask's edge between its corners.
pub const SIDE_REPEAT: f32 = (SOURCE - 2.0 * SLICE) * SCALE;

/// The part of a frame box one element draws, in its own coordinates (px
/// from its top left, `height` tall).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSlice {
    /// The box's left and right edges (the outer edges of its 12px bands).
    pub left: f32,
    pub right: f32,
    /// The box's top, when it is in this slice.
    pub top: Option<f32>,
    /// The box's bottom, when it is in this slice.
    pub bottom: Option<f32>,
    /// How far below the box's top this slice's own top is (negative when
    /// the box begins lower down in it): where the sides' repeats fall.
    pub phase: f32,
}

/// One piece to draw: the whole mask laid in `image`, seen through `clip`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub image: [f32; 4],
    pub clip: [f32; 4],
}

impl FrameSlice {
    /// The pieces drawing this slice of a box in an element `height` tall:
    /// `[x, y, width, height]` each, in the element's coordinates.
    pub fn pieces(&self, height: f32) -> Vec<Piece> {
        let (l, r) = (self.left, self.right);
        if r - l < 2.0 * BORDER {
            return Vec::new();
        }
        let mut out = Vec::new();
        let full = SOURCE * SCALE;
        // A row of corners and the edge between them, the mask's top row
        // (`flip` false) or its bottom row, its 12px band from `y`.
        let mut across = |y: f32, bottom: bool| {
            let image_y = if bottom { y + BORDER - full } else { y };
            out.push(Piece {
                image: [l, image_y, full, full],
                clip: [l, y, BORDER, BORDER],
            });
            out.push(Piece {
                image: [r - full, image_y, full, full],
                clip: [r - BORDER, y, BORDER, BORDER],
            });
            let (mut x, end) = (l + BORDER, r - BORDER);
            while x < end {
                out.push(Piece {
                    image: [x - BORDER, image_y, full, full],
                    clip: [x, y, SIDE_REPEAT.min(end - x), BORDER],
                });
                x += SIDE_REPEAT;
            }
        };
        if let Some(top) = self.top {
            across(top, false);
        }
        if let Some(bottom) = self.bottom {
            across(bottom - BORDER, true);
        }
        // The sides, between the corners in this slice, repeating from
        // the box's top (`repeat`, so a box drawn in slices has one pattern).
        let from = self.top.map_or(0.0, |t| t + BORDER).max(0.0);
        let to = self.bottom.map_or(height, |b| b - BORDER).min(height);
        if to > from {
            // The first repeat starting at or above `from`.
            let start = BORDER - self.phase;
            let n = ((from - start) / SIDE_REPEAT).floor();
            let mut y = start + n * SIDE_REPEAT;
            while y < to {
                let (a, b) = (y.max(from), (y + SIDE_REPEAT).min(to));
                if b > a {
                    // The mask laid so its edge (from SLICE down) starts at y.
                    let image_y = y - SLICE * SCALE;
                    out.push(Piece {
                        image: [l, image_y, full, full],
                        clip: [l, a, BORDER, b - a],
                    });
                    out.push(Piece {
                        image: [r - full, image_y, full, full],
                        clip: [r - BORDER, a, BORDER, b - a],
                    });
                }
                y += SIDE_REPEAT;
            }
        }
        out
    }

    /// Paints this slice in `bounds` (the element drawing it) in `color`.
    pub fn paint(&self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &App) {
        let origin = bounds.origin;
        let rect =
            |[x, y, w, h]: [f32; 4]| Bounds::new(origin + point(px(x), px(y)), size(px(w), px(h)));
        let path = SandMask::FrameBox.shared_path();
        for piece in self.pieces(f32::from(bounds.size.height)) {
            window.with_content_mask(
                Some(ContentMask {
                    bounds: rect(piece.clip),
                }),
                |window| {
                    let _ = window.paint_svg(
                        rect(piece.image),
                        path.clone(),
                        None,
                        TransformationMatrix::unit(),
                        color,
                        cx,
                    );
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clips(pieces: &[Piece]) -> Vec<[f32; 4]> {
        pieces.iter().map(|p| p.clip).collect()
    }

    #[test]
    fn a_whole_box_has_four_corners_and_edges_that_meet_them() {
        let slice = FrameSlice {
            left: 0.0,
            right: 200.0,
            top: Some(10.0),
            bottom: Some(130.0),
            phase: -10.0,
        };
        let pieces = slice.pieces(140.0);
        let c = clips(&pieces);
        for corner in [
            [0.0, 10.0, 12.0, 12.0],
            [188.0, 10.0, 12.0, 12.0],
            [0.0, 118.0, 12.0, 12.0],
            [188.0, 118.0, 12.0, 12.0],
        ] {
            assert!(c.contains(&corner), "{corner:?} in {c:?}");
        }
        // The top edge fills from corner to corner.
        let top: Vec<_> = c.iter().filter(|r| r[1] == 10.0 && r[2] != 12.0).collect();
        let width: f32 = top.iter().map(|r| r[2]).sum();
        assert!((width - 176.0).abs() < 0.01, "{top:?}");
        // The left side covers the band between the corners, no gap.
        let mut left: Vec<_> = c
            .iter()
            .filter(|r| r[0] == 0.0 && r[1] >= 22.0 && r[1] < 118.0)
            .collect();
        left.sort_by(|a, b| a[1].total_cmp(&b[1]));
        let mut at = 22.0;
        for r in left {
            assert!((r[1] - at).abs() < 0.01, "gap at {at}");
            at = r[1] + r[3];
        }
        assert!((at - 118.0).abs() < 0.01);
    }

    /// GPUI keeps the mask's proportions: a piece stretched to its width had
    /// its stroke pushed out of the band it is seen through (2026-12-31).
    #[test]
    fn at_no_width_is_the_mask_stretched_or_an_edge_left_open() {
        for width in 25..700 {
            let slice = FrameSlice {
                left: 3.0,
                right: 3.0 + width as f32,
                top: Some(0.0),
                bottom: Some(60.0),
                phase: 0.0,
            };
            let pieces = slice.pieces(60.0);
            assert!(pieces.iter().all(|p| p.image[2..] == [120.0, 120.0]));
            for (y, image_y) in [(0.0, 0.0), (48.0, -60.0)] {
                let mut row: Vec<_> = pieces.iter().filter(|p| p.clip[1] == y).collect();
                assert!(row.iter().all(|p| p.image[1] == image_y), "{width}");
                row.sort_by(|a, b| a.clip[0].total_cmp(&b.clip[0]));
                let mut at = slice.left;
                for p in row {
                    assert!((p.clip[0] - at).abs() < 0.01, "{width}: gap at {at}");
                    // Seen through it: the mask's own part, not past its end.
                    assert!(p.clip[0] >= p.image[0] - 0.01);
                    assert!(p.clip[0] + p.clip[2] <= p.image[0] + 120.01);
                    at += p.clip[2];
                }
                assert!((at - slice.right).abs() < 0.01, "{width}");
            }
        }
    }

    #[test]
    fn slices_of_one_box_repeat_its_sides_from_the_same_place() {
        // A box drawn in one piece, and the same box in two rows of 32 and
        // 100: the left side's mask lies at the same height in both.
        let whole = FrameSlice {
            left: 0.0,
            right: 100.0,
            top: Some(10.0),
            bottom: Some(122.0),
            phase: -10.0,
        };
        let first = FrameSlice {
            bottom: None,
            ..whole
        };
        let second = FrameSlice {
            top: None,
            bottom: Some(90.0),
            phase: 22.0,
            ..whole
        };
        let images = |s: &FrameSlice, h: f32, shift: f32| -> Vec<f32> {
            s.pieces(h)
                .iter()
                .filter(|p| p.clip[0] == 0.0 && p.clip[3] != 12.0)
                .map(|p| p.image[1] + shift)
                .collect()
        };
        let mut split = images(&first, 32.0, 0.0);
        split.extend(images(&second, 100.0, 32.0));
        split.dedup();
        let mut one = images(&whole, 132.0, 0.0);
        one.dedup();
        assert_eq!(split, one);
    }

    #[test]
    fn a_box_too_narrow_for_its_corners_is_not_drawn() {
        let slice = FrameSlice {
            left: 0.0,
            right: 20.0,
            top: Some(0.0),
            bottom: Some(40.0),
            phase: 0.0,
        };
        assert!(slice.pieces(40.0).is_empty());
    }
}
