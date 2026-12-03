//! A left Tab's two local layout choices and the scope shared by its
//! canvases.
//!
//! The author, 2026-12-03: 「左栏不展开默认应该有列表和0.1紧凑索引两种样
//! 式」「grid模式不能横向平铺」「左栏铺满模式list 似乎没什么意义，grid也
//! 是。这两种都保留给普通左栏用。」 So the column as it usually is has three
//! ([`UnfilledLayout`]: the list, 0.1's compact index, the grid), and the
//! filled column three others ([`FillLayout`]: the board, the islands, the
//! relations). Each Tab remembers both on this device
//! (`BookLayout::tab_unfilled_layouts`, `BookLayout::tab_fill_layouts`);
//! neither changes the entry's stored `display`, which gives the first
//! choice of each.
use std::collections::BTreeMap;

use dr_i18n::Key;
use dr_i18n::keys;
use dr_workspace::commands::v3::types::{ProjectTab, TabMount};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{book::v3::BookV3, pages::PageViewHost};

/// How a Tab shows its entries while the column is not filled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnfilledLayout {
    /// The tree: a row for each entry, what lives under a level indented
    /// beneath it.
    #[default]
    List,
    /// 0.1's compact index, over the whole tree: a level stays a row of the
    /// tree (indented, folding), the entries under it that hold none are
    /// little name tiles wrapping in equal columns.
    Compact,
    /// The Tab's own entries, every one a tile, filling a line before the
    /// next begins; as many to a line as the column's width holds.
    Grid,
}

impl UnfilledLayout {
    pub const ALL: [Self; 3] = [Self::List, Self::Compact, Self::Grid];

    /// What a Tab shows before it was ever switched: its entry's `display`
    /// (a grid opens as the grid, islands as the compact index, as they
    /// did before the switch was there), else the list.
    pub fn default_for(display: &str) -> Self {
        match display {
            "grid" => Self::Grid,
            "island" => Self::Compact,
            _ => Self::List,
        }
    }

    /// The level display drawing it (`super::level_display_as`).
    pub fn kind(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Compact => COMPACT_DISPLAY,
            Self::Grid => GRID_DISPLAY,
        }
    }

    pub fn label(self) -> Key {
        use keys::v3_shell as k;
        match self {
            Self::List => k::LIST,
            Self::Compact => k::COMPACT_INDEX,
            Self::Grid => k::GRID,
        }
    }

    /// The choices a Tab offers: a Tab on the book sequence has no tree to
    /// index, so only the list and the grid.
    pub fn offered(mount: &TabMount) -> &'static [Self] {
        match mount {
            TabMount::Book => &[Self::List, Self::Grid],
            _ => &Self::ALL,
        }
    }
}

/// The level display kind of the left column's compact index (registered by
/// `dr-view-elements`; not a value of an entry's `display`).
pub const COMPACT_DISPLAY: &str = "compact";
/// The level display kind of the left column's grid.
pub const GRID_DISPLAY: &str = "tiles";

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
    fn each_display_opens_on_its_own_choices() {
        let open = |display| {
            (
                UnfilledLayout::default_for(display),
                FillLayout::default_for(display),
            )
        };
        assert_eq!(open("list"), (UnfilledLayout::List, FillLayout::Board));
        assert_eq!(open("grid"), (UnfilledLayout::Grid, FillLayout::Board));
        assert_eq!(open("board"), (UnfilledLayout::List, FillLayout::Board));
        assert_eq!(
            open("island"),
            (UnfilledLayout::Compact, FillLayout::Relation)
        );
        assert_eq!(
            UnfilledLayout::offered(&TabMount::Book),
            &[UnfilledLayout::List, UnfilledLayout::Grid]
        );
    }
}
