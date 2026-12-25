//! The screen's full frame rate.
//!
//! iOS holds an app on an iPhone to 60 frames a second twice over: until its
//! `Info.plist` says `CADisableMinimumFrameDurationOnPhone`, and until the
//! display link that asks for its frames names a higher rate. GPUI 0.3.0
//! makes that link without one and keeps it to itself, but UIKit hands it to
//! the scene delegate's `renderFrame:` with every frame, and there it is told
//! what it may run at. Measured on an iPhone 18 Pro Max
//! (docs/rust-rewrite/phone-ios.md).
//!
//! It asks for frames only while GPUI has something to draw, so a page being
//! read costs nothing.

use std::sync::OnceLock;

use gpui::App;
use objc2::runtime::{AnyClass, Imp, NSObject, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_foundation::NSProcessInfo;
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::UIScreen;

/// What Apple asks of what a finger moves: the most, and never under 80.
const LEAST: f32 = 80.0;

type RenderFrame = unsafe extern "C-unwind" fn(&NSObject, Sel, &CADisplayLink);

/// GPUI's own `renderFrame:`, and the most frames a second the screen has.
static GPUIS: OnceLock<(RenderFrame, f32)> = OnceLock::new();

/// Before the first frame.
#[allow(deprecated)] // `mainScreen`: an iPhone has one.
pub fn init(_: &mut App) {
    let main = MainThreadMarker::new().expect("GPUI runs on the main thread");
    let most = UIScreen::mainScreen(main).maximumFramesPerSecond();
    dr_app::probe::screen(
        most.max(0) as u64,
        NSProcessInfo::processInfo().isLowPowerModeEnabled(),
    );
    if most <= 60 {
        return;
    }
    let Some(method) = AnyClass::get(c"GPUIIosSceneDelegate")
        .and_then(|class| class.instance_method(sel!(renderFrame:)))
    else {
        log::warn!("GPUI's display link is not where it was; frames stay at 60");
        return;
    };
    // SAFETY: `render_frame` has the signature the method is declared with
    // (`fn render_frame(&self, _: &CADisplayLink)`), and calls what it takes
    // the place of. The main thread runs both.
    unsafe {
        let ours: RenderFrame = render_frame;
        let theirs = method.set_implementation(std::mem::transmute::<RenderFrame, Imp>(ours));
        GPUIS
            .set((std::mem::transmute::<Imp, RenderFrame>(theirs), most as f32))
            .ok();
    }
}

unsafe extern "C-unwind" fn render_frame(this: &NSObject, sel: Sel, link: &CADisplayLink) {
    let Some(&(theirs, most)) = GPUIS.get() else {
        return;
    };
    // GPUI makes another one when its scene comes back.
    if link.preferredFrameRateRange().preferred != most {
        link.setPreferredFrameRateRange(CAFrameRateRange::new(LEAST, most, most));
    }
    // SAFETY: the method this one took the place of, called as it was.
    unsafe { theirs(this, sel, link) }
}
