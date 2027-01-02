//! What was purged on this device (`purged_doc`, migration 0005), so sync
//! and imports cannot bring it back.
//!
//! - [`Library::purge_doc`] deletes a document with everything stored for it
//!   and, in the same transaction, records it here.
//! - A **book** counts as purged once its last stored document has been
//!   purged locally or its remote catalog purge has arrived and no stored
//!   document remains. Remote child tombstones alone do not close it. Its
//!   device-local state ([`crate::local_state`]), its Agent journals
//!   ([`crate::agent`]) and the Agent settlements of its documents go then
//!   too. Purging a document an Agent session names as its conversation
//!   drops that session's journal at once.
//! - Creating a purged document again ([`crate::OpenDoc::CreateIfMissing`],
//!   [`Library::register`]), or creating any document in a purged book, is
//!   refused with [`StoreError::Purged`]: a remote update for a deleted book
//!   stays out. Opening one with [`crate::OpenDoc::Existing`] is
//!   [`StoreError::NotFound`] as before (nothing is stored); [`Library::purged`]
//!   tells the two apart.
//! - [`Library::purge_book`] deletes a whole book at once, its attachments
//!   included, and records that (`purged_book`, migration 0010) as well as
//!   each document it had.
//! - [`Library::purge_asset`] is the author deleting one attachment for good;
//!   it is recorded (`purged_asset`) even when its bytes never reached this
//!   device. [`Library::remove_book_asset`] only takes bytes away: undoing an
//!   import that failed is not a deletion the other devices should hear of.
//! - Records are kept for good (they are small). Bringing something back on
//!   purpose (the author imports the same 0.1 library again, or the sync
//!   service says another device restored it) first forgets the record:
//!   [`Library::forget_purged`], [`Library::forget_purged_book`].
//!
//! How a purge reaches the sync service and other devices is the sync
//! module's (M36): it uploads [`Library::purges_to_upload`], confirms each
//! with [`Library::mark_purge_uploaded`], and applies the ones it receives
//! with the `apply_remote_*` functions.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, StoreError};
use crate::events::{LocalChange, LocalChangeKind};
use crate::{Library, now_ms, quarantine};

/// The table name purge records carry ([`LocalChange::table`]).
pub const TABLE: &str = "purged_doc";
/// The table name records of whole books carry.
pub const BOOK_TABLE: &str = "purged_book";
/// The table name records of attachments carry.
pub const ASSET_TABLE: &str = "purged_asset";

/// A document purged on this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgedDoc {
    pub doc_id: String,
    pub kind: String,
    pub book_id: Option<String>,
    pub purged_ms: i64,
}

/// A book deleted whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgedBook {
    pub book_id: String,
    pub purged_ms: i64,
}

/// An attachment deleted for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgedAsset {
    pub asset_id: String,
    pub book_id: String,
    pub purged_ms: i64,
}

/// One tombstone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purge {
    Book(PurgedBook),
    Doc(PurgedDoc),
    Asset(PurgedAsset),
}

/// What [`Library::purge_book`] deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BookPurge {
    pub documents: usize,
    pub assets: usize,
}

fn purged_doc(r: &rusqlite::Row<'_>) -> rusqlite::Result<PurgedDoc> {
    Ok(PurgedDoc {
        doc_id: r.get(0)?,
        kind: r.get(1)?,
        book_id: r.get(2)?,
        purged_ms: r.get(3)?,
    })
}

pub(crate) fn is_purged(conn: &Connection, doc_id: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM purged_doc WHERE doc_id = ?1")?
        .query_row([doc_id], |_| Ok(()))
        .optional()?
        .is_some())
}

pub(crate) fn book_purged(conn: &Connection, book_id: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM purged_book WHERE book_id = ?1)
               OR (EXISTS (SELECT 1 FROM purged_doc WHERE book_id = ?1 AND closes_book = 1)
                 AND NOT EXISTS (SELECT 1 FROM loro_doc WHERE book_id = ?1))",
        )?
        .query_row([book_id], |r| r.get(0))?)
}

/// Refuse to create `doc_id` (in `book_id`) when it, or its book, was
/// purged. Run inside the creating transaction.
pub(crate) fn check_creatable(
    conn: &Connection,
    doc_id: &str,
    book_id: Option<&str>,
) -> Result<()> {
    if is_purged(conn, doc_id)? || book_id.map(|b| book_purged(conn, b)).transpose()? == Some(true)
    {
        return Err(StoreError::Purged(doc_id.into()));
    }
    Ok(())
}

/// Refuse to store bytes of an attachment that was purged, or whose book
/// was.
pub(crate) fn check_asset_creatable(
    conn: &Connection,
    asset_id: &str,
    book_id: &str,
) -> Result<()> {
    let purged: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM purged_asset WHERE asset_id = ?1)")?
        .query_row([asset_id], |r| r.get(0))?;
    if purged || book_purged(conn, book_id)? {
        return Err(StoreError::Purged(asset_id.into()));
    }
    Ok(())
}

/// Delete everything stored for `record`'s document and record it as purged,
/// inside the purging transaction. Returns the local changes to announce
/// after the commit.
pub(crate) fn purge_doc_rows(
    conn: &Connection,
    record: &PurgedDoc,
    closes_book: bool,
    uploaded_ms: Option<i64>,
) -> Result<Vec<LocalChange>> {
    for table in [
        "loro_update",
        "loro_snapshot",
        "loro_head",
        "loro_peer",
        "sync_doc",
        "history_label",
        "loro_doc",
    ] {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE doc_id = ?1"))?
            .execute([&record.doc_id])?;
    }
    crate::index::delete_index(conn, &record.doc_id)?;
    conn.prepare_cached(
        "INSERT INTO purged_doc (doc_id, kind, book_id, purged_ms, closes_book, uploaded_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        record.doc_id,
        record.kind,
        record.book_id,
        record.purged_ms,
        closes_book,
        uploaded_ms
    ])?;
    let mut changes = vec![LocalChange::new(
        TABLE,
        &record.doc_id,
        LocalChangeKind::Insert,
    )];
    // The Agent sessions whose conversation this document was. By the id
    // the sessions name, not by the kind: the store knows no kind names.
    changes.extend(crate::agent::forget(conn, Some(&record.doc_id), None)?);
    changes.extend(quarantine::forget(
        conn,
        "channel = 'docs' AND subject = ?1",
        &[&record.doc_id],
    )?);
    Ok(changes)
}

/// Drop what this device keeps beside the documents of a book that is gone.
/// `kept`: the scopes of device-local state that stay
/// ([`Library::keep_after_purge`]).
pub(crate) fn forget_book_rows(
    conn: &Connection,
    book_id: &str,
    kept: &[String],
) -> Result<Vec<LocalChange>> {
    let mut changes = crate::local_state::forget_book(conn, book_id, kept)?;
    changes.extend(crate::agent::forget(conn, None, Some(book_id))?);
    changes.extend(forget_settlements(conn, book_id)?);
    changes.extend(quarantine::forget(conn, "book_id = ?1", &[&book_id])?);
    Ok(changes)
}

/// Drop the Agent settlements of a purged book's documents. While the book
/// lives they stay, even for a document purged alone (the sessions that
/// made them still show them); once the book is gone nothing can be undone
/// and their summaries are the book's last words on this device.
fn forget_settlements(conn: &Connection, book_id: &str) -> Result<Vec<LocalChange>> {
    let deleted = conn
        .prepare_cached(
            "DELETE FROM agent_settlement
             WHERE doc_id IN (SELECT doc_id FROM purged_doc WHERE book_id = ?1)",
        )?
        .execute([book_id])?;
    Ok(if deleted > 0 {
        vec![LocalChange::new(
            "agent_settlement",
            book_id,
            LocalChangeKind::Delete,
        )]
    } else {
        Vec::new()
    })
}

impl Library {
    /// The purge record of `doc_id`, if it was purged on this device.
    pub fn purged(&self, doc_id: &str) -> Result<Option<PurgedDoc>> {
        Ok(self
            .reader()
            .query_row(
                "SELECT doc_id, kind, book_id, purged_ms FROM purged_doc WHERE doc_id = ?1",
                [doc_id],
                purged_doc,
            )
            .optional()?)
    }

    /// Documents purged on this device, oldest first; with `book_id`, only
    /// that book's. The documents of a book kept on this device
    /// ([`Library::keep_local`]) are left out: sync reads this list, and
    /// they never left the device.
    pub fn purged_docs(&self, book_id: Option<&str>) -> Result<Vec<PurgedDoc>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT doc_id, kind, book_id, purged_ms FROM purged_doc
             WHERE (?1 IS NULL OR book_id = ?1)
               AND (book_id IS NULL OR book_id NOT IN (SELECT book_id FROM local_book))
             ORDER BY purged_ms, doc_id",
        )?;
        let rows = stmt
            .query_map(params![book_id], purged_doc)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Whether `book_id` was purged locally or by a remote catalog purge and none is
    /// stored any more.
    pub fn book_purged(&self, book_id: &str) -> Result<bool> {
        book_purged(&self.reader(), book_id)
    }

    /// Let `doc_id` be created again (it stays deleted until someone does).
    /// False when there was no record.
    pub fn forget_purged(&self, doc_id: &str) -> Result<bool> {
        self.local_write(|tx| {
            let n = tx.execute("DELETE FROM purged_doc WHERE doc_id = ?1", [doc_id])?;
            if n > 0 {
                tx.changed(LocalChange::new(TABLE, doc_id, LocalChangeKind::Delete));
            }
            Ok(n > 0)
        })
    }

    /// Let `book_id`, its documents and its attachments be created again;
    /// returns how many records went.
    pub fn forget_purged_book(&self, book_id: &str) -> Result<usize> {
        self.local_write(|tx| {
            let mut n = 0;
            for (table, key) in [
                (TABLE, "doc_id"),
                (ASSET_TABLE, "asset_id"),
                (BOOK_TABLE, "book_id"),
            ] {
                let ids: Vec<String> = tx
                    .prepare(&format!(
                        "DELETE FROM {table} WHERE book_id = ?1 RETURNING {key}"
                    ))?
                    .query_map([book_id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                n += ids.len();
                for id in ids {
                    tx.changed(LocalChange::new(table, id, LocalChangeKind::Delete));
                }
            }
            Ok(n)
        })
    }

    /// Books deleted whole, oldest first; the ones kept on this device
    /// ([`Library::keep_local`]) are left out.
    pub fn purged_books(&self) -> Result<Vec<PurgedBook>> {
        self.local_read(|conn| book_purges(conn, "1"))
    }

    /// Attachments deleted for good, oldest first; those of books kept on
    /// this device are left out.
    pub fn purged_assets(&self) -> Result<Vec<PurgedAsset>> {
        self.local_read(|conn| asset_purges(conn, "1"))
    }

    /// The tombstones the sync service has not taken yet. One for a book
    /// stands for all it held, so its documents and attachments are not
    /// listed beside it.
    pub fn purges_to_upload(&self) -> Result<Vec<Purge>> {
        self.local_read(|conn| {
            let mut all: Vec<Purge> = book_purges(conn, "uploaded_ms IS NULL")?
                .into_iter()
                .map(Purge::Book)
                .collect();
            let docs = conn
                .prepare_cached(
                    "SELECT doc_id, kind, book_id, purged_ms FROM purged_doc
                     WHERE uploaded_ms IS NULL AND (book_id IS NULL OR
                       (book_id NOT IN (SELECT book_id FROM local_book)
                        AND book_id NOT IN (SELECT book_id FROM purged_book)))
                     ORDER BY purged_ms, doc_id",
                )?
                .query_map([], purged_doc)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            all.extend(docs.into_iter().map(Purge::Doc));
            let assets = asset_purges(
                conn,
                "uploaded_ms IS NULL AND book_id NOT IN (SELECT book_id FROM purged_book)",
            )?;
            all.extend(assets.into_iter().map(Purge::Asset));
            Ok(all)
        })
    }

    /// Record that the sync service has a tombstone. False when it is not
    /// recorded here (any more).
    pub fn mark_purge_uploaded(&self, purge: &Purge) -> Result<bool> {
        let (table, key, id) = match purge {
            Purge::Book(b) => (BOOK_TABLE, "book_id", &b.book_id),
            Purge::Doc(d) => (TABLE, "doc_id", &d.doc_id),
            Purge::Asset(a) => (ASSET_TABLE, "asset_id", &a.asset_id),
        };
        self.local_write(|tx| {
            let n = set_uploaded(tx, table, key, id, Some(now_ms()))?;
            if n > 0 {
                tx.changed(LocalChange::new(table, id, LocalChangeKind::Update));
            }
            Ok(n > 0)
        })
    }

    /// The author deletes an attachment for good: its rows go and the
    /// deletion is recorded in one transaction, then its directory. Bytes
    /// stored for another book under the same id are left alone, and nothing
    /// is recorded. Returns whether bytes were stored here.
    pub fn purge_asset(&self, book_id: &str, asset_id: &str) -> Result<bool> {
        self.purge_asset_as(
            &PurgedAsset {
                asset_id: asset_id.into(),
                book_id: book_id.into(),
                purged_ms: now_ms(),
            },
            None,
        )
    }

    /// Take back an attachment no document ever named (its caller stored
    /// bytes the book turned out to have already). The deletion is recorded
    /// only when some of it was uploaded: nothing but this would ever tell
    /// the sync service to let go of it.
    pub fn discard_asset(&self, book_id: &str, asset_id: &str) -> Result<bool> {
        let uploaded: bool = self.local_read(|conn| {
            Ok(conn
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM asset
                     WHERE asset_id = ?1 AND uploaded_ms IS NOT NULL)",
                )?
                .query_row([asset_id], |r| r.get(0))?)
        })?;
        if uploaded {
            self.purge_asset(book_id, asset_id)
        } else {
            self.remove_book_asset(book_id, asset_id)
        }
    }

    /// The sync service has just taken bytes of an attachment that may have
    /// been taken back here while they were on their way: when nothing of it
    /// is stored any more, its deletion is recorded after all.
    pub fn purge_discarded_asset(&self, book_id: &str, asset_id: &str) -> Result<()> {
        let stored: bool = self.local_read(|conn| {
            Ok(conn
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM asset WHERE asset_id = ?1)")?
                .query_row([asset_id], |r| r.get(0))?)
        })?;
        if !stored {
            self.purge_asset(book_id, asset_id)?;
        }
        Ok(())
    }

    /// Apply another device's deletion of an attachment. An attachment this
    /// device knows under another book is [`StoreError::OtherDocument`].
    pub fn apply_remote_asset_purge(&self, record: &PurgedAsset) -> Result<bool> {
        self.purge_asset_as(record, Some(now_ms()))
    }

    fn purge_asset_as(&self, record: &PurgedAsset, uploaded_ms: Option<i64>) -> Result<bool> {
        let PurgedAsset {
            asset_id, book_id, ..
        } = record;
        // Refuse ids that name no directory before anything is recorded.
        crate::asset::sanitized_segment(asset_id)?;
        crate::asset::sanitized_segment(book_id)?;
        let stored = self.local_write(|tx| {
            let owner: Option<String> = tx
                .prepare_cached(
                    "SELECT book_id FROM asset WHERE asset_id = ?1
                     UNION ALL SELECT book_id FROM purged_asset WHERE asset_id = ?1 LIMIT 1",
                )?
                .query_row([asset_id], |r| r.get(0))
                .optional()?;
            if owner.is_some_and(|owner| owner != *book_id) {
                return match uploaded_ms {
                    Some(_) => Err(StoreError::OtherDocument(asset_id.clone())),
                    None => Ok(false),
                };
            }
            let new = tx
                .prepare_cached(
                    "INSERT INTO purged_asset (asset_id, book_id, purged_ms, uploaded_ms)
                     VALUES (?1, ?2, ?3, ?4) ON CONFLICT (asset_id) DO NOTHING",
                )?
                .execute(params![asset_id, book_id, record.purged_ms, uploaded_ms])?;
            if new == 0 {
                set_uploaded(tx, ASSET_TABLE, "asset_id", asset_id, uploaded_ms)?;
            } else {
                tx.changed(LocalChange::new(
                    ASSET_TABLE,
                    asset_id,
                    LocalChangeKind::Insert,
                ));
            }
            for change in
                quarantine::forget(tx, "channel = 'assets' AND subject = ?1", &[&asset_id])?
            {
                tx.changed(change);
            }
            let rows = tx
                .prepare_cached("DELETE FROM asset WHERE asset_id = ?1")?
                .execute([asset_id])?;
            Ok(rows > 0)
        })?;
        if stored {
            self.delete_asset_files(book_id, asset_id)?;
        }
        Ok(stored)
    }

    /// Delete a whole book for good: its documents with everything stored
    /// for them, its attachments and its device-local state, in one
    /// transaction that also records the deletion; then the attachments'
    /// directories. Refused, with nothing deleted, while one of its
    /// documents is open.
    pub fn purge_book(&self, book_id: &str) -> Result<BookPurge> {
        self.purge_book_as(
            &PurgedBook {
                book_id: book_id.into(),
                purged_ms: now_ms(),
            },
            None,
        )
    }

    /// Apply another device's deletion of a whole book, seen here or not.
    pub fn apply_remote_book_purge(&self, record: &PurgedBook) -> Result<BookPurge> {
        self.purge_book_as(record, Some(now_ms()))
    }

    /// Whether the device-local state of `scope` stays when its book is
    /// deleted for good. Whoever has something of the book outside the
    /// library (the Markdown folder's files) asks for it while it runs,
    /// clears that away afterwards and removes the rows itself.
    pub fn keep_after_purge(&self, scope: &str, keep: bool) {
        let mut kept = self.kept_scopes();
        if keep {
            kept.insert(scope.to_owned());
        } else {
            kept.remove(scope);
        }
    }

    fn kept_scopes(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeSet<String>> {
        self.inner
            .kept_scopes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn purge_book_as(&self, record: &PurgedBook, uploaded_ms: Option<i64>) -> Result<BookPurge> {
        let book_id = &record.book_id;
        if book_id.is_empty() {
            return Err(StoreError::invalid("purged book", book_id));
        }
        let (docs, assets, changes) = {
            // No document can be opened while this is held, so none of the
            // book's appears after the check.
            let _closed = self.wait_until_closed(|conn| {
                Ok(conn
                    .prepare_cached("SELECT doc_id FROM loro_doc WHERE book_id = ?1")?
                    .query_map([book_id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?)
            })?;
            let kept: Vec<String> = self.kept_scopes().iter().cloned().collect();
            let conn = self.writer();
            let tx = conn.unchecked_transaction()?;
            let purged = purge_book_rows(&tx, record, uploaded_ms, &kept)?;
            tx.commit()?;
            purged
        };
        for doc in &docs {
            self.notify_local(LocalChange::new("doc", doc, LocalChangeKind::Delete));
        }
        for change in changes {
            self.notify_local(change);
        }
        for asset in &assets {
            // The deletion is recorded; a directory that would not go only
            // costs its space.
            if let Err(e) = self.delete_asset_files(book_id, asset) {
                log::warn!("deleting the files of asset {asset} failed: {e}");
            }
        }
        Ok(BookPurge {
            documents: docs.len(),
            assets: assets.len(),
        })
    }
}

/// Note when the service took a tombstone, unless that is known.
fn set_uploaded(
    conn: &Connection,
    table: &str,
    key: &str,
    id: &str,
    uploaded_ms: Option<i64>,
) -> Result<usize> {
    Ok(conn
        .prepare_cached(&format!(
            "UPDATE {table} SET uploaded_ms = COALESCE(uploaded_ms, ?2) WHERE {key} = ?1"
        ))?
        .execute(params![id, uploaded_ms])?)
}

/// The rows of [`Library::purge_book`]; returns the documents and the
/// attachments that were stored, and what to announce after the commit.
fn purge_book_rows(
    conn: &Connection,
    record: &PurgedBook,
    uploaded_ms: Option<i64>,
    kept: &[String],
) -> Result<(Vec<String>, Vec<String>, Vec<LocalChange>)> {
    let book_id = &record.book_id;
    let docs: Vec<PurgedDoc> = conn
        .prepare_cached("SELECT doc_id, kind, book_id, ?2 FROM loro_doc WHERE book_id = ?1")?
        .query_map(params![book_id, record.purged_ms], purged_doc)?
        .collect::<rusqlite::Result<_>>()?;
    let mut changes = Vec::new();
    for doc in &docs {
        changes.extend(purge_doc_rows(conn, doc, true, None)?);
    }
    let new = conn
        .prepare_cached(
            "INSERT INTO purged_book (book_id, purged_ms, uploaded_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT (book_id) DO NOTHING",
        )?
        .execute(params![book_id, record.purged_ms, uploaded_ms])?;
    if new == 0 {
        set_uploaded(conn, BOOK_TABLE, "book_id", book_id, uploaded_ms)?;
    } else {
        changes.push(LocalChange::new(
            BOOK_TABLE,
            book_id,
            LocalChangeKind::Insert,
        ));
    }
    changes.extend(forget_book_rows(conn, book_id, kept)?);
    let mut assets: Vec<String> = conn
        .prepare_cached("DELETE FROM asset WHERE book_id = ?1 RETURNING asset_id")?
        .query_map([book_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assets.sort();
    assets.dedup();
    let docs = docs.into_iter().map(|d| d.doc_id).collect();
    Ok((docs, assets, changes))
}

fn book_purges(conn: &Connection, clause: &str) -> Result<Vec<PurgedBook>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT book_id, purged_ms FROM purged_book
             WHERE {clause} AND book_id NOT IN (SELECT book_id FROM local_book)
             ORDER BY purged_ms, book_id"
        ))?
        .query_map([], |r| {
            Ok(PurgedBook {
                book_id: r.get(0)?,
                purged_ms: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn asset_purges(conn: &Connection, clause: &str) -> Result<Vec<PurgedAsset>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT asset_id, book_id, purged_ms FROM purged_asset
             WHERE {clause} AND book_id NOT IN (SELECT book_id FROM local_book)
             ORDER BY purged_ms, asset_id"
        ))?
        .query_map([], |r| {
            Ok(PurgedAsset {
                asset_id: r.get(0)?,
                book_id: r.get(1)?,
                purged_ms: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}
