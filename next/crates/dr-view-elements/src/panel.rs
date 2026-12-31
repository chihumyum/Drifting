//! Canonical v3 level surface.
pub mod v3 {
    mod index;

    use std::{
        collections::{BTreeMap, BTreeSet},
        rc::Rc,
    };

    pub use crate::data::v3::{DropSlot, SortOrder, UpdatedMap};
    use crate::data::v3::{
        compare_entries, drop_slot_at, prepare_resolved_drop, resolve_drop_with, resolve_hung_drop,
        sort_memory_key, updated_timestamps,
    };
    use dr_i18n::keys;
    use dr_shell::{
        actions::left,
        book::Book,
        nav::{Open, Target},
        strings::t,
        v3::{
            DisplaySurface, EntryDrag, LevelHost, ROOT_LEVEL, Rendered, UnreadBadge,
            card::EntryAction, entry_action, entry_or_subtree_badge, entry_target,
            format_short_words, unread_badges,
        },
    };
    use dr_ui::{
        Theme,
        components::{
            CardKeys, DraggedPill, PanelIconButton, Pill, SandCell, Segmented, hover_card, overlay,
            paper, scroll_x_inside,
        },
        fonts::Role,
        sand::{self, Icon, KindMark, SandFrame},
        style::DrStyled,
        wheel::SharesWheel as _,
    };
    use gpui::{prelude::*, *};
    use std::{cell::RefCell, collections::HashMap};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Display {
        /// A list; in the left column (2026-12-06 作者定：「列表就类似vs code
        /// 那种」) a row for each entry, its fold arrow, the indent, guides
        /// down it ([`RowLook`]).
        List,
        Board,
        /// An entry page's grid: a level stays a row, the entries under it
        /// holding none are tiles.
        Grid,
        Islands,
        /// The left column's compact index (`tab_fill::COMPACT_DISPLAY`,
        /// 「紧凑」; with the list one of a Tab's two layouts while the
        /// column is not filled, 2026-12-06): 0.1's name tiles over the
        /// whole tree. A level something is shown in as a tile is a sand
        /// frame (0.1's `frame-box`), its name set into the top edge, what
        /// lives there and what is attached there name tiles inside it, as
        /// wide as their names; the other levels are rows of the tree.
        /// Guides run down the tree's left ([`RowLook`]).
        Compact,
    }

    impl Display {
        /// Whether the author's order shows (and is dragged into) here.
        fn ordered(self) -> bool {
            matches!(self, Self::List | Self::Grid | Self::Compact)
        }
        /// Whether the entries holding none are drawn as tiles.
        fn tiled(self) -> bool {
            matches!(self, Self::Grid | Self::Compact | Self::Islands)
        }
    }

    /// How a row of the left column's tree (the compact index or the list)
    /// is drawn round what it shows (r1205 L2; the author, 2026-12-05, on
    /// the r1205 prototype): where its content stands, the guides at its
    /// left, and the parts of the frames it crosses. Each row draws its own
    /// part, so the list stays virtualized: a frame is drawn by every row
    /// inside it.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct RowLook {
        /// Where its content starts, px from the row's left, and ends, px
        /// from its right.
        pub left: f32,
        pub right: f32,
        /// The guides at its left (VS Code's indent guides): for each level
        /// above it outside a frame, a thin line under that level, whether
        /// the row lives there or is attached there (2026-12-06 作者定: no
        /// dots). Inside a frame, the guides of the frame's level go by on
        /// its left.
        pub guides: Vec<Guide>,
        /// The frames it is in, outermost first.
        pub frames: Vec<FramePart>,
        /// Its row is the legend of the last of `frames`: the framed level's
        /// row, set into the frame's top edge.
        pub legend: bool,
        /// A legend's place as a row of the tree (`left`, `right`): where
        /// the rows round it stand theirs. Folded, its frame gone, the
        /// legend stands there, its fold, mark and name in their column;
        /// it goes between the two as its frame fades (r1206 E: 「都修」).
        pub row_at: Option<(f32, f32)>,
        /// How tall its content is drawn (a long name's tile that wraps is
        /// taller: the frames' sides go by the height drawn).
        pub height: f32,
        /// Room under its content: the frames ending with it close there.
        pub below: f32,
        /// The row the pointer is in while over it (a stop's key): the
        /// guides under it and above it show.
        pub hover: Option<String>,
    }

    /// One guide line of a row ([`RowLook::guides`]).
    #[derive(Clone, Debug, PartialEq)]
    pub struct Guide {
        /// Its middle, px from the row's left.
        pub x: f32,
        /// The row it runs under (its stop's key).
        pub under: String,
        /// Shown all the time (the lines under the Tab's first level);
        /// deeper ones only while the pointer is in the part of the tree
        /// they run under.
        pub always: bool,
    }

    /// A row's part of one frame ([`RowLook::frames`]).
    #[derive(Clone, Debug, PartialEq)]
    pub struct FramePart {
        /// The framed level's entry.
        pub level: String,
        /// The row of its legend.
        pub from: usize,
        /// The frame's outer edges: px from the row's left and from its
        /// right.
        pub left: f32,
        pub right: f32,
        /// The frame begins in this row (its legend's).
        pub top: bool,
        /// The frame ends in this row, its bottom this far above the row's.
        pub bottom: Option<f32>,
        /// Where this row's top is, measured down from the frame's top (for
        /// its sides' repeats, [`dr_ui::sand::frame_box::FrameSlice`]).
        pub phase: f32,
        /// The level is open; a folded level's frame fades out round its
        /// legend.
        pub open: bool,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Row {
        /// An entry living where the row's parent is.
        Entry {
            id: String,
            depth: usize,
        },
        /// An entry attached to `host`: listed after what lives there, the
        /// mark under its name in the left column (`W31Hung`; 2026-12-06 作者
        /// 定, `dr_ui::sand::hung_mark`); dragging moves the hang to another
        /// accepting host without moving residence.
        Member {
            id: String,
            depth: usize,
            host: String,
        },
        /// A line of name tiles: entries holding none, living where they
        /// are shown, or (`host`) entries attached to `host`, the compact
        /// index's tiles after what lives there (2026-12-06).
        Tiles {
            ids: Vec<String>,
            depth: usize,
            host: Option<String>,
        },
        Island {
            id: String,
            members: Vec<String>,
        },
        /// A left-column Tab's last section, 「最近删除」 (`kernel-v5.md` §16,
        /// 一甲 2026-11-21): its head with how many entries it holds…
        TrashHead {
            count: usize,
        },
        /// … and one of its rows (`dr_shell::v3::trash`).
        Trashed(dr_shell::v3::trash::TrashRow),
    }

    impl Row {
        /// Whether `next` is this row in the list laid out again: a line of
        /// tiles begins with others once the column's width changed.
        fn is_still(&self, next: &Row) -> bool {
            match (self, next) {
                (
                    Row::Tiles { ids, depth, host },
                    Row::Tiles {
                        ids: next,
                        depth: next_depth,
                        host: next_host,
                    },
                ) => {
                    depth == next_depth
                        && host == next_host
                        && ids.first().is_some_and(|id| next.contains(id))
                }
                _ => next == self,
            }
        }
    }

    /// What lives under `level` and what is attached to it (the outermost
    /// entries for [`ROOT_LEVEL`], which nothing is attached to).
    fn below(v: &dr_shell::book::v3::BookV3, level: &str) -> Option<(Vec<String>, Vec<String>)> {
        if level == ROOT_LEVEL {
            return Some((v.roots.clone(), Vec::new()));
        }
        let l = v.levels.get(level)?;
        Some((l.children.clone(), l.members.clone()))
    }

    fn ordered_ids(
        v: &dr_shell::book::v3::BookV3,
        ids: &[String],
        sort: SortOrder,
        updated: &UpdatedMap,
    ) -> Vec<String> {
        if sort == SortOrder::Manual {
            return ids.to_vec();
        }
        let mut out = ids.to_vec();
        out.sort_by(|a, b| compare_entries(v, a, b, sort, updated));
        out
    }

    /// The list of a level (`kernel-v5.md` §16 「层级的列表」): only its
    /// tree. What lives under it, in its order; an entry that holds entries
    /// opens to what lives under it, then what is attached to it. A Tab
    /// (`Sidebar`) lists what is attached to the level itself after what
    /// lives under it; an entry page lists them in its two blocks (`Page`,
    /// `Members`).
    pub fn rows(
        book: &Book,
        level: &str,
        display: Display,
        surface: DisplaySurface,
        folded: &BTreeSet<String>,
        columns: usize,
    ) -> Vec<Row> {
        rows_sorted(
            book,
            level,
            display,
            surface,
            SortOrder::Manual,
            &BTreeMap::new(),
            folded,
            columns,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn rows_sorted(
        book: &Book,
        level: &str,
        display: Display,
        surface: DisplaySurface,
        sort: SortOrder,
        updated: &UpdatedMap,
        folded: &BTreeSet<String>,
        columns: usize,
    ) -> Vec<Row> {
        let Some(v) = book.v3() else {
            return Vec::new();
        };
        if surface == DisplaySurface::BookTab {
            let entries = v.book_entries();
            return entries
                .chunks(columns.max(1))
                .map(|ids| Row::Tiles {
                    ids: ids.to_vec(),
                    depth: 0,
                    host: None,
                })
                .collect();
        }
        let Some((children, members)) = below(v, level) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let active_sort = if display.ordered() {
            sort
        } else {
            SortOrder::Manual
        };
        let member_sort = |host_id: &str| {
            if v.is_lane(host_id) {
                SortOrder::Manual
            } else {
                active_sort
            }
        };
        if surface == DisplaySurface::Members {
            out.extend(
                ordered_ids(v, &members, member_sort(level), updated)
                    .into_iter()
                    .map(|id| Row::Member {
                        id,
                        depth: 0,
                        host: level.to_owned(),
                    }),
            );
            return out;
        }
        // (id, depth, hung_host, the entries above it), last first. An
        // attached entry shows under each entry it is attached to, as well
        // as where it lives; only an entry above itself is cut.
        let embeds_root =
            surface == DisplaySurface::Sidebar && display == Display::List && level != ROOT_LEVEL;
        let child_depth = usize::from(embeds_root);
        if embeds_root {
            out.push(Row::Entry {
                id: level.to_owned(),
                depth: 0,
            });
            if folded.contains(level) {
                return out;
            }
        }
        type Path = Rc<Vec<String>>;
        let top: Path = Rc::new(vec![level.to_owned()]);
        let mut pending: Vec<(String, usize, Option<String>, Path)> = Vec::new();
        if surface == DisplaySurface::Sidebar {
            pending.extend(
                ordered_ids(v, &members, member_sort(level), updated)
                    .into_iter()
                    .rev()
                    .map(|id| (id, child_depth, Some(level.to_owned()), top.clone())),
            );
        }
        pending.extend(
            ordered_ids(v, &children, active_sort, updated)
                .into_iter()
                .rev()
                .map(|id| (id, child_depth, None, top.clone())),
        );
        while let Some((id, depth, hung_host, path)) = pending.pop() {
            if path.contains(&id) {
                continue;
            }
            let attached = hung_host.is_some();
            // The left column: an attached level is one row, or one tile,
            // not opened where it hangs (2026-12-06, the r1206 prototype:
            // the same entries are not listed twice); in the compact index
            // what is attached is a tile of where it hangs.
            let leaf = !v.levels.contains_key(&id) || (attached && surface.is_sidebar());
            let tiled = if attached {
                display == Display::Compact
            } else {
                display != Display::List
            };
            if leaf {
                if !tiled {
                    out.push(match hung_host {
                        Some(host) => Row::Member { id, depth, host },
                        None => Row::Entry { id, depth },
                    });
                } else if let Some(Row::Tiles {
                    ids,
                    depth: row_depth,
                    host: row_host,
                }) = out.last_mut()
                    && *row_depth == depth
                    && *row_host == hung_host
                    && ids.len() < columns.max(1)
                {
                    ids.push(id);
                } else {
                    out.push(Row::Tiles {
                        ids: vec![id],
                        depth,
                        host: hung_host,
                    });
                }
                continue;
            }
            let Some(child) = v.levels.get(&id) else {
                continue;
            };
            if display == Display::Islands && !attached {
                let mut members = Vec::new();
                let mut todo: Vec<_> = child
                    .children
                    .iter()
                    .chain(&child.members)
                    .rev()
                    .cloned()
                    .collect();
                let mut visited = BTreeSet::from([id.clone()]);
                if !folded.contains(&id) {
                    while let Some(member) = todo.pop() {
                        if !visited.insert(member.clone()) {
                            continue;
                        }
                        if let Some(l) = v.levels.get(&member) {
                            todo.extend(l.children.iter().chain(&l.members).rev().cloned());
                        }
                        members.push(member);
                    }
                }
                out.push(Row::Island { id, members });
                continue;
            }
            out.push(match hung_host {
                Some(host) => Row::Member {
                    id: id.clone(),
                    depth,
                    host,
                },
                None => Row::Entry {
                    id: id.clone(),
                    depth,
                },
            });
            if !folded.contains(&id) {
                let mut below: Vec<String> = path.as_ref().clone();
                below.push(id.clone());
                let below: Path = Rc::new(below);
                // Last first: what is attached comes after what lives here.
                pending.extend(
                    ordered_ids(v, &child.members, member_sort(&id), updated)
                        .into_iter()
                        .rev()
                        .map(|m| (m, depth + 1, Some(id.clone()), below.clone())),
                );
                pending.extend(
                    ordered_ids(v, &child.children, active_sort, updated)
                        .into_iter()
                        .rev()
                        .map(|c| (c, depth + 1, None, below.clone())),
                );
            }
        }
        out
    }

    /// What a level's list can be narrowed to (2026-12-17, 0.1's
    /// 「全部 / 已写 / 未起」 and 「已填写 / 未填写」), read off the modules of
    /// the entries it lists: when one of them has prose that is part of the
    /// book, whether that prose has words; otherwise, when one of them has
    /// anything to fill in (a field, a key–value row, prose), whether
    /// anything is filled in. A list whose entries have neither offers none.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ListFilter {
        /// 「已写 / 未起」.
        Writing,
        /// 「已填写 / 未填写」.
        Filling,
    }

    /// The filter `ids`' list offers ([`ListFilter`]).
    pub fn list_filter<'a>(
        v: &dr_shell::book::v3::BookV3,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Option<ListFilter> {
        let mut filling = false;
        for id in ids {
            let Some(tpl) = v.template_of(id) else {
                continue;
            };
            for m in &tpl.modules {
                match m.kind.as_str() {
                    "prose" if m.config.in_book => return Some(ListFilter::Writing),
                    "prose" | "fields" | "kv" => filling = true,
                    _ => {}
                }
            }
        }
        filling.then_some(ListFilter::Filling)
    }

    /// Whether `id` is written / filled in, by `filter`; `None` when it has
    /// nothing the filter reads (it shows only above an entry that does).
    pub fn filter_done(
        v: &dr_shell::book::v3::BookV3,
        id: &str,
        filter: ListFilter,
    ) -> Option<bool> {
        use dr_workspace::commands::v3::types::FieldValue;
        let entry = v.entry(id)?;
        let tpl = v.template_of(id)?;
        let words = v.entry_words(id) > 0;
        match filter {
            ListFilter::Writing => tpl
                .modules
                .iter()
                .any(|m| m.kind == "prose" && m.config.in_book)
                .then_some(words),
            ListFilter::Filling => {
                let mut reads = false;
                let mut filled = false;
                for m in &tpl.modules {
                    match m.kind.as_str() {
                        "prose" => {
                            reads = true;
                            filled |= words;
                        }
                        "fields" => {
                            reads = true;
                            filled |= entry.fields.get(&m.id).is_some_and(|f| {
                                f.values().any(|value| match value {
                                    FieldValue::Text(t) => !t.trim().is_empty(),
                                    FieldValue::List(xs) => !xs.is_empty(),
                                    FieldValue::Number(_) | FieldValue::Bool(true) => true,
                                    FieldValue::Bool(false) | FieldValue::Null => false,
                                })
                            });
                        }
                        "kv" => {
                            reads = true;
                            filled |= entry.kv.get(&m.id).is_some_and(|rows| {
                                rows.iter().any(|r| !r.value.trim().is_empty())
                            });
                        }
                        _ => {}
                    }
                }
                reads.then_some(filled)
            }
        }
    }

    /// `rows` narrowed to the entries `filter` finds `done` (or not), each
    /// with the rows above it it lives or hangs under.
    pub fn filter_rows(
        v: &dr_shell::book::v3::BookV3,
        rows: Vec<Row>,
        filter: ListFilter,
        done: bool,
    ) -> Vec<Row> {
        let keep = |id: &str| filter_done(v, id, filter) == Some(done);
        let mut rows = rows;
        let mut kept = vec![false; rows.len()];
        // The rows above the one at hand: (index, depth).
        let mut above: Vec<(usize, usize)> = Vec::new();
        for (i, row) in rows.iter_mut().enumerate() {
            let depth = match row {
                Row::Entry { depth, .. } | Row::Member { depth, .. } | Row::Tiles { depth, .. } => {
                    *depth
                }
                _ => {
                    kept[i] = true;
                    continue;
                }
            };
            while above.last().is_some_and(|&(_, d)| d >= depth) {
                above.pop();
            }
            let hit = match row {
                Row::Tiles { ids, .. } => {
                    ids.retain(|id| keep(id));
                    !ids.is_empty()
                }
                Row::Entry { id, .. } | Row::Member { id, .. } => keep(id),
                _ => false,
            };
            if hit {
                kept[i] = true;
                for &(j, _) in &above {
                    kept[j] = true;
                }
            }
            above.push((i, depth));
        }
        rows.into_iter()
            .zip(kept)
            .filter_map(|(row, kept)| kept.then_some(row))
            .collect()
    }

    /// The entries `rows` list.
    fn listed(rows: &[Row]) -> impl Iterator<Item = &str> {
        rows.iter()
            .flat_map(|row| -> Box<dyn Iterator<Item = &str>> {
                match row {
                    Row::Entry { id, .. } | Row::Member { id, .. } => {
                        Box::new(std::iter::once(id.as_str()))
                    }
                    Row::Tiles { ids, .. } => Box::new(ids.iter().map(String::as_str)),
                    _ => Box::new(std::iter::empty()),
                }
            })
    }

    mod board;
    pub use board::{
        BoardCard, BoardSection, BoardSpot, CARD_GAP, CARD_LEAST, SECTION_INDENT, board_columns,
        board_drop, board_ids, board_sections, masonry,
    };
    mod peek;
    mod preview;
    mod slip;
    pub use preview::{
        CARD_CAP, CardPreviews, CustomPart, FADE, PART_GAP, PREVIEW_PAD, Part, Pic, Preview, Shown,
        Value as PreviewValue, card_previews,
    };

    /// Where a drag began: the pill is held where the row or card was
    /// grabbed.
    #[derive(Clone)]
    struct EntryDragSource {
        start: Entity<Option<Point<Pixels>>>,
    }
    fn admit_drag(
        host: &dr_shell::pages::PageViewHost,
        job: impl FnOnce(dr_workspace::Workspace) -> Result<serde_json::Value, dr_workspace::WsError>
        + Send
        + 'static,
        cx: &mut App,
    ) {
        let lib = host.library.clone();
        let book = host.book_id.clone();
        let owner = host.workspace.clone();
        let identity = lib.library() as *const _ as usize;
        let (tx, rx) = futures::channel::oneshot::channel();
        // The detached worker owns the lease, even if the UI receiver closes.
        cx.background_executor()
            .spawn(async move {
                let result = job(lib);
                let _ = tx.send(result);
            })
            .detach();
        cx.spawn(async move |cx| {
            if let Ok(Err(error)) = rx.await {
                log::warn!("v3 entry drop: {error}");
                owner
                    .update(cx, |ws, cx| {
                        if ws.book_id == book
                            && ws
                                .library
                                .as_ref()
                                .is_some_and(|lib| lib.library() as *const _ as usize == identity)
                        {
                            let text = t(cx, keys::common::SAVE_FAILED);
                            ws.toast_error(text, cx);
                        }
                    })
                    .ok();
            }
        })
        .detach();
    }
    #[allow(clippy::too_many_arguments)]
    fn drop_on_resolved(
        page: &dr_shell::pages::PageViewHost,
        drag: &EntryDrag,
        onto: &str,
        slot: DropSlot,
        can_reorder: bool,
        onto_host: Option<&str>,
        is_member: bool,
        attach: bool,
        cx: &mut App,
    ) {
        if !drag.matches(page) || !drag.is_current(cx) {
            return;
        }
        if dr_shell::v3::tabs::detach_timeline_clip(page, drag, cx) {
            return;
        }
        let target = if let Some(from_host) = &drag.hung_host {
            resolve_hung_drop(
                &drag.page().book,
                &drag.entry,
                from_host,
                onto,
                onto_host,
                slot,
                attach,
            )
        } else {
            resolve_drop_with(
                &drag.page().book,
                &drag.entry,
                onto,
                slot,
                can_reorder,
                is_member,
                attach,
            )
        };
        let Some(target) = target else {
            return;
        };
        if let Ok(edit) = prepare_resolved_drop(&drag.page().book, &drag.entry, target) {
            admit_drag(
                drag.page(),
                move |lib| edit.commit_if_changed(&lib).map(|v| v.unwrap_or_default()),
                cx,
            );
        }
    }
    /// One place the keyboard stops in a left-column Tab's tree (KB): a
    /// row, or one name tile of a line of them, in the order they are drawn.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct KeyStop {
        /// The row's path: the entries above it and itself, an attached one
        /// marked `~` (`level/~entry`). The same entry shown twice has two.
        pub key: String,
        pub id: String,
        /// The row it is under (for an attached row, the row it is
        /// attached to); `None` outermost.
        pub parent: Option<String>,
        /// It holds entries: its fold opens and closes it.
        pub holds: bool,
        pub folded: bool,
        /// Attached here rather than living here (the mark under its name).
        pub hung: bool,
        /// Its row in the list; `None` for the Tab's own entry above it.
        pub list_row: Option<usize>,
        /// A name tile (the compact index's, inside a frame).
        pub tile: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum GridStep {
        Up,
        Down,
        Left,
        Right,
    }

    /// How long a guide deeper than the Tab's first level takes to come in
    /// or go as the pointer moves in or out of its part of the tree (the
    /// r1205 prototype, 0.16s; the whole line at once).
    const GUIDE_FADE: std::time::Duration = std::time::Duration::from_millis(160);

    /// What an entry is drawn as ([`LevelDisplay::entry_at`]).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Shape {
        /// A row of a list.
        Row,
        /// A row of a list after its fold's arrow (or the room of one):
        /// the cell begins [`ARROW_CLEAR`] further in.
        FoldRow,
        /// A name tile.
        Tile,
        /// A framed level's name, set into its frame's top edge on the
        /// desk: as wide as its name, no wider than its row.
        Legend,
    }

    /// A legend's padding before its fold, inside its plate of desk, while
    /// it is set into its frame's top edge (a row has none).
    const LEGEND_PLATE_PAD: f32 = 4.0;
    /// Between a name tile's mark and its name, and a legend's while it is
    /// set into its frame's top edge (a row's is the column's `cell_gap`).
    const MARK_GAP: f32 = 6.0;

    /// A level's fold arrow: its box, before the row's cell.
    const ARROW_W: f32 = 14.0;
    /// How much further in than the arrow's box a cell after it begins: a
    /// selected cell's brush frame reaches 7 px out of the cell, and
    /// without this its side crossed the arrow's tip (r1206: 「箭头还压在
    /// 砂笔框左边线上」). What the cell holds stays where it was.
    const ARROW_CLEAR: f32 = 4.0;

    /// `a` when `t` is 0, `b` when it is 1, and as far between.
    fn between(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }

    fn stop_key(parent: Option<&str>, id: &str, hung: bool) -> String {
        let mark = if hung { "~" } else { "" };
        match parent {
            Some(parent) => format!("{parent}/{mark}{id}"),
            None => format!("{mark}{id}"),
        }
    }

    /// What each level row's 「＋」 runs, by row (`LevelDisplay::quick_add`).
    type QuickAdds = HashMap<String, Option<dr_shell::pages::RunRow>>;

    pub struct LevelDisplay {
        pub host: LevelHost,
        pub display: Display,
        pub sort: SortOrder,
        /// The list narrowed to the written / filled-in entries
        /// (`Some(true)`), the others (`Some(false)`), or not (`None`);
        /// for the page, not kept (2026-12-17).
        pub filter: Option<bool>,
        /// What the list can be narrowed to, read when it was last built.
        pub filter_kind: Option<ListFilter>,
        pub folded: BTreeSet<String>,
        pub rows: Rc<Vec<Row>>,
        /// The words the rows show ([`dr_shell::book::v3::BookV3`]'s count).
        words_seen: u64,
        updated: UpdatedMap,
        focus: Option<FocusHandle>,
        /// The keyboard's stops, in order (KB; empty where it walks
        /// nothing), with the row the keyboard is on.
        stops: Rc<Vec<KeyStop>>,
        keys_row: Option<String>,
        /// Whether the resting glass ring shows on `keys_row`: on when entered
        /// or moved by keyboard (⌘⇧L, arrows, Space, Enter), off after
        /// pointer-only clicks so no permanent box lingers on row 0 (2026-12-09).
        keys_ring: bool,
        /// A press on a row began: the press is not on blank space.
        pressing_row: bool,
        /// The row whose card the keyboard opened, and the keyboard in it.
        card_row: Option<String>,
        card_keys: Option<Entity<CardKeys>>,
        sidebar_cards: hover_card::SidebarCards,
        /// The compact index's tiles as last drawn, by stop.
        tile_bounds: RefCell<HashMap<String, Entity<Option<Bounds<Pixels>>>>>,
        me: WeakEntity<Self>,
        _observers: Vec<Subscription>,
        list: ListState,
        scroll: ScrollHandle,
        /// How often the rows were sorted and the update times read: a
        /// redraw with the same book does neither (T9 review).
        rebuilds: usize,
        timestamp_reads: usize,
        /// Each level row's 「＋」 in the left column, by row: what it runs
        /// when an entry can be made there, for the workspace's book it was
        /// asked of. Asking reads the whole book over, and the list draws its
        /// rows on every frame it scrolls, so a row is asked once per book
        /// (r1204: 「傲慢与偏见这种书左栏列表滚动感觉卡卡的」).
        quick_adds: RefCell<Option<(Rc<Book>, QuickAdds)>>,
        quick_add_asks: std::cell::Cell<usize>,
        /// The widest tile name of an entry page's grid lines, in
        /// `name_units`: one least width for every line, so the lines'
        /// tiles share columns (UP, P4).
        tile_units: f32,
        /// The list body's drawn width and current body font size. Row
        /// grouping follows this width as the column grows or shrinks.
        tile_space: Option<(f32, f32)>,
        /// Each board card's height as last measured (r1205 B2), by entry:
        /// measured again only when its width, its name, its preview or the
        /// type size changed.
        card_sizes: RefCell<HashMap<String, board::CardSize>>,
        /// The board's sections for the book snapshot they were read from
        /// (r1206 P): a scroll's frames read them from here.
        board_read: RefCell<board::SectionsRead>,
        /// How the board's cards come in (r1206 G): held back until the
        /// book's first read is in, then faded in as one; a card's prose
        /// that was waiting fades in when it comes.
        board_arrival: RefCell<board::Arrival>,
        /// The card the board keeps in place when its width changes.
        board_anchor: RefCell<dr_ui::components::ReflowAnchor>,
        /// The entries whose tiles the compact index's lines last gave room
        /// for an 「A」 or 「M」: when the ones carrying it change, the tiles
        /// go in lines again.
        laid_marks: BTreeSet<String>,
        /// The column's room the tree was last laid out with (界面紧凑度,
        /// r1206): when the density changes, it is laid out again.
        room: dr_ui::tokens::ColumnSpace,
        /// The compact index's rows before its tiles were put in lines:
        /// a change of width lays them out again without reading the book.
        raw_rows: Rc<Vec<Row>>,
        /// How each of the compact index's rows is drawn round its content
        /// (empty for the other displays; none for 「最近删除」's rows).
        looks: Rc<Vec<RowLook>>,
        /// The row the pointer is over ([`RowLook::hover`]), and how far
        /// each guide that shows only then has come in or gone (0.16s).
        hover: Option<String>,
        guide_fades: BTreeMap<String, dr_ui::anim::Tween>,
        /// A frame fading in or out as its level opens or folds.
        frame_fades: BTreeMap<String, dr_ui::anim::Tween>,
        /// The rows drawn taller or shorter than their look expected (a
        /// long name wrapping), by how much: the frames' sides below them
        /// repeat from where they are.
        drawn: Rc<RefCell<BTreeMap<usize, f32>>>,
        /// The list body's right edge as last drawn: a card beside a name
        /// tile (narrower than the column, inside a frame or a line of
        /// them) floats clear of the column, as a row's card does.
        column_right: Rc<std::cell::Cell<Option<Pixels>>>,
        /// A left-column Tab's 「最近删除」: whether it is open (it opens
        /// open), and which of its rows are opened to what went in with
        /// them (none at first).
        pub trash_open: bool,
        pub trash_unfolded: BTreeSet<String>,
        /// An entry just restored from it: once the book has it back, the
        /// tree opens down to its row and scrolls it into view (its row
        /// flashes, `dr_shell::v3::trash::flashing`).
        reveal: Option<String>,
        /// The detail card of a board in the filled left column (r1206).
        board_peek: Option<peek::BoardPeek>,
    }

    /// Opt-in native draw timings for the G2 milestone. No prose, IDs, paths
    /// or user input are recorded; release builds do not start this probe.
    #[cfg(all(feature = "measure-v3", debug_assertions))]
    fn start_frame_probe() {
        use std::{
            io::Write as _,
            sync::atomic::{AtomicBool, Ordering},
            time::{Duration, Instant, SystemTime, UNIX_EPOCH},
        };
        static STARTED: AtomicBool = AtomicBool::new(false);
        let Some(path) = std::env::var_os("DRIFTING_G2_FRAME_LOG") else {
            return;
        };
        if STARTED.swap(true, Ordering::Relaxed) {
            return;
        }
        let Ok(mut sink) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        else {
            log::warn!("G2 frame probe could not create its output");
            return;
        };
        gpui::profiler::set_trace_enabled(true);
        let mut collector = gpui::profiler::FrameTimingCollector::new();
        std::thread::spawn(move || {
            loop {
                for event in collector.collect_unseen() {
                    if let gpui::profiler::FrameEvent::Draw(frame) = event {
                        let now = Instant::now();
                        let unix = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_micros();
                        let at = unix.saturating_sub(
                            now.saturating_duration_since(frame.draw_start).as_micros(),
                        );
                        let _ = writeln!(
                            sink,
                            "{{\"at_us\":{},\"draw_us\":{},\"layout_us\":{},\"prepaint_us\":{},\"paint_us\":{}}}",
                            at,
                            frame
                                .draw_end
                                .saturating_duration_since(frame.draw_start)
                                .as_micros(),
                            frame.phases.request_layout.as_micros(),
                            frame.phases.prepaint.as_micros(),
                            frame.phases.paint.as_micros()
                        );
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }

    pub fn register(cx: &mut App) {
        #[cfg(all(feature = "measure-v3", debug_assertions))]
        start_frame_probe();
        for (name, kind) in [
            ("list", Display::List),
            ("grid", Display::Grid),
            ("island", Display::Islands),
            (dr_shell::v3::tab_fill::COMPACT_DISPLAY, Display::Compact),
        ] {
            dr_shell::v3::add_level_display(cx, name, move |host, _, cx| make(host, kind, cx));
        }
        slip::register(cx);
    }

    /// Where the lists of the left column were left, for as long as the app
    /// runs: another book opened makes them afresh, and coming back to this
    /// one finds them where they were.
    #[derive(Default)]
    struct Places(HashMap<PlaceKey, Place>);
    /// The book, the level, the layout, and which half of a split column.
    type PlaceKey = (String, String, &'static str, bool);
    impl Global for Places {}
    struct Place {
        folded: BTreeSet<String>,
        top: Option<(Row, Pixels)>,
    }

    impl LevelDisplay {
        fn place_key(&self) -> Option<PlaceKey> {
            let display = match self.display {
                Display::Compact => "compact",
                Display::List => "list",
                _ => return None,
            };
            self.host.surface.is_sidebar().then(|| {
                let host = &self.host;
                (
                    host.page.book_id.clone(),
                    host.level.clone(),
                    display,
                    host.second,
                )
            })
        }

        fn leave_place(&mut self, cx: &mut App) {
            let Some(key) = self.place_key() else {
                return;
            };
            let at = self.list.logical_scroll_top();
            let place = Place {
                folded: self.folded.clone(),
                top: self
                    .rows
                    .get(at.item_ix)
                    .map(|row| (row.clone(), at.offset_in_item)),
            };
            cx.default_global::<Places>().0.insert(key, place);
        }

        fn take_place(&mut self, cx: &mut App) {
            let Some(key) = self.place_key() else {
                return;
            };
            let Some(place) = cx.default_global::<Places>().0.remove(&key) else {
                return;
            };
            if place.folded != self.folded {
                self.folded = place.folded;
                self.rebuild();
            }
            if let Some((row, offset_in_item)) = place.top
                && let Some(item_ix) = self.rows.iter().position(|next| row.is_still(next))
            {
                self.list.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item,
                });
            }
        }
    }

    pub fn make(host: LevelHost, display: Display, cx: &mut App) -> Rendered {
        let ws = host.page.workspace.upgrade();
        let view = cx.new(|cx| {
            let mut this = LevelDisplay::new(host, display);
            this.take_place(cx);
            cx.on_release(|this: &mut LevelDisplay, cx| this.leave_place(cx))
                .detach();
            this.focus = Some(cx.focus_handle());
            this.me = cx.weak_entity();
            this.board_peek = peek::BoardPeek::make(&this, cx);
            if this.walks() {
                this.card_keys = Some(CardKeys::make(cx));
            }
            // A board draws again when its cards' previews were read.
            this._observers.push(cx.observe_global::<CardPreviews>(
                |this: &mut LevelDisplay, cx| {
                    if this.display == Display::Board {
                        cx.notify();
                    }
                },
            ));
            if let Some(ws) = &ws {
                this._observers
                    .push(cx.observe(ws, |this: &mut LevelDisplay, ws, cx| {
                        let words = ws.read(cx).book.v3().map_or(0, |v| v.words_revision());
                        let counted = std::mem::replace(&mut this.words_seen, words) != words;
                        if this.sync_workspace_memory(ws.read(cx)) || counted {
                            cx.notify();
                        }
                    }));
            }
            this
        });
        if let Some(ws) = ws {
            // `make` may be invoked from inside `Workspace::render` or
            // `Workspace::prepare_editor` while `ws` is mutably borrowed;
            // defer the initial `ws.read(cx)` check until the outer update ends.
            let weak = view.downgrade();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.sync_workspace_memory(ws.read(cx)) {
                        cx.notify();
                    }
                });
            });
        }
        let weak = view.downgrade();
        let (walks, focus, peeks) = {
            let this = view.read(cx);
            (this.walks(), this.focus.clone(), this.board_peek.is_some())
        };
        let refresh = weak.clone();
        let collapse_all = weak.clone();
        let collapse_state = weak.clone();
        let read_folds = weak.clone();
        let write_folds = weak.clone();
        let observed = view.clone();
        let mut part = Rendered::new(view)
            .on_refresh(move |book, cx| {
                let _ = refresh.update(cx, |this, cx| this.refresh(book, cx));
            })
            .on_toggle_collapse_all(move |cx| {
                let _ = collapse_all.update(cx, |this, cx| this.collapse_or_expand_all(cx));
            })
            .on_collapse_all_state(move |cx| {
                collapse_state
                    .upgrade()
                    .map(|view| view.read(cx).collapse_all_state())
                    .unwrap_or(dr_shell::v3::CollapseAllState {
                        has_foldable: false,
                        any_expanded: false,
                    })
            })
            .on_observe(move |cx, notify| cx.observe(&observed, move |_, cx| notify(cx)))
            // Switching 「列表 | 紧凑」 makes the other display afresh
            // (2026-12-06): it opens what this one had open.
            .with_folds(
                move |cx| {
                    read_folds
                        .upgrade()
                        .map(|view| view.read(cx).folded.clone())
                        .unwrap_or_default()
                },
                move |folded, cx| {
                    let _ = write_folds.update(cx, |this, cx| {
                        this.folded = folded;
                        this.rebuild();
                        cx.notify();
                    });
                },
            );
        if peeks {
            // Esc on the filled board: the detail card's layers first.
            let dismiss = weak.clone();
            part = part.on_close_panel(move |cx| {
                dismiss
                    .update(cx, |this, cx| this.dismiss_peek(cx))
                    .unwrap_or(false)
            });
        }
        match focus.filter(|_| walks) {
            // A left-column Tab's compact index: the keyboard walks it (KB).
            Some(focus) => {
                let (land, land_quiet, probe) = (weak.clone(), weak.clone(), weak.clone());
                part.focus(focus)
                    .on_land(move |window, cx| {
                        let _ = land.update(cx, |this, cx| this.land(window, cx));
                    })
                    .on_land_quiet(move |window, cx| {
                        let _ = land_quiet.update(cx, |this, cx| this.land_quiet(window, cx));
                    })
                    .on_keyboard_state(move |window, cx| {
                        probe
                            .upgrade()
                            .map(|this| this.read(cx).keyboard_state(window, cx))
                            .unwrap_or_default()
                    })
            }
            None => part,
        }
    }

    impl LevelDisplay {
        pub fn new(host: LevelHost, display: Display) -> Self {
            let mut sort = SortOrder::Manual;
            let row = format!(
                "memory:{}:{}",
                host.page.book_id,
                sort_memory_key(&host.level)
            );
            // A Tab's tree in the left column is always the order the author
            // dragged (Tab prototype, 2026-11-15): no sort of its own.
            if !host.surface.is_sidebar()
                && let Ok(Some(raw)) = host
                    .page
                    .library
                    .library()
                    .local_get(dr_shell::workspace::BOOK_MEMORY_SCOPE, &row)
                && let Ok(parsed) = serde_json::from_str::<String>(&raw)
                && let Some(saved) = SortOrder::parse(&parsed)
            {
                sort = saved;
            }
            let updated = if sort == SortOrder::Updated {
                updated_timestamps(&host.page.library, &host.page.book)
            } else {
                BTreeMap::new()
            };
            let timestamp_reads = usize::from(sort == SortOrder::Updated);
            let folded: BTreeSet<String> = BTreeSet::new();
            let mut this = Self {
                host,
                display,
                sort,
                filter: None,
                filter_kind: None,
                folded,
                rows: Rc::default(),
                words_seen: 0,
                updated,
                focus: None,
                stops: Rc::default(),
                keys_row: None,
                keys_ring: false,
                pressing_row: false,
                card_row: None,
                card_keys: None,
                sidebar_cards: Default::default(),
                tile_bounds: RefCell::default(),
                me: WeakEntity::new_invalid(),
                _observers: Vec::new(),
                list: ListState::new(0, ListAlignment::Top, px(180.0)),
                scroll: ScrollHandle::new(),
                rebuilds: 0,
                timestamp_reads,
                quick_adds: RefCell::default(),
                quick_add_asks: Default::default(),
                tile_units: 0.0,
                tile_space: None,
                card_sizes: RefCell::default(),
                board_read: RefCell::default(),
                board_arrival: RefCell::default(),
                board_anchor: RefCell::default(),
                laid_marks: BTreeSet::new(),
                room: dr_ui::tokens::ColumnSpace::STANDARD,
                raw_rows: Rc::default(),
                looks: Rc::default(),
                hover: None,
                guide_fades: BTreeMap::new(),
                frame_fades: BTreeMap::new(),
                drawn: Rc::default(),
                column_right: Rc::default(),
                trash_open: true,
                trash_unfolded: BTreeSet::new(),
                reveal: None,
                board_peek: None,
            };
            this.rebuild();
            this
        }
        /// What this list's Tab is mounted on, when it is a left-column
        /// Tab's tree (its 「最近删除」 lists what was deleted from it).
        fn trash_mount(&self) -> Option<dr_workspace::commands::v3::types::TabMount> {
            use dr_workspace::commands::v3::types::TabMount;
            if self.display == Display::Board {
                return None;
            }
            match self.host.surface {
                DisplaySurface::BookTab => Some(TabMount::Book),
                DisplaySurface::Sidebar if self.host.level == ROOT_LEVEL => Some(TabMount::Root),
                DisplaySurface::Sidebar => Some(TabMount::Entry {
                    entry: self.host.level.clone(),
                }),
                _ => None,
            }
        }
        /// The section's name in element ids: the Tab's entry, or `all`.
        fn trash_scope(&self) -> &str {
            if self.host.level == ROOT_LEVEL {
                "all"
            } else {
                &self.host.level
            }
        }
        /// Folds or unfolds the section (its head).
        pub fn toggle_trash(&mut self, cx: &mut Context<Self>) {
            self.trash_open = !self.trash_open;
            self.rebuild();
            cx.notify();
        }
        /// Opens or closes a deleted row to what went in with it.
        pub fn toggle_trashed(&mut self, id: &str, cx: &mut Context<Self>) {
            if !self.trash_unfolded.remove(id) {
                self.trash_unfolded.insert(id.to_owned());
            }
            self.rebuild();
            cx.notify();
        }
        /// `id` was restored from the section: show it where it now is.
        pub fn reveal_restored(&mut self, id: &str, cx: &mut Context<Self>) {
            self.reveal = Some(id.to_owned());
            self.rebuild();
            cx.notify();
        }
        /// The entry waiting to be shown, once the book has it back: every
        /// row above it opens, and it is handed back for its row to be
        /// scrolled into view.
        fn take_reveal(&mut self) -> Option<String> {
            let id = self.reveal.clone()?;
            let v = self.host.page.book.v3()?;
            v.entry(&id)?;
            self.reveal = None;
            let mut at = v.entry(&id).and_then(|e| e.parent.clone());
            let mut guard = 0;
            while let Some(parent) = at {
                self.folded.remove(&parent);
                guard += 1;
                if guard > 64 {
                    break;
                }
                at = v.entry(&parent).and_then(|e| e.parent.clone());
            }
            Some(id)
        }
        /// How many times the rows were built (sorted, remeasured) and the
        /// update times read since the list was made.
        pub fn work_done(&self) -> (usize, usize) {
            (self.rebuilds, self.timestamp_reads)
        }
        /// How many times a level row's 「＋」 asked whether an entry can be
        /// made there since the list was made.
        pub fn quick_add_asks(&self) -> usize {
            self.quick_add_asks.get()
        }
        /// What the 「＋」 of the level row `id` runs, when an entry can be
        /// made there: asked once per row and workspace book.
        fn quick_add(&self, id: &str, cx: &App) -> Option<dr_shell::pages::RunRow> {
            let ws = self.host.page.workspace.upgrade()?;
            let book = ws.read(cx).book.clone();
            if let Some((asked, runs)) = &*self.quick_adds.borrow()
                && Rc::ptr_eq(asked, &book)
                && let Some(run) = runs.get(id)
            {
                return run.clone();
            }
            self.quick_add_asks.set(self.quick_add_asks.get() + 1);
            let run = entry_target(id).and_then(|target| {
                let menu_host = dr_shell::pages::PageMenuHost::of(&ws, cx);
                entry_action(EntryAction::New, &target, &menu_host, cx)
            });
            let mut cache = self.quick_adds.borrow_mut();
            match &mut *cache {
                Some((asked, runs)) if Rc::ptr_eq(asked, &book) => {
                    runs.insert(id.to_owned(), run.clone());
                }
                _ => *cache = Some((book, HashMap::from([(id.to_owned(), run.clone())]))),
            }
            run
        }
        fn read_timestamps(&mut self) {
            self.timestamp_reads += 1;
            self.updated = updated_timestamps(&self.host.page.library, &self.host.page.book);
        }
        pub fn is_lane(&self) -> bool {
            self.host
                .page
                .book
                .v3()
                .is_some_and(|v| v.is_lane(&self.host.level))
        }
        /// Whether a drop here changes the order of what lives here. The
        /// board always shows the tree's own order, whatever the list sorts
        /// by, and dragging on it changes that order (2026-12-05, the
        /// author, the prototype's 7 甲; it was placed freely and kept no
        /// order).
        pub fn can_reorder(&self) -> bool {
            (self.display == Display::Board
                || self.display.ordered() && self.sort == SortOrder::Manual)
                && self.host.surface != DisplaySurface::Members
        }
        /// Whether a row hung on `host` takes an order drop from another row
        /// hung there: only while the list shows that order, `host`'s scale
        /// when it is a lane, else the manual order (as `rows_sorted` sorts
        /// them). Under another sort the drop would write an order nobody
        /// sees, just as for the rows living here (T9 review).
        pub fn hung_can_reorder(&self, host: &str) -> bool {
            !self.display.ordered()
                || self.sort == SortOrder::Manual
                || self.host.page.book.v3().is_some_and(|v| v.is_lane(host))
        }
        fn sync_workspace_memory(&mut self, ws: &dr_shell::Workspace) -> bool {
            if ws.book_id != self.host.page.book_id {
                return false;
            }
            let key = sort_memory_key(&self.host.level);
            let next = if let Some(saved) = ws
                .book_memory(&key)
                .and_then(|v| v.as_str())
                .and_then(SortOrder::parse)
            {
                Some(saved)
            } else if ws.book_memory_ready() {
                Some(SortOrder::Manual)
            } else {
                None
            };
            let Some(next) = next else {
                return false;
            };
            if self.sort == next {
                return false;
            }
            self.sort = next;
            if self.sort == SortOrder::Updated {
                self.read_timestamps();
            }
            self.rebuild();
            true
        }
        pub fn set_sort(&mut self, sort: SortOrder, cx: &mut Context<Self>) {
            let changed = self.sort != sort;
            self.sort = sort;
            if self.sort == SortOrder::Updated {
                self.read_timestamps();
            }
            if changed || self.sort == SortOrder::Updated {
                self.rebuild();
            }
            let key = sort_memory_key(&self.host.level);
            let val = serde_json::json!(sort.as_str());
            if let Some(ws) = self.host.page.workspace.upgrade() {
                ws.update(cx, |ws, cx| {
                    ws.set_book_memory(&key, val, cx);
                    cx.notify();
                });
            } else {
                let lib = self.host.page.library.clone();
                let book = self.host.page.book_id.clone();
                let row = format!("memory:{book}:{key}");
                let raw = val.to_string();
                let _ = lib.library().local_set(
                    dr_shell::workspace::BOOK_MEMORY_SCOPE,
                    &row,
                    &raw,
                    Some(&book),
                );
            }
            cx.notify();
        }
        /// Whether the list shows the sort row, and the filter beside it.
        fn filters(&self) -> bool {
            matches!(self.display, Display::List | Display::Grid)
                && !matches!(
                    self.host.surface,
                    DisplaySurface::Members | DisplaySurface::Sidebar | DisplaySurface::BookTab
                )
        }
        /// Narrows the list ([`Self::filter`]).
        pub fn set_filter(&mut self, filter: Option<bool>, cx: &mut Context<Self>) {
            if self.filter != filter {
                self.filter = filter;
                self.rebuild();
            }
            cx.notify();
        }
        /// How many tiles a grid line holds.
        fn tiles_per_row(&self, depth: usize) -> usize {
            self.tile_space.map_or(1, |(width, body)| {
                super::tile_columns(width - depth.min(20) as f32 * 14.0, self.tile_units, body).0
            })
        }
        /// An entry page's grid: its tiles in lines of equal columns, as
        /// many as the widest name lets the width hold (UP, P4).
        fn grid_lines(&mut self, rows: Vec<Row>) -> Vec<Row> {
            self.tile_units = self
                .host
                .page
                .book
                .v3()
                .map(|v| {
                    rows.iter()
                        .filter_map(|row| match row {
                            Row::Tiles { ids, .. } => Some(ids),
                            _ => None,
                        })
                        .flatten()
                        .filter_map(|id| v.entry(id))
                        .map(|e| super::name_units(&e.title))
                        .fold(0.0, f32::max)
                })
                .unwrap_or(0.0);
            rows.into_iter()
                .flat_map(|row| match row {
                    Row::Tiles { ids, depth, host } => {
                        let per_row = self.tiles_per_row(depth);
                        ids.chunks(per_row)
                            .map(|ids| Row::Tiles {
                                ids: ids.to_vec(),
                                depth,
                                host: host.clone(),
                            })
                            .collect()
                    }
                    row => vec![row],
                })
                .collect()
        }
        /// The rows again from the book (sorted, folded), then laid out.
        fn rebuild(&mut self) {
            self.rebuilds += 1;
            let reveal = self.take_reveal();
            let mut rows = rows_sorted(
                &self.host.page.book,
                &self.host.level,
                self.display,
                self.host.surface,
                self.sort,
                &self.updated,
                &self.folded,
                usize::MAX,
            );
            self.filter_kind = None;
            if let Some(v) = self.host.page.book.v3()
                && self.filters()
            {
                self.filter_kind = list_filter(v, listed(&rows));
                if let (Some(kind), Some(done)) = (self.filter_kind, self.filter) {
                    rows = filter_rows(v, rows, kind, done);
                }
            }
            self.raw_rows = Rc::new(rows);
            self.lay_out(reveal);
        }
        /// Puts the tiles of the rows last read from the book in lines for
        /// the width the list has, and the list's rows in place.
        fn lay_out(&mut self, reveal: Option<String>) {
            let rows = self.raw_rows.as_ref().clone();
            let (mut rows, looks) = match self.host.page.book.v3() {
                Some(v) if self.dressed_tree() => {
                    let header = (self.host.level != ROOT_LEVEL && !self.list_embeds_root())
                        .then_some(self.host.level.as_str());
                    index::lay_out(
                        v,
                        rows,
                        &index::Layout {
                            header,
                            space: self.tile_space,
                            folded: &self.folded,
                            marked: &self.laid_marks,
                            framing: self.display == Display::Compact,
                            room: self.room,
                        },
                    )
                }
                _ => (self.grid_lines(rows), Vec::new()),
            };
            self.looks = Rc::new(looks);
            self.drawn.borrow_mut().clear();
            // The Tab's last section: what was deleted from it.
            if let Some(mount) = self.trash_mount()
                && let Some(v) = self.host.page.book.v3()
                && let Some((count, trashed)) =
                    dr_shell::v3::trash::section(v, &mount, &self.trash_unfolded)
            {
                rows.push(Row::TrashHead { count });
                if self.trash_open {
                    rows.extend(trashed.into_iter().map(Row::Trashed));
                }
            }
            // Keep the visible entry anchored when a book event inserts or
            // removes rows above it. reset() alone clears GPUI's anchor.
            if *self.rows != rows {
                let mut offset = self.list.logical_scroll_top();
                if let Some(row) = self.rows.get(offset.item_ix)
                    && let Some(index) = rows.iter().position(|next| row.is_still(next))
                {
                    offset.item_ix = index;
                }
                offset.item_ix = offset.item_ix.min(rows.len().saturating_sub(1));
                self.list.reset(rows.len());
                self.list.scroll_to(offset);
                self.rows = Rc::new(rows);
            } else {
                // Tile names can change wrapping without changing row IDs.
                self.list.remeasure_items(0..rows.len());
            }
            // An entry just back from 「最近删除」: its row in view.
            if let Some(id) = reveal
                && let Some(index) = self.rows.iter().position(|row| match row {
                    Row::Entry { id: e, .. } | Row::Member { id: e, .. } => *e == id,
                    Row::Tiles { ids, .. } => ids.contains(&id),
                    Row::Island { id: e, members } => *e == id || members.contains(&id),
                    Row::TrashHead { .. } | Row::Trashed(_) => false,
                })
            {
                self.list.scroll_to_reveal_item(index);
            }
            self.restop();
        }
        pub fn scroll_state(&self) -> ListState {
            self.list.clone()
        }
        /// Takes a new book snapshot. The same snapshot again changes
        /// nothing: no sort, no update times read from the library, no
        /// redraw (a surface may hand it over on every frame).
        pub fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
            if Rc::ptr_eq(&self.host.page.book, &book) {
                return;
            }
            self.host.page.book = book;
            if self.sort == SortOrder::Updated {
                self.read_timestamps();
            }
            self.rebuild();
            self.refresh_peek(true, cx);
            cx.notify();
        }
        pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
            if !self.folded.remove(id) {
                self.folded.insert(id.into());
            }
            self.fade_frame(id);
            self.rebuild();
            cx.notify();
        }
        /// A framed level opened or folded: its frame fades in or out as a
        /// whole (sand comes and goes by fading, `motion::sand::FADE`).
        fn fade_frame(&mut self, id: &str) {
            if self.display != Display::Compact {
                return;
            }
            let Some(v) = self.host.page.book.v3() else {
                return;
            };
            if !index::framed(v, id) {
                return;
            }
            let shown = !self.folded.contains(id);
            let now = dr_ui::anim::now();
            let fade = self
                .frame_fades
                .entry(id.to_owned())
                .or_insert_with(|| dr_ui::anim::Tween::still(if shown { 0.0 } else { 1.0 }));
            fade.retarget(
                if shown { 1.0 } else { 0.0 },
                now,
                dr_ui::tokens::motion::sand::FADE,
                dr_ui::tokens::Easing::EASE_OUT,
            );
        }
        /// How strongly the frame of `level` shows now (its fade, else open
        /// in full, folded not at all).
        fn frame_shown(&self, level: &str, open: bool) -> (f32, bool) {
            let now = dr_ui::anim::now();
            match self.frame_fades.get(level) {
                Some(fade) => (fade.value(now), !fade.settled(now)),
                None => (if open { 1.0 } else { 0.0 }, false),
            }
        }
        /// How far the legend of framed level `level` stands in its frame:
        /// 1 open, set into the frame's top edge; 0 folded, its frame gone,
        /// in the column of the tree's rows (r1206 E); between, as its
        /// frame fades. A fade going the other way than the level now is
        /// (one a fold did not start) does not move it.
        fn legend_in(&self, level: &str) -> f32 {
            let open = if self.folded.contains(level) {
                0.0
            } else {
                1.0
            };
            match self.frame_fades.get(level) {
                Some(fade) if fade.to == open => fade.value(dr_ui::anim::now()).clamp(0.0, 1.0),
                _ => open,
            }
        }
        /// The pointer moved onto the row `key` (none: off the tree): the
        /// guides under it and above it come in, the others go (0.16s,
        /// each whole at once).
        pub fn set_hover(&mut self, key: Option<String>, cx: &mut Context<Self>) {
            if self.hover == key {
                return;
            }
            let now = dr_ui::anim::now();
            let lit = |key: &Option<String>| -> BTreeSet<String> {
                let mut out = BTreeSet::new();
                if let Some(key) = key {
                    let mut at = key.as_str();
                    out.insert(at.to_owned());
                    while let Some(cut) = at.rfind('/') {
                        at = &at[..cut];
                        out.insert(at.to_owned());
                    }
                }
                out
            };
            let (was, will) = (lit(&self.hover), lit(&key));
            for under in was.union(&will) {
                let shown = will.contains(under);
                self.guide_fades
                    .entry(under.clone())
                    .or_insert_with(|| dr_ui::anim::Tween::still(0.0))
                    .retarget(
                        if shown { 1.0 } else { 0.0 },
                        now,
                        GUIDE_FADE,
                        dr_ui::tokens::Easing::EASE_OUT,
                    );
            }
            self.guide_fades
                .retain(|under, fade| will.contains(under) || !fade.settled(now));
            self.hover = key;
            cx.notify();
        }
        /// The row the pointer is over, as the guides know it.
        pub fn hover(&self) -> Option<&str> {
            self.hover.as_deref()
        }
        /// How strongly `guide` shows now (0–1), and whether it is still
        /// fading.
        pub fn guide_shown(&self, guide: &Guide) -> (f32, bool) {
            if guide.always {
                return (1.0, false);
            }
            let now = dr_ui::anim::now();
            self.guide_fades
                .get(&guide.under)
                .map_or((0.0, false), |fade| (fade.value(now), !fade.settled(now)))
        }
        /// How each row of the compact index is drawn round its content.
        pub fn looks(&self) -> Rc<Vec<RowLook>> {
            self.looks.clone()
        }

        fn foldable_level_ids(&self) -> Vec<String> {
            // The book Tab's entries stand under no level.
            let level_rows = self.host.surface != DisplaySurface::BookTab;
            let Some(v) = self.host.page.book.v3().filter(|_| level_rows) else {
                return Vec::new();
            };
            let mut foldable = Vec::new();
            let mut stack: Vec<String> = match below(v, &self.host.level) {
                Some((children, members)) => children.into_iter().chain(members).collect(),
                None => Vec::new(),
            };
            let mut visited = BTreeSet::new();
            while let Some(id) = stack.pop() {
                if !visited.insert(id.clone()) {
                    continue;
                }
                if let Some(level) = v.levels.get(&id)
                    && (!level.children.is_empty() || !level.members.is_empty())
                {
                    foldable.push(id);
                    stack.extend(level.children.iter().cloned());
                    stack.extend(level.members.iter().cloned());
                }
            }
            foldable
        }

        /// Whether this tab has foldable levels and whether any of them is currently expanded.
        pub fn collapse_all_state(&self) -> dr_shell::v3::CollapseAllState {
            let foldable = self.foldable_level_ids();
            let has_foldable = !foldable.is_empty();
            let any_expanded = foldable.iter().any(|id| !self.folded.contains(id));
            dr_shell::v3::CollapseAllState {
                has_foldable,
                any_expanded,
            }
        }

        /// Collapses every foldable level inside this tab if any is currently
        /// expanded; otherwise expands them all.
        pub fn collapse_or_expand_all(&mut self, cx: &mut Context<Self>) {
            let foldable = self.foldable_level_ids();
            if foldable.is_empty() {
                return;
            }
            let any_open = foldable.iter().any(|id| !self.folded.contains(id));
            for id in &foldable {
                let changed = if any_open {
                    self.folded.insert(id.clone())
                } else {
                    self.folded.remove(id)
                };
                if changed {
                    self.fade_frame(id);
                }
            }
            self.rebuild();
            cx.notify();
        }

        // The keyboard (KB, `kernel-v5.md` §15 item 48): a left-column Tab's
        // compact index (its only unfilled display since 2026-12-05). ↑↓
        // walk the rows and stop at either end (↑ on the first goes to the
        // Tab row); → unfolds, then goes to the first row inside; ← folds,
        // then goes to the row outside (an attached row's to the row it is
        // attached to); Enter previews the row's page with the keyboard
        // staying here, and on the row in front keeps it and goes there;
        // Space opens the row's card. The name tiles inside a frame go by
        // where they were drawn. Typing does nothing.

        /// Whether the keyboard walks this list: a left-column Tab's compact
        /// index, its tiles by where they were drawn (not a board, islands,
        /// the book, an entry page's lists).
        /// Whether the rows stand where a look says (`index`): a left-column
        /// Tab's compact index, the book Tab's too, and its list (2026-12-06,
        /// VS Code's guides).
        fn dressed_tree(&self) -> bool {
            match self.host.surface {
                DisplaySurface::Sidebar => {
                    matches!(self.display, Display::List | Display::Compact)
                }
                DisplaySurface::BookTab => self.display == Display::Compact,
                _ => false,
            }
        }
        /// In left-column List mode, a non-「全部」 Tab includes its own root
        /// entry as row 0 inside the tree list so it matches 「全部」 (no
        /// standalone pinned cell above the list, and its direct children get
        /// depth 1 with an indent guide line; 2026-12-09).
        fn list_embeds_root(&self) -> bool {
            self.host.surface == DisplaySurface::Sidebar
                && self.host.level != ROOT_LEVEL
                && self.display == Display::List
        }
        /// The left column's room (界面紧凑度): the column's density in a
        /// left-column Tab, the standard elsewhere.
        fn room_in(&self, window: &Window, cx: &App) -> dr_ui::tokens::ColumnSpace {
            if self.host.surface.is_sidebar() {
                Theme::of(window, cx).density.column()
            } else {
                dr_ui::tokens::ColumnSpace::STANDARD
            }
        }
        pub fn walks(&self) -> bool {
            self.host.surface == DisplaySurface::Sidebar && self.display.ordered()
        }

        /// Whether the keyboard walks it now: not while the left column
        /// fills (that list takes no keys this round).
        fn keys_live(&self, cx: &App) -> bool {
            self.walks()
                && !self
                    .host
                    .page
                    .workspace
                    .upgrade()
                    .is_some_and(|ws| ws.read(cx).is_filled(dr_shell::workspace::FillPlace::Left))
        }

        /// Whether the keyboard is in this tree (a row's card included).
        pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
            self.focus
                .as_ref()
                .is_some_and(|f| f.contains_focused(window, cx))
        }

        /// The keyboard's stops, in order.
        pub fn stops(&self) -> Rc<Vec<KeyStop>> {
            self.stops.clone()
        }

        /// The row the keyboard is on (its stop's key).
        pub fn keyboard_row(&self) -> Option<&str> {
            self.keys_row.as_deref()
        }

        /// The row whose card the keyboard opened, while open.
        pub fn card_row(&self, cx: &App) -> Option<&str> {
            self.card_row.as_deref().filter(|_| {
                self.card_keys
                    .as_ref()
                    .is_some_and(|k| k.read(cx).is_open())
            })
        }

        /// The keyboard in the card it opened.
        pub fn card_keys(&self) -> Option<Entity<CardKeys>> {
            self.card_keys.clone()
        }

        fn keyboard_state(&self, window: &Window, cx: &App) -> serde_json::Value {
            let stop = |key: Option<&str>| {
                key.and_then(|key| self.stops.iter().find(|s| s.key == key))
                    .map(|s| serde_json::json!({"key": s.key, "entry": s.id, "hung": s.hung}))
            };
            serde_json::json!({
                "focused": self.has_keyboard(window, cx),
                "row": stop(self.keys_row.as_deref()),
                "card": stop(self.card_row(cx)),
                "cardRow": self.card_keys.as_ref().and_then(|k| k.read(cx).at()),
            })
        }

        /// The stops again (the rows or the folds changed); the keyboard on
        /// a row that went goes to the nearest row still shown above it
        /// (a fold the pointer closed), else to the first.
        fn restop(&mut self) {
            let stops = self.make_stops();
            if let Some(key) = &self.keys_row
                && !stops.iter().any(|s| &s.key == key)
            {
                let mut at = key.as_str();
                let mut found = None;
                // Moved elsewhere (what it was under is still open, without
                // it): the keyboard goes with it.
                let moved = self.stops.iter().find(|s| &s.key == key).filter(|was| {
                    was.parent.as_ref().is_none_or(|parent| {
                        stops
                            .iter()
                            .any(|s| &s.key == parent && s.holds && !s.folded)
                    })
                });
                if let Some(was) = moved
                    && let Some(now) = stops.iter().find(|s| s.id == was.id && s.hung == was.hung)
                {
                    self.keys_row = Some(now.key.clone());
                    self.stops = Rc::new(stops);
                    return;
                }
                while let Some(cut) = at.rfind('/') {
                    at = &at[..cut];
                    if stops.iter().any(|s| s.key == at) {
                        found = Some(at.to_owned());
                        break;
                    }
                }
                self.keys_row = found.or_else(|| stops.first().map(|s| s.key.clone()));
            }
            self.stops = Rc::new(stops);
        }

        fn make_stops(&self) -> Vec<KeyStop> {
            let Some(v) = self.host.page.book.v3().filter(|_| self.walks()) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            let header = (self.host.level != ROOT_LEVEL && !self.list_embeds_root())
                .then(|| self.host.level.clone());
            if let Some(level) = &header {
                out.push(KeyStop {
                    key: stop_key(None, level, false),
                    id: level.clone(),
                    parent: None,
                    holds: true,
                    folded: false,
                    hung: false,
                    list_row: None,
                    tile: false,
                });
            }
            // The row last seen at each depth: the parent of the next one
            // a level deeper.
            let mut above: Vec<String> = Vec::new();
            let parent_at = |above: &[String], depth: usize| {
                if depth == 0 {
                    header.as_deref().map(|h| stop_key(None, h, false))
                } else {
                    above.get(depth - 1).cloned()
                }
            };
            for (i, row) in self.rows.iter().enumerate() {
                match row {
                    Row::Entry { id, depth } | Row::Member { id, depth, .. } => {
                        let hung = matches!(row, Row::Member { .. });
                        let parent = parent_at(&above, *depth);
                        let key = stop_key(parent.as_deref(), id, hung);
                        above.truncate(*depth);
                        above.push(key.clone());
                        out.push(KeyStop {
                            key,
                            id: id.clone(),
                            parent,
                            // An attached level is not opened where it
                            // hangs (2026-12-06).
                            holds: v.levels.contains_key(id) && !hung,
                            folded: self.folded.contains(id),
                            hung,
                            list_row: Some(i),
                            tile: false,
                        });
                    }
                    Row::Tiles { ids, depth, host } => {
                        let parent = parent_at(&above, *depth);
                        above.truncate(*depth);
                        let hung = host.is_some();
                        for id in ids {
                            out.push(KeyStop {
                                key: stop_key(parent.as_deref(), id, hung),
                                id: id.clone(),
                                parent: parent.clone(),
                                holds: false,
                                folded: false,
                                hung,
                                list_row: Some(i),
                                tile: true,
                            });
                        }
                    }
                    Row::Island { id, members } => {
                        let parent = parent_at(&above, 0);
                        let key = stop_key(parent.as_deref(), id, false);
                        above.clear();
                        out.push(KeyStop {
                            key: key.clone(),
                            id: id.clone(),
                            parent,
                            holds: true,
                            folded: self.folded.contains(id),
                            hung: false,
                            list_row: Some(i),
                            tile: false,
                        });
                        for member in members {
                            out.push(KeyStop {
                                key: stop_key(Some(&key), member, false),
                                id: member.clone(),
                                parent: Some(key.clone()),
                                holds: false,
                                folded: false,
                                hung: false,
                                list_row: Some(i),
                                tile: true,
                            });
                        }
                    }
                    // 「最近删除」 is the pointer's: the keyboard's walk is
                    // the tree's (KB), and the section was not drawn for it.
                    Row::TrashHead { .. } | Row::Trashed(_) => {}
                }
            }
            out
        }

        /// Where the keyboard lands coming into the tree: the row of the
        /// page in front (its first, when shown twice); folded away, the
        /// nearest row shown above it where it lives; not in this Tab (or
        /// nothing in front), the first row.
        fn landing(&self, cx: &App) -> Option<String> {
            let front =
                self.host
                    .page
                    .workspace
                    .upgrade()
                    .and_then(|ws| match ws.read(cx).nav.current() {
                        Some(Target::Entry { id, .. }) | Some(Target::Book(id)) => {
                            Some(id.to_string())
                        }
                        _ => None,
                    });
            let find = |id: &str| {
                self.stops
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.key.clone())
            };
            if let Some(front) = front {
                if let Some(key) = find(&front) {
                    return Some(key);
                }
                let v = self.host.page.book.v3();
                let mut at = v
                    .and_then(|v| v.entry(&front))
                    .and_then(|e| e.parent.clone());
                let mut guard = 0;
                while let Some(parent) = at {
                    if let Some(key) = find(&parent) {
                        return Some(key);
                    }
                    guard += 1;
                    if guard > 64 {
                        break;
                    }
                    at = v
                        .and_then(|v| v.entry(&parent))
                        .and_then(|e| e.parent.clone());
                }
            }
            self.stops.first().map(|s| s.key.clone())
        }

        /// The keyboard comes into the tree (⌘⇧L, ↓ from the Tab row, a
        /// click on a Tab from the tree): it lands, and the tree has it.
        pub fn land(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.land_inner(true, window, cx);
        }

        /// Pointer press on the tree's blank space: gives the tree focus on
        /// the landing stop so arrow keys work next, without painting a
        /// resting keyboard glass box on mouse interaction.
        fn land_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.land_inner(false, window, cx);
        }

        fn land_inner(&mut self, show_ring: bool, window: &mut Window, cx: &mut Context<Self>) {
            if !self.keys_live(cx) {
                return;
            }
            let key = self.landing(cx);
            self.keys_ring = show_ring;
            self.card_row = None;
            if let Some(keys) = &self.card_keys {
                keys.update(cx, |k, _| k.close());
            }
            if let Some(focus) = &self.focus {
                window.focus(focus, cx);
            }
            self.go(key, cx);
        }

        /// The keyboard onto the row `key`, the tree scrolling (only the
        /// tree) to show it.
        fn go(&mut self, key: Option<String>, cx: &mut Context<Self>) {
            if let Some(row) = key
                .as_ref()
                .and_then(|k| self.stops.iter().find(|s| &s.key == k))
                .and_then(|s| s.list_row)
            {
                self.list.scroll_to_reveal_item(row);
            }
            self.keys_row = key;
            cx.notify();
        }

        fn at(&self) -> Option<(usize, KeyStop)> {
            let key = self.keys_row.as_ref()?;
            self.stops
                .iter()
                .position(|s| &s.key == key)
                .map(|i| (i, self.stops[i].clone()))
        }

        /// The tree's own key, if the keyboard walks it now: `None` passes
        /// the key on.
        fn keyed(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Option<(usize, KeyStop)> {
            if !self.keys_live(cx) {
                cx.propagate();
                return None;
            }
            self.keys_ring = true;
            match self.at() {
                Some(at) => Some(at),
                None => {
                    self.land(window, cx);
                    None
                }
            }
        }

        fn key_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((i, stop)) = self.keyed(window, cx) else {
                return;
            };
            if stop.tile {
                return self.grid_step(GridStep::Up, i, &stop, cx);
            }
            if i == 0 {
                // The Tab row is above the first row.
                if let Some(sidebar) = self
                    .host
                    .page
                    .workspace
                    .upgrade()
                    .and_then(|ws| ws.read(cx).v3_sidebar.clone())
                {
                    sidebar.update(cx, |s, cx| s.keyboard_to_tabs(window, cx));
                }
                return;
            }
            let key = self.stops[i - 1].key.clone();
            self.go(Some(key), cx);
        }

        fn key_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((i, stop)) = self.keyed(window, cx) else {
                return;
            };
            if stop.tile {
                return self.grid_step(GridStep::Down, i, &stop, cx);
            }
            if let Some(next) = self.stops.get(i + 1) {
                let key = next.key.clone();
                self.go(Some(key), cx);
            }
        }

        fn key_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((i, stop)) = self.keyed(window, cx) else {
                return;
            };
            if stop.tile {
                return self.grid_step(GridStep::Right, i, &stop, cx);
            }
            if stop.holds && stop.folded {
                self.toggle(&stop.id, cx);
                return;
            }
            if stop.holds
                && let Some(first) = self
                    .stops
                    .get(i + 1)
                    .filter(|next| next.parent.as_deref() == Some(stop.key.as_str()))
            {
                let key = first.key.clone();
                self.go(Some(key), cx);
            }
        }

        fn key_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((i, stop)) = self.keyed(window, cx) else {
                return;
            };
            if stop.tile {
                return self.grid_step(GridStep::Left, i, &stop, cx);
            }
            if stop.holds && !stop.folded && stop.list_row.is_some() {
                self.toggle(&stop.id, cx);
                return;
            }
            if let Some(parent) = stop.parent {
                self.go(Some(parent), cx);
            }
        }

        /// Enter: the row's page, a preview, the keyboard staying here;
        /// on the row of the page in front, that page kept and the keyboard
        /// there. The row's own page, not an unfolding.
        fn key_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((_, stop)) = self.keyed(window, cx) else {
                return;
            };
            let Some(target) = entry_target(&stop.id) else {
                return;
            };
            let Some(ws) = self.host.page.workspace.upgrade() else {
                return;
            };
            let in_front = ws
                .read(cx)
                .nav
                .current()
                .is_some_and(|current| current.same_page(&target));
            if in_front {
                ws.update(cx, |ws, cx| {
                    ws.open(target, Open::KEEP, cx);
                    ws.keyboard_to_page(window, cx);
                });
            } else {
                ws.update(cx, |ws, cx| ws.open(target, Open::PREVIEW.stay(), cx));
            }
        }

        /// Space: the row's card, the keyboard on its first row.
        fn key_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some((_, stop)) = self.keyed(window, cx) else {
                return;
            };
            let Some(keys) = self.card_keys.clone() else {
                return;
            };
            self.card_row = Some(stop.key);
            keys.update(cx, |k, cx| k.open(window, cx));
            cx.notify();
        }

        /// Esc: back to the page (a layer over the workspace goes first).
        fn key_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if !self.keys_live(cx) {
                cx.propagate();
                return;
            }
            let Some(ws) = self.host.page.workspace.upgrade() else {
                return;
            };
            if ws.read(cx).top_layer().is_some() {
                cx.propagate();
                return;
            }
            ws.update(cx, |ws, cx| ws.keyboard_to_page(window, cx));
        }

        /// Esc or Space in the card: it closes, the keyboard back on its row.
        fn card_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if let Some(keys) = &self.card_keys {
                keys.update(cx, |k, cx| {
                    k.close();
                    cx.notify();
                });
            }
            self.card_row = None;
            if let Some(focus) = &self.focus {
                window.focus(focus, cx);
            }
            cx.notify();
        }

        /// Enter in the card: its row runs. 「放进最近删除」 closes it, the
        /// keyboard on the row after (the one before, at the end); every
        /// other row closes it, the keyboard going where the row goes (a
        /// page, a dialog).
        fn card_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let (Some(keys), Some(row_key)) = (self.card_keys.clone(), self.card_row.clone())
            else {
                return;
            };
            // The row the keyboard is on, by its id: rows that came or went
            // since the card was drawn (a sync) never shift it onto another;
            // a row that is gone runs nothing.
            let Some(at_id) = keys.read(cx).at_id() else {
                return;
            };
            let Some(stop) = self.stops.iter().find(|s| s.key == row_key).cloned() else {
                return;
            };
            let (Some(target), Some(ws)) =
                (entry_target(&stop.id), self.host.page.workspace.upgrade())
            else {
                return;
            };
            let host = dr_shell::pages::PageMenuHost::of(&ws, cx);
            let rows =
                dr_shell::v3::card::rows(&target, &host, &dr_shell::pages::CardRows::default(), cx);
            let Some(row) = rows.iter().find(|r| r.id == at_id) else {
                return;
            };
            let Some(run) = row.run.clone() else {
                return;
            };
            let trash = row.id.as_ref() == dr_shell::v3::card::TRASH;
            if trash {
                let next = self.after_trash(&stop, cx);
                self.card_close(window, cx);
                self.go(next, cx);
                window.defer(cx, move |window, cx| run(window, cx));
                return;
            }
            keys.update(cx, |k, cx| {
                k.close();
                cx.notify();
            });
            self.card_row = None;
            cx.notify();
            // The row has the keyboard while the row runs: a dialog that
            // gives back the keyboard it found on closing gives it back here.
            let Some(tree) = self.focus.clone() else {
                return;
            };
            window.focus(&tree, cx);
            window.defer(cx, move |window, cx| {
                run(window, cx);
                // Nothing took the keyboard (a page opened, not a dialog):
                // it goes to the page in front.
                if tree.is_focused(window) {
                    ws.update(cx, |ws, cx| ws.keyboard_to_page(window, cx));
                }
            });
        }

        /// The row the keyboard goes to once `stop`'s entry is in Recently
        /// Deleted: the next row that stays (not it, not what lives under it,
        /// wherever shown), else the one before.
        fn after_trash(&self, stop: &KeyStop, cx: &App) -> Option<String> {
            let mut gone: BTreeSet<String> = BTreeSet::from([stop.id.clone()]);
            if let Some(v) = self.host.page.book.v3() {
                let mut todo = vec![stop.id.clone()];
                while let Some(id) = todo.pop() {
                    if let Some(l) = v.levels.get(&id) {
                        for child in &l.children {
                            if gone.insert(child.clone()) {
                                todo.push(child.clone());
                            }
                        }
                    }
                }
            }
            let _ = cx;
            let gone_keys: Vec<&str> = self
                .stops
                .iter()
                .filter(|s| gone.contains(&s.id))
                .map(|s| s.key.as_str())
                .collect();
            let stays = |s: &&KeyStop| {
                !gone.contains(&s.id)
                    && !gone_keys
                        .iter()
                        .any(|k| s.key.starts_with(&format!("{k}/")))
            };
            let i = self.stops.iter().position(|s| s.key == stop.key)?;
            self.stops[i + 1..]
                .iter()
                .find(stays)
                .or_else(|| self.stops[..i].iter().rev().find(stays))
                .map(|s| s.key.clone())
        }

        /// ←→↑↓ on a compact index's tile, by where the tiles were drawn: ← → one
        /// tile (← on the first goes out to the row it is under), ↑↓ the
        /// line above or below, to its tile nearest across; past the first
        /// or last line, out of the grid to the row before or after it.
        fn grid_step(&mut self, step: GridStep, i: usize, stop: &KeyStop, cx: &mut Context<Self>) {
            // The run of tiles this one is in.
            let mut first = i;
            while first > 0
                && self.stops[first - 1].tile
                && self.stops[first - 1].parent == stop.parent
            {
                first -= 1;
            }
            let mut last = i;
            while last + 1 < self.stops.len()
                && self.stops[last + 1].tile
                && self.stops[last + 1].parent == stop.parent
            {
                last += 1;
            }
            let tiles: Vec<KeyStop> = self.stops[first..=last].to_vec();
            let at = i - first;
            let next = match step {
                GridStep::Left if at > 0 => Some(tiles[at - 1].key.clone()),
                GridStep::Left => stop.parent.clone(),
                GridStep::Right => tiles.get(at + 1).map(|t| t.key.clone()),
                GridStep::Up | GridStep::Down => {
                    // Last frame's cells; a tile not drawn falls back on the
                    // list's own lines.
                    let drawn: Option<Vec<(f32, f32)>> = {
                        let bounds = self.tile_bounds.borrow();
                        tiles
                            .iter()
                            .map(|t| {
                                bounds.get(&t.key).and_then(|b| *b.read(cx)).map(|b| {
                                    (f32::from(b.center().x), f32::from(b.origin.y).round())
                                })
                            })
                            .collect()
                    };
                    let places: Vec<(f32, f32)> = drawn.unwrap_or_else(|| {
                        let mut col = 0;
                        let mut line = None;
                        tiles
                            .iter()
                            .map(|t| {
                                if line != t.list_row {
                                    line = t.list_row;
                                    col = 0;
                                }
                                col += 1;
                                (col as f32, t.list_row.unwrap_or(0) as f32)
                            })
                            .collect()
                    });
                    let mut lines: Vec<f32> = places.iter().map(|p| p.1).collect();
                    lines.sort_by(f32::total_cmp);
                    lines.dedup();
                    let here = places[at];
                    let li = lines.iter().position(|y| *y == here.1).unwrap_or(0);
                    let to = match step {
                        GridStep::Up => li.checked_sub(1),
                        _ => Some(li + 1).filter(|l| *l < lines.len()),
                    };
                    match to {
                        Some(l) => places
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| p.1 == lines[l])
                            .min_by(|a, b| {
                                (a.1.0 - here.0).abs().total_cmp(&(b.1.0 - here.0).abs())
                            })
                            .map(|(j, _)| tiles[j].key.clone()),
                        None => {
                            let out = match step {
                                GridStep::Up => first.checked_sub(1),
                                _ => Some(last + 1).filter(|n| *n < self.stops.len()),
                            };
                            out.map(|n| self.stops[n].key.clone())
                        }
                    }
                }
            };
            if next.is_some() {
                self.go(next, cx);
            }
        }
        fn entry(
            &self,
            id: &str,
            depth: usize,
            tile: bool,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            // The Tab's own entry, above its list: the keyboard's first stop.
            let key = stop_key(None, id, false);
            let shape = if tile { Shape::Tile } else { Shape::Row };
            self.entry_at(id, depth, shape, "root", None, Some(&key), None, window, cx)
        }
        fn entry_scoped(
            &self,
            id: &str,
            tile: bool,
            scope: &str,
            key: Option<&str>,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let shape = if tile { Shape::Tile } else { Shape::Row };
            self.entry_at(id, 0, shape, scope, None, key, None, window, cx)
        }
        /// The stop of list row `row` (its tile `id`'s for a line of tiles).
        fn stop_of(&self, row: usize, id: &str) -> Option<String> {
            self.stops
                .iter()
                .find(|s| s.list_row == Some(row) && s.id == id)
                .map(|s| s.key.clone())
        }
        #[allow(clippy::too_many_arguments)]
        fn entry_at(
            &self,
            id: &str,
            depth: usize,
            shape: Shape,
            scope: &str,
            hung_host: Option<&str>,
            key: Option<&str>,
            trail: Option<AnyElement>,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let Some(v) = self.host.page.book.v3() else {
                return div().into_any_element();
            };
            let Some(entry) = v.entry(id) else {
                return div().into_any_element();
            };
            let Some(target) = entry_target(id) else {
                return div().into_any_element();
            };
            let tile = shape == Shape::Tile;
            let legend = shape == Shape::Legend;
            let is_member = hung_host.is_some();
            let is_level = v.levels.contains_key(id);
            // The column's 「A」/「M」 after a tile's or a frame's name, as on
            // its rows; its words not (2026-12-05, the author: 乙).
            let unread_kind = (self.host.surface.is_sidebar() && (tile || legend))
                .then(|| self.unread_of(v, id, cx))
                .flatten();
            // A compact index's tile whose name its widest cannot hold: a
            // line to itself, the name wrapping there, uncut.
            let wide = tile
                && self.display == Display::Compact
                && super::too_long_in(
                    &entry.title,
                    Theme::of(window, cx).scale.body,
                    unread_kind.is_some(),
                    self.room_in(window, cx).tile_chrome(),
                );
            let row_can_reorder =
                self.can_reorder() && scope != "root" && id != self.host.level && !is_member;
            let hung_can_reorder = hung_host.is_some_and(|host| self.hung_can_reorder(host));
            let (mark, color) = self.host.page.book.mark(&target);
            let weak = self.host.page.workspace.clone();
            let card_ws = weak.upgrade();
            // A row just back from 「最近删除」 flashes once.
            let selected = card_ws
                .as_ref()
                .is_some_and(|ws| ws.read(cx).nav.is_selected(&target))
                || (self.host.surface.is_sidebar()
                    && dr_shell::v3::trash::flashing(id, window, cx));
            // The keyboard (KB): its row lit, the card it opened.
            let key = key.filter(|_| self.walks()).map(str::to_owned);
            let lit = key.is_some()
                && key == self.keys_row
                && self.keys_ring
                && self.keys_live(cx)
                && self.has_keyboard(window, cx);
            let card_keys = self
                .card_keys
                .clone()
                .filter(|_| key.is_some() && key == self.card_row);
            let open = target.clone();
            let me = self.me.clone();
            let tree_focus = self.focus.clone();
            let row_key = key.clone();
            let in_column = self.host.surface.is_sidebar();
            let on_click = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                let Some(ws) = weak.upgrade() else {
                    return;
                };
                let keep = event.click_count() > 1;
                let walked = row_key.is_some()
                    && me.upgrade().is_some_and(|this| this.read(cx).keys_live(cx));
                if !walked {
                    ws.update(cx, |ws, cx| {
                        ws.open(
                            open.clone(),
                            if keep { Open::KEEP } else { Open::PREVIEW },
                            cx,
                        )
                    });
                } else if keep {
                    // A double click keeps the page and gives it the keyboard.
                    ws.update(cx, |ws, cx| {
                        ws.open(open.clone(), Open::KEEP, cx);
                        ws.keyboard_to_page(window, cx);
                    });
                } else {
                    // A click previews the page; the keyboard stays in the
                    // tree, on this row.
                    ws.update(cx, |ws, cx| ws.open(open.clone(), Open::PREVIEW.stay(), cx));
                    let _ = me.update(cx, |this, cx| {
                        if let Some(keys) = &this.card_keys {
                            keys.update(cx, |k, _| k.close());
                        }
                        this.card_row = None;
                        this.keys_row = row_key.clone();
                        this.keys_ring = false;
                        cx.notify();
                    });
                    if let Some(focus) = &tree_focus {
                        window.focus(focus, cx);
                    }
                }
            };
            let cell_id: SharedString = format!("g2-entry-{}-{scope}-{id}", self.host.level).into();
            let room = self.room_in(window, cx);
            let cell = if tile || legend {
                let theme = Theme::of(window, cx);
                // A folded level's legend, its frame gone, spaces its mark
                // and name as the rows round it do (r1206 E).
                let legend_t = if legend { self.legend_in(id) } else { 1.0 };
                let (pad_x, gap) = if legend {
                    (
                        between(room.cell_pad, room.tile_pad_x, legend_t),
                        between(room.cell_gap, MARK_GAP, legend_t),
                    )
                } else {
                    (room.tile_pad_x, MARK_GAP)
                };
                // Folded, the name is the size of the rows' names round it;
                // open, the frame's name, a size up; between, as the frame
                // fades (r1206).
                let name_px = if legend {
                    between(theme.scale.secondary, theme.scale.body, legend_t)
                } else {
                    theme.scale.body
                };
                // A legend's cell begins clear of its fold's arrow.
                let clear = if legend { ARROW_CLEAR } else { 0.0 };
                let unread = unread_kind.map(|kind| {
                    unread_mark(
                        kind,
                        format!("g2-unread-{}-{scope}-{id}", self.host.level),
                        id,
                        window,
                        cx,
                    )
                });
                let keyed_selector = cell_id.clone();
                let tile_cell = div()
                    .id(cell_id.clone())
                    .when(lit, |el| {
                        el.debug_selector(move || format!("{keyed_selector}-keyboard"))
                    })
                    .relative();
                // A tile and a frame's name take a row's ring under the
                // pointer, held still where the keyboard is (r1206: 「紧凑
                // 索引砂笔框里面的cell没有hover效果」).
                dr_ui::components::cell::with_ring(
                    tile_cell,
                    &ElementId::from(cell_id.clone()),
                    color,
                    selected,
                    lit,
                    true,
                    window,
                    cx,
                )
                .when(!legend, |el| {
                    el.min_h(px(room.tile(&theme.scale)))
                        .py(px(room.tile_pad_y))
                })
                // The legend: the level's name in its serif, on the plate
                // of desk that hides the frame's top edge.
                .when(legend, |el| el.h(px(room.plate)))
                // What it holds begins a gap further in than its padding,
                // where it stood while the frame at rest took a place among
                // its children (it takes none now, r1206).
                .ml(px(clear))
                .pl(px(pad_x + gap - clear))
                .pr(px(pad_x))
                .flex()
                .items_center()
                .gap(px(gap))
                .min_w_0()
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(entry.title.clone())
                .aria_selected(selected)
                .font_role(if legend { Role::Structure } else { Role::Ui })
                .type_px(name_px, theme.scale.line_body)
                .text_color(theme.palette.ink(if selected { 1 } else { 2 }).solid())
                .on_click(on_click)
                .child(
                    SandFrame::new(SharedString::from(format!("{cell_id}-frame")), selected)
                        .when_some(color, |frame, color| frame.color(color)),
                )
                .child({
                    let side = if legend { 14.0 } else { 10.0 };
                    div().flex_none().size(px(side)).child(
                        KindMark::new(SharedString::from(format!("{cell_id}-mark")), mark)
                            .scale(side / 14.0)
                            .when_some(color, |mark, color| mark.color(color)),
                    )
                })
                .child({
                    let name_selector = format!(
                        "{}-{id}",
                        if legend {
                            "v3-legend-name"
                        } else {
                            "g2-tile-name"
                        }
                    );
                    let name = div().debug_selector(move || name_selector).min_w_0();
                    // A legend is as wide as its name (the plate shows
                    // the frame's top edge beside it), a tile as wide
                    // as its line gives it.
                    let name = if legend {
                        name.flex_initial()
                    } else {
                        name.flex_1()
                    };
                    let name = if wide {
                        // Wraps by the editor's rules, uncut unless it is no
                        // name but a passage put in its place.
                        name.child(
                            dr_ui::text::wrapped(entry.title.clone()).max_lines(super::TILE_LINES),
                        )
                    } else {
                        name.truncate().child(entry.title.clone())
                    };
                    // An attached entry's tile: the mark under its name
                    // (2026-12-06 作者定), beside the clipped name in a
                    // box that does not clip.
                    if is_member && tile {
                        let mark_selector = format!("v3-hung-mark-{id}");
                        div().relative().flex_1().min_w_0().child(name).child(
                            sand::hung_mark(window, cx).debug_selector(move || mark_selector),
                        )
                    } else {
                        name
                    }
                })
                // The row's 「A」/「M」 after the name, its words not
                // (2026-12-05, the author: 乙).
                .children(unread)
                .children(trail)
                .into_any_element()
            } else {
                let theme = Theme::of(window, cx);
                let p = theme.palette;
                let s = theme.scale;
                let (words, muted_row, unread_badge, updated_tag) = self
                    .host
                    .page
                    .book
                    .v3()
                    .map(|v| {
                        let w = v.entry_words(id);
                        let muted = v.is_resting_or_discarded(id);
                        let unread = self.unread_of(v, id, cx);
                        let updated = (self.sort == SortOrder::Updated)
                            .then(|| {
                                self.updated.get(id).map(|(ms, _)| *ms).or_else(|| {
                                    v.entry(id)
                                        .and_then(|e| e.updated_at.or(e.created_at))
                                        .map(|s| s.saturating_mul(1000))
                                })
                            })
                            .flatten()
                            .filter(|&ms| ms > 0)
                            .and_then(|ms| {
                                let dt = chrono::DateTime::from_timestamp_millis(ms)?;
                                Some(dt.with_timezone(&chrono::Local).format("%m/%d").to_string())
                            });
                        (w, muted, unread, updated)
                    })
                    .unwrap_or((0, false, None, None));
                let trailing_meta = (self.host.surface.is_sidebar()
                    && (words > 0 || unread_badge.is_some() || updated_tag.is_some()))
                .then(|| {
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when_some(unread_badge, |el, kind| {
                            el.child(unread_mark(
                                kind,
                                format!("g2-unread-{}-{scope}-{id}", self.host.level),
                                id,
                                window,
                                cx,
                            ))
                        })
                        .when(words > 0, |el| {
                            el.child(
                                div()
                                    .font_role(Role::Index)
                                    .tabular_nums()
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(4).solid())
                                    .child(format_short_words(words)),
                            )
                        })
                        .when_some(updated_tag, |el, tag| {
                            el.child(
                                div()
                                    .font_role(Role::Index)
                                    .tabular_nums()
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(4).solid())
                                    .child(tag),
                            )
                        })
                });
                let cell = SandCell::new(cell_id, entry.title.clone())
                    .mark(mark)
                    .color_opt(color)
                    .selected(selected)
                    .keyboard(lit)
                    .font(if is_level { Role::Structure } else { Role::Ui })
                    // An attached row in the left column: the mark under its
                    // name (2026-12-06 作者定).
                    .hung(is_member && self.host.surface.is_sidebar())
                    .when(self.host.surface.is_sidebar(), |cell| cell.column(room))
                    // After a fold's arrow, clear of it (r1206).
                    .when(shape == Shape::FoldRow, |cell| cell.clear_left(ARROW_CLEAR))
                    .on_click(on_click)
                    // Where an attached entry lives, on the entry page's
                    // 「挂在这里的条目」.
                    .when(
                        is_member && self.host.surface == DisplaySurface::Members,
                        |cell| {
                            cell.child(
                                div()
                                    .flex_none()
                                    .font_role(Role::Ui)
                                    .type_px(theme.scale.caption, theme.scale.line_caption)
                                    .text_color(theme.palette.muted().solid())
                                    .child(dr_shell::v3::page::lives_in(
                                        &self.host.page.book,
                                        id,
                                        cx,
                                    )),
                            )
                        },
                    )
                    .when_some(trailing_meta, |cell, meta| cell.child(meta))
                    .when_some(trail, |cell, trail| cell.child(trail));
                if muted_row {
                    div().w_full().opacity(0.62).child(cell).into_any_element()
                } else {
                    cell.into_any_element()
                }
            };
            let card_id = format!("g2-card-{}-{scope}-{id}", self.host.level);
            let cell = match card_ws {
                Some(ws) if self.host.surface.is_sidebar() => {
                    let me = self.me.clone();
                    let hovered_row = key.clone();
                    let card = hover_card::SidebarCard {
                        cards: self.sidebar_cards.clone(),
                        edge: self.column_right.get().filter(|_| self.dressed_tree()),
                        on_pointer_open: Some(Rc::new(move |window, cx| {
                            let _ = me.update(cx, |this, cx| {
                                if let Some(open_row) = this.card_row(cx)
                                    && Some(open_row) != hovered_row.as_deref()
                                    && this.has_keyboard(window, cx)
                                {
                                    this.card_close(window, cx);
                                }
                            });
                        })),
                    };
                    dr_shell::workspace::sidebar_page_hover_card(
                        card_id, cell, &target, &ws, card_keys, card, cx,
                    )
                }
                Some(ws) => dr_shell::workspace::page_hover_card(
                    card_id,
                    cell,
                    &target,
                    &ws,
                    Default::default(),
                    cx,
                ),
                None => cell,
            };
            let bounds = overlay::use_bounds(
                SharedString::from(format!("g2-drop-bounds-{}-{scope}-{id}", self.host.level)),
                window,
                cx,
            );
            // Where a tile was drawn, for the keyboard's ↑↓.
            if tile && let Some(key) = &key {
                self.tile_bounds
                    .borrow_mut()
                    .insert(key.clone(), bounds.clone());
            }
            let pressing = self.me.clone();
            let can_bounds = bounds.clone();
            let over_bounds = bounds.clone();
            let drop_bounds = bounds.clone();
            let grab_bounds = bounds.clone();
            let drag_focus = self.focus.clone();
            let drop_focus = self.focus.clone();
            let start = window.use_keyed_state(
                SharedString::from(format!("g2-drag-start-{}-{scope}-{id}", self.host.level)),
                cx,
                |_, _| None::<Point<Pixels>>,
            );
            let pressed = start.clone();
            let mut drag = EntryDrag::new(self.host.page.clone(), id, entry.title.clone())
                .with_source(EntryDragSource { start });
            if let Some(host) = hung_host {
                drag = drag.with_hung_host(host);
            }
            let ghost = entry.title.clone();
            let page = self.host.page.clone();
            let can_page = page.clone();
            let onto = id.to_owned();
            let can_onto = onto.clone();
            let is_sidebar = self.host.surface.is_sidebar();
            // The left column's compact index stands each row where its
            // look says and draws its guides itself (`RowLook`).
            let pad_left = depth.min(20) as f32 * 14.0;
            let palette = Theme::of(window, cx).palette;
            let body_px = Theme::of(window, cx).scale.body;
            let wash = palette.wash_accent();
            let line = palette.accent.alpha(0.55);
            // A compact index's tile: as wide as its name to begin with,
            // then as much of its line as falls to it (0.1's flow, its
            // lines laid out by `index::lines`); elsewhere a tile is cut at
            // its widest.
            let flowing = tile && !wide && self.display == Display::Compact;
            let onto_host = hung_host.map(str::to_owned);
            let can_host = onto_host.clone();
            let slot_host = onto_host.clone();
            let slot_for = move |bounds: &Entity<Option<Bounds<Pixels>>>,
                                 window: &Window,
                                 cx: &App,
                                 drag: &EntryDrag,
                                 host: &Option<String>| {
                let reorder_hung = hung_can_reorder && host.is_some() && &drag.hung_host == host;
                bounds
                    .read(cx)
                    .as_ref()
                    .map(|b| {
                        drop_slot_at(
                            *b,
                            window.mouse_position(),
                            is_level && !reorder_hung,
                            tile,
                            row_can_reorder || reorder_hung,
                        )
                    })
                    .unwrap_or(if is_level || !row_can_reorder {
                        DropSlot::Into
                    } else {
                        DropSlot::After
                    })
            };
            let row_selector = key.clone();
            div()
                .id(SharedString::from(format!(
                    "g2-drag-{}-{scope}-{id}",
                    self.host.level
                )))
                .when_some(row_selector, |el, key| {
                    el.debug_selector(move || format!("kb-row-{key}"))
                })
                .relative()
                .when((!tile && !legend) || wide, |el| el.w_full())
                .pl(px(pad_left))
                .min_w_0()
                .when(flowing, |el| {
                    // With room for its 「A」/「M」, as its line gave it.
                    let mark = if unread_kind.is_some() {
                        super::MARK_ROOM
                    } else {
                        0.0
                    };
                    let basis = super::tile_basis_in(&entry.title, body_px, room.tile_chrome());
                    el.flex_basis(px(basis + mark))
                        .flex_grow_1()
                        .flex_shrink(1.0)
                })
                .when(tile && !wide && !flowing, |el| {
                    el.min_w(px(super::tile_basis(&entry.title, body_px)))
                        .max_w(px(super::TILE_WIDEST))
                        .flex_1()
                })
                .when(legend, |el| el.flex_initial())
                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                    pressed.update(cx, |start, _| *start = Some(event.position));
                    // A press on a row, not on the tree's blank space.
                    let _ = pressing.update(cx, |this, _| this.pressing_row = true);
                })
                .on_drag(drag, move |drag, _, window, cx| {
                    if let Some(focus) = &drag_focus {
                        focus.focus(window, cx);
                    }
                    let source = drag.source::<EntryDragSource>().expect("G2 drag source");
                    if source.start.read(cx).is_none() {
                        source
                            .start
                            .update(cx, |start, _| *start = Some(window.mouse_position()));
                    }
                    if let Some(press) = *source.start.read(cx)
                        && let Some(bounds) = grab_bounds.read(cx).as_ref()
                    {
                        drag.set_grab(f32::from(press.x - bounds.origin.x));
                    }
                    let pill = Pill::new(ghost.clone()).mark(mark, color);
                    let at = window.mouse_position();
                    cx.new(|_| DraggedPill::new(pill, at))
                })
                .can_drop(move |value, window, cx| {
                    value.downcast_ref::<EntryDrag>().is_some_and(|drag| {
                        if !drag.matches(&can_page) {
                            return false;
                        }
                        if drag.timeline_clip.is_some() {
                            return is_sidebar;
                        }
                        let slot = slot_for(&can_bounds, window, cx, drag, &can_host);
                        if let Some(from_host) = &drag.hung_host {
                            return resolve_hung_drop(
                                &drag.page().book,
                                &drag.entry,
                                from_host,
                                &can_onto,
                                can_host.as_deref(),
                                slot,
                                window.modifiers().alt,
                            )
                            .is_some();
                        }
                        resolve_drop_with(
                            &drag.page().book,
                            &drag.entry,
                            &can_onto,
                            slot,
                            row_can_reorder,
                            is_member,
                            window.modifiers().alt,
                        )
                        .is_some()
                    })
                })
                .drag_over::<EntryDrag>(move |style, drag, window, cx| {
                    if drag.timeline_clip.is_some()
                        || (drag.hung_host.is_some() && drag.hung_host != slot_host)
                    {
                        return style.bg(wash);
                    }
                    let slot = slot_for(&over_bounds, window, cx, drag, &slot_host);
                    if slot == DropSlot::Into || tile {
                        style.bg(wash)
                    } else if slot == DropSlot::Before {
                        style
                            .border_t(px(dr_ui::tokens::surface::INDICATOR))
                            .border_color(line)
                    } else {
                        style
                            .border_b(px(dr_ui::tokens::surface::INDICATOR))
                            .border_color(line)
                    }
                })
                .on_drop(move |drag: &EntryDrag, window, cx| {
                    if let Some(focus) = &drop_focus {
                        focus.focus(window, cx);
                    }
                    let slot = slot_for(&drop_bounds, window, cx, drag, &onto_host);
                    let attach = window.modifiers().alt;
                    drop_on_resolved(
                        &page,
                        drag,
                        &onto,
                        slot,
                        row_can_reorder,
                        onto_host.as_deref(),
                        is_member,
                        attach,
                        cx,
                    );
                })
                .child(overlay::probe(bounds))
                .child(cell)
                // A finger that holds the row and then moves carries it, as
                // the pointer's drag does.
                .when(in_column, |el| el.child(dr_ui::touch::carried()))
                .into_any_element()
        }
        /// How many entries a level holds, at the end of its row.
        fn count_of(&self, id: &str, theme: &Theme) -> Option<AnyElement> {
            let level = self.host.page.book.v3()?.levels.get(id)?;
            let count = level.children.len() + level.members.len();
            let selector = format!("v3-level-count-{id}");
            (count > 0).then(|| {
                div()
                    .debug_selector(move || selector)
                    .flex_none()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(theme.scale.caption, theme.scale.line_caption)
                    .text_color(theme.palette.ink(4).solid())
                    .child(count.to_string())
                    .into_any_element()
            })
        }
        fn row(
            &self,
            row: &Row,
            list_row: Option<usize>,
            entity: &Entity<Self>,
            scope: &str,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let theme = Theme::of(window, cx);
            let room = self.room_in(window, cx);
            // A left-column Tab's tree: each row stands where its look
            // says, in the frames it crosses, its guides at its left.
            let look = list_row
                .filter(|_| self.dressed_tree())
                .and_then(|i| self.looks.get(i).map(|look| (i, look.clone())));
            match row {
                Row::Entry { id, depth } | Row::Member { id, depth, .. } => {
                    let hung_host = match row {
                        Row::Member { host, .. } => Some(host.as_str()),
                        _ => None,
                    };
                    let is_level_row = self
                        .host
                        .page
                        .book
                        .v3()
                        .is_some_and(|v| v.levels.contains_key(id));
                    let row_group: SharedString = format!("g2-row-grp-{scope}-{id}").into();
                    let row = div()
                        .id(row_group.clone())
                        .group(row_group.clone())
                        .relative()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .w_full();
                    let mut arrow = None;
                    // An attached level is not opened where it hangs in the
                    // left column (2026-12-06): no fold.
                    let is_level_row =
                        is_level_row && !(hung_host.is_some() && self.host.surface.is_sidebar());
                    if is_level_row {
                        let weak = entity.downgrade();
                        let id = id.clone();
                        let folded = self.folded.contains(&id);
                        let name = self
                            .host
                            .page
                            .book
                            .v3()
                            .and_then(|v| v.entry(&id))
                            .map(|e| e.title.clone())
                            .unwrap_or_default();
                        let fold_selector = format!("g2-fold-{scope}-{id}");
                        arrow = Some(
                            div()
                                .id(SharedString::from(fold_selector.clone()))
                                .debug_selector(move || fold_selector)
                                .size(px(ARROW_W))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                // Folding with the pointer leaves the keyboard
                                // where it was (the prototype).
                                .when(self.walks(), |el| {
                                    el.on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default()
                                    })
                                })
                                .role(gpui::Role::Button)
                                .aria_label(dr_shell::strings::tf(
                                    cx,
                                    if folded {
                                        keys::v3_levels::EXPAND
                                    } else {
                                        keys::v3_levels::COLLAPSE
                                    },
                                    &[("name", &name)],
                                ))
                                .child(sand::icon(
                                    if folded {
                                        Icon::ChevronRight
                                    } else {
                                        Icon::ChevronDown
                                    },
                                    11.0,
                                    theme.palette.ink(3).solid(),
                                ))
                                .on_click(move |_, _, cx| {
                                    let _ = weak.update(cx, |this, cx| this.toggle(&id, cx));
                                }),
                        );
                    }
                    let legend = look.as_ref().is_some_and(|(_, look)| look.legend);
                    // Where a press folds or unfolds the level: from the
                    // row's left edge up to its mark, the arrow and the room
                    // before the mark alike, folded or open (r1206: 「从这
                    // 一行左边缘一直到记号之前那整段都算箭头」). An open
                    // frame's name, set further in, answers from where its
                    // row stands folded, so a press that folded it unfolds it
                    // again where the pointer still is. `from` is the zone's
                    // left in the row, `to` its right (the mark).
                    let fold_zone = |from: f32, to: f32| {
                        let weak = entity.downgrade();
                        let id = id.clone();
                        let walks = self.walks();
                        let zone_selector = format!("g2-fold-zone-{scope}-{id}");
                        div()
                            .id(SharedString::from(zone_selector.clone()))
                            .debug_selector(move || zone_selector)
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(from))
                            .w(px((to - from).max(0.0)))
                            .cursor_pointer()
                            // Not the cell's press: no drag, no opening the
                            // entry; the keyboard stays where it was.
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                if walks {
                                    window.prevent_default();
                                }
                                cx.stop_propagation();
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = weak.update(cx, |this, cx| this.toggle(&id, cx));
                            })
                    };
                    // A row's mark stands its cell's padding and a gap
                    // after the arrow.
                    let cell_lead = room.cell_pad + room.cell_gap;
                    // The row's 「＋」, at its end inside the cell: the ring
                    // the pointer lights goes round it too, and the hover
                    // card, beside the cell, stands clear of it. A press on
                    // it is not the row's (no drag, no opening the entry)
                    // but closes the row's card, as a press on the row does.
                    // A finger has no hover to show it by: 「新建」 is on the
                    // card it holds up, and the row says how many it holds.
                    let quick_add =
                        (self.host.surface.is_sidebar() && is_level_row && !theme.touch())
                            .then(|| {
                                let run = self.quick_add(id, cx)?;
                                let cards = self.sidebar_cards.clone();
                                let add_selector = format!("g2-add-{scope}-{id}");
                                Some(
                                    div()
                                        .debug_selector(move || add_selector)
                                        .flex_none()
                                        .opacity(0.0)
                                        .group_hover(row_group.clone(), |st| st.opacity(1.0))
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            window.prevent_default();
                                            cx.stop_propagation();
                                            cards.dismiss(cx);
                                        })
                                        .child(
                                            PanelIconButton::new(
                                                SharedString::from(format!("g2-add-{scope}-{id}")),
                                                Icon::Plus,
                                            )
                                            .label(t(cx, keys::v3_shell::NEW_ENTRY))
                                            .on_click(
                                                move |event, window, cx| {
                                                    cx.stop_propagation();
                                                    // A double click makes one.
                                                    if event.click_count() <= 1 {
                                                        run(window, cx);
                                                    }
                                                },
                                            ),
                                        ),
                                )
                            })
                            .flatten()
                            .map(IntoElement::into_any_element)
                            .or_else(|| {
                                (self.host.surface.is_sidebar() && is_level_row && theme.touch())
                                    .then(|| self.count_of(id, &theme))
                                    .flatten()
                            });
                    let key = list_row.and_then(|i| self.stop_of(i, id));
                    let Some((i, look)) = look else {
                        // The row's depth stands between its arrow and its
                        // cell here.
                        let indent = (*depth).min(20) as f32 * 14.0;
                        let zone = arrow
                            .is_some()
                            .then(|| fold_zone(0.0, ARROW_W + indent + cell_lead));
                        let shape = if arrow.is_some() && *depth == 0 {
                            Shape::FoldRow
                        } else {
                            Shape::Row
                        };
                        return row
                            .pr(px(index::FRAME_RIGHT))
                            .children(arrow)
                            .child(div().flex_1().min_w_0().child(self.entry_at(
                                id,
                                *depth,
                                shape,
                                scope,
                                hung_host,
                                key.as_deref(),
                                quick_add,
                                window,
                                cx,
                            )))
                            .children(zone)
                            .into_any_element();
                    };
                    let content = if legend {
                        // The framed level's name on its plate of desk, set
                        // into the frame's top edge: its fold, its mark and
                        // name, no wider than the row. Folded, its frame
                        // gone, its fold stands where a row's does (r1206 E).
                        let t = self.legend_in(id);
                        let plate_pad = LEGEND_PLATE_PAD * t;
                        // How far in from where its row stands folded the
                        // name stands now (`dressed` sets it there).
                        let set_in = look
                            .row_at
                            .map_or(0.0, |(row_left, _)| (look.left - row_left) * t);
                        let (pad_x, gap) = (
                            between(room.cell_pad, room.tile_pad_x, t),
                            between(room.cell_gap, MARK_GAP, t),
                        );
                        let zone = arrow
                            .is_some()
                            .then(|| fold_zone(-set_in, plate_pad + ARROW_W + pad_x + gap));
                        let plate = paper::flat_surface(
                            theme.palette.desk,
                            div()
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("v3-legend-{id}")
                                })
                                .flex()
                                .items_center()
                                .flex_initial()
                                .min_w_0()
                                .max_w_full()
                                .overflow_hidden()
                                .h(px(room.plate))
                                .pl(px(plate_pad))
                                .rounded(px(2.0))
                                .children(arrow)
                                .child(self.entry_at(
                                    id,
                                    0,
                                    Shape::Legend,
                                    scope,
                                    hung_host,
                                    key.as_deref(),
                                    quick_add,
                                    window,
                                    cx,
                                )),
                        );
                        row.h(px(room.row(&theme.scale)))
                            .child(plate)
                            .children(zone)
                            .into_any_element()
                    } else {
                        // The list (VS Code's explorer): a row without a
                        // fold keeps its place, so names line up.
                        let spacer = (arrow.is_none() && self.display == Display::List)
                            .then(|| div().flex_none().w(px(ARROW_W)));
                        let shape = if arrow.is_some() || spacer.is_some() {
                            Shape::FoldRow
                        } else {
                            Shape::Row
                        };
                        let zone = arrow.is_some().then(|| fold_zone(0.0, ARROW_W + cell_lead));
                        row.children(arrow)
                            .children(spacer)
                            .child(div().flex_1().min_w_0().child(self.entry_at(
                                id,
                                0,
                                shape,
                                scope,
                                hung_host,
                                key.as_deref(),
                                quick_add,
                                window,
                                cx,
                            )))
                            .children(zone)
                            .into_any_element()
                    };
                    self.dressed(i, &look, content, window, cx)
                }
                Row::Tiles { ids, depth, host } => {
                    if let Some((i, look)) = look {
                        // One line of name tiles, each as wide as its name
                        // and then as much of the line as falls to it.
                        let line = div()
                            .w_full()
                            .flex()
                            .gap(px(room.tile_gap))
                            .py(px(room.line_pad_y))
                            .children(ids.iter().map(|id| {
                                let key = self.stop_of(i, id);
                                self.entry_at(
                                    id,
                                    0,
                                    Shape::Tile,
                                    scope,
                                    host.as_deref(),
                                    key.as_deref(),
                                    None,
                                    window,
                                    cx,
                                )
                            }))
                            .into_any_element();
                        return self.dressed(i, &look, line, window, cx);
                    }
                    // An entry page's grid: equal columns.
                    let inset = (*depth).min(20) as f32 * 14.0;
                    let width = self
                        .tile_space
                        .map(|(w, body)| super::tile_columns(w - inset, self.tile_units, body).1);
                    div()
                        .relative()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap(px(super::TILE_GAP))
                        .py(px(4.0))
                        .pl(px(inset))
                        .children(ids.iter().map(|id| {
                            let key = list_row.and_then(|i| self.stop_of(i, id));
                            super::in_column(
                                width,
                                self.entry_at(
                                    id,
                                    0,
                                    Shape::Tile,
                                    scope,
                                    host.as_deref(),
                                    key.as_deref(),
                                    None,
                                    window,
                                    cx,
                                ),
                            )
                        }))
                        .into_any_element()
                }
                Row::Island { id, members } => {
                    let color = entry_target(id)
                        .and_then(|t| self.host.page.book.mark(&t).1)
                        .unwrap_or(theme.palette.accent);
                    div()
                        .debug_selector({
                            let id = id.clone();
                            move || format!("g2-island-{id}")
                        })
                        .relative()
                        .mx(px(8.0))
                        .my(px(8.0))
                        .p(px(8.0))
                        .child(
                            div().absolute().inset_0().child(
                                SandFrame::new(SharedString::from(format!("g2-island-{id}")), true)
                                    .color(color),
                            ),
                        )
                        .child(self.row(
                            &Row::Entry {
                                id: id.clone(),
                                depth: 0,
                            },
                            list_row,
                            entity,
                            scope,
                            window,
                            cx,
                        ))
                        .child({
                            let units = self
                                .host
                                .page
                                .book
                                .v3()
                                .map(|v| {
                                    members
                                        .iter()
                                        .filter_map(|id| v.entry(id))
                                        .map(|e| super::name_units(&e.title))
                                        .fold(0.0, f32::max)
                                })
                                .unwrap_or(0.0);
                            const ISLAND_CARD_INSET: f32 = 32.0;
                            let width = self.tile_space.map(|(w, body)| {
                                super::tile_columns((w - ISLAND_CARD_INSET).max(0.0), units, body).1
                            });
                            div()
                                .relative()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(px(super::TILE_GAP))
                                .children(members.iter().map(|id| {
                                    let key = list_row.and_then(|i| self.stop_of(i, id));
                                    super::in_column(
                                        width,
                                        self.entry_scoped(
                                            id,
                                            true,
                                            scope,
                                            key.as_deref(),
                                            window,
                                            cx,
                                        ),
                                    )
                                }))
                        })
                        .into_any_element()
                }
                Row::TrashHead { count } => {
                    let weak = entity.downgrade();
                    let empty_action = self.trash_mount().map(|mount| {
                        let host = self.host.page.clone();
                        Rc::new(move |window: &mut Window, cx: &mut App| {
                            dr_shell::v3::trash::ask_empty(&host, &mount, window, cx);
                        }) as Rc<dyn Fn(&mut Window, &mut App)>
                    });
                    let head = dr_shell::v3::trash::head_with_empty(
                        self.trash_scope(),
                        *count,
                        self.trash_open,
                        move |_, cx| {
                            let _ = weak.update(cx, |this, cx| this.toggle_trash(cx));
                        },
                        empty_action,
                        window,
                        cx,
                    );
                    self.pointer_only(head)
                }
                Row::Trashed(row) => {
                    let (fold, restored) = (entity.downgrade(), entity.downgrade());
                    let hooks = dr_shell::v3::trash::RowHooks {
                        fold: Rc::new(move |id: &str, cx: &mut App| {
                            let _ = fold.update(cx, |this, cx| this.toggle_trashed(id, cx));
                        }),
                        restored: Rc::new(move |id: &str, cx: &mut App| {
                            let _ = restored.update(cx, |this, cx| this.reveal_restored(id, cx));
                        }),
                    };
                    let row = dr_shell::v3::trash::row(
                        &self.host.page,
                        self.trash_scope(),
                        row,
                        self.trash_unfolded.contains(&row.id),
                        self.sidebar_cards.clone(),
                        hooks,
                        window,
                        cx,
                    );
                    self.pointer_only(row)
                }
            }
        }
        /// A left-column tree's row `i` as its look draws it: the parts of
        /// the frames it crosses and its guides painted under it, its
        /// content where the look stands it, the room under it where frames
        /// close. The pointer over it shows the guides of its part of the
        /// tree.
        fn dressed(
            &self,
            i: usize,
            look: &RowLook,
            content: AnyElement,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            use dr_ui::sand::frame_box::{BORDER, FrameSlice};
            let theme = Theme::of(window, cx);
            let p = theme.palette;
            // 0.1's frame: ink 3 as sand on the desk, at 62%.
            let sand = p.sand_on(p.ink(3), p.desk);
            let ink = p.ink(4);
            let mut moving = false;
            let frames: Vec<(FramePart, f32)> = look
                .frames
                .iter()
                .filter_map(|f| {
                    let (shown, fading) = self.frame_shown(&f.level, f.open);
                    moving |= fading;
                    (shown > 0.003).then(|| (f.clone(), shown))
                })
                .collect();
            let guides: Vec<(Guide, f32)> = look
                .guides
                .iter()
                .filter_map(|g| {
                    let (shown, fading) = self.guide_shown(g);
                    moving |= fading;
                    (shown > 0.003).then(|| (g.clone(), shown))
                })
                .collect();
            let expected = look.height + look.below;
            // A legend's frame begins halfway down its row.
            let top = self.room_in(window, cx).row(&theme.scale) / 2.0 - BORDER / 2.0;
            let drawn = self.drawn.clone();
            let paint = canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let width = f32::from(bounds.size.width);
                    let height = f32::from(bounds.size.height);
                    {
                        let mut drawn = drawn.borrow_mut();
                        let off = height - expected;
                        if off.abs() > 0.5 {
                            drawn.insert(i, off);
                        } else {
                            drawn.remove(&i);
                        }
                    }
                    for (part, shown) in &frames {
                        // The sides repeat from the frame's top: from
                        // where the rows above this one were drawn.
                        let off: f32 = if part.from + 1 < i {
                            drawn
                                .borrow()
                                .range(part.from + 1..i)
                                .map(|(_, off)| off)
                                .sum()
                        } else {
                            0.0
                        };
                        FrameSlice {
                            left: part.left,
                            right: width - part.right,
                            top: part.top.then_some(top),
                            bottom: part.bottom.map(|b| height - b),
                            phase: part.phase + off,
                        }
                        .paint(
                            bounds,
                            sand.alpha(0.62 * shown),
                            window,
                            cx,
                        );
                    }
                    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                    for (guide, shown) in &guides {
                        let x = x0 + guide.x;
                        window.paint_quad(fill(
                            Bounds::new(point(px(x - 0.5), px(y0)), size(px(1.0), px(height))),
                            ink.alpha(0.7 * shown),
                        ));
                    }
                    dr_ui::anim::keep_going(moving, window);
                },
            )
            .absolute()
            .inset_0();
            // A legend stands in its frame as far as its frame shows: folded,
            // its frame gone, where a row stands (r1206 E).
            let (left, right) = match (look.legend, look.row_at, look.frames.last()) {
                (true, Some((row_left, row_right)), Some(frame)) => {
                    let t = self.legend_in(&frame.level);
                    (
                        between(row_left, look.left, t),
                        between(row_right, look.right, t),
                    )
                }
                _ => (look.left, look.right),
            };
            let hover = look.hover.clone();
            let me = self.me.clone();
            div()
                .id(SharedString::from(format!("v3-index-row-{i}")))
                .relative()
                .w_full()
                .pb(px(look.below))
                .on_hover(move |hovered, _, cx| {
                    if *hovered {
                        let _ = me.update(cx, |this, cx| this.set_hover(hover.clone(), cx));
                    }
                })
                .child(paint)
                .child(div().w_full().pl(px(left)).pr(px(right)).child(content))
                .into_any_element()
        }
        /// The 「A」 or 「M」 of entry `id`: the Agent or the Markdown folder
        /// changed it and the author has not looked yet. A folded level
        /// carries the one of what lies beneath it.
        fn unread_of(
            &self,
            v: &dr_shell::book::v3::BookV3,
            id: &str,
            cx: &App,
        ) -> Option<UnreadBadge> {
            let badges = unread_badges(&self.host.page.library, cx);
            if self.folded.contains(id) {
                entry_or_subtree_badge(v, id, &badges)
            } else {
                badges.get(id).copied()
            }
        }
        /// 「最近删除」 is the pointer's: a press on it is a press on a row,
        /// not on the tree's blank space, so the keyboard stays where it was
        /// (the tree's press would land it on the first row).
        fn pointer_only(&self, el: AnyElement) -> AnyElement {
            let pressing = self.me.clone();
            div()
                .w_full()
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    let _ = pressing.update(cx, |this, _| this.pressing_row = true);
                })
                .child(el)
                .into_any_element()
        }
    }

    /// The small 「A」 (the Agent) or 「M」 (the Markdown folder) a row of the
    /// column, a tile or a frame's name carries after its name, as
    /// [`LevelDisplay::unread_of`] gives it, for `entry`.
    fn unread_mark(
        kind: UnreadBadge,
        id: String,
        entry: &str,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let (glyph, tint, label_key) = match kind {
            UnreadBadge::Agent => ("A", p.accent, keys::v3_shell::AGENT_UNREAD),
            UnreadBadge::External => ("M", p.accent, keys::v3_shell::EXTERNAL_UNREAD),
        };
        let label = t(cx, label_key);
        let selector = format!("g2-unread-{glyph}-{entry}");
        div()
            .id(SharedString::from(id))
            .debug_selector(move || selector)
            .flex_none()
            .role(gpui::Role::Label)
            .aria_label(label.clone())
            .tooltip(dr_ui::components::tooltip::tooltip(label))
            .px(px(4.0))
            .rounded(px(3.0))
            .bg(p.wash_accent_strong())
            .text_color(tint.solid())
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.micro, s.line_micro)
            .child(glyph)
            .into_any_element()
    }

    impl Render for LevelDisplay {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            // Which tiles carry an 「A」 or 「M」 changed: their lines again,
            // with room for it (without reading the book again).
            if self.display == Display::Compact && self.host.surface.is_sidebar() {
                let marks: BTreeSet<String> = unread_badges(&self.host.page.library, cx)
                    .into_keys()
                    .collect();
                if marks != self.laid_marks {
                    self.laid_marks = marks;
                    self.lay_out(None);
                }
            }
            // The column's density changed (界面紧凑度): the tree again.
            let room = self.room_in(window, cx);
            if room != self.room {
                self.room = room;
                if self.dressed_tree() {
                    self.lay_out(None);
                }
            }
            let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
            let walks = self.walks();
            let mut root = div()
                .id(SharedString::from(format!(
                    "{}-{}",
                    if self.host.surface == DisplaySurface::Members {
                        "g2-members"
                    } else {
                        "g2-display"
                    },
                    self.host.level
                )))
                .track_focus(&focus)
                .when(walks, |el| {
                    let blank = focus.clone();
                    let selector = format!("kb-tree-{}", self.host.level);
                    el.debug_selector(move || selector)
                        .key_context(dr_shell::keymap::LEFT_TREE)
                        .on_action(cx.listener(|this, _: &left::Up, w, cx| this.key_up(w, cx)))
                        .on_action(cx.listener(|this, _: &left::Down, w, cx| this.key_down(w, cx)))
                        .on_action(cx.listener(|this, _: &left::Left, w, cx| this.key_left(w, cx)))
                        .on_action(
                            cx.listener(|this, _: &left::Right, w, cx| this.key_right(w, cx)),
                        )
                        .on_action(
                            cx.listener(|this, _: &left::Enter, w, cx| this.key_enter(w, cx)),
                        )
                        .on_action(
                            cx.listener(|this, _: &left::Space, w, cx| this.key_space(w, cx)),
                        )
                        .on_action(cx.listener(|this, _: &left::Back, w, cx| this.key_back(w, cx)))
                        // A card the keyboard opened: its Enter and its Esc or
                        // Space come here.
                        .on_action(cx.listener(|this, _: &hover_card::Confirm, w, cx| {
                            this.card_confirm(w, cx)
                        }))
                        .on_action(
                            cx.listener(|this, _: &hover_card::Close, w, cx| {
                                this.card_close(w, cx)
                            }),
                        )
                        // A press on the tree's blank space brings the keyboard
                        // in, landing as ⌘⇧L does; a press on a row puts it
                        // on that row (its click).
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                let on_row = std::mem::take(&mut this.pressing_row);
                                if on_row || !this.keys_live(cx) {
                                    return;
                                }
                                if !blank.contains_focused(window, cx) {
                                    this.land_quiet(window, cx);
                                    window.prevent_default();
                                }
                            }),
                        )
                })
                .flex()
                .flex_col()
                .min_h_0()
                .w_full()
                .when(self.host.surface.is_sidebar(), |el| el.h_full())
                .when(!self.host.surface.is_sidebar(), |el| el.h(px(440.0)));
            if self.host.surface == DisplaySurface::Sidebar && self.host.level != ROOT_LEVEL {
                // In a view, the list's order is the view's scale: its name
                // above the list (`kernel-v5.md` §16 「层级的列表」).
                if let Some(view) = self
                    .host
                    .page
                    .book
                    .v3()
                    .and_then(|v| v.ordering_view(&self.host.level))
                {
                    root = root.child(dr_shell::v3::page::view_tag(view.name.clone(), window, cx));
                }
                // The selected root is itself an entry: open its level page
                // and use exactly the same common card as its descendants.
                // In List mode the root entry is embedded at row 0 inside the
                // tree list so its children indent with vertical guides like
                // 「全部」 (2026-12-09).
                if !self.list_embeds_root() {
                    root = root.child(div().w_full().pr(px(index::FRAME_RIGHT)).child(self.entry(
                        &self.host.level,
                        0,
                        false,
                        window,
                        cx,
                    )));
                }
            }
            if self.filters() {
                let weak = cx.entity().downgrade();
                let sort_sel = format!("g2-sort-scroll-{}", self.host.level);
                // Beside the sort, the filter the listed entries offer.
                let filter = self.filter_kind.map(|kind| {
                    let (done, not) = match kind {
                        ListFilter::Writing => (
                            keys::storyline_editor::filters::WRITTEN,
                            keys::storyline_editor::filters::UNWRITTEN,
                        ),
                        ListFilter::Filling => (
                            keys::category_editor::filters::USED,
                            keys::category_editor::filters::UNUSED,
                        ),
                    };
                    let weak = cx.entity().downgrade();
                    let level = self.host.level.clone();
                    div()
                        .debug_selector(move || format!("g2-filter-{level}"))
                        .flex_shrink_0()
                        .child(
                            Segmented::new(
                                SharedString::from(format!("g2-filter-{}", self.host.level)),
                                [
                                    t(cx, keys::storyline_editor::filters::ALL),
                                    t(cx, done),
                                    t(cx, not),
                                ],
                                match self.filter {
                                    None => 0,
                                    Some(true) => 1,
                                    Some(false) => 2,
                                },
                            )
                            .on_change(move |index, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_filter(
                                        [None, Some(true), Some(false)][index.min(2)],
                                        cx,
                                    );
                                });
                            }),
                        )
                });
                let sorts = scroll_x_inside(SharedString::from(sort_sel.clone()), cx)
                    .debug_selector(move || sort_sel.clone())
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .gap(px(dr_ui::tokens::space::S2))
                    .child(
                        Segmented::new(
                            SharedString::from(format!("g2-sort-{}", self.host.level)),
                            [
                                t(cx, keys::v3_levels::SORT_MANUAL),
                                t(cx, keys::v3_levels::SORT_UPDATED),
                                t(cx, keys::v3_levels::SORT_CREATED),
                                t(cx, keys::v3_levels::SORT_NAME),
                            ],
                            self.sort.index(),
                        )
                        .on_change(move |index, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_sort(SortOrder::from_index(index), cx);
                            });
                        }),
                    )
                    .children(filter);
                // Its own under a finger: it does not push the paper.
                root = root.child(if dr_ui::touch::is_phone(cx) {
                    div()
                        .relative()
                        .flex_none()
                        .px(px(8.0))
                        .child(dr_ui::touch::pans_sideways())
                        .child(sorts)
                        .child(dr_ui::touch::fixed())
                        .into_any_element()
                } else {
                    sorts.into_any_element()
                });
            }
            let body = if self.display == Display::Board {
                self.board(window, cx)
            } else {
                let rows = self.rows.clone();
                let weak = cx.entity().downgrade();
                let rows = list(self.list.clone(), move |i, window, cx| {
                    weak.upgrade()
                        .map(|entity| {
                            entity.update(cx, |this, cx| {
                                this.row(
                                    &rows[i],
                                    Some(i),
                                    &entity,
                                    &format!("row-{i}"),
                                    window,
                                    cx,
                                )
                            })
                        })
                        .unwrap_or_else(|| div().into_any_element())
                })
                .size_full();
                if self.dressed_tree() {
                    // The pointer gone from the tree: only the guides under
                    // the Tab's first level stay.
                    let me = cx.weak_entity();
                    // Named as the filled board is: a tile is a button, as
                    // the same entry elsewhere in the window may be, and
                    // assistive tools (and the window scenarios) tell the
                    // column's from the page's by it.
                    div()
                        .id("v3-index")
                        .role(gpui::Role::Group)
                        .aria_label(t(cx, keys::v3_shell::ENTRIES))
                        .size_full()
                        .on_hover(move |hovered, _, cx| {
                            if !*hovered {
                                let _ = me.update(cx, |this, cx| this.set_hover(None, cx));
                            }
                        })
                        .child(rows)
                        .into_any_element()
                } else {
                    rows.into_any_element()
                }
            };
            let embedded = !self.host.surface.is_sidebar();
            root.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .h_full()
                    .min_h_0()
                    .overflow_hidden()
                    .when(embedded, |el| {
                        let sel = format!("g2-embedded-scroll-{}", self.host.level);
                        el.debug_selector(move || sel.clone())
                    })
                    // In a page the wheel over it is the page's too; a board
                    // sees to that itself.
                    .when(embedded && self.display != Display::Board, |el| {
                        el.shares_wheel(&self.list)
                    })
                    .when(self.display.tiled() || self.dressed_tree(), |el| {
                        let weak = cx.weak_entity();
                        let previous = self.tile_space;
                        let body = Theme::of(window, cx).scale.body;
                        let column_right = self.column_right.clone();
                        el.child(
                            canvas(
                                move |bounds, _, cx| {
                                    column_right.set(Some(bounds.right()));
                                    let space = (f32::from(bounds.size.width), body);
                                    if space.0 > 0.0 && previous != Some(space) {
                                        cx.defer(move |cx| {
                                            let _ = weak.update(cx, |this, cx| {
                                                if this.tile_space != Some(space) {
                                                    // The tiles in lines again for
                                                    // the width (and the text size:
                                                    // which names a tile cannot
                                                    // hold), without sorting the
                                                    // book again; the same lines
                                                    // only remeasure.
                                                    this.tile_space = Some(space);
                                                    this.lay_out(None);
                                                    cx.notify();
                                                }
                                            });
                                        });
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0()
                            .size_full(),
                        )
                    })
                    .child(body)
                    .when(!embedded, |el| {
                        el.child(dr_ui::touch::scrolls_under_carry())
                    }),
            )
            .into_any_element()
        }
    }
}

/// A grid tile's least width for `name` at the interface's body size: its
/// 8px insets, the 10px mark and its 6px gap, and the name in `body_px`
/// characters (a CJK character is a full em, Latin about 0.62). It counted
/// 12.5px a character, short of the 16px of the standard size, so a
/// four-character name (「周记面馆」) was cut to 「周记…」 with room beside it.
pub fn tile_basis(name: &str, body_px: f32) -> f32 {
    units_basis(name_units(name), body_px)
}

/// A name's width in ems: a CJK character a full em, Latin about 0.62, a
/// space 0.35.
fn name_units(name: &str) -> f32 {
    name.chars()
        .map(|c| {
            if c == ' ' {
                0.35
            } else if c.is_ascii() {
                0.62
            } else {
                1.0
            }
        })
        .sum()
}

/// A tile's least width for a name `units` ems wide.
fn units_basis(units: f32, body_px: f32) -> f32 {
    units_basis_in(units, body_px, TILE_CHROME)
}

/// The same, a tile spending `chrome` round its name (the left column's
/// density, `ColumnSpace::tile_chrome`).
fn units_basis_in(units: f32, body_px: f32, chrome: f32) -> f32 {
    (chrome + units * body_px).clamp(80.0, TILE_WIDEST)
}

/// [`tile_basis`] for a tile spending `chrome` round its name.
pub fn tile_basis_in(name: &str, body_px: f32, chrome: f32) -> f32 {
    units_basis_in(name_units(name), body_px, chrome)
}

/// [`too_long`] for a tile spending `chrome` round its name.
pub fn too_long_in(name: &str, body_px: f32, mark: bool, chrome: f32) -> bool {
    chrome + name_units(name) * body_px + if mark { MARK_ROOM } else { 0.0 } > TILE_WIDEST
}

/// Whether a tile's widest cannot hold `name` at the interface's body size.
/// In the compact index such a name takes a whole line and wraps there,
/// uncut (2026-12-04, the author, in place of 0.1's cut at the widest);
/// elsewhere it is cut. `mark`: the tile carries an 「A」 or 「M」 after
/// the name (`MARK_ROOM`).
pub fn too_long(name: &str, body_px: f32, mark: bool) -> bool {
    too_long_in(name, body_px, mark, TILE_CHROME)
}

/// How many lines a compact tile's name takes at most.
const TILE_LINES: usize = 8;

/// The room a compact index's tile gives the 「A」 or 「M」 after its name:
/// the 6px gap, the mark's 4px insets and its letter at 10px.
const MARK_ROOM: f32 = 6.0 + 4.0 * 2.0 + 8.0;

/// A tile's widest: a longer name is cut, or in the compact index has a
/// line of its own ([`too_long`]).
const TILE_WIDEST: f32 = 172.0;

/// The gap between a compact index's tiles.
const TILE_GAP: f32 = 4.0;

/// As many equal columns as fit; spare space stays after the last column.
fn tile_columns(width: f32, units: f32, body_px: f32) -> (usize, f32) {
    let width = width.max(0.0);
    let least = units_basis(units, body_px);
    let count = ((width + TILE_GAP) / (least + TILE_GAP)).floor().max(1.0);
    let cell = ((width - (count - 1.0) * TILE_GAP) / count)
        .floor()
        .min(TILE_WIDEST);
    (count as usize, cell)
}

/// A tile in its column: `width` wide when the line's columns are known.
fn in_column(width: Option<f32>, tile: gpui::AnyElement) -> gpui::AnyElement {
    use gpui::{IntoElement as _, ParentElement as _, Styled as _};
    match width {
        Some(w) => gpui::div()
            .flex_none()
            .w(gpui::px(w))
            .overflow_hidden()
            .child(tile)
            .into_any_element(),
        None => tile,
    }
}

/// A tile's width besides its name: the 8px insets either side, the 10px
/// mark and its 6px gap, and 4px for a glyph's side bearings.
const TILE_CHROME: f32 = 8.0 * 2.0 + 10.0 + 6.0 + 4.0;
