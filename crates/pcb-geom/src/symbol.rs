//! Schematic symbols. Graphics are original line art defined in code, in
//! schematic grid units (1 unit = 0.1 inch grid step / 10).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SymPoint {
    pub x: f32,
    pub y: f32,
}

const fn p(x: f32, y: f32) -> SymPoint {
    SymPoint { x, y }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SymShape {
    Polyline(Vec<SymPoint>),
    Circle { center: SymPoint, radius: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolPin {
    pub name: String,
    pub at: SymPoint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub shapes: Vec<SymShape>,
    pub pins: Vec<SymbolPin>,
}

fn pins2() -> Vec<SymbolPin> {
    vec![
        SymbolPin {
            name: "1".into(),
            at: p(0.0, -3.0),
        },
        SymbolPin {
            name: "2".into(),
            at: p(0.0, 3.0),
        },
    ]
}

/// Built-in symbol by component kind name; `None` for unknown kinds.
pub fn builtin(kind: &str) -> Option<Symbol> {
    use SymShape::*;
    let (shapes, pins) = match kind {
        "resistor" => (
            vec![Polyline(vec![
                p(0.0, -3.0),
                p(0.0, -1.5),
                p(0.6, -1.25),
                p(-0.6, -0.75),
                p(0.6, -0.25),
                p(-0.6, 0.25),
                p(0.6, 0.75),
                p(-0.6, 1.25),
                p(0.0, 1.5),
                p(0.0, 3.0),
            ])],
            pins2(),
        ),
        "capacitor" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, -0.3)]),
                Polyline(vec![p(-1.0, -0.3), p(1.0, -0.3)]),
                Polyline(vec![p(-1.0, 0.3), p(1.0, 0.3)]),
                Polyline(vec![p(0.0, 0.3), p(0.0, 3.0)]),
            ],
            pins2(),
        ),
        "inductor" => (
            vec![Polyline(
                std::iter::once(p(0.0, -3.0))
                    .chain((0..=24).map(|k| {
                        let t = k as f32 / 24.0;
                        let bump = (t * 4.0 * std::f32::consts::PI).sin().abs();
                        p(0.7 * bump, -1.5 + 3.0 * t)
                    }))
                    .chain(std::iter::once(p(0.0, 3.0)))
                    .collect(),
            )],
            pins2(),
        ),
        "voltage_source" | "current_source" => {
            let mut s = vec![
                Circle {
                    center: p(0.0, 0.0),
                    radius: 1.5,
                },
                Polyline(vec![p(0.0, -3.0), p(0.0, -1.5)]),
                Polyline(vec![p(0.0, 1.5), p(0.0, 3.0)]),
            ];
            if kind == "voltage_source" {
                s.push(Polyline(vec![p(-0.4, -0.7), p(0.4, -0.7)]));
                s.push(Polyline(vec![p(0.0, -1.1), p(0.0, -0.3)]));
                s.push(Polyline(vec![p(-0.4, 0.7), p(0.4, 0.7)]));
            } else {
                s.push(Polyline(vec![p(0.0, 0.9), p(0.0, -0.9)]));
                s.push(Polyline(vec![p(-0.4, -0.4), p(0.0, -0.9), p(0.4, -0.4)]));
            }
            (s, pins2())
        }
        "led" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, -0.6)]),
                Polyline(vec![
                    p(-0.8, -0.6),
                    p(0.8, -0.6),
                    p(0.0, 0.6),
                    p(-0.8, -0.6),
                ]),
                Polyline(vec![p(-0.8, 0.6), p(0.8, 0.6)]),
                Polyline(vec![p(0.0, 0.6), p(0.0, 3.0)]),
                // Two arrows pointing away: emitted light.
                Polyline(vec![p(1.0, -0.3), p(1.8, -1.1)]),
                Polyline(vec![p(1.4, -1.1), p(1.8, -1.1), p(1.8, -0.7)]),
                Polyline(vec![p(1.0, 0.4), p(1.8, -0.4)]),
                Polyline(vec![p(1.4, -0.4), p(1.8, -0.4), p(1.8, 0.0)]),
            ],
            pins2(),
        ),
        "diode" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, -0.6)]),
                Polyline(vec![
                    p(-0.8, -0.6),
                    p(0.8, -0.6),
                    p(0.0, 0.6),
                    p(-0.8, -0.6),
                ]),
                Polyline(vec![p(-0.8, 0.6), p(0.8, 0.6)]),
                Polyline(vec![p(0.0, 0.6), p(0.0, 3.0)]),
            ],
            pins2(),
        ),
        "ground" => (
            vec![
                Polyline(vec![p(0.0, -1.0), p(0.0, 0.0)]),
                Polyline(vec![p(-1.0, 0.0), p(1.0, 0.0)]),
                Polyline(vec![p(-0.6, 0.4), p(0.6, 0.4)]),
                Polyline(vec![p(-0.2, 0.8), p(0.2, 0.8)]),
            ],
            vec![SymbolPin {
                name: "1".into(),
                at: p(0.0, -1.0),
            }],
        ),
        _ => return None,
    };
    Some(Symbol {
        name: kind.to_owned(),
        shapes,
        pins,
    })
}
