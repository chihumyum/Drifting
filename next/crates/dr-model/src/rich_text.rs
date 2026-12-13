//! Rich comment text: paragraphs with lightweight block styles and inline marks,
//! stored inside a book-local `LoroText` container without extra document ids.

use std::ops::Range;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::EntryId;
use crate::prose::MAX_INDENT;
use crate::relations::{EntryTextLink, LinkedText};

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

/// List item kind for a rich comment paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RichListKind {
    Bullet,
    Ordered,
    Task,
}

impl RichListKind {
    /// The stored Loro mark value for `block::LIST`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bullet => "bullet",
            Self::Ordered => "ordered",
            Self::Task => "task",
        }
    }

    /// Parse a stored Loro `block::LIST` value; unknown values read as `None`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "bullet" => Some(Self::Bullet),
            "ordered" => Some(Self::Ordered),
            "task" => Some(Self::Task),
            _ => None,
        }
    }
}

/// Paragraph-level style for a [`RichBlock`]. The default is an ordinary paragraph.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RichBlockStyle {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quote: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<RichListKind>,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub list_level: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub indent: u8,
}

impl RichBlockStyle {
    pub fn is_default(&self) -> bool {
        !self.quote
            && self.list.is_none()
            && self.list_level == 0
            && !self.checked
            && self.indent == 0
    }

    /// Canonicalize invariants: clamp `indent` and `list_level` to [`MAX_INDENT`],
    /// clear `list_level` when not a list item, and clear `checked` unless `list`
    /// is [`RichListKind::Task`].
    pub fn normalized(&self) -> Self {
        let list = self.list;
        let list_level = if list.is_some() {
            self.list_level.min(MAX_INDENT)
        } else {
            0
        };
        let checked = list == Some(RichListKind::Task) && self.checked;
        let indent = self.indent.min(MAX_INDENT);
        Self {
            quote: self.quote,
            list,
            list_level,
            checked,
            indent,
        }
    }
}

/// Inline marks carried by one [`RichRun`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RichMarks {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub entity_manual: bool,
}

impl RichMarks {
    pub fn is_empty(&self) -> bool {
        !self.has_formatting() && self.entity.is_none() && !self.entity_manual
    }

    /// True when any non-entity formatting mark is set (`bold`, `italic`,
    /// `underline`, `strike`, `code`, `highlight`, or `link`).
    pub fn has_formatting(&self) -> bool {
        self.bold
            || self.italic
            || self.underline
            || self.strike
            || self.code
            || self.highlight.is_some()
            || self.link.is_some()
    }

    /// Canonicalize invariants: drop an empty entity id and clear
    /// `entity_manual` when `entity` is absent.
    pub fn normalized(&self) -> Self {
        let entity = self.entity.as_ref().filter(|id| !id.is_empty()).cloned();
        let entity_manual = entity.is_some() && self.entity_manual;
        Self {
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
            code: self.code,
            highlight: self.highlight.clone(),
            link: self.link.clone(),
            entity,
            entity_manual,
        }
    }
}

/// A contiguous run of text sharing identical [`RichMarks`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RichRun {
    pub text: String,
    #[serde(default, skip_serializing_if = "RichMarks::is_empty")]
    pub marks: RichMarks,
}

/// One paragraph of [`RichText`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RichBlock {
    #[serde(default, skip_serializing_if = "RichBlockStyle::is_default")]
    pub style: RichBlockStyle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<RichRun>,
}

/// Rich formatted comment body: ordered paragraphs of styled runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RichText {
    pub blocks: Vec<RichBlock>,
}

pub fn push_run(runs: &mut Vec<RichRun>, text: &str, marks: &RichMarks) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.marks == *marks
    {
        last.text.push_str(text);
    } else {
        runs.push(RichRun {
            text: text.to_owned(),
            marks: marks.clone(),
        });
    }
}

fn push_uncovered_run(
    runs: &mut Vec<RichRun>,
    text: &str,
    marks: &RichMarks,
    clear_existing: bool,
) {
    if clear_existing && (marks.entity.is_some() || marks.entity_manual) {
        let mut cleared = marks.clone();
        cleared.entity = None;
        cleared.entity_manual = false;
        push_run(runs, text, &cleared);
    } else {
        push_run(runs, text, marks);
    }
}

fn overlaps_sorted(ranges: &[Range<usize>], start: usize, end: usize) -> bool {
    let idx = ranges.partition_point(|r| r.end <= start);
    ranges.get(idx).is_some_and(|r| r.start < end)
}

impl RichText {
    /// Split plain text on `\n` into unstyled paragraphs. Empty text produces
    /// an empty `blocks` vec (`RichText::default()`), so `plain("")`,
    /// `from_linked(&LinkedText::plain(""))` and an empty `LoroText` agree.
    pub fn plain(text: &str) -> Self {
        if text.is_empty() {
            return Self::default();
        }
        Self {
            blocks: text
                .split('\n')
                .map(|line| RichBlock {
                    style: RichBlockStyle::default(),
                    runs: if line.is_empty() {
                        Vec::new()
                    } else {
                        vec![RichRun {
                            text: line.to_owned(),
                            marks: RichMarks::default(),
                        }]
                    },
                })
                .collect(),
        }
    }

    /// Convert [`LinkedText`] into [`RichText`], splitting paragraphs on `\n`
    /// and splitting runs at `EntryTextLink` boundaries. Spans crossing `\n`
    /// split cleanly across blocks.
    pub fn from_linked(linked: &LinkedText) -> Self {
        if linked.text.is_empty() {
            return Self::default();
        }
        if linked.links.is_empty() {
            return Self::plain(&linked.text);
        }
        let char_bytes: Vec<usize> = linked
            .text
            .char_indices()
            .map(|(byte, _)| byte)
            .chain(std::iter::once(linked.text.len()))
            .collect();
        let len = char_bytes.len() - 1;
        let mut blocks = vec![RichBlock::default()];
        let plain_marks = RichMarks::default();
        let mut append_segment = |seg: &str, marks: &RichMarks| {
            for (i, part) in seg.split('\n').enumerate() {
                if i > 0 {
                    blocks.push(RichBlock::default());
                }
                if !part.is_empty() {
                    push_run(&mut blocks.last_mut().unwrap().runs, part, marks);
                }
            }
        };

        let mut pos = 0;
        for link in &linked.links {
            let start = link.start.clamp(pos, len);
            let end = link.end.clamp(start, len);
            if start > pos {
                append_segment(
                    &linked.text[char_bytes[pos]..char_bytes[start]],
                    &plain_marks,
                );
            }
            if end > start {
                let marks = RichMarks {
                    entity: Some(link.entry.as_str().to_owned()),
                    entity_manual: link.manual,
                    ..RichMarks::default()
                };
                append_segment(&linked.text[char_bytes[start]..char_bytes[end]], &marks);
            }
            pos = end;
        }
        if pos < len {
            append_segment(&linked.text[char_bytes[pos]..char_bytes[len]], &plain_marks);
        }
        Self { blocks }
    }

    /// Project to plain [`LinkedText`], joining blocks with `\n` and coalescing
    /// adjacent runs sharing the same `(entity, entity_manual)` into one
    /// [`EntryTextLink`] using Unicode scalar offsets.
    pub fn to_linked(&self) -> LinkedText {
        let mut result = LinkedText::default();
        let mut offset = 0usize;
        for (i, block) in self.blocks.iter().enumerate() {
            if i > 0 {
                result.text.push('\n');
                offset += 1;
            }
            for run in &block.runs {
                if run.text.is_empty() {
                    continue;
                }
                let start = offset;
                let end = start + run.text.chars().count();
                if let Some(id) = run.marks.entity.as_deref()
                    && let Ok(entry) = EntryId::parse(id)
                {
                    let manual = run.marks.entity_manual;
                    if let Some(last) = result.links.last_mut()
                        && last.entry == entry
                        && last.manual == manual
                        && last.end == start
                    {
                        last.end = end;
                    } else {
                        result.links.push(EntryTextLink {
                            start,
                            end,
                            entry,
                            manual,
                        });
                    }
                }
                result.text.push_str(&run.text);
                offset = end;
            }
        }
        result
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (i, block) in self.blocks.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            for run in &block.runs {
                out.push_str(&run.text);
            }
        }
        out
    }

    pub fn is_plain_empty(&self) -> bool {
        self.blocks
            .iter()
            .all(|b| b.runs.iter().all(|r| r.text.trim().is_empty()))
    }

    pub fn has_block_styles(&self) -> bool {
        self.blocks.iter().any(|b| !b.style.is_default())
    }

    /// True when any block has a non-default style or any run carries a
    /// non-entity formatting mark.
    pub fn has_formatting(&self) -> bool {
        self.has_block_styles()
            || self
                .blocks
                .iter()
                .any(|b| b.runs.iter().any(|r| r.marks.has_formatting()))
    }

    /// Canonical form: drops empty runs, splits any run containing `\n` into
    /// separate blocks, merges adjacent runs with identical marks, normalizes
    /// block styles (`list_level`, `indent`, `checked`) and marks, and collapses
    /// a lone empty unstyled block into `blocks: []`.
    pub fn normalized(&self) -> Self {
        let mut blocks: Vec<RichBlock> = Vec::with_capacity(self.blocks.len());
        for block in &self.blocks {
            let style = block.style.normalized();
            let continuation = RichBlockStyle {
                checked: false,
                ..style.clone()
            };
            blocks.push(RichBlock {
                style,
                runs: Vec::new(),
            });
            for run in &block.runs {
                if run.text.is_empty() {
                    continue;
                }
                let marks = run.marks.normalized();
                for (i, part) in run.text.split('\n').enumerate() {
                    if i > 0 {
                        blocks.push(RichBlock {
                            style: continuation.clone(),
                            runs: Vec::new(),
                        });
                    }
                    if !part.is_empty() {
                        push_run(&mut blocks.last_mut().unwrap().runs, part, &marks);
                    }
                }
            }
        }
        if blocks.len() == 1 && blocks[0].style.is_default() && blocks[0].runs.is_empty() {
            blocks.clear();
        }
        Self { blocks }
    }

    /// Replace all entity links on `self` with `links` (ordered, non-overlapping
    /// half-open Unicode scalar offsets over `self.plain_text()`), splitting runs
    /// at link boundaries while keeping block styles and non-entity inline marks
    /// intact.
    pub fn with_links(&self, links: &[EntryTextLink]) -> Self {
        self.overlay_links(links, true, |link| link.start < link.end)
    }

    /// Overlay non-overlapping entries from `links` (ordered, non-overlapping
    /// half-open Unicode scalar offsets over `self.plain_text()`) onto runs
    /// without an existing entity link, preserving existing entity links, block
    /// styles, and non-entity inline marks.
    pub fn merge_links(&self, links: &[EntryTextLink]) -> Self {
        if links.is_empty() {
            return self.clone();
        }
        let mut occupied: Vec<Range<usize>> = Vec::new();
        let mut offset = 0usize;
        for (block_idx, block) in self.blocks.iter().enumerate() {
            if block_idx > 0 {
                offset += 1;
            }
            for run in &block.runs {
                let len = run.text.chars().count();
                if len > 0 && run.marks.entity.as_deref().is_some_and(|id| !id.is_empty()) {
                    occupied.push(offset..offset + len);
                }
                offset += len;
            }
        }
        let any_applicable = links
            .iter()
            .any(|link| link.start < link.end && !overlaps_sorted(&occupied, link.start, link.end));
        if !any_applicable {
            return self.clone();
        }
        self.overlay_links(links, false, |link| {
            link.start < link.end && !overlaps_sorted(&occupied, link.start, link.end)
        })
    }

    fn overlay_links(
        &self,
        links: &[EntryTextLink],
        clear_existing: bool,
        mut allow_link: impl FnMut(&EntryTextLink) -> bool,
    ) -> Self {
        let mut blocks = Vec::with_capacity(self.blocks.len());
        let mut offset = 0usize;
        let mut link_idx = 0usize;

        for (block_idx, block) in self.blocks.iter().enumerate() {
            if block_idx > 0 {
                offset += 1;
            }
            let mut runs = Vec::with_capacity(block.runs.len());
            for run in &block.runs {
                if run.text.is_empty() {
                    continue;
                }
                let run_len = run.text.chars().count();
                let run_start = offset;
                let run_end = run_start + run_len;

                while link_idx < links.len()
                    && (links[link_idx].end <= run_start || !allow_link(&links[link_idx]))
                {
                    link_idx += 1;
                }

                if links.get(link_idx).is_none_or(|l| l.start >= run_end) {
                    push_uncovered_run(&mut runs, &run.text, &run.marks, clear_existing);
                    offset = run_end;
                    continue;
                }

                let mut pos = 0usize;
                let mut cur_byte = 0usize;
                let mut li = link_idx;
                let mut chars = run.text.char_indices();
                let mut char_pos = 0usize;
                let mut byte_at = |target: usize| -> usize {
                    if target >= run_len {
                        return run.text.len();
                    }
                    debug_assert!(target >= char_pos);
                    let step = target - char_pos;
                    char_pos = target + 1;
                    chars.nth(step).map_or(run.text.len(), |(b, _)| b)
                };

                while pos < run_len {
                    let abs = run_start + pos;
                    while li < links.len() && (links[li].end <= abs || !allow_link(&links[li])) {
                        li += 1;
                    }
                    if let Some(link) = links.get(li).filter(|l| l.start < run_end) {
                        if link.start > abs {
                            let slice_end = (link.start - run_start).min(run_len);
                            let end_byte = byte_at(slice_end);
                            push_uncovered_run(
                                &mut runs,
                                &run.text[cur_byte..end_byte],
                                &run.marks,
                                clear_existing,
                            );
                            pos = slice_end;
                            cur_byte = end_byte;
                        } else {
                            let slice_end = (link.end - run_start).min(run_len);
                            let end_byte = byte_at(slice_end);
                            let mut marks = run.marks.clone();
                            marks.entity = Some(link.entry.as_str().to_owned());
                            marks.entity_manual = link.manual;
                            push_run(&mut runs, &run.text[cur_byte..end_byte], &marks);
                            pos = slice_end;
                            cur_byte = end_byte;
                        }
                    } else {
                        push_uncovered_run(
                            &mut runs,
                            &run.text[cur_byte..],
                            &run.marks,
                            clear_existing,
                        );
                        pos = run_len;
                    }
                }
                offset = run_end;
            }
            blocks.push(RichBlock {
                style: block.style.clone(),
                runs,
            });
        }
        Self { blocks }.normalized()
    }

    /// Resolve entity links across all blocks, mirroring
    /// [`LinkedText::with_titles`]:
    ///
    /// - When `resolve(id, entity_manual)` returns `None` (hidden automatic
    ///   link, trashed or missing entry), `entity` and `entity_manual` are
    ///   cleared while preserving the run's saved text and all non-entity
    ///   formatting marks.
    /// - When `resolve(id, entity_manual)` returns `Some(title)`, contiguous
    ///   runs in a block sharing `(entity, entity_manual)` are resolved as one
    ///   link: if `title` is empty or matches the group's concatenated text,
    ///   every run keeps its text and mixed formatting; otherwise the first run
    ///   receives `title` (keeping its formatting marks) and the remaining runs
    ///   in the group are dropped so the title is never duplicated.
    pub fn resolve_links(&self, mut resolve: impl FnMut(&str, bool) -> Option<String>) -> Self {
        let has_links = self
            .blocks
            .iter()
            .any(|b| b.runs.iter().any(|r| r.marks.entity.is_some()));
        if !has_links {
            return self.clone();
        }
        let blocks = self
            .blocks
            .iter()
            .map(|block| {
                let clean: Vec<RichRun> = block
                    .runs
                    .iter()
                    .filter(|r| !r.text.is_empty())
                    .map(|r| RichRun {
                        text: r.text.clone(),
                        marks: r.marks.normalized(),
                    })
                    .collect();
                let mut out: Vec<RichRun> = Vec::with_capacity(clean.len());
                let mut i = 0;
                while i < clean.len() {
                    let Some(entity_id) = clean[i].marks.entity.as_deref() else {
                        push_run(&mut out, &clean[i].text, &clean[i].marks);
                        i += 1;
                        continue;
                    };
                    let manual = clean[i].marks.entity_manual;
                    let mut j = i + 1;
                    while j < clean.len()
                        && clean[j].marks.entity.as_deref() == Some(entity_id)
                        && clean[j].marks.entity_manual == manual
                    {
                        j += 1;
                    }
                    let group = &clean[i..j];
                    match resolve(entity_id, manual) {
                        Some(title) => {
                            let same_text = title.is_empty() || {
                                let total_len: usize = group.iter().map(|r| r.text.len()).sum();
                                total_len == title.len() && {
                                    let mut rest = title.as_str();
                                    group.iter().all(|r| {
                                        if let Some(after) = rest.strip_prefix(r.text.as_str()) {
                                            rest = after;
                                            true
                                        } else {
                                            false
                                        }
                                    }) && rest.is_empty()
                                }
                            };
                            if same_text {
                                for run in group {
                                    push_run(&mut out, &run.text, &run.marks);
                                }
                            } else {
                                push_run(&mut out, &title, &group[0].marks);
                            }
                        }
                        None => {
                            for run in group {
                                let mut marks = run.marks.clone();
                                marks.entity = None;
                                marks.entity_manual = false;
                                push_run(&mut out, &run.text, &marks);
                            }
                        }
                    }
                    i = j;
                }
                RichBlock {
                    style: block.style.clone(),
                    runs: out,
                }
            })
            .collect();
        Self { blocks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eid(s: &str) -> EntryId {
        EntryId::parse(s).unwrap()
    }

    #[test]
    fn plain_round_trips_empty_multiline_and_trailing_newline() {
        for sample in ["", "hello", "a\nb", "a\n", "\n", "\n\n", "第一行\n第二行\n"] {
            let rich = RichText::plain(sample);
            assert_eq!(rich.plain_text(), sample, "plain_text for {sample:?}");
            assert_eq!(
                rich.to_linked(),
                LinkedText::plain(sample),
                "to_linked for {sample:?}"
            );
            assert_eq!(
                RichText::from_linked(&LinkedText::plain(sample)),
                rich,
                "from_linked for {sample:?}"
            );
            assert!(!rich.has_block_styles());
            assert!(!rich.has_formatting());
        }
        assert!(RichText::plain("").is_plain_empty());
        assert!(RichText::plain("  \n\t ").is_plain_empty());
        assert!(!RichText::plain(" \n x ").is_plain_empty());
    }

    #[test]
    fn from_linked_and_to_linked_preserve_cjk_offsets_adjacent_links_and_multiline() {
        let linked = LinkedText {
            text: "见林立苏青和林立\n下一行林立".into(),
            links: vec![
                EntryTextLink {
                    start: 1,
                    end: 3,
                    entry: eid("e1"),
                    manual: true,
                },
                EntryTextLink {
                    start: 3,
                    end: 5,
                    entry: eid("e2"),
                    manual: false,
                },
                EntryTextLink {
                    start: 6,
                    end: 8,
                    entry: eid("e1"),
                    manual: false,
                },
                EntryTextLink {
                    start: 12,
                    end: 14,
                    entry: eid("e1"),
                    manual: true,
                },
            ],
        };
        let rich = RichText::from_linked(&linked);
        assert_eq!(rich.blocks.len(), 2);
        assert_eq!(rich.to_linked(), linked);
        assert!(!rich.has_formatting());

        let across = LinkedText {
            text: "甲\n乙".into(),
            links: vec![EntryTextLink {
                start: 0,
                end: 3,
                entry: eid("e1"),
                manual: true,
            }],
        };
        let split = RichText::from_linked(&across);
        assert_eq!(split.blocks.len(), 2);
        assert_eq!(split.blocks[0].runs[0].marks.entity.as_deref(), Some("e1"));
        assert_eq!(split.blocks[1].runs[0].marks.entity.as_deref(), Some("e1"));
        assert_eq!(
            split.to_linked(),
            LinkedText {
                text: "甲\n乙".into(),
                links: vec![
                    EntryTextLink {
                        start: 0,
                        end: 1,
                        entry: eid("e1"),
                        manual: true,
                    },
                    EntryTextLink {
                        start: 2,
                        end: 3,
                        entry: eid("e1"),
                        manual: true,
                    },
                ],
            }
        );
    }

    #[test]
    fn to_linked_coalesces_adjacent_mixed_format_runs_of_same_entity() {
        let rich = RichText {
            blocks: vec![RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![
                    RichRun {
                        text: "林".into(),
                        marks: RichMarks {
                            bold: true,
                            entity: Some("e1".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "立".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some("e1".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "林立".into(),
                        marks: RichMarks {
                            entity: Some("e1".into()),
                            entity_manual: false,
                            ..Default::default()
                        },
                    },
                ],
            }],
        };
        assert_eq!(
            rich.to_linked(),
            LinkedText {
                text: "林立林立".into(),
                links: vec![
                    EntryTextLink {
                        start: 0,
                        end: 2,
                        entry: eid("e1"),
                        manual: true,
                    },
                    EntryTextLink {
                        start: 2,
                        end: 4,
                        entry: eid("e1"),
                        manual: false,
                    },
                ],
            }
        );
    }

    #[test]
    fn normalized_drops_empty_runs_merges_same_marks_and_clamps_block_style() {
        let raw = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        list: Some(RichListKind::Bullet),
                        list_level: 20,
                        checked: true,
                        indent: 99,
                    },
                    runs: vec![
                        RichRun {
                            text: String::new(),
                            marks: RichMarks {
                                bold: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "he".into(),
                            marks: RichMarks {
                                bold: true,
                                entity: Some(String::new()),
                                entity_manual: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "llo".into(),
                            marks: RichMarks {
                                bold: true,
                                ..Default::default()
                            },
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle {
                        quote: false,
                        list: None,
                        list_level: 3,
                        checked: true,
                        indent: 0,
                    },
                    runs: vec![RichRun {
                        text: "a\nb".into(),
                        marks: RichMarks::default(),
                    }],
                },
            ],
        };
        let norm = raw.normalized();
        assert_eq!(norm.blocks.len(), 3);
        assert_eq!(
            norm.blocks[0].style,
            RichBlockStyle {
                quote: true,
                list: Some(RichListKind::Bullet),
                list_level: MAX_INDENT,
                checked: false,
                indent: MAX_INDENT,
            }
        );
        assert_eq!(norm.blocks[0].runs.len(), 1);
        assert_eq!(norm.blocks[0].runs[0].text, "hello");
        assert!(norm.blocks[0].runs[0].marks.bold);
        assert_eq!(norm.blocks[0].runs[0].marks.entity, None);
        assert!(!norm.blocks[0].runs[0].marks.entity_manual);
        assert!(norm.blocks[1].style.is_default());
        assert_eq!(norm.blocks[1].runs[0].text, "a");
        assert_eq!(norm.blocks[2].runs[0].text, "b");
        assert_eq!(norm.normalized(), norm);

        assert_eq!(
            RichText {
                blocks: vec![RichBlock::default()]
            }
            .normalized(),
            RichText::default()
        );
    }

    #[test]
    fn resolve_links_handles_rename_mixed_format_hidden_auto_and_missing_entries() {
        let rich = RichText {
            blocks: vec![RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "看 ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "林".into(),
                        marks: RichMarks {
                            bold: true,
                            highlight: Some("yellow".into()),
                            entity: Some("e1".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "立".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some("e1".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " 和 ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "苏".into(),
                        marks: RichMarks {
                            bold: true,
                            entity: Some("e2".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "青".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some("e2".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " 还有 ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "周明".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some("e3".into()),
                            entity_manual: false,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " 与 ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "旧名".into(),
                        marks: RichMarks {
                            underline: true,
                            entity: Some("e4".into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                ],
            }],
        };

        let mut lookups = 0usize;
        let resolved = rich.resolve_links(|id, manual| {
            lookups += 1;
            if !manual && id == "e3" {
                return None;
            }
            match id {
                "e1" => Some("林先生".into()),
                "e2" => Some("苏青".into()),
                "e3" => Some("周大明".into()),
                _ => None,
            }
        });

        assert_eq!(lookups, 4);
        assert_eq!(resolved.plain_text(), "看 林先生 和 苏青 还有 周明 与 旧名");
        let runs = &resolved.blocks[0].runs;
        assert_eq!(runs[1].text, "林先生");
        assert!(runs[1].marks.bold);
        assert_eq!(runs[1].marks.highlight.as_deref(), Some("yellow"));
        assert_eq!(runs[1].marks.entity.as_deref(), Some("e1"));
        assert!(runs[1].marks.entity_manual);

        assert_eq!(runs[3].text, "苏");
        assert!(runs[3].marks.bold);
        assert_eq!(runs[3].marks.entity.as_deref(), Some("e2"));
        assert_eq!(runs[4].text, "青");
        assert!(runs[4].marks.italic);
        assert_eq!(runs[4].marks.entity.as_deref(), Some("e2"));

        assert_eq!(runs[6].text, "周明");
        assert!(runs[6].marks.italic);
        assert_eq!(runs[6].marks.entity, None);
        assert!(!runs[6].marks.entity_manual);

        assert_eq!(runs[8].text, "旧名");
        assert!(runs[8].marks.underline);
        assert_eq!(runs[8].marks.entity, None);
        assert!(!runs[8].marks.entity_manual);
    }

    #[test]
    fn with_links_replaces_links_across_mixed_formats_cjk_and_paragraphs() {
        let rich = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        ..Default::default()
                    },
                    runs: vec![
                        RichRun {
                            text: "不受影响 ".into(),
                            marks: RichMarks {
                                underline: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "旧".into(),
                            marks: RichMarks {
                                bold: true,
                                entity: Some("stale".into()),
                                entity_manual: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "见林".into(),
                            marks: RichMarks {
                                bold: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "立和苏青".into(),
                            marks: RichMarks {
                                italic: true,
                                highlight: Some("yellow".into()),
                                ..Default::default()
                            },
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: true,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "第二段林立结束".into(),
                        marks: RichMarks {
                            code: true,
                            ..Default::default()
                        },
                    }],
                },
            ],
        };

        let links = vec![
            EntryTextLink {
                start: 7,
                end: 9,
                entry: eid("e1"),
                manual: true,
            },
            EntryTextLink {
                start: 10,
                end: 12,
                entry: eid("e2"),
                manual: false,
            },
            EntryTextLink {
                start: 16,
                end: 18,
                entry: eid("e1"),
                manual: false,
            },
        ];

        let replaced = rich.with_links(&links);
        assert_eq!(replaced.plain_text(), rich.plain_text());
        assert_eq!(replaced.to_linked().links, links);
        assert_eq!(replaced.blocks[0].style, rich.blocks[0].style);
        assert_eq!(replaced.blocks[1].style, rich.blocks[1].style);

        assert_eq!(
            replaced.blocks[0].runs,
            vec![
                RichRun {
                    text: "不受影响 ".into(),
                    marks: RichMarks {
                        underline: true,
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "旧见".into(),
                    marks: RichMarks {
                        bold: true,
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "林".into(),
                    marks: RichMarks {
                        bold: true,
                        entity: Some("e1".into()),
                        entity_manual: true,
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "立".into(),
                    marks: RichMarks {
                        italic: true,
                        highlight: Some("yellow".into()),
                        entity: Some("e1".into()),
                        entity_manual: true,
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "和".into(),
                    marks: RichMarks {
                        italic: true,
                        highlight: Some("yellow".into()),
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "苏青".into(),
                    marks: RichMarks {
                        italic: true,
                        highlight: Some("yellow".into()),
                        entity: Some("e2".into()),
                        entity_manual: false,
                        ..Default::default()
                    },
                },
            ]
        );
        assert_eq!(
            replaced.blocks[1].runs,
            vec![
                RichRun {
                    text: "第二段".into(),
                    marks: RichMarks {
                        code: true,
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "林立".into(),
                    marks: RichMarks {
                        code: true,
                        entity: Some("e1".into()),
                        entity_manual: false,
                        ..Default::default()
                    },
                },
                RichRun {
                    text: "结束".into(),
                    marks: RichMarks {
                        code: true,
                        ..Default::default()
                    },
                },
            ]
        );

        let cleared = replaced.with_links(&[]);
        assert_eq!(cleared.plain_text(), rich.plain_text());
        assert!(cleared.to_linked().links.is_empty());
        assert_eq!(cleared.blocks[0].runs.len(), 3);
        assert_eq!(cleared.blocks[0].runs[1].text, "旧见林");
        assert!(cleared.blocks[0].runs[1].marks.bold);
        assert_eq!(cleared.blocks[1].runs.len(), 1);
        assert_eq!(cleared.blocks[1].runs[0].text, "第二段林立结束");
        assert!(cleared.blocks[1].runs[0].marks.code);
    }

    #[test]
    fn merge_links_preserves_existing_entities_and_fills_non_overlapping_gaps() {
        let rich = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        ..Default::default()
                    },
                    runs: vec![
                        RichRun {
                            text: "看".into(),
                            marks: RichMarks::default(),
                        },
                        RichRun {
                            text: "林立".into(),
                            marks: RichMarks {
                                bold: true,
                                entity: Some("e1".into()),
                                entity_manual: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "的朋友和苏青".into(),
                            marks: RichMarks {
                                italic: true,
                                ..Default::default()
                            },
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle::default(),
                    runs: vec![
                        RichRun {
                            text: "平文本".into(),
                            marks: RichMarks::default(),
                        },
                        RichRun {
                            text: "周明".into(),
                            marks: RichMarks {
                                underline: true,
                                ..Default::default()
                            },
                        },
                    ],
                },
            ],
        };

        let auto_links = vec![
            EntryTextLink {
                start: 1,
                end: 3,
                entry: eid("e9"),
                manual: false,
            },
            EntryTextLink {
                start: 2,
                end: 5,
                entry: eid("e8"),
                manual: false,
            },
            EntryTextLink {
                start: 7,
                end: 9,
                entry: eid("e2"),
                manual: false,
            },
            EntryTextLink {
                start: 13,
                end: 15,
                entry: eid("e3"),
                manual: false,
            },
        ];

        let merged = rich.merge_links(&auto_links);
        assert_eq!(merged.plain_text(), rich.plain_text());
        assert_eq!(
            merged.to_linked().links,
            vec![
                EntryTextLink {
                    start: 1,
                    end: 3,
                    entry: eid("e1"),
                    manual: true,
                },
                EntryTextLink {
                    start: 7,
                    end: 9,
                    entry: eid("e2"),
                    manual: false,
                },
                EntryTextLink {
                    start: 13,
                    end: 15,
                    entry: eid("e3"),
                    manual: false,
                },
            ]
        );
        assert_eq!(merged.blocks[0].runs[1].text, "林立");
        assert!(merged.blocks[0].runs[1].marks.bold);
        assert_eq!(merged.blocks[0].runs[1].marks.entity.as_deref(), Some("e1"));
        assert!(merged.blocks[0].runs[1].marks.entity_manual);
        assert_eq!(merged.blocks[0].runs[2].text, "的朋友和");
        assert!(merged.blocks[0].runs[2].marks.italic);
        assert_eq!(merged.blocks[0].runs[2].marks.entity, None);
        assert_eq!(merged.blocks[0].runs[3].text, "苏青");
        assert!(merged.blocks[0].runs[3].marks.italic);
        assert_eq!(merged.blocks[0].runs[3].marks.entity.as_deref(), Some("e2"));
        assert_eq!(merged.blocks[1].runs[0].text, "平文本");
        assert_eq!(merged.blocks[1].runs[1].text, "周明");
        assert!(merged.blocks[1].runs[1].marks.underline);
        assert_eq!(merged.blocks[1].runs[1].marks.entity.as_deref(), Some("e3"));

        let only_overlapping = vec![EntryTextLink {
            start: 1,
            end: 4,
            entry: eid("e9"),
            manual: false,
        }];
        assert_eq!(rich.merge_links(&only_overlapping), rich);
        assert_eq!(rich.merge_links(&[]), rich);
    }

    #[test]
    fn serde_skips_default_fields_and_round_trips() {
        let rich = RichText {
            blocks: vec![RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "plain".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "hi".into(),
                        marks: RichMarks {
                            highlight: Some(String::new()),
                            ..Default::default()
                        },
                    },
                ],
            }],
        };
        let json = serde_json::to_string(&rich).unwrap();
        assert!(!json.contains("\"quote\""));
        assert!(!json.contains("\"list_level\""));
        assert!(!json.contains("\"marks\"}"));
        assert!(json.contains("\"task\""));
        assert!(json.contains("\"highlight\":\"\""));
        let decoded: RichText = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, rich);
    }
}
