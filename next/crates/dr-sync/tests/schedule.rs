//! When the runtime syncs (M36): soon after the author pauses, as soon as
//! another device commits, no more often than a failing service asks, and
//! never in the way of leaving.

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{Device, TOKEN, count};
use dr_sync::{
    CancelToken, FakeSyncServer, SyncProblem, SyncRuntime, SyncScheduleConfig, SyncSessionMode,
    SyncTarget, sync_problems_of,
};

/// Nothing happens by the clock, so that whatever does has another reason.
fn patient() -> SyncScheduleConfig {
    SyncScheduleConfig {
        periodic_interval: Duration::from_secs(3600),
        background_interval: Duration::from_secs(3600),
        edit_debounce: Duration::from_millis(50),
        max_debounce_wait: Duration::from_millis(500),
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(100),
        drain_timeout: Duration::from_secs(4),
    }
}

struct Running {
    device: Device,
    runtime: SyncRuntime,
}

impl Running {
    fn start(server: &FakeSyncServer, config: SyncScheduleConfig) -> Self {
        let device = Device::new(server);
        let runtime = SyncRuntime::start(config);
        runtime.configure(Some(SyncTarget::new(device.lib.clone())), connected(server));
        until("the first cycle", || {
            runtime.snapshot().completed_cycles > 0
        });
        Self { device, runtime }
    }
}

fn connected(server: &FakeSyncServer) -> SyncSessionMode {
    SyncSessionMode::Connected {
        base_url: server.base_url().into(),
        user_id: "synthetic-user".into(),
        access_token: TOKEN.into(),
        library_root: "/Users/example/library".into(),
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "waiting for {what}"
        );
        sleep(Duration::from_millis(5));
    }
    start.elapsed()
}

/// The request held open for news has arrived.
fn listening(server: &FakeSyncServer) {
    until("the listener", || server.waiting() > 0);
}

#[test]
fn another_device_sees_a_change_at_once() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    let b = Running::start(&server, patient());
    until("both listeners", || server.waiting() == 2);
    for i in 0..3 {
        let id = format!("doc:{i}");
        a.device.write(&id, "甲写的。");
        let took = until("the change", || b.device.text(&id).is_some());
        assert!(took < Duration::from_secs(2), "{took:?}");
        until("both listeners again", || server.waiting() == 2);
    }
    // Its own uploads do not wake the writer.
    until("the writer's cycles", || {
        a.runtime.snapshot().completed_cycles >= 4
    });
    sleep(Duration::from_millis(300));
    assert_eq!(a.runtime.snapshot().completed_cycles, 4);
    assert_eq!(b.runtime.snapshot().completed_cycles, 4);
}

#[test]
fn a_deletion_alone_goes_up_by_itself() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    let sent = |kind: &str| {
        let records = server.records();
        records
            .iter()
            .filter(|r| r.text("type") == Some(kind))
            .count()
    };
    // Nothing of these is on this device: the deletion is all there is.
    a.device.lib.purge_asset("b2", "asset-elsewhere").unwrap();
    until("the attachment's tombstone", || sent("assetPurge") == 1);
    a.device.lib.purge_book("b3").unwrap();
    until("the book's tombstone", || sent("bookPurge") == 1);

    a.device.write("doc:one", "一。");
    a.device.attach("asset-one", b"synthetic");
    // By kind: the two tombstones above are stored objects too.
    until("the uploads", || sent("update") == 1 && sent("asset") == 1);
    a.device.lib.purge_asset(common::BOOK, "asset-one").unwrap();
    until("the attachment's tombstone", || sent("assetPurge") == 2);
    a.device.lib.purge_book(common::BOOK).unwrap();
    until("the book's tombstone", || sent("bookPurge") == 2);
}

#[test]
fn in_the_background_it_uploads_at_once_and_then_keeps_still() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(
        &server,
        SyncScheduleConfig {
            edit_debounce: Duration::from_secs(600),
            max_debounce_wait: Duration::from_secs(600),
            ..patient()
        },
    );
    listening(&server);
    a.device.write("doc:one", "一。");
    a.runtime.set_foreground(false);
    until("the upload", || server.stored_object_count() == 1);
    until("the listener's end", || server.waiting() == 0);
    // Another book closes while the App is behind: the same.
    a.device.write("doc:one", "二。");
    a.runtime.flush_edits();
    until("the second upload", || server.stored_object_count() == 2);

    let mut b = Device::new(&server);
    b.sync();
    b.write("doc:two", "乙写的。");
    b.sync();
    server.forget_requests();
    sleep(Duration::from_millis(300));
    assert_eq!(server.sync_request_count(), 0);
    assert_eq!(a.device.text("doc:two"), None);

    // In front again it looks at once, and listens.
    a.runtime.set_foreground(true);
    until("the change", || a.device.text("doc:two").is_some());
    listening(&server);
}

/// A book closes, or the App goes behind, while a cycle is under way: what that cycle
/// did not see goes up right after it, not when the typing pauses.
#[test]
fn an_upload_asked_for_during_a_cycle_is_not_put_off() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(
        &server,
        SyncScheduleConfig {
            edit_debounce: Duration::from_secs(600),
            max_debounce_wait: Duration::from_secs(600),
            ..patient()
        },
    );
    listening(&server);
    server.set_request_delay(Duration::from_millis(150));
    a.device.write("doc:one", "一。");
    a.runtime.flush_edits();
    until("a cycle under way", || {
        a.runtime.snapshot().health.library_busy
    });
    // Two edits: one before the upload is asked for, one after.
    a.device.write("doc:two", "二。");
    a.runtime.flush_edits();
    a.device.write("doc:three", "三。");
    until("all of it", || server.stored_object_count() == 3);
}

#[test]
fn leaving_does_not_wait_for_the_service_to_speak() {
    let server = FakeSyncServer::start(TOKEN);
    let quick = Duration::from_millis(700);
    // Quitting.
    let a = Running::start(&server, patient());
    listening(&server);
    let start = Instant::now();
    a.runtime.drain_and_detach().unwrap();
    drop(a.runtime);
    assert!(start.elapsed() < quick, "{:?}", start.elapsed());
    a.device.lib.close().expect("nothing holds the library");
    until("the listener's end", || server.waiting() == 0);

    // Changing accounts.
    let b = Running::start(&server, patient());
    listening(&server);
    let start = Instant::now();
    let next = Device::new(&server);
    b.runtime.configure(
        Some(SyncTarget::new(next.lib.clone())),
        SyncSessionMode::Connected {
            base_url: server.base_url().into(),
            user_id: "synthetic-user-2".into(),
            access_token: "synthetic-token-2".into(),
            library_root: "/Users/example/library-2".into(),
        },
    );
    assert!(start.elapsed() < quick, "{:?}", start.elapsed());
    b.device.lib.close().expect("nothing holds the library");
    until("the listener's end", || server.waiting() == 0);
}

#[test]
fn leaving_during_a_large_upload_sends_the_words_and_goes() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    server.set_upload_rate(Some(1024 * 1024));
    a.device.attach("asset-large", &vec![5; 40 * 1024 * 1024]);
    until("the attachment under way", || {
        a.runtime.snapshot().health.library_busy && count(&server, "usage") > 0
    });
    sleep(Duration::from_millis(300));
    a.device.write("doc:last", "退出前的最后一句。");
    let start = Instant::now();
    let _ = a.runtime.drain_and_detach();
    assert!(start.elapsed() < Duration::from_secs(6));
    a.device.lib.close().expect("nothing holds the library");
    let mut b = Device::new(&server);
    b.sync();
    assert_eq!(b.text("doc:last").as_deref(), Some("退出前的最后一句。"));
}

/// X-exp-6: the same picture put in twice is stored once, but its second copy
/// is there for a moment, and its upload may be under way when it goes. The
/// service is told to let go of it.
#[test]
fn a_copy_taken_back_during_its_upload_does_not_stay_in_the_account() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    server.set_upload_rate(Some(1024 * 1024));
    a.device.attach("asset-copy", &vec![7; 2 * 1024 * 1024]);
    until("the upload under way", || {
        a.runtime.snapshot().health.library_busy && count(&server, "usage") > 0
    });
    sleep(Duration::from_millis(300));
    let lib = &a.device.lib;
    lib.discard_asset(common::BOOK, "asset-copy").unwrap();
    until("the upload and what follows it", || {
        !lib.purged_assets().unwrap().is_empty() && lib.purges_to_upload().unwrap().is_empty()
    });
    let mut b = Device::new(&server);
    b.sync();
    assert!(!b.has_asset("asset-copy"));
}

/// ACC-015: 「传完再退出」 waits for all of it, however long the line takes;
/// it says what is left when it cannot go on, and stops when nobody waits.
#[test]
fn signing_out_after_the_upload_waits_for_all_of_it() {
    let server = FakeSyncServer::start(TOKEN);
    let config = SyncScheduleConfig {
        drain_timeout: Duration::from_millis(100),
        ..patient()
    };
    let a = Running::start(&server, config);
    server.set_upload_rate(Some(1024 * 1024));
    a.device.attach("asset-large", &vec![5; 1024 * 1024]);
    a.device.write("doc:one", "登出前的一句。");
    let start = Instant::now();
    assert_eq!(a.runtime.drain_before_sign_out(&CancelToken::default()), 0);
    assert!(start.elapsed() > Duration::from_millis(500));
    let mut b = Device::new(&server);
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("登出前的一句。"));

    // Given up: it stops, and the change goes up in its own time.
    server.set_upload_rate(None);
    server.set_request_delay(Duration::from_secs(30));
    a.device.write("doc:two", "二。");
    let _ = a.runtime.sync_now();
    let wanted = CancelToken::default();
    let start = Instant::now();
    std::thread::scope(|scope| {
        let left = scope.spawn(|| a.runtime.drain_before_sign_out(&wanted));
        sleep(Duration::from_millis(300));
        a.runtime.give_up_drain(&wanted);
        assert_eq!(left.join().unwrap(), 1);
    });
    assert!(start.elapsed() < Duration::from_secs(5));
    server.set_request_delay(Duration::ZERO);
    until("the change given up on", || {
        server.doc_vv("doc:two") == a.device.lib.head("doc:two").unwrap().unwrap().vv
    });
}

/// SYN-026: paused, leaving uploads nothing, and the next start is paused
/// until the author goes on.
#[test]
fn paused_stays_paused_through_leaving_and_the_next_start() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    a.runtime.set_user_paused(true);
    until("the pause", || a.runtime.snapshot().user_paused);
    a.device.write("doc:one", "暂停时写的一句。");
    until("the count of what waits", || {
        a.runtime.snapshot().pending_docs == 1
    });
    let before = server.stored_object_count();
    a.runtime.drain_and_detach().unwrap();
    assert_eq!(server.stored_object_count(), before);

    let target = || SyncTarget::new(a.device.lib.clone()).paused(true);
    a.runtime.configure(Some(target()), connected(&server));
    let now = a.runtime.snapshot();
    assert!(now.user_paused && now.health.paused);
    a.runtime.flush_edits();
    a.runtime.set_foreground(false);
    a.runtime.set_foreground(true);
    sleep(Duration::from_millis(300));
    assert_eq!(server.stored_object_count(), before);

    a.runtime.set_user_paused(false);
    until("what was written while paused", || {
        server.stored_object_count() > before
    });

    // 「立即同步」 is the other way on.
    a.runtime.drain_and_detach().unwrap();
    a.runtime.configure(Some(target()), connected(&server));
    a.device.write("doc:two", "再一句。");
    a.runtime.sync_now().unwrap();
    assert!(!a.runtime.snapshot().user_paused);
    assert_eq!(
        server.doc_vv("doc:two"),
        a.device.lib.head("doc:two").unwrap().unwrap().vv
    );
}

/// Paused, 「传完再退出」 still uploads: the author asked for it.
#[test]
fn an_upload_asked_for_before_signing_out_goes_while_paused() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    a.runtime.set_user_paused(true);
    a.device.write("doc:one", "暂停时写的一句。");
    assert_eq!(a.runtime.drain_before_sign_out(&CancelToken::default()), 0);
    assert_eq!(
        server.doc_vv("doc:one"),
        a.device.lib.head("doc:one").unwrap().unwrap().vv
    );
    // Not signed out after all: still paused, and 继续 goes on.
    assert!(a.runtime.snapshot().user_paused);
    a.runtime.set_user_paused(false);
    a.device.write("doc:two", "再一句。");
    until("the next upload", || {
        server.doc_vv("doc:two") == a.device.lib.head("doc:two").unwrap().unwrap().vv
    });
}

#[test]
fn a_service_that_never_answers_does_not_keep_the_app_from_quitting() {
    let server = FakeSyncServer::start(TOKEN);
    let config = SyncScheduleConfig {
        drain_timeout: Duration::from_millis(500),
        ..patient()
    };
    let a = Running::start(&server, config);
    server.set_request_delay(Duration::from_secs(30));
    a.device.write("doc:one", "没传上去的一句。");
    let start = Instant::now();
    a.runtime.drain_and_detach().unwrap_err();
    drop(a.runtime);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    a.device.lib.close().expect("nothing holds the library");
}

/// WIN-036: a quit waited for the pause and for the last upload, each up to
/// its own limit.
#[test]
fn pausing_and_the_last_upload_share_one_limit() {
    let server = FakeSyncServer::start(TOKEN);
    let config = SyncScheduleConfig {
        drain_timeout: Duration::from_secs(3),
        ..patient()
    };
    let a = Running::start(&server, config);
    server.set_request_delay(Duration::from_secs(30));
    a.device.write("doc:one", "没传上去的一句。");
    until("an upload that gets no answer", || {
        a.runtime.snapshot().health.library_busy
    });
    let start = Instant::now();
    a.runtime.pause_for_release();
    let _ = a.runtime.drain_and_detach();
    assert!(
        start.elapsed() < Duration::from_millis(3700),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_day_of_typing_goes_up_in_pauses_not_in_keystrokes() {
    let defaults = SyncScheduleConfig::default();
    assert_eq!(defaults.edit_debounce, Duration::from_secs(5));
    assert_eq!(defaults.max_debounce_wait, Duration::from_secs(30));

    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(
        &server,
        SyncScheduleConfig {
            // Longer than a busy machine keeps one key waiting.
            edit_debounce: Duration::from_millis(1000),
            max_debounce_wait: Duration::from_millis(1500),
            ..patient()
        },
    );
    // Without a pause: only the longest wait sends anything.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(3300) {
        a.device.write("doc:one", "字");
        sleep(Duration::from_millis(30));
    }
    let sent = server.stored_object_count();
    assert!((1..=3).contains(&sent), "{sent}");
    let written = a.device.text("doc:one");
    until("the last of it", || {
        server.doc_vv("doc:one") == a.device.lib.head("doc:one").unwrap().unwrap().vv
    });
    assert!(written.unwrap().chars().count() > 3 * sent);
    assert!(server.stored_object_count() <= sent + 1);
}

#[test]
fn an_app_too_old_stops_asking_and_says_so() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    listening(&server);
    server.set_protocol(2);
    a.device.write("doc:one", "一。");
    until("the answer", || a.runtime.snapshot().health.stopped);
    assert_eq!(
        sync_problems_of(&a.runtime.snapshot().health, a_moment_ago()),
        [SyncProblem::NotStarted]
    );
    sleep(Duration::from_millis(200));
    server.forget_requests();
    a.device.write("doc:one", "二。");
    sleep(Duration::from_millis(500));
    assert_eq!(server.sync_request_count(), 0, "{:?}", server.requests());

    // After the update (or for the author's Retry) it goes on.
    server.set_protocol(1);
    a.runtime.trigger_retry();
    until("the upload", || server.stored_object_count() > 0);
    assert!(!a.runtime.snapshot().health.stopped);
}

#[test]
fn it_asks_again_when_the_service_says_and_not_before() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, patient());
    server.set_retry_after(Some(2));
    server.set_forced_status_error(Some(503));
    a.device.write("doc:one", "一。");
    until("the refusal", || {
        a.runtime.snapshot().consecutive_backoff_failures > 0
    });
    let refused = Instant::now();
    server.set_forced_status_error(None);
    server.forget_requests();
    a.device.write("doc:one", "二。");
    until("the upload", || server.stored_object_count() > 0);
    assert!(refused.elapsed() > Duration::from_millis(1700));

    // Without word from the service it tries again by itself.
    server.set_retry_after(None);
    server.set_forced_status_error(Some(503));
    a.device.write("doc:one", "三。");
    until("a few tries", || {
        a.runtime.snapshot().consecutive_backoff_failures >= 3
    });
    server.set_forced_status_error(None);
    until("the upload", || server.stored_object_count() == 2);
}

/// One try, and then none for an hour.
fn one_try() -> SyncScheduleConfig {
    SyncScheduleConfig {
        initial_backoff: Duration::from_secs(3600),
        max_backoff: Duration::from_secs(3600),
        ..patient()
    }
}

fn failed(running: &Running) -> bool {
    running.runtime.snapshot().consecutive_backoff_failures > 0
}

/// Off the network a phone waits longer and longer between tries. Taken up
/// again, or told that there is a network, it does not sit out what is left
/// of the wait.
#[test]
fn in_front_again_it_does_not_sit_out_the_wait_for_the_network() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, one_try());
    server.set_offline(true);
    a.device.write("doc:one", "一。");
    until("the failure", || failed(&a));
    a.runtime.set_foreground(false);
    server.set_offline(false);
    a.runtime.set_foreground(true);
    until("the upload", || server.stored_object_count() == 1);
    until("the end of the cycle", || !failed(&a));

    server.set_offline(true);
    a.device.write("doc:two", "二。");
    until("the failure", || failed(&a));
    server.set_offline(false);
    a.runtime.network_is_back();
    until("the upload", || server.stored_object_count() == 2);
}

/// A first sync that was cut short is told apart from one that came through,
/// with and without the network, and after the app was closed in between
/// (X-r5and-2: the shelf was empty and said nothing).
#[test]
fn an_account_never_read_to_its_end_is_told_apart() {
    let server = FakeSyncServer::start(TOKEN);
    let there = Running::start(&server, patient());
    assert!(!there.runtime.snapshot().first_read_open);
    there.device.write("doc:one", "一。");
    until("the upload", || server.stored_object_count() == 1);

    let device = Device::new(&server);
    let runtime = SyncRuntime::start(one_try());
    let target = || Some(SyncTarget::new(device.lib.clone()));
    let away = || SyncSessionMode::OfflineAccount {
        library_root: "/Users/example/library".into(),
    };
    server.set_offline(true);
    runtime.configure(target(), connected(&server));
    until("the failure", || {
        runtime.snapshot().consecutive_backoff_failures > 0
    });
    assert!(runtime.snapshot().first_read_open);
    runtime.configure(target(), away());
    assert!(runtime.snapshot().first_read_open, "opened off the network");
    runtime.configure(None, SyncSessionMode::SignedOut);
    assert!(!runtime.snapshot().first_read_open, "nobody's library");

    server.set_offline(false);
    runtime.configure(target(), connected(&server));
    until("the first cycle", || {
        runtime.snapshot().completed_cycles > 0
    });
    assert!(!runtime.snapshot().first_read_open);
    assert_eq!(device.text("doc:one").as_deref(), Some("一。"));
    runtime.configure(target(), away());
    assert!(!runtime.snapshot().first_read_open);
}

/// The wait a failing service asked for is another matter.
#[test]
fn in_front_again_it_still_waits_for_a_service_that_fails() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, one_try());
    listening(&server);
    server.set_forced_status_error(Some(503));
    a.device.write("doc:one", "一。");
    until("the refusal", || failed(&a));
    a.runtime.set_foreground(false);
    server.set_forced_status_error(None);
    a.runtime.set_foreground(true);
    a.runtime.network_is_back();
    sleep(Duration::from_millis(300));
    assert_eq!(server.stored_object_count(), 0);
}

/// News that come while a failed cycle waits for its next try stay unread
/// until then. They are not asked for over and over meanwhile.
#[test]
fn news_during_the_wait_after_a_failure_are_asked_for_once() {
    let server = FakeSyncServer::start(TOKEN);
    let a = Running::start(&server, one_try());
    listening(&server);
    server.set_forced_status_error(Some(503));
    a.device.write("doc:one", "甲写的。");
    until("the refusal", || failed(&a));
    server.set_forced_status_error(None);

    let b = Running::start(&server, patient());
    b.device.write("doc:two", "乙写的。");
    until("the upload", || server.stored_object_count() == 1);
    server.forget_requests();
    sleep(Duration::from_millis(500));
    let asked = server.sync_request_count();
    assert!(asked < 10, "{asked} requests in half a second");
}

fn a_moment_ago() -> u64 {
    u64::try_from(dr_store::now_ms()).unwrap()
}

/// The stored source of `asset` on `device`.
fn source_of(device: &Device, asset: &str) -> dr_store::asset::AssetRecord {
    device
        .lib
        .asset(asset, dr_store::asset::Variant::Source)
        .unwrap()
        .expect("the attachment")
}

/// Two devices with the synthetic picture `asset-one`, quiet.
fn a_picture_on_two_devices(server: &FakeSyncServer) -> (Running, Running) {
    let a = Running::start(server, patient());
    a.device.attach("asset-one", b"synthetic picture");
    until("the upload", || {
        source_of(&a.device, "asset-one").uploaded_ms.is_some()
    });
    let b = Running::start(server, patient());
    until("the download", || b.device.has_asset("asset-one"));
    until("both listeners", || server.waiting() == 2);
    server.forget_requests();
    (a, b)
}

/// SYN-021: a picture whose file on this device is not the one recorded
/// comes down again as soon as a view is about to show it, and once.
#[test]
fn a_broken_picture_comes_down_again_when_it_is_shown() {
    let server = FakeSyncServer::start(TOKEN);
    let (_a, b) = a_picture_on_two_devices(&server);
    let path = source_of(&b.device, "asset-one").path;
    let aside = path.with_extension("bin.damaged");

    // Nothing is wrong with it.
    b.device.lib.asset_shown("asset-one");
    sleep(Duration::from_millis(200));
    assert_eq!(count(&server, "fetch"), 0);

    // Cut short, then other bytes of the same size, then gone.
    for (times, broken) in [
        (1, Some(b"synthetic".as_slice())),
        (2, Some(b"synthetic PICTURE".as_slice())),
        (3, None),
    ] {
        match broken {
            Some(bytes) => std::fs::write(&path, bytes).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
        for _ in 0..3 {
            b.device.lib.asset_shown("asset-one");
        }
        let took = until("the right file", || {
            std::fs::read(&path).is_ok_and(|now| now == b"synthetic picture") && !aside.exists()
        });
        assert!(took < Duration::from_secs(5), "{took:?}");
        b.device.lib.asset_shown("asset-one");
        sleep(Duration::from_millis(200));
        assert_eq!(count(&server, "fetch"), times);
    }

    // Paused, it waits for the author to go on.
    b.runtime.set_user_paused(true);
    std::fs::write(&path, b"synthetic").unwrap();
    b.device.lib.asset_shown("asset-one");
    sleep(Duration::from_millis(200));
    assert_eq!(std::fs::read(&path).unwrap(), b"synthetic");
    b.runtime.set_user_paused(false);
    until("the right file", || {
        std::fs::read(&path).is_ok_and(|now| now == b"synthetic picture")
    });
}

/// The service has lost it too: it is asked for once, then at the times of
/// everything that could not be used, however often it is shown. What is
/// left of it stays beside its place.
#[test]
fn a_broken_picture_that_does_not_come_keeps_to_its_times() {
    let server = FakeSyncServer::start(TOKEN);
    let (_a, b) = a_picture_on_two_devices(&server);
    let path = source_of(&b.device, "asset-one").path;
    server.release_bytes(common::seq_of(&server, "asset-one"));
    std::fs::write(&path, b"synthetic").unwrap();
    b.device.lib.asset_shown("asset-one");
    until("the failed download", || {
        !b.device.lib.quarantined().unwrap().is_empty()
    });
    let asked = count(&server, "fetch");
    for _ in 0..5 {
        b.device.lib.asset_shown("asset-one");
        sleep(Duration::from_millis(60));
    }
    assert_eq!(count(&server, "fetch"), asked);
    assert!(!path.exists());
    let aside = path.with_extension("bin.damaged");
    assert_eq!(std::fs::read(aside).unwrap(), b"synthetic");
}

/// What was never uploaded is only here: nobody has a better one.
#[test]
fn a_picture_only_on_this_device_is_left_as_it_is() {
    let server = FakeSyncServer::start(TOKEN);
    server.break_route("commit", Some(500));
    let a = Running::start(&server, patient());
    let path = a.device.attach("asset-one", b"synthetic picture");
    std::fs::write(&path, b"synthetic").unwrap();
    a.device.lib.asset_shown("asset-one");
    sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read(&path).unwrap(), b"synthetic");
}
