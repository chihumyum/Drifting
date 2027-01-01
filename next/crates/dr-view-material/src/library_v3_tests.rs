use super::*;
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_ui::Appearance;
use dr_workspace::{Faults, WorkspaceOptions};
use gpui::{TestAppContext, VisualTestContext};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[track_caller]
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
fn set_pane_geometry_updates_list_width_and_ignores_tiny_widths(cx: &mut TestAppContext) {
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
    panel.update(cx, |p, cx| {
        let settled_filled = LibraryPaneGeometry {
            narrow_w: 300.0,
            filled_w: 1100.0,
            drawn_w: 1100.0,
            fill_progress: 1.0,
            filled: true,
        };
        p.set_pane_geometry(settled_filled, cx);
        assert_eq!(p.pane_geometry, Some(settled_filled));
        assert_eq!(p.list_width, 1100.0);
        assert_eq!(p.last_settled_main_w, Some(1100.0));
        assert_eq!(
            p.masonry_width_plan(cx),
            MasonryWidthPlan::Settled {
                main_w: 1100.0,
                full_w: 1100.0,
            }
        );

        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 12.0,
                fill_progress: 0.0,
                filled: false,
            },
            cx,
        );
        assert_eq!(p.list_width, 1100.0);
        assert_eq!(p.pane_geometry, Some(settled_filled));

        let settled_narrow = LibraryPaneGeometry {
            narrow_w: 300.0,
            filled_w: 1100.0,
            drawn_w: 300.0,
            fill_progress: 0.0,
            filled: false,
        };
        p.set_pane_geometry(settled_narrow, cx);
        assert_eq!(p.list_width, 300.0);
        assert_eq!(p.last_settled_main_w, Some(300.0));
        assert_eq!(
            p.masonry_width_plan(cx),
            MasonryWidthPlan::Settled {
                main_w: 300.0,
                full_w: 300.0,
            }
        );
    });
}

#[gpui::test]
fn masonry_toggle_flattens_nested_folders_dedupes_current_and_keeps_list_mode_separate(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Library::open_dir(dir.path(), "v3-library-masonry-expand").unwrap();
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
    let parent_file = import::import_bytes(
        &ws,
        &book,
        Some(&parent),
        dr_testkit::media::png(24, 26),
        "港口",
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
    let root_file = import::import_bytes(&ws, &book, None, dr_testkit::media::png(26, 24), "封面")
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
        Settings::set_device_memory(cx, MASONRY_FLATTEN_FOLDERS_MEMORY_KEY, None);
    });

    let snapshot = Rc::new(Book::load(&ws, &book).unwrap());
    let lib = ws.clone();
    let window = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), snapshot, window, cx)
    });
    let panel = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    wait(&mut vcx, |cx| panel.read_with(cx, |p, _| !p.snapshot_stale));

    assert!(!panel.read_with(&vcx, |p, _| p.masonry_flatten_folders()));
    panel.update(&mut vcx, |p, cx| {
        p.set_view_mode(ViewMode::Masonry, cx);
        p.set_open(&sibling, false, cx);
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let folder_sel: &'static str =
        Box::leak(format!("library-folder-card-{parent}").into_boxed_str());
    let nested_sel: &'static str =
        Box::leak(format!("library-card-{nested_file}").into_boxed_str());
    let sibling_sel: &'static str =
        Box::leak(format!("library-card-{sibling_file}").into_boxed_str());
    let root_sel: &'static str = Box::leak(format!("library-card-{root_file}").into_boxed_str());

    assert!(vcx.debug_bounds(folder_sel).is_some());
    assert!(vcx.debug_bounds(root_sel).is_some());
    assert!(vcx.debug_bounds(nested_sel).is_none());

    panel.update(&mut vcx, |p, cx| p.toggle_masonry_flatten_folders(cx));
    assert!(panel.read_with(&vcx, |p, _| p.masonry_flatten_folders()));
    assert!(
        !panel.read_with(&vcx, |p, _| p.is_open(&sibling)),
        "toggling masonry flatten must not mutate list-mode collapsed folders"
    );
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx.debug_bounds(folder_sel).is_none());
    assert!(vcx.debug_bounds(nested_sel).is_some());
    assert!(vcx.debug_bounds(sibling_sel).is_some());
    assert!(vcx.debug_bounds(root_sel).is_some());

    let snapshot2 = Rc::new(Book::load(&ws, &book).unwrap());
    let lib2 = ws.clone();
    let window2 = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib2), snapshot2, window, cx)
    });
    let panel2 = window2.root(cx).unwrap();
    let vcx2 = VisualTestContext::from_window(window2.into(), cx);
    assert!(panel2.read_with(&vcx2, |p, _| p.masonry_flatten_folders()));

    panel.read_with(&vcx, |p, _| {
        let full = Tree::new_ordered(p.live_folders(), p.live_materials(), None);
        let under_parent = crate::library_render::masonry_entries(&full, Some(&parent), true);
        let under_parent_ids: Vec<&str> = under_parent
            .iter()
            .map(|e| match e {
                crate::library_render::MasonryEntry::File(m, _) => m.id.as_str(),
                crate::library_render::MasonryEntry::Folder(..) => {
                    panic!("no folder cards when masonry_flatten_folders is true")
                }
            })
            .collect();
        assert!(under_parent_ids.contains(&nested_file.as_str()));
        assert!(under_parent_ids.contains(&parent_file.as_str()));
        assert!(!under_parent_ids.contains(&sibling_file.as_str()));
        assert!(!under_parent_ids.contains(&root_file.as_str()));

        let rest: HashSet<String> = p
            .live_materials()
            .iter()
            .filter(|m| m.id != nested_file)
            .map(|m| m.id.clone())
            .collect();
        let other_tree = Tree::new_ordered(p.live_folders(), p.live_materials(), Some(&rest));
        let other_items = crate::library_render::masonry_entries(&other_tree, None, true);
        let mut seen = HashSet::new();
        for entry in &other_items {
            match entry {
                crate::library_render::MasonryEntry::File(m, _) => {
                    assert_ne!(m.id, nested_file, "pinned current file must not duplicate");
                    assert!(seen.insert(m.id.as_str()), "no duplicate flattened cards");
                }
                crate::library_render::MasonryEntry::Folder(..) => {
                    panic!("no folder cards in flattened 其他 section");
                }
            }
        }
        assert!(seen.contains(parent_file.as_str()));
        assert!(seen.contains(sibling_file.as_str()));
        assert!(seen.contains(root_file.as_str()));
    });

    panel.update(&mut vcx, |p, cx| {
        p.set_view_mode(ViewMode::List, cx);
        p.collapse_or_expand_all(cx);
        assert!(p.masonry_flatten_folders());
        p.set_view_mode(ViewMode::Masonry, cx);
        p.toggle_masonry_flatten_folders(cx);
        assert!(!p.masonry_flatten_folders());
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx.debug_bounds(folder_sel).is_some());
    assert!(vcx.debug_bounds(nested_sel).is_none());

    ws.close();
}

#[test]
fn masonry_layout_non_overlapping_monotonic_and_flip_endpoints_exact() {
    use crate::library_render::{
        MasonryCardSpec, compute_masonry_layout, interpolate_masonry_layout,
        masonry_columns_and_width,
    };

    let specs = vec![
        MasonryCardSpec {
            is_folder: true,
            h_over_w: 1.0,
        },
        MasonryCardSpec {
            is_folder: false,
            h_over_w: 0.5,
        },
        MasonryCardSpec {
            is_folder: false,
            h_over_w: 1.8,
        },
        MasonryCardSpec {
            is_folder: false,
            h_over_w: 1.0,
        },
        MasonryCardSpec {
            is_folder: true,
            h_over_w: 1.0,
        },
        MasonryCardSpec {
            is_folder: false,
            h_over_w: 2.2,
        },
        MasonryCardSpec {
            is_folder: false,
            h_over_w: 0.65,
        },
        MasonryCardSpec {
            is_folder: false,
            h_over_w: 1.38,
        },
    ];
    let pad_x = 12.5;
    let col_gap = 6.0;
    let title_h = 22.0;
    let sub_h = 18.0;

    let narrow = compute_masonry_layout(300.0, 300.0, pad_x, col_gap, title_h, sub_h, &specs);
    let wide = compute_masonry_layout(1100.0, 1100.0, pad_x, col_gap, title_h, sub_h, &specs);

    for (label, width, layout) in [("narrow", 300.0, &narrow), ("wide", 1100.0, &wide)] {
        assert_eq!(layout.rects.len(), specs.len(), "{label}");
        let (cols, col_w) = masonry_columns_and_width(width, pad_x, col_gap);
        let avail = (width - pad_x * 2.0).max(160.0);
        let mut expected_col_y = vec![0.0_f32; cols];

        for (i, r) in layout.rects.iter().enumerate() {
            assert!(r.w > 0.0 && r.h > 0.0 && r.media_h > 0.0, "{label}[{i}]");
            assert!(
                r.x + r.w <= avail + 0.01,
                "{label}[{i}] right edge {} exceeds avail {avail}",
                r.x + r.w
            );
            let col = (r.x / (col_w + col_gap)).round() as usize;
            let shortest = expected_col_y
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .unwrap()
                .0;
            assert_eq!(col, shortest, "{label}[{i}] placed in shortest column");
            let expected_y = if expected_col_y[col] > 0.0 {
                expected_col_y[col] + col_gap
            } else {
                0.0
            };
            assert!((r.y - expected_y).abs() < 0.001, "{label}[{i}] y");
            expected_col_y[col] = r.y + r.h;

            for (j, other) in layout.rects.iter().enumerate().skip(i + 1) {
                let separated_x = r.x + r.w + col_gap <= other.x + 0.01
                    || other.x + other.w + col_gap <= r.x + 0.01;
                let separated_y = r.y + r.h + col_gap <= other.y + 0.01
                    || other.y + other.h + col_gap <= r.y + 0.01;
                assert!(
                    separated_x || separated_y,
                    "{label}: rects {i} ({r:?}) and {j} ({other:?}) overlap"
                );
            }
        }
        let max_bottom = layout
            .rects
            .iter()
            .map(|r| r.y + r.h)
            .fold(0.0_f32, f32::max);
        assert!(
            (layout.total_h - max_bottom).abs() < 0.001,
            "{label} total_h"
        );
    }

    let at_0 = interpolate_masonry_layout(&narrow, &wide, 0.0);
    let at_1 = interpolate_masonry_layout(&narrow, &wide, 1.0);
    let at_half = interpolate_masonry_layout(&narrow, &wide, 0.5);

    assert!((at_0.total_h - narrow.total_h).abs() < 0.001);
    assert!((at_1.total_h - wide.total_h).abs() < 0.001);
    assert!((at_half.total_h - (narrow.total_h + wide.total_h) * 0.5).abs() < 0.001);

    for i in 0..specs.len() {
        for (a, b) in [
            (at_0.rects[i].x, narrow.rects[i].x),
            (at_0.rects[i].y, narrow.rects[i].y),
            (at_0.rects[i].w, narrow.rects[i].w),
            (at_0.rects[i].h, narrow.rects[i].h),
            (at_0.rects[i].media_h, narrow.rects[i].media_h),
            (at_1.rects[i].x, wide.rects[i].x),
            (at_1.rects[i].y, wide.rects[i].y),
            (at_1.rects[i].w, wide.rects[i].w),
            (at_1.rects[i].h, wide.rects[i].h),
            (at_1.rects[i].media_h, wide.rects[i].media_h),
        ] {
            assert!(
                (a - b).abs() < 0.001,
                "endpoint mismatch at card {i}: {a} vs {b}"
            );
        }
        assert!((at_half.rects[i].x - (narrow.rects[i].x + wide.rects[i].x) * 0.5).abs() < 0.001);
        assert!((at_half.rects[i].y - (narrow.rects[i].y + wide.rects[i].y) * 0.5).abs() < 0.001);
    }
}

#[gpui::test]
fn unfill_from_beside_the_sheet_latches_settled_main_width_and_clears_on_settle(
    cx: &mut TestAppContext,
) {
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

    panel.update(cx, |p, cx| {
        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 1100.0,
                fill_progress: 1.0,
                filled: true,
            },
            cx,
        );
        p.last_settled_main_w = Some(660.0);
        p.list_width = 660.0;

        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 1100.0,
                fill_progress: 1.0,
                filled: false,
            },
            cx,
        );
        assert_eq!(p.unfill_start_w, Some(660.0));
        assert_eq!(
            p.masonry_width_plan(cx),
            MasonryWidthPlan::Animating {
                narrow_w: 300.0,
                wide_w: 660.0,
                full_w: 1100.0,
                progress: 1.0,
            }
        );

        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 700.0,
                fill_progress: 0.5,
                filled: false,
            },
            cx,
        );
        assert_eq!(
            p.masonry_width_plan(cx),
            MasonryWidthPlan::Animating {
                narrow_w: 300.0,
                wide_w: 660.0,
                full_w: 1100.0,
                progress: 0.5,
            }
        );

        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 300.0,
                fill_progress: 0.0,
                filled: false,
            },
            cx,
        );
        assert_eq!(p.unfill_start_w, None);
        assert_eq!(p.list_width, 300.0);
        assert_eq!(
            p.masonry_width_plan(cx),
            MasonryWidthPlan::Settled {
                main_w: 300.0,
                full_w: 300.0,
            }
        );

        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 620.0,
                fill_progress: 0.4,
                filled: true,
            },
            cx,
        );
        p.set_pane_geometry(
            LibraryPaneGeometry {
                narrow_w: 300.0,
                filled_w: 1100.0,
                drawn_w: 620.0,
                fill_progress: 0.4,
                filled: false,
            },
            cx,
        );
        assert_eq!(p.unfill_start_w, Some(1100.0));
        assert_eq!(
            p.masonry_width_plan(cx),
            MasonryWidthPlan::Animating {
                narrow_w: 300.0,
                wide_w: 1100.0,
                full_w: 1100.0,
                progress: 0.4,
            }
        );
    });
}

#[gpui::test]
fn library_toggle_all_state_tracks_active_accent_in_list_and_masonry(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Library::open_dir(dir.path(), "v3-library-toggle-accent").unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(ws.library()).unwrap();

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
        Settings::set_device_memory(cx, MASONRY_FLATTEN_FOLDERS_MEMORY_KEY, None);
    });

    // Empty library (no folders): disabled in both List and Masonry modes.
    let snapshot = Rc::new(Book::load(&ws, &book).unwrap());
    let lib = ws.clone();
    let window = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), snapshot, window, cx)
    });
    let panel = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    wait(&mut vcx, |cx| panel.read_with(cx, |p, _| !p.snapshot_stale));

    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (false, false)
    );
    panel.update(&mut vcx, |p, cx| {
        p.current_collapsed = true;
        cx.notify();
    });
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, false),
        "collapsed section keeps list toggle enabled to expand"
    );
    panel.update(&mut vcx, |p, cx| {
        p.current_collapsed = false;
        p.set_view_mode(ViewMode::Masonry, cx);
    });
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (false, false)
    );

    // Add two folders: List mode starts expanded -> active accent (true, true).
    let folder_a = folders::create_folder(&ws, &book, "参考", None).unwrap();
    let folder_b = folders::create_folder(&ws, &book, "草图", None).unwrap();
    panel.update(&mut vcx, |p, cx| {
        p.set_view_mode(ViewMode::List, cx);
        p.set_book(Rc::new(Book::load(&ws, &book).unwrap()), cx);
    });
    wait(&mut vcx, |cx| {
        panel.read_with(cx, |p, _| !p.snapshot_stale && p.live_folders().len() == 2)
    });
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, true)
    );

    // Closing one folder keeps active accent while another remains open.
    panel.update(&mut vcx, |p, cx| p.set_open(&folder_a, false, cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, true)
    );

    // Closing the last open folder switches to resting neutral (true, false).
    panel.update(&mut vcx, |p, cx| p.set_open(&folder_b, false, cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, false)
    );

    // Toggle-all expands all folders back to active accent (true, true).
    panel.update(&mut vcx, |p, cx| p.collapse_or_expand_all(cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, true)
    );

    // Toggle-all collapses all folders back to resting neutral (true, false).
    panel.update(&mut vcx, |p, cx| p.collapse_or_expand_all(cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, false)
    );

    // Masonry mode tracks flatten_folders independently.
    panel.update(&mut vcx, |p, cx| p.set_view_mode(ViewMode::Masonry, cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, false)
    );
    panel.update(&mut vcx, |p, cx| p.toggle_masonry_flatten_folders(cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, true)
    );
    panel.update(&mut vcx, |p, cx| p.toggle_masonry_flatten_folders(cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.toggle_all_state()),
        (true, false)
    );

    ws.close();
}

/// The panel in a sidebar that may show another tab.
struct Tab {
    panel: Entity<LibraryPanel>,
    shown: bool,
}

impl Render for Tab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.shown.then(|| self.panel.clone()))
    }
}

#[gpui::test]
fn a_library_behind_another_tab_reads_when_it_shows_again(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Library::open_dir(dir.path(), "v3-library-hidden").unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(ws.library()).unwrap();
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
        // As the shell makes it: empty, then told the book.
        let panel = cx.new(|cx| {
            let mut panel = LibraryPanel::new(
                WeakEntity::new_invalid(),
                Some(lib),
                Rc::default(),
                window,
                cx,
            );
            panel.set_book(snapshot, cx);
            panel
        });
        Tab { panel, shown: true }
    });
    let tab = window.root(cx).unwrap();
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    let panel = tab.read_with(cx, |t, _| t.panel.clone());
    wait(cx, |cx| panel.read_with(cx, |p, _| !p.snapshot_stale));
    let show = |shown, cx: &mut VisualTestContext| {
        tab.update(cx, |t, cx| {
            t.shown = shown;
            cx.notify();
        })
    };
    let has = |folder: &str, cx: &mut VisualTestContext| {
        panel.read_with(cx, |p, _| p.live_folders().iter().any(|f| f.id == folder))
    };

    show(false, cx);
    let made = folders::create_folder(&ws, &book, "参考图", None).unwrap();
    wait(cx, |cx| panel.read_with(cx, |p, _| p.snapshot_wanted));
    for _ in 0..5 {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert!(
        panel.read_with(cx, |p, _| p.snapshot_wanted && !p.snapshot_stale),
        "nothing is read for a tab nobody sees"
    );
    assert!(!has(&made, cx));

    show(true, cx);
    wait(cx, |cx| has(&made, cx));
    assert!(!panel.read_with(cx, |p, _| p.snapshot_wanted));

    // While it shows, a change of the book is read at once.
    let next = folders::create_folder(&ws, &book, "手稿", None).unwrap();
    wait(cx, |cx| has(&next, cx));
    ws.close();
}

#[gpui::test]
async fn typing_asks_for_the_usages_once_it_rests(cx: &mut TestAppContext) {
    use crate::library_data::next_usage_change;
    use std::cell::Cell;
    let executor = cx.executor();
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    let timers = executor.clone();
    let task = cx.foreground_executor().spawn(async move {
        while next_usage_change(&mut rx, &timers).await {
            count.set(count.get() + 1);
        }
    });
    let pass = |ms| {
        executor.advance_clock(Duration::from_millis(ms));
        executor.run_until_parked();
    };
    executor.run_until_parked();
    for _ in 0..8 {
        tx.unbounded_send(UsageChange::Text).unwrap();
        executor.run_until_parked();
        pass(200);
    }
    assert_eq!(asked.get(), 0, "still typing");
    pass(150);
    assert_eq!(asked.get(), 1);
    // A picture put in the text does not wait for the words to rest.
    tx.unbounded_send(UsageChange::Text).unwrap();
    executor.run_until_parked();
    tx.unbounded_send(UsageChange::Now).unwrap();
    executor.run_until_parked();
    assert_eq!(asked.get(), 2);
    pass(1_000);
    assert_eq!(asked.get(), 2);
    drop(tx);
    task.await;
}

/// RMS-039: a folder's files show in the order they were carried into, and do
/// after the book is opened again.
#[test]
fn files_show_in_the_order_they_were_put_in() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Library::open_dir(dir.path(), "library-manual-order").unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(ws.library()).unwrap();
    let folder = folders::create_folder(&ws, &book, "地图", None).unwrap();
    let files: Vec<String> = (0..3)
        .map(|i| {
            let bytes = dr_testkit::media::png(24, 24 + i);
            import::import_bytes(&ws, &book, Some(&folder), bytes, &format!("小图{i}"))
                .unwrap()
                .material
        })
        .collect();
    let shown = || {
        let snapshot = library_data::load_snapshot(&ws, &book, "").unwrap();
        let tree = Tree::new_ordered(&snapshot.live_folders, &snapshot.live_materials, None);
        let shown = tree.materials_of(Some(&folder)).iter();
        shown.map(|m| m.title.clone()).collect::<Vec<_>>()
    };
    let before = shown();
    let last = files
        .iter()
        .find(|id| {
            let snapshot = library_data::load_snapshot(&ws, &book, "").unwrap();
            snapshot.by_id[*id].name == *before.last().unwrap()
        })
        .unwrap();
    folders::move_asset_at(&ws, &book, last, Some(&folder), Some(0)).unwrap();
    let wanted = [&before[2], &before[0], &before[1]].map(Clone::clone);
    assert_eq!(shown(), wanted);
    ws.close();
}
