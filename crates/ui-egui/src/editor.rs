//! Schematic editor geometry: view transform, hit testing and snapping.
//!
//! Pure functions over the document model so they can be unit-tested without
//! a window. The editor never changes the document itself: the UI turns the
//! results into engine commands (`schematic.move_component`,
//! `schematic.move_components`, `schematic.connect`,
//! `schematic.set_wire_corners`, `schematic.disconnect`,
//! `schematic.remove_components`).

use cc_doc::{Component, ComponentKind, PinRef, Schematic};
use cc_engine::layout;
use egui::{Pos2, Rect, pos2, vec2};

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

/// World-space bounding box of a component's symbol (shapes, pins and
/// upright text), see [`layout::component_bounds`].
pub fn component_bounds(sch: &Schematic, c: &Component) -> Rect {
    rect(layout::component_bounds(sch, c))
}

fn rect(b: layout::Bounds) -> Rect {
    Rect::from_min_max(pos2(b.min.0, b.min.1), pos2(b.max.0, b.max.1))
}

/// World position of `component.pin`, if both exist.
pub fn pin_world(sch: &Schematic, pin: &PinRef) -> Option<(f32, f32)> {
    layout::pin_world(sch, pin)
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

/// How near (screen points) a click must be to a bus line to mean it.
const BUS_TOL_PX: f32 = 6.0;

/// Whether `at` hits component `c`: its symbol box, or the line of a bus.
fn hits(sch: &Schematic, view: &View, c: &Component, at: Pos2) -> bool {
    if c.kind == ComponentKind::Bus {
        return bus_distance(view, c, at).0 <= BUS_TOL_PX;
    }
    let (x, y) = view.to_world(at);
    component_bounds(sch, c).expand(0.3).contains(pos2(x, y))
}

/// Component whose symbol contains screen point `at`. The smallest box
/// wins; a bus, hit on its line only, comes after the parts on it but
/// before its entries, whose strokes end there.
pub fn hit_component(sch: &Schematic, view: &View, at: Pos2) -> Option<String> {
    let rank = |c: &Component| match c.kind {
        ComponentKind::BusEntry => f32::INFINITY,
        ComponentKind::Bus => f32::MAX,
        _ => component_bounds(sch, c).area(),
    };
    sch.components
        .values()
        .filter(|c| hits(sch, view, c, at))
        .min_by(|a, b| rank(a).total_cmp(&rank(b)))
        .map(|c| c.reference.clone())
}

/// Distance in screen points from `at` to the line of bus `c`, and the
/// nearest point of the line (world units, on the grid).
fn bus_distance(view: &View, c: &Component, at: Pos2) -> (f32, (f32, f32)) {
    c.bus_points()
        .windows(2)
        .filter_map(|w| {
            let (a, b) = (*w.first()?, *w.get(1)?);
            let near = nearest(at, (view.to_screen(a.0, a.1), view.to_screen(b.0, b.1)));
            Some((near.distance(at), snap(view.to_world(near))))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((f32::MAX, (0.0, 0.0)))
}

/// Index of the stretch of the line `points` that passes closest to `p`.
pub fn stretch_at(points: &[(f32, f32)], p: (f32, f32)) -> usize {
    let p = pos2(p.0, p.1);
    points
        .windows(2)
        .enumerate()
        .filter_map(|(i, w)| {
            let (a, b) = (*w.first()?, *w.get(1)?);
            let d = segment_distance(p, (pos2(a.0, a.1), pos2(b.0, b.1)));
            Some((d, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(0, |(_, i)| i)
}

/// The bus under screen point `at` and the grid point of its line there.
pub fn hit_bus(sch: &Schematic, view: &View, at: Pos2) -> Option<(String, (f32, f32))> {
    sch.buses()
        .map(|c| (bus_distance(view, c, at), c))
        .filter(|((d, _), _)| *d <= BUS_TOL_PX)
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0))
        .map(|((_, p), c)| (c.reference.clone(), p))
}

/// The two screen segments a wire between `a` and `b` is drawn with
/// (horizontal first, then vertical). Used for the wire being drawn.
pub fn wire_segments(a: Pos2, b: Pos2) -> [(Pos2, Pos2); 2] {
    let corner = pos2(b.x, a.y);
    [(a, corner), (corner, b)]
}

/// Whether the axis-aligned segment `s` passes through the inside of `r`.
#[cfg(test)]
fn crosses(r: Rect, (a, b): (Pos2, Pos2)) -> bool {
    let seg = Rect::from_two_pos(a, b);
    seg.max.x > r.min.x && seg.min.x < r.max.x && seg.max.y > r.min.y && seg.min.y < r.max.y
}

/// World-space L route for a wire from `a` to `b` (see [`layout::route`]).
pub fn route(sch: &Schematic, a: (f32, f32), b: (f32, f32)) -> [Pos2; 3] {
    layout::route(sch, a, b).map(|(x, y)| pos2(x, y))
}

/// World-space polyline of a wire from `a` to `b` through `corners` (see
/// [`layout::wire_path`]).
pub fn wire_path(
    sch: &Schematic,
    a: (f32, f32),
    b: (f32, f32),
    corners: &[(f32, f32)],
) -> Vec<Pos2> {
    layout::wire_path(sch, a, b, corners)
        .into_iter()
        .map(|(x, y)| pos2(x, y))
        .collect()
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
            if crossing && c.kind == ComponentKind::Bus {
                // Its line, not the empty space inside its bends.
                c.bus_points().windows(2).any(|w| match w {
                    [a, b] => touches(r, pos2(a.0, a.1), pos2(b.0, b.1)),
                    _ => false,
                })
            } else if crossing {
                r.intersects(b)
            } else {
                r.contains_rect(b)
            }
        })
        .map(|c| c.reference.clone())
        .collect()
}

/// The point of segment `a`–`b` nearest to `p`.
fn nearest(p: Pos2, (a, b): (Pos2, Pos2)) -> Pos2 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return a;
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    a + ab * t
}

fn segment_distance(p: Pos2, s: (Pos2, Pos2)) -> f32 {
    p.distance(nearest(p, s))
}

/// Whether segment `a`–`b` passes through `r` (or lies in it).
fn touches(r: Rect, a: Pos2, b: Pos2) -> bool {
    // Clip the segment's parameter range against both axes.
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for (p, d, min, max) in [
        (a.x, b.x - a.x, r.min.x, r.max.x),
        (a.y, b.y - a.y, r.min.y, r.max.y),
    ] {
        if d.abs() <= f32::EPSILON {
            if p < min || p > max {
                return false;
            }
        } else {
            let (u, v) = ((min - p) / d, (max - p) / d);
            lo = lo.max(u.min(v));
            hi = hi.min(u.max(v));
        }
    }
    lo <= hi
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

pub use cc_engine::layout::{FRAME_INSET, MM_PER_UNIT, SheetSize, zone_letter};

/// The drawing sheet shown behind the schematic ([`layout::Sheet`] in
/// screen-friendly types; display only).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    pub size: SheetSize,
    /// Sheet outline in grid units.
    pub rect: Rect,
    inner: layout::Sheet,
}

impl Sheet {
    /// Drawing frame (border line inside the sheet edge).
    pub fn frame(&self) -> Rect {
        rect(self.inner.frame())
    }

    pub fn title_block(&self) -> Rect {
        rect(self.inner.title_block())
    }

    /// Number of reference zones across and down the frame.
    pub fn zones(&self) -> (usize, usize) {
        self.inner.zones()
    }

    /// Zone reference (`"B3"`) of a world position inside the frame.
    pub fn zone_of(&self, at: (f32, f32)) -> Option<String> {
        self.inner.zone_of(at)
    }
}

/// The smallest standard sheet that holds every part with a margin.
pub fn sheet_for(sch: &Schematic) -> Sheet {
    let inner = layout::sheet_for(sch);
    Sheet {
        size: inner.size,
        rect: rect(inner.rect),
        inner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_bus_is_hit_on_its_line_only() {
        let mut s = rc();
        // Around R1 and C1, bent once: its box covers both parts.
        s.add_bus(
            Some("BUS1"),
            "D[0..3]",
            &[(-6.0, -6.0), (-6.0, 6.0), (16.0, 6.0)],
        )
        .unwrap();
        let v = View {
            origin: pos2(100.0, 100.0),
            scale: 10.0,
        };
        let hit = |x: f32, y: f32| hit_component(&s, &v, v.to_screen(x, y));
        assert_eq!(hit(0.0, 0.0).as_deref(), Some("R1"));
        assert_eq!(hit(4.0, 3.0), None);
        assert_eq!(hit(-6.3, 1.0).as_deref(), Some("BUS1"));
        assert_eq!(
            hit_bus(&s, &v, v.to_screen(3.2, 6.4)),
            Some(("BUS1".to_owned(), (3.0, 6.0)))
        );
        assert_eq!(hit_bus(&s, &v, v.to_screen(3.2, 4.0)), None);
        // On the line the bus wins over an entry, beside it the entry.
        let be = s
            .add_component(ComponentKind::BusEntry, None, Some("D1".into()), None)
            .unwrap();
        s.move_component(&be, (-7.0, 1.0)).unwrap();
        let hit = |x: f32, y: f32| hit_component(&s, &v, v.to_screen(x, y));
        assert_eq!(hit(-6.0, 1.9).as_deref(), Some("BUS1"));
        assert_eq!(hit(-6.8, 1.2).as_deref(), Some(be.as_str()));
        s.remove_component(&be).unwrap();
        // Selection boxes: a crossing box inside the bend misses it.
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        assert_eq!(components_in(&s, r(4.0, 2.0, 6.0, 5.0), true).len(), 0);
        assert_eq!(components_in(&s, r(4.0, 2.0, 6.0, 7.0), true), ["BUS1"]);
        assert_eq!(
            components_in(&s, r(-20.0, -20.0, 30.0, 30.0), false).len(),
            3
        );
        assert!(touches(
            r(0.0, 0.0, 2.0, 2.0),
            pos2(-1.0, 1.0),
            pos2(1.0, 3.0)
        ));
        assert!(!touches(
            r(0.0, 0.0, 2.0, 2.0),
            pos2(-3.0, 1.0),
            pos2(1.0, 5.0)
        ));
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
