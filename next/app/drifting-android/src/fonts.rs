//! The faces, read where they lie in the APK.
//!
//! An APK's assets are no files, but `script/bundle-android` stores them
//! unpacked, so Android maps them straight out of it: nothing is copied out,
//! and only the pages with the glyphs drawn take memory.

use std::ffi::CString;
use std::io;

use android_activity::AndroidApp;

/// The coloured bitmaps of Noto Color Emoji. From Android 13 on the system's
/// own is in a format (COLR v1) that GPUI's glyph rasterizer does not draw.
const EMOJI: &str = "NotoColorEmoji.ttf";

fn read(app: &AndroidApp, face: &str) -> io::Result<&'static [u8]> {
    let name = CString::new(format!("fonts/{face}"))?;
    let asset = app.asset_manager().open(&name).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("the APK holds no fonts/{face}"),
        )
    })?;
    // Kept for the life of the process, as dr-ui keeps a mapped file: GPUI
    // reads the glyphs in place.
    Box::leak(Box::new(asset)).buffer()
}

/// Gives dr-ui its faces. Call it before `dr_ui::init`.
pub fn give(app: &AndroidApp) -> Result<(), String> {
    let mut faces = Vec::new();
    for face in dr_ui::fonts::FACES {
        faces.push((face, read(app, face).map_err(|e| e.to_string())?));
    }
    match read(app, EMOJI) {
        Ok(emoji) => faces.push((EMOJI, emoji)),
        Err(e) => eprintln!("emoji are boxes: {e}"),
    }
    dr_ui::fonts::give(faces)
}
