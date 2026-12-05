//! r1204 (the author, 2026-12-03): the left column's two switches. As it
//! usually is: 「左栏不展开默认应该有列表和0.1紧凑索引两种样式，现在只有列表。」
//! 「grid模式不能横向平铺」; filled: 「左栏铺满模式list 似乎没什么意义，grid
//! 也是。这两种都保留给普通左栏用。」「board现在是坏的。只显示层级，底下条目
//! 都没有。」 r1205 (the author, 2026-12-05, 「都按推荐。左栏也按推荐。」): as
//! it usually is, the column is the compact index alone, with 0.1's frames
//! and VS Code's guides; the list and the grid went, and with them the
//! switch.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    book::Book,
    pages::RunRow,
    v3::{DisplaySurface, ROOT_LEVEL, card::EntryAction, tab_fill::FillLayout},
    workspace::FillPlace,
};
use dr_view_elements::panel::v3::{Display, LevelDisplay, Row, board_cards, board_scope};
use dr_workspace::{Actor, Workspace};
use gpui::{
    App, Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, Window,
    point, px, size,
};
use serde_json::{Value, json};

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

/// The tiny seed's entries these tests use, by title.
struct Ids {
    manuscript: String,
    act1: String,
    ideas: String,
    /// 第1章, 第2章: both in the first act.
    ch: Vec<String>,
}

fn ids(lib: &Workspace, book: &str) -> Ids {
    let snapshot = Book::load(lib, book).unwrap();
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
        ideas: id("构想"),
        ch: (1..=2).map(|n| id(&format!("第{n}章"))).collect(),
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
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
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

fn sidebar(
    ws: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<dr_shell::v3::sidebar::Sidebar> {
    if !ws.read_with(cx, |w, _| w.left.open) {
        ws.update_in(cx, |w, window, cx| w.toggle_left(window, cx));
    }
    wait(ws, cx, "the left column", |w, _| {
        w.v3_sidebar.is_some() && w.left.shown() >= 1.0
    });
    ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap())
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

/// Waits until the selected Tab is drawn as `display`.
fn shown_as(ws: &Entity<Shell>, cx: &mut VisualTestContext, display: Display) {
    wait_until(cx, "the Tab's display", |cx| {
        tree_of(ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.display) == display)
    });
    for _ in 0..4 {
        pump(cx);
    }
}

fn name(id: &str) -> &'static str {
    Box::leak(format!("g2-tile-name-{id}").into_boxed_str())
}

fn drawn(cx: &mut VisualTestContext, id: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(name(id))
}

/// 2026-12-05, the author (r1205, 已定 1–3): unfilled, the column is the
/// compact index and nothing else, with no switch in the line under the Tab
/// row. A level the entries holding none live in directly is 0.1's sand
/// frame, its name set into the frame's top edge, those entries name tiles
/// inside; a level holding only levels is a row of the tree; a Tab's own
/// entries are not framed. (Until then the line under the Tab row switched
/// between the list, the compact index and the grid, and the compact index
/// drew no frames.)
#[gpui::test]
fn the_unfilled_column_is_the_compact_index_with_frames(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    // Short names: the seed's chapter names come near a tile's widest, and
    // one a tile cannot hold takes a line of its own (2026-12-04; see
    // `a_long_name_in_the_compact_index_takes_a_line_and_wraps`).
    for (n, id) in ids.ch.iter().enumerate() {
        call(
            &lib,
            "entry.update",
            json!({"book": book, "id": id, "title": format!("第{}章", n + 1)}),
        );
    }
    let people = {
        let snapshot = Book::load(&lib, &book).unwrap();
        let v = snapshot.v3().unwrap();
        v.entries
            .iter()
            .find(|e| e.title == "人物")
            .unwrap()
            .id
            .clone()
    };
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": people}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    assert_eq!(
        sb.read_with(cx, |s, cx| s.state(cx)["unfilledLayout"].clone()),
        Value::Null
    );
    assert!(
        cx.debug_bounds("v5-tab-unfilled-layout").is_none(),
        "no switch in the line under the Tab row"
    );
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    wait_until(cx, "the chapters' tiles", |cx| {
        ids.ch.iter().all(|id| drawn(cx, id).is_some())
    });
    for _ in 0..4 {
        pump(cx);
    }
    // 书稿 holds only acts: a row, no frame. 第一幕 holds chapters: framed,
    // its name the legend, the chapters tiles side by side inside.
    let legend =
        |id: &str| -> &'static str { Box::leak(format!("v3-legend-{id}").into_boxed_str()) };
    assert!(drawn(cx, &ids.manuscript).is_none(), "a level is no tile");
    assert!(cx.debug_bounds(legend(&ids.manuscript)).is_none());
    let act = cx
        .debug_bounds(legend(&ids.act1))
        .expect("the act's name in its frame's top edge");
    let (one, two) = (
        drawn(cx, &ids.ch[0]).unwrap(),
        drawn(cx, &ids.ch[1]).unwrap(),
    );
    assert_eq!(one.origin.y, two.origin.y, "the chapters side by side");
    assert!(two.origin.x > one.origin.x);
    assert!(one.origin.y > act.origin.y && one.origin.x > act.origin.x);
    // How the rows are drawn: the act's legend opens its frame, its tiles
    // are inside it, the manuscript's row is in none.
    let (rows, looks) = tree.read_with(cx, |t, _| (t.rows.clone(), t.looks()));
    let at = |pred: &dyn Fn(&Row) -> bool| rows.iter().position(pred).unwrap();
    let manuscript = at(&|r| matches!(r, Row::Entry { id, .. } if *id == ids.manuscript));
    let act1 = at(&|r| matches!(r, Row::Entry { id, .. } if *id == ids.act1));
    let chapters = at(&|r| matches!(r, Row::Tiles { ids: t, .. } if t.contains(&ids.ch[0])));
    assert!(!looks[manuscript].legend && looks[manuscript].frames.is_empty());
    assert!(looks[act1].legend);
    let frame = looks[act1].frames.last().unwrap();
    assert!(frame.level == ids.act1 && frame.top && frame.open);
    assert!(
        looks[chapters]
            .frames
            .iter()
            .any(|f| f.level == ids.act1 && !f.top),
        "the chapters are inside the act's frame: {:?}",
        looks[chapters]
    );
    // Inside a frame no guide but the ones going by on its left.
    assert_eq!(looks[chapters].guides, looks[act1].guides);
    assert!(looks[chapters].left > frame.left, "inside the frame's band");

    // The 构想 Tab: the Tab itself is no frame; the group under it, holding
    // ideas, is.
    sb.update(cx, |s, cx| s.select(&ids.ideas, cx));
    wait_until(cx, "the 构想 Tab's tree", |cx| {
        tree_of(&ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.host.level == ids.ideas))
    });
    shown_as(&ws, cx, Display::Compact);
    let ideas = tree_of(&ws, cx).unwrap();
    let (rows, looks) = ideas.read_with(cx, |t, _| (t.rows.clone(), t.looks()));
    assert!(
        matches!(rows.first(), Some(Row::Entry { depth: 0, .. })) && looks[0].legend,
        "the group under the Tab: a frame, its name the legend: {rows:?}"
    );
    assert!(
        rows[1..]
            .iter()
            .zip(&looks[1..])
            .all(|(r, l)| matches!(r, Row::Tiles { depth: 1, .. }) && !l.frames.is_empty()),
        "its ideas tiles inside its frame: {rows:?}"
    );
    assert!(cx.debug_bounds(legend(&ids.ideas)).is_none());

    // A Tab on 人物: its own entries are tiles with no frame round them; the
    // Tab is their group.
    sb.update(cx, |s, cx| s.select(&people, cx));
    wait_until(cx, "the 人物 Tab's tree", |cx| {
        tree_of(&ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.host.level == people))
    });
    shown_as(&ws, cx, Display::Compact);
    let tab = tree_of(&ws, cx).unwrap();
    let (rows, looks) = tab.read_with(cx, |t, _| (t.rows.clone(), t.looks()));
    assert!(
        !rows.is_empty()
            && rows
                .iter()
                .zip(looks.iter())
                .all(|(r, l)| matches!(r, Row::Tiles { depth: 0, .. }) && l.frames.is_empty()),
        "the Tab's own tiles, no frame round them: {rows:?}"
    );
    assert!(cx.debug_bounds(legend(&people)).is_none());
}

/// 2026-12-05, the author (r1205, 已定 4): VS Code's indent guides. Down
/// from each level a thin line by the rows under it, a dotted one where a
/// row is attached rather than living there. The lines under the Tab's
/// first level always show; a deeper one comes in while the pointer is in
/// its part of the tree, over 0.16s, the whole line at once, and goes when
/// the pointer leaves. (Until then only an attached row had a column of
/// dots, and no line ran down from a level.)
#[gpui::test]
fn guides_run_down_the_tree_and_the_deeper_ones_come_with_the_pointer(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    pump(cx);
    let (rows, looks, stops) = tree.read_with(cx, |t, _| (t.rows.clone(), t.looks(), t.stops()));
    let key = |i: usize| -> String {
        stops
            .iter()
            .find(|s| s.list_row == Some(i) && !s.tile)
            .map(|s| s.key.clone())
            .unwrap_or_default()
    };
    // A chapter attached to a storyline: two levels down in 「全部」 (故事线,
    // the storyline), its own guide dotted, the one by it under 故事线 a
    // thin line that always shows.
    let hung = rows
        .iter()
        .position(|r| matches!(r, Row::Member { depth: 2, .. }))
        .expect("a chapter attached to a storyline");
    let guides = &looks[hung].guides;
    assert_eq!(guides.len(), 2, "{guides:?}");
    assert!(!guides[0].hung && guides[0].always);
    assert!(guides[1].hung && !guides[1].always);
    assert!(guides[0].x < guides[1].x);
    let storyline = key(hung).rsplit_once('/').unwrap().0.to_owned();
    assert_eq!(guides[1].under, storyline);
    // A row living two levels down (an element in a category of 要素, or an
    // act in 书稿): its guides are thin lines.
    let living = rows
        .iter()
        .enumerate()
        .position(|(i, r)| matches!(r, Row::Entry { depth: 1, .. }) && !looks[i].guides.is_empty())
        .expect("a row a level down");
    assert!(looks[living].guides.iter().all(|g| !g.hung));
    // Every row under the storyline shows its guide as one line, at once.
    let under: Vec<usize> = (0..rows.len())
        .filter(|i| looks[*i].guides.iter().any(|g| g.under == storyline))
        .collect();
    assert!(under.len() >= 2, "rows under the storyline: {under:?}");
    let shown = |t: &LevelDisplay, i: usize| -> f32 {
        let g = looks[i]
            .guides
            .iter()
            .find(|g| g.under == storyline)
            .unwrap();
        t.guide_shown(g).0
    };
    let first_level = |t: &LevelDisplay| t.guide_shown(&looks[hung].guides[0]).0;
    let t0 = Instant::now();
    dr_ui::anim::freeze(Some(t0));
    tree.read_with(cx, |t, _| {
        assert_eq!(first_level(t), 1.0, "the first level's line always shows");
        assert!(under.iter().all(|i| shown(t, *i) == 0.0), "deeper: hidden");
    });
    // The pointer over the attached chapter: its part of the tree.
    tree.update(cx, |t, cx| t.set_hover(Some(key(hung)), cx));
    dr_ui::anim::freeze(Some(t0 + Duration::from_millis(80)));
    tree.read_with(cx, |t, _| {
        let mid = shown(t, under[0]);
        assert!(mid > 0.0 && mid < 1.0, "on its way in: {mid}");
        assert!(
            under.iter().all(|i| shown(t, *i) == mid),
            "the whole line at once"
        );
    });
    dr_ui::anim::freeze(Some(t0 + Duration::from_millis(170)));
    tree.read_with(cx, |t, _| {
        assert!(under.iter().all(|i| shown(t, *i) == 1.0), "in, after 0.16s");
    });
    // The pointer leaves the tree: the deeper line goes.
    tree.update(cx, |t, cx| t.set_hover(None, cx));
    dr_ui::anim::freeze(Some(t0 + Duration::from_millis(340)));
    tree.read_with(cx, |t, _| {
        assert!(under.iter().all(|i| shown(t, *i) == 0.0), "gone again");
        assert_eq!(first_level(t), 1.0);
    });
    dr_ui::anim::freeze(None);
    // The attached chapter's dots are drawn down its row.
    let Row::Member { id, host, .. } = &rows[hung] else {
        unreachable!()
    };
    let dots: &'static str = Box::leak(format!("v3-hung-guide-{host}-{id}").into_boxed_str());
    tree.update(cx, |_, cx| cx.notify());
    wait_until(cx, "the attached row drawn", |cx| {
        tree.update(cx, |t, _| t.scroll_state().scroll_to_reveal_item(hung));
        cx.debug_bounds(dots).is_some()
    });
    assert!(cx.debug_bounds(dots).unwrap().size.height > px(20.0));
}

/// 2026-12-04, the author (r1204 C's question 10, 乙): in the compact
/// index a name a tile's widest (172 px) cannot hold takes a whole line and
/// wraps there, uncut; it was cut at 172 px with an ellipsis, as in 0.1.
/// Short names stay side by side. Since 2026-12-05 (r1205, 已定 1) each
/// tile is as wide as its name and then as much of its line as falls to
/// it, as in 0.1: a short name alone on a line spreads across it.
#[gpui::test]
fn a_long_name_in_the_compact_index_takes_a_line_and_wraps(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let snapshot = Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    // The second act's two chapters.
    let act2 = v
        .entries
        .iter()
        .find(|e| e.title.starts_with("第二幕"))
        .expect("the second act")
        .id
        .clone();
    let shorts = v.levels[&act2].children.clone();
    assert_eq!(shorts.len(), 2, "two chapters in the second act");
    // The seed's chapter names are near a tile's widest: short names for
    // three of them, a long one for 第2章 (long enough to wrap in the test
    // platform's stand-in font, whose characters are 0.6 em wide).
    let long =
        "第2章　沿着堤岸慢慢走回去的那个漫长的下午，她在雾里等一条不会再来的船，直到灯塔亮起";
    for (id, title) in [
        (&ids.ch[0], "第1章"),
        (&ids.ch[1], long),
        (&shorts[0], "第3章"),
        (&shorts[1], "第4章"),
    ] {
        call(
            &lib,
            "entry.update",
            json!({"book": book, "id": id, "title": title}),
        );
    }
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    ws.update(cx, |w, cx| {
        w.left.width = 300.0;
        cx.notify();
    });
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    let all = [
        ids.ch[0].clone(),
        ids.ch[1].clone(),
        shorts[0].clone(),
        shorts[1].clone(),
    ];
    wait_until(cx, "the chapters' tiles", |cx| {
        all.iter().all(|id| drawn(cx, id).is_some())
    });
    for _ in 0..4 {
        pump(cx);
    }
    let [one, two, three, four] = all.each_ref().map(|id| drawn(cx, id).unwrap());
    // Short names: side by side, sharing their line.
    assert_eq!(three.origin.y, four.origin.y, "short names side by side");
    assert!(four.origin.x > three.origin.x);
    for name in [three, four] {
        assert!(name.size.width < px(172.0), "a short name's tile: {name:?}");
    }
    // The long one: a line of its own, as wide as the line, wrapping.
    assert!(
        two.origin.y > one.origin.y,
        "not beside 第1章: {one:?} {two:?}"
    );
    assert!(
        two.origin.x <= one.origin.x + px(0.5),
        "from the line's start"
    );
    assert!(
        two.size.width > px(172.0),
        "wider than a tile's widest: {two:?}"
    );
    assert!(
        two.size.height > one.size.height * 1.5,
        "wrapped onto more lines, not cut: {two:?} vs {one:?}"
    );
    // 第1章 alone on its line (the long name after it has its own): the
    // line is all its.
    assert!(
        (one.right() - two.right()).abs() < px(1.0),
        "a short name alone spreads across its line: {one:?} {two:?}"
    );
}

/// The filled column's board on 「全部」 shows every entry, those under a
/// level in that level's column below its card; it showed only the
/// outermost levels.
#[gpui::test]
fn a_filled_board_shows_the_entries_under_each_level(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    ws.update_in(cx, |w, window, cx| {
        w.enter_fill(FillPlace::Left, window, cx)
    });
    wait(&ws, cx, "filled", |w, _| {
        w.is_filled(FillPlace::Left) && w.fill_progress(FillPlace::Left) >= 1.0
    });
    assert_eq!(
        sb.read_with(cx, |s, cx| s.state(cx)["fillLayout"].clone()),
        json!(FillLayout::Board),
        "「全部」 fills as its board"
    );
    wait_until(cx, "the chapters' cards", |cx| {
        ids.ch.iter().all(|id| drawn(cx, id).is_some())
    });
    let act = drawn(cx, &ids.act1).expect("the act's card");
    let manuscript = drawn(cx, &ids.manuscript).expect("the manuscript's card");
    let (one, two) = (
        drawn(cx, &ids.ch[0]).unwrap(),
        drawn(cx, &ids.ch[1]).unwrap(),
    );
    // The act's column: its card on top, its chapters beneath.
    assert_eq!(one.origin.x, act.origin.x);
    assert_eq!(two.origin.x, act.origin.x);
    assert!(act.origin.y < one.origin.y && one.origin.y < two.origin.y);
    // A level under another starts a column of its own.
    assert!(act.origin.x > manuscript.origin.x);
}

/// A card moved on 「全部」's board stays where it was put. Its places went
/// to an empty scope, which the book refuses, so the move was lost.
#[gpui::test]
fn a_card_moved_on_the_outermost_board_stays_where_it_was_put(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    ws.update_in(cx, |w, window, cx| {
        w.enter_fill(FillPlace::Left, window, cx)
    });
    wait(&ws, cx, "filled", |w, _| {
        w.is_filled(FillPlace::Left) && w.fill_progress(FillPlace::Left) >= 1.0
    });
    let card = ids.manuscript.clone();
    let first = board_cards(
        &Book::load(&lib, &book).unwrap(),
        ROOT_LEVEL,
        DisplaySurface::Sidebar,
    )
    .into_iter()
    .find(|(id, _)| id == &card)
    .unwrap()
    .1;
    wait_until(cx, "the manuscript's card", |cx| drawn(cx, &card).is_some());
    let from = drawn(cx, &card).unwrap().center();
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
    // 「全部」's board keeps its places under `root`.
    let scope = "root";
    let deadline = Instant::now() + Duration::from_secs(10);
    let at = loop {
        pump(cx);
        let stored = Book::load(&lib, &book)
            .unwrap()
            .v3()
            .unwrap()
            .layout_position(scope, "board", &card);
        if let Some(at) = stored {
            break at;
        }
        assert!(Instant::now() < deadline, "the move was never stored");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(
        (at.0 - first.0 - 40.0).abs() < 1.0 && (at.1 - first.1 - 24.0).abs() < 1.0,
        "where it was put: {at:?} from {first:?}"
    );
    wait_until(cx, "the card where it was put", |cx| {
        drawn(cx, &card).is_some_and(|b| (b.center().x - to.x).abs() < px(1.0))
    });
}

/// A Tab's board holds every entry living in the Tab once, and what hangs
/// on a level from outside the Tab; an entry page's blocks are as they
/// were.
#[test]
fn a_tab_board_holds_everything_in_the_tab_once() {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let snapshot = Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    let mut living = Vec::new();
    let mut todo = v.roots.clone();
    while let Some(id) = todo.pop() {
        if let Some(level) = v.levels.get(&id) {
            todo.extend(level.children.iter().cloned());
        }
        living.push(id);
    }
    let cards = board_cards(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let mut shown: Vec<_> = cards.iter().map(|(id, _)| id.clone()).collect();
    shown.sort();
    let before = shown.len();
    shown.dedup();
    assert_eq!(before, shown.len(), "each once");
    living.sort();
    assert_eq!(shown, living);

    // A chapter hung on 「构想」 (living in the manuscript): on 「构想」's
    // board after the ideas, on 「全部」's only where it lives.
    let chapter = ids.ch[0].clone();
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": ids.ideas, "overrides": {"accept": true}}),
    );
    call(
        &lib,
        "membership.add",
        json!({"book": book, "host": ids.ideas, "member": chapter}),
    );
    let snapshot = Book::load(&lib, &book).unwrap();
    let ideas = board_cards(&snapshot, &ids.ideas, DisplaySurface::Sidebar);
    assert_eq!(ideas.iter().filter(|(id, _)| id == &chapter).count(), 1);
    let all = board_cards(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let act = all.iter().find(|(id, _)| id == &ids.act1).unwrap().1;
    let at = all.iter().find(|(id, _)| id == &chapter).unwrap().1;
    assert_eq!(at.0, act.0, "under its act, where it lives");
    assert_eq!(all.iter().filter(|(id, _)| id == &chapter).count(), 1);
    assert_eq!(board_scope(ROOT_LEVEL, DisplaySurface::Sidebar), "root");
    assert_eq!(board_scope(ROOT_LEVEL, DisplaySurface::BookTab), "book");
    assert_eq!(board_scope(&ids.ideas, DisplaySurface::Page), ids.ideas);
}

/// 2026-12-04, the author (r1204 C's question 3, 丙): a level nothing lives
/// under is not a column of its own card alone but a card in its parent's
/// column, where the tree has it. 《傲慢与偏见》's 书稿 Tab, every chapter
/// a level holding nothing, was a row of 61 one-card columns; it is a
/// column for each of its three volumes. A level that holds entries keeps
/// its column, its card on top. A card moved keeps its place as a level
/// fills or empties; the others go where the board puts them.
#[test]
fn a_level_holding_nothing_is_a_card_in_its_parents_column() {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (one, two) = (ids.ch[0].clone(), ids.ch[1].clone());
    for id in [&one, &two] {
        call(
            &lib,
            "entry.set_level",
            json!({"book": book, "id": id, "level": true}),
        );
    }
    let at = |cards: &[(String, (f64, f64))], id: &str| {
        cards
            .iter()
            .find(|(card, _)| card == id)
            .unwrap_or_else(|| panic!("no card {id}"))
            .1
    };
    let snapshot = Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    assert!(v.levels[&one].children.is_empty() && v.levels[&two].children.is_empty());

    // The act's own Tab: its chapters, levels holding nothing, in one
    // column in the tree's order.
    let act = board_cards(&snapshot, &ids.act1, DisplaySurface::Sidebar);
    let order: Vec<&String> = act.iter().map(|(id, _)| id).collect();
    assert_eq!(
        order,
        v.levels[&ids.act1].children.iter().collect::<Vec<_>>()
    );
    for (row, (id, place)) in act.iter().enumerate() {
        assert_eq!(*place, (0.0, row as f64 * 76.0), "{id}: one column");
    }

    // 「全部」: in the act's column, under the act's card, in order.
    let all = board_cards(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let (a, c1, c2) = (at(&all, &ids.act1), at(&all, &one), at(&all, &two));
    assert_eq!((c1.0, c2.0), (a.0, a.0), "no column of their own");
    assert!(a.1 < c1.1 && c1.1 < c2.1, "{a:?} {c1:?} {c2:?}");
    // Every level nothing lives or hangs under stands in its parent's column
    // (the Tab's own, first, for one right in the Tab).
    for (id, place) in &all {
        let Some(level) = v.levels.get(id) else {
            continue;
        };
        if !level.children.is_empty() || !level.members.is_empty() {
            continue;
        }
        let column = if v.roots.contains(id) {
            0.0
        } else {
            let parent = v.entry(id).unwrap().parent.clone().unwrap();
            at(&all, &parent).0
        };
        assert_eq!(place.0, column, "{id}: in its parent's column");
    }

    // 第2章 was moved on 「全部」's board; then something comes to live
    // under 第1章, which takes a column of its own again, its card on top.
    call(
        &lib,
        "layout.put",
        json!({"book": book, "scope": "root", "mode": "board",
               "positions": {&two: [900.0, 700.0]}}),
    );
    let under = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": one, "template": "tpl-group", "title": "合成层下条目"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let snapshot = Book::load(&lib, &book).unwrap();
    let all = board_cards(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let (a, c1, inside) = (at(&all, &ids.act1), at(&all, &one), at(&all, &under));
    assert!(c1.0 > a.0, "a column of its own: {c1:?} {a:?}");
    assert_eq!(inside.0, c1.0, "what lives under it, in its column");
    assert!(c1.1 < inside.1);
    // The moved card keeps the place it was put; its default follows.
    let v = snapshot.v3().unwrap();
    assert_eq!(
        v.layout_position("root", "board", &two),
        Some((900.0, 700.0))
    );
    assert_eq!(
        at(&all, &two).0,
        a.0,
        "unmoved, it would stand in the act's column"
    );

    // Emptied again, 第1章 is back in the act's column.
    call(
        &lib,
        "entry.move",
        json!({"book": book, "id": under, "parent": ids.act1}),
    );
    let snapshot = Book::load(&lib, &book).unwrap();
    let all = board_cards(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    assert_eq!(at(&all, &one).0, at(&all, &ids.act1).0);
}

/// r1204: 「傲慢与偏见这种书左栏列表滚动感觉卡卡的」. Each level row's 「＋」
/// asks whether an entry can be made there, and asking reads the whole book
/// over; the list draws its rows on every frame it scrolls. A row asks once
/// for each book it is drawn with; a changed book asks again.
#[gpui::test]
fn a_level_rows_plus_asks_once_for_each_book(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    // Count the asks: answered as the menu answers where it can make one,
    // with a 「＋」 that runs.
    let asks = Rc::new(Cell::new(0usize));
    let counted = asks.clone();
    cx.update(|_, cx| {
        dr_shell::v3::add_entry_action(cx, EntryAction::New, move |_, _, _| {
            counted.set(counted.get() + 1);
            Some(Rc::new(|_: &mut Window, _: &mut App| {}) as RunRow)
        });
    });
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    for _ in 0..4 {
        pump(cx);
    }
    let first = asks.get();
    assert!(first > 0, "the level rows have their 「＋」");
    assert_eq!(tree.read_with(cx, |t, _| t.quick_add_asks()), first);
    for _ in 0..12 {
        tree.update(cx, |_, cx| cx.notify());
        pump(cx);
    }
    assert_eq!(asks.get(), first, "redrawing the same book asks nothing");

    // Another book (a renamed act): the rows ask again, once.
    let revision = |w: &Shell| w.book.v3().map(|v| v.revision.clone());
    let before = ws.read_with(cx, |w, _| revision(w));
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": ids.act1, "title": "第一幕（改）"}),
    );
    wait(&ws, cx, "the renamed act", |w, _| revision(w) != before);
    for _ in 0..4 {
        pump(cx);
    }
    let second = asks.get();
    assert!(second > first, "the new book is asked");
    for _ in 0..12 {
        tree.update(cx, |_, cx| cx.notify());
        pump(cx);
    }
    assert_eq!(asks.get(), second);
}
