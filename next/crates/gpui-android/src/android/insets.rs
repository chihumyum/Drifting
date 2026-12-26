//! The window's insets: the safe area, the soft keyboard and the rounded
//! corners.
//!
//! The activity reports them in physical pixels, as twelve integers in the
//! order that `GpuiActivity` writes them. The natives post each report to
//! [`INBOX`], and the main loop converts it to logical pixels for the window.

use super::mailbox::Mailbox;
use gpui::{Corners, Edges, WindowInsets, px};

/// The insets in physical pixels. Each edge set is left, top, right and bottom,
/// and the corner radii are top-left, top-right, bottom-right and bottom-left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RawInsets {
    pub(super) safe_area: [i32; 4],
    pub(super) keyboard: [i32; 4],
    pub(super) corner_radii: [i32; 4],
}

impl RawInsets {
    /// Reads the twelve values that `GpuiActivity.nativeInsets` receives: the
    /// safe area, the keyboard, then the corner radii, each in the order above.
    pub(super) fn from_values(values: [i32; 12]) -> Self {
        let [sl, st, sr, sb, kl, kt, kr, kb, tl, tr, br, bl] = values;
        Self {
            safe_area: [sl, st, sr, sb],
            keyboard: [kl, kt, kr, kb],
            corner_radii: [tl, tr, br, bl],
        }
    }
}

/// Converts `raw` to logical pixels at `scale_factor` device pixels per logical
/// pixel. Negative values count as zero.
pub(super) fn to_logical(raw: RawInsets, scale_factor: f32) -> WindowInsets {
    let logical = |physical: i32| px(physical.max(0) as f32 / scale_factor);
    let edges = |[left, top, right, bottom]: [i32; 4]| Edges {
        top: logical(top),
        right: logical(right),
        bottom: logical(bottom),
        left: logical(left),
    };
    let [top_left, top_right, bottom_right, bottom_left] = raw.corner_radii;
    WindowInsets {
        safe_area: edges(raw.safe_area),
        ime: edges(raw.keyboard),
        corner_radii: Corners {
            top_left: logical(top_left),
            top_right: logical(top_right),
            bottom_right: logical(bottom_right),
            bottom_left: logical(bottom_left),
        },
    }
}

/// The insets that the activity reported and that the main loop has not
/// applied yet.
pub(super) static INBOX: Mailbox<RawInsets> = Mailbox::new();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_in_the_order_the_activity_writes_them() {
        let raw = RawInsets::from_values([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(raw.safe_area, [1, 2, 3, 4]);
        assert_eq!(raw.keyboard, [5, 6, 7, 8]);
        assert_eq!(raw.corner_radii, [9, 10, 11, 12]);
    }

    #[test]
    fn physical_pixels_become_logical_pixels_at_the_scale_factor() {
        // 420 dpi is 2.625 device pixels per logical pixel, an exact binary fraction.
        let raw = RawInsets {
            safe_area: [0, 63, 126, 0],
            keyboard: [0, 0, 0, 1050],
            corner_radii: [0, 0, 0, 0],
        };
        let insets = to_logical(raw, 2.625);
        assert_eq!(insets.safe_area.top, px(24.));
        assert_eq!(insets.safe_area.right, px(48.));
        assert_eq!(insets.safe_area.bottom, px(0.));
        assert_eq!(insets.ime.bottom, px(400.));
        assert_eq!(insets.ime.top, px(0.));
    }

    #[test]
    fn corner_radii_map_to_their_corners() {
        let raw = RawInsets {
            corner_radii: [21, 42, 63, 84],
            ..Default::default()
        };
        let corners = to_logical(raw, 2.625).corner_radii;
        assert_eq!(corners.top_left, px(8.));
        assert_eq!(corners.top_right, px(16.));
        assert_eq!(corners.bottom_right, px(24.));
        assert_eq!(corners.bottom_left, px(32.));
    }

    #[test]
    fn negative_values_count_as_zero() {
        let raw = RawInsets {
            safe_area: [-5, -1, 0, 0],
            ..Default::default()
        };
        let insets = to_logical(raw, 2.);
        assert_eq!(insets.safe_area.left, px(0.));
        assert_eq!(insets.safe_area.top, px(0.));
    }

    #[test]
    fn no_insets_is_the_default_window_insets() {
        assert_eq!(
            to_logical(RawInsets::default(), 2.),
            WindowInsets::default()
        );
    }
}
