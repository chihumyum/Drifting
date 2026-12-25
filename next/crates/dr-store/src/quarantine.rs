//! Sync records this device could not use (`sync_quarantine`, migration
//! 0010), set aside so they hold up nothing else.
//!
//! - A row keeps the record's metadata as the service listed it, so it can
//!   be fetched and tried again without reading the feed from the start.
//! - The engine decides when to try again, from the reason, the attempts and
//!   the App version of the last one. [`LocalTx::quarantine`] counts an
//!   attempt; a record that worked, or is no longer needed, goes with
//!   [`LocalTx::release_quarantined`].
//! - Both work inside a [`Library::local_write`], so a page's records and
//!   the cursor past them are one transaction.
//! - Purging a document, attachment or book drops what was set aside for it.

use loro::LoroError;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, StoreError};
use crate::events::{LocalChange, LocalChangeKind};
use crate::library::LocalTx;
use crate::{Library, now_ms};

/// The table name quarantine changes carry ([`LocalChange::table`]).
pub const TABLE: &str = "sync_quarantine";

/// Why a sync record is set aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum QuarantineReason {
    /// Its bytes are not what they should be: the hash is wrong, they do not
    /// decompress, or Loro cannot read them.
    Damaged,
    /// It builds on operations this device does not have, or the service no
    /// longer has its bytes.
    MissingBase,
    /// Of a type, format or encoding this version does not know. Worth
    /// another try with another version.
    Unsupported,
    /// It contradicts what this device knows the document to be.
    Identity,
    /// A tombstone whose document is open here; it applies once closed.
    Busy,
}

impl QuarantineReason {
    pub const ALL: [Self; 5] = [
        Self::Damaged,
        Self::MissingBase,
        Self::Unsupported,
        Self::Identity,
        Self::Busy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Damaged => "damaged",
            Self::MissingBase => "missing-base",
            Self::Unsupported => "unsupported",
            Self::Identity => "identity",
            Self::Busy => "busy",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// The class of an error an update was refused with. What Loro cannot
    /// read is damaged, unless it says a later version wrote it. What reads
    /// fine and an import guard turns away is a kind of content this version
    /// does not take; asking for the same bytes again would not help.
    pub fn of(error: &StoreError) -> Self {
        match error {
            StoreError::Loro(
                LoroError::IncompatibleFutureEncodingError(_)
                | LoroError::ImportUnsupportedEncodingMode,
            ) => Self::Unsupported,
            StoreError::Loro(_) => Self::Damaged,
            StoreError::MissingDependencies(_) => Self::MissingBase,
            StoreError::OtherDocument(_) => Self::Identity,
            StoreError::AlreadyOpen(_) => Self::Busy,
            _ => Self::Unsupported,
        }
    }
}

/// The part of the feed a record came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SyncChannel {
    Docs,
    Assets,
}

impl SyncChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Docs => "docs",
            Self::Assets => "assets",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Docs, Self::Assets]
            .into_iter()
            .find(|c| c.as_str() == s)
    }
}

/// A record to set aside.
#[derive(Clone, Debug)]
pub struct QuarantineEntry<'a> {
    pub channel: SyncChannel,
    /// The service's id of the record.
    pub object_id: &'a str,
    pub seq: u64,
    /// The document or attachment it is about, and that one's book.
    pub subject: Option<&'a str>,
    pub book_id: Option<&'a str>,
    pub reason: QuarantineReason,
    /// What went wrong, for a report.
    pub detail: &'a str,
    /// The record as the service listed it.
    pub record_json: &'a str,
}

/// A record set aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quarantined {
    pub channel: SyncChannel,
    pub object_id: String,
    pub seq: u64,
    pub subject: Option<String>,
    pub book_id: Option<String>,
    pub reason: QuarantineReason,
    pub detail: String,
    pub record_json: String,
    /// The App version of the last attempt.
    pub app_version: String,
    pub first_ms: i64,
    pub last_ms: i64,
    pub attempts: u32,
}

const COLUMNS: &str = "channel, object_id, seq, subject, book_id, reason, detail, record_json, \
                       app_version, first_ms, last_ms, attempts";

fn quarantined(r: &rusqlite::Row<'_>) -> rusqlite::Result<Quarantined> {
    let unknown = |column: usize, value: String| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            format!("unknown value {value}").into(),
        )
    };
    let channel: String = r.get(0)?;
    let reason: String = r.get(5)?;
    Ok(Quarantined {
        channel: SyncChannel::parse(&channel).ok_or_else(|| unknown(0, channel))?,
        object_id: r.get(1)?,
        seq: r.get::<_, i64>(2)? as u64,
        subject: r.get(3)?,
        book_id: r.get(4)?,
        reason: QuarantineReason::parse(&reason).ok_or_else(|| unknown(5, reason))?,
        detail: r.get(6)?,
        record_json: r.get(7)?,
        app_version: r.get(8)?,
        first_ms: r.get(9)?,
        last_ms: r.get(10)?,
        attempts: r.get(11)?,
    })
}

/// Drop the rows `clause` selects inside the caller's transaction; returns
/// their changes, to announce after the commit.
pub(crate) fn forget(
    conn: &Connection,
    clause: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Result<Vec<LocalChange>> {
    let ids: Vec<String> = conn
        .prepare_cached(&format!(
            "DELETE FROM sync_quarantine WHERE {clause} RETURNING object_id"
        ))?
        .query_map(args, |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids
        .into_iter()
        .map(|id| LocalChange::new(TABLE, id, LocalChangeKind::Delete))
        .collect())
}

impl LocalTx<'_> {
    /// Set a record aside, or count another failed attempt at one that is.
    /// Returns how many attempts it has had.
    pub fn quarantine(&mut self, entry: &QuarantineEntry<'_>, app_version: &str) -> Result<u32> {
        if entry.object_id.is_empty() {
            return Err(StoreError::invalid("sync record", entry.object_id));
        }
        let attempts: u32 = self
            .prepare_cached(
                "INSERT INTO sync_quarantine (object_id, channel, seq, subject, book_id, reason,
                   detail, record_json, app_version, first_ms, last_ms, attempts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, 1)
                 ON CONFLICT (object_id) DO UPDATE SET channel = excluded.channel,
                   seq = excluded.seq, subject = excluded.subject, book_id = excluded.book_id,
                   reason = excluded.reason, detail = excluded.detail,
                   record_json = excluded.record_json, app_version = excluded.app_version,
                   last_ms = excluded.last_ms, attempts = attempts + 1
                 RETURNING attempts",
            )?
            .query_row(
                params![
                    entry.object_id,
                    entry.channel.as_str(),
                    entry.seq as i64,
                    entry.subject,
                    entry.book_id,
                    entry.reason.as_str(),
                    entry.detail,
                    entry.record_json,
                    app_version,
                    now_ms()
                ],
                |r| r.get(0),
            )?;
        let kind = if attempts == 1 {
            LocalChangeKind::Insert
        } else {
            LocalChangeKind::Update
        };
        self.changed(LocalChange::new(TABLE, entry.object_id, kind));
        Ok(attempts)
    }

    /// Drop a record that was set aside; false when it was not.
    pub fn release_quarantined(&mut self, object_id: &str) -> Result<bool> {
        let changes = forget(self, "object_id = ?1", &[&object_id])?;
        let found = !changes.is_empty();
        for change in changes {
            self.changed(change);
        }
        Ok(found)
    }
}

impl Library {
    /// [`LocalTx::quarantine`] in a transaction of its own, as this App
    /// version.
    pub fn quarantine(&self, entry: &QuarantineEntry<'_>) -> Result<u32> {
        self.local_write(|tx| tx.quarantine(entry, &self.options().app_version))
    }

    /// [`LocalTx::release_quarantined`] in a transaction of its own.
    pub fn release_quarantined(&self, object_id: &str) -> Result<bool> {
        self.local_write(|tx| tx.release_quarantined(object_id))
    }

    /// Every record set aside, in the feed's order.
    pub fn quarantined(&self) -> Result<Vec<Quarantined>> {
        self.local_read(|conn| {
            Ok(conn
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM sync_quarantine ORDER BY channel, seq, object_id"
                ))?
                .query_map([], quarantined)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The records of one document or attachment that are set aside, in the
    /// feed's order. Worth another try when something it lacked arrives.
    pub fn quarantined_of(&self, channel: SyncChannel, subject: &str) -> Result<Vec<Quarantined>> {
        self.local_read(|conn| {
            Ok(conn
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM sync_quarantine WHERE channel = ?1 AND subject = ?2
                     ORDER BY seq, object_id"
                ))?
                .query_map(params![channel.as_str(), subject], quarantined)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn quarantined_record(&self, object_id: &str) -> Result<Option<Quarantined>> {
        self.local_read(|conn| {
            Ok(conn
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM sync_quarantine WHERE object_id = ?1"
                ))?
                .query_row([object_id], quarantined)
                .optional()?)
        })
    }
}
