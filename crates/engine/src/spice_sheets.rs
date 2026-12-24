//! SPICE decks that keep the sheets: every sheet becomes a `.subckt`, every
//! block an `X` card.
//!
//! The deck has to be the circuit that is simulated, so nothing is drawn
//! anew here. Each placed sheet is converted like the whole design is, only
//! with its own nets ([`cc_doc::Level`]), and what crosses its edge becomes
//! a port:
//!
//! * the pins of its block, a bus pin line by line;
//! * power ports (`VCC`), which are one net on every sheet;
//! * nets an expression reads across sheets, `v(SH1.MID)` or `v(VREF)`. A
//!   subcircuit cannot be asked for a current or for a node inside one of
//!   its parts, so a source beside them turns those into a voltage first.
//!
//! Nets that a sheet joins inside (a pin wired to another one or to ground)
//! are joined in the sheet around it.
//!
//! Places of a sheet whose cards agree in all but the values of resistors,
//! capacitors, inductors, DC sources and blocks share one definition; the
//! values that differ are its parameters. What else a block may have of its
//! own (a waveform, a model) gives it a definition of its own.

use crate::Result;
use crate::convert::{
    Block, FlatWiring, Models, Wiring, element_in_block, free_name, in_block, instance_names,
    parts_circuit,
};
use cc_doc::schematic::is_ground_name;
use cc_doc::{Component, ComponentKind, DocError, Document, Level};
use cc_spice_core::netlist::{self, CardWriter};
use cc_spice_core::{Circuit, ElementKind, NodeId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Most parameters of one definition; places that differ in more values get
/// definitions of their own.
const MAX_PARAMETERS: usize = 100;
/// Most places of a sheet named in the comment above its definition.
const LISTED_PLACES: usize = 6;
/// Longest line of an `X` or `.subckt` card before it is continued.
const LINE: usize = 100;

/// What became of a design with sheets.
pub(crate) enum Outcome {
    Deck(String),
    /// Why its sheets cannot be subcircuits.
    NotPossible(String),
}

/// A net of one placed sheet.
struct Net {
    /// Its name in the deck, inside the sheet's subcircuit.
    name: String,
    /// What the flat schematic calls it.
    flat: Option<String>,
}

/// A port of a placed sheet's subcircuit.
struct Port {
    name: String,
    /// The net inside, in [`Place::nets`].
    inside: usize,
    /// The net in the place around it.
    outside: usize,
}

/// Something inside a part that a voltage has to stand for.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Inner {
    /// The current of this element.
    Current(String),
    /// The voltage of this node.
    Node(String),
    /// The current of this element inside a subcircuit block of the place.
    /// SPICE has a name for that on the top level only (`v.xsh1.x1.v2`).
    Within(usize, String),
}

/// One placed sheet (the first is the top sheet).
struct Place {
    /// `SH1.` before the references of its parts in the flat schematic.
    prefix: String,
    block: String,
    sheet: String,
    parent: Option<usize>,
    children: Vec<usize>,
    /// Names of its blocks' `X` cards ([`instance_names`]).
    cards: BTreeMap<String, String>,
    components: BTreeMap<String, Component>,
    nets: Vec<Net>,
    /// Net names in use.
    taken: BTreeSet<String>,
    /// Pin (`R1.1`) → net.
    pins: BTreeMap<String, usize>,
    /// Names given on the sheet (lower case) → net.
    names: BTreeMap<String, usize>,
    /// Power port names (lower case), its blocks' ones included → net.
    supplies: BTreeMap<String, usize>,
    ports: Vec<Port>,
    /// How many of `ports` are the block's pins.
    drawn_ports: usize,
    senses: Vec<(Inner, usize)>,
    /// What the expressions on the sheet read: name → name in the deck.
    read_nets: BTreeMap<String, String>,
    /// Elements on other sheets → the net that carries their current.
    carried: BTreeMap<String, String>,
}

/// The `0` net of every place.
const GROUND: usize = 0;

/// Groups of nets that turn out to be one.
struct Joined(Vec<usize>);

impl Joined {
    fn root(&self, mut i: usize) -> usize {
        while let Some(&p) = self.0.get(i) {
            if p == i {
                break;
            }
            i = p;
        }
        i
    }

    /// Joins two nets under the lower number, so that ground stays 0.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if let Some(slot) = self.0.get_mut(a.max(b)) {
            *slot = a.min(b);
        }
    }

    fn add(&mut self) -> usize {
        self.0.push(self.0.len());
        self.0.len() - 1
    }
}

/// A net name as a deck may use it anywhere: a dot would look like the
/// inside of a subcircuit.
fn plain(name: &str) -> String {
    name.to_ascii_lowercase().replace('.', "_")
}

struct Design {
    places: Vec<Place>,
    /// Flat net name → every place that has the net.
    holders: BTreeMap<String, Vec<(usize, usize)>>,
}

impl Design {
    fn new(levels: Vec<Level>, flat: &FlatWiring) -> Self {
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); levels.len()];
        for (i, l) in levels.iter().enumerate() {
            if let Some(c) = l.parent.and_then(|p| children.get_mut(p)) {
                c.push(i);
            }
        }
        let mut done: BTreeMap<usize, Place> = BTreeMap::new();
        // A level comes after the one around it, so from the last to the
        // first every sheet's blocks are done before the sheet.
        for (i, level) in levels.into_iter().enumerate().rev() {
            let inner = children.get_mut(i).map(std::mem::take).unwrap_or_default();
            let mut blocks: Vec<(usize, Place)> = inner
                .iter()
                .filter_map(|c| Some((*c, done.remove(c)?)))
                .collect();
            let place = Self::place(level, inner, &mut blocks, flat);
            done.extend(blocks);
            done.insert(i, place);
        }
        let places: Vec<Place> = done.into_values().collect();
        let mut holders: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (i, p) in places.iter().enumerate() {
            for (k, n) in p.nets.iter().enumerate() {
                if let Some(f) = &n.flat {
                    holders.entry(f.clone()).or_default().push((i, k));
                }
            }
        }
        Self { places, holders }
    }

    /// The place of `level`, whose blocks are `blocks`; their ports learn
    /// which nets they are wired to.
    fn place(
        level: Level,
        children: Vec<usize>,
        blocks: &mut [(usize, Place)],
        flat: &FlatWiring,
    ) -> Place {
        let top = level.parent.is_none();
        // The level's net k is k + 1 here, after ground.
        let mut joined = Joined((0..=level.nets.len()).collect());
        for (k, n) in level.nets.iter().enumerate() {
            if n.name == "0" {
                joined.join(GROUND, k + 1);
            }
        }
        let names: BTreeMap<String, usize> =
            level.names.into_iter().map(|(n, k)| (n, k + 1)).collect();
        // Every name on the top sheet is the design's.
        let mut supplies: BTreeMap<String, usize> = level
            .components
            .values()
            .filter(|c| c.kind == ComponentKind::PowerPort)
            .filter_map(|c| c.value.as_deref())
            .map(str::to_ascii_lowercase)
            .filter_map(|v| names.get(&v).map(|k| (v, *k)))
            .collect();
        for (_, b) in blocks.iter_mut() {
            // The net here of each net inside that comes out.
            let mut out: BTreeMap<usize, usize> = BTreeMap::from([(GROUND, GROUND)]);
            for p in b.ports.iter_mut().take(b.drawn_ports) {
                p.outside += 1;
                match out.get(&p.inside) {
                    Some(&o) => joined.join(o, p.outside),
                    None => {
                        out.insert(p.inside, p.outside);
                    }
                }
            }
            for (name, inside) in &b.supplies {
                let here = supplies
                    .get(name)
                    .copied()
                    .or_else(|| names.get(name).copied().filter(|_| top));
                let here = here.unwrap_or_else(|| joined.add());
                supplies.insert(name.clone(), here);
                match out.get(inside) {
                    Some(&o) => joined.join(o, here),
                    None => {
                        out.insert(*inside, here);
                    }
                }
            }
            for p in b.ports.iter_mut().skip(b.drawn_ports) {
                p.outside = out.get(&p.inside).copied().unwrap_or(GROUND);
            }
        }

        // The nets that are left, ground first.
        let total = joined.0.len();
        let mut number = BTreeMap::new();
        for k in 0..total {
            if joined.root(k) == k {
                number.insert(k, number.len());
            }
        }
        let net = |k: usize| number.get(&joined.root(k)).copied().unwrap_or(GROUND);
        for (_, b) in blocks.iter_mut() {
            for p in &mut b.ports {
                p.outside = net(p.outside);
            }
        }
        let supplies: BTreeMap<String, usize> =
            supplies.into_iter().map(|(n, k)| (n, net(k))).collect();
        let prefix = if top {
            String::new()
        } else {
            format!("{}.", level.path)
        };

        // What the flat schematic calls them.
        let mut flat_names: Vec<Option<String>> = vec![None; number.len()];
        let mut pins = BTreeMap::new();
        for (k, n) in level.nets.iter().enumerate() {
            let k = net(k + 1);
            for p in &n.pins {
                if let Some(slot @ None) = flat_names.get_mut(k) {
                    *slot = flat.pin_net.get(&format!("{prefix}{p}")).cloned();
                }
                pins.insert(p.to_string(), k);
            }
        }
        for (_, b) in blocks.iter() {
            for p in &b.ports {
                if let (Some(slot @ None), Some(n)) =
                    (flat_names.get_mut(p.outside), b.nets.get(p.inside))
                {
                    slot.clone_from(&n.flat);
                }
            }
        }

        // Names: a port's first, then those given on the sheet.
        let mut taken = BTreeSet::from(["0".to_owned(), "gnd".to_owned()]);
        let mut named: BTreeMap<usize, String> = BTreeMap::from([(GROUND, "0".to_owned())]);
        let mut ports = Vec::new();
        for p in level.pins {
            let name = free_name(&plain(&p.name), &taken);
            let inside = net(p.inside + 1);
            taken.insert(name.clone());
            named.entry(inside).or_insert_with(|| name.clone());
            ports.push(Port {
                name,
                inside,
                outside: p.outside,
            });
        }
        let drawn_ports = ports.len();
        if !top {
            for (name, inside) in &supplies {
                if !named.contains_key(inside) {
                    let name = free_name(&plain(name), &taken);
                    taken.insert(name.clone());
                    named.insert(*inside, name.clone());
                    ports.push(Port {
                        name,
                        inside: *inside,
                        outside: GROUND,
                    });
                }
            }
        }
        // The best name of each net: one given here, one of a block's pin
        // (`SH1.OUT`), an automatic one. On the top sheet the name the
        // program shows.
        let mut best: BTreeMap<usize, (u8, String)> = BTreeMap::new();
        let mut offer = |k: usize, rank: u8, name: &str| {
            if best.get(&k).is_none_or(|(r, _)| rank < *r) {
                best.insert(k, (rank, plain(name)));
            }
        };
        for (k, n) in level.nets.iter().enumerate() {
            let rank = if names.contains_key(&n.name.to_ascii_lowercase()) {
                1
            } else if n.name.contains('.') {
                2
            } else {
                3
            };
            offer(net(k + 1), rank, &n.name);
        }
        for (name, k) in &supplies {
            offer(*k, 1, name);
        }
        if top {
            for (k, f) in flat_names.iter().enumerate() {
                if let Some(f) = f {
                    offer(k, 0, f);
                }
            }
        }
        let nets = flat_names
            .into_iter()
            .enumerate()
            .map(|(k, flat)| {
                let name = named.get(&k).cloned().unwrap_or_else(|| {
                    let wanted = best.get(&k).map_or("n", |(_, n)| n.as_str());
                    let name = free_name(wanted, &taken);
                    taken.insert(name.clone());
                    name
                });
                Net { name, flat }
            })
            .collect();
        let names = names.into_iter().map(|(n, k)| (n, net(k))).collect();
        let cards = instance_names(
            level
                .components
                .values()
                .filter(|c| c.kind == ComponentKind::Subcircuit)
                .map(|c| c.reference.as_str())
                .chain(blocks.iter().map(|(_, b)| b.block.as_str())),
        );
        Place {
            cards,
            prefix,
            block: level.block,
            sheet: level.sheet,
            parent: level.parent,
            children,
            components: level.components,
            nets,
            taken,
            pins,
            names,
            supplies,
            ports,
            drawn_ports,
            senses: Vec::new(),
            read_nets: BTreeMap::new(),
            carried: BTreeMap::new(),
        }
    }

    /// The places from `i` out to the top sheet.
    fn around(&self, i: usize) -> Vec<usize> {
        std::iter::successors(Some(i), |&k| self.places.get(k)?.parent).collect()
    }

    fn net_name(&self, place: usize, net: usize) -> String {
        self.places
            .get(place)
            .and_then(|p| p.nets.get(net))
            .map_or_else(|| "0".to_owned(), |n| n.name.clone())
    }

    /// Adds a net to a place, called `wanted` or like it.
    fn add_net(&mut self, place: usize, wanted: &str, flat: Option<String>) -> usize {
        let Some(p) = self.places.get_mut(place) else {
            return GROUND;
        };
        let name = free_name(&plain(wanted), &p.taken);
        p.taken.insert(name.clone());
        let k = p.nets.len();
        if let Some(f) = &flat {
            self.holders.entry(f.clone()).or_default().push((place, k));
        }
        p.nets.push(Net { name, flat });
        k
    }

    /// The places that open the same sheet as `place`.
    fn alike(&self, place: usize) -> Vec<usize> {
        let Some(p) = self.places.get(place).filter(|p| p.parent.is_some()) else {
            return vec![place];
        };
        let same = |o: &Place| o.parent.is_some() && o.sheet == p.sheet;
        (0..self.places.len())
            .filter(|&i| self.places.get(i).is_some_and(same))
            .collect()
    }

    /// Brings net `net` of `place` out to the sheet around it, in every
    /// place of the sheet so that they still share a definition. Returns
    /// the net there.
    fn bring_out(&mut self, place: usize, net: usize) -> usize {
        let name = self.net_name(place, net);
        let mut out = GROUND;
        for i in self.alike(place) {
            let Some(p) = self.places.get(i) else {
                continue;
            };
            let (Some(parent), Some(inside)) =
                (p.parent, p.nets.iter().position(|n| n.name == name))
            else {
                continue;
            };
            let outside = if let Some(port) = p.ports.iter().find(|q| q.inside == inside) {
                port.outside
            } else {
                let flat = p.nets.get(inside).and_then(|n| n.flat.clone());
                let wanted = format!("{}_{name}", p.block);
                let outside = self.add_net(parent, &wanted, flat);
                if let Some(p) = self.places.get_mut(i) {
                    p.ports.push(Port {
                        name: name.clone(),
                        inside,
                        outside,
                    });
                }
                outside
            };
            if i == place {
                out = outside;
            }
        }
        out
    }

    /// The net of `place` that is `flat` in the flat schematic, brought
    /// there from wherever it is.
    fn reach(&mut self, place: usize, flat: &str, name: &str) -> Option<usize> {
        let around = self.around(place);
        let holders = self.holders.get(flat)?;
        let here = self.places.get(place)?;
        // By its name here; else from the nearest sheet around that has it,
        // the same way in every place of this sheet, even where one of its
        // pins happens to be wired to that net.
        if let Some(&k) = here.names.get(name)
            && holders.contains(&(place, k))
        {
            return Some(k);
        }
        let own = holders.iter().find(|h| h.0 == place).map(|h| h.1);
        if own.is_some() && (name.contains('.') || here.parent.is_none()) {
            return own;
        }
        let outer = around.iter().skip(1).find_map(|a| {
            let h = holders.iter().find(|h| h.0 == *a)?;
            Some(*h)
        });
        let (mut at, mut net) = match (outer, own) {
            (Some(h), _) => h,
            (None, Some(k)) => return Some(k),
            // The outermost place that has it, brought out until it meets
            // a sheet around this one.
            (None, None) => *holders
                .iter()
                .min_by_key(|h| (self.around(h.0).len(), h.0))?,
        };
        while !around.contains(&at) {
            net = self.bring_out(at, net);
            at = self.places.get(at)?.parent?;
        }
        let name = self.net_name(at, net);
        for &i in around.iter().rev().skip_while(|&&a| a != at).skip(1) {
            let inside = self.add_net(i, &name, Some(flat.to_owned()));
            let port = Port {
                name: self.net_name(i, inside),
                inside,
                outside: net,
            };
            self.places.get_mut(i)?.ports.push(port);
            net = inside;
        }
        Some(net)
    }

    /// The place a flat name such as `sh1.k1.coil` leads to, and the rest
    /// of it, if that starts with a part there.
    fn locate(&self, name: &str) -> Option<(usize, String)> {
        let mut at = 0;
        let mut rest = name;
        loop {
            let place = self.places.get(at)?;
            let first = rest.split('.').next()?;
            let inner = place.children.iter().copied().find(|c| {
                self.places
                    .get(*c)
                    .is_some_and(|p| p.block.eq_ignore_ascii_case(first))
            });
            match (inner, rest.split_once('.')) {
                (Some(c), Some((_, r))) => {
                    at = c;
                    rest = r;
                }
                _ => {
                    let part = place
                        .components
                        .keys()
                        .any(|r| r.eq_ignore_ascii_case(first));
                    return part.then(|| (at, rest.to_owned()));
                }
            }
        }
    }

    /// Whether element `name` is inside a subcircuit block of `place`.
    fn in_subcircuit(&self, place: usize, name: &str) -> bool {
        let p = self.places.get(place);
        p.is_some_and(|p| in_block(&p.cards, name.to_owned()).1)
    }

    /// The net of `place` whose voltage is `inner` of place `at`.
    fn sense(&mut self, place: usize, at: usize, inner: &Inner) -> Option<usize> {
        let (mark, wanted) = match inner {
            Inner::Current(e) => ("i", format!("i_{e}")),
            Inner::Node(n) => ("v", n.clone()),
            Inner::Within(k, e) => {
                let prefix = &self.places.get(*k)?.prefix;
                ("i", format!("i_{}{e}", prefix.to_ascii_lowercase()))
            }
        };
        // No net is called like this in the flat schematic.
        let key = |p: &Place| format!("{mark}({}{wanted})", p.prefix.to_ascii_lowercase());
        let flat = key(self.places.get(at)?);
        if !self.holders.contains_key(&flat) {
            for i in self.alike(at) {
                let flat = key(self.places.get(i)?);
                let net = self.add_net(i, &wanted, Some(flat));
                self.places.get_mut(i)?.senses.push((inner.clone(), net));
            }
        }
        self.reach(place, &flat, &flat)
    }

    /// Finds out what the expressions of every sheet read, and brings it
    /// there.
    fn connect_expressions(&mut self, flat: &FlatWiring) {
        for i in 0..self.places.len() {
            let Some(p) = self.places.get(i) else {
                continue;
            };
            let mut nets: Vec<(String, String)> = Vec::new();
            let mut currents: BTreeSet<String> = BTreeSet::new();
            for c in p.components.values().filter(|c| c.kind.has_expression()) {
                let at = format!("{}{}", p.prefix, c.reference);
                let read = RefCell::new((Vec::new(), Vec::new()));
                // One that cannot be read has failed as part of the whole
                // design before.
                let _ = netlist::behavioural_element_in(
                    &mut Circuit::new(),
                    false,
                    c.value.as_deref().unwrap_or_default(),
                    &|n| {
                        read.borrow_mut().0.push(n.to_owned());
                        n.to_owned()
                    },
                    &|e| {
                        read.borrow_mut().1.push(e.to_owned());
                        e.to_owned()
                    },
                );
                let (n, e) = read.into_inner();
                nets.extend(n.into_iter().map(|n| (flat.net_read_at(&at, &n), n)));
                currents.extend(e.into_iter().map(|e| flat.element_read_at(&at, &e)));
            }
            for (full, name) in nets {
                if self
                    .places
                    .get(i)
                    .is_some_and(|p| p.read_nets.contains_key(&name))
                {
                    continue;
                }
                let net = if is_ground_name(&full) {
                    "0".to_owned()
                } else if let Some(k) = self.reach(i, &full, &name) {
                    self.net_name(i, k)
                } else {
                    match self.locate(&full) {
                        // Inside a part on this sheet: `k1.coil`.
                        Some((at, rest)) if at == i => rest,
                        Some((at, rest)) if rest.contains('.') => self
                            .sense(i, at, &Inner::Node(rest))
                            .map_or(full, |k| self.net_name(i, k)),
                        // Nothing there: a node nothing else is on, as in
                        // the flat circuit.
                        _ => {
                            let k = self.add_net(i, &full, None);
                            self.net_name(i, k)
                        }
                    }
                };
                if let Some(p) = self.places.get_mut(i) {
                    p.read_nets.insert(name, net);
                }
            }
            for element in currents {
                let Some((at, rest)) = self.locate(&element) else {
                    continue;
                };
                let (at, inner) = if at > 0 && self.in_subcircuit(at, &rest) {
                    (0, Inner::Within(at, rest))
                } else if at != i {
                    (at, Inner::Current(rest))
                } else {
                    continue;
                };
                if let Some(k) = self.sense(i, at, &inner) {
                    let net = self.net_name(i, k);
                    if let Some(p) = self.places.get_mut(i) {
                        p.carried.insert(element, net);
                    }
                }
            }
        }
        // The same order of ports whichever expression came first.
        for p in &mut self.places {
            if let Some(added) = p.ports.get_mut(p.drawn_ports..) {
                added.sort_by(|a, b| a.name.cmp(&b.name));
            }
        }
    }
}

/// The nets of one place, for the conversion of its parts.
struct PlaceWiring<'a> {
    place: &'a Place,
    flat: &'a FlatWiring,
}

impl Wiring for PlaceWiring<'_> {
    fn net(&self, part: &Component, pin: &str) -> Result<String> {
        let p = format!("{}.{pin}", part.reference);
        let net = self
            .place
            .pins
            .get(&p)
            .and_then(|k| self.place.nets.get(*k));
        net.map(|n| n.name.clone()).ok_or_else(|| {
            DocError::NotFound(format!("the net of {}{p}", self.place.prefix)).into()
        })
    }

    fn contact(&self, part: &Component, pin: &str) -> Option<String> {
        // What the contact reaches is a matter of the whole design.
        let p = format!("{}{}.{pin}", self.place.prefix, part.reference);
        if self.flat.lonely.contains_key(&p) {
            return None;
        }
        self.net(part, pin).ok()
    }

    fn read_net(&self, _part: &Component, name: &str) -> String {
        let net = self.place.read_nets.get(name).cloned();
        net.unwrap_or_else(|| name.to_owned())
    }

    fn read_element(&self, part: &Component, name: &str) -> String {
        let at = format!("{}{}", self.place.prefix, part.reference);
        let full = self.flat.element_read_at(&at, name);
        if self.place.carried.contains_key(&full) {
            return full;
        }
        // On this sheet: without its path.
        let prefix = self.place.prefix.to_ascii_lowercase();
        full.strip_prefix(&prefix)
            .map_or(full.clone(), str::to_owned)
    }

    fn carried(&self, element: &str) -> Option<String> {
        self.place.carried.get(element).cloned()
    }
}

/// A block on a sheet: an `X` card of the definition of its sheet.
struct Call {
    name: String,
    nodes: Vec<String>,
    definition: usize,
    /// Values of the definition's parameters.
    values: Vec<f64>,
}

/// What a place's cards are written from.
struct Body {
    circuit: Circuit,
    blocks: Vec<Block>,
    calls: Vec<Call>,
}

/// A value a card gives, which may become a parameter.
struct Slot {
    /// Name it would have as a parameter.
    name: String,
    value: f64,
    /// What the sheet itself says, unless that is no plain value.
    drawn: Option<f64>,
}

/// A `.subckt` of the deck.
struct Definition {
    name: String,
    /// Parameters with their defaults.
    params: Vec<(String, f64)>,
    text: String,
}

fn number(v: f64) -> String {
    format!("{v:e}")
}

/// `card` in lines of about [`LINE`] characters.
fn wrap(card: &str) -> String {
    let mut out = String::with_capacity(card.len() + 8);
    let mut width = 0;
    for word in card.split(' ').filter(|w| !w.is_empty()) {
        if width > 0 && width + word.len() > LINE {
            out.push_str("\n+ ");
            width = 2;
        } else if width > 0 {
            out.push(' ');
            width += 1;
        }
        out.push_str(word);
        width += word.len();
    }
    out.push('\n');
    out
}

/// A parameter name made of `text`, unlike those in `taken`.
fn parameter_name(text: &str, taken: &mut BTreeSet<String>) -> String {
    let name: String = text
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    // Names of functions and constants in SPICE expressions, as far as
    // they start like an element.
    let known = [
        "c", "ceil", "cos", "cosh", "i", "if", "ibv", "idt", "int", "inoise", "limit", "ln", "log",
        "log10", "r", "v", "value", "vt",
    ];
    let name = if known.contains(&name.as_str()) || name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("p_{name}")
    } else {
        name
    };
    let name = free_name(&name, taken);
    taken.insert(name.clone());
    name
}

impl Body {
    /// The cards; `value` writes each value that may be a parameter, given
    /// its name, itself and, for one a sheet around it passes on, the
    /// default.
    fn cards(
        &self,
        writer: &mut CardWriter,
        definitions: &[Definition],
        value: &mut dyn FnMut(&str, f64, Option<f64>) -> String,
    ) -> String {
        let cards = writer.write(&self.circuit, &mut |name, v| Some(value(name, v, None)));
        let mut out = cards.elements;
        for b in &self.blocks {
            let mut card = format!("{} {} {}", b.name, b.nodes.join(" "), b.subcircuit);
            for (k, v) in &b.params {
                let _ = write!(card, " {k}={}", value(&format!("{}_{k}", b.name), *v, None));
            }
            out.push_str(&wrap(&card));
        }
        for c in &self.calls {
            let Some(d) = definitions.get(c.definition) else {
                continue;
            };
            let mut card = format!("{} {} {}", c.name, c.nodes.join(" "), d.name);
            for ((k, default), v) in d.params.iter().zip(&c.values) {
                let own = c.name.strip_prefix('x').unwrap_or(&c.name);
                let text = value(&format!("{own}_{k}"), *v, Some(*default));
                if text != number(*default) {
                    let _ = write!(card, " {k}={text}");
                }
            }
            out.push_str(&wrap(&card));
        }
        out.push_str(&cards.models);
        out
    }

    /// The cards with every value a parameter, and the values.
    fn with_slots(
        &self,
        writer: &mut CardWriter,
        definitions: &[Definition],
        changed: &BTreeMap<String, SheetValues>,
    ) -> (String, Vec<Slot>) {
        let mut slots = Vec::new();
        let mut taken = BTreeSet::new();
        // Values are written element by element, then block by block.
        let mut parts = self
            .circuit
            .elements()
            .iter()
            .filter(|e| plain_value(&e.kind).is_some())
            .map(|e| (e.name.as_str(), ""))
            .chain(
                self.blocks
                    .iter()
                    .flat_map(|b| b.params.iter().map(|(k, _)| (b.part.as_str(), k.as_str()))),
            );
        let text = self.cards(writer, definitions, &mut |name, value, default| {
            let name = parameter_name(name, &mut taken);
            let drawn = default.or_else(|| {
                let (name, param) = parts.next().unwrap_or_default();
                match changed.get(name.split('.').next().unwrap_or(name)) {
                    Some(sheet) => sheet
                        .iter()
                        .find(|(n, k, _)| n == name && k == param)
                        .map(|(_, _, v)| *v),
                    None => Some(value),
                }
            });
            let text = format!("{{{name}}}");
            slots.push(Slot { name, value, drawn });
            text
        });
        (text, slots)
    }
}

/// The value [`CardWriter::write`] asks for, if the element has one.
fn plain_value(kind: &ElementKind) -> Option<f64> {
    use cc_spice_core::Waveform::Dc;
    match kind {
        ElementKind::Resistor { ohms: v }
        | ElementKind::Capacitor { farads: v }
        | ElementKind::Inductor { henries: v }
        | ElementKind::VoltageSource {
            wave: Dc { value: v },
        }
        | ElementKind::CurrentSource {
            wave: Dc { value: v },
        } => Some(*v),
        _ => None,
    }
}

/// Places of a sheet with the same cards but for their values.
struct Group {
    places: Vec<usize>,
    /// The values of each place.
    slots: Vec<Vec<Slot>>,
}

impl Group {
    /// The places apart by their values.
    fn split(self) -> Vec<Group> {
        let mut out: BTreeMap<Vec<u64>, Group> = BTreeMap::new();
        for (place, slots) in self.places.into_iter().zip(self.slots) {
            let g = out
                .entry(slots.iter().map(|s| s.value.to_bits()).collect())
                .or_insert_with(|| Group {
                    places: Vec::new(),
                    slots: Vec::new(),
                });
            g.places.push(place);
            g.slots.push(slots);
        }
        let mut out: Vec<Group> = out.into_values().collect();
        out.sort_by_key(|g| g.places.first().copied());
        out
    }

    /// The slots whose values differ (by number), with their defaults: what
    /// the sheet says, or where that is no plain value, what most places
    /// have.
    fn parameters(&self) -> BTreeMap<usize, (String, f64)> {
        let Some((first, others)) = self.slots.split_first() else {
            return BTreeMap::new();
        };
        let mut out = BTreeMap::new();
        for (k, slot) in first.iter().enumerate() {
            let same = |s: &Vec<Slot>| {
                s.get(k)
                    .is_some_and(|s| s.value.to_bits() == slot.value.to_bits())
            };
            if others.iter().all(same) {
                continue;
            }
            let all = || self.slots.iter().filter_map(|s| s.get(k));
            let default = slot.drawn.or_else(|| {
                let mut count: BTreeMap<u64, usize> = BTreeMap::new();
                for s in all() {
                    *count.entry(s.value.to_bits()).or_default() += 1;
                }
                let most = count.values().copied().max();
                all()
                    .find(|s| count.get(&s.value.to_bits()).copied() == most)
                    .map(|s| s.value)
            });
            out.insert(k, (slot.name.clone(), default.unwrap_or(slot.value)));
        }
        out
    }
}

/// The plain values of a part as its sheet has it: name of the element or
/// block, parameter of a block, value.
type SheetValues = Vec<(String, String, f64)>;

/// The parts of a place (lower case) that are not as its sheet has them,
/// and what the sheet says.
fn changed_parts(
    doc: &Document,
    place: &Place,
    flat: &FlatWiring,
) -> BTreeMap<String, SheetValues> {
    let sheet = doc.schematic.sheets.get(&place.sheet);
    let wiring = PlaceWiring { place, flat };
    let mut out = BTreeMap::new();
    for (r, c) in &place.components {
        let drawn = sheet.and_then(|s| s.components.get(r));
        if drawn == Some(c) {
            continue;
        }
        // Transistors have models and sizes, no plain value.
        let one: BTreeMap<String, Component> = drawn
            .filter(|c| !c.kind.is_mosfet())
            .map(|c| (r.clone(), c.clone()))
            .into_iter()
            .collect();
        let mut models = Models::default();
        // The sheet's own part need not be complete, only the placed one.
        let values = parts_circuit(
            &one,
            &doc.schematic,
            &wiring,
            &mut models,
            Some(&place.cards),
        )
        .map(|(circuit, blocks)| {
            let of_blocks = blocks.into_iter().flat_map(|b| {
                let part = b.part;
                b.params.into_iter().map(move |(k, v)| (part.clone(), k, v))
            });
            circuit
                .elements()
                .iter()
                .filter_map(|e| Some((e.name.clone(), String::new(), plain_value(&e.kind)?)))
                .chain(of_blocks)
                .collect()
        });
        out.insert(r.to_ascii_lowercase(), values.unwrap_or_default());
    }
    out
}

/// Model texts for a deck and every subcircuit name they define.
pub(crate) type ModelTexts = (String, BTreeSet<String>);

/// The deck of `doc`, whose flat circuit is known to convert, with a
/// `.subckt` for every sheet. `texts` gives the model texts that define the
/// subcircuits with these names, and every name they define.
pub(crate) fn deck(
    doc: &Document,
    flat: &FlatWiring,
    texts: &dyn Fn(&BTreeSet<&str>) -> Result<ModelTexts>,
) -> Result<Outcome> {
    let levels = match doc.schematic.levels(netlist::MAX_SUBCKT_PORTS) {
        Ok(l) => l,
        Err(DocError::Limit(m)) => return Ok(Outcome::NotPossible(m)),
        Err(e) => return Err(e.into()),
    };
    let mut design = Design::new(levels, flat);
    design.connect_expressions(flat);
    let places = &design.places;
    if let Some(p) = places
        .iter()
        .find(|p| p.ports.len() > netlist::MAX_SUBCKT_PORTS)
    {
        return Ok(Outcome::NotPossible(format!(
            "sheet {} would need more than {} pins",
            p.sheet,
            netlist::MAX_SUBCKT_PORTS
        )));
    }

    // Model texts first: their names are not ours to choose.
    let used: BTreeSet<&str> = places
        .iter()
        .flat_map(|p| p.components.values())
        .filter(|c| c.kind == ComponentKind::Subcircuit)
        .filter_map(|c| c.value.as_deref())
        .collect();
    let (texts, mut taken) = texts(&used)?;

    // Sheets that hold no others first.
    let mut height = vec![0_usize; places.len()];
    for (i, p) in places.iter().enumerate().rev() {
        let h = height.get(i).copied().unwrap_or(0);
        if let Some(slot) = p.parent.and_then(|q| height.get_mut(q)) {
            *slot = (*slot).max(h + 1);
        }
    }
    let mut order: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, h) in height.iter().enumerate() {
        order.entry(*h).or_default().push(i);
    }

    let mut models = Models::default();
    let mut writer = CardWriter::for_bodies();
    let mut definitions: Vec<Definition> = Vec::new();
    // Definition and parameter values of each place that is done.
    let mut calls: BTreeMap<usize, (usize, Vec<f64>)> = BTreeMap::new();
    let mut top = String::new();
    // Where the definitions of each level begin.
    let mut begins = Vec::new();
    for level in order.into_values() {
        begins.push(definitions.len());
        let mut bodies: BTreeMap<usize, Body> = BTreeMap::new();
        // By the first place, in the order of the sheets on the page.
        let mut groups: Vec<Group> = Vec::new();
        let mut known: BTreeMap<(&str, Vec<&str>, String), usize> = BTreeMap::new();
        for i in level {
            let Some(place) = places.get(i) else {
                continue;
            };
            let body = body(doc, places, i, flat, &mut models, &mut calls)?;
            if place.parent.is_none() {
                top = body.cards(&mut writer, &definitions, &mut |_, v, _| number(v));
                continue;
            }
            let (text, slots) =
                body.with_slots(&mut writer, &definitions, &changed_parts(doc, place, flat));
            let ports: Vec<&str> = place.ports.iter().map(|p| p.name.as_str()).collect();
            let g = *known
                .entry((place.sheet.as_str(), ports, text))
                .or_insert_with(|| {
                    groups.push(Group {
                        places: Vec::new(),
                        slots: Vec::new(),
                    });
                    groups.len() - 1
                });
            if let Some(g) = groups.get_mut(g) {
                g.places.push(i);
                g.slots.push(slots);
            }
            bodies.insert(i, body);
        }
        let groups = groups.into_iter().flat_map(|g| {
            if g.parameters().len() > MAX_PARAMETERS {
                g.split()
            } else {
                vec![g]
            }
        });
        for g in groups {
            let Some((place, body)) = g
                .places
                .first()
                .and_then(|i| Some((places.get(*i)?, bodies.get(i)?)))
            else {
                continue;
            };
            let params = g.parameters();
            let name = free_name(&place.sheet, &taken);
            taken.insert(name.clone());
            let mut k = 0;
            let cards = body.cards(&mut writer, &definitions, &mut |_, v, _| {
                k += 1;
                match params.get(&(k - 1)) {
                    Some((name, _)) => format!("{{{name}}}"),
                    None => number(v),
                }
            });
            let mut head = format!(".subckt {name}");
            for p in &place.ports {
                let _ = write!(head, " {}", p.name);
            }
            if !params.is_empty() {
                head.push_str(" params:");
            }
            for (name, default) in params.values() {
                let _ = write!(head, " {name}={}", number(*default));
            }
            let mut at: Vec<&str> = g
                .places
                .iter()
                .take(LISTED_PLACES)
                .filter_map(|i| places.get(*i))
                .map(|p| p.prefix.trim_end_matches('.'))
                .collect();
            let more = g.places.len().saturating_sub(LISTED_PLACES);
            let more = format!("{more} more");
            if g.places.len() > LISTED_PLACES {
                at.push(&more);
            }
            let text = format!(
                "* Sheet {}: {}\n{}{cards}.ends {name}\n",
                place.sheet,
                at.join(", "),
                wrap(&head)
            );
            for (i, slots) in g.places.iter().zip(&g.slots) {
                let values = params
                    .keys()
                    .filter_map(|k| slots.get(*k))
                    .map(|s| s.value)
                    .collect();
                calls.insert(*i, (definitions.len(), values));
            }
            definitions.push(Definition {
                name,
                params: params.into_values().collect(),
                text,
            });
        }
    }

    let mut out = netlist::title_line(&doc.title);
    out.push_str("* Every sheet is a .subckt: part R1 behind block SH1 is r1 in xsh1\n");
    out.push_str(&top);
    out.push_str(writer.shared_models());
    // From the outside in, as one reads a design.
    let mut end = definitions.len();
    for begin in begins.into_iter().rev() {
        for d in definitions.get(begin..end).unwrap_or(&[]) {
            out.push_str(&d.text);
        }
        end = begin;
    }
    for line in texts.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(".end\n");
    Ok(Outcome::Deck(out))
}

/// A source whose voltage is the current of `element`.
fn current_of(circuit: &mut Circuit, element: &str) -> Result<ElementKind> {
    netlist::behavioural_element(circuit, false, &format!("i({element})"))
        .map_err(crate::EngineError::InvalidParams)
}

/// What the top level calls element `name` inside a subcircuit block of
/// place `at`.
fn element_within(places: &[Place], at: usize, name: String) -> String {
    let mut out = name;
    let mut place = places.get(at);
    let mut first = true;
    while let Some(p) = place {
        if first {
            out = in_block(&p.cards, out).0;
            first = false;
        }
        let around = p.parent.and_then(|q| places.get(q));
        if let Some(x) = around.and_then(|q| q.cards.get(&p.block.to_ascii_lowercase())) {
            out = format!("{x}.{out}");
        }
        place = around;
    }
    match out.rsplit('.').next().and_then(|d| d.chars().next()) {
        Some(letter) => format!("{letter}.{out}"),
        None => out,
    }
}

/// Converts the parts of place `i`, whose blocks have their definitions.
fn body<'a>(
    doc: &'a Document,
    places: &'a [Place],
    i: usize,
    flat: &FlatWiring,
    models: &mut Models<'a>,
    calls: &mut BTreeMap<usize, (usize, Vec<f64>)>,
) -> Result<Body> {
    let Some(place) = places.get(i) else {
        return Err(DocError::NotFound("a placed sheet".into()).into());
    };
    let inner: Vec<(usize, &Place)> = place
        .children
        .iter()
        .filter_map(|c| Some((*c, places.get(*c)?)))
        .collect();
    let names = &place.cards;
    let wiring = PlaceWiring { place, flat };
    let (mut circuit, blocks) = parts_circuit(
        &place.components,
        &doc.schematic,
        &wiring,
        models,
        Some(names),
    )?;
    for (inner, net) in &place.senses {
        let net = place.nets.get(*net).map_or("0", |n| n.name.as_str());
        let kind = match inner {
            Inner::Current(e) => current_of(&mut circuit, &element_in_block(names, e.clone()))?,
            Inner::Within(k, e) => {
                current_of(&mut circuit, &element_within(places, *k, e.clone()))?
            }
            Inner::Node(n) => ElementKind::Vcvs {
                gain: 1.0,
                ctrl: (circuit.node(&in_block(names, n.clone()).0)?, NodeId::GROUND),
            },
        };
        let letter = if matches!(kind, ElementKind::Vcvs { .. }) {
            'e'
        } else {
            'b'
        };
        let mut name = format!("{letter}_{net}");
        while circuit.element(&name).is_some() {
            name.push('_');
        }
        circuit.add_between(&name, kind, net, "0")?;
    }
    let calls = inner
        .iter()
        .filter_map(|(c, p)| {
            let (definition, values) = calls.remove(c)?;
            let node = |q: &Port| place.nets.get(q.outside).map(|n| n.name.clone());
            Some(Call {
                name: names.get(&p.block.to_ascii_lowercase())?.clone(),
                nodes: p.ports.iter().filter_map(node).collect(),
                definition,
                values,
            })
        })
        .collect();
    Ok(Body {
        circuit,
        blocks,
        calls,
    })
}
