//! An entry's page on a phone (docs/rust-rewrite/phone.md), under a finger:
//! what a tap, a pan and a held finger do to its text; the row over the
//! keyboard; a name's card; and that nothing of the page is wider than the
//! window. The real workspace, page and editors on GPUI's test platform,
//! with raw touches its own recognizer reads.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use dr_editor::{ChapterEditor, assist::Format};
use dr_shell::nav::{Open, Target};
use dr_shell::pages;
use dr_shell::settings::registry;
use dr_shell::workspace::phone::{StandInKeyboard, stand::Stand};
use dr_shell::workspace::{RightTab, Side};
use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace as Shell};
use dr_ui::text_menu::{self, Edit, Item, Menu, System};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    AppContext as _, Bounds, Entity, Focusable as _, Pixels, PlatformInput, Point, TestAppContext,
    TouchEvent, TouchId, TouchPhase, VisualTestContext, point, px, size,
};
use gpui_prose::ProseEditor;
use gpui_prose::text::BlockKind;
use serde_json::{Value, json};

const W: f32 = 393.0;
const H: f32 = 852.0;
const KEYBOARD: f32 = 336.0;
/// The body's first paragraph: 阿Q打了王胡 is one sentence of it.
const FIRST: &str = "天亮了。阿Q打了王胡，又看见小尼姑。没有人说话。";

fn call_as(actor: &Actor, ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(actor, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn id_of(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    chapter: String,
    person: String,
}

/// A book with a person and a chapter that names them (linked), and long
/// enough to scroll.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let lib = dr_store::Library::open(dir.path(), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = id_of(&call_as(
        &Actor::User,
        &ws,
        "project.create",
        json!({"name": "未庄"}),
    ));
    let person = id_of(&dr_testkit::seed::acceptance::novel_entry(
        &ws,
        &book,
        "tpl-character",
        "王胡",
        None,
    ));
    let root = dr_testkit::seed::acceptance::novel_root(&ws, &book, "tpl-manuscript");
    let chapter = id_of(&call_as(
        &Actor::User,
        &ws,
        "entry.create",
        json!({"book": book, "parent": root, "template": "tpl-chapter", "title": "续优胜记略"}),
    ));
    let mut paragraphs = vec![json!({"text": FIRST})];
    for _ in 0..40 {
        paragraphs.push(json!({"text": "雨还在下，灯一直亮着，谁也没有先走。"}));
    }
    // Written as the Markdown folder writes: the names come linked.
    call_as(
        &Actor::Mirror,
        &ws,
        "module.set_prose",
        json!({"book": book, "owner": chapter, "module": "mod-prose", "paragraphs": paragraphs}),
    );
    Env {
        _dir: dir,
        ws,
        book,
        chapter,
        person,
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// A phone's window with the chapter's paper in front.
fn open<'a>(cx: &'a mut TestAppContext, e: &Env) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(e.ws.clone()),
                book: Some(e.book.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_page::init(cx);
        dr_ui::touch::set_phone(true, cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(W), px(H)));
    until(cx, "the book", |cx| {
        view.read_with(cx, |ws, _| ws.book.v3().is_some())
    });
    show(&view, cx, &e.chapter);
    until(cx, "the body", |cx| {
        prose(&view, cx)
            .is_some_and(|p| p.read_with(cx, |p, _| !p.painted_group("links").is_empty()))
    });
    pump(cx);
    (view, cx)
}

fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn show(view: &Entity<Shell>, cx: &mut VisualTestContext, entry: &str) {
    let target = Target::from_key(&format!("entry:{entry}")).unwrap();
    cx.update(|_, cx| view.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx)));
    pump(cx);
}

/// The front page's body, as mounted.
fn page(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<ChapterEditor>> {
    view.read_with(cx, |ws, _| {
        let Target::Entry { id, .. } = ws.nav.current()?.clone() else {
            return None;
        };
        let module = Some("mod-prose".parse().unwrap());
        ws.editor_of(&Target::Entry { id, module }).cloned()
    })
}

fn prose(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<ProseEditor>> {
    let page = page(view, cx)?;
    Some(page.read_with(cx, |page, _| page.editor().clone()))
}

fn body(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ProseEditor> {
    prose(view, cx).expect("the body is mounted")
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

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
    touch(cx, TouchPhase::Ended, at);
}

/// The keyboard as the system has it: how much of the window's foot it
/// covers from now on, 0 once it is gone.
fn keyboard(cx: &mut VisualTestContext, height: f32) {
    keyboard_moves(cx, height);
    wait(cx);
}

fn keyboard_moves(cx: &mut VisualTestContext, height: f32) {
    cx.update(|window, cx| {
        cx.set_global(StandInKeyboard(height));
        window.refresh();
    });
    pump(cx);
}

/// Longer than two taps are one, and than the workspace waits for a
/// keyboard to come back.
fn wait(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    pump(cx);
}

fn seen(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
    pump(cx);
    cx.debug_bounds(selector)
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let at = seen(cx, selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center();
    tap(cx, at);
}

/// The middle of the body's character `offset`, as painted.
fn on_char(view: &Entity<Shell>, cx: &mut VisualTestContext, offset: usize) -> Point<Pixels> {
    pump(cx);
    let prose = body(view, cx);
    cx.update(|window, cx| {
        prose.update(cx, |p, cx| {
            gpui::EntityInputHandler::bounds_for_range(
                p,
                offset..offset + 1,
                Bounds::default(),
                window,
                cx,
            )
        })
    })
    .expect("the character is painted")
    .center()
}

/// Where the first paragraph's `word` starts.
fn at_word(word: &str) -> usize {
    FIRST[..FIRST.find(word).unwrap()].chars().count()
}

fn writing(view: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let prose = body(view, cx);
    cx.update(|window, cx| prose.focus_handle(cx).is_focused(window))
}

fn selected(view: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    body(view, cx).read_with(cx, |p, _| p.selected_text())
}

fn first_kind(view: &Entity<Shell>, cx: &mut VisualTestContext) -> BlockKind {
    body(view, cx).read_with(cx, |p, _| p.book().chapters[0].doc.line(0).block.kind())
}

/// The row over the keyboard, from the left.
const TOOLS: [&str; 5] = [
    "phone-keys-formats",
    "phone-keys-undo",
    "phone-keys-redo",
    "phone-keys-immerse",
    "phone-keys-hide",
];

#[gpui::test]
fn an_opened_page_is_read_until_its_text_is_tapped(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    assert!(!writing(&view, cx), "opening it brings no keyboard");
    assert!(seen(cx, "phone-foot").is_some());
    assert!(seen(cx, "phone-keys").is_none());

    let at = on_char(&view, cx, 2);
    tap(cx, at);
    assert!(writing(&view, cx));
    // The row takes the foot row's place, clear of the window's edges.
    let row = seen(cx, "phone-keys").expect("the row over the keyboard");
    assert!(seen(cx, "phone-foot").is_none());
    assert_eq!((row.left(), row.right()), (px(8.0), px(W - 8.0)));
    assert_eq!(row.size.height, px(48.0));
    assert!(row.bottom() < px(H));
    for tool in TOOLS {
        let button = seen(cx, tool).unwrap_or_else(|| panic!("{tool} is drawn"));
        assert!(button.size.height >= px(42.0) && button.size.width >= px(42.0));
        assert!(row.left() <= button.left() && button.right() <= row.right());
    }
    // What is for words, or for the whole entry, is not.
    for none in ["phone-keys-comment", "phone-keys-agent", "phone-keys-clear"] {
        assert!(seen(cx, none).is_none(), "{none}");
    }

    // It leaves the caret: the formats act where it is, and undo.
    press(cx, "phone-keys-formats");
    slide_to(cx, "phone-keys-format-h1");
    press(cx, "phone-keys-format-h1");
    assert_eq!(first_kind(&view, cx), BlockKind::H1);
    assert!(writing(&view, cx), "the text keeps the keyboard");
    press(cx, "phone-keys-format-h1");
    assert_eq!(first_kind(&view, cx), BlockKind::Body, "again: off");
    press(cx, "phone-keys-format-h1");
    press(cx, "phone-keys-back");
    press(cx, "phone-keys-undo");
    assert_eq!(first_kind(&view, cx), BlockKind::Body);
    press(cx, "phone-keys-redo");
    assert_eq!(first_kind(&view, cx), BlockKind::H1);
    press(cx, "phone-keys-undo");
    assert_eq!(first_kind(&view, cx), BlockKind::Body);

    press(cx, "phone-keys-hide");
    assert!(!writing(&view, cx));
    assert!(seen(cx, "phone-keys").is_none());
    assert!(seen(cx, "phone-foot").is_some());
}

/// A finger slides the row's formats along until `format` is clear of the
/// arrow back and of the row's end.
fn slide_to(cx: &mut VisualTestContext, format: &'static str) {
    let row = seen(cx, "phone-keys").expect("the row");
    let from = point(px(300.0), row.center().y);
    let along = |step: i32| from - point(px(20.0 * step as f32), px(0.0));
    for _ in 0..6 {
        let at = seen(cx, format).unwrap_or_else(|| panic!("{format} is laid out"));
        if at.right() <= row.right() {
            return;
        }
        touch(cx, TouchPhase::Started, from);
        for step in 1..=10 {
            touch(cx, TouchPhase::Moved, along(step));
        }
        // It rests before it lifts: nothing coasts on.
        std::thread::sleep(Duration::from_millis(120));
        touch(cx, TouchPhase::Moved, along(10));
        touch(cx, TouchPhase::Ended, along(10));
        pump(cx);
    }
    panic!("{format} does not come");
}

/// The row has every format the desktop's floating bar has, for a page's
/// text and for a comment (the author, 2026-12-27: 「应该都对齐一下吧」), more
/// than fit beside each other: they slide on under the arrow back.
#[gpui::test]
fn the_formats_are_the_desktops_and_slide(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    press(cx, "phone-keys-formats");
    let names = |cx: &mut VisualTestContext| {
        let assist = page(&view, cx)
            .unwrap()
            .read_with(cx, |p, _| p.assist().clone());
        assist.update(cx, |a, cx| {
            let keys = a.format_keys(cx);
            keys.iter().map(|key| key.format).collect::<Vec<_>>()
        })
    };
    let mut every = Format::WORDS.to_vec();
    every.extend(Format::PARAGRAPHS.concat());
    assert_eq!(names(cx), every, "the one list there is");

    let row = seen(cx, "phone-keys").expect("the row");
    let back = seen(cx, "phone-keys-back").expect("the arrow back");
    assert!(seen(cx, "phone-keys-format-highlight").unwrap().right() < row.right());
    let last = seen(cx, "phone-keys-format-callout").expect("laid out");
    assert!(last.left() > row.right(), "{last:?} is past {row:?}");
    // A finger along the row brings it; the arrow and the keyboard stay.
    slide_to(cx, "phone-keys-format-h3");
    press(cx, "phone-keys-format-h3");
    assert_eq!(first_kind(&view, cx), BlockKind::H3);
    slide_to(cx, "phone-keys-format-callout");
    assert_eq!(seen(cx, "phone-keys-back"), Some(back));
    let last = seen(cx, "phone-keys-format-callout").unwrap();
    assert!(last.right() <= row.right() && last.left() > back.right());
    assert!(writing(&view, cx));

    // Opened again it begins at its first.
    press(cx, "phone-keys-back");
    press(cx, "phone-keys-formats");
    let first = seen(cx, "phone-keys-format-bold").unwrap();
    assert!(first.left() >= back.right() && first.left() < back.right() + px(12.0));
}

/// A notice lies over the text: a finger on its button is not one on the
/// text, and while the author writes it stands over the keyboard's row.
#[gpui::test]
fn a_notice_over_the_text_takes_its_own_taps(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let made = |title: &str| {
        id_of(&call_as(
            &Actor::User,
            &e.ws,
            "entry.create",
            json!({"book": e.book, "template": "tpl-chapter", "title": title}),
        ))
    };
    let trash = |id: &str| {
        call_as(
            &Actor::User,
            &e.ws,
            "entry.trash",
            json!({"book": e.book, "id": id}),
        )
    };
    let (first, second) = (made("去掉的一章"), made("再去掉的一章"));
    trash(&first);
    until(cx, "the notice", |cx| {
        seen(cx, "workspace-toast-offer-1").is_some()
    });
    press(cx, "workspace-toast-offer-1");
    assert!(!writing(&view, cx), "the text was not tapped");
    until(cx, "the entry", |cx| {
        view.read_with(cx, |ws, _| {
            ws.book.v3().unwrap().entry(&first).is_some()
                && ws
                    .toast
                    .as_ref()
                    .and_then(|t| t.offer.as_ref())
                    .is_some_and(|o| o.redo)
        })
    });

    let at = on_char(&view, cx, 2);
    tap(cx, at);
    assert!(writing(&view, cx));
    trash(&second);
    until(cx, "the second notice", |cx| {
        view.read_with(cx, |ws, _| {
            ws.toast
                .as_ref()
                .and_then(|t| t.offer.as_ref())
                .is_some_and(|o| !o.redo)
        })
    });
    let row = seen(cx, "phone-keys").expect("the row over the keyboard");
    let button = ["workspace-toast-offer-1", "workspace-toast-offer-2"]
        .into_iter()
        .find_map(|s| seen(cx, s))
        .expect("the notice's button");
    assert!(button.bottom() < row.top(), "{button:?} {row:?}");
}

/// Every time, not only the first: with the keyboard away nothing of it
/// covers the page any more.
#[gpui::test]
fn a_tap_on_a_line_the_keyboard_covers_brings_it_out(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    for _ in 0..2 {
        let foot = seen(cx, "phone-foot").expect("the foot row");
        let at = point(px(200.0), foot.top() - px(6.0));
        tap(cx, at);
        assert!(writing(&view, cx));
        let row = seen(cx, "phone-keys").expect("the row over the keyboard");
        assert!(at.y > row.top() - px(33.0), "{at:?} {row:?}");
        let head = body(&view, cx).read_with(cx, |p, _| p.selection().head);
        let caret = on_char(&view, cx, head);
        // Its line, and one under it.
        assert!(caret.y + px(33.0) <= row.top(), "{caret:?} {row:?}");
        press(cx, "phone-keys-hide");
    }
}

/// The torii asks the workspace, whatever had the caret last: a text whose
/// keyboard was put away, or a comment that was let go.
#[gpui::test]
fn the_foot_row_answers_after_writing(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let home = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.read_with(cx, |ws, _| ws.nav.active_index().is_none())
    };
    let plain = on_char(&view, cx, 2);
    tap(cx, plain);
    assert!(writing(&view, cx));
    press(cx, "phone-keys-hide");
    press(cx, "phone-pill-0");
    pump(cx);
    assert!(home(&view, cx));

    press(cx, "phone-pill-1");
    pump(cx);
    assert!(!home(&view, cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    let plain = on_char(&view, cx, 2);
    hold(cx, plain);
    press(cx, "phone-keys-comment");
    press(cx, "comment-composer-cancel");
    press(cx, "phone-pill-0");
    pump(cx);
    assert!(home(&view, cx));
}

#[gpui::test]
fn a_pan_over_the_text_moves_the_page_only(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let before = on_char(&view, cx, 2);
    let from = point(px(200.0), px(600.0));
    touch(cx, TouchPhase::Started, from);
    for step in 1..=8 {
        touch(
            cx,
            TouchPhase::Moved,
            from - point(px(0.0), px(step as f32 * 10.0)),
        );
    }
    touch(cx, TouchPhase::Cancelled, from - point(px(0.0), px(80.0)));
    let after = on_char(&view, cx, 2);
    assert!(after.y < before.y - px(40.0), "{before:?} {after:?}");
    assert!(!writing(&view, cx));
    assert_eq!(selected(&view, cx), "");
}

/// The keyboard goes without the row's own button too (a finger that comes
/// down over it, the system): the text is then only read.
#[gpui::test]
fn the_text_is_only_read_once_the_keyboard_is_gone(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    for _ in 0..2 {
        tap(cx, at);
        keyboard(cx, KEYBOARD);
        assert!(writing(&view, cx));
        let row = seen(cx, "phone-keys").expect("the row over the keyboard");
        assert_eq!(row.bottom(), px(H - KEYBOARD - 8.0));
        // Another height of it (the candidates' row) is not its going.
        keyboard(cx, KEYBOARD - 40.0);
        assert!(writing(&view, cx));

        keyboard(cx, 0.0);
        assert!(!writing(&view, cx), "no caret is left in it");
        assert!(seen(cx, "phone-keys").is_none());
        assert!(seen(cx, "phone-foot").is_some());
    }
    // The workspace has the focus again: its buttons answer.
    press(cx, "phone-pill-0");
    pump(cx);
    assert!(view.read_with(cx, |ws, _| ws.nav.active_index().is_none()));
}

/// The system takes the keyboard while the app is away and brings it back
/// with it: the caret waits. One that does not come back is gone.
#[gpui::test]
fn the_caret_waits_while_the_app_is_away(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    let leave = |cx: &mut VisualTestContext| {
        cx.deactivate_window();
        keyboard(cx, 0.0);
    };
    let back = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.activate_window());
        pump(cx);
    };
    leave(cx);
    assert!(writing(&view, cx));
    back(cx);
    keyboard(cx, KEYBOARD);
    assert!(writing(&view, cx), "the author goes on where they were");

    leave(cx);
    back(cx);
    wait(cx);
    assert!(!writing(&view, cx));
}

/// So it does under the sheet a file is chosen in.
#[gpui::test]
fn the_caret_waits_under_the_systems_sheet(cx: &mut TestAppContext) {
    use dr_ui::files::{Ask, Sheets, choose, set_sheets};
    type Answer = futures::channel::oneshot::Sender<Vec<PathBuf>>;
    #[derive(Default)]
    struct Unanswered(std::cell::RefCell<Vec<Answer>>);
    impl Sheets for Unanswered {
        fn choose(
            &self,
            _: Ask,
            _: PathBuf,
            _: &mut gpui::App,
        ) -> futures::channel::oneshot::Receiver<Vec<PathBuf>> {
            let (tx, rx) = futures::channel::oneshot::channel();
            self.0.borrow_mut().push(tx);
            rx
        }

        fn share(
            &self,
            _: PathBuf,
            _: &mut gpui::App,
        ) -> futures::channel::oneshot::Receiver<bool> {
            unreachable!("nothing is handed out")
        }
    }

    let e = env();
    let (view, cx) = open(cx, &e);
    let sheets = std::rc::Rc::new(Unanswered::default());
    let passing = e._dir.path().join("passing");
    cx.update(|_, cx| set_sheets(sheets.clone(), passing, cx));
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    let options = gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    };
    let chosen = cx.update(|_, cx| {
        let chosen = choose(options, &[], cx);
        cx.spawn(async move |_| chosen.await.is_ok())
    });
    keyboard(cx, 0.0);
    assert!(writing(&view, cx));
    sheets.0.borrow_mut().pop().unwrap().send(Vec::new()).ok();
    pump(cx);
    keyboard(cx, KEYBOARD);
    assert!(writing(&view, cx));
    drop(chosen);
}

/// Keys of its own (a keyboard joined to the phone): none on screen, so none
/// that goes.
#[gpui::test]
fn a_keyboard_that_is_not_on_screen_leaves_the_caret(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    wait(cx);
    keyboard(cx, 0.0);
    assert!(writing(&view, cx));
    cx.simulate_input("又");
    pump(cx);
    assert!(writing(&view, cx));
}

/// The comment's field takes the text's keyboard over: while it does, the
/// keyboard may be gone for a moment, and the field keeps the focus. Gone
/// for good, the words stay in the open card, without a caret.
#[gpui::test]
fn a_field_over_the_text_lets_go_with_the_keyboard_too(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    hold(cx, at);
    press(cx, "phone-keys-comment");
    keyboard_moves(cx, 0.0);
    keyboard(cx, KEYBOARD);
    let field = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        let composer = view.read_with(cx, |ws, _| ws.composer.as_ref().unwrap().view().clone());
        let field = composer.read_with(cx, |c, _| c.editor().clone());
        cx.update(|window, cx| {
            let field = field.read(cx);
            (field.is_focused(window, cx), field.text(cx).to_string())
        })
    };
    assert_eq!(field(&view, cx), (true, String::new()));
    cx.simulate_input("他为什么要打");
    pump(cx);
    keyboard(cx, 0.0);
    assert!(seen(cx, "phone-comment-card").is_some());
    assert_eq!(field(&view, cx), (false, "他为什么要打".to_owned()));
}

/// The page in front.
fn front(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |ws, _| ws.nav.current().map(Target::key))
}

/// The person's page is in front, only read, as is the chapter one goes back
/// to.
fn jumped(view: &Entity<Shell>, cx: &mut VisualTestContext, e: &Env) {
    let person = format!("entry:{}", e.person);
    until(cx, "the person's page", |cx| {
        front(view, cx).as_deref() == Some(person.as_str())
    });
    assert!(seen(cx, "dr-editor-phone-card-card").is_none());
    assert!(seen(cx, "phone-keys").is_none());
    let typing = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.update_in(cx, |ws, window, cx| {
            !gpui::Focusable::focus_handle(ws, cx).is_focused(window)
        })
    };
    assert!(!typing(view, cx), "the page that opens is only read");
    show(view, cx, &e.chapter);
    pump(cx);
    assert!(!typing(view, cx) && !writing(view, cx));
}

#[gpui::test]
fn a_tap_on_a_name_opens_its_page(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    jumped(&view, cx, &e);

    // While the author writes too.
    wait(cx);
    let plain = on_char(&view, cx, 2);
    tap(cx, plain);
    keyboard(cx, KEYBOARD);
    assert!(writing(&view, cx));
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    keyboard(cx, 0.0);
    jumped(&view, cx, &e);
}

#[gpui::test]
fn a_held_name_has_its_card(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let name = on_char(&view, cx, at_word("王胡"));
    hold(cx, name);
    let card = seen(cx, "dr-editor-phone-card-card").expect("the name's card");
    assert_eq!((card.left(), card.right()), (px(8.0), px(W - 8.0)));
    assert!(!writing(&view, cx));
    assert_eq!(selected(&view, cx), "");
    // A tap off it puts it away and does nothing to the text under it, not
    // even on the name.
    wait(cx);
    tap(cx, name);
    assert!(seen(cx, "dr-editor-phone-card-card").is_none());
    wait(cx);
    assert!(!writing(&view, cx));
    assert_eq!(front(&view, cx), chapter);

    // Writing, it is the same; the card stays when the keyboard goes.
    let plain = on_char(&view, cx, 2);
    tap(cx, plain);
    keyboard(cx, KEYBOARD);
    let name = on_char(&view, cx, at_word("王胡"));
    hold(cx, name);
    assert!(seen(cx, "dr-editor-phone-card-card").is_some());
    keyboard(cx, 0.0);
    assert!(!writing(&view, cx));
    assert!(seen(cx, "dr-editor-phone-card-card").is_some());
    press(cx, "dr-editor-phone-card-open");
    jumped(&view, cx, &e);
}

/// Where a click opens nothing on the desktop, a tap is one on the text.
#[gpui::test]
fn a_name_in_recently_deleted_opens_nothing(cx: &mut TestAppContext) {
    let e = env();
    call_as(
        &Actor::User,
        &e.ws,
        "entry.trash",
        json!({"book": e.book, "id": e.person}),
    );
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    wait(cx);
    assert_eq!(front(&view, cx), chapter);
    assert!(writing(&view, cx));
}

#[gpui::test]
fn a_tap_on_a_name_lets_held_words_go_first(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    assert_ne!(selected(&view, cx), "");
    wait(cx);
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    assert_eq!(selected(&view, cx), "");
    wait(cx);
    assert_eq!(front(&view, cx), chapter);
    assert!(!writing(&view, cx));
}

/// What the author is choosing from comes first: a tap beside it is on the
/// text.
#[gpui::test]
fn a_tap_on_a_name_under_an_open_list_opens_nothing(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    cx.simulate_input("@");
    let list = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        page(view, cx)
            .unwrap()
            .read_with(cx, |page, cx| page.assist().read(cx).has_overlay())
    };
    until(cx, "the list of names", |cx| list(&view, cx));
    wait(cx);
    let words: String =
        body(&view, cx).read_with(cx, |p, _| p.book().chapters[0].doc.line(0).text.to_string());
    let name = words[..words.find("王胡").unwrap()].chars().count();
    let name = on_char(&view, cx, name);
    tap(cx, name);
    wait(cx);
    assert_eq!(front(&view, cx), chapter);
    assert!(writing(&view, cx));
}

/// A press off the comment's card is about the card, over a name too.
#[gpui::test]
fn a_tap_on_a_name_under_the_comments_card_opens_nothing(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    hold(cx, at);
    press(cx, "phone-keys-comment");
    keyboard(cx, KEYBOARD);
    assert!(seen(cx, "phone-comment-card").is_some());
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    wait(cx);
    assert!(seen(cx, "phone-comment-card").is_none());
    assert_eq!(front(&view, cx), chapter);
}

/// A name in a table's cell, which is a text of its own, does the same.
#[gpui::test]
fn a_tap_on_a_name_in_a_cell_opens_its_page(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = page(&view, cx).unwrap();
    assert!(chapter.update_in(cx, |c, window, cx| c.insert_table(window, cx)));
    pump(cx);
    let table = chapter.read_with(cx, |c, _| c.note_embeds().unwrap().tables()[0].clone());
    let cell = table.read_with(cx, |t, _| t.cell_editor(0, 1).unwrap().clone());
    table.update_in(cx, |t, window, cx| {
        t.paste_grid(0, 1, vec![vec!["王胡王胡王胡".to_owned()]], window, cx);
        window.blur(cx);
    });
    cell.update(cx, |c, cx| {
        c.book_mut().chapters[0].doc.mark(
            0..6,
            &format!("entity:{}", e.person),
            dr_editor::convert::entity_value(&dr_model::prose::EntityLink {
                target: e.person.clone(),
                kind: dr_model::kind::EntityKind::Entry,
                block: None,
                end_block: None,
                manual: true,
            }),
            gpui_prose::text::ORIGIN_USER,
        );
        c.refresh_chapter(0, cx);
    });
    wait(cx);
    let name = cell.update_in(cx, |c, window, cx| {
        use gpui::EntityInputHandler as _;
        c.bounds_for_range(1..2, Bounds::default(), window, cx)
    });
    let name = name.expect("the cell is drawn").center();
    tap(cx, name);
    keyboard(cx, KEYBOARD);
    jumped(&view, cx, &e);
    let cell_writes =
        cx.update(|window, cx| gpui::Focusable::focus_handle(cell.read(cx), cx).is_focused(window));
    assert!(!cell_writes, "no caret is left in the cell");
}

#[gpui::test]
fn a_tap_on_a_web_link_opens_it(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let word = at_word("天亮");
    body(&view, cx).update(cx, |p, cx| {
        p.book_mut().chapters[0].doc.mark(
            word..word + 2,
            gpui_prose::schema::inline::LINK,
            loro::LoroValue::from("https://example.com/a"),
            gpui_prose::text::ORIGIN_USER,
        );
        p.refresh_chapter(0, cx);
    });
    pump(cx);
    let link = on_char(&view, cx, word);
    tap(cx, link);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/a"));
    assert!(!writing(&view, cx));

    wait(cx);
    cx.update(|_, cx| cx.open_url("https://example.com/other"));
    let plain = on_char(&view, cx, at_word("没有"));
    tap(cx, plain);
    assert!(writing(&view, cx));
    wait(cx);
    tap(cx, link);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/a"));
}

/// How the body's character `offset` of its first paragraph is drawn: its
/// colour, and whether it is underlined.
fn drawn(view: &Entity<Shell>, cx: &mut VisualTestContext, offset: usize) -> (gpui::Hsla, bool) {
    body(view, cx).read_with(cx, |p, _| {
        let mut at: usize = FIRST.chars().take(offset).map(char::len_utf8).sum();
        let run = p
            .text_runs(0, 0)
            .into_iter()
            .find(|run| {
                let here = at < run.len;
                at = at.saturating_sub(run.len);
                here
            })
            .unwrap();
        (run.color, run.underline.is_some())
    })
}

/// The ⋯ card's switch: off, the names are the text around them, to the eye
/// and to a finger; on, links again.
#[gpui::test]
fn names_are_plain_text_while_links_are_off(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let switch = |cx: &mut VisualTestContext| {
        wait(cx);
        press(cx, "phone-more");
        press(cx, "phone-tool-links");
        wait(cx);
        tap(cx, point(px(200.0), px(60.0)));
        wait(cx);
    };
    let links = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        body(view, cx).read_with(cx, |p, _| p.painted_group("links").len())
    };
    let word = at_word("王胡");
    let plain = drawn(&view, cx, 2);
    let linked = drawn(&view, cx, word);
    assert_ne!(linked.0, plain.0);
    assert_eq!(links(&view, cx), 1);
    let place = on_char(&view, cx, word);

    switch(cx);
    assert_eq!(drawn(&view, cx, word), plain);
    assert_eq!(links(&view, cx), 0);
    assert_eq!(on_char(&view, cx, word), place, "no word moves");
    hold(cx, place);
    assert!(seen(cx, "dr-editor-phone-card-card").is_none());
    assert_eq!(selected(&view, cx), "阿Q打了王胡，又看见小尼姑。");
    press(cx, "phone-keys-clear");
    wait(cx);
    tap(cx, place);
    wait(cx);
    assert_eq!(front(&view, cx), chapter);
    assert!(writing(&view, cx));
    press(cx, "phone-keys-hide");

    switch(cx);
    assert_eq!(drawn(&view, cx, word), linked);
    assert_eq!(links(&view, cx), 1);
    tap(cx, place);
    jumped(&view, cx, &e);
}

#[gpui::test]
fn a_held_sentence_has_its_own_row(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    assert_eq!(selected(&view, cx), "阿Q打了王胡，又看见小尼姑。");
    assert!(!writing(&view, cx), "it needs no keyboard");
    let row = seen(cx, "phone-keys").expect("the selection's row");
    for tool in [
        "phone-keys-copy",
        "phone-keys-comment",
        "phone-keys-agent",
        "phone-keys-formats",
        "phone-keys-clear",
    ] {
        let button = seen(cx, tool).unwrap_or_else(|| panic!("{tool} is drawn"));
        assert!(row.left() <= button.left() && button.right() <= row.right());
    }
    // The desktop's floating bar does not come.
    cx.executor().advance_clock(Duration::from_secs(1));
    pump(cx);
    let page = page(&view, cx).unwrap();
    assert_eq!(
        page.read_with(cx, |page, cx| page.assist().read(cx).bar().cloned()),
        None
    );

    // A format keeps the words.
    press(cx, "phone-keys-formats");
    press(cx, "phone-keys-format-bold");
    press(cx, "phone-keys-back");
    assert_eq!(selected(&view, cx), "阿Q打了王胡，又看见小尼姑。");
    assert!(body(&view, cx).read_with(cx, |p, _| {
        p.book().chapters[0]
            .doc
            .marks_before(at_word("看见") + 1)
            .bold()
    }));

    press(cx, "phone-keys-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("阿Q打了王胡，又看见小尼姑。")
    );
    assert_eq!(selected(&view, cx), "", "copied, it is let go");
    assert!(seen(cx, "phone-foot").is_some());

    // ×: nothing but the selection goes.
    hold(cx, at);
    press(cx, "phone-keys-clear");
    assert_eq!(selected(&view, cx), "");
    assert!(!writing(&view, cx));
}

/// The system's menu over text, as last asked for.
#[derive(Clone, Default)]
struct Shown(std::rc::Rc<std::cell::RefCell<Option<Menu>>>);

impl System for Shown {
    fn show(&self, menu: Menu, _: &mut gpui::Window, _: &mut gpui::App) {
        self.0.replace(Some(menu));
    }

    fn hide(&self, _: &mut gpui::App) {
        self.0.take();
    }

    fn up(&self) -> bool {
        false
    }
}

impl Shown {
    fn take(&self) -> Option<Menu> {
        self.0.take()
    }
}

fn take_item(cx: &mut VisualTestContext, menu: &Menu, item: Item) {
    let ix = menu
        .items
        .iter()
        .position(|it| *it == item)
        .unwrap_or_else(|| panic!("{item:?} is in the menu"));
    cx.update(|window, cx| (menu.take)(ix, window, cx));
    pump(cx);
}

/// Where the system has a menu for text it comes over the words, and the
/// row keeps what the menu has not.
#[gpui::test]
fn the_systems_menu_comes_over_held_words(cx: &mut TestAppContext) {
    let e = env();
    let shown = Shown::default();
    cx.update(|cx| text_menu::set_system(std::rc::Rc::new(shown.clone()), cx));
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, at_word("看见"));
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
    assert!(shown.take().is_none(), "not under the finger");
    touch(cx, TouchPhase::Ended, at);
    let menu = shown.take().expect("the menu as the finger lifts");
    let labels = [
        Item::Edit(Edit::Copy),
        Item::Edit(Edit::Paste),
        Item::Own("批注".into()),
        Item::Own("交给 Agent".into()),
    ];
    assert_eq!(menu.items, labels);
    assert!(menu.over.contains(&at), "it is for the words");
    for gone in ["phone-keys-copy", "phone-keys-comment", "phone-keys-agent"] {
        assert!(seen(cx, gone).is_none(), "{gone} is in the menu");
    }
    for kept in [
        "phone-keys-formats",
        "phone-keys-undo",
        "phone-keys-redo",
        "phone-keys-clear",
        "phone-keys-immerse",
    ] {
        assert!(seen(cx, kept).is_some(), "{kept}");
    }
    assert!(seen(cx, "phone-keys-hide").is_none(), "no keyboard to hide");

    // Put away, a tap on the words brings it back; they stay.
    wait(cx);
    tap(cx, at);
    let menu = shown.take().expect("the menu again");
    assert_eq!(selected(&view, cx), "阿Q打了王胡，又看见小尼姑。");
    take_item(cx, &menu, Item::Edit(Edit::Copy));
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("阿Q打了王胡，又看见小尼姑。")
    );
    assert_eq!(selected(&view, cx), "", "copied, it is let go");

    // In place of words held without the keyboard.
    hold(cx, at);
    let menu = shown.take().expect("the menu");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("他走了。".into()));
    take_item(cx, &menu, Item::Edit(Edit::Paste));
    let first =
        body(&view, cx).read_with(cx, |p, _| p.book().chapters[0].doc.line(0).text.to_string());
    assert_eq!(first, "天亮了。他走了。没有人说话。");

    // 批注 opens the comment's card.
    let at = on_char(&view, cx, 1);
    hold(cx, at);
    let menu = shown.take().expect("the menu");
    take_item(cx, &menu, Item::Own("批注".into()));
    assert!(seen(cx, "phone-comment-card").is_some());
}

/// The system's Back lets the words go first, and puts the app away only when
/// pressed again.
#[gpui::test]
fn back_lets_held_words_go_before_it_leaves(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let back = |cx: &mut VisualTestContext| {
        let ws = view.clone();
        let stays = cx.update(|window, cx| dr_shell::workspace::phone::back(&ws, window, cx));
        pump(cx);
        stays
    };
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    assert_eq!(selected(&view, cx), "阿Q打了王胡，又看见小尼姑。");
    assert!(back(cx));
    assert_eq!(selected(&view, cx), "");
    assert!(!back(cx), "nothing to close");
}

/// A tap where the caret already stands: 粘贴, 全选.
#[gpui::test]
fn a_second_tap_on_the_caret_offers_to_paste(cx: &mut TestAppContext) {
    let e = env();
    let shown = Shown::default();
    cx.update(|cx| text_menu::set_system(std::rc::Rc::new(shown.clone()), cx));
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 1);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    assert!(writing(&view, cx));
    assert!(shown.take().is_none(), "the first tap is for writing");
    // GPUI counts the taps of a double tap by the real clock.
    std::thread::sleep(Duration::from_millis(420));
    tap(cx, at);
    let menu = shown.take().expect("the menu");
    assert_eq!(
        menu.items,
        [Item::Edit(Edit::Paste), Item::Edit(Edit::SelectAll)]
    );
    // Elsewhere the caret goes, and no menu.
    let away = on_char(&view, cx, at_word("没有"));
    tap(cx, away);
    assert!(shown.take().is_none());

    take_item(cx, &menu, Item::Edit(Edit::SelectAll));
    let menu = shown.take().expect("for what is selected");
    assert_eq!(menu.items.first(), Some(&Item::Edit(Edit::Copy)));
    assert!(
        f32::from(menu.over.bottom()) <= H - KEYBOARD,
        "over what the keyboard leaves of the page"
    );
}

#[gpui::test]
fn writing_puts_the_systems_menu_away(cx: &mut TestAppContext) {
    let e = env();
    let shown = Shown::default();
    cx.update(|cx| text_menu::set_system(std::rc::Rc::new(shown.clone()), cx));
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 1);
    let ask = |cx: &mut VisualTestContext| {
        std::thread::sleep(Duration::from_millis(420));
        tap(cx, at);
        assert!(shown.0.borrow().is_some(), "the menu");
    };
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    ask(cx);
    cx.simulate_input("雨");
    assert!(shown.take().is_none(), "a word written");

    // Pinyin that is not a word yet, on a system that shows it in the text.
    // The first tap takes the caret back to where the second asks.
    std::thread::sleep(Duration::from_millis(420));
    tap(cx, at);
    ask(cx);
    let prose = body(&view, cx);
    cx.update(|window, cx| {
        prose.update(cx, |p, cx| {
            gpui::EntityInputHandler::replace_and_mark_text_in_range(
                p, None, "yu", None, window, cx,
            );
        });
    });
    cx.run_until_parked();
    assert!(shown.take().is_none(), "pinyin");
}

#[gpui::test]
fn the_row_takes_a_tap_while_the_page_still_coasts(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    let clear = seen(cx, "phone-keys-clear").expect("×").center();
    let from = point(px(W / 2.0), px(520.0));
    touch(cx, TouchPhase::Started, from);
    for step in 1..6 {
        touch(
            cx,
            TouchPhase::Moved,
            from - point(px(0.0), px(24.0 * step as f32)),
        );
    }
    touch(cx, TouchPhase::Ended, from - point(px(0.0), px(120.0)));
    assert_ne!(selected(&view, cx), "", "a pan leaves the words held");
    tap(cx, clear);
    assert_eq!(selected(&view, cx), "");
}

#[gpui::test]
fn a_press_off_the_comment_keeps_what_is_written(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    press(cx, "phone-keys-comment");
    let card = seen(cx, "phone-comment-card").expect("the comment's card");
    let off = point(px(W / 2.0), card.top() - px(60.0));

    cx.simulate_input("他为什么要打");
    pump(cx);
    tap(cx, off);
    assert!(
        seen(cx, "phone-comment-card").is_some(),
        "what is written is not dropped by a press beside it"
    );
    let text = view.read_with(cx, |ws, cx| {
        let composer = ws.composer.as_ref().unwrap().view().read(cx);
        composer.editor().read(cx).text(cx).to_string()
    });
    assert_eq!(text, "他为什么要打");
    // × lets it go.
    press(cx, "comment-composer-cancel");
    assert!(seen(cx, "phone-comment-card").is_none());

    // With nothing written, a press beside it is enough.
    hold(cx, at);
    press(cx, "phone-keys-comment");
    assert!(seen(cx, "phone-comment-card").is_some());
    tap(cx, off);
    assert!(seen(cx, "phone-comment-card").is_none());
    let comments = call_as(
        &Actor::User,
        &e.ws,
        "comment.list",
        json!({"book": e.book, "target": {"kind": "entry", "id": e.chapter}}),
    );
    assert_eq!(comments.as_array().unwrap().len(), 0, "{comments}");
}

#[gpui::test]
fn held_words_are_commented_and_handed_over(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    press(cx, "phone-keys-comment");
    let card = seen(cx, "phone-comment-card").expect("the comment's card");
    assert_eq!((card.left(), card.right()), (px(8.0), px(W - 8.0)));
    cx.simulate_input("他为什么要打");
    pump(cx);
    press(cx, "comment-composer-save");
    until(cx, "the comment", |cx| {
        view.read_with(cx, |ws, _| ws.composer.is_none())
    });
    let comments = call_as(
        &Actor::User,
        &e.ws,
        "comment.list",
        json!({"book": e.book, "target": {"kind": "entry", "id": e.chapter}}),
    );
    assert_eq!(comments.as_array().unwrap().len(), 1, "{comments}");
    assert_eq!(comments[0]["quote"], "阿Q打了王胡，又看见小尼姑。");
    assert!(!writing(&view, cx), "the page is read again");

    // The Agent's panel comes from the right, and the text lets go.
    hold(cx, at);
    press(cx, "phone-keys-agent");
    view.read_with(cx, |ws, cx| {
        assert_eq!(ws.stand(cx), Stand::Side(Side::Right));
        assert_eq!(ws.right.panes.focused_tab(), RightTab::Companion);
    });
    assert_eq!(selected(&view, cx), "");
}

/// Where the app has no Agent, held words are not offered to it: neither in
/// the row nor in the system's menu.
#[gpui::test]
fn held_words_go_to_no_agent_where_there_is_none(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    cx.update(|_, cx| dr_ui::agent::set_shown(false, cx));
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    assert!(seen(cx, "phone-keys-comment").is_some());
    assert!(seen(cx, "phone-keys-agent").is_none());
    press(cx, "phone-keys-clear");

    let shown = Shown::default();
    cx.update(|_, cx| text_menu::set_system(std::rc::Rc::new(shown.clone()), cx));
    wait(cx);
    hold(cx, at);
    let menu = shown.take().expect("the menu");
    let labels = [
        Item::Edit(Edit::Copy),
        Item::Edit(Edit::Paste),
        Item::Own("批注".into()),
    ];
    assert_eq!(menu.items, labels);
}

#[gpui::test]
fn nothing_on_the_page_is_wider_than_the_window(cx: &mut TestAppContext) {
    let e = env();
    // The page's own kinds of module, under a long name.
    let module: Value = serde_json::from_str(include_str!(
        "../../dr-testkit/fixtures/modules/magic-rule.driftingmodule"
    ))
    .unwrap();
    let custom = id_of(&call_as(
        &Actor::User,
        &e.ws,
        "custom_module.create",
        json!({"value": module}),
    ));
    call_as(
        &Actor::User,
        &e.ws,
        "entry_template.put",
        json!({"book": e.book, "template": {"id": "tpl-all", "name": "什么都有", "modules": [
            {"id": "m-prose", "kind": "prose", "name": "正文"},
            {"id": "m-media", "kind": "media", "name": "图"},
            {"id": "m-custom", "kind": "custom", "name": "自定义", "config": {"module": custom}},
        ]}}),
    );
    let entry = id_of(&call_as(
        &Actor::User,
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "tpl-all",
            "title": "一个长得在手机上一行放不下、两行也未必放得下的条目名字"}),
    ));
    let (view, cx) = open(cx, &e);
    show(&view, cx, &entry);
    for (selector, module) in [
        ("v3-section-m-prose", "正文"),
        ("v3-section-m-media", "图"),
        ("v3-section-m-custom", "自定义"),
    ] {
        until(cx, module, |cx| seen(cx, selector).is_some());
        let section = seen(cx, selector).unwrap();
        assert!(
            section.left() >= px(0.0) && section.right() <= px(W),
            "{module}: {section:?}"
        );
    }
}

/// The only text's name says nothing the page does not show; two texts are
/// told apart by theirs.
#[gpui::test]
fn the_only_text_of_a_page_stands_without_its_name(cx: &mut TestAppContext) {
    let e = env();
    let template = |id: &str, texts: &[&str]| {
        let mut modules = vec![json!({"id": "m-media", "kind": "media", "name": "图"})];
        modules.extend(
            texts
                .iter()
                .map(|t| json!({"id": format!("m-{t}"), "kind": "prose", "name": t})),
        );
        call_as(
            &Actor::User,
            &e.ws,
            "entry_template.put",
            json!({"book": e.book, "template": {"id": id, "name": id, "modules": modules}}),
        );
        id_of(&call_as(
            &Actor::User,
            &e.ws,
            "entry.create",
            json!({"book": e.book, "template": id, "title": id}),
        ))
    };
    let (one, two) = (
        template("one", &["body"]),
        template("two", &["body", "draft"]),
    );
    let (view, cx) = open(cx, &e);
    show(&view, cx, &two);
    until(cx, "both texts", |cx| {
        seen(cx, "v3-section-m-draft").is_some()
    });
    assert!(seen(cx, "v3-mod-comment-m-body").is_some());
    assert!(seen(cx, "v3-mod-comment-m-draft").is_some());

    show(&view, cx, &one);
    until(cx, "the one text", |cx| {
        seen(cx, "v3-sheet-m-body").is_some()
    });
    until(cx, "its page alone", |cx| {
        seen(cx, "v3-section-m-draft").is_none()
    });
    assert!(
        seen(cx, "v3-mod-comment-m-body").is_none(),
        "no line over the text"
    );
    assert_eq!(
        seen(cx, "v3-sheet-m-body").unwrap().top(),
        seen(cx, "v3-section-m-body").unwrap().top(),
    );
    assert!(seen(cx, "v3-mod-comment-m-media").is_some());

    // A comment on the text as a whole is seen on its line.
    call_as(
        &Actor::User,
        &e.ws,
        "comment.create",
        json!({"book": e.book, "body": "整段再写",
            "target": {"kind": "entry", "id": one}, "module": "m-body"}),
    );
    until(cx, "the line with its comment", |cx| {
        seen(cx, "v3-mod-comment-m-body").is_some()
    });
}

/// Words selected while the author writes: the row stays as it is, × beside
/// what is at its right. A step is taken back from there too.
#[gpui::test]
fn the_row_keeps_its_buttons_where_they_are_for_selected_words(cx: &mut TestAppContext) {
    let e = env();
    let shown = Shown::default();
    cx.update(|cx| text_menu::set_system(std::rc::Rc::new(shown.clone()), cx));
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    let before: Vec<_> = TOOLS.map(|tool| seen(cx, tool).expect(tool)).to_vec();
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    assert_eq!(selected(&view, cx), "阿Q打了王胡，又看见小尼姑。");
    let after: Vec<_> = TOOLS.map(|tool| seen(cx, tool).expect(tool)).to_vec();
    assert_eq!(before, after);
    let clear = seen(cx, "phone-keys-clear").expect("×");
    assert!(clear.right() <= after[3].left(), "beside them");

    press(cx, "phone-keys-formats");
    press(cx, "phone-keys-format-bold");
    press(cx, "phone-keys-back");
    let bold = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        body(view, cx).read_with(cx, |p, _| {
            let doc = &p.book().chapters[0].doc;
            doc.marks_before(at_word("看见") + 1).bold()
        })
    };
    assert!(bold(&view, cx));
    press(cx, "phone-keys-undo");
    assert!(!bold(&view, cx));
    press(cx, "phone-keys-redo");
    assert!(bold(&view, cx));
}

/// 撤销 and 重做 are grey while there is no step that way, and a tap on a
/// grey one leaves the text and its keyboard alone.
#[gpui::test]
fn the_arrows_are_grey_with_no_step_to_take(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    // Which of the two can be pressed.
    let live = |cx: &mut VisualTestContext| {
        let grey = ["phone-keys-undo-off", "phone-keys-redo-off"];
        grey.map(|arrow| seen(cx, arrow).is_none())
    };
    let first = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        body(view, cx).read_with(cx, |p, _| p.book().chapters[0].doc.line(0).text.clone())
    };
    assert_eq!(live(cx), [false, false], "nothing is written yet");
    press(cx, "phone-keys-undo");
    press(cx, "phone-keys-redo");
    assert_eq!(first(&view, cx), FIRST);
    assert!(writing(&view, cx), "the text keeps the keyboard");

    cx.simulate_input("又");
    let written = first(&view, cx);
    assert_ne!(written, FIRST);
    assert_eq!(live(cx), [true, false]);
    press(cx, "phone-keys-undo");
    assert_eq!(first(&view, cx), FIRST);
    assert_eq!(live(cx), [false, true]);
    press(cx, "phone-keys-redo");
    assert_eq!(first(&view, cx), written);
    assert_eq!(live(cx), [true, false]);

    // Written on, what was taken back is not to be had again.
    press(cx, "phone-keys-undo");
    cx.simulate_input("再");
    assert_eq!(live(cx), [true, false]);

    // What changes no letter and leaves the caret is a step too.
    press(cx, "phone-keys-undo");
    press(cx, "phone-keys-formats");
    slide_to(cx, "phone-keys-format-h1");
    press(cx, "phone-keys-format-h1");
    press(cx, "phone-keys-back");
    assert_eq!(live(cx), [true, false]);
}

/// Immersive writing begins and ends without a word about the keyboard:
/// whoever writes goes on, a page that is read stays one. Only what is
/// written in fades around the caret.
#[gpui::test]
fn immersive_writing_leaves_the_keyboard_as_it_is(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let fades = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        pump(cx);
        body(view, cx).read_with(cx, |p, _| p.paragraph_focus())
    };
    let immersed =
        |view: &Entity<Shell>, cx: &mut VisualTestContext| view.read_with(cx, |ws, _| ws.immersive);
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    press(cx, "phone-keys-immerse");
    wait(cx);
    assert!(immersed(&view, cx) && writing(&view, cx));
    assert!(fades(&view, cx));
    assert!(seen(cx, "phone-keys").is_some(), "with its row");
    assert!(
        seen(cx, "phone-leave-immersion").is_none(),
        "the row has the way out"
    );

    // Read again, the whole page is clear; it is still immersed.
    press(cx, "phone-keys-hide");
    keyboard(cx, 0.0);
    assert!(immersed(&view, cx) && !writing(&view, cx));
    assert!(!fades(&view, cx));
    press(cx, "phone-leave-immersion");
    wait(cx);
    assert!(!immersed(&view, cx) && !writing(&view, cx));

    // In from the page's card, reading: no keyboard comes.
    press(cx, "phone-more");
    press(cx, "phone-tool-immersive");
    wait(cx);
    assert!(immersed(&view, cx) && !writing(&view, cx) && !fades(&view, cx));
    let at = on_char(&view, cx, 2);
    tap(cx, at);
    keyboard(cx, KEYBOARD);
    assert!(fades(&view, cx));
    press(cx, "phone-keys-immerse");
    wait(cx);
    assert!(!immersed(&view, cx) && writing(&view, cx) && !fades(&view, cx));
}

/// A comment is written with the same row, but 沉浸写作 and headings, and
/// its card stands on it.
#[gpui::test]
fn a_comment_has_the_row_over_the_keyboard(cx: &mut TestAppContext) {
    let e = env();
    let shown = Shown::default();
    cx.update(|cx| text_menu::set_system(std::rc::Rc::new(shown.clone()), cx));
    let (view, cx) = open(cx, &e);
    let at = on_char(&view, cx, at_word("看见"));
    hold(cx, at);
    let menu = shown.take().expect("the menu");
    take_item(cx, &menu, Item::Own("批注".into()));
    keyboard(cx, KEYBOARD);
    let row = seen(cx, "phone-keys").expect("the row");
    let card = seen(cx, "phone-comment-card").expect("the card");
    assert_eq!(row.bottom(), px(H - KEYBOARD - 8.0));
    assert!(card.bottom() < row.top(), "{card:?} {row:?}");
    assert!(card.bottom() > row.top() - px(16.0), "{card:?} {row:?}");
    assert!(seen(cx, "phone-keys-immerse").is_none());

    cx.simulate_input("他为什么要打");
    pump(cx);
    let comment = view.read_with(cx, |ws, cx| {
        let composer = ws.composer.as_ref().unwrap().view().read(cx);
        composer.editor().clone()
    });
    let words = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let field = comment.read(cx);
            (field.is_focused(window, cx), field.text(cx).to_string())
        })
    };
    press(cx, "phone-keys-undo");
    assert_eq!(words(cx), (true, String::new()));
    press(cx, "phone-keys-redo");
    assert_eq!(words(cx), (true, "他为什么要打".to_owned()));

    // The marks a page's text has, quote and list.
    press(cx, "phone-keys-formats");
    assert!(seen(cx, "phone-keys-format-strike").is_some());
    assert!(seen(cx, "phone-keys-format-highlight").is_some());
    assert!(seen(cx, "phone-keys-format-bullet").is_some());
    assert!(seen(cx, "phone-keys-format-h1").is_none(), "no headings");
    let rich = |cx: &mut VisualTestContext| comment.read_with(cx, |c, cx| c.rich_value(cx));
    let plain = rich(cx);
    slide_to(cx, "phone-keys-format-quote");
    press(cx, "phone-keys-format-quote");
    let quoted = rich(cx);
    assert_ne!(quoted, plain);
    press(cx, "phone-keys-format-quote");
    assert_eq!(rich(cx), plain, "again: off");
    slide_to(cx, "phone-keys-format-bullet");
    press(cx, "phone-keys-format-bullet");
    assert_ne!(rich(cx), plain);
    assert!(words(cx).0, "it keeps the keyboard");
    press(cx, "phone-keys-back");

    // Put away with its keyboard, the card stays, and the row goes.
    press(cx, "phone-keys-hide");
    keyboard(cx, 0.0);
    assert!(seen(cx, "phone-comment-card").is_some());
    assert!(seen(cx, "phone-keys").is_none());
}

/// Whether a finger that moves the page leaves the keyboard up.
fn keyboard_stays(view: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    pump(cx);
    let ws = view.clone();
    cx.update(|window, cx| ws.read(cx).keeps_keyboard(window, cx))
}

/// Reading back while writing: the page goes under the finger, the caret and
/// the keyboard stay (the author, 2026-12-26: 「向上滚动会自动把键盘收起来，
/// 这个不太合理吧」).
#[gpui::test]
fn reading_back_while_writing_keeps_the_keyboard(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    assert!(!keyboard_stays(&view, cx), "none is up");
    pan(cx, -600.0);
    tap(cx, point(px(200.0), px(300.0)));
    keyboard(cx, KEYBOARD);
    assert!(writing(&view, cx));
    assert!(keyboard_stays(&view, cx));
    let before = scrolled(&view, cx);
    pan(cx, 180.0);
    assert!(scrolled(&view, cx) < before - 100.0, "the page went along");
    assert!(writing(&view, cx));
    assert!(keyboard_stays(&view, cx));
    press(cx, "phone-keys-hide");
    keyboard(cx, 0.0);
    assert!(!keyboard_stays(&view, cx));
}

/// The text tapped over the half-open timeline: the timeline makes room for
/// the keyboard, the caret's line stands over it, and the timeline is back
/// once the keyboard goes (the author, 2026-12-26: 「编辑时那个input cursor
/// 区域好像会被隐藏掉」).
#[gpui::test]
fn the_timeline_makes_room_for_writing(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    cx.update(|_, cx| {
        pages::add_v3_bottom_panel(cx, |_, _, cx| {
            Some(pages::BottomPanel::new(cx.new(|_| Nothing)))
        })
    });
    view.update_in(cx, |ws, window, cx| ws.stand_at(Stand::Foot, window, cx));
    let timeline = seen(cx, "phone-timeline").expect("the timeline is up");
    // The last line over it.
    let at = point(px(200.0), timeline.top() - px(24.0));
    tap(cx, at);
    assert!(writing(&view, cx));
    keyboard(cx, KEYBOARD);
    assert!(writing(&view, cx), "still, with the keyboard up");
    let row = seen(cx, "phone-keys").expect("the row over the keyboard");
    let paper = seen(cx, "phone-paper").unwrap();
    assert_eq!(paper.bottom(), px(H), "the paper has the window");
    let head = body(&view, cx).read_with(cx, |p, _| p.selection().head);
    let caret = on_char(&view, cx, head);
    assert!(
        caret.y > px(0.0) && caret.y + px(16.0) <= row.top(),
        "{caret:?} {row:?}"
    );
    if let Some(timeline) = seen(cx, "phone-timeline") {
        assert!(timeline.top() >= row.top(), "{timeline:?} {row:?}");
    }
    press(cx, "phone-keys-hide");
    keyboard(cx, 0.0);
    assert_eq!(view.read_with(cx, |ws, cx| ws.stand(cx)), Stand::Foot);
    let back = seen(cx, "phone-timeline").expect("the timeline is back");
    assert_eq!(back.top(), timeline.top());
}

struct Nothing;
impl gpui::Render for Nothing {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

/// How far the page in front is scrolled.
fn scrolled(view: &Entity<Shell>, cx: &mut VisualTestContext) -> f32 {
    pump(cx);
    view.read_with(cx, |ws, cx| {
        let key = ws.nav.current().unwrap().key();
        let page = ws.editors[&key].v3.as_ref().unwrap().read(cx);
        -f32::from(page.scroll_handle().offset().y)
    })
}

/// A finger moves the page by `by` px (up the page: more than nothing).
fn pan(cx: &mut VisualTestContext, by: f32) {
    let from = point(px(200.0), px(if by < 0.0 { 700.0 } else { 300.0 }));
    touch(cx, TouchPhase::Started, from);
    for step in 1..=10 {
        touch(
            cx,
            TouchPhase::Moved,
            from + point(px(0.0), px(by * step as f32 / 10.0)),
        );
    }
    // It rests before it lifts: nothing coasts on.
    std::thread::sleep(Duration::from_millis(120));
    touch(cx, TouchPhase::Moved, from + point(px(0.0), px(by)));
    touch(cx, TouchPhase::Ended, from + point(px(0.0), px(by)));
    pump(cx);
}

/// Back to the text a name was in, to where it was read.
#[gpui::test]
fn a_followed_name_has_a_way_back(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let chapter = front(&view, cx);
    let person = Some(format!("entry:{}", e.person));
    assert!(seen(cx, "phone-back-along-name").is_none());
    pan(cx, -40.0);
    let read = scrolled(&view, cx);
    assert!(read > 20.0, "{read}");

    let follow = |cx: &mut VisualTestContext| {
        wait(cx);
        // GPUI counts the taps of a double tap by the real clock.
        std::thread::sleep(Duration::from_millis(420));
        let name = on_char(&view, cx, at_word("王胡"));
        tap(cx, name);
        until(cx, "the person's page", |cx| front(&view, cx) == person);
    };
    follow(cx);
    let back = seen(cx, "phone-back-along-name").expect("the way back");
    let more = seen(cx, "phone-more").expect("⋯");
    assert_eq!((back.top(), back.bottom()), (more.top(), more.bottom()));
    assert!(back.left() >= px(8.0) && back.right() < more.left());
    press(cx, "phone-back-along-name");
    until(cx, "the chapter", |cx| front(&view, cx) == chapter);
    assert!(!writing(&view, cx), "it is only read");
    assert!(seen(cx, "phone-back-along-name").is_none());
    assert!((scrolled(&view, cx) - read).abs() < 1.0);

    // The system's Back is the same way.
    follow(cx);
    let stays = |cx: &mut VisualTestContext| {
        let ws = view.clone();
        let stays = cx.update(|window, cx| dr_shell::workspace::phone::back(&ws, window, cx));
        pump(cx);
        stays
    };
    assert!(stays(cx));
    assert_eq!(front(&view, cx), chapter);
    assert!(!stays(cx));

    // Another way to another page: that way back is over.
    follow(cx);
    let target = Target::from_key(chapter.as_deref().unwrap()).unwrap();
    view.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
    pump(cx);
    let target = Target::from_key(person.as_deref().unwrap()).unwrap();
    view.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
    pump(cx);
    assert!(seen(cx, "phone-back-along-name").is_none());
}

/// The page with the name was closed meanwhile: it comes back, made anew,
/// where it was read.
#[gpui::test]
fn a_page_closed_meanwhile_comes_back_where_it_was(cx: &mut TestAppContext) {
    let e = env();
    // The name again, far down the text.
    let mut paragraphs = vec![json!({"text": FIRST})];
    for i in 0..60 {
        let text = if i == 30 {
            "王胡没有来。"
        } else {
            "雨还在下，灯一直亮着，谁也没有先走。门外的脚步声近了又远，桌上的茶早就凉透。"
        };
        paragraphs.push(json!({"text": text}));
    }
    let second = id_of(&call_as(
        &Actor::User,
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "tpl-chapter", "title": "恋爱的悲剧"}),
    ));
    call_as(
        &Actor::Mirror,
        &e.ws,
        "module.set_prose",
        json!({"book": e.book, "owner": second, "module": "mod-prose", "paragraphs": paragraphs}),
    );
    let (view, cx) = open(cx, &e);
    let target = Target::from_key(&format!("entry:{second}")).unwrap();
    until(cx, "the second chapter", |cx| {
        view.read_with(cx, |ws, _| ws.book.exists(&target))
    });
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::PREVIEW, cx));
    until(cx, "its body", |cx| {
        prose(&view, cx).is_some_and(|p| p.read_with(cx, |p, _| p.place().is_some()))
    });
    let names = |cx: &mut VisualTestContext| {
        body(&view, cx).read_with(cx, |p, _| {
            p.painted_group("links")
                .iter()
                .map(|l| l.boxes[0])
                .collect::<Vec<_>>()
        })
    };
    for _ in 0..12 {
        if names(cx).iter().any(|b| b.top() > px(200.0)) && scrolled(&view, cx) > 400.0 {
            break;
        }
        pan(cx, -380.0);
    }
    let (read, name) = (scrolled(&view, cx), names(cx)[0]);
    assert!(read > 400.0, "{read}");
    wait(cx);
    tap(cx, name.center());
    let person = Some(format!("entry:{}", e.person));
    until(cx, "the person's page", |cx| front(&view, cx) == person);
    wait(cx);
    view.update(cx, |ws, cx| {
        let tabs = ws.nav.tabs();
        let index = tabs.iter().position(|t| t.contains(&target)).unwrap();
        ws.nav.close(index);
        cx.notify();
    });
    until(cx, "its page is gone", |cx| {
        view.read_with(cx, |ws, _| !ws.editors.contains_key(&target.key()))
    });
    press(cx, "phone-back-along-name");
    until(cx, "the name where it was", |cx| {
        front(&view, cx) == Some(target.key())
            && prose(&view, cx).is_some()
            && names(cx)
                .first()
                .is_some_and(|b| (b.top() - name.top()).abs() < px(1.0))
    });
}

/// × is there as a page opens, goes as it is read on, comes as a finger
/// brings it back down, and closes it.
#[gpui::test]
fn the_close_button_comes_as_the_page_is_brought_back(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let close = seen(cx, "phone-close-page").expect("×");
    assert!(close.right() <= px(W - 8.0) && close.top() >= px(0.0));
    pan(cx, -300.0);
    assert!(seen(cx, "phone-close-page").is_none(), "read on");
    pan(cx, 60.0);
    assert!(seen(cx, "phone-close-page").is_some(), "brought back");
    // Nothing over the text while it is written.
    let at = on_char(&view, cx, 2 + FIRST.chars().count() * 3);
    tap(cx, at);
    assert!(writing(&view, cx));
    assert!(seen(cx, "phone-close-page").is_none());
    press(cx, "phone-keys-hide");
    wait(cx);

    // Closed after a name was followed from it, a page gives way to the one
    // the name was in.
    pan(cx, 700.0);
    let chapter = front(&view, cx);
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    let person = Some(format!("entry:{}", e.person));
    until(cx, "the person's page", |cx| front(&view, cx) == person);
    press(cx, "phone-close-page");
    assert_eq!(front(&view, cx), chapter);
    assert!(seen(cx, "phone-back-along-name").is_none());
    wait(cx);
    press(cx, "phone-close-page");
    assert!(view.read_with(cx, |ws, _| ws.nav.tabs().is_empty()));
    assert!(seen(cx, "phone-close-page").is_none(), "Project Home stays");
}

/// A comment on a page of its own is written in on it, with the row over the
/// keyboard and the comment over the row.
#[gpui::test]
fn a_comment_written_on_its_page_has_the_row_too(cx: &mut TestAppContext) {
    let e = env();
    let comment = id_of(&call_as(
        &Actor::User,
        &e.ws,
        "comment.create",
        json!({"book": e.book, "target": {"kind": "entry", "id": e.chapter}, "body": "写得太快"}),
    ));
    let (view, cx) = open(cx, &e);
    view.update_in(cx, |ws, window, cx| {
        ws.right.panes.reveal(RightTab::Review);
        ws.stand_at(Stand::SideFull(Side::Right), window, cx);
    });
    let open: &'static str = format!("review-primary-card-page-{comment}").leak();
    until(cx, "the comment's card", |cx| seen(cx, open).is_some());
    press(cx, open);
    until(cx, "the comment's page", |cx| {
        seen(cx, "review-page").is_some()
    });
    assert!(seen(cx, "phone-keys").is_none());
    let words: &'static str = format!("review-primary-card-body-{comment}").leak();
    let words = seen(cx, words).expect("its words").center();
    tap(cx, words);
    keyboard(cx, KEYBOARD);
    let row = seen(cx, "phone-keys").expect("the row");
    let field = seen(cx, "review-sheet-editor").expect("the comment is written in");
    assert_eq!(row.bottom(), px(H - KEYBOARD - 8.0));
    assert!(field.bottom() <= row.top(), "{field:?} {row:?}");
    assert!(seen(cx, "phone-keys-immerse").is_none());
    press(cx, "phone-keys-formats");
    assert!(seen(cx, "phone-keys-format-bold").is_some());
    assert!(
        seen(cx, "review-sheet-editor").is_some(),
        "a press on the row does not end it"
    );
    press(cx, "phone-keys-back");
    press(cx, "phone-keys-hide");
    keyboard(cx, 0.0);
    assert!(seen(cx, "phone-keys").is_none());
}

/// A comment's words tapped in the right column are written in there: the
/// column is no wider for it, the field is over the keyboard and its row, and
/// a tap in the field leaves the keyboard up.
#[gpui::test]
fn a_comment_tapped_in_the_list_is_written_in_there(cx: &mut TestAppContext) {
    let e = env();
    let comment = id_of(&call_as(
        &Actor::User,
        &e.ws,
        "comment.create",
        json!({"book": e.book, "target": {"kind": "entry", "id": e.chapter}, "body": "写得太快"}),
    ));
    let (view, cx) = open(cx, &e);
    let right = Stand::Side(Side::Right);
    view.update_in(cx, |ws, window, cx| {
        ws.right.panes.reveal(RightTab::Review);
        ws.stand_at(right, window, cx);
    });
    let words: &'static str = format!("review-primary-card-body-{comment}").leak();
    until(cx, "the comment's card", |cx| seen(cx, words).is_some());
    let at = seen(cx, words).unwrap();
    assert!(at.left() > px(20.0), "beside the page: {at:?}");
    tap(cx, at.center());
    // From the first frame with it the list has all the room over the
    // keyboard: for a few it had none, and nothing was drawn.
    cx.update(|window, cx| {
        cx.set_global(StandInKeyboard(KEYBOARD));
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let list = cx.debug_bounds("review-primary-list").expect("the list");
    assert!(list.size.height > px(300.0), "{list:?}");
    keyboard(cx, KEYBOARD);
    let field = seen(cx, "review-sheet-editor").expect("the comment is written in");
    let row = seen(cx, "phone-keys").expect("the row over the keyboard");
    assert!(field.bottom() <= row.top(), "{field:?} {row:?}");
    assert!(keyboard_stays(&view, cx));
    // Away from the first: two taps on one spot select its word.
    tap(cx, field.center() + point(px(40.0), px(0.0)));
    assert!(seen(cx, "review-sheet-editor").is_some());
    assert!(keyboard_stays(&view, cx));
    assert_eq!(view.read_with(cx, |ws, cx| ws.stand(cx)), right);
    // Let go, it is there to be read, and the column is as it was.
    press(cx, "phone-keys-hide");
    keyboard(cx, 0.0);
    assert!(seen(cx, "review-sheet-editor").is_none());
    assert_eq!(view.read_with(cx, |ws, cx| ws.stand(cx)), right);
    assert_eq!(seen(cx, words), Some(at));
}

/// A long name breaks its line before ×.
#[gpui::test]
fn a_long_name_keeps_clear_of_the_close_button(cx: &mut TestAppContext) {
    let e = env();
    let long = id_of(&call_as(
        &Actor::User,
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "tpl-chapter",
            "title": "一个长得在手机上一行放不下、两行也未必放得下的条目名字"}),
    ));
    let (view, cx) = open(cx, &e);
    show(&view, cx, &long);
    until(cx, "its title", |cx| {
        seen(cx, "v3-entry-title").is_some_and(|title| title.size.height > px(50.0))
    });
    let title = seen(cx, "v3-entry-title").unwrap();
    let close = seen(cx, "phone-close-page").expect("×");
    assert!(title.right() <= close.left(), "{title:?} {close:?}");
}
