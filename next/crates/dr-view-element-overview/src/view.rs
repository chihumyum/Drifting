//! Main canvas, header slots, and state machine for M22 Element Overview (`ElementOverview`).

mod compose;
mod index_watch;
mod island;
mod layer;
mod legend;
mod relations;
mod strokes;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use dr_i18n::keys;
use dr_i18n::keys::super_element as k_se;
use dr_i18n::keys::super_element::empty as k_empty;
use dr_i18n::keys::super_element::isles as k_isles;
use dr_model::id::EntryId;
use dr_shell::Workspace;
use dr_shell::book::{Book, color_of};
use dr_shell::nav::{Open, Target};
use dr_shell::pages::{CardRows, PageMenuHost, PageViewHost};
use dr_shell::strings::{t, tf};
use dr_shell::v3::{
    card::EntryAction,
    entry_action, entry_target,
    tab_fill::{FillLayout, TabCanvasHost},
};
use dr_shell::workspace::FillPlace;
use dr_ui::Theme;
use dr_ui::components::{
    Button, CardBody, HoverCard, IconButton, Sliding, Switch, paper, scroll_x,
};
use dr_ui::fonts::Role;
use dr_ui::glass;
use dr_ui::input::field::{FieldEvent, TextField};
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled as _;
use dr_ui::tokens::{Rgb, radius, surface};
use dr_view_elements::data::v3 as g2_data;
use dr_view_peek::{EntryPeek, PeekAction, PeekEvent, PeekMode};
use dr_workspace::commands::v3::relations::{
    List as RelationList, ListIn as RelationListIn, RelationInfo,
};
use dr_workspace::commands::v3::types::TabMount;
use dr_workspace::{Actor, EntryCooccurrenceGraph, Workspace as Library};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AppContext as _, Bounds, Canvas, Context, DragMoveEvent, ElementId, Entity, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, PinchEvent,
    Pixels, Point, Render, ScrollDelta, ScrollEvent, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, canvas, div, point, px,
};

use crate::isles::{
    CELL_H, CELL_W, ElementCenter, ISLAND_GAP_X, ISLE_GAP_CELLS, IslandItem, IslandModel, IslePair,
    IslesLod, LayoutBounds, LayoutInput, LayoutPlacement, LayoutSide, PinnedGrid, Stood, ZOOM_MAX,
    ZOOM_MIN, card_col_step, compute_element_centers, extract_v3_islands, isle_mark_weight,
    isle_neighbours, isle_pairs, isles_lod, solve_super_element_layout,
};
use crate::memory::{MEMORY_KEY, OverviewMemory, parse_overview_memory, serialize_overview_memory};

pub use compose::{PairDirection, RelationDraft};
pub use dr_view_peek::GraphRelation;
pub use island::IslandSubject;
pub use relations::RelationCurve;

const CANVAS_FIT_LEFT: f32 = 24.0;
const CANVAS_FIT_RIGHT: f32 = 180.0;
/// A phone's canvas: the room it is first laid with at its edges, how near
/// it is then looked at (a name is read and hit at either), and how much a
/// press of its buttons changes that.
const PHONE_MARGIN: f32 = 12.0;
const PHONE_ZOOM: (f32, f32) = (1.1, 1.24);
const PHONE_ZOOM_STEP: f32 = 1.25;
/// How much of an island stays in a phone's canvas, however far a finger
/// pushes them.
const IN_SIGHT: f32 = 96.0;
/// How far past the canvas's edge an island or a card is still built
/// (r1206 P).
const CULL_ROOM: f32 = 48.0;

#[derive(Clone)]
pub struct ElementCarryDrag {
    pub element_id: String,
    pub element_name: String,
    pub color: Option<Rgb>,
}

impl Render for ElementCarryDrag {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let mark_color = self.color.unwrap_or_else(|| p.ink(2));
        // A drag's preview is a root of its own (`DrStyled::ui_root`).
        paper::flat_surface(
            p.paper,
            dr_ui::style::DrStyled::ui_root(div())
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::SM))
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    KindMark::new("se-carry-drag-mark", dr_ui::sand::Kind::Element)
                        .color(mark_color)
                        .scale(12.0 / 14.0),
                )
                .child(
                    div()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(1).solid())
                        .child(SharedString::from(self.element_name.clone())),
                ),
        )
    }
}

#[derive(Clone)]
pub struct IslandCarryDrag {
    pub island_id: String,
    pub title: String,
    pub color: Option<Rgb>,
    pub start_grid: PinnedGrid,
}

impl Render for IslandCarryDrag {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let mark_color = self.color.unwrap_or_else(|| p.ink(2));
        paper::flat_surface(
            p.paper,
            dr_ui::style::DrStyled::ui_root(div())
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::SM))
                .border(px(surface::HAIRLINE))
                .border_color(mark_color.alpha(0.6))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    KindMark::new("se-island-drag-mark", dr_ui::sand::Kind::Category)
                        .color(mark_color)
                        .scale(12.0 / 14.0),
                )
                .child(
                    div()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(1).solid())
                        .child(SharedString::from(self.title.clone())),
                ),
        )
    }
}

/// The least the find field is wide on a phone.
const FIND_WIDTH: f32 = 96.0;

pub struct OverviewHeadEnd {
    overview: WeakEntity<ElementOverview>,
    search_field: Entity<TextField>,
    threshold_field: Entity<TextField>,
    shown_threshold: u32,
    /// How far a phone's line is slid.
    slide: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl OverviewHeadEnd {
    pub fn new(
        overview: WeakEntity<ElementOverview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = dr_shell::hint(k_isles::FIND);
        // One frame, the field's own, at the height of the buttons beside
        // it (r1206: a second frame drawn around a taller field sat askew).
        let search_field = cx.new(|cx| {
            TextField::new("se-find-field", window, cx)
                .placeholder(hint)
                .icon(Icon::Search)
                .small()
        });
        let initial_threshold = overview
            .upgrade()
            .map(|ov| ov.read(cx).line_threshold)
            .unwrap_or(2);
        let threshold_field = cx.new(|cx| {
            let mut field = TextField::new("se-threshold-input", window, cx).small();
            field.set_text(initial_threshold.to_string(), cx);
            field
        });
        let weak = overview.clone();
        let search_sub =
            cx.subscribe_in(&search_field, window, move |_, field, event, window, cx| {
                let Some(ov) = weak.upgrade() else {
                    return;
                };
                match event {
                    FieldEvent::Changed(text) => {
                        let q = text.to_string();
                        ov.update(cx, |this, cx| this.set_find_query(q, cx));
                    }
                    FieldEvent::Submitted(_) => {
                        ov.update(cx, |this, cx| this.fly_to_first_find_hit(window, cx));
                    }
                    FieldEvent::Cancelled => {
                        field.update(cx, |f, cx| f.set_text("", cx));
                        ov.update(cx, |this, cx| this.set_find_query(String::new(), cx));
                    }
                    FieldEvent::Blurred => {}
                }
            });
        let weak_thresh = overview.clone();
        let thresh_sub = cx.subscribe_in(
            &threshold_field,
            window,
            move |this, field, event, _, cx| {
                let Some(ov) = weak_thresh.upgrade() else {
                    return;
                };
                let parse_positive = |raw: &str| raw.trim().parse::<u32>().ok().filter(|&n| n >= 1);
                match event {
                    FieldEvent::Changed(text) => {
                        if let Some(n) = parse_positive(text.as_ref()) {
                            this.shown_threshold = n;
                            ov.update(cx, |ov, cx| ov.set_line_threshold(n, cx));
                        }
                    }
                    FieldEvent::Submitted(text) => {
                        let current = ov.read(cx).line_threshold;
                        if let Some(n) = parse_positive(text.as_ref()) {
                            this.shown_threshold = n;
                            ov.update(cx, |ov, cx| ov.set_line_threshold(n, cx));
                            if *text != n.to_string() {
                                field.update(cx, |f, cx| f.set_text(n.to_string(), cx));
                            }
                        } else {
                            this.shown_threshold = current;
                            field.update(cx, |f, cx| f.set_text(current.to_string(), cx));
                        }
                    }
                    FieldEvent::Blurred => {
                        let text = field.read(cx).text().to_owned();
                        let current = ov.read(cx).line_threshold;
                        if let Some(n) = parse_positive(&text) {
                            this.shown_threshold = n;
                            ov.update(cx, |ov, cx| ov.set_line_threshold(n, cx));
                            if text != n.to_string() {
                                field.update(cx, |f, cx| f.set_text(n.to_string(), cx));
                            }
                        } else {
                            this.shown_threshold = current;
                            field.update(cx, |f, cx| f.set_text(current.to_string(), cx));
                        }
                    }
                    FieldEvent::Cancelled => {
                        let current = ov.read(cx).line_threshold;
                        this.shown_threshold = current;
                        field.update(cx, |f, cx| f.set_text(current.to_string(), cx));
                    }
                }
            },
        );
        Self {
            overview,
            search_field,
            threshold_field,
            shown_threshold: initial_threshold,
            slide: ScrollHandle::new(),
            _subs: vec![search_sub, thresh_sub],
        }
    }

    pub fn threshold_field(&self) -> &Entity<TextField> {
        &self.threshold_field
    }
}

impl Render for OverviewHeadEnd {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ov) = self.overview.upgrade() else {
            return div().into_any_element();
        };
        let threshold = ov.read(cx).line_threshold;
        if threshold != self.shown_threshold {
            let focused =
                gpui::Focusable::focus_handle(self.threshold_field.read(cx), cx).is_focused(window);
            self.shown_threshold = threshold;
            if !focused {
                self.threshold_field
                    .update(cx, |f, cx| f.set_text(threshold.to_string(), cx));
            }
        }
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let thresh_control = div()
            .id("se-threshold-control")
            .debug_selector(|| "se-threshold-control".into())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .whitespace_nowrap()
                    .child(SharedString::from(format!(
                        "{} ≥",
                        t(cx, k_isles::THRESHOLD_LABEL)
                    ))),
            )
            .child(
                div()
                    .w(px(48.0))
                    .debug_selector(|| "se-threshold-input".into())
                    .child(self.threshold_field.clone()),
            );

        let focus_label = t(cx, k_se::FOCUS);
        let weak_focus = self.overview.clone();
        let focus_control = div()
            .id("se-focus-control")
            .debug_selector(|| "se-focus-control".into())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .whitespace_nowrap()
                    .child(focus_label.clone()),
            )
            .child(
                Switch::new("se-focus-switch", ov.read(cx).focus_lines)
                    .label(focus_label)
                    .on_change(move |on, _, cx| {
                        if let Some(ov) = weak_focus.upgrade() {
                            ov.update(cx, |this, cx| this.set_focus_lines(on, cx));
                        }
                    }),
            );

        if theme.touch() {
            // One line across a phone; the canvas has its own buttons for
            // how near it is looked at. In a half panel some languages' words
            // leave the find field no room: then the line slides.
            let line = scroll_x("se-head-end", cx)
                .debug_selector(|| "se-head-end".into())
                .w_full()
                .h(px(s.row_height))
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(FIND_WIDTH))
                        .debug_selector(|| "se-find".into())
                        .child(self.search_field.clone()),
                )
                .child(thresh_control.flex_none())
                .child(focus_control.flex_none());
            return Sliding::row(line, &self.slide, &theme)
                .w_full()
                .into_any_element();
        }

        let weak_reset = self.overview.clone();
        let reset_btn = Button::new("se-reset-btn", t(cx, k_se::RESET))
            .text()
            .small()
            .icon(Icon::Locate)
            .on_click(move |_, _, cx| {
                if let Some(ov) = weak_reset.upgrade() {
                    ov.update(cx, |this, cx| {
                        this.reset_view(cx);
                    });
                }
            });

        div()
            .id("se-head-end")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(148.0))
                    .debug_selector(|| "se-find".into())
                    .child(self.search_field.clone()),
            )
            .child(thresh_control)
            .child(focus_control)
            .child(reset_btn)
            .into_any_element()
    }
}

/// The book snapshot an island's 「+」 was worked out for, and by level
/// whether a new entry can be made there.
type Creatable = (Rc<Book>, HashMap<String, bool>);

/// One 「正文同段」 pair's curve in the world, worked out once for the
/// pairs and the cards' places it was drawn from (r1206 P2): every frame of
/// a pan or a zoom only moves it onto the screen. `pair` is its place in
/// those pairs, `bucket` its strength's (of [`SAND_BUCKETS`]).
#[derive(Clone, Copy, Debug)]
struct SandCurve {
    from: (f32, f32),
    ctrl: (f32, f32),
    to: (f32, f32),
    pair: usize,
    bucket: usize,
}

/// The sand curves of one set of pairs at one set of card places.
struct SandCurves {
    pairs: Rc<[IslePair]>,
    centers: u64,
    curves: Rc<[SandCurve]>,
}

/// The relation curves as last worked out, and from what (r1206 P2): they
/// were built afresh every frame, every relation looked up a dozen times.
struct RelationCurves {
    relations: u64,
    centers: u64,
    ink: Rgb,
    curves: Rc<[RelationCurve]>,
}

/// How many strengths the 「正文同段」 lines are drawn in: each is one
/// stroke (with its pairs that touch the card in focus, two).
const SAND_BUCKETS: usize = 16;

pub struct ElementOverview {
    pub(crate) ws: WeakEntity<Workspace>,
    pub(crate) lib: Option<Library>,
    pub(crate) book_id: String,
    pub(crate) book: Rc<Book>,
    pub(crate) memory_loaded_for: Option<String>,
    tab_id: String,
    mount: TabMount,
    fill_layout: FillLayout,

    // Camera
    pub(crate) pan: Point<f32>,
    pub(crate) zoom: f32,
    pub(crate) viewport_bounds: Option<Bounds<Pixels>>,
    /// See [`Self::reveal_beside_island`].
    reveal_subject: bool,
    /// How far that panned the canvas, and the pan and zoom it left: closing
    /// the sheet pans it back, unless the author moved it since.
    revealed: Option<(f32, Point<f32>, f32)>,
    /// Which islands' levels can take a new entry, for the book this
    /// snapshot is (r1206 P): asking costs a pass over the whole book, so
    /// an island's 「+」 asks once a snapshot, not once a frame.
    creatable: RefCell<Option<Creatable>>,
    pub(crate) pan_drag: Option<(Point<Pixels>, Point<f32>)>,
    /// Where on the canvas the button went down: an island is carried as far
    /// as the pointer went from there.
    pressed: Point<f32>,

    // Canonical v3 islands (`群岛`) & unique canvas elements
    pub(crate) island_models: Vec<IslandModel>,
    pub(crate) elements: Vec<IslandItem>,
    pub(crate) placements: Vec<LayoutPlacement>,
    pub(crate) layout_bounds: LayoutBounds,
    pub(crate) element_centers: HashMap<String, ElementCenter>,
    /// Counts each new `element_centers` (r1206 P2: the sand curves are
    /// worked out again only when the cards move or the pairs change).
    centers_generation: u64,
    sand_curves: RefCell<Option<SandCurves>>,
    /// Counts each change to what the relation curves are drawn from
    /// besides the cards' places: the relations, the hidden kinds, the
    /// entries on the canvas (r1206 P2).
    relations_generation: u64,
    relation_curves: RefCell<Option<RelationCurves>>,
    pub(crate) drop_island_id: Option<String>,
    pub(crate) pinned_islands: BTreeMap<String, PinnedGrid>,
    /// Where each island stood when they were last laid out.
    stood_islands: BTreeMap<String, Stood>,
    pub(crate) hovered_element: Option<String>,

    // True v3 mentions & shared-paragraph co-occurrence sand lines
    pub(crate) loaded_lib_ptr: usize,
    pub(crate) cooccurrences: EntryCooccurrenceGraph,
    /// The index moved since `cooccurrences` were read (`index_watch`).
    cooccurrences_stale: bool,
    index_watch: Option<index_watch::IndexWatch>,
    pub(crate) lines_on: bool,
    /// 「聚焦」 (2026-12-17, 0.1's): only the lines between cards in sight
    /// are drawn.
    pub(crate) focus_lines: bool,
    pub(crate) line_threshold: u32,
    pub(crate) find_query: String,
    pub(crate) cached_present_ids: HashSet<String>,
    pub(crate) cached_threshold_pairs: Rc<[IslePair]>,
    pub(crate) cached_mark_weights: HashMap<String, f32>,

    // Focus & the detail card (`SuperElementIsland`, `dr_view_peek`)
    pub(crate) isle_focus: Option<String>,
    pub(crate) isle_island: Option<String>,
    pub(crate) peek: Entity<EntryPeek>,
    /// On a phone: the entry whose card is up at the window's foot, in the
    /// place of `peek`.
    foot_card: Option<String>,
    /// On a phone the canvas opens fitted to its width, wherever it was
    /// left: it has been, once its window was measured.
    fitted: bool,
    /// Elsewhere the pan and zoom that last had all the islands in the
    /// middle: until the author moves from there, they stay in the middle
    /// while the canvas grows (its column slides open).
    whole: Option<(Point<f32>, f32)>,

    // Canonical v3 relations, shared legend & linking
    pub(crate) relations: Vec<GraphRelation>,
    pub(crate) relation_types: Vec<RelationInfo>,
    pub(crate) hidden_relation_type_ids: HashSet<String>,
    pub(crate) relation_source: Option<String>,
    pub(crate) relation_draft: Option<RelationDraft>,
    pub(crate) relation_name: Option<Entity<TextField>>,
    pub(crate) relation_field_sub: Option<Subscription>,
    pub(crate) relation_error: bool,
    relation_focus: gpui::FocusHandle,

    _subs: Vec<Subscription>,
}

impl ElementOverview {
    pub fn new(host: TabCanvasHost, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak_self = cx.entity().downgrade();
        cx.default_global::<crate::Registry>()
            .views
            .push(weak_self.clone());
        let peek = cx.new(|cx| {
            let mut peek = EntryPeek::new(Some(host.page.clone()), cx);
            let weak = weak_self.clone();
            peek.set_actions(vec![PeekAction {
                id: "se-detail-start-edge".into(),
                // The card says which element; 「Create relation from this
                // element」 ran past its edge (r1206). Same words as the
                // relations rail's own 「New relation」.
                label: t(cx, dr_i18n::keys::v5_relations::NEW_RELATION),
                icon: Some(Icon::KnotLinks),
                run: Rc::new(move |id, window, cx| {
                    let _ = weak.update(cx, |this, cx| this.start_relation_from(id, window, cx));
                }),
            }]);
            peek
        });
        let peek_sub = cx.subscribe_in(&peek, window, |this, _, event, window, cx| match event {
            PeekEvent::Pick(id) => this.pick_from_peek(id, window, cx),
            PeekEvent::Closed => {
                this.isle_focus = None;
                this.isle_island = None;
                cx.notify();
            }
            PeekEvent::Mode(_) | PeekEvent::Resized => {
                this.reveal_beside_island();
                cx.notify();
            }
        });

        let mut view = Self {
            ws: host.page.workspace.clone(),
            lib: Some(host.page.library),
            book_id: host.page.book_id,
            book: host.page.book,
            memory_loaded_for: None,
            tab_id: host.tab.id,
            mount: host.tab.mount,
            fill_layout: host.layout,
            pan: point(480.0, 320.0),
            zoom: 0.9,
            viewport_bounds: None,
            reveal_subject: false,
            revealed: None,
            creatable: RefCell::default(),
            pan_drag: None,
            pressed: point(0., 0.),
            island_models: Vec::new(),
            elements: Vec::new(),
            placements: Vec::new(),
            layout_bounds: LayoutBounds {
                min_x: 0,
                max_x: 0,
                min_y: 0,
                max_y: 1,
            },
            element_centers: HashMap::new(),
            centers_generation: 0,
            sand_curves: RefCell::default(),
            relations_generation: 0,
            relation_curves: RefCell::default(),
            drop_island_id: None,
            pinned_islands: BTreeMap::new(),
            stood_islands: BTreeMap::new(),
            hovered_element: None,
            loaded_lib_ptr: 0,
            cooccurrences: EntryCooccurrenceGraph::default(),
            cooccurrences_stale: false,
            index_watch: None,
            lines_on: true,
            focus_lines: false,
            line_threshold: 2,
            find_query: String::new(),
            cached_present_ids: HashSet::new(),
            cached_threshold_pairs: Rc::from(&[][..]),
            cached_mark_weights: HashMap::new(),
            isle_focus: None,
            isle_island: None,
            peek,
            foot_card: None,
            fitted: false,
            whole: None,
            relations: Vec::new(),
            relation_types: Vec::new(),
            hidden_relation_type_ids: HashSet::new(),
            relation_source: None,
            relation_draft: None,
            relation_name: None,
            relation_field_sub: None,
            relation_error: false,
            relation_focus: cx.focus_handle(),
            _subs: vec![peek_sub],
        };

        view.reload_all_headless(cx);
        view.reset_view(cx);
        view.watch_index(cx);

        // Mounting happens inside the shell's render. Observe the workspace
        // after that update, and refresh only the canvas currently on screen.
        let ws_weak = view.ws.clone();
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |v, cx| {
                if let Some(ws) = ws_weak.upgrade() {
                    let sub = cx.observe(&ws, |this, ws, cx| {
                        if this.on_screen(&ws, cx) {
                            this.sync_from_workspace(ws, cx);
                            this.catch_up_counts();
                        }
                    });
                    v._subs.push(sub);
                    v.sync_from_workspace(ws, cx);
                }
            });
        })
        .detach();

        view
    }

    /// The left column is filled, or a phone's is out, and shows this canvas.
    pub(crate) fn on_screen(&self, ws: &Entity<Workspace>, cx: &gpui::App) -> bool {
        let shell = ws.read(cx);
        (shell.is_filled(FillPlace::Left) || dr_ui::touch::is_phone(cx) && shell.left.open)
            && shell.v3_sidebar.as_ref().is_none_or(|sidebar| {
                sidebar
                    .read(cx)
                    .shows_canvas(&self.tab_id, self.fill_layout)
            })
    }

    pub(crate) fn drop_library_handles(&mut self, cx: &mut Context<Self>) {
        self.cancel_relation(cx);
        self.hovered_element = None;
        self.peek.update(cx, |peek, cx| peek.set_host(None, cx));
        self.lib = None;
        self.index_watch = None;
        self.loaded_lib_ptr = 0;
        cx.notify();
    }

    pub(crate) fn rebind_library(&mut self, lib: Option<Library>, cx: &mut Context<Self>) {
        self.lib = lib;
        self.watch_index(cx);
        if let Some(ws) = self.ws.upgrade() {
            self.sync_from_workspace(ws, cx);
        } else {
            self.reload_all_headless(cx);
            cx.notify();
        }
        self.sync_peek_host(cx);
    }

    /// Hands the card the library and the book snapshot the islands show.
    fn sync_peek_host(&mut self, cx: &mut Context<Self>) {
        let host = self.make_page_host();
        self.peek.update(cx, |peek, cx| peek.set_host(host, cx));
    }

    pub(crate) fn refresh_snapshot(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        if Rc::ptr_eq(&self.book, &book) || self.book_id != book.id || crate::is_frozen(cx) {
            return;
        }
        self.book = book;
        self.sync_peek_host(cx);
        self.reload_all_headless(cx);
        cx.notify();
    }

    pub(crate) fn sync_from_workspace(&mut self, ws: Entity<Workspace>, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        let (book_id, book, lib, mem_ready, raw_mem) = {
            let w = ws.read(cx);
            (
                w.book_id.clone(),
                w.book.clone(),
                w.library.clone(),
                w.book_memory_ready(),
                w.book_memory(&self.memory_key()).cloned(),
            )
        };

        let id_changed = self.book_id != book_id;
        let snap_changed = !Rc::ptr_eq(&self.book, &book);
        let next_lib_ptr = lib
            .as_ref()
            .map(|l| l.library() as *const _ as usize)
            .unwrap_or(0);
        let lib_changed = lib.is_some() && next_lib_ptr != self.loaded_lib_ptr;
        if lib.is_some() {
            self.lib = lib;
        }

        if id_changed {
            self.cancel_relation(cx);
            self.fitted = false;
            self.foot_card = None;
            self.book_id = book_id;
            self.book = book;
            self.memory_loaded_for = None;
            self.pinned_islands.clear();
            self.stood_islands.clear();
            self.hovered_element = None;
            self.close_island(cx);
            self.sync_peek_host(cx);
            self.reload_all_headless(cx);
            self.reset_view(cx);
        } else if snap_changed {
            self.book = book;
            self.sync_peek_host(cx);
            self.reload_all_headless(cx);
        } else if lib_changed {
            self.sync_peek_host(cx);
            self.reload_relations_and_cooccurrences();
            self.sync_peek_facts(cx);
        }

        if mem_ready && self.memory_loaded_for.as_deref() != Some(self.book_id.as_str()) {
            self.memory_loaded_for = Some(self.book_id.clone());
            let parsed = parse_overview_memory(raw_mem.as_ref());
            if let Some(on) = parsed.lines_on {
                self.lines_on = on;
            }
            if let Some(on) = parsed.focus {
                self.focus_lines = on;
            }
            if let Some(thresh) = parsed.line_threshold {
                self.line_threshold = thresh;
            }
            if !parsed.hidden_relation_types.is_empty() {
                self.hidden_relation_type_ids = parsed.hidden_relation_types.into_iter().collect();
                self.relations_generation += 1;
            }
            if !parsed.pinned_islands.is_empty() {
                self.pinned_islands = parsed
                    .pinned_islands
                    .into_iter()
                    .map(|(id, [gx, gy])| {
                        (
                            id,
                            PinnedGrid {
                                grid_x: gx,
                                grid_y: gy,
                            },
                        )
                    })
                    .collect();
                self.stood_islands = parsed
                    .stood_islands
                    .into_iter()
                    .map(|(id, [grid_x, lift, side])| {
                        let side = if side < 0 {
                            LayoutSide::Top
                        } else {
                            LayoutSide::Bottom
                        };
                        (id, Stood { grid_x, lift, side })
                    })
                    .collect();
                self.recompute_isles_layout();
            }
            self.rebuild_derived_caches();
            if let (Some([px, py]), Some(z)) = (parsed.pan, parsed.zoom) {
                self.pan = point(px, py);
                self.zoom = z.clamp(ZOOM_MIN, ZOOM_MAX);
            }
        }
        cx.notify();
    }

    pub fn is_ready(&self) -> bool {
        !self.book_id.is_empty() && self.memory_loaded_for.as_deref() == Some(self.book_id.as_str())
    }

    pub fn focused_element(&self) -> Option<&str> {
        self.isle_focus.as_deref()
    }

    /// Whether the card or the sheet is showing (the shared card's mode).
    pub fn island_mode(&self, cx: &gpui::App) -> PeekMode {
        self.peek.read(cx).mode()
    }

    pub fn island_sheet_active(&self, cx: &gpui::App) -> bool {
        self.peek.read(cx).sheet_active()
    }

    /// The shared detail card of this canvas.
    pub fn peek(&self) -> &Entity<EntryPeek> {
        &self.peek
    }

    pub fn island_models(&self) -> &[IslandModel] {
        &self.island_models
    }

    pub fn elements(&self) -> &[IslandItem] {
        &self.elements
    }

    pub fn relations(&self) -> &[GraphRelation] {
        &self.relations
    }

    pub fn cooccurrences(&self) -> &EntryCooccurrenceGraph {
        &self.cooccurrences
    }

    pub(crate) fn reload_all_headless(&mut self, cx: &mut Context<Self>) {
        let res_label = t(cx, keys::v3_levels::RESIDENTS).to_string();
        let mem_label = t(cx, keys::v3_levels::MEMBERS).to_string();
        let uncat_label = t(cx, k_se::UNCATEGORIZED).to_string();

        if let Some(v3) = self.book.v3() {
            let extracted =
                extract_v3_islands(v3, &self.mount, &res_label, &mem_label, &uncat_label);
            self.island_models = extracted.islands;
            self.elements = extracted.elements;
        } else {
            self.island_models.clear();
            self.elements.clear();
        }

        self.recompute_isles_layout();

        // Drop focus if focused subject was trashed
        if let Some(eid) = &self.isle_focus
            && !self.elements.iter().any(|e| &e.id == eid)
        {
            self.close_island(cx);
        }
        if let Some(iid) = &self.isle_island
            && !self.island_models.iter().any(|m| &m.island_id == iid)
            && !self.book.v3().is_some_and(|v| v.entry(iid).is_some())
        {
            self.close_island(cx);
        }

        self.reload_relations_and_cooccurrences();
        self.sync_peek_facts(cx);
    }

    pub(crate) fn recompute_isles_layout(&mut self) {
        let inputs: Vec<LayoutInput> = self
            .island_models
            .iter()
            .map(|m| LayoutInput {
                id: m.island_id.clone(),
                width_cells: m.width_cells,
                height_cells: m.height_cells,
                pinned: self.pinned_islands.get(&m.island_id).cloned(),
                stood: self.stood_islands.get(&m.island_id).copied(),
            })
            .collect();
        let solved = solve_super_element_layout(&inputs, ISLE_GAP_CELLS);
        self.placements = solved.placements;
        for (island, placed) in self.island_models.iter().zip(&self.placements) {
            self.stood_islands.insert(
                island.island_id.clone(),
                placed.stood(island.height_cells, ISLE_GAP_CELLS),
            );
        }
        self.layout_bounds = solved.bounds;
        self.element_centers = compute_element_centers(&self.island_models, &self.placements);
        self.centers_generation += 1;
    }

    pub fn pin_island(&mut self, island_id: &str, grid: PinnedGrid, cx: &mut Context<Self>) {
        if !self.island_models.iter().any(|m| m.island_id == island_id) {
            return;
        }
        self.pinned_islands.insert(island_id.to_owned(), grid);
        self.recompute_isles_layout();
        self.rebuild_derived_caches();
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub fn unpin_island(&mut self, island_id: &str, cx: &mut Context<Self>) {
        if self.pinned_islands.remove(island_id).is_some() {
            self.stood_islands.remove(island_id);
            self.recompute_isles_layout();
            self.rebuild_derived_caches();
            self.persist_overview_memory(cx);
            cx.notify();
        }
    }

    pub(crate) fn reload_relations_and_cooccurrences(&mut self) {
        let Some(lib) = &self.lib else {
            self.loaded_lib_ptr = 0;
            self.rebuild_derived_caches();
            return;
        };
        if self.book_id.is_empty() {
            self.loaded_lib_ptr = 0;
            self.rebuild_derived_caches();
            return;
        };
        self.loaded_lib_ptr = lib.library() as *const _ as usize;
        let me = &Actor::User;
        if let Ok(out) = lib.run::<RelationList>(
            me,
            RelationListIn {
                book: self.book_id.clone(),
                entry: None,
            },
        ) {
            self.relations = dr_view_peek::graph_relations(&out.output);
            self.relation_types = out.output;
        }
        if let Ok(graph) = lib.entry_cooccurrences(&self.book_id) {
            self.cooccurrences = graph;
            self.cooccurrences_stale = false;
        }
        self.rebuild_derived_caches();
    }

    pub(crate) fn rebuild_derived_caches(&mut self) {
        let present: HashSet<String> = self.elements.iter().map(|e| e.id.clone()).collect();
        let pairs = isle_pairs(&self.cooccurrences.pairs, self.line_threshold, &present);
        let most = self
            .cooccurrences
            .mentions
            .iter()
            .filter(|(id, _)| present.contains(*id))
            .map(|(_, c)| *c)
            .max()
            .unwrap_or(0);
        let mut weights = HashMap::with_capacity(present.len());
        for (id, &count) in &self.cooccurrences.mentions {
            if count > 0 && present.contains(id) {
                weights.insert(id.clone(), isle_mark_weight(count, most));
            }
        }
        self.cached_present_ids = present;
        self.cached_threshold_pairs = pairs.into();
        self.cached_mark_weights = weights;
        // The relations (`reload_relations` comes through here) or the
        // entries on the canvas may have changed.
        self.relations_generation += 1;
    }

    pub(crate) fn present_element_ids(&self) -> &HashSet<String> {
        &self.cached_present_ids
    }

    pub(crate) fn threshold_sand_pairs(&self) -> &[IslePair] {
        &self.cached_threshold_pairs
    }

    pub(crate) fn active_sand_pairs(&self) -> &[IslePair] {
        if self.lines_on {
            &self.cached_threshold_pairs
        } else {
            &[]
        }
    }

    pub(crate) fn active_sand_pairs_rc(&self) -> Rc<[IslePair]> {
        if self.lines_on {
            self.cached_threshold_pairs.clone()
        } else {
            Rc::from(&[][..])
        }
    }

    fn memory_key(&self) -> String {
        format!("{MEMORY_KEY}:{}", self.tab_id)
    }

    pub(crate) fn persist_overview_memory(&self, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        if self.memory_loaded_for.as_deref() != Some(self.book_id.as_str()) {
            return;
        }
        let Some(ws) = self.ws.upgrade() else {
            return;
        };
        let mut hidden_relation_types: Vec<String> =
            self.hidden_relation_type_ids.iter().cloned().collect();
        hidden_relation_types.sort();
        let pinned_islands = self
            .pinned_islands
            .iter()
            .map(|(id, p)| (id.clone(), [p.grid_x, p.grid_y]))
            .collect::<BTreeMap<_, _>>();
        // Nobody moved one: they are laid out the same when they open again.
        let stood_islands = self
            .island_models
            .iter()
            .filter(|m| {
                !self.pinned_islands.is_empty() && !self.pinned_islands.contains_key(&m.island_id)
            })
            .filter_map(|m| {
                let s = self.stood_islands.get(&m.island_id)?;
                let side = if s.side == LayoutSide::Top { -1 } else { 1 };
                Some((m.island_id.clone(), [s.grid_x, s.lift, side]))
            })
            .collect();
        // Where it was not moved to, it need not open again.
        let moved = !self.is_whole();
        let record = OverviewMemory {
            pan: moved.then(|| {
                [
                    (self.pan.x * 10.0).round() / 10.0,
                    (self.pan.y * 10.0).round() / 10.0,
                ]
            }),
            zoom: moved.then(|| (self.zoom * 1000.0).round() / 1000.0),
            lines_on: Some(self.lines_on),
            focus: Some(self.focus_lines),
            line_threshold: Some(self.line_threshold),
            hidden_relation_types,
            pinned_islands,
            stood_islands,
        };
        let value = serialize_overview_memory(&record);
        ws.update(cx, |w, cx| {
            if w.book_id == self.book_id {
                w.set_book_memory(&self.memory_key(), value, cx);
            };
        });
    }

    pub fn reset_view(&mut self, cx: &mut Context<Self>) {
        if dr_ui::touch::is_phone(cx) {
            self.reset_phone_view(cx);
            return;
        }
        self.fit();
        self.persist_overview_memory(cx);
        cx.notify();
    }

    /// All the islands in the middle of the canvas, as large as they fit.
    fn fit(&mut self) {
        let (vw, vh) = self
            .viewport_bounds
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
            .unwrap_or((1080.0, 680.0));
        let room = (vw - CANVAS_FIT_LEFT - CANVAS_FIT_RIGHT).max(240.0);
        let avail_h = (vh - 96.0).max(200.0);

        let b = self.layout_bounds;
        let w = ((b.max_x - b.min_x).max(1) as f32) * CELL_W;
        let h = ((b.max_y - b.min_y).max(1) as f32) * CELL_H;
        let zoom = (room / w)
            .min(avail_h / h)
            .min(IslesLod::Mid.zoom())
            .clamp(ZOOM_MIN, ZOOM_MAX);
        let cx_world = ((b.min_x + b.max_x) as f32 * 0.5) * CELL_W;
        let cy_world = ((b.min_y + b.max_y) as f32 * 0.5) * CELL_H;
        self.zoom = zoom;
        self.pan = point(
            CANVAS_FIT_LEFT + room * 0.5 - cx_world * zoom,
            vh * 0.5 - cy_world * zoom,
        );
        self.whole = Some((self.pan, self.zoom));
    }

    fn is_whole(&self) -> bool {
        self.whole == Some((self.pan, self.zoom))
    }

    /// On a phone the whole of it would be too small to read or to hit: it
    /// is looked at near enough for that, from its upper left on, and moved.
    fn reset_phone_view(&mut self, cx: &mut Context<Self>) {
        let width = self
            .viewport_bounds
            .map_or(393.0, |b| f32::from(b.size.width));
        let b = self.layout_bounds;
        let w = ((b.max_x - b.min_x).max(1) as f32) * CELL_W;
        let zoom = ((width - 2.0 * PHONE_MARGIN) / w).clamp(PHONE_ZOOM.0, PHONE_ZOOM.1);
        let left = ((width - w * zoom) / 2.0).max(PHONE_MARGIN);
        self.zoom = zoom;
        self.pan = point(
            left - b.min_x as f32 * CELL_W * zoom,
            PHONE_MARGIN - b.min_y as f32 * CELL_H * zoom,
        );
        self.persist_overview_memory(cx);
        cx.notify();
    }

    /// However far a finger pushes, some of the nearest island stays in
    /// sight: a phone shows too little round them to find the way back.
    fn keep_in_sight(&mut self) {
        let Some(view) = self.viewport_bounds else {
            return;
        };
        let room = (f32::from(view.size.width), f32::from(view.size.height));
        let held = |pan: f32, from: f32, long: f32, room: f32| {
            let (from, long) = (from * self.zoom, long * self.zoom);
            let seen = IN_SIGHT.min(long);
            pan.clamp(seen - from - long, room - seen - from)
        };
        let near = self
            .island_models
            .iter()
            .filter_map(|model| {
                let at = self.placements.iter().find(|p| p.id == model.island_id)?;
                let (w, h) = (model.width_cells as f32, model.height_cells as f32);
                let to = point(
                    held(self.pan.x, at.grid_x as f32 * CELL_W, w * CELL_W, room.0),
                    held(self.pan.y, at.grid_y as f32 * CELL_H, h * CELL_H, room.1),
                );
                let far = (to.x - self.pan.x).hypot(to.y - self.pan.y);
                Some((far, to))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, to)) = near {
            self.pan = to;
        }
    }

    /// A tap on an entry or on an island's name, on a phone: its card comes
    /// up at the foot, over the lines it has.
    fn show_foot_card(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.foot_card = id.filter(|id| self.book.v3().is_some_and(|v| v.entry(id).is_some()));
        // The entries nothing holds are an island of no entry: no card.
        if self.foot_card.is_none() {
            self.isle_focus = None;
            self.isle_island = None;
        }
        cx.notify();
    }

    fn close_foot_card(&mut self, cx: &mut Context<Self>) {
        self.foot_card = None;
        self.isle_focus = None;
        self.isle_island = None;
        cx.notify();
    }

    fn render_foot_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.foot_card.clone()?;
        let target = entry_target(&id)?;
        let host = PageMenuHost {
            workspace: self.ws.clone(),
            library: self.lib.clone(),
            book_id: self.book_id.clone(),
            book: self.book.clone(),
        };
        let body = dr_shell::v3::card::body(
            &format!("se-foot-card-{id}"),
            &target,
            &host,
            &CardRows::default(),
            window,
            cx,
        );
        // A row that acts closes the card with it.
        let done = cx.entity().downgrade();
        let content = div()
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                let done = done.clone();
                window.defer(cx, move |_, cx| {
                    let _ = done.update(cx, |this, cx| this.close_foot_card(cx));
                });
            })
            .child(body);
        let close = cx.entity().downgrade();
        Some(dr_ui::touch::sheet(
            "se-foot-card",
            content,
            Rc::new(move |_, cx| {
                let _ = close.update(cx, |this, cx| this.close_foot_card(cx));
            }),
            window,
            cx,
        ))
    }

    /// How near the canvas is looked at, on a phone, for one finger; two do
    /// the same where they are ([`Self::pinched`]).
    fn render_zoom_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let at = |id: &'static str, icon, label, f: fn(&mut Self, &mut Context<Self>)| {
            IconButton::new(id, icon)
                .floating()
                .no_tooltip()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| f(this, cx)))
        };
        div()
            .id("se-zoom")
            .debug_selector(|| "se-zoom".into())
            .absolute()
            .right(px(12.0))
            .bottom(px(12.0))
            .occlude()
            .flex()
            .flex_row()
            .gap(px(4.0))
            .child(at(
                "se-zoom-out",
                Icon::Minus,
                t(cx, keys::material_editor::ZOOM_OUT),
                |this, cx| this.zoom_step(1.0 / PHONE_ZOOM_STEP, cx),
            ))
            .child(at(
                "se-zoom-in",
                Icon::Plus,
                t(cx, keys::material_editor::ZOOM_IN),
                |this, cx| this.zoom_step(PHONE_ZOOM_STEP, cx),
            ))
            .child(at(
                "se-reset-btn",
                Icon::Locate,
                t(cx, k_se::RESET),
                |this, cx| this.reset_view(cx),
            ))
            .into_any_element()
    }

    /// Nearer or further, about the middle of the canvas.
    fn zoom_step(&mut self, factor: f32, cx: &mut Context<Self>) {
        if let Some(bounds) = self.viewport_bounds {
            self.scale_about(factor, bounds.center());
            self.keep_in_sight();
            self.persist_overview_memory(cx);
            cx.notify();
        }
    }

    /// Two fingers on the canvas: nearer or further about what is between
    /// them, which goes along with them. Kept once they are off.
    fn pinched(&mut self, e: dr_ui::touch::Pinch, cx: &mut Context<Self>) {
        self.scale_about(e.by, e.from);
        let along = e.to - e.from;
        self.pan = point(
            self.pan.x + f32::from(along.x),
            self.pan.y + f32::from(along.y),
        );
        self.keep_in_sight();
        if e.over {
            self.persist_overview_memory(cx);
        }
        cx.notify();
    }

    /// The sheet opened, grew or turned to another card: once the canvas has
    /// given way to it, what it is open on is panned out from the edge
    /// ([`Self::keep_in_canvas`]).
    pub(crate) fn reveal_beside_island(&mut self) {
        self.reveal_subject = true;
    }

    /// Pans the card or island the sheet is open on back into the canvas,
    /// `width` wide beside the sheet, when its right edge cut it off.
    /// Whether it moved.
    fn keep_in_canvas(&mut self, width: f32, cx: &gpui::App) -> bool {
        if self.peek.read(cx).mode() != PeekMode::Sheet {
            return false;
        }
        let world_x = if let Some(eid) = &self.isle_focus {
            self.element_centers.get(eid).map(|c| c.x)
        } else if let Some(iid) = &self.isle_island {
            self.placements
                .iter()
                .find(|p| &p.id == iid)
                .map(|p| p.grid_x as f32 * CELL_W)
        } else {
            None
        };
        let Some(wx) = world_x else {
            return false;
        };
        let sx = wx * self.zoom + self.pan.x;
        if sx <= width - 40.0 {
            return false;
        }
        let by = sx - (width * 0.55).max(80.0);
        let before = self.revealed_by();
        self.pan.x -= by;
        self.revealed = Some((before + by, self.pan, self.zoom));
        true
    }

    /// How far [`Self::keep_in_canvas`] has moved a canvas not moved since.
    fn revealed_by(&self) -> f32 {
        self.revealed
            .filter(|(_, pan, zoom)| *pan == self.pan && *zoom == self.zoom)
            .map_or(0.0, |(by, ..)| by)
    }

    /// The sheet closed: takes back what [`Self::keep_in_canvas`] did.
    /// Whether it moved.
    fn put_back(&mut self, cx: &gpui::App) -> bool {
        if self.revealed.is_none() || self.peek.read(cx).mode() == PeekMode::Sheet {
            return false;
        }
        let by = self.revealed_by();
        self.revealed = None;
        self.pan.x += by;
        by != 0.0
    }

    pub fn zoom_at(&mut self, factor: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        if self.scale_about(factor, anchor) {
            self.persist_overview_memory(cx);
            cx.notify();
        }
    }

    /// Drawn `factor` times as large, what is at `anchor` in the window
    /// staying there. Whether it changed: it does not past its range.
    fn scale_about(&mut self, factor: f32, anchor: Point<Pixels>) -> bool {
        let old_zoom = self.zoom;
        let new_zoom = (old_zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        if (new_zoom - old_zoom).abs() <= f32::EPSILON {
            return false;
        }
        if let Some(bounds) = self.viewport_bounds {
            let lx = f32::from(anchor.x - bounds.origin.x);
            let ly = f32::from(anchor.y - bounds.origin.y);
            let wx = (lx - self.pan.x) / old_zoom;
            let wy = (ly - self.pan.y) / old_zoom;
            self.pan = point(lx - wx * new_zoom, ly - wy * new_zoom);
        }
        self.zoom = new_zoom;
        true
    }

    pub fn start_relation_from(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        self.cancel_relation(cx);
        self.relation_source = Some(id.to_owned());
        self.isle_focus = Some(id.to_owned());
        self.isle_island = None;
        window.focus(&self.relation_focus, cx);
        cx.notify();
    }

    pub fn dismiss_one_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.relation_source.is_some() || self.relation_draft.is_some() {
            self.cancel_relation(cx);
            return true;
        }
        let direct = self.peek.read(cx).direct_sheet();
        if !direct && self.peek.read(cx).mode() == PeekMode::Sheet {
            self.collapse_island(cx);
            return true;
        }
        if self.isle_focus.is_some() || self.isle_island.is_some() || self.peek.read(cx).is_open() {
            self.close_island(cx);
            return true;
        }
        false
    }

    pub(crate) fn make_page_host(&self) -> Option<PageViewHost> {
        let library = self.lib.clone()?;
        Some(PageViewHost {
            workspace: self.ws.clone(),
            library,
            book_id: self.book_id.clone(),
            book: self.book.clone(),
        })
    }

    pub fn focus_element(
        &mut self,
        id: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.isle_focus = id.clone();
        self.isle_island = None;
        if dr_ui::touch::is_phone(cx) {
            self.show_foot_card(id, cx);
            return;
        }
        let facts = id.as_deref().and_then(|id| self.element_facts(id, cx));
        match facts {
            Some(facts) => {
                self.peek.update(cx, |peek, cx| peek.show(facts, cx));
                self.reveal_beside_island();
            }
            None => self.peek.update(cx, |peek, cx| peek.close(cx)),
        }
        cx.notify();
    }

    pub fn focus_island(
        &mut self,
        id: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.isle_island = id.clone();
        self.isle_focus = None;
        if dr_ui::touch::is_phone(cx) {
            self.show_foot_card(id, cx);
            return;
        }
        let direct_or_sheet = {
            let p = self.peek.read(cx);
            p.direct_sheet() || p.mode() == PeekMode::Sheet
        };
        match id.as_deref().and_then(|id| self.island_facts(id)) {
            Some(facts) if direct_or_sheet => {
                self.peek.update(cx, |peek, cx| peek.show_sheet(facts, cx));
                self.reveal_beside_island();
            }
            _ => self.peek.update(cx, |peek, cx| peek.close(cx)),
        }
        cx.notify();
    }

    /// The author picked an entry on the card: an element here gets the
    /// card, anything else opens in a tab of its own.
    fn pick_from_peek(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.elements.iter().any(|e| e.id == id) {
            self.cancel_relation(cx);
            self.focus_element(Some(id.to_owned()), window, cx);
        } else {
            self.click_entity("entry", id, false, window, cx);
        }
    }

    pub fn grow_island(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        match self.island_subject() {
            Some(IslandSubject::Element(_)) => self.peek.update(cx, |peek, cx| peek.grow(cx)),
            Some(IslandSubject::Island(id)) => {
                let Some(facts) = self.island_facts(&id) else {
                    return;
                };
                self.peek.update(cx, |peek, cx| peek.show_sheet(facts, cx));
            }
            None => return,
        }
        self.reveal_beside_island();
        cx.notify();
    }

    pub fn collapse_island(&mut self, cx: &mut Context<Self>) {
        self.peek.update(cx, |peek, cx| peek.collapse(cx));
        cx.notify();
    }

    pub fn close_island(&mut self, cx: &mut Context<Self>) {
        self.isle_focus = None;
        self.isle_island = None;
        self.peek.update(cx, |peek, cx| peek.close(cx));
        cx.notify();
    }

    pub fn open_island_in_tab(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry_id) = self.subject_entry_id() else {
            return;
        };
        let Ok(parsed_id) = entry_id.parse::<EntryId>() else {
            return;
        };
        let target = Target::Entry {
            id: parsed_id,
            module: None,
        };
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |w, cx| {
                w.open(target, Open::KEEP, cx);
            });
        }
    }

    /// Drops `element_id` onto canonical v3 level `onto_level_id` via G2
    /// `prepare_drop_with`: onto an entry with both switches on it moves in,
    /// and attaches with ⌥ held (`attach`, `kernel-v5.md` §16 「挂名」).
    pub fn drop_element_onto_island(
        &mut self,
        element_id: &str,
        onto_level_id: &str,
        attach: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if crate::is_frozen(cx) {
            return false;
        }
        let Some(lib) = self.lib.clone() else {
            return false;
        };
        let change = match g2_data::prepare_drop_with(
            &self.book,
            element_id,
            onto_level_id,
            false,
            attach,
        ) {
            Ok(change) => change,
            Err(err) => {
                log::warn!("{element_id} does not go onto {onto_level_id}: {err}");
                return false;
            }
        };
        match change.commit(&lib) {
            Ok(_) => {
                self.sync_workspace_book(cx);
                true
            }
            Err(err) => {
                log::warn!("failed to drop element {element_id} onto {onto_level_id}: {err}");
                // It goes back to its island: the window says why.
                let text = t(cx, dr_i18n::keys::common::SAVE_FAILED);
                self.ws.update(cx, |ws, cx| ws.toast_error(text, cx)).ok();
                false
            }
        }
    }

    /// Runs the same New Entry action as the shared card for this level.
    pub fn create_element(&mut self, level_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        let (Some(host), Some(target)) = (self.make_page_host(), entry_target(level_id)) else {
            return;
        };
        let menu = PageMenuHost {
            workspace: host.workspace,
            library: Some(host.library),
            book_id: host.book_id,
            book: host.book,
        };
        if let Some(run) = entry_action(EntryAction::New, &target, &menu, cx) {
            run(window, cx);
        }
    }

    pub fn sync_workspace_book(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = &self.lib else {
            return;
        };
        let Ok(fresh) = Book::load(lib, &self.book_id) else {
            return;
        };
        let fresh_rc = Rc::new(fresh);
        self.book = fresh_rc.clone();
        self.sync_peek_host(cx);
        self.reload_all_headless(cx);
        if let Some(ws) = self.ws.upgrade() {
            let expected_book = self.book_id.clone();
            ws.update(cx, |w, cx| {
                if w.book_id == expected_book {
                    w.book = fresh_rc;
                    cx.notify();
                }
            });
        }
    }

    pub fn set_find_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.find_query = query;
        cx.notify();
    }

    pub fn fly_to_first_find_hit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hits) = self.find_hits() else {
            return;
        };
        if let Some(el) = self.elements.iter().find(|e| hits.contains(&e.id)) {
            let id = el.id.clone();
            self.fly_to_element(&id, window, cx);
        }
    }

    pub fn fly_to_element(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let center = self.element_centers.get(id).map(|c| (c.x, c.y));
        if let Some((wx, wy)) = center {
            let (vw, vh) = self
                .viewport_bounds
                .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
                .unwrap_or((1080.0, 680.0));
            let target_zoom = self.zoom.max(IslesLod::Mid.zoom());
            self.zoom = target_zoom;
            self.pan = point(vw * 0.5 - wx * target_zoom, vh * 0.5 - wy * target_zoom);
        }
        self.focus_element(Some(id.to_owned()), window, cx);
    }

    pub fn toggle_sand_lines(&mut self, cx: &mut Context<Self>) {
        self.lines_on = !self.lines_on;
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub fn focus_lines(&self) -> bool {
        self.focus_lines
    }

    pub fn set_focus_lines(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.focus_lines != on {
            self.focus_lines = on;
            self.persist_overview_memory(cx);
        }
        cx.notify();
    }

    /// While 「聚焦」 is on, the entries whose cards are in sight (any part
    /// of the card, as 0.1 did); `None` when it is off or before the canvas
    /// was first laid out.
    pub fn in_sight(&self) -> Option<HashSet<String>> {
        if !self.focus_lines {
            return None;
        }
        let bounds = self.viewport_bounds?;
        let (vw, vh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let (hw, hh) = (CELL_W * self.zoom / 2.0, CELL_H * self.zoom / 2.0);
        Some(
            self.element_centers
                .iter()
                .filter(|(_, c)| {
                    let (x, y) = (c.x * self.zoom + self.pan.x, c.y * self.zoom + self.pan.y);
                    x + hw >= 0.0 && x - hw <= vw && y + hh >= 0.0 && y - hh <= vh
                })
                .map(|(id, _)| id.clone())
                .collect(),
        )
    }

    /// The pairs of entries a line is drawn between now: the paragraph
    /// lines', then the relations' (`ink` as [`Self::relation_curves`]).
    pub fn drawn_lines(&self, ink: Rgb) -> Vec<(String, String)> {
        let sight = self.in_sight();
        let seen = |a: &str, b: &str| {
            sight
                .as_ref()
                .is_none_or(|s| s.contains(a) && s.contains(b))
        };
        let sand = self.active_sand_pairs_rc();
        let curves = self.relation_curves(ink);
        sand.iter()
            .filter(|p| {
                self.element_centers.contains_key(&p.a) && self.element_centers.contains_key(&p.b)
            })
            .map(|p| (p.a.as_str(), p.b.as_str()))
            .chain(
                curves
                    .iter()
                    .map(|c| (c.from_id.as_str(), c.to_id.as_str())),
            )
            .filter(|(a, b)| seen(a, b))
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .collect()
    }

    pub fn line_threshold(&self) -> u32 {
        self.line_threshold
    }

    pub fn set_line_threshold(&mut self, threshold: u32, cx: &mut Context<Self>) {
        let next = threshold.max(1);
        if self.line_threshold != next {
            self.line_threshold = next;
            self.rebuild_derived_caches();
        }
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        self.persist_overview_memory(cx);
        cx.notify();
    }

    /// Arrows that the graph canvas submitted in its last paint.
    /// Where the canvas is moved to.
    pub fn pan(&self) -> Point<f32> {
        self.pan
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn toggle_relation_type(&mut self, type_id: &str, cx: &mut Context<Self>) {
        if !self.hidden_relation_type_ids.remove(type_id) {
            self.hidden_relation_type_ids.insert(type_id.to_owned());
        }
        self.relations_generation += 1;
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub fn click_entity(
        &mut self,
        kind: &str,
        id: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == "entry" && self.elements.iter().any(|e| e.id == id) {
            if shift || self.relation_source.is_some() {
                self.pick_relation_endpoint(id, window, cx);
                return;
            }
            self.cancel_relation(cx);
            let can_toggle_close = {
                let p = self.peek.read(cx);
                p.direct_sheet() || p.mode() == PeekMode::Peek
            };
            let next = if self.isle_focus.as_deref() == Some(id) && can_toggle_close {
                None
            } else {
                Some(id.to_owned())
            };
            self.focus_element(next, window, cx);
        } else if kind == "entry"
            && let Ok(parsed_id) = id.parse::<EntryId>()
            && let Some(ws) = self.ws.upgrade()
        {
            let target = Target::Entry {
                id: parsed_id,
                module: None,
            };
            ws.update(cx, |w, cx| {
                w.open(target, Open::KEEP, cx);
            });
        }
    }

    pub(crate) fn find_hits(&self) -> Option<HashSet<String>> {
        let q = self.find_query.trim().to_lowercase();
        if q.is_empty() {
            return None;
        }
        let hits = self
            .elements
            .iter()
            .filter(|el| {
                el.name.to_lowercase().contains(&q)
                    || el.aliases.iter().any(|a| a.to_lowercase().contains(&q))
            })
            .map(|el| el.id.clone())
            .collect();
        Some(hits)
    }

    pub(crate) fn neighbourhood(&self) -> Option<HashSet<String>> {
        let focus_id = self
            .isle_focus
            .as_deref()
            .or(self.hovered_element.as_deref())?;
        let present = self.present_element_ids();
        let pairs = self.active_sand_pairs();
        let rel_pairs: Vec<(String, String)> = self
            .relations
            .iter()
            .filter(|r| {
                present.contains(&r.from)
                    && present.contains(&r.to)
                    && !self.hidden_relation_type_ids.contains(&r.relation_type)
            })
            .map(|r| (r.from.clone(), r.to.clone()))
            .collect();
        Some(isle_neighbours(focus_id, pairs, &rel_pairs))
    }

    pub(crate) fn element_color(&self, el: &IslandItem) -> Option<Rgb> {
        el.color.as_deref().and_then(color_of)
    }

    fn on_drag_move(
        &mut self,
        event: &DragMoveEvent<ElementCarryDrag>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.on_canvas(event.event.position) else {
            return;
        };
        // Held and carried off: the card the hold brought goes.
        if self.foot_card.is_some() {
            self.close_foot_card(cx);
        }
        let Point {
            x: world_x,
            y: world_y,
        } = at;
        let drag = event.drag(cx).clone();

        let mut hit_island = None;
        for model in &self.island_models {
            let Some(pl) = self.placements.iter().find(|p| p.id == model.island_id) else {
                continue;
            };
            let bx = pl.grid_x as f32 * CELL_W + ISLAND_GAP_X * 0.5;
            let by = pl.grid_y as f32 * CELL_H;
            let bw = model.width_cells as f32 * CELL_W - ISLAND_GAP_X;
            let bh = model.height_cells as f32 * CELL_H;
            if world_x >= bx
                && world_x <= bx + bw
                && world_y >= by
                && world_y <= by + bh
                && let Some(onto_level) = model.creation_level_id.as_deref()
                && g2_data::drop_target(&self.book, &drag.element_id, onto_level, false).is_some()
            {
                hit_island = Some(model.island_id.clone());
                break;
            }
        }
        if self.drop_island_id != hit_island {
            self.drop_island_id = hit_island;
            cx.notify();
        }
    }

    /// Where on the canvas `position` of the window is.
    fn on_canvas(&self, position: Point<Pixels>) -> Option<Point<f32>> {
        let local = position - self.viewport_bounds?.origin;
        let zoom = self.zoom.max(0.1);
        Some(point(
            (f32::from(local.x) - self.pan.x) / zoom,
            (f32::from(local.y) - self.pan.y) / zoom,
        ))
    }

    fn on_island_drop(
        &mut self,
        drag: &IslandCarryDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.on_canvas(window.mouse_position()) else {
            return;
        };
        let dx_cells = ((at.x - self.pressed.x) / CELL_W).round() as i32;
        let dy_cells = ((at.y - self.pressed.y) / CELL_H).round() as i32;
        if dx_cells == 0 && dy_cells == 0 {
            return;
        }
        self.pin_island(
            &drag.island_id,
            PinnedGrid {
                grid_x: drag.start_grid.grid_x + dx_cells,
                grid_y: drag.start_grid.grid_y + dy_cells,
            },
            cx,
        );
    }

    /// Whether a new entry can be made in `level` (an island's 「+」), as
    /// this snapshot of the book has it: worked out once a snapshot.
    fn can_create_in(&self, level: &str) -> bool {
        let mut cache = self.creatable.borrow_mut();
        if !cache
            .as_ref()
            .is_some_and(|(book, _)| Rc::ptr_eq(book, &self.book))
        {
            *cache = Some((self.book.clone(), HashMap::new()));
        }
        let (_, known) = cache.as_mut().expect("just set");
        *known
            .entry(level.to_owned())
            .or_insert_with(|| g2_data::creation(&self.book, level).is_some())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_isles_canvas(
        &self,
        lod: IslesLod,
        weights: &HashMap<String, f32>,
        neighbourhood: &Option<HashSet<String>>,
        dimmed: &Option<HashSet<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let can_toggle_close = {
            let peek = self.peek.read(cx);
            peek.direct_sheet() || peek.mode() == PeekMode::Peek
        };
        let mut out = Vec::new();
        let by_id: HashMap<&str, &LayoutPlacement> = self
            .placements
            .iter()
            .map(|pl| (pl.id.as_str(), pl))
            .collect();

        // r1206 P: an island or a card wholly outside the canvas is not
        // built (before the canvas's first frame everything is): a heavy
        // book's three hundred cards were laid out and painted every frame
        // of a pan.
        let seen = self
            .viewport_bounds
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)));
        let out_of_sight = |x: f32, y: f32, w: f32, h: f32| {
            seen.is_some_and(|(vw, vh)| {
                x + w < -CULL_ROOM || y + h < -CULL_ROOM || x > vw + CULL_ROOM || y > vh + CULL_ROOM
            })
        };

        // r1206 FH: what a legend holds, measured, so that it keeps to its
        // island's column (`view/legend.rs`).
        let normal = gpui::FontWeight::NORMAL;
        let plus_w = legend::PLUS_MARGIN + 2.0 * legend::CONTROL_PAD_X + legend::PLUS_SIZE.ceil();
        let unpin_w = 2.0 * legend::CONTROL_PAD_X + legend::UNPIN_SIZE.ceil();
        let name_line = legend::line_height(window, legend::NAME_SIZE);
        let empty_text = t(cx, k_empty::CATEGORY_NO_ELEMENTS);
        let empty_w = legend::text_width(window, &empty_text, legend::EMPTY_SIZE, normal);
        let empty_line = legend::line_height(window, legend::EMPTY_SIZE);
        // A group's name: its type follows the zoom no lower than 9 px.
        let group_size = (10.0 * self.zoom).clamp(9.0, 12.0);
        let group_line = legend::line_height(window, group_size);

        for model in &self.island_models {
            let Some(placement) = by_id.get(model.island_id.as_str()) else {
                continue;
            };
            let isl_color = model
                .color
                .as_deref()
                .and_then(color_of)
                .unwrap_or_else(|| p.ink(3));
            let box_x =
                (placement.grid_x as f32 * CELL_W + ISLAND_GAP_X * 0.5) * self.zoom + self.pan.x;
            let box_y = (placement.grid_y as f32 * CELL_H) * self.zoom + self.pan.y;
            let box_w = (model.width_cells as f32 * CELL_W - ISLAND_GAP_X) * self.zoom;
            let box_h = (model.height_cells as f32 * CELL_H) * self.zoom;
            if out_of_sight(box_x, box_y, box_w.max(64.0), box_h.max(36.0)) {
                continue;
            }
            let col_step = card_col_step(model.width_cells);
            let is_drop = self.drop_island_id.as_deref() == Some(model.island_id.as_str());
            let isl_name: SharedString = if model.title.trim().is_empty() {
                t(cx, k_se::UNNAMED_CATEGORY)
            } else {
                SharedString::from(model.title.clone())
            };
            let isl_id = model.island_id.clone();

            let mut children: Vec<AnyElement> = Vec::new();

            let isl_id_click = isl_id.clone();
            let create_level_opt = model
                .creation_level_id
                .clone()
                .filter(|lid| !model.is_uncategorized && self.can_create_in(lid));
            let is_island_pinned = self.pinned_islands.contains_key(&isl_id);
            let unpin_isl_id = isl_id.clone();
            let island_drag = IslandCarryDrag {
                island_id: isl_id.clone(),
                title: isl_name.to_string(),
                color: Some(isl_color),
                start_grid: PinnedGrid {
                    grid_x: placement.grid_x,
                    grid_y: placement.grid_y,
                },
            };
            let count_text = SharedString::from(model.total_elements.to_string());
            let fit = {
                let controls = if is_island_pinned {
                    legend::GAP + unpin_w
                } else {
                    0.0
                } + if create_level_opt.is_some() {
                    legend::GAP + plus_w
                } else {
                    0.0
                };
                legend::fit(
                    legend::room(model.width_cells as f32 * CELL_W * self.zoom),
                    legend::Parts {
                        name: legend::text_width(
                            window,
                            &isl_name,
                            legend::NAME_SIZE,
                            gpui::FontWeight::MEDIUM,
                        ),
                        count: legend::text_width(window, &count_text, legend::COUNT_SIZE, normal),
                        controls,
                    },
                )
            };
            let create_level_opt = create_level_opt.filter(|_| fit.controls);
            let legend = div()
                .id(ElementId::Name(format!("se-cat-legend-{isl_id}").into()))
                .debug_selector({
                    let isl_id = isl_id.clone();
                    move || format!("se-cat-legend-{isl_id}")
                })
                .px(px(legend::PAD_X))
                .py(px(legend::PAD_Y))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(legend::GAP))
                .cursor_grab()
                .on_drag(island_drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let next = if this.isle_island.as_deref() == Some(isl_id_click.as_str())
                        && can_toggle_close
                    {
                        None
                    } else {
                        Some(isl_id_click.clone())
                    };
                    this.focus_island(next, window, cx);
                }))
                .child(
                    KindMark::new(
                        ElementId::Name(format!("se-cat-mark-{isl_id}").into()),
                        model.sand_kind,
                    )
                    .color(isl_color)
                    .scale(legend::MARK / 14.0),
                )
                .when(fit.name != legend::Name::Hidden, |el| {
                    el.child(
                        div()
                            .debug_selector({
                                let isl_id = isl_id.clone();
                                move || format!("se-cat-name-{isl_id}")
                            })
                            .flex_none()
                            .text_size(px(legend::NAME_SIZE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.ink(1).solid())
                            .map(|el| match fit.name {
                                legend::Name::Cut(w) => el.w(px(w)).truncate(),
                                _ => el,
                            })
                            .child(isl_name.clone()),
                    )
                })
                .when(fit.count, |el| {
                    el.child(
                        div()
                            .debug_selector({
                                let isl_id = isl_id.clone();
                                move || format!("se-cat-count-{isl_id}")
                            })
                            .flex_none()
                            .text_size(px(legend::COUNT_SIZE))
                            .text_color(p.ink(3).solid())
                            .child(count_text),
                    )
                })
                .when(is_island_pinned && fit.controls, |el| {
                    let unpin_tip = t(cx, keys::shell_ui::UNPIN_ISLAND);
                    el.child(
                        div()
                            .id(ElementId::Name(format!("se-cat-unpin-{isl_id}").into()))
                            .debug_selector({
                                let isl_id = isl_id.clone();
                                move || format!("se-cat-unpin-{isl_id}")
                            })
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(legend::CONTROL_PAD_X))
                            .py(px(2.0))
                            .rounded(px(radius::SM))
                            .hover(|s| s.bg(p.wash_hover()))
                            .cursor_pointer()
                            .aria_label(unpin_tip.clone())
                            .tooltip(dr_ui::components::tooltip::tooltip(unpin_tip))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.unpin_island(&unpin_isl_id, cx);
                            }))
                            .child(sand::icon(
                                Icon::Close,
                                legend::UNPIN_SIZE,
                                p.accent.solid(),
                            )),
                    )
                })
                .when_some(create_level_opt, |el, level_id| {
                    let add_group = SharedString::from(format!("se-cat-new-el-grp-{isl_id}"));
                    el.child(
                        div()
                            .id(ElementId::Name(format!("se-cat-new-el-{isl_id}").into()))
                            .group(add_group.clone())
                            .debug_selector({
                                let isl_id = isl_id.clone();
                                move || format!("se-cat-new-el-{isl_id}")
                            })
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .ml(px(legend::PLUS_MARGIN))
                            .px(px(legend::CONTROL_PAD_X))
                            .py(px(2.0))
                            .rounded(px(radius::SM))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.wash_hover()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.create_element(&level_id, window, cx);
                            }))
                            .child(
                                sand::icon(Icon::Plus, legend::PLUS_SIZE, p.ink(3).solid())
                                    .group_hover(add_group, |s| s.text_color(p.ink(1).solid())),
                            ),
                    )
                })
                .into_any_element();
            children.push(legend);

            // r1206 FH: a group's name keeps between the legend and its
            // first row of cards; zoomed far out it is hidden. When a group
            // represents a nested level, clicking it opens that level in the
            // temporary editor sheet (2026-12-09).
            let legend_h = legend::legend_height(fit, name_line);
            for (g_idx, g) in model.groups.iter().enumerate() {
                if let (Some(top_px), Some(gname)) = (g.header_top_px, &g.group_name) {
                    let gname = SharedString::from(gname.clone());
                    let top = top_px * self.zoom;
                    let cards = (g.card_rows_top_px + 3.0) * self.zoom;
                    let ink = legend::ink(window, &gname, group_size, group_line);
                    if !legend::group_fits(top, ink, legend_h, cards) {
                        continue;
                    }
                    let sel_isl = isl_id.clone();
                    let header_id =
                        ElementId::Name(format!("se-cat-group-{isl_id}-{g_idx}").into());
                    let base = div()
                        .id(header_id)
                        .debug_selector(move || format!("se-cat-group-{sel_isl}-{g_idx}"))
                        .absolute()
                        .left(px(6.0))
                        .top(px(top))
                        .text_size(px(group_size))
                        .text_color(p.ink(3).solid())
                        .child(gname);
                    let header = if let Some(gid) = g.group_level_id.clone() {
                        let is_focused = self.isle_island.as_deref() == Some(gid.as_str());
                        base.px(px(4.0))
                            .ml(px(-4.0))
                            .rounded(px(radius::SM))
                            .cursor_pointer()
                            .when(is_focused, |d| {
                                d.bg(isl_color.alpha(0.14)).text_color(p.ink(1).solid())
                            })
                            .hover(|s| s.bg(p.wash_hover()).text_color(p.ink(1).solid()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let next = if this.isle_island.as_deref() == Some(gid.as_str())
                                    && can_toggle_close
                                {
                                    None
                                } else {
                                    Some(gid.clone())
                                };
                                this.focus_island(next, window, cx);
                            }))
                            .into_any_element()
                    } else {
                        base.into_any_element()
                    };
                    children.push(header);
                }
            }

            // The island's cards, painted as one layer (`view/layer.rs`).
            let mut cards: Vec<AnyElement> = Vec::new();
            for (g_idx, g) in model.groups.iter().enumerate() {
                for (idx, element) in g.items.iter().enumerate() {
                    let col = idx % model.width_cells;
                    let row_offset = idx / model.width_cells;
                    let cell_left = (col as f32 * col_step + 3.0) * self.zoom;
                    let cell_top =
                        (g.card_rows_top_px + row_offset as f32 * CELL_H + 3.0) * self.zoom;
                    let cell_w = ((col_step - 6.0) * self.zoom).max(18.0);
                    let cell_h = ((CELL_H - 6.0) * self.zoom).max(18.0);
                    if out_of_sight(box_x + cell_left, box_y + cell_top, cell_w, cell_h) {
                        continue;
                    }

                    let card_color = self.element_color(element).unwrap_or(isl_color);
                    let is_focused = self.isle_focus.as_deref() == Some(element.id.as_str());

                    let is_neighbour = neighbourhood
                        .as_ref()
                        .is_some_and(|set| set.contains(&element.id));
                    let is_dim =
                        !is_focused && dimmed.as_ref().is_some_and(|set| set.contains(&element.id));
                    let weight = weights.get(&element.id).copied().unwrap_or(0.0);
                    let mark_sz = match lod {
                        IslesLod::Far => 7.0 + weight * 8.0,
                        IslesLod::Mid => 11.0,
                        IslesLod::Near => 12.0,
                    };

                    let el_id = element.id.clone();
                    let el_name = element.name.clone();
                    let el_summary = element.summary.clone();
                    let drag_payload = ElementCarryDrag {
                        element_id: el_id.clone(),
                        element_name: el_name.clone(),
                        color: Some(card_color),
                    };

                    let is_origin = self.relation_source.as_deref() == Some(element.id.as_str());
                    let border_c = if is_origin {
                        p.accent.solid()
                    } else if is_focused {
                        card_color.solid()
                    } else if is_neighbour {
                        card_color.alpha(0.55)
                    } else {
                        card_color.alpha(0.18)
                    };

                    // Scope card ElementId by `(island_id, g_idx, el_id)` so accepted-membership
                    // cards never collide with resident cards on another island.
                    let card_dom_id = format!("se-isles-card-{isl_id}-{g_idx}-{el_id}");
                    let card_mark_id = format!("se-isles-mark-{isl_id}-{g_idx}-{el_id}");
                    let hover_id = el_id.clone();
                    let hover_title = el_name.clone();
                    let hover_cat = isl_name.clone();
                    let hover_summary = el_summary.clone();
                    let hover_kind = element.sand_kind;
                    let hover_mentions = self
                        .cooccurrences
                        .mentions
                        .get(&el_id)
                        .copied()
                        .unwrap_or(0);
                    let mark =
                        KindMark::new(ElementId::Name(card_mark_id.into()), element.sand_kind)
                            .color(card_color)
                            .scale(mark_sz / 14.0);
                    let name = (lod != IslesLod::Far).then(|| {
                        div()
                            .text_size(px(card_name_size(self.zoom)))
                            .text_color(p.ink(1).solid())
                            .truncate()
                            .child(SharedString::from(el_name))
                    });
                    let card_inner = if lod == IslesLod::Near && !el_summary.trim().is_empty() {
                        div()
                            .size_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(mark)
                                    .children(name),
                            )
                            .child({
                                let summary_size = (card_name_size(self.zoom) - 2.0).max(10.0);
                                div()
                                    .mt(px(2.0))
                                    .type_px(summary_size, summary_size + 4.0)
                                    .text_color(p.ink(3).solid())
                                    .truncate()
                                    .child(SharedString::from(el_summary))
                            })
                    } else {
                        row_face(mark, name)
                    };
                    let hover_card_id = format!("se-isles-hc-{isl_id}-{g_idx}-{el_id}");
                    let card_hover = match (self.ws.upgrade(), el_id.parse::<EntryId>().ok()) {
                        // Under a finger its card is the canvas's own.
                        _ if theme.touch() => card_inner.into_any_element(),
                        (Some(ws), Some(entry_id)) => dr_shell::workspace::page_hover_card(
                            hover_card_id,
                            card_inner,
                            &Target::Entry {
                                id: entry_id,
                                module: None,
                            },
                            &ws,
                            dr_shell::pages::CardRows::default(),
                            cx,
                        ),
                        _ => HoverCard::new(
                            ElementId::Name(hover_card_id.into()),
                            card_inner,
                            move |_, cx| {
                                let mut body = CardBody::new(
                                    ElementId::Name(format!("se-hc-body-{hover_title}").into()),
                                    hover_title.clone(),
                                )
                                .mark(hover_kind, Some(card_color))
                                .meta(hover_cat.clone());
                                if hover_mentions > 0 {
                                    body = body.count(tf(
                                        cx,
                                        keys::super_element::isles::island::MENTIONS,
                                        &[("count", &hover_mentions)],
                                    ));
                                }
                                if !hover_summary.trim().is_empty() {
                                    body = body.summary(hover_summary.clone());
                                }
                                body.into_any_element()
                            },
                        )
                        .into_any_element(),
                    };
                    let glass_id =
                        ElementId::Name(format!("se-isles-glass-{isl_id}-{g_idx}-{el_id}").into());
                    let glass_state = glass::use_state(
                        glass_id,
                        glass::Kind::Hidden,
                        glass::Mode::default(),
                        false,
                        theme,
                        window,
                        cx,
                    );
                    let show_glass = glass_state.read(cx).is_visible(dr_ui::anim::now());
                    let glass_hover = glass_state.clone();
                    let card = div()
                        .id(ElementId::Name(card_dom_id.into()))
                        .role(gpui::Role::Button)
                        .aria_label(SharedString::from(element.name.clone()))
                        .absolute()
                        .left(px(cell_left))
                        .top(px(cell_top))
                        .w(px(cell_w))
                        .h(px(cell_h))
                        .px(px(5.0))
                        .py(px(3.0))
                        .rounded(px(radius::SM))
                        .when(is_origin, |d| d.border_2())
                        .when(!is_origin, |d| d.border(px(surface::HAIRLINE)))
                        .border_color(border_c)
                        .when(is_focused || is_origin, |d| d.bg(card_color.alpha(0.12)))
                        .when(is_dim, |d| d.opacity(0.32))
                        .cursor_pointer()
                        .overflow_hidden()
                        .when(show_glass, |d| {
                            d.child(glass::layer(
                                glass_state,
                                glass::Spec::new(glass::Tone::Clear, radius::SM)
                                    .ground(glass::Ground::Uneven),
                                theme,
                            ))
                        })
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            // A finger points at nothing.
                            if dr_ui::touch::is_phone(cx) {
                                return;
                            }
                            let glass_changed = glass_hover.update(cx, |s, _| s.set_hover(*over));
                            let mut changed = glass_changed;
                            if *over {
                                if this.hovered_element.as_deref() != Some(hover_id.as_str()) {
                                    this.hovered_element = Some(hover_id.clone());
                                    changed = true;
                                }
                            } else if this.hovered_element.as_deref() == Some(hover_id.as_str()) {
                                this.hovered_element = None;
                                changed = true;
                            }
                            if changed {
                                cx.notify();
                            }
                        }))
                        .debug_selector({
                            let el_id = el_id.clone();
                            move || format!("se-isles-card-{el_id}")
                        })
                        .on_drag(drag_payload, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_click(
                            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.click_entity(
                                    "entry",
                                    &el_id,
                                    event.modifiers().shift,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child(card_hover)
                        .when(theme.touch(), |el| {
                            let (weak, id) = (cx.entity().downgrade(), element.id.clone());
                            el.child(dr_ui::touch::on_hold(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.focus_element(Some(id.clone()), window, cx)
                                });
                            }))
                            .child(dr_ui::touch::carried())
                        })
                        .into_any_element();
                    cards.push(card);
                }
            }
            if !cards.is_empty() {
                // Placed as the cards were: inside the island's border.
                children.push(
                    layer::Layer(
                        div()
                            .absolute()
                            .inset_0()
                            .children(cards)
                            .into_any_element(),
                    )
                    .into_any_element(),
                );
            }

            // r1206 FH: one line, and only where the box holds it.
            if model.total_elements == 0
                && legend::empty_fits(
                    box_w.max(64.0),
                    box_h.max(36.0),
                    empty_w,
                    legend_h,
                    empty_line,
                )
            {
                children.push(
                    div()
                        .debug_selector({
                            let isl_id = isl_id.clone();
                            move || format!("se-cat-empty-{isl_id}")
                        })
                        .mt(px(legend::EMPTY_TOP))
                        .px(px(legend::PAD_X))
                        .text_size(px(legend::EMPTY_SIZE))
                        .text_color(p.ink(3).solid())
                        .whitespace_nowrap()
                        .child(empty_text.clone())
                        .into_any_element(),
                );
            }

            let target_level_drop = model.creation_level_id.clone();
            let is_island_focused = self.isle_island.as_deref() == Some(model.island_id.as_str());
            let island_box = div()
                .id(ElementId::Name(format!("se-category-box-{isl_id}").into()))
                .debug_selector({
                    let isl_id = isl_id.clone();
                    move || format!("se-category-box-{isl_id}")
                })
                .absolute()
                .left(px(box_x))
                .top(px(box_y))
                .w(px(box_w.max(64.0)))
                .h(px(box_h.max(36.0)))
                .rounded(px(radius::MD))
                .border(px(dr_ui::tokens::surface::INDICATOR))
                .border_color(if is_drop || is_island_focused {
                    isl_color.solid()
                } else {
                    isl_color.alpha(0.38)
                })
                .bg(if is_drop {
                    isl_color.alpha(0.10)
                } else {
                    p.paper.alpha(0.75)
                })
                .on_drop(
                    cx.listener(move |this, drag: &ElementCarryDrag, window, cx| {
                        this.drop_island_id = None;
                        if let Some(onto_level) = target_level_drop.as_deref() {
                            let attach = window.modifiers().alt;
                            let _ = this.drop_element_onto_island(
                                &drag.element_id,
                                onto_level,
                                attach,
                                cx,
                            );
                        }
                    }),
                )
                .children(children)
                .into_any_element();
            out.push(island_box);
        }

        out
    }

    /// The relation curves the canvas draws, in `ink`: worked out again
    /// only when the relations, the hidden kinds, the entries on the
    /// canvas, the cards' places or the ink changed (r1206 P2).
    pub fn relation_curves(&self, ink: Rgb) -> Rc<[RelationCurve]> {
        let mut cache = self.relation_curves.borrow_mut();
        if let Some(known) = cache.as_ref()
            && known.relations == self.relations_generation
            && known.centers == self.centers_generation
            && known.ink == ink
        {
            return known.curves.clone();
        }
        let curves: Rc<[RelationCurve]> = self.build_relation_curves(ink).into();
        *cache = Some(RelationCurves {
            relations: self.relations_generation,
            centers: self.centers_generation,
            ink,
            curves: curves.clone(),
        });
        curves
    }

    /// The 「正文同段」 curves of `pairs` in the world, at the cards'
    /// places now: worked out again only when either changed (r1206 P2).
    fn sand_curves(&self, pairs: &Rc<[IslePair]>) -> Rc<[SandCurve]> {
        let mut cache = self.sand_curves.borrow_mut();
        if let Some(known) = cache.as_ref()
            && Rc::ptr_eq(&known.pairs, pairs)
            && known.centers == self.centers_generation
        {
            return known.curves.clone();
        }
        let most = pairs.iter().map(|sp| sp.count).max().unwrap_or(1).max(1);
        let curves: Rc<[SandCurve]> = pairs
            .iter()
            .enumerate()
            .filter_map(|(at, pair)| {
                let a = self.element_centers.get(&pair.a)?;
                let b = self.element_centers.get(&pair.b)?;
                let ((x0, y0), (x2, y2)) = ((a.x, a.y), (b.x, b.y));
                let dx = x2 - x0;
                let dy = y2 - y0;
                let raw_strength = ((pair.count as f32) / (most as f32)).clamp(0.0, 1.0);
                let bucket = ((raw_strength * ((SAND_BUCKETS - 1) as f32)).round() as usize)
                    .min(SAND_BUCKETS - 1);
                Some(SandCurve {
                    from: (x0, y0),
                    ctrl: ((x0 + x2) * 0.5 - dy * 0.08, (y0 + y2) * 0.5 + dx * 0.08),
                    to: (x2, y2),
                    pair: at,
                    bucket,
                })
            })
            .collect();
        *cache = Some(SandCurves {
            pairs: pairs.clone(),
            centers: self.centers_generation,
            curves: curves.clone(),
        });
        curves
    }

    fn render_lines_canvas(
        &self,
        sand_pairs: Rc<[IslePair]>,
        curves: Rc<[RelationCurve]>,
        sight: Option<Rc<HashSet<String>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Canvas<()> {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let sand_color = p.ink(3).solid();
        let zoom = self.zoom;
        let pan = self.pan;
        let sand = self.sand_curves(&sand_pairs);
        let active_id = self
            .isle_focus
            .clone()
            .or_else(|| self.hovered_element.clone());

        canvas(
            move |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin;
                // Lines are cut to what the canvas can show of them.
                let in_sight = window.content_mask().bounds;
                let to_screen = |wx: f32, wy: f32| -> Point<Pixels> {
                    point(
                        origin.x + px(wx * zoom + pan.x),
                        origin.y + px(wy * zoom + pan.y),
                    )
                };
                // 「聚焦」: only between cards in sight.
                let seen = |a: &str, b: &str| {
                    sight
                        .as_ref()
                        .is_none_or(|s| s.contains(a) && s.contains(b))
                };

                // 1. Prose shared-paragraph sand lines (`正文同段`), as wide and as dark as
                //    their `(strength_bucket, touches_active)`.
                let has_active = active_id.is_some();
                let looks: [(Pixels, Hsla); SAND_BUCKETS * 2] = std::array::from_fn(|slot| {
                    let strength = ((slot / 2) as f32) / ((SAND_BUCKETS - 1) as f32);
                    let touches = slot % 2 == 1;
                    let mut alpha = 0.18 + strength * 0.42;
                    if has_active {
                        alpha = if touches {
                            (alpha * 1.7).min(0.90)
                        } else {
                            alpha * 0.15
                        };
                    }
                    let stroke_w = (1.2 + strength * 2.0).clamp(1.0, 3.2);
                    (px(stroke_w), sand_color.alpha(alpha))
                });
                for curve in sand.iter() {
                    let pair = &sand_pairs[curve.pair];
                    if !seen(&pair.a, &pair.b) {
                        continue;
                    }
                    let p0 = to_screen(curve.from.0, curve.from.1);
                    let p2 = to_screen(curve.to.0, curve.to.1);
                    let ctrl = to_screen(curve.ctrl.0, curve.ctrl.1);
                    let touches = active_id
                        .as_deref()
                        .is_some_and(|aid| pair.a == aid || pair.b == aid);
                    let (width, color) = looks[curve.bucket * 2 + usize::from(touches)];
                    if let Some(path) = strokes::stroked(width, p0, ctrl, p2, in_sight) {
                        window.paint_path(path, color);
                    }
                }

                // 2. Canonical relation arcs.
                for edge in curves.iter().filter(|e| seen(&e.from_id, &e.to_id)) {
                    let is_selected = active_id
                        .as_deref()
                        .is_some_and(|aid| edge.from_id == aid || edge.to_id == aid);
                    let alpha = if is_selected {
                        0.96
                    } else if active_id.is_some() {
                        0.18
                    } else {
                        0.80
                    };
                    let stroke_w = if is_selected { 2.2 } else { 1.5 };
                    let from = to_screen(edge.p0.x_f32(), edge.p0.y_f32());
                    let ctrl = to_screen(edge.ctrl.x_f32(), edge.ctrl.y_f32());
                    let to = to_screen(edge.p2.x_f32(), edge.p2.y_f32());
                    if let Some(path) = strokes::stroked(px(stroke_w), from, ctrl, to, in_sight) {
                        window.paint_path(path, edge.color.alpha(alpha));
                    }
                }
            },
        )
        .size_full()
    }
}

/// A card's face when it shows no summary (r1206 P2): one box holding the
/// kind mark and (but at [`IslesLod::Far`]) the name after it, in a row
/// halfway down. It was a column centring that row over the summary
/// ([`IslesLod::Near`]); with no summary the column held the row alone, one
/// box more for each of the three hundred cards a heavy book shows, laid
/// out and painted every frame of a pan or a zoom, for the same places.
/// The size of a card's name at `zoom`: `11.5 × zoom` within 10–14, to the
/// nearest half pixel (r1206 P2). Each wheel step of a zoom made every name
/// a size never laid out before, so the frames of a zoom with names in
/// sight laid them all out and drew their glyphs afresh; in half-pixel
/// steps the sizes come round again (a heavy book's zoom p95 8.6 → 7.6 ms).
fn card_name_size(zoom: f32) -> f32 {
    ((11.5 * zoom).clamp(10.0, 14.0) * 2.0).round() / 2.0
}

fn row_face(mark: impl IntoElement, name: Option<gpui::Div>) -> gpui::Div {
    div()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(mark)
        .children(name)
}

impl Render for ElementOverview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let lod = isles_lod(self.zoom);
        let neighbourhood = self.neighbourhood();
        let find_hits = self.find_hits();
        let keep_set = find_hits.as_ref().or(neighbourhood.as_ref());
        let dimmed: Option<HashSet<String>> = keep_set.map(|keep| {
            self.elements
                .iter()
                .filter(|e| !keep.contains(&e.id))
                .map(|e| e.id.clone())
                .collect()
        });
        let sand_pairs = self.active_sand_pairs_rc();
        let curves = self.relation_curves(p.ink(2));
        let world_items = self.render_isles_canvas(
            lod,
            &self.cached_mark_weights,
            &neighbourhood,
            &dimmed,
            window,
            cx,
        );
        let sight = self.in_sight().map(Rc::new);
        let lines_canvas = self.render_lines_canvas(sand_pairs, curves, sight, window, cx);

        let legend = self.render_legend(window, cx);
        let island = self.render_floating_island(window, cx);
        let relation_composer = self.render_relation_composer(window, cx);
        if cx.has_active_drag() {
            self.foot_card = None;
        }
        let foot_card = self.render_foot_card(window, cx);

        let entity = cx.entity();
        let bounds_probe = canvas(
            move |bounds, _, cx| {
                let moved = entity.update(cx, |this, cx| {
                    let before = this.viewport_bounds.replace(bounds);
                    if dr_ui::touch::is_phone(cx) {
                        if !this.fitted && this.memory_loaded_for.is_some() {
                            this.fitted = true;
                            this.reset_phone_view(cx);
                            return true;
                        }
                    } else if before.is_none_or(|b| b.size != bounds.size) && this.is_whole() {
                        this.fit();
                        return true;
                    }
                    let reveal = std::mem::take(&mut this.reveal_subject);
                    this.put_back(cx)
                        || reveal && this.keep_in_canvas(f32::from(bounds.size.width), cx)
                });
                if moved {
                    let entity = entity.clone();
                    cx.defer(move |cx| entity.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .size_full();

        let relation_banner = self
            .relation_source
            .as_ref()
            .filter(|_| self.relation_draft.is_none())
            .map(|src_id| {
                let src_name = self
                    .elements
                    .iter()
                    .find(|e| &e.id == src_id)
                    .map(|e| e.name.clone())
                    .or_else(|| {
                        self.book
                            .v3()
                            .and_then(|v| v.entry(src_id))
                            .map(|e| e.title.clone())
                    })
                    .unwrap_or_default();
                let banner_text = format!(
                    "{src_name} — {}",
                    t(cx, keys::shell_ui::PICK_RELATION_TARGET)
                );
                paper::flat_surface(
                    p.paper,
                    div()
                        .id("se-relation-source-banner")
                        .absolute()
                        .top(px(14.0))
                        .left(px(16.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(radius::MD))
                        .border(px(surface::HAIRLINE))
                        .border_color(p.accent.alpha(0.55))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(1).solid())
                                .child(SharedString::from(banner_text)),
                        )
                        .child(
                            Button::new("se-relation-banner-cancel", t(cx, keys::common::CANCEL))
                                .text()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_relation(cx))),
                        ),
                )
                .into_any_element()
            });

        let viewport = div()
            .id("se-viewport")
            .debug_selector(|| "se-viewport".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .on_drag_move::<ElementCarryDrag>(cx.listener(Self::on_drag_move))
            .on_drop(cx.listener(|this, drag: &IslandCarryDrag, window, cx| {
                this.on_island_drop(drag, window, cx);
            }))
            .on_drop(cx.listener(|this, _: &ElementCarryDrag, _window, cx| {
                this.drop_island_id = None;
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                    if let Some(at) = this.on_canvas(event.position) {
                        this.pressed = at;
                    }
                    // A finger's press is a tap, or carries a card off: it
                    // moves the canvas by `moves_freely` alone.
                    if dr_ui::touch::is_phone(cx) {
                        return;
                    }
                    this.pan_drag = Some((event.position, this.pan));
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _window, cx| {
                    if let Some((start_pos, start_pan)) = this.pan_drag {
                        if cx.has_active_drag() {
                            // The press carried an island or a card off: the
                            // canvas stays, back from the point or two it
                            // went before that showed.
                            this.pan_drag = None;
                            this.pan = start_pan;
                            cx.notify();
                        } else if event.pressed_button == Some(MouseButton::Left) {
                            let dx = f32::from(event.position.x - start_pos.x);
                            let dy = f32::from(event.position.y - start_pos.y);
                            this.pan = point(start_pan.x + dx, start_pan.y + dy);
                            cx.notify();
                        } else {
                            this.pan_drag = None;
                            this.persist_overview_memory(cx);
                        }
                    }
                }),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !*over && this.hovered_element.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _window, cx| {
                    if this.pan_drag.take().is_some() {
                        this.persist_overview_memory(cx);
                    }
                }),
            )
            // On a phone `pinches` hears of two fingers.
            .when(!theme.touch(), |el| {
                el.on_pinch(cx.listener(|this, event: &PinchEvent, _window, cx| {
                    let factor = (1.0 + event.delta).clamp(0.7, 1.4);
                    this.zoom_at(factor, event.position, cx);
                    cx.stop_propagation();
                }))
            })
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                let delta = match event.delta {
                    ScrollDelta::Pixels(p) => point(f32::from(p.x), f32::from(p.y)),
                    ScrollDelta::Lines(l) => point(l.x * 24.0, l.y * 24.0),
                };
                if event.modifiers.platform || event.modifiers.control {
                    let factor = (1.0 - delta.y * 0.003).clamp(0.8, 1.25);
                    this.zoom_at(factor, event.position, cx);
                } else {
                    this.pan = point(this.pan.x + delta.x, this.pan.y + delta.y);
                    this.persist_overview_memory(cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .when(theme.touch(), |el| {
                let weak = cx.entity().downgrade();
                let two = weak.clone();
                el.child(dr_ui::touch::moves_freely(move |by, over, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.pan =
                            point(this.pan.x + f32::from(by.x), this.pan.y + f32::from(by.y));
                        this.keep_in_sight();
                        if over {
                            this.persist_overview_memory(cx);
                        }
                        cx.notify();
                    });
                }))
                .child(dr_ui::touch::pinches("se-viewport", move |e, _, cx| {
                    let _ = two.update(cx, |this, cx| this.pinched(e, cx));
                }))
            })
            .child(div().absolute().inset_0().child(bounds_probe))
            .child(div().absolute().inset_0().child(lines_canvas))
            .children(world_items)
            .when(self.island_models.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(3).solid())
                        .child(t(cx, k_empty::NO_CATEGORIES)),
                )
            })
            .child(legend)
            .children(theme.touch().then(|| self.render_zoom_buttons(cx)))
            .children(foot_card)
            .children(relation_banner)
            .children(island)
            .children(relation_composer);

        div()
            .size_full()
            .track_focus(&self.relation_focus)
            .on_action(cx.listener(|this, _: &dr_shell::actions::Dismiss, _, cx| {
                if this.dismiss_one_layer(cx) {
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .child(dr_view_peek::with_sheet(
                paper::flat_surface(p.paper, viewport).into_any_element(),
                Some(self.peek.clone()),
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use dr_ui::components::HoverCard;
    use gpui::{
        AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, div, px,
    };

    use super::{card_name_size, layer::Layer, row_face};

    /// r1206 P2: a card's name takes its size in half-pixel steps, so that a
    /// zoom (each wheel step ×1.036) lands on a size already laid out more
    /// often; it stays within a quarter pixel of `11.5 × zoom` and inside
    /// 10–14 as before.
    #[test]
    fn a_name_is_sized_in_half_pixel_steps() {
        for step in 0..=400 {
            let zoom = 0.4 + step as f32 * 0.004;
            let size = card_name_size(zoom);
            let exact = (11.5 * zoom).clamp(10.0, 14.0);
            assert_eq!((size * 2.0).fract(), 0.0, "zoom {zoom}: {size}");
            assert!(
                (size - exact).abs() <= 0.25,
                "zoom {zoom}: {size} for {exact}"
            );
            assert!((10.0..=14.0).contains(&size), "zoom {zoom}: {size}");
        }
    }

    /// Two islands as `render_isles_canvas` builds them, the cards straight
    /// in the island's box and in their layer.
    struct Islands;

    impl Render for Islands {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let cards = |tag: &'static str| {
                [(3.0, 30.0), (93.0, 30.0), (3.0, 64.0)]
                    .into_iter()
                    .enumerate()
                    .map(move |(n, (left, top))| {
                        div()
                            .debug_selector(move || format!("{tag}-{n}"))
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px(84.0))
                            .h(px(28.0))
                            .border_1()
                            .into_any_element()
                    })
            };
            let island = |left: f32| {
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(12.0))
                    .w(px(190.0))
                    .h(px(110.0))
                    .border_1()
                    .child(div().px(px(6.0)).py(px(2.0)).child("岛"))
            };
            div()
                .size_full()
                .relative()
                .child(island(0.0).children(cards("before")))
                .child(
                    island(300.0).child(Layer(
                        div()
                            .absolute()
                            .inset_0()
                            .children(cards("after"))
                            .into_any_element(),
                    )),
                )
        }
    }

    #[gpui::test]
    fn cards_in_their_layer_sit_where_they_did(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Islands);
        vcx.run_until_parked();
        for (was, is) in [
            ("before-0", "after-0"),
            ("before-1", "after-1"),
            ("before-2", "after-2"),
        ] {
            let before = vcx.debug_bounds(was).expect("drawn");
            let after = vcx.debug_bounds(is).expect("drawn");
            assert_eq!(before.size, after.size, "{is}");
            assert_eq!(before.origin.y, after.origin.y, "{is}");
            assert_eq!(before.origin.x + px(300.0), after.origin.x, "{is}");
        }
    }

    /// A card's face with no summary as it was before r1206 P2: a column
    /// centring a row that holds the mark and (but at Far) the name.
    fn as_before(mark: AnyElement, name: Option<gpui::Div>) -> gpui::Div {
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_center()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(mark)
                    .children(name),
            )
    }

    /// Two island cards framed as `render_isles_canvas` frames them, one
    /// with each face; a box the mark's size stands in for the mark (a
    /// mark takes its slot's room: `dr-ui`'s `tests/kind_mark.rs`).
    struct Cards {
        cell_h: f32,
        slot: f32,
        /// The name's text size, or none (Far: the mark alone).
        named: Option<f32>,
    }

    impl Render for Cards {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (cell_h, slot, named) = (self.cell_h, self.slot, self.named);
            let mark = move |tag: &'static str| {
                div()
                    .debug_selector(move || tag.into())
                    .size(px(slot))
                    .flex_none()
                    .into_any_element()
            };
            // Long enough to be cut on every card.
            let name = move |tag: &'static str| {
                named.map(|size| {
                    div()
                        .debug_selector(move || tag.into())
                        .text_size(px(size))
                        .truncate()
                        .child("一个很长很长很长很长的名字")
                })
            };
            let card = move |tag: &'static str, face: gpui::Div, left: f32| {
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(10.0))
                    .w(px(84.0))
                    .h(px(cell_h))
                    .px(px(5.0))
                    .py(px(3.0))
                    .rounded(px(dr_ui::tokens::radius::SM))
                    .border_1()
                    .overflow_hidden()
                    .child(HoverCard::new(tag, face, |_, _| div().into_any_element()))
            };
            div()
                .size_full()
                .relative()
                .child(card(
                    "before",
                    as_before(mark("before-mark"), name("before-name")),
                    0.0,
                ))
                .child(card(
                    "after",
                    row_face(mark("after-mark"), name("after-name")),
                    200.0,
                ))
        }
    }

    #[gpui::test]
    fn a_card_holds_its_mark_and_name_where_the_column_did(cx: &mut TestAppContext) {
        // Cards from the smallest (18px at the least zoom) to Near's, marks
        // from the faintest (7px) to the heaviest (15px), taller than the
        // face on the smallest cards; names from Mid's least size to its
        // greatest, and none (Far).
        for cell_h in [18.0, 20.0, 25.0, 31.5, 50.0, 63.0] {
            for slot in [7.0, 11.0, 12.0, 15.0] {
                for named in [None, Some(10.0), Some(11.5), Some(14.0)] {
                    let (_, vcx) = cx.add_window_view(move |_, _| Cards {
                        cell_h,
                        slot,
                        named,
                    });
                    vcx.run_until_parked();
                    let at = format!("{cell_h} / {slot} / {named:?}");
                    let mut pairs = vec![("before-mark", "after-mark")];
                    if named.is_some() {
                        pairs.push(("before-name", "after-name"));
                    }
                    for (was, is) in pairs {
                        let before = vcx.debug_bounds(was).expect("drawn");
                        let after = vcx.debug_bounds(is).expect("drawn");
                        assert_eq!(before.size, after.size, "{is}: {at}");
                        assert_eq!(before.origin.y, after.origin.y, "{is}: {at}");
                        assert_eq!(before.origin.x + px(200.0), after.origin.x, "{is}: {at}");
                    }
                }
            }
        }
    }
}
