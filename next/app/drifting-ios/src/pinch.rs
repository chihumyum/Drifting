//! Two fingers zoom.
//!
//! GPUI 0.3.0 follows one finger and leaves the others out, but it has an
//! event for a pinch, which a Mac's trackpad sends it. Here UIKit's own
//! recognizer, laid on GPUI's view, sends the same event: whatever answers
//! to a trackpad's pinch answers to two fingers. When it begins it takes the
//! fingers over, and UIKit tells the view that its touches are cancelled, so
//! what one finger had begun (a pan, a hold) ends there.
//!
//! UIKit asks the view under the fingers whether a recognizer may begin
//! (`gestureRecognizerShouldBegin:`), whichever view that recognizer is on.
//! GPUI's view answers for its back gesture alone and says no to every
//! other, so the pinch is let through before GPUI is asked.

use std::cell::RefCell;
use std::sync::OnceLock;

use dr_shell::Workspace;
use dr_ui::touch::Fingers;
use gpui::{AnyWindowHandle, App, AppContext as _, AsyncApp, PlatformInput, TouchPhase, point, px};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, NSObjectProtocol, Sel};
use objc2::{
    ClassType as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    sel,
};
use objc2_ui_kit::{
    UIGestureRecognizer, UIGestureRecognizerState, UIPinchGestureRecognizer, UIView,
};
use raw_window_handle::RawWindowHandle;

thread_local! {
    /// UIKit keeps no hold on a recognizer's target.
    static TARGETS: RefCell<Vec<Retained<Target>>> = const { RefCell::new(Vec::new()) };
}

type ShouldBegin = unsafe extern "C-unwind" fn(&UIView, Sel, &UIGestureRecognizer) -> Bool;

/// GPUI's own `gestureRecognizerShouldBegin:`.
static GPUIS: OnceLock<ShouldBegin> = OnceLock::new();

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
            let_through(AnyObject::class(view));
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

/// `view`'s class, GPUI's, lets a pinch begin.
fn let_through(view: &AnyClass) {
    let asked = sel!(gestureRecognizerShouldBegin:);
    // One that has no answer of its own has UIKit's: yes.
    let theirs = view.instance_method(asked);
    let uikits = UIView::class().instance_method(asked);
    let (Some(theirs), None) = (theirs, GPUIS.get()) else {
        return;
    };
    if uikits.is_some_and(|uikits| std::ptr::eq(uikits, theirs)) {
        return;
    }
    // SAFETY: `should_begin` has the signature the method is declared with
    // (`fn(&self, &UIGestureRecognizer) -> bool`), and calls what it takes the
    // place of. The main thread runs both.
    unsafe {
        let ours: ShouldBegin = should_begin;
        let theirs = theirs.set_implementation(std::mem::transmute::<ShouldBegin, Imp>(ours));
        GPUIS
            .set(std::mem::transmute::<Imp, ShouldBegin>(theirs))
            .ok();
    }
}

unsafe extern "C-unwind" fn should_begin(
    this: &UIView,
    sel: Sel,
    recognizer: &UIGestureRecognizer,
) -> Bool {
    if recognizer.isKindOfClass(UIPinchGestureRecognizer::class()) {
        return Bool::YES;
    }
    match GPUIS.get() {
        // SAFETY: the method this one took the place of, called as it was.
        Some(theirs) => unsafe { theirs(this, sel, recognizer) },
        None => Bool::YES,
    }
}

struct Ivars {
    window: AnyWindowHandle,
    cx: AsyncApp,
    fingers: RefCell<Fingers>,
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
            fingers: RefCell::default(),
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
        let at = recognizer.locationInView(recognizer.view().as_deref());
        let Some(event) = ivars.fingers.borrow_mut().step(
            phase,
            recognizer.numberOfTouches(),
            recognizer.scale(),
            point(px(at.x as f32), px(at.y as f32)),
        ) else {
            return;
        };
        let sent = ivars
            .cx
            .clone()
            .update_window(ivars.window, |_, window, cx| {
                window.dispatch_event(PlatformInput::Pinch(event), cx);
            });
        if let Err(gone) = sent {
            log::debug!("a pinch after its window: {gone}");
        }
    }
}
