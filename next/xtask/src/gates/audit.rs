//! Vulnerability audit (rule 5): `cargo audit` over `next/Cargo.lock`
//! against the RustSec database. A vulnerability fails; unmaintained,
//! unsound and yanked notices are listed. An advisory database that cannot
//! be fetched fails too. Needs cargo-audit (CI installs it):
//! `cargo install cargo-audit --version 0.22.2 --locked`.
//!
//! One that cannot reach a reader of ours may be let through ([`LET_THROUGH`]):
//! that advisory in that package alone, and only while no platform the app is
//! shipped for builds the package.

use std::process::Command;

use serde_json::Value;

use super::Outcome;
use crate::repo::Repo;

/// An advisory let through, on the author's word.
struct LetThrough {
    advisory: &'static str,
    package: &'static str,
    why: &'static str,
}

const LET_THROUGH: &[LetThrough] = &[LetThrough {
    advisory: "RUSTSEC-2026-0724",
    package: "zbus",
    why: "D-Bus, for GPUI on Linux alone (the author, 2026-12-27); \
          remove once notify-rust and ashpd take zbus 6.9",
}];

/// What the app is shipped for.
const SHIPPED: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "aarch64-apple-ios",
    "aarch64-linux-android",
];

fn let_through(vulnerability: &Value) -> Option<&'static LetThrough> {
    let id = vulnerability["advisory"]["id"].as_str()?;
    let package = vulnerability["package"]["name"].as_str()?;
    LET_THROUGH
        .iter()
        .find(|l| l.advisory == id && l.package == package)
}

/// The shipped platforms that build one of `packages`, as `package on target`.
fn shipped_with(repo: &Repo, cargo: &str, packages: &[&str]) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for target in SHIPPED {
        let out = Command::new(cargo)
            .current_dir(&repo.next)
            .args(["tree", "--workspace", "--locked", "--prefix", "none"])
            .args(["--edges", "normal,build", "--target", target])
            .output()
            .map_err(|e| format!("cargo tree: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("cargo tree for {target}: {}", stderr.trim()));
        }
        let tree = String::from_utf8_lossy(&out.stdout);
        found.extend(
            packages
                .iter()
                .filter(|package| builds(&tree, package))
                .map(|package| format!("{package} on {target}")),
        );
    }
    Ok(found)
}

/// Whether `cargo tree --prefix none` lists `package`.
fn builds(tree: &str, package: &str) -> bool {
    tree.lines()
        .any(|line| line.split(' ').next() == Some(package))
}

pub fn run(repo: &Repo) -> Result<Outcome, String> {
    let mut o = Outcome::default();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(&cargo)
        .current_dir(&repo.next)
        .args(["audit", "--file", "Cargo.lock", "--json"])
        .output()
        .map_err(|e| format!("cargo audit: {e}"))?;
    let report: Value = match serde_json::from_slice(&out.stdout) {
        Ok(v) => v,
        Err(_) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.contains("no such command") {
                return Err(
                    "cargo-audit is not installed: cargo install cargo-audit --version 0.22.2 --locked (or skip with --skip audit)"
                        .into(),
                );
            }
            return Err(format!("cargo audit did not run: {}", stderr.trim()));
        }
    };
    summarize(&report, &mut o);
    let list = report["vulnerabilities"]["list"].as_array();
    let mut packages: Vec<_> = list
        .into_iter()
        .flatten()
        .filter_map(|v| Some(let_through(v)?.package))
        .collect();
    packages.dedup();
    if !packages.is_empty() {
        for built in shipped_with(repo, &cargo, &packages)? {
            o.fail(format!("{built}: let through as never shipped, but it is"));
        }
    }
    Ok(o)
}

pub fn summarize(report: &Value, o: &mut Outcome) {
    let vulns = report["vulnerabilities"]["list"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut passed = 0;
    for v in &vulns {
        if let Some(l) = let_through(v) {
            passed += 1;
            o.note(format!(
                "let through {} {} {}: {}",
                l.advisory,
                l.package,
                v["package"]["version"].as_str().unwrap_or("?"),
                l.why
            ));
            continue;
        }
        let patched = v["versions"]["patched"]
            .as_array()
            .map(|p| {
                p.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "no patched version".into());
        o.fail(format!(
            "{} {} {}: {} (fixed in {patched})",
            v["advisory"]["id"].as_str().unwrap_or("?"),
            v["package"]["name"].as_str().unwrap_or("?"),
            v["package"]["version"].as_str().unwrap_or("?"),
            v["advisory"]["title"].as_str().unwrap_or("?"),
        ));
    }
    let mut notices = 0;
    if let Some(w) = report["warnings"].as_object() {
        for (kind, list) in w {
            for n in list.as_array().into_iter().flatten() {
                notices += 1;
                o.note(format!(
                    "{kind} {} {} {}",
                    n["advisory"]["id"].as_str().unwrap_or(""),
                    n["package"]["name"].as_str().unwrap_or("?"),
                    n["package"]["version"].as_str().unwrap_or("?"),
                ));
            }
        }
    }
    let deps = report["lockfile"]["dependency-count"].as_u64().unwrap_or(0);
    o.summary = format!(
        "{deps} locked crates, {} vulnerabilities, {passed} let through, {notices} notices",
        vulns.len() - passed
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vulnerabilities_fail_and_warnings_are_notes() {
        let report = serde_json::json!({
            "lockfile": { "dependency-count": 3 },
            "vulnerabilities": { "list": [{
                "advisory": { "id": "RUSTSEC-0000-0001", "title": "bad" },
                "package": { "name": "x", "version": "1.0.0" },
                "versions": { "patched": [">=1.0.1"] }
            }]},
            "warnings": { "unmaintained": [{ "advisory": { "id": "RUSTSEC-0000-0002" }, "package": { "name": "y", "version": "0.1.0" } }] }
        });
        let mut o = Outcome::default();
        summarize(&report, &mut o);
        assert_eq!(o.failures.len(), 1);
        assert!(o.failures[0].contains("fixed in >=1.0.1"));
        assert_eq!(o.notes.len(), 1);
    }

    #[test]
    fn one_advisory_in_one_package_is_let_through() {
        let found = |id: &str, package: &str| {
            let report = serde_json::json!({ "vulnerabilities": { "list": [{
                "advisory": { "id": id, "title": "bad" },
                "package": { "name": package, "version": "1.0.0" },
                "versions": { "patched": [] }
            }]}});
            let mut o = Outcome::default();
            summarize(&report, &mut o);
            (o.failures.len(), o.notes.len())
        };
        for l in LET_THROUGH {
            assert_eq!(found(l.advisory, l.package), (0, 1));
            assert_eq!(found(l.advisory, "another"), (1, 0));
            assert_eq!(found("RUSTSEC-0000-0001", l.package), (1, 0));
        }
        let tree = "app v0.1.0 (/x)\nzbus v5.19.0\nserde v1.0.0 (*)";
        assert!(builds(tree, "zbus") && builds(tree, "serde"));
        assert!(!builds(tree, "zbus_names") && !builds(tree, "zb"));
    }
}
