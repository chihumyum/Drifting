# gpui-android

GPUI's Android backend, kept here until GPUI has one of its own.

It is `crates/gpui_platform_android` of
[zed-industries/gpui#861](https://github.com/zed-industries/gpui/pull/861) by
fardad-dev, as of commit `036fc7063e0a79d535a34f17baeb87d36eceac0a`. That pull
request is open and nobody has reviewed it; parts of it came from gpui-mobile.
The licence is Apache-2.0, as there (`LICENSE-APACHE`).

An app needs no patched GPUI for it: it starts GPUI with
`gpui::Application::with_platform(gpui_android::current_platform(false))`.

## What is ours

- `src/pinch.rs`, and where `window.rs` and `events.rs` ask it: two fingers
  are GPUI's `PinchEvent`. Android's `NativeActivity` gives touches to native
  code alone, so nothing outside the backend can read them.
- `platform.rs`: an address that no app opens is not written to the log.
- The crate's name, and `gpui_platform_android`'s examples are left out.

Everything else is upstream's, unchanged. Keep it so: a difference is one more
thing to carry over.

## A newer upstream

Copy `src/` and `java/` again from the new commit, put back the differences
above (`git diff` shows them), and set the same commit for every GPUI entry in
`next/Cargo.toml`. If GPUI gets an Android backend of its own, this crate goes.
