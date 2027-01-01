//! Room for the system's window buttons on an iPad.
//!
//! The app is an iPhone's, and an iPad runs it in a window of a phone's
//! size. From iPadOS 26 on that window has the system's own close, minimise
//! and zoom buttons over its upper left corner, which is where our way back
//! is: under them it cannot be touched. The safe area GPUI asks for does not
//! tell of them; UIKit does when it is asked for the region that keeps clear
//! of the corners. What that is more by goes into the safe area here, and
//! every view moves down with it.

use dr_shell::Workspace;
use gpui::{App, Window};
use objc2::{MainThreadMarker, runtime::NSObjectProtocol as _, sel};
use objc2_ui_kit::{UIDevice, UIView, UIViewLayoutRegion, UIViewLayoutRegionAdaptivityAxis};
use raw_window_handle::RawWindowHandle;

/// Every window keeps clear of the buttons from now on.
pub fn init(cx: &mut App) {
    let main = MainThreadMarker::new().expect("GPUI runs on the main thread");
    // An iPhone's app asks for the idiom and hears "phone" on an iPad too;
    // the model is the device's.
    if UIDevice::currentDevice(main).model().to_string() != "iPad" {
        return;
    }
    cx.observe_new(|_: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        // UIKit knows the corner once the view is on the screen.
        window.on_next_frame(|window, _| keep_clear(window));
        cx.observe_window_bounds(window, |_, window, _| keep_clear(window))
            .detach();
    })
    .detach();
}

fn keep_clear(window: &Window) {
    let Ok(RawWindowHandle::UiKit(raw)) =
        raw_window_handle::HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return;
    };
    // SAFETY: GPUI's view, alive as long as its window, which is alive here.
    let view = unsafe { raw.ui_view.cast::<UIView>().as_ref() };
    let Some(around) = view.window() else {
        return;
    };
    // iOS 26 on; before it there are no such buttons.
    if !around.respondsToSelector(sel!(edgeInsetsForLayoutRegion:)) {
        return;
    }
    let Some(controller) = around.rootViewController() else {
        return;
    };
    // Both are the window's own: what is added to its controller below is in
    // neither, so the buttons going away takes the room back.
    let clear = around.edgeInsetsForLayoutRegion(
        &UIViewLayoutRegion::safeAreaLayoutRegionWithCornerAdaptation(
            UIViewLayoutRegionAdaptivityAxis::Vertical,
        ),
    );
    let more = (clear.top - around.safeAreaInsets().top).max(0.0);
    let mut added = controller.additionalSafeAreaInsets();
    if (added.top - more).abs() > 0.5 {
        log::info!("the system's window buttons take {more} points");
        added.top = more;
        controller.setAdditionalSafeAreaInsets(added);
    }
}
