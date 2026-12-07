//! The physics under the right sidebar's relation graph when it fills the
//! workspace (2026-12-06 author: 「类似 obsidian 的 d3 force」): a running
//! simulation in the manner of d3-force, stepped once a frame while it
//! moves and not at all once it has cooled.
//!
//! - Every node pushes every other away (d3's many-body), each link is a
//!   spring pulling its two ends to a rest length (d3's link force, the
//!   weaker the more links a node has), everything is pulled gently towards
//!   the middle (d3's x/y forces), and two names' boxes never overlap (a
//!   box version of d3's collide).
//! - The heat (`alpha`) starts at 1 and cools towards its target; the
//!   forces are scaled by it, so the graph spreads out from the middle and
//!   comes slowly to rest. Below [`ALPHA_MIN`] it has stopped.
//! - A node held by the hand stays where the hand puts it while the
//!   simulation keeps warm ([`DRAG_ALPHA`]); let go, it is free again (not
//!   pinned, nothing stored) and the graph cools down.
//!
//! Coordinates are world pixels at zoom 1, the middle at (0, 0). Nothing
//! here reads the clock or a random source: the same graph, seed and number
//! of steps give the same positions, bit for bit.

use std::collections::{HashMap, HashSet};

/// The heat below which the simulation has stopped (d3's `alphaMin`).
pub const ALPHA_MIN: f32 = 0.001;
/// How much of the gap to its target the heat closes each step: 300 steps
/// from 1 to [`ALPHA_MIN`] (d3's `alphaDecay`).
pub const ALPHA_DECAY: f32 = 0.022_76;
/// The share of its speed a node keeps from one step to the next (d3's
/// `1 - velocityDecay`).
pub const VELOCITY_KEEP: f32 = 0.6;
/// The heat the simulation is held at while a node is dragged (d3's
/// `alphaTarget(0.3)` on drag).
pub const DRAG_ALPHA: f32 = 0.3;
/// The heat a change to the graph (a node or link more or fewer) reheats
/// it to.
pub const CHANGE_ALPHA: f32 = 0.3;
/// The least heat a node let go leaves behind, so its neighbours still
/// settle round it after a drag too quick for the heat to have risen.
pub const RELEASE_ALPHA: f32 = 0.05;

/// The push between two nodes: the speed one gives the other at a distance
/// `d` is `CHARGE * alpha / d`.
const CHARGE: f32 = -320.0;
/// Closer than this the push stops growing (d3's `distanceMin`).
const CHARGE_MIN: f32 = 24.0;
/// Farther than this two nodes stop pushing (d3's `distanceMax`).
const CHARGE_MAX: f32 = 900.0;
/// A spring's rest length between the edges of its two names.
const LINK_GAP: f32 = 46.0;
/// How strongly everything is pulled towards the middle.
const GRAVITY: f32 = 0.045;
/// The room kept between two names' boxes.
const COLLIDE_MARGIN: (f32, f32) = (10.0, 8.0);
/// How many times a step overlapping boxes are moved apart.
const COLLIDE_PASSES: usize = 3;
/// The most times the last step, the one that comes to rest, moves boxes
/// that still overlap (margin left out) apart: until none does. In a crowd
/// round a name everyone is related to, a few passes a step can leave a
/// pair overlapping once the forces have faded (2026-12-07: 39 of 60
/// seeds). Leaving the margin out keeps it to those few pairs: insisting
/// on the margin too would push the whole crowd outward at the last step.
const REST_PASSES: usize = 400;
/// The spacing of the starting spiral (d3's `initialRadius`, scaled to
/// names rather than dots).
const START_RADIUS: f32 = 14.0;

/// One node as the caller gives it: its id and the half size of its box.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeSpec {
    pub id: String,
    pub half: (f32, f32),
}

/// One node in the simulation.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    /// Half the width and height of its box.
    pub half: (f32, f32),
    /// Where the hand holds it, if it does.
    pub fixed: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Link {
    source: usize,
    target: usize,
    strength: f32,
    bias: f32,
    distance: f32,
}

/// A running force simulation.
#[derive(Clone, Debug)]
pub struct Simulation {
    nodes: Vec<Node>,
    index: HashMap<String, usize>,
    /// Links as given, unordered pairs once each, by id.
    pairs: Vec<(String, String)>,
    links: Vec<Link>,
    alpha: f32,
    alpha_target: f32,
    seed: u64,
    /// The state of the jiggle that separates two nodes on the same spot.
    jiggle: u64,
    steps: u64,
}

impl Default for Simulation {
    fn default() -> Self {
        Simulation::new(1)
    }
}

impl Simulation {
    pub fn new(seed: u64) -> Simulation {
        Simulation {
            nodes: Vec::new(),
            index: HashMap::new(),
            pairs: Vec::new(),
            links: Vec::new(),
            alpha: 0.0,
            alpha_target: 0.0,
            seed,
            jiggle: seed,
            steps: 0,
        }
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.index.get(id).map(|&i| &self.nodes[i])
    }

    pub fn position(&self, id: &str) -> Option<(f32, f32)> {
        self.node(id).map(|n| (n.x, n.y))
    }

    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// How many steps have been taken.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Whether it still moves: hot enough, or held warm by a hand.
    pub fn running(&self) -> bool {
        !self.nodes.is_empty() && (self.alpha >= ALPHA_MIN || self.alpha_target >= ALPHA_MIN)
    }

    /// Takes the graph as it is now: nodes already here keep where they
    /// are, new ones start beside the neighbours they already have (on the
    /// spiral round the middle without any), gone ones go. The first graph
    /// starts hot ([`Self::start`]); a later change reheats it to
    /// [`CHANGE_ALPHA`]. Returns whether anything changed.
    pub fn set_graph(&mut self, specs: &[NodeSpec], links: &[(String, String)]) -> bool {
        let wanted: HashSet<&str> = specs.iter().map(|s| s.id.as_str()).collect();
        let mut pairs: Vec<(String, String)> = links
            .iter()
            .filter(|(a, b)| a != b && wanted.contains(a.as_str()) && wanted.contains(b.as_str()))
            .map(|(a, b)| {
                if a <= b {
                    (a.clone(), b.clone())
                } else {
                    (b.clone(), a.clone())
                }
            })
            .collect();
        pairs.sort();
        pairs.dedup();
        let same_nodes = specs.len() == self.nodes.len()
            && specs
                .iter()
                .all(|s| self.node(&s.id).is_some_and(|n| n.half == s.half));
        if same_nodes && pairs == self.pairs {
            return false;
        }
        let first = self.nodes.is_empty();
        let old: HashMap<String, Node> = self.nodes.drain(..).map(|n| (n.id.clone(), n)).collect();
        let mut nodes: Vec<Node> = specs
            .iter()
            .map(|s| match old.get(&s.id) {
                Some(n) => Node {
                    half: s.half,
                    ..n.clone()
                },
                None => Node {
                    id: s.id.clone(),
                    x: f32::NAN,
                    y: f32::NAN,
                    vx: 0.0,
                    vy: 0.0,
                    half: s.half,
                    fixed: None,
                },
            })
            .collect();
        nodes.sort_by(|a, b| a.id.cmp(&b.id));
        nodes.dedup_by(|a, b| a.id == b.id);
        self.nodes = nodes;
        self.index = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), i))
            .collect();
        self.pairs = pairs;
        self.rebuild_links();
        if first {
            self.start();
        } else {
            self.place_new();
            self.alpha = self.alpha.max(CHANGE_ALPHA);
        }
        true
    }

    /// Lays every node out again on the starting spiral and starts hot.
    /// The best-linked nodes start in the middle; another seed starts them
    /// in another order (重排布).
    pub fn restart_with_seed(&mut self, seed: u64) {
        self.seed = seed;
        self.jiggle = seed;
        self.start();
    }

    fn start(&mut self) {
        let degree = self.degrees();
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        let seed = self.seed;
        if seed == 1 {
            order.sort_by(|&a, &b| {
                degree[b]
                    .cmp(&degree[a])
                    .then_with(|| self.nodes[a].id.cmp(&self.nodes[b].id))
            });
        } else {
            order.sort_by_key(|&i| (hash_str(&self.nodes[i].id, seed), i));
        }
        let turn = std::f32::consts::PI * (3.0 - 5f32.sqrt());
        let offset = (splitmix64(seed) % 6283) as f32 / 1000.0;
        for (k, &i) in order.iter().enumerate() {
            let r = START_RADIUS * (0.5 + k as f32).sqrt();
            let a = k as f32 * turn + offset;
            let n = &mut self.nodes[i];
            n.x = r * a.cos();
            n.y = r * a.sin();
            n.vx = 0.0;
            n.vy = 0.0;
        }
        self.alpha = 1.0;
        self.steps = 0;
    }

    /// New nodes (NaN positions) start beside their placed neighbours, or
    /// on the spiral's next turns.
    fn place_new(&mut self) {
        let mut sums: Vec<(f32, f32, u32)> = vec![(0.0, 0.0, 0); self.nodes.len()];
        for l in &self.links {
            let (s, t) = (&self.nodes[l.source], &self.nodes[l.target]);
            if s.x.is_finite() && !t.x.is_finite() {
                sums[l.target].0 += s.x;
                sums[l.target].1 += s.y;
                sums[l.target].2 += 1;
            }
            if t.x.is_finite() && !s.x.is_finite() {
                sums[l.source].0 += t.x;
                sums[l.source].1 += t.y;
                sums[l.source].2 += 1;
            }
        }
        let placed = self.nodes.iter().filter(|n| n.x.is_finite()).count();
        let turn = std::f32::consts::PI * (3.0 - 5f32.sqrt());
        let mut k = placed;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if n.x.is_finite() {
                continue;
            }
            let h = hash_str(&n.id, self.seed);
            let a = (h % 6283) as f32 / 1000.0;
            let (sx, sy, count) = sums[i];
            if count > 0 {
                let r = 24.0 + n.half.0;
                n.x = sx / count as f32 + r * a.cos();
                n.y = sy / count as f32 + r * a.sin();
            } else {
                let r = START_RADIUS * (0.5 + k as f32).sqrt();
                let a = k as f32 * turn;
                n.x = r * a.cos();
                n.y = r * a.sin();
                k += 1;
            }
            n.vx = 0.0;
            n.vy = 0.0;
        }
    }

    fn degrees(&self) -> Vec<u32> {
        let mut degree = vec![0u32; self.nodes.len()];
        for (a, b) in &self.pairs {
            if let (Some(&i), Some(&j)) = (self.index.get(a), self.index.get(b)) {
                degree[i] += 1;
                degree[j] += 1;
            }
        }
        degree
    }

    fn rebuild_links(&mut self) {
        let degree = self.degrees();
        self.links = self
            .pairs
            .iter()
            .filter_map(|(a, b)| {
                let (&s, &t) = (self.index.get(a)?, self.index.get(b)?);
                let (ds, dt) = (degree[s].max(1) as f32, degree[t].max(1) as f32);
                Some(Link {
                    source: s,
                    target: t,
                    strength: 1.0 / ds.min(dt),
                    bias: ds / (ds + dt),
                    distance: LINK_GAP + self.nodes[s].half.0 + self.nodes[t].half.0,
                })
            })
            .collect();
    }

    /// The hand holds `id` at (`x`, `y`), keeping the graph warm.
    pub fn hold(&mut self, id: &str, x: f32, y: f32) {
        let Some(&i) = self.index.get(id) else {
            return;
        };
        // At the hand at once, not only at the next step: a drag that
        // ends before a step is taken still puts the node where it is let
        // go.
        let n = &mut self.nodes[i];
        n.fixed = Some((x, y));
        (n.x, n.y, n.vx, n.vy) = (x, y, 0.0, 0.0);
        self.alpha_target = DRAG_ALPHA;
    }

    /// The hand lets every node go: free again, the graph cools down
    /// (from at least [`RELEASE_ALPHA`] once a node has been held).
    pub fn release(&mut self) {
        let mut held = false;
        for n in &mut self.nodes {
            held |= n.fixed.take().is_some();
        }
        if held {
            self.alpha = self.alpha.max(RELEASE_ALPHA);
        }
        self.alpha_target = 0.0;
    }

    /// Whether a hand holds a node.
    pub fn held(&self) -> Option<&str> {
        self.nodes
            .iter()
            .find(|n| n.fixed.is_some())
            .map(|n| n.id.as_str())
    }

    /// One step, if it still moves.
    pub fn tick(&mut self) {
        if !self.running() {
            return;
        }
        self.alpha += (self.alpha_target - self.alpha) * ALPHA_DECAY;
        let alpha = self.alpha;
        self.link_force(alpha);
        self.charge_force(alpha);
        self.gravity(alpha);
        for n in &mut self.nodes {
            match n.fixed {
                Some((x, y)) => {
                    n.x = x;
                    n.y = y;
                    n.vx = 0.0;
                    n.vy = 0.0;
                }
                None => {
                    n.vx *= VELOCITY_KEEP;
                    n.vy *= VELOCITY_KEEP;
                    n.x += n.vx;
                    n.y += n.vy;
                }
            }
        }
        self.separate(COLLIDE_MARGIN, COLLIDE_PASSES);
        // The step that comes to rest moves boxes that still overlap apart
        // until none does; a hand still holding a node keeps it running.
        if self.alpha < ALPHA_MIN && self.alpha_target < ALPHA_MIN {
            self.separate((0.0, 0.0), REST_PASSES);
        }
        self.steps += 1;
    }

    /// `n` steps (or fewer, once it has stopped).
    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            if !self.running() {
                break;
            }
            self.tick();
        }
    }

    fn jiggle(&mut self) -> f32 {
        // A tiny deterministic nudge (d3's `jiggle`), never zero.
        self.jiggle = self
            .jiggle
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let unit = (self.jiggle >> 40) as f32 / (1u64 << 24) as f32;
        let v = (unit - 0.5) * 1e-3;
        if v >= 0.0 { v + 1e-6 } else { v - 1e-6 }
    }

    fn link_force(&mut self, alpha: f32) {
        for k in 0..self.links.len() {
            let l = self.links[k];
            let (s, t) = (&self.nodes[l.source], &self.nodes[l.target]);
            let mut x = t.x + t.vx - s.x - s.vx;
            let mut y = t.y + t.vy - s.y - s.vy;
            if x == 0.0 {
                x = self.jiggle();
            }
            if y == 0.0 {
                y = self.jiggle();
            }
            let len = (x * x + y * y).sqrt();
            let f = (len - l.distance) / len * alpha * l.strength;
            x *= f;
            y *= f;
            let t = &mut self.nodes[l.target];
            t.vx -= x * l.bias;
            t.vy -= y * l.bias;
            let s = &mut self.nodes[l.source];
            s.vx += x * (1.0 - l.bias);
            s.vy += y * (1.0 - l.bias);
        }
    }

    fn charge_force(&mut self, alpha: f32) {
        let n = self.nodes.len();
        let (min2, max2) = (CHARGE_MIN * CHARGE_MIN, CHARGE_MAX * CHARGE_MAX);
        for i in 0..n {
            for j in (i + 1)..n {
                let mut dx = self.nodes[j].x - self.nodes[i].x;
                let mut dy = self.nodes[j].y - self.nodes[i].y;
                let mut d2 = dx * dx + dy * dy;
                if d2 >= max2 {
                    continue;
                }
                if dx == 0.0 {
                    dx = self.jiggle();
                    d2 += dx * dx;
                }
                if dy == 0.0 {
                    dy = self.jiggle();
                    d2 += dy * dy;
                }
                if d2 < min2 {
                    d2 = (min2 * d2).sqrt();
                }
                let w = CHARGE * alpha / d2;
                self.nodes[i].vx += dx * w;
                self.nodes[i].vy += dy * w;
                self.nodes[j].vx -= dx * w;
                self.nodes[j].vy -= dy * w;
            }
        }
    }

    fn gravity(&mut self, alpha: f32) {
        for n in &mut self.nodes {
            n.vx -= n.x * GRAVITY * alpha;
            n.vy -= n.y * GRAVITY * alpha;
        }
    }

    /// Boxes (with `margin`) that overlap after the step are moved apart
    /// along the axis they overlap least on, up to `passes` times (a box
    /// version of d3's collide, acting on positions so that a crowd cannot
    /// squeeze names together); a held node does not give way, the other
    /// takes all of it. The forces fade with the heat and this does not,
    /// and the step that comes to rest goes on until no boxes overlap
    /// ([`REST_PASSES`]), so at rest no two names overlap.
    fn separate(&mut self, margin: (f32, f32), passes: usize) {
        let n = self.nodes.len();
        let mut order: Vec<usize> = (0..n).collect();
        for _ in 0..passes {
            // Sweep along x: only boxes whose spans meet are compared.
            let left = |n: &Node| n.x - n.half.0;
            order.sort_by(|&a, &b| left(&self.nodes[a]).total_cmp(&left(&self.nodes[b])));
            let mut moved = false;
            for (k, &i) in order.iter().enumerate() {
                for &j in &order[k + 1..] {
                    let (a, b) = (&self.nodes[i], &self.nodes[j]);
                    if left(b) >= a.x + a.half.0 + margin.0 {
                        break;
                    }
                    let (dx, dy) = (b.x - a.x, b.y - a.y);
                    let ox = a.half.0 + b.half.0 + margin.0 - dx.abs();
                    let oy = a.half.1 + b.half.1 + margin.1 - dy.abs();
                    if ox <= 0.0 || oy <= 0.0 {
                        continue;
                    }
                    let (share_a, share_b) = match (a.fixed.is_some(), b.fixed.is_some()) {
                        (true, true) => continue,
                        (true, false) => (0.0, 1.0),
                        (false, true) => (1.0, 0.0),
                        (false, false) => (0.5, 0.5),
                    };
                    moved = true;
                    // Names are wide: moving one up or down is the shorter
                    // way out unless they barely overlap sideways.
                    if ox < oy {
                        let push = if dx >= 0.0 { ox } else { -ox };
                        self.nodes[i].x -= push * share_a;
                        self.nodes[j].x += push * share_b;
                    } else {
                        let push = if dy >= 0.0 { oy } else { -oy };
                        self.nodes[i].y -= push * share_a;
                        self.nodes[j].y += push * share_b;
                    }
                }
            }
            if !moved {
                break;
            }
        }
    }

    /// The topmost node whose box holds (`x`, `y`): the one drawn last.
    pub fn node_at(&self, x: f32, y: f32) -> Option<&Node> {
        self.nodes
            .iter()
            .rev()
            .find(|n| (x - n.x).abs() <= n.half.0 && (y - n.y).abs() <= n.half.1)
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn hash_str(s: &str, seed: u64) -> u64 {
    let mut h = seed ^ 0xCBF2_9CE4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01B3);
    }
    splitmix64(h)
}

#[cfg(test)]
mod tests;
