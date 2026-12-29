//! r1217 SH (2026-12-17, the author): what 0.1 did to an entry that `next/`
//! had lost. The status chosen on the hover card and the page's ⋯
//! (「写作状态放三点按钮和悬停卡里可改」), 「移动到…」 picking where an entry
//! lives (「搬条目加移动到」), and a level page's list narrowed by the
//! filter beside its sort.
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    book::Book,
    nav::Target,
    pages::{PageMenuHost, PageViewHost},
    v3::{DisplaySurface, LevelHost},
};
use dr_ui::components::CardKeys;
use dr_view_elements::panel::v3::{Display, LevelDisplay, ListFilter, Row};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, WeakEntity, Window, div, px, size,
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
    // The words each entry's prose has (what 「已写」 reads).
    for doc in store.docs(Some(&id), None).unwrap() {
        store.reindex_doc(&doc.doc_id).unwrap();
    }
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, id)
}

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn id_of(book: &Book, title: &str) -> String {
    book.v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.title.starts_with(title))
        .unwrap_or_else(|| panic!("no entry {title}"))
        .id
        .clone()
}

fn entry(id: &str) -> Target {
    dr_shell::v3::entry_target(id).unwrap()
}

fn init(cx: &mut TestAppContext, lib: &Workspace, book: &str) {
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
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    init(cx, lib, book);
    let (ws, vcx) = cx.add_window_view(Shell::new);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1280.0), px(860.0)));
    wait(vcx, "the book", |cx| {
        ws.read_with(cx, |w, _| w.book.v3().is_some() && w.book_memory_ready())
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

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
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

fn status(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> Option<String> {
    ws.read_with(cx, |w, _| {
        w.book.v3().unwrap().entry_status(id).map(str::to_owned)
    })
}

/// An entry's hover card on its own (the body every surface's card draws).
struct Card {
    ws: Entity<Shell>,
    target: Target,
    keys: Entity<CardKeys>,
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = PageMenuHost::of(&self.ws, cx);
        div().size_full().child(dr_shell::v3::card::body_keyed(
            "sh-card",
            &self.target,
            &host,
            &Default::default(),
            Some(&self.keys),
            window,
            cx,
        ))
    }
}

/// The status field's values on the card, under the field's name, the one
/// held keeping its ring; choosing another writes the field, one step back
/// undoes it; the page's ⋯ lists the same values in a section of that
/// name. Before 2026-12-17 neither had a status row.
#[gpui::test]
fn the_status_is_chosen_on_the_card_and_the_more_menu(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, vcx) = open(cx, &lib, &book);
    let ch1 = ws.read_with(vcx, |w, _| id_of(&w.book, "第1章"));
    let target = entry(&ch1);
    let held = status(&ws, vcx, &ch1);

    // The rows, in the field's order, named as 0.1 named them.
    let rows: Vec<(String, String, bool, Option<String>)> = vcx.update(|_, cx| {
        let host = PageMenuHost::of(&ws, cx);
        dr_shell::v3::card::rows(&target, &host, &Default::default(), cx)
            .into_iter()
            .filter(|r| r.id.starts_with(dr_shell::v3::card::STATUS))
            .map(|r| {
                (
                    r.id.to_string(),
                    r.label.to_string(),
                    r.checked,
                    r.choice.map(|c| c.to_string()),
                )
            })
            .collect()
    });
    assert_eq!(
        rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        [
            "entry-status-draft",
            "entry-status-finished",
            "entry-status-discarded"
        ]
    );
    assert_eq!(
        rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
        ["草稿", "已完成", "已弃用"]
    );
    assert!(rows.iter().all(|r| r.3.as_deref() == Some("写作状态")));
    for (id, _, checked, _) in &rows {
        assert_eq!(
            *checked,
            held.as_deref() == id.strip_prefix(dr_shell::v3::card::STATUS),
            "{id} checked only when held ({held:?})"
        );
    }
    let next = if held.as_deref() == Some("finished") {
        "discarded"
    } else {
        "finished"
    };

    // The ⋯: a section under the field's name, after the other actions.
    let section = vcx.update(|_, cx| {
        let host = PageMenuHost::of(&ws, cx);
        dr_shell::workspace::page_actions::page_actions(&ws, &host, &target, cx)
            .into_iter()
            .find(|s| s.title.as_ref().map(|t| t.as_ref()) == Some("写作状态"))
            .map(|s| {
                s.items
                    .into_iter()
                    .map(|i| (i.id.to_string(), i.checked))
                    .collect::<Vec<_>>()
            })
    });
    let section = section.expect("a 「写作状态」 section on the ⋯");
    assert_eq!(
        section,
        rows.iter().map(|r| (r.0.clone(), r.2)).collect::<Vec<_>>()
    );

    // The card drawn: the field's name over its values.
    let (ws_card, card_target) = (ws.clone(), target.clone());
    let (_card, ccx) = vcx.add_window_view(move |_, cx| Card {
        ws: ws_card,
        target: card_target,
        keys: cx.new(|cx| CardKeys::new(cx)),
    });
    ccx.simulate_resize(size(px(360.0), px(720.0)));
    pump(ccx);
    assert!(ccx.debug_bounds("entry-card-choice").is_some());
    let mut last_y = None;
    for (id, ..) in &rows {
        let selector: &'static str = Box::leak(format!("sh-card-{id}").into_boxed_str());
        let bounds = ccx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} drawn"));
        assert!(
            last_y.is_none_or(|y| bounds.origin.y > y),
            "the values one under another"
        );
        last_y = Some(bounds.origin.y);
    }
    let label = ccx.debug_bounds("entry-card-choice").unwrap();
    assert!(
        label.origin.y < last_y.unwrap(),
        "the name above its values"
    );

    // A click on another value writes the field.
    let selector: &'static str = Box::leak(format!("sh-card-entry-status-{next}").into_boxed_str());
    let at = ccx.debug_bounds(selector).unwrap().center();
    ccx.simulate_click(at, Modifiers::none());
    let ch1_w = ch1.clone();
    let ws_w = ws.clone();
    wait(ccx, "the status written", move |cx| {
        status(&ws_w, cx, &ch1_w).as_deref() == Some(next)
    });
    // One step back.
    lib.undo_in(&Actor::User, &book, None).unwrap().unwrap();
    let ch1_w = ch1.clone();
    let ws_w = ws.clone();
    let held_w = held.clone();
    wait(ccx, "the status back", move |cx| {
        status(&ws_w, cx, &ch1_w) == held_w
    });
}

/// 「移动到…」 on the card opens the same picker 「归属到」 does, listing
/// 「全部」 and the entries with 「层级」 on that the entry can live under (not
/// itself, not what lives under it), where it lives checked; ↓ and Enter
/// move it there (`entry.move`), one step back puts it back.
#[gpui::test]
fn move_to_picks_where_an_entry_lives_with_the_keyboard(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, vcx) = open(cx, &lib, &book);
    let (act1, act2, manuscript, ch1, ch2) = ws.read_with(vcx, |w, _| {
        (
            id_of(&w.book, "第一幕"),
            id_of(&w.book, "第二幕"),
            id_of(&w.book, "书稿"),
            id_of(&w.book, "第1章"),
            id_of(&w.book, "第2章"),
        )
    });
    let parent = |vcx: &mut VisualTestContext, id: &str| {
        ws.read_with(vcx, |w, _| {
            w.book.v3().unwrap().entry(id).unwrap().parent.clone()
        })
    };
    assert_eq!(parent(vcx, &ch1).as_deref(), Some(act1.as_str()));

    // The candidates: the outermost, then the levels in the column's order.
    let places = ws.read_with(vcx, |w, _| {
        dr_view_elements::data::v3::move_targets(&w.book, &ch1)
    });
    assert_eq!(places[0], None, "「全部」 first");
    let at = |id: &str| places.iter().position(|p| p.as_deref() == Some(id));
    let listed = |id: &str| at(id).unwrap_or_else(|| panic!("{id} listed: {places:?}"));
    assert!(listed(&manuscript) < listed(&act1) && listed(&act1) < listed(&act2));
    assert!(at(&ch1).is_none(), "not itself");
    assert!(at(&ch2).is_none(), "not an entry whose 层级 is off");
    // A level cannot move under what lives under it.
    let under_act1 = ws.read_with(vcx, |w, _| {
        dr_view_elements::data::v3::move_targets(&w.book, &act1)
    });
    assert!(!under_act1.contains(&Some(act1.clone())));
    assert!(under_act1.contains(&Some(manuscript.clone())));

    let run = vcx.update(|_, cx| {
        let host = PageMenuHost::of(&ws, cx);
        dr_shell::v3::card::rows(&entry(&ch1), &host, &Default::default(), cx)
            .into_iter()
            .find(|r| r.id.as_ref() == "entry-move-to")
            .expect("「移动到…」 on the card")
            .run
            .expect("it can move")
    });
    vcx.update(|window, cx| run(window, cx));
    pump(vcx);
    assert!(vcx.debug_bounds("g2-move-outermost").is_some());
    for id in [&manuscript, &act1, &act2] {
        let selector: &'static str = Box::leak(format!("g2-move-{id}").into_boxed_str());
        assert!(vcx.debug_bounds(selector).is_some(), "{selector} drawn");
    }
    let selector: &'static str = Box::leak(format!("g2-move-{ch1}").into_boxed_str());
    assert!(vcx.debug_bounds(selector).is_none());

    // ↓ walks the places it can go (where it lives is passed over): the
    // outermost, 书稿, then 第二幕.
    let steps = places
        .iter()
        .filter(|p| p.as_deref() != Some(act1.as_str()))
        .position(|p| p.as_deref() == Some(act2.as_str()))
        .unwrap()
        + 1;
    for _ in 0..steps {
        vcx.simulate_keystrokes("down");
        pump(vcx);
    }
    vcx.simulate_keystrokes("enter");
    let (ws_w, ch1_w, act2_w) = (ws.clone(), ch1.clone(), act2.clone());
    wait(vcx, "moved under 第二幕", move |cx| {
        ws_w.read_with(cx, |w, _| {
            w.book
                .v3()
                .unwrap()
                .entry(&ch1_w)
                .unwrap()
                .parent
                .as_deref()
                == Some(act2_w.as_str())
        })
    });
    assert!(
        vcx.debug_bounds("g2-move-outermost").is_none(),
        "the picker closes"
    );
    lib.undo_in(&Actor::User, &book, None).unwrap().unwrap();
    let (ws_w, ch1_w, act1_w) = (ws.clone(), ch1.clone(), act1.clone());
    wait(vcx, "back under 第一幕", move |cx| {
        ws_w.read_with(cx, |w, _| {
            w.book
                .v3()
                .unwrap()
                .entry(&ch1_w)
                .unwrap()
                .parent
                .as_deref()
                == Some(act1_w.as_str())
        })
    });
}

fn entry_rows(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .flat_map(|r| match r {
            Row::Entry { id, .. } | Row::Member { id, .. } => vec![id.clone()],
            Row::Tiles { ids, .. } => ids.clone(),
            _ => vec![],
        })
        .collect()
}

fn level_display<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
    level: &str,
) -> (Entity<LevelDisplay>, &'a mut VisualTestContext) {
    let snapshot = Rc::new(Book::load(lib, book).unwrap());
    let (lib, book_id, level_id) = (lib.clone(), book.to_owned(), level.to_owned());
    let (display, vcx) = cx.add_window_view(|_, _| {
        LevelDisplay::new(
            LevelHost {
                page: PageViewHost {
                    book_id,
                    book: snapshot,
                    library: lib,
                    workspace: WeakEntity::new_invalid(),
                },
                level: level_id,
                surface: DisplaySurface::Page,
                second: false,
            },
            Display::List,
        )
    });
    vcx.simulate_resize(size(px(900.0), px(640.0)));
    pump(vcx);
    (display, vcx)
}

fn shown(display: &Entity<LevelDisplay>, cx: &mut VisualTestContext) -> Vec<String> {
    display.read_with(cx, |d, _| entry_rows(&d.rows))
}

/// Beside the sort, a list whose entries have prose in the book offers
/// 「全部 / 已写 / 未起」 (words or none); a list whose entries have only
/// things to fill in offers 「全部 / 已填写 / 未填写」. A narrowed list keeps
/// the levels above what it shows. Before 2026-12-17 a list had no filter.
#[gpui::test]
fn a_level_list_narrows_to_written_or_filled_entries(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    init(cx, &lib, &book);
    let loaded = Book::load(&lib, &book).unwrap();
    let (manuscript, act1, act2) = (
        id_of(&loaded, "书稿"),
        id_of(&loaded, "第一幕"),
        id_of(&loaded, "第二幕"),
    );
    let chapters: Vec<String> = (1..=4)
        .map(|n| id_of(&loaded, &format!("第{n}章")))
        .collect();
    let v = loaded.v3().unwrap();
    assert!(
        chapters.iter().all(|c| v.entry_words(c) > 0),
        "the seed's chapters have words"
    );
    // A category of the seed's characters: fields and a prose that is not
    // the book's.
    let character = v
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-character"))
        .unwrap()
        .clone();
    let elements = character.parent.clone().unwrap();
    let element_template = character.template.clone();
    let blank = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": act1, "template": "tpl-chapter", "title": "空章"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let blank_element = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": elements, "template": element_template, "title": "空要素"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    {
        // 书稿: its chapters' prose is the book's.
        let (display, vcx) = level_display(cx, &lib, &book, &manuscript);
        let selector: &'static str = Box::leak(format!("g2-filter-{manuscript}").into_boxed_str());
        assert!(vcx.debug_bounds(selector).is_some(), "the filter drawn");
        assert_eq!(
            display.read_with(vcx, |d, _| d.filter_kind),
            Some(ListFilter::Writing)
        );
        let all = shown(&display, vcx);
        assert!(chapters.iter().chain([&blank]).all(|c| all.contains(c)));
        display.update(vcx, |d, cx| d.set_filter(Some(false), cx));
        pump(vcx);
        assert_eq!(
            shown(&display, vcx),
            vec![act1.clone(), blank.clone()],
            "未起: the empty chapter under the act it lives in"
        );
        display.update(vcx, |d, cx| d.set_filter(Some(true), cx));
        pump(vcx);
        let written = shown(&display, vcx);
        assert!(chapters.iter().all(|c| written.contains(c)));
        assert!(written.contains(&act1) && written.contains(&act2));
        assert!(!written.contains(&blank));
        display.update(vcx, |d, cx| d.set_filter(None, cx));
        pump(vcx);
        assert_eq!(shown(&display, vcx), all, "全部");
    }

    // The elements' level: their prose is not the book's.
    let (display, vcx) = level_display(cx, &lib, &book, &elements);
    let selector: &'static str = Box::leak(format!("g2-filter-{elements}").into_boxed_str());
    assert!(vcx.debug_bounds(selector).is_some(), "the filter drawn");
    assert_eq!(
        display.read_with(vcx, |d, _| d.filter_kind),
        Some(ListFilter::Filling)
    );
    display.update(vcx, |d, cx| d.set_filter(Some(false), cx));
    pump(vcx);
    assert_eq!(shown(&display, vcx), vec![blank_element.clone()], "未填写");
    display.update(vcx, |d, cx| d.set_filter(Some(true), cx));
    pump(vcx);
    let filled = shown(&display, vcx);
    assert!(filled.contains(&character.id) && !filled.contains(&blank_element));
}
