//! The Drifting phone app: the desktop app's library, sync, views and Agent
//! in one iOS scene.
//!
//! [`app`] is the entry point; it exists for iOS targets only. Anywhere else
//! this binary says so and stops, so that the workspace still builds as a
//! whole on macOS and Windows.
//! How to build and run it: `cargo xtask ios`, docs/rust-rewrite/phone-ios.md.

#[cfg(target_os = "ios")]
mod app;

#[cfg(target_os = "ios")]
fn main() {
    app::run();
}

#[cfg(not(target_os = "ios"))]
fn main() {
    eprintln!("drifting-ios runs on iOS only; build and start it with `cargo xtask ios`");
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use dr_platform::Identity;

    /// The bundle's description, with the build's own values left open for
    /// `cargo xtask ios`.
    const INFO_PLIST: &str = include_str!("../Info.plist");

    fn string_after(key: &str) -> String {
        let at = INFO_PLIST
            .find(&format!("<key>{key}</key>"))
            .unwrap_or_else(|| panic!("no {key} in Info.plist"));
        let rest = &INFO_PLIST[at..];
        let start = rest.find("<string>").expect("a string") + "<string>".len();
        let end = rest.find("</string>").expect("a closed string");
        rest[start..end].to_owned()
    }

    #[test]
    fn the_bundle_carries_the_development_identity() {
        let id = Identity::current();
        assert_eq!(id.url_scheme, "drifting-next-dev");
        assert_eq!(string_after("CFBundleIdentifier"), id.bundle_id);
        assert_eq!(string_after("CFBundleDisplayName"), id.product_name);
        assert_eq!(string_after("CFBundleURLSchemes"), id.url_scheme);
        assert_eq!(string_after("CFBundleExecutable"), env!("CARGO_PKG_NAME"));
    }

    #[test]
    fn the_bundle_asks_for_no_microphone_and_names_gpuis_scene_delegate() {
        assert!(!INFO_PLIST.contains("NSMicrophoneUsageDescription"));
        assert!(!INFO_PLIST.contains("NSSpeechRecognitionUsageDescription"));
        assert_eq!(
            string_after("UISceneDelegateClassName"),
            "GPUIIosSceneDelegate"
        );
    }
}
