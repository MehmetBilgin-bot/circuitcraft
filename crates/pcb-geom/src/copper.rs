//! Copper on the board as exact shapes: pads, trace segments and vias,
//! the gaps between them, and which pieces touch (connectivity).
//!
//! A shape is a capsule (a segment swept by a disc: trace segments, round
//! and oval pads, vias) or a convex polygon (rectangular pads). Board
//! coordinates are integers; distances are computed in `f64` nanometres,
//! where a board's coordinates are exact.

use crate::board::Board;
use crate::footprint::PadShape;
use crate::stackup::Layer;
use cc_math::geom::{Point, Vec2};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Capsule {
        a: Vec2,
        b: Vec2,
        r: f64,
    },
    /// Convex polygon.
    Poly(Vec<Vec2>),
    /// Any polygon with holes: the outer contour first, then the holes
    /// (a piece of a copper pour).
    Region(Vec<Vec<Vec2>>),
}

impl Shape {
    /// Bounding box `(x0, y0, x1, y1)`.
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        match self {
            Self::Capsule { a, b, r } => (
                a.x.min(b.x) - r,
                a.y.min(b.y) - r,
                a.x.max(b.x) + r,
                a.y.max(b.y) + r,
            ),
            Self::Region(c) => c.first().map_or(&[][..], Vec::as_slice).iter().fold(
                (
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ),
                |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
            ),
            Self::Poly(pts) => pts.iter().fold(
                (
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ),
                |(x0, y0, x1, y1), p| (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
            ),
        }
    }

    fn radius(&self) -> f64 {
        match self {
            Self::Capsule { r, .. } => *r,
            Self::Poly(_) | Self::Region(_) => 0.0,
        }
    }

    /// A point of the shape (for inside/outside tests).
    pub fn anchor(&self) -> Vec2 {
        match self {
            Self::Capsule { a, .. } => *a,
            Self::Poly(pts) => pts.first().copied().unwrap_or_default(),
            Self::Region(c) => c
                .first()
                .and_then(|o| o.first())
                .copied()
                .unwrap_or_default(),
        }
    }
}

/// What a piece of copper belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Pad {
        placement: usize,
        pad: usize,
    },
    Trace {
        trace: usize,
        segment: usize,
    },
    Via(usize),
    /// A connected piece of a copper pour's fill.
    Pour {
        pour: usize,
        piece: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Copper {
    pub part: Part,
    pub net: Option<String>,
    /// Copper layers, one bit each ([`layer_bit`]).
    pub layers: u64,
    pub shape: Shape,
}

/// Bit of a copper layer in [`Copper::layers`].
pub fn layer_bit(l: Layer) -> u64 {
    match l {
        Layer::TopCopper => 1,
        Layer::BottomCopper => 2,
        Layer::InnerCopper(n) => 1u64 << (2 + u64::from(n.min(60))),
        _ => 0,
    }
}

fn v(p: Point) -> Vec2 {
    p.to_f64()
}

/// Shape of a pad of size `shape` centred at `c`.
pub fn pad_shape(c: Point, shape: &PadShape) -> Shape {
    let c = v(c);
    match *shape {
        PadShape::Circle { d } => Shape::Capsule {
            a: c,
            b: c,
            r: d.0 as f64 / 2.0,
        },
        PadShape::Oval { w, h } => {
            let (w, h) = (w.0 as f64, h.0 as f64);
            let r = w.min(h) / 2.0;
            let (dx, dy) = if w >= h {
                (w / 2.0 - r, 0.0)
            } else {
                (0.0, h / 2.0 - r)
            };
            Shape::Capsule {
                a: Vec2::new(c.x - dx, c.y - dy),
                b: Vec2::new(c.x + dx, c.y + dy),
                r,
            }
        }
        PadShape::Rect { w, h } => {
            let (hw, hh) = (w.0 as f64 / 2.0, h.0 as f64 / 2.0);
            Shape::Poly(vec![
                Vec2::new(c.x - hw, c.y - hh),
                Vec2::new(c.x + hw, c.y - hh),
                Vec2::new(c.x + hw, c.y + hh),
                Vec2::new(c.x - hw, c.y + hh),
            ])
        }
    }
}

/// Every piece of copper on the board.
pub fn copper(board: &Board) -> Vec<Copper> {
    let all: u64 = board
        .stackup
        .copper_layers()
        .map(layer_bit)
        .fold(0, |a, b| a | b)
        .max(3);
    let mut out = Vec::new();
    for (pi, p) in board.placements.iter().enumerate() {
        for (k, pad) in p.pads().into_iter().enumerate() {
            out.push(Copper {
                part: Part::Pad {
                    placement: pi,
                    pad: k,
                },
                net: pad.net.clone(),
                layers: pad.layer.map_or(all, layer_bit),
                shape: pad_shape(pad.at, &pad.shape),
            });
        }
    }
    for (ti, t) in board.traces.iter().enumerate() {
        let r = t.width.0 as f64 / 2.0;
        for (si, seg) in t.points.windows(2).enumerate() {
            if let (Some(a), Some(b)) = (seg.first(), seg.get(1)) {
                out.push(Copper {
                    part: Part::Trace {
                        trace: ti,
                        segment: si,
                    },
                    net: Some(t.net.clone()).filter(|n| !n.is_empty()),
                    layers: layer_bit(t.layer),
                    shape: Shape::Capsule {
                        a: v(*a),
                        b: v(*b),
                        r,
                    },
                });
            }
        }
        if t.points.len() == 1
            && let Some(a) = t.points.first()
        {
            out.push(Copper {
                part: Part::Trace {
                    trace: ti,
                    segment: 0,
                },
                net: Some(t.net.clone()).filter(|n| !n.is_empty()),
                layers: layer_bit(t.layer),
                shape: Shape::Capsule {
                    a: v(*a),
                    b: v(*a),
                    r,
                },
            });
        }
    }
    for (vi, via) in board.vias.iter().enumerate() {
        out.push(Copper {
            part: Part::Via(vi),
            net: Some(via.net.clone()).filter(|n| !n.is_empty()),
            layers: all,
            shape: Shape::Capsule {
                a: v(via.at),
                b: v(via.at),
                r: via.diameter.0 as f64 / 2.0,
            },
        });
    }
    for (pi, pour) in board.pours.iter().enumerate() {
        for (k, piece) in pour.fill.iter().enumerate() {
            let contours: Vec<Vec<Vec2>> = std::iter::once(&piece.outline)
                .chain(piece.holes.iter())
                .map(|c| c.iter().map(|p| v(*p)).collect())
                .collect();
            out.push(Copper {
                part: Part::Pour { pour: pi, piece: k },
                net: Some(pour.net.clone()).filter(|n| !n.is_empty()),
                layers: layer_bit(pour.layer),
                shape: Shape::Region(contours),
            });
        }
    }
    out
}

/// Nets of the copper on `layers` that touches `p`, and whether any
/// copper there touches it at all (copper on no net included).
pub fn nets_at(board: &Board, p: Point, layers: u64) -> (BTreeSet<String>, bool) {
    let dot = Shape::Capsule {
        a: v(p),
        b: v(p),
        r: 0.0,
    };
    let mut nets = BTreeSet::new();
    let mut touched = false;
    for c in copper(board) {
        if c.layers & layers != 0 && gap(&c.shape, &dot).0 <= 0.0 {
            touched = true;
            if let Some(n) = c.net {
                nets.insert(n);
            }
        }
    }
    (nets, touched)
}

/// A readable name: `R1.2`, `trace#3`, `via#0`.
pub fn describe(board: &Board, part: Part) -> String {
    match part {
        Part::Pad { placement, pad } => board
            .placements
            .get(placement)
            .and_then(|p| {
                let name = &p.footprint.pads.get(pad)?.name;
                Some(format!("{}.{name}", p.reference))
            })
            .unwrap_or_else(|| "pad".into()),
        Part::Trace { trace, .. } => format!("trace#{trace}"),
        Part::Via(i) => format!("via#{i}"),
        Part::Pour { pour, .. } => format!("pour#{pour}"),
    }
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}

fn lerp(a: Vec2, b: Vec2, t: f64) -> Vec2 {
    Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn dist(a: Vec2, b: Vec2) -> f64 {
    sub(a, b).length()
}

/// Closest point of segment `a`-`b` to `p`.
fn project(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = sub(b, a);
    let len2 = ab.dot(ab);
    if len2 <= 0.0 {
        return a;
    }
    lerp(a, b, (sub(p, a).dot(ab) / len2).clamp(0.0, 1.0))
}

fn cross(o: Vec2, a: Vec2, b: Vec2) -> f64 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// Where two segments cross, if they do (touching counts).
fn crossing(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2) -> Option<Vec2> {
    let d1 = cross(b0, b1, a0);
    let d2 = cross(b0, b1, a1);
    let d3 = cross(a0, a1, b0);
    let d4 = cross(a0, a1, b1);
    let opposite = |x: f64, y: f64| (x > 0.0 && y < 0.0) || (x < 0.0 && y > 0.0);
    if opposite(d1, d2) && opposite(d3, d4) {
        let t = d1 / (d1 - d2);
        return Some(lerp(a0, a1, t));
    }
    None
}

/// Closest points of two segments.
fn seg_seg(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2) -> (f64, Vec2, Vec2) {
    if let Some(x) = crossing(a0, a1, b0, b1) {
        return (0.0, x, x);
    }
    let candidates = [
        (a0, project(a0, b0, b1)),
        (a1, project(a1, b0, b1)),
        (project(b0, a0, a1), b0),
        (project(b1, a0, a1), b1),
    ];
    candidates
        .iter()
        .map(|&(p, q)| (dist(p, q), p, q))
        .fold(
            (f64::INFINITY, a0, b0),
            |best, c| if c.0 < best.0 { c } else { best },
        )
}

fn inside(poly: &[Vec2], p: Vec2) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0f64;
    for (i, a) in poly.iter().enumerate() {
        let Some(b) = poly.get((i + 1) % n) else {
            continue;
        };
        let c = cross(*a, *b, p);
        if c != 0.0 {
            if sign != 0.0 && c.signum() != sign {
                return false;
            }
            sign = c.signum();
        }
    }
    true
}

fn edges(poly: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    let n = poly.len();
    poly.iter()
        .enumerate()
        .filter_map(move |(i, a)| Some((*a, *poly.get((i + 1) % n)?)))
}

/// Whether `p` lies inside a region (even-odd over all its contours).
fn in_region(contours: &[Vec<Vec2>], p: Vec2) -> bool {
    let mut odd = false;
    for c in contours {
        for (a, b) in edges(c) {
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// Whether point `p` lies in the core of `s` (segment, polygon or region).
fn in_core(s: &Shape, p: Vec2) -> bool {
    match s {
        Shape::Capsule { .. } => false,
        Shape::Poly(q) => inside(q, p),
        Shape::Region(c) => in_region(c, p),
    }
}

/// Closest points between a region's edges and another shape's core.
fn region_core(contours: &[Vec<Vec2>], other: &Shape) -> (f64, Vec2, Vec2) {
    let anchor = other.anchor();
    if in_region(contours, anchor) {
        return (0.0, anchor, anchor);
    }
    let own = contours
        .first()
        .and_then(|c| c.first())
        .copied()
        .unwrap_or_default();
    if in_core(other, own) {
        return (0.0, own, own);
    }
    let mut best = (f64::INFINITY, own, anchor);
    for c in contours {
        for (e0, e1) in edges(c) {
            let edge = Shape::Capsule {
                a: e0,
                b: e1,
                r: 0.0,
            };
            let (bx0, by0, bx1, by1) = other.bbox();
            // An edge farther than the best so far from the other's box
            // cannot be closer.
            let dx = (e0.x.min(e1.x) - bx1).max(bx0 - e0.x.max(e1.x)).max(0.0);
            let dy = (e0.y.min(e1.y) - by1).max(by0 - e0.y.max(e1.y)).max(0.0);
            if dx.hypot(dy) > best.0 {
                continue;
            }
            let c = core(&edge, other);
            if c.0 < best.0 {
                best = c;
            }
        }
    }
    best
}

/// Closest points of the cores (segments or polygon areas).
fn core(a: &Shape, b: &Shape) -> (f64, Vec2, Vec2) {
    match (a, b) {
        (Shape::Region(c), other) => region_core(c, other),
        (other, Shape::Region(c)) => {
            let (d, p, q) = region_core(c, other);
            (d, q, p)
        }
        (Shape::Capsule { a: a0, b: a1, .. }, Shape::Capsule { a: b0, b: b1, .. }) => {
            seg_seg(*a0, *a1, *b0, *b1)
        }
        (Shape::Capsule { a: s0, b: s1, .. }, Shape::Poly(p)) => {
            for s in [*s0, *s1] {
                if inside(p, s) {
                    return (0.0, s, s);
                }
            }
            edges(p).map(|(e0, e1)| seg_seg(*s0, *s1, e0, e1)).fold(
                (f64::INFINITY, *s0, *s0),
                |best, c| {
                    if c.0 < best.0 { c } else { best }
                },
            )
        }
        (Shape::Poly(_), Shape::Capsule { .. }) => {
            let (d, p, q) = core(b, a);
            (d, q, p)
        }
        (Shape::Poly(p), Shape::Poly(q)) => {
            for x in p {
                if inside(q, *x) {
                    return (0.0, *x, *x);
                }
            }
            for x in q {
                if inside(p, *x) {
                    return (0.0, *x, *x);
                }
            }
            let mut best = (f64::INFINITY, Vec2::default(), Vec2::default());
            for (a0, a1) in edges(p) {
                for (b0, b1) in edges(q) {
                    let c = seg_seg(a0, a1, b0, b1);
                    if c.0 < best.0 {
                        best = c;
                    }
                }
            }
            best
        }
    }
}

/// Gap between two shapes (negative or zero when they touch) and the point
/// half way between their closest points.
pub fn gap(a: &Shape, b: &Shape) -> (f64, Vec2) {
    let (d, p, q) = core(a, b);
    (d - a.radius() - b.radius(), lerp(p, q, 0.5))
}

/// Gap between a shape and a line segment (a board edge).
pub fn gap_to_segment(a: &Shape, e0: Vec2, e1: Vec2) -> (f64, Vec2) {
    gap(
        a,
        &Shape::Capsule {
            a: e0,
            b: e1,
            r: 0.0,
        },
    )
}

/// Pairs of items whose bounding boxes, grown by `margin`, overlap and
/// that share a layer: a sweep along x.
pub fn near_pairs(items: &[Copper], margin: f64) -> Vec<(usize, usize)> {
    let boxes: Vec<(f64, f64, f64, f64)> = items.iter().map(|c| c.shape.bbox()).collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&i, &j| {
        let (a, b) = (boxes.get(i), boxes.get(j));
        a.map(|x| x.0)
            .partial_cmp(&b.map(|x| x.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(i.cmp(&j))
    });
    let mut out = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        let (Some(bi), Some(ci)) = (boxes.get(i), items.get(i)) else {
            continue;
        };
        for &j in order.iter().skip(k + 1) {
            let (Some(bj), Some(cj)) = (boxes.get(j), items.get(j)) else {
                continue;
            };
            if bj.0 > bi.2 + margin {
                break;
            }
            if ci.layers & cj.layers != 0 && bj.1 <= bi.3 + margin && bi.1 <= bj.3 + margin {
                out.push((i.min(j), i.max(j)));
            }
        }
    }
    out.sort_unstable();
    out
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while let Some(&p) = parent.get(x) {
        if p == x {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(x) {
            *slot = gp;
        }
        x = p;
    }
    x
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    let (lo, hi) = (ra.min(rb), ra.max(rb));
    if let Some(slot) = parent.get_mut(hi) {
        *slot = lo;
    }
}

/// Which items are joined by copper: the smallest item index of each
/// item's group. Copper that touches on a shared layer is joined, and so
/// are pads of one part with the same name (joined inside the part).
pub fn connectivity(board: &Board, items: &[Copper]) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..items.len()).collect();
    for (i, j) in near_pairs(items, 0.0) {
        let (Some(a), Some(b)) = (items.get(i), items.get(j)) else {
            continue;
        };
        if gap(&a.shape, &b.shape).0 <= 0.0 {
            union(&mut parent, i, j);
        }
    }
    let mut same_pad: BTreeMap<(usize, &str), usize> = BTreeMap::new();
    for (i, c) in items.iter().enumerate() {
        if let Part::Pad { placement, pad } = c.part
            && let Some(name) = board
                .placements
                .get(placement)
                .and_then(|p| p.footprint.pads.get(pad))
                .map(|p| p.name.as_str())
        {
            match same_pad.get(&(placement, name)) {
                Some(&first) => union(&mut parent, first, i),
                None => {
                    same_pad.insert((placement, name), i);
                }
            }
        }
    }
    (0..items.len()).map(|i| find(&mut parent, i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_math::units::Nm;

    fn p(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn gaps_between_shapes() {
        let a = Shape::Capsule {
            a: p(0.0, 0.0),
            b: p(10.0, 0.0),
            r: 1.0,
        };
        let b = Shape::Capsule {
            a: p(0.0, 5.0),
            b: p(10.0, 5.0),
            r: 1.0,
        };
        assert!((gap(&a, &b).0 - 3.0).abs() < 1e-9);
        let sq = pad_shape(
            Point::new(Nm(20), Nm(0)),
            &PadShape::Rect { w: Nm(4), h: Nm(4) },
        );
        // Capsule end at x = 11, square from x = 18: gap 7.
        let (g, at) = gap(&a, &sq);
        assert!((g - 7.0).abs() < 1e-9, "{g}");
        assert!((at.x - 14.0).abs() < 1e-9);
        let inside = Shape::Capsule {
            a: p(20.0, 0.0),
            b: p(30.0, 0.0),
            r: 0.5,
        };
        assert!(gap(&inside, &sq).0 < 0.0);
        let crossing = Shape::Capsule {
            a: p(5.0, -5.0),
            b: p(5.0, 5.0),
            r: 0.1,
        };
        assert!(gap(&a, &crossing).0 < 0.0);
        let oval = pad_shape(
            Point::new(Nm(0), Nm(10)),
            &PadShape::Oval { w: Nm(2), h: Nm(6) },
        );
        // Oval reaches down to y = 7; capsule b reaches y = 6.
        assert!((gap(&b, &oval).0 - 1.0).abs() < 1e-9);
        assert!((gap_to_segment(&a, p(-5.0, 4.0), p(5.0, 4.0)).0 - 3.0).abs() < 1e-9);
    }
}
