//! The chapter page's head and end on GPUI's test platform, around a real
//! editor on a real workspace: the title hands the caret to the text and is
//! stored when left, Esc and an empty title put the stored one back, the
//! synopsis is stored when left, the end draws only the room under the text
//! (and an empty page's hint), a chapter just made opens with its title
//! taking the caret, selected; an idea's page stores its title and synopsis
//! the same way.

use std::time::{Duration, Instant};

use dr_editor::{ChapterEditor, EditorSettings, SessionSource};
use dr_shell::pages::{PageEditorRef, PageHost};
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_store::Library;
use dr_ui::Appearance;
use dr_view_page::{Chrome, page_views};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Entity, EntityInputHandler as _, Focusable as _, TestAppContext, VisualTestContext, WeakEntity,
    px, size,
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
    let book = out(&ws, "project.create", json!({"name": "页面"}))["id"]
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
        "entry.create", json!({"book": e.book, "parent": dr_testkit::seed::acceptance::novel_root(&e.ws, &e.book, "tpl-manuscript"), "template": "tpl-chapter", "title": title, "bodies": {"mod-prose": text}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    format!("body:{id}/mod-prose")
}

fn chapters(e: &Env) -> Vec<Value> {
    dr_testkit::seed::acceptance::entries_by_template(&e.ws, &e.book, "tpl-chapter")
        .into_iter()
        .map(|mut entry| {
            let fields = entry["fields"]["mod-fields"].clone();
            entry["summary"] = fields["summary"].clone();
            entry["status"] = fields["status"].clone();
            entry
        })
        .collect()
}

fn titles(e: &Env) -> Vec<String> {
    chapters(e)
        .iter()
        .map(|c| c["title"].as_str().unwrap().to_owned())
        .collect()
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

/// The shell's globals (strings, settings, keys), then `doc` in an editor
/// with the page's chrome on it, drawn once.
fn open(cx: &mut TestAppContext, e: &Env, doc: &str) -> (Entity<ChapterEditor>, VisualTestContext) {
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
    let (ws, book, doc) = (e.ws.clone(), e.book.clone(), doc.to_owned());
    let source = SessionSource::open(&ws, &doc).unwrap();
    let window = cx.add_window(|window, cx| {
        let mut editor = ChapterEditor::with_session(
            ws.clone(),
            &book,
            &doc,
            source,
            EditorSettings::default(),
            window,
            cx,
        );
        let host = PageHost {
            workspace: WeakEntity::new_invalid(),
            library: ws,
            book,
            editor: PageEditorRef::Doc(cx.entity().downgrade()),
        };
        let snapshot =
            std::rc::Rc::new(dr_shell::book::Book::load(&host.library, &host.book).unwrap());
        editor.set_chrome(
            Some(std::rc::Rc::new(Chrome::with_book(host, snapshot))),
            cx,
        );
        editor
    });
    let view = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    // GPUI reports focus changes (and so blurs) only in an active window.
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(900.), px(900.)));
    draw(&mut vcx);
    (view, vcx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// Until `done` holds: the workspace writes on its own threads.
fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        draw(cx);
        if done(cx) || Instant::now() > deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn type_into(field: &Entity<dr_ui::input::TextArea>, text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    draw(cx);
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.select_all_text(cx);
            f.replace_text_in_range(None, text, window, cx);
        });
    });
    draw(cx);
}

#[gpui::test]
fn the_title_hands_the_caret_to_the_text_and_is_stored_when_left(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "雨夜", "他把吸铁石拍在桌上。");
    let (view, mut cx) = open(cx, &e, &doc);
    let (head, _) = cx
        .update(|_, cx| page_views(&doc, cx))
        .expect("the page was drawn");
    let title = head.read_with(&cx, |h, _| h.title().clone());
    assert_eq!(title.read_with(&cx, |f, _| f.text()), "雨夜");
    type_into(&title, "夜雨", &mut cx);
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    // The text has the keyboard now; leaving the field stored the title.
    let editor = view.read_with(&cx, |v, _| v.editor().clone());
    assert!(cx.update(|window, cx| editor.focus_handle(cx).is_focused(window)));
    wait_for(&mut cx, |_| titles(&e) == ["夜雨"]);
    assert_eq!(titles(&e), ["夜雨"]);
}

#[gpui::test]
fn esc_and_an_empty_title_put_the_stored_one_back(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "雨夜", "他把吸铁石拍在桌上。");
    let (_, mut cx) = open(cx, &e, &doc);
    let (head, _) = cx.update(|_, cx| page_views(&doc, cx)).unwrap();
    let title = head.read_with(&cx, |h, _| h.title().clone());
    type_into(&title, "别的名字", &mut cx);
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert_eq!(title.read_with(&cx, |f, _| f.text()), "雨夜");
    // Cleared and left: nothing is stored, the field shows the title again.
    type_into(&title, "", &mut cx);
    cx.update(|window, cx| window.blur(cx));
    wait_for(&mut cx, |cx| title.read_with(cx, |f, _| f.text()) == "雨夜");
    assert_eq!(title.read_with(&cx, |f, _| f.text()), "雨夜");
    assert_eq!(titles(&e), ["雨夜"]);
}

#[gpui::test]
fn the_synopsis_is_stored_when_left(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "雨夜", "他把吸铁石拍在桌上。");
    let (_, mut cx) = open(cx, &e, &doc);
    let (head, _) = cx.update(|_, cx| page_views(&doc, cx)).unwrap();
    let synopsis = head.read_with(&cx, |h, _| h.synopsis().clone());
    type_into(&synopsis, "码头上的第一夜。", &mut cx);
    cx.update(|window, cx| window.blur(cx));
    let summary = |e: &Env| {
        chapters(e)[0]["summary"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    wait_for(&mut cx, |_| summary(&e) == "码头上的第一夜。");
    assert_eq!(summary(&e), "码头上的第一夜。");
}

/// Where the end of `doc`'s page was drawn.
fn end_bounds(cx: &mut VisualTestContext, doc: &str) -> gpui::Bounds<gpui::Pixels> {
    let selector: &'static str = Box::leak(format!("page-end-{doc}").into_boxed_str());
    cx.debug_bounds(selector).expect("the page's end is drawn")
}

/// The chapter-end mark, its actions (kernel-v5 §15, item 34), and the lonely
/// empty-page shortcut table (2026-12-02) are gone: under written or empty
/// chapters there is only the page's bottom padding.
#[gpui::test]
fn the_end_draws_only_the_room_under_the_text(cx: &mut TestAppContext) {
    let e = env();
    let written = chapter(&e, "雨夜", "他把吸铁石拍在桌上。");
    let empty = chapter(&e, "天明", "");
    let (_, mut cx) = open(cx, &e, &written);
    let room = px(dr_ui::tokens::page::BOTTOM);
    assert_eq!(end_bounds(&mut cx, &written).size.height, room);

    let mut app = cx.cx.clone();
    let (_, mut cx2) = open(&mut app, &e, &empty);
    assert_eq!(end_bounds(&mut cx2, &empty).size.height, room);
}

/// A chapter just made (any create row calls `focus_new_title`) opens with
/// its title holding the caret, all of it selected.
#[gpui::test]
fn a_chapter_just_made_opens_with_its_title_selected(cx: &mut TestAppContext) {
    let e = env();
    chapter(&e, "雨夜", "他把吸铁石拍在桌上。");
    let new_doc = chapter(&e, "新章节", "");
    cx.update(|cx| dr_view_page::focus_new_title(new_doc.clone(), cx));
    let (_, mut cx) = open(cx, &e, &new_doc);
    let (head, _) = cx.update(|_, cx| page_views(&new_doc, cx)).unwrap();
    let title = head.read_with(&cx, |h, _| h.title().clone());
    draw(&mut cx);
    assert!(cx.update(|window, cx| title.focus_handle(cx).is_focused(window)));
    let (selection, len) = title.read_with(&cx, |f, _| (f.composer().selection(), f.text().len()));
    assert_eq!(selection, 0..len);
    assert_eq!(titles(&e), ["雨夜", "新章节"]);
}

#[gpui::test]
fn an_idea_page_stores_its_title_and_synopsis(cx: &mut TestAppContext) {
    let e = env();
    let id = dr_testkit::seed::acceptance::novel_entry(
        &e.ws,
        &e.book,
        "tpl-idea",
        "灯塔",
        Some("雾里有人敲钟。"),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let doc = format!("body:{id}/mod-prose");
    let (_, mut cx) = open(cx, &e, &doc);
    let (head, _) = cx
        .update(|_, cx| page_views(&doc, cx))
        .expect("an idea has a head");
    let (title, synopsis) = head.read_with(&cx, |h, _| (h.title().clone(), h.synopsis().clone()));
    assert_eq!(title.read_with(&cx, |f, _| f.text()), "灯塔");
    type_into(&title, "雾中灯塔", &mut cx);
    type_into(&synopsis, "守灯人的最后一夜。", &mut cx);
    cx.update(|window, cx| window.blur(cx));
    let idea = |e: &Env| {
        let mut entry = out(&e.ws, "entry.get", json!({"book":e.book,"id":id}));
        entry["summary"] = entry["fields"]["mod-fields"]["summary"].clone();
        entry
    };
    wait_for(&mut cx, |_| {
        let i = idea(&e);
        i["title"] == "雾中灯塔" && i["summary"] == "守灯人的最后一夜。"
    });
    let i = idea(&e);
    assert_eq!(i["title"], "雾中灯塔");
    assert_eq!(i["summary"], "守灯人的最后一夜。");
}

/// A picture there is no room for in the account is not called one that does
/// not open: the sync has said why it did not come in (Y-r2d-8).
#[gpui::test]
fn a_picture_without_room_is_not_called_a_broken_one(cx: &mut TestAppContext) {
    use dr_editor::links::Refused;
    use dr_testkit::media::png;
    let e = env();
    let doc = chapter(&e, "雾起", "正文");
    let (view, mut cx) = open(cx, &e, &doc);
    let cx = &mut cx;
    let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = said.clone();
    cx.update(|_, cx| {
        dr_view_page::init(cx);
        dr_editor::links::set_clipboard_refusal(cx, move |what, _| seen.borrow_mut().push(what));
    });
    let (picture, broken) = (e._dir.path().join("灯塔.png"), e._dir.path().join("坏.png"));
    std::fs::write(&picture, png(8, 8)).unwrap();
    std::fs::write(&broken, b"not a picture").unwrap();
    e.ws.library()
        .set_asset_gate(Some(std::sync::Arc::new(|_, _, _| {
            Err(dr_store::StoreError::QuotaExceeded { used: 9, quota: 9 })
        })));
    let drop = |cx: &mut VisualTestContext, path: &std::path::Path| {
        let paths = vec![path.to_owned()];
        view.update(cx, |v, cx| v.drop_external_paths(paths, Some(1), cx));
        draw(cx);
        draw(cx);
    };
    drop(cx, &picture);
    let bytes = std::fs::read(&picture).unwrap();
    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        bytes,
    )));
    view.update_in(cx, |v, window, cx| v.focus_body(window, cx));
    cx.dispatch_action(gpui_prose::input::actions::Paste);
    draw(cx);
    draw(cx);
    assert_eq!(*said.borrow(), []);
    drop(cx, &broken);
    assert_eq!(*said.borrow(), [Refused::File]);
    e.ws.library().set_asset_gate(None);
    drop(cx, &picture);
    assert_eq!(said.borrow().len(), 1);
    let files = out(
        &e.ws,
        "asset.list",
        json!({"book": e.book, "trashed": false}),
    );
    assert_eq!(
        files.as_array().unwrap().len(),
        1,
        "with room again it comes in"
    );
}

/// RMS-030: a file copied in the Finder and pasted comes in as the file, a
/// phone's HEIC as any other picture; one the library does not take is said
/// to be so. Neither leaves its path on this computer in the manuscript, and
/// what is refused takes no selection with it. (A HEIC is decoded by the
/// system, so this runs on macOS.)
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_copied_file_is_pasted_as_itself_and_never_as_its_path(cx: &mut TestAppContext) {
    use dr_editor::links::Refused;
    use gpui_prose::input::actions::Paste;
    let e = env();
    let doc = chapter(&e, "雾起", "正文");
    let (view, mut cx) = open(cx, &e, &doc);
    let cx = &mut cx;
    let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = said.clone();
    cx.update(|_, cx| {
        dr_view_page::init(cx);
        dr_editor::links::set_clipboard_refusal(cx, move |what, _| seen.borrow_mut().push(what));
    });
    let (photo, letter) = (
        e._dir.path().join("手机.heic"),
        e._dir.path().join("信.docx"),
    );
    std::fs::write(&photo, dr_testkit::media::HEIC).unwrap();
    std::fs::write(&letter, b"a document").unwrap();
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    let text = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |ed, _| {
            let doc = &ed.book().chapters[0].doc;
            (0..doc.visible_lines())
                .map(|l| doc.line(l).text.to_string())
                .collect::<Vec<_>>()
        })
    };
    let paste = |cx: &mut VisualTestContext, path: &std::path::Path| {
        cx.write_to_clipboard(gpui::ClipboardItem {
            entries: vec![gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                vec![path.to_owned()].into(),
            ))],
        });
        cx.dispatch_action(Paste);
        draw(cx);
        draw(cx);
    };
    view.update_in(cx, |v, window, cx| v.focus_body(window, cx));
    editor.update_in(cx, |ed, window, cx| ed.select(0, 0..2, window, cx));
    draw(cx);

    paste(cx, &letter);
    assert_eq!(text(cx), ["正文"]);
    assert_eq!(*said.borrow(), [Refused::File]);

    editor.update_in(cx, |ed, window, cx| ed.select(0, 2..2, window, cx));
    draw(cx);
    paste(cx, &photo);
    wait_for(cx, |cx| text(cx).iter().any(|l| l.contains('\u{FFFC}')));
    assert!(
        text(cx).iter().all(|l| !l.contains("heic")),
        "{:?}",
        text(cx)
    );
    assert_eq!(said.borrow().len(), 1);
    let files = out(
        &e.ws,
        "asset.list",
        json!({"book": e.book, "trashed": false}),
    );
    assert_eq!(files.as_array().unwrap().len(), 1);
}
