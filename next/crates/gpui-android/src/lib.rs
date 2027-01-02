//! GPUI's Android backend.
//!
//! This crate connects GPUI to Android through the NDK. It provides the app
//! entry point and main loop, the platform with its clipboard, URL and
//! appearance access, the task dispatcher that drives GPUI's executors on the
//! main thread and on background threads, the display model, and the mapping
//! from Android key codes to GPUI keystrokes.
//!
//! It is `gpui_platform_android` of zed-industries/gpui's pull request 861,
//! kept here with the changes README.md lists. On any other target it is
//! empty but for the tests of `keyboard`, `pace`, `pinch` and `queue`.

// Upstream writes these its own way, and its files stay as they came.
#[allow(
    clippy::collapsible_if,
    clippy::redundant_closure,
    clippy::single_match,
    clippy::type_complexity
)]
#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod keyboard;
#[cfg(any(target_os = "android", test))]
mod pace;
#[cfg(any(target_os = "android", test))]
mod pinch;
#[cfg(any(target_os = "android", test))]
mod queue;

#[cfg(target_os = "android")]
pub use android::{current_platform, init};
#[cfg(target_os = "android")]
pub use keyboard::{Keyboard, choose_keyboards};
