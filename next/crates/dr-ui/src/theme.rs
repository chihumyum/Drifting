//! Which palette and type scale a window paints with.
//!
//! [`ThemeSettings`] is a global: an optional forced appearance (the
//! gallery's switch, the app's `DRIFTING_APPEARANCE`), the interface text
//! size and reduced motion. [`Theme::of`] resolves it against the window's
//! own appearance, so a forced switch never touches the system setting.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use gpui::{App, Global, Hsla, Window, WindowAppearance};

use crate::tokens::{Density, Palette, Rgb, TextSize, TypeScale};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

impl Appearance {
    pub fn from_window(appearance: WindowAppearance) -> Appearance {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
        }
    }

    pub const fn palette(self) -> &'static Palette {
        match self {
            Appearance::Light => &Palette::LIGHT,
            Appearance::Dark => &Palette::DARK,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

/// How the app wants to look, independent of any one window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ThemeSettings {
    /// `None` follows the window (the system); `Some` forces one appearance.
    pub forced: Option<Appearance>,
    pub text_size: TextSize,
    /// 界面紧凑度 (r1206): the left column's room.
    pub density: Density,
    /// Skip every movement straight to where it ends. `None` follows the
    /// platform (GPUI's `reduce_motion`).
    pub reduce_motion: Option<bool>,
    /// Optional custom interface accent colour override (M08 `accentColor`).
    pub accent: Option<Rgb>,
    /// Optional custom caret colour override (M08 `caretColor`).
    pub caret: Option<Rgb>,
    /// Drawn for a phone ([`crate::touch::set_phone`]): a finger's sizes
    /// ([`Density::Touch`]), whatever `density` says.
    pub phone: bool,
}

impl Global for ThemeSettings {}

type AccentPaletteCache = Mutex<HashMap<(Appearance, [u8; 3]), &'static Palette>>;

fn palette_with_accent(appearance: Appearance, accent: Option<Rgb>) -> &'static Palette {
    let Some(rgb) = accent else {
        return appearance.palette();
    };
    static CACHE: OnceLock<AccentPaletteCache> = OnceLock::new();
    let key = (appearance, rgb.to_u8());
    let mut map = CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(key).or_insert_with(|| {
        let mut custom = *appearance.palette();
        custom.accent = rgb;
        custom.accent_ink = if rgb.luminance() > 0.36 {
            Rgb::hsl(30.0, 6.0, 12.0)
        } else {
            Rgb::WHITE
        };
        Box::leak(Box::new(custom))
    })
}

/// What a view paints with right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub appearance: Appearance,
    pub palette: &'static Palette,
    pub scale: TypeScale,
    /// 界面紧凑度 (r1206): how much room the left column leaves
    /// (`Density::column`).
    pub density: Density,
    pub reduce_motion: bool,
    pub caret: Option<Rgb>,
}

impl Theme {
    pub fn of(window: &Window, cx: &App) -> Theme {
        let settings = cx
            .try_global::<ThemeSettings>()
            .copied()
            .unwrap_or_default();
        let appearance = settings
            .forced
            .unwrap_or_else(|| Appearance::from_window(window.appearance()));
        let density = if settings.phone {
            Density::Touch
        } else {
            settings.density
        };
        Theme {
            appearance,
            palette: palette_with_accent(appearance, settings.accent),
            scale: if density.is_touch() {
                settings.text_size.scale().touch()
            } else {
                settings.text_size.scale()
            },
            density,
            reduce_motion: settings.reduce_motion.unwrap_or_else(|| cx.reduce_motion()),
            caret: settings.caret,
        }
    }

    /// A theme without a window (tests, offscreen drawing).
    pub fn fixed(appearance: Appearance) -> Theme {
        Theme {
            appearance,
            palette: appearance.palette(),
            scale: TypeScale::STANDARD,
            density: Density::Standard,
            reduce_motion: false,
            caret: None,
        }
    }

    /// Drawn for a finger: the phone shell ([`Density::Touch`]).
    pub fn touch(&self) -> bool {
        self.density.is_touch()
    }

    pub fn dark(&self) -> bool {
        self.palette.dark
    }

    /// Caret colour for text inputs and editors (custom override or palette accent).
    pub fn caret_color(&self) -> Hsla {
        self.caret.unwrap_or(self.palette.accent).solid()
    }
}

/// Forces `appearance` (or follows the window again with `None`) and
/// repaints every window.
pub fn force_appearance(appearance: Option<Appearance>, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    settings.forced = appearance;
    cx.set_global(settings);
    cx.refresh_windows();
}

/// Turns every movement off (`Some(true)`), or follows the platform again
/// (`None`), and repaints every window.
pub fn set_reduce_motion(reduce: Option<bool>, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    settings.reduce_motion = reduce;
    cx.set_global(settings);
    cx.refresh_windows();
}

pub fn set_text_size(size: TextSize, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    settings.text_size = size;
    cx.set_global(settings);
    cx.refresh_windows();
}

/// Sets the left column's room (界面紧凑度) and repaints.
pub fn set_density(density: Density, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    settings.density = density;
    cx.set_global(settings);
    cx.refresh_windows();
}

/// Sets a custom interface accent colour (`None` restores the theme default) and repaints.
pub fn set_accent_color(accent: Option<Rgb>, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    settings.accent = accent;
    cx.set_global(settings);
    cx.refresh_windows();
}

/// Sets a custom caret colour (`None` restores the theme accent) and repaints.
pub fn set_caret_color(caret: Option<Rgb>, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    settings.caret = caret;
    cx.set_global(settings);
    cx.refresh_windows();
}
