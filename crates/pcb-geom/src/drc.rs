//! Design rule checks on exact board geometry: placement (courtyards,
//! parts off the board), copper clearance and shorts between different
//! nets on every copper layer, copper near or past the board edge, trace
//! width and annular rings.

use crate::board::{Board, polygon_contains, polygon_contains_rect, rects_overlap};
use crate::copper::{Part, copper, describe, gap, gap_to_segment, near_pairs};
use cc_math::geom::{Point, Vec2};
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Every rule a [`Violation`] can name.
pub const RULES: [&str; 7] = [
    "short",
    "clearance",
    "edge_clearance",
    "annular_ring",
    "min_trace_width",
    "courtyard_overlap",
    "outside_board",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrcRules {
    pub min_clearance: Nm,
    pub min_trace_width: Nm,
    /// Space between copper and the board edge.
    #[serde(default = "default_edge")]
    pub edge_clearance: Nm,
    /// Copper left around a hole, on each side.
    #[serde(default = "default_annular")]
    pub min_annular_ring: Nm,
}

fn default_edge() -> Nm {
    Nm(300_000)
}

fn default_annular() -> Nm {
    Nm(150_000)
}

impl Default for DrcRules {
    fn default() -> Self {
        Self {
            min_clearance: Nm(150_000),
            min_trace_width: Nm(150_000),
            edge_clearance: default_edge(),
            min_annular_ring: default_annular(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Violation {
    pub rule: String,
    pub message: String,
    pub items: Vec<String>,
    /// Where on the board (for a marker).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Point>,
}

fn point(v: Vec2) -> Point {
    let clamp = |x: f64| x.round().clamp(-9.0e18, 9.0e18) as i64;
    Point::new(Nm(clamp(v.x)), Nm(clamp(v.y)))
}

fn mm(v: f64) -> f64 {
    (v / 1e3).round() / 1e3
}

/// Every check, placement first.
pub fn run_drc(board: &Board, rules: &DrcRules) -> Vec<Violation> {
    let mut out = placement_checks(board);
    let off_board: BTreeSet<String> = out
        .iter()
        .filter(|v| v.rule == "outside_board")
        .flat_map(|v| v.items.clone())
        .collect();
    for (i, t) in board.traces.iter().enumerate() {
        if t.width < rules.min_trace_width {
            out.push(Violation {
                rule: "min_trace_width".into(),
                message: format!(
                    "trace width {:.3} mm < {:.3} mm",
                    t.width.to_mm(),
                    rules.min_trace_width.to_mm()
                ),
                items: vec![format!("trace#{i}")],
                at: t.points.first().copied(),
            });
        }
    }
    annular_rings(board, rules, &mut out);
    copper_checks(board, rules, &off_board, &mut out);
    out
}

fn annular_rings(board: &Board, rules: &DrcRules, out: &mut Vec<Violation>) {
    let need = rules.min_annular_ring.0 as f64;
    let mut flag = |what: String, ring: f64, at: Point| {
        out.push(Violation {
            rule: "annular_ring".into(),
            message: format!(
                "{what}: {:.3} mm of copper around the hole < {:.3} mm",
                mm(ring),
                mm(need)
            ),
            items: vec![what],
            at: Some(at),
        });
    };
    for (i, v) in board.vias.iter().enumerate() {
        let ring = (v.diameter.0 - v.drill.0) as f64 / 2.0;
        if ring < need {
            flag(format!("via#{i}"), ring, v.at);
        }
    }
    for p in &board.placements {
        for pad in p.pads() {
            if let Some(d) = pad.drill {
                let (w, h) = pad.shape.size();
                let ring = (w.0.min(h.0) - d.0) as f64 / 2.0;
                if ring < need {
                    flag(format!("{}.{}", pad.reference, pad.name), ring, pad.at);
                }
            }
        }
    }
}

fn copper_checks(
    board: &Board,
    rules: &DrcRules,
    off_board: &BTreeSet<String>,
    out: &mut Vec<Violation>,
) {
    let items = copper(board);
    let need = rules.min_clearance.0 as f64;
    // Pads of one part with the same name are one pin.
    let pin = |part: Part| match part {
        Part::Pad { placement, pad } => board
            .placements
            .get(placement)
            .and_then(|p| Some((placement, p.footprint.pads.get(pad)?.name.clone()))),
        _ => None,
    };
    let mut seen: BTreeSet<(String, String, &str)> = BTreeSet::new();
    for (i, j) in near_pairs(&items, need) {
        let (Some(a), Some(b)) = (items.get(i), items.get(j)) else {
            continue;
        };
        let same_net = a.net.is_some() && a.net == b.net;
        let same_pin = pin(a.part).is_some() && pin(a.part) == pin(b.part);
        let same_trace = matches!(
            (a.part, b.part),
            (Part::Trace { trace: x, .. }, Part::Trace { trace: y, .. }) if x == y
        );
        if same_net || same_pin || same_trace {
            continue;
        }
        let (g, at) = gap(&a.shape, &b.shape);
        if g >= need {
            continue;
        }
        let (na, nb) = (describe(board, a.part), describe(board, b.part));
        let rule = if g <= 0.0 { "short" } else { "clearance" };
        // One report per pair of items (a trace has many segments).
        if !seen.insert((na.clone(), nb.clone(), rule)) {
            continue;
        }
        let net = |n: &Option<String>| n.clone().unwrap_or_else(|| "(none)".into());
        let message = if g <= 0.0 {
            format!(
                "{na} ({}) touches {nb} ({}): short circuit",
                net(&a.net),
                net(&b.net)
            )
        } else {
            format!(
                "copper gap {:.3} mm < {:.3} mm between {na} ({}) and {nb} ({})",
                mm(g),
                mm(need),
                net(&a.net),
                net(&b.net)
            )
        };
        out.push(Violation {
            rule: rule.into(),
            message,
            items: vec![na, nb],
            at: Some(point(at)),
        });
    }
    // Copper near or past the board edge.
    if board.outline.len() < 3 {
        return;
    }
    let edge: Vec<(Vec2, Vec2)> = board
        .outline
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let b = board.outline.get((i + 1) % board.outline.len())?;
            Some((a.to_f64(), b.to_f64()))
        })
        .collect();
    let need = rules.edge_clearance.0 as f64;
    let mut flagged: BTreeSet<String> = BTreeSet::new();
    for c in &items {
        let name = describe(board, c.part);
        let owner = match c.part {
            Part::Pad { placement, .. } => board
                .placements
                .get(placement)
                .map(|p| p.reference.clone())
                .unwrap_or_default(),
            _ => name.clone(),
        };
        if off_board.contains(&owner) || flagged.contains(&name) {
            continue;
        }
        let worst = edge
            .iter()
            .map(|(e0, e1)| gap_to_segment(&c.shape, *e0, *e1))
            .fold((f64::INFINITY, Vec2::default()), |a, b| {
                if b.0 < a.0 { b } else { a }
            });
        let outside = !polygon_contains(&board.outline, point(c.shape.anchor()));
        if outside || worst.0 < need {
            flagged.insert(name.clone());
            out.push(Violation {
                rule: "edge_clearance".into(),
                message: if outside {
                    format!("{name} is outside the board")
                } else {
                    format!(
                        "{name} is {:.3} mm from the board edge < {:.3} mm",
                        mm(worst.0.max(0.0)),
                        mm(need)
                    )
                },
                items: vec![name],
                at: Some(point(worst.1)),
            });
        }
    }
}

/// Courtyard overlaps between parts on the same side, and parts whose
/// courtyard is not inside the outline (when there is one).
pub fn placement_checks(board: &Board) -> Vec<Violation> {
    let mut out = Vec::new();
    let courts: Vec<_> = board
        .placements
        .iter()
        .filter_map(|p| Some((p, p.courtyard()?)))
        .collect();
    let centre = |a: &cc_math::geom::Rect| {
        Point::new(
            Nm(a.min.x.0 / 2 + a.max.x.0 / 2),
            Nm(a.min.y.0 / 2 + a.max.y.0 / 2),
        )
    };
    for (i, (a, ca)) in courts.iter().enumerate() {
        for (b, cb) in courts.iter().skip(i + 1) {
            if a.is_bottom() == b.is_bottom() && rects_overlap(ca, cb) {
                let both = cc_math::geom::Rect {
                    min: Point::new(ca.min.x.max(cb.min.x), ca.min.y.max(cb.min.y)),
                    max: Point::new(ca.max.x.min(cb.max.x), ca.max.y.min(cb.max.y)),
                };
                out.push(Violation {
                    rule: "courtyard_overlap".into(),
                    message: format!(
                        "{} and {} overlap on the {} side",
                        a.reference,
                        b.reference,
                        if a.is_bottom() { "bottom" } else { "top" }
                    ),
                    items: vec![a.reference.clone(), b.reference.clone()],
                    at: Some(centre(&both)),
                });
            }
        }
    }
    if board.outline.len() >= 3 {
        for (p, c) in &courts {
            if !polygon_contains_rect(&board.outline, c) {
                out.push(Violation {
                    rule: "outside_board".into(),
                    message: format!("{} is not inside the board outline", p.reference),
                    items: vec![p.reference.clone()],
                    at: Some(centre(c)),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Placement, Trace, Via};
    use crate::footprint::by_name;
    use crate::stackup::Layer;

    fn tr(net: &str, y: i64, w: i64) -> Trace {
        Trace {
            net: net.into(),
            layer: Layer::TopCopper,
            width: Nm(w),
            points: vec![Point::new(Nm(0), Nm(y)), Point::new(Nm(10_000_000), Nm(y))],
        }
    }

    fn rules(v: &[Violation]) -> Vec<&str> {
        v.iter().map(|x| x.rule.as_str()).collect()
    }

    #[test]
    fn detects_clearance_shorts_and_width() {
        let mut b = Board {
            traces: vec![
                tr("a", 0, 200_000),
                tr("b", 300_000, 200_000),
                tr("a", 0, 100_000),
            ],
            ..Board::default()
        };
        let v = run_drc(&b, &DrcRules::default());
        assert!(v.iter().any(|x| x.rule == "clearance"));
        assert!(v.iter().any(|x| x.rule == "min_trace_width"));
        let gap = v.iter().find(|x| x.rule == "clearance").unwrap();
        assert!(gap.message.contains("0.100 mm"), "{}", gap.message);
        assert_eq!(gap.at, Some(Point::new(Nm(0), Nm(150_000))));
        b.traces = vec![tr("a", 0, 200_000), tr("b", 1_000_000, 200_000)];
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
        // Crossing traces of two nets: a short.
        b.traces.push(Trace {
            net: "c".into(),
            layer: Layer::TopCopper,
            width: Nm(200_000),
            points: vec![
                Point::new(Nm(5_000_000), Nm(-2_000_000)),
                Point::new(Nm(5_000_000), Nm(3_000_000)),
            ],
        });
        let v = run_drc(&b, &DrcRules::default());
        assert_eq!(rules(&v), vec!["short", "short"]);
        // On the other layer it is fine.
        if let Some(t) = b.traces.last_mut() {
            t.layer = Layer::BottomCopper;
        }
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
        // A via is on every layer, and needs copper around its hole.
        b.vias.push(Via {
            net: "c".into(),
            at: Point::new(Nm(5_000_000), Nm(2_000_000)),
            drill: Nm(400_000),
            diameter: Nm(600_000),
        });
        let v = run_drc(&b, &DrcRules::default());
        assert_eq!(rules(&v), vec!["annular_ring"]);
        b.vias[0].at = Point::new(Nm(5_000_000), Nm(1_000_000));
        b.vias[0].diameter = Nm(800_000);
        let v = run_drc(&b, &DrcRules::default());
        assert_eq!(rules(&v), vec!["short"]);
    }

    #[test]
    fn pads_traces_and_the_board_edge() {
        let part = |r: &str, x: i64, nets: &[(&str, &str)]| Placement {
            reference: r.into(),
            footprint: by_name("AXIAL-10.16").unwrap(),
            at: Point::new(Nm(x), Nm(5_000_000)),
            layer: Layer::TopCopper,
            rotation: 0,
            value: String::new(),
            nets: nets
                .iter()
                .map(|(p, n)| ((*p).to_owned(), (*n).to_owned()))
                .collect(),
        };
        let mut b = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(40_000_000), Nm(10_000_000)),
            ),
            placements: vec![
                part("R1", 10_000_000, &[("1", "a"), ("2", "b")]),
                part("R2", 25_000_000, &[("1", "b"), ("2", "c")]),
            ],
            ..Board::default()
        };
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
        // R1.2 to R2.1 on net b: fine. Passing by R2.2 (net c): too close.
        b.traces.push(Trace {
            net: "b".into(),
            layer: Layer::BottomCopper,
            width: Nm(400_000),
            points: vec![
                Point::new(Nm(15_080_000), Nm(5_000_000)),
                Point::new(Nm(19_920_000), Nm(5_000_000)),
            ],
        });
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
        b.traces.push(Trace {
            net: "b".into(),
            layer: Layer::BottomCopper,
            width: Nm(400_000),
            points: vec![
                Point::new(Nm(19_920_000), Nm(5_000_000)),
                Point::new(Nm(19_920_000), Nm(6_100_000)),
                Point::new(Nm(31_000_000), Nm(6_100_000)),
            ],
        });
        let v = run_drc(&b, &DrcRules::default());
        assert_eq!(rules(&v), vec!["clearance"]);
        assert_eq!(v[0].items, vec!["R2.2".to_owned(), "trace#1".to_owned()]);
        // Close to the edge, then past it.
        b.traces.truncate(1);
        b.traces.push(tr("d", 9_900_000, 200_000));
        let v = run_drc(&b, &DrcRules::default());
        assert_eq!(rules(&v), vec!["edge_clearance"]);
        b.traces[1] = tr("d", 12_000_000, 200_000);
        let v = run_drc(&b, &DrcRules::default());
        assert!(v[0].message.contains("outside"), "{}", v[0].message);
    }

    #[test]
    fn detects_overlapping_and_stray_parts() {
        let part = |r: &str, x: i64, layer| Placement {
            reference: r.into(),
            footprint: by_name("CHIP-0805").unwrap(),
            at: Point::new(Nm(x), Nm(5_000_000)),
            layer,
            rotation: 0,
            value: String::new(),
            nets: Default::default(),
        };
        let mut b = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(20_000_000), Nm(10_000_000)),
            ),
            placements: vec![
                part("R1", 5_000_000, Layer::TopCopper),
                part("R2", 6_000_000, Layer::TopCopper),
                part("R3", 6_000_000, Layer::BottomCopper),
                part("R4", 19_500_000, Layer::TopCopper),
            ],
            ..Board::default()
        };
        let v = run_drc(&b, &DrcRules::default());
        let found: Vec<(&str, Vec<String>)> = v
            .iter()
            .map(|x| (x.rule.as_str(), x.items.clone()))
            .collect();
        // R1 and R2 also have pads closer than the clearance (no nets).
        assert_eq!(
            found.first().cloned(),
            Some(("courtyard_overlap", vec!["R1".to_owned(), "R2".to_owned()]))
        );
        assert_eq!(
            found.get(1).cloned(),
            Some(("outside_board", vec!["R4".to_owned()]))
        );
        assert!(
            found
                .iter()
                .all(|(r, items)| *r != "edge_clearance" || !items[0].starts_with("R4"))
        );
        b.placements.truncate(1);
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
    }
}
