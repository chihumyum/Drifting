//! The activity's window: a wgpu renderer on the activity's `ANativeWindow`.
//!
//! `open_window` creates the window once the activity has a surface. The
//! surface comes and goes with the activity: `TerminateWindow` releases it and
//! keeps the renderer, so the atlas survives, and `InitWindow` attaches a new
//! one. Only the main thread uses the window.

use super::{
    CallbackSlot,
    display::{self, AndroidDisplay},
    events::{self, BackStep, Consumer, Key, KeyPresses, Motion, Touches},
    insets::{self, RawInsets},
    jni, keymap, platform,
    text_input::TextInputState,
};
use crate::pinch::{Pinches, Reading};
use anyhow::{Context as _, Result};
use futures::channel::oneshot;
use gpui::{
    AnyWindowHandle, AppLifecyclePhase, Bounds, Capslock, DevicePixels, DispatchEventResult,
    GpuSpecs, Modifiers, ModifiersChangedEvent, Pixels, PlatformAtlas, PlatformDisplay,
    PlatformInput, PlatformInputHandler, PlatformWindow, Point, PromptButton, PromptLevel,
    RequestFrameOptions, Scene, Size, TextInputConfiguration, TextInputStateChange,
    WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowInsets,
    WindowVisibility, size,
};
use gpui_renderer_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig, wgpu};
use ndk::native_window::NativeWindow;
use raw_window_handle::{
    AndroidNdkWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle,
    RawWindowHandle, WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

/// An `ANativeWindow` as the handle that wgpu takes. The clone keeps the native
/// window alive while the renderer uses it.
#[derive(Clone, Debug)]
struct Surface(NativeWindow);

impl HasWindowHandle for Surface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

impl HasDisplayHandle for Surface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

/// The activity's window, as GPUI holds it.
pub(super) struct AndroidWindow {
    pub(super) state: Rc<AndroidWindowState>,
}

/// The window's state, shared with the platform's frame loop.
pub(super) struct AndroidWindowState {
    pub(super) handle: AnyWindowHandle,
    /// The surface's native window, while the activity has one.
    native_window: RefCell<Option<NativeWindow>>,
    gpu_context: GpuContext,
    renderer: RefCell<WgpuRenderer>,
    /// The drawable size in device pixels, and device pixels per logical pixel.
    physical_size: Cell<Size<DevicePixels>>,
    scale_factor: Cell<f32>,
    appearance: Cell<WindowAppearance>,
    active: Cell<bool>,
    visibility: Cell<WindowVisibility>,
    /// Whether the next frame repaints everything. It is set after a new
    /// surface, a size change and a renderer request.
    force_next_frame: Cell<bool>,
    /// Whether the last frame callback drew.
    drew: Cell<bool>,
    /// Whether a frame of this window has been presented. The first one is logged.
    first_frame_presented: Cell<bool>,
    input_handler: CallbackSlot<PlatformInputHandler>,
    request_frame_callback: CallbackSlot<Box<dyn FnMut(RequestFrameOptions)>>,
    input_callback: CallbackSlot<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>,
    active_status_callback: CallbackSlot<Box<dyn FnMut(bool)>>,
    hover_status_callback: CallbackSlot<Box<dyn FnMut(bool)>>,
    visibility_callback: CallbackSlot<Box<dyn FnMut(WindowVisibility)>>,
    resize_callback: CallbackSlot<Box<dyn FnMut(Size<Pixels>, f32)>>,
    appearance_changed_callback: CallbackSlot<Box<dyn FnMut()>>,
    insets_changed_callback: CallbackSlot<Box<dyn FnMut(WindowInsets)>>,
    close_callback: CallbackSlot<Box<dyn FnOnce()>>,
    /// The insets the activity reported, in physical pixels.
    insets: Cell<RawInsets>,
    /// The touches in progress, with the GPUI ids they were sent under.
    touches: RefCell<Touches>,
    pinches: RefCell<Pinches>,
    /// The key presses in progress, and who took each one.
    presses: RefCell<KeyPresses>,
    modifiers: Cell<Modifiers>,
    capslock: Cell<Capslock>,
    /// The position of the last touch, in logical pixels.
    mouse_position: Cell<Point<Pixels>>,
    /// Whether the app handles the system back action.
    back_enabled: Cell<bool>,
    back_callback: CallbackSlot<Box<dyn FnMut()>>,
    /// The soft keyboard's session, its pending state push and its configuration.
    pub(super) text_input: TextInputState,
}

/// What became of a key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyOutcome {
    /// GPUI took the key, so the system does not see it.
    Handled,
    /// The system handles the key.
    Unhandled,
    /// The back action took the key. The app's back handler runs after the
    /// input dispatch.
    Back,
}

impl AndroidWindow {
    /// Creates the window on the activity's surface. Creating the first
    /// renderer also creates the GPU context in `gpu_context`, which later
    /// renderers share.
    pub(super) fn new(
        handle: AnyWindowHandle,
        native_window: NativeWindow,
        gpu_context: GpuContext,
        insets: RawInsets,
    ) -> Result<Self> {
        let physical_size = physical_size(&native_window);
        let renderer = WgpuRenderer::new(
            gpu_context.clone(),
            &Surface(native_window.clone()),
            surface_config(physical_size),
            None,
        )
        .context("failed to create the wgpu renderer")?;
        let state = AndroidWindowState {
            handle,
            native_window: RefCell::new(Some(native_window)),
            gpu_context,
            renderer: RefCell::new(renderer),
            physical_size: Cell::new(physical_size),
            scale_factor: Cell::new(display::scale_factor_for_dpi(platform::density_dpi())),
            appearance: Cell::new(platform::system_appearance()),
            active: Cell::new(false),
            visibility: Cell::new(WindowVisibility::Visible),
            force_next_frame: Cell::new(true),
            drew: Cell::new(false),
            first_frame_presented: Cell::new(false),
            input_handler: CallbackSlot::default(),
            request_frame_callback: CallbackSlot::default(),
            input_callback: CallbackSlot::default(),
            active_status_callback: CallbackSlot::default(),
            hover_status_callback: CallbackSlot::default(),
            visibility_callback: CallbackSlot::default(),
            resize_callback: CallbackSlot::default(),
            appearance_changed_callback: CallbackSlot::default(),
            insets_changed_callback: CallbackSlot::default(),
            insets: Cell::new(insets),
            close_callback: CallbackSlot::default(),
            touches: RefCell::new(Touches::default()),
            pinches: RefCell::default(),
            presses: RefCell::new(KeyPresses::default()),
            modifiers: Cell::new(Modifiers::default()),
            capslock: Cell::new(Capslock::default()),
            mouse_position: Cell::new(Point::default()),
            back_enabled: Cell::new(false),
            back_callback: CallbackSlot::default(),
            text_input: TextInputState::default(),
        };
        Ok(Self {
            state: Rc::new(state),
        })
    }
}

impl AndroidWindowState {
    /// Whether the window has a surface to draw on.
    pub(super) fn has_surface(&self) -> bool {
        self.native_window.borrow().is_some()
    }

    pub(super) fn is_active(&self) -> bool {
        self.active.get()
    }

    /// Attaches the activity's new surface after `InitWindow`. The old wgpu
    /// surface is released first: Vulkan allows one surface per native window.
    pub(super) fn attach_surface(&self, native_window: NativeWindow) -> Result<()> {
        let instance = self
            .gpu_context
            .borrow()
            .as_ref()
            .context("the GPU context is missing")?
            .instance
            .clone();
        let config = surface_config(physical_size(&native_window));
        {
            let mut renderer = self.renderer.borrow_mut();
            renderer.unconfigure_surface();
            renderer.replace_surface(&Surface(native_window.clone()), config, &instance)?;
        }
        *self.native_window.borrow_mut() = Some(native_window);
        self.force_next_frame.set(true);
        Ok(())
    }

    /// Releases the surface after `TerminateWindow`. The renderer and its atlas
    /// stay, so the next surface needs no rebuild of the cached textures.
    pub(super) fn detach_surface(&self) {
        self.renderer.borrow_mut().unconfigure_surface();
        // The native window goes after the wgpu surface that was made from it.
        self.native_window.borrow_mut().take();
    }

    /// Reads the surface size and the density. Returns whether either changed.
    pub(super) fn refresh_geometry(&self) -> bool {
        let physical = match self.native_window.borrow().as_ref() {
            Some(native_window) => physical_size(native_window),
            None => return false,
        };
        let scale_factor = display::scale_factor_for_dpi(platform::density_dpi());
        if physical == self.physical_size.get() && scale_factor == self.scale_factor.get() {
            return false;
        }
        self.physical_size.set(physical);
        self.scale_factor.set(scale_factor);
        self.renderer.borrow_mut().update_drawable_size(physical);
        self.force_next_frame.set(true);
        true
    }

    /// Reads the system appearance. Returns whether it changed.
    pub(super) fn refresh_appearance(&self) -> bool {
        let appearance = platform::system_appearance();
        self.appearance.replace(appearance) != appearance
    }

    /// Asks for the next frame to repaint everything, as the surface needs.
    pub(super) fn request_full_frame(&self) {
        self.force_next_frame.set(true);
    }

    /// Runs GPUI's frame callback for a vsync. Returns whether it drew, or has
    /// to be asked again.
    pub(super) fn request_frame(&self) -> bool {
        self.drew.set(false);
        self.request_frame_callback.with(|callback| {
            let force_render = self.force_next_frame.replace(false);
            callback(RequestFrameOptions {
                force_render,
                ..Default::default()
            });
        });
        self.drew.get() || self.force_next_frame.get()
    }

    /// Tells GPUI the new size. The platform calls this after the event poll.
    pub(super) fn notify_resize(&self) {
        let size = self.logical_size();
        let scale_factor = self.scale_factor.get();
        self.resize_callback
            .with(|callback| callback(size, scale_factor));
    }

    pub(super) fn notify_appearance_changed(&self) {
        self.appearance_changed_callback.with(|callback| callback());
    }

    /// Stores the insets that the activity reported. A change tells GPUI and
    /// asks for a frame. The main loop calls it outside GPUI's callbacks.
    pub(super) fn set_insets(&self, raw: RawInsets) {
        if self.insets.replace(raw) == raw {
            return;
        }
        self.force_next_frame.set(true);
        let logical = self.logical_insets();
        self.insets_changed_callback
            .with(|callback| callback(logical));
    }

    /// The insets in logical pixels, at the window's current scale.
    fn logical_insets(&self) -> WindowInsets {
        insets::to_logical(self.insets.get(), self.scale_factor.get())
    }

    /// Runs the close callback once, when the activity is destroyed.
    pub(super) fn notify_close(&self) {
        if let Some(callback) = self.close_callback.take() {
            callback();
        }
    }

    /// Maps an activity lifecycle phase to the window's active and visibility
    /// states. Each state is reported only when it changes.
    pub(super) fn notify_app_phase(&self, phase: AppLifecyclePhase) {
        match phase {
            AppLifecyclePhase::Foreground => self.set_visibility(WindowVisibility::Visible),
            AppLifecyclePhase::Active => self.set_active(true),
            AppLifecyclePhase::Inactive => self.set_active(false),
            AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected => {
                self.set_active(false);
                self.set_visibility(WindowVisibility::Hidden);
            }
        }
    }

    fn set_active(&self, active: bool) {
        if self.active.replace(active) != active {
            // Hover follows activation. Update it first so activation observers see both change.
            self.hover_status_callback.with(|callback| callback(active));
            self.active_status_callback
                .with(|callback| callback(active));
        }
    }

    fn set_visibility(&self, visibility: WindowVisibility) {
        if self.visibility.replace(visibility) != visibility {
            self.visibility_callback
                .with(|callback| callback(visibility));
        }
    }

    /// Dispatches the touches of one `MotionEvent` to GPUI. Returns whether GPUI
    /// handled any of them.
    ///
    /// Drifting: two fingers that move apart or together are a pinch instead
    /// (`crate::pinch`), and GPUI's touches end where it begins.
    pub(super) fn handle_motion(&self, motion: &Motion) -> bool {
        let scale = self.scale_factor.get();
        let reading = match motion.pinch_change() {
            Some(change) => self
                .pinches
                .borrow_mut()
                .step(change, &motion.fingers(scale)),
            None => Reading::Touches,
        };
        let (touches, pinch) = match reading {
            Reading::Touches => (self.touches.borrow_mut().motion_events(motion, scale), None),
            Reading::Pinch(pinch) => {
                let begun = pinch.phase == gpui::TouchPhase::Started;
                let touches = begun.then(|| self.touches.borrow_mut().cancel(motion, scale));
                (touches.unwrap_or_default(), Some(pinch))
            }
            Reading::Nothing => return true,
        };
        let mut handled = pinch.is_some();
        for event in touches {
            self.mouse_position.set(event.position);
            handled |= events::is_handled(self.dispatch(PlatformInput::Touch(event)));
        }
        if let Some(pinch) = pinch {
            self.mouse_position.set(pinch.position);
            self.dispatch(PlatformInput::Pinch(pinch));
        }
        handled
    }

    /// Dispatches a key event to GPUI. The Back key goes to the back action or
    /// to the system, never to GPUI.
    pub(super) fn handle_key(&self, key: &Key) -> KeyOutcome {
        if key.key_code == keymap::AKEYCODE_BACK {
            return self.handle_back(key);
        }
        if events::is_system_key(key.key_code) {
            return KeyOutcome::Unhandled;
        }
        self.sync_modifiers(key.meta_state);
        match key.action {
            keymap::AKEY_EVENT_ACTION_DOWN => self.key_down(key),
            keymap::AKEY_EVENT_ACTION_UP => self.key_up(key),
            _ => KeyOutcome::Unhandled,
        }
    }

    /// Routes one event of the Back key. The back action takes the press when it
    /// is enabled and has a handler. Otherwise the system keeps the key, so the
    /// activity finishes unless the app takes it.
    fn handle_back(&self, key: &Key) -> KeyOutcome {
        let available = self.back_enabled.get() && self.back_callback.is_set();
        let held_by = self.presses.borrow().held_by(key.key_code);
        match events::back_step(key.action, key.repeat_count, available, held_by) {
            BackStep::Take => {
                self.presses
                    .borrow_mut()
                    .press(key.key_code, Some(Consumer::BackAction));
                KeyOutcome::Handled
            }
            BackStep::Run => {
                self.presses.borrow_mut().release(key.key_code);
                KeyOutcome::Back
            }
            BackStep::System => {
                // The system keeps the key, so no press of it is left with the app.
                self.presses.borrow_mut().release(key.key_code);
                KeyOutcome::Unhandled
            }
        }
    }

    fn key_down(&self, key: &Key) -> KeyOutcome {
        let Some(input) = events::key_input(key) else {
            return KeyOutcome::Unhandled;
        };
        let result = self.dispatch(input.clone());
        // A press that types its character is handled here, so the system does not
        // type it again.
        let typed = self.type_text(&input, result.as_ref());
        let consumer = (typed || events::is_handled(result)).then_some(Consumer::Gpui);
        if self.presses.borrow_mut().press(key.key_code, consumer) {
            KeyOutcome::Unhandled
        } else {
            KeyOutcome::Handled
        }
    }

    /// Types the character of a key press that the app did not take into the
    /// focused field. Returns whether text was typed.
    fn type_text(&self, input: &PlatformInput, result: Option<&DispatchEventResult>) -> bool {
        let has_input_handler = self.input_handler.is_set();
        let Some(text) = events::typed_text(input, result, has_input_handler) else {
            return false;
        };
        self.with_input_handler(|handler| handler.replace_text_in_range(None, text))
            .is_some()
    }

    fn key_up(&self, key: &Key) -> KeyOutcome {
        let consumer = self.presses.borrow_mut().release(key.key_code);
        // GPUI saw the key-down, or the system did, so the key-up goes the same way.
        if let Some(input) = events::key_input(key) {
            self.dispatch(input);
        }
        if consumer.is_some() {
            KeyOutcome::Handled
        } else {
            KeyOutcome::Unhandled
        }
    }

    /// Runs the app's back handler. Called outside the input dispatch.
    pub(super) fn notify_back(&self) {
        self.back_callback.with(|callback| callback());
    }

    /// Sends a modifier change to GPUI before the key event that caused it.
    fn sync_modifiers(&self, meta_state: i32) {
        let modifiers = keymap::android_meta_to_modifiers(meta_state);
        let capslock = Capslock {
            on: keymap::android_meta_caps_lock(meta_state),
        };
        if modifiers == self.modifiers.get() && capslock == self.capslock.get() {
            return;
        }
        self.modifiers.set(modifiers);
        self.capslock.set(capslock);
        self.dispatch(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
            modifiers,
            capslock,
        }));
    }

    fn dispatch(&self, input: PlatformInput) -> Option<DispatchEventResult> {
        self.input_callback.with(|callback| callback(input))
    }

    /// Sends a key press to GPUI: the key down, then the key up. The soft keyboard's
    /// Enter goes through here.
    pub(super) fn press_key(&self, key_code: i32) {
        for action in [keymap::AKEY_EVENT_ACTION_DOWN, keymap::AKEY_EVENT_ACTION_UP] {
            let key = Key {
                key_code,
                action,
                meta_state: 0,
                repeat_count: 0,
                unicode_char: 0,
            };
            if let Some(input) = events::key_input(&key) {
                self.dispatch(input);
            }
        }
    }

    /// Runs `callback` with the window's input handler, if GPUI has registered one.
    pub(super) fn with_input_handler<R>(
        &self,
        callback: impl FnOnce(&mut PlatformInputHandler) -> R,
    ) -> Option<R> {
        self.input_handler.with(callback)
    }

    fn surface(&self) -> Option<Surface> {
        self.native_window.borrow().clone().map(Surface)
    }

    fn logical_size(&self) -> Size<Pixels> {
        display::to_logical(self.physical_size.get(), self.scale_factor.get())
    }
}

/// The surface settings: opaque, with FIFO presentation. Many Android drivers
/// do not offer mailbox presentation, and the GL backend fails when a surface
/// is replaced with it.
fn surface_config(size: Size<DevicePixels>) -> WgpuSurfaceConfig {
    WgpuSurfaceConfig {
        size,
        transparent: false,
        preferred_present_mode: Some(wgpu::PresentMode::Fifo),
    }
}

fn physical_size(native_window: &NativeWindow) -> Size<DevicePixels> {
    size(
        DevicePixels(native_window.width()),
        DevicePixels(native_window.height()),
    )
}

impl Drop for AndroidWindowState {
    fn drop(&mut self) {
        // Release the surface-bound GPU resources before the native window goes.
        self.renderer.get_mut().destroy();
    }
}

impl HasWindowHandle for AndroidWindow {
    /// The raw handle of the surface's `ANativeWindow`.
    ///
    /// The handle is valid only while the surface exists. Android destroys the
    /// surface when the activity goes to the background (`TerminateWindow`), so a
    /// handle must not be used after that event. While the surface is detached
    /// this returns `Err(HandleError::Unavailable)`.
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        surface_handle(self.state.native_window.borrow().as_ref())
    }
}

/// The raw handle of `native_window`, or `Unavailable` when the surface is detached.
fn surface_handle<'a>(
    native_window: Option<&NativeWindow>,
) -> Result<WindowHandle<'a>, HandleError> {
    let native_window = native_window.ok_or(HandleError::Unavailable)?;
    let handle = AndroidNdkWindowHandle::new(native_window.ptr().cast());
    // SAFETY: the pointer is the `ANativeWindow` that the window holds while it
    // has a surface. `window_handle` returns `Unavailable` once that surface is
    // released, and callers must drop the handle before `TerminateWindow`.
    Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(handle)) })
}

impl HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

impl PlatformWindow for AndroidWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds {
            origin: Point::default(),
            size: self.state.logical_size(),
        }
    }

    fn is_maximized(&self) -> bool {
        // The window fills the screen.
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.state.logical_size()
    }

    fn resize(&mut self, _size: Size<Pixels>) {
        // The window is the activity's surface, whose size the system sets.
    }

    fn scale_factor(&self) -> f32 {
        self.state.scale_factor.get()
    }

    fn appearance(&self) -> WindowAppearance {
        self.state.appearance.get()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        let native_window = self.state.native_window.borrow();
        let native_window = native_window.as_ref()?;
        let display = AndroidDisplay::from_window(native_window, platform::density_dpi());
        Some(Rc::new(display) as Rc<dyn PlatformDisplay>)
    }

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {
        // A phone has one display, so the display does not change.
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.state.mouse_position.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.state.modifiers.get()
    }

    fn capslock(&self) -> Capslock {
        self.state.capslock.get()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        // GPUI registers the handler during the draw, so only the field's identity is
        // read here. The main loop reads the field's text.
        self.state
            .text_input
            .observe_focus(input_handler.focus_id());
        self.state.input_handler.set(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.state.input_handler.take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        // Android has no window-modal prompt, so GPUI shows none.
        None
    }

    fn activate(&self) {
        // The system brings the activity forward when the user returns to it.
    }

    fn is_active(&self) -> bool {
        self.state.is_active()
    }

    fn is_hovered(&self) -> bool {
        // The backend doesn't track the pointer, so hover follows activation.
        self.state.is_active()
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {
        // The window is always opaque.
    }

    fn set_title(&mut self, _title: &str) {
        // A phone window has no title bar.
    }

    fn minimize(&self) {
        // An app cannot minimize its own activity.
    }

    fn zoom(&self) {
        // The window is always fullscreen.
    }

    fn toggle_fullscreen(&self) {
        // The window is always fullscreen.
    }

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.state.request_frame_callback.set(callback);
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.state.input_callback.set(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.state.active_status_callback.set(callback);
    }

    fn visibility(&self) -> WindowVisibility {
        self.state.visibility.get()
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.state.visibility_callback.set(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.state.hover_status_callback.set(callback);
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.state.resize_callback.set(callback);
    }

    fn on_moved(&self, _callback: Box<dyn FnMut()>) {
        // The window does not move, so the callback is never called.
    }

    fn on_should_close(&self, _callback: Box<dyn FnMut() -> bool>) {
        // The user cannot close the window. Destroying the activity closes it.
    }

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        // A phone window has no controls of its own.
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.state.close_callback.set(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.state.appearance_changed_callback.set(callback);
    }

    fn draw(&self, scene: &Scene) {
        self.state.drew.set(true);
        let mut renderer = self.state.renderer.borrow_mut();
        if renderer.device_lost() {
            if let Some(surface) = self.state.surface() {
                if let Err(error) = renderer.recover(&surface) {
                    log::warn!("GPU recovery failed, will retry on the next frame: {error:#}");
                }
            }
            self.state.force_next_frame.set(true);
            return;
        }
        let presented = renderer.draw(scene);
        // GPUI 0.3.0 is not told whether the frame was shown, so a surface that
        // had no room for it is asked again here.
        if renderer.needs_redraw() || (!presented && self.state.native_window.borrow().is_some()) {
            self.state.force_next_frame.set(true);
        }
        if presented {
            // Logged once per window. A replaced surface keeps the window, so it does not log again.
            if !self.state.first_frame_presented.replace(true) {
                log::info!("the window presented its first frame");
            }
        }
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.state.renderer.borrow().sprite_atlas().clone()
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        // Subpixel text is not enabled on Android yet.
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.state.renderer.borrow().gpu_specs()
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {
        // The keyboard reads the selection from the text mirror, which the main
        // loop keeps current, and requests no cursor anchor. So the caret rectangle
        // is not sent to it.
    }

    fn insets(&self) -> WindowInsets {
        self.state.logical_insets()
    }

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.state.insets_changed_callback.set(callback);
    }

    fn show_soft_keyboard(&self) {
        jni::show_soft_keyboard();
    }

    fn hide_soft_keyboard(&self) {
        jni::hide_soft_keyboard();
    }

    fn text_input_state_changed(&self, change: TextInputStateChange) {
        // The keyboard follows the focus, as on iOS. GPUI calls this during its
        // update, so the state is pushed by the main loop, not here.
        match change {
            TextInputStateChange::FocusGained => {
                self.state.text_input.request_push();
                jni::show_soft_keyboard();
            }
            TextInputStateChange::FocusLost => {
                self.state.text_input.lose_focus();
                jni::hide_soft_keyboard();
            }
            TextInputStateChange::SelectionChanged | TextInputStateChange::ContentChanged => {
                self.state.text_input.request_push();
            }
        }
    }

    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.state.back_callback.set(callback);
    }

    fn set_back_enabled(&self, enabled: bool) {
        self.state.back_enabled.set(enabled);
    }

    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        self.state.text_input.set_configuration(&configuration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_surface_has_no_window_handle() {
        assert!(matches!(
            surface_handle(None),
            Err(HandleError::Unavailable)
        ));
    }
}
