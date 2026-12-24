//! Footprints: the copper pads, silkscreen and courtyard of a package.
//!
//! The library is parametric. Every footprint is computed from a package's
//! nominal body and lead dimensions — EIA chip size codes (0402 … 2512),
//! the 2.54 mm and 1.27 mm lead pitches, JEDEC outline names such as TO-92,
//! TO-220, SOT-23, DO-41 or DIP — with the land rules in this file. No
//! footprint data is copied from any other library. Coordinates are seen
//! from the top, x to the right and y up, in nanometres; a footprint's
//! origin is the centre of its pads.

use crate::{GeomError, Result};
use cc_math::geom::{Point, Rect};
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};

/// Width of silkscreen lines.
pub const SILK_WIDTH: Nm = Nm(150_000);
/// Space added around pads and body for the courtyard.
pub const COURTYARD_MARGIN: Nm = Nm(250_000);
/// Longest footprint name accepted.
pub const MAX_NAME: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PadShape {
    Rect {
        w: Nm,
        h: Nm,
    },
    Circle {
        d: Nm,
    },
    /// A rectangle with fully rounded short ends (obround).
    Oval {
        w: Nm,
        h: Nm,
    },
}

impl PadShape {
    /// Width and height.
    pub fn size(&self) -> (Nm, Nm) {
        match *self {
            Self::Rect { w, h } | Self::Oval { w, h } => (w, h),
            Self::Circle { d } => (d, d),
        }
    }

    /// The shape turned by `quarter_turns` × 90°.
    pub fn turned(&self, quarter_turns: u16) -> Self {
        if quarter_turns.is_multiple_of(2) {
            return *self;
        }
        match *self {
            Self::Rect { w, h } => Self::Rect { w: h, h: w },
            Self::Oval { w, h } => Self::Oval { w: h, h: w },
            c @ Self::Circle { .. } => c,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    /// Pad name. Pads with the same name are joined inside the part (the
    /// two legs of each side of a tactile switch, the tab of a SOT-223).
    pub name: String,
    pub at: Point,
    pub shape: PadShape,
    /// Plated through-hole drill diameter; `None` for SMD pads.
    pub drill: Option<Nm>,
}

/// Silkscreen drawing, [`SILK_WIDTH`] wide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Silk {
    Line { a: Point, b: Point },
    Circle { c: Point, r: Nm },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub name: String,
    pub pads: Vec<Pad>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silk: Vec<Silk>,
    /// Area the part needs, pads and body included; no other part's
    /// courtyard may overlap it.
    #[serde(default)]
    pub courtyard: Option<Rect>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl Footprint {
    /// Generic two-pad SMD chip footprint described by pad pitch and pad
    /// size.
    pub fn two_pad_smd(name: &str, pitch: Nm, pad_w: Nm, pad_h: Nm) -> Self {
        let half = Nm(pitch.0 / 2);
        let pad = |n: &str, x: Nm| Pad {
            name: n.into(),
            at: Point::new(x, Nm(0)),
            shape: PadShape::Rect { w: pad_w, h: pad_h },
            drill: None,
        };
        Self {
            name: name.into(),
            pads: vec![pad("1", Nm(-half.0)), pad("2", half)],
            silk: Vec::new(),
            courtyard: None,
            description: String::new(),
        }
    }

    /// Distinct pad names in footprint order.
    pub fn pad_names(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for p in &self.pads {
            if !out.contains(&p.name.as_str()) {
                out.push(&p.name);
            }
        }
        out
    }

    /// Whether every pad is a surface-mount pad.
    pub fn is_smd(&self) -> bool {
        !self.pads.is_empty() && self.pads.iter().all(|p| p.drill.is_none())
    }

    /// Bounding box of the pads, body and silkscreen (no margin).
    pub fn extent(&self) -> Option<Rect> {
        let mut b = Bounds::default();
        for p in &self.pads {
            let (w, h) = p.shape.size();
            b.add_box(p.at, w.0 / 2, h.0 / 2);
        }
        for s in &self.silk {
            match *s {
                Silk::Line { a, b: e } => {
                    b.add_box(a, SILK_WIDTH.0 / 2, SILK_WIDTH.0 / 2);
                    b.add_box(e, SILK_WIDTH.0 / 2, SILK_WIDTH.0 / 2);
                }
                Silk::Circle { c, r } => {
                    let k = r.0.saturating_add(SILK_WIDTH.0 / 2);
                    b.add_box(c, k, k);
                }
            }
        }
        b.rect()
    }
}

/// Names of the footprints shown in the library, by family. Other members
/// of the parametric families are accepted by [`by_name`] too (see
/// [`PATTERNS`]).
pub const CATALOGUE: &[&str] = &[
    "CHIP-0402",
    "CHIP-0603",
    "CHIP-0805",
    "CHIP-1206",
    "CHIP-1210",
    "CHIP-2010",
    "CHIP-2512",
    "AXIAL-7.62",
    "AXIAL-10.16",
    "AXIAL-12.7",
    "AXIAL-15.24",
    "AXIAL-20.32",
    "DO-35",
    "DO-41",
    "DO-201",
    "SOD-123",
    "CERAMIC-2.54",
    "CERAMIC-5.08",
    "RADIAL-2.0-D5",
    "RADIAL-2.5-D6.3",
    "RADIAL-3.5-D8",
    "RADIAL-5.0-D10",
    "RADIAL-7.5-D16",
    "LED-3MM",
    "LED-5MM",
    "TO-92",
    "TO-220",
    "SOT-23",
    "SOT-223",
    "DIP-8",
    "DIP-14",
    "DIP-16",
    "DIP-28",
    "DIP-40-WIDE",
    "SOIC-8",
    "SOIC-14",
    "SOIC-16",
    "HEADER-1X2",
    "HEADER-1X3",
    "HEADER-1X4",
    "HEADER-1X6",
    "HEADER-2X3",
    "HEADER-2X5",
    "TERMINAL-2",
    "TERMINAL-3",
    "TACT-6X6",
    "RELAY-SPDT",
    "ARDUINO-UNO",
    "BLUE-PILL",
];

/// The parametric families and the names they accept.
pub const PATTERNS: &[&str] = &[
    "CHIP-<0402|0603|0805|1206|1210|2010|2512>",
    "AXIAL-<pitch mm 5.08..40>",
    "CERAMIC-<pitch mm 2..10>",
    "RADIAL-<pitch mm 1.5..10>-D<body diameter mm 3..35>",
    "DIP-<4..64 even>[-WIDE]",
    "SOIC-<8..28 even>",
    "HEADER-<1|2>X<1..40>",
    "TERMINAL-<2..12>",
];

/// Builds footprint `name` (case-insensitive) from its package rules.
pub fn by_name(name: &str) -> Result<Footprint> {
    let key = name.trim().to_ascii_uppercase();
    if key.is_empty() || key.len() > MAX_NAME {
        return Err(GeomError::Invalid(format!(
            "footprint name must have 1 to {MAX_NAME} characters"
        )));
    }
    let fp = match key.as_str() {
        "DO-35" => diode_axial(&key, 7_620, 700, 1_400, 3_800, 1_800),
        "DO-41" => diode_axial(&key, 10_160, 1_000, 2_000, 5_200, 2_700),
        "DO-201" => diode_axial(&key, 15_240, 1_400, 2_800, 9_500, 5_300),
        "SOD-123" => Some(sod123(&key)),
        "LED-3MM" => Some(led(&key, 3_000)),
        "LED-5MM" => Some(led(&key, 5_000)),
        "TO-92" => Some(to92(&key)),
        "TO-220" => Some(to220(&key)),
        "SOT-23" => Some(sot23(&key)),
        "SOT-223" => Some(sot223(&key)),
        "TACT-6X6" => Some(tact(&key)),
        "RELAY-SPDT" => Some(relay(&key)),
        "ARDUINO-UNO" => Some(arduino_uno(&key)),
        "BLUE-PILL" => Some(blue_pill(&key)),
        _ => family(&key),
    };
    fp.ok_or_else(|| {
        GeomError::Unsupported(format!(
            "footprint {:?} (the library has {} and the families {})",
            name.trim().chars().take(MAX_NAME).collect::<String>(),
            CATALOGUE.join(", "),
            PATTERNS.join(", ")
        ))
    })
}

fn family(key: &str) -> Option<Footprint> {
    let (head, rest) = key.split_once('-')?;
    match head {
        "CHIP" => chip(key, rest),
        "AXIAL" => {
            let pitch = parse_um(rest)?;
            (5_080..=40_000).contains(&pitch).then(|| axial(key, pitch))
        }
        "CERAMIC" => {
            let pitch = parse_um(rest)?;
            (2_000..=10_000)
                .contains(&pitch)
                .then(|| ceramic(key, pitch))
        }
        "RADIAL" => {
            let (p, d) = rest.split_once("-D")?;
            let (pitch, dia) = (parse_um(p)?, parse_um(d)?);
            ((1_500..=10_000).contains(&pitch)
                && (3_000..=35_000).contains(&dia)
                && dia >= pitch + 1_000)
                .then(|| radial(key, pitch, dia))
        }
        "DIP" => {
            let (n, wide) = match rest.strip_suffix("-WIDE") {
                Some(n) => (n, true),
                None => (rest, false),
            };
            let n = parse_count(n)?;
            (n % 2 == 0 && (4..=64).contains(&n)).then(|| dip(key, n, wide))
        }
        "SOIC" => {
            let n = parse_count(rest)?;
            (n % 2 == 0 && (8..=28).contains(&n)).then(|| soic(key, n))
        }
        "HEADER" => {
            let (rows, n) = rest.split_once('X')?;
            let (rows, n) = (parse_count(rows)?, parse_count(n)?);
            ((1..=2).contains(&rows) && (1..=40).contains(&n)).then(|| header(key, rows, n))
        }
        "TERMINAL" => {
            let n = parse_count(rest)?;
            (2..=12).contains(&n).then(|| terminal(key, n))
        }
        _ => None,
    }
}

/// Parses a decimal length in millimetres (at most three decimals) to
/// micrometres, exactly.
fn parse_um(s: &str) -> Option<i64> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if int.is_empty() || int.len() > 4 || frac.len() > 3 {
        return None;
    }
    if !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i64 = int.parse().ok()?;
    let mut digits = frac.bytes();
    for _ in 0..3 {
        let d = digits.next().map_or(0, |b| i64::from(b - b'0'));
        v = v * 10 + d;
    }
    Some(v)
}

fn parse_count(s: &str) -> Option<i64> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Running bounding box in nanometres.
#[derive(Default)]
struct Bounds(Option<(i64, i64, i64, i64)>);

impl Bounds {
    fn add_box(&mut self, c: Point, hw: i64, hh: i64) {
        let (x0, y0) = (c.x.0.saturating_sub(hw), c.y.0.saturating_sub(hh));
        let (x1, y1) = (c.x.0.saturating_add(hw), c.y.0.saturating_add(hh));
        self.0 = Some(match self.0 {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    }

    fn rect(&self) -> Option<Rect> {
        self.0.map(|(x0, y0, x1, y1)| Rect {
            min: Point::new(Nm(x0), Nm(y0)),
            max: Point::new(Nm(x1), Nm(y1)),
        })
    }
}

fn pt(x_um: i64, y_um: i64) -> Point {
    Point::new(Nm(x_um * 1_000), Nm(y_um * 1_000))
}

fn um(v: i64) -> Nm {
    Nm(v * 1_000)
}

/// Collects pads and drawings in micrometres; [`Builder::finish`] centres
/// the pads on the origin and adds the courtyard.
struct Builder {
    fp: Footprint,
    body: Bounds,
}

impl Builder {
    fn new(name: &str, description: String) -> Self {
        Self {
            fp: Footprint {
                name: name.to_owned(),
                pads: Vec::new(),
                silk: Vec::new(),
                courtyard: None,
                description,
            },
            body: Bounds::default(),
        }
    }

    fn pad(&mut self, name: &str, x: i64, y: i64, shape: PadShape, drill: Option<i64>) {
        self.fp.pads.push(Pad {
            name: name.to_owned(),
            at: pt(x, y),
            shape,
            drill: drill.map(um),
        });
    }

    /// Through-hole pad: pad 1 square, the others round.
    fn tht(&mut self, name: &str, x: i64, y: i64, size: i64, drill: i64, first: bool) {
        let shape = if first {
            PadShape::Rect {
                w: um(size),
                h: um(size),
            }
        } else {
            PadShape::Circle { d: um(size) }
        };
        self.pad(name, x, y, shape, Some(drill));
    }

    fn line(&mut self, x0: i64, y0: i64, x1: i64, y1: i64) {
        self.fp.silk.push(Silk::Line {
            a: pt(x0, y0),
            b: pt(x1, y1),
        });
    }

    fn rect(&mut self, x0: i64, y0: i64, x1: i64, y1: i64) {
        self.line(x0, y0, x1, y0);
        self.line(x1, y0, x1, y1);
        self.line(x1, y1, x0, y1);
        self.line(x0, y1, x0, y0);
    }

    fn circle(&mut self, x: i64, y: i64, r: i64) {
        self.fp.silk.push(Silk::Circle {
            c: pt(x, y),
            r: um(r),
        });
    }

    /// Arc of radius `r` from `from` to `to` degrees (counter-clockwise),
    /// drawn as 10° chords. Returns its end points.
    fn arc(&mut self, x: i64, y: i64, r: i64, from: i64, to: i64) -> ((i64, i64), (i64, i64)) {
        let at = |deg: i64| {
            let a = (deg as f64).to_radians();
            (
                x + (r as f64 * a.cos()).round() as i64,
                y + (r as f64 * a.sin()).round() as i64,
            )
        };
        let steps = ((to - from).abs() / 10).max(1);
        let mut prev = at(from);
        let first = prev;
        for k in 1..=steps {
            let next = at(from + (to - from) * k / steps);
            self.line(prev.0, prev.1, next.0, next.1);
            prev = next;
        }
        (first, prev)
    }

    fn body(&mut self, x0: i64, y0: i64, x1: i64, y1: i64) {
        self.body.add_box(
            pt((x0 + x1) / 2, (y0 + y1) / 2),
            um((x1 - x0).abs() / 2).0,
            um((y1 - y0).abs() / 2).0,
        );
    }

    fn finish(mut self) -> Footprint {
        let mut pads = Bounds::default();
        for p in &self.fp.pads {
            pads.add_box(p.at, 0, 0);
        }
        // Centre on the pads, rounded to 10 µm so pads stay on round
        // coordinates.
        let (dx, dy) = match pads.0 {
            Some((x0, y0, x1, y1)) => (
                -((x0 + x1) / 2 / 10_000) * 10_000,
                -((y0 + y1) / 2 / 10_000) * 10_000,
            ),
            None => (0, 0),
        };
        let mv = |p: Point| Point::new(Nm(p.x.0 + dx), Nm(p.y.0 + dy));
        for p in &mut self.fp.pads {
            p.at = mv(p.at);
        }
        for s in &mut self.fp.silk {
            match s {
                Silk::Line { a, b } => {
                    *a = mv(*a);
                    *b = mv(*b);
                }
                Silk::Circle { c, .. } => *c = mv(*c),
            }
        }
        let mut all = Bounds::default();
        if let Some(r) = self.fp.extent() {
            all.add_box(r.min, 0, 0);
            all.add_box(r.max, 0, 0);
        }
        if let Some(r) = self.body.rect() {
            all.add_box(mv(r.min), 0, 0);
            all.add_box(mv(r.max), 0, 0);
        }
        let grid = 50_000;
        let m = COURTYARD_MARGIN.0;
        self.fp.courtyard = all.rect().map(|r| Rect {
            min: Point::new(
                Nm((r.min.x.0 - m).div_euclid(grid) * grid),
                Nm((r.min.y.0 - m).div_euclid(grid) * grid),
            ),
            max: Point::new(
                Nm(-((-(r.max.x.0 + m)).div_euclid(grid) * grid)),
                Nm(-((-(r.max.y.0 + m)).div_euclid(grid) * grid)),
            ),
        });
        self.fp
    }
}

/// EIA chip sizes: code, body length and width in µm.
const CHIPS: [(&str, i64, i64); 7] = [
    ("0402", 1_000, 500),
    ("0603", 1_600, 800),
    ("0805", 2_000, 1_250),
    ("1206", 3_200, 1_600),
    ("1210", 3_200, 2_500),
    ("2010", 5_000, 2_500),
    ("2512", 6_300, 3_200),
];

/// Two-terminal chip: terminal length a quarter of the body (at most
/// 0.6 mm), pads that reach past the body ends, at least 0.3 mm apart.
fn chip(key: &str, code: &str) -> Option<Footprint> {
    let &(_, l, w) = CHIPS.iter().find(|c| c.0 == code)?;
    let mm = |v: i64| format!("{:.2}", v as f64 / 1000.0);
    let mut b = Builder::new(
        key,
        format!(
            "Chip resistor or capacitor, EIA {code} ({} × {} mm)",
            mm(l),
            mm(w)
        ),
    );
    let t = (l / 4).min(600);
    let gap = (l - 2 * t - 100).max(300);
    let len = t + 200 + 15 * l / 100;
    let h = (w + 150).max(600);
    let cx = (gap + len) / 2;
    for (name, x) in [("1", -cx), ("2", cx)] {
        b.pad(
            name,
            x,
            0,
            PadShape::Rect {
                w: um(len),
                h: um(h),
            },
            None,
        );
    }
    if l >= 1_600 {
        let y = h / 2 + 175;
        b.line(-l / 2 + 200, y, l / 2 - 200, y);
        b.line(-l / 2 + 200, -y, l / 2 - 200, -y);
    }
    b.body(-l / 2, -w / 2, l / 2, w / 2);
    Some(b.finish())
}

/// Axial leaded part lying flat: 0.8 mm holes, 1.6 mm pads.
fn axial(key: &str, pitch: i64) -> Footprint {
    let mut b = Builder::new(
        key,
        format!(
            "Axial leaded part (resistor, inductor), lead pitch {:.2} mm",
            pitch as f64 / 1000.0
        ),
    );
    let l = (pitch - 3_600).max(2_000);
    let d = if pitch >= 12_700 { 3_000 } else { 2_400 };
    b.tht("1", -pitch / 2, 0, 1_600, 800, true);
    b.tht("2", pitch / 2, 0, 1_600, 800, false);
    b.rect(-l / 2, -d / 2, l / 2, d / 2);
    let lead = pitch / 2 - 1_100;
    if lead > l / 2 {
        b.line(-lead, 0, -l / 2, 0);
        b.line(l / 2, 0, lead, 0);
    }
    b.body(-l / 2, -d / 2, l / 2, d / 2);
    b.finish()
}

/// Axial diode: pad 1 (square) is the cathode, marked by the band.
fn diode_axial(key: &str, pitch: i64, drill: i64, pad: i64, l: i64, d: i64) -> Option<Footprint> {
    let mut b = Builder::new(
        key,
        format!(
            "Axial diode {key}, lead pitch {:.2} mm; pad 1 is the cathode",
            pitch as f64 / 1000.0
        ),
    );
    b.tht("1", -pitch / 2, 0, pad, drill, true);
    b.tht("2", pitch / 2, 0, pad, drill, false);
    b.rect(-l / 2, -d / 2, l / 2, d / 2);
    for x in [-l / 2 + l / 8, -l / 2 + l / 8 + 150] {
        b.line(x, -d / 2, x, d / 2);
    }
    let lead = pitch / 2 - pad / 2 - 300;
    if lead > l / 2 {
        b.line(-lead, 0, -l / 2, 0);
        b.line(l / 2, 0, lead, 0);
    }
    b.body(-l / 2, -d / 2, l / 2, d / 2);
    Some(b.finish())
}

fn sod123(key: &str) -> Footprint {
    let mut b = Builder::new(key, "SMD diode SOD-123; pad 1 is the cathode".into());
    let pad = PadShape::Rect {
        w: um(900),
        h: um(1_200),
    };
    b.pad("1", -1_650, 0, pad, None);
    b.pad("2", 1_650, 0, pad, None);
    b.line(-1_000, 900, 1_000, 900);
    b.line(-1_000, -900, 1_000, -900);
    b.line(-2_400, -700, -2_400, 700);
    b.body(-1_350, -800, 1_350, 800);
    b.finish()
}

/// Two-lead capacitor with a rectangular (disc or multilayer) body.
fn ceramic(key: &str, pitch: i64) -> Footprint {
    let mut b = Builder::new(
        key,
        format!(
            "Ceramic capacitor, lead pitch {:.2} mm",
            pitch as f64 / 1000.0
        ),
    );
    b.tht("1", -pitch / 2, 0, 1_600, 800, false);
    b.tht("2", pitch / 2, 0, 1_600, 800, false);
    let x = pitch / 2 + 1_100;
    b.rect(-x, -1_350, x, 1_350);
    b.body(-x, -1_250, x, 1_250);
    b.finish()
}

/// Upright cylinder (electrolytic capacitor): pad 1 (square) is `+`.
fn radial(key: &str, pitch: i64, dia: i64) -> Footprint {
    let mut b = Builder::new(
        key,
        format!(
            "Radial part (electrolytic capacitor), pitch {:.2} mm, body Ø{:.1} mm; pad 1 is +",
            pitch as f64 / 1000.0,
            dia as f64 / 1000.0
        ),
    );
    let (drill, pad) = if pitch <= 2_500 {
        (800, 1_600)
    } else {
        (1_000, 1_800)
    };
    b.tht("1", -pitch / 2, 0, pad, drill, true);
    b.tht("2", pitch / 2, 0, pad, drill, false);
    let r = dia / 2 + 100;
    b.circle(0, 0, r);
    // `+` left of the body.
    let (px, py) = (-r - 800, 0);
    b.line(px - 400, py, px + 400, py);
    b.line(px, py - 400, px, py + 400);
    b.body(-dia / 2, -dia / 2, dia / 2, dia / 2);
    b.finish()
}

/// Round LED with a flat on the cathode side; pad 1 (square) is the
/// cathode.
fn led(key: &str, dia: i64) -> Footprint {
    let mut b = Builder::new(
        key,
        format!(
            "Round LED Ø{} mm, lead pitch 2.54 mm; pad 1 is the cathode",
            dia / 1000
        ),
    );
    b.tht("1", -1_270, 0, 1_800, 900, true);
    b.tht("2", 1_270, 0, 1_800, 900, false);
    let r = (dia / 2 + 150).max(2_700);
    let (a, e) = b.arc(0, 0, r, -150, 150);
    b.line(e.0, e.1, a.0, a.1);
    b.body(-dia / 2, -dia / 2, dia / 2, dia / 2);
    b.finish()
}

/// TO-92 with straight leads in line (1.27 mm), flat face to -y.
fn to92(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "TO-92, leads in line at 1.27 mm, flat face down; pad 1 on the left".into(),
    );
    let pad = |w, h| PadShape::Oval { w: um(w), h: um(h) };
    b.pad(
        "1",
        -1_270,
        0,
        PadShape::Rect {
            w: um(1_050),
            h: um(1_500),
        },
        Some(700),
    );
    b.pad("2", 0, 0, pad(1_050, 1_500), Some(700));
    b.pad("3", 1_270, 0, pad(1_050, 1_500), Some(700));
    let (a, e) = b.arc(0, 0, 2_500, -40, 220);
    b.line(e.0, e.1, a.0, a.1);
    b.body(-2_400, -1_600, 2_400, 2_500);
    b.finish()
}

/// TO-220 standing upright, leads at 2.54 mm, tab at the back (+y).
fn to220(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "TO-220 upright, leads at 2.54 mm, metal tab at the back; pad 1 on the left".into(),
    );
    let oval = PadShape::Oval {
        w: um(1_800),
        h: um(2_600),
    };
    b.pad(
        "1",
        -2_540,
        0,
        PadShape::Rect {
            w: um(1_800),
            h: um(2_600),
        },
        Some(1_100),
    );
    b.pad("2", 0, 0, oval, Some(1_100));
    b.pad("3", 2_540, 0, oval, Some(1_100));
    b.rect(-5_200, -1_900, 5_200, 2_800);
    b.line(-5_200, 1_500, 5_200, 1_500);
    b.body(-5_000, -1_800, 5_000, 2_700);
    b.finish()
}

fn sot23(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "SOT-23: pads 1 and 2 on the lower edge, 3 on the upper".into(),
    );
    let pad = PadShape::Rect {
        w: um(900),
        h: um(800),
    };
    b.pad("1", -950, -1_100, pad, None);
    b.pad("2", 950, -1_100, pad, None);
    b.pad("3", 0, 1_100, pad, None);
    b.line(-1_600, -400, -1_600, 400);
    b.line(1_600, -400, 1_600, 400);
    b.body(-1_450, -650, 1_450, 650);
    b.finish()
}

fn sot223(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "SOT-223: pads 1 to 3 on the lower edge, the tab is joined to pad 2".into(),
    );
    let pin = PadShape::Rect {
        w: um(1_200),
        h: um(2_000),
    };
    for (n, x) in [("1", -2_300), ("2", 0), ("3", 2_300)] {
        b.pad(n, x, -3_150, pin, None);
    }
    b.pad(
        "2",
        0,
        3_150,
        PadShape::Rect {
            w: um(3_600),
            h: um(2_000),
        },
        None,
    );
    b.line(-3_400, -1_300, -3_400, 1_300);
    b.line(3_400, -1_300, 3_400, 1_300);
    b.body(-3_250, -1_750, 3_250, 1_750);
    b.finish()
}

/// Pin `i` (0-based) of a dual-row package: down the left side from the
/// top, then up the right side.
fn dual_row(i: i64, n: i64, pitch: i64, row: i64) -> (i64, i64) {
    let half = n / 2;
    let top = (half - 1) * pitch / 2;
    if i < half {
        (-row, top - i * pitch)
    } else {
        (row, top - (n - 1 - i) * pitch)
    }
}

fn dip(key: &str, n: i64, wide: bool) -> Footprint {
    let row = if wide { 7_620 } else { 3_810 };
    let mut b = Builder::new(
        key,
        format!(
            "DIP-{n}, {} mm rows, pitch 2.54 mm; pin 1 top left",
            if wide { "15.24" } else { "7.62" }
        ),
    );
    for i in 0..n {
        let (x, y) = dual_row(i, n, 2_540, row);
        let shape = if i == 0 {
            PadShape::Rect {
                w: um(2_000),
                h: um(1_600),
            }
        } else {
            PadShape::Oval {
                w: um(2_000),
                h: um(1_600),
            }
        };
        b.pad(&(i + 1).to_string(), x, y, shape, Some(800));
    }
    let top = (n / 2) * 2_540 / 2;
    let x = row - 1_300;
    b.line(-x, -top, x, -top);
    b.line(x, -top, x, top);
    b.line(-x, top, -x, -top);
    let (a, e) = b.arc(0, top, 650, 180, 360);
    b.line(-x, top, a.0, a.1);
    b.line(e.0, e.1, x, top);
    b.body(-x, -top, x, top);
    b.finish()
}

fn soic(key: &str, n: i64) -> Footprint {
    let wide = n > 16;
    let (row, body) = if wide { (4_650, 7_500) } else { (2_700, 3_900) };
    let mut b = Builder::new(
        key,
        format!(
            "SOIC-{n}, {} mm body, pitch 1.27 mm; pin 1 top left",
            if wide { "7.5" } else { "3.9" }
        ),
    );
    let pad = PadShape::Rect {
        w: um(1_550),
        h: um(600),
    };
    for i in 0..n {
        let (x, y) = dual_row(i, n, 1_270, row);
        b.pad(&(i + 1).to_string(), x, y, pad, None);
    }
    let top = (n / 2 - 1) * 1_270 / 2;
    let edge = top + 300 + 400;
    b.line(-body / 2, edge, body / 2, edge);
    b.line(-body / 2, -edge, body / 2, -edge);
    b.circle(-row - 1_200, top, 200);
    b.body(
        -body / 2,
        -(n / 2) * 1_270 / 2,
        body / 2,
        (n / 2) * 1_270 / 2,
    );
    b.finish()
}

/// Pin header at 2.54 mm: one column, or two with odd pins on the left.
fn header(key: &str, rows: i64, n: i64) -> Footprint {
    let mut b = Builder::new(
        key,
        format!("Pin header {rows} × {n}, pitch 2.54 mm; pin 1 top left"),
    );
    for i in 0..n {
        let y = (n - 1) * 2_540 / 2 - i * 2_540;
        for r in 0..rows {
            let x = if rows == 1 { 0 } else { -1_270 + r * 2_540 };
            let pin = i * rows + r + 1;
            b.tht(&pin.to_string(), x, y, 1_700, 1_000, pin == 1);
        }
    }
    let (x, y) = (rows * 1_270, n * 1_270);
    b.rect(-x, -y, x, y);
    b.body(-x, -y, x, y);
    b.finish()
}

/// Screw terminal block at 5.08 mm, wires enter from -y.
fn terminal(key: &str, n: i64) -> Footprint {
    let mut b = Builder::new(
        key,
        format!("Screw terminal block, {n} ways, pitch 5.08 mm; wires enter from below"),
    );
    for i in 0..n {
        let x = i * 5_080 - (n - 1) * 5_080 / 2;
        b.tht(&(i + 1).to_string(), x, 0, 2_600, 1_300, i == 0);
    }
    let x = n * 2_540;
    b.rect(-x, -4_000, x, 4_200);
    b.line(-x, -2_600, x, -2_600);
    b.body(-x, -4_000, x, 4_200);
    b.finish()
}

/// 6 × 6 mm tactile switch: the two legs on each side are joined, so the
/// pads come in pairs named 1 and 2.
fn tact(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "Tactile push button 6 × 6 mm; the two pads named 1 (and 2) are joined inside".into(),
    );
    b.tht("1", -3_250, 2_250, 1_800, 1_000, true);
    b.tht("1", 3_250, 2_250, 1_800, 1_000, false);
    b.tht("2", -3_250, -2_250, 1_800, 1_000, false);
    b.tht("2", 3_250, -2_250, 1_800, 1_000, false);
    b.rect(-3_000, -3_000, 3_000, 3_000);
    b.circle(0, 0, 1_750);
    b.body(-3_000, -3_000, 3_000, 3_000);
    b.finish()
}

/// Small changeover relay: coil pads A1/A2, contact pads COM, NO, NC.
fn relay(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "Changeover relay, 5 pins: coil A1/A2, contacts COM, NO, NC".into(),
    );
    b.tht("COM", 0, 0, 2_600, 1_300, false);
    b.tht("A1", 2_000, -6_000, 2_600, 1_300, true);
    b.tht("A2", 2_000, 6_000, 2_600, 1_300, false);
    b.tht("NC", 14_200, -6_000, 2_600, 1_300, false);
    b.tht("NO", 14_200, 6_000, 2_600, 1_300, false);
    b.rect(-1_900, -7_900, 17_300, 7_900);
    b.body(-1_800, -7_800, 17_200, 7_800);
    b.finish()
}

/// Arduino Uno R3 headers seen from above, for a board the Uno plugs into
/// (a shield). Positions are the published header grid in thousandths of
/// an inch from the board's corner; D8 … SCL sit 0.16 in after D7, not
/// 0.1 in. SDA and SCL are joined to A4 and A5 on the board and the three
/// GND pins to each other, so those pads share a name.
fn arduino_uno(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "Arduino Uno R3 headers (shield side): 32 pins on the Uno's own grid, 68.6 × 53.3 mm board"
            .into(),
    );
    let mut row = |names: &[&str], x: i64, step: i64, y: i64| {
        for (name, k) in names.iter().zip(0i64..) {
            let first = *name == "NC";
            b.tht(name, mil(x + step * k), mil(y), 1_700, 1_000, first);
        }
    };
    let power = ["NC", "IOREF", "RESET", "3V3", "5V", "GND", "GND", "VIN"];
    row(&power, 1_100, 100, 100);
    row(&["A0", "A1", "A2", "A3", "A4", "A5"], 2_000, 100, 100);
    let low = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];
    row(&low, 2_500, -100, 2_000);
    let high = [
        "D8", "D9", "D10", "D11", "D12", "D13", "GND", "AREF", "A4", "A5",
    ];
    row(&high, 1_640, -100, 2_000);
    b.rect(0, 0, mil(2_700), mil(2_100));
    b.body(0, 0, mil(2_700), mil(2_100));
    b.finish()
}

/// Blue Pill board seen from above, its USB connector at the top: two
/// rows of 20 pins, 2.54 mm apart in the row and 15.24 mm (0.6 in, as a
/// wide DIP) between the rows; the board is 23 × 53 mm. Pins the part has
/// more than once share a name, as on the Uno. The orders were compared in
/// two published pinouts. The upper right corner pin is GND on some boards
/// and the USB's 5 V on others, so it stays unconnected (`NC`).
fn blue_pill(key: &str) -> Footprint {
    let mut b = Builder::new(
        key,
        "Blue Pill board (STM32F103C8): two rows of 20 pins, 15.24 mm apart, 23 × 53 mm board"
            .into(),
    );
    const LEFT: [&str; 20] = [
        "PB12", "PB13", "PB14", "PB15", "PA8", "PA9", "PA10", "PA11", "PA12", "PA15", "PB3", "PB4",
        "PB5", "PB6", "PB7", "PB8", "PB9", "5V", "GND", "3V3",
    ];
    const RIGHT: [&str; 20] = [
        "NC", "GND", "3V3", "RESET", "PB11", "PB10", "PB1", "PB0", "PA7", "PA6", "PA5", "PA4",
        "PA3", "PA2", "PA1", "PA0", "PC15", "PC14", "PC13", "VBAT",
    ];
    for (names, x) in [(LEFT, 0), (RIGHT, 600)] {
        for (name, k) in names.iter().zip(0i64..) {
            let first = x == 0 && k == 0;
            b.tht(name, mil(x), mil(-100 * k), 1_700, 1_000, first);
        }
    }
    // The board reaches 3.88 mm past the rows and 2.37 mm past their ends.
    let (left, right) = (-3_880, mil(600) + 3_880);
    let (bottom, top) = (mil(-1_900) - 2_370, 2_370);
    b.rect(left, bottom, right, top);
    b.body(left, bottom, right, top);
    b.finish()
}

/// Thousandths of an inch in micrometres.
fn mil(v: i64) -> i64 {
    v * 254 / 10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap(a: &Pad, b: &Pad) -> f64 {
        let (aw, ah) = a.shape.size();
        let (bw, bh) = b.shape.size();
        let dx = (a.at.x.0 - b.at.x.0).abs() as f64 - (aw.0 + bw.0) as f64 / 2.0;
        let dy = (a.at.y.0 - b.at.y.0).abs() as f64 - (ah.0 + bh.0) as f64 / 2.0;
        dx.max(dy)
    }

    #[test]
    fn every_catalogue_footprint_builds_with_clear_pads() {
        for name in CATALOGUE {
            let fp = by_name(name).unwrap();
            assert_eq!(&fp.name, name);
            assert!(!fp.pads.is_empty(), "{name}");
            assert!(!fp.description.is_empty(), "{name}");
            let court = fp.courtyard.unwrap();
            for (i, a) in fp.pads.iter().enumerate() {
                assert!(court.contains(a.at), "{name}");
                if let Some(d) = a.drill {
                    let (w, h) = a.shape.size();
                    // At least 0.15 mm of copper around every hole.
                    assert!(w.0.min(h.0) - d.0 >= 300_000, "{name} pad {}", a.name);
                }
                for b in fp.pads.iter().skip(i + 1) {
                    // Pads of different pins at least 0.2 mm apart.
                    if a.name != b.name {
                        assert!(gap(a, b) >= 200_000.0, "{name} {} {}", a.name, b.name);
                    }
                }
            }
            // Origin at the centre of the pads.
            let xs: Vec<i64> = fp.pads.iter().map(|p| p.at.x.0).collect();
            let mid = (xs.iter().min().unwrap() + xs.iter().max().unwrap()) / 2;
            assert!(mid.abs() <= 10_000, "{name} {mid}");
        }
    }

    #[test]
    fn families_follow_their_rules() {
        let dip = by_name("dip-8").unwrap();
        assert_eq!(dip.name, "DIP-8");
        let at = |n: &str| dip.pads.iter().find(|p| p.name == n).unwrap().at;
        // Pin 1 top left, 4 bottom left, 5 bottom right, 8 top right.
        assert_eq!(at("1"), pt(-3_810, 3_810));
        assert_eq!(at("4"), pt(-3_810, -3_810));
        assert_eq!(at("5"), pt(3_810, -3_810));
        assert_eq!(at("8"), pt(3_810, 3_810));
        assert_eq!(by_name("DIP-40-WIDE").unwrap().pads.len(), 40);
        let h = by_name("HEADER-2X5").unwrap();
        assert_eq!(h.pad_names().len(), 10);
        let uno = by_name("arduino-uno").unwrap();
        assert_eq!(uno.pads.len(), 32);
        let at = |n: &str| uno.pads.iter().find(|p| p.name == n).unwrap().at;
        // The gap between D7 and D8, and the rows 1.9 in apart.
        assert_eq!(at("D7").x.0 - at("D8").x.0, 4_064_000);
        assert_eq!(at("D0").y.0 - at("A5").y.0, 48_260_000);
        assert_eq!(at("D0").x, at("A5").x);
        let pill = by_name("blue-pill").unwrap();
        assert_eq!(pill.pads.len(), 40);
        let at = |n: &str| pill.pads.iter().find(|p| p.name == n).unwrap().at;
        // Seen from above with the USB end up, PB12 is at the top left and
        // the backup supply at the bottom right.
        assert_eq!(at("PC13").x.0 - at("PB12").x.0, 15_240_000);
        assert_eq!(at("PB12").y.0 - at("VBAT").y.0, 48_260_000);
        // The supplies face the battery side: 3V3 – VBAT, 5V – PC14.
        assert_eq!(at("3V3").y, at("VBAT").y);
        assert_eq!(at("5V").y, at("PC14").y);
        let axial = by_name("AXIAL-10.16").unwrap();
        let xs: Vec<i64> = axial.pads.iter().map(|p| p.at.x.0).collect();
        assert_eq!(xs, vec![-5_080_000, 5_080_000]);
        let r = by_name("RADIAL-2.5-D6.3").unwrap();
        assert!(r.description.contains("6.3"));
        assert_eq!(by_name("TACT-6X6").unwrap().pad_names(), vec!["1", "2"]);
        assert!(by_name("CHIP-0805").unwrap().is_smd());
        assert!(!by_name("TO-92").unwrap().is_smd());
        for bad in [
            "",
            "DIP-7",
            "DIP-66",
            "AXIAL-1",
            "AXIAL-x",
            "AXIAL-10.1234",
            "RADIAL-5.0-D5",
            "HEADER-3X2",
            "CHIP-0201",
            "SOIC-30",
            "TERMINAL-1",
            "QFN-32",
            &"A".repeat(200),
        ] {
            let e = by_name(bad).unwrap_err().to_string();
            assert!(!e.is_empty(), "{bad}");
        }
        assert!(
            by_name("QFN-32")
                .unwrap_err()
                .to_string()
                .starts_with("not yet supported: footprint")
        );
    }

    #[test]
    fn building_is_deterministic() {
        for name in CATALOGUE {
            assert_eq!(by_name(name).unwrap(), by_name(name).unwrap());
        }
    }
}
