//! A hierarchical design sheet by sheet: every placed sheet with its own
//! parts and nets, and how its pins meet the sheet around it.
//!
//! [`Schematic::flat`] is what simulation and board see. A netlist that
//! keeps the hierarchy (one subcircuit per sheet) needs the same design
//! cut at the blocks' pins instead.

use super::sheets::{MAX_SHEET_DEPTH, MAX_SHEET_INSTANCES};
use super::{
    Component, ComponentKind, Connection, Net, OwnMap, PinRef, Schematic, bus_lines, is_bus_name,
    is_ground_name, own,
};
use crate::{DocError, Result};
use std::collections::{BTreeMap, BTreeSet};

/// One placed sheet, or the top sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// Path of the block that opens it (`SH1.SH2`), empty for the top sheet.
    pub path: String,
    /// The block's reference on the sheet around it, empty for the top sheet.
    pub block: String,
    /// Name of the sheet, empty for the top sheet.
    pub sheet: String,
    /// The level around it, by its place in the list.
    pub parent: Option<usize>,
    /// Its parts by reference, with the values they have in this place;
    /// its blocks are levels of their own.
    pub components: BTreeMap<String, Component>,
    /// Its nets as far as this sheet alone joins them, with the pins of
    /// `components`. Two nets that a block joins inside are still apart.
    pub nets: Vec<Net>,
    /// Every name given to a net on this sheet (lower case), by its place
    /// in `nets`.
    pub names: BTreeMap<String, usize>,
    /// The block's pins, a bus pin line by line.
    pub pins: Vec<LevelPin>,
}

/// A pin of a placed sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelPin {
    pub name: String,
    /// The net behind it, in [`Level::nets`] of its own level.
    pub inside: usize,
    /// The net it is wired to, in those of the level around it. A pin
    /// without a wire has a net of its own there, without other pins.
    pub outside: usize,
}

/// A level still to be read.
struct Todo<'a> {
    path: String,
    block: &'a str,
    sheet: &'a str,
    parent: Option<usize>,
    components: BTreeMap<String, Component>,
    connections: &'a [Connection],
    /// Its block's pins: name and net on the level around it.
    pins: Vec<(String, usize)>,
    depth: usize,
}

/// Where a net of a level can be picked up: a symbol that is not drawn.
/// References hold no `:`, so it cannot meet a part's.
fn stub(block: &str, name: &str) -> PinRef {
    PinRef {
        component: format!("{block}:{}", name.to_ascii_lowercase()),
        pin: "1".to_owned(),
    }
}

/// The lines of a net or bus name.
fn lines(name: &str) -> Vec<String> {
    if is_bus_name(name) {
        bus_lines(name)
    } else {
        vec![name.to_owned()]
    }
}

/// The same name on the sheet around `block`: `SH1.D[0..7]`.
fn outside(block: &str, name: &str) -> String {
    let items: Vec<String> = name.split(',').map(|i| format!("{block}.{i}")).collect();
    items.join(",")
}

impl Schematic {
    /// The top sheet and every placed sheet, each after the one around it.
    /// Fails if a block has more than `max_pins` pins (bus lines counted).
    pub fn levels(&self, max_pins: usize) -> Result<Vec<Level>> {
        // Blocks of a `.subckt` have the pins of their definition.
        let mut scratch = Schematic {
            subcircuits: self.subcircuits.clone(),
            ..Schematic::default()
        };
        let mut out: Vec<Level> = Vec::new();
        let mut todo = vec![Todo {
            path: String::new(),
            block: "",
            sheet: "",
            parent: None,
            components: self.components.clone(),
            connections: &self.connections,
            pins: Vec::new(),
            depth: 0,
        }];
        while let Some(t) = todo.pop() {
            if t.depth > MAX_SHEET_DEPTH || out.len() > MAX_SHEET_INSTANCES {
                return Err(DocError::Limit("the design has too many sheets".into()));
            }
            // This sheet's parts, with a symbol for each net something
            // else asks for and the pins of its blocks as ports.
            let mut drawn = BTreeMap::new();
            let mut blocks: Vec<(&str, &str, OwnMap, Vec<String>)> = Vec::new();
            let port = |at: &PinRef, kind: ComponentKind, name: String| Component {
                reference: at.component.clone(),
                kind,
                value: Some(name),
                source: None,
                position: (0.0, 0.0),
                params: BTreeMap::new(),
                rotation: 0,
                footprint: None,
                pad_map: BTreeMap::new(),
                program: None,
                path: Vec::new(),
                own: OwnMap::new(),
            };
            let mut place = |at: PinRef, kind: ComponentKind, name: String| {
                let c = port(&at, kind, name);
                drawn.entry(at.component).or_insert(c);
            };
            let mut components = BTreeMap::new();
            for (r, c) in t.components {
                if c.kind != ComponentKind::Sheet {
                    components.insert(r, c);
                    continue;
                }
                let found = c
                    .value
                    .as_deref()
                    .and_then(|v| self.sheets.get_key_value(v));
                let (Some((sheet, s)), Some((block, _))) =
                    (found, self.block_reference(t.sheet, &r))
                else {
                    return Err(DocError::NotFound(format!("the sheet of {}{r}", t.path)));
                };
                let mut names = Vec::new();
                for p in s.pins() {
                    for l in lines(p.name) {
                        if !names.iter().any(|n: &String| n.eq_ignore_ascii_case(&l)) {
                            names.push(l);
                        }
                        if names.len() > max_pins {
                            return Err(DocError::Limit(format!(
                                "sheet {sheet} has more than {max_pins} pins"
                            )));
                        }
                    }
                    if is_bus_name(p.name) {
                        place(
                            stub(block, p.name),
                            ComponentKind::SheetPort,
                            outside(block, p.name),
                        );
                    }
                }
                for n in &names {
                    place(
                        stub(block, n),
                        ComponentKind::SheetPort,
                        format!("{block}.{n}"),
                    );
                }
                blocks.push((block, sheet, c.own, names));
            }
            for (name, _) in &t.pins {
                place(stub("", name), ComponentKind::SheetPort, name.clone());
            }
            // A wired bus joins the nets called like its lines, whether or
            // not an entry shows them.
            for k in t.connections {
                for p in [&k.a, &k.b] {
                    let bus = components
                        .get(&p.component)
                        .filter(|c| c.kind == ComponentKind::Bus)
                        .and_then(|c| c.value.as_deref());
                    for l in bus.map(bus_lines).unwrap_or_default() {
                        place(stub("", &l), ComponentKind::NetLabel, l);
                    }
                }
            }
            let on_sheet: BTreeSet<&str> = blocks.iter().map(|b| b.0).collect();
            let end = |p: &PinRef| {
                if on_sheet.contains(p.component.as_str()) {
                    let at = stub(&p.component, &p.pin);
                    drawn.contains_key(&at.component).then_some(at)
                } else {
                    Some(p.clone())
                }
            };
            scratch.connections = t
                .connections
                .iter()
                .filter_map(|k| {
                    Some(Connection {
                        a: end(&k.a)?,
                        b: end(&k.b)?,
                        net: k.net.clone(),
                        corners: Vec::new(),
                    })
                })
                .collect();
            scratch.components = components;
            scratch.components.append(&mut drawn);

            let mut nets = scratch.nets();
            let at: BTreeMap<String, usize> = nets
                .iter()
                .enumerate()
                .flat_map(|(i, n)| n.pins.iter().map(move |p| (p.to_string(), i)))
                .collect();
            let net_at = |p: &PinRef| at.get(&p.to_string()).copied();
            let names = scratch
                .net_aliases()
                .into_iter()
                .filter(|(n, _)| !n.contains('.') && !is_ground_name(n))
                .filter_map(|(n, p)| Some((n, net_at(&p)?)))
                .collect();
            let missing = |n: &str| DocError::Invalid(format!("pin {}.{n} has no net", t.path));
            let pins = t
                .pins
                .into_iter()
                .map(|(name, outside)| {
                    let inside = net_at(&stub("", &name)).ok_or_else(|| missing(&name))?;
                    Ok(LevelPin {
                        name,
                        inside,
                        outside,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let here = out.len();
            // The last one pushed is read first.
            for (block, sheet, own, names) in blocks.into_iter().rev() {
                let Some(s) = self.sheets.get(sheet) else {
                    continue;
                };
                let pins = names
                    .into_iter()
                    .map(|n| {
                        let net = net_at(&stub(block, &n)).ok_or_else(|| missing(&n))?;
                        Ok((n, net))
                    })
                    .collect::<Result<Vec<_>>>()?;
                todo.push(Todo {
                    path: if t.path.is_empty() {
                        block.to_owned()
                    } else {
                        format!("{}.{block}", t.path)
                    },
                    block,
                    sheet,
                    parent: Some(here),
                    components: own::placed(s, &own).into_owned(),
                    connections: &s.connections,
                    pins,
                    depth: t.depth + 1,
                });
            }
            for n in &mut nets {
                n.pins.retain(|p| !p.component.contains(':'));
            }
            let mut components = std::mem::take(&mut scratch.components);
            components.retain(|r, _| !r.contains(':'));
            out.push(Level {
                path: t.path,
                block: t.block.to_owned(),
                sheet: t.sheet.to_owned(),
                parent: t.parent,
                components,
                nets,
                names,
                pins,
            });
        }
        Ok(out)
    }

    /// Reference `r` of sheet `sheet` as this schematic stores it.
    fn block_reference(&self, sheet: &str, r: &str) -> Option<(&str, &Component)> {
        let components = if sheet.is_empty() {
            &self.components
        } else {
            &self.sheets.get(sheet)?.components
        };
        components.get_key_value(r).map(|(k, c)| (k.as_str(), c))
    }
}
