//! The release identity is the release workflow's alone (F7's hand-over;
//! `docs/rust-rewrite/foundations/f7-platform.md`).
//!
//! dr-platform's `release-identity` feature makes `Identity::current()` the
//! 0.1 client's identity: its bundle id, keychain items, `drifting:` links
//! and data folder. A development build or a test run with it would touch an
//! installed Drifting's data, so:
//!
//! - **Manifests** (`cargo metadata`): no member's `default` feature turns it
//!   on; no member asks dr-platform for it in any dependency, dev-dependencies
//!   included (`cargo test --workspace` unifies their features into every
//!   test); only the apps ([`APPS`]) have a feature that forwards it, and that
//!   feature turns on neither the debug bridge nor hot reload, nor they it.
//!   (A build that has both does not compile either: dr-debug-bridge and the
//!   desktop app assert `!RELEASE_BUILD`.)
//! - **CI, `cargo xtask dev` and `cargo xtask ios`**: no workflow but a release
//!   one (`.github/workflows/release*.yml`) and neither launcher mention it.
//!   The phone apps are given it by `script/bundle-android --release-identity`
//!   and `script/release-ios` alone.
//! - **Binaries**: `cargo xtask check-binary <file>…` fails on an executable
//!   with the release identity's marker; with `--release-identity` it
//!   requires that marker and refuses the development one. With
//!   `--precompiled-shaders` it also requires GPUI's precompiled Metal
//!   shaders (macOS executables: the release build is built without the
//!   app's `runtime-shaders` default feature). A Windows executable must
//!   carry its icon and version resource, naming the identity's product
//!   (`app/drifting/build.rs`): without it Windows draws a blank window.

use std::path::Path;

use super::Outcome;
use super::debug_bridge::default_closure;
use super::metadata::{Metadata, Package};
use crate::repo::Repo;

pub const PLATFORM: &str = "dr-platform";
pub const FEATURE: &str = "release-identity";
/// The members that may forward the feature: the apps.
pub const APPS: [&str; 3] = ["drifting", "drifting-android", "drifting-ios"];
/// The launchers of development builds, in `xtask/src`.
const LAUNCHERS: [(&str, &str); 3] = [
    ("dev.rs", "cargo xtask dev runs the development identity"),
    ("ios.rs", "cargo xtask ios runs the development identity"),
    (
        "ios_phone.rs",
        "cargo xtask ios runs the development identity",
    ),
];
/// What a development build's executable carries
/// (`dr_platform::identity::DEVELOPMENT_MARKER`).
pub const DEVELOPMENT_MARKER: &str = "drifting-build-identity:development";
/// What only a release-identity build's executable carries
/// (`dr_platform::identity::RELEASE_MARKER`).
pub const RELEASE_MARKER: &str = "drifting-build-identity:release";
/// GPUI's error context when it compiles the Metal shaders at run time
/// (`gpui_platform_apple`'s `metal_renderer.rs`, `runtime_shaders`).
pub const RUNTIME_SHADERS_MARKER: &str = "building Metal library";
/// Its context when it loads the precompiled library instead.
pub const PRECOMPILED_SHADERS_MARKER: &str = "loading Metal library";
/// The product each identity's Windows version resource names
/// (`dr_platform::identity`, `product_name`).
const PRODUCTS: (&str, &str) = ("Drifting", "Drifting Next");
/// The workflows that may build the release identity.
const RELEASE_WORKFLOW_PREFIX: &str = "release";

pub fn run(repo: &Repo) -> Result<Outcome, String> {
    let meta = Metadata::load(repo)?;
    let mut o = Outcome::default();
    check_manifests(&meta, &mut o);
    let workflows = check_workflows(&repo.root.join(".github/workflows"), &mut o)?;
    for (file, why) in LAUNCHERS {
        check_text(&repo.next.join("xtask/src").join(file), why, &mut o)?;
    }
    o.summary = format!(
        "{} members never turn the release identity on by default or in a dependency; {workflows} CI workflows never ask for it",
        meta.members().count()
    );
    Ok(o)
}

/// Whether a feature-table entry turns dr-platform's release identity on:
/// `dr-platform/release-identity` or `dr-platform?/release-identity`.
fn enables_platform(entry: &str) -> bool {
    entry
        .split_once('/')
        .is_some_and(|(dep, f)| dep.trim_end_matches('?') == PLATFORM && f == FEATURE)
}

/// The features `feature` turns on in `p`, transitively (itself included).
fn closure(p: &Package, feature: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut stack = vec![feature.to_string()];
    while let Some(f) = stack.pop() {
        if seen.contains(&f) {
            continue;
        }
        if let Some(entries) = p.features.get(&f) {
            stack.extend(entries.iter().cloned());
        }
        seen.push(f);
    }
    seen
}

pub fn check_manifests(meta: &Metadata, o: &mut Outcome) {
    let mut platform_has_it = false;
    for m in meta.members() {
        if m.name == PLATFORM {
            platform_has_it = m.features.contains_key(FEATURE);
            if default_closure(m).iter().any(|f| f == FEATURE) {
                o.fail(format!(
                    "{PLATFORM}'s default features turn on {FEATURE}; it must stay opt-in"
                ));
            }
            continue;
        }
        for d in &m.dependencies {
            if d.name == PLATFORM && d.features.iter().any(|f| f == FEATURE) {
                o.fail(format!(
                    "{} asks {PLATFORM} for {FEATURE} in a {} dependency; only an app's own `{FEATURE}` feature may",
                    m.name,
                    d.kind.as_deref().unwrap_or("normal")
                ));
            }
        }
        let forwarding: Vec<&String> = m
            .features
            .iter()
            .filter(|(_, entries)| entries.iter().any(|e| enables_platform(e)))
            .map(|(name, _)| name)
            .collect();
        let app = APPS.contains(&m.name.as_str());
        if !app && !forwarding.is_empty() {
            o.fail(format!(
                "{}'s feature {} turns on {PLATFORM}/{FEATURE}; only the apps forward it",
                m.name, forwarding[0]
            ));
        }
        if let Some(on) = default_closure(m)
            .iter()
            .find(|f| enables_platform(f) || (app && *f == FEATURE))
        {
            o.fail(format!(
                "{}'s default features turn on the release identity ({on}); it must stay opt-in",
                m.name
            ));
        }
        if app {
            for (a, b) in [
                (FEATURE, "debug-bridge"),
                (FEATURE, "hot-reload"),
                ("debug-bridge", FEATURE),
                ("hot-reload", FEATURE),
            ] {
                if m.features.contains_key(a) && closure(m, a).iter().any(|f| f == b) {
                    o.fail(format!(
                        "{}'s `{a}` feature turns on `{b}`: the release identity never comes with the debug bridge or hot reload",
                        m.name
                    ));
                }
            }
        }
    }
    if !platform_has_it {
        o.fail(format!(
            "{PLATFORM} has no `{FEATURE}` feature: the release workflow builds with it"
        ));
    }
}

/// Every workflow but the release ones: none mentions the release identity
/// (`release-identity`, `-ReleaseIdentity`). How many were read.
fn check_workflows(dir: &Path, o: &mut Outcome) -> Result<usize, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut n = 0;
    for e in entries {
        let path = e.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_dir() || name.starts_with(RELEASE_WORKFLOW_PREFIX) {
            continue;
        }
        check_text(&path, "CI builds the development identity", o)?;
        n += 1;
    }
    Ok(n)
}

fn check_text(path: &Path, why: &str, o: &mut Outcome) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    for needle in [FEATURE, "ReleaseIdentity"] {
        if text.contains(needle) {
            o.fail(format!("{} mentions {needle}: {why}", path.display()));
        }
    }
    Ok(())
}

/// What `check-binary` expects of the files besides the bridge and hot
/// reload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expect {
    /// The release identity's marker, and not the development one. Without
    /// it, the release identity's marker fails the file.
    pub release_identity: bool,
    /// GPUI's precompiled Metal shaders, not the run-time compiled ones.
    pub precompiled_shaders: bool,
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    bytes.windows(needle.len()).any(|w| w == needle)
}

/// `cargo xtask check-binary [--release-identity] [--precompiled-shaders]
/// <file>…`: the identity and shader checks. Returns the failures.
pub fn check_binaries(files: &[String], expect: Expect) -> Result<Vec<String>, String> {
    let mut failures = Vec::new();
    for f in files {
        let bytes = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
        let release = contains(&bytes, RELEASE_MARKER);
        let development = contains(&bytes, DEVELOPMENT_MARKER);
        if expect.release_identity {
            if !release {
                failures.push(format!(
                    "{f} has no {RELEASE_MARKER}: not built with the release identity"
                ));
            }
            if development {
                failures.push(format!(
                    "{f} contains {DEVELOPMENT_MARKER}: built with the development identity"
                ));
            }
        } else if release {
            failures.push(format!(
                "{f} contains {RELEASE_MARKER}: the release identity is built in (pass --release-identity for the release build)"
            ));
        }
        if bytes.starts_with(b"MZ") {
            let product = if expect.release_identity {
                PRODUCTS.0
            } else {
                PRODUCTS.1
            };
            if !names_product(&bytes, product) {
                failures.push(format!(
                    "{f} has no version resource naming {product}: Windows shows it without its icon (app/drifting/build.rs)"
                ));
            }
        }
        if expect.precompiled_shaders {
            if contains(&bytes, RUNTIME_SHADERS_MARKER) {
                failures.push(format!(
                    "{f} compiles GPUI's Metal shaders at run time (\"{RUNTIME_SHADERS_MARKER}\"): build without the app's default features"
                ));
            }
            if !contains(&bytes, PRECOMPILED_SHADERS_MARKER) {
                failures.push(format!(
                    "{f} has no precompiled Metal shaders (\"{PRECOMPILED_SHADERS_MARKER}\"); a macOS executable is expected"
                ));
            }
        }
    }
    Ok(failures)
}

/// Whether a Windows executable's version resource has `ProductName` =
/// `product`: the key, its end, padding to four bytes, then the value, all
/// UTF-16.
fn names_product(bytes: &[u8], product: &str) -> bool {
    let wide = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let (key, value) = (wide("ProductName\0"), wide(&format!("{product}\0")));
    bytes
        .windows(key.len())
        .enumerate()
        .filter(|(_, w)| *w == key)
        .any(|(at, _)| {
            let after = &bytes[at + key.len()..];
            after.starts_with(&value)
                || after.starts_with(&[0, 0]) && after[2..].starts_with(&value)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn meta(packages: serde_json::Value) -> Metadata {
        let members: Vec<serde_json::Value> = packages
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].clone())
            .collect();
        Metadata::parse(
            &json!({ "packages": packages, "workspace_members": members, "resolve": { "nodes": [] } }),
            "/w/next",
        )
    }

    fn package(
        name: &str,
        features: serde_json::Value,
        deps: serde_json::Value,
    ) -> serde_json::Value {
        json!({
            "id": name, "name": name, "version": "0.0.0", "license": "AGPL-3.0-or-later",
            "manifest_path": format!("/w/next/crates/{name}/Cargo.toml"),
            "features": features, "dependencies": deps,
        })
    }

    fn platform() -> serde_json::Value {
        package(
            PLATFORM,
            json!({ "default": ["network"], "network": [], FEATURE: [] }),
            json!([]),
        )
    }

    fn uses_platform(features: &[&str], kind: Option<&str>) -> serde_json::Value {
        json!([{ "name": PLATFORM, "kind": kind, "optional": false, "features": features }])
    }

    fn failures(packages: serde_json::Value) -> Vec<String> {
        let mut o = Outcome::default();
        check_manifests(&meta(packages), &mut o);
        o.failures
    }

    #[test]
    fn the_markers_are_dr_platforms() {
        assert_eq!(
            DEVELOPMENT_MARKER,
            dr_platform::identity::DEVELOPMENT_MARKER
        );
        assert_eq!(RELEASE_MARKER, dr_platform::identity::RELEASE_MARKER);
        // xtask's tests are a development build.
        assert_eq!(dr_platform::identity::BUILD_MARKER, DEVELOPMENT_MARKER);
    }

    const APP: &str = APPS[0];

    #[test]
    fn only_the_apps_own_feature_turns_the_release_identity_on() {
        let app = package(
            APP,
            json!({
                "default": ["runtime-shaders"],
                "runtime-shaders": [],
                FEATURE: ["dr-platform/release-identity"],
                "debug-bridge": [],
                "hot-reload": ["gpui/hot-reload"],
            }),
            uses_platform(&[], None),
        );
        let shell = package("dr-shell", json!({}), uses_platform(&[], Some("dev")));
        assert!(failures(json!([platform(), app.clone(), shell])).is_empty());
        let phone = |default: &[&str]| {
            package(
                "drifting-ios",
                json!({ "default": default, FEATURE: ["dr-platform/release-identity"] }),
                uses_platform(&[], None),
            )
        };
        assert!(failures(json!([platform(), app.clone(), phone(&[])])).is_empty());
        let on = json!([platform(), app.clone(), phone(&[FEATURE])]);
        assert_eq!(failures(on).len(), 1);

        // On by default, in the app or in dr-platform.
        let on = package(
            APP,
            json!({ "default": ["release"], "release": [FEATURE], FEATURE: ["dr-platform/release-identity"] }),
            uses_platform(&[], None),
        );
        let f = failures(json!([platform(), on]));
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].contains("default features"));
        let platform_on = package(
            PLATFORM,
            json!({ "default": [FEATURE], FEATURE: [] }),
            json!([]),
        );
        assert_eq!(failures(json!([platform_on, app.clone()])).len(), 1);

        // Asked for in a dependency, dev-dependencies too.
        for kind in [None, Some("dev"), Some("build")] {
            let asks = package("dr-shell", json!({}), uses_platform(&[FEATURE], kind));
            assert_eq!(
                failures(json!([platform(), app.clone(), asks])).len(),
                1,
                "{kind:?}"
            );
        }

        // Forwarded by another crate.
        let forwards = package(
            "dr-shell",
            json!({ "release": ["dr-platform?/release-identity"] }),
            uses_platform(&[], None),
        );
        assert_eq!(
            failures(json!([platform(), app.clone(), forwards])).len(),
            1
        );

        // dr-platform without the feature.
        let bare = package(PLATFORM, json!({ "default": [] }), json!([]));
        assert_eq!(failures(json!([bare, app])).len(), 1);
    }

    #[test]
    fn the_release_identity_never_comes_with_the_bridge_or_hot_reload() {
        for (feature, entries) in [
            (
                FEATURE,
                json!(["dr-platform/release-identity", "debug-bridge"]),
            ),
            (
                FEATURE,
                json!(["dr-platform/release-identity", "hot-reload"]),
            ),
        ] {
            let app = package(
                APP,
                json!({ feature: entries, "debug-bridge": [], "hot-reload": [] }),
                uses_platform(&[], None),
            );
            assert_eq!(failures(json!([platform(), app])).len(), 1);
        }
        let app = package(
            APP,
            json!({ FEATURE: ["dr-platform/release-identity"], "debug-bridge": [FEATURE] }),
            uses_platform(&[], None),
        );
        assert_eq!(failures(json!([platform(), app])).len(), 1);
    }

    #[test]
    fn ci_and_the_dev_launcher_never_ask_for_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("next.yml"), "cargo build -p drifting\n").unwrap();
        std::fs::write(
            dir.path().join("release-next.yml"),
            "script/bundle-mac --dist --release-identity\n",
        )
        .unwrap();
        let mut o = Outcome::default();
        assert_eq!(check_workflows(dir.path(), &mut o).unwrap(), 1);
        assert!(o.failures.is_empty(), "{:?}", o.failures);
        std::fs::write(
            dir.path().join("ci.yml"),
            "script/bundle-windows.ps1 -ReleaseIdentity\n",
        )
        .unwrap();
        check_workflows(dir.path(), &mut o).unwrap();
        assert_eq!(o.failures.len(), 1, "{:?}", o.failures);
        let dev = dir.path().join("dev.rs");
        std::fs::write(&dev, "\"--features\", \"release-identity\"").unwrap();
        check_text(&dev, "dev", &mut o).unwrap();
        assert_eq!(o.failures.len(), 2);
    }

    #[test]
    fn a_windows_executable_names_its_product() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, marker: &str, product: Option<&str>| {
            let mut bytes = b"MZ\x90\x00".to_vec();
            bytes.extend_from_slice(marker.as_bytes());
            if let Some(product) = product {
                let words = format!("ProductName\0\0{product}\0");
                bytes.extend(words.encode_utf16().flat_map(u16::to_le_bytes));
            }
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        };
        let plain = Expect::default();
        let shipped = Expect {
            release_identity: true,
            ..plain
        };
        let count = |f: &str, expect| check_binaries(&[f.to_owned()], expect).unwrap().len();
        let dev = write("dev", DEVELOPMENT_MARKER, Some("Drifting Next"));
        let release = write("release", RELEASE_MARKER, Some("Drifting"));
        assert_eq!((count(&dev, plain), count(&release, shipped)), (0, 0));
        let bare = write("bare", RELEASE_MARKER, None);
        let mixed = write("mixed", RELEASE_MARKER, Some("Drifting Next"));
        assert_eq!((count(&bare, shipped), count(&mixed, shipped)), (1, 1));
        let bare = write("bare-dev", DEVELOPMENT_MARKER, None);
        assert_eq!(count(&bare, plain), 1);
    }

    #[test]
    fn binaries_say_which_identity_and_shaders_they_carry() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, parts: &[&str]| {
            let path = dir.path().join(name);
            let mut bytes = b"\x7fELF\x00".to_vec();
            for p in parts {
                bytes.extend_from_slice(p.as_bytes());
                bytes.push(0);
            }
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        };
        let dev = write("dev", &[DEVELOPMENT_MARKER, RUNTIME_SHADERS_MARKER]);
        let release = write("release", &[RELEASE_MARKER, PRECOMPILED_SHADERS_MARKER]);
        let release_runtime = write("release-runtime", &[RELEASE_MARKER, RUNTIME_SHADERS_MARKER]);
        let none = write("none", &[]);
        let plain = Expect::default();
        let shipped = Expect {
            release_identity: true,
            precompiled_shaders: true,
        };
        assert!(
            check_binaries(&[dev.clone(), none.clone()], plain)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            check_binaries(std::slice::from_ref(&release), plain)
                .unwrap()
                .len(),
            1
        );
        assert!(
            check_binaries(std::slice::from_ref(&release), shipped)
                .unwrap()
                .is_empty()
        );
        // The development build, a file with no marker, run-time shaders.
        assert_eq!(check_binaries(&[dev], shipped).unwrap().len(), 4);
        assert_eq!(check_binaries(&[none], shipped).unwrap().len(), 2);
        assert_eq!(
            check_binaries(&[release_runtime], shipped).unwrap().len(),
            2
        );
        assert!(
            check_binaries(
                &[dir.path().join("missing").to_string_lossy().into_owned()],
                plain
            )
            .is_err()
        );
    }
}
