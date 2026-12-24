//! Hierarchical sheets: [`ComponentKind::Sheet`] blocks that open as their
//! own schematic, and the flat schematic behind them that simulation, rule
//! checks, parts list and board use.
//!
//! A sheet is stored once and may be placed any number of times. What its
//! parts are called in the flat schematic is their path: `SH1.R1` is `R1`
//! on the sheet that block `SH1` opens. Net names are local to a sheet
//! (`SH1.MID`), except ground and power ports, which are the same net on
//! every sheet; a [`ComponentKind::SheetPort`] joins its net, or all lines
//! of its bus, to the pin of the same name on the block.

use super::{
    Component, ComponentKind, Connection, MAX_COMPONENTS, MAX_CONNECTIONS, PinRef, Schematic,
    bus_lines, bus_width, check_value_text, is_bus_name, is_ground_name, stored_value,
    valid_subcircuit_name,
};
use crate::{DocError, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Most stored sheets, besides the top sheet.
pub const MAX_SHEETS: usize = 256;
/// Deepest nesting of sheets below the top sheet.
pub const MAX_SHEET_DEPTH: usize = 16;
/// Most placed sheets in a design, nested ones counted each time.
pub const MAX_SHEET_INSTANCES: usize = 10_000;
/// Longest path of a part (`SH1.SH2.R1`) in bytes.
pub const MAX_PATH_LEN: usize = 160;
/// Most ports of one sheet.
pub const MAX_SHEET_PORTS: usize = 256;

/// Grid units kept free between two sheets laid side by side in the flat
/// schematic.
const FLAT_GAP: f32 = 12.0;

/// The parts and wires of one sheet.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Sheet {
    pub components: BTreeMap<String, Component>,
    #[serde(default)]
    pub connections: Vec<Connection>,
}

/// A pin of a sheet block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetPin<'a> {
    pub name: &'a str,
    /// On the block's right side rather than its left.
    pub right: bool,
}

impl Sheet {
    /// The pins of this sheet's blocks: its ports, those on the left side
    /// first, each side from top to bottom as the ports are drawn. Ports
    /// with the same name (ASCII case ignored) are one pin.
    pub fn pins(&self) -> Vec<SheetPin<'_>> {
        let mut ports: Vec<&Component> = self
            .components
            .values()
            .filter(|c| c.kind == ComponentKind::SheetPort)
            .collect();
        let right = |c: &Component| c.rotation == 180;
        ports.sort_by(|a, b| {
            right(a)
                .cmp(&right(b))
                .then(a.position.1.total_cmp(&b.position.1))
                .then(a.position.0.total_cmp(&b.position.0))
                .then(a.reference.cmp(&b.reference))
        });
        let mut seen = BTreeSet::new();
        ports
            .into_iter()
            .filter_map(|c| {
                let name = c.value.as_deref()?;
                seen.insert(name.to_ascii_lowercase()).then(|| SheetPin {
                    name,
                    right: right(c),
                })
            })
            .collect()
    }

    /// The port that brings out each pin (lower-case name → reference).
    fn port_references(&self) -> BTreeMap<String, &str> {
        let mut out = BTreeMap::new();
        for c in self.components.values() {
            if let (ComponentKind::SheetPort, Some(v)) = (c.kind, &c.value) {
                out.entry(v.to_ascii_lowercase())
                    .or_insert(c.reference.as_str());
            }
        }
        out
    }
}

/// `stage/X1` for component `c` of sheet `stage`, `X1` for one of the top
/// sheet.
pub(super) fn located(sheet: Option<&str>, c: &Component) -> String {
    match sheet {
        Some(s) => format!("{s}/{}", c.reference),
        None => c.reference.clone(),
    }
}

/// What a sheet holds with everything inside its blocks.
#[derive(Debug, Clone, Copy, Default)]
struct Load {
    instances: usize,
    parts: usize,
    wires: usize,
    depth: usize,
    path: usize,
}

/// The flat schematic while it is put together.
struct Flat {
    out: Schematic,
    instances: usize,
    /// Left edge of the next sheet, and the top edge of all of them.
    next_x: f32,
    top: f32,
}

impl Schematic {
    /// Whether the top sheet holds sheet blocks.
    pub fn is_hierarchical(&self) -> bool {
        self.components
            .values()
            .any(|c| c.kind == ComponentKind::Sheet)
    }

    /// The parts of every sheet with the sheet they are on (`None` = the
    /// top sheet). A sheet counts once, however often it is placed.
    pub fn every_component(&self) -> impl Iterator<Item = (Option<&str>, &Component)> {
        self.components.values().map(|c| (None, c)).chain(
            self.sheets
                .iter()
                .flat_map(|(n, s)| s.components.values().map(move |c| (Some(n.as_str()), c))),
        )
    }

    /// Blocks that open sheet `name` (`stage/SH1` on sheet `stage`).
    pub fn sheet_users(&self, name: &str) -> Vec<String> {
        self.every_component()
            .filter(|(_, c)| c.kind == ComponentKind::Sheet && c.value.as_deref() == Some(name))
            .map(|(sheet, c)| located(sheet, c))
            .collect()
    }

    /// Every place of sheet `name` in the design, as paths (`SH1`,
    /// `SH1.SH2`), at most `limit`.
    pub fn sheet_instances(&self, name: &str, limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut todo: Vec<(String, &BTreeMap<String, Component>, usize)> =
            vec![(String::new(), &self.components, 0)];
        let mut visited = 0;
        while let Some((path, components, depth)) = todo.pop() {
            visited += 1;
            if visited > MAX_SHEET_INSTANCES || out.len() >= limit || depth > MAX_SHEET_DEPTH {
                break;
            }
            for c in components
                .values()
                .filter(|c| c.kind == ComponentKind::Sheet)
            {
                let Some((key, sheet)) = c
                    .value
                    .as_deref()
                    .and_then(|v| self.sheets.get_key_value(v))
                else {
                    continue;
                };
                let inner = format!("{path}{}", c.reference);
                if key == name && out.len() < limit {
                    out.push(inner.clone());
                }
                todo.push((format!("{inner}."), &sheet.components, depth + 1));
            }
        }
        out.sort();
        out
    }

    /// Every sheet a block opens, with its places ([`Self::sheet_instances`]),
    /// in the order of the first one: outer sheets before inner ones.
    pub fn placed_sheets(&self) -> Vec<(String, Vec<String>)> {
        let mut out: Vec<(String, Vec<String>)> = self
            .sheets
            .keys()
            .map(|n| (n.clone(), self.sheet_instances(n, MAX_SHEET_INSTANCES)))
            .filter(|(_, at)| !at.is_empty())
            .collect();
        let first = |at: &[String]| at.iter().map(|p| (p.matches('.').count(), p.clone())).min();
        out.sort_by_cached_key(|(_, at)| first(at));
        out
    }

    /// The stored (lower-case) name of sheet `name`, which must exist.
    pub fn sheet_name(&self, name: &str) -> Result<String> {
        let key = name.trim().to_ascii_lowercase();
        if self.sheets.contains_key(&key) {
            Ok(key)
        } else {
            Err(DocError::NotFound(format!(
                "sheet {:?} (create it with schematic.add_sheet)",
                name.chars().take(64).collect::<String>()
            )))
        }
    }

    /// The pins of a sheet block.
    pub fn sheet_pins(&self, c: &Component) -> Vec<SheetPin<'_>> {
        c.value
            .as_ref()
            .filter(|_| c.kind == ComponentKind::Sheet)
            .and_then(|v| self.sheets.get(v))
            .map(Sheet::pins)
            .unwrap_or_default()
    }

    /// A free, valid name for a new sheet, or why `name` is not one.
    pub fn new_sheet_name(&self, name: &str) -> Result<String> {
        let key = name.trim().to_ascii_lowercase();
        if !valid_subcircuit_name(&key) {
            return Err(DocError::Invalid(format!(
                "sheet name {:?} must be 1-64 ASCII letters, digits, _ - + #",
                name.chars().take(80).collect::<String>()
            )));
        }
        if self.sheets.contains_key(&key) {
            return Err(DocError::Invalid(format!("sheet {key} already exists")));
        }
        if self.sheets.len() >= MAX_SHEETS {
            return Err(DocError::Limit(format!("more than {MAX_SHEETS} sheets")));
        }
        Ok(key)
    }

    /// Stores a new sheet; returns its name (lower case).
    pub fn add_sheet(&mut self, name: &str, sheet: Sheet) -> Result<String> {
        let key = self.new_sheet_name(name)?;
        self.sheets.insert(key.clone(), sheet);
        if let Err(e) = self.validate() {
            self.sheets.remove(&key);
            return Err(e);
        }
        Ok(key)
    }

    /// Removes a sheet no block opens.
    pub fn remove_sheet(&mut self, name: &str) -> Result<String> {
        let key = self.sheet_name(name)?;
        let users = self.sheet_users(&key);
        if !users.is_empty() {
            return Err(DocError::Invalid(format!(
                "sheet {key} is still used by {}",
                users.join(", ")
            )));
        }
        self.sheets.remove(&key);
        Ok(key)
    }

    /// Renames a sheet and points its blocks to the new name.
    pub fn rename_sheet(&mut self, name: &str, new_name: &str) -> Result<String> {
        let old = self.sheet_name(name)?;
        if new_name.trim().eq_ignore_ascii_case(&old) {
            return Ok(old);
        }
        // The number of sheets stays the same, so a full document may
        // still rename.
        let sheet = self.sheets.remove(&old);
        let new = match self.new_sheet_name(new_name) {
            Ok(n) => n,
            Err(e) => {
                self.sheets.extend(sheet.map(|s| (old, s)));
                return Err(e);
            }
        };
        self.sheets.extend(sheet.map(|s| (new.clone(), s)));
        for level in self.levels_mut() {
            for c in level.0.values_mut() {
                if c.kind == ComponentKind::Sheet && c.value.as_deref() == Some(old.as_str()) {
                    c.value = Some(new.clone());
                }
            }
        }
        Ok(new)
    }

    /// Parts and wires of every sheet, the top sheet first.
    fn levels_mut(
        &mut self,
    ) -> impl Iterator<Item = (&mut BTreeMap<String, Component>, &mut Vec<Connection>)> {
        std::iter::once((&mut self.components, &mut self.connections)).chain(
            self.sheets
                .values_mut()
                .map(|s| (&mut s.components, &mut s.connections)),
        )
    }

    /// Sheet `name` as a schematic of its own, with every definition of
    /// the document, for looking at or editing it. [`Self::close_sheet`]
    /// takes an edited one back.
    pub fn open_sheet(&self, name: &str) -> Result<Schematic> {
        let key = self.sheet_name(name)?;
        let sheet = self.sheets.get(&key).cloned().unwrap_or_default();
        Ok(Schematic {
            components: sheet.components,
            connections: sheet.connections,
            subcircuits: self.subcircuits.clone(),
            mos_models: self.mos_models.clone(),
            sheets: self.sheets.clone(),
        })
    }

    /// Takes back sheet `name` from [`Self::open_sheet`]. The wires to its
    /// blocks follow its ports: a renamed port keeps them, a removed one
    /// loses them, and so does one that now has another number of lines.
    pub fn close_sheet(&mut self, name: &str, edited: Schematic) -> Result<()> {
        let key = self.sheet_name(name)?;
        let old = self.sheets.get(&key).cloned().unwrap_or_default();
        let new = Sheet {
            components: edited.components,
            connections: edited.connections,
        };
        self.subcircuits = edited.subcircuits;
        self.mos_models = edited.mos_models;
        self.sheets = edited.sheets;
        let renames = port_changes(&old, &new);
        self.sheets.insert(key.clone(), new);
        if !renames.is_empty() {
            for (components, connections) in self.levels_mut() {
                let block = |p: &PinRef| {
                    components.get(&p.component).is_some_and(|c| {
                        c.kind == ComponentKind::Sheet && c.value.as_deref() == Some(key.as_str())
                    })
                };
                connections.retain_mut(|k| {
                    for p in [&mut k.a, &mut k.b] {
                        if block(p)
                            && let Some(to) = renames.get(&p.pin)
                        {
                            match to {
                                Some(pin) => p.pin.clone_from(pin),
                                None => return false,
                            }
                        }
                    }
                    k.a != k.b
                });
            }
        }
        self.check_hierarchy()
    }

    /// Runs `edit` on the sheet that holds the part at `path` (`SH1.R1`),
    /// with the part's reference there. The change shows in every place of
    /// that sheet.
    pub fn edit_part<T, E: From<DocError>>(
        &mut self,
        path: &str,
        edit: impl FnOnce(&mut Schematic, &str) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let (sheet, r) = self
            .locate(path)
            .map(|(s, r)| (s.map(str::to_owned), r.to_owned()))
            .ok_or_else(|| DocError::NotFound(format!("component {path}")))?;
        let Some(sheet) = sheet else {
            return edit(self, &r);
        };
        let mut open = self.open_sheet(&sheet)?;
        let out = edit(&mut open, &r)?;
        self.close_sheet(&sheet, open)?;
        Ok(out)
    }

    /// The sheet (`None` = the top sheet) and the reference on it of the
    /// part at `path`, if there is one.
    pub fn locate<'a>(&'a self, path: &'a str) -> Option<(Option<&'a str>, &'a str)> {
        let mut sheet: Option<&str> = None;
        let mut components = &self.components;
        let mut rest = path;
        while let Some((block, inner)) = rest.split_once('.') {
            let c = components
                .get(block)
                .filter(|c| c.kind == ComponentKind::Sheet)?;
            let (name, s) = self.sheets.get_key_value(c.value.as_deref()?)?;
            sheet = Some(name);
            components = &s.components;
            rest = inner;
        }
        components.contains_key(rest).then_some((sheet, rest))
    }

    /// The part at `path` (`R1`, or `SH1.R1` inside block `SH1`).
    pub fn component_at(&self, path: &str) -> Option<&Component> {
        let (sheet, r) = self.locate(path)?;
        match sheet {
            Some(s) => self.sheets.get(s)?.components.get(r),
            None => self.components.get(r),
        }
    }

    /// Checks every stored sheet and the hierarchy they form.
    pub(super) fn check_sheets(&self) -> Result<()> {
        if self.sheets.len() > MAX_SHEETS {
            return Err(DocError::Limit(format!("more than {MAX_SHEETS} sheets")));
        }
        for (name, s) in &self.sheets {
            if !valid_subcircuit_name(name) || name.to_ascii_lowercase() != *name {
                return Err(DocError::Invalid(format!(
                    "sheet name {:?} must be 1-64 lower-case ASCII letters, digits, _ - + #",
                    name.chars().take(80).collect::<String>()
                )));
            }
            self.check_level(&s.components, &s.connections)
                .map_err(|e| match e {
                    DocError::Limit(m) => DocError::Limit(format!("sheet {name}: {m}")),
                    DocError::NotFound(m) => DocError::NotFound(format!("sheet {name}: {m}")),
                    DocError::Invalid(m) => DocError::Invalid(format!("sheet {name}: {m}")),
                    other => other,
                })?;
        }
        self.check_hierarchy()
    }

    /// Checks that no sheet holds itself and that the flat schematic stays
    /// within the limits, without making it.
    pub fn check_hierarchy(&self) -> Result<()> {
        if self.sheets.is_empty() {
            return Ok(());
        }
        let mut known = BTreeMap::new();
        for (name, s) in &self.sheets {
            if s.pins().len() > MAX_SHEET_PORTS {
                return Err(DocError::Limit(format!(
                    "sheet {name}: more than {MAX_SHEET_PORTS} ports"
                )));
            }
            self.load_of(name, &mut known, &mut Vec::new())?;
        }
        let total = self.sum(
            &self.components,
            &self.connections,
            &mut known,
            &mut Vec::new(),
        )?;
        let over = |what: &str, max: usize| {
            Err(DocError::Limit(format!(
                "more than {max} {what} in all sheets together"
            )))
        };
        if total.instances > MAX_SHEET_INSTANCES {
            over("placed sheets", MAX_SHEET_INSTANCES)
        } else if total.parts > MAX_COMPONENTS {
            over("components", MAX_COMPONENTS)
        } else if total.wires > MAX_CONNECTIONS {
            over("connections", MAX_CONNECTIONS)
        } else {
            Ok(())
        }
    }

    fn load_of(
        &self,
        name: &str,
        known: &mut BTreeMap<String, Load>,
        open: &mut Vec<String>,
    ) -> Result<Load> {
        if let Some(l) = known.get(name) {
            return Ok(*l);
        }
        if open.iter().any(|o| o == name) {
            return Err(DocError::Invalid(format!(
                "sheet {name} would contain itself ({} > {name})",
                open.join(" > ")
            )));
        }
        if open.len() > MAX_SHEET_DEPTH {
            return Err(DocError::Limit(format!(
                "sheets nested deeper than {MAX_SHEET_DEPTH} levels"
            )));
        }
        let Some(sheet) = self.sheets.get(name) else {
            return Err(DocError::NotFound(format!("sheet {name:?}")));
        };
        open.push(name.to_owned());
        let load = self.sum(&sheet.components, &sheet.connections, known, open)?;
        open.pop();
        known.insert(name.to_owned(), load);
        Ok(load)
    }

    fn sum(
        &self,
        components: &BTreeMap<String, Component>,
        connections: &[Connection],
        known: &mut BTreeMap<String, Load>,
        open: &mut Vec<String>,
    ) -> Result<Load> {
        // Each line of a bus wire counts as a wire.
        let lines = |k: &Connection| {
            components
                .get(&k.a.component)
                .and_then(|c| c.bus_at_pin(&k.a.pin))
                .map_or(1, bus_width)
        };
        let mut t = Load {
            wires: connections
                .iter()
                .fold(0, |n: usize, k| n.saturating_add(lines(k))),
            ..Load::default()
        };
        for c in components.values() {
            if c.kind != ComponentKind::Sheet {
                t.parts = t.parts.saturating_add(1);
                // A net name counts like a reference.
                let bus = c.kind == ComponentKind::Bus;
                let name = c
                    .value
                    .as_deref()
                    .filter(|_| c.kind.names_net() || bus)
                    .map_or(0, |v| {
                        if is_bus_name(v) {
                            bus_lines(v).iter().map(String::len).max().unwrap_or(0)
                        } else {
                            v.len()
                        }
                    });
                t.path = t.path.max(c.reference.len().max(name));
                continue;
            }
            let l = self.load_of(c.value.as_deref().unwrap_or_default(), known, open)?;
            t.instances = t.instances.saturating_add(l.instances).saturating_add(1);
            t.parts = t.parts.saturating_add(l.parts);
            t.wires = t.wires.saturating_add(l.wires);
            t.depth = t.depth.max(l.depth + 1);
            t.path = t.path.max(c.reference.len() + 1 + l.path);
        }
        if t.depth > MAX_SHEET_DEPTH {
            return Err(DocError::Limit(format!(
                "sheets nested deeper than {MAX_SHEET_DEPTH} levels"
            )));
        }
        if t.path > MAX_PATH_LEN {
            return Err(DocError::Limit(format!(
                "a path through the sheets longer than {MAX_PATH_LEN} characters"
            )));
        }
        Ok(t)
    }

    /// The schematic with every sheet block replaced by what is on its
    /// sheet: parts called by their path (`SH1.R1`), net names local to a
    /// sheet with its path before them (`SH1.MID`). Without sheet blocks
    /// it is this schematic itself. Positions put each sheet beside the
    /// last one (the board's first placement follows them); wires lose
    /// their corners.
    pub fn flat(&self) -> Result<Cow<'_, Schematic>> {
        if !self.is_hierarchical() {
            return Ok(Cow::Borrowed(self));
        }
        let (mut right, mut top) = (0.0_f32, 0.0_f32);
        for (i, c) in self.components.values().enumerate() {
            right = if i == 0 {
                c.position.0
            } else {
                right.max(c.position.0)
            };
            top = if i == 0 {
                c.position.1
            } else {
                top.min(c.position.1)
            };
        }
        let mut flat = Flat {
            out: Schematic {
                subcircuits: self.subcircuits.clone(),
                mos_models: self.mos_models.clone(),
                ..Schematic::default()
            },
            instances: 0,
            next_x: right + FLAT_GAP,
            top,
        };
        self.expand("", &self.components, &self.connections, 0, &mut flat)?;
        Ok(Cow::Owned(flat.out))
    }

    fn expand(
        &self,
        path: &str,
        components: &BTreeMap<String, Component>,
        connections: &[Connection],
        depth: usize,
        flat: &mut Flat,
    ) -> Result<()> {
        if depth > MAX_SHEET_DEPTH {
            return Err(DocError::Limit(format!(
                "sheets nested deeper than {MAX_SHEET_DEPTH} levels"
            )));
        }
        flat.instances += 1;
        if flat.instances > MAX_SHEET_INSTANCES + 1
            || flat.out.components.len() + components.len() > MAX_COMPONENTS
            || flat.out.connections.len() + connections.len() > MAX_CONNECTIONS
        {
            return Err(DocError::Limit(
                "the sheets together hold too many parts".into(),
            ));
        }
        // Names of a sheet's own nets. A label called like a power port on
        // the sheet is on that supply.
        let supplies: BTreeSet<String> = components
            .values()
            .filter(|c| c.kind == ComponentKind::PowerPort)
            .filter_map(|c| c.value.as_deref())
            .map(str::to_ascii_lowercase)
            .collect();
        let local = |n: &str| {
            if is_ground_name(n) || supplies.contains(&n.to_ascii_lowercase()) {
                n.to_owned()
            } else {
                format!("{path}{n}")
            }
        };
        // A bus name whose lines get the names their nets get.
        let local_bus = |n: &str| {
            let global = |l: &String| supplies.contains(&l.to_ascii_lowercase());
            let items = n.split(',').map(|item| {
                let lines = bus_lines(item);
                if lines.iter().any(global) {
                    lines.iter().map(|l| local(l)).collect::<Vec<_>>().join(",")
                } else {
                    local(item)
                }
            });
            items.collect::<Vec<_>>().join(",")
        };
        // This sheet's place beside the ones before it.
        let shift = if path.is_empty() {
            (0.0, 0.0)
        } else {
            let xs = || components.values().map(|c| c.position.0);
            let left = xs().fold(f32::MAX, f32::min);
            let right = xs().fold(f32::MIN, f32::max);
            let top = components
                .values()
                .map(|c| c.position.1)
                .fold(f32::MAX, f32::min);
            if components.is_empty() {
                (0.0, 0.0)
            } else {
                let dx = flat.next_x - left;
                flat.next_x += right - left + FLAT_GAP;
                (dx, flat.top - top)
            }
        };
        let mut blocks = Vec::new();
        for c in components.values() {
            if c.kind == ComponentKind::Sheet {
                let sheet = c
                    .value
                    .as_deref()
                    .and_then(|v| self.sheets.get(v))
                    .ok_or_else(|| {
                        DocError::NotFound(format!("the sheet of {path}{}", c.reference))
                    })?;
                blocks.push((c.reference.as_str(), sheet));
                continue;
            }
            let reference = format!("{path}{}", c.reference);
            let value = match c.kind {
                ComponentKind::Bus => c.value.as_deref().map(local_bus),
                ComponentKind::NetLabel | ComponentKind::SheetPort | ComponentKind::BusEntry => {
                    c.value.as_deref().map(|v| {
                        if is_bus_name(v) {
                            local_bus(v)
                        } else {
                            local(v)
                        }
                    })
                }
                _ => c.value.clone(),
            };
            flat.out.components.insert(
                reference.clone(),
                Component {
                    reference,
                    value,
                    position: (c.position.0 + shift.0, c.position.1 + shift.1),
                    ..c.clone()
                },
            );
        }
        // A block's pin is the port behind it. (A sheet's ports are listed
        // once per block, no more work than expanding the block.)
        let ports: BTreeMap<&str, BTreeMap<String, &str>> = blocks
            .iter()
            .map(|(r, sheet)| (*r, sheet.port_references()))
            .collect();
        let pin = |p: &PinRef| -> Option<PinRef> {
            Some(match ports.get(p.component.as_str()) {
                None => PinRef {
                    component: format!("{path}{}", p.component),
                    pin: p.pin.clone(),
                },
                Some(ports) => PinRef {
                    component: format!(
                        "{path}{}.{}",
                        p.component,
                        ports.get(&p.pin.to_ascii_lowercase())?
                    ),
                    pin: "1".to_owned(),
                },
            })
        };
        for k in connections {
            if let (Some(a), Some(b)) = (pin(&k.a), pin(&k.b)) {
                flat.out.connections.push(Connection {
                    a,
                    b,
                    net: k.net.as_deref().map(local),
                    corners: Vec::new(),
                });
            }
        }
        for (r, sheet) in &blocks {
            self.expand(
                &format!("{path}{r}."),
                &sheet.components,
                &sheet.connections,
                depth + 1,
                flat,
            )?;
        }
        Ok(())
    }

    /// Of a flat schematic: every name given to a net, in lower case, with
    /// a pin on that net. The net itself may have another name (`SH1.IN`
    /// is called like the net its block's pin is wired to).
    pub fn net_aliases(&self) -> BTreeMap<String, PinRef> {
        let mut out = BTreeMap::new();
        for c in self.components.values().filter(|c| c.kind.names_net()) {
            if let Some(n) = c.value.as_ref().filter(|n| !is_bus_name(n)) {
                out.entry(n.to_ascii_lowercase()).or_insert_with(|| PinRef {
                    component: c.reference.clone(),
                    pin: "1".to_owned(),
                });
            }
        }
        for k in &self.connections {
            if let Some(n) = &k.net {
                out.entry(n.to_ascii_lowercase())
                    .or_insert_with(|| k.a.clone());
            }
        }
        out
    }

    /// Pins of sheet blocks without a wire, on every placed sheet, as
    /// paths (`SH1.IN`).
    pub fn unwired_sheet_pins(&self) -> Vec<PinRef> {
        let mut out = Vec::new();
        let mut todo = vec![(
            String::new(),
            &self.components,
            self.connections.as_slice(),
            0,
        )];
        let mut visited = 0;
        while let Some((path, components, connections, depth)) = todo.pop() {
            visited += 1;
            if visited > MAX_SHEET_INSTANCES + 1 || depth > MAX_SHEET_DEPTH {
                break;
            }
            let wired: BTreeSet<(&str, &str)> = connections
                .iter()
                .flat_map(|k| [&k.a, &k.b])
                .map(|p| (p.component.as_str(), p.pin.as_str()))
                .collect();
            for c in components
                .values()
                .filter(|c| c.kind == ComponentKind::Sheet)
            {
                for p in self.sheet_pins(c) {
                    if !wired.contains(&(c.reference.as_str(), p.name)) {
                        out.push(PinRef {
                            component: format!("{path}{}", c.reference),
                            pin: p.name.to_owned(),
                        });
                    }
                }
                if let Some(s) = c.value.as_deref().and_then(|v| self.sheets.get(v)) {
                    todo.push((
                        format!("{path}{}.", c.reference),
                        &s.components,
                        s.connections.as_slice(),
                        depth + 1,
                    ));
                }
            }
        }
        out.sort();
        out
    }

    /// `names` and every sheet they hold, directly or not.
    pub(super) fn sheets_within<'a>(
        &'a self,
        names: impl Iterator<Item = &'a str>,
    ) -> BTreeMap<String, Sheet> {
        let mut out = BTreeMap::new();
        let mut todo: Vec<&str> = names.collect();
        while let Some(n) = todo.pop() {
            let Some(s) = self.sheets.get(n) else {
                continue;
            };
            if out.insert(n.to_owned(), s.clone()).is_none() {
                todo.extend(
                    s.components
                        .values()
                        .filter(|c| c.kind == ComponentKind::Sheet)
                        .filter_map(|c| c.value.as_deref()),
                );
            }
        }
        out
    }
}

/// Block pins that change when `old` becomes `new`: old name → new name,
/// or `None` for a pin that goes away.
fn port_changes(old: &Sheet, new: &Sheet) -> BTreeMap<String, Option<String>> {
    let now: BTreeMap<String, &str> = new
        .pins()
        .into_iter()
        .map(|p| (p.name.to_ascii_lowercase(), p.name))
        .collect();
    let mut out = BTreeMap::new();
    for pin in old.pins() {
        let to = now
            .get(&pin.name.to_ascii_lowercase())
            .copied()
            .or_else(|| {
                // The same port under a new name.
                old.components
                    .values()
                    .filter(|c| {
                        c.kind == ComponentKind::SheetPort
                            && c.value
                                .as_deref()
                                .is_some_and(|v| v.eq_ignore_ascii_case(pin.name))
                    })
                    .find_map(|c| {
                        let c = new.components.get(&c.reference)?;
                        let v = c
                            .value
                            .as_deref()
                            .filter(|_| c.kind == ComponentKind::SheetPort)?;
                        now.get(&v.to_ascii_lowercase()).copied()
                    })
            });
        // A wire fits only a pin with as many lines.
        let to = to.filter(|to| bus_width(to) == bus_width(pin.name));
        if to != Some(pin.name) {
            out.insert(pin.name.to_owned(), to.map(str::to_owned));
        }
    }
    out
}

/// A port component named `name` for a new sheet.
fn port(reference: &str, name: &str, right: bool, at: (f32, f32)) -> Result<Component> {
    check_value_text(ComponentKind::SheetPort, Some(name))?;
    Ok(Component {
        reference: reference.to_owned(),
        kind: ComponentKind::SheetPort,
        value: Some(stored_value(ComponentKind::SheetPort, name.to_owned())),
        source: None,
        position: at,
        params: BTreeMap::new(),
        rotation: if right { 180 } else { 0 },
        footprint: None,
        pad_map: BTreeMap::new(),
        program: None,
        path: Vec::new(),
    })
}

impl Sheet {
    /// A sheet that holds only ports: `left` down its left side, `right`
    /// down its right side.
    pub fn with_ports(left: &[&str], right: &[&str]) -> Result<Self> {
        let mut s = Self::default();
        let sides = left
            .iter()
            .enumerate()
            .map(|(i, n)| (i, *n, false))
            .chain(right.iter().enumerate().map(|(i, n)| (i, *n, true)));
        for (k, (row, name, is_right)) in sides.enumerate() {
            if k >= MAX_SHEET_PORTS {
                return Err(DocError::Limit(format!(
                    "more than {MAX_SHEET_PORTS} ports"
                )));
            }
            if s.port_references().contains_key(&name.to_ascii_lowercase()) {
                return Err(DocError::Invalid(format!("port {name} is given twice")));
            }
            let r = format!("PORT{}", k + 1);
            let at = (if is_right { 40.0 } else { 8.0 }, 8.0 + 4.0 * row as f32);
            s.components
                .insert(r.clone(), port(&r, name, is_right, at)?);
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ComponentKind as K;

    fn pr(s: &str) -> PinRef {
        PinRef::parse(s).unwrap()
    }

    fn put(s: &mut Schematic, k: K, r: &str, v: Option<&str>) {
        s.add_component(k, Some(r), v.map(str::to_owned), None)
            .unwrap();
    }

    fn wire(s: &mut Schematic, pairs: &[(&str, &str)]) {
        for (a, b) in pairs {
            s.connect(pr(a), pr(b), None).unwrap();
        }
    }

    /// Sheet `div` (IN and OUT ports, R1 over R2 to ground, label MID on
    /// the output) placed twice in a row: V1 -> SH1 -> SH2 -> R9.
    fn two_dividers() -> Schematic {
        let mut top = Schematic::default();
        top.add_sheet("DIV", Sheet::with_ports(&["IN"], &["OUT"]).unwrap())
            .unwrap();
        let mut s = top.open_sheet("div").unwrap();
        put(&mut s, K::Resistor, "R1", Some("1k"));
        put(&mut s, K::Resistor, "R2", Some("1k"));
        put(&mut s, K::Ground, "GND1", None);
        put(&mut s, K::NetLabel, "LBL1", Some("MID"));
        wire(
            &mut s,
            &[
                ("PORT1.1", "R1.1"),
                ("R1.2", "R2.1"),
                ("R2.1", "PORT2.1"),
                ("LBL1.1", "R1.2"),
                ("R2.2", "GND1.1"),
            ],
        );
        top.close_sheet("div", s).unwrap();
        put(&mut top, K::VoltageSource, "V1", None);
        put(&mut top, K::Ground, "GND1", None);
        put(&mut top, K::Sheet, "SH1", Some("div"));
        put(&mut top, K::Sheet, "SH2", Some("Div"));
        put(&mut top, K::Resistor, "R9", Some("1k"));
        wire(
            &mut top,
            &[
                ("V1.1", "SH1.IN"),
                ("V1.2", "GND1.1"),
                ("SH1.OUT", "SH2.IN"),
                ("SH2.OUT", "R9.1"),
                ("R9.2", "GND1.1"),
            ],
        );
        top.validate().unwrap();
        top
    }

    fn net_of(s: &Schematic, pin: &str) -> (String, usize) {
        let n = s
            .nets()
            .into_iter()
            .find(|n| n.pins.contains(&pr(pin)))
            .unwrap();
        let parts = n
            .pins
            .iter()
            .filter(|p| !s.components[&p.component].kind.is_net_symbol())
            .count();
        (n.name, parts)
    }

    #[test]
    fn blocks_take_their_pins_from_the_ports_of_their_sheet() {
        let top = two_dividers();
        assert_eq!(top.pins_of(&top.components["SH1"]), ["IN", "OUT"]);
        assert_eq!(
            top.sheet_pins(&top.components["SH1"]),
            [
                SheetPin {
                    name: "IN",
                    right: false
                },
                SheetPin {
                    name: "OUT",
                    right: true
                }
            ]
        );
        assert_eq!(top.sheet_users("div"), ["SH1", "SH2"]);
        assert!(top.unwired_sheet_pins().is_empty());
    }

    #[test]
    fn the_flat_schematic_joins_the_sheets_exactly() {
        let top = two_dividers();
        let flat = top.flat().unwrap();
        assert!(!flat.components.contains_key("SH1"));
        assert_eq!(flat.components["SH2.R1"].value.as_deref(), Some("1k"));
        // Input: the source and SH1's upper resistor.
        assert_eq!(net_of(&flat, "V1.1"), ("SH1.IN".into(), 2));
        assert_eq!(net_of(&flat, "V1.1"), net_of(&flat, "SH1.R1.1"));
        // Between the blocks: both dividers; the inner label names it.
        assert_eq!(net_of(&flat, "SH1.R1.2"), ("SH1.MID".into(), 3));
        assert_eq!(net_of(&flat, "SH2.R1.1"), net_of(&flat, "SH1.R2.1"));
        // The same label on the other place is another net.
        assert_eq!(net_of(&flat, "R9.1"), ("SH2.MID".into(), 3));
        // Ground is one net everywhere.
        assert_eq!(net_of(&flat, "SH2.R2.2"), ("0".into(), 4));
        assert_eq!(
            flat.net_aliases().get("sh2.in").map(ToString::to_string),
            Some("SH2.PORT1.1".into())
        );
        // A name on the top sheet wins over the names inside.
        let mut top = top;
        top.label_wire(&pr("SH1.OUT"), &pr("SH2.IN"), Some("half".into()))
            .unwrap();
        assert_eq!(net_of(&top.flat().unwrap(), "SH1.R1.2").0, "half");
        // Without blocks nothing is copied.
        assert!(matches!(
            Schematic::default().flat().unwrap(),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn power_ports_join_across_sheets_and_labels_do_not() {
        let mut top = two_dividers();
        let mut s = top.open_sheet("div").unwrap();
        put(&mut s, K::PowerPort, "PWR1", Some("VCC"));
        put(&mut s, K::Resistor, "R3", Some("1k"));
        wire(&mut s, &[("PWR1.1", "R3.1"), ("R3.2", "R2.1")]);
        top.close_sheet("div", s).unwrap();
        put(&mut top, K::PowerPort, "PWR1", Some("vcc"));
        put(&mut top, K::NetLabel, "LBL1", Some("MID"));
        wire(&mut top, &[("PWR1.1", "V1.1"), ("LBL1.1", "R9.1")]);
        let flat = top.flat().unwrap();
        assert_eq!(net_of(&flat, "V1.1"), ("VCC".into(), 4));
        assert_eq!(net_of(&flat, "R9.1").0, "MID");
        assert_eq!(net_of(&flat, "SH1.R1.2").0, "SH1.MID");
    }

    #[test]
    fn wires_follow_renamed_and_removed_ports() {
        let mut top = two_dividers();
        let mut s = top.open_sheet("div").unwrap();
        s.components.get_mut("PORT2").unwrap().value = Some("HALF".into());
        top.close_sheet("div", s).unwrap();
        assert_eq!(top.pins_of(&top.components["SH1"]), ["IN", "HALF"]);
        assert!(top.connections.iter().any(|k| k.a == pr("SH1.HALF")));
        top.validate().unwrap();
        // Another capitalisation is a rename too.
        let mut s = top.open_sheet("div").unwrap();
        s.components.get_mut("PORT2").unwrap().value = Some("Half".into());
        top.close_sheet("div", s).unwrap();
        top.validate().unwrap();
        let wires = top.connections.len();
        let mut s = top.open_sheet("div").unwrap();
        s.remove_component("PORT1").unwrap();
        top.close_sheet("div", s).unwrap();
        assert_eq!(top.connections.len(), wires - 2);
        top.validate().unwrap();
        // SH1's output went to SH2's input, which is gone.
        assert_eq!(top.unwired_sheet_pins(), [pr("SH1.Half")]);
    }

    #[test]
    fn sheets_nest_but_never_hold_themselves() {
        let mut top = two_dividers();
        top.add_sheet("outer", Sheet::with_ports(&["A"], &[]).unwrap())
            .unwrap();
        let mut s = top.open_sheet("outer").unwrap();
        put(&mut s, K::Sheet, "SH1", Some("div"));
        wire(&mut s, &[("PORT1.1", "SH1.IN")]);
        top.close_sheet("outer", s).unwrap();
        put(&mut top, K::Sheet, "SH3", Some("outer"));
        wire(&mut top, &[("SH3.A", "V1.1")]);
        top.validate().unwrap();
        let flat = top.flat().unwrap();
        assert_eq!(net_of(&flat, "SH3.SH1.R1.1").1, 3);
        assert_eq!(
            top.component_at("SH3.SH1.R1").unwrap().value.as_deref(),
            Some("1k")
        );
        assert!(top.component_at("SH3.R1").is_none());
        assert!(top.component_at("R9.R1").is_none());
        assert_eq!(top.sheet_instances("div", 100), ["SH1", "SH2", "SH3.SH1"]);
        assert_eq!(top.unwired_sheet_pins(), [pr("SH3.SH1.OUT")]);
        top.edit_part("SH3.SH1.R1", |s, r| {
            s.set_param(r, "tol", Some(5.0)).map(|_| ())
        })
        .unwrap();
        assert_eq!(top.sheets["div"].components["R1"].params["tol"], 5.0);
        // div may not open outer, which opens div.
        let mut s = top.open_sheet("div").unwrap();
        put(&mut s, K::Sheet, "SH1", Some("outer"));
        let e = top.clone().close_sheet("div", s).unwrap_err();
        assert!(e.to_string().contains("contain itself"), "{e}");
        assert!(top.remove_sheet("div").is_err());
        top.rename_sheet("div", "divider").unwrap();
        top.validate().unwrap();
        assert_eq!(top.sheet_users("divider"), ["SH1", "SH2", "outer/SH1"]);
        assert!(top.rename_sheet("divider", "outer").is_err());
        assert!(top.sheets.contains_key("divider"));
        top.remove_component("SH3").unwrap();
        top.remove_sheet("OUTER").unwrap();
        top.validate().unwrap();
    }

    #[test]
    fn exploding_hierarchies_are_refused_quickly() {
        // Each sheet opens the next one ten times: 10^12 places.
        let mut top = Schematic::default();
        for i in (0..12).rev() {
            let mut sheet = Sheet::default();
            for k in 0..10 {
                if i < 11 {
                    let r = format!("SH{k}");
                    let c = Component {
                        kind: K::Sheet,
                        ..port(&r, &format!("s{}", i + 1), false, (0.0, 0.0)).unwrap()
                    };
                    sheet.components.insert(r, c);
                }
            }
            top.sheets.insert(format!("s{i}"), sheet);
        }
        // Unused, the sheets do no harm; placed, they are too many.
        top.validate().unwrap();
        put(&mut top, K::Sheet, "SH1", Some("s0"));
        assert!(matches!(top.validate(), Err(DocError::Limit(_))));
        assert!(matches!(top.flat(), Err(DocError::Limit(_))));
        assert!(top.sheet_instances("s11", 50).len() <= 50);
        // A cycle from a hostile file.
        let mut top = Schematic::default();
        let mut sheet = Sheet::default();
        let c = Component {
            kind: K::Sheet,
            ..port("SH1", "a", false, (0.0, 0.0)).unwrap()
        };
        sheet.components.insert("SH1".into(), c);
        top.sheets.insert("a".into(), sheet);
        assert!(top.validate().is_err());
        put(&mut top, K::Sheet, "SH1", Some("a"));
        assert!(top.flat().is_err());
        assert_eq!(top.sheet_instances("a", usize::MAX).len(), 17);
        assert!(top.unwired_sheet_pins().is_empty());
    }

    #[test]
    fn copies_bring_their_sheets() {
        let top = two_dividers();
        let clip = top.copy(&["SH1".into(), "SH2".into()]).unwrap();
        assert_eq!(clip.sheets.len(), 1);
        let mut other = Schematic::default();
        other.paste(&clip, (0.0, 0.0)).unwrap();
        other.validate().unwrap();
        assert_eq!(other.sheet_users("div"), ["SH1", "SH2"]);
        // Again: the same sheet serves the new blocks.
        other.paste(&clip, (0.0, 20.0)).unwrap();
        assert_eq!(other.sheets.len(), 1);
        // A different sheet of that name is refused.
        let mut s = other.open_sheet("div").unwrap();
        s.remove_component("R2").unwrap();
        other.close_sheet("div", s).unwrap();
        assert!(other.paste(&clip, (0.0, 40.0)).is_err());
    }

    #[test]
    fn ports_are_checked() {
        assert!(Sheet::with_ports(&["A", "a"], &[]).is_err());
        assert!(Sheet::with_ports(&["GND"], &[]).is_err());
        assert!(Sheet::with_ports(&["a b"], &[]).is_err());
        let mut top = Schematic::default();
        for bad in ["", "a.b", "a b", &"x".repeat(65)] {
            assert!(top.add_sheet(bad, Sheet::default()).is_err(), "{bad}");
        }
        assert!(
            top.add_component(K::Sheet, None, Some("none".into()), None)
                .is_err()
        );
    }
}
