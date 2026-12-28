//! gpui-prose's edits (raw Loro keys and values) as `dr-doc` transactions.
//!
//! The editor speaks the storage format's keys (`bold`, `heading`,
//! `entity:<id>` …) because it reads the body text raw. Every write still
//! goes through `dr-doc`'s typed transaction, so the rules live in one place:
//! Enter moves the block id, a pasted paragraph gets a fresh id, inline marks
//! never sit on a newline, a style the profile does not allow is refused.

use std::ops::Range;

use dr_doc::prose::{ProseTxn, StyleKey};
use dr_doc::schema::{block, inline};
use dr_model::id::CommentId;
use dr_model::kind::ListKind;
use dr_model::prose::{Align, EntityLink, Heading, InlineStyle, MAX_INDENT, OBJECT_CHAR};
use gpui_prose::text::{Edit, EditResult, TextOp, source::MarkOverride};
use loro::LoroValue;

/// An [`Edit`] that owns its data, so it can travel to the document holder's
/// thread.
#[derive(Clone, Debug)]
pub enum OwnedEdit {
    Replace {
        range: Range<usize>,
        text: String,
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
        key: String,
        value: Option<LoroValue>,
    },
    Mark {
        range: Range<usize>,
        key: String,
        value: LoroValue,
    },
    Unmark {
        range: Range<usize>,
        key: String,
    },
    /// The empty paragraph at `at` becomes embed `id`'s, with what was
    /// copied.
    Embed {
        at: usize,
        id: dr_model::id::EmbedId,
        embed: Box<crate::clipboard::CopiedEmbed>,
    },
}

impl From<Edit<'_>> for OwnedEdit {
    fn from(edit: Edit<'_>) -> Self {
        match edit {
            Edit::Replace {
                range,
                text,
                overrides,
            } => OwnedEdit::Replace {
                range,
                // An embed's placeholder is never text: other programs put
                // one in the plain text where a picture was.
                text: text.replace(OBJECT_CHAR, ""),
                overrides: overrides.to_vec(),
            },
            Edit::Delete { range } => OwnedEdit::Delete { range },
            Edit::Split { at } => OwnedEdit::Split { at },
            Edit::SetBlockAttr {
                newline,
                key,
                value,
            } => OwnedEdit::SetBlockAttr {
                newline,
                key: key.to_owned(),
                value,
            },
            Edit::Mark { range, key, value } => OwnedEdit::Mark {
                range,
                key: key.to_owned(),
                value,
            },
            Edit::Unmark { range, key } => OwnedEdit::Unmark {
                range,
                key: key.to_owned(),
            },
        }
    }
}

/// An edit with its places in the text it was made for ([`over`]).
pub(crate) trait Placed: Sized {
    /// The edit after `op`.
    fn after(self, op: &TextOp) -> Self;
    /// What the edit does to positions.
    fn op(&self) -> Option<TextOp>;
}

impl Placed for OwnedEdit {
    fn after(mut self, op: &TextOp) -> OwnedEdit {
        match &mut self {
            OwnedEdit::Replace { range, .. }
            | OwnedEdit::Delete { range }
            | OwnedEdit::Mark { range, .. }
            | OwnedEdit::Unmark { range, .. } => {
                *range = op.transform(range.start)..op.transform(range.end);
            }
            OwnedEdit::Split { at } | OwnedEdit::Embed { at, .. } => *at = op.transform(*at),
            // The paragraph's own line break: what goes in right before it
            // pushes it on.
            OwnedEdit::SetBlockAttr { newline, .. } => {
                *newline = op.transform(*newline + 1).saturating_sub(1)
            }
        }
        self
    }

    fn op(&self) -> Option<TextOp> {
        let (pos, deleted, inserted) = match self {
            OwnedEdit::Replace { range, text, .. } => {
                (range.start, range.len(), text.chars().count())
            }
            OwnedEdit::Delete { range } => (range.start, range.len(), 0),
            OwnedEdit::Split { at } | OwnedEdit::Embed { at, .. } => (*at, 0, 1),
            _ => return None,
        };
        Some(TextOp {
            pos,
            deleted,
            inserted,
        })
    }
}

/// `edits` (each where the ones before it left the text), made on a text
/// that lacks `others`, for the text that has them: the positions the editor
/// would have given had it seen the others' changes first.
pub(crate) fn over<E: Placed>(edits: Vec<E>, mut others: Vec<TextOp>) -> Vec<E> {
    if others.is_empty() {
        return edits;
    }
    edits
        .into_iter()
        .map(|mut edit| {
            for other in &mut others {
                let own = edit.op();
                edit = edit.after(other);
                if let Some(own) = own {
                    *other = after_own(other, &own);
                }
            }
            edit
        })
        .collect()
}

/// `op` on the text that already has `own`. Where both put text at one
/// place, the author's stands first ([`TextOp::transform`]).
fn after_own(op: &TextOp, own: &TextOp) -> TextOp {
    let at = |offset: usize| match offset == own.pos {
        true => offset + own.inserted,
        false => own.transform(offset),
    };
    let start = at(op.pos);
    let end = own.transform(op.pos + op.deleted).max(start);
    TextOp {
        pos: start,
        deleted: op.deleted.min(end - start),
        inserted: op.inserted,
    }
}

/// Versioned body edits retain opaque entity mark values instead of decoding
/// them through the legacy link type.
pub fn apply_v3(txn: &mut ProseTxn<'_>, edit: OwnedEdit) -> dr_doc::Result<EditResult> {
    apply_inner(txn, edit)
}

fn apply_inner(txn: &mut ProseTxn<'_>, edit: OwnedEdit) -> dr_doc::Result<EditResult> {
    let mut result = EditResult::default();
    match edit {
        OwnedEdit::Replace {
            range,
            text,
            overrides,
        } => {
            let deleted = delete(txn, range)?;
            if !deleted.is_empty() {
                result.deleted.push((deleted.start, deleted.len()));
            }
            let at = deleted.start;
            let end = if text.is_empty() {
                at
            } else {
                txn.insert_paragraphs(at, &text)?
            };
            for (key, value) in &overrides {
                match value {
                    Some(value) => mark(txn, at..end, key, value)?,
                    None => unmark(txn, at..end, key)?,
                }
            }
            result.inserted = at..end;
            result.caret = end;
        }
        OwnedEdit::Delete { range } => {
            let deleted = delete(txn, range)?;
            if !deleted.is_empty() {
                result.deleted.push((deleted.start, deleted.len()));
            }
            result.inserted = deleted.start..deleted.start;
            result.caret = deleted.start;
        }
        OwnedEdit::Split { at } => {
            let caret = txn.split(at)?;
            result.inserted = at..caret;
            result.caret = caret;
        }
        OwnedEdit::SetBlockAttr {
            newline,
            key,
            value,
        } => {
            set_block_attr(txn, newline, &key, value.as_ref())?;
            result.caret = newline;
        }
        OwnedEdit::Mark { range, key, value } => {
            mark(txn, range.clone(), &key, &value)?;
            result.caret = range.end;
        }
        OwnedEdit::Unmark { range, key } => {
            unmark(txn, range.clone(), &key)?;
            result.caret = range.end;
        }
        OwnedEdit::Embed { at, id, embed } => {
            embed.write(txn, at, &id)?;
            result.inserted = at..at + 1;
            result.caret = at + 1;
        }
    }
    Ok(result)
}

/// Deletes `range`, clamped so the final newline stays; returns what was
/// deleted.
fn delete(txn: &mut ProseTxn<'_>, range: Range<usize>) -> dr_doc::Result<Range<usize>> {
    let last = txn.view().len().saturating_sub(1);
    let end = range.end.min(last);
    let start = range.start.min(end);
    if start < end {
        txn.delete(start..end)?;
    }
    Ok(start..end)
}

fn truthy(v: &LoroValue) -> bool {
    !matches!(v, LoroValue::Null | LoroValue::Bool(false))
}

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

/// The typed style a raw inline key and value stand for (`None`: not a
/// style, or a value that clears it).
pub fn inline_style(key: &str, value: &LoroValue) -> Option<InlineStyle> {
    if !truthy(value) {
        return None;
    }
    Some(match key {
        inline::BOLD => InlineStyle::Bold,
        inline::ITALIC => InlineStyle::Italic,
        inline::UNDERLINE => InlineStyle::Underline,
        inline::STRIKE => InlineStyle::Strike,
        inline::LINK => InlineStyle::Link(as_str(value)?.to_owned()),
        inline::HIGHLIGHT => InlineStyle::Highlight(as_str(value)?.to_owned()),
        inline::CODE => InlineStyle::Code,
        _ => return None,
    })
}

fn style_key(key: &str) -> Option<StyleKey> {
    Some(match key {
        inline::BOLD => StyleKey::Bold,
        inline::ITALIC => StyleKey::Italic,
        inline::UNDERLINE => StyleKey::Underline,
        inline::STRIKE => StyleKey::Strike,
        inline::LINK => StyleKey::Link,
        inline::HIGHLIGHT => StyleKey::Highlight,
        inline::CODE => StyleKey::Code,
        _ => return None,
    })
}

/// The raw value `dr-doc` stores for an entity link (for tests and for
/// building links in the editor).
pub fn entity_value(link: &EntityLink) -> LoroValue {
    let mut m: Vec<(String, LoroValue)> = vec![("kind".into(), link.kind.as_str().into())];
    if let Some(b) = &link.block {
        m.push(("block".into(), b.as_str().into()));
    }
    if let Some(b) = &link.end_block {
        m.push(("end_block".into(), b.as_str().into()));
    }
    if link.manual {
        m.push((dr_model::prose::LINK_MANUAL.into(), true.into()));
    }
    LoroValue::Map(m.into())
}

fn mark(
    txn: &mut ProseTxn<'_>,
    range: Range<usize>,
    key: &str,
    value: &LoroValue,
) -> dr_doc::Result<()> {
    if range.is_empty() || block::is_block_key(key) {
        return Ok(());
    }
    if inline::entity_target(key).is_some() {
        let marks = dr_doc::prose::v3::EntityLinkMarksV3::from_marks(
            range.len(),
            vec![(0..range.len(), key.to_owned(), value.clone())],
        )?;
        // Apply only this key; the raw API replaces all entity marks in
        // its interval, so retain overlapping targets from the same view.
        let current = txn.view().copy_entity_links_v3(range.clone())?;
        let mut keep = current.marks().to_vec();
        keep.retain(|(_, k, _)| k != key);
        keep.extend_from_slice(marks.marks());
        let marks = dr_doc::prose::v3::EntityLinkMarksV3::from_marks(range.len(), keep)?;
        return txn.apply_entity_links_v3(range.start, &marks);
    }
    match inline_style(key, value) {
        Some(style) => txn.set_style(range, &style),
        None if !truthy(value) => unmark(txn, range, key),
        None => {
            log::warn!("dr-editor: no typed style for the mark {key:?}; not written");
            Ok(())
        }
    }
}

fn unmark(txn: &mut ProseTxn<'_>, range: Range<usize>, key: &str) -> dr_doc::Result<()> {
    if range.is_empty() || block::is_block_key(key) {
        return Ok(());
    }
    if let Some(target) = inline::entity_target(key) {
        return txn.unlink_entity(range, target);
    }
    match style_key(key) {
        Some(k) => txn.clear_style(range, k),
        None => {
            log::warn!("dr-editor: no typed style for the mark {key:?}; not cleared");
            Ok(())
        }
    }
}

/// Sets one paragraph attribute through `dr-doc`. The heading goes through
/// the narrowest write (`set_heading`); the others rewrite the paragraph's
/// typed attributes with one field changed.
fn set_block_attr(
    txn: &mut ProseTxn<'_>,
    newline: usize,
    key: &str,
    value: Option<&LoroValue>,
) -> dr_doc::Result<()> {
    if key == block::ID {
        return Ok(());
    }
    let mut attrs = txn.view().paragraph_at(newline)?.attrs;
    if key == block::HEADING {
        let level = value.and_then(as_i64).and_then(Heading::from_level);
        // Unchanged: no write, so no undo step that does nothing.
        if attrs.heading == level {
            return Ok(());
        }
        return txn.set_heading(newline, level);
    }
    let on = value.is_some_and(truthy);
    match key {
        block::QUOTE => attrs.quote = on,
        block::RULE => attrs.rule = on,
        block::INDENT => {
            attrs.indent = value
                .and_then(as_i64)
                .unwrap_or(0)
                .clamp(0, MAX_INDENT as i64) as u8;
        }
        block::ALIGN => {
            attrs.align = value
                .and_then(as_str)
                .map(Align::from_stored)
                .unwrap_or_default();
        }
        // Lists (material notes; dr-doc drops them elsewhere): the kind,
        // the level, a task's tick and the TODO it is linked to.
        block::LIST => attrs.list = value.and_then(as_str).map(ListKind::parse),
        block::LIST_LEVEL => {
            attrs.list_level = value.and_then(as_i64).unwrap_or(0).clamp(0, 8) as u32;
        }
        block::CHECKED => attrs.checked = on,
        block::TODO => {
            attrs.todo = value
                .and_then(as_str)
                .and_then(|s| CommentId::parse(s).ok());
        }
        // Code blocks (their language, maybe empty) and callouts (their
        // kind), also notes only.
        block::CODE_BLOCK => attrs.code_block = value.and_then(as_str).map(str::to_owned),
        block::CALLOUT => attrs.callout = value.and_then(as_str).map(str::to_owned),
        _ => {
            log::warn!("dr-editor: the paragraph attribute {key:?} is not editable here");
            return Ok(());
        }
    }
    // dr-doc writes only the keys that change.
    txn.set_block_attrs(newline, &attrs)
}
