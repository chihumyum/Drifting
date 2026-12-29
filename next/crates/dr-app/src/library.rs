//! Opening the library (F2) with F3's hooks and this device's identity.
//!
//! The device directory is this client's own data folder (`AppDirs::own`),
//! beside the `library/` folder and outside it. F2's `Device` keeps there an
//! installation file in the 0.1 client's format, `sync-installation-v2.json`,
//! which machine it belongs to (a salted digest of `IOPlatformUUID` /
//! `MachineGuid`) and the library watermarks. With it the library notices a
//! copy from another machine or an older backup put back (a new epoch), and
//! M07's writing days are stored under this device's key
//! (`Workspace::writing_device`).
//!
//! Under the release identity `own` is beside the 0.1 client's data folder,
//! never in it, so the new client never writes the 0.1 client's
//! installation file, registry or libraries (`data_folder_tests`). Importing
//! a 0.1 library takes its installation id over (M10, `take_over`), so the
//! writing days continue under the 0.1 device key.
//!
//! A development build has a data folder of its own (`cc.drifting.next.dev`,
//! never the release app's), and `DRIFTING_PROFILE` (each worktree's
//! `cargo xtask dev`) gives every profile its own, so no two development
//! runs share a device identity either.
//!
//! When the identity cannot be read (an unreadable or corrupt file, which F2
//! never rewrites by itself), the library still opens, without it: the
//! author can write, writing days are counted but not stored, and the log
//! says why.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dr_shell::library_failure::{Cause, LibraryFailure, Recover, Recovery, Refused};
use dr_workspace::{Workspace, WorkspaceOptions, WsError};

/// The library's folder inside this client's own data folder (F2's
/// `library.sqlite`, `assets/`, …; `AppDirs::own`).
pub const LIBRARY_DIR: &str = "library";

/// Opens (or creates) the library in `<data>/library` with this device
/// (the tests'; the app opens the active one, [`open_active`]).
#[cfg(test)]
pub fn open(data: &Path, app_version: &str) -> dr_workspace::Result<Workspace> {
    open_at(data, &data.join(LIBRARY_DIR), app_version)
}

/// Opens the currently active library from `<data>/libraries.json` (M35),
/// falling back to `<data>/library` when no registry exists yet.
pub fn open_active(data: &Path, app_version: &str) -> dr_workspace::Result<Workspace> {
    open_at(data, &active_dir(data), app_version)
}

/// The active library's folder: the registry's (`<data>/libraries.json`,
/// M35), put back from its copy when it is gone, or `<data>/library` when
/// there is neither or it cannot be read.
pub fn active_dir(data: &Path) -> PathBuf {
    let known = [dr_account::LIBRARIES_FILE, dr_account::LIBRARIES_COPY];
    if known.iter().any(|name| data.join(name).is_file()) {
        dr_account::LibraryRegistry::load_or_init(data)
            .map(|reg| reg.active_library_dir(data))
            .unwrap_or_else(|_| data.join(LIBRARY_DIR))
    } else {
        data.join(LIBRARY_DIR)
    }
}

/// What the shell's page says when the active library of the data folder
/// `data` could not be opened ([`open_active`]): the cause, the stable code,
/// and the folder 「在访达中打开」 opens.
pub fn failure(error: &WsError, data: Option<&Path>) -> LibraryFailure {
    // A check that could not be carried out says the same as one that found
    // damage: on a full disk nothing need be wrong with the file.
    let cause = match open_failure_cause(error) {
        cause @ (Cause::Unknown | Cause::Damaged) => data
            .and_then(|data| what_stands_in_the_way(error, &active_dir(data)))
            .unwrap_or(cause),
        known => known,
    };
    LibraryFailure {
        cause,
        code: open_failure_code(error),
        folder: reveal_folder(data),
        safety_copy: data.and_then(|data| safety_copy(error, &active_dir(data))),
    }
}

/// SQLite says only that it could not open a file, or that reading or
/// writing one failed: whether the library's file may be read and written,
/// and whether its folder still takes a file, says why.
fn what_stands_in_the_way(error: &WsError, library_dir: &Path) -> Option<Cause> {
    use std::io::{ErrorKind, Write as _};

    use dr_store::StoreError;
    use rusqlite::ErrorCode;

    let stopped = match error {
        WsError::Store(StoreError::Sqlite(error)) => {
            !dr_store::is_damage(error)
                && matches!(
                    error.sqlite_error_code(),
                    Some(ErrorCode::CannotOpen | ErrorCode::SystemIoFailure)
                )
        }
        WsError::Store(StoreError::Invalid {
            what: "integrity check",
            value,
        }) => check_was_stopped(value),
        _ => false,
    };
    if !stopped {
        return None;
    }
    let cause = |error: std::io::Error| match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Some(Cause::NoPermission),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Some(Cause::DiskFull),
        _ => None,
    };
    for name in ["library.sqlite", "library.sqlite-wal", "library.sqlite-shm"] {
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(library_dir.join(name));
        if let Err(error) = opened
            && let Some(cause) = cause(error)
        {
            return Some(cause);
        }
    }
    // More than SQLite asks for before it can open a library with a log.
    let probe = dr_store::file_io::temporary_sibling(&library_dir.join("room")).ok()?;
    let took = std::fs::File::create(&probe).and_then(|mut file| {
        file.write_all(&vec![0u8; 1024 * 1024])?;
        file.sync_all()
    });
    let _ = std::fs::remove_file(&probe);
    took.err().and_then(cause)
}

/// Whether `PRAGMA integrity_check` answered with the error that stopped it
/// (a file that could not be read, written or opened, a full disk), as it
/// does in the place of what it found.
fn check_was_stopped(said: &str) -> bool {
    use rusqlite::ffi;

    said.lines().any(|line| {
        [
            "disk I/O error",
            "database or disk is full",
            "unable to open database file",
        ]
        .contains(&line.trim())
            || line
                .rsplit_once("error code=")
                .and_then(|(_, code)| code.trim().parse::<i32>().ok())
                .is_some_and(|code| {
                    [ffi::SQLITE_IOERR, ffi::SQLITE_FULL, ffi::SQLITE_CANTOPEN]
                        .contains(&(code & 0xff))
                })
    })
}

/// The recovery id of the safety snapshot `error` left in the library at
/// `library_dir` (a failed upgrade's, or a receipt's that stops the open),
/// when the snapshot is there with the hash and size its receipt records.
fn safety_copy(error: &WsError, library_dir: &Path) -> Option<String> {
    use dr_store::StoreError;

    let id = match error {
        WsError::Store(StoreError::Migration(failure)) => failure.recovery_id.clone()?,
        WsError::Store(StoreError::Recovery { recovery_id, .. }) => recovery_id.clone(),
        _ => return None,
    };
    dr_store::Library::recovery_snapshot(library_dir, &id)
        .is_ok()
        .then_some(id)
}

/// What the failure page's 「重试升级」「恢复安全副本」「导出安全副本」 do for
/// the active library of the data folder `data` (2026-12-17 作者定):
/// opening it again; setting it aside (`safety-snapshots/set-aside/`) and
/// putting the safety snapshot in its place; writing the snapshot where
/// the author chose. And 「从备份恢复」「另建新资料库，旧的留着」: a backup
/// checked and put in its place; its folder moved aside and a new library
/// made.
pub fn recovery(data: PathBuf, app_version: &'static str) -> Recovery {
    let opening = data.clone();
    let restoring = data.clone();
    Recovery {
        open: Arc::new(move |how| {
            let data = opening.as_path();
            let opened = match how {
                Recover::Retry => open_active(data, app_version),
                Recover::Restore(id) => restore(data, &id, app_version),
                Recover::StartOver => start_over(data, app_version),
                Recover::Backup(from) => restore_backup(data, &from, app_version),
            };
            opened.map_err(|error| {
                log::error!(
                    "the library could not be opened again: {error} ({})",
                    open_failure_code(&error)
                );
                failure(&error, Some(data))
            })
        }),
        export: Arc::new(move |id, to| {
            let snapshot = dr_store::Library::recovery_snapshot(active_dir(&data), id)
                .map_err(|e| e.to_string())?;
            copy_durably(&snapshot, to).map_err(|e| e.to_string())
        }),
        backup: Arc::new(move |from| {
            restore_backup(&restoring, from, app_version).map_err(|error| {
                log::error!("the backup was not restored: {error}");
                refused(&error)
            })
        }),
    }
}

/// 「另建新资料库，旧的留着」.
fn start_over(data: &Path, app_version: &str) -> dr_workspace::Result<Workspace> {
    let aside = dr_store::Library::move_aside(active_dir(data))?;
    log::info!("the library's folder is now {}", aside.display());
    open_active(data, app_version)
}

/// 「从备份恢复」: the backup at `from` checked, then in the library's place
/// (what was left there kept with the pre-restore copies), and opened.
fn restore_backup(data: &Path, from: &Path, app_version: &str) -> dr_workspace::Result<Workspace> {
    let library_dir = active_dir(data);
    let staged = dr_store::backup::stage(&library_dir, from, app_version)?;
    let (lib, outcome) =
        dr_store::Library::restore_staged(&library_dir, &staged, options(data, app_version))?;
    if let Some(kept) = outcome.pre_restore {
        log::info!("what was left of the library is in {}", kept.display());
    }
    Workspace::open(lib, WorkspaceOptions::default())
}

fn refused(error: &WsError) -> Refused {
    use dr_store::{StoreError, backup};
    match error {
        WsError::Store(e) if e.is_disk_full() => Refused::NoSpace,
        WsError::Store(StoreError::Backup { code, .. }) if *code == backup::NEWER => Refused::Newer,
        WsError::Store(StoreError::Backup { .. }) => Refused::Invalid,
        _ => Refused::Other,
    }
}

/// 「恢复安全副本」: the library as it is set aside, then the safety snapshot
/// `id` names restored in its place (checked, with a new epoch) and opened.
fn restore(data: &Path, id: &str, app_version: &str) -> dr_workspace::Result<Workspace> {
    let library_dir = active_dir(data);
    let aside = dr_store::Library::set_aside(&library_dir)?;
    log::info!(
        "the library was set aside in {:?}",
        aside.file_name().unwrap_or_default()
    );
    let lib =
        dr_store::Library::restore_from_receipt(&library_dir, id, options(data, app_version))?;
    Workspace::open(lib, WorkspaceOptions::default())
}

/// Copies `from` to `to` by way of a file beside `to`, synced before it
/// takes `to`'s name.
fn copy_durably(from: &Path, to: &Path) -> std::io::Result<()> {
    let partial = dr_store::file_io::temporary_sibling(to)?;
    let copied = std::fs::copy(from, &partial)
        .and_then(|_| dr_store::file_io::sync_file(&partial))
        .and_then(|()| std::fs::rename(&partial, to));
    if copied.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    copied
}

/// A failure that is no error of the store's or the workspace's (opening
/// panicked, its thread did not start, there is no data folder): the cause
/// is unknown, `code` names what happened.
pub fn other_failure(code: &str, data: Option<&Path>) -> LibraryFailure {
    LibraryFailure {
        cause: Cause::Unknown,
        code: code.to_owned(),
        folder: reveal_folder(data),
        safety_copy: None,
    }
}

/// The active library's folder, or the data folder when that one does not
/// exist; nothing without a data folder.
fn reveal_folder(data: Option<&Path>) -> Option<PathBuf> {
    let data = data?;
    let library = active_dir(data);
    if library.is_dir() {
        Some(library)
    } else {
        data.is_dir().then(|| data.to_path_buf())
    }
}

/// Which of the page's causes `error` is, from the error itself: the
/// storage layer's refusal and SQLite's or the system's class of error.
/// Anything not plainly one of them is unknown (that includes a recovery
/// receipt that needs attention: the page offers its snapshot's restore,
/// [`failure`]).
///
/// | error | cause |
/// | --- | --- |
/// | `SchemaNewer` | newer |
/// | SQLite `DatabaseCorrupt`, `NotADatabase`, a page the disk does not give; `Invalid { integrity check }` | damaged |
/// | `LibraryMissing` | missing |
/// | `Migration` at a stage that leaves the source unchanged | upgrade unfinished |
/// | `Migration` at `Reopen` | upgraded library does not open |
/// | SQLite `PermissionDenied`, `ReadOnly`; I/O `PermissionDenied`, `ReadOnlyFilesystem` | no permission |
/// | SQLite `DiskFull`; I/O `StorageFull`, `QuotaExceeded` | disk full |
/// | `LibraryInUse` | another Drifting has it open |
/// | SQLite `CannotOpen`, `SystemIoFailure` | [`what_stands_in_the_way`]: no permission, disk full, or unknown |
/// | an integrity check that such an error stopped | the same, or damaged |
/// | everything else (`SchemaMismatch`, `Recovery`, other SQLite and I/O errors, workspace errors) | unknown |
pub fn open_failure_cause(error: &WsError) -> Cause {
    use std::io::ErrorKind;

    use dr_store::StoreError;
    use rusqlite::ErrorCode;

    let WsError::Store(store) = error else {
        return Cause::Unknown;
    };
    match store {
        StoreError::SchemaNewer { .. } => Cause::Newer,
        StoreError::Migration(failure) if failure.source_unchanged() => Cause::UpgradeUnfinished,
        StoreError::Migration(_) => Cause::UpgradedUnopenable,
        StoreError::LibraryMissing => Cause::Missing,
        StoreError::Sqlite(error) if dr_store::is_damage(error) => Cause::Damaged,
        StoreError::Sqlite(error) => match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Cause::Damaged,
            Some(ErrorCode::PermissionDenied | ErrorCode::ReadOnly) => Cause::NoPermission,
            Some(ErrorCode::DiskFull) => Cause::DiskFull,
            _ => Cause::Unknown,
        },
        StoreError::Io(error) => match error.kind() {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Cause::NoPermission,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Cause::DiskFull,
            _ => Cause::Unknown,
        },
        StoreError::Invalid {
            what: "integrity check",
            ..
        } => Cause::Damaged,
        StoreError::LibraryInUse => Cause::InUse,
        _ => Cause::Unknown,
    }
}

/// The stable code of a library that could not be opened, for the log and
/// the integrity report (`library-open-failed:<this>`): the storage layer's
/// own code when it is the store that refused (`schema-newer`,
/// `sqlite:database-corrupt`, `migration:validate`, `io:permission-denied`),
/// otherwise the workspace's. Never text from the library.
pub fn open_failure_code(error: &WsError) -> String {
    match error {
        WsError::Store(store) => store.code(),
        other => other.code(),
    }
}

fn open_at(data: &Path, library_dir: &Path, app_version: &str) -> dr_workspace::Result<Workspace> {
    let lib = dr_store::Library::open(library_dir, options(data, app_version))?;
    dr_samples::clear_interrupted(&lib);
    Workspace::open(lib, WorkspaceOptions::default())
}

/// How the library is opened: this build's options with this device.
pub(crate) fn options(data: &Path, app_version: &str) -> dr_store::LibraryOptions {
    let mut options = dr_workspace::library_options(app_version);
    match dr_store::Device::open(data) {
        Ok(device) => {
            if device.machine_changed() {
                log::warn!("the app's data came from another machine: this is a new device");
            }
            options.device = Some(device);
        }
        Err(error) => {
            log::error!(
                "this device's identity could not be read, writing days are not stored: {error}"
            )
        }
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "0.2.0-test";

    /// The 0.1 client's installation file, which F2's `Device` reads.
    const IDENTITY_FILE: &str = "sync-installation-v2.json";

    fn close(ws: Workspace) {
        ws.close();
        let lib = ws.library().clone();
        drop(ws);
        lib.close().unwrap();
    }

    #[test]
    fn the_library_opens_with_this_devices_writing_day_key() {
        let data = tempfile::tempdir().unwrap();
        let ws = open(data.path(), VERSION).unwrap();
        let key = ws.writing_device().expect("the library knows this device");
        assert!(key.starts_with("device-"), "{key}");
        // The identity lives in the data folder, outside the library.
        assert!(data.path().join(IDENTITY_FILE).is_file());
        assert!(!data.path().join(LIBRARY_DIR).join(IDENTITY_FILE).exists());
        let device = dr_store::Device::open(data.path()).unwrap();
        assert_eq!(key, device.writing_device_key());
        close(ws);

        // Reopened, it is the same device.
        let ws = open(data.path(), VERSION).unwrap();
        assert_eq!(ws.writing_device().as_deref(), Some(key.as_str()));
        close(ws);
    }

    #[test]
    fn a_library_that_cannot_be_opened_has_a_stable_code_and_is_left_alone() {
        // Written by a newer build: one migration more than this build knows.
        let data = tempfile::tempdir().unwrap();
        close(open(data.path(), VERSION).unwrap());
        let file = data.path().join(LIBRARY_DIR).join("library.sqlite");
        {
            let db = rusqlite::Connection::open(&file).unwrap();
            db.execute(
                "INSERT INTO schema_migration (version, name, sha256, applied_ms) \
                 SELECT max(version) + 1, 'from_a_newer_build', 'x', 0 FROM schema_migration",
                [],
            )
            .unwrap();
        }
        let before = std::fs::read(&file).unwrap();
        let error = open(data.path(), VERSION).err().expect("refused");
        assert_eq!(open_failure_code(&error), "schema-newer");
        assert_eq!(std::fs::read(&file).unwrap(), before, "nothing was changed");

        // Not a database at all.
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("library.sqlite");
        std::fs::write(
            &file,
            b"this is not a database, it only sits where one would be",
        )
        .unwrap();
        let error = open(data.path(), VERSION).err().expect("refused");
        assert_eq!(open_failure_code(&error), "sqlite:not-a-database");
        assert_eq!(
            std::fs::read(&file).unwrap(),
            b"this is not a database, it only sits where one would be"
        );
    }

    fn sqlite(code: std::ffi::c_int) -> WsError {
        WsError::Store(dr_store::StoreError::Sqlite(
            rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None),
        ))
    }

    fn io(kind: std::io::ErrorKind) -> WsError {
        WsError::Store(dr_store::StoreError::Io(std::io::Error::new(
            kind,
            "synthetic",
        )))
    }

    fn migration(stage: dr_store::MigrationStage) -> WsError {
        WsError::Store(dr_store::StoreError::Migration(
            dr_store::MigrationFailure {
                stage,
                detail: "synthetic".into(),
                safety_snapshot: PathBuf::new(),
                recovery_id: None,
                from: 8,
                to: 9,
            },
        ))
    }

    /// Every row of `open_failure_cause`'s table.
    #[test]
    fn each_open_failure_is_one_of_the_pages_causes() {
        use dr_store::{MigrationStage, StoreError};
        use rusqlite::ffi;
        use std::io::ErrorKind;

        let store = WsError::Store;
        let mut cases = vec![
            (
                store(StoreError::SchemaNewer {
                    applied: 10,
                    known: 9,
                }),
                Cause::Newer,
            ),
            (sqlite(ffi::SQLITE_CORRUPT), Cause::Damaged),
            (sqlite(ffi::SQLITE_NOTADB), Cause::Damaged),
            (
                store(StoreError::Invalid {
                    what: "integrity check",
                    value: "row 7".into(),
                }),
                Cause::Damaged,
            ),
            (migration(MigrationStage::Reopen), Cause::UpgradedUnopenable),
            (sqlite(ffi::SQLITE_PERM), Cause::NoPermission),
            (sqlite(ffi::SQLITE_READONLY), Cause::NoPermission),
            (io(ErrorKind::PermissionDenied), Cause::NoPermission),
            (io(ErrorKind::ReadOnlyFilesystem), Cause::NoPermission),
            (sqlite(ffi::SQLITE_FULL), Cause::DiskFull),
            (io(ErrorKind::StorageFull), Cause::DiskFull),
            (io(ErrorKind::QuotaExceeded), Cause::DiskFull),
            (store(StoreError::LibraryInUse), Cause::InUse),
            (store(StoreError::LibraryMissing), Cause::Missing),
            (sqlite(ffi::SQLITE_IOERR_READ), Cause::Damaged),
            // Unknown: when unsure, the page does not guess.
            (
                store(StoreError::SchemaMismatch("a table".into())),
                Cause::Unknown,
            ),
            (
                store(StoreError::Recovery {
                    recovery_id: "01aa".into(),
                    code: "snapshot-changed",
                }),
                Cause::Unknown,
            ),
            (
                store(StoreError::Invalid {
                    what: "foreign key check",
                    value: "a table".into(),
                }),
                Cause::Unknown,
            ),
            (sqlite(ffi::SQLITE_IOERR), Cause::Unknown),
            (sqlite(ffi::SQLITE_CANTOPEN), Cause::Unknown),
            (sqlite(ffi::SQLITE_BUSY), Cause::Unknown),
            (
                store(StoreError::Sqlite(rusqlite::Error::QueryReturnedNoRows)),
                Cause::Unknown,
            ),
            (io(ErrorKind::NotFound), Cause::Unknown),
            (io(ErrorKind::Other), Cause::Unknown),
            (store(StoreError::ReadOnly), Cause::Unknown),
            // Not the store's: the workspace's own errors, even SQLite ones.
            (WsError::Internal("synthetic".into()), Cause::Unknown),
            (
                WsError::Local(rusqlite::Error::SqliteFailure(
                    ffi::Error::new(ffi::SQLITE_CORRUPT),
                    None,
                )),
                Cause::Unknown,
            ),
        ];
        // Every stage before the replacement leaves the library as it was.
        for stage in MigrationStage::ALL {
            if stage.source_unchanged() {
                cases.push((migration(stage), Cause::UpgradeUnfinished));
            }
        }
        for (error, cause) in &cases {
            assert_eq!(open_failure_cause(error), *cause, "{error}");
        }
        // Every cause is reachable from some error.
        for cause in Cause::ALL {
            assert!(cases.iter().any(|(_, c)| *c == cause), "{cause:?}");
        }
        // What is no error of the store's is unknown.
        assert_eq!(other_failure("panicked", None).cause, Cause::Unknown);
        assert_eq!(other_failure("no-data-folder", None).folder, None);

        // 「在访达中打开」: the library's folder, else the data folder.
        let data = tempfile::tempdir().unwrap();
        assert_eq!(
            other_failure("panicked", Some(data.path())).folder,
            Some(data.path().to_path_buf())
        );
        std::fs::create_dir_all(data.path().join(LIBRARY_DIR)).unwrap();
        assert_eq!(
            failure(&io(ErrorKind::PermissionDenied), Some(data.path())).folder,
            Some(data.path().join(LIBRARY_DIR))
        );
    }

    /// SAF-020: SQLite says only that it could not open the file.
    #[cfg(unix)]
    #[test]
    fn a_file_that_may_not_be_read_is_a_matter_of_permission() {
        use std::os::unix::fs::PermissionsExt as _;
        let data = tempfile::tempdir().unwrap();
        close(open(data.path(), VERSION).unwrap());
        let file = data.path().join(LIBRARY_DIR).join("library.sqlite");
        let mode =
            |mode| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        let error = open_active(data.path(), VERSION).err().expect("refused");
        let failure = failure(&error, Some(data.path()));
        mode(0o644);
        assert_eq!(
            (failure.cause, failure.code.as_str()),
            (Cause::NoPermission, "sqlite:cannot-open")
        );
        let left: Vec<_> = std::fs::read_dir(data.path().join(LIBRARY_DIR))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n.to_string_lossy().starts_with(".room"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        close(open_active(data.path(), VERSION).unwrap());
    }

    /// Y-r2b-2: on a full disk the check cannot be carried out, and the page
    /// said the file was damaged. What stopped it is said when it is known;
    /// what the check found stays damage.
    #[test]
    #[cfg(unix)]
    fn a_check_that_was_stopped_is_not_a_damaged_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let data = tempfile::tempdir().unwrap();
        close(open(data.path(), VERSION).unwrap());
        let file = data.path().join(LIBRARY_DIR).join("library.sqlite");
        let cause = |said: &str| {
            let error = WsError::Store(dr_store::StoreError::Invalid {
                what: "integrity check",
                value: said.into(),
            });
            failure(&error, Some(data.path())).cause
        };
        let stopped = [
            "disk I/O error",
            "database or disk is full",
            "unable to open database file",
            "*** in database main ***\nTree 4 page 9: unable to get the page. error code=778",
        ];
        let found = [
            "row 7 missing from index doc_book",
            "database disk image is malformed",
            "Tree 4 page 9: unable to get the page. error code=11",
        ];
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        for said in stopped {
            assert_eq!(cause(said), Cause::NoPermission, "{said}");
        }
        for said in found {
            assert_eq!(cause(said), Cause::Damaged, "{said}");
        }
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        // Nothing stands in the way: the file is what is wrong.
        for said in stopped.into_iter().chain(found) {
            assert_eq!(cause(said), Cause::Damaged, "{said}");
        }
    }

    /// Y-r2a-3: the library opened is the one the registry names when that
    /// is put back from its copy too, not the first one for one start.
    #[test]
    fn a_registry_that_is_gone_does_not_open_another_library() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(active_dir(data.path()), data.path().join(LIBRARY_DIR));
        assert!(
            !data.path().join(dr_account::LIBRARIES_FILE).exists(),
            "asking writes nothing"
        );
        std::fs::create_dir_all(data.path().join("reimport-v5-synthetic")).unwrap();
        let mut registry = dr_account::LibraryRegistry::load_or_init(data.path()).unwrap();
        let from = registry.activate_account(data.path(), "alice").unwrap();
        registry
            .adopt_for_account(data.path(), "alice", &from, "reimport-v5-synthetic")
            .unwrap();
        let adopted = active_dir(data.path());
        assert!(adopted.ends_with("reimport-v5-synthetic"));
        std::fs::remove_file(data.path().join(dr_account::LIBRARIES_FILE)).unwrap();
        assert_eq!(active_dir(data.path()), adopted);
    }

    /// SAF-024, X-saf2-1: a library that is gone is said to be, a backup
    /// goes in its place from the page, and a new one is only made when the
    /// author asks, beside what was there.
    #[test]
    fn a_missing_library_is_restored_or_started_over_only_when_asked() {
        let data = tempfile::tempdir().unwrap();
        let ws = open_active(data.path(), VERSION).unwrap();
        ws.library().local_set("ws", "mark", "kept", None).unwrap();
        let package = data.path().join("kept.drifting");
        ws.library()
            .export_backup(&package, &Default::default())
            .unwrap();
        close(ws);
        let dir = active_dir(data.path());
        std::fs::remove_file(dir.join("library.sqlite")).unwrap();
        let _ = std::fs::remove_file(dir.join("library.sqlite-wal"));

        let error = open_active(data.path(), VERSION).err().expect("refused");
        assert_eq!(
            failure(&error, Some(data.path())).cause,
            Cause::Missing,
            "{error}"
        );
        assert!(!dir.join("library.sqlite").exists());

        let recovery = recovery(data.path().to_path_buf(), VERSION);
        let noise = data.path().join("noise.drifting");
        std::fs::write(&noise, b"not a backup").unwrap();
        assert_eq!(
            (recovery.backup)(&noise).err(),
            Some(Refused::Invalid),
            "said, and nothing changed"
        );
        assert!(!dir.join("library.sqlite").exists());
        let ws = (recovery.backup)(&package).unwrap();
        assert_eq!(
            ws.library().local_get("ws", "mark").unwrap().as_deref(),
            Some("kept")
        );
        close(ws);

        std::fs::write(dir.join("library.sqlite"), b"").unwrap();
        std::fs::write(dir.join("library.sqlite-wal"), b"the last words").unwrap();
        let ws = (recovery.open)(Recover::StartOver).unwrap();
        assert_eq!(ws.library().local_get("ws", "mark").unwrap(), None);
        close(ws);
        let aside = std::fs::read_dir(data.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains(dr_store::MOVED_ASIDE))
            .expect("the old folder is beside the new one");
        assert_eq!(
            std::fs::read(aside.join("library.sqlite-wal")).unwrap(),
            b"the last words"
        );
    }

    /// A library marked as written by a newer build, and a file that is not
    /// a database, reach the shell as their cause and code (what `main`
    /// hands it), and the window shows the page, not the bookshelf.
    #[gpui::test]
    fn a_refused_library_reaches_the_shell_as_its_cause_and_code(cx: &mut gpui::TestAppContext) {
        use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};

        // Written by a newer build.
        let newer = tempfile::tempdir().unwrap();
        close(open_active(newer.path(), VERSION).unwrap());
        let file = active_dir(newer.path()).join("library.sqlite");
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute(
                "INSERT INTO schema_migration (version, name, sha256, applied_ms) \
                 SELECT max(version) + 1, 'from_a_newer_build', 'x', 0 FROM schema_migration",
                [],
            )
            .unwrap();
        let error = open_active(newer.path(), VERSION).err().expect("refused");
        let first = failure(&error, Some(newer.path()));
        assert_eq!(
            first,
            LibraryFailure {
                cause: Cause::Newer,
                code: "schema-newer".into(),
                folder: Some(newer.path().join(LIBRARY_DIR)),
                safety_copy: None,
            }
        );

        // Not a database.
        let broken = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(active_dir(broken.path())).unwrap();
        std::fs::write(
            active_dir(broken.path()).join("library.sqlite"),
            b"this is not a database, it only sits where one would be",
        )
        .unwrap();
        let error = open_active(broken.path(), VERSION).err().expect("refused");
        let second = failure(&error, Some(broken.path()));
        assert_eq!(
            (second.cause, second.code.as_str()),
            (Cause::Damaged, "sqlite:not-a-database")
        );

        // Open somewhere else: said as that, and it opens once let go.
        let held = tempfile::tempdir().unwrap();
        let holder = open_active(held.path(), VERSION).unwrap();
        let error = open_active(held.path(), VERSION).err().expect("refused");
        let third = failure(&error, Some(held.path()));
        assert_eq!(
            (third.cause, third.code.as_str()),
            (Cause::InUse, "library-in-use")
        );
        close(holder);
        close(open_active(held.path(), VERSION).unwrap());

        cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: dr_platform::Identity::current().product_name,
                    bundle_id: dr_platform::Identity::current().bundle_id,
                    version: VERSION,
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services {
                    library_failure: Some(first.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
        });
        for expected in [first, second] {
            cx.update(|cx| {
                cx.global_mut::<Services>().library_failure = Some(expected.clone());
            });
            let (view, cx) = cx.add_window_view(Workspace::new);
            cx.run_until_parked();
            view.read_with(cx, |ws, cx| {
                assert_eq!(ws.library_failure(cx), Some(expected.clone()));
                assert!(!ws.shelf_open);
            });
        }
    }

    #[test]
    fn every_data_folder_is_its_own_device() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (wa, wb) = (
            open(a.path(), VERSION).unwrap(),
            open(b.path(), VERSION).unwrap(),
        );
        assert_ne!(wa.writing_device(), wb.writing_device());
        close(wa);
        close(wb);
    }

    #[test]
    fn a_broken_identity_still_opens_the_library_without_storing_days() {
        let data = tempfile::tempdir().unwrap();
        std::fs::write(data.path().join(IDENTITY_FILE), b"broken").unwrap();
        let ws = open(data.path(), VERSION).unwrap();
        assert_eq!(ws.writing_device(), None);
        close(ws);
        // F2 never rewrites a corrupt identity by itself.
        assert_eq!(
            std::fs::read(data.path().join(IDENTITY_FILE)).unwrap(),
            b"broken"
        );
    }

    /// A library whose last upgrade stopped half-way (its receipt says the
    /// replacement happened, the library says it did not): the page offers
    /// the checked snapshot, 「导出安全副本」 writes it where asked, and
    /// 「恢复安全副本」 sets the library aside, restores the snapshot and the
    /// window takes it up in this run (2026-12-17).
    #[gpui::test]
    fn a_stopped_upgrades_safety_copy_is_exported_and_restored_in_this_run(
        cx: &mut gpui::TestAppContext,
    ) {
        use dr_shell::library_failure::{self as page, PageButton, Recover};
        use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
        use dr_store::migrate::{FaultMode, MigrationFault, ReceiptState};

        cx.executor().allow_parking();
        let data = tempfile::tempdir().unwrap();
        close(open_active(data.path(), VERSION).unwrap());
        let dir = active_dir(data.path());
        let mut later = dr_store::MIGRATIONS.to_vec();
        later.push(dr_store::Migration {
            name: "9999_test_later",
            sql: "CREATE TABLE test_later (id INTEGER PRIMARY KEY) STRICT;",
        });
        let mut crash = options(data.path(), VERSION);
        crash.migration_fault = Some(MigrationFault {
            stage: dr_store::MigrationStage::Copy,
            mode: FaultMode::Crash,
        });
        assert!(dr_store::Library::open_with_migrations(&dir, crash, &later).is_err());
        let snapshots = dir.join("safety-snapshots");
        let mut receipt = dr_store::migrate::recovery_receipts(&snapshots)
            .unwrap()
            .remove(0);
        receipt.state = ReceiptState::Replacing;
        receipt.shadow_file = Some(".library.sqlite.gone.part".into());
        dr_store::migrate::write_receipt(&snapshots, &receipt).unwrap();
        let before = std::fs::read(dir.join("library.sqlite")).unwrap();

        let error = open_active(data.path(), VERSION).err().expect("stopped");
        let stopped = failure(&error, Some(data.path()));
        assert_eq!(stopped.cause, Cause::Unknown);
        assert_eq!(
            stopped.safety_copy.as_deref(),
            Some(receipt.recovery_id.as_str())
        );

        let recovery = recovery(data.path().to_path_buf(), VERSION);
        let to = data.path().join("exported.sqlite");
        (recovery.export)(&receipt.recovery_id, &to).unwrap();
        let snapshot = dr_store::Library::recovery_snapshot(&dir, &receipt.recovery_id).unwrap();
        assert_eq!(
            std::fs::read(&to).unwrap(),
            std::fs::read(&snapshot).unwrap()
        );

        cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: dr_platform::Identity::current().product_name,
                    bundle_id: dr_platform::Identity::current().bundle_id,
                    version: VERSION,
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services {
                    library_failure: Some(stopped.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            page::set_recovery(cx, recovery);
            assert_eq!(
                page::buttons(&stopped, cx),
                [
                    PageButton::Restore,
                    PageButton::Export,
                    PageButton::Reveal,
                    PageButton::Feedback,
                    PageButton::Quit
                ]
            );
        });
        let (view, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        cx.update(|_, cx| page::recover(Recover::Restore(receipt.recovery_id.clone()), cx));
        cx.run_until_parked();
        view.read_with(cx, |ws, cx| {
            assert_eq!(ws.library_failure(cx), None);
            assert!(ws.library.is_some(), "the window took it up, in this run");
        });
        assert_eq!(cx.update(|_, cx| page::said(cx)), None);
        let aside: Vec<_> = std::fs::read_dir(snapshots.join(dr_store::SET_ASIDE_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(
            std::fs::read(aside[0].join("library.sqlite")).unwrap(),
            before
        );
        assert!(cx.update(|_, cx| cx.global::<Services>().library.is_some()));
        assert!(
            dr_store::migrate::recovery_receipts(&snapshots)
                .unwrap()
                .is_empty()
        );
    }
}
