//! Text inputs: the single-line [`TextField`] (framed, or bare in the type of
//! the text around it) and the multi-line [`TextArea`] (bare, wrapping).
//! Their composition rules are `gpui-ime`'s [`LineComposer`], the same
//! crate the editor uses; [`ime`] adds grapheme boundaries and the call that
//! makes the system drop marked text.

pub mod area;
pub mod field;
mod hint;
pub mod ime;
mod menu;
mod takes;

use gpui::{FocusHandle, InteractiveElement};

pub use area::{AreaEvent, TextArea};
pub use field::{FieldEvent, TextField};
pub use gpui_ime::{Change, LineComposer};
pub use hint::Hint;
pub use ime::{
    Graphemes, set_discard_marked_text, set_pointer_press_in_flight, set_window_has_keyboard,
};
pub use takes::Takes;

/// Tab goes from one of `stops` to the next and ⇧Tab to the one before, round
/// and round, while one of them has the keyboard: the fields of a form, in
/// order. An input by itself lets Tab through and takes no tab character.
/// In a place Tab walks from end to end ([`crate::walk`]) a form is a part of
/// the way: its fields are stops there like everything else.
pub fn tab_through<E: InteractiveElement>(
    form: E,
    stops: impl IntoIterator<Item = FocusHandle>,
) -> E {
    if crate::walk::walked() {
        return form;
    }
    let stops: Vec<FocusHandle> = stops.into_iter().collect();
    form.on_key_down(move |event, window, cx| {
        let m = &event.keystroke.modifiers;
        if event.keystroke.key != "tab" || m.control || m.alt || m.platform || m.function {
            return;
        }
        let Some(at) = stops.iter().position(|stop| stop.is_focused(window)) else {
            return;
        };
        let step = if m.shift { stops.len() - 1 } else { 1 };
        window.focus(&stops[(at + step) % stops.len()], cx);
        cx.stop_propagation();
    })
}

/// Every input's key bindings (single- and multi-line, each in its own key
/// context).
pub fn bindings() -> Vec<gpui::KeyBinding> {
    field::bindings()
}
