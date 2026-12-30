//! GPUI visual & interaction tests for interactive Length Rhythm hover info
//! (rail + filled mode) and the Universal Filled Stats Dashboard.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_view_stats::{
    analytics::{self, TrendRange},
    v3::{self, Scope},
    v3_panel::{self, DashboardScope, Open},
};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AppContext as _, Context, Modifiers, ParentElement as _, Pixels, Point, Render, Styled as _,
    TouchPhase, VisualTestContext, Window, point, px, size,
};
use serde_json::{Value, json};

fn fixture() -> (tempfile::TempDir, Workspace, String) {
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
    for doc in store.docs(Some(&book), None).unwrap() {
        store.reindex_doc(&doc.doc_id).unwrap();
    }
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, book)
}

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

struct Root {
    id: &'static str,
    book: String,
    scope: Scope,
    fill_width: Option<f32>,
    open: Option<Open>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let panel = v3_panel::panel(
            self.id,
            &self.book,
            self.scope.clone(),
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            self.open.clone(),
            cx,
        );
        v3_panel::set_fill_width(self.id, self.fill_width, cx);
        gpui::div().size_full().child(panel)
    }
}

fn rhythm_bar_selector(idx: usize) -> &'static str {
    const NAMES: [&str; 16] = [
        "rhythm-bar-0",
        "rhythm-bar-1",
        "rhythm-bar-2",
        "rhythm-bar-3",
        "rhythm-bar-4",
        "rhythm-bar-5",
        "rhythm-bar-6",
        "rhythm-bar-7",
        "rhythm-bar-8",
        "rhythm-bar-9",
        "rhythm-bar-10",
        "rhythm-bar-11",
        "rhythm-bar-12",
        "rhythm-bar-13",
        "rhythm-bar-14",
        "rhythm-bar-15",
    ];
    NAMES[idx]
}

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn rhythm_hover_short_bar_updates_readout_and_clicks_open(cx: &mut gpui::TestAppContext) {
    const TAB: &str = "stats-rhythm-hover";
    let (_dir, ws, book) = fixture();

    // Create a brand-new 0-word entry under the same parent as the first chapter so
    // Length Rhythm contains a genuinely tiny/0-word bar beside populated bars.
    let initial = v3::load(&ws, &book, Scope::Book).unwrap();
    assert!(!initial.chapters.is_empty());
    let first_parent = initial.chapters[0].group_id.clone();
    let mut create_input = json!({
        "book": book,
        "title": "Short Stub Note"
    });
    if let Some(pid) = first_parent {
        create_input["parent"] = json!(pid);
    }
    let short_entry_id = call(&ws, "entry.create", create_input)["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let after_create = v3::load(&ws, &book, Scope::Book).unwrap();
    let short_idx = after_create
        .chapters
        .iter()
        .position(|c| c.entry_id == short_entry_id)
        .expect("new entry should appear in book rhythm sequence");
    assert_eq!(after_create.chapters[short_idx].words, 0);

    let clicked: Rc<RefCell<Option<Scope>>> = Rc::new(RefCell::new(None));
    let clicked_cb = clicked.clone();
    let open: Open = Rc::new(move |scope, _, _| {
        *clicked_cb.borrow_mut() = Some(scope);
    });

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws.clone()), cx));

    let shown_book = book.clone();
    let (root, cx) = cx.add_window_view(move |_, _| Root {
        id: TAB,
        book: shown_book,
        scope: Scope::Book,
        fill_width: None,
        open: Some(open),
    });
    cx.simulate_resize(size(px(340.0), px(1400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let view = cx.update(|_, cx| v3_panel::view(TAB, cx)).unwrap();
    wait(cx, "stats view loads book data", |cx| {
        view.read_with(cx, |v, _| v.loaded().is_some())
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Verify idle readout bounds and full-height hit target for the 0-word short bar.
    let idle_readout_bounds = cx
        .debug_bounds("rhythm-readout")
        .expect("rhythm readout strip rendered in rail mode");
    let selector = rhythm_bar_selector(short_idx);
    let bar_bounds = cx
        .debug_bounds(selector)
        .expect("short bar column rendered");
    assert!(
        f32::from(bar_bounds.size.height) >= 64.0,
        "even a 0-word bar must have a full-height hit column (got {:?})",
        bar_bounds.size.height
    );

    // Move pointer to the TOP of the short bar column (far above the 3px visual bar).
    let top_of_short_bar = point(
        bar_bounds.origin.x + bar_bounds.size.width * 0.5,
        bar_bounds.origin.y + px(8.0),
    );
    cx.simulate_mouse_move(top_of_short_bar, None, Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert_eq!(
        view.read_with(cx, |v, _| v.hovered_rhythm()),
        Some(short_idx),
        "hovering top of a 0-word bar column must select that bar"
    );
    let readout_text = view.read_with(cx, |v, _| v.rendered_rhythm_readout());
    assert!(
        readout_text.contains("Short Stub Note"),
        "hover readout should include entry title: {readout_text}"
    );
    assert!(
        readout_text.contains("0 words"),
        "hover readout should include word count: {readout_text}"
    );
    assert!(
        readout_text.contains("% of total"),
        "hover readout should include share of total: {readout_text}"
    );
    assert!(
        readout_text.contains("-100% vs avg"),
        "hover readout should include delta vs average: {readout_text}"
    );

    // Verify zero layout jitter when transitioning from idle to hovered.
    let hovered_readout_bounds = cx.debug_bounds("rhythm-readout").unwrap();
    assert!(
        (f32::from(hovered_readout_bounds.size.height)
            - f32::from(idle_readout_bounds.size.height))
        .abs()
            <= 1.0,
        "readout strip should not jump height on hover ({:?} vs {:?})",
        idle_readout_bounds.size.height,
        hovered_readout_bounds.size.height
    );

    // Clicking the short bar column opens that entry.
    cx.simulate_click(top_of_short_bar, Modifiers::none());
    assert_eq!(
        *clicked.borrow(),
        Some(Scope::Entry {
            id: short_entry_id.clone(),
            module: None,
        })
    );

    // Switch to wide filled mode and verify full-height hit column & hover there too.
    cx.simulate_resize(size(px(1200.0), px(2200.0)));
    root.update(cx, |r, cx| {
        r.fill_width = Some(1120.0);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let wide_bar_bounds = cx
        .debug_bounds(selector)
        .expect("short bar column rendered in filled mode");
    assert!(
        f32::from(wide_bar_bounds.size.height) >= 120.0,
        "filled-mode rhythm column must keep full plot height (got {:?})",
        wide_bar_bounds.size.height
    );
    let wide_top = point(
        wide_bar_bounds.origin.x + wide_bar_bounds.size.width * 0.5,
        wide_bar_bounds.origin.y + px(12.0),
    );
    cx.simulate_mouse_move(wide_top, None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.hovered_rhythm()),
        Some(short_idx)
    );

    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

#[gpui::test]
fn filled_dashboard_renders_universal_charts_and_toggles_range_and_scope(
    cx: &mut gpui::TestAppContext,
) {
    const TAB: &str = "stats-filled-dash";
    let (_dir, ws, book) = fixture();

    // Configure targets & multi-week writing history so every analytics card has real data.
    call(
        &ws,
        "project.update",
        json!({"book": book, "word_target": 50_000, "daily_word_target": 800}),
    );
    let today = dr_view_stats::clock::today().to_string();
    let today_num = analytics::day_number(&today);
    for (offset, words) in [
        (0, 950),
        (1, 620),
        (3, 1400),
        (7, 810),
        (15, 500),
        (45, 1100),
    ] {
        let day = analytics::day_of_number(today_num - offset);
        call(
            &ws,
            "writing_day.record",
            json!({
                "book": book,
                "device": "device-000000000000000000000009",
                "day": day,
                "words": words
            }),
        );
    }

    let book_data = v3::load(&ws, &book, Scope::Book).unwrap();
    assert_eq!(book_data.days.days.len(), 371);
    assert!(book_data.project_structure.paragraphs > 0);
    assert!(!book_data.template_breakdown.is_empty());

    let first_entry_id = book_data.documents[0].entry.clone().unwrap();
    let entry_scope = Scope::Entry {
        id: first_entry_id,
        module: Some("mod-prose".into()),
    };

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws.clone()), cx));

    let shown_book = book.clone();
    let (_root, cx) = cx.add_window_view(move |_, _| Root {
        id: TAB,
        book: shown_book,
        scope: entry_scope,
        fill_width: Some(1120.0),
        open: None,
    });
    cx.simulate_resize(size(px(1200.0), px(2400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let view = cx.update(|_, cx| v3_panel::view(TAB, cx)).unwrap();
    wait(cx, "filled stats loads entry+project snapshot", |cx| {
        view.read_with(cx, |v, _| v.loaded().is_some())
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Defaults to Project overview while filled, rendering all universal analytics cards.
    assert_eq!(
        view.read_with(cx, |v, _| v.dashboard_scope()),
        DashboardScope::Project
    );
    for card in [
        "stats-dash-header",
        "stats-kpi-strip",
        "dash-heatmap-card",
        "dash-daily-trend-card",
        "dash-cumulative-card",
        "dash-length-rhythm",
        "dash-length-hist-card",
        "dash-weekday-card",
        "dash-structure-project",
    ] {
        assert!(
            cx.debug_bounds(card).is_some(),
            "filled Project dashboard should render `{card}`"
        );
    }

    // Hover canvas charts to ensure pointer hit-testing works with zero panic.
    for plot in [
        "dash-heatmap-cells",
        "dash-daily-plot",
        "dash-cumulative-plot",
    ] {
        let bounds = cx.debug_bounds(plot).expect(plot);
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    let reads_before = view.read_with(cx, |v, _| v.reads());

    // Click the 90d and 365d Segmented options on Daily Output without triggering reloads.
    for (opt_selector, expected) in [
        ("stats-filled-dash-dash-trend-range-90d", TrendRange::D90),
        ("stats-filled-dash-dash-trend-range-365d", TrendRange::D365),
        ("stats-filled-dash-dash-trend-range-30d", TrendRange::D30),
    ] {
        let opt_bounds = cx
            .debug_bounds(opt_selector)
            .unwrap_or_else(|| panic!("missing segmented option `{opt_selector}`"));
        cx.simulate_click(opt_bounds.center(), Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(view.read_with(cx, |v, _| v.trend_range()), expected);
    }

    // Switch Filled Dashboard scope from Project -> Current via the header Segmented toggle.
    let current_btn = cx
        .debug_bounds("stats-filled-dash-dash-scope-switch-Current")
        .expect("Current scope toggle rendered when an entry is open");
    cx.simulate_click(current_btn.center(), Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert_eq!(
        view.read_with(cx, |v, _| v.dashboard_scope()),
        DashboardScope::Current
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.reads()),
        reads_before,
        "toggling range or Project/Current scope must be instantaneous with zero reload"
    );

    for card in [
        "stats-entry-kpis",
        "dash-entry-coords",
        "dash-entry-refs",
        "dash-structure-entry",
        "dash-length-rhythm",
    ] {
        assert!(
            cx.debug_bounds(card).is_some(),
            "filled Current-entry dashboard should render `{card}`"
        );
    }
    assert!(
        cx.debug_bounds("dash-heatmap-card").is_none(),
        "Current-entry view replaces project-wide heatmap with entry analytics"
    );

    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

#[gpui::test]
fn filled_dashboard_supports_bookless_markdown_vault(cx: &mut gpui::TestAppContext) {
    const TAB: &str = "stats-bookless-dash";
    let (_dir, ws, book) = fixture();
    call(
        &ws,
        "project.update",
        json!({"book": book, "has_book": false}),
    );

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws.clone()), cx));

    let shown_book = book.clone();
    let (_root, cx) = cx.add_window_view(move |_, _| Root {
        id: TAB,
        book: shown_book,
        scope: Scope::Book,
        fill_width: Some(1080.0),
        open: None,
    });
    cx.simulate_resize(size(px(1160.0), px(2000.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let view = cx.update(|_, cx| v3_panel::view(TAB, cx)).unwrap();
    wait(cx, "bookless vault loads stats", |cx| {
        view.read_with(cx, |v, _| v.loaded().is_some())
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(view.read_with(cx, |v, _| !v.loaded().unwrap().has_book));
    assert!(
        view.read_with(cx, |v, _| !v.loaded().unwrap().rhythm_bars().is_empty()),
        "bookless vault should still populate universal prose rhythm bars"
    );
    for card in [
        "stats-kpi-strip",
        "dash-length-rhythm",
        "dash-length-hist-card",
        "dash-structure-vault",
    ] {
        assert!(
            cx.debug_bounds(card).is_some(),
            "bookless filled dashboard should render `{card}`"
        );
    }
    assert!(
        cx.debug_bounds("dash-heatmap-card").is_none(),
        "bookless project must not render writing-day heatmap"
    );

    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

/// A bar is a pointer's to read and to open. A finger opens it with a tap
/// and reads it held, and what it says stays when the finger is gone.
#[gpui::test]
fn on_a_phone_a_held_bar_is_read_and_a_tapped_one_opens(cx: &mut gpui::TestAppContext) {
    const TAB: &str = "stats-rhythm-phone";
    let (_dir, ws, book) = fixture();
    let clicked: Rc<RefCell<Option<Scope>>> = Rc::new(RefCell::new(None));
    let clicked_cb = clicked.clone();
    let open: Open = Rc::new(move |scope, _, _| *clicked_cb.borrow_mut() = Some(scope));
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_view_stats::init(Some(ws.clone()), cx);
    });
    let (_root, cx) = cx.add_window_view(move |_, _| Root {
        id: TAB,
        book,
        scope: Scope::Book,
        fill_width: None,
        open: Some(open),
    });
    cx.simulate_resize(size(px(341.0), px(1400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let view = cx.update(|_, cx| v3_panel::view(TAB, cx)).unwrap();
    wait(cx, "stats view loads book data", |cx| {
        view.read_with(cx, |v, _| v.loaded().is_some())
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let plot = cx.debug_bounds("rhythm-plot").unwrap();
    assert!(plot.right() <= px(341.0));
    let bars = view.read_with(cx, |v, _| v.loaded().unwrap().rhythm_bars().len());
    assert!(bars > 2);
    let bar = |ix: usize| {
        let along = plot.size.width * ((ix as f32 + 0.5) / bars as f32);
        point(plot.left() + along, plot.center().y)
    };

    let read = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.hovered_rhythm());
    hold(cx, bar(1), bar(1));
    let away = point(px(-1.0), px(-1.0));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    assert_eq!(read(cx), Some(1), "it stays when the finger is gone");
    // Going along the bars it reads each it comes to.
    hold(cx, bar(1), bar(2));
    assert_eq!(read(cx), Some(2));
    assert!(clicked.borrow().is_none(), "a held bar does not open");

    tap(cx, bar(1));
    assert!(clicked.borrow().is_some());
    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    let touch = gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position: at,
        ..Default::default()
    };
    cx.update(|window, cx| window.dispatch_event(gpui::PlatformInput::Touch(touch), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Ended, at);
}

/// A finger held at `from`, then taken to `to` and off.
fn hold(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    finger(cx, TouchPhase::Started, from);
    cx.executor().advance_clock(Duration::from_millis(700));
    cx.run_until_parked();
    for i in 1..=4 {
        finger(cx, TouchPhase::Moved, from + (to - from) * (i as f32 / 4.0));
    }
    finger(cx, TouchPhase::Ended, to);
}

/// The statistics of `scope` filling a phone's window, tall enough to have
/// all of them drawn.
fn filled_on_a_phone<'a>(
    cx: &'a mut gpui::TestAppContext,
    tab: &'static str,
    ws: &Workspace,
    book: &str,
    scope: Scope,
) -> (gpui::Entity<v3_panel::View>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_view_stats::init(Some(ws.clone()), cx);
    });
    let book = book.to_owned();
    let (_, cx) = cx.add_window_view(move |_, _| Root {
        id: tab,
        book,
        scope,
        fill_width: Some(PHONE),
        open: None,
    });
    cx.simulate_resize(size(px(PHONE), px(5000.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let view = cx.update(|_, cx| v3_panel::view(tab, cx)).unwrap();
    view.update(cx, |v, cx| v.set_charts_tab(true, cx));
    wait(cx, "the filled statistics are read", |cx| {
        view.read_with(cx, |v, _| v.loaded().is_some())
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (view, cx)
}

const PHONE: f32 = 393.0;

/// `cards` one under the other over the width of a phone's window.
fn stand_in_a_column(cx: &mut VisualTestContext, cards: &[&'static str]) {
    let mut last: Option<gpui::Bounds<Pixels>> = None;
    for &card in cards {
        let at = cx.debug_bounds(card).unwrap_or_else(|| panic!("{card}"));
        assert_eq!(
            (at.left(), at.right()),
            (px(16.0), px(PHONE - 16.0)),
            "{card}"
        );
        if let Some(last) = last {
            assert!(at.top() >= last.bottom(), "{card} is under the one before");
        }
        last = Some(at);
    }
}

/// A phone's charts are the desktop's filled statistics in one column, and a
/// finger reads every one: a tap, held, and going along.
#[gpui::test]
fn on_a_phone_the_filled_dashboard_is_one_column_a_finger_reads(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, book) = fixture();
    call(
        &ws,
        "project.update",
        json!({"book": book, "word_target": 50_000, "daily_word_target": 800}),
    );
    let today = analytics::day_number(&dr_view_stats::clock::today().to_string());
    for (offset, words) in [(0, 950), (3, 1400), (15, 500), (45, 1100), (200, 700)] {
        call(
            &ws,
            "writing_day.record",
            json!({
                "book": book,
                "device": "device-000000000000000000000009",
                "day": analytics::day_of_number(today - offset),
                "words": words
            }),
        );
    }
    let (view, cx) = filled_on_a_phone(cx, "stats-phone-filled", &ws, &book, Scope::Book);
    stand_in_a_column(
        cx,
        &[
            "stats-dash-header",
            "stats-kpi-strip",
            "dash-heatmap-card",
            "dash-daily-trend-card",
            "dash-cumulative-card",
            "dash-length-rhythm",
            "dash-length-hist-card",
            "dash-weekday-card",
            "dash-structure-project",
        ],
    );

    // Each chart has the width of its card.
    let read = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.hovered_parts());
    for (ix, plot) in [
        (0, "dash-heatmap-cells"),
        (1, "dash-daily-plot"),
        (2, "dash-cumulative-plot"),
        (3, "dash-hist-plot"),
        (4, "dash-weekday-plot"),
    ] {
        let at = cx.debug_bounds(plot).unwrap_or_else(|| panic!("{plot}"));
        assert!(at.size.width > px(PHONE * 0.7), "{plot}: {at:?}");
        assert!(at.right() <= px(PHONE - 16.0), "{plot}: {at:?}");
        let off = |across: f32| at.origin + point(at.size.width * across, at.size.height * 0.5);
        assert_eq!(read(cx)[ix], None, "{plot}");
        tap(cx, off(0.1));
        let tapped = read(cx)[ix].unwrap_or_else(|| panic!("{plot} tapped"));
        hold(cx, off(0.5), off(0.5));
        let held = read(cx)[ix].unwrap_or_else(|| panic!("{plot} held"));
        hold(cx, off(0.5), off(0.9));
        let along = read(cx)[ix].unwrap_or_else(|| panic!("{plot} gone along"));
        assert!(
            tapped < held && held < along,
            "{plot}: {tapped} {held} {along}"
        );
        // What it says while it is read moves nothing under the finger.
        assert_eq!(cx.debug_bounds(plot), Some(at), "{plot}");
    }
    // The year's second half goes on from its first.
    let late = cx.debug_bounds("dash-heatmap-cells-late").unwrap();
    let cells = cx.debug_bounds("dash-heatmap-cells").unwrap();
    assert!(late.top() > cells.bottom() && late.right() == cells.right());
    tap(cx, point(late.right() - px(3.0), late.top() + px(3.0)));
    let monday = read(cx)[0].unwrap();
    assert!(monday > 7 * 50, "of the last weeks: {monday}");

    // Further back in time the days are more, and as wide in all.
    let plot = cx.debug_bounds("dash-daily-plot").unwrap();
    let year = cx
        .debug_bounds("stats-phone-filled-dash-trend-range-365d")
        .unwrap();
    assert!(year.right() <= px(PHONE - 16.0));
    tap(cx, year.center());
    assert_eq!(view.read_with(cx, |v, _| v.trend_range()), TrendRange::D365);
    let over = cx.debug_bounds("dash-daily-plot").unwrap();
    assert_eq!(over.size, plot.size);
    tap(cx, over.center());
    assert!(read(cx)[1].is_some_and(|day| (170..200).contains(&day)));

    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

/// The open entry's own, on the switch of the header.
#[gpui::test]
fn on_a_phone_the_filled_dashboard_of_an_entry_is_one_column(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, book) = fixture();
    let documents = v3::load(&ws, &book, Scope::Book).unwrap().documents;
    let scope = Scope::Entry {
        id: documents[0].entry.clone().unwrap(),
        module: Some("mod-prose".into()),
    };
    let (view, cx) = filled_on_a_phone(cx, "stats-phone-entry", &ws, &book, scope);
    let current = cx
        .debug_bounds("stats-phone-entry-dash-scope-switch-Current")
        .unwrap();
    assert!(current.left() >= px(16.0) && current.right() <= px(PHONE - 16.0));
    tap(cx, current.center());
    assert_eq!(
        view.read_with(cx, |v, _| v.dashboard_scope()),
        DashboardScope::Current
    );
    stand_in_a_column(
        cx,
        &[
            "stats-dash-header",
            "stats-entry-kpis",
            "dash-entry-coords",
            "dash-entry-refs",
            "dash-structure-entry",
            "dash-length-rhythm",
        ],
    );
    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

/// The Tab a phone was left at is there the next time; a material, with
/// nothing to chart, has none.
#[gpui::test]
fn on_a_phone_the_statistics_tab_is_kept(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, book) = fixture();
    let (view, cx) = filled_on_a_phone(cx, "stats-phone-kept", &ws, &book, Scope::Book);
    assert!(cx.debug_bounds("stats-filled-root").is_some());
    let again = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            cx.new(|_| v3_panel::View::new("stats-phone-again".into(), Some(ws.clone())))
                .read(cx)
                .charts_tab()
        })
    };
    assert!(again(cx));
    let overview = cx.debug_bounds("stats-phone-kept-tabs-Overview").unwrap();
    tap(cx, overview.center());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(!view.read_with(cx, |v, _| v.charts_tab()));
    assert!(cx.debug_bounds("stats-filled-root").is_none());
    assert!(!again(cx));
    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}

/// A project without a book fills it with what it has.
#[gpui::test]
fn on_a_phone_a_bookless_project_fills_it_too(cx: &mut gpui::TestAppContext) {
    let (_dir, ws, book) = fixture();
    call(
        &ws,
        "project.update",
        json!({"book": book, "has_book": false}),
    );
    let (_, cx) = filled_on_a_phone(cx, "stats-phone-bookless", &ws, &book, Scope::Book);
    stand_in_a_column(
        cx,
        &[
            "stats-kpi-strip",
            "dash-length-rhythm",
            "dash-length-hist-card",
            "dash-structure-vault",
        ],
    );
    assert!(cx.debug_bounds("dash-heatmap-card").is_none());
    cx.update(|_, cx| dr_view_stats::release(cx));
    ws.close();
}
