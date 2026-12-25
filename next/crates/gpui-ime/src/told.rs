//! What the system's keyboard knows of the text.
//!
//! UIKit's keyboard keeps its own idea of the input it types into: the
//! composition it is building, the words around the caret for its
//! suggestions. It reads them again only when told that the text or the
//! selection changed other than by its own typing. Untold, it goes on from
//! what it remembers: after a tap that ended half-typed pinyin, the next key
//! brings the dropped letters back at the new caret.
//!
//! An input keeps one [`Told`] of its own state (text, selection, marked
//! text): [`Told::typed`] after each edit the keyboard asked for,
//! [`Told::shown`] with each frame, which answers whether the system has to
//! be told. macOS and Windows ask the input for every key instead
//! ([`crate::keys::arrive_as_text`] is off there), so an input skips it.

/// The state of an input the keyboard last knew.
#[derive(Clone, Debug)]
pub struct Told<S> {
    state: Option<S>,
    news: usize,
}

impl<S> Default for Told<S> {
    fn default() -> Told<S> {
        Told {
            state: None,
            news: 0,
        }
    }
}

impl<S: PartialEq> Told<S> {
    /// An edit the keyboard asked for took the input from `before` to
    /// `after`: the keyboard knows it, unless it was behind already.
    pub fn typed(&mut self, before: &S, after: S) {
        if self.state.as_ref().is_none_or(|told| told == before) {
            self.state = Some(after);
        }
    }

    /// The input is on screen as `now`. Returns whether that is news to the
    /// keyboard; it is taken as told from here on. The first state never is:
    /// the system reads an input that gains the focus.
    pub fn shown(&mut self, now: S) -> bool {
        let news = self.state.as_ref().is_some_and(|told| *told != now);
        self.state = Some(now);
        self.news += usize::from(news);
        news
    }

    /// How often there was news, for a host's tests: GPUI's test platform
    /// keeps what the system was told to itself.
    pub fn news(&self) -> usize {
        self.news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_the_keyboard_did_not_make_are_news() {
        let mut told = Told::default();
        assert!(!told.shown("a"));
        told.typed(&"a", "ab");
        assert!(!told.shown("ab"));
        assert!(told.shown("x"), "the app changed the text");
        assert!(!told.shown("x"), "told once");
    }

    #[test]
    fn typing_after_an_untold_change_leaves_it_news() {
        let mut told = Told::default();
        told.shown("a");
        // The app wrote "x", and a key came before the next frame.
        told.typed(&"x", "xy");
        assert!(told.shown("xy"));
    }
}
