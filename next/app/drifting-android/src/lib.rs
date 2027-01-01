//! The Drifting phone app on Android: the desktop app's library,
//! sync, views and Agent in one activity, in the phone form the iPhone has.
//!
//! `app` holds `android_main`; it exists for Android targets only. Anywhere
//! else this library is empty, so that the workspace still builds as a whole
//! on macOS and Windows.
//! How to build and run it: `script/bundle-android`,
//! docs/rust-rewrite/phone-android.md.

#[cfg(target_os = "android")]
mod activity;
#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod files;
#[cfg(target_os = "android")]
mod fonts;
#[cfg(target_os = "android")]
mod system;
#[cfg(target_os = "android")]
mod text_menu;

#[cfg(test)]
mod tests {
    const MANIFEST: &str = include_str!("../AndroidManifest.xml");
    const ACTIVITY: &str = include_str!("../java/cc/drifting/next/MainActivity.java");

    /// The value of the first `name="…"` in the manifest.
    fn attribute(name: &str) -> &'static str {
        let from = format!(" {name}=\"");
        let at = MANIFEST
            .find(&from)
            .or_else(|| MANIFEST.find(&format!("\n{}\"", from.trim_start())))
            .unwrap_or_else(|| panic!("no {name} in the manifest"));
        let rest = &MANIFEST[at + from.len()..];
        &rest[..rest.find('"').expect("a closed value")]
    }

    /// Whose they are is `script/bundle-android`'s to say
    /// (`dr_platform::identity`'s tests read it there).
    #[test]
    fn the_package_is_named_by_the_script_that_makes_it() {
        assert_eq!(attribute("package"), "%BUNDLE_ID%");
        assert_eq!(attribute("android:label"), "%APP_NAME%");
        assert!(!MANIFEST.contains("android:debuggable="));
        let script = include_str!("../../../script/bundle-android");
        for name in ["BUNDLE_ID", "APP_NAME", "URL_SCHEME"] {
            assert!(script.contains(&format!("s/%{name}%/${name}/g")), "{name}");
        }
    }

    /// `NativeActivity` loads the library the manifest names.
    #[test]
    fn the_manifest_names_this_library() {
        let library = env!("CARGO_PKG_NAME").replace('-', "_");
        assert!(MANIFEST.contains(&format!("android:value=\"{library}\"")));
    }

    /// A browser hands these to the app: its own scheme, and the one page the
    /// account service sends a sign-in back to (`dr_account::oauth`). No
    /// other `drifting:` link in a development build: that scheme is the
    /// release client's.
    #[test]
    fn links_come_back_to_the_app() {
        assert!(MANIFEST.contains("android:scheme=\"%URL_SCHEME%\""));
        assert!(MANIFEST.contains(
            "android:scheme=\"drifting\" android:host=\"auth\" android:path=\"/callback\""
        ));
        assert_eq!(MANIFEST.matches("android:scheme=\"drifting\"").count(), 1);
    }

    /// What the app hands out is asked for under this name.
    #[test]
    fn the_files_handed_out_have_their_own_address() {
        assert!(MANIFEST.contains("android:authorities=\"%BUNDLE_ID%.handed-out\""));
    }

    /// The certificate check fetches lists of revoked certificates, over plain
    /// HTTP from their issuers. `script/bundle-android` takes the file that
    /// lets those hosts through from the library that does the check.
    #[test]
    fn the_certificate_check_may_fetch_its_lists() {
        assert_eq!(
            attribute("android:networkSecurityConfig"),
            "@xml/network_security_config"
        );
    }

    /// The system ends an activity at any change of the configuration it does
    /// not list, and starts another: GPUI runs once in a process, so for us
    /// that is the end of the app. New wallpaper colours and bold text are
    /// such changes, and not every one has a name in the SDK.
    #[test]
    fn no_change_of_the_configuration_ends_an_activity() {
        const VALUES: &str = include_str!("../res/values/integers.xml");
        assert_eq!(MANIFEST.matches("<activity").count(), 2);
        assert_eq!(
            MANIFEST
                .matches(" android:configChanges=\"@integer/every_configuration_change\"")
                .count(),
            2
        );
        assert!(VALUES.contains("name=\"every_configuration_change\">0xffffffff<"));
    }

    /// From 36 on Android keeps Back from `onBackPressed`.
    #[test]
    fn back_still_reaches_the_activity() {
        let target: u32 = attribute("android:targetSdkVersion").parse().unwrap();
        assert!(target < 36);
        assert!(ACTIVITY.contains("void onBackPressed()"));
    }
}
