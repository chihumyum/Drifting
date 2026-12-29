//! The words an empty field shows.

use std::rc::Rc;

use gpui::{App, SharedString};

/// Words as they are, or asked for at every drawing: those follow the
/// language when it is changed under a field that stays open.
#[derive(Clone)]
pub enum Hint {
    Words(SharedString),
    Asked(Rc<dyn Fn(&App) -> SharedString>),
}

impl Hint {
    pub fn asked(words: impl Fn(&App) -> SharedString + 'static) -> Hint {
        Hint::Asked(Rc::new(words))
    }

    pub fn words(&self, cx: &App) -> SharedString {
        match self {
            Hint::Words(words) => words.clone(),
            Hint::Asked(words) => words(cx),
        }
    }
}

impl Default for Hint {
    fn default() -> Self {
        Hint::Words(SharedString::default())
    }
}

impl From<SharedString> for Hint {
    fn from(words: SharedString) -> Self {
        Hint::Words(words)
    }
}

impl From<String> for Hint {
    fn from(words: String) -> Self {
        Hint::Words(words.into())
    }
}

impl From<&'static str> for Hint {
    fn from(words: &'static str) -> Self {
        Hint::Words(words.into())
    }
}
