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

It was written against upstream's `main`, sixty commits after `v0.3.0`. Here
it is fitted to the released GPUI the workspace pins:

- `platform.rs`, `window.rs`, `fonts.rs`: the methods 0.3.0's traits have and
  `main`'s have not, and the other way round.
- `src/queue.rs`: GPUI's task queue is not in 0.3.0's build for Android.
- `events.rs`: 0.3.0's `TouchEvent` carries no time, so the sample times and
  the clock they were read on are gone.
- `window.rs`, `draw`: 0.3.0 is not told whether a frame was shown; one that
  was not is asked for again.
- `parking_lot` is 0.12, the one the workspace has.

And what it does more:

- `src/pinch.rs`, and where `window.rs` and `events.rs` ask it: two fingers
  are GPUI's `PinchEvent`. Android's `NativeActivity` gives touches to native
  code alone, so nothing outside the backend can read them.
- `src/keyboard.rs`, and where `text_input.rs` asks it: the app says which
  input is an address or a number, and the system brings up the keyboard for
  it.
- `src/pace.rs`, and where `application.rs` and `window.rs` ask it: a window
  with nothing to draw is asked for a frame ten times a second instead of at
  every vsync.
- `GpuiActivity.java`: the height the keyboard will have, which the system
  applies once before it moves, is not reported; the way there is.
- `GpuiActivity.java`: a keyboard that asks for the extracted text, and to be
  told of its changes, gets it. Doubao's voice input finds the caret so.
- `platform.rs`: an address that no app opens is not written to the log.
- The crate's name, and `gpui_platform_android`'s examples are left out.

Everything else is upstream's, unchanged. Keep it so: a difference is one more
thing to carry over.

## A newer GPUI

When the workspace moves to a newer release, take away what was fitted above
as far as that release has it. For a newer backend copy `src/` and `java/`
again from its commit and put back the differences (`git diff` against that
commit shows them). If GPUI gets an Android backend of its own, this crate
goes.
