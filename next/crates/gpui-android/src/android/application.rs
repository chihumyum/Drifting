//! The application entry point and main loop.
//!
//! `android-activity` calls the app's `android_main` on a thread that owns the
//! activity's looper. [`init`] stores the activity, and [`run`] drives GPUI's
//! main-thread tasks, the activity's events and the window's frames on that
//! thread.

use super::{
    CallbackSlot, events, insets, jni,
    platform::AndroidPlatformState,
    text_input,
    window::{AndroidWindowState, KeyOutcome},
};
use crate::pace::Pace;
use android_activity::{
    AndroidApp, InputStatus, MainEvent, PollEvent,
    input::{InputEvent, KeyEvent, MotionAction, MotionEvent},
};
use gpui::AppLifecyclePhase;
use std::{
    cell::Cell,
    ffi::{c_long, c_void},
    ptr,
    rc::Rc,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The app's `AndroidApp`, stored by [`init`].
static ANDROID_APP: Mutex<Option<AndroidApp>> = Mutex::new(None);

/// Set by [`on_vsync`] when a vsync arrives. The main loop takes it.
static VSYNC_PENDING: AtomicBool = AtomicBool::new(false);

/// Stores the `AndroidApp` that the Android platform runs on.
///
/// Call this first in `android_main`, before the platform is created:
///
/// ```rust,ignore
/// #[unsafe(no_mangle)]
/// fn android_main(app: android_activity::AndroidApp) {
///     gpui_platform_android::init(app);
///     gpui_platform::application().run(|cx| { /* ... */ });
/// }
/// ```
///
/// Android recreates the activity in the same process after some
/// configuration changes, which runs `android_main` again. Each call replaces
/// the stored app. A platform keeps the app it was created with, so a run in
/// progress is not affected. The stored app is removed when that run's main
/// loop returns, so the static does not keep the destroyed activity's
/// reference; the platform's own copy goes when the platform is dropped.
pub fn init(app: AndroidApp) {
    set_app(&ANDROID_APP, app);
}

/// The app stored by [`init`], if it has been called.
pub(super) fn app() -> Option<AndroidApp> {
    get_app(&ANDROID_APP)
}

/// Stores `app` in `slot`, replacing the value stored before.
fn set_app<T>(slot: &Mutex<Option<T>>, app: T) {
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(app);
}

/// Removes the value stored in `slot` and returns it.
fn take_app<T>(slot: &Mutex<Option<T>>) -> Option<T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// A copy of the value stored in `slot`.
fn get_app<T: Clone>(slot: &Mutex<Option<T>>) -> Option<T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Lifecycle state of the application. Its callbacks run on the main thread.
#[derive(Default)]
pub(super) struct AndroidApplicationState {
    running: Cell<bool>,
    /// Whether the launch callback has run.
    launched: Cell<bool>,
    finish_launching: CallbackSlot<Box<dyn FnOnce()>>,
    pub(super) quit: CallbackSlot<Box<dyn FnMut() -> bool>>,
    pub(super) app_lifecycle: CallbackSlot<Box<dyn FnMut(AppLifecyclePhase)>>,
    pub(super) memory_warning: CallbackSlot<Box<dyn FnMut()>>,
    /// The phase last reported to the app.
    last_phase: Cell<Option<AppLifecyclePhase>>,
    /// Set by `InputAvailable`. The main loop drains the input queue after the
    /// event poll, where GPUI may run.
    input_pending: Cell<bool>,
    /// Set from `Resume` until `Pause`. The window draws only while resumed.
    resumed: Cell<bool>,
    /// When the next frame callback is due.
    pace: Pace,
    exit_requested: Cell<bool>,
}

impl AndroidApplicationState {
    fn run_launch_callback(&self) {
        if let Some(callback) = self.finish_launching.take() {
            callback();
        }
    }

    fn notify_app_lifecycle(&self, phase: AppLifecyclePhase) {
        // Focus and resume events repeat the phase of the event before them.
        // Report a phase only when it changes.
        if self.last_phase.replace(Some(phase)) == Some(phase) {
            return;
        }
        self.app_lifecycle.with(|callback| callback(phase));
    }

    fn notify_memory_warning(&self) {
        self.memory_warning.with(|callback| callback());
    }

    /// Runs the quit callbacks and ends the main loop. Android cannot veto the
    /// destruction of an activity, so the callbacks' answers are not used.
    fn notify_quit(&self) {
        self.quit.with(|callback| callback());
        self.exit_requested.set(true);
    }
}

/// Runs the main loop until the activity is destroyed.
///
/// The launch callback runs after the first `InitWindow`, once the activity
/// has a window surface, so `open_window` can always create the renderer.
/// Each wake handles the activity's events, runs GPUI's main-thread tasks, and
/// then draws the window's next frame if a vsync has arrived.
pub(super) fn run(platform: &Rc<AndroidPlatformState>, on_finish_launching: Box<dyn FnOnce()>) {
    assert!(
        !platform.application.running.replace(true),
        "the Android application is already running"
    );
    platform
        .application
        .finish_launching
        .set(on_finish_launching);
    platform.dispatcher.flush_main_thread_tasks();

    while !platform.application.exit_requested.get() {
        platform.app.poll_events(None, |event| match event {
            PollEvent::Main(event) => handle_main_event(platform, event),
            // A wake or a timeout needs only the work below.
            _ => {}
        });
        drain_insets(platform);
        drain_input(platform);
        drain_text_input(platform);
        launch_when_surface_exists(platform);
        platform.dispatcher.flush_main_thread_tasks();
        pump_frames(platform);
    }
    log::info!("the Android main loop has exited");
    // The loop returns only after the activity's Destroy, so the static's copy of
    // the app is no longer needed.
    drop(take_app(&ANDROID_APP));
}

/// Runs the launch callback once the activity has a window surface.
fn launch_when_surface_exists(platform: &AndroidPlatformState) {
    if platform.application.launched.get() || platform.app.native_window().is_none() {
        return;
    }
    platform.application.launched.set(true);
    platform.application.run_launch_callback();
}

/// Handles one activity event. The surface and the lifecycle flags change
/// here. GPUI is notified after the handler returns, so GPUI never runs inside
/// the event poll.
fn handle_main_event(platform: &Rc<AndroidPlatformState>, event: MainEvent<'_>) {
    if let Some(phase) = lifecycle_phase(&event) {
        defer(platform, move |state| {
            state.application.notify_app_lifecycle(phase);
            if let Some(window) = state.window() {
                window.notify_app_phase(phase);
            }
        });
    }
    match event {
        MainEvent::InputAvailable => platform.application.input_pending.set(true),
        MainEvent::InitWindow { .. } => attach_surface(platform),
        MainEvent::TerminateWindow { .. } => detach_surface(platform),
        MainEvent::WindowResized { .. } | MainEvent::ContentRectChanged { .. } => {
            geometry_changed(platform)
        }
        MainEvent::ConfigChanged { .. } => {
            geometry_changed(platform);
            if let Some(window) = platform.window() {
                if window.refresh_appearance() {
                    defer_window(platform, |window| window.notify_appearance_changed());
                }
            }
        }
        MainEvent::RedrawNeeded { .. } => {
            if let Some(window) = platform.window() {
                window.request_full_frame();
            }
        }
        MainEvent::LowMemory => defer(platform, |state| state.application.notify_memory_warning()),
        MainEvent::Resume { .. } => platform.application.resumed.set(true),
        MainEvent::Pause => platform.application.resumed.set(false),
        MainEvent::Destroy => {
            detach_surface(platform);
            defer(platform, |state| {
                if let Some(window) = state.window() {
                    window.notify_close();
                }
                state.application.notify_quit();
            });
        }
        // Lifecycle events were handled above.
        MainEvent::Start | MainEvent::GainedFocus | MainEvent::LostFocus | MainEvent::Stop => {}
        MainEvent::SaveState { .. } => log::debug!("saving instance state is not supported yet"),
        event => log::debug!("activity event not handled yet: {event:?}"),
    }
}

/// Applies the insets that the activity posted since the last wake. They are
/// applied here, outside GPUI's callbacks, and the latest set is kept for a
/// window that opens later.
fn drain_insets(platform: &AndroidPlatformState) {
    for raw in insets::INBOX.take_all() {
        platform.insets.set(raw);
        if let Some(window) = platform.window() {
            window.set_insets(raw);
        }
    }
}

/// Dispatches the queued input events to the window. Runs after the event poll,
/// because GPUI's input handlers run here and must not run inside the poll.
///
/// Each event is reported handled only when GPUI took it. The system gets the
/// rest, so Back finishes the activity unless the app takes it.
fn drain_input(platform: &Rc<AndroidPlatformState>) {
    if !platform.application.input_pending.replace(false) {
        return;
    }
    match platform.app.input_events_iter() {
        Ok(mut events) => while events.next(|event| handle_input(platform, event)) {},
        Err(error) => log::debug!("no input queue to read: {error:?}"),
    }
}

/// Applies the soft keyboard's queued edits to the window, and pushes the field's
/// state back to the keyboard. Runs after the input events, where GPUI may run.
fn drain_text_input(platform: &AndroidPlatformState) {
    text_input::drain(platform.window().as_deref());
}

fn handle_input(platform: &Rc<AndroidPlatformState>, event: &InputEvent) -> InputStatus {
    let Some(window) = platform.window() else {
        return InputStatus::Unhandled;
    };
    let handled = match event {
        InputEvent::MotionEvent(motion) => window.handle_motion(&motion_of(motion)),
        InputEvent::KeyEvent(key) => match window.handle_key(&key_of(key)) {
            KeyOutcome::Handled => true,
            KeyOutcome::Unhandled => false,
            KeyOutcome::Back => {
                defer_window(platform, |window| window.notify_back());
                true
            }
        },
        _ => false,
    };
    if handled {
        InputStatus::Handled
    } else {
        InputStatus::Unhandled
    }
}

/// Reads a `MotionEvent` into the fields that touch input uses.
fn motion_of(event: &MotionEvent) -> events::Motion {
    let kind = match event.action() {
        MotionAction::Down => events::MotionKind::Down,
        MotionAction::PointerDown => events::MotionKind::PointerDown,
        MotionAction::Move => events::MotionKind::Move,
        MotionAction::PointerUp => events::MotionKind::PointerUp,
        MotionAction::Up => events::MotionKind::Up,
        MotionAction::Cancel => events::MotionKind::Cancel,
        _ => events::MotionKind::Other,
    };
    let pointers = (0..event.pointer_count())
        .map(|index| {
            let pointer = event.pointer_at_index(index);
            events::Pointer {
                id: pointer.pointer_id(),
                x: pointer.x(),
                y: pointer.y(),
            }
        })
        .collect();
    events::Motion {
        kind,
        action_index: event.pointer_index(),
        pointers,
    }
}

/// Reads a `KeyEvent` into the fields that key input uses.
fn key_of(event: &KeyEvent) -> events::Key {
    let action = u32::from(event.action()) as i32;
    let key_code = u32::from(event.key_code()) as i32;
    let meta_state = event.meta_state().0 as i32;
    events::Key {
        key_code,
        action,
        meta_state,
        repeat_count: event.repeat_count(),
        unicode_char: jni::key_unicode_char(key_code, action, meta_state),
    }
}

/// `InitWindow`: attaches the new surface to the window. Without a window the
/// launch callback opens one on this surface.
fn attach_surface(platform: &Rc<AndroidPlatformState>) {
    let (Some(window), Some(native_window)) = (platform.window(), platform.app.native_window())
    else {
        return;
    };
    if let Err(error) = window.attach_surface(native_window) {
        log::error!("failed to attach the window surface: {error:#}");
    }
    geometry_changed(platform);
}

/// `TerminateWindow`: releases the surface. The renderer and its atlas stay.
fn detach_surface(platform: &AndroidPlatformState) {
    if let Some(window) = platform.window() {
        window.detach_surface();
    }
}

/// Re-reads the surface size and density after a change, and tells GPUI about
/// a new size.
fn geometry_changed(platform: &Rc<AndroidPlatformState>) {
    let Some(window) = platform.window() else {
        return;
    };
    if window.refresh_geometry() {
        defer_window(platform, |window| window.notify_resize());
    }
}

/// Runs `update` with the window after the event handler returns, if the
/// window still exists.
fn defer_window(
    platform: &Rc<AndroidPlatformState>,
    update: impl FnOnce(&AndroidWindowState) + 'static,
) {
    defer(platform, move |state| {
        if let Some(window) = state.window() {
            update(&window);
        }
    });
}

/// The lifecycle phase that an activity event moves to, if it moves one.
///
/// Focus counts as active and inactive, which matches the table on
/// [`AppLifecyclePhase`]. Destroying the activity disconnects its scene.
fn lifecycle_phase(event: &MainEvent<'_>) -> Option<AppLifecyclePhase> {
    Some(match event {
        MainEvent::Start => AppLifecyclePhase::Foreground,
        MainEvent::Resume { .. } | MainEvent::GainedFocus => AppLifecyclePhase::Active,
        MainEvent::Pause | MainEvent::LostFocus => AppLifecyclePhase::Inactive,
        MainEvent::Stop => AppLifecyclePhase::Background,
        MainEvent::Destroy => AppLifecyclePhase::Disconnected,
        _ => return None,
    })
}

/// Runs `update` on the foreground executor, after the event handler returns.
fn defer(
    platform: &Rc<AndroidPlatformState>,
    update: impl FnOnce(&AndroidPlatformState) + 'static,
) {
    let state = Rc::clone(platform);
    platform
        .foreground_executor
        .spawn(async move { update(&state) })
        .detach();
}

/// Runs the window's frame when a vsync has arrived, then posts the callback
/// for the next one while frames are wanted, as soon as [`Pace`] says.
///
/// Frames are wanted while the activity is resumed and the window has a
/// surface. Stopping the posts when either ends leaves no work for the
/// looper.
fn pump_frames(platform: &AndroidPlatformState) {
    let application = &platform.application;
    if VSYNC_PENDING.swap(false, Ordering::Acquire) {
        application.pace.fired();
        if frames_wanted(platform) {
            if let Some(window) = platform.window() {
                application.pace.asked(window.request_frame());
            }
        }
    } else {
        application.pace.woken();
    }
    if frames_wanted(platform) {
        if let Some(wait) = application.pace.post() {
            post_frame_callback(wait);
        }
    }
}

fn frames_wanted(platform: &AndroidPlatformState) -> bool {
    platform.application.resumed.get()
        && platform.window().is_some_and(|window| window.has_surface())
}

/// Posts [`on_vsync`] for the first vsync of this thread's choreographer after
/// `wait`.
///
/// The choreographer is created for the looper of the thread that calls it.
/// That looper is the one [`AndroidApp::poll_events`] waits on, so the callback
/// wakes the loop.
fn post_frame_callback(wait: Duration) {
    // SAFETY: the main loop calls this on the thread that owns the activity's
    // looper, so the call returns that thread's choreographer. It stays valid
    // for the thread's lifetime.
    let choreographer = unsafe { ndk_sys::AChoreographer_getInstance() };
    if choreographer.is_null() {
        log::error!("the main thread has no choreographer; the window will not draw");
        return;
    }
    // SAFETY: `choreographer` is the non-null choreographer of this thread.
    // `on_vsync` takes no data, so the null data pointer is never read.
    unsafe {
        ndk_sys::AChoreographer_postFrameCallbackDelayed(
            choreographer,
            Some(on_vsync),
            ptr::null_mut(),
            wait.as_millis() as c_long,
        )
    };
}

/// The frame callback. It runs on the main thread, inside the looper's poll,
/// so it only records the vsync. The poll then returns to the loop, which
/// draws the frame.
unsafe extern "C" fn on_vsync(_frame_time_nanos: c_long, _data: *mut c_void) {
    VSYNC_PENDING.store(true, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn launch_callback_runs_once_and_can_register_callbacks() {
        let state = Rc::new(AndroidApplicationState::default());
        let launches = Rc::new(Cell::new(0));
        state.finish_launching.set(Box::new({
            let state = Rc::downgrade(&state);
            let launches = launches.clone();
            move || {
                launches.set(launches.get() + 1);
                state.upgrade().unwrap().memory_warning.set(Box::new(|| {}));
            }
        }));
        state.run_launch_callback();
        state.run_launch_callback();
        assert_eq!(launches.get(), 1);
        assert!(state.memory_warning.take().is_some());
    }

    #[test]
    fn stored_app_is_replaced_by_a_later_init() {
        let slot = Mutex::new(None);
        assert_eq!(get_app(&slot), None::<u32>);
        set_app(&slot, 1);
        set_app(&slot, 2);
        assert_eq!(get_app(&slot), Some(2));
    }

    #[test]
    fn taken_app_leaves_the_slot_empty_for_a_later_init() {
        let slot = Mutex::new(None);
        set_app(&slot, 1);
        assert_eq!(take_app(&slot), Some(1));
        assert_eq!(get_app(&slot), None);
        assert_eq!(take_app(&slot), None);
        set_app(&slot, 2);
        assert_eq!(get_app(&slot), Some(2));
    }

    #[test]
    fn lifecycle_callback_replacement_survives_dispatch() {
        let state = Rc::new(AndroidApplicationState::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        state.app_lifecycle.set(Box::new({
            let state = Rc::downgrade(&state);
            let events = events.clone();
            move |phase| {
                events.borrow_mut().push((0, phase));
                state.upgrade().unwrap().app_lifecycle.set(Box::new({
                    let events = events.clone();
                    move |phase| events.borrow_mut().push((1, phase))
                }));
            }
        }));
        state.notify_app_lifecycle(AppLifecyclePhase::Foreground);
        state.notify_app_lifecycle(AppLifecyclePhase::Inactive);
        assert_eq!(
            *events.borrow(),
            [
                (0, AppLifecyclePhase::Foreground),
                (1, AppLifecyclePhase::Inactive)
            ]
        );
    }

    #[test]
    fn memory_warning_callback_is_restored_after_dispatch() {
        let state = Rc::new(AndroidApplicationState::default());
        let warnings = Rc::new(Cell::new(0));
        state.memory_warning.set(Box::new({
            let state = Rc::downgrade(&state);
            let warnings = warnings.clone();
            move || {
                warnings.set(warnings.get() + 1);
                state.upgrade().unwrap().quit.set(Box::new(|| true));
            }
        }));
        state.notify_memory_warning();
        state.notify_memory_warning();
        assert_eq!(warnings.get(), 2);
        assert!(state.quit.take().is_some());
    }

    #[test]
    fn lifecycle_removal_survives_reentrant_dispatch() {
        let state = Rc::new(AndroidApplicationState::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        state.app_lifecycle.set(Box::new({
            let state = Rc::downgrade(&state);
            let events = events.clone();
            move |phase| {
                events.borrow_mut().push(phase);
                let state = state.upgrade().unwrap();
                state.app_lifecycle.take();
                state.notify_app_lifecycle(AppLifecyclePhase::Inactive);
            }
        }));
        state.notify_app_lifecycle(AppLifecyclePhase::Disconnected);
        state.notify_app_lifecycle(AppLifecyclePhase::Foreground);
        assert_eq!(*events.borrow(), [AppLifecyclePhase::Disconnected]);
    }

    #[test]
    fn repeated_phases_are_reported_once() {
        let state = AndroidApplicationState::default();
        let events = Rc::new(RefCell::new(Vec::new()));
        state.app_lifecycle.set(Box::new({
            let events = events.clone();
            move |phase| events.borrow_mut().push(phase)
        }));
        state.notify_app_lifecycle(AppLifecyclePhase::Active);
        state.notify_app_lifecycle(AppLifecyclePhase::Active);
        state.notify_app_lifecycle(AppLifecyclePhase::Inactive);
        state.notify_app_lifecycle(AppLifecyclePhase::Active);
        assert_eq!(
            *events.borrow(),
            [
                AppLifecyclePhase::Active,
                AppLifecyclePhase::Inactive,
                AppLifecyclePhase::Active
            ]
        );
    }

    #[test]
    fn activity_events_map_to_lifecycle_phases() {
        assert_eq!(
            lifecycle_phase(&MainEvent::Start),
            Some(AppLifecyclePhase::Foreground)
        );
        assert_eq!(
            lifecycle_phase(&MainEvent::GainedFocus),
            Some(AppLifecyclePhase::Active)
        );
        assert_eq!(
            lifecycle_phase(&MainEvent::LostFocus),
            Some(AppLifecyclePhase::Inactive)
        );
        assert_eq!(
            lifecycle_phase(&MainEvent::Pause),
            Some(AppLifecyclePhase::Inactive)
        );
        assert_eq!(
            lifecycle_phase(&MainEvent::Stop),
            Some(AppLifecyclePhase::Background)
        );
        assert_eq!(
            lifecycle_phase(&MainEvent::Destroy),
            Some(AppLifecyclePhase::Disconnected)
        );
        assert_eq!(lifecycle_phase(&MainEvent::LowMemory), None);
    }

    #[test]
    fn quit_callbacks_run_and_end_the_loop() {
        let state = AndroidApplicationState::default();
        let quits = Rc::new(Cell::new(0));
        state.quit.set(Box::new({
            let quits = quits.clone();
            move || {
                quits.set(quits.get() + 1);
                false
            }
        }));
        state.notify_quit();
        assert_eq!(quits.get(), 1);
        assert!(state.exit_requested.get());
    }

    #[test]
    fn application_callbacks_are_not_shared_between_states() {
        let first = AndroidApplicationState::default();
        let second = AndroidApplicationState::default();
        let warnings = Rc::new(Cell::new(0));
        first.memory_warning.set(Box::new({
            let warnings = warnings.clone();
            move || warnings.set(warnings.get() + 1)
        }));
        second.notify_memory_warning();
        assert_eq!(warnings.get(), 0);
        first.notify_memory_warning();
        assert_eq!(warnings.get(), 1);
    }
}
