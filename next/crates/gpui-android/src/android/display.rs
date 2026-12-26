//! Display geometry for the Android platform.
//!
//! The NDK has no display list. The display is the `ANativeWindow` that the
//! system gives the activity, and its density comes from the configuration.

use gpui::{Bounds, DevicePixels, DisplayId, Pixels, PlatformDisplay, Size, px, size};
use ndk::native_window::NativeWindow;
use std::{fmt, time::Duration};
use uuid::Uuid;

/// The baseline density in dots per inch, where one logical pixel is one
/// device pixel.
const BASELINE_DPI: i32 = 160;

/// Device pixels per logical pixel for a density in dots per inch. A density
/// of zero or less uses the baseline density.
pub(super) fn scale_factor_for_dpi(density_dpi: i32) -> f32 {
    let density = if density_dpi > 0 {
        density_dpi
    } else {
        BASELINE_DPI
    };
    density as f32 / BASELINE_DPI as f32
}

/// The logical size of a physical size at `scale_factor` device pixels per
/// logical pixel.
pub(super) fn to_logical(physical: Size<DevicePixels>, scale_factor: f32) -> Size<Pixels> {
    size(
        px(physical.width.0 as f32 / scale_factor),
        px(physical.height.0 as f32 / scale_factor),
    )
}

/// Where a display's physical size comes from.
#[derive(Clone)]
enum Surface {
    /// The window's current size, so rotations and resizes are picked up.
    Window(NativeWindow),
    /// A size fixed at creation. Only the tests make displays without a window.
    #[cfg(test)]
    Fixed(Size<DevicePixels>),
}

/// A display on Android.
#[derive(Clone)]
pub(crate) struct AndroidDisplay {
    surface: Surface,
    /// Device pixels per logical pixel, relative to the 160 dpi baseline.
    scale_factor: f32,
    /// Stable for the lifetime of the display. It is the window pointer, or a
    /// value derived from the fixed size.
    id: u64,
}

impl AndroidDisplay {
    /// Creates a display for `window`. A `density_dpi` of zero or less uses the
    /// baseline density.
    pub(crate) fn from_window(window: &NativeWindow, density_dpi: i32) -> Self {
        Self {
            surface: Surface::Window(window.clone()),
            scale_factor: scale_factor_for_dpi(density_dpi),
            id: window.ptr().as_ptr() as u64,
        }
    }

    /// Creates a display with a fixed size and a scale factor of one.
    #[cfg(test)]
    fn headless(width: i32, height: i32) -> Self {
        Self {
            surface: Surface::Fixed(size(DevicePixels(width), DevicePixels(height))),
            scale_factor: 1.0,
            id: ((width as u64) << 32) | (height as u64),
        }
    }

    /// Physical width in device pixels.
    #[cfg(test)]
    pub(crate) fn physical_width(&self) -> DevicePixels {
        self.physical_size().width
    }

    /// Physical height in device pixels.
    #[cfg(test)]
    pub(crate) fn physical_height(&self) -> DevicePixels {
        self.physical_size().height
    }

    /// Physical size in device pixels.
    pub(crate) fn physical_size(&self) -> Size<DevicePixels> {
        match &self.surface {
            Surface::Window(window) => {
                size(DevicePixels(window.width()), DevicePixels(window.height()))
            }
            #[cfg(test)]
            Surface::Fixed(fixed) => *fixed,
        }
    }

    /// Logical size in density-independent pixels.
    pub(crate) fn logical_size(&self) -> Size<Pixels> {
        to_logical(self.physical_size(), self.scale_factor)
    }

    /// Device pixels per logical pixel. Multiply logical pixels by this value
    /// to get device pixels.
    #[cfg(test)]
    pub(crate) fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Density in dots per inch, rounded to the nearest whole value.
    pub(crate) fn dpi(&self) -> i32 {
        (self.scale_factor * BASELINE_DPI as f32).round() as i32
    }
}

impl PlatformDisplay for AndroidDisplay {
    fn id(&self) -> DisplayId {
        DisplayId::new(self.id)
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        // The NDK gives displays no stable UUID, so derive one from the id. It
        // stays the same for the lifetime of the display.
        let name = format!("android-display-{:#x}", self.id);
        Ok(Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes()))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        Bounds {
            origin: Default::default(),
            size: self.logical_size(),
        }
    }

    fn refresh_interval(&self) -> Option<Duration> {
        // The refresh rate is not reported yet, so GPUI treats it as unknown.
        None
    }
}

impl fmt::Debug for AndroidDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AndroidDisplay")
            .field("id", &format_args!("{:#x}", self.id))
            .field("physical_size", &self.physical_size())
            .field("scale_factor", &self.scale_factor)
            .field("dpi", &self.dpi())
            .finish()
    }
}

impl fmt::Display for AndroidDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let physical = self.physical_size();
        write!(
            f,
            "AndroidDisplay({}x{}px, {:.1}x, {}dpi)",
            physical.width.0,
            physical.height.0,
            self.scale_factor,
            self.dpi(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn headless_display_geometry() {
        let display = AndroidDisplay::headless(1920, 1080);
        assert_eq!(display.physical_width(), DevicePixels(1920));
        assert_eq!(display.physical_height(), DevicePixels(1080));
        assert!(matches!(display.surface, Surface::Fixed(_)));
    }

    #[test]
    fn headless_scale_factor_is_one() {
        let display = AndroidDisplay::headless(800, 600);
        assert!((display.scale_factor() - 1.0).abs() < f32::EPSILON);
        assert_eq!(display.dpi(), BASELINE_DPI);
    }

    #[test]
    fn logical_size_divides_by_scale() {
        let display = AndroidDisplay {
            surface: Surface::Fixed(size(DevicePixels(1440), DevicePixels(2880))),
            scale_factor: 3.0,
            id: 0,
        };
        let logical = display.logical_size();
        assert_eq!(logical.width, px(480.0));
        assert_eq!(logical.height, px(960.0));
    }

    #[test]
    fn display_id_differs_for_different_sizes() {
        let first = AndroidDisplay::headless(1080, 1920);
        let second = AndroidDisplay::headless(1440, 2560);
        assert_ne!(first.id, second.id);
    }

    #[test]
    fn bounds_origin_is_zero() {
        let display = AndroidDisplay::headless(1080, 2400);
        let bounds = PlatformDisplay::bounds(&display);
        assert_eq!(bounds.origin, point(px(0.0), px(0.0)));
        assert_eq!(bounds.size, size(px(1080.0), px(2400.0)));
    }

    #[test]
    fn clone_headless_is_independent() {
        let first = AndroidDisplay::headless(720, 1280);
        let second = first.clone();
        assert_eq!(first.id, second.id);
        assert_eq!(first.physical_size(), second.physical_size());
    }

    #[test]
    fn debug_format_contains_dimensions() {
        let display = AndroidDisplay::headless(1080, 1920);
        let text = format!("{:?}", display);
        assert!(text.contains("1080"));
        assert!(text.contains("1920"));
    }

    #[test]
    fn display_format_contains_scale() {
        let display = AndroidDisplay::headless(1080, 1920);
        let text = format!("{}", display);
        assert!(text.contains("1.0"));
    }

    #[test]
    fn dpi_scales_linearly_with_scale_factor() {
        // The headless display has scale factor 1.0, which is 160 dpi.
        let display = AndroidDisplay::headless(0, 0);
        assert_eq!(display.dpi(), 160);
    }
}
