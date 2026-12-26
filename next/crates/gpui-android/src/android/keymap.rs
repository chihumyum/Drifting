//! Mapping from Android key events to GPUI keystrokes and modifiers.
//!
//! Key codes come from the NDK's `<android/keycodes.h>`, and meta-state flags
//! from `<android/input.h>`. The constants match `android.view.KeyEvent`.

use gpui::{Keystroke, Modifiers};

// ── Android meta-state flags (from <android/input.h>) ────────────────────────

/// Shift key is pressed.
pub(crate) const AMETA_SHIFT_ON: i32 = 0x01;
/// Alt key is pressed.
pub(crate) const AMETA_ALT_ON: i32 = 0x02;
/// Ctrl key is pressed.
pub(crate) const AMETA_CTRL_ON: i32 = 0x1000;
/// Meta (Windows/Command) key is pressed.
pub(crate) const AMETA_META_ON: i32 = 0x10000;
/// Caps Lock is on.
pub(crate) const AMETA_CAPS_LOCK_ON: i32 = 0x100000;
/// Function key is pressed.
pub(crate) const AMETA_FUNCTION_ON: i32 = 0x08;

// ── Android key codes (from <android/keycodes.h>) ────────────────────────────
// Only the subset GPUI maps is listed here.

pub(crate) const AKEYCODE_HOME: i32 = 3;
pub(crate) const AKEYCODE_BACK: i32 = 4;
pub(crate) const AKEYCODE_0: i32 = 7;
pub(crate) const AKEYCODE_1: i32 = 8;
pub(crate) const AKEYCODE_2: i32 = 9;
pub(crate) const AKEYCODE_3: i32 = 10;
pub(crate) const AKEYCODE_4: i32 = 11;
pub(crate) const AKEYCODE_5: i32 = 12;
pub(crate) const AKEYCODE_6: i32 = 13;
pub(crate) const AKEYCODE_7: i32 = 14;
pub(crate) const AKEYCODE_8: i32 = 15;
pub(crate) const AKEYCODE_9: i32 = 16;
pub(crate) const AKEYCODE_STAR: i32 = 17;
pub(crate) const AKEYCODE_POUND: i32 = 18;
pub(crate) const AKEYCODE_DPAD_UP: i32 = 19;
pub(crate) const AKEYCODE_DPAD_DOWN: i32 = 20;
pub(crate) const AKEYCODE_DPAD_LEFT: i32 = 21;
pub(crate) const AKEYCODE_DPAD_RIGHT: i32 = 22;
pub(crate) const AKEYCODE_DPAD_CENTER: i32 = 23;
pub(crate) const AKEYCODE_A: i32 = 29;
pub(crate) const AKEYCODE_B: i32 = 30;
pub(crate) const AKEYCODE_C: i32 = 31;
pub(crate) const AKEYCODE_D: i32 = 32;
pub(crate) const AKEYCODE_E: i32 = 33;
pub(crate) const AKEYCODE_F: i32 = 34;
pub(crate) const AKEYCODE_G: i32 = 35;
pub(crate) const AKEYCODE_H: i32 = 36;
pub(crate) const AKEYCODE_I: i32 = 37;
pub(crate) const AKEYCODE_J: i32 = 38;
pub(crate) const AKEYCODE_K: i32 = 39;
pub(crate) const AKEYCODE_L: i32 = 40;
pub(crate) const AKEYCODE_M: i32 = 41;
pub(crate) const AKEYCODE_N: i32 = 42;
pub(crate) const AKEYCODE_O: i32 = 43;
pub(crate) const AKEYCODE_P: i32 = 44;
pub(crate) const AKEYCODE_Q: i32 = 45;
pub(crate) const AKEYCODE_R: i32 = 46;
pub(crate) const AKEYCODE_S: i32 = 47;
pub(crate) const AKEYCODE_T: i32 = 48;
pub(crate) const AKEYCODE_U: i32 = 49;
pub(crate) const AKEYCODE_V: i32 = 50;
pub(crate) const AKEYCODE_W: i32 = 51;
pub(crate) const AKEYCODE_X: i32 = 52;
pub(crate) const AKEYCODE_Y: i32 = 53;
pub(crate) const AKEYCODE_Z: i32 = 54;
pub(crate) const AKEYCODE_COMMA: i32 = 55;
pub(crate) const AKEYCODE_PERIOD: i32 = 56;
pub(crate) const AKEYCODE_ALT_LEFT: i32 = 57;
pub(crate) const AKEYCODE_ALT_RIGHT: i32 = 58;
pub(crate) const AKEYCODE_SHIFT_LEFT: i32 = 59;
pub(crate) const AKEYCODE_SHIFT_RIGHT: i32 = 60;
pub(crate) const AKEYCODE_TAB: i32 = 61;
pub(crate) const AKEYCODE_SPACE: i32 = 62;
pub(crate) const AKEYCODE_ENTER: i32 = 66;
pub(crate) const AKEYCODE_DEL: i32 = 67; // Backspace
pub(crate) const AKEYCODE_GRAVE: i32 = 68;
pub(crate) const AKEYCODE_MINUS: i32 = 69;
pub(crate) const AKEYCODE_EQUALS: i32 = 70;
pub(crate) const AKEYCODE_LEFT_BRACKET: i32 = 71;
pub(crate) const AKEYCODE_RIGHT_BRACKET: i32 = 72;
pub(crate) const AKEYCODE_BACKSLASH: i32 = 73;
pub(crate) const AKEYCODE_SEMICOLON: i32 = 74;
pub(crate) const AKEYCODE_APOSTROPHE: i32 = 75;
pub(crate) const AKEYCODE_SLASH: i32 = 76;
pub(crate) const AKEYCODE_AT: i32 = 77;
pub(crate) const AKEYCODE_ESCAPE: i32 = 111;
pub(crate) const AKEYCODE_FORWARD_DEL: i32 = 112; // Delete
pub(crate) const AKEYCODE_CTRL_LEFT: i32 = 113;
pub(crate) const AKEYCODE_CTRL_RIGHT: i32 = 114;
pub(crate) const AKEYCODE_CAPS_LOCK: i32 = 115;
pub(crate) const AKEYCODE_SCROLL_LOCK: i32 = 116;
pub(crate) const AKEYCODE_META_LEFT: i32 = 117;
pub(crate) const AKEYCODE_META_RIGHT: i32 = 118;
pub(crate) const AKEYCODE_FUNCTION: i32 = 119;
pub(crate) const AKEYCODE_SYSRQ: i32 = 120;
pub(crate) const AKEYCODE_BREAK: i32 = 121;
pub(crate) const AKEYCODE_MOVE_HOME: i32 = 122;
pub(crate) const AKEYCODE_MOVE_END: i32 = 123;
pub(crate) const AKEYCODE_INSERT: i32 = 124;
pub(crate) const AKEYCODE_PAGE_UP: i32 = 92;
pub(crate) const AKEYCODE_PAGE_DOWN: i32 = 93;
pub(crate) const AKEYCODE_F1: i32 = 131;
pub(crate) const AKEYCODE_F2: i32 = 132;
pub(crate) const AKEYCODE_F3: i32 = 133;
pub(crate) const AKEYCODE_F4: i32 = 134;
pub(crate) const AKEYCODE_F5: i32 = 135;
pub(crate) const AKEYCODE_F6: i32 = 136;
pub(crate) const AKEYCODE_F7: i32 = 137;
pub(crate) const AKEYCODE_F8: i32 = 138;
pub(crate) const AKEYCODE_F9: i32 = 139;
pub(crate) const AKEYCODE_F10: i32 = 140;
pub(crate) const AKEYCODE_F11: i32 = 141;
pub(crate) const AKEYCODE_F12: i32 = 142;
pub(crate) const AKEYCODE_NUM_LOCK: i32 = 143;
pub(crate) const AKEYCODE_NUMPAD_0: i32 = 144;
pub(crate) const AKEYCODE_NUMPAD_1: i32 = 145;
pub(crate) const AKEYCODE_NUMPAD_2: i32 = 146;
pub(crate) const AKEYCODE_NUMPAD_3: i32 = 147;
pub(crate) const AKEYCODE_NUMPAD_4: i32 = 148;
pub(crate) const AKEYCODE_NUMPAD_5: i32 = 149;
pub(crate) const AKEYCODE_NUMPAD_6: i32 = 150;
pub(crate) const AKEYCODE_NUMPAD_7: i32 = 151;
pub(crate) const AKEYCODE_NUMPAD_8: i32 = 152;
pub(crate) const AKEYCODE_NUMPAD_9: i32 = 153;
pub(crate) const AKEYCODE_NUMPAD_DIVIDE: i32 = 154;
pub(crate) const AKEYCODE_NUMPAD_MULTIPLY: i32 = 155;
pub(crate) const AKEYCODE_NUMPAD_SUBTRACT: i32 = 156;
pub(crate) const AKEYCODE_NUMPAD_ADD: i32 = 157;
pub(crate) const AKEYCODE_NUMPAD_DOT: i32 = 158;
pub(crate) const AKEYCODE_NUMPAD_ENTER: i32 = 160;
pub(crate) const AKEYCODE_VOLUME_UP: i32 = 24;
pub(crate) const AKEYCODE_VOLUME_DOWN: i32 = 25;
pub(crate) const AKEYCODE_VOLUME_MUTE: i32 = 164;
pub(crate) const AKEYCODE_MENU: i32 = 82;

// ── Android key actions ──────────────────────────────────────────────────────

/// `AKEY_EVENT_ACTION_DOWN`
pub(crate) const AKEY_EVENT_ACTION_DOWN: i32 = 0;
/// `AKEY_EVENT_ACTION_UP`
pub(crate) const AKEY_EVENT_ACTION_UP: i32 = 1;

// ── Conversion helpers ───────────────────────────────────────────────────────

/// Converts an Android `meta_state` bitmask to GPUI [`Modifiers`].
pub(crate) fn android_meta_to_modifiers(meta_state: i32) -> Modifiers {
    Modifiers {
        control: meta_state & AMETA_CTRL_ON != 0,
        alt: meta_state & AMETA_ALT_ON != 0,
        shift: meta_state & AMETA_SHIFT_ON != 0,
        platform: meta_state & AMETA_META_ON != 0,
        function: meta_state & AMETA_FUNCTION_ON != 0,
    }
}

/// Reports whether Caps Lock is active in a meta-state bitmask.
pub(crate) fn android_meta_caps_lock(meta_state: i32) -> bool {
    meta_state & AMETA_CAPS_LOCK_ON != 0
}

/// Converts an Android key code to a GPUI key name.
///
/// Returns `None` for key codes that have no GPUI key, such as pure modifier
/// keys and volume buttons.
pub(crate) fn android_keycode_to_key(key_code: i32) -> Option<String> {
    let key = match key_code {
        // Letters
        AKEYCODE_A => "a",
        AKEYCODE_B => "b",
        AKEYCODE_C => "c",
        AKEYCODE_D => "d",
        AKEYCODE_E => "e",
        AKEYCODE_F => "f",
        AKEYCODE_G => "g",
        AKEYCODE_H => "h",
        AKEYCODE_I => "i",
        AKEYCODE_J => "j",
        AKEYCODE_K => "k",
        AKEYCODE_L => "l",
        AKEYCODE_M => "m",
        AKEYCODE_N => "n",
        AKEYCODE_O => "o",
        AKEYCODE_P => "p",
        AKEYCODE_Q => "q",
        AKEYCODE_R => "r",
        AKEYCODE_S => "s",
        AKEYCODE_T => "t",
        AKEYCODE_U => "u",
        AKEYCODE_V => "v",
        AKEYCODE_W => "w",
        AKEYCODE_X => "x",
        AKEYCODE_Y => "y",
        AKEYCODE_Z => "z",

        // Number row
        AKEYCODE_0 => "0",
        AKEYCODE_1 => "1",
        AKEYCODE_2 => "2",
        AKEYCODE_3 => "3",
        AKEYCODE_4 => "4",
        AKEYCODE_5 => "5",
        AKEYCODE_6 => "6",
        AKEYCODE_7 => "7",
        AKEYCODE_8 => "8",
        AKEYCODE_9 => "9",

        // Punctuation and symbols
        AKEYCODE_COMMA => ",",
        AKEYCODE_PERIOD => ".",
        AKEYCODE_SPACE => " ",
        AKEYCODE_GRAVE => "`",
        AKEYCODE_MINUS => "-",
        AKEYCODE_EQUALS => "=",
        AKEYCODE_LEFT_BRACKET => "[",
        AKEYCODE_RIGHT_BRACKET => "]",
        AKEYCODE_BACKSLASH => "\\",
        AKEYCODE_SEMICOLON => ";",
        AKEYCODE_APOSTROPHE => "'",
        AKEYCODE_SLASH => "/",
        AKEYCODE_AT => "@",
        AKEYCODE_STAR => "*",
        AKEYCODE_POUND => "#",

        // Navigation
        AKEYCODE_ENTER => "enter",
        AKEYCODE_ESCAPE => "escape",
        AKEYCODE_DEL => "backspace",
        AKEYCODE_FORWARD_DEL => "delete",
        AKEYCODE_TAB => "tab",
        AKEYCODE_DPAD_UP => "up",
        AKEYCODE_DPAD_DOWN => "down",
        AKEYCODE_DPAD_LEFT => "left",
        AKEYCODE_DPAD_RIGHT => "right",
        AKEYCODE_DPAD_CENTER => "enter",
        AKEYCODE_MOVE_HOME => "home",
        AKEYCODE_MOVE_END => "end",
        AKEYCODE_INSERT => "insert",
        AKEYCODE_PAGE_UP => "pageup",
        AKEYCODE_PAGE_DOWN => "pagedown",

        // Function keys
        AKEYCODE_F1 => "f1",
        AKEYCODE_F2 => "f2",
        AKEYCODE_F3 => "f3",
        AKEYCODE_F4 => "f4",
        AKEYCODE_F5 => "f5",
        AKEYCODE_F6 => "f6",
        AKEYCODE_F7 => "f7",
        AKEYCODE_F8 => "f8",
        AKEYCODE_F9 => "f9",
        AKEYCODE_F10 => "f10",
        AKEYCODE_F11 => "f11",
        AKEYCODE_F12 => "f12",

        // Numpad
        AKEYCODE_NUMPAD_0 => "0",
        AKEYCODE_NUMPAD_1 => "1",
        AKEYCODE_NUMPAD_2 => "2",
        AKEYCODE_NUMPAD_3 => "3",
        AKEYCODE_NUMPAD_4 => "4",
        AKEYCODE_NUMPAD_5 => "5",
        AKEYCODE_NUMPAD_6 => "6",
        AKEYCODE_NUMPAD_7 => "7",
        AKEYCODE_NUMPAD_8 => "8",
        AKEYCODE_NUMPAD_9 => "9",
        AKEYCODE_NUMPAD_DIVIDE => "/",
        AKEYCODE_NUMPAD_MULTIPLY => "*",
        AKEYCODE_NUMPAD_SUBTRACT => "-",
        AKEYCODE_NUMPAD_ADD => "+",
        AKEYCODE_NUMPAD_DOT => ".",
        AKEYCODE_NUMPAD_ENTER => "enter",

        // Menu key (context menu on some keyboards)
        AKEYCODE_MENU => "menu",
        // Modifier keys, volume keys and system keys have no GPUI key. The back
        // key is the system's: the window routes it to the back action.
        AKEYCODE_SHIFT_LEFT | AKEYCODE_SHIFT_RIGHT | AKEYCODE_CTRL_LEFT | AKEYCODE_CTRL_RIGHT
        | AKEYCODE_ALT_LEFT | AKEYCODE_ALT_RIGHT | AKEYCODE_META_LEFT | AKEYCODE_META_RIGHT
        | AKEYCODE_FUNCTION | AKEYCODE_CAPS_LOCK | AKEYCODE_NUM_LOCK | AKEYCODE_SCROLL_LOCK
        | AKEYCODE_VOLUME_UP | AKEYCODE_VOLUME_DOWN | AKEYCODE_VOLUME_MUTE | AKEYCODE_HOME
        | AKEYCODE_BACK | AKEYCODE_SYSRQ | AKEYCODE_BREAK => return None,

        // Unknown or unmapped
        _ => return None,
    };

    Some(key.to_string())
}

/// The text a key types from the character the system gave it. Control characters
/// and DEL type no text, so Enter, Tab, Backspace and Escape have none, as the
/// Linux backends give them.
fn typed_character(unicode_char: u32) -> Option<String> {
    let character = char::from_u32(unicode_char)?;
    (character >= ' ' && character != '\u{7f}').then(|| character.to_string())
}

/// Builds a GPUI [`Keystroke`] from an Android key event.
///
/// Returns `None` if the key code has no GPUI key, such as modifier-only keys.
///
/// `unicode_char` is the character the key produced, from
/// `AKeyEvent_getUnicodeChar`. Pass `0` if there is none.
pub(crate) fn android_key_to_keystroke(
    key_code: i32,
    meta_state: i32,
    unicode_char: u32,
) -> Option<Keystroke> {
    let key = android_keycode_to_key(key_code)?;
    let modifiers = android_meta_to_modifiers(meta_state);

    // A Ctrl or Meta chord types no text: Ctrl makes the key a command, and the
    // Linux backends type no text for its control characters. Alt keeps the
    // character the system gave, as the Linux backends keep it, so Alt+c types c.
    let key_char = if modifiers.control || modifiers.platform {
        None
    } else if unicode_char != 0 {
        typed_character(unicode_char)
    } else if key.len() == 1 {
        // For single-character keys, derive the character from the key name,
        // applying shift to letters.
        let ch = key.chars().next().unwrap();
        if modifiers.shift && ch.is_ascii_alphabetic() {
            Some(ch.to_ascii_uppercase().to_string())
        } else {
            Some(key.clone())
        }
    } else {
        None
    };

    Some(Keystroke {
        modifiers,
        key,
        key_char,
    })
}

/// The keyboard layout of an Android input device.
#[derive(Clone, Debug)]
pub(crate) struct AndroidKeyboardLayout {
    name: String,
}

impl AndroidKeyboardLayout {
    /// Creates a layout with the given name.
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl gpui::PlatformKeyboardLayout for AndroidKeyboardLayout {
    fn id(&self) -> &str {
        &self.name
    }

    fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_to_modifiers_none() {
        let m = android_meta_to_modifiers(0);
        assert!(!m.control);
        assert!(!m.alt);
        assert!(!m.shift);
        assert!(!m.platform);
        assert!(!m.function);
    }

    #[test]
    fn meta_to_modifiers_ctrl_shift() {
        let m = android_meta_to_modifiers(AMETA_CTRL_ON | AMETA_SHIFT_ON);
        assert!(m.control);
        assert!(m.shift);
        assert!(!m.alt);
        assert!(!m.platform);
    }

    #[test]
    fn meta_to_modifiers_all() {
        let m = android_meta_to_modifiers(
            AMETA_CTRL_ON | AMETA_ALT_ON | AMETA_SHIFT_ON | AMETA_META_ON | AMETA_FUNCTION_ON,
        );
        assert!(m.control);
        assert!(m.alt);
        assert!(m.shift);
        assert!(m.platform);
        assert!(m.function);
    }

    #[test]
    fn caps_lock_detection() {
        assert!(!android_meta_caps_lock(0));
        assert!(android_meta_caps_lock(AMETA_CAPS_LOCK_ON));
        assert!(android_meta_caps_lock(AMETA_CAPS_LOCK_ON | AMETA_SHIFT_ON));
    }

    #[test]
    fn letter_keycodes() {
        assert_eq!(android_keycode_to_key(AKEYCODE_A), Some("a".to_string()));
        assert_eq!(android_keycode_to_key(AKEYCODE_Z), Some("z".to_string()));
    }

    #[test]
    fn number_keycodes() {
        assert_eq!(android_keycode_to_key(AKEYCODE_0), Some("0".to_string()));
        assert_eq!(android_keycode_to_key(AKEYCODE_9), Some("9".to_string()));
    }

    #[test]
    fn special_keycodes() {
        assert_eq!(
            android_keycode_to_key(AKEYCODE_ENTER),
            Some("enter".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_DEL),
            Some("backspace".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_ESCAPE),
            Some("escape".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_TAB),
            Some("tab".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_SPACE),
            Some(" ".to_string())
        );
    }

    #[test]
    fn arrow_keycodes() {
        assert_eq!(
            android_keycode_to_key(AKEYCODE_DPAD_UP),
            Some("up".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_DPAD_DOWN),
            Some("down".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_DPAD_LEFT),
            Some("left".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_DPAD_RIGHT),
            Some("right".to_string())
        );
    }

    #[test]
    fn function_keycodes() {
        assert_eq!(android_keycode_to_key(AKEYCODE_F1), Some("f1".to_string()));
        assert_eq!(
            android_keycode_to_key(AKEYCODE_F12),
            Some("f12".to_string())
        );
    }

    #[test]
    fn modifier_keys_are_ignored() {
        assert_eq!(android_keycode_to_key(AKEYCODE_SHIFT_LEFT), None);
        assert_eq!(android_keycode_to_key(AKEYCODE_CTRL_LEFT), None);
        assert_eq!(android_keycode_to_key(AKEYCODE_ALT_LEFT), None);
        assert_eq!(android_keycode_to_key(AKEYCODE_META_LEFT), None);
        assert_eq!(android_keycode_to_key(AKEYCODE_CAPS_LOCK), None);
    }

    #[test]
    fn volume_keys_are_ignored() {
        assert_eq!(android_keycode_to_key(AKEYCODE_VOLUME_UP), None);
        assert_eq!(android_keycode_to_key(AKEYCODE_VOLUME_DOWN), None);
        assert_eq!(android_keycode_to_key(AKEYCODE_VOLUME_MUTE), None);
    }

    #[test]
    fn unknown_keycode_is_none() {
        assert_eq!(android_keycode_to_key(99999), None);
        assert_eq!(android_keycode_to_key(0), None);
    }

    #[test]
    fn back_button_has_no_gpui_key() {
        assert_eq!(android_keycode_to_key(AKEYCODE_BACK), None);
        assert_eq!(android_key_to_keystroke(AKEYCODE_BACK, 0, 0), None);
    }

    #[test]
    fn keystroke_from_key_event() {
        let ks = android_key_to_keystroke(AKEYCODE_A, 0, 0).unwrap();
        assert_eq!(ks.key, "a");
        assert_eq!(ks.key_char, Some("a".to_string()));
        assert!(!ks.modifiers.shift);
    }

    #[test]
    fn keystroke_with_shift() {
        let ks = android_key_to_keystroke(AKEYCODE_A, AMETA_SHIFT_ON, 'A' as u32).unwrap();
        assert_eq!(ks.key, "a");
        assert_eq!(ks.key_char, Some("A".to_string()));
        assert!(ks.modifiers.shift);
    }

    #[test]
    fn keystroke_ctrl_c() {
        let ks = android_key_to_keystroke(AKEYCODE_C, AMETA_CTRL_ON, 0).unwrap();
        assert_eq!(ks.key, "c");
        assert!(ks.modifiers.control);
        // A chord types no text, so the key name is not used as the character.
        assert_eq!(ks.key_char, None);
    }

    #[test]
    fn ctrl_chord_with_a_character_types_no_text() {
        // The system can report 'c' for Ctrl+C. A Ctrl chord still types nothing.
        let ks = android_key_to_keystroke(AKEYCODE_C, AMETA_CTRL_ON, 'c' as u32).unwrap();
        assert_eq!(ks.key, "c");
        assert!(ks.modifiers.control);
        assert_eq!(ks.key_char, None);
    }

    #[test]
    fn meta_chord_with_a_character_types_no_text() {
        let ks = android_key_to_keystroke(AKEYCODE_C, AMETA_META_ON, 'c' as u32).unwrap();
        assert!(ks.modifiers.platform);
        assert_eq!(ks.key_char, None);
    }

    #[test]
    fn alt_chord_keeps_the_character_as_linux_does() {
        let ks = android_key_to_keystroke(AKEYCODE_C, AMETA_ALT_ON, 'c' as u32).unwrap();
        assert!(ks.modifiers.alt);
        assert_eq!(ks.key_char.as_deref(), Some("c"));
    }

    #[test]
    fn keystroke_enter() {
        let ks = android_key_to_keystroke(AKEYCODE_ENTER, 0, 0).unwrap();
        assert_eq!(ks.key, "enter");
        assert_eq!(ks.key_char, None);
    }

    #[test]
    fn control_characters_type_no_text() {
        // A control character from the system types no text, so the key has no
        // key_char, as on the Linux backends.
        for (key_code, unicode_char) in [
            (AKEYCODE_ENTER, '\n'),
            (AKEYCODE_NUMPAD_ENTER, '\n'),
            (AKEYCODE_TAB, '\t'),
            (AKEYCODE_DEL, '\u{8}'),
            (AKEYCODE_DEL, '\u{7f}'),
            (AKEYCODE_ESCAPE, '\u{1b}'),
        ] {
            let ks = android_key_to_keystroke(key_code, 0, unicode_char as u32).unwrap();
            assert_eq!(ks.key_char, None, "key {key_code} with {unicode_char:?}");
        }
    }

    #[test]
    fn keys_without_a_system_character_type_no_text() {
        for key_code in [AKEYCODE_ENTER, AKEYCODE_TAB, AKEYCODE_DEL, AKEYCODE_ESCAPE] {
            let ks = android_key_to_keystroke(key_code, 0, 0).unwrap();
            assert_eq!(ks.key_char, None, "key {key_code}");
        }
    }

    #[test]
    fn space_types_a_space() {
        let from_system = android_key_to_keystroke(AKEYCODE_SPACE, 0, ' ' as u32).unwrap();
        assert_eq!(from_system.key_char.as_deref(), Some(" "));
        let from_name = android_key_to_keystroke(AKEYCODE_SPACE, 0, 0).unwrap();
        assert_eq!(from_name.key_char.as_deref(), Some(" "));
    }

    #[test]
    fn keystroke_with_unicode_char() {
        // A key that produces 'é'.
        let ks = android_key_to_keystroke(AKEYCODE_E, 0, 'é' as u32).unwrap();
        assert_eq!(ks.key, "e");
        assert_eq!(ks.key_char, Some("é".to_string()));
    }

    #[test]
    fn keystroke_modifier_only_returns_none() {
        assert!(android_key_to_keystroke(AKEYCODE_SHIFT_LEFT, AMETA_SHIFT_ON, 0).is_none());
        assert!(android_key_to_keystroke(AKEYCODE_CTRL_LEFT, AMETA_CTRL_ON, 0).is_none());
    }

    #[test]
    fn keyboard_layout_name() {
        let layout = AndroidKeyboardLayout::new("en-US");
        assert_eq!(gpui::PlatformKeyboardLayout::id(&layout), "en-US");
        assert_eq!(gpui::PlatformKeyboardLayout::name(&layout), "en-US");
    }

    #[test]
    fn numpad_keycodes() {
        assert_eq!(
            android_keycode_to_key(AKEYCODE_NUMPAD_0),
            Some("0".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_NUMPAD_ENTER),
            Some("enter".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_NUMPAD_ADD),
            Some("+".to_string())
        );
    }

    #[test]
    fn punctuation_keycodes() {
        assert_eq!(
            android_keycode_to_key(AKEYCODE_COMMA),
            Some(",".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_SEMICOLON),
            Some(";".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_APOSTROPHE),
            Some("'".to_string())
        );
        assert_eq!(
            android_keycode_to_key(AKEYCODE_BACKSLASH),
            Some("\\".to_string())
        );
    }
}
