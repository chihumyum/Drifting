//! Tracks recent pointer/trackpad scrolling across the window so list rows
//! sliding under a stationary pointer do not trigger hover/glass animation
//! storms or hover-card timers.

use gpui::{App, DispatchPhase, Global, IntoElement, ScrollEvent, Styled as _, Task, canvas};

use crate::tokens::motion::dwell;

struct ScrollActivity {
    scrolling: bool,
    _clear: Option<Task<()>>,
}

impl Global for ScrollActivity {}

/// Records that a scroll event just occurred. [`is_scrolling`] stays true
/// until [`dwell::SCROLL_REST`] (180 ms) elapses with no further scroll events.
pub fn record(cx: &mut App) {
    let clear = cx.spawn(async move |cx| {
        cx.background_executor().timer(dwell::SCROLL_REST).await;
        cx.update(|cx| {
            if cx.has_global::<ScrollActivity>() {
                let state = cx.global_mut::<ScrollActivity>();
                state.scrolling = false;
                state._clear = None;
            }
        });
    });
    if cx.has_global::<ScrollActivity>() {
        let state = cx.global_mut::<ScrollActivity>();
        state.scrolling = true;
        state._clear = Some(clear);
    } else {
        cx.set_global(ScrollActivity {
            scrolling: true,
            _clear: Some(clear),
        });
    }
}

/// True while a list or pane is actively scrolling (or within
/// [`dwell::SCROLL_REST`] of the last scroll event).
pub fn is_scrolling(cx: &App) -> bool {
    cx.try_global::<ScrollActivity>()
        .is_some_and(|state| state.scrolling)
}

/// Zero-size element that registers a capture-phase scroll listener on the
/// window, recording every scroll gesture before inner lists consume it.
pub fn tracker() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    record(cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}
