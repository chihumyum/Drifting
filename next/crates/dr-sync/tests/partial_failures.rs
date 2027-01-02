//! A failure stays where it happens: a step of a cycle, a record, a
//! document, an attachment. Everything else goes on, and one state sums it
//! up (M36).

mod common;

use std::time::{Duration, Instant};

use common::{BOOK, Device, TOKEN, count, covers, doc_info, insert_doc, other_doc, seq_of, update};
use dr_store::asset::Variant;
use dr_sync::{FakeSyncServer, SyncCornerState, SyncError, SyncProblem};
use loro::VersionVector;
use serde_json::json;

const MIB: usize = 1024 * 1024;

/// Two devices that have the same documents and one attachment.
fn two_devices(server: &FakeSyncServer) -> (Device, Device) {
    let mut a = Device::new(server);
    a.write("doc:one", "一。");
    a.write("doc:two", "二。");
    a.attach("asset-one", b"synthetic attachment");
    a.sync();
    let mut b = Device::new(server);
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。"));
    assert!(b.has_asset("asset-one"));
    (a, b)
}

#[test]
fn uploads_that_fail_do_not_keep_other_devices_changes_away() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    a.write("doc:one", "甲又写了。");
    a.sync();

    b.write("doc:two", "乙写了。");
    server.break_route("commit", Some(500));
    let error = b.try_sync().unwrap_err();
    assert!(matches!(error, SyncError::Server { status: 500, .. }));
    assert_eq!(b.text("doc:one").as_deref(), Some("一。甲又写了。"));

    server.break_route("commit", None);
    b.sync();
    a.sync();
    assert_eq!(a.text("doc:two").as_deref(), Some("二。乙写了。"));
}

#[test]
fn attachments_that_fail_do_not_hold_up_a_word() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    // The attachments' half of the service is down.
    server.break_route("changes:assets", Some(500));
    server.set_quota_bytes(10, u64::MAX);
    for round in 0..3 {
        a.attach(
            &format!("asset-{round}"),
            b"more than the quota has room for",
        );
        a.write("doc:one", "甲。");
        b.write("doc:two", "乙。");
        a.try_sync().unwrap_err();
        assert!(a.engine.docs_in_order());
        b.try_sync().unwrap_err();
        assert!(b.engine.docs_in_order());
        a.try_sync().unwrap_err();
        assert_eq!(a.text("doc:two"), b.text("doc:two"));
        assert_eq!(a.text("doc:one"), b.text("doc:one"));
    }
}

#[test]
fn a_full_quota_takes_deletions_and_brings_down_what_others_wrote() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    a.write("book:b1", "目录");
    a.write("doc:elsewhere", "删掉的书里的一章");
    a.sync();
    b.write("doc:one", "乙写的。");
    b.sync();

    // Not a byte more fits.
    server.set_quota_bytes(1, 2);
    a.write("doc:two", "传不上去的一句。");
    a.lib.purge_doc("doc:elsewhere").unwrap();
    let error = a.try_sync().unwrap_err();
    assert!(error.is_quota_exceeded(), "{error:?}");
    assert_eq!(
        a.corner(),
        Some(SyncCornerState::Problem(SyncProblem::Quota))
    );
    assert!(
        server
            .records()
            .iter()
            .any(|r| r.text("type") == Some("docPurge")),
        "the deletion went through"
    );
    assert_eq!(a.text("doc:one").as_deref(), Some("一。乙写的。"));

    // Room again: the sentence goes up by itself.
    server.set_quota_bytes(u64::MAX, u64::MAX);
    a.sync();
    assert_eq!(a.corner(), None);
    b.sync();
    assert_eq!(b.text("doc:two").as_deref(), Some("二。传不上去的一句。"));
    assert_eq!(b.text("doc:elsewhere"), None);
}

#[test]
fn records_of_a_later_app_wait_for_it_and_hold_up_nothing() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    let doc = other_doc();
    let none = VersionVector::default();
    let bytes = |doc: &loro::LoroDoc| doc.export(loro::ExportMode::all_updates()).unwrap();

    // A record type, a content format, a compression and an encryption this
    // version has never heard of.
    let info = doc_info(
        "body:01JBQ5W0000000000000000000/mod-prose",
        "body",
        Some(BOOK),
    );
    let mut later_format = update(&info, &none, &doc.oplog_vv());
    later_format["format"] = json!(99);
    let mut later_comp = update(
        &doc_info("doc:c", "opaque-kind", None),
        &none,
        &doc.oplog_vv(),
    );
    later_comp["comp"] = json!("brotli");
    let mut later_enc = update(
        &doc_info("doc:e", "opaque-kind", None),
        &none,
        &doc.oplog_vv(),
    );
    later_enc["enc"] = json!("aead-1");
    server.insert_record(json!({"type": "presence", "docId": "doc:one"}), None);
    for item in [later_format, later_comp, later_enc] {
        server.insert_record(item, Some(bytes(&doc)));
    }

    a.write("doc:one", "后面的照样来。");
    a.sync();
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。后面的照样来。"));
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (4, 0));
    assert_eq!(b.corner(), None, "nothing the author could do about");

    // The same version does not try them again; the next one does.
    server.forget_requests();
    let mut b = b.restarted(&server, "0.2.0-test");
    b.engine.sync_once_at(&b.lib, TOKEN, u64::MAX / 2).unwrap();
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (4, 0));
    let mut b = b.restarted(&server, "0.3.0-test");
    b.sync();
    assert_eq!(
        b.engine.set_aside_counts(&b.lib).unwrap(),
        (4, 0),
        "still unknown to it"
    );
}

#[test]
fn a_damaged_update_is_reported_and_healed_by_a_device_that_has_it_all() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    a.write("doc:one", "传坏的一句。");
    a.write("doc:two", "好的一句。");
    a.sync();
    server.corrupt_stored(seq_of(&server, "doc:one"));

    // The reader gets everything else, and says what is wrong.
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。"));
    assert_eq!(b.text("doc:two").as_deref(), Some("二。好的一句。"));
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (1, 0));
    assert!(server.wants("doc:one"));

    // The writer hears of it on its next cycle and sends the whole.
    let report = a.sync();
    assert_eq!(report.uploaded_complete, 1);
    assert!(!server.wants("doc:one"));
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。传坏的一句。"));
    // What was set aside is needed no longer.
    b.sync();
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (0, 0));

    // And a device that starts from nothing gets it all.
    let mut c = Device::new(&server);
    c.sync();
    assert_eq!(c.text("doc:one"), a.text("doc:one"));
    assert_eq!(c.engine.set_aside_counts(&c.lib).unwrap(), (0, 0));
}

/// SYN-021: the reader has all the service has left, and yet not all there
/// is. It answered for the document with that, and nobody asked the writer.
#[test]
fn a_device_that_could_not_read_an_update_does_not_answer_for_the_document() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    a.write("doc:one", "传坏的一句。");
    a.sync();
    server.corrupt_stored(seq_of(&server, "doc:one"));
    for _ in 0..3 {
        assert_eq!(b.sync().uploaded_complete, 0);
    }
    assert!(server.wants("doc:one"), "the writer is still asked");
    assert_eq!(a.sync().uploaded_complete, 1);
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。传坏的一句。"));
}

/// SYN-015, SYN-021: a chapter whose words are not here yet, or came
/// damaged, is no blank page.
#[test]
fn a_body_whose_words_are_not_here_is_known_to_wait_for_them() {
    use dr_workspace::sync::{Awaited, awaited, coming_bodies};
    const BODY: &str = "body:n-1/mod-prose";
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let words = loro::LoroDoc::new();
    words.get_text("body").insert(0, "写好的一章。").unwrap();
    words.commit();
    a.store(
        &doc_info(BODY, "body", Some(BOOK)),
        words.export(loro::ExportMode::all_updates()).unwrap(),
    );
    // Comes down first.
    a.write("another:one", "别的。");
    a.sync();
    let state = |d: &Device| awaited(&d.lib, BODY).unwrap();

    // While the pull goes on.
    let mut c = Device::new(&server);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (lib, log) = (c.lib.clone(), seen.clone());
    c.engine
        .set_pull_progress(Some(std::sync::Arc::new(move |_| {
            let coming = coming_bodies(&lib, BOOK).unwrap().len();
            log.lock()
                .unwrap()
                .push((awaited(&lib, BODY).unwrap(), coming));
        })));
    c.sync();
    c.engine.set_pull_progress(None);
    let seen = seen.lock().unwrap().clone();
    assert!(seen.contains(&(Some(Awaited::Coming), 1)), "{seen:?}");
    assert_eq!(state(&c), None);
    assert!(coming_bodies(&c.lib, BOOK).unwrap().is_empty());

    // It came damaged; then the writer sends it again.
    server.corrupt_stored(seq_of(&server, BODY));
    let mut b = Device::new(&server);
    b.sync();
    assert_eq!(state(&b), Some(Awaited::Failed));
    // The service leaves it out by now and only asks for it.
    let mut d = Device::new(&server);
    d.sync();
    assert_eq!(state(&d), Some(Awaited::Failed));
    a.sync();
    for reader in [&mut b, &mut d] {
        reader.sync();
        assert_eq!(state(reader), None);
        assert_eq!(reader.text(BODY).as_deref(), Some("写好的一章。"));
    }
    assert_eq!(state(&a), None, "and never where they were written");
}

/// The net goes while the attachments of a first pull come down: once it is
/// back, what is left is told like the rest, and the tries without a net are
/// no failures of the service.
#[test]
fn a_first_pull_that_goes_on_with_its_attachments_says_how_far_it_is() {
    let server = std::sync::Arc::new(FakeSyncServer::start(TOKEN));
    let attachment = vec![7u8; 4096];
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.attach("asset-one", &attachment);
    a.sync();

    let mut b = Device::new(&server);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    b.engine.set_pull_progress(Some({
        let (server, seen) = (server.clone(), seen.clone());
        std::sync::Arc::new(move |p: dr_sync::PullProgress| {
            // The words are in.
            if p.done_records == 1 && p.total_records == 2 {
                server.set_offline(true);
            }
            seen.lock().unwrap().push(p);
        })
    }));
    for _ in 0..4 {
        b.try_sync().unwrap_err();
    }
    assert_eq!(b.text("doc:one").as_deref(), Some("一。"));
    assert!(!b.engine.first_read_open());
    assert!(!b.has_asset("asset-one"));
    assert_eq!(b.corner(), Some(SyncCornerState::Offline));

    server.set_offline(false);
    seen.lock().unwrap().clear();
    server.break_route("fetch", Some(500));
    b.try_sync().unwrap_err();
    assert_eq!(b.engine.health_snapshot().library_failed_cycles, 1);
    server.break_route("fetch", None);
    b.sync();
    assert!(b.has_asset("asset-one"));
    let told: Vec<_> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|p| (p.done_bytes, p.total_bytes))
        .collect();
    assert_eq!(told, [(0, 4096), (0, 4096), (4096, 4096)]);

    seen.lock().unwrap().clear();
    b.sync();
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn an_update_that_does_not_hold_what_its_record_says_is_damaged() {
    let server = FakeSyncServer::start(TOKEN);
    let (_, mut b) = two_devices(&server);
    let doc = other_doc();
    let mut claimed = doc.oplog_vv();
    claimed.insert(7, 41);
    let info = doc_info("doc:claims", "opaque-kind", Some(BOOK));
    server.insert_record(
        update(&info, &VersionVector::default(), &claimed),
        Some(doc.export(loro::ExportMode::all_updates()).unwrap()),
    );
    b.sync();
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (1, 0));
    assert_eq!(count(&server, "damaged"), 1);
    assert!(
        !covers(&b.lib.remote_vv("doc:claims").unwrap(), &claimed),
        "what never came does not count as here"
    );
}

#[test]
fn an_attachment_garbled_on_the_way_is_asked_for_again() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    a.attach("asset-two", b"second attachment");
    a.write("doc:one", "正文照走。");
    a.sync();
    let seq = seq_of(&server, "asset-two");
    server.garble(seq, true);
    b.sync();
    assert!(!b.has_asset("asset-two"));
    assert_eq!(b.text("doc:one").as_deref(), Some("一。正文照走。"));
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (1, 0));

    server.garble(seq, false);
    let later = u64::try_from(dr_store::now_ms()).unwrap() + 2 * 60_000;
    b.engine.sync_once_at(&b.lib, TOKEN, later).unwrap();
    assert!(b.has_asset("asset-two"));
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (0, 0));
}

#[test]
fn an_attachment_that_cannot_go_up_leaves_the_others_alone() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    let lost = a.attach("asset-lost", b"its file will be gone");
    let spoiled = a.attach("asset-spoiled", b"its file will be another");
    a.attach("asset-huge", &vec![7; 65 * MIB]);
    a.attach("asset-fine", b"nothing wrong with this one");
    std::fs::remove_file(&lost).unwrap();
    std::fs::write(&spoiled, b"something else").unwrap();
    a.write("doc:one", "一。");
    a.write("doc:two", "二。");

    let report = a.sync();
    assert_eq!((report.uploaded_docs, report.uploaded_assets), (2, 1));
    assert_eq!(a.corner(), None);
    assert_eq!(a.engine.set_aside_counts(&a.lib).unwrap(), (0, 3));
    assert_eq!(
        a.engine.pending_upload_counts(&a.lib).unwrap(),
        (0, 0, 0),
        "nothing waits for what will not happen"
    );
    // Nor is any of them read again and again.
    server.forget_requests();
    a.sync();
    assert_eq!(count(&server, "commit"), 0);

    // The file is back: it goes up.
    std::fs::write(&lost, b"its file will be gone").unwrap();
    let mut a = a.restarted(&server, "0.2.0-test");
    assert_eq!(a.sync().uploaded_assets, 1);
    assert_eq!(a.engine.set_aside_counts(&a.lib).unwrap(), (0, 2));
}

#[test]
fn a_slow_line_takes_its_time_and_a_dead_one_is_given_up() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.engine
        .client_mut()
        // More than a busy machine holds one thread up.
        .set_stall_limit(Duration::from_millis(1500));
    // Well over twice the limit, moving all the while. (What the system buffers
    // on its own counts as sent; the client allows for it.)
    a.attach("asset-slow", &vec![3; 24 * MIB]);
    server.set_upload_rate(Some(6 * MIB as u64));
    let start = Instant::now();
    a.sync();
    assert!(start.elapsed() > Duration::from_secs(3));
    assert!(
        a.lib
            .asset("asset-slow", Variant::Source)
            .unwrap()
            .unwrap()
            .uploaded_ms
            .is_some()
    );

    a.attach("asset-stuck", &vec![3; 24 * MIB]);
    server.set_upload_rate(Some(0));
    let start = Instant::now();
    let error = a.try_sync().unwrap_err();
    assert!(matches!(error, SyncError::Interrupted(_)), "{error:?}");
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn while_an_attachment_goes_up_the_words_do_not_wait() {
    let server = FakeSyncServer::start(TOKEN);
    let mut a = Device::new(&server);
    a.write("doc:one", "一。");
    a.sync();
    let mut b = Device::new(&server);
    b.sync();
    a.attach("asset-slow", &vec![3; 24 * MIB]);
    server.set_upload_rate(Some(3 * MIB as u64));
    let Device {
        lib,
        mut engine,
        dir,
        ..
    } = a;
    std::thread::scope(|scope| {
        let uploading = scope.spawn(|| engine.sync_once(&lib, TOKEN).unwrap());
        // The last thing asked before the attachment goes.
        while count(&server, "usage") == 0 && !uploading.is_finished() {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        let handle = lib
            .open_doc("doc:one", dr_store::OpenDoc::Existing)
            .unwrap();
        handle
            .write(dr_store::Origin::User, |doc| {
                let _ = doc.get_text("body").insert(0, "边传边写。");
            })
            .unwrap();
        handle.close();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            b.sync();
            if b.text("doc:one").as_deref() == Some("边传边写。一。") {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            !uploading.is_finished(),
            "the words arrived before the attachment was through"
        );
        assert_eq!(uploading.join().unwrap().uploaded_assets, 1);
    });
    drop((lib, dir));
}

#[test]
fn an_app_too_old_an_account_reset_and_a_session_expired_are_told_apart() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, _) = two_devices(&server);

    server.set_expected_token("synthetic-new-token");
    assert!(a.try_sync().unwrap_err().is_unauthorized());
    assert_eq!(
        a.corner(),
        Some(SyncCornerState::Problem(SyncProblem::Reauth))
    );
    server.set_expected_token(TOKEN);
    a.sync();
    assert_eq!(a.corner(), None);

    server.set_protocol(2);
    let error = a.try_sync().unwrap_err();
    assert!(
        matches!(
            error,
            SyncError::UpgradeRequired {
                minimum: 2,
                current: 2
            }
        ),
        "{error:?}"
    );
    assert!(error.stops_sync());
    assert_eq!(
        a.corner(),
        Some(SyncCornerState::Problem(SyncProblem::NotStarted))
    );
    server.set_protocol(1);
    a.sync();
    assert_eq!(a.corner(), None);

    // An operator emptied the account: the library stays as it is and
    // nothing is uploaded into the new, empty stream.
    server.reset_account();
    a.write("doc:one", "写在重设之后。");
    for _ in 0..2 {
        let error = a.try_sync().unwrap_err();
        assert!(matches!(error, SyncError::StreamReset), "{error:?}");
        assert!(error.stops_sync());
    }
    assert_eq!(server.stored_object_count(), 0);
    assert_eq!(a.text("doc:one").as_deref(), Some("一。写在重设之后。"));
    assert!(a.has_asset("asset-one"));
}

#[test]
fn a_document_the_service_will_not_have_is_not_sent_for_ever() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    // Another device made the document something else before this one.
    let info = doc_info("doc:three", "another-kind", Some(BOOK));
    insert_doc(&server, &info, &other_doc());
    a.write("doc:three", "三。");
    a.write("doc:one", "照常。");
    let refused = |a: &mut Device| {
        let error = a.try_sync().unwrap_err();
        assert!(
            matches!(error, SyncError::Refused { documents: 1 }),
            "{error:?}"
        );
        assert!(a.engine.docs_in_order(), "the others keep their schedule");
    };
    refused(&mut a);
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。照常。"));
    assert_eq!(a.engine.set_aside_counts(&a.lib).unwrap(), (1, 1));
    server.forget_requests();
    refused(&mut a);
    refused(&mut a);
    assert_eq!(count(&server, "commit"), 0);
    // What the service does not have is never passed over in silence.
    assert_eq!(
        a.corner(),
        Some(SyncCornerState::Problem(SyncProblem::Failing))
    );
    let mut a = a.restarted(&server, "0.2.0-test");
    refused(&mut a);
}

#[test]
fn a_document_deleted_elsewhere_while_it_is_open_here_is_no_failure() {
    let server = FakeSyncServer::start(TOKEN);
    let (mut a, mut b) = two_devices(&server);
    let open = a
        .lib
        .open_doc("doc:two", dr_store::OpenDoc::Existing)
        .unwrap();
    b.lib.purge_doc("doc:two").unwrap();
    b.sync();
    open.write(dr_store::Origin::User, |doc| {
        let _ = doc.get_text("body").insert(0, "还在写。");
    })
    .unwrap();
    open.flush().unwrap();
    for _ in 0..4 {
        assert!(a.sync().blocked_on_open_doc);
    }
    assert_eq!(a.corner(), None);
    open.close();
    a.sync();
    assert_eq!(a.text("doc:two"), None);
    assert_eq!(a.corner(), None);
}
