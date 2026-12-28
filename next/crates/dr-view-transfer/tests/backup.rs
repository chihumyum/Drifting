//! Backup and restore dialogs in the shell over a real library (GPUI's test
//! platform). The backup is a real `.drifting`; the restore checks it for
//! real, asks the 0.1 question, then hands the checked copy to the shell's
//! replace step (a stand-in here: the shell's library swap is F6's).

mod sheets;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
use dr_store::Library;
use dr_store::backup::{Progress, Step};
use dr_view_transfer::backup::{self, Replace};
use dr_view_transfer::{State, TransferDialog};
use dr_workspace::{Actor, Workspace as Lib, WorkspaceOptions, library_options};
use futures::StreamExt as _;
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

const VERSION: &str = "0.2.0-dev";

fn library() -> (tempfile::TempDir, Lib) {
    let dir = tempfile::tempdir().unwrap();
    // Writing days are kept for a device.
    let mut options = library_options(VERSION);
    options.device = Some(dr_store::Device::open(dir.path().join("device")).unwrap());
    let lib = Library::open(dir.path().join("library"), options).unwrap();
    let ws = Lib::open(lib, WorkspaceOptions::default()).unwrap();
    let book = ws
        .call(&Actor::User, "project.create", json!({"name": "慢钟"}))
        .unwrap()["output"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ws.call(
        &Actor::User,
        "entry.create", json!({"book": book, "parent": dr_testkit::seed::acceptance::novel_root(&ws, &book, "tpl-manuscript"), "template": "tpl-chapter", "title": "一", "bodies": {"mod-prose": "钟停了。"}}),
    )
    .unwrap();
    (dir, ws)
}

fn setup(cx: &mut TestAppContext, lib: Lib) -> (Entity<Workspace>, &mut VisualTestContext) {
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
                library: Some(lib),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_transfer::init(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    wait(cx, |cx| cx.read(|cx| !view.read(cx).book.is_empty()));
    (view, cx)
}

#[track_caller]
fn wait(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn state(d: &Entity<TransferDialog>, cx: &mut VisualTestContext) -> State {
    d.read_with(cx, |d, _| d.state.clone())
}

fn shown(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.read(|cx| view.read(cx).dialog.is_some())
}

fn record_progress(
    d: &Entity<TransferDialog>,
    cx: &mut VisualTestContext,
) -> (Rc<RefCell<Vec<State>>>, gpui::Subscription) {
    let states = Rc::new(RefCell::new(Vec::new()));
    let recorded = states.clone();
    let subscription = cx.cx.update(|cx| {
        cx.observe(d, move |dialog, cx| {
            recorded.borrow_mut().push(dialog.read(cx).state.clone());
        })
    });
    (states, subscription)
}

/// A replace step that only records what it was handed.
fn recording(result: Result<(), String>) -> (Replace, Rc<RefCell<Vec<usize>>>) {
    let seen: Rc<RefCell<Vec<usize>>> = Rc::default();
    let s = seen.clone();
    let replace: Replace = Rc::new(move |staged, _, cx| {
        s.borrow_mut().push(staged.summary().books.len());
        let result = result.clone();
        cx.background_executor().spawn(async move { result })
    });
    (replace, seen)
}

#[gpui::test]
fn a_backup_is_written_then_checked_asked_about_and_handed_over(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("Drifting-2026-11-08.drifting");

    let d = cx
        .cx
        .update(|cx| backup::backup_path(lib.clone(), file.clone(), cx));
    let (backup_states, _backup_subscription) = record_progress(&d, cx);
    assert!(shown(&view, cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let State::Done { text, .. } = state(&d, cx) else {
        panic!("{:?}", state(&d, cx))
    };
    assert!(text.contains("Drifting-2026-11-08.drifting"), "{text}");
    assert!(file.exists());
    assert!(
        backup_states
            .borrow()
            .iter()
            .any(|s| { matches!(s, State::Working { progress: Some(p), .. } if *p > 0.0) }),
        "packing must report actual bytes before the result"
    );
    // Closed from inside the window, as its Close button's click runs.
    cx.update(|_, cx| d.update(cx, |d, cx| d.close(cx)));
    cx.run_until_parked();
    assert!(!shown(&view, cx));

    // Restore: checked, then the question, then the shell's step.
    let (replace, seen) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
    let (inspect_states, _inspect_subscription) = record_progress(&d, cx);
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let State::Confirm { text, .. } = state(&d, cx) else {
        panic!("{:?}", state(&d, cx))
    };
    assert!(text.contains("慢钟"), "the books by name: {text}");
    let kept =
        cx.update(|_, cx| dr_shell::t(cx, dr_i18n::keys::settings::sync::backup::OPEN_SAFETY));
    assert!(text.contains(kept.as_ref()), "where the copy is: {text}");
    assert!(
        inspect_states
            .borrow()
            .iter()
            .any(|s| { matches!(s, State::Working { progress: Some(p), .. } if *p > 0.0) }),
        "extraction must report actual bytes before confirmation"
    );
    cx.cx.update(|cx| d.update(cx, |d, cx| d.confirm(cx)));
    wait(cx, |cx| !shown(&view, cx));
    assert_eq!(*seen.borrow(), vec![1]);
}

/// SAF-041: restored while signed in, the library was back at its newest a
/// few seconds later and nothing had said so.
#[gpui::test]
fn restoring_a_synced_library_says_it_merges_with_the_cloud(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (_view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("b.drifting");
    let d = cx
        .cx
        .update(|cx| backup::backup_path(lib.clone(), file.clone(), cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let merges =
        cx.update(|_, cx| dr_shell::t(cx, dr_i18n::keys::settings::sync::backup::RESTORE_SYNCED));
    for synced in [false, true] {
        if synced {
            use dr_workspace::sync::{STREAM_KEY, SYNC_STATE_SCOPE};
            lib.library()
                .local_set(SYNC_STATE_SCOPE, STREAM_KEY, "\"s\"", None)
                .unwrap();
        }
        let (replace, _) = recording(Ok(()));
        let d = cx
            .cx
            .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
        wait(cx, |cx| matches!(state(&d, cx), State::Confirm { .. }));
        let State::Confirm { text, .. } = state(&d, cx) else {
            unreachable!()
        };
        assert_eq!(text.contains(merges.as_ref()), synced, "{text}");
        cx.cx.update(|cx| d.update(cx, |d, cx| d.close(cx)));
        cx.run_until_parked();
    }
}

/// SAF-023: a chapter whose page on the disk is bad is named, and the rest
/// is in the backup.
#[gpui::test]
fn a_backup_names_the_chapter_it_could_not_read(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let book = lib.call(&Actor::User, "book.list", json!({})).unwrap()["output"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let long: String = (0..6000u64)
        .map(|n| format!("{:x}", n.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
        .collect();
    let parent = dr_testkit::seed::acceptance::novel_root(&lib, &book, "tpl-manuscript");
    lib.call(
        &Actor::User,
        "entry.create",
        json!({"book": book, "parent": parent, "template": "tpl-chapter",
               "title": "坏的一章", "bodies": {"mod-prose": long}}),
    )
    .unwrap();
    lib.before_quit();
    let db = lib.library().paths().db.clone();
    lib.shutdown().unwrap();
    let marker = &long.as_bytes()[long.len() / 2..long.len() / 2 + 24];
    let mut bytes = std::fs::read(&db).unwrap();
    let page = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    let at: Vec<usize> = bytes
        .windows(marker.len())
        .enumerate()
        .filter(|(_, w)| *w == marker)
        .map(|(at, _)| at / page * page)
        .collect();
    assert!(!at.is_empty());
    for start in at {
        bytes[start..start + page].fill(0xFF);
    }
    std::fs::write(&db, bytes).unwrap();

    let lib = Lib::open_dir(db.parent().unwrap(), VERSION).unwrap();
    let (_view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("rest.drifting");
    let d = cx
        .cx
        .update(|cx| backup::backup_path(lib.clone(), file.clone(), cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let State::Done { text, .. } = state(&d, cx) else {
        panic!("{:?}", state(&d, cx))
    };
    let said = cx.update(|_, cx| {
        dr_shell::strings::tf(
            cx,
            dr_i18n::keys::settings::sync::backup::UNREADABLE,
            &[
                ("count", &1 as &dyn std::fmt::Display),
                ("names", &"坏的一章"),
            ],
        )
    });
    assert!(text.contains(said.as_ref()), "{text}");
    assert!(file.exists());
}

#[gpui::test]
fn a_failed_replace_says_so_and_cancel_lets_the_copy_go(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("b.drifting");
    let d = cx
        .cx
        .update(|cx| backup::backup_path(lib.clone(), file.clone(), cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));

    let (replace, _) = recording(Err("the library could not be closed".into()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
    wait(cx, |cx| matches!(state(&d, cx), State::Confirm { .. }));
    cx.cx.update(|cx| d.update(cx, |d, cx| d.confirm(cx)));
    wait(cx, |cx| matches!(state(&d, cx), State::Failed { .. }));
    let State::Failed { reason, text, .. } = state(&d, cx) else {
        unreachable!()
    };
    assert_eq!(
        reason,
        dr_i18n::keys::settings::sync::backup::errors::UNKNOWN
    );
    assert!(text.contains("the library could not be closed"), "{text}");

    // Asked again and cancelled: nothing is handed over.
    let (replace, seen) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file, replace, cx));
    wait(cx, |cx| matches!(state(&d, cx), State::Confirm { .. }));
    cx.cx.update(|cx| d.update(cx, |d, cx| d.close(cx)));
    cx.run_until_parked();
    assert!(!shown(&view, cx));
    assert!(seen.borrow().is_empty());
}

#[gpui::test]
fn a_file_that_is_not_a_backup_is_refused(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (_view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("notes.drifting");
    std::fs::write(&file, "just text").unwrap();
    let (replace, seen) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file, replace, cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let State::Failed { reason, .. } = state(&d, cx) else {
        panic!("{:?}", state(&d, cx))
    };
    assert_eq!(
        reason,
        dr_i18n::keys::settings::sync::backup::errors::INVALID
    );
    assert!(seen.borrow().is_empty());
}

fn transfer_dialog(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<TransferDialog>> {
    cx.read(|cx| {
        view.read(cx)
            .dialog
            .clone()
            .and_then(|d| d.downcast::<TransferDialog>().ok())
    })
}

/// Settings' two rows dispatch the actions: 「导出备份…」 goes through the
/// save panel, 「选择备份…」 through the file panel to the registered replace
/// step (and without one, says it could not replace the library).
#[gpui::test]
fn the_settings_actions_back_up_and_restore(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (view, cx) = setup(cx, lib);
    let file = dir.path().join("Drifting-backup.drifting");
    cx.update(|window, cx| window.dispatch_action(Box::new(dr_shell::actions::BackupLibrary), cx));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection({
        let file = file.clone();
        move |_| Some(file)
    });
    wait(cx, |cx| {
        transfer_dialog(&view, cx).is_some_and(|d| matches!(state(&d, cx), State::Done { .. }))
    });
    assert!(file.exists());
    let d = transfer_dialog(&view, cx).unwrap();
    cx.cx.update(|cx| d.update(cx, |d, cx| d.close(cx)));
    cx.run_until_parked();

    // No replace step registered yet: checked, asked, then it says so.
    let restore = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.dispatch_action(Box::new(dr_shell::actions::RestoreLibrary), cx)
        });
        cx.run_until_parked();
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response({
            let file = file.clone();
            move |_| Some(vec![file])
        });
        wait(cx, |cx| {
            transfer_dialog(&view, cx)
                .is_some_and(|d| matches!(state(&d, cx), State::Confirm { .. }))
        });
        let d = transfer_dialog(&view, cx).unwrap();
        cx.cx.update(|cx| d.update(cx, |d, cx| d.confirm(cx)));
        d
    };
    let d = restore(cx);
    wait(cx, |cx| matches!(state(&d, cx), State::Failed { .. }));
    cx.cx.update(|cx| d.update(cx, |d, cx| d.close(cx)));
    cx.run_until_parked();

    // With the shell's step registered, the checked copy goes to it.
    let (replace, seen) = recording(Ok(()));
    cx.cx.update(|cx| backup::set_replace(cx, replace));
    restore(cx);
    wait(cx, |cx| !shown(&view, cx));
    assert_eq!(*seen.borrow(), vec![1]);
}

/// A restore reports the bytes of its current step, then returns to an
/// indeterminate bar for the atomic replacement. It is never considered
/// finished just because one step reached its byte total.
#[gpui::test]
fn restore_progress_crosses_steps_and_does_not_replace_the_outcome(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (_view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("progress.drifting");
    lib.library()
        .export_backup(&file, &Default::default())
        .unwrap();
    let (tx, rx) = futures::channel::mpsc::unbounded::<Progress>();
    let receiver = RefCell::new(Some(rx));
    let replace: Replace = Rc::new(move |_, mut report, cx| {
        let mut rx = receiver.borrow_mut().take().unwrap();
        cx.background_executor().spawn(async move {
            while let Some(p) = rx.next().await {
                assert!(report(&p), "closing a view must not cancel a restore");
            }
            Err("replace failed".into())
        })
    });
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib, file, replace, cx));
    wait(cx, |cx| matches!(state(&d, cx), State::Confirm { .. }));
    cx.cx.update(|cx| d.update(cx, |d, cx| d.confirm(cx)));

    use dr_i18n::keys::settings::sync::backup as k;
    for (step, done, total, fraction, label) in [
        (Step::SaveCurrent, 1, 4, Some(0.25), k::EXPORTING),
        (Step::SaveCurrent, 4, 4, Some(1.0), k::EXPORTING),
        (Step::CopyAssets, 1, 2, Some(0.5), k::RESTORING),
        (Step::Replace, 0, 0, None, k::RESTORING),
    ] {
        tx.unbounded_send(Progress { step, done, total }).unwrap();
        wait(
            cx,
            |cx| matches!(state(&d, cx), State::Working { progress, .. } if progress == fraction),
        );
        let State::Working { name, .. } = state(&d, cx) else {
            unreachable!()
        };
        let expected = cx.read(|cx| dr_shell::Strings::get(cx).t(label).to_owned());
        assert_eq!(name, expected);
    }
    drop(tx);
    wait(cx, |cx| matches!(state(&d, cx), State::Failed { .. }));
    cx.run_until_parked();
    assert!(matches!(state(&d, cx), State::Failed { text, .. } if text.contains("replace failed")));
}

/// A Drifting 0.1 backup (format version 1) of `database` and one image.
fn v1_backup(out: &std::path::Path, database: &[u8], image: &[u8]) {
    use dr_store::digest::sha256_hex;
    use std::io::Write as _;
    let asset = "assets/01900000-0000-7000-8000-000000000001/a1/source.png";
    let entry = |path: &str, bytes: &[u8]| json!({"path": path, "sha256": sha256_hex(bytes), "sizeBytes": bytes.len()});
    let manifest = json!({
        "format": "drifting-library-backup",
        "formatVersion": 1,
        "appVersion": "0.1.0-alpha.16",
        "createdAtMs": 1_765_000_000_000u64,
        "database": entry("library.sqlite", database),
        "projects": [{"id": "01900000-0000-7000-8000-000000000001", "name": "阿Q正传"}],
        "assets": [entry(asset, image)],
        "missingAssets": 0
    });
    let mut zip = zip::ZipWriter::new(std::fs::File::create(out).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (path, bytes) in [
        ("manifest.json", manifest.to_string().into_bytes()),
        ("library.sqlite", database.to_vec()),
        (asset, image.to_vec()),
    ] {
        zip.start_file(path, options).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
}

/// 2026-12-17 (0.1 的整库备份走 0.1 导入): a 0.1 backup chosen in
/// 「选择备份…」 is checked, extracted beside the library as a 0.1 library
/// the 0.1 import's folder rule takes, and handed to the import; the dialog
/// goes, the library is not replaced and the file is only read. An import
/// that cannot take it says so; without one it is refused as before.
#[gpui::test]
fn a_01_backup_is_handed_to_the_01_import(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("Drifting-2026-11-30.drifting");
    let database = b"SQLite format 3\0 stands in for a 0.1 library";
    let image = b"\x89PNG synthetic";
    v1_backup(&file, database, image);
    let before = std::fs::read(&file).unwrap();

    // Without the import: refused, as before.
    let (replace, seen) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let State::Failed { reason, .. } = state(&d, cx) else {
        panic!("{:?}", state(&d, cx))
    };
    assert_eq!(
        reason,
        dr_i18n::keys::settings::sync::backup::errors::LEGACY
    );
    cx.update(|_, cx| d.update(cx, |d, cx| d.close(cx)));
    cx.run_until_parked();

    // With it: extracted and handed over.
    let handed: Rc<RefCell<Vec<std::path::PathBuf>>> = Rc::default();
    let taking = Rc::new(std::cell::Cell::new(true));
    let (h, t) = (handed.clone(), taking.clone());
    cx.cx.update(|cx| {
        backup::set_import_legacy(
            cx,
            Rc::new(move |folder, _| {
                h.borrow_mut().push(folder);
                t.get()
            }),
        )
    });
    let (replace, seen_again) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
    wait(cx, |_| !handed.borrow().is_empty());
    cx.run_until_parked();
    assert!(!shown(&view, cx), "the import's dialogs take over");
    let folder = handed.borrow()[0].clone();
    let root = lib.library().paths().root.clone();
    assert_eq!(
        folder,
        root.join(backup::LEGACY_DIR).join("Drifting-2026-11-30")
    );
    let picked = dr_import_v1::locate::resolve(&folder).unwrap();
    assert_eq!(std::fs::read(&picked.database).unwrap(), database);
    assert_eq!(
        std::fs::read(
            picked
                .root
                .join("assets/01900000-0000-7000-8000-000000000001/a1/source.png")
        )
        .unwrap(),
        image
    );
    assert!(seen.borrow().is_empty() && seen_again.borrow().is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), before, "only read");
    drop(d);

    // The import cannot take it now: said, and the earlier copy is replaced
    // by this one.
    taking.set(false);
    let (replace, _) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    let State::Failed { reason, .. } = state(&d, cx) else {
        panic!("{:?}", state(&d, cx))
    };
    assert_eq!(
        reason,
        dr_i18n::keys::settings::sync::backup::errors::LEGACY
    );
    assert_eq!(handed.borrow().len(), 2);
}

/// On a phone the question is a card at the window's foot
/// (docs/rust-rewrite/phone.md); a press off it is 「取消」.
#[gpui::test]
fn on_a_phone_the_question_is_a_card_at_the_foot(cx: &mut TestAppContext) {
    use dr_ui::touch;
    use gpui::{Modifiers, point, px, size};
    const W: f32 = 393.0;
    const H: f32 = 852.0;
    let (dir, lib) = library();
    cx.update(|cx| touch::set_phone(true, cx));
    let (view, cx) = setup(cx, lib.clone());
    cx.simulate_resize(size(px(W), px(H)));
    let file = dir.path().join("Drifting-2026-11-08.drifting");
    let d = cx
        .cx
        .update(|cx| backup::backup_path(lib.clone(), file.clone(), cx));
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    cx.update(|_, cx| d.update(cx, |d, cx| d.close(cx)));
    let (replace, seen) = recording(Ok(()));
    let d = cx
        .cx
        .update(|cx| backup::restore_path(lib.clone(), file.clone(), replace, cx));
    wait(cx, |cx| matches!(state(&d, cx), State::Confirm { .. }));
    // It asks all the same, and names no button a phone does not have.
    let State::Confirm { text, .. } = state(&d, cx) else {
        unreachable!()
    };
    let (said, button) = cx.update(|_, cx| {
        use dr_i18n::keys::settings::sync::backup as k;
        (
            text.contains("慢钟") && text.contains("Drifting-2026-11-08.drifting"),
            dr_shell::t(cx, k::OPEN_SAFETY),
        )
    });
    assert!(said, "{text}");
    assert!(!text.contains(button.as_ref()), "{text}");
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let at = |cx: &mut VisualTestContext, s: &'static str| {
        cx.debug_bounds(s).unwrap_or_else(|| panic!("{s} is drawn"))
    };
    let card = at(cx, "transfer-dialog-card");
    assert!(card.left() > px(0.0) && card.right() < px(W), "{card:?}");
    // Right over the foot row, whose room the workspace gives each frame, and
    // clear of the window's head however long the question is.
    let (head, foot) = cx.update(|_, cx| (touch::head(cx), touch::foot(cx)));
    assert!(foot > 0.0);
    assert_eq!(card.bottom(), px(H - foot - 4.0));
    assert!(card.top() > px(head), "{card:?}");
    for button in ["transfer-close", "transfer-confirm"] {
        let button = at(cx, button);
        assert!(button.size.height >= px(44.0));
        assert!(card.contains(&button.center()));
    }
    cx.simulate_click(point(px(W / 2.0), px(100.0)), Modifiers::none());
    wait(cx, |cx| !shown(&view, cx));
    assert!(seen.borrow().is_empty(), "nothing was replaced");
}

/// On a phone 「已保存」 waits until the author has put the backup somewhere,
/// and says no path of ours; a sheet closed without that is a cancel.
#[gpui::test]
fn on_a_phone_a_backup_is_told_of_once_it_was_taken(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    let (view, cx) = setup(cx, lib.clone());
    let folder = dir.path().join("passing");
    let phone = cx.update(|_, cx| sheets::Phone::new(&folder, cx));
    let name = backup::backup_filename(chrono::Local::now());
    let back_up = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.dispatch_action(Box::new(dr_shell::actions::BackupLibrary), cx)
        });
        wait(cx, |_| phone.shown.borrow().is_some());
        let d = transfer_dialog(&view, cx).unwrap();
        assert!(d.read_with(cx, |d, _| d.is_working()), "not saved yet");
        d
    };

    back_up(cx);
    phone.answer(false);
    wait(cx, |cx| !shown(&view, cx));
    assert_eq!(sheets::passing(&folder), 0);

    let d = back_up(cx);
    let handed = phone.shown.borrow().as_ref().unwrap().0.clone();
    assert_eq!(handed.file_name().unwrap(), name.as_str());
    // It is whole: the restore would take it.
    let check = tempfile::tempdir().unwrap();
    let staged = dr_store::backup::stage(check.path(), &handed, VERSION).unwrap();
    assert_eq!(staged.summary().books.len(), 1);
    phone.answer(true);
    wait(cx, |cx| matches!(state(&d, cx), State::Done { .. }));
    let State::Done { text, .. } = state(&d, cx) else {
        unreachable!()
    };
    assert!(text.contains(&name), "{text}");
    assert!(!text.contains(folder.to_str().unwrap()), "{text}");
    assert_eq!(sheets::passing(&folder), 0);
}

/// X-saf-1, X-jny-9: a backup that names no book (the copy an earlier version
/// saved before a restore) is asked about by the names the books have here,
/// never by an id, and it says when there are more than it lists.
#[gpui::test]
fn the_question_names_the_books_and_says_when_there_are_more(cx: &mut TestAppContext) {
    let (dir, lib) = library();
    for n in 2..=6 {
        lib.call(
            &Actor::User,
            "project.create",
            json!({"name": format!("第{n}本")}),
        )
        .unwrap();
    }
    let gone = lib
        .call(&Actor::User, "project.create", json!({"name": "不在了"}))
        .unwrap()["output"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let nameless = dir.path().join("pre-restore.drifting");
    lib.library()
        .export_backup(&nameless, &Default::default())
        .unwrap();
    let (_view, cx) = setup(cx, lib.clone());
    let (replace, _) = recording(Ok(()));
    let ask = |cx: &mut VisualTestContext, replace: Replace| {
        let (lib, file) = (lib.clone(), nameless.clone());
        let d = cx
            .cx
            .update(|cx| backup::restore_path(lib, file, replace, cx));
        wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
        let State::Confirm { text, .. } = state(&d, cx) else {
            panic!("{:?}", state(&d, cx))
        };
        cx.cx.update(|cx| d.update(cx, |d, cx| d.close(cx)));
        cx.run_until_parked();
        text
    };
    let text = ask(cx, replace.clone());
    let books = lib.call(&Actor::User, "book.list", json!({})).unwrap()["output"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(books.len(), 7);
    let named = books
        .iter()
        .filter(|b| text.contains(b["name"].as_str().unwrap()))
        .count();
    assert_eq!(named, 5, "{text}");
    assert!(
        books
            .iter()
            .all(|b| !text.contains(b["id"].as_str().unwrap())),
        "{text}"
    );
    assert!(text.contains("……"), "there are two more: {text}");

    // One that is here no longer has no name to be found.
    lib.call(&Actor::User, "book.trash", json!({"book": gone}))
        .unwrap();
    for b in &books {
        if b["id"] != json!(gone) {
            lib.call(&Actor::User, "book.trash", json!({"book": b["id"]}))
                .unwrap();
        }
        lib.call(&Actor::User, "book.purge", json!({"book": b["id"]}))
            .unwrap();
    }
    let text = ask(cx, replace);
    let untitled = cx.update(|_, cx| dr_shell::t(cx, dr_i18n::keys::common::UNTITLED));
    assert!(text.contains(untitled.as_ref()), "{text}");
    assert!(!text.contains(books[0]["id"].as_str().unwrap()), "{text}");
}

/// X-saf-2: the words of the last minute are counted but not stored yet; a
/// backup, or a book's file, was made without them.
#[gpui::test]
fn todays_words_are_in_the_file(cx: &mut TestAppContext) {
    use dr_workspace::commands::stats::stored_writing_days;
    let (dir, lib) = library();
    let (_view, cx) = setup(cx, lib.clone());
    cx.cx
        .update(|cx| dr_view_stats::init(Some(lib.clone()), cx));
    let book = lib.call(&Actor::User, "book.list", json!({})).unwrap()["output"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let chapter = lib
        .call(
            &Actor::User,
            "entry.list",
            json!({"book": book, "all": true}),
        )
        .unwrap()["output"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["title"] == "一")
        .unwrap()["id"]
        .clone();
    let words = |lib: &Lib| -> u64 {
        stored_writing_days(lib, &book)
            .unwrap()
            .iter()
            .map(|(_, n)| n)
            .sum()
    };
    let write = |text: &str| {
        lib.call(
            &Actor::User,
            "module.set_prose",
            json!({"book": book, "owner": chapter, "module": "mod-prose", "paragraphs": [{"text": text}]}),
        )
        .unwrap();
    };
    // The shell follows the open book; a chapter's words count once its
    // writing paused.
    let counted = |cx: &mut VisualTestContext, more_than: i64| {
        wait(cx, |cx| {
            cx.read(|cx| dr_view_stats::today_live(&book, cx))
                .is_some_and(|n| n > more_than)
        });
    };
    cx.cx.update(|cx| dr_view_stats::track_book(&book, cx));
    counted(cx, -1);
    write("钟停了。潮水退了。");
    counted(cx, 0);
    assert_eq!(words(&lib), 0, "not stored yet");
    let file = dir.path().join("b.drifting");
    let d = cx
        .cx
        .update(|cx| backup::backup_path(lib.clone(), file, cx));
    let first = words(&lib);
    assert!(first > 0);
    wait(cx, |cx| !d.read_with(cx, |d, _| d.is_working()));
    cx.cx.update(|cx| d.update(cx, |d, cx| d.close(cx)));

    write("钟停了。潮水退了。灯塔又亮了。");
    counted(cx, first as i64);
    let file = dir.path().join("b.driftingproject");
    cx.cx.update(|cx| {
        dr_view_transfer::book::export_path(lib.clone(), book.clone(), file.clone(), cx)
    });
    assert!(words(&lib) > first);
    wait(cx, |_| file.exists());
}
