//! Importing many updates of a document at once (what sync brings down):
//! one transaction, one row, one event, whatever order they arrive in, and
//! no update holds up another.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::synthetic::{self, Rng};
use common::*;
use dr_store::{DocInfo, Library, OpenDoc, Origin, QuarantineReason, StoreError, StoreEvent, vv};
use loro::{ExportMode, LoroDoc, VersionVector};

fn info(doc_id: &str) -> DocInfo {
    DocInfo {
        doc_id: doc_id.into(),
        kind: "node".into(),
        book_id: Some("book-1".into()),
    }
}

/// Another device's document and each of its edits as its own update, the
/// genesis first.
fn edits(peer: u64, n: usize) -> (LoroDoc, Vec<Vec<u8>>) {
    let doc = LoroDoc::new();
    synthetic::configure(&doc);
    genesis(&doc);
    doc.commit();
    let mut out = vec![doc.export(ExportMode::all_updates()).unwrap()];
    doc.set_peer_id(peer).unwrap();
    let mut rng = Rng::stream(peer, "import-batch", 0);
    let mut cursor = 0;
    for _ in 0..n {
        let before = doc.oplog_vv();
        cursor = synthetic::keystroke(&doc, &mut rng, cursor);
        doc.commit();
        out.push(doc.export(ExportMode::updates(&before)).unwrap());
    }
    (doc, out)
}

fn shuffled(mut updates: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut rng = Rng::stream(5, "shuffle", 0);
    for i in (1..updates.len()).rev() {
        updates.swap(i, rng.below(i as u64 + 1) as usize);
    }
    updates
}

fn reasons(batch: &dr_store::ImportedBatch) -> Vec<Option<QuarantineReason>> {
    batch
        .outcomes
        .iter()
        .map(|o| o.quarantine_reason())
        .collect()
}

#[test]
fn a_batch_in_any_order_is_one_row_one_event_and_one_derivation() {
    let tmp = tempfile::tempdir().unwrap();
    let deriver = Arc::new(synthetic::LinesDeriver::default());
    let mut o = options();
    o.deriver = Some(deriver.clone());
    let lib = Library::open(tmp.path(), o).unwrap();
    let (remote, updates) = edits(7, 300);

    // The document is open here with an edit of its own.
    let h = create(&lib, "node:a");
    insert(&h, Origin::User, 0, "本机");
    h.reindex_now().unwrap();
    let rows = lib.updates_since("node:a", 0).unwrap().len();
    let derived = deriver.calls.load(Ordering::Relaxed);
    let events = Arc::new(AtomicUsize::new(0));
    let heard = events.clone();
    let _sub = h.subscribe(move |_| {
        heard.fetch_add(1, Ordering::Relaxed);
    });

    let batch = h.import_batch(shuffled(updates), Origin::Sync).unwrap();
    assert!(batch.outcomes.iter().all(|o| o.is_applied()));
    assert!(vv::covers(&batch.vv, &remote.oplog_vv()));
    assert_eq!(lib.updates_since("node:a", 0).unwrap().len(), rows + 1);
    assert_eq!(events.load(Ordering::Relaxed), 1);
    h.reindex_now().unwrap();
    assert_eq!(deriver.calls.load(Ordering::Relaxed), derived + 1);

    let expected = remote.fork();
    expected
        .import(
            &h.read(|d| d.export(ExportMode::all_updates()))
                .unwrap()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(text(h.doc()), text(&expected));
    // The server has all of it but the author's own edit.
    assert!(vv::covers(
        &lib.remote_vv("node:a").unwrap(),
        &remote.oplog_vv()
    ));
    assert_eq!(lib.docs_with_local_changes().unwrap(), ["node:a"]);
}

#[test]
fn a_complete_history_makes_the_small_updates_beside_it_nothing_new() {
    let tmp = tempfile::tempdir().unwrap();
    let guarded = Arc::new(Mutex::new(Vec::new()));
    let mut o = options();
    let seen = guarded.clone();
    o.validate_import = Some(Arc::new(move |_, _, updates| {
        seen.lock().unwrap().push(updates.len());
        Ok(())
    }));
    let lib = Library::open(tmp.path(), o).unwrap();
    let (remote, mut updates) = edits(7, 50);
    updates.push(remote.export(ExportMode::all_updates()).unwrap());
    let (batch, h) = lib
        .receive(&info("node:a"), updates.clone(), Origin::Sync)
        .unwrap();
    assert!(batch.outcomes.iter().all(|o| o.is_applied()));
    let h = h.unwrap();
    assert_eq!(text(h.doc()), text(&remote));
    // The same records again (the cursor was not saved): nothing is read,
    // stored or announced.
    let guards = guarded.lock().unwrap().len();
    let again = h.import_batch(updates, Origin::Sync).unwrap();
    assert!(again.outcomes.iter().all(|o| o.is_applied()));
    assert_eq!(again.committed.seq, None);
    assert_eq!(guarded.lock().unwrap().len(), guards);
}

#[test]
fn a_damaged_update_is_named_and_the_others_are_applied() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(tmp.path());
    let (remote, mut updates) = edits(7, 40);
    let whole = updates.len();
    // Damaged on the way, not an update at all, and cut short.
    let mut flipped = updates[20].clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 0x40;
    updates.insert(3, flipped);
    updates.insert(9, b"not an update".to_vec());
    updates.push(updates[0][..10].to_vec());
    let (batch, h) = lib.receive(&info("node:a"), updates, Origin::Sync).unwrap();
    let damaged: Vec<usize> = reasons(&batch)
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (*r == Some(QuarantineReason::Damaged)).then_some(i))
        .collect();
    assert_eq!(damaged, [3, 9, whole + 2]);
    assert_eq!(
        batch.outcomes.iter().filter(|o| o.is_applied()).count(),
        whole
    );
    assert_eq!(text(h.unwrap().doc()), text(&remote));
}

#[test]
fn an_update_without_its_base_waits_and_is_taken_when_the_base_arrives() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(tmp.path());
    let (remote, updates) = edits(7, 10);
    let mut without = updates.clone();
    let missing = without.remove(4);
    let (batch, h) = lib
        .receive(&info("node:a"), without.clone(), Origin::Sync)
        .unwrap();
    let mut want = vec![None; 4];
    want.resize(without.len(), Some(QuarantineReason::MissingBase));
    assert_eq!(reasons(&batch), want);
    // Closed and opened again, it holds exactly what was applied.
    h.unwrap().close();
    let stored = lib.load_copy("node:a").unwrap();
    assert_eq!(stored.oplog_vv(), batch.vv);
    let mut retry = without.split_off(4);
    retry.push(missing);
    let (batch, h) = lib.receive(&info("node:a"), retry, Origin::Sync).unwrap();
    assert!(batch.outcomes.iter().all(|o| o.is_applied()));
    assert_eq!(text(h.unwrap().doc()), text(&remote));
}

#[test]
fn updates_that_cannot_be_applied_leave_no_document_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let mut o = options();
    o.validate_import = Some(Arc::new(|_, current, updates| {
        let merged = current.fork();
        for u in updates {
            merged.import(u)?;
        }
        match merged.get_map("meta").get("v") {
            Some(_) => Err(StoreError::Invalid {
                what: "test schema",
                value: "a later format".into(),
            }),
            None => Ok(()),
        }
    }));
    let lib = Library::open(tmp.path(), o).unwrap();
    let (_, updates) = edits(7, 5);
    let later = LoroDoc::new();
    later.get_map("meta").insert("v", 9).unwrap();
    later.commit();
    let later = later.export(ExportMode::all_updates()).unwrap();
    let (batch, h) = lib
        .receive(
            &info("node:a"),
            vec![updates[3].clone(), b"junk".to_vec(), later.clone()],
            Origin::Sync,
        )
        .unwrap();
    assert!(h.is_none());
    assert_eq!(
        reasons(&batch),
        [
            Some(QuarantineReason::MissingBase),
            Some(QuarantineReason::Damaged),
            Some(QuarantineReason::Unsupported)
        ]
    );
    assert_eq!(lib.doc_info("node:a").unwrap(), None);
    assert!(lib.head("node:a").unwrap().is_none());
    assert_eq!(lib.remote_vv("node:a").unwrap(), VersionVector::default());
    let peers: i64 = lib
        .local_read(|c| Ok(c.query_row("SELECT count(*) FROM loro_peer", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(peers, 0);
    // The id is free again: the document can still be made here.
    create(&lib, "node:a").close();
}

#[test]
fn a_new_document_is_registered_announced_and_editable() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(tmp.path());
    let (remote, updates) = edits(7, 20);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let sink = heard.clone();
    let listener = lib.clone();
    let _sub = lib.subscribe(move |e| {
        if let StoreEvent::Doc(e) = e {
            // Whoever hears of a document may open it at once.
            let h = listener.open_doc(&e.doc_id, OpenDoc::Existing).unwrap();
            sink.lock()
                .unwrap()
                .push((e.doc_id.to_string(), e.seq, text(h.doc())));
        }
    });
    let (batch, h) = lib.receive(&info("node:a"), updates, Origin::Sync).unwrap();
    let h = h.unwrap();
    assert_eq!(batch.committed.seq, Some(1));
    h.flush().unwrap();
    assert_eq!(
        *heard.lock().unwrap(),
        [("node:a".to_string(), 1, text(&remote))]
    );
    assert_eq!(lib.doc_info("node:a").unwrap(), Some(info("node:a")));
    assert!(lib.docs_with_local_changes().unwrap().is_empty());
    // Local edits go on under this device's own peer.
    insert(&h, Origin::User, 0, "接着写");
    let peer = lib.peer_for("node:a").unwrap();
    assert_eq!(h.doc().oplog_vv().get(&peer).copied(), Some(3));
}

#[test]
fn updates_of_another_or_a_purged_document_change_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(tmp.path());
    let (_, updates) = edits(7, 3);
    create(&lib, "node:a").close();
    let head = lib.head("node:a").unwrap();
    for other in [
        DocInfo {
            book_id: Some("book-2".into()),
            ..info("node:a")
        },
        DocInfo {
            kind: "book".into(),
            ..info("node:a")
        },
    ] {
        let refused = lib.receive(&other, updates.clone(), Origin::Sync);
        assert!(matches!(refused, Err(StoreError::OtherDocument(_))));
    }
    assert_eq!(lib.head("node:a").unwrap(), head);
    lib.purge_doc("node:a").unwrap();
    assert!(matches!(
        lib.receive(&info("node:a"), updates.clone(), Origin::Sync),
        Err(StoreError::Purged(_))
    ));
    // The slot is free: another document of the book is refused the same
    // way (the book went with its last document), not waited for.
    assert!(matches!(
        lib.receive(&info("node:b"), updates, Origin::Sync),
        Err(StoreError::Purged(_))
    ));
}

/// The guard checks a merged copy of the document, so it is asked about the
/// whole batch once; only a refusal makes it look closer.
#[test]
fn the_guard_is_asked_once_and_a_refused_update_is_found_by_halves() {
    let tmp = tempfile::tempdir().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut o = options();
    let asked = calls.clone();
    o.validate_import = Some(Arc::new(move |id, current, updates| {
        asked.fetch_add(1, Ordering::Relaxed);
        let merged = current.fork();
        for u in updates {
            merged.import(u)?;
        }
        let guard = merged.get_map("guard");
        if guard.get("forbidden").is_some() {
            return Err(StoreError::Invalid {
                what: "test schema",
                value: "forbidden".into(),
            });
        }
        // A kind of document that takes nothing it cannot judge at once.
        if merged.export_pending_updates()?.is_some() {
            return Err(StoreError::MissingDependencies(id.into()));
        }
        Ok(())
    }));
    let lib = Library::open(tmp.path(), o).unwrap();
    let (remote, updates) = edits(7, 255);
    let (batch, h) = lib
        .receive(&info("node:a"), updates.clone(), Origin::Sync)
        .unwrap();
    assert!(batch.outcomes.iter().all(|o| o.is_applied()));
    assert_eq!(calls.swap(0, Ordering::Relaxed), 1);
    h.unwrap().close();

    let bad = LoroDoc::new();
    bad.get_map("guard").insert("forbidden", true).unwrap();
    bad.commit();
    let mut with_bad = updates.clone();
    with_bad.insert(100, bad.export(ExportMode::all_updates()).unwrap());
    let (batch, h) = lib
        .receive(&info("node:b"), with_bad, Origin::Sync)
        .unwrap();
    let h = h.unwrap();
    let mut want = vec![None; updates.len() + 1];
    want[100] = Some(QuarantineReason::Unsupported);
    assert_eq!(reasons(&batch), want);
    assert_eq!(text(h.doc()), text(&remote));
    assert!(h.doc().get_map("guard").get("forbidden").is_none());
    let looked = calls.swap(0, Ordering::Relaxed);
    assert!(looked <= 40, "{looked} checks to find one update of 257");

    // Held back by the guard, then taken once what it builds on is in,
    // though it was given first.
    let mut late = updates.clone();
    late.rotate_left(1);
    late.push(b"junk".to_vec());
    let mut with_bad = late;
    with_bad.insert(3, bad.export(ExportMode::all_updates()).unwrap());
    let (batch, _h) = lib
        .receive(&info("node:c"), with_bad, Origin::Sync)
        .unwrap();
    let refused: Vec<usize> = reasons(&batch)
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.is_some().then_some(i))
        .collect();
    assert_eq!(refused, [3, updates.len() + 1]);
}

#[test]
fn a_batch_that_cannot_be_stored_is_an_error_and_can_be_sent_again() {
    let tmp = tempfile::tempdir().unwrap();
    let faults = Arc::new(AtomicUsize::new(0));
    let mut o = options();
    o.append_faults = Some(faults.clone());
    let lib = Library::open(tmp.path(), o).unwrap();
    let (remote, updates) = edits(7, 5);
    faults.store(1, Ordering::Relaxed);
    assert!(matches!(
        lib.receive(&info("node:new"), updates.clone(), Origin::Sync),
        Err(StoreError::Io(_))
    ));
    assert_eq!(lib.doc_info("node:new").unwrap(), None);
    let h = create(&lib, "node:open");
    faults.store(1, Ordering::Relaxed);
    assert!(h.import_batch(updates.clone(), Origin::Sync).is_err());
    assert_eq!(
        lib.remote_vv("node:open").unwrap(),
        VersionVector::default()
    );
    let batch = h.import_batch(updates, Origin::Sync).unwrap();
    assert!(batch.outcomes.iter().all(|o| o.is_applied()));
    assert_eq!(text(h.doc()), text(&remote));
    assert!(vv::covers(
        &lib.remote_vv("node:open").unwrap(),
        &remote.oplog_vv()
    ));
    let stored = lib.load_copy("node:open").unwrap();
    assert_eq!(text(&stored), text(&remote));
}
