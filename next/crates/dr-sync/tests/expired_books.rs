//! A device whose clock says a deleted book's 30 days are over asks the
//! account first: another device may have restored the book long ago.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dr_store::{Device, Library};
use dr_sync::{
    FakeSyncServer, SyncRuntime, SyncScheduleConfig, SyncSessionMode, attach_workspace_target,
};
use dr_testkit::seed;
use dr_workspace::{Actor, Workspace, WorkspaceOptions};
use serde_json::{Value, json};

const TOKEN: &str = "synthetic-expired-books-token";
const DAY: i64 = 86_400;

struct Side {
    ws: Workspace,
    runtime: Arc<SyncRuntime>,
}

impl Side {
    fn new(root: &Path, name: &str) -> Self {
        let device =
            Device::open_with_machine_id(root.join(format!("dev-{name}")), Some(name.into()))
                .unwrap();
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let mut options = seed::library_options("0.2.0-test");
        options.device = Some(device);
        let library = Library::open(&dir, options).unwrap();
        Self {
            ws: Workspace::open(library, WorkspaceOptions::default()).unwrap(),
            // Nothing by itself: the test says when.
            runtime: Arc::new(SyncRuntime::start(SyncScheduleConfig {
                periodic_interval: Duration::from_secs(3600),
                edit_debounce: Duration::from_secs(3600),
                max_debounce_wait: Duration::from_secs(3600),
                ..SyncScheduleConfig::default()
            })),
        }
    }

    fn connect(&self, server: &FakeSyncServer) {
        self.runtime.configure(
            Some(attach_workspace_target(&self.ws, &self.runtime)),
            SyncSessionMode::Connected {
                base_url: server.base_url().to_owned(),
                user_id: "synthetic-user".into(),
                access_token: TOKEN.into(),
                library_root: self.ws.library().paths().root.clone(),
            },
        );
        self.runtime.sync_now().unwrap();
    }

    fn disconnect(&self) {
        let root = self.ws.library().paths().root.clone();
        self.runtime.configure(
            Some(attach_workspace_target(&self.ws, &self.runtime)),
            SyncSessionMode::OfflineAccount { library_root: root },
        );
    }

    fn call(&self, name: &str, input: Value) -> Value {
        self.ws.call(&Actor::User, name, input).unwrap()["output"].clone()
    }

    fn row(&self, book: &str) -> Option<Value> {
        self.call("book.shelf", json!({ "trashed": true }))
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == book)
            .cloned()
    }
}

/// A book both sides have in Recently Deleted, and since when.
fn deleted_on_both(a: &Side, b: &Side, server: &FakeSyncServer) -> (String, i64) {
    let book = a.call("project.create", json!({ "name": "误删" }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.connect(server);
    a.call("book.trash", json!({ "book": book }));
    a.runtime.sync_now().unwrap();
    b.connect(server);
    let row = b.row(&book).expect("the book came down");
    assert_eq!(row["trashed"], true);
    (book, row["deleted_at"].as_i64().unwrap())
}

#[test]
fn a_book_restored_elsewhere_outlives_a_device_that_was_away() {
    let server = FakeSyncServer::start(TOKEN);
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (Side::new(root.path(), "a"), Side::new(root.path(), "b"));
    let (book, at) = deleted_on_both(&a, &b, &server);
    b.disconnect();
    a.call("book.restore", json!({ "book": book }));
    a.runtime.sync_now().unwrap();

    // Away from the net, all 30 days seen: it cannot know, so it waits.
    for day in 0..31 {
        let run = b.ws.purge_expired(at + day * DAY).unwrap();
        assert!(run.purged.is_empty(), "day {day}");
    }
    let run = b.ws.purge_expired(at + 31 * DAY).unwrap();
    assert_eq!((run.purged.len(), run.waiting.len()), (0, 1));

    // Back on the net a month later: the restore arrives before anything goes.
    server.set_clock_ahead(Duration::from_secs(31 * 86_400));
    b.runtime.configure(
        Some(attach_workspace_target(&b.ws, &b.runtime)),
        SyncSessionMode::Connected {
            base_url: server.base_url().to_owned(),
            user_id: "synthetic-user".into(),
            access_token: TOKEN.into(),
            library_root: b.ws.library().paths().root.clone(),
        },
    );
    let run = b.ws.purge_expired(at + 31 * DAY).unwrap();
    assert!(run.purged.is_empty());
    assert_eq!(b.row(&book).unwrap()["trashed"], false);
    a.runtime.sync_now().unwrap();
    assert_eq!(a.row(&book).unwrap()["trashed"], false);
}

#[test]
fn an_expired_book_goes_when_the_account_agrees_on_the_time() {
    let server = FakeSyncServer::start(TOKEN);
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (Side::new(root.path(), "a"), Side::new(root.path(), "b"));
    let (book, at) = deleted_on_both(&a, &b, &server);
    for day in 0..31 {
        b.ws.purge_expired(at + day * DAY).unwrap();
    }
    // The service says it is still the first day: this clock is wrong.
    assert!(b.row(&book).is_some());
    let run = b.ws.purge_expired(at + 31 * DAY).unwrap();
    assert_eq!((run.purged.len(), run.waiting.len()), (0, 1));
    // The author paused sync: nothing is asked, nothing goes.
    server.set_clock_ahead(Duration::from_secs(31 * 86_400));
    b.runtime.set_user_paused(true);
    let run = b.ws.purge_expired(at + 31 * DAY).unwrap();
    assert_eq!((run.purged.len(), run.waiting.len()), (0, 1));
    b.runtime.set_user_paused(false);

    let run = b.ws.purge_expired(at + 31 * DAY).unwrap();
    assert_eq!(run.purged.len(), 1);
    assert!(b.row(&book).is_none());
    // The other device hears of it without waiting for another edit here.
    a.runtime.sync_now().unwrap();
    assert!(a.row(&book).is_none());
}
