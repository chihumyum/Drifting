//! The wheel over what scrolls in an entry's page ([`dr_ui::wheel`]): the
//! plot grid, and the entries below it as a list and as a board.

use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo,
    nav::{Open, Target},
    workspace::Workspace as Shell,
};
use dr_workspace::{Actor, Workspace};
use gpui::{
    Entity, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, point, px,
    size,
};
use serde_json::{Value, json};

fn call(lib: &Workspace, name: &str, args: Value) -> Value {
    lib.call(&Actor::User, name, args)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"))["output"]
        .clone()
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// An entry with a grid of three rows (all in sight in a page) and `below`
/// entries under it, its page open.
struct Page {
    _dir: tempfile::TempDir,
    entry: String,
}

fn open(cx: &mut TestAppContext, below: usize) -> (Page, &mut VisualTestContext) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    store.close().unwrap();
    let lib = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let modules = json!([{"id": "mod-plot-grid", "kind": "plot_grid", "name": "情节规划"}]);
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-grid", "name": "章", "modules": modules}}),
    );
    let entry = |parent: Option<&str>, title: String| {
        call(
            &lib,
            "entry.create",
            json!({"book": book, "parent": parent, "level": parent.is_none(),
                   "title": title, "template": "tpl-grid"}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let host = entry(None, "第一章".into());
    for i in 1..=below {
        entry(Some(&host), format!("条目 {i:02}"));
    }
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
                book: Some(book.clone()),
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
    let (ws, vcx): (Entity<Shell>, _) = cx.add_window_view(Shell::new);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1280.0), px(860.0)));
    wait_until(vcx, "the book", |cx| {
        ws.read_with(cx, |w, _| w.book.v3().is_some() && w.book_memory_ready())
    });
    let target = Target::Entry {
        id: host.parse().unwrap(),
        module: None,
    };
    ws.update(vcx, |w, cx| w.open(target, Open::KEEP, cx));
    wait_until(vcx, "the page", |cx| {
        cx.debug_bounds("plot-scroll").is_some() && cx.debug_bounds("page-main-under").is_none()
    });
    (
        Page {
            _dir: dir,
            entry: host,
        },
        vcx,
    )
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait_until(
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// One turn of the wheel over the middle of `name`.
fn turn(cx: &mut VisualTestContext, name: &'static str, by: &[f32]) {
    let position = cx.debug_bounds(name).expect(name).center();
    let window = cx.update(|window, _| window.viewport_size());
    assert!(position.y < window.height, "{name} is out of the window");
    let phases = std::iter::once((0.0, TouchPhase::Started));
    for (by, touch_phase) in phases.chain(by.iter().map(|by| (*by, TouchPhase::Moved))) {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), px(by))),
            touch_phase,
            ..ScrollEvent::default()
        });
        pump(cx);
    }
}

/// Where the grid stands: it goes with the page.
fn page(cx: &mut VisualTestContext) -> f32 {
    f32::from(cx.debug_bounds("plot-scroll").expect("the grid").top())
}

/// The author, 2026-12-29: 「鼠标放情节规划器上面时，滚动会失灵」.
#[gpui::test]
fn the_page_scrolls_under_a_wheel_over_its_grid(cx: &mut TestAppContext) {
    let (_page, cx) = open(cx, 30);
    let at = page(cx);
    turn(cx, "plot-scroll", &[-60.0, -60.0]);
    assert_eq!(page(cx), at - 120.0, "down, over the grid");
    turn(cx, "plot-scroll", &[50.0]);
    assert_eq!(page(cx), at - 70.0, "and up");
}

/// The entries below scroll to their end first; the page goes on with the
/// next turn, and a turn of its own does not stop at them.
#[gpui::test]
fn the_entries_below_share_the_wheel_with_the_page(cx: &mut TestAppContext) {
    let (this, cx) = open(cx, 30);
    let list = leak(format!("g2-embedded-scroll-{}", this.entry));
    let sorts = leak(format!("g2-sort-scroll-{}", this.entry));
    // Bring it whole into the window by the page.
    turn(cx, "plot-scroll", &[-300.0]);
    let at = page(cx);
    turn(cx, list, &[-100.0, -100.0]);
    assert_eq!(page(cx), at, "the list moves alone");
    turn(cx, list, &[-9_000.0, -100.0]);
    assert_eq!(page(cx), at, "to its foot");
    turn(cx, list, &[9_000.0]);
    assert_eq!(page(cx), at, "and back to its head");
    turn(cx, list, &[60.0]);
    assert_eq!(page(cx), at + 60.0, "then the page");
    let at = page(cx);
    turn(cx, sorts, &[-40.0]);
    assert_eq!(page(cx), at - 40.0, "the row that sorts them");
}

/// Two entries leave their list nothing to scroll.
#[gpui::test]
fn a_short_list_leaves_the_wheel_to_the_page(cx: &mut TestAppContext) {
    let (this, cx) = open(cx, 2);
    let list = leak(format!("g2-embedded-scroll-{}", this.entry));
    turn(cx, "plot-scroll", &[-250.0]);
    let at = page(cx);
    turn(cx, list, &[50.0]);
    assert_eq!(page(cx), at + 50.0, "up, over the list");
    turn(cx, list, &[-20.0]);
    assert_eq!(page(cx), at + 30.0, "and down");
}
