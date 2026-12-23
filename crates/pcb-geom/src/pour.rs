//! Copper pours: an area of one net (a ground plane, say) filled with
//! copper everywhere except where it must keep clear of other nets and
//! the board edge. Pads of the pour's net sit in a clearance ring and join
//! the fill through four spokes (thermal relief), so they can be soldered.
//! Pieces of fill that touch no copper of the net, or are too small to
//! make, are left out.
//!
//! Round shapes are replaced by polygons drawn around them (never inside),
//! so every gap the fill keeps is at least the clearance asked for.
//! Polygon arithmetic is done on whole nanometres by `i_overlay`.

use crate::board::{Board, PourPiece};
use crate::copper::{Copper, Part, Shape, copper, gap, layer_bit};
use cc_math::geom::{Point, Vec2};
use cc_math::units::Nm;
use i_float::int::point::IntPoint;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;

type P = IntPoint<i64>;
type Contour = Vec<P>;

/// Added to every clearance so that rounding the polygon arithmetic to
/// whole nanometres never eats into it.
const MARGIN: f64 = 100.0;
/// Most a polygon side may stand off the circle it replaces (5 µm).
const ARC_TOLERANCE: f64 = 5_000.0;
/// Pieces smaller than this are left out: 0.25 mm² in nm².
const MIN_PIECE_AREA: i128 = 250_000_000_000;

/// Number of sides of a polygon around a circle of radius `r`: a
/// multiple of four, 8 to 64, standing off the circle by at most
/// [`ARC_TOLERANCE`].
fn sides(r: f64) -> usize {
    if r <= ARC_TOLERANCE {
        return 8;
    }
    let half = (1.0 - ARC_TOLERANCE / r).clamp(-1.0, 1.0).acos();
    let n = (std::f64::consts::PI / half.max(1e-6)).ceil() as usize;
    (n.div_ceil(4) * 4).clamp(8, 64)
}

/// Vertices of a regular polygon around the circle (`c`, `r`).
fn ngon(c: Vec2, r: f64) -> Vec<(i64, i64)> {
    let n = sides(r);
    let step = std::f64::consts::TAU / n as f64;
    // Corners far enough out that every side stays outside the circle,
    // with a nanometre to spare for rounding.
    let big = r / (step / 2.0).cos() + 1.0;
    (0..n)
        .map(|k| {
            let a = step * (k as f64 + 0.5);
            (
                (c.x + big * a.cos()).round() as i64,
                (c.y + big * a.sin()).round() as i64,
            )
        })
        .collect()
}

fn cross(o: (i64, i64), a: (i64, i64), b: (i64, i64)) -> i128 {
    i128::from(a.0 - o.0) * i128::from(b.1 - o.1) - i128::from(a.1 - o.1) * i128::from(b.0 - o.0)
}

/// Counter-clockwise convex hull (monotone chain).
fn hull(mut pts: Vec<(i64, i64)>) -> Contour {
    pts.sort_unstable();
    pts.dedup();
    if pts.len() < 3 {
        return pts.into_iter().map(|(x, y)| P::new(x, y)).collect();
    }
    let mut lower: Vec<(i64, i64)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2
            && let (Some(&a), Some(&b)) = (lower.get(lower.len() - 2), lower.last())
            && cross(a, b, p) <= 0
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(i64, i64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && let (Some(&a), Some(&b)) = (upper.get(upper.len() - 2), upper.last())
            && cross(a, b, p) <= 0
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower
        .into_iter()
        .chain(upper)
        .map(|(x, y)| P::new(x, y))
        .collect()
}

/// Twice the signed area of a contour (positive counter-clockwise).
fn area2(c: &[P]) -> i128 {
    let n = c.len();
    (0..n)
        .filter_map(|i| {
            let a = c.get(i)?;
            let b = c.get((i + 1) % n)?;
            Some(i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y))
        })
        .sum()
}

/// The contour turned the given way round.
fn oriented(mut c: Contour, ccw: bool) -> Contour {
    if (area2(&c) > 0) != ccw {
        c.reverse();
    }
    c
}

fn to_int(v: Vec2) -> (i64, i64) {
    (v.x.round() as i64, v.y.round() as i64)
}

/// A shape grown by `by` nanometres, as contours (solid ones
/// counter-clockwise, holes clockwise).
fn inflate(shape: &Shape, by: f64) -> Vec<Contour> {
    match shape {
        Shape::Capsule { a, b, r } => {
            let mut pts = ngon(*a, r + by);
            pts.extend(ngon(*b, r + by));
            vec![hull(pts)]
        }
        Shape::Poly(corners) => {
            let pts: Vec<(i64, i64)> = if by > 0.0 {
                corners.iter().flat_map(|c| ngon(*c, by)).collect()
            } else {
                corners.iter().map(|c| to_int(*c)).collect()
            };
            vec![hull(pts)]
        }
        Shape::Region(contours) => {
            let mut out: Vec<Contour> = Vec::new();
            for (k, c) in contours.iter().enumerate() {
                let ring: Contour = c
                    .iter()
                    .map(|p| {
                        let (x, y) = to_int(*p);
                        P::new(x, y)
                    })
                    .collect();
                out.push(oriented(ring, k == 0));
                let n = c.len();
                for (i, a) in c.iter().enumerate() {
                    if let Some(b) = c.get((i + 1) % n) {
                        let mut pts = ngon(*a, by);
                        pts.extend(ngon(*b, by));
                        out.push(hull(pts));
                    }
                }
            }
            out
        }
    }
}

fn boolean(subj: &[Contour], clip: &[Contour], rule: OverlayRule) -> Vec<Vec<Contour>> {
    if subj.is_empty() {
        return Vec::new();
    }
    Overlay::from_subj_and_clip(subj, clip).overlay(rule, FillRule::NonZero)
}

fn flatten(shapes: Vec<Vec<Contour>>) -> Vec<Contour> {
    shapes
        .into_iter()
        .flat_map(|s| s.into_iter().enumerate().map(|(k, c)| oriented(c, k == 0)))
        .collect()
}

fn polygon(points: &[Point]) -> Contour {
    let c: Contour = points.iter().map(|p| P::new(p.x.0, p.y.0)).collect();
    oriented(c, true)
}

fn to_points(c: &[P]) -> Vec<Point> {
    c.iter().map(|p| Point::new(Nm(p.x), Nm(p.y))).collect()
}

/// Axis-aligned rectangle from `(x0, y0)` to `(x1, y1)`.
fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    let (a, b) = (to_int(Vec2::new(x0, y0)), to_int(Vec2::new(x1, y1)));
    vec![
        P::new(a.0, a.1),
        P::new(b.0, a.1),
        P::new(b.0, b.1),
        P::new(a.0, b.1),
    ]
}

/// Fill of pour `index`, given the board's other copper (the fills of
/// earlier pours included).
fn fill_one(board: &Board, items: &[Copper], index: usize) -> Vec<PourPiece> {
    let Some(pour) = board.pours.get(index) else {
        return Vec::new();
    };
    let bit = layer_bit(pour.layer);
    let area_points = if pour.outline.len() >= 3 {
        &pour.outline
    } else {
        &board.outline
    };
    if area_points.len() < 3 {
        return Vec::new();
    }
    let mut area = vec![polygon(area_points)];
    if board.outline.len() >= 3 && pour.outline.len() >= 3 {
        area = flatten(boolean(
            &area,
            &[polygon(&board.outline)],
            OverlayRule::Intersect,
        ));
    }
    let clearance = pour.clearance.0.max(board.rules.min_clearance.0) as f64 + MARGIN;
    let mut obstacles: Vec<Contour> = Vec::new();
    if board.outline.len() >= 3 {
        let edge = board.rules.edge_clearance.0 as f64 + MARGIN;
        let n = board.outline.len();
        for (k, a) in board.outline.iter().enumerate() {
            if let Some(b) = board.outline.get((k + 1) % n) {
                let mut pts = ngon(a.to_f64(), edge);
                pts.extend(ngon(b.to_f64(), edge));
                obstacles.push(hull(pts));
            }
        }
    }
    let own = |c: &Copper| c.net.as_deref() == Some(pour.net.as_str());
    for c in items {
        if c.layers & bit == 0 || own(c) {
            continue;
        }
        obstacles.extend(inflate(&c.shape, clearance));
    }
    let allowed = flatten(boolean(&area, &obstacles, OverlayRule::Difference));
    // Thermal relief: a ring of clearance around each of the net's pads,
    // bridged by four spokes as wide as the board's traces.
    let spoke = board.routing.width.0.max(board.rules.min_trace_width.0) as f64;
    let mut rings: Vec<Contour> = Vec::new();
    let mut spokes: Vec<Contour> = Vec::new();
    for c in items {
        if c.layers & bit == 0 || !own(c) {
            continue;
        }
        let Part::Pad { placement, pad } = c.part else {
            continue;
        };
        let Some(p) = board
            .placements
            .get(placement)
            .and_then(|q| q.pads().into_iter().nth(pad))
        else {
            continue;
        };
        rings.extend(inflate(&c.shape, clearance));
        let (w, h) = p.shape.size();
        let at = p.at.to_f64();
        let (hx, hy) = (w.0 as f64 / 2.0, h.0 as f64 / 2.0);
        let reach_x = hx + clearance + spoke;
        let reach_y = hy + clearance + spoke;
        let s = spoke / 2.0;
        spokes.push(rect(at.x, at.y - s, at.x + reach_x, at.y + s));
        spokes.push(rect(at.x - reach_x, at.y - s, at.x, at.y + s));
        spokes.push(rect(at.x - s, at.y, at.x + s, at.y + reach_y));
        spokes.push(rect(at.x - s, at.y - reach_y, at.x + s, at.y));
    }
    let relieved = flatten(boolean(&allowed, &rings, OverlayRule::Difference));
    let bridges = flatten(boolean(&spokes, &allowed, OverlayRule::Intersect));
    let shapes = if bridges.is_empty() {
        boolean(&relieved, &[], OverlayRule::Subject)
    } else {
        boolean(&relieved, &bridges, OverlayRule::Union)
    };
    let own_items: Vec<&Copper> = items
        .iter()
        .filter(|c| c.layers & bit != 0 && own(c))
        .collect();
    shapes
        .into_iter()
        .filter_map(|s| {
            let mut contours = s.into_iter();
            let outer = oriented(contours.next()?, true);
            let holes: Vec<Contour> = contours.map(|c| oriented(c, false)).collect();
            let area: i128 = area2(&outer) + holes.iter().map(|h| area2(h)).sum::<i128>();
            if area / 2 < MIN_PIECE_AREA {
                return None;
            }
            let piece = PourPiece {
                outline: to_points(&outer),
                holes: holes.iter().map(|h| to_points(h)).collect(),
            };
            let region = Shape::Region(
                std::iter::once(&piece.outline)
                    .chain(&piece.holes)
                    .map(|c| c.iter().map(|p| p.to_f64()).collect())
                    .collect(),
            );
            own_items
                .iter()
                .any(|c| gap(&c.shape, &region).0 <= 0.0)
                .then_some(piece)
        })
        .collect()
}

/// Fills every pour again for the board as it is, in order: a later pour
/// keeps clear of the fill of earlier ones.
pub fn fill_pours(board: &mut Board) {
    for pour in &mut board.pours {
        pour.fill.clear();
    }
    for k in 0..board.pours.len() {
        let items: Vec<Copper> = copper(board)
            .into_iter()
            .filter(|c| !matches!(c.part, Part::Pour { pour, .. } if pour >= k))
            .collect();
        let fill = fill_one(board, &items, k);
        if let Some(p) = board.pours.get_mut(k) {
            p.fill = fill;
        }
    }
}

/// Area of a pour's fill in mm².
pub fn fill_area_mm2(pieces: &[PourPiece]) -> f64 {
    let a2: i128 = pieces
        .iter()
        .map(|p| {
            let c =
                |pts: &[Point]| -> Contour { pts.iter().map(|q| P::new(q.x.0, q.y.0)).collect() };
            area2(&c(&p.outline)).abs() - p.holes.iter().map(|h| area2(&c(h)).abs()).sum::<i128>()
        })
        .sum();
    a2 as f64 / 2.0 / 1e12
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{CopperPour, Placement, Trace};
    use crate::drc::{DrcRules, run_drc};
    use crate::footprint::by_name;
    use crate::ratsnest::ratsnest;
    use crate::stackup::Layer;
    use std::collections::BTreeMap;

    fn part(r: &str, fp: &str, x: i64, y: i64, nets: &[(&str, &str)]) -> Placement {
        Placement {
            reference: r.into(),
            footprint: by_name(fp).unwrap(),
            at: Point::new(Nm(x * 1_000_000), Nm(y * 1_000_000)),
            layer: Layer::TopCopper,
            rotation: 0,
            value: String::new(),
            nets: nets
                .iter()
                .map(|(p, n)| ((*p).to_owned(), (*n).to_owned()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn board() -> Board {
        Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(40_000_000), Nm(30_000_000)),
            ),
            placements: vec![
                part("R1", "AXIAL-10.16", 10, 10, &[("1", "gnd"), ("2", "a")]),
                part("R2", "AXIAL-10.16", 25, 20, &[("1", "a"), ("2", "gnd")]),
            ],
            pours: vec![CopperPour {
                net: "gnd".into(),
                layer: Layer::BottomCopper,
                outline: Vec::new(),
                clearance: Nm(300_000),
                fill: Vec::new(),
            }],
            ..Board::default()
        }
    }

    #[test]
    fn polygons_stand_outside_their_circles() {
        for r in [10_000.0, 400_000.0, 2_000_000.0] {
            let pts = ngon(Vec2::new(0.0, 0.0), r);
            assert_eq!(pts.len() % 4, 0);
            let n = pts.len();
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                let (ax, ay, bx, by) = (a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
                // Distance from the centre to the side's line.
                let d = (ax * by - bx * ay).abs() / (bx - ax).hypot(by - ay);
                assert!(d >= r && d <= r + ARC_TOLERANCE + 2.0, "{r}: {d}");
            }
        }
        assert!(area2(&hull(ngon(Vec2::new(5.0, 5.0), 1e6))) > 0);
    }

    #[test]
    fn a_ground_pour_joins_its_pads_and_keeps_clear() {
        let mut b = board();
        assert_eq!(ratsnest(&b).len(), 2);
        fill_pours(&mut b);
        let fill = &b.pours[0].fill;
        assert_eq!(fill.len(), 1, "{fill:?}");
        // Two pads of net a cut holes; the spokes split each gnd pad's
        // relief ring into four.
        assert_eq!(fill[0].holes.len(), 2 + 2 * 4);
        let area = fill_area_mm2(fill);
        assert!((1_000.0..1_200.0).contains(&area), "{area}");
        // The gnd airwire is gone, net a's stays; no rule is broken.
        let wires = ratsnest(&b);
        assert_eq!(wires.len(), 1);
        assert_eq!(wires[0].net, "a");
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
        // Same board, same fill.
        let mut again = b.clone();
        fill_pours(&mut again);
        assert_eq!(again, b);
    }

    #[test]
    fn a_trace_across_the_board_splits_the_pour() {
        let mut b = board();
        b.traces.push(Trace {
            net: "a".into(),
            layer: Layer::BottomCopper,
            width: Nm(500_000),
            points: vec![
                Point::new(Nm(0), Nm(15_000_000)),
                Point::new(Nm(40_000_000), Nm(15_000_000)),
            ],
        });
        fill_pours(&mut b);
        // Two halves, each with a gnd pad.
        assert_eq!(b.pours[0].fill.len(), 2);
        let found = run_drc(&b, &DrcRules::default());
        assert!(
            found.iter().all(|v| v.rule == "edge_clearance"),
            "{found:?}"
        );
        // The halves are not joined to each other through copper.
        assert!(ratsnest(&b).iter().any(|w| w.net == "gnd"));
    }

    #[test]
    fn islands_without_the_net_are_left_out() {
        let mut b = board();
        // A ring of net a around an empty spot cuts out an island.
        let ring = vec![
            Point::new(Nm(30_000_000), Nm(4_000_000)),
            Point::new(Nm(37_000_000), Nm(4_000_000)),
            Point::new(Nm(37_000_000), Nm(11_000_000)),
            Point::new(Nm(30_000_000), Nm(11_000_000)),
            Point::new(Nm(30_000_000), Nm(4_000_000)),
        ];
        b.traces.push(Trace {
            net: "a".into(),
            layer: Layer::BottomCopper,
            width: Nm(500_000),
            points: ring,
        });
        fill_pours(&mut b);
        assert_eq!(b.pours[0].fill.len(), 1);
        // A pour on the other layer leaves this one alone.
        b.pours[0].layer = Layer::TopCopper;
        fill_pours(&mut b);
        assert_eq!(b.pours[0].fill.len(), 1);
        assert_eq!(b.pours[0].fill[0].holes.len(), 10);
    }
}
