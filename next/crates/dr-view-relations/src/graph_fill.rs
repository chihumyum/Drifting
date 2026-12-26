//! The relation graph the right sidebar's 「关系」 shows when it fills the
//! workspace (`铺满`), beside the cards.
//!
//! 2026-12-06 author: 「右栏的relations之前我想做成类似obsidian 的 d3 force那种」.
//! The names float in a running force simulation ([`crate::force`]): they
//! push each other apart, links pull their ends together, everything leans
//! gently to the middle. Opened, the graph spreads out from the middle and
//! slows to a stop; a frame is asked for only while it moves.
//!
//! - Pressing a name and moving holds it under the pointer (its neighbours
//!   come along); let go, it is free again and the graph settles. Pressing
//!   the paper and moving pans. A held name or pan follows the pointer over
//!   the detail card too, through a window listener the canvas keeps up.
//! - A click on a name opens the shared detail card over the graph's top
//!   right and draws the name selected (`crate::rail::peek`); a double
//!   click opens the entry in a tab. The card keeps the pointer: the
//!   wheel, hover and clicks over it never reach the graph.
//! - Scrolling pans; ⌘ (Ctrl elsewhere) with the wheel, or a pinch, zooms
//!   about the pointer: as the left column's islands do.
//! - Hovering a name lights it and its links and fades the rest; the chips
//!   above show or hide each relation (its names stay in the physics, so
//!   the others do not jump).
//!
//! Everything is painted on one canvas; each name also has an empty
//! element with its title for assistive technology, the debug bridge and
//! the tests.
//!
//! On a phone the graph is alone in the window and a finger moves it
//! ([`crate::graph_phone`]).

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use dr_i18n::keys;
use dr_model::v3::RelationDirection;
use dr_shell::strings::t;
use dr_ui::{
    Theme, anim,
    components::{PanelIconButton, on_second_click, tooltip},
    fonts::{Role, weight},
    glass,
    sand::{self, Icon, MarkLook},
    style::DrStyled as _,
    tokens::{Rgb, radius, surface},
};
use dr_view_peek::EntryPeek;
use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, ElementId, Entity, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement as _, PathBuilder, PinchEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent,
    SharedString, StatefulInteractiveElement as _, Styled as _, TextAlign, TextRun, Window, canvas,
    div, point, prelude::FluentBuilder as _, px, size,
};

use crate::force::{Node, NodeSpec, Simulation};
use crate::graph_phone;
use crate::rail::{Card, OpenEntry, RelationsRail};

/// Calm ink-wash relation hues (RGB) used to distinguish relation types on the
/// force-directed graph canvas.
const TYPE_HUES: [Rgb; 8] = [
    Rgb::hex(0x9A543E), // terracotta
    Rgb::hex(0x4A678A), // indigo
    Rgb::hex(0x4E7A5D), // sage
    Rgb::hex(0xA17A38), // ochre
    Rgb::hex(0x7B5683), // plum
    Rgb::hex(0x3F7A7D), // slate-teal
    Rgb::hex(0x8C6248), // bronze
    Rgb::hex(0x9C5368), // rose-ink
];

/// The zoom's range and the wheel's and pinch's step (the islands').
pub const ZOOM_MIN: f32 = 0.4;
pub const ZOOM_MAX: f32 = 2.4;
/// A name's box at zoom 1.
const NAME_SIZE: f32 = 13.0;
const NAME_LINE: f32 = 18.0;
const NODE_PAD_X: f32 = 9.0;
const NODE_H: f32 = 26.0;
const MARK: f32 = 10.0;
const MARK_GAP: f32 = 5.0;
const NAME_MAX: f32 = 172.0 - 2.0 * NODE_PAD_X - MARK - MARK_GAP;
/// An edge's name at zoom 1.
const LABEL_SIZE: f32 = 10.5;
const LABEL_LINE: f32 = 14.0;
const LABEL_PAD_X: f32 = 5.0;
const LABEL_MAX: f32 = 96.0 - 2.0 * LABEL_PAD_X;
/// How far a press must move before it is a drag, not a click.
const DRAG_SLOP: f32 = 3.0;
/// The room kept round the whole graph while the view follows it.
const FIT_MARGIN: f32 = 24.0;

/// How far the graph was panned for its sheet's name to be seen beside it,
/// and where that left it.
struct Revealed {
    by: f32,
    pan: (f32, f32),
    zoom: f32,
}

/// One name the rail hands the graph.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphNode {
    pub id: String,
    pub title: SharedString,
    pub mark: sand::Kind,
}

/// One relation between two names (one pair of a row).
#[derive(Clone, Debug, PartialEq)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub relation: String,
    pub name: SharedString,
    pub directed: bool,
    pub color: Rgb,
}

/// One relation's chip above the graph.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphKind {
    pub id: String,
    pub name: SharedString,
    pub pairs: usize,
    pub color: Rgb,
}

/// What the graph shows: the rail's cards, read as names and links.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphInput {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub kinds: Vec<GraphKind>,
}

impl GraphInput {
    /// The graph of `cards`, the names as `look` gives them (an entry it
    /// does not know, not live, is left out).
    pub fn of(
        cards: &[Card],
        accent: Rgb,
        look: impl Fn(&str) -> Option<(SharedString, sand::Kind)>,
    ) -> GraphInput {
        let mut input = GraphInput::default();
        let mut seen: BTreeMap<String, GraphNode> = BTreeMap::new();
        for card in cards {
            let Some(rel) = &card.relation else {
                continue;
            };
            let color = if input.kinds.is_empty() {
                accent
            } else {
                TYPE_HUES[(input.kinds.len() - 1) % TYPE_HUES.len()]
            };
            input.kinds.push(GraphKind {
                id: rel.id.clone(),
                name: rel.name.clone().into(),
                pairs: rel.pair_count,
                color,
            });
            let directed = rel.direction == RelationDirection::Directed;
            for row in &card.rows {
                for l in &row.left {
                    for r in &row.right {
                        if l == r {
                            continue;
                        }
                        let (Some(a), Some(b)) = (look(l), look(r)) else {
                            continue;
                        };
                        for (id, (title, mark)) in [(l, a), (r, b)] {
                            seen.entry(id.clone()).or_insert_with(|| GraphNode {
                                id: id.clone(),
                                title,
                                mark,
                            });
                        }
                        input.edges.push(GraphEdge {
                            from: l.clone(),
                            to: r.clone(),
                            relation: rel.id.clone(),
                            name: rel.name.clone().into(),
                            directed,
                            color,
                        });
                    }
                }
            }
        }
        input.nodes = seen.into_values().collect();
        input
    }
}

/// A name's text as measured once: cut with an ellipsis past [`NAME_MAX`].
#[derive(Clone, Debug)]
struct Measured {
    title: SharedString,
    shown: SharedString,
    width: f32,
}

/// What a press on the canvas is doing.
#[derive(Clone, Debug)]
enum Press {
    /// The paper: moving pans from `pan`.
    Pan {
        down: Point<Pixels>,
        pan: (f32, f32),
    },
    /// A name: a click, or once it has moved `DRAG_SLOP`, held under the
    /// pointer `grab` away from its middle (world pixels).
    Node {
        id: String,
        down: Point<Pixels>,
        grab: (f32, f32),
        moved: bool,
    },
}

/// The graph of the rail's relations, filling the workspace.
pub struct RelationGraph {
    input: GraphInput,
    dirty: bool,
    sim: Simulation,
    names: HashMap<String, Measured>,
    labels: HashMap<SharedString, Measured>,
    pan: (f32, f32),
    zoom: f32,
    /// The view keeps the whole graph in sight (never above 100 %) until
    /// the author pans, zooms or presses on it; the zoom reset and the
    /// relayout give it back.
    follow: bool,
    hover: Option<String>,
    hidden: HashSet<String>,
    press: Option<Press>,
    /// The canvas's bounds when it was last painted (window coordinates).
    viewport: Rc<Cell<Bounds<Pixels>>>,
    /// Each drawn name's box in window coordinates, in paint order.
    hits: Vec<(String, Bounds<Pixels>)>,
    /// What a double click on a name does: the entry in a tab.
    open: OpenEntry,
    /// What a single click on a name does: the detail card, or the entry
    /// when there is no card.
    pick: OpenEntry,
    /// The detail card, over the graph's top right, and the sheet beside it.
    peek: Option<Entity<EntryPeek>>,
    /// The sheet was beside the graph when the viewport last changed size.
    beside: bool,
    revealed: Option<Revealed>,
    /// The names the last frame drew lit.
    lit: Vec<String>,
    bold_node: Option<String>,
    node_glass: HashMap<String, glass::GlassState>,
    /// Drawn for a finger, alone in a phone's window.
    phone: bool,
}

impl RelationGraph {
    pub fn new() -> RelationGraph {
        RelationGraph {
            input: GraphInput::default(),
            dirty: false,
            sim: Simulation::default(),
            names: HashMap::new(),
            labels: HashMap::new(),
            pan: (0.0, 0.0),
            zoom: 1.0,
            follow: true,
            hover: None,
            hidden: HashSet::new(),
            press: None,
            viewport: Rc::new(Cell::new(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(640.0), px(520.0)),
            ))),
            hits: Vec::new(),
            open: Rc::new(|_, _, _| {}),
            pick: Rc::new(|_, _, _| {}),
            peek: None,
            beside: false,
            revealed: None,
            lit: Vec::new(),
            bold_node: None,
            node_glass: HashMap::new(),
            phone: false,
        }
    }

    /// Another book: everything starts again.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        let viewport = self.viewport.clone();
        *self = RelationGraph::new();
        self.viewport = viewport;
        cx.notify();
    }

    /// The rail's cards as they are now; what opens a name.
    pub fn set_input(&mut self, input: GraphInput, open: OpenEntry, cx: &mut Context<Self>) {
        self.open = open;
        if input != self.input {
            self.input = input;
            self.dirty = true;
            if self
                .hover
                .as_ref()
                .is_some_and(|h| !self.input.nodes.iter().any(|n| &n.id == h))
            {
                self.hover = None;
            }
            cx.notify();
        }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn pan(&self) -> (f32, f32) {
        self.pan
    }

    pub fn hovered(&self) -> Option<&str> {
        self.hover.as_deref()
    }

    /// The names the last frame drew lit (hovered, or the detail card's).
    pub fn lit_names(&self) -> &[String] {
        &self.lit
    }

    /// The text weight the last frame painted for node `id`.
    pub fn node_weight(&self, id: &str) -> Option<FontWeight> {
        self.hits.iter().any(|(hit_id, _)| hit_id == id).then(|| {
            if self.bold_node.as_deref() == Some(id) {
                weight::MEDIUM
            } else {
                weight::REGULAR
            }
        })
    }

    /// The detail card a click on a name opens and what that click does;
    /// without a card a click opens the entry.
    pub fn set_peek(
        &mut self,
        peek: Option<Entity<EntryPeek>>,
        pick: OpenEntry,
        _cx: &mut Context<Self>,
    ) {
        self.peek = peek;
        self.pick = pick;
    }

    /// Whether the simulation still moves (and frames are still asked for).
    pub fn is_running(&self) -> bool {
        self.sim.running()
    }

    /// The simulation (its positions are world pixels, the middle at 0).
    pub fn simulation(&self) -> &Simulation {
        &self.sim
    }

    /// Where a name's box was last drawn, in window coordinates.
    pub fn node_bounds(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.hits.iter().find(|(n, _)| n == id).map(|(_, b)| *b)
    }

    /// Each name the last frame laid out, with its box, in paint order.
    pub(crate) fn names_drawn(&self) -> impl Iterator<Item = (&str, &Bounds<Pixels>)> {
        self.hits.iter().map(|(id, b)| (id.as_str(), b))
    }

    pub(crate) fn kinds(&self) -> &[GraphKind] {
        &self.input.kinds
    }

    pub fn hidden_kinds(&self) -> &HashSet<String> {
        &self.hidden
    }

    pub fn toggle_kind(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.hidden.remove(id) {
            self.hidden.insert(id.to_owned());
        }
        cx.notify();
    }

    /// Zooms by `factor` keeping the world point under `at` (window
    /// coordinates) where it is, as the islands do.
    pub fn zoom_at(&mut self, factor: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.let_go_of_view();
        if self.scale_about(factor, at) {
            cx.notify();
        }
    }

    /// The view is the author's from here on. While there is no name to look
    /// at it is nobody's: the first ones still come into it.
    pub(crate) fn let_go_of_view(&mut self) {
        self.follow &= self.sim.nodes().is_empty();
    }

    /// Whether the zoom changed: it does not past its range.
    pub(crate) fn scale_about(&mut self, factor: f32, at: Point<Pixels>) -> bool {
        let old = self.zoom;
        let new = (old * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        if (new - old).abs() <= f32::EPSILON {
            return false;
        }
        let b = self.viewport.get();
        let (lx, ly) = (
            f32::from(at.x - b.origin.x) - f32::from(b.size.width) * 0.5,
            f32::from(at.y - b.origin.y) - f32::from(b.size.height) * 0.5,
        );
        let (wx, wy) = ((lx - self.pan.0) / old, (ly - self.pan.1) / old);
        self.pan = (lx - wx * new, ly - wy * new);
        self.zoom = new;
        true
    }

    pub(crate) fn move_by(&mut self, by: Point<Pixels>) {
        self.pan.0 += f32::from(by.x);
        self.pan.1 += f32::from(by.y);
    }

    /// Whether the view still follows the whole graph.
    pub fn follows(&self) -> bool {
        self.follow
    }

    /// The whole graph in view again, and kept there while it moves.
    pub fn fit_view(&mut self, cx: &mut Context<Self>) {
        self.follow = true;
        self.fit();
        cx.notify();
    }

    /// Every name in view with [`FIT_MARGIN`] round it, at 100 % or less
    /// (not below [`ZOOM_MIN`]), the middle of the graph in the middle. On a
    /// phone never so small that the names cannot be read
    /// ([`graph_phone::OPENS`]): it is then where most of them are.
    fn fit(&mut self) {
        let mut nodes = self.sim.nodes().iter();
        let Some(first) = nodes.next() else {
            return;
        };
        let edges = |n: &Node| {
            (
                n.x - n.half.0,
                n.y - n.half.1,
                n.x + n.half.0,
                n.y + n.half.1,
            )
        };
        let (mut x0, mut y0, mut x1, mut y1) = edges(first);
        let (mut sum, mut count) = ((first.x, first.y), 1.0);
        for n in nodes {
            let (a, b, c, d) = edges(n);
            (x0, y0, x1, y1) = (x0.min(a), y0.min(b), x1.max(c), y1.max(d));
            sum = (sum.0 + n.x, sum.1 + n.y);
            count += 1.0;
        }
        let vb = self.viewport.get();
        let ((least, most), foot) = if self.phone {
            (graph_phone::OPENS, graph_phone::FOOT)
        } else {
            ((ZOOM_MIN, 1.0), 0.0)
        };
        let room_w = f32::from(vb.size.width) - 2.0 * FIT_MARGIN;
        let room_h = f32::from(vb.size.height) - 2.0 * FIT_MARGIN - foot;
        if room_w <= 0.0 || room_h <= 0.0 {
            return;
        }
        let zoom = (room_w / (x1 - x0).max(1.0))
            .min(room_h / (y1 - y0).max(1.0))
            .clamp(least, most);
        self.zoom = zoom;
        let middle = if self.phone {
            (
                RelationGraph::opens_at((x0, x1), sum.0 / count, room_w / zoom),
                RelationGraph::opens_at((y0, y1), sum.1 / count, room_h / zoom),
            )
        } else {
            ((x0 + x1) * 0.5, (y0 + y1) * 0.5)
        };
        self.pan = (-middle.0 * zoom, -middle.1 * zoom - foot * 0.5);
    }

    /// The viewport was `old` until this frame. The pan is from its middle,
    /// so a sheet opening, closing or dragged beside it would move every name
    /// by half its width: they stay where they were, but for the name the
    /// sheet is open on, which comes out from the edge when that cut it off
    /// and goes back when the sheet closes.
    fn viewport_changed(&mut self, old: Bounds<Pixels>, cx: &App) {
        let peek = self.peek.as_ref().map(|p| p.read(cx));
        let beside = peek.is_some_and(EntryPeek::is_beside);
        let was = std::mem::replace(&mut self.beside, beside);
        if self.follow || !(beside || was) {
            return;
        }
        // As long as the author has not moved the graph since.
        let mut by = self
            .revealed
            .take()
            .filter(|r| r.pan == self.pan && r.zoom == self.zoom)
            .map_or(0.0, |r| r.by);
        let now = self.viewport.get();
        self.pan.0 += f32::from(old.size.width - now.size.width) * 0.5;
        if !beside {
            self.pan.0 += by;
            return;
        }
        if let Some(name) = peek
            .and_then(EntryPeek::subject)
            .and_then(|id| self.name_box(id))
        {
            let hidden = f32::from(name.right() - now.right() + px(FIT_MARGIN)).max(0.0);
            self.pan.0 -= hidden;
            by += hidden;
        }
        self.revealed = (by > 0.0).then_some(Revealed {
            by,
            pan: self.pan,
            zoom: self.zoom,
        });
    }

    pub(crate) fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.viewport.get()
    }

    pub(crate) fn viewport_middle(&self) -> Point<Pixels> {
        self.viewport.get().center()
    }

    /// A window point in world pixels.
    fn to_world(&self, at: Point<Pixels>) -> (f32, f32) {
        let c = self.viewport_middle();
        (
            (f32::from(at.x - c.x) - self.pan.0) / self.zoom,
            (f32::from(at.y - c.y) - self.pan.1) / self.zoom,
        )
    }

    /// A name's box in window coordinates under the current pan and zoom
    /// (what the next frame draws).
    pub(crate) fn name_box(&self, id: &str) -> Option<Bounds<Pixels>> {
        let ((x, y), m) = (self.sim.position(id)?, self.names.get(id)?);
        let vb = self.viewport.get();
        let zoom = self.zoom;
        let text_scale = ((NAME_SIZE * zoom * 2.0).round() / 2.0) / NAME_SIZE;
        let w = (2.0 * NODE_PAD_X + MARK + MARK_GAP) * zoom + m.width * text_scale;
        let h = NODE_H * zoom;
        let sx = f32::from(vb.size.width) * 0.5 + self.pan.0 + x * zoom;
        let sy = f32::from(vb.size.height) * 0.5 + self.pan.1 + y * zoom;
        Some(Bounds::new(
            vb.origin + point(px(sx - w * 0.5), px(sy - h * 0.5)),
            size(px(w), px(h)),
        ))
    }

    /// A scroll or pinch moved the graph under a pointer that stayed put:
    /// the hover is the name it is over now, not the one carried away.
    fn rehover(&mut self, at: Point<Pixels>) {
        if self.press.is_some() {
            return;
        }
        self.hover = self
            .hits
            .iter()
            .rev()
            .map(|(id, _)| id)
            .find(|id| self.name_box(id).is_some_and(|b| b.contains(&at)))
            .cloned();
    }

    fn node_under(&self, at: Point<Pixels>) -> Option<String> {
        if self.phone {
            return self.name_by(at);
        }
        self.hits
            .iter()
            .rev()
            .find(|(_, b)| b.contains(&at))
            .map(|(id, _)| id.clone())
    }

    fn on_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        // From the first press the view is the author's. A finger's tap
        // only brings a card up.
        if !self.phone {
            self.let_go_of_view();
        }
        self.press = Some(match self.node_under(e.position) {
            Some(id) => {
                if self.phone {
                    self.hover = Some(id.clone());
                }
                let (wx, wy) = self.to_world(e.position);
                let (nx, ny) = self.sim.position(&id).unwrap_or((wx, wy));
                Press::Node {
                    id,
                    down: e.position,
                    grab: (wx - nx, wy - ny),
                    moved: false,
                }
            }
            None => Press::Pan {
                down: e.position,
                pan: self.pan,
            },
        });
        cx.notify();
    }

    fn on_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.press.is_some() && e.pressed_button != Some(MouseButton::Left) {
            self.finish(None, cx);
        }
        match self.press.clone() {
            Some(Press::Pan { down, pan }) => {
                self.pan = (
                    pan.0 + f32::from(e.position.x - down.x),
                    pan.1 + f32::from(e.position.y - down.y),
                );
                cx.notify();
            }
            Some(Press::Node {
                id,
                down,
                grab,
                moved,
            }) => {
                let far = f32::from(e.position.x - down.x).hypot(f32::from(e.position.y - down.y));
                if moved || far >= DRAG_SLOP {
                    self.follow = false;
                    let (wx, wy) = self.to_world(e.position);
                    self.sim.hold(&id, wx - grab.0, wy - grab.1);
                    self.press = Some(Press::Node {
                        id: id.clone(),
                        down,
                        grab,
                        moved: true,
                    });
                    self.hover = Some(id);
                    cx.notify();
                }
            }
            None => {
                let over = self.node_under(e.position);
                if over != self.hover {
                    self.hover = over;
                    cx.notify();
                }
            }
        }
    }

    /// The press ends (`at`: let go over the canvas). A name that did not
    /// move was clicked: it opens.
    fn finish(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) -> Option<String> {
        let press = self.press.take()?;
        cx.notify();
        // A finger that is off is over nothing.
        let at = at.filter(|_| !self.phone);
        if self.phone {
            self.hover = None;
        }
        match press {
            Press::Pan { .. } => None,
            Press::Node { id, moved, .. } => {
                if moved {
                    self.sim.release();
                    self.hover = at.and_then(|at| self.node_under(at));
                    None
                } else {
                    Some(id)
                }
            }
        }
    }

    /// The graph of the current input, measured: the names' boxes and the
    /// links into the simulation, once a change comes in.
    fn sync(&mut self, window: &mut Window) {
        let mut changed = self.dirty;
        for node in &self.input.nodes {
            if self
                .names
                .get(&node.id)
                .is_none_or(|m| m.title != node.title)
            {
                let m = measure(&node.title, Role::Ui, NAME_SIZE, NAME_MAX, window);
                self.names.insert(node.id.clone(), m);
                changed = true;
            }
        }
        for edge in &self.input.edges {
            if !self.labels.contains_key(&edge.name) {
                let m = measure(&edge.name, Role::Index, LABEL_SIZE, LABEL_MAX, window);
                self.labels.insert(edge.name.clone(), m);
            }
        }
        if !changed {
            return;
        }
        self.dirty = false;
        self.names
            .retain(|id, _| self.input.nodes.iter().any(|n| &n.id == id));
        self.node_glass
            .retain(|id, _| self.input.nodes.iter().any(|n| &n.id == id));
        let specs: Vec<NodeSpec> = self
            .input
            .nodes
            .iter()
            .map(|n| NodeSpec {
                id: n.id.clone(),
                half: (node_width(self.names[&n.id].width) / 2.0, NODE_H / 2.0),
            })
            .collect();
        let links: Vec<(String, String)> = self
            .input
            .edges
            .iter()
            .map(|e| (e.from.clone(), e.to.clone()))
            .collect();
        self.sim.set_graph(&specs, &links);
    }

    fn toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let mut chips = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        for kind in &self.input.kinds {
            let hidden = self.hidden.contains(&kind.id);
            let toggle_id = kind.id.clone();
            let color = kind.color;
            chips = chips.child(
                div()
                    .id(ElementId::Name(
                        format!("relations-graph-type-{}", kind.id).into(),
                    ))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(radius::SM))
                    .border(px(surface::HAIRLINE))
                    .border_color(if hidden {
                        p.hairline()
                    } else {
                        color.alpha(0.35)
                    })
                    .bg(if hidden {
                        p.page.alpha(0.25)
                    } else {
                        color.alpha(0.10)
                    })
                    .cursor_pointer()
                    .hover(|st| st.bg(color.alpha(0.16)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(if hidden {
                        p.ink(4).solid()
                    } else {
                        p.ink(1).solid()
                    })
                    .child(
                        div()
                            .size(px(7.0))
                            .rounded_full()
                            .bg(color.alpha(if hidden { 0.25 } else { 0.9 })),
                    )
                    .child(kind.name.clone())
                    .child(
                        div()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .text_color(p.ink(4).solid())
                            .child(kind.pairs.to_string()),
                    )
                    .on_click(cx.listener(move |graph, _, _, cx| {
                        graph.toggle_kind(&toggle_id, cx);
                    })),
            );
        }

        let zoom_pct = format!("{}%", (self.zoom * 100.0).round() as i32);
        let zoom_out_tip = t(cx, keys::material_editor::ZOOM_OUT);
        let zoom_in_tip = t(cx, keys::material_editor::ZOOM_IN);
        let zoom_reset_tip = t(cx, keys::material_editor::ZOOM_RESET);
        let relayout_tip = t(cx, keys::super_element::relate::RELAYOUT);
        div()
            .flex_none()
            .w_full()
            .px(px(12.0))
            .py(px(8.0))
            .border_b(px(0.5))
            .border_color(p.hairline())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(chips)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("relations-graph-zoom-out-tip")
                            .tooltip(tooltip(zoom_out_tip.clone()))
                            .child(
                                PanelIconButton::new("relations-graph-zoom-out", Icon::Minus)
                                    .label(zoom_out_tip)
                                    .on_click(cx.listener(|graph, _, _, cx| {
                                        let at = graph.viewport_middle();
                                        graph.zoom_at(1.0 / 1.2, at, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("relations-graph-zoom-reset")
                            .px(px(6.0))
                            .h(px(24.0))
                            .rounded(px(radius::SM))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|st| st.bg(p.wash_hover()))
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(2).solid())
                            .tooltip(tooltip(zoom_reset_tip))
                            .child(zoom_pct)
                            .on_click(cx.listener(|graph, _, _, cx| graph.fit_view(cx))),
                    )
                    .child(
                        div()
                            .id("relations-graph-zoom-in-tip")
                            .tooltip(tooltip(zoom_in_tip.clone()))
                            .child(
                                PanelIconButton::new("relations-graph-zoom-in", Icon::Plus)
                                    .label(zoom_in_tip)
                                    .on_click(cx.listener(|graph, _, _, cx| {
                                        let at = graph.viewport_middle();
                                        graph.zoom_at(1.2, at, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("relations-graph-relayout-tip")
                            .tooltip(tooltip(relayout_tip.clone()))
                            .child(
                                PanelIconButton::new("relations-graph-relayout", Icon::Rotate)
                                    .label(relayout_tip)
                                    .on_click(cx.listener(|graph, _, _, cx| {
                                        let seed = graph.sim.seed().wrapping_add(1);
                                        graph.sim.restart_with_seed(seed);
                                        graph.fit_view(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Default for RelationGraph {
    fn default() -> Self {
        RelationGraph::new()
    }
}

/// A name's box width for a text `width` wide.
fn node_width(width: f32) -> f32 {
    2.0 * NODE_PAD_X + MARK + MARK_GAP + width
}

/// `text` shaped at `size` in `role`'s medium weight (the widest it is
/// drawn), cut with an ellipsis to fit `max`.
fn measure(text: &SharedString, role: Role, size: f32, max: f32, window: &Window) -> Measured {
    let width = |s: &SharedString| {
        let run = TextRun {
            len: s.len(),
            font: role.font(weight::MEDIUM),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .shape_line(s.clone(), px(size), &[run], None)
                .width,
        )
    };
    let whole = width(text);
    if whole <= max {
        return Measured {
            title: text.clone(),
            shown: text.clone(),
            width: whole,
        };
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let cut = |n: usize| -> SharedString {
        let end = chars.get(n).map_or(text.len(), |(i, _)| *i);
        format!("{}…", text[..end].trim_end()).into()
    };
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&cut(mid)) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let shown = cut(lo);
    let w = width(&shown);
    Measured {
        title: text.clone(),
        shown,
        width: w,
    }
}

/// One name as painted.
struct PaintNode {
    bounds: Bounds<Pixels>,
    text: SharedString,
    font_size: f32,
    weight: FontWeight,
    text_color: Hsla,
    bg: Hsla,
    border: Hsla,
    mark: sand::Kind,
    mark_color: Rgb,
    mark_level: f32,
    glass: glass::GlassState,
}

/// One link as painted.
#[derive(Clone, Copy)]
struct PaintEdge {
    from: (f32, f32),
    to: (f32, f32),
    offset: f32,
    directed: bool,
    color: Hsla,
    width: f32,
}

/// One link's name as painted, at its middle.
struct PaintLabel {
    at: (f32, f32),
    text: SharedString,
    width: f32,
    color: Rgb,
}

impl Render for RelationGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.phone = Theme::of(window, cx).touch();
        self.sync(window);
        // One step a frame while it moves; none once it has stopped.
        if self.sim.running() {
            self.sim.tick();
            window.request_animation_frame();
        }
        if self.follow {
            self.fit();
        }

        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let zoom = self.zoom;
        let pan = self.pan;
        let vb = self.viewport.get();
        let (half_w, half_h) = (
            f32::from(vb.size.width) * 0.5,
            f32::from(vb.size.height) * 0.5,
        );
        // Viewport-local screen position of a world point.
        let to_screen = |(x, y): (f32, f32)| (half_w + pan.0 + x * zoom, half_h + pan.1 + y * zoom);

        let visible: Vec<&GraphEdge> = self
            .input
            .edges
            .iter()
            .filter(|e| !self.hidden.contains(&e.relation))
            .collect();
        let shown_nodes: HashSet<&str> = visible
            .iter()
            .flat_map(|e| [e.from.as_str(), e.to.as_str()])
            .collect();
        let hover = self.hover.clone();
        let peeked = self
            .peek
            .as_ref()
            .and_then(|p| p.read(cx).subject().map(str::to_owned));
        let mut near: HashSet<&str> = HashSet::new();
        if let Some(h) = hover.as_deref() {
            near.insert(h);
            for e in &visible {
                if e.from == h {
                    near.insert(e.to.as_str());
                } else if e.to == h {
                    near.insert(e.from.as_str());
                }
            }
        }

        // Parallel links between the same two names curve apart.
        let mut totals: HashMap<(&str, &str), usize> = HashMap::new();
        let canon = |a: &str, b: &str| -> (String, String) {
            if a <= b {
                (a.to_owned(), b.to_owned())
            } else {
                (b.to_owned(), a.to_owned())
            }
        };
        for e in &visible {
            let k = if e.from <= e.to {
                (e.from.as_str(), e.to.as_str())
            } else {
                (e.to.as_str(), e.from.as_str())
            };
            *totals.entry(k).or_default() += 1;
        }
        let mut seen: HashMap<(String, String), usize> = HashMap::new();
        let show_all_labels = visible.len() <= 24;
        let mut edges = Vec::with_capacity(visible.len());
        let mut labels = Vec::new();
        for e in &visible {
            let (Some(a), Some(b)) = (self.sim.position(&e.from), self.sim.position(&e.to)) else {
                continue;
            };
            let key = canon(&e.from, &e.to);
            let total = totals
                .get(&(key.0.as_str(), key.1.as_str()))
                .copied()
                .unwrap_or(1);
            let idx = {
                let slot = seen.entry(key).or_insert(0);
                let i = *slot;
                *slot += 1;
                i
            };
            let offset = if total > 1 {
                let centered = idx as f32 - (total as f32 - 1.0) * 0.5;
                centered * 28.0 * if e.from <= e.to { 1.0 } else { -1.0 } * zoom
            } else {
                0.0
            };
            let (from, to) = (to_screen(a), to_screen(b));
            if self.phone && out_of_sight(from, to, offset, vb.size) {
                continue;
            }
            let incident = hover.as_deref().is_some_and(|h| e.from == h || e.to == h);
            let alpha = match hover {
                Some(_) if incident => 0.88,
                Some(_) => 0.14,
                None => 0.56,
            };
            edges.push(PaintEdge {
                from,
                to,
                offset,
                directed: e.directed,
                color: e.color.alpha(alpha),
                width: if incident { 2.0 } else { 1.35 },
            });
            if (hover.is_none() && show_all_labels) || incident {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let len = dx.hypot(dy).max(1.0);
                let (nx, ny) = (-dy / len, dx / len);
                if let Some(m) = self.labels.get(&e.name) {
                    labels.push(PaintLabel {
                        at: (
                            (from.0 + to.0) * 0.5 + nx * offset * 0.5,
                            (from.1 + to.1) * 0.5 + ny * offset * 0.5,
                        ),
                        text: m.shown.clone(),
                        width: m.width,
                        color: e.color,
                    });
                }
            }
        }

        // Names: drawn in id order, the card's and then the hovered one
        // last (on top).
        let font_size = (NAME_SIZE * zoom * 2.0).round() / 2.0;
        let mut order: Vec<&GraphNode> = self
            .input
            .nodes
            .iter()
            .filter(|n| shown_nodes.is_empty() || shown_nodes.contains(n.id.as_str()))
            .collect();
        order.sort_by_key(|n| {
            (
                hover.as_deref() == Some(n.id.as_str()),
                peeked.as_deref() == Some(n.id.as_str()),
            )
        });
        let origin = vb.origin;
        let mut nodes = Vec::with_capacity(order.len());
        let mut hits = Vec::with_capacity(order.len());
        let mut overlays = Vec::with_capacity(order.len());
        let mut lit_names = Vec::new();
        let mut bold_node = None;
        for n in order {
            let (Some(window_box), Some(m)) = (self.name_box(&n.id), self.names.get(&n.id)) else {
                continue;
            };
            let local = Bounds::new(window_box.origin - origin, window_box.size);
            hits.push((n.id.clone(), window_box));
            // What is out of a phone's sight is most of a large graph.
            if self.phone && !vb.intersects(&window_box) {
                continue;
            }
            // The card's entry stays un-dimmed with medium weight and accent;
            // hovering lights border and mark while keeping regular weight.
            let selected = peeked.as_deref() == Some(n.id.as_str());
            let hovered = hover.as_deref() == Some(n.id.as_str());
            let lit = selected || hovered;
            let dim = hover.is_some() && !near.contains(n.id.as_str()) && !selected;
            if lit {
                lit_names.push(n.id.clone());
            }
            if selected {
                bold_node = Some(n.id.clone());
            }
            let node_weight = if selected {
                weight::MEDIUM
            } else {
                weight::REGULAR
            };
            let glass_state = self.node_glass.entry(n.id.clone()).or_insert_with(|| {
                glass::GlassState::new(glass::Kind::Hidden, glass::Mode::default(), selected)
            });
            glass_state.set_reduce_motion(theme.reduce_motion);
            glass_state.set_hover(hovered);
            glass_state.set_selected(selected);
            nodes.push(PaintNode {
                bounds: local,
                text: m.shown.clone(),
                font_size,
                weight: node_weight,
                text_color: p.ink(1).alpha(if dim { 0.36 } else { 1.0 }),
                bg: p.paper.alpha(if dim { 0.45 } else { 0.94 }),
                border: if lit {
                    p.accent.alpha(0.55)
                } else {
                    p.hairline()
                },
                mark: n.mark,
                mark_color: if lit { p.accent } else { p.ink(3) },
                mark_level: if dim { 0.4 } else { 1.0 },
                glass: *glass_state,
            });
            let selector = format!("relations-graph-node-{}", n.id);
            overlays.push(
                div()
                    .id(ElementId::Name(selector.clone().into()))
                    .debug_selector(move || selector)
                    .absolute()
                    .left(local.origin.x)
                    .top(local.origin.y)
                    .w(local.size.width)
                    .h(local.size.height)
                    .role(gpui::Role::Button)
                    .aria_label(n.title.clone())
                    .into_any_element(),
            );
        }
        self.hits = hits;
        self.lit = lit_names;
        self.bold_node = bold_node;

        let dot = p.ink(4).alpha(0.18);
        let paper = p.paper;
        let palette = p;
        let viewport = self.viewport.clone();
        let me = cx.weak_entity();
        // A press follows the pointer wherever it goes, over the detail card
        // too: the card takes the pointer, and a frame drawn mid-drag loses
        // the hitbox the press had captured, so the viewport's own listener
        // stops hearing the moves. The canvas keeps a window listener up on
        // every frame (not only a pressed one: a whole drag can land inside
        // one frame — the debug bridge's, a quick hand's — and a listener
        // put up while a pressed frame draws would come too late). The
        // viewport still hears the moves over itself; one handled twice
        // lands in the same place, as the pan and the held name are worked
        // out from where the pointer is, not from a step.
        let held = cx.weak_entity();
        let painter = canvas(
            move |bounds, window, cx| {
                let old = viewport.get();
                viewport.set(bounds);
                if (old.size.width - bounds.size.width).abs() > px(0.5)
                    || (old.size.height - bounds.size.height).abs() > px(0.5)
                {
                    me.update(cx, |graph, cx| graph.viewport_changed(old, cx))
                        .ok();
                    let me = me.clone();
                    window.defer(cx, move |_, cx| {
                        me.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
            move |bounds, _, window, cx| {
                let me = held.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        me.update(cx, |graph, cx| {
                            if graph.press.is_some() {
                                graph.on_move(e, cx);
                            }
                        })
                        .ok();
                    }
                });
                let o = bounds.origin;
                let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                // The paper's sand dots.
                let step = (28.0 * zoom).clamp(16.0, 56.0);
                let (ox, oy) = (
                    (half_w + pan.0).rem_euclid(step),
                    (half_h + pan.1).rem_euclid(step),
                );
                let mut gx = ox;
                while gx < bw {
                    let mut gy = oy;
                    while gy < bh {
                        window.paint_quad(gpui::fill(
                            Bounds::new(o + point(px(gx), px(gy)), size(px(1.5), px(1.5))),
                            dot,
                        ));
                        gy += step;
                    }
                    gx += step;
                }
                for edge in &edges {
                    paint_edge(o, edge, window);
                }
                let label_size = (LABEL_SIZE * zoom * 2.0).round() / 2.0;
                let label_scale = label_size / LABEL_SIZE;
                for label in &labels {
                    let w = label.width * label_scale + 2.0 * LABEL_PAD_X * zoom;
                    let h = LABEL_LINE * zoom + 2.0 * zoom;
                    let b = Bounds::new(
                        o + point(px(label.at.0 - w * 0.5), px(label.at.1 - h * 0.5)),
                        size(px(w), px(h)),
                    );
                    window.paint_quad(gpui::quad(
                        b,
                        px(4.0 * zoom),
                        paper.alpha(0.88),
                        px(1.0),
                        label.color.alpha(0.28),
                        gpui::BorderStyle::Solid,
                    ));
                    paint_text(
                        &label.text,
                        Role::Index,
                        weight::REGULAR,
                        label_size,
                        LABEL_LINE * zoom,
                        label.color.alpha(0.95),
                        b.origin + point(px(LABEL_PAD_X * zoom), px(zoom)),
                        window,
                        cx,
                    );
                }
                let now = anim::now();
                let node_glass_spec = glass::Spec::new(glass::Tone::Clear, radius::MD);
                for n in &nodes {
                    let b = Bounds::new(o + n.bounds.origin, n.bounds.size);
                    window.paint_quad(gpui::quad(
                        b,
                        px(radius::MD),
                        n.bg,
                        px(1.0),
                        n.border,
                        gpui::BorderStyle::Solid,
                    ));
                    let look = node_glass_spec.look(&n.glass, now, palette);
                    glass::paint_rim(b, radius::MD, &look, glass::Ground::Uneven, window, cx);
                    glass::request_frames(&n.glass, now, window, cx);
                    let slot = MARK * zoom;
                    let mark_at = b.origin
                        + point(
                            px(NODE_PAD_X * zoom),
                            px((f32::from(b.size.height) - slot) * 0.5),
                        );
                    sand::paint_kind_mark(
                        Bounds::new(mark_at, size(px(slot), px(slot))),
                        slot / sand::MARK_SLOT,
                        MarkLook {
                            kind: n.mark,
                            color: Some(n.mark_color),
                            hollow: false,
                            level: n.mark_level,
                            stretch: (1.0, 1.0),
                        },
                        palette,
                        window,
                        cx,
                    );
                    let line = NAME_LINE * zoom;
                    paint_text(
                        &n.text,
                        Role::Ui,
                        n.weight,
                        n.font_size,
                        line,
                        n.text_color,
                        b.origin
                            + point(
                                px((NODE_PAD_X + MARK + MARK_GAP) * zoom),
                                px((f32::from(b.size.height) - line) * 0.5),
                            ),
                        window,
                        cx,
                    );
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        let pressing = self.press.is_some();
        let dragging = matches!(self.press, Some(Press::Node { moved: true, .. }))
            || matches!(self.press, Some(Press::Pan { .. }));
        let on_name = hover.is_some();
        let (empty, phone) = (self.input.nodes.is_empty(), self.phone);
        let viewport = div()
            .id("relations-graph-viewport")
            .debug_selector(|| "relations-graph-viewport".into())
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(p.page.alpha(0.35))
            .map(|d| {
                if dragging {
                    d.cursor_grabbing()
                } else if on_name && !pressing {
                    d.cursor_pointer()
                } else {
                    d.cursor_grab()
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|graph, e: &MouseDownEvent, _, cx| graph.on_down(e, cx)),
            )
            .on_mouse_move(cx.listener(|graph, e: &MouseMoveEvent, _, cx| graph.on_move(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|graph, e: &gpui::MouseUpEvent, window, cx| {
                    if let Some(id) = graph.finish(Some(e.position), cx) {
                        // A double click opens the entry in a tab; a click,
                        // the card (as on the board and the islands).
                        if e.click_count > 1 {
                            graph.open.clone()(&id, window, cx);
                            return;
                        }
                        graph.pick.clone()(&id, window, cx);
                        if graph.peek.is_some() && !graph.phone {
                            let open = graph.open.clone();
                            on_second_click(move |window, cx| open(&id, window, cx), cx);
                        }
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|graph, _, _, cx| {
                    graph.finish(None, cx);
                }),
            )
            .on_hover(cx.listener(|graph, over: &bool, _, cx| {
                if !*over && graph.press.is_none() && graph.hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|graph, e: &ScrollEvent, _, cx| {
                let (dx, dy) = match e.delta {
                    ScrollDelta::Pixels(d) => (f32::from(d.x), f32::from(d.y)),
                    ScrollDelta::Lines(l) | ScrollDelta::Pages(l) => (l.x * 24.0, l.y * 24.0),
                };
                if e.modifiers.platform || e.modifiers.control {
                    graph.zoom_at((1.0 - dy * 0.003).clamp(0.8, 1.25), e.position, cx);
                } else {
                    graph.let_go_of_view();
                    graph.pan = (graph.pan.0 + dx, graph.pan.1 + dy);
                    cx.notify();
                }
                graph.rehover(e.position);
                cx.stop_propagation();
            }))
            .when(!phone, |d| {
                d.on_pinch(cx.listener(|graph, e: &PinchEvent, _, cx| {
                    graph.zoom_at((1.0 + e.delta).clamp(0.7, 1.4), e.position, cx);
                    graph.rehover(e.position);
                    cx.stop_propagation();
                }))
            })
            .when(phone, |d| d.children(RelationGraph::under_fingers(cx)))
            .child(painter)
            .children(overlays)
            .when(phone && !empty, |d| d.child(self.over_paper(window, cx)))
            .when(empty, |d| {
                d.flex().items_center().justify_center().child(
                    div()
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(4).solid())
                        .child(SharedString::from(format!(
                            "{} · {}",
                            t(cx, keys::v5_relations::TAB),
                            t(cx, keys::v5_relations::NEW_RELATION)
                        ))),
                )
            });

        let body = dr_view_peek::with_sheet(viewport.into_any_element(), self.peek.clone(), cx);

        div()
            .id("relations-graph-fill")
            .debug_selector(|| "relations-graph-fill".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!phone, |el| el.child(self.toolbar(window, cx)))
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

/// Whether a link bent aside by `offset` lies wholly past one side of a
/// canvas of `room`.
fn out_of_sight(a: (f32, f32), b: (f32, f32), offset: f32, room: gpui::Size<Pixels>) -> bool {
    let bend = offset.abs() + LABEL_LINE;
    let past =
        |a: f32, b: f32, room: Pixels| a.max(b) + bend < 0.0 || a.min(b) - bend > f32::from(room);
    past(a.0, b.0, room.width) || past(a.1, b.1, room.height)
}

#[allow(clippy::too_many_arguments)]
fn paint_text(
    text: &SharedString,
    role: Role,
    weight: FontWeight,
    font_size: f32,
    line_height: f32,
    color: Hsla,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    if text.is_empty() || font_size < 1.0 {
        return;
    }
    let run = TextRun {
        len: text.len(),
        font: role.font(weight),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.clone(), px(font_size), &[run], None);
    let _ = line.paint(at, px(line_height), TextAlign::Left, None, window, cx);
}

fn paint_edge(o: Point<Pixels>, edge: &PaintEdge, window: &mut Window) {
    let PaintEdge {
        from: p0,
        to: p1,
        offset,
        directed,
        color,
        width,
    } = *edge;
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let len = dx.hypot(dy).max(1.0);
    let (nx, ny) = (-dy / len, dx / len);
    let ctrl = (
        (p0.0 + p1.0) * 0.5 + nx * offset,
        (p0.1 + p1.1) * 0.5 + ny * offset,
    );
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(o + point(px(p0.0), px(p0.1)));
    if offset.abs() > 0.5 {
        path.curve_to(
            o + point(px(p1.0), px(p1.1)),
            o + point(px(ctrl.0), px(ctrl.1)),
        );
    } else {
        path.line_to(o + point(px(p1.0), px(p1.1)));
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
    // The arrowhead 0.64 of the way along, clear of the names.
    if directed && len > 32.0 {
        let t = 0.64f32;
        let u = 1.0 - t;
        let tip = (
            u * u * p0.0 + 2.0 * u * t * ctrl.0 + t * t * p1.0,
            u * u * p0.1 + 2.0 * u * t * ctrl.1 + t * t * p1.1,
        );
        let tan = (
            2.0 * u * (ctrl.0 - p0.0) + 2.0 * t * (p1.0 - ctrl.0),
            2.0 * u * (ctrl.1 - p0.1) + 2.0 * t * (p1.1 - ctrl.1),
        );
        let tl = tan.0.hypot(tan.1).max(1e-3);
        let (ux, uy) = (tan.0 / tl, tan.1 / tl);
        let (alen, ahalf) = (7.5, 4.2);
        let base = (tip.0 - ux * alen, tip.1 - uy * alen);
        let mut arrow = PathBuilder::fill();
        arrow.move_to(o + point(px(tip.0), px(tip.1)));
        arrow.line_to(o + point(px(base.0 - uy * ahalf), px(base.1 + ux * ahalf)));
        arrow.line_to(o + point(px(base.0 + uy * ahalf), px(base.1 - ux * ahalf)));
        arrow.close();
        if let Ok(built) = arrow.build() {
            window.paint_path(built, color);
        }
    }
}

impl RelationsRail {
    /// The graph while the rail fills the workspace, beside the cards or, on
    /// a phone, alone.
    pub(crate) fn render_graph_fill(&self) -> AnyElement {
        self.graph.clone().into_any_element()
    }

    /// The cards shown, handed to the graph as names and links.
    pub(crate) fn hand_to_graph(
        &mut self,
        cards: &[Card],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let accent = Theme::of(window, cx).palette.accent;
        let input = GraphInput::of(cards, accent, |id| {
            self.entry_look(id).map(|look| (look.title, look.mark))
        });
        let open = self.entry_opener(cx);
        let pick = self.name_picker(cx);
        let peek = self.peek().cloned();
        self.graph.update(cx, |graph, cx| {
            graph.set_input(input, open, cx);
            graph.set_peek(peek, pick, cx);
        });
    }
}
