use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dr_doc::v3::CollectionV3;
use dr_editor::assist::{AssistProfile, Format, MenuKind, MenuRow, SlashAction};
use dr_editor::{
    CommentEditor, CommentEditorEvent, CommentEditorOptions, CommentSource, EditorSettings,
    EntityLinkBandStyle, EntityLinkColorMode, EntityLinkHighlightMode, PasteAsPlainText,
    prose_base_style, prose_block_style, prose_settings, resolved_prose_style, set_prose_settings,
};
use dr_model::v3::{RichBlock, RichBlockStyle, RichListKind, RichMarks, RichRun, RichText};
use dr_store::Library;
use dr_ui::fonts::Role;
use dr_ui::theme::Theme;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, WsEvent, library_options};
use gpui::{
    AppContext as _, ClipboardItem, Context, ElementId, Entity, EntityInputHandler, FocusHandle,
    InteractiveElement as _, IntoElement, Modifiers, MouseButton, ParentElement as _, Render,
    Styled as _, Subscription, TestAppContext, VisualTestContext, Window, div, px, size,
};
use gpui_prose::input::actions::{Copy, Cut, Paste, ToggleTask};
use gpui_prose::schema::{block, inline};
use gpui_prose::text::{Edit, ORIGIN_USER, ProseSource};
use loro::LoroValue;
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
    let book = out(&ws, "project.create", json!({"name": "批注测试"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Env {
        _dir: dir,
        ws,
        book,
    }
}

fn create_character(e: &Env, name: &str, aliases: &[&str]) -> String {
    let entry =
        dr_testkit::seed::acceptance::novel_entry(&e.ws, &e.book, "tpl-character", name, None);
    let id = entry["id"].as_str().unwrap().to_owned();
    if !aliases.is_empty() {
        out(
            &e.ws,
            "module.set_field",
            json!({
                "book": e.book,
                "entry": id,
                "module": "mod-fields",
                "field": "aliases",
                "value": aliases,
            }),
        );
    }
    id
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

#[derive(Default)]
struct RecordedEvents {
    changed: usize,
    submitted: usize,
    cancelled: usize,
    blurred: usize,
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..12 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

fn wait_for(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn mount_editor(
    cx: &mut TestAppContext,
    opts: CommentEditorOptions,
) -> (
    Entity<CommentEditor>,
    Rc<RefCell<RecordedEvents>>,
    &mut VisualTestContext,
) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });
    let events = Rc::new(RefCell::new(RecordedEvents::default()));
    let recorded = events.clone();
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let editor =
            CommentEditor::new(opts, window, cx).with_debug_selector("comment-composer-field");
        let e = recorded.clone();
        cx.subscribe_self(move |_, ev: &CommentEditorEvent, _| {
            let mut rec = e.borrow_mut();
            match ev {
                CommentEditorEvent::Changed => rec.changed += 1,
                CommentEditorEvent::Submitted => rec.submitted += 1,
                CommentEditorEvent::Cancelled => rec.cancelled += 1,
                CommentEditorEvent::Blurred => rec.blurred += 1,
            }
        })
        .detach();
        editor
    });
    cx.simulate_resize(size(px(520.0), px(420.0)));
    cx.update(|window, _| window.activate_window());
    draw(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.focus(window, cx)));
    draw(cx);
    (view, events, cx)
}

fn type_chars(view: &Entity<CommentEditor>, cx: &mut VisualTestContext, text: &str) {
    let prose = view.read_with(cx, |v, _| v.prose_editor().clone());
    for ch in text.chars() {
        let s = ch.to_string();
        prose.update_in(cx, |e, window, cx| {
            e.replace_text_in_range(None, &s, window, cx);
        });
    }
    draw(cx);
}

#[test]
fn comment_source_round_trips_rich_text_and_enforces_allow_list() {
    let rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    indent: 2,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "粗".into(),
                        marks: RichMarks {
                            bold: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "斜".into(),
                        marks: RichMarks {
                            italic: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "下".into(),
                        marks: RichMarks {
                            underline: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "删".into(),
                        marks: RichMarks {
                            strike: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "code".into(),
                        marks: RichMarks {
                            code: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "亮".into(),
                        marks: RichMarks {
                            highlight: Some(String::new()),
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "外链".into(),
                        marks: RichMarks {
                            link: Some("https://drifting.cc".into()),
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "林间客".into(),
                        marks: RichMarks {
                            entity: Some("e-1".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Bullet),
                    list_level: 1,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "甲\u{2028}乙".into(),
                    marks: RichMarks::default(),
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Ordered),
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "二".into(),
                    marks: RichMarks::default(),
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "任务".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };

    let mut src = CommentSource::from_rich(&rich);
    assert_eq!(src.to_rich(), rich.normalized());
    assert_eq!(src.plain_text(), rich.plain_text());

    let end = src.plain_text().chars().count();
    let batch = [
        Edit::SetBlockAttr {
            newline: end,
            key: block::HEADING,
            value: Some(LoroValue::I64(2)),
        },
        Edit::SetBlockAttr {
            newline: end,
            key: block::RULE,
            value: Some(LoroValue::Bool(true)),
        },
        Edit::SetBlockAttr {
            newline: end,
            key: block::CODE_BLOCK,
            value: Some(LoroValue::from("rs")),
        },
        Edit::SetBlockAttr {
            newline: end,
            key: block::CALLOUT,
            value: Some(LoroValue::from("note")),
        },
        Edit::SetBlockAttr {
            newline: end,
            key: block::TODO,
            value: Some(LoroValue::from("todo-1")),
        },
        Edit::Mark {
            range: 0..2,
            key: inline::EMBED,
            value: LoroValue::from("embed-1"),
        },
    ];
    let res = src.edit_batch(&batch, ORIGIN_USER);
    assert_eq!(res.undo_items, 0);

    src.edit(
        Edit::Replace {
            range: 0..0,
            text: "X\u{FFFC}Y",
            overrides: &[(inline::EMBED.into(), Some(LoroValue::from("bad")))],
        },
        ORIGIN_USER,
    );
    assert!(src.plain_text().starts_with("XY"));
    assert!(!src.plain_text().contains('\u{FFFC}'));
}

#[gpui::test]
fn typing_formatting_input_rules_and_local_undo_work_in_comment_editor(cx: &mut TestAppContext) {
    let (view, events, cx) = mount_editor(cx, CommentEditorOptions::default());

    type_chars(&view, cx, "> 引用内容");
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);

    type_chars(&view, cx, "- 要点");

    let changed_before = events.borrow().changed;
    let prose = view.read_with(cx, |v, _| v.prose_editor().clone());
    prose.update_in(cx, |e, window, cx| {
        let end = e.book().chapters[0].doc.max_cursor();
        e.select(0, end - 2..end, window, cx);
    });
    draw(cx);
    cx.simulate_keystrokes("secondary-b");
    draw(cx);
    assert!(
        events.borrow().changed > changed_before,
        "formatting-only Cmd+B must emit Changed"
    );

    cx.simulate_keystrokes("secondary-1");
    cx.simulate_keystrokes("secondary-2");
    cx.simulate_keystrokes("secondary-3");
    draw(cx);

    let rich = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(rich.blocks.len(), 2, "got {rich:?}");
    assert!(rich.blocks[0].style.quote);
    assert_eq!(rich.blocks[0].runs[0].text, "引用内容");
    assert_eq!(rich.blocks[1].style.list, Some(RichListKind::Bullet));
    assert_eq!(rich.blocks[1].runs[0].text, "要点");
    assert!(rich.blocks[1].runs[0].marks.bold);

    cx.simulate_keystrokes("secondary-z");
    draw(cx);
    let after_undo = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(after_undo.blocks[1].runs[0].text, "要点");
    assert!(
        !after_undo.blocks[1].runs[0].marks.bold,
        "Cmd+Z must undo local bold mark"
    );

    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    type_chars(&view, cx, "# 不是标题");
    cx.simulate_keystrokes("enter");
    draw(cx);
    type_chars(&view, cx, "--- 不是分隔线");
    cx.simulate_keystrokes("enter");
    draw(cx);
    type_chars(&view, cx, "``` 不是代码块");
    cx.simulate_keystrokes("enter");
    draw(cx);
    type_chars(&view, cx, "看`fn`和==重点== https://example.com ");

    let rich = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(rich.blocks[0].runs[0].text, "# 不是标题");
    assert!(rich.blocks[0].style.is_default());
    assert_eq!(rich.blocks[1].runs[0].text, "--- 不是分隔线");
    assert!(rich.blocks[1].style.is_default());
    assert_eq!(rich.blocks[2].runs[0].text, "``` 不是代码块");
    assert!(rich.blocks[2].style.is_default());
    let inline_runs = &rich.blocks[3].runs;
    assert!(
        inline_runs.iter().any(|r| r.text == "fn" && r.marks.code),
        "inline code rule missing: {inline_runs:?}"
    );
    assert!(
        inline_runs
            .iter()
            .any(|r| r.text == "重点" && r.marks.highlight.is_some()),
        "highlight rule missing: {inline_runs:?}"
    );
    assert!(
        inline_runs.iter().any(|r| r.text == "https://example.com"
            && r.marks.link.as_deref() == Some("https://example.com")),
        "url rule missing: {inline_runs:?}"
    );
}

#[gpui::test]
fn at_mention_popup_excludes_owner_matches_alias_and_pinyin_and_handles_esc_and_submit(
    cx: &mut TestAppContext,
) {
    let e = env();
    let owner_id = create_character(&e, "主角甲", &["甲哥"]);
    let target_id = create_character(&e, "林间客", &["归鹤"]);
    let _other_id = create_character(&e, "苏青", &[]);

    let (view, events, cx) = mount_editor(
        cx,
        CommentEditorOptions {
            book: Some(e.book.clone()),
            owner_entry: Some(owner_id.clone()),
            workspace: Some(e.ws.clone()),
            ..Default::default()
        },
    );

    type_chars(&view, cx, "@");
    assert!(view.read_with(cx, |v, cx| v.is_popup_open(cx)));
    let rows = view.read_with(cx, |v, cx| {
        v.assist()
            .read(cx)
            .menu()
            .expect("open mention menu")
            .rows
            .clone()
    });
    assert!(
        rows.iter()
            .all(|r| !matches!(r, MenuRow::Link { target, .. } if target.id == owner_id)),
        "owner entry must be excluded from @ mentions: {rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| matches!(r, MenuRow::Link { name, target, .. } if name == "林间客" && target.id == target_id)),
        "target entry must be offered: {rows:?}"
    );

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!view.read_with(cx, |v, cx| v.is_popup_open(cx)));
    assert_eq!(events.borrow().cancelled, 0);

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(events.borrow().cancelled, 1);

    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    type_chars(&view, cx, "见 @归鹤");
    assert!(view.read_with(cx, |v, cx| v.is_popup_open(cx)));
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(!view.read_with(cx, |v, cx| v.is_popup_open(cx)));
    let rich = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(rich.plain_text(), "见 林间客");
    assert_eq!(rich.blocks[0].runs.len(), 2);
    assert_eq!(rich.blocks[0].runs[1].text, "林间客");
    assert_eq!(
        rich.blocks[0].runs[1].marks.entity.as_deref(),
        Some(target_id.as_str())
    );
    assert!(rich.blocks[0].runs[1].marks.entity_manual);

    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    type_chars(&view, cx, "@gh");
    assert!(view.read_with(cx, |v, cx| v.is_popup_open(cx)));
    let submitted_before = events.borrow().submitted;
    cx.simulate_keystrokes("secondary-enter");
    draw(cx);
    assert_eq!(
        events.borrow().submitted,
        submitted_before,
        "Cmd+Enter with popup open must pick item, not submit"
    );
    assert_eq!(view.read_with(cx, |v, cx| v.text(cx)), "林间客");

    let prose = view.read_with(cx, |v, _| v.prose_editor().clone());
    prose.update_in(cx, |e, window, cx| e.select(0, 0..0, window, cx));
    draw(cx);
    type_chars(&view, cx, "前 ");
    let shifted = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(shifted.plain_text(), "前 林间客");
    assert_eq!(shifted.blocks[0].runs[0].text, "前 ");
    assert_eq!(shifted.blocks[0].runs[0].marks.entity, None);
    assert_eq!(shifted.blocks[0].runs[1].text, "林间客");
    assert_eq!(
        shifted.blocks[0].runs[1].marks.entity.as_deref(),
        Some(target_id.as_str())
    );
    assert!(shifted.blocks[0].runs[1].marks.entity_manual);

    view.update(cx, |v, cx| {
        v.set_rich(
            RichText {
                blocks: vec![RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: false,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "待确认".into(),
                        marks: RichMarks::default(),
                    }],
                }],
            },
            cx,
        );
    });
    draw(cx);
    let submitted_before = events.borrow().submitted;
    cx.simulate_keystrokes("secondary-enter");
    draw(cx);
    assert_eq!(events.borrow().submitted, submitted_before + 1);
    assert!(
        !view.read_with(cx, |v, cx| v.rich_value(cx)).blocks[0]
            .style
            .checked,
        "Cmd+Enter must submit rather than toggling task checkbox"
    );

    let submitted_before = events.borrow().submitted;
    cx.dispatch_action(ToggleTask);
    draw(cx);
    assert_eq!(
        events.borrow().submitted,
        submitted_before,
        "programmatic ToggleTask must not submit"
    );
    assert!(
        !view.read_with(cx, |v, cx| v.rich_value(cx)).blocks[0]
            .style
            .checked,
        "swallowed ToggleTask must not toggle task checkbox"
    );

    let fresh_id = create_character(&e, "新角色", &[]);
    draw(cx);
    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    type_chars(&view, cx, "@新");
    let refreshed_rows = view.read_with(cx, |v, cx| {
        v.assist()
            .read(cx)
            .menu()
            .expect("open mention menu after book change")
            .rows
            .clone()
    });
    assert!(
        refreshed_rows.iter().any(|r| matches!(
            r,
            MenuRow::Link { name, target, .. } if name == "新角色" && target.id == fresh_id
        )),
        "book change must invalidate cached comment mentions: {refreshed_rows:?}"
    );
}

#[gpui::test]
fn slash_menu_exposes_only_comment_allowed_items(cx: &mut TestAppContext) {
    let (view, _, cx) = mount_editor(cx, CommentEditorOptions::default());
    assert_eq!(
        view.read_with(cx, |v, cx| v.assist().read(cx).profile()),
        AssistProfile::Comment
    );

    type_chars(&view, cx, "/");
    let menu = view.read_with(cx, |v, cx| v.assist().read(cx).menu().cloned());
    let menu = menu.expect("slash menu open");
    assert_eq!(menu.kind, MenuKind::Slash);

    let expected = vec![
        MenuRow::Format(Format::Body),
        MenuRow::Format(Format::Quote),
        MenuRow::Format(Format::Bullet),
        MenuRow::Format(Format::Ordered),
        MenuRow::Format(Format::Task),
        MenuRow::Format(Format::Bold),
        MenuRow::Format(Format::Italic),
        MenuRow::Format(Format::Underline),
        MenuRow::Format(Format::Strike),
        MenuRow::Format(Format::Code),
        MenuRow::Format(Format::Highlight),
        MenuRow::Action(SlashAction::Mention),
    ];
    assert_eq!(menu.rows, expected);

    let task_ix = expected
        .iter()
        .position(|r| *r == MenuRow::Format(Format::Task))
        .unwrap();
    let assist = view.read_with(cx, |v, _| v.assist().clone());
    assist.update_in(cx, |a, window, cx| a.choose(Some(task_ix), window, cx));
    draw(cx);
    type_chars(&view, cx, "补细节");

    let rich = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(rich.blocks.len(), 1);
    assert_eq!(rich.blocks[0].style.list, Some(RichListKind::Task));
    assert!(!rich.blocks[0].style.checked);
    assert_eq!(rich.blocks[0].runs[0].text, "补细节");

    let prose = view.read_with(cx, |v, _| v.prose_editor().clone());
    prose.update_in(cx, |e, window, cx| e.select(0, 0..3, window, cx));
    draw(cx);
    cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + std::time::Duration::from_millis(20));
    draw(cx);
    assert!(assist.read_with(cx, |a, _| a.bar().is_some()));

    assist.update_in(cx, |a, window, cx| {
        a.format(Format::Quote, window, cx);
    });
    draw(cx);
    prose.update_in(cx, |e, window, cx| e.select(0, 0..3, window, cx));
    draw(cx);
    cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + std::time::Duration::from_millis(20));
    draw(cx);
    assist.update_in(cx, |a, window, cx| a.format(Format::Bold, window, cx));
    draw(cx);

    let rich = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert!(rich.blocks[0].style.quote);
    assert!(rich.blocks[0].runs[0].marks.bold);

    prose.update_in(cx, |e, window, cx| e.select(0, 3..3, window, cx));
    draw(cx);
    cx.simulate_keystrokes("shift-enter");
    draw(cx);
    type_chars(&view, cx, "续行");
    let rich = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(rich.blocks.len(), 1);
    assert_eq!(rich.plain_text(), "补细节\u{2028}续行");
}

#[gpui::test]
fn set_text_set_rich_disabled_and_padding_click_focus_work_cleanly(cx: &mut TestAppContext) {
    let (view, events, cx) = mount_editor(
        cx,
        CommentEditorOptions {
            placeholder: "写一条批注…".into(),
            min_height: px(76.0),
            max_height: Some(px(160.0)),
            ..Default::default()
        },
    );

    let before = events.borrow().changed;
    view.update(cx, |v, cx| v.set_text("第一行\n第二行", cx));
    assert_eq!(events.borrow().changed, before + 1);
    assert_eq!(view.read_with(cx, |v, cx| v.text(cx)), "第一行\n第二行");
    assert_eq!(
        view.read_with(cx, |v, cx| v.rich_value(cx)),
        RichText::plain("第一行\n第二行")
    );

    let rich = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle {
                quote: true,
                ..Default::default()
            },
            runs: vec![RichRun {
                text: "重点".into(),
                marks: RichMarks {
                    bold: true,
                    highlight: Some("yellow".into()),
                    ..Default::default()
                },
            }],
        }],
    };
    let before = events.borrow().changed;
    view.update(cx, |v, cx| v.set_rich(rich.clone(), cx));
    assert_eq!(events.borrow().changed, before + 1);
    assert_eq!(view.read_with(cx, |v, cx| v.rich_value(cx)), rich);

    view.update(cx, |v, cx| v.set_rich(rich.clone(), cx));
    assert_eq!(events.borrow().changed, before + 1);

    view.update(cx, |v, cx| v.set_disabled(true, cx));
    draw(cx);
    type_chars(&view, cx, "不会写入");
    cx.simulate_keystrokes("backspace");
    draw(cx);
    assert_eq!(view.read_with(cx, |v, cx| v.rich_value(cx)), rich);

    view.update(cx, |v, cx| v.set_disabled(false, cx));
    view.update(cx, |v, cx| v.set_text("潮位", cx));
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    assert!(!cx.update(|window, cx| view.read(cx).is_focused(window, cx)));

    let bounds = cx
        .debug_bounds("comment-composer-field")
        .expect("comment-composer-field bounds");
    let bottom_pad_point = gpui::point(bounds.center().x, bounds.bottom() - px(6.0));
    cx.simulate_click(bottom_pad_point, Modifiers::none());
    draw(cx);
    assert!(
        cx.update(|window, cx| view.read(cx).is_focused(window, cx)),
        "clicking padding must focus the inner ProseEditor"
    );
    cx.simulate_input("要核对");
    draw(cx);
    assert_eq!(view.read_with(cx, |v, cx| v.text(cx)), "潮位要核对");
}

#[gpui::test]
fn disabled_comment_editor_blocks_cut_and_paste_without_refusal_while_allowing_copy(
    cx: &mut TestAppContext,
) {
    let refusals = Rc::new(Cell::new(0usize));
    let refusal_counter = refusals.clone();
    cx.update(|cx| {
        dr_editor::links::set_clipboard_refusal(cx, move |_, _| {
            refusal_counter.set(refusal_counter.get() + 1);
        });
        dr_editor::set_clipboard_html(cx, || {
            Some("<blockquote><p><b>外部</b></p></blockquote>".into())
        });
    });

    let initial = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle {
                quote: true,
                ..Default::default()
            },
            runs: vec![RichRun {
                text: "保留内容".into(),
                marks: RichMarks {
                    bold: true,
                    ..Default::default()
                },
            }],
        }],
    };
    let (view, _, cx) = mount_editor(
        cx,
        CommentEditorOptions {
            initial: initial.clone(),
            ..Default::default()
        },
    );
    let prose = view.read_with(cx, |v, _| v.prose_editor().clone());
    prose.update_in(cx, |e, window, cx| e.select(0, 0..4, window, cx));
    draw(cx);

    view.update(cx, |v, cx| v.set_disabled(true, cx));
    draw(cx);

    cx.write_to_clipboard(ClipboardItem::new_string("sentinel-clipboard".into()));
    cx.dispatch_action(Cut);
    draw(cx);
    assert_eq!(refusals.get(), 0, "disabled Cut must not emit refusal");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("sentinel-clipboard".into()),
        "disabled Cut must not overwrite system clipboard"
    );
    assert_eq!(view.read_with(cx, |v, cx| v.rich_value(cx)), initial);

    cx.dispatch_action(Copy);
    draw(cx);
    assert_eq!(refusals.get(), 0);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("保留内容".into()),
        "disabled Copy must still copy selection"
    );

    cx.dispatch_action(Paste);
    draw(cx);
    assert_eq!(
        refusals.get(),
        0,
        "disabled rich Paste must not emit refusal"
    );
    assert_eq!(view.read_with(cx, |v, cx| v.rich_value(cx)), initial);

    cx.write_to_clipboard(ClipboardItem::new_string("外部".into()));
    cx.dispatch_action(Paste);
    draw(cx);
    assert_eq!(
        refusals.get(),
        0,
        "disabled HTML Paste must not emit refusal"
    );
    assert_eq!(view.read_with(cx, |v, cx| v.rich_value(cx)), initial);

    cx.dispatch_action(PasteAsPlainText);
    draw(cx);
    assert_eq!(refusals.get(), 0);
    assert_eq!(view.read_with(cx, |v, cx| v.rich_value(cx)), initial);

    view.update(cx, |v, cx| v.set_disabled(false, cx));
    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    cx.dispatch_action(Paste);
    draw(cx);
    assert_eq!(refusals.get(), 0);
    let pasted = view.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(pasted.plain_text(), "外部");
    assert!(pasted.blocks[0].style.quote);
    assert!(pasted.blocks[0].runs[0].marks.bold);
}

struct BlurHost {
    editor: Entity<CommentEditor>,
    other_focus: FocusHandle,
    _sub: Subscription,
}

impl Render for BlurHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(48.0))
            .p(px(48.0))
            .child(self.editor.clone())
            .child(
                div()
                    .id("other-focusable")
                    .debug_selector(|| "other-focusable".into())
                    .h(px(32.0))
                    .w(px(120.0))
                    .track_focus(&self.other_focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.focus(&this.other_focus, cx);
                        }),
                    ),
            )
    }
}

#[gpui::test]
fn blur_event_fires_when_focus_leaves_but_not_on_assist_overlay_clicks(cx: &mut TestAppContext) {
    let e = env();
    let target_id = create_character(&e, "林间客", &["归鹤"]);

    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });
    let events = Rc::new(RefCell::new(RecordedEvents::default()));
    let recorded = events.clone();
    let opts = CommentEditorOptions {
        book: Some(e.book.clone()),
        workspace: Some(e.ws.clone()),
        ..Default::default()
    };
    let (host, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            CommentEditor::new(opts, window, cx).with_debug_selector("comment-composer-field")
        });
        let rec = recorded.clone();
        let sub = cx.subscribe(&editor, move |_, _, ev: &CommentEditorEvent, _| {
            let mut r = rec.borrow_mut();
            match ev {
                CommentEditorEvent::Changed => r.changed += 1,
                CommentEditorEvent::Submitted => r.submitted += 1,
                CommentEditorEvent::Cancelled => r.cancelled += 1,
                CommentEditorEvent::Blurred => r.blurred += 1,
            }
        });
        BlurHost {
            editor,
            other_focus: cx.focus_handle(),
            _sub: sub,
        }
    });
    cx.simulate_resize(size(px(560.0), px(480.0)));
    cx.update(|window, _| window.activate_window());
    draw(cx);

    let editor = host.read_with(cx, |h, _| h.editor.clone());
    let other_focus = host.read_with(cx, |h, _| h.other_focus.clone());

    cx.update(|window, cx| editor.update(cx, |v, cx| v.focus(window, cx)));
    draw(cx);
    assert!(cx.update(|window, cx| editor.read(cx).is_focused(window, cx)));
    assert_eq!(events.borrow().blurred, 0);

    type_chars(&editor, cx, "@林");
    draw(cx);
    assert!(editor.read_with(cx, |v, cx| v.is_popup_open(cx)));
    let row_sel: &'static str = Box::leak(
        ElementId::from(("dr-editor-picker-row", 0usize))
            .to_string()
            .into_boxed_str(),
    );
    let row_bounds = cx
        .debug_bounds(row_sel)
        .unwrap_or_else(|| panic!("expected mention row bounds for {row_sel}"));
    cx.simulate_click(row_bounds.center(), Modifiers::none());
    draw(cx);
    assert_eq!(
        events.borrow().blurred,
        0,
        "clicking an @ mention row must not emit Blurred"
    );
    assert!(cx.update(|window, cx| editor.read(cx).is_focused(window, cx)));
    let picked = editor.read_with(cx, |v, cx| v.rich_value(cx));
    assert_eq!(picked.plain_text(), "林间客");
    assert_eq!(
        picked.blocks[0].runs[0].marks.entity.as_deref(),
        Some(target_id.as_str())
    );

    let prose = editor.read_with(cx, |v, _| v.prose_editor().clone());
    prose.update_in(cx, |e, window, cx| e.select(0, 0..3, window, cx));
    draw(cx);
    cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
    draw(cx);
    let bold_sel: &'static str = Box::leak(
        ElementId::Name("dr-editor-bar-bold".into())
            .to_string()
            .into_boxed_str(),
    );
    let bold_bounds = cx
        .debug_bounds(bold_sel)
        .unwrap_or_else(|| panic!("expected floating bar bold button bounds for {bold_sel}"));
    cx.simulate_click(bold_bounds.center(), Modifiers::none());
    draw(cx);
    assert_eq!(
        events.borrow().blurred,
        0,
        "clicking a selection bar formatting button must not emit Blurred"
    );
    assert!(cx.update(|window, cx| editor.read(cx).is_focused(window, cx)));
    assert!(
        editor.read_with(cx, |v, cx| v.rich_value(cx)).blocks[0].runs[0]
            .marks
            .bold,
        "clicking bold button must apply bold mark"
    );

    let other_bounds = cx
        .debug_bounds("other-focusable")
        .expect("other-focusable bounds");
    cx.simulate_click(other_bounds.center(), Modifiers::none());
    draw(cx);
    assert_eq!(events.borrow().blurred, 1);
    assert!(!cx.update(|window, cx| editor.read(cx).is_focused(window, cx)));
    assert!(cx.update(|window, _| other_focus.is_focused(window)));

    cx.update(|window, cx| editor.update(cx, |v, cx| v.focus(window, cx)));
    draw(cx);
    assert_eq!(events.borrow().blurred, 1);
    cx.update(|window, cx| window.focus(&other_focus, cx));
    draw(cx);
    assert_eq!(events.borrow().blurred, 2);
}

#[gpui::test]
fn comments_only_book_events_keep_mention_cache_while_entry_rename_refreshes_it(
    cx: &mut TestAppContext,
) {
    let e = env();
    let target_id = create_character(&e, "林间客", &["归鹤"]);
    let comment_id = out(
        &e.ws,
        "comment.create",
        json!({"book": e.book, "body": "初稿批注"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (view, _, cx) = mount_editor(
        cx,
        CommentEditorOptions {
            book: Some(e.book.clone()),
            workspace: Some(e.ws.clone()),
            ..Default::default()
        },
    );

    type_chars(&view, cx, "@林");
    let initial_rows = view.read_with(cx, |v, cx| {
        v.assist()
            .read(cx)
            .menu()
            .expect("open mention menu")
            .rows
            .clone()
    });
    assert!(initial_rows.iter().any(|r| matches!(
        r,
        MenuRow::Link { name, target, .. } if name == "林间客" && target.id == target_id
    )));
    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    settle(cx);

    let dropped_before = view.read_with(cx, |v, cx| v.assist().read(cx).names_dropped);

    let comments_events = Arc::new(Mutex::new(0usize));
    let seen = comments_events.clone();
    let book_id = e.book.clone();
    let _probe = e.ws.subscribe(move |ev| {
        if let WsEvent::Book(b) = ev
            && b.book.as_str() == book_id
            && !b.changes.is_empty()
            && b.changes
                .iter()
                .all(|c| c.collection == CollectionV3::Comments)
        {
            *seen.lock().unwrap() += 1;
        }
    });

    out(
        &e.ws,
        "comment.update",
        json!({"book": e.book, "id": comment_id, "body": "自动保存批注"}),
    );
    wait_for(
        cx,
        "comment.update emits a comments-only Book event",
        |_| *comments_events.lock().unwrap() >= 1,
    );
    settle(cx);
    draw(cx);
    assert_eq!(
        view.read_with(cx, |v, cx| v.assist().read(cx).names_dropped),
        dropped_before,
        "comments-only comment.update must not invalidate CommentEditor mention cache"
    );

    out(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": target_id, "title": "林疏影"}),
    );
    wait_for(
        cx,
        "entry rename invalidates CommentEditor mention cache",
        |cx| view.read_with(cx, |v, cx| v.assist().read(cx).names_dropped) > dropped_before,
    );
    draw(cx);

    type_chars(&view, cx, "@林疏");
    let renamed_rows = view.read_with(cx, |v, cx| {
        v.assist()
            .read(cx)
            .menu()
            .expect("open mention menu after entry rename")
            .rows
            .clone()
    });
    assert!(
        renamed_rows.iter().any(|r| matches!(
            r,
            MenuRow::Link { name, target, .. } if name == "林疏影" && target.id == target_id
        )),
        "renamed entry must appear in refreshed mentions: {renamed_rows:?}"
    );
    view.update(cx, |v, cx| v.set_text("", cx));
    draw(cx);
    type_chars(&view, cx, "@林间");
    let stale_rows = view.read_with(cx, |v, cx| {
        v.assist()
            .read(cx)
            .menu()
            .map(|m| m.rows.clone())
            .unwrap_or_default()
    });
    assert!(
        stale_rows
            .iter()
            .all(|r| !matches!(r, MenuRow::Link { name, .. } if name == "林间客")),
        "old entry name must be gone after refresh: {stale_rows:?}"
    );
}

#[gpui::test]
fn comment_editor_tracks_shared_prose_settings_and_updates_live_on_redraw(cx: &mut TestAppContext) {
    let (view, _, cx) = mount_editor(
        cx,
        CommentEditorOptions {
            placeholder: "写一条批注…".into(),
            ..Default::default()
        },
    );

    let expected_embedded_style = |theme: &Theme, settings: &EditorSettings, disabled: bool| {
        let mut style = settings.style(&prose_base_style(theme, px(0.0), px(0.0)));
        style.gutter = px(0.0);
        style.max_width = px(4000.0);
        style.first_line_indent = 0.0;
        style.typewriter = None;
        if disabled {
            style.text = theme.palette.ink(4).solid();
        }
        style
    };

    let theme = cx.update(|window, cx| Theme::of(window, cx));
    let defaults = EditorSettings::default();
    assert_eq!(cx.update(|_, cx| prose_settings(cx)), defaults);

    let initial_style = view.read_with(cx, |v, cx| v.prose_editor().read(cx).style().clone());
    let initial_block = view.read_with(cx, |v, cx| v.prose_editor().read(cx).block_style().clone());
    assert_eq!(
        initial_style,
        expected_embedded_style(&theme, &defaults, false)
    );
    assert_eq!(initial_style.font_family, Role::Prose.shared_family());
    assert_eq!(initial_style.mono_family, Role::Code.shared_family());
    assert_eq!(initial_style.body_size, px(defaults.font_size));
    assert_eq!(initial_style.body_line_height, defaults.line_height);
    assert_eq!(initial_style.paragraph_spacing, defaults.paragraph_spacing);
    assert_eq!(initial_block, prose_block_style(&theme, &defaults));

    let custom = EditorSettings {
        font_family: Some("LXGW WenKai".into()),
        font_size: 21.0,
        line_height: 1.8,
        paragraph_spacing: 1.4,
        page_width: 600.0,
        paragraph_indent: 2,
        typewriter: true,
        justify: true,
        caret_color: Some("#2266aa".into()),
        tab_indent_width: 4,
        entity_link_color_mode: EntityLinkColorMode::Hover,
        entity_link_highlight_mode: EntityLinkHighlightMode::Band,
        entity_link_band_style: EntityLinkBandStyle::Dots,
        ..EditorSettings::default()
    };
    cx.update(|_, cx| set_prose_settings(custom.clone(), cx));
    draw(cx);

    let (resolved_style, resolved_block, resolved_settings) =
        cx.update(|window, cx| resolved_prose_style(&Theme::of(window, cx), cx));
    assert_eq!(resolved_settings, custom);
    assert_eq!(
        resolved_style,
        custom.style(&prose_base_style(&theme, px(0.0), px(0.0)))
    );
    assert_eq!(resolved_block, prose_block_style(&theme, &custom));

    let live_style = view.read_with(cx, |v, cx| v.prose_editor().read(cx).style().clone());
    let live_block = view.read_with(cx, |v, cx| v.prose_editor().read(cx).block_style().clone());
    assert_eq!(live_style, expected_embedded_style(&theme, &custom, false));
    assert_eq!(live_style.font_family.as_ref(), "LXGW WenKai");
    assert_eq!(live_style.body_size, px(21.0));
    assert_eq!(live_style.body_line_height, 1.8);
    assert_eq!(live_style.paragraph_spacing, 1.4);
    assert_eq!(live_style.gutter, px(0.0));
    assert_eq!(live_style.max_width, px(4000.0));
    assert_eq!(live_style.first_line_indent, 0.0);
    assert_eq!(live_style.typewriter, None);
    assert!(live_style.justify);
    assert_eq!(live_block, prose_block_style(&theme, &custom));
    assert_eq!(live_block.indent_step, 4.0);

    view.update(cx, |v, cx| v.set_disabled(true, cx));
    draw(cx);
    let disabled_style = view.read_with(cx, |v, cx| v.prose_editor().read(cx).style().clone());
    assert_eq!(
        disabled_style,
        expected_embedded_style(&theme, &custom, true)
    );

    view.update(cx, |v, cx| v.set_disabled(false, cx));
    draw(cx);
    let reenabled_style = view.read_with(cx, |v, cx| v.prose_editor().read(cx).style().clone());
    assert_eq!(
        reenabled_style,
        expected_embedded_style(&theme, &custom, false)
    );

    let updated = EditorSettings {
        font_family: None,
        font_size: 15.0,
        line_height: 1.4,
        paragraph_spacing: 0.6,
        caret_color: None,
        tab_indent_width: 1,
        justify: false,
        ..EditorSettings::default()
    };
    cx.update(|_, cx| set_prose_settings(updated.clone(), cx));
    draw(cx);

    let updated_style = view.read_with(cx, |v, cx| v.prose_editor().read(cx).style().clone());
    let updated_block = view.read_with(cx, |v, cx| v.prose_editor().read(cx).block_style().clone());
    assert_eq!(
        updated_style,
        expected_embedded_style(&theme, &updated, false)
    );
    assert_eq!(updated_style.font_family, Role::Prose.shared_family());
    assert_eq!(updated_style.cursor, theme.caret_color());
    assert_eq!(updated_block, prose_block_style(&theme, &updated));
    assert_eq!(updated_block.indent_step, 1.0);
}

/// A page the editor lies on, as tall as it is itself.
struct Host {
    editor: Entity<CommentEditor>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.editor.clone())
    }
}

#[gpui::test]
fn borderless_comment_editor_fits_single_line_prose_without_box_padding(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (host, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| {
            CommentEditor::new(
                CommentEditorOptions {
                    initial: RichText::plain("单行批注正文"),
                    min_height: px(20.0),
                    borderless: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .with_debug_selector("comment-composer-field")
        });
        Host { editor }
    });
    cx.simulate_resize(size(px(520.0), px(420.0)));
    draw(cx);
    let view = host.read_with(cx, |h, _| h.editor.clone());

    let line_height = view.read_with(cx, |v, cx| {
        v.prose_editor().read(cx).para_metrics(0, 0).line_height
    });
    let borderless_bounds = cx
        .debug_bounds("comment-composer-field")
        .expect("borderless editor bounds");
    assert!(
        (f32::from(borderless_bounds.size.height) - line_height).abs() < 2.0,
        "borderless single-line editor should match natural line height ({line_height}), got {:?}",
        borderless_bounds.size.height
    );

    view.update(cx, |v, cx| {
        v.set_borderless(false, cx);
        v.set_min_height(px(68.0), cx);
    });
    draw(cx);
    let boxed_bounds = cx
        .debug_bounds("comment-composer-field")
        .expect("boxed editor bounds");
    assert!(
        f32::from(boxed_bounds.size.height) >= 68.0,
        "boxed editor should honor min_height=68, got {:?}",
        boxed_bounds.size.height
    );
}

/// A box that grows no higher scrolls with what is typed: past its height
/// the caret went on under its foot, out of sight.
#[gpui::test]
fn a_comment_longer_than_its_box_keeps_the_caret_in_sight(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_prose::bind_keys);
    let (host, cx) = cx.add_window_view(|window, cx| {
        let opts = CommentEditorOptions {
            min_height: px(76.0),
            max_height: Some(px(160.0)),
            ..Default::default()
        };
        let editor = cx.new(|cx| {
            CommentEditor::new(opts, window, cx).with_debug_selector("comment-composer-field")
        });
        Host { editor }
    });
    cx.simulate_resize(size(px(520.0), px(420.0)));
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let view = host.read_with(cx, |h, _| h.editor.clone());
    cx.update(|window, cx| view.update(cx, |v, cx| v.focus(window, cx)));
    let prose = view.read_with(cx, |v, _| v.prose_editor().clone());
    let in_sight = |cx: &mut VisualTestContext, when: &str| {
        for _ in 0..3 {
            draw(cx);
        }
        let field = cx.debug_bounds("comment-composer-field").unwrap();
        let caret = prose.read_with(cx, |e, _| e.caret_bounds()).unwrap();
        assert!(field.size.height <= px(162.0), "{when}: {field:?}");
        assert!(
            caret.top() >= field.top() && caret.bottom() <= field.bottom(),
            "{when}: {caret:?} in {field:?}"
        );
    };
    for line in 0..14 {
        type_chars(&view, cx, "潮位要核对。");
        cx.simulate_keystrokes("enter");
        in_sight(cx, &format!("line {line}"));
    }
    for _ in 0..14 {
        cx.simulate_keystrokes("up");
    }
    in_sight(cx, "back at its head");
}
