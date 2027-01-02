//! A phone's left panel (docs/rust-rewrite/phone.md), under a finger: a tap
//! on a row opens its page on the paper, a held row shows its card at the
//! foot, a held row that is carried off changes place, the lines over the tree
//! take a tap while it coasts, a Tab shows any of its four ways at either
//! width of the panel, and its board stands two cards wide.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace as Shell,
    nav::Target,
    settings::registry,
    v3::tab_fill::{FillLayout, UnfilledLayout},
    workspace::{Side, phone::stand::Stand},
};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Bounds, Entity, Pixels, PlatformInput, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

const W: f32 = 393.0;
const H: f32 = 852.0;

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// A book of one level 「样张」 with `cards` entries on it, each with a
/// status, shown by the 「全部」 Tab.
struct Sample {
    _dir: tempfile::TempDir,
    lib: Workspace,
    book: String,
    level: String,
    entries: Vec<String>,
}

fn sample(cards: usize) -> Sample {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path().join("lib"), library_options("0.2.0-dev")).unwrap();
    let lib = Workspace::open(store, WorkspaceOptions::default()).unwrap();
    let id_of = |v: Value| v["id"].as_str().expect("an id").to_owned();
    let book = id_of(call(&lib, "project.create", json!({"name": "手机样张"})));
    let level = id_of(call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": null, "level": true, "title": "样张"}),
    ));
    let entries = (1..=cards)
        .map(|n| {
            id_of(call(
                &lib,
                "entry.create",
                json!({"book": book, "parent": level, "title": format!("条目{n}")}),
            ))
        })
        .collect();
    Sample {
        _dir: dir,
        lib,
        book,
        level,
        entries,
    }
}

/// A phone's window on the sample, motion reduced, its left panel out.
fn open<'a>(cx: &'a mut TestAppContext, s: &Sample) -> (Entity<Shell>, &'a mut VisualTestContext) {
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
                library: Some(s.lib.clone()),
                book: Some(s.book.clone()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
        dr_ui::touch::set_phone(true, cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (ws, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(W), px(H)));
    wait(cx, "the book", |cx| {
        ws.read_with(cx, |w, _| w.book.v3().is_some() && w.book_memory_ready())
    });
    stand_at(&ws, cx, Stand::Side(Side::Left));
    let sidebar = ws.read_with(cx, |w, _| w.v3_sidebar.clone().expect("the left panel"));
    sidebar.update(cx, |s, cx| s.select("tab-all", cx));
    wait(cx, "the tree", |cx| row_of(cx, s, 0).is_some());
    (ws, cx)
}

fn stand_at(ws: &Entity<Shell>, cx: &mut VisualTestContext, stand: Stand) {
    ws.update_in(cx, |w, window, cx| w.stand_at(stand, window, cx));
    pump(cx);
    pump(cx);
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: at,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        touch(cx, TouchPhase::Moved, from + (to - from) * t);
    }
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

/// A finger down on `at` until it holds.
fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

/// The row of the `n`th entry of the sample's level.
fn row_of(cx: &mut VisualTestContext, s: &Sample, n: usize) -> Option<Bounds<Pixels>> {
    bounds(cx, format!("kb-row-{}/{}", s.level, s.entries[n]))
}

/// The four ways a Tab shows its entries, as the line under the Tabs has them.
const LIST: usize = 0;
const COMPACT: usize = 1;
const BOARD: usize = 2;
const ISLANDS: usize = 3;

fn way(cx: &mut VisualTestContext, n: usize) -> Point<Pixels> {
    let ways = cx.debug_bounds("v5-tab-unfilled-layout-scroll").unwrap();
    let each = ways.size.width / 4.0;
    point(ways.left() + each * (n as f32 + 0.5), ways.center().y)
}

fn choose(cx: &mut VisualTestContext, n: usize) {
    let at = way(cx, n);
    tap(cx, at);
}

/// What the selected Tab shows, as the debug bridge says it.
fn shows(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Value {
    ws.read_with(cx, |w, cx| {
        let state = w.v3_sidebar.as_ref().unwrap().read(cx).state(cx);
        json!([state["unfilledLayout"], state["fillLayout"]])
    })
}

/// The tree as 「列表」.
fn as_list(cx: &mut VisualTestContext, s: &Sample) {
    choose(cx, LIST);
    wait(cx, "the list", |cx| {
        row_of(cx, s, 0).is_some_and(|row| row.size.width > px(W / 2.0))
    });
}

fn front(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    ws.read_with(cx, |w, _| w.nav.current().map(Target::key))
}

fn order(ws: &Entity<Shell>, s: &Sample, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.book.v3().unwrap().levels[&s.level].children.clone()
    })
}

#[gpui::test]
fn a_tap_on_a_row_opens_its_page_on_the_paper(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    let tile = row_of(cx, &s, 1).unwrap();
    assert!(tile.size.height >= px(44.0), "a tile to hit: {tile:?}");
    as_list(cx, &s);
    let row = row_of(cx, &s, 1).unwrap();
    assert!(row.size.height >= px(44.0), "a row to hit: {row:?}");
    tap(cx, row.center());
    assert_eq!(front(&ws, cx), Some(format!("entry:{}", s.entries[1])));
    assert_eq!(ws.read_with(cx, |w, cx| w.stand(cx)), Stand::Paper);
}

#[gpui::test]
fn a_held_row_shows_its_card_and_opens_nothing(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    let before = front(&ws, cx);
    let at = row_of(cx, &s, 1).unwrap().center();
    hold(cx, at);
    touch(cx, TouchPhase::Ended, at);
    let card = cx.debug_bounds("entry-card").expect("its card");
    assert!(card.bottom() > px(H / 2.0) && card.size.width > px(W * 0.8));
    assert_eq!(front(&ws, cx), before, "held, not tapped");
    assert_eq!(
        ws.read_with(cx, |w, cx| w.stand(cx)),
        Stand::Side(Side::Left)
    );
    for button in ["entry-card-open", "entry-card-comment", "entry-card-agent"] {
        let at = cx.debug_bounds(button).expect("one of its three");
        assert!(at.size.height >= px(44.0));
    }
    // Its 「打开」 is the row's tap.
    let open = cx.debug_bounds("entry-card-open").unwrap().center();
    tap(cx, open);
    assert_eq!(front(&ws, cx), Some(format!("entry:{}", s.entries[1])));
    assert_eq!(ws.read_with(cx, |w, cx| w.stand(cx)), Stand::Paper);
    assert!(cx.debug_bounds("entry-card").is_none());
}

#[gpui::test]
fn without_the_agent_an_entrys_card_has_two_buttons(cx: &mut TestAppContext) {
    let s = sample(4);
    let (_ws, cx) = open(cx, &s);
    cx.update(|_, cx| dr_ui::agent::set_shown(false, cx));
    let at = row_of(cx, &s, 1).unwrap().center();
    hold(cx, at);
    touch(cx, TouchPhase::Ended, at);
    assert!(cx.debug_bounds("entry-card-open").is_some());
    assert!(cx.debug_bounds("entry-card-comment").is_some());
    assert!(cx.debug_bounds("entry-card-agent").is_none());
}

#[gpui::test]
fn a_held_row_carried_off_changes_place(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    as_list(cx, &s);
    let e = &s.entries;
    assert_eq!(&order(&ws, &s, cx), e);
    let from = row_of(cx, &s, 0).unwrap().center();
    let onto = row_of(cx, &s, 2).unwrap();
    let to = point(from.x, onto.bottom() - px(4.0));
    hold(cx, from);
    drag(cx, from, to);
    assert!(cx.debug_bounds("entry-card").is_none(), "its card went");
    touch(cx, TouchPhase::Ended, to);
    let moved = vec![e[1].clone(), e[2].clone(), e[0].clone(), e[3].clone()];
    wait(cx, "the row in its new place", |cx| {
        order(&ws, &s, cx) == moved
    });
    assert_eq!(
        ws.read_with(cx, |w, cx| w.stand(cx)),
        Stand::Side(Side::Left)
    );
}

#[gpui::test]
fn a_finger_the_system_takes_moves_nothing(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    let from = row_of(cx, &s, 0).unwrap().center();
    let to = row_of(cx, &s, 3).unwrap().center();
    hold(cx, from);
    drag(cx, from, to);
    touch(cx, TouchPhase::Cancelled, to);
    pump(cx);
    assert_eq!(order(&ws, &s, cx), s.entries);
    assert!(!cx.update(|_, cx| cx.has_active_drag()));
}

#[gpui::test]
fn a_pan_over_the_rows_scrolls_and_neither_holds_nor_opens(cx: &mut TestAppContext) {
    let s = sample(40);
    let (ws, cx) = open(cx, &s);
    let before = front(&ws, cx);
    let row = row_of(cx, &s, 8).unwrap();
    let (from, to) = (row.center(), row.center() - point(px(0.0), px(160.0)));
    touch(cx, TouchPhase::Started, from);
    drag(cx, from, to);
    touch(cx, TouchPhase::Ended, to);
    let now = row_of(cx, &s, 8).unwrap();
    assert!(now.top() < row.top() - px(100.0), "{row:?} {now:?}");
    assert_eq!(front(&ws, cx), before);
    assert!(cx.debug_bounds("entry-card").is_none());
}

#[gpui::test]
fn the_lines_over_the_tree_take_a_tap_while_it_still_coasts(cx: &mut TestAppContext) {
    let s = sample(150);
    let (ws, cx) = open(cx, &s);
    let on_the_tree = point(px(170.0), px(600.0));
    let flick = |cx: &mut VisualTestContext| {
        let to = on_the_tree - point(px(0.0), px(160.0));
        touch(cx, TouchPhase::Started, on_the_tree);
        drag(cx, on_the_tree, to);
        touch(cx, TouchPhase::Ended, to);
    };
    // On the tree itself the finger only stops it.
    let before = front(&ws, cx);
    let was = row_of(cx, &s, 8).unwrap();
    flick(cx);
    assert!(row_of(cx, &s, 8).is_none_or(|now| now.top() < was.top() - px(100.0)));
    tap(cx, on_the_tree);
    assert_eq!(front(&ws, cx), before);

    // On the line over it the finger still picks 「列表」.
    let list = way(cx, LIST);
    flick(cx);
    tap(cx, list);
    ws.read_with(cx, |w, cx| {
        let tab = &w.book.v3().unwrap().project.tabs[0];
        let sidebar = w.v3_sidebar.as_ref().unwrap().read(cx);
        assert_eq!(tab.id, "tab-all");
        assert_eq!(sidebar.unfilled_layout(tab), UnfilledLayout::List);
    });
}

/// Two columns of cards within a panel `w` wide, no wide margin.
fn two_columns(cx: &mut VisualTestContext, s: &Sample, w: f32) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let card = |cx: &mut VisualTestContext, n: usize| {
        bounds(cx, format!("v3-board-card-{}", s.entries[n]))
    };
    wait(cx, "the cards measured, across the panel", |cx| {
        card(cx, 0).is_some_and(|a| a.size.height < px(120.0))
            && card(cx, 1).is_some_and(|b| b.right() >= px(w - 32.0) && b.right() <= px(w - 12.0))
    });
    let (a, b) = (card(cx, 0).unwrap(), card(cx, 1).unwrap());
    assert!(
        (a.top() - b.top()).abs() < px(1.0),
        "side by side: {a:?} {b:?}"
    );
    assert!(b.left() > a.right());
    assert!(a.left() >= px(12.0) && a.left() <= px(32.0), "{a:?}");
    (a, b)
}

/// The author, 2026-12-31: the board and the islands beside the list and the
/// compact index, the same at the panel's half and filled.
#[gpui::test]
fn a_tab_shows_any_of_its_four_ways_at_either_width(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    const HALF: Stand = Stand::Side(Side::Left);
    const FULL: Stand = Stand::SideFull(Side::Left);
    let standing = |cx: &mut VisualTestContext| ws.read_with(cx, |w, cx| w.stand(cx));
    // As it was before it was ever switched.
    assert_eq!(shows(&ws, cx), json!(["compact", null]));

    // The board on the half panel, two cards wide, under its line of ways,
    // which stays where it was though a board folds nothing.
    let was = way(cx, BOARD);
    choose(cx, BOARD);
    assert_eq!(way(cx, BOARD), was);
    assert_eq!(shows(&ws, cx), json!([null, "board"]));
    let (card, _) = two_columns(cx, &s, W - 52.0);
    let tabs = cx.debug_bounds("v3-tab-strip").unwrap();
    let line = way(cx, BOARD).y;
    assert!(line > tabs.bottom() && line < card.top());
    assert_eq!(standing(cx), HALF);

    // Filled it is the board still, wider; the ways are where they were.
    stand_at(&ws, cx, FULL);
    assert_eq!(shows(&ws, cx), json!([null, "board"]));
    two_columns(cx, &s, W);
    assert_eq!(way(cx, BOARD).y, line);

    // The list filled, and as the list back at the half.
    as_list(cx, &s);
    assert_eq!(standing(cx), FULL);
    let row = row_of(cx, &s, 0).unwrap();
    assert!(row.size.width > px(W - 60.0), "{row:?}");
    stand_at(&ws, cx, HALF);
    assert_eq!(shows(&ws, cx), json!(["list", null]));

    // The islands, and what of it is kept for the next time.
    choose(cx, ISLANDS);
    assert_eq!(shows(&ws, cx), json!([null, "island"]));
    let kept = ws.read_with(cx, |w, _| w.layout());
    assert!(kept.tab_canvases.contains("tab-all"));
    assert_eq!(kept.tab_fill_layouts["tab-all"], FillLayout::Island);
    assert_eq!(kept.tab_unfilled_layouts["tab-all"], UnfilledLayout::List);
    let again = serde_json::to_value(&kept).unwrap();
    assert_eq!(again["tab_canvases"], json!(["tab-all"]));

    // Each Tab its own; the compact index leaves the canvases.
    choose(cx, COMPACT);
    assert_eq!(shows(&ws, cx), json!(["compact", null]));
    assert!(ws.read_with(cx, |w, _| w.layout().tab_canvases.is_empty()));
}

/// Where the four are longer than the half panel has the room for, the count
/// goes and they slide, under a finger that does not push the paper.
#[gpui::test]
fn ways_too_long_for_the_panel_slide_in_their_line(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    cx.update(|_, cx| dr_shell::strings::Strings::install(dr_i18n::Locale::De, cx));
    pump(cx);
    choose(cx, LIST);
    pump(cx);
    let last = |cx: &mut VisualTestContext| {
        cx.debug_bounds("v5-tab-unfilled-layout-Inseln")
            .expect("the islands' way")
    };
    let ways = cx.debug_bounds("v5-tab-unfilled-layout-scroll").unwrap();
    let fold = cx.debug_bounds("v3-collapse-all").unwrap();
    assert!(ways.left() >= px(0.0) && ways.right() <= fold.left());
    assert!(fold.right() <= px(W - 52.0), "{fold:?}");
    assert!(last(cx).right() > ways.right() + px(1.0), "they all fit");

    let from = ways.center();
    touch(cx, TouchPhase::Started, from);
    drag(cx, from, from - point(px(120.0), px(0.0)));
    touch(cx, TouchPhase::Ended, from - point(px(120.0), px(0.0)));
    pump(cx);
    let half = Stand::Side(Side::Left);
    assert_eq!(ws.read_with(cx, |w, cx| w.stand(cx)), half);
    assert!(last(cx).right() <= ways.right() + px(1.0));
    let at = last(cx).center();
    tap(cx, at);
    assert_eq!(shows(&ws, cx), json!([null, "island"]));
}

/// The book's own Tab has the four as well, kept apart from the other Tabs'.
#[gpui::test]
fn the_books_own_tab_has_its_four_ways(cx: &mut TestAppContext) {
    let s = sample(4);
    call(
        &s.lib,
        "tab.put",
        json!({"book": s.book, "mount": {"kind": "book"}}),
    );
    let (ws, cx) = open(cx, &s);
    let tab = ws.read_with(cx, |w, _| {
        let tabs = &w.book.v3().unwrap().project.tabs;
        let on_book = |t: &&dr_workspace::commands::v3::types::ProjectTab| {
            t.mount == dr_workspace::commands::v3::types::TabMount::Book
        };
        tabs.iter().find(on_book).unwrap().id.clone()
    });
    let sidebar = ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap());
    sidebar.update(cx, |s, cx| s.select(&tab, cx));
    pump(cx);
    assert_eq!(shows(&ws, cx), json!(["compact", null]));
    for (n, now) in [
        (LIST, json!(["list", null])),
        (ISLANDS, json!([null, "island"])),
        (COMPACT, json!(["compact", null])),
        (BOARD, json!([null, "board"])),
    ] {
        choose(cx, n);
        assert_eq!(shows(&ws, cx), now);
    }
    // Tab 「全部」 is as it was.
    sidebar.update(cx, |s, cx| s.select("tab-all", cx));
    pump(cx);
    assert_eq!(shows(&ws, cx), json!(["compact", null]));
}

#[gpui::test]
fn a_tap_on_a_card_of_the_board_opens_it_on_the_paper(cx: &mut TestAppContext) {
    let s = sample(4);
    let (ws, cx) = open(cx, &s);
    choose(cx, BOARD);
    for stand in [Stand::Side(Side::Left), Stand::SideFull(Side::Left)] {
        stand_at(&ws, cx, stand);
        let w = if stand == Stand::SideFull(Side::Left) {
            W
        } else {
            W - 52.0
        };
        let n = usize::from(w == W);
        let cards = two_columns(cx, &s, w);
        tap(cx, [cards.0, cards.1][n].center());
        assert_eq!(front(&ws, cx), Some(format!("entry:{}", s.entries[n])));
        assert_eq!(ws.read_with(cx, |w, cx| w.stand(cx)), Stand::Paper);
    }
}

/// A line of name tiles just full gives each name the room it was counted
/// for: at some widths the widest of three was cut with an ellipsis.
#[gpui::test]
fn no_width_of_the_window_cuts_a_tiles_name(cx: &mut TestAppContext) {
    let s = sample(12);
    let (_ws, cx) = open(cx, &s);
    // 「条目1」 and 「条目12」 in the interface's body size.
    let wants = |n: usize| 16.0 * (2.0 + 0.62 * n.to_string().len() as f32);
    let mut most = 0;
    for w in 360..=430 {
        cx.simulate_resize(size(px(w as f32), px(H)));
        pump(cx);
        pump(cx);
        let mut lines = std::collections::BTreeMap::<i32, usize>::new();
        for (i, id) in s.entries.iter().enumerate() {
            let selector: &'static str = format!("g2-tile-name-{id}").leak();
            let Some(name) = cx.debug_bounds(selector) else {
                continue;
            };
            let (has, wants) = (f32::from(name.size.width), wants(i + 1));
            assert!(
                has + 0.01 >= wants,
                "at {w}: 条目{} has {has} of {wants}",
                i + 1
            );
            *lines.entry(f32::from(name.top()) as i32).or_default() += 1;
        }
        most = most.max(lines.values().copied().max().unwrap_or(0));
    }
    assert!(most >= 3, "three names shared a line at some width: {most}");
}

/// 「清空」 under a finger asks at the foot of the screen (ENT-017), with
/// buttons a finger can take; a tap beside the card leaves everything.
#[gpui::test]
fn emptying_recently_deleted_asks_at_the_foot(cx: &mut TestAppContext) {
    let s = sample(4);
    for id in &s.entries[1..3] {
        call(&s.lib, "entry.trash", json!({"book": s.book, "id": id}));
    }
    let (ws, cx) = open(cx, &s);
    const EMPTY: &str = "v5-trash-empty-all";
    wait(cx, "「清空」", |cx| cx.debug_bounds(EMPTY).is_some());
    let deleted = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.book.v3().map_or(0, |v| v.trash.len()))
    };
    let ask = |cx: &mut VisualTestContext| {
        let at = cx.debug_bounds(EMPTY).unwrap().center();
        tap(cx, at);
        wait(cx, "the question", |cx| {
            cx.debug_bounds("v5-purge-confirm").is_some()
        });
        let buttons = ["v5-purge-cancel", "v5-purge-confirm"].map(|b| cx.debug_bounds(b).unwrap());
        for b in buttons {
            assert!(b.size.height >= px(44.0), "{b:?}");
            assert!(b.left() >= px(0.0) && b.right() <= px(W) && b.bottom() <= px(H));
            assert!(b.top() > px(H / 2.0), "at the foot: {b:?}");
        }
        buttons
    };
    ask(cx);
    tap(cx, point(px(W / 2.0), px(80.0)));
    wait(cx, "a tap beside it is 「取消」", |cx| {
        ws.read_with(cx, |w, _| w.dialog.is_none())
    });
    assert_eq!(deleted(cx), 2);
    let [_, yes] = ask(cx);
    tap(cx, yes.center());
    wait(cx, "both gone", |cx| deleted(cx) == 0);
    assert!(ws.read_with(cx, |w, _| w.dialog.is_none()));
}
