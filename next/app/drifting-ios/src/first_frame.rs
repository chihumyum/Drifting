//! What is there before the app's first frame.
//!
//! iOS fades its launch screen out as soon as the scene is connected. GPUI
//! opens a window only on a later turn, and a tenth of a second can go by
//! until something is drawn in it: with nothing under the launch screen it
//! faded to black, and every start went from white through grey to the page.
//! So a window of the page's colour alone is there first. GPUI's stands on
//! it, of the same colour itself until its first frame covers that for good.

use std::cell::RefCell;

use dr_shell::Workspace;
use dr_ui::tokens::Rgb;
use dr_ui::{Appearance, Theme, ThemeSettings};
use gpui::App;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_ui_kit::{
    UIApplication, UIColor, UIUserInterfaceStyle, UIView, UIViewController, UIWindow, UIWindowScene,
};
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};

/// While the scene is being connected, before GPUI is asked for its window.
pub fn init(cx: &mut App) {
    let forced = cx
        .try_global::<ThemeSettings>()
        .and_then(|settings| settings.forced);
    let under = RefCell::new(page_alone(forced));
    cx.observe_new(move |_: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        if let Ok(RawWindowHandle::UiKit(raw)) =
            window.window_handle().map(|handle| handle.as_raw())
        {
            // SAFETY: GPUI's view, alive as long as its window, which is being
            // made here, on the main thread.
            let view = unsafe { raw.ui_view.cast::<UIView>().as_ref() };
            view.setBackgroundColor(Some(&color(Theme::of(window, cx).palette.page)));
        }
        if let Some(under) = under.take() {
            under.setHidden(true);
        }
    })
    .detach();
}

fn page_alone(forced: Option<Appearance>) -> Option<Retained<UIWindow>> {
    let main = MainThreadMarker::new()?;
    let scene = UIApplication::sharedApplication(main)
        .connectedScenes()
        .iter()
        .find_map(|scene| scene.downcast::<UIWindowScene>().ok())?;
    // SAFETY: on the main thread, as `main` says.
    let system = unsafe { scene.traitCollection().userInterfaceStyle() };
    let appearance = forced.unwrap_or(match system {
        UIUserInterfaceStyle::Dark => Appearance::Dark,
        _ => Appearance::Light,
    });
    let window = UIWindow::initWithWindowScene(UIWindow::alloc(main), &scene);
    window.setRootViewController(Some(&UIViewController::new(main)));
    window.setBackgroundColor(Some(&color(Theme::fixed(appearance).palette.page)));
    window.setHidden(false);
    Some(window)
}

fn color(rgb: Rgb) -> Retained<UIColor> {
    let [r, g, b] = rgb.to_u8().map(|part| f64::from(part) / 255.0);
    UIColor::colorWithRed_green_blue_alpha(r, g, b, 1.0)
}
