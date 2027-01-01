//! dr-shell: Drifting's workspace around the paper (foundation F6).
//!
//! - one navigation model ([`nav`]): the tab tree and its own history; the
//!   page shown, the highlighted cell and Back/Forward are read from it;
//! - the open book from F3's queries and events ([`book`]);
//! - the three columns: sidebars that slide out from the corners and split
//!   in two when wide enough ([`panes`]), the tab dock on the paper's top
//!   edge, the panel fills ([`workspace`]);
//! - one shortcut registry over GPUI actions and the keymap ([`keymap`]);
//! - one declarative settings registry and its file ([`settings`]);
//! - the notification center ([`notifications`]);
//! - dialogs other crates draw, such as feedback ([`dialogs`]);
//! - the page the window shows instead when the library could not be
//!   opened at start-up ([`library_failure`]);
//! - the quit flow ([`quit`]): saving and handing over happen before
//!   `cx.quit()`, the quit callback only flushes crash reports.
//!
//! Everything it draws comes from `dr-ui`; every word from `dr-i18n`.
//! docs/rust-rewrite/foundations/f6-shell.md has the design and the numbers.
//!
//! ```ignore
//! application().with_assets(dr_ui::Assets::new()).run(|cx| {
//!     dr_ui::init(cx)?;
//!     dr_shell::init(ShellInfo { .. }, Services { .. }, settings_file, cx);
//!     dr_shell::open_workspace(cx, |window, cx| { /* first-frame probe */ }).detach();
//! });
//! ```

pub mod account;
pub mod actions;
pub mod appearance;
pub mod book;
pub mod dialogs;
mod export_memory;
pub mod keymap;
pub mod left_over;
pub mod library;
pub mod library_failure;
pub mod menus;
pub mod mirror;
pub mod nav;
pub mod notifications;
pub mod pages;
pub mod panes;
pub mod quit;
pub mod relations;
pub mod release;
pub mod settings;
pub mod strings;
pub mod sync;
pub mod tray;
pub mod workspace;

use std::sync::Arc;

use dr_platform::DeepLinks;
use dr_platform::crash::CrashReporting;
use futures::{FutureExt as _, future::Shared};
use gpui::{App, AppContext as _, Global, Task, Window, WindowHandle};

pub use dr_editor::decor::ReviewFocus;
pub use dr_view_review::NewComment;
pub use dr_view_review::agent_bridge as review_agent;
pub use settings::{Settings, SettingsFile};
pub use strings::{Strings, hint, t, tp};
pub use workspace::Workspace;
pub use workspace::review::{
    FrameCommentIntent, FrameScope, comment_underline, record_entry_title_bounds, take_frame_intent,
};

/// What the shell needs to know about the app it runs in.
#[derive(Clone, Copy, Debug)]
pub struct ShellInfo {
    pub app_name: &'static str,
    pub bundle_id: &'static str,
    pub version: &'static str,
    /// The scheme of the operating-system links this build registered.
    pub url_scheme: &'static str,
    /// `DRIFTING_APPEARANCE`: a development override of the theme setting,
    /// never stored.
    pub forced_appearance: Option<dr_ui::Appearance>,
}

impl Global for ShellInfo {}

/// What the shell is given: F7's deep-link queue and crash reports, F3's
/// workspace over the library. Optional so tests and captures run without
/// them.
#[derive(Default)]
pub struct Services {
    pub deep_links: Option<Arc<DeepLinks>>,
    pub crash_reports: Option<CrashReporting>,
    pub library: Option<dr_workspace::Workspace>,
    /// Why there is no `library`: the app tried to open it at start-up and
    /// could not. The window shows [`library_failure`]'s page instead of
    /// the bookshelf until a library is taken up.
    pub library_failure: Option<library_failure::LibraryFailure>,
    /// The book to open instead of the one opened last (`DRIFTING_BOOK`, a
    /// development override: an id or a name).
    pub book: Option<String>,
}

impl Global for Services {}

/// Installs the shell: strings, settings, shortcuts, menus, the app-wide
/// actions and the quit flow. Call once, after `dr_ui::init`.
pub fn init(info: ShellInfo, services: Services, mut file: SettingsFile, cx: &mut App) {
    let unreadable = file.take_unreadable();
    // The release gate awaits M40's last pass after other producers settle,
    // before final checkpoints. Failure/replacement restarts it on the live
    // library; successful quitting leaves it stopped.
    // Before quitting, F3 brings the open documents' search index up to date
    // and lets each one close (nothing is lost without it). The hook finds
    // the library when it runs: holding a handle would keep it open. Also
    // registered without one: the start-up failure page can take one up
    // later (`library::open_after_failure`).
    {
        release::after_drain(cx, |cx| {
            let library = cx.try_global::<Services>().and_then(|s| s.library.clone());
            Box::pin(cx.background_executor().spawn(async move {
                if let Some(library) = library {
                    library.flush_unsaved().map_err(|e| e.to_string())?;
                }
                Ok(())
            }))
        });
        quit::before_quit(cx, |cx| {
            let Some(lib) = cx.try_global::<Services>().and_then(|s| s.library.clone()) else {
                return;
            };
            let report = lib.before_quit();
            log::info!(
                "library: {} documents closed ({} in use) in {:.0} ms",
                report.closed,
                report.in_use,
                report.ms
            );
        });
    }
    // M07: the writing-day recorder and the Stats tab over the library,
    // stored before quitting.
    dr_view_stats::init(services.library.clone(), cx);
    // M18: the Review tab and the comment composer's shortcut.
    dr_view_review::init(services.library.clone(), cx);
    release::before_release(cx, dr_view_review::settle_for_release);
    release::store_when_going(cx, dr_view_review::settle_before_exit);
    keymap::add_bindings(cx, dr_view_review::bindings);
    quit::before_quit(cx, |cx| {
        dr_view_stats::flush(cx);
        dr_view_stats::release(cx);
        dr_view_review::release(cx);
    });
    cx.set_global(info);
    cx.set_global(services);
    settings::install(file, cx);
    menus::init(cx);
    quit::install(cx);
    notifications::install(cx);
    if let Some(aside) = unreadable {
        let name = aside.file_name().unwrap_or_default().to_string_lossy();
        let text = strings::tf(
            cx,
            dr_i18n::keys::notifications::SETTINGS_UNREADABLE,
            &[("file", &name)],
        );
        notifications::Notifications::post(notifications::Source::Settings, text, cx);
    }
    workspace::init(cx);
    // M06's search panel: ↑↓ through the hits.
    keymap::add_bindings(cx, dr_view_search::key_bindings);
    // The find bar: ⇧Enter, ⌘G / ⇧⌘G.
    keymap::add_bindings(cx, workspace::find::key_bindings);
    // F4e: ⌘⇧H highlights in material notes (the editor's own key, not one
    // the author rebinds: the 0.1 note's Mod-Shift-H).
    keymap::add_bindings(cx, dr_editor::highlight::key_bindings);
    keymap::apply(&Settings::read(cx).key_bindings(), cx);
    export_memory::init(cx);
    // M40: the Markdown folder over the library, when one is chosen.
}

/// The workspace window on its way: GPUI opens a window on a later turn of
/// the main thread (since 0.3.0), so a second request before that (the Dock
/// icon, the notification area) waits for this one instead of opening
/// another window.
struct Opening(Shared<Task<Result<WindowHandle<Workspace>, Arc<anyhow::Error>>>>);

impl Global for Opening {}

/// Opens the workspace window, or brings the open one forward.
/// `on_open` runs once the window exists (the app's first-frame probe).
/// The window opens whether or not the caller keeps the task.
pub fn open_workspace(
    cx: &mut App,
    on_open: impl FnOnce(&mut Window, &mut App) + 'static,
) -> Task<anyhow::Result<WindowHandle<Workspace>>> {
    if let Some(handle) = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<Workspace>())
    {
        let shown = handle.update(cx, |_, window, _| {
            tray::restore_window(window);
            window.activate_window();
        });
        return Task::ready(shown.map(|()| handle));
    }
    let opening = match cx.try_global::<Opening>() {
        Some(opening) => opening.0.clone(),
        None => {
            if workspace::phone::wanted() {
                dr_ui::touch::set_phone(true, cx);
            }
            let options = workspace::window_options(cx);
            let window = cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| Workspace::new(window, cx));
                on_open(window, cx);
                view
            });
            let opening = cx
                .spawn(async move |cx| {
                    let window = window.await.map_err(Arc::new);
                    cx.update(|cx| cx.remove_global::<Opening>());
                    window
                })
                .shared();
            cx.set_global(Opening(opening.clone()));
            opening
        }
    };
    cx.spawn(async move |_| opening.await.map_err(|error| anyhow::anyhow!("{error:#}")))
}

/// The app's small windows of view `V` (About) go with the workspace's. On
/// macOS the app stays when that is closed, and a click in the Dock asks for
/// it again only while none of the app's windows is there.
pub fn close_with_workspace<V: gpui::Render>(cx: &App) {
    cx.on_window_closed(|cx, _| {
        let windows = cx.windows();
        if windows.iter().any(|w| w.downcast::<Workspace>().is_some()) {
            return;
        }
        for window in windows.iter().filter_map(|w| w.downcast::<V>()) {
            if let Err(error) = window.update(cx, |_, window, _| window.remove_window()) {
                log::warn!("a small window stayed: {error:#}");
            }
        }
    })
    .detach();
}

pub mod v3;
