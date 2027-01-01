//! Importing a 0.1 library while signed in (`m10-import.md`, "登录状态下导入"):
//! the import becomes the account's own library, only while the account has
//! nothing in the new format here or on the server, and syncs from there.
//! Everything runs against the loopback `FakeSyncServer` with a synthetic
//! token and the synthetic 0.1 library of dr-import-v1's tests.
#[path = "../../dr-import-v1/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use dr_account::{
    AccountService, HostedConfig, HostedOrigin, LibraryOwner, LibraryRegistry, SessionStatus,
    SessionTokenStore, account_library_id,
};
use dr_i18n::keys;
use dr_import_v1::gate::Accept;
use dr_import_v1::progress::Step;
use dr_import_v1::run::Cancel;
use dr_platform::SecretStore;
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
use dr_sync::{FakeSyncServer, SyncEngine};
use dr_view_import::reimport::{AccountCheck, Destination, Refusal, ResultOfImport};
use dr_view_import::{LegacyImport, State};
use dr_workspace::Workspace as Library;
use gpui::{BorrowAppContext as _, Entity, TestAppContext, VisualTestContext};

const VERSION: &str = "0.2.0-dev";
const TOKEN: &str = "synthetic-account-import-token";
/// `FakeSyncServer`'s signed-in user.
const SUBJECT: &str = "synthetic-sync-user-1";

/// One device signed in to the fake server's account: its data folder, its
/// account service and its open account library.
struct Device {
    data: tempfile::TempDir,
    account: Arc<AccountService>,
    ws: Library,
}

/// The account service of a device whose keychain holds the account's session
/// or holds none.
fn account_service(server: &FakeSyncServer, data: &Path, session: bool) -> Arc<AccountService> {
    let origin = HostedOrigin::parse(server.base_url()).unwrap();
    let secrets = Arc::new(SecretStore::in_memory());
    if session {
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, TOKEN)
            .unwrap();
    }
    let config = HostedConfig::with_origin(origin);
    Arc::new(AccountService::new(config, data, "drifting-next-dev", secrets).unwrap())
}

impl Device {
    fn signed_in(server: &FakeSyncServer) -> Device {
        let data = tempfile::tempdir().unwrap();
        let account = account_service(server, data.path(), true);
        let state = account.bootstrap();
        assert_eq!(state.status, SessionStatus::Connected);
        assert!(state.is_account_library);
        let ws = open(data.path(), &state.active_library_dir);
        Device { data, account, ws }
    }

    fn root(&self) -> PathBuf {
        self.ws.library().paths().root.clone()
    }

    fn check(&self, server: &FakeSyncServer) -> AccountCheck {
        AccountCheck {
            subject: SUBJECT.into(),
            base_url: server.base_url().into(),
            access_token: TOKEN.into(),
        }
    }
}

fn open(data: &Path, dir: &Path) -> Library {
    let mut opts = dr_workspace::library_options(VERSION);
    opts.device = Some(dr_store::Device::open(data).unwrap());
    let lib = dr_store::Library::open(dir, opts).unwrap();
    Library::open(lib, Default::default()).unwrap()
}

fn sync(ws: &Library, server: &FakeSyncServer) {
    let mut engine = SyncEngine::new(server.base_url(), ws.library()).unwrap();
    engine.sync_once(ws.library(), TOKEN).unwrap();
}

/// Every file under `root` with its digest, size and modification time.
fn files(root: &Path) -> BTreeMap<String, (String, u64, SystemTime)> {
    fn visit(root: &Path, path: &Path, out: &mut BTreeMap<String, (String, u64, SystemTime)>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                let meta = std::fs::metadata(&path).unwrap();
                out.insert(
                    path.strip_prefix(root).unwrap().display().to_string(),
                    (
                        common::sha256_bytes(&std::fs::read(&path).unwrap()),
                        meta.len(),
                        meta.modified().unwrap(),
                    ),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}

/// What an import may have left in a data folder: targets, manifests,
/// pending pointers.
fn import_traces(data: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(data)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("reimport-"))
        .collect();
    out.sort();
    out
}

fn registry_bytes(data: &Path) -> Vec<u8> {
    std::fs::read(data.join(dr_account::LIBRARIES_FILE)).unwrap()
}

fn doc_values(ws: &Library) -> BTreeMap<String, serde_json::Value> {
    ws.library()
        .syncable_docs()
        .unwrap()
        .into_iter()
        .map(|d| {
            let value = ws.library().load_copy(&d.doc_id).unwrap().get_deep_value();
            (d.doc_id, serde_json::to_value(value).unwrap())
        })
        .collect()
}

fn prepare(device: &Device, old: &common::Old) -> Destination {
    let picked = dr_import_v1::locate::resolve(&old.root).unwrap();
    Destination::prepare(&device.root(), &picked).unwrap()
}

// The window.

/// The app takes the device's library (no other handle stays open: a swap
/// closes it) and its account service.
fn install(cx: &mut TestAppContext, ws: Library, account: Arc<AccountService>) {
    install_with(cx, ws, |cx| {
        cx.set_global(dr_view_account::Service::with_service(account))
    });
}

fn install_with(cx: &mut TestAppContext, ws: Library, account: impl FnOnce(&mut gpui::App)) {
    cx.executor().allow_parking();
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
                library: Some(ws),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::Strings::install(dr_i18n::Locale::ZhCn, cx);
        account(cx);
        dr_view_shelf::init(cx);
        dr_view_import::init(cx);
    });
}

fn importer(cx: &mut VisualTestContext) -> Entity<LegacyImport> {
    cx.update(|_, cx| dr_view_import::importer(cx).unwrap())
}

fn state(cx: &mut VisualTestContext) -> State {
    importer(cx).read_with(cx, |i, _| i.state().clone())
}

fn settled(cx: &mut VisualTestContext) -> State {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        cx.run_until_parked();
        let now = state(cx);
        if !matches!(
            now,
            State::Running(_) | State::Switching(_) | State::Picking
        ) {
            return now;
        }
        assert!(Instant::now() < until, "timed out: {now:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn configure(cx: &mut VisualTestContext, source: &Path) {
    let i = importer(cx);
    let source = source.to_path_buf();
    cx.update(|w, cx| i.update(cx, |i, cx| i.start(source, w, cx)));
}

fn start(cx: &mut VisualTestContext) {
    let i = importer(cx);
    cx.update(|w, cx| i.update(cx, |i, cx| i.start_configured(w, cx)));
}

fn active(cx: &mut VisualTestContext) -> Library {
    cx.update(|_, cx| cx.global::<Services>().library.clone().unwrap())
}

fn zh(key: dr_i18n::Key) -> String {
    dr_i18n::I18n::new(dr_i18n::Locale::ZhCn, dr_i18n::Platform::Mac)
        .t(key)
        .to_owned()
}

#[gpui::test]
fn signed_in_the_import_becomes_the_accounts_library_and_a_second_device_syncs_it(
    cx: &mut TestAppContext,
) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let first = device.root();
    let data = device.data.path().to_path_buf();
    assert_eq!(
        first,
        data.join("libraries").join(account_library_id(SUBJECT))
    );
    // What the App put there itself, and nobody touched, is nothing: the
    // import is let in and does not bring it along.
    dr_samples::ensure_built_in_for_account(&device.ws, &Default::default());
    assert_eq!(device.ws.library().held_books().unwrap().len(), 2);
    let old = common::build_v3(true);
    let source_before = files(&old.root);
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();

    configure(cx, &old.root);
    assert!(matches!(state(cx), State::Ready(_)), "{:?}", state(cx));
    let target = importer(cx).read_with(cx, |i, _| i.destination().unwrap().target());
    assert_eq!(target.parent(), Some(data.as_path()));
    start(cx);
    let State::Done(done) = settled(cx) else {
        panic!("{:?}", state(cx))
    };
    assert_eq!(done.books[0].status, "imported");
    let books = active(cx).library().docs(None, Some("book")).unwrap();
    assert_eq!(books.len(), 1, "0.1's alone");

    // The account's own library is now the imported one: the entry keeps its
    // id and owner, the empty library it had stays on disk.
    let imported = active(cx);
    assert_eq!(imported.library().paths().root, target);
    let registry = LibraryRegistry::load_or_init(&data).unwrap();
    assert_eq!(registry.active_entry().id, account_library_id(SUBJECT));
    assert_eq!(
        registry.active_entry().owner,
        LibraryOwner::Account {
            subject: SUBJECT.into()
        }
    );
    assert_eq!(registry.active_library_dir(&data), target);
    assert!(
        registry
            .entries
            .iter()
            .all(|e| e.owner != LibraryOwner::Local || e.path == "library"),
        "no local library was added: {registry:?}"
    );
    assert!(first.is_dir());
    // The account state follows, so the sync supervisor connects to it.
    cx.update(|_, cx| {
        let svc = cx.global::<dr_view_account::Service>();
        assert_eq!(svc.state.active_library_dir, target);
        assert!(svc.state.is_account_library);
        assert_eq!(
            dr_view_account::shown_account_state(cx)
                .0
                .active_library_dir,
            target
        );
    });
    // The account is claimed with a first batch; sync uploads the rest.
    let claimed = server.stored_object_count();
    assert!(claimed > 0);
    assert_eq!(
        files(&old.root),
        source_before,
        "the 0.1 library is untouched"
    );

    sync(&imported, &server);
    let uploaded = doc_values(&imported);
    assert!(uploaded.contains_key(&format!("book:{}", common::BOOK)));

    // A second device signs in to the same account and gets every book by
    // syncing; importing there is refused and writes nothing.
    let second = Device::signed_in(&server);
    assert!(second.ws.library().docs(None, None).unwrap().is_empty());
    sync(&second.ws, &server);
    assert_eq!(doc_values(&second.ws), uploaded);
    let records = server.stored_object_count();
    let registry_before = registry_bytes(second.data.path());
    let job = prepare(&second, &old);
    let refused = dr_view_import::reimport::import_for(
        job,
        VERSION,
        Accept::NOTHING,
        Cancel::default(),
        Some(&second.check(&server)),
        &mut |_| {},
    )
    .unwrap();
    assert!(matches!(
        refused,
        ResultOfImport::Refused(Refusal::AccountHasBooks)
    ));
    assert!(import_traces(second.data.path()).is_empty());
    assert_eq!(registry_bytes(second.data.path()), registry_before);
    assert_eq!(server.stored_object_count(), records);
    assert_eq!(files(&old.root), source_before);
}

#[gpui::test]
fn the_dialog_refuses_an_account_that_has_books_here_or_on_the_server(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    // Another device already put a book into the account.
    let elsewhere = Device::signed_in(&server);
    dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap()
    .write_to(elsewhere.ws.library())
    .unwrap();
    sync(&elsewhere.ws, &server);
    let records = server.stored_object_count();
    assert!(records > 0);

    let device = Device::signed_in(&server);
    let data = device.data.path().to_path_buf();
    let original = device.root();
    let registry_before = registry_bytes(&data);
    let old = common::build_v3(true);
    let source_before = files(&old.root);
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();

    // On the server only: asked when the import is about to write.
    configure(cx, &old.root);
    assert!(matches!(state(cx), State::Ready(_)));
    start(cx);
    let State::Failed(failed) = settled(cx) else {
        panic!("{:?}", state(cx))
    };
    assert_eq!(
        failed.message,
        zh(keys::import::v1::refused::ACCOUNT_HAS_BOOKS)
    );
    assert!(
        failed
            .message
            .contains("旧版里还没同步出去的内容不会跟着来")
    );
    assert!(import_traces(&data).is_empty());
    assert_eq!(registry_bytes(&data), registry_before);
    assert_eq!(active(cx).library().paths().root, original);
    assert!(active(cx).library().docs(None, None).unwrap().is_empty());

    // Here too (synced in): refused at once, before the import is even set up.
    let i = importer(cx);
    cx.update(|w, cx| i.update(cx, |i, cx| i.close(w, cx)));
    sync(&active(cx), &server);
    assert!(!active(cx).library().docs(None, None).unwrap().is_empty());
    configure(cx, &old.root);
    let State::Failed(failed) = state(cx) else {
        panic!("{:?}", state(cx))
    };
    assert_eq!(
        failed.message,
        zh(keys::import::v1::refused::ACCOUNT_HAS_BOOKS)
    );
    assert!(import_traces(&data).is_empty());
    assert_eq!(server.stored_object_count(), records);
    assert_eq!(files(&old.root), source_before);
}

#[gpui::test]
fn the_dialog_refuses_when_the_server_cannot_be_asked(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let data = device.data.path().to_path_buf();
    let registry_before = registry_bytes(&data);
    let old = common::build_v3(true);
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();

    let i = importer(cx);
    for (fault, key) in [
        ("offline", keys::settings::hosted::account_errors::GENERIC),
        (
            "expired",
            keys::settings::hosted::account_errors::UNAUTHORIZED,
        ),
        ("503", keys::settings::hosted::account_errors::GENERIC),
    ] {
        match fault {
            "offline" => server.set_offline(true),
            "expired" => server.set_expected_token("synthetic-rotated-token"),
            _ => server.set_forced_status_error(Some(503)),
        }
        configure(cx, &old.root);
        start(cx);
        let State::Failed(failed) = settled(cx) else {
            panic!("{fault}: {:?}", state(cx))
        };
        assert_eq!(failed.message, zh(key), "{fault}");
        assert!(import_traces(&data).is_empty(), "{fault}");
        assert_eq!(registry_bytes(&data), registry_before, "{fault}");
        cx.update(|w, cx| i.update(cx, |i, cx| i.close(w, cx)));
        server.set_offline(false);
        server.set_expected_token(TOKEN);
        server.set_forced_status_error(None);
    }
    assert_eq!(server.stored_object_count(), 0);
    assert!(active(cx).library().docs(None, None).unwrap().is_empty());
}

// The import offering itself (the first bookshelf on a device).

/// A 0.1 data folder holding the account's own 0.1 library (the list reads
/// the registry and the files' times only).
fn v1_folder_of_the_account() -> tempfile::TempDir {
    let base = tempfile::tempdir().unwrap();
    let mine = account_library_id(SUBJECT);
    std::fs::write(
        base.path().join("libraries.json"),
        format!(
            r#"{{"version":1,"active":"{mine}","libraries":{{
                "{mine}":{{"owner":{{"kind":"account","subject":"{SUBJECT}"}}}}}}}}"#
        ),
    )
    .unwrap();
    let databases = base.path().join("libraries").join(&mine).join("databases");
    std::fs::create_dir_all(&databases).unwrap();
    std::fs::write(databases.join("drifting-library.db"), b"").unwrap();
    base
}

fn look_in(cx: &mut TestAppContext, dir: &Path) {
    let dir = dir.to_path_buf();
    cx.update(|cx| {
        let i = dr_view_import::importer(cx).unwrap();
        i.update(cx, |i, _| i.look_in(Some(dir)));
    });
}

fn offered(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| dr_shell::Settings::device_memory(cx, dr_view_import::OFFERED))
        == Some(true.into())
}

fn set_session(cx: &mut VisualTestContext, status: SessionStatus) {
    cx.update(|_, cx| {
        cx.update_global::<dr_view_account::Service, _>(|svc, _| svc.state.status = status);
    });
}

#[gpui::test]
fn signed_in_the_import_offers_itself_once_the_server_says_the_account_has_nothing(
    cx: &mut TestAppContext,
) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let data = device.data.path().to_path_buf();
    let registry_before = registry_bytes(&data);
    let base = v1_folder_of_the_account();
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    look_in(cx, base.path());

    // The server cannot be asked: nothing shows, and the next bookshelf asks
    // again.
    server.set_offline(true);
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Idle));
    assert!(!offered(cx));
    server.set_offline(false);

    // The session is still being checked as the window opens: the offer
    // waits for it, then asks.
    set_session(cx, SessionStatus::Checking);
    let (_second, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Idle));
    set_session(cx, SessionStatus::Connected);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let State::Found(found) = state(cx) else {
        panic!("{:?}", state(cx))
    };
    assert!(found.libraries[0].account, "the account's own 0.1 library");
    assert!(!cx.did_prompt_for_paths());
    assert!(offered(cx));

    // Offering wrote nothing anywhere.
    assert!(import_traces(&data).is_empty());
    assert_eq!(registry_bytes(&data), registry_before);
    assert_eq!(server.stored_object_count(), 0);
    assert!(active(cx).library().docs(None, None).unwrap().is_empty());
}

/// 0.1 is upgraded while signed in: the first sync that comes through has
/// the App write the two samples, just when the import asks whether the
/// account has anything. Half a sample is nothing either.
#[gpui::test]
fn samples_half_written_do_not_stop_the_import(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let base = v1_folder_of_the_account();
    let old = common::build_v3(true);
    // As the App writes one: all of it is stored, and not yet held.
    let sample = dr_samples::v3::a_q(&Default::default()).unwrap();
    let (lib, book) = (device.ws.library(), sample.book_id().as_str());
    let claim = serde_json::json!({ "status": "creating", "recipe": dr_samples::RECIPE,
        "books": dr_samples::book_ids(), "attempts": 1, "token": "this-attempt" });
    let (scope, key) = (dr_samples::MARKER_SCOPE, dr_samples::MARKER_KEY);
    lib.local_set(scope, key, &claim.to_string(), None).unwrap();
    lib.local_set(dr_samples::OWNER_SCOPE, book, "this-attempt", Some(book))
        .unwrap();
    lib.begin_book(book).unwrap();
    dr_samples::v3::write_book(lib, &sample).unwrap();
    assert!(lib.is_unfinished_book(book).unwrap());
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    look_in(cx, base.path());

    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Found(_)), "{:?}", state(cx));
    assert!(offered(cx));

    configure(cx, &old.root);
    assert!(matches!(state(cx), State::Ready(_)), "{:?}", state(cx));
    start(cx);
    let done = settled(cx);
    assert!(matches!(done, State::Done(_)), "{done:?}");
    let books = active(cx).library().docs(None, Some("book")).unwrap();
    assert_eq!(books.len(), 1, "0.1's alone");
    assert_eq!(books[0].doc_id, format!("book:{}", common::BOOK));
}

/// The imported library takes over while the samples are still to be written
/// into the one it replaces: it waits for them, and leaves them there.
#[gpui::test]
fn the_imported_library_waits_for_the_samples_being_written(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let first = device.root();
    let old = common::build_v3(true);
    sync(&device.ws, &server);
    let imported = dr_view_import::reimport::import_for(
        prepare(&device, &old),
        VERSION,
        Accept::NOTHING,
        Cancel::default(),
        Some(&device.check(&server)),
        &mut |_| {},
    )
    .unwrap();
    let ResultOfImport::Imported { job, .. } = imported else {
        panic!("not imported")
    };
    let job = *job;
    let Device { data, account, ws } = device;
    cx.executor().allow_parking();
    install_with(cx, ws, |cx| {
        dr_view_account::init(dr_view_account::Service::with_service(account), cx);
    });
    let (said, taken_over) = std::sync::mpsc::channel();
    cx.update(|cx| {
        assert!(dr_view_account::seed_account_samples(cx));
        let (open, commit) = (job.clone(), job.clone());
        dr_shell::library::replace_with_commit(
            cx,
            move |old, options| open.open_target(old, options),
            move |ws| commit.commit_selection(ws),
            move |result, _| said.send(result).unwrap(),
        );
    });
    let end = Instant::now() + Duration::from_secs(300);
    let result = loop {
        cx.run_until_parked();
        if let Ok(result) = taken_over.try_recv() {
            break result;
        }
        assert!(Instant::now() < end, "the library never took over");
        std::thread::sleep(Duration::from_millis(5));
    };
    result.unwrap();
    let now = cx.update(|cx| cx.global::<Services>().library.clone().unwrap());
    assert_eq!(now.library().paths().root, job.target());
    let books = now.library().docs(None, Some("book")).unwrap();
    assert_eq!(books.len(), 1, "0.1's alone");

    // Both were written, whole, before it was closed.
    let left = open(data.path(), &first);
    assert_eq!(left.library().held_books().unwrap().len(), 2);
    left.close();
}

#[gpui::test]
fn signed_in_the_import_does_not_offer_itself_to_an_account_that_has_books(
    cx: &mut TestAppContext,
) {
    let server = FakeSyncServer::start(TOKEN);
    // Another device already put a book into the account.
    let elsewhere = Device::signed_in(&server);
    dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap()
    .write_to(elsewhere.ws.library())
    .unwrap();
    sync(&elsewhere.ws, &server);
    let records = server.stored_object_count();
    assert!(records > 0);

    let device = Device::signed_in(&server);
    let base = v1_folder_of_the_account();
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    look_in(cx, base.path());

    // On the server only (this device has not synced yet).
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Idle));
    assert!(!offered(cx));

    // Here too, once synced: not even asked.
    sync(&active(cx), &server);
    assert!(!active(cx).library().docs(None, None).unwrap().is_empty());
    server.set_offline(true);
    let (_second, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Idle));
    assert!(!offered(cx));
    assert_eq!(server.stored_object_count(), records);
}

#[test]
fn without_the_accounts_session_nothing_is_asked_and_nothing_is_written() {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let data = device.data.path().to_path_buf();
    let registry_before = registry_bytes(&data);
    let old = common::build_v3(true);
    let source_before = files(&old.root);
    let someone_else = AccountCheck {
        subject: "synthetic-other-user".into(),
        ..device.check(&server)
    };
    for check in [None, Some(&someone_else)] {
        let job = prepare(&device, &old);
        let result = dr_view_import::reimport::import_for(
            job,
            VERSION,
            Accept::NOTHING,
            Cancel::default(),
            check,
            &mut |_| {},
        )
        .unwrap();
        assert!(matches!(
            result,
            ResultOfImport::Refused(Refusal::Unasked { expired: false, .. })
        ));
        // The plain local entry point is the same as no check.
        let job = prepare(&device, &old);
        let result = dr_view_import::reimport::import(
            job,
            VERSION,
            Accept::NOTHING,
            Cancel::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(matches!(result, ResultOfImport::Refused(_)));
        assert!(import_traces(&data).is_empty());
        assert_eq!(registry_bytes(&data), registry_before);
    }
    assert_eq!(server.sync_request_count(), 0, "nothing was asked");
    assert_eq!(files(&old.root), source_before);
}

#[test]
fn an_interrupted_account_import_keeps_the_accounts_library_and_carries_on() {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let data = device.data.path().to_path_buf();
    let original = device.root();
    let registry_before = registry_bytes(&data);
    let old = common::build_v3(true);
    let source_before = files(&old.root);
    let check = device.check(&server);

    // Cancelled before anything is written.
    let job = prepare(&device, &old);
    let cancel = Cancel::default();
    cancel.after_book();
    let result = dr_view_import::reimport::import_for(
        job,
        VERSION,
        Accept::NOTHING,
        cancel,
        Some(&check),
        &mut |_| {},
    )
    .unwrap();
    assert!(matches!(result, ResultOfImport::Cancelled));
    assert!(import_traces(&data).is_empty());

    // Stopped in the middle of the book.
    let job = prepare(&device, &old);
    let target = job.target();
    let cancel = Cancel::default();
    let stop = cancel.clone();
    let result = dr_view_import::reimport::import_for(
        job,
        VERSION,
        Accept::NOTHING,
        cancel,
        Some(&check),
        &mut |p| {
            if p.step == Step::Bodies && p.done == 1 {
                stop.now();
            }
        },
    )
    .unwrap();
    let ResultOfImport::Imported { job, receipt, .. } = result else {
        panic!("expected an interrupted import")
    };
    assert!(!job.completed && receipt.cancelled);
    // The account's library is as it was; the server has nothing.
    assert_eq!(registry_bytes(&data), registry_before);
    assert!(device.ws.library().docs(None, None).unwrap().is_empty());
    assert_eq!(server.stored_object_count(), 0);
    // The account remembers its own unfinished import, the local library
    // does not.
    let pointer = format!("reimport-v5-pending-{}.json", account_library_id(SUBJECT));
    assert!(data.join(&pointer).is_file());
    assert!(!data.join("reimport-v5-pending.json").exists());
    let unfinished = Destination::unfinished(&original).unwrap().unwrap();
    assert_eq!(unfinished.target(), target);
    let local = data.join("library");
    assert!(Destination::unfinished(&local).unwrap().is_none());

    // Carrying on finishes the same target; taking it up makes it the
    // account's library.
    let resumed = prepare(&device, &old);
    assert_eq!(resumed.target(), target);
    let ResultOfImport::Imported { job, receipt, .. } = dr_view_import::reimport::import_for(
        resumed,
        VERSION,
        Accept::NOTHING,
        Cancel::default(),
        Some(&check),
        &mut |_| {},
    )
    .unwrap() else {
        panic!("not carried on")
    };
    assert!(job.completed);
    assert_eq!(receipt.books[0].status, "imported");
    let claimed = server.stored_object_count();
    assert!(claimed > 0, "the account is claimed for it");
    let Device {
        data: dir,
        account,
        ws,
    } = device;
    ws.shutdown().unwrap();
    let opened = job
        .open_target(&original, dr_workspace::library_options(VERSION))
        .unwrap();
    let taken = Library::open(opened, Default::default()).unwrap();
    job.commit_selection(&taken).unwrap();
    assert_eq!(
        LibraryRegistry::load_or_init(dir.path())
            .unwrap()
            .active_library_dir(dir.path()),
        target
    );
    assert_eq!(account.reload_active_library().active_library_dir, target);
    assert!(Destination::unfinished(&target).unwrap().is_none());
    taken.shutdown().unwrap();

    // Signed out: the local library is open and imports go there, as before;
    // the account keeps its library.
    let signed_out = account.sign_out().unwrap();
    assert_eq!(signed_out.active_library_dir, local);
    let local_ws = open(dir.path(), &local);
    assert!(
        local_ws.library().docs(None, None).unwrap().is_empty(),
        "no book came over"
    );
    let picked = dr_import_v1::locate::resolve(&old.root).unwrap();
    let job = Destination::prepare(&local, &picked).unwrap();
    assert_ne!(job.target(), target);
    let ResultOfImport::Imported { job, .. } = dr_view_import::reimport::import(
        job,
        VERSION,
        Accept::NOTHING,
        Cancel::default(),
        &mut |_| {},
    )
    .unwrap() else {
        panic!("local import")
    };
    local_ws.shutdown().unwrap();
    let opened = job
        .open_target(&local, dr_workspace::library_options(VERSION))
        .unwrap();
    let taken = Library::open(opened, Default::default()).unwrap();
    job.commit_selection(&taken).unwrap();
    taken.shutdown().unwrap();
    let registry = LibraryRegistry::load_or_init(dir.path()).unwrap();
    assert_eq!(registry.active_entry().owner, LibraryOwner::Local);
    assert_eq!(registry.active_library_dir(dir.path()), job.target());
    let account_entry = registry
        .entries
        .iter()
        .find(|e| e.id == account_library_id(SUBJECT))
        .unwrap();
    assert_eq!(dir.path().join(&account_entry.path), target);
    assert_eq!(
        server.stored_object_count(),
        claimed,
        "nothing of the local library went to the account"
    );
    assert_eq!(files(&old.root), source_before);
}

fn import_here(
    device: &Device,
    server: &FakeSyncServer,
    old: &common::Old,
    progress: &mut dyn FnMut(&dr_import_v1::progress::Progress),
) -> ResultOfImport {
    dr_view_import::reimport::import_for(
        prepare(device, old),
        VERSION,
        Accept::NOTHING,
        Cancel::default(),
        Some(&device.check(server)),
        progress,
    )
    .unwrap()
}

#[test]
fn of_two_devices_that_import_at_once_one_takes_the_account() {
    let server = FakeSyncServer::start(TOKEN);
    let (slow, quick) = (Device::signed_in(&server), Device::signed_in(&server));
    let old = common::build_v3(true);
    let registry_before = registry_bytes(slow.data.path());

    // Both were told that the account is empty; the quick one is done while
    // the slow one still writes.
    let mut taken = None;
    let refused = import_here(&slow, &server, &old, &mut |p| {
        if p.step == Step::Bodies && taken.is_none() {
            taken = Some(import_here(&quick, &server, &old, &mut |_| {}));
        }
    });
    assert!(matches!(taken, Some(ResultOfImport::Imported { .. })));
    assert!(matches!(
        refused,
        ResultOfImport::Refused(Refusal::AccountHasBooks)
    ));
    // Its library is complete and kept, but not taken up.
    assert_eq!(registry_bytes(slow.data.path()), registry_before);
    let kept = prepare(&slow, &old);
    assert!(kept.completed && kept.target().is_dir());
    let records = server.stored_object_count();
    assert!(matches!(
        import_here(&slow, &server, &old, &mut |_| {}),
        ResultOfImport::Refused(Refusal::AccountHasBooks)
    ));
    assert_eq!(server.stored_object_count(), records);
}

#[test]
fn a_claim_whose_answer_was_lost_is_still_this_devices() {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let old = common::build_v3(true);
    server.lose_replies("commit", 1);
    assert!(matches!(
        import_here(&device, &server, &old, &mut |_| {}),
        ResultOfImport::Refused(Refusal::Unasked { expired: false, .. })
    ));
    let claimed = server.stored_object_count();
    assert!(claimed > 0);
    // Tried again, and once more as if the App had quit before the library
    // was taken up.
    for _ in 0..2 {
        let ResultOfImport::Imported { job, .. } = import_here(&device, &server, &old, &mut |_| {})
        else {
            panic!("the account is this import's")
        };
        assert!(job.completed);
        assert_eq!(server.stored_object_count(), claimed);
    }
}

/// 0.1 names an account's library `account-` + the first 16 bytes of
/// SHA-256(subject) in hex (`src-tauri/src/library_registry.rs`), as this
/// client does; but it finds it by the owner its registry records, which also
/// covers the pre-registry library claimed for an account. So does the list.
#[test]
fn signed_in_the_list_offers_the_accounts_own_01_library_first_then_the_local_ones() {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(SUBJECT.as_bytes());
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(account_library_id(SUBJECT), format!("account-{hex}"));

    let base = tempfile::tempdir().unwrap();
    let mine = account_library_id(SUBJECT);
    let theirs = account_library_id("synthetic-other-user");
    std::fs::write(
        base.path().join("libraries.json"),
        format!(
            r#"{{"version":1,"active":"local","libraries":{{
                "legacy":{{"owner":{{"kind":"local"}}}},
                "local":{{"owner":{{"kind":"local"}}}},
                "{mine}":{{"owner":{{"kind":"account","subject":"{SUBJECT}"}}}},
                "{theirs}":{{"owner":{{"kind":"account","subject":"synthetic-other-user"}}}}}}}}"#
        ),
    )
    .unwrap();
    for root in [
        base.path().to_path_buf(),
        base.path().join("libraries/local"),
        base.path().join("libraries").join(&mine),
        base.path().join("libraries").join(&theirs),
    ] {
        std::fs::create_dir_all(root.join("databases")).unwrap();
        std::fs::write(root.join("databases/drifting-library.db"), b"").unwrap();
    }
    let ids = |found: &[dr_view_import::FoundLibrary]| {
        found
            .iter()
            .map(|l| (l.picked.id.clone().unwrap(), l.account))
            .collect::<Vec<_>>()
    };
    let signed_in = dr_view_import::find_libraries(base.path(), Some(SUBJECT));
    assert_eq!(
        ids(&signed_in),
        [
            (mine.clone(), true),
            ("local".to_owned(), false),
            ("legacy".to_owned(), false)
        ]
    );
    assert_eq!(signed_in[0].picked.left, [theirs.as_str()]);
    let mut accounts = vec![mine.clone(), theirs.clone()];
    accounts.sort();
    assert_eq!(
        signed_in[1].picked.left, accounts,
        "by id, as 0.1 lists them"
    );
    let signed_out = dr_view_import::find_local_libraries(base.path());
    assert_eq!(
        ids(&signed_out),
        [("local".to_owned(), false), ("legacy".to_owned(), false)]
    );

    // The pre-registry library claimed for the account is the account's.
    std::fs::write(
        base.path().join("libraries.json"),
        format!(
            r#"{{"version":1,"active":"legacy","libraries":{{
                "legacy":{{"owner":{{"kind":"account","subject":"{SUBJECT}"}}}},
                "local":{{"owner":{{"kind":"local"}}}}}}}}"#
        ),
    )
    .unwrap();
    let signed_in = dr_view_import::find_libraries(base.path(), Some(SUBJECT));
    assert_eq!(
        ids(&signed_in),
        [("legacy".to_owned(), true), ("local".to_owned(), false)]
    );
    assert_eq!(signed_in[0].picked.root, base.path());

    // IMP-031: nobody can read the registry any more. The libraries are where
    // they were: the account's by the name 0.1 gave its folder, and the one
    // 0.1 opens then.
    std::fs::write(base.path().join("libraries.json"), "{\"version\":1,").unwrap();
    let signed_in = dr_view_import::find_libraries(base.path(), Some(SUBJECT));
    assert_eq!(
        ids(&signed_in),
        [
            (mine.clone(), true),
            ("legacy".to_owned(), false),
            ("local".to_owned(), false)
        ]
    );
    let signed_out = dr_view_import::find_local_libraries(base.path());
    assert_eq!(
        ids(&signed_out),
        [("legacy".to_owned(), false), ("local".to_owned(), false)]
    );
    let picked = dr_import_v1::locate::resolve(base.path()).unwrap();
    assert_eq!(picked.root, base.path());
}

/// SYN-030, IMP-035: while the import runs, the open library syncs what the
/// import put into the account back from the server (without its files), and
/// the author makes a book in it.
#[gpui::test]
fn what_the_open_library_gets_meanwhile_does_not_stop_the_import(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let old = common::build_v3(true);
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    configure(cx, &old.root);
    let target = importer(cx).read_with(cx, |i, _| i.destination().unwrap().target());
    start(cx);
    // Its thread is over; what it says is not heard yet.
    let i = importer(cx);
    let until = Instant::now() + Duration::from_secs(60);
    while i.read_with(cx, |i, _| i.is_running()) {
        assert!(Instant::now() < until, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    let open = active(cx);
    sync(&open, &server);
    assert!(!open.library().docs(None, None).unwrap().is_empty());
    let mut made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    dr_testkit::seed::with_showcase_files(&mut made.books[0]).unwrap();
    made.write_to(open.library()).unwrap();
    made.write_files_to(open.library()).unwrap();
    let mine = made.books[0].book_id().to_string();
    let written = open
        .library()
        .load_copy(&format!("book:{mine}"))
        .unwrap()
        .get_deep_value();
    let files = open.library().assets_of_book(&mine).unwrap().len();
    assert!(files > 0);
    drop(open);

    let State::Done(done) = settled(cx) else {
        panic!("{:?}", state(cx))
    };
    assert_eq!(done.books[0].status, "imported");
    let now = active(cx);
    assert_eq!(now.library().paths().root, target);
    let with_files = |book: &str| {
        let assets = now.library().assets_of_book(book).unwrap();
        assets.into_iter().filter(|a| a.has_file()).count()
    };
    assert!(with_files(common::BOOK) > 0, "0.1's pictures are here");
    assert_eq!(
        now.library()
            .load_copy(&format!("book:{mine}"))
            .unwrap()
            .get_deep_value(),
        written
    );
    assert_eq!(with_files(&mine), files);
    // The server gets it from here.
    sync(&now, &server);
    let second = Device::signed_in(&server);
    sync(&second.ws, &server);
    assert_eq!(doc_values(&second.ws), doc_values(&now));
}

/// IMP-037: signed in to one account, another account's 0.1 library.
#[gpui::test]
fn another_accounts_01_library_is_not_imported_into_this_one(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let device = Device::signed_in(&server);
    let data = device.data.path().to_path_buf();
    let old = common::build_v3(true);
    let base = tempfile::tempdir().unwrap();
    let theirs = account_library_id("synthetic-other-user");
    let root = base.path().join("libraries").join(&theirs);
    std::fs::create_dir_all(root.parent().unwrap()).unwrap();
    std::fs::rename(&old.root, &root).unwrap();
    let registry = |owner: &str| {
        let owner = format!(
            r#"{{"version":1,"active":"{theirs}","libraries":{{
                "{theirs}":{{"owner":{{"kind":"account","subject":"{owner}"}}}}}}}}"#
        );
        std::fs::write(base.path().join("libraries.json"), owner).unwrap();
    };
    let Device {
        data: _data,
        account,
        ws,
    } = device;
    install(cx, ws, account);
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();

    registry("synthetic-other-user");
    configure(cx, &root);
    let State::Failed(failed) = state(cx) else {
        panic!("{:?}", state(cx))
    };
    assert_eq!(failed.message, zh(keys::import::v1::refused::OTHER_ACCOUNT));
    assert!(import_traces(&data).is_empty());

    registry(SUBJECT);
    configure(cx, &root);
    assert!(matches!(state(cx), State::Ready(_)), "{:?}", state(cx));
}

// What does not come along is said (IMP-032, SYN-028, SYN-031, X-jny-8).

/// What the import says in the notification centre: (text, its button).
fn said(cx: &mut VisualTestContext) -> Vec<(String, Option<String>)> {
    cx.update(|_, cx| {
        dr_shell::notifications::Notifications::items(cx)
            .iter()
            .filter(|n| n.source == dr_shell::notifications::Source::Import)
            .map(|n| {
                let button = n.action.as_ref().map(|a| a.label.to_string());
                (n.text.to_string(), button)
            })
            .collect()
    })
}

fn sign_in(account: &Arc<AccountService>, cx: &mut VisualTestContext) {
    let signed_in = account.bootstrap();
    assert!(signed_in.is_account_library);
    cx.update(|_, cx| {
        cx.set_global(dr_view_account::Service::with_service(account.clone()));
        dr_view_account::apply_account_state(signed_in, cx);
    });
}

fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done(cx) {
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
        let now = (
            active(cx).library().paths().root.clone(),
            state(cx),
            said(cx),
        );
        assert!(Instant::now() < until, "timed out: {now:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn quiet(key: dr_i18n::Key) -> (String, Option<String>) {
    (zh(key), None)
}

/// The account's 0.1 books, and nobody signed in.
#[gpui::test]
fn signed_out_an_accounts_01_library_is_said_to_need_signing_in(cx: &mut TestAppContext) {
    use keys::import::v1::notice;
    let server = FakeSyncServer::start(TOKEN);
    let data = tempfile::tempdir().unwrap();
    let account = account_service(&server, data.path(), false);
    let dir = account.bootstrap().active_library_dir;
    let base = v1_folder_of_the_account();
    install(cx, open(data.path(), &dir), account);
    look_in(cx, base.path());
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Idle));
    let button = zh(keys::auth::SIGN_IN);
    assert_eq!(said(cx), [(zh(notice::SIGN_IN), Some(button))]);

    // The bookshelf's entry: that library, and the way to sign in; not the
    // folder panel.
    cx.dispatch_action(dr_view_shelf::ImportLegacyLibrary);
    cx.run_until_parked();
    let State::Found(found) = state(cx) else {
        panic!("{:?}", state(cx))
    };
    assert!(found.sign_in && found.libraries.len() == 1);
    assert!(found.libraries[0].account);
    assert!(!cx.did_prompt_for_paths());
    let i = importer(cx);
    cx.update(|w, cx| i.update(cx, |i, cx| i.close(w, cx)));

    // The same folder chosen by hand.
    configure(cx, base.path());
    let State::Failed(failed) = state(cx) else {
        panic!("{:?}", state(cx))
    };
    assert_eq!(failed.message, zh(keys::import::v1::failed::ACCOUNT_ONLY));
    assert!(failed.sign_in && failed.detail.is_none());
    cx.update(|w, cx| i.update(cx, |i, cx| i.close(w, cx)));

    // Signed in, the import still offers itself.
    let seen = cx.update(|_, cx| dr_shell::Settings::device_memory(cx, dr_view_import::OFFERED));
    assert_eq!(seen, Some(dr_view_import::OFFERED_SIGNED_OUT.into()));
    sign_in(&account_service(&server, data.path(), true), cx);
    until(cx, |cx| matches!(state(cx), State::Found(_)));
    assert!(matches!(state(cx), State::Found(f) if f.libraries[0].account && !f.sign_in));
    assert_eq!(said(cx), [], "over once signed in");
}

/// A computer that never had 0.1, and an account whose books are only in
/// 0.1's cloud.
#[gpui::test]
fn an_empty_account_with_books_in_the_old_cloud_is_told_where_they_are(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let Device {
        data: _data,
        account,
        ws,
    } = Device::signed_in(&server);
    let nothing = tempfile::tempdir().unwrap();
    install(cx, ws, account);
    look_in(cx, nothing.path());
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert_eq!(said(cx), [], "nothing there");

    server.set_old_library_bytes(300);
    for _ in 0..2 {
        let (_view, cx) = cx.add_window_view(Workspace::new);
        cx.run_until_parked();
        assert_eq!(
            said(cx),
            [quiet(keys::import::v1::notice::IN_OLD_CLOUD)],
            "said once"
        );
    }
}

/// The second computer to be upgraded: its 0.1 library cannot go into the
/// account any more.
#[gpui::test]
fn a_01_library_the_account_can_no_longer_take_is_said_once(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let elsewhere = Device::signed_in(&server);
    dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap()
    .write_to(elsewhere.ws.library())
    .unwrap();
    sync(&elsewhere.ws, &server);
    let Device {
        data: _data,
        account,
        ws,
    } = Device::signed_in(&server);
    let base = v1_folder_of_the_account();
    install(cx, ws, account);
    look_in(cx, base.path());
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert_eq!(
        said(cx),
        [quiet(keys::import::v1::notice::LEFT_BEHIND)],
        "the server has books, this device not yet"
    );
    cx.update(|_, cx| dr_shell::notifications::Notifications::clear(cx));
    sync(&active(cx), &server);
    let (_second, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert_eq!(said(cx), [], "once on a device");
}

/// X-imp-7: the window opened over this device's own library while the
/// account's was on its way. The import offers itself once that one is open.
#[gpui::test]
fn the_import_offers_itself_once_the_accounts_library_took_over(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let data = tempfile::tempdir().unwrap();
    let own = account_service(&server, data.path(), false)
        .bootstrap()
        .active_library_dir;
    let ws = open(data.path(), &own);
    let account = account_service(&server, data.path(), true);
    install(cx, ws, account.clone());
    let base = v1_folder_of_the_account();
    look_in(cx, base.path());
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(matches!(state(cx), State::Idle), "{:?}", state(cx));

    sign_in(&account, cx);
    until(cx, |cx| matches!(state(cx), State::Found(_)));
    assert_ne!(active(cx).library().paths().root, own);
    assert!(matches!(state(cx), State::Found(f) if f.libraries[0].account && !f.sign_in));
}

/// Books made before signing in stay in this device's own library.
#[gpui::test]
fn signing_in_says_where_the_books_made_before_it_are(cx: &mut TestAppContext) {
    let server = FakeSyncServer::start(TOKEN);
    let data = tempfile::tempdir().unwrap();
    let signed_out = account_service(&server, data.path(), false);
    let dir = signed_out.bootstrap().active_library_dir;
    drop(signed_out);
    let ws = open(data.path(), &dir);
    dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap()
    .write_to(ws.library())
    .unwrap();
    let account = account_service(&server, data.path(), true);
    install(cx, ws, account.clone());
    let nothing = tempfile::tempdir().unwrap();
    look_in(cx, nothing.path());
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert_eq!(said(cx), []);

    sign_in(&account, cx);
    until(cx, |cx| !said(cx).is_empty());
    assert_ne!(active(cx).library().paths().root, dir);
    assert_eq!(said(cx), [quiet(keys::import::v1::notice::KEPT_LOCAL)]);
}
