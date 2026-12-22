//! Schematic editor geometry: view transform, hit testing and snapping.
//!
//! Pure functions over the document model so they can be unit-tested without
//! a window. The editor never changes the document itself: the UI turns the
//! results into engine commands (`schematic.move_component`,
//! `schematic.move_components`, `schematic.connect`,
//! `schematic.set_wire_corners`, `schematic.disconnect`,
//! `schematic.remove_components`).

use cc_doc::{Component, PinRef, Schematic};
use cc_pcb_geom::symbol::{LABEL_CHAR_WIDTH, SymShape};
use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// Smallest and largest zoom (screen points per grid unit).
pub const MIN_SCALE: f32 = 2.0;
pub const MAX_SCALE: f32 = 200.0;

/// Maps schematic grid units to screen points: `screen = origin + world * scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub origin: Pos2,
    pub scale: f32,
}

impl View {
    /// Fits every component (plus a margin) into `rect`.
    pub fn fit(rect: Rect, sch: &Schematic) -> Self {
        let mut bounds: Option<Rect> = None;
        for c in sch.components.values() {
            let b = component_bounds(sch, c);
            bounds = Some(bounds.map_or(b, |a| a.union(b)));
        }
        let b = bounds
            .unwrap_or_else(|| Rect::from_center_size(Pos2::ZERO, vec2(10.0, 10.0)))
            .expand(3.0);
        Self::fit_world(rect, b, 4.0, 40.0)
    }

    /// Shows all of `world` (grid units), e.g. the drawing sheet.
    pub fn fit_rect(rect: Rect, world: Rect) -> Self {
        Self::fit_world(rect, world, MIN_SCALE, MAX_SCALE)
    }

    fn fit_world(rect: Rect, b: Rect, lo: f32, hi: f32) -> Self {
        let w = b.width().max(1.0);
        let h = b.height().max(1.0);
        let scale = ((rect.width() - 40.0) / w)
            .min((rect.height() - 40.0) / h)
            .clamp(lo, hi);
        let origin = rect.center() - b.center().to_vec2() * scale;
        Self { origin, scale }
    }

    /// Zooms by `factor` keeping screen point `at` fixed. Scale stays within
    /// [`MIN_SCALE`, `MAX_SCALE`].
    pub fn zoomed(&self, at: Pos2, factor: f32) -> Self {
        let factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        let scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let k = scale / self.scale.max(1e-3);
        Self {
            origin: at - (at - self.origin) * k,
            scale,
        }
    }

    pub fn to_screen(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }

    pub fn to_world(&self, p: Pos2) -> (f32, f32) {
        let v = (p - self.origin) / self.scale.max(1e-3);
        (v.x, v.y)
    }
}

/// Snaps a world position to the 1-unit schematic grid.
pub fn snap((x, y): (f32, f32)) -> (f32, f32) {
    (x.round(), y.round())
}

/// World-space bounding box of a component's symbol (shapes and pins).
pub fn component_bounds(sch: &Schematic, c: &Component) -> Rect {
    let (cx, cy) = c.position;
    let at = |x: f32, y: f32| {
        let (wx, wy) = c.place((x, y));
        pos2(wx, wy)
    };
    let mut r = Rect::from_center_size(pos2(cx, cy), vec2(1.0, 1.0));
    if let Some(s) = cc_engine::component_symbol(sch, c) {
        for shape in &s.shapes {
            match shape {
                SymShape::Polyline(pts) | SymShape::Fill(pts) => {
                    for q in pts {
                        r.extend_with(at(q.x, q.y));
                    }
                }
                SymShape::Circle { center, radius } => {
                    let m = at(center.x, center.y);
                    r = r.union(Rect::from_center_size(m, Vec2::splat(radius * 2.0)));
                }
                // Text is drawn upright: its box, approximately.
                SymShape::Text { at: t, text, align } => {
                    let w = text.chars().count() as f32 * LABEL_CHAR_WIDTH;
                    let x0 = t.x - w * (f32::from(*align) + 1.0) * 0.5;
                    for (x, y) in [(x0, t.y - 0.5), (x0 + w, t.y + 0.5)] {
                        r.extend_with(at(x, y));
                    }
                }
            }
        }
        for p in &s.pins {
            r.extend_with(at(p.at.x, p.at.y));
        }
    }
    r
}

/// World position of `component.pin`, if both exist.
pub fn pin_world(sch: &Schematic, pin: &PinRef) -> Option<(f32, f32)> {
    let c = sch.components.get(&pin.component)?;
    let s = cc_engine::component_symbol(sch, c)?;
    let pp = s.pins.iter().find(|q| q.name == pin.pin)?;
    Some(c.place((pp.at.x, pp.at.y)))
}

/// Every pin of every component with its world position.
pub fn all_pins(sch: &Schematic) -> Vec<(PinRef, (f32, f32))> {
    let mut out = Vec::new();
    for c in sch.components.values() {
        for pin in sch.pins_of(c) {
            let r = PinRef {
                component: c.reference.clone(),
                pin: pin.to_owned(),
            };
            if let Some(w) = pin_world(sch, &r) {
                out.push((r, w));
            }
        }
    }
    out
}

/// Closest pin within `radius_px` of screen point `at`.
pub fn hit_pin(sch: &Schematic, view: &View, at: Pos2, radius_px: f32) -> Option<PinRef> {
    all_pins(sch)
        .into_iter()
        .map(|(r, (x, y))| (view.to_screen(x, y).distance(at), r))
        .filter(|(d, _)| *d <= radius_px)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, r)| r)
}

/// Component whose symbol box contains screen point `at` (smallest box wins).
pub fn hit_component(sch: &Schematic, view: &View, at: Pos2) -> Option<String> {
    let (x, y) = view.to_world(at);
    sch.components
        .values()
        .filter(|c| component_bounds(sch, c).expand(0.3).contains(pos2(x, y)))
        .min_by(|a, b| {
            let (ra, rb) = (component_bounds(sch, a), component_bounds(sch, b));
            ra.area().total_cmp(&rb.area())
        })
        .map(|c| c.reference.clone())
}

/// The two screen segments a wire between `a` and `b` is drawn with
/// (horizontal first, then vertical). Used for the wire being drawn.
pub fn wire_segments(a: Pos2, b: Pos2) -> [(Pos2, Pos2); 2] {
    let corner = pos2(b.x, a.y);
    [(a, corner), (corner, b)]
}

/// Whether the axis-aligned segment `s` passes through the inside of `r`.
fn crosses(r: Rect, (a, b): (Pos2, Pos2)) -> bool {
    let seg = Rect::from_two_pos(a, b);
    seg.max.x > r.min.x && seg.min.x < r.max.x && seg.max.y > r.min.y && seg.min.y < r.max.y
}

/// World-space L route for a wire from `a` to `b`: horizontal-first unless
/// vertical-first passes through fewer component bodies.
pub fn route(sch: &Schematic, a: (f32, f32), b: (f32, f32)) -> [Pos2; 3] {
    let (pa, pb) = (pos2(a.0, a.1), pos2(b.0, b.1));
    let h = [pa, pos2(pb.x, pa.y), pb];
    let v = [pa, pos2(pa.x, pb.y), pb];
    let cost = |r: &[Pos2; 3]| -> usize {
        sch.components
            .values()
            .map(|c| component_bounds(sch, c).shrink(0.4))
            .filter(|b| b.is_positive())
            .map(|b| usize::from(crosses(b, (r[0], r[1]))) + usize::from(crosses(b, (r[1], r[2]))))
            .sum()
    };
    if cost(&v) < cost(&h) { v } else { h }
}

/// World-space polyline of a wire from `a` to `b` through `corners`: each
/// leg between two consecutive points is an L route (see [`route`]).
pub fn wire_path(
    sch: &Schematic,
    a: (f32, f32),
    b: (f32, f32),
    corners: &[(f32, f32)],
) -> Vec<Pos2> {
    let mut anchors = Vec::with_capacity(corners.len() + 2);
    anchors.push(a);
    anchors.extend_from_slice(corners);
    anchors.push(b);
    let mut out: Vec<Pos2> = vec![pos2(a.0, a.1)];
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

/// Screen segments of the routed wire between two pins.
pub fn wire_screen(
    sch: &Schematic,
    view: &View,
    a: (f32, f32),
    b: (f32, f32),
    corners: &[(f32, f32)],
) -> Vec<(Pos2, Pos2)> {
    let pts: Vec<Pos2> = wire_path(sch, a, b, corners)
        .into_iter()
        .map(|p| view.to_screen(p.x, p.y))
        .collect();
    pts.windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .collect()
}

/// Screen segments of a wire being drawn from `a` through `corners` to the
/// pointer `to` (all in world units): horizontal first on every leg.
pub fn draft_screen(
    view: &View,
    a: (f32, f32),
    corners: &[(f32, f32)],
    to: (f32, f32),
) -> Vec<(Pos2, Pos2)> {
    let mut anchors = Vec::with_capacity(corners.len() + 2);
    anchors.push(a);
    anchors.extend_from_slice(corners);
    anchors.push(to);
    let mut out = Vec::new();
    for leg in anchors.windows(2) {
        if let (Some(&p), Some(&q)) = (leg.first(), leg.get(1)) {
            let (sp, sq) = (view.to_screen(p.0, p.1), view.to_screen(q.0, q.1));
            out.extend(wire_segments(sp, sq));
        }
    }
    out
}

/// Index of the corner of `corners` within `tol_px` of screen point `at`.
pub fn hit_corner(view: &View, corners: &[(f32, f32)], at: Pos2, tol_px: f32) -> Option<usize> {
    corners
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| (view.to_screen(x, y).distance(at), i))
        .filter(|(d, _)| *d <= tol_px)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
}

/// Where a new bend point at world point `at` goes in the corner list of
/// the wire `a` → `corners` → `b`: after the anchor that starts the leg
/// passing closest to it.
pub fn corner_slot(
    sch: &Schematic,
    a: (f32, f32),
    b: (f32, f32),
    corners: &[(f32, f32)],
    at: (f32, f32),
) -> usize {
    let mut anchors = Vec::with_capacity(corners.len() + 2);
    anchors.push(a);
    anchors.extend_from_slice(corners);
    anchors.push(b);
    let p = pos2(at.0, at.1);
    anchors
        .windows(2)
        .enumerate()
        .filter_map(|(i, leg)| {
            let (&u, &v) = (leg.first()?, leg.get(1)?);
            let [r0, r1, r2] = route(sch, u, v);
            let d = segment_distance(p, (r0, r1)).min(segment_distance(p, (r1, r2)));
            Some((d, i))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map_or(0, |(_, i)| i)
}

/// Components picked by a selection box `r` (world units): with `crossing`
/// every part the box touches, otherwise only parts wholly inside it.
pub fn components_in(sch: &Schematic, r: Rect, crossing: bool) -> Vec<String> {
    sch.components
        .values()
        .filter(|c| {
            let b = component_bounds(sch, c);
            if crossing {
                r.intersects(b)
            } else {
                r.contains_rect(b)
            }
        })
        .map(|c| c.reference.clone())
        .collect()
}

fn segment_distance(p: Pos2, (a, b): (Pos2, Pos2)) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Wire (connection endpoints) passing within `tol_px` of screen point `at`.
pub fn hit_wire(sch: &Schematic, view: &View, at: Pos2, tol_px: f32) -> Option<(PinRef, PinRef)> {
    sch.connections
        .iter()
        .filter_map(|k| {
            let segs = wire_screen(
                sch,
                view,
                pin_world(sch, &k.a)?,
                pin_world(sch, &k.b)?,
                &k.corners,
            );
            let d = segs
                .iter()
                .map(|s| segment_distance(at, *s))
                .fold(f32::MAX, f32::min);
            (d <= tol_px).then(|| (d, (k.a.clone(), k.b.clone())))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, w)| w)
}

/// A free grid spot to the right of the existing components, for newly
/// placed parts.
pub fn free_spot(sch: &Schematic) -> (f32, f32) {
    let mut bounds: Option<Rect> = None;
    for c in sch.components.values() {
        let b = component_bounds(sch, c);
        bounds = Some(bounds.map_or(b, |a| a.union(b)));
    }
    match bounds {
        Some(b) => snap((b.right() + 6.0, b.center().y)),
        None => (0.0, 0.0),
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

/// The drawing sheet shown behind the schematic (display only: the sheet
/// is not part of the document and never affects netlists or checks).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    pub size: SheetSize,
    /// Sheet outline in grid units.
    pub rect: Rect,
}

impl Sheet {
    /// Drawing frame (border line inside the sheet edge).
    pub fn frame(&self) -> Rect {
        self.rect.shrink(FRAME_INSET)
    }

    pub fn title_block(&self) -> Rect {
        let f = self.frame();
        Rect::from_min_max(
            pos2(f.max.x - TITLE_BLOCK.0, f.max.y - TITLE_BLOCK.1),
            f.max,
        )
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
        if !f.contains(pos2(x, y)) {
            return None;
        }
        let (cols, rows) = self.zones();
        let col = (((x - f.min.x) / f.width()) * cols as f32) as usize;
        let row = (((y - f.min.y) / f.height()) * rows as f32) as usize;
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
        .reduce(|a, b| a.union(b));
    let pad = FRAME_INSET + SHEET_CLEARANCE;
    let mut min = pos2(SHEET_ANCHOR, SHEET_ANCHOR);
    if let Some(b) = bounds {
        let down = |v: f32| (v / SHEET_STEP).floor() * SHEET_STEP;
        min.x = min.x.min(down(b.min.x - pad));
        min.y = min.y.min(down(b.min.y - pad));
    }
    let fits = |size: SheetSize| {
        let (w, h) = size.units();
        bounds.is_none_or(|b| b.max.x + pad <= min.x + w && b.max.y + pad <= min.y + h)
    };
    let size = SheetSize::ALL
        .into_iter()
        .find(|s| fits(*s))
        .unwrap_or(SheetSize::A0);
    let (w, h) = size.units();
    Sheet {
        size,
        rect: Rect::from_min_size(min, vec2(w, h)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_doc::ComponentKind;

    fn rc() -> Schematic {
        let mut s = Schematic::default();
        s.add_component(ComponentKind::Resistor, Some("R1"), Some("1k".into()), None)
            .unwrap();
        s.add_component(
            ComponentKind::Capacitor,
            Some("C1"),
            Some("1u".into()),
            None,
        )
        .unwrap();
        s.move_component("R1", (0.0, 0.0)).unwrap();
        s.move_component("C1", (10.0, 0.0)).unwrap();
        s.connect(
            PinRef::parse("R1.2").unwrap(),
            PinRef::parse("C1.1").unwrap(),
            None,
        )
        .unwrap();
        s
    }

    #[test]
    fn view_round_trips_and_fits() {
        let s = rc();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let v = View::fit(rect, &s);
        for c in s.components.values() {
            let b = component_bounds(&s, c);
            assert!(rect.contains(v.to_screen(b.min.x, b.min.y)));
            assert!(rect.contains(v.to_screen(b.max.x, b.max.y)));
        }
        let (x, y) = v.to_world(v.to_screen(3.25, -1.5));
        assert!((x - 3.25).abs() < 1e-4 && (y + 1.5).abs() < 1e-4);
        assert_eq!(snap((2.4, -2.6)), (2.0, -3.0));
        // Zooming keeps the point under the pointer fixed and stays bounded.
        let at = pos2(300.0, 200.0);
        let before = v.to_world(at);
        let z = v.zoomed(at, 1.7);
        let after = z.to_world(at);
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3);
        assert_eq!(v.zoomed(at, 1e9).scale, MAX_SCALE);
        assert_eq!(v.zoomed(at, 1e-9).scale, MIN_SCALE);
        assert_eq!(v.zoomed(at, f32::NAN), v);
        // An empty schematic still yields a finite view.
        let e = View::fit(rect, &Schematic::default());
        assert!(e.scale.is_finite() && e.origin.x.is_finite());
    }

    #[test]
    fn hit_testing_finds_pins_components_and_wires() {
        let s = rc();
        let v = View {
            origin: pos2(100.0, 100.0),
            scale: 10.0,
        };
        let r12 = pin_world(&s, &PinRef::parse("R1.2").unwrap()).unwrap();
        let at = v.to_screen(r12.0, r12.1) + vec2(2.0, 1.0);
        assert_eq!(hit_pin(&s, &v, at, 8.0), PinRef::parse("R1.2"));
        assert_eq!(hit_pin(&s, &v, pos2(-500.0, -500.0), 8.0), None);
        assert_eq!(
            hit_component(&s, &v, v.to_screen(0.0, 0.0)).as_deref(),
            Some("R1")
        );
        assert_eq!(
            hit_component(&s, &v, v.to_screen(10.0, 0.0)).as_deref(),
            Some("C1")
        );
        assert_eq!(hit_component(&s, &v, v.to_screen(5.0, 40.0)), None);

        let c11 = pin_world(&s, &PinRef::parse("C1.1").unwrap()).unwrap();
        let mid = v.to_screen((r12.0 + c11.0) * 0.5, r12.1);
        let w = hit_wire(&s, &v, mid, 4.0).unwrap();
        assert_eq!(w.0.to_string(), "R1.2");
        assert_eq!(w.1.to_string(), "C1.1");
        assert!(hit_wire(&s, &v, pos2(-500.0, -500.0), 4.0).is_none());
    }

    #[test]
    fn wires_run_through_their_corners() {
        let mut s = rc();
        let a = PinRef::parse("R1.2").unwrap();
        let b = PinRef::parse("C1.1").unwrap();
        let (wa, wb) = (pin_world(&s, &a).unwrap(), pin_world(&s, &b).unwrap());
        // No corners: the automatic L route.
        assert_eq!(wire_path(&s, wa, wb, &[]), route(&s, wa, wb));
        // A detour below the parts: every leg is horizontal or vertical
        // and the path passes the corners in order.
        let corners = [(wa.0, 6.0), (wb.0, 6.0)];
        s.set_wire_corners(&a, &b, corners.to_vec()).unwrap();
        let path = wire_path(&s, wa, wb, &corners);
        assert_eq!(
            path,
            [
                pos2(wa.0, wa.1),
                pos2(wa.0, 6.0),
                pos2(wb.0, 6.0),
                pos2(wb.0, wb.1)
            ]
        );
        for w in path.windows(2) {
            assert!(w[0].x == w[1].x || w[0].y == w[1].y);
        }
        let v = View {
            origin: pos2(100.0, 100.0),
            scale: 10.0,
        };
        // The detour is hit, the old straight line is not.
        let below = v.to_screen((wa.0 + wb.0) * 0.5, 6.0);
        assert!(hit_wire(&s, &v, below, 4.0).is_some());
        let straight = v.to_screen((wa.0 + wb.0) * 0.5, wa.1);
        assert!(hit_wire(&s, &v, straight, 4.0).is_none());
        assert_eq!(
            hit_corner(&v, &corners, v.to_screen(wb.0, 6.0) + vec2(2.0, 0.0), 6.0),
            Some(1)
        );
        assert_eq!(hit_corner(&v, &corners, below, 6.0), None);
        // A new corner on the bottom leg goes between the two corners.
        assert_eq!(
            corner_slot(&s, wa, wb, &corners, ((wa.0 + wb.0) * 0.5, 6.0)),
            1
        );
        assert_eq!(corner_slot(&s, wa, wb, &corners, (wa.0, 3.0)), 0);
        assert_eq!(corner_slot(&s, wa, wb, &[], (5.0, 0.0)), 0);
        // The draft of a wire being drawn is orthogonal too.
        let draft = draft_screen(&v, wa, &[(wa.0, 6.0)], (9.0, 8.0));
        assert_eq!(draft.len(), 4);
        for (p, q) in draft {
            assert!(p.x == q.x || p.y == q.y);
        }
    }

    #[test]
    fn selection_boxes_pick_inside_or_touching_parts() {
        let s = rc();
        let r1 = component_bounds(&s, &s.components["R1"]);
        // A box around R1 only.
        let around = r1.expand(0.5);
        assert_eq!(components_in(&s, around, false), ["R1"]);
        // A box that only clips both parts picks them when crossing.
        let clip = Rect::from_min_max(pos2(r1.max.x - 0.5, -0.5), pos2(10.5, 0.5));
        assert!(components_in(&s, clip, false).is_empty());
        assert_eq!(components_in(&s, clip, true), ["C1", "R1"]);
        let empty = Rect::from_min_max(pos2(50.0, 50.0), pos2(60.0, 60.0));
        assert!(components_in(&s, empty, true).is_empty());
    }

    #[test]
    fn wires_avoid_running_through_parts() {
        let mut s = rc();
        // R2 below-right of C1; a horizontal-first route from R2.1 to C1.1
        // would run up through C1's body.
        s.add_component(ComponentKind::Resistor, Some("R2"), Some("1k".into()), None)
            .unwrap();
        s.move_component("R2", (15.0, 8.0)).unwrap();
        let a = pin_world(&s, &PinRef::parse("R2.1").unwrap()).unwrap();
        let b = pin_world(&s, &PinRef::parse("C1.1").unwrap()).unwrap();
        let r = route(&s, a, b);
        let c1 = component_bounds(&s, &s.components["C1"]).shrink(0.4);
        assert!(
            !crosses(c1, (r[0], r[1])) && !crosses(c1, (r[1], r[2])),
            "{r:?}"
        );
        // Straight runs stay straight.
        let r = route(&s, (0.0, 0.0), (5.0, 0.0));
        assert_eq!(r[1], pos2(5.0, 0.0));
    }

    #[test]
    fn new_parts_go_to_the_right_of_existing_ones() {
        let s = rc();
        let (x, _) = free_spot(&s);
        let right = s
            .components
            .values()
            .map(|c| component_bounds(&s, c).right())
            .fold(f32::MIN, f32::max);
        assert!(x > right);
        assert_eq!(free_spot(&Schematic::default()), (0.0, 0.0));
    }

    #[test]
    fn sheet_grows_to_hold_the_parts_and_stays_put() {
        let mut sch = rc();
        let a = sheet_for(&sch);
        assert_eq!(a.size, SheetSize::A4);
        for c in sch.components.values() {
            assert!(
                a.frame().contains_rect(component_bounds(&sch, c)),
                "{}",
                c.reference
            );
        }
        // Moving a part inside the sheet does not move the sheet.
        sch.move_component("R1", (30.0, 20.0)).unwrap();
        assert_eq!(sheet_for(&sch), a);
        // Far to the right: a larger sheet; far up-left: the corner moves.
        sch.move_component("R1", (120.0, 20.0)).unwrap();
        assert_eq!(sheet_for(&sch).size, SheetSize::A3);
        sch.move_component("R1", (150.0, 20.0)).unwrap();
        assert_eq!(sheet_for(&sch).size, SheetSize::A2);
        sch.move_component("R1", (-60.0, -45.0)).unwrap();
        let b = sheet_for(&sch);
        assert!(b.rect.min.x <= -60.0 - FRAME_INSET && b.rect.min.y <= -45.0 - FRAME_INSET);
        assert_eq!((b.rect.min.x % 20.0, b.rect.min.y % 20.0), (0.0, 0.0));
        // Beyond A0 the largest sheet is used rather than failing.
        sch.move_component("R1", (5000.0, 0.0)).unwrap();
        assert_eq!(sheet_for(&sch).size, SheetSize::A0);
        // An empty schematic gets the default A4 sheet.
        assert_eq!(sheet_for(&Schematic::default()).size, SheetSize::A4);
    }

    #[test]
    fn sheet_zones_and_title_block() {
        let s = sheet_for(&Schematic::default());
        // A4: 277 x 190 mm inside the frame, 50 mm zones.
        assert_eq!(s.zones(), (6, 4));
        let f = s.frame();
        assert_eq!(
            s.zone_of((f.min.x + 0.1, f.min.y + 0.1)).as_deref(),
            Some("A1")
        );
        assert_eq!(
            s.zone_of((f.max.x - 0.1, f.max.y - 0.1)).as_deref(),
            Some("D6")
        );
        assert_eq!(s.zone_of((f.min.x - 1.0, f.min.y)), None);
        assert!(f.contains_rect(s.title_block()));
        // Row letters skip I and O.
        let letters: String = (0..16).filter_map(zone_letter).collect();
        assert_eq!(letters, "ABCDEFGHJKLMNPQR");
        for size in SheetSize::ALL {
            let (w, h) = size.mm();
            assert!(
                w > h && (w / h - std::f32::consts::SQRT_2).abs() < 0.01,
                "{size:?}"
            );
        }
    }
}
