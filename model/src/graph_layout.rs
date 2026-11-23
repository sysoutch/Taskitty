//! Deterministic force-directed layout for the Connections graph. Pure, so
//! it runs (and is tested) on the host; the view calls it once per load.
//! It lives in the model crate so the wasm build can optimise this crate for
//! speed (`[profile.wasm.package.taskitty-model]`) while the UI stays
//! size-optimised.
//!
//! Nodes start clustered by board around a circle, then a bounded number of
//! Fruchterman–Reingold steps pull linked nodes together and push the rest
//! apart, and a final pass removes any remaining chip overlaps.

use std::collections::HashMap;

use crate::ConnectionGraph;

/// Footprint of a node chip plus breathing room (world px): no two chip
/// centres end closer than this on both axes.
pub const NODE_W: f64 = 200.0;
pub const NODE_H: f64 = 54.0;
/// Preferred length of an edge.
const IDEAL_EDGE: f64 = 130.0;
/// Force iterations for small graphs; large graphs get proportionally fewer
/// (never below [`MIN_ITERATIONS`]) so a 400-task graph stays well under a second.
const LAYOUT_ITERATIONS: usize = 300;
const MIN_ITERATIONS: usize = 80;
const FULL_ITERATION_NODES: usize = 120;
/// Pull towards the node's board cluster centre, per step.
const GRAVITY: f64 = 0.07;
/// Largest step a node may take early on; cools linearly to [`FINAL_TEMPERATURE`].
const START_TEMPERATURE: f64 = 220.0;
const FINAL_TEMPERATURE: f64 = 2.0;
/// Repulsion is ignored beyond this distance (far nodes barely interact).
/// It is also the grid cell size, so each node only meets its neighbours.
const REPULSION_CUTOFF: f64 = IDEAL_EDGE * 3.0;
/// Overlap-removal passes; each pass fixes every overlap it finds.
const MAX_OVERLAP_PASSES: usize = 400;
/// Distance between board clusters on the starting ring (per board, with a floor).
const CLUSTER_SPACING: f64 = 170.0;
const MIN_CLUSTER_RING: f64 = 300.0;
/// Golden angle (radians): spreads initial positions evenly around a centre.
const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653;
/// Radius growth of the initial spiral per node.
const SPIRAL_STEP: f64 = 55.0;

/// Euclidean length. `f64::hypot` guards against overflow we never hit here and
/// compiles to a slow software routine in wasm, inside the layout's hottest loop.
#[inline]
fn dist_of(dx: f64, dy: f64) -> f64 {
    (dx * dx + dy * dy).sqrt()
}

/// Tiny deterministic generator (LCG) for the initial jitter.
struct Seeded(u64);

impl Seeded {
    fn next_unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
}

/// World position (chip centre) of every node, keyed by node key.
pub fn layout(graph: &ConnectionGraph, seed: u64) -> HashMap<String, (f64, f64)> {
    let n = graph.nodes.len();
    if n == 0 {
        return HashMap::new();
    }
    let index: HashMap<&str, usize> = graph.nodes.iter().enumerate().map(|(i, node)| (node.key.as_str(), i)).collect();

    // Clusters: one per board (first-seen order); hubs without a board share the centre.
    let mut groups: Vec<Option<i64>> = Vec::new();
    let group_of: Vec<usize> = graph
        .nodes
        .iter()
        .map(|node| {
            groups.iter().position(|g| *g == node.board_id).unwrap_or_else(|| {
                groups.push(node.board_id);
                groups.len() - 1
            })
        })
        .collect();
    let ring = if groups.len() <= 1 { 0.0 } else { (groups.len() as f64 * CLUSTER_SPACING).max(MIN_CLUSTER_RING) };
    let centers: Vec<(f64, f64)> = groups
        .iter()
        .enumerate()
        .map(|(g, board)| {
            if board.is_none() || ring == 0.0 {
                (0.0, 0.0)
            } else {
                let angle = g as f64 / groups.len() as f64 * std::f64::consts::TAU;
                (ring * angle.cos(), ring * angle.sin())
            }
        })
        .collect();

    let mut rng = Seeded(seed ^ 0x9E37_79B9_7F4A_7C15);
    let mut seen_in_group = vec![0usize; groups.len()];
    let mut pos: Vec<(f64, f64)> = group_of
        .iter()
        .map(|&g| {
            let j = seen_in_group[g];
            seen_in_group[g] += 1;
            let radius = SPIRAL_STEP * ((j + 1) as f64).sqrt();
            let angle = j as f64 * GOLDEN_ANGLE + rng.next_unit() * 0.5;
            (centers[g].0 + radius * angle.cos(), centers[g].1 + radius * angle.sin())
        })
        .collect();

    // Edges as index pairs; self-loops and dangling ends are ignored.
    let edges: Vec<(usize, usize)> = graph
        .edges
        .iter()
        .filter_map(|e| Some((*index.get(e.from.as_str())?, *index.get(e.to.as_str())?)))
        .filter(|(a, b)| a != b)
        .collect();

    let iterations = if n <= FULL_ITERATION_NODES {
        LAYOUT_ITERATIONS
    } else {
        (LAYOUT_ITERATIONS * FULL_ITERATION_NODES / n).max(MIN_ITERATIONS)
    };
    let k = IDEAL_EDGE;
    let mut disp = vec![(0.0f64, 0.0f64); n];
    for step in 0..iterations {
        let temperature = START_TEMPERATURE + (FINAL_TEMPERATURE - START_TEMPERATURE) * step as f64 / iterations as f64;
        disp.iter_mut().for_each(|d| *d = (0.0, 0.0));
        for (a, b) in close_pairs(&pos, REPULSION_CUTOFF) {
            let (dx, dy) = (pos[a].0 - pos[b].0, pos[a].1 - pos[b].1);
            let dist = dist_of(dx, dy).max(1.0);
            if dist > REPULSION_CUTOFF {
                continue;
            }
            let force = k * k / dist;
            let (fx, fy) = (dx / dist * force, dy / dist * force);
            disp[a].0 += fx;
            disp[a].1 += fy;
            disp[b].0 -= fx;
            disp[b].1 -= fy;
        }
        for &(a, b) in &edges {
            let (dx, dy) = (pos[a].0 - pos[b].0, pos[a].1 - pos[b].1);
            let dist = dist_of(dx, dy).max(1.0);
            let force = dist * dist / k;
            let (fx, fy) = (dx / dist * force, dy / dist * force);
            disp[a].0 -= fx;
            disp[a].1 -= fy;
            disp[b].0 += fx;
            disp[b].1 += fy;
        }
        for i in 0..n {
            let c = centers[group_of[i]];
            disp[i].0 -= (pos[i].0 - c.0) * GRAVITY * k / 10.0;
            disp[i].1 -= (pos[i].1 - c.1) * GRAVITY * k / 10.0;
            let len = dist_of(disp[i].0, disp[i].1);
            if len > 0.0 && len.is_finite() {
                let stepped = len.min(temperature);
                pos[i].0 += disp[i].0 / len * stepped;
                pos[i].1 += disp[i].1 / len * stepped;
            }
        }
    }

    remove_overlaps(&mut pos);
    graph.nodes.iter().zip(pos).map(|(node, p)| (node.key.clone(), p)).collect()
}

/// Pushes overlapping chips apart along the axis that needs the smaller move.
fn remove_overlaps(pos: &mut [(f64, f64)]) {
    for _ in 0..MAX_OVERLAP_PASSES {
        let mut moved = false;
        // Overlapping chips are closer than NODE_W on both axes, so NODE_W cells find them all.
        for (a, b) in close_pairs(pos, NODE_W) {
            let (dx, dy) = (pos[b].0 - pos[a].0, pos[b].1 - pos[a].1);
            let (over_x, over_y) = (NODE_W - dx.abs(), NODE_H - dy.abs());
            if over_x <= 0.0 || over_y <= 0.0 {
                continue;
            }
            moved = true;
            // Identical positions: separate by index so the result stays deterministic.
            if over_x / NODE_W < over_y / NODE_H {
                let sign = if dx == 0.0 { 1.0 } else { dx.signum() };
                pos[a].0 -= sign * (over_x / 2.0 + 0.5);
                pos[b].0 += sign * (over_x / 2.0 + 0.5);
            } else {
                let sign = if dy == 0.0 { 1.0 } else { dy.signum() };
                pos[a].1 -= sign * (over_y / 2.0 + 0.5);
                pos[b].1 += sign * (over_y / 2.0 + 0.5);
            }
        }
        if !moved {
            break;
        }
    }
}

/// Index pairs `(a, b)`, `a < b`, of points whose grid cells (size `cell`)
/// touch: a superset of every pair closer than `cell` on both axes, found
/// without comparing all pairs. Deterministic (cells visited in order).
fn close_pairs(pos: &[(f64, f64)], cell: f64) -> Vec<(usize, usize)> {
    let cell_of = |p: (f64, f64)| ((p.0 / cell).floor() as i64, (p.1 / cell).floor() as i64);
    let mut grid: std::collections::BTreeMap<(i64, i64), Vec<usize>> = std::collections::BTreeMap::new();
    for (i, p) in pos.iter().enumerate() {
        if p.0.is_finite() && p.1.is_finite() {
            grid.entry(cell_of(*p)).or_default().push(i);
        }
    }
    let mut pairs = Vec::new();
    // Half of the 3x3 neighbourhood, so each pair of cells is visited once.
    const FORWARD: [(i64, i64); 4] = [(1, 0), (-1, 1), (0, 1), (1, 1)];
    for (&(cx, cy), members) in &grid {
        for (i, &a) in members.iter().enumerate() {
            for &b in &members[i + 1..] {
                pairs.push((a.min(b), a.max(b)));
            }
        }
        for (dx, dy) in FORWARD {
            if let Some(others) = grid.get(&(cx + dx, cy + dy)) {
                for &a in members {
                    for &b in others {
                        pairs.push((a.min(b), a.max(b)));
                    }
                }
            }
        }
    }
    pairs
}

/// Where a line from `from` to the centre `to` meets the border of the box
/// (half sizes `half_w` × `half_h`) around `to`, so arrowheads touch the chip.
pub fn clip_to_box(from: (f64, f64), to: (f64, f64), half_w: f64, half_h: f64) -> (f64, f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if dx == 0.0 && dy == 0.0 {
        return to;
    }
    let tx = if dx == 0.0 { f64::INFINITY } else { half_w / dx.abs() };
    let ty = if dy == 0.0 { f64::INFINITY } else { half_h / dy.abs() };
    let t = tx.min(ty).min(1.0);
    (to.0 - dx * t, to.1 - dy * t)
}

/// Control-point distance per unit of parallel offset; a quadratic curve
/// bulges half as far, so neighbouring parallel edges sit ~28px apart.
pub const BEND_SPACING: f64 = 56.0;

/// For edges given as `(from, to)`: how far each one bends, in units of
/// [`BEND_SPACING`], so several edges between the same two nodes fan out
/// instead of overlapping. A lone edge gets 0 (straight). The value is
/// relative to the edge's own direction, so `a→b` and `b→a` with the same
/// sign still land on opposite sides.
pub fn parallel_offsets<S: AsRef<str>>(edges: &[(S, S)]) -> Vec<f64> {
    let canonical = |a: &str, b: &str| if a <= b { (a.to_string(), b.to_string()) } else { (b.to_string(), a.to_string()) };
    let mut totals: HashMap<(String, String), usize> = HashMap::new();
    for (a, b) in edges {
        *totals.entry(canonical(a.as_ref(), b.as_ref())).or_default() += 1;
    }
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    edges
        .iter()
        .map(|(a, b)| {
            let pair = canonical(a.as_ref(), b.as_ref());
            let total = totals[&pair];
            let index = seen.entry(pair).or_default();
            let base = *index as f64 - (total as f64 - 1.0) / 2.0;
            *index += 1;
            if a.as_ref() <= b.as_ref() { base } else { -base }
        })
        .collect()
}

/// Quadratic-curve control point for an edge from `a` to `b` bent by `offset`.
pub fn control_point(a: (f64, f64), b: (f64, f64), offset: f64) -> (f64, f64) {
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dist_of(dx, dy);
    if len == 0.0 || offset == 0.0 {
        return mid;
    }
    (mid.0 - dy / len * offset * BEND_SPACING, mid.1 + dx / len * offset * BEND_SPACING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConnectionGraph, EdgeKind, GraphEdge, GraphNode, NodeKind};

    fn task(id: i64, board: i64) -> GraphNode {
        GraphNode {
            key: format!("task:{id}"),
            kind: NodeKind::Task,
            ref_id: id,
            label: format!("Task {id}"),
            board_id: Some(board),
            state: None,
            due: None,
            color: None,
            degree: 0,
        }
    }

    fn graph(n: i64, boards: i64, chain: bool) -> ConnectionGraph {
        let nodes = (1..=n).map(|i| task(i, 1 + i % boards)).collect();
        let edges = if chain {
            (1..n).map(|i| GraphEdge { from: format!("task:{i}"), to: format!("task:{}", i + 1), kind: EdgeKind::Ref }).collect()
        } else {
            vec![]
        };
        ConnectionGraph { nodes, edges, truncated: false, total_tasks: n as u32 }
    }

    #[test]
    fn layout_is_deterministic() {
        let g = graph(25, 3, true);
        assert_eq!(layout(&g, 7), layout(&g, 7));
    }

    #[test]
    fn layout_handles_empty_and_single() {
        assert!(layout(&graph(0, 1, false), 1).is_empty());
        let one = layout(&graph(1, 1, false), 1);
        let (x, y) = one["task:1"];
        assert!(x.is_finite() && y.is_finite());
    }

    #[test]
    fn layout_positions_are_finite() {
        // Duplicate edges and a self-loop-like pair must not produce NaN.
        let mut g = graph(40, 4, true);
        g.edges.push(GraphEdge { from: "task:1".into(), to: "task:1".into(), kind: EdgeKind::Ref });
        g.edges.push(GraphEdge { from: "task:2".into(), to: "task:missing".into(), kind: EdgeKind::Ref });
        for (x, y) in layout(&g, 3).values() {
            assert!(x.is_finite() && y.is_finite());
        }
    }

    #[test]
    fn layout_separates_nodes() {
        let pos = layout(&graph(60, 3, true), 11);
        let points: Vec<(f64, f64)> = pos.values().copied().collect();
        for (i, a) in points.iter().enumerate() {
            for b in &points[i + 1..] {
                let apart = (a.0 - b.0).abs() >= NODE_W - 0.5 || (a.1 - b.1).abs() >= NODE_H - 0.5;
                assert!(apart, "chips overlap: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn linked_nodes_end_up_closer_than_unlinked() {
        let mut g = graph(30, 1, false);
        g.edges.push(GraphEdge { from: "task:1".into(), to: "task:2".into(), kind: EdgeKind::Blocks });
        let pos = layout(&g, 5);
        let d = |a: &str, b: &str| (pos[a].0 - pos[b].0).hypot(pos[a].1 - pos[b].1);
        let linked = d("task:1", "task:2");
        let avg: f64 = (3..=30).map(|i| d("task:1", &format!("task:{i}"))).sum::<f64>() / 28.0;
        assert!(linked < avg, "linked {linked} vs average {avg}");
    }

    #[test]
    fn clip_stops_at_the_chip_border() {
        // Straight right: the end sits on the left edge of a 100x40 box at (300, 0).
        assert_eq!(clip_to_box((0.0, 0.0), (300.0, 0.0), 50.0, 20.0), (250.0, 0.0));
        // Straight down: top edge.
        assert_eq!(clip_to_box((0.0, 0.0), (0.0, 300.0), 50.0, 20.0), (0.0, 280.0));
        // Same point: unchanged, never NaN.
        assert_eq!(clip_to_box((5.0, 5.0), (5.0, 5.0), 50.0, 20.0), (5.0, 5.0));
    }

    #[test]
    fn parallel_edges_fan_out_and_single_edges_stay_straight() {
        let pairs = vec![("a", "b"), ("b", "a"), ("a", "c")];
        let offsets = parallel_offsets(&pairs);
        assert_eq!(offsets[2], 0.0);
        // a→b and b→a bend to opposite sides of the a–b line, so they end up apart.
        assert_eq!(offsets[0], -0.5);
        assert_eq!(offsets[1], -0.5, "reversed edge: same sign in its own direction = other side");
        let three = parallel_offsets(&[("a", "b"), ("a", "b"), ("a", "b")]);
        assert_eq!(three, vec![-1.0, 0.0, 1.0]);
    }

    #[test]
    fn curve_control_point_is_offset_perpendicular() {
        let c = control_point((0.0, 0.0), (100.0, 0.0), 1.0);
        assert_eq!(c.0, 50.0);
        assert!((c.1 - BEND_SPACING).abs() < 1e-9 || (c.1 + BEND_SPACING).abs() < 1e-9);
        assert_eq!(control_point((0.0, 0.0), (100.0, 0.0), 0.0), (50.0, 0.0));
    }

    #[test]
    fn grid_pairs_include_every_close_pair_once() {
        let mut rng = Seeded(42);
        let pos: Vec<(f64, f64)> = (0..300).map(|_| (rng.next_unit() * 3000.0 - 1500.0, rng.next_unit() * 2000.0 - 1000.0)).collect();
        let cell = 250.0;
        let pairs = close_pairs(&pos, cell);
        let set: std::collections::HashSet<(usize, usize)> = pairs.iter().copied().collect();
        assert_eq!(set.len(), pairs.len(), "no duplicates");
        for a in 0..pos.len() {
            for b in a + 1..pos.len() {
                let close = (pos[a].0 - pos[b].0).abs() < cell && (pos[a].1 - pos[b].1).abs() < cell;
                if close {
                    assert!(set.contains(&(a, b)), "missing close pair {a},{b}");
                }
            }
        }
        assert!(pairs.iter().all(|(a, b)| a < b));
    }
}
