//! The relation graph's physics with fixed graphs, seeds and numbers of
//! steps: no clock, no randomness.

use super::*;

fn spec(id: &str, width: f32) -> NodeSpec {
    NodeSpec {
        id: id.to_owned(),
        half: (width / 2.0, 13.0),
    }
}

fn link(a: &str, b: &str) -> (String, String) {
    (a.to_owned(), b.to_owned())
}

/// A book-like graph of `n` names: five leading names many are related
/// to, everyone else related to someone met earlier, and loose pairs on
/// their own.
fn book(n: usize) -> (Vec<NodeSpec>, Vec<(String, String)>) {
    let id = |i: usize| format!("n{i:03}");
    let nodes: Vec<NodeSpec> = (0..n)
        .map(|i| spec(&id(i), 48.0 + ((i * 37) % 110) as f32))
        .collect();
    let mut links = Vec::new();
    for i in 1..n {
        if i % 9 == 0 {
            // A loose pair with the next one.
            continue;
        }
        if i % 9 == 1 && i > 1 {
            links.push(link(&id(i), &id(i - 1)));
            continue;
        }
        let mut earlier = (splitmix64(i as u64) % i as u64) as usize;
        while earlier > 1 && earlier % 9 <= 1 {
            earlier -= 1;
        }
        links.push(link(&id(i), &id(earlier)));
        if i >= 5 && i % 3 == 0 {
            links.push(link(&id(i), &id(i % 5)));
        }
    }
    (nodes, links)
}

fn settle(sim: &mut Simulation) -> usize {
    let mut steps = 0;
    while sim.running() {
        sim.tick();
        steps += 1;
        assert!(steps < 2000, "the graph never came to rest");
    }
    steps
}

fn overlaps(sim: &Simulation, slack: f32) -> Vec<(String, String)> {
    let nodes = sim.nodes();
    let mut out = Vec::new();
    for i in 0..nodes.len() {
        for j in (i + 1)..nodes.len() {
            let (a, b) = (&nodes[i], &nodes[j]);
            let ox = a.half.0 + b.half.0 - (a.x - b.x).abs();
            let oy = a.half.1 + b.half.1 - (a.y - b.y).abs();
            if ox > slack && oy > slack {
                out.push((a.id.clone(), b.id.clone()));
            }
        }
    }
    out
}

#[test]
fn the_same_graph_seed_and_steps_give_the_same_positions() {
    let (nodes, links) = book(60);
    let run = || {
        let mut sim = Simulation::new(1);
        sim.set_graph(&nodes, &links);
        sim.run(120);
        sim.nodes()
            .iter()
            .map(|n| (n.id.clone(), n.x.to_bits(), n.y.to_bits()))
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
    // Another seed (重排布) starts from another order and ends elsewhere.
    let mut other = Simulation::new(1);
    other.set_graph(&nodes, &links);
    other.restart_with_seed(2);
    other.run(120);
    let mut same = Simulation::new(1);
    same.set_graph(&nodes, &links);
    same.run(120);
    assert_ne!(other.position("n010"), same.position("n010"));
}

#[test]
fn it_starts_in_the_middle_spreads_out_and_comes_to_rest() {
    let (nodes, links) = book(40);
    let mut sim = Simulation::new(1);
    sim.set_graph(&nodes, &links);
    let spread = |sim: &Simulation| {
        sim.nodes()
            .iter()
            .map(|n| n.x.hypot(n.y))
            .fold(0.0f32, f32::max)
    };
    let start = spread(&sim);
    assert!(start < 100.0, "it starts close round the middle: {start}");
    assert!(sim.running());
    sim.run(30);
    assert!(spread(&sim) > start * 2.0, "it spreads out from the middle");
    let steps = settle(&mut sim) + 30;
    assert!(
        (250..=330).contains(&steps),
        "it cools to a stop over about 300 steps, not at once or never: {steps}"
    );
    assert!(sim.alpha() < ALPHA_MIN);
    // Stopped, a step moves nothing.
    let before = sim.nodes().to_vec();
    sim.tick();
    assert_eq!(sim.nodes(), &before[..]);
    assert_eq!(sim.steps(), steps as u64);
}

#[test]
fn two_hundred_names_spread_out_without_overlapping() {
    let (nodes, links) = book(200);
    let mut sim = Simulation::new(1);
    sim.set_graph(&nodes, &links);
    settle(&mut sim);
    let bad = overlaps(&sim, 1.0);
    assert!(bad.is_empty(), "boxes overlap at rest: {bad:?}");
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for n in sim.nodes() {
        lo = (lo.0.min(n.x - n.half.0), lo.1.min(n.y - n.half.1));
        hi = (hi.0.max(n.x + n.half.0), hi.1.max(n.y + n.half.1));
    }
    let (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
    assert!(w > 900.0 && h > 600.0, "spread out: {w} × {h}");
    assert!(w < 4000.0 && h < 4000.0, "still one picture: {w} × {h}");
    // Gathered round the middle, not drifted off.
    let (cx, cy) = (
        sim.nodes().iter().map(|n| n.x).sum::<f32>() / 200.0,
        sim.nodes().iter().map(|n| n.y).sum::<f32>() / 200.0,
    );
    assert!(cx.abs() < 120.0 && cy.abs() < 120.0, "centre ({cx}, {cy})");
}

/// A name 150 others are related to.
fn hub() -> (Vec<NodeSpec>, Vec<(String, String)>) {
    let mut nodes = vec![spec("hub", 90.0)];
    let mut links = Vec::new();
    for i in 0..150 {
        let id = format!("m{i:03}");
        nodes.push(spec(&id, 48.0 + ((i * 53) % 120) as f32));
        links.push(link("hub", &id));
    }
    (nodes, links)
}

#[test]
fn a_name_everyone_is_related_to_does_not_bury_them() {
    // Several seeds: the crowd round the hub is where a few passes a step
    // used to leave a pair overlapping at rest, on one platform's floating
    // point and not another's (2026-12-07, Windows arm64 only at seed 1;
    // 39 of 60 seeds everywhere).
    let (nodes, links) = hub();
    for seed in 1..=8 {
        let mut sim = Simulation::new(seed);
        sim.set_graph(&nodes, &links);
        settle(&mut sim);
        let bad = overlaps(&sim, 1.0);
        assert!(
            bad.is_empty(),
            "seed {seed}: boxes overlap at rest: {bad:?}"
        );
        // The hub stays in the middle of its names: near where they are
        // gathered, not near the world's (0, 0), which the whole crowd,
        // some 600 across, settles a little off from by up to about 150
        // depending on the seed and the platform's floating point
        // (2026-12-08, Windows arm64 at seed 1). Over 60 seeds the hub
        // ends at most 28 from the middle of its names.
        let (x, y) = sim.position("hub").unwrap();
        let names: Vec<&Node> = sim.nodes().iter().filter(|n| n.id != "hub").collect();
        let (cx, cy) = (
            names.iter().map(|n| n.x).sum::<f32>() / names.len() as f32,
            names.iter().map(|n| n.y).sum::<f32>() / names.len() as f32,
        );
        let off = (x - cx).hypot(y - cy);
        assert!(
            off < 60.0,
            "seed {seed}: hub at ({x}, {y}), its names gathered round ({cx}, {cy})"
        );
    }
}

#[test]
fn coming_to_rest_does_not_make_the_names_jump() {
    // The last step moves only the boxes that still overlap, and only
    // apart: the crowd is not pushed outward to make room for the margin.
    let (nodes, links) = hub();
    for seed in 1..=8 {
        let mut sim = Simulation::new(seed);
        sim.set_graph(&nodes, &links);
        let mut before = sim.clone();
        while sim.running() {
            before = sim.clone();
            sim.tick();
        }
        let jump = sim
            .nodes()
            .iter()
            .zip(before.nodes())
            .map(|(a, b)| (a.x - b.x).hypot(a.y - b.y))
            .fold(0.0f32, f32::max);
        assert!(
            jump < 8.0,
            "seed {seed}: the last step moved a name {jump}px"
        );
    }
}

#[test]
fn linked_names_end_closer_than_unlinked_ones() {
    let (nodes, links) = book(80);
    let mut sim = Simulation::new(1);
    sim.set_graph(&nodes, &links);
    settle(&mut sim);
    let dist = |a: &str, b: &str| {
        let (p, q) = (sim.position(a).unwrap(), sim.position(b).unwrap());
        (p.0 - q.0).hypot(p.1 - q.1)
    };
    let linked: HashSet<(String, String)> = links
        .iter()
        .map(|(a, b)| {
            if a <= b {
                (a.clone(), b.clone())
            } else {
                (b.clone(), a.clone())
            }
        })
        .collect();
    let mut on = Vec::new();
    let mut off = Vec::new();
    for a in &nodes {
        for b in &nodes {
            if a.id < b.id {
                let d = dist(&a.id, &b.id);
                if linked.contains(&(a.id.clone(), b.id.clone())) {
                    on.push(d);
                } else {
                    off.push(d);
                }
            }
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    assert!(
        mean(&on) * 2.5 < mean(&off),
        "springs hold linked names together: {} vs {}",
        mean(&on),
        mean(&off)
    );
}

#[test]
fn a_held_name_follows_the_hand_pulls_its_neighbours_and_goes_free_on_release() {
    let nodes = vec![
        spec("a", 80.0),
        spec("b", 80.0),
        spec("c", 80.0),
        spec("d", 80.0),
    ];
    let links = vec![link("a", "b"), link("b", "c")];
    let mut sim = Simulation::new(1);
    sim.set_graph(&nodes, &links);
    settle(&mut sim);
    assert!(!sim.running());
    let b0 = sim.position("b").unwrap();
    let d0 = sim.position("d").unwrap();
    // The hand takes a and carries it far to the right, a little a step.
    let a0 = sim.position("a").unwrap();
    for k in 1..=60 {
        sim.hold("a", a0.0 + 10.0 * k as f32, a0.1);
        sim.tick();
        assert_eq!(sim.position("a").unwrap(), (a0.0 + 10.0 * k as f32, a0.1));
    }
    assert!(sim.running(), "held warm while held");
    assert_eq!(sim.held(), Some("a"));
    let b1 = sim.position("b").unwrap();
    assert!(
        b1.0 > b0.0 + 150.0,
        "its neighbour came along: {b0:?} → {b1:?}"
    );
    let d1 = sim.position("d").unwrap();
    assert!(
        (d1.0 - d0.0).abs() < (b1.0 - b0.0).abs(),
        "an unlinked name moves less than a linked one"
    );
    // Let go: free (not pinned), it cools down and stops.
    sim.release();
    assert_eq!(sim.held(), None);
    let a1 = sim.position("a").unwrap();
    let steps = settle(&mut sim);
    assert!(steps < 400, "it settles after the hand lets go: {steps}");
    assert_ne!(sim.position("a").unwrap(), a1, "a let-go name moves again");
    assert!(sim.node("a").unwrap().fixed.is_none());
}

/// A drag quicker than a step (pressed, moved and let go between two
/// frames): the name still lands where it was let go, and its neighbour
/// still settles round it.
#[test]
fn a_name_dropped_before_a_step_lands_where_it_was_let_go() {
    let nodes = vec![spec("a", 80.0), spec("b", 80.0)];
    let mut sim = Simulation::new(1);
    sim.set_graph(&nodes, &[link("a", "b")]);
    settle(&mut sim);
    let (a0, b0) = (sim.position("a").unwrap(), sim.position("b").unwrap());
    let to = (a0.0 + 300.0, a0.1 + 120.0);
    sim.hold("a", to.0, to.1);
    sim.release();
    assert_eq!(sim.position("a").unwrap(), to, "it lands where let go");
    assert!(sim.running(), "and the graph settles round it");
    settle(&mut sim);
    let b1 = sim.position("b").unwrap();
    let far = |p: (f32, f32)| (p.0 - to.0).hypot(p.1 - to.1);
    assert!(
        far(b1) < far(b0) - 50.0,
        "its neighbour came after it: {b0:?} → {b1:?}"
    );
}

#[test]
fn a_new_name_starts_beside_its_neighbour_and_the_rest_keep_their_places() {
    let nodes = vec![spec("a", 80.0), spec("b", 80.0), spec("c", 80.0)];
    let links = vec![link("a", "b")];
    let mut sim = Simulation::new(1);
    sim.set_graph(&nodes, &links);
    settle(&mut sim);
    let before: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|id| sim.position(id).unwrap())
        .collect();
    // The same graph again changes nothing and stays still.
    assert!(!sim.set_graph(&nodes, &links));
    assert!(!sim.running());
    let mut more = nodes.clone();
    more.push(spec("e", 80.0));
    let mut more_links = links.clone();
    more_links.push(link("e", "c"));
    assert!(sim.set_graph(&more, &more_links));
    let after: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|id| sim.position(id).unwrap())
        .collect();
    assert_eq!(before, after, "the others keep their places");
    let (c, e) = (sim.position("c").unwrap(), sim.position("e").unwrap());
    assert!((c.0 - e.0).hypot(c.1 - e.1) < 120.0, "e starts beside c");
    assert!(sim.running(), "a change reheats it");
    assert!((sim.alpha() - CHANGE_ALPHA).abs() < 1e-6);
    // A name gone goes.
    sim.set_graph(&more[1..], &more_links);
    assert!(sim.node("a").is_none());
}

#[test]
fn the_name_drawn_last_is_the_one_under_the_pointer() {
    let mut sim = Simulation::new(1);
    sim.set_graph(&[spec("a", 80.0)], &[]);
    let (x, y) = sim.position("a").unwrap();
    assert_eq!(sim.node_at(x + 39.0, y).map(|n| n.id.as_str()), Some("a"));
    assert!(sim.node_at(x + 41.0, y).is_none());
    assert!(sim.node_at(x, y + 14.0).is_none());
}
