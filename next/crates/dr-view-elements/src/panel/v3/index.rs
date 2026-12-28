//! The left column's two trees laid out: the compact index (「紧凑」) and
//! the list (r1205 L2; the author, 2026-12-05, on the r1205 prototype, 已定
//! 1 and 4; 2026-12-06 作者定, on the r1206 prototype).
//!
//! - **Frames** (the compact index). A level that something is shown in as
//!   a name tile is 0.1's sand frame: its row is the legend set into the
//!   frame's top edge, everything under it (its tiles, what is attached to
//!   it, the levels below it) inside, without the tree's indent; a level
//!   below that also holds such entries is a frame inside the frame. A
//!   level with only levels living under it and nothing attached to it
//!   stays a row of the tree. The Tab's own entries are not framed: the Tab
//!   is their group. There is one kind of frame (2026-12-06 作者定：「层级砂
//!   笔框改为只有一种吧」): a level with only attached entries (a storyline)
//!   is framed as any other. A folded level's frame fades away and its
//!   name goes back into the column of the tree's rows, its fold, mark and
//!   name where theirs are (r1206 E, 「都修」); unfolding, it goes back into
//!   the frame's top edge as the frame comes.
//! - **Tiles** (the compact index). Inside, the names are tiles as wide as
//!   their names (0.1: `44 + units × 12.5`, here
//!   [`crate::panel::tile_basis`], at most 172), as many to a line as fit;
//!   each line's tiles widen to fill it, the last line's too. A name a
//!   tile's widest cannot hold has a line of its own and wraps there,
//!   uncut. What is attached to a level is a tile of its frame too, after
//!   what lives there, from a new line; an attached level is one tile, not
//!   opened there. What is attached to the Tab's own entry stands after
//!   everything, from a new line, unframed.
//! - **Guides** (both). VS Code's indent guides: down from each level, a
//!   thin line by the rows under it, the same whether a row lives there or
//!   is attached there (2026-12-06 作者定：「挂着的不加细点了，左边也不要细
//!   点线」: an attached entry carries a mark under its name instead,
//!   `dr_ui::sand::hung_mark`). The lines under the Tab's first level always
//!   show; a deeper one shows while the pointer is in the part of the tree
//!   it runs under. Frames are not entered: the guides of a frame's level
//!   go by on the frame's left.
//! - **Room.** Every distance here is the column's density's
//!   ([`ColumnSpace`], 界面紧凑度).
use std::collections::{BTreeSet, HashMap};

use dr_shell::book::v3::BookV3;
use dr_ui::tokens::ColumnSpace;

use super::{FramePart, Guide, Row, RowLook, stop_key};
use crate::panel::{MARK_ROOM, tile_basis_in, too_long_in};

/// Right clearance so `SandFrame` strokes clear the list mask.
pub(super) const FRAME_RIGHT: f32 = 6.0;
/// The legend starts this far into its frame, and leaves this much of the
/// top edge showing on its right.
pub(super) const LEGEND_AT: f32 = 5.0;
pub(super) const LEGEND_CLEAR: f32 = 14.0;

/// The least a row leaves for its name, its fold and its mark, however deep:
/// from there on the rows below one another stand in one column.
const NAME_LEAST: f32 = 156.0;

/// Whether `id` is framed in the compact index: a level something is shown
/// in as a name tile, an entry holding none living there or anything
/// attached there.
pub(super) fn framed(v: &BookV3, id: &str) -> bool {
    v.levels.get(id).is_some_and(|l| {
        !l.members.is_empty() || l.children.iter().any(|c| !v.levels.contains_key(c))
    })
}

/// A frame opened by a legend, while the rows inside it go by.
struct Open {
    level: String,
    /// Its legend's row.
    from: usize,
    depth: usize,
    left: f32,
    right: f32,
    /// The guides of the frame's level: they go by on its left.
    guides: Vec<Guide>,
}

impl Open {
    fn part(&self) -> FramePart {
        FramePart {
            level: self.level.clone(),
            from: self.from,
            left: self.left,
            right: self.right,
            top: false,
            bottom: None,
            phase: 0.0,
            open: true,
        }
    }
}

/// How a tree is laid out: the compact index frames its levels and puts
/// its tiles in lines; the list only stands its rows in the indent.
pub(super) struct Layout<'a> {
    /// The Tab's own entry (none for 「全部」).
    pub header: Option<&'a str>,
    /// The list's width and the body text size, once drawn.
    pub space: Option<(f32, f32)>,
    pub folded: &'a BTreeSet<String>,
    /// The entries whose tiles carry an 「A」 or 「M」 after their names.
    pub marked: &'a BTreeSet<String>,
    /// The compact index (frames and tiles), or the list.
    pub framing: bool,
    pub room: ColumnSpace,
}

/// The rows of a tree, the compact index's tiles put in lines for the
/// width the list has, and how each row is drawn round what it shows.
pub(super) fn lay_out(v: &BookV3, raw: Vec<Row>, at: &Layout) -> (Vec<Row>, Vec<RowLook>) {
    let room = at.room;
    let (step, inset) = (room.step, room.frame_inset);
    // A row's height (`TypeScale::row_height`, the body size and 18, less
    // what the density takes), and a line of tiles' (each tile its name's
    // line and its padding, the line's own room above and below).
    let body = at.space.map_or(14.0, |(_, body)| body);
    let row_h = body + 18.0 - room.row_less;
    let line_h = body + 6.0 + 2.0 * room.tile_pad_y + 2.0 * room.line_pad_y;
    let deepest = at.space.map_or(20, |(width, _)| {
        ((width - NAME_LEAST) / step).max(1.0) as usize
    });
    let indent = |depth: usize| step * depth.min(deepest) as f32;
    let mut rows = Vec::with_capacity(raw.len());
    let mut looks = Vec::with_capacity(raw.len());
    // The row last met at each depth (its stop's key): the way down to the
    // row at hand.
    let mut above: Vec<String> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let parent_of = |above: &[String], depth: usize| -> Option<String> {
        if depth == 0 {
            at.header.map(str::to_owned)
        } else {
            above.get(depth - 1).cloned()
        }
    };
    // The guides of a row `depth` deep outside frames: one under each
    // level above it.
    let path_guides = |above: &[String], depth: usize| -> Vec<Guide> {
        (1..=depth.min(deepest))
            .map(|k| Guide {
                x: step * k as f32 - room.guide_back,
                under: above.get(k - 1).cloned().unwrap_or_default(),
                always: k == 1,
            })
            .collect()
    };
    for row in raw {
        match row {
            Row::Entry { ref id, depth } | Row::Member { ref id, depth, .. } => {
                let hung = matches!(row, Row::Member { .. });
                while open.last().is_some_and(|f| f.depth >= depth) {
                    open.pop();
                }
                let parent = parent_of(&above, depth);
                let key = stop_key(parent.as_deref(), id, hung);
                above.truncate(depth);
                above.push(key.clone());
                let is_level = v.levels.contains_key(id);
                let mut look = RowLook {
                    frames: open.iter().map(Open::part).collect(),
                    height: row_h,
                    hover: Some(key),
                    ..RowLook::default()
                };
                let (body_left, body_right, guides) = match open.last() {
                    Some(f) => (f.left + inset, f.right + inset, open[0].guides.clone()),
                    None => (indent(depth), FRAME_RIGHT, path_guides(&above, depth)),
                };
                let inside = !open.is_empty();
                if at.framing && !hung && framed(v, id) {
                    let (left, right) = if inside {
                        (body_left, body_right)
                    } else if depth == 0 {
                        (0.0, FRAME_RIGHT)
                    } else {
                        (indent(depth) + room.frame_gap, FRAME_RIGHT)
                    };
                    let is_open = !at.folded.contains(id);
                    look.frames.push(FramePart {
                        level: id.clone(),
                        from: rows.len(),
                        left,
                        right,
                        top: true,
                        bottom: (!is_open).then_some(0.0),
                        phase: 0.0,
                        open: is_open,
                    });
                    look.legend = true;
                    look.left = left + LEGEND_AT;
                    look.right = right + LEGEND_CLEAR;
                    // Folded, it stands as a level's row would here.
                    look.row_at = Some((body_left, body_right));
                    look.guides = guides.clone();
                    if is_open {
                        open.push(Open {
                            level: id.clone(),
                            from: rows.len(),
                            depth,
                            left,
                            right,
                            guides,
                        });
                    }
                } else {
                    look.left = if inside {
                        body_left + if is_level { 0.0 } else { step }
                    } else {
                        body_left
                    };
                    look.right = body_right;
                    look.guides = guides;
                }
                rows.push(row);
                looks.push(look);
            }
            Row::Tiles { ids, depth, host } => {
                while open.last().is_some_and(|f| f.depth >= depth) {
                    open.pop();
                }
                let parent = parent_of(&above, depth);
                above.truncate(depth);
                let (left, right, guides) = match open.last() {
                    Some(f) => (f.left + inset, f.right + inset, open[0].guides.clone()),
                    None => (indent(depth), FRAME_RIGHT, path_guides(&above, depth)),
                };
                let frames: Vec<FramePart> = open.iter().map(Open::part).collect();
                let width = at.space.map(|(width, body)| (width - left - right, body));
                for line in lines(v, ids, width, at.marked, &room) {
                    rows.push(Row::Tiles {
                        ids: line,
                        depth,
                        host: host.clone(),
                    });
                    looks.push(RowLook {
                        left,
                        right,
                        guides: guides.clone(),
                        frames: frames.clone(),
                        legend: false,
                        row_at: None,
                        height: line_h,
                        below: 0.0,
                        hover: parent.clone(),
                    });
                }
            }
            other => {
                open.clear();
                above.clear();
                rows.push(other);
                looks.push(RowLook::default());
            }
        }
    }
    close(&mut looks, row_h, &room);
    (rows, looks)
}

/// The names in lines (0.1's flow): each tile as wide as its name wants
/// (and the 「A」 or 「M」 after it, for one in `marked`), as many as fit
/// beside each other in `width` (its width and the body text size); a name
/// too long for a tile's widest on a line of its own. Before the list was
/// measured, one to a line.
pub(super) fn lines(
    v: &BookV3,
    ids: Vec<String>,
    width: Option<(f32, f32)>,
    marked: &BTreeSet<String>,
    room: &ColumnSpace,
) -> Vec<Vec<String>> {
    let Some((width, body)) = width else {
        return ids.into_iter().map(|id| vec![id]).collect();
    };
    let chrome = room.tile_chrome();
    let title = |id: &str| v.entry(id).map(|e| e.title.as_str()).unwrap_or_default();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut line: Vec<String> = Vec::new();
    let mut used = 0.0;
    for id in ids {
        let mark = marked.contains(&id);
        if too_long_in(title(&id), body, mark, chrome) {
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            out.push(vec![id]);
            used = 0.0;
            continue;
        }
        let basis = tile_basis_in(title(&id), body, chrome) + if mark { MARK_ROOM } else { 0.0 };
        if !line.is_empty() && used + room.tile_gap + basis > width {
            out.push(std::mem::take(&mut line));
            used = 0.0;
        }
        used += if line.is_empty() {
            basis
        } else {
            room.tile_gap + basis
        };
        line.push(id);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Where each frame ends, the room under the rows it ends at, and where
/// each row stands in each frame it crosses (`row` is a legend's height).
fn close(looks: &mut [RowLook], row: f32, room: &ColumnSpace) {
    // The legend's frame begins halfway down its row, the 12px band
    // centred on its middle.
    let top = row / 2.0 - dr_ui::sand::frame_box::BORDER / 2.0;
    let (bottom, after) = (room.frame_bottom, room.frame_after);
    let mut at: HashMap<String, f32> = HashMap::new();
    for i in 0..looks.len() {
        let next: Vec<String> = looks
            .get(i + 1)
            .map(|l| {
                l.frames
                    .iter()
                    .filter(|f| f.open)
                    .map(|f| f.level.clone())
                    .collect()
            })
            .unwrap_or_default();
        let look = &mut looks[i];
        // The open frames ending here, outermost first: it closes lowest.
        let mut ending = 0;
        for frame in look.frames.iter_mut().filter(|f| f.open) {
            if !next.contains(&frame.level) {
                frame.bottom = Some(after + (bottom + after) * ending as f32);
                ending += 1;
            }
        }
        look.below = (bottom + after) * ending as f32;
        let height = look.height + look.below;
        for frame in look.frames.iter_mut() {
            frame.phase = if frame.top {
                -top
            } else {
                at.get(&frame.level).copied().unwrap_or(0.0)
            };
            at.insert(frame.level.clone(), frame.phase + height);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use dr_shell::book::Book;
    use dr_ui::tokens::ColumnSpace;

    use super::{Layout, Row, lay_out};

    #[test]
    fn unframed_rows_reserve_sand_frame_right_clearance() {
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let made = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let book_id = made.books[0].book_id().to_string();
        made.write_to(&store).unwrap();
        store.close().unwrap();
        let ws = dr_workspace::Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
        let book = Book::load(&ws, &book_id).unwrap();
        let v = book.v3().unwrap();

        let manuscript = v
            .entries
            .iter()
            .find(|e| e.title.starts_with("书稿"))
            .unwrap()
            .id
            .clone();
        let act1 = v
            .entries
            .iter()
            .find(|e| e.title.starts_with("第一幕"))
            .unwrap()
            .id
            .clone();
        let ch1 = v
            .entries
            .iter()
            .find(|e| e.title.starts_with("第1章"))
            .unwrap()
            .id
            .clone();

        let empty = BTreeSet::new();
        let raw_list = vec![
            Row::Entry {
                id: manuscript.clone(),
                depth: 0,
            },
            Row::Entry {
                id: act1.clone(),
                depth: 1,
            },
            Row::Entry {
                id: ch1.clone(),
                depth: 2,
            },
        ];
        let (_, list_looks) = lay_out(
            v,
            raw_list,
            &Layout {
                header: None,
                space: Some((240.0, 14.0)),
                folded: &empty,
                marked: &empty,
                framing: false,
                room: ColumnSpace::STANDARD,
            },
        );
        assert_eq!(list_looks.len(), 3);
        for (idx, look) in list_looks.iter().enumerate() {
            assert!(
                look.frames.is_empty(),
                "list row {idx} should be unframed: {look:?}"
            );
            assert!(
                look.right >= 6.0,
                "unframed list row {idx} must reserve >= 6px right clearance, got {}",
                look.right
            );
        }

        // ENT-042: a row thirty levels deep is still in the column, with
        // room for its name.
        let deep = (0..30)
            .map(|depth| Row::Entry {
                id: manuscript.clone(),
                depth,
            })
            .collect();
        let (_, deep_looks) = lay_out(
            v,
            deep,
            &Layout {
                header: None,
                space: Some((240.0, 14.0)),
                folded: &empty,
                marked: &empty,
                framing: false,
                room: ColumnSpace::STANDARD,
            },
        );
        for look in &deep_looks {
            assert!(240.0 - look.left - look.right >= 100.0, "{look:?}");
            assert!(look.guides.iter().all(|guide| guide.x < look.left));
        }

        let mut folded = BTreeSet::new();
        folded.insert(act1.clone());
        let (_, compact_looks) = lay_out(
            v,
            vec![
                Row::Entry {
                    id: manuscript,
                    depth: 0,
                },
                Row::Entry { id: act1, depth: 1 },
                Row::Tiles {
                    ids: vec![ch1],
                    depth: 0,
                    host: None,
                },
            ],
            &Layout {
                header: None,
                space: Some((240.0, 14.0)),
                folded: &folded,
                marked: &empty,
                framing: true,
                room: ColumnSpace::STANDARD,
            },
        );
        assert!(compact_looks[0].right >= 6.0);
        let (_, folded_right) = compact_looks[1].row_at.expect("folded legend row_at");
        assert!(folded_right >= 6.0);
        assert!(compact_looks[2].right >= 6.0);
    }
}
