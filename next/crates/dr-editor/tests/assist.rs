//! The editor's helpers around typing on a real workspace: automatic entity
//! links and their repair, the @ picker, the slash menu, the selection bar.

use std::time::Duration;

use dr_editor::assist::{BlockChoice, MenuKind, MenuRow};
use dr_editor::{ChapterEditor, CommentRequested, EditorSettings};
use dr_store::Library;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{Entity, EntityInputHandler, Focusable, TestAppContext, VisualTestContext, px, size};
use gpui_prose::ProseEditor;
use gpui_prose::input::actions::{Backspace, Newline, Undo};
use gpui_prose::text::BlockKind;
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
    let book = out(&ws, "project.create", json!({"name": "助手"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Env {
        _dir: dir,
        ws,
        book,
    }
}

fn element(e: &Env, name: &str, aliases: &[&str]) -> String {
    let entry =
        dr_testkit::seed::acceptance::novel_entry(&e.ws, &e.book, "tpl-character", name, None);
    let id = entry["id"].as_str().unwrap().to_owned();
    out(
        &e.ws,
        "module.set_field",
        json!({"book":e.book,"entry":id,"module":"mod-fields","field":"aliases","value":aliases}),
    );
    id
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

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

struct Open<'a> {
    view: Entity<ChapterEditor>,
    editor: Entity<ProseEditor>,
    cx: &'a mut VisualTestContext,
}

fn open<'a>(cx: &'a mut TestAppContext, e: &Env, doc: &str) -> Open<'a> {
    let (ws, book, doc) = (e.ws.clone(), e.book.clone(), doc.to_owned());
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(move |window, cx| {
        ChapterEditor::open(ws, &book, &doc, EditorSettings::default(), window, cx).unwrap()
    });
    cx.simulate_resize(size(px(900.), px(800.)));
    draw(cx);
    let editor = view.read_with(cx, |v, _| v.editor().clone());
    let focus = editor.read_with(cx, |e, cx| e.focus_handle(cx));
    cx.update(|window, cx| window.focus(&focus, cx));
    draw(cx);
    Open { view, editor, cx }
}

impl Open<'_> {
    fn caret(&mut self, at: usize) {
        self.editor
            .update_in(self.cx, |e, window, cx| e.select(0, at..at, window, cx));
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let s = c.to_string();
            self.editor.update_in(self.cx, |e, window, cx| {
                e.replace_text_in_range(None, &s, window, cx)
            });
        }
        draw(self.cx);
    }

    fn text(&mut self) -> String {
        self.view.read_with(self.cx, |v, cx| v.plain_text(cx))
    }

    fn linked(&mut self, at: usize, target: &str) -> bool {
        let key = gpui_prose::schema::inline::entity_key(target);
        self.editor
            .update(self.cx, |e, _| e.marks_at(0, at).has(&key))
    }

    fn wait_links(&mut self) {
        self.cx
            .executor()
            .advance_clock(dr_editor::assist::LINK_DELAY + Duration::from_millis(20));
        draw(self.cx);
    }

    fn menu(&mut self) -> Option<(MenuKind, String, Vec<MenuRow>)> {
        let assist = self.view.read_with(self.cx, |v, _| v.assist().clone());
        assist.read_with(self.cx, |a, _| {
            a.menu().map(|m| (m.kind, m.query.clone(), m.rows.clone()))
        })
    }

    fn action(&mut self, action: impl gpui::Action) {
        self.cx.dispatch_action(action);
        draw(self.cx);
    }
}

#[gpui::test]
fn typed_names_link_themselves_and_undo_with_the_typing(cx: &mut TestAppContext) {
    let e = env();
    let ye = element(&e, "叶青知", &[]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("叶青知到了。");
    assert!(!o.linked(0, &ye), "not before the pause");
    o.wait_links();
    assert!(o.linked(0, &ye) && o.linked(2, &ye) && !o.linked(3, &ye));
    // Stored: a fresh session on the document reads the link.
    let fresh = gpui_prose::ProseDoc::open(Box::new(
        dr_editor::SessionSource::open(&e.ws, &doc).unwrap(),
    ));
    assert!(
        fresh
            .marks_before(1)
            .has(&gpui_prose::schema::inline::entity_key(&ye))
    );
    // One undo takes back the typing and its link together.
    o.action(Undo);
    assert_eq!(o.text(), "\n");
}

#[gpui::test]
fn only_what_the_author_typed_in_is_linked(cx: &mut TestAppContext) {
    let e = env();
    let ye = element(&e, "叶青知", &[]);
    let doc = chapter(&e, "一", "叶青知来过。\n第二段");
    let mut o = open(cx, &e, &doc);
    // Typing in the second paragraph leaves the first one as it was.
    let end = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.max_cursor());
    o.caret(end);
    o.type_text("，叶青知");
    o.wait_links();
    assert!(!o.linked(0, &ye), "the paragraph above was not typed in");
    // 第二段，叶青知: 叶 is the second paragraph's fifth character.
    assert!(o.linked(7 + 4, &ye));
    // Enter splits a paragraph: the half above was typed in, it is linked.
    o.type_text("又见叶青知");
    o.action(Newline);
    o.wait_links();
    let start = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line_start(1));
    // 第二段，叶青知又见叶青知: the second name starts at its tenth.
    assert!(o.linked(start + 9, &ye));
}

#[gpui::test]
fn pasted_names_link_themselves(cx: &mut TestAppContext) {
    let e = env();
    let ye = element(&e, "叶青知", &[]);
    let yue = element(&e, "约格", &[]);
    let doc = chapter(&e, "一", "开头。");
    let mut o = open(cx, &e, &doc);
    o.caret(3);
    o.editor.update_in(o.cx, |e, window, cx| {
        e.paste_text("叶青知来了。\n中间一段。\n约格也来了。", window, cx)
    });
    draw(o.cx);
    o.wait_links();
    assert_eq!(o.text(), "开头。叶青知来了。\n中间一段。\n约格也来了。\n");
    assert!(o.linked(3, &ye), "the first pasted paragraph");
    let third = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line_start(2));
    assert!(o.linked(third, &yue), "the last one");
    // One undo takes back the paste and its links.
    o.action(Undo);
    assert_eq!(o.text(), "开头。\n");
}

#[gpui::test]
fn a_rename_does_not_break_links(cx: &mut TestAppContext) {
    let e = env();
    let yue = element(&e, "约格", &[]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("约格来了");
    o.wait_links();
    assert!(o.linked(0, &yue));
    // Renamed: the text keeps the old name, the link (by id) stays, also
    // when the author types right after it.
    out(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": yue, "title": "约克"}),
    );
    draw(o.cx);
    o.caret(2);
    o.type_text("先生");
    o.wait_links();
    assert_eq!(o.text(), "约格先生来了\n");
    assert!(o.linked(0, &yue) && o.linked(1, &yue));
    // A new element that takes the old name does not take the link.
    let other = element(&e, "约格", &[]);
    o.caret(6);
    o.type_text("，约格");
    o.wait_links();
    assert!(o.linked(0, &yue) && !o.linked(0, &other));
}

#[gpui::test]
fn a_links_hover_card_and_click(cx: &mut TestAppContext) {
    use gpui_prose::render::{DecorationEvent, DecorationKey};
    let e = env();
    let yue = element(&e, "约格", &["老约", "约先生", "格叔", "阿约"]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    // The host's looks: the paint layers draw the links.
    o.view.update(o.cx, |v, cx| {
        v.set_decor_looks(
            dr_editor::decor::DecorLooks::new(
                &dr_ui::tokens::Palette::LIGHT,
                gpui::hsla(0.58, 0.7, 0.42, 1.),
                false,
            ),
            cx,
        )
    });
    o.caret(0);
    o.type_text("约格来了");
    o.wait_links();
    o.cx.executor().advance_clock(Duration::from_millis(200));
    draw(o.cx);
    draw(o.cx);
    let assist = o.view.read_with(o.cx, |v, _| v.assist().clone());
    let point = |ids: Vec<(usize, DecorationKey)>, o: &mut Open| {
        o.editor.update(o.cx, |_, cx| {
            cx.emit(DecorationEvent::Pointed { ids });
        });
    };
    let link = DecorationKey {
        group: "links".into(),
        id: "l0".into(),
    };
    assert!(
        !o.editor.read_with(o.cx, |e, _| e.pointer_cursor()),
        "ordinary prose uses IBeam cursor"
    );
    point(vec![(0, link.clone())], &mut o);
    assert!(
        o.editor.read_with(o.cx, |e, _| e.pointer_cursor()),
        "hovering a live entity link switches to PointingHand immediately"
    );
    assert!(
        assist.read_with(o.cx, |a, _| a.card().is_none()),
        "not at once"
    );
    o.cx.executor().advance_clock(Duration::from_millis(240));
    draw(o.cx);
    let target = assist.read_with(o.cx, |a, _| a.card().map(|(_, t)| t.clone()));
    assert_eq!(target.map(|t| t.id), Some(yue.clone()));
    // What it shows.
    let facts = dr_editor::link_card::card_facts(
        &e.ws,
        &e.book,
        &dr_text::autolink::LinkTarget::new(dr_model::kind::EntityKind::Entry, &yue),
    )
    .unwrap();
    assert_eq!(facts.title, "约格");
    assert_eq!(facts.tags, ["人物"]);
    // Three aliases in the order the book keeps them, then how many more.
    let aka = facts.aka.unwrap();
    assert_eq!(
        aka.split(" · ").collect::<std::collections::BTreeSet<_>>(),
        ["老约", "约先生", "格叔", "阿约"].into_iter().collect()
    );
    // Leaving: gone after the grace, and cursor immediately returns to IBeam.
    point(Vec::new(), &mut o);
    assert!(
        !o.editor.read_with(o.cx, |e, _| e.pointer_cursor()),
        "leaving the entity link restores IBeam cursor immediately"
    );
    o.cx.executor().advance_clock(Duration::from_millis(240));
    draw(o.cx);
    assert!(assist.read_with(o.cx, |a, _| a.card().is_none()));
    // A click on the link: the host opens it.
    let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
    {
        let opened = opened.clone();
        o.cx.update(|_, cx| {
            dr_editor::links::set_v3_opener(cx, move |_, _, link, _| {
                assert_eq!(link.kind, dr_model::kind::EntityKind::Entry);
                *opened.borrow_mut() = Some(link.target);
            });
        });
    }
    point(vec![(0, link)], &mut o);
    assist.update(o.cx, |a, cx| a.link_clicked(cx));
    assert_eq!(opened.borrow().as_deref(), Some(yue.as_str()));
}

#[gpui::test]
fn a_broken_name_loses_its_link(cx: &mut TestAppContext) {
    let e = env();
    let yue = element(&e, "约格", &["老约"]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("约格来了");
    o.wait_links();
    assert!(o.linked(0, &yue));
    // Delete 格: 约 is no name of the element, the link comes off.
    o.caret(2);
    o.action(Backspace);
    assert_eq!(o.text(), "约来了\n");
    assert!(!o.linked(0, &yue));
}

#[gpui::test]
fn the_at_picker_inserts_a_link(cx: &mut TestAppContext) {
    let e = env();
    let yue = element(&e, "约格", &["老约"]);
    element(&e, "叶青", &[]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("见@约");
    let (kind, query, rows) = o.menu().expect("the picker is open");
    assert_eq!((kind, query.as_str()), (MenuKind::Mention, "约"));
    let names: Vec<String> = rows
        .iter()
        .filter_map(|r| match r {
            MenuRow::Link { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    // Pinyin order (lǎo before yuē), followed by inline entry creation.
    assert_eq!(names, ["老约", "约格"]);
    assert_eq!(rows.last(), Some(&MenuRow::CreateEntry("约".into())));
    // Enter chooses the current row.
    o.action(Newline);
    assert_eq!(o.text(), "见老约 \n");
    assert!(o.linked(1, &yue) && o.linked(2, &yue) && !o.linked(3, &yue));
    assert!(o.menu().is_none());
    // One undo brings the typed query back.
    o.action(Undo);
    assert_eq!(o.text(), "见@约\n");
    // Pinyin initials find a name too: yg is 约格 (and 叶青 is not).
    o.caret(4);
    o.type_text("@yg");
    let rows = o.menu().expect("the picker is open").2;
    assert_eq!(
        rows.first(),
        Some(&MenuRow::Link {
            name: "约格".into(),
            target: dr_text::autolink::LinkTarget::new(dr_model::kind::EntityKind::Entry, &yue),
            group: dr_editor::entity_links::NameGroup::Entry,
        })
    );
    assert!(
        !rows
            .iter()
            .any(|r| matches!(r, MenuRow::Link { name, .. } if name == "叶青"))
    );
    o.action(Newline);
    assert_eq!(o.text(), "见@约约格 \n");
    assert!(o.linked(3, &yue) && o.linked(4, &yue) && !o.linked(5, &yue));
}

#[gpui::test]
fn esc_closes_the_picker_until_the_trigger_goes(cx: &mut TestAppContext) {
    let e = env();
    element(&e, "约格", &[]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("@约");
    assert!(o.menu().is_some());
    o.cx.simulate_keystrokes("escape");
    draw(o.cx);
    assert!(o.menu().is_none());
    assert_eq!(o.text(), "@约\n", "the text stays");
    o.type_text("格");
    assert!(o.menu().is_none(), "stays closed");
    o.type_text(" @");
    assert!(o.menu().is_some(), "a new trigger opens it");
}

#[gpui::test]
fn the_slash_menu_turns_the_paragraph(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("码头/h2");
    let rows = o.menu().unwrap().2;
    assert_eq!(rows, [MenuRow::Block(BlockChoice::H2)]);
    o.action(Newline);
    assert_eq!(o.text(), "码头\n");
    let kind = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line(0).kind);
    assert_eq!(kind, BlockKind::H2);
    // A rule where the caret is, the caret after it.
    o.caret(2);
    o.type_text("/分隔");
    o.action(Newline);
    let (lines, rule, head) = o.editor.update(o.cx, |e, _| {
        let doc = &e.book().chapters[0].doc;
        (
            doc.visible_lines(),
            doc.line(1)
                .block
                .get(gpui_prose::schema::block::RULE)
                .is_some(),
            e.selection().head,
        )
    });
    let attrs: Vec<String> = o.editor.update(o.cx, |e, _| {
        let doc = &e.book().chapters[0].doc;
        (0..doc.visible_lines())
            .map(|ix| format!("{:?}", doc.line(ix).block))
            .collect()
    });
    assert_eq!(o.text(), "码头\n\n\n");
    assert!(rule && lines == 3, "{lines} {attrs:?}");
    assert_eq!(head, 4, "the caret on the paragraph after the rule");
}

#[gpui::test]
fn draftings_own_slash_entries(cx: &mut TestAppContext) {
    use dr_editor::PositionLinkCopied;
    use dr_editor::assist::SlashAction;
    let e = env();
    element(&e, "约格", &[]);
    let doc = chapter(&e, "一", "雨夜。\n钟停了。");
    let mut o = open(cx, &e, &doc);
    let heard_comment = std::rc::Rc::new(std::cell::RefCell::new(None));
    let heard_link = std::rc::Rc::new(std::cell::RefCell::new(None));
    {
        let (c, l) = (heard_comment.clone(), heard_link.clone());
        o.cx.update(|_, cx| {
            cx.subscribe(&o.view, move |_, ev: &CommentRequested, _| {
                *c.borrow_mut() = Some((ev.range.clone(), ev.text.clone()));
            })
            .detach();
            cx.subscribe(&o.view, move |_, ev: &PositionLinkCopied, _| {
                *l.borrow_mut() = Some(ev.link.clone());
            })
            .detach();
        });
    }
    // The four come after the formats.
    o.caret(3);
    o.type_text("/");
    let rows = o.menu().unwrap().2;
    assert_eq!(
        rows[rows.len() - 4..],
        SlashAction::ALL.map(MenuRow::Action)
    );
    o.cx.simulate_keystrokes("escape");
    o.action(Backspace);
    // 待办: a marker at the paragraph's start, the caret where it was.
    o.caret(6);
    o.type_text("/待办");
    o.action(Newline);
    assert_eq!(o.text(), "雨夜。\n待办：钟停了。\n");
    let todos = o.view.read_with(o.cx, |v, _| v.todo_markers().len());
    assert_eq!(todos, 1);
    // 批注: the host hears the paragraph.
    o.caret(2);
    o.type_text("/批注");
    o.action(Newline);
    assert_eq!(*heard_comment.borrow(), Some((0..3, "雨夜。".to_owned())));
    // 位置链接: the second paragraph's link, on the clipboard.
    let start = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line_start(1));
    o.caret(start + 2);
    o.type_text("/位置");
    o.action(Newline);
    let id = doc.trim_start_matches("body:").split('/').next().unwrap();
    let want = format!("drifting:entries/id-{id}/modules/id-mod-prose/prose.md#L3");
    assert_eq!(heard_link.borrow().as_deref(), Some(want.as_str()));
    let clip = o.cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(clip.as_deref(), Some(want.as_str()));
    // 人物链接: the @ picker opens where the slash was.
    o.type_text("/人物");
    o.action(Newline);
    let (kind, query, _) = o.menu().expect("the @ picker");
    assert_eq!((kind, query.as_str()), (MenuKind::Mention, ""));
    assert_eq!(o.text(), "雨夜。\n待办@：钟停了。\n");
}

#[gpui::test]
fn the_selection_bar_shows_once_the_selection_settles(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "一", "雨夜里钟停了。");
    let mut o = open(cx, &e, &doc);
    let assist = o.view.read_with(o.cx, |v, _| v.assist().clone());
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 0..2, window, cx));
    draw(o.cx);
    assert!(
        assist.read_with(o.cx, |a, _| a.bar().is_none()),
        "not at once"
    );
    o.cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
    draw(o.cx);
    assert_eq!(
        assist.read_with(o.cx, |a, _| a.bar().cloned()),
        Some((0, 0..2))
    );
    // Bold from the bar; the bar goes, the selection stays.
    assist.update_in(o.cx, |a, window, cx| {
        a.bar_mark(gpui_prose::schema::inline::BOLD, window, cx)
    });
    assert!(o.editor.update(o.cx, |e, _| e.marks_at(0, 0).has("bold")));
    assert!(assist.read_with(o.cx, |a, _| a.bar().is_none()));
    // Quote from the bar.
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 0..2, window, cx));
    o.cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
    draw(o.cx);
    assist.update_in(o.cx, |a, window, cx| {
        a.bar_block(BlockChoice::Quote, window, cx)
    });
    let quoted = o.editor.update(o.cx, |e, _| {
        e.book().chapters[0]
            .doc
            .line(0)
            .block
            .get(gpui_prose::schema::block::QUOTE)
            .is_some()
    });
    assert!(quoted);
    // 添加批注: the host hears where.
    let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
    {
        let heard = heard.clone();
        o.cx.update(|_, cx| {
            cx.subscribe(&o.view, move |_, event: &CommentRequested, _| {
                *heard.borrow_mut() = Some((event.range.clone(), event.text.clone()));
            })
            .detach();
        });
    }
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 2..4, window, cx));
    o.cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
    draw(o.cx);
    assist.update(o.cx, |a, cx| a.bar_comment(cx));
    assert_eq!(*heard.borrow(), Some((2..4, "里钟".to_owned())));
    // Typing hides the bar.
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 0..2, window, cx));
    o.cx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
    draw(o.cx);
    assert!(assist.read_with(o.cx, |a, _| a.bar().is_some()));
    o.type_text("夜");
    assert!(assist.read_with(o.cx, |a, _| a.bar().is_none()));
}

#[gpui::test]
fn the_at_picker_creates_a_new_entry_when_no_exact_match(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("@新人物");
    let (kind, query, rows) = o.menu().expect("the picker is open");
    assert_eq!((kind, query.as_str()), (MenuKind::Mention, "新人物"));
    assert_eq!(rows, [MenuRow::CreateEntry("新人物".into())]);
    o.action(Newline);
    assert_eq!(o.text(), "新人物 \n");
    let has_entity = o
        .editor
        .update(o.cx, |e, _| e.marks_at(0, 0).entities().next().is_some());
    assert!(has_entity, "created entry should be linked in prose");
}
