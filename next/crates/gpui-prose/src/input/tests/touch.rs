//! A finger on the text (`input/touch.rs`), with raw touches read by GPUI's
//! own recognizer: a tap, a pan, a finger held, the handles.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AppContext as _, Bounds, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    LongPressEvent, ParentElement as _, Pixels, PlatformInput, Point, Render, Styled as _,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, canvas, div, point,
    px,
};

use super::*;

/// A host as a phone's: the editor under a finger that may hold.
struct Host(Entity<ProseEditor>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let editor = self.0.clone();
        div()
            .id("host")
            .relative()
            .size_full()
            .child(self.0.clone())
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble {
                                return;
                            }
                            editor.update(cx, |p, cx| match e.phase {
                                TouchPhase::Started => {
                                    if p.hold_at(e.start_position, window, cx) {
                                        window.prevent_default();
                                    }
                                }
                                TouchPhase::Moved => p.hold_moved(e.position, cx),
                                _ => p.hold_ended(),
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

fn phone<'a>(
    cx: &'a mut TestAppContext,
    paragraphs: &[(BlockKind, &str)],
) -> (Entity<ProseEditor>, &'a mut VisualTestContext) {
    let book = book(&[paragraphs]);
    let (host, cx) = cx.add_window_view(|window, cx| {
        Host(cx.new(|cx| {
            let mut editor = ProseEditor::new(book, ProseStyle::default(), window, cx);
            editor.set_touch(true, cx);
            editor
        }))
    });
    let editor = host.read_with(cx, |host, _| host.0.clone());
    cx.update(|window, cx| {
        window.activate_window();
        window.blur(cx);
    });
    pump(cx);
    (editor, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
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
}

/// Lands and stays until the hold is recognized.
fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
}

/// The middle of the character at `offset`, as painted.
fn on_char(
    editor: &Entity<ProseEditor>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Point<Pixels> {
    cx.update(|window, _| window.refresh());
    pump(cx);
    editor
        .update_in(cx, |e, window, cx| {
            e.bounds_for_range(offset..offset + 1, Bounds::default(), window, cx)
        })
        .expect("the character is painted")
        .center()
}

fn selected(editor: &Entity<ProseEditor>, cx: &mut VisualTestContext) -> Range<usize> {
    editor.update(cx, |e, _| e.selection().range())
}

fn writing(editor: &Entity<ProseEditor>, cx: &mut VisualTestContext) -> bool {
    editor.update_in(cx, |e, window, cx| e.focus_handle(cx).is_focused(window))
}

const TEXT: &str = "天亮了。他推开窗，雨还在下。没有人说话。";

#[gpui::test]
fn a_tap_puts_the_caret(cx: &mut TestAppContext) {
    let (editor, cx) = phone(cx, &[(BlockKind::Body, TEXT)]);
    let at = on_char(&editor, cx, 6);
    tap(cx, at + point(px(2.), px(0.)));
    assert_eq!(selected(&editor, cx), 7..7, "after the middle of it");
    assert!(writing(&editor, cx));
}

#[gpui::test]
fn a_pan_leaves_the_caret_and_the_keyboard(cx: &mut TestAppContext) {
    let (editor, cx) = phone(cx, &[(BlockKind::Body, TEXT)]);
    let at = on_char(&editor, cx, 6);
    touch(cx, TouchPhase::Started, at);
    for step in 1..=6 {
        touch(
            cx,
            TouchPhase::Moved,
            at + point(px(step as f32 * 12.), px(2.)),
        );
    }
    touch(cx, TouchPhase::Ended, at + point(px(72.), px(2.)));
    assert_eq!(selected(&editor, cx), 0..0, "a pan selects nothing");
    assert!(!writing(&editor, cx), "nor does it bring the keyboard");
}

#[gpui::test]
fn a_held_finger_selects_the_sentence_without_the_keyboard(cx: &mut TestAppContext) {
    let (editor, cx) = phone(cx, &[(BlockKind::Body, TEXT)]);
    let at = on_char(&editor, cx, 6);
    hold(cx, at);
    assert_eq!(selected(&editor, cx), 4..14);
    // It moves on: the selection keeps the sentence and reaches further.
    let further = on_char(&editor, cx, 17);
    touch(cx, TouchPhase::Moved, further);
    let grown = selected(&editor, cx);
    assert_eq!(grown.start, 4);
    assert!((17..=18).contains(&grown.end), "{grown:?}");
    // Back before the sentence: from its end.
    let before = on_char(&editor, cx, 1);
    touch(cx, TouchPhase::Moved, before);
    let grown = selected(&editor, cx);
    assert!((1..=2).contains(&grown.start), "{grown:?}");
    assert_eq!(grown.end, 14);
    touch(cx, TouchPhase::Moved, at);
    touch(cx, TouchPhase::Ended, at);
    assert_eq!(selected(&editor, cx), 4..14);
    assert!(!writing(&editor, cx));
    assert!(editor.update(cx, |e, _| e.holds_selection()));

    // The next tap lets it go and no more; the one after it writes.
    tap(cx, on_char_quiet(at));
    assert!(selected(&editor, cx).is_empty());
    assert!(!writing(&editor, cx));
    tap(cx, at);
    assert!(writing(&editor, cx));
}

/// A tap far enough in time and place from the hold not to be its second.
fn on_char_quiet(at: Point<Pixels>) -> Point<Pixels> {
    at + point(px(60.), px(0.))
}

#[gpui::test]
fn a_hold_the_system_takes_ends(cx: &mut TestAppContext) {
    let (editor, cx) = phone(cx, &[(BlockKind::Body, TEXT)]);
    let at = on_char(&editor, cx, 6);
    hold(cx, at);
    touch(cx, TouchPhase::Cancelled, at);
    editor.update(cx, |e, _| assert!(e.input.touch.is_still()));
    assert_eq!(selected(&editor, cx), 4..14, "what it chose stays");
}

#[gpui::test]
fn the_handles_move_the_ends(cx: &mut TestAppContext) {
    let (editor, cx) = phone(cx, &[(BlockKind::Body, TEXT)]);
    let at = on_char(&editor, cx, 6);
    hold(cx, at);
    touch(cx, TouchPhase::Ended, at);
    let edges = |cx: &mut VisualTestContext| {
        pump(cx);
        editor
            .update_in(cx, |e, window, _| e.handles(window))
            .map(|edge| edge.expect("both ends are painted"))
    };

    // The end's knob, below its line, by three characters.
    let [_, end] = edges(cx);
    let knob = point(end.left(), end.bottom() + px(5.));
    let three = on_char(&editor, cx, 17).x - on_char(&editor, cx, 14).x;
    touch(cx, TouchPhase::Started, knob);
    touch(cx, TouchPhase::Moved, knob + point(three, px(0.)));
    touch(cx, TouchPhase::Ended, knob + point(three, px(0.)));
    assert_eq!(selected(&editor, cx), 4..17);
    assert!(editor.update(cx, |e, _| e.holds_selection()));

    // The start's, above it, past the other end: the ends change places,
    // and something always stays selected.
    let [start, _] = edges(cx);
    let knob = point(start.left(), start.top() - px(5.));
    let past = on_char(&editor, cx, 18).x - on_char(&editor, cx, 4).x;
    touch(cx, TouchPhase::Started, knob);
    touch(cx, TouchPhase::Moved, knob + point(past, px(0.)));
    touch(cx, TouchPhase::Cancelled, knob + point(past, px(0.)));
    assert_eq!(selected(&editor, cx), 17..18);
    editor.update(cx, |e, _| assert!(e.input.touch.is_still()));

    // Off the handles, a pan is a pan.
    let far = on_char(&editor, cx, 1);
    touch(cx, TouchPhase::Started, far);
    touch(cx, TouchPhase::Moved, far + point(px(40.), px(0.)));
    touch(cx, TouchPhase::Ended, far + point(px(40.), px(0.)));
    assert_eq!(selected(&editor, cx), 17..18);
}

#[gpui::test]
fn a_format_keeps_the_held_words(cx: &mut TestAppContext) {
    let (editor, cx) = phone(cx, &[(BlockKind::Body, TEXT)]);
    let at = on_char(&editor, cx, 6);
    hold(cx, at);
    touch(cx, TouchPhase::Ended, at);
    editor.update_in(cx, |e, window, cx| {
        e.set_paragraphs(BlockKind::H2, window, cx);
        e.keep_held();
    });
    pump(cx);
    assert_eq!(selected(&editor, cx), 4..14);
    assert!(editor.update(cx, |e, _| {
        e.holds_selection() && e.book().chapters[0].doc.line(0).block.kind() == BlockKind::H2
    }));
    assert!(!writing(&editor, cx));
}

#[gpui::test]
fn without_touch_nothing_is_a_fingers(cx: &mut TestAppContext) {
    let (editor, cx) = editor(cx, &[&[(BlockKind::Body, TEXT)]]);
    editor.update_in(cx, |e, window, cx| e.select(0, 4..14, window, cx));
    pump(cx);
    assert!(editor.update_in(cx, |e, window, _| {
        !e.holds_selection() && e.handles(window) == [None, None]
    }));
}
