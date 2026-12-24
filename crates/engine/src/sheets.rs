//! Moving parts of a schematic onto a sheet of their own.
//!
//! The group's parts keep their places relative to each other. Every net
//! that leaves the group gets a port on the sheet and a pin on the block
//! that takes the group's place; ground and supplies, which are the same
//! net on every sheet, get their symbol on both sides instead; a bus that
//! leaves the group is drawn on both sides and gets one port. The result
//! is checked against the netlist before the move: which part's pins are
//! connected to which stays exactly the same.

use crate::layout::{Bounds, component_bounds, pin_world};
use crate::{EngineError, Result};
use cc_doc::schematic::{bus_lines, is_ground_name, valid_net_name};
use cc_doc::{Component, ComponentKind, Connection, PinRef, Schematic, Sheet};
use std::collections::{BTreeMap, BTreeSet};

/// Where the middle of the parts lands on their new sheet (an A4 sheet's
/// middle, clear of the title block).
const SHEET_MIDDLE: (f32, f32) = (38.0, 18.0);
/// Space between the parts and the ports at the sides.
const PORT_GAP: f32 = 6.0;
/// Least distance between two ports of one side.
const PORT_STEP: f32 = 3.0;

/// Most ports named by number for buses that leave a group.
const MAX_BUS_PORTS: usize = 256;

/// What [`make_sheet`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub name: String,
    /// The block now in the place of the parts.
    pub reference: String,
    pub moved: usize,
}

/// Pins that are one net by wires and names alone, on one side of the cut.
struct Pieces {
    /// Index of the piece each pin belongs to.
    of: BTreeMap<PinRef, usize>,
    parent: Vec<usize>,
}

impl Pieces {
    fn new<'a>(
        sch: &Schematic,
        pins: impl Iterator<Item = &'a PinRef>,
        wires: &[&Connection],
    ) -> Self {
        let of: BTreeMap<PinRef, usize> = pins.enumerate().map(|(i, p)| (p.clone(), i)).collect();
        let mut s = Self {
            parent: (0..of.len()).collect(),
            of,
        };
        let mut named: BTreeMap<String, usize> = BTreeMap::new();
        let mut names: Vec<(String, usize)> = Vec::new();
        for (p, &i) in &s.of {
            if let Some(c) = sch.components.get(&p.component)
                && let Some(n) = c.value.as_deref().filter(|_| c.kind.names_net())
            {
                names.push((n.to_ascii_lowercase(), i));
            }
        }
        for k in wires {
            if let (Some(&a), Some(&b)) = (s.of.get(&k.a), s.of.get(&k.b)) {
                s.join(a, b);
                if let Some(n) = &k.net {
                    names.push((n.to_ascii_lowercase(), a));
                }
            }
        }
        for (n, i) in names {
            match named.get(&n) {
                Some(&first) => s.join(first, i),
                None => {
                    named.insert(n, i);
                }
            }
        }
        s
    }

    fn root(&self, mut i: usize) -> usize {
        while let Some(&p) = self.parent.get(i) {
            if p == i {
                break;
            }
            i = p;
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if let Some(slot) = self.parent.get_mut(a.max(b)) {
            *slot = a.min(b);
        }
    }

    /// The pins of `net` on this side, by piece.
    fn split<'a>(&self, net: &'a [PinRef]) -> Vec<Vec<&'a PinRef>> {
        let mut out: BTreeMap<usize, Vec<&PinRef>> = BTreeMap::new();
        for p in net {
            if let Some(&i) = self.of.get(p) {
                out.entry(self.root(i)).or_default().push(p);
            }
        }
        out.into_values().collect()
    }
}

fn component(
    reference: &str,
    kind: ComponentKind,
    value: Option<&str>,
    at: (f32, f32),
) -> Component {
    Component {
        reference: reference.to_owned(),
        kind,
        value: value.map(str::to_owned),
        source: None,
        position: at,
        params: BTreeMap::new(),
        rotation: 0,
        footprint: None,
        pad_map: BTreeMap::new(),
        program: None,
        path: Vec::new(),
        own: Default::default(),
    }
}

/// Adds `c` to `parts` under the next free reference of its kind.
fn insert(parts: &mut BTreeMap<String, Component>, mut c: Component) -> String {
    let prefix = c.kind.prefix();
    let mut k = 1usize;
    let reference = loop {
        let r = format!("{prefix}{k}");
        if !parts.keys().any(|q| q.eq_ignore_ascii_case(&r)) {
            break r;
        }
        k += 1;
    };
    c.reference.clone_from(&reference);
    parts.insert(reference.clone(), c);
    reference
}

fn wire(a: &PinRef, component: &str, pin: &str) -> Connection {
    Connection {
        a: PinRef {
            component: component.to_owned(),
            pin: pin.to_owned(),
        },
        b: a.clone(),
        net: None,
        corners: Vec::new(),
    }
}

/// Which pins of real parts, and which ports of this sheet, share a net, in
/// the flat schematic, with some of the parts under a new name.
fn partition(sch: &Schematic, renamed: &BTreeMap<String, String>) -> Result<BTreeSet<Vec<String>>> {
    // The lines of a port with a bus name are on no pin: a probe on each.
    let mut probed = sch.clone();
    let bus_ports = sch
        .components
        .values()
        .filter(|c| c.kind == ComponentKind::SheetPort && !lower_lines(c).is_empty());
    for port in bus_ports {
        for line in lower_lines(port) {
            let part = format!("{}/{line}", port.reference);
            let label = format!("{part}/");
            let at = PinRef {
                component: part.clone(),
                pin: "1".into(),
            };
            probed.connections.push(wire(&at, &label, "1"));
            probed.components.insert(
                label.clone(),
                component(&label, ComponentKind::NetLabel, Some(&line), (0.0, 0.0)),
            );
            probed.components.insert(
                part.clone(),
                component(&part, ComponentKind::Resistor, None, (0.0, 0.0)),
            );
        }
    }
    let flat = probed.flat()?;
    Ok(flat
        .nets()
        .into_iter()
        .map(|n| {
            let mut pins: Vec<String> = n
                .pins
                .iter()
                .filter(|p| {
                    flat.components.get(&p.component).is_some_and(|c| {
                        !c.kind.is_net_symbol()
                            || (c.kind == ComponentKind::SheetPort && !p.component.contains('.'))
                    })
                })
                .map(|p| {
                    // `R1` or, inside a block that moved, `SH1.R1`.
                    let (first, rest) = match p.component.split_once('.') {
                        Some((f, r)) => (f, format!(".{r}")),
                        None => (p.component.as_str(), String::new()),
                    };
                    let first = renamed.get(first).map_or(first, String::as_str);
                    format!("{first}{rest}.{}", p.pin)
                })
                .collect();
            pins.sort();
            // The ground net is the ground net, whatever is on it.
            if n.name == "0" {
                pins.push("0".into());
            }
            pins
        })
        .filter(|pins| !pins.is_empty())
        .collect())
}

/// A behavioural source reads nets and currents by name: refuses names
/// that would not mean the same after the move.
fn check_names(sch: &Schematic, group: &BTreeSet<String>) -> Result<()> {
    let nets = sch.nets();
    // Every name given to a net → whether it is known outside the group.
    let mut given: BTreeMap<String, bool> = BTreeMap::new();
    let mut give = |n: &str, outside: bool| {
        *given.entry(n.to_ascii_lowercase()).or_default() |= outside;
    };
    for c in sch.components.values().filter(|c| c.kind.names_net()) {
        if let Some(n) = &c.value {
            let global = c.kind == ComponentKind::PowerPort || is_ground_name(n);
            give(n, global || !group.contains(&c.reference));
        }
    }
    for k in &sch.connections {
        if let Some(n) = &k.net {
            give(
                n,
                !(group.contains(&k.a.component) && group.contains(&k.b.component)),
            );
        }
    }
    // The name of a net that leaves the group stays outside.
    for n in &nets {
        let inside = |p: &PinRef| group.contains(&p.component);
        if n.pins.iter().any(inside) && !n.pins.iter().all(inside) {
            give(&n.name, true);
        }
    }
    for c in sch.components.values().filter(|c| c.kind.has_expression()) {
        let reads = std::cell::RefCell::new((Vec::new(), Vec::new()));
        let mut scratch = cc_spice_core::Circuit::new();
        let text = c.value.as_deref().unwrap_or_default();
        // An unreadable expression is reported when it is simulated.
        let _ = cc_spice_core::netlist::behavioural_element_in(
            &mut scratch,
            false,
            text,
            &|n| {
                reads.borrow_mut().0.push(n.to_owned());
                n.to_owned()
            },
            &|e| {
                reads.borrow_mut().1.push(e.to_owned());
                e.to_owned()
            },
        );
        let (volts, currents) = reads.into_inner();
        let moves = group.contains(&c.reference);
        for n in volts.iter().filter(|n| !is_ground_name(n)) {
            let auto = nets
                .iter()
                .any(|net| net.name.eq_ignore_ascii_case(n) && !given.contains_key(n.as_str()));
            if auto {
                return Err(EngineError::InvalidParams(format!(
                    "{} reads v({n}), an automatic net name that may change: name that wire first (schematic.label_wire)",
                    c.reference
                )));
            }
            if !moves && given.get(n.as_str()) == Some(&false) {
                return Err(EngineError::InvalidParams(format!(
                    "{} reads v({n}), a net that would move onto the sheet: move {0} too",
                    c.reference
                )));
            }
        }
        for e in &currents {
            let part = e.split('.').next().unwrap_or(e);
            if !moves && group.iter().any(|g| g.eq_ignore_ascii_case(part)) {
                return Err(EngineError::InvalidParams(format!(
                    "{} reads i({e}), a part that would move onto the sheet: move {0} too",
                    c.reference
                )));
            }
        }
    }
    Ok(())
}

/// Moves the parts `refs` onto a new sheet `name` and puts a block in
/// their place. Ports among them stay (they belong to this sheet).
pub fn make_sheet(sch: &mut Schematic, refs: &[String], name: &str) -> Result<Made> {
    let name = sch.new_sheet_name(name)?;
    let mut group: BTreeSet<String> = BTreeSet::new();
    for r in refs {
        let c = sch
            .components
            .get(r)
            .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
        if c.kind != ComponentKind::SheetPort {
            group.insert(r.clone());
        }
    }
    let real = |r: &String| {
        sch.components
            .get(r)
            .is_some_and(|c| !c.kind.is_net_symbol())
    };
    if !group.iter().any(real) {
        return Err(EngineError::InvalidParams(
            "select at least one part to put on the sheet".into(),
        ));
    }
    check_names(sch, &group)?;
    let made = match build(sch, &group, &name, true) {
        // Where one port for a whole bus would join something else, each
        // of its lines gets a port.
        Err(_) if sch.buses().next().is_some() => build(sch, &group, &name, false),
        made => made,
    };
    let (outer, made) = made?;
    *sch = outer;
    Ok(made)
}

/// Lower-case names given to nets outside (`[0]`) and inside (`[1]`) of
/// `group`.
fn names_by_side(sch: &Schematic, group: &BTreeSet<String>) -> [BTreeSet<String>; 2] {
    let inside = |p: &PinRef| group.contains(&p.component);
    let (mut outs, mut ins) = (BTreeSet::new(), BTreeSet::new());
    for c in sch.components.values().filter(|c| c.kind.names_net()) {
        if let Some(n) = &c.value {
            let side = if group.contains(&c.reference) {
                &mut ins
            } else {
                &mut outs
            };
            side.insert(n.to_ascii_lowercase());
        }
    }
    for k in &sch.connections {
        if let Some(n) = &k.net {
            match (inside(&k.a), inside(&k.b)) {
                (true, true) => ins.insert(n.to_ascii_lowercase()),
                (false, false) => outs.insert(n.to_ascii_lowercase()),
                _ => false,
            };
        }
    }
    [outs, ins]
}

fn lower_lines(c: &Component) -> Vec<String> {
    bus_lines(c.value.as_deref().unwrap_or_default())
        .iter()
        .map(|l| l.to_ascii_lowercase())
        .collect()
}

/// The buses that leave `group`, to be drawn on both sides of the cut:
/// those with a wire that is cut, those wired to something with a line on
/// the other side, and those with several lines on both sides.
fn shared_buses(sch: &Schematic, group: &BTreeSet<String>) -> BTreeSet<String> {
    let inside = |p: &PinRef| group.contains(&p.component);
    let [outs, ins] = names_by_side(sch, group);
    let is_bus = |p: &PinRef| {
        sch.components
            .get(&p.component)
            .is_some_and(|c| c.kind == ComponentKind::Bus)
    };
    let port_lines: BTreeSet<String> = sch
        .components
        .values()
        .filter(|c| c.kind == ComponentKind::SheetPort)
        .flat_map(lower_lines)
        .collect();
    sch.buses()
        .filter(|b| {
            let mut wired = false;
            let mut cut = false;
            for k in &sch.connections {
                let (inner, outer) = if inside(&k.a) {
                    (&k.a, &k.b)
                } else {
                    (&k.b, &k.a)
                };
                let (at_inner, at_outer) = (
                    inner.component == b.reference,
                    outer.component == b.reference,
                );
                wired |= at_inner || at_outer;
                // Of two buses wired across the cut the outer one is enough.
                cut |= inside(&k.a) != inside(&k.b) && (at_outer || (at_inner && !is_bus(outer)));
            }
            let lines = lower_lines(b);
            wired |= lines.iter().any(|l| port_lines.contains(l));
            let (here, there) = if group.contains(&b.reference) {
                (&ins, &outs)
            } else {
                (&outs, &ins)
            };
            let away = || lines.iter().filter(|l| there.contains(*l));
            cut || (wired && away().next().is_some())
                || away().filter(|l| here.contains(*l)).count() > 1
        })
        .map(|b| b.reference.clone())
        .collect()
}

/// A port of the new sheet.
struct Port {
    name: String,
    right: bool,
    y: f32,
    inner: Vec<PinRef>,
    outer: Vec<PinRef>,
    /// The net's name, if no outer label says it.
    label: Option<String>,
}

/// Puts `ports` on `sheet`, whose parts lie within `bounds`, and wires them
/// there and to block `block` on `outer`.
fn add_ports(
    ports: &[Port],
    bounds: Bounds,
    block: &str,
    sheet: &mut Sheet,
    outer: &mut Schematic,
) {
    for p in ports {
        let x = if p.right {
            (bounds.max.0 + PORT_GAP).ceil()
        } else {
            (bounds.min.0 - PORT_GAP).floor()
        };
        let mut c = component("", ComponentKind::SheetPort, Some(&p.name), (x, p.y));
        c.rotation = if p.right { 180 } else { 0 };
        let r = insert(&mut sheet.components, c);
        sheet
            .connections
            .extend(p.inner.iter().map(|end| wire(end, &r, "1")));
        for (k, end) in p.outer.iter().enumerate() {
            let mut w = wire(end, block, &p.name);
            w.net = p.label.clone().filter(|_| k == 0);
            outer.connections.push(w);
        }
    }
}

/// Which net each pin of the design is on once `sheet` is in the place of
/// `block`, by the pins' old references.
fn joined(
    outer: &Schematic,
    sheet: &Sheet,
    (name, block): (&str, &str),
) -> Result<BTreeMap<PinRef, usize>> {
    let mut all = outer.clone();
    all.sheets.insert(name.to_owned(), sheet.clone());
    let prefix = format!("{block}.");
    let nets = all.flat()?.nets();
    Ok(nets
        .into_iter()
        .enumerate()
        .flat_map(|(i, n)| n.pins.into_iter().map(move |p| (p, i)))
        .map(|(mut p, i)| {
            if let Some(inner) = p.component.strip_prefix(&prefix) {
                p.component = inner.to_owned();
            }
            (p, i)
        })
        .collect())
}

/// [`make_sheet`] on a checked group: the schematic it leads to. With
/// `buses` a bus that leaves the group goes through one port.
fn build(
    sch: &Schematic,
    group: &BTreeSet<String>,
    name: &str,
    buses: bool,
) -> Result<(Schematic, Made)> {
    let inside = |p: &PinRef| group.contains(&p.component);
    let shared = if buses {
        shared_buses(sch, group)
    } else {
        BTreeSet::new()
    };
    // A cut wire of a shared bus stays on the side of its other end.
    let side = |k: &Connection| -> Option<bool> {
        let (a, b) = (inside(&k.a), inside(&k.b));
        if a == b {
            Some(a)
        } else if shared.contains(&k.a.component) {
            Some(b)
        } else if shared.contains(&k.b.component) {
            Some(a)
        } else {
            None
        }
    };
    let nets = sch.nets();
    let all: Vec<&PinRef> = nets.iter().flat_map(|n| &n.pins).collect();
    let wires_in: Vec<&Connection> = sch
        .connections
        .iter()
        .filter(|k| side(k) == Some(true))
        .collect();
    let wires_out: Vec<&Connection> = sch
        .connections
        .iter()
        .filter(|k| side(k) == Some(false))
        .collect();
    let pieces_in = Pieces::new(sch, all.iter().copied().filter(|p| inside(p)), &wires_in);
    let pieces_out = Pieces::new(sch, all.iter().copied().filter(|p| !inside(p)), &wires_out);
    // Ends of the wires that are cut: the pins new wires best go to.
    let cut: BTreeSet<&PinRef> = sch
        .connections
        .iter()
        .filter(|k| inside(&k.a) != inside(&k.b))
        .flat_map(|k| [&k.a, &k.b])
        .collect();
    let end_of = |piece: &[&PinRef]| -> Option<PinRef> {
        piece
            .iter()
            .find(|p| cut.contains(*p))
            .or_else(|| piece.first())
            .map(|p| (*p).clone())
    };

    let bounds = group
        .iter()
        .filter_map(|r| sch.components.get(r))
        .map(|c| component_bounds(sch, c))
        .reduce(Bounds::union)
        .unwrap_or(Bounds::centred((0.0, 0.0), (1.0, 1.0)));
    let middle = bounds.center();

    let mut sheet = Sheet {
        components: group
            .iter()
            .chain(&shared)
            .filter_map(|r| Some((r.clone(), sch.components.get(r)?.clone())))
            .collect(),
        connections: wires_in.into_iter().cloned().collect(),
    };
    let mut outer = Schematic {
        components: sch
            .components
            .iter()
            .filter(|(r, _)| !group.contains(*r) || shared.contains(*r))
            .map(|(r, c)| (r.clone(), c.clone()))
            .collect(),
        connections: wires_out.into_iter().cloned().collect(),
        subcircuits: sch.subcircuits.clone(),
        mos_models: sch.mos_models.clone(),
        sheets: sch.sheets.clone(),
    };
    let at = |p: &PinRef| pin_world(sch, p).unwrap_or(middle);
    // Is a net symbol of `kind`-like name `n` among `pins`?
    let has = |pins: &[&PinRef], test: &dyn Fn(&Component) -> bool| {
        pins.iter()
            .filter_map(|p| sch.components.get(&p.component))
            .any(test)
    };
    let is_ground = |c: &Component| {
        c.kind == ComponentKind::Ground
            || (c.kind.names_net() && c.value.as_deref().is_some_and(is_ground_name))
    };

    // Names the user gave to nets.
    let given: BTreeSet<String> = sch
        .components
        .values()
        .filter(|c| c.kind.names_net())
        .filter_map(|c| c.value.as_deref())
        .chain(sch.connections.iter().filter_map(|k| k.net.as_deref()))
        .map(str::to_ascii_lowercase)
        .collect();
    let mut used = given.clone();

    let mut ports: Vec<Port> = Vec::new();
    // One port per shared bus name, at a free end of the bus.
    let mut bus_ports: BTreeSet<String> = BTreeSet::new();
    for bus in shared.iter().filter_map(|r| sch.components.get(r)) {
        let value = bus.value.clone().unwrap_or_default();
        let end = |wires: &[Connection]| {
            let pins = ["1", "2"].map(|pin| PinRef {
                component: bus.reference.clone(),
                pin: pin.into(),
            });
            let free = |p: &&PinRef| !wires.iter().any(|k| k.a == **p || k.b == **p);
            let [first, _] = &pins;
            pins.iter().find(free).unwrap_or(first).clone()
        };
        if bus_ports.insert(value.to_ascii_lowercase()) {
            let inner = end(&sheet.connections);
            let (x, y) = at(&inner);
            ports.push(Port {
                name: value.clone(),
                right: x > middle.0,
                y: y.round(),
                inner: vec![inner],
                outer: vec![end(&outer.connections)],
                label: None,
            });
        }
    }
    // A port of this sheet with a bus name, read inside by its names alone.
    let [_, ins] = names_by_side(sch, group);
    for c in sch.components.values() {
        let value = c.value.as_deref().unwrap_or_default();
        if buses
            && c.kind == ComponentKind::SheetPort
            && lower_lines(c).iter().any(|l| ins.contains(l))
            && bus_ports.insert(value.to_ascii_lowercase())
        {
            ports.push(Port {
                name: value.to_owned(),
                right: c.position.0 > middle.0,
                y: c.position.1.round(),
                inner: Vec::new(),
                outer: vec![PinRef {
                    component: c.reference.clone(),
                    pin: "1".into(),
                }],
                label: None,
            });
        }
    }
    // Bus wires cut between two blocks, or a block and a port: the port is
    // called like the bus on the outside if that name is free.
    for k in sch.connections.iter().filter(|k| side(k).is_none()) {
        let (inner, outer_end) = if inside(&k.a) {
            (&k.a, &k.b)
        } else {
            (&k.b, &k.a)
        };
        let Some(value) = sch.bus_at(outer_end) else {
            continue;
        };
        let own = sch
            .components
            .get(&outer_end.component)
            .is_some_and(|c| c.kind == ComponentKind::SheetPort);
        let taken = |v: &str| {
            bus_ports.contains(&v.to_ascii_lowercase())
                || (!own
                    && bus_lines(v)
                        .iter()
                        .any(|l| used.contains(&l.to_ascii_lowercase())))
        };
        let last = bus_lines(value).len().saturating_sub(1);
        let port_name = std::iter::once(value.to_owned())
            .chain((1..=MAX_BUS_PORTS).map(|i| format!("P{i}_[0..{last}]")))
            .find(|v| !taken(v))
            .ok_or_else(|| EngineError::Unsupported("more buses that leave the group".into()))?;
        bus_ports.insert(port_name.to_ascii_lowercase());
        ports.push(Port {
            name: port_name,
            right: at(outer_end).0 > middle.0,
            y: at(inner).1.round(),
            inner: vec![inner.clone()],
            outer: vec![outer_end.clone()],
            label: None,
        });
    }
    let block = insert(
        &mut outer.components,
        component(
            "",
            ComponentKind::Sheet,
            Some(name),
            (middle.0.round(), middle.1.round()),
        ),
    );
    // The nets those ports already carry through whole.
    let carried = if ports.is_empty() {
        BTreeMap::new()
    } else {
        let (mut sheet, mut outer) = (sheet.clone(), outer.clone());
        add_ports(&ports, bounds, &block, &mut sheet, &mut outer);
        joined(&outer, &sheet, (name, &block))?
    };
    let by_bus = |net: &[PinRef]| {
        let mut on = net.iter().map(|p| carried.get(p));
        let first = on.next().flatten();
        first.is_some() && on.all(|n| n == first)
    };
    for net in &nets {
        let (ins, outs) = (pieces_in.split(&net.pins), pieces_out.split(&net.pins));
        if ins.is_empty() {
            continue;
        }
        let supply = net
            .pins
            .iter()
            .filter_map(|p| sch.components.get(&p.component))
            .filter(|c| c.kind == ComponentKind::PowerPort)
            .filter_map(|c| c.value.as_deref())
            .any(|v| v.eq_ignore_ascii_case(&net.name));
        if net.name == "0" || supply {
            // One symbol per piece is enough to join them all again.
            for (side, pieces) in [(true, &ins), (false, &outs)] {
                let parts = if side {
                    &mut sheet.components
                } else {
                    &mut outer.components
                };
                let mut wires = Vec::new();
                for piece in pieces {
                    let there = if supply {
                        has(piece, &|c| {
                            c.kind == ComponentKind::PowerPort
                                && c.value
                                    .as_deref()
                                    .is_some_and(|v| v.eq_ignore_ascii_case(&net.name))
                        })
                    } else {
                        has(piece, &is_ground)
                    };
                    let Some(end) = end_of(piece).filter(|_| !there) else {
                        continue;
                    };
                    let (x, y) = at(&end);
                    let symbol = if supply {
                        // Positive rails point up, negative ones down.
                        let dy = if net.name.starts_with('-') { 2.0 } else { -2.0 };
                        component("", ComponentKind::PowerPort, Some(&net.name), (x, y + dy))
                    } else {
                        component("", ComponentKind::Ground, None, (x, y + 2.0))
                    };
                    let r = insert(parts, symbol);
                    wires.push(wire(&end, &r, "1"));
                }
                if side {
                    sheet.connections.extend(wires);
                } else {
                    outer.connections.extend(wires);
                }
            }
            continue;
        }
        if outs.is_empty() || by_bus(&net.pins) {
            continue;
        }
        let known = given.contains(&net.name.to_ascii_lowercase());
        let port_name = if known && valid_net_name(&net.name) && !is_ground_name(&net.name) {
            net.name.clone()
        } else {
            let mut k = 1usize;
            loop {
                let n = format!("P{k}");
                if used.insert(n.to_ascii_lowercase()) {
                    break n;
                }
                k += 1;
            }
        };
        let mean = |pieces: &[Vec<&PinRef>]| {
            let xs: Vec<f32> = pieces.iter().flatten().map(|p| at(p).0).collect();
            xs.iter().sum::<f32>() / xs.len().max(1) as f32
        };
        let inner: Vec<PinRef> = ins.iter().filter_map(|p| end_of(p)).collect();
        let label = known.then(|| net.name.clone()).filter(|n| {
            let same = |v: Option<&str>| v.is_some_and(|v| v.eq_ignore_ascii_case(n));
            !net.pins
                .iter()
                .filter(|p| !inside(p))
                .filter_map(|p| sch.components.get(&p.component))
                .any(|c| c.kind.names_net() && same(c.value.as_deref()))
                && !outer.connections.iter().any(|k| same(k.net.as_deref()))
        });
        ports.push(Port {
            name: port_name,
            right: mean(&outs) > middle.0,
            y: inner.first().map_or(middle.1, |p| at(p).1).round(),
            inner,
            outer: outs.iter().filter_map(|p| end_of(p)).collect(),
            label,
        });
    }

    // Ports down both sides of the sheet, level with the pins they serve.
    ports.sort_by(|a, b| a.right.cmp(&b.right).then(a.y.total_cmp(&b.y)));
    let mut last: Option<(bool, f32)> = None;
    for p in &mut ports {
        if let Some((side, y)) = last
            && side == p.right
            && p.y < y + PORT_STEP
        {
            p.y = y + PORT_STEP;
        }
        last = Some((p.right, p.y));
    }
    add_ports(&ports, bounds, &block, &mut sheet, &mut outer);

    // To the middle of the new sheet, on the grid.
    let shift = (
        (SHEET_MIDDLE.0 - middle.0).round(),
        (SHEET_MIDDLE.1 - middle.1).round(),
    );
    let moved = |(x, y): (f32, f32)| (x + shift.0, y + shift.1);
    for c in sheet.components.values_mut() {
        c.position = moved(c.position);
    }
    for k in &mut sheet.connections {
        for p in &mut k.corners {
            *p = moved(*p);
        }
    }

    let count = group.len();
    outer.sheets.insert(name.to_owned(), sheet);
    outer.validate()?;
    let renamed: BTreeMap<String, String> = group
        .iter()
        .map(|r| (r.clone(), format!("{block}.{r}")))
        .collect();
    // The nets as they were, the moved parts called by their new path.
    if partition(&outer, &BTreeMap::new())? != partition(sch, &renamed)? {
        return Err(EngineError::Unsupported(
            "putting this group on a sheet (its connections would change)".into(),
        ));
    }
    let made = Made {
        name: name.to_owned(),
        reference: block,
        moved: count,
    };
    Ok((outer, made))
}
