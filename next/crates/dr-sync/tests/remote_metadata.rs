//! What another device says about a record is checked before anything of it
//! is fetched or touches this device. A record that lies is set aside by
//! itself: the rest of the feed goes on.

mod common;

use std::fs;

use common::{count, doc_info, doc_purge, insert_doc, other_doc, update};
use dr_store::asset::{MAX_COPY_BYTES, SourceImport, Variant};
use dr_store::{Library, LibraryOptions};
use dr_sync::{FakeSyncServer, SyncEngine};
use loro::VersionVector;
use serde_json::{Value, json};

const TOKEN: &str = "synthetic-sync-token";

fn asset_item() -> Value {
    json!({
        "type": "asset",
        "assetId": "synthetic-asset",
        "bookId": "synthetic-book",
        "variant": "source",
        "mime": "application/octet-stream",
        "ext": "bin",
    })
}

#[test]
fn absolute_asset_id_is_rejected_without_changing_outside_library_bytes() {
    let scratch = tempfile::tempdir().unwrap();
    let victim = scratch.path().join("synthetic-manuscript-source.txt");
    let original = b"synthetic author text that must survive";
    fs::write(&victim, original).unwrap();
    let library = Library::open(
        scratch.path().join("library"),
        LibraryOptions::new("0.2.0-test"),
    )
    .unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let mut item = asset_item();
    item["assetId"] = json!(scratch.path().join("synthetic-manuscript"));
    item["ext"] = json!("txt");
    server.insert_record(item, Some(b"remote bytes".to_vec()));
    let mut engine = SyncEngine::new(server.base_url(), &library).unwrap();
    engine.sync_once(&library, TOKEN).unwrap();

    assert!(victim.is_file(), "sync removed a file outside the library");
    assert_eq!(fs::read(&victim).unwrap(), original);
    assert_eq!(engine.set_aside_counts(&library).unwrap(), (1, 0));
    assert!(library.assets_of_book("synthetic-book").unwrap().is_empty());
    assert!(!library.paths().assets.join(".sync-staging").exists());
}

/// `item` is set aside without a byte of it fetched, and what follows it in
/// the feed arrives.
fn assert_rejected_before_download(item: &Value) {
    let scratch = tempfile::tempdir().unwrap();
    let library = Library::open(scratch.path(), LibraryOptions::new("0.2.0-test")).unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let body = (item["type"] != "docPurge").then(|| b"remote bytes".to_vec());
    server.insert_record(item.clone(), body);
    let mut engine = SyncEngine::new(server.base_url(), &library).unwrap();
    engine
        .sync_once(&library, TOKEN)
        .unwrap_or_else(|e| panic!("{item}: {e}"));
    assert_eq!(engine.set_aside_counts(&library).unwrap(), (1, 0), "{item}");
    assert_eq!(count(&server, "fetch") + count(&server, "objects"), 0);
    assert!(library.docs(None, None).unwrap().is_empty());
    assert!(library.purged_docs(None).unwrap().is_empty());
    if library.paths().assets.exists() {
        assert_eq!(fs::read_dir(&library.paths().assets).unwrap().count(), 0);
    }

    let next = doc_info("body:book/item/prose", "body", Some("synthetic-book"));
    insert_doc(&server, &next, &other_doc());
    let report = engine.sync_once(&library, TOKEN).unwrap();
    assert_eq!(report.downloaded_docs, 1, "{item}");
    assert_eq!(engine.set_aside_counts(&library).unwrap(), (1, 0), "{item}");
}

fn invalid_path_ids() -> Vec<String> {
    let mut values: Vec<_> = [
        "",
        ".",
        "..",
        ".hidden",
        "asset.",
        " asset",
        "asset ",
        "two words",
        "/tmp/asset",
        "../asset",
        "a/../b",
        "a/b",
        "a\\b",
        "C:\\asset",
        "C:asset",
        "\\\\server\\share",
        "//server/share",
        "\\\\?\\C:\\asset",
        "%2e%2e",
        "a%2Fb",
        "a%5Cb",
        "a:b",
        "a?b",
        "a*b",
        "a|b",
        "a<b",
        "a>b",
        "a\"b",
        "a\0b",
        "a\nb",
        "素材",
        "CON",
        "nul.txt",
        "COM1",
        "lPt9.jpg",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    values.push("a".repeat(129));
    values
}

#[test]
fn asset_and_book_ids_reject_noncanonical_or_nonportable_paths_before_download() {
    for invalid in invalid_path_ids() {
        for is_book in [false, true] {
            let mut item = asset_item();
            item[if is_book { "bookId" } else { "assetId" }] = json!(invalid);
            assert_rejected_before_download(&item);
        }
    }
}

#[test]
fn variants_and_extensions_are_validated_before_download() {
    for invalid in [
        "",
        "Source",
        "..",
        "source/..",
        "source\\..",
        "source:stream",
        "display.",
        "thumbnail ",
    ] {
        let mut item = asset_item();
        item["variant"] = json!(invalid);
        assert_rejected_before_download(&item);
    }
    for invalid in [
        "",
        ".",
        ".png",
        "PNG",
        "png.",
        "png ",
        " png",
        "p/ng",
        "p\\ng",
        "../txt",
        "C:txt",
        "x:stream",
        "%2f",
        "p\0ng",
        "png?download",
        "abcdefghijklmnopq",
        "图片",
    ] {
        let mut item = asset_item();
        item["ext"] = json!(invalid);
        assert_rejected_before_download(&item);
    }
}

#[test]
fn duplicate_assets_cannot_bypass_metadata_validation() {
    for field in ["assetId", "bookId", "ext"] {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("input.bin");
        let original = b"synthetic local asset bytes";
        fs::write(&source, original).unwrap();
        let library = Library::open(
            scratch.path().join("library"),
            LibraryOptions::new("0.2.0-test"),
        )
        .unwrap();
        // F2's legacy import permits sanitizing an id. Sync must still reject
        // its noncanonical remote spelling, even when the exact row exists.
        let id = if field == "assetId" {
            "unsafe/asset"
        } else {
            "synthetic-asset"
        };
        library
            .import_asset(&SourceImport {
                book_id: "synthetic-book",
                asset_id: id,
                source: &source,
                mime: "application/octet-stream",
                ext: "bin",
                dimensions: None,
                limit: MAX_COPY_BYTES,
            })
            .unwrap();
        library.mark_asset_uploaded(id, Variant::Source).unwrap();
        let server = FakeSyncServer::start(TOKEN);
        let mut engine = SyncEngine::new(server.base_url(), &library).unwrap();
        // This library's own uploads, if any, are not what is tested.
        engine.sync_once(&library, TOKEN).unwrap();
        let before = library.asset(id, Variant::Source).unwrap().unwrap();
        let (aside, _) = engine.set_aside_counts(&library).unwrap();
        server.forget_requests();
        let mut item = asset_item();
        item[field] = json!(match field {
            "assetId" => id,
            "bookId" => "../book",
            _ => "../bin",
        });
        server.insert_record(item, Some(b"remote bytes".to_vec()));
        engine.sync_once(&library, TOKEN).unwrap();
        assert_eq!(
            engine.set_aside_counts(&library).unwrap().0,
            aside + 1,
            "{field}"
        );
        assert_eq!(count(&server, "fetch") + count(&server, "objects"), 0);
        assert_eq!(library.asset(id, Variant::Source).unwrap().unwrap(), before);
        assert_eq!(fs::read(&before.path).unwrap(), original);
        assert!(!library.paths().assets.join(".sync-staging").exists());
    }
}

fn document_item(doc_id: &str, book_id: Option<&str>, purge: bool) -> Value {
    let info = doc_info(doc_id, "custom-document-kind", book_id);
    if purge {
        doc_purge(&info)
    } else {
        update(&info, &VersionVector::default(), &VersionVector::default())
    }
}

#[test]
fn document_limits_and_book_ids_are_checked_before_update_or_purge() {
    for purge in [false, true] {
        for doc_id in [
            "".into(),
            "doc\0id".into(),
            "doc\nid".into(),
            "a".repeat(257),
        ] {
            assert_rejected_before_download(&document_item(&doc_id, None, purge));
        }
        for book_id in invalid_path_ids() {
            assert_rejected_before_download(&document_item(
                "body:book/item/prose",
                Some(&book_id),
                purge,
            ));
        }
    }
}

#[test]
fn opaque_document_ids_keep_colons_slashes_and_storage_length_limit() {
    let scratch = tempfile::tempdir().unwrap();
    let library = Library::open(scratch.path(), LibraryOptions::new("0.2.0-test")).unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let doc = other_doc();
    let docs = [
        "body:book/item/prose".into(),
        "template:book/tpl/prose".into(),
        "d".repeat(256),
    ]
    .map(|id: String| doc_info(&id, "custom-document-kind", Some("synthetic-book")));
    for info in &docs {
        insert_doc(&server, info, &doc);
    }
    let mut engine = SyncEngine::new(server.base_url(), &library).unwrap();
    let report = engine.sync_once(&library, TOKEN).unwrap();
    assert_eq!(report.downloaded_docs, docs.len());
    for info in &docs {
        assert_eq!(
            library.load_copy(&info.doc_id).unwrap().get_deep_value(),
            doc.get_deep_value()
        );
    }

    server.insert_record(doc_purge(&docs[0]), None);
    let report = engine.sync_once(&library, TOKEN).unwrap();
    assert_eq!(report.applied_purges, 1);
    assert!(library.doc_info(&docs[0].doc_id).unwrap().is_none());
    assert!(library.purged(&docs[0].doc_id).unwrap().is_some());
    assert!(library.doc_info(&docs[1].doc_id).unwrap().is_some());
}

#[test]
fn canonical_asset_paths_accept_all_variants_and_identifier_extension_limits() {
    let scratch = tempfile::tempdir().unwrap();
    let library = Library::open(scratch.path(), LibraryOptions::new("0.2.0-test")).unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let ids = [
        ("book.part-1_".into(), "_asset..part-1".into()),
        ("b".repeat(128), "a".repeat(128)),
    ];
    for (book, asset) in &ids {
        for variant in ["source", "display", "thumbnail"] {
            server.insert_record(
                json!({
                    "type": "asset",
                    "assetId": asset,
                    "bookId": book,
                    "variant": variant,
                    "mime": "application/octet-stream",
                    "ext": "abcdefghijklmnop",
                    "width": 1,
                    "height": 1,
                }),
                Some(b"remote bytes".to_vec()),
            );
        }
    }
    let mut engine = SyncEngine::new(server.base_url(), &library).unwrap();
    let report = engine.sync_once(&library, TOKEN).unwrap();
    assert_eq!(report.downloaded_assets, 6);
    for (book, asset) in &ids {
        for variant in [Variant::Source, Variant::Display, Variant::Thumbnail] {
            let record = library.asset(asset, variant).unwrap().unwrap();
            assert_eq!(&record.book_id, book);
            assert_eq!(fs::read(&record.path).unwrap(), b"remote bytes");
            assert!(record.path.starts_with(&library.paths().assets));
            assert!(record.uploaded_ms.is_some());
        }
    }
    assert_eq!(
        fs::read_dir(library.paths().assets.join(".sync-staging"))
            .unwrap()
            .count(),
        0
    );
}
