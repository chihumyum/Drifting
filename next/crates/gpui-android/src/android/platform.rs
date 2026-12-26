//! The Android platform: GPUI's [`Platform`] for the app's activity.
//!
//! The clipboard, URL opening, the night-mode setting and the display density
//! go through the activity over JNI.

use super::{
    CallbackSlot,
    application::{self, AndroidApplicationState},
    dispatcher::AndroidDispatcher,
    display::AndroidDisplay,
    fonts,
    insets::RawInsets,
    jni::{java_string, register_activity_natives, with_activity},
    keymap::AndroidKeyboardLayout,
    text_input,
    window::{AndroidWindow, AndroidWindowState},
};
use android_activity::AndroidApp;
use anyhow::{Context as _, Result, anyhow, bail};
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, AppLifecyclePhase, BackgroundExecutor, ClipboardItem,
    CursorStyle, DummyKeyboardMapper, ForegroundExecutor, Keymap, Menu, MenuItem, OperatingSystem,
    PathPromptOptions, Platform, PlatformDisplay, PlatformInfo, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTarget, PlatformTextSystem, PlatformWindow, Task, ThermalState,
    WindowAppearance, WindowParams,
};
use gpui_renderer_wgpu::GpuContext;
use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JValue},
    strings::JNIStr,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::Arc,
};

/// `Configuration.UI_MODE_NIGHT_MASK`.
const UI_MODE_NIGHT_MASK: i32 = 0x30;
/// `Configuration.UI_MODE_NIGHT_YES`.
const UI_MODE_NIGHT_YES: i32 = 0x20;
/// `Intent.ACTION_VIEW`.
const ACTION_VIEW: &str = "android.intent.action.VIEW";

/// The GPUI platform for Android. Cheap to clone: it shares one state.
pub(crate) struct AndroidPlatform(Rc<AndroidPlatformState>);

/// State shared by the platform and the main loop. It is used on the main
/// thread only.
pub(super) struct AndroidPlatformState {
    pub(super) app: AndroidApp,
    pub(super) dispatcher: Arc<AndroidDispatcher>,
    background_executor: BackgroundExecutor,
    pub(super) foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    pub(super) application: AndroidApplicationState,
    displays_changed: CallbackSlot<Box<dyn FnMut()>>,
    /// The wgpu instance, adapter and device. The window's renderer creates
    /// them with its first surface and shares them with later renderers.
    gpu_context: GpuContext,
    /// The activity's one window, while GPUI holds it.
    window: RefCell<Weak<AndroidWindowState>>,
    /// The latest insets the activity reported. A window opened later starts
    /// with them.
    pub(super) insets: Cell<RawInsets>,
}

impl AndroidPlatform {
    /// Creates the platform on the thread that owns the app's looper. Also
    /// registers the activity's natives, which the insets and the keyboard use.
    pub(super) fn new(app: AndroidApp) -> Self {
        text_input::INBOX.set_waker(app.create_waker());
        register_activity_natives(&app);
        let dispatcher = Arc::new(AndroidDispatcher::new());
        let background_executor = BackgroundExecutor::new(dispatcher.clone());
        let foreground_executor = ForegroundExecutor::new(dispatcher.clone());
        Self(Rc::new(AndroidPlatformState {
            app,
            dispatcher,
            background_executor,
            foreground_executor,
            text_system: fonts::text_system(),
            application: AndroidApplicationState::default(),
            displays_changed: CallbackSlot::default(),
            gpu_context: Rc::new(RefCell::new(None)),
            window: RefCell::new(Weak::new()),
            insets: Cell::new(RawInsets::default()),
        }))
    }

    /// The display of the activity's window. The system creates the window
    /// after the activity starts, so there is no display before that.
    fn display(&self) -> Option<AndroidDisplay> {
        let window = self.0.app.native_window()?;
        Some(AndroidDisplay::from_window(&window, density_dpi()))
    }
}

impl AndroidPlatformState {
    /// The activity's window, while GPUI holds it.
    pub(super) fn window(&self) -> Option<Rc<AndroidWindowState>> {
        self.window.borrow().upgrade()
    }

    /// Opens the activity's window on its current surface. The surface exists
    /// once the first `InitWindow` has been handled, which is when the launch
    /// callback runs. A second window is refused while the first one is open.
    fn open_window(&self, handle: AnyWindowHandle) -> Result<Box<dyn PlatformWindow>> {
        if self.window.borrow().strong_count() > 0 {
            bail!("the Android activity has one window, and it is already open");
        }
        let native_window = self
            .app
            .native_window()
            .context("the activity has no window surface yet")?;
        let window = AndroidWindow::new(
            handle,
            native_window,
            self.gpu_context.clone(),
            self.insets.get(),
        )?;
        *self.window.borrow_mut() = Rc::downgrade(&window.state);
        Ok(Box::new(window))
    }
}

impl Platform for AndroidPlatform {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo {
            os: OperatingSystem::Android,
            target: PlatformTarget::Native,
        }
    }

    fn on_displays_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.displays_changed.set(callback);
    }

    fn background_executor(&self) -> BackgroundExecutor {
        self.0.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.0.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.0.text_system.clone()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        application::run(&self.0, on_finish_launching);
    }

    fn quit(&self) {
        // Activity calls belong on the Java main thread. Destroying the
        // activity ends the main loop.
        self.0.app.run_on_java_main_thread(Box::new(|| {
            let finished = with_activity(|env, activity| {
                env.call_method(activity, jni_str!("finish"), jni_sig!("()V"), &[])?
                    .v()
            });
            if let Err(error) = finished {
                log::error!("failed to finish the activity: {error:#}");
            }
        }));
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {
        // Android restarts an app through its launcher intent, which this backend does not send.
        log::warn!("restart is not supported on Android yet");
    }

    fn activate(&self, _ignoring_other_apps: bool) {
        // Android brings an activity forward when the user returns to it. There is no app-level call.
    }

    fn hide(&self) {
        // The system hides an app, not the app itself.
    }

    fn hide_other_apps(&self) {
        // An app has no say over the others.
    }

    fn unhide_other_apps(&self) {
        // An app has no say over the others.
    }

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        self.display()
            .map(|display| Rc::new(display) as Rc<dyn PlatformDisplay>)
            .into_iter()
            .collect()
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.display()
            .map(|display| Rc::new(display) as Rc<dyn PlatformDisplay>)
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.0
            .window()
            .filter(|window| window.is_active())
            .map(|window| window.handle)
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        // The window fills the activity's surface, so the requested bounds
        // and the window kind do not apply.
        _options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        self.0.open_window(handle)
    }

    fn window_appearance(&self) -> WindowAppearance {
        system_appearance()
    }

    fn open_url(&self, url: &str) {
        let opened = with_activity(|env, activity| {
            let uri_text = env.new_string(url)?;
            let uri = env
                .call_static_method(
                    jni_str!("android/net/Uri"),
                    jni_str!("parse"),
                    jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                    &[JValue::Object(&uri_text)],
                )?
                .l()?;
            let action = env.new_string(ACTION_VIEW)?;
            let intent = env.new_object(
                jni_str!("android/content/Intent"),
                jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
                &[JValue::Object(&action), JValue::Object(&uri)],
            )?;
            env.call_method(
                activity,
                jni_str!("startActivity"),
                jni_sig!("(Landroid/content/Intent;)V"),
                &[JValue::Object(&intent)],
            )?
            .v()
        });
        if let Err(error) = opened {
            // Drifting: not the URL, which can carry a sign-in's one-time codes.
            log::error!("failed to open a URL: {error:#}");
        }
    }

    fn on_open_urls(&self, _callback: Box<dyn FnMut(Vec<String>)>) {
        // Intents that carry URLs are not delivered yet, so the callback is never called.
        log::warn!("open-URL callbacks are not delivered on Android yet");
    }

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!(
            "URL schemes are declared in the app manifest on Android and cannot be registered at runtime"
        )))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        ready_error("the file picker is not supported on Android yet")
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        ready_error("the save dialog is not supported on Android yet")
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {
        // Android has no file manager that the app can reveal a path in.
        log::warn!("reveal_path is not supported on Android");
    }

    fn open_with_system(&self, _path: &Path) {
        log::warn!("open_with_system is not supported on Android yet");
    }

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.0.application.quit.set(callback);
    }

    fn on_reopen(&self, _callback: Box<dyn FnMut()>) {
        // Android has no reopen event for an activity that is already running.
    }

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {
        // The activity's own lifecycle says when it is out of use.
    }

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {
        // The activity's own lifecycle says when it is in use again.
    }

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        self.0.application.app_lifecycle.set(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        self.0.application.memory_warning.set(callback);
    }

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {
        // Android has no menu bar.
    }

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {
        // Android has no dock.
    }

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {
        // Android has no menu bar.
    }

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {
        // Android has no menu bar.
    }

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        // Android has no menu bar.
    }

    fn thermal_state(&self) -> ThermalState {
        // `PowerManager` knows; nothing here asks it yet.
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {
        // The state is not read, so the callback is never called.
    }

    fn prevent_idle_sleep(&self, reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Err(anyhow!(
            "preventing idle sleep ({reason}) is not supported on Android yet"
        )))
    }

    fn app_path(&self) -> Result<PathBuf> {
        Err(anyhow!("the app path is not available on Android"))
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        Err(anyhow!(
            "auxiliary executable {name} is not supported on Android"
        ))
    }

    fn set_cursor_style(&self, _style: CursorStyle) {
        // Touch devices have no cursor.
    }

    fn hide_cursor_until_mouse_moves(&self) {
        // Touch devices have no cursor.
    }

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        match read_clipboard_text() {
            Ok(text) => text.map(ClipboardItem::new_string),
            Err(error) => {
                log::warn!("failed to read the clipboard: {error:#}");
                None
            }
        }
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        // Only text reaches the system clipboard. An image-only item would
        // otherwise replace the clipboard's text with nothing.
        match item.text() {
            Some(text) => {
                if let Err(error) = write_clipboard_text(&text) {
                    log::warn!("failed to write the clipboard: {error:#}");
                }
            }
            None => log::debug!("the clipboard item has no text; nothing was written"),
        }
    }

    fn write_credentials(&self, _key: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("credentials are not supported on Android yet")))
    }

    fn read_credentials(&self, _key: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Err(anyhow!("credentials are not supported on Android yet")))
    }

    fn delete_credentials(&self, _key: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("credentials are not supported on Android yet")))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(AndroidKeyboardLayout::new("android-default"))
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {
        // Layout changes are not reported yet, so the callback is never called.
    }
}

/// A receiver that already holds `message` as an error.
fn ready_error<T>(message: &str) -> oneshot::Receiver<Result<T>> {
    let (sender, receiver) = oneshot::channel();
    // The receiver is returned to the caller, so the send cannot fail.
    let _ = sender.send(Err(anyhow!(message.to_owned())));
    receiver
}

/// Calls a method that takes no arguments and returns an object.
fn call_object<'local>(
    env: &mut Env<'local>,
    target: &JObject<'_>,
    name: &JNIStr,
    sig: jni::signature::MethodSignature<'_, '_>,
) -> jni::errors::Result<JObject<'local>> {
    env.call_method(target, name, sig, &[])?.l()
}

/// The activity's `Resources`, the source of the configuration and metrics.
fn resources<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'_>,
) -> jni::errors::Result<JObject<'local>> {
    call_object(
        env,
        activity,
        jni_str!("getResources"),
        jni_sig!("()Landroid/content/res/Resources;"),
    )
}

/// Whether the system's night mode is on, from `Configuration.uiMode`.
fn night_mode_enabled() -> Result<bool> {
    with_activity(|env, activity| {
        let resources = resources(env, activity)?;
        let configuration = call_object(
            env,
            &resources,
            jni_str!("getConfiguration"),
            jni_sig!("()Landroid/content/res/Configuration;"),
        )?;
        let ui_mode = env
            .get_field(&configuration, jni_str!("uiMode"), jni_sig!("I"))?
            .i()?;
        Ok((ui_mode & UI_MODE_NIGHT_MASK) == UI_MODE_NIGHT_YES)
    })
}

/// The system's appearance, from the night mode. Light when it cannot be read.
pub(super) fn system_appearance() -> WindowAppearance {
    match night_mode_enabled() {
        Ok(true) => WindowAppearance::Dark,
        Ok(false) => WindowAppearance::Light,
        Err(error) => {
            log::warn!("failed to read the night mode: {error:#}");
            WindowAppearance::Light
        }
    }
}

/// The display density in dots per inch, from `DisplayMetrics.densityDpi`.
/// Zero when it cannot be read, which selects the baseline density.
pub(super) fn density_dpi() -> i32 {
    read_density_dpi().unwrap_or_else(|error| {
        log::warn!("failed to read the display density: {error:#}");
        0
    })
}

fn read_density_dpi() -> Result<i32> {
    with_activity(|env, activity| {
        let resources = resources(env, activity)?;
        let metrics = call_object(
            env,
            &resources,
            jni_str!("getDisplayMetrics"),
            jni_sig!("()Landroid/util/DisplayMetrics;"),
        )?;
        env.get_field(&metrics, jni_str!("densityDpi"), jni_sig!("I"))?
            .i()
    })
}

/// The activity's `ClipboardManager`, from `getSystemService("clipboard")`.
fn clipboard_manager<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'_>,
) -> jni::errors::Result<JObject<'local>> {
    let service = env.new_string("clipboard")?;
    env.call_method(
        activity,
        jni_str!("getSystemService"),
        jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
        &[JValue::Object(&service)],
    )?
    .l()
}

fn write_clipboard_text(text: &str) -> Result<()> {
    with_activity(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        if manager.is_null() {
            return Err(jni::errors::Error::NullPtr("no clipboard service"));
        }
        let label = env.new_string("text")?;
        let value = env.new_string(text)?;
        let clip = env
            .call_static_method(
                jni_str!("android/content/ClipData"),
                jni_str!("newPlainText"),
                jni_sig!(
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"
                ),
                &[JValue::Object(&label), JValue::Object(&value)],
            )?
            .l()?;
        env.call_method(
            &manager,
            jni_str!("setPrimaryClip"),
            jni_sig!("(Landroid/content/ClipData;)V"),
            &[JValue::Object(&clip)],
        )?
        .v()
    })
}

/// The first item's text of the primary clip, or `None` when there is no text.
fn read_clipboard_text() -> Result<Option<String>> {
    with_activity(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        if manager.is_null() {
            return Ok(None);
        }
        let has_clip = env
            .call_method(&manager, jni_str!("hasPrimaryClip"), jni_sig!("()Z"), &[])?
            .z()?;
        if !has_clip {
            return Ok(None);
        }
        let clip = env
            .call_method(
                &manager,
                jni_str!("getPrimaryClip"),
                jni_sig!("()Landroid/content/ClipData;"),
                &[],
            )?
            .l()?;
        if clip.is_null()
            || env
                .call_method(&clip, jni_str!("getItemCount"), jni_sig!("()I"), &[])?
                .i()?
                == 0
        {
            return Ok(None);
        }
        let item = env
            .call_method(
                &clip,
                jni_str!("getItemAt"),
                jni_sig!("(I)Landroid/content/ClipData$Item;"),
                &[JValue::Int(0)],
            )?
            .l()?;
        let text = env
            .call_method(
                &item,
                jni_str!("getText"),
                jni_sig!("()Ljava/lang/CharSequence;"),
                &[],
            )?
            .l()?;
        if text.is_null() {
            return Ok(None);
        }
        let string = env
            .call_method(
                &text,
                jni_str!("toString"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        java_string(env, string).map(Some)
    })
}
