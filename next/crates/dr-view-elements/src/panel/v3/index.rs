//! The left column's compact index laid out (r1205 L2; the author,
//! 2026-12-05, on the r1205 prototype, 已定 1 and 4).
//!
//! - **Frames.** A level the entries holding none live in directly is
//!   0.1's sand frame: its row is the legend set into the frame's top edge,
//!   everything under it (its tiles, what is attached to it, the levels
//!   below it) inside, without the tree's indent; a level below that also
//!   holds such entries is a frame inside the frame. A level with only
//!   levels under it stays a row of the tree, and so do attached levels.
//!   The Tab's own entries are not framed: the Tab is their group.
//! - **Tiles.** Inside, the names are tiles as wide as their names (0.1:
//!   `44 + units × 12.5`, here [`crate::panel::tile_basis`], at most 172),
//!   as many to a line as fit; each line's tiles widen to fill it, the last
//!   line's too. A name a tile's widest cannot hold has a line of its own
//!   and wraps there, uncut.
//! - **Guides.** VS Code's indent guides: down from each level, a thin
//!   line by the rows under it, a dotted one where a row is attached there
//!   rather than living there. The lines under the Tab's first level always
//!   show; a deeper one shows while the pointer is in the part of the tree
//!   it runs under. Frames are not entered: the guides of a frame's level go
//!   by on the frame's left; inside, only an attached row keeps its dots.
use std::collections::{BTreeSet, HashMap};

use dr_shell::book::v3::BookV3;

use super::{FramePart, Guide, Row, RowLook, stop_key};
use crate::panel::{MARK_ROOM, TILE_GAP, tile_basis, too_long};

/// One level of the tree's indent.
pub(super) const STEP: f32 = 14.0;
/// A guide's middle, left of the rows a level deeper than the one it runs
/// under: below that level's fold arrow.
const GUIDE_BACK: f32 = 8.0;
/// A frame outside other frames starts this far right of its level's
/// indent, and stops this far left of the column's edge.
const FRAME_GAP: f32 = 8.0;
const FRAME_RIGHT: f32 = 6.0;
/// What is inside a frame stands this far in from its outer edges.
const INSET: f32 = 8.0;
/// A frame's bottom is this far under what is in it, and the next row
/// this far under the frame.
const FRAME_BOTTOM: f32 = 8.0;
const FRAME_AFTER: f32 = 10.0;
/// The legend starts this far into its frame, and leaves this much of the
/// top edge showing on its right.
pub(super) const LEGEND_AT: f32 = 5.0;
pub(super) const LEGEND_CLEAR: f32 = 14.0;
/// An attached row's dotted guide inside a frame, right of the frame's
/// inside edge.
const DOT_IN: f32 = 6.0;
/// An attached row right under the Tab: its dots' middle, and where it
/// starts (as before r1205).
const TOP_DOT: f32 = 3.0;
const TOP_DOT_ROOM: f32 = 10.0;

/// Whether `id` is framed: a level the entries holding none live in.
pub(super) fn framed(v: &BookV3, id: &str) -> bool {
    v.levels
        .get(id)
        .is_some_and(|l| l.children.iter().any(|c| !v.levels.contains_key(c)))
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

/// The rows of the compact index, its tiles put in lines for the width
/// the list has (`space`: its width and the body text size, once drawn),
/// and how each is drawn round what it shows. `header` is the Tab's own
/// entry (none for 「全部」); `marked`, the entries whose tiles carry an
/// 「A」 or 「M」 after their names.
pub(super) fn lay_out(
    v: &BookV3,
    header: Option<&str>,
    raw: Vec<Row>,
    space: Option<(f32, f32)>,
    folded: &BTreeSet<String>,
    marked: &BTreeSet<String>,
) -> (Vec<Row>, Vec<RowLook>) {
    // A row's height (`TypeScale::row_height`, the body size and 18), and
    // a line of tiles' (their 4px above and below, each 28 at least, its
    // name's line and 8).
    let row_h = space.map_or(32.0, |(_, body)| body + 18.0);
    let line_h = row_h + 4.0;
    let mut rows = Vec::with_capacity(raw.len());
    let mut looks = Vec::with_capacity(raw.len());
    // The row last met at each depth (its stop's key), and whether it is
    // attached there: the way down to the row at hand.
    let mut above: Vec<(String, bool)> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let parent_of = |above: &[(String, bool)], depth: usize| -> Option<String> {
        if depth == 0 {
            header.map(str::to_owned)
        } else {
            above.get(depth - 1).map(|(key, _)| key.clone())
        }
    };
    // The guides of a row `depth` deep outside frames: one under each
    // level above it, dotted where the way down is attached.
    let path_guides = |above: &[(String, bool)], depth: usize, last_hung: bool| -> Vec<Guide> {
        (1..=depth)
            .map(|k| Guide {
                x: STEP * k as f32 - GUIDE_BACK,
                hung: if k == depth {
                    last_hung
                } else {
                    above.get(k).is_some_and(|(_, hung)| *hung)
                },
                under: above
                    .get(k - 1)
                    .map(|(key, _)| key.clone())
                    .unwrap_or_default(),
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
                above.push((key.clone(), hung));
                let is_level = v.levels.contains_key(id);
                let mut look = RowLook {
                    frames: open.iter().map(Open::part).collect(),
                    height: row_h,
                    hover: Some(key),
                    ..RowLook::default()
                };
                let (body_left, body_right, mut guides) = match open.last() {
                    Some(f) => (f.left + INSET, f.right + INSET, open[0].guides.clone()),
                    None if hung && depth == 0 => (
                        0.0,
                        0.0,
                        vec![Guide {
                            x: TOP_DOT,
                            hung: true,
                            under: parent.clone().unwrap_or_default(),
                            always: true,
                        }],
                    ),
                    None => (STEP * depth as f32, 0.0, path_guides(&above, depth, hung)),
                };
                let inside = !open.is_empty();
                if inside && hung && !is_level {
                    guides.push(Guide {
                        x: body_left + DOT_IN,
                        hung: true,
                        under: parent.clone().unwrap_or_default(),
                        always: depth == 1,
                    });
                }
                if !hung && framed(v, id) {
                    let (left, right) = if inside {
                        (body_left, body_right)
                    } else if depth == 0 {
                        (0.0, FRAME_RIGHT)
                    } else {
                        (STEP * depth as f32 + FRAME_GAP, FRAME_RIGHT)
                    };
                    let is_open = !folded.contains(id);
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
                        body_left + if is_level { 0.0 } else { STEP }
                    } else if hung && depth == 0 {
                        TOP_DOT_ROOM
                    } else {
                        body_left
                    };
                    look.right = body_right;
                    look.guides = guides;
                }
                rows.push(row);
                looks.push(look);
            }
            Row::Tiles { ids, depth } => {
                while open.last().is_some_and(|f| f.depth >= depth) {
                    open.pop();
                }
                let parent = parent_of(&above, depth);
                above.truncate(depth);
                let (left, right, guides) = match open.last() {
                    Some(f) => (f.left + INSET, f.right + INSET, open[0].guides.clone()),
                    None => (STEP * depth as f32, 0.0, path_guides(&above, depth, false)),
                };
                let frames: Vec<FramePart> = open.iter().map(Open::part).collect();
                let room = space.map(|(width, body)| (width - left - right, body));
                for line in lines(v, ids, room, marked) {
                    rows.push(Row::Tiles { ids: line, depth });
                    looks.push(RowLook {
                        left,
                        right,
                        guides: guides.clone(),
                        frames: frames.clone(),
                        legend: false,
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
    close(&mut looks, row_h);
    (rows, looks)
}

/// The names in lines (0.1's flow): each tile as wide as its name wants
/// (and the 「A」 or 「M」 after it, for one in `marked`), as many as fit
/// beside each other in `room` (its width and the body text size); a name
/// too long for a tile's widest on a line of its own. Before the list was
/// measured, one to a line.
pub(super) fn lines(
    v: &BookV3,
    ids: Vec<String>,
    room: Option<(f32, f32)>,
    marked: &BTreeSet<String>,
) -> Vec<Vec<String>> {
    let Some((width, body)) = room else {
        return ids.into_iter().map(|id| vec![id]).collect();
    };
    let title = |id: &str| v.entry(id).map(|e| e.title.as_str()).unwrap_or_default();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut line: Vec<String> = Vec::new();
    let mut used = 0.0;
    for id in ids {
        let mark = marked.contains(&id);
        if too_long(title(&id), body, mark) {
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            out.push(vec![id]);
            used = 0.0;
            continue;
        }
        let basis = tile_basis(title(&id), body) + if mark { MARK_ROOM } else { 0.0 };
        if !line.is_empty() && used + TILE_GAP + basis > width {
            out.push(std::mem::take(&mut line));
            used = 0.0;
        }
        used += if line.is_empty() {
            basis
        } else {
            TILE_GAP + basis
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
fn close(looks: &mut [RowLook], row: f32) {
    // The legend's frame begins halfway down its row, the 12px band
    // centred on its middle.
    let top = row / 2.0 - dr_ui::sand::frame_box::BORDER / 2.0;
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
                frame.bottom = Some(FRAME_AFTER + (FRAME_BOTTOM + FRAME_AFTER) * ending as f32);
                ending += 1;
            }
        }
        look.below = (FRAME_BOTTOM + FRAME_AFTER) * ending as f32;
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
