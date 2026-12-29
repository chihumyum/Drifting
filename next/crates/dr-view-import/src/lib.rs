//! Import a 0.1 source into a separately named library.
//! MappingChoices are explicit, pending is structured, and source/current
//! libraries stay intact. The cancellable background worker closes its target
//! before the shared release protocol performs a short controlled activation.

pub mod carry;
pub mod copy;
mod flow;
mod notices;
pub mod reimport;
mod view;

pub use flow::{
    Done, DoneBook, Failed, Found, FoundLibrary, LegacyImport, OFFERED, OFFERED_SIGNED_OUT,
    QUIT_WAIT_BOOK, Ready, Running, State, Unreadable, V1_DATA_DIR_ENV, find_libraries,
    find_local_libraries, v1_data_dir,
};
pub use notices::LEFT_BEHIND;

use gpui::{App, AppContext as _, Entity, Global};

struct Importer(Entity<LegacyImport>);

impl Global for Importer {}

/// Whether the import's dialog is the shell's dialog now.
struct Shown(bool);

impl Global for Shown {}

/// The app's one import (one at a time), once [`init`] ran.
pub fn importer(cx: &App) -> Option<Entity<LegacyImport>> {
    cx.try_global::<Importer>().map(|i| i.0.clone())
}

/// Takes the bookshelf's 「导入 · Drifting 0.1」 and shows the dialog as the
/// shell's modal dialog while an import is open; the first time the
/// bookshelf shows on a device with 0.1 libraries, the dialog shows by
/// itself ([`LegacyImport::offer`]). Once, after `dr_shell::init` and
/// `dr_view_shelf::init`.
pub fn init(cx: &mut App) {
    let entity = cx.new(LegacyImport::new);
    // The dialog shows while an import is open (not while only the system's
    // folder panel is up).
    cx.observe(&entity, |import, cx| {
        let open = !matches!(import.read(cx).state(), State::Idle | State::Picking);
        let shown = cx.try_global::<Shown>().is_some_and(|s| s.0);
        if open != shown {
            cx.set_global(Shown(open));
            if open {
                // Seen on this device: it does not offer itself again.
                let signed_out = match import.read(cx).state() {
                    State::Found(found) => found.sign_in,
                    State::Failed(failed) => failed.sign_in,
                    _ => false,
                };
                let seen = if signed_out {
                    OFFERED_SIGNED_OUT.into()
                } else {
                    true.into()
                };
                dr_shell::Settings::set_device_memory(cx, OFFERED, Some(seen));
                // In the window the author started it in.
                match import.read(cx).window() {
                    Some(window) => dr_shell::dialogs::show_in(window, cx, import.into()),
                    None => dr_shell::dialogs::show(cx, import.into()),
                }
            } else {
                dr_shell::dialogs::hide(cx, import.entity_id());
            }
        }
    })
    .detach();
    // A book an earlier import left unfinished: a reminder to carry it on.
    flow::check_unfinished(entity.clone(), cx);
    cx.set_global(Importer(entity));
    // Quitting: the import stops first, so its documents close and its
    // thread lets go of the library.
    dr_shell::release::before_release(cx, |cx| {
        let pending = importer(cx).and_then(|entity| {
            entity.update(cx, |import, cx| {
                import.told.releasing(cx);
                import.begin_drain()
            })
        });
        let wait = cx.background_spawn(async move {
            if let Some((thread, cancel)) = pending {
                flow::drain_worker(thread, cancel)?;
            }
            Ok(())
        });
        Box::pin(wait)
    });
    dr_shell::release::after_release(cx, |cx| {
        if let Some(entity) = importer(cx) {
            let waits = entity.update(cx, |import, cx| {
                import.end_drain();
                cx.notify();
                import.offer_again(cx)
            });
            if let Some(window) = waits {
                offer_in(window, cx);
            }
        }
    });
    // The bookshelf with no first run over it: the import offers itself.
    dr_shell::pages::after_first_run(cx, |window, cx| {
        offer_in(window.window_handle(), cx);
    });
    // The window an import is shown in was closed while it ran: its dialog is
    // in the next one, however that opens.
    cx.observe_new(|_: &mut dr_shell::Workspace, window, cx| {
        if let Some(window) = window {
            let window = window.window_handle();
            cx.defer(move |cx| show_again(window, cx));
        }
    })
    .detach();
    cx.on_action(|_: &dr_view_shelf::ImportLegacyLibrary, cx| {
        // GPUI has the window checked out while it dispatches; reach it once
        // the dispatch is over.
        dr_shell::menus::after_dispatch(cx, |cx| {
            let Some(entity) = importer(cx) else {
                return;
            };
            dr_shell::workspace::with_workspace(cx, move |_, window, cx| {
                entity.update(cx, |import, cx| import.choose(window, cx));
            });
        });
    });
}

/// Shows an open import in `window` when its own window is gone.
fn show_again(window: gpui::AnyWindowHandle, cx: &mut App) {
    let Some(entity) = importer(cx) else {
        return;
    };
    let import = entity.read(cx);
    let there = import.window();
    if !import.is_open() || there.is_some_and(|there| cx.windows().contains(&there)) {
        return;
    }
    dr_shell::workspace::with_workspace_in(window, cx, {
        let entity = entity.clone();
        move |_, window, cx| entity.update(cx, |import, cx| import.take_window(window, cx))
    });
    if entity.read(cx).is_open() {
        dr_shell::dialogs::show_in(window, cx, entity.into());
    }
}

/// Imports the 0.1 library `folder` stands for in the front window, as the
/// folder panel's choice would ([`LegacyImport::start`]): M41's restore
/// hands over a 0.1 backup it extracted (2026-12-17), removed once the import
/// is taken up and kept when it stops short. `false`, and nothing
/// happens, while an import is open or running, or with no window.
pub fn import_folder(folder: std::path::PathBuf, cx: &mut App) -> bool {
    let Some(entity) = importer(cx) else {
        return false;
    };
    let busy = {
        let import = entity.read(cx);
        import.is_open() || import.is_running()
    };
    if busy
        || dr_shell::release::is_releasing(cx)
        || dr_shell::workspace::active_workspace(cx).is_none()
    {
        return false;
    }
    dr_shell::workspace::with_workspace(cx, move |_, window, cx| {
        entity.update(cx, |import, cx| import.start_extracted(folder, window, cx));
    });
    true
}

/// [`LegacyImport::offer`] in `window`, once what is under way there is over
/// (the window being built, a first run's last click, a library swap).
fn offer_in(window: gpui::AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let Some(entity) = importer(cx) else {
            return;
        };
        dr_shell::workspace::with_workspace_in(window, cx, move |_, window, cx| {
            entity.update(cx, |import, cx| import.offer(window, cx));
        });
    });
}
