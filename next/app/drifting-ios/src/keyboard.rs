//! The keyboard a field asks for.
//!
//! GPUI 0.3.0 tells UIKit that every text it edits wants the default
//! keyboard. What a field of ours takes it does carry, as the name of the
//! return key (`dr_ui::input::Takes`), and it asks UIKit to load the keyboard
//! again when that changes: on the way from a code to the body the figures go.
//! So its view's `keyboardType` is answered here; and its `textContentType`,
//! which it has not, so that a code that came by message or mail is offered
//! over the keyboard.

use std::sync::OnceLock;

use dr_shell::Workspace;
use dr_ui::input::Takes;
use gpui::App;
use objc2::runtime::{AnyClass, Imp, Sel};
use objc2::{ffi, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::{UIKeyboardType, UIReturnKeyType, UITextContentTypeOneTimeCode, UIView};

type KeyboardType = unsafe extern "C-unwind" fn(&UIView, Sel) -> UIKeyboardType;
type ContentType = unsafe extern "C-unwind" fn(&UIView, Sel) -> *const NSString;

/// GPUI's own `keyboardType`.
static GPUIS: OnceLock<KeyboardType> = OnceLock::new();

/// The class of GPUI's text view is there from the first window on.
pub fn init(cx: &mut App) {
    cx.observe_new(|_: &mut Workspace, _, _| {
        if GPUIS.get().is_none() {
            answer();
        }
    })
    .detach();
}

/// Before anything is written in.
fn answer() {
    let class = AnyClass::get(c"GPUITextInputView");
    let Some((class, method)) =
        class.and_then(|class| Some((class, class.instance_method(sel!(keyboardType))?)))
    else {
        log::warn!("GPUI's text view is not where it was; every field has the default keyboard");
        return;
    };
    // SAFETY: both have the signatures UIKit declares
    // (`- (UIKeyboardType)keyboardType`, `- (UITextContentType)textContentType`);
    // the one calls what it takes the place of, the other is added only if
    // the class has none, and answers with a constant of UIKit's or nothing.
    // The main thread runs them.
    unsafe {
        let ours: KeyboardType = keyboard_type;
        let theirs = method.set_implementation(std::mem::transmute::<KeyboardType, Imp>(ours));
        GPUIS
            .set(std::mem::transmute::<Imp, KeyboardType>(theirs))
            .ok();
        let ours: ContentType = content_type;
        let added = ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(textContentType),
            std::mem::transmute::<ContentType, Imp>(ours),
            c"@@:".as_ptr(),
        );
        if !added.as_bool() {
            log::warn!("GPUI's text view says what it takes by itself now");
        }
    }
}

/// What the text being edited takes, by the return key GPUI gives it.
fn takes(view: &UIView) -> Takes {
    // SAFETY: GPUI's view has the property; it is on the main thread.
    let key: UIReturnKeyType = unsafe { objc2::msg_send![view, returnKeyType] };
    match key {
        UIReturnKeyType::Go => Takes::Email,
        UIReturnKeyType::Done => Takes::Code,
        _ => Takes::Words,
    }
}

unsafe extern "C-unwind" fn keyboard_type(this: &UIView, sel: Sel) -> UIKeyboardType {
    match takes(this) {
        Takes::Email => UIKeyboardType::EmailAddress,
        Takes::Code => UIKeyboardType::ASCIICapableNumberPad,
        Takes::Words => match GPUIS.get() {
            // SAFETY: the method this one took the place of, called as it was.
            Some(theirs) => unsafe { theirs(this, sel) },
            None => UIKeyboardType::Default,
        },
    }
}

unsafe extern "C-unwind" fn content_type(this: &UIView, _: Sel) -> *const NSString {
    match takes(this) {
        // SAFETY: a constant of UIKit's.
        Takes::Code => unsafe { UITextContentTypeOneTimeCode },
        Takes::Email | Takes::Words => std::ptr::null(),
    }
}
