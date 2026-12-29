//! An embed (a table, a file) on the clipboard, inside copied text: in the
//! metadata, in order, one for each U+FFFC of the copied text. The plain
//! text beside it has the embed's own text in that place (a table's rows, a
//! file's name), for other programs and for a place that takes no embeds.
use dr_doc::prose::{EmbedKind, FileEmbedLook, ProseTxn};
use dr_model::id::{AssetId, EmbedId};
use dr_model::v3::{EmbedAlign, EmbedSize};
use serde_json::{Value, json};

use super::{decode_marks, encode_marks, escape_html, inline_html, validate};
use crate::table::clip::{GridMarks, marks_at, to_tsv};

#[derive(Clone, Debug, PartialEq)]
pub enum CopiedEmbed {
    Table {
        cells: Vec<Vec<String>>,
        marks: GridMarks,
        /// Its first row is a header row.
        header: bool,
    },
    /// A file of `book`'s library: pasted into another book it is brought
    /// along first ([`crate::prose_files`]).
    File {
        book: String,
        asset: AssetId,
        look: FileEmbedLook,
        name: String,
    },
}

impl CopiedEmbed {
    /// It as text.
    pub(crate) fn text(&self) -> String {
        match self {
            CopiedEmbed::Table { cells, .. } => to_tsv(cells),
            CopiedEmbed::File { name, .. } => name.clone(),
        }
    }

    pub(super) fn html(&self) -> String {
        let CopiedEmbed::Table {
            cells,
            marks,
            header,
        } = self
        else {
            return format!("<p>{}</p>", escape_html(&self.text()));
        };
        let mut out = String::from("<table>");
        for (r, row) in cells.iter().enumerate() {
            let tag = if r == 0 && *header { "th" } else { "td" };
            out.push_str("<tr>");
            for (c, cell) in row.iter().enumerate() {
                let marks: Vec<_> = marks_at(marks, r, c)
                    .iter()
                    .map(|(a, b, key, value)| (*a..*b, key.clone(), value.clone()))
                    .collect();
                out.push_str(&format!("<{tag}>{}</{tag}>", inline_html(cell, &marks)));
            }
            out.push_str("</tr>");
        }
        out + "</table>"
    }

    pub(super) fn encode(&self) -> Result<Value, String> {
        Ok(match self {
            CopiedEmbed::Table {
                cells,
                marks,
                header,
            } => {
                let marks = marks
                    .iter()
                    .map(|row| row.iter().map(|m| encode_marks(m)).collect())
                    .collect::<Result<Vec<Vec<_>>, _>>()?;
                json!({"kind": "table", "cells": cells, "marks": marks, "header": header})
            }
            CopiedEmbed::File {
                book,
                asset,
                look,
                name,
            } => json!({
                "kind": "file",
                "book": book,
                "asset": asset.as_str(),
                "name": name,
                "size": look.size.as_ref().map(EmbedSize::as_str),
                "align": look.align.as_ref().map(EmbedAlign::as_str),
                "caption": look.caption,
            }),
        })
    }

    pub(super) fn decode(value: &Value) -> Result<CopiedEmbed, String> {
        let bad = || "invalid clipboard embed".to_owned();
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        match value["kind"].as_str() {
            Some("table") => {
                let cells: Vec<Vec<String>> =
                    serde_json::from_value(value["cells"].clone()).map_err(|_| bad())?;
                let marks = value["marks"]
                    .as_array()
                    .ok_or_else(bad)?
                    .iter()
                    .map(|row| {
                        row.as_array()
                            .ok_or_else(bad)?
                            .iter()
                            .map(decode_marks)
                            .collect()
                    })
                    .collect::<Result<GridMarks, String>>()?;
                for (r, row) in marks.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        let text = cells.get(r).and_then(|r| r.get(c)).ok_or_else(bad)?;
                        validate(text, cell)?;
                    }
                }
                Ok(CopiedEmbed::Table {
                    cells,
                    marks,
                    header: value["header"].as_bool().ok_or_else(bad)?,
                })
            }
            Some("file") => Ok(CopiedEmbed::File {
                book: text("book").ok_or_else(bad)?,
                asset: AssetId::parse(&text("asset").ok_or_else(bad)?).map_err(|_| bad())?,
                look: FileEmbedLook {
                    size: text("size").map(|s| EmbedSize::parse(&s)),
                    align: text("align").map(|s| EmbedAlign::parse(&s)),
                    caption: text("caption").unwrap_or_default(),
                },
                name: text("name").ok_or_else(bad)?,
            }),
            _ => Err(bad()),
        }
    }

    /// Makes the empty paragraph at `at` this embed's, as embed `id`.
    pub(crate) fn write(
        &self,
        txn: &mut ProseTxn<'_>,
        at: usize,
        id: &EmbedId,
    ) -> dr_doc::Result<()> {
        match self {
            CopiedEmbed::Table {
                cells,
                marks,
                header,
            } => {
                let table = txn.fill_embed(at, id, &EmbedKind::Table)?;
                crate::table::write_grid(&table, cells, marks)?;
                table.set_header_row(*header)
            }
            CopiedEmbed::File { asset, look, .. } => {
                txn.fill_embed(at, id, &EmbedKind::Asset(asset.clone()))?;
                txn.set_file_embed_look(id, look)
            }
        }
    }
}
