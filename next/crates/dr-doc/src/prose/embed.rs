//! Table and file embeds: a U+FFFC placeholder in the body plus an entry
//! in the `embeds` map (`loro-schema.md`).

use std::collections::BTreeMap;

use dr_model::id::{AssetId, EmbedId};
use dr_model::pos::{PosKey, cmp_pos};
use dr_model::v3::{EmbedAlign, EmbedSize};
use loro::{LoroMap, LoroText, LoroValue, ValueOrContainer};

use crate::error::Result;

/// A table entry's key: `true` when its first row is the header row
/// (2026-12-17). Absent (every table written before it): no header row.
pub const HEADER_ROW: &str = "header_row";

/// What an embed is.
#[derive(Clone, Debug, PartialEq)]
pub enum EmbedKind {
    /// A table; rows and columns are added through [`TableWriter`].
    Table,
    /// A file (`assets`) shown inline (`kernel-v5.md` §6 & §10).
    Asset(AssetId),
}

/// One table row or column.
#[derive(Clone, Debug, PartialEq)]
pub struct TableLine {
    pub id: String,
    /// Position key; a missing one sorts last.
    pub pos: Option<PosKey>,
}

/// How an embedded image shows: its size, where it sits and its caption
/// (`kernel-v5.md` §6). Unset size and alignment read as the defaults
/// (medium, centred) when drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileEmbedLook {
    pub size: Option<EmbedSize>,
    pub align: Option<EmbedAlign>,
    /// The caption under the image (empty: none).
    pub caption: String,
}

impl FileEmbedLook {
    pub fn is_empty(&self) -> bool {
        self.size.is_none() && self.align.is_none() && self.caption.is_empty()
    }
}

/// An embed as read.
#[derive(Clone, Debug, PartialEq)]
pub enum EmbedView {
    Table {
        id: EmbedId,
        /// Sorted by position, ties by id.
        cols: Vec<TableLine>,
        rows: Vec<TableLine>,
        /// `(row, col) → cell text`; cells whose row or column is gone are
        /// left out.
        cells: BTreeMap<(String, String), String>,
        /// Whether the first row is the table's header row (optional
        /// `header_row = true`; a table without the key has none).
        header_row: bool,
    },
    Asset {
        id: EmbedId,
        asset: Option<AssetId>,
        /// How an embedded image shows (`kernel-v5.md` §6); a PDF embed is a
        /// card and has none of these.
        look: FileEmbedLook,
    },
    /// A kind this version does not know.
    Other { id: EmbedId, kind: String },
}

fn sub_map(m: &LoroMap, key: &str) -> Option<LoroMap> {
    match m.get(key)? {
        ValueOrContainer::Container(loro::Container::Map(m)) => Some(m),
        _ => None,
    }
}

fn str_of(m: &LoroMap, key: &str) -> Option<String> {
    match m.get(key)? {
        ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()),
        _ => None,
    }
}

fn lines(m: Option<LoroMap>) -> Vec<TableLine> {
    let mut out = Vec::new();
    if let Some(m) = m {
        m.for_each(|k, v| {
            let pos = match &v {
                ValueOrContainer::Container(loro::Container::Map(e)) => {
                    str_of(e, "pos").and_then(|s| PosKey::parse(&s).ok())
                }
                _ => None,
            };
            out.push(TableLine {
                id: k.to_string(),
                pos,
            });
        });
    }
    out.sort_by(|a, b| cmp_pos((a.pos.as_ref(), &a.id), (b.pos.as_ref(), &b.id)));
    out
}

impl EmbedView {
    pub(crate) fn read(id: EmbedId, m: &LoroMap) -> Self {
        match str_of(m, "kind").as_deref() {
            Some("table") => {
                let cols = lines(sub_map(m, "cols"));
                let rows = lines(sub_map(m, "rows"));
                let col_ids: std::collections::HashSet<&str> =
                    cols.iter().map(|c| c.id.as_str()).collect();
                let mut cells = BTreeMap::new();
                if let Some(rm) = sub_map(m, "rows") {
                    for r in &rows {
                        let Some(row) = sub_map(&rm, &r.id) else {
                            continue;
                        };
                        let Some(cm) = sub_map(&row, "cells") else {
                            continue;
                        };
                        cm.for_each(|c, v| {
                            if col_ids.contains(c)
                                && let ValueOrContainer::Container(loro::Container::Text(t)) = v
                            {
                                cells.insert((r.id.clone(), c.to_string()), t.to_string());
                            }
                        });
                    }
                }
                EmbedView::Table {
                    id,
                    cols,
                    rows,
                    cells,
                    header_row: matches!(
                        m.get(HEADER_ROW),
                        Some(ValueOrContainer::Value(LoroValue::Bool(true)))
                    ),
                }
            }
            Some("asset") => EmbedView::Asset {
                id,
                asset: str_of(m, "asset").and_then(|s| AssetId::parse(&s).ok()),
                look: FileEmbedLook {
                    size: str_of(m, "size").map(|s| EmbedSize::parse(&s)),
                    align: str_of(m, "align").map(|s| EmbedAlign::parse(&s)),
                    caption: str_of(m, "caption").unwrap_or_default(),
                },
            },
            other => EmbedView::Other {
                id,
                kind: other.unwrap_or_default().to_string(),
            },
        }
    }

    pub fn id(&self) -> &EmbedId {
        match self {
            EmbedView::Table { id, .. }
            | EmbedView::Asset { id, .. }
            | EmbedView::Other { id, .. } => id,
        }
    }
}

/// Writes one table's structure and cells. Every container is mergeable, so
/// two devices creating the same row or cell merge into one.
pub struct TableWriter {
    pub(crate) entry: LoroMap,
}

impl TableWriter {
    fn line(&self, which: &str, id: &str, pos: &PosKey) -> Result<LoroMap> {
        let m = self
            .entry
            .ensure_mergeable_map(which)?
            .ensure_mergeable_map(id)?;
        m.insert("pos", pos.as_str())?;
        Ok(m)
    }

    /// Add (or move) a column at position `pos`.
    pub fn add_col(&self, id: &str, pos: &PosKey) -> Result<()> {
        self.line("cols", id, pos).map(|_| ())
    }

    /// Add (or move) a row at position `pos`.
    pub fn add_row(&self, id: &str, pos: &PosKey) -> Result<()> {
        self.line("rows", id, pos).map(|_| ())
    }

    /// Makes the first row the header row, or an ordinary row again (the
    /// key is written only while on).
    pub fn set_header_row(&self, on: bool) -> Result<()> {
        if on {
            self.entry.insert(HEADER_ROW, true)?;
        } else if self.entry.get(HEADER_ROW).is_some() {
            self.entry.delete(HEADER_ROW)?;
        }
        Ok(())
    }

    pub fn remove_row(&self, id: &str) -> Result<()> {
        self.entry.ensure_mergeable_map("rows")?.delete(id)?;
        Ok(())
    }

    pub fn remove_col(&self, id: &str) -> Result<()> {
        self.entry.ensure_mergeable_map("cols")?.delete(id)?;
        Ok(())
    }

    /// The text of one cell (created on first use). Inline marks only; line
    /// breaks are U+2028.
    pub fn cell(&self, row: &str, col: &str) -> Result<LoroText> {
        Ok(self
            .entry
            .ensure_mergeable_map("rows")?
            .ensure_mergeable_map(row)?
            .ensure_mergeable_map("cells")?
            .ensure_mergeable_text(col)?)
    }

    /// Replace a cell's text.
    pub fn set_cell(&self, row: &str, col: &str, text: &str) -> Result<()> {
        let t = self.cell(row, col)?;
        t.update(text, Default::default())
            .map_err(|_| loro::LoroError::ArgErr("cell update timed out".into()))?;
        Ok(())
    }

    /// Remove a cell entry from a row so it reads as unset.
    pub fn remove_cell(&self, row: &str, col: &str) -> Result<()> {
        if let Some(rm) = sub_map(&self.entry, "rows")
            && let Some(r) = sub_map(&rm, row)
            && let Some(cm) = sub_map(&r, "cells")
            && cm.get(col).is_some()
        {
            cm.delete(col)?;
        }
        Ok(())
    }
}
