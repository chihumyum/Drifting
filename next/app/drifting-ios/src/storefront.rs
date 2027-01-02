//! No Agent for an account in mainland China's App Store
//! (`dr_platform::storefront`).
//!
//! The first window is drawn by what the store said last time, or by the
//! phone's region when it has never answered. The store is asked as the app
//! starts and each time it comes back to the front, until it has once named
//! another country: from then on the Agent stays, also when the account goes
//! back to mainland China's store.

use std::time::Duration;

use dr_platform::storefront::{self, Asked};
use dr_shell::Settings;
use gpui::{App, AppLifecyclePhase};

/// The country the App Store named last, on this phone.
const KEPT: &str = "storefront";
/// How long before each time the store is asked, until it answers.
const AGAIN: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(4),
    Duration::from_secs(15),
    Duration::from_secs(60),
];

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
            let kept = kept(cx);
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

fn kept(cx: &App) -> Option<String> {
    Settings::device_memory(cx, KEPT)?
        .as_str()
        .map(str::to_owned)
}

/// Asks the store off the main thread and goes by its answer, unless it is
/// settled already. As the app starts it often has none yet, so it is asked
/// again a little later; when it never has one, what was known stands.
fn ask(cx: &mut App) {
    if storefront::settled(kept(cx).as_deref()) {
        return;
    }
    cx.spawn(async move |cx| {
        for wait in AGAIN {
            let executor = cx.background_executor().clone();
            executor.timer(wait).await;
            let answer = executor.spawn(async { storefront::store() });
            let Some(country) = answer.await else {
                continue;
            };
            cx.update(|cx| {
                // Another round may have settled it meanwhile.
                if storefront::settled(kept(cx).as_deref()) {
                    return;
                }
                let has = storefront::has_agent(Some(&country), None);
                log::info!("storefront: {country}, Agent: {has}");
                dr_ui::agent::set_shown(has, cx);
                Settings::set_device_memory(cx, KEPT, Some(country.into()));
            });
            return;
        }
        log::info!("storefront: no answer");
    })
    .detach();
}
