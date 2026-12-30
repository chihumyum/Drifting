//! Which way two fingers lie on the trackpad while they pinch: one over the
//! other, or side by side (2026-12-30, the author, of the bottom bar's
//! lanes: 「竖着触控板Zoom就垂直放大，横着Zoom就横向放大」).
//!
//! A pinch says only by how much it zooms. On macOS the fingers themselves
//! come in events of their own, to a view that asked for them: [`listen`]
//! asks, [`pinch_axis`] tells. Windows' and Linux's pinches say nothing of
//! the fingers, and there it is `None`.

use std::rc::Rc;

use gpui::{App, Axis, Global, Window};

struct Hook(Rc<dyn Fn() -> Option<Axis>>);
impl Global for Hook {}

/// Tests' stand-in for the fingers on the trackpad.
pub fn set_pinch_axis(cx: &mut App, f: impl Fn() -> Option<Axis> + 'static) {
    cx.set_global(Hook(Rc::new(f)));
}

/// How the fingers now on the trackpad lie, if the system tells: `Vertical`
/// for one over the other. Ask as a pinch begins and keep the answer to its
/// end; the fingers turn a little under way.
pub fn pinch_axis(cx: &App) -> Option<Axis> {
    match cx.try_global::<Hook>() {
        Some(hook) => (hook.0)(),
        None => system::fingers_lie(),
    }
}

/// Has the system send `window` the fingers on the trackpad. Asked again it
/// does nothing.
pub fn listen(window: &Window) {
    system::listen(window);
}

/// The longer side of the box round `fingers` (in the trackpad's own
/// measure); nothing for fewer than two, or two in one place.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn lie(fingers: &[(f64, f64)]) -> Option<Axis> {
    if fingers.len() < 2 {
        return None;
    }
    let span = |of: fn(&(f64, f64)) -> f64| {
        let all = fingers.iter().map(of);
        all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
    };
    let (across, up) = (span(|f| f.0), span(|f| f.1));
    if across.max(up) <= 0.0 {
        None
    } else if up > across {
        Some(Axis::Vertical)
    } else {
        Some(Axis::Horizontal)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::cell::{Cell, RefCell};
    use std::ptr::NonNull;

    use gpui::{Axis, Window};
    use objc2_app_kit::{
        NSEvent, NSEventMask, NSEventType, NSTouchPhase, NSTouchType, NSTouchTypeMask, NSView,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    thread_local! {
        /// Where the fingers were in the last event that told of them.
        static FINGERS: RefCell<Vec<(f64, f64)>> = const { RefCell::new(Vec::new()) };
        static HEARD: Cell<bool> = const { Cell::new(false) };
        /// Two fingers have been told of: said once in the log, so a report
        /// that the lanes do not zoom shows whether the system told.
        static TOLD: Cell<bool> = const { Cell::new(false) };
    }

    pub fn fingers_lie() -> Option<Axis> {
        FINGERS.with_borrow(|fingers| super::lie(fingers))
    }

    pub fn listen(window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return; // GPUI test windows have no native handle.
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: GPUI's own view, alive as long as `window`, on the main
        // thread, where GPUI draws.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let asked = view.allowedTouchTypes();
        if !asked.contains(NSTouchTypeMask::Indirect) {
            view.setAllowedTouchTypes(asked | NSTouchTypeMask::Indirect);
        }
        if HEARD.replace(true) {
            return;
        }
        let hear = block2::RcBlock::new(|event: NonNull<NSEvent>| {
            // SAFETY: AppKit's event, alive for the call.
            note(unsafe { event.as_ref() });
            event.as_ptr()
        });
        // SAFETY: the block gives back the event it was given. AppKit keeps
        // the monitor to the end of the process, as it is meant to be.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::Gesture, &hear)
        };
        if monitor.is_none() {
            log::warn!("the trackpad's fingers cannot be heard: a pinch zooms sideways only");
        }
        std::mem::forget(monitor);
    }

    fn note(event: &NSEvent) {
        // Only this kind of event may be asked for its fingers.
        if event.r#type() != NSEventType::Gesture {
            return;
        }
        let fingers: Vec<_> = event
            .touchesMatchingPhase_inView(NSTouchPhase::Touching, None)
            .iter()
            // A finger on a screen has no place on a trackpad: AppKit raises.
            .filter(|touch| touch.r#type() == NSTouchType::Indirect)
            .map(|touch| {
                let (at, pad) = (touch.normalizedPosition(), touch.deviceSize());
                (at.x * pad.width, at.y * pad.height)
            })
            .collect();
        if fingers.len() > 1 && !TOLD.replace(true) {
            log::info!("the trackpad tells how two fingers lie");
        }
        FINGERS.set(fingers);
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    pub fn fingers_lie() -> Option<gpui::Axis> {
        None
    }

    pub fn listen(_: &gpui::Window) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_fingers_lie_the_way_they_are_further_apart() {
        // One over the other, whichever is named first, and not quite plumb.
        assert_eq!(lie(&[(100.0, 40.0), (118.0, 160.0)]), Some(Axis::Vertical));
        assert_eq!(lie(&[(118.0, 160.0), (100.0, 40.0)]), Some(Axis::Vertical));
        assert_eq!(lie(&[(60.0, 90.0), (190.0, 110.0)]), Some(Axis::Horizontal));
        // Neither way more than the other: the zoom everyone knows.
        assert_eq!(lie(&[(10.0, 10.0), (50.0, 50.0)]), Some(Axis::Horizontal));
        for untold in [&[][..], &[(1.0, 2.0)], &[(5.0, 5.0), (5.0, 5.0)]] {
            assert_eq!(lie(untold), None, "{untold:?}");
        }
    }
}
