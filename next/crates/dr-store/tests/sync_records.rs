//! What sync keeps beside the documents: records set aside, tombstones, what
//! the service is believed to have, and the exports it is sent.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use dr_store::asset::{SourceImport, Variant};
use dr_store::purge::{BookPurge, Purge, PurgedAsset, PurgedBook, PurgedDoc};
use dr_store::{
    Corrected, DocInfo, Library, MIGRATIONS, Origin, QuarantineEntry, QuarantineReason,
    ServiceInventory, StoreError, SyncChannel, vv,
};
use loro::{ExportMode, LoroDoc, VersionVector};

fn import_asset(lib: &Library, dir: &Path, book: &str, asset: &str) -> dr_store::Result<()> {
    let file = dir.join("source.png");
    std::fs::write(&file, b"synthetic image bytes").unwrap();
    lib.import_asset(&SourceImport {
        book_id: book,
        asset_id: asset,
        source: &file,
        mime: "image/png",
        ext: "png",
        dimensions: Some((4, 3)),
        limit: 1024,
    })
    .map(|_| ())
}

fn entry<'a>(object_id: &'a str, seq: u64, subject: &'a str) -> QuarantineEntry<'a> {
    QuarantineEntry {
        channel: SyncChannel::Docs,
        object_id,
        seq,
        subject: Some(subject),
        book_id: Some("book-1"),
        reason: QuarantineReason::MissingBase,
        detail: "builds on 7@3",
        record_json: r#"{"type":"update"}"#,
    }
}

#[test]
fn records_set_aside_keep_what_it_takes_to_try_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    assert_eq!(lib.quarantine(&entry("o2", 20, "node:a")).unwrap(), 1);
    assert_eq!(lib.quarantine(&entry("o1", 10, "node:a")).unwrap(), 1);
    lib.quarantine(&entry("o3", 30, "node:b")).unwrap();
    lib.close().unwrap();

    // Another App version tries again and learns more about one of them.
    let mut later = options();
    later.app_version = "0.3.0-test".into();
    let lib = Library::open(dir.path(), later).unwrap();
    let again = QuarantineEntry {
        reason: QuarantineReason::Damaged,
        detail: "checksum",
        ..entry("o1", 10, "node:a")
    };
    assert_eq!(lib.quarantine(&again).unwrap(), 2);
    let of_a = lib.quarantined_of(SyncChannel::Docs, "node:a").unwrap();
    assert_eq!(
        of_a.iter()
            .map(|q| (q.object_id.as_str(), q.reason, q.attempts))
            .collect::<Vec<_>>(),
        [
            ("o1", QuarantineReason::Damaged, 2),
            ("o2", QuarantineReason::MissingBase, 1)
        ]
    );
    assert_eq!(of_a[0].app_version, "0.3.0-test");
    assert_eq!(of_a[1].app_version, VERSION);
    assert_eq!(of_a[1].record_json, r#"{"type":"update"}"#);
    assert!(of_a[0].first_ms <= of_a[0].last_ms);
    assert!(
        lib.quarantined_of(SyncChannel::Assets, "node:a")
            .unwrap()
            .is_empty()
    );

    // With the page's other writes, in one transaction.
    lib.local_write(|tx| {
        assert!(tx.release_quarantined("o1")?);
        assert!(!tx.release_quarantined("o1")?);
        tx.set_state("sync-test", "cursor", "c", None)
    })
    .unwrap();
    assert_eq!(lib.quarantined_record("o1").unwrap(), None);

    // What is purged is not tried again.
    for doc in ["node:a", "node:c"] {
        create(&lib, doc).close();
    }
    lib.purge_doc("node:a").unwrap();
    let left: Vec<String> = lib
        .quarantined()
        .unwrap()
        .into_iter()
        .map(|q| q.object_id)
        .collect();
    assert_eq!(left, ["o3"]);
    lib.purge_book("book-1").unwrap();
    assert!(lib.quarantined().unwrap().is_empty());
}

#[test]
fn deleting_an_attachment_for_good_is_recorded_and_removing_its_bytes_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir.path().join("lib"));
    for asset in ["gone", "undone"] {
        import_asset(&lib, dir.path(), "book-1", asset).unwrap();
    }
    assert!(lib.remove_book_asset("book-1", "undone").unwrap());
    assert!(lib.purge_asset("book-1", "gone").unwrap());
    // Its bytes never reached this device; the others must still hear of it.
    assert!(!lib.purge_asset("book-1", "elsewhere").unwrap());
    assert!(!lib.paths().assets.join("book-1/gone").exists());
    let ids = |lib: &Library| -> Vec<String> {
        lib.purged_assets()
            .unwrap()
            .into_iter()
            .map(|a| a.asset_id)
            .collect()
    };
    let mut purged = ids(&lib);
    purged.sort();
    assert_eq!(purged, ["elsewhere", "gone"]);

    // A late download of it stays out; what was only removed may return.
    assert!(matches!(
        import_asset(&lib, dir.path(), "book-1", "gone"),
        Err(StoreError::Purged(_))
    ));
    import_asset(&lib, dir.path(), "book-1", "undone").unwrap();

    // Another book's bytes under the id are neither deleted nor reported.
    assert!(!lib.purge_asset("book-2", "undone").unwrap());
    assert!(lib.asset("undone", Variant::Source).unwrap().is_some());
    assert_eq!(ids(&lib).len(), 2);

    let waiting = lib.purges_to_upload().unwrap();
    assert_eq!(waiting.len(), 2);
    for purge in &waiting {
        assert!(lib.mark_purge_uploaded(purge).unwrap());
    }
    assert!(lib.purges_to_upload().unwrap().is_empty());

    // Taking back a stray copy: told to the service only if it has any.
    lib.discard_asset("book-1", "undone").unwrap();
    assert_eq!(ids(&lib).len(), 2);
    import_asset(&lib, dir.path(), "book-1", "undone").unwrap();
    lib.mark_asset_uploaded("undone", Variant::Source).unwrap();
    lib.discard_asset("book-1", "undone").unwrap();
    assert_eq!(ids(&lib).len(), 3);

    assert_eq!(lib.forget_purged_book("book-1").unwrap(), 3);
    import_asset(&lib, dir.path(), "book-1", "gone").unwrap();
}

#[test]
fn another_devices_deletion_of_an_attachment_applies_once() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir.path().join("lib"));
    import_asset(&lib, dir.path(), "book-1", "a").unwrap();
    let record = PurgedAsset {
        asset_id: "a".into(),
        book_id: "book-1".into(),
        purged_ms: 42,
    };
    assert!(lib.apply_remote_asset_purge(&record).unwrap());
    assert!(!lib.apply_remote_asset_purge(&record).unwrap());
    assert!(!lib.paths().assets.join("book-1/a").exists());
    assert_eq!(lib.purged_assets().unwrap(), std::slice::from_ref(&record));
    assert!(lib.purges_to_upload().unwrap().is_empty());
    import_asset(&lib, dir.path(), "book-1", "b").unwrap();
    assert!(matches!(
        lib.apply_remote_asset_purge(&PurgedAsset {
            asset_id: "b".into(),
            book_id: "book-2".into(),
            purged_ms: 42
        }),
        Err(StoreError::OtherDocument(_))
    ));
    assert!(lib.asset("b", Variant::Source).unwrap().is_some());

    // Deleted here and there: the service needs no second one.
    lib.purge_asset("book-1", "b").unwrap();
    assert_eq!(lib.purges_to_upload().unwrap().len(), 1);
    lib.apply_remote_asset_purge(&PurgedAsset {
        asset_id: "b".into(),
        ..record
    })
    .unwrap();
    assert!(lib.purges_to_upload().unwrap().is_empty());
}

#[test]
fn a_book_is_deleted_whole_with_one_tombstone() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir.path().join("lib"));
    let open_doc = create(&lib, "node:a");
    create(&lib, "node:b").close();
    import_asset(&lib, dir.path(), "book-1", "a").unwrap();
    lib.local_set("ws", "k", "v", Some("book-1")).unwrap();
    lib.purge_asset("book-1", "earlier").unwrap();

    assert!(matches!(
        lib.purge_book("book-1"),
        Err(StoreError::AlreadyOpen(_))
    ));
    assert!(!lib.book_purged("book-1").unwrap());
    assert_eq!(lib.docs(Some("book-1"), None).unwrap().len(), 2);
    assert!(lib.asset("a", Variant::Source).unwrap().is_some());

    open_doc.close();
    assert_eq!(
        lib.purge_book("book-1").unwrap(),
        BookPurge {
            documents: 2,
            assets: 1
        }
    );
    assert!(lib.docs(Some("book-1"), None).unwrap().is_empty());
    assert!(!lib.paths().assets.join("book-1").exists());
    assert_eq!(lib.local_get("ws", "k").unwrap(), None);
    // Asking again keeps the record it has.
    let purged = lib.purged_books().unwrap();
    assert_eq!(lib.purge_book("book-1").unwrap(), BookPurge::default());
    assert_eq!(lib.purged_books().unwrap(), purged);
    assert_eq!(
        lib.purges_to_upload().unwrap(),
        [Purge::Book(purged[0].clone())]
    );
    assert_eq!(lib.purged_docs(Some("book-1")).unwrap().len(), 2);

    // Nothing of it comes back, seen here before or not.
    let new = DocInfo {
        doc_id: "node:c".into(),
        kind: "node".into(),
        book_id: Some("book-1".into()),
    };
    let ops = LoroDoc::new();
    ops.get_text(synthetic::BODY).insert(0, "字").unwrap();
    ops.commit();
    let bytes = ops.export(ExportMode::all_updates()).unwrap();
    assert!(matches!(
        lib.receive(&new, vec![bytes], Origin::Sync),
        Err(StoreError::Purged(_))
    ));
    assert!(matches!(
        import_asset(&lib, dir.path(), "book-1", "c"),
        Err(StoreError::Purged(_))
    ));
    lib.close().unwrap();
    let lib = open(&dir.path().join("lib"));
    assert!(lib.book_purged("book-1").unwrap());

    // The author imports the same library again.
    assert_eq!(lib.forget_purged_book("book-1").unwrap(), 4);
    create(&lib, "node:a").close();
}

#[test]
fn another_devices_deletion_of_a_book_reaches_one_never_seen_here() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    lib.apply_remote_book_purge(&PurgedBook {
        book_id: "book-1".into(),
        purged_ms: 42,
    })
    .unwrap();
    assert!(lib.book_purged("book-1").unwrap());
    assert!(lib.purges_to_upload().unwrap().is_empty());
    assert!(matches!(
        lib.register("node:a", "node", Some("book-1")),
        Err(StoreError::Purged(_))
    ));
    // A book kept on this device tells nobody.
    lib.keep_local("copy", "").unwrap();
    lib.register("node:copy", "node", Some("copy")).unwrap();
    lib.purge_book("copy").unwrap();
    lib.purge_asset("copy", "x").unwrap();
    assert!(lib.purges_to_upload().unwrap().is_empty());
    assert_eq!(lib.purged_books().unwrap().len(), 1);
}

#[test]
fn what_the_service_lists_replaces_what_was_believed() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir.path().join("lib"));
    let mut vvs = BTreeMap::new();
    for id in ["node:a", "node:b", "node:c"] {
        let h = create(&lib, id);
        insert(&h, Origin::User, 0, "字");
        h.close();
        let head = lib.head(id).unwrap().unwrap().vv;
        lib.mark_uploaded(id, &head).unwrap();
        vvs.insert(id.to_owned(), head);
    }
    lib.register("node:empty", "node", Some("book-1")).unwrap();
    for asset in ["x", "y"] {
        import_asset(&lib, dir.path(), "book-1", asset).unwrap();
        lib.mark_asset_uploaded(asset, Variant::Source).unwrap();
    }
    create(&lib, "node:old").close();
    lib.purge_doc("node:old").unwrap();
    lib.purge_asset("book-1", "old").unwrap();
    lib.purge_book("book-2").unwrap();
    for purge in lib.purges_to_upload().unwrap() {
        lib.mark_purge_uploaded(&purge).unwrap();
    }
    assert_eq!(lib.docs_to_register().unwrap().len(), 1);
    lib.mark_uploaded("node:empty", &VersionVector::default())
        .unwrap();
    assert!(lib.docs_to_register().unwrap().is_empty());
    assert!(lib.docs_with_local_changes().unwrap().is_empty());

    let everything = ServiceInventory {
        docs: vvs
            .clone()
            .into_iter()
            .chain([("node:empty".to_owned(), VersionVector::default())])
            .collect(),
        purged_docs: ["node:old".to_owned()].into(),
        purged_books: ["book-2".to_owned()].into(),
        assets: [
            ("x".to_owned(), Variant::Source),
            ("y".to_owned(), Variant::Source),
        ]
        .into(),
        purged_assets: ["old".to_owned()].into(),
    };
    // An audit that finds nothing writes nothing.
    let before = lib.asset("x", Variant::Source).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(0));
    let count = seen.clone();
    let _sub = lib.subscribe(move |_| *count.lock().unwrap() += 1);
    assert_eq!(
        lib.adopt_inventory(&everything).unwrap(),
        Corrected::default()
    );
    assert_eq!(*seen.lock().unwrap(), 0);

    // The service was put back to an older state: it has one document as it
    // was, an earlier version of another, one file and one tombstone.
    let older: VersionVector = vvs["node:b"]
        .iter()
        .take(1)
        .map(|(p, n)| (*p, *n))
        .collect();
    let restored = ServiceInventory {
        docs: [
            ("node:a".to_owned(), vvs["node:a"].clone()),
            ("node:b".to_owned(), older.clone()),
            ("node:unknown".to_owned(), older.clone()),
        ]
        .into(),
        purged_docs: ["node:old".to_owned()].into(),
        assets: [("x".to_owned(), Variant::Source)].into(),
        ..ServiceInventory::default()
    };
    assert_eq!(
        lib.adopt_inventory(&restored).unwrap(),
        Corrected {
            docs: 3,
            assets: 1,
            purges: 2
        }
    );
    assert_eq!(lib.docs_with_local_changes().unwrap(), ["node:b", "node:c"]);
    assert_eq!(lib.remote_vv("node:b").unwrap(), older);
    assert_eq!(lib.docs_to_register().unwrap().len(), 1);
    assert_eq!(lib.asset("x", Variant::Source).unwrap(), before);
    let pending = lib.assets_pending_upload().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].asset_id, "y");
    let waiting = lib.purges_to_upload().unwrap();
    assert!(matches!(&waiting[..], [Purge::Book(b), Purge::Asset(a)]
        if b.book_id == "book-2" && a.asset_id == "old"));

    // An empty service: everything is to be sent again.
    lib.adopt_inventory(&ServiceInventory::default()).unwrap();
    assert_eq!(lib.docs_with_local_changes().unwrap().len(), 3);
    assert_eq!(lib.assets_pending_upload().unwrap().len(), 2);
    assert_eq!(lib.purges_to_upload().unwrap().len(), 3);
    assert_eq!(
        lib.adopt_inventory(&everything).unwrap(),
        Corrected {
            docs: 4,
            assets: 2,
            purges: 3
        }
    );
}

#[test]
fn an_export_starts_from_the_version_it_was_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    let h = create(&lib, "node:a");
    insert(&h, Origin::User, 0, "先写的");
    let first = lib.head("node:a").unwrap().unwrap().vv;
    insert(&h, Origin::User, 0, "后写的");
    let end = lib.head("node:a").unwrap().unwrap().vv;

    // What the service said it has, a peer this device never saw included.
    let mut have = first.clone();
    have.insert(77, 5);
    let batch = lib.export_since("node:a", &have).unwrap().unwrap();
    assert_eq!((&batch.start, &batch.vv), (&have, &end));
    let service = LoroDoc::new();
    synthetic::configure(&service);
    let base = lib
        .load_copy_at(
            "node:a",
            &h.read(move |d| d.vv_to_frontiers(&first)).unwrap(),
        )
        .unwrap()
        .export(ExportMode::all_updates())
        .unwrap();
    service.import(&base).unwrap();
    assert!(service.import(&batch.bytes).unwrap().pending.is_none());
    assert_eq!(text(&service), text(h.doc()));

    have = vv::union(&have, &end);
    assert!(lib.export_since("node:a", &have).unwrap().is_none());
    lib.set_remote_vv("node:a", &VersionVector::default())
        .unwrap();
    let all = lib.export_for_upload("node:a").unwrap().unwrap();
    assert_eq!(all.start, VersionVector::default());
}

#[test]
fn a_complete_history_gives_the_whole_document_back() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    let h = create(&lib, "node:a");
    let mut rng = synthetic::Rng::new(7);
    let mut cursor = 0;
    for _ in 0..200 {
        let (next, r) = h
            .write(Origin::User, move |doc| {
                let next = synthetic::keystroke(doc, &mut rng, cursor);
                (next, rng)
            })
            .map(|w| w.0)
            .unwrap();
        (cursor, rng) = (next, r);
    }
    h.write(Origin::User, |doc| {
        doc.get_text(synthetic::BODY)
            .mark(0..3, "bold", true)
            .unwrap();
    })
    .unwrap();
    h.compact_now().unwrap();
    insert(&h, Origin::User, 0, "折叠之后");

    let history = lib.export_history("node:a").unwrap().unwrap();
    assert!(history.start.is_empty());
    assert_eq!(history.vv, lib.head("node:a").unwrap().unwrap().vv);
    let meta = LoroDoc::decode_import_blob_meta(&history.bytes, true).unwrap();
    assert!(meta.start_frontiers.is_empty(), "{meta:?}");
    assert!(meta.partial_start_vv.values().all(|n| *n == 0), "{meta:?}");
    let copy = LoroDoc::new();
    synthetic::configure(&copy);
    copy.import(&history.bytes).unwrap();
    assert!(!copy.is_shallow());
    assert_eq!(copy.get_text(synthetic::BODY).to_delta(), {
        h.read(|d| d.get_text(synthetic::BODY).to_delta()).unwrap()
    });

    lib.register("node:empty", "node", Some("book-1")).unwrap();
    assert!(lib.export_history("node:empty").unwrap().is_none());
}

/// A container that was only asked for is no operation: a snapshot keeps it
/// and an export does not, and nothing is missing for that.
#[test]
fn a_container_nothing_was_written_to_is_no_difference() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    let h = create(&lib, "node:a");
    // What opening a page does: it looks for the table of its embeds.
    h.read(|doc| doc.get_map("embeds").len()).unwrap();
    insert(&h, Origin::User, 0, "海风");
    // What the outline of a book is full of: tables with nothing in them.
    h.write(Origin::User, |doc| {
        let entries = doc.get_map("entries");
        for id in ["a", "b", "c"] {
            entries
                .insert_container(id, loro::LoroMap::new())
                .unwrap()
                .insert_container("fields", loro::LoroMap::new())
                .unwrap();
        }
    })
    .unwrap();
    assert!(lib.export_history("node:a").unwrap().is_some());

    h.compact_now().unwrap();
    let history = lib.export_history("node:a").unwrap().unwrap();
    assert_eq!(history.vv, lib.head("node:a").unwrap().unwrap().vv);
}

/// The library of a build from before this migration: what it purged is
/// still purged, and nothing about it was uploaded in the new protocol.
#[test]
fn a_library_from_before_this_migration_keeps_its_purges() {
    let dir = tempfile::tempdir().unwrap();
    let n = MIGRATIONS
        .iter()
        .position(|m| m.name == "0010_sync_records")
        .unwrap();
    Library::open_with_migrations(dir.path(), options(), &MIGRATIONS[..n])
        .unwrap()
        .close()
        .unwrap();
    let conn = rusqlite::Connection::open(dir.path().join("library.sqlite")).unwrap();
    conn.execute_batch(
        "INSERT INTO purged_doc (doc_id, kind, book_id, purged_ms, closes_book)
           VALUES ('node:a', 'node', 'book-1', 42, 1);
         INSERT INTO loro_doc VALUES ('node:b', 'node', 'book-2', 1);",
    )
    .unwrap();
    drop(conn);
    let lib = open(dir.path());
    let old = PurgedDoc {
        doc_id: "node:a".into(),
        kind: "node".into(),
        book_id: Some("book-1".into()),
        purged_ms: 42,
    };
    assert!(lib.book_purged("book-1").unwrap());
    assert_eq!(lib.purges_to_upload().unwrap(), [Purge::Doc(old.clone())]);
    // The service has it: its own copy of the tombstone arrives.
    lib.apply_remote_purge(&old, false).unwrap();
    assert!(lib.purges_to_upload().unwrap().is_empty());
    assert_eq!(lib.docs(Some("book-2"), None).unwrap().len(), 1);
}
