use super::*;
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_ui::Appearance;
use dr_workspace::{Faults, WorkspaceOptions};
use gpui::{TestAppContext, VisualTestContext};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        if done(cx) {
            return;
        }
        assert!(Instant::now() < until, "material library timed out");
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[gpui::test]
fn rename_failure_and_book_refresh_keep_the_draft(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("test")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(&store).unwrap();
    let faults = Arc::new(Faults::default());
    let ws = Library::open(
        store,
        WorkspaceOptions {
            faults: Some(faults.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let count = |name: &str| {
        ws.call(
            &dr_workspace::Actor::User,
            name,
            serde_json::json!({"book": book}),
        )
        .unwrap()["output"]
            .as_array()
            .unwrap()
            .len()
    };
    let (templates, files) = (count("entry_template.list"), count("asset.list"));
    let imported =
        crate::import::import_bytes(&ws, &book, None, dr_testkit::media::png(24, 24), "测试图片")
            .unwrap();
    // A dropped file goes into the library only: no template is made.
    assert_eq!(count("entry_template.list"), templates);
    assert_eq!(count("asset.list"), files + 1);
    // The same bytes dropped again are the file already there.
    let again =
        crate::import::import_bytes(&ws, &book, None, dr_testkit::media::png(24, 24), "又一次")
            .unwrap();
    assert_eq!(again.material, imported.material);
    assert_eq!(count("asset.list"), files + 1);
    let material = Book::load(&ws, &book)
        .unwrap()
        .material_items()
        .iter()
        .find(|m| m.id == imported.material)
        .unwrap()
        .clone();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(Appearance::Light),
            },
            Services::default(),
            SettingsFile::in_memory(),
            cx,
        )
    });
    let snapshot = Rc::new(Book::load(&ws, &book).unwrap());
    let lib = ws.clone();
    let window = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), snapshot, window, cx)
    });
    let panel = window.root(cx).unwrap();
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let key = folders::material_key(material.id.as_str());
    let draft = format!("{} {}", material.title, material.title);
    cx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.start_rename(&key, window, cx);
            p.renaming
                .as_ref()
                .unwrap()
                .field
                .update(cx, |f, cx| f.set_text(&draft, cx));
            faults.arm("after_prose");
            p.finish_rename(&key, Some(draft.clone()), window, cx);
        })
    });
    wait(cx, |cx| {
        panel.read_with(cx, |p, _| {
            p.renaming.as_ref().is_some_and(|r| r.error && !r.busy)
        })
    });
    panel.update(cx, |p, cx| {
        p.set_book(Rc::new(Book::load(&ws, &book).unwrap()), cx)
    });
    assert_eq!(
        panel.read_with(cx, |p, cx| p
            .renaming
            .as_ref()
            .unwrap()
            .field
            .read(cx)
            .text()),
        draft
    );
    cx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.finish_rename(&key, Some(draft.clone()), window, cx)
        })
    });
    wait(cx, |cx| panel.read_with(cx, |p, _| p.renaming.is_none()));
    assert_eq!(
        Book::load(&ws, &book)
            .unwrap()
            .material_items()
            .iter()
            .find(|m| m.id == material.id.as_str())
            .unwrap()
            .title,
        draft
    );
    // Even if an external deletion removes the row, its input stays until cancel.
    cx.update(|window, cx| panel.update(cx, |p, cx| p.start_rename(&key, window, cx)));
    // The imported file lives in the asset library alone (no entry).
    assert!(material.entry.is_none());
    ws.call(
        &dr_workspace::Actor::User,
        "asset.trash",
        serde_json::json!({"book":book,"id":material.id}),
    )
    .unwrap();
    panel.update(cx, |p, cx| {
        p.set_book(Rc::new(Book::load(&ws, &book).unwrap()), cx)
    });
    assert!(panel.read_with(cx, |p, _| p.renaming.is_some()));
    cx.update(|window, cx| panel.update(cx, |p, cx| p.finish_rename(&key, None, window, cx)));
    assert!(panel.read_with(cx, |p, _| p.renaming.is_none()));
    ws.close();
}

#[gpui::test]
fn a_completed_old_book_job_cannot_apply_to_the_next_book(cx: &mut TestAppContext) {
    use std::cell::Cell;
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Library::open_dir(dir.path(), "v3-library-callback").unwrap();
    let first = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let second = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED + 1,
    )
    .unwrap();
    let a = first.books[0].book_id().to_string();
    let b = second.books[0].book_id().to_string();
    first.write_to(ws.library()).unwrap();
    second.write_to(ws.library()).unwrap();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(Appearance::Light),
            },
            Services::default(),
            SettingsFile::in_memory(),
            cx,
        )
    });
    let snapshot = Rc::new(Book::load(&ws, &a).unwrap());
    let lib = ws.clone();
    let window = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), snapshot, window, cx)
    });
    let panel = window.root(cx).unwrap();
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    struct Completed(Arc<std::sync::atomic::AtomicBool>);
    impl Drop for Completed {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let completion = completed.clone();
    let called = Rc::new(Cell::new(false));
    let observed = called.clone();
    panel.update(cx, |p, cx| {
        spawn_lib(
            p.lib.clone(),
            (a.clone(), p.book_epoch),
            cx,
            move |_| Completed(completion),
            move |_, _, _| observed.set(true),
        );
        // Switch inside this update, before the asynchronous continuation can run.
        p.set_book(Rc::new(Book::load(&ws, &b).unwrap()), cx);
        p.set_book(Rc::new(Book::load(&ws, &a).unwrap()), cx);
    });
    wait(cx, |_| completed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(!called.get());
    assert_eq!(panel.read_with(cx, |p, _| p.book_id()), a);
    ws.close();
}

#[gpui::test]
fn folders_default_all_expanded_and_collapse_or_expand_all_toggles_cleanly(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Library::open_dir(dir.path(), "v3-library-collapse").unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(ws.library()).unwrap();

    let parent = folders::create_folder(&ws, &book, "参考图", None).unwrap();
    let child = folders::create_folder(&ws, &book, "东岸", Some(&parent)).unwrap();
    let sibling = folders::create_folder(&ws, &book, "手稿", None).unwrap();
    let nested_file = import::import_bytes(
        &ws,
        &book,
        Some(&child),
        dr_testkit::media::png(24, 24),
        "海图",
    )
    .unwrap()
    .material;
    let sibling_file = import::import_bytes(
        &ws,
        &book,
        Some(&sibling),
        dr_testkit::media::png(24, 25),
        "草图",
    )
    .unwrap()
    .material;

    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(Appearance::Light),
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        }
    });

    let snapshot = Rc::new(Book::load(&ws, &book).unwrap());
    let lib = ws.clone();
    let window = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), snapshot, window, cx)
    });
    let panel = window.root(cx).unwrap();
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    wait(cx, |cx| panel.read_with(cx, |p, _| !p.snapshot_stale));

    let keys = |cx: &mut VisualTestContext| -> Vec<String> {
        panel.read_with(cx, |p, _| p.entries().iter().map(Entry::key).collect())
    };
    assert!(panel.read_with(cx, |p, _| p.is_open(&parent)));
    assert!(panel.read_with(cx, |p, _| p.is_open(&child)));
    assert!(panel.read_with(cx, |p, _| p.is_open(&sibling)));
    let initial = keys(cx);
    assert!(initial.contains(&folders::folder_key(&child)));
    assert!(initial.contains(&folders::material_key(&nested_file)));
    assert!(initial.contains(&folders::material_key(&sibling_file)));

    let fresh = folders::create_folder(&ws, &book, "新素材夹", Some(&parent)).unwrap();
    panel.update(cx, |p, cx| {
        p.set_book(Rc::new(Book::load(&ws, &book).unwrap()), cx);
    });
    wait(cx, |cx| {
        panel.read_with(cx, |p, _| {
            !p.snapshot_stale && p.live_folders().iter().any(|f| f.id == fresh)
        })
    });
    assert!(panel.read_with(cx, |p, _| p.is_open(&fresh)));
    assert!(keys(cx).contains(&folders::folder_key(&fresh)));

    panel.update(cx, |p, cx| p.set_open(&sibling, false, cx));
    assert!(!panel.read_with(cx, |p, _| p.is_open(&sibling)));
    assert!(panel.read_with(cx, |p, _| p.is_open(&parent)));

    panel.update(cx, |p, cx| p.collapse_or_expand_all(cx));
    for fid in [&parent, &child, &sibling, &fresh] {
        assert!(
            !panel.read_with(cx, |p, _| p.is_open(fid)),
            "expected folder {fid} to be collapsed"
        );
    }
    let after_collapse = keys(cx);
    assert!(!after_collapse.contains(&folders::folder_key(&child)));
    assert!(!after_collapse.contains(&folders::material_key(&nested_file)));
    assert!(!after_collapse.contains(&folders::material_key(&sibling_file)));

    panel.update(cx, |p, cx| {
        p.current_collapsed = true;
        p.other_collapsed = true;
        p.collapse_or_expand_all(cx);
    });
    for fid in [&parent, &child, &sibling, &fresh] {
        assert!(
            panel.read_with(cx, |p, _| p.is_open(fid)),
            "expected folder {fid} to be expanded"
        );
    }
    assert!(panel.read_with(cx, |p, _| !p.current_collapsed && !p.other_collapsed));
    let after_expand = keys(cx);
    assert!(after_expand.contains(&folders::folder_key(&child)));
    assert!(after_expand.contains(&folders::material_key(&nested_file)));
    assert!(after_expand.contains(&folders::material_key(&sibling_file)));

    panel.update(cx, |p, cx| p.set_open_all(&parent, false, cx));
    assert!(!panel.read_with(cx, |p, _| p.is_open(&parent)));
    assert!(!panel.read_with(cx, |p, _| p.is_open(&child)));
    assert!(panel.read_with(cx, |p, _| p.is_open(&sibling)));
    panel.update(cx, |p, cx| p.set_open_all(&parent, true, cx));
    assert!(panel.read_with(cx, |p, _| p.is_open(&parent)));
    assert!(panel.read_with(cx, |p, _| p.is_open(&child)));

    ws.close();
}

#[gpui::test]
fn set_pane_width_updates_list_width_and_ignores_tiny_widths(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(Appearance::Light),
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        }
    });
    let window = cx.add_window(|window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), None, Rc::default(), window, cx)
    });
    let panel = window.root(cx).unwrap();
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    panel.update(cx, |p, _| {
        p.set_pane_width(Some(1100.0));
        assert_eq!(p.pane_width, Some(1100.0));
        assert_eq!(p.list_width, 1100.0);
        p.set_pane_width(Some(12.0));
        assert_eq!(p.list_width, 1100.0);
        assert!(p.pane_width.is_none());
        p.set_pane_width(None);
        assert_eq!(p.list_width, 1100.0);
        assert!(p.pane_width.is_none());
    });
}
