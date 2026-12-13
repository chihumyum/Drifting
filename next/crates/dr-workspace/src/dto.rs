//! What queries return: plain records with JSON Schemas. Ids and open enum
//! values are strings; positions are the stored keys.

use dr_model::shared::*;
use dr_model::v3::{LinkedText, RichText};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A reference to an entity (comment or memory target).
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct Target {
    /// Canonical `entry`, `patch` or `comment`.
    pub kind: String,
    pub id: String,
}

impl From<&EntityRef> for Target {
    fn from(r: &EntityRef) -> Self {
        Target {
            kind: r.kind.as_str().to_string(),
            id: r.id.clone(),
        }
    }
}

impl From<&dr_text::autolink::LinkTarget> for Target {
    fn from(t: &dr_text::autolink::LinkTarget) -> Self {
        Target {
            kind: t.kind.as_str().to_string(),
            id: t.id.clone(),
        }
    }
}

impl Target {
    pub fn to_ref(&self) -> EntityRef {
        EntityRef::new(
            dr_model::kind::EntityKind::from(self.kind.as_str()),
            &self.id,
        )
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BookInfo {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub trashed: bool,
    /// The book's word target (`None`: turned off).
    pub word_target: Option<i64>,
    pub daily_word_target: Option<i64>,
    /// When the book was created (Unix seconds).
    pub created_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FieldInfo {
    pub id: String,
    pub key: String,
    pub value: String,
    pub pos: Option<String>,
}

impl From<&KvEntry> for FieldInfo {
    fn from(e: &KvEntry) -> Self {
        FieldInfo {
            id: e.id.to_string(),
            key: e.key.clone(),
            value: e.value.clone(),
            pos: e.pos.as_ref().map(|p| p.to_string()),
        }
    }
}

/// Commands accept plain text or text with explicit entry links. Replacing
/// a stored text, plain text keeps the links on the spans it leaves
/// unchanged, while text with links states its visible links itself (one
/// left out comes off). A link to an entry in Recently Deleted on an
/// unchanged span is always kept, and comes back with the entry.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LinkedTextIn {
    Plain(String),
    Linked(LinkedText),
}

impl Default for LinkedTextIn {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<String> for LinkedTextIn {
    fn from(text: String) -> Self {
        Self::Plain(text)
    }
}

impl From<&str> for LinkedTextIn {
    fn from(text: &str) -> Self {
        Self::Plain(text.into())
    }
}

impl From<LinkedTextIn> for LinkedText {
    fn from(input: LinkedTextIn) -> Self {
        match input {
            LinkedTextIn::Plain(text) => Self::plain(text),
            LinkedTextIn::Linked(text) => text,
        }
    }
}

/// Comment bodies accept plain text, text with explicit entry links, or rich
/// formatted paragraphs ([`RichText`]). Replacing a stored body, plain text
/// keeps existing links and formatting on unchanged spans; linked text states
/// its visible links while keeping hidden links on unchanged spans; rich text
/// states its paragraphs, inline marks, block styles, and visible entry links.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CommentBodyIn {
    Plain(String),
    Linked(LinkedText),
    Rich(RichText),
}

impl Default for CommentBodyIn {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<String> for CommentBodyIn {
    fn from(text: String) -> Self {
        Self::Plain(text)
    }
}

impl From<&str> for CommentBodyIn {
    fn from(text: &str) -> Self {
        Self::Plain(text.into())
    }
}

impl From<LinkedText> for CommentBodyIn {
    fn from(text: LinkedText) -> Self {
        Self::Linked(text)
    }
}

impl From<LinkedTextIn> for CommentBodyIn {
    fn from(input: LinkedTextIn) -> Self {
        match input {
            LinkedTextIn::Plain(text) => Self::Plain(text),
            LinkedTextIn::Linked(text) => Self::Linked(text),
        }
    }
}

impl From<RichText> for CommentBodyIn {
    fn from(rich: RichText) -> Self {
        Self::Rich(rich)
    }
}

impl CommentBodyIn {
    pub fn into_rich_or_linked(self) -> std::result::Result<RichText, LinkedTextIn> {
        match self {
            Self::Plain(text) => Err(LinkedTextIn::Plain(text)),
            Self::Linked(text) => Err(LinkedTextIn::Linked(text)),
            Self::Rich(rich) => Ok(rich),
        }
    }

    pub fn plain_text(&self) -> String {
        match self {
            Self::Plain(text) => text.clone(),
            Self::Linked(linked) => linked.text.clone(),
            Self::Rich(rich) => rich.plain_text(),
        }
    }

    pub fn is_plain_empty(&self) -> bool {
        match self {
            Self::Plain(text) => text.trim().is_empty(),
            Self::Linked(linked) => linked.text.trim().is_empty(),
            Self::Rich(rich) => rich.is_plain_empty(),
        }
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GroupInfo {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CommentInfo {
    pub id: String,
    pub target: Option<Target>,
    pub module: Option<String>,
    pub part: Option<CommentPartDto>,
    /// The target or module sub-part is in the trash or gone: show as unlocated.
    pub unlocated: bool,
    pub target_block: Option<String>,
    pub anchored: bool,
    pub quote: Option<String>,
    pub body: LinkedText,
    /// `open` or `resolved` (a comment has no priority).
    pub status: String,
    /// `manual`, `marker`, `task`, `agent` or `reader`.
    pub origin: String,
    /// `user`, `ai` or `external`.
    pub author_kind: String,
    pub author_name: Option<String>,
    /// `manual` or `api`.
    pub source: String,
    pub agent_conversation: Option<String>,
    /// Generated from prose (`marker` or `note_task`).
    pub projection: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

impl CommentInfo {
    /// Image or PDF rectangle carried by `part`, if any.
    pub fn region(&self) -> Option<&Region> {
        self.part.as_ref().and_then(CommentPartDto::region)
    }
}

/// Where inside `module` (or directly on an asset) a comment sits (`part` in schema v5).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "CommentPart")]
pub enum CommentPartDto {
    /// An embedded file inside a `prose` module, optionally with a region on it.
    Embed {
        embed: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Region>,
    },
    /// A field definition inside a `fields` module (`FieldDef.id`, never `FieldDef.name`).
    Field { field: String },
    /// A row inside a `key_value` module.
    KvRow { row: String },
    /// A cell inside a `plot_grid` module.
    PlotCell { row: String, col: String },
    /// A patch inside a `patches` module.
    Patch { patch: String },
    /// A file inside a `media` module (by the file: it sits in a module once),
    /// optionally with a region on the image or PDF page.
    Media {
        asset: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Region>,
    },
    /// A rectangle on an image or PDF page when commenting directly on an asset in the asset library.
    Region { region: Region },
}

impl CommentPartDto {
    pub fn region(&self) -> Option<&Region> {
        match self {
            Self::Embed { region, .. } | Self::Media { region, .. } => region.as_ref(),
            Self::Region { region } => Some(region),
            _ => None,
        }
    }

    pub fn to_model(&self) -> crate::Result<dr_model::v3::CommentPart> {
        use crate::commands::pid;
        use dr_model::v3::CommentPart;
        let to_reg = |r: &Region| {
            r.to_model().ok_or_else(|| {
                crate::WsError::invalid("the region does not fit its picture or page")
            })
        };
        Ok(match self {
            Self::Embed { embed, region } => CommentPart::Embed {
                embed: pid("embed", embed)?,
                region: region.as_ref().map(to_reg).transpose()?,
            },
            Self::Field { field } => CommentPart::Field {
                field: pid("field", field.trim())?,
            },
            Self::KvRow { row } => CommentPart::KvRow {
                row: pid("kv_row", row)?,
            },
            Self::PlotCell { row, col } => CommentPart::PlotCell {
                row: pid("plot_row", row)?,
                col: pid("plot_col", col)?,
            },
            Self::Patch { patch } => CommentPart::Patch {
                patch: pid("patch", patch)?,
            },
            Self::Media { asset, region } => CommentPart::Media {
                asset: pid("asset", asset)?,
                region: region.as_ref().map(to_reg).transpose()?,
            },
            Self::Region { region } => CommentPart::Region {
                region: to_reg(region)?,
            },
        })
    }
}

impl From<&dr_model::v3::CommentPart> for CommentPartDto {
    fn from(p: &dr_model::v3::CommentPart) -> Self {
        use dr_model::v3::CommentPart;
        match p {
            CommentPart::Embed { embed, region } => Self::Embed {
                embed: embed.to_string(),
                region: region.as_ref().map(Region::from),
            },
            CommentPart::Field { field } => Self::Field {
                field: field.to_string(),
            },
            CommentPart::KvRow { row } => Self::KvRow {
                row: row.to_string(),
            },
            CommentPart::PlotCell { row, col } => Self::PlotCell {
                row: row.to_string(),
                col: col.to_string(),
            },
            CommentPart::Patch { patch } => Self::Patch {
                patch: patch.to_string(),
            },
            CommentPart::Media { asset, region } => Self::Media {
                asset: asset.to_string(),
                region: region.as_ref().map(Region::from),
            },
            CommentPart::Region { region } => Self::Region {
                region: Region::from(region),
            },
        }
    }
}

/// A rectangle on an image, or on one page of a PDF, as fractions (0–1) of
/// the picture or the page, so it stays put at any size and zoom.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Region {
    /// The PDF page, from 1; omitted on an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Region {
    /// The model's region; `None` unless it lies inside the box.
    pub fn to_model(&self) -> Option<MaterialRegion> {
        MaterialRegion::new(self.page, self.x, self.y, self.w, self.h)
    }
}

impl From<&MaterialRegion> for Region {
    fn from(r: &MaterialRegion) -> Self {
        Region {
            page: r.page,
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        }
    }
}

/// A comment's anchor as stored: the two Loro cursors dr-doc writes
/// (`Cursor::encode()`, the start on the first anchored character, the end
/// on the last), each in base64 (standard alphabet, padded). The editor
/// moves these bytes between the book and the prose document unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AnchorBytes {
    pub start: String,
    pub end: String,
}

impl From<&EncodedAnchor> for AnchorBytes {
    fn from(a: &EncodedAnchor) -> Self {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        AnchorBytes {
            start: b64.encode(&a.start),
            end: b64.encode(&a.end),
        }
    }
}

impl AnchorBytes {
    /// The bytes; `None` when either half is not base64.
    pub fn bytes(&self) -> Option<EncodedAnchor> {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        Some(EncodedAnchor {
            start: b64.decode(&self.start).ok()?,
            end: b64.decode(&self.end).ok()?,
        })
    }
}

/// One anchored comment, for an editor laying anchors out.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct CommentAnchor {
    pub id: String,
    /// `manual`, `marker`, `task`, `agent` or `reader`.
    pub origin: String,
    /// `open` or `resolved`.
    pub status: String,
    pub anchor: AnchorBytes,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MemoryInfo {
    pub id: String,
    /// `preference`, `veto` or `directive`.
    pub kind: String,
    pub body: String,
    pub target: Option<Target>,
    pub source: String,
    /// `active`, … as stored.
    pub status: String,
    pub supersedes: Option<String>,
    pub removed: bool,
}

impl From<&Memory> for MemoryInfo {
    fn from(m: &Memory) -> Self {
        MemoryInfo {
            id: m.id.to_string(),
            kind: m.kind.as_str().to_string(),
            body: m.body.clone(),
            target: m.target.as_ref().map(Target::from),
            source: m.source.as_str().to_string(),
            status: m.status.as_str().to_string(),
            supersedes: m.supersedes.as_ref().map(|s| s.to_string()),
            removed: m.deleted_at.is_some(),
        }
    }
}

impl BookInfo {
    pub fn from_book(m: &dr_model::v3::BookMetaV3, p: &dr_model::v3::ProjectDefinition) -> Self {
        BookInfo {
            id: m.id.to_string(),
            name: m.name.clone(),
            summary: m.summary.clone(),
            trashed: m.deleted_at.is_some(),
            word_target: p.word_target(),
            daily_word_target: p.daily_word_target(),
            created_at: m.created_at.map(|t| t.0),
        }
    }
}
