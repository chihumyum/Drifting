//! Hosted's quota at the door (2026-12-17 作者定, 0.1's
//! `assertHostedQuotaAllows`): while a library syncs with Hosted, an asset
//! the author adds past the quota is turned away, nothing of it kept, and
//! the runtime's refusal callback is told; an asset that fits comes in; what
//! sync brings down to another device is not asked; once the library no
//! longer syncs, nothing is asked.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dr_store::asset::{MAX_COPY_BYTES, SourceImport, Variant};
use dr_store::{Device, Library, LibraryOptions, StoreError};
use dr_sync::{
    FakeSyncServer, SyncRuntime, SyncScheduleConfig, SyncSessionMode, attach_workspace_target,
};
use dr_testkit::seed;
use dr_workspace::{Workspace, WorkspaceOptions};

const TOKEN: &str = "synthetic-quota-gate-token";
const BOOK: &str = "book-quota";

fn fast_schedule() -> SyncScheduleConfig {
    SyncScheduleConfig {
        periodic_interval: Duration::from_millis(180),
        edit_debounce: Duration::from_millis(80),
        max_debounce_wait: Duration::from_millis(260),
        initial_backoff: Duration::from_millis(80),
        max_backoff: Duration::from_millis(320),
        drain_timeout: Duration::from_secs(4),
        ..SyncScheduleConfig::default()
    }
}

fn lib_options(device: &Device) -> LibraryOptions {
    let mut opts = seed::library_options("0.2.0-test");
    opts.device = Some(device.clone());
    opts
}

fn open_ws(path: &Path, device: &Device) -> Workspace {
    fs::create_dir_all(path).expect("create library dir");
    let lib = Library::open(path, lib_options(device)).expect("open library");
    Workspace::open(lib, WorkspaceOptions::default()).expect("open workspace")
}

fn wait_until(timeout: Duration, desc: &str, mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(pred(), "timed out waiting for: {desc}");
}

fn add(lib: &Library, id: &str, source: &Path) -> Result<(), StoreError> {
    lib.import_asset(&SourceImport {
        book_id: BOOK,
        asset_id: id,
        source,
        mime: "image/png",
        ext: "png",
        dimensions: None,
        limit: MAX_COPY_BYTES,
    })
    .map(|_| ())
}

fn connected(server: &FakeSyncServer, root: &Path) -> SyncSessionMode {
    SyncSessionMode::Connected {
        base_url: server.base_url().to_owned(),
        user_id: "u1".into(),
        access_token: TOKEN.into(),
        library_root: root.to_path_buf(),
    }
}

#[test]
fn hosted_quota_turns_away_an_added_asset_but_not_what_sync_brings_down() {
    let server = FakeSyncServer::start(TOKEN);
    server.set_quota_bytes(10_000, 1_000_000);
    server.set_used_bytes_override(Some(9_000));
    let root = tempfile::tempdir().expect("temp root");
    let dir_a = root.path().join("device-a-lib");
    let dir_b = root.path().join("device-b-lib");
    let files = root.path().join("files");
    fs::create_dir_all(&files).expect("files dir");
    let too_big = files.join("too-big.png");
    fs::write(&too_big, vec![7u8; 2_000]).expect("write");
    let fits = files.join("fits.png");
    fs::write(&fits, vec![8u8; 500]).expect("write");
    let large = files.join("large.png");
    fs::write(&large, vec![9u8; 20_000]).expect("write");

    let dev_a =
        Device::open_with_machine_id(root.path().join("dev-a"), Some("synthetic-host-a".into()))
            .expect("dev a");
    let dev_b =
        Device::open_with_machine_id(root.path().join("dev-b"), Some("synthetic-host-b".into()))
            .expect("dev b");
    let ws_a = open_ws(&dir_a, &dev_a);
    let ws_b = open_ws(&dir_b, &dev_b);
    let rt_a = Arc::new(SyncRuntime::start(fast_schedule()));
    let rt_b = Arc::new(SyncRuntime::start(fast_schedule()));
    let refused_a = Arc::new(Mutex::new(Vec::new()));
    let refused_b = Arc::new(Mutex::new(Vec::new()));
    for (rt, seen) in [(&rt_a, &refused_a), (&rt_b, &refused_b)] {
        let seen = Arc::clone(seen);
        rt.set_on_asset_refused(Some(Arc::new(move |used, quota| {
            seen.lock().unwrap().push((used, quota));
        })));
    }

    rt_a.configure(
        Some(attach_workspace_target(&ws_a, &rt_a)),
        connected(&server, &dir_a),
    );
    let lib_a = ws_a.library();

    // Past the quota: Hosted's 9 000 bytes and 2 000 more exceed 10 000.
    let err = add(lib_a, "asset-too-big", &too_big).expect_err("past the quota");
    assert!(
        matches!(
            err,
            StoreError::QuotaExceeded {
                used: 9_000,
                quota: 10_000
            }
        ),
        "{err:?}"
    );
    assert_eq!(*refused_a.lock().unwrap(), vec![(9_000, 10_000)]);
    assert!(
        lib_a
            .asset("asset-too-big", Variant::Source)
            .expect("read")
            .is_none()
    );
    assert!(!lib_a.paths().assets.join("asset-too-big").exists());

    // Within the quota.
    add(lib_a, "asset-fits", &fits).expect("within the quota");

    // Device B: Hosted now near full, its gate would turn the asset away;
    // what sync brings down is on the server already and is not asked.
    wait_until(Duration::from_secs(8), "device A uploads the asset", || {
        lib_a
            .assets_pending_upload()
            .is_ok_and(|pending| pending.is_empty())
    });
    server.set_used_bytes_override(Some(9_900));
    rt_b.configure(
        Some(attach_workspace_target(&ws_b, &rt_b)),
        connected(&server, &dir_b),
    );
    wait_until(
        Duration::from_secs(8),
        "device B brings the asset down",
        || {
            ws_b.library()
                .asset("asset-fits", Variant::Source)
                .is_ok_and(|a| a.is_some())
        },
    );
    assert!(refused_b.lock().unwrap().is_empty());

    // Signed out: the library no longer syncs, nothing is asked.
    rt_a.configure(
        Some(attach_workspace_target(&ws_a, &rt_a)),
        SyncSessionMode::SignedOut,
    );
    add(lib_a, "asset-large", &large).expect("not syncing: not asked");
    assert_eq!(refused_a.lock().unwrap().len(), 1);
}

/// RMS-033: pictures put in one after another within a minute. The first is
/// uploaded when the second comes, so it waits no more, and Hosted's usage
/// was read before it: the second went past the quota and could not upload.
#[test]
fn what_was_just_uploaded_counts_for_the_next_asset() {
    let server = FakeSyncServer::start(TOKEN);
    server.set_quota_bytes(10_000, 1_000_000);
    server.set_used_bytes_override(Some(7_000));
    let root = tempfile::tempdir().expect("temp root");
    let dev = Device::open_with_machine_id(root.path().join("dev"), Some("synthetic-host".into()))
        .expect("dev");
    let picture = root.path().join("picture.png");
    fs::write(&picture, vec![7u8; 2_000]).expect("write");
    let dir = root.path().join("library");
    let ws = open_ws(&dir, &dev);
    let runtime = Arc::new(SyncRuntime::start(fast_schedule()));
    runtime.configure(
        Some(attach_workspace_target(&ws, &runtime)),
        connected(&server, &dir),
    );
    let lib = ws.library();
    let uploaded = || lib.assets_pending_upload().is_ok_and(|a| a.is_empty());

    add(lib, "picture-1", &picture).expect("the first fits");
    wait_until(Duration::from_secs(8), "the first goes up", uploaded);
    server.set_used_bytes_override(Some(9_000));
    let err = add(lib, "picture-2", &picture).expect_err("no room for both");
    assert!(
        matches!(err, StoreError::QuotaExceeded { used: 9_000, .. }),
        "{err:?}"
    );

    // Room made on another device counts at once.
    server.set_used_bytes_override(Some(1_000));
    add(lib, "picture-2", &picture).expect("there is room again");
}

/// Pictures of a project on its way in fit one by one but not together: the
/// second is turned away, and the notice for a single attachment
/// (「正文和结构不受影响」) stays away; the import itself says it.
#[test]
fn the_pictures_of_a_project_on_its_way_in_are_counted_together() {
    let server = FakeSyncServer::start(TOKEN);
    server.set_quota_bytes(10_000, 1_000_000);
    server.set_used_bytes_override(Some(7_000));
    let root = tempfile::tempdir().expect("temp root");
    let dev = Device::open_with_machine_id(root.path().join("dev"), Some("synthetic-host".into()))
        .expect("dev");
    let picture = root.path().join("picture.png");
    fs::write(&picture, vec![7u8; 2_000]).expect("write");
    let dir = root.path().join("library");
    let ws = open_ws(&dir, &dev);
    let runtime = Arc::new(SyncRuntime::start(fast_schedule()));
    let refused = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&refused);
    runtime.set_on_asset_refused(Some(Arc::new(move |used, quota| {
        seen.lock().unwrap().push((used, quota));
    })));
    runtime.configure(
        Some(attach_workspace_target(&ws, &runtime)),
        connected(&server, &dir),
    );

    ws.library().begin_book(BOOK).expect("begin");
    add(ws.library(), "picture-1", &picture).expect("the first fits");
    let err = add(ws.library(), "picture-2", &picture).expect_err("no room for both");
    assert!(
        matches!(
            err,
            StoreError::QuotaExceeded {
                used: 9_000,
                quota: 10_000
            }
        ),
        "{err:?}"
    );
    assert!(refused.lock().unwrap().is_empty());
}
