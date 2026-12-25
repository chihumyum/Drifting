//! A real iPhone for `cargo xtask ios --phone`: which one, what signs the
//! app for it, and putting it there.
//!
//! An app runs on a phone when it is signed with a developer's certificate
//! and carries a provisioning profile of the same team that names the app
//! and the phone. Both are looked for where Xcode keeps them; neither is
//! made here (phone-ios.md says how the profile comes about). Nothing here
//! prints a phone's name or identifiers.
//!
//! `devicectl` is called by the path it is installed at and never through
//! `xcrun`, for the reason `ios.rs` gives for simctl.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::ios::{DEVELOPER_DIR, read_step, run_step};

const DEVICECTL: &str =
    "/Library/Developer/PrivateFrameworks/CoreDevice.framework/Versions/A/Resources/bin/devicectl";
/// Where Xcode keeps profiles: 16 and later, and before that.
const PROFILE_DIRS: [&str; 2] = [
    "Library/Developer/Xcode/UserData/Provisioning Profiles",
    "Library/MobileDevice/Provisioning Profiles",
];

fn devicectl() -> Command {
    let mut c = Command::new(DEVICECTL);
    if std::env::var_os("DEVELOPER_DIR").is_none() {
        c.env("DEVELOPER_DIR", DEVELOPER_DIR);
    }
    c
}

/// An iPhone paired with this Mac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phone {
    pub name: String,
    pub udid: String,
    pub model: String,
    pub os: String,
    pub developer_mode: bool,
    /// It answers now, by cable or over Wi-Fi.
    pub here: bool,
}

/// The real iPhones in `devicectl list devices`' JSON. One that was paired a
/// moment ago has no `reality`, model name or Developer Mode there until
/// something has connected to it, so only what is said against it counts.
fn phones(list: &Value) -> Vec<Phone> {
    let devices = list["result"]["devices"].as_array();
    let real = devices.into_iter().flatten().filter(|d| {
        let hardware = &d["hardwareProperties"];
        let real = hardware["reality"].as_str().unwrap_or("physical") == "physical";
        real && hardware["deviceType"] == "iPhone"
    });
    real.map(|d| {
        let text = |group: &str, key: &str| d[group][key].as_str().unwrap_or_default().to_owned();
        Phone {
            name: text("deviceProperties", "name"),
            udid: text("hardwareProperties", "udid"),
            model: match text("hardwareProperties", "marketingName") {
                unknown if unknown.is_empty() => "iPhone".into(),
                model => model,
            },
            os: text("deviceProperties", "osVersionNumber"),
            developer_mode: text("deviceProperties", "developerModeStatus") != "disabled",
            here: !matches!(
                text("connectionProperties", "tunnelState").as_str(),
                "" | "unavailable"
            ),
        }
    })
    .collect()
}

/// The phone `wanted` names (its name or UDID), or the only one there is, or
/// the only one that answers.
fn choose(phones: &[Phone], wanted: Option<&str>) -> Result<Phone, String> {
    let mut named: Vec<&Phone> = phones
        .iter()
        .filter(|p| wanted.is_none_or(|w| p.name == w || p.udid.eq_ignore_ascii_case(w)))
        .collect();
    if named.iter().filter(|p| p.here).count() == 1 {
        named.retain(|p| p.here);
    }
    let phone = match named[..] {
        [one] => one,
        [] if wanted.is_some() => return Err("no paired iPhone is called that".into()),
        [] => {
            return Err(
                "no iPhone is paired with this Mac: connect one by cable once and trust it".into(),
            );
        }
        _ => return Err("several iPhones are paired: name one with --device".into()),
    };
    if !phone.developer_mode {
        return Err(format!(
            "turn on Developer Mode on the {}: Settings, Privacy & Security",
            phone.model
        ));
    }
    Ok(phone.clone())
}

pub fn find(wanted: Option<&str>) -> Result<Phone, String> {
    let out = std::env::temp_dir().join(format!("drifting-phones-{}.json", std::process::id()));
    let listed = run_step(
        "listing the paired phones",
        devicectl()
            .args(["list", "devices", "--timeout", "20", "--json-output"])
            .arg(&out)
            .stdout(Stdio::null()),
    );
    let text = std::fs::read_to_string(&out);
    let _ = std::fs::remove_file(&out);
    listed?;
    let text = text.map_err(|e| format!("devicectl list: {e}"))?;
    let list = serde_json::from_str(&text).map_err(|e| format!("devicectl list: {e}"))?;
    choose(&phones(&list), wanted)
}

/// A provisioning profile, as far as signing goes by it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Profile {
    path: PathBuf,
    team: String,
    /// Without the team: a bundle id, or one ending in `*`.
    app: String,
    /// `2027-08-08T01:02:03Z`.
    expires: String,
    phones: Vec<String>,
    /// SHA-1 of each certificate it lets sign, as `security` prints them.
    certificates: Vec<String>,
}

impl Profile {
    fn covers(&self, bundle_id: &str) -> bool {
        match self.app.strip_suffix('*') {
            Some(prefix) => bundle_id.starts_with(prefix),
            None => self.app == bundle_id,
        }
    }
}

/// What signs the app.
#[derive(Debug, PartialEq, Eq)]
pub struct Signing {
    profile: PathBuf,
    team: String,
    certificate: String,
}

/// The profile that covers the app and the phone and whose certificate is in
/// the keychain: one for just this app before a wildcard, then the one that
/// lasts longest.
fn choose_signing(
    profiles: &[Profile],
    bundle_id: &str,
    udid: Option<&str>,
    keychain: &[String],
    now: &str,
) -> Result<Signing, String> {
    let mut covering: Vec<&Profile> = profiles.iter().filter(|p| p.covers(bundle_id)).collect();
    if covering.is_empty() {
        return Err(format!(
            "no provisioning profile is for {bundle_id}: docs/rust-rewrite/phone-ios.md says how to get one"
        ));
    }
    covering.retain(|p| p.expires.as_str() > now);
    if covering.is_empty() {
        return Err(format!("the provisioning profile for {bundle_id} is over"));
    }
    if let Some(udid) = udid {
        covering.retain(|p| p.phones.iter().any(|u| u.eq_ignore_ascii_case(udid)));
        if covering.is_empty() {
            return Err(format!(
                "the provisioning profile for {bundle_id} does not name this phone"
            ));
        }
    }
    covering.sort_by_key(|p| (!p.app.ends_with('*'), p.expires.clone()));
    covering
        .iter()
        .rev()
        .find_map(|p| {
            let certificate = p.certificates.iter().find(|c| keychain.contains(c))?;
            Some(Signing {
                profile: p.path.clone(),
                team: p.team.clone(),
                certificate: certificate.clone(),
            })
        })
        .ok_or_else(|| {
            format!("the certificate of the profile for {bundle_id} is not in this Mac's keychain")
        })
}

/// Runs `cmd` with `input` and gives back what it wrote.
fn pipe(what: &str, cmd: &mut Command, input: &[u8]) -> Result<Vec<u8>, String> {
    let fail = |e: std::io::Error| format!("{what}: {e}");
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(fail)?;
    // Small enough for the pipe to hold: a profile or a certificate, whose
    // reader takes all of it before it writes.
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(input)
        .map_err(fail)?;
    let out = child.wait_with_output().map_err(fail)?;
    out.status
        .success()
        .then_some(out.stdout)
        .ok_or_else(|| format!("{what} failed ({})", out.status))
}

/// One value of a property list.
fn value(plist: &[u8], key: &str, form: &str) -> Result<String, String> {
    let out = pipe(
        key,
        Command::new("plutil").args(["-extract", key, form, "-o", "-", "-"]),
        plist,
    )?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// A profile, or nothing when it is for another app.
fn read_profile(path: &Path, bundle_id: &str) -> Result<Option<Profile>, String> {
    let plist = Command::new("security")
        .args(["cms", "-D", "-i"])
        .arg(path)
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("security: {e}"))?
        .stdout;
    let id = value(&plist, "Entitlements.application-identifier", "raw")?;
    let (team, app) = id.split_once('.').ok_or("a profile without a team")?;
    let mut profile = Profile {
        path: path.to_owned(),
        team: team.to_owned(),
        app: app.to_owned(),
        ..Profile::default()
    };
    if !profile.covers(bundle_id) {
        return Ok(None);
    }
    profile.expires = value(&plist, "ExpirationDate", "raw")?;
    profile.phones = value(&plist, "ProvisionedDevices", "json")
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let count = value(&plist, "DeveloperCertificates", "raw")?;
    for i in 0..count.parse().unwrap_or(0) {
        let base64 = value(&plist, &format!("DeveloperCertificates.{i}"), "raw")?;
        let der = pipe(
            "base64",
            Command::new("base64").arg("-d"),
            base64.as_bytes(),
        )?;
        let sum = pipe("shasum", Command::new("shasum").args(["-a", "1"]), &der)?;
        let sum = String::from_utf8_lossy(&sum).to_uppercase();
        profile
            .certificates
            .extend(sum.split_whitespace().next().map(str::to_owned));
    }
    Ok(Some(profile))
}

/// The SHA-1s in `security find-identity`'s listing.
fn identities(listing: &str) -> Vec<String> {
    listing
        .split_whitespace()
        .filter(|w| w.len() == 40 && w.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_uppercase)
        .collect()
}

pub fn signing(bundle_id: &str, phone: Option<&Phone>) -> Result<Signing, String> {
    let home = std::env::home_dir().ok_or("no home folder")?;
    let mut profiles = Vec::new();
    for dir in PROFILE_DIRS {
        for entry in std::fs::read_dir(home.join(dir)).into_iter().flatten() {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "mobileprovision") {
                // One that cannot be read is not the one.
                profiles.extend(read_profile(&path, bundle_id).ok().flatten());
            }
        }
    }
    let keychain = identities(&read_step(
        "listing the certificates",
        Command::new("security").args(["find-identity", "-v", "-p", "codesigning"]),
    )?);
    let now = read_step(
        "date",
        Command::new("date").args(["-u", "+%Y-%m-%dT%H:%M:%SZ"]),
    )?;
    let udid = phone.map(|p| p.udid.as_str());
    choose_signing(&profiles, bundle_id, udid, &keychain, &now)
}

/// What the signature says the app is; the keychain goes by it.
fn entitlements(team: &str, bundle_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>application-identifier</key>
	<string>{team}.{bundle_id}</string>
	<key>com.apple.developer.team-identifier</key>
	<string>{team}</string>
	<key>get-task-allow</key>
	<true/>
	<key>keychain-access-groups</key>
	<array>
		<string>{team}.{bundle_id}</string>
	</array>
</dict>
</plist>
"#
    )
}

impl Signing {
    pub fn sign(&self, app: &Path, bundle_id: &str) -> Result<(), String> {
        let embedded = app.join("embedded.mobileprovision");
        std::fs::copy(&self.profile, &embedded).map_err(|e| format!("the profile: {e}"))?;
        let file = app.with_extension("entitlements");
        std::fs::write(&file, entitlements(&self.team, bundle_id))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        run_step(
            "signing",
            Command::new("codesign")
                .args(["--force", "--timestamp=none", "--generate-entitlement-der"])
                .args(["--sign", &self.certificate, "--entitlements"])
                .arg(&file)
                .arg(app)
                .stderr(Stdio::null()),
        )
    }
}

pub fn install(phone: &Phone, app: &Path) -> Result<(), String> {
    run_step(
        "installing (is the phone unlocked, and on this Mac's Wi-Fi?)",
        devicectl()
            .args(["device", "install", "app", "--device", &phone.udid])
            .arg(app)
            // It lists the phone's identifiers and folders.
            .stdout(Stdio::null()),
    )
}

pub fn launch(
    phone: &Phone,
    bundle_id: &str,
    args: &[String],
    env: &[(String, OsString)],
) -> Result<(), String> {
    let mut c = devicectl();
    c.args(["device", "process", "launch", "--terminate-existing"])
        .args(["--device", &phone.udid, bundle_id])
        .args(args)
        .stdout(Stdio::null());
    for (name, value) in env {
        c.env(format!("DEVICECTL_CHILD_{name}"), value);
    }
    run_step("starting the app (is the phone unlocked?)", &mut c)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const APP: &str = "cc.example.app";
    const NOW: &str = "2026-12-26T00:00:00Z";

    fn profile(app: &str, expires: &str) -> Profile {
        Profile {
            path: format!("/{app}/{expires}").into(),
            team: "TEAM".into(),
            app: app.into(),
            expires: expires.into(),
            phones: vec!["PHONE".into()],
            certificates: vec!["AB".into()],
        }
    }

    fn pick(profiles: &[Profile]) -> Result<Signing, String> {
        choose_signing(profiles, APP, Some("phone"), &["AB".into()], NOW)
    }

    #[test]
    fn a_phone_is_found_among_simulators() {
        let device = |name: &str, reality: &str, mode: &str| {
            json!({
                "hardwareProperties": {"reality": reality, "deviceType": "iPhone", "udid": name.to_uppercase(), "marketingName": "iPhone 17"},
                "deviceProperties": {"name": name, "osVersionNumber": "27.2", "developerModeStatus": mode},
            })
        };
        let list = |d: Vec<Value>| phones(&json!({"result": {"devices": d}}));
        let one = list(vec![
            device("sim", "simulated", "enabled"),
            device("mine", "physical", "enabled"),
        ]);
        assert_eq!(choose(&one, None).unwrap().udid, "MINE");
        assert!(choose(&one, Some("sim")).is_err());
        let two = list(vec![
            device("mine", "physical", "enabled"),
            device("old", "physical", "disabled"),
        ]);
        assert!(choose(&two, None).unwrap_err().contains("--device"));
        assert_eq!(choose(&two, Some("Mine")).unwrap().name, "mine");
        assert!(
            choose(&two, Some("old"))
                .unwrap_err()
                .contains("Developer Mode")
        );
        assert!(choose(&[], None).unwrap_err().contains("paired"));
    }

    #[test]
    fn the_phone_that_answers_is_taken() {
        let away = json!({
            "connectionProperties": {"tunnelState": "unavailable"},
            "hardwareProperties": {"reality": "physical", "deviceType": "iPhone", "udid": "AWAY", "marketingName": "iPhone 17"},
            "deviceProperties": {"name": "away", "developerModeStatus": "enabled"},
        });
        // Paired a moment ago: nothing has connected to it yet.
        let new = json!({
            "connectionProperties": {"tunnelState": "disconnected"},
            "hardwareProperties": {"deviceType": "iPhone", "udid": "NEW"},
            "deviceProperties": {"name": "new"},
        });
        let both = phones(&json!({"result": {"devices": [away, new]}}));
        let taken = choose(&both, None).unwrap();
        assert_eq!(
            (taken.udid.as_str(), taken.model.as_str()),
            ("NEW", "iPhone")
        );
        assert_eq!(choose(&both, Some("away")).unwrap().udid, "AWAY");
    }

    #[test]
    fn the_profile_for_just_this_app_comes_first() {
        let own = profile(APP, "2027-01-01T00:00:00Z");
        let later = profile(APP, "2027-08-01T00:00:00Z");
        let wildcard = profile("*", "2028-01-01T00:00:00Z");
        let chosen = pick(&[wildcard.clone(), later.clone(), own]).unwrap();
        assert_eq!(chosen.profile, later.path);
        assert_eq!(
            pick(std::slice::from_ref(&wildcard)).unwrap().profile,
            wildcard.path
        );
    }

    #[test]
    fn a_missing_profile_says_what_is_missing() {
        let other = profile("cc.example.application", "2027-01-01T00:00:00Z");
        assert!(
            pick(&[other])
                .unwrap_err()
                .contains("no provisioning profile")
        );
        let over = profile(APP, "2026-11-18T00:00:00Z");
        assert!(pick(&[over]).unwrap_err().contains("is over"));
        let mut elsewhere = profile(APP, "2027-01-01T00:00:00Z");
        elsewhere.phones = vec!["ANOTHER".into()];
        assert!(pick(&[elsewhere]).unwrap_err().contains("this phone"));
        let mut unsigned = profile(APP, "2027-01-01T00:00:00Z");
        unsigned.certificates = vec!["CD".into()];
        assert!(pick(&[unsigned]).unwrap_err().contains("keychain"));
    }

    #[test]
    fn certificates_are_read_out_of_the_listing() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let listing = format!(
            "  1) {sha} \"Apple Development: Someone (TEAM)\"\n     1 valid identities found"
        );
        assert_eq!(identities(&listing), [sha.to_uppercase()]);
    }

    #[test]
    fn the_signature_names_the_app_and_its_keychain() {
        let text = entitlements("TEAM", APP);
        assert_eq!(
            text.matches("<string>TEAM.cc.example.app</string>").count(),
            2
        );
    }
}
