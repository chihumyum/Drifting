//! Telling the system's keyboard what the editor changed by itself: a tap
//! that ended a composition or moved the caret, a list continued by Return,
//! an undo, a change from another device ([`gpui_ime::told`]; iOS only).

use gpui::{SharedString, Window};

use crate::{
    ProseEditor,
    input::{composition::Composition, selection::Selection},
};

/// The text around the caret, as far as a keyboard looks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Known {
    chapter: usize,
    anchor: usize,
    head: usize,
    composition: Option<Composition>,
    /// The chapter's length and the caret's paragraph.
    chars: usize,
    paragraph: SharedString,
}

impl ProseEditor {
    fn known(&self) -> Known {
        let Selection {
            chapter,
            anchor,
            head,
            ..
        } = self.selection;
        let doc = &self.book.chapters[chapter].doc;
        Known {
            chapter,
            anchor,
            head,
            composition: self.composition.clone(),
            chars: doc.len_chars(),
            paragraph: doc.line(doc.line_of(head)).text.clone(),
        }
    }

    /// The keyboard asks for an edit. Nothing where the system keeps no state
    /// of its own.
    pub(crate) fn keyboard_types(&mut self) {
        self.typing_over = gpui_ime::keys::arrive_as_text().then(|| self.known());
    }

    /// That edit is done as asked: what the editor makes of it from here on
    /// (an input rule, for one) is news to the keyboard.
    pub(crate) fn keyboard_typed(&mut self) {
        if let Some(before) = self.typing_over.take() {
            let after = self.known();
            self.told.typed(&before, after);
        }
    }

    /// With each frame: tells the system of a change that was not its
    /// keyboard's. Marked text is the keyboard's own; what happens around it
    /// is told once it ends.
    pub(crate) fn tell_the_keyboard(&mut self, window: &Window) {
        if !gpui_ime::keys::arrive_as_text() || self.composition.is_some() {
            return;
        }
        let now = self.known();
        if self.told.shown(now) {
            window.notify_text_input_changed(&self.focus);
        }
    }
}
