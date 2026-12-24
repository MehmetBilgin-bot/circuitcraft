//! Drawing geometry shared by the schematic editor and printed output:
//! symbol bounds, wire routes, part label anchors and the drawing sheet.
//!
//! Display only (AGENTS.md rule 6): netlists, ERC and simulation never
//! depend on anything here. Coordinates are schematic grid units (0.1 in,
//! [`MM_PER_UNIT`] millimetres), y pointing down.

use crate::component_symbol;
use cc_doc::{Component, ComponentKind, PinRef, Schematic};
use cc_pcb_geom::symbol::{LABEL_CHAR_WIDTH, SymShape};

/// Axis-aligned box in grid units (`min` top-left, `max` bottom-right).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: (f32, f32),
    pub max: (f32, f32),
}

impl Bounds {
    /// Box of size `(w, h)` centred on `c`.
    pub fn centred(c: (f32, f32), (w, h): (f32, f32)) -> Self {
        Self {
            min: (c.0 - w * 0.5, c.1 - h * 0.5),
            max: (c.0 + w * 0.5, c.1 + h * 0.5),
        }
    }

    /// Box with corner `min` and size `(w, h)`.
    pub fn sized(min: (f32, f32), (w, h): (f32, f32)) -> Self {
        Self {
            min,
            max: (min.0 + w, min.1 + h),
        }
    }

    /// Smallest box holding both points.
    pub fn spanning(a: (f32, f32), b: (f32, f32)) -> Self {
        Self {
            min: (a.0.min(b.0), a.1.min(b.1)),
            max: (a.0.max(b.0), a.1.max(b.1)),
        }
    }

    pub fn width(&self) -> f32 {
        self.max.0 - self.min.0
    }

    pub fn height(&self) -> f32 {
        self.max.1 - self.min.1
    }

    pub fn center(&self) -> (f32, f32) {
        (
            (self.min.0 + self.max.0) * 0.5,
            (self.min.1 + self.max.1) * 0.5,
        )
    }

    pub fn area(&self) -> f32 {
        self.width() * self.height()
    }

    /// Both sides longer than zero.
    pub fn is_positive(&self) -> bool {
        self.width() > 0.0 && self.height() > 0.0
    }

    /// Whether `p` lies inside or on the edge.
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        self.min.0 <= x && x <= self.max.0 && self.min.1 <= y && y <= self.max.1
    }

    pub fn extend(&mut self, (x, y): (f32, f32)) {
        self.min = (self.min.0.min(x), self.min.1.min(y));
        self.max = (self.max.0.max(x), self.max.1.max(y));
    }

    pub fn union(self, o: Self) -> Self {
        Self {
            min: (self.min.0.min(o.min.0), self.min.1.min(o.min.1)),
            max: (self.max.0.max(o.max.0), self.max.1.max(o.max.1)),
        }
    }

    /// Grows every side by `m` (shrinks for negative `m`).
    pub fn expand(self, m: f32) -> Self {
        Self {
            min: (self.min.0 - m, self.min.1 - m),
            max: (self.max.0 + m, self.max.1 + m),
        }
    }

    pub fn shrink(self, m: f32) -> Self {
        self.expand(-m)
    }
}

/// World-space bounding box of a component's symbol (shapes, pins and an
/// approximate box for its upright text).
pub fn component_bounds(sch: &Schematic, c: &Component) -> Bounds {
    let at = |x: f32, y: f32| c.place((x, y));
    let mut r = Bounds::centred(c.position, (1.0, 1.0));
    if let Some(s) = component_symbol(sch, c) {
        for shape in &s.shapes {
            match shape {
                SymShape::Polyline(pts) | SymShape::Fill(pts) => {
                    for q in pts {
                        r.extend(at(q.x, q.y));
                    }
                }
                SymShape::Circle { center, radius } => {
                    let m = at(center.x, center.y);
                    r = r.union(Bounds::centred(m, (radius * 2.0, radius * 2.0)));
                }
                SymShape::Text { at: t, text, align } => {
                    let w = text.chars().count() as f32 * LABEL_CHAR_WIDTH;
                    let x0 = t.x - w * (f32::from(*align) + 1.0) * 0.5;
                    for (x, y) in [(x0, t.y - 0.5), (x0 + w, t.y + 0.5)] {
                        r.extend(at(x, y));
                    }
                }
            }
        }
        for p in &s.pins {
            r.extend(at(p.at.x, p.at.y));
        }
    }
    r
}

/// World position of `component.pin`, if both exist.
pub fn pin_world(sch: &Schematic, pin: &PinRef) -> Option<(f32, f32)> {
    let c = sch.components.get(&pin.component)?;
    let s = component_symbol(sch, c)?;
    let pp = s.pins.iter().find(|q| q.name == pin.pin)?;
    Some(c.place((pp.at.x, pp.at.y)))
}

/// Whether the axis-aligned segment `a`–`b` passes through the inside of `r`.
fn crosses(r: Bounds, a: (f32, f32), b: (f32, f32)) -> bool {
    let seg = Bounds::spanning(a, b);
    seg.max.0 > r.min.0 && seg.min.0 < r.max.0 && seg.max.1 > r.min.1 && seg.min.1 < r.max.1
}

/// L route for a wire from `a` to `b`: horizontal first unless vertical
/// first passes through fewer component bodies.
pub fn route(sch: &Schematic, a: (f32, f32), b: (f32, f32)) -> [(f32, f32); 3] {
    let h = [a, (b.0, a.1), b];
    let v = [a, (a.0, b.1), b];
    let bodies: Vec<Bounds> = sch
        .components
        .values()
        // Wires cross a bus and end at its entries.
        .filter(|c| !matches!(c.kind, ComponentKind::Bus | ComponentKind::BusEntry))
        .map(|c| component_bounds(sch, c).shrink(0.4))
        .filter(Bounds::is_positive)
        .collect();
    let cost = |[p, m, q]: [(f32, f32); 3]| -> usize {
        bodies
            .iter()
            .map(|r| usize::from(crosses(*r, p, m)) + usize::from(crosses(*r, m, q)))
            .sum()
    };
    if cost(v) < cost(h) { v } else { h }
}

/// Polyline of a wire from `a` to `b` through `corners`: each leg between
/// two consecutive points is an L route (see [`route`]).
pub fn wire_path(
    sch: &Schematic,
    a: (f32, f32),
    b: (f32, f32),
    corners: &[(f32, f32)],
) -> Vec<(f32, f32)> {
    let mut anchors = Vec::with_capacity(corners.len() + 2);
    anchors.push(a);
    anchors.extend_from_slice(corners);
    anchors.push(b);
    let mut out = vec![a];
    for leg in anchors.windows(2) {
        if let (Some(&p), Some(&q)) = (leg.first(), leg.get(1)) {
            let [_, mid, end] = route(sch, p, q);
            for pt in [mid, end] {
                if out.last() != Some(&pt) {
                    out.push(pt);
                }
            }
        }
    }
    out
}

/// Pins where two or more wires end: drawn with a junction dot on paper.
pub fn junctions(sch: &Schematic) -> Vec<(f32, f32)> {
    let mut ends: std::collections::BTreeMap<(&str, &str), usize> = Default::default();
    for conn in &sch.connections {
        for p in [&conn.a, &conn.b] {
            *ends
                .entry((p.component.as_str(), p.pin.as_str()))
                .or_default() += 1;
        }
    }
    ends.into_iter()
        .filter(|(_, n)| *n >= 2)
        .filter_map(|((component, pin), _)| {
            pin_world(
                sch,
                &PinRef {
                    component: component.to_owned(),
                    pin: pin.to_owned(),
                },
            )
        })
        .collect()
}

/// Width of a bus line in grid units (about 0.8 mm).
pub const BUS_WIDTH: f32 = 0.32;

/// Height of part and net labels in grid units (about 2 mm).
pub const LABEL_SIZE: f32 = 0.8;
/// Longest value label drawn on the sheet, in characters.
pub const MAX_LABEL_CHARS: usize = 16;

/// A value shortened for the sheet (`…` after 15 characters).
pub fn sheet_value(v: &str) -> std::borrow::Cow<'_, str> {
    if v.chars().count() > MAX_LABEL_CHARS {
        let head: String = v.chars().take(MAX_LABEL_CHARS - 1).collect();
        format!("{head}…").into()
    } else {
        v.into()
    }
}

/// Offset from a part's position to the left end of its reference/value
/// labels (the reference sits above this point, the value below).
pub fn label_offset(kind: ComponentKind, rotation: u16) -> (f32, f32) {
    if kind == ComponentKind::OpAmp {
        // Below the triangle, clear of the inputs, the output and
        // feedback parts above.
        return cc_doc::rotate_local((-0.5, 3.4), rotation);
    }
    if kind == ComponentKind::OpAmpReal {
        // As for the op-amp, right of the V- lead.
        return cc_doc::rotate_local((0.6, 3.4), rotation);
    }
    if kind == ComponentKind::Relay {
        // Right of the coil and the contacts, which reach 3.8 grid units
        // from the centre in every rotation.
        return (4.4, 0.0);
    }
    if matches!(kind, ComponentKind::Npn | ComponentKind::Pnp) || kind.is_mosfet() {
        // Right of the envelope circle; turned, above the base lead; with
        // a bulk pin, above the bulk lead.
        let dy = if rotation != 0 {
            -2.4
        } else if kind.pins().contains(&"B") && kind.is_mosfet() {
            -1.4
        } else {
            0.0
        };
        return (2.6, dy);
    }
    if rotation.is_multiple_of(180) {
        (2.0, 0.0)
    } else {
        (-1.5, 2.0)
    }
}

/// Where a part's labels start: [`label_offset`], or above the top-left
/// corner of a box with pins on its sides (a subcircuit or sheet block,
/// an Arduino Uno).
pub fn label_anchor(sch: &Schematic, c: &Component) -> (f32, f32) {
    if matches!(
        c.kind,
        ComponentKind::Subcircuit | ComponentKind::Sheet | ComponentKind::ArduinoUno
    ) {
        let b = component_bounds(sch, c);
        return (b.min.0 + 1.0, b.min.1 - 1.2);
    }
    let (dx, dy) = label_offset(c.kind, c.rotation);
    (c.position.0 + dx, c.position.1 + dy)
}

/// Horizontal anchor of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

/// Vertical anchor of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

/// Anchor of a symbol's text (always drawn upright) once the symbol is
/// turned by `rotation`: `align` -1 starts the text at its point, 1 ends
/// it there, 0 centres it.
pub fn symbol_text_anchor(align: i8, rotation: u16) -> (HAlign, VAlign) {
    if align == 0 {
        return (HAlign::Center, VAlign::Center);
    }
    let (ix, iy) = cc_doc::rotate_local((-f32::from(align), 0.0), rotation);
    if ix > 0.5 {
        (HAlign::Left, VAlign::Center)
    } else if ix < -0.5 {
        (HAlign::Right, VAlign::Center)
    } else if iy > 0.5 {
        (HAlign::Center, VAlign::Top)
    } else {
        (HAlign::Center, VAlign::Bottom)
    }
}

/// Millimetres per schematic grid unit (0.1 in).
pub const MM_PER_UNIT: f32 = 2.54;

/// Standard drawing sheets (ISO 216 A series, landscape).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetSize {
    A4,
    A3,
    A2,
    A1,
    A0,
}

impl SheetSize {
    pub const ALL: [Self; 5] = [Self::A4, Self::A3, Self::A2, Self::A1, Self::A0];

    pub fn name(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::A2 => "A2",
            Self::A1 => "A1",
            Self::A0 => "A0",
        }
    }

    /// Width and height in millimetres, landscape.
    pub fn mm(self) -> (f32, f32) {
        match self {
            Self::A4 => (297.0, 210.0),
            Self::A3 => (420.0, 297.0),
            Self::A2 => (594.0, 420.0),
            Self::A1 => (841.0, 594.0),
            Self::A0 => (1189.0, 841.0),
        }
    }

    /// Width and height in grid units.
    pub fn units(self) -> (f32, f32) {
        let (w, h) = self.mm();
        (w / MM_PER_UNIT, h / MM_PER_UNIT)
    }
}

/// Inset of the drawing frame from the sheet edge (10 mm).
pub const FRAME_INSET: f32 = 10.0 / MM_PER_UNIT;
/// Width of one reference zone along the frame (50 mm).
pub const ZONE: f32 = 50.0 / MM_PER_UNIT;
/// Title block in the lower right corner of the frame (170 mm x 32 mm;
/// ISO 7200 asks for at most 180 mm width).
pub const TITLE_BLOCK: (f32, f32) = (170.0 / MM_PER_UNIT, 32.0 / MM_PER_UNIT);
/// Zone row letters: capitals without I and O, which read like 1 and 0.
const ZONE_LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";

/// Default top-left corner of the sheet (grid units). Parts further left or
/// up move it in steps of [`SHEET_STEP`], so the sheet stays put while
/// parts are edited inside it.
const SHEET_ANCHOR: f32 = -20.0;
const SHEET_STEP: f32 = 20.0;
/// Clearance between the parts and the drawing frame.
const SHEET_CLEARANCE: f32 = 2.0;

/// The drawing sheet behind the schematic (display and print only: the
/// sheet is not part of the document and never affects netlists or checks).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    pub size: SheetSize,
    /// Sheet outline in grid units.
    pub rect: Bounds,
}

impl Sheet {
    /// Drawing frame (border line inside the sheet edge).
    pub fn frame(&self) -> Bounds {
        self.rect.shrink(FRAME_INSET)
    }

    pub fn title_block(&self) -> Bounds {
        let f = self.frame();
        Bounds {
            min: (f.max.0 - TITLE_BLOCK.0, f.max.1 - TITLE_BLOCK.1),
            max: f.max,
        }
    }

    /// Number of reference zones across and down the frame.
    pub fn zones(&self) -> (usize, usize) {
        let f = self.frame();
        let n = |len: f32| ((len / ZONE).round() as usize).max(1);
        (n(f.width()), n(f.height()))
    }

    /// Zone reference (`"B3"`) of a world position inside the frame.
    pub fn zone_of(&self, (x, y): (f32, f32)) -> Option<String> {
        let f = self.frame();
        if !f.contains((x, y)) {
            return None;
        }
        let (cols, rows) = self.zones();
        let col = (((x - f.min.0) / f.width()) * cols as f32) as usize;
        let row = (((y - f.min.1) / f.height()) * rows as f32) as usize;
        Some(format!(
            "{}{}",
            zone_letter(row.min(rows.saturating_sub(1)))?,
            col.min(cols.saturating_sub(1)) + 1
        ))
    }
}

/// Letter of zone row `i` (`A` at the top).
pub fn zone_letter(i: usize) -> Option<char> {
    ZONE_LETTERS.get(i).map(|b| char::from(*b))
}

/// The smallest standard sheet that holds every part with a margin.
pub fn sheet_for(sch: &Schematic) -> Sheet {
    let bounds = sch
        .components
        .values()
        .map(|c| component_bounds(sch, c))
        .reduce(Bounds::union);
    let pad = FRAME_INSET + SHEET_CLEARANCE;
    let mut min = (SHEET_ANCHOR, SHEET_ANCHOR);
    if let Some(b) = bounds {
        let down = |v: f32| (v / SHEET_STEP).floor() * SHEET_STEP;
        min.0 = min.0.min(down(b.min.0 - pad));
        min.1 = min.1.min(down(b.min.1 - pad));
    }
    let fits = |size: SheetSize| {
        let (w, h) = size.units();
        bounds.is_none_or(|b| b.max.0 + pad <= min.0 + w && b.max.1 + pad <= min.1 + h)
    };
    let size = SheetSize::ALL
        .into_iter()
        .find(|s| fits(*s))
        .unwrap_or(SheetSize::A0);
    Sheet {
        size,
        rect: Bounds::sized(min, size.units()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rc() -> Schematic {
        let mut s = Schematic::default();
        s.add_component(ComponentKind::Resistor, Some("R1"), Some("1k".into()), None)
            .unwrap();
        s.add_component(ComponentKind::Ground, Some("GND1"), None, None)
            .unwrap();
        s
    }

    #[test]
    fn sheet_grows_to_hold_the_parts_and_stays_put() {
        let mut sch = rc();
        let a = sheet_for(&sch);
        assert_eq!(a.size, SheetSize::A4);
        assert_eq!(a.rect.min, (-20.0, -20.0));
        sch.components.get_mut("R1").unwrap().position = (10.0, 10.0);
        assert_eq!(sheet_for(&sch), a);
        sch.components.get_mut("R1").unwrap().position = (120.0, 10.0);
        assert_eq!(sheet_for(&sch).size, SheetSize::A3);
        sch.components.get_mut("R1").unwrap().position = (-60.0, -50.0);
        let b = sheet_for(&sch);
        assert!(b.rect.min.0 < -60.0 && b.rect.min.1 < -50.0);
        sch.components.get_mut("R1").unwrap().position = (5000.0, 0.0);
        assert_eq!(sheet_for(&sch).size, SheetSize::A0);
        // Zones: A4 is 277 mm x 190 mm inside the frame: 6 x 4 zones.
        assert_eq!(a.zones(), (6, 4));
        assert_eq!(a.zone_of(a.frame().min).as_deref(), Some("A1"));
        assert_eq!(a.zone_of(a.frame().max).as_deref(), Some("D6"));
        assert_eq!(a.zone_of((-100.0, 0.0)), None);
    }

    #[test]
    fn wires_route_around_parts_and_junctions_need_two_wires() {
        let mut sch = rc();
        sch.components.get_mut("GND1").unwrap().position = (10.0, 10.0);
        let pin = |s: &str| PinRef::parse(s).unwrap();
        sch.connect(pin("R1.2"), pin("GND1.1"), None).unwrap();
        let a = pin_world(&sch, &pin("R1.2")).unwrap();
        let b = pin_world(&sch, &pin("GND1.1")).unwrap();
        let path = wire_path(&sch, a, b, &[]);
        assert_eq!(path.first(), Some(&a));
        assert_eq!(path.last(), Some(&b));
        assert!(path.len() <= 3);
        assert!(junctions(&sch).is_empty());
        sch.add_component(ComponentKind::Resistor, Some("R2"), Some("1k".into()), None)
            .unwrap();
        sch.components.get_mut("R2").unwrap().position = (20.0, 0.0);
        sch.connect(pin("R2.1"), pin("R1.2"), None).unwrap();
        assert_eq!(junctions(&sch), vec![a]);
        // Labels: right of an upright part, below an op-amp.
        assert_eq!(label_offset(ComponentKind::Resistor, 0), (2.0, 0.0));
        assert_eq!(label_offset(ComponentKind::Resistor, 90), (-1.5, 2.0));
        assert_eq!(sheet_value("1234567890abcdefgh").chars().count(), 16);
        assert_eq!(symbol_text_anchor(-1, 0), (HAlign::Left, VAlign::Center));
        assert_eq!(symbol_text_anchor(-1, 180), (HAlign::Right, VAlign::Center));
        assert_eq!(symbol_text_anchor(0, 90), (HAlign::Center, VAlign::Center));
    }
}
