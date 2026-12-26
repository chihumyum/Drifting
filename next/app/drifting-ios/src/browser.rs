//! Signing in on a web page: `dr_view_account`'s browser over iOS's own
//! window for it (`dr_platform::web_sign_in`).

use dr_platform::web_sign_in::{self, Answer};
use futures::channel::oneshot;
use gpui::App;

use crate::files::shown;

/// The browser sign-in opens in the app from now on, not in Safari: its way
/// back needs no URL scheme of ours, which another build may have taken.
pub fn init(cx: &mut App) {
    dr_view_account::set_browser(
        |page, scheme, cx| {
            let (tx, rx) = oneshot::channel();
            cx.spawn(async move |cx| {
                let answer = shown(cx, move |done| web_sign_in::start(&page, scheme, done))
                    .await
                    .unwrap_or(Answer::Failed);
                tx.send(answer).ok();
            })
            .detach();
            rx
        },
        cx,
    );
}
