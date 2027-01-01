//! The single-line input (components.md, 「单行输入框」): titles, search,
//! settings. A paper-coloured slip with a resting line of glass; the pointer
//! bleeds it and sets it drifting; while it holds the caret it is the
//! selected glass, still. A search field puts the brush's search icon before
//! the words and a count in index type at the end.
//!
//! [`TextField::bare`] drops the slip: no glass, no padding, no height of
//! its own, and the face, size, weight and colour of the text around it, so
//! a title on a page can be edited where it stands (Project Home's book
//! title). Only the caret, the selection and the placeholder are its own.
//!
//! Input goes through GPUI's `EntityInputHandler`; the rules for
//! composition are `gpui-ime`'s [`LineComposer`], shared with the editor.
//! The owner hears [`FieldEvent::Changed`] only for committed text, never
//! mid-composition, and Enter while composing belongs to the input method.
//! Losing focus (or the window) mid-composition clears the marked text and
//! asks the system input method to discard it ([`super::ime`]); input-method
//! text that arrives after the field let go of the keyboard is ignored.
//!
//! The text element follows the structure of GPUI's `examples/input.rs`
//! (Apache-2.0).

use std::{ops::Range, time::Duration};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, ParentElement, Pixels, Point, Render, ShapedLine,
    SharedString, Style, Styled, Task, TextInputConfiguration, TextRun, TextStyle, TruncateFrom,
    UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::FluentBuilder as _,
    px, relative, size,
};

use crate::{
    fonts::Role,
    glass::{self, GlassState, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    theme::Theme,
    tokens::radius,
};

use gpui_ime::{Change, LineComposer, Told};

use super::hint::Hint;
use super::ime::{self, EditHistory, EditKind, EditSnapshot, Graphemes};
use super::takes::Takes;

actions!(
    dr_text_field,
    [
        Backspace,
        Delete,
        DeleteWordBackward,
        DeleteWordForward,
        DeleteToLineStart,
        DeleteToLineEnd,
        Left,
        Right,
        MoveWordLeft,
        MoveWordRight,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Undo,
        Redo,
        Paste,
        Copy,
        Cut,
        Submit,
        Cancel
    ]
);

pub const KEY_CONTEXT: &str = "DrTextField";

// One bullet per UTF-16 unit keeps the operating system's ranges unchanged,
// including pasted non-BMP characters; no source character reaches shaping.
fn mask(text: &str) -> String {
    "•".repeat(text.encode_utf16().count())
}

/// Every dr-ui input's key bindings, this field's and the multi-line
/// [`super::TextArea`]'s (each in its own key context); [`crate::init`]
/// registers them, and so does a host that clears the keymap (F6's
/// `keymap::apply`). The same list as [`super::bindings`].
pub fn bindings() -> Vec<KeyBinding> {
    let mut all = own_bindings();
    all.extend(super::area::bindings());
    all
}

/// This field's key bindings alone.
fn own_bindings() -> Vec<KeyBinding> {
    let c = Some(KEY_CONTEXT);
    // The platform's command key: ⌘ on macOS, Ctrl elsewhere.
    let mac = cfg!(target_vendor = "apple");
    let k = |mac_key: &'static str, other: &'static str| if mac { mac_key } else { other };
    let mut keys = vec![
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new(k("alt-backspace", "ctrl-backspace"), DeleteWordBackward, c),
        KeyBinding::new(k("alt-delete", "ctrl-delete"), DeleteWordForward, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new(k("alt-left", "ctrl-left"), MoveWordLeft, c),
        KeyBinding::new(k("alt-right", "ctrl-right"), MoveWordRight, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new(k("alt-shift-left", "ctrl-shift-left"), SelectWordLeft, c),
        KeyBinding::new(k("alt-shift-right", "ctrl-shift-right"), SelectWordRight, c),
        KeyBinding::new(k("cmd-a", "ctrl-a"), SelectAll, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new(k("cmd-z", "ctrl-z"), Undo, c),
        KeyBinding::new(k("cmd-shift-z", "ctrl-shift-z"), Redo, c),
        KeyBinding::new(k("cmd-v", "ctrl-v"), Paste, c),
        KeyBinding::new(k("cmd-c", "ctrl-c"), Copy, c),
        KeyBinding::new(k("cmd-x", "ctrl-x"), Cut, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("escape", Cancel, c),
    ];
    if mac {
        keys.extend([
            KeyBinding::new("cmd-left", Home, c),
            KeyBinding::new("cmd-right", End, c),
            KeyBinding::new("cmd-shift-left", SelectHome, c),
            KeyBinding::new("cmd-shift-right", SelectEnd, c),
            KeyBinding::new("cmd-backspace", DeleteToLineStart, c),
            KeyBinding::new("cmd-delete", DeleteToLineEnd, c),
            KeyBinding::new("ctrl-k", DeleteToLineEnd, c),
            KeyBinding::new("ctrl-a", Home, c),
            KeyBinding::new("ctrl-e", End, c),
            KeyBinding::new("ctrl-h", Backspace, c),
            KeyBinding::new("ctrl-d", Delete, c),
            KeyBinding::new("ctrl-b", Left, c),
            KeyBinding::new("ctrl-f", Right, c),
        ]);
    } else {
        keys.extend([
            KeyBinding::new("ctrl-y", Redo, c),
            KeyBinding::new("ctrl-shift-backspace", DeleteToLineStart, c),
            KeyBinding::new("ctrl-shift-delete", DeleteToLineEnd, c),
        ]);
    }
    keys
}

#[derive(Clone, PartialEq, Eq)]
pub enum FieldEvent {
    /// The committed text changed.
    Changed(String),
    Submitted(String),
    Cancelled,
    Blurred,
}

// Input events can originate in a credential field. Debug output must not
// accidentally copy their contents into diagnostics or assertion failures.
impl std::fmt::Debug for FieldEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Changed(_) => "Changed(..)",
            Self::Submitted(_) => "Submitted(..)",
            Self::Cancelled => "Cancelled",
            Self::Blurred => "Blurred",
        })
    }
}

pub struct TextField {
    focus: FocusHandle,
    composer: LineComposer,
    /// What the system's keyboard knows of the text (iOS, [`gpui_ime::told`]).
    told: Told<LineComposer>,
    history: EditHistory,
    placeholder: Hint,
    icon: Option<Icon>,
    meta: Option<SharedString>,
    disabled: bool,
    small: bool,
    tall: bool,
    mono: bool,
    bare: bool,
    secure: bool,
    takes: Takes,
    kept: Option<String>,
    trailing: Option<crate::components::Build>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    /// Where `last_layout` still has a composition that a press ended.
    pressed_out: Option<Range<usize>>,
    scroll_x: f32,
    selecting: bool,
    held: super::menu::Held,
    caret_on: bool,
    blink: Option<Task<()>>,
    glass: Option<Entity<GlassState>>,
    id: ElementId,
}

impl EventEmitter<FieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(id: impl Into<ElementId>, window: &mut Window, cx: &mut Context<Self>) -> TextField {
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |this, _, cx| {
            this.start_blink(cx);
            if let Some(g) = &this.glass {
                g.update(cx, |s, _| s.set_selected(true));
            }
            cx.notify();
        })
        .detach();
        cx.on_blur(&focus, window, |this, window, cx| this.blurred(window, cx))
            .detach();
        // Switching to another app or window is losing focus too: nothing
        // half-composed may stay behind.
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.drop_composition(window, cx);
            }
        })
        .detach();
        TextField {
            focus,
            composer: LineComposer::default(),
            history: EditHistory::default(),
            placeholder: Hint::default(),
            icon: None,
            meta: None,
            disabled: false,
            small: false,
            tall: false,
            mono: false,
            bare: false,
            secure: false,
            takes: Takes::default(),
            kept: None,
            trailing: None,
            last_layout: None,
            last_bounds: None,
            pressed_out: None,
            told: Told::default(),
            scroll_x: 0.0,
            selecting: false,
            held: Default::default(),
            caret_on: true,
            blink: None,
            glass: None,
            id: id.into(),
        }
    }

    pub fn placeholder(mut self, text: impl Into<Hint>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// A search field: the brush's search icon before the words.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// A form's field: under a finger as high as the button it leads to.
    /// Nothing else about it changes, and nothing at all off a phone.
    pub fn tall(mut self) -> Self {
        self.tall = true;
        self
    }

    /// Which keyboard a phone brings up for it.
    pub fn takes(mut self, takes: Takes) -> Self {
        self.takes = takes;
        self
    }

    /// Read one character at a time (keys, paths, numbers): the index face.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// A credential input. Paint and the system text-input service receive
    /// masked text, and Copy/Cut cannot put the credential on the clipboard.
    /// The owner still receives committed text through FieldEvent and text().
    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    pub fn is_secure(&self) -> bool {
        self.secure
    }

    /// Safe for a debug bridge or any other visible text projection.
    pub fn display_text(&self) -> String {
        if self.secure {
            mask(self.composer.text())
        } else {
            self.composer.text().to_owned()
        }
    }

    fn display_index(&self, index: usize) -> usize {
        if self.secure {
            self.composer.to_utf16(index) * '•'.len_utf8()
        } else {
            index
        }
    }

    fn source_index(&self, index: usize) -> usize {
        if self.secure {
            let at = index / '•'.len_utf8();
            self.composer.range_from_utf16(&(at..at)).start
        } else {
            index
        }
    }

    /// Esc puts `text`, what is stored, back over what was typed; with it
    /// there already Esc is for what the field is on (a page closes).
    pub fn kept(mut self, text: impl Into<String>) -> Self {
        self.kept = Some(text.into());
        self
    }

    /// Another text is stored now ([`Self::kept`]).
    pub fn set_kept(&mut self, text: impl Into<String>) {
        self.kept = Some(text.into());
    }

    /// No frame: the words alone, in the type of the text around them.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Small controls at the field's end, after its meta (a number field's
    /// two steps); built on every render.
    pub fn set_trailing(
        &mut self,
        trailing: Option<crate::components::Build>,
        cx: &mut Context<Self>,
    ) {
        self.trailing = trailing;
        cx.notify();
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.composer.set_text(text);
        self
    }

    /// A count or reading at the end of the field, in index type.
    pub fn set_meta(&mut self, meta: Option<SharedString>, cx: &mut Context<Self>) {
        self.meta = meta;
        cx.notify();
    }

    /// What [`Self::set_meta`] put at the end of the field.
    pub fn meta(&self) -> Option<&SharedString> {
        self.meta.as_ref()
    }

    /// The words shown while the field is empty (a search field has none).
    pub fn placeholder_text(&self, cx: &App) -> SharedString {
        self.placeholder.words(cx)
    }

    /// Other words for the empty field (a password asked for signing in, then
    /// one being chosen).
    pub fn set_placeholder(&mut self, text: impl Into<Hint>, cx: &mut Context<Self>) {
        self.placeholder = text.into();
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    /// The committed text (never the composition).
    pub fn text(&self) -> String {
        self.composer.committed()
    }

    pub fn is_composing(&self) -> bool {
        self.composer.is_composing()
    }

    /// Selects the whole text.
    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.composer.select_all();
        cx.notify();
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.composer.set_text(text);
        self.history.clear();
        self.scroll_x = 0.0;
        cx.notify();
    }

    /// The composer, for tests.
    pub fn composer(&self) -> &LineComposer {
        &self.composer
    }

    fn report(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        // The menu over the text was for what stood there.
        crate::text_menu::hide(cx);
        self.caret_on = true;
        window.notify_text_input_changed(&self.focus);
        if change == Change::Committed {
            cx.emit(FieldEvent::Changed(self.composer.committed()));
        }
        cx.notify();
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.caret_on = true;
        self.history.break_coalesce();
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn snapshot(&self) -> EditSnapshot {
        EditSnapshot::from_composer(&self.composer)
    }

    fn record_commit(&mut self, before: EditSnapshot, kind: EditKind, break_coalesce: bool) {
        if before.text != self.composer.committed() {
            self.history.record(before, kind, break_coalesce);
        }
    }

    /// The shared blur rule: clear the marked text here and in the system
    /// input method.
    fn drop_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.composer.is_composing() {
            return;
        }
        let change = self.composer.blur();
        ime::discard_marked_text(window, cx);
        self.report(change, window, cx);
    }

    fn blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_composition(window, cx);
        self.blink = None;
        self.selecting = false;
        if let Some(g) = &self.glass {
            g.update(cx, |s, _| s.set_selected(false));
        }
        cx.notify();
        cx.emit(FieldEvent::Blurred);
    }

    /// Whether text from the input method is for this field: it holds the
    /// keyboard and takes input. (Until the next frame the window still
    /// routes the input method to a field that just lost focus.)
    /// Native focus can leave before GPUI delivers its blur notification.
    fn input_is_late(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if ime::window_has_keyboard(window, cx) {
            return false;
        }
        self.drop_composition(window, cx);
        true
    }

    fn takes_input(&self, window: &Window) -> bool {
        !self.disabled && self.focus.is_focused(window)
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_on = true;
        self.blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let alive = this.update(cx, |this, cx| {
                    this.caret_on = !this.caret_on;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.snapshot();
        let had_sel = !self.composer.selection().is_empty();
        let change = self.composer.backspace(&Graphemes);
        if change == Change::Committed {
            self.record_commit(before, EditKind::Delete, had_sel);
        }
        self.report(change, window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.snapshot();
        let had_sel = !self.composer.selection().is_empty();
        let change = self.composer.delete(&Graphemes);
        if change == Change::Committed {
            self.record_commit(before, EditKind::Delete, had_sel);
        }
        self.report(change, window, cx);
    }

    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_composing() {
            return;
        }
        let before = self.snapshot();
        if self.composer.selection().is_empty() {
            let target = if self.secure {
                0
            } else {
                ime::prev_word_start(self.composer.text(), self.composer.cursor())
            };
            if target == self.composer.cursor() {
                return;
            }
            self.composer.select_to(target);
        }
        let change = self.composer.replace(None, "");
        if change == Change::Committed {
            self.record_commit(before, EditKind::Other, true);
        }
        self.report(change, window, cx);
    }

    fn delete_word_forward(
        &mut self,
        _: &DeleteWordForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_composing() {
            return;
        }
        let before = self.snapshot();
        if self.composer.selection().is_empty() {
            let target = if self.secure {
                self.composer.text().len()
            } else {
                ime::next_word_end(self.composer.text(), self.composer.cursor())
            };
            if target == self.composer.cursor() {
                return;
            }
            self.composer.select_to(target);
        }
        let change = self.composer.replace(None, "");
        if change == Change::Committed {
            self.record_commit(before, EditKind::Other, true);
        }
        self.report(change, window, cx);
    }

    fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_composing() {
            return;
        }
        let before = self.snapshot();
        if self.composer.selection().is_empty() {
            if self.composer.cursor() == 0 {
                return;
            }
            self.composer.select_to(0);
        }
        let change = self.composer.replace(None, "");
        if change == Change::Committed {
            self.record_commit(before, EditKind::Other, true);
        }
        self.report(change, window, cx);
    }

    fn delete_to_line_end(
        &mut self,
        _: &DeleteToLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_composing() {
            return;
        }
        let before = self.snapshot();
        let len = self.composer.text().len();
        if self.composer.selection().is_empty() {
            if self.composer.cursor() == len {
                return;
            }
            self.composer.select_to(len);
        }
        let change = self.composer.replace(None, "");
        if change == Change::Committed {
            self.record_commit(before, EditKind::Other, true);
        }
        self.report(change, window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.left(&Graphemes);
        self.moved(window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.right(&Graphemes);
        self.moved(window, cx);
    }

    fn move_word_left(&mut self, _: &MoveWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let from = if self.composer.selection().is_empty() {
            self.composer.cursor()
        } else {
            self.composer.selection().start
        };
        let to = if self.secure {
            0
        } else {
            ime::prev_word_start(self.composer.text(), from)
        };
        self.composer.move_to(to);
        self.moved(window, cx);
    }

    fn move_word_right(&mut self, _: &MoveWordRight, window: &mut Window, cx: &mut Context<Self>) {
        let from = if self.composer.selection().is_empty() {
            self.composer.cursor()
        } else {
            self.composer.selection().end
        };
        let to = if self.secure {
            self.composer.text().len()
        } else {
            ime::next_word_end(self.composer.text(), from)
        };
        self.composer.move_to(to);
        self.moved(window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.select_left(&Graphemes);
        self.moved(window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.select_right(&Graphemes);
        self.moved(window, cx);
    }

    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.secure {
            0
        } else {
            ime::prev_word_start(self.composer.text(), self.composer.cursor())
        };
        self.composer.select_to(to);
        self.moved(window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.secure {
            self.composer.text().len()
        } else {
            ime::next_word_end(self.composer.text(), self.composer.cursor())
        };
        self.composer.select_to(to);
        self.moved(window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.select_all();
        self.moved(window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.home();
        self.moved(window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.end();
        self.moved(window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.select_to(0);
        self.moved(window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.select_to(self.composer.text().len());
        self.moved(window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_composing() {
            return;
        }
        let current = self.snapshot();
        if let Some(prev) = self.history.undo(current) {
            prev.restore_into(&mut self.composer);
            self.report(Change::Committed, window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_composing() {
            return;
        }
        let current = self.snapshot();
        if let Some(next) = self.history.redo(current) {
            next.restore_into(&mut self.composer);
            self.report(Change::Committed, window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let before = self.snapshot();
            let change = self.composer.insert(&text);
            if change == Change::Committed {
                self.record_commit(before, EditKind::Other, true);
            }
            self.report(change, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.secure {
            return;
        }
        let text = self.composer.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.secure {
            return;
        }
        let text = self.composer.selected_text().to_string();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            let before = self.snapshot();
            let change = self.composer.replace(None, "");
            if change == Change::Committed {
                self.record_commit(before, EditKind::Other, true);
            }
            self.report(change, window, cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        // While composing, Enter chooses the candidate; it is not ours.
        if !self.composer.is_composing() {
            cx.emit(FieldEvent::Submitted(self.composer.committed()));
        }
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_composing() {
            return;
        }
        match self.kept.clone() {
            Some(kept) if kept == self.composer.text() => cx.propagate(),
            Some(kept) => {
                self.set_text(kept, cx);
                cx.emit(FieldEvent::Cancelled);
            }
            None => cx.emit(FieldEvent::Cancelled),
        }
    }

    fn index_for_x(&self, x: Pixels) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if self.composer.text().is_empty() {
            return 0;
        }
        let at = line.closest_index_for_x(x - bounds.left() + px(self.scroll_x));
        self.source_index(ime::past_dropped(at, self.pressed_out.as_ref()))
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled || super::menu::tapped(self, event, window, cx) {
            return;
        }
        window.focus(&self.focus, cx);
        self.selecting = true;
        let at = self.index_for_x(event.position.x);
        if event.modifiers.shift {
            self.composer.select_to(at);
        } else if event.click_count >= 3 || (event.click_count == 2 && self.secure) {
            self.composer.select_all();
        } else if event.click_count == 2 {
            let range = ime::word_range(self.composer.text(), at);
            self.composer.move_to(range.start);
            self.composer.select_to(range.end);
        } else {
            self.composer.move_to(at);
        }
        self.moved(window, cx);
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selecting {
            let at = self.index_for_x(event.position.x);
            self.composer.select_to(at);
            self.moved(window, cx);
        }
    }
}

impl super::menu::Field for TextField {
    fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn held(&mut self) -> &mut super::menu::Held {
        &mut self.held
    }

    fn composer(&self) -> &LineComposer {
        &self.composer
    }

    fn is_secret(&self) -> bool {
        self.secure
    }

    fn is_locked(&self) -> bool {
        self.disabled
    }

    fn offset_under(&self, position: Point<Pixels>) -> Option<usize> {
        self.last_bounds.map(|_| self.index_for_x(position.x))
    }

    fn place(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let (bounds, line) = (self.last_bounds?, self.last_layout.as_ref()?);
        // An empty field's line is its placeholder.
        let x = |at: usize| match self.composer.text().is_empty() {
            true => bounds.left(),
            false => (bounds.left() + line.x_for_index(self.display_index(at)) - px(self.scroll_x))
                .clamp(bounds.left(), bounds.right()),
        };
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn put_caret(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.move_to(offset);
        self.moved(window, cx);
    }
}

impl EntityInputHandler for TextField {
    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        self.takes.configuration()
    }

    fn text_for_range(
        &mut self,
        range16: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (text, range) = self.composer.text_for_utf16(range16);
        actual.replace(range);
        Some(if self.secure { mask(&text) } else { text })
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composer.selected_utf16(),
            reversed: self.composer.reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composer.marked_utf16()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input_is_late(window, cx) || !self.takes_input(window) {
            return;
        }
        // The press that ended the composition: drop it, then the press
        // places the caret in the text still on screen with it.
        if let Some(marked) = self.composer.marked()
            && ime::pointer_press_in_flight(window, cx)
        {
            self.pressed_out =
                Some(self.display_index(marked.start)..self.display_index(marked.end));
            self.drop_composition(window, cx);
            return;
        }
        let before = self.snapshot();
        let typed_over = ime::typed_over(&self.composer);
        let change = self.composer.unmark();
        ime::typed(&mut self.told, typed_over, &self.composer);
        if change == Change::Committed {
            self.record_commit(before, EditKind::Insert, true);
        }
        self.report(change, window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input_is_late(window, cx) || !self.takes_input(window) {
            return;
        }
        // IMM32's empty, unranged insert means composition cancellation,
        // including a queued CPS_CANCEL echo in a newly focused field.
        // Explicit ranges and editing actions still delete normally.
        if range16.is_none() && text.is_empty() {
            if self.composer.is_composing() {
                let change = self.composer.replace_and_mark(None, "", None);
                self.report(change, window, cx);
            }
            return;
        }
        // Tab goes on to a form's next field ([`super::tab_through`]).
        if text == "\t" {
            return;
        }
        if ime::return_as_a_key(range16.as_ref(), text, &self.composer, window, cx) {
            return;
        }
        let before = self.snapshot();
        let was_composing = self.composer.is_composing();
        let had_sel = !self.composer.selection().is_empty();
        let text = text.replace(['\r', '\n'], " ");
        let typed_over = ime::typed_over(&self.composer);
        let change = self.composer.replace(range16, &text);
        ime::typed(&mut self.told, typed_over, &self.composer);
        if change == Change::Committed {
            let kind = if text.is_empty() {
                EditKind::Delete
            } else {
                EditKind::Insert
            };
            let break_coalesce =
                was_composing || had_sel || text.chars().count() > 1 || text.contains(' ');
            self.record_commit(before, kind, break_coalesce);
        }
        self.report(change, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        text: &str,
        selected16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input_is_late(window, cx) || !self.takes_input(window) {
            return;
        }
        let before = self.snapshot();
        let typed_over = ime::typed_over(&self.composer);
        let change = self.composer.replace_and_mark(range16, text, selected16);
        ime::typed(&mut self.told, typed_over, &self.composer);
        if change == Change::Committed {
            self.record_commit(before, EditKind::Other, true);
        }
        self.report(change, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.last_layout.as_ref()?;
        let range = self.composer.range_from_utf16(&range16);
        let shift = px(self.scroll_x);
        Some(Bounds::from_corners(
            point(
                bounds.left() + layout.x_for_index(self.display_index(range.start)) - shift,
                bounds.top(),
            ),
            point(
                bounds.left() + layout.x_for_index(self.display_index(range.end)) - shift,
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let local = self.last_bounds?.localize(&at)?;
        let layout = self.last_layout.as_ref()?;
        let index = layout.closest_index_for_x(local.x + px(self.scroll_x));
        let index = ime::past_dropped(index, self.pressed_out.as_ref());
        Some(self.composer.to_utf16(self.source_index(index)))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.composer.utf16_len())
    }

    fn set_selected_text_range(
        &mut self,
        range16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed_over = ime::typed_over(&self.composer);
        self.composer.set_selected_utf16(range16);
        ime::typed(&mut self.told, typed_over, &self.composer);
        self.moved(window, cx);
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let focused = self.focus.is_focused(window);
        let tall = self.tall && theme.touch();
        let height = if tall {
            crate::form::FIELD
        } else {
            s.control_height - if self.small { 6.0 } else { 0.0 }
        };
        let bare = self.bare;
        let el = if bare {
            div().id(self.id.clone())
        } else {
            let mode = Mode {
                disabled: self.disabled,
                ..Mode::default()
            };
            let el = glass::glass_box(
                self.id.clone(),
                Kind::Rest,
                mode,
                focused,
                Spec::new(Tone::Clear, radius::SM).filled(p.page),
                window,
                cx,
            );
            self.glass = Some(glass::use_state(
                self.id.clone(),
                Kind::Rest,
                mode,
                focused,
                theme,
                window,
                cx,
            ));
            el
        };
        let stop = if self.disabled {
            self.focus.clone()
        } else {
            crate::walk::held(&self.focus)
        };
        el.key_context(KEY_CONTEXT)
            .track_focus(&stop)
            .children(crate::walk::here(&self.focus, window))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::delete_to_line_end))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::move_word_left))
            .on_action(cx.listener(Self::move_word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .map(|el| {
                if bare {
                    // The type of the text around it; only a locked field
                    // fades.
                    return el
                        .gap(px(8.0))
                        .when(self.disabled, |el| el.text_color(p.ink(4).solid()));
                }
                let el = el
                    .h(px(height))
                    .rounded(px(radius::SM))
                    .bg(p.page.solid())
                    .font_role(if self.mono { Role::Code } else { Role::Ui })
                    .type_px(s.body, s.line_body)
                    .text_color(if self.disabled { p.ink(4) } else { p.ink(1) }.solid());
                // A number field: 8px before the digits, 4px after its steps.
                if self.trailing.is_some() {
                    el.pl(px(8.0)).pr(px(4.0)).gap(px(4.0))
                } else {
                    el.px(px(if tall { 14.0 } else { 10.0 })).gap(px(8.0))
                }
            })
            .when_some(self.icon, |el, icon| {
                el.child(sand::icon(icon, 14.0, p.ink(3).solid()))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!bare, |el| el.h(px(s.line_body)))
                    .overflow_hidden()
                    .child(LineElement {
                        field: cx.entity(),
                        focused,
                    }),
            )
            .when_some(self.meta.clone(), |el, meta| {
                el.child(
                    div()
                        .flex_none()
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(meta),
                )
            })
            .when(crate::text_menu::has(cx), |el| {
                el.relative().child(super::menu::held(cx.entity()))
            })
            .when_some(self.trailing.clone(), |el, build| {
                el.child(build(window, cx))
            })
    }
}

/// Shapes and paints the line, its selection, composition underline and
/// caret, and registers the field as the window's input handler.
struct LineElement {
    field: Entity<TextField>,
    focused: bool,
}

/// A placeholder within `width`: cut at a character, with an ellipsis, when
/// the field is too narrow for it.
fn fitted(
    text: SharedString,
    width: Pixels,
    style: &TextStyle,
    font_size: Pixels,
    window: &Window,
) -> SharedString {
    let shaper = window.text_system();
    let run = style.to_run(text.len());
    if shaper
        .shape_line(text.clone(), font_size, &[run], None)
        .width()
        <= width
    {
        return text;
    }
    shaper
        .line_wrapper(style.font(), font_size)
        .truncate_line(text, width, "…", &[], TruncateFrom::End)
        .0
}

struct LinePrepaint {
    line: ShapedLine,
    selection: Option<PaintQuad>,
    caret: Option<PaintQuad>,
}

impl gpui::Element for LineElement {
    type RequestLayoutState = ();
    type PrepaintState = LinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> LinePrepaint {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let field = self.field.read(cx);
        let composer = &field.composer;
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let (text, color): (SharedString, _) = if composer.text().is_empty() {
            (
                fitted(
                    field.placeholder.words(cx),
                    bounds.size.width,
                    &style,
                    font_size,
                    window,
                ),
                p.ink(4).solid(),
            )
        } else {
            (field.display_text().into(), style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match composer
            .marked()
            .map(|m| field.display_index(m.start)..field.display_index(m.end))
        {
            Some(m) if !composer.text().is_empty() => [
                TextRun {
                    len: m.start,
                    ..run.clone()
                },
                TextRun {
                    len: m.end - m.start,
                    underline: Some(UnderlineStyle {
                        color: Some(p.ink(2).solid()),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: text.len() - m.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            _ => vec![run],
        };
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);
        // Keep the caret in view.
        let cursor = field.display_index(composer.cursor());
        let cursor_x = f32::from(line.x_for_index(cursor));
        let width = f32::from(bounds.size.width);
        let mut scroll = field.scroll_x;
        if cursor_x - scroll > width - 2.0 {
            scroll = cursor_x - width + 2.0;
        }
        if cursor_x - scroll < 0.0 {
            scroll = cursor_x;
        }
        // A phone's lines are short: one nobody writes in is read from its
        // beginning, wherever its caret was left, and shows no selection (on
        // a phone that looks like a mark on the words, X-r5and-1).
        let only_read = !self.focused && crate::touch::is_phone(cx);
        if only_read {
            scroll = 0.0;
        }
        scroll = scroll.max(0.0);
        let shift = px(scroll);
        let selection = composer.selection();
        let selection = field.display_index(selection.start)..field.display_index(selection.end);
        let (selection_quad, caret) = if selection.is_empty() {
            let caret = (self.focused && field.caret_on && !field.disabled).then(|| {
                fill(
                    Bounds::new(
                        point(bounds.left() + px(cursor_x) - shift, bounds.top()),
                        size(px(1.5), bounds.bottom() - bounds.top()),
                    ),
                    theme.caret_color(),
                )
            });
            (None, caret)
        } else if only_read {
            (None, None)
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selection.start) - shift,
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selection.end) - shift,
                            bounds.bottom(),
                        ),
                    ),
                    p.accent.alpha(if self.focused { 0.22 } else { 0.12 }),
                )),
                None,
            )
        };
        if (scroll - field.scroll_x).abs() > 0.01 {
            self.field.update(cx, |f, _| f.scroll_x = scroll);
        }
        if self.focused {
            crate::touch::writes_here(bounds, cx);
        }
        LinePrepaint {
            line,
            selection: selection_quad,
            caret,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut LinePrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        self.field.update(cx, |field, _| {
            ime::tell_the_keyboard(&mut field.told, &field.composer, &focus, window);
        });
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let scroll = self.field.read(cx).scroll_x;
        let origin = point(bounds.origin.x - px(scroll), bounds.origin.y);
        let _ = prepaint.line.paint(
            origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );
        if focus.is_focused(window)
            && let Some(caret) = prepaint.caret.take()
        {
            window.paint_quad(caret);
        }
        let line = prepaint.line.clone();
        self.field.update(cx, |f, _| {
            f.last_layout = Some(line);
            f.last_bounds = Some(bounds);
            f.pressed_out = None;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_placeholder_wider_than_its_field_ends_in_an_ellipsis(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            let style = window.text_style();
            let size = px(14.0);
            let width = |text: &SharedString| {
                window
                    .text_system()
                    .shape_line(text.clone(), size, &[style.to_run(text.len())], None)
                    .width()
            };
            let whole = SharedString::from("Einstellungen durchsuchen…");
            let room = width(&whole);
            assert_eq!(fitted(whole.clone(), room, &style, size, window), whole);
            let cut = fitted(whole.clone(), room * 0.6, &style, size, window);
            assert!(cut.ends_with('…') && cut.len() < whole.len(), "{cut}");
            assert!(whole.starts_with(cut.trim_end_matches('…')), "{cut}");
            assert!(width(&cut) <= room * 0.6, "{cut}");
        });
    }
}
