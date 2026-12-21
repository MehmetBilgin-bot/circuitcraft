//! Schematic editor geometry: view transform, hit testing and snapping.
//!
//! Pure functions over the document model so they can be unit-tested without
//! a window. The editor never changes the document itself: the UI turns the
//! results into engine commands (`schematic.move_component`,
//! `schematic.connect`, `schematic.disconnect`, `schematic.remove_component`).

use cc_doc::{Component, PinRef, Schematic};
use cc_pcb_geom::symbol::{self, SymShape};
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
            let b = component_bounds(c);
            bounds = Some(bounds.map_or(b, |a| a.union(b)));
        }
        let b = bounds
            .unwrap_or_else(|| Rect::from_center_size(Pos2::ZERO, vec2(10.0, 10.0)))
            .expand(3.0);
        let w = b.width().max(1.0);
        let h = b.height().max(1.0);
        let scale = ((rect.width() - 40.0) / w)
            .min((rect.height() - 40.0) / h)
            .clamp(4.0, 40.0);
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
pub fn component_bounds(c: &Component) -> Rect {
    let (cx, cy) = c.position;
    let at = |x: f32, y: f32| {
        let (wx, wy) = c.place((x, y));
        pos2(wx, wy)
    };
    let mut r = Rect::from_center_size(pos2(cx, cy), vec2(1.0, 1.0));
    if let Some(s) = symbol::builtin(c.kind.as_str()) {
        for shape in &s.shapes {
            match shape {
                SymShape::Polyline(pts) => {
                    for q in pts {
                        r.extend_with(at(q.x, q.y));
                    }
                }
                SymShape::Circle { center, radius } => {
                    let m = at(center.x, center.y);
                    r = r.union(Rect::from_center_size(m, Vec2::splat(radius * 2.0)));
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
    let s = symbol::builtin(c.kind.as_str())?;
    let pp = s.pins.iter().find(|q| q.name == pin.pin)?;
    Some(c.place((pp.at.x, pp.at.y)))
}

/// Every pin of every component with its world position.
pub fn all_pins(sch: &Schematic) -> Vec<(PinRef, (f32, f32))> {
    let mut out = Vec::new();
    for c in sch.components.values() {
        for pin in c.kind.pins() {
            let r = PinRef {
                component: c.reference.clone(),
                pin: (*pin).to_owned(),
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
        .filter(|c| component_bounds(c).expand(0.3).contains(pos2(x, y)))
        .min_by(|a, b| {
            let (ra, rb) = (component_bounds(a), component_bounds(b));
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
            .map(|c| component_bounds(c).shrink(0.4))
            .filter(|b| b.is_positive())
            .map(|b| usize::from(crosses(b, (r[0], r[1]))) + usize::from(crosses(b, (r[1], r[2]))))
            .sum()
    };
    if cost(&v) < cost(&h) { v } else { h }
}

/// Screen segments of the routed wire between two pins.
pub fn wire_screen(
    sch: &Schematic,
    view: &View,
    a: (f32, f32),
    b: (f32, f32),
) -> [(Pos2, Pos2); 2] {
    let [p0, p1, p2] = route(sch, a, b);
    let s = |p: Pos2| view.to_screen(p.x, p.y);
    [(s(p0), s(p1)), (s(p1), s(p2))]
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
            let segs = wire_screen(sch, view, pin_world(sch, &k.a)?, pin_world(sch, &k.b)?);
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
        let b = component_bounds(c);
        bounds = Some(bounds.map_or(b, |a| a.union(b)));
    }
    match bounds {
        Some(b) => snap((b.right() + 6.0, b.center().y)),
        None => (0.0, 0.0),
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
            let b = component_bounds(c);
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
        let c1 = component_bounds(&s.components["C1"]).shrink(0.4);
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
            .map(|c| component_bounds(c).right())
            .fold(f32::MIN, f32::max);
        assert!(x > right);
        assert_eq!(free_spot(&Schematic::default()), (0.0, 0.0));
    }
}
