//! The input-method handler: GPUI's `EntityInputHandler`, which `insertText:`,
//! `setMarkedText:`, `unmarkText`, `firstRectForCharacterRange` and friends
//! turn into on macOS, and `WM_IME_COMPOSITION` and `WM_CHAR` on Windows
//! (how, and where the editor hooks in: `system_ime.rs`).

use std::ops::Range;

use gpui::{
    Autocapitalize, Bounds, Context, EntityInputHandler, KeyDownEvent, Keystroke, Pixels,
    PlatformInput, Point, TextInputConfiguration, UTF16Selection, Window, px, size,
};
use gpui_ime::TextKey;

use super::actions::{Backspace, Newline};
use super::composition::{Composition, Marked16, Marking, Virtual16};
use super::movement::prev_cluster;
use crate::{
    ProseEditor,
    extension::{InputRule, Typed},
    input::Selection,
    layout::{Affinity, shape_set},
    text::{ORIGIN_USER, units::byte_of_utf16, units::utf16_slice},
};

/// A position in the IME's view of the focused chapter.
pub(crate) enum VirtualPos {
    Doc(usize),
    Marked(usize),
}

impl ProseEditor {
    pub(crate) fn log_ime(&self, call: std::fmt::Arguments) {
        if self.options.ime_log {
            eprintln!(
                "[ime] {call} | comp={:?} sel={:?}",
                self.composition
                    .as_ref()
                    .map(|c| (&c.text, c.at, c.replaced)),
                self.selection.range()
            );
        }
    }

    pub(crate) fn input_chapter(&self) -> usize {
        self.composition
            .as_ref()
            .map_or(self.selection.chapter, |comp| comp.chapter)
    }

    /// The marked text in UTF-16 units of the committed chapter text.
    pub(crate) fn marked16(&mut self) -> Option<Marked16> {
        let comp = self.composition.as_ref()?;
        let doc = &self.book.chapters[comp.chapter].doc;
        let target = comp.target();
        let (at16, end16) = (
            doc.offset_to_utf16(target.start),
            doc.offset_to_utf16(target.end),
        );
        Some(comp.in_utf16(at16, end16))
    }

    fn virtual_len16(&mut self) -> usize {
        let marked = self.marked16();
        let chapter = self.input_chapter();
        let len = self.book.chapters[chapter].doc.len_utf16();
        marked.map_or(len, |m| m.virtual_len(len))
    }

    fn doc_to_virtual16(&mut self, offset: usize) -> usize {
        let marked = self.marked16();
        let chapter = self.input_chapter();
        let offset16 = self.book.chapters[chapter].doc.offset_to_utf16(offset);
        marked.map_or(offset16, |m| m.to_virtual(offset16))
    }

    fn virtual16_to_doc(&mut self, v: usize) -> VirtualPos {
        let chapter = self.input_chapter();
        let doc_pos = |editor: &mut Self, c16: usize| {
            VirtualPos::Doc(editor.book.chapters[chapter].doc.offset_from_utf16(c16))
        };
        match self.marked16() {
            None => doc_pos(self, v),
            Some(m) => match m.from_virtual(v) {
                Virtual16::Committed(c16) => doc_pos(self, c16),
                Virtual16::Marked(k) => VirtualPos::Marked(k),
            },
        }
    }

    /// A virtual UTF-16 range as committed offsets; positions inside the
    /// marked text map to its edges.
    fn virtual_range_to_doc(&mut self, range: Range<usize>) -> Range<usize> {
        let chapter = self.input_chapter();
        match self.marked16() {
            None => {
                let doc = &mut self.book.chapters[chapter].doc;
                let (a, b) = (
                    doc.offset_from_utf16(range.start),
                    doc.offset_from_utf16(range.end),
                );
                a.min(b)..a.max(b)
            }
            Some(m) => {
                let committed = m.range_to_committed(range);
                let doc = &mut self.book.chapters[chapter].doc;
                doc.offset_from_utf16(committed.start)..doc.offset_from_utf16(committed.end)
            }
        }
    }

    /// All marked text gone (deleted by the author, or cleared by the input
    /// method): back to the committed text, untouched, with the caret where
    /// the composition started.
    fn drop_marked_text(&mut self) {
        let Some(at) = self.composition.as_ref().map(|comp| comp.at) else {
            return;
        };
        let chapter = self.input_chapter();
        self.cancel_composition();
        self.selection = Selection::caret(chapter, at);
    }

    /// Input that arrives while the window does not have the keyboard is
    /// late (on Windows: an input method committing its composition as focus
    /// moves to another window, before GPUI has told the editor it lost
    /// focus): it is dropped, and so is the marked text, here and in the
    /// input method ([`gpui_ime::BLUR_RULE`]: never commit half-typed
    /// pinyin). Returns whether the input was late.
    fn input_is_late(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.window_has_keyboard(window) {
            return false;
        }
        self.log_ime(format_args!("late: the window has no keyboard, dropped"));
        if self.composition.is_some() {
            self.cancel_composition();
            if let Some(hooks) = &self.hooks {
                hooks.discard_marked_text(window);
            }
            cx.notify();
        }
        true
    }

    /// An input method ending its composition because a pointer button
    /// went down (macOS: GPUI hands it the press before the editor's
    /// mouse-down, `system_ime.rs`): what it commits is dropped with the
    /// marked text, as a press the editor handles itself drops it
    /// (`mouse.rs`). Returns whether this input was that.
    fn commit_is_a_press(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.composition.is_none() {
            return false;
        }
        self.ensure_system_ime(window);
        if !self
            .hooks
            .as_ref()
            .is_some_and(|hooks| hooks.pointer_press_in_flight())
        {
            return false;
        }
        self.log_ime(format_args!("press: the input method's commit dropped"));
        self.drop_composition_on_press(window, cx);
        true
    }

    /// The system's keyboard sent a key as text ([`gpui_ime::keys`]: iOS):
    /// it goes through the window's key bindings like a pressed one, so
    /// everything that answers Enter or Backspace around the editor does
    /// too. Returns whether the edit was a key.
    fn edit_is_a_key(
        &mut self,
        range16: Option<&Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !gpui_ime::keys::arrive_as_text() || self.composition.is_some() {
            return false;
        }
        let range = range16.map(|range| self.virtual_range_to_doc(range.clone()));
        let sel = self.selection;
        let doc = &mut self.book.chapters[sel.chapter].doc;
        let selected = if sel.spans_chapters() {
            // The input method sees the selection's part in this chapter.
            if sel.anchor_chapter < sel.chapter {
                0..sel.head
            } else {
                sel.head..doc.max_cursor()
            }
        } else {
            sel.range()
        };
        let previous = prev_cluster(doc, selected.end);
        let Some(key) = gpui_ime::keys::key_behind(range.as_ref(), text, &selected, previous)
        else {
            return false;
        };
        self.log_ime(format_args!("key: {}", key.name()));
        let editor = cx.entity();
        window.defer(cx, move |window, cx| {
            let pressed = PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke {
                    key: key.name().into(),
                    ..Keystroke::default()
                },
                is_held: false,
                prefer_character_input: false,
            });
            if window.dispatch_event(pressed, cx).propagate {
                // A host without the default bindings.
                editor.update(cx, |editor, cx| match key {
                    TextKey::Enter => editor.on_newline(&Newline, window, cx),
                    TextKey::Backspace => editor.on_backspace(&Backspace, window, cx),
                });
            }
        });
        true
    }

    /// Writes confirmed text in one commit (one undo step), ending any
    /// composition.
    pub(crate) fn commit_text(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.write_confirmed(range, text, window, cx);
        self.run_input_rule(text, window, cx);
    }

    /// Writes the composition's confirmed text in one undo step, and no more.
    fn write_confirmed(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_composition();
        let overrides = std::mem::take(&mut self.pending_marks);
        self.edit(window, cx, |doc, sel| {
            let max = doc.len_chars();
            let range = range.start.min(max)..range.end.min(max);
            doc.checkpoint();
            let inserted = doc.replace_styled(range, text, &overrides, ORIGIN_USER);
            *sel = Selection::caret(sel.chapter, inserted.end);
        });
        self.keep_chosen_marks(overrides);
    }

    /// The input method goes on at `range16`, away from the marked text
    /// ([`Marked16::is_apart`]): the marked text is accepted where it stands.
    /// One composition over both would write over everything between them.
    /// No input rule runs, so `range16` still names the same text after it.
    fn accept_marked_apart_from(
        &mut self,
        range16: Option<&Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(range16), Some(marked)) = (range16, self.marked16()) else {
            return;
        };
        if marked.is_apart(range16)
            && let Some(comp) = self.composition.clone()
        {
            self.log_ime(format_args!("another place: the marked text is accepted"));
            self.write_confirmed(comp.target(), &comp.text, window, cx);
        }
    }

    /// The styles chosen for the text just written that do not go on by
    /// themselves ([`crate::schema::grows_at_end`]: a highlight, code) stay
    /// chosen for what is typed next, as bold does, until they are turned
    /// off, the caret moves or a new paragraph begins.
    pub(crate) fn keep_chosen_marks(&mut self, chosen: Vec<crate::text::MarkOverride>) {
        for (key, value) in chosen {
            if value.is_some()
                && !crate::schema::grows_at_end(&key)
                && !self.pending_marks.iter().any(|(k, _)| *k == key)
            {
                self.pending_marks.push((key, value));
            }
        }
    }

    /// Runs the extension's input rule on text the author just typed; what it
    /// returns is applied as its own undo step.
    pub(crate) fn run_input_rule(
        &mut self,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard_typed();
        if !typed.is_empty() {
            cx.emit(crate::AuthorTyped {
                chapter: self.selection.chapter,
            });
        }
        if typed.is_empty() || typed.contains('\n') || !self.selection.is_empty() {
            return;
        }
        // What is written in a code block is the code: `# ` is a comment
        // there, `> ` output.
        let doc = &self.book.chapters[self.selection.chapter].doc;
        let (line, _) = doc.locate(self.selection.head);
        if doc
            .line(line)
            .block
            .get(crate::schema::block::CODE_BLOCK)
            .is_some()
        {
            return;
        }
        // The editor's own: Markdown list markers, where the host allows lists.
        if self.list_shortcut(typed, window, cx) {
            return;
        }
        let Some(extension) = self.extension.clone() else {
            return;
        };
        let chapter = self.selection.chapter;
        let caret = self.selection.head;
        let doc = &self.book.chapters[chapter].doc;
        let (line_ix, inner) = doc.locate(caret);
        let line = doc.line(line_ix);
        let before = line.text[..line.byte_of_char(inner)].to_string();
        let start = doc.line_start(line_ix);
        let kind = line.kind;
        let Some(rule) = extension.input_rule(&Typed {
            before: &before,
            typed,
            kind,
        }) else {
            return;
        };
        let mut clear = None;
        self.edit(window, cx, |doc, sel| {
            doc.checkpoint();
            match rule {
                InputRule::Mark {
                    open,
                    inner,
                    close,
                    key,
                    value,
                } => {
                    if open.end > inner.start
                        || inner.end > close.start
                        || close.end > inner_len(&before)
                    {
                        return;
                    }
                    doc.delete(start + close.start..start + close.end, ORIGIN_USER);
                    doc.delete(start + open.start..start + open.end, ORIGIN_USER);
                    let shift = open.len();
                    let marked = start + inner.start - shift..start + inner.end - shift;
                    doc.mark(marked.clone(), &key, value, ORIGIN_USER);
                    if open.is_empty() && close.is_empty() {
                        // In-place auto-link (e.g. URL followed by space): keep caret where typed.
                        *sel = Selection::caret(sel.chapter, caret);
                    } else {
                        *sel = Selection::caret(sel.chapter, marked.end);
                        clear = Some(key);
                    }
                }
                InputRule::Block { prefix, key, value } => {
                    if prefix.end > inner_len(&before) {
                        return;
                    }
                    doc.delete(start + prefix.start..start + prefix.end, ORIGIN_USER);
                    if key == crate::schema::block::RULE {
                        for k in [
                            crate::schema::block::HEADING,
                            crate::schema::block::QUOTE,
                            crate::schema::block::LIST,
                            crate::schema::block::LIST_LEVEL,
                            crate::schema::block::CHECKED,
                            crate::schema::block::TODO,
                            crate::schema::block::CODE_BLOCK,
                            crate::schema::block::CALLOUT,
                        ] {
                            doc.set_block_attr(line_ix, k, None, ORIGIN_USER);
                        }
                        // The rule is a paragraph of its own; what was after
                        // the caret goes on under it. A split takes the
                        // paragraph's newline, its attributes with it, down:
                        // the rule is set after.
                        let next_caret = doc.split(start, ORIGIN_USER);
                        doc.set_block_attr(line_ix, key, Some(value), ORIGIN_USER);
                        *sel = Selection::caret(sel.chapter, next_caret);
                    } else {
                        doc.set_block_attr(line_ix, key, Some(value), ORIGIN_USER);
                        *sel = Selection::caret(sel.chapter, caret - prefix.len());
                    }
                }
            }
        });
        if let Some(key) = clear {
            self.pending_marks.retain(|(k, _)| *k != key);
            self.pending_marks.push((key, None));
        }
    }

    /// The line and display byte of a virtual UTF-16 position.
    fn display_position(&mut self, v: usize) -> (usize, usize) {
        let chapter = self.input_chapter();
        let pos = self.virtual16_to_doc(v);
        let comp = self.composition.clone();
        let doc = &mut self.book.chapters[chapter].doc;
        match (pos, comp) {
            (VirtualPos::Marked(k), Some(comp)) => {
                let (line, inner) = doc.locate(comp.at);
                let base = doc.line(line).byte_of_char(inner);
                (line, base + byte_of_utf16(&comp.text, k))
            }
            (VirtualPos::Doc(offset), comp) => {
                let (line, inner) = doc.locate(offset);
                let mut byte = doc.line(line).byte_of_char(inner);
                if let Some(comp) = comp {
                    let (comp_line, comp_inner) = doc.locate(comp.at);
                    if comp_line == line && inner >= comp_inner + comp.replaced && offset > comp.at
                    {
                        let replaced_bytes =
                            doc.line(line).byte_of_char(comp_inner + comp.replaced)
                                - doc.line(line).byte_of_char(comp_inner);
                        byte = byte - replaced_bytes + comp.text.len();
                    }
                }
                (line, byte)
            }
            (VirtualPos::Marked(_), None) => (0, 0),
        }
    }

    fn bounds_for_range_inner(
        &mut self,
        range16: Range<usize>,
        window: &mut Window,
    ) -> Option<Bounds<Pixels>> {
        let chapter = self.input_chapter();
        let (line_ix, byte) = self.display_position(range16.start);
        let (end_line, end_byte) = self.display_position(range16.end);
        let painted = self.frame.borrow().get(chapter, line_ix).cloned()?;
        // The paragraph may have changed since it was painted (this query often
        // comes right after a keystroke): shape the current display text at the
        // painted width so the candidate window lands on the new position.
        let display = self.display(chapter, line_ix);
        let layout = if display.text == painted.text {
            painted.layout.clone()
        } else {
            let font_size = px(self.para_metrics(chapter, line_ix).font_size);
            std::rc::Rc::new(shape_set(
                &display.text,
                font_size,
                &display.runs,
                painted.layout.wrap_width,
                *painted.layout.setting(),
                window,
            ))
        };
        let start = layout.point_for_byte(byte, Affinity::Downstream, painted.line_height);
        let end_x = if end_line == line_ix {
            let end = layout.point_for_byte(end_byte, Affinity::Upstream, painted.line_height);
            if end.y == start.y { end.x } else { start.x }
        } else {
            start.x
        };
        Some(Bounds::new(
            painted.origin + start,
            size((end_x - start.x).max(px(1.)), painted.line_height),
        ))
    }
}

impl EntityInputHandler for ProseEditor {
    /// Prose starts its sentences with a capital on a phone's keyboard. Words
    /// stay as they are typed: a correction would change a made-up name.
    fn text_input_configuration(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration {
            autocapitalize: Autocapitalize::Sentences,
            ..Default::default()
        }
    }

    fn text_for_range(
        &mut self,
        range16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let len = self.virtual_len16();
        let range16 = range16.start.min(len)..range16.end.min(len);
        actual_range.replace(range16.clone());
        let chapter = self.input_chapter();
        let Some(m) = self.marked16() else {
            let doc = &mut self.book.chapters[chapter].doc;
            let range = doc.offset_from_utf16(range16.start)..doc.offset_from_utf16(range16.end);
            return Some(doc.slice(range));
        };
        let comp_text = self.composition.as_ref().map(|comp| comp.text.clone())?;
        let doc = &mut self.book.chapters[chapter].doc;
        let mut out = String::new();
        if range16.start < m.at {
            let end = range16.end.min(m.at);
            let range = doc.offset_from_utf16(range16.start)..doc.offset_from_utf16(end);
            out.push_str(&doc.slice(range));
        }
        let (ms, me) = (
            range16.start.clamp(m.at, m.at + m.len) - m.at,
            range16.end.clamp(m.at, m.at + m.len) - m.at,
        );
        if ms < me {
            out.push_str(utf16_slice(&comp_text, ms, me));
        }
        if range16.end > m.at + m.len {
            let start = range16.start.max(m.at + m.len) - m.len + m.replaced;
            let end = range16.end - m.len + m.replaced;
            let range = doc.offset_from_utf16(start)..doc.offset_from_utf16(end);
            out.push_str(&doc.slice(range));
        }
        Some(out)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if let Some(m) = self.marked16() {
            let comp = self.composition.as_ref()?;
            return Some(UTF16Selection {
                range: comp.selected_utf16(m.at),
                reversed: false,
            });
        }
        let sel = self.selection;
        let doc = &mut self.book.chapters[sel.chapter].doc;
        // Across chapters: the selection's part in the caret's chapter.
        let range = match sel.anchor_chapter.cmp(&sel.chapter) {
            std::cmp::Ordering::Equal => sel.range(),
            std::cmp::Ordering::Less => 0..sel.head,
            std::cmp::Ordering::Greater => sel.head..doc.max_cursor(),
        };
        Some(UTF16Selection {
            range: doc.offset_to_utf16(range.start)..doc.offset_to_utf16(range.end),
            reversed: sel.reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let comp = self.composition.as_ref()?;
        // `&self` here: compute the anchor's UTF-16 offset by scanning.
        let doc = &self.book.chapters[comp.chapter].doc;
        let mut at16 = 0;
        let mut remaining = comp.at;
        for line in doc.lines() {
            if remaining <= line.chars {
                at16 += line
                    .text
                    .chars()
                    .take(remaining)
                    .map(char::len_utf16)
                    .sum::<usize>();
                break;
            }
            at16 += line.utf16 + 1;
            remaining -= line.chars + 1;
        }
        Some(at16..at16 + comp.text.encode_utf16().count())
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.log_ime(format_args!("unmark_text"));
        self.finish_commit_playback(cx);
        if self.input_is_late(window, cx) || self.commit_is_a_press(window, cx) {
            return;
        }
        self.keyboard_types();
        // The input method accepts the marked text as it stands.
        if let Some(comp) = self.composition.clone() {
            self.commit_text(comp.at..comp.at + comp.replaced, &comp.text, window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.log_ime(format_args!("replace_text_in_range({range16:?}, {text:?})"));
        self.finish_commit_playback(cx);
        if self.input_is_late(window, cx) || self.commit_is_a_press(window, cx) {
            return;
        }
        if range16.is_none() && text.is_empty() {
            // Nothing to write. GPUI's Windows backend sends this when the
            // input method clears its composition (`WM_IME_COMPOSITION`
            // with no flags: the Japanese IME on Esc, the answer to a
            // `CPS_CANCEL`). Like deleting all marked text it cancels, the
            // text untouched; without marked text it does nothing (it never
            // deletes the selection, here or across chapters).
            if self.composition.is_some() {
                self.drop_marked_text();
                self.reset_blink(cx);
                cx.notify();
                self.present_now(window);
            }
            return;
        }
        self.accept_marked_apart_from(range16.as_ref(), window, cx);
        if self.edit_is_a_key(range16.as_ref(), text, window, cx) {
            return;
        }
        self.keyboard_types();
        // Typing with an embed selected or on a horizontal rule types after it.
        let mut range16 = range16;
        self.leave_embed_for_text(&mut range16, window, cx);
        self.leave_rule_for_text(window, cx);
        if self.composition.is_none() && self.selection.spans_chapters() {
            // Typing over a selection across chapters replaces all of it
            // (the input method only sees the caret's chapter, so a range it
            // names is the selection's part there).
            let overrides = std::mem::take(&mut self.pending_marks);
            self.replace_across(text, &overrides, window, cx);
            self.keep_chosen_marks(overrides);
            self.run_input_rule(text, window, cx);
            return;
        }
        let explicit = range16.is_some();
        let range = match (&self.composition, range16) {
            (Some(comp), None) => comp.at..comp.at + comp.replaced,
            (Some(comp), Some(range16)) => {
                let (at, end) = (comp.at, comp.at + comp.replaced);
                let mapped = self.virtual_range_to_doc(range16);
                mapped.start.min(at)..mapped.end.max(end)
            }
            (None, Some(range16)) => self.virtual_range_to_doc(range16),
            (None, None) => self.selection.range(),
        };
        if self.composition.is_none() && !explicit && text.is_empty() && range.is_empty() {
            return;
        }
        if self.composition.is_some() {
            self.commit_text(range, text, window, cx);
        } else {
            // Plain typing: merges with neighbouring keystrokes into one undo step.
            let overrides = std::mem::take(&mut self.pending_marks);
            self.edit(window, cx, |doc, sel| {
                let inserted = doc.replace_styled(range.clone(), text, &overrides, ORIGIN_USER);
                *sel = Selection::caret(sel.chapter, inserted.end);
            });
            self.keep_chosen_marks(overrides);
            self.run_input_rule(text, window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.log_ime(format_args!(
            "replace_and_mark_text_in_range({range16:?}, {new_text:?}, {new_selected_range16:?})"
        ));
        self.finish_commit_playback(cx);
        if self.input_is_late(window, cx) {
            return;
        }
        self.keyboard_types();
        self.accept_marked_apart_from(range16.as_ref(), window, cx);
        let mut range16 = range16;
        if self.composition.is_none() {
            // Composing with an embed selected or on a horizontal rule composes after it.
            self.leave_embed_for_text(&mut range16, window, cx);
            self.leave_rule_for_text(window, cx);
            // Losing focus from here on must also clear the system's marked
            // text (input/system_ime.rs).
            self.ensure_system_ime(window);
            // A selection across chapters is removed up front, chapter by
            // chapter; composing starts at the caret it leaves.
            let across = self.replace_across("", &[], window, cx);
            let mut base = match range16 {
                Some(range16) if !across => self.virtual_range_to_doc(range16),
                _ => self.selection.range(),
            };
            let chapter = self.selection.chapter;
            let doc = &mut self.book.chapters[chapter].doc;
            let (first, _) = doc.locate(base.start);
            let (last, _) = doc.locate(base.end);
            if first != last {
                // A selection across paragraphs is removed up front; the marked
                // text is then shown inside one paragraph.
                let range = base.clone();
                self.edit(window, cx, |doc, sel| {
                    doc.checkpoint();
                    let caret = doc.delete(range.clone(), ORIGIN_USER);
                    *sel = Selection::caret(sel.chapter, caret);
                });
                let at = self.selection.range().start;
                base = at..at;
            }
            self.composition = Some(Composition::begin(chapter, base));
        } else if let Some(range16) = range16 {
            // The input method re-targets the marked range (rare).
            let mapped = self.virtual_range_to_doc(range16);
            if let Some(comp) = self.composition.as_mut() {
                comp.retarget(mapped);
            }
        }
        let marking = self
            .composition
            .as_mut()
            .map(|comp| comp.mark(new_text, new_selected_range16));
        if marking == Some(Marking::Cancelled) {
            self.drop_marked_text();
        }
        self.keyboard_typed();
        self.autoscroll = true;
        self.scroll_to_caret_before_drawing(window);
        self.reset_blink(cx);
        cx.notify();
        self.present_now(window);
    }

    fn bounds_for_range(
        &mut self,
        range16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let result = self.bounds_for_range_inner(range16.clone(), window);
        self.log_ime(format_args!("bounds_for_range({range16:?}) -> {result:?}"));
        result
    }

    fn selection_bounds_for_range(
        &mut self,
        range16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let chapter = self.input_chapter();
        let (first, start) = self.display_position(range16.start);
        let (last, end) = self.display_position(range16.end);
        let frame = self.frame.borrow();
        let mut rects = Vec::new();
        // One rectangle a row, of the paragraphs on screen (UIKit asks for
        // what it draws; the rest is not laid out).
        for line in first..=last {
            let Some(painted) = frame.get(chapter, line) else {
                continue;
            };
            let from = if line == first { start } else { 0 };
            let to = if line == last {
                end
            } else {
                painted.text.len()
            };
            rects.extend(
                painted
                    .layout
                    .selection_rects(from..to, line < last, painted.line_height)
                    .into_iter()
                    .map(|rect| Bounds::new(painted.origin + rect.origin, rect.size)),
            );
        }
        rects
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (chapter, offset) = self.hit_test(point)?;
        (chapter == self.input_chapter()).then(|| self.doc_to_virtual16(offset))
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.virtual_len16())
    }

    fn set_selected_text_range(
        &mut self,
        range16: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composition.is_some() {
            return;
        }
        self.keyboard_types();
        let range = self.virtual_range_to_doc(range16);
        self.selection = Selection::new(self.selection.chapter, range.start, range.end);
        self.clamp_selection();
        self.keyboard_typed();
        cx.notify();
    }
}

fn inner_len(s: &str) -> usize {
    s.chars().count()
}
