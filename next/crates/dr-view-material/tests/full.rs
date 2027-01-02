//! A picture and a PDF over a phone's whole window (`dr_view_material::full`),
//! under raw touches read by GPUI's own recognizer.

use std::time::{Duration, Instant};

use dr_shell::nav::{Open, Target as NavTarget};
use dr_shell::settings::registry;
use dr_shell::{Services, Settings, SettingsFile, ShellInfo};
use dr_store::Library;
use dr_view_material::MediaPage;
use dr_view_material::full::Full;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Bounds, Entity, PinchEvent, Pixels, PlatformInput, Point, TestAppContext, TouchEvent, TouchId,
    TouchPhase, VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

const W: f32 = 393.0;
const H: f32 = 852.0;

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn id_of(made: &Value) -> String {
    made["id"].as_str().unwrap().to_owned()
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A phone's window on the page of a material holding `bytes`.
fn page<'a>(
    cx: &'a mut TestAppContext,
    dir: &tempfile::TempDir,
    title: &str,
    bytes: Vec<u8>,
) -> (
    Entity<dr_shell::Workspace>,
    Entity<MediaPage>,
    &'a mut VisualTestContext,
) {
    let lib = Library::open(dir.path(), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = id_of(&call(&ws, "project.create", json!({"name": "素材"})));
    let asset = dr_view_material::import::import_bytes(&ws, &book, None, bytes, title)
        .unwrap()
        .material;
    call(
        &ws,
        "entry_template.put",
        json!({"book": book, "template": {"id": "test-media-template", "name": "媒体",
            "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]}}),
    );
    let entry = id_of(&call(
        &ws,
        "entry.create",
        json!({"book": book, "template": "test-media-template", "title": title}),
    ));
    let item = dr_model::id::new_uuid_v7();
    call(
        &ws,
        "module.put_media",
        json!({"book": book, "entry": entry, "module": "mod-media",
            "item": {"id": item, "asset": asset, "caption": ""}}),
    );

    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(registry::UI_LOCALE, "zh-CN".into(), None).ok();
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(dr_ui::Appearance::Light),
            },
            Services {
                library: Some(ws.clone()),
                ..Default::default()
            },
            file,
            cx,
        );
        dr_view_material::init(cx);
        dr_ui::touch::set_phone(true, cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (shell, cx) = cx.add_window_view(dr_shell::Workspace::new);
    cx.update(|w, _| w.activate_window());
    cx.simulate_resize(size(px(W), px(H)));
    wait_for(cx, |cx| shell.read_with(cx, |w, _| !w.book.is_empty()));
    let target = NavTarget::Material(item.parse().unwrap());
    shell.update(cx, |w, cx| w.open(target.clone(), Open::KEEP, cx));
    wait_for(cx, |cx| {
        shell.read_with(cx, |w, _| w.module_page(&target).is_some())
    });
    let page = shell
        .read_with(cx, |w, _| w.module_page(&target).unwrap().clone())
        .downcast::<MediaPage>()
        .unwrap();
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));
    (shell, page, cx)
}

fn full(shell: &Entity<dr_shell::Workspace>, cx: &VisualTestContext) -> Option<Entity<Full>> {
    shell
        .read_with(cx, |w, _| w.dialog.clone())?
        .downcast::<Full>()
        .ok()
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, x: f32, y: f32) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: point(px(x), px(y)),
                ..Default::default()
            }),
            cx,
        );
    });
    draw(cx);
}

fn tap(cx: &mut VisualTestContext, x: f32, y: f32) {
    touch(cx, TouchPhase::Started, x, y);
    touch(cx, TouchPhase::Ended, x, y);
}

/// A finger from `from` by `by`, at rest when it lifts.
fn drag(cx: &mut VisualTestContext, from: (f32, f32), by: (f32, f32)) {
    touch(cx, TouchPhase::Started, from.0, from.1);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        touch(cx, TouchPhase::Moved, from.0 + by.0 * t, from.1 + by.1 * t);
    }
    std::thread::sleep(Duration::from_millis(80));
    touch(cx, TouchPhase::Ended, from.0 + by.0, from.1 + by.1);
}

/// Long enough that the next tap is not the second of two.
fn alone(cx: &mut VisualTestContext) {
    std::thread::sleep(Duration::from_millis(420));
    cx.executor().advance_clock(Duration::from_millis(320));
    draw(cx);
}

fn at(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

fn tap_on(cx: &mut VisualTestContext, selector: &'static str) {
    let to = at(cx, selector).center();
    tap(cx, to.x.into(), to.y.into());
}

/// Two fingers whose middle goes from `from` to `to`, what is between them
/// getting `times` as large.
fn pinch(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, times: f32) {
    let mut send = |phase, position, delta| {
        cx.simulate_event(PinchEvent {
            position,
            delta,
            phase,
            ..Default::default()
        });
        draw(cx);
    };
    send(TouchPhase::Started, from, 0.0);
    for i in 1..=8 {
        let at = from + (to - from) * (i as f32 / 8.0);
        send(TouchPhase::Moved, at, times.powf(1.0 / 8.0) - 1.0);
    }
    send(TouchPhase::Ended, to, 0.0);
}

/// Where `at` is in `sheet`, as shares of its width and height.
fn part_of(sheet: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    (
        (at.x - sheet.left()) / sheet.size.width,
        (at.y - sheet.top()) / sheet.size.height,
    )
}

/// Taps the picture on its page, and gives what then lies over the window.
fn opened(
    shell: &Entity<dr_shell::Workspace>,
    page: &Entity<MediaPage>,
    cx: &mut VisualTestContext,
) -> Entity<Full> {
    let (stage, frame) = page.read_with(cx, |p, _| (p.stage_origin().unwrap(), p.frame().unwrap()));
    let (x, y) = frame.centre();
    tap(cx, stage.0 + x, stage.1 + y);
    full(shell, cx).expect("it lies over the window")
}

#[gpui::test]
fn a_tap_on_a_picture_lays_it_over_the_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let png = dr_testkit::media::png(1600, 1000);
    let (shell, page, cx) = page(cx, &dir, "海岸图", png);
    let view = opened(&shell, &page, cx);
    let whole = Bounds::new(point(px(0.0), px(0.0)), size(px(W), px(H)));
    assert_eq!(at(cx, "material-full"), whole);
    let fitted = at(cx, "full-sheet-0");
    assert_eq!(fitted.size.width, px(W), "as wide as the window");
    assert!(cx.debug_bounds("full-page-on").is_none());

    // One tap puts the head away, and another brings it back; the picture
    // stays where it is.
    alone(cx);
    for shown in [false, true] {
        tap(cx, 200.0, 420.0);
        alone(cx);
        assert_eq!(view.read_with(cx, |f, _| f.has_bars()), shown);
        assert_eq!(at(cx, "full-sheet-0"), fitted);
        assert_eq!(cx.debug_bounds("material-full-back").is_some(), shown);
    }

    tap_on(cx, "material-full-back");
    assert!(full(&shell, cx).is_none());
}

#[gpui::test]
fn two_taps_enlarge_a_picture_and_a_finger_moves_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let png = dr_testkit::media::png(2000, 2000);
    let (shell, page, cx) = page(cx, &dir, "海岸图", png);
    let view = opened(&shell, &page, cx);
    alone(cx);
    let fitted = at(cx, "full-sheet-0");
    let (x, y) = (260.0, f32::from(fitted.center().y) + 40.0);
    let under = |b: Bounds<Pixels>| {
        (
            (px(x) - b.left()) / b.size.width,
            (px(y) - b.top()) / b.size.height,
        )
    };
    let spot = under(fitted);
    tap(cx, x, y);
    tap(cx, x, y);
    // One of its pixels on one of the screen's.
    let scale = cx.update(|window, _| window.scale_factor());
    let large = at(cx, "full-sheet-0");
    assert_eq!(large.size.width, px(2000.0 / scale));
    let now = under(large);
    assert!((spot.0 - now.0).abs() < 1e-3 && (spot.1 - now.1).abs() < 1e-3);
    alone(cx);
    assert!(
        view.read_with(cx, |f, _| f.has_bars()),
        "two taps are not one"
    );

    // Both ways at once, and to the right without lifting the page.
    drag(cx, (120.0, 400.0), (60.0, 35.0));
    let moved = at(cx, "full-sheet-0");
    assert_eq!(moved.origin, large.origin + point(px(60.0), px(35.0)));
    assert_eq!(at(cx, "material-full").left(), px(0.0));
    // Its side comes no further in than the window's.
    for _ in 0..5 {
        drag(cx, (120.0, 400.0), (270.0, 0.0));
    }
    assert_eq!(at(cx, "full-sheet-0").left(), px(0.0));
    assert!(full(&shell, cx).is_some());

    // A finger that does not move has tapped.
    tap(cx, 200.0, 400.0);
    alone(cx);
    assert!(!view.read_with(cx, |f, _| f.has_bars()));
    tap(cx, 200.0, 400.0);
    tap(cx, 200.0, 400.0);
    assert_eq!(view.read_with(cx, |f, _| f.zoom()), 1.0);
    assert_eq!(at(cx, "full-sheet-0"), fitted);
}

#[gpui::test]
fn only_the_left_edge_takes_it_away(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let png = dr_testkit::media::png(3000, 3000);
    let (shell, page, cx) = page(cx, &dir, "海岸图", png);
    opened(&shell, &page, cx);
    drag(cx, (120.0, 400.0), (200.0, 0.0));
    assert_eq!(at(cx, "material-full").left(), px(0.0));
    // However large it is.
    alone(cx);
    tap(cx, 200.0, 420.0);
    tap(cx, 200.0, 420.0);
    touch(cx, TouchPhase::Started, 12.0, 420.0);
    touch(cx, TouchPhase::Moved, 60.0, 420.0);
    touch(cx, TouchPhase::Moved, 132.0, 420.0);
    assert_eq!(at(cx, "material-full").left(), px(120.0));
    touch(cx, TouchPhase::Ended, 132.0, 420.0);
    draw(cx);
    assert!(full(&shell, cx).is_none());
}

#[gpui::test]
fn a_pdf_scrolls_page_by_page_and_leaves_its_page_where_it_was_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dr_testkit::media::sample_pdf();
    let (shell, page, cx) = page(cx, &dir, "潮汐笔记", pdf);
    page.update(cx, |p, cx| p.turn_to(2, cx));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));
    let view = opened(&shell, &page, cx);
    let read = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, cx| view.read(cx).read(window, cx)) + 1
    };
    assert_eq!(read(cx), 2, "at the page shown");
    alone(cx);
    let second = at(cx, "full-sheet-1");
    drag(cx, (200.0, 600.0), (0.0, -90.0));
    let (moved, third) = (at(cx, "full-sheet-1"), at(cx, "full-sheet-2"));
    assert_eq!(moved.top(), second.top() - px(90.0));
    assert!(third.top() > moved.bottom(), "one under another");

    for (button, reads) in [
        ("full-page-back", 1),
        ("full-page-on", 2),
        ("full-page-on", 3),
    ] {
        alone(cx);
        while read(cx) != reads {
            let before = read(cx);
            tap_on(cx, button);
            assert_ne!(read(cx), before, "{button} turns");
            alone(cx);
        }
    }
    assert!(
        view.read_with(cx, |f, _| f.has_bars()),
        "a tap on the pill is not one on the page"
    );
    tap_on(cx, "material-full-back");
    assert!(full(&shell, cx).is_none());
    assert_eq!(page.read_with(cx, |p, _| p.page()), Some(3));
}

/// Two fingers make the picture larger where they are and take it along;
/// back to fitted and no smaller.
#[gpui::test]
fn two_fingers_enlarge_what_is_between_them(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let png = dr_testkit::media::png(2000, 2000);
    let (shell, page, cx) = page(cx, &dir, "海岸图", png);
    let view = opened(&shell, &page, cx);
    alone(cx);
    let fitted = at(cx, "full-sheet-0");
    // Lower than the window it stands in the middle; from there on it is
    // larger than the window both ways and nothing holds it back.
    pinch(cx, fitted.center(), fitted.center(), 3.0);
    let large = at(cx, "full-sheet-0");
    assert!((large.size.width / fitted.size.width - 3.0).abs() < 0.01);
    let from = point(px(230.0), px(380.0));
    let to = from + point(px(-25.0), px(20.0));
    let spot = part_of(large, from);
    pinch(cx, from, to, 1.5);
    let larger = at(cx, "full-sheet-0");
    assert!((larger.size.width / large.size.width - 1.5).abs() < 0.01);
    let now = part_of(larger, to);
    assert!((spot.0 - now.0).abs() < 1e-3 && (spot.1 - now.1).abs() < 1e-3);
    alone(cx);
    assert!(
        view.read_with(cx, |f, _| f.has_bars()),
        "nothing was tapped"
    );

    pinch(cx, to, to, 0.05);
    assert_eq!(view.read_with(cx, |f, _| f.zoom()), 1.0);
    assert_eq!(at(cx, "full-sheet-0"), fitted);
    assert!(full(&shell, cx).is_some());
}

/// The same on the page itself, where the shell's paper is under it.
#[gpui::test]
fn two_fingers_enlarge_a_picture_on_its_page(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let png = dr_testkit::media::png(1200, 1200);
    let (shell, page, cx) = page(cx, &dir, "海岸图", png);
    let shown = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, _| {
            let (stage, frame) = (p.stage_origin().unwrap(), p.frame().unwrap());
            Bounds::new(
                point(px(stage.0 + frame.x), px(stage.1 + frame.y)),
                size(px(frame.w), px(frame.h)),
            )
        })
    };
    let fitted = shown(cx);
    let spot = fitted.center() + point(px(30.0), px(20.0));
    let part = part_of(fitted, spot);
    pinch(cx, spot, spot, 2.0);
    let large = shown(cx);
    assert!((large.size.width / fitted.size.width - 2.0).abs() < 0.01);
    let now = part_of(large, spot);
    assert!((part.0 - now.0).abs() < 5e-3 && (part.1 - now.1).abs() < 5e-3);
    assert!(full(&shell, cx).is_none(), "it was not tapped");
}

/// A comment about a part of the picture is written in a card of the page's
/// own: it stands on the row over the keyboard, whose buttons answer over
/// the card's veil.
#[gpui::test]
fn a_comment_on_the_picture_has_the_row_over_the_keyboard(cx: &mut TestAppContext) {
    use dr_shell::workspace::phone::StandInKeyboard;
    let dir = tempfile::tempdir().unwrap();
    let picture = dr_testkit::media::png(640, 400);
    let (_shell, page, cx) = page(cx, &dir, "海岸图", picture);
    page.update(cx, |p, cx| p.set_drawing(true, cx));
    draw(cx);
    let (from, to) = page.read_with(cx, |p, _| {
        let (frame, origin) = (p.frame().unwrap(), p.stage_origin().unwrap());
        let at = |t: f32| {
            (
                origin.0 + frame.x + frame.w * t,
                origin.1 + frame.y + frame.h * t,
            )
        };
        (at(0.2), at(0.7))
    });
    drag(cx, from, (to.0 - from.0, to.1 - from.1));
    cx.update(|window, cx| {
        cx.set_global(StandInKeyboard(336.0));
        window.refresh();
    });
    let card = at(cx, "material-comment-card");
    let row = at(cx, "phone-keys");
    assert_eq!(row.bottom(), px(H - 336.0 - 8.0));
    assert!(card.bottom() < row.top(), "{card:?} {row:?}");

    cx.simulate_input("潮位");
    let words = |cx: &mut VisualTestContext| {
        let composer = page.read_with(cx, |p, _| p.composer().unwrap().clone());
        composer.read_with(cx, |c, cx| c.editor().read(cx).text(cx).to_string())
    };
    assert_eq!(words(cx), "潮位");
    alone(cx);
    let grey = |cx: &mut VisualTestContext, arrow| cx.debug_bounds(arrow).is_some();
    assert!(!grey(cx, "phone-keys-undo-off") && grey(cx, "phone-keys-redo-off"));
    tap_on(cx, "phone-keys-undo");
    assert_eq!(words(cx), "");
    assert!(grey(cx, "phone-keys-undo-off") && !grey(cx, "phone-keys-redo-off"));
    alone(cx);
    tap_on(cx, "phone-keys-redo");
    assert_eq!(words(cx), "潮位");
}
