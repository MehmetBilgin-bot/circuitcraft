//! Buses: several nets drawn as one thick line.
//!
//! A [`ComponentKind::Bus`] part carries the nets its name lists
//! (`D[0..7]` = `D0` … `D7`; `SCK,MOSI,MISO`; `A[0..3],WR`). A wire joins one
//! of them through a [`ComponentKind::BusEntry`], a short slanted stroke
//! whose value is the line's name. Connectivity follows from the names
//! alone, as for net labels: the drawing never decides it (a stroke that
//! sits on no bus is an ERC warning, not another circuit).
//!
//! Both ends of a bus are *bus pins*; so is the pin of a sheet port with a
//! bus name, and the pin it gives the sheet's blocks. A wire between two
//! bus pins joins all their lines at once, see [`line_pairs`].

use super::{
    Component, ComponentKind, MAX_CONNECTIONS, MAX_CORNERS, PinRef, Schematic, check_coord,
    is_ground_name, valid_net_name,
};
use crate::{DocError, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Most lines of one bus.
pub const MAX_BUS_WIDTH: usize = 128;
/// Longest bus name (bytes).
pub const MAX_BUS_NAME_LEN: usize = 128;
/// Highest number of a line (`D65535`).
const MAX_LINE_NUMBER: u32 = 65_535;

/// How far a bus entry's tip may lie from the bus line (grid units).
const ON_BUS: f32 = 1e-3;

/// One item of a bus name: a net name, or a numbered range of them.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item<'a> {
    One(&'a str),
    Range {
        base: &'a str,
        first: u32,
        last: u32,
    },
}

impl Item<'_> {
    fn width(&self) -> usize {
        match self {
            Self::One(_) => 1,
            Self::Range { first, last, .. } => first.abs_diff(*last) as usize + 1,
        }
    }

    fn lines(&self) -> Vec<String> {
        match *self {
            Self::One(n) => vec![n.to_owned()],
            Self::Range { base, first, last } if first <= last => {
                (first..=last).map(|k| format!("{base}{k}")).collect()
            }
            Self::Range { base, first, last } => {
                (last..=first).rev().map(|k| format!("{base}{k}")).collect()
            }
        }
    }
}

/// Whether `name` is the name of a bus rather than of one net.
pub fn is_bus_name(name: &str) -> bool {
    name.contains(['[', ','])
}

/// The items of a bus name, `None` if it is not written like one. Names are
/// not checked here: in a flat schematic they carry a path (`SH1.D[0..7]`).
fn items(name: &str) -> Option<Vec<Item<'_>>> {
    if !is_bus_name(name) {
        return None;
    }
    let mut width = 0usize;
    let mut out = Vec::new();
    for item in name.split(',') {
        let item = item.trim();
        let parsed = match item.split_once('[') {
            None => Item::One(item),
            Some((base, range)) => {
                let range = range.strip_suffix(']')?;
                let (a, b) = range.split_once("..").or_else(|| range.split_once(':'))?;
                let number = |s: &str| {
                    let s = s.trim();
                    let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                    s.parse::<u32>()
                        .ok()
                        .filter(|n| digits && *n <= MAX_LINE_NUMBER)
                };
                Item::Range {
                    base: base.trim(),
                    first: number(a)?,
                    last: number(b)?,
                }
            }
        };
        width = width.saturating_add(parsed.width());
        // Bounded before any list of lines is made.
        if width > MAX_BUS_WIDTH {
            return None;
        }
        out.push(parsed);
    }
    Some(out)
}

/// Lines of the bus called `name`, in its order (empty for one that is no
/// bus name).
pub fn bus_lines(name: &str) -> Vec<String> {
    items(name)
        .unwrap_or_default()
        .iter()
        .flat_map(Item::lines)
        .collect()
}

/// Number of lines of the bus called `name` (0 for one that is no bus
/// name).
pub fn bus_width(name: &str) -> usize {
    items(name)
        .unwrap_or_default()
        .iter()
        .map(Item::width)
        .sum()
}

/// Checks a bus name and returns it as it is stored: without spaces, ranges
/// as `D[0..7]` (`D[7:0]` is accepted).
pub fn check_bus_name(name: &str) -> Result<String> {
    let bad = |why: String| {
        Err(DocError::Invalid(format!(
            "bus name {:?} {why}",
            name.chars().take(60).collect::<String>()
        )))
    };
    if name.len() > MAX_BUS_NAME_LEN {
        return bad(format!("is longer than {MAX_BUS_NAME_LEN} characters"));
    }
    let Some(items) = items(name) else {
        return bad(format!(
            "must list 1 to {MAX_BUS_WIDTH} nets as D[0..7], SCK,MOSI,MISO or A[0..3],WR"
        ));
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        for line in item.lines() {
            if !valid_net_name(&line) {
                return bad(format!("has a line {line:?} that is no net name"));
            }
            if is_ground_name(&line) {
                return bad("holds ground, which needs no line: ground symbols are one net".into());
            }
            if !seen.insert(line.to_ascii_lowercase()) {
                return bad(format!("lists {line} twice"));
            }
        }
        out.push(match item {
            Item::One(n) => (*n).to_owned(),
            Item::Range { base, first, last } => format!("{base}[{first}..{last}]"),
        });
    }
    Ok(out.join(","))
}

/// A name without the path a flat schematic puts before it.
fn local(line: &str) -> &str {
    line.rsplit_once('.').map_or(line, |(_, n)| n)
}

/// Which lines meet where buses `a` and `b` of the same width are wired
/// together: lines with the same name if both list the same names (in any
/// order), else the first with the first and so on.
pub fn line_pairs(a: &str, b: &str) -> Vec<(String, String)> {
    let (a, b) = (bus_lines(a), bus_lines(b));
    let by_name: BTreeMap<String, &String> = b
        .iter()
        .map(|n| (local(n).to_ascii_lowercase(), n))
        .collect();
    let named: Option<Vec<(String, String)>> = a
        .iter()
        .map(|n| {
            let other = by_name.get(&local(n).to_ascii_lowercase())?;
            Some((n.clone(), (*other).clone()))
        })
        .collect();
    match named {
        Some(pairs) if a.len() == b.len() => pairs,
        _ => a.into_iter().zip(b).collect(),
    }
}

/// New names of the lines that change when a bus is renamed: lower-case old
/// name → new name. A line keeps its name if the new bus has it, and its
/// number if the new range holds that number; else, with as many lines as
/// before, the first becomes the first and so on. A line without a
/// successor is left out.
fn line_renames(old: &str, new: &str) -> BTreeMap<String, String> {
    let (old_items, new_items) = (
        items(old).unwrap_or_default(),
        items(new).unwrap_or_default(),
    );
    let (old_lines, new_lines) = (bus_lines(old), bus_lines(new));
    let kept: BTreeSet<String> = new_lines.iter().map(|n| n.to_ascii_lowercase()).collect();
    let same_width = old_lines.len() == new_lines.len();
    let mut out = BTreeMap::new();
    let mut at = 0;
    for (j, item) in old_items.iter().enumerate() {
        for line in item.lines() {
            let position = new_lines.get(at).filter(|_| same_width);
            at += 1;
            if kept.contains(&line.to_ascii_lowercase()) {
                continue;
            }
            let numbered = match (item, new_items.get(j)) {
                (
                    Item::Range { base: from, .. },
                    Some(Item::Range {
                        base: to,
                        first,
                        last,
                    }),
                ) => {
                    // The same letters with another range: the line is gone.
                    if from.eq_ignore_ascii_case(to) {
                        continue;
                    }
                    line.get(from.len()..)
                        .and_then(|n| n.parse::<u32>().ok())
                        .filter(|n| (*first.min(last)..=*first.max(last)).contains(n))
                        .map(|n| format!("{to}{n}"))
                }
                _ => None,
            };
            if let Some(to) = numbered.or_else(|| position.cloned()) {
                out.insert(line.to_ascii_lowercase(), to);
            }
        }
    }
    out
}

/// Distance of `p` from the segment `a`–`b`.
fn distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Whether `p` lies on the line through `points`.
fn on_line(p: (f32, f32), points: &[(f32, f32)]) -> bool {
    points.windows(2).any(
        |s| matches!((s.first(), s.get(1)), (Some(&a), Some(&b)) if distance(p, a, b) <= ON_BUS),
    )
}

impl Component {
    /// Points of a bus on the sheet, from its pin `1` to its pin `2`
    /// (empty for every other part).
    pub fn bus_points(&self) -> Vec<(f32, f32)> {
        if self.kind != ComponentKind::Bus {
            return Vec::new();
        }
        std::iter::once((0.0, 0.0))
            .chain(self.path.iter().copied())
            .map(|p| self.place(p))
            .collect()
    }

    /// Where a bus entry meets its bus.
    pub fn entry_tip(&self) -> (f32, f32) {
        self.place((1.0, 1.0))
    }

    /// Name of the bus behind `pin` of a part that is not a sheet block.
    fn bus_name(&self) -> Option<&str> {
        match self.kind {
            ComponentKind::Bus => self.value.as_deref(),
            ComponentKind::SheetPort => self.value.as_deref().filter(|v| is_bus_name(v)),
            _ => None,
        }
    }

    /// Name of the bus behind pin `pin`, `None` for the pin of one net.
    pub fn bus_at_pin<'a>(&'a self, pin: &'a str) -> Option<&'a str> {
        if self.kind == ComponentKind::Sheet {
            Some(pin).filter(|p| is_bus_name(p))
        } else {
            self.bus_name()
        }
    }

    /// Checks the bend points of a bus; other parts have none.
    pub(super) fn check_path(&self) -> Result<()> {
        if self.kind != ComponentKind::Bus {
            return if self.path.is_empty() {
                Ok(())
            } else {
                Err(DocError::Invalid(format!(
                    "{}: only a bus has points",
                    self.reference
                )))
            };
        }
        if self.path.len() > MAX_CORNERS {
            return Err(DocError::Limit(format!(
                "a bus with more than {} points",
                MAX_CORNERS + 1
            )));
        }
        let points = self.bus_points();
        points.iter().try_for_each(|&p| check_coord(p))?;
        if points.windows(2).all(|s| s.first() == s.get(1)) {
            return Err(DocError::Invalid(format!(
                "{}: a bus needs two different points",
                self.reference
            )));
        }
        Ok(())
    }
}

/// Path of a bus nobody drew: straight down, long enough for an entry per
/// line two grid units apart.
pub(super) fn default_path(name: &str) -> Vec<(f32, f32)> {
    vec![(0.0, 2.0 * bus_width(name) as f32 + 2.0)]
}

/// A drawing slip around buses, as [`Schematic::bus_slips`] reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusSlip {
    /// A bus entry that sits on no bus.
    Loose { entry: String, line: String },
    /// A bus entry on buses that do not carry its line.
    Foreign {
        entry: String,
        line: String,
        bus: String,
        name: String,
    },
    /// Two buses that touch and share no line.
    Touching { a: String, b: String },
}

impl Schematic {
    /// Name of the bus behind a pin, `None` for the pin of one net.
    pub fn bus_at<'a>(&'a self, p: &'a PinRef) -> Option<&'a str> {
        self.components.get(&p.component)?.bus_at_pin(&p.pin)
    }

    /// The buses of this sheet.
    pub fn buses(&self) -> impl Iterator<Item = &Component> {
        self.components
            .values()
            .filter(|c| c.kind == ComponentKind::Bus)
    }

    /// The entries that sit on bus `bus`, in the order of their references.
    pub fn entries_on(&self, bus: &Component) -> Vec<&Component> {
        let points = bus.bus_points();
        self.components
            .values()
            .filter(|c| c.kind == ComponentKind::BusEntry && on_line(c.entry_tip(), &points))
            .collect()
    }

    /// The bus a bus entry sits on, one with its line if there are several.
    pub fn bus_of_entry(&self, entry: &Component) -> Option<&Component> {
        let tip = entry.entry_tip();
        let line = entry.value.as_deref().unwrap_or_default();
        let mut touched: Vec<&Component> = self
            .buses()
            .filter(|b| on_line(tip, &b.bus_points()))
            .collect();
        touched.sort_by_key(|b| !carries(b, line));
        touched.first().copied()
    }

    /// Lines all wires between bus pins carry together.
    pub(super) fn bus_wire_lines(&self) -> usize {
        self.connections
            .iter()
            .filter_map(|k| self.bus_at(&k.a))
            .map(bus_width)
            .sum()
    }

    /// Checks that a wire may join pins `a` and `b`: two single pins, or
    /// two buses with as many lines.
    pub(super) fn check_wire_kinds(
        a: (&PinRef, Option<&str>),
        b: (&PinRef, Option<&str>),
        net: Option<&str>,
    ) -> Result<usize> {
        match (a.1, b.1) {
            (None, None) => Ok(1),
            (Some(x), Some(y)) => {
                let (nx, ny) = (bus_width(x), bus_width(y));
                if nx != ny {
                    Err(DocError::Invalid(format!(
                        "{} carries {x} ({nx} lines) and {} carries {y} ({ny} lines): only buses with as many lines can be wired together",
                        a.0, b.0
                    )))
                } else if net.is_some() {
                    Err(DocError::Invalid(format!(
                        "the wire {} - {} is a bus, which is named by its own name",
                        a.0, b.0
                    )))
                } else {
                    Ok(nx)
                }
            }
            (x, _) => {
                let (bus, one) = if x.is_some() { (a.0, b.0) } else { (b.0, a.0) };
                Err(DocError::Invalid(format!(
                    "{bus} is a bus and {one} a single wire: join it through a bus entry (schematic.connect_bus)"
                )))
            }
        }
    }

    /// The wires at `reference` that no longer fit after its value changed.
    pub fn check_wires_of(&self, reference: &str) -> Result<()> {
        for k in &self.connections {
            if k.a.component == reference || k.b.component == reference {
                Self::check_wire_kinds(
                    (&k.a, self.bus_at(&k.a)),
                    (&k.b, self.bus_at(&k.b)),
                    k.net.as_deref(),
                )?;
            }
        }
        Ok(())
    }

    /// Lines of wires a bus wire may still add (each line counts as one
    /// wire of the document's limit).
    pub(super) fn check_bus_room(&self, width: usize) -> Result<()> {
        if self.bus_wire_lines().saturating_add(width) > MAX_CONNECTIONS {
            return Err(DocError::Limit(format!(
                "more than {MAX_CONNECTIONS} lines in bus wires"
            )));
        }
        Ok(())
    }

    /// Draws a bus through `points` (sheet positions); returns its
    /// reference.
    pub fn add_bus(
        &mut self,
        reference: Option<&str>,
        name: &str,
        points: &[(f32, f32)],
    ) -> Result<String> {
        let r = self.add_component(ComponentKind::Bus, reference, Some(name.to_owned()), None)?;
        match self.shape_bus(&r, points) {
            Ok(()) => Ok(r),
            Err(e) => {
                self.components.remove(&r);
                Err(e)
            }
        }
    }

    /// Redraws bus `reference` through `points` (sheet positions). Its
    /// entries stay where they are.
    pub fn shape_bus(&mut self, reference: &str, points: &[(f32, f32)]) -> Result<()> {
        let c = self
            .components
            .get_mut(reference)
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        if c.kind != ComponentKind::Bus {
            return Err(DocError::Invalid(format!(
                "{reference} is a {}, not a bus",
                c.kind.as_str()
            )));
        }
        let Some((&first, rest)) = points.split_first() else {
            return Err(DocError::Invalid("a bus needs two different points".into()));
        };
        let mut new = c.clone();
        new.position = first;
        new.rotation = 0;
        new.path = rest
            .iter()
            .map(|p| (p.0 - first.0, p.1 - first.1))
            .collect();
        new.check_path()?;
        *c = new;
        Ok(())
    }

    /// Renames bus `reference` with every bus of that name it touches and
    /// the entries on them. Returns the entries that changed.
    pub fn rename_bus(&mut self, reference: &str, name: &str) -> Result<Vec<String>> {
        let name = check_bus_name(name)?;
        let start = self
            .components
            .get(reference)
            .filter(|c| c.kind == ComponentKind::Bus)
            .ok_or_else(|| DocError::NotFound(format!("bus {reference}")))?;
        let old = start.value.clone().unwrap_or_default();
        // The branches drawn onto this bus.
        let mut group: BTreeSet<String> = BTreeSet::from([reference.to_owned()]);
        let same: Vec<(&str, Vec<(f32, f32)>)> = self
            .buses()
            .filter(|b| {
                b.value
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(&old))
            })
            .map(|b| (b.reference.as_str(), b.bus_points()))
            .collect();
        let mut todo = vec![start.bus_points()];
        while let Some(points) = todo.pop() {
            for (r, other) in &same {
                if !group.contains(*r) && touch(&points, other) {
                    group.insert((*r).to_owned());
                    todo.push(other.clone());
                }
            }
        }
        let renames = line_renames(&old, &name);
        let mut changed = BTreeMap::new();
        for r in &group {
            for e in self
                .components
                .get(r)
                .map(|b| self.entries_on(b))
                .into_iter()
                .flatten()
            {
                let line = e.value.as_deref().unwrap_or_default().to_ascii_lowercase();
                if let Some(to) = renames.get(&line) {
                    changed.insert(e.reference.clone(), to.clone());
                }
            }
        }
        let before = self.components.clone();
        for r in &group {
            if let Some(c) = self.components.get_mut(r) {
                c.value = Some(name.clone());
            }
        }
        for (r, to) in &changed {
            if let Some(c) = self.components.get_mut(r) {
                c.value = Some(to.clone());
            }
        }
        for r in &group {
            if let Err(e) = self.check_wires_of(r) {
                self.components = before;
                return Err(e);
            }
        }
        Ok(changed.into_keys().collect())
    }

    /// `group` with the entries that sit on its buses, which go where the
    /// bus goes.
    pub(super) fn with_entries(&self, mut group: BTreeSet<String>) -> BTreeSet<String> {
        let lines: Vec<Vec<(f32, f32)>> = self
            .buses()
            .filter(|b| group.contains(&b.reference))
            .map(Component::bus_points)
            .collect();
        if !lines.is_empty() {
            group.extend(
                self.components
                    .values()
                    .filter(|c| c.kind == ComponentKind::BusEntry)
                    .filter(|c| lines.iter().any(|l| on_line(c.entry_tip(), l)))
                    .map(|c| c.reference.clone()),
            );
        }
        group
    }

    /// A bus name none of whose lines this sheet uses yet: `D[0..7]`,
    /// `A[0..7]`, `B[0..7]` …
    pub fn free_bus_name(&self) -> String {
        let mut used: BTreeSet<String> = BTreeSet::new();
        for c in self.components.values() {
            let Some(v) = &c.value else { continue };
            if c.kind == ComponentKind::Bus || (c.kind.names_net() && is_bus_name(v)) {
                used.extend(bus_lines(v).iter().map(|l| l.to_ascii_lowercase()));
            } else if c.kind.names_net() {
                used.insert(v.to_ascii_lowercase());
            }
        }
        used.extend(
            self.connections
                .iter()
                .filter_map(|k| k.net.as_deref())
                .map(str::to_ascii_lowercase),
        );
        let bases = ["D", "A", "B", "C", "Q", "P"].map(str::to_owned);
        bases
            .into_iter()
            .chain((1..).map(|k| format!("BUS{k}_")))
            .map(|base| format!("{base}[0..7]"))
            .find(|n| {
                bus_lines(n)
                    .iter()
                    .all(|l| !used.contains(&l.to_ascii_lowercase()))
            })
            .unwrap_or_else(|| "D[0..7]".to_owned())
    }

    /// Entries on no bus or on a bus without their line, and buses that
    /// touch and have nothing in common. None of it changes the circuit,
    /// which the names alone decide, but it is seldom what was meant.
    pub fn bus_slips(&self) -> Vec<BusSlip> {
        let mut out = Vec::new();
        for e in self
            .components
            .values()
            .filter(|c| c.kind == ComponentKind::BusEntry)
        {
            let line = e.value.clone().unwrap_or_default();
            match self.bus_of_entry(e) {
                None => out.push(BusSlip::Loose {
                    entry: e.reference.clone(),
                    line,
                }),
                Some(b) if !carries(b, &line) => out.push(BusSlip::Foreign {
                    entry: e.reference.clone(),
                    line,
                    bus: b.reference.clone(),
                    name: b.value.clone().unwrap_or_default(),
                }),
                Some(_) => {}
            }
        }
        /// A bus with its points and its lines in lower case.
        type Drawn<'a> = (&'a Component, Vec<(f32, f32)>, BTreeSet<String>);
        let buses: Vec<Drawn> = self
            .buses()
            .map(|b| {
                let name = b.value.as_deref().unwrap_or_default();
                let lines = bus_lines(name)
                    .iter()
                    .map(|l| l.to_ascii_lowercase())
                    .collect();
                (b, b.bus_points(), lines)
            })
            .collect();
        for (i, (a, pa, la)) in buses.iter().enumerate() {
            for (b, pb, lb) in buses.iter().skip(i + 1) {
                let wired = || {
                    self.connections.iter().any(|k| {
                        let (x, y) = (&k.a.component, &k.b.component);
                        (*x == a.reference && *y == b.reference)
                            || (*x == b.reference && *y == a.reference)
                    })
                };
                if la.is_disjoint(lb) && touch(pa, pb) && !wired() {
                    out.push(BusSlip::Touching {
                        a: a.reference.clone(),
                        b: b.reference.clone(),
                    });
                }
            }
        }
        out
    }
}

/// Whether bus `b` has a line called `line`.
fn carries(b: &Component, line: &str) -> bool {
    bus_lines(b.value.as_deref().unwrap_or_default())
        .iter()
        .any(|l| l.eq_ignore_ascii_case(line))
}

/// Whether an end of one line lies on the other.
fn touch(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    let ends = |l: &[(f32, f32)]| [l.first().copied(), l.last().copied()];
    ends(a).into_iter().flatten().any(|p| on_line(p, b))
        || ends(b).into_iter().flatten().any(|p| on_line(p, a))
}

#[cfg(test)]
mod tests {
    use super::super::{Connection, Net, Sheet};
    use super::*;
    use ComponentKind as K;

    fn pr(s: &str) -> PinRef {
        PinRef::parse(s).unwrap()
    }

    fn put(s: &mut Schematic, k: K, r: &str, v: Option<&str>, at: (f32, f32)) {
        s.add_component(k, Some(r), v.map(str::to_owned), None)
            .unwrap();
        s.move_component(r, at).unwrap();
    }

    fn wire(s: &mut Schematic, pairs: &[(&str, &str)]) {
        for (a, b) in pairs {
            s.connect(pr(a), pr(b), None).unwrap();
        }
    }

    fn net_of(nets: &[Net], pin: &str) -> Net {
        nets.iter()
            .find(|n| n.pins.contains(&pr(pin)))
            .unwrap()
            .clone()
    }

    #[test]
    fn bus_names_list_their_lines_in_order() {
        for (given, stored, lines) in [
            ("D[0..3]", "D[0..3]", "D0 D1 D2 D3"),
            ("d[3:1]", "d[3..1]", "d3 d2 d1"),
            (" SCK, MOSI ,MISO", "SCK,MOSI,MISO", "SCK MOSI MISO"),
            ("A[8..9],/WR", "", ""),
            ("A[8..9],WR", "A[8..9],WR", "A8 A9 WR"),
            ("X[5..5]", "X[5..5]", "X5"),
        ] {
            match check_bus_name(given) {
                Ok(n) => {
                    assert_eq!(n, stored);
                    assert_eq!(bus_lines(&n).join(" "), lines);
                    assert_eq!(bus_width(&n), bus_lines(&n).len());
                }
                Err(_) => assert_eq!(stored, "", "{given}"),
            }
        }
        for bad in [
            "",
            "D",
            "D3",
            "D[]",
            "D[0]",
            "D[0..]",
            "D[..3]",
            "D[0..3",
            "D[0..3]x",
            "D[-1..3]",
            "D[+1..3]",
            "D[0..128]",
            "D[0..4294967295]",
            "D[0..99999999999999999999]",
            "D[0..3][0..3]",
            "A,,B",
            "A,a",
            "D[0..3],D2",
            "GND,CLK",
            "a.b,c",
            "D 1,x",
            &"x,".repeat(100),
        ] {
            assert!(check_bus_name(bad).is_err(), "{bad}");
        }
        assert_eq!(bus_width("D[0..127]"), MAX_BUS_WIDTH);
        assert_eq!(bus_width("D[0..127],X"), 0);
    }

    #[test]
    fn pin_references_keep_the_dots_of_a_range() {
        for (text, component, pin) in [
            ("R1.2", "R1", "2"),
            ("SH1.R1.2", "SH1.R1", "2"),
            ("SH1.D[0..7]", "SH1", "D[0..7]"),
            ("SH1.SH2.A,D[0..7],E[1..2]", "SH1.SH2", "A,D[0..7],E[1..2]"),
        ] {
            let p = pr(text);
            assert_eq!((p.component.as_str(), p.pin.as_str()), (component, pin));
            assert_eq!(p.to_string(), text);
        }
        for bad in ["D[0..7]", "R1", ".1", "R1.", "x[a.b"] {
            assert!(PinRef::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn lines_meet_by_name_or_in_order() {
        let pairs = |a, b| {
            line_pairs(a, b)
                .iter()
                .map(|(x, y)| format!("{x}={y}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(pairs("D[0..2]", "Q[0..2]"), "D0=Q0 D1=Q1 D2=Q2");
        assert_eq!(pairs("D[0..2]", "Q[2..0]"), "D0=Q2 D1=Q1 D2=Q0");
        // The same names the other way round still meet by name, also with
        // the path a flat schematic gives them.
        assert_eq!(pairs("D[0..2]", "d[2..0]"), "D0=d0 D1=d1 D2=d2");
        assert_eq!(pairs("A,B", "SH1.B,SH1.A"), "A=SH1.A B=SH1.B");
        assert_eq!(pairs("D[0..1]", "D[1..2]"), "D0=D1 D1=D2");
    }

    /// A bus `D[0..3]` with an entry per line at each side: R0 … R3 on the
    /// left, Q0 … Q3 (resistors) on the right.
    fn ladder() -> Schematic {
        let mut s = Schematic::default();
        s.add_bus(Some("BUS1"), "D[0..3]", &[(10.0, 0.0), (10.0, 12.0)])
            .unwrap();
        for k in 0..4 {
            let y = 1.0 + 2.0 * k as f32;
            put(&mut s, K::Resistor, &format!("R{k}"), Some("1k"), (0.0, y));
            put(&mut s, K::Resistor, &format!("Q{k}"), Some("1k"), (20.0, y));
            let line = format!("D{k}");
            put(
                &mut s,
                K::BusEntry,
                &format!("BE{k}"),
                Some(&line),
                (9.0, y),
            );
            put(
                &mut s,
                K::BusEntry,
                &format!("BF{k}"),
                Some(&line),
                (11.0, y),
            );
            s.rotate_component(&format!("BF{k}"), 90).unwrap();
            wire(
                &mut s,
                &[
                    (&format!("R{k}.2"), &format!("BE{k}.1")),
                    (&format!("BF{k}.1"), &format!("Q{k}.1")),
                ],
            );
        }
        s.validate().unwrap();
        s
    }

    #[test]
    fn entries_join_wires_line_by_line() {
        let s = ladder();
        let nets = s.nets();
        for k in 0..4 {
            let n = net_of(&nets, &format!("R{k}.2"));
            assert_eq!(n.name, format!("D{k}"));
            assert_eq!(n.pins.len(), 4);
            assert!(n.pins.contains(&pr(&format!("Q{k}.1"))));
        }
        // The bus itself is on no net, and nothing to complain about.
        assert!(
            nets.iter()
                .all(|n| n.pins.iter().all(|p| p.component != "BUS1"))
        );
        assert!(s.unconnected_pins().iter().all(|p| p.component != "BUS1"));
        assert!(s.bus_slips().is_empty());
        assert_eq!(s.entries_on(&s.components["BUS1"]).len(), 8);
    }

    #[test]
    fn a_drawing_slip_is_reported_and_changes_nothing() {
        let mut s = ladder();
        let nets = s.nets();
        s.components.get_mut("BE0").unwrap().position = (5.0, 1.0);
        assert_eq!(s.nets(), nets);
        s.components.get_mut("BE1").unwrap().value = Some("D9".into());
        s.add_bus(Some("BUS2"), "A[0..1]", &[(10.0, 5.0), (30.0, 5.0)])
            .unwrap();
        assert_eq!(
            s.bus_slips(),
            [
                BusSlip::Loose {
                    entry: "BE0".into(),
                    line: "D0".into()
                },
                BusSlip::Foreign {
                    entry: "BE1".into(),
                    line: "D9".into(),
                    bus: "BUS1".into(),
                    name: "D[0..3]".into()
                },
                BusSlip::Touching {
                    a: "BUS1".into(),
                    b: "BUS2".into()
                },
            ]
        );
    }

    #[test]
    fn a_bus_moves_and_turns_with_its_entries() {
        let mut s = ladder();
        s.move_component("BUS1", (12.0, 1.0)).unwrap();
        assert_eq!(
            s.components["BUS1"].bus_points(),
            [(12.0, 1.0), (12.0, 13.0)]
        );
        assert_eq!(s.components["BE0"].position, (11.0, 2.0));
        assert!(s.bus_slips().is_empty());
        let before = s.clone();
        for _ in 0..4 {
            s.rotate_components(&["BUS1".into()]).unwrap();
            assert!(s.bus_slips().is_empty());
        }
        assert_eq!(s, before);
        // Off the sheet: refused whole.
        assert!(s.move_components(&["BUS1".into()], (0.0, 9_990.0)).is_err());
        assert_eq!(s, before);
    }

    #[test]
    fn renaming_a_bus_renames_its_entries_and_branches() {
        let mut s = ladder();
        s.add_bus(Some("BUS2"), "D[0..3]", &[(10.0, 12.0), (20.0, 12.0)])
            .unwrap();
        s.add_bus(Some("BUS3"), "D[0..3]", &[(40.0, 0.0), (40.0, 9.0)])
            .unwrap();
        let entries = |s: &Schematic| -> String {
            (0..4)
                .filter_map(|k| s.components[&format!("BE{k}")].value.clone())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(s.rename_bus("BUS1", "DATA[3:0]").unwrap().len(), 8);
        assert_eq!(entries(&s), "DATA0 DATA1 DATA2 DATA3");
        assert_eq!(s.components["BUS2"].value.as_deref(), Some("DATA[3..0]"));
        assert_eq!(s.components["BUS3"].value.as_deref(), Some("D[0..3]"));
        // Another range keeps the numbers; what falls out is reported.
        assert!(s.rename_bus("BUS1", "DATA[0..1]").unwrap().is_empty());
        assert_eq!(entries(&s), "DATA0 DATA1 DATA2 DATA3");
        assert_eq!(s.bus_slips().len(), 4);
        s.rename_bus("BUS1", "DATA[0..3]").unwrap();
        // A list takes the lines in order.
        s.rename_bus("BUS1", "SCK,MOSI,MISO,CS").unwrap();
        assert_eq!(entries(&s), "SCK MOSI MISO CS");
        assert!(s.rename_bus("BUS1", "X").is_err());
        assert!(s.rename_bus("BE1", "X[0..3]").is_err());
        assert!(s.bus_slips().is_empty());
    }

    /// Sheet `regs` with a bus port `Q[0..3]` whose lines go to R0 … R3,
    /// placed twice; both blocks wired to one bus.
    fn two_blocks() -> Schematic {
        let mut top = Schematic::default();
        top.add_sheet("regs", Sheet::with_ports(&["Q[0:3]", "CLK"], &[]).unwrap())
            .unwrap();
        let mut s = top.open_sheet("regs").unwrap();
        s.add_bus(Some("BUS1"), "X[3..0]", &[(12.0, 8.0), (12.0, 20.0)])
            .unwrap();
        wire(&mut s, &[("PORT1.1", "BUS1.1")]);
        for k in 0..4 {
            put(
                &mut s,
                K::Resistor,
                &format!("R{k}"),
                Some("1k"),
                (20.0, 9.0 + k as f32),
            );
            put(
                &mut s,
                K::BusEntry,
                &format!("BE{k}"),
                Some(&format!("X{k}")),
                (11.0, 9.0),
            );
            wire(&mut s, &[(&format!("R{k}.1"), &format!("BE{k}.1"))]);
        }
        top.close_sheet("regs", s).unwrap();
        put(&mut top, K::Sheet, "SH1", Some("regs"), (0.0, 0.0));
        put(&mut top, K::Sheet, "SH2", Some("regs"), (0.0, 20.0));
        top.add_bus(Some("BUS1"), "D[0..3]", &[(10.0, 0.0), (10.0, 12.0)])
            .unwrap();
        wire(
            &mut top,
            &[("SH1.Q[0..3]", "BUS1.1"), ("BUS1.2", "SH2.Q[0..3]")],
        );
        put(&mut top, K::Resistor, "R1", Some("1k"), (30.0, 0.0));
        put(&mut top, K::BusEntry, "BE1", Some("D1"), (9.0, 3.0));
        wire(&mut top, &[("R1.1", "BE1.1")]);
        top.validate().unwrap();
        top
    }

    #[test]
    fn a_bus_pin_takes_all_lines_into_a_sheet() {
        let mut top = two_blocks();
        assert_eq!(top.pins_of(&top.components["SH1"]), ["Q[0..3]", "CLK"]);
        assert_eq!(top.unwired_sheet_pins(), [pr("SH1.CLK"), pr("SH2.CLK")]);
        let flat = top.flat().unwrap();
        let nets = flat.nets();
        // D1 = Q1 = X2 inside, as X counts down.
        let n = net_of(&nets, "R1.1");
        assert_eq!(n.name, "D1");
        assert!(n.pins.contains(&pr("SH1.R2.1")) && n.pins.contains(&pr("SH2.R2.1")));
        // A line the top sheet does not use still joins both blocks.
        let n = net_of(&nets, "SH1.R3.1");
        assert_eq!(n.name, "SH1.X3");
        assert!(n.pins.contains(&pr("SH2.R3.1")));
        assert_eq!(
            n.pins.iter().filter(|p| p.component.contains(".R")).count(),
            2
        );
        // The two blocks wired to each other without a bus between them.
        top.remove_component("BUS1").unwrap();
        wire(&mut top, &[("SH1.Q[0..3]", "SH2.Q[0..3]")]);
        let flat = top.flat().unwrap();
        assert!(
            net_of(&flat.nets(), "SH1.R0.1")
                .pins
                .contains(&pr("SH2.R0.1"))
        );
        // A renamed port keeps its wire, one of another width loses it.
        let mut s = top.open_sheet("regs").unwrap();
        s.components.get_mut("PORT1").unwrap().value = Some("Z[0..3]".into());
        top.close_sheet("regs", s).unwrap();
        assert_eq!(top.connections[1].a, pr("SH1.Z[0..3]"));
        top.validate().unwrap();
        let mut s = top.open_sheet("regs").unwrap();
        s.remove_component("BUS1").unwrap();
        s.components.get_mut("PORT1").unwrap().value = Some("Z[0..7]".into());
        top.close_sheet("regs", s).unwrap();
        assert_eq!(top.connections.len(), 1);
        top.validate().unwrap();
    }

    #[test]
    fn a_supply_among_the_lines_stays_one_net_everywhere() {
        let mut top = two_blocks();
        let mut s = top.open_sheet("regs").unwrap();
        // Line X0 is also a supply on this sheet.
        put(&mut s, K::PowerPort, "PWR1", Some("X0"), (0.0, 0.0));
        put(&mut s, K::Resistor, "R9", Some("1k"), (0.0, 5.0));
        wire(&mut s, &[("PWR1.1", "R9.1")]);
        top.close_sheet("regs", s).unwrap();
        let flat = top.flat().unwrap();
        let n = net_of(&flat.nets(), "SH1.R0.1");
        assert_eq!(n.name, "X0");
        assert!(n.pins.contains(&pr("SH1.R9.1")) && n.pins.contains(&pr("SH2.R0.1")));
    }

    #[test]
    fn single_wires_and_buses_do_not_mix() {
        let mut s = two_blocks();
        put(&mut s, K::Resistor, "R2", Some("1k"), (30.0, 5.0));
        let e = s.connect(pr("R2.1"), pr("BUS1.1"), None).unwrap_err();
        assert!(e.to_string().contains("bus entry"), "{e}");
        s.add_bus(Some("BUS2"), "A[0..7]", &[(50.0, 0.0), (50.0, 9.0)])
            .unwrap();
        let e = s.connect(pr("BUS2.1"), pr("BUS1.1"), None).unwrap_err();
        assert!(e.to_string().contains("as many lines"), "{e}");
        let (a, b) = (pr("SH1.Q[0..3]"), pr("BUS1.1"));
        assert!(s.label_wire(&a, &b, Some("X".into())).is_err());
        assert!(s.connect(a, b, Some("X".into())).is_err());
        // Its wires pin the width of a bus.
        assert!(s.rename_bus("BUS1", "D[0..7]").is_err());
        assert_eq!(s.components["BUS1"].value.as_deref(), Some("D[0..3]"));
        s.rename_bus("BUS1", "E[0..3]").unwrap();
        assert_eq!(s.components["BE1"].value.as_deref(), Some("E1"));
        s.validate().unwrap();
    }

    #[test]
    fn hostile_buses_are_refused() {
        let good = ladder();
        let broken = |edit: &dyn Fn(&mut Schematic)| {
            let mut s = good.clone();
            edit(&mut s);
            assert!(s.validate().is_err());
            let _ = (s.nets(), s.bus_slips(), s.flat().map(|_| ()));
        };
        fn bus(s: &mut Schematic) -> &mut Component {
            s.components.get_mut("BUS1").unwrap()
        }
        broken(&|s| bus(s).path.clear());
        broken(&|s| bus(s).path = vec![(0.0, 0.0)]);
        broken(&|s| bus(s).path = vec![(f32::NAN, 0.0)]);
        broken(&|s| bus(s).path = vec![(9_995.0, 0.0)]);
        broken(&|s| bus(s).path = vec![(1.0, 0.0); MAX_CORNERS + 1]);
        broken(&|s| bus(s).value = Some("D[0..4000000000]".into()));
        broken(&|s| s.components.get_mut("R1").unwrap().path = vec![(1.0, 1.0)]);
        broken(&|s| s.components.get_mut("BE1").unwrap().value = Some("D[0..3]".into()));
        broken(&|s| {
            s.connections.push(Connection {
                a: pr("BUS1.1"),
                b: pr("R1.1"),
                net: None,
                corners: Vec::new(),
            });
        });
        let mut s = good.clone();
        assert!(s.add_bus(None, "D[0..3]", &[]).is_err());
        assert!(s.add_bus(None, "D[0..3]", &[(1.0, 1.0)]).is_err());
        assert!(s.add_bus(None, "D3", &[(1.0, 1.0), (2.0, 2.0)]).is_err());
        assert!(s.shape_bus("R1", &[(1.0, 1.0), (2.0, 2.0)]).is_err());
        assert_eq!(s, good);
        // Many wires times many lines stay within the wire limit.
        s.add_bus(Some("W1"), "W[0..127]", &[(50.0, 0.0), (50.0, 9.0)])
            .unwrap();
        s.add_bus(Some("W2"), "V[0..127]", &[(60.0, 0.0), (60.0, 9.0)])
            .unwrap();
        let k = Connection {
            a: pr("W1.1"),
            b: pr("W2.1"),
            net: None,
            corners: Vec::new(),
        };
        s.connections = vec![k; MAX_CONNECTIONS / 128];
        assert!(s.connect(pr("W1.2"), pr("W2.2"), None).is_err());
        s.validate().unwrap();
        s.connections.push(s.connections[0].clone());
        assert!(matches!(s.validate(), Err(DocError::Limit(_))));
    }

    #[test]
    fn free_names_and_files() {
        let mut s = ladder();
        assert_eq!(s.free_bus_name(), "A[0..7]");
        put(&mut s, K::NetLabel, "LBL1", Some("a5"), (0.0, 0.0));
        assert_eq!(s.free_bus_name(), "B[0..7]");
        // A bus placed from the library has room for its entries.
        let r = s
            .add_component(K::Bus, None, Some("Z[0:7]".into()), None)
            .unwrap();
        assert_eq!(s.components[&r].path, [(0.0, 18.0)]);
        assert_eq!(s.components[&r].value.as_deref(), Some("Z[0..7]"));
        let text = serde_json::to_string(&s).unwrap();
        let back: Schematic = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        // Copies bring the bus along; other parts are saved as before.
        let clip = s.copy(&["BUS1".into(), "BE0".into(), "R0".into()]).unwrap();
        let renamed = s.paste(&clip, (0.0, 30.0)).unwrap();
        assert_eq!(s.components[&renamed["BUS1"]].path, [(0.0, 12.0)]);
        assert!(
            !serde_json::to_string(&s.components["R0"])
                .unwrap()
                .contains("path")
        );
    }
}
