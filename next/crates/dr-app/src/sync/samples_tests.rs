//! The built-in samples in an account's library: a new account gets them
//! after its first sync, an account that holds or held anything does not,
//! and they are the account's only once somebody did something to them.

use std::collections::BTreeSet;
use std::time::Instant;

use dr_account::HostedOrigin;
use dr_samples::{MARKER_KEY, MARKER_SCOPE, Outcome};
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_sync::{FakeSyncServer, SyncEngine};
use dr_workspace::{Actor, Workspace};
use gpui::TestAppContext;
use serde_json::{Value, json};

use super::*;

const TOKEN: &str = "synthetic-samples-token";
const VERSION: &str = "0.2.0-test";

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// The books stored in `ws`, in Recently Deleted too.
fn books(ws: &Workspace) -> BTreeSet<String> {
    let docs = ws.library().docs(None, Some("book")).unwrap();
    docs.into_iter()
        .map(|d| d.doc_id.strip_prefix("book:").unwrap().to_owned())
        .collect()
}

/// The samples the App put into `ws`, *Pride and Prejudice* first.
fn samples(ws: &Workspace) -> [String; 2] {
    let marker: Value = serde_json::from_str(&marker(ws).unwrap()).unwrap();
    let books = marker["books"].as_array().unwrap();
    [0, 1].map(|i| books[i].as_str().unwrap().to_owned())
}

/// A new device of the account with its samples, before it or any other
/// wrote a word.
fn device_with_samples(dir: &Path, locale: &str, server: &FakeSyncServer) -> Workspace {
    let ws = Workspace::open_dir(dir, VERSION).unwrap();
    sync(&ws, server);
    let choices = dr_samples::v3::MappingChoices::default().named_in(locale);
    let outcome = dr_samples::ensure_built_in_for_account(&ws, &choices);
    assert!(matches!(outcome, Outcome::Created { .. }), "{outcome:?}");
    ws
}

fn marker(ws: &Workspace) -> Option<String> {
    ws.library().local_get(MARKER_SCOPE, MARKER_KEY).unwrap()
}

/// The App signed in to the server's account on a new device, its account's
/// library open.
fn signed_in(server: &FakeSyncServer, data: &Path, cx: &mut TestAppContext) -> Workspace {
    cx.executor().allow_parking();
    let origin = HostedOrigin::parse(server.base_url()).unwrap();
    let secrets = Arc::new(SecretStore::in_memory());
    SessionTokenStore::new(Arc::clone(&secrets))
        .write(&origin, TOKEN)
        .unwrap();
    let platform = Identity::current();
    let config = HostedConfig::with_origin(origin);
    let account = AccountService::new(config, data, platform.url_scheme, secrets).unwrap();
    let account = Arc::new(account);
    let settled = account.bootstrap();
    assert!(settled.is_account_library);
    let ws = Workspace::open_dir(&settled.active_library_dir, VERSION).unwrap();
    let open = ws.clone();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(open),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_account::init(AccountUiService::with_service(account), cx);
        init(platform, cx);
        register_final_drain(cx);
    });
    ws
}

fn until(cx: &mut TestAppContext, what: &str, done: &dyn Fn(&App) -> bool) {
    let start = Instant::now();
    while !cx.read(done) {
        assert!(
            // Two samples are laid out meanwhile, slowly in a debug build.
            start.elapsed() < Duration::from_secs(300),
            "waiting for {what}"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Another device of the account, without the App around it.
fn sync(ws: &Workspace, server: &FakeSyncServer) {
    let mut engine = SyncEngine::new(server.base_url(), ws.library()).unwrap();
    dr_samples::settle_account_samples(ws.library(), Some(ws)).unwrap();
    engine.sync_once(ws.library(), TOKEN).unwrap();
    dr_samples::settle_account_samples(ws.library(), Some(ws)).unwrap();
    // The shelf and the lists read the index.
    ws.library().rebuild_stale_indexes().unwrap();
}

#[gpui::test]
fn a_new_account_gets_the_samples_and_keeps_them_here_until_one_is_touched(
    cx: &mut TestAppContext,
) {
    let server = FakeSyncServer::start(TOKEN);
    let data = tempfile::tempdir().unwrap();
    let ws = signed_in(&server, data.path(), cx);
    assert!(
        books(&ws).is_empty(),
        "nothing before the account was asked"
    );
    until(cx, "the samples", &|_| {
        marker(&ws).is_some_and(|m| m.contains("created"))
    });
    let [pride, a_q] = samples(&ws);
    assert_eq!(books(&ws).len(), 2);
    let settled = |cx: &App| {
        let snap = &cx.global::<Supervisor>().snapshot;
        !snap.health.library_busy && snap.pending_docs + snap.pending_assets == 0
    };

    // Synced again and again, nothing of them goes up.
    for _ in 0..2 {
        let cycles = cx.read(|cx| cx.global::<Supervisor>().snapshot.completed_cycles);
        cx.update(dr_shell::sync::sync_now);
        until(cx, "another cycle", &|cx| {
            cx.global::<Supervisor>().snapshot.completed_cycles > cycles && settled(cx)
        });
    }
    assert_eq!(server.stored_object_count(), 0);
    assert_eq!(server.used_bytes(), 0);

    // The author writes in one: it is a book like any other from then on.
    call(&ws, "book.update", json!({"book": a_q, "name": "我的阿Q"}));
    until(cx, "the upload", &|cx| {
        server.stored_object_count() > 0 && settled(cx)
    });
    let other = tempfile::tempdir().unwrap();
    let other = Workspace::open_dir(other.path(), VERSION).unwrap();
    sync(&other, &server);
    assert_eq!(books(&other), BTreeSet::from([a_q.clone()]));
    let docs = |ws: &Workspace| {
        let docs = ws.library().docs(Some(&a_q), None).unwrap();
        docs.into_iter().map(|d| d.doc_id).collect::<BTreeSet<_>>()
    };
    assert_eq!(docs(&other), docs(&ws), "the whole book");
    assert_eq!(call(&other, "book.shelf", json!({}))[0]["name"], "我的阿Q");

    // Deleting the other one is heard of as well, and it does not come back.
    call(&ws, "book.trash", json!({ "book": pride }));
    call(&ws, "book.purge", json!({ "book": pride }));
    until(cx, "the deletion", &|cx| {
        settled(cx) && ws.library().held_books().unwrap().is_empty()
    });
    assert_eq!(books(&ws), BTreeSet::from([a_q]));
}

/// The account has (`deleted`: had) a book of another device's.
fn no_samples_for_an_account_that_was_used(deleted: bool, cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let other = tempfile::tempdir().unwrap();
    let other = Workspace::open_dir(other.path(), VERSION).unwrap();
    let created = call(&other, "project.create", json!({ "name": "另一台写的" }));
    let book = created["id"].as_str().unwrap().to_owned();
    sync(&other, &server);
    if deleted {
        call(&other, "book.trash", json!({ "book": book }));
        call(&other, "book.purge", json!({ "book": book }));
        sync(&other, &server);
    }

    let data = tempfile::tempdir().unwrap();
    let ws = signed_in(&server, data.path(), cx);
    until(cx, "the first sync", &|cx| {
        cx.global::<Supervisor>().samples_settled.is_some()
    });
    let expected = if deleted { vec![] } else { vec![book] };
    assert_eq!(books(&ws), expected.into_iter().collect());
    assert_eq!(marker(&ws), None);
}

#[gpui::test]
fn an_account_with_a_book_gets_no_samples(cx: &mut TestAppContext) {
    no_samples_for_an_account_that_was_used(false, cx);
}

#[gpui::test]
fn an_account_whose_books_were_deleted_gets_no_samples(cx: &mut TestAppContext) {
    no_samples_for_an_account_that_was_used(true, cx);
}

/// Signed in while the service cannot be reached: nobody knows what the
/// account holds, so nothing is written until somebody does.
#[gpui::test]
fn without_an_answer_there_are_no_samples_yet(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let data = tempfile::tempdir().unwrap();
    server.break_route("changes", Some(503));
    let ws = signed_in(&server, data.path(), cx);
    until(cx, "a failed cycle", &|cx| {
        let snap = &cx.global::<Supervisor>().snapshot;
        snap.health.library_failed_cycles > 0
    });
    assert!(books(&ws).is_empty());
    assert_eq!(marker(&ws), None);

    server.break_route("changes", None);
    cx.update(dr_shell::sync::sync_now);
    until(cx, "the samples", &|_| {
        marker(&ws).is_some_and(|m| m.contains("created"))
    });
}

/// Two devices of a new account both got the samples, in two languages:
/// what one writes in them and deletes of them, the other has, once.
#[gpui::test]
fn two_devices_with_samples_have_one_of_each(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let dir = tempfile::tempdir().unwrap();
    let one = device_with_samples(dir.path(), "de", &server);
    let data = tempfile::tempdir().unwrap();
    let two = signed_in(&server, data.path(), cx);
    until(cx, "the samples", &|_| {
        marker(&two).is_some_and(|m| m.contains("created"))
    });
    sync(&one, &server);
    assert_eq!(server.stored_object_count(), 0);
    assert!(books(&one).is_disjoint(&books(&two)));

    let [pride, a_q] = samples(&one);
    call(
        &one,
        "book.update",
        json!({"book": a_q, "name": "一台改的"}),
    );
    call(&one, "book.trash", json!({ "book": pride }));
    call(&one, "book.purge", json!({ "book": pride }));
    // One of them is on the other's screen, and is not taken from under the
    // author's eyes; of the other the App has something cached.
    let [on_screen, cached] = samples(&two);
    for book in [&on_screen, &cached] {
        call(&two, "book.get", json!({ "book": book }));
    }
    let id = dr_model::id::BookId::parse(&on_screen).unwrap();
    two.set_active_book(Some(id));
    sync(&one, &server);
    cx.update(dr_shell::sync::sync_now);
    until(cx, "the sample the other device wrote in", &|_| {
        books(&two) == BTreeSet::from([a_q.clone(), on_screen.clone()])
    });
    two.set_active_book(None);
    cx.update(dr_shell::sync::sync_now);
    until(cx, "the deletion", &|_| {
        books(&two) == BTreeSet::from([a_q.clone()])
    });
    two.library().rebuild_stale_indexes().unwrap();
    assert_eq!(call(&two, "book.shelf", json!({}))[0]["name"], "一台改的");

    call(
        &two,
        "book.update",
        json!({"book": a_q, "name": "另一台又改的"}),
    );
    until(cx, "the change", &|_| {
        sync(&one, &server);
        call(&one, "book.shelf", json!({}))[0]["name"] == "另一台又改的"
    });
    assert_eq!(books(&one), books(&two));
}

/// Both wrote in the same sample before either heard of the other: both
/// stay, each with what was written in it.
#[test]
fn a_sample_written_in_on_two_devices_at_once_is_kept_twice() {
    let server = FakeSyncServer::start(TOKEN);
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let [one, two] = [("zh-CN", &dirs[0]), ("zh-CN", &dirs[1])]
        .map(|(locale, dir)| device_with_samples(dir.path(), locale, &server));
    for (ws, name) in [(&one, "一台改的"), (&two, "另一台改的")] {
        let [_, a_q] = samples(ws);
        call(ws, "book.update", json!({"book": a_q, "name": name}));
    }
    for ws in [&one, &two, &one] {
        sync(ws, &server);
    }
    for ws in [&one, &two] {
        let shelf = call(ws, "book.shelf", json!({}));
        let names = shelf.as_array().unwrap().iter();
        let names: BTreeSet<_> = names.map(|b| b["name"].as_str().unwrap()).collect();
        assert!(names.contains("一台改的") && names.contains("另一台改的"));
        assert_eq!(names.len(), 3, "and its own untouched one: {names:?}");
    }
    assert!(one.library().quarantined().unwrap().is_empty());
    assert!(two.library().quarantined().unwrap().is_empty());
}
