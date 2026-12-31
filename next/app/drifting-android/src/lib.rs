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
    use dr_platform::Identity;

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

    #[test]
    fn the_package_carries_the_development_identity() {
        let id = Identity::current();
        assert_eq!(attribute("package"), id.bundle_id);
        assert_eq!(attribute("android:label"), id.product_name);
    }

    /// `NativeActivity` loads the library the manifest names.
    #[test]
    fn the_manifest_names_this_library() {
        let library = env!("CARGO_PKG_NAME").replace('-', "_");
        assert!(MANIFEST.contains(&format!("android:value=\"{library}\"")));
    }

    /// A browser hands these to the app: its own scheme, and the one page the
    /// account service sends a sign-in back to (`dr_account::oauth`). No
    /// other `drifting:` link: that scheme is the release client's.
    #[test]
    fn links_come_back_to_the_app() {
        let scheme = format!("android:scheme=\"{}\"", Identity::current().url_scheme);
        assert!(MANIFEST.contains(&scheme));
        assert!(MANIFEST.contains(
            "android:scheme=\"drifting\" android:host=\"auth\" android:path=\"/callback\""
        ));
        assert_eq!(MANIFEST.matches("android:scheme=\"drifting\"").count(), 1);
    }

    /// What the app hands out is asked for under this name.
    #[test]
    fn the_files_handed_out_have_their_own_address() {
        let address = format!("{}.handed-out", Identity::current().bundle_id);
        assert!(MANIFEST.contains(&format!("android:authorities=\"{address}\"")));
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

    /// From 36 on Android keeps Back from `onBackPressed`.
    #[test]
    fn back_still_reaches_the_activity() {
        let target: u32 = attribute("android:targetSdkVersion").parse().unwrap();
        assert!(target < 36);
        assert!(ACTIVITY.contains("void onBackPressed()"));
    }
}
