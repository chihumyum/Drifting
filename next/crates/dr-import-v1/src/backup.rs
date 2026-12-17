//! A 0.1 whole-library backup (`.drifting`, 0.1's `library_backup.rs`,
//! format version 1) as a 0.1 library the import reads (2026-12-17 作者定：
//! 0.1 的整库备份走 0.1 导入). dr-store checks and extracts the package
//! (`dr_store::backup::extract_legacy`) into a folder laid out as one 0.1
//! library root, its database at `databases/drifting-library.db` and its
//! asset files under `assets/`, which [`crate::locate::resolve`] takes as it
//! takes any other library root. The package is only read.

use std::path::Path;

use dr_store::backup::{LegacySummary, ProgressFn, extract_legacy};

use crate::locate::{DATABASE_DIRECTORY, DATABASE_FILE};

/// Where 0.1 keeps a library root's asset files.
const ASSETS_DIRECTORY: &str = "assets";

/// Checks the 0.1 backup at `package` and extracts it into `into`, a folder
/// that does not exist yet, as a 0.1 library root. On an error nothing is
/// left at `into`.
pub fn extract(
    package: &Path,
    into: &Path,
    progress: &mut ProgressFn<'_>,
) -> dr_store::Result<LegacySummary> {
    if into.exists() {
        return Err(dr_store::StoreError::Invalid {
            what: "0.1 backup folder",
            value: into.display().to_string(),
        });
    }
    std::fs::create_dir_all(into)?;
    let extracted = extract_legacy(
        package,
        &into.join(DATABASE_DIRECTORY).join(DATABASE_FILE),
        &into.join(ASSETS_DIRECTORY),
        progress,
    );
    if extracted.is_err() {
        let _ = std::fs::remove_dir_all(into);
    }
    extracted
}
