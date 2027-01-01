//! Books that stay on this device (`local_book`, migration 0008).
//!
//! dr-workspace edits a project template in a working copy: a project made
//! from the template that never leaves the device (`project-templates.md`
//! §12, `handoff/v5-tracks.md` DW). The store is where what leaves the
//! device is decided, so it keeps the mark:
//!
//! - [`Library::keep_local`] marks a book before its first document is
//!   written, so no sync cycle in between can see one.
//! - Sync's lists leave a marked book out: [`Library::docs_with_local_changes`],
//!   [`Library::export_for_upload`], [`Library::syncable_docs`] (the documents
//!   sync may register), [`Library::docs_to_register`],
//!   [`Library::purged_docs`], [`Library::purges_to_upload`] and
//!   [`Library::assets_pending_upload`].
//! - A mark is kept for good (it is small), like a purge record: purging the
//!   book's documents records them as purged as usual, and those records
//!   never upload either. [`Library::local_books`] lists only the marked
//!   books that still have a stored document.
//! - `note` belongs to the module that marked the book; the store never
//!   reads it.
//!
//! A book being written document by document (a new project, an import) is
//! marked too until it is whole ([`Library::begin_book`],
//! [`Library::finish_book`]): sync takes no half of it, and when the App
//! stops in the middle, the next open of the library removes what there is
//! of it. [`Library::local_books`] does not list these.
//!
//! Nor does it list a book the App put into an account's library by itself
//! (a built-in sample): that is kept here as long as the author has done
//! nothing to it ([`Library::hold_book`]), and is an ordinary book from then
//! on ([`Library::release_held_book`]). An account with nothing else in it
//! stays one that holds nothing.

use rusqlite::{OptionalExtension, params};

use crate::error::{Result, StoreError};
use crate::events::{LocalChange, LocalChangeKind};
use crate::library::DocInfo;
use crate::{Library, now_ms};

/// The table name local-book changes carry ([`LocalChange::table`]).
pub const TABLE: &str = "local_book";

/// The note of a book that is not whole yet ([`Library::begin_book`]).
const UNFINISHED: &str = "unfinished";

/// The note of a book the author has done nothing to ([`Library::hold_book`]).
const HELD: &str = "held";

/// A book kept on this device that still has a stored document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalBook {
    pub book_id: String,
    pub note: String,
    pub created_ms: i64,
}

/// A book the author has done nothing to yet ([`Library::hold_book`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldBook {
    pub book_id: String,
    /// Its documents and the last stored change of any of them: another
    /// stamp means that something was written since.
    pub stamp: (i64, i64),
}

impl Library {
    /// Keep `book_id` on this device from now on: sync never lists its
    /// documents, asset bytes or purge records. Call it before the book's
    /// first document is written. Refused for a book that already has a
    /// stored document or was marked before.
    pub fn keep_local(&self, book_id: &str, note: &str) -> Result<()> {
        if book_id.is_empty() {
            return Err(StoreError::invalid("local book", book_id));
        }
        self.local_write(|tx| {
            let stored: bool = tx
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM loro_doc WHERE book_id = ?1)")?
                .query_row([book_id], |r| r.get(0))?;
            let marked: bool = tx
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM local_book WHERE book_id = ?1)")?
                .query_row([book_id], |r| r.get(0))?;
            if stored || marked {
                return Err(StoreError::invalid(
                    "local book",
                    format!("{book_id} already has documents"),
                ));
            }
            tx.prepare_cached(
                "INSERT INTO local_book (book_id, note, created_ms) VALUES (?1, ?2, ?3)",
            )?
            .execute(params![book_id, note, now_ms()])?;
            tx.changed(LocalChange::new(TABLE, book_id, LocalChangeKind::Insert));
            Ok(())
        })
    }

    /// `book_id`, when it is kept on this device and still has a stored
    /// document.
    pub fn local_book(&self, book_id: &str) -> Result<Option<LocalBook>> {
        Ok(self
            .reader()
            .prepare_cached(
                "SELECT book_id, note, created_ms FROM local_book l WHERE book_id = ?1
                   AND note NOT IN ('unfinished', 'held') AND EXISTS (SELECT 1 FROM loro_doc d WHERE d.book_id = l.book_id)",
            )?
            .query_row([book_id], |r| {
                Ok(LocalBook {
                    book_id: r.get(0)?,
                    note: r.get(1)?,
                    created_ms: r.get(2)?,
                })
            })
            .optional()?)
    }

    /// The books kept on this device that still have a stored document,
    /// oldest first.
    pub fn local_books(&self) -> Result<Vec<LocalBook>> {
        Ok(self
            .reader()
            .prepare_cached(
                "SELECT book_id, note, created_ms FROM local_book l
                 WHERE note NOT IN ('unfinished', 'held')
                   AND EXISTS (SELECT 1 FROM loro_doc d WHERE d.book_id = l.book_id)
                 ORDER BY created_ms, book_id",
            )?
            .query_map([], |r| {
                Ok(LocalBook {
                    book_id: r.get(0)?,
                    note: r.get(1)?,
                    created_ms: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// `book_id` is about to be written, its book document last. Call it
    /// before anything of the book is stored, and [`Library::finish_book`]
    /// when all of it is.
    pub fn begin_book(&self, book_id: &str) -> Result<()> {
        self.keep_local(book_id, UNFINISHED)
    }

    /// Whether `book_id` is still being written ([`Library::begin_book`]).
    pub fn is_unfinished_book(&self, book_id: &str) -> Result<bool> {
        Ok(self
            .reader()
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM local_book WHERE book_id = ?1 AND note = ?2)",
            )?
            .query_row([book_id, UNFINISHED], |r| r.get(0))?)
    }

    /// The book of [`Library::begin_book`] is whole, or gone again.
    pub fn finish_book(&self, book_id: &str) -> Result<()> {
        self.unmark(book_id, UNFINISHED)
    }

    /// The book of [`Library::begin_book`] is whole, and the App's own doing:
    /// it stays on this device until [`Library::release_held_book`].
    pub fn hold_book(&self, book_id: &str) -> Result<()> {
        self.local_write(|tx| {
            let n = tx.execute(
                "UPDATE local_book SET note = ?3 WHERE book_id = ?1 AND note = ?2",
                [book_id, UNFINISHED, HELD],
            )?;
            if n == 0 {
                return Err(StoreError::invalid(
                    "local book",
                    format!("{book_id} is not being written"),
                ));
            }
            tx.changed(LocalChange::new(TABLE, book_id, LocalChangeKind::Update));
            Ok(())
        })
    }

    /// The books [`Library::hold_book`] holds, one that was deleted since
    /// too.
    pub fn held_books(&self) -> Result<Vec<HeldBook>> {
        Ok(self
            .reader()
            .prepare_cached(
                "SELECT l.book_id, COUNT(d.doc_id), COALESCE(MAX(h.seq), 0)
                 FROM local_book l
                 LEFT JOIN loro_doc d ON d.book_id = l.book_id
                 LEFT JOIN loro_head h ON h.doc_id = d.doc_id
                 WHERE l.note = ?1 GROUP BY l.book_id ORDER BY l.book_id",
            )?
            .query_map([HELD], |r| {
                Ok(HeldBook {
                    book_id: r.get(0)?,
                    stamp: (r.get(1)?, r.get(2)?),
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The author did something to `book_id`: sync takes all of it from now
    /// on, its purge records too.
    pub fn release_held_book(&self, book_id: &str) -> Result<()> {
        self.unmark(book_id, HELD)
    }

    fn unmark(&self, book_id: &str, note: &str) -> Result<()> {
        self.local_write(|tx| {
            let n = tx.execute(
                "DELETE FROM local_book WHERE book_id = ?1 AND note = ?2",
                [book_id, note],
            )?;
            if n > 0 {
                tx.changed(LocalChange::new(TABLE, book_id, LocalChangeKind::Delete));
            }
            Ok(())
        })
    }

    /// Settles the books that were being written when the App last stopped:
    /// one whose book document has its content is whole, anything less goes.
    pub(crate) fn settle_unfinished_books(&self) -> Result<()> {
        let books: Vec<String> = self
            .reader()
            .prepare("SELECT book_id FROM local_book WHERE note = ?1")?
            .query_map([UNFINISHED], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for book in &books {
            // Its first stored change only makes the document.
            let whole = self
                .head(&format!("book:{book}"))?
                .is_some_and(|head| head.seq > 1);
            if !whole {
                let gone = self.purge_book(book)?;
                self.forget_purged_book(book)?;
                log::info!(
                    "a book that was never finished was removed: {} documents, {} attachments",
                    gone.documents,
                    gone.assets
                );
            }
            self.finish_book(book)?;
        }
        if !books.is_empty() {
            // An attachment that was being written has no row yet.
            self.collect_asset_garbage()?;
        }
        Ok(())
    }

    /// Whether `doc_id` belongs to a book kept on this device.
    pub fn is_local_doc(&self, doc_id: &str) -> Result<bool> {
        Ok(self
            .reader()
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM loro_doc WHERE doc_id = ?1
                   AND book_id IN (SELECT book_id FROM local_book))",
            )?
            .query_row([doc_id], |r| r.get(0))?)
    }

    /// Every stored document sync may know of: [`Library::docs`] of the
    /// whole library without the books kept on this device.
    pub fn syncable_docs(&self) -> Result<Vec<DocInfo>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT doc_id, kind, book_id FROM loro_doc
             WHERE book_id IS NULL OR book_id NOT IN (SELECT book_id FROM local_book)
             ORDER BY doc_id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(DocInfo {
                    doc_id: r.get(0)?,
                    kind: r.get(1)?,
                    book_id: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}

impl Library {
    /// Replace the note of a book kept on this device (its owner's record).
    /// False when the book was never marked.
    pub fn set_local_note(&self, book_id: &str, note: &str) -> Result<bool> {
        self.local_write(|tx| {
            let n = tx
                .prepare_cached(
                    "UPDATE local_book SET note = ?2 WHERE book_id = ?1 AND note != ?2",
                )?
                .execute(params![book_id, note])?;
            if n > 0 {
                tx.changed(LocalChange::new(TABLE, book_id, LocalChangeKind::Update));
            }
            let marked: bool = tx
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM local_book WHERE book_id = ?1)")?
                .query_row([book_id], |r| r.get(0))?;
            Ok(marked)
        })
    }
}
