//! Native text input: the soft keyboard's edits, applied to the focused GPUI field.
//!
//! `GpuiActivity` keeps a mirror of the focused field, the text around its
//! selection, which the keyboard reads and edits. Each edit the keyboard makes is
//! posted here with the session of the field it was made in and its sequence
//! number. The main loop applies the edits in order to the window's input
//! handler, which owns the text, and then pushes the field's state back so the
//! mirror follows the field.
//!
//! The mirror takes a pushed state for its session only when the state answers
//! every edit it has sent, so an older push cannot undo an edit still in flight.

use super::{jni, keymap, mailbox::Mailbox, window::AndroidWindowState};
use gpui::{
    Autocapitalize, FocusId, PlatformInputHandler, TextInputAction, TextInputConfiguration,
};
use std::{cell::Cell, ops::Range};

/// The UTF-16 units of text on each side of the selection that the mirror holds.
const MIRROR_RADIUS: usize = 256;

/// The edit kinds that `GpuiActivity` sends. The Java side has the same values.
const KIND_COMMIT: i32 = 0;
const KIND_COMPOSE: i32 = 1;
const KIND_FINISH_COMPOSING: i32 = 2;
const KIND_SET_COMPOSING_REGION: i32 = 3;
const KIND_SET_SELECTION: i32 = 4;
const KIND_DELETE_SURROUNDING: i32 = 5;
const KIND_DELETE_SURROUNDING_CODE_POINTS: i32 = 6;
const KIND_BACKSPACE: i32 = 7;
const KIND_ENTER: i32 = 8;
const KIND_REPLACE: i32 = 9;

/// The `EditorInfo` flags and actions, with the values of the Android SDK.
const TYPE_CLASS_TEXT: i32 = 0x0000_0001;
const TYPE_TEXT_FLAG_CAP_CHARACTERS: i32 = 0x0000_1000;
const TYPE_TEXT_FLAG_CAP_WORDS: i32 = 0x0000_2000;
const TYPE_TEXT_FLAG_CAP_SENTENCES: i32 = 0x0000_4000;
const TYPE_TEXT_FLAG_AUTO_CORRECT: i32 = 0x0000_8000;
const TYPE_TEXT_FLAG_MULTI_LINE: i32 = 0x0002_0000;
const TYPE_TEXT_FLAG_NO_SUGGESTIONS: i32 = 0x0008_0000;
const IME_ACTION_UNSPECIFIED: i32 = 0x0000_0000;
const IME_ACTION_NONE: i32 = 0x0000_0001;
const IME_ACTION_GO: i32 = 0x0000_0002;
const IME_ACTION_SEARCH: i32 = 0x0000_0003;
const IME_ACTION_SEND: i32 = 0x0000_0004;
const IME_ACTION_NEXT: i32 = 0x0000_0005;
const IME_ACTION_DONE: i32 = 0x0000_0006;
const IME_ACTION_PREVIOUS: i32 = 0x0000_0007;
const IME_FLAG_NO_EXTRACT_UI: i32 = 0x1000_0000;
const IME_FLAG_NO_ENTER_ACTION: i32 = 0x4000_0000;

/// A keyboard edit, as the Java side sends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    /// Commits the text over the composing text, or over the selection.
    Commit {
        text: String,
        new_cursor: i32,
    },
    /// Replaces the composing text, or the selection, with composing text.
    Compose {
        text: String,
        new_cursor: i32,
    },
    FinishComposing,
    /// Makes the range the composing text.
    SetComposingRegion(Range<usize>),
    SetSelection(Range<usize>),
    /// Deletes around the selection, excluding it.
    DeleteSurrounding {
        before: usize,
        after: usize,
        unit: Unit,
    },
    /// Deletes the selection, or the character before the caret.
    Backspace,
    /// The keyboard's action key, or its Enter key. GPUI gets an Enter press.
    Enter,
    /// Replaces a range, as a spelling correction does.
    Replace {
        range: Range<usize>,
        text: String,
    },
}

/// What a deletion counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Utf16,
    CodePoints,
}

impl Edit {
    /// Reads an edit from the values that `GpuiActivity.nativeInputEdit` receives.
    /// Negative offsets count as zero. Returns `None` for an unknown kind.
    pub(super) fn decode(kind: i32, text: Option<String>, start: i32, end: i32) -> Option<Self> {
        let offset = |value: i32| usize::try_from(value).unwrap_or(0);
        let text = text.unwrap_or_default();
        Some(match kind {
            KIND_COMMIT => Self::Commit {
                text,
                new_cursor: start,
            },
            KIND_COMPOSE => Self::Compose {
                text,
                new_cursor: start,
            },
            KIND_FINISH_COMPOSING => Self::FinishComposing,
            KIND_SET_COMPOSING_REGION => {
                Self::SetComposingRegion(ordered(offset(start), offset(end)))
            }
            KIND_SET_SELECTION => Self::SetSelection(ordered(offset(start), offset(end))),
            KIND_DELETE_SURROUNDING => Self::DeleteSurrounding {
                before: offset(start),
                after: offset(end),
                unit: Unit::Utf16,
            },
            KIND_DELETE_SURROUNDING_CODE_POINTS => Self::DeleteSurrounding {
                before: offset(start),
                after: offset(end),
                unit: Unit::CodePoints,
            },
            KIND_BACKSPACE => Self::Backspace,
            KIND_ENTER => Self::Enter,
            KIND_REPLACE => Self::Replace {
                range: ordered(offset(start), offset(end)),
                text,
            },
            _ => return None,
        })
    }
}

/// The range from `a` to `b`, whichever is first.
fn ordered(a: usize, b: usize) -> Range<usize> {
    a.min(b)..a.max(b)
}

/// What the Java side posts to the main loop.
pub(super) enum Message {
    /// An edit made in `session`, the sequence number of the edit.
    Edit { session: u64, seq: u64, edit: Edit },
    /// The window's field changed on the main thread. The main loop pushes the state.
    Refresh,
}

/// The messages from the Java UI thread and the main thread, waiting for the main loop.
pub(super) static INBOX: Mailbox<Message> = Mailbox::new();

/// The text input state that the window keeps for the soft keyboard.
#[derive(Default)]
pub(super) struct TextInputState {
    /// The session of the focused field. An edit made in another session is dropped.
    session: Cell<u64>,
    /// The focus of the field whose input handler the window last saw.
    field: Cell<Option<FocusId>>,
    /// The sequence number of the last edit that the main loop has taken.
    applied_seq: Cell<u64>,
    /// Whether the state must be pushed once the input handler is available.
    push_pending: Cell<bool>,
    /// How the keyboard is configured for the focused field.
    editor: Cell<EditorInfo>,
}

impl TextInputState {
    pub(super) fn session(&self) -> u64 {
        self.session.get()
    }

    /// Records the focus of the input handler that GPUI registered for the frame.
    /// A new field starts a new session. Called during the draw, so it only
    /// records the change and asks the main loop to push.
    pub(super) fn observe_focus(&self, focus: Option<FocusId>) {
        if self.session.get() != 0 && self.field.get() == focus {
            return;
        }
        self.field.set(focus);
        self.start_session();
        self.push_pending.set(true);
        INBOX.post(Message::Refresh);
    }

    /// The focused field lost its input. Its edits are dropped from now on.
    pub(super) fn lose_focus(&self) {
        self.field.set(None);
        self.start_session();
        self.push_pending.set(false);
    }

    /// Asks the main loop to push the state. GPUI's callbacks run inside its
    /// update, where the input handler cannot be queried, so the push waits.
    pub(super) fn request_push(&self) {
        self.push_pending.set(true);
        INBOX.post(Message::Refresh);
    }

    /// Stores how the keyboard is configured. A change is pushed, which restarts the keyboard.
    pub(super) fn set_configuration(&self, configuration: &TextInputConfiguration) {
        let editor = EditorInfo::for_configuration(configuration);
        if self.editor.replace(editor) != editor {
            self.request_push();
        }
    }

    fn start_session(&self) {
        self.session.set(self.session.get().wrapping_add(1));
    }
}

/// Takes the keyboard's messages and applies them to the window, then pushes the
/// field's state if it changed. Called on the main loop after the input events.
///
/// Without a window the messages stay queued, and the next drain with a window
/// applies them. They are not taken and dropped: every edit must be answered
/// with its sequence number, because the mirror ignores a pushed state until the
/// state answers all of its edits.
pub(super) fn drain(window: Option<&AndroidWindowState>) {
    let Some(window) = window else {
        return;
    };
    for message in INBOX.take_all() {
        handle(window, message);
    }
    push_if_pending(window);
}

fn handle(window: &AndroidWindowState, message: Message) {
    match message {
        Message::Refresh => {}
        Message::Edit { session, seq, edit } => {
            // Every edit is answered, even one that is dropped, so the mirror
            // can accept the next push.
            window.text_input.applied_seq.set(seq);
            window.text_input.push_pending.set(true);
            if session != window.text_input.session() {
                log::debug!("dropped a keyboard edit made in another field");
                return;
            }
            if edit == Edit::Enter {
                window.press_key(keymap::AKEYCODE_ENTER);
            } else if window
                .with_input_handler(|handler| apply(handler, &edit))
                .is_none()
            {
                log::debug!("dropped a keyboard edit: no input handler");
            }
        }
    }
}

/// Pushes the field's state to the mirror when it changed and a handler exists.
fn push_if_pending(window: &AndroidWindowState) {
    let state = &window.text_input;
    if !state.push_pending.get() {
        return;
    }
    let Some(mirror) = window.with_input_handler(|handler| read_mirror(handler)) else {
        // No handler yet: the state is pushed once one is registered.
        return;
    };
    state.push_pending.set(false);
    let Some(mirror) = mirror else {
        return;
    };
    let ints = mirror.ints(state.editor.get());
    jni::update_text_input(
        state.session(),
        state.applied_seq.get(),
        &mirror.text,
        &ints,
    );
}

/// The field's text around its selection, in document offsets, as the mirror holds it.
#[derive(Debug, PartialEq, Eq)]
struct Mirror {
    /// The document offset of the text's first unit.
    base: usize,
    text: String,
    /// Mirror offsets.
    selection: Range<usize>,
    /// Mirror offsets, when text composes.
    composing: Option<Range<usize>>,
}

impl Mirror {
    /// The values `GpuiActivity.applyState` reads: base, selection start and end,
    /// composing start and end (-1 for none), then the keyboard's input type and options.
    fn ints(&self, editor: EditorInfo) -> [i32; 7] {
        let (composing_start, composing_end) = match &self.composing {
            Some(range) => (to_i32(range.start), to_i32(range.end)),
            None => (-1, -1),
        };
        [
            to_i32(self.base),
            to_i32(self.selection.start),
            to_i32(self.selection.end),
            composing_start,
            composing_end,
            editor.input_type,
            editor.ime_options,
        ]
    }
}

fn to_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// Reads the mirror of the field. `None` when the field cannot be read.
fn read_mirror<F: Field>(field: &mut F) -> Option<Mirror> {
    let selection = field.selection()?;
    let composing = field.composing();
    let window = mirror_window(selection.clone(), composing.clone(), field.document());
    let (actual, text) = field.text(window)?;
    let length = actual.len();
    Some(Mirror {
        base: actual.start,
        text,
        selection: relative_range(selection, actual.start, length),
        composing: composing.map(|range| relative_range(range, actual.start, length)),
    })
}

/// The document range the mirror holds: the selection and the composing text,
/// widened by `MIRROR_RADIUS` on each side and kept inside the document.
pub(super) fn mirror_window(
    selection: Range<usize>,
    composing: Option<Range<usize>>,
    document: Range<usize>,
) -> Range<usize> {
    let (mut start, mut end) = (selection.start, selection.end);
    if let Some(composing) = composing {
        start = start.min(composing.start);
        end = end.max(composing.end);
    }
    let start = start.saturating_sub(MIRROR_RADIUS).max(document.start);
    let end = end.saturating_add(MIRROR_RADIUS).min(document.end);
    start.min(end)..end
}

/// `range` in offsets from `base`, clamped to a text of `length` units.
fn relative_range(range: Range<usize>, base: usize, length: usize) -> Range<usize> {
    let start = range.start.saturating_sub(base).min(length);
    let end = range.end.saturating_sub(base).min(length).max(start);
    start..end
}

/// The offset that the caret takes after `inserted` units were committed with the
/// keyboard's `new_cursor`. A value above zero is relative to the end of the
/// text minus one, and a value of zero or less is relative to the start.
pub(super) fn caret_after_insert(inserted: usize, new_cursor: i32) -> usize {
    match usize::try_from(new_cursor) {
        Ok(cursor) if cursor > 0 => inserted.saturating_add(cursor - 1).min(inserted),
        _ => 0,
    }
}

/// The parts of a field that the keyboard's edits use. `PlatformInputHandler`
/// implements it, and the tests use a fake.
pub(super) trait Field {
    /// Whether the field takes the keyboard's edits now.
    fn accepts_edits(&mut self) -> bool;
    fn selection(&mut self) -> Option<Range<usize>>;
    fn composing(&mut self) -> Option<Range<usize>>;
    /// The range of the document that edits may touch, in UTF-16 units.
    fn document(&mut self) -> Range<usize>;
    /// The text of `range`, with the range it actually covers. `None` when the
    /// text is not available as whole characters.
    fn text(&mut self, range: Range<usize>) -> Option<(Range<usize>, String)>;
    /// Replaces `range`, or the composing text, or the selection when `range` is `None`.
    fn replace(&mut self, range: Option<Range<usize>>, text: &str);
    /// Replaces like [`Field::replace`] and makes the new text composing.
    /// `selected` is relative to the new text.
    fn replace_and_mark(&mut self, range: Option<Range<usize>>, text: &str, selected: Range<usize>);
    fn unmark(&mut self);
    fn select(&mut self, range: Range<usize>);
}

impl Field for PlatformInputHandler {
    fn accepts_edits(&mut self) -> bool {
        self.query_accepts_focused_text_input()
    }

    fn selection(&mut self) -> Option<Range<usize>> {
        self.selected_text_range(false)
            .map(|selection| selection.range)
    }

    fn composing(&mut self) -> Option<Range<usize>> {
        self.marked_text_range()
    }

    fn document(&mut self) -> Range<usize> {
        self.text_input_editable_range()
            .or_else(|| self.text_length_utf16().map(|length| 0..length))
            .unwrap_or(0..usize::MAX)
    }

    fn text(&mut self, range: Range<usize>) -> Option<(Range<usize>, String)> {
        let mut adjusted = None;
        let text = self.text_for_range(range.clone(), &mut adjusted)?;
        let actual = adjusted.unwrap_or(range);
        (utf16_len(&text) == actual.len()).then_some((actual, text))
    }

    fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        self.replace_text_in_range(range, text);
    }

    fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Range<usize>,
    ) {
        self.replace_and_mark_text_in_range(range, text, Some(selected));
    }

    fn unmark(&mut self) {
        self.unmark_text();
    }

    fn select(&mut self, range: Range<usize>) {
        self.set_selected_text_range(range);
    }
}

/// Applies one keyboard edit to the field. `Enter` is not applied here: the
/// caller presses the key.
pub(super) fn apply<F: Field>(field: &mut F, edit: &Edit) {
    if !field.accepts_edits() {
        return;
    }
    match edit {
        Edit::Commit { text, new_cursor } => commit(field, text, *new_cursor),
        Edit::Compose { text, new_cursor } => {
            let caret = caret_after_insert(utf16_len(text), *new_cursor);
            field.replace_and_mark(None, text, caret..caret);
        }
        Edit::FinishComposing => field.unmark(),
        Edit::SetComposingRegion(range) => set_composing_region(field, range.clone()),
        Edit::SetSelection(range) => field.select(range.clone()),
        Edit::DeleteSurrounding {
            before,
            after,
            unit,
        } => delete_surrounding(field, *before, *after, *unit),
        Edit::Backspace => backspace(field),
        Edit::Replace { range, text } => field.replace(Some(range.clone()), text),
        Edit::Enter => {}
    }
}

/// Commits `text` over the composing text or the selection. The caret goes
/// after the text, unless the keyboard asked for another place.
fn commit<F: Field>(field: &mut F, text: &str, new_cursor: i32) {
    let inserted_at = field
        .composing()
        .or_else(|| field.selection())
        .map(|range| range.start);
    field.replace(None, text);
    field.unmark();
    let length = utf16_len(text);
    if let Some(start) = inserted_at
        && caret_after_insert(length, new_cursor) != length
    {
        let caret = start + caret_after_insert(length, new_cursor);
        field.select(caret..caret);
    }
}

fn set_composing_region<F: Field>(field: &mut F, range: Range<usize>) {
    if range.is_empty() {
        field.unmark();
        return;
    }
    let Some((actual, text)) = field.text(range.clone()) else {
        return;
    };
    if actual != range {
        return;
    }
    let selection = field.selection();
    let length = utf16_len(&text);
    field.replace_and_mark(Some(range), &text, length..length);
    // The text is the same, so the old selection is still valid.
    if let Some(selection) = selection {
        field.select(selection);
    }
}

/// Deletes the text around the selection, excluding the selection. The composing
/// text counts as part of the selection, as Android's connection counts it.
fn delete_surrounding<F: Field>(field: &mut F, before: usize, after: usize, unit: Unit) {
    let Some(selection) = field.selection() else {
        return;
    };
    let covered = match field.composing() {
        Some(composing) => selection.start.min(composing.start)..selection.end.max(composing.end),
        None => selection.clone(),
    };
    delete_around(field, covered, selection, before, after, unit);
}

/// Deletes the characters before the caret, or the selection when there is one.
fn backspace<F: Field>(field: &mut F) {
    let Some(selection) = field.selection() else {
        return;
    };
    if !selection.is_empty() {
        field.replace(Some(selection), "");
        return;
    }
    delete_around(field, selection.clone(), selection, 1, 0, Unit::CodePoints);
}

/// Deletes `before` characters before `covered` and `after` characters after it,
/// then puts the selection back where it was, shifted by what was removed before it.
fn delete_around<F: Field>(
    field: &mut F,
    covered: Range<usize>,
    selection: Range<usize>,
    before: usize,
    after: usize,
    unit: Unit,
) {
    let document = field.document();
    let margin_before = before.saturating_mul(2).saturating_add(1);
    let margin_after = after.saturating_mul(2).saturating_add(1);
    let window = covered
        .start
        .saturating_sub(margin_before)
        .max(document.start)
        ..covered.end.saturating_add(margin_after).min(document.end);
    let Some((origin, text)) = field.text(window) else {
        return;
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    let (before_range, after_range) =
        deletion_ranges(&units, origin.start, covered, before, after, unit);
    if before_range.is_empty() && after_range.is_empty() {
        return;
    }
    if !after_range.is_empty() {
        field.replace(Some(after_range), "");
    }
    if !before_range.is_empty() {
        field.replace(Some(before_range.clone()), "");
    }
    let removed = before_range.len();
    field.select(selection.start - removed..selection.end - removed);
}

/// The ranges that deleting `before` characters before `covered` and `after`
/// characters after it removes. `units` is the text from document offset
/// `origin`. A range never splits a surrogate pair: it grows to include the
/// whole pair.
pub(super) fn deletion_ranges(
    units: &[u16],
    origin: usize,
    covered: Range<usize>,
    before: usize,
    after: usize,
    unit: Unit,
) -> (Range<usize>, Range<usize>) {
    let length = units.len();
    let local = |offset: usize| offset.saturating_sub(origin).min(length);
    let start = local(covered.start);
    let end = local(covered.end).max(start);
    let (before_start, after_end) = match unit {
        Unit::Utf16 => (
            round_back(units, start.saturating_sub(before)),
            round_forward(units, end.saturating_add(after).min(length)),
        ),
        Unit::CodePoints => (
            code_points_back(units, start, before),
            code_points_forward(units, end, after),
        ),
    };
    (
        origin + before_start..origin + start,
        origin + end..origin + after_end,
    )
}

fn is_high(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

fn is_low(unit: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&unit)
}

/// A boundary that falls inside a surrogate pair moves back to the pair's start.
fn round_back(units: &[u16], index: usize) -> usize {
    if index > 0 && index < units.len() && is_low(units[index]) {
        index - 1
    } else {
        index
    }
}

/// A boundary that falls inside a surrogate pair moves forward past the pair.
fn round_forward(units: &[u16], index: usize) -> usize {
    if index > 0 && index < units.len() && is_low(units[index]) {
        index + 1
    } else {
        index
    }
}

/// The index `count` code points before `index`, a pair counting as one.
fn code_points_back(units: &[u16], index: usize, count: usize) -> usize {
    let mut index = index;
    for _ in 0..count {
        if index == 0 {
            break;
        }
        index -= 1;
        if index > 0 && is_low(units[index]) && is_high(units[index - 1]) {
            index -= 1;
        }
    }
    index
}

/// The index `count` code points after `index`, a pair counting as one.
fn code_points_forward(units: &[u16], index: usize, count: usize) -> usize {
    let mut index = index;
    for _ in 0..count {
        if index >= units.len() {
            break;
        }
        let high = is_high(units[index]);
        index += 1;
        if high && index < units.len() && is_low(units[index]) {
            index += 1;
        }
    }
    index
}

/// The number of UTF-16 units in `text`.
pub(super) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// How the keyboard is configured: an input type and the `EditorInfo` options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EditorInfo {
    pub(super) input_type: i32,
    pub(super) ime_options: i32,
}

impl Default for EditorInfo {
    fn default() -> Self {
        Self::for_configuration(&TextInputConfiguration::default())
    }
}

impl EditorInfo {
    /// Maps GPUI's text input configuration onto the keyboard's input type and
    /// action. GPUI's configuration has no keyboard kinds (email, number,
    /// password), so every field is plain text but where the app says more.
    pub(super) fn for_configuration(configuration: &TextInputConfiguration) -> Self {
        let mut input_type = TYPE_CLASS_TEXT;
        input_type |= match configuration.autocapitalize {
            Autocapitalize::None => 0,
            Autocapitalize::Words => TYPE_TEXT_FLAG_CAP_WORDS,
            Autocapitalize::Sentences => TYPE_TEXT_FLAG_CAP_SENTENCES,
            Autocapitalize::Characters => TYPE_TEXT_FLAG_CAP_CHARACTERS,
        };
        if !configuration.suggestions {
            input_type |= TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        } else if configuration.autocorrect {
            input_type |= TYPE_TEXT_FLAG_AUTO_CORRECT;
        }
        let (action, flags) = match configuration.input_action {
            TextInputAction::Unspecified => (IME_ACTION_UNSPECIFIED, 0),
            TextInputAction::Enter => {
                // The keyboard's Enter key commits a line break as text.
                input_type |= TYPE_TEXT_FLAG_MULTI_LINE;
                (IME_ACTION_NONE, IME_FLAG_NO_ENTER_ACTION)
            }
            TextInputAction::Done => (IME_ACTION_DONE, 0),
            TextInputAction::Go => (IME_ACTION_GO, 0),
            TextInputAction::Next => (IME_ACTION_NEXT, 0),
            TextInputAction::Previous => (IME_ACTION_PREVIOUS, 0),
            TextInputAction::Search => (IME_ACTION_SEARCH, 0),
            TextInputAction::Send => (IME_ACTION_SEND, 0),
        };
        Self {
            input_type: crate::keyboard::input_type(configuration, input_type),
            ime_options: action | flags | IME_FLAG_NO_EXTRACT_UI,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field of UTF-16 units that behaves like GPUI's example input: a
    /// replacement collapses the selection after the new text.
    struct FakeField {
        units: Vec<u16>,
        selection: Range<usize>,
        composing: Option<Range<usize>>,
        accepts: bool,
    }

    impl FakeField {
        fn new(text: &str, selection: Range<usize>) -> Self {
            Self {
                units: text.encode_utf16().collect(),
                selection,
                composing: None,
                accepts: true,
            }
        }

        fn text(&self) -> String {
            String::from_utf16(&self.units).unwrap()
        }

        fn splice(&mut self, range: Range<usize>, text: &str) {
            let range = range.start.min(self.units.len())..range.end.min(self.units.len());
            self.units.splice(range, text.encode_utf16());
        }
    }

    impl Field for FakeField {
        fn accepts_edits(&mut self) -> bool {
            self.accepts
        }

        fn selection(&mut self) -> Option<Range<usize>> {
            Some(self.selection.clone())
        }

        fn composing(&mut self) -> Option<Range<usize>> {
            self.composing.clone()
        }

        fn document(&mut self) -> Range<usize> {
            0..self.units.len()
        }

        fn text(&mut self, range: Range<usize>) -> Option<(Range<usize>, String)> {
            let end = range.end.min(self.units.len());
            let start = range.start.min(end);
            let text = String::from_utf16(&self.units[start..end]).ok()?;
            Some((start..end, text))
        }

        fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
            let range = range
                .or_else(|| self.composing.clone())
                .unwrap_or_else(|| self.selection.clone());
            self.splice(range.clone(), text);
            let caret = range.start + utf16_len(text);
            self.selection = caret..caret;
            self.composing = None;
        }

        fn replace_and_mark(
            &mut self,
            range: Option<Range<usize>>,
            text: &str,
            selected: Range<usize>,
        ) {
            let range = range
                .or_else(|| self.composing.clone())
                .unwrap_or_else(|| self.selection.clone());
            self.splice(range.clone(), text);
            let start = range.start;
            self.composing = (!text.is_empty()).then(|| start..start + utf16_len(text));
            self.selection = start + selected.start..start + selected.end;
        }

        fn unmark(&mut self) {
            self.composing = None;
        }

        fn select(&mut self, range: Range<usize>) {
            self.selection = range;
        }
    }

    fn apply_all(field: &mut FakeField, edits: &[Edit]) {
        for edit in edits {
            apply(field, edit);
        }
    }

    fn commit_edit(text: &str) -> Edit {
        Edit::Commit {
            text: text.to_owned(),
            new_cursor: 1,
        }
    }

    #[test]
    fn deletion_preserves_surrogate_pairs() {
        // "你😀好": 你 is unit 0, 😀 is units 1 and 2, 好 is unit 3.
        let units: Vec<u16> = "你😀好".encode_utf16().collect();
        let delete = |covered: Range<usize>, before, after, unit| {
            deletion_ranges(&units, 0, covered, before, after, unit)
        };
        assert_eq!(delete(3..3, 1, 0, Unit::Utf16), (1..3, 3..3));
        assert_eq!(delete(1..1, 0, 1, Unit::Utf16), (1..1, 1..3));
        assert_eq!(delete(3..3, 2, 0, Unit::CodePoints), (0..3, 3..3));
        assert_eq!(delete(1..1, 0, 2, Unit::CodePoints), (1..1, 1..4));
        assert_eq!(delete(0..0, 99, 99, Unit::CodePoints), (0..0, 0..4));
    }

    #[test]
    fn commits_and_backspaces_apply_in_order() {
        let mut field = FakeField::new("", 0..0);
        apply_all(
            &mut field,
            &[
                commit_edit("你"),
                commit_edit("好"),
                Edit::Backspace,
                commit_edit("ok"),
                Edit::Backspace,
                Edit::Backspace,
            ],
        );
        assert_eq!(field.text(), "你");
        assert_eq!(field.selection, 1..1);
        assert_eq!(field.composing, None);
    }

    #[test]
    fn backspace_deletes_a_whole_surrogate_pair() {
        let mut field = FakeField::new("a😀", 3..3);
        apply(&mut field, &Edit::Backspace);
        assert_eq!(field.text(), "a");
        assert_eq!(field.selection, 1..1);
    }

    #[test]
    fn backspace_over_a_selection_deletes_the_selection() {
        let mut field = FakeField::new("hello", 1..4);
        apply(&mut field, &Edit::Backspace);
        assert_eq!(field.text(), "ho");
        assert_eq!(field.selection, 1..1);
    }

    #[test]
    fn composition_replaces_the_composing_text_then_commits() {
        let mut field = FakeField::new("", 0..0);
        apply_all(
            &mut field,
            &[
                Edit::Compose {
                    text: "n".into(),
                    new_cursor: 1,
                },
                Edit::Compose {
                    text: "ni".into(),
                    new_cursor: 1,
                },
                commit_edit("你"),
            ],
        );
        assert_eq!(field.text(), "你");
        assert_eq!(field.composing, None);
        assert_eq!(field.selection, 1..1);
    }

    #[test]
    fn compose_places_the_caret_by_the_keyboard_cursor() {
        let mut field = FakeField::new("", 0..0);
        apply(
            &mut field,
            &Edit::Compose {
                text: "abc".into(),
                new_cursor: 0,
            },
        );
        assert_eq!(field.composing, Some(0..3));
        assert_eq!(field.selection, 0..0);
    }

    #[test]
    fn commit_with_a_cursor_position_moves_the_caret() {
        let mut field = FakeField::new("", 0..0);
        apply(
            &mut field,
            &Edit::Commit {
                text: "abc".into(),
                new_cursor: 0,
            },
        );
        assert_eq!(field.text(), "abc");
        assert_eq!(field.selection, 0..0);
    }

    #[test]
    fn surrounding_deletion_leaves_the_selection_in_place() {
        // "abcd" with "bc" selected: the characters around it go, the selection stays.
        let mut field = FakeField::new("abcd", 1..3);
        apply(
            &mut field,
            &Edit::DeleteSurrounding {
                before: 1,
                after: 1,
                unit: Unit::Utf16,
            },
        );
        assert_eq!(field.text(), "bc");
        assert_eq!(field.selection, 0..2);
    }

    #[test]
    fn surrounding_deletion_counts_code_points() {
        let mut field = FakeField::new("a😀b", 3..3);
        apply(
            &mut field,
            &Edit::DeleteSurrounding {
                before: 1,
                after: 0,
                unit: Unit::CodePoints,
            },
        );
        assert_eq!(field.text(), "ab");
        assert_eq!(field.selection, 1..1);
    }

    #[test]
    fn surrounding_deletion_clamps_to_the_text() {
        let mut field = FakeField::new("ab", 1..1);
        apply(
            &mut field,
            &Edit::DeleteSurrounding {
                before: 99,
                after: 99,
                unit: Unit::Utf16,
            },
        );
        assert_eq!(field.text(), "");
        assert_eq!(field.selection, 0..0);
    }

    #[test]
    fn set_selection_and_composing_region_follow_the_keyboard() {
        let mut field = FakeField::new("hello", 0..0);
        apply(&mut field, &Edit::SetSelection(2..4));
        assert_eq!(field.selection, 2..4);
        apply(&mut field, &Edit::SetComposingRegion(1..3));
        assert_eq!(field.composing, Some(1..3));
        assert_eq!(field.selection, 2..4);
        assert_eq!(field.text(), "hello");
        apply(&mut field, &Edit::FinishComposing);
        assert_eq!(field.composing, None);
    }

    #[test]
    fn a_replacement_of_a_range_keeps_the_rest() {
        let mut field = FakeField::new("one cat", 7..7);
        apply(
            &mut field,
            &Edit::Replace {
                range: 0..3,
                text: "the".into(),
            },
        );
        assert_eq!(field.text(), "the cat");
    }

    #[test]
    fn a_refused_field_takes_no_edits() {
        let mut field = FakeField::new("", 0..0);
        field.accepts = false;
        apply(&mut field, &commit_edit("x"));
        assert_eq!(field.text(), "");
    }

    #[test]
    fn decode_reads_each_kind_and_clamps_negative_offsets() {
        assert_eq!(
            Edit::decode(KIND_COMMIT, Some("a".into()), 1, 0),
            Some(Edit::Commit {
                text: "a".into(),
                new_cursor: 1
            })
        );
        assert_eq!(
            Edit::decode(KIND_DELETE_SURROUNDING, None, -3, 2),
            Some(Edit::DeleteSurrounding {
                before: 0,
                after: 2,
                unit: Unit::Utf16
            })
        );
        assert_eq!(
            Edit::decode(KIND_SET_SELECTION, None, 5, 2),
            Some(Edit::SetSelection(2..5))
        );
        assert_eq!(Edit::decode(KIND_ENTER, None, 0, 0), Some(Edit::Enter));
        assert_eq!(Edit::decode(42, None, 0, 0), None);
    }

    #[test]
    fn mirror_window_widens_the_selection_and_stays_in_the_document() {
        assert_eq!(mirror_window(10..10, None, 0..2000), 0..266);
        assert_eq!(mirror_window(500..500, None, 0..1000), 244..756);
        assert_eq!(mirror_window(5..5, Some(900..950), 0..1000), 0..1000);
        assert_eq!(mirror_window(0..0, None, 0..0), 0..0);
    }

    #[test]
    fn mirror_reads_the_window_and_places_the_selection_in_it() {
        let text = "a".repeat(600);
        let mut field = FakeField::new(&text, 500..500);
        field.composing = Some(498..502);
        let mirror = read_mirror(&mut field).unwrap();
        // The composing text starts at 498, so the window starts 256 units before it;
        // the document ends at 600, which is the window's end.
        assert_eq!(mirror.base, 242);
        assert_eq!(mirror.text.len(), 358);
        assert_eq!(mirror.selection, 258..258);
        assert_eq!(mirror.composing, Some(256..260));
    }

    #[test]
    fn caret_after_insert_follows_the_keyboard_rule() {
        assert_eq!(caret_after_insert(3, 1), 3);
        assert_eq!(caret_after_insert(3, 2), 3);
        assert_eq!(caret_after_insert(3, 0), 0);
        assert_eq!(caret_after_insert(3, -4), 0);
    }

    #[test]
    fn editor_info_maps_the_configuration() {
        let plain = EditorInfo::default();
        assert_eq!(
            plain.input_type,
            TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_NO_SUGGESTIONS
        );
        assert_eq!(plain.ime_options, IME_FLAG_NO_EXTRACT_UI);

        let done = EditorInfo::for_configuration(&TextInputConfiguration {
            suggestions: true,
            autocorrect: true,
            autocapitalize: Autocapitalize::Words,
            input_action: TextInputAction::Done,
        });
        assert_eq!(
            done.input_type,
            TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_AUTO_CORRECT | TYPE_TEXT_FLAG_CAP_WORDS
        );
        assert_eq!(done.ime_options, IME_ACTION_DONE | IME_FLAG_NO_EXTRACT_UI);

        let enter = EditorInfo::for_configuration(&TextInputConfiguration {
            suggestions: true,
            input_action: TextInputAction::Enter,
            ..Default::default()
        });
        assert_eq!(
            enter.input_type,
            TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_MULTI_LINE
        );
        assert_eq!(
            enter.ime_options,
            IME_ACTION_NONE | IME_FLAG_NO_ENTER_ACTION | IME_FLAG_NO_EXTRACT_UI
        );
    }

    #[test]
    fn messages_wait_in_the_inbox_while_there_is_no_window() {
        // Only this test posts to the static inbox, so the test does not race another.
        INBOX.post(Message::Refresh);
        drain(None);
        assert_eq!(INBOX.take_all().len(), 1);
    }

    #[test]
    fn backspace_removes_one_code_point_of_a_zwj_sequence() {
        // The family emoji is three code points joined by zero-width joiners. Backspace
        // removes the last one, as Android's code-point deletion does, not the grapheme.
        let family = "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let mut field = FakeField::new(family, 0..0);
        field.selection = field.units.len()..field.units.len();
        apply(&mut field, &Edit::Backspace);
        assert_eq!(field.text(), "a\u{1F468}\u{200D}\u{1F469}\u{200D}");
    }
}
