//! Design-system token guardrails for `next/crates/`.
//!
//! Enforces zero-tolerance invariants across all UI product code (no
//! `.opacity()` chained on `glass_box`, no Tailwind text-size shorthands, no
//! hardcoded accent/warning colors) and locks down cleaned crates against
//! regressions in non-grammar radii, raw `.text_size(px(N))`, and `.border_1()`.

use std::collections::BTreeSet;

use regex::Regex;

use super::{Outcome, is_test_path};
use crate::repo::Repo;

/// Legacy crates that still carry non-grammar `.rounded(px(5|6|8|10|11|12|999))`.
/// Clean crates and new crates cannot introduce them; removing the last hit in
/// a legacy crate prints a note to drop it from this list.
const LEGACY_BAD_RADIUS_CRATES: &[&str] = &[
    "dr-editor",
    "dr-shell",
    "dr-view-account",
    "dr-view-home",
    "dr-view-module-bench",
    "dr-view-page",
    "dr-view-shelf",
];

const LEGACY_RAW_TEXT_SIZE_CRATES: &[&str] =
    &["dr-editor", "dr-view-element-overview", "dr-view-peek"];

const LEGACY_BORDER_1_CRATES: &[&str] = &[
    "dr-editor",
    "dr-shell",
    "dr-view-account",
    "dr-view-element-overview",
    "dr-view-elements",
    "dr-view-material",
    "dr-view-page",
    "dr-view-peek",
    "dr-view-relations",
    "dr-view-review",
    "dr-view-shelf-art",
    "dr-view-timeline",
];

fn crate_name(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("next/crates/")?;
    rest.split('/').next()
}

fn product_prefix(src: &str) -> &str {
    src.find("#[cfg(test)]").map_or(src, |idx| &src[..idx])
}

fn strip_line_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Return 1-based line numbers where `.opacity(` is chained directly onto a
/// `glass_box(...)` call (or inside its `.when(...)` / `.when_some(...)`
/// modifier). Inner `.child(...)` / `.children(...)` calls are skipped so
/// dimming child ink or icons inside a glass box is allowed.
fn glass_box_opacity_lines(src: &str) -> Vec<usize> {
    let cleaned: String = src
        .lines()
        .map(strip_line_comment)
        .collect::<Vec<_>>()
        .join("\n");
    let bytes = cleaned.as_bytes();
    let mut hits = Vec::new();
    let mut pos = 0;
    while let Some(rel) = cleaned[pos..].find("glass_box(") {
        let start = pos + rel;
        let mut i = start + "glass_box(".len();
        let mut depth: i32 = 1;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'"' => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        if bytes[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        loop {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if bytes.get(i) != Some(&b'.') {
                break;
            }
            let dot = i;
            i += 1;
            let ident_start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let method = &cleaned[ident_start..i];
            if bytes.get(i) != Some(&b'(') {
                break;
            }
            let arg_start = i + 1;
            i += 1;
            let mut arg_depth: i32 = 1;
            while i < bytes.len() && arg_depth > 0 {
                match bytes[i] {
                    b'(' => arg_depth += 1,
                    b')' => arg_depth -= 1,
                    b'"' => {
                        i += 1;
                        while i < bytes.len() && bytes[i] != b'"' {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let arg_slice = &cleaned[arg_start..i.saturating_sub(1)];
            if method == "opacity"
                || (matches!(method, "when" | "when_some" | "when_none" | "map")
                    && arg_slice.contains(".opacity("))
            {
                let line = cleaned[..dot].matches('\n').count() + 1;
                hits.push(line);
            }
        }
        pos = start + "glass_box(".len();
    }
    hits
}

pub fn run(repo: &Repo) -> Result<Outcome, String> {
    let mut o = Outcome::default();
    let files = repo.files(&["next/crates"])?;

    let tailwind_text =
        Regex::new(r"\.text_(?:xs|sm|base|lg|xl|2xl|3xl)\(\)").expect("tailwind text regex");
    let hardcoded_color =
        Regex::new(r"Rgb::hex\(0x3b82f6\)|hsla\(36\.").expect("hardcoded color regex");
    let bad_radius =
        Regex::new(r"\.rounded\(px\((?:5|6|8|10|11|12|999)(?:\.0?)?\)\)").expect("radius regex");
    let raw_text_size = Regex::new(r"\.text_size\(px\(\d").expect("raw text_size regex");
    let border_1 = Regex::new(r"\.border_1\(\)").expect("border_1 regex");

    let mut seen_bad_radius = BTreeSet::new();
    let mut seen_raw_text = BTreeSet::new();
    let mut seen_border_1 = BTreeSet::new();
    let mut checked = 0usize;

    for f in &files {
        if !f.path.ends_with(".rs") || is_test_path(&f.path) {
            continue;
        }
        let Some(krate) = crate_name(&f.path) else {
            continue;
        };
        if krate == "dr-ui" || f.path.split('/').any(|s| s == "examples") {
            continue;
        }
        let Some(text) = repo.text(&f.path) else {
            continue;
        };
        let code = product_prefix(&text);
        checked += 1;

        for line in glass_box_opacity_lines(code) {
            o.fail(format!(
                "{}:{line}: do not chain `.opacity()` onto `glass_box()` (f5-ui.md: dims the center mask and leaks texture); dim inner content or use `Mode {{ disabled: true, .. }}` instead",
                f.path
            ));
        }

        for (idx, raw_line) in code.lines().enumerate() {
            let line_no = idx + 1;
            let line = strip_line_comment(raw_line);

            if let Some(m) = tailwind_text.find(line) {
                o.fail(format!(
                    "{}:{line_no}: Tailwind text helper `{}` bypasses `TypeScale`; use `.type_px(theme.scale.*, ...)`",
                    f.path,
                    m.as_str()
                ));
            }
            if let Some(m) = hardcoded_color.find(line) {
                o.fail(format!(
                    "{}:{line_no}: hardcoded color `{}` bypasses `Palette`; use `theme.palette.accent` or `theme.palette.warning`",
                    f.path,
                    m.as_str()
                ));
            }
            if let Some(m) = bad_radius.find(line) {
                seen_bad_radius.insert(krate.to_string());
                if !LEGACY_BAD_RADIUS_CRATES.contains(&krate) {
                    o.fail(format!(
                        "{}:{line_no}: non-grammar radius `{}`; use `dr_ui::tokens::radius::{{XS, SM, MD, MENU_ITEM, SHEET}}` or `rounded_full()`",
                        f.path,
                        m.as_str()
                    ));
                }
            }
            if let Some(m) = raw_text_size.find(line) {
                seen_raw_text.insert(krate.to_string());
                if !LEGACY_RAW_TEXT_SIZE_CRATES.contains(&krate) {
                    o.fail(format!(
                        "{}:{line_no}: raw pixel text size `{}`; use `theme.scale.*` or `type_px(...)`",
                        f.path,
                        m.as_str()
                    ));
                }
            }
            if border_1.is_match(line) {
                seen_border_1.insert(krate.to_string());
                if !LEGACY_BORDER_1_CRATES.contains(&krate) {
                    o.fail(format!(
                        "{}:{line_no}: `.border_1()` bypasses `surface::HAIRLINE` (0.5px); use `.border(px(surface::HAIRLINE))` or `glass_box`",
                        f.path
                    ));
                }
            }
        }
    }

    for &krate in LEGACY_BAD_RADIUS_CRATES {
        if !seen_bad_radius.contains(krate) {
            o.note(format!(
                "{krate} has no remaining non-grammar radii; remove it from LEGACY_BAD_RADIUS_CRATES"
            ));
        }
    }
    for &krate in LEGACY_RAW_TEXT_SIZE_CRATES {
        if !seen_raw_text.contains(krate) {
            o.note(format!(
                "{krate} has no remaining raw `.text_size(px(...))`; remove it from LEGACY_RAW_TEXT_SIZE_CRATES"
            ));
        }
    }
    for &krate in LEGACY_BORDER_1_CRATES {
        if !seen_border_1.contains(krate) {
            o.note(format!(
                "{krate} has no remaining `.border_1()`; remove it from LEGACY_BORDER_1_CRATES"
            ));
        }
    }

    o.summary = format!("{checked} product Rust files in next/crates/");
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::glass_box_opacity_lines;

    #[test]
    fn flags_direct_and_conditional_opacity_on_glass_box_but_allows_children() {
        let bad_direct = r#"
let x = glass_box("a", Kind::Rest, Mode::default(), false, spec, window, cx)
    .px(px(8.0))
    .opacity(0.5)
    .child(div());
"#;
        assert_eq!(glass_box_opacity_lines(bad_direct), vec![4]);

        let bad_when = r#"
let x = glass_box("a", Kind::Rest, Mode::default(), false, spec, window, cx)
    .when(disabled, |el| el.opacity(0.45));
"#;
        assert_eq!(glass_box_opacity_lines(bad_when), vec![3]);

        let ok_child = r#"
let x = glass_box("a", Kind::Rest, Mode::default(), false, spec, window, cx)
    .px(px(8.0))
    .child(div().opacity(0.5).child("dimmed ink"));
"#;
        assert!(glass_box_opacity_lines(ok_child).is_empty());
    }
}
