use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, Workspace, workspace::FillPlace};
use dr_ui::Appearance;
use dr_view_element_overview::{ElementOverview, PeekMode};
use dr_view_elements::data::v3 as g2_data;
use dr_workspace::{
    Actor, Workspace as Library, WorkspaceOptions,
    commands::v3::entry::{CreateIn as EntryCreateIn, EntryCreate},
};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use serde_json::json;

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        if done(cx) {
            return;
        }
        assert!(Instant::now() < until, "element-overview test timed out");
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn assert_islands_stay_open(
    shell: &Entity<Workspace>,
    overview: &Entity<ElementOverview>,
    cx: &mut VisualTestContext,
) {
    // Run deferred shell actions before checking the real host, not just the
    // islands' entity which can stay alive after its filled column is closed.
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        shell.read_with(cx, |ws, _| ws.is_filled(FillPlace::Left)),
        "naming a relation must keep the islands' filled column open"
    );
    assert!(overview.read_with(cx, |view, _| view.is_ready()));
    assert!(cx.debug_bounds("se-viewport").is_some());
}

fn setup_seed_fixture(
    preset: dr_testkit::seed::Preset,
) -> (tempfile::TempDir, Library, Vec<String>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("test")).expect("store");
    let seed =
        dr_testkit::seed::generate_v3(preset, dr_testkit::seed::DEFAULT_SEED).expect("seed v3");
    let book_ids: Vec<String> = seed.books.iter().map(|b| b.book_id().to_string()).collect();
    seed.write_to(&store).expect("write seed");
    store.rebuild_stale_indexes().expect("rebuild indexes");
    let lib = Library::open(store, WorkspaceOptions::default()).expect("open workspace");
    (dir, lib, book_ids)
}

fn init_test_shell(lib: Library, book_id: String, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(Appearance::Light),
            },
            Services {
                library: Some(lib),
                book: Some(book_id),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
        dr_view_element_overview::init(cx);
    });
}

fn mount_overview(
    shell: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ElementOverview> {
    cx.update(|window, cx| shell.update(cx, |ws, cx| ws.enter_fill(FillPlace::Left, window, cx)));
    wait(cx, |cx| {
        shell.read_with(cx, |ws, _| ws.v3_sidebar.is_some())
    });
    cx.update(|_, cx| {
        let ws = shell.read(cx);
        let v = ws.book.v3().expect("v3 book");
        let tab = v
            .project
            .tabs
            .iter()
            .find(|tab| match &tab.mount {
                dr_workspace::commands::v3::types::TabMount::Entry { entry } => v
                    .levels
                    .get(entry)
                    .is_some_and(|level| level.settings.display == "island"),
                _ => false,
            })
            .expect("seeded island Tab")
            .id
            .clone();
        let sidebar = ws.v3_sidebar.clone().expect("left sidebar");
        sidebar.update(cx, |sidebar, cx| sidebar.choose(&tab, cx));
    });
    wait(cx, |cx| {
        cx.update(|_, cx| {
            dr_view_element_overview::current(cx).is_some_and(|ov| ov.read(cx).is_ready())
        })
    });
    cx.update(|_, cx| dr_view_element_overview::current(cx).expect("mounted ElementOverview"))
}

/// The islands as laid out: which, in what order, how large.
fn island_shapes(view: &ElementOverview) -> Vec<(String, usize, usize, usize)> {
    view.island_models()
        .iter()
        .map(|m| {
            (
                m.island_id.clone(),
                m.width_cells,
                m.height_cells,
                m.total_elements,
            )
        })
        .collect()
}

/// 2026-12-06 作者定: the filled left column's 「关系」 is gone; an element
/// Tab fills with the islands, laid out alike on two identical stores, and
/// each book keeps its own.
#[gpui::test]
fn islands_open_by_default_alike_and_each_book_keeps_its_own(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    cx_a.executor().allow_parking();
    cx_b.executor().allow_parking();

    let (_dir_a, lib_a, books_a) = setup_seed_fixture(dr_testkit::seed::Preset::Showcase);
    let (_dir_b, lib_b, books_b) = setup_seed_fixture(dr_testkit::seed::Preset::Showcase);
    assert!(
        books_a.len() >= 2,
        "showcase preset carries at least two books"
    );
    assert_eq!(books_a[0], books_b[0]);

    init_test_shell(lib_a.clone(), books_a[0].clone(), cx_a);
    let (shell_a, vcx_a) = cx_a.add_window_view(Workspace::new);
    wait(vcx_a, |cx| {
        shell_a.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov_a = mount_overview(&shell_a, vcx_a);

    // 1. The filled Tab opens on the islands with the elements and their
    //    co-occurrences.
    let shapes_a = vcx_a.update(|_, cx| {
        let v = ov_a.read(cx);
        assert!(!v.elements().is_empty());
        assert!(!v.island_models().is_empty());
        assert!(!v.cooccurrences().mentions.is_empty());
        island_shapes(v)
    });

    // 2. Fresh open on an independent identical store yields bitwise-identical settled coordinates.
    init_test_shell(lib_b, books_b[0].clone(), cx_b);
    let (shell_b, vcx_b) = cx_b.add_window_view(Workspace::new);
    wait(vcx_b, |cx| {
        shell_b.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov_b = mount_overview(&shell_b, vcx_b);
    let shapes_b = vcx_b.update(|_, cx| island_shapes(ov_b.read(cx)));
    assert_eq!(shapes_a, shapes_b);

    // 3. The left Tab's Island choice is in local layout and survives a reopen.
    vcx_a.update(|_, cx| {
        let sidebar = shell_a.read(cx).v3_sidebar.clone().unwrap();
        sidebar.update(cx, |v, cx| {
            v.choose_fill_layout(dr_shell::v3::tab_fill::FillLayout::Island, cx);
        });
    });
    vcx_a.update(|window, cx| {
        shell_a.update(cx, |ws, cx| {
            assert!(
                ws.layout()
                    .tab_fill_layouts
                    .values()
                    .any(|layout| *layout == dr_shell::v3::tab_fill::FillLayout::Island)
            );
            ws.store_layout(cx);
            ws.exit_fill(window, cx);
        });
    });
    let ov_a_reopened = mount_overview(&shell_a, vcx_a);
    vcx_a.update(|_, cx| assert!(ov_a_reopened.read(cx).is_ready()));

    // 4. Switching to Book 1 isolates memory: the filled Tab for
    // Book 1 starts on Book 1's islands with nothing focused. Opening
    // a book exits fill, and the overview kept for Book 0 follows
    // nothing while it is not shown, so Book 1 gets one of its own.
    let book_1 = books_a[1].clone();
    vcx_a.update(|window, cx| {
        ov_a_reopened.update(cx, |v, cx| {
            let first = v.elements()[0].id.clone();
            v.focus_element(Some(first), window, cx);
        });
        shell_a.update(cx, |ws, cx| ws.open_book(&book_1, window, cx));
    });
    wait(vcx_a, |cx| {
        shell_a.read_with(cx, |ws, _| {
            ws.book_id == book_1 && ws.book.v3().is_some() && ws.book_memory_ready()
        })
    });
    let ov_book_1 = mount_overview(&shell_a, vcx_a);
    assert_ne!(ov_book_1, ov_a_reopened);
    vcx_a.update(|_, cx| {
        assert!(!ov_book_1.read(cx).island_models().is_empty());
        assert_eq!(ov_book_1.read(cx).focused_element(), None);
        assert!(!ov_book_1.read(cx).peek().read(cx).is_open());
    });
}

#[gpui::test]
fn focus_peek_sheet_entry_page_and_release_barrier(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book_id = books[0].clone();

    init_test_shell(lib, book_id, cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });

    let ov = mount_overview(&shell, vcx);
    let target_el = vcx.update(|_, cx| ov.read(cx).elements()[0].id.clone());

    vcx.update(|window, cx| {
        ov.update(cx, |v, cx| {
            v.focus_element(Some(target_el.clone()), window, cx);
        });
    });
    // 2026-12-09: focusing an element opens the temporary editor sheet directly
    // (skipping the intermediate small peek card) and mounts real G1 `EntryPage`.
    wait(vcx, |cx| {
        ov.read_with(cx, |v, cx| v.island_sheet_active(cx))
    });
    vcx.update(|_, cx| {
        let v = ov.read(cx);
        assert_eq!(v.focused_element(), Some(target_el.as_str()));
        assert_eq!(v.island_mode(cx), PeekMode::Sheet);
        assert!(v.island_sheet_active(cx));
    });

    // Run `dr_shell::library::replace`: `before_release` drops `island_sheet` so no open
    // `DocHandle` blocks replacement, and `after_release` rebinds cleanly.
    let dir_repl = tempfile::tempdir().expect("replacement dir");
    let repl_path = dir_repl.path().to_path_buf();
    let seed_repl = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .expect("seed repl");
    let replaced = std::rc::Rc::new(std::cell::Cell::new(false));
    let replaced_done = replaced.clone();
    vcx.update(|_, cx| {
        dr_shell::library::replace(
            cx,
            move |_, options| {
                let s = dr_store::Library::open(&repl_path, options).map_err(|e| e.to_string())?;
                seed_repl.write_to(&s).map_err(|e| e.to_string())?;
                Ok(s)
            },
            move |res, _| {
                assert!(res.is_ok(), "library replacement failed: {res:?}");
                replaced_done.set(true);
            },
        );
    });
    wait(vcx, |_| replaced.get());
    wait(vcx, |cx| ov.read_with(cx, |v, _| v.is_ready()));
}

#[gpui::test]
fn drag_drop_onto_island_reuses_g2_prepare_drop_and_supports_undo(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book_id = books[0].clone();

    init_test_shell(lib.clone(), book_id.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });

    // Find the elements root and a level template in canonical v3, then create:
    // 1) an `accept: true` category island (`阵营`), and
    // 2) an `accept: false` resident category island (`器物归档`) with `allow: []`.
    let (elements_root, level_tpl) = vcx.update(|_, cx| {
        let v3 = shell.read(cx).book.v3().expect("v3 book");
        let root_id = v3
            .entries
            .iter()
            .find(|e| {
                e.deleted_at.is_none()
                    && v3
                        .levels
                        .get(&e.id)
                        .is_some_and(|l| l.settings.display == "island")
            })
            .map(|e| e.id.clone())
            .expect("island display root");
        let existing_cat = v3
            .entries
            .iter()
            .find(|e| {
                e.deleted_at.is_none()
                    && e.parent.as_deref() == Some(root_id.as_str())
                    && v3.levels.contains_key(&e.id)
            })
            .expect("category level under island root");
        (Some(root_id), existing_cat.template.clone())
    });

    let accept_level = lib
        .run::<EntryCreate>(
            &Actor::User,
            EntryCreateIn {
                book: book_id.clone(),
                title: "阵营".into(),
                mark: None,
                parent: elements_root.clone(),
                host: None,
                template: level_tpl.clone(),
                level: None,
                bodies: BTreeMap::new(),
                looks: BTreeMap::new(),
                auto_link: None,
                place: None,
            },
        )
        .expect("create accept category")
        .output
        .id;
    let book_snap = dr_shell::book::Book::load(&lib, &book_id).expect("book snap");
    g2_data::prepare_override(&book_snap, &accept_level, "accept", Some(json!(true)))
        .and_then(|m| m.commit(&lib))
        .expect("set accept=true");

    let move_level = lib
        .run::<EntryCreate>(
            &Actor::User,
            EntryCreateIn {
                book: book_id.clone(),
                title: "器物归档".into(),
                mark: None,
                parent: elements_root,
                host: None,
                template: level_tpl,
                level: None,
                bodies: BTreeMap::new(),
                looks: BTreeMap::new(),
                auto_link: None,
                place: None,
            },
        )
        .expect("create move category")
        .output
        .id;
    let book_snap = dr_shell::book::Book::load(&lib, &book_id).expect("book snap");
    g2_data::prepare_override(&book_snap, &move_level, "accept", Some(json!(false)))
        .and_then(|m| m.commit(&lib))
        .expect("set accept=false");

    // A drop onto an island starts with a visible Island card. Relations
    // also contains organising entries that only appear as graph endpoints.
    mount_overview(&shell, vcx);
    vcx.update(|_, cx| {
        let sidebar = shell.read(cx).v3_sidebar.clone().unwrap();
        sidebar.update(cx, |sidebar, cx| {
            sidebar.choose_fill_layout(dr_shell::v3::tab_fill::FillLayout::Island, cx);
        });
    });
    wait(vcx, |cx| {
        cx.update(|_, cx| {
            dr_view_element_overview::current(cx).is_some_and(|view| view.read(cx).is_ready())
        })
    });
    let ov =
        vcx.update(|_, cx| dr_view_element_overview::current(cx).expect("mounted Island view"));
    vcx.update(|_, cx| {
        ov.update(cx, |v, cx| v.sync_workspace_book(cx));
    });
    let (el_id, orig_home) = vcx.update(|_, cx| {
        let el = &ov.read(cx).elements()[0];
        (el.id.clone(), el.home_island_id.clone())
    });

    // 1. Drop with ⌥ onto an island whose category takes entries in and from
    //    elsewhere -> adds membership while preserving `orig_home` (without ⌥
    //    it would move in, kernel-v5 §16 「挂名」).
    let added = vcx.update(|_, cx| {
        ov.update(cx, |v, cx| {
            v.drop_element_onto_island(&el_id, &accept_level, true, cx)
        })
    });
    assert!(added, "drop onto accept:true island should succeed");
    vcx.update(|_, cx| {
        let v = ov.read(cx);
        let el = v
            .elements()
            .iter()
            .find(|e| e.id == el_id)
            .expect("element");
        assert_eq!(el.home_island_id, orig_home, "residence preserved");
        let accept_island = v
            .island_models()
            .iter()
            .find(|m| m.creation_level_id.as_deref() == Some(accept_level.as_str()))
            .expect("accept island");
        assert!(
            accept_island
                .groups
                .iter()
                .any(|g| g.items.iter().any(|i| i.id == el_id)),
            "accepted island lists dropped member"
        );
    });

    // Nothing was wrong so far: nothing was said.
    assert!(shell.read_with(vcx, |ws, _| ws.toast.is_none()));

    // Undo reverts membership cleanly.
    assert!(lib.undo(&Actor::User).expect("undo membership").is_some());
    vcx.update(|_, cx| {
        ov.update(cx, |v, cx| v.sync_workspace_book(cx));
    });

    // 2. Drop onto `accept: false` category -> moves residence, and `undo` restores `orig_home`.
    let moved = vcx.update(|_, cx| {
        ov.update(cx, |v, cx| {
            v.drop_element_onto_island(&el_id, &move_level, false, cx)
        })
    });
    assert!(
        moved,
        "drop onto accept:false category should move residence"
    );
    vcx.update(|_, cx| {
        let v = ov.read(cx);
        let el = v
            .elements()
            .iter()
            .find(|e| e.id == el_id)
            .expect("element");
        assert_eq!(el.home_island_id, move_level);
    });
    assert!(lib.undo(&Actor::User).expect("undo move").is_some());
    vcx.update(|_, cx| {
        ov.update(cx, |v, cx| v.sync_workspace_book(cx));
        let v = ov.read(cx);
        let el = v
            .elements()
            .iter()
            .find(|e| e.id == el_id)
            .expect("element");
        assert_eq!(el.home_island_id, orig_home);
    });

    // 3. A move that could not be stored is said (TRL-049): the entry goes
    //    back to its island, and nothing told the author why.
    //    Here the island was deleted elsewhere since the view read it.
    lib.call(
        &Actor::User,
        "entry.trash",
        serde_json::json!({"book": book_id, "id": move_level}),
    )
    .expect("trash the island");
    let moved = vcx.update(|_, cx| {
        ov.update(cx, |v, cx| {
            v.drop_element_onto_island(&el_id, &move_level, false, cx)
        })
    });
    assert!(!moved);
    let said = vcx.update(|_, cx| dr_shell::strings::t(cx, dr_i18n::keys::common::SAVE_FAILED));
    assert_eq!(
        shell.read_with(vcx, |ws, _| ws.toast.as_ref().map(|t| t.text.clone())),
        Some(said)
    );
}

#[gpui::test]
fn islands_expand_a_relation_row_to_one_curve_per_pair(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book_id = books[0].clone();
    let entries =
        dr_testkit::seed::acceptance::entries_by_template(&lib, &book_id, "tpl-character");
    let [a, b, c] = [0, 1, 2].map(|n| entries[n]["id"].as_str().unwrap().to_owned());
    let call =
        |name, input| lib.call(&dr_workspace::Actor::User, name, input).unwrap()["output"].clone();
    let made = call(
        "relation_row.create_pair",
        serde_json::json!({
            "book":book_id,"left":a,"right":b,"new_type":{"name":"同盟契约","direction":"symmetric"},
        }),
    );
    call(
        "relation_row.add_entry",
        serde_json::json!({"book":book_id,"id":made["id"],"side":"right","entry":c}),
    );
    init_test_shell(lib, book_id, cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    vcx.update(|_, cx| {
        let v = ov.read(cx);
        let pairs: Vec<_> = v
            .relations()
            .iter()
            .filter(|r| r.relation_type == made["relation_type"].as_str().unwrap())
            .map(|r| {
                assert!(!r.directed);
                (r.from.as_str(), r.to.as_str())
            })
            .collect();
        assert_eq!(pairs.len(), 2);
        assert!(pairs.contains(&(a.as_str(), b.as_str())));
        assert!(pairs.contains(&(a.as_str(), c.as_str())));
    });
    // The curves drawn follow the kind being hidden and shown again, though
    // they are kept from frame to frame (r1206 P2).
    let kind = made["relation_type"].as_str().unwrap().to_owned();
    let drawn = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let ink = dr_ui::tokens::Palette::LIGHT.ink(2);
            ov.read(cx)
                .relation_curves(ink)
                .iter()
                .filter(|c| c.relation_type_id == kind)
                .count()
        })
    };
    assert_eq!(drawn(vcx), 2);
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.toggle_relation_type(&kind, cx)));
    assert_eq!(drawn(vcx), 0, "hidden");
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.toggle_relation_type(&kind, cx)));
    assert_eq!(drawn(vcx), 2, "shown again");
}

/// A Tab keeps its canvas while fill is closed. A kept canvas
/// that is not on screen does not follow the book: nothing is read again for
/// it until the filled Tab shows it, and then it catches up in one step.
#[gpui::test]
fn a_closed_overview_does_not_follow_the_book_and_catches_up_when_shown(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Lite);
    let book_id = books[0].clone();

    init_test_shell(lib.clone(), book_id.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);

    // An element as the overview shows it, to make a sibling of.
    let (count, parent, template) = vcx.update(|_, cx| {
        let v = ov.read(cx);
        let shown = v.elements()[0].id.clone();
        let v3 = shell.read(cx).book.v3().expect("v3 book");
        let entry = v3
            .entries
            .iter()
            .find(|e| e.id == shown)
            .expect("shown element");
        (
            v.elements().len(),
            entry.parent.clone(),
            entry.template.clone(),
        )
    });

    vcx.update(|window, cx| {
        shell.update(cx, |ws, cx| ws.exit_fill(window, cx));
    });
    vcx.run_until_parked();

    let added = lib
        .run::<EntryCreate>(
            &Actor::User,
            EntryCreateIn {
                book: book_id,
                title: "离屏时新建的要素".into(),
                mark: None,
                parent,
                host: None,
                template,
                level: None,
                bodies: BTreeMap::new(),
                looks: BTreeMap::new(),
                auto_link: None,
                place: None,
            },
        )
        .expect("create an element while fill is closed")
        .output
        .id;

    // The shell has the new book; the closed overview still holds the old one.
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| {
            ws.book
                .v3()
                .is_some_and(|v3| v3.entries.iter().any(|e| e.id == added))
        })
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let v = ov.read(cx);
        assert_eq!(v.elements().len(), count);
        assert!(v.elements().iter().all(|e| e.id != added));
    });

    // Shown again, the same overview reads the book once and has it.
    let reopened = mount_overview(&shell, vcx);
    assert_eq!(reopened, ov);
    wait(vcx, |cx| {
        ov.read_with(cx, |v, _| v.elements().iter().any(|e| e.id == added))
    });
    vcx.update(|_, cx| assert_eq!(ov.read(cx).elements().len(), count + 1));
}

#[gpui::test]
#[ignore = "release reference benchmark over Preset::Heavy (~300 elements, ~1.65M chars)"]
fn heavy_seed_reference_timings(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Heavy);
    let book_id = books[0].clone();

    init_test_shell(lib, book_id, cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });

    let t_open = Instant::now();
    let ov = mount_overview(&shell, vcx);
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;
    let t_frame = Instant::now();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let first_frame_ms = t_frame.elapsed().as_secs_f64() * 1000.0;

    let (el_count, pair_count, first_id) = vcx.update(|_, cx| {
        let v = ov.read(cx);
        (
            v.elements().len(),
            v.cooccurrences().pairs.len(),
            v.elements()[0].id.clone(),
        )
    });

    let mut frame_ms = Vec::with_capacity(20);
    for step in 0..20 {
        let t_f = Instant::now();
        vcx.update(|window, cx| {
            ov.update(cx, |v, cx| {
                v.set_zoom(0.75 + (step as f32) * 0.02, cx);
            });
            window.draw(cx).clear(cx);
        });
        frame_ms.push(t_f.elapsed().as_secs_f64() * 1000.0);
    }
    frame_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p50_draw_ms = frame_ms[frame_ms.len() / 2];
    let p95_draw_ms = frame_ms[(frame_ms.len() * 95) / 100];

    let t_card = Instant::now();
    vcx.update(|window, cx| {
        ov.update(cx, |v, cx| {
            v.focus_element(Some(first_id.clone()), window, cx)
        });
        window.draw(cx).clear(cx);
    });
    let card_ms = t_card.elapsed().as_secs_f64() * 1000.0;

    eprintln!(
        "[m22-heavy-reference] elements={el_count} cooccurrence_pairs={pair_count} first_frame_ms={first_frame_ms:.2} open_first_frame_ms={open_ms:.2} draw_p50_ms={p50_draw_ms:.2} draw_p95_ms={p95_draw_ms:.2} card_first_frame_ms={card_ms:.2}"
    );
}

#[gpui::test]
fn shift_pair_reuses_the_named_row_and_duplicate_adds_no_undo_step(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book = books[0].clone();
    let entries = dr_testkit::seed::acceptance::entries_by_template(&lib, &book, "tpl-character");
    let [a, b, c] = [0, 1, 2].map(|i| entries[i]["id"].as_str().unwrap().to_owned());
    let original = lib.call(&Actor::User, "relation_row.create_pair", json!({
        "book":book,"left":a,"right":b,"new_type":{"name":"Graph Mentor","direction":"directed"}
    })).unwrap()["output"].clone();
    init_test_shell(lib.clone(), book.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    for _ in 0..2 {
        // ⇧ and a click on two island cards, as the cards' own click does.
        vcx.update(|window, cx| {
            ov.update(cx, |v, cx| {
                v.click_entity("entry", &a, true, window, cx);
                v.click_entity("entry", &c, true, window, cx);
            })
        });
        let row = vcx.update(|window, cx| {
            ov.update(cx, |v, cx| {
                assert_eq!(v.relation_draft().unwrap().target, c);
                v.set_relation_name("  graph mentor  ", cx);
                v.cycle_relation_direction(cx);
                v.cycle_relation_direction(cx);
                assert_eq!(
                    v.relation_draft().unwrap().direction,
                    dr_view_element_overview::view::PairDirection::Forward
                );
                v.confirm_relation(window, cx).expect("pair committed")
            })
        });
        assert_eq!(row, original["id"].as_str().unwrap());
        assert_islands_stay_open(&shell, &ov, vcx);
        wait(vcx, |cx| {
            ov.read_with(cx, |view, _| {
                view.relations().iter().any(|r| {
                    r.relation_type == original["relation_type"].as_str().unwrap()
                        && r.from == a
                        && r.to == c
                })
            })
        });
    }
    let read = || {
        lib.call(&Actor::User, "relation_type.list", json!({"book":book}))
            .unwrap()["output"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == original["relation_type"])
            .unwrap()
            .clone()
    };
    assert_eq!(read()["rows"][0]["right"].as_array().unwrap().len(), 2);
    lib.undo(&Actor::User)
        .unwrap()
        .expect("one added pair to undo");
    assert_eq!(read()["rows"][0]["right"], json!([b]));
}

#[gpui::test]
fn shift_pair_direction_enter_submits_and_failed_write_keeps_draft(cx: &mut TestAppContext) {
    use dr_view_element_overview::view::PairDirection;
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book = books[0].clone();
    let entries = dr_testkit::seed::acceptance::entries_by_template(&lib, &book, "tpl-character");
    let [a, b] = [0, 1].map(|i| entries[i]["id"].as_str().unwrap().to_owned());
    init_test_shell(lib.clone(), book.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    let begin = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            ov.update(cx, |v, cx| {
                v.click_entity("entry", &a, true, window, cx);
                v.click_entity("entry", &a, true, window, cx);
                assert!(v.relation_draft().is_none(), "self-pair never opens");
                v.click_entity("entry", &b, true, window, cx);
            })
        })
    };
    begin(vcx);
    vcx.simulate_keystrokes("escape");
    assert!(ov.read_with(vcx, |v, _| v.relation_draft().is_none()));
    assert!(
        shell.read_with(vcx, |ws, _| ws.is_filled(FillPlace::Left)),
        "Esc closes the draft before exiting fill"
    );
    begin(vcx);
    vcx.simulate_keystrokes("enter");
    assert!(
        ov.read_with(vcx, |v, _| v.relation_draft().is_some()),
        "Enter with an empty name keeps the composer open"
    );
    vcx.update(|_, cx| {
        ov.update(cx, |v, cx| {
            v.set_relation_name("Graph Reversed", cx);
            v.cycle_relation_direction(cx);
            assert_eq!(
                v.relation_draft().unwrap().direction,
                PairDirection::Reverse
            );
        })
    });
    let list = || {
        lib.call(&Actor::User, "relation_type.list", json!({"book":book}))
            .unwrap()["output"]
            .as_array()
            .unwrap()
            .clone()
    };
    assert!(!list().iter().any(|r| r["name"] == "Graph Reversed"));
    vcx.simulate_keystrokes("enter");
    wait(vcx, |cx| {
        ov.read_with(cx, |v, _| v.relation_draft().is_none())
    });
    assert_islands_stay_open(&shell, &ov, vcx);
    let rows = list();
    let made = rows.iter().find(|r| r["name"] == "Graph Reversed").unwrap();
    assert_eq!(made["direction"], "directed");
    assert_eq!(made["rows"][0]["left"], json!([b]));
    assert_eq!(made["rows"][0]["right"], json!([a]));
    lib.undo(&Actor::User)
        .unwrap()
        .expect("one edit creates both name and pair");
    assert!(!list().iter().any(|r| r["name"] == "Graph Reversed"));
    begin(vcx);
    vcx.update(|_, cx| {
        ov.update(cx, |v, cx| {
            v.set_relation_name("Graph Symmetric", cx);
            v.cycle_relation_direction(cx);
            v.cycle_relation_direction(cx);
            assert_eq!(v.relation_draft().unwrap().direction, PairDirection::Both);
        })
    });
    wait(vcx, |cx| cx.debug_bounds("se-relation-create").is_some());
    let at = vcx.debug_bounds("se-relation-create").unwrap().center();
    vcx.simulate_mouse_move(at, None, gpui::Modifiers::default());
    vcx.simulate_click(at, gpui::Modifiers::default());
    wait(vcx, |cx| {
        ov.read_with(cx, |v, _| v.relation_draft().is_none())
    });
    assert_eq!(
        list()
            .iter()
            .find(|r| r["name"] == "Graph Symmetric")
            .unwrap()["direction"],
        "symmetric"
    );
    lib.undo(&Actor::User)
        .unwrap()
        .expect("undo symmetric relation in one step");
    assert!(!list().iter().any(|r| r["name"] == "Graph Symmetric"));
    begin(vcx);
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.set_relation_name("Graph Failed", cx)));
    lib.call(&Actor::User, "entry.trash", json!({"book":book,"id":b}))
        .unwrap();
    // Deliberately keep the UI snapshot: the command must reject a now-deleted endpoint.
    vcx.update(|window, cx| {
        ov.update(cx, |v, cx| {
            assert!(v.confirm_relation(window, cx).is_none());
            assert!(v.relation_error());
            assert_eq!(v.relation_draft().unwrap().name, "Graph Failed");
            assert_eq!(v.relation_draft().unwrap().target, b);
        })
    });
}

#[gpui::test]
fn symmetric_reuse_locks_direction_and_peek_excludes_same_side_members(cx: &mut TestAppContext) {
    use dr_view_element_overview::view::PairDirection;
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book = books[0].clone();
    let entries = dr_testkit::seed::acceptance::entries_by_template(&lib, &book, "tpl-character");
    let [a, b, c] = [0, 1, 2].map(|i| entries[i]["id"].as_str().unwrap().to_owned());
    let made = lib
        .call(
            &Actor::User,
            "relation_row.create_pair",
            json!({"book":book,"left":a,"right":b,
        "new_type":{"name":"Graph Allies","direction":"symmetric"}}),
        )
        .unwrap()["output"]
        .clone();
    lib.call(
        &Actor::User,
        "relation_row.add_entry",
        json!({"book":book,"id":made["id"],"side":"right","entry":c}),
    )
    .unwrap();
    init_test_shell(lib, book, cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    vcx.update(|window, cx| {
        ov.update(cx, |v, cx| v.focus_element(Some(b.clone()), window, cx));
        let peers = ov
            .read(cx)
            .peek()
            .read(cx)
            .facts()
            .expect("the card is open")
            .relations
            .clone();
        let own: Vec<_> = peers
            .iter()
            .filter(|r| r.relation == made["relation_type"].as_str().unwrap())
            .collect();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].other, a);
        assert_eq!(own[0].name, "Graph Allies");
        assert_eq!(own[0].direction, PairDirection::Both);
        ov.update(cx, |v, cx| {
            v.click_entity("entry", &b, true, window, cx);
            v.click_entity("entry", &a, true, window, cx);
            v.set_relation_name("Graph Allies", cx);
            v.cycle_relation_direction(cx);
            assert_eq!(v.relation_draft().unwrap().direction, PairDirection::Both);
            assert_eq!(
                v.confirm_relation(window, cx).unwrap(),
                made["id"].as_str().unwrap()
            );
            v.focus_element(Some(b.clone()), window, cx);
        })
    });
    assert_islands_stay_open(&shell, &ov, vcx);
    wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_some());
    vcx.update(|_, cx| {
        let peers = ov
            .read(cx)
            .peek()
            .read(cx)
            .facts()
            .expect("the sheet is open")
            .relations
            .clone();
        assert!(
            peers
                .iter()
                .any(|r| r.other == a && r.name == "Graph Allies")
        );
    });
}

/// r1206 (the author: the islands' card needs no 「Only this」, and the
/// wheel in the card passed through to the canvas): the shared card has no
/// 「Only this」, and the wheel over the card or the sheet stays with them,
/// while over the canvas it pans.
#[gpui::test]
fn the_card_has_no_only_this_and_keeps_the_wheel_from_the_canvas(cx: &mut TestAppContext) {
    use gpui::{Modifiers, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px};
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
    });
    let first = vcx.update(|_, cx| ov.read(cx).elements()[0].id.clone());
    vcx.update(|window, cx| ov.update(cx, |v, cx| v.focus_element(Some(first), window, cx)));
    wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_some());
    assert!(
        vcx.debug_bounds("se-detail-isolate").is_none(),
        "the sheet has no 「Only this」"
    );
    assert!(
        vcx.debug_bounds("peek-card").is_none(),
        "direct-to-sheet skips the small card"
    );
    let wheel = |vcx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        vcx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-90.0))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    };
    let before = ov.read_with(vcx, |v, _| v.pan());
    let sheet = vcx.debug_bounds("peek-sheet").unwrap();
    wheel(vcx, sheet.center());
    assert_eq!(
        ov.read_with(vcx, |v, _| v.pan()),
        before,
        "the sheet keeps the wheel"
    );
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.close_island(cx)));
    vcx.run_until_parked();
    let viewport = vcx.debug_bounds("se-viewport").unwrap();
    wheel(
        vcx,
        point(viewport.origin.x + px(12.0), viewport.center().y),
    );
    assert_ne!(
        ov.read_with(vcx, |v, _| v.pan()),
        before,
        "off the card the canvas pans"
    );
}

/// r1206 (the supervisor's look at the merged main): with Inter the card's
/// head crushed 「Charles Bingley」 to 「Charles…」 beside its count and
/// 「Close」, and 「Create relation from this element」 ran past the card's
/// right edge. The name now has its row to itself, the count sits on the
/// line below, the action reads 「New relation」 and every action stays
/// inside the card.
#[gpui::test]
fn the_card_gives_the_name_its_row_and_keeps_its_actions_inside(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
    });
    let first = vcx.update(|_, cx| ov.read(cx).elements()[0].id.clone());
    vcx.update(|window, cx| ov.update(cx, |v, cx| v.focus_element(Some(first), window, cx)));
    wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_some());
    let sheet = vcx.debug_bounds("peek-sheet").unwrap();
    for id in [
        "se-detail-start-edge",
        "se-sheet-open-tab",
        "se-sheet-close",
    ] {
        let at = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("the action {id}"));
        assert!(
            at.origin.x >= sheet.origin.x
                && at.origin.x + at.size.width <= sheet.origin.x + sheet.size.width,
            "{id} stays inside the sheet: {at:?} in {sheet:?}"
        );
    }
}

/// r1206 R2b (the real window): the legend of lines stands beside the card
/// and beside the sheet, never under them. It stood at fixed offsets from
/// the canvas's right edge, which the 300 wide card overlapped by 16 and
/// the sheet's 560 floor by far more, leaving a sliver of the legend
/// sticking out at the sheet's left.
#[gpui::test]
fn the_legend_stands_beside_the_card_and_the_sheet(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
    });
    let first = vcx.update(|_, cx| ov.read(cx).elements()[0].id.clone());
    vcx.update(|window, cx| ov.update(cx, |v, cx| v.focus_element(Some(first), window, cx)));
    wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_some());
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let sheet = vcx.debug_bounds("peek-sheet").unwrap();
    let legend = vcx.debug_bounds("islands-legend").expect("the legend");
    assert!(
        legend.right() <= sheet.left(),
        "the legend beside the sheet: {legend:?} {sheet:?}"
    );
}

/// 2026-12-23: the canvas gives way to the sheet. A card in what is left of
/// it does not move; one the sheet would have cut off comes out from the edge.
#[gpui::test]
fn the_card_the_sheet_is_open_on_stays_in_the_canvas(cx: &mut TestAppContext) {
    use gpui::{Modifiers, Pixels, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px};
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
    });
    let id = vcx.update(|_, cx| ov.read(cx).elements()[0].id.clone());
    let card: &'static str = Box::leak(format!("se-isles-card-{id}").into_boxed_str());
    wait(vcx, |cx| cx.debug_bounds(card).is_some());
    let whole = vcx.debug_bounds("se-viewport").unwrap();
    let put = |vcx: &mut VisualTestContext, x: Pixels| {
        let dx = x - vcx.debug_bounds(card).unwrap().center().x;
        vcx.simulate_event(ScrollEvent {
            position: point(whole.left() + px(12.0), whole.center().y),
            delta: ScrollDelta::Pixels(point(dx, px(0.0))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        wait(vcx, |cx| {
            (cx.debug_bounds(card).unwrap().center().x - x).abs() < px(1.0)
        });
    };
    let open = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            ov.update(cx, |v, cx| v.focus_element(Some(id.clone()), window, cx))
        });
        wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_some());
        for _ in 0..4 {
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
        }
        (
            vcx.debug_bounds(card).unwrap(),
            vcx.debug_bounds("peek-sheet").unwrap(),
        )
    };
    put(vcx, whole.left() + px(160.0));
    let before = vcx.debug_bounds(card).unwrap();
    let (at, sheet) = open(vcx);
    assert!(
        sheet.left() >= vcx.debug_bounds("se-viewport").unwrap().right() - px(1.0),
        "beside the canvas: {sheet:?}"
    );
    assert!(
        (at.center().x - before.center().x).abs() < px(1.0),
        "{before:?} → {at:?}"
    );
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.close_island(cx)));
    wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_none());
    put(vcx, whole.right() - px(120.0));
    let far = vcx.debug_bounds(card).unwrap();
    let (at, sheet) = open(vcx);
    assert!(
        at.right() <= sheet.left() && at.left() >= whole.left(),
        "out from the edge: {at:?} {sheet:?}"
    );
    // Closed, the canvas is back where it was.
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.close_island(cx)));
    wait(vcx, |cx| {
        cx.debug_bounds("peek-sheet").is_none()
            && (cx.debug_bounds(card).unwrap().center().x - far.center().x).abs() < px(1.0)
    });
}

/// r1206 (the author: the islands' 「Find element」 field sat askew): the
/// field is one frame of its own, level with the buttons beside it and no
/// taller than they are — before, a 26px bordered wrapper held a 30px
/// field, so the field stuck out of its own frame.
#[gpui::test]
fn the_find_field_sits_level_with_the_buttons_beside_it(cx: &mut TestAppContext) {
    use gpui::px;
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
            && cx.debug_bounds("se-find").is_some()
            && cx.debug_bounds("se-reset-btn").is_some()
    });
    let find = vcx.debug_bounds("se-find").unwrap();
    let reset = vcx.debug_bounds("se-reset-btn").unwrap();
    assert!(
        (find.center().y - reset.center().y).abs() <= px(0.5),
        "level: {find:?} {reset:?}"
    );
    assert!(
        find.size.height <= reset.size.height,
        "no taller than the buttons: {find:?} {reset:?}"
    );
}

/// The built-in *Pride and Prejudice* sample's 「全部」 Tab drawn as islands
/// on the filled left column, as the app shows it: its 「要素」 island has
/// its elements in named groups (Characters, Places, …).
fn sample_islands(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<ElementOverview>,
    &mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("test")).expect("store");
    let book = dr_testkit::samples::pride_and_prejudice_v3().expect("sample");
    dr_testkit::seed::write_book_v3(&store, &book).expect("write sample");
    store.rebuild_stale_indexes().expect("rebuild indexes");
    let lib = Library::open(store, WorkspaceOptions::default()).expect("open workspace");
    init_test_shell(lib, book.book_id().to_string(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    vcx.update(|window, cx| shell.update(cx, |ws, cx| ws.enter_fill(FillPlace::Left, window, cx)));
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.v3_sidebar.is_some())
    });
    vcx.update(|_, cx| {
        let ws = shell.read(cx);
        let v = ws.book.v3().expect("v3 book");
        let all = v
            .project
            .tabs
            .iter()
            .find(|tab| matches!(tab.mount, dr_workspace::commands::v3::types::TabMount::Root))
            .expect("the 「全部」 Tab")
            .id
            .clone();
        let sidebar = ws.v3_sidebar.clone().expect("left sidebar");
        sidebar.update(cx, |sidebar, cx| {
            sidebar.choose(&all, cx);
            sidebar.choose_fill_layout(dr_shell::v3::tab_fill::FillLayout::Island, cx);
        });
    });
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
            && cx.update(|_, cx| {
                dr_view_element_overview::current(cx).is_some_and(|ov| ov.read(cx).is_ready())
            })
    });
    let ov = vcx.update(|_, cx| dr_view_element_overview::current(cx).expect("the islands"));
    (dir, ov, vcx)
}

/// The islands of the tiny seed and empty ones of ours, named `titles`,
/// drawn on the filled left column.
fn islands_with<'a>(
    titles: &[&str],
    cx: &'a mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<ElementOverview>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let (dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book_id = books[0].clone();
    init_test_shell(lib.clone(), book_id.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let (root, template) = vcx.update(|_, cx| {
        let v3 = shell.read(cx).book.v3().expect("v3 book");
        let root = v3
            .entries
            .iter()
            .find(|e| {
                e.deleted_at.is_none()
                    && v3
                        .levels
                        .get(&e.id)
                        .is_some_and(|l| l.settings.display == "island")
            })
            .map(|e| e.id.clone())
            .expect("island display root");
        let template = v3
            .entries
            .iter()
            .find(|e| {
                e.deleted_at.is_none()
                    && e.parent.as_deref() == Some(root.as_str())
                    && v3.levels.contains_key(&e.id)
            })
            .expect("a category level under the root")
            .template
            .clone();
        (root, template)
    });
    for title in titles {
        lib.run::<EntryCreate>(
            &Actor::User,
            EntryCreateIn {
                book: book_id.clone(),
                title: (*title).into(),
                mark: None,
                parent: Some(root.clone()),
                host: None,
                template: template.clone(),
                level: None,
                bodies: BTreeMap::new(),
                looks: BTreeMap::new(),
                auto_link: None,
                place: None,
            },
        )
        .expect("an empty island");
    }
    let ov = mount_overview(&shell, vcx);
    let wanted: Vec<String> = titles.iter().map(|t| (*t).to_owned()).collect();
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
            && cx.update(|_, cx| {
                let v = ov.read(cx);
                wanted
                    .iter()
                    .all(|t| v.island_models().iter().any(|m| &m.title == t))
            })
    });
    (dir, ov, vcx)
}

/// An island's box and its legend's parts as drawn at the overview's zoom.
struct Drawn {
    id: String,
    name: String,
    width_cells: usize,
    total: usize,
    boxed: gpui::Bounds<gpui::Pixels>,
    legend: gpui::Bounds<gpui::Pixels>,
    parts: Vec<(&'static str, gpui::Bounds<gpui::Pixels>)>,
    empty: Option<gpui::Bounds<gpui::Pixels>>,
}

/// The bounds drawn under a debug selector made at run time (the test
/// context takes only `'static` ones).
fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn drawn_at(ov: &Entity<ElementOverview>, zoom: f32, cx: &mut VisualTestContext) -> Vec<Drawn> {
    cx.update(|_, cx| ov.update(cx, |v, cx| v.set_zoom(zoom, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let models: Vec<(String, String, usize, usize)> = cx.update(|_, cx| {
        ov.read(cx)
            .island_models()
            .iter()
            .map(|m| {
                (
                    m.island_id.clone(),
                    m.title.clone(),
                    m.width_cells,
                    m.total_elements,
                )
            })
            .collect()
    });
    models
        .into_iter()
        .filter_map(|(id, name, width_cells, total)| {
            let boxed = bounds(cx, format!("se-category-box-{id}"))?;
            let legend = bounds(cx, format!("se-cat-legend-{id}"))?;
            let parts = [
                ("name", "se-cat-name"),
                ("count", "se-cat-count"),
                ("unpin", "se-cat-unpin"),
                ("new", "se-cat-new-el"),
            ]
            .into_iter()
            .filter_map(|(what, tag)| Some((what, bounds(cx, format!("{tag}-{id}"))?)))
            .collect();
            let empty = bounds(cx, format!("se-cat-empty-{id}"));
            Some(Drawn {
                id,
                name,
                width_cells,
                total,
                boxed,
                legend,
                parts,
                empty,
            })
        })
        .collect()
}

/// The name, the count, the × and the + of a legend: where the last ends.
fn legend_end(d: &Drawn) -> Option<f32> {
    d.parts
        .iter()
        .map(|(_, b)| f32::from(b.right()))
        .reduce(f32::max)
}

const FAR_NAMES: [&str; 3] = ["文本素材与旁注", "Supporting characters", "故事线"];

/// r1206 FH (the author, 2026-12-06, 「都修」): zoomed far out, an island's
/// legend (its name, count, × and +, drawn at one size at any zoom) ran
/// into the next island, so two names lay one on the other. It keeps to its
/// own island's column now: what does not fit gives way, the + and × first,
/// then the count, then the name is cut, and never past the next island.
#[gpui::test]
fn zoomed_far_out_an_islands_legend_keeps_off_its_neighbours(cx: &mut TestAppContext) {
    let (_dir, ov, vcx) = islands_with(&FAR_NAMES, cx);
    let mut beside = 0;
    for zoom in [0.4, 0.45, 0.5, 0.6] {
        let drawn = drawn_at(&ov, zoom, vcx);
        assert!(
            FAR_NAMES.iter().all(|t| drawn.iter().any(|d| d.name == *t)),
            "{zoom}: our islands are drawn"
        );
        for a in &drawn {
            let Some(end) = legend_end(a) else {
                continue;
            };
            let column = f32::from(a.boxed.left())
                + a.width_cells as f32 * dr_view_element_overview::CELL_W * zoom;
            assert!(
                end <= column - 2.5,
                "{zoom}: 「{}」's legend ends inside its column: {end} past {column} ({:?})",
                a.name,
                a.parts
            );
            for b in &drawn {
                if a.id == b.id {
                    continue;
                }
                let level = b.boxed.top() < a.legend.bottom() && b.boxed.bottom() > a.legend.top();
                if level && b.boxed.left() > a.boxed.left() {
                    beside += 1;
                    assert!(
                        end <= f32::from(b.boxed.left()),
                        "{zoom}: 「{}」's legend runs into 「{}」: {end} past {:?}",
                        a.name,
                        b.name,
                        b.boxed
                    );
                }
                for (_, pa) in &a.parts {
                    for (_, pb) in &b.parts {
                        assert!(
                            !pa.intersects(pb),
                            "{zoom}: 「{}」 and 「{}」 lie one on the other: {pa:?} {pb:?}",
                            a.name,
                            b.name
                        );
                    }
                }
            }
        }
    }
    assert!(beside > 0, "some islands stand side by side");
}

/// r1206 FH: at the islands' usual zoom (`reset` caps it at 0.9) every
/// name is whole, and a legend with a name of a usual length is as it was:
/// its count and its + (as at the largest zoom) beside it. Only a name as
/// long as 「Supporting characters」 on a two-cell island lets them go.
#[gpui::test]
fn at_the_usual_zoom_an_islands_name_is_whole(cx: &mut TestAppContext) {
    let (_dir, ov, vcx) = islands_with(&FAR_NAMES, cx);
    let long = "Supporting characters";
    let with_plus: Vec<String> = drawn_at(&ov, 2.0, vcx)
        .into_iter()
        .filter(|d| d.parts.iter().any(|(what, _)| *what == "new"))
        .map(|d| d.id)
        .collect();
    assert!(!with_plus.is_empty(), "some islands take a new element");
    let drawn = drawn_at(&ov, 0.9, vcx);
    assert!(!drawn.is_empty());
    for d in &drawn {
        let name = d
            .parts
            .iter()
            .find(|(what, _)| *what == "name")
            .unwrap_or_else(|| panic!("「{}」 shows its name", d.name))
            .1;
        let whole = vcx.update(|window, _| {
            let text = gpui::SharedString::from(d.name.clone());
            let run = gpui::TextRun {
                len: text.len(),
                font: dr_ui::fonts::Role::Ui.font(gpui::FontWeight::MEDIUM),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(text, gpui::px(11.5), &[run], None)
                    .width,
            )
        });
        assert!(
            f32::from(name.size.width) >= whole - 0.5,
            "「{}」 whole: {name:?}, {whole}",
            d.name
        );
        if d.name == long {
            continue;
        }
        assert!(
            d.parts.iter().any(|(what, _)| *what == "count"),
            "「{}」 shows its count",
            d.name
        );
        assert!(
            !with_plus.contains(&d.id) || d.parts.iter().any(|(what, _)| *what == "new"),
            "「{}」 shows its +: {:?}",
            d.name,
            d.parts
        );
    }
}

/// r1206 FH (the author, 2026-12-06, 「都修」): an empty island's
/// 「还没有要素」 ran out of its box. It is one line inside the box, and
/// where the box cannot hold it, it is not drawn.
#[gpui::test]
fn an_empty_islands_line_stays_inside_its_box(cx: &mut TestAppContext) {
    let (_dir, ov, vcx) = islands_with(&FAR_NAMES, cx);
    let mut shown = 0;
    for zoom in [0.4, 0.5, 0.65, 0.8, 0.9, 1.25, 2.0] {
        for d in drawn_at(&ov, zoom, vcx).iter().filter(|d| d.total == 0) {
            let Some(line) = d.empty else {
                continue;
            };
            shown += 1;
            assert!(
                line.left() >= d.boxed.left()
                    && line.right() <= d.boxed.right()
                    && line.top() >= d.legend.bottom()
                    && line.bottom() <= d.boxed.bottom(),
                "{zoom}: 「{}」's empty line inside its box: {line:?} in {:?}",
                d.name,
                d.boxed
            );
            assert!(
                line.size.height < gpui::px(11.0 * 2.5),
                "{zoom}: one line: {line:?}"
            );
        }
    }
    let at_usual = drawn_at(&ov, 0.9, vcx);
    assert!(
        at_usual.iter().any(|d| d.total == 0 && d.empty.is_some()),
        "at the usual zoom the empty line is there"
    );
    assert!(shown > 0);
}

/// A group's name in an island (Characters, Places, …) as drawn: the
/// island's legend, the name if it is drawn, and where the group's first
/// row of cards begins, px.
struct GroupDrawn {
    island: String,
    group: String,
    legend: gpui::Bounds<gpui::Pixels>,
    label: Option<gpui::Bounds<gpui::Pixels>>,
    cards_top: f32,
}

/// The island box's border: the island's cards stand inside it.
const ISLAND_BORDER: f32 = 1.0;
/// How far in from its cell a card is drawn, px at zoom 1.
const CARD_INSET: f32 = 3.0;

/// An island's named groups: their index, name, and where their first row
/// of cards begins, px at zoom 1.
type NamedGroups = Vec<(usize, String, f32)>;

fn groups_at(
    ov: &Entity<ElementOverview>,
    zoom: f32,
    cx: &mut VisualTestContext,
) -> Vec<GroupDrawn> {
    cx.update(|_, cx| ov.update(cx, |v, cx| v.set_zoom(zoom, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let models: Vec<(String, NamedGroups)> = cx.update(|_, cx| {
        ov.read(cx)
            .island_models()
            .iter()
            .map(|m| {
                let named = m
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.header_top_px.is_some())
                    .filter_map(|(ix, g)| Some((ix, g.group_name.clone()?, g.card_rows_top_px)))
                    .collect();
                (m.island_id.clone(), named)
            })
            .collect()
    });
    let mut out = Vec::new();
    for (id, groups) in models {
        let (Some(boxed), Some(legend)) = (
            bounds(cx, format!("se-category-box-{id}")),
            bounds(cx, format!("se-cat-legend-{id}")),
        ) else {
            continue;
        };
        for (ix, group, rows_top) in groups {
            out.push(GroupDrawn {
                island: id.clone(),
                group,
                legend,
                label: bounds(cx, format!("se-cat-group-{id}-{ix}")),
                cards_top: f32::from(boxed.top()) + ISLAND_BORDER + (rows_top + CARD_INSET) * zoom,
            });
        }
    }
    out
}

/// r1206 FH (the coordinator, 2026-12-07, after the first handback): a
/// group's name in an island (Characters, Places), drawn at 9 px or more at
/// any zoom, lay on the island's legend zoomed far out, the two lines one on
/// the other, while the island's cards shrank. A group's name is drawn only
/// where its letters keep off the legend and off its own first row of
/// cards; at the islands' usual zoom every one is drawn as it was, and at
/// the wheel's middle step (about 0.74, where nothing touched) still drawn.
#[gpui::test]
fn zoomed_far_out_a_group_name_keeps_off_the_legend_and_its_cards(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = sample_islands(cx);
    let usual = groups_at(&ov, 0.9, cx);
    assert!(
        usual.len() >= 2,
        "the sample has an island whose groups are named: {}",
        usual.len()
    );
    for g in &usual {
        let label = g.label.unwrap_or_else(|| {
            panic!(
                "0.9: {}'s group 「{}」 is drawn at the usual zoom",
                g.island, g.group
            )
        });
        assert!(
            !label.intersects(&g.legend),
            "0.9: 「{}」 keeps off the legend: {label:?} {:?}",
            g.group,
            g.legend
        );
        assert!(
            f32::from(label.bottom()) <= g.cards_top + 0.5,
            "0.9: 「{}」 keeps off its first row of cards at {}: {label:?}",
            g.group,
            g.cards_top
        );
    }
    for g in groups_at(&ov, 0.74, cx) {
        assert!(
            g.label.is_some(),
            "0.74: {}'s group 「{}」 is still drawn",
            g.island,
            g.group
        );
    }
    for zoom in [0.4, 0.45, 0.5, 0.55, 0.6] {
        for g in groups_at(&ov, zoom, cx) {
            let Some(label) = g.label else {
                continue;
            };
            assert!(
                !label.intersects(&g.legend),
                "{zoom}: {}'s group 「{}」 lies on the legend: {label:?} {:?}",
                g.island,
                g.group,
                g.legend
            );
            assert!(
                f32::from(label.bottom()) <= g.cards_top + 0.5,
                "{zoom}: {}'s group 「{}」 runs into its first row of cards at {}: {label:?}",
                g.island,
                g.group,
                g.cards_top
            );
        }
    }
}

/// r1206 IX: prose written after the islands read their counts (an Agent's
/// edit, an automatic-link backfill, the samples' bodies indexed in the
/// background) moves the shared paragraphs and mentions while the book's
/// snapshot stays as it was. Once the index has the change the islands read
/// their counts again, by themselves, and agree with a fresh read.
#[gpui::test]
fn the_islands_read_their_counts_again_when_the_index_moves(cx: &mut TestAppContext) {
    use dr_workspace::commands::prose::{ProseReplace, ProseReplaceIn};

    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Lite);
    let book_id = books[0].clone();

    init_test_shell(lib.clone(), book_id.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    let before = vcx.update(|_, cx| ov.read(cx).cooccurrences().clone());
    assert!(!before.mentions.is_empty());
    let snapshot = vcx.update(|_, cx| shell.read(cx).book.clone());

    // A paragraph in a body that mentions an element the islands count.
    let (doc, block, text) = lib
        .library()
        .entry_module_references_in_book(&book_id)
        .expect("references")
        .into_iter()
        .filter(|r| {
            r.target_kind == "entry"
                && r.count > 0
                && r.source_entry != r.target_id
                && before.mentions.contains_key(&r.target_id)
        })
        .find_map(|r| {
            let block = r.source_block.filter(|b| !b.is_empty())?;
            let (_, text) = lib
                .library()
                .paragraphs_by_block(&r.source_doc, &[block.as_str()])
                .expect("paragraph")
                .pop()
                .flatten()?;
            (!text.is_empty() && !text.contains('\u{FFFC}')).then_some((r.source_doc, block, text))
        })
        .expect("a paragraph that mentions a counted element");

    // The paragraph is emptied; nothing but its prose changes.
    lib.run::<ProseReplace>(
        &Actor::User,
        ProseReplaceIn {
            doc,
            find: text,
            replace: String::new(),
            block_id: Some(block),
        },
    )
    .expect("empty the paragraph");

    let until = Instant::now() + Duration::from_secs(15);
    loop {
        vcx.executor().advance_clock(Duration::from_millis(400));
        vcx.run_until_parked();
        if vcx.update(|_, cx| ov.read(cx).cooccurrences() != &before) {
            break;
        }
        assert!(
            Instant::now() < until,
            "the islands never read their counts again after the index moved"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    vcx.update(|_, cx| {
        assert!(
            std::rc::Rc::ptr_eq(&shell.read(cx).book, &snapshot),
            "the book's snapshot did not move: the islands followed the index"
        );
    });
    let fresh = lib.entry_cooccurrences(&book_id).expect("fresh counts");
    vcx.update(|_, cx| assert_eq!(ov.read(cx).cooccurrences(), &fresh));
}

/// 2026-12-09: Islands mode replaces the preset threshold toggle with a manual
/// numeric input so any positive integer (e.g. `4`) can be typed directly.
#[gpui::test]
fn manual_threshold_input_accepts_arbitrary_positive_integer(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
            && cx.debug_bounds("se-threshold-input").is_some()
    });
    let input = vcx.debug_bounds("se-threshold-input").unwrap();
    vcx.simulate_mouse_move(input.center(), None, Modifiers::default());
    vcx.simulate_click(input.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.simulate_keystrokes("secondary-a");
    vcx.simulate_input("4");
    vcx.simulate_keystrokes("enter");
    wait(vcx, |cx| ov.read_with(cx, |v, _| v.line_threshold() == 4));
    assert_eq!(ov.read_with(vcx, |v, _| v.line_threshold()), 4);
}

/// 「聚焦」 (2026-12-17, 0.1's focus): on, only the lines between cards in
/// sight are drawn; a line to a card out of sight is not, and comes back
/// when it is in sight again or 「聚焦」 is off. The switch sits in the
/// canvas's header, and is kept with the canvas's memory.
#[gpui::test]
fn focus_draws_only_the_lines_between_cards_in_sight(cx: &mut TestAppContext) {
    use gpui::{px, size};
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Tiny);
    let book_id = books[0].clone();
    init_test_shell(lib.clone(), book_id.clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    vcx.simulate_resize(size(px(1100.0), px(760.0)));
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Left) >= 1.0)
            && cx.debug_bounds("se-focus-control").is_some()
    });
    // Two cards on different islands, a relation between them.
    let (a, c) = ov.read_with(vcx, |v, _| {
        let models = v.island_models();
        let first = |m: &dr_view_element_overview::IslandModel| {
            m.groups
                .iter()
                .flat_map(|g| &g.items)
                .next()
                .map(|i| i.id.clone())
        };
        let a = models.iter().find_map(first).expect("a card");
        let c = models
            .iter()
            .rev()
            .find_map(|m| first(m).filter(|id| *id != a))
            .expect("a card on another island");
        (a, c)
    });
    lib.call(
        &dr_workspace::Actor::User,
        "relation_row.create_pair",
        json!({
            "book": book_id, "left": a, "right": c,
            "new_type": {"name": "远方", "direction": "symmetric"},
        }),
    )
    .unwrap();
    let ink = dr_ui::tokens::Palette::LIGHT.ink(2);
    let joined = |lines: &[(String, String)]| {
        lines
            .iter()
            .any(|(x, y)| (*x == a && *y == c) || (*x == c && *y == a))
    };
    wait(vcx, |cx| {
        joined(&ov.read_with(cx, |v, _| v.drawn_lines(ink)))
    });

    // On, with both in sight: drawn.
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.set_focus_lines(true, cx)));
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.reset_view(cx)));
    wait(vcx, |cx| {
        ov.read_with(cx, |v, _| {
            v.in_sight()
                .is_some_and(|s| s.contains(&a) && s.contains(&c))
        })
    });
    assert!(joined(&ov.read_with(vcx, |v, _| v.drawn_lines(ink))));

    // Close in on one of them: the other out of sight, the line not drawn.
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.set_zoom(2.0, cx)));
    let a_w = a.clone();
    vcx.update(|window, cx| ov.update(cx, |v, cx| v.fly_to_element(&a_w, window, cx)));
    wait(vcx, |cx| {
        ov.read_with(cx, |v, _| {
            v.in_sight()
                .is_some_and(|s| s.contains(&a) && !s.contains(&c))
        })
    });
    assert!(!joined(&ov.read_with(vcx, |v, _| v.drawn_lines(ink))));

    // Off: every line again.
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.set_focus_lines(false, cx)));
    assert_eq!(ov.read_with(vcx, |v, _| v.in_sight()), None);
    assert!(joined(&ov.read_with(vcx, |v, _| v.drawn_lines(ink))));
}

/// X-r4c-7: opened for the first time the islands lay off to the upper left,
/// some out of the canvas; 重置 was what put them in the middle. Left
/// somewhere, they open there.
#[gpui::test]
fn the_islands_open_whole_and_in_the_middle(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, lib, books) = setup_seed_fixture(dr_testkit::seed::Preset::Lite);
    init_test_shell(lib, books[0].clone(), cx);
    let (shell, vcx) = cx.add_window_view(Workspace::new);
    wait(vcx, |cx| {
        shell.read_with(cx, |ws, _| ws.book_memory_ready() && ws.book.v3().is_some())
    });
    let ov = mount_overview(&shell, vcx);
    wait(vcx, |cx| cx.debug_bounds("se-viewport").is_some());
    let view = |cx: &mut VisualTestContext| ov.read_with(cx, |v, _| (v.pan(), v.zoom()));
    // Its column slides open: the same as 重置 all the way.
    for width in [1400.0, 1000.0, 1700.0] {
        vcx.simulate_resize(gpui::size(px(width), px(900.0)));
        let mut canvas = None;
        loop {
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            let now = vcx.debug_bounds("se-viewport");
            if now == canvas {
                break;
            }
            canvas = now;
            std::thread::sleep(Duration::from_millis(40));
        }
        let opened = view(vcx);
        vcx.update(|_, cx| ov.update(cx, |v, cx| v.reset_view(cx)));
        assert_eq!(opened, view(vcx), "{width}");
    }
    // Moved, it stays where it was put.
    vcx.update(|_, cx| ov.update(cx, |v, cx| v.set_zoom(0.7, cx)));
    let moved = view(vcx);
    vcx.simulate_resize(gpui::size(px(1300.0), px(900.0)));
    vcx.run_until_parked();
    assert_eq!(moved, view(vcx));
}

/// Carries what is under `from` to `to` as a hand does: every step of the way
/// is drawn. `held` looks on before it is let go of.
fn carry(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    to: Point<Pixels>,
    held: impl FnOnce(&mut VisualTestContext),
) {
    let plain = Modifiers::default();
    cx.simulate_mouse_move(from, None::<MouseButton>, plain);
    cx.simulate_mouse_down(from, MouseButton::Left, plain);
    let way = to - from;
    for step in [0.01, 0.1, 0.4, 0.7, 1.0] {
        cx.simulate_mouse_move(
            point(from.x + way.x * step, from.y + way.y * step),
            MouseButton::Left,
            plain,
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    held(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, plain);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// TRL-042: an island carried by its name goes where it is let go of, and the
/// canvas stays: it used to go along with the hand, so nothing was carried
/// anywhere.
#[gpui::test]
fn an_island_is_carried_by_its_name_and_the_canvas_stays(cx: &mut TestAppContext) {
    use dr_view_element_overview::isles::{CELL_H, CELL_W};

    let (_dir, ov, vcx) = islands_with(&["归处", "远处"], cx);
    let zoom = 0.9;
    let drawn = drawn_at(&ov, zoom, vcx);
    let at = |drawn: &[Drawn], name: &str| {
        let d = drawn.iter().find(|d| d.name == name).expect(name);
        (d.boxed, d.legend)
    };
    let (home, legend) = at(&drawn, "归处");
    let (other, _) = at(&drawn, "远处");
    let pan = ov.read_with(vcx, |v, _| v.pan());

    // Let go of where it was: it was not moved.
    carry(
        vcx,
        legend.center(),
        legend.center() + point(px(5.), px(4.)),
        |_| {},
    );
    let drawn = drawn_at(&ov, zoom, vcx);
    assert_eq!(at(&drawn, "归处").0, home);

    let way = point(px(CELL_W * zoom * 2.), px(CELL_H * zoom * -3.));
    carry(vcx, legend.center(), legend.center() + way, |cx| {
        assert_eq!(ov.read_with(cx, |v, _| v.pan()), pan, "the canvas stays");
        let id = ov.read_with(cx, |v, _| {
            let found = v.island_models().iter().find(|m| m.title == "远处");
            found.unwrap().island_id.clone()
        });
        assert_eq!(bounds(cx, format!("se-category-box-{id}")), Some(other));
    });
    assert_eq!(ov.read_with(vcx, |v, _| v.pan()), pan);
    let drawn = drawn_at(&ov, zoom, vcx);
    let moved = at(&drawn, "归处").0.origin - home.origin;
    assert!(
        (moved.x - way.x).abs() < px(1.) && (moved.y - way.y).abs() < px(1.),
        "{moved:?}, carried {way:?}"
    );

    // The water between them still takes the canvas along.
    let water = point(home.right() + px(3.), home.top() - px(3.));
    let by = point(px(40.), px(-30.));
    carry(vcx, water, water + by, |_| {});
    let went = ov.read_with(vcx, |v, _| v.pan()) - pan;
    assert!(
        (went.x - 40.).abs() < 1. && (went.y + 30.).abs() < 1.,
        "{went:?}"
    );
}

/// X-r5b-2: the islands nobody touched keep their places, now and when the
/// book opens again.
#[gpui::test]
fn the_other_islands_stay_where_they_are_when_one_is_carried_away(cx: &mut TestAppContext) {
    use dr_view_element_overview::isles::{CELL_H, CELL_W};

    let names = ["归处", "远处", "近处", "别处", "他处", "此处", "彼处"];
    let (_dir, ov, vcx) = islands_with(&names, cx);
    let zoom = 0.5;
    let before = drawn_at(&ov, zoom, vcx);
    let home = before.iter().find(|d| d.name == "归处").expect("归处");
    // Below all of them.
    let lowest = before.iter().map(|d| d.boxed.bottom()).max().unwrap();
    let rows = f32::from(lowest - home.boxed.top()) / (CELL_H * zoom);
    let way = point(px(CELL_W * zoom), px(CELL_H * zoom * (rows.ceil() + 1.)));
    let from = home.legend.center();
    carry(vcx, from, from + way, |_| {});
    let after = drawn_at(&ov, zoom, vcx);
    for d in before.iter().filter(|d| d.id != home.id) {
        let now = after.iter().find(|a| a.id == d.id).expect("still there");
        assert_eq!(now.boxed, d.boxed, "{}", d.name);
    }
    let now = after.iter().find(|a| a.id == home.id).expect("归处");
    assert_ne!(now.boxed, home.boxed, "it was carried");
}

/// TRL-042: one card, to another island.
#[gpui::test]
fn a_card_is_carried_to_another_island_and_the_canvas_stays(cx: &mut TestAppContext) {
    let (_dir, ov, vcx) = islands_with(&["归处"], cx);
    let drawn = drawn_at(&ov, 0.9, vcx);
    let home = drawn.iter().find(|d| d.name == "归处").expect("归处");
    let (island, onto) = (home.id.clone(), home.boxed.center());
    let (card, from) = ov
        .read_with(vcx, |v, _| {
            let ids = v.elements().iter().map(|e| e.id.clone());
            ids.collect::<Vec<_>>()
        })
        .into_iter()
        .find_map(|id| Some((id.clone(), bounds(vcx, format!("se-isles-card-{id}"))?)))
        .expect("a card in sight");
    let pan = ov.read_with(vcx, |v, _| v.pan());
    carry(vcx, from.center(), onto, |cx| {
        assert_eq!(ov.read_with(cx, |v, _| v.pan()), pan, "the canvas stays");
    });
    wait(vcx, |cx| {
        ov.read_with(cx, |v, _| {
            let moved = v.elements().iter().find(|e| e.id == card);
            moved.is_some_and(|e| e.home_island_id == island)
        })
    });
    assert_eq!(ov.read_with(vcx, |v, _| v.pan()), pan);
}
