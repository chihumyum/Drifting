//! The Drifting phone app: the desktop app's library, sync, views and Agent
//! in one iOS scene.
//!
//! `app` is the entry point; it exists for iOS targets only. Anywhere else
//! this binary says so and stops, so that the workspace still builds as a
//! whole on macOS and Windows.
//! How to build and run it: `cargo xtask ios`, docs/rust-rewrite/phone-ios.md.

#[cfg(target_os = "ios")]
mod app;
#[cfg(target_os = "ios")]
mod browser;
#[cfg(target_os = "ios")]
mod files;
#[cfg(target_os = "ios")]
mod frame_rate;
#[cfg(target_os = "ios")]
mod pinch;
#[cfg(target_os = "ios")]
mod text_menu;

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

    /// Who the app is for a simulator's keychain (`build.rs`).
    const ENTITLEMENTS: &str = include_str!("../Simulator.entitlements");

    fn string_after(key: &str) -> String {
        string_in(INFO_PLIST, key)
    }

    fn string_in(plist: &str, key: &str) -> String {
        let at = plist
            .find(&format!("<key>{key}</key>"))
            .unwrap_or_else(|| panic!("no {key} in the property list"));
        let rest = &plist[at..];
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

    /// Without these the simulator gives the app no keychain: no account
    /// service, and no keys kept for the Agent.
    #[test]
    fn the_keychain_knows_the_development_identity() {
        let id = Identity::current();
        for key in ["application-identifier", "keychain-access-groups"] {
            assert_eq!(string_in(ENTITLEMENTS, key), id.bundle_id, "{key}");
        }
    }

    /// Without it iOS holds every app on an iPhone to 60 frames a second.
    #[test]
    fn the_screen_may_run_at_its_full_rate() {
        let key = "<key>CADisableMinimumFrameDurationOnPhone</key>";
        let at = INFO_PLIST.find(key).expect("the key") + key.len();
        assert!(INFO_PLIST[at..].trim_start().starts_with("<true/>"));
    }

    #[test]
    fn the_bundle_names_gpuis_scene_delegate() {
        assert_eq!(
            string_after("UISceneDelegateClassName"),
            "GPUIIosSceneDelegate"
        );
    }
}
