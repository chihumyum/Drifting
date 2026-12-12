//! Imported Skills (`docs/rust-rewrite/skills.md`): a folder with a
//! `SKILL.md` (a name, a description and a Markdown body) and the text files
//! beside it. Only text comes in: the paths of every other file are kept so
//! the author can see what was left out (§2, §7).
//!
//! The same [`SkillValue`] is stored in a `skill:<id>` library document and
//! read back from it, imported from a folder or a `.zip` and exported to a
//! `.zip`; every one of them goes through [`validate_skill_value`].

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Largest `SKILL.md` (§7 「太大了」).
pub const MAX_SKILL_MD_BYTES: usize = 256 * 1024;

/// Largest attached file: a larger one is left out (§7 「带进来哪些文件」).
pub const MAX_SKILL_FILE_BYTES: usize = 512 * 1024;

/// Most text one Skill brings in, its body and attached files together (§7).
pub const MAX_SKILL_TEXT_BYTES: usize = 2 * 1024 * 1024;

/// Most files one Skill names, attached and left out together. A folder past
/// it is refused as too large rather than listed without end.
pub const MAX_SKILL_PATHS: usize = 1_000;

/// The extensions of the files a Skill brings in, when they are UTF-8 text
/// (§7 「带进来哪些文件」). Matched without regard to case.
pub const KEPT_EXTENSIONS: [&str; 8] =
    ["md", "markdown", "txt", "csv", "tsv", "json", "yaml", "yml"];

/// One text file that came with a Skill, by its path relative to the folder
/// that holds `SKILL.md` (`/`-separated).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SkillFile {
    pub path: String,
    pub text: String,
}

/// One Skill (§2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SkillValue {
    /// One line; Skills are told apart by it (§7 「名字不重复」).
    pub name: String,
    /// When to use it: the one line the Agent sees of every Skill.
    pub description: String,
    /// `SKILL.md` without its frontmatter.
    pub body: String,
    /// The text files that came with it, sorted by path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SkillFile>,
    /// The paths of the files that did not come in (no content), sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
}

impl SkillValue {
    /// Bytes of text it brings in: the body and every attached file.
    pub fn text_bytes(&self) -> usize {
        self.body.len() + self.files.iter().map(|f| f.text.len()).sum::<usize>()
    }

    /// The attached file at `path`.
    pub fn file(&self, path: &str) -> Option<&SkillFile> {
        self.files.iter().find(|f| f.path == path)
    }
}

/// Why a Skill value was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillError {
    /// The name is blank or more than one line.
    NoName,
    /// The description is blank.
    NoDescription,
    /// Past one of the size limits above.
    TooLarge,
    /// A path that is not relative, `/`-separated and inside the folder, or
    /// one named twice.
    BadPath(String),
    /// Stored JSON that is not a Skill.
    Malformed(String),
}

impl fmt::Display for SkillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoName => f.write_str("a Skill needs a one-line name"),
            Self::NoDescription => f.write_str("a Skill needs a description"),
            Self::TooLarge => f.write_str("the Skill is too large"),
            Self::BadPath(p) => write!(f, "{p:?} is not a path inside the Skill's folder"),
            Self::Malformed(e) => write!(f, "not a stored Skill: {e}"),
        }
    }
}

impl std::error::Error for SkillError {}

/// Whether `name` is a Skill's name: not blank, one line, no surrounding
/// spaces.
pub fn is_skill_name(name: &str) -> bool {
    !name.is_empty() && name.trim() == name && !name.chars().any(char::is_control)
}

/// Whether `path` names a file inside a Skill's folder: relative,
/// `/`-separated, no empty, `.` or `..` part, no backslash or control
/// character.
pub fn is_skill_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && !path
            .split('/')
            .next()
            .is_some_and(|first| first.ends_with(':'))
}

/// Whether a file at `path` is one a Skill brings in when it is UTF-8 text
/// of at most [`MAX_SKILL_FILE_BYTES`] (§7).
pub fn has_kept_extension(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && KEPT_EXTENSIONS.iter().any(|k| k.eq_ignore_ascii_case(ext))
    })
}

/// Every rule a stored, imported or exported Skill keeps.
pub fn validate_skill_value(value: &SkillValue) -> Result<(), SkillError> {
    if !is_skill_name(&value.name) {
        return Err(SkillError::NoName);
    }
    if value.description.trim().is_empty() {
        return Err(SkillError::NoDescription);
    }
    if value.body.len() > MAX_SKILL_MD_BYTES
        || value.text_bytes() > MAX_SKILL_TEXT_BYTES
        || value.files.len() + value.left_out.len() > MAX_SKILL_PATHS
        || value
            .files
            .iter()
            .any(|f| f.text.len() > MAX_SKILL_FILE_BYTES)
    {
        return Err(SkillError::TooLarge);
    }
    let mut seen = BTreeSet::new();
    for path in value
        .files
        .iter()
        .map(|f| f.path.as_str())
        .chain(value.left_out.iter().map(String::as_str))
    {
        if !is_skill_path(path) || path == "SKILL.md" || !seen.insert(path) {
            return Err(SkillError::BadPath(path.to_owned()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill() -> SkillValue {
        SkillValue {
            name: "去 AI 味".into(),
            description: "改稿时去掉套话。".into(),
            body: "# 去 AI 味\n\n少用排比。\n".into(),
            files: vec![SkillFile {
                path: "references/words.md".into(),
                text: "套话清单".into(),
            }],
            left_out: vec!["scripts/check.py".into()],
        }
    }

    #[test]
    fn a_skill_needs_a_one_line_name_and_a_description() {
        assert_eq!(validate_skill_value(&skill()), Ok(()));
        for name in ["", "  ", " 去 AI 味", "两\n行"] {
            let mut s = skill();
            s.name = name.into();
            assert_eq!(
                validate_skill_value(&s),
                Err(SkillError::NoName),
                "{name:?}"
            );
        }
        let mut s = skill();
        s.description = " \n".into();
        assert_eq!(validate_skill_value(&s), Err(SkillError::NoDescription));
    }

    #[test]
    fn paths_stay_inside_the_folder_and_are_named_once() {
        for bad in [
            "/etc/passwd",
            "../up.md",
            "a/../b.md",
            "a//b.md",
            "./a.md",
            "a\\b.md",
            "C:/x.md",
            "SKILL.md",
        ] {
            let mut s = skill();
            s.left_out.push(bad.into());
            assert_eq!(
                validate_skill_value(&s),
                Err(SkillError::BadPath(bad.into())),
                "{bad}"
            );
        }
        let mut s = skill();
        s.left_out.push("references/words.md".into());
        assert!(matches!(
            validate_skill_value(&s),
            Err(SkillError::BadPath(_))
        ));
    }

    #[test]
    fn sizes_past_the_limits_are_too_large() {
        let mut s = skill();
        s.body = "字".repeat(MAX_SKILL_MD_BYTES / 3 + 1);
        assert_eq!(validate_skill_value(&s), Err(SkillError::TooLarge));
        let mut s = skill();
        s.files[0].text = "a".repeat(MAX_SKILL_FILE_BYTES + 1);
        assert_eq!(validate_skill_value(&s), Err(SkillError::TooLarge));
        let mut s = skill();
        s.files = (0..5)
            .map(|i| SkillFile {
                path: format!("f{i}.md"),
                text: "a".repeat(MAX_SKILL_FILE_BYTES),
            })
            .collect();
        assert_eq!(validate_skill_value(&s), Err(SkillError::TooLarge));
        let mut s = skill();
        s.left_out = (0..MAX_SKILL_PATHS).map(|i| format!("x{i}.png")).collect();
        assert_eq!(validate_skill_value(&s), Err(SkillError::TooLarge));
    }

    #[test]
    fn kept_extensions_ignore_case_and_need_a_stem() {
        for kept in ["a.md", "dir/B.MARKDOWN", "t.txt", "d.json", "c.YML"] {
            assert!(has_kept_extension(kept), "{kept}");
        }
        for not in ["run.py", "pic.png", ".md", "README", "dir.md/file"] {
            assert!(!has_kept_extension(not), "{not}");
        }
    }
}
