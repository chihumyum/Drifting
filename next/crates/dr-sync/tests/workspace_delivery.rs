//! Hosted delivery between local workspaces on a synthetic server.
use dr_model::id::BookId;
use dr_sync::{
    FakeSyncServer, SyncEngine, SyncRuntime, SyncScheduleConfig, attach_workspace_target,
};
use dr_workspace::{Actor, Workspace};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "synthetic-token";

#[test]
fn purge_before_first_upload() {
    let tmp = tempfile::tempdir().unwrap();
    let a = Workspace::open_dir(tmp.path().join("a"), "test").unwrap();
    let b = Workspace::open_dir(tmp.path().join("b"), "test").unwrap();
    let book = a
        .call(
            &Actor::User,
            "project.create",
            json!({"name":"Before sync"}),
        )
        .unwrap()["output"]["id"]
        .clone();
    a.call(&Actor::User, "book.trash", json!({"book":book}))
        .unwrap();
    a.call(&Actor::User, "book.purge", json!({"book":book}))
        .unwrap();
    let purged = a.library().purged_docs(None).unwrap();
    assert!(purged.len() > 1);
    let server = FakeSyncServer::start(TOKEN);
    let mut left = SyncEngine::new(server.base_url(), a.library()).unwrap();
    let mut right = SyncEngine::new(server.base_url(), b.library()).unwrap();
    left.sync_once(a.library(), TOKEN).unwrap();
    let later = a
        .call(
            &Actor::User,
            "project.create",
            json!({"name":"After purge"}),
        )
        .unwrap()["output"]["id"]
        .clone();
    left.sync_once(a.library(), TOKEN).unwrap();
    let report = right.sync_once(b.library(), TOKEN).unwrap();
    // One tombstone for the whole book, of which this device had nothing.
    assert_eq!(report.applied_purges, 1);
    assert_eq!(right.cursor(), left.cursor());
    assert!(b.library().book_purged(book.as_str().unwrap()).unwrap());
    assert!(!right.has_pending_uploads(b.library()).unwrap());
    drop(right);
    b.shutdown().unwrap();
    let b = Workspace::open_dir(tmp.path().join("b"), "test").unwrap();
    let mut right = SyncEngine::new(server.base_url(), b.library()).unwrap();
    right.restore_library(b.library(), TOKEN).unwrap();
    assert_eq!(right.cursor(), left.cursor());
    assert!(b.library().book_purged(book.as_str().unwrap()).unwrap());
    b.call(&Actor::User, "book.get", json!({"book":later}))
        .unwrap();
    for d in purged {
        assert!(matches!(
            b.library()
                .register(&d.doc_id, &d.kind, d.book_id.as_deref()),
            Err(dr_store::StoreError::Purged(_))
        ));
    }
}

#[test]
fn sync_while_book_reserved() {
    let tmp = tempfile::tempdir().unwrap();
    let a = Workspace::open_dir(tmp.path().join("a"), "test").unwrap();
    let b = Workspace::open_dir(tmp.path().join("b"), "test").unwrap();
    let book = a
        .call(
            &Actor::User,
            "project.create",
            json!({"name":"Before sync"}),
        )
        .unwrap()["output"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let server = FakeSyncServer::start(TOKEN);
    let mut left = SyncEngine::new(server.base_url(), a.library()).unwrap();
    let rt = Arc::new(SyncRuntime::start(SyncScheduleConfig::default()));
    let target = attach_workspace_target(&b, &rt);
    let mut right = target.engine(server.base_url()).unwrap();
    left.sync_once(a.library(), TOKEN).unwrap();
    right.sync_once(b.library(), TOKEN).unwrap();
    b.call(&Actor::User, "book.get", json!({"book":book}))
        .unwrap();
    a.call(&Actor::User, "book.trash", json!({"book":book}))
        .unwrap();
    left.sync_once(a.library(), TOKEN).unwrap();
    let doc = format!("book:{book}");
    let start = b.library().head(&doc).unwrap().unwrap().vv;
    let (tx, rx) = std::sync::mpsc::channel();
    let other = b.clone();
    let requests = server.sync_request_count();
    let worker = b.with_book_lease(&BookId::parse(&book).unwrap(), || {
        let worker = std::thread::spawn(move || {
            let res = right.sync_once(other.library(), TOKEN);
            tx.send(res).unwrap();
        });
        // Wait until the receiver has reached the server before checking
        // that it cannot finish the local merge inside the reservation.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while server.sync_request_count() == requests {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(250)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        assert_eq!(b.library().head(&doc).unwrap().unwrap().vv, start);
        worker
    });
    rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    worker.join().unwrap();
    assert_ne!(
        b.library().head(&doc).unwrap().unwrap().vv,
        start,
        "the update must reach the receiver"
    );
}

#[test]
fn sync_after_project_create() {
    let tmp = tempfile::tempdir().unwrap();
    let a = Workspace::open_dir(tmp.path().join("a"), "test").unwrap();
    let book = a
        .call(
            &Actor::User,
            "project.create",
            json!({"name":"Before sync"}),
        )
        .unwrap()["output"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let server = FakeSyncServer::start(TOKEN);
    let mut left = SyncEngine::new(server.base_url(), a.library()).unwrap();
    let docs = a.library().syncable_docs().unwrap();
    let lazy: Vec<_> = docs
        .iter()
        .filter(|d| a.library().head(&d.doc_id).unwrap().is_none())
        .collect();
    let id = &lazy
        .iter()
        .find(|d| d.kind == "body" && d.book_id.as_ref() == Some(&book))
        .unwrap()
        .doc_id;
    left.sync_once(a.library(), TOKEN).unwrap();
    assert!(!left.has_pending_uploads(a.library()).unwrap());
    let b = Workspace::open_dir(tmp.path().join("b"), "test").unwrap();
    let rt = Arc::new(SyncRuntime::start(SyncScheduleConfig::default()));
    let mut right = attach_workspace_target(&b, &rt)
        .engine(server.base_url())
        .unwrap();
    right.sync_once(b.library(), TOKEN).unwrap();
    let session = b.prose_session(id).unwrap();
    assert_eq!(session.reader().view().plain_text(), "\n");
    session.edit(|t| t.insert_text(0, "回传")).unwrap();
    right.sync_once(b.library(), TOKEN).unwrap();
    left.sync_once(a.library(), TOKEN).unwrap();
    assert_eq!(
        a.prose_session(id).unwrap().reader().view().plain_text(),
        "回传\n"
    );
    assert!(!left.has_pending_uploads(a.library()).unwrap());
}

#[test]
fn following_copies_on_remote_update() {
    let tmp = tempfile::tempdir().unwrap();
    let a = Workspace::open_dir(tmp.path().join("a"), "test").unwrap();
    let b = Workspace::open_dir(tmp.path().join("b"), "test").unwrap();
    let mut value: serde_json::Value = serde_json::from_str(include_str!(
        "../../dr-testkit/fixtures/modules/foreshadowing.driftingmodule"
    ))
    .unwrap();
    let id = a
        .call(&Actor::User, "custom_module.create", json!({"value":value}))
        .unwrap()["output"]["id"]
        .clone();
    let server = FakeSyncServer::start(TOKEN);
    let mut left = SyncEngine::new(server.base_url(), a.library()).unwrap();
    let rt = Arc::new(SyncRuntime::start(SyncScheduleConfig::default()));
    let target = attach_workspace_target(&b, &rt);
    let mut right = target.engine(server.base_url()).unwrap();
    left.sync_once(a.library(), TOKEN).unwrap();
    right.sync_once(b.library(), TOKEN).unwrap();
    let book = b
        .call(
            &Actor::User,
            "project.create",
            json!({"name":"With module"}),
        )
        .unwrap()["output"]["id"]
        .clone();
    b.call(
        &Actor::User,
        "entry_template.put",
        json!({"book": book, "template": {
                "id": "tpl-mod", "name": "有模块的", "modules": [
                    {"id": "mod-text", "kind": "prose", "name": "正文"},
                    {"id": "mod-c", "kind": "custom", "name": "自定义", "config": {"module": id}}
                ]
        }}),
    )
    .unwrap();
    let entry = b
        .call(
            &Actor::User,
            "entry.create",
            json!({"book":book,"title":"第一个","template":"tpl-mod"}),
        )
        .unwrap()["output"]["id"]
        .clone();
    let read = || {
        b.call(
            &Actor::User,
            "module.read_custom",
            json!({"book":book,"entry":entry,"module":"mod-c"}),
        )
        .unwrap()["output"]
            .clone()
    };
    assert_eq!(read()["copy"]["follows"], true);
    value["name"] = json!("甲改的");
    a.call(
        &Actor::User,
        "custom_module.update",
        json!({"id":id,"value":value}),
    )
    .unwrap();
    left.sync_once(a.library(), TOKEN).unwrap();
    right.sync_once(b.library(), TOKEN).unwrap();
    let mine = b
        .call(&Actor::User, "custom_module.get", json!({"id":id}))
        .unwrap()["output"]["value"]
        .clone();
    let copy = read();
    assert_eq!(copy["copy"]["follows"], true);
    assert_eq!(mine["name"], "甲改的");
    assert_eq!(copy["value"]["name"], mine["name"]);
}

#[test]
fn an_unknown_registration_without_a_head_still_fails_upload() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(tmp.path(), "test").unwrap();
    ws.library().register("opaque:one", "opaque", None).unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let mut engine = SyncEngine::new(server.base_url(), ws.library()).unwrap();
    assert!(matches!(
        engine.sync_once(ws.library(), TOKEN),
        Err(dr_sync::SyncError::Store(dr_store::StoreError::NotFound(_)))
    ));
    assert!(engine.has_pending_uploads(ws.library()).unwrap());
    assert_eq!(server.stored_object_count(), 0);
}
