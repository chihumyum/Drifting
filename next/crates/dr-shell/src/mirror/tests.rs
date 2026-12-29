use super::*;
use crate::{SettingsFile, library, quit};
use dr_model::id::BookId;
use dr_testkit::seed::{DEFAULT_SEED, Preset, generate_v3};
use dr_workspace::{Actor, Workspace};
use gpui::TestAppContext;
use serde_json::json;
use std::{cell::RefCell, fs, path::Path};

struct Fixture {
    _library: tempfile::TempDir,
    _output: tempfile::TempDir,
    root: PathBuf,
    file: PathBuf,
    book: String,
    entry: String,
}

fn setup(cx: &mut TestAppContext) -> Fixture {
    cx.executor().allow_parking();
    let library = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let root = output.path().join("markdown");
    fs::create_dir(&root).unwrap();
    let mut options = dr_workspace::library_options("mirror-lifecycle");
    options.device = Some(dr_store::Device::open(library.path().join("device")).unwrap());
    let ws = Workspace::open(
        dr_store::Library::open(library.path(), options).unwrap(),
        Default::default(),
    )
    .unwrap();
    let seeded = generate_v3(Preset::Tiny, DEFAULT_SEED).unwrap();
    let book = seeded.books[0].book_id().to_string();
    seeded.write_to(ws.library()).unwrap();
    seeded.write_files_to(ws.library()).unwrap();
    let entries = ws
        .call(&Actor::User, "entry.list", json!({"book":book,"all":true}))
        .unwrap();
    let entry = entries["output"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-chapter")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = cx.update(|cx| {
        crate::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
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
        Settings::set_device_memory(
            cx,
            FOLDER_KEY,
            Some(root.to_string_lossy().into_owned().into()),
        );
        init(cx);
        let report = cx
            .global::<State>()
            .running
            .as_ref()
            .unwrap()
            .sync_now()
            .unwrap();
        assert!(report.issues.is_empty(), "{report:?}");
        let ws = cx.global::<Services>().library.as_ref().unwrap();
        let dir = dr_mirror::sync::Pass::new(ws, &Options::new(&root, "test", "test"))
            .folder(&book.parse::<BookId>().unwrap())
            .unwrap()
            .unwrap();
        find_file(&dir, &format!("{entry}/mod-prose")).unwrap()
    });
    Fixture {
        _library: library,
        _output: output,
        root,
        file,
        book,
        entry,
    }
}

fn find_file(dir: &Path, identity: &str) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, identity) {
                return Some(found);
            }
        } else if path.extension().is_some_and(|ext| ext == "md")
            && fs::read_to_string(&path).unwrap().contains(identity)
        {
            return Some(path);
        }
    }
    None
}

fn wait(cx: &mut TestAppContext, done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if done() {
            return;
        }
        assert!(Instant::now() < until, "Markdown lifecycle did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn close(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if let Some(mirror) = cx.global_mut::<State>().running.take() {
            mirror.stop();
        }
        cx.global::<Services>().library.as_ref().unwrap().close();
    });
}

fn block_folder(f: &Fixture) {
    // A disconnected/moved directory cannot be recreated over this path.
    //
    // Windows refuses to rename a folder while anything inside it is open,
    // and the files the first pass just wrote can stay open for a moment
    // after this process closed them (the indexer, the virus scanner): on
    // a hosted Windows x64 runner the rename was refused once with "Access
    // is denied" while three sibling tests moved theirs. The folder going
    // away is this fixture's doing, not what the tests check, so the move
    // waits for that moment to pass.
    let moved = f.root.with_extension("moved");
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        match fs::rename(&f.root, &moved) {
            Ok(()) => break,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("the Markdown folder could not be moved away: {error}"),
        }
    }
    fs::write(&f.root, b"unavailable mount").unwrap();
}

fn late_writer(f: &Fixture, cx: &mut App) -> String {
    let (book, entry) = (f.book.clone(), f.entry.clone());
    let doc = format!("body:{entry}/mod-prose");
    let body = cx
        .global::<Services>()
        .library
        .as_ref()
        .unwrap()
        .call(&Actor::User, "prose.read", json!({"doc":doc}))
        .unwrap();
    let text = format!(
        "{} final accepted words",
        body["output"]["paragraphs"][0]["text"].as_str().unwrap()
    );
    let written = text.clone();
    release::before_release(cx, move |cx| {
        let ws = cx.global::<Services>().library.clone().unwrap();
        let (book, entry, text) = (book.clone(), entry.clone(), written.clone());
        async move {
            ws.call(
                &Actor::User,
                "module.set_prose",
                json!({
                    "book":book, "owner":entry, "module":"mod-prose", "paragraphs":[{"text":text}]
                }),
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        }
        .boxed_local()
    });
    text
}

#[gpui::test]
fn quitting_writes_the_last_accepted_prose_before_later_checkpoints(cx: &mut TestAppContext) {
    let f = setup(cx);
    let done = Rc::new(Cell::new(false));
    let completed = done.clone();
    cx.update(|cx| {
        let expected = late_writer(&f, cx);
        let file = f.file.clone();
        release::after_drain(cx, move |_| {
            assert!(fs::read_to_string(&file).unwrap().contains(&expected));
            async { Ok(()) }.boxed_local()
        });
        quit::before_quit(cx, move |_| completed.set(true));
        quit::request(cx);
    });
    wait(cx, || done.get());
    close(cx);
}

#[gpui::test]
fn replacing_the_library_writes_the_last_accepted_prose(cx: &mut TestAppContext) {
    let f = setup(cx);
    let result = Rc::new(RefCell::new(None));
    let completed = result.clone();
    cx.update(|cx| {
        let expected = late_writer(&f, cx);
        let file = f.file.clone();
        library::replace(
            cx,
            move |root, options| {
                assert!(fs::read_to_string(&file).unwrap().contains(&expected));
                dr_store::Library::open(root, options).map_err(|e| e.to_string())
            },
            move |result, _| *completed.borrow_mut() = Some(result),
        );
    });
    wait(cx, || result.borrow().is_some());
    assert!(
        result.borrow().as_ref().unwrap().is_ok(),
        "{:?}",
        result.borrow()
    );
    close(cx);
}

#[gpui::test]
fn an_unavailable_folder_does_not_block_quit_or_the_hosted_drain(cx: &mut TestAppContext) {
    let f = setup(cx);
    block_folder(&f);
    let hosted = Rc::new(Cell::new(false));
    let drained = hosted.clone();
    let done = Rc::new(Cell::new(false));
    let completed = done.clone();
    cx.update(|cx| {
        let expected = late_writer(&f, cx);
        let doc = format!("body:{}/mod-prose", f.entry);
        release::after_drain(cx, move |cx| {
            let ws = cx.global::<Services>().library.as_ref().unwrap();
            let body = ws
                .call(&Actor::User, "prose.read", json!({"doc":doc}))
                .unwrap();
            assert_eq!(body["output"]["paragraphs"][0]["text"], expected);
            drained.set(true);
            async { Ok(()) }.boxed_local()
        });
        quit::before_quit(cx, move |_| completed.set(true));
        quit::request(cx);
    });
    wait(cx, || done.get());
    assert!(hosted.get());
    cx.update(|cx| {
        assert!(
            Notifications::items(cx)
                .iter()
                .any(|n| n.source == Source::MarkdownFolder)
        )
    });
    close(cx);
}

#[gpui::test]
fn an_unavailable_folder_does_not_block_library_replacement(cx: &mut TestAppContext) {
    let f = setup(cx);
    block_folder(&f);
    let result = Rc::new(RefCell::new(None));
    let completed = result.clone();
    cx.update(|cx| {
        library::replace(
            cx,
            |root, options| dr_store::Library::open(root, options).map_err(|e| e.to_string()),
            move |result, _| *completed.borrow_mut() = Some(result),
        )
    });
    wait(cx, || result.borrow().is_some());
    assert!(
        result.borrow().as_ref().unwrap().is_ok(),
        "{:?}",
        result.borrow()
    );
    close(cx);
}

/// A folder that is away (a disk not plugged in) reads as failed, not as up
/// to date, and goes on by itself once it is back.
#[gpui::test]
fn a_folder_that_comes_back_syncs_again_and_the_row_says_so(cx: &mut TestAppContext) {
    let f = setup(cx);
    cx.update(|cx| {
        if let Some(mirror) = cx.global_mut::<State>().running.take() {
            mirror.stop();
        }
        let state = cx.global_mut::<State>();
        state._pump = None;
        state.last_synced = None;
    });
    let away = f.root.with_extension("away");
    fs::rename(&f.root, &away).unwrap();
    cx.update(start);
    use keys::settings::sync::projection as k;
    settled(cx, |cx| {
        cx.global::<State>()
            .active_issues
            .iter()
            .any(|issue| issue.path == f.root)
    });
    cx.update(|cx| assert_eq!(status(cx), t(cx, k::ERROR).to_string()));
    assert!(!f.root.exists());

    fs::rename(&away, &f.root).unwrap();
    settled(cx, |cx| cx.global::<State>().last_synced.is_some());
    cx.update(|cx| assert!(status(cx).starts_with(&t(cx, k::READY).to_string())));
    close(cx);
}

#[gpui::test]
fn an_unavailable_folder_can_be_disabled(cx: &mut TestAppContext) {
    let f = setup(cx);
    block_folder(&f);
    let done = Rc::new(Cell::new(false));
    let completed = done.clone();
    cx.update(|cx| {
        reconfigure(cx, move |cx| {
            Settings::set_device_memory(cx, OFF_KEY, Some(true.into()));
            completed.set(true);
        })
    });
    wait(cx, || done.get());
    cx.update(|cx| {
        assert!(!is_on(cx));
        assert!(cx.global::<State>().running.is_none());
    });
    close(cx);
}

#[gpui::test]
fn an_unavailable_folder_can_be_replaced(cx: &mut TestAppContext) {
    let f = setup(cx);
    block_folder(&f);
    let next = tempfile::tempdir().unwrap();
    let path = next.path().canonicalize().unwrap();
    cx.update(|cx| set_folder(path.clone(), cx));
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.update(|cx| {
            folder(cx).as_ref() == Some(&path) && cx.global::<State>().pending.is_none()
        }) {
            break;
        }
        assert!(
            Instant::now() < until,
            "unavailable folder prevented changing its location"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.update(|cx| assert!(cx.global::<State>().running.is_some()));
    assert_eq!(fs::read(&f.root).unwrap(), b"unavailable mount");
    close(cx);
}

#[gpui::test]
fn an_unresolved_issue_keeps_one_pinned_notice_until_it_is_resolved(cx: &mut TestAppContext) {
    let f = setup(cx);
    let issue = Issue {
        book: f.book.clone(),
        doc: Some(format!("body:{}/mod-prose", f.entry)),
        title: "Markdown conflict".into(),
        path: f.file.clone(),
        problem: Problem::FieldConflict,
        kept: None,
    };
    cx.update(|cx| {
        tell(Heard::Issues(vec![issue.clone()]), cx);
        let id = Notifications::items(cx)
            .iter()
            .find(|n| n.source == Source::MarkdownFolder)
            .unwrap()
            .id;
        tell(Heard::Issues(vec![issue.clone()]), cx);
        let notices: Vec<_> = Notifications::items(cx)
            .iter()
            .filter(|n| n.source == Source::MarkdownFolder)
            .collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].id, id);
        assert!(notices[0].pinned);
        tell(Heard::Issues(Vec::new()), cx);
        assert!(Notifications::items(cx).iter().all(|n| n.id != id));
    });
    close(cx);
}

#[gpui::test]
fn an_unresolved_notice_returns_after_older_issues_free_capacity(cx: &mut TestAppContext) {
    let f = setup(cx);
    let issues: Vec<_> = (0..51)
        .map(|index| Issue {
            book: f.book.clone(),
            doc: Some(format!("body:{}/mod-prose", f.entry)),
            title: format!("Markdown conflict {index}"),
            path: f.root.join(format!("conflict-{index}.md")),
            problem: Problem::FieldConflict,
            kept: None,
        })
        .collect();
    cx.update(|cx| {
        tell(Heard::Issues(issues.clone()), cx);
        assert_eq!(cx.global::<State>().told.len(), 51);
        assert_eq!(Notifications::items(cx).len(), 50);
        tell(Heard::Issues(vec![issues[50].clone()]), cx);
        let notices = Notifications::items(cx);
        assert_eq!(notices.len(), 1);
        assert!(notices[0].text.contains("Markdown conflict 50"));
        assert!(notices[0].pinned);
    });
    close(cx);
}

#[gpui::test]
fn first_projection_uses_localized_contents_name_and_keeps_it(cx: &mut TestAppContext) {
    let f = setup(cx);
    cx.update(|cx| {
        let book = BookId::parse(&f.book).unwrap();
        let workspace = cx.global::<Services>().library.as_ref().unwrap().clone();
        for (language, expected) in [
            (dr_i18n::Locale::ZhCn, "目录.md"),
            (dr_i18n::Locale::En, "Contents.md"),
        ] {
            let root = tempfile::tempdir().unwrap();
            let mut options = Options::new(root.path(), "contents-test", "contents-test");
            Strings::install(language, cx);
            options.names = projection_names(cx);
            let pass = dr_mirror::sync::Pass::new(&workspace, &options);
            assert!(pass.book(&book).unwrap().issues.is_empty());
            let dir = pass.folder(&book).unwrap().unwrap();
            assert!(dir.join(expected).is_file());
            assert!(!dir.join("内容.md").exists());
            Strings::install(dr_i18n::Locale::Fr, cx);
            options.names = projection_names(cx);
            let pass = dr_mirror::sync::Pass::new(&workspace, &options);
            assert!(pass.book(&book).unwrap().issues.is_empty());
            assert!(dir.join(expected).is_file());
            assert!(!dir.join("Table des matières.md").exists());
        }
    });
    close(cx);
}

fn settled(cx: &mut TestAppContext, done: impl Fn(&App) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.update(|cx| {
            done(cx)
                && cx.global::<State>().pending.is_none()
                && cx.global::<State>().running.is_some()
        }) {
            return;
        }
        assert!(
            Instant::now() < until,
            "the Markdown folder did not restart"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 2026-12-17 (0.1's 「为本项目单独选择」 / 「跟随所有项目」): a project
/// given a folder of its own is written there from then on; the last pass
/// ran where it was, and that copy stays. Following all projects again
/// writes it in the folder for all projects, and nothing is left on the
/// device about its own folder.
#[gpui::test]
fn a_project_gets_a_folder_of_its_own_and_follows_all_projects_again(cx: &mut TestAppContext) {
    let f = setup(cx);
    let own = tempfile::tempdir().unwrap();
    let own_path = own.path().canonicalize().unwrap();
    let identity = format!("{}/mod-prose", f.entry);
    let before = fs::read_to_string(&f.file).unwrap();
    cx.update(|cx| set_project_folder(f.book.clone(), Some(own_path.clone()), cx));
    let book = f.book.clone();
    let chosen = own_path.clone();
    settled(cx, move |cx| {
        project_folder(&book, cx).as_ref() == Some(&chosen)
    });
    cx.update(|cx| {
        let report = cx.global::<State>().running.as_ref().unwrap().sync_now();
        assert!(report.unwrap().issues.is_empty());
    });
    let moved = find_file(&own_path, &identity).expect("written in its own folder");
    assert_eq!(fs::read_to_string(&moved).unwrap(), before);
    assert_eq!(
        fs::read_to_string(&f.file).unwrap(),
        before,
        "the copy stays"
    );

    cx.update(|cx| set_project_folder(f.book.clone(), None, cx));
    let book = f.book.clone();
    settled(cx, move |cx| project_folder(&book, cx).is_none());
    cx.update(|cx| {
        assert!(Settings::device_memory(cx, PROJECT_FOLDERS_KEY).is_none());
        let report = cx.global::<State>().running.as_ref().unwrap().sync_now();
        assert!(report.unwrap().issues.is_empty());
    });
    let back = find_file(&f.root, &identity).expect("written for all projects again");
    assert_eq!(back.canonicalize().unwrap(), f.file.canonicalize().unwrap());
    assert!(moved.is_file(), "its own folder's copy stays too");
    close(cx);
}

struct SettingRow;

impl Render for SettingRow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(setting(window, cx))
    }
}

/// The Settings row for the open project: 「「书名」 · 跟随所有项目」 with
/// 「为本项目单独选择」 and a 「跟随所有项目」 that does nothing to follow;
/// with a folder of its own, that folder under it and 「跟随所有项目」 goes
/// back.
#[gpui::test]
fn the_open_project_has_its_own_location_row(cx: &mut TestAppContext) {
    let f = setup(cx);
    cx.update(|cx| cx.global_mut::<Services>().book = Some(f.book.clone()));
    let (workspace, wcx) = cx.add_window_view(crate::Workspace::new);
    let until = Instant::now() + Duration::from_secs(10);
    while workspace.read_with(wcx, |ws, _| ws.book_id != f.book) {
        wcx.run_until_parked();
        assert!(Instant::now() < until, "the book did not open");
        std::thread::sleep(Duration::from_millis(2));
    }
    // A real settings overlay draws inside this window, while App cannot
    // read it through a WindowHandle. Exercise both hosts.
    wcx.update(|window, cx| {
        assert_eq!(active_project(window, cx).unwrap().0, f.book);
        workspace.update(cx, |ws, _| ws.shelf_open = true);
        assert!(active_project(window, cx).is_none());
        workspace.update(cx, |ws, _| ws.shelf_open = false);
    });
    let (_row, rcx) = cx.add_window_view(|_, _| SettingRow);
    let draw = |rcx: &mut gpui::VisualTestContext| {
        rcx.run_until_parked();
        rcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    };
    draw(rcx);
    assert!(
        rcx.debug_bounds("settings-row-local.markdown_project_location")
            .is_some()
    );
    assert!(
        rcx.debug_bounds("settings-row-local.markdown_project_location-description")
            .is_none(),
        "following all projects: no folder of its own to show"
    );
    let own = tempfile::tempdir().unwrap();
    let own_path = own.path().canonicalize().unwrap();
    rcx.update(|_, cx| set_project_folder(f.book.clone(), Some(own_path.clone()), cx));
    let book = f.book.clone();
    settled(cx, move |cx| project_folder(&book, cx).is_some());
    let (_row, rcx) = cx.add_window_view(|_, _| SettingRow);
    draw(rcx);
    assert!(
        rcx.debug_bounds("settings-row-local.markdown_project_location-description")
            .is_some()
    );
    let reset = rcx
        .debug_bounds("markdown-project-reset")
        .expect("「跟随所有项目」");
    rcx.simulate_click(reset.center(), gpui::Modifiers::default());
    let book = f.book.clone();
    settled(cx, move |cx| project_folder(&book, cx).is_none());
    close(cx);
}

/// ACC-012: the folder another account chose is not written with this
/// one's books until its author says so; taken away, what is in it stays.
#[gpui::test]
fn another_accounts_folder_waits_and_keeps_its_files(cx: &mut TestAppContext) {
    use crate::left_over;
    let f = setup(cx);
    let write = |cx: &mut TestAppContext, text: &str| {
        cx.update(|cx| {
            let ws = cx.global::<Services>().library.clone().unwrap();
            ws.call(
                &Actor::User,
                "module.set_prose",
                json!({
                    "book":f.book, "owner":f.entry, "module":"mod-prose",
                    "paragraphs":[{"text":text}]
                }),
            )
            .unwrap();
        });
    };
    // As an account's library taken up while the question is open.
    let taken = Rc::new(Cell::new(false));
    let up = taken.clone();
    cx.update(|cx| {
        left_over::hold(true, cx);
        library::replace(
            cx,
            |root, options| dr_store::Library::open(root, options).map_err(|e| e.to_string()),
            move |result, _| {
                result.unwrap();
                up.set(true);
            },
        );
    });
    wait(cx, || taken.get());
    let before = fs::read(&f.file).unwrap();
    write(cx, "words of the next account");
    let settings_changed = |cx: &mut TestAppContext| {
        cx.update(|cx| reconfigure(cx, |_| {}));
        cx.run_until_parked();
        cx.read(|cx| cx.global::<State>().running.is_some())
    };
    assert!(!settings_changed(cx));
    assert_eq!(fs::read(&f.file).unwrap(), before);

    // 「继续使用」: it goes on where it was.
    cx.update(|cx| left_over::hold(false, cx));
    // Windows has no swap of two names: the old file goes aside before the
    // new one has its name, and a read in between finds none.
    let file = f.file.clone();
    wait(cx, || {
        fs::read_to_string(&file).is_ok_and(|text| text.contains("words of the next account"))
    });

    // 「全部移除」.
    let there = cx.update(left_over::there);
    assert_eq!(cx.foreground_executor().block_test(there).len(), 1);
    let removed = cx.update(left_over::remove_all);
    assert!(cx.foreground_executor().block_test(removed));
    let there = cx.update(left_over::there);
    assert!(cx.foreground_executor().block_test(there).is_empty());
    cx.read(|cx| {
        assert_eq!(folder(cx), None);
        assert!(cx.global::<State>().running.is_none());
    });
    assert!(f.file.is_file());
    close(cx);
}
