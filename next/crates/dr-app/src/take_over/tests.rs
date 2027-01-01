//! Real libraries on disk, synthetic books. The App stops at every step there is, and is
//! killed at moments nobody chose.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

use dr_account::{account_library_rel_path, library_dir};
use dr_testkit::seed::{self, DEFAULT_SEED, Preset, digest_v3, generate_v3};
use dr_workspace::{Actor, Workspace, WorkspaceOptions};
use serde_json::{Value, json};

use super::*;

const VERSION: &str = "0.2.0-test";
const ACCOUNT: &str = "user-lin";

fn open(data: &Path, rel: &str) -> Library {
    Library::open(
        library_dir(data, rel),
        crate::library::options(data, VERSION),
    )
    .unwrap()
}

/// Writes the small synthetic book of `seed` with its files, and returns its id.
fn write_book(library: &Library, seed: u64) -> String {
    let mut made = generate_v3(Preset::Tiny, seed).unwrap();
    seed::with_showcase_files(&mut made.books[0]).unwrap();
    made.write_to(library).unwrap();
    made.write_files_to(library).unwrap();
    made.books[0].book_id().to_string()
}

/// Where the image is beside the library it is written to.
fn write_conversation_with_an_image(library: &Library, book: &str) -> PathBuf {
    let id = dr_model::id::ConversationId::new_v7();
    let genesis = dr_doc::conversation::genesis(&id);
    let doc = library
        .open_doc(
            &format!("conversation:{id}"),
            dr_store::OpenDoc::CreateIfMissing {
                kind: "conversation",
                book_id: Some(book),
                genesis: &move |doc| {
                    doc.import(&genesis).unwrap();
                },
            },
        )
        .unwrap();
    doc.close();
    let image = Path::new(dr_agent::images::DIR)
        .join(id.as_str())
        .join("image.png");
    let path = library.paths().root.join(&image);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"png").unwrap();
    image
}

fn call(library: &Library, name: &str, input: Value) -> Value {
    let ws = Workspace::open(library.clone(), WorkspaceOptions::default()).unwrap();
    let out = ws.call(&Actor::User, name, input).unwrap()["output"].clone();
    ws.close();
    out
}

/// Everything an author has in `library`, by book: its words and structure, and the
/// bytes of its files.
fn books(library: &Library) -> BTreeMap<String, (Value, Vec<Vec<u8>>)> {
    books_of(library)
        .unwrap()
        .into_iter()
        .map(|book| {
            let mut files: Vec<_> = library
                .assets_of_book(&book)
                .unwrap()
                .into_iter()
                .map(|a| std::fs::read(a.path).unwrap())
                .collect();
            files.sort();
            let digest = digest_v3(library, &book).unwrap();
            (book, (digest, files))
        })
        .collect()
}

/// The books of `library` without their ids, to compare a library with another.
fn contents(library: &Library) -> Vec<String> {
    let mut all: Vec<_> = books(library)
        .into_values()
        .map(|b| format!("{b:?}"))
        .collect();
    all.sort();
    all
}

/// A device whose account was deleted just now: the local library had two books of the
/// author's, a template and (`new`) both samples, one written in; the account's had one
/// book, with the same id as one of them.
struct Device {
    data: tempfile::TempDir,
    /// What the author had in the earlier local library, in the account's.
    earlier: Vec<String>,
    account: Vec<String>,
    samples: bool,
}

impl Device {
    fn new() -> Self {
        Self::with(true)
    }

    fn without_samples() -> Self {
        Self::with(false)
    }

    fn with(samples: bool) -> Self {
        let data = tempfile::tempdir().unwrap();
        let mut registry = LibraryRegistry::load_or_init(data.path()).unwrap();
        let local = open(data.path(), "library");
        let shared = write_book(&local, DEFAULT_SEED);
        write_book(&local, DEFAULT_SEED + 1);
        call(
            &local,
            "project_template.save",
            json!({"book": shared, "name": "我的模板"}),
        );
        let mut earlier = books(&local);
        if samples {
            for sample in [
                dr_samples::v3::pride_and_prejudice(&Default::default()).unwrap(),
                dr_samples::v3::a_q(&Default::default()).unwrap(),
            ] {
                dr_samples::v3::write_book(&local, &sample).unwrap();
            }
            let [pride, a_q] = dr_samples::book_ids().try_into().unwrap();
            assert_eq!(dr_samples::untouched(&local).unwrap().len(), 2);
            call(
                &local,
                "book.update",
                json!({"book": a_q, "name": "写过字的示例"}),
            );
            earlier = books(&local);
            earlier.remove(&pride).unwrap();
        }
        let mut earlier: Vec<_> = earlier.into_values().map(|b| format!("{b:?}")).collect();
        earlier.sort();
        local.close().unwrap();

        registry.activate_account(data.path(), ACCOUNT).unwrap();
        let account = open(data.path(), &account_library_rel_path(ACCOUNT));
        assert_eq!(write_book(&account, DEFAULT_SEED), shared);
        call(
            &account,
            "book.update",
            json!({"book": shared, "name": "账号里的那一本"}),
        );
        account
            .local_set(dr_sync::SYNC_STATE_SCOPE, "stream", "the-old-stream", None)
            .unwrap();
        let in_account = contents(&account);
        account.close().unwrap();
        registry.close_account(data.path(), ACCOUNT, false).unwrap();
        Self {
            data,
            earlier,
            account: in_account,
            samples,
        }
    }

    fn data(&self) -> &Path {
        self.data.path()
    }

    fn registry(&self) -> LibraryRegistry {
        LibraryRegistry::load_or_init(self.data()).unwrap()
    }

    /// The local library as the next start opens it.
    fn open(&self) -> Library {
        let ws = crate::library::open_active(self.data(), VERSION).unwrap();
        ws.close();
        let library = ws.library().clone();
        drop(ws);
        library
    }

    fn settle(&self, library: &Library) -> Settled {
        settle(self.data(), library, &AtomicBool::new(false)).unwrap()
    }

    /// The local library has every book of both exactly once, the earlier library
    /// everything it had, and nothing is left to do.
    fn assert_settled(&self, library: &Library) {
        assert_eq!(
            library.paths().root,
            library_dir(self.data(), &account_library_rel_path(ACCOUNT))
        );
        let mut all: Vec<String> = [&self.earlier[..], &self.account[..]].concat();
        all.sort();
        assert_eq!(contents(library), all);
        assert!(self.registry().settling.is_done());
        assert!(
            library
                .local_entries(dr_sync::SYNC_STATE_SCOPE, None)
                .unwrap()
                .is_empty()
        );
        let templates = call(library, "project_template.list", json!({}));
        assert!(templates.to_string().contains("我的模板"));
        let earlier = open(self.data(), "library");
        let untouched = usize::from(self.samples);
        assert_eq!(books(&earlier).len(), self.earlier.len() + untouched);
        earlier.close().unwrap();
    }
}

#[test]
fn the_books_of_the_earlier_local_library_come_into_the_accounts() {
    let device = Device::new();
    let library = device.open();
    // Before anything is settled the account's books are there and can be opened.
    assert_eq!(contents(&library), device.account);
    assert_eq!(device.settle(&library), Settled::default());
    device.assert_settled(&library);
    // Again, and after a restart, nothing more happens.
    assert_eq!(device.settle(&library), Settled::default());
    library.close().unwrap();
    let library = device.open();
    device.settle(&library);
    device.assert_settled(&library);
}

/// IMP-028, X-jny-5: what an import beside the local library leaves to do. The new
/// library has a book of its own; the earlier one's come in under their own ids, but for
/// one the new library has another of.
#[test]
fn the_books_come_into_an_imports_library_under_their_own_ids() {
    let data = tempfile::tempdir().unwrap();
    let mut registry = LibraryRegistry::load_or_init(data.path()).unwrap();
    let earlier = open(data.path(), "library");
    let mine = write_book(&earlier, DEFAULT_SEED);
    let both = write_book(&earlier, DEFAULT_SEED + 1);
    let had = books(&earlier);
    let image = write_conversation_with_an_image(&earlier, &mine);
    earlier.close().unwrap();

    let imported = open(data.path(), "reimport-v5-test");
    assert_eq!(write_book(&imported, DEFAULT_SEED + 1), both);
    imported.close().unwrap();
    registry.entries.insert(
        0,
        dr_account::LibraryEntry {
            id: "reimport-v5-test".into(),
            path: "reimport-v5-test".into(),
            owner: dr_account::LibraryOwner::Local,
            created_at: 1,
        },
    );
    registry.active_id = "reimport-v5-test".into();
    registry.settling.move_in.push(MoveIn {
        path: "library".into(),
        ..MoveIn::default()
    });
    registry.save(data.path()).unwrap();

    let library = open(data.path(), "reimport-v5-test");
    let settled = settle(data.path(), &library, &AtomicBool::new(false)).unwrap();
    assert_eq!(settled, Settled::default());
    let now = books(&library);
    assert_eq!(now.len(), 3);
    assert_eq!(now[&mine], had[&mine]);
    assert_eq!(now[&both], had[&both], "the new library's own");
    assert_eq!(
        std::fs::read(library.paths().root.join(image)).unwrap(),
        b"png"
    );
    let earlier = open(data.path(), "library");
    assert_eq!(books(&earlier), had);
}

/// `libraries.json` says a book was being copied; the App stopped before its first byte,
/// in the middle, or after its last.
#[test]
fn a_book_that_was_on_its_way_is_there_once() {
    let device = Device::without_samples();
    let earlier = open(device.data(), "library");
    let [first, second, ..] = &books_of(&earlier).unwrap()[..] else {
        panic!("two books");
    };
    let library = device.open();
    let total = std::cell::Cell::new(0);
    let whole = BookId::new_v7();
    book_file::copy_book(&earlier, first, &library, &whole, &|p| total.set(p.total)).unwrap();
    let half = BookId::new_v7();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        book_file::copy_book(&earlier, second, &library, &half, &|p| {
            assert!(p.done < p.total / 2, "the App stops here");
        })
    }))
    .unwrap_err();
    earlier.close().unwrap();
    library.close().unwrap();
    let was = device.registry();
    let noted = |book: &str, into: &BookId| {
        LibraryRegistry::update(device.data(), |r| {
            r.settling = was.settling.clone();
            r.settling.move_in[0].doing = Some(Moving {
                book: book.into(),
                into: into.to_string(),
            });
        })
        .unwrap();
    };

    // The half one first, stopped again right after it is looked at.
    noted(second, &half);
    let library = device.open();
    let stop = AtomicBool::new(true);
    settle(device.data(), &library, &stop).unwrap();
    assert!(!device.registry().settling.is_done());
    let account_and_whole = device.account.len() + 1;
    assert_eq!(contents(&library).len(), account_and_whole);
    library.close().unwrap();

    noted(first, &whole);
    let library = device.open();
    device.settle(&library);
    device.assert_settled(&library);
    assert!(books(&library).contains_key(whole.as_str()));

    // Noted, and not a byte of it written.
    library.close().unwrap();
    noted(second, &BookId::new_v7());
    let library = device.open();
    LibraryRegistry::update(device.data(), |r| {
        r.settling.move_in[0].done = books_of(&open(device.data(), "library"))
            .unwrap()
            .into_iter()
            .filter(|b| b != second)
            .collect();
    })
    .unwrap();
    let before = contents(&library).len();
    device.settle(&library);
    assert_eq!(contents(&library).len(), before + 1);
    assert!(device.registry().settling.is_done());
}

/// Not a test of its own: the process
/// [`killed_again_and_again_every_book_is_there_once_in_the_end`] kills.
#[test]
fn settling_in_a_process_of_its_own() {
    let Some(data) = std::env::var_os("DRIFTING_TEST_SETTLE") else {
        return;
    };
    let data = PathBuf::from(data);
    let ws = crate::library::open_active(&data, VERSION).unwrap();
    eprintln!("open");
    settle(&data, ws.library(), &AtomicBool::new(false)).unwrap();
}

#[test]
fn killed_again_and_again_every_book_is_there_once_in_the_end() {
    let device = Device::without_samples();
    let doing = || {
        let settling = device.registry().settling;
        settling
            .move_in
            .into_iter()
            .find_map(|m| m.doing)
            .map(|doing| doing.into)
    };
    let (mut kills, mut halfway) = (0, 0);
    let mut wait = 0;
    while !device.registry().settling.is_done() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "take_over::tests::settling_in_a_process_of_its_own",
                "--nocapture",
            ])
            .env("DRIFTING_TEST_SETTLE", device.data())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(child.stderr.take().unwrap()).lines();
        while said.next().unwrap().unwrap() != "open" {}
        if halfway < 3 {
            // As soon as it is in a book it was not in before: how long that
            // takes is the machine's affair.
            let before = doing();
            while child.try_wait().unwrap().is_none() && doing().is_none_or(|b| before == Some(b)) {
                std::thread::sleep(Duration::from_micros(200));
            }
        } else {
            std::thread::sleep(Duration::from_millis(wait));
            wait += 15;
        }
        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
            kills += 1;
        }
        child.wait().unwrap();
        halfway += usize::from(doing().is_some());
        // Whatever moment it was, the author's books open.
        let library = device.open();
        let there = contents(&library);
        for book in &device.account {
            assert!(there.contains(book), "killed after {wait} ms");
        }
        library.close().unwrap();
    }
    assert!(
        kills > 3 && halfway > 2,
        "{kills} kills, {halfway} in a book"
    );
    let library = device.open();
    device.assert_settled(&library);
}

/// One damaged book keeps nobody else out, stays noted, and comes in once it can.
#[test]
fn a_book_that_cannot_be_copied_stays_noted_and_the_others_come_in() {
    let device = Device::without_samples();
    let file = device.data().join("library").join("library.sqlite");
    let damaged = {
        let earlier = open(device.data(), "library");
        let book = books_of(&earlier).unwrap()[0].clone();
        earlier.close().unwrap();
        book
    };
    let swap = |from: &str, to: &str| {
        let db = rusqlite::Connection::open(&file).unwrap();
        let doc = format!("book:{damaged}");
        let mut bytes: Vec<u8> = db
            .query_row(
                "SELECT bytes FROM loro_snapshot WHERE doc_id = ?1",
                [&doc],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(&bytes[..4], from.as_bytes());
        bytes[..4].copy_from_slice(to.as_bytes());
        let n = db
            .execute(
                "UPDATE loro_snapshot SET bytes = ?2 WHERE doc_id = ?1",
                rusqlite::params![doc, bytes],
            )
            .unwrap();
        assert_eq!(n, 1);
    };
    swap("loro", "orol");
    let library = device.open();
    let settled = device.settle(&library);
    assert_eq!(settled.left, [device.data().join("library")]);
    let all = device.account.len() + device.earlier.len();
    assert_eq!(contents(&library).len(), all - 1);
    let settling = device.registry().settling;
    assert_eq!(settling.move_in.len(), 1);
    assert_eq!(settling.move_in[0].doing, None);
    assert!(!settling.move_in[0].done.contains(&damaged));
    // Tried again, it adds nothing.
    assert_eq!(device.settle(&library).left.len(), 1);
    assert_eq!(contents(&library).len(), all - 1);

    swap("orol", "loro");
    assert_eq!(device.settle(&library), Settled::default());
    device.assert_settled(&library);
}

#[test]
fn an_earlier_library_that_cannot_be_opened_is_left_where_it_is() {
    let device = Device::without_samples();
    let file = device.data().join("library").join("library.sqlite");
    let good = std::fs::read(&file).unwrap();
    std::fs::write(&file, b"this is not a database").unwrap();
    let library = device.open();
    assert_eq!(
        device.settle(&library).left,
        [device.data().join("library")]
    );
    assert_eq!(contents(&library), device.account);
    assert_eq!(std::fs::read(&file).unwrap(), b"this is not a database");
    assert!(!device.registry().settling.is_done());

    std::fs::write(&file, good).unwrap();
    device.settle(&library);
    device.assert_settled(&library);
}

/// Somebody signed in before it was done: the open library is an account's, and nothing
/// is put into it. It goes on once the local library is open again.
#[test]
fn nothing_is_brought_into_an_accounts_library() {
    let device = Device::without_samples();
    let other = "user-zhou";
    let mut registry = device.registry();
    registry.activate_account(device.data(), other).unwrap();
    let accounts = device.open();
    device.settle(&accounts);
    assert!(books(&accounts).is_empty());
    accounts.close().unwrap();
    assert!(!device.registry().settling.is_done());
    // Nor into the local library while an account's is the one registered as open.
    let library = open(device.data(), &account_library_rel_path(ACCOUNT));
    device.settle(&library);
    assert_eq!(contents(&library), device.account);
    library.close().unwrap();

    device.registry().activate_local(device.data()).unwrap();
    let library = device.open();
    device.settle(&library);
    device.assert_settled(&library);
}

/// The author signed up again with the first deletion's books still on their way, and
/// deleted that account too: the books of all three libraries end up in one.
#[test]
fn two_deletions_in_a_row_bring_everything_into_one_library() {
    let device = Device::without_samples();
    let second = "user-lin-again";
    let mut registry = device.registry();
    registry.activate_account(device.data(), second).unwrap();
    let account = open(device.data(), &account_library_rel_path(second));
    write_book(&account, DEFAULT_SEED + 2);
    let mut all = [
        &device.earlier[..],
        &device.account[..],
        &contents(&account)[..],
    ]
    .concat();
    all.sort();
    account.close().unwrap();
    device
        .registry()
        .close_account(device.data(), second, false)
        .unwrap();
    let library = device.open();
    device.settle(&library);
    assert_eq!(
        library.paths().root,
        library_dir(device.data(), &account_library_rel_path(second))
    );
    assert_eq!(contents(&library), all);
    assert!(device.registry().settling.is_done());
}

/// The App over the real supervisor and a service on this machine. The account is deleted
/// on another device while this one is open: its library, still open, is the local one;
/// the books of the earlier one come in; nothing more goes to the service. The author can
/// quit in the middle of it, and it goes on at the next start.
#[gpui::test]
fn an_account_deleted_elsewhere_while_the_app_is_open(cx: &mut gpui::TestAppContext) {
    use dr_account::SessionTokenStore;
    use dr_account::{AccountService, HostedConfig, HostedOrigin, SessionStatus};
    use dr_platform::{Identity, SecretStore};
    use dr_shell::{Services, SettingsFile, ShellInfo};
    use dr_view_account::Service as AccountUi;

    cx.executor().allow_parking();
    let token = "synthetic-deletion-token";
    let server = dr_sync::FakeSyncServer::start(token);
    let origin = HostedOrigin::parse(server.base_url()).unwrap();
    let data = tempfile::tempdir().unwrap();
    let secrets = Arc::new(SecretStore::in_memory());
    SessionTokenStore::new(Arc::clone(&secrets))
        .write(&origin, token)
        .unwrap();
    let service = || {
        let config = HostedConfig::with_origin(origin.clone());
        let scheme = Identity::current().url_scheme;
        Arc::new(AccountService::new(config, data.path(), scheme, Arc::clone(&secrets)).unwrap())
    };
    let earlier = {
        let local = open(data.path(), "library");
        for seed in 1..4 {
            write_book(&local, DEFAULT_SEED + seed);
        }
        let earlier = contents(&local);
        local.close().unwrap();
        earlier
    };
    let account_dir = service().bootstrap().active_library_dir;
    let account = {
        let ws = crate::library::open_active(data.path(), VERSION).unwrap();
        assert_eq!(ws.library().paths().root, account_dir);
        write_book(ws.library(), DEFAULT_SEED);
        let account = contents(ws.library());
        ws.close();
        account
    };

    let start = |cx: &mut gpui::TestAppContext| {
        let ws = crate::library::open_active(data.path(), VERSION).unwrap();
        let shell = ShellInfo {
            app_name: "Drifting Next",
            bundle_id: "cc.drifting.next.dev",
            version: VERSION,
            url_scheme: "drifting-next-dev",
            forced_appearance: None,
        };
        cx.update(|cx| {
            let services = Services {
                library: Some(ws),
                ..Services::default()
            };
            dr_shell::init(shell, services, SettingsFile::in_memory(), cx);
            dr_view_account::init(AccountUi::with_service(service()), cx);
            crate::sync::init(Identity::current(), cx);
            crate::sync::register_final_drain(cx);
        });
    };
    let until = |cx: &mut gpui::TestAppContext, what: &str, done: &dyn Fn(&App) -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            cx.run_until_parked();
            if cx.read(|cx| done(cx)) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "until {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let library = |cx: &App| {
        let services = cx.global::<Services>();
        services.library.as_ref().unwrap().library().clone()
    };
    let settling = || LibraryRegistry::load_or_init(data.path()).unwrap().settling;

    start(cx);
    until(cx, "the account's book is uploaded", &|cx| {
        server.stored_object_count() > 0 && dr_shell::sync::status(cx).pending_count == 0
    });
    server.delete_account();
    // The author goes on writing; the upload is refused.
    let book = cx.read(|cx| books_of(&library(cx)).unwrap()[0].clone());
    cx.update(|cx| {
        let ws = cx.global::<Services>().library.clone().unwrap();
        let change = json!({"book": book, "summary": "注销以后写的"});
        ws.call(&Actor::User, "book.update", change).unwrap();
    });
    let stored = server.stored_object_count();
    // The moment it is known the library is let go of, as by a restore, or quitting.
    let swapped = std::rc::Rc::new(std::cell::RefCell::new(None));
    let left = Arc::new(std::sync::Mutex::new(None));
    cx.update(|cx| {
        let (swapped, left) = (swapped.clone(), Arc::clone(&left));
        let data = data.path().to_path_buf();
        let mut asked = false;
        cx.observe_global::<AccountUi>(move |cx| {
            let gone = cx.global::<AccountUi>().state.status == SessionStatus::SignedOut;
            if !gone || std::mem::replace(&mut asked, gone) {
                return;
            }
            assert!(cx.global::<Job>().running.is_some());
            let (swapped, left, data) = (swapped.clone(), Arc::clone(&left), data.clone());
            let same = move |root: &Path, options| {
                *left.lock().unwrap() = Some(LibraryRegistry::load_or_init(&data)?.settling);
                Library::open(root, options).map_err(|e| e.to_string())
            };
            let done = move |done, _: &mut App| *swapped.borrow_mut() = Some(done);
            dr_shell::library::replace(cx, same, done);
        })
        .detach();
        crate::sync::trigger_manual_retry(cx);
    });
    until(cx, "the library is open again", &|_| {
        swapped.borrow().is_some()
    });
    assert_eq!(swapped.take(), Some(Ok(())));
    let left = left.lock().unwrap().take().unwrap();
    assert!(
        !left.is_done() && left.move_in[0].doing.is_none(),
        "{left:?}"
    );

    // With the library open again it goes on.
    until(cx, "everything is in", &|_| settling().is_done());
    let library = cx.read(library);
    assert_eq!(library.paths().root, account_dir);
    let after = contents(&library);
    for book in &earlier {
        assert!(after.contains(book));
    }
    assert_eq!(after.len(), earlier.len() + account.len());
    assert_eq!(books(&library)[&book].0["meta"]["summary"], "注销以后写的");
    assert!(
        library
            .local_entries(dr_sync::SYNC_STATE_SCOPE, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        server.stored_object_count(),
        stored,
        "nothing more goes there"
    );
    assert!(cx.read(|cx| {
        let told = dr_shell::t(cx, keys::auth::deletion::DONE);
        Notifications::items(cx).iter().any(|n| n.text == told)
    }));
    drop(library);
}
