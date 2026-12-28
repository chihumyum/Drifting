//! The Drifting desktop app (the Rust + GPUI rewrite).
//!
//! The entry point wires F7's platform services (the MCP bridge first, then
//! crash reports, logs, the single running copy, deep links), F3's
//! workspace over the library with this device's identity (`dr_app::library`),
//! dr-ui's assets and fonts, and hands the window to the shell (F6,
//! `dr-shell`) with the views it hosts (`dr_app::views`, shared with the
//! phone app `app/drifting-ios`) and the updater.
//! See docs/rust-rewrite/foundations/f6-shell.md.

// A package on Windows opens its window and no console beside it (as 0.1's
// does). An Agent that runs it with pipes is answered through them as ever.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod check;
#[cfg(test)]
mod data_folder_tests;
mod identity;

use std::path::Path;

use dr_app::{OpeningLibrary, library, open_workspace, probe};
use dr_platform::DeepLinks;
use dr_platform::crash::CrashConfig;
use dr_shell::{Services, SettingsFile, ShellInfo};
use gpui::App;
use gpui_platform::application;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // External Agents run this executable as `drifting --mcp --connection
    // <file>` (the 0.1 contract in their configs). Route it before anything
    // else: no crash reporter, no single-instance lock, no window.
    if let dr_platform::cli::Launch::Mcp(connection) = dr_platform::cli::parse(&args) {
        if let Err(error) = connection
            .map_err(str::to_owned)
            .and_then(|file| run_mcp_bridge(&file))
        {
            eprintln!("{}{error}", dr_platform::cli::MCP_ERROR_PREFIX);
            std::process::exit(1);
        }
        return;
    }

    probe::start();
    let platform = dr_platform::Identity::current();
    // `dirs.own` holds this client's files. Under the release identity
    // `dirs.data` is the 0.1 client's folder: only the MCP connection files
    // (`dr_view_agent::mcp`) and the import's search for the 0.1 libraries
    // use it (dr-platform's `paths`).
    let dirs = dr_platform::AppDirs::for_identity(platform).ok();
    // The settings file holds the crash-report consent, which `crash::init`
    // needs before anything else runs. Reading it is plain file I/O.
    let mut settings = match &dirs {
        Some(dirs) => SettingsFile::open(&dirs.own),
        None => SettingsFile::in_memory(),
    };
    if let Some(v1_data) = dr_view_import::v1_data_dir() {
        dr_view_import::carry::keep_crash_reports_off(&mut settings, &v1_data);
    }
    let consent = settings.bool(dr_shell::settings::registry::CRASH_REPORTS);
    // First: in the crash-reporter process this never returns.
    let crash_reports = dr_platform::crash::init(CrashConfig::for_build(
        platform,
        dirs.as_ref(),
        env!("CARGO_PKG_VERSION"),
        option_env!("DRIFTING_BUILD_COMMIT"),
        consent,
    ));
    dr_platform::logging::init(&dr_platform::logging::LogConfig::for_build(
        dirs.as_ref().map(|dirs| dirs.logs.as_path()),
    ));
    log::info!(
        "Drifting {} ({}) on {} {}",
        env!("CARGO_PKG_VERSION"),
        option_env!("DRIFTING_BUILD_COMMIT").unwrap_or("no commit"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    crash_reports.log_status();

    // Windows: a second launch hands its arguments (a link) to the running
    // copy and exits. macOS: Launch Services does this itself.
    let Some(instance) = dr_platform::single_instance::acquire(platform, &args).primary() else {
        return;
    };
    // The library opens on its own thread while AppKit launches, with this
    // device's identity from the data folder; the shell takes it once the
    // app is ready. Without one the window still opens, on the page that
    // says the library could not be opened.
    let opening = OpeningLibrary::start(dirs.as_ref(), env!("CARGO_PKG_VERSION"));
    let deep_links = DeepLinks::new(platform.url_scheme);
    deep_links.push_args(&args);
    let tray_slot: std::sync::Arc<
        std::sync::Mutex<Option<std::sync::Arc<dr_platform::tray::TrayController>>>,
    > = std::sync::Arc::new(std::sync::Mutex::new(None));
    let second_instance_pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    instance.listen({
        let deep_links = deep_links.clone();
        let tray_slot = tray_slot.clone();
        let second_instance_pending = second_instance_pending.clone();
        move |args| {
            deep_links.push_args(args);
            // The slot stays locked while the launch is noted, and the main
            // thread fills it under the same lock, so a launch that arrives
            // while the controller is being installed is not lost between
            // the two.
            let slot = tray_slot.lock().unwrap_or_else(|e| e.into_inner());
            match slot.as_ref() {
                Some(tray) => tray.notify_second_instance(),
                None => second_instance_pending.store(true, std::sync::atomic::Ordering::SeqCst),
            }
        }
    });

    let app = application().with_assets(dr_ui::Assets::new());
    probe::platform_created();
    app.on_open_urls({
        let deep_links = deep_links.clone();
        move |urls| {
            deep_links.push_all(urls);
        }
    });
    // macOS keeps the app running when its last window closes; clicking the
    // Dock icon opens the workspace again.
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_workspace(cx);
        }
    });
    app.run(move |cx: &mut App| {
        probe::app_ready();
        if let Err(missing) = dr_ui::init(cx) {
            // dr-ui never falls back to system fonts; say what to run.
            log::error!("{missing}");
            eprintln!("{missing}");
            cx.quit();
            return;
        }
        let info = ShellInfo {
            app_name: identity::APP_NAME,
            bundle_id: identity::BUNDLE_ID,
            version: env!("CARGO_PKG_VERSION"),
            url_scheme: platform.url_scheme,
            forced_appearance: dr_app::forced_appearance(),
        };
        // Without a library the window shows the page that says why
        // (`dr_shell::library_failure`), never an empty bookshelf.
        let data = dirs.as_ref().map(|dirs| dirs.own.as_path());
        let (library, library_failure) = opening.finish(data, &crash_reports);
        let services = Services {
            deep_links: Some(deep_links),
            crash_reports: Some(crash_reports),
            library,
            library_failure,
            book: dr_app::book_from_env(),
        };
        dr_shell::init(info, services, settings, cx);
        // The failure page's 「重试升级」「恢复安全副本」「导出安全副本」.
        if let Some(dirs) = dirs.as_ref() {
            dr_shell::library_failure::set_recovery(
                cx,
                library::recovery(dirs.own.clone(), env!("CARGO_PKG_VERSION")),
            );
        }
        let locale = dr_shell::Settings::locale(cx);
        match dr_platform::tray::TrayController::install(
            platform,
            dr_platform::tray::TrayLabels::for_locale(locale.code()),
        ) {
            Ok(tray) => {
                {
                    let mut slot = tray_slot.lock().unwrap_or_else(|e| e.into_inner());
                    if second_instance_pending.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        tray.notify_second_instance();
                    }
                    *slot = Some(tray.clone());
                }
                dr_shell::tray::install(tray, cx);
            }
            Err(error) => {
                log::warn!("could not install notification area controller: {error}");
            }
        }
        // The 0.1 libraries' own MCP folders too (`libraries/<id>/mcp`), for
        // the books of the library their owner has here (`mcp_v1_owner`).
        // A development build finds no 0.1 folder unless one is named.
        let v1 = dr_view_import::v1_data_dir().map(|data| dr_view_agent::mcp::V1 {
            data,
            owner_of: std::sync::Arc::new(mcp_v1_owner),
        });
        dr_view_agent::mcp::init(platform, dirs.as_ref(), v1, cx);
        // The Agent, the account, sync, the pages and panels, feedback,
        // import and backup.
        dr_app::views(platform, dirs.as_ref(), env!("CARGO_PKG_VERSION"), cx);
        // M42: updates, checked after launch and every three hours, installed
        // as the app quits. Last, so its quit hook runs after the others
        // have saved.
        dr_view_update::init(
            dr_view_update::Service::for_build(
                platform,
                dirs.as_ref().map(|dirs| dirs.own.as_path()),
                env!("CARGO_PKG_VERSION"),
            ),
            cx,
        );
        // F8's debug bridge, in `--features debug-bridge` builds only.
        #[cfg(feature = "debug-bridge")]
        dr_debug_bridge::start(cx);
        probe::shell_ready();
        cx.on_action(about::open);
        dr_shell::close_with_workspace::<about::AboutWindow>(cx);
        if !cfg!(target_os = "macos") {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() && !dr_shell::tray::keeps_in_notification_area(cx) {
                    dr_shell::quit::request(cx);
                }
            })
            .detach();
        }
        open_workspace(cx);
        cx.activate(true);
        check::start(cx);
    });
}

/// The stdio bridge to a running Drifting, M32's (the 0.1 version is
/// `local::cli` in `src-tauri/src/mcp_server.rs`).
fn run_mcp_bridge(connection: &Path) -> Result<(), String> {
    dr_mcp::bridge::run(connection)
}

/// Who owns the library at `root`, by this app's `libraries.json` (the
/// import's rule, `reimport::library_owner`): the 0.1 libraries' MCP folders
/// of that owner reach its books (`dr_mcp::v1`). A library the registry does
/// not name as the active one has no owner here, and reaches none.
fn mcp_v1_owner(root: &Path) -> Option<dr_mcp::v1::Owner> {
    match dr_view_import::reimport::library_owner(root).ok()? {
        dr_account::LibraryOwner::Local => Some(dr_mcp::v1::Owner::Local),
        dr_account::LibraryOwner::Account { subject } => Some(dr_mcp::v1::Owner::Account(subject)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_platform_services_run_under_the_apps_identity() {
        let platform = dr_platform::Identity::current();
        assert_eq!(platform.bundle_id, crate::identity::BUNDLE_ID);
        assert_eq!(platform.product_name, crate::identity::APP_NAME);
    }
}
