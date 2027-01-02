//! The iPhone's software keyboard. UIKit sends no keys: GPUI's iOS backend
//! (`gpui_platform_ios`, `text_input.rs`) turns its `UITextInput` calls into
//! calls on the editor's input handler, and [`Uikit`] here makes the same
//! ones in the same order, with the same refusals. Return and Delete must do
//! what Enter and Backspace do on a Mac's keyboard, whatever is around the
//! caret; Chinese is composed as on the desktop.

use std::ops::Range;

use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, px};

use super::*;
use crate::{schema::block, text::segment};

/// What `gpui_platform_ios` asks of the editor for one `UITextInput` call.
struct Uikit<'a, 'b> {
    editor: &'a Entity<ProseEditor>,
    cx: &'b mut VisualTestContext,
}

impl Uikit<'_, '_> {
    fn ask<T>(
        &mut self,
        f: impl FnOnce(&mut ProseEditor, &mut gpui::Window, &mut gpui::Context<ProseEditor>) -> T,
    ) -> T {
        self.editor.update_in(self.cx, f)
    }

    /// `document_range`: everything outside it is refused.
    fn document(&mut self) -> Range<usize> {
        self.ask(|e, window, cx| {
            e.text_input_editable_range(window, cx)
                .or_else(|| e.text_length_utf16(window, cx).map(|len| 0..len))
                .expect("UIKit can edit only where the document's length is known")
        })
    }

    fn selected(&mut self) -> Range<usize> {
        self.ask(|e, window, cx| e.selected_text_range(false, window, cx).unwrap().range)
    }

    fn marked(&mut self) -> Option<Range<usize>> {
        self.ask(|e, window, cx| e.marked_text_range(window, cx))
    }

    /// `textInRange:`, which refuses an answer for another range.
    fn text(&mut self, range: Range<usize>) -> String {
        let (text, actual) = self.ask(|e, window, cx| {
            let mut actual = None;
            let text = e.text_for_range(range.clone(), &mut actual, window, cx);
            (text.unwrap(), actual)
        });
        assert!(actual.is_none_or(|actual| actual == range));
        assert_eq!(text.encode_utf16().count(), range.len());
        text
    }

    /// The gate every edit passes.
    fn edits(&mut self) {
        let (document, selected, marked) = (self.document(), self.selected(), self.marked());
        let inside = |r: &Range<usize>| document.start <= r.start && r.end <= document.end;
        assert!(inside(&selected) && marked.as_ref().is_none_or(inside));
    }

    fn insert_text(&mut self, text: &str) {
        self.edits();
        self.ask(|e, window, cx| e.replace_text_in_range(None, text, window, cx));
        self.cx.run_until_parked();
    }

    fn set_marked_text(&mut self, text: &str) {
        self.edits();
        let end = text.encode_utf16().count();
        self.ask(|e, window, cx| {
            e.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx)
        });
        self.cx.run_until_parked();
    }

    fn unmark_text(&mut self) {
        self.edits();
        self.ask(|e, window, cx| e.unmark_text(window, cx));
        self.cx.run_until_parked();
    }

    fn delete_backward(&mut self) {
        self.edits();
        let mut range = self.selected();
        if range.is_empty() {
            if range.start == 0 {
                return;
            }
            let before = self.text(0..range.start);
            let cluster = &before[segment::prev_grapheme(&before, before.len())..];
            range.start -= cluster.encode_utf16().count();
        }
        self.ask(|e, window, cx| e.replace_text_in_range(Some(range), "", window, cx));
        self.cx.run_until_parked();
    }

    fn select(&mut self, range: Range<usize>) {
        self.edits();
        self.ask(|e, window, cx| e.set_selected_text_range(range, window, cx));
        self.cx.run_until_parked();
    }

    fn rects(&mut self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        self.ask(|e, window, cx| e.selection_bounds_for_range(range, Bounds::default(), window, cx))
    }

    fn first_rect(&mut self, range: Range<usize>) -> Bounds<Pixels> {
        self.ask(|e, window, cx| {
            e.bounds_for_range(range, Bounds::default(), window, cx)
                .expect("on screen")
        })
    }
}

/// Keys as iOS sends them, until dropped.
struct KeysAsText;

impl KeysAsText {
    fn on() -> Self {
        gpui_ime::keys::set_arrive_as_text(true);
        Self
    }
}

impl Drop for KeysAsText {
    fn drop(&mut self) {
        gpui_ime::keys::set_arrive_as_text(cfg!(target_os = "ios"));
    }
}

type Attrs = Vec<(&'static str, loro::LoroValue)>;

/// One paragraph of a sample: its text and its block attributes.
type Paragraph = (&'static str, Attrs);

fn sample<'a>(
    cx: &'a mut TestAppContext,
    paragraphs: &[Paragraph],
) -> (Entity<ProseEditor>, &'a mut VisualTestContext) {
    let texts: Vec<_> = paragraphs
        .iter()
        .map(|(text, _)| (BlockKind::Body, *text))
        .collect();
    let (editor, cx) = keyed_editor(cx, KeyScheme::Mac, &[&texts]);
    editor.update(cx, |e, cx| {
        let doc = &mut e.book_mut().chapters[0].doc;
        for (line, (_, attrs)) in paragraphs.iter().enumerate() {
            for (key, value) in attrs {
                doc.set_block_attr(line, key, Some(value.clone()), "seed");
            }
        }
        e.refresh_chapter(0, cx);
    });
    (editor, cx)
}

/// Everything the author sees of the chapter: each paragraph's text and
/// block attributes, and the selection. Of a paragraph's id only the counter
/// (which paragraph keeps its own): the rest is the document's random peer.
fn state(editor: &Entity<ProseEditor>, cx: &mut VisualTestContext) -> Vec<String> {
    editor.update(cx, |e, _| {
        let doc = &e.book().chapters[0].doc;
        let mut state: Vec<_> = (0..doc.visible_lines())
            .map(|ix| {
                let line = doc.line(ix);
                let mut attrs = line.block.clone();
                let id = attrs.bid().and_then(|id| id.split_once('@'));
                let id = id.map(|(counter, _)| counter.to_owned());
                attrs.set(block::ID, id.map(Into::into));
                format!("{:?} {:?} {attrs:?}", line.kind, line.text)
            })
            .collect();
        state.push(format!("{:?}", e.selection().range()));
        state
    })
}

/// Presses `key` on a Mac's keyboard in one editor and on the iPhone's in
/// its twin, the caret (or selection) at `at`, and checks that both end up
/// the same, undo included.
fn same_as_the_key(
    cx: &mut TestAppContext,
    paragraphs: &[Paragraph],
    at: Range<usize>,
    key: &str,
) -> Vec<String> {
    let mut results = Vec::new();
    for ios in [false, true] {
        let (editor, cx) = sample(cx, paragraphs);
        editor.update_in(cx, |e, window, cx| e.select(0, at.clone(), window, cx));
        cx.run_until_parked();
        let before = state(&editor, cx);
        if ios {
            let _keys = KeysAsText::on();
            let mut uikit = Uikit {
                editor: &editor,
                cx,
            };
            match key {
                "enter" => uikit.insert_text("\n"),
                _ => uikit.delete_backward(),
            }
        } else {
            cx.simulate_keystrokes(key);
        }
        let after = state(&editor, cx);
        assert_ne!(before, after, "{key} at {at:?} did something");
        undo(&editor, cx);
        results.push((after, state(&editor, cx)));
    }
    let ios = results.pop().unwrap();
    let mac = results.pop().unwrap();
    assert_eq!(ios, mac, "{key} at {at:?}");
    ios.0
}

fn plain(text: &'static str) -> Paragraph {
    (text, Vec::new())
}

fn list(text: &'static str) -> Paragraph {
    (text, vec![(block::LIST, "bullet".into())])
}

fn heading(text: &'static str) -> Paragraph {
    (text, vec![(block::HEADING, 2i64.into())])
}

fn quote(text: &'static str) -> Paragraph {
    (text, vec![(block::QUOTE, true.into())])
}

#[gpui::test]
fn return_splits_a_paragraph_as_enter_does(cx: &mut TestAppContext) {
    let after = same_as_the_key(cx, &[plain("春眠不觉晓")], 2..2, "enter");
    assert_eq!(
        after.len(),
        3,
        "two paragraphs and the selection: {after:?}"
    );
    // At the ends, and over a selection (also across paragraphs).
    same_as_the_key(cx, &[plain("春眠不觉晓")], 0..0, "enter");
    same_as_the_key(cx, &[plain("春眠不觉晓")], 5..5, "enter");
    same_as_the_key(cx, &[plain("春眠不觉晓")], 1..3, "enter");
    same_as_the_key(cx, &[plain("春眠"), plain("不觉晓")], 1..4, "enter");
}

#[gpui::test]
fn return_continues_and_leaves_blocks_as_enter_does(cx: &mut TestAppContext) {
    // A heading's next paragraph is body text.
    same_as_the_key(cx, &[heading("第一节")], 3..3, "enter");
    // A list goes on, and an empty item leaves it.
    same_as_the_key(cx, &[list("买菜")], 2..2, "enter");
    same_as_the_key(cx, &[list("买菜"), list("")], 3..3, "enter");
    same_as_the_key(cx, &[quote("引文")], 2..2, "enter");
    same_as_the_key(cx, &[quote("引文"), quote("")], 3..3, "enter");
}

#[gpui::test]
fn delete_is_backspace(cx: &mut TestAppContext) {
    same_as_the_key(cx, &[plain("春眠不觉晓")], 3..3, "backspace");
    same_as_the_key(cx, &[plain("春眠不觉晓")], 1..3, "backspace");
    // A cluster of several code points and of a surrogate pair goes whole.
    same_as_the_key(cx, &[plain("好👨‍👩‍👧")], 6..6, "backspace");
    same_as_the_key(cx, &[plain("好𠮷")], 2..2, "backspace");
    // Paragraphs join.
    same_as_the_key(cx, &[plain("春眠"), plain("不觉晓")], 3..3, "backspace");
    // A list item, a heading and a quote become body text first.
    same_as_the_key(cx, &[plain("清单"), list("买菜")], 3..3, "backspace");
    same_as_the_key(cx, &[plain("正文"), heading("第一节")], 3..3, "backspace");
    same_as_the_key(cx, &[plain("正文"), quote("引文")], 3..3, "backspace");
}

#[gpui::test]
fn typing_and_autocorrection_are_text(cx: &mut TestAppContext) {
    let (editor, cx) = sample(cx, &[plain("")]);
    let _keys = KeysAsText::on();
    let mut uikit = Uikit {
        editor: &editor,
        cx,
    };
    uikit.insert_text("t");
    uikit.insert_text("eh");
    // A correction names the word it replaces.
    uikit.ask(|e, window, cx| e.replace_text_in_range(Some(0..3), "the", window, cx));
    uikit.insert_text(" ");
    assert_eq!(uikit.text(0..4), "the ");
    // Several lines at once (a dictated passage) are text, a paragraph each.
    uikit.insert_text("end\nnext");
    assert_eq!(loro_text(&editor, cx, 0), "the end\nnext\n");
}

#[gpui::test]
fn pinyin_is_composed_out_of_the_document(cx: &mut TestAppContext) {
    let (editor, cx) = sample(cx, &[plain("春晓")]);
    select(&editor, cx, 0, 1);
    let _keys = KeysAsText::on();
    let mut uikit = Uikit {
        editor: &editor,
        cx,
    };
    for step in ["m", "mi", "mian"] {
        uikit.set_marked_text(step);
    }
    assert_eq!(uikit.marked(), Some(1..5));
    assert_eq!(uikit.selected(), 5..5);
    let len = uikit.document().end;
    assert_eq!(uikit.text(0..len), "春mian晓\n");
    // Delete while composing arrives as a shorter marked text, or as a
    // deletion inside it; neither is a Backspace in the document.
    uikit.set_marked_text("mia");
    uikit.set_marked_text("mian");
    assert_eq!(loro_text(&editor, uikit.cx, 0), "春晓\n");
    uikit.insert_text("眠");
    assert_eq!(uikit.marked(), None);
    assert_eq!(loro_text(&editor, uikit.cx, 0), "春眠晓\n");
    // Return while composing takes the letters as they stand: no paragraph.
    uikit.set_marked_text("abc");
    uikit.unmark_text();
    assert_eq!(loro_text(&editor, uikit.cx, 0), "春眠abc晓\n");
    // And one undo takes a confirmed word away.
    undo(&editor, uikit.cx);
    assert_eq!(loro_text(&editor, uikit.cx, 0), "春眠晓\n");
}

#[gpui::test]
fn the_system_can_read_move_and_measure_the_selection(cx: &mut TestAppContext) {
    let long = "春眠不觉晓处处闻啼鸟夜来风雨声花落知多少".repeat(12);
    let long: &'static str = Box::leak(long.into_boxed_str());
    let (editor, cx) = sample(cx, &[plain(long), plain("白日依山尽")]);
    let mut uikit = Uikit {
        editor: &editor,
        cx,
    };
    let chars = long.chars().count();
    uikit.select(3..5);
    assert_eq!(uikit.selected(), 3..5);
    assert_eq!(uikit.text(3..5), "觉晓");
    // The caret's rectangle, on the row it is on.
    let (first, later) = (
        uikit.first_rect(0..0),
        uikit.first_rect(chars - 1..chars - 1),
    );
    assert!(later.top() >= first.bottom(), "{first:?} {later:?}");
    // One rectangle a row, in order, the first holding the start and the
    // last the end, across paragraphs.
    let rects = uikit.rects(2..chars + 1 + 3);
    assert!(rects.len() >= 3, "{rects:?}");
    assert!(
        rects
            .windows(2)
            .all(|w| w[1].top() >= w[0].bottom() - px(0.5))
    );
    let start = uikit.first_rect(2..2);
    let end = uikit.first_rect(chars + 1 + 3..chars + 1 + 3);
    assert_eq!(rects[0].origin, start.origin);
    assert!((rects.last().unwrap().right() - end.left()).abs() < px(1.));
    // A point on the page is the position under it.
    let at = uikit.first_rect(4..4);
    let hit = uikit.ask(|e, window, cx| {
        let on_the_character = point(at.left() + px(1.), at.top() + px(4.));
        e.character_index_for_point(on_the_character, window, cx)
    });
    assert_eq!(hit, Some(4));
}

/// The keyboard remembers what it typed and is told of the rest: untold, it
/// went on composing the pinyin a tap had dropped, at the new caret.
#[gpui::test]
fn the_keyboard_hears_of_what_it_did_not_type(cx: &mut TestAppContext) {
    let (editor, cx) = sample(cx, &[plain("春眠不觉晓"), list("处处")]);
    let _keys = KeysAsText::on();
    let news = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        editor.read_with(cx, |e, _| e.told.news())
    };
    editor.update_in(cx, |e, window, cx| e.select(0, 5..5, window, cx));
    let start = news(cx);
    let uikit = |cx: &mut VisualTestContext, f: &dyn Fn(&mut Uikit)| {
        f(&mut Uikit {
            editor: &editor,
            cx,
        });
    };
    uikit(cx, &|k| {
        k.insert_text("，");
        k.set_marked_text("wen");
        k.set_marked_text("闻");
        k.unmark_text();
        k.select(2..2);
    });
    assert_eq!(news(cx), start, "typed, composed and moved by the keyboard");
    // A tap elsewhere drops the marked text and moves the caret.
    uikit(cx, &|k| k.set_marked_text("zh"));
    assert_eq!(news(cx), start);
    editor.update_in(cx, |e, window, cx| e.press_at(0, 4, 1, false, window, cx));
    assert_eq!(news(cx), start + 1, "the composition is over");
    uikit(cx, &|k| assert_eq!(k.marked(), None));
    // Return is the editor's own work, and so is undo.
    uikit(cx, &|k| k.insert_text("\n"));
    assert_eq!(news(cx), start + 2, "a paragraph split");
    undo(&editor, cx);
    assert_eq!(news(cx), start + 3, "undone");
    assert_eq!(news(cx), start + 3, "told once");
}

/// A sentence starts with a capital, and a made-up name is not corrected.
#[gpui::test]
fn prose_asks_for_capitals_and_no_corrections(cx: &mut TestAppContext) {
    let (editor, cx) = sample(cx, &[plain("Call me Ishmael.")]);
    let said = editor.update_in(cx, |e, window, cx| e.text_input_configuration(window, cx));
    assert_eq!(said.autocapitalize, gpui::Autocapitalize::Sentences);
    assert!(!said.autocorrect);
}
