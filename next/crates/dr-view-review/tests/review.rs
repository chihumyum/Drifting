//! The Review tab and the composer on a real workspace (GPUI's test
//! platform): filters, scope and groups; completing a TODO; editing in
//! place; jumping to the text; a comment written from the selection.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_editor::decor::ReviewFocus;
use dr_editor::{ChapterEditor, EditorSettings};
use dr_i18n::{Locale, Platform};

use dr_store::Library;
use dr_view_review::{
    CommentComposer, OriginFilter, ReviewView, StatusFilter,
    agent_bridge::{self, CommentAgentRequest, CompanionFocusRequest, ConversationPinwheel},
};
use dr_workspace::{Actor, NavTarget, Workspace, WorkspaceOptions, library_options};
use gpui::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext, VisualTestContext,
    Window, div,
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
    let deadline = Instant::now() + Duration::from_secs(5);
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

#[gpui::test]
fn the_shortcut_is_a_keystroke_gpui_takes(cx: &mut TestAppContext) {
    // `KeyBinding::new` panics on a keystroke it cannot read.
    cx.update(|cx| cx.bind_keys(dr_view_review::bindings()));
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
    assert_eq!(opened.borrow().as_slice(), [format!("material:{id}")]);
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
fn filled_review_temporary_editor_sheet_edits_docks_and_dismisses(cx: &mut TestAppContext) {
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
    for btn in ["se-sheet-dock", "se-sheet-close"] {
        let at = cx
            .debug_bounds(btn)
            .unwrap_or_else(|| panic!("missing review sheet header button {btn}"));
        assert!(
            at.left() >= sheet.left() && at.right() <= sheet.right(),
            "{btn} inside sheet: {at:?} in {sheet:?}"
        );
    }
    assert!(cx.debug_bounds("review-sheet-editor").is_some());

    let dock_pos = cx.debug_bounds("se-sheet-dock").unwrap().center();
    click(cx, dock_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet-docked").is_some()
    }));
    let main_box = cx.debug_bounds("peek-split-main").unwrap();
    let docked_sheet = cx.debug_bounds("peek-sheet").unwrap();
    assert!(
        main_box.right() <= docked_sheet.left() + px(2.0),
        "docked review sheet sits beside main grid: main={main_box:?}, sheet={docked_sheet:?}"
    );
    let docked_cols = view.read_with(cx, |v, _| v.columns());
    assert!(
        docked_cols < initial_cols,
        "docked sheet narrows review grid columns: {docked_cols} vs {initial_cols}"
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

    let dock_pos = cx.debug_bounds("se-sheet-dock").unwrap().center();
    click(cx, dock_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet-docked").is_none()
            && view.read_with(cx, |v, _| v.columns() == initial_cols)
    }));

    let close_pos = cx.debug_bounds("se-sheet-close").unwrap().center();
    click(cx, close_pos);
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds("peek-sheet").is_none()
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

    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(meta_sel).is_some()
            && cx.debug_bounds(check_sel).is_some()
            && cx.debug_bounds(view_orig_sel).is_some()
    }));

    // The header keeps only the meta row and the resolve circle (4px gap),
    // with no 20px jump arrow button inserted between them.
    let meta_box = cx.debug_bounds(meta_sel).unwrap();
    let check_box = cx.debug_bounds(check_sel).unwrap();
    let gap = check_box.left() - meta_box.right();
    assert!(
        gap >= gpui::px(0.0) && gap <= gpui::px(8.0),
        "header has no jump arrow between meta and resolve circle: gap={gap:?}, meta={meta_box:?}, check={check_box:?}"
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

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid, window, cx)));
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

    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    cx.simulate_input("·返回");
    redraw(cx);
    let back_pos = cx
        .debug_bounds("review-detail-back")
        .expect("back button")
        .center();
    cx.simulate_mouse_move(back_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(back_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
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
    cx.simulate_input("·解决前");
    redraw(cx);
    let resolve_pos = cx
        .debug_bounds("review-sheet-resolve")
        .expect("resolve button")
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

    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    cx.simulate_input("·即将删除");
    redraw(cx);
    let delete_pos = cx
        .debug_bounds("review-sheet-delete")
        .expect("delete button")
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
fn unfilled_rail_detail_slides_smoothly_jumps_without_closing_and_snaps_under_reduce_motion(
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
    let ch = chapter(&e, "第一章", "雨夜，钟楼停了。\n核查海图");
    let doc = format!("body:{ch}/mod-prose");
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
    let cid = comment(&e, Some(&ch), "comment", "右栏详情滑动测试");
    let task_id = listed(&e)
        .into_iter()
        .find(|c| c["origin"] == "task")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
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

    dr_ui::anim::freeze(Some(t0 + Duration::from_millis(100)));
    redraw(cx);
    let mid = cx
        .debug_bounds("review-rail-detail")
        .expect("detail mid slide-in");
    assert!(
        mid.left() > px(1.0) && mid.left() < px(319.0),
        "expected mid-animation horizontal slide between 0 and 320, got {mid:?}"
    );

    let t_settled = t0 + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_settled));
    redraw(cx);
    let settled = cx
        .debug_bounds("review-rail-detail")
        .expect("settled rail detail");
    assert!(settled.left() <= px(1.0), "settled at left=0: {settled:?}");
    assert!(cx.debug_bounds("review-detail-back").is_some());
    assert!(cx.debug_bounds("se-sheet-dock").is_none());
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
        Some(cid.clone())
    );
    assert!(cx.debug_bounds("review-rail-detail").is_some());

    let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    cx.simulate_input("·保留草稿");
    redraw(cx);
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", Some(1200.0), cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    assert!(cx.debug_bounds("peek-sheet").is_some());
    assert_eq!(
        editor.read_with(cx, |ed, cx| ed.text(cx)),
        "右栏详情滑动测试·保留草稿"
    );
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    cx.simulate_resize(size(px(320.0), px(640.0)));
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        Some(cid.clone())
    );
    assert!(cx.debug_bounds("review-rail-detail").is_some());

    let back_pos = cx
        .debug_bounds("review-detail-back")
        .expect("back button")
        .center();
    cx.simulate_mouse_move(back_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(back_pos, Modifiers::none());
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_id().map(str::to_owned)),
        None
    );

    dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(100)));
    redraw(cx);
    let mid_out = cx
        .debug_bounds("review-rail-detail")
        .expect("detail mid slide-out");
    assert!(
        mid_out.left() > px(1.0) && mid_out.left() < px(319.0),
        "expected mid slide-out between 0 and 320, got {mid_out:?}"
    );

    let t_closed = t_settled + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_closed));
    redraw(cx);
    assert!(cx.debug_bounds("review-rail-detail").is_none());
    assert!(wait_for(cx, |_| {
        read_comment_rich_raw(&e, &cid).plain_text() == "右栏详情滑动测试·保留草稿"
    }));

    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::Task, cx));
    let task_sel: &'static str =
        Box::leak(format!("review-test-comment-{task_id}").into_boxed_str());
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(task_sel).is_some()
    }));
    let task_pos = cx.debug_bounds(task_sel).unwrap().center();
    simulate_double_click(cx, task_pos);
    let t_task = t_closed + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_task));
    redraw(cx);
    assert!(cx.debug_bounds("review-rail-detail").is_some());
    assert!(cx.debug_bounds("review-sheet-task-note").is_some());
    assert_eq!(
        view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
        None
    );
    cx.simulate_keystrokes("escape");
    dr_ui::anim::freeze(Some(t_task + Duration::from_millis(300)));
    redraw(cx);
    assert!(cx.debug_bounds("review-rail-detail").is_none());

    view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::All, cx));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        cx.debug_bounds(card_sel).is_some()
    }));
    let t_rm = t_task + Duration::from_millis(600);
    dr_ui::anim::freeze(Some(t_rm));
    let card_pos = cx.debug_bounds(card_sel).unwrap().center();
    simulate_double_click(cx, card_pos);
    let snapped = cx
        .debug_bounds("review-rail-detail")
        .expect("instant open under reduce_motion");
    assert!(
        snapped.left() <= px(1.0),
        "reduce_motion must snap immediately to left=0: {snapped:?}"
    );
    let back_pos = cx.debug_bounds("review-detail-back").unwrap().center();
    cx.simulate_mouse_move(back_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(back_pos, Modifiers::none());
    redraw(cx);
    assert!(
        cx.debug_bounds("review-rail-detail").is_none(),
        "reduce_motion must snap closed immediately without sliding"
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
fn unfilled_slide_animation_survives_per_frame_set_fill_width_none_and_hides_closing_controls(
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
    let cid = comment(&e, Some(&ch), "comment", "逐帧滑动测试");
    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": cid, "agent_conversation": "conv-slide"}),
    );

    let (view, _opened, cx) = open_tab(cx, &e, None);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(320.0), px(640.0)));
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

    let mut in_lefts = Vec::new();
    for ms in [40_u64, 100, 170] {
        dr_ui::anim::freeze(Some(t0 + Duration::from_millis(ms)));
        cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
        redraw(cx);
        let bounds = cx
            .debug_bounds("review-rail-detail")
            .expect("detail mid slide-in");
        in_lefts.push(f32::from(bounds.left()));
    }
    assert!(
        in_lefts[0] < 319.0
            && in_lefts[0] > in_lefts[1]
            && in_lefts[1] > in_lefts[2]
            && in_lefts[2] > 1.0,
        "slide-in must progress smoothly despite per-frame set_fill_width(None): {in_lefts:?}"
    );

    let t_settled = t0 + Duration::from_millis(300);
    dr_ui::anim::freeze(Some(t_settled));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    redraw(cx);
    let resolve_top_open = f32::from(
        cx.debug_bounds("review-sheet-resolve")
            .expect("open resolve button")
            .top(),
    );

    let back_pos = cx
        .debug_bounds("review-detail-back")
        .expect("back button")
        .center();
    cx.simulate_mouse_move(back_pos, None::<MouseButton>, Modifiers::none());
    cx.simulate_click(back_pos, Modifiers::none());

    let mut out_lefts = Vec::new();
    for ms in [40_u64, 100, 170] {
        dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(ms)));
        cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
        redraw(cx);
        let bounds = cx
            .debug_bounds("review-rail-detail")
            .expect("detail mid slide-out");
        out_lefts.push(f32::from(bounds.left()));
        for live_sel in [
            "review-detail-back",
            "review-sheet-retarget",
            "review-sheet-unbind",
            "review-sheet-resolve",
            "review-sheet-open-conv",
            "review-sheet-delete",
            "review-sheet-hand-agent",
        ] {
            assert!(
                cx.debug_bounds(live_sel).is_none(),
                "closing slide-out must not expose live selector {live_sel}"
            );
        }
        let closing_resolve_top = f32::from(
            cx.debug_bounds("review-sheet-resolve-closing")
                .expect("closing resolve button")
                .top(),
        );
        assert!(
            (closing_resolve_top - resolve_top_open).abs() < 4.0,
            "closing actions must not jump vertically on slide-out: open={resolve_top_open}, closing={closing_resolve_top}"
        );
    }
    assert!(
        out_lefts[0] > 1.0
            && out_lefts[0] < out_lefts[1]
            && out_lefts[1] < out_lefts[2]
            && out_lefts[2] < 319.0,
        "slide-out must progress smoothly despite per-frame set_fill_width(None): {out_lefts:?}"
    );

    dr_ui::anim::freeze(Some(t_settled + Duration::from_millis(300)));
    cx.update(|_, cx| dr_view_review::v3_panel::set_fill_width("review-test", None, cx));
    redraw(cx);
    assert!(cx.debug_bounds("review-rail-detail").is_none());

    let _ = view;
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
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

#[gpui::test]
fn docked_sheet_columns_stay_narrowed_across_width_probe_redraws_and_resize_sheet(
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
    view.update(cx, |v, cx| {
        if !v.is_sheet_docked(cx) {
            v.toggle_sheet_placement(cx);
        }
    });
    redraw(cx);
    assert!(view.read_with(cx, |v, cx| v.is_sheet_docked(cx)));
    assert_eq!(view.read_with(cx, |v, _| v.columns()), 2);

    cx.simulate_resize(size(px(1210.0), px(800.0)));
    redraw(cx);
    cx.run_until_parked();
    redraw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.columns()),
        2,
        "width_probe redraw must preserve narrowed docked columns"
    );

    let sheet_bounds = cx.debug_bounds("peek-sheet").expect("docked sheet");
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
        "dragging docked sheet wider must recompute columns immediately"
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
        "narrow toolbar detection must subtract docked sheet width and collapse sort button"
    );

    view.update(cx, |v, cx| v.toggle_sheet_placement(cx));
    redraw(cx);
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
    assert_ne!(
        view.read_with(cx, |v, _| v
            .v3_snapshot()
            .and_then(|s| s.rich_body(&cid))
            .cloned()),
        Some(editor.read_with(cx, |ed, cx| ed.rich_value(cx))),
        "server snapshot differs from local editor rich value after link enrichment"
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

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&cid_del, window, cx)));
    redraw(cx);
    cx.simulate_input("·不应落盘");
    redraw(cx);
    let delete_pos = cx
        .debug_bounds("review-sheet-delete")
        .expect("delete button")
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
        "clicking Delete must not blur-flush an extra comment.update before comment.delete"
    );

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
    let e = env();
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
    out(&e.ws, "comment.delete", json!({"book": e.book, "id": cid}));
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && view.read_with(cx, |v, _| {
                v.sheet_error().is_some() && !v.has_sheet_conflict()
            })
    }));

    e.ws.undo(&Actor::User).unwrap().expect("restore comment");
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
    out(&e.ws, "comment.delete", json!({"book": e.book, "id": cid}));
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert!(wait_for(cx, |cx| {
        redraw(cx);
        !view.read_with(cx, |v, _| v.is_writing(&cid))
            && view.read_with(cx, |v, _| {
                v.sheet_error().is_some() && !v.has_sheet_conflict()
            })
    }));

    editor.update(cx, |ed, cx| ed.set_text("初稿·失败一次", cx));
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.sheet_error().map(str::to_owned)),
        None
    );

    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(None, cx));
}
