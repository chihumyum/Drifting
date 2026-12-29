//! The editor's helpers around typing on a real workspace: automatic entity
//! links and their repair, the @ picker, the slash menu, the selection bar.

use std::time::Duration;

use dr_editor::assist::{Format, MenuKind, MenuRow};
use dr_editor::{ChapterEditor, CommentRequested, EditorSettings};
use dr_store::Library;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{Entity, EntityInputHandler, Focusable, TestAppContext, VisualTestContext, px, size};
use gpui_prose::ProseEditor;
use gpui_prose::input::actions::{Backspace, MoveDown, Newline, Undo};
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

/// However many names one paragraph has: their links are one commit, joined
/// to the typing they came from however long the author wrote.
#[gpui::test]
fn several_names_undo_with_the_typing_in_one_step(cx: &mut TestAppContext) {
    let e = env();
    let ye = element(&e, "叶青知", &[]);
    let an = element(&e, "安娜", &[]);
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("安娜和叶青知、安娜。");
    // Longer than edits of one step may lie apart, as the pause before the
    // links is.
    std::thread::sleep(Duration::from_millis(600));
    o.wait_links();
    assert!(o.linked(0, &an) && o.linked(3, &ye) && o.linked(7, &an));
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
    o.type_text("码头");
    o.caret(0);
    o.type_text("/h2");
    let rows = o.menu().unwrap().2;
    assert_eq!(rows, [MenuRow::Format(Format::H2)]);
    o.action(Newline);
    assert_eq!(o.text(), "码头\n");
    let kind = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line(0).kind);
    assert_eq!(kind, BlockKind::H2);
    // A rule where the caret is, the caret after it.
    o.caret(2);
    o.type_text(" /分隔");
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
    assert_eq!(o.text(), "码头 \n\n\n");
    assert!(rule && lines == 3, "{lines} {attrs:?}");
    assert_eq!(head, 5, "the caret on the paragraph after the rule");
}

/// A word with a slash in it is a word: no menu comes up under it, and Enter
/// after it is a new paragraph with every character still there.
#[gpui::test]
fn enter_after_a_word_with_a_slash_is_enter(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "一", "");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    let words = ["时速60km/h", "and/or", "1/2", "上/下", "见 http://a.com/b"];
    for word in words {
        o.type_text(word);
        assert!(o.menu().is_none(), "{word}");
        o.action(Newline);
    }
    assert_eq!(o.text(), format!("{}\n\n", words.join("\n")));
    let kinds: Vec<BlockKind> = o.editor.update(o.cx, |e, _| {
        let doc = &e.book().chapters[0].doc;
        doc.lines().iter().map(|l| l.kind).collect()
    });
    assert!(kinds.iter().all(|k| *k == BlockKind::Body), "{kinds:?}");
    // After a space it is the menu's, and with nothing by that name in it
    // Enter is Enter.
    o.type_text("雨夜 /没有这样");
    assert!(o.menu().is_none());
    o.action(Newline);
    o.type_text("雨夜 /居中");
    assert_eq!(o.menu().unwrap().2, [MenuRow::Format(Format::Center)]);
}

/// All the formats are more rows than a list has room for: it is so high and
/// no higher, and the arrow keys bring the row they are on into it.
#[gpui::test]
fn the_slash_menu_scrolls_to_the_row_the_keys_are_on(cx: &mut TestAppContext) {
    let e = env();
    let doc = chapter(&e, "一", "雨夜。");
    let mut o = open(cx, &e, &doc);
    o.caret(0);
    o.type_text("/");
    o.cx.run_until_parked();
    let count = o.menu().unwrap().2.len();
    let shows = |o: &mut Open<'_>, ix: usize| {
        o.cx.run_until_parked();
        let list = o.cx.debug_bounds("dr-editor-picker-rows").unwrap();
        let row = format!("dr-editor-picker-row-{ix}");
        let row = o.cx.debug_bounds(Box::leak(row.into_boxed_str())).unwrap();
        assert!(f32::from(list.size.height) <= 384., "{list:?}");
        // To the half pixel an offset is rounded by.
        row.top() >= list.top() - px(0.5) && row.bottom() <= list.bottom() + px(0.5)
    };
    assert!(shows(&mut o, 0) && !shows(&mut o, count - 1));
    for ix in 1..count {
        o.action(MoveDown);
        assert!(shows(&mut o, ix), "row {ix} of {count}");
    }
    assert!(!shows(&mut o, 0));
    // Past the last, the first again.
    o.action(MoveDown);
    assert!(shows(&mut o, 0));
}

#[gpui::test]
fn the_slash_menu_centres_and_right_aligns(cx: &mut TestAppContext) {
    use gpui_prose::schema::block::{ALIGN, CODE_BLOCK};
    let e = env();
    let doc = chapter(&e, "一", "雨夜。\n钟停了。");
    let mut o = open(cx, &e, &doc);
    let align = |o: &mut Open<'_>, line: usize| {
        o.editor.update(o.cx, |e, _| {
            e.book().chapters[0]
                .doc
                .line(line)
                .block
                .get(ALIGN)
                .and_then(|v| v.as_string().map(|s| s.to_string()))
        })
    };
    // Both come with the formats, after 引用.
    o.caret(0);
    o.type_text("/");
    let rows = o.menu().unwrap().2;
    let quote = rows
        .iter()
        .position(|r| *r == MenuRow::Format(Format::Quote))
        .unwrap();
    assert_eq!(
        rows[quote + 1..quote + 3],
        [
            MenuRow::Format(Format::Center),
            MenuRow::Format(Format::Right)
        ]
    );
    o.cx.simulate_keystrokes("escape");
    o.action(Backspace);
    // 居中: the paragraph, not the slash.
    o.type_text("/居中");
    assert_eq!(o.menu().unwrap().2, [MenuRow::Format(Format::Center)]);
    o.action(Newline);
    assert_eq!(o.text(), "雨夜。\n钟停了。\n");
    assert_eq!(align(&mut o, 0).as_deref(), Some("center"));
    assert_eq!(align(&mut o, 1), None);
    // 右对齐 over it, then 右对齐 again: back to the left.
    o.type_text("/右对齐");
    o.action(Newline);
    assert_eq!(align(&mut o, 0).as_deref(), Some("right"));
    o.type_text("/右对齐");
    o.action(Newline);
    assert_eq!(align(&mut o, 0), None);
    assert_eq!(o.text(), "雨夜。\n钟停了。\n");
    // One step each: the undo takes back the last one only.
    o.action(Undo);
    assert_eq!(align(&mut o, 0).as_deref(), Some("right"));
    // A code block has no alignment.
    let start = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line_start(1));
    o.editor.update_in(o.cx, |e, window, cx| {
        e.edit_chapter(0, gpui_prose::HostStep::Own, window, cx, |doc| {
            doc.set_block_attr(
                1,
                CODE_BLOCK,
                Some("".into()),
                gpui_prose::text::ORIGIN_USER,
            );
            None
        });
    });
    o.caret(start);
    o.type_text("/");
    let rows = o.menu().unwrap().2;
    assert!(!rows.contains(&MenuRow::Format(Format::Center)), "{rows:?}");
}

#[gpui::test]
fn a_pasted_web_address_links_the_selected_words(cx: &mut TestAppContext) {
    use gpui::ClipboardItem;
    use gpui_prose::input::actions::Paste;
    use gpui_prose::schema::inline::LINK;
    let e = env();
    let doc = chapter(&e, "一", "去看看雾港的灯塔。");
    let mut o = open(cx, &e, &doc);
    let link = |o: &mut Open<'_>, at: usize| {
        o.editor.update(o.cx, |e, _| {
            e.marks_at(0, at)
                .get(LINK)
                .and_then(|v| v.as_string().map(|s| s.to_string()))
        })
    };
    // 雾港 selected, an address on the clipboard: the words stay and link.
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 3..5, window, cx));
    o.cx.write_to_clipboard(ClipboardItem::new_string(
        " https://example.com/fog\n".into(),
    ));
    o.action(Paste);
    assert_eq!(o.text(), "去看看雾港的灯塔。\n");
    let url = Some("https://example.com/fog".to_owned());
    assert_eq!((link(&mut o, 3), link(&mut o, 4)), (url.clone(), url));
    assert_eq!((link(&mut o, 2), link(&mut o, 5)), (None, None));
    // One undo takes the link back.
    o.action(Undo);
    assert_eq!(o.text(), "去看看雾港的灯塔。\n");
    assert_eq!(link(&mut o, 3), None);
    // Anything but one whole address pastes as before, over the words.
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 3..5, window, cx));
    o.cx.write_to_clipboard(ClipboardItem::new_string("见 https://example.com".into()));
    o.action(Paste);
    assert_eq!(o.text(), "去看看见 https://example.com的灯塔。\n");
    // And with no selection, the address is pasted as text.
    o.caret(0);
    o.cx.write_to_clipboard(ClipboardItem::new_string("https://example.com".into()));
    o.action(Paste);
    assert!(
        o.text().starts_with("https://example.com去看看"),
        "{}",
        o.text()
    );
}

#[gpui::test]
fn command_option_c_makes_a_code_block(cx: &mut TestAppContext) {
    use gpui_prose::schema::block::CODE_BLOCK;
    let e = env();
    let doc = chapter(&e, "一", "甲\n乙\n丙");
    let mut o = open(cx, &e, &doc);
    o.cx.update(|_, cx| cx.bind_keys(dr_editor::highlight::key_bindings()));
    let code = |o: &mut Open<'_>| -> Vec<bool> {
        o.editor.update(o.cx, |e, _| {
            let doc = &e.book().chapters[0].doc;
            (0..doc.visible_lines())
                .map(|ix| doc.line(ix).block.get(CODE_BLOCK).is_some())
                .collect()
        })
    };
    // The paragraphs the selection touches; one ending at a paragraph's
    // start leaves that one out.
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 1..4, window, cx));
    let keys = if cfg!(target_os = "macos") {
        "cmd-alt-c"
    } else {
        "ctrl-alt-c"
    };
    o.cx.simulate_keystrokes(keys);
    draw(o.cx);
    assert_eq!(code(&mut o), [true, true, false]);
    assert_eq!(o.text(), "甲\n乙\n丙\n");
    // Again over them: body text again; once more where one is not: all.
    o.cx.simulate_keystrokes(keys);
    draw(o.cx);
    assert_eq!(code(&mut o), [false, false, false]);
    o.caret(4);
    o.cx.simulate_keystrokes(keys);
    draw(o.cx);
    assert_eq!(code(&mut o), [false, false, true]);
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 0..5, window, cx));
    o.cx.simulate_keystrokes(keys);
    draw(o.cx);
    assert_eq!(code(&mut o), [true, true, true]);
    // One step: the undo takes back the last one only.
    o.action(Undo);
    assert_eq!(code(&mut o), [false, false, true]);
}

#[gpui::test]
fn selected_words_drag_in_a_chapter(cx: &mut TestAppContext) {
    use gpui::{Bounds, Modifiers, MouseButton, point};
    let e = env();
    let doc = chapter(&e, "一", "雨夜钟停了。");
    let mut o = open(cx, &e, &doc);
    o.editor
        .update_in(o.cx, |e, window, cx| e.select(0, 0..2, window, cx));
    draw(o.cx);
    // Wait for the selection bar, as an author would.
    o.cx.executor().advance_clock(Duration::from_millis(600));
    draw(o.cx);
    let painted = |o: &mut Open<'_>, at: usize| {
        o.editor
            .update_in(o.cx, |e, window, cx| {
                e.bounds_for_range(at..at + 1, Bounds::default(), window, cx)
            })
            .expect("painted")
    };
    let from = painted(&mut o, 0).center();
    let before = painted(&mut o, 4);
    let to = point(before.left() + gpui::px(1.), before.center().y);
    o.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    o.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    o.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(o.cx);
    assert_eq!(o.text(), "钟停雨夜了。\n");
    o.action(Undo);
    assert_eq!(o.text(), "雨夜钟停了。\n");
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
    o.caret(0);
    o.type_text("/");
    let rows = o.menu().unwrap().2;
    assert_eq!(
        rows[rows.len() - 4..],
        SlashAction::ALL.map(MenuRow::Action)
    );
    o.cx.simulate_keystrokes("escape");
    o.action(Backspace);
    // 待办: a marker at the paragraph's start, the caret where it was.
    o.caret(4);
    o.type_text("/待办");
    o.action(Newline);
    assert_eq!(o.text(), "雨夜。\n待办：钟停了。\n");
    let todos = o.view.read_with(o.cx, |v, _| v.todo_markers().len());
    assert_eq!(todos, 1);
    // 批注: the host hears the paragraph.
    o.caret(0);
    o.type_text("/批注");
    o.action(Newline);
    assert_eq!(*heard_comment.borrow(), Some((0..3, "雨夜。".to_owned())));
    // 位置链接: the second paragraph's link, on the clipboard.
    let start = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line_start(1));
    o.caret(start);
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
    assert_eq!(o.text(), "雨夜。\n@待办：钟停了。\n");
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
    // Bold from the bar: the selection stays, and the bar where it is.
    let place = |o: &mut Open<'_>| {
        draw(o.cx);
        o.cx.debug_bounds("dr-editor-bar").expect("the bar shows")
    };
    let stood = place(&mut o);
    assist.update_in(o.cx, |a, window, cx| a.format(Format::Bold, window, cx));
    assert!(o.editor.update(o.cx, |e, _| e.marks_at(0, 0).has("bold")));
    assert!(assist.read_with(o.cx, |a, _| a.bar().is_some()));
    assert_eq!(place(&mut o), stood);
    // By its key the same.
    o.action(gpui_prose::input::actions::ToggleItalic);
    assert_eq!(place(&mut o), stood);
    // The words grow down to where it is: it stays, clear of them.
    for _ in 0..2 {
        assist.update_in(o.cx, |a, window, cx| a.format(Format::H2, window, cx));
        let bar = place(&mut o);
        let words = o.editor.update(o.cx, |e, _| e.range_bounds(0, 0..2));
        assert!(!bar.intersects(&words.unwrap()), "{bar:?} {words:?}");
        assert!((bar.top() - stood.top()).abs() < px(40.0));
    }
    let kind = o
        .editor
        .update(o.cx, |e, _| e.book().chapters[0].doc.line(0).kind);
    assert_eq!(kind, BlockKind::Body, "on, then off again");
    // Quote from the bar.
    assist.update_in(o.cx, |a, window, cx| a.format(Format::Quote, window, cx));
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
    // A person of the first category, never a chapter (EDT-029).
    let entries = out(&e.ws, "entry.list", json!({"book": e.book, "all": true}));
    let entries = entries.as_array().unwrap();
    let made = entries.iter().find(|x| x["title"] == "新人物").unwrap();
    assert_eq!(made["template"], "tpl-character");
    let home = entries.iter().find(|x| x["id"] == made["parent"]).unwrap();
    assert_eq!(home["template"], "tpl-category");
}
