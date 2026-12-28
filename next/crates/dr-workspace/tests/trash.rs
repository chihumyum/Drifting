//! Books in Recently Deleted go for good by themselves only after this
//! device has seen their 30 days pass (`dr-workspace/src/trash.rs`).

use dr_workspace::{Actor, Workspace};
use serde_json::{Value, json};

const DAY: i64 = 86_400;

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).unwrap()["output"].clone()
}

/// A project in Recently Deleted, and when it went there.
fn trashed(ws: &Workspace) -> (String, i64) {
    let id = call(ws, "project.create", json!({ "name": "误删的书" }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(ws, "book.trash", json!({ "book": id }));
    let at = shelf_row(ws, &id)["deleted_at"].as_i64().unwrap();
    (id, at)
}

fn shelf_row(ws: &Workspace, id: &str) -> Value {
    call(ws, "book.shelf", json!({ "trashed": true }))
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn a_date_that_jumps_ahead_deletes_no_book() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), "test").unwrap();
    let (id, at) = trashed(&ws);
    assert!(ws.purge_expired(at).unwrap().waiting.is_empty());
    // The clock says forty days later; this device saw no such thing.
    let jumped = ws.purge_expired(at + 40 * DAY).unwrap();
    assert!(jumped.purged.is_empty());
    assert_eq!(jumped.waiting.len(), 1);
    // A clock that keeps going back and forth adds nothing.
    for _ in 0..20 {
        ws.purge_expired(at + DAY).unwrap();
        assert!(ws.purge_expired(at + 40 * DAY).unwrap().purged.is_empty());
    }
    // Set right again, the book is still there to restore.
    call(&ws, "book.restore", json!({ "book": id }));
    assert_eq!(shelf_row(&ws, &id)["trashed"], false);
}

#[test]
fn a_book_goes_after_thirty_days_seen_here() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), "test").unwrap();
    let (id, at) = trashed(&ws);
    for day in 0..30 {
        let run = ws.purge_expired(at + day * DAY).unwrap();
        assert!(run.purged.is_empty() && run.waiting.is_empty(), "day {day}");
    }
    let run = ws.purge_expired(at + 30 * DAY).unwrap();
    assert_eq!(run.purged.len(), 1);
    assert_eq!(shelf_row(&ws, &id), Value::Null);
}

#[test]
fn deleted_again_a_book_has_its_thirty_days_anew() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), "test").unwrap();
    let (id, at) = trashed(&ws);
    for week in 0..4 {
        ws.purge_expired(at + week * 7 * DAY).unwrap();
    }
    call(&ws, "book.restore", json!({ "book": id }));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    call(&ws, "book.trash", json!({ "book": id }));
    let run = ws.purge_expired(at + 35 * DAY).unwrap();
    assert!(run.purged.is_empty());
}

#[test]
fn an_account_library_keeps_its_books_until_the_account_was_asked() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), "test").unwrap();
    let (_, at) = trashed(&ws);
    ws.library()
        .local_set(
            dr_workspace::sync::SYNC_STATE_SCOPE,
            dr_workspace::sync::STREAM_KEY,
            "synthetic-stream",
            None,
        )
        .unwrap();
    for day in 0..40 {
        assert!(ws.purge_expired(at + day * DAY).unwrap().purged.is_empty());
    }
}

#[test]
fn a_deletion_dated_in_the_future_has_thirty_days() {
    let now = 1_800_000_000;
    let (_, left) = dr_workspace::commands::book::purge_due(now + 40 * DAY, now);
    assert_eq!(left, 30);
}
