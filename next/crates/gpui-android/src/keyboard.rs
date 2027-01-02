//! Which of the system's keyboards a text input is given.
//!
//! GPUI 0.3.0's [`TextInputConfiguration`] has no kinds of keyboard, so to
//! upstream every input is plain text. An app that knows more of its inputs
//! says so once, before it opens a window ([`choose_keyboards`]): it is asked
//! with the configuration of the input that has the focus, each time that
//! changes.

use std::sync::OnceLock;

use gpui::TextInputConfiguration;

/// `EditorInfo.inputType`, with the values of the Android SDK.
const TYPE_CLASS_NUMBER: i32 = 0x0000_0002;
const TYPE_TEXT_VARIATION_EMAIL_ADDRESS: i32 = 0x0000_0020;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keyboard {
    #[default]
    Text,
    /// With an `@` at hand.
    Email,
    /// Figures alone.
    Number,
}

type Choose = fn(&TextInputConfiguration) -> Keyboard;

static CHOOSE: OnceLock<Choose> = OnceLock::new();

pub fn choose_keyboards(by: Choose) {
    CHOOSE.set(by).ok();
}

/// The input type of an input that is `text` as plain text.
pub(crate) fn input_type(configuration: &TextInputConfiguration, text: i32) -> i32 {
    let chosen = CHOOSE.get().map(|choose| choose(configuration));
    of(chosen.unwrap_or_default(), text)
}

fn of(keyboard: Keyboard, text: i32) -> i32 {
    match keyboard {
        Keyboard::Text => text,
        Keyboard::Email => text | TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
        // Nothing text is asked about (capitals, suggestions) is for figures.
        Keyboard::Number => TYPE_CLASS_NUMBER,
    }
}

#[cfg(test)]
mod tests {
    use gpui::TextInputAction;

    use super::*;

    #[test]
    fn an_address_is_text_and_figures_are_not() {
        let text = 0x0008_0001; // text, no suggestions
        assert_eq!(of(Keyboard::Text, text), text);
        assert_eq!(of(Keyboard::Email, text), 0x0008_0021);
        assert_eq!(of(Keyboard::Number, text), TYPE_CLASS_NUMBER);
        // Nobody asked for more: plain text, as upstream has it.
        assert_eq!(input_type(&TextInputConfiguration::default(), text), text);
        // The app says which input takes figures.
        choose_keyboards(|said| match said.input_action {
            TextInputAction::Done => Keyboard::Number,
            _ => Keyboard::Text,
        });
        let mut said = TextInputConfiguration::default();
        assert_eq!(input_type(&said, text), text);
        said.input_action = TextInputAction::Done;
        assert_eq!(input_type(&said, text), TYPE_CLASS_NUMBER);
    }
}
