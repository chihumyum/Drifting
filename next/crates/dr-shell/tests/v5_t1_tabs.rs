//! T1 (`kernel-v5.md` §5, §8): the left column's Tabs come from the project
//! definition, an entry's mark is its own or its template's, and an entry
//! opens in one tab.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    actions::Undo,
    book::{
        Book,
        v3::{BookV3, is_glyph_mark, mark},
    },
    nav::{Open, Target},
    pages::PageViewHost,
    v3::{self, Rendered, sidebar::Sidebar, tabs},
};
use dr_ui::sand;
use dr_workspace::{Actor, Workspace, commands::v3::types::TabMount};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, Pixels, Point, Render, ScrollDelta, ScrollEvent, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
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
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, id)
}

fn root_of(v: &BookV3, template: &str) -> String {
    v.entries
        .iter()
        .find(|e| e.template.as_deref() == Some(template) && e.parent.is_none())
        .unwrap()
        .id
        .clone()
}

struct DummyPart;
impl Render for DummyPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A window on `id`'s book, with stand-in level displays.
fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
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
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Shell, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if view.read_with(cx, |ws, cx| done(ws, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn sidebar(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Sidebar> {
    // The left column starts closed: open it, so the Tabs are drawn.
    if !view.read_with(cx, |ws, _| ws.left.open) {
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.toggle_left(window, cx)));
    }
    wait(view, cx, "the left column", |ws, _| ws.v3_sidebar.is_some());
    view.read_with(cx, |ws, _| ws.v3_sidebar.clone().unwrap())
}

fn host(
    view: &Entity<Shell>,
    lib: &Workspace,
    id: &str,
    cx: &mut VisualTestContext,
) -> PageViewHost {
    PageViewHost {
        workspace: view.downgrade(),
        library: lib.clone(),
        book_id: id.to_owned(),
        book: view.read_with(cx, |ws, _| ws.book.clone()),
    }
}

fn tabs_of(ws: &Shell) -> Vec<(String, TabMount)> {
    ws.book
        .v3()
        .unwrap()
        .project
        .tabs
        .iter()
        .map(|t| (t.id.clone(), t.mount.clone()))
        .collect()
}

/// The Tabs' names as the column shows them.
fn names(sidebar: &Entity<Sidebar>, cx: &mut VisualTestContext) -> Vec<String> {
    sidebar.read_with(cx, |s, cx| {
        s.state(cx)["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    })
}

fn tab_on(ws: &Shell, mount: &TabMount) -> Option<String> {
    tabs_of(ws)
        .into_iter()
        .find(|(_, m)| m == mount)
        .map(|(id, _)| id)
}

/// A level under `root`: the first entry living there that holds entries.
fn level_under(v: &BookV3, root: &str) -> String {
    v.levels[root]
        .children
        .iter()
        .find(|id| v.has_below(id))
        .unwrap()
        .clone()
}

#[gpui::test]
fn managing_adds_reorders_and_removes_tabs_named_after_their_mounts(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    // A writing project: 「全部」 and the four outermost levels first (the
    // seed adds 0.1's text materials after them), on 「全部」.
    assert_eq!(
        names(&sidebar, cx)[..5],
        ["全部", "书稿", "构想", "要素", "故事线"]
    );
    let root_tab = view.read_with(cx, |ws, _| tab_on(ws, &TabMount::Root).unwrap());
    sidebar.read_with(cx, |s, cx| {
        assert_eq!(
            s.state(cx)["selected"],
            json!(root_tab),
            "opens on 「全部」"
        );
    });
    let (manuscript, elements, category, chapter, chapter_parent) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let manuscript = root_of(v, "tpl-manuscript");
        let elements = root_of(v, "tpl-elements");
        let category = level_under(v, &elements);
        let chapter_entry = v
            .entries
            .iter()
            .find(|e| e.template.as_deref() == Some("tpl-chapter"))
            .unwrap();
        let chapter = chapter_entry.id.clone();
        let chapter_parent = chapter_entry.parent.clone().unwrap();
        (manuscript, elements, category, chapter, chapter_parent)
    });

    // A Tab is called by what it shows: renaming the entry renames it.
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": manuscript, "title": "正文"}),
    );
    wait(&view, cx, "the renamed entry", |ws, _| {
        ws.book.v3().unwrap().entry(&manuscript).unwrap().title == "正文"
    });
    pump(cx);
    assert_eq!(names(&sidebar, cx)[1], "正文");

    // Managing: what a Tab already shows and leaves are faint; a level no
    // Tab shows is lit. Non-draggable leaves under the lowest draggable level
    // start folded away until expanded.
    cx.update(|window, cx| sidebar.update(cx, |s, cx| s.set_managing(true, window, cx)));
    pump(cx);
    sidebar.read_with(cx, |s, cx| {
        let state = s.state(cx);
        assert_eq!(state["managing"], json!(true));
        let rows = state["structure"]["rows"].as_array().unwrap().clone();
        let lit = |row: &str| rows.iter().find(|r| r["row"] == row).unwrap()["lit"].clone();
        assert_eq!(lit("root"), json!(false));
        assert_eq!(lit(&manuscript), json!(false));
        assert_eq!(lit(&elements), json!(false));
        assert_eq!(lit(&category), json!(true));
        assert!(
            rows.iter().all(|r| r["row"] != json!(chapter)),
            "non-draggable leaves under the lowest draggable level start collapsed"
        );
        // No views to drag in: a Tab cannot mount one (DV, `kernel-v5.md`
        // §15 item 15).
        let views: Vec<String> = view
            .read(cx)
            .book
            .v3()
            .unwrap()
            .timeline_views
            .iter()
            .map(|tv| tv.id.clone())
            .collect();
        assert!(!views.is_empty());
        assert!(
            rows.iter()
                .all(|r| !views.iter().any(|v| r["row"] == json!(v)))
        );
    });
    // Expanding the collapsed lowest draggable level above `chapter` reveals it as faint (never lit).
    wait(&view, cx, "the left column open", |ws, _| {
        ws.left.shown() >= 1.0
    });
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let parent_fold = cx
        .debug_bounds(leak(format!("v3-structure-fold-{chapter_parent}")))
        .expect("collapsed level above chapter has a fold chevron");
    cx.simulate_click(parent_fold.center(), Modifiers::none());
    pump(cx);
    sidebar.read_with(cx, |s, cx| {
        let rows = s.state(cx)["structure"]["rows"].as_array().unwrap().clone();
        let row = rows
            .iter()
            .find(|r| r["row"] == json!(chapter))
            .expect("expanding chapter's parent level reveals the chapter");
        assert_eq!(row["lit"], json!(false), "a leaf is never a Tab");
    });
    // Lit is full strength, never the brush frame: in the left column the
    // frame says entries live right in that level (2026-12-06).
    assert!(
        cx.debug_bounds(leak(format!("v3-structure-row-{category}")))
            .is_some(),
        "the lit row is drawn"
    );
    assert!(
        cx.debug_bounds(leak(format!("v3-structure-entry-{category}-selected")))
            .is_none(),
        "a lit row is not drawn as a selected one"
    );

    // Dropped into the row: a Tab where the slot opened.
    let mount = TabMount::Entry {
        entry: category.clone(),
    };
    sidebar.update(cx, |s, cx| s.add_at(mount.clone(), 1, cx));
    wait(&view, cx, "the added Tab", |ws, _| {
        tab_on(ws, &mount).is_some()
    });
    let added = view.read_with(cx, |ws, _| tab_on(ws, &mount).unwrap());
    view.read_with(cx, |ws, _| assert_eq!(tabs_of(ws)[1].0, added));
    // It is lit no more, and the same thing never gets a second Tab.
    pump(cx);
    sidebar.read_with(cx, |s, cx| {
        let rows = s.state(cx)["structure"]["rows"].as_array().unwrap().clone();
        let row = rows.iter().find(|r| r["row"] == json!(category)).unwrap();
        assert_eq!(row["lit"], json!(false));
    });
    assert!(
        lib.call(&Actor::User, "tab.put", json!({"book": id, "mount": mount}),)
            .is_err(),
        "one Tab per thing"
    );

    // 「全部」 drags like any Tab and has no remove.
    sidebar.update(cx, |s, cx| s.move_to(&root_tab, 3, cx));
    wait(&view, cx, "「全部」 moved", |ws, _| {
        tabs_of(ws)[2].0 == root_tab
    });
    sidebar.update(cx, |s, cx| s.remove(&root_tab, cx));
    pump(cx);
    assert!(
        lib.call(
            &Actor::User,
            "tab.remove",
            json!({"book": id, "id": root_tab})
        )
        .is_err()
    );
    view.read_with(cx, |ws, _| assert!(tab_on(ws, &TabMount::Root).is_some()));

    // The badge removes a Tab, not what it shows; ⌘Z puts it back.
    sidebar.update(cx, |s, cx| s.remove(&added, cx));
    wait(&view, cx, "the removal", |ws, _| {
        tab_on(ws, &mount).is_none()
    });
    view.read_with(cx, |ws, _| {
        assert!(ws.book.v3().unwrap().entry(&category).is_some())
    });
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle().clone();
        focus.focus(window, cx);
    });
    cx.dispatch_action(Undo);
    wait(&view, cx, "the undo", |ws, _| tab_on(ws, &mount).is_some());

    // Managing again (the column takes the keyboard): Esc ends it.
    cx.update(|window, cx| {
        sidebar.update(cx, |s, cx| {
            s.set_managing(false, window, cx);
            s.set_managing(true, window, cx);
        })
    });
    pump(cx);
    cx.simulate_keystrokes("escape");
    pump(cx);
    sidebar.read_with(cx, |s, _| assert!(!s.is_managing()));
}

/// A Tab's chip in the managed row as it is drawn (`None`: not drawn, it
/// is in the hand).
fn chip(cx: &mut VisualTestContext, id: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(format!("v3-tab-chip-{id}").into_boxed_str()))
}

/// The gap where what is dragged would land.
fn gap(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds("v3-tab-slot")
}

/// Within the jiggle (a third of a pixel) of each other.
fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (f32::from(a.x) - f32::from(b.x)).abs() <= 1.5 && (f32::from(a.y) - f32::from(b.y)).abs() <= 1.5
}

/// The book's Tabs, in order, and its revision.
fn order(view: &Entity<Shell>, cx: &mut VisualTestContext) -> (Vec<String>, String) {
    view.read_with(cx, |ws, _| {
        (
            tabs_of(ws).into_iter().map(|(id, _)| id).collect(),
            ws.book.v3().unwrap().revision.clone(),
        )
    })
}

/// Managing, the column open and done sliding in, with the clock stopped
/// at the moment returned: the second, third and fourth Tabs as drawn, all
/// on the first line.
fn managed_row(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (Instant, Vec<String>, [Bounds<Pixels>; 3]) {
    let sidebar = sidebar(view, cx);
    wait(view, cx, "the left column open", |ws, _| {
        ws.left.shown() >= 1.0
    });
    let t0 = Instant::now();
    dr_ui::anim::freeze(Some(t0));
    cx.update(|window, cx| sidebar.update(cx, |s, cx| s.set_managing(true, window, cx)));
    pump(cx);
    let (ids, _) = order(view, cx);
    let drawn = [1, 2, 3].map(|i| chip(cx, &ids[i]).expect("drawn"));
    assert!(
        drawn
            .iter()
            .all(|b| near(point(b.left(), b.top()), point(b.left(), drawn[0].top()))),
        "one line: {drawn:?}"
    );
    (t0, ids, drawn)
}

/// Picks up the Tab drawn at `b`: pressed in its middle, the drag starts
/// past GPUI's threshold and the row hears of it from the next move, a
/// little right of the middle.
fn pick_up(b: Bounds<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(b.center(), MouseButton::Left, Modifiers::none());
    for dx in [3.0, 6.0] {
        cx.simulate_mouse_move(
            b.center() + point(px(dx), px(0.0)),
            MouseButton::Left,
            Modifiers::none(),
        );
        pump(cx);
    }
}

fn hand_to(at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    pump(cx);
}

/// Lets the row's clock run on to `t`.
fn at_time(t: Instant, cx: &mut VisualTestContext) {
    dr_ui::anim::freeze(Some(t));
    pump(cx);
}

/// Smoke 2026-12-03 (「没有drag indicator，Tab被移位的时候没动画」): picked
/// up, a Tab leaves its own place open as an outlined gap; over another
/// Tab's right half the gap goes after it and the Tabs between slide over on
/// the reorder's spring; let go, the Tab is shown in the gap at once (sliding
/// in from the copy in the hand) and the book has it there.
#[gpui::test]
fn a_dragged_tab_opens_its_gap_the_others_slide_and_it_lands_there(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let (t0, ids, [b, c, d]) = managed_row(&view, cx);
    let spacing = f32::from(c.left() - b.right());

    pick_up(b, cx);
    assert!(chip(cx, &ids[1]).is_none(), "in the hand");
    let home = gap(cx).expect("its own place stays open");
    assert!(near(home.origin, b.origin), "{home:?} {b:?}");
    assert!((f32::from(home.size.width - b.size.width)).abs() < 1.0);
    assert!(near(chip(cx, &ids[2]).unwrap().origin, c.origin));

    // Over the fourth Tab's right half: the gap goes after it.
    let over = point(d.right() - px(3.0), d.center().y);
    hand_to(over, cx);
    // The moment it moves the others are still where they were...
    assert!(near(chip(cx, &ids[2]).unwrap().origin, c.origin));
    assert!(near(chip(cx, &ids[3]).unwrap().origin, d.origin));
    // ... on their way a little later ...
    at_time(t0 + dr_ui::tokens::motion::SPRING_DURATION / 5, cx);
    let between = f32::from(chip(cx, &ids[2]).unwrap().left());
    assert!(
        between < f32::from(c.left()) - 1.0 && between > f32::from(b.left()) + 1.0,
        "sliding: {between}"
    );
    // ... and then each one along to the left, the gap after them.
    let settled = t0 + dr_ui::tokens::motion::SPRING_DURATION;
    at_time(settled, cx);
    let c_now = chip(cx, &ids[2]).unwrap();
    let d_now = chip(cx, &ids[3]).unwrap();
    assert!(near(c_now.origin, b.origin), "{c_now:?}");
    let d_left = b.left() + c.size.width + px(spacing);
    assert!(near(d_now.origin, point(d_left, b.top())), "{d_now:?}");
    let there = gap(cx).unwrap();
    assert!(
        near(
            there.origin,
            point(d_left + d.size.width + px(spacing), b.top())
        ),
        "{there:?}"
    );

    // Let go: in the gap at once, sliding in from the hand's copy.
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    pump(cx);
    assert!(gap(cx).is_none());
    let landed = chip(cx, &ids[1]).expect("shown again");
    assert!(
        f32::from(landed.left()) > f32::from(there.left()) + 1.0,
        "from the hand: {landed:?}"
    );
    at_time(settled + dr_ui::tokens::motion::SPRING_DURATION, cx);
    assert!(near(chip(cx, &ids[1]).unwrap().origin, there.origin));
    let mut moved = ids.clone();
    let tab = moved.remove(1);
    moved.insert(3, tab);
    wait(&view, cx, "the move", |ws, _| {
        tabs_of(ws)
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
            == moved
    });
    pump(cx);
    assert!(near(chip(cx, &ids[1]).unwrap().origin, there.origin));
    dr_ui::anim::freeze(None);
}

/// Smoke 2026-12-03 (「被拖走之后Tab还放不回之前的位置」): a Tab taken
/// elsewhere and brought back over its own place (its right half too, where
/// the row used to close up under the hand) shows its gap there again, and
/// let go there nothing moves and nothing is written. Taken off the row it
/// keeps its own gap open; let go off the row it goes back.
#[gpui::test]
fn a_tab_taken_away_goes_back_to_its_own_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let (t0, ids, [b, c, d]) = managed_row(&view, cx);
    let before = order(&view, cx);
    let spring = dr_ui::tokens::motion::SPRING_DURATION;

    // Elsewhere, then back over its own place's right half.
    pick_up(b, cx);
    hand_to(point(d.right() - px(3.0), d.center().y), cx);
    at_time(t0 + spring, cx);
    assert!(!near(gap(cx).unwrap().origin, b.origin));
    let own = point(b.left() + b.size.width * 0.75, b.center().y);
    hand_to(own, cx);
    at_time(t0 + spring * 2, cx);
    assert!(near(gap(cx).unwrap().origin, b.origin), "home again");
    assert!(near(chip(cx, &ids[2]).unwrap().origin, c.origin));
    assert!(near(chip(cx, &ids[3]).unwrap().origin, d.origin));
    cx.simulate_mouse_up(own, MouseButton::Left, Modifiers::none());
    pump(cx);
    at_time(t0 + spring * 3, cx);
    assert!(near(chip(cx, &ids[1]).unwrap().origin, b.origin));
    for _ in 0..5 {
        pump(cx);
    }
    assert_eq!(order(&view, cx), before, "nothing written");

    // Off the row, it keeps its own gap; over another Tab, the gap goes
    // there; off the row again, home; let go there, nothing moves.
    pick_up(b, cx);
    let off = point(b.center().x, b.bottom() + px(300.0));
    hand_to(off, cx);
    assert!(near(gap(cx).unwrap().origin, b.origin), "off the row: home");
    hand_to(point(d.right() - px(3.0), d.center().y), cx);
    at_time(t0 + spring * 4, cx);
    assert!(!near(gap(cx).unwrap().origin, b.origin));
    hand_to(off, cx);
    at_time(t0 + spring * 5, cx);
    assert!(near(gap(cx).unwrap().origin, b.origin), "off the row again");
    cx.simulate_mouse_up(off, MouseButton::Left, Modifiers::none());
    pump(cx);
    assert!(gap(cx).is_none());
    at_time(t0 + spring * 6, cx);
    assert!(near(chip(cx, &ids[1]).unwrap().origin, b.origin), "back");
    assert!(near(chip(cx, &ids[2]).unwrap().origin, c.origin));
    for _ in 0..5 {
        pump(cx);
    }
    assert_eq!(order(&view, cx), before, "nothing written");
    dr_ui::anim::freeze(None);
}

/// r1204 (the author's prototype 甲, 「先建后选」): the column's foot keeps
/// 「模板」 alone; 「新建条目」 left it for the 「新建」 page the dock's `+`
/// and ⌘N open (`dr-view-elements/tests/v5_new_page.rs`). Until r1204 a
/// press on the foot's 「新建条目」 made an entry under the selected Tab's
/// and opened it kept (smoke 2026-12-03).
#[gpui::test]
fn the_columns_foot_has_no_new_entry(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    let manuscript = view.read_with(cx, |ws, _| root_of(ws.book.v3().unwrap(), "tpl-manuscript"));
    sidebar.update(cx, |s, cx| s.select(&manuscript, cx));
    // Open and done sliding in, so what is drawn is the column's foot.
    wait(&view, cx, "the left column open", |ws, _| {
        ws.left.shown() >= 1.0
    });
    pump(cx);
    // 2026-12-09: custom templates UI is gated off by default in v1.
    assert!(
        cx.debug_bounds("v5-templates-plain").is_none(),
        "「模板」 hidden by default in v1"
    );
    assert!(
        cx.debug_bounds("v5-new-entry-plain").is_none(),
        "no 「新建条目」 at the column's foot"
    );
    cx.update(|_, cx| dr_shell::v3::set_custom_templates_enabled(true, cx));
    sidebar.update(cx, |_, cx| cx.notify());
    pump(cx);
    assert!(
        cx.debug_bounds("v5-templates-plain").is_some(),
        "「模板」 appears at the column's foot when custom templates are enabled"
    );
    assert!(
        cx.debug_bounds("v5-new-entry-plain").is_none(),
        "no 「新建条目」 at the column's foot"
    );
}

#[gpui::test]
fn the_selected_tab_goes_with_the_project(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    // Left on 「构想」 (on another device, say).
    let ideas_tab = {
        let book = Book::load(&lib, &id).unwrap();
        let v = book.v3().unwrap();
        let ideas = root_of(v, "tpl-ideas");
        v.project
            .tabs
            .iter()
            .find(|t| {
                t.mount
                    == TabMount::Entry {
                        entry: ideas.clone(),
                    }
            })
            .unwrap()
            .id
            .clone()
    };
    call(&lib, "tab.select", json!({"book": id, "id": ideas_tab}));
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    pump(cx);
    sidebar.read_with(cx, |s, cx| {
        assert_eq!(
            s.state(cx)["selected"],
            json!(ideas_tab),
            "opens where it was left"
        )
    });
    // Choosing another Tab is remembered in the project.
    let book_tab = view.read_with(cx, |ws, _| tabs_of(ws)[1].0.clone());
    sidebar.update(cx, |s, cx| s.choose(&book_tab, cx));
    wait(&view, cx, "the remembered Tab", |ws, _| {
        ws.book.v3().unwrap().project.selected_tab.as_deref() == Some(book_tab.as_str())
    });
}

/// The Tab prototype (2026-11-15): a row that does not fit scrolls sideways,
/// under an upright wheel as under a sideways one, so the last Tab can be
/// reached; the manage button stays outside, at the row's end. The strip
/// once laid its Tabs out as a block, stretched to its own width, so there
/// was nothing to scroll (sc-scenarios-v5, 2026-11-16).
#[gpui::test]
fn a_tab_row_that_does_not_fit_scrolls_sideways(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    for n in 0..6 {
        let entry = call(
            &lib,
            "entry.create",
            json!({"book": id, "title": format!("A rather long outermost entry {n}"), "template": "tpl-group"}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        call(
            &lib,
            "tab.put",
            json!({"book": id, "mount": {"kind": "entry", "entry": entry}}),
        );
    }
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    // The column slides open: measure the row once it is all there.
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.read_with(cx, |ws, _| ws.left.shown() < 1.0) {
        assert!(Instant::now() < deadline, "the left column opens");
        std::thread::sleep(Duration::from_millis(5));
        pump(cx);
    }
    pump(cx);
    let (first, last) = view.read_with(cx, |ws, _| {
        let tabs = tabs_of(ws);
        (tabs[0].0.clone(), tabs.last().unwrap().0.clone())
    });
    let selected =
        |cx: &mut VisualTestContext| sidebar.read_with(cx, |s, cx| s.state(cx)["selected"].clone());
    let strip = cx.debug_bounds("v3-tab-strip").expect("the Tab row");
    let end = point(strip.right() - px(3.), strip.center().y);
    let start = point(strip.left() + px(3.), strip.center().y);
    // The row overflows: what shows at its end is not the last Tab.
    cx.simulate_click(end, Modifiers::default());
    pump(cx);
    assert_ne!(selected(cx), json!(last), "the last Tab is past the edge");
    // An upright wheel scrolls it to the end.
    cx.simulate_mouse_move(strip.center(), None, Modifiers::default());
    cx.simulate_event(ScrollEvent {
        position: strip.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-20_000.))),
        ..Default::default()
    });
    pump(cx);
    cx.simulate_click(end, Modifiers::default());
    pump(cx);
    assert_eq!(
        selected(cx),
        json!(last),
        "the wheel brought the last Tab in"
    );
    // A sideways one scrolls it back to the start.
    cx.simulate_event(ScrollEvent {
        position: strip.center(),
        delta: ScrollDelta::Pixels(point(px(20_000.), px(0.))),
        ..Default::default()
    });
    pump(cx);
    cx.simulate_click(start, Modifiers::default());
    pump(cx);
    assert_eq!(selected(cx), json!(first), "and back to the first");
    // The strip keeps to its column; the manage button stays past it, at
    // the row's end, wherever the Tabs are scrolled.
    assert_eq!(cx.debug_bounds("v3-tab-strip"), Some(strip));
    let row = cx.debug_bounds("v3-tab-row").expect("the row");
    assert!(
        row.right() - strip.right() >= px(20.),
        "room for the manage button: {row:?} {strip:?}"
    );
}

/// The Tab prototype (2026-11-15): a project left on a Tab that is gone
/// since (removed on another device, say) opens on the first Tab, not on
/// 「全部」; only a project never left on a Tab opens on 「全部」.
#[gpui::test]
fn opening_on_a_tab_that_is_gone_goes_to_the_first_tab(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (ideas_tab, first_other) = {
        let book = Book::load(&lib, &id).unwrap();
        let v = book.v3().unwrap();
        let ideas = root_of(v, "tpl-ideas");
        let ideas_tab = v
            .project
            .tabs
            .iter()
            .find(|t| {
                t.mount
                    == TabMount::Entry {
                        entry: ideas.clone(),
                    }
            })
            .unwrap()
            .id
            .clone();
        (ideas_tab, v.project.tabs[1].id.clone())
    };
    // 「全部」 dragged to the end, so the first Tab is another one.
    call(
        &lib,
        "tab.move",
        json!({"book": id, "id": "tab-all", "place": "last"}),
    );
    call(&lib, "tab.select", json!({"book": id, "id": ideas_tab}));
    call(&lib, "tab.remove", json!({"book": id, "id": ideas_tab}));
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    pump(cx);
    sidebar.read_with(cx, |s, cx| {
        assert_eq!(s.state(cx)["selected"], json!(first_other), "the first Tab")
    });
}

#[gpui::test]
fn a_tab_whose_mount_is_gone_fades_comes_back_and_can_be_removed(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    let (ideas, storylines, view_id) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        (
            root_of(v, "tpl-ideas"),
            root_of(v, "tpl-storylines"),
            v.timeline_views[0].id.clone(),
        )
    });

    // A Tab on the book: faint once the project's book is off.
    sidebar.update(cx, |s, cx| s.add_at(TabMount::Book, usize::MAX, cx));
    wait(&view, cx, "the book Tab", |ws, _| {
        tab_on(ws, &TabMount::Book).is_some()
    });
    call(
        &lib,
        "project.update",
        json!({"book": id, "has_book": false}),
    );
    wait(&view, cx, "the book off", |ws, _| {
        ws.book.v3().unwrap().project.book.is_none()
    });
    pump(cx);
    sidebar.read_with(cx, |s, cx| {
        let tabs = s.state(cx)["tabs"].as_array().unwrap().clone();
        let book = tabs.iter().find(|t| t["mount"]["kind"] == "book").unwrap();
        assert_eq!(book["gone"], json!(true), "the Tab stays, faded");
        assert_eq!(book["name"], json!("成书"));
    });

    // The storylines' level in Recently Deleted: faint, called as before;
    // restored, it is lit again.
    let mount = TabMount::Entry {
        entry: storylines.clone(),
    };
    call(&lib, "entry.trash", json!({"book": id, "id": storylines}));
    wait(&view, cx, "the trash", |ws, _| {
        ws.book.v3().unwrap().entry(&storylines).is_none()
    });
    view.read_with(cx, |ws, cx| {
        let v = ws.book.v3().unwrap();
        assert!(tabs::is_gone(v, &mount));
        assert_eq!(tabs::mount_name(v, &mount, cx).as_ref(), "故事线");
    });
    call(&lib, "entry.restore", json!({"book": id, "id": storylines}));
    wait(&view, cx, "the restore", |ws, _| {
        !tabs::is_gone(ws.book.v3().unwrap(), &mount)
    });

    // A Tab cannot mount a view (DV, `kernel-v5.md` §15 item 15). One a
    // book stored before reads as gone while the view is still there, is
    // called by the view's name, and its 「去掉这个 Tab」 removes it and goes
    // back to the first Tab.
    let view_mount = TabMount::View {
        view: view_id.clone(),
    };
    let (book_id, stored_view) = (
        dr_model::id::BookId::parse(&id).unwrap(),
        dr_model::id::TimelineViewId::parse(&view_id).unwrap(),
    );
    lib.library()
        .open_doc(&format!("book:{id}"), dr_store::OpenDoc::Existing)
        .unwrap()
        .write(dr_store::Origin::Import, move |doc| {
            dr_doc::v3::BorrowedBookV3::new(doc, &book_id)
                .unwrap()
                .txn()
                .project()
                .put_tab(&dr_model::v3::ProjectTab {
                    id: dr_model::id::TabId::parse("tab-old-view").unwrap(),
                    pos: None,
                    mount: dr_model::v3::TabMount::View { view: stored_view },
                    gone_title: None,
                })
                .unwrap();
        })
        .unwrap();
    wait(&view, cx, "the old view Tab", |ws, _| {
        tab_on(ws, &view_mount).is_some()
    });
    view.read_with(cx, |ws, cx| {
        let v = ws.book.v3().unwrap();
        assert!(v.timeline_view(&view_id).is_some(), "the view is there");
        assert!(tabs::is_gone(v, &view_mount));
        let name = v.timeline_view(&view_id).unwrap().name.clone();
        assert_eq!(tabs::mount_name(v, &view_mount, cx).as_ref(), name);
    });
    let view_tab = view.read_with(cx, |ws, _| tab_on(ws, &view_mount).unwrap());
    sidebar.update(cx, |s, cx| {
        s.choose(&view_tab, cx);
        s.remove_gone(&view_tab, cx);
    });
    wait(&view, cx, "the gone Tab removed", |ws, _| {
        tab_on(ws, &view_mount).is_none()
    });
    let first = view.read_with(cx, |ws, _| tabs_of(ws)[0].0.clone());
    sidebar.read_with(cx, |s, cx| {
        assert_eq!(s.state(cx)["selected"], json!(first))
    });

    // The ideas' Tab removed: the level is mounted nowhere, and still opens.
    let ideas_tab = view.read_with(cx, |ws, _| {
        tab_on(
            ws,
            &TabMount::Entry {
                entry: ideas.clone(),
            },
        )
        .unwrap()
    });
    sidebar.update(cx, |s, cx| s.remove(&ideas_tab, cx));
    wait(&view, cx, "the removal", |ws, _| {
        tabs_of(ws).iter().all(|t| t.0 != ideas_tab)
    });
    let target = Target::Entry {
        id: ideas.parse().unwrap(),
        module: None,
    };
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    wait(&view, cx, "the ideas page", |ws, cx| {
        ws.editors
            .get(&target.key())
            .and_then(|p| p.v3.clone())
            .is_some_and(|page| page.read(cx).synced)
    });
    view.read_with(cx, |ws, cx| {
        let page = ws.editors[&target.key()].v3.clone().unwrap();
        let page = page.read(cx);
        let below = page.sections.iter().find(|s| s.kind == "children").unwrap();
        assert!(below.registered, "the level shows what lives under it");
    });
}

#[gpui::test]
fn an_entry_opens_in_one_tab_from_the_home_page_and_from_the_left_column(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let chapter = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        v.entries
            .iter()
            .find(|e| e.template.as_deref() == Some("tpl-chapter"))
            .unwrap()
            .id
            .clone()
    });
    let from_column = Target::Entry {
        id: chapter.parse().unwrap(),
        module: None,
    };
    let from_home = Target::Entry {
        id: chapter.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    };
    view.update(cx, |ws, cx| ws.open(from_column.clone(), Open::PREVIEW, cx));
    pump(cx);
    view.update(cx, |ws, cx| ws.open(from_home.clone(), Open::KEEP, cx));
    pump(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.nav.tabs().len(), 1);
        assert!(ws.nav.is_selected(&from_column) && ws.nav.is_selected(&from_home));
        assert_eq!(ws.editors.len(), 1, "one page");
    });
}

/// One entry is one page, whichever module a target names: closing an
/// entry's tab and opening it again by module in the same frame turns to
/// no other page. It used to turn from `entry:X` to `entry:X/<module>`,
/// drawing the one page view twice in a frame, underneath and in front;
/// with accessibility on, its focused element claimed the focus twice and
/// GPUI's debug builds panicked (sc-scenarios-v5, 2026-11-16). The test
/// platform has no accessibility, so this watches the turn itself.
#[gpui::test]
fn closing_an_entrys_tab_and_opening_it_by_module_in_one_frame_turns_no_page(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let chapters: Vec<String> = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        v.entries
            .iter()
            .filter(|e| e.template.as_deref() == Some("tpl-chapter"))
            .map(|e| e.id.clone())
            .take(2)
            .collect()
    });
    let page = Target::Entry {
        id: chapters[0].parse().unwrap(),
        module: None,
    };
    let by_module = Target::Entry {
        id: chapters[0].parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    };
    let turning = |cx: &mut VisualTestContext| cx.debug_bounds("page-main-under").is_some();
    // The home page turns to the entry's; let the turn finish.
    view.update(cx, |ws, cx| ws.open(page.clone(), Open::KEEP, cx));
    pump(cx);
    assert!(turning(cx), "the home page turns to the entry's");
    let deadline = Instant::now() + Duration::from_secs(10);
    while turning(cx) {
        assert!(Instant::now() < deadline, "the turn ends");
        std::thread::sleep(Duration::from_millis(5));
        pump(cx);
    }
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        Some(page.clone())
    );
    // Closed and opened again by module before the next frame: what
    // `CloseActiveTab` does, then an open, in one update (the test platform
    // draws at the end of each).
    view.update(cx, |ws, cx| {
        assert!(ws.nav.close_active(), "the tab closes");
        assert!(ws.nav.current() != Some(&page));
        ws.open(by_module.clone(), Open::KEEP, cx);
    });
    pump(cx);
    view.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&by_module)));
    assert!(!turning(cx), "the same page: nothing to turn from");
    // Another entry still turns the page.
    let other = Target::Entry {
        id: chapters[1].parse().unwrap(),
        module: None,
    };
    view.update(cx, |ws, cx| ws.open(other, Open::KEEP, cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(turning(cx), "another page turns in");
}

#[gpui::test]
fn a_mark_is_the_entrys_own_or_its_templates_and_every_surface_follows(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let (chapter, template) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let e = v
            .entries
            .iter()
            .find(|e| e.template.as_deref() == Some("tpl-chapter"))
            .unwrap();
        (e.id.clone(), e.template.clone().unwrap())
    });
    let target = Target::Entry {
        id: chapter.parse().unwrap(),
        module: None,
    };
    let seal = view.read_with(cx, |ws, _| ws.book.mark(&target).0);
    assert!(matches!(seal, sand::Kind::Chapter(_)));

    // One character of its own: every surface draws it (the left column,
    // tab pills and hover cards all read the book's mark).
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": chapter, "mark": "岬"}),
    );
    wait(&view, cx, "the mark", |ws, _| {
        matches!(ws.book.mark(&target).0, sand::Kind::Glyph(_))
    });
    view.read_with(cx, |ws, _| {
        let sand::Kind::Glyph(glyph) = ws.book.mark(&target).0 else {
            unreachable!()
        };
        assert_eq!(glyph.text().as_ref(), "岬");
        assert_eq!(
            ws.book
                .v3()
                .unwrap()
                .appearance(&chapter)
                .unwrap()
                .mark
                .as_deref(),
            Some("岬")
        );
    });
    // A sand mark of its own.
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": chapter, "mark": "compass"}),
    );
    wait(&view, cx, "the sand mark", |ws, _| {
        ws.book.mark(&target).0 == sand::Kind::Storyline
    });
    // ⌘Z: the character again.
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle().clone();
        focus.focus(window, cx);
    });
    cx.dispatch_action(Undo);
    wait(&view, cx, "the undo", |ws, _| {
        matches!(ws.book.mark(&target).0, sand::Kind::Glyph(_))
    });
    // Back to the template's: it follows the template's mark.
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": chapter, "mark": null}),
    );
    wait(&view, cx, "the template's mark", |ws, _| {
        matches!(ws.book.mark(&target).0, sand::Kind::Chapter(_))
    });
    let mut tpl = view.read_with(cx, |ws, _| {
        serde_json::to_value(ws.book.v3().unwrap().template(&template).unwrap()).unwrap()
    });
    tpl["mark"] = json!("🌊");
    call(
        &lib,
        "entry_template.put",
        json!({"book": id, "template": tpl}),
    );
    wait(
        &view,
        cx,
        "the template's character",
        |ws, _| matches!(ws.book.mark(&target).0, sand::Kind::Glyph(g) if g.text().as_ref() == "🌊"),
    );
}

#[test]
fn marks_are_sand_names_or_one_character() {
    assert!(matches!(
        mark(Some("file-text"), "x"),
        sand::Kind::Chapter(_)
    ));
    assert_eq!(mark(Some("square"), "x"), sand::Kind::Element);
    assert!(matches!(mark(Some("岬"), "x"), sand::Kind::Glyph(_)));
    assert!(matches!(mark(Some("a"), "x"), sand::Kind::Glyph(_)));
    assert!(matches!(mark(Some("👩‍👩‍👧"), "x"), sand::Kind::Glyph(_)));
    // A name this build does not know is the square seal, not its letters.
    assert_eq!(mark(Some("future-mark"), "x"), sand::Kind::Element);
    assert!(!is_glyph_mark("future-mark") && !is_glyph_mark("ab") && !is_glyph_mark(""));
}

#[gpui::test]
fn dragging_in_the_book_tab_moves_in_the_dropped_layer(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());

    // The book reads from the root (DW): dragging in the Tab mounted on it
    // changes the order of the layer it is dropped in, here 书稿's manual
    // order.
    let (first, second, parent) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        assert!(v.project.book.is_some());
        let seq = v.book_entries();
        let parent = v.entry(&seq[0]).unwrap().parent.clone();
        let second = seq
            .iter()
            .skip(1)
            .find(|e| v.entry(e).unwrap().parent == parent)
            .unwrap()
            .clone();
        (seq[0].clone(), second, parent.unwrap())
    });
    let h = host(&view, &lib, &id, cx);
    cx.update(|_, cx| tabs::drop_in_book(&h, &second, &first, false, cx));
    wait(&view, cx, "the manual order", |ws, _| {
        let v = ws.book.v3().unwrap();
        let children = &v.levels[&parent].children;
        children.iter().position(|x| *x == second) < children.iter().position(|x| *x == first)
    });
    view.read_with(cx, |ws, _| {
        let seq = ws.book.v3().unwrap().book_entries();
        assert!(seq.iter().position(|x| *x == second) < seq.iter().position(|x| *x == first));
    });
}

/// `Book::load` alone (no window): a lane holds what is hung on it, along
/// the view's scale (DV, `kernel-v5.md` §16 「泳道」).
#[test]
fn a_lane_lists_what_is_hung_on_it_along_its_scale() {
    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let v = book.v3().unwrap();
    let tv = &v.timeline_views[0];
    assert!(!tv.lanes.is_empty());
    for lane in &tv.lanes {
        let order = v.lane_entries(tv, lane);
        let at: Vec<Option<f64>> = order
            .iter()
            .map(|e| tv.placements.iter().find(|p| p.entry == *e).map(|p| p.at))
            .collect();
        let placed: Vec<f64> = at.iter().flatten().copied().collect();
        assert!(placed.windows(2).all(|w| w[0] <= w[1]), "along the scale");
        // Unplaced ones last.
        let first_unplaced = at.iter().position(Option::is_none).unwrap_or(at.len());
        assert!(at[first_unplaced..].iter().all(Option::is_none));
        // What is hung on it, each once; what only lives under it is not.
        let level = &v.levels[lane];
        let mut expect: Vec<&String> = level.members.iter().collect();
        expect.sort();
        expect.dedup();
        let mut got: Vec<&String> = order.iter().collect();
        got.sort();
        assert_eq!(got, expect);
    }
}

/// T9 review item 5: the left column redraws every frame. What its filled
/// Tab shows is refreshed when the book changes, not on every redraw (a
/// refresh sorts the whole list and may read update times from the
/// library). Since r1204 a filled Tab shows its board (`FillLayout`); the
/// list is the unfilled column's.
#[gpui::test]
fn a_filled_tab_refreshes_its_board_only_when_the_book_changes(cx: &mut TestAppContext) {
    use dr_shell::workspace::FillPlace;
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let refreshes = Rc::new(Cell::new(0usize));
    let made = Rc::new(Cell::new(0usize));
    let (count, makes) = (refreshes.clone(), made.clone());
    cx.update(|_, cx| {
        v3::add_level_display(cx, "board", move |_, _, cx| {
            makes.set(makes.get() + 1);
            let count = count.clone();
            Rendered::new(cx.new(|_| DummyPart)).on_refresh(move |_, _| count.set(count.get() + 1))
        });
    });
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            ws.enter_fill(FillPlace::Left, window, cx);
        })
    });
    wait(&view, cx, "the filled column", |ws, _| {
        ws.is_filled(FillPlace::Left) && ws.fill_progress(FillPlace::Left) >= 1.0
    });
    wait(&view, cx, "the filled board", |_, _| made.get() > 0);
    let before = refreshes.get();
    for _ in 0..12 {
        // Every frame draws the column again.
        sidebar.update(cx, |_, cx| cx.notify());
        pump(cx);
    }
    assert_eq!(
        refreshes.get(),
        before,
        "redrawing with the same book refreshes nothing"
    );
    let revision = view.read_with(cx, |ws, _| ws.book.v3().unwrap().revision.clone());
    let root = view.read_with(cx, |ws, _| root_of(ws.book.v3().unwrap(), "tpl-manuscript"));
    call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": root, "template": "tpl-chapter", "title": "Synthetic refresh"}),
    );
    wait(&view, cx, "the new book", |ws, _| {
        ws.book.v3().is_some_and(|v| v.revision != revision)
    });
    pump(cx);
    let after = refreshes.get();
    assert!(after > before, "a new book refreshes the board");
    for _ in 0..12 {
        sidebar.update(cx, |_, cx| cx.notify());
        pump(cx);
    }
    assert_eq!(refreshes.get(), after);
}

/// What a left Tab shows, as a box that says which level it is: where the
/// panel lays it out, frame by frame.
struct PanelProbe(String);
impl Render for PanelProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let selector = self.0.clone();
        div().size_full().debug_selector(move || selector)
    }
}

fn probe_of(level: &str) -> String {
    if level.is_empty() {
        "left-probe-root".into()
    } else {
        format!("left-probe-{level}")
    }
}

fn probe_bounds(cx: &mut VisualTestContext, level: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(probe_of(level).into_boxed_str()))
}

/// The level a Tab on the root or an entry shows.
fn level_of(mount: &TabMount) -> String {
    match mount {
        TabMount::Entry { entry } => entry.clone(),
        _ => String::new(),
    }
}

/// `half` switched to `tab` with the clock held, then let run on past the
/// sidebars' push and the Tab's glass block (both 265 ms): the new
/// Tab's panel stands where it lands, at `place`, from the first frame on.
fn switch_in_place(
    half: &Entity<Sidebar>,
    tab: &(String, TabMount),
    place: Bounds<Pixels>,
    cx: &mut VisualTestContext,
) {
    let t0 = Instant::now();
    at_time(t0, cx);
    half.update(cx, |s, cx| s.choose(&tab.0, cx));
    let level = level_of(&tab.1);
    for ms in [0u64, 16, 60, 130, 200, 265, 400, 600] {
        at_time(t0 + Duration::from_millis(ms), cx);
        assert_eq!(
            probe_bounds(cx, &level),
            Some(place),
            "{ms} ms after the switch to {level:?}, the panel is where it lands"
        );
    }
    dr_ui::anim::freeze(None);
}

/// The author, 2026-12-03, of the right column: 「右栏切Tab的Panel内部内容
/// 的左右滑动的动效删了吧。看着太累了」, and the left column alike (12-03,
/// daytime): a Tab switch changes the panel in place, in one half and in
/// either of two halves; only the Tab's glass block moves.
#[gpui::test]
fn a_left_tab_switch_changes_the_panel_in_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|_, cx| {
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |host, _, cx| {
                let selector = probe_of(&host.level);
                Rendered::new(cx.new(move |_| PanelProbe(selector)))
            });
        }
    });
    cx.simulate_resize(gpui::size(px(1800.0), px(900.0)));
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let primary = sidebar(&view, cx);
    wait(&view, cx, "the column open", |ws, _| ws.left.shown() >= 1.0);
    let tabs = view.read_with(cx, |ws, _| {
        tabs_of(ws)
            .into_iter()
            .filter(|(_, m)| matches!(m, TabMount::Root | TabMount::Entry { .. }))
            .collect::<Vec<_>>()
    });
    assert!(tabs.len() >= 4, "「全部」 and three levels: {tabs:?}");

    // One half.
    primary.update(cx, |s, cx| s.choose(&tabs[0].0, cx));
    pump(cx);
    pump(cx);
    let place = probe_bounds(cx, &level_of(&tabs[0].1)).expect("the first Tab's panel");
    assert!(place.size.width > px(100.0), "a panel: {place:?}");
    switch_in_place(&primary, &tabs[1], place, cx);
    switch_in_place(&primary, &tabs[0], place, cx);

    // Two halves: each half's panel changes in place too.
    view.update(cx, |ws, cx| {
        ws.left.width = 1000.0;
        cx.notify();
    });
    wait(&view, cx, "two left halves", |ws, _| {
        ws.left.panes.is_split() && ws.v3_sidebar_secondary.is_some()
    });
    let secondary = view.read_with(cx, |ws, _| ws.v3_sidebar_secondary.clone().unwrap());
    primary.update(cx, |s, cx| s.choose(&tabs[0].0, cx));
    secondary.update(cx, |s, cx| s.choose(&tabs[1].0, cx));
    pump(cx);
    pump(cx);
    let outer = probe_bounds(cx, &level_of(&tabs[0].1)).expect("the outer half's panel");
    let inner = probe_bounds(cx, &level_of(&tabs[1].1)).expect("the inner half's panel");
    assert!(outer.right() <= inner.left(), "{outer:?} {inner:?}");
    switch_in_place(&secondary, &tabs[2], inner, cx);
    switch_in_place(&primary, &tabs[3], outer, cx);
}

/// Where the left Tab row's glass block is painted (its left edge): the
/// quad of the page's colour as tall as the row, inside the row.
fn tab_block(cx: &mut VisualTestContext) -> Option<f32> {
    let row = cx.debug_bounds("v3-level-tabs")?;
    cx.update(|window, cx| {
        let page: gpui::Background = dr_ui::Theme::of(window, cx).palette.page.solid().into();
        let scale = window.scale_factor();
        let row = row.scale(scale);
        let blocks: Vec<f32> = window
            .painted_quads()
            .iter()
            .filter(|q| {
                q.background == page
                    && (q.bounds.size.height.0 - row.size.height.0).abs() <= scale
                    && q.bounds.origin.y.0 >= row.origin.y.0 - scale
                    && q.bounds.bottom().0 <= row.bottom().0 + scale
            })
            .map(|q| q.bounds.origin.x.0 / scale)
            .collect();
        assert!(blocks.len() <= 1, "one glass block in the row: {blocks:?}");
        blocks.first().copied()
    })
}

/// 2026-12-04, the author (r1204b): the left column's Tab glass block goes
/// over on the right column's push, 265 ms, slow first and then fast,
/// landing without overshoot; it went on the 520 ms spring.
#[gpui::test]
fn the_left_tabs_glass_block_goes_over_on_the_push(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.simulate_resize(gpui::size(px(1800.0), px(900.0)));
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let primary = sidebar(&view, cx);
    wait(&view, cx, "the column open", |ws, _| ws.left.shown() >= 1.0);
    let tabs = view.read_with(cx, |ws, _| {
        tabs_of(ws)
            .into_iter()
            .filter(|(_, m)| matches!(m, TabMount::Root | TabMount::Entry { .. }))
            .collect::<Vec<_>>()
    });
    assert!(tabs.len() >= 3, "「全部」 and two levels: {tabs:?}");
    primary.update(cx, |s, cx| s.choose(&tabs[0].0, cx));
    pump(cx);
    pump(cx);
    let from = tab_block(cx).expect("the block under the first Tab");

    let t0 = Instant::now();
    at_time(t0, cx);
    primary.update(cx, |s, cx| s.choose(&tabs[2].0, cx));
    at_time(t0, cx);
    at_time(t0 + Duration::from_secs(2), cx);
    let to = tab_block(cx).expect("the block under the third Tab");
    assert!(
        to - from > 20.0,
        "the third Tab is further right: {from} → {to}"
    );
    let push = dr_ui::tokens::motion::PUSH;
    for ms in [0u64, 33, 66, 130, 200, 240, 265, 400] {
        at_time(t0 + Duration::from_millis(ms), cx);
        let x = tab_block(cx).expect("the block");
        let k = push.easing.at((ms as f32 / 265.0).min(1.0));
        let want = from + (to - from) * k;
        assert!(
            (x - want).abs() <= 0.75,
            "{ms} ms after the switch the block is at {x}, the push puts it at {want}"
        );
        assert!(x <= to + 0.5, "{ms} ms: past where it lands ({x} > {to})");
    }
    dr_ui::anim::freeze(None);
}

#[gpui::test]
fn managing_expands_to_lowest_draggable_level_and_chevron_toggles_leaves(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let sidebar = sidebar(&view, cx);
    wait(&view, cx, "the left column open", |ws, _| {
        ws.left.shown() >= 1.0
    });

    // Build a 3-tier branch under Manuscript: Manuscript -> Volume (level) -> Leaf Chapter,
    // while also checking Elements -> Category (level) -> Element leaf, and a direct leaf branch.
    let (manuscript, elements, category, element_leaf) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let manuscript = root_of(v, "tpl-manuscript");
        let elements = root_of(v, "tpl-elements");
        let category = level_under(v, &elements);
        let element_leaf = v.levels[&category]
            .children
            .iter()
            .find(|cid| !v.has_below(cid))
            .expect("a non-draggable leaf under category")
            .clone();
        (manuscript, elements, category, element_leaf)
    });

    // Create a nested draggable level (`Volume`) under Manuscript and a non-draggable leaf under it.
    let volume = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": manuscript,
            "title": "第一卷",
            "level": true,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let vol_chapter = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": volume,
            "title": "卷内章节",
            "level": false,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Also create a top-level draggable root whose ONLY children are non-draggable leaves:
    // that root itself is the lowest draggable level, so it must start collapsed.
    let flat_root = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "title": "散稿",
            "level": true,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let flat_leaf = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": flat_root,
            "title": "散稿叶子",
            "level": false,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    wait(
        &view,
        cx,
        "volume, chapter, and flat root in snapshot",
        |ws, _| {
            ws.book.v3().is_some_and(|v| {
                v.entry(&volume).is_some()
                    && v.entry(&vol_chapter).is_some()
                    && v.entry(&flat_root).is_some()
                    && v.entry(&flat_leaf).is_some()
            })
        },
    );

    // Enter manage mode: ancestors with draggable descendants stay expanded down to
    // the lowest draggable level (`volume`, `category`), while levels whose children
    // are all non-draggable leaves (`volume`, `category`, `flat_root`) start collapsed.
    cx.update(|window, cx| sidebar.update(cx, |s, cx| s.set_managing(true, window, cx)));
    pump(cx);
    let row_ids = |cx: &mut VisualTestContext| -> Vec<String> {
        sidebar.read_with(cx, |s, cx| {
            s.state(cx)["structure"]["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["row"].as_str().unwrap().to_owned())
                .collect()
        })
    };
    let rows = row_ids(cx);
    assert!(rows.contains(&manuscript), "manuscript root shown");
    assert!(
        rows.contains(&volume),
        "manuscript expands because it has a draggable descendant (volume)"
    );
    assert!(
        !rows.contains(&vol_chapter),
        "volume collapses because all its descendants are non-draggable leaves"
    );
    assert!(rows.contains(&elements), "elements root shown");
    assert!(
        rows.contains(&category),
        "elements expands down to its lowest draggable level (category)"
    );
    assert!(
        !rows.contains(&element_leaf),
        "category collapses its non-draggable element leaves"
    );
    assert!(rows.contains(&flat_root), "flat root level shown");
    assert!(
        !rows.contains(&flat_leaf),
        "flat root collapses directly when all its children are non-draggable leaves"
    );

    // Manual chevron click expands `volume` to show its non-draggable leaf, and clicking again folds it.
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let vol_chevron = cx
        .debug_bounds(leak(format!("v3-structure-fold-{volume}")))
        .expect("volume fold chevron is drawn");
    cx.simulate_click(vol_chevron.center(), Modifiers::none());
    pump(cx);
    assert!(
        row_ids(cx).contains(&vol_chapter),
        "clicking volume chevron expands its non-draggable leaf"
    );

    let vol_chevron = cx
        .debug_bounds(leak(format!("v3-structure-fold-{volume}")))
        .expect("volume fold chevron stays drawn when open");
    cx.simulate_click(vol_chevron.center(), Modifiers::none());
    pump(cx);
    assert!(
        !row_ids(cx).contains(&vol_chapter),
        "clicking volume chevron again collapses its leaf"
    );

    // Manually expand again, exit manage mode, and re-enter: fold state resets to default.
    let vol_chevron = cx
        .debug_bounds(leak(format!("v3-structure-fold-{volume}")))
        .expect("volume fold chevron");
    cx.simulate_click(vol_chevron.center(), Modifiers::none());
    pump(cx);
    assert!(row_ids(cx).contains(&vol_chapter));
    cx.update(|window, cx| {
        sidebar.update(cx, |s, cx| {
            s.set_managing(false, window, cx);
            s.set_managing(true, window, cx);
        })
    });
    pump(cx);
    assert!(
        !row_ids(cx).contains(&vol_chapter),
        "re-entering manage mode resets folds to lowest draggable level"
    );
}
