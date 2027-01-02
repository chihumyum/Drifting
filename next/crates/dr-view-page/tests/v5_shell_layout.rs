//! The shell's layout around the paper (2026-12-03, `k4-panel-fill.md`,
//! `f6-shell.md` §3) on GPUI's test platform, over dr-testkit's 《慢钟》: a
//! side fill lies over the paper, which neither moves nor rewraps, and the
//! pill row stays where it is unless its pills need the fill's room; a
//! split column's half by the window's edge
//! stays put through a fill; the right moons stand left of the right Tabs
//! and stay put; the split toggle by the moons switches the halves, and a
//! half's selected Tab closes nothing; the wheel over the pill row leaves
//! the page where it is; a side fill leaves the bottom panel where and as it
//! was, under it; the wheel over the desk beside the paper's column scrolls
//! the page (2026-12-05), a template's page too, and a sideways swipe or a
//! mouse wheel there does what it does over the paper, while the pills, the
//! columns, the bottom panel and a fill keep a sideways swipe (r1205 F2);
//! immersive writing slides the columns and the bottom panel away and back
//! (2026-12-06); an entry's sheet widens with 「纸张宽度」 until it touches
//! the columns (2026-12-06).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::nav::{Open, Target};
use dr_shell::pages::{self, BottomPanel};
use dr_shell::panes::PaneId;
use dr_shell::settings::registry;
use dr_shell::workspace::{DOCK_ROW, FillPlace, RightTab};
use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, Pixels, Render, ScrollDelta, ScrollEvent, ScrollSource, Styled as _,
    TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px, size,
};
use serde_json::json;

const VERSION: &str = "0.2.0-dev";

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: VERSION,
        url_scheme: "drifting-next-dev",
        forced_appearance: None,
    }
}

/// A library holding 《慢钟》 (dr-testkit's sample, written for Drifting).
fn slow_clock() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = dr_store::Library::open(&root, dr_workspace::library_options(VERSION)).unwrap();
    let book = dr_testkit::samples::slow_clock().unwrap();
    dr_testkit::seed::write_book_v3(&lib, &dr_testkit::seed::book_to_v3(&book).unwrap()).unwrap();
    lib.close().unwrap();
    (dir, Library::open_dir(&root, VERSION).unwrap())
}

/// A window over 《慢钟》, its book read, both sidebars shut, with the
/// library to write to (the folder goes with the test).
fn setup(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Library,
    Entity<Workspace>,
    &mut VisualTestContext,
) {
    setup_with(cx, |_| {})
}

/// [`setup`], with `more` registered after the shell and the page module.
fn setup_with(
    cx: &mut TestAppContext,
    more: impl FnOnce(&mut App),
) -> (
    tempfile::TempDir,
    Library,
    Entity<Workspace>,
    &mut VisualTestContext,
) {
    // F3 reads and delivers events on its own threads.
    cx.executor().allow_parking();
    let (dir, lib) = slow_clock();
    let writer = lib.clone();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib),
                library_failure: None,
                book: None,
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_page::init(cx);
        // Structural movements land at once, as they have after 420 ms in
        // the app.
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
        more(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    cx.simulate_resize(size(px(1440.0), px(900.0)));
    wait_for(&view, cx, "the book", |ws| ws.book.v3().is_some());
    view.update_in(cx, |ws, window, cx| {
        if ws.left.open {
            ws.toggle_left(window, cx);
        }
        if ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.panes.reveal(RightTab::Review);
    });
    draw(cx);
    (dir, writer, view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// Runs the app until `done` holds, at most ten seconds.
fn wait_for(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Workspace) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        if view.read_with(cx, |ws, _| done(ws)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Runs the app until `selector` is drawn, at most ten seconds.
fn wait_drawn(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        if let Some(bounds) = cx.debug_bounds(selector) {
            return bounds;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {selector}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// A chapter of the book given a body long enough to scroll, opened at it
/// and drawn: its body's debug selector.
fn open_long_chapter(
    lib: &Library,
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> &'static str {
    let (target, body) = long_chapter(lib, view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(view, cx, &target, body);
    body
}

/// A chapter of the book given a body long enough to scroll: its page, and
/// its body's debug selector.
fn long_chapter(
    lib: &Library,
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (Target, &'static str) {
    long_entry(lib, view, cx, "tpl-chapter", 0)
}

/// The `nth` entry of `template` given a body (its `mod-prose`) long enough
/// to scroll: its page, and its body's debug selector.
fn long_entry(
    lib: &Library,
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    template: &str,
    nth: usize,
) -> (Target, &'static str) {
    let (book, entry) = view.read_with(cx, |ws, _| {
        let v3 = ws.book.v3().unwrap();
        let entry = v3
            .entries
            .iter()
            .filter(|e| e.template.as_deref() == Some(template))
            .nth(nth)
            .unwrap_or_else(|| panic!("{template} #{nth}"))
            .id
            .clone();
        (ws.book_id.clone(), entry)
    });
    let text = "钟表铺的门推开时，铜铃在头顶响了一声，柜台后面的老人没有抬头，只是把放大镜往眼前又推近了一点。";
    let paragraphs: Vec<serde_json::Value> = (0..80)
        .map(|i| json!({ "text": format!("第{i}段。{text}") }))
        .collect();
    lib.call(
        &Actor::User,
        "module.set_prose",
        json!({ "book": book, "owner": entry, "module": "mod-prose", "paragraphs": paragraphs }),
    )
    .expect("module.set_prose");
    let target = Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap();
    (target, leak(format!("v3-body-{entry}-mod-prose")))
}

/// Draws until `target`'s page has its body editor, a few frames since,
/// and its body is drawn.
fn settle(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    target: &Target,
    body: &'static str,
) {
    let owner = view.entity_id();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        let ready = view.read_with(cx, |ws, cx| {
            let key = target.key();
            ws.editors
                .get(&key)
                .is_some_and(|page| ws.page_status(owner, &key, page, cx).0)
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "the entry page did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..8 {
        draw(cx);
    }
    wait_drawn(cx, body);
}

/// A click where `selector` is drawn, as the hand would.
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

/// A press on `selector` dragged `dx` across, as the hand would; the press
/// lands `inward` (-1 or 1) of the grip's middle.
fn drag(cx: &mut VisualTestContext, selector: &'static str, inward: f32, dx: f32) {
    let from = bounds(cx, selector).center() + point(px(inward * 1.5), px(0.0));
    let to = from + point(px(dx), px(0.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from + point(px(dx.signum() * 8.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    draw(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
}

/// Both of a moon pair's buttons, as one box.
fn moons(cx: &mut VisualTestContext, crescent: &'static str, full: &'static str) -> Bounds<Pixels> {
    let a = bounds(cx, crescent);
    let b = bounds(cx, full);
    let left = a.left().min(b.left());
    let right = a.right().max(b.right());
    Bounds::from_corners(
        point(left, a.top().min(b.top())),
        point(right, a.bottom().max(b.bottom())),
    )
}

/// The Tabs of the right column's half by the window's edge.
fn right_edge_tabs(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> &'static str {
    let id = view.read_with(cx, |ws, _| ws.right.panes.panes.last().unwrap().id);
    leak(format!("right-{}-tabs", slug(id)))
}

fn slug(id: PaneId) -> &'static str {
    match id {
        PaneId::Primary => "primary",
        PaneId::Secondary => "secondary",
    }
}

/// The author, 2026-12-03: 「左右栏点击铺满的时候就别挤中间的Editor了，别让
/// 文字重排。就做成像横向z轴更高地盖过去一样」 and 「应该让左右栏直接从药丸
/// 底下穿过去，药丸不动」. Each side fills over the paper: the chapter's body
/// keeps its place and size (no rewrap) as the fill comes, as its edge is
/// dragged to show the paper, as the window is resized, and as it goes; the
/// pill row stays where it was. Before, the fill squeezed the middle column
/// and the paper moved and rewrapped.
#[gpui::test]
fn a_side_fill_lies_over_the_paper_and_moves_neither_it_nor_the_pill_row(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    // Wide enough that the paper has its full width beside both columns.
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 300.0;
        ws.right.width = 300.0;
    });
    let body = open_long_chapter(&lib, &view, cx);
    let paper = bounds(cx, body);
    let row = bounds(cx, DOCK_ROW);
    // Over the paper's room between the columns, clear of the controls.
    assert!(
        row.left() >= px(300.0) && row.right() <= px(1300.0),
        "the pill row between the columns: {row:?}"
    );

    for (place, column, grip, inward, dx) in [
        (
            FillPlace::Left,
            "column-left",
            "fill-resize-left",
            -1.0,
            -300.0,
        ),
        (
            FillPlace::Right,
            "column-right",
            "fill-resize-right",
            1.0,
            300.0,
        ),
    ] {
        view.update_in(cx, |ws, window, cx| {
            assert!(ws.enter_fill(place, window, cx), "{place:?} fills");
        });
        assert_eq!(
            bounds(cx, body),
            paper,
            "{place:?} filled: the paper neither moves nor rewraps"
        );
        // The pills stand in the middle of it; its room may reach further.
        assert_eq!(
            bounds(cx, DOCK_ROW).center(),
            row.center(),
            "{place:?} filled: the pills stay"
        );
        let over = bounds(cx, column);
        match place {
            FillPlace::Left => assert!(over.right() > paper.right(), "over the paper: {over:?}"),
            _ => assert!(over.left() < paper.left(), "over the paper: {over:?}"),
        }

        // The fill's edge dragged back shows the paper, as it was.
        drag(cx, grip, inward, dx);
        let shown = bounds(cx, column);
        assert!(
            shown.size.width < over.size.width - px(200.0),
            "{place:?}: the edge followed the hand: {over:?} → {shown:?}"
        );
        assert_eq!(bounds(cx, body), paper, "{place:?}: the edge dragged");
        assert_eq!(view.read_with(cx, |ws, _| ws.filled()), Some(place));

        // The window resized under the fill: the paper, already at its
        // full width, keeps its size (only its room grows).
        cx.simulate_resize(size(px(1680.0), px(900.0)));
        let wider = bounds(cx, body);
        assert_eq!(
            wider.size, paper.size,
            "{place:?}: the window resized while filled"
        );
        cx.simulate_resize(size(px(1600.0), px(900.0)));
        assert_eq!(bounds(cx, body), paper);

        view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
        assert_eq!(bounds(cx, body), paper, "{place:?}: the fill went");
        assert_eq!(bounds(cx, DOCK_ROW), row, "{place:?}: the fill went");
    }

    // A fill opened over a shut column lies over the paper too.
    view.update_in(cx, |ws, window, cx| ws.toggle_left(window, cx));
    let wide = bounds(cx, body);
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
    });
    assert_eq!(bounds(cx, body), wide, "filled from shut");
    assert!(view.read_with(cx, |ws, _| ws.left.open));
}

/// 「完整编辑」 from a left fill (`W12Template` 42甲) opens its page on the
/// paper beside the fill, which stays filled: the fill narrows to the
/// paper's left edge, so the page, lying where it was, shows whole. Before,
/// the fill narrowed to 55% of the window and covered the paper's left.
#[gpui::test]
fn a_page_opened_beside_a_left_fill_shows_whole(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.left.width = 300.0;
    });
    draw(cx);
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
    });
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update_in(cx, |ws, window, cx| {
        ws.open_alongside_fill(target.clone(), Open::KEEP, window, cx)
    });
    settle(&view, cx, &target, body);
    let page = bounds(cx, body);
    let fill = bounds(cx, "column-left");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.filled()),
        Some(FillPlace::Left)
    );
    assert!(
        fill.right() <= page.left(),
        "the page shows whole beside the fill: {fill:?} {page:?}"
    );
}

/// 「……药丸不动。除非药丸能变得更宽」: pills too many for the room over the
/// paper reach on over a left fill (up to the left controls), keeping the
/// row's other end; when the fill goes the row is as it was.
#[gpui::test]
fn crowded_pills_reach_on_over_a_fill(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup(cx);
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.left.width = 420.0;
        let keys: Vec<String> = ws
            .book
            .v3()
            .unwrap()
            .entries
            .iter()
            .take(24)
            .map(|e| format!("entry:{}", e.id))
            .collect();
        for key in keys {
            ws.open(Target::from_key(&key).unwrap(), Open::KEEP, cx);
        }
    });
    draw(cx);
    // Under the hand the dots grow into pills, more than the room holds.
    let at = bounds(cx, DOCK_ROW).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    let row = bounds(cx, DOCK_ROW);
    assert!(row.left() >= px(420.0), "over the paper's room: {row:?}");

    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
    });
    let over = bounds(cx, DOCK_ROW);
    assert_eq!(over.right(), row.right(), "the row's other end stays");
    assert!(
        over.left() < row.left() - px(100.0),
        "the pills reach on over the fill: {row:?} → {over:?}"
    );
    view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
    assert_eq!(bounds(cx, DOCK_ROW), row, "the fill went");
}

/// The author, 2026-12-03: 「双栏铺满和收起，只有内栏动，外栏不应该动」. A
/// split column fills with its inner half: the half by the window's edge
/// and the line between the halves stay where they are, in and out.
#[gpui::test]
fn a_split_columns_outer_half_stays_put_through_its_fill(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(1800.0), px(900.0)));

    // The right column.
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_right(window, cx);
        ws.right.width = 1000.0;
    });
    wait_for(&view, cx, "two right halves", |ws| {
        ws.right.panes.is_split()
    });
    let tabs = right_edge_tabs(&view, cx);
    let outer = bounds(cx, tabs);
    let line = bounds(cx, "right-panes-divider");
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    assert_eq!(bounds(cx, tabs), outer, "filled: the outer half's Tabs");
    assert_eq!(bounds(cx, "right-panes-divider"), line, "filled: the line");
    view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
    assert_eq!(bounds(cx, tabs), outer, "back: the outer half's Tabs");
    assert_eq!(bounds(cx, "right-panes-divider"), line, "back: the line");
    view.update_in(cx, |ws, window, cx| ws.toggle_right(window, cx));

    // The left column.
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.left.width = 1000.0;
    });
    wait_for(&view, cx, "two left halves", |ws| ws.left.panes.is_split());
    let line = wait_drawn(cx, "left-split-divider");
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
    });
    assert_eq!(bounds(cx, "left-split-divider"), line, "filled: the line");
    view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
    assert_eq!(bounds(cx, "left-split-divider"), line, "back: the line");
}

/// The author, 2026-12-03: 「把右栏的Toggle放到Tabs左边，这样Tabs和Toggle就
/// 不会随着left Border被调节宽度而移动了」. Open, the right moons stand just
/// left of the Tabs at the window's edge; neither moves as the column's
/// inner edge is dragged or the column fills. Shut, the moons are back in
/// the corner.
#[gpui::test]
fn the_right_moons_stand_left_of_the_right_tabs_and_stay_put(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup(cx);
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_right(window, cx);
        ws.right.width = 360.0;
    });
    draw(cx);
    assert!(view.read_with(cx, |ws, _| !ws.right.panes.is_split()));
    let tabs = right_edge_tabs(&view, cx);
    let at_rest = (bounds(cx, tabs), moons(cx, "toggle-right", "fill-right"));
    let (row, pair) = at_rest;
    assert!(
        (f32::from(row.right()) - (1440.0 - 8.0)).abs() <= 1.0,
        "the Tabs at the window's edge: {row:?}"
    );
    let gap = f32::from(row.left() - pair.right());
    assert!(
        (0.0..=7.0).contains(&gap),
        "the moons just left of the Tabs: {pair:?} {row:?}"
    );

    drag(cx, "resize-right", 1.0, -80.0);
    assert!(view.read_with(cx, |ws, _| ws.right.drawn > 420.0));
    assert_eq!(
        (bounds(cx, tabs), moons(cx, "toggle-right", "fill-right")),
        at_rest,
        "the inner edge dragged"
    );
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    assert_eq!(
        (bounds(cx, tabs), moons(cx, "toggle-right", "fill-right")),
        at_rest,
        "filled"
    );
    view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
    view.update_in(cx, |ws, window, cx| ws.toggle_right(window, cx));
    let shut = moons(cx, "toggle-right", "fill-right");
    assert!(
        (f32::from(shut.right()) - (1440.0 - 8.0)).abs() <= 1.0,
        "shut, the moons are in the corner: {shut:?}"
    );
}

/// WIN-005: a window made small and large again left both columns narrow,
/// and kept them so.
#[gpui::test]
fn the_columns_are_as_they_were_after_a_small_window(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(1800.0), px(900.0)));
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 520.0;
        ws.right.width = 430.0;
    });
    let drawn = |cx: &mut VisualTestContext| {
        draw(cx);
        view.read_with(cx, |ws, _| (ws.left.drawn, ws.right.drawn))
    };
    assert_eq!(drawn(cx), (520.0, 430.0));
    cx.simulate_resize(size(px(1000.0), px(700.0)));
    let small = drawn(cx);
    assert!(
        small.0 + small.1 < 900.0,
        "the paper has its room: {small:?}"
    );
    let kept = view.read_with(cx, |ws, _| ws.layout());
    assert_eq!((kept.left.width, kept.right.width), (520.0, 430.0));
    cx.simulate_resize(size(px(1800.0), px(900.0)));
    assert_eq!(drawn(cx), (520.0, 430.0));
}

/// The author, 2026-12-03: 「用0.1的双栏icon作为双栏Toggle，放在侧栏的Toggle
/// 的按钮边上……进入双栏宽度后始终可见。别用点Tab来收起双栏了」. Wide
/// enough for two halves, each column shows the split toggle beside its
/// moons (right of the left pair, left of the right pair); it goes back to
/// one half and splits again. A half's selected Tab closes nothing.
#[gpui::test]
fn the_split_toggle_by_the_moons_switches_the_halves(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(1800.0), px(900.0)));

    // The right column: narrow, no toggle; wide, two halves and the toggle.
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_right(window, cx);
        ws.right.width = 400.0;
    });
    draw(cx);
    assert!(
        cx.debug_bounds("split-toggle-right").is_none(),
        "one half fits"
    );
    view.update(cx, |ws, cx| {
        ws.right.width = 1000.0;
        cx.notify();
    });
    wait_for(&view, cx, "two right halves", |ws| {
        ws.right.panes.is_split()
    });
    let toggle = bounds(cx, "split-toggle-right");
    let pair = moons(cx, "toggle-right", "fill-right");
    assert!(
        toggle.right() <= pair.left(),
        "left of the moons: {toggle:?} {pair:?}"
    );

    // A half's selected Tab: both halves stay, and the column too.
    let (outer, tab) = view.read_with(cx, |ws, _| {
        let pane = *ws.right.panes.panes.last().unwrap();
        (pane.id, pane.tab)
    });
    let label = cx.update(|_, cx| dr_shell::t(cx, tab.label()));
    click(cx, leak(format!("right-{}-tabs-{label}", slug(outer))));
    assert!(
        view.read_with(cx, |ws, _| ws.right.open && ws.right.panes.is_split()),
        "a selected Tab closes nothing"
    );

    click(cx, "split-toggle-right");
    assert!(view.read_with(cx, |ws, _| !ws.right.panes.is_split()));
    assert!(view.read_with(cx, |ws, _| ws.right.panes.keep_single));
    assert!(
        cx.debug_bounds("split-toggle-right").is_some(),
        "still there while two halves fit"
    );
    click(cx, "split-toggle-right");
    assert!(view.read_with(cx, |ws, _| ws.right.panes.is_split()));
    view.update_in(cx, |ws, window, cx| ws.toggle_right(window, cx));

    // The left column.
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.left.width = 1000.0;
    });
    wait_for(&view, cx, "two left halves", |ws| ws.left.panes.is_split());
    let toggle = bounds(cx, "split-toggle-left");
    let pair = moons(cx, "toggle-left", "fill-left");
    assert!(
        toggle.left() >= pair.right(),
        "right of the moons: {toggle:?} {pair:?}"
    );
    assert!(wait_drawn(cx, "left-split-divider").size.width > px(0.0));
    for gone in ["v3-left-split", "sec-v3-left-close-pane"] {
        assert!(
            cx.debug_bounds(gone).is_none(),
            "{gone}: the Tab row has no split buttons"
        );
    }
    click(cx, "split-toggle-left");
    assert!(view.read_with(cx, |ws, _| !ws.left.panes.is_split()));
    assert!(cx.debug_bounds("left-split-divider").is_none());
    click(cx, "split-toggle-left");
    assert!(view.read_with(cx, |ws, _| ws.left.panes.is_split()));
    wait_drawn(cx, "left-split-divider");
}

/// The author, 2026-12-03: 「顶部药丸行横向滚动时当前打开的编辑器也会pick滚
/// 动。穿透了」. The wheel over the pill row is the row's: the page under it
/// stays where it is (the same wheel over the paper does scroll it).
#[gpui::test]
fn the_wheel_over_the_pill_row_leaves_the_page_where_it_is(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let body = open_long_chapter(&lib, &view, cx);
    let wheel = |cx: &mut VisualTestContext, at: gpui::Point<Pixels>| {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(-120.0), px(-240.0))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        draw(cx);
    };
    let before = bounds(cx, body);
    let row = bounds(cx, DOCK_ROW).center();
    cx.simulate_mouse_move(row, None, Modifiers::none());
    draw(cx);
    wheel(cx, row);
    assert_eq!(bounds(cx, body), before, "the wheel over the pills");

    let paper = point(before.center().x, px(500.0));
    cx.simulate_mouse_move(paper, None, Modifiers::none());
    draw(cx);
    wheel(cx, paper);
    assert_ne!(
        bounds(cx, body).top(),
        before.top(),
        "the wheel over the paper"
    );
}

/// A vertical wheel of `dy` px at `at`, the pointer brought there first.
fn wheel_at(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, dy: f32) {
    wheel_with(cx, at, ScrollDelta::Pixels(point(px(0.0), px(dy))));
}

/// A swipe sideways only (the trackpad's left and right, ⇧ with a wheel).
fn swipe_at(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, dx: f32) {
    wheel_with(cx, at, ScrollDelta::Pixels(point(px(dx), px(0.0))));
}

fn wheel_with(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, delta: ScrollDelta) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta,
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    draw(cx);
}

/// The paper's column for the page `target` shows (the stage's `paper-<key>`):
/// on an entry's page as wide as its sheet (2026-12-06; its page scrolls in
/// a layer reaching past it by the shadow's room).
fn column(cx: &mut VisualTestContext, target: &Target) -> Bounds<Pixels> {
    bounds(cx, leak(format!("paper-{}", target.key())))
}

/// The author, 2026-12-05: 「编辑器上下滚动触发的区域变成了中部一定宽度内。
/// 应该整个编辑器都能触发滚动。」 The wheel over the desk beside a chapter's
/// column scrolls the chapter, on either side, as over the column itself;
/// the page, held at the module it was opened at, lets go there too.
/// Before, the desk beside the column took no wheel and the page stayed
/// where it was.
#[gpui::test]
fn the_wheel_over_the_desk_beside_a_chapter_scrolls_it(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(&view, cx, &target, body);
    let paper = column(cx, &target);
    let before = bounds(cx, body);
    // Right of the column, clear of the corner (at the foot) and the band
    // under the pills (at the top).
    let desk = point(paper.right() + px(80.0), px(400.0));
    assert!(
        paper.left() > px(200.0) && desk.x < px(1440.0 - 80.0),
        "desk on both sides of the column: {paper:?}"
    );
    wheel_at(cx, desk, -240.0);
    let after = bounds(cx, body);
    assert!(
        after.top() < before.top() - px(200.0),
        "the wheel over the desk right of the column: {before:?} → {after:?}"
    );
    // And back, from the desk left of the column.
    wheel_at(cx, point(paper.left() - px(16.0), px(400.0)), 120.0);
    let back = bounds(cx, body);
    assert!(
        back.top() > after.top() + px(100.0),
        "the wheel over the desk left of the column"
    );
    // The outline rail by the window's left edge holds the page's few rows
    // and does not scroll itself: the wheel over it scrolls the page.
    let rail = bounds(cx, leak(format!("outline-rail-{}", target.key())));
    wheel_at(cx, point(rail.center().x, px(400.0)), -240.0);
    assert!(
        bounds(cx, body).top() < back.top() - px(200.0),
        "the wheel over a rail that fits: {rail:?}"
    );
}

/// The same on an entry's page (「纸片一摞」, r1204 E): the head and the
/// slips on the desk and the prose sheet are one page, and the wheel over
/// the desk beside them scrolls all of it together.
#[gpui::test]
fn the_wheel_over_the_desk_beside_an_entry_page_scrolls_its_slips_and_sheet(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, view, cx) = setup(cx);
    let (target, body) = long_entry(&lib, &view, cx, "tpl-character", 0);
    // The entry itself, not one of its modules: nothing holds the page.
    let page = Target::from_key(target.key().split('/').next().unwrap()).unwrap();
    view.update(cx, |ws, cx| ws.open(page.clone(), Open::KEEP, cx));
    settle(&view, cx, &page, body);
    let head = bounds(cx, "v3-entry-head");
    let fields = bounds(cx, "v3-section-mod-fields");
    let sheet = bounds(cx, body);
    let desk = point(column(cx, &page).right() + px(80.0), px(400.0));
    assert!(desk.x < px(1440.0 - 80.0), "desk right of the column");
    wheel_at(cx, desk, -240.0);
    let moved = bounds(cx, body).top() - sheet.top();
    assert!(
        moved < px(-200.0),
        "the wheel over the desk beside the entry's page: {moved:?}"
    );
    assert_eq!(
        bounds(cx, "v3-entry-head").top() - head.top(),
        moved,
        "the head went with the sheet"
    );
    assert_eq!(
        bounds(cx, "v3-section-mod-fields").top() - fields.top(),
        moved,
        "the slip went with the sheet"
    );
}

/// A module's name lies on the desk and goes under the title row's
/// see-through buttons as the page scrolls: it is gone by then, and back when
/// it comes down (X-saf2-4, 「正文」 between two of them). So too when the page
/// is put at a module.
#[gpui::test]
fn a_modules_name_is_gone_before_it_is_under_the_title_row(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let (target, body) = long_entry(&lib, &view, cx, "tpl-character", 0);
    let page = Target::from_key(target.key().split('/').next().unwrap()).unwrap();
    view.update(cx, |ws, cx| ws.open(page.clone(), Open::KEEP, cx));
    settle(&view, cx, &page, body);
    let desk = point(column(cx, &page).right() + px(80.0), px(400.0));
    let name = "v3-mod-name-mod-fields";
    let top = |cx: &mut VisualTestContext| f32::from(bounds(cx, "v3-section-mod-fields").top());
    let title_row = dr_shell::workspace::TITLEBAR_HEIGHT;
    let start = top(cx);
    assert!(start > title_row);
    let (mut seen, mut gone) = (0, 0);
    for dy in std::iter::repeat_n(-8.0, 60).chain([8.0; 60]) {
        wheel_at(cx, desk, dy);
        let at = top(cx);
        let shows = cx.debug_bounds(name).is_some();
        if at >= title_row {
            assert!(shows, "{at}: under nothing");
            seen += 1;
        }
        // The buttons end 7 above the row's foot.
        if at <= title_row - 14.0 {
            assert!(!shows, "{at}: under the buttons");
            gone += 1;
        }
    }
    assert!(seen > 10 && gone > 10, "{seen} {gone}");
    assert_eq!(top(cx), start);

    view.update(cx, |ws, cx| {
        let host = ws.editors.get(&page.key()).and_then(|p| p.v3.clone());
        let host = host.expect("its page");
        let ix = |p: &dr_shell::v3::page::EntryPage| {
            p.sections
                .iter()
                .position(|s| s.id == "mod-fields")
                .unwrap()
        };
        host.update(cx, |p, cx| p.scroll_to_section(ix(p), cx));
    });
    wheel_at(cx, desk, 0.0);
    assert!(top(cx) < title_row - 14.0, "at the window's top");
    assert!(cx.debug_bounds(name).is_none());
}

/// Split, each half's desk is its own page's: the wheel beside one half's
/// column scrolls that half and leaves the other where it is.
#[gpui::test]
fn the_wheel_over_a_split_halfs_desk_scrolls_that_half(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    // Wide enough that each half has desk beside its column.
    cx.simulate_resize(size(px(2400.0), px(900.0)));
    let (first, first_body) = long_entry(&lib, &view, cx, "tpl-chapter", 0);
    let (second, second_body) = long_entry(&lib, &view, cx, "tpl-chapter", 1);
    view.update(cx, |ws, cx| {
        ws.open(first.clone(), Open::KEEP, cx);
        ws.open(second.clone(), Open::KEEP, cx);
        ws.nav.activate(0);
        assert!(ws.nav.split_with(1, dr_shell::nav::Side::Right));
        cx.notify();
    });
    settle(&view, cx, &first, first_body);
    settle(&view, cx, &second, second_body);
    let left = bounds(cx, first_body);
    let right = bounds(cx, second_body);
    assert!(
        left.right() < right.left(),
        "side by side: {left:?} {right:?}"
    );
    let seam = bounds(cx, dr_shell::workspace::SPLIT_SEAM);

    // Beside the right half's column, by the window's edge.
    let desk = point(column(cx, &second).right() + px(60.0), px(400.0));
    assert!(desk.x < px(2400.0 - 60.0), "desk right of the right column");
    wheel_at(cx, desk, -240.0);
    let right_after = bounds(cx, second_body);
    assert!(
        right_after.top() < right.top() - px(200.0),
        "the right half scrolled: {right:?} → {right_after:?}"
    );
    assert_eq!(bounds(cx, first_body), left, "the left half stays");

    // Beside the left half's column, by the seam.
    let desk = point(column(cx, &first).right() + px(60.0), px(400.0));
    assert!(desk.x < seam.left() - px(20.0), "desk left of the seam");
    wheel_at(cx, desk, -240.0);
    assert!(
        bounds(cx, first_body).top() < left.top() - px(200.0),
        "the left half scrolled"
    );
    assert_eq!(bounds(cx, second_body), right_after, "the right half stays");
}

/// X-r4c-2: where a fill reaches the other column there is one line between
/// them, and both had a grip on it: dragged by its middle, the other column
/// widened and the fill stayed. The line is the fill's (§17 「宽窄」); once
/// narrowed, each has its own.
#[gpui::test]
fn the_line_between_a_fill_and_the_other_column_is_the_fills(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 300.0;
        ws.right.width = 300.0;
    });
    open_long_chapter(&lib, &view, cx);
    for (place, grip, other, column, inward) in [
        (
            FillPlace::Left,
            "fill-resize-left",
            "resize-right",
            "column-right",
            -400.0,
        ),
        (
            FillPlace::Right,
            "fill-resize-right",
            "resize-left",
            "column-left",
            400.0,
        ),
    ] {
        assert!(cx.debug_bounds(other).is_some(), "{other} before the fill");
        view.update_in(cx, |ws, window, cx| {
            assert!(ws.enter_fill(place, window, cx), "{place:?} fills");
        });
        draw(cx);
        assert!(cx.debug_bounds(grip).is_some(), "{grip}");
        assert!(cx.debug_bounds(other).is_none(), "{other} under the fill");
        let beside = bounds(cx, column);
        drag(cx, grip, 0.0, inward);
        assert_eq!(bounds(cx, column), beside, "{column} stays");
        assert!(cx.debug_bounds(other).is_some(), "{other} by the paper");
        view.update_in(cx, |ws, window, cx| assert!(ws.exit_fill(window, cx)));
        draw(cx);
    }
}

/// A side fill lies over the paper (2026-12-03): the wheel over the fill is
/// the fill's, and the wheel over the desk its dragged-back edge shows
/// beside the paper scrolls the page as it lies there.
#[gpui::test]
fn the_wheel_over_the_desk_a_fill_shows_scrolls_the_page(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(2200.0), px(900.0)));
    // The right column open too: a left fill's edge drags then.
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 300.0;
        ws.right.width = 300.0;
    });
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(&view, cx, &target, body);
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
    });
    draw(cx);
    let paper = column(cx, &target);
    let text = bounds(cx, body);
    let over = bounds(cx, "column-left");
    // Over the fill: the fill's, the page under it stays.
    wheel_at(cx, point(over.center().x, px(400.0)), -240.0);
    assert_eq!(bounds(cx, body), text, "the wheel over the fill");

    drag(cx, "fill-resize-left", -1.0, -1200.0);
    let shown = bounds(cx, "column-left");
    assert!(
        shown.right() + px(40.0) < paper.left(),
        "the edge shows desk beside the paper: {shown:?} {paper:?}"
    );
    wheel_at(
        cx,
        point((shown.right() + paper.left()) / 2.0, px(400.0)),
        -240.0,
    );
    assert!(
        bounds(cx, body).top() < text.top() - px(200.0),
        "the wheel over the desk the fill shows"
    );
}

/// The whole book (整书视图) is an editor too: the wheel over the desk
/// beside its sheet scrolls it.
#[gpui::test]
fn the_wheel_over_the_desk_beside_the_whole_book_scrolls_it(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let book = open_whole_book(&lib, &view, cx);
    let editor = |cx: &mut VisualTestContext| book_scroll(&view, cx, &book);
    let sheet = column(cx, &book);
    let before = editor(cx).expect("the book's editor");
    let desk = point(sheet.right() + px(80.0), px(400.0));
    assert!(
        desk.x < px(1440.0 - 80.0),
        "desk right of the sheet: {sheet:?}"
    );
    wheel_at(cx, desk, -240.0);
    let after = editor(cx).unwrap();
    assert!(
        after > before + 200.0,
        "the wheel over the desk beside the whole book: {before} → {after}"
    );
}

/// The whole book of 《慢钟》 (its manuscript's), a chapter of it long, open
/// and drawn a few frames.
fn open_whole_book(lib: &Library, view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Target {
    let _ = long_chapter(lib, view, cx);
    let manuscript = view.read_with(cx, |ws, _| {
        let v3 = ws.book.v3().unwrap();
        let chapter = v3
            .entries
            .iter()
            .find(|e| e.template.as_deref() == Some("tpl-chapter"))
            .unwrap();
        chapter
            .parent
            .clone()
            .expect("the chapter lives under a level")
    });
    let book = Target::Book(manuscript.parse().unwrap());
    view.update(cx, |ws, cx| ws.open(book.clone(), Open::KEEP, cx));
    wait_for(view, cx, "the whole book", |ws| {
        ws.book_editor_of(&book).is_some()
    });
    for _ in 0..8 {
        draw(cx);
    }
    book
}

/// How far down the whole book's editor is (its own measure).
fn book_scroll(view: &Entity<Workspace>, cx: &mut VisualTestContext, book: &Target) -> Option<f64> {
    view.read_with(cx, |ws, cx| {
        ws.book_editor_of(book)
            .map(|e| e.read(cx).editor().read(cx).scroll_y().0)
    })
}

/// r1205 F2 (the author on r1205 F's two questions, 「都按推荐」): a
/// sideways swipe over the desk beside an entry's page does what it does
/// over the paper. The page scrolls only up and down, so GPUI takes a
/// sideways swipe over it as a scroll down or up; the desk now does the
/// same. Before, the desk took the vertical part alone and a sideways swipe
/// there did nothing.
#[gpui::test]
fn a_sideways_swipe_over_the_desk_scrolls_an_entry_page_as_over_its_paper(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(&view, cx, &target, body);
    let paper = column(cx, &target);
    let text = bounds(cx, body);
    // On the sheet, beside the text: in the editor's margin, the sheet
    // having no padding of its own at its sides (2026-12-06).
    let gutter = px(dr_shell::workspace::editors::PAGE_GUTTER);
    let on_sheet = point(paper.left() + px(20.0), px(400.0));
    assert!(
        on_sheet.x >= text.left() && on_sheet.x < text.left() + gutter,
        "{on_sheet:?} on the sheet beside the text in {paper:?}"
    );
    swipe_at(cx, on_sheet, -240.0);
    let swiped = bounds(cx, body);
    let over_paper = swiped.top() - text.top();
    assert!(
        over_paper < px(-200.0),
        "a sideways swipe over the paper scrolls it: {over_paper:?}"
    );
    swipe_at(cx, point(paper.right() + px(80.0), px(400.0)), -240.0);
    let over_desk = bounds(cx, body).top() - swiped.top();
    assert_eq!(
        over_desk, over_paper,
        "a sideways swipe over the desk as over the paper"
    );
    // And back the other way, from the desk left of the column.
    swipe_at(cx, point(paper.left() - px(16.0), px(400.0)), 240.0);
    assert_eq!(
        bounds(cx, body).top(),
        swiped.top(),
        "a sideways swipe back over the desk left of the column"
    );
}

/// r1205 F2: over the desk beside the whole book a mouse wheel's notches go
/// as far as over the book itself (its list takes a notch as 20 px), and a
/// sideways swipe does nothing there, as it does nothing over the book.
/// Before, the desk took a notch as the window's line height, farther.
#[gpui::test]
fn the_desk_beside_the_whole_book_takes_the_wheel_as_the_book_does(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let book = open_whole_book(&lib, &view, cx);
    let sheet = column(cx, &book);
    let over_book = point(sheet.center().x, px(400.0));
    let desk = point(sheet.right() + px(80.0), px(400.0));
    let notches = ScrollDelta::Lines(point(0.0, -3.0));
    let start = book_scroll(&view, cx, &book).expect("the book's editor");
    wheel_with(cx, over_book, notches);
    let mid = book_scroll(&view, cx, &book).unwrap();
    assert!(
        mid > start + 30.0,
        "three notches over the book: {start} → {mid}"
    );
    wheel_with(cx, desk, notches);
    let end = book_scroll(&view, cx, &book).unwrap();
    assert!(
        ((end - mid) - (mid - start)).abs() < 0.5,
        "three notches over the desk as over the book: {} and {}",
        mid - start,
        end - mid
    );
    swipe_at(cx, over_book, -240.0);
    assert_eq!(
        book_scroll(&view, cx, &book),
        Some(end),
        "a sideways swipe over the book"
    );
    swipe_at(cx, desk, -240.0);
    assert_eq!(
        book_scroll(&view, cx, &book),
        Some(end),
        "a sideways swipe over the desk beside it"
    );
}

/// r1205 F2: a page a module draws whole scrolls from the desk beside it
/// too. A template's page (K5's full editor): the wheel over the desk right
/// of its sheet scrolls what is under its head. Before, only an entry's
/// page and the editors did.
#[gpui::test]
fn the_wheel_over_the_desk_beside_a_template_scrolls_it(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup_with(cx, dr_view_templates::init);
    cx.simulate_resize(size(px(1440.0), px(560.0)));
    let (target, module) = view.read_with(cx, |ws, _| {
        let template = ws
            .book
            .v3()
            .unwrap()
            .template("tpl-chapter")
            .expect("the chapter's template");
        (
            Target::from_key(&format!("template:{}", template.id)).unwrap(),
            template.modules[0].id.to_string(),
        )
    });
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    let row = leak(format!("k5-input-ModuleName({module:?})"));
    let before = wait_drawn(cx, row);
    let head = bounds(cx, "k5-head");
    let sheet = column(cx, &target);
    let desk = point(sheet.right() + px(80.0), px(400.0));
    assert!(
        desk.x < px(1440.0 - 40.0),
        "desk right of the sheet: {sheet:?}"
    );
    wheel_at(cx, desk, -120.0);
    let moved = bounds(cx, row).top() - before.top();
    assert!(
        moved < px(-100.0),
        "the wheel over the desk beside a template: {moved:?}"
    );
    assert_eq!(bounds(cx, "k5-head"), head, "its head stays");
    wheel_at(cx, point(sheet.left() - px(16.0), px(400.0)), 120.0);
    assert_eq!(
        bounds(cx, row).top(),
        before.top(),
        "and back, from the desk left of it"
    );
}

/// r1205 F2: the desk takes a sideways swipe now, so what lies beside it or
/// over it and keeps its own wheel must keep a sideways one too. Over the
/// pill row, the left and right columns, the bottom panel and a side fill
/// the page stays where it is; over the paper the same swipe scrolls it. A
/// guard: it held before the change too (the desk took the vertical part
/// alone then), and it fails if any of them lets a sideways swipe through
/// to the desk.
#[gpui::test]
fn a_sideways_swipe_over_what_keeps_its_wheel_leaves_the_page_where_it_is(cx: &mut TestAppContext) {
    let presses = Rc::new(Cell::new(0usize));
    let (_dir, lib, view, cx) = setup_with(cx, move |cx| {
        pages::add_v3_bottom_panel(cx, move |_, _, cx| {
            let counted = presses.clone();
            Some(BottomPanel::new(cx.new(move |_| BottomProbe(counted))))
        });
    });
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 300.0;
        ws.right.width = 300.0;
    });
    let body = open_long_chapter(&lib, &view, cx);
    let panel = wait_drawn(cx, "bottom-probe");
    let before = bounds(cx, body);
    for (what, at) in [
        ("the pill row", bounds(cx, DOCK_ROW).center()),
        ("the left column", bounds(cx, "column-left").center()),
        ("the right column", bounds(cx, "column-right").center()),
        ("the bottom panel", panel.center()),
    ] {
        swipe_at(cx, at, -240.0);
        assert_eq!(bounds(cx, body), before, "a sideways swipe over {what}");
    }
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
    });
    draw(cx);
    let fill = bounds(cx, "column-left");
    swipe_at(cx, point(fill.center().x, px(400.0)), -240.0);
    assert_eq!(
        bounds(cx, body),
        before,
        "a sideways swipe over a side fill"
    );
    view.update_in(cx, |ws, window, cx| {
        assert!(ws.exit_fill(window, cx));
    });
    draw(cx);

    swipe_at(cx, point(before.center().x, px(400.0)), -240.0);
    assert!(
        bounds(cx, body).top() < before.top() - px(200.0),
        "the same swipe over the paper scrolls it"
    );
}

/// A bottom panel that counts the presses that reach it. It answers the
/// middle button, which nothing in the columns answers, so a press over a
/// fill reaches it only when nothing lies over it.
struct BottomProbe(Rc<Cell<usize>>);

impl Render for BottomProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let presses = self.0.clone();
        div()
            .id("bottom-probe")
            .debug_selector(|| "bottom-probe".into())
            .size_full()
            .on_mouse_down(MouseButton::Middle, move |_, _, _| {
                presses.set(presses.get() + 1)
            })
    }
}

/// A middle press at `at`.
fn middle_press(cx: &mut VisualTestContext, at: gpui::Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
    draw(cx);
}

/// The author's answer of 2026-12-03 (「都按照推荐做」, route L's open
/// question 4): a side fill, lying over the paper, no longer puts the bottom
/// panel away. Through the fill and after it the panel is open, as tall and
/// where it was, and the paper as tall; the fill lies over the panel (no
/// press reaches it), and its edge dragged back shows the paper and the
/// panel as before, the panel answering the hand there. Before, the panel
/// slid away with the fill and the paper grew into its place.
#[gpui::test]
fn a_side_fill_leaves_the_bottom_panel_where_it_was_under_it(cx: &mut TestAppContext) {
    let presses = Rc::new(Cell::new(0usize));
    let counted = presses.clone();
    let (_dir, lib, view, cx) = setup_with(cx, move |cx| {
        pages::add_v3_bottom_panel(cx, move |_, _, cx| {
            let counted = counted.clone();
            Some(BottomPanel::new(cx.new(move |_| BottomProbe(counted))))
        });
    });
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 300.0;
        ws.right.width = 300.0;
    });
    let body = open_long_chapter(&lib, &view, cx);
    let panel = wait_drawn(cx, "bottom-probe");
    let shows = |cx: &mut VisualTestContext| view.read_with(cx, |ws, cx| ws.bottom_open(cx));
    assert!(shows(cx), "the timeline pane shows");
    let height = view.read_with(cx, |ws, _| ws.bottom_height());
    let grip = bounds(cx, "bottom-panel-grip");
    let paper = bounds(cx, body);
    // The paper's corner stands on the paper's foot, just over the panel.
    let corner = bounds(cx, "paper-corner");
    assert!(
        corner.bottom() <= grip.top() && grip.top() - corner.bottom() <= px(24.0),
        "the paper ends where the panel begins: {corner:?} {grip:?}"
    );
    middle_press(cx, panel.center());
    assert_eq!(presses.get(), 1, "the open panel answers the hand");

    for (place, column, edge, inward, dx) in [
        (
            FillPlace::Left,
            "column-left",
            "fill-resize-left",
            -1.0,
            -300.0,
        ),
        (
            FillPlace::Right,
            "column-right",
            "fill-resize-right",
            1.0,
            300.0,
        ),
    ] {
        view.update_in(cx, |ws, window, cx| {
            assert!(ws.enter_fill(place, window, cx), "{place:?} fills");
        });
        draw(cx);
        assert!(shows(cx), "{place:?} filled: the panel stays open");
        assert_eq!(
            cx.debug_bounds("bottom-probe"),
            Some(panel),
            "{place:?} filled: the panel where and as tall as it was"
        );
        assert_eq!(bounds(cx, "bottom-panel-grip"), grip, "{place:?} filled");
        assert_eq!(bounds(cx, body), paper, "{place:?} filled: the paper");
        // Over all of the panel the window shows (the panel's content runs
        // a hairline past the window's foot, under its top border).
        let over = bounds(cx, column);
        assert!(
            over.left() <= panel.left()
                && over.right() >= panel.right()
                && over.top() <= panel.top()
                && over.bottom() >= px(900.0),
            "{place:?} filled: the fill lies over the panel: {over:?} {panel:?}"
        );
        let before = presses.get();
        middle_press(cx, panel.center());
        assert_eq!(
            presses.get(),
            before,
            "{place:?} filled: no press reaches the panel under the fill"
        );

        // The fill's edge dragged back shows the paper and the panel as
        // they were, the panel answering the hand there.
        drag(cx, edge, inward, dx);
        let shown = bounds(cx, column);
        assert!(
            shown.size.width < over.size.width - px(200.0),
            "{place:?}: the edge followed the hand: {over:?} → {shown:?}"
        );
        assert_eq!(bounds(cx, "paper-corner"), corner, "{place:?}: the paper");
        assert_eq!(cx.debug_bounds("bottom-probe"), Some(panel), "{place:?}");
        let bare = match place {
            FillPlace::Left => point((shown.right() + panel.right()) / 2.0, panel.center().y),
            _ => point((panel.left() + shown.left()) / 2.0, panel.center().y),
        };
        middle_press(cx, bare);
        assert_eq!(
            presses.get(),
            before + 1,
            "{place:?}: the panel shown beside the fill answers the hand"
        );

        view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
        draw(cx);
        assert!(shows(cx), "{place:?}: the fill went");
        assert_eq!(cx.debug_bounds("bottom-probe"), Some(panel), "{place:?}");
        assert_eq!(bounds(cx, "bottom-panel-grip"), grip, "{place:?}");
        assert_eq!(bounds(cx, "paper-corner"), corner, "{place:?}");
        assert_eq!(bounds(cx, body), paper, "{place:?}: the fill went");
        assert_eq!(view.read_with(cx, |ws, _| ws.bottom_height()), height);
    }
}

/// 2026-12-06, the author: 「沉浸写作模式的动画没了。应该让左右下有正常的退场
/// 进场动画。」 Immersive writing slides the side columns and the Bottom Panel
/// out on the structural motion (420 ms), the paper's room opening as they
/// go, and back as it ends; the buttons by the traffic lights fade on the
/// glass bleed meanwhile. Before, the columns and the buttons were gone or
/// back in one frame (only the Bottom Panel slid).
#[gpui::test]
fn immersive_writing_slides_the_columns_and_the_bottom_panel_away_and_back(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, view, cx) = setup_with(cx, |cx| {
        pages::add_v3_bottom_panel(cx, |_, _, cx| {
            Some(BottomPanel::new(
                cx.new(|_| BottomProbe(Rc::new(Cell::new(0)))),
            ))
        });
    });
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
    });
    let body = open_long_chapter(&lib, &view, cx);
    wait_drawn(cx, "bottom-probe");
    let (left, right, grip) = (
        bounds(cx, "column-left"),
        bounds(cx, "column-right"),
        bounds(cx, "bottom-panel-grip"),
    );
    let paper = bounds(cx, body);
    // Motion as the app has it.
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(false), None)).unwrap()
    });
    draw(cx);
    let at = |cx: &mut VisualTestContext, t: Instant| {
        dr_ui::anim::freeze(Some(t));
        draw(cx);
    };
    let t0 = Instant::now();
    at(cx, t0);
    view.update(cx, |ws, cx| ws.set_immersive(true, cx));
    at(cx, t0 + Duration::from_millis(150));
    let (l, r, g) = (
        bounds(cx, "column-left"),
        bounds(cx, "column-right"),
        bounds(cx, "bottom-panel-grip"),
    );
    assert!(
        l.size.width > px(0.0) && l.size.width < left.size.width - px(20.0),
        "the left column partway out: {left:?} → {l:?}"
    );
    assert!(
        r.size.width > px(0.0) && r.size.width < right.size.width - px(20.0),
        "the right column partway out: {right:?} → {r:?}"
    );
    assert!(
        g.top() > grip.top() + px(10.0),
        "the bottom panel partway down: {grip:?} → {g:?}"
    );
    assert!(
        cx.debug_bounds("immersion-toggles-fading").is_some(),
        "the buttons by the traffic lights fading"
    );
    at(cx, t0 + Duration::from_millis(500));
    for gone in [
        "column-left",
        "column-right",
        "bottom-panel-grip",
        "immersion-toggles-fading",
    ] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone} is away");
    }
    // The paper stands in the middle of the window now.
    let alone = bounds(cx, body);
    assert!(
        (alone.center().x - px(720.0)).abs() < px(1.0),
        "the paper's room opened: {paper:?} → {alone:?}"
    );

    // And back.
    let t1 = t0 + Duration::from_millis(600);
    at(cx, t1);
    view.update(cx, |ws, cx| ws.set_immersive(false, cx));
    at(cx, t1 + Duration::from_millis(150));
    let (l, r) = (bounds(cx, "column-left"), bounds(cx, "column-right"));
    assert!(
        l.size.width > px(0.0) && l.size.width < left.size.width,
        "the left column partway back: {l:?}"
    );
    assert!(
        r.size.width > px(0.0) && r.size.width < right.size.width,
        "the right column partway back: {r:?}"
    );
    assert!(cx.debug_bounds("immersion-toggles-fading").is_some());
    at(cx, t1 + Duration::from_millis(500));
    assert_eq!(bounds(cx, "column-left"), left);
    assert_eq!(bounds(cx, "column-right"), right);
    assert_eq!(bounds(cx, "bottom-panel-grip"), grip);
    assert!(cx.debug_bounds("immersion-toggles-fading").is_none());
    assert!(view.read_with(cx, |ws, _| ws.left.open && ws.right.open));
    dr_ui::anim::freeze(None);
}

/// The outline rail by the window's left edge goes and comes back with the
/// buttons by the traffic lights, fading on the glass bleed as immersive
/// writing begins and ends (2026-12-06, the author's 「左右下有正常的退场进场
/// 动画」). Before, it was gone and back in one frame.
#[gpui::test]
fn immersive_writing_fades_the_outline_rail_out_and_back(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(&view, cx, &target, body);
    let rail = leak(format!("outline-rail-{}", target.key()));
    assert!(
        cx.debug_bounds(rail).is_some(),
        "the rail beside the chapter"
    );
    // Motion as the app has it.
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(false), None)).unwrap()
    });
    draw(cx);
    let at = |cx: &mut VisualTestContext, t: Instant| {
        dr_ui::anim::freeze(Some(t));
        draw(cx);
    };
    let t0 = Instant::now();
    at(cx, t0);
    view.update(cx, |ws, cx| ws.set_immersive(true, cx));
    at(cx, t0 + Duration::from_millis(100));
    assert!(cx.debug_bounds(rail).is_some(), "the rail fading out");
    at(cx, t0 + Duration::from_millis(500));
    assert!(cx.debug_bounds(rail).is_none(), "the rail gone");
    let t1 = t0 + Duration::from_millis(600);
    at(cx, t1);
    view.update(cx, |ws, cx| ws.set_immersive(false, cx));
    at(cx, t1 + Duration::from_millis(100));
    assert!(cx.debug_bounds(rail).is_some(), "the rail fading back");
    at(cx, t1 + Duration::from_millis(500));
    assert!(cx.debug_bounds(rail).is_some(), "the rail back");
    dr_ui::anim::freeze(None);
}

/// 2026-12-06 作者定：「稿纸外边距可以是0，因为稿纸宽度可以调啊？……肯定不是
/// 总是铺在左右之间。设置里可以改啊？」 An entry's sheet is as wide as
/// 「纸张宽度」 asks while the middle column has the room, centred on the
/// desk; set wider than the room, it is as wide as the room, touching the
/// side columns (or the window's edges) with no margin. The setting goes to
/// a big screen's width. Before, the column kept the sheet 32 px in from
/// each side however wide it was set, and the setting stopped at 1280.
#[gpui::test]
fn an_entry_sheet_widens_until_it_touches_the_columns(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.left.width = 300.0;
        ws.right.width = 300.0;
    });
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(&view, cx, &target, body);
    let sheet = "v3-sheet-mod-prose";
    let set_width = |cx: &mut VisualTestContext, w: f64| {
        cx.update(|_, cx| {
            Settings::update(cx, |f| f.set(registry::PAGE_WIDTH, json!(w), None)).unwrap()
        });
        draw(cx);
        draw(cx);
    };
    // As wide as it is set, centred between the columns.
    let s = bounds(cx, sheet);
    let (left, right) = (bounds(cx, "column-left"), bounds(cx, "column-right"));
    assert_eq!(s.size.width, px(720.0));
    assert!(
        ((s.left() - left.right()) - (right.left() - s.right())).abs() < px(1.0),
        "centred: {left:?} {s:?} {right:?}"
    );
    // The text stands 40 px in at its sides (the editor's gutter; the
    // sheet's own padding is none there) and 32 under its top.
    let text = bounds(cx, body);
    assert_eq!(
        dr_shell::workspace::editors::PAGE_GUTTER + dr_ui::components::paper::SHEET_PAD_X,
        40.0
    );
    assert_eq!(
        text.left() - s.left(),
        px(dr_ui::components::paper::SHEET_PAD_X)
    );
    assert_eq!(text.top() - s.top(), px(32.0));

    // Wider than the room: the room, touching the columns.
    set_width(cx, 3840.0);
    let s = bounds(cx, sheet);
    assert!(
        (s.left() - left.right()).abs() <= px(1.0) && (right.left() - s.right()).abs() <= px(1.0),
        "touching both columns: {left:?} {s:?} {right:?}"
    );
    // The columns shut: the window's edges.
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
    });
    let s = bounds(cx, sheet);
    assert_eq!((s.left(), s.right()), (px(0.0), px(1600.0)), "{s:?}");

    // Between: as wide as it is set, the margins what is left.
    set_width(cx, 1560.0);
    let s = bounds(cx, sheet);
    assert_eq!(s.size.width, px(1560.0));
    assert_eq!(s.left(), px(20.0));
}

/// The buttons at the paper's bottom right lie on most of the paper's ground
/// where the paper reaches under them, light and dark, so the text there is
/// not read through them; beside it they stay clear glass on the desk
/// (X-jny-15).
#[gpui::test]
fn the_corners_buttons_cover_the_text_under_them(cx: &mut TestAppContext) {
    let (_dir, lib, view, cx) = setup(cx);
    cx.simulate_resize(size(px(1600.0), px(900.0)));
    let (target, body) = long_chapter(&lib, &view, cx);
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle(&view, cx, &target, body);
    // The parts of the corner on the paper's ground, as drawn.
    let covered = |cx: &mut VisualTestContext| -> Vec<Bounds<Pixels>> {
        cx.update(|window, cx| {
            let theme = dr_ui::Theme::of(window, cx);
            let ground = theme.palette.page.alpha(dr_ui::components::PILL_COVER);
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            quads
                .filter(|q| q.background == gpui::solid_background(ground))
                .map(|q| {
                    let shown = q.bounds.intersect(&q.content_mask.bounds);
                    shown.map(|v| px(v.0 / scale))
                })
                .collect()
        })
    };
    let set_width = |cx: &mut VisualTestContext, w: f64| {
        cx.update(|_, cx| {
            Settings::update(cx, |f| f.set(registry::PAGE_WIDTH, json!(w), None)).unwrap()
        });
        draw(cx);
        draw(cx);
    };
    for theme in ["light", "dark"] {
        cx.update(|_, cx| {
            Settings::update(cx, |f| f.set(registry::THEME, json!(theme), None)).unwrap()
        });
        // Room beside the paper: the corner stands on the desk.
        set_width(cx, 720.0);
        let sheet = bounds(cx, "v3-sheet-mod-prose");
        let corner = bounds(cx, "paper-corner");
        assert!(corner.left() > sheet.right(), "{corner:?} {sheet:?}");
        let on_corner = |cx: &mut VisualTestContext| -> Vec<Bounds<Pixels>> {
            let all = covered(cx).into_iter();
            all.filter(|b| corner.contains(&b.center())).collect()
        };
        assert_eq!(on_corner(cx), [], "{theme}: bare glass on the desk");
        // The paper reaches under it, to its last button.
        set_width(cx, 1600.0);
        assert!(bounds(cx, "v3-sheet-mod-prose").right() > corner.right());
        let at = on_corner(cx);
        let bare = |mut points: Vec<gpui::Point<Pixels>>| {
            points.retain(|point| !at.iter().any(|part| part.contains(point)));
            points.len()
        };
        let middle = corner.center();
        let across = 0..f32::from(corner.size.width) as usize;
        let across = across.map(|x| point(corner.left() + px(x as f32 + 0.5), middle.y));
        assert!(
            bare(across.collect()) <= 8,
            "{theme}: every button, not the gap between them: {corner:?} {at:?}"
        );
        let down = 0..f32::from(corner.size.height) as usize;
        let down = down.map(|y| point(middle.x, corner.top() + px(y as f32 + 0.5)));
        assert_eq!(bare(down.collect()), 0, "{theme}: {corner:?} {at:?}");
    }
}

/// X-win2-2: 6 px of handle, of which the half past the column was cut off.
#[gpui::test]
fn a_column_is_dragged_by_either_half_of_its_handle(cx: &mut TestAppContext) {
    let (_dir, _lib, view, cx) = setup(cx);
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
    });
    draw(cx);
    for (selector, inward) in [("resize-left", -1.0), ("resize-right", 1.0)] {
        for half in [1.0, -1.0] {
            let width = |cx: &VisualTestContext| {
                view.read_with(cx, |ws, _| (ws.left.width, ws.right.width))
            };
            let before = width(cx);
            // `drag` presses 1.5 px to that side of the middle.
            drag(cx, selector, half, -inward * half * 24.0);
            assert_ne!(width(cx), before, "{selector} {half}");
        }
    }
}
