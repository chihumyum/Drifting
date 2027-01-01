//! `MainActivity`, from the app's side: the calls to it and the ones it makes.
//! Files are in `files`, the Keystore and the clipboard in `system`.

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use android_activity::AndroidApp;
use dr_platform::DeepLinks;
use dr_platform::crash::Exit;
use dr_shell::Workspace;
use dr_shell::workspace::phone;
use dr_ui::{Theme, ThemeSettings};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AnyWindowHandle, App, Window};
use jni::objects::{JByteArray, JClass, JLongArray, JObject, JObjectArray, JString, JValue};
use jni::strings::JNIStr;
use jni::{Env, EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str};

/// Where `nativeBack`, on Android's main thread, leaves word for the app's.
static BACK: OnceLock<UnboundedSender<()>> = OnceLock::new();
/// The same for `nativeNetwork`.
static NETWORKS: OnceLock<UnboundedSender<()>> = OnceLock::new();
/// Where `nativeLink` puts what it is given.
static LINKS: OnceLock<Arc<DeepLinks>> = OnceLock::new();

/// Runs `f` with the activity, on whichever thread this is.
pub fn with_activity<T>(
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

/// Tells Java which functions `MainActivity`'s native methods are.
///
/// # Safety
///
/// As for `RegisterNatives`: `MainActivity` declares each of `methods`, static
/// and native, with the parameters its function takes.
pub unsafe fn register(app: &AndroidApp, methods: &[NativeMethod<'_>]) -> jni::errors::Result<()> {
    with_activity(app, |env, activity| {
        let class = env.get_object_class(activity)?;
        // SAFETY: the caller's.
        unsafe { env.register_native_methods(&class, methods) }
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

/// Android's id for this app on this phone.
pub fn device_id(app: &AndroidApp) -> Option<String> {
    let id = with_activity(app, |env, activity| {
        let resolver = env
            .call_method(
                activity,
                jni_str!("getContentResolver"),
                jni_sig!("()Landroid/content/ContentResolver;"),
                &[],
            )?
            .l()?;
        let name = env.new_string("android_id")?;
        let settings = env.find_class(jni_str!("android/provider/Settings$Secure"))?;
        let id = env
            .call_static_method(
                &settings,
                jni_str!("getString"),
                jni_sig!("(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&resolver), JValue::Object(&name)],
            )?
            .l()?;
        crate::system::text(env, id)
    });
    id.unwrap_or_else(|e| {
        log::warn!("Android did not say which phone this is: {e}");
        None
    })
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
    // SAFETY: `MainActivity` declares `static native void nativeBack()`.
    let registered = unsafe {
        register(
            &app,
            &[NativeMethod::from_raw_parts(
                jni_str!("nativeBack"),
                jni_str!("()V"),
                native_back as *const () as *mut c_void,
            )],
        )
    };
    if let Err(e) = registered {
        log::warn!("Back only puts the app away: {e}");
        return;
    }
    cx.spawn(async move |cx| {
        while presses.next().await.is_some() {
            let stayed = cx.update(|cx| {
                dr_ui::text_menu::hide(cx);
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

extern "system" fn native_network<'local>(_env: EnvUnowned<'local>, _class: JClass<'local>) {
    if let Some(networks) = NETWORKS.get() {
        networks.unbounded_send(()).ok();
    }
}

/// Sync hears of each network the phone comes to, so it does not sit out the
/// wait it began while there was none.
pub fn follow_networks(app: &AndroidApp, cx: &App) {
    let (tx, mut networks) = unbounded();
    if NETWORKS.set(tx).is_err() {
        return;
    }
    // SAFETY: `MainActivity` declares `static native void nativeNetwork()`.
    let registered = unsafe {
        register(
            app,
            &[NativeMethod::from_raw_parts(
                jni_str!("nativeNetwork"),
                jni_str!("()V"),
                native_network as *const () as *mut c_void,
            )],
        )
    };
    match registered {
        Ok(()) => call(app, jni_str!("followNetworks")),
        Err(e) => log::warn!("a network that comes back is found by asking: {e}"),
    }
    cx.spawn(async move |cx| {
        while networks.next().await.is_some() {
            cx.update(|cx| dr_app::sync::network_is_back(cx));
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

extern "system" fn native_link<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    link: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let link = String::from(link.mutf8_chars(env)?);
        if let Some(links) = LINKS.get() {
            links.push_all([link]);
        }
        Ok(())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}

/// Links the system opens the app with (`drifting-next-dev:`, and a browser
/// on its way back from a sign-in) go to `links`, the one it was started with
/// first.
pub fn follow_links(app: &AndroidApp, links: Arc<DeepLinks>) {
    if LINKS.set(links).is_err() {
        return;
    }
    // SAFETY: `MainActivity` declares `static native void nativeLink(String)`.
    let registered = unsafe {
        register(
            app,
            &[NativeMethod::from_raw_parts(
                jni_str!("nativeLink"),
                jni_str!("(Ljava/lang/String;)V"),
                native_link as *const () as *mut c_void,
            )],
        )
    };
    match registered {
        Ok(()) => call(app, jni_str!("sendLinks")),
        Err(e) => log::warn!("links do not reach the app: {e}"),
    }
}

/// The crashes of this app Android saw after `after` (milliseconds since the
/// Unix epoch), newest first.
pub fn crashes_since(app: &AndroidApp, after: u64) -> Vec<Exit> {
    let read = with_activity(app, |env, activity| {
        let after = JValue::Long(i64::try_from(after).unwrap_or(i64::MAX));
        let crashes = env
            .call_method(
                activity,
                jni_str!("crashesSince"),
                jni_sig!("(J)[Ljava/lang/Object;"),
                &[after],
            )?
            .l()?;
        let crashes = env.cast_local::<JObjectArray<JObject>>(crashes)?;
        let mut exits = Vec::new();
        for i in 0..crashes.len(env)? {
            let crash = crashes.get_element(env, i)?;
            let crash = env.cast_local::<JObjectArray<JObject>>(crash)?;
            let numbers = crash.get_element(env, 0)?;
            let numbers = env.cast_local::<JLongArray>(numbers)?;
            let mut at = [0; 3];
            numbers.get_region(env, 0, &mut at)?;
            let description = crash.get_element(env, 1)?;
            let trace = crash.get_element(env, 2)?;
            let trace = if trace.is_null() {
                None
            } else {
                let trace = env.cast_local::<JByteArray>(trace)?;
                Some(env.convert_byte_array(&trace)?)
            };
            exits.push(Exit {
                when: u64::try_from(at[0]).unwrap_or(0),
                reason: at[1],
                status: at[2],
                description: crate::system::text(env, description)?,
                trace,
            });
        }
        Ok(exits)
    });
    read.unwrap_or_else(|e| {
        eprintln!("the system says nothing of how the app ended: {e}");
        Vec::new()
    })
}
