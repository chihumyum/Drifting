//! What only this device remembers of a book, taken along when the book is
//! copied to another library on it with its ids unchanged.
//!
//! - The modules' notes that name the book ([`crate::local_state`]), its
//!   documents' history labels, the Agent's journals of it and their
//!   settlements. A note naming the library's epoch names the new one's: the
//!   documents the note is about are the same changes here.
//! - Not the undo journal (it names rows of the other library) and not what
//!   sync keeps: the caller names the scopes to leave.
//! - Before the book document goes in, so whoever sees the book finds all of
//!   it; whatever an earlier attempt left is replaced.

use rusqlite::Connection;

use crate::error::Result;
use crate::{Library, agent, local_state};

/// What is kept by document, without the row ids.
const BY_DOC: [(&str, &str); 2] = [
    (
        "history_label",
        "doc_id, frontiers, book_frontiers, label, ts, keep",
    ),
    (
        "agent_settlement",
        "doc_id, session, turn, call, seq, before_frontiers, after_frontiers, summary, ts",
    ),
];

type Row = Vec<rusqlite::types::Value>;

fn rows(conn: &Connection, sql: &str, book: &str) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare(sql)?;
    let columns = stmt.column_count();
    let rows = stmt
        .query_map([book], |r| (0..columns).map(|i| r.get(i)).collect())?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn insert(conn: &Connection, table: &str, columns: &str, rows: Vec<Row>) -> Result<()> {
    let marks = vec!["?"; columns.split(',').count()].join(", ");
    let mut stmt = conn.prepare(&format!("INSERT INTO {table} ({columns}) VALUES ({marks})"))?;
    for row in rows {
        stmt.execute(rusqlite::params_from_iter(row))?;
    }
    Ok(())
}

impl Library {
    /// Takes along from `from` what it remembers of `book_id`, whose documents have
    /// the same ids in both, but for the notes of the scopes in `leave`.
    pub fn carry_book(&self, from: &Library, book_id: &str, leave: &[&str]) -> Result<()> {
        let docs: Vec<String> = from
            .docs(Some(book_id), None)?
            .into_iter()
            .map(|doc| doc.doc_id)
            .collect();
        let (notes, by_doc, sessions, events) = {
            let conn = from.reader();
            let mut notes = local_state::of_book(&conn, book_id)?;
            notes.retain(|note| !leave.contains(&note.scope.as_str()));
            let by_doc = BY_DOC
                .iter()
                .map(|(table, columns)| {
                    let sql = format!(
                        "SELECT {columns} FROM {table}
                         WHERE doc_id IN (SELECT doc_id FROM loro_doc WHERE book_id = ?1)
                         ORDER BY id"
                    );
                    rows(&conn, &sql, book_id)
                })
                .collect::<Result<Vec<_>>>()?;
            let sessions = rows(
                &conn,
                "SELECT session, conversation, book_id, created_ms FROM agent_session
                 WHERE book_id = ?1",
                book_id,
            )?;
            let events = rows(
                &conn,
                "SELECT session, seq, event_json, ts FROM agent_event
                 WHERE session IN (SELECT session FROM agent_session WHERE book_id = ?1)",
                book_id,
            )?;
            (notes, by_doc, sessions, events)
        };
        let (was, is) = (from.epoch(), self.epoch());
        self.local_write(|tx| {
            let mut gone = local_state::forget_book(tx, book_id, &[])?;
            gone.extend(agent::forget(tx, None, Some(book_id))?);
            gone.into_iter().for_each(|change| tx.changed(change));
            for note in notes {
                let value = note.value.replace(&was, &is);
                tx.set_state(&note.scope, &note.key, &value, Some(book_id))?;
            }
            for ((table, columns), rows) in BY_DOC.into_iter().zip(by_doc) {
                for doc in &docs {
                    tx.execute(&format!("DELETE FROM {table} WHERE doc_id = ?1"), [doc])?;
                }
                insert(tx, table, columns, rows)?;
            }
            insert(
                tx,
                agent::SESSION_TABLE,
                "session, conversation, book_id, created_ms",
                sessions,
            )?;
            insert(
                tx,
                agent::EVENT_TABLE,
                "session, seq, event_json, ts",
                events,
            )
        })
    }
}
