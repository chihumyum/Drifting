//! Which deletions the sync service hears of, by command, and another
//! device's deletion of a book.

mod common;

use common::*;
use dr_store::StoreError;
use dr_store::asset::{SourceImport, Variant};
use dr_store::purge::{Purge, PurgedBook};
use dr_workspace::sync::apply_remote_book_purge;
use dr_workspace::{Actor, WsEvent};
use serde_json::json;

/// Store `bytes` as attachment `id` of the book, and record it there.
fn attach(e: &Env, dir: &std::path::Path, book: &str, id: &str, bytes: &[u8]) {
    let record = store(e, dir, book, id, bytes);
    e.call(
        "asset.put",
        json!({"book": book, "id": id, "kind": "image", "mime": "image/png",
               "size": record.size, "sha256": record.sha256, "width": 4, "height": 3}),
    );
}

fn store(
    e: &Env,
    dir: &std::path::Path,
    book: &str,
    id: &str,
    bytes: &[u8],
) -> dr_store::asset::AssetRecord {
    let file = dir.join("source.png");
    std::fs::write(&file, bytes).unwrap();
    e.ws()
        .library()
        .import_asset(&SourceImport {
            book_id: book,
            asset_id: id,
            source: &file,
            mime: "image/png",
            ext: "png",
            dimensions: Some((4, 3)),
            limit: 1024,
        })
        .unwrap()
}

fn purges(e: &Env) -> Vec<String> {
    let purges = e.ws().library().purges_to_upload().unwrap();
    let mut ids: Vec<String> = purges
        .into_iter()
        .map(|p| match p {
            Purge::Book(b) => format!("book {}", b.book_id),
            Purge::Doc(d) => d.doc_id,
            Purge::Asset(a) => format!("asset {}", a.asset_id),
        })
        .collect();
    ids.sort();
    ids
}

#[test]
fn only_deleting_an_attachment_for_good_tells_the_service() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let b = e.book();
    attach(&e, dir.path(), &b, "asset-1", b"one");
    // Trashing keeps the bytes, and is undone.
    e.call("asset.trash", json!({"book": b, "id": "asset-1"}));
    e.call("asset.restore", json!({"book": b, "id": "asset-1"}));
    assert_eq!(purges(&e), [""; 0]);

    // The same bytes under another id are folded into the first.
    attach(&e, dir.path(), &b, "asset-2", b"one");
    let lib = e.ws().library();
    assert!(lib.asset("asset-2", Variant::Source).unwrap().is_none());
    assert_eq!(purges(&e), [""; 0]);
    // The service took the copy before it was folded.
    let copy = store(&e, dir.path(), &b, "asset-3", b"one");
    lib.mark_asset_uploaded("asset-3", Variant::Source).unwrap();
    e.call(
        "asset.put",
        json!({"book": b, "id": "asset-3", "kind": "image", "mime": "image/png",
               "size": copy.size, "sha256": copy.sha256, "width": 4, "height": 3}),
    );
    assert_eq!(purges(&e), ["asset asset-3"]);

    // Recorded in the book, its bytes not here yet.
    e.call(
        "asset.put",
        json!({"book": b, "id": "asset-4", "kind": "image", "mime": "image/png",
               "size": 9, "sha256": "e".repeat(64), "width": 4, "height": 3}),
    );
    for id in ["asset-1", "asset-4"] {
        e.call("asset.trash", json!({"book": b, "id": id}));
        e.call("asset.purge", json!({"book": b, "id": id}));
    }
    assert_eq!(
        purges(&e),
        ["asset asset-1", "asset asset-3", "asset asset-4"]
    );
}

#[test]
fn a_book_deleted_for_good_is_one_tombstone() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let b = e.book();
    attach(&e, dir.path(), &b, "asset-1", b"one");
    acceptance::novel_entry_as(
        &Actor::User,
        e.ws(),
        &b,
        "tpl-chapter",
        "第一章",
        Some("字"),
    );
    e.call("book.trash", json!({"book": b}));
    e.call("book.purge", json!({"book": b}));
    assert_eq!(purges(&e), [format!("book {b}")]);
    assert_eq!(e.ws().sync_status().pending_purges, 1);
    assert!(e.ws().library().docs(Some(&b), None).unwrap().is_empty());
}

#[test]
fn another_devices_deletion_of_a_book_waits_until_it_is_closed_here() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let b = e.book();
    attach(&e, dir.path(), &b, "asset-1", b"one");
    let entry = acceptance::novel_entry_as(
        &Actor::User,
        e.ws(),
        &b,
        "tpl-chapter",
        "第一章",
        Some("字"),
    );
    let doc = format!("body:{}/mod-prose", entry["id"].as_str().unwrap());
    let record = PurgedBook {
        book_id: b.clone(),
        purged_ms: 42,
    };
    let lib = e.ws().library();
    let apply = || apply_remote_book_purge(Some(e.ws()), lib, &record);

    let removed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = removed.clone();
    let _sub = e.ws().subscribe(move |event| {
        if let WsEvent::Removed(r) = event {
            sink.lock().unwrap().push(r.book.clone());
        }
    });

    let session = e.ws().prose_session(&doc).unwrap();
    assert!(matches!(apply(), Err(StoreError::AlreadyOpen(_))));
    drop(session);
    assert_eq!(*removed.lock().unwrap(), []);
    let on_screen = dr_model::id::BookId::parse(&b).unwrap();
    e.ws().set_active_book(Some(on_screen.clone()));
    assert!(matches!(apply(), Err(StoreError::AlreadyOpen(_))));
    assert!(lib.docs(Some(&b), None).unwrap().len() > 1);
    // The window it is on is told, and lets go of it.
    assert_eq!(removed.lock().unwrap().drain(..).count(), 1);
    e.ws().set_active_book(None);

    let purged = apply().unwrap();
    assert!(purged.documents > 1);
    assert_eq!(purged.assets, 1);
    assert_eq!(*removed.lock().unwrap(), [on_screen]);
    assert!(lib.docs(Some(&b), None).unwrap().is_empty());
    assert_eq!(purges(&e), [""; 0]);
    assert!(e.try_call("book.get", json!({"book": b})).is_err());
}
