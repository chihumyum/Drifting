//! The window's top band (`f6-shell.md` §1, §4; the author, 2026-12-06):
//!
//! - 「双击顶部药丸会穿透到MacOS窗口的双击动作」: the band moves the window and
//!   a double click on its bare stretch does what the system says, but a
//!   pill, a Tab or a button on it keeps its presses: a double click on a
//!   pill keeps a preview and nothing else, a press on a pill that moves
//!   drags the pill and not the window, and on Windows the press is the
//!   app's (no listener left it to the system's caption handling).
//! - 「现在打开某个编辑器，药丸行也不会定位露出当前编辑器所在的药丸」: the pill
//!   row brings the open tab's pill into view, and the left column's Tab
//!   row the selected Tab.
//! - Project Home is a pill among the others, as on a phone (the author,
//!   2026-12-28: 「移动端好像作品主页只有在有别的Entry tab的时候才可以关闭，桌面端
//!   应该也这样搞吧？」).
//!
//! On GPUI's test platform over dr-testkit's tiny writing project.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace as Shell,
    nav::{Open, Tab, Target},
    pages::{self, LeftPanel, ShelfPage},
    settings::registry,
    v3::{self, Rendered, sidebar::Sidebar},
    workspace::{CaptionLog, DOCK_NEW, DOCK_ROW, RightTab},
};
use dr_workspace::{Actor, Workspace};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, Render, ScrollDelta, ScrollEvent, ScrollSource, Styled as _, TestAppContext, TouchPhase,
    VisualTestContext, Window, div, point, px, size,
};
use serde_json::json;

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

struct DummyPart;
impl Render for DummyPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A window on `id`'s book, 1440 × 900, both columns shut, motion reduced
/// (the pills show at their width at once).
fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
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
                library: Some(lib.clone()),
                book: Some(id.to_owned()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.0), px(900.0)));
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            if ws.left.open {
                ws.toggle_left(window, cx);
            }
            if ws.right.open {
                ws.toggle_right(window, cx);
            }
        })
    });
    pump(cx);
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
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
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    pump(cx);
    let selector = leak(selector.to_owned());
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// The book's entries, in its order.
fn entries(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |ws, _| {
        ws.book
            .v3()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.id.clone())
            .collect()
    })
}

fn entry(id: &str) -> Target {
    Target::from_key(&format!("entry:{id}")).unwrap()
}

/// The pill of `target`'s tab.
fn pill(target: &Target) -> String {
    format!("dock-pill-{}", target.key())
}

/// The pointer over the pill row: its dots grow into pills.
fn hover_dock(cx: &mut VisualTestContext) {
    let at = bounds(cx, DOCK_ROW).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    pump(cx);
    pump(cx);
}

/// A press of the left button at `at` (the `n`th of a run), as the
/// platform hands it to the window: whether a listener kept it.
fn press(cx: &mut VisualTestContext, at: Point<Pixels>, n: usize) -> bool {
    let result = cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::none(),
                click_count: n,
                first_mouse: false,
            }),
            cx,
        )
    });
    cx.run_until_parked();
    !result.propagate
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>, n: usize) {
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: n,
    });
    pump(cx);
}

/// A double click at `at`: whether each press was kept by a listener.
fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) -> [bool; 2] {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    pump(cx);
    let first = press(cx, at, 1);
    release(cx, at, 1);
    let second = press(cx, at, 2);
    release(cx, at, 2);
    [first, second]
}

fn caption(view: &Entity<Shell>, cx: &mut VisualTestContext) -> CaptionLog {
    view.read_with(cx, |ws, _| ws.caption_log())
}

/// A double click on a preview's pill keeps the preview and does nothing to
/// the window: the caption strip under the pill row hears neither press
/// (before, it zoomed the window: 「双击顶部药丸会穿透到MacOS窗口的双击动
/// 作」), and each press is the app's, so Windows would not take it as the
/// caption's either. On the band's bare stretch a double click is still the
/// caption's (macOS: handed to the system; Windows: the system's own).
#[gpui::test]
fn a_double_click_on_a_pill_keeps_it_and_leaves_the_window_alone(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let ids = entries(&view, cx);
    let (kept, preview) = (entry(&ids[0]), entry(&ids[1]));
    view.update(cx, |ws, cx| {
        ws.open(kept.clone(), Open::KEEP, cx);
        ws.open(preview.clone(), Open::PREVIEW, cx);
    });
    pump(cx);
    let is_preview = |ws: &Shell| {
        ws.nav
            .tabs()
            .iter()
            .any(|tab| matches!(tab, Tab::Leaf(leaf) if leaf.target == preview && leaf.preview))
    };
    assert!(view.read_with(cx, |ws, _| is_preview(ws)));
    hover_dock(cx);
    let at = bounds(cx, &pill(&preview)).center();
    let kept_presses = double_click(cx, at);
    assert!(
        view.read_with(cx, |ws, _| !is_preview(ws)),
        "the double click kept the preview"
    );
    assert_eq!(
        kept_presses,
        [true, true],
        "the app's presses, not the caption's"
    );
    assert_eq!(
        caption(&view, cx),
        CaptionLog::default(),
        "the window untouched"
    );

    // The band's bare stretch, right of the pill row's `+` and left of the
    // moons (the room the row is centred in reaches further, but is bare).
    let bare = point(px(1200.0), px(14.0));
    let new = bounds(cx, DOCK_NEW);
    assert!(
        bare.x > new.right() + px(40.0),
        "beside the pill row: {new:?}"
    );
    let kept_presses = double_click(cx, bare);
    assert_eq!(kept_presses, [false, false], "the caption's presses");
    #[cfg(not(target_os = "windows"))]
    assert_eq!(
        caption(&view, cx),
        CaptionLog {
            presses: 2,
            moves: 0,
            double_clicks: 1
        },
        "the system zooms the window"
    );
}

/// A press on a pill that moves picks the pill up and never moves the
/// window (before, the caption strip under the row armed a window move on
/// the press and started it on the first move: the test platform has no
/// window move to start and failed there).
#[gpui::test]
fn a_press_on_a_pill_that_moves_takes_the_pill_not_the_window(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let ids = entries(&view, cx);
    let (a, b) = (entry(&ids[0]), entry(&ids[1]));
    view.update(cx, |ws, cx| {
        ws.open(a.clone(), Open::KEEP, cx);
        ws.open(b.clone(), Open::KEEP, cx);
    });
    pump(cx);
    hover_dock(cx);
    let from = bounds(cx, &pill(&a)).center();
    assert!(press(cx, from, 1));
    for dx in [3.0, 12.0, 40.0] {
        cx.simulate_mouse_move(
            from + point(px(dx), px(0.0)),
            MouseButton::Left,
            Modifiers::none(),
        );
        pump(cx);
    }
    assert!(
        cx.update(|_, cx| cx.has_active_drag()),
        "the pill is in the hand"
    );
    release(cx, from + point(px(40.0), px(0.0)), 1);
    assert_eq!(caption(&view, cx), CaptionLog::default());
}

/// The Tabs on the right column's band and the buttons on the band (the
/// project buttons by the traffic lights while the left column is shut, the
/// split toggle by the right moons) keep their presses too: a double click
/// on one does only what it does.
#[gpui::test]
fn tabs_and_buttons_on_the_band_keep_their_presses(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    // The left column shut: the buttons by the traffic lights stand over
    // the paper's caption strip (全部项目 left out: with no project row
    // registered here it would show the bookshelf instead).
    for button in ["home", "notifications", "account"] {
        let at = bounds(cx, button).center();
        assert_eq!(double_click(cx, at), [true, true], "{button}");
        // Whatever it opened, put away.
        view.update(cx, |ws, cx| {
            ws.account_open = false;
            ws.notifications_open = false;
            cx.notify();
        });
        pump(cx);
    }
    assert_eq!(caption(&view, cx), CaptionLog::default(), "the buttons");

    // The right column, wide enough for two halves: its Tabs on the band,
    // its split toggle by the moons.
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            ws.toggle_right(window, cx);
            ws.right.width = 1000.0;
            cx.notify();
        })
    });
    wait(&view, cx, "two right halves", |ws, _| {
        ws.right.panes.is_split()
    });
    let tabs = bounds(cx, "right-primary-tabs");
    let at = point(tabs.left() + px(16.0), tabs.center().y);
    assert_eq!(double_click(cx, at), [true, true], "a right Tab");
    let split = view.read_with(cx, |ws, _| ws.right.panes.is_split());
    let toggle = bounds(cx, "split-toggle-right").center();
    assert_eq!(double_click(cx, toggle), [true, true], "the split toggle");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.right.panes.is_split()),
        split,
        "toggled twice"
    );
    assert_eq!(caption(&view, cx), CaptionLog::default(), "Tabs and toggle");
}

/// 全部项目's row puts itself away on a press anywhere off it. The buttons by
/// the traffic lights keep their presses from the band now, and the row's
/// 「点别处收起」 lies under them too: a press on one of them still puts the
/// row away, and 全部项目's own button puts it away on one click (before, its
/// press put the row away and its click brought it straight back down).
#[gpui::test]
fn the_buttons_by_the_traffic_lights_still_put_the_projects_row_away(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|_, cx| dr_shell::pages::set_projects(cx, |_, _, cx| cx.new(|_| DummyPart).into()));
    let down = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.toggle_projects(window, cx)));
        pump(cx);
        assert!(
            view.read_with(cx, |ws, _| ws.projects_open),
            "the row is down"
        );
    };
    let click = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
        pump(cx);
        let kept = press(cx, at, 1);
        release(cx, at, 1);
        kept
    };
    down(&view, cx);
    let at = bounds(cx, "projects").center();
    assert!(click(cx, at));
    assert!(
        view.read_with(cx, |ws, _| !ws.projects_open),
        "全部项目 puts its row away"
    );
    for button in ["home", "notifications", "account"] {
        down(&view, cx);
        let at = bounds(cx, button).center();
        assert!(click(cx, at), "{button}");
        assert!(
            view.read_with(cx, |ws, _| !ws.projects_open),
            "{button} puts the row away"
        );
        view.update(cx, |ws, cx| {
            ws.account_open = false;
            ws.notifications_open = false;
            cx.notify();
        });
        pump(cx);
    }
    assert_eq!(caption(&view, cx), CaptionLog::default());
}

/// The band over the open left column (its Tabs lie under the band now)
/// moves the window on its bare stretch, as the rest of the band does; the
/// buttons on it and the left column's Tabs keep their presses. Before, the
/// bare stretch there did nothing at all.
#[gpui::test]
fn the_band_over_the_left_column_is_the_windows_but_its_buttons_are_their_own(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let _ = sidebar(&view, cx);
    view.update(cx, |ws, cx| {
        ws.left.width = 420.0;
        cx.notify();
    });
    pump(cx);
    let strip = bounds(cx, "left-drag-strip");
    let home = bounds(cx, "home").center();
    assert!(strip.contains(&home), "the buttons stand on the band");
    assert_eq!(double_click(cx, home), [true, true], "home");
    let tab = bounds(cx, "v3-level-tabs").center();
    assert!(tab.y > strip.bottom(), "the Tabs lie under the band");
    double_click(cx, tab);
    assert_eq!(caption(&view, cx), CaptionLog::default(), "home and a Tab");

    let bare = point(strip.right() - px(40.0), strip.center().y);
    assert_eq!(double_click(cx, bare), [false, false]);
    #[cfg(not(target_os = "windows"))]
    assert_eq!(
        caption(&view, cx),
        CaptionLog {
            presses: 2,
            moves: 0,
            double_clicks: 1
        },
        "the bare band over the left column"
    );
}

/// Settings covers the bands under it and has its own at the top of its
/// content (X-w1-10), over a book and over the bookshelf; the way back at the
/// top of its rail stays a button.
#[gpui::test]
fn the_window_moves_by_the_top_of_settings_too(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|_, cx| {
        pages::set_shelf(cx, |_, _, cx| ShelfPage {
            view: cx.new(|_| DummyPart).into(),
            bell: None,
        });
    });
    for shelf in [false, true] {
        view.update_in(cx, |ws, window, cx| {
            if shelf {
                assert!(ws.show_shelf(window, cx));
            }
            ws.open_settings(window, cx);
        });
        pump(cx);
        let before = caption(&view, cx);
        let strip = bounds(cx, "settings-drag-strip");
        assert_eq!(double_click(cx, strip.center()), [false, false]);
        #[cfg(not(target_os = "windows"))]
        {
            let after = caption(&view, cx);
            assert_eq!(after.presses, before.presses + 2, "shelf: {shelf}");
            assert_eq!(after.double_clicks, before.double_clicks + 1);
        }
        #[cfg(target_os = "windows")]
        let _ = before;
        let back = bounds(cx, "settings-close");
        assert!(back.right() <= strip.left(), "the way back is beside it");
        cx.simulate_click(back.center(), Modifiers::none());
        pump(cx);
        assert!(view.read_with(cx, |ws, _| ws.settings.is_none()));
        assert!(cx.debug_bounds("settings-drag-strip").is_none());
    }
}

/// Whether `inner` lies wholly inside `outer` across.
fn within(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    inner.left() >= outer.left() && inner.right() <= outer.right()
}

/// The open tab's pill is brought into view: a page opened at the end of a
/// row too long for its room, one already open far back in it, and a
/// preview replaced in the open tab's place after the row was scrolled away
/// by hand (the author: 「现在打开某个编辑器，药丸行也不会定位露出当前编辑器所
/// 在的药丸」).
#[gpui::test]
fn opening_a_page_brings_its_pill_into_view(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let ids = entries(&view, cx);
    assert!(ids.len() >= 24, "enough entries: {}", ids.len());
    view.update(cx, |ws, cx| {
        for id in &ids[..20] {
            ws.open(entry(id), Open::KEEP, cx);
        }
    });
    pump(cx);
    hover_dock(cx);
    let shown = |cx: &mut VisualTestContext, target: &Target| {
        // The room before the `+`, whose middle the scrolled box ends at:
        // the pills go on under it.
        let (row, new) = (bounds(cx, "dock-scroll"), bounds(cx, DOCK_NEW));
        assert_eq!(row.right(), new.center().x);
        let pill = bounds(cx, &pill(target));
        pill.left() >= row.left() && pill.right() <= new.left()
    };
    // Before (2026-12-06) nothing scrolled: the shell's double click on a
    // pill took the place of the dock's own work on its pills.
    assert!(shown(cx, &entry(&ids[19])), "the last opened");
    assert!(!shown(cx, &entry(&ids[0])), "the row overflows");

    // One already open, far back: activated, it comes into view.
    view.update(cx, |ws, cx| ws.open(entry(&ids[0]), Open::KEEP, cx));
    pump(cx);
    assert!(shown(cx, &entry(&ids[0])), "an open tab activated");

    // A preview at the end; the row scrolled back by hand; another preview
    // in its place: in view again.
    view.update(cx, |ws, cx| ws.open(entry(&ids[20]), Open::PREVIEW, cx));
    pump(cx);
    assert!(shown(cx, &entry(&ids[20])), "a new preview");
    let over = bounds(cx, "dock-scroll").center();
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(4000.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    pump(cx);
    assert!(!shown(cx, &entry(&ids[20])), "scrolled away by hand");
    view.update(cx, |ws, cx| ws.open(entry(&ids[21]), Open::PREVIEW, cx));
    pump(cx);
    let replaced = view.read_with(cx, |ws, _| ws.nav.tabs().len());
    assert_eq!(replaced, 21, "the preview took the last one's place");
    assert!(shown(cx, &entry(&ids[21])), "the preview in its place");

    // Opened while the row is folded to its dots: in view once it opens.
    cx.simulate_mouse_move(point(px(700.0), px(500.0)), None, Modifiers::none());
    pump(cx);
    cx.executor().advance_clock(Duration::from_millis(600));
    pump(cx);
    view.update(cx, |ws, cx| ws.open(entry(&ids[2]), Open::KEEP, cx));
    pump(cx);
    hover_dock(cx);
    assert!(shown(cx, &entry(&ids[2])), "opened while folded");
}

fn sidebar(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Sidebar> {
    if !view.read_with(cx, |ws, _| ws.left.open) {
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.toggle_left(window, cx)));
    }
    wait(view, cx, "the left column", |ws, _| ws.v3_sidebar.is_some());
    view.read_with(cx, |ws, _| ws.v3_sidebar.clone().unwrap())
}

/// Three more Tabs with long names, last in the row: the Tab row is longer
/// than a narrow column.
fn more_tabs(lib: &Workspace, id: &str) {
    for title in ["验收层级甲乙丙丁", "验收层级戊己庚辛", "验收层级壬癸子丑"]
    {
        let made = lib
            .call(
                &Actor::User,
                "entry.create",
                json!({"book": id, "title": title, "template": "tpl-group"}),
            )
            .unwrap();
        let entry = made["output"]["id"].as_str().unwrap().to_owned();
        lib.call(
            &Actor::User,
            "tab.put",
            json!({"book": id, "mount": {"kind": "entry", "entry": entry}}),
        )
        .unwrap();
    }
}

/// The left column's Tab row, too long for a narrow column, brings the
/// selected Tab into view whenever it changes (here as the 「新建」 page and
/// the debug bridge choose it; a click and ← → choose the same way).
#[gpui::test]
fn the_selected_left_tab_scrolls_into_view(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    more_tabs(&lib, &id);
    let (view, cx) = open(cx, &lib, &id);
    let sidebar = sidebar(&view, cx);
    view.update(cx, |ws, cx| {
        ws.left.width = 260.0;
        cx.notify();
    });
    pump(cx);
    let tabs: Vec<(String, String)> = sidebar.read_with(cx, |s, cx| {
        s.state(cx)["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                (
                    t["id"].as_str().unwrap().to_owned(),
                    t["name"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    });
    assert!(tabs.len() >= 6, "{tabs:?}");
    let strip = bounds(cx, "v3-tab-strip");
    let option = |name: &str| format!("v3-level-tabs-{name}");
    let (last_id, last) = tabs.last().unwrap().clone();
    assert!(
        !within(bounds(cx, &option(&last)), strip),
        "the last Tab lies past the column's edge: {strip:?}"
    );
    sidebar.update(cx, |s, cx| s.select(&last_id, cx));
    pump(cx);
    pump(cx);
    assert!(within(bounds(cx, &option(&last)), strip), "chosen: in view");
    let (first_id, first) = tabs.first().unwrap().clone();
    sidebar.update(cx, |s, cx| s.select(&first_id, cx));
    pump(cx);
    pump(cx);
    assert!(within(bounds(cx, &option(&first)), strip), "and back");
}

/// 2026-12-09: when the left column fills, the manage-tabs button stays right
/// beside the Tabs strip (to the left of the Board/Islands layout switcher)
/// instead of jumping past the layout switcher.
#[gpui::test]
fn manage_tabs_button_stays_right_of_tabs_when_filled(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let _sidebar = sidebar(&view, cx);
    pump(cx);
    let unfilled_strip = bounds(cx, "v3-tab-strip");
    let unfilled_manage = bounds(cx, "v3-tab-manage");
    assert!(
        unfilled_manage.left() >= unfilled_strip.right(),
        "unfilled: manage right of tabs ({unfilled_strip:?}, {unfilled_manage:?})"
    );
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(dr_shell::workspace::FillPlace::Left, window, cx);
    });
    wait(&view, cx, "left fill", |ws, _| {
        ws.is_filled(dr_shell::workspace::FillPlace::Left)
    });
    pump(cx);
    let filled_strip = bounds(cx, "v3-tab-strip");
    let filled_manage = bounds(cx, "v3-tab-manage");
    let fill_controls = bounds(cx, "v5-left-fill-controls");
    assert!(
        filled_manage.left() >= filled_strip.right(),
        "filled: manage stays right of tabs ({filled_strip:?}, {filled_manage:?})"
    );
    assert!(
        filled_manage.right() <= fill_controls.left(),
        "filled: manage stays left of Board/Islands controls ({filled_manage:?}, {fill_controls:?})"
    );
    assert!(
        (filled_manage.left() - unfilled_manage.left()).abs() < px(4.0),
        "manage button stays at the same position when filled: {unfilled_manage:?} vs {filled_manage:?}"
    );
}

/// A panel the shell keeps while it is not shown, with a field in it.
struct KeptPart(FocusHandle);
impl Render for KeptPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "kept-part".into())
            .track_focus(&self.0)
            .size_full()
    }
}

/// The keyboard in the right column when the column closes, shows another
/// Tab or lets go of the field that had it does not go with it: the
/// window's buttons and shortcuts still answer. Whether the panel is made
/// again each time (审阅) or kept (素材库).
#[gpui::test]
fn the_keyboard_is_not_lost_with_the_right_column(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|_, cx| {
        dr_shell::pages::set_projects(cx, |_, _, cx| cx.new(|_| DummyPart).into());
        dr_shell::pages::set_library(cx, |_, _, cx| LeftPanel {
            head: cx.new(|_| DummyPart).into(),
            body: cx.new(|cx| KeptPart(cx.focus_handle())).into(),
        });
    });
    let still = |cx: &mut VisualTestContext| (0..4).for_each(|_| pump(cx));
    let open_column = |cx: &mut VisualTestContext, open: bool| {
        cx.update(|window, cx| {
            view.update(cx, |ws, cx| {
                if ws.right.open != open {
                    ws.toggle_right(window, cx)
                }
            })
        });
        still(cx);
    };
    // As a press on the column's Tab does it.
    let show = |cx: &mut VisualTestContext, tab: RightTab| {
        if view.read_with(cx, |ws, _| ws.right.panes.focused_tab()) == tab {
            return;
        }
        let nth = RightTab::ORDER.iter().position(|t| *t == tab).unwrap();
        let tabs = bounds(cx, "right-primary-tabs");
        let width = tabs.size.width / RightTab::ORDER.len() as f32;
        let at = point(tabs.left() + width * (nth as f32 + 0.5), tabs.center().y);
        press(cx, at, 1);
        release(cx, at, 1);
        still(cx);
        let shown = view.read_with(cx, |ws, _| ws.right.panes.focused_tab());
        assert_eq!(shown, tab);
    };
    let answers = |cx: &mut VisualTestContext| {
        let books = bounds(cx, "projects").center();
        cx.simulate_mouse_move(books, None, Modifiers::none());
        press(cx, books, 1);
        release(cx, books, 1);
        still(cx);
        let open = view.read_with(cx, |ws, _| ws.projects_open);
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.set_projects_open(false, window, cx)));
        still(cx);
        open
    };
    let home = view.read_with(cx, |ws, _| ws.focus_handle().clone());
    assert!(answers(cx), "to begin with");
    let mut out = vec![];
    for (tab, field) in [
        (RightTab::Review, "review-primary-new-floating"),
        (RightTab::Library, "kept-part"),
    ] {
        for how in ["closed", "another Tab", "immersed", "let go"] {
            open_column(cx, true);
            show(cx, tab);
            let at = bounds(cx, field).center();
            cx.simulate_click(at, Modifiers::none());
            still(cx);
            let held = cx.update(|window, cx| window.focused(cx));
            assert!(held.is_some_and(|held| held != home), "{tab:?}: held");
            match how {
                "closed" => open_column(cx, false),
                "another Tab" => show(cx, RightTab::Stats),
                "immersed" => {
                    for on in [true, false] {
                        view.update(cx, |ws, cx| ws.set_immersive(on, cx));
                        still(cx);
                    }
                }
                // The field goes, the column stays.
                _ => cx.simulate_keystrokes("escape"),
            }
            out.push((tab, how, answers(cx)));
            cx.update(|window, cx| home.focus(window, cx));
            still(cx);
        }
    }
    let lost: Vec<_> = out.iter().filter(|(.., answers)| !answers).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

const HOME: &str = "dock-pill-home";

fn seen(cx: &mut VisualTestContext, selector: &str) -> bool {
    pump(cx);
    cx.debug_bounds(leak(selector.to_owned())).is_some()
}

/// The pills from left to right.
fn row(cx: &mut VisualTestContext, pills: &[&str]) -> Vec<usize> {
    let mut at = Vec::new();
    for (n, pill) in pills.iter().enumerate() {
        if seen(cx, pill) {
            at.push((n, bounds(cx, pill).left()));
        }
    }
    at.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    at.into_iter().map(|(n, _)| n).collect()
}

fn front(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Target> {
    view.read_with(cx, |ws, _| ws.nav.current().cloned())
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let at = bounds(cx, selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    pump(cx);
    press(cx, at, 1);
    release(cx, at, 1);
}

/// With nothing else open Project Home's pill is there and cannot be closed;
/// among others it goes like one of them, by its close stroke, the middle
/// button or ⌘W, and the torii brings it back after the last.
#[gpui::test]
fn project_home_is_a_pill_that_closes_once_another_is_open(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    hover_dock(cx);
    assert!(seen(cx, HOME));
    assert!(!seen(cx, "dock-pill-home-close"), "it is all there is");
    cx.dispatch_action(dr_shell::actions::CloseActiveTab);
    let at = bounds(cx, HOME).center();
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
    assert!(seen(cx, HOME), "neither closes it");

    let ids = entries(&view, cx);
    let (a, b) = (entry(&ids[0]), entry(&ids[1]));
    view.update(cx, |ws, cx| {
        ws.open(a.clone(), Open::KEEP, cx);
        ws.open(b.clone(), Open::KEEP, cx);
    });
    hover_dock(cx);
    let (pill_a, pill_b) = (pill(&a), pill(&b));
    let pills = [HOME, pill_a.as_str(), pill_b.as_str()];
    assert_eq!(row(cx, &pills), [0, 1, 2], "the first of them");
    click(cx, HOME);
    assert_eq!(front(&view, cx), None);
    // ⌘W: the one after it comes forward.
    cx.dispatch_action(dr_shell::actions::CloseActiveTab);
    assert_eq!(row(cx, &pills), [1, 2]);
    assert_eq!(front(&view, cx), Some(a.clone()));
    let kept = view.read_with(cx, |ws, _| serde_json::to_value(ws.layout()).unwrap());
    assert_eq!(kept["home"], json!(null), "kept so with the book");

    cx.dispatch_action(dr_shell::actions::ShowProjectHome);
    assert_eq!(row(cx, &pills), [1, 2, 0], "the torii brings it back");
    assert_eq!(front(&view, cx), None);
    hover_dock(cx);
    click(cx, "dock-pill-home-close");
    assert_eq!(row(cx, &pills), [1, 2]);
    assert_eq!(front(&view, cx), Some(b.clone()), "the one before it");

    // Every other closed, it is what is left.
    for _ in 0..2 {
        cx.dispatch_action(dr_shell::actions::CloseActiveTab);
    }
    assert_eq!(row(cx, &pills), [0]);
    assert!(!seen(cx, "dock-pill-home-close"));
}

/// The author, 2026-12-28: 「应该记号前面和文字最后边，相对于药丸外侧空白都
/// 一样吧？」. What a pill holds begins where its mark shows and ends with its
/// name: its close stroke, in the mark's place under the hand, takes no room.
#[gpui::test]
fn a_pill_holds_its_mark_and_its_name_and_no_room_for_more(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let ids = entries(&view, cx);
    let a = entry(&ids[0]);
    view.update(cx, |ws, cx| ws.open(a.clone(), Open::KEEP, cx));
    hover_dock(cx);
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.6);
    for of in [HOME.to_owned(), pill(&a)] {
        let held = bounds(cx, &of);
        let mark = bounds(cx, &format!("{of}-mark"));
        let name = bounds(cx, &format!("{of}-name"));
        let close = bounds(cx, &format!("{of}-close"));
        assert!(near(name.right(), held.right()), "{of}: {name:?} {held:?}");
        assert!(mark.left() <= held.left() && mark.right() < name.left());
        assert!(near(close.center().x, mark.center().x), "{of}: {close:?}");
        assert!(near(close.center().y, name.center().y), "{of}: {close:?}");
        assert!(close.right() <= name.left(), "{of}: clear of the name");
    }
}

/// The author, 2026-12-28: 「药丸应该沿整个窗口宽度居中，而不是沿左栏那些按钮到
/// 右栏按钮之间的空白区域宽度居中」: at rest, grown and beside an open column.
/// Only a column that reaches it moves it.
#[gpui::test]
fn the_pill_row_is_in_the_middle_of_the_window(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let ids = entries(&view, cx);
    view.update(cx, |ws, cx| ws.open(entry(&ids[0]), Open::KEEP, cx));
    pump(cx);
    let middle = |cx: &mut VisualTestContext| {
        let window = cx.update(|window, _| window.viewport_size().width);
        (bounds(cx, DOCK_ROW).center().x - window / 2.0).abs()
    };
    assert!(middle(cx) < px(0.6), "at rest");
    hover_dock(cx);
    assert!(middle(cx) < px(0.6), "grown");
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.left.width = 300.0;
    });
    pump(cx);
    assert!(middle(cx) < px(0.6), "beside a column");
    view.update(cx, |ws, cx| {
        ws.left.width = 640.0;
        cx.notify();
    });
    pump(cx);
    let (row, new) = (bounds(cx, DOCK_ROW), bounds(cx, DOCK_NEW));
    assert!(row.left() >= px(640.0), "clear of the column: {row:?}");
    assert!(new.right() <= row.right() + px(0.6), "whole: {new:?}");
}

/// ⌃Tab goes round with it, and a pill put down before it stands there.
#[gpui::test]
fn project_home_has_its_turn_and_its_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let ids = entries(&view, cx);
    let (a, b) = (entry(&ids[0]), entry(&ids[1]));
    view.update(cx, |ws, cx| {
        ws.open(a.clone(), Open::KEEP, cx);
        ws.open(b.clone(), Open::KEEP, cx);
    });
    let (pill_a, pill_b) = (pill(&a), pill(&b));
    let pills = [HOME, pill_a.as_str(), pill_b.as_str()];
    for at in [None, Some(&a), Some(&b)] {
        cx.dispatch_action(dr_shell::actions::NextTab);
        assert_eq!(front(&view, cx).as_ref(), at);
    }
    cx.dispatch_action(dr_shell::actions::PreviousTab);
    assert_eq!(front(&view, cx).as_ref(), Some(&a));

    hover_dock(cx);
    let from = bounds(cx, HOME).center();
    let to = bounds(cx, &pill_a);
    press(cx, from, 1);
    for at in [
        from + point(px(4.0), px(0.0)),
        from + point(px(30.0), px(0.0)),
        point(to.right() + px(6.0), from.y),
    ] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        pump(cx);
    }
    release(cx, point(to.right() + px(6.0), from.y), 1);
    pump(cx);
    let kept = view.read_with(cx, |ws, _| ws.layout().home);
    assert_eq!(kept, Some(1), "after the first");
    assert_eq!(front(&view, cx).as_ref(), Some(&a), "the page stays");
    // It is no half of a page.
    let tabs = view.read_with(cx, |ws, _| ws.nav.tabs().len());
    let from = bounds(cx, HOME).center();
    press(cx, from, 1);
    for at in [from + point(px(4.0), px(0.0)), point(px(400.0), px(500.0))] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        pump(cx);
    }
    release(cx, point(px(400.0), px(500.0)), 1);
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.nav.tabs().len(), tabs);
        assert!(ws.nav.tabs().iter().all(|tab| matches!(tab, Tab::Leaf(_))));
    });
    assert_eq!(row(cx, &pills), [1, 0, 2]);
}
