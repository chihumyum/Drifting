//! Finished-manuscript export: EPUB 3, Word (.docx) and PDF.
//!
//! Ported from the 0.1 client's `src-tauri/src/manuscript_export` with the
//! Tauri commands and dialogs left out. [`crate::convert`] reads the book
//! from Loro and builds one [`Manuscript`]: acts and chapters in book order,
//! chapter prose reduced to headings (H1, H2, H3), paragraphs, lists, code
//! blocks, callouts, tables, quotes and separators. This module only lays that
//! out: it reads neither the library nor the network and writes no file.
mod docx;
mod epub;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod pdf;
mod text;

#[cfg(test)]
mod acceptance;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use serde::{Deserialize, Serialize};

pub use text::Language;

const COVER_BYTES_LIMIT: usize = 12 * 1024 * 1024;
const OUTPUT_LIMIT: usize = 512 * 1024 * 1024;

/// The three manuscript formats.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Epub,
    Docx,
    Pdf,
}

impl Format {
    /// In the order the 0.1 dialog offers them.
    pub const ALL: [Format; 3] = [Format::Epub, Format::Pdf, Format::Docx];

    /// Those this build can write. A PDF is set with the computer's own
    /// fonts, which a phone keeps to itself.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub const OFFERED: &[Format] = &Self::ALL;
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    pub const OFFERED: &[Format] = &[Format::Epub, Format::Docx];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Docx => "docx",
            Self::Pdf => "pdf",
        }
    }

    /// What the dialog and the save panel's filter call it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Epub => "EPUB",
            Self::Docx => "DOCX",
            Self::Pdf => "PDF",
        }
    }
}

/// The book reduced to what a reader sees. The same shape (and JSON) as the
/// 0.1 renderer's payload.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manuscript {
    pub title: String,
    #[serde(default)]
    pub author: String,
    /// Stable per book; hashed into the EPUB package identifier.
    pub identifier: String,
    /// UTC `YYYY-MM-DDThh:mm:ssZ`, the moment the book was read.
    pub modified: String,
    /// The interface language, used only when the prose is not CJK.
    #[serde(default)]
    pub locale: String,
    /// An editor font family the author chose; PDF tries it first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    pub sections: Vec<Section>,
    /// The pictures of the chosen entries whose file is not here: left out,
    /// for whoever asked to be told.
    #[serde(skip)]
    pub lost: Vec<LostImage>,
}

/// A picture the manuscript goes without.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LostImage {
    /// What it is called in the material library, else its caption; may be
    /// empty.
    pub name: String,
    /// The entry it stands in.
    pub chapter: String,
}

/// A file made of a manuscript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub bytes: Vec<u8>,
    /// The characters no installed font can draw, in the order met: empty
    /// boxes in the PDF. The other formats leave fonts to the reader's
    /// program.
    pub undrawn: Vec<char>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Cover {
    /// `image/jpeg` or `image/png`.
    pub media_type: String,
    /// Base64 image bytes.
    pub data: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Section {
    /// An act title of its own; present only when act titles are on.
    Act { title: String },
    #[serde(rename_all = "camelCase")]
    Chapter {
        title: String,
        /// False keeps the title in navigation only.
        show_title: bool,
        /// Residence-tree depth (`0` = root, `1` = child of root, …) when
        /// exporting manually ticked tree entries; `None` in flat book-sequence
        /// mode (`只导成书正文`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<u8>,
        blocks: Vec<Block>,
    },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Justify,
    Left,
    Center,
    Right,
}

impl Align {
    fn is_justify(&self) -> bool {
        *self == Align::Justify
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    Bullet,
    Ordered,
    Task,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListItem {
    pub runs: Vec<Run>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub level: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub checked: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Block {
    /// Prose headings H1, H2 and H3 (`level` 1–3): three levels whose
    /// meaning is the author's, so every format sets them alike by level.
    Heading {
        level: u8,
        runs: Vec<Run>,
        #[serde(default, skip_serializing_if = "Align::is_justify")]
        align: Align,
    },
    Paragraph {
        runs: Vec<Run>,
        #[serde(default, skip_serializing_if = "Align::is_justify")]
        align: Align,
        #[serde(default, skip_serializing_if = "is_zero")]
        indent: u8,
    },
    List {
        kind: ListKind,
        items: Vec<ListItem>,
    },
    CodeBlock {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        language: String,
        text: String,
    },
    Callout {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        kind: String,
        blocks: Vec<Block>,
    },
    Table {
        rows: Vec<Vec<Vec<Run>>>,
        /// The first row is the header row (`th`, a repeating header row,
        /// bold; 2026-12-17).
        #[serde(default, skip_serializing_if = "is_false")]
        header: bool,
    },
    Quote {
        blocks: Vec<Block>,
    },
    /// An inline image embedded in prose, with an optional caption.
    #[serde(rename_all = "camelCase")]
    Image {
        media_type: String,
        data: String,
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        caption: String,
    },
    /// A horizontal rule in the editor: a separator.
    Break,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    /// May contain `\n` for a hard line break.
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub code: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub highlight: bool,
    /// Only http(s) and mailto links survive validation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// A decoded, validated cover image ready to embed.
pub(crate) struct CoverImage {
    pub bytes: Vec<u8>,
    pub png: bool,
    pub width: u32,
    pub height: u32,
}

impl CoverImage {
    pub(crate) fn extension(&self) -> &'static str {
        if self.png { "png" } else { "jpeg" }
    }

    pub(crate) fn media_type(&self) -> &'static str {
        if self.png { "image/png" } else { "image/jpeg" }
    }
}

/// The manuscript after validation, with everything a writer needs resolved.
pub(crate) struct Book<'a> {
    pub source: &'a Manuscript,
    pub language: Language,
    pub modified: text::Timestamp,
    pub cover: Option<CoverImage>,
    /// Inline prose images in depth-first block order.
    pub images: Vec<CoverImage>,
}

impl Book<'_> {
    pub(crate) fn title(&self) -> &str {
        self.source.title.trim()
    }

    pub(crate) fn author(&self) -> &str {
        self.source.author.trim()
    }

    pub(crate) fn sections(&self) -> &[Section] {
        &self.source.sections
    }

    pub(crate) fn has_acts(&self) -> bool {
        self.source
            .sections
            .iter()
            .any(|section| matches!(section, Section::Act { .. }))
    }

    pub(crate) fn has_tree_depths(&self) -> bool {
        self.source
            .sections
            .iter()
            .any(|section| matches!(section, Section::Chapter { depth: Some(_), .. }))
    }
}

fn decode_image(media_type: &str, data: &str, role: &str) -> Result<CoverImage, String> {
    let png = match media_type {
        "image/png" => true,
        "image/jpeg" => false,
        _ => return Err(format!("{role} must be a PNG or JPEG image")),
    };
    let bytes = BASE64_STANDARD
        .decode(data.as_bytes())
        .map_err(|_| format!("{role} image is not valid base64"))?;
    if bytes.is_empty() || bytes.len() > COVER_BYTES_LIMIT {
        return Err(format!("{role} image exceeds the 12 MiB limit"));
    }
    let format = image::guess_format(&bytes).map_err(|_| format!("unrecognized {role} image"))?;
    let expected = if png {
        image::ImageFormat::Png
    } else {
        image::ImageFormat::Jpeg
    };
    if format != expected {
        return Err(format!("{role} image does not match its media type"));
    }
    let (width, height) = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(|_| format!("{role} image could not be read"))?;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return Err(format!("{role} image dimensions are out of range"));
    }
    Ok(CoverImage {
        bytes,
        png,
        width,
        height,
    })
}

fn decode_cover(cover: &Cover) -> Result<CoverImage, String> {
    decode_image(&cover.media_type, &cover.data, "cover")
}

fn validate_runs(runs: &[Run]) -> Result<(), String> {
    for run in runs {
        if let Some(href) = &run.href
            && !text::is_exported_link(href)
        {
            return Err("only http(s) and mailto links can be exported".into());
        }
    }
    Ok(())
}

fn validate_blocks(
    blocks: &[Block],
    depth: usize,
    images: &mut Vec<CoverImage>,
) -> Result<(), String> {
    if depth > 8 {
        return Err("quotes are nested too deeply".into());
    }
    for block in blocks {
        match block {
            Block::Heading { level, runs, .. } => {
                if !(1..=3).contains(level) {
                    return Err("prose headings are levels 1 to 3".into());
                }
                validate_runs(runs)?;
            }
            Block::Paragraph { runs, indent, .. } => {
                if *indent > 8 {
                    return Err("paragraph indent is out of range".into());
                }
                validate_runs(runs)?;
            }
            Block::List { items, .. } => {
                if items.is_empty() {
                    return Err("lists need at least one item".into());
                }
                for item in items {
                    if item.level > 8 {
                        return Err("list nesting is out of range".into());
                    }
                    validate_runs(&item.runs)?;
                }
            }
            Block::CodeBlock { .. } => {}
            Block::Callout { blocks, .. } => validate_blocks(blocks, depth + 1, images)?,
            Block::Table { rows, .. } => {
                if rows.is_empty()
                    || rows[0].is_empty()
                    || rows.iter().any(|row| row.len() != rows[0].len())
                {
                    return Err("tables must be a non-empty rectangular grid".into());
                }
                for row in rows {
                    for cell in row {
                        validate_runs(cell)?;
                    }
                }
            }
            Block::Quote { blocks } => validate_blocks(blocks, depth + 1, images)?,
            Block::Image {
                media_type,
                data,
                caption,
                ..
            } => {
                if caption.chars().count() > 2_000 {
                    return Err("image caption is too long".into());
                }
                images.push(decode_image(media_type, data, "inline")?);
            }
            Block::Break => {}
        }
    }
    Ok(())
}

/// Validate a manuscript and resolve language, time and cover.
pub(crate) fn prepare(manuscript: &Manuscript) -> Result<Book<'_>, String> {
    if manuscript.title.trim().is_empty() || manuscript.title.chars().count() > 500 {
        return Err("the book needs a title of at most 500 characters".into());
    }
    if manuscript.author.chars().count() > 500 {
        return Err("the author name is too long".into());
    }
    if manuscript.identifier.is_empty() || manuscript.identifier.len() > 200 {
        return Err("invalid book identifier".into());
    }
    let chapters = manuscript
        .sections
        .iter()
        .filter(|section| matches!(section, Section::Chapter { .. }))
        .count();
    if chapters == 0 {
        return Err("choose at least one chapter".into());
    }
    let mut images = Vec::new();
    for section in &manuscript.sections {
        match section {
            Section::Act { title } if title.trim().is_empty() => {
                return Err("act titles cannot be empty".into());
            }
            Section::Chapter { title, blocks, .. } => {
                if title.trim().is_empty() {
                    return Err("chapter titles cannot be empty".into());
                }
                validate_blocks(blocks, 0, &mut images)?;
            }
            Section::Act { .. } => {}
        }
    }
    let modified = text::Timestamp::parse(&manuscript.modified)
        .ok_or_else(|| "invalid export timestamp".to_string())?;
    let cover = manuscript.cover.as_ref().map(decode_cover).transpose()?;
    Ok(Book {
        source: manuscript,
        language: text::detect_language(manuscript),
        modified,
        cover,
        images,
    })
}

/// Validates `manuscript` and lays it out as `format`: the file's bytes.
/// Errors are short English sentences (0.1's), for the log and a tooltip.
pub fn render(manuscript: &Manuscript, format: Format) -> Result<Vec<u8>, String> {
    Ok(render_reporting(manuscript, format)?.bytes)
}

/// [`render`], with what the file could not show.
pub fn render_reporting(manuscript: &Manuscript, format: Format) -> Result<Rendered, String> {
    render_book(&prepare(manuscript)?, format)
}

/// Whether a run's link survives into the manuscript (http(s) or mailto).
pub(crate) fn exported_link(href: &str) -> bool {
    text::is_exported_link(href)
}

/// The book's language, as the writers detect it from its own characters.
pub fn language(manuscript: &Manuscript) -> Language {
    text::detect_language(manuscript)
}

/// Generate the file bytes for one format.
pub(crate) fn render_book(book: &Book<'_>, format: Format) -> Result<Rendered, String> {
    let (bytes, undrawn) = match format {
        Format::Epub => (epub::write(book)?, Vec::new()),
        Format::Docx => (docx::write(book)?, Vec::new()),
        Format::Pdf => render_pdf(book)?,
    };
    if bytes.len() > OUTPUT_LIMIT {
        return Err("the exported file exceeds 512 MiB".into());
    }
    Ok(Rendered { bytes, undrawn })
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn render_pdf(book: &Book<'_>) -> Result<(Vec<u8>, Vec<char>), String> {
    pdf::write(book, pdf::system_fonts())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn render_pdf(_book: &Book<'_>) -> Result<(Vec<u8>, Vec<char>), String> {
    Err("PDF export is available on desktop".into())
}

/// The PDF's body font and Latin font for `manuscript` (`Err` when no
/// installed font can set it): what a PDF export would embed.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub fn pdf_fonts(manuscript: &Manuscript) -> Result<(String, Option<String>), String> {
    let book = prepare(manuscript)?;
    pdf::body_font_names(&book, pdf::system_fonts())
}

/// Whether `filename` is a single, bounded path segment ending in the
/// format's extension (0.1's check on what the save dialog suggests).
pub fn valid_filename(filename: &str, format: Format) -> bool {
    let extension = format!(".{}", format.extension());
    !(filename.len() > 160
        || filename.trim() != filename
        || !filename.ends_with(&extension)
        || filename == extension
        || filename.starts_with('.')
        || filename.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_filenames_are_single_bounded_segments_with_the_format_extension() {
        assert!(valid_filename("合成书稿.epub", Format::Epub));
        assert!(valid_filename("Book.docx", Format::Docx));
        assert!(valid_filename("Book.pdf", Format::Pdf));
        for (filename, format) in [
            ("Book.pdf", Format::Epub),
            ("../Book.epub", Format::Epub),
            ("a/b.docx", Format::Docx),
            (".pdf", Format::Pdf),
            ("Book.pdf\n", Format::Pdf),
            ("a:b.pdf", Format::Pdf),
        ] {
            assert!(!valid_filename(filename, format), "{filename}");
        }
        assert!(!valid_filename(
            &format!("{}.pdf", "长".repeat(60)),
            Format::Pdf
        ));
    }
}
