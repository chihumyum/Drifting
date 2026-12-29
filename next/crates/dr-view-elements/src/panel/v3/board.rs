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
//!   follows), before or after the card it is let go on by which side of it
//!   (cards stand side by side; one under the other, by its upper or lower
//!   half); into another section it moves house into that level; with ⌥
//!   held it is hung there, living where it lived; on the middle of a level's
//!   card it goes into that level. The places cards were once dragged to
//!   (`layout:<book>` under `root`, `book` or a level, `board`) are read and
//!   written no more: format 5 was never released, so nothing carries them
//!   over. The board takes no arrow keys this round.
//! - **One size of card** (8 甲): at least [`CARD_LEAST`] wide, as many
//!   columns as fit. A card is a slip of paper as an entry page's slips
//!   are (the paper token, a hairline round it, no shadow): the entry's
//!   mark and its whole name (a long one wraps, never cut with 「…」), then
//!   its page shrunk ([`super::preview`], r1205 B2, question 5), no taller
//!   than [`CARD_CAP`], its last stretch fading when it is cut there. The
//!   masonry places each card by its height as drawn: a card is measured
//!   once at its width and kept until its name, its preview, its width or
//!   the type size changes; a frame measures for a few milliseconds at
//!   most, drawing the rest at the height last measured (the cap, for a
//!   card never measured) until a later frame gets to them. No card is
//!   drawn before the board's width is known and the book's previews were
//!   first read; then they fade in as one, and prose that was still
//!   waiting fades in when it comes (r1206 G). Cards further
//!   than [`NEAR_ROOM`] from the board's window keep their heights and
//!   nothing of them is built: a run of them down a column is one blank as
//!   tall as they are (r1206 P: 「全部」 of a heavy book was seven hundred
//!   cards' worth of boxes laid out every frame of a scroll).
use super::preview::{self, CARD_CAP, FADE, Marks, Preview, Shown};
use super::*;
use crate::data::v3::Drop;
use dr_ui::{
    components::{Placed, Reflow, on_second_click},
    fonts::weight,
    glass,
    sand::SandMask,
    tokens::{radius, surface},
};
use dr_view_module_look::plan::Content as CustomContent;
use std::time::{Duration, Instant};

/// A card's least width (8 甲): a section holds as many columns as fit.
pub const CARD_LEAST: f32 = 216.0;
/// Between two cards, across and down.
pub const CARD_GAP: f32 = 12.0;
/// How much further in a section is drawn for each level it is under (6 甲,
/// 「套着」).
pub const SECTION_INDENT: f32 = 22.0;
/// The room round the board: above it, under it.
const PAD_TOP: f32 = 14.0;
const PAD_BOTTOM: f32 = 80.0;

/// A board's own measures: a window's column and a phone's window.
struct BoardMeasure {
    /// The room at its sides.
    pad_x: f32,
    /// See [`SECTION_INDENT`].
    indent: f32,
    /// See [`CARD_LEAST`].
    least: f32,
    /// How tall a card gets.
    cap: f32,
    /// A section's head.
    head: f32,
}

impl BoardMeasure {
    fn of(theme: &Theme) -> Self {
        if theme.touch() {
            // Two columns, however far in a section is; a card is a few
            // lines of its page (the phone's prototype).
            return Self {
                pad_x: 12.0,
                indent: 10.0,
                least: 120.0,
                cap: 196.0,
                head: theme.scale.row_height,
            };
        }
        Self {
            pad_x: 24.0,
            indent: SECTION_INDENT,
            least: CARD_LEAST,
            cap: CARD_CAP,
            head: 42.0,
        }
    }

    /// As [`board_columns`]; on a phone two, never more.
    fn columns(&self, width: f32, touch: bool) -> (usize, f32) {
        if !touch {
            return board_columns(width);
        }
        let card = ((width - CARD_GAP) / 2.0).floor();
        if card < self.least {
            (1, width.max(0.0))
        } else {
            (2, card)
        }
    }
}
/// Above a section right under the Tab, and above one further in.
const SECTION_GAP: f32 = 22.0;
const NESTED_GAP: f32 = 12.0;
/// Gap between a section's level card and its masonry cards below (each card
/// wrapper already includes `CARD_GAP / 2.0` top padding).
const HEAD_CARD_GAP: f32 = CARD_GAP / 2.0;
/// A card's title line: its padding above it, at its sides and under it.
const TITLE_PAD: (f32, f32, f32) = (9.0, 12.0, 8.0);
/// The insertion line a drag shows between two cards.
const DROP_LINE: f32 = 2.0;

/// Which side of a card at `bounds` the pointer is on: before it or after it,
/// or into it (the middle of a level's). `across`: cards stand side by side,
/// so left is before and right is after.
fn card_slot(bounds: Bounds<Pixels>, at: Point<Pixels>, is_level: bool, across: bool) -> DropSlot {
    if !across {
        return drop_slot_at(bounds, at, is_level, false, true);
    }
    let edge = if is_level { 0.25 } else { 0.5 };
    let x = (at.x - bounds.left()) / bounds.size.width.max(px(1.0));
    if x < edge {
        DropSlot::Before
    } else if x >= 1.0 - edge {
        DropSlot::After
    } else {
        DropSlot::Into
    }
}
/// A card's mark.
const MARK: f32 = 14.0;
/// The width a board is laid out at until it was measured.
const UNMEASURED: f32 = 720.0;
/// How long one frame spends measuring cards (see the module notes).
const MEASURE_BUDGET: Duration = Duration::from_millis(6);
/// How far above and below the board's window a card is still built: a
/// quarter of a card. A frame renders after the wheel moved the scroll, so
/// a card coming into the window is built in the frame it comes in; this is
/// only a little slack. (It was a card and a half until r1206 P: the cards
/// built and never seen were a third of a frame.)
const NEAR_ROOM: f32 = 0.25 * CARD_CAP;

/// A card's height as last measured, and what it was measured for.
pub(super) struct CardSize {
    width: f32,
    scale: f32,
    title: SharedString,
    is_level: bool,
    preview: Option<Rc<Preview>>,
    /// Its title line, the rule and its whole preview, uncapped.
    natural: f32,
}

/// A board's sections and the book snapshot they were read from.
pub(super) type SectionsRead = Option<(Rc<Book>, Rc<[BoardSection]>)>;

/// How a board's cards come in (r1206 G).
#[derive(Default)]
pub(super) struct Arrival {
    /// A frame held the cards back: the book's first read was not in yet.
    held: bool,
    /// The cards coming in as one after that.
    board: Option<dr_ui::anim::Tween>,
    /// Each card drawn while prose of it was waiting: the prose modules.
    waiting: HashMap<String, Vec<String>>,
    /// Each card whose waiting prose came: the modules, fading in.
    came: HashMap<String, (Vec<String>, dr_ui::anim::Tween)>,
}

/// A fade in, from now.
fn fade_in() -> dr_ui::anim::Tween {
    let blend = dr_ui::tokens::motion::PAGE_BLEND;
    dr_ui::anim::Tween {
        from: 0.0,
        to: 1.0,
        start: dr_ui::anim::now(),
        duration: blend.duration,
        easing: blend.easing,
    }
}

fn glass_slip_box(
    id: impl Into<ElementId>,
    paper: dr_ui::tokens::Rgb,
    border: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    glass::glass_box(
        id,
        glass::Kind::Hidden,
        glass::Mode::default(),
        false,
        glass::Spec::new(glass::Tone::Clear, surface::PAGE_RADIUS).filled(paper),
        window,
        cx,
    )
    .w_full()
    .min_w_0()
    .flex()
    .bg(paper.solid())
    .border(px(surface::HAIRLINE))
    .border_color(border)
    .rounded(px(surface::PAGE_RADIUS))
    .overflow_hidden()
    .cursor_pointer()
    .role(gpui::Role::Button)
}

/// Opens `target` in the workspace.
fn open_in(ws: &WeakEntity<dr_shell::Workspace>, target: &Target, how: Open, cx: &mut App) {
    let _ = ws.update(cx, |ws, cx| ws.open(target.clone(), how, cx));
}

/// One card as its section lays it out.
struct CardLayout {
    preview: Option<Rc<Preview>>,
    /// The width its column gave it: what its preview was built at.
    width: f32,
    /// As drawn: [`CARD_CAP`] at most.
    height: f32,
    /// Cut at the cap: its last stretch fades.
    clipped: bool,
    /// On or near the board's window: it is built (a blank otherwise).
    near: bool,
}

struct HeadLayout {
    preview: Option<Rc<Preview>>,
}

/// One section's cards, placed.
struct SectionLayout {
    head: Option<HeadLayout>,
    /// How tall the head is.
    head_h: f32,
    columns: Vec<Vec<usize>>,
    cards: Vec<CardLayout>,
    card_w: f32,
    /// How far down the board it begins.
    top: f32,
    /// Its head and its tallest column.
    height: f32,
}

impl SectionLayout {
    /// Each card's index, top and bottom (its gap below it included), down
    /// the board.
    fn places(&self) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        let head = self
            .head
            .as_ref()
            .map_or(0.0, |_| self.head_h + HEAD_CARD_GAP);
        self.columns.iter().flat_map(move |column| {
            let mut y = self.top + head;
            column.iter().map(move |&i| {
                let top = y;
                y += self.cards[i].height + CARD_GAP;
                (i, top, y)
            })
        })
    }

    /// Marks the cards in or near the board's window, `near` down the board.
    fn mark_near(&mut self, near: (f32, f32)) {
        let seen: Vec<usize> = self
            .places()
            .filter(|(_, top, bottom)| *bottom >= near.0 && *top <= near.1)
            .map(|(i, ..)| i)
            .collect();
        for i in seen {
            self.cards[i].near = true;
        }
    }

    /// Where `id`, the section's level or a card in it, stands.
    fn place(&self, section: &BoardSection, id: &str) -> Option<Placed> {
        if self.head.is_some() && section.level == id {
            return Some((self.top, self.top + self.head_h));
        }
        let at = section.cards.iter().position(|c| c.id == id)?;
        self.places()
            .find(|(i, ..)| *i == at)
            .map(|(_, top, bottom)| (top, bottom))
    }
}

/// The time a frame has left to measure cards in.
struct Budget {
    until: Instant,
    /// A card was drawn at a height not measured at its width.
    short: bool,
}

impl Budget {
    fn left(&self) -> bool {
        Instant::now() < self.until
    }
}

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
        let sections = self.board_sections_of(&book);
        let key = format!("v3-board-{surface:?}-{}", self.host.level);
        // The width the board was last drawn at: the columns follow it.
        let measured =
            window.use_keyed_state(SharedString::from(format!("{key}-width")), cx, |_, _| {
                None::<f32>
            });
        let drawn = *measured.read(cx);
        let m = BoardMeasure::of(&Theme::of(window, cx));
        let inner = drawn.unwrap_or(UNMEASURED) - 2.0 * m.pad_x;
        let shown = preview::card_previews(&self.host.page, cx);
        // No card is drawn before the board's width is known (a frame) and
        // the book's cards were first read: a card drawn then would be drawn
        // at a height and in a column it does not keep. Held back for the
        // read, they fade in as one when it is in (r1206 G).
        let read = preview::CardPreviews::read_once(cx, &self.host.page.book_id);
        let held = drawn.is_none() || !read;
        let coming = {
            let mut arrival = self.board_arrival.borrow_mut();
            if held {
                arrival.held |= !read;
            } else if std::mem::take(&mut arrival.held) {
                arrival.board = Some(fade_in());
            }
            let now = dr_ui::anim::now();
            match arrival.board {
                Some(fade) if !fade.settled(now) => Some(fade.value(now)),
                _ => {
                    arrival.board = None;
                    None
                }
            }
        };
        dr_ui::anim::keep_going(coming.is_some(), window);
        let theme = Theme::of(window, cx);
        // The board's window, from the scroll's last frame (the window's
        // height before there was one), and a card's room round it.
        let view_h = match f32::from(self.scroll.bounds().size.height) {
            h if h > 0.0 => h,
            _ => f32::from(window.viewport_size().height),
        };
        let view_top = -f32::from(self.scroll.offset().y);
        let mut budget = Budget {
            until: Instant::now() + MEASURE_BUDGET,
            short: false,
        };
        let mut content = div()
            .flex()
            .flex_col()
            .w_full()
            .pt(px(PAD_TOP))
            .pb(px(PAD_BOTTOM))
            .px(px(m.pad_x))
            .when_some(coming, |el, level| el.opacity(level));
        let mut y = PAD_TOP;
        let mut laid = Vec::with_capacity(sections.len());
        for (index, section) in sections.iter().enumerate().filter(|_| !held) {
            let gap = match (index, section.depth) {
                (0, _) => 0.0,
                (_, 0) => SECTION_GAP,
                _ => NESTED_GAP,
            };
            let width = inner - section.depth as f32 * m.indent;
            y += gap;
            let layout = self.lay_out_section(
                section,
                width,
                y,
                (&shown, drawn.is_some()),
                &mut budget,
                &theme,
                window,
                cx,
            );
            y += layout.height;
            laid.push((section, gap, layout));
        }
        // The card its sheet is open on stays where it was clicked while the
        // board, wider or narrower, deals its cards into other columns.
        let view_top = match drawn {
            Some(width) if !held => {
                let subject = self
                    .board_peek()
                    .and_then(|peek| peek.read(cx).subject().map(str::to_owned));
                let top = self.board_anchor.borrow_mut().follow(
                    Reflow {
                        width,
                        view_top,
                        view_h,
                        subject: subject.as_deref(),
                        settling: budget.short,
                    },
                    |id| laid.iter().find_map(|(s, _, l)| l.place(s, id)),
                    |from| {
                        let cards = laid.iter().flat_map(|(section, _, l)| {
                            l.places()
                                .map(|(i, top, bottom)| (&section.cards[i].id, top, bottom))
                        });
                        cards
                            .filter(|(_, _, bottom)| *bottom > from)
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(id, ..)| id.clone())
                    },
                );
                if (top - view_top).abs() > 0.5 {
                    self.scroll
                        .set_offset(point(self.scroll.offset().x, px(-top)));
                }
                top
            }
            _ => view_top,
        };
        let near = (view_top - NEAR_ROOM, view_top + view_h + NEAR_ROOM);
        for (section, gap, mut layout) in laid {
            layout.mark_near(near);
            content = content.child(self.board_section(section, layout, gap, window, cx));
        }
        if budget.short {
            window.request_animation_frame();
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
        let peek = self.board_peek().cloned();
        let board_area = div()
            .relative()
            .size_full()
            // Its height is the column's (`size_full`): what the board holds
            // never changes it, so the column's flex layout need not lay the
            // whole board out once more to find its least height (r1206 P2:
            // that was half a heavy book's layout every frame of a scroll).
            .min_h_0()
            .child(dr_ui::touch::scrolls_under_carry())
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
                        } else if (f32::from(bounds.size.height) - view_h).abs() > 0.5 {
                            // The board's window was not as tall as this
                            // frame chose its cards for (a fill growing, the
                            // window resized): choose again at its height,
                            // or the cards at its foot stay unbuilt.
                            let me = me.clone();
                            cx.defer(move |cx| {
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
                    // stationary (unconditionally inside an embedded 440px
                    // board frame so horizontal drift or a short board never
                    // bleeds into `v3-entry-page`).
                    .on_scroll(move |event, window, cx| {
                        if !sidebar {
                            cx.stop_propagation();
                            return;
                        }
                        let delta = event.delta.pixel_delta(window.line_height());
                        if !delta.y.is_zero() && scroll.max_offset().y > px(0.0) {
                            cx.stop_propagation();
                        }
                    })
                    .size_full()
                    .child(content),
            );
        // The temporary editor sheet opens beside or over the board (2026-12-09).
        dr_view_peek::with_sheet(board_area.into_any_element(), peek, cx)
    }

    /// The board's sections as `book` has them: read once a snapshot.
    fn board_sections_of(&self, book: &Rc<Book>) -> Rc<[BoardSection]> {
        let mut read = self.board_read.borrow_mut();
        match &*read {
            Some((of, sections)) if Rc::ptr_eq(of, book) => sections.clone(),
            _ => {
                let sections: Rc<[BoardSection]> =
                    board_sections(book, &self.host.level, self.host.surface).into();
                *read = Some((book.clone(), sections.clone()));
                sections
            }
        }
    }

    /// One section's cards placed in columns `width` wide in all, the
    /// section's top `top` down the board: each card's height as drawn (none
    /// marked near the board's window yet). `shown`: the book's previews,
    /// and whether the board's width is known (no card is measured before it
    /// is).
    #[allow(clippy::too_many_arguments)]
    fn lay_out_section(
        &self,
        section: &BoardSection,
        width: f32,
        top: f32,
        shown: (&Shown, bool),
        budget: &mut Budget,
        theme: &Theme,
        window: &mut Window,
        cx: &mut App,
    ) -> SectionLayout {
        let (shown, settled) = shown;
        let m = BoardMeasure::of(theme);
        let (count, card_w) = m.columns(width, theme.touch());
        let v = self.host.page.book.v3();
        let head_layout = section.headed.then(|| HeadLayout {
            preview: level_own_preview(shown, &section.level),
        });
        let mut cards = Vec::with_capacity(section.cards.len());
        for card in &section.cards {
            let title: SharedString = v
                .and_then(|v| v.entry(&card.id))
                .map(|e| e.title.clone())
                .unwrap_or_default()
                .into();
            let is_level = v.is_some_and(|v| v.levels.contains_key(&card.id));
            let preview = shown.get(&card.id).cloned().filter(|p| !p.is_empty());
            // Before the book's cards were first read (or the board's width
            // is known), a card is as tall as most are; one the last read
            // did not see yet (a new entry) is its title line.
            let natural = if settled && !shown.is_empty() {
                self.card_height(
                    &card.id,
                    &title,
                    is_level,
                    preview.as_ref(),
                    card_w,
                    budget,
                    theme,
                    window,
                    cx,
                )
            } else {
                CARD_CAP
            };
            cards.push(CardLayout {
                preview,
                width: card_w,
                height: natural.min(m.cap),
                clipped: natural > m.cap + 0.5,
                near: false,
            });
        }
        let cells: Vec<f32> = cards.iter().map(|c| c.height + CARD_GAP).collect();
        let columns = masonry(&cells, count);
        let head = head_layout.as_ref().map_or(0.0, |_| m.head + HEAD_CARD_GAP);
        let tallest = columns
            .iter()
            .map(|column| column.iter().map(|&i| cells[i]).sum::<f32>())
            .fold(0.0, f32::max);
        SectionLayout {
            head: head_layout,
            head_h: m.head,
            columns,
            cards,
            card_w,
            top,
            height: head + tallest,
        }
    }

    /// A card's height `width` wide, uncapped: as last measured when that
    /// still holds, else measured now while the frame has time, else as last
    /// measured at another width (or the cap) until a later frame.
    #[allow(clippy::too_many_arguments)]
    fn card_height(
        &self,
        id: &str,
        title: &SharedString,
        is_level: bool,
        preview: Option<&Rc<Preview>>,
        width: f32,
        budget: &mut Budget,
        theme: &Theme,
        window: &mut Window,
        cx: &mut App,
    ) -> f32 {
        let scale = theme.scale.body;
        let same = |size: &CardSize| {
            size.title == *title
                && size.is_level == is_level
                && size.scale == scale
                && match (&size.preview, preview) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        };
        if let Some(size) = self.card_sizes.borrow().get(id)
            && same(size)
            && (size.width - width).abs() < 0.5
        {
            return size.natural;
        }
        if !budget.left() {
            budget.short = true;
            return match self.card_sizes.borrow().get(id) {
                Some(size) if same(size) => size.natural,
                _ => CARD_CAP,
            };
        }
        let level_label = is_level.then(|| t(cx, keys::v3_shell::LEVEL_SWITCH));
        let mut el = self
            .card_face(
                &format!("measure-{id}"),
                id,
                title,
                level_label,
                preview.map(|p| &**p),
                width,
                &Marks::Blank,
                theme,
                window,
                cx,
            )
            .w(px(width))
            .into_any_element();
        let natural = f32::from(
            el.layout_as_root(
                size(
                    AvailableSpace::Definite(px(width)),
                    AvailableSpace::MinContent,
                ),
                window,
                cx,
            )
            .height,
        );
        self.card_sizes.borrow_mut().insert(
            id.to_owned(),
            CardSize {
                width,
                scale,
                title: title.clone(),
                is_level,
                preview: preview.cloned(),
                natural,
            },
        );
        natural
    }

    /// A card's face as it is measured: the slip's edge, its title line
    /// and, when it has one, the rule and its preview, built at `width`.
    #[allow(clippy::too_many_arguments)]
    fn card_face(
        &self,
        key: &str,
        id: &str,
        title: &SharedString,
        level_label: Option<SharedString>,
        preview: Option<&Preview>,
        width: f32,
        marks: &Marks<'_>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .border(px(dr_ui::tokens::surface::HAIRLINE))
            .child(title_line(
                key,
                id,
                title,
                level_label.map(|l| (l, None)),
                marks,
                theme,
            ))
            .when_some(preview, |el, pv| {
                el.child(rule(theme)).child(preview::preview(
                    &format!("{key}-preview"),
                    None,
                    pv,
                    width,
                    None,
                    marks,
                    theme,
                    window,
                    cx,
                ))
            })
    }

    /// The prose of card `id` that was waiting when it was drawn last and
    /// has come since, and how far in it has faded (r1206 G); `None` when
    /// nothing of it is coming in.
    fn arriving(&self, id: &str, preview: Option<&Preview>) -> Option<(Vec<String>, f32)> {
        // Collected into nothing (no allocation) when nothing is waiting.
        let now_waiting = preview
            .map(|p| {
                p.parts
                    .iter()
                    .filter_map(|part| match part {
                        preview::Part::Prose {
                            module,
                            waiting: true,
                            ..
                        } => Some(module.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|modules| !modules.is_empty());
        let mut arrival = self.board_arrival.borrow_mut();
        if arrival.waiting.is_empty() && arrival.came.is_empty() && now_waiting.is_none() {
            return None;
        }
        let was = match now_waiting {
            Some(modules) => arrival.waiting.insert(id.to_owned(), modules),
            None => arrival.waiting.remove(id),
        };
        if let Some(was) = was {
            let still = arrival.waiting.get(id);
            let came: Vec<String> = was
                .into_iter()
                .filter(|m| still.is_none_or(|s| !s.contains(m)))
                .collect();
            if !came.is_empty() {
                arrival.came.insert(id.to_owned(), (came, fade_in()));
            }
        }
        let now = dr_ui::anim::now();
        match arrival.came.get(id) {
            Some((modules, fade)) if !fade.settled(now) => Some((modules.clone(), fade.value(now))),
            Some(_) => {
                arrival.came.remove(id);
                None
            }
            None => None,
        }
    }

    /// One section: its head (but the Tab's own), its cards in the columns
    /// `laid` placed them in; it takes what is let go on it.
    fn board_section(
        &self,
        section: &BoardSection,
        laid: SectionLayout,
        gap: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let surface = self.host.surface;
        let section = Rc::new(section.clone());
        let SectionLayout {
            head: head_layout,
            columns,
            cards,
            card_w,
            ..
        } = laid;
        // Only the cards on or near the board's window are built.
        let across = columns.len() > 1;
        let mut cells: Vec<Option<AnyElement>> = section
            .cards
            .iter()
            .zip(&cards)
            .map(|(card, layout)| {
                layout
                    .near
                    .then(|| self.board_card(card, &section, layout, across, window, cx))
            })
            .collect();
        let sel = format!(
            "v3-board-section-{}",
            if section.level == ROOT_LEVEL {
                "all"
            } else {
                &section.level
            }
        );
        let head = head_layout
            .as_ref()
            .map(|layout| self.board_head(&section.level, layout, window, cx));
        let page = self.host.page.clone();
        let (can_page, over_page) = (page.clone(), page.clone());
        let (can_section, over_section, drop_section) =
            (section.clone(), section.clone(), section.clone());
        let wash = p.wash_subtle();
        let sidebar = surface.is_sidebar();
        let focus = self.focus.clone();
        div()
            .id(SharedString::from(format!(
                "v3-board-section-{surface:?}-{}",
                section.level
            )))
            .debug_selector(move || sel.clone())
            .ml(px(section.depth as f32 * BoardMeasure::of(&theme).indent))
            .mt(px(gap))
            // The board's column is as tall as what it holds: nothing in it
            // is ever shrunk, so a section, its row of columns and a card
            // are never measured for their least height (r1206 P2).
            .min_h_0()
            .rounded(px(4.0))
            .flex()
            .flex_col()
            .children(head)
            .child(
                div()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .items_start()
                    // Half the room between two cards is each one's, so a
                    // card let go there goes between them.
                    .mx(px(-CARD_GAP / 2.0))
                    .children(columns.into_iter().map(|column| {
                        // A run of cards away from the window: one blank
                        // as tall as they and their gaps are.
                        let mut away = 0.0;
                        let mut out = Vec::new();
                        for i in column {
                            match cells[i].take() {
                                Some(cell) => {
                                    if away > 0.0 {
                                        out.push(blank(away));
                                        away = 0.0;
                                    }
                                    out.push(cell);
                                }
                                None => away += cards[i].height + CARD_GAP,
                            }
                        }
                        if away > 0.0 {
                            out.push(blank(away));
                        }
                        // As wide as `card_w`, whatever its cards hold:
                        // not measured for its least width (r1206 P2).
                        div()
                            .flex_none()
                            .w(px(card_w + CARD_GAP))
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .children(out)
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

    /// On the filled board a single click opens the level in the right-side
    /// editor sheet; a double click opens it in a tab.
    fn board_head(
        &self,
        level: &str,
        layout: &HeadLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let Some(v) = self.host.page.book.v3() else {
            return div().into_any_element();
        };
        let (Some(entry), Some(target)) = (v.entry(level), entry_target(level)) else {
            return div().into_any_element();
        };
        let surface = self.host.surface;
        let (_, color) = self.host.page.book.mark(&target);
        let below = dr_shell::v3::template_structure::below_summary(v, level, cx);
        let card_ws = self.host.page.workspace.upgrade();
        let peeked = self
            .board_peek()
            .is_some_and(|peek| peek.read(cx).subject() == Some(level));
        let selected = peeked
            || card_ws
                .as_ref()
                .is_some_and(|ws| ws.read(cx).nav.is_selected(&target));
        let ws = self.host.page.workspace.clone();
        let peek = (self.board_peek().is_some() && !theme.touch()).then(|| self.me.clone());
        let peek_id = level.to_owned();
        let open_target = target.clone();
        let on_click = move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(me) = &peek
                && event.click_count() <= 1
            {
                let _ = me.update(cx, |this, cx| this.toggle_peek(&peek_id, cx));
                let (ws, target) = (ws.clone(), open_target.clone());
                on_second_click(move |_, cx| open_in(&ws, &target, Open::KEEP, cx), cx);
                return;
            }
            let how = if event.click_count() > 1 {
                Open::KEEP
            } else {
                Open::PREVIEW
            };
            open_in(&ws, &open_target, how, cx);
        };
        let key = format!("{surface:?}-{}-{level}", self.host.level);
        let id = format!("v3-board-head-{surface:?}-{level}");
        let sel = format!("v3-board-head-{level}");
        let title_sel = format!("v3-board-head-title-{level}");
        let below_sel = format!("v3-board-head-below-{level}");
        let title: SharedString = entry.title.clone().into();
        let level_label = t(cx, keys::v3_shell::LEVEL_SWITCH);
        let level_border = color
            .map(|c| c.alpha(0.32))
            .unwrap_or_else(|| p.rule.alpha(0.65));
        let arriving = self.arriving(level, layout.preview.as_deref());
        dr_ui::anim::keep_going(arriving.is_some(), window);
        // A phone's head is its name and its count alone.
        let of_level = layout.preview.as_ref().filter(|_| !theme.touch());
        let preview_strip = of_level.and_then(|pv| {
            let psel = format!("v3-board-head-preview-{level}");
            head_preview_strip(
                pv,
                arriving
                    .as_ref()
                    .map(|(modules, alpha)| (&modules[..], *alpha)),
                &theme,
            )
            .map(|strip| strip.debug_selector(move || psel.clone()))
        });
        let has_preview = preview_strip.is_some();
        let slip = glass_slip_box(
            SharedString::from(id.clone()),
            p.paper,
            level_border,
            window,
            cx,
        )
        .debug_selector(move || sel.clone())
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .px(px(TITLE_PAD.1))
        .h(px(BoardMeasure::of(&theme).head))
        .aria_label(entry.title.clone())
        .aria_selected(selected)
        .on_click(on_click)
        .child(
            SandFrame::new(
                SharedString::from(format!("v3-board-head-frame-{key}")),
                selected,
            )
            .when_some(color, |frame, color| frame.color(color)),
        )
        .child(head_title_cluster(
            &format!("{id}-mark"),
            level,
            &title,
            below.as_ref(),
            level_label,
            color,
            title_sel,
            below_sel,
            has_preview,
            &Marks::Drawn(&self.host.page.book),
            &theme,
        ))
        .when_some(preview_strip, |el, strip| {
            el.child(
                div()
                    .flex_none()
                    .w(px(surface::HAIRLINE))
                    .h(px(16.0))
                    .bg(p.hairline()),
            )
            .child(strip)
        });
        let card_id = format!("v3-board-head-hover-{key}");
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
        div()
            .w_full()
            .mb(px(HEAD_CARD_GAP))
            .child(cell)
            .into_any_element()
    }

    /// One card, on or near the board's window: a slip with the entry's
    /// mark and name, then its preview, as tall as `layout` says. A click
    /// opens its page, a drag picks it up; it takes what is let go before
    /// or after it, or (a level's, in its middle) into it.
    fn board_card(
        &self,
        card: &BoardCard,
        section: &Rc<BoardSection>,
        layout: &CardLayout,
        across: bool,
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
        let p = theme.palette;
        let surface = self.host.surface;
        let is_level = v.levels.contains_key(id);
        let (mark, color) = self.host.page.book.mark(&target);
        let card_ws = self.host.page.workspace.upgrade();
        let peeked = self
            .board_peek()
            .is_some_and(|peek| peek.read(cx).subject() == Some(id));
        let selected = peeked
            || card_ws
                .as_ref()
                .is_some_and(|ws| ws.read(cx).nav.is_selected(&target));
        let key = format!("{surface:?}-{}-{id}", self.host.level);
        let open = target.clone();
        let weak = self.host.page.workspace.clone();
        // On the filled board a click opens the card's detail card, as on
        // the islands; a double click opens the entry in a tab.
        let peek = (self.board_peek().is_some() && !theme.touch()).then(|| self.me.clone());
        let peek_id = card.id.clone();
        let on_click = move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(me) = &peek
                && event.click_count() <= 1
            {
                let _ = me.update(cx, |this, cx| this.toggle_peek(&peek_id, cx));
                let (ws, target) = (weak.clone(), open.clone());
                on_second_click(move |_, cx| open_in(&ws, &target, Open::KEEP, cx), cx);
                return;
            }
            let how = if event.click_count() > 1 {
                Open::KEEP
            } else {
                Open::PREVIEW
            };
            open_in(&weak, &open, how, cx);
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
                    card_slot(*b, window.mouse_position(), is_level, across)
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
        let title: SharedString = entry.title.clone().into();
        let arriving = self.arriving(id, layout.preview.as_deref());
        dr_ui::anim::keep_going(arriving.is_some(), window);
        let body = layout.preview.as_ref().map(|pv| {
            let key = format!("v3-board-preview-{key}");
            let sel = format!("v3-board-preview-{id}");
            let of = id.to_owned();
            div()
                .debug_selector(move || sel.clone())
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(preview::preview(
                    &key,
                    Some(&of),
                    pv,
                    layout.width,
                    arriving
                        .as_ref()
                        .map(|(modules, level)| (&modules[..], *level)),
                    &Marks::Drawn(&self.host.page.book),
                    &theme,
                    window,
                    cx,
                ))
                .when(layout.clipped, |el| {
                    let fade = format!("v3-board-fade-{id}");
                    el.child(
                        div()
                            .debug_selector(move || fade.clone())
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(FADE))
                            .bg(linear_gradient(
                                180.0,
                                linear_color_stop(p.paper.alpha(0.0), 0.0),
                                linear_color_stop(p.paper.solid(), 1.0),
                            )),
                    )
                })
        });
        let page = self.host.page.clone();
        let into_page = page.clone();
        let into = resolve.clone();
        let level_badge = is_level.then(|| (t(cx, keys::v3_shell::LEVEL_SWITCH), color));
        let card_border = if is_level {
            color
                .map(|c| c.alpha(0.32))
                .unwrap_or_else(|| p.rule.alpha(0.65))
        } else {
            p.hairline()
        };
        let slip = glass_slip_box(
            SharedString::from(format!("v3-board-card-{key}")),
            p.paper,
            card_border,
            window,
            cx,
        )
        .debug_selector(move || card_sel.clone())
        .flex_col()
        .gap(px(0.0))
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
        .h(px(layout.height))
        .child(
            title_line(
                &format!("v3-board-mark-{key}"),
                id,
                &title,
                level_badge,
                &Marks::Drawn(&self.host.page.book),
                &theme,
            )
            .debug_selector({
                let sel = format!("v3-board-card-name-{id}");
                move || sel.clone()
            })
            .flex_none(),
        )
        .when_some(body, |el, body| el.child(rule(&theme)).child(body));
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
            .min_h_0()
            .p(px(half))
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
                    drag.set_grab(f32::from(press.x - bounds.origin.x) - half);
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
            // Before or after: a line in the gap at that side of the card.
            .drag_over::<EntryDrag>(move |style, drag, window, cx| {
                if drag.timeline_clip.is_some() || !drag.matches(&over_page) {
                    return style;
                }
                match over(drag, window, cx) {
                    (DropSlot::Before, Some(_)) if across => style
                        .pl(px(half - DROP_LINE))
                        .border_l(px(DROP_LINE))
                        .border_color(line),
                    (DropSlot::After, Some(_)) if across => style
                        .pr(px(half - DROP_LINE))
                        .border_r(px(DROP_LINE))
                        .border_color(line),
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
            .child(dr_ui::touch::carried())
            .into_any_element()
    }
}

/// The room a run of cards away from the board's window takes down their
/// column.
fn blank(height: f32) -> AnyElement {
    div().flex_none().h(px(height)).into_any_element()
}

/// A level's own preview parts (description, fields, patches, pictures),
/// excluding its child/member tile lists since those are rendered as masonry
/// cards immediately underneath the section's level card.
fn level_own_preview(shown: &Shown, level: &str) -> Option<Rc<Preview>> {
    let pv = shown.get(level)?;
    let parts: Vec<preview::Part> = pv
        .parts
        .iter()
        .filter(|part| !matches!(part, preview::Part::Entries { .. }))
        .cloned()
        .collect();
    (!parts.is_empty()).then(|| Rc::new(Preview { parts }))
}

/// Subtle badge distinguishing level cards from leaf cards on the board.
fn level_pill(label: SharedString, color: Option<dr_ui::tokens::Rgb>, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    let tint = color.unwrap_or_else(|| p.ink(3));
    div()
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(radius::SM))
        .bg(color
            .map(|c| c.alpha(0.10))
            .unwrap_or_else(|| p.wash_subtle()))
        .font_role(Role::Index)
        .tabular_nums()
        .type_px(s.caption - 1.0, s.line_caption - 1.0)
        .text_color(tint.solid())
        .child(sand::icon(Icon::Layers, 12.0, tint.solid()))
        .child(label)
}

/// Bounded to 45% width when a horizontal preview strip sits beside it so a
/// long title never starves the preview.
#[allow(clippy::too_many_arguments)]
fn head_title_cluster(
    key: &str,
    id: &str,
    title: &SharedString,
    below: Option<&SharedString>,
    level_label: SharedString,
    color: Option<dr_ui::tokens::Rgb>,
    title_sel: String,
    below_sel: String,
    has_preview: bool,
    marks: &Marks<'_>,
    theme: &Theme,
) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .when(has_preview, |el| el.flex_none().max_w(relative(0.45)))
        .when(!has_preview, |el| el.flex_1())
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(div().flex_none().child(marks.mark(
            SharedString::from(key.to_owned()).into(),
            id,
            MARK,
        )))
        .child(
            div()
                .debug_selector(move || title_sel.clone())
                .min_w_0()
                .flex_shrink(1.0)
                .truncate()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(1).solid())
                .child(title.clone()),
        )
        .children(below.cloned().map(|below| {
            div()
                .debug_selector(move || below_sel.clone())
                .flex_none()
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(below)
        }))
        .child(level_pill(level_label, color, theme))
}

enum HeadItem {
    Prose { text: String, alpha: Option<f32> },
    Token(AnyElement),
}

/// Concise single-row horizontal preview strip for a section's level card.
/// Returns `None` when no own preview items are ready to display so no orphan
/// divider is drawn.
fn head_preview_strip(
    preview: &Preview,
    arriving: Option<(&[String], f32)>,
    theme: &Theme,
) -> Option<Div> {
    let (p, s) = (theme.palette, theme.scale);
    let mut items: Vec<HeadItem> = Vec::new();
    for part in &preview.parts {
        match part {
            preview::Part::Prose {
                module,
                paragraphs,
                waiting,
            } => {
                if *waiting && paragraphs.is_empty() {
                    continue;
                }
                let excerpt = prose_excerpt(paragraphs, 160);
                if excerpt.is_empty() {
                    continue;
                }
                let alpha = arriving
                    .and_then(|(modules, a)| modules.iter().any(|m| m == module).then_some(a));
                items.push(HeadItem::Prose {
                    text: excerpt,
                    alpha,
                });
            }
            preview::Part::Rows(rows) => {
                for (name, value) in rows.iter().take(8) {
                    if let Some(el) = head_inline_value(value, theme) {
                        items.push(HeadItem::Token(head_kv_chip(name, el, theme)));
                    }
                }
            }
            preview::Part::Patches { items: patches, .. } => {
                for (title, words) in patches.iter().take(4) {
                    let t = collapse_inline(title, 40);
                    let w = collapse_inline(words, 80);
                    if t.is_empty() && w.is_empty() {
                        continue;
                    }
                    let chip = div()
                        .flex_none()
                        .max_w(px(220.0))
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded(px(radius::SM))
                        .bg(p.wash_subtle())
                        .when(!t.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_none()
                                    .font_role(Role::Ui)
                                    .weight(weight::MEDIUM)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(2).solid())
                                    .child(t),
                            )
                        })
                        .when(!w.is_empty(), |el| {
                            el.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_role(Role::Prose)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(3).solid())
                                    .child(w),
                            )
                        })
                        .into_any_element();
                    items.push(HeadItem::Token(chip));
                }
            }
            preview::Part::Plot { rows, .. } => {
                for (row_name, cells) in rows.iter().take(2) {
                    let Some((col, text)) = cells.first() else {
                        continue;
                    };
                    let val = collapse_inline(text, 60);
                    if val.is_empty() {
                        continue;
                    }
                    let key = if row_name.is_empty() {
                        col.as_str()
                    } else {
                        row_name.as_str()
                    };
                    let val_el = div()
                        .min_w_0()
                        .truncate()
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(2).solid())
                        .child(val)
                        .into_any_element();
                    items.push(HeadItem::Token(head_kv_chip(key, val_el, theme)));
                }
                if rows.len() > 2 {
                    items.push(HeadItem::Token(head_count_token(rows.len() - 2, theme)));
                }
            }
            preview::Part::Pictures(pics) => {
                let loaded: Vec<&preview::Pic> =
                    pics.iter().filter(|pic| pic.path.is_some()).collect();
                if !loaded.is_empty() {
                    let mut strip = div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0));
                    for pic in loaded.iter().take(3) {
                        if let Some(path) = &pic.path {
                            strip = strip.child(head_thumb(
                                path.clone(),
                                pic.ratio.unwrap_or(1.0),
                                theme,
                            ));
                        }
                    }
                    if loaded.len() > 3 {
                        strip = strip.child(head_count_token(loaded.len() - 3, theme));
                    }
                    items.push(HeadItem::Token(strip.into_any_element()));
                }
            }
            preview::Part::Custom(custom) => {
                if let Some(plan) = &custom.plan {
                    for val in plan.root.values().into_iter().take(4) {
                        if let Some(el) = head_custom_value(val, &custom.ratios, theme) {
                            items.push(HeadItem::Token(head_kv_chip(&val.name, el, theme)));
                        }
                    }
                }
            }
            preview::Part::Entries { .. } => {}
        }
    }
    if items.is_empty() {
        return None;
    }
    let single = items.len() == 1;
    let strip = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .children(items.into_iter().map(|item| {
            match item {
                HeadItem::Prose { text, alpha } => div()
                    .when(single, |el| el.flex_1().min_w_0())
                    .when(!single, |el| el.flex_shrink(1.0).min_w(px(120.0)))
                    .truncate()
                    .font_role(Role::Prose)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .when_some(alpha, |el, a| el.opacity(a))
                    .child(text)
                    .into_any_element(),
                HeadItem::Token(el) => el,
            }
        }));
    Some(strip)
}

fn head_kv_chip(name: &str, value: AnyElement, theme: &Theme) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    let label = collapse_inline(name, 24);
    div()
        .flex_none()
        .max_w(px(220.0))
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(radius::SM))
        .bg(p.wash_subtle())
        .when(!label.is_empty(), |el| {
            el.child(
                div()
                    .flex_none()
                    .font_role(Role::Index)
                    .type_px(s.caption - 1.0, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(label),
            )
        })
        .child(value)
        .into_any_element()
}

fn head_inline_value(value: &preview::Value, theme: &Theme) -> Option<AnyElement> {
    let (p, s) = (theme.palette, theme.scale);
    match value {
        preview::Value::Text(words) => {
            let text = collapse_inline(words, 80);
            (!text.is_empty()).then(|| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(text)
                    .into_any_element()
            })
        }
        preview::Value::Seal(on) => {
            let (mask, strength) = if *on {
                (SandMask::MarkSquare, 0.85)
            } else {
                (SandMask::MarkSquareHollow, 0.5)
            };
            Some(
                svg()
                    .path(mask.shared_path())
                    .size(px(10.0))
                    .flex_none()
                    .text_color(p.sand_on(p.ink(2), p.page).alpha(strength))
                    .into_any_element(),
            )
        }
        preview::Value::Swatch(color) => Some(
            div()
                .size(px(10.0))
                .flex_none()
                .rounded(px(2.0))
                .bg(color.solid())
                .border(px(surface::HAIRLINE))
                .border_color(p.ink(1).alpha(0.2))
                .into_any_element(),
        ),
        preview::Value::Entries(names) => {
            let joined = collapse_inline(&names.join("、"), 80);
            (!joined.is_empty()).then(|| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(joined)
                    .into_any_element()
            })
        }
        preview::Value::Picture(pic) => pic
            .path
            .as_ref()
            .map(|path| head_thumb(path.clone(), pic.ratio.unwrap_or(1.0), theme)),
    }
}

fn head_custom_value(
    val: &dr_view_module_look::plan::PValue,
    ratios: &BTreeMap<String, f32>,
    theme: &Theme,
) -> Option<AnyElement> {
    let (p, s) = (theme.palette, theme.scale);
    let plain = |text: String, tabular: bool| {
        div()
            .min_w_0()
            .truncate()
            .font_role(if tabular { Role::Index } else { Role::Ui })
            .when(tabular, |el| el.tabular_nums())
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(2).solid())
            .child(text)
            .into_any_element()
    };
    match &val.content {
        CustomContent::Words(words) => {
            let text = collapse_inline(words, 80);
            (!text.is_empty()).then(|| plain(text, false))
        }
        CustomContent::Count(n) => Some(plain(n.to_string(), true)),
        CustomContent::Dots { filled, of } => Some(plain(format!("{filled}/{of}"), true)),
        CustomContent::Toggle(on) => head_inline_value(&preview::Value::Seal(*on), theme),
        CustomContent::Choices(list) => {
            let text = collapse_inline(&list.join(" · "), 80);
            (!text.is_empty()).then(|| plain(text, false))
        }
        CustomContent::Entries(list) => {
            let joined: String = list
                .iter()
                .map(|e| e.title.as_str())
                .collect::<Vec<_>>()
                .join("、");
            let text = collapse_inline(&joined, 80);
            (!text.is_empty()).then(|| plain(text, false))
        }
        CustomContent::Image(pic) => pic.path.as_ref().map(|path| {
            let ratio = pic
                .id
                .as_ref()
                .and_then(|id| ratios.get(id))
                .copied()
                .unwrap_or(1.0);
            head_thumb(path.clone(), ratio, theme)
        }),
        CustomContent::Mark(_) | CustomContent::Missing => None,
    }
}

fn head_thumb(path: std::path::PathBuf, ratio: f32, theme: &Theme) -> AnyElement {
    let h = 20.0;
    let w = (h * ratio.max(0.25)).clamp(16.0, 36.0);
    img(path)
        .flex_none()
        .h(px(h))
        .w(px(w))
        .rounded(px(3.0))
        .object_fit(ObjectFit::Cover)
        .border(px(surface::HAIRLINE))
        .border_color(theme.palette.hairline())
        .into_any_element()
}

fn head_count_token(extra: usize, theme: &Theme) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .flex_none()
        .font_role(Role::Index)
        .tabular_nums()
        .type_px(s.caption - 1.0, s.line_caption)
        .text_color(p.ink(4).solid())
        .child(format!("+{extra}"))
        .into_any_element()
}

fn collapse_inline(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for word in text.split_whitespace() {
        if !out.is_empty() {
            if count >= max_chars {
                break;
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= max_chars {
                break;
            }
            out.push(ch);
            count += 1;
        }
        if count >= max_chars {
            break;
        }
    }
    out
}

fn prose_excerpt(paragraphs: &[(u8, String)], max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for (_, para) in paragraphs {
        let remain = max_chars.saturating_sub(count);
        if remain == 0 {
            break;
        }
        let piece = collapse_inline(para, remain);
        if piece.is_empty() {
            continue;
        }
        if !out.is_empty() {
            if count >= max_chars {
                break;
            }
            out.push(' ');
            count += 1;
        }
        let take = max_chars.saturating_sub(count);
        for ch in piece.chars().take(take) {
            out.push(ch);
            count += 1;
        }
    }
    out
}

/// A card's title line: the entry's mark and its whole name, wrapping
/// (2026-12-04, the left column's small tiles: a long name is never cut).
fn title_line(
    key: &str,
    id: &str,
    title: &SharedString,
    level_badge: Option<(SharedString, Option<dr_ui::tokens::Rgb>)>,
    marks: &Marks<'_>,
    theme: &Theme,
) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .flex()
        .flex_row()
        .items_start()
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
            div()
                .flex_none()
                .mt(px(((s.line_body - MARK) / 2.0).max(0.0)))
                .child(marks.mark(SharedString::from(key.to_owned()).into(), id, MARK)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(dr_ui::text::wrapped(title.clone())),
        )
        .when_some(level_badge, |el, (label, color)| {
            el.child(
                div()
                    .flex_none()
                    .mt(px(1.0))
                    .child(level_pill(label, color, theme)),
            )
        })
}

/// The hairline between a card's title line and its preview.
fn rule(theme: &Theme) -> Div {
    div()
        .flex_none()
        .h(px(dr_ui::tokens::surface::HAIRLINE))
        .mx(px(TITLE_PAD.1))
        .bg(theme.palette.hairline())
}
