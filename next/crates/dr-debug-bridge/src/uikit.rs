//! The system's keyboard on iOS (`keyboard.*`), driven from inside the app.
//!
//! No tool outside the simulator types on its software keyboard, but what
//! the keyboard does to an app is a protocol: UIKit calls `UITextInput` on
//! the first responder, which is the hidden view GPUI's iOS backend keeps
//! (`GPUITextInputView`). These methods send that view the very messages
//! UIKit sends (`insertText:`, `deleteBackward`,
//! `setMarkedText:selectedRange:`, `unmarkText`, the selection) and read
//! back what it answers (the text, the ranges, the caret's rectangle), so a
//! scenario goes through GPUI's backend and the app's own input handlers
//! exactly as a keystroke does. What the keyboard itself decides (its
//! candidates, autocorrection, the slide on the space bar) is not here.
//!
//! The messages must be sent with nothing of GPUI's borrowed, as UIKit does
//! from the run loop: [`call`] runs in the bridge's task, never inside an
//! update.

#[cfg(target_os = "ios")]
use dr_debug_protocol::BridgeError;
use dr_debug_protocol::wire::codes;
use gpui::AsyncApp;
use serde_json::Value;

use crate::methods::Out;
#[cfg(target_os = "ios")]
use crate::methods::bad;

/// `keyboard.<op>`.
#[cfg(target_os = "ios")]
pub async fn call(op: &str, p: &Value, cx: &mut AsyncApp) -> Out {
    use objc2::msg_send;
    use objc2_foundation::{NSRange, NSString};

    let view = ios::text_view()
        .ok_or_else(|| BridgeError::new(codes::NO_INPUT, "GPUI's text input view is not there"))?;
    let first: bool = unsafe { msg_send![&view, isFirstResponder] };
    if !first && op != "state" {
        return Err(BridgeError::new(
            codes::NO_INPUT,
            "no text field has the system's keyboard",
        ));
    }
    let text = || {
        p.get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("params.text: a string is needed"))
    };
    match op {
        "insert" => {
            let text = NSString::from_str(text()?);
            let _: () = unsafe { msg_send![&view, insertText: &*text] };
        }
        "delete" => {
            let _: () = unsafe { msg_send![&view, deleteBackward] };
        }
        "mark" => {
            let text = NSString::from_str(text()?);
            let caret = NSRange::new(text.length(), 0);
            let _: () = unsafe { msg_send![&view, setMarkedText: &*text, selectedRange: caret] };
        }
        "unmark" => {
            let _: () = unsafe { msg_send![&view, unmarkText] };
        }
        "select" => {
            let at = |key: &str| {
                p.get(key)
                    .and_then(Value::as_i64)
                    .and_then(|n| isize::try_from(n).ok())
                    .ok_or_else(|| bad(format!("params.{key}: a UTF-16 offset")))
            };
            ios::select(&view, at("start")?, at("end")?)?;
        }
        "state" => {}
        other => return Err(bad(format!("keyboard.{other}: no such method"))),
    }
    // What the edit put off (Return and Delete go through the key bindings)
    // has run by the next turn of the loop.
    cx.background_executor()
        .timer(std::time::Duration::from_millis(50))
        .await;
    Ok(ios::state(&view))
}

#[cfg(not(target_os = "ios"))]
pub async fn call(_: &str, _: &Value, _: &mut AsyncApp) -> Out {
    Err(dr_debug_protocol::BridgeError::new(
        codes::BAD_REQUEST,
        "keyboard.*: iOS only (macOS and Windows: input.key, input.type, input.mark)",
    ))
}

#[cfg(target_os = "ios")]
mod ios {
    use dr_debug_protocol::BridgeError;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{class, msg_send};
    use objc2_core_foundation::CGRect;
    use objc2_foundation::{NSArray, NSString};
    use serde_json::{Value, json};

    use crate::methods::bad;

    /// GPUI's hidden text view, in the app's window.
    pub fn text_view() -> Option<Retained<AnyObject>> {
        let class = AnyClass::get(c"GPUITextInputView")?;
        let mut views: Vec<Retained<AnyObject>> = unsafe {
            let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
            let windows: Retained<NSArray<AnyObject>> = msg_send![&app, windows];
            windows.to_vec()
        };
        while let Some(view) = views.pop() {
            let found: bool = unsafe { msg_send![&view, isKindOfClass: class] };
            if found {
                return Some(view);
            }
            let subviews: Retained<NSArray<AnyObject>> = unsafe { msg_send![&view, subviews] };
            views.extend(subviews.to_vec());
        }
        None
    }

    fn position(view: &AnyObject, offset: isize) -> Option<Retained<AnyObject>> {
        unsafe {
            let start: Retained<AnyObject> = msg_send![view, beginningOfDocument];
            msg_send![view, positionFromPosition: &*start, offset: offset]
        }
    }

    pub fn select(view: &AnyObject, start: isize, end: isize) -> Result<(), BridgeError> {
        let (Some(from), Some(to)) = (position(view, start), position(view, end)) else {
            return Err(bad("params.start, params.end: outside the text"));
        };
        unsafe {
            let range: Option<Retained<AnyObject>> =
                msg_send![view, textRangeFromPosition: &*from, toPosition: &*to];
            let _: () = msg_send![view, setSelectedTextRange: range.as_deref()];
        }
        Ok(())
    }

    /// A `UITextRange` as UTF-16 offsets from the document's start.
    fn offsets(view: &AnyObject, range: &AnyObject) -> [isize; 2] {
        unsafe {
            let zero: Retained<AnyObject> = msg_send![view, beginningOfDocument];
            let start: Retained<AnyObject> = msg_send![range, start];
            let end: Retained<AnyObject> = msg_send![range, end];
            [&start, &end].map(|at| msg_send![view, offsetFromPosition: &*zero, toPosition: &**at])
        }
    }

    fn rect(r: CGRect) -> Value {
        json!([r.origin.x, r.origin.y, r.size.width, r.size.height])
    }

    /// What UIKit sees: who has the keyboard, the document's length, the
    /// selection and the marked text with what they hold, the text of the
    /// caret's surroundings and the rectangles.
    pub fn state(view: &AnyObject) -> Value {
        let text_in = |range: &AnyObject| -> Option<String> {
            let text: Option<Retained<NSString>> = unsafe { msg_send![view, textInRange: range] };
            text.map(|t| t.to_string())
        };
        unsafe {
            let first: bool = msg_send![view, isFirstResponder];
            let selected: Option<Retained<AnyObject>> = msg_send![view, selectedTextRange];
            let marked: Option<Retained<AnyObject>> = msg_send![view, markedTextRange];
            let zero: Retained<AnyObject> = msg_send![view, beginningOfDocument];
            let last: Retained<AnyObject> = msg_send![view, endOfDocument];
            let length: isize = msg_send![view, offsetFromPosition: &*zero, toPosition: &*last];
            let caret = selected.as_ref().map(|range| {
                let end: Retained<AnyObject> = msg_send![range, end];
                let caret: CGRect = msg_send![view, caretRectForPosition: &*end];
                caret
            });
            let around = selected.as_ref().and_then(|range| {
                let [start, end] = offsets(view, range);
                let from = position(view, (start - 12).max(0))?;
                let to = position(view, (end + 12).min(length))?;
                let range: Option<Retained<AnyObject>> =
                    msg_send![view, textRangeFromPosition: &*from, toPosition: &*to];
                text_in(&*range?)
            });
            let first_rect = marked.as_ref().map(|range| {
                let first: CGRect = msg_send![view, firstRectForRange: &**range];
                first
            });
            json!({
                "hasKeyboard": first,
                "length": length,
                "selected": selected.as_ref().map(|r| offsets(view, r)),
                "selectedText": selected.as_ref().and_then(|r| text_in(r)),
                "marked": marked.as_ref().map(|r| offsets(view, r)),
                "markedText": marked.as_ref().and_then(|r| text_in(r)),
                "around": around,
                "caretRect": caret.map(rect),
                "markedRect": first_rect.map(rect),
            })
        }
    }
}
