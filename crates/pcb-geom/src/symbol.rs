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
    Circle {
        center: SymPoint,
        radius: f32,
    },
    /// Solid convex polygon (arrowheads).
    Fill(Vec<SymPoint>),
    /// A short label (pin names of a block), one grid unit high, centred
    /// vertically on `at`; `align` is -1 (text starts at `at`), 0
    /// (centred) or 1 (text ends at `at`). Display only.
    Text {
        at: SymPoint,
        text: String,
        align: i8,
    },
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

/// Solid arrowhead with its tip at `tip`, pointing away from `tail`.
fn arrowhead(tail: SymPoint, tip: SymPoint) -> SymShape {
    let (dx, dy) = (tip.x - tail.x, tip.y - tail.y);
    let len = dx.hypot(dy).max(1e-6);
    // Unit vector back along the shaft, and its normal.
    let (bx, by) = (-dx / len, -dy / len);
    let (back, half) = (0.6, 0.3);
    let base = p(tip.x + back * bx, tip.y + back * by);
    SymShape::Fill(vec![
        tip,
        p(base.x - half * by, base.y + half * bx),
        p(base.x + half * by, base.y - half * bx),
    ])
}

/// Where the Arduino Uno symbol shows the LED wired to D13.
pub const UNO_LED: SymPoint = p(2.0, -13.0);
/// Where the Blue Pill symbol shows the LED wired to PC13.
pub const BLUE_PILL_LED: SymPoint = p(-2.4, -16.0);
pub const BOARD_LED_RADIUS: f32 = 0.45;

/// Where the symbol of a microcontroller board shows the board's own LED.
pub fn board_led(kind: &str) -> Option<SymPoint> {
    match kind {
        "arduino_uno" => Some(UNO_LED),
        "blue_pill" => Some(BLUE_PILL_LED),
        _ => None,
    }
}

/// Side of a board symbol's box a pin is on.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// A microcontroller board: a box from (-6, -`half`) to (6, `half`) with
/// `pins` at a place along a side, its `title` lines and its own LED.
fn board(
    kind: &str,
    half: f32,
    pins: impl Iterator<Item = (String, Side, f32)>,
    title: &[(&str, f32)],
) -> Symbol {
    use SymShape::*;
    const HALF_WIDTH: f32 = 6.0;
    const LEAD: f32 = 2.0;
    const INSET: f32 = 0.4;
    let (w, h) = (HALF_WIDTH, half);
    let mut shapes = vec![Polyline(vec![
        p(-w, -h),
        p(w, -h),
        p(w, h),
        p(-w, h),
        p(-w, -h),
    ])];
    let mut out = Vec::new();
    for (name, side, k) in pins {
        let (edge, tip, text, align) = match side {
            Side::Left => (p(-w, k), p(-w - LEAD, k), p(-w + INSET, k), -1),
            Side::Right => (p(w, k), p(w + LEAD, k), p(w - INSET, k), 1),
            Side::Top => (p(k, -h), p(k, -h - LEAD), p(k, -h + 2.0 * INSET), 0),
            Side::Bottom => (p(k, h), p(k, h + LEAD), p(k, h - 2.0 * INSET), 0),
        };
        shapes.push(Polyline(vec![edge, tip]));
        shapes.push(Text {
            at: text,
            text: name.clone(),
            align,
        });
        out.push(SymbolPin { name, at: tip });
    }
    for (text, y) in title {
        shapes.push(Text {
            at: p(0.0, *y),
            text: (*text).to_owned(),
            align: 0,
        });
    }
    if let Some(center) = board_led(kind) {
        shapes.push(Circle {
            center,
            radius: BOARD_LED_RADIUS,
        });
    }
    Symbol {
        name: kind.to_owned(),
        shapes,
        pins: out,
    }
}

/// Arduino Uno: a box with the supply and analog pins on the left and
/// the digital pins D13 … D0 on the right, in the board's order. The
/// circle beside D13 ([`UNO_LED`]) is the board's own LED.
fn arduino_uno() -> Symbol {
    let left = [
        ("5V", -13.0),
        ("3V3", -11.0),
        ("GND", -9.0),
        ("A0", 3.0),
        ("A1", 5.0),
        ("A2", 7.0),
        ("A3", 9.0),
        ("A4", 11.0),
        ("A5", 13.0),
    ]
    .map(|(name, y)| (name.to_owned(), Side::Left, y));
    let right = (0..14i8).map(|k| (format!("D{}", 13 - k), Side::Right, f32::from(2 * k - 13)));
    board(
        "arduino_uno",
        14.0,
        left.into_iter().chain(right),
        &[("Arduino", -4.0), ("Uno", -2.4)],
    )
}

/// Blue Pill: the I/O pins of its two headers in the board's order, seen
/// with the USB connector at the bottom; the supplies above and the ground
/// below the box.
fn blue_pill() -> Symbol {
    // An empty name is a gap between the ports.
    const LEFT: [&str; 17] = [
        "PC13", "PC14", "PC15", "", "PA0", "PA1", "PA2", "PA3", "PA4", "PA5", "PA6", "PA7", "",
        "PB0", "PB1", "PB10", "PB11",
    ];
    const RIGHT: [&str; 17] = [
        "PB9", "PB8", "PB7", "PB6", "PB5", "PB4", "PB3", "PA15", "PA12", "PA11", "PA10", "PA9",
        "PA8", "PB15", "PB14", "PB13", "PB12",
    ];
    let column = |names: [&'static str; 17], side: Side| {
        names
            .into_iter()
            .zip(0i8..)
            .filter(|(name, _)| !name.is_empty())
            .map(move |(name, k)| (name.to_owned(), side, f32::from(2 * k - 16)))
    };
    let supplies = [
        ("5V", Side::Top, -2.0),
        ("3V3", Side::Top, 2.0),
        ("GND", Side::Bottom, 0.0),
    ]
    .map(|(name, side, x)| (name.to_owned(), side, x));
    board(
        "blue_pill",
        19.0,
        supplies
            .into_iter()
            .chain(column(LEFT, Side::Left))
            .chain(column(RIGHT, Side::Right)),
        &[("STM32", -5.0), ("Blue", -3.4), ("Pill", -1.8)],
    )
}

/// Bipolar transistor: base bar facing left, the emitter lead carries the
/// arrow (out of the bar for NPN, into it for PNP). The NPN emitter is at
/// the bottom; the PNP is drawn the usual way up, emitter at the top.
fn bjt(npn: bool) -> (Vec<SymShape>, Vec<SymbolPin>) {
    use SymShape::*;
    // Slanted leads leave the bar at y = ±0.6 and turn down/up at x = 1.
    let (top, bottom) = ((p(-1.0, -0.6), p(1.0, -1.8)), (p(-1.0, 0.6), p(1.0, 1.8)));
    let (emitter, collector) = if npn { (bottom, top) } else { (top, bottom) };
    let along =
        |(a, b): (SymPoint, SymPoint), t: f32| p(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let arrow = if npn {
        arrowhead(emitter.0, along(emitter, 0.8))
    } else {
        arrowhead(emitter.1, along(emitter, 0.3))
    };
    let lead = |(a, b): (SymPoint, SymPoint)| Polyline(vec![a, b, p(b.x, 3.0 * b.y.signum())]);
    let pin = |name: &str, at: SymPoint| SymbolPin {
        name: name.into(),
        at,
    };
    let (e_at, c_at) = if npn {
        (p(1.0, 3.0), p(1.0, -3.0))
    } else {
        (p(1.0, -3.0), p(1.0, 3.0))
    };
    (
        vec![
            Circle {
                center: p(0.2, 0.0),
                radius: 2.2,
            },
            Polyline(vec![p(-3.0, 0.0), p(-1.0, 0.0)]),
            Polyline(vec![p(-1.0, -1.4), p(-1.0, 1.4)]),
            lead(collector),
            lead(emitter),
            arrow,
        ],
        vec![pin("C", c_at), pin("B", p(-3.0, 0.0)), pin("E", e_at)],
    )
}

/// Enhancement MOSFET: gate plate on the left, a broken channel line, and
/// the bulk arrow (into the channel for n-channel, out of it for
/// p-channel). The bulk joins the source, or with `bulk_pin` leaves the
/// symbol on the right as pin `B`. The p-channel device is drawn the
/// usual way up, source at the top.
fn mosfet(n_channel: bool, bulk_pin: bool) -> (Vec<SymShape>, Vec<SymbolPin>) {
    use SymShape::*;
    let (top, bottom) = (-1.0, 1.0);
    let (source_y, drain_y) = if n_channel {
        (bottom, top)
    } else {
        (top, bottom)
    };
    let pin = |name: &str, at: SymPoint| SymbolPin {
        name: name.into(),
        at,
    };
    let arrow = if n_channel {
        arrowhead(p(0.9, 0.0), p(-0.25, 0.0))
    } else {
        arrowhead(p(-0.3, 0.0), p(0.85, 0.0))
    };
    let shapes = vec![
        Circle {
            center: p(0.2, 0.0),
            radius: 2.2,
        },
        // Gate lead and plate.
        Polyline(vec![p(-3.0, source_y), p(-0.9, source_y)]),
        Polyline(vec![p(-0.9, -1.1), p(-0.9, 1.1)]),
        // Enhancement channel: three segments.
        Polyline(vec![p(-0.3, -1.5), p(-0.3, -0.7)]),
        Polyline(vec![p(-0.3, -0.4), p(-0.3, 0.4)]),
        Polyline(vec![p(-0.3, 0.7), p(-0.3, 1.5)]),
        // Drain and source leads; the bulk joins the source.
        Polyline(vec![
            p(-0.3, drain_y),
            p(1.0, drain_y),
            p(1.0, 3.0 * drain_y.signum()),
        ]),
        Polyline(vec![
            p(-0.3, source_y),
            p(1.0, source_y),
            p(1.0, 3.0 * source_y.signum()),
        ]),
        if bulk_pin {
            Polyline(vec![p(-0.3, 0.0), p(3.0, 0.0)])
        } else {
            Polyline(vec![p(-0.3, 0.0), p(1.0, 0.0), p(1.0, source_y)])
        },
        arrow,
    ];
    let mut pins = vec![
        pin("D", p(1.0, 3.0 * drain_y.signum())),
        pin("G", p(-3.0, source_y)),
        pin("S", p(1.0, 3.0 * source_y.signum())),
    ];
    if bulk_pin {
        pins.push(pin("B", p(3.0, 0.0)));
    }
    (shapes, pins)
}

/// Rough width of one label character in grid units (display fonts at one
/// grid unit high), used to size blocks.
pub const LABEL_CHAR_WIDTH: f32 = 0.6;

/// A rectangular block for a subcircuit with these pins: the first half
/// (rounded up) on the left from top to bottom, the rest on the right,
/// two grid units apart, each with a short lead and its name inside the
/// box. Pins sit on whole grid points.
pub fn block(pins: &[&str]) -> Symbol {
    let (l, r) = pins.split_at(pins.len().div_ceil(2));
    box_with_pins("subcircuit", l, r)
}

/// Block that opens as its own sheet: a box with a second line inside its
/// edge, and the sheet's ports as pins on the sides they are drawn on.
pub fn sheet_block(left: &[&str], right: &[&str]) -> Symbol {
    let mut s = box_with_pins("sheet", left, right);
    if let Some(SymShape::Polyline(edge)) = s.shapes.first() {
        let inner = edge
            .iter()
            .map(|q| p(q.x - 0.2 * q.x.signum(), q.y - 0.2 * q.y.signum()))
            .collect();
        s.shapes.insert(1, SymShape::Polyline(inner));
    }
    s
}

fn box_with_pins(name: &str, l: &[&str], r: &[&str]) -> Symbol {
    use SymShape::*;
    let rows = l.len().max(r.len()).max(1);
    let widest = |side: &[&str]| side.iter().map(|n| n.chars().count()).max().unwrap_or(0);
    let label = (widest(l) + widest(r)) as f32 * LABEL_CHAR_WIDTH + 1.5;
    let half_w = (label / 2.0).ceil().max(2.0);
    let top = -(rows as f32 - 1.0);
    let half_h = if rows == 1 { 1.5 } else { rows as f32 };
    let mut shapes = vec![Polyline(vec![
        p(-half_w, -half_h),
        p(half_w, -half_h),
        p(half_w, half_h),
        p(-half_w, half_h),
        p(-half_w, -half_h),
    ])];
    let mut out = Vec::with_capacity(l.len() + r.len());
    for (side, names) in [(-1.0_f32, l), (1.0, r)] {
        for (k, name) in names.iter().enumerate() {
            let y = top + 2.0 * k as f32;
            let edge = side * half_w;
            let tip = side * (half_w + 2.0);
            shapes.push(Polyline(vec![p(tip, y), p(edge, y)]));
            shapes.push(Text {
                at: p(edge - side * 0.4, y),
                text: (*name).to_owned(),
                align: if side < 0.0 { -1 } else { 1 },
            });
            out.push(SymbolPin {
                name: (*name).to_owned(),
                at: p(tip, y),
            });
        }
    }
    Symbol {
        name: name.into(),
        shapes,
        pins: out,
    }
}

/// Power port named `name`: a bar on a short lead with the name beyond
/// it. Positive rails point up (pin at the bottom); a name starting with
/// `-` points down, as negative rails are usually drawn.
pub fn power_port(name: &str) -> Symbol {
    use SymShape::*;
    let s = if name.starts_with('-') { -1.0 } else { 1.0 };
    Symbol {
        name: "power_port".into(),
        shapes: vec![
            Polyline(vec![p(0.0, s), p(0.0, 0.0)]),
            Polyline(vec![p(-1.0, 0.0), p(1.0, 0.0)]),
            Text {
                at: p(0.0, -0.8 * s),
                text: name.to_owned(),
                align: 0,
            },
        ],
        pins: vec![SymbolPin {
            name: "1".into(),
            at: p(0.0, s),
        }],
    }
}

/// Net label named `name`: a flag whose point is its pin, with the name
/// inside. The flag grows with the name.
pub fn net_label(name: &str) -> Symbol {
    use SymShape::*;
    let end = 1.0 + name.chars().count() as f32 * LABEL_CHAR_WIDTH + 0.4;
    Symbol {
        name: "net_label".into(),
        shapes: vec![
            Polyline(vec![
                p(0.0, 0.0),
                p(0.7, -0.6),
                p(end, -0.6),
                p(end, 0.6),
                p(0.7, 0.6),
                p(0.0, 0.0),
            ]),
            Text {
                at: p(0.9, 0.0),
                text: name.to_owned(),
                align: -1,
            },
        ],
        pins: vec![SymbolPin {
            name: "1".into(),
            at: p(0.0, 0.0),
        }],
    }
}

/// Port of a sheet named `name`: a flag pointed at both ends, its pin at
/// the right tip and the name inside.
pub fn sheet_port(name: &str) -> Symbol {
    use SymShape::*;
    let end = 1.8 + name.chars().count() as f32 * LABEL_CHAR_WIDTH;
    Symbol {
        name: "sheet_port".into(),
        shapes: vec![
            Polyline(vec![
                p(0.0, 0.0),
                p(-0.7, -0.6),
                p(0.7 - end, -0.6),
                p(-end, 0.0),
                p(0.7 - end, 0.6),
                p(-0.7, 0.6),
                p(0.0, 0.0),
            ]),
            Text {
                at: p(-0.9, 0.0),
                text: name.to_owned(),
                align: 1,
            },
        ],
        pins: vec![SymbolPin {
            name: "1".into(),
            at: p(0.0, 0.0),
        }],
    }
}

/// Bus drawn through `points` (at least two), its name at `at` with the
/// alignment of [`SymShape::Text`]. Its ends are pins `1` and `2`.
pub fn bus(points: &[(f32, f32)], name: &str, at: (f32, f32), align: i8) -> Symbol {
    let line: Vec<SymPoint> = points.iter().map(|&(x, y)| p(x, y)).collect();
    let end = |name: &str, at: Option<&SymPoint>| {
        at.map(|&at| SymbolPin {
            name: name.into(),
            at,
        })
    };
    let pins = [end("1", line.first()), end("2", line.last())];
    Symbol {
        name: "bus".into(),
        pins: pins.into_iter().flatten().collect(),
        shapes: vec![
            SymShape::Polyline(line),
            SymShape::Text {
                at: p(at.0, at.1),
                text: name.to_owned(),
                align,
            },
        ],
    }
}

/// Bus entry: a slanted stroke from its pin to the bus at (1, 1), with the
/// name of the line centred at `at`.
pub fn bus_entry(name: &str, at: (f32, f32)) -> Symbol {
    Symbol {
        name: "bus_entry".into(),
        shapes: vec![
            SymShape::Polyline(vec![p(0.0, 0.0), p(1.0, 1.0)]),
            SymShape::Text {
                at: p(at.0, at.1),
                text: name.to_owned(),
                align: 0,
            },
        ],
        pins: vec![pin("1", 0.0, 0.0)],
    }
}

fn pin(name: &str, x: f32, y: f32) -> SymbolPin {
    SymbolPin {
        name: name.into(),
        at: p(x, y),
    }
}

/// A small open circle marking a contact point.
fn contact(at: SymPoint) -> SymShape {
    SymShape::Circle {
        center: at,
        radius: 0.18,
    }
}

/// A dashed line (mechanical link between an actuator and a contact).
fn dashed(a: SymPoint, b: SymPoint) -> Vec<SymShape> {
    let n = 5;
    (0..n)
        .map(|k| {
            let t0 = k as f32 / n as f32;
            let t1 = t0 + 0.55 / n as f32;
            let at = |t: f32| p(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            SymShape::Polyline(vec![at(t0), at(t1)])
        })
        .collect()
}

/// Hand-operated single-throw switch, pin 1 at the top: its blade rests
/// on the upper contact when `closed`, swung out to the left when open.
pub fn switch(closed: bool) -> Symbol {
    use SymShape::*;
    let (top, pivot) = (p(0.0, -1.2), p(0.0, 1.2));
    let tip = if closed { p(0.0, -1.2) } else { p(-1.3, -1.0) };
    Symbol {
        name: "switch".into(),
        shapes: vec![
            Polyline(vec![p(0.0, -3.0), top]),
            Polyline(vec![pivot, p(0.0, 3.0)]),
            Polyline(vec![pivot, tip]),
            contact(top),
            contact(pivot),
        ],
        pins: pins2(),
    }
}

/// Momentary push button, normally open: a bridge that closes the gap
/// between the two contacts while `pressed`, pushed by a plunger.
pub fn push_button(pressed: bool) -> Symbol {
    use SymShape::*;
    let x = if pressed { 0.0 } else { -0.7 };
    Symbol {
        name: "push_button".into(),
        shapes: vec![
            Polyline(vec![p(0.0, -3.0), p(0.0, -1.0)]),
            Polyline(vec![p(0.0, 1.0), p(0.0, 3.0)]),
            contact(p(0.0, -1.0)),
            contact(p(0.0, 1.0)),
            Polyline(vec![p(x, -1.3), p(x, 1.3)]),
            Polyline(vec![p(x, 0.0), p(-2.2, 0.0)]),
            Polyline(vec![p(-2.2, -0.7), p(-2.2, 0.7)]),
        ],
        pins: pins2(),
    }
}

/// Relay: a coil (A1 top, A2 bottom) on the left, linked by a dashed
/// line to a changeover contact on the right: `COM` at the bottom, `NC`
/// and `NO` at the top. The blade rests on `NC`, or on `NO` while
/// `energised`.
pub fn relay(energised: bool) -> Symbol {
    use SymShape::*;
    let (nc, no, pivot) = (p(1.0, -1.4), p(3.0, -1.4), p(2.0, 1.2));
    let (tip, link) = if energised {
        (no, p(2.5, -0.1))
    } else {
        (nc, p(1.5, -0.1))
    };
    let mut shapes = vec![
        Polyline(vec![
            p(-3.8, -1.2),
            p(-2.2, -1.2),
            p(-2.2, 1.2),
            p(-3.8, 1.2),
            p(-3.8, -1.2),
        ]),
        Polyline(vec![p(-3.0, -3.0), p(-3.0, -1.2)]),
        Polyline(vec![p(-3.0, 1.2), p(-3.0, 3.0)]),
        Polyline(vec![p(2.0, 3.0), pivot]),
        Polyline(vec![p(1.0, -3.0), nc]),
        Polyline(vec![p(3.0, -3.0), no]),
        Polyline(vec![pivot, tip]),
        contact(nc),
        contact(no),
        contact(pivot),
    ];
    shapes.extend(dashed(p(-2.2, 0.0), link));
    Symbol {
        name: "relay".into(),
        shapes,
        pins: vec![
            pin("A1", -3.0, -3.0),
            pin("A2", -3.0, 3.0),
            pin("COM", 2.0, 3.0),
            pin("NO", 3.0, -3.0),
            pin("NC", 1.0, -3.0),
        ],
    }
}

/// Changeover switch: `COM` at the bottom, throws `1` (left) and `2`
/// (right) at the top; the blade shows `position` (1 or 2).
pub fn switch_spdt(position: u8) -> Symbol {
    use SymShape::*;
    let (c1, c2, pivot) = (p(-1.0, -1.4), p(1.0, -1.4), p(0.0, 1.2));
    let tip = if position == 2 { c2 } else { c1 };
    Symbol {
        name: "switch_spdt".into(),
        shapes: vec![
            Polyline(vec![p(0.0, 3.0), pivot]),
            Polyline(vec![p(-2.0, -3.0), p(-2.0, -1.4), c1]),
            Polyline(vec![p(2.0, -3.0), p(2.0, -1.4), c2]),
            Polyline(vec![pivot, tip]),
            contact(c1),
            contact(c2),
            contact(pivot),
        ],
        pins: vec![
            pin("COM", 0.0, 3.0),
            pin("1", -2.0, -3.0),
            pin("2", 2.0, -3.0),
        ],
    }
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
                // SPICE convention: positive current flows through the
                // source from pin 1 (n+) to pin 2 (n-), so the arrow points
                // at pin 2.
                s.push(Polyline(vec![p(0.0, -0.9), p(0.0, 0.9)]));
                s.push(Polyline(vec![p(-0.4, 0.4), p(0.0, 0.9), p(0.4, 0.4)]));
            }
            (s, pins2())
        }
        "opamp" | "opamp_real" => {
            let mut s = vec![
                Polyline(vec![
                    p(-2.0, -2.5),
                    p(2.5, 0.0),
                    p(-2.0, 2.5),
                    p(-2.0, -2.5),
                ]),
                Polyline(vec![p(-4.0, -1.0), p(-2.0, -1.0)]),
                Polyline(vec![p(-4.0, 1.0), p(-2.0, 1.0)]),
                Polyline(vec![p(2.5, 0.0), p(4.0, 0.0)]),
                // "-" at the inverting (upper) input, "+" at the lower one.
                Polyline(vec![p(-1.6, -1.0), p(-0.9, -1.0)]),
                Polyline(vec![p(-1.6, 1.0), p(-0.9, 1.0)]),
                Polyline(vec![p(-1.25, 0.65), p(-1.25, 1.35)]),
            ];
            let mut pins = vec![
                pin("1", -4.0, 1.0),
                pin("2", -4.0, -1.0),
                pin("3", 4.0, 0.0),
            ];
            if kind == "opamp_real" {
                // Supply leads from the triangle's edges, marked + and -.
                let edge = 2.5 * 2.5 / 4.5;
                s.push(Polyline(vec![p(0.0, -4.0), p(0.0, -edge)]));
                s.push(Polyline(vec![p(0.0, edge), p(0.0, 4.0)]));
                s.push(Polyline(vec![p(0.35, -3.0), p(0.85, -3.0)]));
                s.push(Polyline(vec![p(0.6, -3.25), p(0.6, -2.75)]));
                s.push(Polyline(vec![p(-0.85, 3.0), p(-0.35, 3.0)]));
                pins.push(pin("V+", 0.0, -4.0));
                pins.push(pin("V-", 0.0, 4.0));
            }
            (s, pins)
        }
        // A diamond (a dependent source) marked "B", with polarity
        // marks or the current arrow (pin 1 through the source to pin 2).
        "behavioural_voltage" | "behavioural_current" => {
            let mut s = vec![
                Polyline(vec![
                    p(0.0, -1.5),
                    p(1.2, 0.0),
                    p(0.0, 1.5),
                    p(-1.2, 0.0),
                    p(0.0, -1.5),
                ]),
                Polyline(vec![p(0.0, -3.0), p(0.0, -1.5)]),
                Polyline(vec![p(0.0, 1.5), p(0.0, 3.0)]),
                Text {
                    at: p(-1.6, 0.0),
                    text: "B".into(),
                    align: 1,
                },
            ];
            if kind == "behavioural_voltage" {
                s.push(Polyline(vec![p(-0.35, -0.6), p(0.35, -0.6)]));
                s.push(Polyline(vec![p(0.0, -0.95), p(0.0, -0.25)]));
                s.push(Polyline(vec![p(-0.35, 0.6), p(0.35, 0.6)]));
            } else {
                s.push(Polyline(vec![p(0.0, -0.8), p(0.0, 0.8)]));
                s.push(Polyline(vec![p(-0.35, 0.4), p(0.0, 0.8), p(0.35, 0.4)]));
            }
            (s, pins2())
        }
        "vcvs" | "vccs" => {
            let mut s = vec![
                Polyline(vec![
                    p(0.0, -1.5),
                    p(1.2, 0.0),
                    p(0.0, 1.5),
                    p(-1.2, 0.0),
                    p(0.0, -1.5),
                ]),
                Polyline(vec![p(0.0, -3.0), p(0.0, -1.5)]),
                Polyline(vec![p(0.0, 1.5), p(0.0, 3.0)]),
                // Control terminals with "+" / "-" marks.
                Polyline(vec![p(-3.0, -2.0), p(-2.2, -2.0)]),
                Polyline(vec![p(-3.0, 2.0), p(-2.2, 2.0)]),
                Polyline(vec![p(-2.6, -1.4), p(-1.8, -1.4)]),
                Polyline(vec![p(-2.2, -1.8), p(-2.2, -1.0)]),
                Polyline(vec![p(-2.6, 1.4), p(-1.8, 1.4)]),
            ];
            if kind == "vcvs" {
                s.push(Polyline(vec![p(-0.35, -0.6), p(0.35, -0.6)]));
                s.push(Polyline(vec![p(0.0, -0.95), p(0.0, -0.25)]));
                s.push(Polyline(vec![p(-0.35, 0.6), p(0.35, 0.6)]));
            } else {
                s.push(Polyline(vec![p(0.0, 0.8), p(0.0, -0.8)]));
                s.push(Polyline(vec![p(-0.35, -0.4), p(0.0, -0.8), p(0.35, -0.4)]));
            }
            let mut pins = pins2();
            pins.push(SymbolPin {
                name: "3".into(),
                at: p(-3.0, -2.0),
            });
            pins.push(SymbolPin {
                name: "4".into(),
                at: p(-3.0, 2.0),
            });
            (s, pins)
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
        "zener" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, -0.6)]),
                Polyline(vec![
                    p(-0.8, -0.6),
                    p(0.8, -0.6),
                    p(0.0, 0.6),
                    p(-0.8, -0.6),
                ]),
                // Cathode bar with bent ends (the zener mark).
                Polyline(vec![p(-1.1, 0.25), p(-0.8, 0.6), p(0.8, 0.6), p(1.1, 0.95)]),
                Polyline(vec![p(0.0, 0.6), p(0.0, 3.0)]),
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
        "switch" => return Some(switch(false)),
        "push_button" => return Some(push_button(false)),
        "switch_spdt" => return Some(switch_spdt(1)),
        // An open switch with a control box at the left (pins 3 / 4,
        // marked + / -) linked to its blade.
        "vswitch" => {
            let mut s = switch(false).shapes;
            s.extend([
                Polyline(vec![
                    p(-3.6, -1.0),
                    p(-2.4, -1.0),
                    p(-2.4, 1.0),
                    p(-3.6, 1.0),
                    p(-3.6, -1.0),
                ]),
                Polyline(vec![p(-4.0, -2.0), p(-3.0, -2.0), p(-3.0, -1.0)]),
                Polyline(vec![p(-4.0, 2.0), p(-3.0, 2.0), p(-3.0, 1.0)]),
                Polyline(vec![p(-3.75, -2.5), p(-3.25, -2.5)]),
                Polyline(vec![p(-3.5, -2.75), p(-3.5, -2.25)]),
                Polyline(vec![p(-3.75, 2.5), p(-3.25, 2.5)]),
            ]);
            s.extend(dashed(p(-2.4, 0.0), p(-0.65, -0.1)));
            let mut pins = pins2();
            pins.extend([pin("3", -4.0, -2.0), pin("4", -4.0, 2.0)]);
            (s, pins)
        }
        // Coil (a box between A1 and A2) linked to a changeover contact
        // drawn at rest: COM on NC.
        "relay" => return Some(relay(false)),
        // A box with the conductor running through it.
        "fuse" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, 3.0)]),
                Polyline(vec![
                    p(-0.55, -1.5),
                    p(0.55, -1.5),
                    p(0.55, 1.5),
                    p(-0.55, 1.5),
                    p(-0.55, -1.5),
                ]),
            ],
            pins2(),
        ),
        // A circle with a cross: a lamp.
        "lamp" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, -1.3)]),
                Polyline(vec![p(0.0, 1.3), p(0.0, 3.0)]),
                Circle {
                    center: p(0.0, 0.0),
                    radius: 1.3,
                },
                Polyline(vec![p(-0.92, -0.92), p(0.92, 0.92)]),
                Polyline(vec![p(-0.92, 0.92), p(0.92, -0.92)]),
            ],
            pins2(),
        ),
        // A circle marked M; pin 1 (top) is the + terminal.
        "dc_motor" => (
            vec![
                Polyline(vec![p(0.0, -3.0), p(0.0, -1.5)]),
                Polyline(vec![p(0.0, 1.5), p(0.0, 3.0)]),
                Circle {
                    center: p(0.0, 0.0),
                    radius: 1.5,
                },
                Text {
                    at: p(0.0, 0.0),
                    text: "M".into(),
                    align: 0,
                },
                Polyline(vec![p(0.5, -2.4), p(1.1, -2.4)]),
                Polyline(vec![p(0.8, -2.7), p(0.8, -2.1)]),
            ],
            pins2(),
        ),
        "arduino_uno" => return Some(arduino_uno()),
        "blue_pill" => return Some(blue_pill()),
        "npn" => bjt(true),
        "pnp" => bjt(false),
        "nmos" => mosfet(true, false),
        "pmos" => mosfet(false, false),
        "nmos4" => mosfet(true, true),
        "pmos4" => mosfet(false, true),
        _ => return None,
    };
    Some(Symbol {
        name: kind.to_owned(),
        shapes,
        pins,
    })
}

#[cfg(test)]
mod block_tests {
    use super::*;

    #[test]
    fn power_ports_point_by_polarity_and_labels_fit_their_name() {
        let up = power_port("+5V");
        assert_eq!(up.pins[0].at, p(0.0, 1.0));
        let down = power_port("-12V");
        assert_eq!(down.pins[0].at, p(0.0, -1.0));
        assert!(
            matches!(&down.shapes[2], SymShape::Text { at, text, .. } if at.y > 0.0 && text == "-12V")
        );
        let short = net_label("A");
        let long = net_label("CLOCK_IN");
        let right = |s: &Symbol| match &s.shapes[0] {
            SymShape::Polyline(pts) => pts.iter().map(|q| q.x).fold(0.0, f32::max),
            _ => 0.0,
        };
        assert!(right(&long) > right(&short) + 3.0);
        assert_eq!(long.pins[0].at, p(0.0, 0.0));
    }

    #[test]
    fn blocks_put_pins_on_the_grid_left_then_right() {
        let s = block(&["inp", "inn", "out"]);
        let at: Vec<(&str, f32, f32)> = s
            .pins
            .iter()
            .map(|q| (q.name.as_str(), q.at.x, q.at.y))
            .collect();
        assert_eq!(
            at,
            [("inp", -5.0, -1.0), ("inn", -5.0, 1.0), ("out", 5.0, -1.0)]
        );
        assert!(
            s.shapes
                .iter()
                .any(|sh| matches!(sh, SymShape::Text { text, .. } if text == "out"))
        );
        for n in [1, 2, 5, 8] {
            let names: Vec<String> = (0..n).map(|i| format!("p{i}")).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let s = block(&refs);
            assert_eq!(s.pins.len(), n);
            for q in &s.pins {
                assert_eq!((q.at.x.fract(), q.at.y.fract()), (0.0, 0.0), "{n}: {q:?}");
            }
        }
        // Long names widen the box.
        assert!(block(&["a_very_long_port", "b"]).pins[0].at.x <= -8.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_symbols_show_their_state_and_keep_pins_on_the_grid() {
        assert_ne!(switch(true), switch(false));
        assert_ne!(push_button(true), push_button(false));
        assert_ne!(switch_spdt(1), switch_spdt(2));
        for kind in [
            "switch",
            "push_button",
            "switch_spdt",
            "vswitch",
            "relay",
            "fuse",
            "lamp",
            "dc_motor",
            "arduino_uno",
            "blue_pill",
            "opamp_real",
        ] {
            let s = builtin(kind).unwrap();
            for pin in &s.pins {
                assert_eq!(pin.at.x.fract(), 0.0, "{kind} {}", pin.name);
                assert_eq!(pin.at.y.fract(), 0.0, "{kind} {}", pin.name);
            }
        }
        let relay: Vec<String> = builtin("relay")
            .unwrap()
            .pins
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(relay, ["A1", "A2", "COM", "NO", "NC"]);
    }

    #[test]
    fn current_source_arrow_points_at_pin_2() {
        let s = builtin("current_source").unwrap();
        let pin2 = s.pins.iter().find(|p| p.name == "2").unwrap().at;
        // The arrowhead is the three-point polyline; its middle point is
        // the tip, which must sit on the pin-2 side of the centre.
        let tip = s
            .shapes
            .iter()
            .find_map(|sh| match sh {
                SymShape::Polyline(pts) if pts.len() == 3 => pts.get(1).copied(),
                _ => None,
            })
            .unwrap();
        assert!(tip.y * pin2.y > 0.0, "tip {tip:?}, pin 2 {pin2:?}");
    }

    #[test]
    fn mosfet_pins_sit_on_the_grid_and_arrows_mark_the_channel_type() {
        for (kind, inward) in [
            ("nmos", true),
            ("pmos", false),
            ("nmos4", true),
            ("pmos4", false),
        ] {
            let s = builtin(kind).unwrap();
            let names: Vec<&str> = s.pins.iter().map(|p| p.name.as_str()).collect();
            if kind.ends_with('4') {
                assert_eq!(names, ["D", "G", "S", "B"]);
            } else {
                assert_eq!(names, ["D", "G", "S"]);
            }
            for p in &s.pins {
                assert_eq!((p.at.x.fract(), p.at.y.fract()), (0.0, 0.0), "{kind}");
            }
            // The arrow tip points at the channel (x < 0) for n-channel.
            let tip = s
                .shapes
                .iter()
                .find_map(|sh| match sh {
                    SymShape::Fill(pts) => pts.first().copied(),
                    _ => None,
                })
                .unwrap();
            assert_eq!(tip.x < 0.0, inward, "{kind}");
        }
    }

    #[test]
    fn transistor_arrows_point_out_of_npn_and_into_pnp() {
        for (kind, outward) in [("npn", true), ("pnp", false)] {
            let s = builtin(kind).unwrap();
            let names: Vec<&str> = s.pins.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["C", "B", "E"]);
            let e = s.pins.iter().find(|p| p.name == "E").unwrap().at;
            // The arrowhead is the filled triangle; its first point is the
            // tip. Pointing outwards, the tip is nearer the emitter pin than
            // the arrowhead's base corners are.
            let pts = s
                .shapes
                .iter()
                .find_map(|sh| match sh {
                    SymShape::Fill(pts) => Some(pts.clone()),
                    _ => None,
                })
                .unwrap();
            let d = |q: SymPoint| (q.x - e.x).hypot(q.y - e.y);
            assert_eq!(d(pts[0]) < d(pts[1]), outward, "{kind}");
            // Every pin sits on the unit grid.
            for p in &s.pins {
                assert_eq!((p.at.x.fract(), p.at.y.fract()), (0.0, 0.0), "{kind}");
            }
        }
    }
}
