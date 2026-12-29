//! r1204 H: Project Home on the desk (the author on the 2026-12-03 whole-
//! window prototype, 题二乙「桌面分区」: 「三题整窗原型全部按照你的推荐来」).
//! The name and the synopsis with nothing above them (no 「作品主页」 line),
//! three large numbers, then slips: 继续写 and the Agent's cards on the
//! left, 全书 and 作品设定 on the right, 项目模板 across both; one column
//! when two do not fit. No row of 「新建……」 buttons. The wheel over the
//! desk beside Home scrolls it (r1205 F2).

use std::time::{Duration, Instant};

use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace, settings::registry};
use dr_view_home::{clear_save_project_template, v3::Home};
use dr_workspace::Workspace as Library;
use gpui::{
    Bounds, Entity, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource,
    TestAppContext, TouchPhase, VisualTestContext, point, px, size,
};
use serde_json::json;

fn seed_library() -> (tempfile::TempDir, Library, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let store = dr_store::Library::open(&root, dr_workspace::library_options("test")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(&store).unwrap();
    store.rebuild_stale_indexes().unwrap();
    store.close().unwrap();
    let lib = Library::open_dir(&root, "test").unwrap();
    (dir, lib, book)
}

fn wait(cx: &mut VisualTestContext, stage: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        if done(cx) {
            break;
        }
        assert!(Instant::now() < deadline, "home timed out: {stage}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn open_workspace<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    book: &str,
    width: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings
            .set(registry::UI_LOCALE, "zh-CN".into(), None)
            .unwrap();
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.to_owned()),
                ..Default::default()
            },
            settings,
            cx,
        );
        Settings::update(cx, |s| {
            s.set(registry::UI_LOCALE, "zh-CN".into(), None).unwrap();
        });
        clear_save_project_template(cx);
        dr_view_home::init(cx);
        dr_view_home::set_today(day, cx);
    });
    let (ws, vcx) = cx.add_window_view(Workspace::new);
    vcx.simulate_resize(size(px(width), px(1400.0)));
    vcx.update(|window, _| window.activate_window());
    wait(vcx, "workspace book ready", |vcx| {
        ws.read_with(vcx, |ws, _| {
            ws.book.id == book && ws.book.v3().is_some() && ws.v3_home.is_some()
        })
    });
    ws.update(vcx, |ws, cx| ws.open_home(cx));
    let home: Entity<Home> = ws.read_with(vcx, |ws, _| {
        ws.v3_home.clone().unwrap().downcast::<Home>().unwrap()
    });
    wait(vcx, "home with its numbers and slips", |vcx| {
        home.read_with(vcx, |h, _| h.loaded.is_some())
            && vcx.debug_bounds("v3-home-today").is_some()
            && vcx.debug_bounds("v3-home-continue").is_some()
            && vcx.debug_bounds("v3-home-project-template").is_some()
    });
    (ws, vcx)
}

fn b(vcx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    vcx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"))
}

/// Nothing above the name (the 「作品主页」 line is gone); under the synopsis
/// three large numbers side by side: 字数, 今日, 连续. No 「新建……」 row,
/// though the book's templates still declare their actions.
#[gpui::test]
fn the_head_is_the_name_the_synopsis_and_three_large_numbers(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed_library();
    let (ws, vcx) = open_workspace(cx, &lib, &book, 1440.0);
    let head = b(vcx, "v3-home-head");
    let title = b(vcx, "v3-home-title-input");
    let synopsis = b(vcx, "v3-home-synopsis-input");
    assert_eq!(head.top(), title.top(), "nothing above the book's name");
    assert!(title.bottom() <= synopsis.top());

    let numbers = b(vcx, "v3-home-numbers");
    let words = b(vcx, "v3-home-words");
    let today = b(vcx, "v3-home-today-count");
    let streak = b(vcx, "v3-home-streak");
    assert!(synopsis.bottom() < numbers.top());
    // One row, in this order, 40 apart, their feet together.
    assert_eq!(today.left() - words.right(), px(40.0));
    assert_eq!(streak.left() - today.right(), px(40.0));
    assert_eq!(words.bottom(), today.bottom());
    assert_eq!(today.bottom(), streak.bottom());
    // Large: the numbers are set at 34 on 38.
    for number in [
        "v3-home-words-number",
        "v3-home-today-count-number",
        "v3-home-streak-number",
    ] {
        assert_eq!(b(vcx, number).size.height, px(38.0), "{number}");
    }
    // Nothing is written today: the third says that, not a run of 0 days,
    // where its number would begin.
    let not_yet = b(vcx, "v3-home-streak-今天还没写");
    assert_eq!(not_yet.left(), streak.left());
    assert!(vcx.debug_bounds("v3-home-streak-天").is_none());
    // The book's progress is a stroke under its number.
    let bar = b(vcx, "v3-home-words-bar");
    assert!(bar.top() >= b(vcx, "v3-home-words-number").bottom());

    assert!(vcx.debug_bounds("v3-home-create-row").is_none());
    assert!(ws.read_with(vcx, |ws, _| {
        ws.book
            .v3()
            .is_some_and(|v| v.templates.iter().any(|t| !t.verbs.is_empty()))
    }));
    // The first words of the day make it a run of one.
    let device = "device-0123456789abcdef01234567";
    lib.call(
        &dr_workspace::Actor::User,
        "writing_day.record",
        json!({"book": book, "device": device, "day": "2026-11-15", "words": 12}),
    )
    .unwrap();
    wait(vcx, "today's words", |vcx| {
        vcx.debug_bounds("v3-home-streak-天").is_some()
    });
    assert!(vcx.debug_bounds("v3-home-streak-今天还没写").is_none());
    lib.close();
}

/// Two columns of slips, the paper's width between them: 继续写 on the
/// left, 全书 over 作品设定 on the right, 项目模板 under both as wide as
/// the two.
#[gpui::test]
fn slips_lie_in_two_columns_in_the_prototypes_order(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed_library();
    let (_ws, vcx) = open_workspace(cx, &lib, &book, 1440.0);
    let head = b(vcx, "v3-home-head");
    let left = b(vcx, "v3-home-left");
    let right = b(vcx, "v3-home-right");
    let continued = b(vcx, "v3-home-continue");
    let whole = b(vcx, "v3-home-book");
    let facts = b(vcx, "v3-home-facts");
    let template = b(vcx, "v3-home-project-template");

    assert_eq!(left.top() - head.bottom(), px(22.0));
    assert_eq!(left.top(), right.top());
    assert_eq!(right.left() - left.right(), px(14.0));
    assert_eq!(left.size.width, right.size.width);
    // The paper's width (720 by default), with no room kept at the sides.
    assert_eq!(template.size.width, px(720.0));
    assert_eq!(head.left(), left.left());

    assert_eq!(continued.top(), left.top());
    assert_eq!(continued.left(), left.left());
    assert_eq!(whole.top(), right.top());
    assert_eq!(facts.top() - whole.bottom(), px(18.0));
    assert_eq!(facts.left(), whole.left());
    assert_eq!(facts.bottom(), right.bottom());

    assert_eq!(template.top() - left.bottom().max(right.bottom()), px(18.0));
    assert_eq!(template.left(), left.left());
    assert_eq!(template.right(), right.right());
    lib.close();
}

/// Narrower than two columns need (a narrower page in the settings): one
/// column in the same order, 继续写, 全书, 作品设定, 项目模板, all as wide.
#[gpui::test]
fn a_narrow_page_lays_the_slips_in_one_column(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed_library();
    let (_ws, vcx) = open_workspace(cx, &lib, &book, 1440.0);
    vcx.update(|_, cx| {
        Settings::update(cx, |s| {
            s.set(registry::PAGE_WIDTH, json!(600.0), None).unwrap();
        });
    });
    wait(vcx, "one column", |vcx| {
        let (left, right) = (
            vcx.debug_bounds("v3-home-left"),
            vcx.debug_bounds("v3-home-right"),
        );
        left.zip(right).is_some_and(|(l, r)| r.top() > l.bottom())
    });
    let left = b(vcx, "v3-home-left");
    let right = b(vcx, "v3-home-right");
    let template = b(vcx, "v3-home-project-template");
    let head = b(vcx, "v3-home-head");
    assert_eq!(right.top() - left.bottom(), px(18.0));
    assert_eq!(template.top() - right.bottom(), px(18.0));
    for slips in [left, right, template] {
        assert_eq!(slips.left(), head.left());
        assert_eq!(slips.size.width, px(600.0));
    }
    let continued = b(vcx, "v3-home-continue");
    let whole = b(vcx, "v3-home-book");
    let facts = b(vcx, "v3-home-facts");
    assert!(continued.bottom() < whole.top() && whole.bottom() < facts.top());
    lib.close();
}

/// A window narrower than the page: the slips keep 16 from Home's sides,
/// and they are one column.
#[gpui::test]
fn a_narrow_window_keeps_the_slips_off_the_sides(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed_library();
    let (_ws, vcx) = open_workspace(cx, &lib, &book, 600.0);
    wait(vcx, "one column", |vcx| {
        let (left, right) = (
            vcx.debug_bounds("v3-home-left"),
            vcx.debug_bounds("v3-home-right"),
        );
        left.zip(right).is_some_and(|(l, r)| r.top() > l.bottom())
    });
    let home = b(vcx, "project-home-v3");
    assert!(home.size.width < px(720.0), "Home is {:?} wide", home.size);
    let template = b(vcx, "v3-home-project-template");
    let left = b(vcx, "v3-home-left");
    assert_eq!(template.left() - home.left(), px(16.0));
    assert_eq!(home.right() - template.right(), px(16.0));
    assert_eq!(left.left(), template.left());
    assert_eq!(left.size.width, template.size.width);
    lib.close();
}

fn wheel(vcx: &mut VisualTestContext, at: Point<Pixels>, delta: Point<Pixels>) {
    vcx.simulate_mouse_move(at, None, Modifiers::none());
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(delta),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
}

/// r1205 F2 (the author on r1205 F's questions, 「都按推荐」; 2026-12-05:
/// 「应该整个编辑器都能触发滚动。」): Home is taller than the window, and the
/// wheel over the desk beside its column scrolls it as over Home itself, on
/// either side; a sideways swipe there does what it does over Home (which
/// scrolls only up and down, so GPUI takes it as a scroll). Before, the
/// desk beside Home took no wheel.
#[gpui::test]
fn the_wheel_over_the_desk_beside_home_scrolls_it(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed_library();
    let (_ws, vcx) = open_workspace(cx, &lib, &book, 1440.0);
    vcx.simulate_resize(size(px(1440.0), px(600.0)));
    wait(vcx, "the shorter window", |vcx| {
        vcx.debug_bounds("project-home-v3")
            .is_some_and(|h| h.size.height <= px(600.0))
    });
    let column = b(vcx, "paper-home");
    let head = b(vcx, "v3-home-head");
    let right_desk = point(column.right() + px(80.0), px(300.0));
    let left_desk = point(column.left() - px(80.0), px(300.0));
    assert!(
        column.left() > px(200.0) && right_desk.x < px(1440.0 - 80.0),
        "desk on both sides of Home's column: {column:?}"
    );

    wheel(vcx, right_desk, point(px(0.0), px(-120.0)));
    let down = b(vcx, "v3-home-head");
    assert_eq!(
        down.top() - head.top(),
        px(-120.0),
        "the wheel over the desk right of Home"
    );
    wheel(vcx, left_desk, point(px(0.0), px(120.0)));
    assert_eq!(
        b(vcx, "v3-home-head"),
        head,
        "and back, over the desk left of it"
    );

    // Sideways: over Home itself, then over the desk, the same.
    let numbers = b(vcx, "v3-home-numbers");
    wheel(vcx, numbers.center(), point(px(-80.0), px(0.0)));
    let over_home = b(vcx, "v3-home-head").top() - head.top();
    assert_eq!(
        over_home,
        px(-80.0),
        "a sideways swipe over Home scrolls it"
    );
    wheel(vcx, right_desk, point(px(-80.0), px(0.0)));
    assert_eq!(
        b(vcx, "v3-home-head").top() - head.top(),
        over_home * 2.0,
        "a sideways swipe over the desk as over Home"
    );
    lib.close();
}
