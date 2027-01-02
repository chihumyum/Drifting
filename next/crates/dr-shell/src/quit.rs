//! Quitting.
//!
//! GPUI on macOS only hooks `applicationWillTerminate`, and gives the quit
//! callbacks 200 ms in all (`SHUTDOWN_TIMEOUT`); `app.run` never returns, so
//! nothing in `main` is dropped. So the work happens before the quit:
//!
//! 1. [`request`] (⌘Q, the menu) first awaits the shared release hooks,
//!    Markdown's final pass and fallible `release::after_drain` checkpoints,
//!    keeping the app visible and usable if durable preparation fails.
//!    A failed Markdown copy reports a notice and lets the other drains run.
//!    It then
//!    hides the app when the app asked
//!    for it with [`hide_first`] (F7: the hooks may take a moment, an update
//!    being put in place over a second, and a window standing frozen
//!    meanwhile looks hung; GPUI's test platform cannot hide, so tests and
//!    captures leave it off) and waits [`HIDING`] for the system to do it,
//!    runs every hook
//!    registered with [`before_quit`] (F2/F3's saving and the hand-over,
//!    sync's last push), then writes the settings file, then calls
//!    `cx.quit()`;
//! 2. the quit callback itself only sends queued crash reports, waiting at
//!    most 100 ms (f7-platform.md, 「退出时能做多少」).
//!
//! A request that comes while the library is being replaced is remembered,
//! and quits once the replacement is over.
//!
//! A quit the system starts (log out, the Dock's Quit) skips step 1: the app
//! can only answer it on the spot. Every commit is on disk already
//! (simplifications.md, section 1, item 6); the callback takes the words
//! still in a field, waits for their writes
//! ([`crate::release::store_when_going`]) and writes the layout and the
//! settings. A phone has no quit at all: see [`put_away`].

use std::time::Duration;

use gpui::{App, Global};

use crate::{Services, Settings};

/// The longest the quit callback waits for crash reports.
pub const CRASH_FLUSH: Duration = Duration::from_millis(100);

/// How long a quit goes on before the window says so.
const SAY_AFTER: Duration = Duration::from_millis(600);

type Hook = Box<dyn FnMut(&mut App)>;

#[derive(Default)]
struct Hooks(Vec<Hook>);

impl Global for Hooks {}

/// How long the hooks wait for the windows to go. Hiding is only a request:
/// the system carries it out from the event loop, which the hooks hold.
const HIDING: Duration = Duration::from_millis(100);

/// How the app hides itself before the hooks run.
struct HideFirst(std::rc::Rc<dyn Fn(&mut App)>);

impl Global for HideFirst {}

/// Asks [`request`] to hide the app before it runs the hooks. The app calls
/// it once at start-up.
pub fn hide_first(cx: &mut App) {
    hide_first_with(cx, |cx| {
        cx.hide();
        // GPUI's `hide` does nothing on Windows.
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| crate::tray::hide_window(window));
        }
    });
}

fn hide_first_with(cx: &mut App, hide: impl Fn(&mut App) + 'static) {
    cx.set_global(HideFirst(std::rc::Rc::new(hide)));
}

/// Runs `hook` when the author quits, before the app goes.
pub fn before_quit(cx: &mut App, hook: impl FnMut(&mut App) + 'static) {
    cx.default_global::<Hooks>().0.push(Box::new(hook));
}

/// Saves, hands over, then quits. Runs once the current dispatch is over:
/// ⌘Q arrives while a window is checked out, and saving needs every window.
pub fn request(cx: &mut App) {
    let Some(prepare) = crate::release::begin(cx) else {
        crate::release::quit_afterwards(cx);
        return;
    };
    // A copy started from now on waits for this one to go.
    dr_platform::single_instance::set_leaving(true);
    cx.defer(move |cx| {
        // The last upload may wait for a service that does not answer.
        let said = cx.spawn(async move |cx| {
            cx.background_executor().timer(SAY_AFTER).await;
            cx.update(|cx| {
                crate::workspace::with_workspace(cx, |ws, _, cx| {
                    ws.toast_quitting(crate::t(cx, dr_i18n::keys::shell_ui::QUITTING), cx)
                });
            });
        });
        cx.spawn(async move |cx| {
            let prepared = prepare.await;
            drop(said);
            if prepared.is_ok() {
                let hide = cx.update(|cx| cx.try_global::<HideFirst>().map(|h| h.0.clone()));
                if let Some(hide) = hide {
                    cx.update(|cx| hide(cx));
                    cx.background_executor().timer(HIDING).await;
                }
            }
            cx.update(|cx| match prepared {
                Ok(()) => run(cx),
                Err(error) => {
                    dr_platform::single_instance::set_leaving(false);
                    crate::tray::cancel_quit(cx);
                    crate::release::forget_quit(cx);
                    crate::release::finish(cx);
                    log::error!("could not prepare to quit: {error}");
                    // With the window closed there is nowhere to say it.
                    let window = crate::open_workspace(cx, |_, _| {});
                    cx.spawn(async move |cx| {
                        let Ok(window) = window.await else {
                            return;
                        };
                        cx.update(|cx| {
                            crate::workspace::update_workspace(window, cx, move |ws, _, cx| {
                                ws.toast_not_quit(stopped(&error, cx), cx)
                            })
                        });
                    })
                    .detach();
                }
            });
        })
        .detach();
    });
}

/// Why the app is still here, for the author. What a full disk refused comes
/// from wherever something was being written, in SQLite's words; so does what
/// a disk that went away refused (「database disk image is malformed」, of a
/// library that is whole). The log has those words.
fn stopped(error: &str, cx: &App) -> gpui::SharedString {
    use dr_i18n::keys::shell_ui as k;
    let why = if error.contains("disk is full") {
        crate::t(cx, k::DISK_FULL)
    } else if error.contains("sqlite: ") {
        crate::t(cx, dr_i18n::keys::common::SAVE_FAILED)
    } else {
        error.to_owned().into()
    };
    crate::strings::tf(cx, k::QUIT_STOPPED, &[("why", &why)])
}

/// As [`request`], without what could not be stored.
pub fn give_up(cx: &mut App) {
    if !crate::release::is_releasing(cx) {
        crate::release::give_up(cx);
        request(cx);
    }
}

fn run(cx: &mut App) {
    let mut hooks = std::mem::take(&mut cx.default_global::<Hooks>().0);
    for hook in &mut hooks {
        hook(cx);
    }
    cx.default_global::<Hooks>().0 = hooks;
    crate::workspace::save_all_layouts(cx);
    Settings::flush(cx);
    log::info!("quitting");
    cx.quit();
}

/// The system put the app away, as a phone does when the author goes to
/// another one. It may end it there and says nothing, so what a quit stores
/// last is stored now. Nothing is closed: the author may be back at once.
pub fn put_away(cx: &mut App) {
    crate::release::store_now(cx);
    // The day's words are counted from the index of what is written.
    if let Some(library) = cx.try_global::<Services>().and_then(|s| s.library.clone()) {
        library.index_open_documents();
    }
    dr_view_stats::flush(cx);
    crate::workspace::save_all_layouts(cx);
    Settings::flush(cx);
}

pub(crate) fn install(cx: &mut App) {
    cx.on_app_quit(|cx| {
        if !crate::release::is_releasing(cx) {
            crate::release::exit_now(cx);
            crate::workspace::save_all_layouts(cx);
            Settings::flush(cx);
        }
        if let Some(reports) = cx
            .try_global::<Services>()
            .and_then(|s| s.crash_reports.as_ref())
        {
            reports.flush(CRASH_FLUSH);
        }
        async {}
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;

    /// UPD-008, X-wnd-1: hiding is only asked for, so the hooks (an update
    /// put in place) wait until the event loop has carried it out.
    #[gpui::test]
    fn the_windows_go_before_the_hooks_hold_the_event_loop(cx: &mut TestAppContext) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            crate::init(
                crate::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services::default(),
                crate::SettingsFile::in_memory(),
                cx,
            );
            let hidden = seen.clone();
            hide_first_with(cx, move |cx| {
                hidden.borrow_mut().push("hidden");
                let looped = hidden.clone();
                cx.spawn(async move |_| looped.borrow_mut().push("event loop"))
                    .detach();
            });
            let hook = seen.clone();
            before_quit(cx, move |_| hook.borrow_mut().push("hook"));
            request(cx);
        });
        cx.run_until_parked();
        assert_eq!(*seen.borrow(), ["hidden", "event loop"]);
        cx.executor().advance_clock(HIDING);
        cx.run_until_parked();
        assert_eq!(*seen.borrow(), ["hidden", "event loop", "hook"]);
    }

    /// SAF-012: what the disk of the library refused is said in the App's
    /// words, not in SQLite's.
    #[gpui::test]
    fn a_library_that_takes_nothing_is_said_in_words(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::init(
                crate::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services::default(),
                crate::SettingsFile::in_memory(),
                cx,
            );
            let said = stopped("sqlite: database disk image is malformed", cx);
            assert!(!said.contains("sqlite"), "{said}");
            let failed = crate::t(cx, dr_i18n::keys::common::SAVE_FAILED);
            assert!(said.contains(failed.as_ref()), "{said}");
            let full = stopped("sqlite: database or disk is full", cx);
            assert!(!full.contains("sqlite") && full != said, "{full}");
        });
    }
}
