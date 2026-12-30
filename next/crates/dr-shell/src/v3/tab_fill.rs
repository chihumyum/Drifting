//! A left Tab's two local layout choices and the scope shared by its
//! canvases.
//!
//! The author, 2026-12-03: 「左栏铺满模式list 似乎没什么意义，grid也是。」
//! So the filled column has its own layouts ([`FillLayout`]), and the
//! column as it usually is its own ([`UnfilledLayout`]). Each Tab remembers
//! both on this device (`BookLayout::tab_fill_layouts`,
//! `BookLayout::tab_unfilled_layouts`); neither changes the entry's stored
//! `display`, which gives the first choice of each.
//!
//! 2026-12-06 作者定：「左栏铺满的关系删掉吧。现在island里面的表达就够了。」
//! The filled column keeps the board and the islands; a Tab kept on the
//! relations opens on the islands.
//!
//! 2026-12-06 作者定：「恢复左栏的列表和紧凑索引两个布局。列表就类似vs code
//! 那种。紧凑索引布局改为「紧凑」两个字。」 The column as it usually is has
//! two again, the list and the compact index (「紧凑」); the grid stays gone
//! (2026-12-05) and a Tab kept on it shows the compact index. The book Tab
//! has its own list of the book's order and no switch.
//!
//! On a phone a filled column is only a little wider, so there the four stand
//! in one switch, at the half panel and filled alike (the author, 2026-12-31).
//! Which two of them a Tab is on is `BookLayout::tab_canvases`; which one of
//! the two, the same maps as here.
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
    /// The tree, as VS Code's explorer: a row for each entry, what lives
    /// under a level indented beneath it, guides down the indent.
    List,
    /// 0.1's compact index (「紧凑」): a level the entries holding none
    /// live in is a sand frame, its entries name tiles inside it. A Tab
    /// kept on the grid (2026-12-03 to 12-05) shows it.
    #[default]
    #[serde(alias = "grid")]
    Compact,
}

impl UnfilledLayout {
    pub const ALL: [Self; 2] = [Self::List, Self::Compact];

    /// What a Tab shows before it was ever switched, by its entry's
    /// `display` (2026-12-06 作者定, on the r1206 prototype: 列表 → 列表,
    /// 网格和紧凑索引 → 紧凑): a list shows as the list, everything else (a
    /// grid, islands, a board) as the compact index. A Tab on no entry
    /// (「全部」) shows the compact index.
    pub fn default_for(display: &str) -> Self {
        match display {
            "list" => Self::List,
            _ => Self::Compact,
        }
    }

    /// The level display drawing it (`super::level_display_as`).
    pub fn kind(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Compact => COMPACT_DISPLAY,
        }
    }

    pub fn label(self) -> Key {
        use keys::v3_shell as k;
        match self {
            Self::List => k::LIST,
            Self::Compact => k::COMPACT,
        }
    }

    /// The choices a Tab offers: a Tab on the book sequence has its own
    /// list and nothing to switch to.
    pub fn offered(mount: &TabMount) -> &'static [Self] {
        match mount {
            TabMount::Book => &[Self::List],
            _ => &Self::ALL,
        }
    }
}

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
    /// The islands; a Tab kept on the relation canvas, which is gone
    /// (2026-12-06), opens here.
    #[serde(alias = "relation")]
    Island,
}

impl FillLayout {
    pub const ALL: [Self; 2] = [Self::Board, Self::Island];

    /// What a Tab fills as before it was ever switched: island collections
    /// open on their islands (the 「要素」 of the writing template);
    /// everything else on its board (a grid's tiles stand on the board in
    /// the same order, three to a line, until moved).
    pub fn default_for(display: &str) -> Self {
        match display {
            "island" => Self::Island,
            _ => Self::Board,
        }
    }

    /// The level display drawing it; the islands are the Tab canvas's
    /// (`super::tab_canvas`).
    pub fn display(self) -> Option<&'static str> {
        match self {
            Self::Board => Some("board"),
            Self::Island => None,
        }
    }

    pub fn label(self) -> Key {
        use keys::v3_shell as k;
        match self {
            Self::Board => k::BOARD,
            Self::Island => k::ISLANDS,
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
            "fill": {"a": "list", "b": "grid", "c": "board", "d": "island", "f": 3}
        }))
        .unwrap();
        assert_eq!(
            saved.fill,
            BTreeMap::from([
                ("c".to_owned(), FillLayout::Board),
                ("d".to_owned(), FillLayout::Island),
            ])
        );
    }

    /// 2026-12-06 作者定: the relation canvas is gone; a Tab kept on it
    /// opens on the islands, and is written back as the islands.
    #[test]
    fn a_tab_kept_on_the_relations_opens_on_the_islands() {
        let saved: Saved = serde_json::from_value(serde_json::json!({
            "fill": {"e": "relation"}
        }))
        .unwrap();
        assert_eq!(
            saved.fill,
            BTreeMap::from([("e".to_owned(), FillLayout::Island)])
        );
        assert_eq!(
            serde_json::to_value(FillLayout::Island).unwrap(),
            serde_json::json!("island")
        );
        assert_eq!(FillLayout::ALL, [FillLayout::Board, FillLayout::Island]);
    }

    /// 2026-12-06 作者定: the list and the compact index again, by the
    /// entry's display; a Tab kept on the grid shows the compact index.
    #[test]
    fn each_display_opens_unfilled_on_its_own_choice() {
        assert_eq!(UnfilledLayout::default_for("list"), UnfilledLayout::List);
        assert_eq!(UnfilledLayout::default_for("grid"), UnfilledLayout::Compact);
        assert_eq!(
            UnfilledLayout::default_for("island"),
            UnfilledLayout::Compact
        );
        assert_eq!(
            UnfilledLayout::default_for("board"),
            UnfilledLayout::Compact
        );
        assert_eq!(UnfilledLayout::default(), UnfilledLayout::Compact);
        assert_eq!(
            UnfilledLayout::offered(&TabMount::Book),
            &[UnfilledLayout::List]
        );
        assert_eq!(
            UnfilledLayout::offered(&TabMount::Root),
            &[UnfilledLayout::List, UnfilledLayout::Compact]
        );
        #[derive(Deserialize)]
        struct Kept {
            #[serde(default, deserialize_with = "lenient_choices")]
            unfilled: BTreeMap<String, UnfilledLayout>,
        }
        let kept: Kept = serde_json::from_value(serde_json::json!({
            "unfilled": {"a": "list", "b": "grid", "c": "compact", "d": "tiles"}
        }))
        .unwrap();
        assert_eq!(
            kept.unfilled,
            BTreeMap::from([
                ("a".to_owned(), UnfilledLayout::List),
                ("b".to_owned(), UnfilledLayout::Compact),
                ("c".to_owned(), UnfilledLayout::Compact),
            ])
        );
    }

    #[test]
    fn each_display_fills_as_its_own_choice() {
        assert_eq!(FillLayout::default_for("list"), FillLayout::Board);
        assert_eq!(FillLayout::default_for("grid"), FillLayout::Board);
        assert_eq!(FillLayout::default_for("board"), FillLayout::Board);
        assert_eq!(FillLayout::default_for("island"), FillLayout::Island);
    }
}
