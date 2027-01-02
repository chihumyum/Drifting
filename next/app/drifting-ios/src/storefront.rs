//! No Agent for an account in mainland China's App Store
//! (`dr_platform::storefront`).
//!
//! The first window is drawn by what the store said last time, or by the
//! phone's region when it has never answered. The store is asked as the app
//! starts and each time it comes back to the front: an account can move to
//! another country, and the app follows without being installed again.

use dr_platform::storefront::{self, Asked};
use dr_shell::Settings;
use gpui::{App, AppLifecyclePhase};

/// The country the App Store named last, on this phone.
const KEPT: &str = "storefront";

/// Call once the shell has its settings, before the first window.
pub fn init(cx: &mut App) {
    match storefront::asked() {
        Asked::Nobody => {}
        Asked::Country(country) => {
            let has = storefront::has_agent(Some(&country), None);
            log::info!("storefront: {country} by the environment, Agent: {has}");
            dr_ui::agent::set_shown(has, cx);
        }
        Asked::Store => {
            let kept =
                Settings::device_memory(cx, KEPT).and_then(|kept| kept.as_str().map(str::to_owned));
            let has = storefront::has_agent(kept.as_deref(), storefront::region().as_deref());
            log::info!("storefront: kept {kept:?}, Agent: {has}");
            dr_ui::agent::set_shown(has, cx);
            ask(cx);
            cx.on_app_lifecycle(|phase, cx| {
                if matches!(phase, AppLifecyclePhase::Active) {
                    ask(cx);
                }
            })
            .detach();
        }
    }
}

/// Asks the store off the main thread and goes by its answer; without one
/// what was known stands.
fn ask(cx: &mut App) {
    let answer = cx
        .background_executor()
        .spawn(async { storefront::store() });
    cx.spawn(async move |cx| {
        let Some(country) = answer.await else {
            log::info!("storefront: no answer");
            return;
        };
        cx.update(|cx| {
            let has = storefront::has_agent(Some(&country), None);
            log::info!("storefront: {country}, Agent: {has}");
            dr_ui::agent::set_shown(has, cx);
            Settings::set_device_memory(cx, KEPT, Some(country.into()));
        });
    })
    .detach();
}
