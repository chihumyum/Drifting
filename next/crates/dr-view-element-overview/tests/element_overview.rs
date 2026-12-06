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
use gpui::{Entity, TestAppContext, VisualTestContext};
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
    vcx.update(|_, cx| {
        let v = ov.read(cx);
        assert_eq!(v.focused_element(), Some(target_el.as_str()));
        assert_eq!(v.island_mode(cx), PeekMode::Peek);
        assert!(!v.island_sheet_active(cx));
    });

    // Expand Peek into Sheet mounting real G1 `EntryPage`.
    vcx.update(|window, cx| {
        ov.update(cx, |v, cx| v.grow_island(window, cx));
    });
    wait(vcx, |cx| {
        ov.read_with(cx, |v, cx| v.island_sheet_active(cx))
    });
    vcx.update(|_, cx| {
        assert_eq!(ov.read(cx).island_mode(cx), PeekMode::Sheet);
        assert!(ov.read(cx).island_sheet_active(cx));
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
                auto_link: None,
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
                auto_link: None,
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
                auto_link: None,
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
    wait(vcx, |cx| cx.debug_bounds("se-peek-relations").is_some());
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
    wait(vcx, |cx| cx.debug_bounds("peek-card").is_some());
    assert!(
        vcx.debug_bounds("se-detail-isolate").is_none(),
        "the card has no 「Only this」"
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
    let card = vcx.debug_bounds("peek-card").unwrap();
    wheel(vcx, card.center());
    assert_eq!(
        ov.read_with(vcx, |v, _| v.pan()),
        before,
        "the card keeps the wheel"
    );
    vcx.update(|window, cx| ov.update(cx, |v, cx| v.grow_island(window, cx)));
    wait(vcx, |cx| cx.debug_bounds("peek-sheet").is_some());
    // Opening the sheet may move the canvas aside for it.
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
    use gpui::px;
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
    wait(vcx, |cx| cx.debug_bounds("peek-card").is_some());
    let card = vcx.debug_bounds("peek-card").unwrap();
    let name = vcx.debug_bounds("peek-name").expect("the name");
    let count = vcx.debug_bounds("peek-mentions").expect("the count");
    assert!(
        count.origin.y >= name.origin.y + name.size.height,
        "the count is on the line below the name: {name:?} {count:?}"
    );
    for id in [
        "se-detail-start-edge",
        "se-detail-open-tab",
        "se-detail-edit",
    ] {
        let at = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("the action {id}"));
        assert!(
            at.origin.x + at.size.width <= card.origin.x + card.size.width - px(11.0),
            "{id} stays inside the card: {at:?} in {card:?}"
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
    wait(vcx, |cx| cx.debug_bounds("peek-card").is_some());
    let card = vcx.debug_bounds("peek-card").unwrap();
    let legend = vcx.debug_bounds("islands-legend").expect("the legend");
    assert!(
        legend.right() <= card.left(),
        "the legend beside the card: {legend:?} {card:?}"
    );
    vcx.update(|window, cx| ov.update(cx, |v, cx| v.grow_island(window, cx)));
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
