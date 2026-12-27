//! The fonts and the role each one plays (typography.md).
//!
//! GPUI on macOS cannot fall back to a font it loaded from memory, and it
//! picks weights among static faces only. So every family here is a set of
//! static faces that carry both their Latin and their Chinese glyphs, and
//! no text in the interface relies on fallback (Zed's Chinese fallback
//! breaks italics and every weight but 400).
//!
//! | Role | Family | Built from | Faces |
//! | --- | --- | --- | --- |
//! | Interface, entities | Drifting Sans | Inter 14pt + Noto Sans SC | 400 500 600 |
//! | Structure, prose | Drifting Serif | Newsreader 16pt + Noto Serif SC | 400 700, and both slanted |
//! | Index | Sarasa Mono SC | unchanged | 400 |
//!
//! Drifting Sans' Latin was Source Sans 3 until 2026-12-06, when the author
//! chose a face like the system's own interface font (SF Pro, which no app
//! may ship) that draws the same on macOS and Windows: Inter. Its line box
//! is still the one Source Sans 3 gave, so no line moved
//! ([`tests::the_sans_line_box_stayed_put`]).
//!
//! Only the serif has an italic: the words an author, or an answer, made so.
//! Neither Chinese face has one of its own and GPUI on macOS, iOS and Android
//! slants nothing itself, so it is the upright face leaning over, built like
//! the others. The interface itself asks for no italic anywhere.
//!
//! Text that names no role is drawn in Drifting Sans because every root GPUI
//! draws under names it ([`crate::style::DrStyled::ui_root`]); GPUI's own
//! default is the system's interface font.
//!
//! The fonts are a build product and never in git: `script/build-fonts.py`
//! downloads the pinned sources in `assets/fonts/provenance.json`, checks
//! them and writes the faces to `next/.cache/fonts`. At start [`register`]
//! finds them (see [`locate`]), maps them into memory and hands them to GPUI;
//! a release bundle carries them in its resources. Without them nothing is
//! drawn in a fallback face: [`register`] fails and says what to run.
//!
//! All three are under the SIL Open Font License 1.1 (`assets/fonts/OFL-1.1.txt`),
//! not the client's AGPL.

use std::{
    borrow::Cow,
    fmt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use gpui::{App, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, SharedString, font};

pub const SANS: &str = "Drifting Sans";
pub const SERIF: &str = "Drifting Serif";
pub const MONO: &str = "Sarasa Mono SC";

/// Every face dr-ui loads, by file name.
pub const FACES: [&str; 8] = [
    "DriftingSans-Regular.ttf",
    "DriftingSans-Medium.ttf",
    "DriftingSans-SemiBold.ttf",
    "DriftingSerif-Regular.ttf",
    "DriftingSerif-Bold.ttf",
    "DriftingSerif-Italic.ttf",
    "DriftingSerif-BoldItalic.ttf",
    "SarasaMonoSC-Regular.ttf",
];

/// Points dr-ui at a folder of fonts, before anything else is tried.
pub const DIR_ENV: &str = "DRIFTING_FONTS_DIR";

/// What to run when the fonts are missing.
pub const BUILD_COMMAND: &str = "python3 crates/dr-ui/script/build-fonts.py";

/// The fonts were not found or could not be read.
#[derive(Debug)]
pub struct FontsMissing {
    /// Every folder that was tried, in order.
    pub looked_in: Vec<PathBuf>,
    /// What went wrong in the folder that had some of them, if any.
    pub problem: Option<String>,
}

impl fmt::Display for FontsMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "dr-ui: the interface fonts are missing, so nothing would be drawn in the right face."
        )?;
        if let Some(problem) = &self.problem {
            writeln!(f, "  {problem}")?;
        }
        writeln!(
            f,
            "  Build them once (needs fontTools 4.60.1: python3 -m pip install fonttools==4.60.1):"
        )?;
        writeln!(f, "    cd next && {BUILD_COMMAND}")?;
        writeln!(
            f,
            "  or point {DIR_ENV} at a folder that holds them. Looked in:"
        )?;
        for dir in &self.looked_in {
            writeln!(f, "    {}", dir.display())?;
        }
        Ok(())
    }
}

impl std::error::Error for FontsMissing {}

/// The folders fonts are looked for in, in order: `DRIFTING_FONTS_DIR`; a
/// macOS bundle's `Contents/Resources/fonts`; `fonts` next to the
/// executable (an installed Windows app); then, for anything built in a
/// workspace's `target/` (the app, examples, tests), the workspace's
/// `.cache/fonts`.
pub fn candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os(DIR_ENV).filter(|d| !d.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("../Resources/fonts"));
        dirs.push(exe_dir.join("fonts"));
        // Built in a workspace: next/target/<profile>/… → next/.cache/fonts.
        if let Some(workspace) = exe_dir
            .ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "target"))
            .and_then(Path::parent)
        {
            dirs.push(workspace.join(".cache/fonts"));
        }
    }
    dirs
}

/// The first folder that holds every face.
pub fn locate() -> Result<PathBuf, FontsMissing> {
    let looked_in = candidates();
    for dir in &looked_in {
        if FACES.iter().all(|face| dir.join(face).is_file()) {
            return Ok(dir.clone());
        }
    }
    let problem = looked_in.iter().find_map(|dir| {
        let missing: Vec<&str> = FACES
            .iter()
            .copied()
            .filter(|face| !dir.join(face).is_file())
            .collect();
        (missing.len() < FACES.len()).then(|| {
            format!(
                "{} holds only some of them; missing: {}",
                dir.display(),
                missing.join(", ")
            )
        })
    });
    Err(FontsMissing { looked_in, problem })
}

/// Maps one face into memory for the life of the process. GPUI reads it in
/// place: pages come in as glyphs are drawn, so starting costs nothing
/// like reading 102 MB.
fn map(path: &Path) -> Result<&'static [u8], String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // SAFETY: the fonts are build products in a cache or a bundle; nothing
    // writes them while the app runs. A face that changed underneath would
    // only draw wrong glyphs.
    let mapped =
        unsafe { memmap2::Mmap::map(&file) }.map_err(|e| format!("{}: {e}", path.display()))?;
    if mapped.len() < 4 || mapped[..4] != [0, 1, 0, 0] {
        return Err(format!("{} is not a TrueType font", path.display()));
    }
    let mapped: &'static memmap2::Mmap = Box::leak(Box::new(mapped));
    Ok(&mapped[..])
}

/// The family iOS's last resort is registered as: the first of the faces
/// GPUI tries for a family it cannot load (`.ZedMono`, which it looks up
/// under this name).
#[cfg(any(target_os = "ios", test))]
const LAST_RESORT: &str = "Lilex";

/// Drifting Sans under [`LAST_RESORT`]'s name, for iOS alone. For a family it
/// cannot load GPUI tries a list of system faces and panics when none loads,
/// and on iOS none does: Core Text there gives a trait that is 0 as a
/// CFBoolean (a regular face's weight, an upright one's slant), which
/// `gpui_platform_apple` 0.3.0 takes for a broken font (iOS 26.5; on macOS
/// the same traits are CFNumbers). With this in the list, a family that is
/// not there (an author's font from another device, a piece of text with no
/// family set) is drawn in the interface's face instead of ending the app.
#[cfg(target_os = "ios")]
fn last_resort(dir: &Path) -> Result<&'static [u8], String> {
    let path = dir.join(FACES[0]);
    let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    // SAFETY: as in [`map`]. The mapping is this process's own copy: only
    // the pages the new names are written to take memory.
    let mut mapped = unsafe { memmap2::MmapOptions::new().map_copy(&file) }
        .map_err(|e| format!("{}: {e}", path.display()))?;
    rename(&mut mapped, LAST_RESORT)
        .ok_or_else(|| format!("{} has no name table to change", path.display()))?;
    let mapped: &'static memmap2::MmapMut = Box::leak(Box::new(mapped));
    Ok(&mapped[..])
}

/// Gives a TrueType face another name, in place: its family, full and
/// PostScript names (name IDs 1, 16, 4 and 6) become `name`, which must not
/// be longer than any of them.
#[cfg(any(target_os = "ios", test))]
fn rename(face: &mut [u8], name: &str) -> Option<()> {
    let u16_at = |face: &[u8], at: usize| -> Option<usize> {
        let bytes = face.get(at..at + 2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]) as usize)
    };
    let tables = u16_at(face, 4)?;
    let table = (0..tables).map(|i| 12 + i * 16).find_map(|record| {
        (face.get(record..record + 4)? == b"name").then(|| {
            let offset = face.get(record + 8..record + 12)?;
            Some(u32::from_be_bytes(offset.try_into().ok()?) as usize)
        })?
    })?;
    let (count, strings) = (u16_at(face, table + 2)?, table + u16_at(face, table + 4)?);
    let mut renamed = false;
    for record in (0..count).map(|i| table + 6 + i * 12) {
        if !matches!(u16_at(face, record + 6)?, 1 | 4 | 6 | 16) {
            continue;
        }
        // Macintosh records are one byte a letter, the others UTF-16.
        let text: Vec<u8> = match u16_at(face, record)? {
            1 => name.bytes().collect(),
            _ => name.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        };
        if text.len() > u16_at(face, record + 8)? {
            return None;
        }
        let at = strings + u16_at(face, record + 10)?;
        face.get_mut(at..at + text.len())?.copy_from_slice(&text);
        face[record + 8..record + 10].copy_from_slice(&(text.len() as u16).to_be_bytes());
        renamed = true;
    }
    renamed.then_some(())
}

/// Faces an app has in memory already, by file name ([`give`]).
static GIVEN: OnceLock<Vec<(&'static str, &'static [u8])>> = OnceLock::new();

/// The faces, where they are no files: an Android app maps them out of its
/// package. Before [`register`]; without all of [`FACES`] it says which is
/// missing and gives none.
pub fn give(faces: Vec<(&'static str, &'static [u8])>) -> Result<(), String> {
    let missing = FACES
        .iter()
        .find(|face| !faces.iter().any(|(name, _)| name == *face));
    match missing {
        Some(face) => Err(format!("no {face} among the faces")),
        None => GIVEN.set(faces).map_err(|_| "given twice".to_owned()),
    }
}

/// One of [`FACES`], for whoever draws with a face and not through GPUI; kept
/// for the life of the process.
pub fn bytes(face: &str) -> Option<&'static [u8]> {
    if let Some(given) = GIVEN.get() {
        return Some(given.iter().find(|(name, _)| *name == face)?.1);
    }
    let dir = locate().ok()?;
    map(&dir.join(face)).ok()
}

/// Finds the faces, maps them and hands them to GPUI's text system. Gives the
/// folder they are in; none when the app gave them.
pub fn register(cx: &App) -> Result<PathBuf, FontsMissing> {
    if let Some(given) = GIVEN.get() {
        let faces = given.iter().map(|(_, bytes)| Cow::Borrowed(*bytes));
        cx.text_system()
            .add_fonts(faces.collect())
            .map_err(|e| FontsMissing {
                looked_in: Vec::new(),
                problem: Some(format!("GPUI could not load them: {e:#}")),
            })?;
        return Ok(PathBuf::new());
    }
    let dir = locate()?;
    let mut faces = Vec::with_capacity(FACES.len());
    for face in FACES {
        let bytes = map(&dir.join(face)).map_err(|problem| FontsMissing {
            looked_in: vec![dir.clone()],
            problem: Some(problem),
        })?;
        faces.push(Cow::Borrowed(bytes));
    }
    #[cfg(target_os = "ios")]
    faces.push(Cow::Borrowed(last_resort(&dir).map_err(|problem| {
        FontsMissing {
            looked_in: vec![dir.clone()],
            problem: Some(problem),
        }
    })?));
    cx.text_system()
        .add_fonts(faces)
        .map_err(|e| FontsMissing {
            looked_in: vec![dir.clone()],
            problem: Some(format!("GPUI could not load them: {e:#}")),
        })?;
    Ok(dir)
}

/// What a piece of text is (typography.md, 「字体按信息角色分工」).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Controls, entity names, comments: Drifting Sans.
    Ui,
    /// Places and headings: panel/dialog titles, section headings, storylines,
    /// categories, hero stats. Drifting Serif (400 or 700).
    Structure,
    /// Counts, filters, states, metadata: Drifting Sans (pair with `.tabular_nums()`
    /// for numeric readouts).
    Index,
    /// Code blocks, keyboard shortcuts, hex literals, paths, and IDs: Sarasa Mono SC.
    Code,
    /// The manuscript's default face: Drifting Serif.
    Prose,
}

impl Role {
    pub const fn family(self) -> &'static str {
        match self {
            Role::Ui | Role::Index => SANS,
            Role::Structure | Role::Prose => SERIF,
            Role::Code => MONO,
        }
    }

    pub fn shared_family(self) -> SharedString {
        SharedString::new_static(self.family())
    }

    pub const fn platform_role(self) -> dr_platform::fonts::FontRole {
        match self {
            Role::Ui | Role::Index => dr_platform::fonts::FontRole::Ui,
            Role::Structure => dr_platform::fonts::FontRole::Structure,
            Role::Code => dr_platform::fonts::FontRole::Index,
            Role::Prose => dr_platform::fonts::FontRole::Prose,
        }
    }

    /// The fallback chain a font of this role names. On Windows it is the
    /// one `dr_platform::fonts` lists (M43): what the system picks there for
    /// a character the bundle lacks is not a face that sits with it. On
    /// macOS it is none, so Core Text keeps choosing as it always has and
    /// nothing drawn there changes.
    pub fn fallbacks(self) -> Option<FontFallbacks> {
        if !cfg!(windows) {
            return None;
        }
        fn build(role: Role) -> FontFallbacks {
            FontFallbacks::from_fonts(
                dr_platform::fonts::fallbacks_for(role.platform_role())
                    .iter()
                    .map(|family| (*family).to_owned())
                    .collect(),
            )
        }
        static UI: OnceLock<FontFallbacks> = OnceLock::new();
        static STRUCTURE: OnceLock<FontFallbacks> = OnceLock::new();
        static CODE: OnceLock<FontFallbacks> = OnceLock::new();
        static PROSE: OnceLock<FontFallbacks> = OnceLock::new();
        Some(match self {
            Role::Ui | Role::Index => UI.get_or_init(|| build(Role::Ui)).clone(),
            Role::Structure => STRUCTURE.get_or_init(|| build(Role::Structure)).clone(),
            Role::Code => CODE.get_or_init(|| build(Role::Code)).clone(),
            Role::Prose => PROSE.get_or_init(|| build(Role::Prose)).clone(),
        })
    }

    /// A GPUI font for this role at `weight`, with [`Self::fallbacks`].
    pub fn font(self, weight: FontWeight) -> Font {
        let mut f = font(self.family());
        f.weight = weight;
        f.style = FontStyle::Normal;
        f.features = FontFeatures::default();
        f.fallbacks = self.fallbacks();
        f
    }
}

/// The weights the bundle carries. Asking for another snaps to the nearest
/// of these the way CSS does (600 and up → the heaviest).
pub mod weight {
    use gpui::FontWeight;

    pub const REGULAR: FontWeight = FontWeight::NORMAL;
    pub const MEDIUM: FontWeight = FontWeight::MEDIUM;
    /// Drifting Sans' heaviest face: hover-card titles, emphasis.
    pub const SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;
    /// Drifting Serif's bold (prose emphasis and headings).
    pub const BOLD: FontWeight = FontWeight::BOLD;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CI builds the fonts first and sets `DR_UI_REQUIRE_FONTS=1`; elsewhere
    /// a checkout without them skips this check.
    #[test]
    fn the_built_faces_are_where_the_loader_looks() {
        match locate() {
            Ok(dir) => {
                for face in FACES {
                    let bytes = std::fs::read(dir.join(face)).expect("readable");
                    assert_eq!(&bytes[..4], &[0, 1, 0, 0], "{face} is not TrueType");
                    assert!(bytes.len() > 1_000_000, "{face} is suspiciously small");
                }
            }
            Err(missing) if std::env::var_os("DR_UI_REQUIRE_FONTS").is_some() => {
                panic!("{missing}")
            }
            Err(_) => eprintln!("fonts not built here; skipped (run {BUILD_COMMAND})"),
        }
    }

    /// A table of a TrueType face, by tag.
    fn table<'a>(face: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
        let u16_at = |at: usize| u16::from_be_bytes([face[at], face[at + 1]]) as usize;
        let u32_at = |at: usize| {
            u32::from_be_bytes([face[at], face[at + 1], face[at + 2], face[at + 3]]) as usize
        };
        (0..u16_at(4)).map(|i| 12 + i * 16).find_map(|record| {
            (face[record..record + 4] == tag[..]).then(|| {
                let (offset, length) = (u32_at(record + 8), u32_at(record + 12));
                &face[offset..offset + length]
            })
        })
    }

    /// A face's name records: (platform, name ID, text).
    fn names(face: &[u8]) -> Vec<(u16, u16, String)> {
        let table = table(face, b"name").unwrap();
        let u16_at = |at: usize| u16::from_be_bytes([table[at], table[at + 1]]);
        let strings = u16_at(4) as usize;
        (0..u16_at(2) as usize)
            .map(|i| 6 + i * 12)
            .map(|r| {
                let at = strings + u16_at(r + 10) as usize;
                let text = &table[at..at + u16_at(r + 8) as usize];
                let text = match u16_at(r) {
                    1 => text.iter().map(|b| *b as char).collect(),
                    _ => {
                        char::decode_utf16(text.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])))
                            .map(Result::unwrap)
                            .collect()
                    }
                };
                (u16_at(r), u16_at(r + 6), text)
            })
            .collect()
    }

    /// iOS's last resort answers to GPUI's fallback name and to nothing the
    /// app asks for: another face under Drifting Sans's own names would take
    /// its place.
    #[test]
    fn the_last_resort_is_the_interfaces_face_under_another_name() {
        assert_eq!(
            gpui::font_name_with_fallbacks(".ZedMono", ""),
            LAST_RESORT,
            "GPUI looks for its first fallback under another name now"
        );
        let Ok(dir) = locate() else {
            eprintln!("fonts not built here; skipped (run {BUILD_COMMAND})");
            return;
        };
        let original = std::fs::read(dir.join(FACES[0])).unwrap();
        let mut face = original.clone();
        rename(&mut face, LAST_RESORT).unwrap();
        let (before, after) = (names(&original), names(&face));
        assert_eq!(before.len(), after.len());
        for (was, is) in before.iter().zip(&after) {
            assert_eq!((was.0, was.1), (is.0, is.1));
            match is.1 {
                1 | 4 | 6 | 16 => assert_eq!(is.2, LAST_RESORT),
                _ => assert_eq!(is.2, was.2),
            }
        }
        assert!(before.iter().any(|n| n.1 == 1 && n.2 == SANS));
        // Everything outside the name table is the same face.
        assert_eq!(table(&original, b"cmap"), table(&face, b"cmap"));
        assert_eq!(table(&original, b"glyf"), table(&face, b"glyf"));
        assert_eq!(rename(&mut face, "a name longer than the one there"), None);
    }

    /// The two italics say so everywhere a platform looks (`OS/2`, `head`,
    /// `post`), and no other face does: a family's upright and italic faces
    /// are told apart by that alone. Leaning moves nothing on a line: every
    /// glyph is as wide as the upright one.
    #[test]
    fn the_serifs_italics_lean_and_are_as_wide() {
        let dir = match locate() {
            Ok(dir) => dir,
            Err(missing) if std::env::var_os("DR_UI_REQUIRE_FONTS").is_some() => {
                panic!("{missing}")
            }
            Err(_) => return eprintln!("fonts not built here; skipped (run {BUILD_COMMAND})"),
        };
        for face in FACES {
            let bytes = std::fs::read(dir.join(face)).expect("readable");
            let italic = face.contains("Italic");
            let os2 = table(&bytes, b"OS/2").expect("an OS/2 table");
            let fs_selection = u16::from_be_bytes([os2[62], os2[63]]);
            assert_eq!(fs_selection & 0x0001 != 0, italic, "{face}: OS/2");
            assert_eq!(fs_selection & 0x0200, 0, "{face}: OS/2 says oblique");
            let head = table(&bytes, b"head").expect("a head table");
            let mac_style = u16::from_be_bytes([head[44], head[45]]);
            assert_eq!(mac_style & 0x0002 != 0, italic, "{face}: head");
            let post = table(&bytes, b"post").expect("a post table");
            let slant = i16::from_be_bytes([post[4], post[5]]);
            assert_eq!(slant, if italic { -12 } else { 0 }, "{face}: post");
            if italic {
                let upright = face
                    .replace("BoldItalic", "Bold")
                    .replace("Italic", "Regular");
                let upright = std::fs::read(dir.join(upright)).expect("readable");
                let widths = |face: &[u8]| -> Vec<[u8; 2]> {
                    let hmtx = table(face, b"hmtx").expect("an hmtx table");
                    // Past these the table holds side bearings alone.
                    let hhea = table(face, b"hhea").expect("an hhea table");
                    let many = u16::from_be_bytes([hhea[34], hhea[35]]).into();
                    let wide = hmtx.as_chunks::<4>().0.iter().take(many);
                    wide.map(|m| [m[0], m[1]]).collect()
                };
                assert_eq!(widths(&bytes), widths(&upright), "{face}: widths");
                assert_eq!(table(&bytes, b"GSUB"), table(&upright, b"GSUB"), "{face}");
            }
        }
    }

    #[test]
    fn the_error_says_what_to_run() {
        let text = FontsMissing {
            looked_in: vec![PathBuf::from("nowhere/fonts")],
            problem: None,
        }
        .to_string();
        assert!(text.contains(BUILD_COMMAND));
        assert!(text.contains(DIR_ENV));
        assert!(text.contains("nowhere/fonts"));
    }

    /// Latin text draws the Latin face's own glyphs and Chinese text the
    /// Chinese face's. Merging the two left a swap that sends a glyph both
    /// faces have to the Chinese face's copy, and the build keeps it only
    /// for Chinese and Japanese runs (`build-fonts.py`,
    /// `latin_stays_latin`): an English run shaped under it drew Noto's
    /// Latin, its apostrophe a full em (「Darcy’ s」, 2026-12-06).
    #[test]
    fn latin_runs_keep_the_latin_glyphs() {
        use rustybuzz::{Direction, Face, UnicodeBuffer, script, shape};
        let dir = match locate() {
            Ok(dir) => dir,
            Err(missing) if std::env::var_os("DR_UI_REQUIRE_FONTS").is_some() => {
                panic!("{missing}")
            }
            Err(_) => return eprintln!("fonts not built here; skipped (run {BUILD_COMMAND})"),
        };
        let merged = FACES.iter().filter(|face| face.starts_with("Drifting"));
        for name in merged {
            let bytes = std::fs::read(dir.join(name)).expect("readable");
            let face = Face::from_slice(&bytes, 0).expect("a face");
            let em = face.units_per_em() as f32;
            let run = |text: &str, run_script| {
                let mut buffer = UnicodeBuffer::new();
                buffer.push_str(text);
                buffer.set_direction(Direction::LeftToRight);
                buffer.set_script(run_script);
                let shaped = shape(&face, &[], buffer);
                text.chars()
                    .zip(shaped.glyph_infos().iter().zip(shaped.glyph_positions()))
                    .map(|(c, (info, position))| {
                        let nominal = face.glyph_index(c).expect("in the cmap").0;
                        (c, nominal, info.glyph_id, position.x_advance as f32 / em)
                    })
                    .collect::<Vec<_>>()
            };
            for (c, nominal, drawn, advance) in run("Darcy’s 1811.", script::LATIN) {
                assert_eq!(
                    drawn,
                    u32::from(nominal),
                    "{name}: {c:?} swapped in a Latin run"
                );
                if c == '’' {
                    assert!(advance < 0.5, "{name}: the apostrophe is {advance} em");
                }
            }
            for (c, _, _, advance) in run("“你好”", script::HAN) {
                assert!(
                    advance > 0.9,
                    "{name}: {c:?} is {advance} em in a Chinese run"
                );
            }
        }
    }

    /// Drifting Sans draws its Latin in Inter (2026-12-06) on the line box
    /// Source Sans 3 and Noto Sans SC made: `hhea` 1160 / −400 / 0, which
    /// Core Text lays a line out on, and the typo metrics 1024 / −400 / 0,
    /// which DirectWrite does (USE_TYPO_METRICS). Merged as they came, Inter
    /// and Noto give 1160 / −288 and 969 / −241, and GPUI, which centres
    /// that box on the line height, would set every line of the interface
    /// about 0.056 em lower (`build-fonts.py`, `keep_line_box`).
    #[test]
    fn the_sans_line_box_stayed_put() {
        let dir = match locate() {
            Ok(dir) => dir,
            Err(missing) if std::env::var_os("DR_UI_REQUIRE_FONTS").is_some() => {
                panic!("{missing}")
            }
            Err(_) => return eprintln!("fonts not built here; skipped (run {BUILD_COMMAND})"),
        };
        let i16_at = |t: &[u8], at: usize| i16::from_be_bytes([t[at], t[at + 1]]);
        for face in FACES.iter().filter(|f| f.starts_with("DriftingSans")) {
            let bytes = std::fs::read(dir.join(face)).expect("readable");
            let name = table(&bytes, b"name").expect("a name table");
            assert!(
                name.windows(25).any(|w| w == b"The Inter Project Authors"),
                "{face}: its Latin is not Inter's"
            );
            let hhea = table(&bytes, b"hhea").expect("an hhea table");
            assert_eq!(
                [i16_at(hhea, 4), i16_at(hhea, 6), i16_at(hhea, 8)],
                [1160, -400, 0],
                "{face}: hhea ascender, descender, line gap"
            );
            let os2 = table(&bytes, b"OS/2").expect("an OS/2 table");
            assert_eq!(
                [i16_at(os2, 68), i16_at(os2, 70), i16_at(os2, 72)],
                [1024, -400, 0],
                "{face}: typo ascender, descender, line gap"
            );
            let fs_selection = u16::from_be_bytes([os2[62], os2[63]]);
            assert_ne!(fs_selection & 0x0080, 0, "{face}: USE_TYPO_METRICS");
        }
    }

    #[test]
    fn the_serif_line_box_is_balanced() {
        let dir = match locate() {
            Ok(dir) => dir,
            Err(missing) if std::env::var_os("DR_UI_REQUIRE_FONTS").is_some() => {
                panic!("{missing}")
            }
            Err(_) => return eprintln!("fonts not built here; skipped (run {BUILD_COMMAND})"),
        };
        let i16_at = |t: &[u8], at: usize| i16::from_be_bytes([t[at], t[at + 1]]);
        for face in FACES.iter().filter(|f| f.starts_with("DriftingSerif")) {
            let bytes = std::fs::read(dir.join(face)).expect("readable");
            let hhea = table(&bytes, b"hhea").expect("an hhea table");
            assert_eq!(
                [i16_at(hhea, 4), i16_at(hhea, 6), i16_at(hhea, 8)],
                [1151, -400, 0],
                "{face}: hhea ascender, descender, line gap"
            );
            let os2 = table(&bytes, b"OS/2").expect("an OS/2 table");
            assert_eq!(
                [i16_at(os2, 68), i16_at(os2, 70), i16_at(os2, 72)],
                [880, -265, 0],
                "{face}: typo ascender, descender, line gap"
            );
            let fs_selection = u16::from_be_bytes([os2[62], os2[63]]);
            assert_ne!(fs_selection & 0x0080, 0, "{face}: USE_TYPO_METRICS");
        }
    }

    /// On Windows a role's font names the chain `dr_platform::fonts` lists;
    /// on macOS it names none, so what Core Text picks there is unchanged.
    #[test]
    fn a_role_font_names_its_fallback_chain_on_windows_only() {
        for role in [Role::Ui, Role::Structure, Role::Index, Role::Prose] {
            let font = role.font(weight::REGULAR);
            assert_eq!(font.family.as_ref(), role.family());
            if cfg!(windows) {
                let expected: Vec<String> = dr_platform::fonts::fallbacks_for(role.platform_role())
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect();
                assert!(!expected.is_empty());
                let fallbacks = font.fallbacks.as_ref().expect("the Windows chain");
                assert_eq!(fallbacks.fallback_list(), expected.as_slice());
            } else {
                assert!(font.fallbacks.is_none());
                assert!(role.fallbacks().is_none());
            }
        }
    }
}
