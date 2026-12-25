//! Two fingers zoom.
//!
//! GPUI 0.3.0 follows one finger and leaves the others out, but it has an
//! event for a pinch, which a Mac's trackpad sends it. Here UIKit's own
//! recognizer, laid on GPUI's view, sends the same event: whatever answers
//! to a trackpad's pinch answers to two fingers. When it begins it takes the
//! fingers over, and UIKit tells the view that its touches are cancelled, so
//! what one finger had begun (a pan, a hold) ends there.

use std::cell::{Cell, RefCell};

use dr_shell::Workspace;
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, PinchEvent, PlatformInput, TouchPhase, point,
    px,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_ui_kit::{UIGestureRecognizerState, UIPinchGestureRecognizer, UIView};
use raw_window_handle::RawWindowHandle;

thread_local! {
    /// UIKit keeps no hold on a recognizer's target.
    static TARGETS: RefCell<Vec<Retained<Target>>> = const { RefCell::new(Vec::new()) };
}

/// Every window's view answers to two fingers from now on.
pub fn init(cx: &mut App) {
    cx.observe_new(|_: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let Ok(RawWindowHandle::UiKit(raw)) =
            raw_window_handle::HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
        else {
            log::warn!("the window has no view to pinch");
            return;
        };
        let main = MainThreadMarker::new().expect("GPUI runs on the main thread");
        let target = Target::new(main, window.window_handle(), cx.to_async());
        // SAFETY: GPUI's view, alive as long as its window, which is alive
        // here; `target` answers `pinched:` and is kept in `TARGETS`.
        unsafe {
            let view = raw.ui_view.cast::<UIView>().as_ref();
            let object: &AnyObject = &target;
            let recognizer = UIPinchGestureRecognizer::initWithTarget_action(
                UIPinchGestureRecognizer::alloc(main),
                Some(object),
                Some(sel!(pinched:)),
            );
            view.addGestureRecognizer(&recognizer);
        }
        TARGETS.with_borrow_mut(|targets| targets.push(target));
    })
    .detach();
}

struct Ivars {
    window: AnyWindowHandle,
    cx: AsyncApp,
    /// The recognizer's scale when it last spoke: it counts from the start
    /// of the pinch, GPUI from the last step.
    scale: Cell<f64>,
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no
    // `Drop`.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftingPinchTarget"]
    #[ivars = Ivars]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(pinched:))]
        fn pinched(&self, recognizer: &UIPinchGestureRecognizer) {
            self.step(recognizer);
        }
    }
);

impl Target {
    fn new(main: MainThreadMarker, window: AnyWindowHandle, cx: AsyncApp) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Ivars {
            window,
            cx,
            scale: Cell::new(1.0),
        });
        // SAFETY: NSObject's plain initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn step(&self, recognizer: &UIPinchGestureRecognizer) {
        let ivars = self.ivars();
        let phase = match recognizer.state() {
            UIGestureRecognizerState::Began => TouchPhase::Started,
            UIGestureRecognizerState::Changed => TouchPhase::Moved,
            UIGestureRecognizerState::Ended => TouchPhase::Ended,
            UIGestureRecognizerState::Cancelled | UIGestureRecognizerState::Failed => {
                TouchPhase::Cancelled
            }
            _ => return,
        };
        if phase == TouchPhase::Started {
            ivars.scale.set(1.0);
        }
        // A finger lifted: what is left is where the other one is.
        if phase == TouchPhase::Moved && recognizer.numberOfTouches() < 2 {
            return;
        }
        let scale = recognizer.scale();
        let delta = scale / ivars.scale.replace(scale).max(f64::EPSILON) - 1.0;
        let at = recognizer.locationInView(recognizer.view().as_deref());
        let event = PlatformInput::Pinch(PinchEvent {
            position: point(px(at.x as f32), px(at.y as f32)),
            delta: delta as f32,
            modifiers: Default::default(),
            phase,
        });
        let sent = ivars
            .cx
            .clone()
            .update_window(ivars.window, |_, window, cx| {
                window.dispatch_event(event, cx);
            });
        if let Err(gone) = sent {
            log::debug!("a pinch after its window: {gone}");
        }
    }
}
