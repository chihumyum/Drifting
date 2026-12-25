//! An entry's page on a phone (docs/rust-rewrite/phone.md), under a finger:
//! what a tap, a pan and a held finger do to its text; the row over the
//! keyboard; a name's card; and that nothing of the page is wider than the
//! window. The real workspace, page and editors on GPUI's test platform,
//! with raw touches its own recognizer reads.

use std::time::{Duration, Instant};

use dr_editor::ChapterEditor;
use dr_shell::nav::{Open, Target};
use dr_shell::settings::registry;
use dr_shell::workspace::phone::stand::Stand;
use dr_shell::workspace::{RightTab, Side};
use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace as Shell};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Bounds, Entity, Focusable as _, Pixels, PlatformInput, Point, TestAppContext, TouchEvent,
    TouchId, TouchPhase, VisualTestContext, point, px, size,
};
use gpui_prose::ProseEditor;
use gpui_prose::text::BlockKind;
use serde_json::{Value, json};

const W: f32 = 393.0;
const H: f32 = 852.0;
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
    for tool in [
        "phone-keys-formats",
        "phone-keys-undo",
        "phone-keys-comment",
        "phone-keys-agent",
        "phone-keys-immerse",
        "phone-keys-hide",
    ] {
        let button = seen(cx, tool).unwrap_or_else(|| panic!("{tool} is drawn"));
        assert!(button.size.height >= px(42.0) && button.size.width >= px(42.0));
        assert!(row.left() <= button.left() && button.right() <= row.right());
    }

    // It leaves the caret: the formats act where it is, and undo.
    press(cx, "phone-keys-formats");
    press(cx, "phone-keys-format-1");
    assert_eq!(first_kind(&view, cx), BlockKind::H2);
    assert!(writing(&view, cx), "the text keeps the keyboard");
    press(cx, "phone-keys-format-1");
    assert_eq!(first_kind(&view, cx), BlockKind::Body, "again: off");
    press(cx, "phone-keys-format-0");
    press(cx, "phone-keys-back");
    press(cx, "phone-keys-undo");
    assert_eq!(first_kind(&view, cx), BlockKind::Body);

    press(cx, "phone-keys-hide");
    assert!(!writing(&view, cx));
    assert!(seen(cx, "phone-keys").is_none());
    assert!(seen(cx, "phone-foot").is_some());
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

#[gpui::test]
fn a_name_has_its_card_until_the_author_writes(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let name = on_char(&view, cx, at_word("王胡"));
    tap(cx, name);
    let card = seen(cx, "dr-editor-phone-card-card").expect("the name's card");
    assert_eq!((card.left(), card.right()), (px(8.0), px(W - 8.0)));
    assert!(!writing(&view, cx));
    // A tap off it puts it away and does nothing to the text.
    tap(cx, point(px(200.0), px(60.0)));
    assert!(seen(cx, "dr-editor-phone-card-card").is_none());
    assert!(!writing(&view, cx));

    // Writing, the name is text like the rest; held, it still has its card.
    let plain = on_char(&view, cx, 2);
    tap(cx, plain);
    cx.executor().advance_clock(Duration::from_secs(1));
    tap(cx, name);
    assert!(seen(cx, "dr-editor-phone-card-card").is_none());
    assert!(writing(&view, cx));
    press(cx, "phone-keys-hide");
    hold(cx, name);
    assert!(seen(cx, "dr-editor-phone-card-card").is_some());
    assert_eq!(selected(&view, cx), "");

    press(cx, "dr-editor-phone-card-open");
    until(cx, "the person's page", |cx| {
        view.read_with(cx, |ws, _| {
            ws.nav.current().map(Target::key) == Some(format!("entry:{}", e.person))
        })
    });
    assert!(seen(cx, "dr-editor-phone-card-card").is_none());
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
    press(cx, "phone-keys-format-3");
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
    assert!(seen(cx, "phone-keys").is_none(), "one thing at the foot");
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
