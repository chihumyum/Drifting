//! The Review tab and the composer on a real workspace (GPUI's test
//! platform): filters, scope and groups; completing a TODO; editing in
//! place; jumping to the text; a comment written from the selection.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use dr_editor::decor::ReviewFocus;
use dr_editor::{ChapterEditor, EditorSettings};
use dr_i18n::{Locale, Platform};

use dr_store::Library;
use dr_view_review::{
    CommentComposer, ComposerEvent, OriginFilter, ReviewView, StatusFilter,
    agent_bridge::{self, CommentAgentRequest, CompanionFocusRequest, ConversationPinwheel},
};
use dr_workspace::{Actor, NavTarget, Workspace, WorkspaceOptions, library_options};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div,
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
    env_with(None)
}

/// `faults`: how many more writes do not reach the disk.
fn env_with(faults: Option<Arc<AtomicUsize>>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let mut options = library_options("test");
    options.append_faults = faults;
    let lib = Library::open(dir.path(), options).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = out(&ws, "project.create", json!({"name": "审阅"}))["id"]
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
    out(
        &e.ws,
        "entry.create", json!({"book": e.book, "parent": dr_testkit::seed::acceptance::novel_root(&e.ws, &e.book, "tpl-manuscript"), "template": "tpl-chapter", "title": title, "bodies": {"mod-prose": text}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn comment(e: &Env, on: Option<&str>, kind: &str, body: &str) -> String {
    // Written by hand whatever the kind: marker and checklist comments are
    // only projected from prose (`comment.create` refuses those origins).
    let _ = kind;
    let mut input = json!({"book": e.book, "origin": "manual", "body": body});
    if let Some(id) = on {
        input["target"] = json!({"kind": "entry", "id": id});
        input["range"] = json!([0, 2]);
        input["module"] = json!("mod-prose");
    }
    out(&e.ws, "comment.create", input)["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The TODO marker that opens chapter `id`'s prose, projected (as the editor
/// does when the caret leaves it).
fn project_marker(e: &Env, id: &str, task: &str) {
    let doc = format!("body:{id}/mod-prose");
    let block = out(&e.ws, "prose.read", json!({"doc": doc}))["paragraphs"][0]["block_id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(
        &e.ws,
        "comment.project",
        json!({"doc": doc, "markers": [{"block": block, "task": task}]}),
    );
}

fn listed(e: &Env) -> Vec<Value> {
    out(&e.ws, "comment.list", json!({"book": e.book}))
        .as_array()
        .unwrap()
        .clone()
}

struct Root {
    book: String,
    target: Option<dr_view_review::v3::Target>,
    opened: Rc<RefCell<Vec<String>>>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opened = self.opened.clone();
        let open: dr_view_review::v3_panel::Open = Rc::new(move |target, _, _| {
            let key = match target {
                dr_view_review::v3::Target::Entry { id, module } => NavTarget::Entry {
                    id: id.parse().unwrap(),
                    module: module.map(|m| m.parse().unwrap()),
                }
                .key(),
                dr_view_review::v3::Target::Material(id) => format!("material:{id}"),
            };
            opened.borrow_mut().push(key);
        });
        div().size_full().child(dr_view_review::v3_panel::panel(
            "review-test",
            &self.book,
            self.target.clone(),
            Locale::ZhCn,
            Platform::Mac,
            open,
            Rc::new(|_| None),
            cx,
        ))
    }
}

fn wait_for(
    cx: &mut VisualTestContext,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        if done(cx) {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn open_tab<'a>(
    cx: &'a mut TestAppContext,
    e: &Env,
    target: Option<dr_view_review::v3::Target>,
) -> (
    Entity<ReviewView>,
    Rc<RefCell<Vec<String>>>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let ws = e.ws.clone();
    cx.update(|cx| dr_view_review::init(Some(ws), cx));
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let (book, o) = (e.book.clone(), opened.clone());
    let (_root, cx) = cx.add_window_view(move |_, _| Root {
        book,
        target,
        opened: o,
    });
    redraw(cx);
    let view = cx
        .update(|_, cx| dr_view_review::view("review-test", cx))
        .unwrap();
    (view, opened, cx)
}

fn ids(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> Vec<Vec<String>> {
    view.read_with(cx, |v, _| {
        v.listing()
            .open
            .iter()
            .map(|g| g.items.iter().map(|i| i.body.text.clone()).collect())
            .collect()
    })
}

#[gpui::test]
fn the_tab_filters_scopes_and_groups_by_place(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    // A TODO comes from the prose (a marker projects it); nobody writes one
    // by hand any more.
    let two = chapter(&e, "二", "TODO: 二的待办");
    comment(&e, Some(&one), "note", "一的批注");
    project_marker(&e, &two, "二的待办");
    comment(&e, None, "note", "浮动批注");
    let target = dr_view_review::v3::Target::Entry {
        id: one.clone(),
        module: Some("mod-prose".into()),
    };
    let (view, _, cx) = open_tab(cx, &e, Some(target));
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 3));
    // Grouped by place, the floating one last.
    let groups = ids(&view, cx);
    assert_eq!(groups.last().unwrap(), &vec!["浮动批注".to_owned()]);
    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Marker, cx));
    let todos = ids(&view, cx).concat();
    assert_eq!(todos, ["二的待办"]);
    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Manual, cx));
    assert_eq!(ids(&view, cx).concat().len(), 2);
    // 当前: only the open tab's chapter.
    view.update(cx, |v, cx| {
        v.set_origin_filter(OriginFilter::All, cx);
        v.set_current_only(true, cx);
    });
    assert_eq!(ids(&view, cx), vec![vec!["一的批注".to_owned()]]);
    redraw(cx);
    // A comment written elsewhere shows up.
    view.update(cx, |v, cx| v.set_current_only(false, cx));
    comment(&e, Some(&one), "note", "后来的");
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 4));
    // X-r5b-3: listed once for all the frames until something changes.
    let listing = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.listing());
    let before = listing(cx);
    redraw(cx);
    assert!(std::sync::Arc::ptr_eq(&before, &listing(cx)));
}

#[gpui::test]
fn a_todo_is_completed_and_a_body_edited_in_place(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let todo = comment(&e, Some(&one), "todo", "查钟楼的年代");
    let note = comment(&e, Some(&one), "note", "这里太快");
    let (view, _, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 2));
    view.update(cx, |v, cx| v.set_done(&todo, true, cx));
    assert!(wait_for(cx, |_| listed(&e)
        .iter()
        .any(|c| c["id"] == todo.as_str() && c["status"] == "resolved")));
    // The resolved TODO moves to the folded section.
    assert!(wait_for(cx, |cx| view
        .read_with(cx, |v, _| v.listing().resolved_count)
        == 1));
    redraw(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&note, window, cx)));
    let editor = view
        .read_with(cx, |v, _| v.sheet_editor())
        .expect("detail editor");
    editor.update(cx, |a, cx| a.set_text("这里写得太快", cx));
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |_| listed(&e).iter().any(|c| c["id"]
        == note.as_str()
        && c["body"]["text"] == "这里写得太快")));
    redraw(cx);
}

#[gpui::test]
fn the_arrow_opens_the_chapter_and_chooses_the_comment(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let note = comment(&e, Some(&one), "note", "这里");
    let (view, opened, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 1));
    cx.update(|window, cx| view.update(cx, |v, cx| v.jump(&note, window, cx)));
    cx.run_until_parked();
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{one}/mod-prose")]
    );
    let jump = cx.update(|_, cx| ReviewFocus::get(cx).jump.map(|j| j.comment));
    assert_eq!(jump.as_deref(), Some(note.as_str()));
}

#[gpui::test]
fn the_composer_writes_a_comment_on_the_selection(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    cx.executor().allow_parking();
    let (ws, book, doc) = (
        e.ws.clone(),
        e.book.clone(),
        format!("body:{one}/mod-prose"),
    );
    let (editor, cx) = cx.add_window_view(move |window, cx| {
        ChapterEditor::open(ws, &book, &doc, EditorSettings::default(), window, cx).unwrap()
    });
    cx.run_until_parked();
    // No selection, no composer.
    let ws = e.ws.clone();
    let none = cx.update(|window, cx| {
        CommentComposer::for_selection(&editor, ws.clone(), Locale::ZhCn, window, cx)
    });
    assert!(none.is_none());
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    prose.update_in(cx, |p, window, cx| p.select(0, 3..5, window, cx));
    redraw(cx);
    let composer = cx
        .update(|window, cx| CommentComposer::for_selection(&editor, ws, Locale::ZhCn, window, cx))
        .expect("a composer for the selection");
    composer.update(cx, |c, cx| {
        c.set_text("钟楼要写清楚", cx);
        c.save(cx);
    });
    assert!(wait_for(cx, |_| listed(&e).len() == 1));
    let made = &listed(&e)[0];
    assert_eq!(made["origin"], "manual", "written in the composer: by hand");
    assert_eq!(made["body"]["text"], "钟楼要写清楚");
    assert_eq!(made["anchored"], true);
    // Written: chosen, so the editor draws its sand along its rows.
    let jump = cx.update(|_, cx| ReviewFocus::get(cx).jump.map(|j| j.comment));
    assert_eq!(jump.as_deref(), made["id"].as_str());
}

/// The disk is full when a comment is saved: the composer keeps what was
/// written, and saving it again once there is room makes one comment of it
/// (RMS-032: two), with the words it has by then.
#[gpui::test]
fn a_comment_tried_again_is_one_comment(cx: &mut TestAppContext) {
    let faults = Arc::new(AtomicUsize::new(0));
    let e = env_with(Some(faults.clone()));
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    cx.executor().allow_parking();
    let (ws, book, doc) = (
        e.ws.clone(),
        e.book.clone(),
        format!("body:{one}/mod-prose"),
    );
    let (editor, cx) = cx.add_window_view(move |window, cx| {
        ChapterEditor::open(ws, &book, &doc, EditorSettings::default(), window, cx).unwrap()
    });
    cx.run_until_parked();
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    prose.update_in(cx, |p, window, cx| p.select(0, 3..5, window, cx));
    redraw(cx);
    let ws = e.ws.clone();
    let composer = cx
        .update(|window, cx| CommentComposer::for_selection(&editor, ws, Locale::ZhCn, window, cx))
        .unwrap();
    let done: Rc<RefCell<bool>> = Rc::default();
    let seen = done.clone();
    let _done = cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            *seen.borrow_mut() |= *event == ComposerEvent::Done;
        })
    });
    faults.store(usize::MAX, Ordering::Relaxed);
    composer.update(cx, |c, cx| {
        c.set_text("钟楼", cx);
        c.save(cx);
    });
    assert!(wait_for(cx, |cx| composer.read_with(cx, |c, _| c.failed())));
    assert!(!*done.borrow(), "what was written is still in it");
    faults.store(0, Ordering::Relaxed);
    composer.update(cx, |c, cx| {
        c.set_text("钟楼要写清楚", cx);
        c.save(cx);
    });
    assert!(wait_for(cx, |_| *done.borrow()));
    let texts: Vec<Value> = listed(&e)
        .iter()
        .map(|c| c["body"]["text"].clone())
        .collect();
    assert_eq!(texts, ["钟楼要写清楚"]);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    redraw(cx);
}

/// 「新建批注」 while the list shows something else: once written it is in
/// sight, and what could not be written stays in the box (RMS-016).
#[gpui::test]
fn a_new_comment_is_in_sight_once_written(cx: &mut TestAppContext) {
    let faults = Arc::new(AtomicUsize::new(0));
    let e = env_with(Some(faults.clone()));
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    comment(&e, Some(&one), "note", "一的批注");
    let target = dr_view_review::v3::Target::Entry {
        id: one,
        module: Some("mod-prose".into()),
    };
    let (view, _, cx) = open_tab(cx, &e, Some(target));
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 1));
    view.update_in(cx, |v, window, cx| {
        v.set_origin_filter(OriginFilter::Task, cx);
        v.set_current_only(true, cx);
        v.open_floating_composer(window, cx);
    });
    redraw(cx);
    cx.simulate_input("想到一件事");
    redraw(cx);
    faults.store(usize::MAX, Ordering::Relaxed);
    click(cx, "review-test-float-save");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("review-new-comment-failed").is_some()
    }));
    faults.store(0, Ordering::Relaxed);
    click(cx, "review-test-float-save");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        ids(&view, cx).concat().contains(&"想到一件事".to_owned())
    }));
    assert!(cx.debug_bounds("review-new-comment").is_none());
    assert_eq!(listed(&e).len(), 2);
}

/// 「当前」 writes no name over its one group, so a group folded before it was
/// turned on is not folded there: the cards were gone with nothing to
/// unfold them by (RMS-016).
#[gpui::test]
fn the_current_group_alone_is_not_folded(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let two = chapter(&e, "二", "二的开头。");
    let note = comment(&e, Some(&one), "note", "一的批注");
    comment(&e, Some(&two), "note", "二的批注");
    let target = dr_view_review::v3::Target::Entry {
        id: one.clone(),
        module: Some("mod-prose".into()),
    };
    let (view, _, cx) = open_tab(cx, &e, Some(target));
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 2));
    let head: &'static str = format!("review-test-card-head-{note}").leak();
    view.update(cx, |v, cx| {
        let group = v
            .listing()
            .open
            .iter()
            .find(|g| g.items.iter().any(|i| i.id == note))
            .unwrap()
            .key();
        v.toggle_group_collapse(&group, cx)
    });
    redraw(cx);
    assert!(cx.debug_bounds(head).is_none(), "folded");
    view.update(cx, |v, cx| v.set_current_only(true, cx));
    redraw(cx);
    assert!(cx.debug_bounds(head).is_some());
    view.update(cx, |v, cx| v.set_current_only(false, cx));
    redraw(cx);
    assert!(cx.debug_bounds(head).is_none(), "still folded in the list");
}

/// 创建时快照 has the keyboard: Esc and Enter put it away and give the
/// keyboard back (X-edt2-6: they went into the text behind it).
#[gpui::test]
fn the_snapshot_window_takes_the_keyboard(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let note = comment(&e, Some(&one), "note", "这里");
    let (view, _, cx) = open_tab(cx, &e, None);
    cx.update(|_, cx| cx.bind_keys(dr_ui::components::hover_card::key_bindings()));
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 1));
    let text = cx.update(|window, cx| {
        window.activate_window();
        cx.focus_handle()
    });
    let shown = |cx: &mut VisualTestContext| {
        redraw(cx);
        cx.debug_bounds("review-test-snap-dlg").is_some()
    };
    for key in ["escape", "enter"] {
        cx.update(|window, cx| window.focus(&text, cx));
        view.update_in(cx, |v, window, cx| v.open_snapshot_modal(&note, window, cx));
        assert!(shown(cx));
        cx.update(|window, _| assert!(!text.is_focused(window)));
        cx.simulate_keystrokes(key);
        assert!(!shown(cx), "{key}");
        cx.update(|window, _| assert!(text.is_focused(window)));
    }
    // Something over it took the keyboard: it is not there afterwards.
    view.update_in(cx, |v, window, cx| v.open_snapshot_modal(&note, window, cx));
    assert!(shown(cx));
    cx.update(|window, cx| window.focus(&text, cx));
    redraw(cx);
    assert!(!shown(cx));
}

/// A comment not saved yet is kept as a draft of its place: it is there when
/// the composer opens on the same words again, in this run or the next.
#[gpui::test]
fn an_unsaved_comment_is_still_there_when_its_composer_opens_again(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let two = chapter(&e, "二", "天亮了。");
    cx.executor().allow_parking();
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    let open = |chapter: &str, cx: &mut VisualTestContext| {
        let ws = e.ws.clone();
        cx.update(|window, cx| {
            cx.new(|cx| {
                CommentComposer::new(
                    ws,
                    e.book.clone(),
                    dr_workspace::dto::Target {
                        kind: "body".into(),
                        id: format!("{chapter}/mod-prose"),
                    },
                    (0, 2),
                    gpui::point(gpui::px(0.0), gpui::px(0.0)),
                    Locale::ZhCn,
                    window,
                    cx,
                )
            })
        })
    };
    let words = |c: &Entity<CommentComposer>, cx: &mut VisualTestContext| {
        c.read_with(cx, |c, cx| c.editor().read(cx).text(cx))
    };
    // Dismissed by a press outside, Esc or a page turn: only dropped.
    let composer = open(&one, cx);
    composer.update(cx, |c, cx| c.set_text("钟楼要写清楚", cx));
    cx.run_until_parked();
    drop(composer);
    cx.run_until_parked();
    let other = open(&two, cx);
    assert_eq!(words(&other, cx), "", "another chapter's draft");
    let composer = open(&one, cx);
    assert_eq!(words(&composer, cx), "钟楼要写清楚");
    // The app killed while it is open: kept once the hands rest.
    composer.update(cx, |c, cx| c.set_text("钟楼要写得更清楚", cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let again = open(&one, cx);
    assert_eq!(words(&again, cx), "钟楼要写得更清楚");
    // The system quitting: at once.
    composer.update(cx, |c, cx| c.set_text("钟楼", cx));
    cx.run_until_parked();
    cx.update(|_, cx| drop(dr_view_review::settle_before_exit(cx)));
    let again = open(&one, cx);
    assert_eq!(words(&again, cx), "钟楼");
    // Written: no longer a draft.
    again.update(cx, |c, cx| c.save(cx));
    assert!(wait_for(cx, |_| listed(&e).len() == 1));
    cx.run_until_parked();
    drop((composer, again));
    cx.run_until_parked();
    assert_eq!(words(&open(&one, cx), cx), "");
}

#[gpui::test]
fn the_shortcut_is_a_keystroke_gpui_takes(cx: &mut TestAppContext) {
    // `KeyBinding::new` panics on a keystroke it cannot read.
    cx.update(|cx| cx.bind_keys(dr_view_review::bindings()));
}

/// A card on screen says whether the words it is on are still what they were,
/// and follows the prose in it (RMS-003: it said what it had said when it was
/// last opened).
#[gpui::test]
fn a_card_follows_the_prose_in_saying_it_changed(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let note = comment(&e, Some(&one), "note", "这里");
    let (view, _, cx) = open_tab(cx, &e, None);
    let changed = |cx: &mut VisualTestContext, is: bool| {
        wait_for(cx, |cx| {
            view.read_with(cx, |v, _| {
                v.original_of(&note).and_then(|o| o.changed) == Some(is)
            })
        })
    };
    assert!(changed(cx, false), "read for the card, not asked for");
    let text =
        e.ws.prose_session(&format!("body:{one}/mod-prose"))
            .unwrap();
    text.edit(|t| t.insert_text(1, "中")).unwrap();
    assert!(changed(cx, true), "a word in the middle of them");
    text.edit(|t| t.delete(1..2)).unwrap();
    assert!(changed(cx, false), "and out again");
}

#[gpui::test]
fn the_source_card_says_where_and_its_rows_act(cx: &mut TestAppContext) {
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    let note = comment(&e, Some(&one), "note", "这里");
    let floating = comment(&e, None, "todo", "浮动待办");
    let (view, _, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == 2));
    let (place, quote) = view.read_with(cx, |v, _| v.source_summary(&note)).unwrap();
    assert_eq!(place.as_ref(), "一 · 正文");
    assert_eq!(quote.as_deref(), Some("雨夜"));
    let (place, quote) = view
        .read_with(cx, |v, _| v.source_summary(&floating))
        .unwrap();
    assert_eq!(place.as_ref(), "项目级 · 未关联对象");
    assert_eq!(quote, None);
    // Its card reads the passage it was written on (原文) when it opens.
    view.update(cx, |v, cx| v.want_original(&note, cx));
    assert!(wait_for(cx, |cx| view
        .read_with(cx, |v, _| v.original_of(&note).is_some())));
    let original = view.read_with(cx, |v, _| v.original_of(&note).cloned().unwrap());
    assert_eq!(original.text, "雨夜");
    assert_eq!(original.changed, Some(false));
    // 解决, then 删除 (`kind` conversion is retired in schema v5).
    view.update(cx, |v, cx| v.set_done(&note, true, cx));
    assert!(wait_for(cx, |_| listed(&e)
        .iter()
        .any(|c| c["id"] == note.as_str() && c["status"] == "resolved")));
    view.update(cx, |v, cx| v.delete(&floating, cx));
    assert!(wait_for(cx, |_| listed(&e).len() == 1));
    redraw(cx);
}

fn sample_env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path(), library_options("test")).unwrap();
    let sample = dr_testkit::samples::slow_clock().unwrap();
    dr_testkit::seed::write_book_v3(&lib, &dr_testkit::seed::book_to_v3(&sample).unwrap()).unwrap();
    let book = sample.book.book_id().to_string();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    Env {
        _dir: dir,
        ws,
        book,
    }
}

fn listed_ids(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| {
        v.listing()
            .open
            .iter()
            .flat_map(|g| g.items.iter().map(|i| i.id.clone()))
            .collect()
    })
}

#[gpui::test]
fn current_scope_stays_direct_and_follows_source_changes(cx: &mut TestAppContext) {
    let e = sample_env();
    let chapters = serde_json::json!(dr_testkit::seed::acceptance::entries_by_template(
        &e.ws,
        &e.book,
        "tpl-chapter"
    ));
    let one = chapters[0]["id"].as_str().unwrap();
    let two = chapters[1]["id"].as_str().unwrap();
    let direct = comment(
        &e,
        Some(one),
        "note",
        chapters[0]["title"].as_str().unwrap(),
    );
    let floating = comment(&e, None, "todo", chapters[1]["title"].as_str().unwrap());
    let from_two = comment(
        &e,
        Some(two),
        "note",
        chapters[2]["title"].as_str().unwrap(),
    );
    let (view, _, cx) = open_tab(
        cx,
        &e,
        Some(dr_view_review::v3::Target::Entry {
            id: one.into(),
            module: Some("mod-prose".into()),
        }),
    );
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&direct)));
    view.update(cx, |v, cx| v.set_current_only(true, cx));
    assert!(!listed_ids(&view, cx).contains(&floating));
    assert!(!listed_ids(&view, cx).contains(&from_two));
    out(
        &e.ws,
        "relation_row.create_pair",
        json!({
            "book":e.book,"left":one,"right":two,"new_type":{"name":"章节相连"},
        }),
    );
    let ids = listed_ids(&view, cx);
    assert_eq!(ids.iter().filter(|id| **id == direct).count(), 1);
    assert!(!ids.contains(&floating));
    assert!(!ids.contains(&from_two));
    view.update(cx, |v, cx| v.set_current_only(false, cx));
    let renamed = format!(
        "{} · {}",
        chapters[1]["title"].as_str().unwrap(),
        chapters[0]["title"].as_str().unwrap()
    );
    out(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": two, "title": renamed}),
    );
    assert!(wait_for(cx, |cx| view.read_with(cx, |v, _| v
        .source_summary(&from_two)
        .is_some_and(|s| s.0.as_ref() == format!("{renamed} · 正文")))));
    out(&e.ws, "entry.trash", json!({"book": e.book, "id": two}));
    assert!(wait_for(cx, |cx| view.read_with(cx, |v, _| v
        .listing()
        .open
        .iter()
        .any(
            |g| g.place == dr_view_review::Place::Gone && g.items.iter().any(|i| i.id == from_two)
        ))));
}

#[gpui::test]
fn material_comment_sources_are_named_opened_and_refreshed(cx: &mut TestAppContext) {
    let e = sample_env();
    out(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "tpl-custom-media",
                "name": "自定义媒体",
                "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]
            }
        }),
    );
    let asset = "00000000-0000-7000-8000-000000000071";
    out(
        &e.ws,
        "asset.put",
        json!({
            "book": e.book,
            "id": asset,
            "kind": "image",
            "mime": "image/png",
            "size": 68,
            "sha256": "0000000000000000000000000000000000000000000000000000000000000071",
            "width": 16,
            "height": 16
        }),
    );
    let title = "海港平面图";
    let entry_id = out(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "tpl-custom-media", "title": title}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = "00000000-0000-7000-8000-000000000072";
    out(
        &e.ws,
        "module.put_media",
        json!({"book": e.book, "entry": entry_id, "module": "mod-media", "item": {"id": id, "asset": asset}}),
    );
    let comment = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "body": title,
            "target": {"kind": "entry", "id": entry_id},
            "module": "mod-media",
            "part": {"kind": "media", "asset": asset}
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (view, opened, cx) = open_tab(
        cx,
        &e,
        Some(dr_view_review::v3::Target::Material(id.into())),
    );
    assert!(wait_for(cx, |cx| view.read_with(cx, |v, _| v
        .source_summary(&comment)
        .is_some_and(|s| s.0.as_ref() == format!("{title} · 附件")))));
    assert_eq!(view.read_with(cx, |v, _| v.where_label(&comment)), "附件");
    view.update(cx, |v, cx| v.set_current_only(true, cx));
    assert!(listed_ids(&view, cx).contains(&comment));
    cx.update(|window, cx| view.update(cx, |v, cx| v.jump(&comment, window, cx)));
    // The file's own page, not a second one of it under the item's id.
    assert_eq!(opened.borrow().as_slice(), [format!("material:{asset}")]);
    let renamed = format!("{title} · {title}");
    out(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": entry_id, "title": renamed}),
    );
    assert!(wait_for(cx, |cx| view.read_with(cx, |v, _| v
        .source_summary(&comment)
        .is_some_and(|s| s.0.as_ref() == format!("{renamed} · 附件")))));
}

/// The filled review's two buttons beside each other, one for the order and
/// one for the groups, never say the same (both said 「按位置」).
#[gpui::test]
fn the_grouping_is_called_after_the_entry_not_the_place(cx: &mut TestAppContext) {
    let e = env();
    let (view, _opened, cx) = open_tab(cx, &e, None);
    let label = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.group_label());
    assert_eq!(label(cx), "按条目");
    for locale in Locale::ALL {
        let i18n = dr_i18n::I18n::new(locale, Platform::Mac);
        let group = i18n.t(dr_i18n::keys::v3_review::GROUP_ENTRY);
        let sort = i18n.t(dr_i18n::keys::v3_review::SORT_POSITION);
        assert_ne!(group, sort, "{locale:?}");
    }
    view.update(cx, |v, cx| {
        v.set_group_mode(dr_view_review::GroupMode::Flat, cx)
    });
    assert_eq!(label(cx), "不分组");
}

#[gpui::test]
fn entry_only_grouping_merges_all_modules_and_formats_each_where_label(cx: &mut TestAppContext) {
    let e = env();
    out(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "tpl-all-places",
                "name": "全模块条目",
                "modules": [
                    {"id": "mod-prose", "kind": "prose", "name": "正文"},
                    {
                        "id": "mod-fields",
                        "kind": "fields",
                        "name": "设定",
                        "config": {
                            "defs": [{"id": "f-role", "name": "身份", "field_type": "text"}]
                        }
                    },
                    {"id": "mod-kv", "kind": "kv", "name": "属性"},
                    {"id": "mod-patches", "kind": "patches", "name": "补丁"},
                    {"id": "mod-plot", "kind": "plot_grid", "name": "情节"}
                ]
            }
        }),
    );
    let eid = out(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "template": "tpl-all-places",
            "title": "钟楼守夜人",
            "bodies": {"mod-prose": "TODO: 核对钟声\n雨夜铜铃。"}
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(
        &e.ws,
        "module.set_field",
        json!({"book": e.book, "entry": eid, "module": "mod-fields", "field": "f-role", "value": "守钟人"}),
    );
    let kv_id = "00000000-0000-7000-8000-000000000081";
    out(
        &e.ws,
        "module.put_kv",
        json!({
            "book": e.book,
            "entry": eid,
            "module": "mod-kv",
            "row": {"id": kv_id, "key": "兵器", "value": "铜锤"}
        }),
    );
    let patch_id = out(
        &e.ws,
        "module.put_patch",
        json!({
            "book": e.book,
            "entry": eid,
            "module": "mod-patches",
            "title": "断桥",
            "body": "第三幕断桥重修"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row_id = "00000000-0000-7000-8000-000000000082";
    let col_id = "00000000-0000-7000-8000-000000000083";
    out(
        &e.ws,
        "module.put_grid",
        json!({
            "book": e.book,
            "entry": eid,
            "module": "mod-plot",
            "grid": {
                "cell_w": 180.0,
                "cell_h": 110.0,
                "rows": [{"id": row_id, "pos": "a0", "label": "伏笔"}],
                "columns": [{"id": col_id, "pos": "a0", "label": "第一章"}],
                "cells": [{"row": row_id, "column": col_id, "text": "停摆"}]
            }
        }),
    );

    let mk = |module: Option<&str>, part: Option<Value>, body: &str| -> String {
        let mut input = json!({
            "book": e.book,
            "target": {"kind": "entry", "id": eid},
            "body": body,
        });
        if let Some(m) = module {
            input["module"] = json!(m);
        }
        if let Some(p) = part {
            input["part"] = p;
        }
        out(&e.ws, "comment.create", input)["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let c_entry = mk(None, None, "整体结构再紧一点");
    let c_module = mk(Some("mod-fields"), None, "设定模块还要补");
    let c_field = mk(
        Some("mod-fields"),
        Some(json!({"kind": "field", "field": "f-role"})),
        "身份称呼统一",
    );
    let c_kv = mk(
        Some("mod-kv"),
        Some(json!({"kind": "kv_row", "row": kv_id})),
        "兵器太重",
    );
    let c_patch = mk(
        Some("mod-patches"),
        Some(json!({"kind": "patch", "patch": patch_id})),
        "断桥时机延后",
    );
    let c_plot = mk(
        Some("mod-plot"),
        Some(json!({"kind": "plot_cell", "row": row_id, "col": col_id})),
        "停摆细节补齐",
    );
    project_marker(&e, &eid, "核对钟声");
    let c_marker = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "marker")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, opened, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == 7));
    redraw(cx);

    // Every comment on this entry belongs to a single entry group (`entry:{eid}`).
    view.read_with(cx, |v, _| {
        let listing = v.listing();
        assert_eq!(listing.open.len(), 1);
        assert_eq!(listing.open[0].key(), format!("entry:{eid}"));
        assert_eq!(listing.open[0].items.len(), 7);

        assert_eq!(v.where_label(&c_entry).as_ref(), "");
        assert_eq!(v.where_label(&c_module).as_ref(), "设定");
        assert_eq!(v.where_label(&c_field).as_ref(), "设定 · 身份");
        assert_eq!(v.where_label(&c_kv).as_ref(), "属性 · 兵器");
        assert_eq!(v.where_label(&c_patch).as_ref(), "补丁 · 断桥");
        assert_eq!(v.where_label(&c_plot).as_ref(), "情节 · 伏笔 × 第一章");
        assert_eq!(v.where_label(&c_marker).as_ref(), "正文");
        assert_eq!(
            v.source_summary(&c_field).and_then(|s| s.1).as_deref(),
            Some("守钟人")
        );
        assert_eq!(
            v.source_summary(&c_kv).and_then(|s| s.1).as_deref(),
            Some("铜锤")
        );
        assert_eq!(
            v.source_summary(&c_patch).and_then(|s| s.1).as_deref(),
            Some("第三幕断桥重修")
        );
        assert_eq!(
            v.source_summary(&c_plot).and_then(|s| s.1).as_deref(),
            Some("停摆")
        );
        assert_eq!(
            v.source_summary(&c_marker).and_then(|s| s.1),
            None,
            "marker-projected cards never quote original text"
        );
    });

    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.jump(&c_entry, window, cx);
            v.jump(&c_field, window, cx);
            v.jump(&c_plot, window, cx);
        });
    });
    assert_eq!(
        opened.borrow().as_slice(),
        [
            format!("entry:{eid}"),
            format!("entry:{eid}/mod-fields"),
            format!("entry:{eid}/mod-plot"),
        ]
    );

    // With another template, without these modules, the places keep their
    // names (RMS-014: the cards showed the modules' and fields' ids).
    out(
        &e.ws,
        "entry_template.put",
        json!({"book": e.book, "template": {"id": "tpl-text-only", "name": "只有正文", "modules": [
            {"id": "mod-prose", "kind": "prose", "name": "正文"}
        ]}}),
    );
    out(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": eid, "template": "tpl-text-only"}),
    );
    view.update(cx, |v, cx| v.reload_now(cx));
    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| {
            let listing = v.listing();
            let mut items = listing.open.iter().flat_map(|g| g.items.iter());
            items.any(|i| i.id == c_field && i.unlocated)
        })
    }));
    view.read_with(cx, |v, _| {
        // Built-in templates have modules of these two ids by other names:
        // which it was is not known, and not guessed.
        assert_eq!(v.where_label(&c_module).as_ref(), "");
        assert_eq!(v.where_label(&c_kv).as_ref(), "兵器");
        assert_eq!(v.where_label(&c_field).as_ref(), "设定 · 身份");
        assert_eq!(v.where_label(&c_patch).as_ref(), "补丁 · 断桥");
        assert_eq!(v.where_label(&c_plot).as_ref(), "情节 · 伏笔 × 第一章");
    });
}

#[gpui::test]
fn standalone_asset_comments_group_under_file_and_jump_to_material(cx: &mut TestAppContext) {
    let e = env();
    let asset = "00000000-0000-7000-8000-000000000091";
    out(
        &e.ws,
        "asset.put",
        json!({
            "book": e.book,
            "id": asset,
            "name": "钟楼图纸.pdf",
            "kind": "pdf",
            "mime": "application/pdf",
            "size": 128,
            "sha256": "0000000000000000000000000000000000000000000000000000000000000091",
            "page_count": 3
        }),
    );
    let whole = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "asset", "id": asset},
            "body": "整份图纸比例偏小"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let paged = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "asset", "id": asset},
            "part": {"kind": "region", "region": {"x": 0.1, "y": 0.2, "w": 0.3, "h": 0.4, "page": 2}},
            "body": "第二页齿轮标号重复"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, opened, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == 2));
    redraw(cx);

    view.read_with(cx, |v, _| {
        let listing = v.listing();
        assert_eq!(listing.open.len(), 1);
        let group = &listing.open[0];
        assert_eq!(group.key(), format!("material:{asset}"));
        assert_eq!(v.group_header(group).1.as_ref(), "钟楼图纸.pdf");
        assert!(group.items.iter().all(|i| !i.unlocated));
        assert_eq!(v.where_label(&whole).as_ref(), "整个文件");
        assert_eq!(v.where_label(&paged).as_ref(), "第 2 页");
    });

    cx.update(|window, cx| view.update(cx, |v, cx| v.jump(&paged, window, cx)));
    assert_eq!(opened.borrow().as_slice(), [format!("material:{asset}")]);
}

#[gpui::test]
fn missing_field_and_deleted_prose_embed_stay_in_entry_group_as_unlocated_and_jump_to_entry(
    cx: &mut TestAppContext,
) {
    use dr_doc::prose::EmbedKind;
    use dr_model::id::{AssetId, EmbedId};

    let e = env();
    out(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "tpl-embed-field",
                "name": "图文设定",
                "modules": [
                    {"id": "mod-prose", "kind": "prose", "name": "正文"},
                    {
                        "id": "mod-fields",
                        "kind": "fields",
                        "name": "设定",
                        "config": {
                            "defs": [{"id": "f-era", "name": "年代", "field_type": "text"}]
                        }
                    }
                ]
            }
        }),
    );
    let eid = out(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "template": "tpl-embed-field",
            "title": "旧钟楼",
            "bodies": {"mod-prose": "北塔。"}
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(
        &e.ws,
        "module.set_field",
        json!({"book": e.book, "entry": eid, "module": "mod-fields", "field": "f-era", "value": "民国初年"}),
    );
    let asset = "00000000-0000-7000-8000-000000000095";
    out(
        &e.ws,
        "asset.put",
        json!({
            "book": e.book,
            "id": asset,
            "name": "北塔立面.png",
            "kind": "image",
            "mime": "image/png",
            "size": 64,
            "sha256": "0000000000000000000000000000000000000000000000000000000000000095",
            "width": 32,
            "height": 32
        }),
    );
    let doc = format!("body:{eid}/mod-prose");
    let embed_id = EmbedId::new_v7();
    let embed_for_edit = embed_id.clone();
    let session = e.ws.prose_session(&doc).unwrap();
    session
        .edit(move |t| {
            t.split(3)?;
            t.insert_embed(
                4,
                &embed_for_edit,
                &EmbedKind::Asset(AssetId::parse(asset).unwrap()),
            )?;
            Ok(())
        })
        .unwrap();

    let c_field = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "entry", "id": eid},
            "module": "mod-fields",
            "part": {"kind": "field", "field": "f-era"},
            "body": "核对具体年份"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c_embed = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "entry", "id": eid},
            "module": "mod-prose",
            "part": {"kind": "embed", "embed": embed_id.as_str()},
            "body": "立面窗户数量不对"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, opened, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == 2));
    view.read_with(cx, |v, _| {
        assert!(v.listing().open[0].items.iter().all(|i| !i.unlocated));
    });

    // Remove the field definition from the template and delete the embed from prose.
    out(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "tpl-embed-field",
                "name": "图文设定",
                "modules": [
                    {"id": "mod-prose", "kind": "prose", "name": "正文"},
                    {"id": "mod-fields", "kind": "fields", "name": "设定", "config": {"defs": []}}
                ]
            }
        }),
    );
    session
        .edit(|t| {
            let len = t.view().len();
            t.delete(3..len - 1)
        })
        .unwrap();
    view.update(cx, |v, cx| v.reload_now(cx));
    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| {
            let open = &v.listing().open;
            open.len() == 1
                && open[0].key() == format!("entry:{eid}")
                && open[0].items.len() == 2
                && open[0].items.iter().all(|i| i.unlocated)
        })
    }));
    redraw(cx);

    // Jumping from a `找不到原处` card falls back to opening the whole entry.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.jump(&c_field, window, cx);
            v.jump(&c_embed, window, cx);
        });
    });
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{eid}"), format!("entry:{eid}")]
    );
}

#[gpui::test]
fn two_row_filters_checklist_fold_task_guards_and_prose_tick_undo(cx: &mut TestAppContext) {
    let e = env();
    let ch = chapter(&e, "一", "TODO: 查潮汐\n普通正文。\n核查海图\n清点缆绳");
    let doc = format!("body:{ch}/mod-prose");
    let session = e.ws.prose_session(&doc).unwrap();
    // Paragraph 0: "TODO: 查潮汐" (len 9, nl at 9); Paragraph 1: "普通正文。" (starts 10, nl 15);
    // Paragraph 2: "核查海图" (starts 16, nl 20); Paragraph 3: "清点缆绳" (starts 21).
    for pos in [16, 21] {
        session
            .edit(move |t| {
                t.set_block_attrs(
                    pos,
                    &dr_model::prose::BlockAttrs {
                        list: Some(dr_model::kind::ListKind::Task),
                        ..Default::default()
                    },
                )
            })
            .unwrap();
    }
    let p0 = out(&e.ws, "prose.read", json!({"doc": doc}))["paragraphs"][0]["block_id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(
        &e.ws,
        "comment.project",
        json!({
            "doc": doc,
            "markers": [{"block": p0, "task": "查潮汐"}],
            "tasks": []
        }),
    );
    let c_manual = comment(&e, Some(&ch), "note", "手写批注");
    let c_reader = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "origin": "reader",
            "author_name": "林读者",
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "body": "读者感想"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c_agent =
        e.ws.call(
            &Actor::agent("s-1", 1, "comment.create"),
            "comment.create",
            json!({
                "book": e.book,
                "origin": "agent",
                "target": {"kind": "entry", "id": ch},
                "module": "mod-prose",
                "body": "Agent 巡检"
            }),
        )
        .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();

    let (view, _, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == 6));
    let group_key = format!("entry:{ch}");

    // Row 2 origin filters.
    for (origin, expected_len) in [
        (OriginFilter::All, 6),
        (OriginFilter::Manual, 1),
        (OriginFilter::Marker, 1),
        (OriginFilter::Task, 2),
        (OriginFilter::Agent, 1),
        (OriginFilter::Reader, 1),
    ] {
        view.update(cx, |v, cx| v.set_origin_filter(origin, cx));
        assert_eq!(listed_ids(&view, cx).len(), expected_len, "{origin:?}");
    }
    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::All, cx));
    assert!(!view.read_with(cx, |v, _| v.is_task_fold_open(&group_key)));
    view.update(cx, |v, cx| v.toggle_task_fold(&group_key, cx));
    assert!(view.read_with(cx, |v, _| v.is_task_fold_open(&group_key)));
    redraw(cx);

    let task_id = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "task" && c["body"]["text"] == "核查海图")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Checklist (`task`) cards refuse inline edit and delete in ReviewView.
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&task_id, window, cx)));
    assert_eq!(
        view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
        None
    );
    view.update(cx, |v, cx| v.delete(&task_id, cx));
    cx.run_until_parked();
    assert!(listed(&e).iter().any(|c| c["id"] == task_id.as_str()));
    let _ = (&c_manual, &c_reader, &c_agent);

    let is_ticked = || {
        let parsed = dr_model::DocId::parse(&doc).unwrap();
        e.ws.library()
            .open_doc(&doc, dr_store::OpenDoc::Existing)
            .unwrap()
            .read(move |d| {
                dr_doc::prose::BorrowedProse::new(d, &parsed)
                    .unwrap()
                    .view()
                    .paragraphs()
                    .nth(2)
                    .is_some_and(|p| p.attrs.checked)
            })
            .unwrap()
    };

    // Resolving a checklist card ticks its prose line, and one Undo restores both.
    view.update(cx, |v, cx| v.set_done(&task_id, true, cx));
    assert!(wait_for(cx, |_| {
        listed(&e)
            .iter()
            .any(|c| c["id"] == task_id.as_str() && c["status"] == "resolved")
    }));
    assert!(is_ticked());
    view.update(cx, |v, cx| v.set_status_filter(StatusFilter::Resolved, cx));
    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count == 1)
    }));
    redraw(cx);

    e.ws.undo(&Actor::User).unwrap().expect("undo step");
    assert!(!is_ticked());
    assert!(
        listed(&e)
            .iter()
            .any(|c| c["id"] == task_id.as_str() && c["status"] == "open")
    );
}

#[gpui::test]
fn handoff_to_agent_tracks_pinwheel_states_and_reuses_conversation(cx: &mut TestAppContext) {
    let e = env();
    let ch = chapter(&e, "一", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "note", "钟声太突兀");

    let opened_agent: Rc<RefCell<Vec<CompanionFocusRequest>>> = Rc::default();
    let (view, _, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));

    let dispatched: Rc<RefCell<Vec<CommentAgentRequest>>> = Rc::default();
    let d_clone = dispatched.clone();
    let tracker = cx.update(|_, cx| {
        agent_bridge::register(
            Box::new(move |req, _| {
                d_clone.borrow_mut().push(req);
                Ok("conv-review-1".to_owned())
            }),
            Box::new(|_, _| false),
            cx,
        )
    });

    // First handoff without extra note.
    view.update(cx, |v, cx| v.hand_to_agent(&cid, String::new(), cx));
    {
        let reqs = dispatched.borrow();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].comment_id, cid);
        assert_eq!(reqs[0].existing_conversation, None);
        assert_eq!(reqs[0].extra_note, "");
        assert_eq!(reqs[0].header, "批注 · 正文");
        assert_eq!(reqs[0].quote.as_deref(), Some("雨夜"));
        assert_eq!(reqs[0].body, "钟声太突兀");
    }

    // Running -> UnviewedDone -> viewed clears pinwheel.
    let conv_id = "conv-review-1";
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid, "agent_conversation": conv_id}),
    );
    view.update(cx, |v, cx| v.reload_now(cx));
    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| {
            v.listing().open[0].items[0].agent_conversation.as_deref() == Some(conv_id)
        })
    }));

    cx.update(|_, cx| {
        tracker.update(cx, |t, cx| t.set_running(&e.book, conv_id, true, false, cx));
        assert_eq!(
            agent_bridge::pinwheel_state(&e.book, conv_id, cx),
            ConversationPinwheel::Running
        );

        tracker.update(cx, |t, cx| {
            t.set_running(&e.book, conv_id, false, false, cx)
        });
        assert_eq!(
            agent_bridge::pinwheel_state(&e.book, conv_id, cx),
            ConversationPinwheel::UnviewedDone
        );
    });
    redraw(cx);

    // Second handoff with extra note reuses `agent_conversation`.
    view.update(cx, |v, cx| {
        v.hand_to_agent(&cid, "  顺便统一前后语气  ".into(), cx)
    });
    {
        let reqs = dispatched.borrow();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[1].existing_conversation.as_deref(), Some(conv_id));
        assert_eq!(reqs[1].extra_note, "顺便统一前后语气");
    }

    // Opening the conversation marks it viewed and hides the pinwheel.
    let oa_clone = opened_agent.clone();
    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.open_agent_conversation(&cid, window, cx));
        if let Some(req) = tracker.update(cx, |t, _| t.take_pending_open(&e.book)) {
            oa_clone.borrow_mut().push(req);
        }
        assert_eq!(
            agent_bridge::pinwheel_state(&e.book, conv_id, cx),
            ConversationPinwheel::Hidden
        );
    });
    assert_eq!(opened_agent.borrow().len(), 1);
    assert_eq!(opened_agent.borrow()[0].conversation_id, conv_id);
    assert_eq!(opened_agent.borrow()[0].return_title, "一 · 正文");

    // The conversation deleted: the comment has none, and the next
    // hand-over asks for a new one.
    let doc = format!("conversation:{conv_id}");
    let genesis = dr_doc::conversation::genesis(&conv_id.parse().unwrap());
    drop(
        e.ws.library()
            .open_doc(
                &doc,
                dr_store::OpenDoc::CreateIfMissing {
                    kind: "conversation",
                    book_id: Some(&e.book),
                    genesis: &|d| {
                        d.import(&genesis).unwrap();
                    },
                },
            )
            .unwrap(),
    );
    e.ws.library().purge_doc(&doc).unwrap();
    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| {
            v.listing().open[0].items[0].agent_conversation.is_none()
        })
    }));
    view.update(cx, |v, cx| v.hand_to_agent(&cid, String::new(), cx));
    assert_eq!(dispatched.borrow()[2].existing_conversation, None);
}

/// A card's comment wraps by the writing rules: a 「。」 that does not fit
/// hangs at the end of its line instead of opening a line of its own, so a
/// comment and the same comment with a full stop take the same rows. The
/// cards broke lines anywhere before (GPUI's own wrapping), and a lone 「。」
/// opened a line.
#[gpui::test]
fn a_full_stop_never_opens_a_line_in_a_card(cx: &mut TestAppContext) {
    let e = env();
    let lengths: Vec<usize> = (4..=60).collect();
    let pairs: Vec<(String, String)> = lengths
        .iter()
        .map(|&n| {
            let words = "一".repeat(n);
            (
                comment(&e, None, "note", &words),
                comment(&e, None, "note", &format!("{words}。")),
            )
        })
        .collect();
    let (view, _, cx) = open_tab(cx, &e, None);
    cx.simulate_resize(gpui::size(gpui::px(320.0), gpui::px(14000.0)));
    assert!(wait_for(cx, |cx| ids(&view, cx).concat().len() == pairs.len() * 2));
    redraw(cx);
    redraw(cx);
    let height = |cx: &mut VisualTestContext, id: &str| {
        cx.debug_bounds(Box::leak(
            format!("review-test-comment-{id}").into_boxed_str(),
        ))
        .unwrap_or_else(|| panic!("card {id} drawn"))
        .size
        .height
    };
    let mut grew = Vec::new();
    for ((plain, stopped), n) in pairs.iter().zip(&lengths) {
        if height(cx, stopped) != height(cx, plain) {
            grew.push(*n);
        }
    }
    assert!(
        grew.is_empty(),
        "a full stop took a row of its own after {grew:?} characters"
    );
}

#[gpui::test]
fn review_at_links_exclude_the_owner_and_survive_editing_rename_and_trash(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), "review-at").unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    let owner = seed.books[0]
        .book
        .view()
        .entries()
        .into_iter()
        .find(|e| e.parent.is_some() && !e.title.is_empty())
        .unwrap();
    seed.write_to(ws.library()).unwrap();
    let target =
        dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-character", "林间客", None);
    let target_id = target["id"].as_str().unwrap();
    let target_title = target["title"].as_str().unwrap();
    out(
        &ws,
        "module.set_field",
        json!({"book":book,"entry":target_id,
        "module":"mod-fields","field":"aliases","value":["归鹤"]}),
    );
    let e = Env {
        _dir: dir,
        ws,
        book,
    };
    let id = out(
        &e.ws,
        "comment.create",
        json!({"book":e.book,
        "target":{"kind":"entry","id":owner.id},"body":""}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (view, _, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    assert!(wait_for(cx, |cx| view.read_with(cx, |v, _| v.is_loaded())));
    let mut revealed = view.update(cx, |v, cx| v.reveal_comment(&e.book, &id, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        revealed.try_recv().unwrap_or(None) == Some(true)
    }));
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    redraw(cx);
    let body = || listed(&e).into_iter().find(|c| c["id"] == id).unwrap()["body"].clone();
    for (prefix, query) in [("见 ", "@归鹤"), ("", "@gh")] {
        redraw(cx);
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input(&format!("{prefix}{query}"));
        redraw(cx);
        cx.simulate_keystrokes("enter");
        redraw(cx);
        cx.simulate_keystrokes("secondary-enter");
        let start = prefix.chars().count();
        assert!(
            wait_for(cx, |_| body()["text"] == format!("{prefix}{target_title}")
                // Picked with @: recorded as manual (`kernel-v5.md` §16).
                && body()["links"]
                    == json!([{"start":start,"end":start+target_title.chars().count(),"entry":target_id,"manual":true}])),
            "{query} picked {body:?}",
            body = body()
        );
        if !prefix.is_empty() {
            cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
        }
    }
    // Renaming projects a current label, without losing identity.
    out(
        &e.ws,
        "entry.update",
        json!({"book":e.book,"id":target_id,"title":"RL 链接新名"}),
    );
    assert!(wait_for(cx, |cx| view.read_with(cx, |v, _| v
        .v3_snapshot()
        .unwrap()
        .items
        .iter()
        .any(
            |i| i.comment.id.as_str() == id && i.comment.body.text == "RL 链接新名"
        ))));
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    redraw(cx);
    // The line's start, as the text area binds it: ⌘← on macOS, Home
    // elsewhere.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-left"
    } else {
        "home"
    });
    cx.simulate_input("前 ");
    cx.simulate_keystrokes("secondary-enter");
    assert!(wait_for(cx, |_| body()["text"] == "前 RL 链接新名"));
    assert_eq!(body()["links"][0]["start"], 2);
    out(&e.ws, "entry.trash", json!({"book":e.book,"id":target_id}));
    assert!(body()["links"].as_array().unwrap().is_empty());
    out(
        &e.ws,
        "entry.restore",
        json!({"book":e.book,"id":target_id}),
    );
    assert_eq!(body()["links"][0]["entry"], json!(target_id));

    // @ on the owner remains literal text; Enter does not pick the owner.
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    redraw(cx);
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input(&format!("@{}", owner.title));
    redraw(cx);
    cx.simulate_keystrokes("secondary-enter");
    assert!(wait_for(cx, |_| body()["text"] == format!("@{}", owner.title)));
    assert!(body()["links"].as_array().unwrap().is_empty());
}

/// 2026-12-09: Review card puts its location label (e.g. 「正文」) on the same
/// top row as the jump/resolve buttons without blank space above it.
#[gpui::test]
fn review_card_where_label_aligns_on_top_row_with_resolve_button(cx: &mut TestAppContext) {
    let e = env();
    let ch = chapter(&e, "第一章", "窗外下着雨。");
    let cid = comment(&e, Some(&ch), "comment", "再润色一下描写");
    let (view, _opened, cx) = open_tab(cx, &e, None);
    let where_sel: &'static str =
        Box::leak(format!("review-test-card-where-{cid}").into_boxed_str());
    let check_sel: &'static str =
        Box::leak(format!("review-test-card-check-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(where_sel).is_some() && cx.debug_bounds(check_sel).is_some()
    }));
    let where_box = cx.debug_bounds(where_sel).unwrap();
    let check_box = cx.debug_bounds(check_sel).unwrap();
    assert!(
        (where_box.center().y - check_box.center().y).abs() <= gpui::px(4.0),
        "where label and resolve button share the same top row: where={where_box:?}, check={check_box:?}"
    );
    assert!(
        where_box.right() <= check_box.left(),
        "where label sits to the left of resolve button: where={where_box:?}, check={check_box:?}"
    );
    let _ = view;
}

#[gpui::test]
fn filled_review_temporary_editor_sheet_edits_beside_the_list_and_dismisses(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    let e = env();
    let ch1 = chapter(&e, "第一章", "雨夜，钟楼停了。\n核查海图");
    let ch2 = chapter(&e, "第二章", "风从码头吹来。");
    let doc = format!("body:{ch1}/mod-prose");
    let session = e.ws.prose_session(&doc).unwrap();
    session
        .edit(|t| {
            t.set_block_attrs(
                9,
                &dr_model::prose::BlockAttrs {
                    list: Some(dr_model::kind::ListKind::Task),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    out(
        &e.ws,
        "comment.project",
        json!({"doc": doc, "markers": [], "tasks": []}),
    );
    let c1 = comment(&e, Some(&ch1), "comment", "钟楼描写可以再收紧");
    let c2 = comment(&e, Some(&ch2), "comment", "码头气息不错");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));

    let card1_sel: &'static str = Box::leak(format!("review-test-comment-{c1}").into_boxed_str());
    let card2_sel: &'static str = Box::leak(format!("review-test-comment-{c2}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card1_sel).is_some()
            && cx.debug_bounds(card2_sel).is_some()
            && listed(&e).iter().any(|c| c["origin"] == "task")
    }));
    let initial_cols = view.read_with(cx, |v, _| v.columns());
    assert!(
        initial_cols >= 3,
        "1200px filled review should lay out >= 3 columns, got {initial_cols}"
    );

    let click = |cx: &mut VisualTestContext, pos| {
        cx.simulate_mouse_move(pos, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(pos, Modifiers::default());
        redraw(cx);
    };

    let c1_pos = cx.debug_bounds(card1_sel).unwrap().center();
    click(cx, c1_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_some()
    }));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone())
    );
    assert!(
        cx.debug_bounds("se-sheet-open-tab").is_none(),
        "Review temporary sheet must never show se-sheet-open-tab"
    );
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    let close = cx
        .debug_bounds("se-sheet-close")
        .expect("the review sheet's close button");
    assert!(
        close.left() >= sheet.left() && close.right() <= sheet.right(),
        "close inside sheet: {close:?} in {sheet:?}"
    );
    assert!(cx.debug_bounds("review-sheet-editor").is_some());

    let main_box = cx.debug_bounds("peek-split-main").unwrap();
    assert!(
        main_box.right() <= sheet.left() + px(2.0),
        "the sheet stands beside the list: main={main_box:?}, sheet={sheet:?}"
    );
    let beside_cols = view.read_with(cx, |v, _| v.columns());
    assert!(
        beside_cols < initial_cols,
        "the list gives way in columns: {beside_cols} vs {initial_cols}"
    );

    let editor = view
        .read_with(cx, |v, _| v.sheet_editor())
        .expect("sheet editor for manual comment");
    assert!(
        cx.debug_bounds("review-sheet-save").is_none(),
        "manual Save button is retired"
    );
    assert!(
        cx.debug_bounds("review-sheet-revert").is_none(),
        "manual Revert button is retired"
    );
    editor.update(cx, |a, cx| a.set_text("更新后的批注内容", cx));
    redraw(cx);
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed(&e)
            .iter()
            .any(|c| c["id"] == c1.as_str() && c["body"]["text"] == "更新后的批注内容")
    }));

    let resolve_pos = cx.debug_bounds("review-sheet-resolve").unwrap().center();
    click(cx, resolve_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed(&e)
            .iter()
            .any(|c| c["id"] == c1.as_str() && c["status"] == "resolved")
    }));
    let reopen_pos = cx.debug_bounds("review-sheet-resolve").unwrap().center();
    click(cx, reopen_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed(&e)
            .iter()
            .any(|c| c["id"] == c1.as_str() && c["status"] == "open")
    }));

    let close_pos = cx.debug_bounds("se-sheet-close").unwrap().center();
    click(cx, close_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_none()
            && view.read_with(cx, |v, _| v.columns() == initial_cols)
    }));

    let c1_pos = cx.debug_bounds(card1_sel).unwrap().center();
    click(cx, c1_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_some()
    }));
    assert!(cx.update(|_, cx| dr_view_review::v3_panel::dismiss_sheet("review-test", cx)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_none()
    }));

    let task_id = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "task")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Task, cx));
    let task_sel: &'static str =
        Box::leak(format!("review-test-comment-{task_id}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(task_sel).is_some()
    }));
    let task_pos = cx.debug_bounds(task_sel).unwrap().center();
    click(cx, task_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_some()
            && cx.debug_bounds("review-sheet-task-note").is_some()
    }));
    assert!(cx.debug_bounds("review-sheet-editor").is_none());
    assert!(cx.debug_bounds("review-sheet-delete").is_none());
    let task_pos = cx.debug_bounds(task_sel).unwrap().center();
    click(cx, task_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_none()
    }));
}

#[gpui::test]
fn review_card_omits_header_arrow_and_view_original_jumps_to_passage(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton};

    let e = env();
    let ch = chapter(&e, "第一章", "窗外下着雨，灯火未熄。");
    let cid = comment(&e, Some(&ch), "comment", "描写再收紧一些");
    let (view, opened, cx) = open_tab(cx, &e, None);

    let meta_sel: &'static str = Box::leak(format!("review-test-card-meta-{cid}").into_boxed_str());
    let check_sel: &'static str =
        Box::leak(format!("review-test-card-check-{cid}").into_boxed_str());
    let view_orig_sel: &'static str =
        Box::leak(format!("review-test-card-view-orig-{cid}").into_boxed_str());

    let toggle_sel: &'static str =
        Box::leak(format!("review-test-card-toggle-{cid}").into_boxed_str());

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(meta_sel).is_some()
            && cx.debug_bounds(check_sel).is_some()
            && cx.debug_bounds(view_orig_sel).is_some()
    }));

    // The header keeps only the meta row and the resolve circle: no jump
    // arrow between them, only the room of the button that opens the card,
    // which is there under the pointer.
    let meta_box = cx.debug_bounds(meta_sel).unwrap();
    assert!(cx.debug_bounds(toggle_sel).is_none());
    let check_box = cx.debug_bounds(check_sel).unwrap();
    let meta_to_check = check_box.left() - meta_box.right();
    assert!(
        meta_to_check >= gpui::px(0.0) && meta_to_check <= gpui::px(36.0),
        "nothing stands between the meta row and the resolve circle: meta={meta_box:?}, check={check_box:?}"
    );

    // Clicking "View original" jumps directly to the passage rather than opening a snapshot modal.
    let orig_pos = cx.debug_bounds(view_orig_sel).unwrap().center();
    cx.simulate_mouse_down(orig_pos, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(orig_pos, MouseButton::Left, Modifiers::none());
    redraw(cx);

    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch}/mod-prose")]
    );
    let jump = cx.update(|_, cx| ReviewFocus::get(cx).jump.map(|j| j.comment));
    assert_eq!(jump.as_deref(), Some(cid.as_str()));

    // Once the target entry is trashed (`can_jump == false`), the jump link disappears.
    out(&e.ws, "entry.trash", json!({"book": e.book, "id": ch}));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(view_orig_sel).is_none()
    }));
    let _ = view;
}

#[gpui::test]
fn filled_review_sheet_omits_go_to_source_and_view_original_jumps_for_quoted_and_unquoted(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let quoted = comment(&e, Some(&ch), "comment", "开头节奏再紧一点");
    let unquoted = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "origin": "manual",
            "target": {"kind": "entry", "id": ch},
            "body": "整章氛围很好"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let floating = comment(&e, None, "comment", "全书统一称呼");

    let (view, opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));

    let quoted_sel: &'static str =
        Box::leak(format!("review-test-comment-{quoted}").into_boxed_str());
    let unquoted_sel: &'static str =
        Box::leak(format!("review-test-comment-{unquoted}").into_boxed_str());
    let floating_sel: &'static str =
        Box::leak(format!("review-test-comment-{floating}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(quoted_sel).is_some()
            && cx.debug_bounds(unquoted_sel).is_some()
            && cx.debug_bounds(floating_sel).is_some()
    }));

    let click = |cx: &mut VisualTestContext, pos| {
        cx.simulate_mouse_move(pos, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(pos, Modifiers::default());
        redraw(cx);
    };

    let quoted_pos = cx.debug_bounds(quoted_sel).unwrap().center();
    click(cx, quoted_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_some()
            && cx.debug_bounds("review-sheet-view-original").is_some()
    }));
    assert!(
        cx.debug_bounds("review-sheet-jump").is_none(),
        "filled review sheet must not render Go to source (review-sheet-jump)"
    );
    assert!(cx.debug_bounds("review-sheet-retarget").is_some());
    assert!(cx.debug_bounds("review-sheet-unbind").is_some());

    let orig_pos = cx
        .debug_bounds("review-sheet-view-original")
        .unwrap()
        .center();
    click(cx, orig_pos);
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch}/mod-prose")]
    );
    let jump = cx.update(|_, cx| ReviewFocus::get(cx).jump.map(|j| j.comment));
    assert_eq!(jump.as_deref(), Some(quoted.as_str()));

    assert!(cx.update(|_, cx| dr_view_review::v3_panel::dismiss_sheet("review-test", cx)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_none()
    }));
    let unquoted_pos = cx.debug_bounds(unquoted_sel).unwrap().center();
    click(cx, unquoted_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_some()
            && cx.debug_bounds("review-sheet-view-original").is_some()
    }));
    assert!(cx.debug_bounds("review-sheet-jump").is_none());

    let orig_pos = cx
        .debug_bounds("review-sheet-view-original")
        .unwrap()
        .center();
    click(cx, orig_pos);
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch}/mod-prose"), format!("entry:{ch}")]
    );
    let jump = cx.update(|_, cx| ReviewFocus::get(cx).jump.map(|j| j.comment));
    assert_eq!(jump.as_deref(), Some(unquoted.as_str()));

    assert!(cx.update(|_, cx| dr_view_review::v3_panel::dismiss_sheet("review-test", cx)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_none()
    }));
    let floating_pos = cx.debug_bounds(floating_sel).unwrap().center();
    click(cx, floating_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_some()
    }));
    assert!(cx.debug_bounds("review-sheet-jump").is_none());
    assert!(cx.debug_bounds("review-sheet-view-original").is_none());
    assert!(cx.debug_bounds("review-sheet-retarget").is_some());
    assert!(cx.debug_bounds("review-sheet-unbind").is_none());

    let _ = view;
}

fn read_comment_rich_raw(e: &Env, comment_id: &str) -> dr_model::v3::RichText {
    let book_id = dr_model::id::BookId::parse(&e.book).unwrap();
    let cid = dr_model::id::CommentId::parse(comment_id).unwrap();
    e.ws.read_book_v3(&e.book, move |doc, _| {
        let book = dr_doc::v3::BorrowedBookV3::new(doc, &book_id).unwrap();
        Ok(book.view().comment_body_rich_raw(&cid).unwrap_or_default())
    })
    .unwrap()
}

fn type_into_comment_editor(
    editor: &Entity<dr_editor::CommentEditor>,
    cx: &mut VisualTestContext,
    text: &str,
) {
    use gpui::EntityInputHandler as _;
    let prose = editor.read_with(cx, |v, _| v.prose_editor().clone());
    for ch in text.chars() {
        let s = ch.to_string();
        prose.update_in(cx, |e, window, cx| {
            e.replace_text_in_range(None, &s, window, cx);
        });
    }
    redraw(cx);
}

#[gpui::test]
fn rich_comment_created_in_composer_persists_in_book_and_renders_in_review_card(
    cx: &mut TestAppContext,
) {
    use dr_model::v3::RichListKind;
    use gpui::{AppContext as _, Modifiers, point, px, size};

    struct ComposerFrame(Entity<CommentComposer>);
    impl Render for ComposerFrame {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });

    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let target =
        dr_testkit::seed::acceptance::novel_entry(&e.ws, &e.book, "tpl-character", "林间客", None);
    let target_id = target["id"].as_str().unwrap().to_owned();
    out(
        &e.ws,
        "module.set_field",
        json!({
            "book": e.book,
            "entry": target_id,
            "module": "mod-fields",
            "field": "aliases",
            "value": ["归鹤"],
        }),
    );

    let (frame, vcx) = cx.add_window_view(|window, cx| {
        ComposerFrame(cx.new(|cx| {
            CommentComposer::new(
                e.ws.clone(),
                e.book.clone(),
                dr_workspace::dto::Target {
                    kind: "body".into(),
                    id: format!("{ch}/mod-prose"),
                },
                (0, 2),
                point(px(12.0), px(12.0)),
                Locale::ZhCn,
                window,
                cx,
            )
        }))
    });
    vcx.simulate_resize(size(px(520.0), px(420.0)));
    vcx.update(|window, _| window.activate_window());
    redraw(vcx);

    let composer = frame.read_with(vcx, |f, _| f.0.clone());
    let editor = composer.read_with(vcx, |c, _| c.editor().clone());
    vcx.update(|window, cx| window.blur(cx));
    redraw(vcx);
    let field_bounds = vcx
        .debug_bounds("comment-composer-field")
        .expect("comment-composer-field bounds");
    vcx.simulate_click(
        point(field_bounds.center().x, field_bounds.bottom() - px(6.0)),
        Modifiers::none(),
    );
    redraw(vcx);
    assert!(
        vcx.update(|window, cx| editor.read(cx).is_focused(window, cx)),
        "clicking comment-composer-field must focus the inner ProseEditor"
    );

    type_into_comment_editor(&editor, vcx, "> 钟楼见 @归鹤");
    vcx.simulate_keystrokes("enter");
    redraw(vcx);
    let prose = editor.read_with(vcx, |v, _| v.prose_editor().clone());
    prose.update_in(vcx, |p, window, cx| p.select(0, 0..2, window, cx));
    redraw(vcx);
    vcx.simulate_keystrokes("secondary-b");
    redraw(vcx);
    prose.update_in(vcx, |p, window, cx| {
        let end = p.book().chapters[0].doc.max_cursor();
        p.select(0, end..end, window, cx);
    });
    redraw(vcx);
    vcx.simulate_keystrokes("enter");
    redraw(vcx);
    vcx.simulate_keystrokes("enter");
    redraw(vcx);
    type_into_comment_editor(&editor, vcx, "- 核对时间");

    vcx.simulate_keystrokes("secondary-enter");
    assert!(wait_for(vcx, |_| listed(&e).len() == 1));
    let cid = listed(&e)[0]["id"].as_str().unwrap().to_owned();

    let raw = read_comment_rich_raw(&e, &cid);
    assert_eq!(raw.blocks.len(), 2, "got {raw:?}");
    assert!(raw.blocks[0].style.quote);
    assert!(
        raw.blocks[0]
            .runs
            .iter()
            .any(|r| r.text == "钟楼" && r.marks.bold),
        "bold run missing: {:?}",
        raw.blocks[0].runs
    );
    assert!(
        raw.blocks[0].runs.iter().any(|r| {
            r.text == "林间客"
                && r.marks.entity.as_deref() == Some(target_id.as_str())
                && r.marks.entity_manual
        }),
        "manual entity run missing: {:?}",
        raw.blocks[0].runs
    );
    assert_eq!(raw.blocks[1].style.list, Some(RichListKind::Bullet));
    assert_eq!(raw.blocks[1].runs[0].text, "核对时间");

    let (view, _opened, rcx) = open_tab(cx, &e, None);
    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(rcx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));
    let snap_rich = view
        .read_with(rcx, |v, _| v.v3_snapshot()?.rich_body(&cid).cloned())
        .expect("snapshot rich_body");
    assert_eq!(snap_rich, raw);
    let ui_doc = dr_view_review::rich_text::to_ui_rich_doc(&snap_rich);
    assert_eq!(ui_doc.paragraphs.len(), 2);
    assert!(ui_doc.paragraphs[0].style.quote);
    assert_eq!(
        ui_doc.paragraphs[1].style.list,
        Some(dr_ui::rich_text::ListKind::Bullet)
    );
}

#[gpui::test]
fn filled_review_sheet_formatting_only_edit_marks_dirty_saves_and_undoes_cleanly(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });

    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "钟楼描写要收紧");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));

    let click = |cx: &mut VisualTestContext, pos| {
        cx.simulate_mouse_move(pos, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(pos, Modifiers::default());
        redraw(cx);
    };

    let card_pos = cx.debug_bounds(card_sel).unwrap().center();
    click(cx, card_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("review-sheet-editor").is_some()
    }));

    let editor = view
        .read_with(cx, |v, _| v.sheet_editor())
        .expect("sheet editor");
    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    let prose = editor.read_with(cx, |ed, _| ed.prose_editor().clone());
    prose.update_in(cx, |p, window, cx| p.select(0, 0..2, window, cx));
    redraw(cx);
    cx.simulate_keystrokes("secondary-b");
    redraw(cx);

    assert_eq!(
        editor.read_with(cx, |ed, cx| ed.text(cx)),
        "钟楼描写要收紧",
        "plain text stays identical"
    );
    assert!(
        editor.read_with(cx, |ed, cx| ed.rich_value(cx).blocks[0].runs[0].marks.bold),
        "bold mark applied locally"
    );

    assert!(cx.debug_bounds("review-sheet-save").is_none());
    assert!(cx.debug_bounds("review-sheet-revert").is_none());
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        let raw = read_comment_rich_raw(&e, &cid);
        raw.blocks
            .first()
            .and_then(|b| b.runs.first())
            .is_some_and(|r| r.text == "钟楼" && r.marks.bold)
    }));

    view.update(cx, |v, cx| v.reload_now(cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        view.read_with(cx, |v, _| {
            v.v3_snapshot()
                .and_then(|s| s.rich_body(&cid))
                .and_then(|r| r.blocks.first())
                .and_then(|b| b.runs.first())
                .is_some_and(|run| run.text == "钟楼" && run.marks.bold)
        })
    }));

    e.ws.undo(&Actor::User)
        .unwrap()
        .expect("formatting-only undo step");
    let undone_raw = read_comment_rich_raw(&e, &cid);
    assert_eq!(undone_raw.plain_text(), "钟楼描写要收紧");
    assert!(
        !undone_raw.has_formatting(),
        "undo must remove bold formatting: {undone_raw:?}"
    );
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !editor.read_with(cx, |ed, cx| ed.rich_value(cx).has_formatting())
    }));
}

#[gpui::test]
fn unfilled_inline_edit_preserves_rich_formatting_and_at_mentions(cx: &mut TestAppContext) {
    use dr_model::v3::RichListKind;

    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });

    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let target =
        dr_testkit::seed::acceptance::novel_entry(&e.ws, &e.book, "tpl-character", "林间客", None);
    let target_id = target["id"].as_str().unwrap().to_owned();
    out(
        &e.ws,
        "module.set_field",
        json!({
            "book": e.book,
            "entry": target_id,
            "module": "mod-fields",
            "field": "aliases",
            "value": ["归鹤"],
        }),
    );
    let cid = comment(&e, Some(&ch), "comment", "初稿");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&cid, window, cx)));
    redraw(cx);
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("> 重点见 @归鹤");
    redraw(cx);
    cx.simulate_keystrokes("enter");
    redraw(cx);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-left"
    } else {
        "home"
    });
    cx.simulate_keystrokes("shift-right shift-right");
    cx.simulate_keystrokes("secondary-b");
    redraw(cx);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-right"
    } else {
        "end"
    });
    cx.simulate_keystrokes("enter");
    redraw(cx);
    cx.simulate_keystrokes("enter");
    redraw(cx);
    cx.simulate_input("- 补描写");
    redraw(cx);
    cx.simulate_keystrokes("secondary-enter");

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).blocks.len() == 2
    }));

    let saved = read_comment_rich_raw(&e, &cid);
    assert!(saved.blocks[0].style.quote);
    assert!(
        saved.blocks[0]
            .runs
            .iter()
            .any(|r| r.text == "重点" && r.marks.bold)
    );
    assert!(saved.blocks[0].runs.iter().any(|r| {
        r.text == "林间客"
            && r.marks.entity.as_deref() == Some(target_id.as_str())
            && r.marks.entity_manual
    }));
    assert_eq!(saved.blocks[1].style.list, Some(RichListKind::Bullet));
    assert_eq!(saved.blocks[1].runs[0].text, "补描写");

    assert!(view.update(cx, |v, cx| v.dismiss_sheet(cx)));
    assert_eq!(
        view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
        None
    );

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        view.read_with(cx, |v, _| {
            v.v3_snapshot()
                .and_then(|s| s.rich_body(&cid))
                .is_some_and(|r| r.blocks.len() == 2)
        })
    }));
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&cid, window, cx)));
    redraw(cx);
    cx.simulate_input("！");
    redraw(cx);
    cx.simulate_keystrokes("secondary-enter");

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "重点见 林间客\n补描写！"
    }));
    let after = read_comment_rich_raw(&e, &cid);
    assert!(after.blocks[0].style.quote);
    assert!(
        after.blocks[0]
            .runs
            .iter()
            .any(|r| r.text == "重点" && r.marks.bold)
    );
    assert!(after.blocks[0].runs.iter().any(|r| {
        r.text == "林间客"
            && r.marks.entity.as_deref() == Some(target_id.as_str())
            && r.marks.entity_manual
    }));
    assert_eq!(after.blocks[1].style.list, Some(RichListKind::Bullet));
    assert_eq!(after.blocks[1].runs[0].text, "补描写！");
}

fn simulate_double_click(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    for count in [1usize, 2usize] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: count,
        });
        redraw(cx);
    }
}

fn bind_comment_editor_keys(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        cx.bind_keys(dr_ui::input::area::bindings());
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });
}

#[gpui::test]
fn autosave_triggers_on_debounce_blur_back_and_escape_without_manual_buttons(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "初稿");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_out(&cid, window, cx)));
    redraw(cx);
    assert!(cx.debug_bounds("review-sheet-editor").is_some());
    assert!(cx.debug_bounds("review-sheet-save").is_none());
    assert!(cx.debug_bounds("review-sheet-revert").is_none());

    cx.simulate_input("·防抖");
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(
        read_comment_rich_raw(&e, &cid).plain_text(),
        "初稿",
        "must not save before AUTOSAVE_AFTER elapses"
    );
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "初稿·防抖"
    }));

    cx.simulate_input("·失焦");
    redraw(cx);
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "初稿·防抖·失焦"
    }));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None,
        "blur exits inline content editing"
    );
    assert!(
        view.read_with(cx, |v, _| v.is_card_expanded(&cid)),
        "exiting editing on blur must keep card Toggle expanded"
    );

    let inline_body_b = cx
        .debug_bounds("review-card-inline-body")
        .expect("clickable expanded reading body");
    let inline_body_end = gpui::point(inline_body_b.right() - px(2.0), inline_body_b.center().y);
    cx.simulate_mouse_move(inline_body_end, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(inline_body_end, Modifiers::none());
    redraw(cx);
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    cx.simulate_input("·返回");
    redraw(cx);
    let collapse_pos = cx
        .debug_bounds("review-card-collapse")
        .expect("collapse button")
        .center();
    cx.simulate_mouse_move(collapse_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(collapse_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );
    assert!(
        !view.read_with(cx, |v, _| v.is_card_expanded(&cid)),
        "clicking collapse button collapses the card"
    );
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "初稿·防抖·失焦·返回"
    }));

    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| {
            v.v3_snapshot()
                .and_then(|s| s.rich_body(&cid))
                .is_some_and(|r| r.plain_text() == "初稿·防抖·失焦·返回")
        })
    }));
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    cx.simulate_input("·退出");
    redraw(cx);
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );
    assert!(
        !view.read_with(cx, |v, _| v.is_card_expanded(&cid)),
        "a card written in where it stands is not opened by it"
    );
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "初稿·防抖·失焦·返回·退出"
    }));

    assert!(wait_for(cx, |cx| {
        view.read_with(cx, |v, _| {
            v.v3_snapshot()
                .and_then(|s| s.rich_body(&cid))
                .is_some_and(|r| r.plain_text() == "初稿·防抖·失焦·返回·退出")
        })
    }));
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-sheet-resolve").is_none(),
        "inline expanded card uses header resolve ring instead of duplicate Resolve button"
    );
    assert!(
        cx.debug_bounds("review-sheet-delete").is_none(),
        "Delete lives in the HoverCard menu, not inside the unfilled expanded card"
    );
    cx.simulate_input("·解决前");
    redraw(cx);
    let check_sel: &'static str =
        Box::leak(format!("review-test-card-check-{cid}").into_boxed_str());
    let resolve_pos = cx
        .debug_bounds(check_sel)
        .expect("header resolve ring")
        .center();
    cx.simulate_mouse_move(resolve_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(resolve_pos, Modifiers::none());
    assert!(
        wait_for(cx, |cx| {
            redraw(cx);
            !view.read_with(cx, |v, _| v.is_writing(&cid))
                && listed(&e).iter().any(|c| {
                    c["id"] == cid.as_str()
                        && c["status"] == "resolved"
                        && c["body"]["text"] == "初稿·防抖·失焦·返回·退出·解决前"
                })
        }),
        "actual comments: {:?}, is_writing={}, conflict={}, err={:?}, editor={:?}",
        listed(&e),
        view.read_with(cx, |v, _| v.is_writing(&cid)),
        view.read_with(cx, |v, _| v.has_sheet_conflict()),
        view.read_with(cx, |v, _| v.sheet_error().map(str::to_owned)),
        view.read_with(cx, |v, app| v
            .sheet_editor()
            .map(|ed| ed.read(app).text(app))),
    );
    assert!(!view.read_with(cx, |v, _| v.has_sheet_conflict()));

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    cx.simulate_input("·即将删除");
    redraw(cx);
    let head_sel: &'static str = Box::leak(format!("review-test-card-head-{cid}").into_boxed_str());
    let head_pos = cx.debug_bounds(head_sel).expect("expanded head").center();
    cx.simulate_mouse_move(head_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    let delete_pos = cx
        .debug_bounds("review-hover-delete")
        .expect("hover menu delete button")
        .center();
    cx.simulate_mouse_move(delete_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(delete_pos, Modifiers::none());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        view.read_with(cx, |v, _| v.sheet_id().is_none())
            && !listed(&e).iter().any(|c| c["id"] == cid.as_str())
    }));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn typing_while_autosave_is_in_flight_is_not_blocked_and_chains_follow_up_write(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "起笔");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();

    cx.simulate_input("·第一段");
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(
        view.read_with(cx, |v, _| v.is_writing(&cid)),
        "write #1 must be in flight"
    );

    cx.simulate_input("·第二段");
    assert_eq!(
        editor.read_with(cx, |ed, cx| ed.text(cx)),
        "起笔·第一段·第二段",
        "CommentEditor must remain enabled and accept typing during in-flight save"
    );

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "起笔·第一段·第二段"
    }));

    cx.simulate_input("·第三段");
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(view.read_with(cx, |v, _| v.is_writing(&cid)));
    cx.simulate_input("·尾句");
    assert!(view.update(cx, |v, cx| v.dismiss_sheet(cx)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "起笔·第一段·第二段·第三段·尾句"
    }));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn autosave_echo_preserves_local_undo_stack_while_external_undo_updates_editor(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "起笔");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();

    cx.simulate_input("，补一句");
    redraw(cx);
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "起笔，补一句"
            && view.read_with(cx, |v, _| {
                v.v3_snapshot()
                    .and_then(|s| s.rich_body(&cid))
                    .is_some_and(|r| r.plain_text() == "起笔，补一句")
            })
    }));

    cx.simulate_keystrokes("secondary-z");
    redraw(cx);
    assert_eq!(
        editor.read_with(cx, |ed, cx| ed.text(cx)),
        "起笔",
        "own auto-save echo must not wipe CommentEditor local undo stack"
    );

    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "起笔"
    }));
    cx.simulate_input("，外部撤销");
    redraw(cx);
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "起笔，外部撤销"
            && view.read_with(cx, |v, _| {
                v.v3_snapshot()
                    .and_then(|s| s.rich_body(&cid))
                    .is_some_and(|r| r.plain_text() == "起笔，外部撤销")
            })
    }));

    e.ws.undo(&Actor::User).unwrap().expect("workspace undo");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        editor.read_with(cx, |ed, cx| ed.text(cx)) == "起笔"
    }));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn concurrent_edit_triggers_conflict_preserves_draft_and_retry_commits(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "原稿");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();

    cx.simulate_input("·本地修改");
    redraw(cx);
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid, "body": "远端并发修改"}),
    );

    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        view.read_with(cx, |v, _| v.has_sheet_conflict())
            && cx.debug_bounds("review-sheet-retry").is_some()
    }));

    assert_eq!(
        read_comment_rich_raw(&e, &cid).plain_text(),
        "远端并发修改",
        "guarded save must never silently overwrite concurrent edit"
    );
    assert_eq!(editor.read_with(cx, |ed, cx| ed.text(cx)), "原稿·本地修改");

    cx.simulate_input("·再补");
    redraw(cx);
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.has_sheet_conflict()));
    assert_eq!(read_comment_rich_raw(&e, &cid).plain_text(), "远端并发修改");

    let retry_pos = cx
        .debug_bounds("review-sheet-retry")
        .expect("retry button")
        .center();
    cx.simulate_mouse_move(retry_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(retry_pos, Modifiers::none());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.has_sheet_conflict())
            && cx.debug_bounds("review-sheet-retry").is_none()
            && read_comment_rich_raw(&e, &cid).plain_text() == "原稿·本地修改·再补"
    }));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn unfilled_card_expands_vertically_in_place_keeps_siblings_jumps_and_snaps_under_reduce_motion(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    struct Unfreeze;
    impl Drop for Unfreeze {
        fn drop(&mut self) {
            dr_ui::anim::freeze(None);
        }
    }

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。\n灯火在雨里摇晃。\n核查海图");
    let doc = format!("body:{ch}/mod-prose");
    let session = e.ws.prose_session(&doc).unwrap();
    session
        .edit(|t| {
            t.set_block_attrs(
                18,
                &dr_model::prose::BlockAttrs {
                    list: Some(dr_model::kind::ListKind::Task),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    out(
        &e.ws,
        "comment.project",
        json!({"doc": doc, "markers": [], "tasks": []}),
    );
    let c1 = comment(&e, Some(&ch), "comment", "右栏展开测试一");
    let c2 = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "origin": "manual",
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "range": [9, 11],
            "body": "右栏展开测试二"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let task_id = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "task")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(960.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(false), cx));

    let card1_sel: &'static str = Box::leak(format!("review-test-comment-{c1}").into_boxed_str());
    let card2_sel: &'static str = Box::leak(format!("review-test-comment-{c2}").into_boxed_str());
    let head1_sel: &'static str = Box::leak(format!("review-test-card-head-{c1}").into_boxed_str());
    let head2_sel: &'static str = Box::leak(format!("review-test-card-head-{c2}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card1_sel).is_some() && cx.debug_bounds(card2_sel).is_some()
    }));

    let card1_collapsed = cx.debug_bounds(card1_sel).unwrap();
    let card2_before = cx.debug_bounds(card2_sel).unwrap();
    assert!(
        card2_before.top() >= card1_collapsed.bottom() - px(1.0),
        "sibling card 2 begins below card 1: card1={card1_collapsed:?}, card2={card2_before:?}"
    );
    assert!(cx.debug_bounds("review-card-expanded").is_none());

    let _unfreeze = Unfreeze;
    let t0 = Instant::now();
    dr_ui::anim::freeze(Some(t0));

    let card1_pos = cx.debug_bounds(head1_sel).unwrap().center();
    simulate_double_click(cx, card1_pos);

    dr_ui::anim::freeze(Some(t0 + Duration::from_millis(100)));
    redraw(cx);
    let mid_drawer = cx
        .debug_bounds("review-card-expanded")
        .expect("expanded drawer mid-animation");
    let mid_h = f32::from(mid_drawer.size.height);
    let card1_mid = cx.debug_bounds(card1_sel).expect("card 1 mid-expand");
    let card2_mid = cx
        .debug_bounds(card2_sel)
        .expect("sibling card 2 stays visible mid-expand");
    assert!(
        card2_mid.top() >= card1_mid.bottom() - px(1.0),
        "sibling card 2 stays stacked below card 1 during expand: c1={card1_mid:?}, c2={card2_mid:?}"
    );

    let t_settled = t0 + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_settled));
    redraw(cx);
    let full_drawer = cx
        .debug_bounds("review-card-expanded")
        .expect("settled expanded drawer");
    let full_h = f32::from(full_drawer.size.height);
    assert!(
        mid_h > 1.0 && mid_h < full_h - 1.0,
        "expected smooth vertical expansion 0 < mid_h < full_h, got mid={mid_h}, full={full_h}"
    );
    let card1_open = cx.debug_bounds(card1_sel).unwrap();
    let card2_open = cx
        .debug_bounds(card2_sel)
        .expect("sibling card 2 remains visible below expanded card 1");
    assert!(
        card1_open.size.height > card1_collapsed.size.height + px(40.0),
        "expanded card 1 is taller than collapsed card: open={card1_open:?}, collapsed={card1_collapsed:?}"
    );
    assert!(
        card2_open.top() >= card1_open.bottom() - px(1.0),
        "sibling card 2 sits right below expanded card 1: card1={card1_open:?}, card2={card2_open:?}"
    );
    assert!(cx.debug_bounds("review-card-collapse").is_some());
    assert!(cx.debug_bounds("review-sheet-resolve").is_none());
    assert!(cx.debug_bounds("se-sheet-close").is_none());

    let orig_pos = cx
        .debug_bounds("review-sheet-view-original")
        .expect("view original link")
        .center();
    cx.simulate_mouse_move(orig_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(orig_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch}/mod-prose")]
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone())
    );
    assert!(cx.debug_bounds("review-card-expanded").is_some());

    let editor_pos = cx
        .debug_bounds("review-sheet-editor")
        .expect("inline comment editor")
        .center();
    cx.simulate_mouse_move(editor_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(editor_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone())
    );
    assert!(cx.debug_bounds("review-card-expanded").is_some());

    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    cx.simulate_input("·保留草稿");
    redraw(cx);
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone())
    );
    assert!(cx.debug_bounds("peek-sheet").is_some());
    assert_eq!(
        editor.read_with(cx, |ed, cx| ed.text(cx)),
        "右栏展开测试一·保留草稿"
    );
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    cx.simulate_resize(size(px(320.0), px(960.0)));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone())
    );
    assert!(cx.debug_bounds("review-card-expanded").is_some());

    let collapse_pos = cx
        .debug_bounds("review-card-collapse")
        .expect("collapse button")
        .center();
    cx.simulate_mouse_move(collapse_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(collapse_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );

    dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(100)));
    redraw(cx);
    let mid_out = cx
        .debug_bounds("review-card-expanded-closing")
        .expect("closing drawer mid-collapse");
    let mid_out_h = f32::from(mid_out.size.height);
    assert!(
        mid_out_h > 1.0 && mid_out_h < full_h - 1.0,
        "expected smooth vertical collapse 0 < mid_out_h < full_h, got mid={mid_out_h}, full={full_h}"
    );
    assert!(cx.debug_bounds("review-card-expanded").is_none());

    let t_closed = t_settled + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_closed));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded").is_none());
    assert!(cx.debug_bounds("review-card-expanded-closing").is_none());
    let card1_restored = cx.debug_bounds(card1_sel).unwrap();
    assert!(
        (f32::from(card1_restored.size.height) - f32::from(card1_collapsed.size.height)).abs()
            < 2.0,
        "collapsed height restored after animation: before={card1_collapsed:?}, after={card1_restored:?}"
    );
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &c1).plain_text() == "右栏展开测试一·保留草稿"
    }));

    let t_acc = t_closed + Duration::from_millis(50);
    dr_ui::anim::freeze(Some(t_acc));
    let card1_pos = cx.debug_bounds(head1_sel).unwrap().center();
    simulate_double_click(cx, card1_pos);
    let t_acc_open = t_acc + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_acc_open));
    redraw(cx);
    let editor1 = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.update(|window, cx| editor1.update(cx, |ed, cx| ed.focus(window, cx)));
    cx.simulate_input("·切卡落盘");
    redraw(cx);

    let card2_pos = cx.debug_bounds(head2_sel).unwrap().center();
    simulate_double_click(cx, card2_pos);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c2.clone())
    );
    assert!(
        view.read_with(cx, |v, _| !v.is_card_expanded(&c1)
            && v.is_card_expanded(&c2)),
        "opening card 2 puts card 1 back"
    );
    dr_ui::anim::freeze(Some(t_acc_open + Duration::from_millis(100)));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded-closing").is_some());
    let c1_closing = cx.debug_bounds(card1_sel).expect("card 1 going back");
    let c2_opening = cx.debug_bounds(card2_sel).expect("card 2 expanding");
    assert!(
        c2_opening.top() >= c1_closing.bottom() - px(1.0),
        "card 2 expands below card 1: c1={c1_closing:?}, c2={c2_opening:?}"
    );

    let t_acc_settled = t_acc_open + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_acc_settled));
    redraw(cx);
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &c1).plain_text() == "右栏展开测试一·保留草稿·切卡落盘"
    }));
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );
    assert!(
        view.read_with(cx, |v, _| v.is_card_expanded(&c2)),
        "Escape exits editing without collapsing the open card"
    );
    assert!(view.update(cx, |v, cx| v.collapse_card(&c2, cx)));
    let t_after_acc = t_acc_settled + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_after_acc));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded").is_none());
    assert!(cx.debug_bounds("review-card-expanded-closing").is_none());

    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Task, cx));
    let task_sel: &'static str =
        Box::leak(format!("review-test-comment-{task_id}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(task_sel).is_some()
    }));
    let task_pos = cx.debug_bounds(task_sel).unwrap().center();
    simulate_double_click(cx, task_pos);
    let t_task = t_after_acc + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_task));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded").is_some());
    assert!(cx.debug_bounds("review-sheet-task-note").is_some());
    assert_eq!(
        view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
        None
    );
    let task_collapse_pos = cx
        .debug_bounds("review-card-collapse")
        .expect("task collapse toggle")
        .center();
    cx.simulate_mouse_move(task_collapse_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(task_collapse_pos, Modifiers::none());
    dr_ui::anim::freeze(Some(t_task + Duration::from_millis(300)));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded").is_none());

    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::All, cx));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card1_sel).is_some()
    }));
    let t_rm = t_task + Duration::from_millis(600);
    dr_ui::anim::freeze(Some(t_rm));
    let card1_pos = cx.debug_bounds(head1_sel).unwrap().center();
    simulate_double_click(cx, card1_pos);
    let snapped = cx
        .debug_bounds("review-card-expanded")
        .expect("instant expand under reduce_motion");
    assert!(
        (f32::from(snapped.size.height) - full_h).abs() < 8.0,
        "reduce_motion must snap immediately to full expanded height: snapped={snapped:?}, expected~{full_h}"
    );
    let head1_pos = cx
        .debug_bounds(head1_sel)
        .expect("expanded header")
        .center();
    simulate_double_click(cx, head1_pos);
    assert!(
        cx.debug_bounds("review-card-expanded").is_none()
            && cx.debug_bounds("review-card-expanded-closing").is_none(),
        "double-clicking expanded header under reduce_motion snaps closed immediately"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn settle_for_release_flushes_dirty_debounced_draft_and_reports_conflict(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "待释放初稿");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    cx.simulate_input("·退出落盘");
    redraw(cx);

    assert_eq!(read_comment_rich_raw(&e, &cid).plain_text(), "待释放初稿");

    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let result_out = result.clone();
    cx.spawn(async move |cx| {
        let fut = cx.update(dr_view_review::settle_for_release);
        let res = fut.await;
        *result_out.borrow_mut() = Some(res);
    })
    .detach();
    assert!(wait_for(cx, |_| result.borrow().is_some()));
    assert_eq!(result.borrow_mut().take().unwrap(), Ok(()));
    assert_eq!(
        read_comment_rich_raw(&e, &cid).plain_text(),
        "待释放初稿·退出落盘"
    );

    cx.simulate_input("·冲突草稿");
    redraw(cx);
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid, "body": "外部已改"}),
    );
    let err_result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let err_out = err_result.clone();
    cx.spawn(async move |cx| {
        let fut = cx.update(dr_view_review::settle_for_release);
        let res = fut.await;
        *err_out.borrow_mut() = Some(res);
    })
    .detach();
    assert!(wait_for(cx, |_| err_result.borrow().is_some()));
    assert!(
        err_result.borrow_mut().take().unwrap().is_err(),
        "settle_for_release must report conflict errors instead of silently succeeding"
    );
    assert_eq!(read_comment_rich_raw(&e, &cid).plain_text(), "外部已改");

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn unfilled_vertical_expand_survives_per_frame_set_fill_width_none_and_hides_closing_controls(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    struct Unfreeze;
    impl Drop for Unfreeze {
        fn drop(&mut self) {
            dr_ui::anim::freeze(None);
        }
    }

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "逐帧展开测试");
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid, "agent_conversation": "conv-expand"}),
    );

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(900.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(false), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));

    let _unfreeze = Unfreeze;
    let t0 = Instant::now();
    dr_ui::anim::freeze(Some(t0));

    let card_pos = cx.debug_bounds(card_sel).unwrap().center();
    simulate_double_click(cx, card_pos);

    let mut in_heights = Vec::new();
    for ms in [30_u64, 80, 140] {
        dr_ui::anim::freeze(Some(t0 + Duration::from_millis(ms)));
        cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
        redraw(cx);
        let bounds = cx
            .debug_bounds("review-card-expanded")
            .expect("expanded drawer mid-expand");
        in_heights.push(f32::from(bounds.size.height));
    }

    let t_settled = t0 + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_settled));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    redraw(cx);
    let full_h = f32::from(
        cx.debug_bounds("review-card-expanded")
            .expect("settled expanded drawer")
            .size
            .height,
    );
    assert!(
        in_heights[0] > 1.0
            && in_heights[0] < in_heights[1]
            && in_heights[1] < in_heights[2]
            && in_heights[2] < full_h - 1.0,
        "expand must progress smoothly despite per-frame set_fill_width(None): {in_heights:?} -> {full_h}"
    );
    assert!(
        cx.debug_bounds("review-sheet-delete").is_none()
            && cx.debug_bounds("review-sheet-hand-agent").is_none(),
        "Delete and Hand to Agent must not appear inside unfilled expanded card"
    );
    let open_lower_h = f32::from(
        cx.debug_bounds("review-card-lower-slot")
            .expect("open lower slot")
            .size
            .height,
    );
    let open_top_div_h = f32::from(
        cx.debug_bounds("review-card-divider-top")
            .expect("open top divider")
            .size
            .height,
    );

    let collapse_pos = cx
        .debug_bounds("review-card-collapse")
        .expect("collapse button")
        .center();
    cx.simulate_mouse_move(collapse_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(collapse_pos, Modifiers::none());

    let mut out_heights = Vec::new();
    let mut out_lower_hs = Vec::new();
    for ms in [30_u64, 80, 140] {
        dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(ms)));
        cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
        redraw(cx);
        let bounds = cx
            .debug_bounds("review-card-expanded-closing")
            .expect("closing drawer mid-collapse");
        out_heights.push(f32::from(bounds.size.height));
        let check_sel: &'static str =
            Box::leak(format!("review-test-card-check-{cid}").into_boxed_str());
        assert!(
            cx.debug_bounds(check_sel).is_none(),
            "collapsing card must not expose live check selector {check_sel}"
        );
        for live_sel in [
            "review-card-expanded",
            "review-card-collapse",
            "review-sheet-view-original",
            "review-sheet-retarget",
            "review-sheet-unbind",
            "review-sheet-open-conv",
            "review-sheet-delete",
            "review-sheet-hand-agent",
        ] {
            assert!(
                cx.debug_bounds(live_sel).is_none(),
                "collapsing drawer must not expose live selector {live_sel}"
            );
        }
        let closing_lower = cx
            .debug_bounds("review-card-lower-slot-closing")
            .expect("closing lower slot");
        let lower_h = f32::from(closing_lower.size.height);
        out_lower_hs.push(lower_h);
        // Verify upper region (dividers + quote) is also shrinking simultaneously
        // rather than holding full open height while only the bottom collapses.
        let non_lower_h = f32::from(bounds.size.height) - lower_h;
        assert!(
            non_lower_h < (full_h - open_lower_h) - 0.5,
            "upper divider/quote spacing must collapse simultaneously with lower slot at +{ms}ms: non_lower={non_lower_h}, open_non_lower={}, open_top_div={open_top_div_h}",
            full_h - open_lower_h
        );
    }
    assert!(
        out_heights[0] < full_h - 1.0
            && out_heights[0] > out_heights[1]
            && out_heights[1] > out_heights[2]
            && out_heights[2] > 1.0,
        "collapse must progress smoothly despite per-frame set_fill_width(None): {full_h} -> {out_heights:?}"
    );
    assert!(
        out_lower_hs[0] < open_lower_h - 1.0
            && out_lower_hs[0] > out_lower_hs[1]
            && out_lower_hs[1] > out_lower_hs[2],
        "lower slot must collapse monotonically alongside upper region: {open_lower_h} -> {out_lower_hs:?}"
    );

    dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(300)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded").is_none());
    assert!(cx.debug_bounds("review-card-expanded-closing").is_none());

    let _ = view;
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn review_cards_and_comment_editor_follow_entry_prose_settings(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(
        &e,
        Some(&ch),
        "comment",
        "第一段批注正文。\n第二段批注正文。",
    );

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(900.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));

    let small_settings = EditorSettings {
        font_size: 14.0,
        line_height: 1.5,
        paragraph_spacing: 0.4,
        ..EditorSettings::default()
    };
    cx.update(|_, cx| dr_editor::set_prose_settings(small_settings, cx));
    redraw(cx);
    let small_card_h = f32::from(cx.debug_bounds(card_sel).unwrap().size.height);

    let large_settings = EditorSettings {
        font_size: 24.0,
        line_height: 2.0,
        paragraph_spacing: 1.2,
        ..EditorSettings::default()
    };
    cx.update(|_, cx| dr_editor::set_prose_settings(large_settings, cx));
    redraw(cx);
    let body_sel: &'static str = Box::leak(format!("review-test-card-body-{cid}").into_boxed_str());
    let large_card_h = f32::from(cx.debug_bounds(card_sel).unwrap().size.height);
    let large_collapsed_body_h = f32::from(cx.debug_bounds(body_sel).unwrap().size.height);
    assert!(
        large_card_h > small_card_h + 20.0,
        "collapsed Review card body must follow set_prose_settings up to clamp: small={small_card_h}, large={large_card_h}"
    );
    assert!(
        large_collapsed_body_h <= 128.5,
        "collapsed Review card body must stay clamped to 128px max height, got {large_collapsed_body_h}"
    );
    // Two rows of 48 and the paper round them: no row is cut in two
    // (X-jny-12).
    let rows = (large_collapsed_body_h - 2.0 * (1.0 + 7.0)) / 48.0;
    assert!(
        (rows - 2.0).abs() < 0.03,
        "whole rows, not {rows}: {large_collapsed_body_h}"
    );

    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.expand_card(&cid, window, cx);
            v.open_sheet(&cid, window, cx);
        });
    });
    redraw(cx);
    let expanded_large_h = f32::from(cx.debug_bounds(card_sel).unwrap().size.height);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    let prose = editor.read_with(cx, |ed, _| ed.prose_editor().clone());
    prose.read_with(cx, |p, _| {
        let style = p.style();
        assert_eq!(style.body_size, px(24.0));
        assert!((style.body_line_height - 2.0).abs() < 0.01);
        assert!((style.paragraph_spacing - 1.2).abs() < 0.01);
    });

    let compact_settings = EditorSettings {
        font_size: 15.0,
        line_height: 1.6,
        paragraph_spacing: 0.5,
        ..EditorSettings::default()
    };
    cx.update(|_, cx| dr_editor::set_prose_settings(compact_settings, cx));
    redraw(cx);
    let expanded_compact_h = f32::from(cx.debug_bounds(card_sel).unwrap().size.height);
    assert!(
        expanded_compact_h < expanded_large_h - 20.0,
        "expanded Review card must shrink uncapped when prose settings shrink: large={expanded_large_h}, compact={expanded_compact_h}"
    );
    prose.read_with(cx, |p, _| {
        let style = p.style();
        assert_eq!(style.body_size, px(15.0));
        assert!((style.body_line_height - 1.6).abs() < 0.01);
        assert!((style.paragraph_spacing - 0.5).abs() < 0.01);
    });

    assert!(view.update(cx, |v, cx| v.collapse_card(&cid, cx)));
    redraw(cx);
    let compact_card_h = f32::from(cx.debug_bounds(card_sel).unwrap().size.height);
    assert!(
        compact_card_h < large_card_h - 6.0,
        "collapsed Review card must shrink back when prose settings shrink: compact={compact_card_h}, large={large_card_h}"
    );

    cx.update(|_, cx| {
        dr_editor::set_prose_settings(EditorSettings::default(), cx);
        dr_ui::theme::set_reduce_motion(None, cx);
    });
}

#[gpui::test]
fn reopening_comment_while_dismiss_flush_is_in_flight_preserves_edits_and_trailing_flushes(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "old");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    editor.update(cx, |ed, cx| ed.set_text("v1", cx));
    assert!(view.update(cx, |v, cx| v.dismiss_sheet(cx)));
    assert!(view.read_with(cx, |v, _| v.is_writing(&cid)));

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    let reopened_editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    assert_eq!(
        reopened_editor.read_with(cx, |ed, cx| ed.text(cx)),
        "v1",
        "reopening while dismiss flush is in flight must show v1, never stale old"
    );

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "v1"
            && view.read_with(cx, |v, _| {
                v.v3_snapshot()
                    .and_then(|s| s.rich_body(&cid))
                    .is_some_and(|r| r.plain_text() == "v1")
            })
    }));
    assert_eq!(reopened_editor.read_with(cx, |ed, cx| ed.text(cx)), "v1");
    assert_eq!(read_comment_rich_raw(&e, &cid).plain_text(), "v1");

    reopened_editor.update(cx, |ed, cx| ed.set_text("v2", cx));
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(view.read_with(cx, |v, _| v.is_writing(&cid)));
    reopened_editor.update(cx, |ed, cx| ed.set_text("v3", cx));
    assert!(view.update(cx, |v, cx| v.dismiss_sheet(cx)));

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    let reopened_trailing = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    assert_eq!(
        reopened_trailing.read_with(cx, |ed, cx| ed.text(cx)),
        "v3",
        "reopening with a queued trailing flush must adopt v3"
    );
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "v3"
    }));
    assert_eq!(reopened_trailing.read_with(cx, |ed, cx| ed.text(cx)), "v3");

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn failed_flush_on_dismissed_comment_does_not_permanently_block_settle_for_release(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid_a = comment(&e, Some(&ch), "comment", "初稿A");
    let cid_b = comment(&e, Some(&ch), "comment", "初稿B");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| {
        let ids = listed_ids(&view, cx);
        ids.contains(&cid_a) && ids.contains(&cid_b)
    }));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid_a, window, cx)));
    redraw(cx);
    cx.simulate_input("·本地改A");
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid_a, "body": "外部改A"}),
    );
    assert!(view.update(cx, |v, cx| v.dismiss_sheet(cx)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid_a))
    }));

    let settle = |cx: &mut VisualTestContext| -> Result<(), String> {
        let out_res: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
        let out_clone = out_res.clone();
        cx.spawn(async move |cx| {
            let fut = cx.update(dr_view_review::settle_for_release);
            *out_clone.borrow_mut() = Some(fut.await);
        })
        .detach();
        assert!(wait_for(cx, |_| out_res.borrow().is_some()));
        out_res.borrow_mut().take().unwrap()
    };

    assert_eq!(
        settle(cx),
        Ok(()),
        "past background failure on a dismissed comment must not poison later settle_for_release"
    );

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid_b, window, cx)));
    redraw(cx);
    cx.simulate_input("·本地改B");
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid_b, "body": "外部改B"}),
    );
    assert!(settle(cx).is_err());

    view.update(cx, |v, cx| v.delete(&cid_b, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid_b))
            && !listed(&e).iter().any(|c| c["id"] == cid_b.as_str())
    }));
    assert_eq!(
        settle(cx),
        Ok(()),
        "deleting a conflicted comment must allow subsequent settle_for_release to succeed"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// A comment deleted elsewhere (another device, the Agent) while its words
/// are written: the card says so and offers to save them as a comment of
/// their own or to drop them, and quitting says what holds it up in words
/// (X-exp2-4: trying again never went through, and ⌘Q said an id).
#[gpui::test]
fn a_comment_deleted_elsewhere_while_written_in_says_so(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let on_words = |body: &str| {
        let made = out(
            &e.ws,
            "comment.create",
            json!({"book": e.book, "target": {"kind": "entry", "id": ch}, "module": "mod-prose",
                "range": [3, 5], "body": body}),
        );
        made["id"].as_str().unwrap().to_owned()
    };
    let (first, second, third) = (on_words("甲"), on_words("乙"), on_words("丙"));
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == 3));
    redraw(cx);
    let write_then_delete = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(id, window, cx)));
        redraw(cx);
        cx.simulate_input("·我写的");
        out(&e.ws, "comment.delete", json!({"book": e.book, "id": id}));
        assert!(wait_for(cx, |cx| {
            redraw(cx);
            cx.debug_bounds("review-sheet-save-new").is_some()
        }));
        assert!(cx.debug_bounds("review-sheet-retry").is_none());
    };
    let settle = |cx: &mut VisualTestContext| -> Result<(), String> {
        let done: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
        let into = done.clone();
        cx.spawn(async move |cx| {
            let fut = cx.update(dr_view_review::settle_for_release);
            *into.borrow_mut() = Some(fut.await);
        })
        .detach();
        assert!(wait_for(cx, |_| done.borrow().is_some()));
        done.borrow_mut().take().unwrap()
    };

    write_then_delete(cx, &first);
    assert_eq!(
        settle(cx),
        Err("审阅里有一条批注没存好，先处理好它。".to_owned())
    );
    cx.simulate_input("，又写");
    click(cx, "review-sheet-save-new");
    let words = |c: &Value| c["body"]["text"].as_str().unwrap().to_owned();
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed(&e).iter().any(|c| words(c) == "甲·我写的，又写")
            && view.read_with(cx, |v, _| v.sheet_id().is_none())
    }));
    let saved = listed(&e)
        .into_iter()
        .find(|c| words(c) == "甲·我写的，又写")
        .unwrap();
    assert_ne!(saved["id"], first.as_str());
    assert_eq!(
        saved["quote"], "钟楼",
        "on the words the deleted one was on"
    );
    assert_eq!(settle(cx), Ok(()));

    write_then_delete(cx, &second);
    click(cx, "review-sheet-drop");
    assert!(view.read_with(cx, |v, _| v.sheet_id().is_none()));
    assert_eq!(settle(cx), Ok(()), "nothing holds the app up");
    assert!(!listed(&e).iter().any(|c| words(c).starts_with('乙')));

    // Deleted, and the deletion undone: it is saved as if nothing happened.
    write_then_delete(cx, &third);
    e.ws.undo(&Actor::User).unwrap().expect("undo delete");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed(&e)
            .iter()
            .any(|c| c["id"] == third.as_str() && words(c) == "丙·我写的")
    }));
    assert!(cx.debug_bounds("review-sheet-save-new").is_none());
    assert_eq!(settle(cx), Ok(()));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// 2026-12-23: the filled list deals its groups into fewer columns beside the
/// sheet, and the clicked comment stays at the height it was clicked at,
/// closing the sheet included.
#[gpui::test]
fn the_clicked_comment_stays_in_place_while_the_list_gives_way(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, point, px, size};

    let e = env();
    let made: Vec<Vec<String>> = (0..18)
        .map(|n| {
            let ch = chapter(&e, &format!("合成章 {n}"), "雨夜，钟楼停了。");
            (0..1 + n % 4)
                .map(|i| comment(&e, Some(&ch), "comment", &format!("批注 {n}-{i}")))
                .collect()
        })
        .collect();
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1500.0), px(700.0)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1500.0), cx));
    let last = made.last().unwrap()[0].clone();
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed_ids(&view, cx).contains(&last)
    }));
    let still = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            redraw(cx);
        }
    };
    still(cx);
    let columns = view.read_with(cx, |v, _| v.columns());
    assert!(columns >= 4, "{columns}");
    let over = point(px(400.0), px(400.0));
    cx.simulate_mouse_move(over, None::<MouseButton>, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-420.0))),
        ..Default::default()
    });
    still(cx);
    let all: Vec<&'static str> = made
        .iter()
        .flatten()
        .map(|id| &*Box::leak(format!("review-test-comment-{id}").into_boxed_str()))
        .collect();
    let in_view = |cx: &mut VisualTestContext| {
        all.iter()
            .filter_map(|s| cx.debug_bounds(s).map(|b| (*s, b)))
            .filter(|(_, b)| b.top() > px(150.0) && b.bottom() < px(600.0))
            .collect::<Vec<_>>()
    };
    // The lowest in the last column: the furthest to go.
    let (sel, before) = in_view(cx)
        .into_iter()
        .max_by(|(_, a), (_, b)| {
            (a.left(), a.top())
                .partial_cmp(&(b.left(), b.top()))
                .unwrap()
        })
        .expect("a comment in the middle of the window");
    let click = |cx: &mut VisualTestContext, at| {
        cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        still(cx);
    };
    click(cx, before.center());
    let sheet = cx.debug_bounds("peek-sheet").expect("the sheet");
    assert!(view.read_with(cx, |v, _| v.columns()) < columns);
    let after = cx.debug_bounds(sel).expect("the clicked comment drawn");
    assert!(after.right() <= sheet.left(), "{after:?} {sheet:?}");
    assert!(
        (after.top() - before.top()).abs() < px(24.0),
        "clicked at {before:?}, now at {after:?}"
    );
    click(cx, after.center());
    assert!(cx.debug_bounds("peek-sheet").is_none());
    let back = cx.debug_bounds(sel).expect("the comment drawn");
    assert!(
        (back.top() - before.top()).abs() < px(24.0)
            && (back.left() - before.left()).abs() < px(1.0),
        "{before:?} → {back:?}"
    );
}

/// The plus's field is the list's first row. Wherever the list stands, half
/// open or filled, it comes into sight with the caret in it, and does again
/// when the plus is pressed with the field already open further up.
#[gpui::test]
fn a_new_comment_is_written_in_sight_wherever_the_list_stands(cx: &mut TestAppContext) {
    use gpui::{Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, point, px, size};

    let e = env();
    for n in 0..18 {
        let ch = chapter(&e, &format!("合成章 {n}"), "雨夜，钟楼停了。");
        for i in 0..3 {
            comment(&e, Some(&ch), "comment", &format!("批注 {n}-{i}"));
        }
    }
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    let still = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            redraw(cx);
        }
    };
    let down = |cx: &mut VisualTestContext, over| {
        cx.simulate_mouse_move(over, None::<MouseButton>, Modifiers::none());
        for _ in 0..3 {
            cx.simulate_event(ScrollEvent {
                position: over,
                delta: ScrollDelta::Pixels(point(px(0.0), px(-500.0))),
                ..Default::default()
            });
            still(cx);
        }
    };
    let field = |cx: &mut VisualTestContext, height: f32| -> Option<Bounds<Pixels>> {
        cx.debug_bounds("review-new-comment")
            .filter(|b| b.top() > px(40.0) && b.bottom() <= px(height))
    };
    for (width, height, fill) in [(340.0, 640.0, false), (1500.0, 700.0, true)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|_, cx| {
            dr_view_review::v3_panel::set_fill_width("review-test", fill.then_some(width), cx)
        });
        assert!(wait_for(cx, |cx| {
            redraw(cx);
            listed_ids(&view, cx).len() == 54
        }));
        still(cx);
        assert_eq!(view.read_with(cx, |v, _| v.columns() > 1), fill);
        let middle = point(px(width / 2.0), px(height / 2.0));
        down(cx, middle);
        let plus = cx
            .debug_bounds("review-test-new-floating")
            .expect("the plus");
        cx.simulate_click(plus.center(), Modifiers::none());
        still(cx);
        assert!(field(cx, height).is_some(), "in sight, filled {fill}");
        cx.simulate_input("钟楼");
        still(cx);

        // Scrolled away with the field open: the plus brings it back, with
        // what is in it.
        down(cx, middle);
        assert!(field(cx, height).is_none(), "scrolled away, filled {fill}");
        cx.simulate_click(plus.center(), Modifiers::none());
        still(cx);
        assert!(field(cx, height).is_some(), "in sight again, filled {fill}");
        cx.simulate_input("停了");
        still(cx);
        let save = cx.debug_bounds("review-test-float-save").expect("its save");
        cx.simulate_click(save.center(), Modifiers::none());
        assert!(wait_for(cx, |_| {
            listed(&e)
                .iter()
                .any(|c| c["body"]["text"] == "钟楼停了" || c["body"] == "钟楼停了")
        }));
        still(cx);
        // Read in with the rest, and out of the way of the next.
        let made = listed(&e)
            .into_iter()
            .find(|c| c.to_string().contains("钟楼停了"))
            .unwrap();
        out(
            &e.ws,
            "comment.delete",
            json!({"book": e.book, "id": made["id"]}),
        );
    }
}

#[gpui::test]
fn the_columns_beside_the_sheet_stay_narrowed_across_width_probe_redraws_and_resize_sheet(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, point, px, size};

    let e = env();
    let ch1 = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let ch2 = chapter(&e, "第二章", "风从码头吹来。");
    let c1 = comment(&e, Some(&ch1), "comment", "钟楼描写");
    let _c2 = comment(&e, Some(&ch2), "comment", "码头气息");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        listed_ids(&view, cx).contains(&c1)
    }));

    assert_eq!(view.read_with(cx, |v, _| v.columns()), 3);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&c1, window, cx)));
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.has_side_sheet()));
    assert_eq!(view.read_with(cx, |v, _| v.columns()), 2);

    cx.simulate_resize(size(px(1210.0), px(800.0)));
    redraw(cx);
    cx.run_until_parked();
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.columns()),
        2,
        "width_probe redraw keeps the columns beside the sheet"
    );

    let sheet_bounds = cx.debug_bounds("peek-sheet").expect("the sheet");
    let handle_pos = point(sheet_bounds.left() + px(3.0), sheet_bounds.center().y);
    let drag_target = point(px(480.0), sheet_bounds.center().y);
    cx.simulate_mouse_move(handle_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_mouse_down(handle_pos, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        handle_pos - point(px(8.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    redraw(cx);
    cx.simulate_mouse_move(drag_target, MouseButton::Left, Modifiers::none());
    redraw(cx);
    cx.simulate_mouse_up(drag_target, MouseButton::Left, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.columns()),
        1,
        "dragging the sheet wider must recompute columns immediately"
    );

    assert!(
        cx.debug_bounds("review-test-sort").is_some(),
        "wide filled toolbar should render inline sort button"
    );
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(640.0), cx));
    cx.simulate_resize(size(px(640.0), px(800.0)));
    redraw(cx);
    cx.run_until_parked();
    redraw(cx);
    assert!(
        cx.debug_bounds("review-test-sort").is_none(),
        "narrow toolbar detection must subtract the sheet's width and collapse sort button"
    );
}

/// In the column at its first width, the order and the grouping are in it to
/// be pressed (X-edt2-2: they were past its edge).
#[gpui::test]
fn the_order_and_the_grouping_are_inside_a_narrow_column(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    comment(&e, Some(&ch), "comment", "再短一点。");
    let (view, _opened, cx) = open_tab(cx, &e, None);
    for width in [270.0, 313.0, 420.0, 700.0] {
        cx.simulate_resize(size(px(width), px(900.0)));
        assert!(wait_for(cx, |cx| !listed_ids(&view, cx).is_empty()));
        redraw(cx);
        cx.run_until_parked();
        redraw(cx);
        for button in ["review-test-sort", "review-test-group-mode"] {
            let at = cx
                .debug_bounds(button)
                .unwrap_or_else(|| panic!("{button} is not drawn at {width}"));
            assert!(
                at.left() >= px(0.0) && at.right() <= px(width),
                "{button} at {width}: {at:?}"
            );
        }
    }
}

#[gpui::test]
fn autosave_echo_with_auto_links_preserves_local_undo_stack(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    e.ws.set_auto_links(true);
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let people = out(&e.ws, "entry.list", json!({"book": e.book, "all": true}))
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["template"] == "tpl-category")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let auto_entry = out(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "parent": people, "title": "青石巷", "template": "tpl-character", "auto_link": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cid = comment(&e, Some(&ch), "comment", "起笔");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();

    cx.simulate_input("提到青石巷");
    redraw(cx);
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(
        wait_for(cx, |cx| {
            redraw(cx);
            let raw = read_comment_rich_raw(&e, &cid);
            !view.read_with(cx, |v, _| v.is_writing(&cid))
                && raw.plain_text() == "起笔提到青石巷"
                && raw.blocks[0].runs.iter().any(|r| {
                    r.text == "青石巷" && r.marks.entity.as_deref() == Some(auto_entry.as_str())
                })
                && view.read_with(cx, |v, _| {
                    v.v3_snapshot()
                        .and_then(|s| s.rich_body(&cid))
                        .is_some_and(|r| r.plain_text() == "起笔提到青石巷")
                })
        }),
        "raw={:?}, snap={:?}, editor={:?}",
        read_comment_rich_raw(&e, &cid),
        view.read_with(cx, |v, _| v
            .v3_snapshot()
            .and_then(|s| s.rich_body(&cid))
            .cloned()),
        editor.read_with(cx, |ed, cx| ed.rich_value(cx)),
    );
    // The name linked by itself is linked alike in the box (RMS-020).
    assert_eq!(
        view.read_with(cx, |v, _| v
            .v3_snapshot()
            .and_then(|s| s.rich_body(&cid))
            .cloned()),
        Some(editor.read_with(cx, |ed, cx| ed.rich_value(cx))),
    );

    cx.simulate_keystrokes("secondary-z");
    redraw(cx);
    assert_eq!(
        editor.read_with(cx, |ed, cx| ed.text(cx)),
        "起笔",
        "own auto-save echo with auto-linked entry must preserve CommentEditor undo stack"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn delete_button_skips_blur_flush_and_hand_to_agent_waits_for_body_flush(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid_del = comment(&e, Some(&ch), "comment", "原稿删除测试");
    let cid_agent = comment(&e, Some(&ch), "comment", "原稿交办测试");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| {
        let ids = listed_ids(&view, cx);
        ids.contains(&cid_del) && ids.contains(&cid_agent)
    }));
    redraw(cx);

    // Unfilled mode: Delete lives in the HoverCard menu and must skip blur-flush.
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid_del, window, cx)));
    redraw(cx);
    cx.simulate_input("·不应落盘");
    redraw(cx);
    let head_sel: &'static str =
        Box::leak(format!("review-test-card-head-{cid_del}").into_boxed_str());
    let head_pos = cx.debug_bounds(head_sel).expect("expanded head").center();
    cx.simulate_mouse_move(head_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    let delete_pos = cx
        .debug_bounds("review-hover-delete")
        .expect("hover delete button")
        .center();
    cx.simulate_mouse_move(delete_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(delete_pos, Modifiers::none());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid_del))
            && !listed(&e).iter().any(|c| c["id"] == cid_del.as_str())
    }));
    e.ws.undo(&Actor::User).unwrap().expect("undo delete");
    assert_eq!(
        read_comment_rich_raw(&e, &cid_del).plain_text(),
        "原稿删除测试",
        "clicking hover-menu Delete must not blur-flush an extra comment.update before comment.delete"
    );

    // Filled side sheet: Delete button also skips blur-flush.
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    redraw(cx);
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid_del)));
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid_del, window, cx)));
    redraw(cx);
    cx.simulate_input("·铺满也不应落盘");
    redraw(cx);
    let sheet_delete_pos = cx
        .debug_bounds("review-sheet-delete")
        .expect("filled sheet delete button")
        .center();
    cx.simulate_mouse_move(sheet_delete_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(sheet_delete_pos, Modifiers::none());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid_del))
            && !listed(&e).iter().any(|c| c["id"] == cid_del.as_str())
    }));
    e.ws.undo(&Actor::User)
        .unwrap()
        .expect("undo filled delete");
    assert_eq!(
        read_comment_rich_raw(&e, &cid_del).plain_text(),
        "原稿删除测试",
        "clicking filled-sheet Delete must not blur-flush an extra comment.update before comment.delete"
    );
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    cx.simulate_resize(size(px(320.0), px(640.0)));
    redraw(cx);

    let ws_for_dispatch = e.ws.clone();
    let book_for_dispatch = e.book.clone();
    let observed_at_dispatch: Rc<RefCell<Option<(String, String)>>> = Rc::default();
    let obs_clone = observed_at_dispatch.clone();
    cx.update(|_, cx| {
        agent_bridge::register(
            Box::new(move |req, _| {
                let book_id = dr_model::id::BookId::parse(&book_for_dispatch).unwrap();
                let cid = dr_model::id::CommentId::parse(&req.comment_id).unwrap();
                let persisted = ws_for_dispatch
                    .read_book_v3(&book_for_dispatch, move |doc, _| {
                        let b = dr_doc::v3::BorrowedBookV3::new(doc, &book_id)
                            .map_err(|err| dr_workspace::WsError::Invalid(err.to_string()))?;
                        Ok(b.view()
                            .comment_body_rich_raw(&cid)
                            .expect("comment body")
                            .plain_text())
                    })
                    .unwrap();
                *obs_clone.borrow_mut() = Some((req.body, persisted));
                Ok("conv-agent-flush".to_owned())
            }),
            Box::new(|_, _| false),
            cx,
        )
    });

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid_agent, window, cx)));
    redraw(cx);
    cx.simulate_input("·已落盘");
    redraw(cx);
    view.update(cx, |v, cx| {
        v.hand_to_agent(&cid_agent, "补充意见".into(), cx)
    });
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        observed_at_dispatch.borrow().is_some()
    }));
    assert_eq!(
        observed_at_dispatch.borrow().as_ref().unwrap(),
        &(
            "原稿交办测试·已落盘".to_owned(),
            "原稿交办测试·已落盘".to_owned()
        ),
        "hand_to_agent must wait for body flush to commit before dispatching to Agent"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn non_forced_retry_and_revert_clear_stale_failed_error(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let faults = Arc::new(AtomicUsize::new(0));
    let e = env_with(Some(faults.clone()));
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "初稿");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).contains(&cid)));
    redraw(cx);

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.simulate_input("·失败一次");
    redraw(cx);
    faults.store(usize::MAX, Ordering::Relaxed);
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && view.read_with(cx, |v, _| {
                v.sheet_error().is_some() && !v.has_sheet_conflict()
            })
    }));

    faults.store(0, Ordering::Relaxed);
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(
        view.read_with(cx, |v, _| v.sheet_error().is_none()),
        "non-forced retry after Failed error must clear stale error immediately while saving"
    );
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && read_comment_rich_raw(&e, &cid).plain_text() == "初稿·失败一次"
    }));

    cx.simulate_input("·再失败");
    faults.store(usize::MAX, Ordering::Relaxed);
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && view.read_with(cx, |v, _| {
                v.sheet_error().is_some() && !v.has_sheet_conflict()
            })
    }));

    faults.store(0, Ordering::Relaxed);
    editor.update(cx, |ed, cx| ed.set_text("初稿·失败一次", cx));
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_error().map(str::to_owned)),
        None
    );
    // The words the disk refused do not come back with a later write.
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
    }));
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid, "status": "resolved"}),
    );
    assert_eq!(
        read_comment_rich_raw(&e, &cid).plain_text(),
        "初稿·失败一次"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn unfilled_multiline_expand_collapse_is_monotonic_zero_dip_and_mid_collapse_reopen_seamless(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, px, size};

    struct Unfreeze;
    impl Drop for Unfreeze {
        fn drop(&mut self) {
            dr_ui::anim::freeze(None);
        }
    }

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了，码头雾气弥漫。");
    let c1 = comment(
        &e,
        Some(&ch),
        "comment",
        "第一行多行批注内容，需要保证折叠卡片明显高于表头。\n第二行补充细节与节奏判断。\n第三行继续拉开折叠卡片的纵向高度。\n第四行确认不会出现向下瞬缩或末尾回弹。",
    );
    let c2 = comment(&e, Some(&ch), "comment", "紧邻下方的兄弟卡片");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(960.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(false), cx));

    let card1_sel: &'static str = Box::leak(format!("review-test-comment-{c1}").into_boxed_str());
    let card2_sel: &'static str = Box::leak(format!("review-test-comment-{c2}").into_boxed_str());
    let head1_sel: &'static str = Box::leak(format!("review-test-card-head-{c1}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card1_sel).is_some() && cx.debug_bounds(card2_sel).is_some()
    }));

    let card1_collapsed = cx.debug_bounds(card1_sel).unwrap();
    let card2_collapsed = cx.debug_bounds(card2_sel).unwrap();
    let collapsed_h = f32::from(card1_collapsed.size.height);
    let card2_top_before = f32::from(card2_collapsed.top());
    assert!(
        collapsed_h > 85.0,
        "multiline collapsed card must be substantially taller than header chrome: {collapsed_h}"
    );

    let _unfreeze = Unfreeze;
    let t0 = Instant::now();
    dr_ui::anim::freeze(Some(t0));

    let head_pos = cx.debug_bounds(head1_sel).unwrap().center();
    simulate_double_click(cx, head_pos);
    let frame0_h = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    let card2_frame0_top = f32::from(cx.debug_bounds(card2_sel).unwrap().top());
    assert!(
        frame0_h >= collapsed_h - 1.5,
        "frame 0 of expand must never dip below collapsed height: frame0={frame0_h}, collapsed={collapsed_h}"
    );
    assert!(
        card2_frame0_top >= card2_top_before - 1.5,
        "sibling card below must never jump upward on frame 0: before={card2_top_before}, frame0={card2_frame0_top}"
    );

    let mut expand_hs = vec![frame0_h];
    for ms in [40_u64, 100, 170] {
        dr_ui::anim::freeze(Some(t0 + Duration::from_millis(ms)));
        redraw(cx);
        let h = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
        expand_hs.push(h);
    }
    let t_settled = t0 + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_settled));
    redraw(cx);
    let full_card_h = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    assert!(
        expand_hs[0] >= collapsed_h - 1.5
            && expand_hs[1] > expand_hs[0]
            && expand_hs[2] > expand_hs[1]
            && expand_hs[3] > expand_hs[2]
            && expand_hs[3] < full_card_h - 1.0,
        "multiline expand must grow monotonically from collapsed height: collapsed={collapsed_h}, frames={expand_hs:?}, full={full_card_h}"
    );

    let head_pos = cx.debug_bounds(head1_sel).unwrap().center();
    cx.simulate_mouse_move(head_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: head_pos,
        modifiers: Modifiers::none(),
        click_count: 3,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: head_pos,
        modifiers: Modifiers::none(),
        click_count: 3,
    });
    redraw(cx);
    assert!(
        view.read_with(cx, |v, _| v.is_card_expanded(&c1)),
        "an accidental 3rd click on expanded header must not collapse the card"
    );

    assert!(view.update(cx, |v, cx| v.collapse_card(&c1, cx)));
    redraw(cx);
    let mut collapse_hs = Vec::new();
    for ms in [40_u64, 100, 170, 230] {
        dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(ms)));
        redraw(cx);
        let h = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
        assert!(
            h >= collapsed_h - 1.5,
            "collapse at +{ms}ms must never dip below collapsed height: h={h}, collapsed={collapsed_h}"
        );
        collapse_hs.push(h);
    }
    assert!(
        full_card_h > collapse_hs[0]
            && collapse_hs[0] > collapse_hs[1]
            && collapse_hs[1] > collapse_hs[2]
            && collapse_hs[2] >= collapse_hs[3]
            && (collapse_hs[3] - collapsed_h).abs() < 12.0,
        "collapse must glide monotonically down to collapsed height with no snap-back: full={full_card_h}, frames={collapse_hs:?}, collapsed={collapsed_h}"
    );

    let t_closed = t_settled + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_closed));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded-closing").is_none());
    let restored_h = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    assert!(
        (restored_h - collapsed_h).abs() < 1.5,
        "settled collapsed height must match pre-expand height: before={collapsed_h}, after={restored_h}"
    );

    let t_reopen = t_closed + Duration::from_millis(50);
    dr_ui::anim::freeze(Some(t_reopen));
    let reopen_pos = cx.debug_bounds(head1_sel).unwrap().center();
    simulate_double_click(cx, reopen_pos);
    let t_mid_expand = t_reopen + Duration::from_millis(70);
    dr_ui::anim::freeze(Some(t_mid_expand));
    redraw(cx);
    let h_mid_expand = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    assert!(
        h_mid_expand > collapsed_h + 10.0 && h_mid_expand < full_card_h - 10.0,
        "must be mid-expand before collapse: collapsed={collapsed_h}, mid={h_mid_expand}, full={full_card_h}"
    );

    assert!(view.update(cx, |v, cx| v.collapse_card(&c1, cx)));
    redraw(cx);
    let h_dismiss_frame0 = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    assert!(
        (h_dismiss_frame0 - h_mid_expand).abs() < 1.5,
        "dismissing mid-expand must start collapse at exact current height: mid={h_mid_expand}, dismiss0={h_dismiss_frame0}"
    );

    let t_mid_collapse = t_mid_expand + Duration::from_millis(50);
    dr_ui::anim::freeze(Some(t_mid_collapse));
    redraw(cx);
    assert!(cx.debug_bounds("review-card-expanded-closing").is_some());
    let card1_mid_collapse = cx.debug_bounds(card1_sel).unwrap();
    let h_mid_collapse = f32::from(card1_mid_collapse.size.height);
    assert!(
        h_mid_collapse > collapsed_h + 5.0 && h_mid_collapse < h_mid_expand - 5.0,
        "must be mid-collapse before pointer reopen: collapsed={collapsed_h}, mid_collapse={h_mid_collapse}, mid_expand={h_mid_expand}"
    );

    let head_pos = cx.debug_bounds(head1_sel).unwrap().center();
    simulate_double_click(cx, head_pos);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone()),
        "double-clicking a collapsing card must reopen it seamlessly"
    );
    assert!(cx.debug_bounds("review-card-expanded").is_some());
    assert!(cx.debug_bounds("review-card-expanded-closing").is_none());
    let h_reopened_frame0 = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    assert!(
        (h_reopened_frame0 - h_mid_collapse).abs() < 1.5,
        "reopening mid-collapse must resume from exact pixel height with zero jump: before={h_mid_collapse}, reopened={h_reopened_frame0}"
    );

    dr_ui::anim::freeze(Some(t_mid_collapse + Duration::from_millis(60)));
    redraw(cx);
    let h_reopen_mid = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    dr_ui::anim::freeze(Some(t_mid_collapse + Duration::from_millis(300)));
    redraw(cx);
    let h_reopen_settled = f32::from(cx.debug_bounds(card1_sel).unwrap().size.height);
    assert!(
        h_reopen_mid > h_reopened_frame0 + 5.0
            && h_reopen_mid < h_reopen_settled - 5.0
            && (h_reopen_settled - full_card_h).abs() < 1.5,
        "reopened card must continue monotonically to full height: start={h_reopened_frame0}, mid={h_reopen_mid}, settled={h_reopen_settled}"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn unfilled_hiding_filters_collapse_fold_and_scope_clear_sheet_while_external_delete_keeps_conflict(
    cx: &mut TestAppContext,
) {
    use gpui::{Focusable as _, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch1 = chapter(&e, "第一章", "雨夜，钟楼停了。\n灯火在雨里摇晃。\n核查海图");
    let ch2 = chapter(&e, "第二章", "风从码头吹来。");
    let doc1 = format!("body:{ch1}/mod-prose");
    let session = e.ws.prose_session(&doc1).unwrap();
    session
        .edit(|t| {
            t.set_block_attrs(
                18,
                &dr_model::prose::BlockAttrs {
                    list: Some(dr_model::kind::ListKind::Task),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    out(
        &e.ws,
        "comment.project",
        json!({"doc": doc1, "markers": [], "tasks": []}),
    );
    let c1 = comment(&e, Some(&ch1), "comment", "第一章批注");
    let c2 = comment(&e, Some(&ch2), "comment", "第二章批注");
    let task_id = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "task")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    cx.executor().allow_parking();
    let ws = e.ws.clone();
    cx.update(|cx| dr_view_review::init(Some(ws), cx));
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let (book, o, ch1_target) = (
        e.book.clone(),
        opened.clone(),
        dr_view_review::v3::Target::Entry {
            id: ch1.clone(),
            module: None,
        },
    );
    let (root, cx) = cx.add_window_view(move |_, _| Root {
        book,
        target: Some(ch1_target),
        opened: o,
    });
    redraw(cx);
    let view = cx.update(|_, cx| dr_view_review::view("review-test", cx).unwrap());
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(860.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        let ids = listed_ids(&view, cx);
        ids.contains(&c1) && ids.contains(&c2) && ids.contains(&task_id)
    }));

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&c1, window, cx)));
    redraw(cx);
    cx.simulate_input("·切筛选落盘");
    redraw(cx);
    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Task, cx));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None,
        "switching origin_filter away from expanded card must flush and clear sheet_id"
    );
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &c1).plain_text() == "第一章批注·切筛选落盘"
    }));
    cx.update(|window, cx| window.focus(&view.read(cx).focus_handle(cx), cx));
    opened.borrow_mut().clear();
    cx.simulate_keystrokes("down");
    redraw(cx);
    cx.simulate_keystrokes("enter");
    redraw(cx);
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch1}/mod-prose")],
        "keyboard navigation must stay active after origin_filter dismisses sheet"
    );

    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::All, cx));
    redraw(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&c1, window, cx)));
    redraw(cx);
    cx.simulate_input("·折叠组落盘");
    redraw(cx);
    let ch1_group = format!("entry:{ch1}");
    view.update(cx, |v, cx| v.toggle_group_collapse(&ch1_group, cx));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None,
        "collapsing the group holding an expanded card must flush and clear sheet_id"
    );
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &c1).plain_text() == "第一章批注·切筛选落盘·折叠组落盘"
    }));
    cx.update(|window, cx| window.focus(&view.read(cx).focus_handle(cx), cx));
    opened.borrow_mut().clear();
    cx.simulate_keystrokes("down");
    redraw(cx);
    cx.simulate_keystrokes("enter");
    redraw(cx);
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch2}/mod-prose")],
        "keyboard navigation must move to visible group after collapsing expanded card's group"
    );

    view.update(cx, |v, cx| {
        v.toggle_group_collapse(&ch1_group, cx);
        v.toggle_task_fold(&ch1_group, cx);
    });
    redraw(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&task_id, window, cx)));
    redraw(cx);
    assert!(
        view.read_with(cx, |v, _| v.is_card_expanded(&task_id)),
        "opening a task row expands it in place"
    );
    view.update(cx, |v, cx| v.toggle_task_fold(&ch1_group, cx));
    redraw(cx);
    assert!(
        !view.read_with(cx, |v, _| v.is_card_expanded(&task_id)),
        "folding tasks while a task row is expanded must clear expanded state"
    );

    view.update(cx, |v, cx| v.set_current_only(true, cx));
    redraw(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&c1, window, cx)));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c1.clone())
    );
    root.update(cx, |r, cx| {
        r.target = Some(dr_view_review::v3::Target::Entry {
            id: ch2.clone(),
            module: None,
        });
        cx.notify();
    });
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None,
        "switching chapters under current_only must clear clean sheet_id when hidden"
    );
    cx.update(|window, cx| window.focus(&view.read(cx).focus_handle(cx), cx));
    opened.borrow_mut().clear();
    cx.simulate_keystrokes("down");
    redraw(cx);
    cx.simulate_keystrokes("enter");
    redraw(cx);
    assert_eq!(
        opened.borrow().as_slice(),
        [format!("entry:{ch2}/mod-prose")],
        "keyboard navigation must stay active after chapter switch dismisses sheet"
    );

    view.update(cx, |v, cx| v.set_current_only(false, cx));
    redraw(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&c2, window, cx)));
    redraw(cx);
    let editor2 = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.simulate_input("·本地冲突稿");
    redraw(cx);
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": c2, "body": "外部已抢先修改"}),
    );
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        view.read_with(cx, |v, _| v.has_sheet_conflict())
    }));
    out(&e.ws, "comment.delete", json!({"book": e.book, "id": c2}));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        view.read_with(cx, |v, _| {
            v.v3_snapshot().is_some_and(|s| s.rich_body(&c2).is_none())
        })
    }));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(c2.clone()),
        "external deletion while conflicted must keep the draft open"
    );
    assert!(
        cx.debug_bounds("review-card-field").is_some(),
        "externally deleted conflicted card must remain rendered in unfilled mode"
    );
    // Nothing is left to save it over: its words are kept another way.
    assert!(
        cx.debug_bounds("review-sheet-save-new").is_some(),
        "what to do with the words must remain visible after external deletion"
    );
    assert_eq!(
        editor2.read_with(cx, |ed, cx| ed.text(cx)),
        "第二章批注·本地冲突稿"
    );

    let ch2_group = format!("entry:{ch2}");
    view.update(cx, |v, cx| v.toggle_group_collapse(&ch2_group, cx));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-card-field").is_some()
            && cx.debug_bounds("review-sheet-save-new").is_some(),
        "collapsing a group with an unsaved draft must keep it visible"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn resolving_expanded_card_preserves_place_group_order_and_in_group_sort_order(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "第一段正文。\n第二段正文。");
    let doc = format!("body:{ch}/mod-prose");
    let blocks: Vec<String> = out(&e.ws, "prose.read", json!({"doc": doc}))["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["block_id"].as_str().unwrap().to_owned())
        .collect();
    let c_top = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "block_id": blocks[0],
            "body": "第一段批注",
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c_bot = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "block_id": blocks[1],
            "body": "第二段批注",
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let floating = comment(&e, None, "comment", "全书游离批注");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(960.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    view.update(cx, |v, cx| {
        v.set_status_filter(StatusFilter::Open, cx);
        v.set_sort_order(dr_view_review::SortOrder::Position, cx);
    });

    let top_sel: &'static str = Box::leak(format!("review-test-comment-{c_top}").into_boxed_str());
    let bot_sel: &'static str = Box::leak(format!("review-test-comment-{c_bot}").into_boxed_str());
    let float_sel: &'static str =
        Box::leak(format!("review-test-comment-{floating}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(top_sel).is_some()
            && cx.debug_bounds(bot_sel).is_some()
            && cx.debug_bounds(float_sel).is_some()
    }));

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&c_top, window, cx)));
    redraw(cx);
    view.update(cx, |v, cx| v.set_done(&c_top, true, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&c_top))
            && view.read_with(cx, |v, _| v.listing().resolved_count == 1)
    }));
    redraw(cx);
    let top_b = cx.debug_bounds(top_sel).expect("pinned resolved c_top");
    let bot_b = cx.debug_bounds(bot_sel).expect("open c_bot");
    let float_b = cx.debug_bounds(float_sel).expect("open floating");
    assert!(
        top_b.top() < bot_b.top(),
        "pinned resolved card must keep Position sort order above c_bot: top={top_b:?}, bot={bot_b:?}"
    );
    assert!(
        bot_b.top() < float_b.top(),
        "entry group must stay above Floating group: bot={bot_b:?}, float={float_b:?}"
    );

    view.update(cx, |v, cx| v.set_done(&c_bot, true, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&c_bot))
            && view.read_with(cx, |v, _| v.listing().resolved_count == 2)
    }));
    redraw(cx);
    let top_only_b = cx
        .debug_bounds(top_sel)
        .expect("pinned resolved c_top in sole chapter group");
    let float_only_b = cx.debug_bounds(float_sel).expect("open floating");
    assert!(
        top_only_b.top() < float_only_b.top(),
        "pinned resolved entry group must stay above Floating even when no open entry comments remain: top={top_only_b:?}, float={float_only_b:?}"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn persistent_toggle_expands_seamlessly_without_saved_chrome_or_excess_gap(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨停之后，钟声才响。\n核对时间线");
    let doc = format!("body:{ch}/mod-prose");
    let session = e.ws.prose_session(&doc).unwrap();
    session
        .edit(|t| {
            t.set_block_attrs(
                11,
                &dr_model::prose::BlockAttrs {
                    list: Some(dr_model::kind::ListKind::Task),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    out(
        &e.ws,
        "comment.project",
        json!({"doc": doc, "markers": [], "tasks": []}),
    );
    let cid = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "origin": "manual",
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "range": [0, 10],
            "body": "这里语气可以再轻一点",
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let task_id = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "task")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(360.0), px(960.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let toggle_sel: &'static str =
        Box::leak(format!("review-test-card-toggle-{cid}").into_boxed_str());
    let orig_sel: &'static str =
        Box::leak(format!("review-test-card-view-orig-{cid}").into_boxed_str());
    let body_sel: &'static str = Box::leak(format!("review-test-card-body-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(orig_sel).is_some() && cx.debug_bounds(body_sel).is_some()
    }));

    assert!(
        cx.debug_bounds(toggle_sel).is_none(),
        "a card in the list has no button to open it"
    );
    let orig_before = cx.debug_bounds(orig_sel).unwrap();
    let body_before = cx.debug_bounds(body_sel).unwrap();

    // Expanded to be read (「全部展开」), with dividers.
    cx.update(|window, cx| view.update(cx, |v, cx| v.expand_card(&cid, window, cx)));
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&cid)));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None,
        "a card expanded to be read does not take the keyboard"
    );
    assert!(cx.debug_bounds("review-card-expanded").is_some());
    assert!(cx.debug_bounds("review-card-divider-top").is_some());
    assert!(cx.debug_bounds("review-card-divider-mid").is_some());
    assert!(cx.debug_bounds("review-card-divider-bottom").is_some());
    assert!(cx.debug_bounds("review-sheet-delete").is_none());
    assert!(cx.debug_bounds("review-sheet-hand-agent").is_none());

    assert!(
        cx.debug_bounds("review-card-collapse").is_some(),
        "an open card has a way back at its head"
    );
    let orig_after = cx
        .debug_bounds("review-sheet-view-original")
        .expect("expanded view original link");
    let read_paper_after = cx
        .debug_bounds(body_sel)
        .expect("expanded reading paper body");
    let read_body_after = cx
        .debug_bounds("review-card-inline-body")
        .expect("expanded reading body");

    assert!(
        (f32::from(orig_after.left()) - f32::from(orig_before.left())).abs() < 1.5
            && orig_after.top() > orig_before.top(),
        "top divider gives breathing room above quote/link when expanded: before={orig_before:?}, after={orig_after:?}"
    );
    assert!(
        (f32::from(read_paper_after.left()) - f32::from(body_before.left())).abs() < 1.5
            && (f32::from(read_paper_after.size.height) - f32::from(body_before.size.height)).abs()
                < 2.0
            && read_paper_after.top() > body_before.top(),
        "expanded paper body keeps same left/height as collapsed paper body below mid divider: before={body_before:?}, after={read_paper_after:?}"
    );

    // Clicking the expanded reading body enters borderless content editing in place.
    let body_click = read_body_after.center();
    cx.simulate_mouse_move(body_click, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(body_click, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    let editor_after = cx
        .debug_bounds("review-sheet-editor")
        .expect("borderless inline editor");
    let bot_div_before = cx
        .debug_bounds("review-card-divider-bottom")
        .expect("bottom divider");
    assert!(
        (f32::from(editor_after.left()) - f32::from(read_body_after.left())).abs() < 1.5
            && (f32::from(editor_after.top()) - f32::from(read_body_after.top())).abs() < 1.5,
        "borderless inline editor must align with expanded reading body: read={read_body_after:?}, editor={editor_after:?}"
    );
    assert!(
        (f32::from(editor_after.size.height) - f32::from(read_body_after.size.height)).abs() < 2.0,
        "borderless single-line editor height must match expanded reading body: read={read_body_after:?}, editor={editor_after:?}"
    );
    let body_to_footer_gap = f32::from(bot_div_before.top() - editor_after.bottom());
    assert!(
        (0.0..=12.0).contains(&body_to_footer_gap),
        "content-to-bottom-divider gap must match paper bottom padding without saved status row, got {body_to_footer_gap}px"
    );

    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    assert!(editor.read_with(cx, |ed, _| ed.is_borderless()));
    assert_eq!(editor.read_with(cx, |ed, _| ed.min_height()), px(20.0));

    // Auto-saving must stay silent without inserting a "Saved" row or shifting footer chrome.
    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    cx.simulate_input("，留白。");
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &cid).plain_text() == "这里语气可以再轻一点，留白。"
    }));
    redraw(cx);
    let bot_div_after_save = cx
        .debug_bounds("review-card-divider-bottom")
        .expect("bottom divider after auto-save");
    assert!(
        (f32::from(bot_div_after_save.top()) - f32::from(bot_div_before.top())).abs() < 1.5,
        "auto-save must not insert status chrome or shift footer divider: before={bot_div_before:?}, after={bot_div_after_save:?}"
    );

    // Switching Filled <-> Unfilled toggles boxed vs borderless editor chrome and hides card toggle in Filled.
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    redraw(cx);
    assert!(!editor.read_with(cx, |ed, _| ed.is_borderless()));
    assert_eq!(editor.read_with(cx, |ed, _| ed.min_height()), px(68.0));
    assert!(cx.debug_bounds(toggle_sel).is_none());

    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    cx.simulate_resize(size(px(360.0), px(960.0)));
    redraw(cx);
    assert!(editor.read_with(cx, |ed, _| ed.is_borderless()));
    // From the sheet it goes on opened out in the list.
    assert!(editor.read_with(cx, |ed, _| ed.min_height()) > px(100.0));

    // The button at its head collapses the card back down.
    let collapse_pos = cx.debug_bounds(toggle_sel).unwrap().center();
    cx.simulate_mouse_move(collapse_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(collapse_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&cid)));
    assert!(cx.debug_bounds("review-card-expanded").is_none());
    assert!(cx.debug_bounds("review-card-divider-top").is_none());
    assert!(cx.debug_bounds(toggle_sel).is_none());

    // A checklist row is opened the same way.
    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Task, cx));
    let task_sel: &'static str =
        Box::leak(format!("review-test-comment-{task_id}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(task_sel).is_some()
    }));
    let task_pos = cx.debug_bounds(task_sel).unwrap().center();
    simulate_double_click(cx, task_pos);
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&task_id)));
    assert!(cx.debug_bounds("review-card-expanded").is_some());
    assert!(cx.debug_bounds("review-sheet-task-note").is_some());

    let task_collapse_pos = cx.debug_bounds("review-card-collapse").unwrap().center();
    cx.simulate_mouse_move(task_collapse_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(task_collapse_pos, Modifiers::none());
    redraw(cx);
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&task_id)));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn collapsed_card_clamps_body_height_and_bottom_edge_drag_resizes_collapsed_only_up_to_content(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(
        &e,
        Some(&ch),
        "comment",
        "第一段长批注用于验证收起态最大高度翻倍至 128px。\n第二段继续增加纵向高度确保超过折叠阈值。\n第三段用于确认拖拽底边可以向上或向下调节高度。\n第四段再补一行文字拉高正文内容。\n第五段再补一行文字拉高正文内容。\n第六段再补一行文字拉高正文内容。\n第七段确保展开态完整内容显著超过收起态。\n第八段验证拖拽上限严格止步于完整内容高度。",
    );

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(900.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    let body_sel: &'static str = Box::leak(format!("review-test-card-body-{cid}").into_boxed_str());
    let resize_sel: &'static str =
        Box::leak(format!("review-test-card-resize-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
            && cx.debug_bounds(body_sel).is_some()
            && cx.debug_bounds(resize_sel).is_some()
    }));

    let collapsed_card_before = cx.debug_bounds(card_sel).unwrap();
    let collapsed_body_before = cx.debug_bounds(body_sel).unwrap();
    let body_h = f32::from(collapsed_body_before.size.height);
    assert!(
        (100.0..=128.5).contains(&body_h),
        "collapsed, as many whole rows as 128px hold, got {body_h}"
    );

    // Drag collapsed card bottom edge far downward (+500px): must grow up to natural full content
    // height and NEVER stretch into empty void past the content.
    let handle = cx.debug_bounds(resize_sel).unwrap().center();
    let far_target = handle + point(px(0.0), px(500.0));
    cx.simulate_mouse_move(handle, None::<MouseButton>, Modifiers::none());
    cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        handle + point(px(0.0), px(8.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    redraw(cx);
    cx.simulate_mouse_move(far_target, MouseButton::Left, Modifiers::none());
    redraw(cx);
    cx.simulate_mouse_up(far_target, MouseButton::Left, Modifiers::none());
    redraw(cx);
    let collapsed_card_maxed = cx.debug_bounds(card_sel).unwrap();
    assert!(
        f32::from(collapsed_card_maxed.size.height)
            > f32::from(collapsed_card_before.size.height) + 40.0,
        "dragging bottom edge must grow clamped collapsed card: before={collapsed_card_before:?}, maxed={collapsed_card_maxed:?}"
    );

    // Expand card: expanded mode has NO resize handle, fills naturally with uncapped content,
    // and collapsed max height must never exceed expanded card height.
    cx.update(|window, cx| view.update(cx, |v, cx| v.expand_card(&cid, window, cx)));
    redraw(cx);
    assert!(
        cx.debug_bounds(resize_sel).is_none(),
        "expanded card must not allow manual drag resize"
    );
    let expanded_bounds = cx.debug_bounds(card_sel).unwrap();
    assert!(
        f32::from(collapsed_card_maxed.size.height) <= f32::from(expanded_bounds.size.height) + 1.0,
        "collapsed drag max height must never exceed expanded height: collapsed_max={collapsed_card_maxed:?}, expanded={expanded_bounds:?}"
    );

    // Collapse back -> collapsed custom height is preserved; double-clicking bottom handle resets it.
    assert!(view.update(cx, |v, cx| v.collapse_card(&cid, cx)));
    redraw(cx);
    let collapsed_still_custom = cx.debug_bounds(card_sel).unwrap();
    assert!(
        (f32::from(collapsed_still_custom.size.height)
            - f32::from(collapsed_card_maxed.size.height))
        .abs()
            < 2.0,
        "collapsed custom height is preserved across expand/collapse"
    );
    let reset_pos = cx.debug_bounds(resize_sel).unwrap().center();
    simulate_double_click(cx, reset_pos);
    let collapsed_reset = cx.debug_bounds(card_sel).unwrap();
    assert!(
        (f32::from(collapsed_reset.size.height) - f32::from(collapsed_card_before.size.height))
            .abs()
            < 2.0,
        "double-clicking bottom handle resets collapsed height: before={collapsed_card_before:?}, reset={collapsed_reset:?}"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn expanded_card_shows_dividers_hover_only_retarget_and_omits_delete_and_agent(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "origin": "manual",
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "range": [0, 8],
            "body": "展开态分割线与悬浮操作测试",
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(360.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));

    // Collapsed card has no expanded dividers.
    assert!(cx.debug_bounds("review-card-divider-top").is_none());
    assert!(cx.debug_bounds("review-card-divider-mid").is_none());
    assert!(cx.debug_bounds("review-card-divider-bottom").is_none());

    // Expand while pointer is outside the card.
    cx.simulate_mouse_move(
        point(px(2.0), px(2.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    cx.update(|window, cx| view.update(cx, |v, cx| v.expand_card(&cid, window, cx)));
    redraw(cx);

    assert!(cx.debug_bounds("review-card-divider-top").is_some());
    assert!(cx.debug_bounds("review-card-divider-mid").is_some());
    assert!(cx.debug_bounds("review-card-divider-bottom").is_some());
    assert!(cx.debug_bounds("review-sheet-delete").is_none());
    assert!(cx.debug_bounds("review-sheet-hand-agent").is_none());
    assert!(
        cx.debug_bounds("review-sheet-retarget").is_none()
            && cx.debug_bounds("review-sheet-unbind").is_none(),
        "retarget and unbind must stay hidden until pointer enters expanded card"
    );

    // Move pointer inside the expanded card -> retarget & unbind appear.
    let inside = cx.debug_bounds(card_sel).unwrap().center();
    cx.simulate_mouse_move(inside, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    assert!(
        cx.debug_bounds("review-sheet-retarget").is_some()
            && cx.debug_bounds("review-sheet-unbind").is_some(),
        "retarget and unbind must appear while pointer hovers inside expanded card"
    );
    assert!(cx.debug_bounds("review-sheet-delete").is_none());
    assert!(cx.debug_bounds("review-sheet-hand-agent").is_none());

    // Move pointer back outside the card -> retarget & unbind hide again.
    cx.simulate_mouse_move(
        point(px(2.0), px(2.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    redraw(cx);
    assert!(
        cx.debug_bounds("review-sheet-retarget").is_none()
            && cx.debug_bounds("review-sheet-unbind").is_none(),
        "retarget and unbind must hide when pointer leaves expanded card"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn expanded_card_hover_menu_hides_only_over_editing_body_and_exiting_edit_keeps_toggle_open(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "编辑态悬浮菜单规则测试");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(800.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let head_sel: &'static str = Box::leak(format!("review-test-card-head-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(head_sel).is_some()
    }));

    // 1. Expanded reading mode: hovering card shows HoverCard.
    cx.update(|window, cx| view.update(cx, |v, cx| v.expand_card(&cid, window, cx)));
    redraw(cx);
    let read_body_pos = cx
        .debug_bounds("review-card-inline-body")
        .expect("reading body")
        .center();
    cx.simulate_mouse_move(read_body_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_some(),
        "expanded reading-mode card must show HoverCard on hover"
    );

    // 2. Click body to enter Content Editing mode while hovering the body -> HoverCard hides.
    cx.simulate_click(read_body_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    let editor_pos = cx
        .debug_bounds("review-sheet-editor")
        .expect("editing body")
        .center();
    cx.simulate_mouse_move(editor_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_none(),
        "hovering editing body during Content Editing must suppress HoverCard"
    );

    // 3. Move pointer onto card header while STILL editing -> HoverCard appears!
    let head_pos = cx.debug_bounds(head_sel).unwrap().center();
    cx.simulate_mouse_move(head_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_some(),
        "hovering non-body areas of an actively edited card must still show HoverCard"
    );

    // 4. Move pointer back over editing body -> HoverCard hides immediately again.
    cx.simulate_mouse_move(editor_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_none(),
        "moving back onto editing body must dismiss HoverCard"
    );

    // 5. Type and press Escape -> auto-saves, exits editing, and KEEPS Toggle expanded.
    cx.simulate_input("·已保存");
    redraw(cx);
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );
    assert!(
        view.read_with(cx, |v, _| v.is_card_expanded(&cid)),
        "exiting Content Editing must not auto-collapse Toggle"
    );
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        read_comment_rich_raw(&e, &cid).plain_text() == "编辑态悬浮菜单规则测试·已保存"
    }));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// The author has to be asked before the comment goes to the Agent
/// (`agent_bridge::ready`): until then it does not go, and the note written
/// for the Agent is there again the next time; once they agree it goes by
/// itself, note and all.
#[gpui::test]
fn a_note_for_the_agent_is_kept_while_the_author_is_asked_first(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "先问一句再交给 Agent");
    let dispatched: Rc<RefCell<Vec<CommentAgentRequest>>> = Rc::default();
    let agreed = Rc::new(std::cell::Cell::new(false));
    type Then = Box<dyn FnOnce(&mut gpui::App)>;
    let waiting: Rc<RefCell<Option<Then>>> = Rc::default();
    let (went, asks, waits) = (dispatched.clone(), agreed.clone(), waiting.clone());
    cx.update(|cx| {
        agent_bridge::register(
            Box::new(move |req, _| {
                went.borrow_mut().push(req);
                Ok("conv-asked-first".to_owned())
            }),
            Box::new(|_, _| false),
            cx,
        );
        agent_bridge::set_ready(
            Box::new(move |then, _| {
                if !asks.get() {
                    *waits.borrow_mut() = Some(then);
                }
                asks.get()
            }),
            cx,
        );
    });
    let (_view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(960.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    let card: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card).is_some()
    }));
    // The pointer to the card, to 「交给 Agent」 on it, and into the note.
    let to_note = |cx: &mut VisualTestContext| {
        let at = cx.debug_bounds(card).unwrap().center();
        cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        redraw(cx);
        cx.executor().advance_clock(Duration::from_millis(260));
        redraw(cx);
        let row = cx.debug_bounds("review-hover-hand-agent").unwrap();
        cx.simulate_mouse_move(row.center(), None::<MouseButton>, Modifiers::none());
        redraw(cx);
        redraw(cx);
        let note = cx.debug_bounds("review-agent-sub-box").unwrap().center();
        cx.simulate_mouse_move(note, None::<MouseButton>, Modifiers::none());
        redraw(cx);
        cx.simulate_click(note, Modifiers::none());
        redraw(cx);
    };
    // The keyboard is somewhere else, and so is the pointer.
    let away = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.blur(cx));
        cx.simulate_mouse_move(
            point(px(2.0), px(2.0)),
            None::<MouseButton>,
            Modifiers::none(),
        );
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(400));
            redraw(cx);
        }
        assert!(cx.debug_bounds("review-agent-sub-box").is_none());
    };
    let not_now = |cx: &mut VisualTestContext| {
        cx.simulate_input("只看环境描写");
        redraw(cx);
        cx.simulate_keystrokes("secondary-enter");
        assert!(wait_for(cx, |_| waiting.borrow().is_some()));
        // The question has the keyboard until it is answered.
        waiting.borrow_mut().take();
        assert!(dispatched.borrow().is_empty());
        away(cx);
    };
    to_note(cx);
    not_now(cx);
    // Esc in it lets a kept note go, as it does any other: written again,
    // the words are there once.
    to_note(cx);
    cx.simulate_keystrokes("escape");
    away(cx);
    to_note(cx);
    not_now(cx);

    // The next time the note is there, and yes sends the two of them.
    to_note(cx);
    cx.simulate_keystrokes("secondary-enter");
    assert!(wait_for(cx, |_| waiting.borrow().is_some()));
    agreed.set(true);
    let then = waiting.borrow_mut().take().unwrap();
    cx.update(|_, cx| then(cx));
    assert!(wait_for(cx, |_| !dispatched.borrow().is_empty()));
    assert_eq!(dispatched.borrow().len(), 1);
    assert_eq!(dispatched.borrow()[0].comment_id, cid);
    assert_eq!(dispatched.borrow()[0].extra_note, "只看环境描写");
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn hover_menu_hand_to_agent_survives_gap_crossing_and_dispatches_note(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let cid = comment(&e, Some(&ch), "comment", "交给Agent穿越间隙测试");

    let dispatched: Rc<RefCell<Option<CommentAgentRequest>>> = Rc::default();
    let dispatched_out = dispatched.clone();
    cx.update(|cx| {
        agent_bridge::register(
            Box::new(move |req, _| {
                *dispatched_out.borrow_mut() = Some(req);
                Ok("conv-gap-test".to_owned())
            }),
            Box::new(|_, _| false),
            cx,
        );
    });

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(960.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));

    // Hover card to open HoverCard.
    let card_pos = cx.debug_bounds(card_sel).unwrap().center();
    cx.simulate_mouse_move(card_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    let hand_bounds = cx
        .debug_bounds("review-hover-hand-agent")
        .expect("Hand to Agent row in HoverCard");

    // Hover Hand to Agent row -> sub-box appears on next redraw.
    cx.simulate_mouse_move(hand_bounds.center(), None::<MouseButton>, Modifiers::none());
    redraw(cx);
    redraw(cx);
    let sub_box = cx
        .debug_bounds("review-agent-sub-box")
        .expect("agent note sub-box beside HoverCard");

    // Move pointer into the gap between HoverCard and sub-box and linger 120ms.
    let hover_card = cx.debug_bounds("review-hover-card").unwrap();
    let gap_x = if sub_box.left() >= hover_card.right() {
        (f32::from(hover_card.right()) + f32::from(sub_box.left())) * 0.5
    } else {
        (f32::from(sub_box.right()) + f32::from(hover_card.left())) * 0.5
    };
    let gap_pos = point(px(gap_x), sub_box.center().y);
    cx.simulate_mouse_move(gap_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(120));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_some()
            && cx.debug_bounds("review-agent-sub-box").is_some(),
        "HoverCard and agent sub-box must remain open while pointer crosses the gap"
    );

    // Enter sub-box, click input field, type a note, and press Enter to dispatch.
    let input_pos = sub_box.center();
    cx.simulate_mouse_move(input_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.simulate_click(input_pos, Modifiers::none());
    redraw(cx);
    cx.simulate_input("请重点润色环境描写");
    redraw(cx);
    cx.simulate_keystrokes("secondary-enter");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        dispatched.borrow().is_some()
    }));
    let req = dispatched.borrow().clone().unwrap();
    assert_eq!(req.comment_id, cid);
    assert_eq!(req.extra_note, "请重点润色环境描写");

    // After submission, HoverCard dismisses and hovering again later still works.
    redraw(cx);
    assert!(cx.debug_bounds("review-hover-card").is_none());
    cx.simulate_mouse_move(
        point(px(2.0), px(2.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    redraw(cx);
    cx.simulate_mouse_move(card_pos, None::<MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
    assert!(
        cx.debug_bounds("review-hover-card").is_some(),
        "HoverCard must remain usable on subsequent hovers after Hand to Agent submit"
    );

    let _ = view;
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn multiple_cards_expand_simultaneously_and_toggle_all_button_sits_right_of_current(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let c1 = comment(&e, Some(&ch), "comment", "第一条同时展开批注");
    let c2 = comment(&e, Some(&ch), "comment", "第二条同时展开批注");

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(360.0), px(900.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let t1_sel: &'static str = Box::leak(format!("review-test-comment-{c1}").into_boxed_str());
    let t2_sel: &'static str = Box::leak(format!("review-test-comment-{c2}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(t1_sel).is_some()
            && cx.debug_bounds(t2_sel).is_some()
            && cx.debug_bounds("review-test-scope").is_some()
            && cx.debug_bounds("review-toggle-all").is_some()
    }));

    // Toggle All sits immediately to the right of `current` (`scope`) on the same header row.
    let scope_b = cx.debug_bounds("review-test-scope").unwrap();
    let toggle_all_b = cx.debug_bounds("review-toggle-all").unwrap();
    assert!(
        toggle_all_b.left() >= scope_b.right() - px(1.0)
            && (f32::from(toggle_all_b.center().y) - f32::from(scope_b.center().y)).abs() < 4.0,
        "toggle-all button must sit right of current scope button: scope={scope_b:?}, toggle_all={toggle_all_b:?}"
    );

    // Expanding c1 and c2 to be read keeps both expanded concurrently.
    for id in [&c1, &c2] {
        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.expand_card(id, window, cx));
        });
        redraw(cx);
    }
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&c1)
        && v.is_card_expanded(&c2)));
    assert_eq!(view.read_with(cx, |v, _| v.expanded_count()), 2);

    // Clicking Toggle All collapses every expanded card.
    let all_pos = cx.debug_bounds("review-toggle-all").unwrap().center();
    cx.simulate_mouse_move(all_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(all_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.expanded_count()), 0);
    assert!(cx.debug_bounds("review-card-expanded").is_none());

    // Clicking Toggle All again expands all visible cards together.
    cx.simulate_click(all_pos, Modifiers::none());
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&c1)
        && v.is_card_expanded(&c2)));
    assert_eq!(view.read_with(cx, |v, _| v.expanded_count()), 2);

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn scrolling_over_expanded_card_body_and_editor_scrolls_review_list(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let mut ids = Vec::new();
    for i in 0..8 {
        ids.push(comment(
            &e,
            Some(&ch),
            "comment",
            &format!(
                "第 {i} 条批注正文，用于验证展开态列表滚动。\n补充第二行文字确保列表超出视口高度。"
            ),
        ));
    }
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(360.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == ids.len()));
    let first = view.read_with(cx, |v, _| v.listing().open[0].items[0].id.clone());

    let first_sel: &'static str =
        Box::leak(format!("review-test-comment-{first}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(first_sel).is_some()
    }));

    // 1. Expand card into reading mode and scroll directly over its content body.
    cx.update(|window, cx| view.update(cx, |v, cx| v.expand_card(&first, window, cx)));
    redraw(cx);
    let card_top_before = f32::from(cx.debug_bounds(first_sel).unwrap().top());
    let body_pos = cx
        .debug_bounds("review-card-inline-body")
        .expect("expanded reading body")
        .center();
    cx.simulate_event(ScrollEvent {
        position: body_pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-90.0))),
        modifiers: Modifiers::none(),
        ..ScrollEvent::default()
    });
    redraw(cx);
    let card_top_after_read_scroll = f32::from(cx.debug_bounds(first_sel).unwrap().top());
    assert!(
        card_top_after_read_scroll < card_top_before - 20.0,
        "scrolling over expanded reading body must scroll the card list: before={card_top_before}, after={card_top_after_read_scroll}"
    );

    // Scroll back to top, click into active CommentEditor, and verify scrolling over editor works too.
    cx.simulate_event(ScrollEvent {
        position: body_pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(120.0))),
        modifiers: Modifiers::none(),
        ..ScrollEvent::default()
    });
    redraw(cx);
    let click_body = cx.debug_bounds("review-card-inline-body").unwrap().center();
    cx.simulate_mouse_move(click_body, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(click_body, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(first.clone())
    );
    let card_top_before_edit_scroll = f32::from(cx.debug_bounds(first_sel).unwrap().top());
    let editor_pos = cx
        .debug_bounds("review-sheet-editor")
        .expect("active expanded comment editor")
        .center();
    cx.simulate_event(ScrollEvent {
        position: editor_pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-90.0))),
        modifiers: Modifiers::none(),
        ..ScrollEvent::default()
    });
    redraw(cx);
    let card_top_after_edit_scroll = f32::from(cx.debug_bounds(first_sel).unwrap().top());
    assert!(
        card_top_after_edit_scroll < card_top_before_edit_scroll - 20.0,
        "scrolling over active expanded CommentEditor must scroll the card list: before={card_top_before_edit_scroll}, after={card_top_after_edit_scroll}"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn status_filter_defaults_to_both_with_single_filter_open_toggle_and_micro_timestamp_footer(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let c_open = comment(&e, Some(&ch), "comment", "未解决批注");
    let c_done = comment(&e, Some(&ch), "comment", "已解决批注");
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": c_done, "status": "resolved"}),
    );

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(360.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let open_sel: &'static str =
        Box::leak(format!("review-test-comment-{c_open}").into_boxed_str());
    let done_sel: &'static str =
        Box::leak(format!("review-test-comment-{c_done}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(open_sel).is_some()
            && cx.debug_bounds(done_sel).is_some()
            && cx.debug_bounds("review-filter-open").is_some()
    }));

    // Default shows Both (StatusFilter::All) with a single Filter Open toggle button.
    assert_eq!(
        view.read_with(cx, |v, _| v.status_filter()),
        StatusFilter::All
    );

    // Expand open comment and verify compact micro timestamp footer.
    cx.update(|window, cx| view.update(cx, |v, cx| v.expand_card(&c_open, window, cx)));
    redraw(cx);
    let footer = cx
        .debug_bounds("review-card-footer")
        .expect("timestamp-only footer on expanded card");
    assert!(
        f32::from(footer.size.height) <= 18.0,
        "expanded footer must use compact micro typography for timestamps only, got {:?}",
        footer.size.height
    );

    // Clicking Filter Open toggles to open-only and hides the resolved card.
    let filter_pos = cx.debug_bounds("review-filter-open").unwrap().center();
    cx.simulate_mouse_move(filter_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(filter_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.status_filter()),
        StatusFilter::Open
    );
    assert!(cx.debug_bounds(open_sel).is_some());
    assert!(cx.debug_bounds(done_sel).is_none());

    // Clicking Filter Open again restores Both (open + resolved).
    cx.simulate_click(filter_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.status_filter()),
        StatusFilter::All
    );
    assert!(cx.debug_bounds(open_sel).is_some());
    assert!(cx.debug_bounds(done_sel).is_some());

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

#[gpui::test]
fn clicking_expanded_card_body_places_caret_at_clicked_position_while_collapsed_dblclick_places_at_end(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。");
    let body_text = "第一行开头到结尾\n第二行中间位置测试\n第三行末尾文字";
    let cid = comment(&e, Some(&ch), "comment", body_text);

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(360.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));

    let card_sel: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));

    // 1. Double-clicking a collapsed card expands and puts caret at the end of the text.
    let collapsed_b = cx.debug_bounds(card_sel).unwrap();
    let words_sel: &'static str =
        Box::leak(format!("review-test-card-body-{cid}").into_boxed_str());
    // The middle of three lines, from where the words begin.
    let line2 = cx.debug_bounds(words_sel).unwrap().size.height / 2.0 - px(8.0);
    let top_left_collapsed = point(collapsed_b.left() + px(16.0), collapsed_b.top() + px(16.0));
    simulate_double_click(cx, top_left_collapsed);
    redraw(cx);
    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    let max_cursor = editor.read_with(cx, |ed, cx| {
        ed.prose_editor().read(cx).book().chapters[0]
            .doc
            .max_cursor()
    });
    let dbl_caret = editor.read_with(cx, |ed, cx| ed.prose_editor().read(cx).selection().head);
    assert_eq!(
        dbl_caret, max_cursor,
        "double-clicking a collapsed card must place caret at the end"
    );

    // Exit editing (keeping card expanded).
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&cid)));
    assert!(view.read_with(cx, |v, _| v.sheet_id().is_none()));

    // 2. Clicking near the start of line 1 places caret at/near the beginning (not the end).
    let body_b = cx
        .debug_bounds("review-card-inline-body")
        .expect("expanded reading body");
    let line1_start = point(body_b.left() + px(2.0), body_b.top() + px(8.0));
    cx.simulate_mouse_move(line1_start, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(line1_start, Modifiers::none());
    redraw(cx);
    redraw(cx);
    let ed1 = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    let caret_start = ed1.read_with(cx, |ed, cx| ed.prose_editor().read(cx).selection().head);
    assert!(
        caret_start <= 1,
        "clicking near start of line 1 on expanded body must place caret at start, got {caret_start} (max={max_cursor})"
    );

    // 3. Exit editing and click the middle of line 2 -> caret lands inside line 2!
    cx.simulate_keystrokes("escape");
    redraw(cx);
    let body_b = cx.debug_bounds("review-card-inline-body").unwrap();
    let line2_mid = point(body_b.left() + px(56.0), body_b.top() + line2);
    cx.simulate_mouse_move(line2_mid, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(line2_mid, Modifiers::none());
    redraw(cx);
    redraw(cx);
    let ed2 = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    let caret_mid = ed2.read_with(cx, |ed, cx| ed.prose_editor().read(cx).selection().head);
    let line1_end = "第一行开头到结尾".chars().count();
    let line2_end = "第一行开头到结尾\n第二行中间位置测试".chars().count();
    assert!(
        caret_mid > line1_end && caret_mid < line2_end,
        "clicking middle of line 2 on expanded body must place caret inside line 2 ({line1_end}..{line2_end}), got {caret_mid}"
    );
    // Typing inserts right at that clicked position rather than at the end!
    cx.simulate_input("★");
    redraw(cx);
    let edited = ed2.read_with(cx, |ed, cx| ed.text(cx));
    assert!(
        edited.contains('★') && !edited.ends_with('★'),
        "typing after clicking middle of expanded body must insert at clicked caret, got {edited:?}"
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// A chapter of five paragraphs, and a comment on some words of the third.
fn amid_paragraphs(e: &Env, body: &str) -> String {
    let (first, second, held) = (
        "天还没有亮，巷口的灯先灭了。",
        "他把门板一块一块卸下来，靠在墙边。",
        "钟楼停在三点一刻，没有人去拨它。",
    );
    let ch = chapter(
        e,
        "第一章",
        &format!("{first}\n{second}\n{held}\n雨是后半夜停的。\n码头上还没有人。"),
    );
    let from = first.chars().count() + second.chars().count() + 2;
    out(
        &e.ws,
        "comment.create",
        json!({
            "book": e.book,
            "origin": "manual",
            "target": {"kind": "entry", "id": ch},
            "module": "mod-prose",
            "range": [from, from + 8],
            "body": body,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Rests on `at` till the card's menu is there.
fn rest_on(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_move(at, None::<gpui::MouseButton>, Modifiers::none());
    redraw(cx);
    cx.executor().advance_clock(Duration::from_millis(260));
    redraw(cx);
}

/// 2026-12-31 (author): what opens a card is in the menu beside it. Opened,
/// the paragraphs around the words come in over and under them, its field is
/// tall and has the caret, and all of it is in sight.
#[gpui::test]
fn a_card_is_opened_from_its_menu_with_the_prose_around_its_words(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let cid = amid_paragraphs(&e, "这里要不要先交代时间");
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(800.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    let card: &'static str = Box::leak(format!("review-test-comment-{cid}").into_boxed_str());
    let head: &'static str = Box::leak(format!("review-test-card-head-{cid}").into_boxed_str());
    let words: &'static str = Box::leak(format!("review-test-card-body-{cid}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(head).is_some()
    }));
    let before = cx.debug_bounds(card).unwrap();
    let words_before = cx.debug_bounds(words).unwrap();
    assert!(cx.debug_bounds("review-passage-0").is_none());
    assert!(cx.debug_bounds("review-hover-expand").is_none());

    let at = cx.debug_bounds(head).unwrap().center();
    rest_on(cx, at);
    click(cx, "review-hover-expand");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("review-passage-0").is_some()
    }));
    for _ in 0..6 {
        redraw(cx);
    }
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&cid)));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    for paragraph in [
        "review-passage--2",
        "review-passage--1",
        "review-passage-0",
        "review-passage-1",
        "review-passage-2",
    ] {
        assert!(cx.debug_bounds(paragraph).is_some(), "{paragraph}");
    }
    let open = cx.debug_bounds(card).unwrap();
    let field = cx.debug_bounds("review-sheet-editor").unwrap();
    assert!(open.size.height > before.size.height + px(200.0));
    assert!(
        field.size.height > words_before.size.height + px(80.0),
        "{field:?} {words_before:?}"
    );
    let list = cx.debug_bounds("review-test-list").unwrap();
    assert!(
        open.top() >= list.top() - px(1.0) && open.bottom() <= list.bottom() + px(1.0),
        "{open:?} {list:?}"
    );

    // The caret is in it, after the words; and it stays as tall once they
    // are only read.
    cx.simulate_input("？");
    redraw(cx);
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &cid).plain_text() == "这里要不要先交代时间？"
    }));
    redraw(cx);
    let read = cx.debug_bounds(card).unwrap();
    assert!((read.size.height - open.size.height).abs() < px(2.0));

    // The same row puts it back.
    let at = cx.debug_bounds(head).unwrap().center();
    rest_on(cx, at);
    click(cx, "review-hover-expand");
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&cid)));
    redraw(cx);
    let after = cx.debug_bounds(card).unwrap();
    assert!((after.size.height - before.size.height).abs() < px(2.0));

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// Two cards opened one after the other: a screen reader finds each control
/// once (GPUI stops a debug build at two of one id), while they move and
/// after.
#[gpui::test]
fn two_opened_cards_name_their_controls_apart(cx: &mut TestAppContext) {
    use gpui::{px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let all = [amid_paragraphs(&e, "第一条"), amid_paragraphs(&e, "第二条")];
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(900.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    cx.simulate_accessibility_activation();
    let name = |of: &str, id: &str| -> &'static str {
        Box::leak(format!("review-test-{of}-{id}").into_boxed_str())
    };
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(name("card-head", &all[1])).is_some()
    }));
    for id in all.iter().rev() {
        // The one under an opened card comes in at the foot of the list.
        let foot = cx.debug_bounds("review-test-list").unwrap().bottom();
        while cx
            .debug_bounds(name("card-head", id))
            .is_none_or(|head| head.bottom() > foot)
        {
            cx.simulate_event(gpui::ScrollEvent {
                position: gpui::point(px(160.0), foot - px(200.0)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-20.0))),
                ..Default::default()
            });
            redraw(cx);
        }
        let at = cx.debug_bounds(name("card-head", id)).unwrap().center();
        // Once to be over it, once for its menu: what was under the pointer
        // moved away as the list did.
        rest_on(cx, at - gpui::point(px(1.0), px(0.0)));
        rest_on(cx, at);
        click(cx, "review-hover-expand");
        for _ in 0..12 {
            cx.executor().advance_clock(Duration::from_millis(40));
            redraw(cx);
        }
        // Each has the whole column: the one before it goes back.
        for other in &all {
            assert_eq!(
                view.read_with(cx, |v, _| v.is_card_expanded(other)),
                other == id
            );
        }
    }

    // 「全部展开」 has them all open: the first time puts back the one that is.
    for open in [0, 2] {
        view.update_in(cx, |v, window, cx| v.toggle_all_cards(window, cx));
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.expanded_count()), open);
    }
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// 2026-12-31 (author): a card has 「展开」 beside its ring while the pointer
/// is on it, and nothing in the head moves for it.
#[gpui::test]
fn a_card_under_the_pointer_has_its_button_beside_the_ring(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let e = env();
    let cid = amid_paragraphs(&e, "这里要不要先交代时间");
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.simulate_resize(size(px(320.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    let name = |of: &str| -> &'static str {
        Box::leak(format!("review-test-{of}-{cid}").into_boxed_str())
    };
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(name("card-head")).is_some()
    }));
    let ring = cx.debug_bounds(name("card-check")).unwrap();
    assert!(cx.debug_bounds(name("card-open")).is_none());

    let on_words = cx.debug_bounds(name("card-body")).unwrap().center();
    cx.simulate_mouse_move(on_words, None::<gpui::MouseButton>, Modifiers::none());
    redraw(cx);
    let button = cx.debug_bounds(name("card-open")).unwrap();
    assert_eq!(cx.debug_bounds(name("card-check")).unwrap(), ring);
    assert!(button.right() <= ring.left() && ring.left() - button.right() < px(8.0));

    let nowhere = cx.debug_bounds("review-test-list").unwrap().bottom_right();
    cx.simulate_mouse_move(
        nowhere - gpui::point(px(4.0), px(4.0)),
        None::<gpui::MouseButton>,
        Modifiers::none(),
    );
    redraw(cx);
    assert!(cx.debug_bounds(name("card-open")).is_none());

    cx.simulate_mouse_move(on_words, None::<gpui::MouseButton>, Modifiers::none());
    redraw(cx);
    click(cx, name("card-open"));
    assert!(view.read_with(cx, |v, _| v.is_card_expanded(&cid)));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// 2026-12-31 (author): a long comment opened out is gone through inside its
/// field. The prose it is on stays over it, the end of it, where the caret
/// is, is in sight, and read or written in it is as high and at the same
/// place.
#[gpui::test]
fn a_long_comment_opened_out_keeps_its_prose_in_sight(cx: &mut TestAppContext) {
    use gpui::{point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let said = (1..=80)
        .map(|n| format!("第{n}行"))
        .collect::<Vec<_>>()
        .join("\n");
    let cid = amid_paragraphs(&e, &said);
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(900.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    cx.simulate_accessibility_activation();
    let name = |of: &str| -> &'static str {
        Box::leak(format!("review-test-{of}-{cid}").into_boxed_str())
    };
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(name("card-head")).is_some()
    }));
    let at = cx.debug_bounds(name("card-head")).unwrap().center();
    rest_on(cx, at);
    click(cx, "review-hover-expand");
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("review-passage-0").is_some()
    }));
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..8 {
            redraw(cx);
        }
    };
    settle(cx);
    let list = cx.debug_bounds("review-test-list").unwrap();
    let within = |what: gpui::Bounds<gpui::Pixels>| {
        what.top() >= list.top() - px(1.0) && what.bottom() <= list.bottom() + px(1.0)
    };
    let open = cx.debug_bounds(name("comment")).unwrap();
    assert!(within(open), "{open:?} {list:?}");
    assert!(within(cx.debug_bounds("review-passage-0").unwrap()));

    // It opens at the caret, after the last of the words: a click at its
    // foot is there too.
    let line_of = |star: &str| -> usize {
        read_comment_rich_raw(&e, &cid)
            .plain_text()
            .lines()
            .position(|line| line.contains(star))
            .map_or(0, |n| n + 1)
    };
    let field = cx.debug_bounds("review-sheet-editor").unwrap();
    let last = point(field.right() - px(4.0), field.bottom() - px(8.0));
    cx.simulate_mouse_move(last, None::<gpui::MouseButton>, Modifiers::none());
    cx.simulate_click(last, Modifiers::none());
    settle(cx);
    cx.simulate_input("☆");
    settle(cx);
    assert_eq!(cx.debug_bounds(name("comment")).unwrap(), open);
    assert!(within(cx.debug_bounds("review-passage-0").unwrap()));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(wait_for(cx, |_| line_of("☆") == 80));
    assert!(view.read_with(cx, |v, _| v.sheet_id().is_none()));
    settle(cx);
    let read = cx.debug_bounds(name("comment")).unwrap();
    assert!((read.size.height - open.size.height).abs() < px(2.0));

    // Still at its foot: a click there goes on there, not at the top.
    let words = cx.debug_bounds(name("card-body")).unwrap();
    let foot = point(words.left() + px(30.0), words.bottom() - px(24.0));
    cx.simulate_mouse_move(foot, None::<gpui::MouseButton>, Modifiers::none());
    cx.simulate_click(foot, Modifiers::none());
    settle(cx);
    cx.simulate_input("★");
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(wait_for(cx, |_| line_of("★") != 0));
    assert!(line_of("★") >= 78, "{}", line_of("★"));

    // The wheel goes through it, and the card stays.
    cx.simulate_mouse_move(words.center(), None::<gpui::MouseButton>, Modifiers::none());
    cx.simulate_event(gpui::ScrollEvent {
        position: words.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(5000.0))),
        ..Default::default()
    });
    settle(cx);
    assert!((cx.debug_bounds(name("comment")).unwrap().top() - read.top()).abs() < px(2.0));
    let top = point(words.left() + px(30.0), words.top() + px(16.0));
    cx.simulate_mouse_move(top, None::<gpui::MouseButton>, Modifiers::none());
    cx.simulate_click(top, Modifiers::none());
    settle(cx);
    cx.simulate_input("◎");
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(wait_for(cx, |_| line_of("◎") != 0));
    assert_eq!(line_of("◎"), 1);
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// 2026-12-31 (author): the words of a card are written in where they stand,
/// from the place clicked, and the card stays as it is; words longer than
/// it shows are gone through inside.
#[gpui::test]
fn the_words_of_a_card_are_written_in_where_they_stand(cx: &mut TestAppContext) {
    use gpui::{point, px, size};

    bind_comment_editor_keys(cx);
    let e = env();
    let short = amid_paragraphs(&e, "开头和结尾");
    let long = comment(
        &e,
        None,
        "comment",
        &(1..=20)
            .map(|n| format!("第{n}行"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(800.0)));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    for (id, first_line) in [(&short, true), (&long, false)] {
        let card: &'static str = Box::leak(format!("review-test-comment-{id}").into_boxed_str());
        let words: &'static str = Box::leak(format!("review-test-card-body-{id}").into_boxed_str());
        assert!(wait_for(cx, |cx| {
            redraw(cx);
            cx.debug_bounds(words).is_some()
        }));
        let before = cx.debug_bounds(card).unwrap();
        let said = read_comment_rich_raw(&e, id).plain_text();
        let shown = cx.debug_bounds(words).unwrap();
        let at = point(shown.left() + px(13.0), shown.top() + px(16.0));
        cx.simulate_mouse_move(at, None::<gpui::MouseButton>, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        redraw(cx);
        redraw(cx);
        assert_eq!(
            view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
            Some(id.clone())
        );
        assert!(!view.read_with(cx, |v, _| v.is_card_expanded(id)));
        assert!(cx.debug_bounds("review-card-field").is_some());
        assert!(cx.debug_bounds("review-passage-0").is_none());
        let open = cx.debug_bounds(card).unwrap();
        assert!(
            (open.size.height - before.size.height).abs() < px(2.0)
                && (open.top() - before.top()).abs() < px(2.0),
            "{first_line}: {before:?} {open:?}"
        );
        // Its menu does not come over the field.
        rest_on(cx, at);
        assert!(cx.debug_bounds("review-hover-card").is_none());

        cx.simulate_input("★");
        redraw(cx);
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert!(view.read_with(cx, |v, _| v.sheet_id().is_none()));
        assert!(!view.read_with(cx, |v, _| v.is_card_expanded(id)));
        assert!(wait_for(cx, |_| {
            let now = read_comment_rich_raw(&e, id).plain_text();
            let star = now.chars().position(|c| c == '★');
            now.replace('★', "") == said && star.is_some_and(|at| at <= 2)
        }));
    }
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// 2026-12-31 (author): beside the filled list too, the words a comment is
/// on have their paragraphs around them.
#[gpui::test]
fn the_sheet_has_the_prose_around_the_words(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let e = env();
    let amid = amid_paragraphs(&e, "这里要不要先交代时间");
    let alone = chapter(&e, "第二章", "雨夜");
    let alone = comment(&e, Some(&alone), "comment", "只有这两个字");
    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    assert!(wait_for(cx, |cx| listed_ids(&view, cx).len() == 2));
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&amid, window, cx)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("review-sheet-passage").is_some()
    }));
    redraw(cx);
    for paragraph in ["review-passage--1", "review-passage-0", "review-passage-1"] {
        assert!(cx.debug_bounds(paragraph).is_some(), "{paragraph}");
    }
    // It is as high as its text: the field is right under it.
    let (passage, field) = (
        cx.debug_bounds("review-sheet-passage").unwrap(),
        cx.debug_bounds("review-sheet-editor").unwrap(),
    );
    assert!(passage.size.height > px(80.0), "{passage:?}");
    assert!(
        field.top() > passage.bottom() && field.top() < passage.bottom() + px(80.0),
        "{passage:?} {field:?}"
    );

    // Nothing around the words: they stand as they did.
    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&alone, window, cx)));
    for _ in 0..4 {
        redraw(cx);
    }
    assert!(cx.debug_bounds("review-sheet-editor").is_some());
    assert!(cx.debug_bounds("review-sheet-passage").is_none());
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}

/// Waits until the clock has moved on to the next second: comments keep
/// their times in seconds.
fn next_second() {
    let start = dr_model::Timestamp::now();
    while dr_model::Timestamp::now() == start {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 2026-12-17 (D.md 1.4): 「按更新时间」 lists the comment changed last
/// first, an edit counting, as the 0.1 client's second sort did; 「最新优先」
/// still goes by when each was written. In a flat list too.
#[gpui::test]
fn the_updated_sort_puts_the_comment_changed_last_first(cx: &mut TestAppContext) {
    use dr_view_review::{GroupMode, SortOrder};

    let e = env();
    let early = comment(&e, None, "note", "先写的");
    next_second();
    let late = comment(&e, None, "note", "后写的");
    next_second();
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": early, "body": "先写的，后来改过"}),
    );

    let (view, _, cx) = open_tab(cx, &e, None);
    assert!(wait_for(cx, |cx| ids(&view, cx).concat()
        == ["后写的", "先写的，后来改过"]
        || ids(&view, cx).concat() == ["先写的，后来改过", "后写的"]));
    view.update(cx, |v, cx| v.set_sort_order(SortOrder::Newest, cx));
    assert_eq!(ids(&view, cx).concat(), ["后写的", "先写的，后来改过"]);
    view.update(cx, |v, cx| v.set_sort_order(SortOrder::Updated, cx));
    assert_eq!(ids(&view, cx).concat(), ["先写的，后来改过", "后写的"]);
    assert_eq!(
        view.read_with(cx, |v, _| v.sort_order()),
        SortOrder::Updated
    );

    view.update(cx, |v, cx| v.set_group_mode(GroupMode::Flat, cx));
    redraw(cx);
    let top = |cx: &mut VisualTestContext, id: &str| {
        let sel: &'static str = Box::leak(format!("review-test-comment-{id}").into_boxed_str());
        cx.debug_bounds(sel).expect("card drawn").top()
    };
    assert!(
        top(cx, &early) < top(cx, &late),
        "the flat list puts the comment changed last first"
    );
    view.update(cx, |v, cx| v.set_sort_order(SortOrder::Newest, cx));
    redraw(cx);
    assert!(top(cx, &late) < top(cx, &early));
}

/// 2026-12-17 (D.md 1.3): a card is a stop for Tab; Shift+F10 or the menu
/// key opens its source card with the keyboard in it, on its first row;
/// ↑↓ walk the rows and Enter runs one: edit, resolve and delete all work
/// without the pointer. Esc closes the card and the keyboard is back on
/// the comment's card.
#[gpui::test]
fn shift_f10_opens_a_cards_actions_for_the_keyboard(cx: &mut TestAppContext) {
    use gpui::{Focusable as _, px, size};

    bind_comment_editor_keys(cx);
    cx.update(|cx| cx.bind_keys(dr_ui::components::hover_card::key_bindings()));
    let e = env();
    let one = chapter(&e, "一", "雨夜，钟楼停了。");
    comment(&e, Some(&one), "note", "第一条");
    comment(&e, Some(&one), "note", "第二条");
    let (view, _, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(800.0), px(800.0)));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        ids(&view, cx).concat().len() == 2
    }));
    let order: Vec<String> = view.read_with(cx, |v, _| {
        v.listing()
            .open
            .iter()
            .flat_map(|g| g.items.iter().map(|i| i.id.clone()))
            .collect()
    });
    let focused =
        |cx: &mut VisualTestContext| cx.update(|window, cx| view.read(cx).focused_card(window));
    let keyed = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, cx| {
            v.keyed_card(cx)
                .map(|c| (c.to_owned(), v.keyed_row(cx).map(|r| r.to_string())))
        })
    };
    let press = |cx: &mut VisualTestContext, keys: &str| {
        cx.simulate_keystrokes(keys);
        redraw(cx);
    };

    // Tab: from the list onto its first card, on to the next and back.
    cx.update(|window, cx| window.focus(&view.read(cx).focus_handle(cx), cx));
    press(cx, "tab");
    assert_eq!(focused(cx).as_ref(), Some(&order[0]));
    press(cx, "tab");
    assert_eq!(focused(cx).as_ref(), Some(&order[1]));
    press(cx, "shift-tab");
    assert_eq!(focused(cx).as_ref(), Some(&order[0]));

    // Shift+F10: the source card, the keyboard in it on 编辑.
    press(cx, "shift-f10");
    assert_eq!(keyed(cx), Some((order[0].clone(), Some("edit".into()))));
    assert!(cx.debug_bounds("review-hover-card").is_some());
    let edit_row: &'static str =
        Box::leak(format!("review-test-src-{}-edit-keyboard", order[0]).into_boxed_str());
    assert!(
        cx.debug_bounds(edit_row).is_some(),
        "编辑 lit for the keyboard"
    );
    assert_eq!(focused(cx), None, "the keyboard is in the source card");
    // Esc: it closes, the keyboard back on the card.
    press(cx, "escape");
    assert_eq!(keyed(cx), None);
    assert!(cx.debug_bounds("review-hover-card").is_none());
    assert_eq!(focused(cx).as_ref(), Some(&order[0]));

    // The menu key opens it too; ↓ to 解决, Enter resolves.
    press(cx, "menu");
    assert_eq!(keyed(cx).map(|k| k.0), Some(order[0].clone()));
    for _ in 0..8 {
        if keyed(cx).and_then(|k| k.1).as_deref() == Some("status") {
            break;
        }
        press(cx, "down");
    }
    assert_eq!(keyed(cx).and_then(|k| k.1).as_deref(), Some("status"));
    press(cx, "enter");
    assert!(wait_for(cx, |_| listed(&e).iter().any(|c| c["id"]
        == order[0].as_str()
        && c["status"] == "resolved")));

    // Enter on 编辑: the comment is edited where it is; Esc in the editor
    // puts the keyboard back on its card.
    cx.update(|window, cx| window.focus(&view.read(cx).focus_handle(cx), cx));
    redraw(cx);
    let other = order[1].clone();
    for _ in 0..4 {
        if focused(cx).as_ref() == Some(&other) {
            break;
        }
        press(cx, "tab");
    }
    assert_eq!(focused(cx).as_ref(), Some(&other));
    press(cx, "shift-f10");
    assert_eq!(keyed(cx), Some((other.clone(), Some("edit".into()))));
    press(cx, "enter");
    let editor = view
        .read_with(cx, |v, _| v.sheet_editor())
        .expect("编辑 from the keyboard edits it in place");
    assert!(cx.update(|window, cx| editor.read(cx).is_focused(window, cx)));
    editor.update(cx, |a, cx| a.set_text("第二条，改过", cx));
    cx.executor().advance_clock(dr_view_review::AUTOSAVE_AFTER);
    assert!(wait_for(cx, |_| listed(&e).iter().any(|c| c["id"]
        == other.as_str()
        && c["body"]["text"] == "第二条，改过")));
    press(cx, "escape");
    assert_eq!(focused(cx).as_ref(), Some(&other));

    // 删除, the last row.
    press(cx, "shift-f10");
    for _ in 0..8 {
        press(cx, "down");
    }
    assert_eq!(keyed(cx).and_then(|k| k.1).as_deref(), Some("delete"));
    press(cx, "enter");
    assert!(wait_for(cx, |_| !listed(&e)
        .iter()
        .any(|c| c["id"] == other.as_str())));
}
