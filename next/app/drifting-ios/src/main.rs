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
mod first_frame;
#[cfg(target_os = "ios")]
mod frame_rate;
#[cfg(target_os = "ios")]
mod keyboard;
#[cfg(target_os = "ios")]
mod pinch;
#[cfg(target_os = "ios")]
mod storefront;
#[cfg(target_os = "ios")]
mod text_menu;
#[cfg(target_os = "ios")]
mod window_controls;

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
    use std::path::Path;

    use dr_platform::identity::{DEVELOPMENT, RELEASE};

    /// The bundle's description, with the names and the build's own values
    /// left open for `cargo xtask ios` and `script/release-ios`.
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

    /// Neither identity is written in it: which one a bundle has is the
    /// launcher's or the release script's to say.
    #[test]
    fn the_bundle_is_named_by_what_builds_it() {
        assert_eq!(string_after("CFBundleIdentifier"), "%BUNDLE_ID%");
        assert_eq!(string_after("CFBundleDisplayName"), "%APP_NAME%");
        assert_eq!(string_after("CFBundleURLSchemes"), "%URL_SCHEME%");
        assert_eq!(string_after("CFBundleExecutable"), env!("CARGO_PKG_NAME"));
        for id in [DEVELOPMENT, RELEASE] {
            assert!(!INFO_PLIST.contains(id.bundle_id), "{}", id.bundle_id);
        }
    }

    /// Without these the simulator gives the app no keychain: no account
    /// service, and no keys kept for the Agent.
    #[test]
    fn the_simulators_keychain_knows_the_build() {
        for key in ["application-identifier", "keychain-access-groups"] {
            assert_eq!(string_in(ENTITLEMENTS, key), "%BUNDLE_ID%", "{key}");
        }
        for (name, id) in [("DEVELOPMENT", DEVELOPMENT), ("RELEASE", RELEASE)] {
            let line = format!("const {name}: &str = \"{}\";", id.bundle_id);
            assert!(include_str!("../build.rs").contains(&line), "{line}");
        }
    }

    /// iOS asks for the local network and the photo library with these, and
    /// ends an app that has no text to ask with.
    #[test]
    fn every_language_says_what_a_permission_is_for() {
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        let at = INFO_PLIST.find("<key>CFBundleLocalizations</key>").unwrap();
        let list = &INFO_PLIST[at..at + INFO_PLIST[at..].find("</array>").unwrap()];
        let languages: Vec<&str> = list
            .split("<string>")
            .skip(1)
            .map(|l| l.split('<').next().unwrap())
            .collect();
        assert_eq!(languages.len(), 9);
        for language in languages {
            let file = resources.join(format!("{language}.lproj/InfoPlist.strings"));
            let texts =
                std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{language}: {e}"));
            for key in [
                "NSLocalNetworkUsageDescription",
                "NSPhotoLibraryAddUsageDescription",
            ] {
                assert!(!string_after(key).is_empty());
                let line = texts
                    .lines()
                    .find(|l| l.starts_with(&format!("\"{key}\" = \"")));
                assert!(
                    line.is_some_and(|l| l.ends_with(".\";") || l.ends_with("。\";")),
                    "{language} {key}"
                );
            }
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
