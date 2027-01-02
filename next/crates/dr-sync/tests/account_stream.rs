//! The account's stream as a whole (M36): started by one device, restored
//! from a backup, reset, compared with, folded, and brought down to a new
//! device in few requests.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{BOOK, Device, TOKEN, count, doc_info, seq_of, update};
use dr_sync::protocol::{FeedRecord, decode_vv};
use dr_sync::{FakeSyncServer, SyncError};
use loro::VersionVector;
use serde_json::json;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn now() -> u64 {
    u64::try_from(dr_store::now_ms()).unwrap()
}

fn assert_same(a: &Device, b: &Device) {
    let ids = |d: &Device| {
        d.lib
            .docs(None, None)
            .unwrap()
            .into_iter()
            .map(|d| d.doc_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(a), ids(b));
    for id in ids(a) {
        assert_eq!(a.text(&id), b.text(&id), "{id}");
    }
}

fn updates(server: &FakeSyncServer) -> Vec<FeedRecord> {
    let mut records = server.records();
    records.retain(|r| r.text("type") == Some("update"));
    records
}

#[test]
fn a_service_restored_from_a_backup_gets_back_what_it_lost() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "备份以前。");
    a.write("doc:gone", "后来删掉的。");
    a.attach("asset-old", b"in the backup");
    a.sync();
    let mut b = Device::new(&server);
    b.sync();
    let backup = server.backup();

    // Confirmed after the backup, and lost with the restore.
    a.write("doc:one", "甲确认过的。");
    a.write("doc:new", "甲新写的一章。");
    a.attach("asset-new", b"after the backup");
    a.lib.purge_doc("doc:gone").unwrap();
    a.sync();
    b.sync();
    b.write("doc:one", "乙确认过的。");
    b.sync();
    a.sync();
    assert_same(&a, &b);
    server.restore(backup);

    // Whoever comes first puts back all it knows; the other finds little
    // left to do.
    b.sync();
    a.sync();
    b.sync();
    assert_same(&a, &b);
    assert_eq!(a.corner(), None);
    let mut c = Device::new(&server);
    c.sync();
    assert_same(&a, &c);
    assert_eq!(
        c.text("doc:one").as_deref(),
        Some("备份以前。甲确认过的。乙确认过的。")
    );
    assert_eq!(c.text("doc:gone"), None);
    assert!(c.has_asset("asset-old") && c.has_asset("asset-new"));
    // The service holds nothing twice.
    server.forget_requests();
    a.sync();
    b.sync();
    assert_eq!(count(&server, "commit"), 0);
}

#[test]
fn what_only_another_device_still_has_comes_back_too() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.sync();
    let backup = server.backup();
    a.write("doc:one", "只有乙还留着。");
    a.sync();
    let mut b = Device::new(&server);
    b.sync();
    drop(a);
    server.restore(backup);

    b.sync();
    let mut c = Device::new(&server);
    c.sync();
    assert_eq!(c.text("doc:one").as_deref(), Some("一。只有乙还留着。"));
}

#[test]
fn a_repair_cut_short_starts_over() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.sync();
    let backup = server.backup();
    a.write("doc:one", "二。");
    a.write("doc:two", "丢掉的一章。");
    a.sync();
    server.restore(backup);
    server.break_route("inventory:assets", Some(503));
    a.try_sync().unwrap_err();
    server.break_route("inventory:assets", None);
    let mut a = a.restarted(&server, "0.2.0-test");
    a.sync();
    let mut b = Device::new(&server);
    b.sync();
    assert_same(&a, &b);
    assert_eq!(b.text("doc:one").as_deref(), Some("一。二。"));
}

#[test]
fn a_lost_answer_costs_a_question_not_a_copy() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.write("doc:two", "二。");
    a.attach("asset-one", b"synthetic attachment");
    server.lose_replies("commit", 1);
    a.try_sync().unwrap_err();
    let stored = server.stored_object_count();
    assert_eq!(stored, 2);

    // The App starts again: it asks, and is told that all is there.
    let mut a = a.restarted(&server, "0.2.0-test");
    server.lose_replies("commit", 1);
    a.try_sync().unwrap_err();
    let mut a = a.restarted(&server, "0.2.0-test");
    a.sync();
    a.sync();
    assert_eq!(
        server.stored_object_count(),
        stored + 1,
        "and the attachment"
    );
    assert!(!a.engine.has_pending_uploads(&a.lib).unwrap());
}

#[test]
fn of_two_first_imports_at_once_one_wins() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let mut b = Device::new(&server);
    for i in 0..5 {
        a.write(&format!("doc:a{i}"), "甲导入的。");
        b.write(&format!("doc:b{i}"), "乙导入的。");
    }
    // Both looked and found nothing.
    assert!(a.engine.client().stream_is_empty(TOKEN).unwrap());
    assert!(b.engine.client().stream_is_empty(TOKEN).unwrap());

    // The answer to the first is lost; asking again is not a second import.
    server.lose_replies("commit", 1);
    assert!(a.engine.claim_account(&a.lib, TOKEN).is_err());
    a.engine.claim_account(&a.lib, TOKEN).unwrap();
    let taken = server.stored_object_count();
    assert!(taken > 0);
    let refused = b.engine.claim_account(&b.lib, TOKEN).unwrap_err();
    assert!(matches!(refused, SyncError::StreamNotEmpty), "{refused:?}");
    assert_eq!(server.stored_object_count(), taken, "nothing of it went up");
    assert_eq!(b.text("doc:b0").as_deref(), Some("乙导入的。"));

    a.sync();
    a.engine.claim_account(&a.lib, TOKEN).unwrap();
    assert_eq!(updates(&server).len(), 5);
}

#[test]
fn the_same_import_on_another_device_does_not_take_the_account_too() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let mut b = Device::new(&server);
    common::import_the_same(&[&a, &b]);
    a.engine.claim_account(&a.lib, TOKEN).unwrap();
    for _ in 0..2 {
        let refused = b.engine.claim_account(&b.lib, TOKEN).unwrap_err();
        assert!(matches!(refused, SyncError::StreamNotEmpty), "{refused:?}");
    }
}

#[test]
fn a_new_device_gets_hundreds_of_documents_in_a_few_requests() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("book:b1", "目录");
    for i in 0..600 {
        a.write(&format!("doc:{i:03}"), &format!("第 {i} 章。"));
    }
    a.sync();
    // Three batches of at most 256, and the feed read twice (docs, assets).
    let sent = server.requests();
    assert_eq!(count(&server, "commit"), 3, "{sent:?}");
    assert!(sent.len() <= 8, "{sent:?}");
    // One chapter written on.
    a.write("doc:007", "又一句。");
    a.sync();

    server.forget_requests();
    let mut b = Device::new(&server);
    let seen = Arc::new(Mutex::new(Vec::new()));
    b.engine.set_pull_progress(Some({
        let seen = Arc::clone(&seen);
        Arc::new(move |p: dr_sync::PullProgress| seen.lock().unwrap().push(p))
    }));
    let report = b.sync();
    assert_eq!(report.downloaded_docs, 602);
    assert_same(&a, &b);
    let asked = server.requests();
    assert!(asked.len() <= 7, "{asked:?}");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.first().unwrap().total_records, 602);
    assert_eq!(seen.last().unwrap().done_records, 602);
    assert_eq!(
        seen.last().unwrap().done_bytes,
        seen.first().unwrap().total_bytes
    );

    // What this device has is not fetched again, whatever it forgot.
    drop(seen);
    server.forget_requests();
    let report = b.engine.restore_library(&b.lib, TOKEN).unwrap();
    assert_eq!(report.downloaded_docs, 0);
    assert_eq!(count(&server, "fetch"), 0);
}

#[test]
fn a_book_with_a_thousand_checklist_items_syncs() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let (info, bytes, vv) = common::checklist_book(1000);
    assert!(vv.len() > 1000);
    a.store(&info, bytes);
    let report = a.sync();
    assert_eq!(report.uploaded_docs, 1);
    assert_eq!(a.engine.set_aside_counts(&a.lib).unwrap(), (0, 0));
    let mut b = Device::new(&server);
    b.sync();
    assert_eq!(b.lib.head(&info.doc_id).unwrap().unwrap().vv, vv);
}

#[test]
fn a_restore_shows_the_books_first() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.sync();
    a.write("book:b1", "目录");
    a.sync();
    let mut b = Device::new(&server);
    let order = Arc::new(Mutex::new(Vec::new()));
    let _subscription = b.lib.subscribe({
        let order = Arc::clone(&order);
        move |event| {
            if let dr_store::StoreEvent::Doc(e) = event {
                order.lock().unwrap().push(e.doc_id.clone());
            }
        }
    });
    b.sync();
    assert_eq!(&**order.lock().unwrap().first().unwrap(), "book:b1");
}

#[test]
fn a_long_tail_is_folded_once_the_document_rests() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let mut b = Device::new(&server);
    a.write("doc:other", "别的。");
    // The whole document once, then 64 additions to it.
    for i in 0..65 {
        a.write("doc:one", &format!("第 {i} 句，写完就传。"));
        a.sync();
        if i == 20 {
            b.sync();
        }
    }
    assert_eq!(
        updates(&server).len(),
        66,
        "still being written: left alone"
    );
    let before = server.used_bytes();

    a.engine.set_fold_quiet(Duration::ZERO);
    let report = a.sync();
    assert_eq!(report.uploaded_complete, 1);
    let left = updates(&server);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(server.used_bytes() < before);
    let folded = left
        .iter()
        .find(|r| r.text("docId") == Some("doc:one"))
        .unwrap();
    assert!(
        decode_vv(folded.text("startVv").unwrap())
            .unwrap()
            .is_empty()
    );
    assert_eq!(a.sync().uploaded_complete, 0, "once");

    // A device in the middle of the tail, and a new one.
    b.write("doc:one", "乙写的一句。");
    b.sync();
    a.sync();
    let mut c = Device::new(&server);
    c.sync();
    assert_eq!(a.text("doc:one"), b.text("doc:one"));
    assert_eq!(a.text("doc:one"), c.text("doc:one"));
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (0, 0));
}

#[test]
fn attachments_over_the_quota_do_not_keep_a_tail_from_being_folded() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    for i in 0..65 {
        a.write("doc:one", &format!("第 {i} 句，写完就传。"));
        a.sync();
    }
    server.set_quota_bytes(1, u64::MAX);
    a.attach("asset-one", b"over the quota");
    a.engine.set_fold_quiet(Duration::ZERO);
    assert!(a.try_sync().unwrap_err().is_quota_exceeded());
    assert_eq!(a.engine.last_report().uploaded_complete, 1);
    assert_eq!(updates(&server).len(), 1);
}

#[test]
fn long_texts_travel_compressed_and_short_ones_as_they_are() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let long = "雨下了一夜，街上的灯都还亮着。".repeat(400);
    a.write("doc:long", &long);
    // By a writer of a fixed name: about one random name in 250 repeats enough
    // of itself for even this little to come out a byte smaller.
    let short = loro::LoroDoc::new();
    short.set_peer_id(0x0123_4567_89ab_cdef).unwrap();
    short.get_text("body").insert(0, "一。").unwrap();
    short.commit();
    a.store(
        &doc_info("doc:short", "opaque-kind", Some(BOOK)),
        short.export(loro::ExportMode::all_updates()).unwrap(),
    );
    a.sync();
    let records = updates(&server);
    let of = |id: &str| {
        records
            .iter()
            .find(|r| r.text("docId") == Some(id))
            .unwrap()
    };
    let packed = of("doc:long");
    assert_eq!(packed.text("comp"), Some("zstd"));
    let size = |field: &str| packed.item[field].as_u64().unwrap();
    assert!(size("size") * 4 < size("rawSize"));
    assert_eq!(of("doc:short").text("comp"), None);

    let mut b = Device::new(&server);
    b.sync();
    assert_eq!(b.text("doc:long").as_deref(), Some(long.as_str()));
    assert_eq!(b.text("doc:short").as_deref(), Some("一。"));

    // One that unpacks to more than it says is stopped there.
    let bomb = zstd::bulk::compress(&vec![0; 1 << 20], 3).unwrap();
    let doc = common::other_doc();
    let mut item = update(
        &doc_info("doc:bomb", "opaque-kind", Some(BOOK)),
        &VersionVector::default(),
        &doc.oplog_vv(),
    );
    item["comp"] = json!("zstd");
    item["rawSize"] = json!(100);
    server.insert_record(item, Some(bomb));
    b.sync();
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (1, 0));
}

#[test]
fn once_a_day_everything_is_compared_and_what_is_missing_goes_up_again() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    for id in ["doc:one", "doc:two", "doc:gone"] {
        a.write(id, "一。");
    }
    a.attach("asset-one", b"synthetic attachment");
    a.sync();
    a.lib.purge_doc("doc:gone").unwrap();
    a.sync();
    server.lose("doc:one");
    server.lose("doc:gone");
    server.lose("asset-one");

    server.forget_requests();
    a.engine.sync_once_at(&a.lib, TOKEN, now()).unwrap();
    assert_eq!(count(&server, "inventory"), 0, "not at every turn");
    a.engine
        .sync_once_at(&a.lib, TOKEN, now() + DAY_MS + 1)
        .unwrap();
    assert_eq!(count(&server, "inventory"), 2);
    a.engine
        .sync_once_at(&a.lib, TOKEN, now() + DAY_MS + 2)
        .unwrap();
    assert_eq!(count(&server, "inventory"), 2);

    let mut b = Device::new(&server);
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。"));
    assert!(b.has_asset("asset-one"));
    assert!(b.lib.purged("doc:gone").unwrap().is_some());
}

#[test]
fn the_comparison_also_finds_what_never_arrived_here() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.sync();
    let mut b = Device::new(&server);
    b.sync();
    a.write("doc:two", "二。");
    a.sync();
    // The record is passed over, whatever the reason.
    let seq = seq_of(&server, "doc:two");
    server.withhold(seq);
    b.sync();
    a.write("doc:one", "后来的。");
    a.sync();
    b.sync();
    assert_eq!(b.text("doc:two"), None);
    server.show(seq);
    b.sync();
    assert_eq!(b.text("doc:two"), None, "the cursor is past it");
    b.engine
        .sync_once_at(&b.lib, TOKEN, now() + DAY_MS + 1)
        .unwrap();
    assert_eq!(b.text("doc:two").as_deref(), Some("二。"));
}

#[test]
fn the_comparison_brings_back_a_file_gone_from_this_disk() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let file = a.attach("asset-one", b"synthetic attachment");
    a.attach("asset-two", b"another");
    a.sync();
    std::fs::remove_file(&file).unwrap();
    a.sync();
    assert!(!file.exists());
    server.forget_requests();
    a.engine
        .sync_once_at(&a.lib, TOKEN, now() + DAY_MS + 1)
        .unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"synthetic attachment");
    assert_eq!(count(&server, "fetch"), 1);
    assert_eq!(count(&server, "commit"), 0);
}

#[test]
fn a_wait_ends_with_news_and_not_with_what_was_asked_before() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.sync();
    server.corrupt_stored(seq_of(&server, "doc:one"));
    // The document is wanted, and this device has none of it.
    let mut b = Device::new(&server);
    b.sync();
    assert!(server.wants("doc:one"));
    b.sync();
    let from = b.engine.listen_from().unwrap();
    let client = b.engine.client().clone();
    let listen = |wait: u32| {
        client
            .changes(
                TOKEN,
                dr_sync::protocol::Channel::Docs,
                Some(&from.cursor),
                1,
                wait,
            )
            .unwrap()
    };
    let start = std::time::Instant::now();
    let page = listen(1);
    assert!(page.records.is_empty());
    assert!(start.elapsed() >= Duration::from_millis(900));

    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| listen(20));
        std::thread::sleep(Duration::from_millis(200));
        let start = std::time::Instant::now();
        a.write("doc:two", "新来的。");
        a.sync();
        assert_eq!(waiting.join().unwrap().records.len(), 1);
        assert!(start.elapsed() < Duration::from_secs(5));
    });
}
