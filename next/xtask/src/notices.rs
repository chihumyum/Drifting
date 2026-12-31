//! `cargo xtask notices <file> [<app>]`: the licences of everything
//! third-party an app is built from (the desktop's, unless another is named),
//! with the texts their authors ship. The bundle scripts put it in the app
//! beside the fonts' licence: MIT, BSD and Apache-2.0 all ask that their text
//! goes where the program goes.
//!
//! It is made from `Cargo.lock` at each build, never committed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::gates::metadata::Metadata;
use crate::repo::Repo;

/// The app whose dependencies count when none is named.
pub const APP: &str = "drifting";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Crate {
    name: String,
    version: String,
    license: String,
    /// Its source, or its authors when it names none.
    from: String,
    texts: Vec<String>,
}

fn is_notice(file_name: &str) -> bool {
    let name = file_name.to_ascii_lowercase();
    [
        "license",
        "licence",
        "copying",
        "notice",
        "unlicense",
        "copyright",
    ]
    .iter()
    .any(|start| name.starts_with(start))
        && !name.ends_with(".rs")
}

/// The licence files at the root of a crate's source, `\n` line ends.
fn texts(dir: &Path) -> Vec<String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| is_notice(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .map(|b| {
            String::from_utf8_lossy(&b)
                .replace("\r\n", "\n")
                .trim()
                .to_owned()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// What `app` links on any system, following normal dependencies.
fn crates(meta: &Metadata, raw: &Value, app: &str) -> Result<Vec<Crate>, String> {
    let app = meta
        .members()
        .find(|p| p.name == app)
        .ok_or(format!("no package {app}"))?;
    let mut seen = BTreeSet::from([app.id.clone()]);
    let mut open = vec![app.id.clone()];
    while let Some(id) = open.pop() {
        for edge in meta.edges.get(&id).into_iter().flatten() {
            if edge.normal && seen.insert(edge.to.clone()) {
                open.push(edge.to.clone());
            }
        }
    }
    let mut out = Vec::new();
    for p in raw["packages"].as_array().into_iter().flatten() {
        let id = p["id"].as_str().unwrap_or_default();
        if !seen.contains(id) || meta.packages.get(id).is_none_or(|p| p.member) {
            continue;
        }
        let text = |key: &str| p[key].as_str().unwrap_or_default().to_owned();
        let authors: Vec<&str> = p["authors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let from = match text("repository") {
            url if url.is_empty() => authors.join(", "),
            url => url,
        };
        let manifest = PathBuf::from(text("manifest_path"));
        out.push(Crate {
            name: text("name"),
            version: text("version"),
            license: text("license"),
            from,
            texts: manifest.parent().map(texts).unwrap_or_default(),
        });
    }
    out.sort();
    Ok(out)
}

/// `standard`: the texts of the licences for crates that ship none.
fn document(crates: &[Crate], standard: &[(&str, String)]) -> String {
    let mut out = String::from(
        "Third-party software in Drifting\n\n\
         Drifting is licensed under AGPL-3.0-or-later. It is built from the packages\n\
         below, each under its own licence; the licence texts follow the list.\n\n",
    );
    for c in crates {
        let _ = writeln!(out, "{} {} ({}) {}", c.name, c.version, c.license, c.from);
    }
    let mut by_text: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut bare = Vec::new();
    for c in crates {
        let name = format!("{} {}", c.name, c.version);
        if c.texts.is_empty() {
            bare.push(name.clone());
        }
        for text in &c.texts {
            by_text.entry(text).or_default().push(name.clone());
        }
    }
    let rule = "=".repeat(78);
    let mut section = |names: &str, text: &str| {
        let _ = write!(out, "\n{rule}\n{names}\n{rule}\n\n{text}\n");
    };
    let mut groups: Vec<_> = by_text.into_iter().collect();
    groups.sort_by(|a, b| a.1.cmp(&b.1));
    for (text, names) in groups {
        section(&names.join(", "), text);
    }
    if !bare.is_empty() {
        let names = format!(
            "These packages ship no licence file; the licences they name are below:\n{}",
            bare.join(", ")
        );
        section(&names, "");
        for (name, text) in standard {
            section(name, text);
        }
    }
    out
}

pub fn run(repo: &Repo, out: &Path, app: &str) -> Result<String, String> {
    let raw = Metadata::raw(repo, &[])?;
    let meta = Metadata::parse(&raw, &repo.next.to_string_lossy());
    let crates = crates(&meta, &raw, app)?;
    let read = |p: &str| {
        std::fs::read_to_string(repo.root.join(p))
            .map(|t| t.trim().to_owned())
            .map_err(|e| format!("{p}: {e}"))
    };
    let standard = [
        ("MIT", read("LICENSES/MIT.txt")?),
        ("Apache-2.0", read("packages/prose-metrics/LICENSE")?),
    ];
    let text = document(&crates, &standard);
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, &text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(format!(
        "{} packages, {} KiB: {}",
        crates.len(),
        text.len() / 1024,
        out.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_there_once_with_everyone_who_ships_it() {
        let package = |name: &str, texts: &[&str]| Crate {
            name: name.into(),
            version: "1.0.0".into(),
            license: "MIT".into(),
            from: format!("https://example.com/{name}"),
            texts: texts.iter().map(|t| (*t).to_owned()).collect(),
        };
        let text = document(
            &[
                package("a", &["Copyright A"]),
                package("b", &["Copyright A", "Notice B"]),
                package("c", &[]),
            ],
            &[("MIT", "Permission is hereby granted".into())],
        );
        assert_eq!(text.matches("Copyright A").count(), 1);
        assert!(text.contains("\na 1.0.0, b 1.0.0\n"));
        assert!(text.contains("Notice B"));
        assert!(text.contains("ship no licence file; the licences they name are below:\nc 1.0.0"));
        assert!(text.contains("Permission is hereby granted"));
    }

    /// X-upd-4: what the app is mostly made of is in it, with its licence.
    #[test]
    fn the_apps_own_list_has_gpui_and_loro_and_nothing_of_ours() {
        let repo = Repo::locate();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("licenses.txt");
        run(&repo, &out, "drifting-android").unwrap();
        let phone = std::fs::read_to_string(&out).unwrap();
        assert!(phone.contains("\nandroid-activity "));
        run(&repo, &out, APP).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(!text.contains("\nandroid-activity "));
        for line in ["\ngpui 0.3.0 (Apache-2.0) ", "\nloro 1.18.0 (MIT) "] {
            assert!(text.contains(line), "{line:?}");
        }
        assert!(text.contains("Apache License"));
        assert!(text.contains("Permission is hereby granted"));
        assert!(!text.contains("\ndr-shell "));
        assert!(!text.contains(env!("CARGO_MANIFEST_DIR")));
    }
}
