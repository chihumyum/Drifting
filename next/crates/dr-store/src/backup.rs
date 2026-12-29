//! Whole-library backups: one `.drifting` file (a ZIP) holding a standalone
//! SQLite snapshot of the library and every asset file its rows name. The
//! 0.1 client's package and restore rules (`crates/drifting-core/src/
//! library_backup.rs`), on the 0.2 library; this is format version 2.
//!
//! ```text
//! manifest.json                         format, versions, checksums, books
//! library.sqlite                        VACUUM INTO snapshot (deflated)
//! assets/<book>/<asset>/<variant>.<ext> as stored (not recompressed)
//! ```
//!
//! - **Export** ([`Library::export_backup`]) runs while the library is open:
//!   the snapshot is one consistent read on a connection of its own, so
//!   writers are not held up; asset files are copied afterwards (they are
//!   written once). An asset row whose file is absent on this device is
//!   counted, not fatal. The file appears at its destination only when
//!   complete.
//! - **Checking** ([`stage`]) extracts the whole package into
//!   `<library>/restore-staging/`, checks every checksum, that nothing else
//!   is in it, the database's integrity and migration record, and upgrades
//!   the database there if this build has newer migrations. It returns what
//!   the backup holds (for the confirmation) and touches nothing else; the
//!   library may stay open meanwhile. One staged backup at a time.
//! - **Replacing** ([`Library::restore_staged`]) needs the library closed.
//!   It saves the current library as a pre-restore backup first
//!   (`safety-snapshots/pre-restore/`, the newest three kept), adds the
//!   backup's asset files (removing none yet), starts a new epoch in the
//!   restored database (its peers must not write again under ids another
//!   replica already has) and only then replaces the database file. A crash
//!   or failure at any point leaves either the old or the new database, each
//!   with every asset file it names; before the replacement nothing of the
//!   current library has changed.
//! - **Clearing** what the replaced library alone used ([`clear_replaced`])
//!   comes last, once the restored one is open: only asset files the
//!   pre-restore backup holds as well, that no row of the restored library
//!   and no other copy in `safety-snapshots/` names. In any doubt they stay.
//! - A 0.1 backup (format version 1) is refused with [`LEGACY`]: it holds a
//!   0.1 database, which the 0.1 import (M10) reads. [`extract_legacy`]
//!   checks one as 0.1 did and extracts it for that import (2026-12-17
//!   作者定：0.1 的整库备份走 0.1 导入).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::asset::{Variant, reject_symlinks, sanitized_extension, sanitized_segment};
use crate::digest::{file_sha256, hex};
use crate::error::{Result, StoreError, is_damage};
use crate::file_io::{
    atomic_copy_capped, atomic_write, durable_replace_file, ensure_parent_directory,
    sync_directory, sync_file, temporary_sibling,
};
use crate::library::{LibraryOptions, LibraryPaths, take_lock};
use crate::migrate::{self, Durability, MIGRATIONS};
use crate::{Library, now_ms, random_u64};

pub const FORMAT: &str = "drifting-library-backup";
/// 1 was the 0.1 client's package.
pub const FORMAT_VERSION: u32 = 2;
pub const EXTENSION: &str = "drifting";

/// [`StoreError::Backup`] codes. Not a backup, damaged, or not what its
/// manifest says.
pub const INVALID: &str = "backup-invalid";
/// A backup made by Drifting 0.1: import it (M10) instead.
pub const LEGACY: &str = "backup-legacy";
/// Made by a newer Drifting (newer format or schema): update the app first.
pub const NEWER: &str = "backup-newer";
/// The progress callback asked to stop ([`Progress`]).
pub const CANCELLED: &str = "backup-cancelled";

/// What a backup operation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// Export: a consistent copy of the database (not counted in bytes).
    Snapshot,
    /// Export: writing the package (the database copy and asset files).
    Pack,
    /// Checking: extracting every file and checking its checksum.
    Extract,
    /// Checking: the database's integrity, and its upgrade when the backup
    /// is older (not counted in bytes).
    Verify,
    /// Restore: saving the current library first (as [`Step::Pack`]).
    SaveCurrent,
    /// Restore: copying the backup's asset files in.
    CopyAssets,
    /// Restore: replacing the database and opening it (not counted; no
    /// longer cancellable).
    Replace,
}

/// Where a backup operation is: the step, and bytes done of the step's
/// total (`total` is 0 for a step not counted in bytes). Reported at each
/// step's start, every [`REPORT_EVERY`] bytes and at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    pub done: u64,
    pub total: u64,
}

/// A progress callback: return `false` to cancel ([`CANCELLED`]). An export
/// or a check cancelled leaves nothing behind; a restore can be cancelled
/// until [`Step::Replace`], and the library is then as it was (asset files
/// already added stay: they are only ever added).
pub type ProgressFn<'a> = dyn FnMut(&Progress) -> bool + 'a;

/// Bytes between two reports within a step.
pub const REPORT_EVERY: u64 = 1024 * 1024;

struct Reporter<'a, 'b> {
    f: &'a mut ProgressFn<'b>,
    at: Progress,
    reported: u64,
    cancellable: bool,
}

impl<'a, 'b> Reporter<'a, 'b> {
    fn new(f: &'a mut ProgressFn<'b>) -> Self {
        Self {
            f,
            at: Progress {
                step: Step::Snapshot,
                done: 0,
                total: 0,
            },
            reported: 0,
            cancellable: true,
        }
    }

    fn emit(&mut self) -> Result<()> {
        self.reported = self.at.done;
        let go_on = (self.f)(&self.at);
        if !go_on && self.cancellable {
            return Err(bad(CANCELLED, "cancelled"));
        }
        Ok(())
    }

    fn step(&mut self, step: Step, total: u64) -> Result<()> {
        if step == Step::Replace {
            self.cancellable = false;
        }
        self.at = Progress {
            step,
            done: 0,
            total,
        };
        self.emit()
    }

    fn add(&mut self, n: u64) -> Result<()> {
        self.at.done += n;
        if self.at.done - self.reported >= REPORT_EVERY
            || (self.at.done >= self.at.total && self.reported < self.at.total)
        {
            return self.emit();
        }
        Ok(())
    }
}

fn is_cancelled(e: &StoreError) -> bool {
    matches!(e, StoreError::Backup { code, .. } if *code == CANCELLED)
}

/// Copy `from` to `to` through `out`, reporting each chunk.
fn copy_reporting(
    from: &mut impl Read,
    to: &mut impl Write,
    reporter: &mut Reporter<'_, '_>,
) -> Result<u64> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut copied = 0u64;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(copied),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        to.write_all(&buf[..n])?;
        copied += n as u64;
        reporter.add(n as u64)?;
    }
}

/// Pre-restore backups kept (the 0.1 number).
pub const PRE_RESTORE_KEPT: usize = 3;
pub const PRE_RESTORE_PREFIX: &str = "Drifting-pre-restore-";

const MANIFEST_PATH: &str = "manifest.json";
const DATABASE_PATH: &str = "library.sqlite";
const ASSETS_PREFIX: &str = "assets/";
const STAGED_MANIFEST: &str = "staged-manifest.json";
const STAGING_DIR: &str = "restore-staging";
const EXPORT_DIR: &str = "export-staging";
/// Beside an export's snapshot: where its package is being written.
const PARTIAL_NOTE: &str = "partial";
pub(crate) const PRE_RESTORE_DIR: &str = "pre-restore";
const MANIFEST_LIMIT: u64 = 64 * 1024 * 1024;
const DATABASE_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const ASSET_FILE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

fn bad(code: &'static str, detail: impl Into<String>) -> StoreError {
    StoreError::Backup {
        code,
        detail: detail.into(),
    }
}

/// `detail` about the backup, unless it is the disk that has no room.
fn unless_disk_full(e: rusqlite::Error, detail: &str) -> StoreError {
    let e = StoreError::from(e);
    if e.is_disk_full() {
        e
    } else {
        bad(INVALID, detail)
    }
}

/// One file in the package.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupFile {
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// A book in the backup: its id, how many documents it has, and the name the
/// exporting app gave (dr-store does not read documents).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupBook {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub documents: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupManifest {
    pub format: String,
    pub format_version: u32,
    pub app_version: String,
    pub created_at_ms: i64,
    pub library_id: String,
    /// Migrations applied in the packaged database.
    pub migrations: usize,
    pub database: BackupFile,
    pub books: Vec<BackupBook>,
    pub documents: u64,
    pub assets: Vec<BackupFile>,
    /// Asset files the rows name that were absent on the exporting device.
    pub missing_assets: u64,
}

/// Enough of any manifest to tell the format apart.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    format: String,
    format_version: u32,
}

/// What a backup holds (export result, and the confirmation before a
/// restore).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupSummary {
    pub created_at_ms: i64,
    pub app_version: String,
    pub library_id: String,
    pub books: Vec<BackupBook>,
    pub documents: u64,
    pub asset_files: u64,
    pub missing_assets: u64,
    pub package_bytes: u64,
    /// Migrations this build applied to the staged copy (0 after export).
    pub upgraded_migrations: usize,
    /// After an export: the documents that are not in it, because what the
    /// library holds of them cannot be read ([`Library::export_backup`]).
    pub unreadable: Vec<String>,
}

fn summary(m: &BackupManifest, package_bytes: u64, upgraded: usize) -> BackupSummary {
    BackupSummary {
        created_at_ms: m.created_at_ms,
        app_version: m.app_version.clone(),
        library_id: m.library_id.clone(),
        books: m.books.clone(),
        documents: m.documents,
        asset_files: m.assets.len() as u64,
        missing_assets: m.missing_assets,
        package_bytes,
        upgraded_migrations: upgraded,
        unreadable: Vec::new(),
    }
}

/// What a restore did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreOutcome {
    /// The current library saved before it was replaced (a `.drifting`
    /// package, or the raw database file when it could not be read); `None`
    /// when there was no library.
    pub pre_restore: Option<PathBuf>,
    pub summary: BackupSummary,
}

/// A checked backup extracted into the library's staging directory, ready
/// for [`Library::restore_staged`]. Dropping it removes the staged files (a
/// restore that was refused, say because the library is still open, can be
/// tried again until then).
#[derive(Debug)]
pub struct StagedBackup {
    root: PathBuf,
    dir: PathBuf,
    summary: BackupSummary,
    current_names: HashMap<String, String>,
}

impl StagedBackup {
    pub fn summary(&self) -> &BackupSummary {
        &self.summary
    }

    /// Labels the books of the library about to be replaced, for the manifest
    /// of its pre-restore backup ([`Library::export_backup`]'s `book_names`).
    pub fn name_current(&mut self, book_names: HashMap<String, String>) {
        self.current_names = book_names;
    }

    /// Remove the staged files now.
    pub fn discard(self) {}
}

/// The staged backups of this process ([`clear_interrupted`] leaves them).
static STAGED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn staged_here() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    STAGED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Removes what an export or a restore was writing when the App was killed:
/// copies of the whole library nobody will finish or find. Called with the
/// library's lock held, as it opens.
pub(crate) fn clear_interrupted(paths: &LibraryPaths) {
    let mut cleared = 0usize;
    let exports = paths.root.join(EXPORT_DIR);
    for note in entries(&exports) {
        // The package itself was being written where the author wanted it.
        if note.extension().is_some_and(|e| e == PARTIAL_NOTE)
            && let Ok(partial) = fs::read_to_string(&note)
        {
            let partial = PathBuf::from(partial);
            if is_partial(&partial) && fs::remove_file(&partial).is_ok() {
                cleared += 1;
            }
        }
    }
    cleared += usize::from(fs::remove_dir_all(&exports).is_ok());
    for saved in entries(&paths.safety_snapshots.join(PRE_RESTORE_DIR)) {
        let ours = saved
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&format!(".{PRE_RESTORE_PREFIX}")));
        if ours && is_partial(&saved) && fs::remove_file(&saved).is_ok() {
            cleared += 1;
        }
    }
    let staging = paths.root.join(STAGING_DIR);
    let live = staged_here();
    for staged in entries(&staging) {
        if !live.contains(&staged) && fs::remove_dir_all(&staged).is_ok() {
            cleared += 1;
        }
    }
    drop(live);
    let _ = fs::remove_dir(&staging);
    if cleared > 0 {
        log::info!("removed what {cleared} interrupted backups or restores left");
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
        .unwrap_or_default()
}

/// A name [`temporary_sibling`] gives.
fn is_partial(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.') && n.ends_with(".part"))
}

impl Drop for StagedBackup {
    fn drop(&mut self) {
        staged_here().retain(|dir| *dir != self.dir);
        let _ = fs::remove_dir_all(&self.dir);
        // The staging directory itself, once empty.
        let _ = fs::remove_dir(self.root.join(STAGING_DIR));
    }
}

fn token() -> String {
    format!("{:013}-{:016x}", now_ms(), random_u64())
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| StoreError::invalid("path", path.display().to_string()))
}

/// `assets/<book>/<asset>/<variant>.<ext>` with segments already in their
/// stored (sanitized) form; anything else is not a package path.
fn asset_relative_path(path: &str) -> Option<(&str, &str, &str)> {
    let rest = path.strip_prefix(ASSETS_PREFIX)?;
    let mut parts = rest.split('/');
    let (book, asset, file) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let canonical = |s: &str| sanitized_segment(s).is_ok_and(|c| c == s);
    let (variant, ext) = file.split_once('.')?;
    let file_ok =
        Variant::parse(variant).is_some() && sanitized_extension(ext).is_ok_and(|e| e == ext);
    (canonical(book) && canonical(asset) && file_ok).then_some((book, asset, file))
}

struct HashingWriter<W> {
    inner: W,
    hasher: Sha256,
    size: u64,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.size += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn add_file<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    name: &str,
    source: &Path,
    method: CompressionMethod,
    reporter: &mut Reporter<'_, '_>,
) -> Result<BackupFile> {
    let mut file = File::open(source)?;
    let len = file.metadata()?.len();
    let options = SimpleFileOptions::default()
        .compression_method(method)
        .large_file(len >= u64::from(u32::MAX));
    zip.start_file(name, options)
        .map_err(|e| StoreError::invalid("backup file", e.to_string()))?;
    let mut out = HashingWriter {
        inner: &mut *zip,
        hasher: Sha256::new(),
        size: 0,
    };
    copy_reporting(&mut file, &mut out, reporter)?;
    Ok(BackupFile {
        path: name.to_string(),
        sha256: hex(&out.hasher.finalize()),
        size_bytes: out.size,
    })
}

/// Write the package for the database snapshot at `snapshot` and the asset
/// files under `assets_root` to `destination`, which appears complete or
/// not at all.
fn write_package(
    snapshot: &Path,
    assets_root: &Path,
    destination: &Path,
    app_version: &str,
    book_names: &HashMap<String, String>,
    (reporter, step): (&mut Reporter<'_, '_>, Step),
) -> Result<(BackupManifest, u64)> {
    type AssetRow = (String, String, String, String);
    let (migrations, library_id, books, documents, rows) = {
        let conn = Connection::open_with_flags(snapshot, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        // Counted, not checked against this build: a library a newer build
        // migrated can still be saved.
        let migrations: i64 =
            conn.query_row("SELECT count(*) FROM schema_migration", [], |r| r.get(0))?;
        let migrations = migrations as usize;
        let library_id: String = conn
            .query_row(
                "SELECT value FROM library_meta WHERE key = 'library_id'",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let books: Vec<BackupBook> = conn
            .prepare(
                "SELECT book_id, count(*) FROM loro_doc WHERE book_id IS NOT NULL
                 GROUP BY book_id ORDER BY book_id",
            )?
            .query_map([], |r| {
                let id: String = r.get(0)?;
                Ok(BackupBook {
                    name: book_names.get(&id).cloned(),
                    id,
                    documents: r.get::<_, i64>(1)? as u64,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let documents: i64 = conn.query_row("SELECT count(*) FROM loro_doc", [], |r| r.get(0))?;
        let rows: Vec<AssetRow> = conn
            .prepare(
                "SELECT book_id, asset_id, variant, ext FROM asset
                 ORDER BY book_id, asset_id, variant",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        (migrations, library_id, books, documents as u64, rows)
    };
    // Which files go in, and how many bytes in all, before writing any.
    let mut missing_assets = 0u64;
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut total = fs::metadata(snapshot)?.len();
    for (book, asset, variant, ext) in &rows {
        let (Ok(book), Ok(asset), Ok(ext)) = (
            sanitized_segment(book),
            sanitized_segment(asset),
            sanitized_extension(ext),
        ) else {
            missing_assets += 1;
            continue;
        };
        let name = format!("{variant}.{ext}");
        let file = assets_root.join(&book).join(&asset).join(&name);
        reject_symlinks(assets_root, &book, &asset, Some(&file))?;
        match fs::symlink_metadata(&file) {
            Ok(m) if m.is_file() => total += m.len(),
            Ok(_) => {
                missing_assets += 1;
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                missing_assets += 1;
                continue;
            }
            Err(e) => return Err(e.into()),
        }
        files.push((format!("{ASSETS_PREFIX}{book}/{asset}/{name}"), file));
    }
    ensure_parent_directory(destination)?;
    let temporary = temporary_sibling(destination)?;
    let note = snapshot.with_extension(PARTIAL_NOTE);
    let written = (|| -> Result<BackupManifest> {
        fs::write(&note, utf8(&temporary)?)?;
        reporter.step(step, total)?;
        let mut zip = ZipWriter::new(File::create(&temporary)?);
        let database = add_file(
            &mut zip,
            DATABASE_PATH,
            snapshot,
            CompressionMethod::Deflated,
            reporter,
        )?;
        let mut assets = Vec::new();
        for (path, file) in &files {
            match add_file(&mut zip, path, file, CompressionMethod::Stored, reporter) {
                Ok(f) => assets.push(f),
                // Deleted since it was counted.
                Err(StoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                    missing_assets += 1;
                }
                Err(e) => return Err(e),
            }
        }
        let manifest = BackupManifest {
            format: FORMAT.into(),
            format_version: FORMAT_VERSION,
            app_version: app_version.into(),
            created_at_ms: now_ms(),
            library_id,
            migrations,
            database,
            books,
            documents,
            assets,
            missing_assets,
        };
        let bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| StoreError::invalid("backup manifest", e.to_string()))?;
        zip.start_file(MANIFEST_PATH, SimpleFileOptions::default())
            .map_err(|e| StoreError::invalid("backup file", e.to_string()))?;
        zip.write_all(&bytes)?;
        let file = zip
            .finish()
            .map_err(|e| StoreError::invalid("backup file", e.to_string()))?;
        file.sync_all()?;
        drop(file);
        durable_replace_file(&temporary, destination)?;
        Ok(manifest)
    })();
    let _ = fs::remove_file(&note);
    match written {
        Ok(manifest) => Ok((manifest, fs::metadata(destination)?.len())),
        Err(e) => {
            let _ = fs::remove_file(&temporary);
            Err(e)
        }
    }
}

/// A consistent copy of the database at `db` (any connection may be writing
/// meanwhile), at `out`.
fn snapshot_database(db: &Path, out: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute("VACUUM INTO ?1", [utf8(out)?])?;
    Ok(())
}

/// `VACUUM INTO` also says "full" of a library whose damaged page names
/// another one past any end; whether the library is sound tells that from a
/// disk without room.
fn full_of_damage(db: &Path, e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull)
        && Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)))
            .is_ok_and(|found| found != "ok")
}

/// Which rows of a table [`copy_rows`] copies, and from which end.
#[derive(Clone, Copy)]
enum Rows<'a> {
    All,
    /// From the last document back.
    Backwards,
    Of(&'a str),
}

/// Copies rows of `table` from `from` to `to`, up to the first that cannot
/// be read. Two connections, not one with the other file attached: once
/// SQLite has met a damaged page it refuses the rest of that connection's
/// transaction, so `from` begins another ([`read_on`]).
fn copy_rows(
    from: &Connection,
    to: &Connection,
    table: &str,
    columns: &[String],
    which: Rows<'_>,
) -> Result<()> {
    let list = columns.join(", ");
    let clause = match which {
        Rows::All => "",
        Rows::Backwards => "ORDER BY doc_id DESC",
        Rows::Of(_) => "WHERE doc_id = ?1",
    };
    let mut read = from.prepare(&format!("SELECT {list} FROM {table} {clause}"))?;
    let marks = vec!["?"; columns.len()].join(", ");
    let mut write = to.prepare(&format!(
        "INSERT OR REPLACE INTO {table} ({list}) VALUES ({marks})"
    ))?;
    let mut rows = match which {
        Rows::Of(doc) => read.query([doc])?,
        _ => read.query([])?,
    };
    while let Some(row) = rows.next()? {
        let values = (0..columns.len())
            .map(|i| row.get::<_, rusqlite::types::Value>(i))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        write.execute(rusqlite::params_from_iter(values))?;
    }
    Ok(())
}

/// How many rows of `table` each document has. Reads no page past a row's
/// key.
fn rows_of_docs(conn: &Connection, table: &str) -> Result<HashMap<String, i64>> {
    Ok(conn
        .prepare(&format!(
            "SELECT doc_id, count(*) FROM {table} GROUP BY doc_id"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The documents whose stored bytes are not what was written, though SQLite
/// gives them: a damaged page that ends a long value names no other page,
/// so nothing but the bytes' own checksum tells.
fn unsound_docs(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut unsound = BTreeSet::new();
    for table in ["loro_snapshot", "loro_update"] {
        let mut read = conn.prepare(&format!("SELECT doc_id, bytes FROM {table}"))?;
        let mut rows = read.query([])?;
        while let Some(row) = rows.next()? {
            let bytes: Vec<u8> = row.get(1)?;
            if let Err(e) = loro::LoroDoc::decode_import_blob_meta(&bytes, true) {
                let doc: String = row.get(0)?;
                log::error!("{doc} is damaged in {table}: {e}");
                unsound.insert(doc);
            }
        }
    }
    Ok(unsound)
}

/// [`snapshot_database`], unless a document in it cannot be read.
fn snapshot_sound(db: &Path, out: &Path) -> Result<bool> {
    snapshot_database(db, out)?;
    let conn = Connection::open_with_flags(out, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(unsound_docs(&conn)?.is_empty())
}

fn read_on(from: &Connection) -> Result<()> {
    Ok(from.execute_batch("ROLLBACK; BEGIN")?)
}

/// What can be read of a library with damaged pages, at `out`: a new
/// database of this build's schema with every row the old one gives, and
/// the documents it does not give all of, which are left out whole (their
/// ids are returned). The search index and the other derived tables stay
/// empty: the library that opens the copy builds them again.
fn snapshot_readable(db: &Path, out: &Path, app_version: &str) -> Result<Vec<String>> {
    const DERIVED: [&str; 4] = [
        "index_state",
        "block_index",
        "reference",
        "schema_migration",
    ];
    let snapshots = out.with_extension("migrate");
    let made = migrate::open_database(
        out,
        &snapshots,
        app_version,
        Durability::Full,
        MIGRATIONS,
        None,
    );
    let _ = fs::remove_dir_all(&snapshots);
    let (conn, _) = made?;
    let from = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    from.busy_timeout(std::time::Duration::from_secs(5))?;
    from.execute_batch("BEGIN")?;
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'block_fts%'",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.execute_batch("BEGIN")?;
    let mut lost: BTreeSet<String> = BTreeSet::new();
    let of_docs: Vec<&String> = tables
        .iter()
        .filter(|t| !DERIVED.contains(&t.as_str()))
        .collect();
    let mut by_doc = Vec::new();
    for table in of_docs {
        let columns: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let keyed = columns.iter().any(|c| c == "doc_id");
        if keyed {
            by_doc.push(table);
        }
        let copy = |which| match copy_rows(&from, &conn, table, &columns, which) {
            Ok(()) => Ok(true),
            Err(StoreError::Sqlite(e)) if is_damage(&e) => {
                log::error!("a damaged page in {table}: {e}");
                read_on(&from).map(|()| false)
            }
            Err(e) => Err(e),
        };
        if copy(Rows::All)? || !keyed {
            continue;
        }
        // Finding a row by its key can read the damaged one on the way, and
        // reading in order stops there: so from both ends, and one by one
        // only what lies between two damaged rows.
        copy(Rows::Backwards)?;
        let all = rows_of_docs(&from, table)?;
        let mut have = rows_of_docs(&conn, table)?;
        for (doc, rows) in &all {
            if have.get(doc) != Some(rows) {
                copy(Rows::Of(doc))?;
            }
        }
        have = rows_of_docs(&conn, table)?;
        lost.extend(
            all.into_iter()
                .filter(|(doc, rows)| have.get(doc) != Some(rows))
                .map(|(doc, _)| doc),
        );
    }
    lost.extend(unsound_docs(&conn)?);
    for table in by_doc {
        for doc in &lost {
            conn.execute(&format!("DELETE FROM {table} WHERE doc_id = ?1"), [doc])?;
        }
    }
    conn.execute_batch("COMMIT")?;
    // One file, nothing beside it.
    let _: String = conn.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))?;
    drop(conn);
    migrate::remove_sidecars(out)?;
    Ok(lost.into_iter().collect())
}

impl Library {
    /// Write a backup of the whole library to `destination` (the author picks
    /// it; `.drifting` by convention), while the library stays in use.
    ///
    /// A document whose stored bytes cannot be read does not keep the others
    /// out of the backup: the package holds everything else, and
    /// [`BackupSummary::unreadable`] names it.
    /// `book_names` labels the books in the manifest for the restore
    /// confirmation (the app knows the titles; dr-store does not).
    pub fn export_backup(
        &self,
        destination: &Path,
        book_names: &HashMap<String, String>,
    ) -> Result<BackupSummary> {
        self.export_backup_with(destination, book_names, &mut |_| true)
    }

    /// [`Self::export_backup`], reporting [`Progress`] ([`Step::Snapshot`],
    /// [`Step::Pack`]); cancelled, nothing is left at `destination`.
    pub fn export_backup_with(
        &self,
        destination: &Path,
        book_names: &HashMap<String, String>,
        progress: &mut ProgressFn<'_>,
    ) -> Result<BackupSummary> {
        let mut reporter = Reporter::new(progress);
        let paths = self.paths();
        let dir = paths.root.join(EXPORT_DIR);
        fs::create_dir_all(&dir)?;
        let snapshot = dir.join(format!("{}.sqlite", token()));
        let result = reporter
            .step(Step::Snapshot, 0)
            .and_then(|()| match snapshot_sound(&paths.db, &snapshot) {
                Ok(true) => Ok(Vec::new()),
                Err(StoreError::Sqlite(e)) if !is_damage(&e) && !full_of_damage(&paths.db, &e) => {
                    Err(e.into())
                }
                Ok(false) | Err(StoreError::Sqlite(_)) => {
                    log::error!("the library has damaged pages; a backup of the rest");
                    let _ = fs::remove_file(&snapshot);
                    snapshot_readable(&paths.db, &snapshot, &self.options().app_version)
                }
                Err(e) => Err(e),
            })
            .and_then(|unreadable| {
                let written = write_package(
                    &snapshot,
                    &paths.assets,
                    destination,
                    &self.options().app_version,
                    book_names,
                    (&mut reporter, Step::Pack),
                )?;
                Ok((written, unreadable))
            });
        let _ = fs::remove_file(&snapshot);
        let _ = migrate::remove_sidecars(&snapshot);
        let _ = fs::remove_dir(&dir);
        let ((manifest, size), unreadable) = result?;
        Ok(BackupSummary {
            unreadable,
            ..summary(&manifest, size, 0)
        })
    }

    /// Replace the library in `root` with a staged backup ([`stage`]) and
    /// open it. The library must be closed (in this process and every
    /// other). The current library is saved as a pre-restore backup first;
    /// on any error before the replacement it is left exactly as it was.
    pub fn restore_staged(
        root: impl Into<PathBuf>,
        staged: &StagedBackup,
        options: LibraryOptions,
    ) -> Result<(Library, RestoreOutcome)> {
        Self::restore_staged_with(root, staged, options, &mut |_| true)
    }

    /// [`Self::restore_staged`], reporting [`Progress`]
    /// ([`Step::SaveCurrent`], [`Step::CopyAssets`], [`Step::Replace`]);
    /// cancellable until [`Step::Replace`], the library then as it was.
    pub fn restore_staged_with(
        root: impl Into<PathBuf>,
        staged: &StagedBackup,
        options: LibraryOptions,
        progress: &mut ProgressFn<'_>,
    ) -> Result<(Library, RestoreOutcome)> {
        let mut reporter = Reporter::new(progress);
        let paths = LibraryPaths::new(root);
        if fs::canonicalize(&paths.root)? != fs::canonicalize(&staged.root)? {
            return Err(StoreError::invalid(
                "staged backup",
                "it was staged for another library",
            ));
        }
        let lock = take_lock(&paths)?;
        let gone = || bad(INVALID, "the staged backup is gone; choose the file again");
        let manifest: BackupManifest = fs::read(staged.dir.join(STAGED_MANIFEST))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(gone)?;
        let candidate = staged.dir.join(DATABASE_PATH);
        {
            let conn = Connection::open_with_flags(&candidate, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(|_| gone())?;
            let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if check != "ok" || migrate::applied_count(&conn, MIGRATIONS)? != MIGRATIONS.len() {
                return Err(gone());
            }
            // A new epoch before the copy takes the library's place: the
            // backup's peers must never write again.
            conn.execute(
                "INSERT INTO library_meta (key, value) VALUES ('epoch', ?1)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [format!("{:016x}", random_u64())],
            )?;
        }
        sync_file(&candidate)?;
        let (pre_restore, log) = save_pre_restore(&paths, staged, &options, &mut reporter)?;
        merge_assets(&staged.dir, &paths.assets, &manifest, &mut reporter)?;
        reporter.step(Step::Replace, 0)?;
        // What the log holds of a database that does not open is kept, and
        // must not stop the replacement.
        if let Some(log) = log {
            fs::remove_file(log)?;
        }
        migrate::remove_sidecars(&paths.db)?;
        durable_replace_file(&candidate, &paths.db)?;
        let summary = staged.summary.clone();
        let _ = fs::remove_dir_all(&staged.dir);
        let library = Self::open_locked(paths, options, MIGRATIONS, lock)?;
        // Nobody else has the library yet, so nothing is being added to it.
        if let Some(saved) = &pre_restore {
            match clear_replaced(&library, saved) {
                Ok(0) => {}
                Ok(n) => log::info!("{n} assets only the replaced library used were cleared"),
                Err(e) => log::warn!("the replaced library's asset files stay: {e}"),
            }
        }
        Ok((
            library,
            RestoreOutcome {
                pre_restore,
                summary,
            },
        ))
    }

    /// The pre-restore backups of the library in `root`, newest first (each
    /// can be staged and restored like any backup).
    pub fn pre_restore_backups(root: impl Into<PathBuf>) -> Result<Vec<PathBuf>> {
        let dir = Library::pre_restore_dir(root);
        let mut found = match fs::read_dir(&dir) {
            Ok(entries) => entries
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    (name.starts_with(PRE_RESTORE_PREFIX) && e.file_type().ok()?.is_file())
                        .then_some((name, e.path()))
                })
                .collect::<Vec<_>>(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        // Names carry a zero-padded millisecond time: they sort by age.
        found.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(found.into_iter().map(|(_, p)| p).collect())
    }

    /// The folder the pre-restore backups of the library in `root` are kept
    /// in (Settings' 「打开恢复前副本」 opens it); it may not exist yet.
    pub fn pre_restore_dir(root: impl Into<PathBuf>) -> PathBuf {
        LibraryPaths::new(root)
            .safety_snapshots
            .join(PRE_RESTORE_DIR)
    }
}

/// Save the closed library in `paths` as a pre-restore package; when its
/// database cannot be read (the reason to restore, often), copy the raw
/// database file and its log instead, and when it is missing the log alone.
/// Returns what was saved, and the log a copy was made of. Keeps the newest
/// [`PRE_RESTORE_KEPT`].
fn save_pre_restore(
    paths: &LibraryPaths,
    staged: &StagedBackup,
    options: &LibraryOptions,
    reporter: &mut Reporter<'_, '_>,
) -> Result<(Option<PathBuf>, Option<PathBuf>)> {
    let wal = paths.db.with_file_name("library.sqlite-wal");
    let has_bytes = |p: &Path| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0);
    let dir = paths.safety_snapshots.join(PRE_RESTORE_DIR);
    let stamp = format!("{PRE_RESTORE_PREFIX}{:016}", now_ms());
    if !has_bytes(&paths.db) {
        // The database is missing and its log is not: the last words are in
        // there, and the restore removes it.
        if has_bytes(&wal) {
            fs::create_dir_all(&dir)?;
            let kept = dir.join(format!("{stamp}.sqlite-wal"));
            atomic_copy_capped(&wal, &kept, DATABASE_LIMIT)?;
            retain_pre_restore(&dir)?;
            return Ok((Some(kept), Some(wal)));
        }
        return Ok((None, None));
    }
    fs::create_dir_all(&dir)?;
    let snapshot = staged.dir.join("pre-restore.sqlite");
    let package = dir.join(format!("{stamp}.{EXTENSION}"));
    let packaged = (|| -> Result<()> {
        let conn = migrate::open_connection(&paths.db, options.durability)?;
        // Everything committed is in the file before it is replaced.
        migrate::checkpoint_truncate(&conn)?;
        drop(conn);
        snapshot_database(&paths.db, &snapshot)?;
        write_package(
            &snapshot,
            &paths.assets,
            &package,
            &options.app_version,
            &staged.current_names,
            (&mut *reporter, Step::SaveCurrent),
        )
        .map(|_| ())
    })();
    let _ = fs::remove_file(&snapshot);
    let mut log = None;
    let saved = match packaged {
        Ok(()) => package,
        Err(e) if is_cancelled(&e) => return Err(e),
        Err(e) => {
            log::warn!(
                "the current library could not be packaged before a restore ({e}); keeping its raw database"
            );
            let raw = dir.join(format!("{stamp}.sqlite"));
            reporter.step(Step::SaveCurrent, 0)?;
            atomic_copy_capped(&paths.db, &raw, DATABASE_LIMIT)?;
            if wal.is_file() {
                atomic_copy_capped(
                    &wal,
                    &raw.with_file_name(format!("{stamp}.sqlite-wal")),
                    DATABASE_LIMIT,
                )?;
                log = Some(wal);
            }
            raw
        }
    };
    retain_pre_restore(&dir)?;
    Ok((Some(saved), log))
}

fn retain_pre_restore(dir: &Path) -> Result<()> {
    let mut stamps: Vec<String> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| {
            let rest = n.strip_prefix(PRE_RESTORE_PREFIX)?;
            Some(rest.get(..16)?.to_string())
        })
        .collect();
    stamps.sort();
    stamps.dedup();
    let old: HashSet<String> = stamps
        .iter()
        .rev()
        .skip(PRE_RESTORE_KEPT)
        .cloned()
        .collect();
    for e in fs::read_dir(dir)?.filter_map(|e| e.ok()) {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        let stamp = name
            .strip_prefix(PRE_RESTORE_PREFIX)
            .and_then(|r| r.get(..16));
        if stamp.is_some_and(|s| old.contains(s)) {
            fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

/// Copy the staged asset files into the asset store without removing
/// anything. Asset ids are immutable, so an existing derivative is kept and
/// an existing source replaced only when it no longer matches the backup.
fn merge_assets(
    staging: &Path,
    assets_root: &Path,
    manifest: &BackupManifest,
    reporter: &mut Reporter<'_, '_>,
) -> Result<()> {
    reporter.step(
        Step::CopyAssets,
        manifest.assets.iter().map(|a| a.size_bytes).sum(),
    )?;
    if manifest.assets.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(assets_root)?;
    let mut touched = HashSet::new();
    for asset in &manifest.assets {
        let (book, id, file) = asset_relative_path(&asset.path)
            .ok_or_else(|| bad(INVALID, format!("invalid staged asset path {}", asset.path)))?;
        let target = assets_root.join(book).join(id).join(file);
        reject_symlinks(assets_root, book, id, Some(&target))?;
        match fs::symlink_metadata(&target) {
            Ok(m) if !m.is_file() => {
                return Err(StoreError::Asset(format!(
                    "{} is in the way of a restored asset file",
                    target.display()
                )));
            }
            Ok(_) => {
                let keep = !file.starts_with("source.")
                    || file_sha256(&target)
                        .is_ok_and(|(sha, size)| sha == asset.sha256 && size == asset.size_bytes);
                if keep {
                    reporter.add(asset.size_bytes)?;
                    continue;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        atomic_copy_capped(&staging.join(&asset.path), &target, ASSET_FILE_LIMIT)?;
        touched.insert(book.to_string());
        reporter.add(asset.size_bytes)?;
    }
    for book in touched {
        let _ = sync_directory(&assets_root.join(book));
    }
    sync_directory(assets_root)?;
    Ok(())
}

/// An asset, by the names of its two directories, without regard to case (as
/// the disk may have none).
type AssetKey = (String, String);

fn asset_key(book: &str, asset: &str) -> AssetKey {
    (book.to_lowercase(), asset.to_lowercase())
}

/// The assets the database on `conn` has rows of.
fn asset_rows(conn: &Connection) -> Result<HashSet<AssetKey>> {
    let mut read = conn.prepare("SELECT DISTINCT book_id, asset_id FROM asset")?;
    let rows = read.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut keys = HashSet::new();
    for row in rows {
        let (book, asset) = row?;
        keys.insert(asset_key(
            &sanitized_segment(&book)?,
            &sanitized_segment(&asset)?,
        ));
    }
    Ok(keys)
}

/// What the bare databases kept under `dir` (migration snapshots, a library
/// set aside or copied raw before a restore) have rows of: they hold no asset
/// files of their own. An error when one of them cannot be read whole.
fn asset_rows_of_copies(dir: &Path, keys: &mut HashSet<AssetKey>) -> Result<()> {
    let unknown = |path: &Path| StoreError::invalid("kept copy", path.display().to_string());
    let listed = match fs::read_dir(dir) {
        Ok(listed) => listed,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for entry in listed {
        let entry = entry?;
        let (path, kind) = (entry.path(), entry.file_type()?);
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(|| unknown(&path))?;
        if kind.is_dir() {
            asset_rows_of_copies(&path, keys)?;
            continue;
        }
        if !kind.is_file() {
            return Err(unknown(&path));
        }
        // A backup has its own asset files; a receipt names a snapshot here.
        let own = [EXTENSION, "json"].iter().any(|ext| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        });
        if own || name.starts_with('.') || name.ends_with("-shm") || entry.metadata()?.len() == 0 {
            continue;
        }
        // A log is read with its database only by changing what is here.
        if name.ends_with("-wal") || name.ends_with("-journal") {
            return Err(unknown(&path));
        }
        let mut uri = String::from("file:");
        for byte in utf8(&path)?.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => {
                    uri.push(char::from(byte))
                }
                _ => uri.push_str(&format!("%{byte:02X}")),
            }
        }
        uri.push_str("?immutable=1");
        let conn = Connection::open_with_flags(
            uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?;
        keys.extend(asset_rows(&conn)?);
    }
    Ok(())
}

/// Delete the asset files only the library a restore replaced used: those of
/// assets in `saved`, its pre-restore backup, that neither the restored
/// `library` nor any other copy kept beside it has a row of. An asset's
/// directory goes only when each file in it is in `saved` too; files nothing
/// had a row of are not in `saved`, and stay. How many assets went.
fn clear_replaced(library: &Library, saved: &Path) -> Result<usize> {
    // The raw database: it has no asset files of its own.
    if saved.extension().and_then(|e| e.to_str()) != Some(EXTENSION) {
        return Ok(0);
    }
    let paths = library.paths();
    let mut used = asset_rows(&library.reader())?;
    let mut archive = ZipArchive::new(File::open(saved)?)
        .map_err(|e| StoreError::invalid("pre-restore backup", e.to_string()))?;
    let manifest: BackupManifest = serde_json::from_slice(&manifest_bytes(&mut archive)?)
        .map_err(|e| StoreError::invalid("pre-restore backup", e.to_string()))?;
    let mut held: HashMap<(&str, &str), HashMap<&str, u64>> = HashMap::new();
    for file in &manifest.assets {
        let Some((book, asset, name)) = asset_relative_path(&file.path) else {
            continue;
        };
        let kept = archive
            .by_name(&file.path)
            .is_ok_and(|entry| entry.size() == file.size_bytes);
        if kept && !used.contains(&asset_key(book, asset)) {
            held.entry((book, asset))
                .or_default()
                .insert(name, file.size_bytes);
        }
    }
    if held.is_empty() {
        return Ok(0);
    }
    asset_rows_of_copies(&paths.safety_snapshots, &mut used)?;
    let mut cleared = 0;
    for ((book, asset), files) in held {
        if used.contains(&asset_key(book, asset)) {
            continue;
        }
        let dir = paths.assets.join(book).join(asset);
        reject_symlinks(&paths.assets, book, asset, None)?;
        let all_held = match fs::read_dir(&dir) {
            Ok(mut entries) => entries.all(|entry| {
                entry.is_ok_and(|entry| {
                    let size = entry
                        .file_name()
                        .to_str()
                        .and_then(|n| files.get(n))
                        .copied();
                    entry
                        .metadata()
                        .is_ok_and(|m| m.is_file() && Some(m.len()) == size)
                })
            }),
            Err(_) => false,
        };
        if all_held {
            library.delete_asset_files(book, asset)?;
            cleared += 1;
        }
    }
    Ok(cleared)
}

/// Check the backup at `package` and extract it into `root`'s staging
/// directory (replacing an earlier staged backup), upgrading its database
/// to this build's schema there. Nothing else changes; the library may be
/// open. Errors are [`StoreError::Backup`] (codes [`INVALID`], [`LEGACY`],
/// [`NEWER`]) or I/O.
pub fn stage(root: impl Into<PathBuf>, package: &Path, app_version: &str) -> Result<StagedBackup> {
    stage_with(root, package, app_version, &mut |_| true)
}

/// [`stage`], reporting [`Progress`] ([`Step::Extract`], [`Step::Verify`]);
/// cancelled, nothing is left staged.
pub fn stage_with(
    root: impl Into<PathBuf>,
    package: &Path,
    app_version: &str,
    progress: &mut ProgressFn<'_>,
) -> Result<StagedBackup> {
    let mut reporter = Reporter::new(progress);
    let root = root.into();
    let base = root.join(STAGING_DIR);
    match fs::remove_dir_all(&base) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let dir = base.join(token());
    fs::create_dir_all(&dir)?;
    match stage_into(package, &dir, app_version, &mut reporter) {
        Ok(summary) => {
            staged_here().push(dir.clone());
            Ok(StagedBackup {
                root,
                dir,
                summary,
                current_names: HashMap::new(),
            })
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&base);
            Err(e)
        }
    }
}

/// Whether `file` is a backup of a whole library, this client's or 0.1's.
pub fn is_backup(file: &Path) -> bool {
    File::open(file)
        .ok()
        .and_then(|file| ZipArchive::new(file).ok())
        .and_then(|mut archive| manifest_bytes(&mut archive).ok())
        .and_then(|bytes| serde_json::from_slice::<Header>(&bytes).ok())
        .is_some_and(|header| header.format == FORMAT)
}

/// The package's `manifest.json`, within [`MANIFEST_LIMIT`].
fn manifest_bytes<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<Vec<u8>> {
    let not_a_backup = || bad(INVALID, "the file is not a Drifting library backup");
    let mut entry = archive.by_name(MANIFEST_PATH).map_err(|_| not_a_backup())?;
    if entry.size() > MANIFEST_LIMIT {
        return Err(bad(INVALID, "the backup manifest is too large"));
    }
    let mut bytes = Vec::new();
    (&mut entry)
        .take(MANIFEST_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| not_a_backup())?;
    Ok(bytes)
}

fn read_manifest<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<BackupManifest> {
    let not_a_backup = || bad(INVALID, "the file is not a Drifting library backup");
    let bytes = manifest_bytes(archive)?;
    let header: Header = serde_json::from_slice(&bytes).map_err(|_| not_a_backup())?;
    if header.format != FORMAT {
        return Err(not_a_backup());
    }
    match header.format_version {
        1 => {
            return Err(bad(
                LEGACY,
                "a backup made by Drifting 0.1; import it instead",
            ));
        }
        FORMAT_VERSION => {}
        v if v > FORMAT_VERSION => {
            return Err(bad(
                NEWER,
                format!("backup format {v} is newer than this build's {FORMAT_VERSION}"),
            ));
        }
        v => return Err(bad(INVALID, format!("unknown backup format {v}"))),
    }
    let manifest: BackupManifest = serde_json::from_slice(&bytes)
        .map_err(|e| bad(INVALID, format!("the backup manifest is unreadable: {e}")))?;
    if manifest.database.path != DATABASE_PATH || manifest.database.size_bytes > DATABASE_LIMIT {
        return Err(bad(INVALID, "the backup's database entry is invalid"));
    }
    let mut paths = HashSet::new();
    for asset in &manifest.assets {
        if asset_relative_path(&asset.path).is_none()
            || asset.size_bytes > ASSET_FILE_LIMIT
            || !paths.insert(asset.path.as_str())
        {
            return Err(bad(INVALID, format!("invalid asset path {}", asset.path)));
        }
    }
    Ok(manifest)
}

/// A 0.1 backup's manifest (`crates/drifting-core/src/library_backup.rs`,
/// format version 1).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LegacyManifest {
    format: String,
    format_version: u32,
    app_version: String,
    created_at_ms: u64,
    database: BackupFile,
    projects: Vec<LegacyProject>,
    assets: Vec<BackupFile>,
    #[allow(dead_code)]
    missing_assets: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LegacyProject {
    #[allow(dead_code)]
    id: String,
    name: String,
}

/// What a 0.1 backup says it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacySummary {
    pub app_version: String,
    pub created_at_ms: u64,
    /// Its projects' names, in the manifest's order.
    pub projects: Vec<String>,
    pub asset_files: u64,
}

/// 0.1's asset path in its package: `assets/<project>/<asset>/<variant>.<ext>`,
/// each segment in its stored form, the extension ASCII letters and digits
/// (at most 16). The path under `assets/`.
fn legacy_asset_path(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(ASSETS_PREFIX)?;
    let mut parts = rest.split('/');
    let (project, asset, file) = (parts.next()?, parts.next()?, parts.next()?);
    let segment = |s: &str| sanitized_segment(s).is_ok_and(|c| c == s);
    let (variant, ext) = file.split_once('.')?;
    let file_ok = Variant::parse(variant).is_some()
        && !ext.is_empty()
        && ext.len() <= 16
        && ext.bytes().all(|b| b.is_ascii_alphanumeric());
    (parts.next().is_none() && segment(project) && segment(asset) && file_ok).then_some(rest)
}

/// Checks the Drifting 0.1 backup at `package` as 0.1 did (its manifest,
/// nothing in it the manifest does not list, every size and checksum) and
/// extracts its database to `database` and its asset files under `assets`
/// (`<project>/<asset>/<variant>.<ext>`, where 0.1 keeps them), reporting
/// [`Step::Extract`]. The package is only read. A package that is not a 0.1
/// backup is [`INVALID`] (one of this build's own is not imported); on an
/// error, what was written so far stays for the caller to remove.
pub fn extract_legacy(
    package: &Path,
    database: &Path,
    assets: &Path,
    progress: &mut ProgressFn<'_>,
) -> Result<LegacySummary> {
    let mut reporter = Reporter::new(progress);
    let not_a_backup = || bad(INVALID, "the file is not a Drifting 0.1 library backup");
    let file = File::open(package)?;
    let mut archive = ZipArchive::new(file).map_err(|_| not_a_backup())?;
    let bytes = manifest_bytes(&mut archive)?;
    let header: Header = serde_json::from_slice(&bytes).map_err(|_| not_a_backup())?;
    if header.format != FORMAT || header.format_version != 1 {
        return Err(not_a_backup());
    }
    let manifest: LegacyManifest = serde_json::from_slice(&bytes)
        .map_err(|e| bad(INVALID, format!("the backup manifest is unreadable: {e}")))?;
    if manifest.format != FORMAT
        || manifest.format_version != 1
        || manifest.database.path != DATABASE_PATH
        || manifest.database.size_bytes > DATABASE_LIMIT
    {
        return Err(bad(INVALID, "the backup's database entry is invalid"));
    }
    let mut expected: HashSet<&str> = HashSet::new();
    for asset in &manifest.assets {
        if legacy_asset_path(&asset.path).is_none()
            || asset.size_bytes > ASSET_FILE_LIMIT
            || !expected.insert(asset.path.as_str())
        {
            return Err(bad(INVALID, format!("invalid asset path {}", asset.path)));
        }
    }
    expected.insert(MANIFEST_PATH);
    expected.insert(DATABASE_PATH);
    if archive.len() != expected.len()
        || archive
            .file_names()
            .any(|n| n.map_or(true, |n| !expected.contains(n.as_ref())))
    {
        return Err(bad(
            INVALID,
            "the backup holds files its manifest does not list",
        ));
    }
    reporter.step(
        Step::Extract,
        manifest.database.size_bytes + manifest.assets.iter().map(|a| a.size_bytes).sum::<u64>(),
    )?;
    extract_verified(&mut archive, &manifest.database, database, &mut reporter)?;
    for asset in &manifest.assets {
        let under = legacy_asset_path(&asset.path).expect("checked above");
        extract_verified(&mut archive, asset, &assets.join(under), &mut reporter)?;
    }
    Ok(LegacySummary {
        app_version: manifest.app_version,
        created_at_ms: manifest.created_at_ms,
        projects: manifest.projects.into_iter().map(|p| p.name).collect(),
        asset_files: manifest.assets.len() as u64,
    })
}

/// What went wrong copying `path` out of a package. The archive's own
/// reader has no number of the system's to give; a disk that is full or
/// gone is not the package's fault.
fn unreadable_entry(e: StoreError, path: &str) -> StoreError {
    match e {
        StoreError::Io(e) if e.raw_os_error().is_none() => {
            bad(INVALID, format!("{path} cannot be read: {e}"))
        }
        other => other,
    }
}

fn extract_verified<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    expected: &BackupFile,
    destination: &Path,
    reporter: &mut Reporter<'_, '_>,
) -> Result<()> {
    let mut entry = archive
        .by_name(&expected.path)
        .map_err(|_| bad(INVALID, format!("{} is missing", expected.path)))?;
    if entry.size() != expected.size_bytes {
        return Err(bad(
            INVALID,
            format!("{} has the wrong size", expected.path),
        ));
    }
    ensure_parent_directory(destination)?;
    let output = File::create(destination)?;
    let mut out = HashingWriter {
        inner: output,
        hasher: Sha256::new(),
        size: 0,
    };
    copy_reporting(
        &mut (&mut entry).take(expected.size_bytes + 1),
        &mut out,
        reporter,
    )
    .map_err(|e| unreadable_entry(e, &expected.path))?;
    if out.size != expected.size_bytes || hex(&out.hasher.finalize()) != expected.sha256 {
        return Err(bad(
            INVALID,
            format!("{} does not match its checksum", expected.path),
        ));
    }
    out.inner.sync_all()?;
    Ok(())
}

fn stage_into(
    package: &Path,
    dir: &Path,
    app_version: &str,
    reporter: &mut Reporter<'_, '_>,
) -> Result<BackupSummary> {
    let file = File::open(package)?;
    let package_bytes = file.metadata()?.len();
    let mut archive = ZipArchive::new(file)
        .map_err(|_| bad(INVALID, "the file is not a Drifting library backup"))?;
    let manifest = read_manifest(&mut archive)?;
    let mut expected: HashSet<&str> = manifest.assets.iter().map(|a| a.path.as_str()).collect();
    expected.insert(MANIFEST_PATH);
    expected.insert(DATABASE_PATH);
    if archive.len() != expected.len()
        || archive
            .file_names()
            .any(|n| n.map_or(true, |n| !expected.contains(n.as_ref())))
    {
        return Err(bad(
            INVALID,
            "the backup holds files its manifest does not list",
        ));
    }
    let candidate = dir.join(DATABASE_PATH);
    reporter.step(
        Step::Extract,
        manifest.database.size_bytes + manifest.assets.iter().map(|a| a.size_bytes).sum::<u64>(),
    )?;
    extract_verified(&mut archive, &manifest.database, &candidate, reporter)?;
    for asset in &manifest.assets {
        extract_verified(&mut archive, asset, &dir.join(&asset.path), reporter)?;
    }
    drop(archive);
    reporter.step(Step::Verify, 0)?;

    let applied = {
        let conn = Connection::open(&candidate)
            .map_err(|e| unless_disk_full(e, "the backup's database cannot be opened"))?;
        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| unless_disk_full(e, "the backup's database is damaged"))?;
        if integrity != "ok" {
            return Err(bad(INVALID, "the backup's database is damaged"));
        }
        let applied = match migrate::applied_count(&conn, MIGRATIONS) {
            Ok(0) => return Err(bad(INVALID, "the backup holds no Drifting library")),
            Ok(n) => n,
            Err(StoreError::SchemaNewer { applied, known }) => {
                return Err(bad(
                    NEWER,
                    format!("made by a newer Drifting ({applied} > {known} migrations)"),
                ));
            }
            Err(StoreError::SchemaMismatch(d)) => return Err(bad(INVALID, d)),
            Err(e) => return Err(e),
        };
        if applied != manifest.migrations {
            return Err(bad(
                INVALID,
                "the backup's database is not what its manifest says",
            ));
        }
        applied
    };
    if applied < MIGRATIONS.len() {
        // Upgraded here, so a migration that fails on it fails before the
        // library is touched.
        let snapshots = dir.join("migrate");
        let opened = migrate::open_database(
            &candidate,
            &snapshots,
            app_version,
            Durability::Full,
            MIGRATIONS,
            None,
        );
        let _ = fs::remove_dir_all(&snapshots);
        drop(opened.map_err(|e| {
            if e.is_disk_full() {
                e
            } else {
                bad(INVALID, format!("the backup cannot be upgraded: {e}"))
            }
        })?);
    }
    {
        // One self-contained file: out of WAL mode, nothing beside it.
        let conn = Connection::open(&candidate)?;
        let mode: String = conn.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(StoreError::invalid("journal mode", mode));
        }
    }
    migrate::remove_sidecars(&candidate)?;
    sync_file(&candidate)?;
    let bytes = serde_json::to_vec(&manifest)
        .map_err(|e| StoreError::invalid("backup manifest", e.to_string()))?;
    atomic_write(&dir.join(STAGED_MANIFEST), &bytes)?;
    Ok(summary(
        &manifest,
        package_bytes,
        MIGRATIONS.len() - applied,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAF-019, X-exp-1: a sound backup was called damaged when there was
    /// no room to unpack it.
    #[test]
    fn a_full_disk_is_not_a_damaged_backup() {
        #[cfg(windows)]
        const FULL: i32 = 112;
        #[cfg(not(windows))]
        const FULL: i32 = 28;
        let full = unreadable_entry(io::Error::from_raw_os_error(FULL).into(), DATABASE_PATH);
        assert!(full.is_disk_full(), "{full}");
        let broken = unreadable_entry(
            io::Error::new(io::ErrorKind::InvalidData, "corrupt deflate stream").into(),
            DATABASE_PATH,
        );
        assert!(matches!(broken, StoreError::Backup { code: INVALID, .. }));
        let sqlite = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        assert!(unless_disk_full(sqlite(rusqlite::ffi::SQLITE_FULL), "damaged").is_disk_full());
        assert!(matches!(
            unless_disk_full(sqlite(rusqlite::ffi::SQLITE_CORRUPT), "damaged"),
            StoreError::Backup { code: INVALID, .. }
        ));
    }

    #[test]
    fn package_paths_are_stored_asset_paths_only() {
        assert_eq!(
            asset_relative_path("assets/b1/a1/source.png"),
            Some(("b1", "a1", "source.png"))
        );
        for bad in [
            "assets/b1/a1/other.png",
            "assets/b1/a1/source.PNG",
            "assets/b 1/a1/source.png",
            "assets/../a1/source.png",
            "assets/.b/a1/source.png",
            "assets/b1/source.png",
            "assets/b1/a1/x/source.png",
            "library.sqlite",
            "/assets/b1/a1/source.png",
        ] {
            assert_eq!(asset_relative_path(bad), None, "{bad}");
        }
    }
}
