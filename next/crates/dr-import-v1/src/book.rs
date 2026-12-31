//! The authored rows of one 0.1 book → its schema v2 book document
//! (`loro-schema.md` "书目文档"), through dr-doc's typed writers only. The
//! table-by-table mapping is in `docs/rust-rewrite/modules/m10-import.md`.
//!
//! What cannot be copied as is:
//!
//! - plain lists (storylines, patches, materials, key/value lists) get
//!   fractional position keys from their 0.1 rank; plot-grid rows and
//!   columns keep their 0.1 `position_key` verbatim;
//! - key/value entries (`entity_kv_entry`) have no order column: the order
//!   is their owner's `*_kv_json` projection;
//! - retired values go through `dr_model::import_v1::legacy`; projected TODOs get
//!   their deterministic ids (computed by the caller, [`Inputs::projected`]);
//! - comment bodies preserve supported rich formatting and entity links in
//!   format 5 (`BookDocV3`), counting only unsupported constructs in the
//!   receipt; patch and material-description bodies stay plain text with their
//!   formatting counted and JSON kept in the receipt.

use std::collections::{BTreeMap, HashMap, HashSet};

use dr_doc::Anchor;
use dr_doc::import_v1::{BookTxn, generic_relation_type_id};
use dr_doc::v3::BookTxnV3;
use dr_i18n::{I18n, Key};
use dr_model::Day;
use dr_model::id::*;
use dr_model::import_v1::legacy;
use dr_model::import_v1::{
    ActId, Asset, CategoryId, CategoryLayout, DriftGroupId, ElementId, EntityRef, KvEntry,
    MaterialFolderId, MaterialId, MaterialKind, NodeId, NodeKind, NodeStatus, StorylineId,
};
use dr_model::kind::*;
use dr_model::pos::{PosKey, keys_between};
use dr_model::prose::{LINE_BREAK, LINK_MANUAL, MAX_INDENT};
use dr_model::rich_text::push_run;
use dr_model::v3::{RichBlock, RichBlockStyle, RichListKind, RichMarks, RichRun, RichText};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::anchors;
use crate::handoff::BookSettings;
use crate::legacy::{BookRows, KvRow, ProjectRow, TreeRow};
use crate::prose::{BlockSpan, Notes};
use crate::time::{parse_iso, parse_opt};
use dr_doc::Result;

/// A checklist paragraph in an imported prose body that had no 0.1 `note-task`
/// comment row of its own (`kernel-v5.md` §13: every checklist item in prose
/// projects into a task comment, ticked = resolved).
#[derive(Clone, Debug)]
pub struct UnlinkedTask {
    pub v2_doc: dr_model::DocId,
    pub block: BlockId,
    pub text: String,
    pub checked: bool,
    pub updated_at: String,
}

/// What the book writer needs from the prose side.
pub struct Inputs<'a> {
    pub book: &'a BookId,
    pub project: &'a ProjectRow,
    pub rows: &'a BookRows,
    pub settings: Option<&'a BookSettings>,
    /// Projected TODOs: old id → (new id, kind, document, block).
    pub projected: &'a HashMap<String, (CommentId, ProjectionKind, dr_model::DocId, BlockId)>,
    /// The tick of each projected checklist TODO's line, by 0.1 comment id:
    /// its status follows the tick (`kernel-v5.md` §13).
    pub task_ticks: &'a HashMap<String, bool>,
    /// Checklist paragraphs with no 0.1 `note-task` comment row.
    pub unlinked_tasks: &'a [UnlinkedTask],
    /// Anchors made on the imported prose documents, by comment or patch id.
    pub anchors: &'a HashMap<String, Anchor>,
    /// Where an old block id went (any document of the book).
    pub span: &'a dyn Fn(&str) -> Option<BlockSpan>,
    /// The language the App's own words in the book are written in
    /// ([`crate::v3::MappingChoices::names`]).
    pub words: &'a I18n,
    /// Fallback timestamp (epoch seconds) when a source row has no valid timestamp.
    pub import_ts: i64,
}

/// Marker stored only in the intermediate `import_v1` `BookDoc` so the v5
/// catalog adapter maps a material's description/provenance comment onto the
/// whole entry (for text notes) or whole file (for images and PDFs) and strips
/// the marker from the stored `BookDocV3`.
pub const MATERIAL_COMMENT_METADATA: &str = r#"{"drImportV1":"material-comment"}"#;

/// Deterministic id of an imported material's description or provenance comment
/// (`slot` is `"description"` or `"provenance"`).
pub fn material_comment_id(book: &BookId, material_id: &str, slot: &str) -> CommentId {
    let mut h = Sha256::new();
    h.update(b"drifting:import-v1:material-comment\0");
    h.update(book.as_str().as_bytes());
    h.update(b"\0");
    h.update(material_id.as_bytes());
    h.update(b"\0");
    h.update(slot.as_bytes());
    let d = h.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    CommentId::parse(&format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    ))
    .expect("valid uuid comment id")
}

/// Whether an image or PDF material row points at a valid `project_asset` row
/// of matching kind in `assets`.
pub fn material_has_imported_asset(
    m: &crate::legacy::MaterialRow,
    assets: &[crate::legacy::AssetRow],
) -> bool {
    let want = match MaterialKind::parse(&m.kind) {
        MaterialKind::Image => AssetKind::Image,
        MaterialKind::Pdf => AssetKind::Pdf,
        _ => return false,
    };
    let Some(aid) = m.asset.as_deref().and_then(|a| AssetId::parse(a).ok()) else {
        return false;
    };
    assets
        .iter()
        .any(|a| a.id == aid.as_str() && AssetKind::parse(&a.kind) == want)
}

/// Render a 0.1 `library_item.provenance_json` record (`material-provenance.ts`)
/// as readable text in the language of `words` for its imported resolved
/// comment (`kernel-v5.md` §15 #19). Malformed or unknown versions return `None`, as 0.1 did.
pub fn format_material_provenance<'a>(
    words: &I18n,
    raw: &str,
    element_name: &dyn Fn(&str) -> Option<&'a str>,
) -> Option<String> {
    use dr_i18n::keys::import::v1::image_record as k;
    const MAX_PROVENANCE_JSON_CHARS: usize = 32_000;
    let line = |key: Key, value: &str| words.fmt(key, &[("value", &value)]);
    if raw.is_empty() || raw.chars().count() > MAX_PROVENANCE_JSON_CHARS {
        return None;
    }
    let v: Value = serde_json::from_str(raw).ok()?;
    let record = v.as_object()?;
    if record.get("v").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    match record.get("origin").and_then(Value::as_str)? {
        "generated" => {
            let g = record.get("generation")?.as_object()?;
            if g.get("provider").and_then(Value::as_str) != Some("chatgpt-subscription") {
                return None;
            }
            let model = g.get("model")?.as_str()?;
            let prompt = g.get("prompt")?.as_str()?;
            let generated_at = g.get("generatedAt")?.as_str()?;
            let non_empty = |k: &str| {
                g.get(k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            };
            let mut lines = vec![line(k::MODEL, model)];
            if let Some(subject) = non_empty("subjectPrompt") {
                lines.push(line(k::SUBJECT, subject));
            } else if !prompt.trim().is_empty() {
                lines.push(line(k::PROMPT, prompt.trim()));
            }
            if let Some(style) = non_empty("styleText") {
                lines.push(line(k::STYLE, style));
            }
            if let Some(extra) = non_empty("extraPrompt") {
                lines.push(line(k::EXTRA, extra));
            }
            if let Some(target) = g.get("target").and_then(Value::as_object)
                && target.get("kind").and_then(Value::as_str) == Some("element")
                && let Some(eid) = target
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            {
                let name = element_name(eid).map(str::trim).filter(|n| !n.is_empty());
                lines.push(line(k::TARGET, name.unwrap_or(eid)));
            }
            lines.push(line(k::MADE_AT, generated_at));
            Some(lines.join("\n"))
        }
        "element-portrait" => {
            let element_id = record.get("elementId")?.as_str()?;
            let replaced_at = record.get("replacedAt")?.as_str()?;
            let who = match element_name(element_id)
                .map(str::trim)
                .filter(|n| !n.is_empty())
            {
                Some(name) => words.fmt(k::PORTRAIT_OF, &[("name", &name)]),
                None => words.fmt(k::PORTRAIT_OF_ID, &[("id", &element_id)]),
            };
            Some(format!("{who}\n{}", line(k::REPLACED_AT, replaced_at)))
        }
        _ => None,
    }
}

/// The original editor JSON of bodies schema v2 keeps as plain text, for
/// the receipt: (collection, id, field, JSON).
pub type Originals = Vec<(&'static str, String, &'static str, String)>;

pub(crate) struct WriteOutput {
    pub originals: Originals,
    /// Non-projected comments that carry rich formatting or explicit 0.1
    /// `entityLink` marks, applied to format-5 `BookDocV3` after catalog sync.
    pub rich_comments: BTreeMap<CommentId, RichText>,
}

fn id<T>(parse: impl Fn(&str) -> std::result::Result<T, IdError>, s: &str) -> Option<T> {
    parse(s).ok()
}

/// Fresh position keys for `n` items in order.
pub(crate) fn ranks(n: usize) -> Vec<PosKey> {
    keys_between(None, None, n)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|k| PosKey::parse(&k).ok())
        .collect()
}

/// Plain text of an editor JSON body (blocks joined with `\n`, hard breaks
/// as `\n`), and whether it held more than plain paragraphs.
pub fn plain_text(json: &str) -> (String, bool) {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return (json.trim().to_string(), false);
    };
    let mut blocks: Vec<String> = Vec::new();
    let mut rich = false;
    fn walk(n: &Value, out: &mut Vec<String>, rich: &mut bool, depth: usize) {
        let kind = n.get("type").and_then(Value::as_str).unwrap_or("");
        let content = n.get("content").and_then(Value::as_array);
        let inline = content.is_some_and(|c| {
            c.iter().all(|x| {
                x.get("text").is_some()
                    || x.get("type").and_then(Value::as_str) == Some("hardBreak")
            })
        });
        if kind != "doc" && kind != "paragraph" {
            *rich = true;
        }
        if kind != "doc" && (inline || content.is_none()) {
            let mut s = String::new();
            for x in content.into_iter().flatten() {
                if x.get("marks")
                    .and_then(Value::as_array)
                    .is_some_and(|m| !m.is_empty())
                {
                    *rich = true;
                }
                match x.get("text").and_then(Value::as_str) {
                    Some(t) => s.push_str(t),
                    None => s.push('\n'),
                }
            }
            out.push(s);
            return;
        }
        let _ = depth;
        for c in content.into_iter().flatten() {
            walk(c, out, rich, depth + 1);
        }
    }
    walk(&v, &mut blocks, &mut rich, 0);
    if v.get("type").and_then(Value::as_str) != Some("doc")
        && v.as_object().is_some_and(|o| !o.is_empty())
    {
        rich = true;
    }
    (blocks.join("\n"), rich)
}

#[derive(Clone, Default)]
struct CommentBlockCtx {
    quote: bool,
    quote_indent: u8,
    lists: Vec<RichListKind>,
    checked: bool,
}

impl CommentBlockCtx {
    fn block_style(&self, indent: u8) -> RichBlockStyle {
        let list = self.lists.last().copied();
        let list_level = if list.is_some() {
            self.lists.len().saturating_sub(1).min(MAX_INDENT as usize) as u8
        } else {
            0
        };
        RichBlockStyle {
            quote: self.quote,
            list,
            list_level,
            checked: list == Some(RichListKind::Task) && self.checked,
            indent: indent.min(MAX_INDENT),
        }
        .normalized()
    }
}

fn json_int(v: Option<&Value>) -> Option<i64> {
    v.and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
}

fn is_inline_node(node: &Value) -> bool {
    matches!(
        node.get("type").and_then(Value::as_str),
        Some("text" | "hardBreak")
    ) || node.get("text").is_some()
}

fn collect_plain_inline_text(nodes: &[Value], out: &mut String) {
    for node in nodes {
        match node.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = node.get("text").and_then(Value::as_str) {
                    out.push_str(t);
                }
            }
            Some("hardBreak") => out.push(LINE_BREAK),
            _ => {
                if let Some(t) = node.get("text").and_then(Value::as_str) {
                    out.push_str(t);
                } else if let Some(children) = node.get("content").and_then(Value::as_array) {
                    collect_plain_inline_text(children, out);
                }
            }
        }
    }
}

fn walk_comment_block_plain(node: &Value, blocks: &mut Vec<RichBlock>) {
    let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
    let content = node.get("content").and_then(Value::as_array);
    let inline = content.is_some_and(|c| c.iter().all(is_inline_node));
    if kind != "doc" && (inline || content.is_none()) {
        let mut text = String::new();
        if let Some(children) = content {
            collect_plain_inline_text(children, &mut text);
        }
        blocks.push(RichBlock {
            style: RichBlockStyle::default(),
            runs: if text.is_empty() {
                Vec::new()
            } else {
                vec![RichRun {
                    text,
                    marks: RichMarks::default(),
                }]
            },
        });
        return;
    }
    for child in content.into_iter().flatten() {
        walk_comment_block_plain(child, blocks);
    }
}

fn parse_comment_marks(marks_json: Option<&Vec<Value>>, had_unsupported: &mut bool) -> RichMarks {
    let mut marks = RichMarks::default();
    let Some(list) = marks_json else {
        return marks;
    };
    for mark in list {
        match mark.get("type").and_then(Value::as_str).unwrap_or("") {
            "bold" => marks.bold = true,
            "italic" => marks.italic = true,
            "underline" => marks.underline = true,
            "strike" => marks.strike = true,
            "code" => marks.code = true,
            "highlight" => {
                let color = mark
                    .get("attrs")
                    .and_then(|a| a.get("color"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                marks.highlight = Some(color);
            }
            "link" => {
                if let Some(href) = mark
                    .get("attrs")
                    .and_then(|a| a.get("href"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    marks.link = Some(href.to_owned());
                } else {
                    *had_unsupported = true;
                }
            }
            "entityLink" => {
                let attrs = mark.get("attrs");
                let target = attrs
                    .and_then(|a| a.get("targetId"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let old_kind = legacy::entity_kind(
                    attrs
                        .and_then(|a| a.get("targetKind"))
                        .and_then(Value::as_str)
                        .unwrap_or("element"),
                );
                if let Some(target_id) = target
                    && dr_samples::v3::map_kind(&old_kind) == EntityKind::Entry
                {
                    let picked = matches!(
                        old_kind,
                        EntityKind::Material | EntityKind::Storyline | EntityKind::Category
                    );
                    let manual = picked
                        || attrs
                            .and_then(|a| a.get(LINK_MANUAL))
                            .and_then(Value::as_bool)
                            == Some(true);
                    marks.entity = Some(target_id.to_owned());
                    marks.entity_manual = manual;
                } else {
                    *had_unsupported = true;
                }
            }
            _ => *had_unsupported = true,
        }
    }
    marks.normalized()
}

fn parse_comment_inline_runs(nodes: &[Value], had_unsupported: &mut bool) -> Vec<RichRun> {
    let mut runs = Vec::new();
    let line_break = LINE_BREAK.to_string();
    for node in nodes {
        let piece = match node.get("type").and_then(Value::as_str) {
            Some("text") => node.get("text").and_then(Value::as_str).unwrap_or(""),
            Some("hardBreak") => line_break.as_str(),
            _ if node.get("text").is_some() => {
                *had_unsupported = true;
                node.get("text").and_then(Value::as_str).unwrap_or("")
            }
            _ => {
                *had_unsupported = true;
                if let Some(children) = node.get("content").and_then(Value::as_array) {
                    let mut fallback = String::new();
                    collect_plain_inline_text(children, &mut fallback);
                    push_run(&mut runs, &fallback, &RichMarks::default());
                }
                continue;
            }
        };
        if piece.is_empty() {
            continue;
        }
        let marks =
            parse_comment_marks(node.get("marks").and_then(Value::as_array), had_unsupported);
        push_run(&mut runs, piece, &marks);
    }
    runs
}

fn walk_comment_block(
    node: &Value,
    ctx: &CommentBlockCtx,
    blocks: &mut Vec<RichBlock>,
    had_unsupported: &mut bool,
) {
    let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
    let content = node.get("content").and_then(Value::as_array);
    match kind {
        "doc" => {
            for child in content.into_iter().flatten() {
                walk_comment_block(child, ctx, blocks, had_unsupported);
            }
        }
        "blockquote" => {
            let mut child_ctx = ctx.clone();
            child_ctx.quote = true;
            if let Some(raw_indent) = json_int(node.get("attrs").and_then(|a| a.get("indent"))) {
                if raw_indent < 0 || raw_indent > MAX_INDENT as i64 {
                    *had_unsupported = true;
                }
                if raw_indent > 0 && child_ctx.quote_indent == 0 {
                    child_ctx.quote_indent = raw_indent.clamp(0, MAX_INDENT as i64) as u8;
                }
            }
            match content {
                Some(children) if !children.is_empty() => {
                    for child in children {
                        walk_comment_block(child, &child_ctx, blocks, had_unsupported);
                    }
                }
                _ => {
                    blocks.push(RichBlock {
                        style: child_ctx.block_style(child_ctx.quote_indent),
                        runs: Vec::new(),
                    });
                }
            }
        }
        "bulletList" | "orderedList" | "taskList" => {
            if kind == "orderedList"
                && json_int(node.get("attrs").and_then(|a| a.get("start"))).is_some_and(|s| s != 1)
            {
                *had_unsupported = true;
            }
            let list_kind = match kind {
                "orderedList" => RichListKind::Ordered,
                "taskList" => RichListKind::Task,
                _ => RichListKind::Bullet,
            };
            let mut child_ctx = ctx.clone();
            child_ctx.lists.push(list_kind);
            if child_ctx.lists.len().saturating_sub(1) > MAX_INDENT as usize {
                *had_unsupported = true;
            }
            child_ctx.checked = false;
            for child in content.into_iter().flatten() {
                walk_comment_block(child, &child_ctx, blocks, had_unsupported);
            }
        }
        "listItem" | "taskItem" => {
            let mut child_ctx = ctx.clone();
            child_ctx.checked = kind == "taskItem"
                && node
                    .get("attrs")
                    .and_then(|a| a.get("checked"))
                    .and_then(Value::as_bool)
                    == Some(true);
            match content {
                Some(children) if !children.is_empty() => {
                    if children.iter().all(is_inline_node) {
                        let runs = parse_comment_inline_runs(children, had_unsupported);
                        blocks.push(RichBlock {
                            style: child_ctx.block_style(child_ctx.quote_indent),
                            runs,
                        });
                    } else {
                        let mut direct_para_seen = false;
                        for child in children {
                            let child_kind =
                                child.get("type").and_then(Value::as_str).unwrap_or("");
                            let mut step_ctx = child_ctx.clone();
                            if child_kind == "paragraph" {
                                if direct_para_seen {
                                    step_ctx.checked = false;
                                }
                                direct_para_seen = true;
                            }
                            walk_comment_block(child, &step_ctx, blocks, had_unsupported);
                        }
                    }
                }
                _ => {
                    blocks.push(RichBlock {
                        style: child_ctx.block_style(child_ctx.quote_indent),
                        runs: Vec::new(),
                    });
                }
            }
        }
        "paragraph" => {
            let attrs = node.get("attrs");
            let raw_indent = json_int(attrs.and_then(|a| a.get("indent"))).unwrap_or(0);
            if raw_indent < 0 || raw_indent > MAX_INDENT as i64 {
                *had_unsupported = true;
            }
            let indent = if raw_indent > 0 {
                raw_indent.clamp(0, MAX_INDENT as i64) as u8
            } else {
                ctx.quote_indent
            };
            if let Some(align) = attrs
                .and_then(|a| a.get("textAlign"))
                .and_then(Value::as_str)
                && align != "left"
            {
                *had_unsupported = true;
            }
            let runs = match content {
                Some(children) => parse_comment_inline_runs(children, had_unsupported),
                None => Vec::new(),
            };
            blocks.push(RichBlock {
                style: ctx.block_style(indent),
                runs,
            });
        }
        _ => {
            *had_unsupported = true;
            match content {
                Some(children) if !children.is_empty() => {
                    if matches!(kind, "heading" | "codeBlock")
                        || children.iter().all(is_inline_node)
                    {
                        let mut text = String::new();
                        collect_plain_inline_text(children, &mut text);
                        blocks.push(RichBlock {
                            style: RichBlockStyle::default(),
                            runs: if text.is_empty() {
                                Vec::new()
                            } else {
                                vec![RichRun {
                                    text,
                                    marks: RichMarks::default(),
                                }]
                            },
                        });
                    } else {
                        for child in children {
                            walk_comment_block_plain(child, blocks);
                        }
                    }
                }
                _ => {
                    blocks.push(RichBlock::default());
                }
            }
        }
    }
}

/// Parse a 0.1 TipTap `comment.body_json` into normalized [`RichText`] and
/// whether it held unsupported constructs (`heading`, `table`, `codeBlock`,
/// `callout`, `image`, `horizontalRule`, non-left `textAlign`, unknown
/// block/inline/mark types, etc.) whose formatting had to fall back to text.
pub fn parse_comment_rich_text(json: &str) -> (RichText, bool) {
    let trimmed = json.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return (RichText::default(), false);
    }
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return (RichText::plain(trimmed), false);
    };
    if v.as_object().is_some_and(|o| o.is_empty()) {
        return (RichText::default(), false);
    }
    let mut blocks = Vec::new();
    let mut had_unsupported = v.get("type").and_then(Value::as_str) != Some("doc");
    walk_comment_block(
        &v,
        &CommentBlockCtx::default(),
        &mut blocks,
        &mut had_unsupported,
    );
    (RichText { blocks }.normalized(), had_unsupported)
}

fn map_rich_entities(rich: &RichText, entry_ids: &HashSet<EntryId>) -> RichText {
    let has_entity = rich
        .blocks
        .iter()
        .any(|b| b.runs.iter().any(|r| r.marks.entity.is_some()));
    if !has_entity {
        return rich.clone();
    }
    let blocks = rich
        .blocks
        .iter()
        .map(|block| {
            let mut runs = Vec::with_capacity(block.runs.len());
            for run in &block.runs {
                let mut marks = run.marks.clone();
                if let Some(id) = marks.entity.as_deref() {
                    if let Ok(eid) = EntryId::parse(id)
                        && entry_ids.contains(&eid)
                    {
                        marks.entity = Some(eid.as_str().to_owned());
                    } else {
                        marks.entity = None;
                        marks.entity_manual = false;
                    }
                }
                push_run(&mut runs, &run.text, &marks);
            }
            RichBlock {
                style: block.style.clone(),
                runs,
            }
        })
        .collect();
    RichText { blocks }.normalized()
}

/// Write preserved 0.1 rich comment bodies onto format-5 `BookDocV3`, mapping
/// legacy entity IDs against the book's entries and merging non-overlapping
/// auto-detected links from the already-written `linked_body`.
pub(crate) fn apply_rich_comments(
    txn: &mut BookTxnV3<'_>,
    rich_comments: &BTreeMap<CommentId, RichText>,
) -> Result<()> {
    if rich_comments.is_empty() {
        return Ok(());
    }
    let view = txn.view();
    let entry_ids: HashSet<EntryId> = view.entries_raw().into_iter().map(|e| e.id).collect();
    let mut updates: Vec<(&CommentId, RichText)> = Vec::with_capacity(rich_comments.len());
    for (cid, raw_rich) in rich_comments {
        let Some(existing) = view.comment_body_raw(cid) else {
            continue;
        };
        let mapped = map_rich_entities(raw_rich, &entry_ids);
        let merged = if existing.text == mapped.plain_text() && !existing.links.is_empty() {
            mapped.merge_links(&existing.links)
        } else {
            mapped
        };
        if view.comment_body_rich_raw(cid).as_ref() == Some(&merged) {
            continue;
        }
        updates.push((cid, merged));
    }
    for (cid, rich) in updates {
        txn.comment(cid)?.rich_body(&rich)?;
    }
    Ok(())
}

/// Order key/value rows the way their owner's projection lists them.
fn kv_ordered(rows: Vec<&KvRow>, projection: &str, notes: &mut Notes) -> Vec<KvEntry> {
    let listed: Vec<(String, String)> = serde_json::from_str::<Value>(projection)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|e| {
            Some((
                e.get("key")?.as_str()?.to_string(),
                e.get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ))
        })
        .collect();
    let mut left: Vec<&KvRow> = rows;
    let mut ordered: Vec<&KvRow> = Vec::new();
    for (k, v) in &listed {
        let at = left
            .iter()
            .position(|r| &r.key == k && &r.value == v)
            .or_else(|| left.iter().position(|r| &r.key == k));
        if let Some(i) = at {
            ordered.push(left.remove(i));
        }
    }
    if !left.is_empty() && !listed.is_empty() {
        notes.add("kv-order-not-in-projection");
    }
    left.sort_by(|a, b| a.id.cmp(&b.id));
    ordered.extend(left);
    let keys = ranks(ordered.len());
    ordered
        .into_iter()
        .zip(keys)
        .filter_map(|(r, pos)| {
            Some(KvEntry {
                id: KvEntryId::parse(&r.id).ok()?,
                key: r.key.clone(),
                value: r.value.clone(),
                pos: Some(pos),
            })
        })
        .collect()
}

/// The key/value rows of one owner and namespace.
fn kv_rows<'r>(rows: &'r BookRows, owner_kind: &str, owner: &str, ns: &str) -> Vec<&'r KvRow> {
    rows.kv
        .iter()
        .filter(|k| k.owner_kind == owner_kind && k.owner_id == owner && k.namespace == ns)
        .collect()
}

/// One owner's key/value list exactly as [`write`] writes it (the snapshot
/// history replay puts it back after the historical lists, `meta.rs`).
pub(crate) fn kv_list(
    rows: &BookRows,
    owner_kind: &str,
    owner: &str,
    ns: &str,
    projection: &str,
) -> Vec<KvEntry> {
    kv_ordered(
        kv_rows(rows, owner_kind, owner, ns),
        projection,
        &mut Notes::default(),
    )
}

fn entity(kind: &str, id: &str, comments: &HashMap<String, CommentId>) -> EntityRef {
    let kind = legacy::entity_kind(kind);
    let id = match (&kind, comments.get(id)) {
        (EntityKind::Comment, Some(new)) => new.as_str().to_string(),
        _ => id.to_string(),
    };
    EntityRef::new(kind, id)
}

/// Build a tree (idea groups, material folders) parent first; a node whose
/// parent is missing or part of a cycle goes to the root, as 0.1 shows it.
fn tree_order(rows: &[TreeRow], notes: &mut Notes, what: &str) -> Vec<(TreeRow, Option<String>)> {
    let ids: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut placed: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut pending: Vec<&TreeRow> = rows.iter().collect();
    loop {
        let before = pending.len();
        pending.retain(|r| {
            let parent = r.parent.as_deref().filter(|p| ids.contains(p));
            if parent.is_none_or(|p| placed.contains(p)) {
                placed.insert(r.id.clone());
                out.push(((*r).clone(), parent.map(str::to_string)));
                false
            } else {
                true
            }
        });
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }
    for r in pending {
        notes.add(format!("{what}-cycle-to-root"));
        out.push((r.clone(), None));
    }
    for r in rows {
        if r.parent.as_deref().is_some_and(|p| !ids.contains(p)) {
            notes.add(format!("{what}-missing-parent-to-root"));
        }
    }
    out
}

/// Write one book. Returns the original JSON of bodies kept as plain text.
pub fn write(txn: &mut BookTxn<'_>, inp: &Inputs<'_>, notes: &mut Notes) -> Result<Originals> {
    Ok(write_catalog(txn, inp, notes)?.originals)
}

pub(crate) fn write_catalog(
    txn: &mut BookTxn<'_>,
    inp: &Inputs<'_>,
    notes: &mut Notes,
) -> Result<WriteOutput> {
    let r = inp.rows;
    let mut originals: Originals = Vec::new();
    let mut rich_comments: BTreeMap<CommentId, RichText> = BTreeMap::new();
    let book = inp.book;
    let new_comment_ids: HashMap<String, CommentId> = inp
        .projected
        .iter()
        .map(|(old, (new, ..))| (old.clone(), new.clone()))
        .collect();
    let block = |old: Option<&str>| -> Option<BlockId> {
        let old = old.filter(|s| !s.is_empty())?;
        match (inp.span)(old) {
            Some(s) => s.first.or_else(|| BlockId::parse(old).ok()),
            None => BlockId::parse(old).ok(),
        }
    };

    // The book.
    let kv_of = |owner_kind: &str, owner: &str, ns: &str| kv_rows(r, owner_kind, owner, ns);
    {
        let m = txn.meta();
        m.name(&inp.project.name)?
            .summary(&inp.project.summary)?
            .created_at(parse_iso(&inp.project.created_at))?
            .deleted_at(parse_opt(inp.project.deleted_at.as_deref()))?;
        if let Some(s) = inp.settings {
            if s.word_target.is_some() {
                m.word_target(s.word_target)?;
            }
            if s.daily_word_target.is_some() {
                m.daily_word_target(s.daily_word_target)?;
            }
        }
        for e in kv_ordered(
            kv_of("project", &inp.project.id, "storyline-template"),
            &r.project_template_kv_json,
            notes,
        ) {
            m.put_storyline_template_field(&e)?;
        }
    }
    for e in kv_ordered(
        kv_of("project", &inp.project.id, "facts"),
        &r.project_kv_json,
        notes,
    ) {
        txn.put_fact(&e)?;
    }

    // Idea groups, then material folders.
    for (g, parent) in tree_order(&r.groups, notes, "drift-group") {
        let trees = txn.drift_groups();
        trees.create(&g.id, parent.as_deref(), &g.name)?;
        if g.color.is_some() {
            trees.set_color(&g.id, g.color.as_deref())?;
        }
    }
    for (f, parent) in tree_order(&r.folders, notes, "material-folder") {
        txn.material_folders()
            .create(&f.id, parent.as_deref(), &f.name)?;
    }

    // Storylines.
    let storyline_pos = ranks(r.storylines.len());
    for (s, pos) in r.storylines.iter().zip(&storyline_pos) {
        let Some(sid) = id(StorylineId::parse, &s.id) else {
            notes.add("invalid-id");
            continue;
        };
        let w = txn.storyline(&sid)?;
        w.name(&s.name)?
            .color(&s.color)?
            .summary(&s.summary)?
            .pos(pos)?
            .chapter_template(Some(s.template.as_str()).filter(|t| !t.is_empty() && *t != "{}"))?
            .deleted_at(parse_opt(s.deleted_at.as_deref()))?;
        let projection = r
            .storyline_kv_json
            .get(&s.id)
            .map(String::as_str)
            .unwrap_or("[]");
        for e in kv_ordered(kv_of("storyline", &s.id, "facts"), projection, notes) {
            w.put_fact(&e)?;
        }
    }

    // Chapters and ideas.
    let primary: HashMap<&str, &str> = r
        .links
        .iter()
        .filter(|l| l.primary)
        .map(|l| (l.node.as_str(), l.storyline.as_str()))
        .collect();
    for n in &r.nodes {
        let Some(nid) = id(NodeId::parse, &n.id) else {
            notes.add("invalid-id");
            continue;
        };
        let kind = NodeKind::parse(&n.kind);
        let w = txn.node(&nid)?;
        w.kind(&kind)?
            .title(&n.title)?
            .summary(&n.summary)?
            .status(&NodeStatus::parse(&n.status))?
            .x(n.x)?
            .y(n.y)?
            .narrative_order(n.narrative_order)?
            .created_at(parse_iso(&n.created_at))?
            .deleted_at(parse_opt(n.deleted_at.as_deref()))?;
        if kind == NodeKind::Chapter {
            w.book_order(n.book_order)?;
            if n.group.is_some() {
                notes.add("chapter-in-group-dropped");
            }
        } else {
            if n.book_order.is_some() {
                notes.add("idea-book-order-dropped");
            }
            w.group(
                n.group
                    .as_deref()
                    .and_then(|g| DriftGroupId::parse(g).ok())
                    .as_ref(),
            )?;
        }
        for l in r.links.iter().filter(|l| l.node == n.id) {
            if let Some(s) = id(StorylineId::parse, &l.storyline) {
                w.add_storyline(&s)?;
            }
        }
        if let Some(p) = primary
            .get(n.id.as_str())
            .and_then(|s| StorylineId::parse(s).ok())
        {
            w.primary_storyline(Some(&p))?;
        }
    }

    // Acts and time pins.
    for a in &r.acts {
        let Some(aid) = id(ActId::parse, &a.id) else {
            continue;
        };
        notes.add("act-became-pin");
        txn.act(&aid)?
            .name(&a.name)?
            .color(a.color.as_deref())?
            .start_order(a.start_order)?
            .drift(
                a.drift
                    .as_deref()
                    .and_then(|d| NodeId::parse(d).ok())
                    .as_ref(),
            )?;
    }
    for t in &r.time_pins {
        let Some(tid) = id(TimePinId::parse, &t.id) else {
            continue;
        };
        txn.time_pin(&tid)?
            .narrative_order(t.narrative_order)?
            .label(&t.label)?
            .drift(
                t.drift
                    .as_deref()
                    .and_then(|d| NodeId::parse(d).ok())
                    .as_ref(),
            )?;
    }

    // Categories and elements.
    for c in &r.categories {
        let Some(cid) = id(CategoryId::parse, &c.id) else {
            continue;
        };
        let w = txn.category(&cid)?;
        w.name(&c.name)?
            .color(&c.color)?
            .layout(&CategoryLayout::parse(&c.layout))?
            .grid_x(c.grid_x)?
            .grid_y(c.grid_y)?
            .element_template(
                c.template_json
                    .as_deref()
                    .filter(|t| !t.is_empty() && *t != "{}"),
            )?
            .deleted_at(parse_opt(c.deleted_at.as_deref()))?;
        for e in kv_ordered(
            kv_of("element-category", &c.id, "element-template"),
            &c.template_kv_json,
            notes,
        ) {
            w.put_template_field(&e)?;
        }
    }
    let pins = inp.settings.map(|s| &s.element_pins);
    for e in &r.elements {
        let Some(eid) = id(ElementId::parse, &e.id) else {
            continue;
        };
        let w = txn.element(&eid)?;
        w.name(&e.name)?
            .summary(&e.summary)?
            .category(
                e.category
                    .as_deref()
                    .and_then(|c| CategoryId::parse(c).ok())
                    .as_ref(),
            )?
            .group_name(e.group_name.as_deref())?
            .portrait(
                e.portrait
                    .as_deref()
                    .and_then(|a| AssetId::parse(a).ok())
                    .as_ref(),
            )?
            .created_at(parse_iso(&e.created_at))?
            .deleted_at(parse_opt(e.deleted_at.as_deref()))?;
        let aliases: Vec<String> = serde_json::from_str(&e.aliases_json).unwrap_or_default();
        for a in aliases {
            w.add_alias(&a)?;
        }
        for f in kv_ordered(kv_of("element", &e.id, "facts"), &e.kv_json, notes) {
            w.put_fact(&f)?;
        }
        if let Some(p) = pins.and_then(|p| p.get(&e.id)) {
            w.relate_pin(Some(*p))?;
        }
    }

    // Keep the source-only fields in the receipt. The temporary replay
    // catalog holds only the relation definitions and pairs we can port.
    let generic = generic_relation_type_id(book);
    let colors = inp.settings.map(|s| &s.relation_type_colors);
    let mut keep_types = HashSet::new();
    let mut built_in_types = HashSet::new();
    for t in &r.relation_types {
        let raw_kinds = |side: &str| -> Vec<&str> {
            r.endpoints
                .iter()
                .filter(|e| e.relation_type == t.id && e.side == side)
                .map(|e| e.kind.as_str())
                .collect()
        };
        for (field, value) in [
            ("source_role", serde_json::json!(t.source_role)),
            ("locked", serde_json::json!(t.locked)),
            ("target_role", serde_json::json!(t.target_role)),
            (
                "color",
                serde_json::json!(colors.and_then(|c| c.get(&t.id))),
            ),
            ("source_kinds", serde_json::json!(raw_kinds("source"))),
            ("target_kinds", serde_json::json!(raw_kinds("target"))),
        ] {
            originals.push(("relation_types", t.id.clone(), field, value.to_string()));
        }
        if t.id == generic.as_str() || t.system_key.as_deref() == Some("generic-association") {
            notes.add("built-in-relation-type-dropped");
            built_in_types.insert(t.id.as_str());
            continue;
        }
        let Some(tid) = id(RelationTypeId::parse, &t.id) else {
            continue;
        };
        keep_types.insert(tid.clone());
        txn.relation_type(&tid)?
            .name(&t.name)?
            .description(&t.description)?
            .orientation(&RelationOrientation::parse(&t.orientation))?;
    }
    let materials: HashMap<_, _> = r
        .materials
        .iter()
        .map(|m| (m.id.as_str(), MaterialKind::parse(&m.kind)))
        .collect();
    let comment_kinds: HashMap<_, _> = r
        .comments
        .iter()
        .map(|c| (c.id.as_str(), c.kind.as_str()))
        .collect();
    let excluded = |kind: &str, id: &str| match legacy::entity_kind(kind) {
        EntityKind::Material => match materials.get(id) {
            Some(MaterialKind::Text) | None => None,
            Some(MaterialKind::Image) => Some("relation-image-end-dropped"),
            Some(MaterialKind::Pdf) => Some("relation-pdf-end-dropped"),
            Some(_) => Some("relation-other-end-dropped"),
        },
        EntityKind::Comment if comment_kinds.get(id) == Some(&"todo") => {
            Some("relation-todo-end-dropped")
        }
        EntityKind::Comment => Some("relation-comment-end-dropped"),
        EntityKind::Patch => Some("relation-patch-end-dropped"),
        _ => None,
    };
    for rel in &r.relations {
        let built_in = rel.relation_type == generic.as_str()
            || built_in_types.contains(rel.relation_type.as_str());
        let from = entity(&rel.from_kind, &rel.from_id, &new_comment_ids);
        let to = entity(&rel.to_kind, &rel.to_id, &new_comment_ids);
        let invalid_association = || {
            if !built_in {
                // An author's relation with nothing at one end, or the same
                // thing at both, has no row to go into: dropped, the pair
                // kept below (an end in Recently Deleted is still there).
                let has_row = |kind: &str, id: &str| match legacy::entity_kind(kind) {
                    EntityKind::Node => r.nodes.iter().any(|x| x.id == id),
                    EntityKind::Element => r.elements.iter().any(|x| x.id == id),
                    EntityKind::Category => r.categories.iter().any(|x| x.id == id),
                    EntityKind::Storyline => r.storylines.iter().any(|x| x.id == id),
                    EntityKind::Material => materials.contains_key(id),
                    _ => false,
                };
                return if from == to {
                    Some("relation-self-end-dropped")
                } else if !has_row(&rel.from_kind, &rel.from_id)
                    || !has_row(&rel.to_kind, &rel.to_id)
                {
                    Some("relation-missing-entry-dropped")
                } else {
                    None
                };
            }
            // Structural entries are already in the replay catalog. Text
            // notes are written later, so check the source material rows.
            let view = txn.view();
            let exists = |side: &EntityRef| match side.kind {
                EntityKind::Material => {
                    materials.get(side.id.as_str()) == Some(&MaterialKind::Text)
                }
                _ => view.entity_exists(side),
            };
            if from == to {
                Some("relation-self-end-dropped")
            } else if !exists(&from) || !exists(&to) {
                Some("relation-missing-entry-dropped")
            } else {
                None
            }
        };
        // Keep the established counts for retired endpoints, then
        // quarantine an invalid pair under the old built-in type.
        let dropped = excluded(&rel.from_kind, &rel.from_id)
            .or_else(|| excluded(&rel.to_kind, &rel.to_id))
            .or_else(invalid_association);
        let end = |kind: &str, id: &str| serde_json::json!({ "kind": kind, "id": id });
        let raw_pair = || {
            serde_json::json!({
                "relationType": rel.relation_type,
                "from": end(&rel.from_kind, &rel.from_id),
                "to": end(&rel.to_kind, &rel.to_id),
                "createdAt": rel.created_at,
            })
        };
        if let Some(code) = dropped {
            notes.add(code);
            let mut raw = raw_pair();
            raw["reason"] = code.into();
            originals.push(("relations", rel.id.clone(), "dropped", raw.to_string()));
            continue;
        }
        let tid = if built_in {
            notes.add("built-in-relation-kept");
            originals.push((
                "relations",
                rel.id.clone(),
                "source-association",
                raw_pair().to_string(),
            ));
            // The replay catalog's built-in id tags these pairs for the
            // shared adapter, which places them under an ordinary type.
            generic.clone()
        } else {
            let Some(tid) = id(RelationTypeId::parse, &rel.relation_type) else {
                continue;
            };
            if !keep_types.contains(&tid) {
                continue;
            }
            tid
        };
        let Some(rid) = id(RelationId::parse, &rel.id) else {
            continue;
        };
        txn.relation(&rid)?
            .ends(&from, &to)?
            .relation_type(&tid)?
            .created_at(parse_iso(&rel.created_at))?;
    }

    // Plot grids: rows and columns keep their 0.1 position keys.
    for d in &r.plot_docs {
        let Some(chapter) = id(NodeId::parse, &d.node) else {
            continue;
        };
        let w = txn.plot_grid(&chapter)?;
        w.cell_w(d.cell_w)?.cell_h(d.cell_h)?;
        let mut lines = |list: &[crate::legacy::PlotLineRow], row: bool| -> Result<()> {
            let mine: Vec<_> = list.iter().filter(|l| l.document == d.id).collect();
            let valid = mine.iter().all(|l| PosKey::parse(&l.pos).is_ok());
            let fresh = if valid {
                Vec::new()
            } else {
                notes.add("plot-grid-position-key-regenerated");
                let mut sorted = mine.clone();
                sorted.sort_by(|a, b| (a.pos.as_bytes(), &a.id).cmp(&(b.pos.as_bytes(), &b.id)));
                sorted
                    .iter()
                    .zip(ranks(sorted.len()))
                    .map(|(l, k)| (l.id.clone(), k))
                    .collect()
            };
            let fresh: HashMap<String, PosKey> = fresh.into_iter().collect();
            for l in mine {
                let pos = fresh
                    .get(&l.id)
                    .map(|k| k.as_str().to_string())
                    .unwrap_or(l.pos.clone());
                if row {
                    if let Some(rid) = id(PlotRowId::parse, &l.id) {
                        w.row(&rid, &pos, &l.label)?;
                    }
                } else if let Some(cid) = id(PlotColId::parse, &l.id) {
                    w.col(&cid, &pos, &l.label)?;
                }
            }
            Ok(())
        };
        lines(&r.plot_rows, true)?;
        lines(&r.plot_cols, false)?;
        for c in r.plot_cells.iter().filter(|c| c.document == d.id) {
            if let (Some(row), Some(col)) =
                (id(PlotRowId::parse, &c.row), id(PlotColId::parse, &c.col))
            {
                w.cell(&row, &col, Some(&c.value))?;
            }
        }
    }

    // Comments and TODOs.
    let mut conversations: HashMap<&str, String> = HashMap::new();
    for a in &r.comment_actions {
        if legacy::comment_action_survives(&a.kind) {
            let conv = serde_json::from_str::<Value>(&a.payload_json)
                .ok()
                .and_then(|v| {
                    v.get("conversationId")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            match conv {
                Some(c) => {
                    conversations.insert(a.comment.as_str(), c);
                }
                None => notes.add("agent-task-action-without-conversation"),
            }
        } else {
            notes.add(format!("comment-action-dropped:{}", a.kind));
        }
    }
    for c in &r.comments {
        let anchor = anchors::parse_anchor(&c.anchor_json);
        let target = match (c.target_kind.as_deref(), c.target_id.as_deref()) {
            (Some(k), Some(i)) if !i.is_empty() => Some(entity(k, i, &new_comment_ids)),
            _ => None,
        };
        let (cid_opt, w) = match inp.projected.get(&c.id) {
            Some((_, kind, doc, b)) => (None, txn.projected_todo(kind, doc, b)?.1),
            None => {
                let Some(cid) = id(CommentId::parse, &c.id) else {
                    continue;
                };
                let w = txn.comment(&cid)?;
                w.kind(&CommentKind::parse(&c.kind))?
                    .target(target.as_ref())?
                    .target_block(block(c.target_block_id.as_deref()).as_ref())?;
                (Some(cid), w)
            }
        };
        let (rich_body, had_unsupported) = parse_comment_rich_text(&c.body_json);
        let body = rich_body.plain_text();
        if had_unsupported || (cid_opt.is_none() && rich_body.has_formatting()) {
            notes.add("comment-body-formatting-kept-as-text");
            originals.push(("comments", c.id.clone(), "body", c.body_json.clone()));
        }
        if let Some(cid) = cid_opt {
            let has_entity_links = rich_body
                .blocks
                .iter()
                .any(|b| b.runs.iter().any(|r| r.marks.entity.is_some()));
            if rich_body.has_formatting() || has_entity_links {
                rich_comments.insert(cid, rich_body);
            }
        }
        let mut status = legacy::comment_status(&c.status);
        let mut resolved_at = parse_opt(c.resolved_at.as_deref());
        // A checklist item's comment is the line's shadow: the tick wins.
        if let Some(tick) = inp.task_ticks.get(&c.id) {
            let want = if *tick {
                CommentStatus::Resolved
            } else {
                CommentStatus::Open
            };
            if want != status {
                notes.add("task-status-follows-tick");
                if want == CommentStatus::Open {
                    resolved_at = None;
                } else if resolved_at.is_none() {
                    resolved_at = parse_opt(Some(c.updated_at.as_str()));
                }
                status = want;
            }
        }
        if c.status == "converted" {
            notes.add("comment-status-converted");
        }
        if c.source == "copilot" || c.author_kind == "copilot" {
            notes.add("comment-copilot-values");
        }
        // Kept in the source replay; a format-5 comment has none (§7).
        if c.priority.as_deref().is_some_and(|p| !p.is_empty()) {
            notes.add("comment-priority-dropped");
        }
        w.author_kind(&legacy::comment_author_kind(&c.author_kind))?
            .author(c.author_id.as_deref())?
            .author_name(c.author_name.as_deref())?
            .status(&status)?
            .priority(c.priority.as_deref().map(CommentPriority::parse).as_ref())?
            .source(&legacy::comment_source(&c.source))?
            .metadata(c.metadata_json.as_deref())?
            .quote(anchor.quote().as_deref())?
            .agent_conversation(conversations.get(c.id.as_str()).map(String::as_str))?
            .resolved_at(resolved_at)?
            .created_at(parse_iso(&c.created_at))?
            .updated_at(parse_iso(&c.updated_at))?
            .body(&body)?;
        let snaps = anchor.snapshots();
        if !snaps.is_empty() {
            w.snapshots(&snaps)?;
        }
        if anchor.region.is_some() {
            w.region(anchor.region.as_ref())?;
        }
        if let Some(a) = inp.anchors.get(&c.id) {
            w.anchor(Some(a))?;
        }
    }
    for tl in inp.unlinked_tasks {
        let (_, w) = txn.projected_todo(&ProjectionKind::NoteTask, &tl.v2_doc, &tl.block)?;
        let ts = parse_iso(&tl.updated_at);
        let (status, resolved_at) = if tl.checked {
            (CommentStatus::Resolved, ts.or(Some(dr_model::Timestamp(0))))
        } else {
            (CommentStatus::Open, None)
        };
        w.author_kind(&CommentAuthorKind::User)?
            .source(&CommentSource::Manual)?
            .status(&status)?
            .metadata(Some(r#"{"kind":"note-task"}"#))?
            .resolved_at(resolved_at)?
            .created_at(ts)?
            .updated_at(ts)?
            .body(&tl.text)?;
    }

    // Patches.
    let mut by_element: BTreeMap<&str, Vec<&crate::legacy::PatchRow>> = BTreeMap::new();
    for p in &r.patches {
        by_element.entry(p.element.as_str()).or_default().push(p);
    }
    for list in by_element.values() {
        for (p, pos) in list.iter().zip(ranks(list.len())) {
            let (Some(pid), Some(eid)) =
                (id(PatchId::parse, &p.id), id(ElementId::parse, &p.element))
            else {
                continue;
            };
            let (body, rich) = plain_text(&p.content_json);
            if rich {
                notes.add("patch-body-formatting-kept-as-text");
                originals.push(("patches", p.id.clone(), "body", p.content_json.clone()));
            }
            let source_node = p.source_node.as_deref().and_then(|n| NodeId::parse(n).ok());
            let w = txn.patch(&pid)?;
            w.element(&eid)?
                .source_node(source_node.as_ref())?
                .source_block(
                    block(p.source_block.as_deref())
                        .filter(|_| source_node.is_some())
                        .as_ref(),
                )?
                .source_text(p.source_text.as_deref())?
                .invalidated_at(parse_opt(p.invalidated_at.as_deref()))?
                .title(p.title.as_deref())?
                .pos(&pos)?
                .body(&body)?;
            if let Some(a) = inp.anchors.get(&p.id) {
                w.anchor(Some(a))?;
            }
        }
    }

    // Materials and assets.
    for a in &r.assets {
        let Some(aid) = id(AssetId::parse, &a.id) else {
            continue;
        };
        txn.put_asset(&Asset {
            id: aid,
            name: String::new(),
            kind: AssetKind::parse(&a.kind),
            mime: a.mime.clone(),
            size: a.size,
            sha256: a.sha256.clone(),
            width: a.width,
            height: a.height,
            created_at: parse_iso(&a.created_at),
            folder: None,
            pos: None,
            deleted_at: None,
            trashed_with: None,
        })?;
    }
    let element_names: HashMap<&str, &str> = r
        .elements
        .iter()
        .map(|e| (e.id.as_str(), e.name.as_str()))
        .collect();
    for (m, pos) in r.materials.iter().zip(ranks(r.materials.len())) {
        let Some(mid) = id(MaterialId::parse, &m.id) else {
            continue;
        };
        let kind = MaterialKind::parse(&m.kind);
        if !kind.is_known() {
            notes.add(format!("material-kind:{}", m.kind));
        }
        if let Some(prov) = m
            .provenance_json
            .as_deref()
            .filter(|p| !p.trim().is_empty())
        {
            originals.push(("materials", m.id.clone(), "provenance", prov.to_string()));
        }
        let mut description_text = None;
        let w = txn.material(&mid)?;
        w.title(&m.title)?
            .kind(&kind)?
            .asset(
                m.asset
                    .as_deref()
                    .and_then(|a| AssetId::parse(a).ok())
                    .as_ref(),
            )?
            .folder(
                m.folder
                    .as_deref()
                    .and_then(|f| MaterialFolderId::parse(f).ok())
                    .as_ref(),
            )?
            .pos(&pos)?
            .task_todos(m.task_todos)?
            .provenance(m.provenance_json.as_deref())?;
        if let Some(notes_json) = m.notes_json.as_deref().filter(|n| !n.trim().is_empty()) {
            let (text, rich) = plain_text(notes_json);
            if rich {
                notes.add("material-description-formatting-kept-as-text");
            }
            originals.push((
                "materials",
                m.id.clone(),
                "description",
                notes_json.to_string(),
            ));
            w.description(&text)?;
            if !text.trim().is_empty() {
                description_text = Some(text);
            }
        }
        let can_attach_comment =
            kind == MaterialKind::Text || material_has_imported_asset(m, &r.assets);
        if can_attach_comment {
            let ts = parse_iso(&m.updated_at).unwrap_or(dr_model::Timestamp(inp.import_ts));
            let mat_target = EntityRef::new(EntityKind::Material, &m.id);
            let mut write_material_comment = |slot: &str, body: &str| -> Result<()> {
                let cid = material_comment_id(book, &m.id, slot);
                txn.comment(&cid)?
                    .kind(&CommentKind::Note)?
                    .target(Some(&mat_target))?
                    .author_kind(&CommentAuthorKind::User)?
                    .source(&CommentSource::Manual)?
                    .status(&CommentStatus::Resolved)?
                    .metadata(Some(MATERIAL_COMMENT_METADATA))?
                    .resolved_at(Some(ts))?
                    .created_at(Some(ts))?
                    .updated_at(Some(ts))?
                    .body(body)?;
                Ok(())
            };
            if let Some(desc) = &description_text {
                write_material_comment("description", desc)?;
            }
            if let Some(prov_body) = m.provenance_json.as_deref().and_then(|p| {
                format_material_provenance(inp.words, p, &|eid| element_names.get(eid).copied())
            }) {
                write_material_comment("provenance", &prov_body)?;
            }
        }
    }

    // Project Memory and writing days.
    for m in &r.memory {
        let Some(mid) = id(MemoryId::parse, &m.id) else {
            continue;
        };
        let target = match (m.target_kind.as_deref(), m.target_id.as_deref()) {
            (Some(k), Some(i)) if !i.is_empty() => Some(entity(k, i, &new_comment_ids)),
            _ => None,
        };
        txn.memory(&mid)?
            .kind(&MemoryKind::parse(&m.kind))?
            .body(&m.body)?
            .target(target.as_ref())?
            .target_block(block(m.target_block.as_deref()).as_ref())?
            .source(&MemorySource::parse(&m.source))?
            .origin_ref(m.origin_ref.as_deref())?
            .status(&MemoryStatus::parse(&m.status))?
            .supersedes(
                m.supersedes
                    .as_deref()
                    .and_then(|s| MemoryId::parse(s).ok())
                    .as_ref(),
            )?
            .deleted_at(parse_opt(m.deleted_at.as_deref()))?;
    }
    for d in &r.writing_days {
        match (DeviceKey::parse(&d.device_key), Day::parse(&d.day)) {
            (Ok(dev), Some(day)) => txn.writing_day(&dev, &day, d.words)?,
            _ => notes.add("writing-day-invalid"),
        }
    }
    Ok(WriteOutput {
        originals,
        rich_comments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_of_editor_bodies() {
        let (t, rich) = plain_text(
            r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"一"},{"type":"hardBreak"},{"type":"text","text":"二"}]},{"type":"paragraph"}]}"#,
        );
        assert_eq!(t, "一\n二\n");
        assert!(!rich);
        let (t, rich) = plain_text(
            r#"{"type":"doc","content":[{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"x","marks":[{"type":"bold"}]}]}]}]}]}"#,
        );
        assert_eq!(t, "x");
        assert!(rich);
        assert_eq!(plain_text("{}").0, "");
    }

    #[test]
    fn parse_comment_rich_text_preserves_supported_blocks_marks_and_breaks() {
        let json = serde_json::json!({
            "type": "doc",
            "content": [
                {
                    "type": "paragraph",
                    "content": [
                        {"type": "text", "text": "粗", "marks": [{"type": "bold"}]},
                        {"type": "text", "text": "斜", "marks": [{"type": "italic"}, {"type": "underline"}]},
                        {"type": "text", "text": "删", "marks": [{"type": "strike"}, {"type": "code"}]},
                        {"type": "text", "text": "黄", "marks": [{"type": "highlight", "attrs": {"color": "yellow"}}]},
                        {"type": "text", "text": "默", "marks": [{"type": "highlight"}]},
                        {"type": "text", "text": "链", "marks": [{"type": "link", "attrs": {"href": "https://example.com"}}]},
                        {"type": "hardBreak"},
                        {"type": "text", "text": "角色", "marks": [{"type": "entityLink", "attrs": {"targetKind": "element", "targetId": "e1", "manual": true}}]}
                    ]
                },
                {
                    "type": "blockquote",
                    "content": [
                        {"type": "paragraph", "content": [{"type": "text", "text": "引用"}]}
                    ]
                },
                {
                    "type": "bulletList",
                    "content": [{
                        "type": "listItem",
                        "content": [
                            {"type": "paragraph", "content": [{"type": "text", "text": "外层"}]},
                            {
                                "type": "orderedList",
                                "attrs": {"start": 1},
                                "content": [{
                                    "type": "listItem",
                                    "content": [
                                        {"type": "paragraph", "content": [{"type": "text", "text": "内层"}]}
                                    ]
                                }]
                            }
                        ]
                    }]
                },
                {
                    "type": "taskList",
                    "content": [
                        {
                            "type": "taskItem",
                            "attrs": {"checked": true},
                            "content": [{"type": "paragraph", "content": [{"type": "text", "text": "已完成"}]}]
                        },
                        {
                            "type": "taskItem",
                            "attrs": {"checked": false},
                            "content": [{"type": "paragraph", "content": [{"type": "text", "text": "未完成"}]}]
                        }
                    ]
                }
            ]
        })
        .to_string();

        let (rich, had_unsupported) = parse_comment_rich_text(&json);
        assert!(!had_unsupported);
        assert!(rich.has_formatting());
        assert_eq!(rich.blocks.len(), 6);

        assert_eq!(rich.blocks[0].runs.len(), 8);
        assert!(rich.blocks[0].runs[0].marks.bold);
        assert!(rich.blocks[0].runs[1].marks.italic && rich.blocks[0].runs[1].marks.underline);
        assert!(rich.blocks[0].runs[2].marks.strike && rich.blocks[0].runs[2].marks.code);
        assert_eq!(
            rich.blocks[0].runs[3].marks.highlight.as_deref(),
            Some("yellow")
        );
        assert_eq!(rich.blocks[0].runs[4].marks.highlight.as_deref(), Some(""));
        assert_eq!(
            rich.blocks[0].runs[5].marks.link.as_deref(),
            Some("https://example.com")
        );
        assert_eq!(rich.blocks[0].runs[6].text, "\u{2028}");
        assert_eq!(rich.blocks[0].runs[7].marks.entity.as_deref(), Some("e1"));
        assert!(rich.blocks[0].runs[7].marks.entity_manual);

        assert!(rich.blocks[1].style.quote);
        assert_eq!(rich.blocks[1].runs[0].text, "引用");

        assert_eq!(rich.blocks[2].style.list, Some(RichListKind::Bullet));
        assert_eq!(rich.blocks[2].style.list_level, 0);
        assert_eq!(rich.blocks[3].style.list, Some(RichListKind::Ordered));
        assert_eq!(rich.blocks[3].style.list_level, 1);

        assert_eq!(rich.blocks[4].style.list, Some(RichListKind::Task));
        assert!(rich.blocks[4].style.checked);
        assert_eq!(rich.blocks[5].style.list, Some(RichListKind::Task));
        assert!(!rich.blocks[5].style.checked);
    }

    #[test]
    fn parse_comment_rich_text_flags_unsupported_constructs_and_keeps_text() {
        let code_and_bold = serde_json::json!({
            "type": "doc",
            "content": [
                {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "标题"}]},
                {"type": "paragraph", "content": [{"type": "text", "text": "重点", "marks": [{"type": "bold"}, {"type": "subscript"}]}]},
                {"type": "codeBlock", "content": [{"type": "text", "text": "let a = 1;\nlet b = 2;"}]},
                {"type": "table", "content": [
                    {"type": "tableRow", "content": [
                        {"type": "tableHeader", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "甲"}]}]},
                        {"type": "tableCell", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "乙"}]}]}
                    ]}
                ]},
                {"type": "horizontalRule"}
            ]
        })
        .to_string();

        let (rich, had_unsupported) = parse_comment_rich_text(&code_and_bold);
        assert!(had_unsupported);
        assert_eq!(
            rich.plain_text(),
            "标题\n重点\nlet a = 1;\nlet b = 2;\n甲\n乙\n"
        );
        assert!(rich.blocks[1].runs[0].marks.bold);

        let (plain, unsupported) = parse_comment_rich_text(
            r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"纯文本"}]}]}"#,
        );
        assert!(!unsupported);
        assert!(!plain.has_formatting());
        assert_eq!(plain.plain_text(), "纯文本");
    }

    #[test]
    fn apply_rich_comments_skips_rewrite_when_stored_rich_body_matches() {
        let book_id = BookId::new_v7();
        let mut doc =
            dr_doc::v3::BookDocV3::create(book_id, dr_doc::peer::random_device_peer()).unwrap();
        let cid = CommentId::new_v7();
        let (res, _) = doc.edit(dr_model::Origin::Import, |txn| {
            txn.comment(&cid)?
                .origin(&CommentOrigin::Manual)?
                .body("加粗段落")?;
            Ok(())
        });
        res.unwrap();

        let rich = RichText {
            blocks: vec![RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "加粗段落".into(),
                    marks: RichMarks {
                        bold: true,
                        ..Default::default()
                    },
                }],
            }],
        };
        let rich_comments = BTreeMap::from([(cid.clone(), rich.clone())]);

        let (first_res, first_commit) = doc.edit(dr_model::Origin::Import, |txn| {
            apply_rich_comments(txn, &rich_comments)
        });
        first_res.unwrap();
        assert!(first_commit.is_some());
        assert_eq!(doc.view().comment_body_rich_raw(&cid), Some(rich));

        let frontiers_after_first = doc.frontiers();
        let (second_res, second_commit) = doc.edit(dr_model::Origin::Import, |txn| {
            apply_rich_comments(txn, &rich_comments)
        });
        second_res.unwrap();
        assert!(second_commit.is_none());
        assert_eq!(doc.frontiers(), frontiers_after_first);
    }

    #[test]
    fn kv_lists_follow_their_projection() {
        let row = |id: &str, k: &str, v: &str| KvRow {
            id: id.into(),
            owner_kind: "element".into(),
            owner_id: "e".into(),
            namespace: "facts".into(),
            key: k.into(),
            value: v.into(),
        };
        let rows = [
            row("c", "年龄", "60"),
            row("a", "身份", "举人"),
            row("b", "年龄", "61"),
        ];
        let mut notes = Notes::default();
        let out = kv_ordered(
            rows.iter().collect(),
            r#"[{"key":"身份","value":"举人"},{"key":"年龄","value":"61"},{"key":"年龄","value":"60"}]"#,
            &mut notes,
        );
        let ids: Vec<&str> = out.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert!(out.windows(2).all(|w| w[0].pos < w[1].pos));
        assert!(notes.is_empty());
    }

    #[test]
    fn trees_put_orphans_and_cycles_at_the_root() {
        let t = |id: &str, parent: Option<&str>| TreeRow {
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_string),
            color: None,
            order: None,
            created_at: String::new(),
        };
        let rows = [
            t("child", Some("root")),
            t("root", None),
            t("x", Some("y")),
            t("y", Some("x")),
            t("lost", Some("gone")),
        ];
        let mut notes = Notes::default();
        let out = tree_order(&rows, &mut notes, "g");
        let pos = |id: &str| out.iter().position(|(r, _)| r.id == id).unwrap();
        assert!(pos("root") < pos("child"));
        assert_eq!(out[pos("lost")].1, None);
        assert_eq!(out[pos("x")].1, None);
        assert_eq!(notes.0["g-cycle-to-root"], 2);
        assert_eq!(notes.0["g-missing-parent-to-root"], 1);
    }
}
