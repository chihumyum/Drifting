//! Relations in the prose (RL, `kernel-v5.md` §19 「指针停在名字上」「就地建
//! 关系」; the chosen prototype is 第 3 版 of `relations-proto.html`).
//!
//! - **Lines.** While a link's hover card is open, every pair of entries
//!   named on screen that a relation joins is drawn: an arc from name to
//!   name in the dry underline's brush (`paint`), the relations' names on it
//!   in a blank between two rows (`·` between several, a small arrow after a
//!   directed one pointing at the end it points to), a dry stroke under each
//!   joined name. Where the lines go is [`geom`]'s. They are worked out
//!   again every frame from what the editor painted, so scrolling moves
//!   them and a name scrolled out of view loses its lines; the card going
//!   takes them. Only entry links count: links to files do not.
//! - **The card's last row 「建关系」** opens the composer: the card goes, and
//!   a bar sits at the bottom of what the editor shows (not scrolling with
//!   the text): this entry, the direction, the other entry (a click on a
//!   name in the prose, every other name outlined meanwhile, or the @ field
//!   searching every live entry of the book), the relation's name (a row of
//!   the names already used above the bar: one click reuses it, the one
//!   chosen lit; a name never used makes a new relation), 取消 and 建立.
//!   A name already used fixes the direction (symmetric: the button does
//!   nothing; directed: it only swaps which entry is on the left); a new one
//!   steps →, ←, ↔. 建立 runs `relation_row.create_pair` (RD's placement
//!   rules; an existing pair writes nothing), one undo step in the book, and
//!   the host is told the row ([`AssistEvent::RelationPlaced`]) to show it
//!   in the right column. The lines of this entry stay a moment after.
//!   Esc or 取消 leaves.
//! - **A rail row pointed at** ([`RelationFocus`]): the right column's
//!   relations card says which row the pointer rests on; the prose draws
//!   that row's pairs the same way.

pub mod geom;
mod paint;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dr_model::shared::normalize_relation_type_name;
use dr_model::v3::RelationDirection;
use dr_text::autolink::LinkTarget;
use dr_ui::components::menu::{float_shadow, slab_edge};
use dr_ui::components::{Align, Button, IconButton, Layer, Place, scroll_y};
use dr_ui::fonts::{Role, weight};
use dr_ui::glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone};
use dr_ui::input::{FieldEvent, TextField};
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled as _;
use dr_ui::theme::Theme;
use dr_ui::tokens::{Rgb, radius, surface};
use dr_workspace::Actor;
use dr_workspace::commands::v3::relations::{CreatePair, Definition, PairIn};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, Global, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, deferred, div, point,
    px, size,
};

pub use geom::{Curve, Label, Name};

use super::{Assist, AssistEvent};
use crate::entity_links::EntrySearch;

/// How long a new relation's lines stay after 建立 (the prototype's 2.6 s).
pub const LINGER: Duration = Duration::from_millis(2600);
/// The composer's width, and its gap above the bottom of the view.
const BAR_WIDTH: f32 = 600.0;
const BAR_GAP: f32 = 14.0;
/// The room of the page's tools at the column's bottom-right corner
/// (dr-shell's `corner`): the bar stands above them where it would reach
/// into it.
const CORNER: (f32, f32) = (232.0, 44.0);
/// Rows of the @ field's list.
const MAX_CANDIDATES: usize = 6;

/// The words of the relation layer, from the host (dr-editor has no
/// locale); the Chinese ones until a host sets them.
#[derive(Clone, Debug)]
pub struct RelationLabels {
    /// The card's row and nothing else: 「建关系」.
    pub create: SharedString,
    /// 「建立」.
    pub confirm: SharedString,
    /// 「取消」.
    pub cancel: SharedString,
    /// The direction button's name for assistive tools: 「方向」.
    pub direction: SharedString,
    /// The @ field's name: 「另一个条目」.
    pub other_entry: SharedString,
    /// The relation name field's name: 「关系」.
    pub relation: SharedString,
    /// The chosen entry's ×: 「换一个」.
    pub change: SharedString,
    /// The card's row under 「建关系」: the entry's own 「自动链接」
    /// (`kernel-v5.md` §16).
    pub auto_link: SharedString,
}

impl Default for RelationLabels {
    fn default() -> Self {
        RelationLabels {
            create: "建关系".into(),
            confirm: "建立".into(),
            cancel: "取消".into(),
            direction: "方向".into(),
            other_entry: "另一个条目".into(),
            relation: "关系".into(),
            change: "换一个".into(),
            auto_link: "自动链接".into(),
        }
    }
}

/// The right column's relation row the pointer rests on (`kernel-v5.md`
/// §19 「指针停在一行上」): the prose draws that row's pairs. The rail sets
/// it with [`RelationFocus::point`]; every editor of the window follows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelationFocus {
    pub row: Option<String>,
}

impl Global for RelationFocus {}

impl RelationFocus {
    /// The row pointed at now (`None`: none).
    pub fn point(row: Option<String>, cx: &mut App) {
        if cx.try_global::<RelationFocus>().map(|f| &f.row) != Some(&row) {
            cx.set_global(RelationFocus { row });
        }
    }

    pub fn row(cx: &App) -> Option<String> {
        cx.try_global::<RelationFocus>().and_then(|f| f.row.clone())
    }
}

/// One relation of the book as the composer offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct RelationKind {
    pub id: String,
    pub name: String,
    pub normalized: String,
    pub symmetric: bool,
}

/// A live entry the @ field finds.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryInfo {
    pub id: String,
    pub title: String,
    /// Its template's name, after the title in the list.
    pub kind: String,
    /// Its template's colour, for its mark.
    pub color: Option<Rgb>,
}

/// What the book says about relations, read once after each change.
#[derive(Debug, Default)]
pub struct Index {
    /// Oldest first.
    pub kinds: Vec<RelationKind>,
    /// Unordered pair of live entries → the relations between them.
    pairs: HashMap<(String, String), Vec<Label>>,
    /// Row id → its pairs of live entries and their label.
    rows: HashMap<String, HashMap<(String, String), Vec<Label>>>,
    /// Live entries, in the book's order.
    pub entries: Vec<EntryInfo>,
    search: EntrySearch,
}

impl Index {
    fn read(ws: &dr_workspace::Workspace, book: &str) -> Option<Index> {
        crate::v3::read(ws, book, |v| {
            let templates = v.templates_map();
            let mut live: HashMap<String, EntryInfo> = HashMap::new();
            let mut entries = Vec::new();
            let mut searchable = Vec::new();
            let headers = v.entry_headers_with(&templates);
            for e in v.entries() {
                if !dr_model::v3::is_entry_live(&e.id, &headers) {
                    continue;
                }
                let t = e.effective_template(&templates);
                let info = EntryInfo {
                    id: e.id.to_string(),
                    title: e.title.clone(),
                    kind: t.map(|t| t.name.clone()).unwrap_or_default(),
                    color: t.and_then(|t| t.color.as_deref()).and_then(hex),
                };
                searchable.push((info.id.clone(), info.title.clone(), e.aliases(&templates)));
                live.insert(info.id.clone(), info.clone());
                entries.push(info);
            }
            let mut types = v.relation_types();
            types.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
            let kinds: Vec<RelationKind> = types
                .iter()
                .map(|t| RelationKind {
                    id: t.id.to_string(),
                    name: t.name.clone(),
                    normalized: t.normalized_name.clone(),
                    symmetric: t.direction == RelationDirection::Symmetric,
                })
                .collect();
            let rows = v.relations();
            let mut index = Index {
                kinds,
                entries,
                search: EntrySearch::new(searchable),
                ..Index::default()
            };
            for t in &types {
                let symmetric = t.direction == RelationDirection::Symmetric;
                for row in rows.iter().filter(|r| r.relation_type == t.id) {
                    let mut of_row: HashMap<(String, String), Vec<Label>> = HashMap::new();
                    for (l, r) in row.pairs() {
                        let (l, r) = (l.to_string(), r.to_string());
                        if l == r || !live.contains_key(&l) || !live.contains_key(&r) {
                            continue;
                        }
                        let label = Label {
                            name: t.name.clone(),
                            to: (!symmetric).then(|| r.clone()),
                        };
                        let key = geom::pair_key(&l, &r);
                        for list in [
                            index.pairs.entry(key.clone()).or_default(),
                            of_row.entry(key).or_default(),
                        ] {
                            if !list.contains(&label) {
                                list.push(label.clone());
                            }
                        }
                    }
                    index.rows.insert(row.id.to_string(), of_row);
                }
            }
            index
        })
        .ok()
    }

    pub fn entry(&self, id: &str) -> Option<&EntryInfo> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The relation called `name` (as names are compared), if there is one.
    pub fn kind_named(&self, name: &str) -> Option<&RelationKind> {
        let n = normalize_relation_type_name(name);
        (!n.is_empty())
            .then(|| self.kinds.iter().find(|k| k.normalized == n))
            .flatten()
    }
}

fn hex(s: &str) -> Option<Rgb> {
    let h = s.trim_start_matches('#');
    (h.len() == 6)
        .then(|| u32::from_str_radix(h, 16).ok().map(Rgb::hex))
        .flatten()
}

/// Which way a new pair goes: this entry → the other, the other → this
/// entry, or both ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    To,
    From,
    Both,
}

impl Dir {
    pub fn glyph(self) -> &'static str {
        match self {
            Dir::To => "→",
            Dir::From => "←",
            Dir::Both => "↔",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Dir::To => Icon::ArrowForward,
            Dir::From => Icon::ArrowBack,
            Dir::Both => Icon::BothWays,
        }
    }
}

/// The composer while it is open.
pub(crate) struct Compose {
    src: String,
    src_at: Option<(usize, SharedString)>,
    dst: Option<String>,
    dst_at: Option<(usize, SharedString)>,
    name: String,
    dir: Dir,
    query: String,
    at_field: Entity<TextField>,
    name_field: Entity<TextField>,
    busy: bool,
    _subs: Vec<Subscription>,
}

/// The composer as tests and the debug bridge read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposeState {
    pub src: String,
    pub dst: Option<String>,
    pub name: String,
    pub dir: Dir,
    /// Whether the direction button does anything.
    pub dir_locked: bool,
    /// The @ field's list: entry ids.
    pub candidates: Vec<String>,
    /// The row of used names above the bar, and which is lit.
    pub names: Vec<(String, bool)>,
    pub ready: bool,
}

/// A line as it was drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnLine {
    pub a: Name,
    pub b: Name,
    pub labels: Vec<Label>,
    pub curve: Curve,
    /// Where the names on it sit (their middle).
    pub label_at: (f32, f32),
}

/// What the relation layer drew last frame (for tests).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub lines: Vec<DrawnLine>,
    /// Names with a dry stroke under them.
    pub joined: Vec<Name>,
    /// Names outlined to be picked (while composing).
    pub picks: Vec<Name>,
    /// The dashed line to the chosen other entry.
    pub pending: Option<(Name, Name)>,
    /// The blanks between rows the names were placed on.
    pub blanks: Vec<f32>,
}

/// The relation layer of one editor (held by its [`Assist`]).
pub(crate) struct Relate {
    labels: RelationLabels,
    index: Option<Rc<Index>>,
    compose: Option<Compose>,
    /// After 建立: this entry's lines, at this occurrence, a moment longer.
    linger: Option<(String, Option<(usize, SharedString)>)>,
    linger_task: Option<Task<()>>,
    /// The editor's bounds (its wrap), recorded each frame.
    pub(super) viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The page a flow body scrolls in: what of the body shows.
    page: Option<ScrollHandle>,
    page_draws_lines: bool,
    strokes: Rc<RefCell<paint::Strokes>>,
    drawn: Option<Drawn>,
    /// The card's side, fixed when it opened: (link, above).
    card_side: Option<((usize, SharedString), bool)>,
    /// How many times the book was read (for tests).
    pub reads: usize,
    _focus: Option<Subscription>,
}

impl Relate {
    pub(super) fn new() -> Relate {
        Relate {
            labels: RelationLabels::default(),
            index: None,
            compose: None,
            linger: None,
            linger_task: None,
            viewport: Rc::new(Cell::new(None)),
            page: None,
            page_draws_lines: false,
            strokes: Rc::default(),
            drawn: None,
            card_side: None,
            reads: 0,
            _focus: None,
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.index = None;
    }

    pub(super) fn composing(&self) -> bool {
        self.compose.is_some()
    }

    pub(super) fn card_closed(&mut self) {
        self.card_side = None;
    }
}

/// The box of a name painted over `boxes` (its widest row).
fn main_box(boxes: &[Bounds<Pixels>]) -> Option<Bounds<Pixels>> {
    boxes.iter().copied().max_by(|a, b| {
        a.size
            .width
            .partial_cmp(&b.size.width)
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

fn shows(view: &Bounds<Pixels>, r: &Bounds<Pixels>) -> bool {
    r.top() >= view.top() - px(2.)
        && r.bottom() <= view.bottom() + px(2.)
        && r.right() > view.left()
        && r.left() < view.right()
}

fn intersect(a: Bounds<Pixels>, b: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let l = a.left().max(b.left());
    let t = a.top().max(b.top());
    let r = a.right().min(b.right());
    let bo = a.bottom().min(b.bottom());
    (r > l && bo > t).then(|| Bounds::from_corners(point(l, t), point(r, bo)))
}

/// What is to be drawn: whose lines, joined where.
enum Focus {
    /// The lines of `entry` (at that occurrence when it is on screen).
    Entry(String, Option<(usize, SharedString)>),
    /// The pairs of one row.
    Row(String),
}

impl Assist {
    /// Sets the relation layer's words.
    pub fn set_relation_labels(&mut self, labels: RelationLabels) {
        self.relate.labels = labels;
    }

    /// The card's row 「建关系」.
    pub(super) fn relate_label(&self) -> SharedString {
        self.relate.labels.create.clone()
    }

    /// The card's last row: 「自动链接」.
    pub(super) fn auto_link_label(&self) -> SharedString {
        self.relate.labels.auto_link.clone()
    }

    /// The page a flow body scrolls in, so the lines and the composer keep
    /// to what of the body shows.
    pub fn set_page(&mut self, page: Option<ScrollHandle>) {
        self.relate.page = page;
    }

    /// Entry pages draw shared hover lines above their bodies. The composer
    /// stays with the editor where it was opened.
    pub fn set_page_relation_layer(&mut self) {
        self.relate.page_draws_lines = true;
    }

    /// Follows the right column's pointed row.
    pub(super) fn watch_relation_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.relate._focus =
            Some(cx.observe_global_in::<RelationFocus>(window, |_, _, cx| cx.notify()));
    }

    fn relation_index(&mut self) -> Option<Rc<Index>> {
        if self.relate.index.is_none() {
            let ws = self.ws.as_ref()?;
            self.relate.reads += 1;
            self.relate.index = Index::read(ws, &self.book).map(Rc::new);
        }
        self.relate.index.clone()
    }

    /// What the layer drew last frame.
    pub fn relation_drawn(&self) -> Option<&Drawn> {
        self.relate.drawn.as_ref()
    }

    /// What is visible of this editor (window coordinates), by the last
    /// frame.
    fn relation_view(&self) -> Option<Bounds<Pixels>> {
        let own = self.relate.viewport.get()?;
        match &self.relate.page {
            Some(page) => intersect(own, page.bounds()),
            None => Some(own),
        }
    }

    /// The linked entry names painted on screen in the last frame.
    fn screen_names(&self, view: &Bounds<Pixels>, index: &Index, cx: &App) -> Vec<Name> {
        let painted = self.editor.read(cx).painted_group("links");
        painted
            .into_iter()
            // `l…` are entity links; `f…` links to files, which never count.
            .filter(|d| d.key.id.starts_with('l'))
            .filter_map(|d| {
                let rect = main_box(&d.boxes)?;
                if !shows(view, &rect) {
                    return None;
                }
                let target: LinkTarget = self.link_target(d.chapter, &d.key.id, cx)?;
                if target.kind != dr_model::kind::EntityKind::Entry
                    || index.entry(&target.id).is_none()
                {
                    return None;
                }
                Some(Name {
                    entry: target.id,
                    chapter: d.chapter,
                    id: d.key.id.clone(),
                    rect,
                })
            })
            .collect()
    }

    fn screen_rows(&self, view: &Bounds<Pixels>, cx: &App) -> Vec<Bounds<Pixels>> {
        self.editor
            .read(cx)
            .painted_rows()
            .into_iter()
            .filter(|r| r.bottom() > view.top() && r.top() < view.bottom())
            .collect()
    }

    fn card_focus(&self) -> Option<Focus> {
        let card = self.card.as_ref()?;
        (card.facts.target.kind == dr_model::kind::EntityKind::Entry).then(|| {
            Focus::Entry(
                card.facts.target.id.clone(),
                Some((card.chapter, card.id.clone())),
            )
        })
    }

    fn linger_focus(&self) -> Option<Focus> {
        let (entry, at) = self.relate.linger.as_ref()?;
        Some(Focus::Entry(entry.clone(), at.clone()))
    }

    /// What is drawn now: the composer's entry, the open card's, the one
    /// lingering after 建立, or a rail row.
    fn relation_focus(&self, cx: &App) -> Option<Focus> {
        if let Some(c) = &self.compose_ref() {
            return Some(Focus::Entry(c.src.clone(), c.src_at.clone()));
        }
        self.card_focus()
            .or_else(|| self.linger_focus())
            .or_else(|| RelationFocus::row(cx).map(Focus::Row))
    }

    fn compose_ref(&self) -> Option<&Compose> {
        self.relate.compose.as_ref()
    }

    /// Works out this frame's lines (from the last frame's paint).
    fn draw_relations(&mut self, cx: &App) -> Option<(Drawn, Bounds<Pixels>)> {
        let focus = self.relation_focus(cx)?;
        let view = self.relation_view()?;
        let index = self.relate.index.clone()?;
        let names = self.screen_names(&view, &index, cx);
        let blanks = geom::blanks(&self.screen_rows(&view, cx));
        let focus_ix = find_occurrence(&names, &focus);
        let mut drawn = draw_lines(&names, blanks, &index, &focus, focus_ix, view)?;
        let mut picks = Vec::new();
        let mut pending = None;
        if let Some(c) = &self.relate.compose {
            let src = focus_ix.map(|ix| names[ix].clone());
            if let Some(src) = &src
                && !drawn.joined.contains(src)
            {
                drawn.joined.push(src.clone());
            }
            picks = names
                .iter()
                .filter(|n| src.as_ref() != Some(*n))
                .cloned()
                .collect();
            if let (Some(src), Some(dst)) = (&src, &c.dst) {
                let at = c
                    .dst_at
                    .as_ref()
                    .and_then(|(ch, id)| {
                        names
                            .iter()
                            .find(|n| n.chapter == *ch && &n.id == id && &n.entry == dst)
                    })
                    .or_else(|| {
                        let of: Vec<&Name> = names.iter().filter(|n| &n.entry == dst).collect();
                        of.into_iter().min_by(|a, b| {
                            let d = |n: &Name| {
                                let (x, y) = (
                                    n.rect.center().x - src.rect.center().x,
                                    n.rect.center().y - src.rect.center().y,
                                );
                                f32::from(x).hypot(f32::from(y) * 1.4)
                            };
                            d(a).total_cmp(&d(b))
                        })
                    });
                pending = at.map(|d| (src.clone(), d.clone()));
            }
        }
        drawn.picks = picks;
        drawn.pending = pending;
        Some((drawn, view))
    }

    /// The card's side: above when more of its lines go down. Fixed when
    /// the card first shows its lines.
    pub(super) fn card_goes_above(&mut self) -> bool {
        let Some(card) = &self.card else {
            return false;
        };
        let key = (card.chapter, card.id.clone());
        if let Some((k, above)) = &self.relate.card_side
            && *k == key
        {
            return *above;
        }
        if self.relate.page_draws_lines {
            // The page has all the visible names and will settle this card.
            return false;
        }
        let Some(above) =
            self.relate.drawn.as_ref().and_then(|drawn| {
                card_above(drawn, |name| name.chapter == key.0 && name.id == key.1)
            })
        else {
            return false;
        };
        self.relate.card_side = Some((key, above));
        above
    }

    // ----- the composer --------------------------------------------------------------

    /// The open card's 「建关系」: the card goes and the composer opens for
    /// its entry.
    pub fn start_relation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card.clone() else {
            return;
        };
        if card.facts.target.kind != dr_model::kind::EntityKind::Entry {
            return;
        }
        self.close_card();
        self.open_compose(
            card.facts.target.id.clone(),
            Some((card.chapter, card.id)),
            window,
            cx,
        );
    }

    /// Opens the composer for `entry` (at that occurrence).
    pub fn open_compose(
        &mut self,
        entry: String,
        at: Option<(usize, SharedString)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.relate.linger = None;
        self.relate.linger_task = None;
        self.relation_index();
        let at_field = cx.new(|cx| TextField::new("dr-editor-relation-at", window, cx).bare());
        let name_field = cx
            .new(|cx| TextField::new("dr-editor-relation-name", window, cx).icon(Icon::KnotLinks));
        let subs = vec![
            cx.subscribe_in(
                &at_field,
                window,
                |a, _, e: &FieldEvent, window, cx| match e {
                    FieldEvent::Changed(text) => a.relation_query_changed(text.clone(), cx),
                    FieldEvent::Submitted(_) => {
                        if let Some(first) = a
                            .compose_state()
                            .and_then(|s| s.candidates.into_iter().next())
                        {
                            a.relation_pick(&first, None, cx);
                        }
                    }
                    FieldEvent::Cancelled => a.close_compose(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &name_field,
                window,
                |a, _, e: &FieldEvent, window, cx| match e {
                    FieldEvent::Changed(text) => a.relation_name_changed(text.clone(), cx),
                    FieldEvent::Submitted(_) => {
                        a.relation_commit(window, cx);
                    }
                    FieldEvent::Cancelled => a.close_compose(window, cx),
                    _ => {}
                },
            ),
        ];
        self.relate.compose = Some(Compose {
            src: entry,
            src_at: at,
            dst: None,
            dst_at: None,
            name: String::new(),
            dir: Dir::To,
            query: String::new(),
            at_field,
            name_field,
            busy: false,
            _subs: subs,
        });
        cx.notify();
    }

    /// Esc, 取消: the composer goes; the keyboard back to the prose.
    pub fn close_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.relate.compose.take().is_some() {
            let focus = gpui::Focusable::focus_handle(self.editor.read(cx), cx);
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(super) fn drop_compose(&mut self) {
        self.relate.compose = None;
    }

    /// The composer's state.
    pub fn compose_state(&mut self) -> Option<ComposeState> {
        // Asked in every frame: the book is read only for a composer.
        self.relate.compose.as_ref()?;
        let index = self.relation_index().unwrap_or_default();
        let c = self.relate.compose.as_ref()?;
        let kind = index.kind_named(&c.name);
        let q = c.name.trim().to_lowercase();
        let exact = kind.is_some();
        let names = index
            .kinds
            .iter()
            .filter(|k| exact || q.is_empty() || k.name.to_lowercase().contains(&q))
            .map(|k| (k.name.clone(), kind.is_some_and(|m| m.id == k.id)))
            .collect();
        let candidates = if c.dst.is_some() {
            Vec::new()
        } else {
            candidates(&index, &c.src, &c.query)
        };
        Some(ComposeState {
            src: c.src.clone(),
            dst: c.dst.clone(),
            name: c.name.clone(),
            dir: c.dir,
            dir_locked: kind.is_some_and(|k| k.symmetric),
            candidates,
            names,
            ready: c.dst.is_some() && !c.name.trim().is_empty() && !c.busy,
        })
    }

    /// Picks `entry` as the other end (a click on its name, or its row in
    /// the @ field's list). This entry itself is never picked.
    pub fn relation_pick(
        &mut self,
        entry: &str,
        at: Option<(usize, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.relate.compose.as_mut() else {
            return;
        };
        if c.src == entry {
            return;
        }
        c.dst = Some(entry.to_owned());
        c.dst_at = at;
        cx.notify();
    }

    /// The chosen entry's ×: back to the @ field.
    pub fn relation_unpick(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.relate.compose.as_mut() {
            c.dst = None;
            c.dst_at = None;
            c.query.clear();
            let field = c.at_field.clone();
            field.update(cx, |f, cx| f.set_text("", cx));
            cx.notify();
        }
    }

    /// Types `text` into the @ field.
    pub fn set_relation_query(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(c) = self.relate.compose.as_ref() else {
            return;
        };
        let field = c.at_field.clone();
        field.update(cx, |f, cx| f.set_text(text, cx));
        self.relation_query_changed(text.to_owned(), cx);
    }

    fn relation_query_changed(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(c) = self.relate.compose.as_mut() {
            c.query = text.trim().to_owned();
            cx.notify();
        }
    }

    /// Types `text` into the relation name field.
    pub fn set_relation_name(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(c) = self.relate.compose.as_ref() else {
            return;
        };
        let field = c.name_field.clone();
        field.update(cx, |f, cx| f.set_text(text, cx));
        self.relation_name_changed(text.to_owned(), cx);
    }

    fn relation_name_changed(&mut self, text: String, cx: &mut Context<Self>) {
        let index = self.relation_index().unwrap_or_default();
        if let Some(c) = self.relate.compose.as_mut() {
            c.name = text.trim().to_owned();
            // A used name fixes the direction.
            match index.kind_named(&c.name) {
                Some(k) if k.symmetric => c.dir = Dir::Both,
                Some(_) if c.dir == Dir::Both => c.dir = Dir::To,
                _ => {}
            }
            cx.notify();
        }
    }

    /// The direction button: a used directed name swaps the ends; a new
    /// name steps →, ←, ↔; a used symmetric name stays.
    pub fn relation_flip(&mut self, cx: &mut Context<Self>) {
        let index = self.relation_index().unwrap_or_default();
        let Some(c) = self.relate.compose.as_mut() else {
            return;
        };
        c.dir = match (index.kind_named(&c.name), c.dir) {
            (Some(k), _) if k.symmetric => Dir::Both,
            (Some(_), Dir::To) => Dir::From,
            (Some(_), _) => Dir::To,
            (None, Dir::To) => Dir::From,
            (None, Dir::From) => Dir::Both,
            (None, Dir::Both) => Dir::To,
        };
        cx.notify();
    }

    /// 建立: the pair is written through `relation_row.create_pair`; the
    /// host is told the row. Whether anything was placed.
    pub fn relation_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(state) = self.compose_state().filter(|s| s.ready) else {
            return false;
        };
        let index = self.relation_index().unwrap_or_default();
        let (left, right) = match state.dir {
            Dir::From => (state.dst.clone().expect("ready"), state.src.clone()),
            _ => (state.src.clone(), state.dst.clone().expect("ready")),
        };
        let (relation_type, new_type) = match index.kind_named(&state.name) {
            Some(k) => (Some(k.id.clone()), None),
            None => (
                None,
                Some(Definition {
                    name: state.name.clone(),
                    description: Default::default(),
                    direction: if state.dir == Dir::Both {
                        RelationDirection::Symmetric
                    } else {
                        RelationDirection::Directed
                    },
                }),
            ),
        };
        let Some(ws) = self.ws.as_ref() else {
            return false;
        };
        let placed = ws.run::<CreatePair>(
            &Actor::User,
            PairIn {
                book: self.book.clone(),
                left,
                right,
                relation_type,
                new_type,
            },
        );
        let placed = match placed {
            Ok(p) => p,
            Err(e) => {
                log::warn!("relation_row.create_pair: {e}");
                cx.emit(AssistEvent::RelationNotPlaced);
                return false;
            }
        };
        let (src, src_at) = self
            .relate
            .compose
            .as_ref()
            .map(|c| (c.src.clone(), c.src_at.clone()))
            .expect("composing");
        self.close_compose(window, cx);
        self.relate.index = None;
        self.relate.linger = Some((src, src_at));
        self.relate.linger_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            this.update(cx, |a, cx| {
                a.relate.linger = None;
                cx.notify();
            })
            .ok();
        }));
        cx.emit(AssistEvent::RelationPlaced {
            row: placed.output.id,
        });
        cx.notify();
        true
    }

    // ----- drawing --------------------------------------------------------------------

    /// The lines, their names, the outlined names and the composer, onto
    /// the assist's overlay root.
    pub(super) fn relation_overlay(
        &mut self,
        mut root: gpui::Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        if self.relation_focus(cx).is_some() {
            self.relation_index();
        }
        let drawn = self.draw_relations(cx);
        let Some((drawn, view)) = drawn else {
            self.relate.drawn = None;
            if !self.relate.strokes.borrow().is_empty() {
                self.relate.strokes.borrow_mut().clear(window);
            }
            return self.compose_bar(root, window, cx);
        };
        if self.relate.page_draws_lines && !self.relate.composing() {
            self.relate.drawn = Some(drawn);
            return root;
        }
        let mut layer = painted_layer(
            &drawn,
            view,
            self.assist_origin.get(),
            self.relate.strokes.clone(),
            window,
            cx,
        );
        let p = Theme::of(window, cx).palette;
        let rel = |x: f32, y: f32| (px(x) - view.left(), px(y) - view.top());
        // While composing: every other name outlined, to be clicked.
        if self.relate.compose.is_some() {
            let index = self.relate.index.clone().unwrap_or_default();
            let hair = p.hairline();
            let accent = p.accent.solid();
            let chosen = drawn.pending.as_ref().map(|(_, d)| d.clone());
            for (ix, n) in drawn.picks.iter().enumerate() {
                let (x, y) = rel(f32::from(n.rect.left()), f32::from(n.rect.top()));
                let title: SharedString = index
                    .entry(&n.entry)
                    .map(|e| e.title.clone())
                    .unwrap_or_default()
                    .into();
                let this = cx.entity();
                let (entry, at) = (n.entry.clone(), (n.chapter, n.id.clone()));
                let lit = chosen.as_ref() == Some(n);
                layer = layer.child(
                    div()
                        .id(("dr-editor-relation-pick", ix))
                        .debug_selector(move || format!("dr-editor-relation-pick-{ix}"))
                        .absolute()
                        .left(x - px(1.))
                        .top(y - px(1.))
                        .w(n.rect.size.width + px(2.))
                        .h(n.rect.size.height + px(2.))
                        .rounded(px(radius::MD))
                        .border(px(surface::HAIRLINE))
                        .border_color(if lit { accent } else { hair })
                        .hover(move |s| s.border_color(accent))
                        .cursor_pointer()
                        .role(gpui::Role::Button)
                        .aria_label(title)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |a, cx| a.relation_pick(&entry, Some(at.clone()), cx));
                        }),
                );
            }
        }
        root = root.child(deferred(layer).with_priority(1));
        self.relate.drawn = Some(drawn);
        self.compose_bar(root, window, cx)
    }

    /// The composer docked at the bottom of what the editor shows.
    fn compose_bar(
        &mut self,
        root: gpui::Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(state) = self.compose_state() else {
            return root;
        };
        let Some(view) = self.relation_view() else {
            return root;
        };
        let index = self.relate.index.clone().unwrap_or_default();
        let (at_field, name_field) = {
            let c = self.relate.compose.as_ref().expect("composing");
            (c.at_field.clone(), c.name_field.clone())
        };
        let labels = self.relate.labels.clone();
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let this = cx.entity();
        let mark = |id: &str, key: &str| {
            let color = index.entry(id).and_then(|e| e.color);
            let m = KindMark::new(
                SharedString::from(format!("dr-editor-relation-mark-{key}-{id}")),
                sand::Kind::Category,
            );
            match color {
                Some(c) => m.color(c),
                None => m,
            }
        };
        let title = |id: &str| -> SharedString {
            index
                .entry(id)
                .map(|e| e.title.clone())
                .unwrap_or_default()
                .into()
        };
        let chip = |id: &str, key: &str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.))
                .h(px(26.))
                .px(px(9.))
                .rounded_full()
                .bg(p.page.solid())
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(1).solid())
                .child(mark(id, key))
                .child(title(id))
        };
        // The list of the @ field, above everything.
        let mut list = scroll_y("dr-editor-relation-candidates")
            .debug_selector(|| "dr-editor-relation-candidates".into())
            .flex()
            .flex_col()
            .max_h(px(124.));
        for (ix, id) in state.candidates.iter().enumerate() {
            let entry = id.clone();
            let this = this.clone();
            let kind: SharedString = index
                .entry(id)
                .map(|e| e.kind.clone())
                .unwrap_or_default()
                .into();
            list = list.child(
                div()
                    .id(("dr-editor-relation-candidate", ix))
                    .debug_selector(move || format!("dr-editor-relation-candidate-{ix}"))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(28.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(radius::MENU_ROW))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(2).solid())
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.wash_hover()).text_color(p.ink(1).solid()))
                    .role(gpui::Role::Button)
                    .aria_label(title(id))
                    .child(mark(id, "row"))
                    .child(div().flex_1().min_w_0().truncate().child(title(id)))
                    .child(
                        div()
                            .flex_none()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(4).solid())
                            .child(kind),
                    )
                    .on_click(move |_, _, cx| {
                        this.update(cx, |a, cx| a.relation_pick(&entry, None, cx));
                    }),
            );
        }
        // The names already used.
        let mut kinds = div().flex().flex_row().flex_wrap().gap(px(4.));
        for (ix, (name, on)) in state.names.iter().enumerate() {
            let dir_icon = index
                .kind_named(name)
                .map(|k| if k.symmetric { Dir::Both } else { Dir::To })
                .unwrap_or(Dir::To)
                .icon();
            let picked = name.clone();
            let this = this.clone();
            let on = *on;
            let ring = p.ink(3).solid();
            kinds = kinds.child(
                div()
                    .id(("dr-editor-relation-kind", ix))
                    .h(px(24.))
                    .px(px(9.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .bg(p.page.solid())
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(if on { p.ink(1) } else { p.ink(2) }.solid())
                    .when(on, |d| d.border(px(surface::HAIRLINE)).border_color(ring))
                    .when(!on, |d| {
                        d.hover(move |s| {
                            s.text_color(p.ink(1).solid())
                                .border(px(surface::HAIRLINE))
                                .border_color(p.hairline())
                        })
                    })
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(SharedString::from(name.clone()))
                    .child(SharedString::from(name.clone()))
                    .child(div().ml(px(4.)).flex().items_center().child(sand::icon(
                        dir_icon,
                        12.0,
                        p.ink(4).solid(),
                    )))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |a, cx| a.set_relation_name(&picked, cx));
                    }),
            );
        }
        // The other entry: chosen, or the @ field.
        let other: AnyElement = match &state.dst {
            Some(dst) => {
                let this = this.clone();
                chip(dst, "dst")
                    .child(
                        div()
                            .id("dr-editor-relation-unpick")
                            .flex()
                            .cursor_pointer()
                            .role(gpui::Role::Button)
                            .aria_label(labels.change.clone())
                            .child(sand::icon(Icon::Close, 12., p.ink(4).solid()))
                            .on_click(move |_, _, cx| {
                                this.update(cx, |a, cx| a.relation_unpick(cx))
                            }),
                    )
                    .into_any_element()
            }
            None => {
                let focused =
                    gpui::Focusable::focus_handle(at_field.read(cx), cx).is_focused(window);
                glass::glass_box(
                    "dr-editor-relation-at-box",
                    GlassKind::Rest,
                    Mode::default(),
                    focused,
                    Spec::new(Tone::Clear, radius::SM).filled(p.page),
                    window,
                    cx,
                )
                .flex_1()
                .min_w_0()
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(radius::SM))
                .bg(p.page.solid())
                .role(gpui::Role::Group)
                .aria_label(labels.other_entry.clone())
                .child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(4).solid())
                        .child("@"),
                )
                .child(div().flex_1().min_w_0().child(at_field.clone()))
                .into_any_element()
            }
        };
        let flip = this.clone();
        let cancel = this.clone();
        let commit = this.clone();
        let line = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(chip(&state.src, "src"))
            .child(
                div()
                    .id("dr-editor-relation-direction")
                    .flex_none()
                    .role(gpui::Role::Group)
                    .aria_label(labels.direction.clone())
                    .child(
                        IconButton::new("dr-editor-relation-dir", state.dir.icon())
                            .label(labels.direction.clone())
                            .disabled(state.dir_locked)
                            .on_click(move |_, _, cx| flip.update(cx, |a, cx| a.relation_flip(cx))),
                    ),
            )
            .child(div().flex_1().min_w_0().flex().child(other))
            .child(
                div()
                    .id("dr-editor-relation-name-group")
                    .flex_1()
                    .min_w_0()
                    .role(gpui::Role::Group)
                    .aria_label(labels.relation.clone())
                    .child(name_field),
            )
            .child(
                Button::new("dr-editor-relation-cancel", labels.cancel.clone())
                    .text()
                    .on_click(move |_, window, cx| {
                        cancel.update(cx, |a, cx| a.close_compose(window, cx))
                    }),
            )
            .child(
                Button::new("dr-editor-relation-confirm", labels.confirm.clone())
                    .primary()
                    .disabled(!state.ready)
                    .on_click(move |_, window, cx| {
                        commit.update(cx, |a, cx| {
                            a.relation_commit(window, cx);
                        })
                    }),
            );
        let width = BAR_WIDTH.min(f32::from(view.size.width) - 24.0).max(240.0);
        let beside = (f32::from(view.size.width) - width) / 2.0;
        let gap = if beside < CORNER.0 && !dr_ui::touch::is_phone(cx) {
            BAR_GAP + CORNER.1
        } else {
            BAR_GAP
        };
        let bar = glass::surface(
            Ground::flat(p.desk),
            div()
                .id("dr-editor-relation-bar")
                .debug_selector(|| "dr-editor-relation-bar".into())
                .occlude()
                .w(px(width))
                .relative()
                .rounded(px(radius::SHEET))
                .shadow(float_shadow(p))
                .px(px(10.))
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(slab_edge(p, radius::SHEET))
                .when(!state.candidates.is_empty(), |d| d.child(list))
                .when(!state.names.is_empty(), |d| d.child(kinds))
                .child(line),
        );
        let bottom = Bounds::new(
            point(view.left(), view.bottom()),
            size(view.size.width, px(0.)),
        );
        root.child(dr_ui::components::float(
            Place::Above {
                rect: bottom,
                align: Align::Center,
                gap,
            },
            Layer::Popover,
            bar,
        ))
    }
}

fn card_above(drawn: &Drawn, anchor: impl Fn(&Name) -> bool) -> Option<bool> {
    let mut names = Vec::<Name>::new();
    let mut index = |name: &Name| {
        if let Some(i) = names.iter().position(|n| *n == *name) {
            return i;
        }
        names.push(name.clone());
        names.len() - 1
    };
    let edges: Vec<_> = drawn
        .lines
        .iter()
        .map(|line| geom::Edge {
            a: index(&line.a),
            b: index(&line.b),
            labels: line.labels.clone(),
        })
        .collect();
    let me = names.iter().position(anchor)?;
    Some(geom::card_above(&names, &edges, me))
}

fn find_occurrence(names: &[Name], focus: &Focus) -> Option<usize> {
    let Focus::Entry(entry, at) = focus else {
        return None;
    };
    at.as_ref()
        .and_then(|(chapter, id)| {
            names
                .iter()
                .position(|n| n.chapter == *chapter && &n.id == id && &n.entry == entry)
        })
        .or_else(|| names.iter().position(|n| &n.entry == entry))
}

fn draw_lines(
    names: &[Name],
    blanks: Vec<f32>,
    index: &Index,
    focus: &Focus,
    focus_ix: Option<usize>,
    view: Bounds<Pixels>,
) -> Option<Drawn> {
    let pairs = match focus {
        Focus::Entry(..) => &index.pairs,
        Focus::Row(row) => index.rows.get(row)?,
    };
    let center = view.center();
    let anchors = geom::anchors(names, focus_ix, (f32::from(center.x), f32::from(center.y)));
    let edges = geom::edges(names, &anchors, pairs);
    let curves: Vec<Curve> = edges
        .iter()
        .map(|e| geom::curve(&names[e.a].rect, &names[e.b].rect))
        .collect();
    let widths: Vec<f32> = edges.iter().map(|e| geom::label_width(&e.labels)).collect();
    let at = geom::place_labels(&curves, &widths, &blanks);
    let mut drawn = Drawn {
        blanks,
        ..Drawn::default()
    };
    for ((edge, curve), label_at) in edges.iter().zip(curves).zip(at) {
        let (a, b) = (&names[edge.a], &names[edge.b]);
        for name in [a, b] {
            if !drawn.joined.contains(name) {
                drawn.joined.push(name.clone());
            }
        }
        drawn.lines.push(DrawnLine {
            a: a.clone(),
            b: b.clone(),
            labels: edge.labels.clone(),
            curve,
            label_at,
        });
    }
    Some(drawn)
}

fn painted_layer(
    drawn: &Drawn,
    view: Bounds<Pixels>,
    origin: Point<Pixels>,
    strokes: Rc<RefCell<paint::Strokes>>,
    window: &mut Window,
    cx: &App,
) -> gpui::Div {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let dark = if p.dark { 0.72 } else { 1.0 };
    let ink = p.sand_on(p.ink(2), p.page).to_u8();
    let mut scene = paint::Scene::default();
    for line in &drawn.lines {
        scene.paths.push((
            paint::Path::Arc(line.curve),
            paint::LINE_BREADTH,
            0.7 * dark * p.pigment,
        ));
    }
    for n in &drawn.joined {
        let y = f32::from(n.rect.bottom()) - 1.0;
        scene.paths.push((
            paint::Path::Straight(
                (f32::from(n.rect.left()) - 1.0, y),
                (f32::from(n.rect.right()) + 1.0, y),
            ),
            paint::NAME_BREADTH,
            0.55 * dark * p.pigment,
        ));
    }
    scene.dashed = drawn
        .pending
        .as_ref()
        .map(|(a, b)| geom::curve(&a.rect, &b.rect));
    let dash = p.accent.alpha(0.9);
    let (vx, vy) = (view.left(), view.top());
    let rel = |x: f32, y: f32| (px(x) - vx, px(y) - vy);
    let mut layer = div()
        .absolute()
        .left(vx - origin.x)
        .top(vy - origin.y)
        .w(view.size.width)
        .h(view.size.height)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| strokes.borrow_mut().paint(&scene, ink, dash, window, cx),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
    // The relations' names, on their lines.
    let label_ink = p.ink(1).solid();
    let arrow_ink = p.ink(2).solid();
    let sep_ink = p.ink(4).solid();
    let halo = p.page.alpha(0.88);
    for (ix, line) in drawn.lines.iter().enumerate() {
        let (x, y) = rel(line.label_at.0, line.label_at.1);
        let mut label = div()
            .flex()
            .flex_row()
            .items_center()
            .min_h(px(14.))
            .px(px(3.))
            .rounded_full()
            .bg(halo)
            .font_role(Role::Ui)
            .type_px(s.micro, s.line_micro)
            .weight(weight::MEDIUM)
            .text_color(label_ink)
            .whitespace_nowrap();
        for (i, l) in line.labels.iter().enumerate() {
            if i > 0 {
                label = label.child(div().mx(px(2.)).text_color(sep_ink).child("·"));
            }
            label = label.child(SharedString::from(l.name.clone()));
            if let Some(to) = &l.to {
                let target = if &line.a.entry == to {
                    &line.a
                } else {
                    &line.b
                };
                let c = target.rect.center();
                let angle =
                    (f32::from(c.y) - line.label_at.1).atan2(f32::from(c.x) - line.label_at.0);
                label = label.child(
                    sand::icon(Icon::ArrowForward, 10., arrow_ink)
                        .ml(px(2.))
                        .with_transformation(gpui::Transformation::rotate(gpui::radians(angle))),
                );
            }
        }
        layer = layer.child(
            div()
                .id(("dr-editor-relation-label", ix))
                .debug_selector(move || format!("dr-editor-relation-label-{ix}"))
                .absolute()
                .left(x - px(200.))
                .top(y - px(7.))
                .w(px(400.))
                .h(px(14.))
                .flex()
                .justify_center()
                .child(label),
        );
    }
    layer
}

/// Paints the same relation lines over the bodies of one entry page.
#[derive(Default)]
pub struct PageRelations {
    strokes: Rc<RefCell<paint::Strokes>>,
    drawn: Option<Drawn>,
}

impl PageRelations {
    pub fn drawn(&self) -> Option<&Drawn> {
        self.drawn.as_ref()
    }

    pub fn render(
        &mut self,
        assists: &[Entity<Assist>],
        view: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.drawn = self.draw(assists, view, window, cx);
        let Some(drawn) = &self.drawn else {
            if !self.strokes.borrow().is_empty() {
                self.strokes.borrow_mut().clear(window);
            }
            return None;
        };
        let layer = painted_layer(drawn, view, view.origin, self.strokes.clone(), window, cx);
        Some(deferred(layer).with_priority(1).into_any_element())
    }

    fn draw(
        &self,
        assists: &[Entity<Assist>],
        view: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Drawn> {
        let bodies: Vec<_> = assists.iter().map(|assist| assist.read(cx)).collect();
        if bodies.iter().any(|body| body.relate.composing()) {
            return None;
        }
        let local_focus = |read: fn(&Assist) -> Option<Focus>| {
            bodies
                .iter()
                .enumerate()
                .find_map(|(i, body)| read(body).map(|focus| (Some(i), focus)))
        };
        let (owner, focus) = local_focus(Assist::card_focus)
            .or_else(|| local_focus(Assist::linger_focus))
            .or_else(|| RelationFocus::row(cx).map(|row| (None, Focus::Row(row))))?;
        let index = owner
            .and_then(|i| bodies[i].relate.index.as_ref())
            .or_else(|| bodies.iter().find_map(|body| body.relate.index.as_ref()))?;
        let mut names = Vec::new();
        let mut rows = Vec::new();
        let mut at = None;
        for (i, body) in bodies.into_iter().enumerate() {
            let Some(body_view) = body.relation_view().and_then(|b| intersect(b, view)) else {
                continue;
            };
            let body_names = body.screen_names(&body_view, index, cx);
            if owner == Some(i) {
                at = find_occurrence(&body_names, &focus).map(|ix| ix + names.len());
            }
            names.extend(body_names);
            rows.extend(body.screen_rows(&body_view, cx));
        }
        let drawn = draw_lines(&names, geom::blanks(&rows), index, &focus, at, view)?;
        if let Some((owner, at)) = owner.zip(at) {
            let assist = &assists[owner];
            let body = assist.read(cx);
            let name = &names[at];
            if body.relate.card_side.is_none()
                && body
                    .card
                    .as_ref()
                    .is_some_and(|card| card.chapter == name.chapter && card.id == name.id)
                && let Some(above) = card_above(&drawn, |anchor| anchor == name)
            {
                let assist = assist.downgrade();
                let key = (name.chapter, name.id.clone());
                window.defer(cx, move |_, cx| {
                    assist
                        .update(cx, |body, cx| {
                            if body
                                .card
                                .as_ref()
                                .is_some_and(|card| card.chapter == key.0 && card.id == key.1)
                                && body.relate.card_side.is_none()
                            {
                                body.relate.card_side = Some((key, above));
                                cx.notify();
                            }
                        })
                        .ok();
                });
            }
        }
        Some(drawn)
    }
}

/// The @ field searches every other live entry once the author types.
fn candidates(index: &Index, src: &str, query: &str) -> Vec<String> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let eligible = index
        .entries
        .iter()
        .filter(|e| e.id != src)
        .map(|e| e.id.as_str());
    index
        .search
        .search(query, eligible)
        .into_iter()
        .take(MAX_CANDIDATES)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        let e = |id: &str, title: &str| EntryInfo {
            id: id.into(),
            title: title.into(),
            kind: "人物".into(),
            color: None,
        };
        Index {
            kinds: vec![RelationKind {
                id: "k1".into(),
                name: "Enemy".into(),
                normalized: normalize_relation_type_name("Enemy"),
                symmetric: true,
            }],
            search: EntrySearch::new([
                ("aq".into(), "阿Q".into(), vec![]),
                ("xd".into(), "小D".into(), vec!["挑水人".into()]),
                ("xn".into(), "小尼姑".into(), vec![]),
            ]),
            entries: vec![
                e("aq", "阿Q"),
                e("xd", "小D"),
                e("xn", "小尼姑"),
                e("wh", "王胡"),
            ],
            ..Index::default()
        }
    }

    #[test]
    fn the_at_field_finds_live_entries_but_not_this_one() {
        let i = index();
        assert_eq!(candidates(&i, "aq", "小"), ["xn", "xd"]);
        assert!(candidates(&i, "aq", "").is_empty());
        assert!(candidates(&i, "xd", "小D").is_empty());
        assert_eq!(candidates(&i, "aq", "xng"), ["xn"]);
        assert_eq!(candidates(&i, "aq", "挑水人"), ["xd"]);
        assert_eq!(candidates(&i, "aq", "tsr"), ["xd"]);
    }

    #[test]
    fn names_are_compared_as_the_book_compares_them() {
        let i = index();
        assert_eq!(i.kind_named(" enemy ").map(|k| k.id.as_str()), Some("k1"));
        assert!(i.kind_named("").is_none());
        assert!(i.kind_named("Friend").is_none());
    }

    #[gpui::test]
    fn composer_return_waits_for_committed_input_and_complete_endpoints(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{EntityInputHandler, Focusable};
        use serde_json::json;

        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let ws = dr_workspace::Workspace::open_dir(dir.path(), "relations-keyboard").unwrap();
        let call =
            |command, input| ws.call(&Actor::User, command, input).unwrap()["output"].clone();
        let book = call("project.create", json!({"name":"试写"}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let person = |name| {
            dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-character", name, None)["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let source = person("林间客");
        let _another = person("谭水");
        let target = person("唐山");
        call(
            "module.set_field",
            json!({"book":book,"entry":target,"module":"mod-fields",
            "field":"aliases","value":["青梧客"]}),
        );
        let chapter =
            dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-chapter", "试写", None);
        let doc = format!("body:{}/mod-prose", chapter["id"].as_str().unwrap());
        let (view, vcx) = cx.add_window_view(|window, cx| {
            crate::ChapterEditor::open(ws.clone(), &book, &doc, Default::default(), window, cx)
                .unwrap()
        });
        vcx.update(|_, cx| cx.bind_keys(dr_ui::input::bindings()));
        let assist = view.read_with(vcx, |v, _| v.assist().clone());
        let (at, name) = vcx.update(|window, cx| {
            window.activate_window();
            assist.update(cx, |a, cx| {
                a.open_compose(source.clone(), None, window, cx);
                let d = a.compose_ref().unwrap();
                (d.at_field.clone(), d.name_field.clone())
            })
        });
        let focus = |field: &Entity<TextField>, vcx: &mut gpui::VisualTestContext| {
            vcx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
        };
        let mark = |field: &Entity<TextField>, vcx: &mut gpui::VisualTestContext| {
            vcx.update(|window, cx| {
                field.update(cx, |f, cx| {
                    f.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx);
                    assert!(f.is_composing());
                })
            });
            vcx.simulate_keystrokes("enter");
            assert!(field.read_with(vcx, |f, _| f.is_composing()));
            vcx.update(|window, cx| {
                field.update(cx, |f, cx| f.replace_text_in_range(None, "", window, cx))
            });
        };
        let state = |vcx: &mut gpui::VisualTestContext| {
            assist.update(vcx, |a, _| a.compose_state().unwrap())
        };
        focus(&at, vcx);
        assist.update(vcx, |a, cx| a.set_relation_query("no match", cx));
        vcx.simulate_keystrokes("enter");
        assert_eq!(state(vcx).dst, None);
        assist.update(vcx, |a, cx| a.set_relation_query("qwk", cx));
        assert_eq!(state(vcx).candidates.first(), Some(&target));
        mark(&at, vcx);
        assert_eq!(state(vcx).dst, None);
        // An incomplete pair with a name is still not ready to write.
        focus(&name, vcx);
        assist.update(vcx, |a, cx| a.set_relation_name("同乡", cx));
        vcx.simulate_keystrokes("enter");
        assert!(!state(vcx).ready);
        assert!(
            call("relation_type.list", json!({"book":book}))
                .as_array()
                .unwrap()
                .is_empty()
        );
        focus(&at, vcx);
        assist.update(vcx, |a, cx| {
            a.set_relation_name("", cx);
            a.set_relation_query("ts", cx);
        });
        let candidates = state(vcx).candidates;
        assert_eq!(candidates.len(), 2);
        vcx.simulate_keystrokes("enter");
        assert_eq!(state(vcx).dst, candidates.first().cloned());
        focus(&name, vcx);
        vcx.simulate_keystrokes("enter");
        assert!(!state(vcx).ready);
        assist.update(vcx, |a, cx| a.set_relation_name("同乡", cx));
        mark(&name, vcx);
        assert!(state(vcx).ready);
        vcx.simulate_keystrokes("enter");
        assert!(assist.update(vcx, |a, _| a.compose_state()).is_none());
        let relations = call("relation_type.list", json!({"book":book}));
        assert_eq!(relations[0]["rows"][0]["left"], json!([source]));
        assert_eq!(relations[0]["rows"][0]["right"], json!([candidates[0]]));
    }
}
