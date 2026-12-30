//! The islands on a phone (docs/rust-rewrite/phone.md): one finger moves
//! them every way at once and never out of sight, a tap brings an entry's
//! card up at the foot, a held entry is carried to another island, and two
//! fingers, or the buttons, look nearer and farther.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads, over
//! dr-testkit's tiny writing project.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace,
    settings::registry,
    v3::tab_fill::FillLayout,
    workspace::{Side, phone::stand::Stand},
};
use dr_view_element_overview::ElementOverview;
use dr_workspace::{Workspace as Library, WorkspaceOptions, commands::v3::types::TabMount};
use gpui::{
    Bounds, Entity, PinchEvent, Pixels, PlatformInput, Point, TestAppContext, TouchEvent, TouchId,
    TouchPhase, VisualTestContext, point, px, size,
};
use serde_json::json;

const W: f32 = 393.0;
const H: f32 = 852.0;

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// The element Tab as its islands, over a phone's whole window.
fn isles(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<ElementOverview>,
    &mut VisualTestContext,
) {
    let (dir, _, ov, cx) = isles_at(cx, Stand::SideFull(Side::Left));
    (dir, ov, cx)
}

/// The element Tab as its islands, in a phone's window, the left panel
/// standing at `stand`.
fn isles_at(
    cx: &mut TestAppContext,
    stand: Stand,
) -> (
    tempfile::TempDir,
    Entity<Workspace>,
    Entity<ElementOverview>,
    &mut VisualTestContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("test")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(&store).unwrap();
    store.rebuild_stale_indexes().unwrap();
    let lib = Library::open(store, WorkspaceOptions::default()).unwrap();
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
                library: Some(lib),
                book: Some(book),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
        dr_view_element_overview::init(cx);
        dr_ui::touch::set_phone(true, cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (shell, cx) = cx.add_window_view(Workspace::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(W), px(H)));
    wait(cx, "the book", |cx| {
        shell.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.book_memory_ready())
    });
    shell.update_in(cx, |ws, window, cx| ws.stand_at(stand, window, cx));
    wait(cx, "the left panel", |cx| {
        shell.read_with(cx, |ws, _| ws.v3_sidebar.is_some())
    });
    cx.update(|_, cx| {
        let ws = shell.read(cx);
        let v = ws.book.v3().unwrap();
        let tab = v
            .project
            .tabs
            .iter()
            .find(|tab| match &tab.mount {
                TabMount::Entry { entry } => v
                    .levels
                    .get(entry)
                    .is_some_and(|level| level.settings.display == "island"),
                _ => false,
            })
            .expect("a Tab of islands")
            .id
            .clone();
        let sidebar = ws.v3_sidebar.clone().unwrap();
        sidebar.update(cx, |sidebar, cx| {
            sidebar.choose(&tab, cx);
            sidebar.choose_fill_layout(FillLayout::Island, cx);
        });
    });
    wait(cx, "the islands", |cx| {
        cx.debug_bounds("se-viewport").is_some()
            && cx.update(|_, cx| {
                dr_view_element_overview::current(cx).is_some_and(|ov| ov.read(cx).is_ready())
            })
    });
    let ov = cx.update(|_, cx| dr_view_element_overview::current(cx).unwrap());
    pump(cx);
    (dir, shell, ov, cx)
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: at,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

/// The finger already down moves from `from` to `to`.
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        touch(cx, TouchPhase::Moved, from + (to - from) * t);
    }
}

fn swipe(cx: &mut VisualTestContext, from: Point<Pixels>, by: (f32, f32)) {
    let to = from + point(px(by.0), px(by.1));
    touch(cx, TouchPhase::Started, from);
    drag(cx, from, to);
    touch(cx, TouchPhase::Ended, to);
    pump(cx);
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

fn pinch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>, delta: f32) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Pinch(PinchEvent {
                position: at,
                delta,
                phase,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

/// Two fingers down at `from`, their middle going to `to` while what is
/// between them gets `times` as large, and off again.
fn spread(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, times: f32) {
    pinch(cx, TouchPhase::Started, from, 0.0);
    let step = times.powf(1.0 / 8.0) - 1.0;
    for i in 1..=8 {
        let at = from + (to - from) * (i as f32 / 8.0);
        pinch(cx, TouchPhase::Moved, at, step);
    }
    pinch(cx, TouchPhase::Ended, to, 0.0);
}

/// The place on the islands' own paper that is at `at` in the window.
fn under(ov: &Entity<ElementOverview>, cx: &mut VisualTestContext, at: Point<Pixels>) -> [f32; 2] {
    let view = cx.debug_bounds("se-viewport").unwrap();
    let at = at - view.origin;
    ov.read_with(cx, |v, _| {
        [
            (f32::from(at.x) - v.pan().x) / v.zoom(),
            (f32::from(at.y) - v.pan().y) / v.zoom(),
        ]
    })
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.5)
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn card(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    bounds(cx, format!("se-isles-card-{id}")).unwrap_or_else(|| panic!("the card of {id}"))
}

/// A place of the canvas with nothing on it: its lower right, over the
/// buttons.
fn water(cx: &mut VisualTestContext) -> Point<Pixels> {
    let view = cx.debug_bounds("se-viewport").unwrap();
    point(view.right() - px(24.0), view.bottom() - px(120.0))
}

/// The entries of each island that takes entries, with the island.
fn by_island(
    ov: &Entity<ElementOverview>,
    cx: &mut VisualTestContext,
) -> Vec<(String, Vec<String>)> {
    ov.read_with(cx, |v, _| {
        v.island_models()
            .iter()
            .filter(|m| m.creation_level_id.is_some())
            .map(|m| {
                let on = m.groups.iter().flat_map(|g| &g.items);
                (m.island_id.clone(), on.map(|e| e.id.clone()).collect())
            })
            .collect()
    })
}

/// The first island's first entry, another island's first, and that island.
fn two(ov: &Entity<ElementOverview>, cx: &mut VisualTestContext) -> (String, String, String) {
    let all = by_island(ov, cx);
    let mut held = all.iter().filter(|(_, on)| !on.is_empty());
    let (one, other) = (held.next().unwrap(), held.next().expect("two islands"));
    (one.1[0].clone(), other.1[0].clone(), other.0.clone())
}

#[gpui::test]
fn the_islands_open_across_the_window_and_one_finger_moves_them_every_way(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let view = cx.debug_bounds("se-viewport").unwrap();
    let (first, _, _) = two(&ov, cx);
    let at = card(cx, &first);
    assert!(at.left() >= view.left() && at.right() <= view.right());
    assert!(at.top() >= view.top() && at.top() < view.top() + px(120.0));

    let (pan, from) = (ov.read_with(cx, |v, _| v.pan()), water(cx));
    swipe(cx, from, (-60.0, -90.0));
    let moved = ov.read_with(cx, |v, _| v.pan());
    assert!((moved.x - pan.x + 60.0).abs() < 1.0, "{pan:?} {moved:?}");
    assert!((moved.y - pan.y + 90.0).abs() < 1.0, "{pan:?} {moved:?}");
}

/// On the half panel a finger on the canvas moves the islands, not the
/// panel; the panel is pushed from the lines over them, or from the paper
/// beside.
#[gpui::test]
fn on_the_half_panel_a_finger_moves_the_islands_and_not_the_panel(cx: &mut TestAppContext) {
    let (_dir, shell, ov, cx) = isles_at(cx, Stand::Side(Side::Left));
    let stand = |cx: &mut VisualTestContext| shell.read_with(cx, |ws, cx| ws.stand(cx));
    let view = cx.debug_bounds("se-viewport").unwrap();
    assert_eq!((view.left(), view.right()), (px(0.0), px(W - 52.0)));
    let (first, _, _) = two(&ov, cx);
    let at = card(cx, &first);
    assert!(at.left() >= view.left() && at.right() <= view.right());

    let (pan, from) = (ov.read_with(cx, |v, _| v.pan()), water(cx));
    swipe(cx, from, (-120.0, -40.0));
    let moved = ov.read_with(cx, |v, _| v.pan());
    assert!((moved.x - pan.x + 120.0).abs() < 1.0, "{pan:?} {moved:?}");
    assert!((moved.y - pan.y + 40.0).abs() < 1.0, "{pan:?} {moved:?}");
    assert_eq!(stand(cx), Stand::Side(Side::Left));

    // From the line of ways: filled, the islands still, and back.
    let line = cx.debug_bounds("v5-tab-unfilled-layout-scroll").unwrap();
    let count = point(px(24.0), line.center().y);
    swipe(cx, count, (60.0, 0.0));
    assert_eq!(stand(cx), Stand::SideFull(Side::Left));
    let wide = cx.debug_bounds("se-viewport").unwrap();
    assert_eq!((wide.left(), wide.right()), (px(0.0), px(W)));
    let near = |a: gpui::Point<f32>, b: gpui::Point<f32>| {
        (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5
    };
    assert!(near(ov.read_with(cx, |v, _| v.pan()), moved));
    swipe(
        cx,
        point(px(300.0), line.center().y - px(44.0)),
        (-60.0, 0.0),
    );
    assert_eq!(stand(cx), Stand::Side(Side::Left));
    swipe(cx, point(px(W - 20.0), px(H / 2.0)), (-120.0, 0.0));
    assert_eq!(stand(cx), Stand::Paper);

    // An entry changed while the panel is away is there when it is out.
    assert!(
        cx.debug_bounds("se-viewport")
            .is_none_or(|v| v.right() <= px(0.0))
    );
}

/// Long words leave the find field its room: the line over the islands is
/// longer than the half panel then, and slides under a finger.
#[gpui::test]
fn the_line_over_the_islands_slides_where_its_words_are_long(cx: &mut TestAppContext) {
    let (_dir, shell, _, cx) = isles_at(cx, Stand::Side(Side::Left));
    cx.update(|_, cx| dr_shell::strings::Strings::install(dr_i18n::Locale::PtBr, cx));
    pump(cx);
    let at = |cx: &mut VisualTestContext, name: &'static str| cx.debug_bounds(name).unwrap();
    let line = at(cx, "se-head-end");
    let focus = at(cx, "se-focus-control");
    assert!(at(cx, "se-find").size.width >= px(96.0));
    assert!(line.right() <= px(W - 52.0), "{line:?}");
    assert!(focus.right() > line.right(), "it all fits: {focus:?}");
    // From the words, not from a field.
    let from = point(
        at(cx, "se-threshold-control").left() + px(20.0),
        line.center().y,
    );
    swipe(cx, from, (-200.0, 0.0));
    pump(cx);
    let stand = shell.read_with(cx, |ws, cx| ws.stand(cx));
    assert_eq!(stand, Stand::Side(Side::Left));
    assert!(at(cx, "se-focus-control").right() <= line.right());
}

#[gpui::test]
fn some_island_stays_in_sight_however_far_they_are_pushed(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let view = cx.debug_bounds("se-viewport").unwrap();
    let ids: Vec<String> = ov.read_with(cx, |v, _| {
        v.island_models()
            .iter()
            .map(|m| m.island_id.clone())
            .collect()
    });
    for way in [(1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)] {
        for _ in 0..12 {
            let far = (way.0 * 300.0, way.1 * 400.0);
            let from = point(
                if way.0 > 0.0 {
                    view.left() + px(20.0)
                } else {
                    view.right() - px(20.0)
                },
                if way.1 > 0.0 {
                    view.top() + px(20.0)
                } else {
                    view.bottom() - px(120.0)
                },
            );
            swipe(cx, from, far);
        }
        let seen = ids.iter().any(|id| {
            bounds(cx, format!("se-category-box-{id}")).is_some_and(|b| {
                let b = b.intersect(&view);
                b.size.width >= px(80.0) && b.size.height >= px(80.0)
            })
        });
        assert!(seen, "pushed {way:?}, an island is still there");
    }
}

#[gpui::test]
fn a_tap_brings_an_entrys_card_up_at_the_foot(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let (first, _, _) = two(&ov, cx);
    let at = card(cx, &first).center();
    tap(cx, at);
    let foot = cx.debug_bounds("entry-card").expect("its card");
    assert!(foot.bottom() > px(H / 2.0) && foot.size.width > px(W * 0.8));
    // Not the desktop's sheet beside the canvas, which a phone has no room for.
    assert!(!ov.read_with(cx, |v, cx| v.peek().read(cx).is_open()));
    let pan = ov.read_with(cx, |v, _| v.pan());
    // A tap beside it puts it away, and moves nothing.
    tap(cx, point(px(W / 2.0), px(20.0)));
    assert!(cx.debug_bounds("entry-card").is_none());
    assert_eq!(ov.read_with(cx, |v, _| v.pan()), pan);
}

#[gpui::test]
fn a_held_entry_shows_its_card_and_goes_where_the_finger_takes_it(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let (first, onto, island) = two(&ov, cx);
    let pan = ov.read_with(cx, |v, _| v.pan());
    let (from, to) = (card(cx, &first).center(), card(cx, &onto).center());
    touch(cx, TouchPhase::Started, from);
    cx.executor().advance_clock(Duration::from_millis(600));
    pump(cx);
    assert!(cx.debug_bounds("entry-card").is_some(), "held: its card");
    drag(cx, from, to);
    assert!(cx.debug_bounds("entry-card").is_none(), "carried off: gone");
    touch(cx, TouchPhase::Ended, to);
    wait(cx, "the entry on the other island", |cx| {
        by_island(&ov, cx)
            .iter()
            .any(|(id, on)| *id == island && on.contains(&first))
    });
    assert_eq!(
        ov.read_with(cx, |v, _| v.pan()),
        pan,
        "the canvas stood still under it"
    );
    assert!(!ov.read_with(cx, |v, cx| v.peek().read(cx).is_open()));
}

#[gpui::test]
fn buttons_look_nearer_and_farther_and_back(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let zoom = |cx: &mut VisualTestContext| ov.read_with(cx, |v, _| v.zoom());
    let (start, pan) = (zoom(cx), ov.read_with(cx, |v, _| v.pan()));
    let row = cx.debug_bounds("se-zoom").expect("the buttons");
    assert!(row.size.height >= px(40.0));
    let at = |n: f32| point(row.left() + row.size.width * n, row.center().y);
    tap(cx, at(1.0 / 6.0));
    assert!(zoom(cx) < start);
    tap(cx, at(0.5));
    tap(cx, at(0.5));
    assert!(zoom(cx) > start);
    tap(cx, at(5.0 / 6.0));
    assert_eq!((zoom(cx), ov.read_with(cx, |v, _| v.pan())), (start, pan));
}

#[gpui::test]
fn two_fingers_look_nearer_and_farther_at_what_is_between_them(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let zoom = |cx: &mut VisualTestContext| ov.read_with(cx, |v, _| v.zoom());
    let start = zoom(cx);
    let (first, _, _) = two(&ov, cx);
    // Over an entry's card as well: it is on the canvas.
    let at = card(cx, &first).center();
    let there = under(&ov, cx, at);
    spread(cx, at, at, 1.4);
    assert!((zoom(cx) / start - 1.4).abs() < 0.01, "{}", zoom(cx));
    assert!(near(under(&ov, cx, at), there), "what was between them is");
    assert!(cx.debug_bounds("entry-card").is_none(), "no card came up");

    // Fingers that go on as they close take it with them.
    let to = at + point(px(30.0), px(60.0));
    spread(cx, at, to, 0.8);
    assert!((zoom(cx) / start - 1.12).abs() < 0.01);
    assert!(near(under(&ov, cx, to), there));

    // Kept as the buttons keep it: they go back from it, and on from it.
    let row = cx.debug_bounds("se-zoom").unwrap();
    let home = point(row.left() + row.size.width * (5.0 / 6.0), row.center().y);
    tap(cx, home);
    assert!((zoom(cx) - start).abs() < 0.001);
}

#[gpui::test]
fn two_fingers_go_no_further_than_the_buttons_and_lose_no_island(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let view = cx.debug_bounds("se-viewport").unwrap();
    let zoom = |cx: &mut VisualTestContext| ov.read_with(cx, |v, _| v.zoom());
    let ids: Vec<String> = ov.read_with(cx, |v, _| {
        v.island_models()
            .iter()
            .map(|m| m.island_id.clone())
            .collect()
    });
    let in_sight = |cx: &mut VisualTestContext| {
        ids.iter().any(|id| {
            bounds(cx, format!("se-category-box-{id}")).is_some_and(|b| {
                let b = b.intersect(&view);
                b.size.width > px(0.0) && b.size.height > px(0.0)
            })
        })
    };
    let corner = view.origin + point(px(12.0), px(12.0));
    let far = point(view.right() - px(12.0), view.bottom() - px(90.0));
    spread(cx, corner, far, 40.0);
    let most = zoom(cx);
    assert_eq!(most, 2.0);
    assert!(in_sight(cx));
    let row = cx.debug_bounds("se-zoom").unwrap();
    tap(cx, point(row.center().x, row.center().y));
    assert_eq!(zoom(cx), most, "nor does the button");
    spread(cx, far, corner, 0.01);
    assert_eq!(zoom(cx), 0.4);
    assert!(in_sight(cx));
}

#[gpui::test]
fn two_fingers_on_what_lies_over_the_islands_leave_them_alone(cx: &mut TestAppContext) {
    let (_dir, ov, cx) = isles(cx);
    let looks = |cx: &mut VisualTestContext| ov.read_with(cx, |v, _| (v.zoom(), v.pan()));
    let start = looks(cx);
    let row = cx.debug_bounds("se-zoom").unwrap().center();
    spread(cx, row, row, 1.5);
    assert_eq!(looks(cx), start, "its buttons");

    let (first, _, _) = two(&ov, cx);
    let at = card(cx, &first).center();
    tap(cx, at);
    let foot = cx.debug_bounds("entry-card").expect("its card").center();
    spread(cx, foot, foot, 1.5);
    spread(cx, point(px(W / 2.0), px(200.0)), foot, 1.5);
    assert_eq!(looks(cx), start, "an entry's card, and what it covers");
}
