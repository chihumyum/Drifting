//! Kernel v5 Track T4 (`t4-views`) regression suite:
//! - UI scale copy never refers to the scale as "时间" / "time" across all 9 locales
//! - Dragging in a view keeps lane page, whole-book view, and manuscript sequence aligned
//! - Same-coordinate tie-breaking follows lane order top-to-bottom
//! - View & lane menus expose Whole-Book View and "设为成书起点" (`project.update { root }`)
//! - Dragging an existing folder (`has_below`) into a view places residents on the scale,
//!   updates sidebar/folder order on drag, and preserves scale order on removal
//! - Normal lane creation (`v3-lane-new-lane`), storyline with `level == false`,
//!   deduplicated resident+member count, and `host` vs `parent` in `create_entry_in_lane`.

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use dr_doc::v3::novel::{TPL_CHAPTER, TPL_GROUP, TPL_STORYLINE};
use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace,
    book::Book,
    nav::Target,
    pages::{BottomHost, PageViewHost},
    v3::{EntryDrag, sidebar::Sidebar},
};
use dr_view_timeline::v3::{Timeline, model};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{
    Context, Entity, Modifiers, MouseButton, Render, TestAppContext, VisualTestContext, Window,
    div, point, prelude::*, px, size,
};
use serde_json::{Value, json};

fn seed() -> (tempfile::TempDir, Library, String) {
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
    store.close().unwrap();
    let lib = Library::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, lib, id)
}

fn call(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input).unwrap()["output"].clone()
}

struct Host {
    timeline: Entity<Timeline>,
    workspace: Entity<Workspace>,
    drag: Option<EntryDrag>,
    /// The left column beside the timeline, for drags between the two.
    sidebar: Option<Entity<Sidebar>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when_some(self.drag.clone(), |el, drag| {
                el.child(
                    div()
                        .id("t4-test-drag-source")
                        .debug_selector(|| "t4-test-drag-source".into())
                        .w(px(200.))
                        .h(px(30.))
                        .flex_none()
                        .on_drag(drag, |_, _, _, cx| cx.new(|_| DragPreview)),
                )
            })
            .child(div().flex_1().min_h_0().child(self.timeline.clone()));
        div()
            .size_full()
            .flex()
            .when_some(self.sidebar.clone(), |el, sidebar| {
                el.child(div().w(px(300.)).h_full().flex_none().child(sidebar))
            })
            .child(main)
    }
}

struct DragPreview;
impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.))
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(cx);
        if done(cx) {
            break;
        }
        assert!(Instant::now() < until, "v3 timeline timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn refresh(host: &Entity<Host>, lib: &Library, id: &str, cx: &mut VisualTestContext) {
    let book = Rc::new(Book::load(lib, id).unwrap());
    let ws = host.read_with(cx, |h, _| h.workspace.downgrade());
    let bh = BottomHost {
        workspace: ws,
        library: Some(lib.clone()),
        book_id: id.to_owned(),
        book,
        target: None,
    };
    host.update(cx, |h, cx| {
        h.timeline.update(cx, |t, cx| t.refresh(&bh, cx));
    });
    frame(cx);
}

fn visual<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    id: &str,
) -> (Entity<Host>, &'a mut VisualTestContext) {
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
                book: Some(id.to_owned()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let book = Rc::new(Book::load(lib, id).unwrap());
    let (host, vcx) = cx.add_window_view(|w, cx| {
        let ws = cx.new(|cx| Workspace::new(w, cx));
        let host = BottomHost {
            workspace: ws.downgrade(),
            library: Some(lib.clone()),
            book_id: id.to_owned(),
            book,
            target: None,
        };
        Host {
            timeline: cx.new(|_| Timeline::new(&host)),
            workspace: ws,
            drag: None,
            sidebar: None,
        }
    });
    vcx.simulate_resize(size(px(1280.0), px(720.0)));
    (host, vcx)
}

fn sync_all(
    host: &Entity<Host>,
    ws: &Entity<Workspace>,
    lib: &Library,
    id: &str,
    cx: &mut VisualTestContext,
) {
    let target_rev = Book::load(lib, id).unwrap().v3().unwrap().revision.clone();
    wait(cx, |cx| {
        ws.read_with(cx, |ws, _| {
            ws.book.v3().is_some_and(|b| b.revision == target_rev)
        })
    });
    refresh(host, lib, id, cx);
    // The left column follows the workspace's book, as the shell does.
    if let Some(sidebar) = host.read_with(cx, |h, _| h.sidebar.clone()) {
        let page = page_host(ws, lib, id, cx);
        sidebar.update(cx, |s, cx| s.sync(page, cx));
        frame(cx);
    }
}

fn page_host(
    ws: &Entity<Workspace>,
    lib: &Library,
    id: &str,
    cx: &mut VisualTestContext,
) -> PageViewHost {
    let book = ws.read_with(cx, |ws, _| ws.book.clone());
    PageViewHost {
        workspace: ws.downgrade(),
        library: lib.clone(),
        book_id: id.to_owned(),
        book,
    }
}

/// Presses at `from`, moves past the drag threshold and lets go at `to`
/// (holding `modifiers`): a real drag from whatever is drawn at `from`.
fn drag_between(
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
    modifiers: Modifiers,
    cx: &mut VisualTestContext,
) {
    cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(from + point(px(8.), px(0.)), MouseButton::Left, modifiers);
    frame(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
    frame(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
    frame(cx);
}

fn drag_entry_to(
    host: &Entity<Host>,
    drag: EntryDrag,
    target_selector: &'static str,
    offset_x: f32,
    cx: &mut VisualTestContext,
) {
    host.update(cx, |h, cx| {
        h.drag = Some(drag);
        cx.notify();
    });
    frame(cx);
    let source = cx.debug_bounds("t4-test-drag-source").unwrap().center();
    let bounds = cx.debug_bounds(target_selector).unwrap();
    let target = point(bounds.origin.x + px(offset_x), bounds.center().y);
    cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        source + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    frame(cx);
}

#[test]
fn scale_copy_never_calls_view_scale_time_across_all_locales() {
    let own_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dr-i18n/own");
    let forbidden = [
        "时间",
        "時間",
        "time",
        "시간",
        "tiempo",
        "cronolog",
        "chronolog",
        "zeit",
        "temps",
        "tempo",
    ];
    let mut checked_locales = 0usize;
    for entry in std::fs::read_dir(&own_dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        checked_locales += 1;
        let raw = std::fs::read_to_string(&path).unwrap();
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        let section = parsed["v3Timeline"]
            .as_object()
            .expect("v3Timeline object must exist in every locale");
        for (k, val) in section {
            let text = val.as_str().unwrap().to_lowercase();
            for bad in forbidden {
                assert!(
                    !text.contains(bad),
                    "locale {:?} key v3Timeline.{k} = {:?} must not call the view scale time ({bad:?})",
                    path.file_name().unwrap(),
                    val.as_str().unwrap()
                );
            }
        }
    }
    assert_eq!(checked_locales, 9);
}

#[gpui::test]
fn view_drag_aligns_lane_and_whole_book_and_menus_open_whole_book(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let initial = Book::load(&lib, &id).unwrap();
    let b0 = initial.v3().unwrap();
    let manuscript = b0
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript"))
        .unwrap()
        .id
        .clone();

    // The view's lanes are the entries living in the level it binds
    // (2026-12-04 作者定：视图绑一个层级), so the two lanes live in a level
    // of their own and the view binds it.
    let lanes_home = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "title": "Lanes Home", "template": TPL_GROUP}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lane_top = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lanes_home, "title": "Top Lane", "template": TPL_STORYLINE}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lane_bottom = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lanes_home, "title": "Bottom Lane", "template": TPL_STORYLINE}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let ch_a = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": manuscript, "title": "Scale Ch A", "template": TPL_CHAPTER}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ch_b = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": manuscript, "title": "Scale Ch B", "template": TPL_CHAPTER}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ch_c = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": manuscript, "title": "Scale Ch C", "template": TPL_CHAPTER}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    call(
        &lib,
        "timeline_view.put",
        json!({"book": id, "view": {"id": "t4-auth-view", "name": "Authoritative View", "level": lanes_home}}),
    );

    // Attach entries to lanes: each immediately appears at the end of the view's scale!
    for (lane, ch) in [
        (&lane_top, &ch_a),
        (&lane_top, &ch_b),
        (&lane_bottom, &ch_c),
    ] {
        call(
            &lib,
            "membership.add",
            json!({"book": id, "host": lane, "member": ch}),
        );
    }
    let after_attach = call(&lib, "timeline_view.list", json!({"book": id}));
    let v_after = after_attach
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "t4-auth-view")
        .unwrap();
    let placed_ats: Vec<(String, f64)> = v_after["placements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["entry"].as_str().unwrap().to_owned(),
                p["at"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(placed_ats.len(), 3);
    assert!(placed_ats[0].1 < placed_ats[1].1 && placed_ats[1].1 < placed_ats[2].1);

    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    sync_all(&host, &ws, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.select("t4-auth-view".into(), cx));
    sync_all(&host, &ws, &lib, &id, cx);

    // A whole-book view of `t4-auth-view` (or one of its lanes), read along
    // its scale. The book has no start, so no menu sets one (DW).
    let flat = |from: dr_model::v3::FlattenFrom| -> Vec<String> {
        let book_id_parsed: dr_model::id::BookId = id.parse().unwrap();
        lib.read_book_v3(&id, move |doc, _| {
            let bb = dr_doc::v3::BorrowedBookV3::new(doc, &book_id_parsed).unwrap();
            let view = bb.view();
            let s = view.structure_snapshot();
            Ok(s.sequence(&from, true)
                .unwrap()
                .into_iter()
                .map(|f| f.entry.id.to_string())
                .collect())
        })
        .unwrap()
    };
    let view_seq = || {
        flat(dr_model::v3::FlattenFrom::View {
            view: "t4-auth-view".parse().unwrap(),
        })
    };

    // Drag `ch_a` (initially at `at = 0.0`) rightward past `ch_b` (`offset_x = 320.0`, `at = 16.0`)
    // on `lane_top` so order on `lane_top` becomes `[ch_b, ch_a]`.
    let page = page_host(&ws, &lib, &id, cx);
    let top_track_sel: &'static str = Box::leak(format!("v3-track-{lane_top}").into_boxed_str());
    drag_entry_to(
        &host,
        EntryDrag::new(page, &ch_a, "Scale Ch A"),
        top_track_sel,
        320.0,
        cx,
    );
    wait(cx, |_| {
        let snap = Book::load(&lib, &id).unwrap();
        snap.v3().unwrap().levels[&lane_top].members == vec![ch_b.clone(), ch_a.clone()]
    });

    // The lane page and the whole-book view of the view agree.
    let snap = Book::load(&lib, &id).unwrap();
    let v = snap.v3().unwrap();
    assert_eq!(
        v.levels[&lane_top].members,
        vec![ch_b.clone(), ch_a.clone()]
    );
    // `ch_b` is at `1.0`, `ch_c` is at `2.0`, and `ch_a` was dragged to `16.0`: `[ch_b, ch_c, ch_a]`.
    assert_eq!(view_seq(), vec![ch_b.clone(), ch_c.clone(), ch_a.clone()]);

    // Same-coordinate tie-breaking: place `ch_a` (top lane) and `ch_c` (bottom lane) at exact `at = 50.0`.
    call(
        &lib,
        "timeline_view.place",
        json!({"book": id, "view": "t4-auth-view", "entry": ch_a, "at": 50.0}),
    );
    call(
        &lib,
        "timeline_view.place",
        json!({"book": id, "view": "t4-auth-view", "entry": ch_c, "at": 50.0}),
    );
    assert_eq!(view_seq(), vec![ch_b.clone(), ch_a.clone(), ch_c.clone()]);

    // Reorder `lane_bottom` above `lane_top`: tie-breaking flips to `[ch_b, ch_c, ch_a]`!
    sync_all(&host, &ws, &lib, &id, cx);
    t.update(cx, |t, cx| t.reorder_lane(lane_bottom.clone(), -1, cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == "t4-auth-view")
            .unwrap()["lanes"][0]
            == lane_bottom
    });
    assert_eq!(view_seq(), vec![ch_b.clone(), ch_c.clone(), ch_a.clone()]);

    // Open Whole-Book View from the view and from a lane via the real
    // lane's hover card; neither sets a book start any more.
    sync_all(&host, &ws, &lib, &id, cx);
    t.update(cx, |t, cx| t.open_book_view(cx));
    let view_target = Target::BookView("t4-auth-view".parse().unwrap());
    wait(cx, |cx| {
        ws.read_with(cx, |ws, _| ws.nav.is_selected(&view_target))
    });

    // The lane's whole-book view is a row of its hover card (2026-12-03:
    // the lane's ⋯ menu is gone, its rows are on the card).
    let lane_row_sel: &'static str = Box::leak(format!("v3-lane-row-{lane_top}").into_boxed_str());
    let lane_book_sel: &'static str =
        Box::leak(format!("v3-lane-hc-book-{lane_top}").into_boxed_str());
    let lane_row_pt = cx.debug_bounds(lane_row_sel).unwrap().center();
    cx.simulate_mouse_move(lane_row_pt, None, Modifiers::none());
    frame(cx);
    cx.executor().advance_clock(Duration::from_millis(240));
    frame(cx);
    let open_lane_book_pt = cx.debug_bounds(lane_book_sel).unwrap().center();
    cx.simulate_click(open_lane_book_pt, Modifiers::none());
    let lane_target = Target::BookLane {
        view: "t4-auth-view".parse().unwrap(),
        entry: lane_top.parse().unwrap(),
    };
    wait(cx, |cx| {
        ws.read_with(cx, |ws, _| ws.nav.is_selected(&lane_target))
    });

    assert!(cx.debug_bounds(lane_book_sel).is_some());
    assert!(cx.debug_bounds("v3-lane-set-book-root").is_none());
    assert_eq!(
        flat(dr_model::v3::FlattenFrom::Lane {
            view: "t4-auth-view".parse().unwrap(),
            entry: lane_top.parse().unwrap(),
        }),
        vec![ch_b, ch_a]
    );
}

/// The view's lanes are the entries living in the level it binds
/// (2026-12-04 作者定：视图绑一个层级): the one plus of the lane-name column
/// makes one there, an entry that takes nothing from elsewhere is a lane
/// just the same, and nothing becomes a lane by being dropped under the
/// lanes any more.
#[gpui::test]
fn the_plus_makes_a_lane_in_the_bound_level_and_nothing_dropped_under_the_lanes_becomes_one(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let v = book.v3().unwrap();
    let manuscript = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript") && e.parent.is_none())
        .unwrap()
        .id
        .clone();
    // A level of the book's own for the lanes, a storyline its default
    // template, as the left column's 「＋」 on a level row reads it.
    let lanes_home = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "title": "泳道来自", "template": TPL_GROUP}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": lanes_home, "overrides": {"default_template": TPL_STORYLINE}}),
    );
    let storyline = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lanes_home, "title": "新故事线", "template": TPL_STORYLINE}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "timeline_view.put",
        json!({"book": id, "view": {"id": "t4-folder-view", "name": "Folder Scale View"}}),
    );
    let lanes_of = |lib: &Library, view_id: &str| -> Vec<String> {
        call(lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view_id)
            .unwrap()["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };

    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    sync_all(&host, &ws, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.select("t4-folder-view".into(), cx));
    sync_all(&host, &ws, &lib, &id, cx);

    // 1. A view that binds nothing has no lanes, and its plus makes nothing.
    assert!(lanes_of(&lib, "t4-folder-view").is_empty());
    let plus = cx.debug_bounds("v3-add-lane").unwrap().center();
    cx.simulate_click(plus, Modifiers::none());
    sync_all(&host, &ws, &lib, &id, cx);
    assert!(
        lanes_of(&lib, "t4-folder-view").is_empty(),
        "with no level bound the plus makes nothing"
    );

    // 2. 「从层级新建视图…」 creates and selects a new view bound to `lanes_home`
    //    without modifying `t4-folder-view`.
    t.update(cx, |t, cx| t.create_view_from_level(lanes_home.clone(), cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["level"] == lanes_home)
    });
    sync_all(&host, &ws, &lib, &id, cx);
    let bound_view_id = t.read_with(cx, |t, _| t.view().unwrap().id.clone());
    assert_ne!(bound_view_id, "t4-folder-view");
    assert!(
        lanes_of(&lib, "t4-folder-view").is_empty(),
        "the previous blank view stays untouched"
    );
    assert_eq!(lanes_of(&lib, &bound_view_id), vec![storyline.clone()]);

    // 3. The plus makes an entry in that level, with its default template,
    //    and it is the last lane.
    let plus = cx.debug_bounds("v3-add-lane").unwrap().center();
    cx.simulate_click(plus, Modifiers::none());
    wait(cx, |_| lanes_of(&lib, &bound_view_id).len() == 2);
    sync_all(&host, &ws, &lib, &id, cx);
    let made = lanes_of(&lib, &bound_view_id)[1].clone();
    let made_entry = call(&lib, "entry.get", json!({"book": id, "id": made}));
    assert_eq!(made_entry["template"], TPL_STORYLINE);
    assert_eq!(made_entry["parent"], json!(lanes_home));

    // 4. An entry that takes nothing from elsewhere (a 分组, both switches
    //    as the template leaves them) living there is a lane just the same.
    let plain = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lanes_home, "title": "不收别处的", "template": TPL_GROUP}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        call(&lib, "entry.get", json!({"book": id, "id": plain}))["below"]["settings"]["accept"],
        false
    );
    wait(cx, |_| lanes_of(&lib, &bound_view_id).len() == 3);
    sync_all(&host, &ws, &lib, &id, cx);
    assert!(lanes_of(&lib, &bound_view_id).contains(&plain));
    t.read_with(cx, |t, _| {
        assert!(
            t.lanes().iter().any(|l| l.id == plain),
            "a lane that takes nothing from elsewhere is drawn as a lane"
        );
    });

    // 5. The room under the last lane takes nothing: neither the manuscript
    //    folder nor a storyline becomes a lane by being dropped there.
    let before = lanes_of(&lib, &bound_view_id);
    for (entry, title) in [(&manuscript, "书稿"), (&storyline, "新故事线")] {
        let page = page_host(&ws, &lib, &id, cx);
        drag_entry_to(
            &host,
            EntryDrag::new(page, entry, title),
            "v3-empty-lanes-drop",
            120.0,
            cx,
        );
        sync_all(&host, &ws, &lib, &id, cx);
        assert_eq!(
            lanes_of(&lib, &bound_view_id),
            before,
            "nothing is dropped in as a lane"
        );
    }
}

#[gpui::test]
fn a_lane_takes_the_first_card_hung_on_it_and_accept_off_only_hides_what_is_hung(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    // A level of the book's own for the lanes, a storyline its default
    // template (2026-12-04 作者定：视图绑一个层级).
    let home = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "title": "泳道来自", "template": TPL_GROUP}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": home, "overrides": {"default_template": TPL_STORYLINE}}),
    );
    call(
        &lib,
        "timeline_view.put",
        json!({"book": id, "view": {"id": "t4-create-view", "name": "Creation View", "level": home}}),
    );

    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.select("t4-create-view".into(), cx));
    refresh(&host, &lib, &id, cx);

    // 1. The plus makes a storyline lane there (`level == false`,
    //    `accept == true` from its template).
    let lanes_btn = cx.debug_bounds("v3-add-lane").unwrap().center();
    cx.simulate_click(lanes_btn, Modifiers::none());
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "t4-create-view" && v["lanes"].as_array().unwrap().len() == 1)
    });
    refresh(&host, &lib, &id, cx);
    let storyline_lane = t.read_with(cx, |t, _| {
        let lanes = t.lanes();
        assert_eq!(lanes.len(), 1);
        lanes[0].id.clone()
    });
    let sl_entry = call(&lib, "entry.get", json!({"book": id, "id": storyline_lane}));
    assert_eq!(sl_entry["level"], false);
    assert_eq!(sl_entry["below"]["settings"]["accept"], true);

    // Creating an entry on an `accept == true` storyline lane calls `entry.create { host }`,
    // attaching membership and placing it at scale end.
    t.update(cx, |t, cx| {
        t.create_entry_in_lane(storyline_lane.clone(), cx)
    });
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["host"] == storyline_lane)
    });
    refresh(&host, &lib, &id, cx);
    t.read_with(cx, |t, _| {
        let lanes = t.lanes();
        assert_eq!(lanes[0].members, 1);
        assert_eq!(lanes[0].clips.len(), 1);
        assert_eq!(lanes[0].clips[0].span, None);
    });

    // 2. An entry living there that takes nothing from elsewhere yet
    //    (`TPL_GROUP`: level on, accept off) is a lane just the same, and
    //    the first card hung on it turns its switch on in the same step
    //    (2026-12-04 作者定).
    let group_lane = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": home, "title": "分组泳道", "template": TPL_GROUP}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        call(&lib, "entry.get", json!({"book": id, "id": group_lane}))["below"]["settings"]["accept"],
        false
    );
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "t4-create-view" && v["lanes"].as_array().unwrap().len() == 2)
    });
    refresh(&host, &lib, &id, cx);
    t.read_with(cx, |t, _| {
        assert!(
            t.lanes().iter().any(|l| l.id == group_lane),
            "a lane that takes nothing from elsewhere is drawn as a lane"
        );
    });
    t.update(cx, |t, cx| t.create_entry_in_lane(group_lane.clone(), cx));
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["host"] == group_lane)
    });
    assert_eq!(
        call(&lib, "entry.get", json!({"book": id, "id": group_lane}))["below"]["settings"]["accept"],
        true,
        "the first card hung on it turned the switch on"
    );
    // It lives under the lane and is hung on it: counted once.
    let hung = call(&lib, "membership.list", json!({"book": id}))
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["host"] == group_lane)
        .unwrap()["member"]
        .as_str()
        .unwrap()
        .to_owned();
    let resident = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": group_lane, "title": "只住着的"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    refresh(&host, &lib, &id, cx);
    t.read_with(cx, |t, _| {
        let lane = t.lanes().into_iter().find(|l| l.id == group_lane).unwrap();
        assert_eq!(lane.members, 1);
        assert_eq!(lane.clips.len(), 1);
        assert_eq!(lane.clips[0].entry, hung);
        assert!(lane.clips.iter().all(|c| c.entry != resident));
    });
    let snap = Book::load(&lib, &id).unwrap();
    let tv = snap
        .v3()
        .unwrap()
        .timeline_views
        .iter()
        .find(|v| v.id == "t4-create-view")
        .unwrap();
    let rendered = model::lanes(snap.v3().unwrap(), tv);
    let group_rendered = rendered.iter().find(|l| l.id == group_lane).unwrap();
    assert_eq!(group_rendered.members, 1);
    assert_eq!(group_rendered.clips.len(), 1);

    // 3. Turning `accept` off on the storyline lane keeps it a lane and
    //    only hides what is hung on it, its place kept; turning it back on
    //    brings both back (2026-12-04 作者定：视图绑一个层级 — it used to
    //    leave the view altogether).
    let placed_sl_before = t.read_with(cx, |t, _| {
        let sl = t
            .lanes()
            .into_iter()
            .find(|l| l.id == storyline_lane)
            .unwrap();
        (sl.clips[0].entry.clone(), sl.clips[0].at)
    });
    call(
        &lib,
        "timeline_view.place",
        json!({"book": id, "view": "t4-create-view", "entry": placed_sl_before.0, "at": 27.5}),
    );
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": storyline_lane, "overrides": {"accept": false}}),
    );
    sync_all(&host, &ws, &lib, &id, cx);
    t.read_with(cx, |t, _| {
        let sl = t
            .lanes()
            .into_iter()
            .find(|l| l.id == storyline_lane)
            .expect("a lane that takes nothing from elsewhere is still a lane");
        assert!(sl.clips.is_empty(), "what is hung on it is hidden");
        assert_eq!(sl.members, 0);
    });
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": storyline_lane, "overrides": {"accept": null}}),
    );
    sync_all(&host, &ws, &lib, &id, cx);
    t.read_with(cx, |t, _| {
        let sl = t
            .lanes()
            .into_iter()
            .find(|l| l.id == storyline_lane)
            .expect("storyline lane must return when accept is turned back on");
        assert_eq!(sl.clips.len(), 1);
        assert_eq!(sl.clips[0].entry, placed_sl_before.0);
        assert_eq!(sl.clips[0].at, 27.5);
    });
}

#[gpui::test]
fn cross_lane_drag_moves_hang_option_multi_hangs_sidebar_drop_detaches_and_narrow_cards_slice_whole_chars(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let v = book.v3().unwrap();
    let manuscript = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript") && e.parent.is_none())
        .unwrap()
        .id
        .clone();
    let storylines = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-storylines") && e.parent.is_none())
        .unwrap()
        .id
        .clone();
    let chapter = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": manuscript, "template": TPL_CHAPTER, "title": "第三章钟楼下"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lane_a = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": storylines, "template": TPL_STORYLINE, "title": "主线甲"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lane_b = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": storylines, "template": TPL_STORYLINE, "title": "支线乙"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "timeline_view.put",
        json!({"book": id, "view": {"id": "t9-drag-view", "name": "Drag View", "level": storylines}}),
    );
    // A Tab on lane_a: the left column lists what is hung on it.
    let lane_a_tab = call(
        &lib,
        "tab.put",
        json!({"book": id, "mount": {"kind": "entry", "entry": lane_a}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (host, cx) = visual(cx, &lib, &id);
    cx.update(|_, cx| dr_view_elements::init(cx));
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    sync_all(&host, &ws, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.select("t9-drag-view".into(), cx));
    let page = page_host(&ws, &lib, &id, cx);
    host.update(cx, |h, cx| {
        let sidebar = cx.new(|cx| Sidebar::new(page.clone(), cx));
        sidebar.update(cx, |s, cx| {
            s.sync(page, cx);
            s.choose(&lane_a_tab, cx);
        });
        h.sidebar = Some(sidebar);
        cx.notify();
    });
    sync_all(&host, &ws, &lib, &id, cx);

    let track_a: &'static str = Box::leak(format!("v3-track-{lane_a}").into_boxed_str());
    let track_b: &'static str = Box::leak(format!("v3-track-{lane_b}").into_boxed_str());
    let hosts_of = |lib: &Library, member: &str| -> Vec<String> {
        call(lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["member"] == member)
            .map(|m| m["host"].as_str().unwrap().to_owned())
            .collect()
    };

    // 1. Drag from left sidebar onto lane_a: hangs on lane_a, residence stays `manuscript`.
    let page = page_host(&ws, &lib, &id, cx);
    drag_entry_to(
        &host,
        EntryDrag::new(page, &chapter, "第三章钟楼下"),
        track_a,
        140.0,
        cx,
    );
    wait(cx, |_| hosts_of(&lib, &chapter) == vec![lane_a.clone()]);
    assert_eq!(
        Book::load(&lib, &id)
            .unwrap()
            .v3()
            .unwrap()
            .entry(&chapter)
            .unwrap()
            .parent
            .as_deref(),
        Some(manuscript.as_str())
    );
    sync_all(&host, &ws, &lib, &id, cx);

    let placements = || {
        Book::load(&lib, &id)
            .unwrap()
            .v3()
            .unwrap()
            .timeline_view("t9-drag-view")
            .unwrap()
            .placements
            .clone()
    };
    let before_move = placements();
    // 2. Drag clip from lane_a onto lane_b without ⌥: moves hang (`换一处挂`).
    let page = page_host(&ws, &lib, &id, cx);
    drag_entry_to(
        &host,
        EntryDrag::new(page, &chapter, "第三章钟楼下").with_timeline_clip("t9-drag-view", &lane_a),
        track_b,
        200.0,
        cx,
    );
    wait(cx, |_| hosts_of(&lib, &chapter) == vec![lane_b.clone()]);
    sync_all(&host, &ws, &lib, &id, cx);

    lib.undo(&Actor::User)
        .unwrap()
        .expect("one undo restores the hang and scale");
    assert_eq!(hosts_of(&lib, &chapter), vec![lane_a.clone()]);
    assert_eq!(placements(), before_move);
    sync_all(&host, &ws, &lib, &id, cx);

    // The hung row in the left column (on lane_a's Tab, the mark under its
    // name) also transfers its hang to the other lane, dragged by the row
    // itself onto the lane.
    let hung_row: &'static str = Box::leak(format!("kb-row-{lane_a}/~{chapter}").into_boxed_str());
    wait(cx, |cx| cx.debug_bounds(hung_row).is_some());
    let row = cx.debug_bounds(hung_row).unwrap();
    let lane = cx.debug_bounds(track_b).unwrap();
    drag_between(
        point(row.origin.x + px(60.), row.center().y),
        point(lane.origin.x + px(212.0), lane.center().y),
        Modifiers::none(),
        cx,
    );
    wait(cx, |_| hosts_of(&lib, &chapter) == vec![lane_b.clone()]);
    sync_all(&host, &ws, &lib, &id, cx);

    // 3. Drag clip from lane_b onto lane_a WITH ⌥: multi-hangs (`多挂一处`).
    let page = page_host(&ws, &lib, &id, cx);
    host.update(cx, |h, cx| {
        h.drag = Some(
            EntryDrag::new(page, &chapter, "第三章钟楼下")
                .with_timeline_clip("t9-drag-view", &lane_b),
        );
        cx.notify();
    });
    frame(cx);
    let source = cx.debug_bounds("t4-test-drag-source").unwrap().center();
    let bounds_a = cx.debug_bounds(track_a).unwrap();
    let drop_pt = point(bounds_a.origin.x + px(260.0), bounds_a.center().y);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::none()
    };
    cx.simulate_mouse_down(source, MouseButton::Left, alt);
    cx.simulate_mouse_move(source + point(px(8.), px(0.)), MouseButton::Left, alt);
    frame(cx);
    cx.simulate_mouse_move(drop_pt, MouseButton::Left, alt);
    frame(cx);
    cx.simulate_mouse_up(drop_pt, MouseButton::Left, alt);
    frame(cx);
    wait(cx, |_| hosts_of(&lib, &chapter).len() == 2);
    sync_all(&host, &ws, &lib, &id, cx);

    // 4. Drag clip from lane_a back onto left sidebar: detaches from lane_a (`摘名`),
    // keeping lane_b and residence untouched. The clip on the timeline is
    // dragged and let go over the left column, whose drop takes it.
    let clip: &'static str = Box::leak(format!("v3-clip-{lane_a}-{chapter}").into_boxed_str());
    wait(cx, |cx| cx.debug_bounds(clip).is_some());
    let from = cx.debug_bounds(clip).unwrap();
    let column = cx.debug_bounds("v3-sidebar").unwrap();
    drag_between(
        point(from.origin.x + px(12.), from.center().y),
        point(
            column.center().x,
            column.origin.y + column.size.height - px(24.),
        ),
        Modifiers::none(),
        cx,
    );
    wait(cx, |_| hosts_of(&lib, &chapter) == vec![lane_b.clone()]);
    assert_eq!(
        Book::load(&lib, &id)
            .unwrap()
            .v3()
            .unwrap()
            .entry(&chapter)
            .unwrap()
            .parent
            .as_deref(),
        Some(manuscript.as_str())
    );

    // 5. Whole-char narrowest card slicing: never clips half a character, never adds `…`.
    cx.update(|window, _| {
        let font = dr_ui::fonts::Role::Ui.font(dr_ui::fonts::weight::REGULAR);
        let one_or_two =
            model::slice_whole_chars("第三章钟楼下", 14.0, px(11.0), font.clone(), window);
        assert!(!one_or_two.is_empty());
        assert!(!one_or_two.contains('…'));
        assert!("第三章钟楼下".starts_with(&one_or_two));
        assert!(one_or_two.chars().count() <= 2);
        let full = model::slice_whole_chars("第三章钟楼下", 200.0, px(13.0), font, window);
        assert_eq!(full, "第三章钟楼下");
    });

    // 6. Pinch zooms horizontal scale, and ⌥+pinch zooms vertical lane height.
    // A point on the lane inside the window: the lane's paper reaches past
    // the panel's right edge (2026-12-03), its centre is off to the right.
    let track_center = {
        let b = cx.debug_bounds(track_b).unwrap();
        point(b.left() + px(120.), b.center().y)
    };
    cx.simulate_event(gpui::PinchEvent {
        position: track_center,
        delta: 0.25,
        modifiers: Modifiers::none(),
        phase: gpui::TouchPhase::Moved,
    });
    frame(cx);
    assert!(t.read_with(cx, |t, _| t.zoom() > 1.1));
    cx.simulate_event(gpui::PinchEvent {
        position: track_center,
        delta: 0.30,
        modifiers: alt,
        phase: gpui::TouchPhase::Moved,
    });
    frame(cx);
    assert!(t.read_with(cx, |t, _| t.zoom_y() > 1.1));
}
