//! A grid router: finds a trace between two points on one copper layer
//! that keeps its clearance from the copper of other nets and from the
//! board edge (A* over a grid with 45° moves and a cost for every bend),
//! and an autorouter that routes the ratsnest one connection at a time.
//! Grid, costs and tie-breaking are fixed, so the same board gives the
//! same traces.

use crate::board::{Board, Trace, polygon_contains};
use crate::copper::{Part, Shape, connectivity, copper, gap_to_segment, layer_bit};
use crate::ratsnest::ratsnest;
use crate::stackup::Layer;
use cc_math::geom::{Point, Vec2};
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

/// Most grid cells one search may use; coarser grids beyond.
const MAX_CELLS: usize = 1_500_000;

/// A board's settings for new traces and vias.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RouteRules {
    /// Width of new traces.
    pub width: Nm,
    /// Space the router keeps to other nets (at least the DRC minimum).
    pub clearance: Nm,
    pub via_drill: Nm,
    pub via_diameter: Nm,
    /// Grid step of the router.
    pub grid: Nm,
}

impl Default for RouteRules {
    fn default() -> Self {
        Self {
            width: Nm(500_000),
            clearance: Nm(300_000),
            via_drill: Nm(400_000),
            via_diameter: Nm(800_000),
            grid: Nm(317_500),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteSpec {
    pub net: String,
    pub from: Point,
    pub to: Point,
    pub layer: Layer,
    pub width: Nm,
    /// Space kept to other nets' copper.
    pub clearance: Nm,
    /// Space kept to the board edge.
    pub edge_clearance: Nm,
    /// Grid step of the search.
    pub grid: Nm,
    /// Trace segments `(a, b, width)` on this layer already joined to
    /// `from`: the new trace may start on them as well.
    pub from_traces: Vec<Segment>,
    /// Likewise for `to`: the new trace may end on them (a T-junction).
    pub to_traces: Vec<Segment>,
}

/// A straight piece of trace: its ends and width.
pub type Segment = (Point, Point, Nm);

/// Trace segments on `layer` joined through copper to the pad `pad` of
/// part `reference`.
pub fn joined_traces(board: &Board, reference: &str, pad: &str, layer: Layer) -> Vec<Segment> {
    let items = copper(board);
    let groups = connectivity(board, &items);
    let Some(group) = items.iter().zip(&groups).find_map(|(c, g)| match c.part {
        Part::Pad { placement, pad: k } => {
            let part = board.placements.get(placement)?;
            let name = part.footprint.pads.get(k).map(|p| p.name.as_str());
            (part.reference == reference && name == Some(pad)).then_some(*g)
        }
        _ => None,
    }) else {
        return Vec::new();
    };
    let bit = layer_bit(layer);
    items
        .iter()
        .zip(&groups)
        .filter(|(c, g)| **g == group && c.layers & bit != 0)
        .filter_map(|(c, _)| match c.part {
            Part::Trace { trace, segment } => {
                let t = board.traces.get(trace)?;
                let a = *t.points.get(segment)?;
                let b = t.points.get(segment + 1).copied().unwrap_or(a);
                Some((a, b, t.width))
            }
            _ => None,
        })
        .collect()
}

/// The eight directions, counter-clockwise from +x.
const DIRS: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// Node states: far from everything, near enough to some copper or the
/// edge that moves need an exact check, or too close.
const FREE: u8 = 0;
const NEAR: u8 = 1;
const BLOCKED: u8 = 2;

/// Obstacles are binned in squares this many grid steps wide.
const BIN_STEPS: f64 = 12.0;

struct Grid {
    x0: f64,
    y0: f64,
    step: f64,
    nx: i64,
    ny: i64,
    state: Vec<u8>,
    /// Shapes to keep away from, with the distance a trace centre keeps.
    obstacles: Vec<(Shape, f64)>,
    bin: f64,
    bnx: i64,
    bins: Vec<Vec<usize>>,
}

impl Grid {
    fn index(&self, i: i64, j: i64) -> Option<usize> {
        (i >= 0 && j >= 0 && i < self.nx && j < self.ny).then(|| (j * self.nx + i) as usize)
    }

    fn at(&self, i: i64, j: i64) -> Vec2 {
        Vec2::new(
            self.x0 + i as f64 * self.step,
            self.y0 + j as f64 * self.step,
        )
    }

    fn state(&self, i: i64, j: i64) -> u8 {
        self.index(i, j)
            .and_then(|k| self.state.get(k).copied())
            .unwrap_or(BLOCKED)
    }

    fn cell_of(&self, p: Vec2) -> (i64, i64) {
        (
            ((p.x - self.x0) / self.step).round() as i64,
            ((p.y - self.y0) / self.step).round() as i64,
        )
    }

    fn bin_of(&self, x: f64, y: f64) -> (i64, i64) {
        (
            ((x - self.x0) / self.bin).floor() as i64,
            ((y - self.y0) / self.bin).floor() as i64,
        )
    }

    fn bin_index(&self, bi: i64, bj: i64) -> Option<usize> {
        let bny = self.bins.len() as i64 / self.bnx.max(1);
        (bi >= 0 && bj >= 0 && bi < self.bnx && bj < bny).then(|| (bj * self.bnx + bi) as usize)
    }

    /// Whether a trace centre may run straight from `a` to `b`.
    fn clear(&self, a: Vec2, b: Vec2) -> bool {
        let (b0, b1) = (
            self.bin_of(a.x.min(b.x), a.y.min(b.y)),
            self.bin_of(a.x.max(b.x), a.y.max(b.y)),
        );
        for bj in b0.1..=b1.1 {
            for bi in b0.0..=b1.0 {
                let Some(list) = self.bin_index(bi, bj).and_then(|k| self.bins.get(k)) else {
                    continue;
                };
                for &o in list {
                    if let Some((shape, keep)) = self.obstacles.get(o)
                        && gap_to_segment(shape, a, b).0 < *keep
                    {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// The search grid for `spec`, aligned so `from` is a grid node, with the
/// state of every node.
fn grid_for(board: &Board, spec: &RouteSpec) -> Option<Grid> {
    let items = copper(board);
    let (mut x0, mut y0, mut x1, mut y1) = match board.outline_bounds() {
        Some(r) => (
            r.min.x.0 as f64,
            r.min.y.0 as f64,
            r.max.x.0 as f64,
            r.max.y.0 as f64,
        ),
        None => items.iter().map(|c| c.shape.bbox()).fold(
            (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)),
        ),
    };
    for p in [spec.from, spec.to] {
        let v = p.to_f64();
        x0 = x0.min(v.x);
        y0 = y0.min(v.y);
        x1 = x1.max(v.x);
        y1 = y1.max(v.y);
    }
    if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
        return None;
    }
    let mut step = (spec.grid.0 as f64).max(10_000.0);
    let (w, h) = (x1 - x0, y1 - y0);
    while ((w / step + 3.0) * (h / step + 3.0)) as usize > MAX_CELLS {
        step *= 2.0;
    }
    // Align the grid on `from`.
    let f = spec.from.to_f64();
    let gx0 = f.x - ((f.x - x0) / step).ceil() * step;
    let gy0 = f.y - ((f.y - y0) / step).ceil() * step;
    let nx = ((x1 - gx0) / step).floor() as i64 + 1;
    let ny = ((y1 - gy0) / step).floor() as i64 + 1;
    let half = spec.width.0 as f64 / 2.0;
    let bit = layer_bit(spec.layer);
    let mut obstacles: Vec<(Shape, f64)> = Vec::new();
    for c in &items {
        // Pours are filled again around new traces, so they do not block.
        if c.layers & bit == 0
            || c.net.as_deref() == Some(spec.net.as_str())
            || matches!(c.part, Part::Pour { .. })
        {
            continue;
        }
        obstacles.push((c.shape.clone(), half + spec.clearance.0 as f64));
    }
    if board.outline.len() >= 3 {
        let n = board.outline.len();
        for (k, a) in board.outline.iter().enumerate() {
            if let Some(b) = board.outline.get((k + 1) % n) {
                let edge = Shape::Capsule {
                    a: a.to_f64(),
                    b: b.to_f64(),
                    r: 0.0,
                };
                obstacles.push((edge, half + spec.edge_clearance.0 as f64));
            }
        }
    }
    let bin = step * BIN_STEPS;
    let bnx = (nx as f64 / BIN_STEPS).ceil() as i64 + 1;
    let bny = (ny as f64 / BIN_STEPS).ceil() as i64 + 1;
    let mut grid = Grid {
        x0: gx0,
        y0: gy0,
        step,
        nx,
        ny,
        state: vec![FREE; (nx.max(0) * ny.max(0)) as usize],
        obstacles: Vec::new(),
        bin,
        bnx,
        bins: vec![Vec::new(); (bnx * bny) as usize],
    };
    // Between two nodes a trace centre is at most step·√2/2 from one of
    // them, so nodes farther than that from every obstacle join freely.
    let slack = step * 0.75;
    for (o, (shape, keep)) in obstacles.iter().enumerate() {
        let (bx0, by0, bx1, by1) = shape.bbox();
        let reach = keep + slack;
        let (i0, j0) = grid.cell_of(Vec2::new(bx0 - reach, by0 - reach));
        let (i1, j1) = grid.cell_of(Vec2::new(bx1 + reach, by1 + reach));
        for j in j0.max(0)..=j1.min(ny - 1) {
            for i in i0.max(0)..=i1.min(nx - 1) {
                let c = grid.at(i, j);
                let d = gap_to_segment(shape, c, c).0;
                let s = if d < *keep {
                    BLOCKED
                } else if d < reach {
                    NEAR
                } else {
                    continue;
                };
                if let Some(slot) = grid.index(i, j).and_then(|k| grid.state.get_mut(k)) {
                    *slot = (*slot).max(s);
                }
            }
        }
        let (b0, b1) = (
            grid.bin_of(bx0 - reach, by0 - reach),
            grid.bin_of(bx1 + reach, by1 + reach),
        );
        for bj in b0.1.max(0)..=b1.1.min(bny - 1) {
            for bi in b0.0.max(0)..=b1.0.min(bnx - 1) {
                if let Some(list) = grid.bin_index(bi, bj).and_then(|k| grid.bins.get_mut(k)) {
                    list.push(o);
                }
            }
        }
    }
    grid.obstacles = obstacles;
    if board.outline.len() >= 3 {
        for j in 0..ny {
            for i in 0..nx {
                let c = grid.at(i, j);
                let p = Point::new(Nm(c.x.round() as i64), Nm(c.y.round() as i64));
                if !polygon_contains(&board.outline, p)
                    && let Some(slot) = grid.index(i, j).and_then(|k| grid.state.get_mut(k))
                {
                    *slot = BLOCKED;
                }
            }
        }
    }
    Some(grid)
}

/// Turn cost between two directions (in steps of 45°); `None` for turns
/// sharper than 90°.
fn turn_cost(a: usize, b: usize) -> Option<i64> {
    let d = (a as i64 - b as i64).rem_euclid(8);
    match d.min(8 - d) {
        0 => Some(0),
        1 => Some(60),
        2 => Some(200),
        _ => None,
    }
}

/// The points of a trace from `spec.from` to `spec.to`, or `None` when
/// no way is free.
pub fn route(board: &Board, spec: &RouteSpec) -> Option<Vec<Point>> {
    let grid = grid_for(board, spec)?;
    let start = grid.cell_of(spec.from.to_f64());
    let goal = grid.cell_of(spec.to.to_f64());
    let cells = (grid.nx * grid.ny) as usize;
    // The pad goal counts if a step from its node into the pad centre is
    // clear; nodes on traces joined to `to` count too.
    let pad_goal = grid.state(goal.0, goal.1) != BLOCKED
        && grid.clear(grid.at(goal.0, goal.1), spec.to.to_f64());
    let to_nodes = nodes_on(&grid, &spec.to_traces);
    let mut is_goal = vec![false; cells];
    for &k in &to_nodes {
        if let Some(slot) = is_goal.get_mut(k) {
            *slot = true;
        }
    }
    if pad_goal && let Some(slot) = grid.index(goal.0, goal.1).and_then(|k| is_goal.get_mut(k)) {
        *slot = true;
    }
    // Lower bound of the cost to the nearest goal: octile distance to the
    // goal node or to the box of a joined trace.
    let mut boxes: Vec<(i64, i64, i64, i64)> = Vec::new();
    if pad_goal {
        boxes.push((goal.0, goal.1, goal.0, goal.1));
    }
    for (a, b, _) in &spec.to_traces {
        let (p, q) = (grid.cell_of(a.to_f64()), grid.cell_of(b.to_f64()));
        boxes.push((
            p.0.min(q.0) - 1,
            p.1.min(q.1) - 1,
            p.0.max(q.0) + 1,
            p.1.max(q.1) + 1,
        ));
    }
    if boxes.is_empty() {
        return None;
    }
    let h = |i: i64, j: i64| {
        boxes
            .iter()
            .map(|&(x0, y0, x1, y1)| {
                let dx = (x0 - i).max(i - x1).max(0);
                let dy = (y0 - j).max(j - y1).max(0);
                100 * (dx.max(dy) - dx.min(dy)) + 141 * dx.min(dy)
            })
            .min()
            .unwrap_or(0)
    };
    // State = cell * 8 + direction of arrival.
    let mut best: Vec<i64> = vec![i64::MAX; cells * 8];
    let mut from: Vec<usize> = vec![usize::MAX; cells * 8];
    let mut heap: BinaryHeap<Reverse<(i64, i64, usize)>> = BinaryHeap::new();
    let mut sources = nodes_on(&grid, &spec.from_traces);
    if grid.state(start.0, start.1) != BLOCKED
        && let Some(k) = grid.index(start.0, start.1)
    {
        sources.push(k);
    }
    for k in sources {
        let (i, j) = ((k as i64) % grid.nx, (k as i64) / grid.nx);
        for d in 0..8 {
            let s = k * 8 + d;
            if let Some(slot) = best.get_mut(s) {
                *slot = 0;
            }
            heap.push(Reverse((h(i, j), 0, s)));
        }
    }
    let mut end = None;
    while let Some(Reverse((_, g, s))) = heap.pop() {
        if best.get(s).is_some_and(|&b| g > b) {
            continue;
        }
        let (cell, dir) = (s / 8, s % 8);
        let (i, j) = ((cell as i64) % grid.nx, (cell as i64) / grid.nx);
        if is_goal.get(cell).copied().unwrap_or(false) {
            end = Some(s);
            break;
        }
        let here = grid.state(i, j);
        for (nd, (dx, dy)) in DIRS.iter().enumerate() {
            let Some(turn) = (if g == 0 { Some(0) } else { turn_cost(dir, nd) }) else {
                continue;
            };
            let (ni, nj) = (i + dx, j + dy);
            let there = grid.state(ni, nj);
            if there == BLOCKED {
                continue;
            }
            if (here == NEAR || there == NEAR) && !grid.clear(grid.at(i, j), grid.at(ni, nj)) {
                continue;
            }
            let Some(nc) = grid.index(ni, nj) else {
                continue;
            };
            let step = if *dx != 0 && *dy != 0 { 141 } else { 100 };
            let ng = g + step + turn;
            let ns = nc * 8 + nd;
            if best.get(ns).is_some_and(|&b| ng < b) {
                if let Some(slot) = best.get_mut(ns) {
                    *slot = ng;
                }
                if let Some(slot) = from.get_mut(ns) {
                    *slot = s;
                }
                heap.push(Reverse((ng + h(ni, nj), ng, ns)));
            }
        }
    }
    let mut s = end?;
    let mut cells_path: Vec<(i64, i64)> = Vec::new();
    loop {
        let cell = (s / 8) as i64;
        cells_path.push((cell % grid.nx, cell / grid.nx));
        match from.get(s) {
            Some(&p) if p != usize::MAX => s = p,
            _ => break,
        }
    }
    cells_path.reverse();
    // Keep the corners only.
    let mut corners: Vec<(i64, i64)> = Vec::new();
    for c in cells_path {
        if corners.len() >= 2
            && let (Some(&a), Some(&b)) = (corners.get(corners.len() - 2), corners.last())
            && (b.0 - a.0) * (c.1 - b.1) == (b.1 - a.1) * (c.0 - b.0)
        {
            corners.pop();
        }
        corners.push(c);
    }
    let to_point = |v: Vec2| Point::new(Nm(v.x.round() as i64), Nm(v.y.round() as i64));
    let first = corners.first().copied();
    let last = corners.last().copied();
    let mut pts: Vec<Point> = Vec::new();
    if first == Some(start) {
        pts.push(spec.from);
    }
    for (i, j) in corners {
        let p = to_point(grid.at(i, j));
        if pts.last() != Some(&p) {
            pts.push(p);
        }
    }
    let on_trace = last
        .and_then(|(i, j)| grid.index(i, j))
        .is_some_and(|k| to_nodes.contains(&k));
    if last == Some(goal) && pad_goal && !on_trace && pts.last() != Some(&spec.to) {
        // Off-grid pad centre: bend the last segment onto it when that is
        // clear, rather than add a tiny jog.
        let prev = pts.len().checked_sub(2).and_then(|k| pts.get(k)).copied();
        match prev {
            Some(q) if grid.clear(q.to_f64(), spec.to.to_f64()) => {
                pts.pop();
                pts.push(spec.to);
            }
            _ => pts.push(spec.to),
        }
    }
    if pts.len() < 2 {
        let p = pts.first().copied().unwrap_or(spec.from);
        pts = vec![p, spec.to];
    }
    Some(pts)
}

/// Grid nodes not blocked that lie on the centre line of these trace
/// segments (within half a grid step and inside the trace).
fn nodes_on(grid: &Grid, segments: &[Segment]) -> Vec<usize> {
    let mut out = BTreeSet::new();
    for (a, b, w) in segments {
        let tol = (grid.step * 0.5).min(w.0 as f64 * 0.45);
        let (av, bv) = (a.to_f64(), b.to_f64());
        let (p, q) = (grid.cell_of(av), grid.cell_of(bv));
        for j in p.1.min(q.1) - 1..=p.1.max(q.1) + 1 {
            for i in p.0.min(q.0) - 1..=p.0.max(q.0) + 1 {
                if grid.state(i, j) == BLOCKED {
                    continue;
                }
                let c = grid.at(i, j);
                let dot = Shape::Capsule { a: c, b: c, r: 0.0 };
                if gap_to_segment(&dot, av, bv).0 <= tol
                    && let Some(k) = grid.index(i, j)
                {
                    out.insert(k);
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Settings of [`autoroute`].
#[derive(Debug, Clone, PartialEq)]
pub struct AutorouteSpec {
    pub width: Nm,
    pub clearance: Nm,
    pub edge_clearance: Nm,
    pub grid: Nm,
    /// Layers tried, in order, for connections between through-hole pads.
    pub layers: Vec<Layer>,
}

/// What [`autoroute`] did: connections routed and those it found no way
/// for, as `(net, "R1.2", "Q1.3")`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AutorouteReport {
    pub routed: Vec<(String, String, String)>,
    pub failed: Vec<(String, String, String)>,
}

/// An airwire by net and its two pads.
type WireKey = (String, (String, String), (String, String));

fn pad_layers(board: &Board, (r, pad): &(String, String)) -> u64 {
    board
        .placement(r)
        .map(|p| {
            p.pads()
                .iter()
                .filter(|x| &x.name == pad)
                .map(|x| x.layer.map_or(u64::MAX, layer_bit))
                .fold(0, |a, b| a | b)
        })
        .unwrap_or(0)
}

/// Routes the ratsnest, shortest connection first, adding a trace to
/// `board` for each one it finds a way for.
pub fn autoroute(board: &mut Board, spec: &AutorouteSpec) -> AutorouteReport {
    let mut report = AutorouteReport::default();
    let mut given_up: BTreeSet<WireKey> = BTreeSet::new();
    // Every success removes an airwire, so this ends.
    for _ in 0..10_000 {
        let mut wires = ratsnest(board);
        wires.sort_by(|a, b| {
            a.length()
                .partial_cmp(&b.length())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| (&a.net, &a.from, &a.to).cmp(&(&b.net, &b.from, &b.to)))
        });
        let Some(w) = wires
            .into_iter()
            .find(|w| !given_up.contains(&(w.net.clone(), w.from.clone(), w.to.clone())))
        else {
            break;
        };
        let both = pad_layers(board, &w.from) & pad_layers(board, &w.to);
        let mut done = false;
        for layer in &spec.layers {
            if both & layer_bit(*layer) == 0 {
                continue;
            }
            let rs = RouteSpec {
                net: w.net.clone(),
                from: w.a,
                to: w.b,
                layer: *layer,
                width: spec.width,
                clearance: spec.clearance,
                edge_clearance: spec.edge_clearance,
                grid: spec.grid,
                from_traces: joined_traces(board, &w.from.0, &w.from.1, *layer),
                to_traces: joined_traces(board, &w.to.0, &w.to.1, *layer),
            };
            if let Some(points) = route(board, &rs) {
                board.traces.push(Trace {
                    net: w.net.clone(),
                    layer: *layer,
                    width: spec.width,
                    points,
                });
                // The pours make way for the new trace.
                if !board.pours.is_empty() {
                    crate::pour::fill_pours(board);
                }
                done = true;
                break;
            }
        }
        let name = |(r, p): &(String, String)| format!("{r}.{p}");
        let entry = (w.net.clone(), name(&w.from), name(&w.to));
        if done {
            report.routed.push(entry);
        } else {
            given_up.insert((w.net.clone(), w.from.clone(), w.to.clone()));
            report.failed.push(entry);
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Placement;
    use crate::drc::{DrcRules, run_drc};
    use crate::footprint::by_name;
    use std::collections::BTreeMap;

    fn part(r: &str, fp: &str, x: i64, y: i64, rotation: u16, nets: &[(&str, &str)]) -> Placement {
        Placement {
            reference: r.into(),
            footprint: by_name(fp).unwrap(),
            at: Point::new(Nm(x * 1_270_000), Nm(y * 1_270_000)),
            layer: Layer::TopCopper,
            rotation,
            value: String::new(),
            nets: nets
                .iter()
                .map(|(p, n)| ((*p).to_owned(), (*n).to_owned()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn spec() -> AutorouteSpec {
        AutorouteSpec {
            width: Nm(400_000),
            clearance: Nm(250_000),
            edge_clearance: Nm(500_000),
            grid: Nm(317_500),
            layers: vec![Layer::BottomCopper, Layer::TopCopper],
        }
    }

    #[test]
    fn routes_around_a_part_in_the_way() {
        // R2's pads (other nets) lie on the straight line from R1.2 to R3.1.
        let mut board = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(60_000_000), Nm(40_000_000)),
            ),
            placements: vec![
                part("R1", "AXIAL-10.16", 8, 16, 0, &[("1", "p"), ("2", "n")]),
                part("R2", "AXIAL-10.16", 20, 16, 0, &[("1", "q"), ("2", "r")]),
                part("R3", "AXIAL-10.16", 32, 16, 0, &[("1", "n"), ("2", "s")]),
            ],
            ..Board::default()
        };
        let rs = RouteSpec {
            net: "n".into(),
            from: board.placements[0].pads()[1].at,
            to: board.placements[2].pads()[0].at,
            layer: Layer::BottomCopper,
            width: Nm(400_000),
            clearance: Nm(250_000),
            edge_clearance: Nm(500_000),
            grid: Nm(317_500),
            from_traces: Vec::new(),
            to_traces: Vec::new(),
        };
        let pts = route(&board, &rs).unwrap();
        assert_eq!(pts.first(), Some(&rs.from));
        assert_eq!(pts.last(), Some(&rs.to));
        assert!(pts.len() >= 4, "{pts:?}");
        assert_eq!(route(&board, &rs), Some(pts.clone()));
        board.traces.push(Trace {
            net: "n".into(),
            layer: Layer::BottomCopper,
            width: Nm(400_000),
            points: pts,
        });
        assert!(run_drc(&board, &DrcRules::default()).is_empty());
        assert!(ratsnest(&board).iter().all(|w| w.net != "n"));
    }

    #[test]
    fn autoroutes_a_small_board_cleanly() {
        let mut board = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(50_000_000), Nm(30_000_000)),
            ),
            placements: vec![
                part("J1", "TERMINAL-2", 6, 6, 0, &[("1", "vin"), ("2", "gnd")]),
                part("R1", "AXIAL-10.16", 16, 14, 0, &[("1", "vin"), ("2", "a")]),
                part("D1", "LED-5MM", 30, 14, 0, &[("2", "a"), ("1", "k")]),
                part("R2", "AXIAL-10.16", 30, 6, 0, &[("1", "k"), ("2", "gnd")]),
            ],
            ..Board::default()
        };
        let before = ratsnest(&board).len();
        assert_eq!(before, 4);
        let report = autoroute(&mut board, &spec());
        assert_eq!(report.routed.len(), 4, "{report:?}");
        assert!(report.failed.is_empty());
        assert!(ratsnest(&board).is_empty());
        assert!(
            run_drc(&board, &DrcRules::default()).is_empty(),
            "{:?}",
            run_drc(&board, &DrcRules::default())
        );
        // Same board, same traces.
        let mut again = Board {
            traces: Vec::new(),
            ..board.clone()
        };
        autoroute(&mut again, &spec());
        assert_eq!(again.traces, board.traces);
    }

    #[test]
    fn a_third_pad_joins_the_trace_with_a_tee() {
        // R1.2 and R2.1 face each other; R3.1 sits below the middle.
        let mut board = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(60_000_000), Nm(40_000_000)),
            ),
            placements: vec![
                part("R1", "AXIAL-10.16", 6, 20, 0, &[("1", "a"), ("2", "n")]),
                part("R2", "AXIAL-10.16", 30, 20, 0, &[("1", "n"), ("2", "b")]),
                part("R3", "AXIAL-10.16", 22, 8, 90, &[("1", "c"), ("2", "n")]),
            ],
            ..Board::default()
        };
        let report = autoroute(
            &mut board,
            &AutorouteSpec {
                layers: vec![Layer::BottomCopper],
                ..spec()
            },
        );
        assert_eq!(report.routed.len(), 2, "{report:?}");
        assert!(ratsnest(&board).is_empty());
        assert!(run_drc(&board, &DrcRules::default()).is_empty());
        let centres: Vec<Point> = board.pads().iter().map(|p| p.at).collect();
        let ends_off_pads = board
            .traces
            .iter()
            .flat_map(|t| [t.points.first(), t.points.last()])
            .flatten()
            .filter(|p| !centres.contains(p))
            .count();
        assert_eq!(ends_off_pads, 1, "{:?}", board.traces);
    }

    #[test]
    fn a_walled_in_pad_cannot_be_reached() {
        let mut board = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(30_000_000), Nm(20_000_000)),
            ),
            placements: vec![
                part("R1", "AXIAL-10.16", 6, 8, 0, &[("1", "x"), ("2", "n")]),
                part("R2", "AXIAL-10.16", 18, 8, 0, &[("1", "n"), ("2", "y")]),
            ],
            ..Board::default()
        };
        // A ring of another net around R2.1 on the bottom layer.
        let c = board.placements[1].pads()[0].at;
        let d = 2_000_000;
        let corner = |dx: i64, dy: i64| Point::new(Nm(c.x.0 + dx), Nm(c.y.0 + dy));
        board.traces.push(Trace {
            net: "w".into(),
            layer: Layer::BottomCopper,
            width: Nm(400_000),
            points: vec![
                corner(-d, -d),
                corner(d, -d),
                corner(d, d),
                corner(-d, d),
                corner(-d, -d),
            ],
        });
        let report = autoroute(
            &mut board,
            &AutorouteSpec {
                layers: vec![Layer::BottomCopper],
                ..spec()
            },
        );
        assert!(report.routed.is_empty());
        assert_eq!(report.failed.len(), 1);
        // On the top layer there is room.
        let report = autoroute(&mut board, &spec());
        assert_eq!(report.routed.len(), 1);
    }
}
