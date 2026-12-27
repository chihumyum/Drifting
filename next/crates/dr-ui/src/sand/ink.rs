//! How much of its slot a mark shows. The masks are drawn by hand and none
//! fills its own box, so a slot in the middle of a pill is not a mark in the
//! middle of it: what stands beside a mark, or round it, is measured from
//! what it shows (the author, 2026-12-28, of the small pill: 「记号前面和文字
//! 最后边，相对于药丸外侧空白都一样吧？而且记号上下好像也不是居中」).

use super::{Icon, Kind};

/// What a mark shows of its slot, in its px: how wide it is, and how far its
/// middle is from the middle of [`Kind::placement`]'s box as it was drawn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ink {
    pub width: f32,
    pub off: (f32, f32),
}

const fn ink(width: f32, x: f32, y: f32) -> Ink {
    Ink { width, off: (x, y) }
}

impl Kind {
    pub(super) fn ink(self, hollow: bool) -> Ink {
        match (self, hollow) {
            (Kind::Chapter(n), _) => [
                ink(5.8, 0.6, 0.4),
                ink(6.1, 0.4, 0.0),
                ink(6.1, -0.3, 0.3),
                ink(5.5, 0.3, -0.4),
                ink(4.9, 0.6, 0.6),
                ink(4.8, 0.1, 0.5),
            ][n as usize % 6],
            (Kind::Element, _) => ink(5.6, 0.0, 0.0),
            (Kind::Storyline, false) => ink(13.2, -0.1, 0.0),
            (Kind::Storyline, true) => ink(16.0, 0.0, 0.0),
            (Kind::DriftGroup, _) => ink(14.2, -0.4, 0.2),
            (Kind::Category, false) => ink(6.8, -0.4, 0.0),
            (Kind::Category, true) => ink(8.8, -0.1, 0.0),
            (Kind::Drift { .. }, false) => ink(9.2, -0.4, 0.0),
            (Kind::Drift { .. }, true) => ink(10.5, -0.4, 0.0),
            (Kind::Material, false) => ink(2.5, 0.2, -0.2),
            (Kind::Material, true) => ink(5.2, 0.4, 0.1),
            (Kind::All, _) => ink(12.7, 0.0, 0.2),
            // As wide as a character of its size, whichever it is.
            (Kind::Glyph(_), _) => ink(super::GLYPH_SIZE, 0.0, 0.0),
        }
    }

    /// How wide what the mark shows is, in the middle of its slot.
    pub fn ink_width(self, hollow: bool) -> f32 {
        self.ink(hollow).width
    }
}

impl Icon {
    /// The same for a brush icon drawn at `size`; the ones that stand in a
    /// kind mark's place are measured.
    pub fn ink_width(self, size: f32) -> f32 {
        size * match self {
            Icon::Torii => 0.88,
            Icon::Stitched => 0.67,
            Icon::MovableType => 0.77,
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sand::Glyph;

    /// The box of what a mask shows, as shares of it: a line of it counts
    /// with a run of dark dots, a stray grain does not.
    fn shows(path: &str) -> (f32, f32, f32, f32) {
        let mask = path.strip_prefix("dr-ui/").unwrap();
        let mask = mask.replace("icon/", "icons/").replace(".svg", ".png");
        let file = format!("{}/assets/{mask}", env!("CARGO_MANIFEST_DIR"));
        let mask = image::open(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
        let mask = mask.into_rgba8();
        let (w, h) = mask.dimensions();
        let least = f32::from(mask.pixels().map(|p| p[3]).max().unwrap()) * 0.35;
        let counts = |line: &mut dyn Iterator<Item = u8>, len: u32| {
            let (mut run, mut longest) = (0u32, 0);
            for alpha in line {
                run = if f32::from(alpha) >= least {
                    run + 1
                } else {
                    0
                };
                longest = longest.max(run);
            }
            longest >= 3.max((len as f32 * 0.045).round() as u32)
        };
        let across: Vec<u32> = (0..w)
            .filter(|x| counts(&mut (0..h).map(|y| mask.get_pixel(*x, y)[3]), h))
            .collect();
        let down: Vec<u32> = (0..h)
            .filter(|y| counts(&mut (0..w).map(|x| mask.get_pixel(x, *y)[3]), w))
            .collect();
        let share = |at: u32, of: u32| at as f32 / of as f32;
        (
            share(across[0], w),
            share(across[across.len() - 1] + 1, w),
            share(down[0], h),
            share(down[down.len() - 1] + 1, h),
        )
    }

    #[test]
    fn a_mark_is_as_wide_as_its_mask_shows_and_in_the_middle_of_its_slot() {
        let kinds = (0..6).map(Kind::Chapter).chain([
            Kind::Element,
            Kind::Storyline,
            Kind::DriftGroup,
            Kind::Category,
            Kind::Drift { loose: false },
            Kind::Material,
            Kind::All,
        ]);
        for kind in kinds {
            for hollow in [false, true] {
                let mask = kind.mask(hollow).shared_path();
                let (x0, x1, y0, y1) = shows(&mask);
                let (l, t, w, h) = kind.placement(hollow);
                let what = format!("{kind:?}, hollow {hollow}");
                let width = (x1 - x0) * w;
                assert!(
                    (width - kind.ink_width(hollow)).abs() < 0.3,
                    "{what}: {width}"
                );
                let middle = super::super::MARK_SLOT / 2.0;
                for (at, side) in [
                    (l + (x0 + x1) / 2.0 * w, "x"),
                    (t + (y0 + y1) / 2.0 * h, "y"),
                ] {
                    assert!(
                        (at - middle).abs() < 0.2,
                        "{what}: its middle at {side} {at}"
                    );
                }
            }
        }
        assert_eq!(Kind::Glyph(Glyph::new("雾")).ink_width(false), 12.0);
    }

    #[test]
    fn an_icon_in_a_marks_place_is_as_wide_as_it_shows() {
        for icon in [Icon::Torii, Icon::Stitched, Icon::MovableType] {
            let (x0, x1, ..) = shows(&icon.shared_path());
            assert!((x1 - x0 - icon.ink_width(1.0)).abs() < 0.02, "{}", x1 - x0);
        }
    }
}
