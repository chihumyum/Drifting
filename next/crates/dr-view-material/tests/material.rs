//! The image and PDF material page on GPUI's test platform, on a real
//! workspace with synthetic pictures (dr-testkit's media): fitting, zoom at
//! the pointer (⌘ + wheel, a pinch, the toolbar), pan by dragging, a double
//! click back to fitted; a PDF's pages turned and rendered again at the size
//! they are shown; a rectangle drawn and written as a region comment; the
//! column's order and choosing a comment on another page.

use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::book::Book;
use dr_shell::pages::PageViewHost;
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_store::Library;
use dr_ui::Appearance;
use dr_view_material::{MediaKind, MediaPage};
use dr_view_review::Anchor;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent,
    PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchEvent,
    TouchId, TouchPhase, VisualTestContext, WeakEntity, point, px, size,
};
use serde_json::{Value, json};

struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
}

fn out(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path(), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = out(&ws, "project.create", json!({"name": "素材"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Env {
        _dir: dir,
        ws,
        book,
    }
}

/// A material of `kind` whose source is `bytes`: the file in the asset
/// library, shown as an item of an entry's media module (the page these
/// tests drive).
fn material(e: &Env, _kind: &str, title: &str, bytes: Vec<u8>, _size: (u32, u32)) -> String {
    let asset = dr_view_material::import::import_bytes(&e.ws, &e.book, None, bytes, title)
        .unwrap()
        .material;
    out(
        &e.ws,
        "entry_template.put",
        json!({"book": e.book, "template": {"id": "test-media-template", "name": "媒体",
            "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]}}),
    );
    let entry = out(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "test-media-template", "title": title}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let item = dr_model::id::new_uuid_v7();
    out(
        &e.ws,
        "module.put_media",
        json!({"book": e.book, "entry": entry, "module": "mod-media",
            "item": {"id": item, "asset": asset, "caption": ""}}),
    );
    item
}

fn region_comment(e: &Env, on: &str, page: Option<u32>, y: f64, body: &str) -> String {
    let mut region = json!({"x": 0.1, "y": y, "w": 0.3, "h": 0.1});
    if let Some(page) = page {
        region["page"] = json!(page);
    }
    let snapshot = Book::load(&e.ws, &e.book).unwrap();
    let item = snapshot.material_info(on).unwrap();
    out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "entry", "id": item.entry.as_ref().unwrap()},
            "module": item.module.as_ref().unwrap(),
            "part": {"kind": "media", "asset": item.asset.as_ref().unwrap(), "region": region},
            "body": body,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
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

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// Draws (and lets time pass) until `done`.
fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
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

/// The page of material `id` in a 1000 × 760 window, its picture shown.
fn open(cx: &mut TestAppContext, e: &Env, id: &str) -> (Entity<MediaPage>, VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            let mut file = SettingsFile::in_memory();
            file.set(
                dr_shell::settings::registry::UI_LOCALE,
                "zh-CN".into(),
                None,
            )
            .ok();
            dr_shell::init(info(), Services::default(), file, cx);
        }
    });
    // The column's cards are the Review tab's, writing to this library.
    let lib = e.ws.clone();
    cx.update(|cx| dr_view_review::init(Some(lib), cx));
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let kind = book
        .material_info(id)
        .and_then(|m| MediaKind::parse(&m.kind))
        .unwrap();
    let host = PageViewHost {
        workspace: WeakEntity::new_invalid(),
        library: e.ws.clone(),
        book_id: e.book.clone(),
        book,
    };
    let id = id.to_owned();
    let window = cx.add_window(move |window, cx| MediaPage::new(id, kind, host, window, cx));
    let page = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1000.), px(760.)));
    wait_for(&mut vcx, |cx| page.read_with(cx, |p, _| p.ready()));
    (page, vcx)
}

/// The window point at fractions `(u, v)` of the picture.
fn at(
    page: &Entity<MediaPage>,
    cx: &mut VisualTestContext,
    (u, v): (f32, f32),
) -> Point<gpui::Pixels> {
    let stage = cx.update(|_, cx| {
        let p = page.read(cx);
        let f = p.frame().unwrap();
        (f.x + u * f.w, f.y + v * f.h)
    });
    // The stage's origin: the frame is in stage coordinates; the stage
    // starts under the head, at the window's left edge.
    let origin = page.read_with(cx, |p, _| p.stage_origin().unwrap());
    point(px(origin.0 + stage.0), px(origin.1 + stage.1))
}

#[gpui::test]
fn an_image_fits_zooms_at_the_pointer_and_pans(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "image",
        "海岸图",
        dr_testkit::media::png(640, 400),
        (640, 400),
    );
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    // Fitted: never larger than its pixels, centred.
    let f = page.read_with(cx, |p, _| p.frame().unwrap());
    assert_eq!((f.w, f.h), (640.0, 400.0));
    assert_eq!(page.read_with(cx, |p, _| p.page_count()), 1);
    assert_eq!(
        page.read_with(cx, |p, _| p.page()),
        None,
        "an image has no pages"
    );

    // ⌘ + wheel zooms in about the pointer: the point under it stays.
    let pointer = at(&page, cx, (0.25, 0.25));
    cx.simulate_event(ScrollEvent {
        position: pointer,
        delta: ScrollDelta::Pixels(point(px(0.0), px(200.0))),
        modifiers: Modifiers::command(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::default(),
    });
    draw(cx);
    let v = page.read_with(cx, |p, _| p.viewport());
    assert!((v.scale - (200.0f32 * 0.002).exp()).abs() < 1e-3, "{v:?}");
    assert_eq!(at(&page, cx, (0.25, 0.25)), pointer);

    // A pinch zooms too.
    cx.simulate_event(PinchEvent {
        position: pointer,
        delta: 0.5,
        modifiers: Modifiers::none(),
        phase: TouchPhase::Moved,
    });
    draw(cx);
    let pinched = page.read_with(cx, |p, _| p.viewport());
    assert!((pinched.scale - v.scale * 1.5).abs() < 1e-3);

    // Dragging the zoomed picture moves it by the drag.
    let from = at(&page, cx, (0.5, 0.5));
    let before = page.read_with(cx, |p, _| p.viewport());
    cx.simulate_event(MouseDownEvent {
        position: from,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    draw(cx);
    let to = point(from.x + px(-60.0), from.y + px(25.0));
    cx.simulate_event(MouseMoveEvent {
        position: to,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    cx.simulate_event(MouseUpEvent {
        position: to,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    draw(cx);
    let after = page.read_with(cx, |p, _| p.viewport());
    assert_eq!(
        (after.pan_x - before.pan_x, after.pan_y - before.pan_y),
        (-60.0, 25.0)
    );

    // The toolbar's − and +, and a double click back to fitted.
    page.update(cx, |p, cx| {
        p.zoom_by(dr_view_material::viewport::STEP, None, cx)
    });
    assert!(page.read_with(cx, |p, _| p.viewport().scale) > after.scale);
    let middle = at(&page, cx, (0.5, 0.5));
    cx.simulate_event(MouseDownEvent {
        position: middle,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: middle,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    draw(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.viewport()),
        dr_view_material::viewport::Viewport::FIT
    );
    // Plain wheel does nothing at the fitted size.
    cx.simulate_event(ScrollEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(30.0), px(30.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::default(),
    });
    draw(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.viewport()),
        dr_view_material::viewport::Viewport::FIT
    );
}

#[gpui::test]
fn a_pdf_turns_pages_and_renders_at_the_size_shown(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "pdf",
        "潮汐笔记",
        dr_testkit::media::sample_pdf(),
        (0, 0),
    );
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    assert_eq!(
        page.read_with(cx, |p, _| (p.page_count(), p.page())),
        (3, Some(1))
    );
    // The page fills the stage's height less the pager's room, and the
    // rendering has the pixels it is shown at.
    let (f, rendered) = page.read_with(cx, |p, _| (p.frame().unwrap(), p.rendered_size().unwrap()));
    let scale = cx.update(|window, _| window.scale_factor());
    assert!(
        (rendered.0 as f32 - f.w * scale).abs() <= 2.0,
        "{rendered:?} {f:?}"
    );
    // → turns the page.
    cx.update(|window, cx| {
        let focus = gpui::Focusable::focus_handle(page.read(cx), cx);
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes("right");
    wait_for(cx, |cx| {
        page.read_with(cx, |p, _| p.page() == Some(2) && p.ready())
    });
    page.update(cx, |p, cx| p.turn_to(9, cx));
    assert_eq!(
        page.read_with(cx, |p, _| p.page()),
        Some(3),
        "held to the last page"
    );
    cx.simulate_keystrokes("left");
    draw(cx);
    assert_eq!(page.read_with(cx, |p, _| p.page()), Some(2));
    // Zoomed in, the page is rendered again, larger, once the zoom rests.
    let before = page.read_with(cx, |p, _| p.rendered_size().unwrap());
    page.update(cx, |p, cx| p.zoom_by(2.0, None, cx));
    wait_for(cx, |cx| {
        page.read_with(cx, |p, _| {
            p.rendered_size().is_some_and(|s| s.0 > before.0 * 3 / 2)
        })
    });
}

#[gpui::test]
fn a_rectangle_drawn_on_a_page_becomes_a_region_comment(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "pdf",
        "潮汐笔记",
        dr_testkit::media::sample_pdf(),
        (0, 0),
    );
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    page.update(cx, |p, cx| p.turn_to(2, cx));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));
    // Not drawing: a drag on the fitted picture marks nothing.
    let drag = |cx: &mut VisualTestContext, a: Point<gpui::Pixels>, b: Point<gpui::Pixels>| {
        cx.simulate_event(MouseDownEvent {
            position: a,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        draw(cx);
        cx.simulate_event(MouseMoveEvent {
            position: b,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::none(),
        });
        draw(cx);
        cx.simulate_event(MouseUpEvent {
            position: b,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
        draw(cx);
    };
    let (a, b) = (at(&page, cx, (0.1, 0.2)), at(&page, cx, (0.4, 0.5)));
    drag(cx, a, b);
    assert!(page.read_with(cx, |p, _| p.composer().is_none()));
    // Drawing: a drag too small is no region.
    page.update(cx, |p, cx| p.set_drawing(true, cx));
    draw(cx);
    // The column comes up beside the stage while drawing: the picture moved.
    draw(cx);
    let (a, b) = (at(&page, cx, (0.1, 0.2)), at(&page, cx, (0.4, 0.5)));
    let tiny = at(&page, cx, (0.102, 0.204));
    drag(cx, a, tiny);
    assert!(page.read_with(cx, |p, _| p.composer().is_none()));
    // A real one: the composer comes up for that rectangle on page 2.
    drag(cx, a, b);
    let composer = page
        .read_with(cx, |p, _| p.composer().cloned())
        .expect("composer");
    let anchor = composer.read_with(cx, |c, _| c.anchor());
    let Anchor::Region(region) = anchor else {
        panic!("{anchor:?}")
    };
    assert_eq!(region.page, Some(2));
    assert!(
        (region.x - 0.1).abs() < 0.01 && (region.y - 0.2).abs() < 0.01,
        "{region:?}"
    );
    assert!(
        (region.w - 0.3).abs() < 0.01 && (region.h - 0.3).abs() < 0.01,
        "{region:?}"
    );
    composer.update(cx, |c, cx| {
        c.set_text("这一段潮位要核对", cx);
        c.save(cx);
    });
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.comments().len() == 1));
    let listed = out(&e.ws, "comment.list", json!({"book": e.book}));
    let stored = &listed.as_array().unwrap()[0];
    assert_eq!(stored["body"]["text"], "这一段潮位要核对");
    assert_eq!(stored["part"]["region"]["page"], 2);
    assert!(page.read_with(cx, |p, _| p.composer().is_none() && !p.drawing()));
    let new = stored["id"].as_str().unwrap().to_owned();
    assert_eq!(
        page.read_with(cx, |p, _| p.selected().map(str::to_owned)),
        Some(new)
    );
}

/// The composer a drawn rectangle brings up takes the keyboard, and a click
/// into its text box keeps it there: the stage under it must not take the
/// press back (sc-scenarios-v5, 2026-11-16: neither reached the text box).
#[gpui::test]
fn the_region_composer_takes_the_keyboard(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "image",
        "海岸图",
        dr_testkit::media::png(640, 400),
        (640, 400),
    );
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    page.update(cx, |p, cx| p.set_drawing(true, cx));
    draw(cx);
    draw(cx);
    let (a, b) = (at(&page, cx, (0.2, 0.2)), at(&page, cx, (0.45, 0.5)));
    cx.simulate_event(MouseDownEvent {
        position: a,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    draw(cx);
    cx.simulate_event(MouseMoveEvent {
        position: b,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    draw(cx);
    cx.simulate_event(MouseUpEvent {
        position: b,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    draw(cx);
    draw(cx);
    let composer = page
        .read_with(cx, |p, _| p.composer().cloned())
        .expect("composer");
    // Straight after the drag, typing goes into the composer.
    cx.simulate_input("潮位");
    draw(cx);
    // A click into its text box: still the composer's, not the stage's.
    let field = cx
        .debug_bounds("comment-composer-field")
        .expect("the text box");
    cx.simulate_click(field.center(), Modifiers::none());
    draw(cx);
    assert!(
        page.read_with(cx, |p, _| p.composer().is_some()),
        "the click did not reach the stage"
    );
    cx.simulate_input("要核对");
    draw(cx);
    composer.update(cx, |c, cx| c.save(cx));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.comments().len() == 1));
    let listed = out(&e.ws, "comment.list", json!({"book": e.book}));
    assert_eq!(listed.as_array().unwrap()[0]["body"]["text"], "潮位要核对");
}

#[gpui::test]
fn the_column_reads_in_page_order_and_a_choice_turns_to_its_page(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "pdf",
        "潮汐笔记",
        dr_testkit::media::sample_pdf(),
        (0, 0),
    );
    let late = region_comment(&e, &id, Some(3), 0.1, "三页的礁石");
    let early = region_comment(&e, &id, Some(1), 0.6, "一页的海岸");
    let snapshot = Book::load(&e.ws, &e.book).unwrap();
    let item = snapshot.material_info(&id).unwrap();
    out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "entry", "id": item.entry.as_ref().unwrap()},
            "module": item.module.as_ref().unwrap(),
            "part": {"kind": "media", "asset": item.asset.as_ref().unwrap()},
            "body": "整份"
        }),
    );
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.comments().len() == 3));
    let bodies: Vec<String> = page.read_with(cx, |p, _| {
        p.comments()
            .iter()
            .map(|l| l.item.body.text.clone())
            .collect()
    });
    assert_eq!(bodies, ["一页的海岸", "三页的礁石", "整份"]);
    // Choosing the one on page 3 turns to it.
    page.update(cx, |p, cx| p.select(&late, cx));
    assert_eq!(page.read_with(cx, |p, _| p.page()), Some(3));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));
    // Its rectangle is under the pointer there: pointing lights it, a click
    // on it chooses it.
    page.update(cx, |p, cx| p.select(&early, cx));
    wait_for(cx, |cx| {
        page.read_with(cx, |p, _| p.ready() && p.page() == Some(1))
    });
    let on = at(&page, cx, (0.2, 0.65));
    cx.simulate_mouse_move(on, None, Modifiers::none());
    draw(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.pointed().map(str::to_owned)),
        Some(early.clone())
    );
    page.update(cx, |p, cx| p.select(&late, cx));
    page.update(cx, |p, cx| p.turn_to(1, cx));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));
    let on = at(&page, cx, (0.2, 0.65));
    cx.simulate_click(on, Modifiers::none());
    draw(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.selected().map(str::to_owned)),
        Some(early.clone())
    );
    // Its card in the column is chosen with it (2026-12-17: the column's
    // cards are the Review tab's).
    let review = page.read_with(cx, |p, _| p.review().cloned()).unwrap();
    assert_eq!(
        review.read_with(cx, |v, _| v.chosen().map(str::to_owned)),
        Some(early)
    );
}

/// A comment chosen in the Review tab opens its file: at the comment's page,
/// with its rectangle chosen (RMS-038: the first page was shown). The jump is
/// told before the page is there to hear it, or while it is open.
#[gpui::test]
fn a_file_opened_for_a_comment_opens_at_its_page(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "pdf",
        "潮汐笔记",
        dr_testkit::media::sample_pdf(),
        (0, 0),
    );
    let late = region_comment(&e, &id, Some(3), 0.1, "三页的礁石");
    let second = region_comment(&e, &id, Some(2), 0.1, "二页的潮位");
    cx.update(|cx| dr_view_review::ReviewFocus::jump(&second, cx));
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    let at = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, _| (p.page(), p.selected().map(str::to_owned)))
    };
    wait_for(cx, |cx| at(cx) == (Some(2), Some(second.clone())));
    cx.update(|_, cx| dr_view_review::ReviewFocus::jump(&late, cx));
    wait_for(cx, |cx| at(cx) == (Some(3), Some(late.clone())));
    // Turned by hand, it stays where it is turned to.
    page.update(cx, |p, cx| p.turn_to(1, cx));
    draw(cx);
    assert_eq!(at(cx).0, Some(1));
}

#[gpui::test]
fn a_material_without_its_file_says_so(cx: &mut TestAppContext) {
    let e = env();
    let id = material(&e, "image", "缺图", dr_testkit::media::png(8, 8), (8, 8));
    // The bytes go; the material stays.
    let asset = Book::load(&e.ws, &e.book)
        .unwrap()
        .material_info(&id)
        .unwrap()
        .asset
        .clone()
        .unwrap();
    e.ws.library().remove_asset(&asset).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(info(), Services::default(), SettingsFile::in_memory(), cx);
        }
    });
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let host = PageViewHost {
        workspace: WeakEntity::new_invalid(),
        library: e.ws.clone(),
        book_id: e.book.clone(),
        book,
    };
    let window =
        cx.add_window(move |window, cx| MediaPage::new(id, MediaKind::Image, host, window, cx));
    let page = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    wait_for(&mut vcx, |cx| {
        page.read_with(cx, |p, _| p.trouble().is_some())
    });
    assert!(!page.read_with(&vcx, |p, _| p.ready()));
}

#[gpui::test]
fn rich_region_comment_renders_full_blocks_and_opens_linked_entry(cx: &mut TestAppContext) {
    use dr_model::v3::{RichBlock, RichBlockStyle, RichListKind, RichMarks, RichRun, RichText};
    use dr_shell::nav::{Open, Target as NavTarget};

    let e = env();
    out(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "test-char-template",
                "name": "人物",
                "modules": [{"id": "mod-prose", "kind": "prose", "name": "正文"}]
            }
        }),
    );
    let target_entry = out(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "test-char-template", "title": "林间客"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let media = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(640, 400),
        "海岸图",
    )
    .unwrap()
    .material;

    let rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![
                    RichRun {
                        text: "林间客".into(),
                        marks: RichMarks {
                            entity: Some(target_entry.clone()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " 在此处标注".into(),
                        marks: RichMarks::default(),
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "潮位细节".into(),
                        marks: RichMarks {
                            bold: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "需要对照原图".into(),
                        marks: RichMarks::default(),
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Bullet),
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "核对时间线".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };

    let rich_id = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "asset", "id": media},
            "part": {"kind": "region", "region": {"x": 0.1, "y": 0.1, "w": 0.3, "h": 0.2}},
            "body": rich,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let plain_id = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "asset", "id": media},
            "part": {"kind": "region", "region": {"x": 0.1, "y": 0.6, "w": 0.3, "h": 0.2}},
            "body": "单行对照",
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(
            dr_shell::settings::registry::UI_LOCALE,
            "zh-CN".into(),
            None,
        )
        .ok();
        dr_shell::init(
            info(),
            Services {
                library: Some(e.ws.clone()),
                ..Default::default()
            },
            file,
            cx,
        );
        dr_view_material::init(cx);
    });
    let (ws, cx) = cx.add_window_view(dr_shell::Workspace::new);
    cx.update(|w, _| w.activate_window());
    cx.simulate_resize(size(px(1200.), px(800.)));
    wait_for(cx, |cx| ws.read_with(cx, |w, _| !w.book.is_empty()));

    let material_target = NavTarget::Material(media.parse().unwrap());
    ws.update(cx, |w, cx| w.open(material_target.clone(), Open::KEEP, cx));
    wait_for(cx, |cx| {
        ws.read_with(cx, |w, _| w.module_page(&material_target).is_some())
    });
    let page = ws
        .read_with(cx, |w, _| w.module_page(&material_target).unwrap().clone())
        .downcast::<MediaPage>()
        .unwrap();
    wait_for(cx, |cx| {
        page.read_with(cx, |p, _| p.ready() && p.comments().len() == 2)
    });

    // The column's cards are the Review tab's (2026-12-17).
    let review = page.read_with(cx, |p, _| p.review_id().to_owned());
    let rich_sel: &'static str =
        Box::leak(format!("{review}-card-body-{rich_id}").into_boxed_str());
    let plain_sel: &'static str =
        Box::leak(format!("{review}-card-body-{plain_id}").into_boxed_str());
    wait_for(cx, |cx| {
        cx.debug_bounds(rich_sel).is_some() && cx.debug_bounds(plain_sel).is_some()
    });

    let loaded_rich = page
        .read_with(cx, |p, cx| {
            let snapshot = p.review()?.read(cx).v3_snapshot()?;
            snapshot.rich_body(&rich_id).cloned()
        })
        .expect("rich_body loaded");
    assert_eq!(loaded_rich.blocks.len(), 3);
    assert!(loaded_rich.blocks[1].style.quote);
    assert!(
        loaded_rich.blocks[1]
            .runs
            .iter()
            .any(|r| r.text == "潮位细节" && r.marks.bold)
    );
    assert_eq!(loaded_rich.blocks[2].style.list, Some(RichListKind::Bullet));

    let rich_bounds = cx.debug_bounds(rich_sel).unwrap();
    let plain_bounds = cx.debug_bounds(plain_sel).unwrap();
    assert!(
        rich_bounds.size.height > plain_bounds.size.height * 2.5,
        "rich comment body ({:?}) must render multi-paragraph blocks taller than single-line baseline ({:?})",
        rich_bounds.size,
        plain_bounds.size
    );

    cx.simulate_click(
        point(
            rich_bounds.left() + px(30.0),
            rich_bounds.bottom() - px(8.0),
        ),
        Modifiers::none(),
    );
    draw(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.selected().map(str::to_owned)),
        Some(rich_id.clone())
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.nav.current().cloned()),
        Some(material_target.clone())
    );

    cx.simulate_click(plain_bounds.center(), Modifiers::none());
    draw(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.selected().map(str::to_owned)),
        Some(plain_id.clone())
    );

    // The link that opens the body, inside the card's paper.
    cx.simulate_click(
        point(rich_bounds.left() + px(16.0), rich_bounds.top() + px(14.0)),
        Modifiers::none(),
    );
    draw(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.nav.current().cloned()),
        Some(NavTarget::Entry {
            id: target_entry.parse().unwrap(),
            module: None,
        })
    );
    assert_eq!(
        page.read_with(cx, |p, _| p.selected().map(str::to_owned)),
        Some(plain_id),
        "entity link click must stop propagation instead of selecting the material card"
    );
}

/// The whole shell on the library, material `id` open in a 1200 × 800
/// window.
fn shell<'a>(
    cx: &'a mut TestAppContext,
    e: &Env,
    id: &str,
) -> (
    Entity<dr_shell::Workspace>,
    Entity<MediaPage>,
    &'a mut VisualTestContext,
) {
    use dr_shell::nav::{Open, Target as NavTarget};

    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(
            dr_shell::settings::registry::UI_LOCALE,
            "zh-CN".into(),
            None,
        )
        .ok();
        dr_shell::init(
            info(),
            Services {
                library: Some(e.ws.clone()),
                ..Default::default()
            },
            file,
            cx,
        );
        dr_view_material::init(cx);
    });
    let (ws, cx) = cx.add_window_view(dr_shell::Workspace::new);
    cx.update(|w, _| w.activate_window());
    cx.simulate_resize(size(px(1200.), px(800.)));
    wait_for(cx, |cx| ws.read_with(cx, |w, _| !w.book.is_empty()));
    let target = NavTarget::Material(id.parse().unwrap());
    ws.update(cx, |w, cx| w.open(target.clone(), Open::KEEP, cx));
    wait_for(cx, |cx| {
        ws.read_with(cx, |w, _| w.module_page(&target).is_some())
    });
    let page = ws
        .read_with(cx, |w, _| w.module_page(&target).unwrap().clone())
        .downcast::<MediaPage>()
        .unwrap();
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));
    (ws, page, cx)
}

fn lightbox_of(
    ws: &Entity<dr_shell::Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<MediaPage>> {
    let dialog = ws.read_with(cx, |w, _| w.dialog.clone())?;
    dialog.downcast::<MediaPage>().ok()
}

/// 2026-12-17 (D.md 1.2): 全屏 in the toolbar lays the picture over the
/// whole window on the desk, at the page shown, and it turns and zooms as
/// the page does; Esc closes it, and so does a click that does not drag.
#[gpui::test]
fn fullscreen_lays_the_picture_over_the_window_and_esc_closes_it(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "pdf",
        "潮汐笔记",
        dr_testkit::media::sample_pdf(),
        (0, 0),
    );
    let (ws, page, cx) = shell(cx, &e, &id);
    page.update(cx, |p, cx| p.turn_to(2, cx));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.ready()));

    let toolbar = cx
        .debug_bounds("material-draw")
        .expect("the page's toolbar");
    let button = cx
        .debug_bounds("material-fullscreen")
        .expect("全屏 in the toolbar");
    cx.simulate_click(button.center(), Modifiers::none());
    draw(cx);
    let lightbox = lightbox_of(&ws, cx).expect("the lightbox is the window's dialog");
    assert!(lightbox.read_with(cx, |l, _| l.is_lightbox()));
    wait_for(cx, |cx| lightbox.read_with(cx, |l, _| l.ready()));
    let layer = cx
        .debug_bounds("material-lightbox")
        .expect("the layer is drawn");
    assert_eq!(layer.origin, point(px(0.), px(0.)));
    assert_eq!(layer.size, size(px(1200.), px(800.)), "the whole window");
    assert!(
        cx.debug_bounds("material-lightbox-close").is_some(),
        "its close button"
    );
    assert_eq!(
        cx.debug_bounds("material-draw"),
        Some(toolbar),
        "no toolbar in the lightbox: the one drawn is the page's, under it"
    );
    assert_eq!(
        lightbox.read_with(cx, |l, _| l.page()),
        Some(2),
        "at the page shown"
    );
    let (on_page, over_window) = (
        page.read_with(cx, |p, _| p.frame().unwrap().h),
        lightbox.read_with(cx, |l, _| l.frame().unwrap().h),
    );
    assert!(
        over_window > on_page,
        "larger over the window ({over_window}) than on the page ({on_page})"
    );
    // The page's own keys: → turns, ⌘= zooms.
    cx.simulate_keystrokes("right");
    assert_eq!(lightbox.read_with(cx, |l, _| l.page()), Some(3));
    cx.simulate_keystrokes("cmd-=");
    assert!(lightbox.read_with(cx, |l, _| l.viewport().zoomed()));
    assert_eq!(
        page.read_with(cx, |p, _| p.page()),
        Some(2),
        "the page under it stays where it was"
    );

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(lightbox_of(&ws, cx).is_none(), "Esc closes it");
    assert!(cx.debug_bounds("material-lightbox").is_none());

    // A click on the picture that does not drag closes it too.
    let button = cx.debug_bounds("material-fullscreen").unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    draw(cx);
    let lightbox = lightbox_of(&ws, cx).expect("open again");
    wait_for(cx, |cx| lightbox.read_with(cx, |l, _| l.ready()));
    let (origin, frame) =
        lightbox.read_with(cx, |l, _| (l.stage_origin().unwrap(), l.frame().unwrap()));
    let middle = point(
        px(origin.0 + frame.x + frame.w / 2.0),
        px(origin.1 + frame.y + frame.h / 2.0),
    );
    cx.simulate_click(middle, Modifiers::none());
    draw(cx);
    assert!(lightbox_of(&ws, cx).is_none(), "a click closes it");
}

/// 2026-12-17 (D.md 1.1): the column's cards are the Review tab's. A card's
/// source card resolves and deletes, a double click edits the comment where
/// it is; each writes to the library.
#[gpui::test]
fn a_card_in_the_column_resolves_deletes_and_edits_like_a_review_card(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "image",
        "海岸图",
        dr_testkit::media::png(640, 400),
        (640, 400),
    );
    let reef = region_comment(&e, &id, None, 0.1, "礁石");
    let coast = region_comment(&e, &id, None, 0.6, "海岸");
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.comments().len() == 2));
    let review = page.read_with(cx, |p, _| p.review_id().to_owned());
    let sel = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let comment = |id: &str| {
        out(&e.ws, "comment.list", json!({"book": e.book}))
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
    };
    let source_card = |cx: &mut VisualTestContext, of: &str| {
        // Off the column first: the card that was open closes.
        cx.simulate_mouse_move(point(px(40.), px(700.)), None, Modifiers::none());
        wait_for(cx, |cx| cx.debug_bounds("review-hover-card").is_none());
        let card = sel(format!("{review}-card-head-{of}"));
        wait_for(cx, |cx| cx.debug_bounds(card).is_some());
        let at = cx.debug_bounds(card).unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::none());
        wait_for(cx, |cx| cx.debug_bounds("review-hover-card").is_some());
    };

    let view = page.read_with(cx, |p, _| p.review().cloned()).unwrap();

    // 解决, from the keyboard: Tab onto the first card, ⇧F10 opens its
    // source card, ↓ to 解决, Enter.
    cx.update(|_, cx| cx.bind_keys(dr_ui::components::hover_card::key_bindings()));
    cx.update(|window, cx| window.focus(&gpui::Focusable::focus_handle(view.read(cx), cx), cx));
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        cx.update(|window, cx| view.read(cx).focused_card(window)),
        Some(reef.clone()),
        "Tab goes onto the first card in the column"
    );
    cx.simulate_keystrokes("shift-f10");
    draw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_some(),
        "its source card"
    );
    for _ in 0..8 {
        if view.read_with(cx, |v, cx| v.keyed_row(cx)).as_deref() == Some("status") {
            break;
        }
        cx.simulate_keystrokes("down");
        draw(cx);
    }
    assert_eq!(
        view.read_with(cx, |v, cx| v.keyed_row(cx)).as_deref(),
        Some("status")
    );
    cx.simulate_keystrokes("enter");
    wait_for(cx, |_| {
        comment(&reef).is_some_and(|c| c["status"] == "resolved")
    });

    // 删除, on the source card under the pointer.
    source_card(cx, &coast);
    let delete = cx
        .debug_bounds("review-hover-delete")
        .expect("删除 on the source card");
    cx.simulate_mouse_move(delete.center(), None, Modifiers::none());
    cx.simulate_click(delete.center(), Modifiers::none());
    wait_for(cx, |_| comment(&coast).is_none());
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.comments().len() == 1));

    // A click on its words edits it in place (the second picks a word).
    let body = sel(format!("{review}-card-body-{reef}"));
    wait_for(cx, |cx| cx.debug_bounds(body).is_some());
    let at = cx.debug_bounds(body).unwrap().center();
    cx.simulate_event(MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    cx.simulate_event(MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    draw(cx);
    let editor = view
        .read_with(cx, |v, _| v.sheet_editor())
        .expect("the comment is edited where it is");
    editor.update(cx, |a, cx| a.set_text("礁石在退潮时露出", cx));
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    wait_for(cx, |_| {
        comment(&reef).is_some_and(|c| c["body"]["text"] == "礁石在退潮时露出")
    });
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<gpui::Pixels>) {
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
    draw(cx);
}

/// On a phone the picture takes the window's width, its comments stand
/// under it, and a finger draws the rectangle a comment is written about.
#[gpui::test]
fn on_a_phone_the_comments_stand_under_the_picture(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "image",
        "海岸图",
        dr_testkit::media::png(640, 400),
        (640, 400),
    );
    let (page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    cx.update(|_, cx| dr_ui::touch::set_phone(true, cx));
    cx.simulate_resize(size(px(393.0), px(852.0)));
    draw(cx);
    draw(cx);
    let fitted = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, _| (p.frame().unwrap(), p.stage_origin().unwrap()))
    };
    let (frame, origin) = fitted(cx);
    assert_eq!(origin.0, 0.0);
    assert!(frame.w > 393.0 * 0.8, "fitted to the width: {}", frame.w);

    // Not drawing, a finger on the picture draws nothing.
    let (a, b) = (at(&page, cx, (0.2, 0.2)), at(&page, cx, (0.6, 0.7)));
    finger(cx, TouchPhase::Started, a);
    finger(cx, TouchPhase::Moved, b);
    finger(cx, TouchPhase::Cancelled, b);
    assert!(page.read_with(cx, |p, _| p.composer().is_none()));

    // Drawing takes no room from the picture.
    page.update(cx, |p, cx| p.set_drawing(true, cx));
    draw(cx);
    draw(cx);
    assert_eq!(fitted(cx).0, frame);
    // Taken back half way, no rectangle.
    finger(cx, TouchPhase::Started, a);
    finger(cx, TouchPhase::Moved, b);
    finger(cx, TouchPhase::Cancelled, b);
    assert!(page.read_with(cx, |p, _| p.composer().is_none()));
    finger(cx, TouchPhase::Started, a);
    finger(cx, TouchPhase::Moved, b);
    finger(cx, TouchPhase::Ended, b);
    draw(cx);
    let composer = page
        .read_with(cx, |p, _| p.composer().cloned())
        .expect("composer");
    let card = cx
        .debug_bounds("material-comment-card")
        .expect("at the window's foot");
    assert!(card.left() >= px(0.0) && card.right() <= px(393.0));
    cx.simulate_input("潮位");
    draw(cx);
    composer.update(cx, |c, cx| c.save(cx));
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.comments().len() == 1));
    draw(cx);
    draw(cx);

    // The comment under the picture, which still has the whole width.
    let (frame, origin) = fitted(cx);
    assert!(frame.w > 393.0 * 0.8, "{}", frame.w);
    let list = cx.debug_bounds("material-comments").expect("the comments");
    assert_eq!((list.left(), list.right()), (px(0.0), px(393.0)));
    assert!(list.top() >= px(origin.1 + frame.y + frame.h));
}

/// On a phone the title stands under the system's line like any page's, and
/// the picture's tools under the round × at the paper's corner (the author's
/// clock and the × lay over them, X-r4p-8).
#[gpui::test]
fn on_a_phone_the_title_stands_under_the_clock(cx: &mut TestAppContext) {
    let e = env();
    let id = material(
        &e,
        "image",
        "海岸图",
        dr_testkit::media::png(640, 400),
        (640, 400),
    );
    let (_page, mut cx) = open(cx, &e, &id);
    let cx = &mut cx;
    const CLOCK: f32 = 62.0;
    cx.update(|_, cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::touch::set_room(CLOCK, 90.0, 34.0, cx);
    });
    cx.simulate_resize(size(px(440.0), px(956.0)));
    draw(cx);
    draw(cx);
    let title = cx.debug_bounds("material-title").expect("the title");
    assert_eq!(
        title.top(),
        px(CLOCK + dr_shell::v3::page::PHONE_TOP),
        "where every page's begins"
    );
    let tools = cx.debug_bounds("material-tools").expect("the tools");
    let close = CLOCK + dr_shell::workspace::phone::CLOSE_FOOT;
    assert!(tools.top() >= px(close), "{} under {close}", tools.top());
}

/// SYN-021: what is about to be shown is looked at, and a picture whose file
/// was not the one recorded is shown again once the right one is back: in
/// the viewer and as the library's thumbnail.
#[gpui::test]
fn a_file_that_comes_back_is_shown_again(cx: &mut TestAppContext) {
    use dr_store::asset::Variant;
    let e = env();
    let id = material(&e, "image", "缺图", dr_testkit::media::png(8, 8), (8, 8));
    let asset = Book::load(&e.ws, &e.book)
        .unwrap()
        .material_info(&id)
        .unwrap()
        .asset
        .clone()
        .unwrap();
    let store = e.ws.library();
    let shown = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = shown.clone();
    store.set_asset_watch(Some(std::sync::Arc::new(move |asset| {
        seen.lock().unwrap().push(asset.to_owned());
    })));
    let services = Services {
        library: Some(e.ws.clone()),
        ..Default::default()
    };
    cx.update(|cx| dr_shell::init(info(), services, SettingsFile::in_memory(), cx));
    let (page, mut vcx) = open(cx, &e, &id);
    assert_eq!(*shown.lock().unwrap(), std::slice::from_ref(&asset));
    let thumbnail = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| dr_view_material::previews::thumbnail(&asset, MediaKind::Image, cx))
    };
    wait_for(&mut vcx, |cx| thumbnail(cx).is_some());
    assert_eq!(shown.lock().unwrap().len(), 2);

    let files: Vec<_> = [Variant::Source, Variant::Display, Variant::Thumbnail]
        .into_iter()
        .filter_map(|variant| store.asset(&asset, variant).unwrap())
        .map(|record| (std::fs::read(&record.path).unwrap(), record))
        .collect();
    for (_, record) in &files {
        store.set_asset_file_aside(record).unwrap();
    }
    wait_for(&mut vcx, |cx| {
        page.read_with(cx, |p, _| p.trouble().is_some()) && thumbnail(cx).is_none()
    });
    for (bytes, record) in &files {
        let file = e._dir.path().join("back.bin");
        std::fs::write(&file, bytes).unwrap();
        store
            .restore_asset_file(&asset, record.variant, &file)
            .unwrap();
    }
    wait_for(&mut vcx, |cx| {
        page.read_with(cx, |p, _| p.ready()) && thumbnail(cx).is_some()
    });
}
