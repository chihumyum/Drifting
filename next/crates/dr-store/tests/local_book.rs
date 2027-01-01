//! Books kept on this device (`local_book`, migration 0008): marked before
//! their first document, left out of every list sync reads (documents with
//! local changes, the documents it may register, what it exports, purge
//! records, asset bytes), listed while they still have a stored document.

mod common;

use common::*;
use dr_store::OpenDoc;
use dr_store::asset::{MAX_COPY_BYTES, SourceImport};

fn create_in(lib: &dr_store::Library, doc_id: &str, book: &str) {
    let h = lib
        .open_doc(
            doc_id,
            OpenDoc::CreateIfMissing {
                kind: "node",
                book_id: Some(book),
                genesis: &genesis,
            },
        )
        .unwrap();
    insert(&h, dr_store::Origin::User, 0, "写了一点");
    h.close();
}

#[test]
fn a_kept_book_never_shows_in_what_sync_reads() {
    let dir = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    lib.keep_local("book-copy", r#"{"template":"t-1"}"#)
        .unwrap();
    create_in(&lib, "node:shared", "book-shared");
    create_in(&lib, "node:copy-a", "book-copy");
    create_in(&lib, "node:copy-b", "book-copy");

    // Marked before its documents; refused once it has some or was marked.
    assert!(lib.keep_local("book-shared", "").is_err());
    assert!(lib.keep_local("book-copy", "").is_err());

    assert_eq!(
        lib.docs_with_local_changes().unwrap(),
        vec!["node:shared".to_owned()]
    );
    assert_eq!(
        lib.syncable_docs()
            .unwrap()
            .into_iter()
            .map(|d| d.doc_id)
            .collect::<Vec<_>>(),
        vec!["node:shared".to_owned()]
    );
    assert!(lib.export_for_upload("node:copy-a").unwrap().is_none());
    assert!(lib.export_for_upload("node:shared").unwrap().is_some());
    assert!(lib.is_local_doc("node:copy-b").unwrap());
    assert!(!lib.is_local_doc("node:shared").unwrap());
    // Its documents are still the library's own.
    assert_eq!(lib.docs(Some("book-copy"), None).unwrap().len(), 2);

    // Asset bytes stay too.
    let png = files.path().join("a.png");
    std::fs::write(&png, b"synthetic image bytes").unwrap();
    for (book, asset) in [("book-copy", "asset-copy"), ("book-shared", "asset-shared")] {
        lib.import_asset(&SourceImport {
            book_id: book,
            asset_id: asset,
            source: &png,
            mime: "image/png",
            ext: "png",
            dimensions: Some((1, 1)),
            limit: MAX_COPY_BYTES,
        })
        .unwrap();
    }
    let pending: Vec<String> = lib
        .assets_pending_upload()
        .unwrap()
        .into_iter()
        .map(|a| a.asset_id)
        .collect();
    assert_eq!(pending, vec!["asset-shared".to_owned()]);

    // Listed with its note while it has documents; a new note is kept.
    let listed = lib.local_books().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].book_id, "book-copy");
    assert_eq!(listed[0].note, r#"{"template":"t-1"}"#);
    assert!(lib.set_local_note("book-copy", "later").unwrap());
    assert_eq!(lib.local_book("book-copy").unwrap().unwrap().note, "later");
    assert!(!lib.set_local_note("book-never", "x").unwrap());

    // Purged: no longer listed, and its purge records never reach sync.
    lib.purge_doc("node:copy-a").unwrap();
    lib.purge_doc("node:copy-b").unwrap();
    lib.purge_doc("node:shared").unwrap();
    assert!(lib.local_books().unwrap().is_empty());
    assert!(lib.local_book("book-copy").unwrap().is_none());
    assert_eq!(
        lib.purged_docs(None)
            .unwrap()
            .into_iter()
            .map(|p| p.doc_id)
            .collect::<Vec<_>>(),
        vec!["node:shared".to_owned()]
    );
    lib.close().unwrap();
}

/// TPL-009, SAF-009, EXP-019: the App stops while a book is being written.
/// The next open removes what there is of it, and keeps one that was whole
/// but for its mark.
#[test]
fn a_book_that_was_never_finished_goes_when_the_library_opens() {
    let dir = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    let genesis_only = |lib: &dr_store::Library, doc: &str, book: &str| {
        let how = OpenDoc::CreateIfMissing {
            kind: "book",
            book_id: Some(book),
            genesis: &genesis,
        };
        lib.open_doc(doc, how).unwrap().close();
    };
    create_in(&lib, "node:mine", "book-mine");
    lib.begin_book("book-half").unwrap();
    create_in(&lib, "node:half", "book-half");
    genesis_only(&lib, "book:book-half", "book-half");
    let png = files.path().join("a.png");
    std::fs::write(&png, b"synthetic image bytes").unwrap();
    lib.import_asset(&SourceImport {
        book_id: "book-half",
        asset_id: "asset-half",
        source: &png,
        mime: "image/png",
        ext: "png",
        dimensions: Some((1, 1)),
        limit: MAX_COPY_BYTES,
    })
    .unwrap();
    lib.begin_book("book-whole").unwrap();
    create_in(&lib, "node:whole", "book-whole");
    create_in(&lib, "book:book-whole", "book-whole");

    // Until it is whole, sync takes nothing of it; it is no kept book.
    assert_eq!(lib.docs_with_local_changes().unwrap(), ["node:mine"]);
    assert!(lib.assets_pending_upload().unwrap().is_empty());
    assert!(lib.local_books().unwrap().is_empty());
    lib.close().unwrap();

    let lib = open(dir.path());
    let docs = |lib: &dr_store::Library, book: &str| lib.docs(Some(book), None).unwrap().len();
    assert_eq!(docs(&lib, "book-half"), 0);
    assert!(lib.assets_of_book("book-half").unwrap().is_empty());
    assert!(!dir.path().join("assets/book-half/asset-half").exists());
    assert!(lib.purges_to_upload().unwrap().is_empty());
    assert_eq!(docs(&lib, "book-whole"), 2);
    assert_eq!(
        lib.docs_with_local_changes().unwrap(),
        ["book:book-whole", "node:mine", "node:whole"]
    );

    // Finished in the ordinary way: sync's from then on.
    lib.begin_book("book-next").unwrap();
    create_in(&lib, "node:next", "book-next");
    lib.finish_book("book-next").unwrap();
    assert!(
        lib.docs_with_local_changes()
            .unwrap()
            .contains(&"node:next".to_owned())
    );
    lib.close().unwrap();
}

/// A book the App put there by itself stays here, unlisted, until the author
/// does something to it; then sync takes all of it, and its deletion too.
#[test]
fn a_held_book_is_syncs_from_the_moment_it_is_released() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    create_in(&lib, "node:mine", "book-mine");
    assert!(lib.hold_book("book-mine").is_err());
    for book in ["book-one", "book-two"] {
        lib.begin_book(book).unwrap();
        create_in(&lib, &format!("node:{book}"), book);
        create_in(&lib, &format!("book:{book}"), book);
        lib.hold_book(book).unwrap();
    }
    lib.close().unwrap();

    // Whole as it is, it is still held the next time, and no working copy.
    let lib = open(dir.path());
    let held = |lib: &dr_store::Library| -> Vec<String> {
        let held = lib.held_books().unwrap();
        held.into_iter().map(|h| h.book_id).collect()
    };
    assert_eq!(held(&lib), ["book-one", "book-two"]);
    assert_eq!(lib.docs_with_local_changes().unwrap(), ["node:mine"]);
    assert!(lib.local_books().unwrap().is_empty());
    assert!(lib.local_book("book-one").unwrap().is_none());

    // Whatever is written in it shows in its stamp, nothing else does.
    let stamps = || {
        let held = lib.held_books().unwrap();
        held.into_iter().map(|h| h.stamp).collect::<Vec<_>>()
    };
    let before = stamps();
    assert_eq!(before[0].0, 2);
    create_in(&lib, "node:mine-too", "book-mine");
    assert_eq!(stamps(), before);
    create_in(&lib, "node:more", "book-one");
    assert!(stamps()[0] != before[0] && stamps()[1] == before[1]);

    lib.release_held_book("book-one").unwrap();
    assert_eq!(
        lib.docs_with_local_changes().unwrap(),
        [
            "book:book-one",
            "node:book-one",
            "node:mine",
            "node:mine-too",
            "node:more"
        ]
    );

    // Deleted for good before it was released: other devices hear of it all
    // the same.
    lib.purge_book("book-two").unwrap();
    assert!(lib.purges_to_upload().unwrap().is_empty());
    assert_eq!(held(&lib), ["book-two"]);
    lib.release_held_book("book-two").unwrap();
    assert!(!lib.purges_to_upload().unwrap().is_empty());
    assert!(lib.held_books().unwrap().is_empty());
    lib.close().unwrap();
}
