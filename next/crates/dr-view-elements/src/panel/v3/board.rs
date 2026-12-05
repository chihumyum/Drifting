//! The board a level's entries fill (r1205 B; the author, 2026-12-05,
//! 「都按推荐」 to the left-column prototype's questions 6, 7 and 8, each
//! 甲).
//!
//! - **One section a level, top to bottom** (6 甲). A section's head is the
//!   level's mark, its name and its 「下面」 (as the template structure's
//!   level table writes it); its cards fill the width in a masonry, as many
//!   columns as the width holds, as the material library does when it fills.
//!   A level further down is a section nested in its parent's (indented, as
//!   the tree is). One Tab with three volumes fills as 「全部」 does; an
//!   entry page's board block is laid out the same way.
//! - **Dragging a card changes the tree's one order** (7 甲), by the left
//!   tree's own commands (`entry.move`, `membership.add`, …, undone as
//!   they are): in its own section it changes the order (the left column
//!   follows); into another section it moves house into that level; with ⌥
//!   held it is hung there, living where it lived; on the middle of a level's
//!   card it goes into that level. The places cards were once dragged to
//!   (`layout:<book>` under `root`, `book` or a level, `board`) are read and
//!   written no more: format 5 was never released, so nothing carries them
//!   over. The board takes no arrow keys this round.
//! - **One size of card** (8 甲): at least [`CARD_LEAST`] wide, as many
//!   columns as fit. A card is a slip of paper as an entry page's slips
//!   are (the paper token, a hairline round it, no shadow); for now its
//!   title line alone, the preview under it waiting for the author's
//!   general rule ([`LevelDisplay::card_preview`]).
use super::*;
use crate::data::v3::Drop;
use dr_ui::components::paper;

/// A card's least width (8 甲): a section holds as many columns as fit.
pub const CARD_LEAST: f32 = 216.0;
/// Between two cards, across and down.
pub const CARD_GAP: f32 = 12.0;
/// How much further in a section is drawn for each level it is under (6 甲,
/// 「套着」).
pub const SECTION_INDENT: f32 = 22.0;
/// The room round the board: above it, at its sides, under it.
const PAD_TOP: f32 = 14.0;
const PAD_X: f32 = 24.0;
const PAD_BOTTOM: f32 = 80.0;
/// Above a section right under the Tab, and above one further in.
const SECTION_GAP: f32 = 22.0;
const NESTED_GAP: f32 = 12.0;
const HEAD_HEIGHT: f32 = 30.0;
/// A card's title line: its padding above it, at its sides and under it.
const TITLE_PAD: (f32, f32, f32) = (9.0, 12.0, 8.0);
/// The insertion line a drag shows between two cards.
const DROP_LINE: f32 = 2.0;
/// The width a board is laid out at until it was measured.
const UNMEASURED: f32 = 720.0;

/// One card of a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardCard {
    pub id: String,
    /// The level it hangs on, shown there from outside the Tab (or on the
    /// entry page's 「挂在这里的条目」); `None` for one living where it is
    /// shown.
    pub hung: Option<String>,
}

impl BoardCard {
    fn living(id: String) -> Self {
        Self { id, hung: None }
    }
    fn hung(id: String, host: &str) -> Self {
        Self {
            id,
            hung: Some(host.to_owned()),
        }
    }
}

/// One section of a board: a level and the cards under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardSection {
    /// The level whose cards these are: the Tab's own entry for the first
    /// section ([`ROOT_LEVEL`] for 「全部」 and the book Tab), else a level
    /// below it.
    pub level: String,
    /// How far in it is drawn, in [`SECTION_INDENT`]s: none for the Tab's
    /// own section and the levels right under the Tab, one more for each
    /// level further down.
    pub depth: usize,
    /// Whether it has a head: every section but the Tab's (or the entry
    /// page block's) own, which its Tab row or block name already names.
    pub headed: bool,
    /// What lives under the level in the tree's order (a level holding
    /// nothing here is a card among them), then what hangs on it from
    /// outside the Tab.
    pub cards: Vec<BoardCard>,
}

/// A board's sections, top to bottom, each card once (6 甲).
///
/// A Tab (`Sidebar`): the Tab's own section first (what lives right under
/// it, then what hangs on it from outside the Tab), then a section for each
/// level under it that holds anything, in the tree's order, each followed by
/// the sections of its own levels. A level under it that would be its head
/// alone (nothing lives under it, nothing from outside hangs on it) is a
/// card in its parent's section, where the tree has it (2026-12-04, the
/// author: a Tab of empty chapter levels was a row of one-card columns).
/// Everything living in the Tab shows where it lives, even when it hangs on
/// a level shown before. An entry page's 「下面的条目」 (`Page`) is laid out
/// as its Tab would be, without what hangs on the entry itself, which its
/// 「挂在这里的条目」 (`Members`) shows as one section; the book Tab is one
/// section of the book's sequence.
pub fn board_sections(book: &Book, level: &str, surface: DisplaySurface) -> Vec<BoardSection> {
    let Some(v) = book.v3() else {
        return Vec::new();
    };
    let one = |cards: Vec<BoardCard>| {
        (!cards.is_empty())
            .then(|| BoardSection {
                level: level.to_owned(),
                depth: 0,
                headed: false,
                cards,
            })
            .into_iter()
            .collect()
    };
    match surface {
        DisplaySurface::BookTab => {
            return one(v
                .book_entries()
                .into_iter()
                .map(BoardCard::living)
                .collect());
        }
        DisplaySurface::Members => {
            let Some((_, members)) = below(v, level) else {
                return Vec::new();
            };
            return one(members
                .into_iter()
                .map(|id| BoardCard::hung(id, level))
                .collect());
        }
        DisplaySurface::Page | DisplaySurface::Sidebar => {}
    }
    let Some((children, _)) = below(v, level) else {
        return Vec::new();
    };
    let mut living = BTreeSet::new();
    let mut todo = children;
    while let Some(id) = todo.pop() {
        if living.insert(id.clone())
            && let Some(l) = v.levels.get(&id)
        {
            todo.extend(l.children.iter().cloned());
        }
    }
    let mut placed = BTreeSet::from([level.to_owned()]);
    let mut out = Vec::new();
    let walk = Walk { v, living: &living };
    walk.section(
        level,
        0,
        false,
        surface == DisplaySurface::Sidebar,
        &mut placed,
        &mut out,
    );
    // The Tab's own section only when something is in it.
    out.retain(|s| s.headed || !s.cards.is_empty());
    out
}

struct Walk<'a> {
    v: &'a dr_shell::book::v3::BookV3,
    living: &'a BTreeSet<String>,
}

impl Walk<'_> {
    /// `at`'s section and those of the levels below it, appended to `out`
    /// in the tree's order. `placed` is every card shown so far: everything
    /// living at `at` is taken here, before anything below.
    fn section(
        &self,
        at: &str,
        depth: usize,
        headed: bool,
        with_hung: bool,
        placed: &mut BTreeSet<String>,
        out: &mut Vec<BoardSection>,
    ) {
        let Some((children, members)) = below(self.v, at) else {
            return;
        };
        let children: Vec<String> = children
            .into_iter()
            .filter(|id| placed.insert(id.clone()))
            .collect();
        let hung: Vec<String> = if with_hung {
            members
                .into_iter()
                .filter(|id| !self.living.contains(id) && placed.insert(id.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let index = out.len();
        out.push(BoardSection {
            level: at.to_owned(),
            depth,
            headed,
            cards: Vec::new(),
        });
        // The levels right under the Tab's own section are not indented.
        let inner = if headed { depth + 1 } else { depth };
        let mut cards = Vec::new();
        for id in children {
            if !self.v.levels.contains_key(&id) {
                cards.push(BoardCard::living(id));
                continue;
            }
            let start = out.len();
            self.section(&id, inner, true, true, placed, out);
            if out.len() == start + 1 && out[start].cards.is_empty() {
                // Its head alone: a card where the tree has it.
                out.truncate(start);
                cards.push(BoardCard::living(id));
            }
        }
        cards.extend(hung.into_iter().map(|id| BoardCard::hung(id, at)));
        out[index].cards = cards;
    }
}

/// The entries a board shows, in the order its sections show them.
pub fn board_ids(book: &Book, level: &str, surface: DisplaySurface) -> Vec<String> {
    board_sections(book, level, surface)
        .into_iter()
        .flat_map(|s| s.cards)
        .map(|c| c.id)
        .collect()
}

/// How many columns a section `width` wide holds and how wide each card is
/// (8 甲): as many as fit, each at least [`CARD_LEAST`], sharing the width.
pub fn board_columns(width: f32) -> (usize, f32) {
    let width = width.max(0.0);
    let count = ((width + CARD_GAP) / (CARD_LEAST + CARD_GAP))
        .floor()
        .max(1.0);
    let card = ((width - (count - 1.0) * CARD_GAP) / count).max(CARD_LEAST);
    (count as usize, card)
}

/// The cards of `heights` in `columns` columns: each to the shortest so far,
/// the leftmost of equals, as the material library lays its masonry. The
/// cards' indices by column, top to bottom.
pub fn masonry(heights: &[f32], columns: usize) -> Vec<Vec<usize>> {
    let mut out: Vec<(f32, Vec<usize>)> = (0..columns.max(1)).map(|_| (0.0, Vec::new())).collect();
    for (index, height) in heights.iter().enumerate() {
        let (tall, column) = out
            .iter_mut()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("at least one column");
        *tall += height + CARD_GAP;
        column.push(index);
    }
    out.into_iter().map(|(_, column)| column).collect()
}

/// Where a card is let go on a board.
#[derive(Clone, Copy, Debug)]
pub enum BoardSpot<'a> {
    /// On a card of the section: before or after it, or into it (the
    /// middle of a level's card).
    Card {
        id: &'a str,
        /// The level the card hangs on here, if it hangs here.
        hung: Option<&'a str>,
        slot: DropSlot,
    },
    /// On the section's head or the room round its cards.
    Section,
}

/// What letting go of `entry` (hung on `from_host` where it was picked up,
/// if a hung card) at `spot` in `section` writes, by the left tree's own
/// commands; `None` where it cannot go. `attach` is ⌥ held.
///
/// In its own section a card changes the order: before or after another
/// card that lives there (one hung there, among those hung there); on the
/// room round the cards, to the section's end. Into another section it
/// moves house into that level, before or after the card it is let go on,
/// as the tree's rules allow ([`resolve_drop_with`]); a hung card goes to
/// hang on the other level instead, and let go where it lives comes off
/// ([`resolve_hung_drop`]). On the middle of a level's card it goes into
/// that level. The book Tab has no level to go into: only its order.
///
/// With ⌥ held it is hung on the section's level (on the middle of a card,
/// on that card's entry), living where it lived, a hung card keeping its
/// other hang (the prototype's 7 甲). An entry that takes no entries from
/// elsewhere refuses it, 「挂不上去」, and so does one it already lives
/// under or hangs on.
pub fn board_drop(
    book: &Book,
    surface: DisplaySurface,
    section: &BoardSection,
    entry: &str,
    from_host: Option<&str>,
    spot: BoardSpot,
    attach: bool,
) -> Option<Drop> {
    let v = book.v3()?;
    let level = section.level.as_str();
    if surface == DisplaySurface::BookTab && !matches!(spot, BoardSpot::Card { .. }) {
        return None;
    }
    if attach {
        let host = match spot {
            BoardSpot::Card {
                id,
                slot: DropSlot::Into,
                ..
            } => id,
            _ if surface == DisplaySurface::BookTab => return None,
            _ => level,
        };
        return hang(v, entry, host);
    }
    // Whether the card is let go in the section it is shown in.
    let home = match from_host {
        Some(host) => host == level,
        None => {
            let parent = v.entry(entry)?.parent.as_deref().unwrap_or(ROOT_LEVEL);
            surface != DisplaySurface::BookTab && parent == level
        }
    };
    let into_section = || -> Option<Drop> {
        if surface == DisplaySurface::BookTab {
            return None;
        }
        // Its own section: to the end of those like it.
        let last = |hung: bool| {
            section
                .cards
                .iter()
                .rev()
                .find(|c| c.hung.is_some() == hung && c.id != entry)
                .map(|c| c.id.as_str())
        };
        match from_host {
            Some(host) if home => {
                let last = last(true)?;
                resolve_hung_drop(book, entry, host, last, Some(host), DropSlot::After, false)
            }
            Some(_) if level == ROOT_LEVEL => None,
            Some(host) => resolve_hung_drop(book, entry, host, level, None, DropSlot::Into, false),
            None if home || level == ROOT_LEVEL => {
                // The outermost entries are under no level: among them.
                resolve_drop_with(
                    book,
                    entry,
                    last(false)?,
                    DropSlot::After,
                    true,
                    false,
                    false,
                )
            }
            None => resolve_drop_with(book, entry, level, DropSlot::Into, true, false, false),
        }
    };
    match spot {
        BoardSpot::Card {
            id,
            slot: DropSlot::Into,
            ..
        } => match from_host {
            Some(host) => resolve_hung_drop(book, entry, host, id, None, DropSlot::Into, false),
            None => resolve_drop_with(book, entry, id, DropSlot::Into, true, false, false),
        },
        BoardSpot::Card { id, hung, slot } => match (from_host, hung) {
            (Some(host), Some(card)) if host == card => {
                resolve_hung_drop(book, entry, host, id, Some(host), slot, false)
            }
            (None, None) => resolve_drop_with(book, entry, id, slot, true, false, false),
            _ => into_section(),
        },
        BoardSpot::Section => into_section(),
    }
}

/// ⌥: `entry` hung on `host`, living where it lives (`membership.add`).
fn hang(v: &dr_shell::book::v3::BookV3, entry: &str, host: &str) -> Option<Drop> {
    let lives_there = v.entry(entry)?.parent.as_deref() == Some(host);
    let hangs_there = v
        .memberships
        .iter()
        .any(|m| m.host == host && m.member == entry);
    (host != ROOT_LEVEL
        && host != entry
        && v.entry(host).is_some()
        && v.accepts_members(host)
        && !lives_there
        && !hangs_there)
        .then(|| Drop::Membership {
            host: host.to_owned(),
        })
}

/// Whether a drag of `entry` (hung on `from_host`) comes from outside
/// `section`: the section is lit while it is over it.
fn from_elsewhere(
    book: &Book,
    section: &BoardSection,
    entry: &str,
    from_host: Option<&str>,
) -> bool {
    match from_host {
        Some(host) => host != section.level,
        None => book
            .v3()
            .and_then(|v| v.entry(entry))
            .is_some_and(|e| e.parent.as_deref().unwrap_or(ROOT_LEVEL) != section.level),
    }
}

fn commit_drop(drag: &EntryDrag, target: Drop, cx: &mut App) {
    if let Ok(edit) = prepare_resolved_drop(&drag.page().book, &drag.entry, target) {
        admit_drag(
            drag.page(),
            move |lib| edit.commit_if_changed(&lib).map(|v| v.unwrap_or_default()),
            cx,
        );
    }
}

impl LevelDisplay {
    /// The board: its sections top to bottom, the room round them taking
    /// what comes from elsewhere into the level.
    pub(super) fn board(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let book = self.host.page.book.clone();
        let surface = self.host.surface;
        let sections = board_sections(&book, &self.host.level, surface);
        let key = format!("v3-board-{surface:?}-{}", self.host.level);
        // The width the board was last drawn at: the columns follow it.
        let measured =
            window.use_keyed_state(SharedString::from(format!("{key}-width")), cx, |_, _| {
                None::<f32>
            });
        let drawn = *measured.read(cx);
        let inner = drawn.unwrap_or(UNMEASURED) - 2.0 * PAD_X;
        let mut content = div()
            .flex()
            .flex_col()
            .w_full()
            .pt(px(PAD_TOP))
            .pb(px(PAD_BOTTOM))
            .px(px(PAD_X));
        for (index, section) in sections.iter().enumerate() {
            let gap = match (index, section.depth) {
                (0, _) => 0.0,
                (_, 0) => SECTION_GAP,
                _ => NESTED_GAP,
            };
            let width = inner - section.depth as f32 * SECTION_INDENT;
            content = content.child(self.board_section(section, width, gap, window, cx));
        }
        // The room between and below the sections is the Tab's own
        // section's: what comes from elsewhere goes into the Tab's level.
        let own = Rc::new(
            sections
                .first()
                .filter(|s| s.level == self.host.level)
                .cloned()
                .unwrap_or_else(|| BoardSection {
                    level: self.host.level.clone(),
                    depth: 0,
                    headed: false,
                    cards: Vec::new(),
                }),
        );
        let can_own = own.clone();
        let page = self.host.page.clone();
        let can_page = page.clone();
        let sidebar = surface.is_sidebar();
        let scroll = self.scroll.clone();
        let me = self.me.clone();
        let size = measured.clone();
        div()
            .relative()
            .size_full()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let width = f32::from(bounds.size.width);
                        if width > 0.0 && drawn != Some(width) {
                            let (size, me) = (size.clone(), me.clone());
                            cx.defer(move |cx| {
                                size.update(cx, |w, _| *w = Some(width));
                                let _ = me.update(cx, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(
                div()
                    .id("g2-board-scroll")
                    .debug_selector(move || key.clone())
                    .role(gpui::Role::Group)
                    .aria_label(t(cx, keys::v3_shell::ENTRIES))
                    // Below and beside the sections: a clip off the bottom
                    // panel comes off it; an entry from elsewhere goes into
                    // the level, as on its row in the tree.
                    .can_drop(move |value, window, _| {
                        value.downcast_ref::<EntryDrag>().is_some_and(|drag| {
                            drag.matches(&can_page)
                                && (sidebar && drag.timeline_clip.is_some()
                                    || board_drop(
                                        &drag.page().book,
                                        surface,
                                        &can_own,
                                        &drag.entry,
                                        drag.hung_host.as_deref(),
                                        BoardSpot::Section,
                                        window.modifiers().alt,
                                    )
                                    .is_some())
                        })
                    })
                    .on_drop(move |drag: &EntryDrag, window, cx| {
                        if !drag.matches(&page) || !drag.is_current(cx) {
                            return;
                        }
                        if sidebar && dr_shell::v3::tabs::detach_timeline_clip(&page, drag, cx) {
                            return;
                        }
                        if let Some(target) = board_drop(
                            &drag.page().book,
                            surface,
                            &own,
                            &drag.entry,
                            drag.hung_host.as_deref(),
                            BoardSpot::Section,
                            window.modifiers().alt,
                        ) {
                            commit_drop(drag, target, cx);
                        }
                    })
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // GPUI's div wheel handler updates the inner offset but
                    // does not consume the event. Keep the enclosing page
                    // stationary.
                    .on_scroll(move |event, window, cx| {
                        let delta = event.delta.pixel_delta(window.line_height());
                        if !delta.y.is_zero() && scroll.max_offset().y > px(0.0) {
                            cx.stop_propagation();
                        }
                    })
                    .size_full()
                    .child(content),
            )
            .into_any_element()
    }

    /// One section: its head (but the Tab's own), its cards in columns
    /// `width` wide in all; it takes what is let go on it.
    fn board_section(
        &self,
        section: &BoardSection,
        width: f32,
        gap: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let surface = self.host.surface;
        let (count, card_w) = board_columns(width);
        let section = Rc::new(section.clone());
        let title_h = TITLE_PAD.0 + s.line_body + TITLE_PAD.2;
        // Each card's height is known before it is placed: its title line
        // and its preview's.
        let mut heights = Vec::with_capacity(section.cards.len());
        let mut cells: Vec<Option<AnyElement>> = Vec::with_capacity(section.cards.len());
        for card in &section.cards {
            let preview = self.card_preview(&card.id, card_w, window, cx);
            heights.push(title_h + preview.as_ref().map_or(0.0, |(_, h)| *h));
            let preview = preview.map(|(el, _)| el);
            cells.push(Some(self.board_card(card, &section, preview, window, cx)));
        }
        let columns = masonry(&heights, count);
        let sel = format!(
            "v3-board-section-{}",
            if section.level == ROOT_LEVEL {
                "all"
            } else {
                &section.level
            }
        );
        let head = section
            .headed
            .then(|| self.board_head(&section.level, window, cx));
        let page = self.host.page.clone();
        let (can_page, over_page) = (page.clone(), page.clone());
        let (can_section, over_section, drop_section) =
            (section.clone(), section.clone(), section.clone());
        let wash = p.ink(1).alpha(0.04);
        let sidebar = surface.is_sidebar();
        let focus = self.focus.clone();
        div()
            .id(SharedString::from(format!(
                "v3-board-section-{surface:?}-{}",
                section.level
            )))
            .debug_selector(move || sel.clone())
            .ml(px(section.depth as f32 * SECTION_INDENT))
            .mt(px(gap))
            .rounded(px(4.0))
            .flex()
            .flex_col()
            .children(head)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(CARD_GAP))
                    .children(columns.into_iter().map(|column| {
                        div()
                            .flex_none()
                            .w(px(card_w))
                            .flex()
                            .flex_col()
                            .children(column.into_iter().filter_map(|i| cells[i].take()))
                    })),
            )
            .can_drop(move |value, window, _| {
                value.downcast_ref::<EntryDrag>().is_some_and(|drag| {
                    drag.matches(&can_page)
                        && (sidebar && drag.timeline_clip.is_some()
                            || board_drop(
                                &drag.page().book,
                                surface,
                                &can_section,
                                &drag.entry,
                                drag.hung_host.as_deref(),
                                BoardSpot::Section,
                                window.modifiers().alt,
                            )
                            .is_some())
                })
            })
            .drag_over::<EntryDrag>(move |style, drag, _, _| {
                if drag.timeline_clip.is_none()
                    && from_elsewhere(
                        &over_page.book,
                        &over_section,
                        &drag.entry,
                        drag.hung_host.as_deref(),
                    )
                {
                    style.bg(wash)
                } else {
                    style
                }
            })
            .on_drop(move |drag: &EntryDrag, window, cx| {
                if !drag.matches(&page) || !drag.is_current(cx) {
                    return;
                }
                if let Some(focus) = &focus {
                    focus.focus(window, cx);
                }
                if sidebar && dr_shell::v3::tabs::detach_timeline_clip(&page, drag, cx) {
                    return;
                }
                if let Some(target) = board_drop(
                    &drag.page().book,
                    surface,
                    &drop_section,
                    &drag.entry,
                    drag.hung_host.as_deref(),
                    BoardSpot::Section,
                    window.modifiers().alt,
                ) {
                    commit_drop(drag, target, cx);
                }
            })
            .into_any_element()
    }

    /// A section's head: the level's mark, its name and its 「下面」; a click
    /// opens its page, as its card did.
    fn board_head(&self, level: &str, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let Some(v) = self.host.page.book.v3() else {
            return div().into_any_element();
        };
        let (Some(entry), Some(target)) = (v.entry(level), entry_target(level)) else {
            return div().into_any_element();
        };
        let (mark, color) = self.host.page.book.mark(&target);
        let below = dr_shell::v3::template_structure::below_summary(v, level, cx);
        let ws = self.host.page.workspace.clone();
        let id = format!("v3-board-head-{:?}-{level}", self.host.surface);
        let sel = format!("v3-board-head-{level}");
        let below_sel = format!("v3-board-head-below-{level}");
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || sel.clone())
            .h(px(HEAD_HEIGHT))
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_w_0()
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(entry.title.clone())
            .on_click(move |event: &ClickEvent, _, cx| {
                let Some(ws) = ws.upgrade() else {
                    return;
                };
                let how = if event.click_count() > 1 {
                    Open::KEEP
                } else {
                    Open::PREVIEW
                };
                ws.update(cx, |ws, cx| ws.open(target.clone(), how, cx));
            })
            .child(
                div().flex_none().size(px(14.0)).child(
                    KindMark::new(SharedString::from(format!("{id}-mark")), mark)
                        .when_some(color, |mark, color| mark.color(color)),
                ),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.emphasis, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(entry.title.clone()),
            )
            .children(below.map(|below| {
                div()
                    .debug_selector(move || below_sel.clone())
                    .flex_none()
                    .font_role(Role::Index)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(below)
            }))
            .into_any_element()
    }

    /// What a card shows under its title line, and how tall that is.
    ///
    /// The preview's opening (r1205 B): the prototype's question 5 drew a
    /// chapter's opening, an element's portrait and first fields and so on;
    /// the author, 2026-12-05, asked instead for a general rule not tied to
    /// chapters or ideas, so that an entry of a template the author makes
    /// can be previewed too, and for a card's height to have a ceiling and
    /// no floor, what shows going by that height rather than by a set
    /// number of fields or paragraphs. The prototype is being redone; until
    /// the rule is settled a card is its title line alone.
    fn card_preview(
        &self,
        _id: &str,
        _width: f32,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<(AnyElement, f32)> {
        None
    }

    /// One card: a slip with the entry's mark and name (and its preview,
    /// once there is one). A click opens its page, a drag picks it up; it
    /// takes what is let go before or after it, or (a level's, in its
    /// middle) into it.
    fn board_card(
        &self,
        card: &BoardCard,
        section: &Rc<BoardSection>,
        preview: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(v) = self.host.page.book.v3() else {
            return div().into_any_element();
        };
        let id = card.id.as_str();
        let (Some(entry), Some(target)) = (v.entry(id), entry_target(id)) else {
            return div().into_any_element();
        };
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let surface = self.host.surface;
        let is_level = v.levels.contains_key(id);
        let (mark, color) = self.host.page.book.mark(&target);
        let card_ws = self.host.page.workspace.upgrade();
        let selected = card_ws
            .as_ref()
            .is_some_and(|ws| ws.read(cx).nav.is_selected(&target));
        let key = format!("{surface:?}-{}-{id}", self.host.level);
        let open = target.clone();
        let weak = self.host.page.workspace.clone();
        let on_click = move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
            let Some(ws) = weak.upgrade() else {
                return;
            };
            let how = if event.click_count() > 1 {
                Open::KEEP
            } else {
                Open::PREVIEW
            };
            ws.update(cx, |ws, cx| ws.open(open.clone(), how, cx));
        };
        let bounds = overlay::use_bounds(
            SharedString::from(format!("v3-board-bounds-{key}")),
            window,
            cx,
        );
        // Where the pointer is over the card: into a level's middle,
        // before or after it otherwise.
        let slot_at = {
            let bounds = bounds.clone();
            move |window: &Window, cx: &App| {
                bounds.read(cx).as_ref().map_or(DropSlot::After, |b| {
                    drop_slot_at(*b, window.mouse_position(), is_level, false, true)
                })
            }
        };
        let resolve = {
            let section = section.clone();
            let id = card.id.clone();
            let hung = card.hung.clone();
            let slot_at = slot_at.clone();
            move |drag: &EntryDrag, window: &Window, cx: &App| {
                let slot = slot_at(window, cx);
                let spot = BoardSpot::Card {
                    id: &id,
                    hung: hung.as_deref(),
                    slot,
                };
                (
                    slot,
                    board_drop(
                        &drag.page().book,
                        surface,
                        &section,
                        &drag.entry,
                        drag.hung_host.as_deref(),
                        spot,
                        window.modifiers().alt,
                    ),
                )
            }
        };
        let line = p.ink(3).solid();
        let ring = vec![BoxShadow {
            color: line,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(1.0),
            inset: false,
        }];
        let card_sel = format!("v3-board-card-{id}");
        let name_sel = format!("v3-board-card-name-{id}");
        let page = self.host.page.clone();
        let into_page = page.clone();
        let into = resolve.clone();
        let slip = paper::slip_box(SharedString::from(format!("v3-board-card-{key}")), p)
            .debug_selector(move || card_sel.clone())
            .relative()
            .gap_0()
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(entry.title.clone())
            .aria_selected(selected)
            .on_click(on_click)
            // On a level's middle the card itself is lit: the drop goes
            // into it.
            .can_drop(move |value, window, cx| {
                value.downcast_ref::<EntryDrag>().is_some_and(|drag| {
                    drag.matches(&into_page)
                        && drag.timeline_clip.is_none()
                        && matches!(into(drag, window, cx), (DropSlot::Into, Some(_)))
                })
            })
            .drag_over::<EntryDrag>(move |style, _, _, _| style.shadow(ring.clone()))
            .child(
                SandFrame::new(
                    SharedString::from(format!("v3-board-frame-{key}")),
                    selected,
                )
                .when_some(color, |frame, color| frame.color(color)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .pt(px(TITLE_PAD.0))
                    .px(px(TITLE_PAD.1))
                    .pb(px(TITLE_PAD.2))
                    .font_role(Role::Ui)
                    .font_weight(FontWeight::MEDIUM)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(
                        div().flex_none().size(px(14.0)).child(
                            KindMark::new(SharedString::from(format!("v3-board-mark-{key}")), mark)
                                .when_some(color, |mark, color| mark.color(color)),
                        ),
                    )
                    .child(
                        div()
                            .debug_selector(move || name_sel.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.title.clone()),
                    ),
            )
            .when_some(preview, |el, preview| {
                el.child(
                    div()
                        .flex_none()
                        .h(px(dr_ui::tokens::surface::HAIRLINE))
                        .mx(px(TITLE_PAD.1))
                        .bg(p.hairline()),
                )
                .child(preview)
            });
        let card_id = format!("v3-board-hover-{key}");
        let cell = match card_ws {
            Some(ws) if surface.is_sidebar() => dr_shell::workspace::sidebar_page_hover_card(
                card_id,
                slip,
                &target,
                &ws,
                None,
                hover_card::SidebarCard {
                    cards: self.sidebar_cards.clone(),
                    on_pointer_open: None,
                    edge: None,
                },
                cx,
            ),
            Some(ws) => dr_shell::workspace::page_hover_card(
                card_id,
                slip,
                &target,
                &ws,
                Default::default(),
                cx,
            ),
            None => slip.into_any_element(),
        };
        let start = window.use_keyed_state(
            SharedString::from(format!("v3-board-drag-start-{key}")),
            cx,
            |_, _| None::<Point<Pixels>>,
        );
        let pressed = start.clone();
        let mut drag = EntryDrag::new(self.host.page.clone(), id, entry.title.clone())
            .with_source(EntryDragSource { start });
        if let Some(host) = &card.hung {
            drag = drag.with_hung_host(host.clone());
        }
        let ghost = entry.title.clone();
        let grab_bounds = bounds.clone();
        let drag_focus = self.focus.clone();
        let drop_focus = self.focus.clone();
        let (can_page, over_page) = (page.clone(), page.clone());
        let (can, over, drop) = (resolve.clone(), resolve.clone(), resolve);
        let sidebar = surface.is_sidebar();
        let half = CARD_GAP / 2.0;
        div()
            .id(SharedString::from(format!("v3-board-drag-{key}")))
            .relative()
            .w_full()
            .pt(px(half))
            .pb(px(half))
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                pressed.update(cx, |start, _| *start = Some(event.position));
            })
            .on_drag(drag, move |drag, _, window, cx| {
                if let Some(focus) = &drag_focus {
                    focus.focus(window, cx);
                }
                let source = drag.source::<EntryDragSource>().expect("board drag source");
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
                        return sidebar;
                    }
                    can(drag, window, cx).1.is_some()
                })
            })
            // Before or after: a line in the gap above or under the card.
            .drag_over::<EntryDrag>(move |style, drag, window, cx| {
                if drag.timeline_clip.is_some() || !drag.matches(&over_page) {
                    return style;
                }
                match over(drag, window, cx) {
                    (DropSlot::Before, Some(_)) => style
                        .pt(px(half - DROP_LINE))
                        .border_t(px(DROP_LINE))
                        .border_color(line),
                    (DropSlot::After, Some(_)) => style
                        .pb(px(half - DROP_LINE))
                        .border_b(px(DROP_LINE))
                        .border_color(line),
                    _ => style,
                }
            })
            .on_drop(move |drag: &EntryDrag, window, cx| {
                if !drag.matches(&page) || !drag.is_current(cx) {
                    return;
                }
                if let Some(focus) = &drop_focus {
                    focus.focus(window, cx);
                }
                if sidebar && dr_shell::v3::tabs::detach_timeline_clip(&page, drag, cx) {
                    return;
                }
                if let (_, Some(target)) = drop(drag, window, cx) {
                    commit_drop(drag, target, cx);
                }
            })
            .child(overlay::probe(bounds))
            .child(cell)
            .into_any_element()
    }
}
