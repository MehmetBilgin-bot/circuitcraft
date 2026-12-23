//! Ratsnest: the connections still to be made on a board, one minimum
//! spanning tree of straight lines per net between its pads. Pads that
//! copper already joins (traces, vias, or inside the part) need no line.
//! Distances are exact (squared, on integers); ties go to the earlier pad,
//! so the result is deterministic.

use crate::board::{Board, PlacedPad};
use crate::copper::{connectivity, copper};
use cc_math::geom::Point;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One connection to make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Airwire {
    pub net: String,
    /// `(reference, pad)` at each end.
    pub from: (String, String),
    pub to: (String, String),
    pub a: Point,
    pub b: Point,
}

impl Airwire {
    /// Straight length in nanometres.
    pub fn length(&self) -> f64 {
        dist2(self.a, self.b).sqrt()
    }
}

fn dist2(a: Point, b: Point) -> f64 {
    let dx = (i128::from(a.x.0) - i128::from(b.x.0)) as f64;
    let dy = (i128::from(a.y.0) - i128::from(b.y.0)) as f64;
    dx * dx + dy * dy
}

fn exact2(a: Point, b: Point) -> i128 {
    let dx = i128::from(a.x.0) - i128::from(b.x.0);
    let dy = i128::from(a.y.0) - i128::from(b.y.0);
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

/// The ratsnest of every net with two or more pads, nets in name order.
pub fn ratsnest(board: &Board) -> Vec<Airwire> {
    let items = copper(board);
    let groups = connectivity(board, &items);
    let mut nets: BTreeMap<String, Vec<(PlacedPad, usize)>> = BTreeMap::new();
    // Pads come first in `copper`, in placement and pad order.
    let pads = board.placements.iter().flat_map(|p| p.pads());
    for (pad, group) in pads.zip(groups) {
        if let Some(net) = pad.net.clone() {
            nets.entry(net).or_default().push((pad, group));
        }
    }
    let mut out = Vec::new();
    for (net, pads) in &nets {
        spanning_tree(net, pads, &mut out);
    }
    out
}

/// Prim's algorithm, O(n²) per net.
fn spanning_tree(net: &str, pads: &[(PlacedPad, usize)], out: &mut Vec<Airwire>) {
    let n = pads.len();
    if n < 2 {
        return;
    }
    let joined = |a: &(PlacedPad, usize), b: &(PlacedPad, usize)| a.1 == b.1;
    let mut in_tree = vec![false; n];
    // Best distance to the tree and the tree pad it comes from.
    let mut best: Vec<(i128, usize)> = vec![(i128::MAX, 0); n];
    if let Some(slot) = in_tree.first_mut() {
        *slot = true;
    }
    let first = pads.first();
    for (j, p) in pads.iter().enumerate() {
        if let (Some(slot), Some(f)) = (best.get_mut(j), first) {
            *slot = (
                if joined(f, p) {
                    0
                } else {
                    exact2(f.0.at, p.0.at)
                },
                0,
            );
        }
    }
    for _ in 1..n {
        let mut pick: Option<(usize, i128, usize)> = None;
        for (j, &(d, from)) in best.iter().enumerate() {
            if in_tree.get(j).copied().unwrap_or(true) {
                continue;
            }
            if pick.is_none_or(|(_, bd, _)| d < bd) {
                pick = Some((j, d, from));
            }
        }
        let Some((j, d, from)) = pick else {
            break;
        };
        if let Some(slot) = in_tree.get_mut(j) {
            *slot = true;
        }
        let (Some(pj), Some(pf)) = (pads.get(j), pads.get(from)) else {
            continue;
        };
        if d > 0 || !joined(pj, pf) {
            out.push(Airwire {
                net: net.to_owned(),
                from: (pf.0.reference.clone(), pf.0.name.clone()),
                to: (pj.0.reference.clone(), pj.0.name.clone()),
                a: pf.0.at,
                b: pj.0.at,
            });
        }
        for (k, p) in pads.iter().enumerate() {
            if in_tree.get(k).copied().unwrap_or(true) {
                continue;
            }
            let dk = if joined(pj, p) {
                0
            } else {
                exact2(pj.0.at, p.0.at)
            };
            if let Some(slot) = best.get_mut(k)
                && dk < slot.0
            {
                *slot = (dk, j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Placement;
    use crate::footprint::by_name;
    use crate::stackup::Layer;
    use cc_math::units::Nm;

    fn part(r: &str, fp: &str, x_mm: i64, nets: &[(&str, &str)]) -> Placement {
        Placement {
            reference: r.into(),
            footprint: by_name(fp).unwrap(),
            at: Point::new(Nm(x_mm * 1_000_000), Nm(0)),
            layer: Layer::TopCopper,
            rotation: 0,
            value: String::new(),
            nets: nets
                .iter()
                .map(|(p, n)| ((*p).to_owned(), (*n).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn one_tree_per_net_and_none_inside_a_part() {
        let board = Board {
            placements: vec![
                part("R1", "AXIAL-10.16", 0, &[("1", "a"), ("2", "b")]),
                part("R2", "AXIAL-10.16", 20, &[("1", "b"), ("2", "c")]),
                part("R3", "AXIAL-10.16", 40, &[("1", "b"), ("2", "a")]),
                part("S1", "TACT-6X6", 60, &[("1", "c"), ("2", "d")]),
            ],
            ..Board::default()
        };
        let wires = ratsnest(&board);
        let count = |net: &str| wires.iter().filter(|w| w.net == net).count();
        assert_eq!(count("a"), 1);
        assert_eq!(count("b"), 2);
        // c: R2.2 to the nearer pad 1 of S1 only; the two pads 1 are
        // joined inside the switch.
        assert_eq!(count("c"), 1);
        assert_eq!(count("d"), 0);
        let b: Vec<_> = wires.iter().filter(|w| w.net == "b").collect();
        // R1.2 → R2.1 (5 + 15 = 10.16 mm apart) and R2.1 → R3.1.
        assert_eq!(b[0].from, ("R1".into(), "2".into()));
        assert_eq!(b[0].to, ("R2".into(), "1".into()));
        assert!((b[0].length() - 9_840_000.0).abs() < 1.0);
        assert_eq!(ratsnest(&board), wires);
        // A trace from R1.1 to R3.2 makes net a: no line left.
        let mut routed = board.clone();
        routed.traces.push(crate::board::Trace {
            net: "a".into(),
            layer: Layer::BottomCopper,
            width: Nm(400_000),
            points: vec![
                Point::new(Nm(-5_080_000), Nm(0)),
                Point::new(Nm(-5_080_000), Nm(-5_000_000)),
                Point::new(Nm(45_080_000), Nm(-5_000_000)),
                Point::new(Nm(45_080_000), Nm(0)),
            ],
        });
        let left = ratsnest(&routed);
        assert_eq!(left.iter().filter(|w| w.net == "a").count(), 0);
        assert_eq!(left.len(), wires.len() - 1);
    }
}
