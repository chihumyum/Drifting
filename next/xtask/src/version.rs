//! `cargo xtask version [<new>]`: the app's version, in every place that
//! carries it. The desktop app's manifest is the one the scripts read; the
//! phone apps ship as the same version, and `dr_platform::VERSION` is what
//! the app calls itself to a server or another program.

use std::path::Path;

/// The packages that carry the app's version, the desktop app first.
/// `script/check-release` has the same list.
pub const PACKAGES: &[(&str, &str)] = &[
    ("drifting", "app/drifting"),
    ("drifting-android", "app/drifting-android"),
    ("drifting-ios", "app/drifting-ios"),
    ("dr-account", "crates/dr-account"),
    ("dr-platform", "crates/dr-platform"),
    ("dr-sync", "crates/dr-sync"),
];

/// The first `version = "…"` at the start of a line, and where its value is.
fn version_in(text: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let start = if text.starts_with("version = \"") {
        0
    } else {
        text.find("\nversion = \"")? + 1
    } + "version = \"".len();
    let end = start + text[start..].find('"')?;
    Some((start..end, &text[start..end]))
}

/// The package's entry in `Cargo.lock`, and its version there.
fn locked<'a>(lock: &'a str, package: &str) -> Option<(std::ops::Range<usize>, &'a str)> {
    let name = format!("\nname = \"{package}\"\nversion = \"");
    let start = lock.find(&name)? + name.len();
    let end = start + lock[start..].find('"')?;
    Some((start..end, &lock[start..end]))
}

/// Where the version is, by file: what each place says.
fn places(next: &Path) -> Result<Vec<(String, String)>, String> {
    let read = |p: &str| std::fs::read_to_string(next.join(p)).map_err(|e| format!("{p}: {e}"));
    let lock = read("Cargo.lock")?;
    let mut out = Vec::new();
    for (package, dir) in PACKAGES {
        let manifest = format!("{dir}/Cargo.toml");
        let text = read(&manifest)?;
        let (_, version) = version_in(&text).ok_or(format!("{manifest}: no version"))?;
        out.push((manifest, version.to_owned()));
        let (_, version) = locked(&lock, package).ok_or(format!("Cargo.lock: no {package}"))?;
        out.push((format!("Cargo.lock ({package})"), version.to_owned()));
    }
    Ok(out)
}

/// A SemVer version as our releases write it.
fn is_version(v: &str) -> bool {
    let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers.iter().all(|n| {
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && (*n == "0" || !n.starts_with('0'))
        })
        && pre.is_none_or(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        })
}

pub fn run(next: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [] => {
            for (place, version) in places(next)? {
                println!("{version:16} {place}");
            }
            Ok(())
        }
        [new] if is_version(new) => {
            let mut lock = std::fs::read_to_string(next.join("Cargo.lock"))
                .map_err(|e| format!("Cargo.lock: {e}"))?;
            for (package, dir) in PACKAGES {
                let path = next.join(dir).join("Cargo.toml");
                let mut text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let (at, _) = version_in(&text).ok_or(format!("{dir}: no version"))?;
                text.replace_range(at, new);
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                let (at, _) = locked(&lock, package).ok_or(format!("Cargo.lock: no {package}"))?;
                lock.replace_range(at, new);
            }
            std::fs::write(next.join("Cargo.lock"), lock)
                .map_err(|e| format!("Cargo.lock: {e}"))?;
            println!("{new} in {} manifests and Cargo.lock", PACKAGES.len());
            Ok(())
        }
        [new] => Err(format!("{new} is not a version like 0.2.0")),
        _ => Err("one version: cargo xtask version 0.2.0".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_carries_the_version_agrees() {
        let places = places(&crate::repo::Repo::locate().next).unwrap();
        let version = &places[0].1;
        for (place, found) in &places {
            assert_eq!(found, version, "{place}: cargo xtask version {version}");
        }
    }

    #[test]
    fn a_new_version_is_written_everywhere_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut lock =
            "version = 4\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\n".to_owned();
        for (package, path) in PACKAGES {
            let path = dir.path().join(path);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(
                path.join("Cargo.toml"),
                format!("[package]\nname = \"{package}\"\nversion = \"0.2.0\"\n\n[dependencies]\nx = {{ version = \"0.2.0\" }}\n"),
            )
            .unwrap();
            lock += &format!("\n[[package]]\nname = \"{package}\"\nversion = \"0.2.0\"\n");
        }
        std::fs::write(dir.path().join("Cargo.lock"), &lock).unwrap();
        run(dir.path(), &["0.2.1".into()]).unwrap();
        assert!(
            places(dir.path())
                .unwrap()
                .iter()
                .all(|(_, v)| v == "0.2.1")
        );
        let after = std::fs::read_to_string(dir.path().join("Cargo.lock")).unwrap();
        assert!(after.contains("name = \"serde\"\nversion = \"1.0.0\""));
        let manifest = std::fs::read_to_string(dir.path().join("app/drifting/Cargo.toml")).unwrap();
        assert!(manifest.contains("x = { version = \"0.2.0\" }"));
        assert!(run(dir.path(), &["v0.2.1".into()]).is_err());
        assert!(run(dir.path(), &["0.2".into()]).is_err());
        assert!(run(dir.path(), &["0.2.2-rc.1".into()]).is_ok());
    }
}
