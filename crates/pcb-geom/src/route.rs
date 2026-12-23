//! A grid router: finds a trace between two points on one copper layer
//! that keeps its clearance from the copper of other nets and from the
//! board edge (A* over a grid with 45° moves and a cost for every bend),
//! and an autorouter that routes the ratsnest one connection at a time.
//! Grid, costs and tie-breaking are fixed, so the same board gives the
//! same traces.

use crate::board::{Board, Trace, polygon_contains};
use crate::copper::{copper, gap, layer_bit};
use crate::ratsnest::ratsnest;
use crate::stackup::Layer;
use cc_math::geom::{Point, Vec2};
use cc_math::units::Nm;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

/// Most grid cells one search may use; coarser grids beyond.
const MAX_CELLS: usize = 1_500_000;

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

struct Grid {
    x0: f64,
    y0: f64,
    step: f64,
    nx: i64,
    ny: i64,
    blocked: Vec<bool>,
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

    fn free(&self, i: i64, j: i64) -> bool {
        self.index(i, j)
            .and_then(|k| self.blocked.get(k))
            .is_some_and(|b| !b)
    }

    fn cell_of(&self, p: Vec2) -> (i64, i64) {
        (
            ((p.x - self.x0) / self.step).round() as i64,
            ((p.y - self.y0) / self.step).round() as i64,
        )
    }
}

/// The search grid for `spec`, aligned so `from` is a grid node, with the
/// cells a trace centre may not use marked.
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
    let mut grid = Grid {
        x0: gx0,
        y0: gy0,
        step,
        nx,
        ny,
        blocked: vec![false; (nx.max(0) * ny.max(0)) as usize],
    };
    let half = spec.width.0 as f64 / 2.0;
    // A diagonal move passes at most step / √2 from either cell centre.
    let slack = step * 0.75;
    let bit = layer_bit(spec.layer);
    let mark = |grid: &mut Grid, shape: &crate::copper::Shape, keep: f64| {
        let (bx0, by0, bx1, by1) = shape.bbox();
        let (i0, j0) = grid.cell_of(Vec2::new(bx0 - keep, by0 - keep));
        let (i1, j1) = grid.cell_of(Vec2::new(bx1 + keep, by1 + keep));
        for j in j0.max(0)..=j1.min(grid.ny - 1) {
            for i in i0.max(0)..=i1.min(grid.nx - 1) {
                let c = grid.at(i, j);
                let dot = crate::copper::Shape::Capsule { a: c, b: c, r: 0.0 };
                if gap(shape, &dot).0 < keep
                    && let Some(k) = grid.index(i, j)
                    && let Some(slot) = grid.blocked.get_mut(k)
                {
                    *slot = true;
                }
            }
        }
    };
    let keep = half + spec.clearance.0 as f64 + slack;
    for c in &items {
        if c.layers & bit == 0 || c.net.as_deref() == Some(spec.net.as_str()) {
            continue;
        }
        mark(&mut grid, &c.shape, keep);
    }
    if board.outline.len() >= 3 {
        let keep = half + spec.edge_clearance.0 as f64 + slack;
        let n = board.outline.len();
        for (k, a) in board.outline.iter().enumerate() {
            if let Some(b) = board.outline.get((k + 1) % n) {
                let edge = crate::copper::Shape::Capsule {
                    a: a.to_f64(),
                    b: b.to_f64(),
                    r: 0.0,
                };
                mark(&mut grid, &edge, keep);
            }
        }
        for j in 0..grid.ny {
            for i in 0..grid.nx {
                let c = grid.at(i, j);
                let p = Point::new(Nm(c.x.round() as i64), Nm(c.y.round() as i64));
                if !polygon_contains(&board.outline, p)
                    && let Some(k) = grid.index(i, j)
                    && let Some(slot) = grid.blocked.get_mut(k)
                {
                    *slot = true;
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
    let mut grid = grid_for(board, spec)?;
    let start = grid.cell_of(spec.from.to_f64());
    let goal = grid.cell_of(spec.to.to_f64());
    // The ends lie in this net's own pads.
    for (i, j) in [start, goal] {
        if let Some(k) = grid.index(i, j)
            && let Some(slot) = grid.blocked.get_mut(k)
        {
            *slot = false;
        }
    }
    grid.index(start.0, start.1)?;
    grid.index(goal.0, goal.1)?;
    let cells = (grid.nx * grid.ny) as usize;
    let h = |i: i64, j: i64| {
        let (dx, dy) = ((i - goal.0).abs(), (j - goal.1).abs());
        100 * (dx.max(dy) - dx.min(dy)) + 141 * dx.min(dy)
    };
    // State = cell * 8 + direction of arrival.
    let mut best: Vec<i64> = vec![i64::MAX; cells * 8];
    let mut from: Vec<usize> = vec![usize::MAX; cells * 8];
    let mut heap: BinaryHeap<Reverse<(i64, i64, usize)>> = BinaryHeap::new();
    let s0 = grid.index(start.0, start.1)?;
    for d in 0..8 {
        let s = s0 * 8 + d;
        if let Some(slot) = best.get_mut(s) {
            *slot = 0;
        }
        heap.push(Reverse((h(start.0, start.1), 0, s)));
    }
    let mut end = None;
    while let Some(Reverse((_, g, s))) = heap.pop() {
        if best.get(s).is_some_and(|&b| g > b) {
            continue;
        }
        let (cell, dir) = (s / 8, s % 8);
        let (i, j) = ((cell as i64) % grid.nx, (cell as i64) / grid.nx);
        if (i, j) == goal {
            end = Some(s);
            break;
        }
        for (nd, (dx, dy)) in DIRS.iter().enumerate() {
            let Some(turn) = (if g == 0 { Some(0) } else { turn_cost(dir, nd) }) else {
                continue;
            };
            let (ni, nj) = (i + dx, j + dy);
            if !grid.free(ni, nj) {
                continue;
            }
            // A diagonal move must not squeeze between two blocked cells.
            if *dx != 0 && *dy != 0 && !(grid.free(i + dx, j) && grid.free(i, j + dy)) {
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
    let mut pts: Vec<Point> = vec![spec.from];
    for (i, j) in corners {
        let p = to_point(grid.at(i, j));
        if pts.last() != Some(&p) {
            pts.push(p);
        }
    }
    if pts.last() != Some(&spec.to) {
        pts.push(spec.to);
    }
    if pts.len() < 2 {
        pts.push(spec.to);
    }
    Some(pts)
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
            };
            if let Some(points) = route(board, &rs) {
                board.traces.push(Trace {
                    net: w.net.clone(),
                    layer: *layer,
                    width: spec.width,
                    points,
                });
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
