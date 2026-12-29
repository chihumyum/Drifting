//! V3 bottom panel. V2.2 continues to use `BottomTimeline` unchanged.
mod interaction;
pub mod minimap;
pub mod model;
mod phone;
mod render;
mod write;
pub use dr_shell::v3::EntryDrag;
pub use interaction::PinEdit;
pub use phone::{Run, Sheet};

use dr_i18n::keys;
use dr_model::v3::TimelineCard;
use dr_shell::{
    Workspace,
    book::Book,
    nav::{Open, Target},
    pages::{self, BottomHost, BottomPanel, PageViewHost},
    t,
    workspace::FillPlace,
};
use dr_ui::input::field::{FieldEvent, TextField};
use dr_workspace::{Workspace as Library, WritePreconditions, commands::v3::types::TimelineView};
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone)]
enum MenuOf {
    Views,
    NewViewMenu,
    ViewActions,
    NewViewFromLanes,
    Entries(String),
    Pin(String),
    Bind(String),
    /// The phone's plus: which lane an entry goes on, a new lane, a pin.
    Place,
    /// The phone's: one layer of the ruler, by its name.
    Layer(usize),
}
struct Popup {
    of: MenuOf,
    at: Point<Pixels>,
    scroll: ScrollHandle,
}
impl Popup {
    fn new(of: MenuOf, at: Point<Pixels>) -> Self {
        Self {
            of,
            at,
            scroll: ScrollHandle::new(),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum EditKind {
    View { new: bool },
    PinLabel,
    PinColor,
    RulerLayer(usize),
}
pub(super) struct EditStart {
    id: String,
    kind: EditKind,
    text: String,
    placeholder: Option<SharedString>,
    fallback_layer: usize,
    fallback_at: Option<f64>,
}
impl EditStart {
    pub(super) fn new(id: String, kind: EditKind, text: String) -> Self {
        Self {
            id,
            kind,
            text,
            placeholder: None,
            fallback_layer: 0,
            fallback_at: None,
        }
    }
    pub(super) fn placeholder(mut self, text: SharedString) -> Self {
        self.placeholder = Some(text);
        self
    }
    pub(super) fn fallback(mut self, layer: usize, at: f64) -> Self {
        self.fallback_layer = layer;
        self.fallback_at = Some(at);
        self
    }
}
struct Editing {
    id: String,
    kind: EditKind,
    field: Entity<TextField>,
    /// Target layer and position for a brand-new pin before it arrives in the snapshot.
    fallback_layer: usize,
    fallback_at: Option<f64>,
    /// The guard of the snapshot this draft was started from.
    guard: WritePreconditions,
    failed: bool,
    _sub: Subscription,
}

/// A view as it is drawn.
struct Drawn {
    /// The book's, its pins and placements where they are drawn.
    view: TimelineView,
    /// The placements with the lanes they are on.
    cards: Vec<TimelineCard<String>>,
    /// The cards that made way for one the book does not have there yet.
    displaced: std::collections::BTreeSet<String>,
}

/// How the cards stood when they were last drawn ([`Timeline::arrange`]).
#[derive(Default)]
struct Arranged {
    view: String,
    cards: u64,
    times: u64,
}

pub struct Timeline {
    ws: WeakEntity<Workspace>,
    lib: Option<Library>,
    book: Rc<Book>,
    selected: Option<String>,
    scroll: ScrollHandle,
    v_scroll: ScrollHandle,
    rail_scroll: ScrollHandle,
    /// The bar's scale and the filled panel's (`W9Bottom`): each pinched on
    /// its own.
    bar: model::Scale,
    filled_scale: model::Scale,
    /// The bottom panel fills, and how far it has grown (read each frame).
    filled: bool,
    fill_t: f32,
    /// Active interface density (read from `Theme` each frame).
    density: dr_ui::tokens::Density,
    kept_for: Option<String>,
    popup: Option<Popup>,
    editing: Option<Editing>,
    submitting: Option<Editing>,
    latest_edit: Option<EntityId>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    lane_rows: Rc<RefCell<Vec<(String, f32, f32)>>>,
    writer: Option<futures::channel::mpsc::UnboundedSender<write::Job>>,
    pending: std::collections::BTreeMap<String, interaction::Pending>,
    pending_pins: std::collections::BTreeMap<String, interaction::PendingPin>,
    /// The views as they are drawn ([`Self::view`]): those pins and cards
    /// where the hand put them, and the cards of a lane apart.
    redrawn: Vec<Drawn>,
    /// Counts what was put down, so it is drawn in that order.
    put_down: u64,
    resize: Option<interaction::Resizing>,
    /// Where the card dragged over the lanes would land.
    dropping: Option<model::Moved>,
    arranged: Arranged,
    clip_drag: Option<interaction::ClipSpringDrag>,
    pin_drag_x: Option<f32>,
    /// The lane-name column's width in the bar and in the filled panel,
    /// dragged by its right edge (2026-12-06), kept with the zoom.
    bar_rail: f32,
    fill_rail: f32,
    /// The lane-name column's edge in the hand.
    rail_resize: Option<interaction::RailResizing>,
    /// A lane's lower edge in the hand.
    lane_resize: Option<interaction::LaneResizing>,
    /// The empty place on the ruler the pointer is over, where a click puts
    /// a pin: its layer and the pointer's x in the window.
    pin_spot: Option<(usize, Pixels)>,
    /// Where the pins were last drawn, in the window.
    pin_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Explicit minimum ruler layer count per view id (persisted in book memory
    /// so empty layers survive reopen).
    ruler_layers: std::collections::BTreeMap<String, usize>,
    /// Whether the header minimap is currently shown (persisted in book memory,
    /// default on).
    show_minimap: bool,
    /// Last laid-out bounds of the header minimap (`v3-timeline-minimap`).
    minimap_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Active drag of the header minimap's floating viewport box.
    minimap_drag: Option<minimap::MinimapDrag>,
    /// Last laid-out `(scroll_w, scroll_max_x, v_h, v_max_y)` observed after
    /// prepaint so first layout, resizes, and zooms sync the header minimap.
    last_viewport: Rc<Cell<(f32, f32, f32, f32)>>,
    /// Drawn for a phone (`phone`), with scales and a memory of its own.
    phone: bool,
    /// The phone's timeline as last laid out.
    sheet: Option<phone::Sheet>,
    /// What a held finger has.
    held: Option<phone::Held>,
    /// The finger that panned the sheet is up; what still comes is its
    /// coasting.
    coasting: bool,
    /// A lane was asked for on a phone: the view it goes on, and how many
    /// it had. It is scrolled to once it is there.
    lane_due: Option<(String, usize)>,
}

pub fn init(cx: &mut App) {
    pages::add_v3_bottom_panel(cx, |host, _, cx| {
        let timeline = cx.new(|_| Timeline::new(host));
        timeline.update(cx, |t, cx| t.refresh(host, cx));
        let weak = timeline.downgrade();
        let refresh = weak.clone();
        Some(
            BottomPanel::new(timeline)
                .min_height(move |cx| {
                    let density = cx
                        .try_global::<dr_ui::theme::ThemeSettings>()
                        .map_or(dr_ui::tokens::Density::Standard, |s| s.density);
                    weak.upgrade()
                        .map_or(180.0, |t| t.read(cx).min_height_for(density))
                })
                .on_refresh(move |host, cx| {
                    refresh.update(cx, |t, cx| t.refresh(host, cx)).ok();
                }),
        )
    });
}

impl Timeline {
    pub fn new(host: &BottomHost) -> Self {
        Self {
            ws: host.workspace.clone(),
            lib: host.library.clone(),
            book: host.book.clone(),
            selected: None,
            scroll: ScrollHandle::new(),
            v_scroll: ScrollHandle::new(),
            rail_scroll: ScrollHandle::new(),
            bar: model::BAR,
            filled_scale: model::FILLED,
            filled: false,
            fill_t: 0.0,
            density: dr_ui::tokens::Density::Standard,
            kept_for: None,
            popup: None,
            editing: None,
            submitting: None,
            latest_edit: None,
            bounds: Rc::default(),
            lane_rows: Rc::default(),
            writer: None,
            pending: Default::default(),
            pending_pins: Default::default(),
            redrawn: Vec::new(),
            put_down: 0,
            resize: None,
            dropping: None,
            arranged: Arranged::default(),
            clip_drag: None,
            pin_drag_x: None,
            bar_rail: model::RAIL,
            fill_rail: model::FILLED_RAIL,
            rail_resize: None,
            lane_resize: None,
            pin_spot: None,
            pin_bounds: Rc::default(),
            ruler_layers: std::collections::BTreeMap::new(),
            show_minimap: true,
            minimap_bounds: Rc::default(),
            minimap_drag: None,
            last_viewport: Rc::new(Cell::new((0.0, 0.0, 0.0, 0.0))),
            phone: false,
            sheet: None,
            held: None,
            coasting: false,
            lane_due: None,
        }
    }
    pub fn refresh(&mut self, host: &BottomHost, cx: &mut Context<Self>) {
        if self.book.id != host.book.id {
            self.selected = None;
            self.kept_for = None;
            self.editing = None;
            self.submitting = None;
            self.latest_edit = None;
            self.popup = None;
            self.clip_drag = None;
            self.dropping = None;
            self.pin_drag_x = None;
            self.rail_resize = None;
            self.lane_resize = None;
            self.pin_spot = None;
            self.ruler_layers.clear();
            self.show_minimap = !self.phone;
            self.minimap_drag = None;
            self.held = None;
        }
        self.book = host.book.clone();
        self.reconcile_pending();
        // The shell may itself be borrowed while delivering on_refresh.
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| this.read_memory(cx)).ok();
        })
        .detach();
        cx.notify();
    }
    fn reconcile_pending(&mut self) {
        let Some(book) = self.book.v3() else {
            self.pending.clear();
            self.pending_pins.clear();
            self.redrawn.clear();
            return;
        };
        self.pending_pins.retain(|id, p| {
            let there = book
                .timeline_views
                .iter()
                .find(|v| v.id == p.view && v.deleted_at.is_none())
                .and_then(|v| v.pins.iter().find(|pin| &pin.id == id));
            there.is_some_and(|pin| *pin != p.pin) && !(p.settled && book.revision != p.base)
        });
        self.pending.retain(|entry, p| {
            if !book.entry(entry).is_some_and(|e| e.deleted_at.is_none()) {
                return false;
            }
            let Some(view) = book
                .timeline_views
                .iter()
                .find(|v| v.id == p.view && v.deleted_at.is_none())
            else {
                return false;
            };
            if p.moved
                .lane
                .as_ref()
                .is_some_and(|lane| !view.lanes.iter().any(|l| l == lane))
            {
                return false;
            }
            let still_detached = p.moved.detach_from.as_ref().is_none_or(|old_host| {
                !book
                    .memberships
                    .iter()
                    .any(|m| &m.host == old_host && &m.member == entry)
            });
            let arrived = view
                .placements
                .iter()
                .any(|x| &x.entry == entry && x.at == p.lands && x.span == p.moved.span)
                && p.moved.lane.as_ref().is_none_or(|lane| {
                    book.memberships
                        .iter()
                        .any(|m| &m.host == lane && &m.member == entry)
                })
                && still_detached;
            !arrived && !(p.settled && book.revision != p.base)
        });
        self.redraw_views();
    }
    /// Drawn for a phone, or not: each starts from its own scales.
    fn follow_phone(&mut self, cx: &App) {
        let phone = dr_ui::touch::is_phone(cx);
        if phone != self.phone {
            self.phone = phone;
            self.bar = self.first_of(false);
            self.filled_scale = self.first_of(true);
            self.show_minimap = !phone;
            self.sheet = None;
            self.held = None;
        }
    }
    /// Where the book keeps how the timeline was left. The phone's is not
    /// the desktop's: their scales start from different ones.
    fn memory_key(&self) -> &'static str {
        if self.phone {
            "timeline-v3-phone"
        } else {
            "timeline-v3"
        }
    }
    fn read_memory(&mut self, cx: &mut Context<Self>) {
        self.follow_phone(cx);
        // This is a different memory key from v2.2's axis and synthetic lanes.
        if let Some(ws) = self.ws.upgrade() {
            let ws = ws.read(cx);
            if ws.book_memory_ready() && self.kept_for.as_deref() != Some(self.book.id.as_str()) {
                if let Some(v) = ws.book_memory(self.memory_key()) {
                    self.selected = v["view"].as_str().map(str::to_owned);
                    let kept = |key: &str, of: f32| v[key].as_f64().map_or(of, |f| of * f as f32);
                    let (bar, filled) = (self.first_of(false), self.first_of(true));
                    self.bar = model::Scale {
                        step: kept("zoom", bar.step),
                        band: kept("zoomY", bar.band),
                    }
                    .clamped();
                    self.filled_scale = model::Scale {
                        step: kept("fillZoom", filled.step),
                        band: kept("fillZoomY", filled.band),
                    }
                    .clamped();
                    let rail = |key: &str, of: f32| {
                        v[key]
                            .as_f64()
                            .map_or(of, |w| (w as f32).clamp(model::RAIL_MIN, model::RAIL_MAX))
                    };
                    self.bar_rail = rail("rail", model::RAIL);
                    self.fill_rail = rail("fillRail", model::FILLED_RAIL);
                    if let Some(map) = v["rulerLayers"].as_object() {
                        self.ruler_layers = map
                            .iter()
                            .filter_map(|(k, v)| {
                                v.as_u64()
                                    .map(|n| (k.clone(), (n as usize).clamp(1, MAX_RULER_LAYERS)))
                            })
                            .collect();
                    }
                    self.show_minimap = v["minimap"].as_bool().unwrap_or(!self.phone);
                    self.scroll.set_offset(point(
                        px(-v["scroll"].as_f64().unwrap_or(0.0).max(0.0) as f32),
                        px(0.0),
                    ));
                }
                self.kept_for = Some(self.book.id.clone());
            }
        }
        cx.notify();
    }
    /// The view in front as it is drawn: its pins and cards where the
    /// author's hand put them, the cards of a lane apart.
    pub fn view(&self) -> Option<&TimelineView> {
        let views = &self.book.v3()?.timeline_views;
        let view = self
            .selected
            .as_ref()
            .and_then(|id| views.iter().find(|v| &v.id == id && v.deleted_at.is_none()))
            .or_else(|| views.iter().find(|v| v.deleted_at.is_none()))?;
        Some(
            self.redrawn
                .iter()
                .find(|drawn| drawn.view.id == view.id)
                .map_or(view, |drawn| &drawn.view),
        )
    }
    /// Live entries living in the active view's bound level that are currently
    /// hidden from this view.
    pub fn hidden_lane_count(&self) -> usize {
        let (Some(book), Some(view)) = (self.book.v3(), self.view()) else {
            return 0;
        };
        let Some(level) = view.level.as_deref().and_then(|id| book.levels.get(id)) else {
            return 0;
        };
        view.hidden_lanes
            .iter()
            .filter(|id| level.children.iter().any(|child| child == *id))
            .count()
    }
    /// The lanes of the view in front, their cards where they are drawn:
    /// apart, with what the hand did that the book does not have yet, and
    /// the edge of a card in the hand where it is.
    pub fn lanes(&self) -> Vec<model::Lane> {
        self.lanes_with(
            self.resize
                .as_ref()
                .map(interaction::Resizing::moved)
                .as_ref(),
        )
    }
    /// [`Self::lanes`] while a card is dragged over them: it stands where it
    /// would land, and the others have made way for it.
    pub(super) fn drawn_lanes(&self) -> Vec<model::Lane> {
        match &self.dropping {
            Some(moved) => self.lanes_with(Some(moved)),
            None => self.lanes(),
        }
    }
    fn lanes_with(&self, moved: Option<&model::Moved>) -> Vec<model::Lane> {
        let (Some(book), Some(view)) = (self.book.v3(), self.view()) else {
            return Vec::new();
        };
        let mut cards = self.cards(book, view);
        if let Some(moved) = moved {
            let hung = || model::hung_on(book, view, &moved.entry);
            model::put_down(&mut cards, moved, hung);
        }
        model::lanes_of(book, view, &cards)
    }
    /// How often the cards were arranged anew, `lanes` being how they are
    /// drawn now: they slide to a new arrangement ([`glide`]), and stay
    /// under the hand while they only follow it. A card another lands on or
    /// leaves is one that makes way or comes back; the numbers they rest at
    /// change once something is put down, or in the book.
    ///
    /// [`glide`]: dr_ui::components::reorder::glide
    pub(super) fn arrange(&mut self, lanes: &[model::Lane]) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let Some(view) = self.view() else {
            return self.arranged.times;
        };
        let rest: std::collections::BTreeMap<&str, f64> = view
            .placements
            .iter()
            .map(|p| (p.entry.as_str(), p.at))
            .collect();
        let mut hash = DefaultHasher::new();
        let hand = self.dropping.as_ref();
        hand.map(|moved| (&moved.entry, &moved.lane))
            .hash(&mut hash);
        for lane in lanes {
            lane.id.hash(&mut hash);
            for clip in &lane.clips {
                let at = rest.get(clip.entry.as_str()).copied();
                let wanted = hand
                    .filter(|moved| moved.entry == clip.entry)
                    .map(|moved| moved.at)
                    .or(at);
                (&clip.entry, at.map(f64::to_bits), wanted != Some(clip.at)).hash(&mut hash);
            }
        }
        let (view, cards) = (view.id.clone(), hash.finish());
        if self.arranged.view == view && self.arranged.cards != cards {
            self.arranged.times += 1;
        }
        (self.arranged.view, self.arranged.cards) = (view, cards);
        self.arranged.times
    }
    /// The cards of `view` as they are drawn at rest.
    fn cards(
        &self,
        book: &dr_shell::book::v3::BookV3,
        view: &TimelineView,
    ) -> Vec<TimelineCard<String>> {
        self.redrawn
            .iter()
            .find(|drawn| drawn.view.id == view.id)
            .map_or_else(|| model::cards(book, view, []), |drawn| drawn.cards.clone())
    }
    /// Reads whether the bottom panel fills and how far it has grown. On
    /// the way in or out the scale starts from the beginning again, as
    /// `W9Bottom` draws it (each state has its own scale).
    fn follow_fill(&mut self, cx: &App) {
        let (filled, t) = self.ws.upgrade().map_or((false, 0.0), |ws| {
            let ws = ws.read(cx);
            (
                ws.is_filled(FillPlace::Bottom),
                ws.fill_progress(FillPlace::Bottom),
            )
        });
        // The phone's story turns as it fills, and goes on from the same
        // place in it.
        let from = (filled != self.filled && self.phone)
            .then(|| self.first_shown())
            .flatten();
        if filled != self.filled {
            self.scroll.set_offset(point(px(0.0), px(0.0)));
            self.v_scroll.set_offset(point(px(0.0), px(0.0)));
            self.rail_scroll.set_offset(point(px(0.0), px(0.0)));
            self.minimap_drag = None;
        }
        self.filled = filled;
        self.fill_t = t;
        if let Some(from) = from {
            self.go_on_from(from);
        }
    }
    /// The shown state's horizontal scale against its first one (1: as
    /// `W9Bottom` draws it).
    pub fn zoom(&self) -> f32 {
        self.active().step / self.first().step
    }
    /// The shown state's lane height against its first one.
    pub fn zoom_y(&self) -> f32 {
        self.active().band / self.first().band
    }
    /// The scale of the state shown (the bar's, or the filled panel's).
    pub fn active(&self) -> model::Scale {
        if self.filled {
            self.filled_scale
        } else {
            self.bar
        }
    }
    fn active_mut(&mut self) -> &mut model::Scale {
        if self.filled {
            &mut self.filled_scale
        } else {
            &mut self.bar
        }
    }
    fn first(&self) -> model::Scale {
        self.first_of(self.filled)
    }
    /// The scale the bar (or the filled panel) starts from.
    fn first_of(&self, filled: bool) -> model::Scale {
        match (self.phone, filled) {
            (true, _) => model::PHONE,
            (false, true) => model::FILLED,
            (false, false) => model::BAR,
        }
    }
    /// The scale drawn now at `dock`: between the bar's and the filled
    /// panel's while the panel grows or shrinks, scaling base lane heights
    /// from `dock` while keeping the user's vertical pinch ratio intact.
    pub fn scale_for(&self, dock: dr_ui::tokens::DockSpace) -> model::Scale {
        let scaled_band = |band: f32, base: f32, target: f32| {
            if target == base {
                band
            } else {
                (target * (band / base)).clamp(model::BAND_RANGE.0, model::BAND_RANGE.1)
            }
        };
        let bar = model::Scale {
            step: self.bar.step,
            band: scaled_band(self.bar.band, model::BAR.band, dock.row_height),
        };
        let filled = model::Scale {
            step: self.filled_scale.step,
            band: scaled_band(
                self.filled_scale.band,
                model::FILLED.band,
                dock.fill_row_height,
            ),
        };
        bar.toward(filled, self.fill_t)
    }
    /// The scale drawn now: between the bar's and the filled panel's while
    /// the panel grows or shrinks.
    pub fn scale(&self) -> model::Scale {
        self.scale_for(self.density.dock())
    }
    /// The lane-name column's width now (`W9Bottom`: 96 in the bar, 140
    /// filled, at first; the author drags it, 2026-12-06), between the two
    /// while the panel grows or shrinks.
    pub fn rail_width(&self) -> f32 {
        if self.phone {
            return self.sheet.map_or(model::RAIL, |sheet| sheet.corner().0);
        }
        self.bar_rail + (self.fill_rail - self.bar_rail) * self.fill_t
    }
    /// The scale the lanes are drawn at now.
    #[doc(hidden)]
    pub fn lane_scale(&self) -> model::Scale {
        self.scale()
    }
    pub fn min_height(&self) -> f32 {
        self.min_height_for(self.density)
    }
    pub fn min_height_for(&self, density: dr_ui::tokens::Density) -> f32 {
        let dock = density.dock();
        (dock.head_height + model::RULER + dock.row_height * self.lanes().len().min(4) as f32)
            .max(180.0)
    }
    /// Display label for 0-based ruler `layer`: custom name from
    /// `view.layer_names` when non-empty, otherwise localized `Layer N`.
    pub fn ruler_layer_label(view: &TimelineView, layer: usize, cx: &App) -> SharedString {
        if let Some(custom) = view
            .layer_names
            .get(&(layer as u32))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            SharedString::from(custom.to_owned())
        } else {
            dr_shell::strings::tf(cx, keys::v3_timeline::RULER_LAYER, &[("n", &(layer + 1))])
        }
    }
    /// Number of ruler layers drawn for `view`: at least `1`, at least enough
    /// to cover the deepest pin's explicit `row` and deepest custom layer name,
    /// and at least the author's explicit layer count for this view.
    pub fn ruler_layer_count(&self, view: &TimelineView) -> usize {
        let from_pins = view
            .pins
            .iter()
            .filter(|p| p.at.is_finite())
            .map(model::pin_layer)
            .max()
            .map_or(1, |m| m + 1);
        let from_names = view
            .layer_names
            .keys()
            .copied()
            .map(|l| l as usize + 1)
            .max()
            .unwrap_or(1);
        let explicit = self.ruler_layers.get(&view.id).copied().unwrap_or(1);
        from_pins
            .max(from_names)
            .max(explicit)
            .clamp(1, MAX_RULER_LAYERS)
    }
    pub fn add_ruler_layer(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.view() else {
            return;
        };
        let view_id = view.id.clone();
        let next = self
            .ruler_layer_count(view)
            .saturating_add(1)
            .min(MAX_RULER_LAYERS);
        self.ruler_layers.insert(view_id, next);
        self.remember(cx);
        cx.notify();
    }
    /// Removes an empty extra ruler layer (`layer > 0`) from the active view,
    /// shifting any pins and custom layer names on higher layers down by 1.
    pub fn remove_ruler_layer(&mut self, layer: usize, cx: &mut Context<Self>) {
        let Some(view) = self.view() else {
            return;
        };
        let current = self.ruler_layer_count(view);
        if layer == 0 || layer >= current {
            return;
        }
        let has_pins = view
            .pins
            .iter()
            .any(|p| p.at.is_finite() && model::pin_layer(p) == layer);
        if has_pins {
            return;
        }
        let view_id = view.id.clone();
        let to_shift: Vec<String> = view
            .pins
            .iter()
            .filter(|p| p.at.is_finite() && model::pin_layer(p) > layer)
            .map(|p| p.id.clone())
            .collect();
        let has_names_to_shift = view.layer_names.keys().any(|&l| (l as usize) >= layer);
        if matches!(
            self.editing.as_ref().map(|e| e.kind),
            Some(EditKind::RulerLayer(editing_layer)) if editing_layer >= layer
        ) {
            self.editing = None;
            self.latest_edit = None;
        }
        let next = current.saturating_sub(1).max(1);
        if next <= 1 {
            self.ruler_layers.remove(&view_id);
        } else {
            self.ruler_layers.insert(view_id.clone(), next);
        }
        self.remember(cx);
        if !to_shift.is_empty() || has_names_to_shift {
            self.write(cx, move |lib, book| {
                for pin_id in to_shift {
                    let stored = write::observe_pin(&lib, &book, &view_id, &pin_id)?;
                    let mut pin = lib
                        .run::<dr_workspace::commands::v3::timeline::ViewList>(
                            &dr_workspace::Actor::User,
                            dr_workspace::commands::BookIn { book: book.clone() },
                        )?
                        .output
                        .into_iter()
                        .find(|v| v.id == view_id && v.deleted_at.is_none())
                        .and_then(|v| v.pins.into_iter().find(|p| p.id == pin_id))
                        .ok_or_else(|| dr_workspace::WsError::NotFound {
                            what: "scale pin",
                            id: pin_id.clone(),
                        })?;
                    write::complete_pin(Some(&stored.value).filter(|p| !p.is_null()), &pin)?;
                    let cur_layer = model::pin_layer(&pin);
                    if cur_layer > layer {
                        let shifted = cur_layer - 1;
                        pin.row = (shifted > 0).then_some(shifted as u32);
                        write::replace(
                            &lib,
                            "timeline_view.put_pin",
                            serde_json::json!({"book": book, "view": view_id, "pin": pin}),
                            stored,
                        )?;
                    }
                }
                if has_names_to_shift {
                    let old_names = lib
                        .run::<dr_workspace::commands::v3::timeline::ViewList>(
                            &dr_workspace::Actor::User,
                            dr_workspace::commands::BookIn { book: book.clone() },
                        )?
                        .output
                        .into_iter()
                        .find(|v| v.id == view_id && v.deleted_at.is_none())
                        .map(|v| v.layer_names)
                        .unwrap_or_default();
                    let removed = layer as u32;
                    let mut next_names = std::collections::BTreeMap::new();
                    for (k, name) in &old_names {
                        if *k < removed {
                            next_names.insert(*k, name.clone());
                        } else if *k > removed {
                            next_names.insert(*k - 1, name.clone());
                        }
                    }
                    let all_keys: std::collections::BTreeSet<u32> =
                        old_names.keys().chain(next_names.keys()).copied().collect();
                    for k in all_keys {
                        let next_name = next_names.get(&k).cloned();
                        if old_names.get(&k).cloned() != next_name {
                            lib.call(
                                &dr_workspace::Actor::User,
                                "timeline_view.set_layer_name",
                                serde_json::json!({
                                    "book": book,
                                    "view": view_id,
                                    "layer": k,
                                    "name": next_name,
                                }),
                            )?;
                        }
                    }
                }
                Ok(())
            });
        }
        cx.notify();
    }
    pub fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.popup = None;
        self.remember(cx);
        cx.notify();
    }
    fn remember(&self, cx: &mut Context<Self>) {
        let mut value = serde_json::json!({
            "view": self.selected.as_ref().or_else(|| self.view().map(|v| &v.id)),
            "zoom": self.bar.step / self.first_of(false).step,
            "zoomY": self.bar.band / self.first_of(false).band,
            "fillZoom": self.filled_scale.step / self.first_of(true).step,
            "fillZoomY": self.filled_scale.band / self.first_of(true).band,
            "rail": self.bar_rail,
            "fillRail": self.fill_rail,
            "rulerLayers": self.ruler_layers,
            "minimap": self.show_minimap,
            "scroll": -f32::from(self.scroll.offset().x),
        });
        let filled = self.filled;
        let key = self.memory_key();
        self.ws
            .update(cx, |ws, cx| {
                if ws.book_id == self.book.id {
                    // The kept scroll is the bar's: the fill is not kept.
                    if filled {
                        value["scroll"] = ws
                            .book_memory(key)
                            .map_or(serde_json::json!(0.0), |old| old["scroll"].clone());
                    }
                    ws.set_book_memory(key, value, cx);
                }
            })
            .ok();
    }
    fn open(&self, id: &str, event: &ClickEvent, cx: &mut App) {
        if let Ok(id) = id.parse() {
            self.ws
                .update(cx, |ws, cx| {
                    ws.open(
                        Target::Entry { id, module: None },
                        if event.click_count() > 1 {
                            Open::KEEP
                        } else {
                            Open::PREVIEW
                        },
                        cx,
                    )
                })
                .ok();
        }
    }
    pub fn has_placed_entries(&self) -> bool {
        self.lanes().iter().any(|l| !l.clips.is_empty())
    }
    /// Whether the header minimap is enabled for this book.
    pub fn show_minimap(&self) -> bool {
        self.show_minimap
    }
    /// Toggles visibility of the header minimap and persists the preference.
    pub fn toggle_minimap(&mut self, cx: &mut Context<Self>) {
        self.show_minimap = !self.show_minimap;
        if !self.show_minimap {
            self.minimap_drag = None;
            self.minimap_bounds.set(None);
        }
        self.remember(cx);
        cx.notify();
    }
    /// Computes the 2D world/viewport metrics backing the header minimap.
    pub fn minimap_metrics(
        &self,
        view: &TimelineView,
        lanes: &[model::Lane],
        lane_h: f32,
        ruler_h: f32,
    ) -> minimap::MinimapMetrics {
        let (scale_min, scale_max) = model::extent(view);
        let scroll_b = self.scroll.bounds();
        let v_b = self.v_scroll.bounds();
        let (fallback_w, fallback_h) = self.bounds.get().map_or((1200.0, 180.0), |b| {
            (f32::from(b.size.width), f32::from(b.size.height))
        });
        minimap::compute_metrics(
            scale_min,
            scale_max,
            self.scale().unit(),
            lane_h,
            lanes.len(),
            f32::from(scroll_b.size.width),
            f32::from(self.scroll.max_offset().x),
            f32::from(self.scroll.offset().x),
            f32::from(v_b.size.height),
            f32::from(self.v_scroll.max_offset().y),
            f32::from(self.v_scroll.offset().y),
            fallback_w,
            fallback_h,
            self.rail_width(),
            ruler_h,
        )
    }
    /// Current minimap metrics for the active view (if any).
    pub fn current_minimap_metrics(&self) -> Option<minimap::MinimapMetrics> {
        let view = self.view()?;
        let lanes = self.lanes();
        let dock = self.density.dock();
        let lane_h = self.scale_for(dock).band.round();
        let ruler_h = model::ruler_height(self.ruler_layer_count(view));
        Some(self.minimap_metrics(view, &lanes, lane_h, ruler_h))
    }
    pub(super) fn active_entry_id(&self, cx: &App) -> Option<String> {
        let ws = self.ws.upgrade()?;
        let nav = &ws.read(cx).nav;
        let view = self.view()?;
        for placement in &view.placements {
            if let Ok(id) = placement.entry.parse()
                && nav.is_selected(&Target::Entry { id, module: None })
            {
                return Some(placement.entry.clone());
            }
        }
        None
    }
    pub fn locate_current_entry(&mut self, cx: &mut Context<Self>) {
        let Some(entry_id) = self.active_entry_id(cx) else {
            return;
        };
        let Some(view) = self.view() else {
            return;
        };
        let Some(placement) = view.placements.iter().find(|p| p.entry == entry_id) else {
            return;
        };
        if self.phone {
            let at = placement.at;
            self.popup = None;
            self.show_at(at);
            self.remember(cx);
            cx.notify();
            return;
        }
        let (min, _) = model::extent(view);
        let unit = self.scale().unit();
        let x = (placement.at - min) as f32 * unit;
        let visible = self.bounds.get().map_or(800.0, |b| {
            (f32::from(b.size.width) - self.rail_width()).max(200.0)
        });
        let target_left = (x - visible * 0.35).max(0.0);
        self.scroll.set_offset(point(px(-target_left), px(0.0)));
        self.remember(cx);
        cx.notify();
    }
    pub fn open_book_view(&mut self, cx: &mut Context<Self>) {
        self.popup = None;
        let Some(view_id) = self.view().and_then(|v| v.id.parse().ok()) else {
            cx.notify();
            return;
        };
        self.ws
            .update(cx, |ws, cx| {
                ws.open(Target::BookView(view_id), Open::KEEP, cx);
            })
            .ok();
        cx.notify();
    }
    pub fn open_lane_book_view(&mut self, lane: String, cx: &mut Context<Self>) {
        self.popup = None;
        let (Some(view), Ok(entry)) = (self.view().and_then(|v| v.id.parse().ok()), lane.parse())
        else {
            cx.notify();
            return;
        };
        self.ws
            .update(cx, |ws, cx| {
                ws.open(Target::BookLane { view, entry }, Open::KEEP, cx);
            })
            .ok();
        cx.notify();
    }
    pub fn rename(&mut self, new: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = None;
        let (id, text) = if new {
            (
                write::fresh_id("timeline"),
                t(cx, keys::v3_timeline::NEW_VIEW).to_string(),
            )
        } else {
            let Some(v) = self.view() else { return };
            (v.id.clone(), v.name.clone())
        };
        self.start_edit(EditStart::new(id, EditKind::View { new }, text), window, cx);
    }
    pub fn rename_ruler_layer(
        &mut self,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(v) = self.view() else { return };
        let id = v.id.clone();
        let initial = v
            .layer_names
            .get(&(layer as u32))
            .cloned()
            .unwrap_or_default();
        let placeholder =
            dr_shell::strings::tf(cx, keys::v3_timeline::RULER_LAYER, &[("n", &(layer + 1))]);
        self.start_edit(
            EditStart::new(id, EditKind::RulerLayer(layer), initial).placeholder(placeholder),
            window,
            cx,
        );
    }
    pub(super) fn start_edit(
        &mut self,
        spec: EditStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let EditStart {
            id,
            kind,
            text,
            placeholder,
            fallback_layer,
            fallback_at,
        } = spec;
        self.popup = None;
        self.pin_spot = None;
        let field = cx.new(|cx| {
            let mut f = TextField::new("v3-timeline-name", window, cx)
                .small()
                .with_text(text);
            if let Some(ph) = placeholder {
                f = f.placeholder(ph);
            }
            f
        });
        let sub = cx.subscribe_in(&field, window, |t, field, event, _, cx| match event {
            FieldEvent::Submitted(_) | FieldEvent::Blurred => {
                let Some(edit) = t
                    .editing
                    .as_ref()
                    .filter(|e| e.field.entity_id() == field.entity_id())
                else {
                    return;
                };
                if edit.failed && !matches!(event, FieldEvent::Submitted(_)) {
                    return;
                }
                let mut name = field.read(cx).text().trim().to_owned();
                if !matches!(edit.kind, EditKind::RulerLayer(_)) && name.is_empty() {
                    return;
                }
                if matches!(edit.kind, EditKind::PinColor) {
                    let Some(color) = dr_ui::components::color::parse_hex(&name) else {
                        return;
                    };
                    name = dr_ui::components::color::hex(color);
                }
                let (id, kind) = (edit.id.clone(), edit.kind);
                // The write owns this draft until its receipt arrives. On
                // failure it returns to the same editor without losing text.
                t.submitting = t.editing.take();
                if let Some(draft) = &mut t.submitting
                    && draft.failed
                    && let Some(book) = t.book.v3()
                {
                    draft.guard = book.guard();
                    draft.failed = false;
                }
                match kind {
                    EditKind::PinLabel => t.edit_pin(id, PinEdit::Label(name), cx),
                    EditKind::PinColor => {
                        t.edit_pin(id, PinEdit::Color(Some(name)), cx);
                    }
                    EditKind::View { new: true } => t.create_view(id, name, cx),
                    EditKind::View { new: false } => {
                        t.edit_view(id, write::ViewEdit::Rename(name), cx)
                    }
                    EditKind::RulerLayer(layer) => t.edit_view(
                        id,
                        write::ViewEdit::SetLayerName {
                            layer: layer as u32,
                            name: (!name.is_empty()).then_some(name),
                        },
                        cx,
                    ),
                }
                if let Some(draft) = t.submitting.take() {
                    t.editing = Some(draft);
                }
                cx.notify();
            }
            FieldEvent::Cancelled => {
                if t.editing
                    .as_ref()
                    .is_some_and(|e| e.field.entity_id() == field.entity_id())
                {
                    let edit = t.editing.take();
                    t.latest_edit = None;
                    // Escaped before it had a name: a pin just put down
                    // goes again, one click being all it took.
                    if let Some(new) = edit.filter(|e| e.fallback_at.is_some()) {
                        t.delete_pin(new.id, cx);
                    }
                }
                cx.notify();
            }
            FieldEvent::Changed(_) => cx.notify(),
        });
        field.update(cx, |f, cx| f.select_all_text(cx));
        field.focus_handle(cx).focus(window, cx);
        self.latest_edit = Some(field.entity_id());
        self.editing = Some(Editing {
            id,
            kind,
            field,
            fallback_layer,
            fallback_at,
            guard: self.book.v3().map(|b| b.guard()).unwrap_or_default(),
            failed: false,
            _sub: sub,
        });
        cx.notify();
    }
}

const MAX_RULER_LAYERS: usize = dr_model::v3::MAX_RULER_LAYERS as usize;
