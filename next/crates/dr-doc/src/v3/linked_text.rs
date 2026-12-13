//! Book-local linked text and rich comment bodies live in one mergeable Loro
//! text per field (`comments.<id>.body`, `relation_types.<id>.description`).

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::iter::repeat_n;

use dr_model::prose::MAX_INDENT;
use dr_model::rich_text::push_run;
use dr_model::v3::{
    EntryId, EntryTextLink, LinkedText, RichBlock, RichBlockStyle, RichListKind, RichMarks,
    RichRun, RichText,
};
use loro::{Container, LoroMap, LoroText, LoroValue, TextDelta, ValueOrContainer};

use crate::schema::{block, inline};
use crate::{DocError, Result};

// The bare "entity" style is reserved for book-local linked text. Prose
// uses "entity:<target>" to allow overlapping links and carry module/range.
const ENTRY_MARK: &str = inline::ENTITY;
/// On the characters of a link picked with @ (`true`), beside its
/// [`ENTRY_MARK`] (`kernel-v5.md` §16): it shows whatever the switches of
/// automatic linking say. A version that does not know it reads the link as
/// it always did and keeps the mark. It is not in the schema's style table:
/// like every key that is not, it does not expand.
pub(crate) const MANUAL_MARK: &str = "entity_manual";
const COMMENT_BLOCK_SENTINEL: &str = "b";

const K_BOLD: usize = 0;
const K_ITALIC: usize = 1;
const K_UNDERLINE: usize = 2;
const K_STRIKE: usize = 3;
const K_CODE: usize = 4;
const K_HIGHLIGHT: usize = 5;
const K_LINK: usize = 6;
const K_ENTITY: usize = 7;
const K_ENTITY_MANUAL: usize = 8;
const K_BID: usize = 9;
const K_QUOTE: usize = 10;
const K_LIST: usize = 11;
const K_LIST_LEVEL: usize = 12;
const K_CHECKED: usize = 13;
const K_INDENT: usize = 14;

const MANAGED_KEYS: [&str; 15] = [
    inline::BOLD,
    inline::ITALIC,
    inline::UNDERLINE,
    inline::STRIKE,
    inline::CODE,
    inline::HIGHLIGHT,
    inline::LINK,
    ENTRY_MARK,
    MANUAL_MARK,
    block::ID,
    block::QUOTE,
    block::LIST,
    block::LIST_LEVEL,
    block::CHECKED,
    block::INDENT,
];

fn as_i64(v: &LoroValue) -> Option<i64> {
    match v {
        LoroValue::I64(i) => Some(*i),
        LoroValue::Double(d) if d.fract() == 0.0 && d.is_finite() => Some(*d as i64),
        _ => None,
    }
}

fn as_str(v: &LoroValue) -> Option<&str> {
    match v {
        LoroValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn truthy(v: &LoroValue) -> bool {
    !matches!(v, LoroValue::Null | LoroValue::Bool(false))
}

fn is_sentinel_attr(key: &str, value: &LoroValue) -> bool {
    matches!(
        key,
        block::ID | block::QUOTE | block::LIST | block::LIST_LEVEL | block::CHECKED | block::INDENT
    ) && !matches!(value, LoroValue::Null | LoroValue::Bool(false))
}

/// A `LoroText` carries a terminating sentinel `\n` iff its last non-empty
/// delta insert ends with `\n` and carries `bid` or a rich block attribute.
/// Plain comments and inline-only rich comments have no sentinel `\n`.
fn has_sentinel_newline(delta: &[TextDelta]) -> bool {
    delta
        .iter()
        .rev()
        .find_map(|op| match op {
            TextDelta::Insert { insert, attributes } if !insert.is_empty() => {
                Some((insert, attributes))
            }
            _ => None,
        })
        .is_some_and(|(insert, attributes)| {
            insert.ends_with('\n')
                && attributes
                    .as_ref()
                    .is_some_and(|a| a.iter().any(|(k, v)| is_sentinel_attr(k, v)))
        })
}

fn read_text(text: &LoroText) -> LinkedText {
    let delta = text.to_delta();
    let sentinel = has_sentinel_newline(&delta);
    let mut result = LinkedText::default();
    let mut start = 0;
    for op in delta {
        let TextDelta::Insert { insert, attributes } = op else {
            continue;
        };
        let end = start + insert.chars().count();
        if let Some(LoroValue::String(id)) = attributes.as_ref().and_then(|a| a.get(ENTRY_MARK))
            && let Ok(entry) = EntryId::parse(id.as_str())
            && start < end
        {
            let manual = matches!(
                attributes.as_ref().and_then(|a| a.get(MANUAL_MARK)),
                Some(LoroValue::Bool(true))
            );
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
        result.text.push_str(&insert);
        start = end;
    }
    if sentinel {
        debug_assert!(result.text.ends_with('\n'));
        result.text.pop();
        let max_len = result.text.chars().count();
        for link in &mut result.links {
            link.end = link.end.min(max_len);
        }
        result.links.retain(|link| link.start < link.end);
    }
    result
}

pub(super) fn read(map: &LoroMap, key: &str) -> Option<LinkedText> {
    match map.get(key)? {
        ValueOrContainer::Container(Container::Text(text)) => Some(read_text(&text)),
        _ => None,
    }
}

/// Each character's link: its entry and whether it was picked with @.
fn targets(text: &LinkedText) -> Vec<Option<(&EntryId, bool)>> {
    let mut entries = Vec::new();
    for link in &text.links {
        entries.resize(link.start, None);
        entries.extend(repeat_n(
            Some((&link.entry, link.manual)),
            link.end - link.start,
        ));
    }
    entries.resize(text.text.chars().count(), None);
    entries
}

pub(super) fn write(map: &LoroMap, key: &str, value: &LinkedText) -> Result<()> {
    let text = match map.get(key) {
        Some(ValueOrContainer::Container(Container::Text(text))) => text,
        _ => map.ensure_mergeable_text(key)?,
    };
    update(&text, value)
}

pub(super) fn seed_projection(map: &LoroMap, value: &LinkedText) -> Result<()> {
    // Devices can first see different versions of the same prose line.
    // Let the record choose one seeded body. Subsequent edits to that
    // body merge as text operations on its container.
    let text = map.insert_container("body", LoroText::new())?;
    update(&text, value)
}

fn update(text: &LoroText, value: &LinkedText) -> Result<()> {
    value
        .validate()
        .map_err(|_| DocError::NotInProfile("invalid entry link range"))?;
    let had_sentinel = has_sentinel_newline(&text.to_delta());
    // Diff the characters before changing their marks. Writing the full
    // value as one register (or replacing all the characters) would lose
    // concurrent edits to different parts of the same field.
    if had_sentinel {
        // Keep the trailing sentinel `\n` and its block attributes intact so
        // plain Agent updates and autolink backfill never corrupt rich blocks.
        let target = format!("{}\n", value.text);
        text.update(&target, Default::default())
            .map_err(|_| DocError::NotInProfile("linked text update timed out"))?;
        if !has_sentinel_newline(&text.to_delta()) {
            let total = target.chars().count();
            text.mark(total - 1..total, block::ID, COMMENT_BLOCK_SENTINEL)?;
        }
    } else {
        text.update(&value.text, Default::default())
            .map_err(|_| DocError::NotInProfile("linked text update timed out"))?;
    }
    let actual = read_text(text);
    let changes: Vec<_> = targets(&actual).into_iter().zip(targets(value)).collect();
    let mut start = 0;
    while start < changes.len() {
        let (have, want) = changes[start];
        if have == want {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < changes.len() && changes[end].0 != want && changes[end].1 == want {
            end += 1;
        }
        match want {
            Some((entry, manual)) => {
                text.mark(start..end, ENTRY_MARK, entry.as_str())?;
                if manual {
                    text.mark(start..end, MANUAL_MARK, true)?;
                } else {
                    text.unmark(start..end, MANUAL_MARK)?;
                }
            }
            None => {
                text.unmark(start..end, ENTRY_MARK)?;
                text.unmark(start..end, MANUAL_MARK)?;
            }
        }
        start = end;
    }
    Ok(())
}

fn decode_rich_marks<S: BuildHasher>(attrs: Option<&HashMap<String, LoroValue, S>>) -> RichMarks {
    let Some(attrs) = attrs else {
        return RichMarks::default();
    };
    let mut marks = RichMarks::default();
    if let Some(v) = attrs.get(inline::BOLD) {
        marks.bold = truthy(v);
    }
    if let Some(v) = attrs.get(inline::ITALIC) {
        marks.italic = truthy(v);
    }
    if let Some(v) = attrs.get(inline::UNDERLINE) {
        marks.underline = truthy(v);
    }
    if let Some(v) = attrs.get(inline::STRIKE) {
        marks.strike = truthy(v);
    }
    if let Some(v) = attrs.get(inline::CODE) {
        marks.code = truthy(v);
    }
    if let Some(s) = attrs.get(inline::HIGHLIGHT).and_then(as_str) {
        marks.highlight = Some(s.to_owned());
    }
    if let Some(s) = attrs.get(inline::LINK).and_then(as_str) {
        marks.link = Some(s.to_owned());
    }
    if let Some(id) = attrs.get(ENTRY_MARK).and_then(as_str)
        && EntryId::parse(id).is_ok()
    {
        marks.entity = Some(id.to_owned());
        marks.entity_manual = matches!(attrs.get(MANUAL_MARK), Some(LoroValue::Bool(true)));
    }
    marks
}

fn decode_rich_block_style<S: BuildHasher>(
    attrs: Option<&HashMap<String, LoroValue, S>>,
) -> RichBlockStyle {
    let Some(attrs) = attrs else {
        return RichBlockStyle::default();
    };
    let mut style = RichBlockStyle::default();
    if let Some(v) = attrs.get(block::QUOTE) {
        style.quote = truthy(v);
    }
    if let Some(s) = attrs.get(block::LIST).and_then(as_str) {
        style.list = RichListKind::parse(s);
    }
    if let Some(v) = attrs.get(block::LIST_LEVEL).and_then(as_i64) {
        style.list_level = v.clamp(0, i64::from(MAX_INDENT)) as u8;
    }
    if let Some(v) = attrs.get(block::CHECKED) {
        style.checked = truthy(v);
    }
    if let Some(v) = attrs.get(block::INDENT).and_then(as_i64) {
        style.indent = v.clamp(0, i64::from(MAX_INDENT)) as u8;
    }
    style.normalized()
}

pub(super) fn read_rich_text(text: &LoroText) -> RichText {
    let delta = text.to_delta();
    let has_content = delta
        .iter()
        .any(|op| matches!(op, TextDelta::Insert { insert, .. } if !insert.is_empty()));
    if !has_content {
        return RichText::default();
    }
    let sentinel = has_sentinel_newline(&delta);
    let mut blocks: Vec<RichBlock> = Vec::new();
    let mut cur_runs: Vec<RichRun> = Vec::new();

    for op in &delta {
        let TextDelta::Insert { insert, attributes } = op else {
            continue;
        };
        if insert.is_empty() {
            continue;
        }
        let inline_marks = decode_rich_marks(attributes.as_ref());
        let block_style = decode_rich_block_style(attributes.as_ref());
        for (i, piece) in insert.split('\n').enumerate() {
            if i > 0 {
                blocks.push(RichBlock {
                    style: block_style.clone(),
                    runs: std::mem::take(&mut cur_runs),
                });
            }
            if !piece.is_empty() {
                push_run(&mut cur_runs, piece, &inline_marks);
            }
        }
    }

    if !sentinel {
        blocks.push(RichBlock {
            style: RichBlockStyle::default(),
            runs: cur_runs,
        });
    }

    RichText { blocks }.normalized()
}

pub(super) fn read_rich(map: &LoroMap, key: &str) -> Option<RichText> {
    match map.get(key)? {
        ValueOrContainer::Container(Container::Text(text)) => Some(read_rich_text(&text)),
        _ => None,
    }
}

pub(super) fn write_rich(map: &LoroMap, key: &str, value: &RichText) -> Result<()> {
    let text = match map.get(key) {
        Some(ValueOrContainer::Container(Container::Text(text))) => text,
        _ => map.ensure_mergeable_text(key)?,
    };
    update_rich(&text, value)
}

/// Diff and apply [`RichText`] into `text` with minimal character and mark
/// operations so concurrent edits on disjoint spans or marks merge cleanly.
pub(super) fn update_rich(text: &LoroText, value: &RichText) -> Result<()> {
    let value = value.normalized();
    for block in &value.blocks {
        for run in &block.runs {
            if let Some(id) = run.marks.entity.as_deref() {
                EntryId::parse(id)
                    .map_err(|_| DocError::NotInProfile("invalid entity id in rich text"))?;
            }
        }
    }

    let has_block_styles = value.has_block_styles();
    let mut target = String::new();
    let mut want: [Vec<Option<LoroValue>>; 15] = std::array::from_fn(|_| Vec::new());

    for (block_idx, block) in value.blocks.iter().enumerate() {
        for run in &block.runs {
            let count = run.text.chars().count();
            if count == 0 {
                continue;
            }
            target.push_str(&run.text);
            let m = &run.marks;
            want[K_BOLD].extend(repeat_n(m.bold.then_some(LoroValue::Bool(true)), count));
            want[K_ITALIC].extend(repeat_n(m.italic.then_some(LoroValue::Bool(true)), count));
            want[K_UNDERLINE].extend(repeat_n(
                m.underline.then_some(LoroValue::Bool(true)),
                count,
            ));
            want[K_STRIKE].extend(repeat_n(m.strike.then_some(LoroValue::Bool(true)), count));
            want[K_CODE].extend(repeat_n(m.code.then_some(LoroValue::Bool(true)), count));
            want[K_HIGHLIGHT].extend(repeat_n(m.highlight.as_deref().map(LoroValue::from), count));
            want[K_LINK].extend(repeat_n(m.link.as_deref().map(LoroValue::from), count));
            want[K_ENTITY].extend(repeat_n(m.entity.as_deref().map(LoroValue::from), count));
            want[K_ENTITY_MANUAL].extend(repeat_n(
                (m.entity.is_some() && m.entity_manual).then_some(LoroValue::Bool(true)),
                count,
            ));
            for slot in &mut want[K_BID..=K_INDENT] {
                slot.extend(repeat_n(None, count));
            }
        }

        let needs_nl = has_block_styles || block_idx + 1 < value.blocks.len();
        if needs_nl {
            target.push('\n');
            for slot in &mut want[K_BOLD..=K_ENTITY_MANUAL] {
                slot.push(None);
            }
            if has_block_styles {
                let s = &block.style;
                want[K_BID].push(Some(LoroValue::from(COMMENT_BLOCK_SENTINEL)));
                want[K_QUOTE].push(s.quote.then_some(LoroValue::Bool(true)));
                want[K_LIST].push(s.list.map(|l| LoroValue::from(l.as_str())));
                want[K_LIST_LEVEL].push(
                    (s.list.is_some() && s.list_level > 0)
                        .then(|| LoroValue::I64(i64::from(s.list_level))),
                );
                want[K_CHECKED].push(
                    (s.list == Some(RichListKind::Task) && s.checked)
                        .then_some(LoroValue::Bool(true)),
                );
                want[K_INDENT].push((s.indent > 0).then(|| LoroValue::I64(i64::from(s.indent))));
            } else {
                for slot in &mut want[K_BID..=K_INDENT] {
                    slot.push(None);
                }
            }
        }
    }

    text.update(&target, Default::default())
        .map_err(|_| DocError::NotInProfile("rich text update timed out"))?;
    let len = want[0].len();
    if len == 0 {
        return Ok(());
    }

    let mut have: [Vec<Option<LoroValue>>; 15] = std::array::from_fn(|_| Vec::with_capacity(len));
    for op in text.to_delta() {
        let TextDelta::Insert { insert, attributes } = op else {
            continue;
        };
        let count = insert.chars().count();
        if count == 0 {
            continue;
        }
        for (ki, &key) in MANAGED_KEYS.iter().enumerate() {
            let val = attributes
                .as_ref()
                .and_then(|a| a.get(key))
                .filter(|v| !v.is_null())
                .cloned();
            have[ki].extend(repeat_n(val, count));
        }
    }

    for (ki, &key) in MANAGED_KEYS.iter().enumerate() {
        let cur = &have[ki];
        let desired = &want[ki];
        let mut start = 0;
        while start < len {
            if cur[start] == desired[start] {
                start += 1;
                continue;
            }
            let target_val = &desired[start];
            let mut end = start + 1;
            while end < len && cur[end] != desired[end] && &desired[end] == target_val {
                end += 1;
            }
            match target_val {
                Some(v) => text.mark(start..end, key, v.clone())?,
                None => text.unmark(start..end, key)?,
            }
            start = end;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use loro::{LoroDoc, event::Diff};

    use super::*;

    #[test]
    fn prepending_paragraph_emits_zero_spurious_bid_rewrites_on_existing_paragraphs() {
        let doc = LoroDoc::new();
        crate::schema::configure(&doc);
        let text = doc.get_text("body");

        let initial = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "first".into(),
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
                        text: "second".into(),
                        marks: RichMarks::default(),
                    }],
                },
            ],
        };
        update_rich(&text, &initial).unwrap();
        doc.commit();
        let before = doc.oplog_frontiers();

        let prepended = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle::default(),
                    runs: vec![RichRun {
                        text: "zero".into(),
                        marks: RichMarks::default(),
                    }],
                },
                initial.blocks[0].clone(),
                initial.blocks[1].clone(),
            ],
        };
        update_rich(&text, &prepended).unwrap();
        doc.commit();

        assert_eq!(read_rich_text(&text), prepended);
        assert_eq!(read_text(&text), prepended.to_linked());

        let diff = doc.diff(&before, &doc.oplog_frontiers()).unwrap();
        let ops: Vec<&TextDelta> = diff
            .iter()
            .filter_map(|(_, change)| match change {
                Diff::Text(deltas) => Some(deltas.iter()),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(!ops.is_empty());
        assert!(
            !ops.iter().any(|op| matches!(
                op,
                TextDelta::Retain {
                    attributes: Some(_),
                    ..
                }
            )),
            "prepending paragraph 0 must not rewrite marks on trailing paragraphs: {ops:?}"
        );
    }

    #[test]
    fn consecutive_empty_styled_paragraphs_round_trip_with_constant_sentinel() {
        let doc = LoroDoc::new();
        crate::schema::configure(&doc);
        let text = doc.get_text("body");

        let rich = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: false,
                        ..Default::default()
                    },
                    runs: Vec::new(),
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: false,
                        ..Default::default()
                    },
                    runs: Vec::new(),
                },
                RichBlock::default(),
                RichBlock::default(),
            ],
        };
        update_rich(&text, &rich).unwrap();
        assert_eq!(read_rich_text(&text), rich);
        assert_eq!(read_text(&text), rich.to_linked());
    }
}
