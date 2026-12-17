//! Dragging selected text (`input/mouse.rs`, 2026-12-17 作者定): a press on
//! the selected words, moved past the threshold and let go elsewhere, moves
//! them there as one undo step (⌥: copies them), with a drop caret shown
//! while dragging; let go where it was, it is a click. Through the window:
//! real mouse events on the painted text.

use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px,
};

use super::*;
use crate::layout::BookPos;

/// Where the editor painted characters `range` of the chapter the
/// selection is in.
fn painted(
    editor: &Entity<ProseEditor>,
    cx: &mut VisualTestContext,
    range: std::ops::Range<usize>,
) -> Bounds<Pixels> {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    editor
        .update_in(cx, |e, window, cx| {
            e.bounds_for_range(range, Bounds::default(), window, cx)
        })
        .expect("the range is painted")
}

/// The middle of the character at `offset`.
fn on_char(
    editor: &Entity<ProseEditor>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Point<Pixels> {
    painted(editor, cx, offset..offset + 1).center()
}

/// Just right of the boundary before the character at `offset`.
fn before_char(
    editor: &Entity<ProseEditor>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Point<Pixels> {
    let b = painted(editor, cx, offset..offset + 1);
    point(b.left() + px(1.), b.center().y)
}

fn select_range(
    editor: &Entity<ProseEditor>,
    cx: &mut VisualTestContext,
    range: std::ops::Range<usize>,
) {
    editor.update_in(cx, |e, window, cx| e.select(0, range, window, cx));
    cx.run_until_parked();
}

fn sel(editor: &Entity<ProseEditor>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    editor.update(cx, |e, _| e.selection().range())
}

fn drop_caret(editor: &Entity<ProseEditor>, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    editor.update(cx, |e, cx| e.cursor_layer().read(cx).drop_caret())
}

/// Presses at `from`, drags through a point past the threshold to `to` and
/// lets go there with `up` held.
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, up: Modifiers) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        from + point(px(0.), px(6.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, up);
    cx.run_until_parked();
}

#[gpui::test]
fn selected_words_drag_to_where_they_are_let_go(cx: &mut TestAppContext) {
    let (editor, cx) = editor(
        cx,
        &[&[
            (BlockKind::Body, "雨夜钟停了。"),
            (BlockKind::Body, "天明。"),
        ]],
    );
    select_range(&editor, cx, 0..2);
    let from = on_char(&editor, cx, 0);
    let to = before_char(&editor, cx, 4);
    // While dragging: the text has not moved, a caret shows where it would go.
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    assert_eq!(sel(&editor, cx), 0..2, "a press on the selection keeps it");
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let caret = drop_caret(&editor, cx).expect("a drop caret");
    assert!((caret.left() - to.x).abs() < px(2.), "{caret:?} {to:?}");
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n天明。\n");
    // Let go: the words are there, selected; the caret is gone.
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(loro_text(&editor, cx, 0), "钟停雨夜了。\n天明。\n");
    assert_eq!(sel(&editor, cx), 2..4);
    assert_eq!(drop_caret(&editor, cx), None);
    // One undo puts them back.
    undo(&editor, cx);
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n天明。\n");
    // Into the next paragraph, before 「明」, with ⌥: a copy.
    select_range(&editor, cx, 0..2);
    let from = on_char(&editor, cx, 1);
    let to = before_char(&editor, cx, 8);
    drag(cx, from, to, Modifiers::alt());
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n天雨夜明。\n");
    assert_eq!(sel(&editor, cx), 8..10);
    undo(&editor, cx);
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n天明。\n");
}

#[gpui::test]
fn a_press_on_the_selection_without_a_drag_is_a_click(cx: &mut TestAppContext) {
    let (editor, cx) = editor(cx, &[&[(BlockKind::Body, "雨夜钟停了。")]]);
    select_range(&editor, cx, 0..4);
    let at = before_char(&editor, cx, 2);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        at + point(px(2.), px(0.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(sel(&editor, cx), 2..2, "the caret where it was pressed");
    assert_eq!(drop_caret(&editor, cx), None);
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n");
}

#[gpui::test]
fn let_go_on_the_selection_or_outside_nothing_moves(cx: &mut TestAppContext) {
    let (editor, cx) = editor(cx, &[&[(BlockKind::Body, "雨夜钟停了。")]]);
    select_range(&editor, cx, 1..4);
    // Dragged off and back onto the selected words.
    let from = on_char(&editor, cx, 1);
    let back = on_char(&editor, cx, 3);
    drag(cx, from, back, Modifiers::default());
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n");
    assert_eq!(sel(&editor, cx), 1..4, "still selected");
    assert_eq!(drop_caret(&editor, cx), None);
    // Let go outside the editor.
    let from = on_char(&editor, cx, 2);
    let elsewhere = before_char(&editor, cx, 5);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(elsewhere, MouseButton::Left, Modifiers::default());
    assert!(drop_caret(&editor, cx).is_some());
    let outside = point(px(-50.), px(-50.));
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n");
    assert_eq!(drop_caret(&editor, cx), None);
}

#[gpui::test]
fn a_moved_paragraph_keeps_its_look_and_marks(cx: &mut TestAppContext) {
    let (editor, cx) = editor(
        cx,
        &[&[
            (BlockKind::Body, "雨夜。"),
            (BlockKind::H2, "钟楼"),
            (BlockKind::Body, "天明。"),
        ]],
    );
    // 「钟」 bold, then the whole heading with its line break selected,
    // moved to the start of the first paragraph.
    select_range(&editor, cx, 4..5);
    editor.update_in(cx, |e, window, cx| e.toggle_mark(inline::BOLD, window, cx));
    select_range(&editor, cx, 4..7);
    let moved = editor.update_in(cx, |e, window, cx| {
        e.move_selection_to(
            BookPos {
                chapter: 0,
                offset: 0,
            },
            false,
            window,
            cx,
        )
    });
    assert!(moved);
    let (texts, kinds, bold) = editor.update(cx, |e, _| {
        let doc = &e.book().chapters[0].doc;
        (
            (0..doc.visible_lines())
                .map(|ix| doc.line(ix).text.to_string())
                .collect::<Vec<_>>(),
            (0..doc.visible_lines())
                .map(|ix| doc.line(ix).kind)
                .collect::<Vec<_>>(),
            doc.range_has_mark(0..1, inline::BOLD),
        )
    });
    assert_eq!(texts, ["钟楼", "雨夜。", "天明。"]);
    assert_eq!(kinds, [BlockKind::H2, BlockKind::Body, BlockKind::Body]);
    assert!(bold, "「钟」 is still bold");
    undo(&editor, cx);
    assert_eq!(loro_text(&editor, cx, 0), "雨夜。\n钟楼\n天明。\n");
}

#[gpui::test]
fn into_another_chapter_one_undo_takes_back_both(cx: &mut TestAppContext) {
    let (editor, cx) = editor(
        cx,
        &[
            &[(BlockKind::Body, "雨夜钟停了。")],
            &[(BlockKind::Body, "天明。")],
        ],
    );
    select_range(&editor, cx, 0..2);
    let moved = editor.update_in(cx, |e, window, cx| {
        e.move_selection_to(
            BookPos {
                chapter: 1,
                offset: 1,
            },
            false,
            window,
            cx,
        )
    });
    assert!(moved);
    assert_eq!(loro_text(&editor, cx, 0), "钟停了。\n");
    assert_eq!(loro_text(&editor, cx, 1), "天雨夜明。\n");
    let sel = editor.update(cx, |e, _| e.selection());
    assert_eq!((sel.chapter, sel.range()), (1, 1..3));
    undo(&editor, cx);
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n");
    assert_eq!(loro_text(&editor, cx, 1), "天明。\n");
}

#[gpui::test]
fn onto_itself_nothing_moves(cx: &mut TestAppContext) {
    let (editor, cx) = editor(cx, &[&[(BlockKind::Body, "雨夜钟停了。")]]);
    select_range(&editor, cx, 1..4);
    for offset in [1, 2, 4] {
        let moved = editor.update_in(cx, |e, window, cx| {
            e.move_selection_to(BookPos { chapter: 0, offset }, false, window, cx)
        });
        assert!(!moved, "{offset}");
    }
    assert_eq!(loro_text(&editor, cx, 0), "雨夜钟停了。\n");
}
