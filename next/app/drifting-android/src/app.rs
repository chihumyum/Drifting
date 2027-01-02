//! The entry point on Android.
//!
//! The same start as the iPhone's (`app/drifting-ios/src/app.rs`), step for
//! step, after what Android wants first: the environment that says where the
//! app may write, the faces out of the APK, what the system remembers of the
//! last end, and a way to its Java side for the TLS stack, the Keystore and
//! the clipboard.

use std::path::{Path, PathBuf};

use android_activity::AndroidApp;
use dr_app::{OpeningLibrary, library, open_workspace, probe};
use dr_platform::crash::CrashConfig;
use dr_platform::{DeepLinks, Identity};
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_ui::input::Takes;
use gpui::{App, AppLifecyclePhase};

use crate::system::Android;
use crate::{activity, files, fonts, text_menu};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Android calls it on a thread of the app's own once the activity is there,
/// and gives the thread back when the activity is gone.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    probe::start();
    match app.internal_data_path() {
        Some(files) => keep_to_the_apps_folder(&files),
        None => eprintln!("Android names no folder for the app"),
    }
    if let Err(e) = fonts::give(&app) {
        eprintln!("the faces could not be read: {e}");
    }
    gpui_android::init(app.clone());
    run(app);
    // The logger, the library's lock and what else is made once per process
    // are not made to start again, and Android may keep the process and start
    // the next activity in it. `_exit`: the system's own threads still run.
    // SAFETY: ends the process at once, whatever its state.
    unsafe { libc::_exit(0) }
}

/// Every folder the app asks the system for comes from these (`dirs`,
/// `std::env::temp_dir`): its own, which no other app sees.
fn keep_to_the_apps_folder(files: &Path) {
    let cache: PathBuf = files.parent().unwrap_or(files).join("cache");
    if let Err(e) = std::fs::create_dir_all(&cache) {
        eprintln!("{}: {e}", cache.display());
    }
    // SAFETY: first thing in the process, before this library starts a
    // thread; Android's own threads do not read these.
    unsafe {
        std::env::set_var("HOME", files);
        std::env::set_var("XDG_DATA_HOME", files);
        std::env::set_var("TMPDIR", &cache);
        #[cfg(feature = "debug-bridge")]
        take_development_switches(files);
    }
}

/// Nobody hands an Android app its environment, so a build with the debug
/// bridge takes the `DRIFTING_` switches a desktop build is started with from
/// a file in its folder, `files/dev-env`, one `NAME=value` a line.
///
/// # Safety
///
/// As for `std::env::set_var`.
#[cfg(feature = "debug-bridge")]
unsafe fn take_development_switches(files: &Path) {
    let bridge = files.join("bridge");
    if let Err(e) = std::fs::create_dir_all(&bridge) {
        eprintln!("{}: {e}", bridge.display());
    }
    // SAFETY: the caller's, for both.
    unsafe { std::env::set_var("DRIFTING_DEBUG_BRIDGE_DIR", &bridge) };
    let switches = std::fs::read_to_string(files.join("dev-env")).unwrap_or_default();
    for (name, value) in switches.lines().filter_map(|line| line.split_once('=')) {
        if name.starts_with("DRIFTING_") {
            unsafe { std::env::set_var(name, value) };
        }
    }
}

fn run(android: AndroidApp) {
    let platform = Identity::current();
    // Inside the app's folder: `files/<instance>`.
    let dirs = dr_platform::AppDirs::for_identity(platform).ok();
    let settings = match &dirs {
        Some(dirs) => SettingsFile::open(&dirs.own),
        None => SettingsFile::in_memory(),
    };
    let consent = settings.bool(dr_shell::settings::registry::CRASH_REPORTS);
    let crash = CrashConfig::for_build(
        platform,
        dirs.as_ref(),
        VERSION,
        option_env!("DRIFTING_BUILD_COMMIT"),
        consent,
    );
    // An app here starts no second process to watch it, but the system does.
    let since = dr_platform::crash::last_exit(&crash);
    dr_platform::crash::record_exits(&crash, &activity::crashes_since(&android, since));
    let crash_reports = dr_platform::crash::init(crash);
    // `android-activity` sends what is printed to logcat.
    dr_platform::logging::init(&dr_platform::logging::LogConfig::for_build(
        dirs.as_ref().map(|dirs| dirs.logs.as_path()),
    ));
    crash_reports.log_status();
    activity::init_tls(&android);
    dr_platform::android::set_system(Android(android.clone()));

    // The library must know when a phone's maker has copied the app and all it
    // keeps to a new phone. This stays on the device (a salted digest of it is
    // all that is kept).
    if let Some(device) = activity::device_id(&android) {
        dr_app::set_app_device_id(device);
    }
    let opening = OpeningLibrary::start(dirs.as_ref(), VERSION);
    let deep_links = DeepLinks::new(platform.url_scheme);
    activity::follow_links(&android, deep_links.clone());

    gpui_android::choose_keyboards(|said| match Takes::of(said) {
        Takes::Words => gpui_android::Keyboard::Text,
        Takes::Email => gpui_android::Keyboard::Email,
        Takes::Code => gpui_android::Keyboard::Number,
    });
    let app = gpui::Application::with_platform(gpui_android::current_platform(false))
        .with_assets(dr_ui::Assets::new());
    probe::platform_created();
    app.run(move |cx: &mut App| {
        probe::app_ready();
        if let Err(missing) = dr_ui::init(cx) {
            // dr-ui never falls back to system fonts. `script/bundle-android`
            // puts the fonts in the APK.
            log::error!("{missing}");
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
        tell_of_newer_versions(platform, cx);
        files::init(android.clone(), cx);
        text_menu::init(android.clone(), cx);
        activity::answer_back(android.clone(), cx);
        activity::follow_networks(&android, cx);
        activity::write_bars_in_the_themes_ink(android, cx);
        save_when_put_away(cx);
        // F8's debug bridge, in `--features debug-bridge` builds only.
        #[cfg(feature = "debug-bridge")]
        dr_debug_bridge::start(cx);
        probe::shell_ready();
        open_workspace(cx);
        cx.activate(true);
    });
}

/// No store updates the app: it looks for a newer version itself and opens the
/// page to get it from (`dr_platform::update::page`). A development build has
/// nowhere to look, and says nothing of it.
fn tell_of_newer_versions(platform: &'static Identity, cx: &mut App) {
    let service = dr_view_update::Service::that_opens_a_page(platform, VERSION);
    if service.updater.is_ok() {
        dr_view_update::init(service, cx);
    }
}

/// Android may end an app it has put away at any moment and tells it nothing:
/// the quit hooks never run. Every edit is on disk already (each commit is its
/// own transaction); what waits for a pause (the day's words, a half-written
/// comment, the open tabs, the settings file) is written as the app leaves
/// the screen: when it is no longer in front, and when it is out of sight.
fn save_when_put_away(cx: &mut App) {
    cx.on_app_lifecycle(|phase, cx| {
        log::info!("app lifecycle: {phase:?}");
        if matches!(
            phase,
            AppLifecyclePhase::Inactive | AppLifecyclePhase::Background
        ) {
            dr_shell::quit::put_away(cx);
        }
    })
    .detach();
}
