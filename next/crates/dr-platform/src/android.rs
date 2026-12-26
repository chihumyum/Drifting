//! What Android does only for its Java side, which is the app's
//! (`app/drifting-android`): it is given here once, at start, before anything
//! asks for a secret or the clipboard.

use std::sync::OnceLock;

use crate::image_codec::{CodecError, Decoded, SystemFormat, check_size};
use crate::secrets::{Result, Seal, SecretError};

pub trait System: Seal {
    /// The HTML on the clipboard beside its plain text.
    fn clipboard_html(&self) -> Option<String>;
    /// Puts `html` beside the plain text on the clipboard.
    fn add_clipboard_html(&self, html: &str);
    /// A picture's size and its straight RGBA, upright, with no side longer
    /// than `side`; with 0 the size it has and no pixels. `None` when this
    /// Android has no decoder; an error's words when it refused the picture.
    fn picture(&self, bytes: &[u8], side: u32) -> std::result::Result<Option<Decoded>, String>;
}

static SYSTEM: OnceLock<Box<dyn System>> = OnceLock::new();

/// The app's way to the system. A second one is not taken.
pub fn set_system(system: impl System + 'static) {
    if SYSTEM.set(Box::new(system)).is_err() {
        tracing::warn!("Android's side was given twice");
    }
}

pub(crate) fn system() -> Option<&'static dyn System> {
    SYSTEM.get().map(Box::as_ref)
}

pub(crate) fn picture_size(
    bytes: &[u8],
    format: SystemFormat,
) -> std::result::Result<(u32, u32), CodecError> {
    let found = picture(bytes, format, 0)?;
    check_size(found.width, found.height)?;
    Ok((found.width, found.height))
}

/// Upright, with no side longer than `side`.
pub(crate) fn picture(
    bytes: &[u8],
    format: SystemFormat,
    side: u32,
) -> std::result::Result<Decoded, CodecError> {
    system()
        .ok_or(CodecError::Unavailable(format))?
        .picture(bytes, side)
        .map_err(CodecError::Invalid)?
        .ok_or(CodecError::Unavailable(format))
}

/// Seals through [`set_system`]'s; without one there is no store.
pub(crate) struct Keystore;

impl Seal for Keystore {
    fn seal(&self, plain: &[u8], owner: &str) -> Result<Vec<u8>> {
        system().ok_or(SecretError::Unsupported)?.seal(plain, owner)
    }
    fn unseal(&self, sealed: &[u8], owner: &str) -> Result<Option<Vec<u8>>> {
        system()
            .ok_or(SecretError::Unsupported)?
            .unseal(sealed, owner)
    }
}
