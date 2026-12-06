//! r1205 B2 (the author, 2026-12-05, 「都按推荐」 to the left-column
//! prototype's question 5): a board card is its title line and, under a
//! hairline, its entry's page as a card draws it — the page's modules in
//! their order, one block after another, only what is filled, the whole
//! card cut at 280 with its last stretch fading out. A card has no floor:
//! an entry with only a name is its title line alone. What a block looks
//! like follows the module's kind and, for a module of the author's own,
//! its own 一块 box tree ([`dr_view_module_look::card`]); nothing here
//! reads the entry's template or what the entry is for.

use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell, v3::tab_fill::FillLayout,
    workspace::FillPlace,
};
use dr_view_elements::panel::v3::{CARD_CAP, CardPreviews, Part, PreviewValue, board_columns};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{App, Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const MAGIC: &str = include_str!("../../dr-testkit/fixtures/modules/magic-rule.driftingmodule");

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn id_of(v: Value) -> String {
    v["id"].as_str().expect("an id").to_owned()
}

/// A book of sample cards: one level 「样张」 with a card for each kind of
/// block, an empty one, an overfull one and one with a long name.
struct Sample {
    _dir: tempfile::TempDir,
    lib: Workspace,
    book: String,
    level: String,
    /// A template without a module at all: the title line alone.
    bare: String,
    /// Every module of 「档案」, none of them filled.
    blank: String,
    /// More prose than a card holds.
    long: String,
    /// Prose, fields, key/value, patches and a plot grid, with pictures.
    rich: String,
    /// A module of the author's own (the magic-rule sample).
    own: String,
    /// Not a level, but entries hang on it.
    host: String,
    /// A name that does not fit one line.
    wordy: String,
}

fn sample() -> Sample {
    let dir = tempfile::tempdir().unwrap();
    let lib =
        dr_store::Library::open(dir.path().join("lib"), library_options("0.2.0-dev")).unwrap();
    let lib = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = id_of(call(&lib, "project.create", json!({"name": "卡片样张"})));

    // A picture of the book's own: the fields module and the media module
    // both show it.
    let png = dr_testkit::media::png(24, 16);
    let path = dir.path().join("立绘.png");
    std::fs::write(&path, &png).unwrap();
    let asset = dr_model::id::new_uuid_v7();
    let source = lib
        .library()
        .import_asset(&dr_store::asset::SourceImport {
            book_id: &book,
            asset_id: &asset,
            source: &path,
            mime: "image/png",
            ext: "png",
            dimensions: Some((24, 16)),
            limit: dr_store::asset::MAX_COPY_BYTES,
        })
        .unwrap();
    call(
        &lib,
        "asset.put",
        json!({"book": book, "id": asset, "name": "立绘.png", "kind": "image",
               "mime": "image/png", "size": source.size, "sha256": source.sha256,
               "width": 24, "height": 16}),
    );

    let module = id_of(call(
        &lib,
        "custom_module.create",
        json!({"value": serde_json::from_str::<Value>(MAGIC).unwrap()}),
    ));
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-bare", "name": "白卡", "modules": []}}),
    );
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-rich", "name": "档案", "modules": [
            {"id": "mod-prose", "kind": "prose", "name": "正文"},
            {"id": "mod-fields", "kind": "fields", "name": "属性",
             "config": {"color_field": "shade", "defs": [
                {"id": "role", "pos": "a0", "name": "身份", "field_type": "text"},
                {"id": "age", "pos": "a1", "name": "年龄", "field_type": "number"},
                {"id": "alive", "pos": "a2", "name": "在场", "field_type": "toggle"},
                {"id": "aliases", "pos": "a3", "name": "别称", "field_type": "aliases"},
                {"id": "shade", "pos": "a4", "name": "颜色", "field_type": "text"},
                {"id": "avatar", "pos": "a5", "name": "肖像", "field_type": "image"},
                {"id": "note", "pos": "a6", "name": "备注", "field_type": "text"}
            ]}},
            {"id": "mod-kv", "kind": "kv", "name": "补充"},
            {"id": "mod-patches", "kind": "patches", "name": "补丁"},
            {"id": "mod-grid", "kind": "plot_grid", "name": "阶段"},
            {"id": "mod-media", "kind": "media", "name": "附件"}
        ]}}),
    );
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-own", "name": "我的模块", "modules": [
            {"id": "mod-c", "kind": "custom", "name": "魔法规则", "config": {"module": module}}
        ]}}),
    );
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-host", "name": "收条目的", "modules": [
            {"id": "mod-members", "kind": "members", "name": "挂在这里的条目"}
        ]}}),
    );

    let level = id_of(call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": null, "level": true, "title": "样张"}),
    ));
    let make = |title: &str, template: &str, bodies: Value| {
        id_of(call(
            &lib,
            "entry.create",
            json!({"book": book, "parent": level, "title": title,
                   "template": template, "bodies": bodies}),
        ))
    };
    let bare = make("只有名字", "tpl-bare", json!({}));
    let blank = make("空模块", "tpl-rich", json!({}));
    let wordy = make(
        "名字长得一行放不下的那个条目，它的名字就该整个折到第二行去，末尾不加省略号",
        "tpl-bare",
        json!({}),
    );
    let long = make(
        "长正文",
        "tpl-rich",
        json!({"mod-prose": (1..=14)
            .map(|n| format!("第{n}段：雨一直下，灯塔的光扫过海面，守塔人把名字写在玻璃上。"))
            .collect::<Vec<_>>()
            .join("\n")}),
    );
    let rich = make(
        "档案卡",
        "tpl-rich",
        json!({"mod-prose": "她在北岬守了十一年。\n没有人来接她的班。"}),
    );
    let own = make("风之规", "tpl-own", json!({}));
    let host = make("主线", "tpl-host", json!({}));
    let hung = make("挂着的那一章", "tpl-bare", json!({}));

    // 档案卡: some of each module, and fields left empty on purpose.
    for (field, value) in [
        ("role", json!("守塔人")),
        ("alive", json!(true)),
        ("aliases", json!(["老林", "林姐"])),
        ("shade", json!("#3366cc")),
        ("avatar", json!(asset)),
    ] {
        call(
            &lib,
            "module.set_field",
            json!({"book": book, "entry": rich, "module": "mod-fields",
                   "field": field, "value": value}),
        );
    }
    call(
        &lib,
        "module.put_kv",
        json!({"book": book, "entry": rich, "module": "mod-kv",
               "row": {"id": "kv-1", "key": "惯用手", "value": "左手"}}),
    );
    call(
        &lib,
        "module.put_kv",
        json!({"book": book, "entry": rich, "module": "mod-kv",
               "row": {"id": "kv-2", "key": "空的", "value": "  "}}),
    );
    call(
        &lib,
        "module.put_patch",
        json!({"book": book, "entry": rich, "module": "mod-patches",
               "title": "手腕旧伤", "body": "与十年前台风夜有关。"}),
    );
    call(
        &lib,
        "module.put_grid",
        json!({"book": book, "entry": rich, "module": "mod-grid", "grid": {
            "cell_w": 180, "cell_h": 120,
            "rows": [{"id": "r1", "pos": "a0", "label": "雾夜"},
                     {"id": "r2", "pos": "a1", "label": "空的一行"}],
            "columns": [{"id": "c1", "pos": "a0", "label": "行动"},
                        {"id": "c2", "pos": "a1", "label": "没写"}],
            "cells": [{"row": "r1", "column": "c1", "text": "登塔守灯"}]
        }}),
    );
    call(
        &lib,
        "module.put_media",
        json!({"book": book, "entry": rich, "module": "mod-media",
               "item": {"id": "m-1", "asset": asset, "caption": "北岬调令"}}),
    );

    // 风之规: two of the module's blocks filled, the rest left alone.
    for (block, value) in [
        ("school", json!("风")),
        ("rules", json!("只在起雾的夜里有效。")),
    ] {
        call(
            &lib,
            "module.set_custom_value",
            json!({"book": book, "entry": own, "module": "mod-c",
                   "path": [], "block": block, "value": value}),
        );
    }

    // 主线 is no level, but it takes entries that live elsewhere.
    call(
        &lib,
        "entry.update",
        json!({"book": book, "id": host, "overrides": {"accept": true}}),
    );
    call(
        &lib,
        "membership.add",
        json!({"book": book, "host": host, "member": hung}),
    );

    Sample {
        _dir: dir,
        lib,
        book,
        level,
        bare,
        blank,
        long,
        rich,
        own,
        host,
        wordy,
    }
}

fn open<'a>(cx: &'a mut TestAppContext, s: &Sample) -> (Entity<Shell>, &'a mut VisualTestContext) {
    open_book(cx, &s.lib, &s.book)
}

fn open_book<'a>(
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
    vcx.simulate_resize(size(px(1280.0), px(1000.0)));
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

fn leak(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(leak(selector))
}

fn card(cx: &mut VisualTestContext, id: &str) -> Option<Bounds<Pixels>> {
    bounds(cx, format!("v3-board-card-{id}"))
}
fn name_line(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    bounds(cx, format!("v3-board-card-name-{id}")).expect("a card's title line")
}
/// A card's `n`th block, when it is drawn.
fn block(cx: &mut VisualTestContext, id: &str, n: usize, kind: &str) -> Option<Bounds<Pixels>> {
    bounds(cx, format!("v3-board-part-{id}-{n}-{kind}"))
}

/// What a card draws for `id`, as the previews were last read.
fn parts(cx: &mut VisualTestContext, id: &str) -> Vec<Part> {
    let id = id.to_owned();
    cx.update(|_, cx| {
        CardPreviews::of(cx, &id)
            .map(|p| p.parts.clone())
            .unwrap_or_default()
    })
}

/// The left column on 「全部」, filled: its board.
fn fill_all(ws: &Entity<Shell>, cx: &mut VisualTestContext) {
    if !ws.read_with(cx, |w, _| w.left.open) {
        ws.update_in(cx, |w, window, cx| w.toggle_left(window, cx));
    }
    wait(ws, cx, "the left column", |w, _| {
        w.v3_sidebar.is_some() && w.left.shown() >= 1.0
    });
    let sb = ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap());
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    ws.update_in(cx, |w, window, cx| {
        w.enter_fill(FillPlace::Left, window, cx)
    });
    wait(ws, cx, "filled", |w, _| {
        w.is_filled(FillPlace::Left) && w.fill_progress(FillPlace::Left) >= 1.0
    });
    assert_eq!(
        sb.read_with(cx, |s, cx| s.state(cx)["fillLayout"].clone()),
        json!(FillLayout::Board),
        "「全部」 fills as its board"
    );
}

/// The 「样张」 level filled as its board, every card laid out and its
/// preview read.
fn filled<'a>(
    cx: &'a mut TestAppContext,
    s: &Sample,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (ws, cx) = open(cx, s);
    fill_all(&ws, cx);
    let (rich, long, level) = (s.rich.clone(), s.long.clone(), s.level.clone());
    let short = [s.bare.clone(), s.blank.clone(), s.wordy.clone()];
    wait_until(cx, "the cards laid out at their own heights", |cx| {
        let (Some(at), Some(within)) = (
            card(cx, &rich),
            bounds(cx, format!("v3-board-section-{level}")),
        ) else {
            return false;
        };
        let (_, width) = board_columns(f32::from(within.size.width));
        // Until a card is measured it stands as tall as the cap: the ones
        // with nothing in them going short, and the overfull one being cut,
        // say every card was measured.
        (f32::from(at.size.width) - width).abs() < 0.5
            && !parts(cx, &rich).is_empty()
            && short
                .iter()
                .all(|id| card(cx, id).is_some_and(|b| b.size.height < px(100.0)))
            && bounds(cx, format!("v3-board-fade-{long}")).is_some()
    });
    (ws, cx)
}

/// A card is its title line and its entry's blocks: an entry with nothing
/// in it is the title line alone (no floor, no hairline, no preview), and a
/// module or a field with nothing in it is not drawn at all.
#[gpui::test]
fn a_card_is_its_title_line_and_only_what_is_filled(cx: &mut TestAppContext) {
    let s = sample();
    let (_ws, cx) = filled(cx, &s);

    // Nothing to show: the title line alone.
    for empty in [&s.bare, &s.blank] {
        assert_eq!(parts(cx, empty), Vec::new(), "{empty}");
        let at = card(cx, empty).expect("a card");
        let line = name_line(cx, empty);
        assert!(
            f32::from(at.size.height - line.size.height) <= 3.0,
            "the title line and its edge: {at:?} {line:?}"
        );
        assert!(
            bounds(cx, format!("v3-board-preview-{empty}")).is_none(),
            "no preview area at all: {empty}"
        );
        assert!(bounds(cx, format!("v3-board-fade-{empty}")).is_none());
    }

    // 档案卡: a block for each module with something in it, in the page's
    // order, and nothing for a field, a row, a plot row or a column that
    // was left empty.
    let parts = parts(cx, &s.rich);
    let kinds: Vec<&str> = parts.iter().map(Part::kind).collect();
    assert_eq!(
        kinds,
        ["prose", "rows", "rows", "patches", "plot", "pictures"],
        "{parts:?}"
    );
    let Part::Prose { paragraphs, .. } = &parts[0] else {
        unreachable!()
    };
    assert_eq!(paragraphs.len(), 2, "both paragraphs, headings and all");
    let Part::Rows(fields) = &parts[1] else {
        unreachable!()
    };
    let named: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        named,
        ["身份", "在场", "别称", "颜色", "肖像"],
        "the author's own order (`pos`), 年龄 and 备注 never filled: {fields:?}"
    );
    assert!(matches!(fields[1].1, PreviewValue::Seal(true)));
    assert!(
        matches!(&fields[2].1, PreviewValue::Text(t) if t == "老林、林姐"),
        "{:?}",
        fields[2].1
    );
    assert!(matches!(fields[3].1, PreviewValue::Swatch(_)));
    assert!(
        matches!(&fields[4].1, PreviewValue::Picture(p)
            if p.path.is_some() && p.ratio == Some(1.5)),
        "the picture's file and its proportions: {:?}",
        fields[4].1
    );
    let Part::Rows(kv) = &parts[2] else {
        unreachable!()
    };
    assert_eq!(kv.len(), 1, "the blank row is not drawn: {kv:?}");
    let Part::Plot { rows, .. } = &parts[4] else {
        unreachable!()
    };
    assert_eq!(rows.len(), 1, "only the row with a cell: {rows:?}");
    assert_eq!(rows[0].1.len(), 1, "only the column with words");
    let Part::Pictures(pics) = &parts[5] else {
        unreachable!()
    };
    assert_eq!(pics.len(), 1);
    assert!(pics[0].path.is_some() && pics[0].ratio == Some(1.5));

    // Each of them is drawn, one under another, inside the card.
    let at = card(cx, &s.rich).expect("the card");
    let mut last = name_line(cx, &s.rich).bottom();
    for (n, kind) in kinds.iter().enumerate() {
        let block = block(cx, &s.rich, n, kind)
            .unwrap_or_else(|| panic!("the {kind} block ({n}) is drawn"));
        assert!(block.top() >= last - px(0.5), "{kind}: {block:?}");
        assert!(block.size.height > px(0.0), "{kind} has a height");
        assert!(
            block.left() >= at.left() && block.right() <= at.right() + px(0.5),
            "{kind} inside the card: {block:?} {at:?}"
        );
        last = block.bottom();
    }
    assert!(
        at.size.height > px(80.0),
        "taller than a title line: {at:?}"
    );
}

/// A card is cut at 280 and its last stretch fades out; a card with less in
/// it is as tall as it needs. A long name wraps whole, with no 「…」.
#[gpui::test]
fn a_card_is_cut_at_its_cap_and_a_long_name_wraps(cx: &mut TestAppContext) {
    let s = sample();
    let (_ws, cx) = filled(cx, &s);

    let long = card(cx, &s.long).expect("the long card");
    assert!(
        (f32::from(long.size.height) - CARD_CAP).abs() < 0.5,
        "cut at the cap: {long:?}"
    );
    assert!(
        bounds(cx, format!("v3-board-fade-{}", s.long)).is_some(),
        "the last stretch fades out"
    );
    // It read more than it draws, and stopped reading long before the end.
    let parts = parts(cx, &s.long);
    let Some(Part::Prose { paragraphs, .. }) = parts.first() else {
        panic!("{parts:?}")
    };
    assert!(
        (4..=14).contains(&paragraphs.len()),
        "enough to fill the card, not the whole chapter: {}",
        paragraphs.len()
    );

    // 档案卡 has less in it: no cut, no fade.
    let rich = card(cx, &s.rich).expect("the card");
    assert!(f32::from(rich.size.height) <= CARD_CAP + 0.5, "{rich:?}");
    if f32::from(rich.size.height) < CARD_CAP - 0.5 {
        assert!(bounds(cx, format!("v3-board-fade-{}", s.rich)).is_none());
    }

    // A name too long for one line wraps, and the card grows with it.
    let (short, wordy) = (name_line(cx, &s.bare), name_line(cx, &s.wordy));
    assert!(
        wordy.size.height > short.size.height * 1.5,
        "wrapped onto more lines, not cut: {wordy:?} vs {short:?}"
    );
    let at = card(cx, &s.wordy).expect("the card");
    assert!(
        f32::from(at.size.height - wordy.size.height) <= 3.0,
        "still only its title line: {at:?} {wordy:?}"
    );
}

/// A module of the author's own is drawn as its own 一块 box tree; and a
/// module that lists other entries is a line of counts with the names under
/// it. Neither reads what the entry is for.
#[gpui::test]
fn a_card_draws_my_own_module_and_the_entries_hung_on_it(cx: &mut TestAppContext) {
    let s = sample();
    let (_ws, cx) = filled(cx, &s);

    let mine = parts(cx, &s.own);
    assert_eq!(mine.len(), 1, "{mine:?}");
    let Part::Custom(own) = &mine[0] else {
        unreachable!()
    };
    assert_eq!(own.module, "mod-c");
    let plan = own.plan.as_ref().expect("the module's card look");
    // Only the two blocks that were filled, with the words beside them.
    let values: Vec<&str> = plan
        .root
        .values()
        .iter()
        .map(|v| v.block.as_str())
        .collect();
    assert_eq!(values, ["school", "rules"], "{values:?}");
    let at = block(cx, &s.own, 0, "custom").expect("the block is drawn");
    assert!(at.size.height > px(0.0));
    let whole = card(cx, &s.own).expect("the card");
    assert!(
        whole.size.height > name_line(cx, &s.own).size.height + px(8.0),
        "the module makes the card taller: {whole:?}"
    );

    // 主线 is no level: what hangs on it is its one block.
    let hung = parts(cx, &s.host);
    let Some(Part::Entries { count, tiles }) = hung.first() else {
        panic!("{hung:?}")
    };
    assert!(!count.is_empty(), "a line of counts");
    assert_eq!(
        tiles.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
        ["挂着的那一章"]
    );
    assert!(block(cx, &s.host, 0, "entries").is_some());
}

/// r1206 G: prose the text index has nothing of yet -- a book written since
/// the library opened and its rebuild ran, as the built-in samples are on
/// the first start -- is on its card the first time the card is drawn: the
/// read indexes it before it is in, and no card is drawn before the read
/// is. Once drawn, a card does not grow when the index catches up.
#[gpui::test]
fn prose_the_index_is_behind_on_is_on_its_card_the_first_time_it_is_drawn(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path().join("lib"), library_options("0.2.0-dev")).unwrap();
    let lib = Workspace::open(store, WorkspaceOptions::default()).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = made.books[0].book_id().to_string();
    made.write_to(lib.library()).unwrap();
    let stale = lib.library().stale_index_docs().unwrap();
    let behind: Vec<(String, String)> = made.books[0]
        .prose
        .iter()
        .filter_map(|p| {
            let doc = p.doc_id().to_string();
            let (entry, module) = doc.strip_prefix("body:")?.split_once('/')?;
            stale
                .contains(&doc)
                .then(|| (entry.to_owned(), module.to_owned()))
        })
        .collect();
    assert!(
        behind.len() > 3,
        "the index has none of the book's prose yet: {stale:?}"
    );
    let mut entries: Vec<String> = behind.iter().map(|(e, _)| e.clone()).collect();
    entries.dedup();

    let (ws, cx) = open_book(cx, &lib, &book);
    if !ws.read_with(cx, |w, _| w.left.open) {
        ws.update_in(cx, |w, window, cx| w.toggle_left(window, cx));
    }
    wait(&ws, cx, "the left column", |w, _| {
        w.v3_sidebar.is_some() && w.left.shown() >= 1.0
    });
    let sb = ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap());
    sb.update(cx, |s, cx| s.select("tab-all", cx));
    ws.update_in(cx, |w, window, cx| {
        w.enter_fill(FillPlace::Left, window, cx)
    });
    // Each card as it is first drawn, and whether its prose is drawn in it.
    let prose_drawn = |cx: &mut VisualTestContext, id: &str| {
        let opening = parts(cx, id)
            .iter()
            .any(|part| matches!(part, Part::Prose { paragraphs, .. } if !paragraphs.is_empty()));
        opening
            && (0..8).any(|n| block(cx, id, n, "prose").is_some_and(|b| b.size.height > px(0.0)))
    };
    let mut first: Vec<(String, bool)> = Vec::new();
    wait_until(cx, "filled, its cards drawn", |cx| {
        for id in &entries {
            if card(cx, id).is_some() && first.iter().all(|(seen, _)| seen != id) {
                let drawn = prose_drawn(cx, id);
                first.push((id.clone(), drawn));
            }
        }
        let filled = ws.read_with(cx, |w, _| {
            w.is_filled(FillPlace::Left) && w.fill_progress(FillPlace::Left) >= 1.0
        });
        filled && !first.is_empty()
    });
    assert_eq!(
        sb.read_with(cx, |s, cx| s.state(cx)["fillLayout"].clone()),
        json!(FillLayout::Board),
        "「全部」 fills as its board"
    );
    let heights: Vec<(String, Pixels)> = first
        .iter()
        .filter_map(|(id, _)| Some((id.clone(), card(cx, id)?.size.height)))
        .collect();

    // The index caught up behind it (what the read indexed, and whatever
    // else indexes the book), and the board read again what it marks.
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(60));
        pump(cx);
    }
    let heights: Vec<(String, Pixels, Pixels)> = heights
        .into_iter()
        .map(|(id, was)| {
            let now = card(cx, &id).expect("still drawn").size.height;
            (id, was, now)
        })
        .collect();
    // Which of them have prose at all, as the index has it once it caught
    // up.
    for (entry, module) in &behind {
        lib.library()
            .reindex_doc(&format!("body:{entry}/{module}"))
            .unwrap();
    }
    let mut with_prose = 0;
    for (id, drawn) in &first {
        let has = behind.iter().any(|(entry, module)| {
            entry == id
                && !lib
                    .library()
                    .entry_module_opening(entry, module, 1, 40)
                    .unwrap()
                    .is_empty()
        });
        if has {
            with_prose += 1;
            assert!(
                drawn,
                "{id}: its opening was drawn the first time the card was"
            );
        }
    }
    assert!(
        with_prose > 0,
        "some of the cards drawn have prose: {first:?}"
    );
    for (id, was, now) in heights {
        assert!(
            (f32::from(now - was)).abs() < 0.5,
            "{id} kept its height: {was:?} -> {now:?}"
        );
    }
}
