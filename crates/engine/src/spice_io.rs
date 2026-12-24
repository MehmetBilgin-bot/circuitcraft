//! SPICE netlist interchange: export a document as a classic SPICE deck and
//! import a deck into a schematic.
//!
//! The format is the public Berkeley SPICE3 netlist syntax (the subset that
//! `cc_spice_core::netlist` parses). Export goes through the same
//! document → circuit conversion the simulator uses, so the exported deck is
//! exactly what CircuitCraft simulates. Import places parts on a grid and
//! joins every pin of a node to its first pin; layout is for editing only,
//! connectivity is exact.

use crate::convert::{FlatWiring, bjt_model, bjt_param, mos_geometry, mos_model, mos_param};
use crate::spice_sheets::Outcome;
use crate::{EngineError, Result};
use cc_doc::{ComponentKind, Document, MosModelDef, PinRef, SourceWave};
use cc_spice_core::bsim3::Bsim3Geometry;
use cc_spice_core::fourier::FourierPeriod;
use cc_spice_core::include::{NoFiles, Source};
use cc_spice_core::netlist::{self, Directive};
use cc_spice_core::{
    AcSweep, Channel, Circuit, DEFAULT_TEMP_C, DiodeModel, ElementKind, NodeId, Polarity, Quantity,
    Waveform,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A free reference designator made from a SPICE name (`x1` → `X1`,
/// `X1_2` when taken), recorded in `taken`.
fn unique_ref(taken: &mut BTreeSet<String>, name: &str) -> String {
    let base = ident(&name.to_ascii_uppercase());
    let mut r = base.clone();
    let mut k = 2;
    while taken.contains(&r) {
        r = format!("{}_{k}", base.chars().take(28).collect::<String>());
        k += 1;
    }
    taken.insert(r.clone());
    r
}

/// A SPICE deck and what became of the design's sheets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deck {
    pub netlist: String,
    /// Whether sheets are `.subckt` definitions in it.
    pub hierarchical: bool,
}

/// The model texts of the document's subcircuits `used`, each once, and
/// every (lower-case) name they define. Two different texts may not define
/// the same `.subckt`.
fn model_texts(doc: &Document, used: &BTreeSet<&str>) -> Result<(String, BTreeSet<String>)> {
    let mut texts: Vec<&str> = Vec::new();
    let mut defined = BTreeSet::new();
    for name in used {
        let Some(def) = doc.schematic.subcircuits.get(*name) else {
            continue;
        };
        if texts.contains(&def.text.as_str()) {
            continue;
        }
        for name in netlist::parse_library(&def.text)?.subcircuits.into_keys() {
            if !defined.insert(name.clone()) {
                return Err(EngineError::Unsupported(format!(
                    "exporting two different model texts that both define .subckt {name}"
                )));
            }
        }
        texts.push(&def.text);
    }
    Ok((texts.join("\n"), defined))
}

/// SPICE deck for `doc`, without analysis cards. Sheets become `.subckt`
/// definitions; with `flat` every part of every sheet is written on the top
/// level under its path, as in the simulator's results.
pub fn export(doc: &Document, flat: bool) -> Result<Deck> {
    let sch = doc.schematic.flat()?;
    if let Some(c) = crate::boards::parts(&sch).next() {
        return Err(EngineError::Unsupported(format!(
            "exporting {}: a microcontroller board runs a program, which SPICE has no element for",
            crate::boards::describe(c)
        )));
    }
    let wiring = FlatWiring::of(&sch)?;
    let (circuit, blocks) = crate::convert::to_circuit_and_blocks(&sch, &wiring)?;
    let mut note = String::new();
    if !flat && doc.schematic.is_hierarchical() {
        match crate::spice_sheets::deck(doc, &wiring, &|used| model_texts(doc, used))? {
            Outcome::Deck(netlist) => {
                return Ok(Deck {
                    netlist,
                    hierarchical: true,
                });
            }
            Outcome::NotPossible(why) => {
                note = format!("* Sheets are written expanded: {why}\n");
            }
        }
    }
    // Subcircuit blocks stay `X` cards; the model texts they use follow.
    let mut cards = note;
    for b in &blocks {
        cards.push_str(&format!(
            "{} {} {}",
            b.name,
            b.nodes.join(" "),
            b.subcircuit
        ));
        for (k, v) in &b.params {
            cards.push_str(&format!(" {k}={v:e}"));
        }
        cards.push('\n');
    }
    let used = blocks.iter().map(|b| b.subcircuit.as_str()).collect();
    cards.push_str(&model_texts(doc, &used)?.0);
    Ok(Deck {
        netlist: netlist::write_with(&doc.title, &circuit, &cards, &[]),
        hierarchical: false,
    })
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
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '+' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect()
}

/// Shortest exact decimal form of a value (parsed back bit-for-bit).
fn number(v: f64) -> String {
    format!("{v:e}")
}

/// A part value as an engineer writes it (`470`, `4.7k`, `100n`, `2meg`)
/// when that reads back as exactly `v`, else in exponent form.
pub(crate) fn part_value(v: f64) -> String {
    let sci = number(v);
    let Some((mantissa, exp)) = sci.split_once('e') else {
        return sci;
    };
    let Ok(exp) = exp.parse::<i32>() else {
        return sci;
    };
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => ("-", m),
        None => ("", mantissa),
    };
    let e3 = exp.div_euclid(3) * 3;
    let suffix = match e3 {
        12 => "t",
        9 => "g",
        6 => "meg",
        3 => "k",
        0 => "",
        -3 => "m",
        -6 => "u",
        -9 => "n",
        -12 => "p",
        -15 => "f",
        _ => return sci,
    };
    // The shortest digits, with the decimal point moved by 0 to 2 places.
    let mut digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let whole = usize::try_from(exp - e3).unwrap_or(0) + 1;
    while digits.len() < whole {
        digits.push('0');
    }
    let text = match (digits.get(..whole), digits.get(whole..)) {
        (Some(w), Some("")) => format!("{sign}{w}{suffix}"),
        (Some(w), Some(f)) => format!("{sign}{w}.{f}{suffix}"),
        _ => return sci,
    };
    if cc_math::units::parse_si(&text).is_ok_and(|x| x == v) {
        text
    } else {
        sci
    }
}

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

fn sweep_params(a: &cc_spice_core::AcSpec) -> Value {
    json!({
        "sweep": match a.sweep { AcSweep::Dec => "dec", AcSweep::Oct => "oct", AcSweep::Lin => "lin" },
        "points": a.points, "fstart": a.fstart, "fstop": a.fstop
    })
}

/// `.ic` values by the names the schematic gives the nodes.
fn node_ic(ic: &BTreeMap<String, f64>, node: &dyn Fn(&str) -> String) -> Value {
    Value::Object(ic.iter().map(|(n, v)| (node(n), json!(v))).collect())
}

/// The deck's analyses and `.meas` cards as the document's measurement
/// script.
fn measure_script(
    deck: &netlist::Netlist,
    temp: f64,
    node: &dyn Fn(&str) -> String,
    part: &dyn Fn(&str) -> String,
) -> Result<String> {
    let part = |card: &str| part(card).to_ascii_lowercase();
    let mut out = String::new();
    if temp != DEFAULT_TEMP_C {
        out.push_str(&format!(".temp {temp:e}\n"));
    }
    out.push_str(&netlist::analysis_cards(&deck.analyses, node, &part));
    for line in deck.measures.lines() {
        let line = if line.starts_with(".meas") {
            cc_spice_core::measure::rename(line, node, &part)
        } else {
            line.to_owned()
        };
        out.push_str(&line);
        out.push('\n');
    }
    crate::parse_measure_script(&out)?;
    Ok(out)
}

/// The analysis a deck is about: a `.four` says more than the `.tran` it
/// needs, else the first card counts.
fn leading(deck: &netlist::Netlist) -> Option<&Directive> {
    let four = deck
        .analyses
        .iter()
        .find(|d| matches!(d, Directive::Fourier(_)));
    four.or_else(|| deck.analyses.first())
}

/// The engine call for an analysis card, with nodes named by `node` and
/// elements by `part`.
pub(crate) fn suggestion(
    d: &Directive,
    node: &dyn Fn(&str) -> String,
    part: &dyn Fn(&str) -> String,
) -> Value {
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
                    o.insert("ic".into(), node_ic(&t.ic, node));
                }
            }
            json!({ "command": "sim.run_tran", "params": params })
        }
        Directive::Dc(d) => json!({
            "command": "sim.run_dc",
            "params": {
                "source": part(&d.source),
                "start": d.start, "stop": d.stop, "step": d.step
            }
        }),
        Directive::Ac(a) => json!({ "command": "sim.run_ac", "params": sweep_params(a) }),
        Directive::Noise(n) => {
            let mut params = sweep_params(&n.sweep);
            if let Some(o) = params.as_object_mut() {
                o.insert("output".into(), json!(node(&n.output)));
                if let Some(r) = &n.reference {
                    o.insert("reference".into(), json!(node(r)));
                }
                o.insert("input".into(), json!(part(&n.input)));
            }
            json!({ "command": "sim.run_noise", "params": params })
        }
        Directive::Fourier(f) => {
            let part = |card: &str| part(card).to_ascii_lowercase();
            let signals: Vec<String> = f
                .signals
                .iter()
                .map(|s| cc_spice_core::measure::rename(s, node, &part))
                .collect();
            let mut params = json!({ "freq": f.freq, "signals": signals });
            if let Some(o) = params.as_object_mut() {
                if let FourierPeriod::EndingAt(t) = f.period {
                    o.insert("tstop".into(), json!(t));
                }
                if let Some(r) = f.reltol {
                    o.insert("reltol".into(), json!(r));
                }
                if f.uic {
                    o.insert("uic".into(), json!(true));
                }
                if !f.ic.is_empty() {
                    o.insert("ic".into(), node_ic(&f.ic, node));
                }
            }
            json!({ "command": "sim.run_fourier", "params": params })
        }
    }
}

/// Reads the `.include` and `.lib` files of a deck opened from a file:
/// only files inside the deck's folder (or its subfolders), after
/// following links, so a deck cannot reach the rest of the disk.
pub struct FolderFiles {
    root: PathBuf,
}

impl FolderFiles {
    /// Files of the folder `dir` (the deck's folder).
    pub fn new(dir: &Path) -> Result<Self> {
        let root = std::fs::canonicalize(dir)
            .map_err(|e| EngineError::Io(format!("{}: {e}", dir.display())))?;
        Ok(Self { root })
    }

    /// The folder of the deck at `path`.
    pub fn for_deck(path: &str) -> Result<Self> {
        match Path::new(path).parent() {
            Some(d) if !d.as_os_str().is_empty() => Self::new(d),
            _ => Self::new(Path::new(".")),
        }
    }
}

impl Source for FolderFiles {
    fn read(
        &mut self,
        from: Option<&str>,
        path: &str,
    ) -> std::result::Result<(String, String), String> {
        let base = from
            .and_then(|f| Path::new(f).parent())
            .map_or_else(|| self.root.clone(), |d| self.root.join(d));
        let real = std::fs::canonicalize(base.join(path)).map_err(|e| format!("{path}: {e}"))?;
        let inside = real
            .strip_prefix(&self.root)
            .map_err(|_| format!("{path} is outside the deck's folder"))?;
        let name = inside
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let meta = std::fs::metadata(&real).map_err(|e| format!("{name}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{name} is not a file"));
        }
        if meta.len() > netlist::MAX_NETLIST_BYTES as u64 {
            return Err(format!("{name}: file too large"));
        }
        let text = std::fs::read_to_string(&real).map_err(|e| format!("{name}: {e}"))?;
        Ok((name, text))
    }
}

/// `library` with the deck's nominal temperature written on the BSIM
/// cards that give none of their own (each card is one line).
fn with_tnom(library: &str, tnom: f64) -> String {
    let mut out = String::with_capacity(library.len());
    for line in library.lines() {
        out.push_str(line);
        let lower = line.to_ascii_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| c.is_whitespace() || matches!(c, '=' | '(' | ')' | ','))
            .filter(|w| !w.is_empty())
            .collect();
        if tnom != DEFAULT_TEMP_C
            && words.first() == Some(&".model")
            && matches!(words.get(2), Some(&("nmos" | "pmos")))
            && !words.contains(&"tnom")
            && words
                .iter()
                .position(|w| *w == "level")
                .and_then(|i| words.get(i + 1))
                .is_some_and(
                    |l| !matches!(l.parse::<f64>(), Ok(l) if ![8.0, 14.0, 49.0, 54.0].contains(&l)),
                )
        {
            out.push_str(&format!(" tnom={tnom:e}"));
        }
        out.push('\n');
    }
    out
}

/// Builds a document from a SPICE deck. Returns the document and the
/// suggested analysis (first analysis card), if any. `.include` and
/// `.lib` cards are refused (see [`import_with`]).
pub fn import(text: &str) -> Result<(Document, Option<Value>)> {
    import_with(text, &mut NoFiles)
}

/// Like [`import`], reading `.include` and `.lib` files from `files`.
/// What the files define is copied into the document, which then needs
/// them no more.
pub fn import_with(text: &str, files: &mut dyn Source) -> Result<(Document, Option<Value>)> {
    let deck = netlist::parse_with(text, files)?;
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
    let uic_node_ic = match leading(&deck) {
        Some(Directive::Tran(t)) if t.uic && !t.ic.is_empty() => Some(&t.ic),
        Some(Directive::Fourier(f)) if f.uic && !f.ic.is_empty() => Some(&f.ic),
        _ => None,
    };

    // Top-level `X` cards become subcircuit blocks whose definitions
    // carry the deck's whole model library; the flattened devices they
    // expand into are not placed one by one.
    if !deck.instances.is_empty() && deck.circuit.nominal_temperature() != DEFAULT_TEMP_C {
        return Err(EngineError::Unsupported(
            "subcircuits in a deck whose TNOM is not 27 °C".into(),
        ));
    }
    for inst in &deck.instances {
        if !sch.subcircuits.contains_key(&inst.subcircuit) {
            // Only what the block uses, not a whole vendor library.
            let text = netlist::library_for(&deck.library, &inst.subcircuit)?;
            let def = crate::convert::subcircuit_definition(&inst.subcircuit, &text)?;
            sch.define_subcircuit(&inst.subcircuit, def)?;
        }
    }
    // The BSIM models the deck's transistors use travel with them.
    if !deck.bsim_models.is_empty() {
        let used: BTreeSet<&String> = deck.bsim_models.values().collect();
        for m in netlist::mos_models(&with_tnom(
            &deck.library,
            deck.circuit.nominal_temperature(),
        ))? {
            if used.contains(&m.name) {
                let def = MosModelDef {
                    p_channel: m.channel == Channel::P,
                    level: m.level,
                    text: m.text,
                };
                sch.define_mos_model(&m.name, def)?;
            }
        }
    }
    let inside = |name: &str| {
        deck.instances.iter().any(|x| {
            name.strip_prefix(x.name.as_str())
                .is_some_and(|r| r.starts_with('.'))
        })
    };

    // Components, laid out on a grid (8 per row).
    let mut refs: BTreeMap<String, String> = BTreeMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut pins_of_node: BTreeMap<NodeId, Vec<PinRef>> = BTreeMap::new();
    let placed: Vec<&cc_spice_core::Element> =
        c.elements().iter().filter(|e| !inside(&e.name)).collect();
    for (i, inst) in deck.instances.iter().enumerate() {
        let r = unique_ref(&mut taken, &inst.name);
        sch.add_component(
            ComponentKind::Subcircuit,
            Some(&r),
            Some(inst.subcircuit.clone()),
            None,
        )?;
        for (k, v) in &inst.params {
            sch.set_param(&r, k, Some(*v))?;
        }
        let k = placed.len() + i;
        sch.move_component(&r, ((k % 8) as f32 * 10.0, (k / 8) as f32 * 12.0))?;
        let pins = sch
            .subcircuits
            .get(&inst.subcircuit)
            .map(|d| d.pins.clone())
            .unwrap_or_default();
        for (pin, node) in pins.iter().zip(&inst.nodes) {
            let n = c.find_node(node).ok_or_else(|| {
                EngineError::InvalidParams(format!("{}: unknown node {node}", inst.name))
            })?;
            pins_of_node.entry(n).or_default().push(PinRef {
                component: r.clone(),
                pin: pin.clone(),
            });
        }
        refs.insert(inst.name.clone(), r);
    }
    // References first, so that a source controlled by an element placed
    // after it reads that element's reference (`k1.lcoil` → `K1_LCOIL`).
    let element_refs: Vec<String> = placed
        .iter()
        .map(|e| unique_ref(&mut taken, &e.name))
        .collect();
    let ref_of: BTreeMap<&str, &str> = placed
        .iter()
        .zip(&element_refs)
        .map(|(e, r)| (e.name.as_str(), r.as_str()))
        .collect();
    let by_ref = |name: &str| {
        ref_of
            .get(name)
            .map_or_else(|| name.to_owned(), |r| r.to_ascii_lowercase())
    };
    // Behavioural parts whose expression is written once the nets have
    // their names.
    let mut expressions: Vec<(String, &ElementKind)> = Vec::new();
    for (i, (e, r)) in placed.into_iter().zip(element_refs.clone()).enumerate() {
        let (kind, value, source) = match &e.kind {
            ElementKind::Resistor { ohms } => {
                (ComponentKind::Resistor, Some(part_value(*ohms)), None)
            }
            ElementKind::Capacitor { farads } => {
                (ComponentKind::Capacitor, Some(part_value(*farads)), None)
            }
            ElementKind::Inductor { henries } => {
                (ComponentKind::Inductor, Some(part_value(*henries)), None)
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
            // A bulk of its own needs the four-pin part.
            ElementKind::Mosfet { model, bulk, .. } if *bulk != e.nodes.1 => match model.channel {
                Channel::N => (ComponentKind::Nmos4, None, None),
                Channel::P => (ComponentKind::Pmos4, None, None),
            },
            ElementKind::Mosfet { model, .. } => match model.channel {
                Channel::N => (ComponentKind::Nmos, None, None),
                Channel::P => (ComponentKind::Pmos, None, None),
            },
            ElementKind::Bsim3 { bulk, .. } | ElementKind::Bsim4 { bulk, .. } => {
                let p_channel = e.kind.mos_channel() == Some(Channel::P);
                let kind = match (p_channel, *bulk != e.nodes.1) {
                    (false, true) => ComponentKind::Nmos4,
                    (true, true) => ComponentKind::Pmos4,
                    (false, false) => ComponentKind::Nmos,
                    (true, false) => ComponentKind::Pmos,
                };
                (kind, deck.bsim_models.get(&e.name).cloned(), None)
            }
            ElementKind::Vcvs { gain, .. } => (ComponentKind::Vcvs, Some(part_value(*gain)), None),
            ElementKind::Vccs { gm, .. } => (ComponentKind::Vccs, Some(part_value(*gm)), None),
            // F/H sources and B/POLY sources become behavioural parts whose
            // expression reads the controlling current by name.
            ElementKind::Cccs { gain, ctrl } => (
                ComponentKind::BehaviouralCurrent,
                Some(format!("{}*i({})", number(*gain), by_ref(ctrl))),
                None,
            ),
            ElementKind::Ccvs { r, ctrl } => (
                ComponentKind::BehaviouralVoltage,
                Some(format!("{}*i({})", number(*r), by_ref(ctrl))),
                None,
            ),
            ElementKind::Behavioural { current, .. } => {
                let text = cc_spice_core::netlist::behavioural_text(c, &e.kind).unwrap_or_default();
                expressions.push((r.clone(), &e.kind));
                if text.len() > cc_doc::schematic::MAX_EXPRESSION_LEN {
                    return Err(EngineError::Unsupported(format!(
                        "a behavioural expression longer than {} characters in the schematic ({})",
                        cc_doc::schematic::MAX_EXPRESSION_LEN,
                        e.name
                    )));
                }
                let kind = if *current {
                    ComponentKind::BehaviouralCurrent
                } else {
                    ComponentKind::BehaviouralVoltage
                };
                (kind, Some(text), None)
            }
            // `S` cards become voltage-controlled switch parts.
            ElementKind::Switch {
                control: cc_spice_core::SwitchControl::Voltage(..),
                ..
            } => (ComponentKind::Vswitch, None, None),
            ElementKind::Switch { .. } => {
                return Err(EngineError::Unsupported(format!(
                    "a current-controlled switch (W card {}) in the schematic",
                    e.name
                )));
            }
            ElementKind::Fuse { .. }
            | ElementKind::Bsim4Access { .. }
            | ElementKind::Bsim4Junction { .. } => {
                return Err(EngineError::Unsupported(format!(
                    "element {} in a SPICE deck",
                    e.name
                )));
            }
        };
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
                    ("kf", model.kf, d.kf),
                    ("af", model.af, d.af),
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
            ElementKind::Bsim3 { geometry, .. } => {
                let (part, d) = (mos_geometry(kind), Bsim3Geometry::DEFAULT);
                for (key, v, default) in [
                    ("w", geometry.w, part.w),
                    ("l", geometry.l, part.l),
                    ("ad", geometry.ad, d.ad),
                    ("as", geometry.as_, d.as_),
                    ("pd", geometry.pd, d.pd),
                    ("ps", geometry.ps, d.ps),
                    ("nrd", geometry.nrd, d.nrd),
                    ("nrs", geometry.nrs, d.nrs),
                    ("m", geometry.m, d.m),
                ] {
                    sch.set_param(&r, key, (v != default).then_some(v))?;
                }
            }
            ElementKind::Bsim4 { geometry, .. } => {
                for key in cc_doc::schematic::BSIM4_SIZE_PARAMS {
                    sch.set_param(&r, key, geometry.stated(key))?;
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
            ElementKind::Switch { model, on, .. } => {
                let d = cc_spice_core::SwitchModel::DEFAULT;
                for (key, v, default) in [
                    ("vt", model.vt, d.vt),
                    ("vh", model.vh, d.vh),
                    ("ron", model.ron, d.ron),
                    ("roff", model.roff, d.roff),
                ] {
                    sch.set_param(&r, key, (v != default).then_some(v))?;
                }
                sch.set_param(&r, "on", on.then_some(1.0))?;
            }
            _ => {}
        }
        let mut terminals = match &e.kind {
            ElementKind::Bjt { base, .. } => vec![("C", e.nodes.0), ("B", *base), ("E", e.nodes.1)],
            ElementKind::Mosfet { gate, bulk, .. }
            | ElementKind::Bsim3 { gate, bulk, .. }
            | ElementKind::Bsim4 { gate, bulk, .. }
                if *bulk != e.nodes.1 =>
            {
                vec![
                    ("D", e.nodes.0),
                    ("G", *gate),
                    ("S", e.nodes.1),
                    ("B", *bulk),
                ]
            }
            ElementKind::Mosfet { gate, .. }
            | ElementKind::Bsim3 { gate, .. }
            | ElementKind::Bsim4 { gate, .. } => {
                vec![("D", e.nodes.0), ("G", *gate), ("S", e.nodes.1)]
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
        let rows = (sch.components.len()).div_ceil(8) as f32;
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

    // A net of one pin has no wire to carry its name: where an expression
    // reads it (the inside of a sheet brought out, see `spice_sheets`), a
    // net label does.
    let read: BTreeSet<NodeId> = c
        .elements()
        .iter()
        .filter_map(|e| match &e.kind {
            ElementKind::Behavioural { inputs, .. } => Some(inputs),
            _ => None,
        })
        .flatten()
        .filter_map(|q| match q {
            Quantity::Voltage(a, b) => Some([*a, *b]),
            Quantity::Current(_) => None,
        })
        .flatten()
        .collect();
    let rows = (sch.components.len()).div_ceil(8) as f32;
    let mut labels = 0_u16;
    for (node, pins) in &mut pins_of_node {
        let name = c.node_name(*node).map(ident).unwrap_or_default();
        if pins.len() != 1
            || !read.contains(node)
            || !cc_doc::schematic::valid_net_name(&name)
            || cc_doc::schematic::is_ground_name(&name)
        {
            continue;
        }
        let r = unique_ref(&mut taken, &format!("LBL{}", labels + 1));
        sch.add_component(ComponentKind::NetLabel, Some(&r), Some(name), None)?;
        let row = rows + 1.0 + f32::from(labels / 8);
        sch.move_component(&r, (f32::from(labels % 8) * 12.0, row * 12.0))?;
        labels = labels.saturating_add(1).min(u16::MAX - 1);
        pins.push(PinRef {
            component: r,
            pin: "1".to_owned(),
        });
    }

    // Wires: every pin of a node to the node's first pin, labelled with the
    // node name when it is a valid label. Equal labels join nets, so a
    // name two nodes would share after the clean-up (or a ground name)
    // is left out and the net gets an automatic name.
    let mut labelled: BTreeSet<String> = BTreeSet::new();
    for (node, pins) in &pins_of_node {
        let label = (*node != NodeId::GROUND)
            .then(|| c.node_name(*node).map(ident))
            .flatten()
            .filter(|l| {
                cc_doc::schematic::valid_net_name(l)
                    && !cc_doc::schematic::is_ground_name(l)
                    && labelled.insert(l.to_ascii_lowercase())
            });
        let mut it = pins.iter();
        let Some(first) = it.next() else { continue };
        for (k, p) in it.enumerate() {
            let net = if k == 0 { label.clone() } else { None };
            sch.connect(first.clone(), p.clone(), net)?;
        }
    }
    // Expressions read nets by the names the schematic gave them.
    let nets = sch.nets();
    let net_of = |id: NodeId| {
        let first = pins_of_node.get(&id).and_then(|p| p.first());
        match first.and_then(|p| nets.iter().find(|n| n.pins.contains(p))) {
            Some(net) if id != NodeId::GROUND => net.name.clone(),
            _ => c.node_name(id).unwrap_or("0").to_owned(),
        }
    };
    let mut texts = Vec::new();
    for (r, kind) in expressions {
        let text = netlist::behavioural_text_with(kind, &net_of, &by_ref).unwrap_or_default();
        if text.len() > cc_doc::schematic::MAX_EXPRESSION_LEN {
            return Err(EngineError::Unsupported(format!(
                "a behavioural expression longer than {} characters in the schematic ({r})",
                cc_doc::schematic::MAX_EXPRESSION_LEN
            )));
        }
        texts.push((r, text));
    }
    for (r, text) in texts {
        if let Some(part) = sch.components.get_mut(&r) {
            part.value = Some(text);
        }
    }
    sch.validate()?;
    let temp = deck.circuit.temperature();
    let part = |card: &str| refs.get(card).cloned().unwrap_or_else(|| card.to_owned());
    if !deck.measures.is_empty() {
        let node = |name: &str| match c.find_node(name) {
            Some(id) => net_of(id).to_ascii_lowercase(),
            None => name.to_owned(),
        };
        doc.measure_script = measure_script(&deck, temp, &node, &part)?;
        return Ok((doc, Some(json!({ "command": "sim.measure", "params": {} }))));
    }
    let suggested = leading(&deck).map(|d| {
        let mut s = suggestion(d, &ident, &part);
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
