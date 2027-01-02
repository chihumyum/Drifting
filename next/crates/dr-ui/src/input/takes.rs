//! What a field takes, for the keyboard a phone brings up for it.

use gpui::{TextInputAction, TextInputConfiguration};

/// An address has a keyboard with its `@`, a code one with figures alone.
///
/// GPUI 0.3.0 has no such thing to say to the system: to it every field is
/// plain text. What it does pass on is the [`TextInputConfiguration`] of the
/// field that has the keyboard, each time that changes, and the system is
/// asked for the keyboard anew. So what the field takes goes along in there,
/// as the action its return key names: nothing else here names one (a body,
/// a comment, a note to the Agent are plain text, whatever was there before
/// them). The phones' shells read it back with [`Takes::of`]; on a computer
/// nobody does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Takes {
    #[default]
    Words,
    /// An email address.
    Email,
    /// The figures of a code sent by mail.
    Code,
}

impl Takes {
    pub fn configuration(self) -> TextInputConfiguration {
        TextInputConfiguration {
            input_action: match self {
                Takes::Words => TextInputAction::Unspecified,
                Takes::Email => TextInputAction::Go,
                Takes::Code => TextInputAction::Done,
            },
            ..Default::default()
        }
    }

    /// What the text that `said` takes.
    pub fn of(said: &TextInputConfiguration) -> Takes {
        [Takes::Email, Takes::Code]
            .into_iter()
            .find(|takes| takes.configuration().input_action == said.input_action)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_field_takes_is_read_back_from_what_it_tells_the_system() {
        for takes in [Takes::Words, Takes::Email, Takes::Code] {
            assert_eq!(Takes::of(&takes.configuration()), takes);
        }
        // The body, which starts its sentences with a capital, is words too.
        let body = TextInputConfiguration {
            autocapitalize: gpui::Autocapitalize::Sentences,
            ..Default::default()
        };
        assert_eq!(Takes::of(&body), Takes::Words);
        // Plain text says what it always did.
        assert_eq!(
            Takes::Words.configuration(),
            TextInputConfiguration::default()
        );
    }
}
