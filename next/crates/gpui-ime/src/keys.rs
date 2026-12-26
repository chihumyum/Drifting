//! Keys that arrive as text.
//!
//! UIKit's keyboard sends no key events. Its Return is `insertText:"\n"`
//! and its Delete is `deleteBackward`, which GPUI hands a text input as a
//! replacement: the text `"\n"` at the selection, or nothing in the place of
//! the character before the caret. Written as they stand they would be a
//! bare line break and a bare deletion, without what the host does on Enter
//! and Backspace (continue a list, leave a heading, choose a completion,
//! submit a field). So a text input asks [`key_behind`] first, and gives the
//! key it names to its own key bindings.
//!
//! On macOS and Windows both arrive as keys, and a lone `"\n"` that arrives
//! as text (dictation's "new line") is text; there [`arrive_as_text`] is
//! off and nothing changes.

use std::cell::Cell;
use std::ops::Range;

/// A key the system sent as a text edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKey {
    /// Return.
    Enter,
    /// Delete, before the caret.
    Backspace,
}

impl TextKey {
    /// The key's name in GPUI's keystrokes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Backspace => "backspace",
        }
    }
}

/// Android's keyboards send a line break as text to a field of many lines,
/// and Delete as the deletion of what is before the caret, as UIKit does.
const BY_SYSTEM: bool = cfg!(any(target_os = "ios", target_os = "android"));

thread_local! {
    static AS_TEXT: Cell<bool> = const { Cell::new(BY_SYSTEM) };
}

/// Whether the system's keyboard sends its keys as text (iOS and Android).
pub fn arrive_as_text() -> bool {
    AS_TEXT.get()
}

/// Makes this thread's inputs take keys as iOS sends them, or as macOS and
/// Windows do: for a host's tests, which run on one of those.
pub fn set_arrive_as_text(on: bool) {
    AS_TEXT.set(on);
}

/// The key behind an edit the system asked for while nothing is being
/// composed; `None` when the edit is text (always, where keys arrive as
/// keys).
///
/// `replaced` is the range the edit names, `selection` the selected range
/// and `previous` where the cluster before the caret starts, all in the
/// input's own units.
pub fn key_behind(
    replaced: Option<&Range<usize>>,
    text: &str,
    selection: &Range<usize>,
    previous: usize,
) -> Option<TextKey> {
    if !arrive_as_text() {
        return None;
    }
    match (replaced, text) {
        (None, "\n") => Some(TextKey::Enter),
        (Some(range), "") if !range.is_empty() => {
            let deleted = if selection.is_empty() {
                previous..selection.end
            } else {
                selection.clone()
            };
            (*range == deleted).then_some(TextKey::Backspace)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_ios<T>(f: impl FnOnce() -> T) -> T {
        set_arrive_as_text(true);
        let result = f();
        set_arrive_as_text(BY_SYSTEM);
        result
    }

    #[test]
    fn a_lone_line_break_at_the_selection_is_return() {
        on_ios(|| {
            assert_eq!(key_behind(None, "\n", &(3..3), 2), Some(TextKey::Enter));
            assert_eq!(key_behind(None, "\n", &(1..3), 0), Some(TextKey::Enter));
            // A line break inside other text, or put in a named range, is text.
            assert_eq!(key_behind(None, "a\n", &(3..3), 2), None);
            assert_eq!(key_behind(Some(&(1..2)), "\n", &(3..3), 2), None);
        });
    }

    #[test]
    fn deleting_the_cluster_before_the_caret_or_the_selection_is_backspace() {
        on_ios(|| {
            let back = Some(TextKey::Backspace);
            assert_eq!(key_behind(Some(&(2..3)), "", &(3..3), 2), back);
            // A cluster of several code units.
            assert_eq!(key_behind(Some(&(1..3)), "", &(3..3), 1), back);
            assert_eq!(key_behind(Some(&(1..3)), "", &(1..3), 0), back);
            // Autocorrection taking a word back, or text elsewhere.
            assert_eq!(key_behind(Some(&(0..3)), "", &(3..3), 2), None);
            assert_eq!(key_behind(Some(&(0..1)), "", &(3..3), 2), None);
            assert_eq!(key_behind(Some(&(3..3)), "", &(3..3), 3), None);
            assert_eq!(key_behind(None, "", &(3..3), 2), None);
        });
    }

    #[test]
    fn where_keys_arrive_as_keys_every_edit_is_text() {
        if BY_SYSTEM {
            return;
        }
        assert_eq!(key_behind(None, "\n", &(3..3), 2), None);
        assert_eq!(key_behind(Some(&(2..3)), "", &(3..3), 2), None);
    }
}
