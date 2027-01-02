//! The phone's workspace (docs/rust-rewrite/phone.md), under a finger: one
//! paper over its panels, pushed aside, filled, pulled back; the timeline
//! from the foot; the open papers in the foot row; the fore-edge.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads, over
//! dr-testkit's tiny writing project.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace as Shell,
    nav::{Open, Target},
    pages::{self, BottomPanel},
    settings::registry,
    v3::{self, Rendered},
    workspace::{
        RightTab, Side,
        phone::{StandInKeyboard, stand::Stand},
    },
};
use dr_workspace::Workspace;
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, Focusable, IntoElement, Pixels, PlatformInput,
    Point, Render, Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext,
    Window, div, point, px, size,
};
use serde_json::json;

const W: f32 = 393.0;
const H: f32 = 852.0;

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

/// A text a few windows long.
struct Long;

impl Render for Long {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w_full().h(px(4000.0))
    }
}
impl Render for DummyPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A phone's window on `id`'s book, motion reduced.
fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    open_with(cx, lib, id, SettingsFile::in_memory())
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
    settings: SettingsFile,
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
            settings,
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        pages::set_projects(cx, |_, _, cx| cx.new(|_| DummyPart).into());
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        pages::add_v3_bottom_panel(cx, |_, _, cx| Some(BottomPanel::new(cx.new(|_| DummyPart))));
        dr_ui::touch::set_phone(true, cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(W), px(H)));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if view.read_with(cx, |ws, _| ws.book.v3().is_some()) {
            break;
        }
        assert!(Instant::now() < deadline, "timed out waiting for the book");
        std::thread::sleep(Duration::from_millis(2));
    }
    pump(cx);
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn touch(cx: &mut VisualTestContext, id: u64, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(id),
                phase,
                position: at,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

/// A finger from `from`, by `by`, lifted.
fn swipe(cx: &mut VisualTestContext, from: (f32, f32), by: (f32, f32)) {
    let at = |t: f32| point(px(from.0 + by.0 * t), px(from.1 + by.1 * t));
    touch(cx, 1, TouchPhase::Started, at(0.0));
    for i in 1..=8 {
        touch(cx, 1, TouchPhase::Moved, at(i as f32 / 8.0));
    }
    touch(cx, 1, TouchPhase::Ended, at(1.0));
    pump(cx);
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, 1, TouchPhase::Started, at);
    touch(cx, 1, TouchPhase::Ended, at);
    pump(cx);
}

fn stand(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Stand {
    view.read_with(cx, |ws, cx| ws.stand(cx))
}

fn seen(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
    pump(cx);
    cx.debug_bounds(selector)
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    seen(cx, selector).unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// The first `n` entries of the book.
fn entries(view: &Entity<Shell>, cx: &mut VisualTestContext, n: usize) -> Vec<Target> {
    let papers: Vec<Target> = view.read_with(cx, |ws, _| {
        let book = ws.book.v3().unwrap();
        let ids = book.entries.iter().map(|e| format!("entry:{}", e.id));
        ids.filter_map(|key| Target::from_key(&key))
            .take(n)
            .collect()
    });
    assert_eq!(papers.len(), n);
    papers
}

/// The chapters: the entries with prose, in the book's order.
fn chapters(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Target> {
    view.read_with(cx, |ws, _| {
        let mut ids: Vec<String> = Vec::new();
        for body in &ws.book.v3().unwrap().manuscript {
            if !ids.contains(&body.entry) {
                ids.push(body.entry.clone());
            }
        }
        ids.iter()
            .map(|id| Target::from_key(&format!("entry:{id}")).unwrap())
            .collect()
    })
}

fn show(view: &Entity<Shell>, cx: &mut VisualTestContext, target: &Target) {
    cx.update(|_, cx| {
        view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    });
    pump(cx);
}

fn front(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |ws, _| ws.nav.current().map(Target::key))
}

#[gpui::test]
fn a_swipe_pushes_the_paper_and_a_strip_of_it_stays(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    assert_eq!(
        stand(&view, cx),
        Stand::Paper,
        "a phone starts on its paper"
    );
    assert!(seen(cx, "phone-left").is_none());

    swipe(cx, (200.0, 400.0), (30.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Paper, "a short push falls back");
    swipe(cx, (200.0, 400.0), (120.0, 6.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    assert_eq!(bounds(cx, "phone-paper").left(), px(W - 52.0));
    assert_eq!(bounds(cx, "phone-left").size.width, px(W - 52.0));

    // Its strip, tapped, brings it back.
    tap(cx, point(px(W - 20.0), px(400.0)));
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert_eq!(bounds(cx, "phone-paper").left(), px(0.0));

    swipe(cx, (300.0, 400.0), (-120.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Right));
    assert_eq!(bounds(cx, "phone-right").size.width, px(W - 52.0));
    swipe(cx, (200.0, 400.0), (120.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Paper);
}

#[gpui::test]
fn a_finger_the_system_takes_puts_the_paper_back(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let at = |x: f32| point(px(x), px(400.0));
    touch(cx, 1, TouchPhase::Started, at(100.0));
    touch(cx, 1, TouchPhase::Moved, at(180.0));
    touch(cx, 1, TouchPhase::Moved, at(300.0));
    assert!(bounds(cx, "phone-paper").left() > px(100.0), "it follows");
    touch(cx, 1, TouchPhase::Cancelled, at(300.0));
    pump(cx);
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert_eq!(bounds(cx, "phone-paper").left(), px(0.0));
    // And the next push works.
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
}

#[gpui::test]
fn an_open_panel_pushed_on_fills_the_window(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    swipe(cx, (100.0, 700.0), (60.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::SideFull(Side::Left));
    assert!(
        seen(cx, "phone-paper").is_none(),
        "the paper is off the window"
    );
    assert_eq!(bounds(cx, "phone-left").size.width, px(W));
    // The projects drop over it and leave it as it is.
    for open in [true, false] {
        cx.dispatch_action(dr_shell::actions::ToggleProjects);
        pump(cx);
        assert_eq!(view.read_with(cx, |ws, _| ws.projects_open), open);
        assert_eq!(stand(&view, cx), Stand::SideFull(Side::Left));
    }
    // Pushed out it rests at its half, and goes on when the finger does.
    let at = |x: f32| point(px(x), px(700.0));
    touch(cx, 1, TouchPhase::Started, at(380.0));
    touch(cx, 1, TouchPhase::Moved, at(360.0));
    touch(cx, 1, TouchPhase::Moved, at(320.0));
    assert_eq!(bounds(cx, "phone-paper").left(), px(W - 52.0));
    touch(cx, 1, TouchPhase::Moved, at(290.0));
    assert_eq!(bounds(cx, "phone-paper").left(), px(W - 52.0));
    touch(cx, 1, TouchPhase::Moved, at(180.0));
    assert_eq!(bounds(cx, "phone-paper").left(), px(W - 52.0 - 100.0));
    touch(cx, 1, TouchPhase::Ended, at(180.0));
    pump(cx);
    assert_eq!(stand(&view, cx), Stand::Paper);
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    swipe(cx, (100.0, 700.0), (60.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::SideFull(Side::Left));
    // Or one step at a time.
    swipe(cx, (300.0, 700.0), (-40.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    swipe(cx, (300.0, 700.0), (-70.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Paper);

    // The panel on the right as well, whichever of its Tabs is on it.
    for (i, tab) in RightTab::ORDER.into_iter().enumerate() {
        cx.update(|_, cx| {
            view.update(cx, |ws, cx| {
                let pane = ws.right.panes.focused;
                ws.right.panes.click(pane, tab);
                cx.notify();
            })
        });
        swipe(cx, (300.0, 700.0), (-120.0, 0.0));
        assert_eq!(stand(&view, cx), Stand::Side(Side::Right), "Tab {i}");
        assert!(seen(cx, "phone-fill-right").is_some(), "Tab {i}: its moon");
        swipe(cx, (300.0, 700.0), (-60.0, 0.0));
        assert_eq!(stand(&view, cx), Stand::SideFull(Side::Right), "Tab {i}");
        assert_eq!(bounds(cx, "phone-right").size.width, px(W));
        // Over the foot row it goes back a step at a time, whatever a finger
        // moves in the panel itself.
        let moon = bounds(cx, "phone-moon-left").center();
        let (x, foot) = (f32::from(moon.x), f32::from(moon.y));
        for back in [Stand::Side(Side::Right), Stand::Paper] {
            swipe(cx, (x, foot), (120.0, 0.0));
            assert_eq!(stand(&view, cx), back, "Tab {i}");
        }
    }
}

#[gpui::test]
fn the_statistics_are_an_overview_or_the_charts_however_wide(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            let pane = ws.right.panes.focused;
            ws.right.panes.click(pane, RightTab::Stats);
            ws.stand_at(Stand::Side(Side::Right), window, cx);
        })
    });
    pump(cx);
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen(cx, "rhythm-plot").is_none() {
        assert!(Instant::now() < deadline, "the numbers are read");
        std::thread::sleep(Duration::from_millis(5));
        pump(cx);
    }
    let fill = |cx: &mut VisualTestContext| {
        let full = bounds(cx, "phone-fill-right").center();
        tap(cx, full);
    };
    // Filled it is the overview still, only wider.
    assert!(seen(cx, "stats-filled-root").is_none());
    fill(cx);
    assert_eq!(stand(&view, cx), Stand::SideFull(Side::Right));
    assert!(seen(cx, "stats-filled-root").is_none());
    assert!(seen(cx, "rhythm-plot").is_some());
    fill(cx);
    // The other Tab has the charts, half the window or all of it.
    let charts = bounds(cx, "stats-primary-tabs-图表");
    tap(cx, charts.center());
    pump(cx);
    let held = |cx: &mut VisualTestContext, wide: Pixels| {
        let page = bounds(cx, "stats-filled-root");
        assert_eq!(page.size.width, wide);
        assert!(page.top() >= charts.bottom(), "under its Tabs");
        for card in [
            "dash-heatmap-card",
            "dash-daily-trend-card",
            "dash-length-rhythm",
        ] {
            let card_at = bounds(cx, card);
            assert!(
                card_at.left() >= page.left() && card_at.right() <= page.right(),
                "{card}: {card_at:?}"
            );
        }
    };
    let half = bounds(cx, "phone-right").size.width;
    assert!(half < px(W));
    held(cx, half);
    fill(cx);
    held(cx, px(W));
    // Another Tab and back, and they are still there.
    for tab in [RightTab::Relations, RightTab::Stats] {
        cx.update(|_, cx| {
            view.update(cx, |ws, cx| {
                let pane = ws.right.panes.focused;
                ws.right.panes.click(pane, tab);
                cx.notify();
            })
        });
        pump(cx);
        assert_eq!(stand(&view, cx), Stand::SideFull(Side::Right));
    }
    assert!(seen(cx, "stats-filled-root").is_some());
    // Its moon again, and it is half the window.
    fill(cx);
    assert_eq!(stand(&view, cx), Stand::Side(Side::Right));
    assert!(seen(cx, "stats-filled-root").is_some());
    let overview = bounds(cx, "stats-primary-tabs-概况").center();
    tap(cx, overview);
    pump(cx);
    assert!(seen(cx, "stats-filled-root").is_none());
}

#[gpui::test]
fn the_timeline_comes_up_from_the_foot(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    // From a round of the row: the pills between them are the papers'.
    let foot = bounds(cx, "phone-new").center();
    let foot = (f32::from(foot.x), f32::from(foot.y));
    swipe(cx, foot, (4.0, -120.0));
    assert_eq!(stand(&view, cx), Stand::Foot);
    let sheet = bounds(cx, "phone-timeline");
    assert_eq!(
        sheet.top(),
        px((H * 0.46_f32).round()),
        "the paper keeps 46%"
    );
    // No panel is pushed out while it is up.
    swipe(cx, (100.0, 200.0), (120.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Foot);
    // Its own top edge takes it on, and down again.
    let edge = (W / 2.0, f32::from(sheet.top()) + 10.0);
    swipe(cx, edge, (0.0, -200.0));
    assert_eq!(stand(&view, cx), Stand::FootFull);
    assert_eq!(bounds(cx, "phone-timeline").top(), px(0.0));
    swipe(cx, foot, (0.0, 100.0));
    assert_eq!(stand(&view, cx), Stand::Foot);
    swipe(cx, foot, (0.0, 100.0));
    assert_eq!(stand(&view, cx), Stand::Paper);
    // A tap on its button, on its edge, and on its button again.
    let toggle = bounds(cx, "phone-timeline-toggle").center();
    tap(cx, toggle);
    assert_eq!(stand(&view, cx), Stand::Foot);
    let grip = bounds(cx, "phone-timeline-grip").center();
    tap(cx, grip);
    assert_eq!(stand(&view, cx), Stand::FootFull);
    let grip = bounds(cx, "phone-timeline-grip").center();
    tap(cx, grip);
    assert_eq!(stand(&view, cx), Stand::Foot);
    let toggle = bounds(cx, "phone-timeline-toggle").center();
    tap(cx, toggle);
    assert_eq!(stand(&view, cx), Stand::Paper);
}

/// The rounds at the paper's lower right stand on the timeline while a
/// finger brings it up or down, and go nowhere else in between: neither
/// leaves, and neither jumps when the timeline is down (the author,
/// 2026-12-26: 「三点按钮也会抽动一下」).
#[gpui::test]
fn the_rounds_ride_on_the_timeline(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(0);
    show(&view, cx, &chapter);
    let foot = bounds(cx, "phone-new").center();
    let low = bounds(cx, "phone-more");
    let toggle = bounds(cx, "phone-timeline-toggle");
    assert_eq!(low.top(), toggle.top(), "beside each other");
    assert!(low.right() < toggle.left(), "⋯ is left of the timeline's");
    view.update_in(cx, |ws, window, cx| ws.stand_at(Stand::Foot, window, cx));
    pump(cx);
    let edge = bounds(cx, "phone-timeline").top();
    let over = |b: Bounds<Pixels>, edge: Pixels| f32::from(edge - b.bottom());
    assert_eq!(over(bounds(cx, "phone-more"), edge), 4.0);
    // Pulled down step by step.
    let at = point(px(f32::from(foot.x)), edge + px(8.0));
    touch(cx, 1, TouchPhase::Started, at);
    let mut last = bounds(cx, "phone-more").top();
    for i in 1..=60 {
        let by = px(i as f32 * 8.0);
        touch(cx, 1, TouchPhase::Moved, at + point(px(0.0), by));
        let more = bounds(cx, "phone-more");
        assert!(more.top() >= last, "step {i}: {more:?}");
        assert!(more.top() - last <= px(24.0), "step {i}: {more:?} {last:?}");
        assert!(more.bottom() <= low.bottom(), "step {i}");
        if let Some(edge) = seen(cx, "phone-timeline").map(|b| b.top())
            && more.bottom() < low.bottom()
        {
            assert!((over(more, edge) - 4.0).abs() <= 1.0, "step {i}");
        }
        last = more.top();
    }
    touch(cx, 1, TouchPhase::Ended, at + point(px(0.0), px(480.0)));
    pump(cx);
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert_eq!(bounds(cx, "phone-more"), low);
}

/// The shell's round buttons are one size, and stand one over another (the
/// author, 2026-12-27: 「我看起来它们的尺寸好像有些区别」).
#[gpui::test]
fn the_rounds_are_all_of_one_size(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(0);
    show(&view, cx, &chapter);
    let [left, new, right, more, timeline, close] = [
        "phone-moon-left",
        "phone-new",
        "phone-moon-right",
        "phone-more",
        "phone-timeline-toggle",
        "phone-close-page",
    ]
    .map(|round| bounds(cx, round));
    for round in [left, new, right, more, timeline, close] {
        assert_eq!(round.size, size(px(44.0), px(44.0)), "{round:?}");
    }
    assert_eq!(left.left(), px(W) - right.right());
    assert_eq!(timeline.left(), right.left());
    assert_eq!(close.left(), right.left());
    assert_eq!(more.left(), new.left());
}

/// Many a phone's window is no whole number of points high. The timeline is
/// down all the same, the paper as high as the window, and what stands on
/// its foot clear of the row.
#[gpui::test]
fn a_window_of_broken_points_has_its_timeline_down(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let (w, h) = (1080.0 / 2.625, 2400.0 / 2.625);
    cx.simulate_resize(size(px(w), px(h)));
    let chapter = chapters(&view, cx).remove(0);
    show(&view, cx, &chapter);
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert!(seen(cx, "phone-timeline").is_none());
    let paper = bounds(cx, "phone-paper");
    assert!(
        (f32::from(paper.bottom()) - h).abs() < 1.0,
        "{paper:?} in {h}"
    );
    let more = bounds(cx, "phone-more");
    let row = bounds(cx, "phone-foot");
    assert!(more.bottom() <= row.top(), "{more:?} {row:?}");
}

/// A phone wide enough for a few pills beside each other.
fn wide(cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(640.0), px(H)));
    pump(cx);
}

#[gpui::test]
fn the_foot_row_holds_the_open_papers(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    show(&view, cx, &chapters[1]);
    assert_eq!(front(&view, cx), Some(chapters[1].key()));
    // Along the pills, where they all fit: the paper beside.
    wide(cx);
    let at = bounds(cx, "phone-pill-2").center();
    let at = (f32::from(at.x), f32::from(at.y));
    swipe(cx, at, (60.0, 0.0));
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    swipe(cx, at, (60.0, 0.0));
    assert_eq!(front(&view, cx), None, "Project Home is the first paper");
    swipe(cx, at, (60.0, 0.0));
    assert_eq!(front(&view, cx), None);
    // With a panel over the paper a finger along them moves neither.
    for (by, side) in [(120.0, Side::Left), (-120.0, Side::Right)] {
        swipe(cx, (200.0, 400.0), (by, 0.0));
        let pill = bounds(cx, "phone-pill-1").center();
        let (x, y) = (f32::from(pill.x), f32::from(pill.y));
        for along in [-by, by] {
            swipe(cx, (x, y), (along, 0.0));
            assert_eq!(stand(&view, cx), Stand::Side(side));
            assert_eq!(front(&view, cx), None);
        }
        swipe(cx, (200.0, 400.0), (-by, 0.0));
        assert_eq!(stand(&view, cx), Stand::Paper);
    }
    // A tap goes to one, and what is over the paper goes.
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    let pill = bounds(cx, "phone-pill-2").center();
    tap(cx, pill);
    assert_eq!(front(&view, cx), Some(chapters[1].key()));
    assert_eq!(stand(&view, cx), Stand::Paper);
}

/// More papers than the row holds: all of them are in it, it slides under a
/// finger without another coming forward, and goes to the one in front.
#[gpui::test]
fn more_papers_than_fit_slide_along_the_foot_row(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let papers = entries(&view, cx, 12);
    for paper in &papers {
        show(&view, cx, paper);
    }
    let row = bounds(cx, "phone-papers-scroll");
    let inside = |b: Bounds<Pixels>| b.left() >= row.left() && b.right() <= row.right();
    assert!(inside(bounds(cx, "phone-pill-12")), "the one in front");
    assert!(!inside(bounds(cx, "phone-pill-1")));
    let y = f32::from(row.center().y);
    let from = f32::from(row.left()) + 60.0;
    for _ in 0..12 {
        if inside(bounds(cx, "phone-pill-1")) {
            break;
        }
        swipe(cx, (from, y), (160.0, 0.0));
    }
    assert_eq!(front(&view, cx), Some(papers[11].key()), "it only slid");
    assert_eq!(stand(&view, cx), Stand::Paper);
    let first = bounds(cx, "phone-pill-1");
    assert!(inside(first), "{first:?} {row:?}");
    tap(cx, first.center());
    assert_eq!(front(&view, cx), Some(papers[0].key()));
    assert!(inside(bounds(cx, "phone-pill-1")));
}

/// The app started again has the paper it was left at whole in the row: the
/// names, and with them the pills' widths, come after the first frames.
#[gpui::test]
fn the_row_goes_to_the_paper_it_was_left_at(cx: &mut TestAppContext, again: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    {
        let (view, cx) = open_with(cx, &lib, &id, SettingsFile::open(&file));
        for paper in &entries(&view, cx, 8) {
            show(&view, cx, paper);
        }
        view.update(cx, |ws, cx| ws.store_layout(cx));
        cx.update(|_, cx| Settings::flush(cx));
    }
    let (view, cx) = open_with(again, &lib, &id, SettingsFile::open(&file));
    assert_eq!(tabs(&view, cx).len(), 8);
    // Project Home's is before them.
    let pill = bounds(cx, "phone-pill-8");
    let row = bounds(cx, "phone-papers-scroll");
    assert!(
        pill.left() >= row.left() && pill.right() <= row.right(),
        "{pill:?} in {row:?}"
    );
}

/// A page opened by a tap is a preview, as on the desktop: the next one takes
/// its place. A second tap on its pill keeps it.
#[gpui::test]
fn a_second_tap_on_a_previews_pill_keeps_it(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    let preview = |cx: &mut VisualTestContext, target: &Target| {
        cx.update(|_, cx| view.update(cx, |ws, cx| ws.open(target.clone(), Open::PREVIEW, cx)));
        pump(cx);
    };
    let kept = |cx: &mut VisualTestContext| -> Vec<bool> {
        view.read_with(cx, |ws, _| {
            let tabs = ws.nav.tabs().iter();
            tabs.map(|tab| !tab.focused().preview).collect()
        })
    };
    preview(cx, &chapters[0]);
    preview(cx, &chapters[1]);
    assert_eq!(kept(cx), [false], "the second took the first one's place");
    let pill = bounds(cx, "phone-pill-1").center();
    let twice = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        tap(cx, at);
        tap(cx, at);
    };
    twice(cx, pill);
    assert_eq!(kept(cx), [true]);
    preview(cx, &chapters[2]);
    assert_eq!(kept(cx), [true, false]);
}

#[gpui::test]
fn a_page_opened_from_a_panel_shows_its_paper(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    swipe(cx, (100.0, 700.0), (60.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::SideFull(Side::Left));
    show(&view, cx, &chapters[1]);
    assert_eq!(stand(&view, cx), Stand::Paper);
    // The page in front already counts as well.
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    show(&view, cx, &chapters[1]);
    assert_eq!(stand(&view, cx), Stand::Paper);
    // It is there to be read: the foot row stays, no page took the keyboard.
    assert!(seen(cx, "phone-foot").is_some());
}

#[gpui::test]
fn the_fore_edge_goes_through_the_chapters(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    let n = chapters.len();
    assert!(n > 2, "the tiny project has a few chapters");
    show(&view, cx, &chapters[n - 1]);
    let edge = bounds(cx, "phone-fore-edge");
    let x = f32::from(edge.right()) - 8.0;
    // Down it and up past its first line: the first chapter.
    swipe(
        cx,
        (x, f32::from(edge.center().y)),
        (0.0, f32::from(edge.top() - edge.center().y)),
    );
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    // A finger that rests there is told the chapter; lifted, nothing opens.
    let last = point(px(x), edge.bottom() - px(4.0));
    touch(cx, 1, TouchPhase::Started, last);
    assert!(seen(cx, "phone-fore-edge-name").is_none());
    cx.executor().advance_clock(Duration::from_millis(200));
    assert!(seen(cx, "phone-fore-edge-name").is_some());
    touch(cx, 1, TouchPhase::Ended, last);
    assert!(seen(cx, "phone-fore-edge-name").is_none());
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    // Nor does a tap.
    tap(cx, last);
    cx.executor().advance_clock(Duration::from_millis(200));
    assert!(seen(cx, "phone-fore-edge-name").is_none());
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    // Sideways from it pushes the paper, as anywhere else.
    swipe(cx, (x, f32::from(edge.center().y)), (-120.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Right));
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    swipe(cx, (20.0, 400.0), (120.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Paper);
    // Under a page that covers it, it is not there.
    cx.dispatch_action(dr_shell::actions::OpenSettings);
    cx.run_until_parked();
    let (y, dy) = (
        f32::from(edge.top()) + 4.0,
        f32::from(edge.size.height) - 8.0,
    );
    swipe(cx, (x, y), (0.0, dy));
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    assert_eq!(stand(&view, cx), Stand::Paper);
}

#[gpui::test]
fn the_page_card_opens_at_the_foot(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    assert!(
        seen(cx, "phone-more").is_none(),
        "Project Home has nothing to do"
    );
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    let more = bounds(cx, "phone-more").center();
    tap(cx, more);
    let card = bounds(cx, "phone-page-card-card");
    assert!(card.bottom() < bounds(cx, "phone-foot").top());
    let links = bounds(cx, "phone-tool-links").center();
    let on = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::read(cx).bool(registry::ENTITY_LINK_INTERACTIVE))
    };
    let before = on(cx);
    tap(cx, links);
    assert_eq!(on(cx), !before);
    // No panel is pushed while a card is up; outside it, it goes.
    let at = |x: f32| point(px(x), px(60.0));
    touch(cx, 1, TouchPhase::Started, at(100.0));
    touch(cx, 1, TouchPhase::Moved, at(180.0));
    touch(cx, 1, TouchPhase::Moved, at(250.0));
    // The finger rests before it lifts, so nothing coasts into the tap.
    std::thread::sleep(Duration::from_millis(80));
    touch(cx, 1, TouchPhase::Ended, at(250.0));
    assert_eq!(stand(&view, cx), Stand::Paper);
    tap(cx, point(px(200.0), px(60.0)));
    assert!(seen(cx, "phone-page-card-card").is_none());
}

/// The system's Back, as Android asks for it: whether the app stays.
fn back(view: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let ws = view.clone();
    let stays = cx.update(|window, cx| dr_shell::workspace::phone::back(&ws, window, cx));
    pump(cx);
    stays
}

/// Esc on a keyboard connected to the phone closes what Back closes: a card,
/// a page over the screen (X-r4c-8).
#[gpui::test]
fn esc_closes_the_card_over_the_paper(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    let more = bounds(cx, "phone-more").center();
    tap(cx, more);
    assert!(seen(cx, "phone-page-card-card").is_some());
    cx.simulate_keystrokes("escape");
    pump(cx);
    assert!(seen(cx, "phone-page-card-card").is_none());
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
}

/// A card first, then what is over the paper, a filled panel by way of its
/// half; with the paper alone there is nothing left to close.
#[gpui::test]
fn the_systems_back_goes_one_step_out(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert!(!back(&view, cx), "nothing to close");

    view.update_in(cx, |ws, window, cx| {
        ws.stand_at(Stand::SideFull(Side::Left), window, cx)
    });
    pump(cx);
    assert!(back(&view, cx));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    assert!(back(&view, cx));
    assert_eq!(stand(&view, cx), Stand::Paper);

    view.update_in(cx, |ws, window, cx| ws.stand_at(Stand::Foot, window, cx));
    pump(cx);
    assert!(back(&view, cx));
    assert_eq!(stand(&view, cx), Stand::Paper);

    let first = chapters(&view, cx)[0].clone();
    show(&view, cx, &first);
    let more = bounds(cx, "phone-more").center();
    tap(cx, more);
    assert!(seen(cx, "phone-page-card-card").is_some(), "the card is up");
    assert!(back(&view, cx));
    assert!(seen(cx, "phone-page-card-card").is_none(), "and gone");
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert!(!back(&view, cx));

    // The papers spread out go together again, the 「新建」 page back to the
    // one it was opened over.
    spread(cx);
    assert!(back(&view, cx));
    assert!(seen(cx, "phone-spread").is_none());
    let new = bounds(cx, "phone-new").center();
    tap(cx, new);
    assert!(view.read_with(cx, |ws, _| ws.nav.creating()));
    assert!(back(&view, cx));
    assert_eq!(front(&view, cx), Some(first.key()));
    assert!(!back(&view, cx));
}

/// Until the author's commands from outside the window have reached it.
fn until(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Shell) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if view.read_with(cx, |ws, _| done(ws)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The entry `target` shows.
fn entry_of(target: &Target) -> String {
    let Target::Entry { id, .. } = target else {
        panic!("{target:?} is an entry")
    };
    id.to_string()
}

fn command(lib: &Workspace, name: &str, input: serde_json::Value) {
    lib.call(&dr_workspace::Actor::User, name, input).unwrap();
}

/// What the notice at the foot says, and whether it offers 「重做」.
fn notice(ws: &Shell) -> Option<(String, bool)> {
    let toast = ws.toast.as_ref()?;
    Some((toast.text.to_string(), toast.offer.as_ref()?.redo))
}

/// Whether the notice's button is drawn.
fn offer_drawn(cx: &mut VisualTestContext) -> bool {
    offer(cx).is_some()
}

/// The notice's button, whichever notice it is by now.
fn offer(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    [
        "workspace-toast-offer-1",
        "workspace-toast-offer-2",
        "workspace-toast-offer-3",
        "workspace-toast-offer-4",
        "workspace-toast-offer-5",
    ]
    .into_iter()
    .find_map(|selector| seen(cx, selector))
}

#[gpui::test]
fn the_page_card_takes_back_the_last_step(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let before = chapters(&view, cx);
    show(&view, cx, &before[0]);
    let more = bounds(cx, "phone-more").center();
    let away = point(px(200.0), px(60.0));
    tap(cx, more);
    bounds(cx, "phone-page-card-card");
    assert!(
        seen(cx, "phone-page-undo").is_none(),
        "nothing was done yet"
    );
    tap(cx, away);

    // Two steps: the row takes back the newest, then the one before it.
    let parent = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        v.entry(&entry_of(&before[0])).unwrap().parent.clone()
    });
    let moved = entry_of(&before[1]);
    command(
        &lib,
        "entry.move",
        json!({"book": id, "id": moved, "parent": parent, "index": 0}),
    );
    let first = before[1].clone();
    until(&view, cx, "the move", |ws| {
        ws.book.v3().unwrap().manuscript[0].entry == entry_of(&first)
    });
    command(
        &lib,
        "comment.create",
        json!({"book": id, "target": {"kind": "entry", "id": moved}, "body": "这里要改"}),
    );
    until(&view, cx, "the comment", |ws| {
        !ws.book.v3().unwrap().open_comments.is_empty()
    });

    tap(cx, more);
    let row = bounds(cx, "phone-page-undo").center();
    tap(cx, row);
    assert!(
        seen(cx, "phone-page-card-card").is_none(),
        "the card is done"
    );
    until(&view, cx, "the comment gone", |ws| {
        ws.book.v3().unwrap().open_comments.is_empty() && notice(ws).is_some_and(|n| n.1)
    });
    let said = view.read_with(cx, |ws, _| notice(ws));
    assert_eq!(said, Some(("批注".into(), true)), "it can be done again");
    assert_ne!(chapters(&view, cx), before, "the move stays");

    tap(cx, more);
    let row = bounds(cx, "phone-page-undo").center();
    tap(cx, row);
    let front = entry_of(&before[0]);
    until(&view, cx, "the old order", |ws| {
        ws.book.v3().unwrap().manuscript[0].entry == front
    });
    assert_eq!(chapters(&view, cx), before);
    until(&view, cx, "the notice", |ws| {
        notice(ws).is_some_and(|n| n.0.starts_with("移动 · ") && n.1)
    });
    assert!(offer_drawn(cx));

    tap(cx, more);
    bounds(cx, "phone-page-card-card");
    assert!(seen(cx, "phone-page-undo").is_none(), "nothing is left");
    assert!(!offer_drawn(cx), "the notice is not over the card");
    tap(cx, away);
    assert!(offer_drawn(cx));
}

/// Deleting the last open paper leads to Project Home, which has no ⋯.
#[gpui::test]
fn deleting_an_entry_on_a_phone_can_be_taken_back(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let before = chapters(&view, cx);
    show(&view, cx, &before[0]);
    let gone = entry_of(&before[0]);
    let title = view.read_with(cx, |ws, _| {
        ws.book.v3().unwrap().entry(&gone).unwrap().title.clone()
    });
    command(&lib, "entry.trash", json!({"book": id, "id": gone}));
    let deleted = gone.clone();
    until(&view, cx, "the notice", |ws| {
        ws.book.v3().unwrap().entry(&deleted).is_none() && notice(ws).is_some()
    });
    let said = view.read_with(cx, |ws, _| notice(ws));
    assert_eq!(said, Some((format!("放进最近删除 · {title}"), false)));
    assert!(seen(cx, "phone-more").is_none());
    assert!(seen(cx, "workspace-toast").is_some());
    view.update(cx, |ws, cx| ws.press_toast_offer(cx));
    until(&view, cx, "the entry", |ws| {
        ws.book.v3().unwrap().entry(&gone).is_some()
    });
    assert_eq!(chapters(&view, cx), before);
}

/// Pulls the row of pills up.
fn spread(cx: &mut VisualTestContext) {
    let row = bounds(cx, "phone-papers-scroll").center();
    swipe(cx, (f32::from(row.x), f32::from(row.y)), (3.0, -140.0));
    assert!(seen(cx, "phone-spread").is_some(), "the papers are out");
}

fn tabs(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |ws, _| ws.nav.tabs().iter().map(|t| t.key()).collect())
}

/// Read on, a page has the row of papers alone over its foot, small and low:
/// the one in front by name, the others by their marks. Brought back, or with
/// a tap on the row, everything is there again, × with it.
#[gpui::test]
fn the_foot_row_folds_as_the_page_is_read_on(cx: &mut TestAppContext) {
    const AROUND: [&str; 6] = [
        "phone-moon-left",
        "phone-new",
        "phone-moon-right",
        "phone-more",
        "phone-timeline-toggle",
        "phone-close-page",
    ];
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    cx.update(|_, cx| {
        v3::add_module_view(cx, "prose", |_, _, cx| Rendered::new(cx.new(|_| Long)));
    });
    show(&view, cx, &chapters[0]);
    show(&view, cx, &chapters[1]);
    let stands = |cx: &mut VisualTestContext, all: bool| {
        for round in AROUND {
            assert_eq!(seen(cx, round).is_some(), all, "{round}");
        }
    };
    let read = |cx: &mut VisualTestContext, by: f32| swipe(cx, (180.0, 500.0), (0.0, by));
    stands(cx, true);
    let low = bounds(cx, "phone-pill-2");
    let whole = low.size;
    read(cx, -300.0);
    stands(cx, false);
    let small = bounds(cx, "phone-pill-2");
    assert!(small.size.height < whole.height && small.size.width < whole.width);
    assert!(small.size.width > px(50.0), "its name is there: {small:?}");
    for mark in ["phone-pill-0", "phone-pill-1"] {
        assert_eq!(bounds(cx, mark).size.width, px(24.0), "{mark}");
    }
    assert!(small.top() > low.top(), "{small:?} {low:?}");
    // They have the whole window, and the one in front its middle.
    let middle = f32::from(small.center().x);
    assert!((middle - W / 2.0).abs() < 1.0, "{middle}");
    read(cx, 100.0);
    stands(cx, true);
    assert_eq!(bounds(cx, "phone-pill-2").size, whole);
    // Too small to be told apart by a finger: a tap anywhere on the row
    // brings the rest, and goes nowhere.
    for pill in ["phone-pill-2", "phone-pill-1"] {
        read(cx, -200.0);
        stands(cx, false);
        let at = bounds(cx, pill).center();
        tap(cx, at);
        stands(cx, true);
        assert_eq!(front(&view, cx), Some(chapters[1].key()));
    }
    // With something over the page it is all there.
    read(cx, -300.0);
    stands(cx, false);
    swipe(cx, (100.0, 400.0), (160.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    assert!(seen(cx, "phone-moon-left").is_some());
    assert!(seen(cx, "phone-new").is_some());
    swipe(cx, (300.0, 400.0), (-160.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Paper);
    stands(cx, true);
}

/// A pill ends as far after its name as it begins before what its mark shows
/// (the author, 2026-12-28: 「记号前面和文字最后边，相对于药丸外侧空白都一样」),
/// whole and small, and of a name that is cut with its 「…」.
#[gpui::test]
fn a_pill_has_as_much_room_after_its_name_as_before_its_mark(cx: &mut TestAppContext) {
    use dr_ui::touch::pill;
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    cx.update(|_, cx| {
        v3::add_module_view(cx, "prose", |_, _, cx| Rendered::new(cx.new(|_| Long)));
    });
    for (title, cut) in [
        ("潮", false),
        (
            "第二十章　灯下的观察与来信的回音，以及堤岸上没有人去认的那一盏灯",
            true,
        ),
    ] {
        command(
            &lib,
            "entry.update",
            json!({ "book": id, "id": entry_of(&chapters[0]), "title": title }),
        );
        show(&view, cx, &chapters[0]);
        pump(cx);
        for whole in [true, false] {
            if !whole {
                swipe(cx, (180.0, 500.0), (0.0, -300.0));
            }
            let what = format!("{title}, whole {whole}");
            let held = bounds(cx, "phone-pill-1");
            let mark = bounds(cx, "phone-pill-1-mark");
            let name = bounds(cx, "phone-pill-1-name");
            let (side, size) = cx.update(|window, cx| {
                let scale = dr_ui::Theme::of(window, cx).scale;
                match whole {
                    true => (pill::SIDE, scale.body),
                    false => (10.0, scale.caption - 1.0),
                }
            });
            let after = f32::from(held.right() - name.right()) + 1.0;
            assert!((after - side).abs() < 0.6, "{what}: {name:?} in {held:?}");
            assert!(mark.right() < name.left() + px(pill::MARK), "{what}");
            // What it shows fills the room it has, cut or not.
            let wide = f32::from(name.size.width);
            let shown = cx.update(|window, _| pill::name_width(&title.into(), size, wide, window));
            assert!(
                (wide - 1.0 - shown).abs() < 1.0,
                "{what}: {shown} of {wide}"
            );
            let all = cx.update(|window, _| pill::name_width(&title.into(), size, 1e4, window));
            assert_eq!(all > wide, cut, "{what}");
        }
        swipe(cx, (180.0, 500.0), (0.0, 200.0));
    }
}

/// Pushed on at its end or back at its head, where it goes no further, a page
/// moves nothing of what stands over it (the author, 2026-12-28: 「如果现在已经
/// 滑动到顶部了，试图再往上滑，尽管滑不动，底部的药丸行也会抽动」); nor does one
/// with nothing more to show than the window does.
#[gpui::test]
fn a_page_that_goes_no_further_moves_nothing(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    // Every frame of a finger pushing `by`: the pill in front.
    let push = |cx: &mut VisualTestContext, by: f32| {
        let at = |t: f32| point(px(180.0), px(450.0 + by * t));
        let mut seen = vec![bounds(cx, "phone-pill-1")];
        touch(cx, 1, TouchPhase::Started, at(0.0));
        for i in 1..=12 {
            touch(cx, 1, TouchPhase::Moved, at(i as f32 / 12.0));
            seen.push(bounds(cx, "phone-pill-1"));
        }
        touch(cx, 1, TouchPhase::Ended, at(1.0));
        seen.push(bounds(cx, "phone-pill-1"));
        seen
    };
    let still = |frames: Vec<Bounds<Pixels>>, what: &str| {
        for (n, frame) in frames.iter().enumerate() {
            assert_eq!(frame, &frames[0], "{what}, frame {n}");
        }
    };
    show(&view, cx, &chapters[0]);
    still(push(cx, -240.0), "a page as short as the window, read on");
    still(push(cx, 240.0), "and brought back");

    cx.update(|_, cx| {
        v3::add_module_view(cx, "prose", |_, _, cx| Rendered::new(cx.new(|_| Long)));
    });
    view.update(cx, |ws, cx| {
        ws.nav.close(0);
        cx.notify();
    });
    show(&view, cx, &chapters[1]);
    let whole = bounds(cx, "phone-pill-1").size;
    still(push(cx, 240.0), "at its head");
    for _ in 0..30 {
        swipe(cx, (180.0, 700.0), (0.0, -500.0));
    }
    let small = bounds(cx, "phone-pill-1");
    assert!(small.size.height < whole.height, "read on: {small:?}");
    still(push(cx, -240.0), "at its end");
    // Brought back from there it comes at once.
    push(cx, 240.0);
    assert_eq!(bounds(cx, "phone-pill-1").size, whole);
}

/// Between the whole row and the small one every pill goes in a straight line
/// from its place in the one to its place in the other (the author,
/// 2026-12-27: 「直接知道最终目标位置来计算放大缩小，而不是一边向上滑的时候，让
/// 药丸一边变大，一边重新左右调整定位」), wherever the front one is and however
/// far the row was slid along.
#[gpui::test]
fn the_pills_fold_and_open_in_straight_lines(cx: &mut TestAppContext) {
    const PILLS: [&str; 5] = [
        "phone-pill-0",
        "phone-pill-1",
        "phone-pill-2",
        "phone-pill-3",
        "phone-pill-4",
    ];
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    let papers = &chapters[..chapters.len().min(PILLS.len() - 1)];
    cx.update(|_, cx| {
        v3::add_module_view(cx, "prose", |_, _, cx| Rendered::new(cx.new(|_| Long)));
    });
    with_motion(cx);
    for paper in papers {
        show(&view, cx, paper);
    }
    for _ in 0..10 {
        wait(cx, 500);
    }
    let pills = &PILLS[..=papers.len()];
    // How high the row is, and where its pills are.
    let row = |cx: &mut VisualTestContext| {
        let foot = f32::from(bounds(cx, "phone-foot").size.height);
        let at: Vec<[f32; 3]> = pills
            .iter()
            .map(|pill| {
                let b = bounds(cx, pill);
                [b.center().x, b.center().y, b.size.width].map(f32::from)
            })
            .collect();
        (foot, at)
    };
    let last = papers.len();
    let cases = [
        (W, 1, 0.0),
        (W, last, 0.0),
        (W, 2, 0.0),
        (W, 2, -90.0),
        // They all fit.
        (900.0, 1, 0.0),
        (900.0, last, 0.0),
    ];
    for (width, front, slid) in cases {
        cx.simulate_resize(size(px(width), px(H)));
        show(&view, cx, &papers[front - 1]);
        wait(cx, 1000);
        wait(cx, 1000);
        // The whole row is at the top of its room.
        let top = bounds(cx, "phone-foot").top();
        assert_eq!(bounds(cx, pills[front]).center().y - top, px(26.0));
        if slid != 0.0 {
            let at = bounds(cx, pills[front]).center();
            swipe(cx, (f32::from(at.x), f32::from(at.y)), (slid, 0.0));
            wait(cx, 1000);
        }
        let whole = row(cx);
        let at = |y: f32| point(px(180.0), px(y));
        let mut seen = Vec::new();
        touch(cx, 1, TouchPhase::Started, at(600.0));
        let mut y = 600.0;
        for step in [-6.0; 20].into_iter().chain([6.0; 20]) {
            y += step;
            touch(cx, 1, TouchPhase::Moved, at(y));
            seen.push(row(cx));
        }
        touch(cx, 1, TouchPhase::Ended, at(y));
        wait(cx, 1000);
        let small = seen
            .iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
            .clone();
        assert!(small.0 < whole.0 - 10.0, "{small:?} {whole:?}");
        assert!((small.1[front][0] - width / 2.0).abs() < 1.0, "{small:?}");
        // How far it is, by the pill that has the longest way.
        let way = |pill: usize| whole.1[pill][0] - small.1[pill][0];
        let far = (0..pills.len())
            .max_by(|a, b| way(*a).abs().total_cmp(&way(*b).abs()))
            .unwrap();
        assert!(way(far).abs() > 60.0, "{}", way(far));
        let mut between = 0;
        for (_, now) in &seen {
            let there = (now[far][0] - small.1[far][0]) / way(far);
            between += usize::from(there > 0.1 && there < 0.9);
            for (pill, now) in now.iter().enumerate() {
                for (i, now) in now.iter().enumerate() {
                    let (from, to) = (small.1[pill][i], whole.1[pill][i]);
                    let line = from + (to - from) * there;
                    assert!(
                        (now - line).abs() < 1.5,
                        "{pill}.{i} is at {now}, not {line}, {there} of the way \
                         ({front} in front, slid {slid}, {width} wide)"
                    );
                }
            }
        }
        assert!(between > 8, "{between} on the way");
        assert_eq!(row(cx), whole, "it is back where it was");
    }
    dr_ui::anim::freeze(None);
}

/// Every pill has its name. A finger held on one opens what ⋯ does, for that
/// paper, which comes to the front; whatever is over the paper goes.
#[gpui::test]
fn a_held_pill_opens_its_papers_card(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wide(cx);
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    show(&view, cx, &chapters[1]);
    let hold = |cx: &mut VisualTestContext, pill: &'static str| {
        let at = bounds(cx, pill).center();
        touch(cx, 1, TouchPhase::Started, at);
        cx.executor().advance_clock(Duration::from_millis(700));
        pump(cx);
        touch(cx, 1, TouchPhase::Ended, at);
        pump(cx);
    };
    let card = |cx: &mut VisualTestContext| seen(cx, "phone-page-card-card").is_some();
    // Each time somewhere else, or it is one tap twice.
    let mut x = 100.0;
    let mut close = |cx: &mut VisualTestContext| {
        x += 60.0;
        tap(cx, point(px(x), px(120.0)));
        assert!(seen(cx, "phone-page-card-card").is_none());
    };
    let pills = ["phone-pill-0", "phone-pill-1", "phone-pill-2"];
    let named = pills.map(|pill| bounds(cx, pill).size.width);
    assert!(named.iter().all(|w| *w > px(60.0)), "{named:?}");
    // The one in front, and one that is not.
    hold(cx, "phone-pill-2");
    assert!(card(cx));
    assert_eq!(front(&view, cx), Some(chapters[1].key()));
    close(cx);
    hold(cx, "phone-pill-1");
    assert!(card(cx));
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    close(cx);
    assert_eq!(pills.map(|pill| bounds(cx, pill).size.width), named);
    // From under a panel, and from under the timeline.
    swipe(cx, (200.0, 400.0), (160.0, 0.0));
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    hold(cx, "phone-pill-2");
    assert!(card(cx));
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert_eq!(front(&view, cx), Some(chapters[1].key()));
    close(cx);
    let timeline = bounds(cx, "phone-timeline-toggle").center();
    tap(cx, timeline);
    assert_eq!(stand(&view, cx), Stand::Foot);
    hold(cx, "phone-pill-1");
    assert!(card(cx));
    assert_eq!(stand(&view, cx), Stand::Paper);
    close(cx);
    // Project Home has no ⋯: it only comes to the front.
    hold(cx, "phone-pill-0");
    assert!(!card(cx));
    assert_eq!(front(&view, cx), None);
    assert_eq!(tabs(&view, cx).len(), 2, "none is closed by it");
}

/// Project Home is a paper like any other (the author, 2026-12-26: 「它应该
/// 和其他药丸一样，都是Tab可以关闭的那种吧」): closed by the button at the
/// paper's corner, it is in the row no more, and comes back after the last
/// one; alone it stays.
#[gpui::test]
fn project_home_closes_like_any_paper(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    assert!(
        seen(cx, "phone-close-page").is_none(),
        "nothing else is open"
    );
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    show(&view, cx, &chapters[1]);
    wide(cx);
    let home = bounds(cx, "phone-pill-0").center();
    tap(cx, home);
    assert_eq!(front(&view, cx), None);
    let close = bounds(cx, "phone-close-page").center();
    tap(cx, close);
    // The one after it is in front.
    assert_eq!(front(&view, cx), Some(chapters[0].key()));
    assert_eq!(tabs(&view, cx).len(), 2);
    assert!(seen(cx, "phone-pill-1").is_some());
    assert!(seen(cx, "phone-pill-2").is_none());
    // It is kept so with the book.
    let kept = view.read_with(cx, |ws, _| serde_json::to_value(ws.layout()).unwrap());
    assert_eq!(kept["home"], json!(null));
    assert!(kept.as_object().unwrap().contains_key("home"));
    cx.update(|_, cx| {
        view.update(cx, |ws, cx| {
            ws.nav.go_home();
            cx.notify();
        })
    });
    pump(cx);
    assert_eq!(front(&view, cx), None);
    assert!(seen(cx, "phone-pill-2").is_some(), "after the last");
    // Both others closed, it is what is left.
    for _ in 0..2 {
        let first = bounds(cx, "phone-pill-0").center();
        tap(cx, first);
        let close = bounds(cx, "phone-close-page").center();
        tap(cx, close);
    }
    assert!(tabs(&view, cx).is_empty());
    assert_eq!(front(&view, cx), None);
    assert!(seen(cx, "phone-close-page").is_none());
}

/// The pills pulled up spread the open papers out, as a browser's tabs: a
/// tap goes to one, × closes one, all of them go at once and can be had
/// back, and a new one is begun.
#[gpui::test]
fn the_pills_pulled_up_spread_the_papers(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    for chapter in &chapters[..3] {
        show(&view, cx, chapter);
    }
    spread(cx);
    assert_eq!(stand(&view, cx), Stand::Paper, "the timeline stays down");
    assert!(seen(cx, "phone-foot").is_none(), "nothing else is drawn");
    for slip in [
        "phone-slip-0",
        "phone-slip-1",
        "phone-slip-2",
        "phone-slip-3",
    ] {
        let b = bounds(cx, slip);
        assert!(b.left() >= px(0.0) && b.right() <= px(W), "{slip}: {b:?}");
    }
    // Two beside each other, in the row's order.
    let at = |cx: &mut VisualTestContext, slip| bounds(cx, slip).origin;
    assert_eq!(at(cx, "phone-slip-0").y, at(cx, "phone-slip-1").y);
    assert!(at(cx, "phone-slip-2").y > at(cx, "phone-slip-1").y);
    // × closes one and opens none; the next takes its place.
    let place = at(cx, "phone-slip-1");
    let close = bounds(cx, "phone-slip-close-1").center();
    tap(cx, close);
    assert_eq!(tabs(&view, cx), [chapters[1].key(), chapters[2].key()]);
    assert_eq!(front(&view, cx), Some(chapters[2].key()));
    assert!(seen(cx, "phone-spread").is_some());
    assert_eq!(at(cx, "phone-slip-1"), place);
    assert!(seen(cx, "phone-slip-3").is_none());
    // A tap goes to one.
    let slip = bounds(cx, "phone-slip-1").center();
    tap(cx, slip);
    assert!(seen(cx, "phone-spread").is_none());
    assert_eq!(front(&view, cx), Some(chapters[1].key()));
    // All of them, a panel over them too, and back again.
    view.update_in(cx, |ws, window, cx| {
        ws.stand_at(Stand::Side(Side::Right), window, cx)
    });
    spread(cx);
    let all = bounds(cx, "phone-spread-close-all").center();
    tap(cx, all);
    assert!(seen(cx, "phone-spread").is_none());
    assert!(tabs(&view, cx).is_empty());
    assert_eq!(front(&view, cx), None, "Project Home is what is left");
    assert_eq!(stand(&view, cx), Stand::Paper, "and in sight");
    let said = view.read_with(cx, |ws, _| ws.toast.as_ref().unwrap().text.to_string());
    assert_eq!(said, "已关闭 2 个标签页");
    let undo = offer(cx).expect("the notice has 「撤销」").center();
    tap(cx, undo);
    assert_eq!(tabs(&view, cx), [chapters[1].key(), chapters[2].key()]);
    assert_eq!(front(&view, cx), Some(chapters[1].key()));
    assert!(seen(cx, "phone-pill-2").is_some());
    // With Project Home alone there is nothing to close.
    for _ in 0..2 {
        let close = bounds(cx, "phone-close-page").center();
        tap(cx, close);
    }
    spread(cx);
    assert!(seen(cx, "phone-slip-0").is_some());
    assert!(seen(cx, "phone-slip-close-0").is_none());
    // A new one.
    let new = bounds(cx, "phone-spread-new").center();
    tap(cx, new);
    assert!(view.read_with(cx, |ws, _| ws.nav.creating()));
    assert!(seen(cx, "phone-spread").is_none());
    // A small pull does nothing.
    let row = bounds(cx, "phone-papers-scroll").center();
    let row = (f32::from(row.x), f32::from(row.y));
    swipe(cx, row, (0.0, -30.0));
    assert!(seen(cx, "phone-spread").is_none());
}

/// A slip held a while comes along with the finger; the others make way for
/// it, and it stays where it is let go, Project Home like any other (the
/// author, 2026-12-27: 「总览页的那些卡片应该可以支持拖着来调整它们的顺序」).
#[gpui::test]
fn a_held_slip_is_carried_to_another_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    for chapter in &chapters[..3] {
        show(&view, cx, chapter);
    }
    let key = |i: usize| chapters[i].key();
    spread(cx);
    let at = |cx: &mut VisualTestContext, slip| bounds(cx, slip).center();
    let hold = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        touch(cx, 1, TouchPhase::Started, at);
        cx.executor().advance_clock(Duration::from_millis(700));
        pump(cx);
    };
    let carry = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
        hold(cx, from);
        for step in 1..=5 {
            touch(
                cx,
                1,
                TouchPhase::Moved,
                from + (to - from) * (step as f32 / 5.0),
            );
        }
        pump(cx);
    };
    // Project Home, chapters 0, 1 and 2: the last to where chapter 0 is.
    let (home, first, last) = (
        at(cx, "phone-slip-0"),
        at(cx, "phone-slip-1"),
        at(cx, "phone-slip-3"),
    );
    carry(cx, last, first);
    assert_eq!(at(cx, "phone-slip-3"), first, "it is under the finger");
    assert!(at(cx, "phone-slip-1").y > first.y, "that one makes way");
    assert_eq!(at(cx, "phone-slip-0"), home);
    assert_eq!(tabs(&view, cx), [key(0), key(1), key(2)], "nothing yet");
    touch(cx, 1, TouchPhase::Ended, first);
    pump(cx);
    assert_eq!(tabs(&view, cx), [key(2), key(0), key(1)]);
    assert!(seen(cx, "phone-spread").is_some(), "it was no tap");
    assert_eq!(front(&view, cx), Some(key(2)), "the same one in front");
    assert_eq!(at(cx, "phone-slip-1"), first);
    // Project Home goes to the end, and is kept there with the book.
    let end = at(cx, "phone-slip-3");
    carry(cx, home, end);
    touch(cx, 1, TouchPhase::Ended, end);
    pump(cx);
    assert_eq!(tabs(&view, cx), [key(2), key(0), key(1)]);
    let kept = view.read_with(cx, |ws, _| serde_json::to_value(ws.layout()).unwrap());
    assert_eq!(kept["home"], json!(3));
    // Only held, or taken by the system: they stay as they were.
    hold(cx, home);
    touch(cx, 1, TouchPhase::Ended, home);
    pump(cx);
    carry(cx, home, end);
    touch(cx, 1, TouchPhase::Cancelled, end);
    pump(cx);
    assert_eq!(tabs(&view, cx), [key(2), key(0), key(1)]);
    assert_eq!(at(cx, "phone-slip-0"), home);
    // The pills are in the same order.
    let slip = at(cx, "phone-slip-1");
    tap(cx, slip);
    wide(cx);
    assert_eq!(front(&view, cx), Some(key(0)));
    let pill = bounds(cx, "phone-pill-0").center();
    tap(cx, pill);
    assert_eq!(front(&view, cx), Some(key(2)));
}

/// More slips than the window holds scroll under one carried to the edge.
#[gpui::test]
fn slips_scroll_under_a_carried_one(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let all = entries(&view, cx, 11);
    for entry in &all {
        show(&view, cx, entry);
    }
    let first = view.read_with(cx, |ws, _| ws.nav.tabs()[0].key());
    view.update(cx, |ws, cx| {
        ws.nav.activate(0);
        cx.notify();
    });
    pump(cx);
    spread(cx);
    let n = tabs(&view, cx).len();
    let from = bounds(cx, "phone-slip-1").center();
    touch(cx, 1, TouchPhase::Started, from);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
    // Down to the foot, and resting there until the last is in the window.
    let foot = point(from.x, px(H - 20.0));
    touch(cx, 1, TouchPhase::Moved, foot);
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(8));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    touch(cx, 1, TouchPhase::Ended, foot);
    pump(cx);
    let now = tabs(&view, cx);
    let place = now.iter().position(|key| *key == first).unwrap();
    assert!(place + 2 >= n, "it is {place} of {n}");
}

/// A finger down puts the papers together again: beside the slips, and on
/// one while the first of them is in the window. A small push does not.
#[gpui::test]
fn a_finger_down_puts_the_papers_together(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapters = chapters(&view, cx);
    show(&view, cx, &chapters[0]);
    spread(cx);
    let slip = bounds(cx, "phone-slip-0");
    let on = (f32::from(slip.center().x), f32::from(slip.center().y));
    let beside = (W / 2.0, f32::from(slip.bottom()) + 120.0);
    for at in [beside, on] {
        swipe(cx, at, (0.0, 20.0));
        assert!(seen(cx, "phone-spread").is_some(), "a small push");
        swipe(cx, at, (0.0, -120.0));
        assert!(seen(cx, "phone-spread").is_some(), "up");
        swipe(cx, at, (4.0, 120.0));
        assert!(seen(cx, "phone-spread").is_none());
        assert_eq!(front(&view, cx), Some(chapters[0].key()));
        spread(cx);
    }
    // From the row at the foot too, where the pills were pulled up.
    let bar = bounds(cx, "phone-spread-new").center();
    let bar = (f32::from(bar.x) + 60.0, f32::from(bar.y) - 10.0);
    swipe(cx, bar, (0.0, 60.0));
    assert!(seen(cx, "phone-spread").is_none());
}

/// Many of them, scrolled on: a finger down on a slip scrolls back.
#[gpui::test]
fn papers_scrolled_on_scroll_back_first(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    for entry in &entries(&view, cx, 11) {
        show(&view, cx, entry);
    }
    // The last is in front, and they are scrolled on to it.
    spread(cx);
    let slip = |cx: &mut VisualTestContext| bounds(cx, "phone-slip-8");
    let (from, first) = (slip(cx).center(), slip(cx).top());
    swipe(cx, (f32::from(from.x), f32::from(from.y)), (0.0, 120.0));
    assert!(seen(cx, "phone-spread").is_some());
    assert!(
        slip(cx).top() > first + px(60.0),
        "{first:?} {:?}",
        slip(cx)
    );
}

/// Off a phone nothing of this is drawn.
#[gpui::test]
fn a_desktop_window_has_its_columns(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (_view, cx) = open_desktop(cx, &lib, &id);
    assert!(seen(cx, "phone-foot").is_none());
    assert!(seen(cx, dr_shell::workspace::DOCK_ROW).is_some());
}

/// Off a phone the search is a round button between the avatar and the left
/// moons; it opens the same floating search as its shortcut.
#[gpui::test]
fn the_desktops_search_is_a_round_button_by_the_avatar(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open_desktop(cx, &lib, &id);
    let search = bounds(cx, "search");
    let account = bounds(cx, "account");
    assert_eq!(search.size, account.size);
    assert!(search.left() > account.right());
    assert!(search.right() < bounds(cx, "toggle-left").left());
    assert_eq!(search.center().y, account.center().y);
    // The column holds the buttons at its narrowest, and is no wider for
    // them than it was when there were four (332).
    view.update(cx, |ws, _| ws.left.width = 100.0);
    cx.dispatch_action(dr_shell::actions::ToggleLeftSidebar);
    for _ in 0..200 {
        if seen(cx, "left-drag-strip").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        pump(cx);
    }
    let column = bounds(cx, "left-drag-strip");
    assert!(bounds(cx, "toggle-left").right() <= column.right());
    #[cfg(not(target_os = "windows"))]
    assert!(column.size.width <= px(332.0), "{column:?}");
    cx.simulate_click(search.center(), gpui::Modifiers::default());
    pump(cx);
    assert!(view.read_with(cx, |ws, cx| ws.search_state(cx).is_some()));
}

fn open_desktop<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, lib, id);
    let _ = view;
    cx.update(|_, cx: &mut App| dr_ui::touch::set_phone(false, cx));
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.simulate_resize(size(px(1440.0), px(900.0)));
    until(&view, cx, "the book", |ws| ws.book.v3().is_some());
    (view, cx)
}

#[gpui::test]
fn settings_open_one_section_at_a_time(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    fill_settings(cx);
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_settings(window, cx)));
    pump(cx);
    let row = bounds(cx, "rail-editor");
    assert!(row.size.height >= px(48.0) && row.right() <= px(W));
    bounds(cx, "rail-account");
    assert!(seen(cx, "rail-keys").is_none(), "a phone has no shortcuts");
    tap(cx, row.center());
    // The section is a page over the list, as wide as the window.
    let page = bounds(cx, "settings-editor-page");
    assert_eq!((page.left(), page.right()), (px(0.0), px(W)));
    assert_eq!((page.top(), page.bottom()), (px(0.0), px(H)));
    // A name stands over its control; a switch at its line's end.
    let at = |cx: &mut VisualTestContext, s: &'static str| bounds(cx, s);
    let name = at(cx, "settings-row-editor.font_size-name");
    let control = at(cx, "settings-row-editor.font_size-control");
    assert!(name.bottom() <= control.top());
    assert!(control.right() <= px(W));
    assert!(seen(cx, "settings-row-editor.page_width").is_none());
    let back = bounds(cx, "settings-editor-page-back").center();
    tap(cx, back);
    assert!(seen(cx, "settings-editor-page").is_none());
    // What a section opens lies over it: the way back is the section.
    let row = bounds(cx, "rail-local-data").center();
    tap(cx, row);
    let backup = bounds(cx, "open-backup").center();
    tap(cx, backup);
    let back = bounds(cx, "settings-local-data-page-back").center();
    tap(cx, back);
    assert!(seen(cx, "settings-local-data-page").is_none());
    let back = bounds(cx, "settings-list-page-back").center();
    tap(cx, back);
    assert!(view.read_with(cx, |ws, _| ws.settings.is_none()));
}

/// The editor's settings say what the paper is really set in: a phone's own
/// defaults until the author sets one, which both shapes then share; and
/// 「还原推荐样式」 goes back to them.
#[gpui::test]
fn the_editor_settings_show_the_phones_own_defaults(cx: &mut TestAppContext) {
    use dr_shell::settings::{panel, registry::find};
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let used = |cx: &mut VisualTestContext, key: &str| {
        let def = find(key).unwrap();
        cx.update(|_, cx| Settings::in_use(def, cx))
    };
    let phones = [
        (registry::FONT_SIZE, json!(18.0)),
        (registry::LINE_HEIGHT, json!(33.0 / 18.0)),
        (registry::PARAGRAPH_SPACING, json!(14.0 / 18.0)),
        (registry::JUSTIFY, json!(true)),
    ];
    for (key, value) in &phones {
        assert_eq!(&used(cx, key), value, "{key}");
        assert_ne!(used(cx, key), find(key).unwrap().default_value(), "{key}");
    }
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_settings(window, cx)));
    let row = bounds(cx, "rail-editor").center();
    tap(cx, row);
    assert!(
        seen(cx, "editor-reset-style").is_none(),
        "nothing is set yet"
    );

    // What stands under the preview, before anything is set.
    let slider = bounds(cx, "settings-row-editor.font_size-control");
    // A window's own default, set by hand, is a change on a phone.
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::FONT_SIZE, json!(17.0), None)).unwrap();
    });
    assert_eq!(used(cx, registry::FONT_SIZE), json!(17.0));
    // The preview is as high in any size: the sliders under it stay where
    // the finger is.
    let preview = bounds(cx, "settings-editor-preview");
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::FONT_SIZE, json!(24.0), None)).unwrap();
    });
    assert_eq!(bounds(cx, "settings-editor-preview"), preview);
    let now = bounds(cx, "settings-row-editor.font_size-control");
    assert_eq!(now.origin, slider.origin);
    let reset = bounds(cx, "editor-reset-style").center();
    tap(cx, reset);
    assert_eq!(used(cx, registry::FONT_SIZE), json!(18.0));
    assert!(seen(cx, "editor-reset-style").is_none());

    // The desktop's stay as they were.
    cx.update(|_, cx| {
        panel::reset_editor_style(cx);
        dr_ui::touch::set_phone(false, cx);
    });
    for (key, _) in &phones {
        assert_eq!(used(cx, key), find(key).unwrap().default_value(), "{key}");
    }
}

/// Where the app has no Agent (`dr_ui::agent`): no tab of it, no section of
/// the settings that is its own, and a panel that stood on it is on 审阅.
#[gpui::test]
fn without_the_agent_neither_its_tab_nor_its_settings_are_there(cx: &mut TestAppContext) {
    use dr_shell::settings::registry::Section;
    let (_dir, lib, id) = seed();
    fill_settings(cx);
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            let pane = ws.right.panes.focused;
            ws.right.panes.click(pane, RightTab::Companion);
            ws.stand_at(Stand::SideFull(Side::Right), window, cx);
        })
    });
    pump(cx);
    cx.update(|_, cx| dr_ui::agent::set_shown(false, cx));
    pump(cx);
    let tabs = view.read_with(cx, |ws, _| {
        let panes = ws.right.panes.panes.iter();
        panes.map(|pane| pane.tab).collect::<Vec<_>>()
    });
    assert_eq!(tabs, [RightTab::Review]);
    cx.update(|_, cx| assert!(!RightTab::shown(cx).contains(&RightTab::Companion)));

    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let sections = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_settings(window, cx)));
        pump(cx);
        let drawn = Section::ALL.map(|s| seen(cx, leak(format!("rail-{}", s.slug()))).is_some());
        cx.update(|_, cx| {
            view.update(cx, |ws, cx| {
                ws.settings = None;
                cx.notify();
            })
        });
        pump(cx);
        drawn
    };
    let without = sections(cx);
    cx.update(|_, cx| dr_ui::agent::set_shown(true, cx));
    let with = sections(cx);
    for (ix, section) in Section::ALL.into_iter().enumerate() {
        let its = matches!(section, Section::Models | Section::Agent | Section::Skill);
        assert_eq!(without[ix], with[ix] && !its, "{}", section.slug());
    }
    cx.update(|_, cx| assert!(RightTab::shown(cx).contains(&RightTab::Companion)));
}

/// The sections other modules fill, each with an empty row of theirs.
fn fill_settings(cx: &mut TestAppContext) {
    use dr_shell::settings::set_module_row;
    cx.update(|cx| {
        for def in registry::Section::ALL
            .into_iter()
            .flat_map(registry::in_section)
        {
            if matches!(def.kind, registry::Kind::Module(_)) {
                set_module_row(cx, def.key, |_, _| div().into_any_element());
            }
        }
        for row in registry::INFO_ROWS {
            if row.action == registry::RowAction::Module {
                set_module_row(cx, row.id, |_, _| div().into_any_element());
            }
        }
    });
}

/// 编辑器 on a phone: no row for the Tab key, no 「仅悬停时」 among the link
/// colours (and none of them on when a computer has picked it); the other rows
/// stay. A window has them all.
#[gpui::test]
fn the_editor_settings_leave_out_what_needs_a_keyboard_or_a_pointer(cx: &mut TestAppContext) {
    const TAB: &str = "settings-row-editor.tab_indent_width";
    const HOVER: &str = "editor.entity_link_color_mode-仅悬停时";
    let (_dir, lib, id) = seed();
    fill_settings(cx);
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_settings(window, cx)));
    let row = bounds(cx, "rail-editor").center();
    tap(cx, row);
    assert!(seen(cx, TAB).is_none(), "no Tab key");
    assert!(seen(cx, HOVER).is_none(), "nothing hovers");
    for kept in [
        "settings-row-editor.paragraph_indent",
        "settings-row-editor.auto_immersive-control",
        "settings-row-editor.entity_link_color_mode-control",
        "settings-row-editor.entity_link_highlight_mode-control",
        "editor.entity_link_color_mode-随归属",
        "editor.entity_link_color_mode-按类型",
        "editor.entity_link_color_mode-正文",
    ] {
        bounds(cx, kept);
    }
    // Picked on a computer: it stays picked, and is drawn as none of these.
    let stored = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::read(cx).str(registry::ENTITY_LINK_COLOR_MODE))
    };
    cx.update(|_, cx| {
        Settings::update(cx, |f| {
            f.set(registry::ENTITY_LINK_COLOR_MODE, json!("hover"), None)
        })
        .unwrap();
    });
    pump(cx);
    assert!(seen(cx, HOVER).is_none());
    assert_eq!(stored(cx).as_deref(), Some("hover"));

    let (view, cx) = open_desktop(cx, &lib, &id);
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_settings(window, cx)));
    pump(cx);
    bounds(cx, TAB);
    bounds(cx, HOVER);
}

/// Every section a phone has: nothing it draws leaves the window's width.
#[gpui::test]
fn no_settings_line_is_wider_than_the_phone(cx: &mut TestAppContext) {
    use dr_shell::settings::registry::Section;
    let (_dir, lib, id) = seed();
    fill_settings(cx);
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_settings(window, cx)));
    pump(cx);
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    for section in Section::ALL {
        let slug = section.slug();
        let Some(row) = seen(cx, leak(format!("rail-{slug}"))) else {
            assert_eq!(slug, "keys", "{slug} has no line in the list");
            continue;
        };
        if row.bottom() > px(H) {
            // Scrolled to under a finger.
            swipe(cx, (200.0, 700.0), (0.0, -400.0));
        }
        let row = bounds(cx, leak(format!("rail-{slug}"))).center();
        tap(cx, row);
        let page = bounds(cx, leak(format!("settings-{slug}-page")));
        assert_eq!(page.right(), px(W), "{slug}");
        for def in dr_shell::settings::registry::in_section(section) {
            for part in ["name", "control", "description"] {
                let line = leak(format!("settings-row-{}-{part}", def.key));
                if let Some(at) = seen(cx, line) {
                    assert!(
                        at.left() >= px(0.0) && at.right() <= px(W),
                        "{line} is at {at:?}"
                    );
                }
            }
        }
        let back = bounds(cx, leak(format!("settings-{slug}-page-back"))).center();
        tap(cx, back);
        assert!(seen(cx, leak(format!("settings-{slug}-page"))).is_none());
    }
}

/// A control beside its words leaves them three fifths of the line; one that
/// would leave them less stands under them, at the line's start. By measure,
/// so in every language: 「导出 Markdown ZIP」 left its explanation a column
/// four characters wide.
#[gpui::test]
fn a_button_that_squeezes_its_words_goes_under_them(cx: &mut TestAppContext) {
    use dr_shell::settings::registry::{INFO_ROWS, Kind, Section};
    const MARKDOWN: &str = "local.export_all_markdown";
    let (_dir, lib, id) = seed();
    fill_settings(cx);
    let (view, cx) = open(cx, &lib, &id);
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    for locale in dr_i18n::Locale::ALL {
        cx.update(|window, cx| {
            dr_shell::strings::Strings::install(locale, cx);
            view.update(cx, |ws, cx| ws.open_settings(window, cx));
        });
        pump(cx);
        for section in [Section::Appearance, Section::Editor, Section::LocalData] {
            let slug = section.slug();
            let row = bounds(cx, leak(format!("rail-{slug}"))).center();
            tap(cx, row);
            let switches = dr_shell::settings::registry::in_section(section)
                .filter(|def| matches!(def.kind, Kind::Switch))
                .map(|def| (def.key, true));
            let buttons = INFO_ROWS
                .iter()
                .filter(|row| row.section == section)
                .map(|row| (row.id, false));
            let mut under = Vec::new();
            for (key, switch) in switches.chain(buttons) {
                let Some(line) = seen(cx, leak(format!("settings-row-{key}"))) else {
                    continue;
                };
                let name = bounds(cx, leak(format!("settings-row-{key}-name")));
                let control = bounds(cx, leak(format!("settings-row-{key}-control")));
                let words = seen(cx, leak(format!("settings-row-{key}-description")));
                let bottom = words.unwrap_or(name).bottom();
                assert!(
                    control.right() <= line.right() + px(0.5),
                    "{locale:?} {key}"
                );
                if control.top() >= bottom {
                    assert!(!switch, "{locale:?} {key}: a switch keeps its line's end");
                    assert_eq!(control.left(), line.left(), "{locale:?} {key}");
                    under.push(key);
                } else {
                    let left = control.left() - line.left();
                    assert!(
                        left >= line.size.width * 0.6,
                        "{locale:?} {key}: {left} of {} is left to the words",
                        line.size.width
                    );
                }
            }
            if section == Section::LocalData {
                assert!(under.contains(&MARKDOWN), "{locale:?}: {under:?}");
                if locale == dr_i18n::Locale::ZhCn {
                    assert!(!under.contains(&"local.backup"), "a short one: {under:?}");
                }
            }
            let back = bounds(cx, leak(format!("settings-{slug}-page-back"))).center();
            tap(cx, back);
        }
        let back = bounds(cx, "settings-list-page-back").center();
        tap(cx, back);
    }
}

#[gpui::test]
fn a_searched_line_opens_its_page_on_the_paper(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(1);
    let title = view.read_with(cx, |ws, _| {
        let Target::Entry { id, .. } = &chapter else {
            unreachable!()
        };
        ws.book
            .v3()
            .unwrap()
            .entry(id.as_str())
            .unwrap()
            .title
            .clone()
    });
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    let search = bounds(cx, "phone-search").center();
    tap(cx, search);
    // Its bar has the whole of the row, and what is found the column's place.
    let (panel, bar) = (bounds(cx, "phone-left"), bounds(cx, "phone-search"));
    assert_eq!(bar.left(), px(12.0));
    assert_eq!(bar.right(), panel.right() - px(12.0));
    let found = bounds(cx, "search-panel");
    assert!(found.top() >= bar.bottom(), "{found:?} {bar:?}");
    assert_eq!(found.size.width, panel.size.width);
    let panel = view.read_with(cx, |ws, _| ws.search.clone().unwrap());
    panel.update(cx, |p, cx| p.set_query(&title, cx));
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen(cx, "search-line-0").is_none() {
        assert!(Instant::now() < deadline, "timed out waiting for the hits");
        std::thread::sleep(Duration::from_millis(5));
        pump(cx);
    }
    let first = bounds(cx, "search-line-0").center();
    tap(cx, first);
    assert!(view.read_with(cx, |ws, _| ws.search.is_none()));
    assert_eq!(stand(&view, cx), Stand::Paper);
    assert_eq!(front(&view, cx), Some(chapter.key()));
}

/// Leaving the search, its bar goes back to its place beside the buttons and
/// the column comes back; so it does as the panel goes, and with a tap where
/// nothing is found yet.
#[gpui::test]
fn the_search_goes_back_to_its_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    let rest = bounds(cx, "phone-search");
    assert!(rest.left() > px(150.0), "the four buttons are beside it");
    let open_it = |cx: &mut VisualTestContext| {
        let search = bounds(cx, "phone-search").center();
        tap(cx, search);
        assert_eq!(bounds(cx, "phone-search").left(), px(12.0));
    };
    let shut = |cx: &mut VisualTestContext| {
        assert!(view.read_with(cx, |ws, _| ws.search.is_none()));
        assert!(seen(cx, "search-panel").is_none());
    };
    open_it(cx);
    let back = bounds(cx, "phone-search-back").center();
    tap(cx, back);
    shut(cx);
    assert_eq!(bounds(cx, "phone-search"), rest);
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    open_it(cx);
    tap(cx, point(px(150.0), px(500.0)));
    shut(cx);
    open_it(cx);
    // A finger brings the paper back over it.
    swipe(cx, (300.0, 400.0), (-120.0, 0.0));
    shut(cx);
    assert_eq!(stand(&view, cx), Stand::Paper);
    // Asked for from the paper, it comes with its panel.
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.toggle_search(window, cx)));
    pump(cx);
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));
    assert_eq!(bounds(cx, "phone-search").left(), px(12.0));
}

/// The search's own field: once its keyboard is gone nothing blinks in it,
/// and what was typed stays.
#[gpui::test]
fn the_search_field_lets_go_with_the_keyboard(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    swipe(cx, (100.0, 400.0), (120.0, 0.0));
    let search = bounds(cx, "phone-search").center();
    tap(cx, search);
    let keyboard = |cx: &mut VisualTestContext, height: f32| {
        cx.update(|window, cx| {
            cx.set_global(StandInKeyboard(height));
            window.refresh();
        });
        pump(cx);
        cx.executor().advance_clock(Duration::from_secs(1));
        pump(cx);
    };
    let panel = view.read_with(cx, |ws, _| ws.search.clone().unwrap());
    let typing = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| panel.focus_handle(cx).is_focused(window))
    };
    let foot = |cx: &mut VisualTestContext| bounds(cx, "search-panel").bottom();
    let down = foot(cx);
    keyboard(cx, 336.0);
    assert!(typing(cx));
    cx.simulate_input("灯");
    // The panel ends where the keyboard begins, unless what is written
    // stands at its head and nothing at its foot is for it.
    let height = cx.update(|window, _| window.viewport_size().height);
    assert_eq!(foot(cx), height - px(336.0));
    for (at_head, at) in [(true, down), (false, height - px(336.0))] {
        cx.update(|_, cx| dr_ui::touch::write_at_head(at_head, cx));
        keyboard(cx, 336.0);
        assert_eq!(foot(cx), at);
    }
    cx.update(|_, cx| dr_ui::touch::write_at_head(true, cx));
    keyboard(cx, 0.0);
    assert!(!cx.update(|_, cx| dr_ui::touch::writes_at_head(cx)));
    assert!(!typing(cx));
    assert!(seen(cx, "search-panel").is_some());
    // A tap on its bar goes on.
    let bar = bounds(cx, "phone-search").center();
    tap(cx, bar);
    assert!(typing(cx));
}

#[gpui::test]
fn a_lifted_finger_hovers_on_nothing(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(0);
    show(&view, cx, &chapter);
    let more = bounds(cx, "phone-more").center();
    tap(cx, more);
    bounds(cx, "phone-page-card-card");
    let at = cx.update(|window, _| window.mouse_position());
    assert!(at.x < px(0.0) && at.y < px(0.0), "{at:?}");
}

#[gpui::test]
fn a_tap_on_the_foot_row_counts_while_the_page_still_coasts(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(0);
    show(&view, cx, &chapter);
    // Off the row the finger only stops the coasting.
    swipe(cx, (200.0, 600.0), (0.0, -200.0));
    tap(cx, point(px(200.0), px(300.0)));
    assert_eq!(stand(&view, cx), Stand::Paper);

    swipe(cx, (200.0, 600.0), (0.0, -200.0));
    let more = bounds(cx, "phone-more").center();
    tap(cx, more);
    assert!(seen(cx, "phone-page-card-card").is_some(), "⋯ opened");
}

#[gpui::test]
fn a_second_tap_on_the_more_button_never_deletes_the_page(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(0);
    show(&view, cx, &chapter);
    let more = bounds(cx, "phone-more").center();
    tap(cx, more);
    bounds(cx, "phone-page-card-card");
    // The card is up for a while: this is no double tap.
    std::thread::sleep(Duration::from_millis(600));
    pump(cx);
    tap(cx, more);
    assert_eq!(chapters(&view, cx).first(), Some(&chapter));
}

/// Time stands still but for what a test lets pass.
fn wait(cx: &mut VisualTestContext, ms: u64) {
    dr_ui::anim::freeze(Some(dr_ui::anim::now() + Duration::from_millis(ms)));
    pump(cx);
}

fn with_motion(cx: &mut VisualTestContext) {
    dr_ui::anim::freeze(Some(dr_ui::anim::now()));
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(false), None)).unwrap();
    });
    pump(cx);
}

fn nudge_seen(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        Settings::device_memory(cx, "guides.seen")
            .is_some_and(|v| v.to_string().contains("phone-paper"))
    })
}

/// The first book opened on a device: the paper goes a little to both sides
/// by itself, and never again.
#[gpui::test]
fn the_first_book_shows_what_lies_under_its_paper_once(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    with_motion(cx);
    let x = |cx: &mut VisualTestContext| f32::from(bounds(cx, "phone-paper").left());
    wait(cx, 400);
    assert_eq!(x(cx), 0.0, "the workspace stands still first");
    assert!(!nudge_seen(cx));
    wait(cx, 100);
    assert!(nudge_seen(cx));
    wait(cx, 1000);
    assert_eq!(x(cx), 50.0);
    assert!(seen(cx, "phone-left").is_some());
    assert_eq!(stand(&view, cx), Stand::Paper, "nothing is open");
    wait(cx, 1450);
    assert_eq!(x(cx), -50.0);
    assert!(seen(cx, "phone-right").is_some());
    wait(cx, 1000);
    assert_eq!(x(cx), 0.0);
    wait(cx, 5000);
    assert_eq!(x(cx), 0.0);

    // Another window of the same device.
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.simulate_resize(size(px(W), px(H)));
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.read_with(cx, |ws, _| ws.book.v3().is_none()) {
        assert!(Instant::now() < deadline, "timed out waiting for the book");
        std::thread::sleep(Duration::from_millis(2));
        pump(cx);
    }
    pump(cx);
    for _ in 0..10 {
        wait(cx, 400);
        assert_eq!(bounds(cx, "phone-paper").left(), px(0.0));
    }
    dr_ui::anim::freeze(None);
}

/// A finger stops it where it is and does what it does.
#[gpui::test]
fn a_finger_stops_the_paper_that_moves_by_itself(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    with_motion(cx);
    wait(cx, 500);
    wait(cx, 1000);
    assert_eq!(bounds(cx, "phone-paper").left(), px(50.0));

    // The finger comes down: the paper stays under it, then goes back.
    let at = |x: f32| point(px(x), px(400.0));
    touch(cx, 1, TouchPhase::Started, at(200.0));
    wait(cx, 300);
    assert_eq!(bounds(cx, "phone-paper").left(), px(50.0));
    // It pushes the paper on from where it is.
    touch(cx, 1, TouchPhase::Moved, at(260.0));
    touch(cx, 1, TouchPhase::Moved, at(300.0));
    assert_eq!(bounds(cx, "phone-paper").left(), px(150.0));
    touch(cx, 1, TouchPhase::Ended, at(300.0));
    wait(cx, 1000);
    assert_eq!(stand(&view, cx), Stand::Side(Side::Left));

    tap(cx, point(px(W - 20.0), px(400.0)));
    wait(cx, 1000);
    for _ in 0..10 {
        wait(cx, 400);
        assert_eq!(bounds(cx, "phone-paper").left(), px(0.0));
    }
    dr_ui::anim::freeze(None);
}

/// One that only touches it sends it back.
#[gpui::test]
fn the_paper_goes_back_after_a_touch(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (_view, cx) = open(cx, &lib, &id);
    with_motion(cx);
    wait(cx, 500);
    wait(cx, 1000);
    tap(cx, point(px(200.0), px(400.0)));
    assert_eq!(bounds(cx, "phone-paper").left(), px(50.0));
    wait(cx, 1000);
    for _ in 0..10 {
        wait(cx, 400);
        assert_eq!(bounds(cx, "phone-paper").left(), px(0.0));
    }
    dr_ui::anim::freeze(None);
}

/// Not over or under anything else that asks for the author.
#[gpui::test]
fn the_paper_waits_until_nothing_is_in_front_of_it(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| ws.open_settings(window, cx));
    });
    with_motion(cx);
    for _ in 0..10 {
        wait(cx, 400);
        assert_eq!(bounds(cx, "phone-paper").left(), px(0.0));
    }
    assert!(!nudge_seen(cx));
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| assert!(ws.dismiss(window, cx)));
    });
    pump(cx);
    wait(cx, 0);
    wait(cx, 500);
    wait(cx, 1000);
    assert_eq!(bounds(cx, "phone-paper").left(), px(50.0));
    dr_ui::anim::freeze(None);
}

/// The system says at once where the keyboard will be, and takes a moment to
/// bring it there: what stands on it comes up and goes down with it.
#[gpui::test]
fn what_stands_on_the_keyboard_comes_with_it(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (_view, cx) = open(cx, &lib, &id);
    with_motion(cx);
    wait(cx, 2000);
    let edge = |cx: &mut VisualTestContext| cx.update(|_, cx| dr_ui::touch::edge(cx));
    let keyboard = |cx: &mut VisualTestContext, height: f32| {
        cx.update(|window, cx| {
            cx.set_global(StandInKeyboard(height));
            window.refresh();
        });
        pump(cx);
    };
    let rest = edge(cx);
    for (to, end) in [(336.0, 336.0), (0.0, rest)] {
        let from = edge(cx);
        keyboard(cx, to);
        assert_eq!(edge(cx), from, "not yet, to {to}");
        wait(cx, 90);
        let on = edge(cx);
        assert!(
            on > from.min(end) && on < from.max(end),
            "{from} {on} {end}"
        );
        wait(cx, 400);
        assert_eq!(edge(cx), end);
    }
    dr_ui::anim::freeze(None);
}

/// The sync cloud at the paper's foot says what it means where nothing
/// hovers: a tap brings its card up instead of putting the caret into the
/// text under it, its rows run, and a tap off the card puts it away.
#[gpui::test]
fn a_tap_on_the_sync_cloud_says_what_it_means(cx: &mut TestAppContext) {
    use dr_shell::sync::{MarkAction, MarkSpec, MarkVisual, set_mark_hook};
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    let chapter = chapters(&view, cx).remove(0);
    view.update(cx, |ws, cx| ws.open(chapter, Open::KEEP, cx));
    let tries = Rc::new(Cell::new(0));
    let tried = tries.clone();
    cx.update(|_, cx| {
        set_mark_hook(cx, move |_, _, _, _, _| {
            let tried = tried.clone();
            Some(MarkSpec {
                visual: MarkVisual::LooseSandCloud,
                faded_for_typing: false,
                title: "Synthetic offline".into(),
                detail: "Synthetic".into(),
                meta: None,
                progress: None,
                actions: vec![MarkAction {
                    id: "retry",
                    icon: dr_ui::sand::Icon::Rotate,
                    label: "Retry".into(),
                    run: Rc::new(move |_, _| tried.set(tried.get() + 1)),
                }],
            })
        });
    });
    let mark = bounds(cx, "paper-sync-mark").center();
    assert!(seen(cx, "paper-sync-card-card").is_none());
    tap(cx, mark);
    let card = bounds(cx, "paper-sync-card-card");
    let row = bounds(cx, "paper-sync-action-main-retry");
    assert!(card.contains(&row.center()));

    tap(cx, point(px(W / 2.0), px(120.0)));
    assert!(seen(cx, "paper-sync-card-card").is_none());

    tap(cx, mark);
    tap(cx, row.center());
    assert_eq!(tries.get(), 1);
    assert!(seen(cx, "paper-sync-card-card").is_none());
}

/// A phone ends an app it has put away and tells it nothing: the words
/// counted since the last time they were stored (once a minute) are stored
/// as the app goes, like what is half typed in a field, and the app is as it
/// was when the author comes back.
#[gpui::test]
fn what_was_written_is_stored_as_the_app_is_put_away(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut options = dr_workspace::library_options("0.2.0-dev");
    options.device = Some(dr_store::Device::open(dir.path().join("device")).unwrap());
    let store = dr_store::Library::open(dir.path().join("library"), options).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    let lib = Workspace::open(store, Default::default()).unwrap();
    let (view, cx) = open(cx, &lib, &id);
    let asked = Rc::new(Cell::new(0));
    cx.update(|_, cx| {
        dr_shell::release::store_when_going(cx, {
            let asked = asked.clone();
            move |_| {
                asked.set(asked.get() + 1);
                Box::pin(async {})
            }
        });
        dr_shell::release::before_exit(cx, |_| panic!("the app has not ended"));
        dr_view_stats::track_book(&id, cx);
    });
    let owner = entry_of(&chapters(&view, cx)[0]);
    // The day begins once every chapter is counted.
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx
        .update(|_, cx| dr_view_stats::today_live(&id, cx))
        .is_none()
    {
        assert!(Instant::now() < deadline, "the chapters were never counted");
        pump(cx);
        std::thread::sleep(Duration::from_millis(2));
    }
    let had = lib.library().doc_stats(&format!("body:{owner}/mod-prose"));
    let had = had.unwrap().unwrap().words as usize;
    let write = |words: usize| {
        command(
            &lib,
            "module.set_prose",
            json!({"book": id, "owner": owner, "module": "mod-prose",
                   "paragraphs": [{"text": "潮".repeat(had + words)}]}),
        )
    };
    write(300);
    let stored = |lib: &Workspace| {
        let input = json!({"book": id, "today": dr_view_stats::clock::today().to_string(),
                           "device": lib.writing_device()});
        let days = lib.call(&dr_workspace::Actor::User, "book.writing_days", input);
        days.unwrap()["output"]["mine_today"].as_i64().unwrap()
    };
    assert_eq!(stored(&lib), 0);

    cx.update(|_, cx| dr_shell::quit::put_away(cx));
    assert_eq!(stored(&lib), 300);
    assert_eq!(asked.get(), 1);

    // Nothing was closed: what is written next is counted too.
    write(500);
    cx.update(|_, cx| dr_shell::quit::put_away(cx));
    assert_eq!(stored(&lib), 500);
}
