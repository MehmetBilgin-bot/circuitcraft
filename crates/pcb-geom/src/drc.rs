//! Design rule checks on exact board geometry.

use crate::board::{Board, polygon_contains_rect, rects_overlap};
use cc_math::geom::segment_segment_distance;
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrcRules {
    pub min_clearance: Nm,
    pub min_trace_width: Nm,
}

impl Default for DrcRules {
    fn default() -> Self {
        Self {
            min_clearance: Nm(150_000),
            min_trace_width: Nm(150_000),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Violation {
    pub rule: String,
    pub message: String,
    pub items: Vec<String>,
}

/// Runs the placement checks (overlapping courtyards on one side, parts
/// not inside the board outline) and the trace-width and trace-to-trace
/// clearance checks. Pads and pours are tracked in
/// `plan/units/pcb-geom.md`.
pub fn run_drc(board: &Board, rules: &DrcRules) -> Vec<Violation> {
    let mut out = placement_checks(board);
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
            });
        }
    }
    for (i, a) in board.traces.iter().enumerate() {
        for (j, b) in board.traces.iter().enumerate().skip(i + 1) {
            if a.layer != b.layer || a.net == b.net {
                continue;
            }
            let need = rules.min_clearance.0 as f64 + (a.width.0 + b.width.0) as f64 / 2.0;
            for sa in a.points.windows(2) {
                for sb in b.points.windows(2) {
                    let (Some(a0), Some(a1), Some(b0), Some(b1)) =
                        (sa.first(), sa.get(1), sb.first(), sb.get(1))
                    else {
                        continue;
                    };
                    let d = segment_segment_distance(
                        a0.to_f64(),
                        a1.to_f64(),
                        b0.to_f64(),
                        b1.to_f64(),
                    );
                    if d < need {
                        out.push(Violation {
                            rule: "clearance".into(),
                            message: format!(
                                "copper gap {:.3} mm < {:.3} mm between nets {} and {}",
                                (d - (a.width.0 + b.width.0) as f64 / 2.0).max(0.0) / 1e6,
                                rules.min_clearance.to_mm(),
                                a.net,
                                b.net
                            ),
                            items: vec![format!("trace#{i}"), format!("trace#{j}")],
                        });
                    }
                }
            }
        }
    }
    out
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
    for (i, (a, ca)) in courts.iter().enumerate() {
        for (b, cb) in courts.iter().skip(i + 1) {
            if a.is_bottom() == b.is_bottom() && rects_overlap(ca, cb) {
                out.push(Violation {
                    rule: "courtyard_overlap".into(),
                    message: format!(
                        "{} and {} overlap on the {} side",
                        a.reference,
                        b.reference,
                        if a.is_bottom() { "bottom" } else { "top" }
                    ),
                    items: vec![a.reference.clone(), b.reference.clone()],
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
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Trace;
    use crate::stackup::Layer;
    use cc_math::geom::Point;

    fn tr(net: &str, y: i64, w: i64) -> Trace {
        Trace {
            net: net.into(),
            layer: Layer::TopCopper,
            width: Nm(w),
            points: vec![Point::new(Nm(0), Nm(y)), Point::new(Nm(10_000_000), Nm(y))],
        }
    }

    #[test]
    fn detects_clearance_and_width() {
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
        b.traces = vec![tr("a", 0, 200_000), tr("b", 1_000_000, 200_000)];
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
    }

    #[test]
    fn detects_overlapping_and_stray_parts() {
        use crate::board::Placement;
        use crate::footprint::by_name;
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
        let rules: Vec<(&str, Vec<String>)> = v
            .iter()
            .map(|x| (x.rule.as_str(), x.items.clone()))
            .collect();
        assert_eq!(
            rules,
            vec![
                ("courtyard_overlap", vec!["R1".to_owned(), "R2".to_owned()]),
                ("outside_board", vec!["R4".to_owned()]),
            ]
        );
        b.placements.truncate(1);
        assert!(run_drc(&b, &DrcRules::default()).is_empty());
    }
}
