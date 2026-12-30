//! The editor view on a real workspace: typing persists through the session,
//! Markdown turns into marks, an Agent's command shows up, chapters switch,
//! TODO markers are found, settings apply.

use dr_editor::{ChapterEditor, ChapterEditorEvent, EditorSettings};
use dr_store::Library;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Entity, EntityInputHandler, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
}

fn out(ws: &Workspace, actor: &Actor, name: &str, input: Value) -> Value {
    ws.call(actor, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn env() -> Env {
    env_with(None)
}

/// A library that refuses to store while `faults` is above zero (a full
/// disk).
fn env_with(faults: Option<Arc<AtomicUsize>>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let mut options = library_options("test");
    options.append_faults = faults;
    let lib = Library::open(dir.path(), options).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = out(
        &ws,
        &Actor::User,
        "project.create",
        json!({"name": "编辑器"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Env {
        _dir: dir,
        ws,
        book,
    }
}

fn chapter(e: &Env, title: &str, text: &str) -> String {
    let id = out(
        &e.ws,
        &Actor::User,
        "entry.create", json!({"book": e.book, "parent": dr_testkit::seed::acceptance::novel_root(&e.ws, &e.book, "tpl-manuscript"), "template": "tpl-chapter", "title": title, "bodies": {"mod-prose": text}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    format!("body:{id}/mod-prose")
}

/// The paragraphs as F3 reads them (what search, export and the Agent see).
fn stored(e: &Env, doc: &str) -> Vec<String> {
    out(&e.ws, &Actor::User, "prose.read", json!({"doc": doc}))["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["text"].as_str().unwrap().to_owned())
        .collect()
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    e: &Env,
    doc: &str,
) -> (Entity<ChapterEditor>, &'a mut VisualTestContext) {
    let ws = e.ws.clone();
    let book = e.book.clone();
    let doc = doc.to_owned();
    // F2 and F3 write and deliver events on their own threads.
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(move |window, cx| {
        ChapterEditor::open(ws, &book, &doc, EditorSettings::default(), window, cx).unwrap()
    });
    cx.run_until_parked();
    (view, cx)
}

/// Runs the app until `done` holds (the holder threads deliver in their own
/// time), at most five seconds.
fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if done(cx) || Instant::now() > deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn type_text(view: &Entity<ChapterEditor>, cx: &mut VisualTestContext, text: &str) {
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    for c in text.chars() {
        let s = c.to_string();
        editor.update_in(cx, |editor, window, cx| {
            editor.replace_text_in_range(None, &s, window, cx)
        });
    }
    cx.run_until_parked();
}

fn caret_at(view: &Entity<ChapterEditor>, cx: &mut VisualTestContext, at: usize) {
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    editor.update_in(cx, |editor, window, cx| {
        editor.select(0, at..at, window, cx)
    });
}

/// Like every editor Drifting builds (`dr_editor::editor_options`): each
/// edit drawn at once on macOS, GPUI's own timing elsewhere.
#[gpui::test]
fn the_chapter_draws_each_edit_at_once_on_macos_only(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "雨夜。");
    let (view, cx) = open(cx, &e, &doc);
    let options = view.read_with(cx, |v, cx| v.editor().read(cx).options().clone());
    assert_eq!(options.present_now, cfg!(target_os = "macos"));
    assert_eq!(
        options.cursor_blink,
        dr_editor::editor_options().cursor_blink
    );
}

#[gpui::test]
fn typing_persists_through_the_workspace(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "雨夜。");
    let (view, cx) = open(cx, &e, &doc);
    caret_at(&view, cx, 3);
    type_text(&view, cx, "钟停了。");
    assert_eq!(stored(&e, &doc), ["雨夜。钟停了。"]);
    // Search sees it once F2 has indexed the open document (it catches up
    // in the background; the quit hook makes it now).
    e.ws.before_quit();
    e.ws.library().rebuild_stale_indexes().unwrap();
    let hits = e.ws.library().search(Some(&e.book), "钟停了", 10).unwrap();
    assert!(
        hits.iter()
            .any(|h| h.doc_id == doc && h.snippet.contains("钟停了")),
        "{hits:?}"
    );
}

#[gpui::test]
fn markdown_after_a_chinese_character_becomes_bold(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "");
    let (view, cx) = open(cx, &e, &doc);
    type_text(&view, cx, "他把**吸铁石**拍在桌上");
    assert_eq!(stored(&e, &doc), ["他把吸铁石拍在桌上"]);
    let read = out(&e.ws, &Actor::User, "prose.read", json!({"doc": doc}));
    let text = view.read_with(cx, |v, cx| v.plain_text(cx));
    assert_eq!(text, "他把吸铁石拍在桌上\n");
    let marks = view.read_with(cx, |v, cx| {
        let editor = v.editor().read(cx);
        let doc = &editor.book().chapters[0].doc;
        (
            doc.range_has_mark(2..5, "bold"),
            doc.range_has_mark(5..9, "bold"),
        )
    });
    assert_eq!(marks, (true, false), "only 吸铁石 is bold: {read}");
    // Undo the typing after the rule, then the rule itself: the literal
    // Markdown comes back.
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    for _ in 0..8 {
        editor.update_in(cx, |editor, window, cx| editor.undo(window, cx));
        if view.read_with(cx, |v, cx| v.plain_text(cx)).contains("**") {
            break;
        }
    }
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |v, cx| v.plain_text(cx))
            .starts_with("他把**吸铁石**"),
        "{}",
        view.read_with(cx, |v, cx| v.plain_text(cx))
    );
}

#[gpui::test]
fn headings_from_markdown(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "");
    let (view, cx) = open(cx, &e, &doc);
    type_text(&view, cx, "## 钟楼");
    let read = out(&e.ws, &Actor::User, "prose.read", json!({"doc": doc}));
    assert_eq!(read["paragraphs"][0]["text"], "钟楼");
    assert_eq!(read["paragraphs"][0]["heading"], 2, "{read}");
}

#[gpui::test]
fn an_agents_command_shows_up_in_the_open_editor(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "开头。");
    let (view, cx) = open(cx, &e, &doc);
    caret_at(&view, cx, 0);
    type_text(&view, cx, "作者");
    out(
        &e.ws,
        &Actor::agent("s", 1, "c"),
        "prose.replace",
        json!({"doc": doc, "find": "开头", "replace": "起首"}),
    );
    wait_for(cx, |cx| {
        view.read_with(cx, |v, cx| v.plain_text(cx)) == "作者起首。\n"
    });
    assert_eq!(view.read_with(cx, |v, cx| v.plain_text(cx)), "作者起首。\n");
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    editor.update_in(cx, |editor, window, cx| editor.undo(window, cx));
    cx.run_until_parked();
    assert_eq!(
        stored(&e, &doc),
        ["起首。"],
        "the author's text undone, the Agent's kept"
    );
}

/// Someone else's commit can be in the document before the editor has heard
/// of it: what the author types meanwhile goes in after what they typed
/// before it, not where that place was in the text on screen.
#[gpui::test]
fn typing_while_others_write_keeps_its_order(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "开头。中间。结尾。");
    let (view, cx) = open(cx, &e, &doc);
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    let put = |cx: &mut VisualTestContext, text: &str| {
        editor.update_in(cx, |e, window, cx| {
            e.replace_text_in_range(None, text, window, cx)
        });
    };
    let agent = |find: &str, replace: &str| {
        out(
            &e.ws,
            &Actor::agent("s", 1, "c"),
            "prose.replace",
            json!({"doc": doc, "find": find, "replace": replace}),
        );
    };
    let head = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.selection().head);
    caret_at(&view, cx, 6);
    // `agent` returns once its commit is in; the editor hears of it only
    // when the app next runs, so each letter below meets one it has not
    // seen.
    put(cx, "雨");
    agent("开头", "很长很长的开头");
    put(cx, "夜");
    agent("很长很长的开头", "起首");
    put(cx, "里");
    agent("结尾", "尾声");
    put(cx, "，");
    assert_eq!(head(cx), "起首。中间。雨夜里，".chars().count());
    wait_for(cx, |cx| {
        view.read_with(cx, |v, cx| v.plain_text(cx)) == "起首。中间。雨夜里，尾声。\n"
    });
    assert_eq!(stored(&e, &doc), ["起首。中间。雨夜里，尾声。"]);
    assert_eq!(
        view.read_with(cx, |v, cx| v.plain_text(cx)),
        "起首。中间。雨夜里，尾声。\n"
    );
    assert_eq!(head(cx), "起首。中间。雨夜里，".chars().count());
    // A selection the edit leaves alone moves with its text (Backspace over
    // it takes what it showed).
    editor.update_in(cx, |e, window, cx| e.select(0, 3..6, window, cx));
    agent("起首", "开头");
    agent("开头", "最初的开头");
    editor.update_in(cx, |e, window, cx| e.press_backspace(window, cx));
    cx.run_until_parked();
    assert_eq!(stored(&e, &doc), ["最初的开头。雨夜里，尾声。"]);
}

/// Nothing can be stored: what is typed is not taken, and the caret stays
/// where the author left it, in the middle of the chapter as at its end.
/// Once there is room again the author goes on from there, and what the
/// document did take is undone like anything else.
#[gpui::test]
fn a_full_disk_leaves_the_caret_where_it_is(cx: &mut TestAppContext) {
    let faults = Arc::new(AtomicUsize::new(0));
    let e = env_with(Some(faults.clone()));
    let doc = chapter(&e, "第一章", "雨夜。\n钟停了。");
    let (view, cx) = open(cx, &e, &doc);
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    let head = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.selection().head);
    let text = |cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.plain_text(cx));
    caret_at(&view, cx, 5);
    faults.store(usize::MAX, Ordering::Relaxed);
    // The first letter is in the document and waits to be stored; the ones
    // after it are refused.
    type_text(&view, cx, "大");
    assert_eq!((text(cx).as_str(), head(cx)), ("雨夜。\n钟大停了。\n", 6));
    type_text(&view, cx, "钟");
    assert_eq!((text(cx).as_str(), head(cx)), ("雨夜。\n钟大停了。\n", 6));
    editor.update_in(cx, |e, window, cx| e.press_backspace(window, cx));
    assert_eq!((text(cx).as_str(), head(cx)), ("雨夜。\n钟大停了。\n", 6));
    // Undo waits for room like everything else, and is not used up by asking.
    for _ in 0..3 {
        editor.update_in(cx, |e, window, cx| e.undo(window, cx));
        assert_eq!((text(cx).as_str(), head(cx)), ("雨夜。\n钟大停了。\n", 6));
    }
    faults.store(0, Ordering::Relaxed);
    type_text(&view, cx, "声");
    assert_eq!(stored(&e, &doc), ["雨夜。", "钟大声停了。"]);
    for _ in 0..3 {
        editor.update_in(cx, |e, window, cx| e.undo(window, cx));
    }
    cx.run_until_parked();
    assert_eq!(stored(&e, &doc), ["雨夜。", "钟停了。"]);
}

/// Other programs put an object's placeholder in the plain text where a
/// picture was: it is left out, and everything around it comes in.
#[gpui::test]
fn a_pasted_object_placeholder_is_left_out(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "要被盖住的一句话");
    let (view, cx) = open(cx, &e, &doc);
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    let paste = |cx: &mut VisualTestContext, text: &str| {
        editor.update_in(cx, |e, window, cx| e.paste_text(text, window, cx));
        cx.run_until_parked();
    };
    editor.update_in(cx, |e, window, cx| e.select(0, 0..8, window, cx));
    // Nothing but a picture: nothing to paste, and the selection stays.
    paste(cx, "\u{FFFC}");
    paste(cx, "\u{FFFC}\n");
    assert_eq!(stored(&e, &doc), ["要被盖住的一句话"]);
    paste(cx, "第一行\n新一段前半\u{FFFC}新一段后半\n第三行");
    assert_eq!(
        stored(&e, &doc),
        ["第一行", "新一段前半新一段后半", "第三行"]
    );
    editor.update_in(cx, |e, window, cx| e.undo(window, cx));
    cx.run_until_parked();
    assert_eq!(stored(&e, &doc), ["要被盖住的一句话"]);
}

/// One chapter open twice (beside the whole-book view, or in both halves of
/// a split): each takes back what was written in it, and never what the
/// other took back.
#[gpui::test]
fn two_editors_on_one_chapter_undo_their_own(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "第一章", "一。\n二。");
    let (left, cx) = open(cx, &e, &doc);
    let (ws, book, id) = (e.ws.clone(), e.book.clone(), doc.clone());
    let right = cx.update(|window, cx| {
        cx.new(|cx| {
            ChapterEditor::open(ws, &book, &id, EditorSettings::default(), window, cx).unwrap()
        })
    });
    let undo = |view: &Entity<ChapterEditor>, cx: &mut VisualTestContext| {
        let editor = view.read_with(cx, |v, _| v.editor().clone());
        editor.update_in(cx, |e, window, cx| e.undo(window, cx));
        cx.run_until_parked();
    };
    let write = |view: &Entity<ChapterEditor>, cx: &mut VisualTestContext, at, text: &str| {
        caret_at(view, cx, at);
        let editor = view.read_with(cx, |v, _| v.editor().clone());
        editor.update_in(cx, |e, window, cx| {
            e.replace_text_in_range(None, text, window, cx)
        });
        cx.run_until_parked();
        // The next is a step of its own.
        cx.executor().advance_clock(Duration::from_millis(600));
    };
    write(&left, cx, 0, "左一");
    write(&right, cx, 5, "右一");
    write(&left, cx, 2, "左二");
    write(&right, cx, 9, "右二");
    assert_eq!(stored(&e, &doc), ["左一左二一。", "右一右二二。"]);
    undo(&left, cx);
    assert_eq!(stored(&e, &doc), ["左一一。", "右一右二二。"]);
    undo(&right, cx);
    assert_eq!(stored(&e, &doc), ["左一一。", "右一二。"]);
    undo(&right, cx);
    undo(&right, cx);
    assert_eq!(stored(&e, &doc), ["左一一。", "二。"]);
    undo(&left, cx);
    undo(&left, cx);
    assert_eq!(stored(&e, &doc), ["一。", "二。"]);
    let editor = right.read_with(cx, |v, _| v.editor().clone());
    editor.update_in(cx, |e, window, cx| e.redo(window, cx));
    cx.run_until_parked();
    assert_eq!(stored(&e, &doc), ["一。", "右一二。"]);
}

#[gpui::test]
fn chapters_switch_and_todo_markers_are_found(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "正文。");
    let two = chapter(&e, "二", "TODO 查钟楼的年代\n别的");
    let (view, cx) = open(cx, &e, &one);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let seen = seen.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &ChapterEditorEvent, _| {
                seen.borrow_mut().push(event.clone());
            })
            .detach();
        });
    }
    assert!(view.read_with(cx, |v, _| v.todo_markers().is_empty()));
    view.update_in(cx, |v, window, cx| v.switch_to(&two, window, cx).unwrap());
    cx.run_until_parked();
    let todos = view.read_with(cx, |v, _| v.todo_markers().to_vec());
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].task, "查钟楼的年代");
    assert!(todos[0].block.is_some());
    assert!(
        seen.borrow()
            .iter()
            .any(|e| matches!(e, ChapterEditorEvent::TodoMarkers(t) if t.len() == 1))
    );
    // Typing in the new chapter goes to the new document.
    caret_at(&view, cx, 0);
    type_text(&view, cx, "待办：");
    assert_eq!(stored(&e, &two)[0], "待办：TODO 查钟楼的年代");
    assert_eq!(stored(&e, &one), ["正文。"]);
}

#[gpui::test]
fn settings_change_the_editor_style(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "一", "正文。");
    let (view, cx) = open(cx, &e, &doc);
    let settings = EditorSettings::from_values(|k| match k {
        dr_editor::settings::FONT_SIZE => Some(json!(20)),
        dr_editor::settings::PAGE_WIDTH => Some(json!(900)),
        _ => None,
    });
    view.update(cx, |v, cx| v.set_settings(settings, cx));
    let style = view.read_with(cx, |v, cx| v.editor().read(cx).style().clone());
    assert_eq!(style.body_size, gpui::px(20.0));
    assert_eq!(style.max_width, gpui::px(900.0));
}
