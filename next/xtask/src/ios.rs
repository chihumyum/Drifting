//! `cargo xtask ios`: build the phone app (`app/drifting-ios`) for the iOS
//! Simulator, put its bundle together, install it and start it.
//!
//! Building, signing and starting need Xcode's SDK and simulators, no
//! project and no developer account: `cargo build` makes the executable,
//! this makes the `.app` around it (`app/drifting-ios/Info.plist`, the
//! fonts), `codesign` signs it ad hoc, `simctl` does the rest.
//!
//! A simulator keeps every app in a container of its own, away from this
//! Mac's data folders, so there is no profile unless `--instance` names one;
//! two worktrees that run at the same time use a simulator each
//! (`--device`). `--seed <preset>` writes one of `dr_testkit::seed`'s
//! libraries into the container before a first run (a library already there
//! stays). `--debug-bridge` builds the debug bridge in and gives it a folder
//! `cargo drifting app` can be pointed at (`dr_debug_protocol::place`).
//!
//! `--phone` builds for a real iPhone paired with this Mac instead, signs
//! with the developer's certificate and provisioning profile
//! (`crate::ios_phone`), installs it (over Wi-Fi too) and starts it.
//!
//! Docs: docs/rust-rewrite/phone-ios.md.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dr_debug_protocol::Paths;
use dr_debug_protocol::place::{DIR_ENV, fnv1a64};
use dr_testkit::seed::Preset;
use serde_json::json;

use crate::dev::{DEV_BUNDLE_ID, PROFILE_ENV, valid_instance};
use crate::ios_phone;

pub const PACKAGE: &str = "drifting-ios";
pub const TARGET: &str = "aarch64-apple-ios-sim";
pub const PHONE_TARGET: &str = "aarch64-apple-ios";
/// The home screen's, 60 points at both densities a phone has.
const ICONS: [&str; 2] = ["AppIcon60x60@2x.png", "AppIcon60x60@3x.png"];
/// The oldest iOS that has all we call (the menu over text is iOS 16's),
/// `MinimumOSVersion` in Info.plist.
pub const MINIMUM_IOS: &str = "16.0";
/// The rest of the development identity (dr-platform's `DEVELOPMENT`).
const APP_NAME: &str = "Drifting Next";
const URL_SCHEME: &str = "drifting-next-dev";
/// The simulator used when `--device` names none.
pub const DEFAULT_DEVICE: &str = "iPhone 17 Pro";
/// The simctl that comes installed with Xcode's simulators, called by its
/// path instead of `xcrun simctl`: after Xcode has been updated, the first
/// `xcrun simctl` (like `xcodebuild` and Simulator itself) installs its
/// components, which opens an administrator password dialog on the author's
/// screen. This one runs as it is.
const SIMCTL: &str =
    "/Library/Developer/PrivateFrameworks/CoreSimulator.framework/Versions/A/Resources/bin/simctl";
/// What simctl needs to find Xcode, when the caller has not said.
pub(crate) const DEVELOPER_DIR: &str = "/Applications/Xcode.app/Contents/Developer";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// A simulator's name or UDID; a phone's with `phone`.
    pub device: Option<String>,
    /// A real iPhone instead of a simulator.
    pub phone: bool,
    pub instance: Option<String>,
    pub seed: Option<String>,
    pub print_config: bool,
    pub build_only: bool,
    pub release: bool,
    pub debug_bridge: bool,
    pub app_args: Vec<String>,
}

pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |what: &str| {
            it.next()
                .filter(|v| !v.is_empty())
                .cloned()
                .ok_or(format!("{a} needs {what}"))
        };
        match a.as_str() {
            "--device" => o.device = Some(value("a simulator's or a phone's name or UDID")?),
            "--phone" => o.phone = true,
            "--instance" => o.instance = Some(valid_instance(&value("a name")?)?),
            "--seed" => {
                let name = value("a preset")?;
                if Preset::parse(&name).is_none() {
                    return Err(format!("--seed {name}: no such preset of dr_testkit::seed"));
                }
                o.seed = Some(name);
            }
            "--print-config" => o.print_config = true,
            "--build-only" => o.build_only = true,
            "--release" => o.release = true,
            "--debug-bridge" => o.debug_bridge = true,
            "--" => {
                o.app_args = it.cloned().collect();
                break;
            }
            other => return Err(format!("cargo xtask ios: unknown option {other}")),
        }
    }
    // Both write to or listen at a folder of this Mac that a simulator shares
    // and a phone does not.
    if o.phone && (o.seed.is_some() || o.debug_bridge) {
        return Err("--phone takes neither --seed nor --debug-bridge".into());
    }
    Ok(o)
}

impl Options {
    pub fn target(&self) -> &'static str {
        if self.phone { PHONE_TARGET } else { TARGET }
    }

    fn profile_dir(&self) -> &'static str {
        if self.release { "release" } else { "debug" }
    }

    fn instance_name(&self) -> String {
        dr_debug_protocol::place::instance_name(DEV_BUNDLE_ID, self.instance.as_deref())
    }

    /// The build, `--locked` like every check.
    pub fn build_command(&self) -> Vec<String> {
        let mut c = vec![
            "cargo",
            "build",
            "--locked",
            "-p",
            PACKAGE,
            "--target",
            self.target(),
        ];
        if self.release {
            c.push("--release");
        }
        if self.debug_bridge {
            c.extend(["--features", "debug-bridge"]);
        }
        c.into_iter().map(str::to_string).collect()
    }

    /// The bundle, in this checkout's `target/`.
    pub fn bundle(&self, next: &Path) -> PathBuf {
        next.join(if self.phone {
            "target/ios-phone"
        } else {
            "target/ios"
        })
        .join(self.profile_dir())
        .join(format!("{APP_NAME}.app"))
    }

    /// Where the bridge and its client meet: short enough for a socket's
    /// path, one per simulator and instance.
    pub fn bridge_dir(&self, udid: &str) -> PathBuf {
        let name = format!("{udid} {}", self.instance_name());
        std::env::temp_dir().join(format!("drifting-ios-{:016x}", fnv1a64(name.as_bytes())))
    }
}

/// One line of `simctl list devices --json` that can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub udid: String,
    pub runtime: String,
    pub booted: bool,
}

/// The available simulators in `simctl list devices --json`, oldest runtime
/// first (as the JSON's keys sort).
pub fn devices(json: &serde_json::Value) -> Vec<Device> {
    let mut found = Vec::new();
    for (runtime, list) in json["devices"].as_object().into_iter().flatten() {
        for d in list.as_array().into_iter().flatten() {
            if d["isAvailable"].as_bool() != Some(true) {
                continue;
            }
            let text = |key: &str| d[key].as_str().unwrap_or_default().to_owned();
            found.push(Device {
                name: text("name"),
                udid: text("udid"),
                runtime: runtime
                    .rsplit('.')
                    .next()
                    .unwrap_or(runtime)
                    .replacen('-', " ", 1)
                    .replace('-', "."),
                booted: text("state") == "Booted",
            });
        }
    }
    found.sort_by(|a, b| a.runtime.cmp(&b.runtime));
    found
}

/// The simulator `wanted` names (its UDID or its name; of several with one
/// name a booted one, else the newest runtime's), or [`DEFAULT_DEVICE`].
pub fn choose(devices: &[Device], wanted: Option<&str>) -> Result<Device, String> {
    let name = wanted.unwrap_or(DEFAULT_DEVICE);
    let mut matching: Vec<&Device> = devices
        .iter()
        .filter(|d| d.name == name || d.udid.eq_ignore_ascii_case(name))
        .collect();
    matching.sort_by_key(|d| d.booted);
    matching.last().map(|d| (*d).clone()).ok_or_else(|| {
        let known: Vec<String> = devices
            .iter()
            .map(|d| format!("  {} ({}, {})", d.name, d.runtime, d.udid))
            .collect();
        format!(
            "no simulator is called {name:?}; --device takes one of these names or UDIDs:\n{}",
            known.join("\n")
        )
    })
}

/// `app/drifting-ios/Info.plist` with the development identity and the
/// build's own values.
pub fn info_plist(template: &str, version: &str, build: &str, commit: &str, phone: bool) -> String {
    // CFBundleShortVersionString takes digits and dots only.
    let short = version.split('-').next().unwrap_or(version);
    template
        .replace("%BUNDLE_ID%", DEV_BUNDLE_ID)
        .replace("%APP_NAME%", APP_NAME)
        .replace("%URL_SCHEME%", URL_SCHEME)
        .replace("%SHORT_VERSION%", short)
        .replace("%BUILD_NUMBER%", build)
        .replace("%COMMIT%", commit)
        .replace(
            "%PLATFORM%",
            if phone { "iPhoneOS" } else { "iPhoneSimulator" },
        )
}

fn simctl() -> Command {
    let mut c = Command::new(SIMCTL);
    if std::env::var_os("DEVELOPER_DIR").is_none() {
        c.env("DEVELOPER_DIR", DEVELOPER_DIR);
    }
    c
}

/// Runs `cmd` with its output on this terminal.
pub(crate) fn run_step(what: &str, cmd: &mut Command) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("{what}: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("{what} failed ({status})"))
}

/// Runs `cmd` and gives back what it printed.
pub(crate) fn read_step(what: &str, cmd: &mut Command) -> Result<String, String> {
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{what} failed ({})", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// The `version` of a member's Cargo.toml.
fn version_of(manifest: &Path) -> Result<String, String> {
    let text =
        std::fs::read_to_string(manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    text.lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: no version", manifest.display()))
}

/// The program and the bundle around it, unsigned.
fn build(root: &Path, next: &Path, o: &Options) -> Result<PathBuf, String> {
    let commit = git(root, &["rev-parse", "--short=8", "HEAD"]).unwrap_or("unknown".into());
    let argv = o.build_command();
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    run_step(
        "the build",
        Command::new(cargo)
            .current_dir(next)
            .args(&argv[1..])
            .env("IPHONEOS_DEPLOYMENT_TARGET", MINIMUM_IOS)
            .env("DRIFTING_BUILD_COMMIT", &commit),
    )?;

    let app = o.bundle(next);
    let io = |path: &Path| {
        let path = path.display().to_string();
        move |e: std::io::Error| format!("{path}: {e}")
    };
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(io(&app))?;
    }
    std::fs::create_dir_all(&app).map_err(io(&app))?;
    let binary = next
        .join("target")
        .join(o.target())
        .join(o.profile_dir())
        .join(PACKAGE);
    std::fs::copy(&binary, app.join(PACKAGE)).map_err(io(&binary))?;
    let crate_dir = next.join("app").join(PACKAGE);
    let template = crate_dir.join("Info.plist");
    let plist = info_plist(
        &std::fs::read_to_string(&template).map_err(io(&template))?,
        &version_of(&crate_dir.join("Cargo.toml"))?,
        &git(root, &["rev-list", "--count", "HEAD"]).unwrap_or("1".into()),
        &commit,
        o.phone,
    );
    std::fs::write(app.join("Info.plist"), plist).map_err(io(&app))?;
    for icon in ICONS {
        let from = crate_dir.join("icons").join(icon);
        std::fs::copy(&from, app.join(icon)).map_err(io(&from))?;
    }
    // What iOS asks the author with, in every language, and the privacy
    // manifest.
    run_step(
        "copying the resources",
        Command::new("ditto")
            .arg(crate_dir.join("resources"))
            .arg(&app),
    )?;
    // dr-ui looks in `fonts` next to the executable. They are built, not
    // committed; the script says how when they are missing.
    run_step(
        "copying the fonts",
        Command::new(next.join("crates/dr-ui/script/install-fonts"))
            .arg(&app)
            .stdout(Stdio::null()),
    )?;
    run_step(
        "checking Info.plist",
        Command::new("plutil")
            .args(["-lint", "-s"])
            .arg(app.join("Info.plist")),
    )?;
    Ok(app)
}

/// A simulator asks for no developer: signed ad hoc.
fn sign_ad_hoc(app: &Path) -> Result<(), String> {
    run_step(
        "signing",
        Command::new("codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(app)
            .stderr(Stdio::null()),
    )
}

fn boot(device: &Device) -> Result<(), String> {
    if !device.booted {
        run_step(
            "booting the simulator",
            simctl().args(["boot", &device.udid]),
        )?;
    }
    // Waits until the system in it is up; returns at once when it is.
    run_step(
        "waiting for the simulator",
        simctl()
            .args(["bootstatus", &device.udid])
            .stdout(Stdio::null()),
    )
}

/// The app's data folder in the simulator (`dr_platform::AppDirs::own`),
/// once the app is installed.
fn data_dir(device: &Device, o: &Options) -> Result<PathBuf, String> {
    let container = read_step(
        "finding the app's container",
        simctl().args(["get_app_container", &device.udid, DEV_BUNDLE_ID, "data"]),
    )?;
    Ok(Path::new(&container)
        .join("Library/Application Support")
        .join(o.instance_name()))
}

/// Writes the seed library unless the app has one already.
fn seed(next: &Path, preset: &str, data: &Path) -> Result<(), String> {
    let library = data.join("library");
    if library.join("library.sqlite").exists() {
        eprintln!(
            "cargo xtask ios: there is a library already, so no seed (to start over: simctl uninstall, then again)"
        );
        return Ok(());
    }
    std::fs::create_dir_all(&library).map_err(|e| format!("{}: {e}", library.display()))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    run_step(
        "writing the seed library",
        Command::new(cargo)
            .current_dir(next)
            .args(["run", "--locked", "-q", "-p", "dr-cli", "--"])
            .args(["workspace", "scenario", &format!("seed:{preset}")])
            .arg("--library")
            .arg(&library)
            .arg("--yes")
            .stdout(Stdio::null()),
    )
}

pub fn config(next: &Path, o: &Options, device: Option<&Device>) -> serde_json::Value {
    let bridge = device.map(|d| Paths::under(&o.bridge_dir(&d.udid)));
    json!({
        "package": PACKAGE,
        "target": o.target(),
        "bundleId": DEV_BUNDLE_ID,
        "instanceName": o.instance_name(),
        "profile": o.instance,
        "command": o.build_command(),
        "bundle": o.bundle(next).to_string_lossy(),
        "simctl": SIMCTL,
        "device": device.map(|d| json!({
            "name": d.name,
            "udid": d.udid,
            "runtime": d.runtime,
            "booted": d.booted,
        })),
        "seed": o.seed,
        "debugBridge": bridge.map(|p| json!({
            "enabled": o.debug_bridge,
            "connectionFile": p.connection.to_string_lossy(),
            "socket": p.socket.to_string_lossy(),
        })),
    })
}

/// Whether a variable of this command's own environment goes to the app: a
/// development switch, except the two this command decides.
fn forwarded(name: &str) -> bool {
    name.starts_with("DRIFTING_") && name != PROFILE_ENV && name != DIR_ENV
}

fn find_device(o: &Options) -> Result<Device, String> {
    let list = read_step(
        "listing the simulators",
        simctl().args(["list", "devices", "--json"]),
    )?;
    let list = serde_json::from_str(&list).map_err(|e| format!("simctl list: {e}"))?;
    choose(&devices(&list), o.device.as_deref())
}

pub fn run(root: &Path, next: &Path, args: &[String]) -> Result<i32, String> {
    let o = parse(args)?;
    if o.print_config {
        // Also where there is no Xcode: without a simulator then.
        let device = if o.phone { None } else { find_device(&o).ok() };
        let config = config(next, &o, device.as_ref());
        println!(
            "{}",
            serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?
        );
        return Ok(0);
    }
    if !cfg!(target_os = "macos") {
        return Err("cargo xtask ios needs macOS with Xcode's iOS SDK".into());
    }
    if o.phone {
        return run_on_phone(root, next, &o);
    }
    if o.build_only {
        let app = build(root, next, &o)?;
        sign_ad_hoc(&app)?;
        println!("{}", app.display());
        return Ok(0);
    }
    let device = find_device(&o)?;
    let app = build(root, next, &o)?;
    sign_ad_hoc(&app)?;
    eprintln!(
        "cargo xtask ios: {} ({}, {})",
        device.name, device.runtime, device.udid
    );
    boot(&device)?;
    run_step(
        "installing",
        simctl()
            .args([OsStr::new("install"), OsStr::new(&device.udid)])
            .arg(&app),
    )?;
    let data = data_dir(&device, &o)?;
    if let Some(preset) = &o.seed {
        seed(next, preset, &data)?;
    }

    let mut launch = simctl();
    launch.args([
        "launch",
        "--terminate-running-process",
        &device.udid,
        DEV_BUNDLE_ID,
    ]);
    launch.args(&o.app_args);
    // simctl gives the app the variables with this prefix, without it. The
    // development switches set for this command reach the app, as they do
    // under `cargo xtask dev` (`DRIFTING_BOOK`, `DRIFTING_APPEARANCE`, …).
    for (name, value) in std::env::vars_os() {
        if let Some(name) = name.to_str().filter(|n| forwarded(n)) {
            launch.env(format!("SIMCTL_CHILD_{name}"), value);
        }
    }
    if let Some(profile) = &o.instance {
        launch.env(format!("SIMCTL_CHILD_{PROFILE_ENV}"), profile);
    }
    let bridge = o.bridge_dir(&device.udid);
    if o.debug_bridge {
        // iOS ends an app without telling it: what an earlier run left is
        // not this one's.
        let _ = std::fs::remove_dir_all(&bridge);
        std::fs::create_dir_all(&bridge).map_err(|e| format!("{}: {e}", bridge.display()))?;
        launch.env(format!("SIMCTL_CHILD_{DIR_ENV}"), &bridge);
    }
    let started = read_step("starting the app", &mut launch)?;
    println!("{started}");
    println!("data: {}", data.display());
    println!(
        "screenshot: {SIMCTL} io {} screenshot <file.png>",
        device.udid
    );
    if o.debug_bridge {
        println!(
            "bridge: {DIR_ENV}={} cargo drifting app state",
            bridge.display()
        );
    }
    Ok(0)
}

/// `--phone`. What a build would need at its end is looked for first: a
/// release build takes minutes.
fn run_on_phone(root: &Path, next: &Path, o: &Options) -> Result<i32, String> {
    let phone = match ios_phone::find(o.device.as_deref()) {
        Ok(phone) => Some(phone),
        // The bundle can be made without one at hand.
        Err(_) if o.build_only && o.device.is_none() => None,
        Err(e) => return Err(e),
    };
    let signing = ios_phone::signing(DEV_BUNDLE_ID, phone.as_ref())?;
    let app = build(root, next, o)?;
    signing.sign(&app, DEV_BUNDLE_ID)?;
    let Some(phone) = phone.filter(|_| !o.build_only) else {
        println!("{}", app.display());
        return Ok(0);
    };
    eprintln!("cargo xtask ios: {} (iOS {})", phone.model, phone.os);
    ios_phone::install(&phone, &app)?;
    let mut env: Vec<(String, std::ffi::OsString)> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value)))
        .filter(|(name, _)| forwarded(name))
        .collect();
    if let Some(profile) = &o.instance {
        env.push((PROFILE_ENV.into(), profile.into()));
    }
    ios_phone::launch(&phone, DEV_BUNDLE_ID, &o.app_args, &env)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn options() {
        let o = parse(&args(&[
            "--device",
            "iPhone 17",
            "--instance",
            "two",
            "--seed",
            "lite",
            "--debug-bridge",
            "--",
            "-AppleLanguages",
            "(zh-Hans)",
        ]))
        .unwrap();
        assert_eq!(o.device.as_deref(), Some("iPhone 17"));
        assert_eq!(o.instance_name(), "cc.drifting.next.dev.two");
        assert_eq!(o.seed.as_deref(), Some("lite"));
        assert_eq!(o.app_args, ["-AppleLanguages", "(zh-Hans)"]);
        assert_eq!(
            o.build_command().join(" "),
            "cargo build --locked -p drifting-ios --target aarch64-apple-ios-sim --features debug-bridge"
        );
        for bad in [
            &["--seed", "none"][..],
            &["--seed"],
            &["--instance", "Bad Name"],
            &["--what"],
            &["--phone", "--seed", "lite"],
            &["--phone", "--debug-bridge"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_phone_build_is_kept_apart() {
        let next = Path::new("/next");
        let phone = parse(&args(&["--phone", "--release"])).unwrap();
        assert_eq!(
            phone.build_command().join(" "),
            "cargo build --locked -p drifting-ios --target aarch64-apple-ios --release"
        );
        let simulator = parse(&args(&["--release"])).unwrap();
        assert_ne!(phone.bundle(next), simulator.bundle(next));
    }

    #[test]
    fn a_simulator_is_found_by_name_or_udid() {
        let list = json!({"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-27-0": [
                {"name": "iPhone 17 Pro", "udid": "B", "state": "Shutdown", "isAvailable": true},
                {"name": "iPhone 9", "udid": "X", "state": "Shutdown", "isAvailable": false},
            ],
            "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [
                {"name": "iPhone 17 Pro", "udid": "A", "state": "Shutdown", "isAvailable": true},
                {"name": "iPhone 17", "udid": "C", "state": "Booted", "isAvailable": true},
            ],
        }});
        let mut all = devices(&list);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].runtime, "iOS 26.5");
        // The newest of one name, or the one that is running.
        assert_eq!(choose(&all, None).unwrap().udid, "B");
        all[0].booted = true;
        assert_eq!(choose(&all, None).unwrap().udid, "A");
        assert_eq!(choose(&all, Some("c")).unwrap().name, "iPhone 17");
        assert!(
            choose(&all, Some("iPhone 9"))
                .unwrap_err()
                .contains("iPhone 17")
        );
    }

    #[test]
    fn the_bundle_is_described_completely() {
        let next = crate::repo::Repo::locate().next;
        let dir = next.join("app").join(PACKAGE);
        let template = std::fs::read_to_string(dir.join("Info.plist")).unwrap();
        let version = version_of(&dir.join("Cargo.toml")).unwrap();
        let plist = info_plist(&template, &version, "42", "0123abcd", false);
        assert!(
            !plist.contains("%<") && !plist.contains("<string>%"),
            "{plist}"
        );
        assert!(plist.contains(&format!("<string>{MINIMUM_IOS}</string>")));
        assert!(plist.contains("<string>iPhoneSimulator</string>"));
        let dev = dr_platform::identity::DEVELOPMENT;
        assert_eq!(
            (DEV_BUNDLE_ID, APP_NAME, URL_SCHEME),
            (dev.bundle_id, dev.product_name, dev.url_scheme)
        );
        for name in [DEV_BUNDLE_ID, APP_NAME, URL_SCHEME] {
            assert!(
                plist.contains(&format!("<string>{name}</string>")),
                "{name}"
            );
        }
        let phone = info_plist(&template, &version, "42", "0123abcd", true);
        assert!(phone.contains("<string>iPhoneOS</string>"));
        assert!(plist.contains("<string>AppIcon60x60</string>"));
        assert!(ICONS.iter().all(|i| dir.join("icons").join(i).is_file()));
        // Both apps are one version.
        let desktop = version_of(&next.join("app/drifting/Cargo.toml")).unwrap();
        assert_eq!(version, desktop);
    }

    #[test]
    fn development_switches_reach_the_app() {
        assert!(forwarded("DRIFTING_BOOK") && forwarded("DRIFTING_DEV_PROBE"));
        assert!(!forwarded(PROFILE_ENV) && !forwarded(DIR_ENV) && !forwarded("HOME"));
    }

    #[test]
    fn the_bridges_socket_has_a_short_enough_path() {
        let o = Options::default();
        let udid = "2A533F92-BF08-4989-B2C2-152F73BF1D44";
        let paths = Paths::under(&o.bridge_dir(udid));
        assert!(paths.socket.as_os_str().len() < dr_debug_protocol::place::MAX_SOCKET_PATH);
        assert_ne!(o.bridge_dir(udid), o.bridge_dir("another"));
    }
}
