//! r1204 (the author, 2026-12-03): the left column's two switches. As it
//! usually is: 「左栏不展开默认应该有列表和0.1紧凑索引两种样式，现在只有列表。」
//! 「grid模式不能横向平铺」; filled: 「左栏铺满模式list 似乎没什么意义，grid
//! 也是。这两种都保留给普通左栏用。」「board现在是坏的。只显示层级，底下条目
//! 都没有。」 r1205 (the author, 2026-12-05, 「都按推荐。左栏也按推荐。」): as
//! it usually is, the column is the compact index alone, with 0.1's frames
//! and VS Code's guides; the list and the grid went, and with them the
//! switch. 2026-12-06 作者定: 「恢复左栏的列表和紧凑索引两个布局。列表就类似
//! vs code 那种。紧凑索引布局改为「紧凑」两个字。」 The switch is back with
//! 「列表 | 紧凑」; an attached entry is marked under its name, with no dots
//! and no dotted guide; a hung level is one tile or row, not opened there.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_editor::decor::AgentMarks;
use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    book::Book,
    pages::RunRow,
    v3::{
        DisplaySurface, ROOT_LEVEL,
        card::EntryAction,
        tab_fill::{FillLayout, UnfilledLayout},
    },
    workspace::FillPlace,
};
use dr_view_elements::{
    data::v3::{Drop, DropSlot},
    panel::v3::{
        BoardCard, BoardSection, BoardSpot, CARD_CAP, CARD_GAP, CARD_LEAST, Display, LevelDisplay,
        Row, SECTION_INDENT, board_columns, board_drop, board_ids, board_sections, masonry,
    },
};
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

/// 2026-12-05, the author (r1205, 已定 1–3), and 2026-12-06 作者定: unfilled,
/// a Tab with nothing chosen opens on the compact index (「紧凑」), with the
/// switch 「列表 | 紧凑」 in the line under the Tab row (2026-12-05 to 12-06
/// it had no switch). A level the entries holding none live in directly is
/// 0.1's sand
/// frame, its name set into the frame's top edge, those entries name tiles
/// inside; a level holding only levels is a row of the tree; a Tab's own
/// entries are not framed. (Until then the line under the Tab row switched
/// between the list, the compact index and the grid, and the compact index
/// drew no frames.)
#[gpui::test]
fn the_unfilled_column_opens_on_the_compact_index_with_frames(cx: &mut TestAppContext) {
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
        json!("compact")
    );
    assert!(
        cx.debug_bounds("v5-tab-unfilled-layout").is_some(),
        "the switch in the line under the Tab row"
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
        drawn_row(
            cx,
            &format!("{}/{}/{}", ids.manuscript, ids.act1, ids.ch[0]),
        ),
        drawn_row(
            cx,
            &format!("{}/{}/{}", ids.manuscript, ids.act1, ids.ch[1]),
        ),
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

/// The column on 「全部」 with every level open: the first act a frame, its
/// chapters (short names) tiles inside it.
fn compact_all<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
    ids: &Ids,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    for (n, id) in ids.ch.iter().enumerate() {
        call(
            lib,
            "entry.update",
            json!({"book": book, "id": id, "title": format!("第{}章", n + 1)}),
        );
    }
    let (ws, cx) = open(cx, lib, book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    wait_until(cx, "the chapters' tiles", |cx| {
        ids.ch.iter().all(|id| drawn(cx, id).is_some())
    });
    (ws, cx)
}

/// What the Markdown folder brings into entry `id`'s first prose module
/// (`Actor::Mirror`): the column marks the entry 「M」 until the author has
/// looked.
fn changed_outside(lib: &Workspace, book: &str, id: &str) {
    let template = Book::load(lib, book)
        .unwrap()
        .v3()
        .unwrap()
        .entry(id)
        .unwrap()
        .template
        .clone()
        .unwrap();
    let templates = call(lib, "entry_template.list", json!({"book": book}));
    let module = templates
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == template.as_str())
        .and_then(|t| {
            t["modules"]
                .as_array()?
                .iter()
                .find(|m| m["kind"] == "prose")
        })
        .unwrap_or_else(|| panic!("no prose module on {template}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    lib.call(
        &Actor::Mirror,
        "module.set_prose",
        json!({"book": book, "owner": id, "module": module,
            "paragraphs": [{"text": "外面的编辑器改过这一段。"}]}),
    )
    .unwrap();
}

/// An entry's 「M」, wherever the column draws it.
fn m_of(id: &str) -> &'static str {
    leak(format!("g2-unread-M-{id}"))
}

/// 2026-12-05, the author (r1205 L2, 等作者的事 1: 「都按推荐」, 乙): a tile
/// carries the column's 「A」 or 「M」 after its name, drawn and meant as on
/// a row (the Agent or the Markdown folder changed the entry and the author
/// has not looked yet); its words it does not. The mark takes no room from
/// the name: a name the widest tile holds only without it takes a line.
#[gpui::test]
fn a_tile_carries_the_rows_change_mark_after_its_name(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = compact_all(cx, &lib, &book, &ids);
    let _ledger = cx.update(|_, cx| AgentMarks::of(&lib, cx));
    for _ in 0..4 {
        pump(cx);
    }
    assert!(cx.debug_bounds(m_of(&ids.ch[0])).is_none());

    changed_outside(&lib, &book, &ids.ch[0]);
    wait_until(cx, "the chapter's 「M」", |cx| {
        cx.debug_bounds(m_of(&ids.ch[0])).is_some()
    });
    for _ in 0..4 {
        pump(cx);
    }
    let name = drawn(cx, &ids.ch[0]).unwrap();
    let mark = cx.debug_bounds(m_of(&ids.ch[0])).unwrap();
    assert!(
        mark.origin.x >= name.right(),
        "after the name: {name:?} {mark:?}"
    );
    assert!(
        mark.top() < name.bottom() && mark.bottom() > name.top(),
        "on the name's line: {name:?} {mark:?}"
    );
    // The chapter beside it is a tile of its own, after the mark, unmarked.
    let next = drawn(cx, &ids.ch[1]).unwrap();
    if next.origin.y == name.origin.y {
        assert!(next.origin.x > mark.right(), "{mark:?} {next:?}");
    }
    assert!(cx.debug_bounds(m_of(&ids.ch[1])).is_none());

    // A name of `n` CJK ems: a tile's widest (172, its 36 of insets, mark
    // square and gap) holds it alone, not with the mark's 22 beside it.
    let body = cx.update(|window, cx| dr_ui::Theme::of(window, cx).scale.body);
    let n = (136.0 / body).floor();
    assert!(n * body > 114.0, "no such name at {body}px");
    let long: String = "第二章的名字刚好放满一格"
        .chars()
        .take(n as usize)
        .collect();
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": ids.ch[1], "title": long}),
    );
    wait(&ws, cx, "the new name", |w, _| {
        w.book
            .v3()
            .and_then(|v| v.entry(&ids.ch[1]))
            .is_some_and(|e| e.title == long)
    });
    for _ in 0..4 {
        pump(cx);
    }
    let whole = |name: Bounds<Pixels>| f32::from(name.size.width) + 0.5 >= n * body;
    assert!(
        whole(drawn(cx, &ids.ch[1]).unwrap()),
        "uncut before the mark"
    );
    changed_outside(&lib, &book, &ids.ch[1]);
    wait_until(cx, "the second chapter's 「M」", |cx| {
        cx.debug_bounds(m_of(&ids.ch[1])).is_some()
    });
    for _ in 0..4 {
        pump(cx);
    }
    let name = drawn(cx, &ids.ch[1]).unwrap();
    let mark = cx.debug_bounds(m_of(&ids.ch[1])).unwrap();
    assert!(
        whole(name),
        "the name is not cut for the mark: {name:?} at {body}px"
    );
    assert!(
        mark.origin.x >= name.right(),
        "after the name: {name:?} {mark:?}"
    );
    let rows = tree_of(&ws, cx)
        .unwrap()
        .read_with(cx, |t, _| t.rows.clone());
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Tiles { ids: line, .. } if *line == vec![ids.ch[1].clone()])),
        "a line of its own: {rows:?}"
    );
}

/// 2026-12-05, the author (r1205 L2, 等作者的事 1: 乙): a frame's name, set
/// into its top edge, carries the level's 「A」 or 「M」 after it as the
/// level's row did; the tiles inside carry their own.
#[gpui::test]
fn a_frames_name_carries_the_rows_change_mark_after_it(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (_ws, cx) = compact_all(cx, &lib, &book, &ids);
    let _ledger = cx.update(|_, cx| AgentMarks::of(&lib, cx));
    let legend = leak(format!("v3-legend-name-{}", ids.act1));
    assert!(cx.debug_bounds(legend).is_some(), "the act is a frame");
    assert!(cx.debug_bounds(m_of(&ids.act1)).is_none());

    changed_outside(&lib, &book, &ids.act1);
    wait_until(cx, "the act's 「M」", |cx| {
        cx.debug_bounds(m_of(&ids.act1)).is_some()
    });
    for _ in 0..4 {
        pump(cx);
    }
    let name = cx.debug_bounds(legend).unwrap();
    let mark = cx.debug_bounds(m_of(&ids.act1)).unwrap();
    assert!(
        mark.origin.x >= name.right(),
        "after the name: {name:?} {mark:?}"
    );
    assert!(
        mark.top() < name.bottom() && mark.bottom() > name.top(),
        "on the name's line: {name:?} {mark:?}"
    );
    // Only the act changed: its chapters' tiles carry nothing.
    for id in &ids.ch {
        assert!(cx.debug_bounds(m_of(id)).is_none());
    }
}

/// 2026-12-05, the author (r1205, 已定 4): VS Code's indent guides. Down
/// from each level a thin line by the rows under it, the same thin line
/// where a row is attached rather than living there (2026-12-06 作者定: no
/// dotted guide; the mark under the name says it). The lines under the
/// Tab's first level always show; a deeper one comes in while the pointer
/// is in its part of the tree, over 0.16s, the whole line at once, and goes
/// when the pointer leaves. Here in the list (「列表」).
#[gpui::test]
fn guides_run_down_the_tree_and_the_deeper_ones_come_with_the_pointer(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    sb.update(cx, |s, cx| {
        s.choose_unfilled_layout(UnfilledLayout::List, cx)
    });
    shown_as(&ws, cx, Display::List);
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
    // the storyline), its own guide the storyline's thin line, the one by
    // it under 故事线 a thin line that always shows.
    let hung = rows
        .iter()
        .position(|r| matches!(r, Row::Member { depth: 2, .. }))
        .expect("a chapter attached to a storyline");
    let guides = &looks[hung].guides;
    assert_eq!(guides.len(), 2, "{guides:?}");
    assert!(guides[0].always);
    assert!(!guides[1].always);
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
    // Its guides are drawn as the attached row's are: no frames in the list.
    assert!(looks[living].frames.is_empty() && looks[hung].frames.is_empty());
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
    // The attached chapter carries the mark under its name; no dots.
    let Row::Member { id, .. } = &rows[hung] else {
        unreachable!()
    };
    let level = tree.read_with(cx, |t, _| t.host.level.clone());
    let mark: &'static str =
        Box::leak(format!("g2-entry-{level}-row-{hung}-{id}-hung").into_boxed_str());
    tree.update(cx, |_, cx| cx.notify());
    wait_until(cx, "the attached row drawn", |cx| {
        tree.update(cx, |t, _| t.scroll_state().scroll_to_reveal_item(hung));
        cx.debug_bounds(mark).is_some()
    });
    assert!(cx.debug_bounds(mark).unwrap().size.height < px(6.0));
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

/// An entry of the tiny seed, by the start of its title.
fn titled(lib: &Workspace, book: &str, title: &str) -> String {
    Book::load(lib, book)
        .unwrap()
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.title.starts_with(title))
        .unwrap_or_else(|| panic!("no entry {title}"))
        .id
        .clone()
}

fn leak(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

/// A board card's slip, a section, a section's head, as drawn.
fn card(cx: &mut VisualTestContext, id: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(leak(format!("v3-board-card-{id}")))
}
fn section(cx: &mut VisualTestContext, level: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(leak(format!("v3-board-section-{level}")))
}
fn head(cx: &mut VisualTestContext, level: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(leak(format!("v3-board-head-{level}")))
}

/// 「全部」 filled, as its board, its cards laid out at the width they
/// are drawn at.
fn filled_board<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
    some: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (ws, cx) = open(cx, lib, book);
    // Tall enough for every section of the tiny seed's 「全部」 including
    // headed level cards (r1209), so every card a drag reaches for is inside
    // the window.
    cx.simulate_resize(size(px(1280.0), px(2600.0)));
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
    let some = some.to_owned();
    let level = Book::load(lib, book)
        .unwrap()
        .v3()
        .unwrap()
        .entry(&some)
        .unwrap()
        .parent
        .clone()
        .unwrap();
    wait_until(cx, "the board laid out at its width", |cx| {
        let (Some(at), Some(within)) = (card(cx, &some), section(cx, &level)) else {
            return false;
        };
        let (_, width) = board_columns(f32::from(within.size.width));
        (f32::from(at.size.width) - width).abs() < 0.5
    });
    (ws, cx)
}

/// Picks the card at `from` up and lets it go at `to`, `modifiers` held
/// all the way, as the hand would.
fn drag_card(
    cx: &mut VisualTestContext,
    from: gpui::Point<Pixels>,
    to: gpui::Point<Pixels>,
    modifiers: Modifiers,
) {
    cx.simulate_mouse_move(from, None, modifiers);
    cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(from + point(px(8.0), px(0.0)), MouseButton::Left, modifiers);
    pump(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
    pump(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
    pump(cx);
}

/// Waits until the library's book is as `done` says.
fn wait_book(
    cx: &mut VisualTestContext,
    lib: &Workspace,
    book: &str,
    what: &str,
    done: impl Fn(&Book) -> bool,
) {
    wait_until(cx, what, |_| done(&Book::load(lib, book).unwrap()));
}

fn hangs(lib: &Workspace, book: &str, host: &str, id: &str) -> bool {
    Book::load(lib, book)
        .unwrap()
        .v3()
        .unwrap()
        .memberships
        .iter()
        .any(|m| m.host == host && m.member == id)
}

/// Takes `id` off `host` when it hangs there.
fn unhang(lib: &Workspace, book: &str, host: &str, id: &str) {
    if hangs(lib, book, host, id) {
        call(
            lib,
            "membership.remove",
            json!({"book": book, "host": host, "member": id}),
        );
    }
    assert!(!hangs(lib, book, host, id));
}

/// 2026-12-05, the author (the left-column prototype's question 6, 甲):
/// the filled board is a section for each level, top to bottom, its head
/// the level's mark, its name and its 「下面」; a level further down is a
/// section nested in its parent's, drawn further in; a section's cards fill
/// its width, as many columns as hold a card at least 216 px wide. It was a
/// column for each level side by side, the level's card on top of it.
#[gpui::test]
fn a_filled_board_is_a_section_for_each_level_top_to_bottom(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let act2 = titled(&lib, &book, "第二幕");
    let (_ws, cx) = filled_board(cx, &lib, &book, &ids.ch[0]);
    let manuscript = section(cx, &ids.manuscript).expect("the manuscript's section");
    let act = section(cx, &ids.act1).expect("the first act's section");
    let act_two = section(cx, &act2).expect("the second act's section");
    let ideas = section(cx, &ids.ideas).expect("the ideas' section");
    // Top to bottom, in the tree's order; an act nested in the manuscript.
    assert!(manuscript.top() < act.top(), "{manuscript:?} {act:?}");
    assert!(act.bottom() <= act_two.top() && act_two.bottom() <= ideas.top());
    assert_eq!(act.left() - manuscript.left(), px(SECTION_INDENT));
    assert_eq!(act_two.left(), act.left());
    assert_eq!(ideas.left(), manuscript.left());
    assert!(act.right() <= manuscript.right() + px(0.5));
    // A level something lives under is its section's head, with its
    // 「下面」, and not a card.
    let act_head = head(cx, &ids.act1).expect("the act's head");
    assert!(
        cx.debug_bounds(leak(format!("v3-board-head-below-{}", ids.act1)))
            .is_some(),
        "its 「下面」"
    );
    assert!(card(cx, &ids.act1).is_none(), "a head, not a card");
    // Its chapters fill its width: cards at least 216 wide side by side,
    // in the tree's order, under its head.
    let (one, two) = (card(cx, &ids.ch[0]).unwrap(), card(cx, &ids.ch[1]).unwrap());
    let (columns, width) = board_columns(f32::from(act.size.width));
    assert!(columns >= 2, "{columns} columns in {act:?}");
    assert!(width >= CARD_LEAST);
    assert!((f32::from(one.size.width) - width).abs() < 0.5);
    assert_eq!(one.top(), two.top(), "one line");
    assert!(act_head.bottom() <= one.top());
    assert!((f32::from(two.left() - one.right()) - CARD_GAP).abs() < 0.5);
    assert!((one.left() - act.left()).abs() < px(0.5));
    assert!(two.right() <= act.right() + px(0.5) && one.bottom() <= act.bottom());
    // A card is its title line and its entry's own blocks, 280 at most
    // (`board_cards.rs` has what goes in it).
    assert!(one.size.height <= px(CARD_CAP + 0.5), "{one:?}");
}

/// 2026-12-05, the author (the left-column prototype's question 7, 甲):
/// dragging a card on the board changes the tree's one order, by the left
/// tree's own commands. In its own section it changes the order (the left
/// column follows); let go in another section it moves house into that
/// level; with ⌥ held it is hung there and lives where it lived, its card
/// still only where it lives. The board kept a card's place where it was
/// put down (`layout:<book>`, `root/board`) and left the tree as it was;
/// it keeps no places now.
#[gpui::test]
fn dragging_a_card_on_the_board_changes_the_trees_one_order(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (act2, three, four, lighthouse) = (
        titled(&lib, &book, "第二幕"),
        titled(&lib, &book, "第3章"),
        titled(&lib, &book, "第4章"),
        titled(&lib, &book, "灯塔"),
    );
    let (one, two) = (ids.ch[0].clone(), ids.ch[1].clone());
    // The seed hangs 第4章 on 灯塔: off it first, so ⌥ hangs it again.
    unhang(&lib, &book, &lighthouse, &four);
    let (_ws, cx) = filled_board(cx, &lib, &book, &one);
    let children = |b: &Book, level: &str| b.v3().unwrap().levels[level].children.clone();
    assert_eq!(
        children(&Book::load(&lib, &book).unwrap(), &ids.act1)[..2],
        [one.clone(), two.clone()]
    );

    // 第2章 let go on the left of 第1章, low on it: before it, in the act and
    // so in the tree. Cards stand side by side.
    let (at_one, at_two) = (card(cx, &one).unwrap(), card(cx, &two).unwrap());
    drag_card(
        cx,
        at_two.center(),
        point(at_one.left() + px(4.0), at_one.bottom() - px(2.0)),
        Modifiers::none(),
    );
    wait_book(cx, &lib, &book, "第2章 before 第1章", |b| {
        children(b, &ids.act1)[..2] == [two.clone(), one.clone()]
    });
    wait_until(
        cx,
        "the board in the tree's new order",
        |cx| matches!((card(cx, &two), card(cx, &one)), (Some(a), Some(b)) if a.left() < b.left()),
    );

    // 第3章, in the second act, let go in the room right of 第1章: it moves
    // house into the first act, after 第1章.
    let (at_one, at_three) = (card(cx, &one).unwrap(), card(cx, &three).unwrap());
    drag_card(
        cx,
        at_three.center(),
        point(at_one.right() + px(3.0), at_one.top() + px(2.0)),
        Modifiers::none(),
    );
    wait_book(cx, &lib, &book, "第3章 in the first act", |b| {
        children(b, &ids.act1)[..3] == [two.clone(), one.clone(), three.clone()]
    });
    assert!(!children(&Book::load(&lib, &book).unwrap(), &act2).contains(&three));

    // The first card let go in the room right of the second: between the
    // second and the third.
    wait_until(
        cx,
        "第3章 beside 第1章",
        |cx| matches!((card(cx, &one), card(cx, &three)), (Some(a), Some(b)) if a.right() < b.left()),
    );
    let (at_one, at_two) = (card(cx, &one).unwrap(), card(cx, &two).unwrap());
    drag_card(
        cx,
        at_two.center(),
        point(at_one.right() + px(3.0), at_one.top() + px(12.0)),
        Modifiers::none(),
    );
    wait_book(
        cx,
        &lib,
        &book,
        "第2章 between 第1章 and 第3章",
        |b| children(b, &ids.act1)[..3] == [one.clone(), two.clone(), three.clone()],
    );

    // 第4章 let go on 灯塔's card with ⌥ held: hung on the storyline, it
    // lives in the second act still, and its card is there alone.
    wait_until(cx, "灯塔's card", |cx| card(cx, &lighthouse).is_some());
    let (at_four, at_line) = (card(cx, &four).unwrap(), card(cx, &lighthouse).unwrap());
    drag_card(cx, at_four.center(), at_line.center(), Modifiers::alt());
    wait_until(cx, "第4章 hung on 灯塔", |_| {
        hangs(&lib, &book, &lighthouse, &four)
    });
    let after = Book::load(&lib, &book).unwrap();
    let v = after.v3().unwrap();
    assert_eq!(
        v.entry(&four).unwrap().parent.as_deref(),
        Some(act2.as_str())
    );
    assert!(children(&after, &act2).contains(&four));
    let shown = board_ids(&after, ROOT_LEVEL, DisplaySurface::Sidebar);
    assert_eq!(shown.iter().filter(|id| **id == four).count(), 1);

    // Nothing kept as a place on the board.
    let places = lib.layout_positions(&book).unwrap();
    for (key, at) in &places {
        if key.ends_with("/board") {
            for id in [&one, &two, &three, &four] {
                assert!(!at.contains_key(id.as_str()), "{key} keeps {id}");
            }
        }
    }
}

/// A Tab's board shows every entry living in the Tab once: a level under
/// it as its section's head, everything else as a card in the section of
/// the level it lives under. What hangs on a level from outside the Tab
/// is a card after what lives there; an entry living in the Tab shows only
/// where it lives. An entry page's 「下面的条目」 is laid out as its Tab
/// is, without what hangs on it, which its 「挂在这里的条目」 shows.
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
    let sections = board_sections(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let mut shown: Vec<String> = sections
        .iter()
        .flat_map(|s| s.cards.iter().map(|c| c.id.clone()))
        .chain(sections.iter().map(|s| s.level.clone()))
        .filter(|id| id != ROOT_LEVEL)
        .collect();
    shown.sort();
    let before = shown.len();
    shown.dedup();
    assert_eq!(before, shown.len(), "each once");
    living.sort();
    assert_eq!(shown, living);
    // Every card in the section of the level it lives under; the outermost
    // levels' sections not drawn in, the ones under them one step further.
    for s in &sections {
        for c in &s.cards {
            let parent = v.entry(&c.id).unwrap().parent.clone();
            assert_eq!(parent.as_deref().unwrap_or(ROOT_LEVEL), s.level);
        }
        let depth = match v.entry(&s.level).and_then(|e| e.parent.clone()) {
            None => 0,
            Some(_) => 1,
        };
        assert_eq!(s.depth, depth, "{}", s.level);
    }
    let act = sections.iter().find(|s| s.level == ids.act1).unwrap();
    assert!(act.headed);
    assert_eq!(
        act.cards.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
        v.levels[&ids.act1].children
    );

    // A chapter hung on 「构想」 (living in the manuscript): on 「构想」's
    // board after what lives there, on 「全部」's only where it lives.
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
    let ideas = board_sections(&snapshot, &ids.ideas, DisplaySurface::Sidebar);
    assert_eq!(ideas[0].level, ids.ideas);
    assert!(!ideas[0].headed, "the Tab's own section has no head");
    assert_eq!(
        ideas[0]
            .cards
            .last()
            .map(|c| (c.id.clone(), c.hung.clone())),
        Some((chapter.clone(), Some(ids.ideas.clone())))
    );
    let all = board_ids(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    assert_eq!(all.iter().filter(|id| **id == chapter).count(), 1);
    let all = board_sections(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let act = all.iter().find(|s| s.level == ids.act1).unwrap();
    assert!(
        act.cards
            .iter()
            .any(|c| c.id == chapter && c.hung.is_none())
    );

    // The entry page: 「下面的条目」 is the Tab's board without the hung
    // chapter; 「挂在这里的条目」 is one section of it.
    let page = board_sections(&snapshot, &ids.ideas, DisplaySurface::Page);
    let tab: Vec<_> = ideas
        .iter()
        .cloned()
        .map(|mut s| {
            s.cards.retain(|c| c.hung.is_none());
            s
        })
        .filter(|s| s.headed || !s.cards.is_empty())
        .collect();
    assert_eq!(page, tab);
    let members = board_sections(&snapshot, &ids.ideas, DisplaySurface::Members);
    assert_eq!(members.len(), 1);
    assert_eq!(
        members[0].cards,
        vec![BoardCard {
            id: chapter.clone(),
            hung: Some(ids.ideas.clone())
        }]
    );
}

/// 2026-12-04, the author (r1204 C's question 3, 丙), kept by the sections
/// of 2026-12-05: a level nothing lives under is not a section of its head
/// alone but a card in its parent's section, where the tree has it. A
/// level that holds entries keeps its section. The places cards were once
/// put down at are read no more.
#[test]
fn a_level_holding_nothing_is_a_card_in_its_parents_section() {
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
    // A place stored for 第2章 the way the board kept them.
    call(
        &lib,
        "layout.put",
        json!({"book": book, "scope": "root", "mode": "board",
               "positions": {&two: [900.0, 700.0]}}),
    );
    let snapshot = Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    assert!(v.levels[&one].children.is_empty() && v.levels[&two].children.is_empty());
    let cards = |sections: &[BoardSection], level: &str| -> Vec<String> {
        sections
            .iter()
            .find(|s| s.level == level)
            .unwrap_or_else(|| panic!("no section {level}"))
            .cards
            .iter()
            .map(|c| c.id.clone())
            .collect()
    };

    // The act's own Tab: one section, its chapters in the tree's order.
    let act = board_sections(&snapshot, &ids.act1, DisplaySurface::Sidebar);
    assert_eq!(act.len(), 1);
    assert_eq!(cards(&act, &ids.act1), v.levels[&ids.act1].children);
    // 「全部」: cards in the act's section, no section of their own.
    let all = board_sections(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    assert_eq!(cards(&all, &ids.act1), v.levels[&ids.act1].children);
    assert!(!all.iter().any(|s| s.level == one || s.level == two));
    // Every level nothing lives or hangs under is a card where it lives.
    for (id, level) in &v.levels {
        if level.children.is_empty() && level.members.is_empty() {
            let parent = v.entry(id).unwrap().parent.clone();
            let parent = parent.as_deref().unwrap_or(ROOT_LEVEL);
            assert!(
                cards(&all, parent).contains(id),
                "{id} a card under {parent}"
            );
        }
    }

    // Something comes to live under 第1章: a section of its own, nested
    // under the act's, right after it; 第1章 is no longer a card there.
    let under = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": one, "template": "tpl-group", "title": "合成层下条目"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let snapshot = Book::load(&lib, &book).unwrap();
    let all = board_sections(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let at = |level: &str| all.iter().position(|s| s.level == level).unwrap();
    assert_eq!(at(&one), at(&ids.act1) + 1);
    assert_eq!(all[at(&one)].depth, all[at(&ids.act1)].depth + 1);
    assert!(all[at(&one)].headed);
    assert_eq!(cards(&all, &one), vec![under.clone()]);
    assert!(!cards(&all, &ids.act1).contains(&one));
    assert!(cards(&all, &ids.act1).contains(&two));

    // Emptied again, 第1章 is a card in the act's section again.
    call(
        &lib,
        "entry.move",
        json!({"book": book, "id": under, "parent": ids.act1}),
    );
    let snapshot = Book::load(&lib, &book).unwrap();
    let all = board_sections(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    assert!(cards(&all, &ids.act1).contains(&one));
    assert!(!all.iter().any(|s| s.level == one));
}

/// 2026-12-05, the author (the left-column prototype's question 8, 甲): one
/// size of card, at least 216 px wide, as many columns as fit, sharing the
/// width; each card goes to the column that is shortest so far (the
/// leftmost of equals), as the material library's masonry does.
#[test]
fn a_board_holds_as_many_columns_as_fit_each_card_to_the_shortest() {
    assert_eq!(board_columns(CARD_LEAST), (1, CARD_LEAST));
    assert_eq!(board_columns(100.0), (1, CARD_LEAST), "never narrower");
    assert_eq!(board_columns(2.0 * CARD_LEAST + CARD_GAP - 1.0).0, 1);
    assert_eq!(board_columns(2.0 * CARD_LEAST + CARD_GAP), (2, CARD_LEAST));
    let (count, width) = board_columns(1000.0);
    assert_eq!(count, 4);
    assert!((count as f32 * width + (count - 1) as f32 * CARD_GAP - 1000.0).abs() < 0.01);
    // Of equal heights, a line at a time, left to right.
    assert_eq!(
        masonry(&[30.0; 5], 3),
        vec![vec![0, 3], vec![1, 4], vec![2]]
    );
    // A tall card holds its column back.
    assert_eq!(
        masonry(&[30.0, 90.0, 30.0, 30.0, 30.0], 2),
        vec![vec![0, 2, 3], vec![1, 4]]
    );
    assert_eq!(masonry(&[30.0, 30.0], 0), vec![vec![0, 1]]);
}

/// What a card let go on the board writes (2026-12-05, question 7, 甲), by
/// the left tree's own rules; ⌥ only ever hangs (the prototype: a level
/// that takes no entries from elsewhere refuses, 「挂不上去」).
#[test]
fn a_card_let_go_on_the_board_moves_reorders_or_hangs_as_the_tree_does() {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (act2, lighthouse, archive) = (
        titled(&lib, &book, "第二幕"),
        titled(&lib, &book, "灯塔"),
        titled(&lib, &book, "档案"),
    );
    let (one, two) = (ids.ch[0].clone(), ids.ch[1].clone());
    let hung_on = |b: &Book, host: &str, id: &str| {
        b.v3()
            .unwrap()
            .memberships
            .iter()
            .any(|m| m.host == host && m.member == id)
    };
    // 第3章, in the second act, taken off 灯塔 (the seed hangs it there).
    let three = titled(&lib, &book, "第3章");
    unhang(&lib, &book, &lighthouse, &three);
    // 第2章 a level nothing lives under yet: a card on the board.
    call(
        &lib,
        "entry.set_level",
        json!({"book": book, "id": two, "level": true}),
    );
    let snapshot = Book::load(&lib, &book).unwrap();
    let all = board_sections(&snapshot, ROOT_LEVEL, DisplaySurface::Sidebar);
    let sec = |level: &str| all.iter().find(|s| s.level == level).unwrap().clone();
    let (first, second, lines) = (
        sec(&ids.act1),
        sec(&act2),
        sec(&titled(&lib, &book, "故事线")),
    );
    let on = |id: &str, slot| BoardSpot::Card {
        id: leak(id.to_owned()),
        hung: None,
        slot,
    };
    let drop = |section: &BoardSection, entry: &str, spot, attach| {
        board_drop(
            &snapshot,
            DisplaySurface::Sidebar,
            section,
            entry,
            None,
            spot,
            attach,
        )
    };
    // In its own section: the order.
    assert_eq!(
        drop(&first, &two, on(&one, DropSlot::Before), false),
        Some(Drop::Residence {
            parent: Some(ids.act1.clone()),
            anchor: Some((one.clone(), false)),
        })
    );
    // Its own section's room: to its end.
    assert_eq!(
        drop(&first, &one, BoardSpot::Section, false),
        Some(Drop::Residence {
            parent: Some(ids.act1.clone()),
            anchor: Some((two.clone(), true)),
        })
    );
    // Another section: it moves house there, beside the card or at the end.
    assert_eq!(
        drop(&first, &three, on(&one, DropSlot::After), false),
        Some(Drop::Residence {
            parent: Some(ids.act1.clone()),
            anchor: Some((one.clone(), true)),
        })
    );
    assert_eq!(
        drop(&first, &three, BoardSpot::Section, false),
        Some(Drop::Residence {
            parent: Some(ids.act1.clone()),
            anchor: None,
        })
    );
    // The middle of a level's card: into that level.
    assert_eq!(
        drop(&first, &three, on(&two, DropSlot::Into), false),
        Some(Drop::Residence {
            parent: Some(two.clone()),
            anchor: None,
        })
    );
    // As the tree, a storyline takes no chapter to live under it.
    assert_eq!(
        drop(&lines, &three, on(&lighthouse, DropSlot::Into), false),
        None
    );
    // ⌥: hung on a level that takes entries from elsewhere, nothing else.
    assert_eq!(
        drop(&lines, &three, on(&lighthouse, DropSlot::Into), true),
        Some(Drop::Membership {
            host: lighthouse.clone()
        })
    );
    assert_eq!(drop(&first, &three, BoardSpot::Section, true), None);
    assert_eq!(drop(&first, &three, on(&one, DropSlot::After), true), None);
    assert_eq!(drop(&second, &three, BoardSpot::Section, true), None);
    assert_eq!(drop(&first, &two, on(&one, DropSlot::Before), true), None);
    // The book Tab: its order only.
    let book_tab = BoardSection {
        level: ROOT_LEVEL.to_owned(),
        depth: 0,
        headed: false,
        cards: Vec::new(),
    };
    assert_eq!(
        board_drop(
            &snapshot,
            DisplaySurface::BookTab,
            &book_tab,
            &three,
            None,
            BoardSpot::Section,
            false
        ),
        None
    );

    // A card hung here from elsewhere: among those hung here, to another
    // level that takes it, off where it lives.
    for id in [&three, &one] {
        if !hung_on(&snapshot, &lighthouse, id) {
            call(
                &lib,
                "membership.add",
                json!({"book": book, "host": lighthouse, "member": id}),
            );
        }
    }
    let snapshot = Book::load(&lib, &book).unwrap();
    let line = board_sections(&snapshot, &lighthouse, DisplaySurface::Sidebar);
    let hung_here: Vec<String> = line[0]
        .cards
        .iter()
        .filter(|c| c.hung.as_deref() == Some(lighthouse.as_str()))
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(
        hung_here,
        snapshot.v3().unwrap().levels[&lighthouse].members,
        "what hangs on 灯塔, in its order, on its board"
    );
    assert!(hung_here.contains(&three) && hung_here.contains(&one));
    let hung = |section: &BoardSection, entry: &str, spot| {
        board_drop(
            &snapshot,
            DisplaySurface::Sidebar,
            section,
            entry,
            Some(&lighthouse),
            spot,
            false,
        )
    };
    assert_eq!(
        hung(
            &line[0],
            &hung_here[1],
            BoardSpot::Card {
                id: &hung_here[0],
                hung: Some(&lighthouse),
                slot: DropSlot::Before
            }
        ),
        Some(Drop::ReorderMembership {
            host: lighthouse.clone(),
            anchor: hung_here[0].clone(),
            after: false,
        })
    );
    let other = hung_here
        .iter()
        .find(|id| !hung_on(&snapshot, &archive, id))
        .expect("one hung on 灯塔 and not on 档案");
    assert_eq!(
        hung(&line[0], other, on(&archive, DropSlot::Into)),
        Some(Drop::MoveMembership {
            from_host: lighthouse.clone(),
            to_host: archive.clone(),
        })
    );
    assert_eq!(
        hung(&first, &one, BoardSpot::Section),
        Some(Drop::DetachMembership {
            host: lighthouse.clone()
        })
    );
    // ⌥ with a hung card: hung there too, its hang here kept; on the
    // level it already hangs on, nothing.
    let hang_too = |entry: &str, spot| {
        board_drop(
            &snapshot,
            DisplaySurface::Sidebar,
            &line[0],
            entry,
            Some(&lighthouse),
            spot,
            true,
        )
    };
    assert_eq!(
        hang_too(other, on(&archive, DropSlot::Into)),
        Some(Drop::Membership {
            host: archive.clone()
        })
    );
    assert_eq!(hang_too(other, BoardSpot::Section), None);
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
    // A read of the book still under way (a busy machine) gives the workspace
    // a new one, which is asked for again: redrawn until none came between.
    let redrawn = |cx: &mut VisualTestContext| {
        for _ in 0..20 {
            let held = ws.read_with(cx, |w, _| w.book.clone());
            let before = asks.get();
            for _ in 0..12 {
                tree.update(cx, |_, cx| cx.notify());
                pump(cx);
            }
            if ws.read_with(cx, |w, _| Rc::ptr_eq(&held, &w.book)) {
                return (before, asks.get());
            }
        }
        panic!("the book never settled");
    };
    let (first, after) = redrawn(cx);
    assert!(first > 0, "the level rows have their 「＋」");
    assert_eq!(tree.read_with(cx, |t, _| t.quick_add_asks()), after);
    assert_eq!(after, first, "redrawing the same book asks nothing");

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
    let (second, after) = redrawn(cx);
    assert!(second > first, "the new book is asked");
    assert_eq!(after, second);
}

/// 2026-12-06 作者定 (「列表就类似 vs code 那种」): 「列表」 is a row for
/// each entry, a level's arrow before its name, what lives under it a step
/// further in, guides down the indent; no tile, no frame. The switch turns
/// a Tab between it and 「紧凑」, and the Tab keeps what was chosen.
#[gpui::test]
fn the_list_is_vs_codes_tree_and_the_tab_keeps_the_choice(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    sb.update(cx, |s, cx| {
        s.choose_unfilled_layout(UnfilledLayout::List, cx)
    });
    shown_as(&ws, cx, Display::List);
    assert_eq!(
        sb.read_with(cx, |s, cx| s.state(cx)["unfilledLayout"].clone()),
        json!("list")
    );
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    pump(cx);
    let (rows, looks) = tree.read_with(cx, |t, _| (t.rows.clone(), t.looks()));
    assert!(
        rows.iter().all(|r| !matches!(r, Row::Tiles { .. })),
        "no tiles in the list: {rows:?}"
    );
    assert!(
        looks.iter().all(|l| l.frames.is_empty() && !l.legend),
        "no frames in the list"
    );
    let at = |want: &str| {
        rows.iter()
            .position(|r| matches!(r, Row::Entry { id, .. } if id == want))
            .unwrap_or_else(|| panic!("no row {want}: {rows:?}"))
    };
    let (m, a, c) = (at(&ids.manuscript), at(&ids.act1), at(&ids.ch[0]));
    assert!(m < a && a < c, "each under its level");
    assert!(
        looks[m].left < looks[a].left && looks[a].left < looks[c].left,
        "each level a step further in"
    );
    assert_eq!(looks[c].guides.len(), 2, "a guide for each level above");
    // A level's arrow before its name; a chapter has none.
    let fold = |i: usize, id: &str| -> &'static str {
        Box::leak(format!("g2-fold-row-{i}-{id}").into_boxed_str())
    };
    wait_until(cx, "the arrows", |cx| {
        cx.debug_bounds(fold(m, &ids.manuscript)).is_some()
    });
    let arrow = cx
        .debug_bounds(fold(a, &ids.act1))
        .expect("the act's arrow");
    let name = drawn_row(cx, &format!("{}/{}", ids.manuscript, ids.act1));
    assert!(arrow.origin.x < name.origin.x + px(40.0));
    assert!(cx.debug_bounds(fold(c, &ids.ch[0])).is_none());
    // To 「紧凑」 and back to 「全部」 from another Tab: the Tab kept it.
    // What one has open the other opens: the list folds 书稿 away, and
    // 「紧凑」 comes up with it folded too.
    assert!(tree.read_with(cx, |t, _| !t.folded.contains(&ids.manuscript)));
    tree.update(cx, |t, cx| t.toggle(&ids.manuscript, cx));
    pump(cx);
    sb.update(cx, |s, cx| {
        s.choose_unfilled_layout(UnfilledLayout::Compact, cx)
    });
    shown_as(&ws, cx, Display::Compact);
    assert!(
        tree_of(&ws, cx)
            .unwrap()
            .read_with(cx, |t, _| t.folded.contains(&ids.manuscript)),
        "「紧凑」 opens what the list had open"
    );
    sb.update(cx, |s, cx| {
        s.choose_unfilled_layout(UnfilledLayout::List, cx)
    });
    shown_as(&ws, cx, Display::List);
    sb.update(cx, |s, cx| s.select(&ids.ideas, cx));
    wait_until(cx, "the 构想 Tab", |cx| {
        tree_of(&ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.host.level == ids.ideas))
    });
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::List);
    assert_eq!(
        ws.read_with(cx, |w, _| w
            .layout()
            .tab_unfilled_layouts
            .get("tab-all")
            .copied()),
        Some(UnfilledLayout::List)
    );
}

/// 2026-12-31, the author (「改。桌面端补上。」): the book's own Tab has the
/// switch as every other Tab does, its list the book's order. It opens on the
/// compact index, as it did before it had one.
#[gpui::test]
fn the_books_own_tab_is_switched_as_the_others_are(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "book"}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    let on_book = dr_workspace::commands::v3::types::TabMount::Book;
    let tab = ws.read_with(cx, |w, _| {
        let tabs = &w.book.v3().unwrap().project.tabs;
        tabs.iter().find(|t| t.mount == on_book).unwrap().id.clone()
    });
    sb.update(cx, |s, cx| s.select(&tab, cx));
    shown_as(&ws, cx, Display::Compact);
    let way = |cx: &mut VisualTestContext, name: &str| {
        bounds(cx, format!("v5-tab-unfilled-layout-{name}")).center()
    };
    let shown = |cx: &mut VisualTestContext| {
        sb.read_with(cx, |s, cx| s.state(cx)["unfilledLayout"].clone())
    };
    assert_eq!(shown(cx), json!("compact"));
    let folds_at = bounds(cx, "v3-collapse-all".into());

    // Laid out as the other Tabs' index is: a name too long for a tile's
    // widest has the line to itself, where it was cut into equal cells and
    // wrapped with half the column free; and what was deleted is at the end.
    let [long, gone] = ["第30章　灯塔下面的潮声与记录", "第31章　删掉的一章"].map(|title| {
        let input =
            json!({"book": book, "template": "tpl-chapter", "title": title, "parent": ids.act1});
        call(&lib, "entry.create", input)["id"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    call(&lib, "entry.trash", json!({"book": book, "id": gone}));
    wait_until(cx, "the long chapter", |cx| drawn(cx, &long).is_some());
    settle(cx);
    let tile = drawn(cx, &long).unwrap();
    assert!(tile.size.width > px(200.0), "{tile:?}");
    assert!(tile.size.height < px(40.0), "on one line: {tile:?}");
    tree_of(&ws, cx).unwrap().read_with(cx, |t, _| {
        let deleted = |r: &Row| matches!(r, Row::Trashed(row) if row.id == gone);
        assert!(t.rows.iter().any(deleted), "{:?}", t.rows);
    });

    assert!(
        !tree_of(&ws, cx)
            .unwrap()
            .read_with(cx, |t, _| t.collapse_all_state().has_foldable)
    );

    // The list: the chapters in the book's order, one under another; nothing
    // to fold, and the button for it stays in its place.
    let at = way(cx, "列表");
    press(cx, at);
    pump(cx);
    assert_eq!(shown(cx), json!("list"));
    assert!(sb.read_with(cx, |s, _| s.shown_display().is_none()));
    let row = |id: &String| format!("v3-book-row-{id}");
    let (first, second) = (bounds(cx, row(&ids.ch[0])), bounds(cx, row(&ids.ch[1])));
    assert!(first.bottom() <= second.top(), "{first:?} {second:?}");
    assert_eq!(bounds(cx, "v3-collapse-all".into()), folds_at);

    // Its own choice: 「全部」 is as it was, and it is kept for the book Tab.
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    sb.update(cx, |s, cx| s.select(&tab, cx));
    pump(cx);
    assert_eq!(shown(cx), json!("list"));
    let at = way(cx, "紧凑");
    press(cx, at);
    shown_as(&ws, cx, Display::Compact);
}

fn drawn_row(cx: &mut VisualTestContext, key: &str) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(format!("kb-row-{key}").into_boxed_str());
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("row {key} not drawn"))
}

/// A synthetic level holding what `make` puts there, taking entries from
/// elsewhere (「收别处的条目」 on).
fn host_level(lib: &Workspace, book: &str, title: &str, parent: Option<&str>) -> String {
    let made = call(
        lib,
        "entry.create",
        json!({"book": book, "template": "tpl-group", "title": title, "level": true, "parent": parent}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        lib,
        "entry.update",
        json!({"book": book, "id": made, "overrides": {"accept": true}}),
    );
    made
}

/// An entry holding none (`tpl-group` is a level template, so what it makes
/// is a level even where none is asked for): a name tile in 「紧凑」.
fn leaf(lib: &Workspace, book: &str, title: &str, parent: &str) -> String {
    call(
        lib,
        "entry.create",
        json!({"book": book, "template": "tpl-character", "title": title, "parent": parent}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn hang(lib: &Workspace, book: &str, host: &str, member: &str) {
    call(
        lib,
        "membership.add",
        json!({"book": book, "host": host, "member": member}),
    );
}

/// 2026-12-06 作者定 (Q3, 照推荐): in 「紧凑」 what is attached to a level
/// is a name tile in the level's own frame, after what lives there, on a
/// line of its own, its mark under its name and as tall as a tile living
/// there (1); a level holding only attached entries is framed too (2); an
/// attached level is one tile, not opened there (3); what is attached to
/// the Tab's own entry is tiles after every frame, in none (4). No dots.
#[gpui::test]
fn attached_entries_in_the_compact_index_keep_to_their_levels_frame(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let shelf = host_level(&lib, &book, "收纳甲", None);
    let residents = [
        leaf(&lib, &book, "住甲", &shelf),
        leaf(&lib, &book, "住乙", &shelf),
    ];
    let inner = host_level(&lib, &book, "收纳内", Some(&shelf));
    let inner_leaf = leaf(&lib, &book, "内住", &inner);
    let only_hung = host_level(&lib, &book, "收纳乙", None);
    let level = host_level(&lib, &book, "挂层", None);
    let below_level = leaf(&lib, &book, "层下", &level);
    hang(&lib, &book, &shelf, &ids.ch[0]);
    hang(&lib, &book, &shelf, &level);
    hang(&lib, &book, &only_hung, &ids.ch[1]);
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    // Everything open but the seed's own levels, so the chapters are shown
    // only where they hang here and the levels made here are in view.
    pump(cx);
    let others: Vec<String> = tree.read_with(cx, |t, _| {
        t.rows
            .iter()
            .filter_map(|r| match r {
                Row::Entry { id, depth: 0 } if ![&shelf, &only_hung, &level].contains(&id) => {
                    Some(id.clone())
                }
                _ => None,
            })
            .collect()
    });
    for id in &others {
        tree.update(cx, |t, cx| t.toggle(id, cx));
    }
    pump(cx);
    let (rows, looks) = tree.read_with(cx, |t, _| (t.rows.clone(), t.looks()));
    let tiles_with = |want: &str| {
        rows.iter()
            .position(|r| matches!(r, Row::Tiles { ids, .. } if ids.iter().any(|i| i == want)))
            .unwrap_or_else(|| panic!("no tile {want}: {rows:?}"))
    };
    // Where `want` hangs on `host` (it is shown where it lives as well).
    let hung_on = |host: &str, want: &str| {
        rows.iter()
            .position(|r| {
                matches!(r, Row::Tiles { ids, host: Some(h), .. }
                    if h == host && ids.iter().any(|i| i == want))
            })
            .unwrap_or_else(|| panic!("{want} not hung on {host}: {rows:?}"))
    };
    let in_frame = |i: usize, level: &str| looks[i].frames.iter().any(|f| f.level == level);
    // (1) The residents' line, then the attached line, both in the frame.
    let living = tiles_with(&residents[0]);
    let attached = hung_on(&shelf, &ids.ch[0]);
    assert_eq!(living, tiles_with(&residents[1]));
    assert!(living < attached, "after what lives there: {rows:?}");
    assert!(
        matches!(&rows[attached], Row::Tiles { host: Some(h), .. } if *h == shelf),
        "a line of its own: {:?}",
        rows[attached]
    );
    assert!(in_frame(living, &shelf) && in_frame(attached, &shelf));
    let inner_at = rows
        .iter()
        .position(|r| matches!(r, Row::Entry { id, .. } if *id == inner))
        .expect("the inner level's row");
    assert!(
        attached > inner_at && attached > tiles_with(&inner_leaf),
        "after everything living in the level: {rows:?}"
    );
    // (3) The attached level: a tile after the chapter, on the attached
    // lines (one line, or the next where the chapter's name leaves no room),
    // nothing under it there; under it where it lives.
    let level_at = hung_on(&shelf, &level);
    assert!(
        level_at >= attached
            && rows[attached..=level_at]
                .iter()
                .all(|r| matches!(r, Row::Tiles { host: Some(h), .. } if *h == shelf)),
        "on the attached lines: {rows:?}"
    );
    let under_level: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r, Row::Tiles { ids, .. } if ids.contains(&below_level)))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(under_level.len(), 1, "opened where it lives only");
    assert!(in_frame(under_level[0], &level));
    // (2) A level holding only attached entries: framed, the legend its name.
    let legend_at = rows
        .iter()
        .position(|r| matches!(r, Row::Entry { id, .. } if *id == only_hung))
        .unwrap();
    assert!(looks[legend_at].legend);
    assert!(in_frame(hung_on(&only_hung, &ids.ch[1]), &only_hung));
    // The mark under an attached tile's name, none under a living one; the
    // attached tile as tall as a living one.
    let mark =
        |id: &str| -> &'static str { Box::leak(format!("v3-hung-mark-{id}").into_boxed_str()) };
    wait_until(cx, "the attached tiles", |cx| {
        cx.debug_bounds(mark(&ids.ch[0])).is_some()
    });
    assert!(cx.debug_bounds(mark(&level)).is_some());
    assert!(cx.debug_bounds(mark(&residents[0])).is_none());
    let hung_tile = drawn_row(cx, &format!("{shelf}/~{}", ids.ch[0]));
    let living_tile = drawn_row(cx, &format!("{shelf}/{}", residents[0]));
    assert_eq!(hung_tile.size.height, living_tile.size.height);
    let under = cx.debug_bounds(mark(&ids.ch[0])).unwrap();
    assert!(under.origin.y + under.size.height <= hung_tile.origin.y + hung_tile.size.height);
    let name = drawn(cx, &ids.ch[0]).unwrap();
    assert!(
        (under.origin.x - name.origin.x).abs() < px(0.5),
        "under the name's first character: {under:?} {name:?}"
    );
    assert!(
        cx.debug_bounds(Box::leak(
            format!("v3-hung-guide-{shelf}-{}", ids.ch[0]).into_boxed_str()
        ))
        .is_none(),
        "no dots"
    );

    // (4) A Tab on the level: what is attached to it comes after every
    // frame, in none.
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": shelf}}),
    );
    // The new Tab has an id of its own; it is found by what it mounts.
    let mount = dr_workspace::commands::v3::types::TabMount::Entry {
        entry: shelf.clone(),
    };
    let mounted = |w: &Shell| {
        w.book.v3().and_then(|v| {
            v.project
                .tabs
                .iter()
                .find(|t| t.mount == mount)
                .map(|t| t.id.clone())
        })
    };
    wait(&ws, cx, "the new Tab", |w, _| mounted(w).is_some());
    let shelf_tab = ws.read_with(cx, |w, _| mounted(w).unwrap());
    sb.update(cx, |s, cx| s.select(&shelf_tab, cx));
    wait_until(cx, "the level's Tab", |cx| {
        tree_of(&ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.host.level == shelf))
    });
    // A new Tab opens as its level's 「显示」 says; this part is about 「紧凑」.
    sb.update(cx, |s, cx| {
        s.choose_unfilled_layout(UnfilledLayout::Compact, cx)
    });
    shown_as(&ws, cx, Display::Compact);
    let tab = tree_of(&ws, cx).unwrap();
    let (rows, looks) = tab.read_with(cx, |t, _| (t.rows.clone(), t.looks()));
    let hung_line = rows
        .iter()
        .position(|r| matches!(r, Row::Tiles { host: Some(h), .. } if *h == shelf))
        .unwrap_or_else(|| panic!("the attached line: {rows:?}"));
    assert!(
        matches!(&rows[hung_line], Row::Tiles { depth: 0, .. })
            && looks[hung_line].frames.is_empty(),
        "top-level tiles, in no frame"
    );
    let last_framed = looks.iter().rposition(|l| !l.frames.is_empty()).unwrap();
    assert!(hung_line > last_framed, "after every frame: {rows:?}");
}

/// 界面紧凑度 (r1206, Q3 第 2 题): 较密 makes the left column's rows,
/// tiles and frames take less room, as the prototype's table says; the text
/// keeps its size.
#[gpui::test]
fn the_denser_room_tightens_the_rows_and_tiles(cx: &mut TestAppContext) {
    use dr_shell::settings::registry;
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if tree.read_with(cx, |t, _| !t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    let tile_key = format!("{}/{}/{}", ids.manuscript, ids.act1, ids.ch[0]);
    let row_key = ids.manuscript.clone();
    let measure = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            pump(cx);
        }
        let tile = drawn_row(cx, &tile_key).size.height;
        let row = drawn_row(cx, &row_key).size.height;
        let body = cx.update(|window, cx| dr_ui::Theme::of(window, cx).scale.body);
        (tile, row, body)
    };
    let (tile, row, body) = measure(cx);
    let set = |cx: &mut VisualTestContext, value: &str| {
        cx.update(|_, cx| {
            dr_shell::Settings::update(cx, |f| f.set(registry::DENSITY, json!(value), None))
                .unwrap();
        });
    };
    set(cx, "dense");
    let (dense_tile, dense_row, dense_body) = measure(cx);
    let (standard, denser) = (
        dr_ui::tokens::ColumnSpace::STANDARD,
        dr_ui::tokens::ColumnSpace::DENSE,
    );
    assert_eq!(
        tile - dense_tile,
        px(2.0 * (standard.tile_pad_y - denser.tile_pad_y)),
        "a tile: {tile:?} → {dense_tile:?}"
    );
    assert_eq!(
        row - dense_row,
        px(denser.row_less - standard.row_less),
        "a level's row: {row:?} → {dense_row:?}"
    );
    assert_eq!(body, dense_body, "the text keeps its size");
    set(cx, "standard");
    let back = measure(cx);
    assert_eq!((back.0, back.1), (tile, row));
}

/// r1206 E (the author, 2026-12-06, 「都修」): a folded level holding
/// entries itself has no frame to set its name into; it stands in the
/// column of the tree's rows, its fold, its mark and its name where a
/// level's row has them at its depth, at either density. Unfolded, its name
/// goes back into the frame's top edge, where it was. (Until then a folded
/// frame's name kept its frame's inset, about ten points right of the rows
/// round it.) A name is measured with its entry's page open (`…-selected`
/// says where a row's name is drawn), each in turn.
#[gpui::test]
fn a_folded_frames_name_stands_in_the_rows_column(cx: &mut TestAppContext) {
    use dr_shell::{nav::Open, settings::registry, v3::entry_target};
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    let level = tree.read_with(cx, |t, _| t.host.level.clone());
    let show = |cx: &mut VisualTestContext, id: &str| {
        let target = entry_target(id).unwrap();
        ws.update(cx, |w, cx| w.open(target, Open::PREVIEW, cx));
    };
    // Waits out a frame's fade (0.3s), then where things are drawn.
    let settle = |cx: &mut VisualTestContext| {
        std::thread::sleep(Duration::from_millis(400));
        for _ in 0..4 {
            pump(cx);
        }
    };
    let x = |cx: &mut VisualTestContext, selector: String| -> f32 {
        f32::from(
            cx.debug_bounds(leak(selector.clone()))
                .unwrap_or_else(|| panic!("{selector} not drawn"))
                .origin
                .x,
        )
    };
    // The row of `id` in the tree as it is now.
    let row_of = |cx: &mut VisualTestContext, id: &str| -> usize {
        tree.read_with(cx, |t, _| {
            t.rows
                .iter()
                .position(|r| matches!(r, Row::Entry { id: e, .. } if e == id))
                .unwrap_or_else(|| panic!("no row for {id}"))
        })
    };
    let all = |cx: &mut VisualTestContext, folded: bool| {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
        if tree.read_with(cx, |t, _| t.folded.is_empty()) == folded {
            tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
        }
        settle(cx);
    };

    // Open: a level holding entries itself is a frame, its name set in.
    all(cx, false);
    let (framed, depth) = tree.read_with(cx, |t, _| {
        let looks = t.looks();
        t.rows
            .iter()
            .zip(looks.iter())
            .filter_map(|(r, l)| match r {
                Row::Entry { id, depth } if l.legend => Some((id.clone(), *depth)),
                _ => None,
            })
            .min_by_key(|(_, depth)| *depth)
            .expect("a framed level")
    });
    show(cx, &framed);
    settle(cx);
    let open_name = x(cx, format!("v3-legend-name-{framed}"));
    // The levels it lives under: open, so it shows while folded itself.
    let above: Vec<String> = {
        let snapshot = Book::load(&lib, &book).unwrap();
        let v = snapshot.v3().unwrap();
        let mut out = Vec::new();
        let mut at = v.entry(&framed).and_then(|e| e.parent.clone());
        while let Some(id) = at {
            at = v.entry(&id).and_then(|e| e.parent.clone());
            out.push(id);
        }
        out
    };
    assert_eq!(above.len(), depth, "{framed} under {above:?}");

    for density in ["standard", "dense"] {
        cx.update(|_, cx| {
            dr_shell::Settings::update(cx, |f| f.set(registry::DENSITY, json!(density), None))
                .unwrap();
        });
        all(cx, true);
        for id in &above {
            tree.update(cx, |t, cx| t.toggle(id, cx));
        }
        settle(cx);
        let room = if density == "dense" {
            dr_ui::tokens::ColumnSpace::DENSE
        } else {
            dr_ui::tokens::ColumnSpace::STANDARD
        };
        let indent = room.step * depth as f32;
        // 书稿 holds only acts: a level's row.
        show(cx, &ids.manuscript);
        settle(cx);
        let (m, f) = (row_of(cx, &ids.manuscript), row_of(cx, &framed));
        assert!(
            tree.read_with(cx, |t, _| !t.looks()[m].legend && t.looks()[f].legend),
            "书稿 a row, {framed} a frame's name"
        );
        let row_fold = x(cx, format!("g2-fold-row-{m}-{}", ids.manuscript));
        let row_name = x(
            cx,
            format!("g2-entry-{level}-row-{m}-{}-selected", ids.manuscript),
        );
        show(cx, &framed);
        settle(cx);
        assert!(
            tree.read_with(cx, |t, _| t.folded.contains(&framed)),
            "{framed} still folded"
        );
        let fold = x(cx, format!("g2-fold-row-{f}-{framed}"));
        let name = x(cx, format!("v3-legend-name-{framed}"));
        assert!(
            (fold - (row_fold + indent)).abs() < 0.5,
            "{density}: the fold in the rows' column: {fold} vs {row_fold} + {indent}"
        );
        assert!(
            (name - (row_name + indent)).abs() < 0.5,
            "{density}: the name in the rows' column: {name} vs {row_name} + {indent}"
        );

        // Unfolded, the name goes back into its frame's top edge.
        tree.update(cx, |t, cx| t.toggle(&framed, cx));
        settle(cx);
        let back = x(cx, format!("v3-legend-name-{framed}"));
        assert!(
            back > name + 4.0,
            "{density}: set into the frame again: {back} vs {name}"
        );
        if density == "standard" {
            assert!(
                (back - open_name).abs() < 0.5,
                "where it was: {back} vs {open_name}"
            );
        }
    }
}

/// A left-column tree in the compact index on 「全部」, for the r1206 EG
/// tests below: the tree, its level's name, and the framed level nearest
/// the top with the levels it lives under (open, so it shows folded).
struct Compact {
    ws: Entity<Shell>,
    tree: Entity<LevelDisplay>,
    level: String,
    framed: String,
    above: Vec<String>,
}

fn compact<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
) -> (Compact, &'a mut VisualTestContext) {
    let (ws, cx) = open(cx, lib, book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    shown_as(&ws, cx, Display::Compact);
    let tree = tree_of(&ws, cx).unwrap();
    let level = tree.read_with(cx, |t, _| t.host.level.clone());
    tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    if !tree.read_with(cx, |t, _| t.folded.is_empty()) {
        tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
    }
    settle(cx);
    let framed = tree.read_with(cx, |t, _| {
        let looks = t.looks();
        t.rows
            .iter()
            .zip(looks.iter())
            .filter_map(|(r, l)| match r {
                Row::Entry { id, depth } if l.legend => Some((id.clone(), *depth)),
                _ => None,
            })
            .min_by_key(|(_, depth)| *depth)
            .expect("a framed level")
            .0
    });
    let above: Vec<String> = {
        let snapshot = Book::load(lib, book).unwrap();
        let v = snapshot.v3().unwrap();
        let mut out = Vec::new();
        let mut at = v.entry(&framed).and_then(|e| e.parent.clone());
        while let Some(id) = at {
            at = v.entry(&id).and_then(|e| e.parent.clone());
            out.push(id);
        }
        out
    };
    (
        Compact {
            ws,
            tree,
            level,
            framed,
            above,
        },
        cx,
    )
}

impl Compact {
    /// Everything folded but the levels the framed one lives under, at
    /// `density`.
    fn fold_to_framed(&self, cx: &mut VisualTestContext, density: &str) {
        use dr_shell::settings::registry;
        cx.update(|_, cx| {
            dr_shell::Settings::update(cx, |f| f.set(registry::DENSITY, json!(density), None))
                .unwrap();
        });
        self.tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
        if self.tree.read_with(cx, |t, _| t.folded.is_empty()) {
            self.tree.update(cx, |t, cx| t.collapse_or_expand_all(cx));
        }
        for id in &self.above {
            self.tree.update(cx, |t, cx| t.toggle(id, cx));
        }
        settle(cx);
    }
    fn row_of(&self, cx: &mut VisualTestContext, id: &str) -> usize {
        self.tree.read_with(cx, |t, _| {
            t.rows
                .iter()
                .position(|r| matches!(r, Row::Entry { id: e, .. } if e == id))
                .unwrap_or_else(|| panic!("no row for {id}"))
        })
    }
    fn folded(&self, cx: &mut VisualTestContext, id: &str) -> bool {
        self.tree.read_with(cx, |t, _| t.folded.contains(id))
    }
    fn opened(&self, cx: &mut VisualTestContext, id: &str) -> bool {
        let target = dr_shell::v3::entry_target(id).unwrap();
        self.ws.read_with(cx, |w, _| w.nav.is_selected(&target))
    }
    fn show(&self, cx: &mut VisualTestContext, id: &str) {
        let target = dr_shell::v3::entry_target(id).unwrap();
        self.ws
            .update(cx, |w, cx| w.open(target, dr_shell::nav::Open::PREVIEW, cx));
        settle(cx);
    }
}

/// Waits out a frame's fade (0.3s), then where things are drawn.
fn settle(cx: &mut VisualTestContext) {
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..4 {
        pump(cx);
    }
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
    cx.debug_bounds(leak(selector.clone()))
        .unwrap_or_else(|| panic!("{selector} not drawn"))
}

/// A press with the pointer at `at`, as a hand makes it.
fn press(cx: &mut VisualTestContext, at: gpui::Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
}

/// r1206 (the author, 「都修」; EG's report, 1): a press anywhere from a
/// level's row's left edge up to its mark folds or unfolds it, folded or
/// open. A frame's name moves with its frame (r1206 E), so its arrow leaves
/// the pointer when it folds; three presses where the folded arrow is go
/// open, folded, open, at either density, and open no page. A level's row
/// that is not a frame's (书稿) answers the same just before its mark. A
/// press on the name still opens the level's page. (Until then the second
/// press found nothing under the pointer, and a press before a row's mark
/// opened the page.)
#[gpui::test]
fn a_press_where_the_fold_was_folds_and_unfolds_it_again(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (at, cx) = compact(cx, &lib, &book);
    let framed = at.framed.clone();
    for density in ["standard", "dense"] {
        at.fold_to_framed(cx, density);
        let room = if density == "dense" {
            dr_ui::tokens::ColumnSpace::DENSE
        } else {
            dr_ui::tokens::ColumnSpace::STANDARD
        };
        // Another entry's page open: a press that opened one would show.
        at.show(cx, &ids.ch[0]);
        let f = at.row_of(cx, &framed);
        assert!(at.folded(cx, &framed), "{density}: {framed} folded");
        let spot = bounds(cx, format!("g2-fold-row-{f}-{framed}")).center();
        for (n, folded) in [(1, false), (2, true), (3, false)] {
            press(cx, spot);
            assert_eq!(
                at.folded(cx, &framed),
                folded,
                "{density}: press {n} at {spot:?}: {framed} folded {folded}"
            );
        }
        assert!(
            !at.opened(cx, &framed) && at.opened(cx, &ids.ch[0]),
            "{density}: no page opened"
        );

        // 书稿, a level's row: just before its mark.
        let m = at.row_of(cx, &ids.manuscript);
        let arrow = bounds(cx, format!("g2-fold-row-{m}-{}", ids.manuscript));
        let before_mark = point(
            arrow.right() + px(room.cell_pad + room.cell_gap - 1.0),
            arrow.center().y,
        );
        let was = at.folded(cx, &ids.manuscript);
        press(cx, before_mark);
        assert_eq!(
            at.folded(cx, &ids.manuscript),
            !was,
            "{density}: 书稿 folds from before its mark"
        );
        press(cx, before_mark);
        assert_eq!(at.folded(cx, &ids.manuscript), was, "{density}: and back");
        assert!(
            !at.opened(cx, &ids.manuscript) && at.opened(cx, &ids.ch[0]),
            "{density}: no page opened"
        );

        // The name opens the level's page, its fold as it was.
        let name = bounds(cx, format!("v3-legend-name-{framed}")).center();
        press(cx, name);
        assert!(at.opened(cx, &framed), "{density}: the name opens its page");
        assert!(!at.folded(cx, &framed), "{density}: still open");
    }
}

/// r1206 (EG's report, 2): folded, a frame's name stands among the rows'
/// names (r1206 E) and is their size; open, set into its frame's top edge,
/// it is the frame's, a size up, as it was. (Until then it stayed a size
/// up folded too.)
#[gpui::test]
fn a_folded_frames_name_is_the_size_of_the_rows_names(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (at, cx) = compact(cx, &lib, &book);
    let framed = at.framed.clone();
    let scale = cx.update(|window, cx| dr_ui::Theme::of(window, cx).scale);
    at.fold_to_framed(cx, "standard");
    let folded = bounds(cx, format!("v3-legend-name-{framed}")).size.width;
    at.tree.update(cx, |t, cx| t.toggle(&framed, cx));
    settle(cx);
    let open = bounds(cx, format!("v3-legend-name-{framed}")).size.width;
    let ratio = f32::from(folded) / f32::from(open);
    let want = scale.secondary / scale.body;
    assert!(
        (ratio - want).abs() < 0.02,
        "folded {folded:?} / open {open:?} = {ratio}, the rows' size over the frame's {want}"
    );
}

/// r1206 (EG's report, 3): a selected row keeps its mark and name where
/// they stand at rest (the brush frame took a place in the row at rest and
/// none drawn, so they moved a gap left), and the frame round it, which
/// reaches 7 px out of the cell, begins clear of the fold's arrow (it
/// crossed the arrow's tip). Both for a frame's name and for a level's row.
#[gpui::test]
fn a_selected_row_stays_put_and_its_frame_clears_the_arrow(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (at, cx) = compact(cx, &lib, &book);
    let framed = at.framed.clone();
    let level = at.level.clone();
    for density in ["standard", "dense"] {
        at.fold_to_framed(cx, density);
        at.show(cx, &ids.ch[0]);
        let f = at.row_of(cx, &framed);
        // A frame's name: at rest, then its page open.
        let rest = bounds(cx, format!("v3-legend-name-{framed}")).origin.x;
        at.show(cx, &framed);
        let selected = bounds(cx, format!("v3-legend-name-{framed}")).origin.x;
        assert!(
            (f32::from(selected) - f32::from(rest)).abs() < 0.5,
            "{density}: {framed}'s name stays: {rest:?} → {selected:?}"
        );
        let arrow = bounds(cx, format!("g2-fold-row-{f}-{framed}"));
        let frame = bounds(cx, format!("g2-entry-{level}-row-{f}-{framed}-frame-drawn"));
        assert!(
            frame.left() >= arrow.center().x + px(3.5),
            "{density}: {framed}'s frame from {:?}, the arrow's middle at {:?}",
            frame.left(),
            arrow.center().x
        );

        // 书稿's row: its mark and name where a level's row has them at
        // rest (a gap after its padding), its frame clear of its arrow.
        let m = at.row_of(cx, &ids.manuscript);
        at.show(cx, &ids.manuscript);
        let room = if density == "dense" {
            dr_ui::tokens::ColumnSpace::DENSE
        } else {
            dr_ui::tokens::ColumnSpace::STANDARD
        };
        let arrow = bounds(cx, format!("g2-fold-row-{m}-{}", ids.manuscript));
        let name = bounds(
            cx,
            format!("g2-entry-{level}-row-{m}-{}-selected", ids.manuscript),
        );
        let mark_side = 14.0;
        let want =
            f32::from(arrow.right()) + room.cell_pad + room.cell_gap + mark_side + room.cell_gap;
        assert!(
            (f32::from(name.origin.x) - want).abs() < 0.5,
            "{density}: 书稿's name at {:?}, at rest {want}",
            name.origin.x
        );
        let frame = bounds(
            cx,
            format!("g2-entry-{level}-row-{m}-{}-frame-drawn", ids.manuscript),
        );
        assert!(
            frame.left() >= arrow.center().x + px(3.5),
            "{density}: 书稿's frame from {:?}, the arrow's middle at {:?}",
            frame.left(),
            arrow.center().x
        );
    }
}

/// 2026-12-23: the sheet takes its room from the board, whose cards are dealt
/// into fewer columns, and the clicked card stays at the height it was clicked
/// at, however far down the board; closing the sheet puts everything back. The
/// second click of a double click opens the card it began on, whatever stands
/// under the pointer by then.
#[gpui::test]
fn the_clicked_card_stays_in_place_while_the_board_gives_way(cx: &mut TestAppContext) {
    use gpui::{
        MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource,
        TouchPhase,
    };
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let many = host_level(&lib, &book, "合成·很多张", None);
    let made: Vec<String> = (0..60)
        .map(|i| leaf(&lib, &book, &format!("合成·第 {i} 张"), &many))
        .collect();
    let (ws, cx) = filled_board(cx, &lib, &book, &ids.ch[0]);
    cx.simulate_resize(size(px(1680.0), px(760.0)));
    let still = |cx: &mut VisualTestContext| {
        for _ in 0..12 {
            pump(cx);
        }
    };
    still(cx);
    // Down to the middle of the sixty.
    let column = cx.debug_bounds("v3-sidebar").unwrap();
    let middle = column.center();
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    for _ in 0..60 {
        if let Some(at) = card(cx, &made[30])
            && at.top() < middle.y
        {
            break;
        }
        cx.simulate_event(ScrollEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        still(cx);
    }
    let press = |cx: &mut VisualTestContext, at: Point<Pixels>, count: usize| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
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
    };
    // The rightmost card of its row: the one the fewer columns move.
    let row = card(cx, &made[30])
        .expect("the thirtieth card in sight")
        .top();
    let (id, before) = made
        .iter()
        .filter_map(|id| card(cx, id).map(|at| (id.clone(), at)))
        .filter(|(_, at)| (at.top() - row).abs() < px(1.0))
        .max_by(|a, b| a.1.left().partial_cmp(&b.1.left()).unwrap())
        .unwrap();
    press(cx, before.center(), 1);
    wait_until(cx, "the sheet", |cx| {
        cx.debug_bounds("peek-sheet").is_some()
    });
    still(cx);
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    let after = card(cx, &id).expect("the clicked card drawn");
    assert!(
        (after.top() - before.top()).abs() < px(1.0),
        "clicked at {before:?}, now at {after:?}"
    );
    assert!(after.right() <= sheet.left(), "{after:?} {sheet:?}");
    assert!(
        after.left() < before.left(),
        "dealt into another column: {before:?} → {after:?}"
    );
    // Closing it brings the board back as it was.
    press(cx, after.center(), 1);
    wait_until(cx, "no sheet", |cx| cx.debug_bounds("peek-sheet").is_none());
    still(cx);
    let back = card(cx, &id).expect("the card drawn");
    assert!(
        (back.top() - before.top()).abs() < px(1.0)
            && (back.left() - before.left()).abs() < px(1.0),
        "{before:?} → {back:?}"
    );
    // A double click, its second press where the card no longer is.
    let target = dr_shell::nav::Target::Entry {
        id: id.parse().unwrap(),
        module: None,
    };
    press(cx, back.center(), 1);
    still(cx);
    assert!(
        card(cx, &id).is_none_or(|at| !at.contains(&back.center())),
        "the card moved from under the pointer"
    );
    press(cx, back.center(), 2);
    wait(&ws, cx, "the card in a tab", |w, _| w.nav.is_open(&target));
}

/// r1206 (the author: 「看板点击卡片在右侧打开详情卡，可以快速编辑，像群岛
/// 一样」): on the filled board a click on a card opens the shared detail
/// card at the column's right, as a click on an island card does. The same
/// click closes it; a click on blank board leaves it open; 「编辑」 grows it
/// into the sheet with the entry's page; Esc takes away one layer, the sheet
/// and then the card, before it leaves fill; the wheel over the card stays
/// with it; a double click opens the entry in a tab. A drag is no click
/// (`dragging_a_card_on_the_board_changes_the_trees_one_order`).
#[gpui::test]
fn a_board_card_opens_the_shared_detail_card_as_on_the_islands(cx: &mut TestAppContext) {
    use gpui::{MouseDownEvent, MouseUpEvent, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = filled_board(cx, &lib, &book, &ids.ch[0]);
    let click = |cx: &mut VisualTestContext, at: gpui::Point<Pixels>| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        pump(cx);
    };
    let shows = |cx: &mut VisualTestContext, what: &'static str| cx.debug_bounds(what).is_some();
    let one = card(cx, &ids.ch[0]).unwrap();
    click(cx, one.center());
    // 2026-12-09: clicking a board card skips the small peek card and opens
    // the temporary editor sheet directly.
    wait_until(cx, "the temporary editor sheet", |cx| {
        shows(cx, "peek-sheet")
    });
    assert!(
        !shows(cx, "peek-card"),
        "direct-to-sheet does not show the intermediate small card"
    );
    let at = cx.debug_bounds("peek-sheet").unwrap();
    let column = cx.debug_bounds("v3-sidebar").unwrap();
    assert!(
        at.right() <= column.right() && at.left() > column.center().x,
        "at the column's right: {at:?} in {column:?}"
    );
    // Beside the board, which gave way to it.
    let board = cx.debug_bounds("peek-split-main").unwrap();
    assert!(board.right() <= at.left() + px(1.0), "{board:?} {at:?}");
    // The same click closes it, another opens it again.
    click(cx, one.center());
    wait_until(cx, "the sheet closed", |cx| !shows(cx, "peek-sheet"));
    click(cx, one.center());
    wait_until(cx, "the sheet again", |cx| shows(cx, "peek-sheet"));
    // Blank board leaves it open.
    let ideas = section(cx, &ids.ideas).unwrap();
    click(
        cx,
        point(ideas.left() + px(12.0), ideas.bottom() + px(40.0)),
    );
    for _ in 0..3 {
        pump(cx);
    }
    assert!(shows(cx, "peek-sheet"), "blank board leaves the sheet open");
    // The wheel over the sheet stays with it: the board does not move.
    let sheet_at = cx.debug_bounds("peek-sheet").unwrap();
    let before = card(cx, &ids.ch[0]).unwrap();
    cx.simulate_mouse_move(sheet_at.center(), None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: sheet_at.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    pump(cx);
    assert_eq!(card(cx, &ids.ch[0]).unwrap(), before, "the board stays");
    // Esc closes the sheet directly without leaving fill.
    cx.simulate_keystrokes("escape");
    wait_until(cx, "no sheet", |cx| !shows(cx, "peek-sheet"));
    assert!(
        ws.read_with(cx, |w, _| w.is_filled(FillPlace::Left)),
        "Esc took the sheet before the fill"
    );
    // Clicking a headed level card (`v3-board-head-*`) opens that level in the
    // temporary editor sheet directly too.
    let act_head = head(cx, &ids.act1).expect("level card head");
    click(cx, act_head.center());
    wait_until(cx, "level sheet from head card", |cx| {
        shows(cx, "peek-sheet")
    });
    cx.simulate_keystrokes("escape");
    wait_until(cx, "level sheet closed", |cx| !shows(cx, "peek-sheet"));
    // A double click opens the entry in a tab.
    let target = dr_shell::nav::Target::Entry {
        id: ids.ch[1].parse().unwrap(),
        module: None,
    };
    assert!(!ws.read_with(cx, |w, _| w.nav.is_open(&target)));
    let two = card(cx, &ids.ch[1]).unwrap().center();
    cx.simulate_mouse_move(two, None, Modifiers::none());
    for count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: two,
            modifiers: Modifiers::none(),
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: two,
            modifiers: Modifiers::none(),
            click_count: count,
        });
        pump(cx);
    }
    wait(&ws, cx, "the entry in a tab", |w, _| w.nav.is_open(&target));
}

#[gpui::test]
fn a_filled_board_section_head_is_fixed_single_row_with_horizontal_preview(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    call(
        &lib,
        "entry_template.put",
        json!({
            "book": book,
            "template": {
                "id": "tpl-level-rich",
                "name": "带简介层级",
                "modules": [
                    {"id": "mod-prose", "kind": "prose", "name": "说明"},
                    {"id": "mod-kv", "kind": "kv", "name": "属性"}
                ]
            }
        }),
    );
    let rich_level = call(
        &lib,
        "entry.create",
        json!({
            "book": book,
            "parent": ids.manuscript,
            "level": true,
            "template": "tpl-level-rich",
            "title": "第三幕",
            "bodies": {
                "mod-prose": (1..=8)
                    .map(|n| format!("第{n}段：暴雨封锁了北岬的栈道，灯塔的雾笛每隔三分钟响起一次。"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (i, (k, v)) in [
        ("主视角", "林雾"),
        ("地点", "北岬灯塔"),
        ("季节", "深秋暴雨夜"),
        ("基调", "潮湿、克制、悬疑"),
    ]
    .into_iter()
    .enumerate()
    {
        call(
            &lib,
            "module.put_kv",
            json!({
                "book": book,
                "entry": rich_level,
                "module": "mod-kv",
                "row": {"id": format!("kv-{i}"), "key": k, "value": v}
            }),
        );
    }
    let child_a = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": rich_level, "template": "tpl-chapter", "title": "雾夜来信"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let long_title_level = call(
        &lib,
        "entry.create",
        json!({
            "book": book,
            "parent": ids.manuscript,
            "level": true,
            "template": "tpl-level-rich",
            "title": "第四幕：沿着长长堤岸一直走回旧码头却发现所有灯火都已熄灭的那一夜的完整编年记录",
            "bodies": {
                "mod-prose": "这是一段跟在超长层级标题右侧的横向说明摘要，应当仍然拥有可见宽度。"
            }
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": long_title_level, "template": "tpl-chapter", "title": "回声"}),
    );

    let (_ws, cx) = filled_board(cx, &lib, &book, &child_a);
    let preview_sel = |id: &str| leak(format!("v3-board-head-preview-{id}"));
    let title_sel = |id: &str| leak(format!("v3-board-head-title-{id}"));
    let below_sel = |id: &str| leak(format!("v3-board-head-below-{id}"));

    wait_until(cx, "headed level previews rendered", |cx| {
        cx.debug_bounds(preview_sel(&rich_level)).is_some()
            && cx.debug_bounds(preview_sel(&long_title_level)).is_some()
    });

    let bare_head = head(cx, &ids.act1).expect("plain act head");
    for level_id in [&rich_level, &long_title_level] {
        let h = head(cx, level_id).expect("rich level head");
        let title = cx.debug_bounds(title_sel(level_id)).expect("head title");
        let below = cx.debug_bounds(below_sel(level_id)).expect("head below");
        let preview = cx
            .debug_bounds(preview_sel(level_id))
            .expect("head horizontal preview");

        assert!(
            h.size.height <= px(48.0),
            "{level_id} head must stay single-row (<= 48px): {h:?}"
        );
        assert!(
            (h.size.height - bare_head.size.height).abs() < px(0.5),
            "{level_id} head height matches plain head: {h:?} vs {bare_head:?}"
        );
        assert!(
            preview.left() >= below.right() - px(0.5) && preview.left() >= title.right() - px(0.5),
            "{level_id} preview must sit horizontally right of title/below: title={title:?} below={below:?} preview={preview:?}"
        );
        assert!(
            preview.top() >= h.top() - px(0.5)
                && preview.bottom() <= h.bottom() + px(0.5)
                && preview.top() < below.bottom()
                && preview.bottom() > below.top()
                && preview.top() < title.bottom()
                && preview.bottom() > title.top(),
            "{level_id} preview must share the single-row vertical band: head={h:?} title={title:?} below={below:?} preview={preview:?}"
        );
        assert!(
            preview.right() <= h.right() + px(0.5) && preview.size.width > px(100.0),
            "{level_id} preview fits cleanly inside head without starvation: head={h:?} preview={preview:?}"
        );
    }
}

#[gpui::test]
fn an_embedded_level_display_and_the_page_never_scroll_at_once(cx: &mut TestAppContext) {
    use dr_shell::{pages::PageViewHost, v3::LevelHost};
    use gpui::{
        AppContext as _, InteractiveElement, IntoElement, ParentElement, Render, ScrollDelta,
        ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement, Styled, TouchPhase,
        WeakEntity, div,
    };

    struct OuterPage {
        outer: ScrollHandle,
        list_display: Entity<LevelDisplay>,
        board_display: Entity<LevelDisplay>,
    }

    impl Render for OuterPage {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .id("embedded-level-outer-page")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.outer)
                .child(div().h(px(40.0)).w_full())
                .child(div().w_full().child(self.list_display.clone()))
                .child(div().h(px(40.0)).w_full())
                .child(div().w_full().child(self.board_display.clone()))
                .child(div().h(px(1400.0)).w_full())
        }
    }

    let (_dir, lib, book_id) = seed();
    let list_level = call(
        &lib,
        "entry.create",
        json!({"book": book_id, "parent": null, "level": true, "template": "tpl-group", "title": "长子条目层"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for i in 1..=28 {
        call(
            &lib,
            "entry.create",
            json!({
                "book": book_id,
                "parent": list_level,
                "template": "tpl-chapter",
                "title": format!("子条目 {i:02}")
            }),
        );
    }
    let short_board_level = call(
        &lib,
        "entry.create",
        json!({"book": book_id, "parent": null, "level": true, "template": "tpl-group", "title": "短看板层"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.create",
        json!({"book": book_id, "parent": short_board_level, "template": "tpl-chapter", "title": "仅一张"}),
    );

    let snapshot = Rc::new(Book::load(&lib, &book_id).unwrap());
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
                book: Some(book_id.clone()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
    });

    let outer_handle = ScrollHandle::new();
    let outer_clone = outer_handle.clone();
    let list_host = LevelHost {
        page: PageViewHost {
            workspace: WeakEntity::new_invalid(),
            library: lib.clone(),
            book_id: book_id.clone(),
            book: snapshot.clone(),
        },
        level: list_level.clone(),
        surface: DisplaySurface::Page,
        second: false,
    };
    let board_host = LevelHost {
        page: PageViewHost {
            workspace: WeakEntity::new_invalid(),
            library: lib.clone(),
            book_id: book_id.clone(),
            book: snapshot,
        },
        level: short_board_level.clone(),
        surface: DisplaySurface::Page,
        second: false,
    };
    let (page, cx) = cx.add_window_view(move |_, cx| {
        let list_display = cx.new(|_| LevelDisplay::new(list_host, Display::List));
        let board_display = cx.new(|_| LevelDisplay::new(board_host, Display::Board));
        OuterPage {
            outer: outer_clone,
            list_display,
            board_display,
        }
    });
    cx.simulate_resize(size(px(900.0), px(1080.0)));
    for _ in 0..4 {
        pump(cx);
    }

    let list_sel = leak(format!("g2-embedded-scroll-{list_level}"));
    let sort_sel = leak(format!("g2-sort-scroll-{list_level}"));
    let board_sel = leak(format!("v3-board-Page-{short_board_level}"));
    let list_box = cx
        .debug_bounds(list_sel)
        .expect("embedded list scroll container drawn");
    let board_box = cx
        .debug_bounds(board_sel)
        .expect("embedded board scroll container drawn");

    let list_entity = page.read_with(cx, |p, _| p.list_display.clone());
    let inner_scroll = list_entity.read_with(cx, |d, _| d.scroll_state());
    let before_inner = inner_scroll.logical_scroll_top();
    assert_eq!(outer_handle.offset().y, px(0.0));

    for _ in 0..4 {
        cx.simulate_event(ScrollEvent {
            position: list_box.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-140.0))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        pump(cx);
    }
    let after_inner = inner_scroll.logical_scroll_top();
    assert!(
        after_inner.item_ix > before_inner.item_ix
            || after_inner.offset_in_item > before_inner.offset_in_item,
        "inner child entries list must scroll: before={before_inner:?} after={after_inner:?}"
    );
    assert_eq!(
        outer_handle.offset().y,
        px(0.0),
        "scrolling inside embedded child entries list must not bleed into outer page"
    );

    // Neither the row that sorts them nor a board with one card has anywhere
    // to go up or down: the wheel is the page's. What goes sideways is not.
    let mut outer = px(0.0);
    for (over, delta, moves) in [
        (sort_sel, point(px(0.0), px(-20.0)), true),
        (sort_sel, point(px(-20.0), px(0.0)), false),
        (board_sel, point(px(0.0), px(-20.0)), true),
        (board_sel, point(px(-40.0), px(-10.0)), false),
    ] {
        for (delta, touch_phase) in [
            (point(px(0.0), px(0.0)), TouchPhase::Started),
            (delta, TouchPhase::Moved),
        ] {
            let position = cx.debug_bounds(over).unwrap().center();
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(delta),
                modifiers: Modifiers::default(),
                touch_phase,
                source: ScrollSource::Pointer,
            });
            pump(cx);
        }
        if moves {
            outer += delta.y;
        }
        assert_eq!(outer_handle.offset().y, outer, "{over} {delta:?}");
    }

    cx.simulate_event(ScrollEvent {
        position: point(board_box.center().x, board_box.bottom() + px(30.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-160.0))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    pump(cx);
    assert!(
        outer_handle.offset().y < px(0.0),
        "outer page must still scroll when pointer is outside embedded LevelDisplay"
    );
}

#[gpui::test]
fn left_sidebar_toggle_all_tracks_expanded_state_and_reacts_to_single_fold(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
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
    let people_tab = call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": people}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (ws, cx) = open(cx, &lib, &book);
    let sb = sidebar(&ws, cx);
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    pump(cx);
    pump(cx);

    assert!(
        cx.debug_bounds("v3-collapse-all").is_some(),
        "left sidebar utility strip renders v3-collapse-all"
    );
    let tree = tree_of(&ws, cx).unwrap();
    // Default is all expanded: has foldable levels and any_expanded is true.
    let initial = tree.read_with(cx, |t, _| t.collapse_all_state());
    assert!(initial.has_foldable);
    assert!(initial.any_expanded);

    // Clicking the header button collapses all foldable levels.
    let btn = cx.debug_bounds("v3-collapse-all").unwrap().center();
    cx.simulate_click(btn, Modifiers::none());
    pump(cx);
    pump(cx);
    let collapsed = tree.read_with(cx, |t, _| t.collapse_all_state());
    assert!(collapsed.has_foldable);
    assert!(
        !collapsed.any_expanded,
        "clicking v3-collapse-all collapses every foldable level"
    );

    // Expanding one level directly notifies Sidebar and flips any_expanded back to true.
    tree.update(cx, |t, cx| t.toggle(&ids.manuscript, cx));
    pump(cx);
    pump(cx);
    let partial = tree.read_with(cx, |t, _| t.collapse_all_state());
    assert!(partial.has_foldable);
    assert!(partial.any_expanded);

    // Clicking v3-collapse-all again collapses the single expanded level.
    let btn = cx.debug_bounds("v3-collapse-all").unwrap().center();
    cx.simulate_click(btn, Modifiers::none());
    pump(cx);
    pump(cx);
    assert!(!tree.read_with(cx, |t, _| t.collapse_all_state().any_expanded));

    // Clicking once more expands all levels back.
    let btn = cx.debug_bounds("v3-collapse-all").unwrap().center();
    cx.simulate_click(btn, Modifiers::none());
    pump(cx);
    pump(cx);
    assert!(tree.read_with(cx, |t, _| t.collapse_all_state().any_expanded));

    // Switching to a flat tab with only leaf entries reports has_foldable = false.
    sb.update(cx, |s, cx| s.select(&people_tab, cx));
    pump(cx);
    pump(cx);
    let flat_tree = tree_of(&ws, cx).unwrap();
    let flat_state = flat_tree.read_with(cx, |t, _| t.collapse_all_state());
    assert!(!flat_state.has_foldable);
    assert!(!flat_state.any_expanded);
}

/// WIN-019: another book and back, and the list was at its top again.
#[gpui::test]
fn the_list_is_where_it_was_when_the_book_comes_back(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let other = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED + 1,
    )
    .unwrap();
    other.write_to(lib.library()).unwrap();
    let other = other.books[0].book_id().to_string();
    assert_ne!(other, book);
    let (ws, cx) = open(cx, &lib, &book);
    for display in [Display::Compact, Display::List] {
        let sb = sidebar(&ws, cx);
        sb.update(cx, |s, cx| {
            s.select("tab-all", cx);
            s.choose_unfilled_layout(
                match display {
                    Display::List => UnfilledLayout::List,
                    _ => UnfilledLayout::Compact,
                },
                cx,
            )
        });
        drop(sb);
        shown_as(&ws, cx, display);
        let tree = tree_of(&ws, cx).unwrap();
        let (row, folded) = tree.update(cx, |tree, cx| {
            assert!(tree.rows.len() > 8, "{display:?}: {}", tree.rows.len());
            tree.scroll_state().scroll_to(gpui::ListOffset {
                item_ix: 4,
                offset_in_item: px(3.0),
            });
            cx.notify();
            (tree.rows[4].clone(), tree.folded.clone())
        });
        pump(cx);
        drop(tree);
        for id in [&other, &book] {
            ws.update_in(cx, |ws, window, cx| ws.open_book(id, window, cx));
            wait(&ws, cx, "the book", |ws, _| {
                ws.book_id == *id && ws.book.v3().is_some()
            });
            sidebar(&ws, cx);
        }
        shown_as(&ws, cx, display);
        let tree = tree_of(&ws, cx).expect("the list");
        tree.read_with(cx, |tree, _| {
            let at = tree.scroll_state().logical_scroll_top();
            assert_eq!(tree.rows[at.item_ix], row, "{display:?}");
            assert_eq!(at.offset_in_item, px(3.0));
            assert_eq!(tree.folded, folded);
        });
    }
}

/// WIN-019: and with the column split, each half where it was.
#[gpui::test]
fn each_half_of_a_split_column_is_where_it_was(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let other = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED + 1,
    )
    .unwrap();
    other.write_to(lib.library()).unwrap();
    let other = other.books[0].book_id().to_string();
    let (ws, cx) = open(cx, &lib, &book);
    let halves = |cx: &mut VisualTestContext| {
        sidebar(&ws, cx);
        ws.update(cx, |ws, cx| {
            ws.left.width = 1000.0;
            cx.notify();
        });
        wait(&ws, cx, "both halves", |ws, _| {
            ws.v3_sidebar.is_some() && ws.v3_sidebar_secondary.is_some()
        });
        let both = ws.read_with(cx, |ws, _| {
            [&ws.v3_sidebar, &ws.v3_sidebar_secondary].map(|half| half.clone().unwrap())
        });
        for half in &both {
            half.update(cx, |half, cx| {
                half.select("tab-all", cx);
                half.choose_unfilled_layout(UnfilledLayout::List, cx);
            });
        }
        let list = |half: &Entity<dr_shell::v3::sidebar::Sidebar>, cx: &App| {
            let view = half.read(cx).shown_display()?;
            view.downcast::<LevelDisplay>().ok()
        };
        wait_until(cx, "each half's list", |cx| {
            cx.read(|cx| {
                both.iter()
                    .all(|half| list(half, cx).is_some_and(|l| l.read(cx).display == Display::List))
            })
        });
        for _ in 0..4 {
            pump(cx);
        }
        cx.read(|cx| both.map(|half| list(&half, cx).unwrap()))
    };
    let lists = halves(cx);
    for (list, item_ix) in lists.iter().zip([4, 2]) {
        list.update(cx, |list, cx| {
            list.scroll_state().scroll_to(gpui::ListOffset {
                item_ix,
                offset_in_item: px(3.0),
            });
            cx.notify();
        });
    }
    pump(cx);
    drop(lists);
    // Twice: what was taken back is left again.
    for _ in 0..2 {
        for id in [&other, &book] {
            ws.update_in(cx, |ws, window, cx| ws.open_book(id, window, cx));
            wait(&ws, cx, "the book", |ws, _| {
                ws.book_id == *id && ws.book.v3().is_some()
            });
            halves(cx);
        }
        let at = halves(cx).map(|list| {
            list.read_with(cx, |list, _| {
                list.scroll_state().logical_scroll_top().item_ix
            })
        });
        assert_eq!(at, [4, 2]);
    }
}
