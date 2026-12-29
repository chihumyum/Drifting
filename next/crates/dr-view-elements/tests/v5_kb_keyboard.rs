//! KB (`keyboard-nav`, `kernel-v5.md` §15 item 48, the author's whole-window
//! prototype of 2026-11-17): the left column's keyboard. ⌘⇧L in and out, the
//! tree walked with the arrows, a click or Enter previewing while the keys
//! stay in the tree, Space opening the row's card and the arrows walking
//! it, the Tab row taking ← →, the keyboard's row with a still ring.
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace as Shell,
    book::Book,
    nav::{Open, Target},
};
use dr_ui::components::CardKeys;
use dr_view_elements::panel::v3::LevelDisplay;
use dr_workspace::{Actor, Workspace};
use gpui::{
    App, AppContext as _, Entity, Focusable, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    Point, TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

const BODY: &str = "mod-prose";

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

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// The tiny seed's entries this file walks, by title.
struct Ids {
    manuscript: String,
    act1: String,
    act2: String,
    /// 第1章 … 第4章: two in each act.
    ch: Vec<String>,
    ideas: String,
    storylines: String,
    lighthouse: String,
    /// 「文本素材」: no chapter lives in it or hangs on it.
    texts: String,
}

fn ids(lib: &Workspace, book: &str) -> Ids {
    let snapshot = dr_shell::book::Book::load(lib, book).unwrap();
    let v = snapshot.v3().unwrap();
    let id = |title: &str| {
        v.entries
            .iter()
            .find(|e| e.title.starts_with(title))
            .unwrap_or_else(|| panic!("no entry {title}"))
            .id
            .clone()
    };
    Ids {
        manuscript: id("书稿"),
        act1: id("第一幕"),
        act2: id("第二幕"),
        ch: (1..=4).map(|n| id(&format!("第{n}章"))).collect(),
        ideas: id("构想"),
        storylines: id("故事线"),
        lighthouse: id("灯塔"),
        texts: id("文本素材"),
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(dr_ui::Appearance::Light),
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.to_owned()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
        dr_view_plot::init(cx);
    });
    let (ws, vcx) = cx.add_window_view(Shell::new);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1280.0), px(860.0)));
    wait(&ws, vcx, "the book", |w, _| {
        w.book.v3().is_some() && w.book_memory_ready()
    });
    (ws, vcx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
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
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_until(
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Presses `strokes` one by one. `secondary-` is the platform's primary
/// modifier, as the keymap binds it: ⌘ on macOS, Ctrl elsewhere.
fn keys(cx: &mut VisualTestContext, strokes: &str) {
    for stroke in strokes.split(' ') {
        cx.simulate_keystrokes(stroke);
        pump(cx);
    }
}

fn entry(id: &str) -> Target {
    Target::Entry {
        id: id.parse().unwrap(),
        module: None,
    }
}

fn body(id: &str) -> Target {
    Target::Entry {
        id: id.parse().unwrap(),
        module: Some(BODY.parse().unwrap()),
    }
}

/// Opens `id`'s page kept, its body's editor with the keyboard.
fn open_page(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    ws.update(cx, |w, cx| w.open(body(id), Open::KEEP, cx));
    wait_until(cx, "the body's editor with the keyboard", |cx| {
        editor_has_keys(ws, cx, id)
    });
    pump(cx);
    // While the pages blend a press is swallowed; no hand is that fast.
    wait_until(cx, "the page turned", |cx| {
        cx.debug_bounds("page-main-under").is_none()
    });
}

fn editor_has_keys(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, cx| {
        ws.read(cx).editor_of(&body(id)).is_some_and(|e| {
            use gpui::Focusable as _;
            e.read(cx).editor().focus_handle(cx).is_focused(window)
        })
    })
}

fn selection(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> (usize, usize) {
    cx.update(|_, cx| {
        let s = ws
            .read(cx)
            .editor_of(&body(id))
            .unwrap()
            .read(cx)
            .editor()
            .read(cx)
            .selection();
        (s.anchor, s.head)
    })
}

fn stored(lib: &Workspace, id: &str) -> String {
    call(
        lib,
        "prose.read",
        json!({"doc": format!("body:{id}/{BODY}")}),
    )["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["text"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

fn sidebar(
    ws: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<dr_shell::v3::sidebar::Sidebar> {
    if !ws.read_with(cx, |w, _| w.left.open) {
        ws.update_in(cx, |w, window, cx| w.toggle_left(window, cx));
    }
    // Open and done sliding in, so a press lands where it was drawn.
    wait(ws, cx, "the left column", |w, _| {
        w.v3_sidebar.is_some() && w.left.shown() >= 1.0
    });
    ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap())
}

/// Selects the Tab on `entry` (or 「全部」 for `None`).
fn tab(ws: &Entity<Shell>, cx: &mut VisualTestContext, entry: Option<&str>) {
    let sb = sidebar(ws, cx);
    let id = match entry {
        Some(e) => e.to_owned(),
        None => "tab-all".to_owned(),
    };
    sb.update(cx, |s, cx| s.select(&id, cx));
    wait_until(cx, "the Tab's tree", |cx| tree_of(ws, cx).is_some());
}

/// Shows the selected Tab as `layout` (2026-12-06: the column as it usually
/// is has 「列表 | 紧凑」 again, and a Tab opens on the one its entry's
/// `display` gives).
fn show_as(
    ws: &Entity<Shell>,
    cx: &mut VisualTestContext,
    layout: dr_shell::v3::tab_fill::UnfilledLayout,
) {
    use dr_shell::v3::tab_fill::UnfilledLayout;
    use dr_view_elements::panel::v3::Display;
    let want = match layout {
        UnfilledLayout::List => Display::List,
        UnfilledLayout::Compact => Display::Compact,
    };
    let sb = sidebar(ws, cx);
    sb.update(cx, |s, cx| s.choose_unfilled_layout(layout, cx));
    wait_until(cx, "the Tab's layout", |cx| {
        tree_of(ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.display) == want)
    });
}

fn compact(ws: &Entity<Shell>, cx: &mut VisualTestContext) {
    show_as(ws, cx, dr_shell::v3::tab_fill::UnfilledLayout::Compact);
}

fn tree_of(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<LevelDisplay>> {
    ws.read_with(cx, |w, cx| {
        w.v3_sidebar
            .as_ref()?
            .read(cx)
            .shown_display()?
            .downcast::<LevelDisplay>()
            .ok()
    })
}

fn tree(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<LevelDisplay> {
    tree_of(ws, cx).expect("the selected Tab's tree")
}

/// The row the keyboard is on: its entry, and whether the tree has the
/// keyboard.
fn kb(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> (Option<String>, bool) {
    let tree = tree(ws, cx);
    cx.update(|window, cx| {
        let t = tree.read(cx);
        let entry = t.keyboard_row().and_then(|key| {
            t.stops()
                .iter()
                .find(|s| s.key == key)
                .map(|s| s.id.clone())
        });
        (entry, t.has_keyboard(window, cx))
    })
}

fn kb_key(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    let tree = tree(ws, cx);
    tree.read_with(cx, |t, _| t.keyboard_row().map(str::to_owned))
}

/// The keys of `id`'s rows in the selected Tab's tree, in order.
fn keys_of(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> Vec<String> {
    let tree = tree(ws, cx);
    tree.read_with(cx, |t, _| {
        t.stops()
            .iter()
            .filter(|s| s.id == id)
            .map(|s| s.key.clone())
            .collect()
    })
}

fn in_tree(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> bool {
    kb(ws, cx) == (Some(id.to_owned()), true)
}

fn card_keys(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<CardKeys> {
    let tree = tree(ws, cx);
    tree.read_with(cx, |t, _| t.card_keys().expect("a tree the keyboard walks"))
}

fn tabs_have_keys(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let sb = sidebar(ws, cx);
    cx.update(|window, cx| sb.read(cx).tabs_have_keyboard(window))
}

fn selected_tab(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Value {
    let sb = sidebar(ws, cx);
    sb.read_with(cx, |s, cx| s.state(cx)["selected"].clone())
}

fn click(cx: &mut VisualTestContext, at: Point<gpui::Pixels>, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
    });
    pump(cx);
}

/// Where the row `key` was drawn.
fn row_at(cx: &mut VisualTestContext, key: &str) -> Point<gpui::Pixels> {
    let bounds = cx
        .debug_bounds(Box::leak(format!("kb-row-{key}").into_boxed_str()))
        .unwrap_or_else(|| panic!("row {key} not drawn"));
    point(bounds.origin.x + px(60.0), bounds.center().y)
}

fn painted(cx: &mut VisualTestContext, selector: String) -> bool {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
        .is_some()
}

/// ⌘⇧L from the page: the tree has the keyboard on the row of the page in
/// front; ⌘⇧L again, Esc and a press on the paper each give the page the
/// keyboard back, its caret and selection as they were, so typing goes on
/// where it was.
#[gpui::test]
fn cmd_shift_l_goes_in_on_the_page_in_front_and_three_ways_back(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch1 = ids.ch[0].clone();
    open_page(&ws, cx, &ch1);
    cx.simulate_input("甲");
    pump(cx);
    let before = selection(&ws, cx, &ch1);
    // The page scrolled away from the caret: coming back does not scroll it.
    scroll_page(&ws, cx);
    let scrolled = page_scroll(&ws, cx);
    assert!(scrolled > 0.0, "the page scrolls");

    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch1), "the tree, on the page in front");
    assert!(!editor_has_keys(&ws, cx, &ch1));
    keys(cx, "secondary-shift-l");
    assert!(editor_has_keys(&ws, cx, &ch1), "⌘⇧L again: the page");
    assert_eq!(selection(&ws, cx, &ch1), before);
    assert!(!kb(&ws, cx).1);
    assert_eq!(page_scroll(&ws, cx), scrolled, "the page did not scroll");

    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch1));
    keys(cx, "escape");
    assert!(editor_has_keys(&ws, cx, &ch1), "Esc: the page");
    assert_eq!(selection(&ws, cx, &ch1), before);
    assert_eq!(page_scroll(&ws, cx), scrolled, "the page did not scroll");

    // A selection, not only a caret, comes back as it was.
    keys(cx, "shift-left");
    let selected = selection(&ws, cx, &ch1);
    assert_ne!(selected.0, selected.1);
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch1));
    // A press on the paper's margin, beside the text. The column is at
    // least as wide as what stands over it, 316 on Windows.
    let left = ws.read_with(cx, |w, _| w.left.width);
    let scrolled = page_scroll(&ws, cx);
    click(cx, point(px(left + 30.0), px(520.0)), 1);
    assert!(
        editor_has_keys(&ws, cx, &ch1),
        "a press on the paper: the page"
    );
    assert_eq!(selection(&ws, cx, &ch1), selected);
    assert_eq!(page_scroll(&ws, cx), scrolled, "the page did not scroll");
    keys(cx, "right");
    cx.simulate_input("乙");
    wait_until(cx, "the words typed where the caret was", |_| {
        stored(&lib, &ch1).starts_with("甲乙")
    });
}

/// It lands on the row of the page in front; folded away, on the nearest
/// row shown above it; not in the Tab (or nothing in front), on the first.
/// A board's Tab is drawn as the list tree while the column is not filled
/// (UP, P10), so the keyboard walks it; an island Tab opens on the compact
/// index (r1204), which it walks too.
#[gpui::test]
fn the_keyboard_lands_on_the_page_in_front_or_nearest_or_first(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": ids.storylines, "overrides": {"display": "island"}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch3 = ids.ch[2].clone();
    open_page(&ws, cx, &ch3);
    let t = tree(&ws, cx);
    t.update(cx, |t, cx| t.toggle(&ids.act2, cx));
    pump(cx);
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ids.act2), "folded away: the act it is in");
    keys(cx, "escape");
    tab(&ws, cx, Some(&ids.texts));
    keys(cx, "secondary-shift-l");
    assert!(
        in_tree(&ws, cx, &ids.texts),
        "not in this Tab: the first row"
    );
    keys(cx, "escape");
    // A board's Tab (构想) shows its list tree here: the keyboard walks it.
    tab(&ws, cx, Some(&ids.ideas));
    keys(cx, "secondary-shift-l");
    let first_idea = tree(&ws, cx).read_with(cx, |t, _| t.stops()[0].id.clone());
    assert!(
        in_tree(&ws, cx, &first_idea),
        "a board, not filled: its list's first row, not {:?}",
        kb(&ws, cx)
    );
    keys(cx, "escape");
    // Islands (故事线 here) open on the compact index, a tree the keyboard
    // walks (r1204; the category frames drawn before walked none, and the
    // keyboard stopped on the Tab row).
    tab(&ws, cx, Some(&ids.storylines));
    keys(cx, "secondary-shift-l");
    assert!(
        kb(&ws, cx).1 && !tabs_have_keys(&ws, cx),
        "islands: the compact index's tree, not {:?}",
        kb(&ws, cx)
    );
    keys(cx, "escape");
    assert!(editor_has_keys(&ws, cx, &ch3));
    ws.update(cx, |w, cx| {
        w.nav.go_home();
        cx.notify();
    });
    tab(&ws, cx, Some(&ids.manuscript));
    keys(cx, "secondary-shift-l");
    assert!(
        in_tree(&ws, cx, &ids.manuscript),
        "nothing in front: the first row"
    );
}

/// ⌘⇧L on a closed column opens it and goes in; back on the page it stays
/// open. On a filled column it does nothing. Rebound in Settings, the new
/// keys work and the old do not.
#[gpui::test]
fn a_closed_column_opens_a_filled_one_ignores_and_the_key_rebinds(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch1 = ids.ch[0].clone();
    open_page(&ws, cx, &ch1);
    ws.update_in(cx, |w, window, cx| w.toggle_left(window, cx));
    wait(&ws, cx, "the column closed", |w, _| !w.left.open);
    keys(cx, "secondary-shift-l");
    wait(&ws, cx, "the column open", |w, _| w.left.open);
    wait_until(cx, "the tree with the keyboard", |cx| {
        in_tree(&ws, cx, &ch1)
    });
    keys(cx, "escape");
    assert!(editor_has_keys(&ws, cx, &ch1));
    assert!(ws.read_with(cx, |w, _| w.left.open), "it stays open");

    ws.update_in(cx, |w, window, cx| {
        w.click_full_moon(dr_shell::workspace::Side::Left, window, cx)
    });
    wait(&ws, cx, "the column filled", |w, _| {
        w.is_filled(dr_shell::workspace::FillPlace::Left)
    });
    let focus_before = cx.update(|window, cx| window.focused(cx));
    keys(cx, "secondary-shift-l");
    assert_eq!(
        cx.update(|window, cx| window.focused(cx)),
        focus_before,
        "filled: nothing"
    );
    assert!(ws.read_with(cx, |w, _| w.is_filled(dr_shell::workspace::FillPlace::Left)));
    ws.update_in(cx, |w, window, cx| {
        w.exit_fill(window, cx);
        w.keyboard_to_page(window, cx);
    });
    wait_until(cx, "the page", |cx| editor_has_keys(&ws, cx, &ch1));

    cx.update(|_, cx| {
        Settings::update(cx, |file| {
            file.set_key_binding("focusLeftSidebar", Some("alt-secondary-k"))
        });
        let overrides = Settings::read(cx).key_bindings();
        dr_shell::keymap::apply(&overrides, cx);
    });
    keys(cx, "secondary-shift-l");
    assert!(editor_has_keys(&ws, cx, &ch1), "the old keys do nothing");
    keys(cx, "secondary-alt-k");
    assert!(in_tree(&ws, cx, &ch1), "the new keys go in");
    keys(cx, "secondary-alt-k");
    assert!(editor_has_keys(&ws, cx, &ch1), "and back");
}

/// A drag on the filled column's board gives the board the keyboard. That
/// board is drawn only while the column fills: leaving the fill by its full
/// moon gives the page the keyboard back, as closing the column or Settings
/// does (F6, `Workspace::refocus`), so the workspace's commands answer
/// again. It stayed on the board no longer drawn, and ToggleRightSidebar
/// (its shortcut, its menu item) did nothing (k4-g2-review-drag, real
/// window, 2026-11-18).
#[gpui::test]
fn leaving_a_filled_column_gives_the_page_back_the_keyboard(cx: &mut TestAppContext) {
    use dr_shell::workspace::{FillPlace, Side};
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    // An idea: its group, something living under it, is a section's head
    // on the board, not a card.
    let card = {
        let b = Book::load(&lib, &book).unwrap();
        let v = b.v3().unwrap();
        let group = &v.levels[&ids.ideas].children[0];
        v.levels[group].children[0].clone()
    };
    let (ws, cx) = open(cx, &lib, &book);
    let ch1 = ids.ch[0].clone();
    open_page(&ws, cx, &ch1);
    tab(&ws, cx, Some(&ids.ideas));
    let sb = sidebar(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.click_full_moon(Side::Left, window, cx)
    });
    wait(&ws, cx, "the column filled", |w, _| {
        w.is_filled(FillPlace::Left)
    });
    sb.update(cx, |s, cx| {
        s.choose_fill_layout(dr_shell::v3::tab_fill::FillLayout::Board, cx)
    });
    let name: &'static str = Box::leak(format!("v3-board-card-{card}").into_boxed_str());
    wait_until(cx, "the filled board", |cx| painted(cx, name.to_owned()));

    // A card dragged across the board, as the hand would.
    let from = cx.debug_bounds(name).unwrap().center();
    let to = from + point(px(40.0), px(24.0));
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from + point(px(8.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    pump(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    pump(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    pump(cx);
    assert!(
        cx.update(|window, cx| sb.read(cx).fill_has_keyboard(window, cx)),
        "the drag gave the filled board the keyboard"
    );
    assert!(!editor_has_keys(&ws, cx, &ch1));

    ws.update_in(cx, |w, window, cx| {
        w.click_full_moon(Side::Left, window, cx)
    });
    wait(&ws, cx, "the column open, not filled", |w, _| {
        w.left.open && !w.is_filled(FillPlace::Left)
    });
    assert!(
        editor_has_keys(&ws, cx, &ch1),
        "the page has the keyboard back, where it was"
    );
    assert!(cx.update(|window, cx| ws.read(cx).focus_handle().contains_focused(window, cx)));

    assert!(!ws.read_with(cx, |w, _| w.right.open));
    cx.dispatch_action(dr_shell::actions::ToggleRightSidebar);
    wait(&ws, cx, "the right column open", |w, _| w.right.open);
}

/// Written in the body of a page opened as an entry (from the tree, a
/// link): Settings, the feedback dialog and the notification center, once
/// closed, give the caret its keyboard back, and what is typed next goes on
/// where it was. The entry page itself had it: nothing typed went anywhere.
#[gpui::test]
fn closing_a_layer_gives_the_caret_its_keyboard_back(cx: &mut TestAppContext) {
    use dr_shell::workspace::Layer;
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let ch1 = ids.ch[0].clone();
    write_on_entry_page(&ws, cx, &ch1, 2);
    let before = stored(&lib, &ch1);
    let has_keys = |cx: &mut VisualTestContext| entry_text_has_keys(&ws, cx, &ch1);
    cx.simulate_input("甲");
    pump(cx);

    ws.update_in(cx, |w, window, cx| w.open_settings(window, cx));
    pump(cx);
    assert!(!has_keys(cx));
    ws.update_in(cx, |w, window, cx| w.dismiss(window, cx));
    pump(cx);
    assert!(has_keys(cx), "Settings closed");
    cx.simulate_input("乙");
    pump(cx);

    let closed: Rc<std::cell::RefCell<Option<dr_shell::dialogs::Close>>> = Rc::default();
    let kept = closed.clone();
    cx.update(|_, cx| {
        dr_shell::dialogs::set_feedback(cx, move |_, close, window, cx| {
            *kept.borrow_mut() = Some(close);
            let field = cx.new(|cx| dr_ui::input::TextField::new("note", window, cx));
            window.focus(&field.focus_handle(cx), cx);
            field.into()
        })
    });
    ws.update_in(cx, |w, window, cx| w.open_feedback(None, window, cx));
    pump(cx);
    assert!(!has_keys(cx));
    let close = closed.borrow_mut().take().unwrap();
    cx.update(|window, cx| close(window, cx));
    pump(cx);
    assert!(has_keys(cx), "the feedback dialog closed");
    cx.simulate_input("丙");
    pump(cx);

    // The bell's button, as any press that is on nothing, takes the
    // keyboard to the workspace.
    ws.update_in(cx, |w, window, cx| {
        w.focus_handle().focus(window, cx);
        w.notifications_open = true;
        cx.notify();
    });
    pump(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.top_layer()),
        Some(Layer::Notifications)
    );
    ws.update_in(cx, |w, window, cx| w.dismiss(window, cx));
    pump(cx);
    assert!(has_keys(cx), "the notification center closed");
    cx.simulate_input("丁");
    pump(cx);
    let (head, rest) = {
        let at = before.char_indices().nth(2).unwrap().0;
        before.split_at(at)
    };
    assert_eq!(stored(&lib, &ch1), format!("{head}甲乙丙丁{rest}"));
}

/// Opens `id` as an entry (as the tree and a link do), its body's text
/// clicked into at `offset`.
fn write_on_entry_page(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, offset: usize) {
    ws.update(cx, |w, cx| w.open(entry(id), Open::KEEP, cx));
    wait(ws, cx, "the page's editor", |w, _| {
        w.editor_of(&entry(id)).is_some()
    });
    pump(cx);
    cx.update(|window, cx| {
        let page = ws.read(cx).editor_of(&entry(id)).unwrap();
        let prose = page.read(cx).editor().clone();
        prose.update(cx, |p, cx| {
            p.select(0, offset..offset, window, cx);
            window.focus(&p.focus_handle(cx), cx);
        });
    });
    pump(cx);
    assert!(entry_text_has_keys(ws, cx, id));
}

fn entry_text_has_keys(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, cx| {
        ws.read(cx)
            .editor_of(&entry(id))
            .is_some_and(|e| e.read(cx).editor().focus_handle(cx).is_focused(window))
    })
}

/// Pressed while the page is still turning, the text that comes in has the
/// caret and the keyboard, and keeps them; the page turned away from, still
/// whole under it, hears nothing. It took the keyboard and left with it, and
/// what was typed next went nowhere (X-jny-11).
#[gpui::test]
fn a_press_while_the_page_turns_is_the_next_pages(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let (ch1, ch2) = (ids.ch[0].clone(), ids.ch[1].clone());
    for id in [&ch2, &ch1] {
        write_on_entry_page(&ws, cx, id, 1);
    }
    let before = stored(&lib, &ch2);
    let t0 = Instant::now() + Duration::from_secs(5);
    dr_ui::anim::freeze(Some(t0));
    pump(cx);
    ws.update(cx, |w, cx| w.open(entry(&ch2), Open::KEEP, cx));
    pump(cx);
    dr_ui::anim::freeze(Some(t0 + Duration::from_millis(90)));
    pump(cx);
    assert!(painted(cx, "page-main-under".into()), "still turning");
    let text = cx.update(|_, cx| {
        let page = ws.read(cx).editor_of(&entry(&ch2)).unwrap();
        page.read(cx)
            .editor()
            .read(cx)
            .range_bounds(0, 2..4)
            .unwrap()
    });
    click(cx, text.center(), 1);
    dr_ui::anim::freeze(Some(t0 + Duration::from_secs(2)));
    pump(cx);
    pump(cx);
    dr_ui::anim::freeze(None);
    assert!(!painted(cx, "page-main-under".into()));
    assert!(entry_text_has_keys(&ws, cx, &ch2));
    cx.simulate_input("字");
    pump(cx);
    assert_ne!(stored(&lib, &ch2), before);
}

/// A press on the paper beside the text takes nothing away from it: the
/// keyboard stays with the caret, and ⌘Z takes back what was written there,
/// not the last thing done to the book.
#[gpui::test]
fn a_press_beside_the_text_leaves_it_the_keyboard(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let ch1 = ids.ch[0].clone();
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": ids.ch[1], "title": "改过的名字"}),
    );
    write_on_entry_page(&ws, cx, &ch1, 0);
    let before = stored(&lib, &ch1);
    cx.simulate_input("今天刚写的一句。");
    pump(cx);
    assert_ne!(stored(&lib, &ch1), before);
    // The strip right of the text, at the caret's line.
    let caret = cx.update(|_, cx| {
        let page = ws.read(cx).editor_of(&entry(&ch1)).unwrap();
        page.read(cx).editor().read(cx).caret_bounds().unwrap()
    });
    let beside = point(px(1280.0 - 24.0), caret.center().y);
    click(cx, beside, 1);
    pump(cx);
    assert!(entry_text_has_keys(&ws, cx, &ch1));
    keys(cx, "secondary-z");
    assert_eq!(stored(&lib, &ch1), before);
    let title = call(&lib, "entry.get", json!({"book": book, "id": ids.ch[1]}));
    assert_eq!(title["title"], "改过的名字");
}

/// What a button beside the text did is taken back first (Y-r2b-4): a row of
/// fields taken out while the text has the keyboard comes back with ⌘Z, the
/// words written before it stay, and the next ⌘Z is theirs. Written on
/// after it, ⌘Z is the text's.
#[gpui::test]
fn undo_after_a_button_under_the_text_takes_that_back_first(cx: &mut TestAppContext) {
    undo_after_a_button_beside_the_text([0, 1], cx);
}

/// The same with the fields over the text, in its head.
#[gpui::test]
fn undo_after_a_button_over_the_text_takes_that_back_first(cx: &mut TestAppContext) {
    undo_after_a_button_beside_the_text([1, 0], cx);
}

/// The same when the button asks first: what the answer did in the book goes
/// back before the author's words, the keyboard back in the text.
#[gpui::test]
fn undo_after_a_question_over_the_text_takes_that_back_first(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let modules = json!([
        {"id": BODY, "kind": "prose", "name": "正文"},
        {"id": "mod-plot-grid", "kind": "plot_grid", "name": "情节规划"},
    ]);
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-text-grid", "name": "章", "modules": modules}}),
    );
    let one = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": null, "title": "第一章", "template": "tpl-text-grid"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let grid = |lib: &Workspace| {
        call(
            lib,
            "module.read",
            json!({"book": book, "entry": one, "module": "mod-plot-grid"}),
        )
    };
    let mut wanted = grid(&lib)["grid"].clone();
    let (row, column) = (&wanted["rows"][0]["id"], &wanted["columns"][0]["id"]);
    wanted["cells"] = json!([{"row": row, "column": column, "text": "雨夜"}]);
    call(
        &lib,
        "module.put_grid",
        json!({"book": book, "entry": one, "module": "mod-plot-grid", "grid": wanted}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    write_on_entry_page(&ws, cx, &one, 0);
    wait_until(cx, "the page turned", |cx| {
        pump(cx);
        cx.debug_bounds("page-main-under").is_none()
    });
    cx.simulate_input("刚写的一段话");
    pump(cx);
    assert_eq!(stored(&lib, &one), "刚写的一段话");
    let clear = cx.debug_bounds("plot-clear").expect("the grid's button");
    click(cx, clear.center(), 1);
    pump(cx);
    assert!(!entry_text_has_keys(&ws, cx, &one), "the question has them");
    let yes = cx.debug_bounds("plot-clear-confirm").expect("the answer");
    click(cx, yes.center(), 1);
    pump(cx);
    let filled = |cx: &mut VisualTestContext, n: usize, what: &str| {
        let lib = lib.clone();
        let ask = json!({"book": book, "entry": one, "module": "mod-plot-grid"});
        wait_until(cx, what, move |_| {
            let read = call(&lib, "module.read", ask.clone());
            read.to_string().matches("雨夜").count() == n
        });
    };
    filled(cx, 0, "the grid is empty");
    pump(cx);
    assert!(entry_text_has_keys(&ws, cx, &one), "the author types on");
    keys(cx, "secondary-z");
    filled(cx, 1, "the grid is back");
    pump(cx);
    assert_eq!(stored(&lib, &one), "刚写的一段话");
    keys(cx, "secondary-shift-z");
    filled(cx, 0, "and empty again");
    keys(cx, "secondary-z");
    filled(cx, 1, "and back");
    pump(cx);
    keys(cx, "secondary-z");
    pump(cx);
    assert_eq!(stored(&lib, &one), "", "then what was written before");
    filled(cx, 1, "nothing else of the book's");
}

/// The comments of `book`: `id status words`, in the order they are listed.
fn comments(lib: &Workspace, book: &str) -> Vec<(String, String, String)> {
    let read = |c: &Value, key: &str| c[key].as_str().unwrap().to_owned();
    call(lib, "comment.list", json!({"book": book}))
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let words = c["body"]["text"].as_str().unwrap().to_owned();
            (read(c, "id"), read(c, "status"), words)
        })
        .collect()
}

/// Writes `words` as a comment on the first two characters of `id`'s text,
/// from its composer over the page.
fn comment_on(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, words: &str) {
    cx.update(|window, cx| {
        let page = ws.read(cx).editor_of(&entry(id)).unwrap();
        let prose = page.read(cx).editor().clone();
        prose.update(cx, |p, cx| p.select(0, 0..2, window, cx));
    });
    pump(cx);
    cx.dispatch_action(dr_shell::NewComment);
    wait(ws, cx, "the composer", |w, _| w.composer.is_some());
    let composer = ws.read_with(cx, |w, _| w.composer.as_ref().unwrap().view().clone());
    assert!(!entry_text_has_keys(ws, cx, id));
    composer.update(cx, |c, cx| {
        c.set_text(words, cx);
        c.save(cx);
    });
    wait(ws, cx, "it is written", |w, _| w.composer.is_none());
    pump(cx);
    assert!(entry_text_has_keys(ws, cx, id), "the author types on");
}

/// ⌘Z right after a comment takes the comment back, not the words written
/// before it, and ⇧⌘Z brings each back in the order they went (X-exp-9).
#[gpui::test]
fn undo_after_a_comment_takes_the_comment_back_first(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let one = ids(&lib, &book).ch[0].clone();
    let (ws, cx) = open(cx, &lib, &book);
    write_on_entry_page(&ws, cx, &one, 0);
    let empty = stored(&lib, &one);
    let listed = comments(&lib, &book).len();
    cx.simulate_input("先写的。");
    pump(cx);
    let written = format!("先写的。{empty}");
    assert_eq!(stored(&lib, &one), written);
    comment_on(&ws, cx, &one, "这里要改");
    let is = |cx: &mut VisualTestContext, more: usize, text: &str, what: &str| {
        let (lib, book, one, text) = (lib.clone(), book.clone(), one.clone(), text.to_owned());
        wait_until(cx, what, move |_| {
            comments(&lib, &book).len() == listed + more && stored(&lib, &one) == text
        });
        pump(cx);
    };
    is(cx, 1, &written, "a comment");
    keys(cx, "secondary-z");
    is(cx, 0, &written, "the comment went first");
    keys(cx, "secondary-z");
    is(cx, 0, &empty, "then the words");
    keys(cx, "secondary-shift-z");
    is(cx, 0, &written, "the words come back first");
    keys(cx, "secondary-shift-z");
    is(cx, 1, &written, "then the comment");
    // Written on after it, ⌘Z is the text's.
    cx.update(|window, cx| {
        let page = ws.read(cx).editor_of(&entry(&one)).unwrap();
        let prose = page.read(cx).editor().clone();
        prose.update(cx, |p, cx| p.select(0, 0..0, window, cx));
    });
    cx.simulate_input("接着写，");
    pump(cx);
    is(cx, 1, &format!("接着写，{written}"), "written on");
    keys(cx, "secondary-z");
    is(cx, 1, &written, "the words were the last thing done");
}

/// The same for what is done to a comment in the review beside the page:
/// resolved, a checklist item ticked, its words changed; the author goes
/// back to the text and presses ⌘Z.
#[gpui::test]
fn undo_after_the_review_takes_what_was_done_there_back_first(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let one = ids(&lib, &book).ch[0].clone();
    let doc = format!("body:{one}/{BODY}");
    // Only the two below in the review, both in sight.
    for (id, ..) in comments(&lib, &book) {
        call(&lib, "comment.delete", json!({"book": book, "id": id}));
    }
    call(
        &lib,
        "module.set_prose",
        json!({"book": book, "owner": one, "module": BODY, "paragraphs": [
            {"text": "雨还在下。"},
            {"text": "检查道具", "list": "task", "checked": false},
        ]}),
    );
    call(&lib, "comment.project", json!({"doc": doc, "tasks": []}));
    let made = call(
        &lib,
        "comment.create",
        json!({"book": book, "target": {"kind": "entry", "id": one}, "module": BODY,
               "range": [0, 2], "body": "这里要改"}),
    );
    let comment = made["id"].as_str().unwrap().to_owned();
    let task = comments(&lib, &book)
        .into_iter()
        .find(|c| c.2 == "检查道具")
        .expect("the item's comment")
        .0;
    let (ws, cx) = open(cx, &lib, &book);
    write_on_entry_page(&ws, cx, &one, 0);
    let before = stored(&lib, &one);
    if !ws.read_with(cx, |w, _| w.right.open) {
        ws.update_in(cx, |w, window, cx| w.toggle_right(window, cx));
    }
    cx.simulate_input("先写的。");
    pump(cx);
    let written = format!("先写的。{before}");
    assert_eq!(stored(&lib, &one), written);

    let drawn = |cx: &mut VisualTestContext, selector: String| {
        let selector: &'static str = Box::leak(selector.into_boxed_str());
        wait_until(cx, selector, |cx| cx.debug_bounds(selector).is_some());
        wait_until(cx, "it stands still", |cx| {
            let at = cx.debug_bounds(selector);
            pump(cx);
            at.is_some() && at == cx.debug_bounds(selector)
        });
        cx.debug_bounds(selector).unwrap().center()
    };
    let is = |cx: &mut VisualTestContext, id: &str, status: &str, words: &str, text: &str| {
        let (lib, book, one) = (lib.clone(), book.clone(), one.clone());
        let want = (id.to_owned(), status.to_owned(), words.to_owned());
        let text = text.to_owned();
        wait_until(cx, &format!("{want:?} {text}"), move |_| {
            comments(&lib, &book).contains(&want) && stored(&lib, &one) == text
        });
        pump(cx);
    };
    let back_to_the_text = |cx: &mut VisualTestContext| {
        let caret = cx.update(|_, cx| {
            let page = ws.read(cx).editor_of(&entry(&one)).unwrap();
            page.read(cx).editor().read(cx).caret_bounds().unwrap()
        });
        click(cx, caret.center(), 1);
        assert!(entry_text_has_keys(&ws, cx, &one));
    };
    for (id, words) in [(&comment, "这里要改"), (&task, "检查道具")] {
        if id == &task {
            let folded = drawn(cx, "review-primary-tasks".to_owned());
            click(cx, folded, 1);
        }
        let ring = drawn(cx, format!("review-primary-card-check-{id}"));
        click(cx, ring, 1);
        is(cx, id, "resolved", words, &written);
        back_to_the_text(cx);
        keys(cx, "secondary-z");
        is(cx, id, "open", words, &written);
        keys(cx, "secondary-shift-z");
        is(cx, id, "resolved", words, &written);
        keys(cx, "secondary-z");
        is(cx, id, "open", words, &written);
    }
    // The comment's words, saved as the author leaves them for the text.
    let toggle = drawn(cx, format!("review-primary-card-toggle-{comment}"));
    click(cx, toggle, 1);
    let words = drawn(cx, "review-card-inline-body".to_owned());
    click(cx, words, 1);
    drawn(cx, "review-sheet-editor".to_owned());
    keys(cx, "secondary-a");
    cx.simulate_input("改短一点");
    pump(cx);
    back_to_the_text(cx);
    is(cx, &comment, "open", "改短一点", &written);
    keys(cx, "secondary-z");
    is(cx, &comment, "open", "这里要改", &written);
    keys(cx, "secondary-z");
    is(cx, &comment, "open", "这里要改", &before);
}

fn undo_after_a_button_beside_the_text(order: [usize; 2], cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let modules = [
        json!({"id": BODY, "kind": "prose", "name": "正文"}),
        json!({"id": "mod-kv", "kind": "kv", "name": "字段"}),
    ];
    let modules = order.map(|ix| modules[ix].clone());
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-text-fields", "name": "人物", "modules": modules}}),
    );
    let one = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": null, "title": "周大", "template": "tpl-text-fields"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row = |n: &str| {
        json!({"book": book, "entry": one, "module": "mod-kv",
               "row": {"id": n, "key": n, "value": "六十"}})
    };
    for n in ["甲", "乙"] {
        call(&lib, "module.put_kv", row(n));
    }
    let (ws, cx) = open(cx, &lib, &book);
    let rows = |cx: &mut VisualTestContext, n: usize, what: &str| {
        let (lib, book, one) = (lib.clone(), book.clone(), one.clone());
        wait_until(cx, what, move |_| {
            let read = call(
                &lib,
                "module.read",
                json!({"book": book, "entry": one, "module": "mod-kv"}),
            );
            read.to_string().matches("六十").count() == n
        });
    };
    let take_out = |cx: &mut VisualTestContext| {
        let row = cx.debug_bounds("kv-mod-kv-0-row").expect("the row");
        cx.simulate_mouse_move(row.center(), None, Modifiers::default());
        pump(cx);
        let button = cx.debug_bounds("kv-mod-kv-0-remove").expect("its button");
        click(cx, button.center(), 1);
        pump(cx);
    };
    write_on_entry_page(&ws, cx, &one, 0);
    wait_until(cx, "the page turned", |cx| {
        pump(cx);
        cx.debug_bounds("page-main-under").is_none()
    });
    cx.simulate_input("刚写的一段话");
    pump(cx);
    assert_eq!(stored(&lib, &one), "刚写的一段话");
    take_out(cx);
    rows(cx, 1, "one row out");
    take_out(cx);
    rows(cx, 0, "both out");
    pump(cx);
    assert!(entry_text_has_keys(&ws, cx, &one), "the author types on");
    for left in [1, 2] {
        keys(cx, "secondary-z");
        rows(cx, left, "the row back");
        pump(cx);
        assert_eq!(stored(&lib, &one), "刚写的一段话");
    }
    keys(cx, "secondary-shift-z");
    rows(cx, 1, "and out again");
    keys(cx, "secondary-z");
    rows(cx, 2, "and back");
    pump(cx);
    keys(cx, "secondary-z");
    pump(cx);
    assert_eq!(stored(&lib, &one), "", "then what was written before");
    rows(cx, 2, "nothing else of the book's");

    take_out(cx);
    rows(cx, 1, "a row out");
    pump(cx);
    cx.simulate_input("接着写");
    pump(cx);
    keys(cx, "secondary-z");
    pump(cx);
    assert_eq!(stored(&lib, &one), "");
    rows(cx, 1, "the words were the last thing done");
}

/// ↑↓ go row by row and stop at either end; → unfolds, then goes to the
/// first row inside; ← folds, then goes out to the row it is under; the
/// pointer folding a row the keyboard is inside takes the keyboard to that
/// row. Unfilled, the column is the compact index (2026-12-05): the
/// chapters are name tiles in their act's frame, ← → one tile, ↑↓ a line,
/// past the last line out to the row after, ← on the first tile out to the
/// act. (Until then they were rows of a list: ↓ went chapter by chapter
/// and ← on any chapter went out to its act.)
///
/// 2026-12-06 作者定：「列表 | 紧凑」 is back, and an act is a list, so the
/// manuscript Tab now opens on the list; this walk asks for 紧凑, where the
/// chapters are tiles. The list's own walk is `the_arrows_walk_a_list`.
#[gpui::test]
fn the_arrows_walk_fold_and_go_in_and_out(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    // Short names: an act's two chapters on one line of tiles.
    for (n, id) in ids.ch.iter().enumerate() {
        call(
            &lib,
            "entry.update",
            json!({"book": book, "id": id, "title": format!("第{}章", n + 1)}),
        );
    }
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    compact(&ws, cx);
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch[0]));
    keys(cx, "right");
    assert!(in_tree(&ws, cx, &ch[1]), "→ the next tile");
    keys(cx, "right");
    assert!(in_tree(&ws, cx, &ch[1]), "→ on the last tile: nothing");
    keys(cx, "down");
    assert!(
        in_tree(&ws, cx, &ids.act2),
        "↓ past the tiles' last line: the row after"
    );
    keys(cx, "down right");
    assert!(in_tree(&ws, cx, &ch[3]), "the last tile");
    keys(cx, "down");
    assert!(in_tree(&ws, cx, &ch[3]), "it stops at the end");
    keys(cx, "left");
    assert!(in_tree(&ws, cx, &ch[2]), "← a tile back");
    keys(cx, "left");
    assert!(in_tree(&ws, cx, &ids.act2), "← on the first tile: out");
    keys(cx, "left");
    assert!(in_tree(&ws, cx, &ids.act2));
    let t = tree(&ws, cx);
    assert!(
        t.read_with(cx, |t, _| t.folded.contains(&ids.act2)),
        "← folds"
    );
    keys(cx, "left");
    assert!(in_tree(&ws, cx, &ids.manuscript), "← on a folded row: out");
    keys(cx, "left");
    assert!(
        in_tree(&ws, cx, &ids.manuscript),
        "nothing outside the Tab's own"
    );
    keys(cx, "up");
    assert!(tabs_have_keys(&ws, cx), "↑ on the first row: the Tab row");
    keys(cx, "down");
    // Back in the tree it lands as it comes in: the page in front.
    assert!(in_tree(&ws, cx, &ch[0]));
    keys(cx, "up");
    assert!(
        in_tree(&ws, cx, &ids.act1),
        "↑ on the tiles' first line: the row before"
    );
    keys(cx, "up");
    assert!(in_tree(&ws, cx, &ids.manuscript));
    keys(cx, "right");
    assert!(
        in_tree(&ws, cx, &ids.act1),
        "→ on an open row: its first row"
    );
    keys(cx, "down");
    assert!(in_tree(&ws, cx, &ch[0]));
    keys(cx, "down");
    assert!(in_tree(&ws, cx, &ids.act2));
    keys(cx, "right");
    assert!(in_tree(&ws, cx, &ids.act2));
    assert!(
        !t.read_with(cx, |t, _| t.folded.contains(&ids.act2)),
        "→ unfolds"
    );
    keys(cx, "right");
    assert!(in_tree(&ws, cx, &ch[2]), "→ again: the first tile inside");
    // The pointer folds the act the keyboard is in: the keyboard follows.
    t.update(cx, |t, cx| t.toggle(&ids.act2, cx));
    pump(cx);
    assert!(in_tree(&ws, cx, &ids.act2));
    assert!(!editor_has_keys(&ws, cx, &ch[0]));
}

/// 2026-12-06 作者定：the list is back. There a chapter is a row of its
/// own, so ↓ goes chapter by chapter (no line of tiles to cross) and ← on
/// any chapter goes straight out to its act.
#[gpui::test]
fn the_arrows_walk_a_list(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    show_as(&ws, cx, dr_shell::v3::tab_fill::UnfilledLayout::List);
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch[0]));
    keys(cx, "down");
    assert!(in_tree(&ws, cx, &ch[1]), "↓ the next chapter");
    keys(cx, "left");
    assert!(in_tree(&ws, cx, &ids.act1), "← out to its act");
    keys(cx, "right");
    assert!(in_tree(&ws, cx, &ch[0]), "→ back in, at its first chapter");
}

/// An attached row (2026-12-06: marked by the short sand stroke under its
/// name, no dots and no dotted guide) is walked like a living one: the
/// keyboard stops on it, opens its card and its page, and ← goes to the row
/// it is attached to.
#[gpui::test]
fn an_attached_row_is_walked_like_a_living_one(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    // The seed hangs 第1章 on both lines and 第3章 on 灯塔.
    let (ch1, ch3) = (ids.ch[0].clone(), ids.ch[2].clone());
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.storylines));
    open_page(&ws, cx, &ch1);
    let twice = keys_of(&ws, cx, &ch1);
    assert_eq!(twice.len(), 2, "{twice:?}");
    assert!(twice.iter().all(|k| k.contains('~')));
    keys(cx, "secondary-shift-l");
    assert_eq!(
        kb_key(&ws, cx).as_ref(),
        Some(&twice[0]),
        "shown twice: the first"
    );
    // Both rows of the page in front have the brush frame.
    let t = tree(&ws, cx);
    assert!(t.read_with(cx, |t, _| t.stops().iter().filter(|s| s.id == ch1).count()) == 2);
    keys(cx, "down");
    assert!(in_tree(&ws, cx, &ch3), "it stops on the attached row");
    keys(cx, "space");
    let card = card_keys(&ws, cx);
    assert!(card.read_with(cx, |k, _| k.is_open()), "its card opens");
    keys(cx, "escape");
    assert!(in_tree(&ws, cx, &ch3));
    keys(cx, "enter");
    wait(&ws, cx, "its page in front", |w, _| {
        w.nav.current().is_some_and(|t| t.same_page(&entry(&ch3)))
    });
    assert!(in_tree(&ws, cx, &ch3), "a preview: the keyboard stays");
    keys(cx, "left");
    assert!(in_tree(&ws, cx, &ids.lighthouse), "← : the row it hangs on");
}

/// Walking past what shows scrolls the tree, not the page.
#[gpui::test]
fn walking_past_what_shows_scrolls_the_tree(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    for n in 0..40 {
        call(
            &lib,
            "entry.create",
            json!({"book": book, "parent": ids.act2, "template": "tpl-chapter", "title": format!("合成 {n}")}),
        );
    }
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    open_page(&ws, cx, &ids.ch[0]);
    let page = page_scroll(&ws, cx);
    keys(cx, "secondary-shift-l");
    let t = tree(&ws, cx);
    let top = t.read_with(cx, |t, _| t.scroll_state().logical_scroll_top().item_ix);
    assert_eq!(top, 0);
    for _ in 0..40 {
        cx.simulate_keystrokes("down");
    }
    pump(cx);
    pump(cx);
    let key = kb_key(&ws, cx).unwrap();
    assert!(painted(cx, format!("kb-row-{key}")), "the row is drawn");
    let top = t.read_with(cx, |t, _| t.scroll_state().logical_scroll_top().item_ix);
    assert!(top > 0, "the tree scrolled");
    assert_eq!(page_scroll(&ws, cx), page, "the page did not");
    assert!(kb(&ws, cx).1);
}

/// Enter: a preview with the keyboard still in the tree; again on the same
/// row, the page kept and the keyboard there; on a row already kept in
/// front, the page has the keyboard and no tab is added.
#[gpui::test]
fn enter_previews_then_keeps_and_goes_to_the_page(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    keys(cx, "secondary-shift-l");
    keys(cx, "down enter");
    wait(&ws, cx, "a preview of 第2章", |w, _| {
        w.nav.current().is_some_and(|t| t.same_page(&entry(&ch[1])))
    });
    assert!(ws.read_with(cx, |w, _| w.nav.active_tab().unwrap().focused().preview));
    for _ in 0..4 {
        pump(cx);
    }
    assert!(in_tree(&ws, cx, &ch[1]), "the keyboard stays in the tree");
    keys(cx, "enter");
    wait_until(cx, "第2章's editor with the keyboard", |cx| {
        editor_has_keys(&ws, cx, &ch[1])
    });
    assert!(!ws.read_with(cx, |w, _| w.nav.active_tab().unwrap().focused().preview));
    let tabs = ws.read_with(cx, |w, _| w.nav.tabs().len());
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch[1]));
    keys(cx, "enter");
    wait_until(cx, "the editor again", |cx| {
        editor_has_keys(&ws, cx, &ch[1])
    });
    assert_eq!(ws.read_with(cx, |w, _| w.nav.tabs().len()), tabs);
    // The Tab's own row opens its page, not an unfolding.
    keys(cx, "secondary-shift-l up up up");
    assert!(in_tree(&ws, cx, &ids.manuscript));
    keys(cx, "enter");
    wait(&ws, cx, "书稿's page", |w, _| {
        w.nav
            .current()
            .is_some_and(|t| t.same_page(&entry(&ids.manuscript)))
    });
    assert!(in_tree(&ws, cx, &ids.manuscript));
}

/// A click previews and leaves the keyboard in the tree on that row; a
/// double click keeps the page and gives it the keyboard; a press on the
/// tree's blank space brings the keyboard in where it lands.
#[gpui::test]
fn a_click_previews_in_the_tree_a_double_click_goes_to_the_page(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    let key = keys_of(&ws, cx, &ch[2]).remove(0);
    let at = row_at(cx, &key);
    click(cx, at, 1);
    wait(&ws, cx, "a preview of 第3章", |w, _| {
        w.nav.current().is_some_and(|t| t.same_page(&entry(&ch[2])))
    });
    for _ in 0..4 {
        pump(cx);
    }
    assert!(
        in_tree(&ws, cx, &ch[2]),
        "a click: the keyboard in the tree, on that row"
    );
    assert!(ws.read_with(cx, |w, _| w.nav.active_tab().unwrap().focused().preview));
    let key = keys_of(&ws, cx, &ch[3]).remove(0);
    let at = row_at(cx, &key);
    click(cx, at, 1);
    click(cx, at, 2);
    wait_until(cx, "第4章's editor with the keyboard", |cx| {
        editor_has_keys(&ws, cx, &ch[3])
    });
    assert!(!ws.read_with(cx, |w, _| w.nav.active_tab().unwrap().focused().preview));
    assert!(!kb(&ws, cx).1);
    // The blank space under the rows.
    let tree_bounds = cx
        .debug_bounds(Box::leak(
            format!("kb-tree-{}", ids.manuscript).into_boxed_str(),
        ))
        .unwrap();
    click(
        cx,
        point(tree_bounds.center().x, tree_bounds.bottom() - px(20.0)),
        1,
    );
    assert!(
        in_tree(&ws, cx, &ch[3]),
        "blank space: in, on the page in front"
    );
}

/// The ids of the card's rows for `id`, in the card's order.
fn card_rows(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> Vec<String> {
    cx.update(|_, cx| {
        let host = dr_shell::pages::PageMenuHost::of(ws, cx);
        dr_shell::v3::card::rows(&entry(id), &host, &Default::default(), cx)
            .iter()
            .map(|r| r.id.to_string())
            .collect()
    })
}

/// The keyboard in the tree onto `id`'s first row, with ↑↓.
fn walk_to(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    let target = keys_of(ws, cx, id).remove(0);
    for _ in 0..40 {
        let t = tree(ws, cx);
        let (at, to) = t.read_with(cx, |t, _| {
            let stops = t.stops();
            let pos = |k: &str| stops.iter().position(|s| s.key == k);
            (t.keyboard_row().and_then(pos), pos(&target))
        });
        match (at, to) {
            (Some(a), Some(b)) if a == b => return,
            (Some(a), Some(b)) if a < b => keys(cx, "down"),
            (Some(_), Some(_)) => keys(cx, "up"),
            _ => panic!("the keyboard is not in the tree"),
        }
    }
    panic!("{id} cannot be reached");
}

fn card_at(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<usize> {
    let keys = card_keys(ws, cx);
    keys.read_with(cx, |k, _| k.at())
}

/// The keyboard in the card onto row `index`, with ↑↓.
fn card_to(ws: &Entity<Shell>, cx: &mut VisualTestContext, index: usize) {
    for _ in 0..20 {
        match card_at(ws, cx) {
            Some(at) if at == index => return,
            Some(at) if at < index => keys(cx, "down"),
            Some(_) => keys(cx, "up"),
            None => panic!("the card is closed"),
        }
    }
    panic!("row {index} cannot be reached");
}

/// A card row's debug selector: the card of the row in list row `row`.
fn card_row_selector(level: &str, row: usize, entry: &str, id: &str) -> String {
    format!("g2-card-{level}-row-{row}-{entry}-{id}")
}

fn list_row(ws: &Entity<Shell>, cx: &mut VisualTestContext, key: &str) -> usize {
    let t = tree(ws, cx);
    t.read_with(cx, |t, _| {
        t.stops()
            .iter()
            .find(|s| s.key == key)
            .and_then(|s| s.list_row)
            .unwrap()
    })
}

/// Space opens the row's card with its first row lit; ↑↓ walk it over the
/// hairline and stop at either end; the pointer moving onto a row takes the
/// keyboard there, one row lit at a time; Esc and Space close it, back on
/// the row; on 「打开」 the page is kept and has the keyboard; on 「新建」
/// the new title has it.
#[gpui::test]
fn space_opens_the_card_and_the_arrows_walk_it(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    keys(cx, "secondary-shift-l down space");
    let keys_in = card_keys(&ws, cx);
    assert!(keys_in.read_with(cx, |k, _| k.is_open()));
    let rows = card_rows(&ws, cx, &ch[1]);
    assert!(
        rows.iter().all(|r| r != "entry-toggle-level"),
        "entry hover card omits entry-toggle-level"
    );
    let stops = keys_in.read_with(cx, |k, _| k.stops().to_vec());
    assert_eq!(stops.len(), rows.len());
    let first = stops.iter().position(|s| *s).unwrap();
    let last = stops.iter().rposition(|s| *s).unwrap();
    assert_eq!(card_at(&ws, cx), Some(first), "the first row is lit");
    assert_eq!(
        rows[last], "entry-trash",
        "the danger row last, past the hairline"
    );
    let key = kb_key(&ws, cx).unwrap();
    let row = list_row(&ws, cx, &key);
    let sel = |id: &str| card_row_selector(&ids.manuscript, row, &ch[1], id);
    assert!(painted(cx, format!("{}-keyboard", sel(&rows[first]))));
    keys(cx, "up");
    assert_eq!(card_at(&ws, cx), Some(first), "↑ on the first: it stays");
    for _ in 0..rows.len() + 2 {
        keys(cx, "down");
    }
    assert_eq!(
        card_at(&ws, cx),
        Some(last),
        "↓ to the end over the hairline, then it stays"
    );
    keys(cx, "left right");
    assert_eq!(card_at(&ws, cx), Some(last), "← → do nothing in the card");
    let card_focus = keys_in.read_with(cx, |k, _| k.focus_handle().clone());
    assert!(
        cx.update(|window, _| card_focus.is_focused(window)),
        "the card has the keyboard"
    );
    // The pointer onto 「打开」: the keyboard follows; one row lit.
    let open_row = rows.iter().position(|r| r == "entry-open").unwrap();
    let at = cx
        .debug_bounds(Box::leak(sel("entry-open").into_boxed_str()))
        .expect("the open row");
    cx.simulate_mouse_move(at.center(), None, Modifiers::none());
    pump(cx);
    assert_eq!(card_at(&ws, cx), Some(open_row));
    assert!(painted(cx, format!("{}-keyboard", sel("entry-open"))));
    assert!(!painted(cx, format!("{}-keyboard", sel("entry-trash"))));
    // Esc and Space close it, the keyboard back on its row.
    keys(cx, "escape");
    assert!(!keys_in.read_with(cx, |k, _| k.is_open()));
    assert!(in_tree(&ws, cx, &ch[1]));
    keys(cx, "space");
    assert!(keys_in.read_with(cx, |k, _| k.is_open()));
    keys(cx, "space");
    assert!(!keys_in.read_with(cx, |k, _| k.is_open()));
    assert!(in_tree(&ws, cx, &ch[1]));
    // 「打开」: kept, the page with the keyboard, the card gone.
    keys(cx, "space");
    assert!(keys_in.read_with(cx, |k, _| k.is_open()));
    let open_row = card_rows(&ws, cx, &ch[1])
        .iter()
        .position(|r| r == "entry-open")
        .unwrap();
    card_to(&ws, cx, open_row);
    keys(cx, "enter");
    wait_until(cx, "第2章's editor with the keyboard", |cx| {
        editor_has_keys(&ws, cx, &ch[1])
    });
    assert!(!keys_in.read_with(cx, |k, _| k.is_open()));
    assert!(!ws.read_with(cx, |w, _| w.nav.active_tab().unwrap().focused().preview));
    // 「新建」: the new page opens directly, its title taking the keyboard.
    keys(cx, "secondary-shift-l space");
    let new = card_rows(&ws, cx, &ch[1])
        .iter()
        .position(|r| r == "entry-new")
        .unwrap();
    card_to(&ws, cx, new);
    let count = ws.read_with(cx, |w, _| w.book.v3().unwrap().entries.len());
    keys(cx, "enter");
    let made = new_entry_at_title(&ws, cx, count);
    assert!(!keys_in.read_with(cx, |k, _| k.is_open()));
    rename_and_undo(&ws, cx, &made);
    assert!(!kb(&ws, cx).1);
}

fn new_entry_at_title(ws: &Entity<Shell>, cx: &mut VisualTestContext, old_count: usize) -> String {
    wait(ws, cx, "one new untitled entry, open and kept", |w, _| {
        let v = w.book.v3().unwrap();
        let Some(Target::Entry { id, module: None }) = w.nav.current() else {
            return false;
        };
        w.dialog.is_none()
            && v.entries.len() == old_count + 1
            && v.entry(id.as_str()).is_some_and(|e| e.title == "未命名")
            && !w.nav.active_tab().unwrap().focused().preview
    });
    let id = ws.read_with(cx, |w, _| match w.nav.current().unwrap() {
        Target::Entry { id, .. } => id.to_string(),
        _ => unreachable!(),
    });
    wait_until(cx, "the full title selected", |cx| {
        cx.update(|window, cx| {
            let Some(head) = dr_view_page::entry_head::head_of(&id, cx) else {
                return false;
            };
            let field = head.read(cx).title().read(cx);
            field.focus_handle(cx).is_focused(window)
                && field.text() == "未命名"
                && field.composer().selection() == (0.."未命名".len())
        })
    });
    id
}

fn rename_and_undo(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    cx.simulate_input("合成新条目");
    cx.update(|_, cx| {
        let head = dr_view_page::entry_head::head_of(id, cx).unwrap();
        assert_eq!(head.read(cx).title().read(cx).text(), "合成新条目");
    });
    keys(cx, "enter");
    wait(ws, cx, "the new title saved", |w, _| {
        w.book.v3().unwrap().entry(id).unwrap().title == "合成新条目"
    });
    // Use the book's undo, as when the caret has left the page.
    cx.update(|window, cx| {
        let focus = ws.read(cx).focus_handle().clone();
        focus.focus(window, cx);
    });
    keys(cx, "secondary-z");
    wait(ws, cx, "the rename undone in one step", |w, _| {
        w.book.v3().unwrap().entry(id).unwrap().title == "未命名"
    });
    keys(cx, "secondary-z");
    wait(ws, cx, "the creation undone in one step", |w, _| {
        w.book.v3().unwrap().entry(id).is_none() && !w.nav.is_open(&entry(id))
    });
}

fn press_block_new(
    ws: &Entity<Shell>,
    cx: &mut VisualTestContext,
    host: &str,
    block: dr_shell::v3::page::Block,
) -> String {
    let target = entry(host);
    ws.update(cx, |w, cx| w.open(target.clone(), Open::KEEP, cx));
    let selector = match block {
        dr_shell::v3::page::Block::Below => "v3-block-new-children",
        dr_shell::v3::page::Block::Attached => "v3-block-new-members",
    };
    wait_until(cx, "the block's new button drawn", |cx| {
        cx.debug_bounds(selector).is_some()
    });
    let count = ws.read_with(cx, |w, _| w.book.v3().unwrap().entries.len());
    // Under a blank sheet it may be below the window: read down to it.
    let window = cx.update(|w, _| w.viewport_size());
    let low = window.height - px(80.);
    for _ in 0..40 {
        if cx.debug_bounds(selector).unwrap().bottom() < low {
            break;
        }
        cx.simulate_event(gpui::ScrollEvent {
            position: point(window.width / 2., window.height / 2.),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
            ..Default::default()
        });
        pump(cx);
    }
    let at = cx.debug_bounds(selector).unwrap().center();
    click(cx, at, 1);
    new_entry_at_title(ws, cx, count)
}

#[gpui::test]
fn below_block_creates_without_a_template_when_no_default_is_set(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": ids.act1, "overrides": {"default_template": null}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    let made = press_block_new(&ws, cx, &ids.act1, dr_shell::v3::page::Block::Below);
    ws.read_with(cx, |w, _| {
        let e = w.book.v3().unwrap().entry(&made).unwrap();
        assert_eq!(e.parent.as_deref(), Some(ids.act1.as_str()));
        assert!(e.template.is_none() && e.primary.is_none());
    });
    rename_and_undo(&ws, cx, &made);
}

#[gpui::test]
fn attached_block_uses_the_hosts_default_template_and_residence(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    call(
        &lib,
        "entry.update",
        json!({
            "book": book,
            "id": ids.lighthouse,
            "overrides": {"home": ids.act2, "default_template": "tpl-chapter"}
        }),
    );
    let (ws, cx) = open(cx, &lib, &book);
    let host = &ids.lighthouse;
    let made = press_block_new(&ws, cx, host, dr_shell::v3::page::Block::Attached);
    ws.read_with(cx, |w, _| {
        let v = w.book.v3().unwrap();
        let e = v.entry(&made).unwrap();
        assert_eq!(e.parent.as_deref(), Some(ids.act2.as_str()));
        assert_eq!(e.template.as_deref(), Some("tpl-chapter"));
        assert_eq!(e.primary.as_deref(), Some(host.as_str()));
        assert!(
            v.memberships
                .iter()
                .any(|m| m.host == *host && m.member == made)
        );
    });
    rename_and_undo(&ws, cx, &made);
}

/// 「放进最近删除」 in the card: the row goes, the keyboard on the row after
/// it (before it, at the end); ⌘Z brings it back.
#[gpui::test]
fn putting_a_row_away_leaves_the_keyboard_on_the_next(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    let trash = |ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str| {
        keys(cx, "space");
        let rows = card_rows(ws, cx, id);
        card_to(
            ws,
            cx,
            rows.iter().position(|r| r == "entry-trash").unwrap(),
        );
        keys(cx, "enter");
        let id = id.to_owned();
        wait(ws, cx, "the row gone", move |w, _| {
            w.book.v3().unwrap().entry(&id).is_none()
        });
        pump(cx);
    };
    keys(cx, "secondary-shift-l down");
    assert!(in_tree(&ws, cx, &ch[1]));
    trash(&ws, cx, &ch[1]);
    assert!(in_tree(&ws, cx, &ids.act2), "the row after");
    keys(cx, "secondary-z");
    wait(&ws, cx, "第2章 back", |w, _| {
        w.book.v3().unwrap().entry(&ch[1]).is_some()
    });
    assert!(kb(&ws, cx).1);
    keys(cx, "down down");
    assert!(in_tree(&ws, cx, &ch[3]), "the last row");
    trash(&ws, cx, &ch[3]);
    assert!(in_tree(&ws, cx, &ch[2]), "at the end: the row before");
}

/// The tree's first row, ↑: the Tab row, the selected Tab with the ring;
/// ← → choose the Tab (written with the project) and stop at the ends; ↓
/// goes back into the tree where it lands; Esc goes to the page. A click
/// on a Tab from the tree takes the keyboard into the new Tab's tree; from
/// the page, it stays on the page.
#[gpui::test]
fn the_tab_row_takes_left_right_and_down(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch1 = ids.ch[0].clone();
    open_page(&ws, cx, &ch1);
    let tab_ids: Vec<String> = ws.read_with(cx, |w, _| {
        w.book
            .v3()
            .unwrap()
            .project
            .tabs
            .iter()
            .map(|t| t.id.clone())
            .collect()
    });
    keys(cx, "secondary-shift-l up up up");
    assert!(tabs_have_keys(&ws, cx));
    assert!(painted(cx, "v3-level-tabs-keyboard".into()));
    assert!(!kb(&ws, cx).1);
    keys(cx, "right");
    assert_eq!(selected_tab(&ws, cx), json!(tab_ids[2]));
    let written = tab_ids[2].clone();
    wait(
        &ws,
        cx,
        "the choice written with the project",
        move |w, _| w.book.v3().unwrap().project.selected_tab.as_deref() == Some(written.as_str()),
    );
    assert!(tabs_have_keys(&ws, cx), "the keyboard stays on the row");
    keys(cx, "left left left");
    assert_eq!(
        selected_tab(&ws, cx),
        json!(tab_ids[0]),
        "it stops at the first"
    );
    for _ in 0..tab_ids.len() + 1 {
        keys(cx, "right");
    }
    assert_eq!(
        selected_tab(&ws, cx),
        json!(tab_ids.last().unwrap()),
        "it stops at the last: the manage button is not on the way"
    );
    assert!(tabs_have_keys(&ws, cx));
    keys(cx, "down");
    wait_until(cx, "the tree", |cx| in_tree(&ws, cx, &ids.texts));
    keys(cx, "up left");
    assert_eq!(selected_tab(&ws, cx), json!(tab_ids[4]));
    keys(cx, "down");
    wait_until(cx, "the story lines' tree", |cx| in_tree(&ws, cx, &ch1));
    keys(cx, "up");
    // The story lines' first row is the Tab's own; ↑ goes up to the row.
    keys(cx, "up up");
    assert!(tabs_have_keys(&ws, cx));
    keys(cx, "escape");
    assert!(
        editor_has_keys(&ws, cx, &ch1),
        "Esc on the Tab row: the page"
    );
    // A click on 「全部」 (the row's first Tab) from the page: the page keeps
    // the keyboard.
    let strip = cx.debug_bounds("v3-tab-strip").unwrap();
    let first_tab = point(strip.origin.x + px(16.0), strip.center().y);
    click(cx, first_tab, 1);
    assert_eq!(selected_tab(&ws, cx), json!(tab_ids[0]));
    assert!(
        editor_has_keys(&ws, cx, &ch1),
        "a click on a Tab: the page keeps it"
    );
    // From the tree: into the new Tab's tree, where it lands (「全部」 opens
    // expanded, so the keyboard lands directly on the open chapter `ch1`).
    tab(&ws, cx, Some(&ids.manuscript));
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch1));
    click(cx, first_tab, 1);
    assert_eq!(selected_tab(&ws, cx), json!(tab_ids[0]));
    wait_until(cx, "the keyboard in 「全部」", |cx| {
        in_tree(&ws, cx, &ch1)
    });
}

/// Managing takes no keys; Esc ends it and the keyboard is back where it
/// was before (the tree's row, or the page).
#[gpui::test]
fn managing_takes_no_keys_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch1 = ids.ch[0].clone();
    open_page(&ws, cx, &ch1);
    let sb = sidebar(&ws, cx);
    let manage = |cx: &mut VisualTestContext| {
        let btn = cx
            .debug_bounds("v3-tab-manage")
            .expect("v3-tab-manage beside the tabs");
        click(cx, btn.center(), 1);
    };
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch1));
    manage(cx);
    assert!(sb.read_with(cx, |s, _| s.is_managing()));
    let before = ws.read_with(cx, |w, _| {
        (
            w.nav.current().cloned(),
            w.book.v3().unwrap().project.clone(),
        )
    });
    let state = sb.read_with(cx, |s, cx| s.state(cx));
    keys(cx, "up down left right enter space");
    assert!(sb.read_with(cx, |s, _| s.is_managing()), "still managing");
    assert_eq!(
        ws.read_with(cx, |w, _| (
            w.nav.current().cloned(),
            w.book.v3().unwrap().project.clone()
        )),
        before,
        "the keys changed nothing"
    );
    assert_eq!(
        sb.read_with(cx, |s, cx| s.state(cx)["selected"].clone()),
        state["selected"]
    );
    keys(cx, "escape");
    assert!(!sb.read_with(cx, |s, _| s.is_managing()));
    assert!(in_tree(&ws, cx, &ch1), "back on the tree's row");
    keys(cx, "escape");
    assert!(editor_has_keys(&ws, cx, &ch1));
    manage(cx);
    assert!(sb.read_with(cx, |s, _| s.is_managing()));
    keys(cx, "escape");
    assert!(!sb.read_with(cx, |s, _| s.is_managing()));
    assert!(editor_has_keys(&ws, cx, &ch1), "back on the page");
}

/// The compact index's name tiles go by where they were drawn: ← → one
/// tile, ← on the first out to the row it is under; ↑↓ the line above or
/// below, to the tile nearest across; past the top or bottom line, out to
/// the row before or after them. A framed level's tiles are walked the
/// same way, into its frame from its legend. (Until 2026-12-05 this was the
/// rule of a Tab shown as a grid; the grid went, the compact index kept
/// it: 「Tab 显示成网格时照位置走」 is gone with the grid.)
#[gpui::test]
fn the_compact_indexs_tiles_are_walked_by_where_they_are(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let snapshot = dr_shell::book::Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    let people = v
        .entries
        .iter()
        .find(|e| e.title == "人物")
        .unwrap()
        .id
        .clone();
    // 苏竹 陆云水 韩水 and two more (five in all, so a narrow column has
    // more than one line of them); then a group holding one, framed.
    let mut tiles: Vec<String> = v.levels[&people].children.clone();
    for title in ["合成人物", "合成同伴"] {
        tiles.push(
            call(
                &lib,
                "entry.create",
                json!({"book": book, "parent": people, "template": "tpl-character", "title": title}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    assert_eq!(tiles.len(), 5);
    let after = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": people, "template": "tpl-group", "title": "合成分组", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let grouped = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": after, "template": "tpl-character", "title": "合成框内人物"}),
    )["id"].as_str().unwrap().to_owned();
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": people}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    open_page(&ws, cx, &ids.ch[0]);
    tab(&ws, cx, Some(&people));
    // The entry still says 「网格」; unfilled, the Tab is the compact index.
    assert_eq!(
        sidebar(&ws, cx).read_with(cx, |s, cx| s.state(cx)["display"].clone()),
        json!("grid")
    );
    wait_until(cx, "the compact index", |cx| {
        tree(&ws, cx).read_with(cx, |t, _| t.display)
            == dr_view_elements::panel::v3::Display::Compact
    });
    ws.update(cx, |ws, cx| {
        ws.left.width = 280.0;
        cx.notify();
    });
    let selectors: Vec<&'static str> = tiles
        .iter()
        .map(|id| &*Box::leak(format!("g2-tile-name-{id}").into_boxed_str()))
        .collect();
    wait_until(cx, "the tiles drawn", |cx| {
        selectors.iter().all(|s| cx.debug_bounds(s).is_some())
    });
    for _ in 0..5 {
        pump(cx);
    }
    let t = tree(&ws, cx);
    let stops = t.read_with(cx, |t, _| t.stops());
    assert_eq!(
        stops
            .iter()
            .filter(|s| s.tile && s.parent.as_deref() == Some(people.as_str()))
            .map(|s| s.id.clone())
            .collect::<Vec<_>>(),
        tiles,
        "the Tab's own entries are its tiles, in order"
    );
    // Where each was drawn: its line (top) and its middle across.
    let places = |cx: &mut VisualTestContext| -> Vec<(f32, f32)> {
        selectors
            .iter()
            .map(|s| {
                let b = cx.debug_bounds(s).expect("a tile drawn");
                (f32::from(b.center().x), f32::from(b.origin.y))
            })
            .collect()
    };
    let at = places(cx);
    let cols = at.iter().filter(|p| p.1 == at[0].1).count();
    assert!(
        (2..tiles.len()).contains(&cols),
        "a narrow column holds some to a line, not all: {at:?}"
    );
    // The tile on the line under (`down`) or over tile `i` nearest across.
    let nearest = |at: &[(f32, f32)], i: usize, down: bool| -> Option<usize> {
        let ys = at.iter().map(|p| p.1);
        let line = if down {
            ys.filter(|y| *y > at[i].1).fold(f32::INFINITY, f32::min)
        } else {
            ys.filter(|y| *y < at[i].1)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        (0..at.len()).filter(|j| at[*j].1 == line).min_by(|a, b| {
            (at[*a].0 - at[i].0)
                .abs()
                .total_cmp(&(at[*b].0 - at[i].0).abs())
        })
    };
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &people));
    keys(cx, "down");
    assert!(in_tree(&ws, cx, &tiles[0]), "onto the first tile");
    let tile_ring = |cx: &mut VisualTestContext, ws: &Entity<Shell>, id: &str| {
        let key = keys_of(ws, cx, id).remove(0);
        let row = list_row(ws, cx, &key);
        painted(cx, format!("g2-entry-{people}-row-{row}-{id}-keyboard"))
    };
    assert!(tile_ring(cx, &ws, &tiles[0]), "the tile has the ring");
    for tile in &tiles[1..cols] {
        keys(cx, "right");
        assert!(in_tree(&ws, cx, tile));
    }
    keys(cx, "right");
    assert!(
        in_tree(&ws, cx, &tiles[cols]),
        "→ at a line's end: the next line's first"
    );
    keys(cx, "left");
    assert!(
        in_tree(&ws, cx, &tiles[cols - 1]),
        "← at a line's start: the line above's last"
    );
    for _ in 1..(cols - 1) {
        keys(cx, "left");
    }
    assert!(in_tree(&ws, cx, &tiles[1]));
    let down = nearest(&at, 1, true).expect("a line under the first");
    keys(cx, "down");
    assert!(
        in_tree(&ws, cx, &tiles[down]),
        "↓ the nearest tile across on the next line: {at:?}"
    );
    let up = nearest(&at, down, false).expect("the first line");
    keys(cx, "up");
    assert!(
        in_tree(&ws, cx, &tiles[up]),
        "↑ the nearest tile across on the line above: {at:?}"
    );
    keys(cx, "up");
    assert!(
        in_tree(&ws, cx, &people),
        "↑ on the top line: out, the row before"
    );
    keys(cx, "down left");
    assert!(
        in_tree(&ws, cx, &people),
        "← on the first tile: the row it is under"
    );
    // The last tile, then out below to the framed group's legend.
    keys(cx, "down");
    for _ in 0..tiles.len() - 1 {
        keys(cx, "right");
    }
    assert!(in_tree(&ws, cx, tiles.last().unwrap()));
    keys(cx, "down");
    assert!(
        in_tree(&ws, cx, &after),
        "↓ on the bottom line: out, the row after (the group's legend)"
    );
    keys(cx, "up");
    assert!(
        in_tree(&ws, cx, tiles.last().unwrap()),
        "back onto the tiles: the last"
    );
    // The group's own entries are tiles inside its frame.
    keys(cx, "down right");
    assert!(
        in_tree(&ws, cx, &grouped),
        "→ from the legend into the frame's first tile"
    );
    assert!(
        tile_ring(cx, &ws, &grouped),
        "the framed tile has its keyboard ring"
    );
    keys(cx, "left");
    assert!(
        in_tree(&ws, cx, &after),
        "← from its first tile returns to the group"
    );
    keys(cx, "left right right");
    assert!(
        in_tree(&ws, cx, &grouped),
        "fold / unfold / enter the group"
    );
    keys(cx, "escape");
    // The tiles in lines for each width; ↓ follows the lines as drawn.
    let mut lines = Vec::new();
    for width in [600.0, 280.0, 600.0] {
        ws.update(cx, |ws, cx| {
            ws.left.width = width;
            cx.notify();
        });
        wait_until(cx, "the resized tiles drawn", |cx| {
            selectors.iter().all(|s| cx.debug_bounds(s).is_some())
        });
        for _ in 0..5 {
            pump(cx);
        }
        let at = places(cx);
        lines.push(at.iter().filter(|p| p.1 == at[0].1).count());
        keys(cx, "secondary-shift-l down");
        assert!(in_tree(&ws, cx, &tiles[0]));
        keys(cx, "down");
        let destination = nearest(&at, 0, true).map_or(after.as_str(), |i| tiles[i].as_str());
        assert!(
            in_tree(&ws, cx, destination),
            "↓ follows the painted lines after resizing to {width}: {at:?}"
        );
        keys(cx, "escape");
    }
    assert!(
        lines[0] > lines[1] && lines[2] == lines[0],
        "more to a line in a wider column: {lines:?}"
    );
}

/// ⌘Z with the keyboard in the column (the tree, a card, the Tab row) undoes
/// the book's last step; typing there changes nothing.
#[gpui::test]
fn cmd_z_in_the_column_is_the_books_and_typing_does_nothing(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    let text = stored(&lib, &ch[0]);
    let put_away = |ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str| {
        keys(cx, "space");
        let rows = card_rows(ws, cx, id);
        card_to(
            ws,
            cx,
            rows.iter().position(|r| r == "entry-trash").unwrap(),
        );
        keys(cx, "enter");
        let id = id.to_owned();
        wait(ws, cx, "the row gone", move |w, _| {
            w.book.v3().unwrap().entry(&id).is_none()
        });
    };
    let back = |ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        wait(ws, cx, "the row back", move |w, _| {
            w.book.v3().unwrap().entry(&id).is_some()
        });
    };
    keys(cx, "secondary-shift-l down down down");
    assert!(in_tree(&ws, cx, &ch[2]));
    put_away(&ws, cx, &ch[2]);
    assert!(in_tree(&ws, cx, &ch[3]));
    keys(cx, "up up");
    assert!(in_tree(&ws, cx, &ch[1]));
    put_away(&ws, cx, &ch[1]);
    keys(cx, "secondary-z");
    back(&ws, cx, &ch[1]);
    assert!(kb(&ws, cx).1, "in the tree: the book's ⌘Z");
    // With a card open.
    keys(cx, "up");
    assert!(in_tree(&ws, cx, &ch[1]));
    put_away(&ws, cx, &ch[1]);
    keys(cx, "space");
    assert!(card_keys(&ws, cx).read_with(cx, |k, _| k.is_open()));
    keys(cx, "secondary-z");
    back(&ws, cx, &ch[1]);
    // On the Tab row.
    let t = tree(&ws, cx);
    t.update_in(cx, |t, window, cx| t.land(window, cx));
    pump(cx);
    for _ in 0..8 {
        keys(cx, "up");
    }
    assert!(tabs_have_keys(&ws, cx));
    keys(cx, "secondary-z");
    back(&ws, cx, &ch[2]);
    // Typing in the column: nothing.
    keys(cx, "down");
    assert!(kb(&ws, cx).1);
    let (row, revision) = (
        kb_key(&ws, cx),
        ws.read_with(cx, |w, _| w.book.v3().unwrap().revision.clone()),
    );
    cx.simulate_input("字abc");
    for _ in 0..4 {
        pump(cx);
    }
    assert_eq!(kb_key(&ws, cx), row);
    assert!(kb(&ws, cx).1);
    assert_eq!(
        ws.read_with(cx, |w, _| w.book.v3().unwrap().revision.clone()),
        revision
    );
    assert_eq!(stored(&lib, &ch[0]), text, "typing reached no page");
}

#[gpui::test]
fn sidebar_hover_card_opens_beside_the_row_and_replaces_the_keyboard_card(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let [one, two, three, ..] = ids.ch.as_slice() else {
        panic!("the seed has at least three chapters");
    };
    open_page(&ws, cx, one);
    keys(cx, "secondary-shift-l space");

    let row = |id: &str, cx: &mut VisualTestContext| keys_of(&ws, cx, id).remove(0);
    let popup = |id: &str, cx: &mut VisualTestContext| {
        let key = row(id, cx);
        let n = list_row(&ws, cx, &key);
        cx.debug_bounds(Box::leak(
            format!("g2-card-{}-row-{n}-{id}-card-popup", ids.manuscript).into_boxed_str(),
        ))
    };
    assert!(popup(one, cx).is_some(), "the keyboard card opened");
    let two_key = row(two, cx);
    let at = row_at(cx, &two_key);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    pump(cx);
    assert!(popup(one, cx).is_some(), "still open during pointer dwell");
    cx.executor()
        .advance_clock(dr_ui::tokens::motion::dwell::HOVER_CARD_DELAY);
    pump(cx);
    assert!(popup(one, cx).is_none(), "the previous card closed");
    let card = popup(two, cx).expect("the pointer's card is drawn");
    let target = cx
        .debug_bounds(Box::leak(format!("kb-row-{two_key}").into_boxed_str()))
        .unwrap();
    let below_key = row(three, cx);
    let below = cx
        .debug_bounds(Box::leak(format!("kb-row-{below_key}").into_boxed_str()))
        .unwrap();
    assert!(card.left() >= target.right(), "{card:?} beside {target:?}");
    assert!((f32::from(card.top() - target.top())).abs() <= 1.0);
    assert!(card.left() >= below.right(), "the next row is clear");
    assert!(
        in_tree(&ws, cx, one),
        "the keyboard returned to its own row"
    );
    let tree = tree(&ws, cx);
    assert!(tree.read_with(cx, |tree, cx| tree.card_row(cx).is_none()));

    let first_key = row(one, cx);
    let first_at = row_at(cx, &first_key);
    for (pointer, expected, previous) in [(first_at, one, two), (at, two, one)] {
        cx.simulate_mouse_move(pointer, None, Modifiers::none());
        pump(cx);
        cx.executor()
            .advance_clock(dr_ui::tokens::motion::dwell::HOVER_CARD_DELAY);
        pump(cx);
        assert!(popup(expected, cx).is_some(), "pointer opens its row again");
        assert!(popup(previous, cx).is_none(), "the previous card closed");
        assert!(in_tree(&ws, cx, one), "the keyboard stays on its row");
    }

    keys(cx, "space");
    assert!(popup(one, cx).is_some(), "Space opens the keyboard's card");
    assert!(
        popup(two, cx).is_none(),
        "only one slot in the other direction too"
    );
}

/// A level row's 「＋」 is inside the row (the ring the pointer lights goes
/// round it), the row's hover card opens beside the row with the 「＋」
/// clear of it, and a press on the 「＋」 closes the card.
#[gpui::test]
fn a_level_rows_add_button_is_inside_the_row_and_clear_of_its_card(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let key = keys_of(&ws, cx, &ids.act1).remove(0);
    let n = list_row(&ws, cx, &key);
    let at = row_at(cx, &key);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    pump(cx);
    cx.executor()
        .advance_clock(dr_ui::tokens::motion::dwell::HOVER_CARD_DELAY);
    pump(cx);
    let popup = |cx: &mut VisualTestContext| {
        cx.debug_bounds(Box::leak(
            format!("g2-card-{}-row-{n}-{}-card-popup", ids.manuscript, ids.act1).into_boxed_str(),
        ))
    };
    let card = popup(cx).expect("the row's card is drawn");
    let row = cx
        .debug_bounds(Box::leak(format!("kb-row-{key}").into_boxed_str()))
        .unwrap();
    let add = cx
        .debug_bounds(Box::leak(
            format!("g2-add-row-{n}-{}", ids.act1).into_boxed_str(),
        ))
        .expect("the level row's 「＋」");
    assert!(
        add.left() >= row.left() && add.right() <= row.right(),
        "the 「＋」 {add:?} is inside the row {row:?}"
    );
    assert!(
        card.left() >= add.right(),
        "the card {card:?} stands clear of the 「＋」 {add:?}"
    );

    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: add.center(),
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    pump(cx);
    assert!(popup(cx).is_none(), "a press on the 「＋」 closes the card");
    let count = |lib: &Workspace| {
        Book::load(lib, &book).unwrap().v3().unwrap().levels[&ids.act1]
            .children
            .len()
    };
    let before = count(&lib);
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: add.center(),
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    // A second press at once, a double click: still one entry.
    click(cx, add.center(), 2);
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        pump(cx);
    }
    assert_eq!(count(&lib), before + 1);
}

/// The keyboard's row has the still ring, beside the brush frame of the
/// page in front; the pointer over another row leaves it there; out of the
/// column the ring goes; on the Tab row the ring is on the selected Tab.
#[gpui::test]
fn the_keyboards_row_has_the_ring_only_while_it_is_there(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    let ring = |cx: &mut VisualTestContext, ws: &Entity<Shell>, id: &str| {
        let key = keys_of(ws, cx, id).remove(0);
        let row = list_row(ws, cx, &key);
        painted(
            cx,
            format!("g2-entry-{}-row-{row}-{id}-keyboard", ids.manuscript),
        )
    };
    assert!(!ring(cx, &ws, &ch[0]));
    keys(cx, "secondary-shift-l");
    assert!(ring(cx, &ws, &ch[0]), "on the page in front's row");
    assert!(
        ws.read_with(cx, |w, _| w.nav.is_selected(&entry(&ch[0]))),
        "with its frame"
    );
    keys(cx, "down");
    assert!(ring(cx, &ws, &ch[1]));
    assert!(!ring(cx, &ws, &ch[0]));
    let key = keys_of(&ws, cx, &ch[2]).remove(0);
    let at = row_at(cx, &key);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    pump(cx);
    assert!(ring(cx, &ws, &ch[1]), "the pointer does not move it");
    assert!(!ring(cx, &ws, &ch[2]));
    keys(cx, "space");
    assert!(
        ring(cx, &ws, &ch[1]),
        "with its card open, the row keeps it"
    );
    keys(cx, "escape escape");
    assert!(editor_has_keys(&ws, cx, &ch[0]));
    for id in &ch {
        assert!(!ring(cx, &ws, id), "out of the column it goes");
    }
    assert!(!painted(cx, "v3-level-tabs-keyboard".into()));
    keys(cx, "secondary-shift-l up up up");
    assert!(
        painted(cx, "v3-level-tabs-keyboard".into()),
        "the Tab row's"
    );
    assert!(!ring(cx, &ws, &ch[0]));
}

/// Where the page in front is scrolled (the outline rail reads it).
fn page_scroll(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> f64 {
    cx.update(|window, cx| {
        let w = ws.read(cx);
        let target = w.nav.current().cloned().expect("a page in front");
        dr_shell::workspace::outline::rows(w, ws.entity_id(), &target, window, cx)
            .expect("the page's rail")
            .scroll
    })
}

/// Scrolls the page in front down a little, over its middle.
fn scroll_page(ws: &Entity<Shell>, cx: &mut VisualTestContext) {
    let left = ws.read_with(cx, |w, _| w.left.width);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(left + 400.0), px(500.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-240.0))),
        ..Default::default()
    });
    pump(cx);
    pump(cx);
}

/// A click on the row of the page already in front leaves no mark behind:
/// back on the page, ⌘[ and ⌘] to it again hand its editor the keyboard
/// (review, 1).
#[gpui::test]
fn a_click_on_the_page_in_front_leaves_no_stay_mark(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    for id in &ch[..2] {
        ws.update(cx, |w, cx| w.open(entry(id), Open::KEEP, cx));
        let id = id.clone();
        wait_until(cx, "the editor with the keyboard", |cx| {
            editor_has_keys(&ws, cx, &id)
        });
    }
    let key = keys_of(&ws, cx, &ch[1]).remove(0);
    let at = row_at(cx, &key);
    click(cx, at, 1);
    for _ in 0..4 {
        pump(cx);
    }
    assert!(in_tree(&ws, cx, &ch[1]));
    keys(cx, "escape");
    assert!(editor_has_keys(&ws, cx, &ch[1]));
    keys(cx, "secondary-[");
    wait_until(cx, "第1章's editor with the keyboard", |cx| {
        editor_has_keys(&ws, cx, &ch[0])
    });
    keys(cx, "secondary-]");
    wait_until(cx, "第2章's editor with the keyboard again", |cx| {
        editor_has_keys(&ws, cx, &ch[1])
    });
    // And by the tab keys.
    keys(cx, "ctrl-tab");
    keys(cx, "secondary-alt-left");
    wait_until(cx, "第1章 by the tab key", |cx| {
        editor_has_keys(&ws, cx, &ch[0])
    });
    keys(cx, "secondary-alt-right");
    wait_until(cx, "第2章 by the tab key", |cx| {
        editor_has_keys(&ws, cx, &ch[1])
    });
}

/// On the Tab row the selected Tab has a ring of its own, laid over its
/// block: the row looks different with the keyboard on it (review, 2).
#[gpui::test]
fn the_tab_row_rings_the_selected_tab(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    open_page(&ws, cx, &ids.ch[0]);
    assert!(cx.debug_bounds("v3-level-tabs-keyboard-ring").is_none());
    keys(cx, "secondary-shift-l up up up");
    assert!(tabs_have_keys(&ws, cx));
    let sb = sidebar(&ws, cx);
    let (tabs, selected) = sb.read_with(cx, |s, cx| {
        let state = s.state(cx);
        (state["tabs"].clone(), state["selected"].clone())
    });
    let index = tabs
        .as_array()
        .unwrap()
        .iter()
        .position(|t| t["id"] == selected)
        .unwrap();
    assert_eq!(index, 1, "书稿 is selected");
    // The keyboard is on the selected option, and the ring lies on it.
    let option = cx
        .debug_bounds("v3-level-tabs-keyboard")
        .expect("the keyed Tab");
    let ring = cx
        .debug_bounds("v3-level-tabs-keyboard-ring")
        .expect("the ring is drawn on the selected Tab");
    assert_eq!(ring, option, "the ring covers the selected Tab");
    let strip = cx.debug_bounds("v3-tab-strip").unwrap();
    assert!(ring.origin.x > strip.origin.x, "not on 「全部」, the first");
    keys(cx, "right");
    let moved = cx.debug_bounds("v3-level-tabs-keyboard-ring").unwrap();
    assert!(
        moved.origin.x > ring.origin.x,
        "it moves with the selected Tab"
    );
    keys(cx, "escape");
    assert!(cx.debug_bounds("v3-level-tabs-keyboard-ring").is_none());
}

/// The keyboard's card floats beside its row, tops level, right of the left
/// column; the pointer's still opens below its row (review, 3).
#[gpui::test]
fn the_keyboards_card_floats_beside_its_row(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    keys(cx, "secondary-shift-l down space");
    let key = kb_key(&ws, cx).unwrap();
    let row = list_row(&ws, cx, &key);
    let rows = card_rows(&ws, cx, &ch[1]);
    let first = card_row_selector(&ids.manuscript, row, &ch[1], &rows[0]);
    let lit = cx
        .debug_bounds(Box::leak(format!("{first}-keyboard").into_boxed_str()))
        .expect("the card's first row");
    let row_bounds = cx
        .debug_bounds(Box::leak(format!("kb-row-{key}").into_boxed_str()))
        .unwrap();
    let column = ws.read_with(cx, |w, _| w.left.width);
    assert!(
        lit.origin.x >= row_bounds.right() && lit.origin.x >= px(column),
        "right of the column: {lit:?} {row_bounds:?}"
    );
    assert!(
        lit.origin.y >= row_bounds.origin.y && lit.origin.y < row_bounds.origin.y + px(80.0),
        "its top level with the row's: {lit:?} {row_bounds:?}"
    );
}

/// The column closing with the keyboard in it (its crescent, the toggle
/// action, filling it) gives the page back the keyboard (review, 4).
#[gpui::test]
fn closing_the_column_gives_the_page_the_keyboard(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch1 = ids.ch[0].clone();
    open_page(&ws, cx, &ch1);
    cx.simulate_input("甲");
    pump(cx);
    // The crescent.
    keys(cx, "secondary-shift-l");
    assert!(in_tree(&ws, cx, &ch1));
    ws.update_in(cx, |w, window, cx| {
        w.click_crescent(dr_shell::workspace::Side::Left, window, cx)
    });
    wait(&ws, cx, "the column closed", |w, _| !w.left.open);
    assert!(editor_has_keys(&ws, cx, &ch1), "the crescent: the page");
    // The toggle action.
    keys(cx, "secondary-shift-l");
    wait_until(cx, "the tree", |cx| in_tree(&ws, cx, &ch1));
    cx.dispatch_action(dr_shell::actions::ToggleLeftSidebar);
    pump(cx);
    wait(&ws, cx, "the column closed", |w, _| !w.left.open);
    assert!(editor_has_keys(&ws, cx, &ch1), "the toggle: the page");
    // Filling it.
    keys(cx, "secondary-shift-l");
    wait_until(cx, "the tree", |cx| in_tree(&ws, cx, &ch1));
    ws.update_in(cx, |w, window, cx| {
        w.click_full_moon(dr_shell::workspace::Side::Left, window, cx)
    });
    wait(&ws, cx, "the column filled", |w, _| {
        w.is_filled(dr_shell::workspace::FillPlace::Left)
    });
    assert!(!kb(&ws, cx).1, "out of the column");
    ws.update_in(cx, |w, window, cx| {
        w.click_full_moon(dr_shell::workspace::Side::Left, window, cx)
    });
    wait_until(cx, "the page once the fill goes", |cx| {
        editor_has_keys(&ws, cx, &ch1)
    });
    cx.simulate_input("乙");
    wait_until(cx, "typing reaching the page", |_| {
        stored(&lib, &ch1).starts_with("甲乙")
    });
}

#[gpui::test]
fn entry_card_omits_level_switch_and_enter_closes_card(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    open_page(&ws, cx, &ids.ch[0]);
    keys(cx, "secondary-shift-l up");
    assert!(in_tree(&ws, cx, &ids.act1));
    keys(cx, "space");
    let keys_in = card_keys(&ws, cx);
    assert!(keys_in.read_with(cx, |k, _| k.is_open()));
    let act1_rows = card_rows(&ws, cx, &ids.act1);
    assert!(
        act1_rows.iter().all(|r| r != "entry-toggle-level"),
        "level entry hover card must not expose entry-toggle-level"
    );
    assert!(
        card_rows(&ws, cx, &ids.ch[1])
            .iter()
            .all(|r| r != "entry-toggle-level"),
        "non-level entry hover card must not expose entry-toggle-level"
    );
    let auto_link = act1_rows
        .iter()
        .position(|r| r == "entry-toggle-auto-link")
        .unwrap();
    let was_auto_link = ws.read_with(cx, |w, _| {
        w.book.v3().unwrap().entry(&ids.act1).unwrap().auto_link
    });
    card_to(&ws, cx, auto_link);
    keys(cx, "enter");
    wait(&ws, cx, "auto_link toggled", |w, _| {
        w.book.v3().unwrap().entry(&ids.act1).unwrap().auto_link == !was_auto_link
    });
    assert!(
        !keys_in.read_with(cx, |k, _| k.is_open()),
        "running a card row closes the hover card"
    );
    assert!(card_at(&ws, cx).is_none());
    assert!(ws.read_with(cx, |w, _| w.dialog.is_none()));
    wait_until(cx, "keyboard back on the page after card closes", |cx| {
        editor_has_keys(&ws, cx, &ids.ch[0])
    });
}

/// Enter runs the row the keyboard is on by its id: rows that came in
/// since the card was drawn do not move it onto another row, and a row that
/// went runs nothing (review, 6). The shell has the new book before the
/// card is drawn again, and Enter comes then.
#[gpui::test]
fn enter_in_the_card_runs_the_row_by_its_id(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    let enter_on = |cx: &mut VisualTestContext, fresh: Rc<Book>| {
        cx.update(|window, cx| {
            ws.update(cx, |w, _| w.book = fresh);
            window.dispatch_action(Box::new(dr_ui::components::hover_card::Confirm), cx)
        });
    };
    keys(cx, "secondary-shift-l down space");
    let rows = card_rows(&ws, cx, &ch[1]);
    let auto_link = rows
        .iter()
        .position(|r| r == "entry-toggle-auto-link")
        .unwrap();
    let was_auto_link = ws.read_with(cx, |w, _| {
        w.book.v3().unwrap().entry(&ch[1]).unwrap().auto_link
    });
    card_to(&ws, cx, auto_link);
    // Another device makes 第2章 a level: 「整书视图」 comes in above
    // 「自动链接」.
    call(
        &lib,
        "entry.set_level",
        json!({"book": book, "id": ch[1], "level": true}),
    );
    let fresh = Rc::new(Book::load(&lib, &book).unwrap());
    let now = cx.update(|_, cx| {
        let mut host = dr_shell::pages::PageMenuHost::of(&ws, cx);
        host.book = fresh.clone();
        dr_shell::v3::card::rows(&entry(&ch[1]), &host, &Default::default(), cx)
            .iter()
            .map(|r| r.id.to_string())
            .collect::<Vec<_>>()
    });
    assert_ne!(
        now[auto_link], "entry-toggle-auto-link",
        "the rows moved under it"
    );
    enter_on(cx, fresh);
    let ch2 = ch[1].clone();
    wait(
        &ws,
        cx,
        "「自动链接」 run: 第2章 auto_link flipped",
        move |w, _| w.book.v3().unwrap().entry(&ch2).unwrap().auto_link == !was_auto_link,
    );
    assert!(
        ws.read_with(cx, |w, _| w.dialog.is_none() && w.history.is_none()),
        "not the row now in its place"
    );
    assert!(!card_keys(&ws, cx).read_with(cx, |k, _| k.is_open()));
    wait_until(cx, "keyboard back on 第1章 editor", |cx| {
        editor_has_keys(&ws, cx, &ch[0])
    });
    // On 「整书视图」 of a level that stops being one before Enter: nothing.
    keys(cx, "secondary-shift-l");
    walk_to(&ws, cx, &ids.act2);
    keys(cx, "space");
    assert!(card_keys(&ws, cx).read_with(cx, |k, _| k.is_open()));
    let rows = card_rows(&ws, cx, &ids.act2);
    let book_row = rows.iter().position(|r| r == "entry-open-book").unwrap();
    card_to(&ws, cx, book_row);
    call(
        &lib,
        "entry.set_level",
        json!({"book": book, "id": ids.act2, "level": false}),
    );
    let fresh = Rc::new(Book::load(&lib, &book).unwrap());
    let page = ws.read_with(cx, |w, _| w.nav.current().cloned());
    assert!(page.as_ref().is_some_and(|p| p.same_page(&entry(&ch[0]))));
    enter_on(cx, fresh);
    for _ in 0..4 {
        pump(cx);
    }
    assert_eq!(
        ws.read_with(cx, |w, _| w.nav.current().cloned()),
        page,
        "a row that went runs nothing"
    );
    assert!(ws.read_with(cx, |w, _| w.dialog.is_none() && w.composer.is_none()));
}

/// Where the keyboard goes from the card's other rows: 「写批注」 into the
/// comment box, 「编辑模板」 into the template's page, 「历史快照」 into the
/// history, and back to the row when the history closes.
#[gpui::test]
fn the_keyboard_follows_the_cards_rows(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    cx.update(|_, cx| dr_shell::v3::set_custom_templates_enabled(true, cx));
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    let run = |ws: &Entity<Shell>, cx: &mut VisualTestContext, row: &str| {
        keys(cx, "secondary-shift-l");
        walk_to(ws, cx, &ch[1]);
        keys(cx, "space");
        let rows = card_rows(ws, cx, &ch[1]);
        card_to(ws, cx, rows.iter().position(|r| r == row).unwrap());
        keys(cx, "enter");
    };
    run(&ws, cx, "entry-write-comment");
    wait(&ws, cx, "the comment box", |w, _| w.composer.is_some());
    let in_text = cx.update(|window, cx| {
        ws.read(cx)
            .composer
            .as_ref()
            .is_some_and(|c| c.view().read(cx).editor().read(cx).is_focused(window, cx))
    });
    assert!(in_text, "「写批注」: the comment box has the keyboard");
    assert!(!kb(&ws, cx).1);
    keys(cx, "escape");
    wait(&ws, cx, "the comment box gone", |w, _| w.composer.is_none());
    run(&ws, cx, "entry-edit-template");
    wait(&ws, cx, "the template's page", |w, _| {
        matches!(w.nav.current(), Some(Target::Template(_)))
    });
    wait_until(cx, "the template's page with the keyboard", |cx| {
        cx.update(|window, cx| {
            let w = ws.read(cx);
            let key = w.nav.current().unwrap().key();
            w.editors
                .get(&key)
                .and_then(|p| p.v3.as_ref())
                .is_some_and(|page| page.read(cx).focus.contains_focused(window, cx))
        })
    });
    assert!(!kb(&ws, cx).1);
    open_page(&ws, cx, &ch[0]);
    run(&ws, cx, "entry-snapshot-history");
    wait(&ws, cx, "the history", |w, _| w.dialog.is_some());
    wait_until(cx, "the history with the keyboard", |cx| {
        cx.update(|window, cx| {
            let w = ws.read(cx);
            !w.focus_handle().is_focused(window)
                && window.focused(cx).is_some()
                && !w
                    .v3_sidebar
                    .as_ref()
                    .is_some_and(|s| s.read(cx).has_keyboard(window, cx))
                && !w.editor_of(&body(&ch[0])).is_some_and(|e| {
                    use gpui::Focusable as _;
                    e.read(cx).editor().focus_handle(cx).is_focused(window)
                })
        })
    });
    // Closed, the history gives the keyboard back to the row it came from.
    keys(cx, "escape");
    wait(&ws, cx, "the history closed", |w, _| w.dialog.is_none());
    wait_until(cx, "the keyboard back on the row", |cx| {
        in_tree(&ws, cx, &ch[1])
    });
}

/// ENT-025: 「移动到…」 and 「归属到」 opened from the row give the keyboard
/// back to it, done or not: ⌘Z then takes back the move, not the last words.
#[gpui::test]
fn a_dialog_opened_from_a_row_gives_the_keyboard_back_to_it(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&ids.manuscript));
    let ch = ids.ch.clone();
    open_page(&ws, cx, &ch[0]);
    keys(cx, "secondary-shift-l");
    walk_to(&ws, cx, &ch[1]);
    let run = |ws: &Entity<Shell>, cx: &mut VisualTestContext, row: &str| {
        keys(cx, "space");
        let rows = card_rows(ws, cx, &ch[1]);
        card_to(ws, cx, rows.iter().position(|r| r == row).unwrap());
        keys(cx, "enter");
        wait(ws, cx, "the dialog", |w, _| w.dialog.is_some());
    };
    for row in ["entry-move-to", "entry-belong-to"] {
        run(&ws, cx, row);
        keys(cx, "escape");
        wait(&ws, cx, "the dialog gone", |w, _| w.dialog.is_none());
        wait_until(cx, "the keyboard back on the row", |cx| {
            in_tree(&ws, cx, &ch[1])
        });
    }
    let parent = |ws: &Entity<Shell>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.book.v3().unwrap().entry(&ch[1]).unwrap().parent.clone()
        })
    };
    let was = parent(&ws, cx);
    run(&ws, cx, "entry-move-to");
    // Past the outermost place, onto the manuscript.
    keys(cx, "down down enter");
    wait(&ws, cx, "the dialog gone", |w, _| w.dialog.is_none());
    wait_until(cx, "the move", |cx| parent(&ws, cx) != was);
    let moved = ch[1].clone();
    wait_until(cx, "the keyboard with the row it moved", |cx| {
        in_tree(&ws, cx, &moved)
    });
    keys(cx, "secondary-z");
    wait_until(cx, "the move taken back", |cx| parent(&ws, cx) == was);

    // ENT-010: the other two are chosen from with the keys as well.
    wait_until(cx, "the keyboard back on the row", |cx| {
        in_tree(&ws, cx, &ch[1])
    });
    let hosts = |ws: &Entity<Shell>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let v = w.book.v3().unwrap();
            let on = v.memberships.iter().filter(|m| m.member == ch[1]);
            on.count()
        })
    };
    let before = hosts(&ws, cx);
    run(&ws, cx, "entry-belong-to");
    keys(cx, "down enter");
    wait_until(cx, "the first of the list turned", |cx| {
        hosts(&ws, cx) != before
    });
    assert!(ws.read_with(cx, |w, _| w.dialog.is_some()), "it stays open");
    keys(cx, "escape");
    wait(&ws, cx, "the dialog gone", |w, _| w.dialog.is_none());
    let template = |ws: &Entity<Shell>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.book.v3().unwrap().entry(&ch[1]).unwrap().template.clone()
        })
    };
    let was = template(&ws, cx);
    run(&ws, cx, "entry-change-template");
    keys(cx, "down enter");
    wait(&ws, cx, "the dialog gone", |w, _| w.dialog.is_none());
    wait_until(cx, "another template", |cx| template(&ws, cx) != was);
}
