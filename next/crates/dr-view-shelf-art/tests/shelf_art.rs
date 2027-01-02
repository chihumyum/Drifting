//! The shelf's pictures over a real workspace (a temporary library) and on
//! GPUI's test platform: a cover is read from F3 as the shelf reads it and
//! lands once drawn off the main thread; the year is read from the writing
//! days; pointing at a day in the heat map opens its card.

use std::{rc::Rc, time::Duration};

use dr_i18n::keys::project_picker::heat::{DAYS_UNIT, DAYS_WRITTEN, NOT_YET_TODAY, STREAK, TODAY};
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_store::Library;
use dr_ui::{
    Appearance,
    fonts::{Role, weight},
    tokens::color::Rgb,
};
use dr_view_shelf_art::{
    CoverStyle, HeatmapBook, ShelfCover, WritingHeatmap, WritingYear, art, cover_is_dark,
    cover_key, cover_request, heat::HEAT_STEP,
};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Context, IntoElement, Modifiers, ParentElement as _, Render, Styled as _, TestAppContext,
    TextRun, VisualTestContext, Window, div, point, px,
};
use serde_json::{Value, json};

const DEVICE: &str = "device-0123456789abcdef01234567";

fn out(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

/// A book of three chapters on two storylines; the second storyline only
/// in the last chapter.
fn book() -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path(), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = id(&out(&ws, "project.create", json!({"name": "封面"})));
    let a =
        dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-storyline", "甲", None)["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let b =
        dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-storyline", "乙", None)["id"]
            .as_str()
            .unwrap()
            .to_owned();
    for (id, color) in [(&a, "#b5654a"), (&b, "#4f7cac")] {
        out(
            &ws,
            "module.set_field",
            json!({"book":book,"entry":id,"module":"mod-fields","field":"color","value":color}),
        );
    }
    for (title, text, lines) in [
        ("一", "雨落在码头上。", vec![a.clone()]),
        ("二", "", vec![a.clone()]),
        (
            "三",
            "灯塔又亮了一次，雾里有人敲钟。",
            vec![a.clone(), b.clone()],
        ),
    ] {
        let chapter = id(&out(
            &ws,
            "entry.create",
            json!({"book": book, "parent": dr_testkit::seed::acceptance::novel_root(&ws, &book, "tpl-manuscript"), "template": "tpl-chapter", "title": title, "bodies": {"mod-prose": text}}),
        ));
        for host in lines {
            out(
                &ws,
                "membership.add",
                json!({"book":book,"host":host,"member":chapter}),
            );
        }
    }
    ws.library().rebuild_stale_indexes().unwrap();
    (dir, ws, book)
}

#[test]
fn a_cover_is_read_from_the_book() {
    let (_dir, ws, book) = book();
    let request = cover_request(&ws, &book, "封面");
    assert_eq!(request.chapters, 3);
    assert_eq!(request.seed, art::cover_seed(&book));
    assert!(!request.latin);
    let lines: Vec<(&str, Vec<usize>)> = request
        .storylines
        .iter()
        .map(|l| (l.color.as_str(), l.chapters.clone()))
        .collect();
    assert_eq!(lines, [("#b5654a", vec![0, 1, 2]), ("#4f7cac", vec![2])]);
    assert_eq!(request.words.len(), 3);
    assert_eq!(request.words[1], 0);
    assert!(request.words[2] > request.words[0], "{:?}", request.words);
    // The cover of characters sets its type in dr-ui's fonts, which are
    // built, never committed: a checkout without them draws that cover as
    // paper alone (the app itself will not start without them). CI builds
    // them and sets `DR_UI_REQUIRE_FONTS`, so there it must draw.
    let untyped =
        art::glyphs::faces().is_none() && std::env::var_os("DR_UI_REQUIRE_FONTS").is_none();
    // Every style draws it, the same each time.
    for style in CoverStyle::ALL {
        let a = art::flatten(&art::draw(style, &request), art::paint::PAPER, [85, 82, 78]);
        let b = art::flatten(&art::draw(style, &request), art::paint::PAPER, [85, 82, 78]);
        assert!(a == b, "{} is not the same twice", style.slug());
        if style == CoverStyle::Chars && untyped {
            eprintln!(
                "fonts not built here; chars not checked (run {})",
                dr_ui::fonts::BUILD_COMMAND
            );
            continue;
        }
        assert!(
            a.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[..3] != art::paint::PAPER),
            "{} drew nothing",
            style.slug()
        );
    }
}

#[test]
fn the_year_is_read_from_the_writing_days() {
    let (_dir, ws, book) = book();
    for (day, words) in [("2026-11-08", 500), ("2026-11-07", 300), ("2025-01-01", 99)] {
        out(
            &ws,
            "writing_day.record",
            json!({"book": book, "device": DEVICE, "day": day, "words": words}),
        );
    }
    let year = WritingYear::load(&ws, std::slice::from_ref(&book), "2026-11-08");
    assert_eq!(year.days.len(), 371);
    assert_eq!(year.total.iter().sum::<u64>(), 800);
    assert_eq!(year.recent(&book, 3), [0, 300, 500]);
}

#[test]
fn bookless_project_skips_cover_manuscript_and_writing_year_cells() {
    let (_dir, ws, book) = book();
    let notes = id(&out(&ws, "project.create", json!({"name": "资料库"})));
    out(
        &ws,
        "entry.create",
        json!({"book": notes, "template": "tpl-chapter", "title": "旧码头考证", "bodies": {"mod-prose": "旧码头建于民国初年。"}}),
    );
    for (target, words) in [(&book, 420), (&notes, 999)] {
        out(
            &ws,
            "writing_day.record",
            json!({"book": target, "device": DEVICE, "day": "2026-11-08", "words": words}),
        );
    }
    out(
        &ws,
        "project.update",
        json!({"book": notes, "has_book": false}),
    );

    let req = cover_request(&ws, &notes, "资料库");
    assert_eq!(req.chapters, 0);
    assert!(req.words.is_empty());
    assert!(req.storylines.is_empty());

    let ids = vec![book.clone(), notes.clone()];
    let year = WritingYear::load(&ws, &ids, "2026-11-08");
    assert!(year.by_book.contains_key(&book));
    assert!(!year.by_book.contains_key(&notes));
    assert_eq!(year.recent(&notes, 3), [0, 0, 0]);
    assert_eq!(year.total.iter().sum::<u64>(), 420);
}

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: "0.2.0-dev",
        url_scheme: "drifting-next-dev",
        forced_appearance: Some(Appearance::Light),
    }
}

fn shell(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(
            dr_shell::settings::registry::UI_LOCALE,
            "zh-CN".into(),
            None,
        )
        .ok();
        dr_shell::init(info(), Services::default(), file, cx);
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

struct Board {
    book: String,
    request: Rc<art::CoverRequest>,
    style: CoverStyle,
    year: Rc<WritingYear>,
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let books = Rc::new(vec![HeatmapBook {
            id: self.book.clone().into(),
            name: "封面".into(),
            color: Rgb::hex(0xb5654a),
        }]);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().w(px(1100.0)).child(WritingHeatmap::new(
                "heat",
                self.year.clone(),
                books,
                None,
            )))
            .child(ShelfCover::new(
                "cover",
                self.book.clone(),
                self.style,
                self.request.clone(),
            ))
    }
}

#[gpui::test]
fn a_cover_lands_and_a_day_opens_its_card(cx: &mut TestAppContext) {
    let (_dir, ws, book) = book();
    out(
        &ws,
        "writing_day.record",
        json!({"book": book, "device": DEVICE, "day": "2026-11-08", "words": 420}),
    );
    shell(cx);
    let request = Rc::new(cover_request(&ws, &book, "封面"));
    let year = Rc::new(WritingYear::load(
        &ws,
        std::slice::from_ref(&book),
        "2026-11-08",
    ));
    let (view, cx) = cx.add_window_view(|_, _| Board {
        book: book.clone(),
        request: request.clone(),
        style: CoverStyle::Topo,
        year,
    });
    cx.update(|window, _| window.activate_window());
    // Drawn off the main thread, then shown.
    for style in [CoverStyle::Topo, CoverStyle::Sand] {
        view.update(cx, |b, cx| {
            b.style = style;
            cx.notify();
        });
        let key = cover_key(&book, style, &request);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while cx.update(|_, cx| cover_is_dark(&key, cx)).is_none()
            && std::time::Instant::now() < deadline
        {
            draw(cx);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(cx.update(|_, cx| cover_is_dark(&key, cx)), Some(false));
    }
    // Today is the last day: its cell is the last column's seventh row
    // (2026-11-08 is a Sunday).
    draw(cx);
    let cells = cx.debug_bounds("heat-cells").expect("the map is drawn");
    assert!(cx.debug_bounds("heat-day-card").is_none());
    let at = cells.origin + point(px(52.0 * HEAT_STEP + 5.0), px(6.0 * HEAT_STEP + 5.0));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("heat-day-card").is_some());

    // The weekdays beside it stand each on its own row, whatever they are
    // called.
    for locale in dr_i18n::Locale::ALL {
        cx.update(|_, cx| dr_shell::strings::Strings::install(locale, cx));
        draw(cx);
        let cells = cx.debug_bounds("heat-cells").unwrap();
        for (row, day) in [(0.0, "mon"), (2.0, "wed"), (4.0, "fri")] {
            let day: String = format!("heat-weekday-projectPicker.heat.{day}");
            let at = cx.debug_bounds(Box::leak(day.clone().into_boxed_str()));
            let at = at.unwrap_or_else(|| panic!("{day}"));
            let what = format!("{day} in {locale:?}: {at:?}");
            assert!(at.size.height <= px(HEAT_STEP), "{what}");
            assert!(at.right() < cells.left(), "{what}");
            assert_eq!(at.top(), cells.top() + px(row * HEAT_STEP), "{what}");
        }
        // The column of names beside the figures holds each of them on one
        // line (X-upd-8).
        for key in [DAYS_WRITTEN, STREAK, TODAY] {
            let (name, needs) = cx.update(|window, cx| {
                let name = dr_shell::strings::t(cx, key);
                let size = dr_ui::Theme::of(window, cx).scale.secondary;
                let run = TextRun {
                    len: name.len(),
                    font: Role::Ui.font(weight::REGULAR),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .layout_line(&name, px(size), &[run], None);
                (name, line.width)
            });
            let at = cx.debug_bounds(Box::leak(format!("heat-name-{name}").into_boxed_str()));
            let at = at.unwrap_or_else(|| panic!("{name}"));
            assert!(at.size.width >= needs, "{name}: {at:?}, needs {needs}");
            assert!(at.size.height < px(20.0), "{name}: {at:?}");
        }
    }
}

/// FRS-054: the figure beside a pointed-at book went right with its name, and
/// back with the next book's.
#[gpui::test]
fn a_long_name_leaves_its_figure_in_the_column(cx: &mut TestAppContext) {
    struct Pointed {
        name: gpui::SharedString,
        year: Rc<WritingYear>,
    }
    impl Render for Pointed {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let books = Rc::new(vec![HeatmapBook {
                id: "book".into(),
                name: self.name.clone(),
                color: Rgb::hex(0xb5654a),
            }]);
            let (year, focus) = (self.year.clone(), Some("book".into()));
            div()
                .w(px(1100.0))
                .child(WritingHeatmap::new("heat", year, books, focus))
        }
    }
    let (_dir, ws, book) = book();
    shell(cx);
    let year = Rc::new(WritingYear::load(&ws, &[book], "2026-11-08"));
    let (view, cx) = cx.add_window_view(|_, _| Pointed {
        name: "".into(),
        year,
    });
    for name in ["慢钟", "一本名字长得一行写不完的书到底有多长"] {
        view.update(cx, |b, cx| {
            b.name = name.into();
            cx.notify();
        });
        draw(cx);
        let below = cx.update(|_, cx| dr_shell::strings::t(cx, DAYS_WRITTEN));
        let below = cx.debug_bounds(Box::leak(format!("heat-name-{below}").into_boxed_str()));
        let at = cx.debug_bounds("heat-focus").expect("the book's name");
        assert_eq!(at.right(), below.expect("the row below").right(), "{name}");
    }
}

/// FRS-001: on a day without words the map said 「连续 0 天」. It says that
/// nothing is written yet, in the figures' own column and on its own row.
#[gpui::test]
fn a_day_without_words_is_not_a_run_of_none(cx: &mut TestAppContext) {
    let (_dir, ws, book) = book();
    out(
        &ws,
        "writing_day.record",
        json!({"book": book, "device": DEVICE, "day": "2026-11-08", "words": 420}),
    );
    shell(cx);
    let request = Rc::new(cover_request(&ws, &book, "封面"));
    let year = |day: &str| Rc::new(WritingYear::load(&ws, std::slice::from_ref(&book), day));
    let (written, not_yet) = (year("2026-11-08"), year("2026-11-09"));
    let (view, cx) = cx.add_window_view(|_, _| Board {
        book: book.clone(),
        request,
        style: CoverStyle::Topo,
        year: written,
    });
    let figure = |cx: &mut VisualTestContext, key| {
        let said = cx.update(|_, cx| dr_shell::strings::t(cx, key));
        cx.debug_bounds(Box::leak(format!("heat-figure-{said}").into_boxed_str()))
    };
    draw(cx);
    assert!(figure(cx, NOT_YET_TODAY).is_none());
    view.update(cx, |b, cx| {
        b.year = not_yet;
        cx.notify();
    });
    for locale in dr_i18n::Locale::ALL {
        cx.update(|_, cx| dr_shell::strings::Strings::install(locale, cx));
        draw(cx);
        let name = |cx: &mut VisualTestContext, key| {
            let name = cx.update(|_, cx| dr_shell::strings::t(cx, key));
            cx.debug_bounds(Box::leak(format!("heat-name-{name}").into_boxed_str()))
                .unwrap_or_else(|| panic!("{name}"))
        };
        let [days, streak, today] = [DAYS_WRITTEN, STREAK, TODAY].map(|key| name(cx, key));
        assert_eq!(streak.top() - days.top(), today.top() - streak.top());
        let said = figure(cx, NOT_YET_TODAY).unwrap_or_else(|| panic!("{locale:?}"));
        let above = figure(cx, DAYS_UNIT).unwrap();
        assert_eq!(said.left(), above.left(), "{locale:?}");
        assert!(said.top() >= streak.top() - px(4.0) && said.bottom() <= today.top());
    }
}
