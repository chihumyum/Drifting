//! `MainActivity`, from the app's side: the calls to it and the one it makes.

use std::ffi::c_void;
use std::sync::OnceLock;

use android_activity::AndroidApp;
use dr_shell::Workspace;
use dr_shell::workspace::phone;
use dr_ui::{Theme, ThemeSettings};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AnyWindowHandle, App, Window};
use jni::objects::{JClass, JObject, JValue};
use jni::strings::JNIStr;
use jni::{Env, EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str};

/// Where `nativeBack`, on Android's main thread, leaves word for the app's.
static BACK: OnceLock<UnboundedSender<()>> = OnceLock::new();

/// Runs `f` with the activity, on whichever thread this is.
fn with_activity<T>(
    app: &AndroidApp,
    f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    // SAFETY: the process's one virtual machine, alive as long as it is.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: a global reference `AndroidApp` keeps for as long as it is
        // alive, and `app` is; a `JObject` never deletes what it names.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        f(env, &activity).inspect_err(|_| {
            // Left pending, a Java exception ends the process at the next call.
            if env.exception_check() {
                env.exception_describe();
                env.exception_clear();
            }
        })
    })
}

fn call(app: &AndroidApp, method: &'static JNIStr) {
    if let Err(e) = with_activity(app, |env, activity| {
        env.call_method(activity, method, jni_sig!("()V"), &[])
            .map(|_| ())
    }) {
        log::warn!("the activity did not answer: {e}");
    }
}

/// Tells the TLS stack how to ask the system about a certificate. Before the
/// first connection, which would end the app without it.
pub fn init_tls(app: &AndroidApp) {
    let done = with_activity(app, |env, activity| {
        let activity = env.new_local_ref(activity)?;
        rustls_platform_verifier::android::init_with_env(env, activity)
    });
    if let Err(e) = done {
        log::error!("no certificate can be checked, so nothing connects: {e}");
    }
}

extern "system" fn native_back<'local>(_env: EnvUnowned<'local>, _class: JClass<'local>) {
    if let Some(back) = BACK.get() {
        back.unbounded_send(()).ok();
    }
}

/// Back closes what is on top and takes the phone's panels in, one step a
/// press, as Esc and the finger do; with the paper alone it puts the app away.
pub fn answer_back(app: AndroidApp, cx: &mut App) {
    let (tx, mut presses) = unbounded();
    if BACK.set(tx).is_err() {
        return;
    }
    let registered = with_activity(&app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: `MainActivity` declares `static native void nativeBack()`.
        unsafe {
            let methods = [NativeMethod::from_raw_parts(
                jni_str!("nativeBack"),
                jni_str!("()V"),
                native_back as *const () as *mut c_void,
            )];
            env.register_native_methods(&class, &methods)
        }
    });
    if let Err(e) = registered {
        log::warn!("Back only puts the app away: {e}");
        return;
    }
    cx.spawn(async move |cx| {
        while presses.next().await.is_some() {
            let stayed = cx.update(|cx| {
                let mut windows = cx.windows().into_iter();
                let window = windows.find_map(|w| w.downcast::<Workspace>())?;
                let workspace = window.entity(cx).ok()?;
                AnyWindowHandle::from(window)
                    .update(cx, |_, window, cx| phone::back(&workspace, window, cx))
                    .ok()
            });
            if stayed != Some(true) {
                call(&app, jni_str!("leave"));
            }
        }
    })
    .detach();
}

/// The clock and the battery stand on our own ground, which is dark when the
/// system is or when the author chose it.
pub fn write_bars_in_the_themes_ink(app: AndroidApp, cx: &mut App) {
    fn write(app: &AndroidApp, window: &Window, cx: &App) {
        let dark = Theme::of(window, cx).dark();
        let written = with_activity(app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("setGroundDark"),
                jni_sig!("(Z)V"),
                &[JValue::Bool(dark)],
            )
            .map(|_| ())
        });
        if let Err(e) = written {
            log::warn!("the system's bars keep their ink: {e}");
        }
    }
    cx.observe_new(move |_: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        write(&app, window, cx);
        let on_system = app.clone();
        cx.observe_window_appearance(window, move |_, window, cx| write(&on_system, window, cx))
            .detach();
        let on_choice = app.clone();
        cx.observe_global_in::<ThemeSettings>(window, move |_, window, cx| {
            write(&on_choice, window, cx)
        })
        .detach();
    })
    .detach();
}
