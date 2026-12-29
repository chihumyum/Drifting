//! UP (visual polish): a grid tile is drawn wide enough for its name.
use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as Shell};
use dr_view_elements::panel::v3::LevelDisplay;
use dr_workspace::{Actor, Workspace};
use gpui::{App, Entity, TestAppContext, VisualTestContext, px, size};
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

/// At the largest interface size: the old least width fell furthest short
/// of a CJK name there.
fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    open_at(cx, lib, book, "largest")
}

fn open_at<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
    text_size: &str,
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
            {
                let mut settings = SettingsFile::in_memory();
                settings
                    .set(
                        dr_shell::settings::registry::TEXT_SIZE,
                        text_size.into(),
                        None,
                    )
                    .unwrap();
                settings
            },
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

/// A grid tile is drawn wide enough for its name at a full em a character
/// (the CJK advance of the interface's faces). Its least width counted
/// 12.5px a character, short of the interface's body size, and 「周记面馆」
/// was cut to 「周记…」 with room beside it. At the largest size and with a
/// wide column (several tiles to a line, so what a line has left over cannot
/// make up the shortfall) the old width leaves a six-character name short.
#[gpui::test]
fn a_grid_tile_is_drawn_wide_enough_for_its_name(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let snapshot = dr_shell::book::Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    let people = v
        .entries
        .iter()
        .find(|e| e.title == "人物")
        .unwrap()
        .id
        .clone();
    // Six characters each, all different (auto-link names are unique).
    let names = [
        "广播站录音带",
        "旧火柴厂仓库",
        "县档案馆二楼",
        "怀山钟表铺子",
        "青梅镇老钟楼",
        "周记面馆后门",
        "镇广播站楼上",
        "河埠头石阶下",
        "十七张修理单",
        "刻字的旧怀表",
        "四点十七分钟",
        "九三年的大水",
    ];
    let mut tiles = v.levels[&people].children.clone();
    for i in 0..6 {
        tiles.push(
            call(
                &lib,
                "entry.create",
                json!({"book": book, "parent": people, "template": "tpl-character", "title": format!("合成人物{i}")}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    assert!(tiles.len() <= names.len());
    for (tile, name) in tiles.iter().zip(names) {
        call(
            &lib,
            "entry.update",
            json!({"book": book, "id": tile, "title": name}),
        );
    }
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": people}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    ws.update(cx, |w, cx| {
        w.left.width = 600.0;
        cx.notify();
    });
    tab(&ws, cx, Some(&people));
    let body = dr_ui::tokens::TypeScale::at(dr_ui::tokens::TextSize::Largest).body;
    let needed = px(6.0 * body);
    for (tile, name) in tiles.iter().zip(names) {
        let selector: &'static str = Box::leak(format!("g2-tile-name-{tile}").into_boxed_str());
        wait_until(cx, "the tile drawn", |cx| {
            cx.debug_bounds(selector).is_some()
        });
        let drawn = cx.debug_bounds(selector).unwrap();
        assert!(
            drawn.size.width >= needed,
            "{name} has {:?} to be drawn in, needs {needed:?}",
            drawn.size.width
        );
    }
}

/// A passage pasted where a name goes does not take the whole column: its tile
/// stops after a few lines.
#[gpui::test]
fn a_passage_for_a_name_does_not_fill_the_compact_index(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let snapshot = dr_shell::book::Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    let people = v.entries.iter().find(|e| e.title == "人物").unwrap();
    let people = people.id.clone();
    let tile = v.levels[&people].children[0].clone();
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": tile, "title": "一段误贴进来的话。".repeat(300)}),
    );
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": people}}),
    );
    let (ws, cx) = open(cx, &lib, &book);
    tab(&ws, cx, Some(&people));
    let selector: &'static str = Box::leak(format!("g2-tile-name-{tile}").into_boxed_str());
    wait_until(cx, "the tile drawn", |cx| {
        cx.debug_bounds(selector).is_some()
    });
    let drawn = cx.debug_bounds(selector).unwrap();
    assert!(
        drawn.size.height > px(60.0) && drawn.size.height < px(240.0),
        "{drawn:?}"
    );
}

/// 2026-12-05, the author (r1205, 已定 1, 0.1's way): a compact index tile
/// is as wide as its name asks (up to 172), as many to a line as fit, and
/// every line's tiles, the last line's too, stretch to fill it. (Until then,
/// kernel-v5 §15 item 50, P4 甲: the tiles stood in columns of one width and
/// a short last line kept to them.)
#[gpui::test]
fn the_compact_indexs_tiles_go_by_their_names_and_fill_each_line(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let snapshot = dr_shell::book::Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    let people = v
        .entries
        .iter()
        .find(|e| e.title == "人物")
        .unwrap()
        .id
        .clone();
    // Names of different lengths, all different (auto-link names are
    // unique).
    let names = [
        "钟楼",
        "周记面馆",
        "县档案馆",
        "怀表",
        "镇广播站",
        "河埠",
        "火柴厂",
    ];
    let mut tiles = v.levels[&people].children.clone();
    assert!(tiles.len() <= names.len());
    while tiles.len() < names.len() {
        tiles.push(
            call(
                &lib,
                "entry.create",
                json!({"book": book, "parent": people, "template": "tpl-character", "title": format!("合成{}", tiles.len())}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    for (tile, name) in tiles.iter().zip(names) {
        call(
            &lib,
            "entry.update",
            json!({"book": book, "id": tile, "title": name}),
        );
    }
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": people}}),
    );
    let (ws, cx) = open_at(cx, &lib, &book, "standard");
    tab(&ws, cx, Some(&people));
    let selectors: Vec<&'static str> = tiles
        .iter()
        .map(|tile| &*Box::leak(format!("g2-tile-name-{tile}").into_boxed_str()))
        .collect();
    let mut counts = Vec::new();
    for width in [600.0, 280.0, 600.0] {
        ws.update(cx, |w, cx| {
            w.left.width = width;
            cx.notify();
        });
        wait_until(cx, "the tiles drawn after resizing", |cx| {
            selectors.iter().all(|s| cx.debug_bounds(s).is_some())
        });
        // Reflow follows the real list body; let the deferred measurement
        // and the virtual list's new rows both reach paint.
        for _ in 0..4 {
            pump(cx);
        }
        let bounds: Vec<_> = selectors
            .iter()
            .map(|s| cx.debug_bounds(s).unwrap())
            .collect();
        let first_line = bounds
            .iter()
            .filter(|b| b.origin.y == bounds[0].origin.y)
            .count();
        counts.push(first_line);
        // On one line, a longer name has the wider tile.
        let line: Vec<(usize, f32)> = (0..first_line)
            .map(|i| (names[i].chars().count(), f32::from(bounds[i].size.width)))
            .collect();
        for (a, wa) in &line {
            for (b, wb) in &line {
                if a > b {
                    assert!(wa > wb, "a longer name, a wider tile at {width}: {line:?}");
                }
            }
        }
        // Each line, the last one too, reaches the same right edge.
        let mut ends: Vec<f32> = Vec::new();
        for (i, b) in bounds.iter().enumerate() {
            let next_on_line = bounds.get(i + 1).is_some_and(|n| n.origin.y == b.origin.y);
            if !next_on_line {
                ends.push(f32::from(b.right()));
            }
        }
        assert!(ends.len() >= 2, "more than one line at {width}: {bounds:?}");
        assert!(
            ends.iter().all(|e| (e - ends[0]).abs() <= 0.5),
            "every line filled to one edge at {width}: {ends:?}"
        );
    }
    assert!(
        counts[0] >= 4,
        "a 600px column can fit at least four of these names: {counts:?}"
    );
    assert!(
        (2..counts[0]).contains(&counts[1]),
        "the narrowest column holds fewer, still two or more: {counts:?}"
    );
    assert_eq!(
        counts[2], counts[0],
        "growing again restores the lines: {counts:?}"
    );
}

/// 2026-12-05, the author: unfilled, every Tab is the compact index,
/// whatever its entry's `display` says. A level the entries holding none
/// live in is a sand frame, its name set into the top edge; what lives
/// under it are name tiles side by side inside it. (Until then a grid's Tab
/// opened on the grid, its own entries a tile each, the level among them;
/// an island Tab on the compact index without frames.)
///
/// 2026-12-06 作者定：the column as it usually is has 「列表 | 紧凑」 again,
/// and a Tab opens on the one its entry's `display` gives — a list on the
/// list, a grid or an island on the compact index. Either way the entry
/// settings themselves are left alone.
#[gpui::test]
fn every_display_opens_on_the_compact_index_unfilled(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let parent = call(
        &lib,
        "entry.create",
        json!({"book": book, "template": "tpl-group", "title": "合成索引", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let group = call(&lib, "entry.create", json!({"book": book, "parent": parent, "template": "tpl-group", "title": "合成分类", "level": true}))["id"].as_str().unwrap().to_owned();
    let mut members = Vec::new();
    for title in ["钟楼", "周记面馆", "怀表"] {
        members.push(
            call(
                &lib,
                "entry.create",
                json!({"book": book, "parent": group, "template": "tpl-character", "title": title}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": parent, "overrides": {"display": "grid"}}),
    );
    call(
        &lib,
        "tab.put",
        json!({"book": book, "mount": {"kind": "entry", "entry": parent}}),
    );
    let (ws, cx) = open_at(cx, &lib, &book, "standard");
    ws.update(cx, |w, cx| {
        w.left.width = 600.0;
        cx.notify();
    });
    tab(&ws, cx, Some(&parent));
    let group_tile: &'static str = Box::leak(format!("g2-tile-name-{group}").into_boxed_str());
    let group_legend: &'static str = Box::leak(format!("v3-legend-{group}").into_boxed_str());
    let member_tiles: Vec<&'static str> = members
        .iter()
        .map(|id| &*Box::leak(format!("g2-tile-name-{id}").into_boxed_str()))
        .collect();
    // A list row's key is its path under the Tab's own level.
    let member_rows: Vec<&'static str> = members
        .iter()
        .map(|id| &*Box::leak(format!("kb-row-{parent}/{group}/{id}").into_boxed_str()))
        .collect();
    use dr_view_elements::panel::v3::Display;
    for display in ["grid", "list", "island"] {
        if display != "grid" {
            call(
                &lib,
                "entry.update",
                json!({"book": book, "id": parent, "overrides": {"display": display}}),
            );
        }
        wait(&ws, cx, "the stored display", |w, _| {
            w.book
                .v3()
                .is_some_and(|v| v.levels[&parent].settings.display == display)
        });
        let want = if display == "list" {
            Display::List
        } else {
            Display::Compact
        };
        wait_until(cx, "the Tab's display", |cx| {
            tree_of(&ws, cx).is_some_and(|t| t.read_with(cx, |t, _| t.display) == want)
        });
        for _ in 0..4 {
            pump(cx);
        }
        if want == Display::List {
            // The list: a row each, no frame and no legend.
            wait_until(cx, "the names under the level", |cx| {
                member_rows.iter().all(|s| cx.debug_bounds(s).is_some())
            });
            assert!(
                cx.debug_bounds(group_legend).is_none(),
                "the list frames nothing"
            );
            let first = cx.debug_bounds(member_rows[0]).unwrap();
            let second = cx.debug_bounds(member_rows[1]).unwrap();
            assert!(second.origin.y > first.origin.y, "one under the other");
            assert_eq!(first.origin.x, second.origin.x, "the same indent");
        } else {
            // The level a frame, its name the legend; what lives under it
            // name tiles side by side inside the frame.
            wait_until(cx, "the names under the level", |cx| {
                member_tiles.iter().all(|s| cx.debug_bounds(s).is_some())
            });
            assert!(
                cx.debug_bounds(group_tile).is_none(),
                "the level is no tile"
            );
            let legend = cx
                .debug_bounds(group_legend)
                .expect("the level's name in its frame's top edge");
            let first = cx.debug_bounds(member_tiles[0]).unwrap();
            let second = cx.debug_bounds(member_tiles[1]).unwrap();
            assert_eq!(first.origin.y, second.origin.y, "side by side");
            assert!(second.origin.x > first.origin.x);
            assert!(first.origin.y > legend.origin.y, "under the legend");
            assert!(
                first.origin.x > legend.origin.x,
                "inside the frame: {first:?} {legend:?}"
            );
        }
        assert_eq!(
            dr_shell::book::Book::load(&lib, &book)
                .unwrap()
                .v3()
                .unwrap()
                .levels[&parent]
                .settings
                .display,
            display
        );
    }
}
