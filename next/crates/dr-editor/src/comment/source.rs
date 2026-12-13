//! In-memory [`ProseSource`] for comment rich-text editing.
//!
//! Wraps [`gpui_prose::text::LoroSource`] on an isolated in-memory `LoroDoc`
//! with its own local undo stack, enforcing the comment formatting allow-list
//! on every write and providing lossless conversion to and from
//! [`dr_model::v3::RichText`].

use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;

use dr_model::kind::EntityKind;
use dr_model::prose::{EntityLink, MAX_INDENT};
use dr_model::rich_text::push_run;
use dr_model::v3::{RichBlock, RichBlockStyle, RichListKind, RichMarks, RichRun, RichText};
use gpui_prose::schema::{self, BODY, OBJECT, block, inline};
use gpui_prose::text::{
    Anchor, BlockAttrs, Edit, EditResult, LoroSource, MarkOverride, Marks, ProseSource, Resolved,
    SourceEvent, SourceParagraph,
};
use loro::{LoroDoc, LoroValue};

use crate::links::{link_kind, link_manual};

fn is_allowed_block_key(key: &str) -> bool {
    matches!(
        key,
        block::ID | block::QUOTE | block::LIST | block::LIST_LEVEL | block::CHECKED | block::INDENT
    )
}

fn is_allowed_inline_key(key: &str) -> bool {
    matches!(
        key,
        inline::BOLD
            | inline::ITALIC
            | inline::UNDERLINE
            | inline::STRIKE
            | inline::CODE
            | inline::HIGHLIGHT
            | inline::LINK
    ) || inline::entity_target(key).is_some_and(|id| !id.is_empty())
}

fn as_i64(value: &LoroValue) -> Option<i64> {
    match value {
        LoroValue::I64(n) => Some(*n),
        LoroValue::Double(d) if d.fract() == 0.0 && d.is_finite() => Some(*d as i64),
        _ => None,
    }
}

fn truthy(value: &LoroValue) -> bool {
    !matches!(value, LoroValue::Null | LoroValue::Bool(false))
}

enum BlockAttrAction {
    Ignore,
    Clear,
    Set(LoroValue),
}

fn sanitize_block_attr(key: &str, value: Option<LoroValue>) -> BlockAttrAction {
    if !is_allowed_block_key(key) {
        return BlockAttrAction::Ignore;
    }
    let clean = value.filter(|v| !v.is_null());
    match key {
        block::LIST => match clean {
            None => BlockAttrAction::Clear,
            Some(LoroValue::String(s)) if RichListKind::parse(s.as_str()).is_some() => {
                BlockAttrAction::Set(LoroValue::String(s))
            }
            Some(_) => BlockAttrAction::Ignore,
        },
        block::LIST_LEVEL | block::INDENT => match clean {
            None => BlockAttrAction::Clear,
            Some(v) => match as_i64(&v) {
                Some(n) => {
                    let level = n.clamp(0, i64::from(MAX_INDENT));
                    if level > 0 {
                        BlockAttrAction::Set(LoroValue::I64(level))
                    } else {
                        BlockAttrAction::Clear
                    }
                }
                None => BlockAttrAction::Ignore,
            },
        },
        block::QUOTE | block::CHECKED => match clean.filter(truthy) {
            Some(_) => BlockAttrAction::Set(LoroValue::Bool(true)),
            None => BlockAttrAction::Clear,
        },
        block::ID => match clean {
            Some(v) => BlockAttrAction::Set(v),
            None => BlockAttrAction::Clear,
        },
        _ => BlockAttrAction::Ignore,
    }
}

enum FilteredEdit<'a> {
    Replace {
        range: Range<usize>,
        text: Cow<'a, str>,
        overrides: Vec<MarkOverride>,
    },
    Delete {
        range: Range<usize>,
    },
    Split {
        at: usize,
    },
    SetBlockAttr {
        newline: usize,
        key: &'a str,
        value: Option<LoroValue>,
    },
    Mark {
        range: Range<usize>,
        key: &'a str,
        value: LoroValue,
    },
    Unmark {
        range: Range<usize>,
        key: &'a str,
    },
}

impl<'a> FilteredEdit<'a> {
    fn from_edit(edit: Edit<'a>) -> Option<Self> {
        match edit {
            Edit::Replace {
                range,
                text,
                overrides,
            } => {
                let text = if text.contains(OBJECT) {
                    Cow::Owned(text.chars().filter(|&c| c != OBJECT).collect())
                } else {
                    Cow::Borrowed(text)
                };
                let overrides: Vec<MarkOverride> = overrides
                    .iter()
                    .filter(|(k, _)| is_allowed_inline_key(k))
                    .cloned()
                    .collect();
                if range.is_empty() && text.is_empty() && overrides.is_empty() {
                    return None;
                }
                Some(Self::Replace {
                    range,
                    text,
                    overrides,
                })
            }
            Edit::Delete { range } => Some(Self::Delete { range }),
            Edit::Split { at } => Some(Self::Split { at }),
            Edit::SetBlockAttr {
                newline,
                key,
                value,
            } => {
                let value = match sanitize_block_attr(key, value) {
                    BlockAttrAction::Ignore => return None,
                    BlockAttrAction::Clear => None,
                    BlockAttrAction::Set(v) => Some(v),
                };
                Some(Self::SetBlockAttr {
                    newline,
                    key,
                    value,
                })
            }
            Edit::Mark { range, key, value } => {
                if !is_allowed_inline_key(key) {
                    return None;
                }
                Some(Self::Mark { range, key, value })
            }
            Edit::Unmark { range, key } => {
                if !is_allowed_inline_key(key) {
                    return None;
                }
                Some(Self::Unmark { range, key })
            }
        }
    }

    fn as_edit(&self) -> Edit<'_> {
        match self {
            Self::Replace {
                range,
                text,
                overrides,
            } => Edit::Replace {
                range: range.clone(),
                text: text.as_ref(),
                overrides: overrides.as_slice(),
            },
            Self::Delete { range } => Edit::Delete {
                range: range.clone(),
            },
            Self::Split { at } => Edit::Split { at: *at },
            Self::SetBlockAttr {
                newline,
                key,
                value,
            } => Edit::SetBlockAttr {
                newline: *newline,
                key,
                value: value.clone(),
            },
            Self::Mark { range, key, value } => Edit::Mark {
                range: range.clone(),
                key,
                value: value.clone(),
            },
            Self::Unmark { range, key } => Edit::Unmark {
                range: range.clone(),
                key,
            },
        }
    }
}

/// An isolated in-memory [`ProseSource`] for editing comment [`RichText`].
///
/// Every write passes through the comment allow-list: headings, horizontal
/// rules, code blocks, callouts, TODO links, embeds, and `\u{FFFC}` object
/// placeholders are stripped or ignored at the source boundary.
pub struct CommentSource {
    inner: LoroSource,
    disabled: bool,
}

impl CommentSource {
    pub fn empty() -> Self {
        Self::from_rich(&RichText::default())
    }

    pub fn from_plain(text: &str) -> Self {
        Self::from_rich(&RichText::plain(text))
    }

    pub fn from_rich(rich: &RichText) -> Self {
        Self {
            inner: Self::build_loro(rich),
            disabled: false,
        }
    }

    pub fn reset_rich(&mut self, rich: &RichText) {
        self.inner = Self::build_loro(rich);
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
    }

    pub fn to_rich(&self) -> RichText {
        let paragraphs = self.inner.read_all();
        let visible = visible_paragraphs(&paragraphs);
        let blocks = visible
            .iter()
            .map(|para| RichBlock {
                style: decode_block_style(&para.block),
                runs: decode_runs(&para.text, &para.spans),
            })
            .collect();
        RichText { blocks }.normalized()
    }

    /// Reads the current plain text, stripping the trailing sentinel `\n`.
    /// An empty comment returns `""`; `"hello"` returns `"hello"`.
    pub fn plain_text(&self) -> String {
        let paragraphs = self.inner.read_all();
        let visible = visible_paragraphs(&paragraphs);
        let mut out = String::new();
        for (ix, para) in visible.iter().enumerate() {
            if ix > 0 {
                out.push('\n');
            }
            out.push_str(&para.text);
        }
        out
    }

    fn build_loro(rich: &RichText) -> LoroSource {
        let rich = rich.normalized();
        let doc = LoroDoc::new();
        schema::configure(&doc);
        let text = doc.get_text(BODY);

        let mut body = String::new();
        let mut newlines: Vec<(usize, RichBlockStyle)> = Vec::new();
        let mut mark_runs: Vec<(Range<usize>, RichMarks)> = Vec::new();
        let mut offset = 0usize;

        if rich.blocks.is_empty() {
            body.push('\n');
            newlines.push((0, RichBlockStyle::default()));
        } else {
            for block in &rich.blocks {
                for run in &block.runs {
                    let clean: Cow<'_, str> = if run.text.contains(OBJECT) {
                        Cow::Owned(run.text.chars().filter(|&c| c != OBJECT).collect())
                    } else {
                        Cow::Borrowed(run.text.as_str())
                    };
                    let count = clean.chars().count();
                    if count == 0 {
                        continue;
                    }
                    let start = offset;
                    body.push_str(&clean);
                    offset += count;
                    let marks = run.marks.normalized();
                    if !marks.is_empty() {
                        mark_runs.push((start..offset, marks));
                    }
                }
                body.push('\n');
                newlines.push((offset, block.style.normalized()));
                offset += 1;
            }
        }

        text.insert(0, &body).expect("insert comment seed text");

        for (idx, (nl, style)) in newlines.into_iter().enumerate() {
            text.mark(nl..nl + 1, block::ID, format!("b{idx}"))
                .expect("mark comment block id");
            if style.quote {
                text.mark(nl..nl + 1, block::QUOTE, true)
                    .expect("mark comment quote");
            }
            if let Some(list) = style.list {
                text.mark(nl..nl + 1, block::LIST, list.as_str())
                    .expect("mark comment list");
                if style.list_level > 0 {
                    text.mark(nl..nl + 1, block::LIST_LEVEL, i64::from(style.list_level))
                        .expect("mark comment list level");
                }
                if list == RichListKind::Task && style.checked {
                    text.mark(nl..nl + 1, block::CHECKED, true)
                        .expect("mark comment task checked");
                }
            }
            if style.indent > 0 {
                text.mark(nl..nl + 1, block::INDENT, i64::from(style.indent))
                    .expect("mark comment indent");
            }
        }

        for (range, marks) in mark_runs {
            if marks.bold {
                text.mark(range.clone(), inline::BOLD, true)
                    .expect("mark comment bold");
            }
            if marks.italic {
                text.mark(range.clone(), inline::ITALIC, true)
                    .expect("mark comment italic");
            }
            if marks.underline {
                text.mark(range.clone(), inline::UNDERLINE, true)
                    .expect("mark comment underline");
            }
            if marks.strike {
                text.mark(range.clone(), inline::STRIKE, true)
                    .expect("mark comment strike");
            }
            if marks.code {
                text.mark(range.clone(), inline::CODE, true)
                    .expect("mark comment code");
            }
            if let Some(hl) = &marks.highlight {
                text.mark(range.clone(), inline::HIGHLIGHT, hl.as_str())
                    .expect("mark comment highlight");
            }
            if let Some(url) = &marks.link {
                text.mark(range.clone(), inline::LINK, url.as_str())
                    .expect("mark comment link");
            }
            if let Some(id) = &marks.entity {
                let key = inline::entity_key(id);
                let val = crate::convert::entity_value(&EntityLink {
                    target: id.clone(),
                    kind: EntityKind::Entry,
                    block: None,
                    end_block: None,
                    manual: marks.entity_manual,
                });
                text.mark(range, &key, val).expect("mark comment entity");
            }
        }

        doc.set_next_commit_origin("seed");
        doc.commit();
        LoroSource::new(doc)
    }
}

/// Drops the trailing empty sentinel paragraph that follows the document's final `\n`.
fn visible_paragraphs(paragraphs: &[SourceParagraph]) -> &[SourceParagraph] {
    if paragraphs.len() > 1
        && paragraphs
            .last()
            .is_some_and(|p| p.text.is_empty() && p.block.is_empty())
    {
        &paragraphs[..paragraphs.len() - 1]
    } else {
        paragraphs
    }
}

fn decode_block_style(attrs: &BlockAttrs) -> RichBlockStyle {
    let quote = attrs.get(block::QUOTE).is_some_and(truthy);
    let list = match attrs.get(block::LIST) {
        Some(LoroValue::String(s)) => RichListKind::parse(s.as_str()),
        _ => None,
    };
    let list_level = attrs
        .get(block::LIST_LEVEL)
        .and_then(as_i64)
        .map_or(0, |n| n.clamp(0, i64::from(MAX_INDENT)) as u8);
    let checked = attrs.get(block::CHECKED).is_some_and(truthy);
    let indent = attrs
        .get(block::INDENT)
        .and_then(as_i64)
        .map_or(0, |n| n.clamp(0, i64::from(MAX_INDENT)) as u8);
    RichBlockStyle {
        quote,
        list,
        list_level,
        checked,
        indent,
    }
    .normalized()
}

fn decode_marks(marks: &Marks) -> RichMarks {
    let highlight = match marks.get(inline::HIGHLIGHT) {
        Some(LoroValue::String(s)) => Some(s.to_string()),
        Some(v) if truthy(v) => Some(String::new()),
        _ => None,
    };
    let mut entity: Option<(String, bool)> = None;
    for (id, value) in marks.entities() {
        if id.is_empty() || link_kind(value) != EntityKind::Entry {
            continue;
        }
        let manual = link_manual(value);
        match &entity {
            None => entity = Some((id.to_owned(), manual)),
            Some((_, false)) if manual => entity = Some((id.to_owned(), true)),
            _ => {}
        }
    }
    let (entity_id, entity_manual) = match entity {
        Some((id, manual)) => (Some(id), manual),
        None => (None, false),
    };
    RichMarks {
        bold: marks.bold(),
        italic: marks.italic(),
        underline: marks.underline(),
        strike: marks.strike(),
        code: marks.code(),
        highlight,
        link: marks.link().map(str::to_owned),
        entity: entity_id,
        entity_manual,
    }
    .normalized()
}

fn decode_runs(text: &str, spans: &[gpui_prose::text::Span]) -> Vec<RichRun> {
    if text.is_empty() {
        return Vec::new();
    }
    let plain = RichMarks::default();
    let mut runs = Vec::with_capacity(spans.len().saturating_mul(2) + 1);
    let mut at = 0usize;
    for span in spans {
        if span.range.start > at {
            push_run(&mut runs, &text[at..span.range.start], &plain);
        }
        push_run(
            &mut runs,
            &text[span.range.clone()],
            &decode_marks(&span.marks),
        );
        at = span.range.end;
    }
    if at < text.len() {
        push_run(&mut runs, &text[at..], &plain);
    }
    runs
}

impl ProseSource for CommentSource {
    fn read_all(&self) -> Vec<SourceParagraph> {
        self.inner.read_all()
    }

    fn read(&self, range: Range<usize>) -> Vec<SourceParagraph> {
        self.inner.read(range)
    }

    fn take_events(&mut self) -> Vec<SourceEvent> {
        self.inner.take_events()
    }

    fn edit(&mut self, edit: Edit<'_>, origin: &str) -> EditResult {
        if self.disabled {
            return EditResult::default();
        }
        let Some(filtered) = FilteredEdit::from_edit(edit) else {
            return EditResult::default();
        };
        self.inner.edit(filtered.as_edit(), origin)
    }

    fn edit_batch(&mut self, edits: &[Edit<'_>], origin: &str) -> EditResult {
        if self.disabled {
            return EditResult::default();
        }
        let filtered: Vec<FilteredEdit<'_>> = edits
            .iter()
            .cloned()
            .filter_map(FilteredEdit::from_edit)
            .collect();
        if filtered.is_empty() {
            return EditResult::default();
        }
        let borrowed: Vec<Edit<'_>> = filtered.iter().map(FilteredEdit::as_edit).collect();
        self.inner.edit_batch(&borrowed, origin)
    }

    fn undo_item(&mut self) -> bool {
        if self.disabled {
            return false;
        }
        self.inner.undo_item()
    }

    fn redo_item(&mut self) -> bool {
        if self.disabled {
            return false;
        }
        self.inner.redo_item()
    }

    fn anchor(&self, range: Range<usize>) -> Option<Anchor> {
        self.inner.anchor(range)
    }

    fn resolve(&self, anchor: &Anchor) -> Option<Resolved> {
        self.inner.resolve(anchor)
    }

    fn resync(&mut self) -> Vec<SourceParagraph> {
        self.inner.resync()
    }

    fn needs_resync(&mut self) -> bool {
        self.inner.needs_resync()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_prose::text::ORIGIN_USER;

    #[test]
    fn round_trips_full_rich_text_losslessly() {
        let rich = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        indent: 1,
                        ..Default::default()
                    },
                    runs: vec![
                        RichRun {
                            text: "普通 ".into(),
                            marks: RichMarks::default(),
                        },
                        RichRun {
                            text: "加粗斜体下划线删除线".into(),
                            marks: RichMarks {
                                bold: true,
                                italic: true,
                                underline: true,
                                strike: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "code".into(),
                            marks: RichMarks {
                                code: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "高亮".into(),
                            marks: RichMarks {
                                highlight: Some("yellow".into()),
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "链接".into(),
                            marks: RichMarks {
                                link: Some("https://example.com".into()),
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "林间客".into(),
                            marks: RichMarks {
                                entity: Some("entry-1".into()),
                                entity_manual: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "苏青".into(),
                            marks: RichMarks {
                                entity: Some("entry-2".into()),
                                entity_manual: false,
                                ..Default::default()
                            },
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Bullet),
                        list_level: 1,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "第一行\u{2028}软换行".into(),
                        marks: RichMarks {
                            bold: true,
                            ..Default::default()
                        },
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Ordered),
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "有序项".into(),
                        marks: RichMarks::default(),
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: true,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "已完成".into(),
                        marks: RichMarks::default(),
                    }],
                },
            ],
        };

        let source = CommentSource::from_rich(&rich);
        assert_eq!(source.to_rich(), rich.normalized());
        assert_eq!(source.plain_text(), rich.plain_text());
    }

    #[test]
    fn empty_and_plain_strip_trailing_sentinel_newline() {
        let empty = CommentSource::empty();
        assert_eq!(empty.plain_text(), "");
        assert_eq!(empty.to_rich(), RichText::default());

        let hello = CommentSource::from_plain("hello");
        assert_eq!(hello.plain_text(), "hello");
        assert_eq!(hello.to_rich(), RichText::plain("hello"));

        let multi = CommentSource::from_plain("a\nb\n");
        assert_eq!(multi.plain_text(), "a\nb\n");
        assert_eq!(multi.to_rich(), RichText::plain("a\nb\n"));
    }

    #[test]
    fn rejects_forbidden_blocks_embeds_and_strips_object_placeholder() {
        let mut src = CommentSource::from_plain("hello");

        for (key, value) in [
            (block::HEADING, LoroValue::I64(1)),
            (block::RULE, LoroValue::Bool(true)),
            (block::CODE_BLOCK, LoroValue::from("rust")),
            (block::CALLOUT, LoroValue::from("note")),
            (block::TODO, LoroValue::from("todo-1")),
            (block::ALIGN, LoroValue::from("center")),
        ] {
            let res = src.edit(
                Edit::SetBlockAttr {
                    newline: 5,
                    key,
                    value: Some(value),
                },
                ORIGIN_USER,
            );
            assert_eq!(res.undo_items, 0, "disallowed block key {key}");
        }

        let res = src.edit(
            Edit::Mark {
                range: 0..5,
                key: inline::EMBED,
                value: LoroValue::from("embed-1"),
            },
            ORIGIN_USER,
        );
        assert_eq!(res.undo_items, 0);

        src.edit(
            Edit::Replace {
                range: 5..5,
                text: "a\u{FFFC}b",
                overrides: &[
                    (inline::EMBED.into(), Some(LoroValue::from("e1"))),
                    (inline::BOLD.into(), Some(LoroValue::Bool(true))),
                ],
            },
            ORIGIN_USER,
        );
        assert_eq!(src.plain_text(), "helloab");
        let rich = src.to_rich();
        assert_eq!(rich.blocks.len(), 1);
        assert!(rich.blocks[0].style.is_default());
        assert_eq!(rich.blocks[0].runs.len(), 2);
        assert_eq!(rich.blocks[0].runs[0].text, "hello");
        assert!(!rich.blocks[0].runs[0].marks.bold);
        assert_eq!(rich.blocks[0].runs[1].text, "ab");
        assert!(rich.blocks[0].runs[1].marks.bold);

        let raw = src.read_all();
        assert!(raw[0].block.get(block::HEADING).is_none());
        assert!(raw[0].block.get(block::RULE).is_none());
        assert!(raw[0].block.get(block::CODE_BLOCK).is_none());
        assert!(raw[0].block.get(block::CALLOUT).is_none());
        assert!(raw[0].block.get(block::TODO).is_none());
        assert!(
            raw[0]
                .spans
                .iter()
                .all(|s| s.marks.get(inline::EMBED).is_none())
        );
    }

    #[test]
    fn disabled_blocks_writes_and_undo() {
        let mut src = CommentSource::from_plain("abc");
        src.edit(
            Edit::Replace {
                range: 3..3,
                text: "d",
                overrides: &[],
            },
            ORIGIN_USER,
        );
        assert_eq!(src.plain_text(), "abcd");

        src.set_disabled(true);
        let res = src.edit(
            Edit::Replace {
                range: 4..4,
                text: "e",
                overrides: &[],
            },
            ORIGIN_USER,
        );
        assert_eq!(res.undo_items, 0);
        assert!(!src.undo_item());
        assert_eq!(src.plain_text(), "abcd");

        src.set_disabled(false);
        assert!(src.undo_item());
        assert_eq!(src.plain_text(), "abc");
    }
}
