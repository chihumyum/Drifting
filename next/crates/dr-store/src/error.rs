//! Errors of the storage layer.

use std::path::PathBuf;

use crate::migrate::MigrationStage;

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("loro: {0}")]
    Loro(#[from] loro::LoroError),
    #[error("loro export: {0}")]
    LoroEncode(#[from] loro::LoroEncodeError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// A migration failed. The library database was not changed; the error
    /// says where the safety snapshot taken before the attempt is.
    #[error(transparent)]
    Migration(#[from] MigrationFailure),
    /// The database was written by a newer build (more migrations than this
    /// build knows). Upgrade the app; nothing was changed.
    #[error("library schema is newer than this build ({applied} > {known} migrations)")]
    SchemaNewer { applied: usize, known: usize },
    /// The applied migrations are not a prefix of this build's migrations:
    /// a development database made with an edited baseline, or not a
    /// Drifting 0.2 library at all. Nothing was changed.
    #[error("library schema does not match this build: {0}")]
    SchemaMismatch(String),
    /// Another process (another Drifting, the command line) or another
    /// handle in this one holds the library. Nothing was changed.
    #[error("the library is already open in another process or handle")]
    LibraryInUse,
    /// The library's database is gone (or empty) while the folder shows it
    /// was there: its log, its attachments, its safety copies, or the mark
    /// an earlier open left ([`crate::library::LibraryPaths::lock`]). No new
    /// library takes its place and nothing was changed.
    #[error("the library's database is missing from its folder")]
    LibraryMissing,
    /// The document is already held by another open handle in this process.
    #[error("document {0} is already open")]
    AlreadyOpen(String),
    /// The operation needs every document closed (for example an epoch
    /// rotation).
    #[error("{0} documents are still open")]
    DocumentsOpen(usize),
    /// Nothing is stored for this document.
    #[error("document {0} is not stored")]
    NotFound(String),
    /// The document, or the book it would belong to, was purged on this
    /// device; it is not created again ([`crate::purge`]).
    #[error("document {0} was purged on this device")]
    Purged(String),
    /// The document holder thread is gone (closed, or it panicked).
    #[error("document {0} is closed")]
    Closed(String),
    /// A write closure panicked. Its partial edits were committed and
    /// persisted (Loro cannot roll them back), under the write's origin.
    #[error("write to {0} panicked; partial edits were persisted")]
    WritePanicked(String),
    /// A read closure panicked. The holder keeps running.
    #[error("a read of {0} panicked")]
    ReadPanicked(String),
    #[error("invalid {what}: {value}")]
    Invalid { what: &'static str, value: String },
    /// An update from elsewhere names another document (or the same one
    /// with another kind or book); nothing of it was imported.
    #[error("the update belongs to another document: {0}")]
    OtherDocument(String),
    /// An update from elsewhere builds on operations this document does not
    /// have, and its import guard takes only what it can judge at once.
    #[error("the update depends on operations {0} does not have yet")]
    MissingDependencies(String),
    /// A document's complete history, imported into an empty document, does
    /// not give the document back. Nothing left the device.
    #[error("the exported history of {0} is not the document")]
    IncompleteExport(String),
    #[error("asset: {0}")]
    Asset(String),
    /// The library's asset gate ([`crate::asset::AssetGate`]) turned a new
    /// asset away: with it, Hosted's storage would hold more than its
    /// quota. `used` counts what is stored and waiting to upload. Nothing
    /// of the asset was kept.
    #[error("hosted storage is full ({used} of {quota} bytes)")]
    QuotaExceeded { used: u64, quota: u64 },
    /// A library backup that cannot be restored: `code` is one of
    /// [`crate::backup::INVALID`], [`crate::backup::LEGACY`] or
    /// [`crate::backup::NEWER`]. Nothing was changed.
    #[error("{code}: {detail}")]
    Backup { code: &'static str, detail: String },
    /// A previous migration attempt left a receipt that cannot be settled
    /// safely (unreadable, its snapshot changed, or the replaced library is
    /// incomplete). Opening stops; the app offers to restore the snapshot.
    #[error("library recovery {recovery_id} needs attention: {code}")]
    Recovery {
        recovery_id: String,
        code: &'static str,
    },
    #[error("installation identity: {0}")]
    Identity(String),
    /// The library is opened read-only.
    #[error("the library is opened read-only")]
    ReadOnly,
    /// A read-only open of a library this build would first migrate.
    #[error("library needs migrating ({applied} of {known} migrations); open it read-write once")]
    NeedsMigration { applied: usize, known: usize },
    /// A derived-index patch was made from other rows than the stored ones;
    /// derive the document from scratch instead.
    #[error("index patch for {doc_id} expects {expected} paragraphs, {stored} are stored")]
    IndexBase {
        doc_id: String,
        stored: u64,
        expected: u64,
    },
    /// Another runtime writer appended after the caller's observed event.
    #[error("agent session {session} expects event {expected}, but {stored} is stored")]
    AgentSequence {
        session: String,
        expected: i64,
        stored: i64,
    },
}

impl StoreError {
    /// Another program has the library's write lock.
    pub(crate) fn in_use_elsewhere() -> Self {
        Self::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            None,
        ))
    }

    /// Whether a write failed because another program has the library: it can
    /// be stored once that program lets go.
    pub fn is_in_use_elsewhere(&self) -> bool {
        matches!(
            self,
            Self::Sqlite(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
        )
    }

    pub(crate) fn invalid(what: &'static str, value: impl Into<String>) -> Self {
        Self::Invalid {
            what,
            value: value.into(),
        }
    }

    /// Whether this is about what is stored of one document and stays so
    /// however often it is tried: its bytes or its page of the file are
    /// damaged, or it is gone. Nothing of the author's waits to be written
    /// there.
    pub fn is_unreadable(&self) -> bool {
        match self {
            Self::Loro(_) | Self::NotFound(_) | Self::Purged(_) => true,
            Self::Sqlite(error) => is_damage(error),
            _ => false,
        }
    }

    /// Whether the disk has no room left for what was to be written.
    pub fn is_disk_full(&self) -> bool {
        match self {
            Self::Sqlite(error) => error.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull),
            Self::Io(error) => io_is_full(error),
            // The attempt keeps only the words of what stopped it: SQLite's
            // own, or the system's number (28 on Unix, 112 on Windows).
            Self::Migration(failure) => [
                "database or disk is full",
                "(os error 28)",
                "(os error 112)",
            ]
            .iter()
            .any(|full| failure.detail.contains(full)),
            _ => false,
        }
    }

    /// A stable code for reports and logs: which kind of failure, with
    /// SQLite's or the system's own class of error where there is one. Never
    /// a path, an id or text from the library.
    pub fn code(&self) -> String {
        match self {
            Self::Sqlite(error) => match error.sqlite_error_code() {
                Some(code) => format!("sqlite:{}", kebab(&format!("{code:?}"))),
                None => "sqlite".into(),
            },
            Self::Loro(_) => "loro".into(),
            Self::LoroEncode(_) => "loro-encode".into(),
            Self::Io(error) => format!("io:{}", kebab(&format!("{:?}", error.kind()))),
            Self::Migration(failure) => format!("migration:{}", failure.stage.as_str()),
            Self::SchemaNewer { .. } => "schema-newer".into(),
            Self::SchemaMismatch(_) => "schema-mismatch".into(),
            Self::LibraryInUse => "library-in-use".into(),
            Self::LibraryMissing => "library-missing".into(),
            Self::AlreadyOpen(_) => "already-open".into(),
            Self::DocumentsOpen(_) => "documents-open".into(),
            Self::NotFound(_) => "not-found".into(),
            Self::Purged(_) => "purged".into(),
            Self::Closed(_) => "closed".into(),
            Self::WritePanicked(_) => "write-panicked".into(),
            Self::ReadPanicked(_) => "read-panicked".into(),
            Self::Invalid { what, .. } => format!("invalid:{}", kebab(what)),
            Self::OtherDocument(_) => "other-document".into(),
            Self::MissingDependencies(_) => "missing-dependencies".into(),
            Self::IncompleteExport(_) => "incomplete-export".into(),
            Self::Asset(_) => "asset".into(),
            Self::QuotaExceeded { .. } => "quota-exceeded".into(),
            Self::Backup { code, .. } => format!("backup:{code}"),
            Self::Recovery { code, .. } => format!("recovery:{code}"),
            Self::Identity(_) => "identity".into(),
            Self::ReadOnly => "read-only".into(),
            Self::NeedsMigration { .. } => "needs-migration".into(),
            Self::IndexBase { .. } => "index-base".into(),
            Self::AgentSequence { .. } => "agent-sequence".into(),
        }
    }
}

/// Whether SQLite could not read a page of the file it needed: the page is
/// not what it must be, or the disk does not give it.
pub fn is_damage(error: &rusqlite::Error) -> bool {
    // Text that is no text: a damaged page SQLite had no way to tell.
    if matches!(error, rusqlite::Error::Utf8Error(..)) {
        return true;
    }
    error.sqlite_error().is_some_and(|e| {
        e.code == rusqlite::ErrorCode::DatabaseCorrupt
            || e.extended_code == rusqlite::ffi::SQLITE_IOERR_READ
            || e.extended_code == rusqlite::ffi::SQLITE_IOERR_SHORT_READ
    })
}

pub(crate) fn io_is_full(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
    )
}

/// `DatabaseCorrupt` and `integrity check` as `database-corrupt` and
/// `integrity-check`.
fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// A failed migration. Unless it failed while reopening the replaced
/// library ([`MigrationStage::Reopen`]), the source database is byte-for-byte
/// unchanged: the migration ran on a shadow copy that was discarded.
#[derive(Debug, Clone)]
pub struct MigrationFailure {
    pub stage: MigrationStage,
    pub detail: String,
    /// The `VACUUM INTO` copy of the database taken before the attempt
    /// (empty when the attempt failed before writing it).
    pub safety_snapshot: PathBuf,
    /// The recovery receipt of the attempt, if one was written.
    pub recovery_id: Option<String>,
    /// Migrations applied in the source database.
    pub from: usize,
    /// Migrations this build wanted to reach.
    pub to: usize,
}

impl MigrationFailure {
    /// Whether the library file is exactly as it was before the attempt.
    pub fn source_unchanged(&self) -> bool {
        self.stage.source_unchanged()
    }
}

impl std::fmt::Display for MigrationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "library migration {} -> {} failed at {} ({})",
            self.from, self.to, self.stage, self.detail
        )?;
        if self.source_unchanged() {
            f.write_str("; the library was not changed")?;
        } else {
            f.write_str("; the migrated library could not be reopened")?;
        }
        if !self.safety_snapshot.as_os_str().is_empty() {
            write!(f, "; safety snapshot: {}", self.safety_snapshot.display())?;
        }
        Ok(())
    }
}

impl std::error::Error for MigrationFailure {}

#[cfg(test)]
mod tests {
    use super::*;

    fn sqlite(code: std::ffi::c_int) -> StoreError {
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            Some("no such text in a code".into()),
        ))
    }

    #[test]
    fn codes_name_the_kind_of_failure_and_carry_no_text() {
        let cases = [
            (
                sqlite(rusqlite::ffi::SQLITE_CORRUPT),
                "sqlite:database-corrupt",
            ),
            (
                sqlite(rusqlite::ffi::SQLITE_NOTADB),
                "sqlite:not-a-database",
            ),
            (sqlite(rusqlite::ffi::SQLITE_FULL), "sqlite:disk-full"),
            (
                StoreError::Sqlite(rusqlite::Error::QueryReturnedNoRows),
                "sqlite",
            ),
            (
                StoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "/a/path/that/must/not/show",
                )),
                "io:permission-denied",
            ),
            (
                StoreError::SchemaNewer {
                    applied: 10,
                    known: 9,
                },
                "schema-newer",
            ),
            (
                StoreError::SchemaMismatch("a table name".into()),
                "schema-mismatch",
            ),
            (
                StoreError::invalid("integrity check", "row 7 of some table"),
                "invalid:integrity-check",
            ),
            (
                StoreError::Migration(MigrationFailure {
                    stage: MigrationStage::Validate,
                    detail: "detail that must not show".into(),
                    safety_snapshot: PathBuf::from("/a/snapshot/path"),
                    recovery_id: None,
                    from: 8,
                    to: 9,
                }),
                "migration:validate",
            ),
            (
                StoreError::Recovery {
                    recovery_id: "01aa".into(),
                    code: "snapshot-changed",
                },
                "recovery:snapshot-changed",
            ),
            (
                StoreError::AlreadyOpen("node:secret".into()),
                "already-open",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code, "{error}");
        }
    }
}
