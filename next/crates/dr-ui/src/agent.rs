//! Whether the Agent is in this app.
//!
//! It is, everywhere but in the iPhone app of someone whose App Store is
//! mainland China's (`dr_platform::storefront`; docs/rust-rewrite/phone-ios.md,
//! 「中国大陆区没有 Agent」). There nothing leads to it and nothing tells of
//! it: whatever draws a way to it, or a setting of it, asks [`shown`]. What
//! only a computer draws need not.

use gpui::{App, Context, Global, Subscription, Window};

struct Shown(bool);

impl Global for Shown {}

/// Whether the Agent, and every way to it, is drawn.
pub fn shown(cx: &App) -> bool {
    cx.try_global::<Shown>().is_none_or(|shown| shown.0)
}

/// Puts the Agent in the app or takes it out, while it runs too: every
/// window is drawn again. Returns whether that changed anything.
pub fn set_shown(shown: bool, cx: &mut App) -> bool {
    if self::shown(cx) == shown {
        return false;
    }
    cx.set_global(Shown(shown));
    cx.refresh_windows();
    true
}

/// Calls `changed` whenever the Agent comes or goes.
pub fn observe_in<V: 'static>(
    window: &Window,
    cx: &mut Context<V>,
    changed: impl FnMut(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Subscription {
    cx.observe_global_in::<Shown>(window, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn it_is_there_unless_it_was_taken_out(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert!(shown(cx));
            assert!(!set_shown(true, cx));
            assert!(set_shown(false, cx));
            assert!(!shown(cx));
            assert!(!set_shown(false, cx));
            assert!(set_shown(true, cx));
            assert!(shown(cx));
        });
    }
}
