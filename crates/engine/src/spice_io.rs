//! SPICE netlist interchange: export a document as a classic SPICE deck and
//! import a deck into a schematic.
//!
//! The format is the public Berkeley SPICE3 netlist syntax (the subset that
//! `cc_spice_core::netlist` parses). Export goes through the same
//! document → circuit conversion the simulator uses, so the exported deck is
//! exactly what CircuitCraft simulates. Import places parts on a grid and
//! joins every pin of a node to its first pin; layout is for editing only,
//! connectivity is exact.

use crate::convert::{bjt_model, bjt_param, mos_geometry, mos_model, mos_param, to_circuit};
use crate::{EngineError, Result};
use cc_doc::{ComponentKind, Document, PinRef, SourceWave};
use cc_spice_core::netlist::{self, Directive};
use cc_spice_core::{
    AcSweep, Channel, Circuit, DEFAULT_TEMP_C, DiodeModel, ElementKind, NodeId, Polarity, Waveform,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// SPICE deck for `doc` (no analysis cards unless given).
pub fn export(doc: &Document, analyses: &[Directive]) -> Result<String> {
    let circuit = to_circuit(doc)?;
    Ok(netlist::write(&doc.title, &circuit, analyses))
}

fn doc_wave(w: &Waveform) -> SourceWave {
    match *w {
        Waveform::Dc { value } => SourceWave::Dc { value },
        Waveform::Pulse {
            v1,
            v2,
            delay,
            rise,
            fall,
            width,
            period,
        } => SourceWave::Pulse {
            v1,
            v2,
            delay,
            rise,
            fall,
            width,
            period,
        },
        Waveform::Sine {
            offset,
            amplitude,
            freq,
            delay,
            damping,
        } => SourceWave::Sine {
            offset,
            amplitude,
            freq,
            delay,
            damping,
        },
    }
}

/// `[A-Za-z0-9_]{1,32}` version of `s` (other characters become `_`).
fn ident(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(32)
        .collect()
}

/// Shortest exact decimal form of a value (parsed back bit-for-bit).
fn number(v: f64) -> String {
    format!("{v:e}")
}

/// Suggested engine call for a netlist analysis card.
/// Voltage across a capacitor from `.ic` node values (unset nodes count as
/// 0 V), or `None` when neither node has one.
fn capacitor_ic(c: &Circuit, ic: &BTreeMap<String, f64>, nodes: (NodeId, NodeId)) -> Option<f64> {
    let at = |n: NodeId| {
        ic.iter()
            .find(|(name, _)| n != NodeId::GROUND && c.find_node(name) == Some(n))
            .map(|(_, v)| *v)
    };
    let (p, n) = (at(nodes.0), at(nodes.1));
    (p.is_some() || n.is_some()).then(|| p.unwrap_or(0.0) - n.unwrap_or(0.0))
}

fn suggestion(d: &Directive, refs: &BTreeMap<String, String>) -> Value {
    match d {
        Directive::Op => json!({ "command": "sim.run_op", "params": {} }),
        Directive::Tran(t) => {
            let mut params = json!({ "tstop": t.tstop, "tstep": t.tstep });
            if let Some(o) = params.as_object_mut() {
                if let Some(r) = t.reltol {
                    o.insert("reltol".into(), json!(r));
                }
                if t.uic {
                    o.insert("uic".into(), json!(true));
                }
                if !t.ic.is_empty() {
                    // Imported nets are labelled with `ident(node)`.
                    let ic: serde_json::Map<String, Value> =
                        t.ic.iter().map(|(n, v)| (ident(n), json!(v))).collect();
                    o.insert("ic".into(), Value::Object(ic));
                }
            }
            json!({ "command": "sim.run_tran", "params": params })
        }
        Directive::Dc(d) => json!({
            "command": "sim.run_dc",
            "params": {
                "source": refs.get(&d.source).cloned().unwrap_or_else(|| d.source.clone()),
                "start": d.start, "stop": d.stop, "step": d.step
            }
        }),
        Directive::Ac(a) => json!({
            "command": "sim.run_ac",
            "params": {
                "sweep": match a.sweep { AcSweep::Dec => "dec", AcSweep::Oct => "oct", AcSweep::Lin => "lin" },
                "points": a.points, "fstart": a.fstart, "fstop": a.fstop
            }
        }),
    }
}

/// Builds a document from a SPICE deck. Returns the document and the
/// suggested analysis (first analysis card), if any.
pub fn import(text: &str) -> Result<(Document, Option<Value>)> {
    let deck = netlist::parse(text)?;
    // Document parameters are given at 27 °C: re-express a deck's other
    // `tnom` exactly (same behaviour at every temperature).
    let c = &deck.circuit.with_nominal_temperature(DEFAULT_TEMP_C)?;
    if c.elements().is_empty() {
        return Err(EngineError::InvalidParams(
            "netlist has no element cards (the first line is the title)".into(),
        ));
    }
    c.check_references()?;
    let title: String = deck
        .title
        .chars()
        .filter(|ch| !ch.is_control())
        .take(128)
        .collect();
    let mut doc = Document::new(if title.trim().is_empty() {
        "imported"
    } else {
        title.trim()
    });
    let sch = &mut doc.schematic;

    // Under `uic`, `.ic` node values only set the starting voltage of
    // capacitors without `IC=`: fold them into those capacitors so the
    // document reproduces the deck on its own.
    let uic_node_ic = match deck.analyses.first() {
        Some(Directive::Tran(t)) if t.uic && !t.ic.is_empty() => Some(&t.ic),
        _ => None,
    };

    // Components, laid out on a grid (8 per row).
    let mut refs: BTreeMap<String, String> = BTreeMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut pins_of_node: BTreeMap<NodeId, Vec<PinRef>> = BTreeMap::new();
    for (i, e) in c.elements().iter().enumerate() {
        let (kind, value, source) = match &e.kind {
            ElementKind::Resistor { ohms } => (ComponentKind::Resistor, Some(number(*ohms)), None),
            ElementKind::Capacitor { farads } => {
                (ComponentKind::Capacitor, Some(number(*farads)), None)
            }
            ElementKind::Inductor { henries } => {
                (ComponentKind::Inductor, Some(number(*henries)), None)
            }
            ElementKind::VoltageSource { wave } => {
                (ComponentKind::VoltageSource, None, Some(doc_wave(wave)))
            }
            ElementKind::CurrentSource { wave } => {
                (ComponentKind::CurrentSource, None, Some(doc_wave(wave)))
            }
            // A diode with a breakdown voltage is drawn as a zener.
            ElementKind::Diode { model } if model.bv.is_some() => {
                (ComponentKind::Zener, None, None)
            }
            ElementKind::Diode { .. } => (ComponentKind::Diode, None, None),
            ElementKind::Bjt { model, .. } => match model.polarity {
                Polarity::Npn => (ComponentKind::Npn, None, None),
                Polarity::Pnp => (ComponentKind::Pnp, None, None),
            },
            ElementKind::Mosfet { bulk, .. } if *bulk != e.nodes.1 => {
                return Err(EngineError::Unsupported(format!(
                    "not yet supported: a MOSFET whose bulk is not tied to its source in the schematic ({})",
                    e.name
                )));
            }
            ElementKind::Mosfet { model, .. } => match model.channel {
                Channel::N => (ComponentKind::Nmos, None, None),
                Channel::P => (ComponentKind::Pmos, None, None),
            },
            ElementKind::Vcvs { gain, .. } => (ComponentKind::Vcvs, Some(number(*gain)), None),
            ElementKind::Vccs { gm, .. } => (ComponentKind::Vccs, Some(number(*gm)), None),
            ElementKind::Cccs { .. } | ElementKind::Ccvs { .. } => {
                return Err(EngineError::Unsupported(format!(
                    "not yet supported: current-controlled sources (F/H) in the schematic ({})",
                    e.name
                )));
            }
        };
        let mut r = ident(&e.name.to_ascii_uppercase());
        let base = r.clone();
        let mut k = 2;
        while taken.contains(&r) {
            r = format!("{}_{k}", base.chars().take(28).collect::<String>());
            k += 1;
        }
        taken.insert(r.clone());
        sch.add_component(kind, Some(&r), value, source)?;
        let col = (i % 8) as f32;
        let row = (i / 8) as f32;
        sch.move_component(&r, (col * 10.0, row * 12.0))?;
        match &e.kind {
            ElementKind::Diode { model } => {
                sch.set_param(&r, "is", Some(model.is))?;
                sch.set_param(&r, "n", Some(model.n))?;
                let d = DiodeModel::DEFAULT;
                for (key, v, default) in [
                    ("xti", model.xti, d.xti),
                    ("eg", model.eg, d.eg),
                    ("rs", model.rs, d.rs),
                    ("cjo", model.cjo, d.cjo),
                    ("vj", model.vj, d.vj),
                    ("m", model.m, d.m),
                    ("fc", model.fc, d.fc),
                    ("tt", model.tt, d.tt),
                    ("ibv", model.ibv, d.ibv),
                ] {
                    sch.set_param(&r, key, (v != default).then_some(v))?;
                }
                sch.set_param(&r, "bv", model.bv)?;
            }
            ElementKind::Mosfet {
                model, geometry, ..
            } => {
                let (part, part_g) = (mos_model(kind), mos_geometry(kind));
                for key in kind.param_names() {
                    let v = mos_param(*model, *geometry, key);
                    if v != mos_param(part, part_g, key) {
                        sch.set_param(&r, key, v)?;
                    }
                }
            }
            ElementKind::Bjt { model, .. } => {
                // Only what differs from the part's own defaults.
                let part = bjt_model(kind);
                for key in kind.param_names() {
                    let v = bjt_param(*model, key);
                    if v != bjt_param(part, key) {
                        sch.set_param(&r, key, v)?;
                    }
                }
            }
            ElementKind::Resistor { .. } => {
                if let Some(tc) = e.tc {
                    sch.set_param(&r, "tc1", Some(tc.tc1))?;
                    sch.set_param(&r, "tc2", (tc.tc2 != 0.0).then_some(tc.tc2))?;
                }
            }
            ElementKind::Capacitor { .. } | ElementKind::Inductor { .. } => {
                let ic = e.ic.or_else(|| {
                    matches!(e.kind, ElementKind::Capacitor { .. })
                        .then(|| uic_node_ic.and_then(|ic| capacitor_ic(c, ic, e.nodes)))
                        .flatten()
                });
                sch.set_param(&r, "ic", ic)?;
            }
            ElementKind::VoltageSource { .. } | ElementKind::CurrentSource { .. } => {
                if let Some(ac) = e.ac {
                    sch.set_param(&r, "ac_mag", Some(ac.magnitude))?;
                    sch.set_param(&r, "ac_phase", Some(ac.phase_deg))?;
                }
            }
            _ => {}
        }
        let mut terminals = match e.kind {
            ElementKind::Bjt { base, .. } => vec![("C", e.nodes.0), ("B", base), ("E", e.nodes.1)],
            ElementKind::Mosfet { gate, .. } => {
                vec![("D", e.nodes.0), ("G", gate), ("S", e.nodes.1)]
            }
            _ => vec![("1", e.nodes.0), ("2", e.nodes.1)],
        };
        if let Some((cp, cn)) = e.kind.ctrl_nodes() {
            terminals.push(("3", cp));
            terminals.push(("4", cn));
        }
        for (pin, n) in terminals {
            pins_of_node.entry(n).or_default().push(PinRef {
                component: r.clone(),
                pin: pin.to_owned(),
            });
        }
        refs.insert(e.name.clone(), r);
    }

    // Ground symbol for node 0.
    if pins_of_node.contains_key(&NodeId::GROUND) {
        let mut g = "GND1".to_owned();
        let mut k = 2;
        while taken.contains(&g) {
            g = format!("GND{k}");
            k += 1;
        }
        let rows = c.elements().len().div_ceil(8) as f32;
        sch.add_component(ComponentKind::Ground, Some(&g), None, None)?;
        sch.move_component(&g, (0.0, rows * 12.0))?;
        pins_of_node.entry(NodeId::GROUND).or_default().insert(
            0,
            PinRef {
                component: g,
                pin: "1".to_owned(),
            },
        );
    }

    // Wires: every pin of a node to the node's first pin, labelled with the
    // node name when it is a valid label.
    for (node, pins) in &pins_of_node {
        let label = (*node != NodeId::GROUND)
            .then(|| c.node_name(*node).map(ident))
            .flatten()
            .filter(|l| !l.is_empty());
        let mut it = pins.iter();
        let Some(first) = it.next() else { continue };
        for (k, p) in it.enumerate() {
            let net = if k == 0 { label.clone() } else { None };
            sch.connect(first.clone(), p.clone(), net)?;
        }
    }
    sch.validate()?;
    let temp = deck.circuit.temperature();
    let suggested = deck.analyses.first().map(|d| {
        let mut s = suggestion(d, &refs);
        // The deck's `.temp` travels with the analysis it applies to.
        if temp != DEFAULT_TEMP_C
            && let Some(params) = s.get_mut("params").and_then(Value::as_object_mut)
        {
            params.insert("temp".into(), json!(temp));
        }
        s
    });
    Ok((doc, suggested))
}
