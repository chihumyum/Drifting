//! JNI access to the activity.
//!
//! The helpers attach the calling thread to the JVM and give the closure the
//! environment and the activity. A call that fails leaves its Java exception
//! pending, so the helpers describe it to logcat and clear it before the error
//! is returned.

use super::{
    application,
    insets::{self, RawInsets},
    text_input,
};
use android_activity::AndroidApp;
use anyhow::{Context as _, Result};
use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JClass, JIntArray, JObject, JString, JValue},
    strings::JNIStr,
};
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};

/// Whether the activity declares the natives of `GpuiActivity`. Set by
/// [`register_activity_natives`]. The calls to the activity do nothing without
/// them, so a plain `NativeActivity` runs without insets and a keyboard.
static ACTIVITY_HAS_NATIVES: AtomicBool = AtomicBool::new(false);

/// Runs `f` on the calling thread with an attached JNI environment and the
/// activity object.
///
/// # Errors
///
/// Fails if [`super::init`] has not been called, or if `f` returns a JNI error.
pub(super) fn with_activity<T>(
    f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T> {
    let app = application::app().context("the Android app has not been initialized")?;
    // SAFETY: the pointer is the process's JavaVM, which lives as long as the process.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: `activity_as_ptr` is the activity's JNI global reference. Its
        // documentation says it is valid until the `AndroidApp` is dropped. `app`
        // is a clone that lives for this whole call, so the reference is valid for
        // the closure. `JObject` never deletes the reference, so wrapping it does
        // not free it.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        f(env, &activity).map_err(|error| {
            clear_exception(env);
            anyhow::Error::new(error)
        })
    })
}

/// The character that a key produces with `meta_state`, from
/// `KeyEvent.getUnicodeChar`. Zero when the key produces none or the call
/// fails. `action` is the `AKEY_EVENT_ACTION_*` of the event.
pub(super) fn key_unicode_char(key_code: i32, action: i32, meta_state: i32) -> u32 {
    let produced = with_activity(|env, _activity| {
        let event = env.new_object(
            jni_str!("android/view/KeyEvent"),
            jni_sig!("(II)V"),
            &[JValue::Int(action), JValue::Int(key_code)],
        )?;
        env.call_method(
            &event,
            jni_str!("getUnicodeChar"),
            jni_sig!("(I)I"),
            &[JValue::Int(meta_state)],
        )?
        .i()
    });
    match produced {
        Ok(character) => u32::try_from(character).unwrap_or(0),
        Err(error) => {
            log::debug!("no unicode character for key {key_code}: {error:#}");
            0
        }
    }
}

/// Copies a Java string into a Rust string.
pub(super) fn java_string(env: &mut Env<'_>, value: JObject<'_>) -> jni::errors::Result<String> {
    let string = env.cast_local::<JString>(value)?;
    Ok(String::from(string.mutf8_chars(env)?))
}

/// The binary name of the activity class that declares the natives.
const GPUI_ACTIVITY_CLASS: &str = "dev.zed.gpui.GpuiActivity";

/// Registers the natives of `GpuiActivity`, then asks the activity for the
/// current insets. Logs one warning and returns when the activity is not a
/// `GpuiActivity` and has no superclass that is one.
///
/// `RegisterNatives` finds only the methods that a class declares itself. The
/// search therefore starts at the activity's class and climbs the superclasses
/// to the first one named `GpuiActivity`, which declares the natives. A subclass
/// of `GpuiActivity` needs no declarations of its own, and no `Java_*` symbol is
/// exported. The classes above it are not asked to register, so the failed
/// lookups that ART logs in full are never made.
pub(super) fn register_activity_natives(app: &AndroidApp) {
    let registered = with_activity(|env, activity| {
        let mut class = env.get_object_class(activity)?;
        loop {
            if class_name(env, &class)? == GPUI_ACTIVITY_CLASS {
                // SAFETY: each function has the parameters of the static native method
                // that it is registered under, and returns nothing: `native_insets` takes
                // an `int[]` (`([I)V`), and `native_input_edit` takes a `long`, a `long`,
                // an `int`, a `String` and two `int`s (`(JJILjava/lang/String;II)V`).
                let methods = unsafe {
                    [
                        NativeMethod::from_raw_parts(
                            jni_str!("nativeInsets"),
                            jni_str!("([I)V"),
                            native_insets as *const () as *mut c_void,
                        ),
                        NativeMethod::from_raw_parts(
                            jni_str!("nativeInputEdit"),
                            jni_str!("(JJILjava/lang/String;II)V"),
                            native_input_edit as *const () as *mut c_void,
                        ),
                    ]
                };
                // SAFETY: the function pointers match the signatures, as above.
                unsafe { env.register_native_methods(&class, &methods) }?;
                return Ok(true);
            }
            match env.get_superclass(&class)? {
                Some(superclass) => class = superclass,
                None => return Ok(false),
            }
        }
    });
    let has_natives = matches!(registered, Ok(true));
    ACTIVITY_HAS_NATIVES.store(has_natives, Ordering::Release);
    if !has_natives {
        log::warn!(
            "the activity declares no GpuiActivity natives: the insets and the soft keyboard are unavailable. Name dev.zed.gpui.GpuiActivity as the activity, or subclass it."
        );
        return;
    }
    insets::INBOX.set_waker(app.create_waker());
    // Insets reported before the registration were dropped, so ask again.
    call_activity(jni_str!("refreshInsets"));
}

/// The binary name of a class, as `Class.getName` returns it.
fn class_name(env: &mut Env<'_>, class: &JClass<'_>) -> jni::errors::Result<String> {
    let name = env
        .call_method(
            class,
            jni_str!("getName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    java_string(env, name)
}

/// `GpuiActivity.nativeInsets`. Runs on the Java UI thread, so it only posts the
/// insets and wakes the main loop, which applies them.
extern "system" fn native_insets<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _activity: JClass<'local>,
    array: JIntArray<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let mut values = [0; 12];
            array.get_region(env, 0, &mut values)?;
            insets::INBOX.post(RawInsets::from_values(values));
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>();
}

/// `GpuiActivity.nativeInputEdit`: one edit that the soft keyboard made to the
/// mirror of the focused field. Runs on the Java UI thread, so it only posts the
/// edit, which the main loop applies.
extern "system" fn native_input_edit<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _activity: JClass<'local>,
    session: i64,
    seq: i64,
    kind: i32,
    text: JString<'local>,
    start: i32,
    end: i32,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let text = if text.is_null() {
                None
            } else {
                Some(String::from(text.mutf8_chars(env)?))
            };
            if let Some(edit) = text_input::Edit::decode(kind, text, start, end) {
                text_input::INBOX.post(text_input::Message::Edit {
                    session: session as u64,
                    seq: seq as u64,
                    edit,
                });
            }
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>();
}

/// Pushes the focused field's state to the keyboard's mirror. Any thread: the Java
/// side runs it on its UI thread. `state` holds the values that
/// `GpuiActivity.applyState` reads.
pub(super) fn update_text_input(session: u64, seq: u64, text: &str, state: &[i32]) {
    if !ACTIVITY_HAS_NATIVES.load(Ordering::Acquire) {
        return;
    }
    let updated = with_activity(|env, activity| {
        let text = env.new_string(text)?;
        let values = env.new_int_array(state.len())?;
        values.set_region(env, 0, state)?;
        env.call_method(
            activity,
            jni_str!("gpuiInputState"),
            jni_sig!("(JJLjava/lang/String;[I)V"),
            &[
                JValue::Long(session as i64),
                JValue::Long(seq as i64),
                JValue::Object(&text),
                JValue::Object(&values),
            ],
        )?
        .v()
    });
    if let Err(error) = updated {
        log::warn!("failed to update the soft keyboard: {error:#}");
    }
}

/// Shows the soft keyboard through the activity. Does nothing when the activity
/// has no natives.
pub(super) fn show_soft_keyboard() {
    call_activity(jni_str!("showSoftKeyboard"));
}

/// Hides the soft keyboard through the activity. Does nothing when the activity
/// has no natives.
pub(super) fn hide_soft_keyboard() {
    call_activity(jni_str!("hideSoftKeyboard"));
}

/// Calls a method of the activity that takes no arguments and returns nothing.
/// The Java side runs the work on its UI thread.
fn call_activity(method: &JNIStr) {
    if !ACTIVITY_HAS_NATIVES.load(Ordering::Acquire) {
        return;
    }
    let called =
        with_activity(|env, activity| env.call_method(activity, method, jni_sig!("()V"), &[])?.v());
    if let Err(error) = called {
        log::warn!("failed to call the activity: {error:#}");
    }
}

/// Describes a pending Java exception to logcat and clears it.
fn clear_exception(env: &mut Env<'_>) {
    if env.exception_check() {
        log::error!("a Java call threw an exception; its stack trace is in logcat");
        env.exception_describe();
        env.exception_clear();
    }
}
