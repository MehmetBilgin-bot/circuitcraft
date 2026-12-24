//! Buses on the sheet: how they are drawn, and joining pins to their lines
//! through bus entries. What a bus connects follows from names alone
//! (`cc_doc::schematic`, bus module); positions here are drawing only.

use crate::layout::{component_bounds, pin_world};
use crate::{EngineError, Result};
use cc_doc::schematic::{bus_lines, is_bus_name};
use cc_doc::{Component, ComponentKind, PinRef, ROTATIONS, Schematic, rotate_local};
use cc_pcb_geom::symbol::{self, LABEL_CHAR_WIDTH, Symbol};
use std::collections::BTreeMap;

type Point = (f32, f32);

fn segments(points: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    points
        .windows(2)
        .filter_map(|s| Some((*s.first()?, *s.get(1)?)))
        .filter(|(a, b)| a != b)
}

/// Unit vector from `a` to `b` (zero if they are the same point).
fn direction(a: Point, b: Point) -> Point {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len > 0.0 {
        (dx / len, dy / len)
    } else {
        (0.0, 0.0)
    }
}

/// `p` turned back by `rotation` (sheet offset → symbol offset).
fn unturn(p: Point, rotation: u16) -> Point {
    rotate_local(p, (360 - rotation % 360) % 360)
}

/// Symbol of bus `c`: its line, with the name beyond a free end or, with
/// both ends wired, beside the longest stretch.
pub(crate) fn symbol(sch: &Schematic, c: &Component) -> Symbol {
    let name = c.value.as_deref().unwrap_or_default();
    let local: Vec<Point> = std::iter::once((0.0, 0.0))
        .chain(c.path.iter().copied())
        .collect();
    let width = name.chars().count() as f32 * LABEL_CHAR_WIDTH;
    let wired = |pin: &str| {
        sch.connections
            .iter()
            .flat_map(|k| [&k.a, &k.b])
            .any(|p| p.component == c.reference && p.pin == pin)
    };
    let first = segments(&local).next();
    let last = segments(&local).last();
    let free = match (first, last) {
        (Some((a, b)), _) if !wired("1") => Some((a, direction(b, a))),
        (_, Some((a, b))) if !wired("2") => Some((b, direction(a, b))),
        _ => None,
    };
    let at = match free {
        Some((end, out)) => {
            // Clear of the line's end: half the text across, or its height.
            let across = rotate_local(out, c.rotation).0.abs() > 0.5;
            let far = if across { 0.5 + width * 0.5 } else { 0.8 };
            (end.0 + out.0 * far, end.1 + out.1 * far)
        }
        None => {
            let length = |(a, b): &(Point, Point)| (b.0 - a.0).hypot(b.1 - a.1);
            let (a, b) = segments(&local)
                .max_by(|x, y| length(x).total_cmp(&length(y)))
                .unwrap_or_default();
            let d = rotate_local(direction(a, b), c.rotation);
            let aside = if d.1.abs() > 0.5 {
                (0.5 + width * 0.5, 0.0)
            } else {
                (0.0, -0.8)
            };
            let aside = unturn(aside, c.rotation);
            ((a.0 + b.0) * 0.5 + aside.0, (a.1 + b.1) * 0.5 + aside.1)
        }
    };
    symbol::bus(&local, name, at, 0)
}

/// Symbol of a bus entry turned by `rotation`: the line's name sits along
/// the wire, on the side away from the bus.
pub(crate) fn entry_symbol(name: &str, rotation: u16) -> Symbol {
    let (sx, sy) = rotate_local((1.0, 1.0), rotation);
    let half = name.chars().count() as f32 * LABEL_CHAR_WIDTH * 0.5;
    let at = unturn((-sx.signum() * (0.3 + half), -sy.signum() * 0.6), rotation);
    symbol::bus_entry(name, at)
}

/// A pin joined to a line of a bus by [`connect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tap {
    pub pin: PinRef,
    pub line: String,
    /// The new bus entry.
    pub entry: String,
}

/// The rotation whose stroke runs towards `(sx, sy)`.
fn rotation_towards(sx: f32, sy: f32) -> u16 {
    ROTATIONS
        .into_iter()
        .find(|r| {
            let (x, y) = rotate_local((1.0, 1.0), *r);
            (x > 0.0) == (sx > 0.0) && (y > 0.0) == (sy > 0.0)
        })
        .unwrap_or(0)
}

fn between(v: f32, a: f32, b: f32) -> bool {
    a.min(b) <= v && v <= a.max(b)
}

/// Entries for a wire that comes from `from` and would hit the bus line
/// `a`–`b` at `hit`: beside that point on `from`'s side, slanting along the
/// line either way. Only upright and level lines take entries.
fn entries_at(hit: Point, (a, b): (Point, Point), from: Point) -> Vec<(Point, u16)> {
    let mut out = Vec::new();
    for along in [1.0_f32, -1.0] {
        if a.0 == b.0 && between(hit.1 + along, a.1, b.1) {
            let side = if from.0 <= a.0 { 1.0 } else { -1.0 };
            out.push(((a.0 - side, hit.1), rotation_towards(side, along)));
        } else if a.1 == b.1 && between(hit.0 + along, a.0, b.0) {
            let side = if from.1 <= a.1 { 1.0 } else { -1.0 };
            out.push(((hit.0, a.1 - side), rotation_towards(along, side)));
        }
    }
    out
}

/// The best free place for an entry that leads pin `from` to the bus: on a
/// straight wire that leaves the part, else as near as there is room.
fn find_place(points: &[Point], from: Point, out: Point, taken: &[Point]) -> Option<(Point, u16)> {
    let free = |p: Point, room: f32| {
        taken
            .iter()
            .all(|t| (t.0 - p.0).abs().max((t.1 - p.1).abs()) >= room)
    };
    let mut offers: Vec<(f32, (Point, u16))> = Vec::new();
    for (a, b) in segments(points) {
        // Where a straight wire would hit this stretch.
        let hit = if a.0 == b.0 {
            (a.0, from.1)
        } else {
            (from.0, a.1)
        };
        for place in entries_at(hit, (a, b), from) {
            let (dx, dy) = (place.0.0 - from.0, place.0.1 - from.1);
            let backwards = dx * out.0 + dy * out.1 < 0.0;
            if !backwards && free(place.0, 1.0) {
                offers.push((dx.abs() + dy.abs(), place));
            }
        }
    }
    if offers.is_empty() {
        for (a, b) in segments(points) {
            let level = a.1 == b.1;
            let (lo, hi) = if level {
                (a.0.min(b.0), a.0.max(b.0))
            } else {
                (a.1.min(b.1), a.1.max(b.1))
            };
            let mut at = lo.ceil();
            while at <= hi {
                let hit = if level { (at, a.1) } else { (a.0, at) };
                for place in entries_at(hit, (a, b), from) {
                    let (dx, dy) = (place.0.0 - from.0, place.0.1 - from.1);
                    if free(place.0, 2.0) {
                        offers.push((dx.abs() + dy.abs(), place));
                    }
                }
                at += 1.0;
            }
        }
    }
    // The first of equally near ones.
    offers
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, place)| place)
}

/// The lines `pins` go to when the caller names none: the lines the pins
/// are called like, if all are; else for each pin the least used line, the
/// first of them in the bus's order.
fn default_lines(sch: &Schematic, bus: &Component, pins: &[PinRef]) -> Vec<String> {
    let lines = bus_lines(bus.value.as_deref().unwrap_or_default());
    let named: Option<Vec<String>> = pins
        .iter()
        .map(|p| {
            lines
                .iter()
                .find(|l| l.eq_ignore_ascii_case(&p.pin))
                .cloned()
        })
        .collect();
    if let Some(n) = named {
        return n;
    }
    let mut used = uses(sch, bus);
    pins.iter()
        .filter_map(|_| least_used(&lines, &mut used))
        .collect()
}

/// How many entries on `bus` name each line, by its name in lower case.
fn uses(sch: &Schematic, bus: &Component) -> BTreeMap<String, usize> {
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for e in sch.entries_on(bus) {
        let line = e.value.as_deref().unwrap_or_default().to_ascii_lowercase();
        *used.entry(line).or_default() += 1;
    }
    used
}

/// Takes the line with the fewest entries, the first of them in the bus's
/// order.
fn least_used(lines: &[String], used: &mut BTreeMap<String, usize>) -> Option<String> {
    let line = lines
        .iter()
        .min_by_key(|l| used.get(&l.to_ascii_lowercase()).copied().unwrap_or(0))?;
    *used.entry(line.to_ascii_lowercase()).or_default() += 1;
    Some(line.clone())
}

/// The line the next entry on `bus` is for when nobody names one.
pub fn next_line(sch: &Schematic, bus: &Component) -> Option<String> {
    let lines = bus_lines(bus.value.as_deref().unwrap_or_default());
    least_used(&lines, &mut uses(sch, bus))
}

/// How [`connect`] draws the wire of a single pin.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Route {
    /// Where on the bus the wire arrives (automatic without).
    pub at: Option<Point>,
    /// Bend points from the pin to the bus.
    pub corners: Vec<Point>,
}

/// Joins `pins` to lines of bus `bus`: each gets a bus entry on the bus and
/// a wire to it. `lines` names the lines in the pins' order (a range such
/// as `D[0..3]` counts for its lines); without it see [`default_lines`].
/// `route` draws the wire of a single pin.
pub fn connect(
    sch: &mut Schematic,
    bus: &str,
    pins: &[PinRef],
    lines: Option<&[String]>,
    route: &Route,
) -> Result<Vec<Tap>> {
    let invalid = |m: String| Err(EngineError::InvalidParams(m));
    let part = match sch.components.get(bus) {
        Some(c) if c.kind == ComponentKind::Bus => c.clone(),
        Some(c) => return invalid(format!("{bus} is a {}, not a bus", c.kind.as_str())),
        None => return invalid(format!("no bus {bus:?}")),
    };
    let name = part.value.clone().unwrap_or_default();
    if pins.is_empty() {
        return invalid("give at least one pin".into());
    }
    if pins.len() > 1 && (route.at.is_some() || !route.corners.is_empty()) {
        return invalid("`at` and `corners` draw the wire of a single pin".into());
    }
    let known = bus_lines(&name);
    let lines = match lines {
        None => default_lines(sch, &part, pins),
        Some(given) => {
            let mut out = Vec::new();
            for g in given {
                let wanted = if is_bus_name(g) {
                    bus_lines(g)
                } else {
                    vec![g.clone()]
                };
                if wanted.is_empty() {
                    return invalid(format!("{g:?} names no lines"));
                }
                for w in wanted {
                    match known.iter().find(|l| l.eq_ignore_ascii_case(w.trim())) {
                        Some(l) => out.push(l.clone()),
                        None => return invalid(format!("bus {bus} ({name}) has no line {w:?}")),
                    }
                }
            }
            out
        }
    };
    if lines.len() != pins.len() {
        return invalid(format!(
            "{} pins for {} lines: give one line per pin",
            pins.len(),
            lines.len()
        ));
    }
    let points = part.bus_points();
    let mut taken: Vec<Point> = sch
        .components
        .values()
        .filter(|c| c.kind == ComponentKind::BusEntry)
        .map(|c| c.position)
        .collect();
    let mut taps = Vec::with_capacity(pins.len());
    for (pin, line) in pins.iter().zip(lines) {
        let Some(from) = pin_world(sch, pin) else {
            return invalid(format!("no pin {pin}"));
        };
        // Which way the pin points: away from the middle of its part.
        let out = sch.components.get(&pin.component).map_or((0.0, 0.0), |c| {
            let (x, y) = component_bounds(sch, c).center();
            let (dx, dy) = (from.0 - x, from.1 - y);
            if dx.abs() >= dy.abs() {
                (dx.signum(), 0.0)
            } else {
                (0.0, dy.signum())
            }
        });
        let place = match route.at {
            None => find_place(&points, from, out, &taken),
            Some(at) => {
                let from = route.corners.last().copied().unwrap_or(from);
                let away = |(a, b): &(Point, Point)| {
                    let near = (
                        at.0.clamp(a.0.min(b.0), a.0.max(b.0)),
                        at.1.clamp(a.1.min(b.1), a.1.max(b.1)),
                    );
                    (near.0 - at.0).hypot(near.1 - at.1)
                };
                segments(&points)
                    .min_by(|x, y| away(x).total_cmp(&away(y)))
                    .and_then(|s| {
                        let at = (at.0.round(), at.1.round());
                        entries_at(at, s, from).first().copied()
                    })
                    .or_else(|| find_place(&points, from, out, &taken))
            }
        };
        let Some((position, rotation)) = place else {
            return invalid(format!(
                "no room for another entry on bus {bus}: make it longer (schematic.shape_bus; entries need a level or upright stretch)"
            ));
        };
        let entry = sch.add_component(ComponentKind::BusEntry, None, Some(line.clone()), None)?;
        sch.move_component(&entry, position)?;
        sch.rotate_component(&entry, rotation)?;
        let end = PinRef {
            component: entry.clone(),
            pin: "1".into(),
        };
        sch.connect_routed(pin.clone(), end, None, route.corners.clone())?;
        taken.push(position);
        taps.push(Tap {
            pin: pin.clone(),
            line,
            entry,
        });
    }
    Ok(taps)
}
