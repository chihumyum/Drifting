//! A left Tab's layout choice while the column fills, and the scope shared
//! by its canvases.
//!
//! The author, 2026-12-03: 「左栏铺满模式list 似乎没什么意义，grid也是。」
//! So the filled column has three ([`FillLayout`]: the board, the islands,
//! the relations), which each Tab remembers on this device
//! (`BookLayout::tab_fill_layouts`); it does not change the entry's stored
//! `display`, which gives the first choice.
//!
//! The column as it usually is has no choice (2026-12-05, the author, on
//! the r1205 prototype: the list and the grid go): a Tab shows the compact
//! index ([`COMPACT_DISPLAY`]), the book Tab its own list of the book's
//! order. What a Tab was switched to before (`tab_unfilled_layouts`, never
//! in a published build) is not read.
use std::collections::BTreeMap;

use dr_i18n::Key;
use dr_i18n::keys;
use dr_workspace::commands::v3::types::{ProjectTab, TabMount};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{book::v3::BookV3, pages::PageViewHost};

/// The level display kind of the left column's compact index (registered by
/// `dr-view-elements`; not a value of an entry's `display`).
pub const COMPACT_DISPLAY: &str = "compact";

/// How a Tab shows its entries while the column is filled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillLayout {
    /// The entries as cards laid out freely, each where it was put.
    #[default]
    Board,
    Island,
    Relation,
}

impl FillLayout {
    pub const ALL: [Self; 3] = [Self::Board, Self::Island, Self::Relation];

    /// What a Tab fills as before it was ever switched: island collections
    /// open on their relation canvas (the 「要素」 of the writing template,
    /// as since 2026-11-04); everything else on its board (a grid's tiles
    /// stand on the board in the same order, three to a line, until moved).
    pub fn default_for(display: &str) -> Self {
        match display {
            "island" => Self::Relation,
            _ => Self::Board,
        }
    }

    /// The level display drawing it; the island and relation canvases are
    /// the Tab canvas's (`super::tab_canvas`).
    pub fn display(self) -> Option<&'static str> {
        match self {
            Self::Board => Some("board"),
            Self::Island | Self::Relation => None,
        }
    }

    pub fn label(self) -> Key {
        use keys::v3_shell as k;
        match self {
            Self::Board => k::BOARD,
            Self::Island => k::ISLANDS,
            Self::Relation => keys::super_element::layout::RELATE,
        }
    }
}

/// Reads a Tab → choice map kept on this device, leaving out what is no
/// longer a choice: a filled list or grid kept before 2026-12-04 reads as
/// never chosen (the Tab fills as its default), and the rest of the book's
/// layout is read as it was.
pub fn lenient_choices<'de, D, T>(de: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: for<'a> Deserialize<'a>,
{
    let raw = BTreeMap::<String, serde_json::Value>::deserialize(de)?;
    Ok(raw
        .into_iter()
        .filter_map(|(tab, value)| Some((tab, serde_json::from_value(value).ok()?)))
        .collect())
}

#[derive(Clone)]
pub struct TabCanvasHost {
    pub page: PageViewHost,
    pub tab: ProjectTab,
    pub layout: FillLayout,
}

/// The top of a Tab's scope. Entry Tabs contain what lives below the
/// mount and what hangs on it. Book Tabs consume the book sequence.
pub fn tab_entries(book: &BookV3, mount: &TabMount) -> Vec<String> {
    match mount {
        TabMount::Root => book.roots.clone(),
        TabMount::Book => book.book_entries(),
        TabMount::Entry { entry } => book.levels.get(entry).map_or_else(Vec::new, |level| {
            level
                .children
                .iter()
                .chain(
                    level
                        .members
                        .iter()
                        .filter(|id| !level.children.contains(id)),
                )
                .cloned()
                .collect()
        }),
        TabMount::View { .. } => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Saved {
        #[serde(default, deserialize_with = "lenient_choices")]
        fill: BTreeMap<String, FillLayout>,
    }

    #[test]
    fn a_filled_list_or_grid_kept_before_reads_as_never_chosen() {
        let saved: Saved = serde_json::from_value(serde_json::json!({
            "fill": {"a": "list", "b": "grid", "c": "board", "d": "island", "e": "relation", "f": 3}
        }))
        .unwrap();
        assert_eq!(
            saved.fill,
            BTreeMap::from([
                ("c".to_owned(), FillLayout::Board),
                ("d".to_owned(), FillLayout::Island),
                ("e".to_owned(), FillLayout::Relation),
            ])
        );
    }

    #[test]
    fn each_display_fills_as_its_own_choice() {
        assert_eq!(FillLayout::default_for("list"), FillLayout::Board);
        assert_eq!(FillLayout::default_for("grid"), FillLayout::Board);
        assert_eq!(FillLayout::default_for("board"), FillLayout::Board);
        assert_eq!(FillLayout::default_for("island"), FillLayout::Relation);
    }
}
