//! The faces, out of the APK and into the app's folder.
//!
//! An APK's assets are not files, and more than one crate reads a face by its
//! path (`dr_ui::fonts::locate`), so the first start of a build copies them
//! out. They stay in the APK as well: 72 MB twice, which a release would not
//! do.

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use android_activity::AndroidApp;

/// The folder that holds every face, written if it does not yet.
pub fn unpack(app: &AndroidApp, files: &Path) -> io::Result<PathBuf> {
    let dir = files.join("fonts");
    fs::create_dir_all(&dir)?;
    let assets = app.asset_manager();
    for face in dr_ui::fonts::FACES {
        let name = CString::new(format!("fonts/{face}"))?;
        let mut asset = assets.open(&name).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("the APK holds no fonts/{face}"),
            )
        })?;
        let to = dir.join(face);
        // A face is never edited in place: another one has another length.
        if fs::metadata(&to).is_ok_and(|m| m.len() == asset.length() as u64) {
            continue;
        }
        let part = dir.join(format!("{face}.part"));
        io::copy(&mut asset, &mut File::create(&part)?)?;
        fs::rename(&part, &to)?;
    }
    Ok(dir)
}
