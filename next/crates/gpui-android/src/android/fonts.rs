//! The text system: the Android system fonts, and a fallback for families that
//! are not installed.
//!
//! The font database of cosmic-text scans the desktop font directories, not
//! `/system/fonts`, so the system fonts are added here. GPUI panics when neither
//! the requested family nor any family in its fallback stack is installed, and
//! Android installs none of the desktop families, so an unknown family resolves
//! to the system UI font.

use std::{borrow::Cow, path::Path, sync::Arc};

use anyhow::Result;
use gpui::{
    Bounds, DevicePixels, Font, FontData, FontId, FontMetrics, FontRun, GenericFontFamily, GlyphId,
    Hsla, LineLayout, MissingGlyphSink, Pixels, PlatformTextSystem, RenderGlyphParams,
    SharedString, Size, TextRenderingMode,
};
use gpui_renderer_wgpu::CosmicTextSystem;
use memmap2::Mmap;

/// The family that unknown families and `.SystemUIFont` resolve to.
const SYSTEM_UI_FAMILY: &str = "Roboto";

/// The virtual family name that GPUI uses for the platform's UI font.
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// The system emoji font. It is loaded only when it has CBDT tables.
const EMOJI_FONT: &str = "/system/fonts/NotoColorEmoji.ttf";

/// System fonts that the text system loads. Files that a device lacks are skipped.
const SYSTEM_FONTS: &[&str] = &[
    // Core UI fonts
    "/system/fonts/Roboto-Regular.ttf",
    "/system/fonts/Roboto-Bold.ttf",
    "/system/fonts/Roboto-Italic.ttf",
    "/system/fonts/Roboto-BoldItalic.ttf",
    "/system/fonts/Roboto-Medium.ttf",
    "/system/fonts/Roboto-Light.ttf",
    "/system/fonts/Roboto-Thin.ttf",
    "/system/fonts/RobotoFlex-Regular.ttf",
    // Monospace
    "/system/fonts/DroidSans.ttf",
    "/system/fonts/DroidSans-Bold.ttf",
    "/system/fonts/DroidSansMono.ttf",
    "/system/fonts/RobotoMono-Regular.ttf",
    // Noto Sans, for wide Unicode coverage
    "/system/fonts/NotoSans-Regular.ttf",
    "/system/fonts/NotoSans-Bold.ttf",
    "/system/fonts/NotoSans-Italic.ttf",
    "/system/fonts/NotoSans-BoldItalic.ttf",
    "/system/fonts/NotoSansCJK-Regular.ttc",
    "/system/fonts/NotoSansDevanagari-Regular.otf",
    "/system/fonts/NotoSansArabic-Regular.ttf",
    "/system/fonts/NotoSansHebrew-Regular.ttf",
    "/system/fonts/NotoSansThai-Regular.ttf",
    // Flags, which are CBDT bitmaps
    "/system/fonts/NotoColorEmojiFlags.ttf",
    // Serif fallback
    "/system/fonts/NotoSerif-Regular.ttf",
    "/system/fonts/NotoSerif-Bold.ttf",
];

/// Returns the text system with the Android system fonts loaded.
pub(super) fn text_system() -> Arc<dyn PlatformTextSystem> {
    let system = Arc::new(CosmicTextSystem::new(SYSTEM_UI_FAMILY));
    let mut fonts: Vec<Cow<'static, [u8]>> = Vec::new();
    for path in SYSTEM_FONTS {
        match map_font(Path::new(path)) {
            Ok(map) => {
                log::debug!("mapped system font {path} ({} bytes)", map.len());
                fonts.push(Cow::Borrowed(keep_mapped(map)));
            }
            Err(error) => log::debug!("skipping system font {path}: {error}"),
        }
    }
    match map_font(Path::new(EMOJI_FONT)) {
        Ok(map) if has_cbdt_table(&map) => fonts.push(Cow::Borrowed(keep_mapped(map))),
        // swash cannot draw the COLR v1 outlines that Android 13 and later ship.
        Ok(_) => log::warn!("the system emoji font has no CBDT table; emoji will not render"),
        Err(error) => log::warn!("the system emoji font is unavailable: {error}"),
    }
    if fonts.is_empty() {
        log::warn!("no system fonts were found in /system/fonts");
    }
    if let Err(error) = system.add_fonts(fonts) {
        log::warn!("failed to add the system fonts: {error:#}");
    }
    Arc::new(SystemFontFallback(system))
}

/// Maps a font file read-only.
fn map_font(path: &Path) -> std::io::Result<Mmap> {
    let file = std::fs::File::open(path)?;
    // SAFETY: the mapping is private and read-only. System font files sit on a
    // read-only partition, so nothing truncates them while the mapping exists.
    unsafe { Mmap::map(&file) }
}

/// Keeps a font mapping for the life of the process and returns its bytes.
///
/// The text system reads glyphs out of its fonts on demand, so only the pages
/// that a lookup touches become resident. Reading the files into memory would
/// put tens of megabytes on the heap.
fn keep_mapped(map: Mmap) -> &'static [u8] {
    let map: &'static Mmap = Box::leak(Box::new(map));
    &map[..]
}

/// Whether an sfnt font has a `CBDT` table. Reads only the table directory.
fn has_cbdt_table(font: &[u8]) -> bool {
    const HEADER_LEN: usize = 12;
    const RECORD_LEN: usize = 16;
    let Some(count) = font.get(4..6) else {
        return false;
    };
    let count = u16::from_be_bytes([count[0], count[1]]) as usize;
    (0..count).any(|index| {
        let offset = HEADER_LEN + index * RECORD_LEN;
        font.get(offset..offset + 4) == Some(&b"CBDT"[..])
    })
}

/// Forwards every call to the Cosmic text system. An unknown family resolves to
/// the system UI font.
struct SystemFontFallback(Arc<CosmicTextSystem>);

impl PlatformTextSystem for SystemFontFallback {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.0.add_fonts(fonts)
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.0.set_missing_glyph_sink(sink)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        match self.0.font_id(descriptor) {
            Ok(font_id) => Ok(font_id),
            Err(error) if descriptor.family != SYSTEM_UI_FONT => {
                let mut system_font = descriptor.clone();
                system_font.family = SYSTEM_UI_FONT.into();
                match self.0.font_id(&system_font) {
                    Ok(font_id) => {
                        log::warn!(
                            "font family {:?} is not installed ({error:#}); using the system font",
                            descriptor.family
                        );
                        Ok(font_id)
                    }
                    Err(_) => Err(error),
                }
            }
            Err(error) => Err(error),
        }
    }

    fn generic_font_family(&self, family: GenericFontFamily) -> Option<SharedString> {
        self.0.generic_font_family(family)
    }

    fn font_data(&self, font_id: FontId) -> Option<FontData> {
        self.0.font_data(font_id)
    }

    fn fallback_font(
        &self,
        font_id: FontId,
        character: char,
        excluded: &[FontId],
    ) -> Option<FontId> {
        self.0.fallback_font(font_id, character, excluded)
    }

    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        self.0.prewarm_fonts(font_ids)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.0.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.0.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.0.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.0.glyph_dilation_for_color(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table directory with one record per tag.
    fn sfnt_with_tables(tags: &[&[u8; 4]]) -> Vec<u8> {
        let mut font = vec![0, 1, 0, 0];
        font.extend_from_slice(&(tags.len() as u16).to_be_bytes());
        font.extend_from_slice(&[0; 6]);
        for tag in tags {
            font.extend_from_slice(*tag);
            font.extend_from_slice(&[0; 12]);
        }
        font
    }

    #[test]
    fn finds_a_cbdt_table_in_the_directory() {
        assert!(has_cbdt_table(&sfnt_with_tables(&[
            b"cmap", b"CBDT", b"CBLC"
        ])));
    }

    #[test]
    fn a_font_without_cbdt_is_rejected() {
        assert!(!has_cbdt_table(&sfnt_with_tables(&[b"COLR", b"CPAL"])));
        assert!(!has_cbdt_table(&[0, 1, 0, 0]));
    }

    /// An unknown family resolves to the same font as the system UI font.
    #[test]
    fn unknown_family_resolves_to_the_system_font() {
        let text_system = text_system();
        let system = text_system
            .font_id(&gpui::font(SYSTEM_UI_FONT))
            .expect("the system UI font resolves");
        let unknown = text_system
            .font_id(&gpui::font("Not An Installed Family"))
            .expect("an unknown family falls back to the system font");
        assert_eq!(unknown, system);
    }
}
