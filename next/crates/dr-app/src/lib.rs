//! What the desktop app (`app/drifting`) and the phone app
//! (`app/drifting-ios`) put together the same way: opening the library on
//! its own thread with this device's identity ([`library`]), Hosted sync
//! ([`sync`]), the views the shell hosts ([`views`]), and the development
//! switches and probes both read.
//!
//! What only one of them has stays in its own crate: the MCP server and its
//! bridge, the single running copy, the notification area, the updater and
//! ⌘Q's hiding on the desktop; saving when the system puts the app away on
//! the phone.

pub mod library;
mod markdown_folder;
pub mod probe;
mod rescued;
pub mod sync;
mod take_over;

use std::path::Path;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dr_platform::crash::CrashReporting;
use dr_platform::{AppDirs, Identity};
use dr_shell::library_failure::LibraryFailure;
pub use dr_store::machine::set_app_device_id;
use gpui::{App, AppContext as _};

/// The development switch: `DRIFTING_APPEARANCE=light|dark` forces one
/// appearance without touching the system setting or the stored theme.
pub const APPEARANCE_ENV: &str = "DRIFTING_APPEARANCE";
/// The development switch: `DRIFTING_BOOK=<id or name>` opens that book
/// straight away instead of the bookshelf.
pub const BOOK_ENV: &str = "DRIFTING_BOOK";

/// The appearance [`APPEARANCE_ENV`] asks for.
pub fn forced_appearance() -> Option<dr_ui::Appearance> {
    match std::env::var(APPEARANCE_ENV).ok().as_deref().map(str::trim) {
        Some("light") => Some(dr_ui::Appearance::Light),
        Some("dark") => Some(dr_ui::Appearance::Dark),
        None | Some("" | "system") => None,
        Some(other) => {
            eprintln!("{APPEARANCE_ENV}={other:?} is not light, dark or system; ignored");
            None
        }
    }
}

/// The book [`BOOK_ENV`] asks for.
pub fn book_from_env() -> Option<String> {
    std::env::var(BOOK_ENV)
        .ok()
        .filter(|book| !book.trim().is_empty())
}

type Opened = (dr_workspace::Result<dr_workspace::Workspace>, Duration);

/// The library opening on its own thread while the system launches the app,
/// with this device's identity from the data folder
/// ([`library::open_active`]). `None` inside: there is no data folder.
pub struct OpeningLibrary(Option<std::io::Result<JoinHandle<Opened>>>);

impl OpeningLibrary {
    pub fn start(dirs: Option<&AppDirs>, app_version: &'static str) -> Self {
        Self(dirs.map(|dirs| {
            let data = dirs.own.clone();
            std::thread::Builder::new()
                .name("library-open".into())
                .spawn(move || {
                    let started = Instant::now();
                    let opened = library::open_active(&data, app_version);
                    (opened, started.elapsed())
                })
        }))
    }

    /// The library, or why there is none: the window then shows the page
    /// that says so (`dr_shell::library_failure`), never an empty bookshelf.
    pub fn finish(
        self,
        data: Option<&Path>,
        crash_reports: &CrashReporting,
    ) -> (Option<dr_workspace::Workspace>, Option<LibraryFailure>) {
        match self.0 {
            Some(Ok(thread)) => match thread.join() {
                Ok((Ok(lib), took)) => {
                    log::info!("the library is open after {} ms", took.as_millis());
                    probe::library_opened(took);
                    (Some(lib), None)
                }
                Ok((Err(error), _)) => {
                    let code = library::open_failure_code(&error);
                    log::error!("the library could not be opened: {error} ({code})");
                    crash_reports.report_integrity(&format!("library-open-failed:{code}"));
                    (None, Some(library::failure(&error, data)))
                }
                Err(_) => {
                    log::error!("opening the library panicked");
                    crash_reports.report_integrity("library-open-panicked");
                    (None, Some(library::other_failure("panicked", data)))
                }
            },
            Some(Err(error)) => {
                log::error!("could not start opening the library: {error}");
                (None, Some(library::other_failure("not-started", data)))
            }
            None => {
                log::error!("there is no data folder, so no library");
                (None, Some(library::other_failure("no-data-folder", None)))
            }
        }
    }
}

/// Installs everything the shell hosts, in the order it needs: the Agent,
/// the account, sync, the pages, the panels, feedback, import and backup.
/// Call after `dr_shell::init`; on the desktop after the MCP service, whose
/// tools the Agent shares. The updater comes after this.
pub fn views(
    platform: &'static Identity,
    dirs: Option<&AppDirs>,
    app_version: &'static str,
    cx: &mut App,
) {
    dr_view_agent::init(platform, cx);
    // ⌘Q hides the app before the quit hooks run (F7).
    dr_shell::quit::hide_first(cx);
    // M35: Hosted account sign-in, first-run welcome step, and account library isolation.
    dr_view_account::init(
        sync::account_service_for_build(platform, dirs.map(|dirs| dirs.own.as_path())),
        cx,
    );
    // M36: automatic Hosted Sync v2 runtime, paper status mark, and release drain.
    sync::init(platform, cx);
    // M24: the sea under the windows, the first run, the tour.
    dr_view_sea::shell::init(cx);
    markdown_folder::init(cx);
    // Stage 2 pages: the bookshelf opens first, Project Home is the
    // paper under no tab; the element and category pages' fields go
    // around their text (M11).
    dr_view_shelf::init(cx);
    dr_view_home::init(cx);
    // HC: the Agent's suggestion cards on Project Home.
    dr_view_home::set_agent_cards(cx, |host, _, cx| {
        let cards = cx.new(|cx| dr_view_agent::home_cards::HomeCards::new(host.workspace, cx));
        dr_view_home::AgentCards::new(
            cards,
            dr_view_agent::home_cards::HomeCards::drawn,
            dr_view_agent::home_cards::HomeCards::shown,
        )
    });
    // M03: the chapter page's head and end around every editor.
    dr_view_page::init(cx);
    // PF: ⌘V in a body keeps the formatting other programs copy.
    dr_editor::set_clipboard_html(cx, dr_platform::clipboard::read_html);
    dr_editor::set_clipboard_html_writer(cx, dr_platform::clipboard::write_html);
    dr_view_elements::init(cx);
    dr_view_templates::init(cx);
    // CM3: the module workbench, a pill whose side columns are its own.
    dr_view_module_bench::init(cx);
    // M16: the 构想 panel in the left sidebar, an idea's ⋯ rows.
    // M14: the Bottom Panel's timeline (⌘J). M15: the plot grid module.
    dr_view_timeline::init(cx);
    dr_view_plot::init(cx);
    // M19: image and PDF materials open in their viewer, not an editor.
    dr_view_material::init(cx);
    // M22: Island / Relate layouts inside Left Tab Fill on canonical v3.
    dr_view_element_overview::init(cx);
    // RL: the right sidebar's 「关系」.
    dr_view_relations::init(cx);
    // M39: the feedback dialog (`SendFeedback`, a crash follow-up in the
    // notification center), by mail unless built with the Hosted service.
    dr_view_feedback::init(
        dr_view_feedback::Service::for_build(
            platform,
            dirs.map(|dirs| dirs.own.as_path()),
            app_version,
        ),
        cx,
    );
    // The account module started before the dialog was registered:
    // hand over the session and the reply-to address it already has.
    if let Some((token, email)) = cx.try_global::<dr_view_account::Service>().map(|s| {
        (
            s.inner.current_token(),
            dr_view_account::account_email(&s.state),
        )
    }) {
        dr_view_feedback::Service::set_session(token, cx);
        dr_view_feedback::Service::set_account_email(email, cx);
    }
    // M10: the bookshelf's 「导入 · Drifting 0.1」.
    dr_view_import::init(cx);
    // M41: .driftingproject from 全部项目, importing documents, backup
    // and restore.
    dr_view_transfer::init(cx);
    // M41's restore swaps the library under the running app with the
    // shell's `library::replace` (close what holds it, restore, reopen;
    // the old one comes back on failure).
    dr_view_transfer::backup::set_replace(
        cx,
        std::rc::Rc::new(|staged, mut progress, cx| {
            let (tx, rx) = futures::channel::oneshot::channel();
            dr_shell::library::replace(
                cx,
                move |root, options| {
                    dr_store::Library::restore_staged_with(root, &staged, options, &mut progress)
                        .map(|(lib, _)| lib)
                        .map_err(|e| e.to_string())
                },
                move |result, _| drop(tx.send(result)),
            );
            cx.background_executor()
                .spawn(async move { rx.await.unwrap_or_else(|_| Err("cancelled".into())) })
        }),
    );
    // A 0.1 backup chosen there goes to M10's import (2026-12-17).
    dr_view_transfer::backup::set_import_legacy(
        cx,
        std::rc::Rc::new(dr_view_import::import_folder),
    );
    // M36: final outbound sync drain after all editors/checkpoints settle,
    // before the library closes or the app quits.
    sync::register_final_drain(cx);
}

/// Opens the workspace window.
pub fn open_workspace(cx: &mut App) {
    let opened = dr_shell::open_workspace(cx, probe::window_opened);
    cx.spawn(async move |_| {
        if let Err(error) = opened.await {
            log::error!("could not open the workspace: {error:#}");
        }
    })
    .detach();
}
