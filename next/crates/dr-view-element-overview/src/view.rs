//! Main canvas, header slots, and state machine for M22 Element Overview (`ElementOverview`).

mod compose;
mod island;
mod relations;
mod strokes;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_i18n::keys;
use dr_i18n::keys::super_element as k_se;
use dr_i18n::keys::super_element::empty as k_empty;
use dr_i18n::keys::super_element::isles as k_isles;
use dr_i18n::keys::super_element::relate as k_relate;
use dr_model::id::EntryId;
use dr_shell::Workspace;
use dr_shell::book::{Book, color_of};
use dr_shell::nav::{Open, Target};
use dr_shell::pages::{PageMenuHost, PageViewHost};
use dr_shell::strings::{t, tf};
use dr_shell::v3::{
    card::EntryAction,
    entry_action, entry_target,
    tab_fill::{FillLayout, TabCanvasHost},
};
use dr_shell::workspace::FillPlace;
use dr_ui::Theme;
use dr_ui::components::{Button, CardBody, HoverCard};
use dr_ui::input::field::{FieldEvent, TextField};
use dr_ui::sand::{Icon, KindMark};
use dr_ui::tokens::{Rgb, radius};
use dr_view_elements::data::v3 as g2_data;
use dr_workspace::commands::v3::relations::{
    List as RelationList, ListIn as RelationListIn, RelationInfo,
};
use dr_workspace::commands::v3::types::TabMount;
use dr_workspace::{Actor, EntryCooccurrenceGraph, Workspace as Library};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AppContext as _, Bounds, Canvas, Context, DragMoveEvent, ElementId, Entity,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, PathBuilder,
    PinchEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, canvas, div, point,
    px, size,
};
use serde_json::json;

use crate::isles::{
    CELL_H, CELL_W, ElementCenter, ISLAND_GAP_X, IslandItem, IslandModel, IslePair, IslesLod,
    LayoutBounds, LayoutInput, LayoutPlacement, PinnedGrid, ZOOM_MAX, ZOOM_MIN, card_col_step,
    compute_element_centers, extract_v3_islands, isle_mark_weight, isle_neighbours, isle_pairs,
    isles_lod, major_element_ids, solve_super_element_layout,
};
use crate::relate::{
    ElementLayoutMode, MEMORY_KEY, OverviewMemory, RELATE_DRAG_ALPHA, RELATE_MOVE_MS,
    RelateNodeInput, RelatePoint, RelateSimulation, RelateSimulationInput, RelateSpring,
    SpringKind, create_relate_simulation, parse_overview_memory, relate_bounds, relate_ease,
    relate_positions, relate_spring_signature, serialize_overview_memory, settle_relate,
};

pub use compose::{PairDirection, RelationDraft};
pub use island::{IslandEditorSheet, IslandMode, IslandSubject, SheetResizeDrag};
pub use relations::{GraphRelation, PaintedRelationArrow, PeekRelation, RelateEdgeView};

const CANVAS_FIT_LEFT: f32 = 24.0;
const CANVAS_FIT_RIGHT: f32 = 180.0;
/// How far past the canvas's edge an island or a card is still built
/// (r1206 P).
const CULL_ROOM: f32 = 48.0;

#[derive(Clone)]
pub struct ElementCarryDrag {
    pub element_id: String,
    pub element_name: String,
    pub color: Option<Rgb>,
    pub from_island_id: String,
    pub mode: ElementLayoutMode,
    pub origin_world: RelatePoint,
}

impl Render for ElementCarryDrag {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let mark_color = self.color.unwrap_or_else(|| p.ink(2));
        // A drag's preview is a root of its own (`DrStyled::ui_root`).
        dr_ui::style::DrStyled::ui_root(div())
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(radius::SM))
            .bg(p.paper.solid())
            .border_1()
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
                    .text_size(px(12.0))
                    .text_color(p.ink(1).solid())
                    .child(SharedString::from(self.element_name.clone())),
            )
    }
}

#[derive(Clone)]
pub struct IslandCarryDrag {
    pub island_id: String,
    pub title: String,
    pub color: Option<Rgb>,
    pub start_grid: PinnedGrid,
    pub start_world: RelatePoint,
}

impl Render for IslandCarryDrag {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let mark_color = self.color.unwrap_or_else(|| p.ink(2));
        dr_ui::style::DrStyled::ui_root(div())
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(radius::SM))
            .bg(p.paper.solid())
            .border_1()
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
                    .text_size(px(12.0))
                    .text_color(p.ink(1).solid())
                    .child(SharedString::from(self.title.clone())),
            )
    }
}

pub struct OverviewHeadEnd {
    overview: WeakEntity<ElementOverview>,
    search_field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

impl OverviewHeadEnd {
    pub fn new(
        overview: WeakEntity<ElementOverview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = t(cx, k_isles::FIND);
        let search_field =
            cx.new(|cx| TextField::new("se-find-field", window, cx).placeholder(hint));
        let weak = overview.clone();
        let sub = cx.subscribe_in(&search_field, window, move |_, field, event, window, cx| {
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
        Self {
            overview,
            search_field,
            _subs: vec![sub],
        }
    }
}

impl Render for OverviewHeadEnd {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let Some(ov) = self.overview.upgrade() else {
            return div().into_any_element();
        };
        let state = ov.read(cx);
        let mode = state.layout_mode;
        let threshold = state.line_threshold;
        let weak_thresh = self.overview.clone();
        let next_threshold = match threshold {
            1 => 2,
            2 => 3,
            3 => 5,
            _ => 1,
        };
        let thresh_text = format!(
            "{} {}",
            t(cx, k_isles::THRESHOLD_LABEL),
            tf(cx, k_isles::AT_LEAST, &[("count", &threshold)])
        );
        let thresh_btn = Button::new("se-threshold-btn", SharedString::from(thresh_text))
            .text()
            .small()
            .on_click(move |_, _, cx| {
                if let Some(ov) = weak_thresh.upgrade() {
                    ov.update(cx, |this, cx| {
                        this.set_line_threshold(next_threshold, cx);
                    });
                }
            });

        let weak_relayout = self.overview.clone();
        let relayout_btn = (mode == ElementLayoutMode::Relate).then(|| {
            Button::new("se-relayout-btn", t(cx, k_relate::RELAYOUT))
                .text()
                .small()
                .icon(Icon::Rotate)
                .on_click(move |_, _, cx| {
                    if let Some(ov) = weak_relayout.upgrade() {
                        ov.update(cx, |this, cx| {
                            this.relayout_relate(cx);
                        });
                    }
                })
        });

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
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(radius::SM))
                    .border_1()
                    .border_color(p.hairline())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.search_field.clone()),
            )
            .child(thresh_btn)
            .children(relayout_btn)
            .child(reset_btn)
            .into_any_element()
    }
}

/// The book snapshot an island's 「+」 was worked out for, and by level
/// whether a new entry can be made there.
type Creatable = (Rc<Book>, HashMap<String, bool>);

pub struct ElementOverview {
    pub(crate) ws: WeakEntity<Workspace>,
    pub(crate) lib: Option<Library>,
    pub(crate) book_id: String,
    pub(crate) book: Rc<Book>,
    pub(crate) memory_loaded_for: Option<String>,
    tab_id: String,
    mount: TabMount,
    fill_layout: FillLayout,

    // Layout mode & camera
    pub(crate) layout_mode: ElementLayoutMode,
    pub(crate) pan: Point<f32>,
    pub(crate) zoom: f32,
    pub(crate) viewport_bounds: Option<Bounds<Pixels>>,
    painted_relation_arrows: Rc<RefCell<Vec<PaintedRelationArrow>>>,
    /// Which islands' levels can take a new entry, for the book this
    /// snapshot is (r1206 P): asking costs a pass over the whole book, so
    /// an island's 「+」 asks once a snapshot, not once a frame.
    creatable: RefCell<Option<Creatable>>,
    pub(crate) pan_drag: Option<(Point<Pixels>, Point<f32>)>,

    // Canonical v3 islands (`群岛`) & unique canvas elements
    pub(crate) island_models: Vec<IslandModel>,
    pub(crate) elements: Vec<IslandItem>,
    pub(crate) placements: Vec<LayoutPlacement>,
    pub(crate) layout_bounds: LayoutBounds,
    pub(crate) element_centers: HashMap<String, ElementCenter>,
    pub(crate) drop_island_id: Option<String>,
    pub(crate) pinned_islands: BTreeMap<String, PinnedGrid>,
    pub(crate) hovered_element: Option<String>,

    // True v3 mentions & shared-paragraph co-occurrence sand lines
    pub(crate) loaded_lib_ptr: usize,
    pub(crate) cooccurrences: EntryCooccurrenceGraph,
    pub(crate) lines_on: bool,
    pub(crate) line_threshold: u32,
    pub(crate) find_query: String,
    pub(crate) cached_present_ids: HashSet<String>,
    pub(crate) cached_threshold_pairs: Rc<[IslePair]>,
    pub(crate) cached_mark_weights: HashMap<String, f32>,
    pub(crate) relate_name_widths: HashMap<String, f32>,
    pub(crate) cached_major_ids: BTreeSet<String>,
    pub(crate) cached_isle_starts: BTreeMap<String, RelatePoint>,

    // Force-directed relation layout (`关系`)
    pub(crate) relate_live: BTreeMap<String, RelatePoint>,
    pub(crate) relate_rest: Option<BTreeMap<String, RelatePoint>>,
    pub(crate) relate_signature: Option<String>,
    pub(crate) relate_moving: bool,
    pub(crate) _tween_task: Option<Task<()>>,
    active_drag_sim: Option<RelateSimulation>,

    // Focus & floating island (`SuperElementIsland`)
    pub(crate) isle_focus: Option<String>,
    pub(crate) isle_island: Option<String>,
    pub(crate) isolated: bool,
    pub(crate) island_mode: IslandMode,
    pub(crate) island_width_ratio: f32,
    pub(crate) island_sheet: Option<IslandEditorSheet>,

    // Canonical v3 relations, shared legend & linking
    pub(crate) relations: Vec<GraphRelation>,
    pub(crate) relation_types: Vec<RelationInfo>,
    pub(crate) hidden_relation_type_ids: HashSet<String>,
    pub(crate) selected_edge_id: Option<String>,
    hovered_relation_edge: Option<String>,
    pub(crate) relation_source: Option<String>,
    pub(crate) relation_draft: Option<RelationDraft>,
    pub(crate) relation_name: Option<Entity<TextField>>,
    pub(crate) relation_field_sub: Option<Subscription>,
    pub(crate) relation_error: bool,
    relation_focus: gpui::FocusHandle,

    _subs: Vec<Subscription>,
}

impl ElementOverview {
    pub fn new(host: TabCanvasHost, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak_self = cx.entity().downgrade();
        cx.default_global::<crate::Registry>().views.push(weak_self);

        let mut view = Self {
            ws: host.page.workspace.clone(),
            lib: Some(host.page.library),
            book_id: host.page.book_id,
            book: host.page.book,
            memory_loaded_for: None,
            tab_id: host.tab.id,
            mount: host.tab.mount,
            fill_layout: host.layout,
            layout_mode: if host.layout == FillLayout::Island {
                ElementLayoutMode::Isles
            } else {
                ElementLayoutMode::Relate
            },
            pan: point(480.0, 320.0),
            zoom: 0.9,
            viewport_bounds: None,
            painted_relation_arrows: Rc::default(),
            creatable: RefCell::default(),
            pan_drag: None,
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
            drop_island_id: None,
            pinned_islands: BTreeMap::new(),
            hovered_element: None,
            loaded_lib_ptr: 0,
            cooccurrences: EntryCooccurrenceGraph::default(),
            lines_on: true,
            line_threshold: 2,
            find_query: String::new(),
            cached_present_ids: HashSet::new(),
            cached_threshold_pairs: Rc::from(&[][..]),
            cached_mark_weights: HashMap::new(),
            relate_name_widths: HashMap::new(),
            cached_major_ids: BTreeSet::new(),
            cached_isle_starts: BTreeMap::new(),
            relate_live: BTreeMap::new(),
            relate_rest: None,
            relate_signature: None,
            relate_moving: false,
            _tween_task: None,
            active_drag_sim: None,
            isle_focus: None,
            isle_island: None,
            isolated: false,
            island_mode: IslandMode::Peek,
            island_width_ratio: 0.38,
            island_sheet: None,
            relations: Vec::new(),
            relation_types: Vec::new(),
            hidden_relation_type_ids: HashSet::new(),
            selected_edge_id: None,
            hovered_relation_edge: None,
            relation_source: None,
            relation_draft: None,
            relation_name: None,
            relation_field_sub: None,
            relation_error: false,
            relation_focus: cx.focus_handle(),
            _subs: Vec::new(),
        };

        view.reload_all_headless(cx);
        view.reset_view(cx);

        // Mounting happens inside the shell's render. Observe the workspace
        // after that update, and refresh only the canvas currently on screen.
        let ws_weak = view.ws.clone();
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |v, cx| {
                if let Some(ws) = ws_weak.upgrade() {
                    let sub = cx.observe(&ws, |this, ws, cx| {
                        let shell = ws.read(cx);
                        if shell.is_filled(FillPlace::Left)
                            && shell.v3_sidebar.as_ref().is_none_or(|sidebar| {
                                sidebar
                                    .read(cx)
                                    .shows_canvas(&this.tab_id, this.fill_layout)
                            })
                        {
                            this.sync_from_workspace(ws, cx);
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

    pub(crate) fn drop_library_handles(&mut self, cx: &mut Context<Self>) {
        self.cancel_relation(cx);
        self._tween_task = None;
        self.active_drag_sim = None;
        self.hovered_element = None;
        self.island_sheet = None;
        self.lib = None;
        self.loaded_lib_ptr = 0;
        cx.notify();
    }

    pub(crate) fn rebind_library(&mut self, lib: Option<Library>, cx: &mut Context<Self>) {
        self.lib = lib;
        if let Some(ws) = self.ws.upgrade() {
            self.sync_from_workspace(ws, cx);
        } else {
            self.reload_all_headless(cx);
            cx.notify();
        }
        if self.island_mode == IslandMode::Sheet
            && self.island_sheet.is_none()
            && let Some(entry_id) = self.subject_entry_id()
            && let Some(host) = self.make_page_host()
        {
            self.island_sheet = IslandEditorSheet::new(entry_id, host, cx);
            cx.notify();
        }
    }

    pub(crate) fn refresh_snapshot(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        if Rc::ptr_eq(&self.book, &book) || self.book_id != book.id || crate::is_frozen(cx) {
            return;
        }
        self.book = book;
        if let Some(sheet) = &self.island_sheet {
            sheet.refresh(self.book.clone(), cx);
        }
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
            self.book_id = book_id;
            self.book = book;
            self.memory_loaded_for = None;
            self.pinned_islands.clear();
            self.hovered_element = None;
            self.active_drag_sim = None;
            self.close_island(cx);
            self.reload_all_headless(cx);
            self.reset_view(cx);
        } else if snap_changed {
            self.book = book;
            if let Some(sheet) = &self.island_sheet {
                sheet.refresh(self.book.clone(), cx);
            }
            self.reload_all_headless(cx);
        } else if lib_changed {
            self.reload_relations_and_cooccurrences();
            self.ensure_relate_settled(false, cx);
        }

        if mem_ready && self.memory_loaded_for.as_deref() != Some(self.book_id.as_str()) {
            self.memory_loaded_for = Some(self.book_id.clone());
            let parsed = parse_overview_memory(raw_mem.as_ref());
            if let Some(on) = parsed.lines_on {
                self.lines_on = on;
            }
            if let Some(thresh) = parsed.line_threshold {
                self.line_threshold = thresh;
            }
            if !parsed.hidden_relation_types.is_empty() {
                self.hidden_relation_type_ids = parsed.hidden_relation_types.into_iter().collect();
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
                self.recompute_isles_layout();
            }
            self.rebuild_derived_caches();
            let pins = self.author_pins();
            let had_positions = parsed.positions.is_some();
            if let Some(mut stored_pos) = parsed.positions {
                for (pid, pt) in &pins {
                    stored_pos.insert(pid.clone(), *pt);
                }
                if parsed.signature.is_some() && parsed.signature == self.relate_signature {
                    self.relate_live = stored_pos.clone();
                    self.relate_rest = Some(stored_pos);
                }
            }
            if let (Some([px, py]), Some(z)) = (parsed.pan, parsed.zoom) {
                self.pan = point(px, py);
                self.zoom = z.clamp(ZOOM_MIN, ZOOM_MAX);
            } else if had_positions {
                self.reset_view(cx);
            }
        }
        cx.notify();
    }

    pub fn layout_mode(&self) -> ElementLayoutMode {
        self.layout_mode
    }

    pub fn is_ready(&self) -> bool {
        !self.book_id.is_empty() && self.memory_loaded_for.as_deref() == Some(self.book_id.as_str())
    }

    pub fn focused_element(&self) -> Option<&str> {
        self.isle_focus.as_deref()
    }

    pub fn focused_island(&self) -> Option<&str> {
        self.isle_island.as_deref()
    }

    pub fn isolated(&self) -> bool {
        self.isolated
    }

    pub fn island_mode(&self) -> IslandMode {
        self.island_mode
    }

    pub fn island_sheet_active(&self) -> bool {
        self.island_sheet.is_some()
    }

    pub fn relate_positions(&self) -> &BTreeMap<String, RelatePoint> {
        &self.relate_live
    }

    pub fn author_pins(&self) -> BTreeMap<String, RelatePoint> {
        self.elements
            .iter()
            .filter_map(|el| el.relation_pin.map(|pt| (el.id.clone(), pt)))
            .collect()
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

    pub fn reload_all(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.reload_all_headless(cx);
    }

    pub(crate) fn reload_all_headless(&mut self, cx: &mut Context<Self>) {
        let res_label = t(cx, keys::v3_levels::RESIDENTS).to_string();
        let mem_label = t(cx, keys::v3_levels::MEMBERS).to_string();
        let uncat_label = t(cx, k_se::UNCATEGORIZED).to_string();

        if let Some(v3) = self.book.v3() {
            let extracted = extract_v3_islands(
                v3,
                &self.mount,
                self.layout_mode == ElementLayoutMode::Relate,
                &res_label,
                &mem_label,
                &uncat_label,
            );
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
        {
            self.close_island(cx);
        }

        self.measure_relate_names(cx);
        self.reload_relations_and_cooccurrences();
        self.ensure_relate_settled(false, cx);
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
            })
            .collect();
        let solved = solve_super_element_layout(&inputs, 1);
        self.placements = solved.placements;
        self.layout_bounds = solved.bounds;
        self.element_centers = compute_element_centers(&self.island_models, &self.placements);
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
            self.relations = relations::graph_relations(&out.output);
            self.relation_types = out.output;
        }
        if let Ok(graph) = lib.entry_cooccurrences(&self.book_id) {
            self.cooccurrences = graph;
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
        let major_ids = major_element_ids(&self.cooccurrences.mentions, &present, 12);
        let mut isle_starts = BTreeMap::new();
        for el in &self.elements {
            if let Some(c) = self.element_centers.get(&el.id) {
                isle_starts.insert(
                    el.id.clone(),
                    RelatePoint::new(f64::from(c.x), f64::from(c.y)),
                );
            }
        }
        self.cached_present_ids = present;
        self.cached_threshold_pairs = pairs.into();
        self.cached_mark_weights = weights;
        self.cached_major_ids = major_ids;
        self.cached_isle_starts = isle_starts;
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

    pub(crate) fn relate_nodes_and_springs(&self) -> (Vec<RelateNodeInput>, Vec<RelateSpring>) {
        let neighbours = self.neighbourhood();
        let nodes: Vec<RelateNodeInput> = self
            .elements
            .iter()
            .map(|el| {
                let anchor = self
                    .element_centers
                    .get(&el.id)
                    .map(|c| RelatePoint::new(f64::from(c.x), f64::from(c.y)))
                    .unwrap_or_else(|| RelatePoint::new(0.0, 0.0));
                RelateNodeInput {
                    id: el.id.clone(),
                    name: el.name.clone(),
                    half: self.relate_card_half(el, self.relate_name_shown(&el.id, &neighbours)),
                    anchor,
                }
            })
            .collect();

        let present = self.present_element_ids();
        let mut springs = Vec::new();
        for r in &self.relations {
            if self.hidden_relation_type_ids.contains(&r.relation_type) {
                continue;
            }
            if !present.contains(&r.from) || !present.contains(&r.to) {
                continue;
            }
            springs.push(RelateSpring {
                a: r.from.clone(),
                b: r.to.clone(),
                kind: SpringKind::Relation,
                roles: self.relate_roles_for(&r.relation_type),
                count: 0,
            });
        }
        for pair in self.active_sand_pairs() {
            springs.push(RelateSpring {
                a: pair.a.clone(),
                b: pair.b.clone(),
                kind: SpringKind::Prose,
                roles: Vec::new(),
                count: pair.count,
            });
        }
        (nodes, springs)
    }

    pub(crate) fn isle_starts(&self) -> BTreeMap<String, RelatePoint> {
        self.cached_isle_starts.clone()
    }

    fn aspect_ratio(&self) -> f64 {
        if let Some(bounds) = self.viewport_bounds {
            let w = f32::from(bounds.size.width).max(1.0);
            let h = f32::from(bounds.size.height).max(1.0);
            f64::from(w / h)
        } else {
            1.6
        }
    }

    pub(crate) fn ensure_relate_settled(&mut self, force: bool, cx: &mut Context<Self>) {
        let (nodes, springs) = self.relate_nodes_and_springs();
        if nodes.is_empty() {
            self.relate_live.clear();
            self.relate_rest = None;
            return;
        }
        let pins = self.author_pins();
        let sig = relate_spring_signature(&nodes, &springs);
        let up_to_date = !force
            && self.relate_rest.is_some()
            && self.relate_signature.as_deref() == Some(sig.as_str())
            && nodes
                .iter()
                .all(|n| self.relate_rest.as_ref().unwrap().contains_key(&n.id));
        if up_to_date {
            if self.relate_live.is_empty()
                && let Some(rest) = &self.relate_rest
            {
                self.relate_live = rest.clone();
            }
            for (pid, pt) in &pins {
                self.relate_live.insert(pid.clone(), *pt);
            }
            return;
        }

        let first = self.relate_live.is_empty();
        let mut start = self.relate_live.clone();
        for (id, pt) in self.isle_starts() {
            start.entry(id).or_insert(pt);
        }
        for (pid, pt) in &pins {
            start.insert(pid.clone(), *pt);
        }
        let alpha = if force || first { 1.0 } else { 0.4 };
        let mut sim = create_relate_simulation(RelateSimulationInput {
            nodes: &nodes,
            springs: &springs,
            start: &start,
            pins: &pins,
            aspect: self.aspect_ratio(),
            alpha,
        });
        settle_relate(&mut sim);
        let settled = relate_positions(&sim);
        self.relate_live = settled.clone();
        self.relate_rest = Some(settled);
        self.relate_signature = Some(sig);
        self.relate_moving = false;
        self.persist_overview_memory(cx);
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
            .collect();
        let record = OverviewMemory {
            mode: self.layout_mode,
            positions: self.relate_rest.clone(),
            signature: self.relate_signature.clone(),
            pan: Some([
                (self.pan.x * 10.0).round() / 10.0,
                (self.pan.y * 10.0).round() / 10.0,
            ]),
            zoom: Some((self.zoom * 1000.0).round() / 1000.0),
            lines_on: Some(self.lines_on),
            line_threshold: Some(self.line_threshold),
            hidden_relation_types,
            pinned_islands,
        };
        let value = serialize_overview_memory(&record);
        ws.update(cx, |w, cx| {
            if w.book_id == self.book_id {
                w.set_book_memory(&self.memory_key(), value, cx);
            };
        });
    }

    pub fn set_layout_mode(
        &mut self,
        next: ElementLayoutMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.layout_mode == next {
            return;
        }
        self.selected_edge_id = None;
        self.hovered_relation_edge = None;
        let from_points = match self.layout_mode {
            ElementLayoutMode::Isles => self.isle_starts(),
            ElementLayoutMode::Relate => self.relate_live.clone(),
        };
        self.layout_mode = next;
        match next {
            ElementLayoutMode::Relate => {
                if let Some(remembered) = self.relate_rest.clone() {
                    let mut target = remembered;
                    for (id, pt) in self.isle_starts() {
                        target.entry(id).or_insert(pt);
                    }
                    for (pid, pt) in self.author_pins() {
                        target.insert(pid, pt);
                    }
                    self.tween_relate_positions(from_points, target.clone(), cx);
                    self.relate_live = target;
                } else {
                    self.ensure_relate_settled(true, cx);
                }
            }
            ElementLayoutMode::Isles => {
                let target = self.isle_starts();
                self.tween_relate_positions(from_points, target, cx);
            }
        }
        self.persist_overview_memory(cx);
        self.reset_view(cx);
        cx.notify();
    }

    fn tween_relate_positions(
        &mut self,
        from: BTreeMap<String, RelatePoint>,
        to: BTreeMap<String, RelatePoint>,
        cx: &mut Context<Self>,
    ) {
        self.relate_moving = true;
        let t0 = Instant::now();
        let total = Duration::from_millis(RELATE_MOVE_MS);
        self._tween_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let elapsed = t0.elapsed();
                let raw_t = (elapsed.as_secs_f32() / total.as_secs_f32()).min(1.0);
                let k = f64::from(relate_ease(raw_t));
                let done = raw_t >= 1.0;
                let ok = this
                    .update(cx, |view, cx| {
                        for (id, dst) in &to {
                            let src = from.get(id).copied().unwrap_or(*dst);
                            view.relate_live.insert(
                                id.clone(),
                                RelatePoint::new(
                                    src.x + (dst.x - src.x) * k,
                                    src.y + (dst.y - src.y) * k,
                                ),
                            );
                        }
                        if done {
                            view.relate_moving = false;
                        }
                        cx.notify();
                    })
                    .is_ok();
                if done || !ok {
                    break;
                }
            }
        }));
    }

    /// Re-runs force layout from island anchors while preserving author pins on `Entry.layout.relation_graph`.
    pub fn relayout_relate(&mut self, cx: &mut Context<Self>) {
        self._tween_task = None;
        let pins = self.author_pins();
        let mut fresh_start = self.isle_starts();
        for (pid, pt) in &pins {
            fresh_start.insert(pid.clone(), *pt);
        }
        self.relate_live = fresh_start;
        self.ensure_relate_settled(true, cx);
        self.reset_view(cx);
        cx.notify();
    }

    /// Pins `element_id` to `point` via `layout.put` on `root/relation_graph`,
    /// preserving every other layout scope and mode.
    pub fn pin_element_in_relate(
        &mut self,
        element_id: &str,
        point: RelatePoint,
        cx: &mut Context<Self>,
    ) {
        if crate::is_frozen(cx) {
            return;
        }
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if self.book.v3().and_then(|v| v.entry(element_id)).is_none() {
            return;
        }
        let rounded = (
            (point.x * 10.0).round() / 10.0,
            (point.y * 10.0).round() / 10.0,
        );
        match lib.call(
            &dr_workspace::Actor::User,
            "layout.put",
            json!({
                "book": self.book_id,
                "scope": "root",
                "mode": "relation_graph",
                "positions": { element_id: [rounded.0, rounded.1] },
            }),
        ) {
            Ok(_) => {
                self._tween_task = None;
                let pt = RelatePoint::new(rounded.0, rounded.1);
                self.refresh_book_after_pin_change(element_id, Some(pt), cx);
                self.relate_live.insert(element_id.to_owned(), pt);
                let pins = self.author_pins();
                let (nodes, springs) = self.relate_nodes_and_springs();
                let mut sim = create_relate_simulation(RelateSimulationInput {
                    nodes: &nodes,
                    springs: &springs,
                    start: &self.relate_live,
                    pins: &pins,
                    aspect: self.aspect_ratio(),
                    alpha: RELATE_DRAG_ALPHA,
                });
                settle_relate(&mut sim);
                let settled = relate_positions(&sim);
                self.relate_live = settled.clone();
                self.relate_rest = Some(settled);
                self.relate_signature = Some(relate_spring_signature(&nodes, &springs));
                self.persist_overview_memory(cx);
                cx.notify();
            }
            Err(err) => {
                log::warn!("failed to pin element {element_id} in relation_graph: {err}");
            }
        }
    }

    /// Clears `root/relation_graph` for `element_id` while preserving other layout scopes/modes.
    pub fn unpin_element_in_relate(&mut self, element_id: &str, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        let Some(lib) = self.lib.clone() else {
            return;
        };
        let Some(v3) = self.book.v3() else {
            return;
        };
        if v3.entry(element_id).is_none()
            || v3
                .layout_position("root", "relation_graph", element_id)
                .is_none()
        {
            return;
        }
        if let Err(err) = lib.call(
            &dr_workspace::Actor::User,
            "layout.clear",
            json!({
                "book": self.book_id,
                "scope": "root",
                "mode": "relation_graph",
                "entries": [element_id],
            }),
        ) {
            log::warn!("failed to unpin element {element_id}: {err}");
            return;
        }
        self.refresh_book_after_pin_change(element_id, None, cx);
        self.ensure_relate_settled(true, cx);
        cx.notify();
    }

    fn refresh_book_after_pin_change(
        &mut self,
        element_id: &str,
        next_pin: Option<RelatePoint>,
        cx: &mut Context<Self>,
    ) {
        for el in &mut self.elements {
            if el.id == element_id {
                el.relation_pin = next_pin;
            }
        }
        for isl in &mut self.island_models {
            for g in &mut isl.groups {
                for item in &mut g.items {
                    if item.id == element_id {
                        item.relation_pin = next_pin;
                    }
                }
            }
        }
        let Some(lib) = &self.lib else {
            return;
        };
        let Ok(fresh) = Book::load(lib, &self.book_id) else {
            return;
        };
        let fresh_rc = Rc::new(fresh);
        self.book = fresh_rc.clone();
        if let Some(sheet) = &self.island_sheet {
            sheet.refresh(fresh_rc.clone(), cx);
        }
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

    pub fn reset_view(&mut self, cx: &mut Context<Self>) {
        let (vw, vh) = self
            .viewport_bounds
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
            .unwrap_or((1080.0, 680.0));
        let room = (vw - CANVAS_FIT_LEFT - CANVAS_FIT_RIGHT).max(240.0);
        let avail_h = (vh - 96.0).max(200.0);

        match self.layout_mode {
            ElementLayoutMode::Isles => {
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
            }
            ElementLayoutMode::Relate => {
                let names: HashMap<String, String> = self
                    .elements
                    .iter()
                    .map(|e| (e.id.clone(), e.name.clone()))
                    .collect();
                let b = relate_bounds(&self.relate_live, &names);
                let w = ((b.max_x - b.min_x) as f32).max(160.0);
                let h = ((b.max_y - b.min_y) as f32).max(120.0);
                let zoom = (room / w)
                    .min(avail_h / h)
                    .min(IslesLod::Mid.zoom())
                    .clamp(ZOOM_MIN, ZOOM_MAX);
                let cx_world = ((b.min_x + b.max_x) * 0.5) as f32;
                let cy_world = ((b.min_y + b.max_y) * 0.5) as f32;
                self.zoom = zoom;
                self.pan = point(
                    CANVAS_FIT_LEFT + room * 0.5 - cx_world * zoom,
                    vh * 0.5 - cy_world * zoom,
                );
            }
        }
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub(crate) fn reveal_beside_island(&mut self) {
        if self.island_mode != IslandMode::Sheet {
            return;
        }
        let Some(bounds) = self.viewport_bounds else {
            return;
        };
        let vw = f32::from(bounds.size.width).max(320.0);
        let sheet_w = vw * self.island_width_ratio + 24.0;
        let visible_right = (vw - sheet_w).max(160.0);
        let world_x = if let Some(eid) = &self.isle_focus {
            match self.layout_mode {
                ElementLayoutMode::Relate => self
                    .relate_live
                    .get(eid)
                    .map(|p| p.x_f32())
                    .or_else(|| self.element_centers.get(eid).map(|c| c.x)),
                ElementLayoutMode::Isles => self.element_centers.get(eid).map(|c| c.x),
            }
        } else if let Some(iid) = &self.isle_island {
            self.placements
                .iter()
                .find(|p| &p.id == iid)
                .map(|p| p.grid_x as f32 * CELL_W)
        } else {
            None
        };
        if let Some(wx) = world_x {
            let sx = wx * self.zoom + self.pan.x;
            if sx > visible_right - 40.0 {
                let target_x = (visible_right * 0.55).max(80.0);
                self.pan.x += target_x - sx;
            }
        }
    }

    pub fn zoom_at(&mut self, factor: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        let old_zoom = self.zoom;
        let new_zoom = (old_zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        if (new_zoom - old_zoom).abs() <= f32::EPSILON {
            return;
        }
        if let Some(bounds) = self.viewport_bounds {
            let lx = f32::from(anchor.x - bounds.origin.x);
            let ly = f32::from(anchor.y - bounds.origin.y);
            let wx = (lx - self.pan.x) / old_zoom;
            let wy = (ly - self.pan.y) / old_zoom;
            self.pan = point(lx - wx * new_zoom, ly - wy * new_zoom);
        }
        self.zoom = new_zoom;
        self.persist_overview_memory(cx);
        cx.notify();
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
        if self.island_mode == IslandMode::Sheet {
            self.collapse_island(cx);
            return true;
        }
        if self.isle_focus.is_some() || self.isle_island.is_some() {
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
        if id.is_none() {
            self.isolated = false;
            self.island_mode = IslandMode::Peek;
            self.island_sheet = None;
        } else if self.island_mode == IslandMode::Sheet
            && let Some(eid) = id
            && let Some(host) = self.make_page_host()
        {
            self.island_sheet = IslandEditorSheet::new(eid, host, cx);
            self.reveal_beside_island();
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
        self.isolated = false;
        if id.is_none() {
            self.island_mode = IslandMode::Peek;
            self.island_sheet = None;
        } else if self.island_mode == IslandMode::Sheet
            && let Some(iid) = id
        {
            let target_entry = self
                .island_models
                .iter()
                .find(|m| m.island_id == iid)
                .and_then(|m| m.creation_level_id.clone())
                .unwrap_or(iid);
            if let Some(host) = self.make_page_host() {
                self.island_sheet = IslandEditorSheet::new(target_entry, host, cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_isolated(&mut self, cx: &mut Context<Self>) {
        self.isolated = !self.isolated;
        cx.notify();
    }

    pub fn grow_island(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if crate::is_frozen(cx) {
            return;
        }
        let Some(entry_id) = self.subject_entry_id() else {
            return;
        };
        let Some(host) = self.make_page_host() else {
            return;
        };
        if let Some(sheet) = IslandEditorSheet::new(entry_id, host, cx) {
            self.island_mode = IslandMode::Sheet;
            self.island_sheet = Some(sheet);
            self.reveal_beside_island();
            cx.notify();
        }
    }

    pub fn collapse_island(&mut self, cx: &mut Context<Self>) {
        self.island_mode = IslandMode::Peek;
        self.island_sheet = None;
        cx.notify();
    }

    pub fn close_island(&mut self, cx: &mut Context<Self>) {
        self.isle_focus = None;
        self.isle_island = None;
        self.isolated = false;
        self.island_mode = IslandMode::Peek;
        self.island_sheet = None;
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
        match g2_data::prepare_drop_with(&self.book, element_id, onto_level_id, false, attach)
            .and_then(|m| m.commit(&lib))
        {
            Ok(_) => {
                self.sync_workspace_book(cx);
                true
            }
            Err(err) => {
                log::warn!("failed to drop element {element_id} onto {onto_level_id}: {err}");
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
        if let Some(sheet) = &self.island_sheet {
            sheet.refresh(fresh_rc.clone(), cx);
        }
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
        let center = match self.layout_mode {
            ElementLayoutMode::Relate => self
                .relate_live
                .get(id)
                .map(|p| (p.x_f32(), p.y_f32()))
                .or_else(|| self.element_centers.get(id).map(|c| (c.x, c.y))),
            ElementLayoutMode::Isles => self.element_centers.get(id).map(|c| (c.x, c.y)),
        };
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
        self.ensure_relate_settled(false, cx);
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub fn set_line_threshold(&mut self, threshold: u32, cx: &mut Context<Self>) {
        let next = threshold.max(1);
        if self.line_threshold != next {
            self.line_threshold = next;
            self.rebuild_derived_caches();
        }
        self.ensure_relate_settled(false, cx);
        self.persist_overview_memory(cx);
        cx.notify();
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        self.persist_overview_memory(cx);
        cx.notify();
    }

    /// Arrows that the graph canvas submitted in its last paint.
    pub fn painted_relation_arrows(&self) -> Vec<PaintedRelationArrow> {
        self.painted_relation_arrows.borrow().clone()
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn toggle_relation_type(&mut self, type_id: &str, cx: &mut Context<Self>) {
        if !self.hidden_relation_type_ids.remove(type_id) {
            self.hidden_relation_type_ids.insert(type_id.to_owned());
        }
        self.ensure_relate_settled(false, cx);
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
            let next =
                if self.isle_focus.as_deref() == Some(id) && self.island_mode == IslandMode::Peek {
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
        let Some(bounds) = self.viewport_bounds else {
            return;
        };
        let local_x = f32::from(event.event.position.x - bounds.origin.x);
        let local_y = f32::from(event.event.position.y - bounds.origin.y);
        let world_x = (local_x - self.pan.x) / self.zoom.max(0.1);
        let world_y = (local_y - self.pan.y) / self.zoom.max(0.1);
        let drag = event.drag(cx).clone();

        match drag.mode {
            ElementLayoutMode::Isles => {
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
                        && g2_data::drop_target(&self.book, &drag.element_id, onto_level, false)
                            .is_some()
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
            ElementLayoutMode::Relate => {
                let pt = RelatePoint::new(f64::from(world_x), f64::from(world_y));
                self.relate_live.insert(drag.element_id.clone(), pt);
                if self.active_drag_sim.is_none() {
                    let mut pins = self.author_pins();
                    pins.insert(drag.element_id.clone(), pt);
                    let (nodes, springs) = self.relate_nodes_and_springs();
                    self.active_drag_sim = Some(create_relate_simulation(RelateSimulationInput {
                        nodes: &nodes,
                        springs: &springs,
                        start: &self.relate_live,
                        pins: &pins,
                        aspect: self.aspect_ratio(),
                        alpha: RELATE_DRAG_ALPHA,
                    }));
                }
                if let Some(sim) = &mut self.active_drag_sim {
                    for node in sim.nodes_mut() {
                        if node.id == drag.element_id {
                            node.fx = Some(pt.x);
                            node.fy = Some(pt.y);
                            node.x = pt.x;
                            node.y = pt.y;
                        }
                    }
                    sim.set_alpha(sim.alpha().max(0.18));
                    for _ in 0..3 {
                        sim.tick();
                    }
                    self.relate_live = relate_positions(sim);
                }
                cx.notify();
            }
        }
    }

    fn on_island_drop(
        &mut self,
        drag: &IslandCarryDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.viewport_bounds else {
            return;
        };
        let pos = window.mouse_position();
        let local_x = f32::from(pos.x - bounds.origin.x);
        let local_y = f32::from(pos.y - bounds.origin.y);
        let world_x = (local_x - self.pan.x) / self.zoom.max(0.1);
        let world_y = (local_y - self.pan.y) / self.zoom.max(0.1);
        let dx_cells = ((world_x - drag.start_world.x_f32()) / CELL_W).round() as i32;
        let dy_cells = ((world_y - drag.start_world.y_f32()) / CELL_H).round() as i32;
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

    fn on_sheet_resize_move(
        &mut self,
        event: &DragMoveEvent<SheetResizeDrag>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.viewport_bounds else {
            return;
        };
        let vw = f32::from(bounds.size.width).max(320.0);
        let right_edge = f32::from(bounds.origin.x) + vw - 12.0;
        let desired_w = (right_edge - f32::from(event.event.position.x)).max(240.0);
        let ratio = (desired_w / vw).clamp(0.26, 0.62);
        if (self.island_width_ratio - ratio).abs() > 0.002 {
            self.island_width_ratio = ratio;
            self.reveal_beside_island();
            cx.notify();
        }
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
        hidden: &Option<HashSet<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = Theme::of(window, cx).palette;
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
                start_world: RelatePoint::new(
                    f64::from(placement.grid_x as f32 * CELL_W),
                    f64::from(placement.grid_y as f32 * CELL_H),
                ),
            };
            let legend = div()
                .id(ElementId::Name(format!("se-cat-legend-{isl_id}").into()))
                .px(px(6.0))
                .py(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .cursor_grab()
                .on_drag(island_drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let next = if this.isle_island.as_deref() == Some(isl_id_click.as_str())
                        && this.island_mode == IslandMode::Peek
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
                    .scale(11.0 / 14.0),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink(1).solid())
                        .child(isl_name.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(p.ink(3).solid())
                        .child(SharedString::from(model.total_elements.to_string())),
                )
                .when(is_island_pinned, |el| {
                    let unpin_tip = t(cx, keys::shell_ui::UNPIN_ISLAND);
                    el.child(
                        div()
                            .id(ElementId::Name(format!("se-cat-unpin-{isl_id}").into()))
                            .px(px(4.0))
                            .rounded(px(radius::SM))
                            .text_size(px(10.0))
                            .text_color(p.accent.solid())
                            .cursor_pointer()
                            .aria_label(unpin_tip.clone())
                            .tooltip(dr_ui::components::tooltip::tooltip(unpin_tip))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.unpin_island(&unpin_isl_id, cx);
                            }))
                            .child("×"),
                    )
                })
                .when_some(create_level_opt, |el, level_id| {
                    el.child(
                        div()
                            .id(ElementId::Name(format!("se-cat-new-el-{isl_id}").into()))
                            .ml(px(4.0))
                            .px(px(4.0))
                            .rounded(px(radius::SM))
                            .text_size(px(10.5))
                            .text_color(p.ink(3).solid())
                            .hover(|s| s.text_color(p.ink(1).solid()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.create_element(&level_id, window, cx);
                            }))
                            .child("+"),
                    )
                })
                .into_any_element();
            children.push(legend);

            for g in &model.groups {
                if let (Some(top_px), Some(gname)) = (g.header_top_px, &g.group_name) {
                    children.push(
                        div()
                            .absolute()
                            .left(px(6.0))
                            .top(px(top_px * self.zoom))
                            .text_size(px((10.0 * self.zoom).clamp(9.0, 12.0)))
                            .text_color(p.ink(3).solid())
                            .child(SharedString::from(gname.clone()))
                            .into_any_element(),
                    );
                }
            }

            for (g_idx, g) in model.groups.iter().enumerate() {
                for (idx, element) in g.items.iter().enumerate() {
                    if hidden.as_ref().is_some_and(|set| set.contains(&element.id)) {
                        continue;
                    }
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
                        from_island_id: isl_id.clone(),
                        mode: ElementLayoutMode::Isles,
                        origin_world: RelatePoint::default(),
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
                    let card_inner = div()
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
                                .child(
                                    KindMark::new(
                                        ElementId::Name(card_mark_id.into()),
                                        element.sand_kind,
                                    )
                                    .color(card_color)
                                    .scale(mark_sz / 14.0),
                                )
                                .when(lod != IslesLod::Far, |d| {
                                    d.child(
                                        div()
                                            .text_size(px((11.5 * self.zoom).clamp(10.0, 14.0)))
                                            .text_color(p.ink(1).solid())
                                            .truncate()
                                            .child(SharedString::from(el_name)),
                                    )
                                }),
                        )
                        .when(
                            lod == IslesLod::Near && !el_summary.trim().is_empty(),
                            |d| {
                                d.child(
                                    div()
                                        .mt(px(2.0))
                                        .text_size(px(10.0))
                                        .text_color(p.ink(3).solid())
                                        .truncate()
                                        .child(SharedString::from(el_summary)),
                                )
                            },
                        );
                    let card_hover = HoverCard::new(
                        ElementId::Name(format!("se-isles-hc-{isl_id}-{g_idx}-{el_id}").into()),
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
                    );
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
                        .when(!is_origin, |d| d.border_1())
                        .border_color(border_c)
                        .when(is_focused || is_origin, |d| d.bg(card_color.alpha(0.12)))
                        .when(is_dim, |d| d.opacity(0.32))
                        .cursor_pointer()
                        .overflow_hidden()
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            if *over {
                                if this.hovered_element.as_deref() != Some(hover_id.as_str()) {
                                    this.hovered_element = Some(hover_id.clone());
                                    cx.notify();
                                }
                            } else if this.hovered_element.as_deref() == Some(hover_id.as_str()) {
                                this.hovered_element = None;
                                cx.notify();
                            }
                        }))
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
                        .into_any_element();
                    children.push(card);
                }
            }

            if model.total_elements == 0 {
                children.push(
                    div()
                        .mt(px(6.0))
                        .px(px(6.0))
                        .text_size(px(11.0))
                        .text_color(p.ink(3).solid())
                        .child(t(cx, k_empty::CATEGORY_NO_ELEMENTS))
                        .into_any_element(),
                );
            }

            let target_level_drop = model.creation_level_id.clone();
            let island_box = div()
                .id(ElementId::Name(format!("se-category-box-{isl_id}").into()))
                .absolute()
                .left(px(box_x))
                .top(px(box_y))
                .w(px(box_w.max(64.0)))
                .h(px(box_h.max(36.0)))
                .rounded(px(radius::MD))
                .border_1()
                .border_color(if is_drop {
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
                        if drag.mode == ElementLayoutMode::Isles
                            && let Some(onto_level) = target_level_drop.as_deref()
                        {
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

    #[allow(clippy::too_many_arguments)]
    fn render_relate_cells(
        &self,
        weights: &HashMap<String, f32>,
        neighbourhood: &Option<HashSet<String>>,
        dimmed: &Option<HashSet<String>>,
        hidden: &Option<HashSet<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Bounds<Pixels>>) {
        let p = Theme::of(window, cx).palette;
        let fallback = &self.cached_isle_starts;
        let mut out = Vec::with_capacity(self.elements.len());
        let mut bounds = Vec::with_capacity(self.elements.len());

        for element in &self.elements {
            if hidden.as_ref().is_some_and(|set| set.contains(&element.id)) {
                continue;
            }
            let Some(pos) = self
                .relate_live
                .get(&element.id)
                .or_else(|| fallback.get(&element.id))
                .copied()
            else {
                continue;
            };
            let show_name = self.relate_name_shown(&element.id, neighbourhood);
            let (hw, hh) = self.relate_card_half(element, show_name);
            let sx = pos.x_f32() * self.zoom + self.pan.x;
            let sy = pos.y_f32() * self.zoom + self.pan.y;
            let cell_w = ((hw as f32) * 2.0 * self.zoom).max(24.0);
            let cell_h = ((hh as f32) * 2.0 * self.zoom).max(20.0);

            let card = Bounds::new(
                point(px(sx - cell_w * 0.5), px(sy - cell_h * 0.5)),
                size(px(cell_w), px(cell_h)),
            );
            bounds.push(card);

            let cat_color = self.element_color(element).unwrap_or_else(|| p.ink(2));
            let is_focused = self.isle_focus.as_deref() == Some(element.id.as_str());

            let is_neighbour = neighbourhood
                .as_ref()
                .is_some_and(|set| set.contains(&element.id));
            let is_dim =
                !is_focused && dimmed.as_ref().is_some_and(|set| set.contains(&element.id));
            let is_pinned = element.relation_pin.is_some();
            let weight = weights.get(&element.id).copied().unwrap_or(0.0);

            let el_id = element.id.clone();
            let el_name = relations::card_name(&element.name);
            let el_id_for_label = el_id.clone();
            let drag_payload = ElementCarryDrag {
                element_id: el_id.clone(),
                element_name: el_name.clone(),
                color: Some(cat_color),
                from_island_id: element.home_island_id.clone(),
                mode: ElementLayoutMode::Relate,
                origin_world: pos,
            };

            let is_origin = self.relation_source.as_deref() == Some(element.id.as_str());
            let border_c = if is_origin {
                p.accent.solid()
            } else if is_focused {
                cat_color.solid()
            } else if is_pinned || is_neighbour {
                cat_color.alpha(0.65)
            } else {
                cat_color.alpha(0.28)
            };

            let mark_id = format!("se-relate-mark-{el_id}");
            let hover_id = el_id.clone();
            let hover_title = el_name.clone();
            let hover_summary = element.summary.clone();
            let hover_kind = element.sand_kind;
            let hover_mentions = self
                .cooccurrences
                .mentions
                .get(&el_id)
                .copied()
                .unwrap_or(0);
            let hover_cat: SharedString = self
                .island_models
                .iter()
                .find(|m| m.island_id == element.home_island_id && !m.is_uncategorized)
                .map(|m| SharedString::from(m.title.clone()))
                .unwrap_or_else(|| t(cx, k_se::UNCATEGORIZED));
            let cell_inner = div()
                .size_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .child(
                    KindMark::new(ElementId::Name(mark_id.into()), element.sand_kind)
                        .color(cat_color)
                        .scale((9.0 + weight * 4.0) / 14.0),
                )
                .when(show_name, |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!(
                                "se-relate-name-{el_id_for_label}"
                            )))
                            .debug_selector(move || format!("se-relate-name-{el_id_for_label}"))
                            .font_family(dr_ui::fonts::SANS)
                            .font_weight(dr_ui::fonts::weight::REGULAR)
                            .text_size(px(11.5))
                            .text_color(p.ink(1).solid())
                            .truncate()
                            .child(SharedString::from(el_name.clone())),
                    )
                });
            let cell_hover = HoverCard::new(
                ElementId::Name(format!("se-relate-hc-{el_id}").into()),
                cell_inner,
                move |_, cx| {
                    let mut body = CardBody::new(
                        ElementId::Name(format!("se-relate-hc-body-{hover_title}").into()),
                        hover_title.clone(),
                    )
                    .mark(hover_kind, Some(cat_color))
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
            );
            let cell = div()
                .id(ElementId::Name(format!("se-relate-card-{el_id}").into()))
                .debug_selector({
                    let id = el_id.clone();
                    move || format!("se-relate-card-{id}")
                })
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(el_name))
                .absolute()
                .left(card.origin.x)
                .top(card.origin.y)
                .w(card.size.width)
                .h(card.size.height)
                .px(px(6.0))
                .rounded(px(radius::SM))
                .when(is_origin, |d| d.border_2())
                .when(!is_origin, |d| d.border_1())
                .border_color(border_c)
                .bg(if is_focused || is_origin {
                    cat_color.alpha(0.16)
                } else {
                    p.paper.alpha(0.90)
                })
                .when(is_dim, |d| d.opacity(0.32))
                .cursor_pointer()
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        if this.hovered_element.as_deref() != Some(hover_id.as_str()) {
                            this.hovered_element = Some(hover_id.clone());
                            cx.notify();
                        }
                    } else if this.hovered_element.as_deref() == Some(hover_id.as_str()) {
                        this.hovered_element = None;
                        cx.notify();
                    }
                }))
                .on_drag(drag_payload, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.click_entity("entry", &el_id, event.modifiers().shift, window, cx);
                    }),
                )
                .child(cell_hover)
                .into_any_element();
            out.push(cell);
        }

        (out, bounds)
    }

    fn render_lines_canvas(
        &self,
        sand_pairs: Rc<[IslePair]>,
        relate_edges: Rc<[RelateEdgeView]>,
        neighbourhood: Option<HashSet<String>>,
        isolated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Canvas<()> {
        let p = Theme::of(window, cx).palette;
        let sand_color = p.ink(3).solid();
        let zoom = self.zoom;
        let pan = self.pan;
        let mode = self.layout_mode;
        let centers: HashMap<String, (f32, f32)> = match mode {
            ElementLayoutMode::Isles => self
                .element_centers
                .iter()
                .map(|(id, c)| (id.clone(), (c.x, c.y)))
                .collect(),
            ElementLayoutMode::Relate => self
                .relate_live
                .iter()
                .map(|(id, pt)| (id.clone(), (pt.x_f32(), pt.y_f32())))
                .collect(),
        };
        let active_id = self
            .isle_focus
            .clone()
            .or_else(|| self.hovered_element.clone());
        let selected_edge_id = self.selected_edge_id.clone();
        let hovered_edge_id = self.hovered_relation_edge.clone();
        let painted_arrows = self.painted_relation_arrows.clone();

        canvas(
            move |_, _, _| {},
            move |bounds, _, window, _| {
                let mut painted_arrows = painted_arrows.borrow_mut();
                painted_arrows.clear();
                let origin = bounds.origin;
                let min_sx = f32::from(origin.x) - 16.0;
                let min_sy = f32::from(origin.y) - 16.0;
                let max_sx = f32::from(origin.x + bounds.size.width) + 16.0;
                let max_sy = f32::from(origin.y + bounds.size.height) + 16.0;
                let to_screen = |wx: f32, wy: f32| -> Point<Pixels> {
                    point(
                        origin.x + px(wx * zoom + pan.x),
                        origin.y + px(wy * zoom + pan.y),
                    )
                };

                // 1. Prose shared-paragraph sand lines (`正文同段`), batched into quantized
                //    `(strength_bucket, touches_active)` strokes to avoid per-pair tessellation.
                const SAND_BUCKETS: usize = 16;
                let most = sand_pairs
                    .iter()
                    .map(|sp| sp.count)
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let has_active = active_id.is_some();
                let mut sand_batches: [Option<(strokes::Strokes, f32)>; SAND_BUCKETS * 2] =
                    std::array::from_fn(|_| None);

                for pair in sand_pairs.iter() {
                    if isolated
                        && let Some(vis) = &neighbourhood
                        && (!vis.contains(&pair.a) || !vis.contains(&pair.b))
                    {
                        continue;
                    }
                    let Some(&(x0, y0)) = centers.get(&pair.a) else {
                        continue;
                    };
                    let Some(&(x2, y2)) = centers.get(&pair.b) else {
                        continue;
                    };
                    let dx = x2 - x0;
                    let dy = y2 - y0;
                    let cx_pt = (x0 + x2) * 0.5 - dy * 0.08;
                    let cy_pt = (y0 + y2) * 0.5 + dx * 0.08;
                    let p0 = to_screen(x0, y0);
                    let p2 = to_screen(x2, y2);
                    let ctrl = to_screen(cx_pt, cy_pt);
                    let p_min_x = f32::from(p0.x).min(f32::from(p2.x)).min(f32::from(ctrl.x));
                    let p_max_x = f32::from(p0.x).max(f32::from(p2.x)).max(f32::from(ctrl.x));
                    let p_min_y = f32::from(p0.y).min(f32::from(p2.y)).min(f32::from(ctrl.y));
                    let p_max_y = f32::from(p0.y).max(f32::from(p2.y)).max(f32::from(ctrl.y));
                    if p_max_x < min_sx || p_min_x > max_sx || p_max_y < min_sy || p_min_y > max_sy
                    {
                        continue;
                    }

                    let raw_strength = ((pair.count as f32) / (most as f32)).clamp(0.0, 1.0);
                    let q_idx = ((raw_strength * ((SAND_BUCKETS - 1) as f32)).round() as usize)
                        .min(SAND_BUCKETS - 1);
                    let strength = (q_idx as f32) / ((SAND_BUCKETS - 1) as f32);
                    let touches = active_id
                        .as_deref()
                        .is_some_and(|aid| pair.a == aid || pair.b == aid);
                    let slot = q_idx * 2 + usize::from(touches);
                    let (builder, _) = sand_batches[slot].get_or_insert_with(|| {
                        let mut alpha = 0.18 + strength * 0.42;
                        if has_active {
                            alpha = if touches {
                                (alpha * 1.7).min(0.90)
                            } else {
                                alpha * 0.15
                            };
                        }
                        let stroke_w = (1.2 + strength * 2.0).clamp(1.0, 3.2);
                        (strokes::Strokes::new(px(stroke_w)), alpha)
                    });
                    builder.curve(p0, ctrl, p2);
                }

                for (builder, alpha) in sand_batches.into_iter().flatten() {
                    if let Some(path) = builder.into_path() {
                        window.paint_path(path, sand_color.alpha(alpha));
                    }
                }

                // 2. Canonical relation arcs
                for edge in relate_edges.iter() {
                    let is_selected = hovered_edge_id.as_deref() == Some(edge.id.as_str())
                        || selected_edge_id.as_deref() == Some(edge.id.as_str())
                        || active_id
                            .as_deref()
                            .is_some_and(|aid| edge.from_id == aid || edge.to_id == aid);
                    if isolated && active_id.is_some() && !is_selected {
                        continue;
                    }
                    let alpha = if is_selected {
                        0.96
                    } else if active_id.is_some() {
                        0.18
                    } else {
                        0.80
                    };
                    let stroke_w = if is_selected { 2.2 } else { 1.5 };
                    let mut builder = strokes::Strokes::new(px(stroke_w));
                    builder.curve(
                        to_screen(edge.p0.x_f32(), edge.p0.y_f32()),
                        to_screen(edge.ctrl.x_f32(), edge.ctrl.y_f32()),
                        to_screen(edge.p2.x_f32(), edge.p2.y_f32()),
                    );
                    if let Some(path) = builder.into_path() {
                        window.paint_path(path, edge.color.alpha(alpha));
                    }
                    if mode == ElementLayoutMode::Relate
                        && let Some(arrow) = edge.arrow(|p| to_screen(p.x_f32(), p.y_f32()), zoom)
                    {
                        let mut head = PathBuilder::fill();
                        head.move_to(arrow.tip);
                        head.line_to(arrow.wings[0]);
                        head.line_to(arrow.wings[1]);
                        head.close();
                        if let Ok(path) = head.build() {
                            window.paint_path(path, edge.color.alpha(alpha));
                            painted_arrows.push(arrow);
                        }
                    }
                }
            },
        )
        .size_full()
    }
}

impl Render for ElementOverview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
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
        let hidden: Option<HashSet<String>> =
            (self.isolated && neighbourhood.is_some()).then(|| {
                let nb = neighbourhood.as_ref().unwrap();
                self.elements
                    .iter()
                    .filter(|e| !nb.contains(&e.id))
                    .map(|e| e.id.clone())
                    .collect()
            });

        let sand_pairs = self.active_sand_pairs_rc();
        let relate_edges: Rc<[RelateEdgeView]> = self.build_relate_edges(p.ink(2)).into();
        let (world_items, card_bounds) = match self.layout_mode {
            ElementLayoutMode::Isles => (
                self.render_isles_canvas(
                    lod,
                    &self.cached_mark_weights,
                    &neighbourhood,
                    &dimmed,
                    &hidden,
                    window,
                    cx,
                ),
                Vec::new(),
            ),
            ElementLayoutMode::Relate => self.render_relate_cells(
                &self.cached_mark_weights,
                &neighbourhood,
                &dimmed,
                &hidden,
                window,
                cx,
            ),
        };
        let role_badges = if self.layout_mode == ElementLayoutMode::Relate {
            self.render_relate_role_labels(&relate_edges, &card_bounds, window, cx)
        } else {
            Vec::new()
        };
        let hit_edges = relate_edges.clone();

        let lines_canvas = self.render_lines_canvas(
            sand_pairs,
            relate_edges,
            neighbourhood,
            self.isolated,
            window,
            cx,
        );

        let legend = self.render_legend(window, cx);
        let island = self.render_floating_island(window, cx);
        let relation_composer = self.render_relation_composer(window, cx);

        let entity = cx.entity();
        let bounds_probe = canvas(
            move |bounds, _, cx| {
                entity.update(cx, |this, _| {
                    this.viewport_bounds = Some(bounds);
                });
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
                    .unwrap_or_default();
                let banner_text = format!(
                    "{src_name} — {}",
                    t(cx, keys::shell_ui::PICK_RELATION_TARGET)
                );
                div()
                    .id("se-relation-source-banner")
                    .absolute()
                    .top(px(14.0))
                    .left(px(16.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(radius::MD))
                    .bg(p.paper.solid())
                    .border_1()
                    .border_color(p.accent.alpha(0.55))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.ink(1).solid())
                            .child(SharedString::from(banner_text)),
                    )
                    .child(
                        Button::new("se-relation-banner-cancel", t(cx, keys::common::CANCEL))
                            .text()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_relation(cx))),
                    )
                    .into_any_element()
            });

        div()
            .id("se-viewport")
            .debug_selector(|| "se-viewport".into())
            .track_focus(&self.relation_focus)
            .on_action(cx.listener(|this, _: &dr_shell::actions::Dismiss, _, cx| {
                if this.dismiss_one_layer(cx) {
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.paper.solid())
            .on_drag_move::<ElementCarryDrag>(cx.listener(Self::on_drag_move))
            .on_drag_move::<SheetResizeDrag>(cx.listener(Self::on_sheet_resize_move))
            .on_drop(cx.listener(|this, drag: &IslandCarryDrag, window, cx| {
                this.on_island_drop(drag, window, cx);
            }))
            .on_drop(cx.listener(|this, drag: &ElementCarryDrag, _window, cx| {
                this.drop_island_id = None;
                this.active_drag_sim = None;
                if drag.mode == ElementLayoutMode::Relate
                    && let Some(pos) = this.relate_live.get(&drag.element_id).copied()
                {
                    this.pin_element_in_relate(&drag.element_id, pos, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                    this.selected_edge_id = None;
                    this.pan_drag = Some((event.position, this.pan));
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _window, cx| {
                    if let Some((start_pos, start_pan)) = this.pan_drag {
                        if event.pressed_button == Some(MouseButton::Left) {
                            let dx = f32::from(event.position.x - start_pos.x);
                            let dy = f32::from(event.position.y - start_pos.y);
                            this.pan = point(start_pan.x + dx, start_pan.y + dy);
                            cx.notify();
                        } else {
                            this.pan_drag = None;
                            this.persist_overview_memory(cx);
                        }
                    }
                    if this.layout_mode == ElementLayoutMode::Relate {
                        this.point_relation_edge(event.position, &hit_edges, &card_bounds, cx);
                    }
                }),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !*over {
                    let mut changed = false;
                    if this.hovered_relation_edge.take().is_some() {
                        changed = true;
                    }
                    if this.hovered_element.take().is_some() {
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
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
            .on_pinch(cx.listener(|this, event: &PinchEvent, _window, cx| {
                let factor = (1.0 + event.delta).clamp(0.7, 1.4);
                this.zoom_at(factor, event.position, cx);
                cx.stop_propagation();
            }))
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
            }))
            .child(div().absolute().inset_0().child(bounds_probe))
            .child(div().absolute().inset_0().child(lines_canvas))
            .children(role_badges)
            .children(world_items)
            .when(self.island_models.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(p.ink(3).solid())
                        .child(t(cx, k_empty::NO_CATEGORIES)),
                )
            })
            .child(legend)
            .children(relation_banner)
            .children(island)
            .children(relation_composer)
    }
}
