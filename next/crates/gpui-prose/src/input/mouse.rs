//! Mouse: click to place the caret, shift-click to extend, double click to
//! select a word (ICU), triple click to select a paragraph, drag to select
//! (scrolling when dragged past the edge).
//!
//! A drag keeps the unit of the click that started it: after a double click
//! the selection grows word by word, after a triple click paragraph by
//! paragraph, always keeping the whole first word (or paragraph) and
//! reaching the far edge of the one under the pointer, in either direction.
//!
//! In the whole-book view a drag or a shift-click may cross into other
//! chapters: the selection then spans chapters (`span.rs`). Titles and the
//! host's chapter heads and ends are not text; dragging over them selects
//! up to the nearest paragraph.
//!
//! A press elsewhere in the text while an input method is composing drops
//! the marked text, here and in the input method, and then places the caret
//! (the author's rule, `docs/rust-rewrite/kernel-v5.md` §15, item 37: the
//! same as losing focus, never half-typed pinyin left behind). A press
//! inside the marked text is the input method's and does nothing here.
//!
//! Selected text can be dragged elsewhere (2026-12-17 作者定, as the 0.1
//! client's ProseMirror did): a press on the selected words does not place
//! the caret at once ([`TextDrag`]). Let go there, it is a click; moved
//! [`TEXT_DRAG_THRESHOLD`] or more, the selected text goes where the pointer
//! is let go, shown meanwhile by a caret that does not blink
//! ([`crate::render::cursor::CursorLayer`]). It moves as it is, its marks and, for
//! whole paragraphs, their look (a paste of [`ProseDoc::fragment`]); with ⌥
//! (Alt) held as the button goes up it is copied instead. One undo step; into
//! another chapter of the whole-book view, one step in each, undone
//! together (`span.rs`'s edit groups). Let go on the selection itself, off
//! the text, on an embed or a rule, or outside the editor, nothing moves. A
//! selection that holds an embed or crosses chapters is not dragged: a press
//! on it places the caret.
//!
//! [`ProseDoc::fragment`]: crate::text::ProseDoc::fragment

use std::ops::Range;

use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Window, px, size,
};

use super::Selection;
use crate::{
    ProseEditor,
    layout::{Affinity, BookPos},
    schema::{OBJECT, block},
    text::{ORIGIN_USER, PastePlan, segment},
};

/// How far the pointer moves from a press on selected text before the text
/// is dragged (less is a click).
pub const TEXT_DRAG_THRESHOLD: Pixels = px(4.);

/// A press on the selected text, until the button goes up.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextDrag {
    /// Where the press was, in window coordinates.
    pub press: Point<Pixels>,
    /// The text under the press: where a click puts the caret.
    pub at: BookPos,
    /// Moved past the threshold: a drag, no longer a click.
    pub moving: bool,
    /// Where the text would go; `None` where it cannot.
    pub drop: Option<BookPos>,
}

/// The last press on the text. With typewriter scrolling a click takes its
/// row to the line (`ProseEditor::glide_to_line`), so the text has moved by
/// the time the click's second press comes: that one is for what the first
/// was on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Press {
    /// The text under the first press of the click.
    pub at: BookPos,
    /// Where the caret stood before it; `None` when words were selected or
    /// the text did not have the keyboard.
    pub caret: Option<BookPos>,
}

/// What a drag selects by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granularity {
    Character,
    Word,
    Paragraph,
}

impl Granularity {
    pub fn of_clicks(click_count: usize) -> Granularity {
        match click_count {
            0 | 1 => Granularity::Character,
            2 => Granularity::Word,
            _ => Granularity::Paragraph,
        }
    }
}

/// The unit a drag extends by and the unit it started on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DragUnit {
    pub granularity: Granularity,
    pub chapter: usize,
    pub initial: Range<usize>,
}

impl ProseEditor {
    pub(crate) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tap_drops_selection(window, cx) {
            window.prevent_default();
            return;
        }
        self.stop_gliding();
        let caret = (self.focus.is_focused(window) && self.selection.is_empty())
            .then(|| self.selection.head_pos());
        window.focus(&self.focus, cx);
        if self.touch() {
            // The author may have put the keyboard away with the caret still
            // here: no focus changes then to bring it back.
            window.request_virtual_keyboard();
        }
        if self.composition.is_some() && self.hits_marked_text(event.position) {
            // The input method's own ground (on macOS GPUI has already
            // handed it the event): the composition and the caret stay.
            return;
        }
        // Read where the press landed while the marked text is still in the
        // painted lines, then drop it.
        let hit = self.hit_test(event.position);
        self.drop_composition_on_press(window, cx);
        let Some((chapter, offset)) = hit else {
            return;
        };
        let BookPos { chapter, offset } = match self.input.press {
            Some(press) if event.click_count > 1 && self.style.typewriter.is_some() => press.at,
            _ => {
                let at = BookPos { chapter, offset };
                self.input.press = Some(Press { at, caret });
                at
            }
        };
        self.input.text_drag = None;
        if event.click_count == 1 && !event.modifiers.shift && self.on_selected_text(event.position)
        {
            self.input.text_drag = Some(TextDrag {
                press: event.position,
                at: BookPos { chapter, offset },
                moving: false,
                drop: None,
            });
            return;
        }
        self.click_at(
            chapter,
            offset,
            event.click_count,
            event.modifiers.shift,
            cx,
        );
    }

    /// Whether a window position is on the selected words as painted, and
    /// the selection is one a drag can move (text in one chapter).
    fn on_selected_text(&self, position: Point<Pixels>) -> bool {
        let sel = self.selection;
        if sel.is_empty() || sel.spans_chapters() || self.composition.is_some() {
            return false;
        }
        let range = sel.range();
        let doc = &self.book.chapters[sel.chapter].doc;
        if doc.slice(range.clone()).contains(OBJECT) {
            return false;
        }
        let frame = self.frame.borrow();
        let Some(painted) = frame.lines.iter().find(|p| p.bounds.contains(&position)) else {
            return false;
        };
        if painted.chapter != sel.chapter || painted.comp.is_some() {
            return false;
        }
        let line = doc.line(painted.line);
        let start = doc.line_start(painted.line);
        let (a, b) = (range.start.max(start), range.end.min(start + line.chars));
        if a >= b {
            return false;
        }
        let bytes = line.byte_of_char(a - start)..line.byte_of_char(b - start);
        let local = position - painted.origin;
        painted
            .layout
            .selection_rects(bytes, false, painted.line_height)
            .iter()
            .any(|rect| rect.contains(&local))
    }

    /// Whether the dragged selection may go to `to`: not onto itself, not
    /// into an embed or a rule.
    fn drop_allowed(&self, to: BookPos) -> bool {
        let sel = self.selection;
        let range = sel.range();
        if to.chapter == sel.chapter && range.start <= to.offset && to.offset <= range.end {
            return false;
        }
        let Some(chapter) = self.book.chapters.get(to.chapter) else {
            return false;
        };
        let doc = &chapter.doc;
        if to.offset > doc.max_cursor() {
            return false;
        }
        let line = doc.line(doc.line_of(to.offset));
        line.embed().is_none() && line.block.get(block::RULE).is_none()
    }

    /// The drop caret at `to`, from the lines as painted.
    fn drop_caret_at(&self, to: BookPos) -> Option<Bounds<Pixels>> {
        let doc = &self.book.chapters[to.chapter].doc;
        let (line, inner) = doc.locate(to.offset);
        let frame = self.frame.borrow();
        let painted = frame.get(to.chapter, line)?;
        let byte = doc.line(line).byte_of_char(inner);
        let at = painted
            .layout
            .point_for_byte(byte, Affinity::Downstream, painted.line_height);
        Some(Bounds::new(
            painted.origin + at,
            size(px(2.), painted.line_height),
        ))
    }

    /// Where a text drag would drop the selection now, if it is dragging.
    pub fn text_drop(&self) -> Option<BookPos> {
        self.input
            .text_drag
            .as_ref()
            .filter(|d| d.moving)
            .and_then(|d| d.drop)
    }

    /// Moves (or with `copy`, copies) the selected text to `to`, as a
    /// dropped text drag does; the moved text is selected after. Returns
    /// whether it did (not for a selection across chapters or holding an
    /// embed, or a place [`Self::drop_allowed`] refuses).
    pub fn move_selection_to(
        &mut self,
        to: BookPos,
        copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sel = self.selection;
        if self.composition.is_some()
            || sel.is_empty()
            || sel.spans_chapters()
            || !self.drop_allowed(to)
        {
            return false;
        }
        let from = sel.chapter;
        let range = sel.range();
        let doc = &self.book.chapters[from].doc;
        if doc.slice(range.clone()).contains(OBJECT) {
            return false;
        }
        let fragment = doc.fragment(range.clone());
        self.pending_marks.clear();
        let paste = |doc: &mut crate::text::ProseDoc, at: usize| -> usize {
            let clears: Vec<_> = doc
                .marks_before(at)
                .iter()
                .map(|(key, _)| (key.to_owned(), None))
                .collect();
            let plan = PastePlan::new(doc, at..at, &fragment);
            doc.edit_batch(&plan.edits(&clears), ORIGIN_USER);
            plan.caret()
        };
        if to.chapter == from {
            self.edit(window, cx, |doc, sel| {
                doc.checkpoint();
                let mut at = to.offset;
                if !copy {
                    let before = doc.len_chars();
                    doc.delete(range.clone(), ORIGIN_USER);
                    if at > range.start {
                        at -= before - doc.len_chars();
                    }
                    doc.join_last_step();
                }
                let end = paste(doc, at);
                *sel = Selection::new(from, at, end);
            });
            return true;
        }
        // Into another chapter: the text goes in there first, then leaves
        // here; one step in each, undone together.
        let group = self.next_edit_group();
        self.finish_commit_playback(cx);
        self.own_edit = true;
        let target = &mut self.book.chapters[to.chapter].doc;
        target.checkpoint();
        let end = paste(target, to.offset);
        target.tag_last_step(group);
        target.checkpoint();
        let mut touched = vec![to.chapter];
        if !copy {
            let source = &mut self.book.chapters[from].doc;
            source.checkpoint();
            source.delete(range, ORIGIN_USER);
            source.tag_last_step(group);
            source.checkpoint();
            touched.push(from);
        }
        for &chapter in &touched {
            self.sync_chapter(chapter, cx);
        }
        self.own_edit = false;
        // The source's step is undone first, its group with it.
        self.undo_chapters.extend(touched.iter().copied());
        self.redo_chapters.clear();
        self.selection = Selection::new(to.chapter, to.offset, end);
        self.after_across(&touched, window, cx);
        true
    }

    /// A press on the text at `offset`, outside any marked text: half-typed
    /// input is dropped first, then the press is a click ([`Self::click_at`]).
    pub fn press_at(
        &mut self,
        chapter: usize,
        offset: usize,
        click_count: usize,
        shift: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_composition_on_press(window, cx);
        self.click_at(chapter, offset, click_count, shift, cx);
    }

    /// A pointer press ends half-typed input: the marked text is dropped
    /// here and in the input method, the committed text untouched and no
    /// undo step made (a selection the composition was typed over is still
    /// there). Returns whether there was marked text.
    pub(crate) fn drop_composition_on_press(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.composition.is_none() {
            return false;
        }
        self.log_ime(format_args!("press: marked text dropped"));
        self.cancel_composition();
        if let Some(hooks) = &self.hooks {
            hooks.discard_marked_text(window);
        }
        self.reset_blink(cx);
        cx.notify();
        true
    }

    /// A press at `offset`: places the caret, or selects the word or
    /// paragraph there and remembers it for the drag; shift extends.
    pub fn click_at(
        &mut self,
        chapter: usize,
        offset: usize,
        click_count: usize,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let granularity = Granularity::of_clicks(click_count);
        let sel = if shift {
            // Possibly into another chapter: a selection across chapters.
            let mut sel = self.selection;
            sel.chapter = chapter;
            sel.head = offset;
            sel.goal_x = None;
            self.input.drag = None;
            sel
        } else {
            let unit = self.unit_range(chapter, offset, granularity);
            self.input.drag = (granularity != Granularity::Character).then(|| DragUnit {
                granularity,
                chapter,
                initial: unit.clone(),
            });
            Selection::new(chapter, unit.start, unit.end)
        };
        self.selecting = true;
        self.set_selection_with(sel, false, cx);
    }

    /// The pointer dragged to `offset` in the chapter the drag started in.
    pub fn drag_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.drag_to_in(self.selection.anchor_chapter, offset, cx);
    }

    /// The pointer dragged to `offset` of `chapter` (any chapter of the
    /// book: the selection then spans chapters).
    pub fn drag_to_in(&mut self, chapter: usize, offset: usize, cx: &mut Context<Self>) {
        if chapter >= self.book.chapters.len() {
            return;
        }
        let sel = self.drag_selection(chapter, offset);
        if (sel.anchor_pos(), sel.head_pos())
            != (self.selection.anchor_pos(), self.selection.head_pos())
        {
            self.selection.anchor_chapter = sel.anchor_chapter;
            self.selection.anchor = sel.anchor;
            self.selection.chapter = sel.chapter;
            self.selection.head = sel.head;
            self.emit_selection_changed(cx);
            cx.notify();
        }
    }

    /// The button went up: the drag is over.
    pub fn release(&mut self) {
        self.selecting = false;
        self.input.drag = None;
    }

    /// The word (by ICU, Chinese words from its dictionary) around `offset`:
    /// what a double click selects.
    pub fn word_range_at(&mut self, chapter: usize, offset: usize) -> Range<usize> {
        let doc = &mut self.book.chapters[chapter].doc;
        let (line, inner) = doc.locate(offset);
        let start = doc.line_start(line);
        let line = doc.line(line);
        let word = segment::word_range(&line.text, line.byte_of_char(inner));
        start + line.char_of_byte(word.start)..start + line.char_of_byte(word.end)
    }

    /// The paragraph around `offset`, without its line break: what a triple
    /// click selects.
    pub fn paragraph_range_at(&mut self, chapter: usize, offset: usize) -> Range<usize> {
        let doc = &mut self.book.chapters[chapter].doc;
        let (line, _) = doc.locate(offset);
        let start = doc.line_start(line);
        start..start + doc.line(line).chars
    }

    fn unit_range(&mut self, chapter: usize, offset: usize, unit: Granularity) -> Range<usize> {
        match unit {
            Granularity::Character => offset..offset,
            Granularity::Word => self.word_range_at(chapter, offset),
            Granularity::Paragraph => self.paragraph_range_at(chapter, offset),
        }
    }

    /// The selection a drag to `offset` of `chapter` makes: by characters
    /// from the click, or by the click's unit, keeping the first unit whole.
    fn drag_selection(&mut self, chapter: usize, offset: usize) -> Selection {
        let Some(drag) = self.input.drag.clone() else {
            let mut sel = self.selection;
            sel.chapter = chapter;
            sel.head = offset;
            return sel;
        };
        let under = self.unit_range(chapter, offset, drag.granularity);
        let initial = drag.initial;
        let pos = |chapter, offset| BookPos { chapter, offset };
        if pos(chapter, under.start) < pos(drag.chapter, initial.start) {
            Selection::across(pos(drag.chapter, initial.end), pos(chapter, under.start))
        } else {
            let end = if chapter == drag.chapter {
                under.end.max(initial.end)
            } else {
                under.end
            };
            Selection::across(pos(drag.chapter, initial.start), pos(chapter, end))
        }
    }

    pub(crate) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.input.text_drag.clone() {
            if event.pressed_button != Some(MouseButton::Left) {
                self.end_text_drag(cx);
                return;
            }
            let moved = event.position - drag.press;
            let far =
                f32::from(moved.x).hypot(f32::from(moved.y)) >= f32::from(TEXT_DRAG_THRESHOLD);
            if !drag.moving && !far {
                return;
            }
            let drop = self
                .hit_test(event.position)
                .map(|(chapter, offset)| BookPos { chapter, offset })
                .filter(|&to| self.drop_allowed(to));
            let rect = drop.and_then(|to| self.drop_caret_at(to));
            self.input.text_drag = Some(TextDrag {
                moving: true,
                drop,
                ..drag
            });
            self.cursor_layer
                .update(cx, |layer, cx| layer.set_drop(rect, cx));
        } else if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            if let Some((chapter, offset)) = self.hit_test(event.position) {
                self.drag_to_in(chapter, offset, cx);
            }
        } else {
            return;
        }
        if self.options.fit_content {
            return;
        }
        if self.is_flow() {
            // Dragged past what the page shows: the page scrolls.
            let view = self.flow.borrow().view;
            if let Some(view) = view {
                let dy = if event.position.y < view.top() {
                    f32::from(view.top() - event.position.y)
                } else if event.position.y > view.bottom() {
                    f32::from(view.bottom() - event.position.y)
                } else {
                    0.
                };
                if dy != 0. && self.flow.borrow().scroll_page_for_author(dy) != 0. {
                    cx.notify();
                }
            }
            return;
        }
        // Dragged past the edge: scroll so the selection can grow.
        let viewport = self.list.viewport_bounds();
        let delta = if event.position.y < viewport.top() {
            f64::from(f32::from(event.position.y - viewport.top()))
        } else if event.position.y > viewport.bottom() {
            f64::from(f32::from(event.position.y - viewport.bottom()))
        } else {
            0.
        };
        if delta != 0. {
            self.scroll_by_estimate(delta, cx);
        }
    }

    pub(crate) fn on_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.end_text_drag(cx) {
            if !drag.moving {
                // A click on the selection: the caret goes there.
                self.click_at(drag.at.chapter, drag.at.offset, 1, false, cx);
            } else if let Some(to) = drag.drop {
                self.move_selection_to(to, event.modifiers.alt, window, cx);
            }
        }
        // A click that put the caret elsewhere takes its row to the line, as
        // a key that moves it does. One where the caret already stood leaves
        // the page as the author scrolled it.
        if std::mem::take(&mut self.selecting)
            && self.style.typewriter.is_some()
            && self.selection.is_empty()
            && self
                .input
                .press
                .is_some_and(|press| press.caret != Some(self.selection.head_pos()))
        {
            self.autoscroll = true;
            cx.notify();
        }
        self.release();
    }

    /// The button went up outside the editor: a text drag drops nothing.
    pub(crate) fn on_mouse_up_out(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_text_drag(cx);
        self.release();
    }

    /// Ends a text drag, if there is one, and hides its drop caret.
    fn end_text_drag(&mut self, cx: &mut Context<Self>) -> Option<TextDrag> {
        let drag = self.input.text_drag.take()?;
        self.cursor_layer
            .update(cx, |layer, cx| layer.set_drop(None, cx));
        Some(drag)
    }
}
