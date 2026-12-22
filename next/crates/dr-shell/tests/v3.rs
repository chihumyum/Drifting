//! K4-0 contracts against the canonical seed; retired routes are rejected.
use dr_shell::{
    book::{Book, Snapshot, v3::SettingSource},
    nav::{Lines, Navigator, Open, Target},
};
use dr_workspace::{Actor, Workspace};
use serde_json::{Value, json};

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).unwrap()["output"].clone()
}
fn seed() -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    let png = dir.path().join("seed-material.png");
    std::fs::write(&png, dr_testkit::media::png(16, 16)).unwrap();
    let imported = store
        .import_asset(&dr_store::asset::SourceImport {
            book_id: &id,
            asset_id: "00000000-0000-7000-8000-0000000000e1",
            source: &png,
            mime: "image/png",
            ext: "png",
            dimensions: Some((16, 16)),
            limit: dr_store::asset::MAX_COPY_BYTES,
        })
        .unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let notes_root = dr_testkit::seed::acceptance::novel_root(&ws, &id, "tpl-group");
    call(
        &ws,
        "entry_template.put",
        json!({
            "book": &id,
            "template": {
                "id": "tpl-custom-media",
                "name": "自定义媒体",
                "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]
            }
        }),
    );
    call(
        &ws,
        "asset.put",
        json!({
            "book": &id,
            "id": imported.asset_id,
            "kind": "image",
            "mime": imported.mime,
            "size": imported.size,
            "sha256": imported.sha256,
            "width": 16,
            "height": 16
        }),
    );
    let media_entry = call(
        &ws,
        "entry.create",
        json!({"book": &id, "template": "tpl-custom-media", "parent": notes_root, "title": "示例图片"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &ws,
        "module.put_media",
        json!({
            "book": &id,
            "entry": media_entry,
            "module": "mod-media",
            "item": {"id": "00000000-0000-7000-8000-0000000000e2", "asset": imported.asset_id}
        }),
    );
    (dir, ws, id)
}
#[test]
fn versioned_snapshot_reads_queries_and_retains_setting_sources() {
    let (_dir, ws, id) = seed();
    let b = Book::load(&ws, &id).unwrap();
    assert!(matches!(b.snapshot, Snapshot::V3(_)));
    assert!(!b.v3().unwrap().manuscript.is_empty());
    let v = b.v3().unwrap();
    assert_eq!(v.roots.len(), 5);
    assert!(!v.timeline_views.is_empty());
    assert!(!v.memberships.is_empty());
    let root = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript"))
        .unwrap();
    assert_eq!(v.levels[&root.id].settings.display, "list");
    assert_eq!(
        v.levels[&root.id].sources["display"],
        SettingSource::Template {
            entry: root.id.clone(),
            template: "tpl-manuscript".into()
        }
    );
    let child = call(
        &ws,
        "entry.create",
        json!({"book":id,"parent":root.id,"template":"tpl-group","title":"Synthetic nested level"}),
    );
    call(
        &ws,
        "entry.update",
        json!({"book":id,"id":child["id"],"overrides":{"display":"grid","default_template":null}}),
    );
    let again = Book::load(&ws, &id).unwrap();
    let v = again.v3().unwrap();
    let child = child["id"].as_str().unwrap();
    let level = &v.levels[child];
    assert_eq!(level.settings.display, "grid");
    assert_eq!(level.settings.default_template, None);
    assert_eq!(
        level.sources["display"],
        SettingSource::Override {
            entry: child.into()
        }
    );
    assert_eq!(
        level.sources["default_template"],
        SettingSource::Override {
            entry: child.into()
        }
    );
    assert_eq!(
        level.sources["format_shortcuts"],
        SettingSource::Template {
            entry: root.id.clone(),
            template: "tpl-manuscript".into()
        }
    );
    // The book has no start (DW): nothing marks 书稿 as one.
    assert!(v.project.book.is_some());
    assert_ne!(v.revision, b.v3().unwrap().revision);
    let legacy = dr_testkit::seed::acceptance::empty_source(ws.library());
    let before = ws.library().head(&format!("book:{legacy}")).unwrap();
    assert!(Book::load(&ws, &legacy).is_err());
    assert_eq!(
        ws.library().head(&format!("book:{legacy}")).unwrap(),
        before
    );
    assert_ne!(
        Book::load_any(&ws, Some(&legacy)).unwrap().unwrap().id,
        legacy
    );
    ws.shutdown().unwrap();
}
#[test]
fn material_targets_use_the_v3_book_metadata_and_refresh_after_removal() {
    let (_dir, ws, id) = seed();
    let before = ws.observe(&format!("book:{id}")).unwrap();
    let b = Book::load(&ws, &id).unwrap();
    let v = b.v3().unwrap();
    let file = v.materials.first().expect("shared seed asset").clone();
    let file_target = Target::Material(file.id.parse().unwrap());
    assert!(b.exists(&file_target));
    assert_eq!(b.title(&file_target), Some(file.title.as_str()));
    assert_eq!(b.mark(&file_target), (dr_ui::sand::Kind::Material, None));

    let media = v
        .media_items
        .values()
        .next()
        .expect("shared seed media item")
        .clone();
    let media_target = Target::Material(media.id.parse().unwrap());
    assert!(b.exists(&media_target));
    assert_eq!(b.title(&media_target), Some(media.title.as_str()));
    assert_eq!(b.mark(&media_target), (dr_ui::sand::Kind::Material, None));
    assert!(!b.exists(&Target::Material("missing-material".parse().unwrap())));
    assert_eq!(
        before.version,
        ws.observe(&format!("book:{id}")).unwrap().version
    );

    // Removing the host entry closes the media-item target while the file itself stays live.
    let book_id = id.parse().unwrap();
    let entry_id = media.entry.clone().expect("host entry");
    let media_asset_id = media.asset.clone().expect("media asset");
    ws.library()
        .open_doc(&format!("book:{id}"), dr_store::OpenDoc::Existing)
        .unwrap()
        .write(dr_store::Origin::Sync, move |doc| {
            dr_doc::v3::BorrowedBookV3::new(doc, &book_id)
                .unwrap()
                .txn()
                .entries()
                .delete_keep_children(&entry_id.parse().unwrap())
                .unwrap();
        })
        .unwrap();
    let after_entry = Book::load(&ws, &id).unwrap();
    assert!(!after_entry.exists(&media_target));
    assert_eq!(after_entry.title(&media_target), None);
    assert!(after_entry.exists(&Target::Material(media_asset_id.parse().unwrap())));

    // Trashing the file record in book:<id> closes the file target even while
    // SQLite asset bytes still exist on disk.
    let file_asset_id = file.asset.clone().expect("file asset");
    ws.call(
        &dr_workspace::Actor::User,
        "asset.trash",
        serde_json::json!({ "book": id, "id": file.id }),
    )
    .unwrap();
    let after_file = Book::load(&ws, &id).unwrap();
    assert!(!after_file.exists(&file_target));
    assert_eq!(after_file.title(&file_target), None);
    assert_ne!(b.v3().unwrap().revision, after_file.v3().unwrap().revision);
    assert!(
        ws.library()
            .asset(&file_asset_id, dr_store::asset::Variant::Source)
            .unwrap()
            .is_some()
    );
    ws.shutdown().unwrap();
}

#[test]
fn entry_appearance_follows_valid_primary_lane_and_removals_close_targets() {
    let (_dir, ws, id) = seed();
    let b = Book::load(&ws, &id).unwrap();
    let v = b.v3().unwrap();
    let entry = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter") && e.primary.is_some())
        .unwrap();
    let lane = entry.primary.as_deref().unwrap();
    assert_eq!(
        v.appearance(&entry.id).unwrap().color,
        v.appearance(lane).unwrap().color
    );
    assert_eq!(
        v.appearance(&entry.id).unwrap().mark.as_deref(),
        Some("file-text")
    );
    let target = Target::from_key(&format!("entry:{}/mod-prose", entry.id)).unwrap();
    assert!(b.exists(&target));
    call(&ws, "entry.trash", json!({"book":id,"id":entry.id}));
    let after = Book::load(&ws, &id).unwrap();
    assert!(!after.exists(&target));
    ws.shutdown().unwrap();
}

#[test]
fn a_snapshot_turns_its_entries_over_once_for_the_kernels_rules() {
    let (_dir, ws, id) = seed();
    let b = Book::load(&ws, &id).unwrap();
    let v = b.v3().unwrap();
    let graph = v.graph().unwrap();
    assert_eq!(graph.entries.len(), v.entries.len());
    assert_eq!(graph.templates.len(), v.templates.len());
    for e in &v.entries {
        let made = &graph.entries[e.id.as_str()];
        assert_eq!(made.id.as_str(), e.id);
        assert_eq!(
            made.parent.as_ref().map(|p| p.as_str()),
            e.parent.as_deref()
        );
        assert_eq!(
            made.template.as_ref().map(|t| t.as_str()),
            e.template.as_deref()
        );
    }
    assert!(
        std::ptr::eq(graph, v.graph().unwrap()),
        "asked again, it is the same one"
    );

    // A change is a snapshot of its own, with a graph of its own.
    let gone = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter"))
        .unwrap();
    call(&ws, "entry.trash", json!({"book":id,"id":gone.id}));
    let after = Book::load(&ws, &id).unwrap();
    let trashed = |v: &dr_shell::book::v3::BookV3| {
        v.graph()
            .unwrap()
            .entries
            .get(gone.id.as_str())
            .is_none_or(|e| e.deleted_at.is_some())
    };
    assert!(!trashed(v) && trashed(after.v3().unwrap()));
    ws.shutdown().unwrap();
}

#[gpui::test]
fn book_and_material_pages_survive_a_reordered_snapshot(cx: &mut gpui::TestAppContext) {
    use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as Shell};
    use gpui::{prelude::*, *};
    use std::time::{Duration, Instant};

    struct BookPage(FocusHandle);
    impl Render for BookPage {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.0).size_full()
        }
    }

    let (_dir, lib, id) = seed();
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        // The shell owns the page's lifetime; the real G1 manuscript renderer
        // is exercised by k4-0-navigation.json in a native window.
        dr_shell::pages::add_page_view(cx, |target, _, _, cx| {
            matches!(target, Target::Book(_)).then(|| {
                let view = cx.new(|cx| BookPage(cx.focus_handle()));
                dr_shell::pages::ModulePage {
                    focus: view.read(cx).0.clone(),
                    view: view.into(),
                }
            })
        });
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let wait = |cx: &mut VisualTestContext, revision: Option<&str>| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if view.read_with(cx, |ws, _| {
                ws.book
                    .v3()
                    .is_some_and(|b| Some(b.revision.as_str()) != revision)
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "book snapshot did not refresh");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(cx, None);
    let (entry, material, book_target, revision) = view.read_with(cx, |ws, _| {
        let b = ws.book.v3().unwrap();
        (
            b.entries
                .iter()
                .find(|e| e.template.as_deref() == Some("tpl-chapter"))
                .unwrap()
                .clone(),
            Target::Material(b.materials[0].id.parse().unwrap()),
            Target::Book(b.roots[0].parse().unwrap()),
            b.revision.clone(),
        )
    });
    let module = Target::from_key(&format!("entry:{}/mod-prose", entry.id)).unwrap();
    for target in [&module, &material, &book_target] {
        view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let book_key = book_target.key();
    let page = view.read_with(cx, |ws, _| {
        ws.editors[&book_key]
            .module
            .as_ref()
            .unwrap()
            .view
            .entity_id()
    });
    call(
        &lib,
        "entry.move",
        json!({"book":id,"id":entry.id,"parent":entry.parent}),
    );
    wait(cx, Some(&revision));
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.nav.current(), Some(&book_target));
        assert_eq!(
            ws.editors[&book_key]
                .module
                .as_ref()
                .unwrap()
                .view
                .entity_id(),
            page,
            "snapshot refresh retains the mounted manuscript page"
        );
        for target in [&module, &material, &book_target] {
            assert!(ws.book.exists(target));
            assert!(ws.editors.contains_key(&target.key()));
            assert!(
                ws.nav
                    .tabs()
                    .iter()
                    .any(|t| t.leaves().any(|l| &l.target == target))
            );
        }
        assert!(Target::from_key("book").is_none());
        assert!(Target::from_key("book:").is_none());
        for kind in ["chapter", "idea", "element", "storyline", "category"] {
            assert!(
                Target::from_key(&format!("{kind}:{}", entry.id)).is_none(),
                "legacy routes cannot be constructed"
            );
        }
    });
}

#[test]
fn v3_targets_roundtrip_tabs_history_splits_and_location() {
    let targets = [
        "entry:one",
        "entry:one/prose-a",
        "entry:one/prose-b",
        "template:tpl-leaf",
    ];
    let mut nav = Navigator::default();
    for key in targets {
        let target = Target::from_key(key).unwrap();
        assert_eq!(target.key(), key);
        assert_eq!(
            serde_json::from_str::<Target>(&serde_json::to_string(&target).unwrap()).unwrap(),
            target
        );
        nav.open(target, Open::KEEP);
    }
    // One entry, one tab (kernel v5, T1): its modules are places on its page.
    assert_eq!(nav.tabs().len(), 2);
    nav.back();
    assert_eq!(nav.current().unwrap().key(), "entry:one");
    nav.forward();
    assert_eq!(nav.current().unwrap().key(), "template:tpl-leaf");
    let target = Target::from_key("entry:one/prose-a").unwrap();
    let lines = Lines {
        start: 12,
        end: Some(18),
    };
    nav.open_at(target.clone(), Some(lines));
    assert_eq!(nav.take_reveal(&target), Some(lines));
    assert_eq!(nav.take_reveal(&target), None);
    assert!(Target::from_key("entry:one/").is_none());
    assert!(Target::from_key("entry:one/p/extra").is_none());
}

#[gpui::test]
fn renderers_mount_in_template_order_refresh_and_receive_reveal(cx: &mut gpui::TestAppContext) {
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        v3::{self, Rendered},
    };
    use gpui::{prelude::*, *};
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };
    struct Probe {
        focus: FocusHandle,
    }
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus).h_10()
        }
    }
    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let entry = book
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter"))
        .unwrap()
        .id
        .clone();
    let refreshes = Rc::new(Cell::new(0));
    let reveals = Rc::new(Cell::new(0));
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib.clone()),
                library_failure: None,
                book: Some(id.clone()),
            },
            SettingsFile::in_memory(),
            cx,
        );

        for kind in ["fields", "prose", "plot_grid"] {
            let refreshed = refreshes.clone();
            let revealed = reveals.clone();
            v3::add_module_view(cx, kind, move |_, _, cx| {
                let refreshed = refreshed.clone();
                let revealed = revealed.clone();
                let probe = cx.new(|cx| Probe {
                    focus: cx.focus_handle(),
                });
                let focus = probe.read(cx).focus.clone();
                Rendered::new(probe)
                    .focus(focus)
                    .on_refresh(move |_, _| refreshed.set(refreshed.get() + 1))
                    .on_reveal(move |lines, _, _| {
                        assert_eq!(lines.unwrap().start, 3);
                        revealed.set(revealed.get() + 1);
                    })
            });
        }
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |ws, _| ws.book.v3().is_some()) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let target = Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap();
    view.update(cx, |ws, cx| {
        ws.open(target.clone(), Open::KEEP, cx);
        ws.nav.open_at(
            target.clone(),
            Some(Lines {
                start: 3,
                end: None,
            }),
        );
    });
    for _ in 0..4 {
        cx.update(|w, cx| w.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    view.read_with(cx, |ws, cx| {
        assert!(ws.bottom_pane(cx).is_none());
        let page = ws.editors[&target.key()].v3.as_ref().unwrap().read(cx);
        assert_eq!(
            page.sections
                .iter()
                .map(|s| s.kind.as_str())
                .collect::<Vec<_>>(),
            // The template's modules, then the two blocks (kernel v5 §16).
            vec!["fields", "prose", "plot_grid", "children", "members"]
        );
        // Every module mounted; the chapter's two switches are off, so the
        // blocks are their heads alone.
        assert!(
            page.sections
                .iter()
                .all(|s| s.registered == !matches!(s.kind.as_str(), "children" | "members"))
        );
    });
    assert_eq!(reveals.get(), 1);
    cx.update(|window, cx| {
        let page = view.read(cx).editors[&target.key()]
            .v3
            .as_ref()
            .unwrap()
            .read(cx);
        assert!(
            page.preferred_focus().is_focused(window),
            "the module takes typing after it mounts"
        );
    });
    call(
        &lib,
        "entry.update",
        json!({"book":id,"id":entry,"title":"Synthetic renamed"}),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if refreshes.get() >= 3 {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        view.read_with(cx, |ws, _| ws.book.title(&target).unwrap().to_owned()),
        "Synthetic renamed"
    );
}

#[gpui::test]
fn sidebar_delegates_displays_and_cards_keep_common_actions_and_extensions(
    cx: &mut gpui::TestAppContext,
) {
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        pages::{CardRows, PageMenuHost, PageMenuItem, PageMenuSection, PageViewHost},
        v3::{self, DisplaySurface, Rendered, card::EntryAction},
    };
    use gpui::{prelude::*, *};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::{Duration, Instant},
    };
    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().h_10()
        }
    }
    let (_dir, lib, book_id) = seed();
    let made = Rc::new(RefCell::new(Vec::new()));
    let refreshed = Rc::new(Cell::new(0));
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib.clone()),
                library_failure: None,
                book: Some(book_id.clone()),
            },
            SettingsFile::in_memory(),
            cx,
        );
        for kind in ["list", "grid", "board", "island", "compact"] {
            let made = made.clone();
            let refreshed = refreshed.clone();
            v3::add_level_display(cx, kind, move |host, _, cx| {
                made.borrow_mut().push((host.level, kind, host.surface));
                let refreshed = refreshed.clone();
                Rendered::new(cx.new(|_| Probe))
                    .on_refresh(move |_, _| refreshed.set(refreshed.get() + 1))
            });
        }
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready()) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.toggle_left(window, cx)));
    for _ in 0..4 {
        cx.update(|w, cx| w.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let (panel, roots, target) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let entry = v
            .entries
            .iter()
            .find(|e| e.template.as_deref() == Some("tpl-chapter"))
            .unwrap();
        (
            ws.v3_sidebar.clone().unwrap(),
            v.roots.clone(),
            v3::entry_target(&entry.id).unwrap(),
        )
    });
    assert_eq!(roots.len(), 5);
    // Unfilled, the column is the compact index (2026-12-05; until then
    // 「全部」 opened on the list).
    assert!(
        made.borrow()
            .iter()
            .any(|(_, kind, surface)| *kind == "compact" && *surface == DisplaySurface::Sidebar)
    );
    for id in &roots {
        panel.update(cx, |s, cx| s.select(id, cx));
        for _ in 0..2 {
            cx.update(|w, cx| w.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    }
    assert!(
        made.borrow()
            .iter()
            .all(|(_, _, surface)| *surface == DisplaySurface::Sidebar)
    );
    // The Tab selected last goes with the project (`tab.select`).
    let last_tab = view.read_with(cx, |ws, _| {
        ws.book
            .v3()
            .unwrap()
            .project
            .tabs
            .iter()
            .find(|t| {
                t.mount
                    == dr_workspace::commands::v3::types::TabMount::Entry {
                        entry: roots[4].clone(),
                    }
            })
            .unwrap()
            .id
            .clone()
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.read_with(cx, |ws, _| {
        ws.book.v3().unwrap().project.selected_tab.clone()
    }) != Some(last_tab.clone())
    {
        assert!(
            Instant::now() < deadline,
            "the selected Tab is remembered in the project"
        );
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
        std::thread::sleep(Duration::from_millis(2));
    }
    let count = made.borrow().len();
    call(
        &lib,
        "entry.update",
        json!({"book":book_id,"id":roots[4],"title":"Synthetic updated level","overrides":{"display":"grid"}}),
    );
    // 2026-12-06 作者定：the column as it usually is has 「列表 | 紧凑」
    // again, and a Tab that was never switched is drawn as the one its
    // entry's `display` gives (列表 → 列表, the rest → 紧凑). This level
    // went from a list to a grid, so it is made again, once, as 「紧凑」.
    // (2026-12-05 to 12-06 every Tab was the compact index, so nothing was
    // made again; before that the Tab was drawn as its new display.)
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
        if panel.read_with(cx, |s, cx| s.state(cx))["display"] == "grid" {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
    }
    assert_eq!(made.borrow().len(), count + 1, "{:?}", made.borrow());
    assert_eq!(
        made.borrow().last().map(|(_, kind, _)| *kind),
        Some("compact"),
        "the grid is drawn as 「紧凑」: {:?}",
        made.borrow()
    );
    assert!(
        made.borrow()
            .iter()
            .all(|(_, kind, _)| *kind == "compact" || *kind == "list"),
        "{:?}",
        made.borrow()
    );
    assert!(refreshed.get() > 0);
    let invoked = Rc::new(Cell::new(0));
    cx.update(|window, cx| {
        let host = PageMenuHost::of(&view, cx);
        let rows = v3::card::rows(&target, &host, &CardRows::default(), cx);
        // 2026-12-09: custom template authoring is gated off by default in v1,
        // so `entry-edit-template` is hidden while `entry-change-template` stays.
        // 2026-12-17 (作者): 「搬条目加移动到」 after 「归属到」, and the
        // chapter's 写作状态 values (「写作状态放三点按钮和悬停卡里可改」)
        // after the actions, before what deletes.
        assert_eq!(
            rows.iter().map(|r| r.id.as_ref()).collect::<Vec<_>>(),
            vec![
                "entry-open",
                "entry-new",
                "entry-change-template",
                "entry-belong-to",
                "entry-move-to",
                "entry-status-draft",
                "entry-status-finished",
                "entry-status-discarded",
                "entry-trash"
            ]
        );
        // The four a module registers; the status rows write the field.
        assert_eq!(rows.iter().filter(|r| r.run.is_none()).count(), 4);
        v3::set_custom_templates_enabled(true, cx);
        let rows_with_tpl = v3::card::rows(&target, &host, &CardRows::default(), cx);
        assert_eq!(
            rows_with_tpl
                .iter()
                .map(|r| r.id.as_ref())
                .collect::<Vec<_>>(),
            vec![
                "entry-open",
                "entry-new",
                "entry-edit-template",
                "entry-change-template",
                "entry-belong-to",
                "entry-move-to",
                "entry-status-draft",
                "entry-status-finished",
                "entry-status-discarded",
                "entry-trash"
            ]
        );
        v3::set_custom_templates_enabled(false, cx);
        for action in [
            EntryAction::New,
            EntryAction::ChangeTemplate,
            EntryAction::BelongTo,
            EntryAction::MoveTo,
        ] {
            let invoked = invoked.clone();
            v3::add_entry_action(cx, action, move |_, _, _| {
                let invoked = invoked.clone();
                Some(Rc::new(move |_, _| invoked.set(invoked.get() + 1)))
            });
        }
        let item = |id: &str, danger| PageMenuItem {
            id: id.to_owned().into(),
            label: id.to_owned().into(),
            icon: dr_ui::sand::Icon::Plus.into(),
            checked: false,
            danger,
            run: Rc::new(|_, _| {}),
        };
        v3::add_entry_card_rows(cx, move |_, _, _| CardRows {
            lead: vec![PageMenuSection {
                title: None,
                items: vec![item("g3-extra", false), item("g3-danger", true)],
            }],
            ..Default::default()
        });
        let rows = v3::card::rows(&target, &host, &CardRows::default(), cx);
        assert_eq!(rows[0].id, "g3-extra");
        let danger_at = rows.iter().position(|r| r.danger).unwrap();
        assert!(rows[danger_at..].iter().all(|r| r.danger));
        for id in [
            "entry-new",
            "entry-change-template",
            "entry-belong-to",
            "entry-move-to",
        ] {
            rows.iter()
                .find(|r| r.id == id)
                .unwrap()
                .run
                .as_ref()
                .unwrap()(window, cx);
        }
        assert_eq!(invoked.get(), 4);
        v3::set_custom_templates_enabled(true, cx);
        let rows = v3::card::rows(&target, &host, &CardRows::default(), cx);
        rows.iter()
            .find(|r| r.id == "entry-edit-template")
            .unwrap()
            .run
            .as_ref()
            .unwrap()(window, cx);
        assert_eq!(
            view.read(cx).nav.current().unwrap().key(),
            "template:tpl-chapter"
        );
        let created = invoked.clone();
        assert!(!v3::has_template_creator(cx));
        v3::add_template_creator(cx, move |host, _, _| {
            assert!(host.book.v3().is_some());
            created.set(created.get() + 1);
        });
        assert!(v3::has_template_creator(cx));
        v3::create_template(
            PageViewHost {
                workspace: host.workspace,
                library: lib.clone(),
                book_id: book_id.clone(),
                book: host.book,
            },
            window,
            cx,
        );
        assert_eq!(invoked.get(), 5);
    });
    // Its level in Recently Deleted: the Tab stays selected and says why
    // (kernel v5 §5), it is not dropped for the first one.
    call(&lib, "entry.trash", json!({"book":book_id,"id":roots[4]}));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
        let state = panel.read_with(cx, |s, cx| s.state(cx));
        let gone = state["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == json!(last_tab) && t["gone"] == json!(true));
        if gone {
            assert_eq!(state["selected"], json!(last_tab));
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui::test]
fn level_settings_part_mounts_once_and_refreshes(cx: &mut gpui::TestAppContext) {
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        v3::{self, Rendered},
    };
    use gpui::{prelude::*, *};
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };
    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().h_10()
        }
    }
    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let level = book
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript"))
        .unwrap()
        .id
        .clone();
    let made = Rc::new(Cell::new(0));
    let refreshed = Rc::new(Cell::new(0));
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib.clone()),
                library_failure: None,
                book: Some(id.clone()),
            },
            SettingsFile::in_memory(),
            cx,
        );
        let made = made.clone();
        let refreshed = refreshed.clone();
        v3::add_level_settings(cx, move |host, _, cx| {
            assert_eq!(host.surface, v3::DisplaySurface::Page);
            made.set(made.get() + 1);
            let refreshed = refreshed.clone();
            Rendered::new(cx.new(|_| Probe))
                .on_refresh(move |_, _| refreshed.set(refreshed.get() + 1))
        });
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |ws, _| ws.book.v3().is_some()) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let target = Target::from_key(&format!("entry:{level}")).unwrap();
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    for _ in 0..4 {
        cx.update(|w, cx| w.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    view.read_with(cx, |ws, cx| {
        let page = ws.editors[&target.key()].v3.as_ref().unwrap().read(cx);
        let settings = page.sections.iter().find(|s| s.id == "settings").unwrap();
        assert!(
            settings.registered,
            "the registered settings part is mounted"
        );
    });
    assert_eq!(made.get(), 1);
    call(
        &lib,
        "entry.update",
        json!({"book":id,"id":level,"title":"Synthetic level renamed"}),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
        if refreshed.get() >= 1 {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(made.get(), 1, "the settings part is kept across refreshes");
}

#[gpui::test]
fn level_refresh_retains_live_prose_input_selection_scroll_and_page_instance(
    cx: &mut gpui::TestAppContext,
) {
    use dr_editor::{ChapterEditor, EditorSettings};
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        v3::{self, Rendered},
    };
    use gpui::{prelude::*, *};
    use std::{
        cell::RefCell,
        rc::Rc,
        time::{Duration, Instant},
    };

    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let b = book.v3().unwrap();
    let entry = b
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter"))
        .unwrap()
        .id
        .clone();
    let level = b
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript"))
        .unwrap()
        .id
        .clone();
    let mounted = Rc::new(RefCell::new(Vec::new()));
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        let mounted = mounted.clone();
        v3::add_module_view(cx, "prose", move |host, window, cx| {
            let doc = format!("body:{}/{}", host.entry, host.module.id);
            let editor = cx.new(|cx| {
                ChapterEditor::open(
                    host.page.library.clone(),
                    &host.page.book_id,
                    &doc,
                    EditorSettings::default(),
                    window,
                    cx,
                )
                .unwrap()
            });
            mounted.borrow_mut().push(editor.clone());
            let focus = editor.read(cx).editor().focus_handle(cx);
            // As dr-view-page's body module: the body is part of the page and
            // scrolls it.
            let page_editor = editor.clone();
            Rendered::new(editor)
                .focus(focus)
                .on_page_scroll(move |page, cx| {
                    page_editor.update(cx, |e, cx| e.set_page_scroll(Some(page), cx));
                })
        });
    });
    // A body several windows long, so scrolling moves its text.
    let paragraphs: Vec<Value> = (0..80)
        .map(|i| json!({ "text": format!("第{i}段。潮水退去以后，堤岸上的水线还会留下片刻。") }))
        .collect();
    call(
        &lib,
        "module.set_prose",
        json!({"book":id,"owner":entry,"module":"mod-prose","paragraphs":paragraphs}),
    );
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.simulate_resize(size(px(1100.), px(800.)));
    let wait = |cx: &mut VisualTestContext, revision: Option<&str>| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if view.read_with(cx, |ws, _| {
                ws.book
                    .v3()
                    .is_some_and(|b| Some(b.revision.as_str()) != revision)
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "book did not refresh");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(cx, None);
    let target = Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap();
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    for _ in 0..4 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let editor = mounted.borrow()[0].clone();
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    cx.update(|window, cx| {
        prose.update(cx, |p, cx| {
            p.select(0, 8..8, window, cx);
            p.replace_text_in_range(None, "结构刷新", window, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // The page scrolls the body's text up by more than what is above it.
    prose.update(cx, |p, cx| {
        p.scroll_by_estimate(1200.0, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let (text, selection, scroll) = prose.read_with(cx, |p, _| {
        (
            p.book().chapters[0].doc.plain_text(),
            p.selection(),
            p.scroll_y().0,
        )
    });
    assert!(text.contains("结构刷新"));
    assert!(scroll > 0.0, "the editor must actually be scrolled");
    let (page, revision) = view.read_with(cx, |ws, _| {
        (
            ws.editors[&target.key()].v3.as_ref().unwrap().entity_id(),
            ws.book.v3().unwrap().revision.clone(),
        )
    });
    call(
        &lib,
        "entry.update",
        json!({"book":id,"id":level,"overrides":{"accept":true}}),
    );
    wait(cx, Some(&revision));
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.nav.current(), Some(&target));
        assert_eq!(
            ws.editors[&target.key()].v3.as_ref().unwrap().entity_id(),
            page
        );
        let refreshed = &ws.book.v3().unwrap().levels[&level];
        assert!(refreshed.settings.accept);
        assert_eq!(
            refreshed.sources["accept"],
            SettingSource::Override {
                entry: level.clone()
            }
        );
    });
    assert_eq!(
        mounted.borrow().len(),
        1,
        "the live module editor is retained"
    );
    prose.read_with(cx, |p, _| {
        assert_eq!(p.book().chapters[0].doc.plain_text(), text);
        assert_eq!(p.selection(), selection);
        assert_eq!(p.scroll_y().0, scroll);
    });
    let stored = call(
        &lib,
        "module.read_prose",
        json!({"book":id,"owner":entry,"module":"mod-prose"}),
    );
    assert!(
        stored["paragraphs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["text"].as_str().unwrap().contains("结构刷新"))
    );
}

#[gpui::test]
fn v4_level_switch_toggle_confirmation_conflict_and_undo(cx: &mut gpui::TestAppContext) {
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        pages::PageViewHost,
        v3::{
            self, Rendered,
            page::{TurnOffLevelDialog, toggle_level},
        },
    };
    use gpui::{prelude::*, *};
    use std::time::{Duration, Instant};

    struct DummyPart;
    impl Render for DummyPart {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let (_dir, lib, id) = seed();
    let initial = Book::load(&lib, &id).unwrap();
    let b0 = initial.v3().unwrap();
    let chapter_id = b0
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter"))
        .unwrap()
        .id
        .clone();
    let member_id = b0
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-idea"))
        .unwrap()
        .id
        .clone();

    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        for display in ["list", "board", "grid", "table"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
    });

    let (view, cx) = cx.add_window_view(Shell::new);
    let pump = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let wait_book = |cx: &mut VisualTestContext,
                     pred: &dyn Fn(&dr_shell::book::v3::BookV3) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            pump(cx);
            if view.read_with(cx, |ws, _| ws.book.v3().is_some_and(pred)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for book refresh"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait_book(cx, &|_| true);

    let make_host = |cx: &VisualTestContext| {
        let book = view.read_with(cx, |ws, _| ws.book.clone());
        PageViewHost {
            workspace: view.downgrade(),
            library: lib.clone(),
            book_id: id.clone(),
            book,
        }
    };

    // 1. Turning `层级` ON and OFF when N == 0 commits directly with no dialog.
    let chapter_target = Target::from_key(&format!("entry:{chapter_id}")).unwrap();
    view.update(cx, |ws, cx| ws.open(chapter_target.clone(), Open::KEEP, cx));
    pump(cx);
    view.read_with(cx, |ws, cx| {
        let page = ws.editors[&chapter_target.key()]
            .v3
            .as_ref()
            .unwrap()
            .read(cx);
        // Switch off: the block is its head alone, nothing listed, no
        // settings (kernel v5 §16 「条目页」).
        assert!(!page.sections.iter().any(|s| s.id == "settings"));
        let below = page.sections.iter().find(|s| s.id == "display").unwrap();
        assert!(!below.registered && below.display.is_none());
    });

    let host = make_host(cx);
    let ch = chapter_id.clone();
    cx.update(|window, cx| toggle_level(host, ch, window, cx));
    wait_book(cx, &|v| v.levels.contains_key(&chapter_id));
    view.read_with(cx, |ws, cx| {
        assert!(
            ws.dialog.is_none(),
            "opening level switch never shows a dialog"
        );
        let page = ws.editors[&chapter_target.key()]
            .v3
            .as_ref()
            .unwrap()
            .read(cx);
        let ids: Vec<_> = page.sections.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids[ids.len() - 3..], ["display", "members", "settings"]);
        assert!(
            page.sections
                .iter()
                .any(|s| s.id == "display" && s.registered)
        );
    });

    let host = make_host(cx);
    let ch = chapter_id.clone();
    cx.update(|window, cx| toggle_level(host, ch, window, cx));
    wait_book(cx, &|v| !v.levels.contains_key(&chapter_id));
    view.read_with(cx, |ws, cx| {
        assert!(
            ws.dialog.is_none(),
            "closing level switch with N == 0 never shows a dialog"
        );
        let page = ws.editors[&chapter_target.key()]
            .v3
            .as_ref()
            .unwrap()
            .read(cx);
        // Switch off: the block is its head alone, nothing listed, no
        // settings (kernel v5 §16 「条目页」).
        assert!(!page.sections.iter().any(|s| s.id == "settings"));
        let below = page.sections.iter().find(|s| s.id == "display").unwrap();
        assert!(!below.registered && below.display.is_none());
    });

    // 2. An organizing entry with N > 0 children (one itself a level with a
    //    grandchild), overrides, an affiliated member, and lane identity: it
    //    lives in the level the first view binds (2026-12-04 作者定：视图绑一个
    //    层级), which is what makes it a lane.
    let storylines_root = Book::load(&lib, &id)
        .unwrap()
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-storylines"))
        .expect("the seed's storylines root")
        .id
        .clone();
    let group = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": storylines_root, "template": "tpl-group", "title": "卷一", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": group, "overrides": {"accept": true, "display": "board"}}),
    );
    call(
        &lib,
        "membership.add",
        json!({"book": id, "host": group, "member": member_id}),
    );
    let c1 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": group, "template": "tpl-group", "title": "上篇", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let gc1 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": c1, "template": "tpl-chapter", "title": "楔子"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c2 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": group, "template": "tpl-chapter", "title": "终章"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_book(cx, &|v| {
        v.levels.get(&group).is_some_and(|l| l.children.len() == 2)
    });

    let group_target = Target::from_key(&format!("entry:{group}")).unwrap();
    view.update(cx, |ws, cx| ws.open(group_target.clone(), Open::KEEP, cx));
    pump(cx);

    // Cancel leaves everything untouched.
    let host = make_host(cx);
    let g = group.clone();
    cx.update(|window, cx| toggle_level(host, g, window, cx));
    let wait_dialog = |cx: &mut VisualTestContext| -> Entity<TurnOffLevelDialog> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            pump(cx);
            if let Some(d) = view.read_with(cx, |ws, _| {
                ws.dialog
                    .as_ref()
                    .and_then(|d| d.clone().downcast::<TurnOffLevelDialog>().ok())
            }) {
                return d;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for TurnOffLevelDialog"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let dialog = wait_dialog(cx);
    dialog.read_with(cx, |d, _| {
        assert_eq!(d.entry_id(), group);
        // 上篇, its 楔子 and 终章: every live entry below, however deep.
        assert_eq!(d.below_count(), 3);
        assert!(!d.has_conflict());
    });
    dialog.update(cx, |d, cx| d.cancel(cx));
    pump(cx);
    view.read_with(cx, |ws, _| {
        assert!(ws.dialog.is_none());
        assert!(ws.book.v3().unwrap().levels.contains_key(&group));
    });

    // Re-open dialog, mutate direct children concurrently -> confirm conflicts, re-reads N == 4, asks again.
    let host = make_host(cx);
    let g = group.clone();
    cx.update(|window, cx| toggle_level(host, g, window, cx));
    let dialog = wait_dialog(cx);
    assert_eq!(dialog.read_with(cx, |d, _| d.below_count()), 3);

    let c3 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": group, "template": "tpl-chapter", "title": "附录"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    dialog.update_in(cx, |d, window, cx| d.confirm(window, cx));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if dialog.read_with(cx, |d, _| !d.is_busy() && d.has_conflict()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for conflict refresh"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    dialog.read_with(cx, |d, _| {
        assert_eq!(
            d.below_count(),
            4,
            "dialog re-read the live entries below after conflict"
        );
        assert!(d.has_conflict());
    });
    assert!(
        Book::load(&lib, &id)
            .unwrap()
            .v3()
            .unwrap()
            .levels
            .contains_key(&group),
        "conflicted confirm must not turn off level"
    );

    // Confirming after re-read trashes resident descendants `[c1, gc1, c2, c3]` in place,
    // while keeping independent `accept` memberships and lane active.
    dialog.update_in(cx, |d, window, cx| d.confirm(window, cx));
    wait_book(cx, &|v| v.entry(&group).is_some_and(|e| !e.level));
    view.read_with(cx, |ws, _| {
        assert!(ws.dialog.is_none());
        let v = ws.book.v3().unwrap();
        assert!(!v.entry(&group).unwrap().level);
        assert!(v.levels.contains_key(&group));
        assert!(v.levels[&group].children.is_empty());
        assert_eq!(v.levels[&group].members, vec![member_id.clone()]);
        assert!(v.is_lane(&group));
        for trashed_id in [&c1, &gc1, &c2, &c3] {
            assert!(
                v.entry(trashed_id).is_none(),
                "{trashed_id} must be trashed"
            );
        }
    });

    // Single-step Undo restores `level == true`, all descendants live under `group` in order, lane, and overrides.
    lib.undo(&Actor::User).unwrap();
    wait_book(cx, &|v| v.entry(&group).is_some_and(|e| e.level));
    view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        assert!(v.entry(&group).unwrap().level);
        assert!(v.is_lane(&group));
        assert_eq!(v.levels[&group].settings.display, "board");
        assert_eq!(
            v.levels[&group].children,
            vec![c1.clone(), c2.clone(), c3.clone()]
        );
        assert_eq!(v.entry(&gc1).unwrap().parent.as_deref(), Some(c1.as_str()));
        assert!(v.levels.contains_key(&c1));
        assert!(
            v.memberships
                .iter()
                .any(|m| m.host == group && m.member == member_id)
        );
    });

    // Turning off and back on restores preserved overrides and memberships.
    call(
        &lib,
        "entry.set_level",
        json!({"book": id, "id": group, "level": false}),
    );
    call(
        &lib,
        "entry.set_level",
        json!({"book": id, "id": group, "level": true}),
    );
    wait_book(cx, &|v| {
        v.levels.contains_key(&group) && v.levels[&group].children.is_empty()
    });
    view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        assert!(v.is_lane(&group));
        assert_eq!(v.levels[&group].settings.display, "board");
        assert!(
            v.memberships
                .iter()
                .any(|m| m.host == group && m.member == member_id)
        );
    });
}

#[gpui::test]
fn v4_children_module_placement_and_mod_description_ordinary_prose(cx: &mut gpui::TestAppContext) {
    use dr_editor::{ChapterEditor, EditorSettings};
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        v3::{self, Rendered},
    };
    use gpui::{prelude::*, *};
    use std::{
        cell::RefCell,
        rc::Rc,
        time::{Duration, Instant},
    };

    struct DummyPart;
    impl Render for DummyPart {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let (_dir, lib, id) = seed();
    call(
        &lib,
        "entry_template.put",
        json!({
            "book": id,
            "template": {
                "id": "custom-hub",
                "name": "枢纽",
                "level": true,
                "modules": [
                    {"id": "mod-lead", "kind": "prose", "name": "引言", "pos": "a0", "config": {"in_book": false}},
                    {"id": "mod-kids", "kind": "children", "name": "下属条目", "pos": "a1"},
                    {"id": "mod-meta", "kind": "fields", "name": "属性", "pos": "a2"}
                ]
            }
        }),
    );
    let hub = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "template": "custom-hub", "title": "北城枢纽"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let ms = Book::load(&lib, &id)
        .unwrap()
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript"))
        .unwrap()
        .id
        .clone();

    let mounted = Rc::new(RefCell::new(Vec::new()));
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        let mounted = mounted.clone();
        v3::add_module_view(cx, "prose", move |host, window, cx| {
            let doc = format!("body:{}/{}", host.entry, host.module.id);
            let source = dr_editor::v3::prepare_body(
                &host.page.library,
                &host.page.book_id,
                &host.entry,
                &host.module.id,
            )
            .unwrap();
            let editor = cx.new(|cx| {
                ChapterEditor::with_session(
                    host.page.library.clone(),
                    &host.page.book_id,
                    &doc,
                    source,
                    EditorSettings::default(),
                    window,
                    cx,
                )
            });
            mounted
                .borrow_mut()
                .push((host.entry, host.module.id, editor.clone()));
            let focus = editor.read(cx).editor().focus_handle(cx);
            Rendered::new(editor).focus(focus)
        });
        v3::add_module_view(cx, "fields", |_, _, cx| {
            Rendered::new(cx.new(|_| DummyPart))
        });
        v3::add_level_display(cx, "list", |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
    });

    let (view, cx) = cx.add_window_view(Shell::new);
    let pump = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let wait_book = |cx: &mut VisualTestContext,
                     pred: &dyn Fn(&dr_shell::book::v3::BookV3) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            pump(cx);
            if view.read_with(cx, |ws, _| ws.book.v3().is_some_and(pred)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for book refresh"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait_book(cx, &|_| true);

    // Template WITH `children` module mounts it in template order (between mod-lead and mod-meta)
    // and omits it + settings when `level` is turned off.
    let hub_target = Target::from_key(&format!("entry:{hub}")).unwrap();
    view.update(cx, |ws, cx| ws.open(hub_target.clone(), Open::KEEP, cx));
    pump(cx);
    view.read_with(cx, |ws, cx| {
        let page = ws.editors[&hub_target.key()].v3.as_ref().unwrap().read(cx);
        let summary: Vec<_> = page
            .sections
            .iter()
            .map(|s| (s.id.as_str(), s.kind.as_str(), s.name.as_str()))
            .collect();
        let settings_label =
            dr_shell::strings::t(cx, dr_i18n::keys::v3_shell::SETTINGS).to_string();
        let attached_label =
            dr_shell::strings::t(cx, dr_i18n::keys::v3_shell::ATTACHED_ENTRIES).to_string();
        // The `children` module places 「下面的条目」; 「挂在这里的条目」 has
        // no module and follows the modules (kernel v5 §16).
        assert_eq!(
            summary,
            vec![
                ("mod-lead", "prose", "引言"),
                ("mod-kids", "children", "下属条目"),
                ("mod-meta", "fields", "属性"),
                ("members", "members", attached_label.as_str()),
                ("settings", "settings", settings_label.as_str()),
            ]
        );
        assert_eq!(page.sections[1].display.as_deref(), Some("list"));
    });

    call(
        &lib,
        "entry.set_level",
        json!({"book": id, "id": hub, "level": false}),
    );
    wait_book(cx, &|v| !v.levels.contains_key(&hub));
    view.read_with(cx, |ws, cx| {
        let page = ws.editors[&hub_target.key()].v3.as_ref().unwrap().read(cx);
        let ids: Vec<_> = page.sections.iter().map(|s| s.id.as_str()).collect();
        // The blocks stay as their heads; nothing listed, no settings.
        assert_eq!(ids, vec!["mod-lead", "mod-kids", "mod-meta", "members"]);
        assert!(!page.sections[1].registered);
    });

    // Former organizing levels render `mod-description` (`说明`) as ordinary prose, with no synthetic `about`.
    let ms_target = Target::from_key(&format!("entry:{ms}/mod-description")).unwrap();
    view.update(cx, |ws, cx| ws.open(ms_target.clone(), Open::KEEP, cx));
    for _ in 0..3 {
        pump(cx);
    }
    view.read_with(cx, |ws, cx| {
        let page = ws.editors[&ms_target.key()].v3.as_ref().unwrap().read(cx);
        assert!(
            !page
                .sections
                .iter()
                .any(|s| s.id == "about" || s.kind == "about")
        );
        assert_eq!(page.sections[0].id, "mod-description");
        assert_eq!(page.sections[0].kind, "prose");
    });

    let ms_editor = mounted
        .borrow()
        .iter()
        .find(|(e, m, _)| e == &ms && m == "mod-description")
        .unwrap()
        .2
        .clone();
    let prose = ms_editor.read_with(cx, |e, _| e.editor().clone());
    cx.update(|window, cx| {
        prose.update(cx, |p, cx| {
            p.select(0, 0..0, window, cx);
            p.replace_text_in_range(None, "书稿层级说明正文", window, cx);
        });
    });
    pump(cx);
    let stored = call(
        &lib,
        "module.read_prose",
        json!({"book": id, "owner": ms, "module": "mod-description"}),
    );
    assert!(
        stored["paragraphs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["text"].as_str().unwrap().contains("书稿层级说明正文"))
    );
}

#[gpui::test]
fn level_entries_expose_book_view_on_card_and_page_and_close_when_level_turns_off(
    cx: &mut gpui::TestAppContext,
) {
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        pages::{CardRows, ModulePage, PageMenuHost},
        v3,
    };
    use gpui::{AppContext as _, IntoElement, Modifiers, Render, VisualTestContext, div};
    use std::time::{Duration, Instant};

    struct BookStub(gpui::FocusHandle);
    impl Render for BookStub {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div()
        }
    }

    let (_dir, lib, id) = seed();
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::pages::add_page_view(cx, |target, host, _, cx| {
            if !matches!(target, Target::Book(_)) || !host.book.exists(target) {
                return None;
            }
            let view = cx.new(|cx| BookStub(cx.focus_handle()));
            Some(ModulePage {
                focus: view.read(cx).0.clone(),
                view: view.into(),
            })
        });
    });

    let (view, cx) = cx.add_window_view(Shell::new);
    let pump = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let wait_book = |cx: &mut VisualTestContext,
                     pred: &dyn Fn(&dr_shell::book::v3::BookV3) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            pump(cx);
            if view.read_with(cx, |ws, _| ws.book.v3().is_some_and(pred)) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for book");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait_book(cx, &|_| true);

    let (roots, chapter_id, storyline_id) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let ch = v.entries.iter().find(|e| !e.level).unwrap().id.clone();
        let sl = v
            .entries
            .iter()
            .find(|e| e.level && e.parent.as_deref() == Some(v.roots[1].as_str()))
            .unwrap()
            .id
            .clone();
        (v.roots.clone(), ch, sl)
    });

    let card_ids = |cx: &mut VisualTestContext, entry_id: &str| -> Vec<String> {
        cx.update(|_, cx| {
            let book = view.read(cx).book.clone();
            let host = PageMenuHost {
                workspace: view.downgrade(),
                library: Some(lib.clone()),
                book_id: id.clone(),
                book,
            };
            let target = Target::from_key(&format!("entry:{entry_id}")).unwrap();
            v3::card::rows(&target, &host, &CardRows::default(), cx)
                .into_iter()
                .map(|r| r.id.to_string())
                .collect()
        })
    };

    // Every root level (`书稿`, `故事线`, `设定`, `漂流`) and nested level (`故事线` child)
    // exposes `"entry-open-book"` right after `"entry-open"`.
    for level_id in roots.iter().chain(std::iter::once(&storyline_id)) {
        let ids = card_ids(cx, level_id);
        assert_eq!(ids[0], "entry-open");
        assert_eq!(ids[1], "entry-open-book", "missing on level {level_id}");
    }

    // Non-level entries omit `"entry-open-book"` on both card and EntryPage.
    assert!(
        !card_ids(cx, &chapter_id)
            .iter()
            .any(|r| r == "entry-open-book")
    );
    assert!(view.read_with(cx, |ws, _| {
        !ws.book.exists(&Target::Book(chapter_id.parse().unwrap()))
    }));
    let chapter_target = Target::from_key(&format!("entry:{chapter_id}")).unwrap();
    view.update(cx, |ws, cx| ws.open(chapter_target.clone(), Open::KEEP, cx));
    pump(cx);
    assert!(
        cx.debug_bounds("v3-entry-open-book").is_none(),
        "non-level EntryPage must not render v3-entry-open-book"
    );

    // Turning `level` ON immediately exposes `v3-entry-open-book` and `"entry-open-book"`.
    call(
        &lib,
        "entry.set_level",
        json!({"book": id, "id": chapter_id, "level": true}),
    );
    wait_book(cx, &|v| v.levels.contains_key(&chapter_id));
    pump(cx);
    assert!(
        card_ids(cx, &chapter_id)
            .iter()
            .any(|r| r == "entry-open-book")
    );
    let btn = cx
        .debug_bounds("v3-entry-open-book")
        .expect("v3-entry-open-book appears when level is true");
    cx.simulate_click(btn.center(), Modifiers::none());
    pump(cx);
    let chapter_book = Target::Book(chapter_id.parse().unwrap());
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        Some(chapter_book.clone())
    );

    // Opening another flattened book view via `card::rows`'s `"entry-open-book"` works alongside it.
    cx.update(|window, cx| {
        let book = view.read(cx).book.clone();
        let host = PageMenuHost {
            workspace: view.downgrade(),
            library: Some(lib.clone()),
            book_id: id.clone(),
            book,
        };
        let target = Target::from_key(&format!("entry:{storyline_id}")).unwrap();
        let row = v3::card::rows(&target, &host, &CardRows::default(), cx)
            .into_iter()
            .find(|r| r.id.as_ref() == "entry-open-book")
            .unwrap();
        (row.run.unwrap())(window, cx);
    });
    pump(cx);
    let storyline_book = Target::Book(storyline_id.parse().unwrap());
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        Some(storyline_book.clone())
    );
    assert!(view.read_with(cx, |ws, _| ws.editors.contains_key(&chapter_book.key())));
    assert!(view.read_with(cx, |ws, _| ws.editors.contains_key(&storyline_book.key())));

    // Turning `level` OFF on `chapter_id` invalidates `Target::Book(chapter_id)` and drops its tab,
    // while keeping `Target::Book(storyline_id)` open.
    call(
        &lib,
        "entry.set_level",
        json!({"book": id, "id": chapter_id, "level": false}),
    );
    wait_book(cx, &|v| !v.levels.contains_key(&chapter_id));
    pump(cx);
    view.read_with(cx, |ws, _| {
        assert!(!ws.book.exists(&chapter_book));
        assert!(!ws.editors.contains_key(&chapter_book.key()));
        assert!(
            !ws.nav
                .tabs()
                .iter()
                .any(|t| t.leaves().any(|l| l.target == chapter_book))
        );
        assert!(ws.editors.contains_key(&storyline_book.key()));
    });

    // Trashing `storyline_id` closes its flattened book view tab too.
    call(&lib, "entry.trash", json!({"book": id, "id": storyline_id}));
    wait_book(cx, &|v| v.entry(&storyline_id).is_none());
    pump(cx);
    view.read_with(cx, |ws, _| {
        assert!(!ws.book.exists(&storyline_book));
        assert!(!ws.editors.contains_key(&storyline_book.key()));
        assert!(
            !ws.nav
                .tabs()
                .iter()
                .any(|t| t.leaves().any(|l| l.target == storyline_book))
        );
    });
}

/// `kernel-v5.md` §16: turning a 层级 off asks first only when live entries
/// live under it, in one sentence whose number counts every one of them
/// however deep; entries assigned to it and its lane are never asked about
/// and stay as they are. Cancelling changes nothing; a change to what the
/// dialog said shows the new number and asks again, with no words of its
/// own; the notice's 「撤销」 undoes the step.
#[gpui::test]
fn v5_turning_off_a_level_asks_only_about_what_lives_below(cx: &mut gpui::TestAppContext) {
    use dr_shell::{
        Services, SettingsFile, ShellInfo, Workspace as Shell,
        pages::PageViewHost,
        v3::{
            self, Rendered,
            page::{TurnOffLevelDialog, toggle_level},
        },
    };
    use gpui::{prelude::*, *};
    use std::time::{Duration, Instant};

    struct DummyPart;
    impl Render for DummyPart {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let (_dir, lib, id) = seed();
    let b0 = Book::load(&lib, &id).unwrap();
    let v0 = b0.v3().unwrap();
    let root_of = |template: &str| {
        v0.entries
            .iter()
            .find(|e| e.template.as_deref() == Some(template) && e.parent.is_none())
            .unwrap()
            .id
            .clone()
    };
    let storylines = root_of("tpl-storylines");
    let view_id = v0.timeline_views[0].id.clone();
    let chapters: Vec<String> = v0
        .entries
        .iter()
        .filter(|e| e.template.as_deref() == Some("tpl-chapter"))
        .map(|e| e.id.clone())
        .take(3)
        .collect();
    assert_eq!(chapters.len(), 3);
    let create = |parent: &str, template: &str, title: &str| {
        call(
            &lib,
            "entry.create",
            json!({"book": id, "parent": parent, "template": template, "title": title, "level": true}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let assign = |host: &str, member: &str| {
        call(
            &lib,
            "membership.add",
            json!({"book": id, "host": host, "member": member}),
        );
    };
    // A folder lane with nothing under it; a group taking two assigned
    // entries with nothing under it; a group with entries living under it
    // at two depths; a group that holds nothing. All four live in 「故事线」,
    // the level the first view binds, which is what makes them its lanes
    // (2026-12-04 作者定：视图绑一个层级).
    let bare_line = create(&storylines, "tpl-idea-group", "空目录轨");
    // A lane takes entries from elsewhere (DV, 2026-11-16).
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": bare_line, "overrides": {"accept": true}}),
    );
    let hosts = create(&storylines, "tpl-idea-group", "挂名组");
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": hosts, "overrides": {"accept": true}}),
    );
    assign(&hosts, &chapters[0]);
    assign(&hosts, &chapters[1]);
    let group = create(&storylines, "tpl-idea-group", "收纳");
    let inner = create(&group, "tpl-idea-group", "子组");
    let _deep = create(&inner, "tpl-idea", "子组里");
    let _child = create(&group, "tpl-idea", "子项");
    let quiet = create(&storylines, "tpl-idea-group", "空组");

    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for display in ["list", "board", "grid", "table"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let pump = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn(&Shell, &App) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            pump(cx);
            if view.read_with(cx, |ws, cx| done(ws, cx)) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(cx, "the book", &|ws, _| {
        ws.book.v3().is_some_and(|v| v.levels.contains_key(&quiet))
    });
    let toggle = |cx: &mut VisualTestContext, entry: &str| {
        let host = PageViewHost {
            workspace: view.downgrade(),
            library: lib.clone(),
            book_id: id.clone(),
            book: view.read_with(cx, |ws, _| ws.book.clone()),
        };
        let entry = entry.to_owned();
        cx.update(|window, cx| toggle_level(host, entry, window, cx));
    };
    let dialog_of = |ws: &Shell| {
        ws.dialog
            .as_ref()
            .and_then(|d| d.clone().downcast::<TurnOffLevelDialog>().ok())
    };
    let ask = |cx: &mut VisualTestContext, entry: &str| -> Entity<TurnOffLevelDialog> {
        toggle(cx, entry);
        wait(cx, "the dialog", &|ws, _| dialog_of(ws).is_some());
        view.read_with(cx, |ws, _| dialog_of(ws).unwrap())
    };
    let lanes = |ws: &Shell| -> Vec<String> {
        let v = ws.book.v3().unwrap();
        v.timeline_views
            .iter()
            .find(|tv| tv.id == view_id)
            .unwrap()
            .lanes
            .clone()
    };
    let members = |ws: &Shell, host: &str| -> Vec<String> {
        let mut m: Vec<String> = ws
            .book
            .v3()
            .unwrap()
            .memberships
            .iter()
            .filter(|m| m.host == host)
            .map(|m| m.member.clone())
            .collect();
        m.sort();
        m
    };

    // A lane with nothing living under it: turned off at once, no dialog.
    // A lane is one because it takes entries from elsewhere, so turning its
    // level off leaves it a lane (DV, 2026-11-16); its lane record stays,
    // and turning the level on, which asks nothing either, changes nothing.
    let lanes_before = view.read_with(cx, |ws, _| lanes(ws));
    assert!(lanes_before.contains(&bare_line));
    toggle(cx, &bare_line);
    wait(cx, "the folder lane's level off", &|ws, _| {
        ws.book
            .v3()
            .unwrap()
            .entry(&bare_line)
            .is_some_and(|e| !e.level)
    });
    view.read_with(cx, |ws, _| {
        assert!(ws.dialog.is_none(), "a lane is never asked about");
        assert!(lanes(ws).contains(&bare_line));
    });
    let raw = lib.observe(&format!("book:{id}")).unwrap().value;
    assert!(
        raw["timeline_views"][&view_id]["lanes"].is_null(),
        "2026-12-04 作者定：视图绑一个层级 — a view keeps no list of lanes"
    );
    assert_eq!(
        raw["timeline_views"][&view_id]["level"],
        serde_json::json!(storylines),
        "the lane comes from the level the view binds"
    );
    toggle(cx, &bare_line);
    wait(cx, "the folder lane's level on", &|ws, _| {
        ws.book
            .v3()
            .unwrap()
            .entry(&bare_line)
            .is_some_and(|e| e.level)
    });
    view.read_with(cx, |ws, _| {
        assert!(ws.dialog.is_none(), "turning it on asks nothing");
        assert_eq!(lanes(ws), lanes_before);
    });

    // Entries assigned to it, nothing living under it: no dialog, and the
    // assignments stay and still count (it still takes entries).
    let members_before = view.read_with(cx, |ws, _| members(ws, &hosts));
    assert_eq!(members_before.len(), 2);
    toggle(cx, &hosts);
    wait(cx, "the host's level off", &|ws, _| {
        ws.book
            .v3()
            .unwrap()
            .entry(&hosts)
            .is_some_and(|e| !e.level)
    });
    view.read_with(cx, |ws, _| {
        assert!(
            ws.dialog.is_none(),
            "assigned entries are never asked about"
        );
        assert_eq!(members(ws, &hosts), members_before);
        assert_eq!(ws.book.v3().unwrap().levels[&hosts].members.len(), 2);
    });

    // Entries living under it at two depths: one sentence, counting all of
    // them. Cancel changes nothing.
    let dialog = ask(cx, &group);
    dialog.read_with(cx, |d, cx| {
        assert_eq!(d.below_count(), 3);
        assert_eq!(d.title_text(cx).as_ref(), "关掉「收纳」的层级？");
        assert_eq!(d.body_text(cx).as_ref(), "下面的 3 个条目会放进最近删除。");
        assert!(!d.has_conflict());
    });
    dialog.update(cx, |d, cx| d.cancel(cx));
    pump(cx);
    view.read_with(cx, |ws, _| {
        assert!(ws.dialog.is_none());
        assert!(ws.book.v3().unwrap().levels.contains_key(&group));
    });
    // An entry lands deep below it while the dialog is open: confirming
    // shows the new number and asks again (no words about it), and turns
    // nothing off.
    let dialog = ask(cx, &group);
    let deeper = create(&inner, "tpl-idea", "后来的");
    dialog.update_in(cx, |d, window, cx| d.confirm(window, cx));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dialog.read_with(cx, |d, _| !d.is_busy() && d.has_conflict()) {
        pump(cx);
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the refresh"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    dialog.read_with(cx, |d, cx| {
        assert_eq!(d.below_count(), 4);
        assert_eq!(d.body_text(cx).as_ref(), "下面的 4 个条目会放进最近删除。");
    });
    assert_eq!(
        call(&lib, "entry.get", json!({"book": id, "id": group}))["level"],
        true,
        "a refreshed dialog turned nothing off"
    );
    view.read_with(cx, |ws, _| assert!(dialog_of(ws).is_some()));
    // Confirmed again: off, everything below it in Recently Deleted, and
    // the notice offers 「撤销」.
    dialog.update_in(cx, |d, window, cx| d.confirm(window, cx));
    wait(cx, "the group off", &|ws, _| {
        !ws.book.v3().unwrap().levels.contains_key(&group)
    });
    wait(cx, "the notice", &|ws, _| {
        ws.toast.as_ref().is_some_and(|t| t.offer.is_some())
    });
    view.read_with(cx, |ws, _| {
        assert!(ws.dialog.is_none());
        let v = ws.book.v3().unwrap();
        assert!(v.entry(&inner).is_none() && v.entry(&deeper).is_none());
        let toast = ws.toast.as_ref().unwrap();
        assert_eq!(toast.text.as_ref(), "关闭层级 · 收纳");
        assert!(!toast.offer.as_ref().unwrap().redo);
    });
    // 「撤销」: on again with everything back; the notice offers 「重做」.
    view.update(cx, |ws, cx| ws.press_toast_offer(cx));
    wait(cx, "the undo", &|ws, _| {
        ws.book.v3().unwrap().levels.contains_key(&group)
    });
    wait(cx, "the redo notice", &|ws, _| {
        ws.toast
            .as_ref()
            .and_then(|t| t.offer.as_ref())
            .is_some_and(|o| o.redo)
    });
    view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        assert_eq!(v.levels[&group].children.len(), 2);
        assert!(v.entry(&deeper).is_some());
        assert_eq!(ws.toast.as_ref().unwrap().text.as_ref(), "关闭层级 · 收纳");
    });

    // Holding nothing: turned off at once, with no dialog.
    toggle(cx, &quiet);
    wait(cx, "the quiet group off", &|ws, _| {
        !ws.book.v3().unwrap().levels.contains_key(&quiet)
    });
    view.read_with(cx, |ws, _| assert!(ws.dialog.is_none()));
}
