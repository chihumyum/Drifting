//! The entry point on iOS.
//!
//! The same start as the desktop's (`app/drifting/src/main.rs`), step for
//! step, without the parts a phone has no place for: the MCP server and its
//! stdio bridge, the single running copy and the notification area, the
//! updater (the App Store's work), the about window, ⌘Q. What a phone has
//! instead is the system putting the app away: that, not a quit, is when
//! what is still in memory is written ([`save_when_put_away`]).

use dr_app::{OpeningLibrary, library, open_workspace, probe};
use dr_platform::DeepLinks;
use dr_platform::crash::CrashConfig;
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
use dr_ui::{Theme, ThemeSettings};
use gpui::{App, AppLifecyclePhase, Window};
use gpui_platform_ios::StatusBarContentStyle;

// The phone app has no release build yet: the release identity owns the 0.1
// client's keychain items and URL scheme.
const _: () = assert!(!dr_platform::identity::RELEASE_BUILD);

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Runs the app; UIKit never gives the thread back.
pub fn run() {
    probe::start();
    let platform = dr_platform::Identity::current();
    // Inside the app's container: `Library/Application Support/<instance>`.
    let dirs = dr_platform::AppDirs::for_identity(platform).ok();
    let settings = match &dirs {
        Some(dirs) => SettingsFile::open(&dirs.own),
        None => SettingsFile::in_memory(),
    };
    let consent = settings.bool(dr_shell::settings::registry::CRASH_REPORTS);
    let crash_reports = dr_platform::crash::init(CrashConfig::for_build(
        platform,
        dirs.as_ref(),
        VERSION,
        option_env!("DRIFTING_BUILD_COMMIT"),
        consent,
    ));
    dr_platform::logging::init(&dr_platform::logging::LogConfig::for_build(
        dirs.as_ref().map(|dirs| dirs.logs.as_path()),
    ));
    crash_reports.log_status();

    let opening = OpeningLibrary::start(dirs.as_ref(), VERSION);
    let deep_links = DeepLinks::new(platform.url_scheme);

    let app = gpui_platform::application().with_assets(dr_ui::Assets::new());
    probe::platform_created();
    app.on_open_urls({
        let deep_links = deep_links.clone();
        move |urls| {
            deep_links.push_all(urls);
        }
    });
    app.run(move |cx: &mut App| {
        probe::app_ready();
        if let Err(missing) = dr_ui::init(cx) {
            // dr-ui never falls back to system fonts, and iOS gives an app
            // no way to end itself: the screen stays empty and the log says
            // why. `cargo xtask ios` puts the fonts in the bundle.
            log::error!("{missing}");
            eprintln!("{missing}");
            return;
        }
        let info = ShellInfo {
            app_name: platform.product_name,
            bundle_id: platform.bundle_id,
            version: VERSION,
            url_scheme: platform.url_scheme,
            forced_appearance: dr_app::forced_appearance(),
        };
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
        if let Some(dirs) = dirs.as_ref() {
            dr_shell::library_failure::set_recovery(
                cx,
                library::recovery(dirs.own.clone(), VERSION),
            );
        }
        dr_app::views(platform, dirs.as_ref(), VERSION, cx);
        crate::files::init(cx);
        crate::browser::init(cx);
        crate::pinch::init(cx);
        crate::text_menu::init(cx);
        crate::frame_rate::init(cx);
        save_when_put_away(cx);
        write_status_bar_in_the_themes_ink(cx);
        // F8's debug bridge, in `--features debug-bridge` builds only.
        #[cfg(feature = "debug-bridge")]
        dr_debug_bridge::start(cx);
        probe::shell_ready();
        open_workspace(cx);
        cx.activate(true);
    });
}

/// iOS may end a background app at any moment and tells it nothing: the quit
/// hooks never run. Every edit is on disk already (each commit is its own
/// transaction); what waits for a pause is the open tabs and the settings
/// file, so they are written when the app leaves the screen.
fn save_when_put_away(cx: &mut App) {
    cx.on_app_lifecycle(|phase, cx| {
        log::info!("app lifecycle: {phase:?}");
        if phase == AppLifecyclePhase::Background {
            dr_shell::workspace::save_all_layouts(cx);
            dr_shell::Settings::flush(cx);
        }
    })
    .detach();
}

/// The clock and the battery stand on our own ground, which is dark when the
/// system is or when the author chose it; GPUI writes them in black unless it
/// is told.
fn write_status_bar_in_the_themes_ink(cx: &mut App) {
    fn write(window: &Window, cx: &App) {
        gpui_platform_ios::ios::set_status_bar_style(if Theme::of(window, cx).dark() {
            StatusBarContentStyle::Light
        } else {
            StatusBarContentStyle::Dark
        });
    }
    cx.observe_new(|_: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        write(window, cx);
        cx.observe_window_appearance(window, |_, window, cx| write(window, cx))
            .detach();
        cx.observe_global_in::<ThemeSettings>(window, |_, window, cx| write(window, cx))
            .detach();
    })
    .detach();
}
