//! From the schematic to the board: which footprint each part gets, which
//! pad each symbol pin lands on, and bringing the board up to date with
//! the schematic (parts added, removed, footprints and nets changed).
//!
//! Default pin maps follow the common JEDEC pinouts: TO-92 transistors
//! E-B-C (MOSFETs S-G-D), TO-220 B-C-E (G-D-S), SOT-23 B-E-C (G-S-D),
//! single op-amps in DIP-8/SOIC-8 with − in on 2, + in on 3, out on 6;
//! a diode's pad 1 is its cathode.

use crate::{EngineError, Result};
use cc_doc::{Component, ComponentKind, Document, Schematic};
use cc_math::geom::Point;
use cc_math::units::{Nm, parse_si};
use cc_pcb_geom::GeomError;
use cc_pcb_geom::board::Placement;
use cc_pcb_geom::footprint::{self, CATALOGUE, Footprint};
use cc_pcb_geom::place::{extent, fit_outline, legalize};
use cc_pcb_geom::stackup::Layer;
use serde::Serialize;
use std::collections::BTreeMap;

/// Grid parts are placed on (0.05 in).
pub const PLACE_GRID: Nm = Nm(1_270_000);
/// Free space kept between courtyards when parts are placed.
pub const PART_GAP: Nm = Nm(500_000);
/// Space between the parts and the board edge when the outline is fitted.
pub const BOARD_MARGIN: Nm = Nm(3_000_000);
/// One schematic grid unit on the board (0.075 in) when parts are laid
/// out like the schematic.
const SHEET_UNIT_NM: f64 = 1_905_000.0;

pub fn geom_err(e: GeomError) -> EngineError {
    match e {
        GeomError::Unsupported(m) => EngineError::Unsupported(m),
        other => EngineError::InvalidParams(other.to_string()),
    }
}

/// The footprint a kind gets unless the part names one; `None` for
/// symbols and models that are not parts on a board.
pub fn default_footprint(c: &Component) -> Option<&'static str> {
    use ComponentKind as K;
    Some(match c.kind {
        K::Resistor => "AXIAL-10.16",
        K::Capacitor => {
            let farad = c
                .value
                .as_deref()
                .and_then(|v| parse_si(v).ok())
                .unwrap_or(0.0);
            if farad >= 470e-6 {
                "RADIAL-5.0-D10"
            } else if farad >= 47e-6 {
                "RADIAL-3.5-D8"
            } else if farad >= 1e-6 {
                "RADIAL-2.5-D6.3"
            } else {
                "CERAMIC-5.08"
            }
        }
        K::Inductor => "AXIAL-12.7",
        K::VoltageSource | K::CurrentSource | K::Lamp | K::DcMotor => "TERMINAL-2",
        K::Diode => "DO-41",
        K::Zener => "DO-35",
        K::Led => "LED-5MM",
        K::Npn | K::Pnp | K::Nmos | K::Pmos => "TO-92",
        K::OpAmp | K::OpAmpReal => "DIP-8",
        K::Switch => "HEADER-1X2",
        K::SwitchSpdt => "HEADER-1X3",
        K::PushButton => "TACT-6X6",
        K::Relay => "RELAY-SPDT",
        K::Fuse => "AXIAL-15.24",
        K::ArduinoUno => "ARDUINO-UNO",
        K::BluePill => "BLUE-PILL",
        K::Ground
        | K::PowerPort
        | K::NetLabel
        | K::Nmos4
        | K::Pmos4
        | K::Vcvs
        | K::Vccs
        | K::Subcircuit
        | K::Sheet
        | K::SheetPort
        | K::Bus
        | K::BusEntry
        | K::BehaviouralVoltage
        | K::BehaviouralCurrent
        | K::Vswitch => return None,
    })
}

/// Whether a kind can be put on the board at all (net symbols cannot, and
/// of a sheet block only the parts on its sheet).
pub fn can_have_footprint(kind: ComponentKind) -> bool {
    !kind.is_net_symbol() && kind != ComponentKind::Sheet
}

/// The footprint name in effect for `c`: its own, else the default; `None`
/// keeps it off the board.
pub fn footprint_name(c: &Component) -> Option<String> {
    if !can_have_footprint(c.kind) {
        return None;
    }
    match c.footprint.as_deref() {
        Some("") => None,
        Some(name) => Some(name.to_owned()),
        None => default_footprint(c).map(str::to_owned),
    }
}

/// Pin → pad for the known package families.
fn family_map(c: &Component, fp: &str) -> Option<&'static [(&'static str, &'static str)]> {
    use ComponentKind as K;
    let fam = |prefix: &str| fp.starts_with(prefix);
    let dual = crate::opamp::type_of(c.value.as_deref()).is_some_and(|t| t.dual);
    Some(match c.kind {
        K::Diode | K::Led | K::Zener => &[("1", "2"), ("2", "1")],
        K::Npn | K::Pnp if fam("TO-92") => &[("E", "1"), ("B", "2"), ("C", "3")],
        K::Npn | K::Pnp if fam("TO-220") || fam("SOT-223") => &[("B", "1"), ("C", "2"), ("E", "3")],
        K::Npn | K::Pnp if fam("SOT-23") => &[("B", "1"), ("E", "2"), ("C", "3")],
        K::Nmos | K::Pmos if fam("TO-92") => &[("S", "1"), ("G", "2"), ("D", "3")],
        K::Nmos | K::Pmos if fam("TO-220") || fam("SOT-223") => {
            &[("G", "1"), ("D", "2"), ("S", "3")]
        }
        K::Nmos | K::Pmos if fam("SOT-23") => &[("G", "1"), ("S", "2"), ("D", "3")],
        K::OpAmp if fp == "DIP-8" || fp == "SOIC-8" => &[("1", "3"), ("2", "2"), ("3", "6")],
        // The first amplifier of a dual package.
        K::OpAmpReal if dual && (fp == "DIP-8" || fp == "SOIC-8") => {
            &[("1", "3"), ("2", "2"), ("3", "1"), ("V+", "8"), ("V-", "4")]
        }
        K::OpAmpReal if fp == "DIP-8" || fp == "SOIC-8" => {
            &[("1", "3"), ("2", "2"), ("3", "6"), ("V+", "7"), ("V-", "4")]
        }
        _ => return None,
    })
}

/// Which pad each pin of `c` lands on, in footprint `fp`: the part's own
/// map where it has one, else the family's pinout, else pins by name,
/// else pins in order onto pads in order.
pub fn pad_map(sch: &Schematic, c: &Component, fp: &Footprint) -> Result<BTreeMap<String, String>> {
    let pins = sch.pins_of(c);
    let pads = fp.pad_names();
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    if let Some(fixed) = family_map(c, &fp.name)
        && fixed.iter().all(|(_, pad)| pads.contains(pad))
        && fixed.len() == pins.len()
    {
        for (pin, pad) in fixed {
            map.insert((*pin).to_owned(), (*pad).to_owned());
        }
    } else if pins.iter().all(|p| pads.contains(p)) {
        for p in &pins {
            map.insert((*p).to_owned(), (*p).to_owned());
        }
    } else if pads.len() >= pins.len() {
        for (pin, pad) in pins.iter().zip(&pads) {
            map.insert((*pin).to_owned(), (*pad).to_owned());
        }
    } else {
        return Err(EngineError::InvalidParams(format!(
            "{}: footprint {} has {} pads, the part has {} pins",
            c.reference,
            fp.name,
            pads.len(),
            pins.len()
        )));
    }
    for (pin, pad) in &c.pad_map {
        if !pins.contains(&pin.as_str()) {
            return Err(EngineError::InvalidParams(format!(
                "{}: no pin {pin:?} (pins: {})",
                c.reference,
                pins.join(", ")
            )));
        }
        if !pads.contains(&pad.as_str()) {
            return Err(EngineError::InvalidParams(format!(
                "{}: footprint {} has no pad {pad:?} (pads: {})",
                c.reference,
                fp.name,
                pads.join(", ")
            )));
        }
        map.insert(pin.clone(), pad.clone());
    }
    let mut used: BTreeMap<&str, &str> = BTreeMap::new();
    for (pin, pad) in &map {
        if let Some(other) = used.insert(pad, pin) {
            return Err(EngineError::InvalidParams(format!(
                "{}: pins {other} and {pin} would both land on pad {pad}",
                c.reference
            )));
        }
    }
    Ok(map)
}

/// Library footprints that fit `c` — as many pads as pins, or a package
/// with a known pinout for the kind — the default first.
pub fn compatible(sch: &Schematic, c: &Component) -> Vec<String> {
    let mut out: Vec<String> = default_footprint(c)
        .map(|d| vec![d.to_owned()])
        .unwrap_or_default();
    if !can_have_footprint(c.kind) {
        return Vec::new();
    }
    let pins = sch.pins_of(c).len();
    for name in CATALOGUE {
        if out.iter().any(|o| o == name) {
            continue;
        }
        if let Ok(fp) = footprint::by_name(name)
            && (fp.pad_names().len() == pins || family_map(c, &fp.name).is_some())
            && pad_map(
                sch,
                &Component {
                    pad_map: BTreeMap::new(),
                    ..c.clone()
                },
                &fp,
            )
            .is_ok()
        {
            out.push((*name).to_owned());
        }
    }
    out
}

/// A part that goes on the board.
#[derive(Debug, Clone)]
pub struct Assigned {
    pub reference: String,
    pub footprint: Footprint,
    pub value: String,
    /// Pad → net.
    pub nets: BTreeMap<String, String>,
    /// Where the schematic would put it, and its rotation.
    pub at: Point,
    pub rotation: u16,
}

/// Every part with a footprint, and the parts whose footprint is wrong.
pub fn assignments(sch: &Schematic) -> (Vec<Assigned>, Vec<(String, String)>) {
    // Parts on sheets are on the board once per place, called by their
    // path (`SH1.R1`).
    let flat = match sch.flat() {
        Ok(f) => f,
        Err(e) => return (Vec::new(), vec![(String::new(), e.to_string())]),
    };
    let sch = &*flat;
    let mut net_of: BTreeMap<(String, String), String> = BTreeMap::new();
    for net in sch.nets() {
        for p in &net.pins {
            net_of.insert((p.component.clone(), p.pin.clone()), net.name.clone());
        }
    }
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for c in sch.components.values() {
        let Some(name) = footprint_name(c) else {
            continue;
        };
        let built = footprint::by_name(&name)
            .map_err(geom_err)
            .and_then(|fp| Ok((pad_map(sch, c, &fp)?, fp)));
        match built {
            Ok((map, fp)) => {
                let nets = map
                    .iter()
                    .filter_map(|(pin, pad)| {
                        let net = net_of.get(&(c.reference.clone(), pin.clone()))?;
                        Some((pad.clone(), net.clone()))
                    })
                    .collect();
                let nm =
                    |v: f32| Nm((f64::from(v) * SHEET_UNIT_NM).round().clamp(-1e15, 1e15) as i64);
                out.push(Assigned {
                    reference: c.reference.clone(),
                    footprint: fp,
                    value: c.value.clone().unwrap_or_default(),
                    nets,
                    at: Point::new(nm(c.position.0), nm(-c.position.1)),
                    rotation: (360 - c.rotation % 360) % 360,
                });
            }
            Err(e) => problems.push((c.reference.clone(), e.to_string())),
        }
    }
    (out, problems)
}

fn new_placement(a: &Assigned) -> Placement {
    Placement {
        reference: a.reference.clone(),
        footprint: a.footprint.clone(),
        at: a.at,
        layer: Layer::TopCopper,
        rotation: a.rotation,
        value: a.value.clone(),
        nets: a.nets.clone(),
    }
}

/// What [`update_board`] changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UpdateReport {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
    /// Parts left off the board, with the reason.
    pub problems: Vec<(String, String)>,
    pub outline_fitted: bool,
}

/// Moves `parts` (laid out like the schematic) so their extent starts at
/// `corner`, on the placement grid.
fn shift_to(parts: &mut [Placement], corner: Point) {
    let Some(r) = extent(parts) else {
        return;
    };
    let g = PLACE_GRID.0;
    // Whole grid steps, rounded up so the parts start at or after `corner`.
    let up = |v: i64| -(v.saturating_neg().div_euclid(g)) * g;
    let dx = up(corner.x.0.saturating_sub(r.min.x.0));
    let dy = up(corner.y.0.saturating_sub(r.min.y.0));
    for p in parts {
        p.at = Point::new(
            Nm(p.at.x.0.saturating_add(dx)),
            Nm(p.at.y.0.saturating_add(dy)),
        );
    }
}

/// Brings the board up to date with the schematic. Parts already on the
/// board keep their place, side and rotation; new parts are laid out like
/// the schematic — on an empty board inside the outline (fitted to them
/// when there is none), else right of the board — and moved off each
/// other.
pub fn update_board(doc: &mut Document) -> UpdateReport {
    let (assigned, problems) = assignments(&doc.schematic);
    if let Err(e) = doc.schematic.flat() {
        // No parts known: leave the board as it is.
        return UpdateReport {
            problems: vec![(String::new(), e.to_string())],
            ..UpdateReport::default()
        };
    }
    let board = &mut doc.board;
    let mut report = UpdateReport {
        problems,
        ..UpdateReport::default()
    };
    let keep: Vec<&str> = assigned.iter().map(|a| a.reference.as_str()).collect();
    board.placements.retain(|p| {
        let stays = keep.contains(&p.reference.as_str());
        if !stays {
            report.removed.push(p.reference.clone());
        }
        stays
    });
    let mut fresh = Vec::new();
    for a in &assigned {
        match board.placement_mut(&a.reference) {
            Some(p) => {
                let before = p.clone();
                if p.footprint != a.footprint {
                    p.footprint = a.footprint.clone();
                }
                p.value = a.value.clone();
                p.nets = a.nets.clone();
                if *p != before {
                    report.changed.push(a.reference.clone());
                }
            }
            None => {
                report.added.push(a.reference.clone());
                fresh.push(new_placement(a));
            }
        }
    }
    if fresh.is_empty() {
        return report;
    }
    let existing = board.placements.len();
    if existing == 0 {
        match board.outline_bounds() {
            Some(b) => {
                shift_to(
                    &mut fresh,
                    Point::new(
                        Nm(b.min.x.0.saturating_add(BOARD_MARGIN.0)),
                        Nm(b.min.y.0.saturating_add(BOARD_MARGIN.0)),
                    ),
                );
                board.placements = fresh;
                legalize(&mut board.placements, 0, PLACE_GRID, PART_GAP);
            }
            None => {
                board.placements = fresh;
                legalize(&mut board.placements, 0, PLACE_GRID, PART_GAP);
                fit_outline(board, PLACE_GRID, BOARD_MARGIN);
                report.outline_fitted = true;
            }
        }
    } else {
        let right = board
            .outline_bounds()
            .into_iter()
            .chain(extent(&board.placements))
            .map(|r| (r.max.x, r.min.y))
            .reduce(|a, b| (a.0.max(b.0), a.1.min(b.1)))
            .unwrap_or_default();
        shift_to(
            &mut fresh,
            Point::new(Nm(right.0.0.saturating_add(5_000_000)), right.1),
        );
        board.placements.extend(fresh);
        legalize(&mut board.placements, existing, PLACE_GRID, PART_GAP);
    }
    report
}

/// Lays every part out like the schematic again, moves them off each other
/// and, with `fit`, fits the outline around them (else keeps the outline
/// and starts the parts at its corner).
pub fn arrange(doc: &mut Document, fit: bool) {
    let (assigned, _) = assignments(&doc.schematic);
    let board = &mut doc.board;
    let mut parts: Vec<Placement> = Vec::with_capacity(board.placements.len());
    for p in &board.placements {
        let mut q = p.clone();
        if let Some(a) = assigned.iter().find(|a| a.reference == p.reference) {
            q.at = a.at;
            q.rotation = a.rotation;
        }
        parts.push(q);
    }
    let corner = match (fit, board.outline_bounds()) {
        (false, Some(b)) => Point::new(
            Nm(b.min.x.0.saturating_add(BOARD_MARGIN.0)),
            Nm(b.min.y.0.saturating_add(BOARD_MARGIN.0)),
        ),
        _ => Point::new(BOARD_MARGIN, BOARD_MARGIN),
    };
    shift_to(&mut parts, corner);
    legalize(&mut parts, 0, PLACE_GRID, PART_GAP);
    board.placements = parts;
    if fit || board.outline.is_empty() {
        fit_outline(board, PLACE_GRID, BOARD_MARGIN);
    }
}
