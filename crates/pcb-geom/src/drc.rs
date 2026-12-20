//! Design rule checks on exact board geometry.

use crate::board::Board;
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

/// Runs trace-width and trace-to-trace clearance checks. Pads and pours are
/// tracked in `plan/units/pcb-geom.md`.
pub fn run_drc(board: &Board, rules: &DrcRules) -> Vec<Violation> {
    let mut out = Vec::new();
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
}
