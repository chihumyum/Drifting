//! A Skill on disk (`skills.md` §2, §7): read from a folder or a `.zip`,
//! written to a `.zip`.
//!
//! - `SKILL.md` is at the root, or inside the one folder the root holds (a
//!   `.zip` often wraps one). Its frontmatter gives `name` and `description`
//!   (plain, quoted or block scalars); a missing name is the folder's (or the
//!   `.zip`'s) name, a missing description refuses the Skill.
//! - Files with a kept extension that are UTF-8 and at most 512 KiB come in
//!   with their paths; every other file is listed by path only. What the
//!   system leaves behind (`.DS_Store`, `__MACOSX/`, `._*`, `.git/`) is
//!   skipped without a word. Links are not followed.
//! - Writing makes `<name>/SKILL.md` with the frontmatter written anew from
//!   the Skill's name and description, and the attached files at their paths.
//!
//! Nothing here touches a library: the commands store what this reads.

use std::borrow::Cow;
use std::io::{Cursor, Read, Seek, Write as _};
use std::path::Path;

use dr_model::skill::{
    MAX_SKILL_FILE_BYTES, MAX_SKILL_MD_BYTES, MAX_SKILL_PATHS, MAX_SKILL_TEXT_BYTES, SkillError,
    SkillFile, SkillValue, has_kept_extension, is_skill_path, validate_skill_value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why a folder or a `.zip` is not a Skill (§7 「导不进来的几种情况」).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillRefusalReason {
    /// No `SKILL.md` at the root or in the one folder it holds.
    NoSkillMd,
    /// The frontmatter has no description.
    NoDescription,
    /// `SKILL.md` is not UTF-8 text.
    NotUtf8,
    /// `SKILL.md` past 256 KiB, the text past 2 MiB, or too many files.
    TooLarge,
    /// A folder that cannot be read or a damaged `.zip`.
    Unreadable,
}

/// A folder or `.zip` that is not a Skill, and the name it is shown by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillRefusal {
    pub reason: SkillRefusalReason,
    /// The folder's or the file's name, as the author picked it.
    pub source: String,
}

impl std::fmt::Display for SkillRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = &self.source;
        match self.reason {
            SkillRefusalReason::NoSkillMd => write!(f, "{s} has no SKILL.md"),
            SkillRefusalReason::NoDescription => {
                write!(f, "the SKILL.md of {s} has no description")
            }
            SkillRefusalReason::NotUtf8 => write!(f, "the SKILL.md of {s} is not UTF-8 text"),
            SkillRefusalReason::TooLarge => write!(f, "{s} is too large"),
            SkillRefusalReason::Unreadable => write!(f, "{s} cannot be opened"),
        }
    }
}

impl std::error::Error for SkillRefusal {}

/// One file found in the source, by its path from the source's root.
struct Found {
    path: String,
    size: u64,
    /// A link or a special file: listed, never read.
    regular: bool,
}

/// Where the files come from.
enum Source {
    Folder(std::path::PathBuf),
    Zip(zip::ZipArchive<std::fs::File>),
}

impl Source {
    /// At most `limit + 1` bytes of the file at `path` (from the root).
    fn read(&mut self, path: &str, limit: usize) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let take = limit as u64 + 1;
        match self {
            Source::Folder(root) => {
                let file = std::fs::File::open(root.join(path)).ok()?;
                file.take(take).read_to_end(&mut bytes).ok()?;
            }
            Source::Zip(zip) => {
                let entry = zip.by_name(path).ok()?;
                entry.take(take).read_to_end(&mut bytes).ok()?;
            }
        }
        Some(bytes)
    }
}

/// What the system or a tool leaves in a folder: skipped, never listed.
fn is_left_behind(part: &str) -> bool {
    matches!(
        part,
        ".DS_Store" | "__MACOSX" | ".git" | "Thumbs.db" | "desktop.ini"
    ) || part.starts_with("._")
}

fn refused(reason: SkillRefusalReason, source: &str) -> SkillRefusal {
    SkillRefusal {
        reason,
        source: source.to_owned(),
    }
}

/// Read the Skill in the folder or `.zip` at `path` (a `SKILL.md` picked
/// on its own stands for its folder).
pub fn read_skill_source(path: &Path) -> Result<SkillValue, SkillRefusal> {
    let display = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string())
    };
    let meta = std::fs::metadata(path)
        .map_err(|_| refused(SkillRefusalReason::Unreadable, &display(path)))?;
    let picked_skill_md = meta.is_file()
        && path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("SKILL.md"));
    let path = match path.parent() {
        Some(parent) if picked_skill_md => parent,
        _ => path,
    };
    let source = display(path);
    let unreadable = || refused(SkillRefusalReason::Unreadable, &source);
    let too_large = || refused(SkillRefusalReason::TooLarge, &source);
    let (mut from, found, stem) = if meta.is_dir() || picked_skill_md {
        let mut found = Vec::new();
        walk(path, "", &mut found).map_err(|_| unreadable())?;
        (Source::Folder(path.to_owned()), found, source.clone())
    } else {
        let file = std::fs::File::open(path).map_err(|_| unreadable())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|_| unreadable())?;
        let found = zip_entries(&mut zip);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.clone());
        (Source::Zip(zip), found, stem)
    };
    // `SKILL.md` and at most MAX_SKILL_PATHS others.
    if found.len() > MAX_SKILL_PATHS + 1 {
        return Err(too_large());
    }
    let (root, name_fallback) =
        skill_root(&found, &stem).ok_or_else(|| refused(SkillRefusalReason::NoSkillMd, &source))?;
    let skill_md = found
        .iter()
        .find(|f| f.path.strip_prefix(&root).is_some_and(is_skill_md))
        .expect("skill_root found it");
    if !skill_md.regular {
        return Err(unreadable());
    }
    if skill_md.size > MAX_SKILL_MD_BYTES as u64 {
        return Err(too_large());
    }
    let raw = from
        .read(&skill_md.path, MAX_SKILL_MD_BYTES)
        .ok_or_else(unreadable)?;
    if raw.len() > MAX_SKILL_MD_BYTES {
        return Err(too_large());
    }
    let text = String::from_utf8(raw).map_err(|_| refused(SkillRefusalReason::NotUtf8, &source))?;
    let (front, body) = split_frontmatter(text.trim_start_matches('\u{feff}'));
    let name = one_line(front.name.as_deref().unwrap_or(""));
    let description = front.description.unwrap_or_default().trim().to_owned();
    if description.is_empty() {
        return Err(refused(SkillRefusalReason::NoDescription, &source));
    }
    let mut files = Vec::new();
    let mut left_out = Vec::new();
    let mut text_bytes = body.len();
    for f in &found {
        let Some(rel) = f.path.strip_prefix(&root) else {
            continue;
        };
        if is_skill_md(rel) {
            continue;
        }
        let text = (f.regular && has_kept_extension(rel) && f.size <= MAX_SKILL_FILE_BYTES as u64)
            .then(|| from.read(&f.path, MAX_SKILL_FILE_BYTES))
            .flatten()
            .filter(|b| b.len() <= MAX_SKILL_FILE_BYTES)
            .and_then(|b| String::from_utf8(b).ok());
        match text {
            Some(text) => {
                text_bytes += text.len();
                if text_bytes > MAX_SKILL_TEXT_BYTES {
                    return Err(too_large());
                }
                files.push(SkillFile {
                    path: rel.to_owned(),
                    text,
                });
            }
            None => left_out.push(rel.to_owned()),
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    left_out.sort();
    let value = SkillValue {
        name: if name.is_empty() {
            one_line(&name_fallback)
        } else {
            name
        },
        description,
        body: body.to_owned(),
        files,
        left_out,
    };
    match validate_skill_value(&value) {
        Ok(()) => Ok(value),
        Err(SkillError::TooLarge) => Err(too_large()),
        Err(SkillError::NoDescription) => Err(refused(SkillRefusalReason::NoDescription, &source)),
        Err(_) => Err(unreadable()),
    }
}

fn is_skill_md(rel: &str) -> bool {
    rel.eq_ignore_ascii_case("SKILL.md")
}

/// The folder (`""` or `"<one folder>/"`) that holds `SKILL.md`, and the
/// name a Skill without one in its frontmatter takes.
fn skill_root(found: &[Found], stem: &str) -> Option<(String, String)> {
    if found.iter().any(|f| is_skill_md(&f.path)) {
        return Some((String::new(), stem.to_owned()));
    }
    let mut tops = found.iter().map(|f| f.path.split_once('/').map(|(t, _)| t));
    let first = tops.next()??;
    if !tops.all(|t| t == Some(first)) {
        return None;
    }
    let root = format!("{first}/");
    found
        .iter()
        .any(|f| f.path.strip_prefix(&root).is_some_and(is_skill_md))
        .then(|| (root, first.to_owned()))
}

/// Every file under `dir`, by path from the source's root, stopping once
/// there are more than a Skill may name.
fn walk(dir: &Path, prefix: &str, found: &mut Vec<Found>) -> std::io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_left_behind(&name) {
            continue;
        }
        let path = format!("{prefix}{name}");
        if !is_skill_path(&path) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&entry.path(), &format!("{path}/"), found)?;
        } else {
            found.push(Found {
                path,
                size: entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX),
                regular: kind.is_file(),
            });
        }
        if found.len() > MAX_SKILL_PATHS + 1 {
            return Ok(());
        }
    }
    Ok(())
}

/// Every file of a `.zip`, by its path, stopping once there are more than a
/// Skill may name.
fn zip_entries<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Vec<Found> {
    let mut found = Vec::new();
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name() else {
            continue;
        };
        if name.split('/').any(is_left_behind) || !is_skill_path(&name) {
            continue;
        }
        found.push(Found {
            path: name.into_owned(),
            size: entry.size(),
            regular: entry.is_file() && !entry.encrypted(),
        });
        if found.len() > MAX_SKILL_PATHS + 1 {
            break;
        }
    }
    found
}

/// `name` and `description` of a frontmatter.
#[derive(Default)]
struct Front {
    name: Option<String>,
    description: Option<String>,
}

/// The frontmatter's fields and the body after it. Without a frontmatter
/// the whole text is the body.
fn split_frontmatter(text: &str) -> (Front, &str) {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (Front::default(), text);
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare == "---" || bare == "..." {
            let yaml = &rest[..at];
            return (read_front(yaml), &rest[at + line.len()..]);
        }
        at += line.len();
    }
    (Front::default(), text)
}

/// `name` and `description`, each read on its own: as YAML when its value
/// is a scalar (plain, quoted, `>` or `|`), as the rest of its line when
/// that fails (hand-written frontmatter is often not YAML: `description: Use
/// when: …`). The frontmatter as a whole never goes to the YAML loader, so
/// no anchor, alias or nesting in it can cost anything.
fn read_front(yaml: &str) -> Front {
    Front {
        name: field(yaml, "name"),
        description: field(yaml, "description"),
    }
}

/// The value of the top-level `key` (the first one), if there is one.
fn field(yaml: &str, key: &str) -> Option<String> {
    let mut lines = yaml.lines();
    let rest = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
    let mut snippet = format!("{key}:{rest}\n");
    let mut node = None;
    let mut seen = |text: &str| {
        let text = text.trim_start();
        if node.is_none() && !text.is_empty() && !text.starts_with('#') {
            node = text.chars().next();
        }
    };
    seen(rest);
    for line in lines.take_while(|l| l.is_empty() || l.starts_with([' ', '\t'])) {
        seen(line);
        snippet.push_str(line);
        snippet.push('\n');
    }
    let scalar = node.is_some_and(|c| !"[]{}*&!%@`#,?:-".contains(c))
        && (rest.is_empty() || rest.starts_with([' ', '\t']));
    if scalar
        && let Ok(docs) = yaml_rust2::YamlLoader::load_from_str(&snippet)
        && let Some(doc) = docs.first()
    {
        use yaml_rust2::Yaml;
        match &doc[key] {
            Yaml::String(s) | Yaml::Real(s) => return Some(s.clone()),
            Yaml::Integer(i) => return Some(i.to_string()),
            Yaml::Boolean(b) => return Some(b.to_string()),
            _ => {}
        }
    }
    let line = unquote(rest.trim());
    (!line.is_empty()).then_some(line)
}

fn unquote(v: &str) -> String {
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return inner.to_owned();
        }
    }
    v.to_owned()
}

/// `s` on one line: control characters become spaces, the ends trimmed.
fn one_line(s: &str) -> String {
    let line: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` as a YAML double-quoted scalar: every character YAML does not print
/// is escaped, so any name or description reads back as it was.
fn yaml_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || c == '\u{feff}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `SKILL.md` of `value`: the frontmatter written from its name and
/// description, then its body.
pub fn skill_md(value: &SkillValue) -> String {
    format!(
        "---\nname: {}\ndescription: {}\n---\n{}",
        yaml_quoted(&value.name),
        yaml_quoted(&value.description),
        value.body
    )
}

/// The folder a Skill is written in, and the stem of its `.zip`: its name
/// with what file systems refuse replaced.
pub fn folder_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = safe.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let stem: String = trimmed.chars().take(64).collect();
    if stem.is_empty() {
        "Skill".to_owned()
    } else {
        stem
    }
}

/// `<name>.zip`, for the save panel.
pub fn skill_zip_filename(name: &str) -> String {
    format!("{}.zip", folder_name(name))
}

/// The bytes of the `.zip` [`read_skill_source`] reads back as `value`:
/// `<name>/SKILL.md` and the attached files under `<name>/`. The files left
/// out are not in it.
pub fn skill_zip(value: &SkillValue) -> Result<Vec<u8>, SkillError> {
    validate_skill_value(value)?;
    let folder = folder_name(&value.name);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let md = skill_md(value);
    let entries = std::iter::once((Cow::Borrowed("SKILL.md"), md.as_str())).chain(
        value
            .files
            .iter()
            .map(|f| (Cow::Borrowed(f.path.as_str()), f.text.as_str())),
    );
    let fail = |e: &dyn std::fmt::Display| SkillError::Malformed(e.to_string());
    for (path, text) in entries {
        zip.start_file(format!("{folder}/{path}"), options)
            .map_err(|e| fail(&e))?;
        zip.write_all(text.as_bytes()).map_err(|e| fail(&e))?;
    }
    Ok(zip.finish().map_err(|e| fail(&e))?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_reads_plain_quoted_and_block_scalars() {
        let (f, body) =
            split_frontmatter("---\nname: 去 AI 味\ndescription: \"改稿: 去套话\"\n---\n正文\n");
        assert_eq!(f.name.as_deref(), Some("去 AI 味"));
        assert_eq!(f.description.as_deref(), Some("改稿: 去套话"));
        assert_eq!(body, "正文\n");
        let (f, _) = split_frontmatter(
            "---\nname: 'fight'\ndescription: >\n  Use for fights\n  and chases.\n---\n",
        );
        assert_eq!(f.name.as_deref(), Some("fight"));
        assert_eq!(
            f.description.as_deref(),
            Some("Use for fights and chases.\n")
        );
        let (f, _) = split_frontmatter("---\nname: x\ndescription: |\n  one\n  two\n---\n");
        assert_eq!(f.description.as_deref(), Some("one\ntwo\n"));
        // Not YAML (a second `: ` in a plain scalar): read line by line.
        let (f, _) = split_frontmatter("---\nname: x\ndescription: Use when: writing\n---\n");
        assert_eq!(f.description.as_deref(), Some("Use when: writing"));
        // Aliases, anchors and nesting are never expanded: a value that is
        // not a scalar is the rest of its line.
        let mut bomb = String::from("---\nname: x\na: &a [\"lol\",\"lol\"]\n");
        for n in 1..40 {
            bomb.push_str(&format!(
                "a{n}: &a{n} [*a{p},*a{p}]\n",
                p = if n == 1 {
                    String::new()
                } else {
                    (n - 1).to_string()
                }
            ));
        }
        bomb.push_str(&format!("description: {}\n---\n", "[".repeat(200_000)));
        let (f, _) = split_frontmatter(&bomb);
        assert_eq!(f.name.as_deref(), Some("x"));
        assert_eq!(f.description.as_deref(), Some("[".repeat(200_000).as_str()));
        let (f, _) = split_frontmatter("---\nname: *a\ndescription: &d long\n---\n");
        assert_eq!(f.name.as_deref(), Some("*a"));
        assert_eq!(f.description.as_deref(), Some("&d long"));
        // No frontmatter, or one never closed: all body.
        assert!(split_frontmatter("# 标题\n").0.description.is_none());
        assert_eq!(split_frontmatter("---\nname: x\n").1, "---\nname: x\n");
    }

    #[test]
    fn written_frontmatter_reads_back_whatever_the_name_holds() {
        for (name, description) in [
            ("a: b # c", "line one\nline \"two\"\t\\ end"),
            ("- [x] {y}", "\u{7f}\u{85}\u{feff}"),
            ("'单引号'", ">折叠"),
        ] {
            let value = SkillValue {
                name: name.into(),
                description: description.into(),
                body: "正文".into(),
                files: Vec::new(),
                left_out: Vec::new(),
            };
            let md = skill_md(&value);
            let (f, body) = split_frontmatter(&md);
            assert_eq!(f.name.as_deref(), Some(name));
            assert_eq!(f.description.as_deref(), Some(description));
            assert_eq!(body, "正文");
        }
    }

    #[test]
    fn folder_names_are_safe_for_every_file_system() {
        assert_eq!(folder_name("a/b:c"), "a-b-c");
        assert_eq!(folder_name(" .. "), "Skill");
        assert_eq!(skill_zip_filename("去 AI 味"), "去 AI 味.zip");
    }
}
