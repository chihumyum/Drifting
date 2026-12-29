//! Design-system token guardrails for `next/crates/`.
//!
//! Enforces zero-tolerance invariants across all UI product code (outside
//! `dr-ui` and `examples/`):
//! - no `.opacity()` chained on `glass_box(...)`
//! - no Tailwind text-size shorthands (`.text_xs()`..`.text_3xl()`)
//! - no Tailwind spacing shorthands (`.gap_2()`, `.px_2()`, `.mt_0()`, etc.)
//! - no hardcoded accent/warning colors
//! - no non-grammar radii (`.rounded(px(5|6|8|10|11|12|999))`)
//! - no raw pixel `.text_size(px(N))` or hardcoded numeric `.type_px(N, ...)`
//! - no `.border_1()` or `.border_[tblr]_1()` (use `surface::HAIRLINE` or `glass_box`)
//! - no unisolated `.overflow_*_scroll()` (use `dr_ui::components::{scroll_y, scroll_x, scroll_both, scroll_inside}`, `.shares_wheel(...)` or `.on_scroll(...)`)

use regex::Regex;

use super::{Outcome, is_test_path};
use crate::repo::Repo;

fn crate_name(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("next/crates/")?;
    rest.split('/').next()
}

/// Slice off a trailing inline `#[cfg(test)] mod ... {` section while keeping
/// product code that follows top-of-file external `#[cfg(test)] #[path = ...] mod ...;`
/// declarations.
fn product_prefix(src: &str) -> &str {
    let mut pos = 0;
    while let Some(rel) = src[pos..].find("#[cfg(test)]") {
        let idx = pos + rel;
        let mut rest = src[idx + "#[cfg(test)]".len()..].trim_start();
        while rest.starts_with("#[") {
            let Some(end) = rest.find(']') else { break };
            rest = rest[end + 1..].trim_start();
        }
        if let Some(after_mod) = rest
            .strip_prefix("mod ")
            .or_else(|| rest.strip_prefix("pub mod "))
        {
            let semi = after_mod.find(';').unwrap_or(usize::MAX);
            let brace = after_mod.find('{').unwrap_or(usize::MAX);
            if brace < semi {
                return &src[..idx];
            }
        }
        pos = idx + "#[cfg(test)]".len();
    }
    src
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

/// Return 1-based line numbers where `.overflow_scroll()` / `.overflow_y_scroll()`
/// / `.overflow_x_scroll()` appears without an `.on_scroll(` handler or a
/// `.shares_wheel(` in the surrounding `[idx - 2, idx + 12]` line window.
fn unisolated_scroll_lines(src: &str, scroll_re: &Regex) -> Vec<usize> {
    let lines: Vec<&str> = src.lines().map(strip_line_comment).collect();
    let mut hits = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if !scroll_re.is_match(line) {
            continue;
        }
        let lo = idx.saturating_sub(2);
        let hi = (idx + 12).min(lines.len().saturating_sub(1));
        let isolated = lines[lo..=hi]
            .iter()
            .any(|l| l.contains(".on_scroll(") || l.contains(".shares_wheel("));
        if !isolated {
            hits.push(idx + 1);
        }
    }
    hits
}

pub fn run(repo: &Repo) -> Result<Outcome, String> {
    let mut o = Outcome::default();
    let files = repo.files(&["next/crates"])?;

    let tailwind_text =
        Regex::new(r"\.text_(?:xs|sm|base|lg|xl|2xl|3xl)\(\)").expect("tailwind text regex");
    let tailwind_spacing =
        Regex::new(r"\.(?:gap|p|px|py|pt|pb|pl|pr|m|mx|my|mt|mb|ml|mr)_[0-9]+(?:_[0-9]+)?\(\)")
            .expect("tailwind spacing regex");
    let hardcoded_color =
        Regex::new(r"Rgb::hex\(0x3b82f6\)|hsla\(36\.").expect("hardcoded color regex");
    let bad_radius =
        Regex::new(r"\.rounded\(px\((?:5|6|8|10|11|12|999)(?:\.0?)?\)\)").expect("radius regex");
    let raw_text_size = Regex::new(r"\.text_size\(px\(\d").expect("raw text_size regex");
    let hardcoded_type_px = Regex::new(r"\.type_px\(\s*[0-9]").expect("hardcoded type_px regex");
    let border_1 = Regex::new(r"\.border(?:_[tblr])?_1\(\)").expect("border_1 regex");
    let overflow_scroll =
        Regex::new(r"\.overflow_(?:y_|x_)?scroll\(\)").expect("overflow_scroll regex");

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

        if krate != "gpui-prose" {
            for line in unisolated_scroll_lines(code, &overflow_scroll) {
                o.fail(format!(
                    "{}:{line}: unisolated scroll container; use `dr_ui::components::{{scroll_y, scroll_x, scroll_both}}` or add `.on_scroll(|_, _, cx| cx.stop_propagation())`",
                    f.path
                ));
            }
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
            if let Some(m) = tailwind_spacing.find(line) {
                o.fail(format!(
                    "{}:{line_no}: Tailwind spacing helper `{}` bypasses explicit pixel tokens; use `px(dr_ui::tokens::space::*)` or explicit `px(...)`",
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
                o.fail(format!(
                    "{}:{line_no}: non-grammar radius `{}`; use `dr_ui::tokens::radius::{{XS, SM, MD, MENU_ROW, SHEET}}` or `rounded_full()`",
                    f.path,
                    m.as_str()
                ));
            }
            if let Some(m) = raw_text_size.find(line) {
                o.fail(format!(
                    "{}:{line_no}: raw pixel text size `{}`; use `theme.scale.*` or `type_px(...)`",
                    f.path,
                    m.as_str()
                ));
            }
            if krate != "gpui-prose"
                && let Some(m) = hardcoded_type_px.find(line)
            {
                o.fail(format!(
                    "{}:{line_no}: hardcoded `{}` bypasses `TypeScale`; use `theme.scale.{{micro, caption, secondary, body, emphasis, heading, title}}`",
                    f.path,
                    m.as_str()
                ));
            }
            if let Some(m) = border_1.find(line) {
                o.fail(format!(
                    "{}:{line_no}: `{}` bypasses `surface::HAIRLINE` (0.5px); use `.border*(px(surface::HAIRLINE))` or `glass_box`",
                    f.path,
                    m.as_str()
                ));
            }
        }
    }

    o.summary = format!("{checked} product Rust files in next/crates/");
    Ok(o)
}

#[cfg(test)]
mod tests {
    use regex::Regex;

    use super::{glass_box_opacity_lines, product_prefix, unisolated_scroll_lines};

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

    #[test]
    fn product_prefix_keeps_code_after_external_test_mod_and_strips_inline_test_mod() {
        let src = r#"
#[cfg(test)]
#[path = "foo_tests.rs"]
mod tests;

pub fn ui() { let _ = div().border_b_1(); }

#[cfg(test)]
mod inline_tests {
    fn helper() { let _ = div().border_1(); }
}
"#;
        let prefix = product_prefix(src);
        assert!(prefix.contains("border_b_1"));
        assert!(!prefix.contains("inline_tests"));
    }

    #[test]
    fn flags_unisolated_overflow_scroll_and_allows_stop_propagation() {
        let re = Regex::new(r"\.overflow_(?:y_|x_)?scroll\(\)").unwrap();
        let bad = r#"
let x = div()
    .id("list")
    .overflow_y_scroll()
    .child(div());
"#;
        assert_eq!(unisolated_scroll_lines(bad, &re), vec![4]);

        let ok = r#"
let x = div()
    .id("list")
    .overflow_y_scroll()
    .on_scroll(|_, _, cx| cx.stop_propagation())
    .child(div());
"#;
        assert!(unisolated_scroll_lines(ok, &re).is_empty());
    }
}
