//! SPICE decks that keep the sheets (D53): the deck, read back, is the
//! circuit that is simulated, element by element and node by node.

use crate::{Registry, Session, spice_io};
use cc_doc::{ComponentKind, Document, PinRef, Schematic};
use cc_spice_core::netlist::{self, Netlist, card_name};
use cc_spice_core::{Circuit, Element, ElementKind, NodeId, Quantity, SwitchControl};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn call(s: &mut Session, id: &str, p: Value) -> Value {
    Registry::builtin()
        .call(s, id, &p)
        .unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn example(name: &str) -> Session {
    let mut s = Session::new();
    call(&mut s, "document.load_example", json!({ "name": name }));
    s
}

fn deck(s: &mut Session) -> String {
    let out = call(s, "document.export_spice", json!({}));
    assert_eq!(
        out["hierarchical"],
        json!(s.doc.schematic.is_hierarchical()),
        "{out}"
    );
    out["netlist"].as_str().unwrap().to_owned()
}

/// Elements of the simulated circuit by the name the deck gives them:
/// `sh1.r1` → `xsh1.r1`, `sh1.led1` → `xsh1.dled1`.
fn expected_names<'a>(sch: &Schematic, c: &'a Circuit) -> BTreeMap<String, &'a Element> {
    let blocks: Vec<String> = sch
        .levels(usize::MAX)
        .unwrap()
        .iter()
        .skip(1)
        .map(|l| l.path.to_ascii_lowercase())
        .collect();
    let subcircuits: Vec<String> = sch
        .flat()
        .unwrap()
        .components
        .values()
        .filter(|c| c.kind == ComponentKind::Subcircuit)
        .map(|c| c.reference.to_ascii_lowercase())
        .collect();
    let x = |r: &str| {
        if r.starts_with('x') {
            r.to_owned()
        } else {
            format!("x{r}")
        }
    };
    c.elements()
        .iter()
        .map(|e| {
            let mut path = String::new();
            let mut rest = e.name.as_str();
            let mut full = String::new();
            let mut in_text = false;
            while let Some((first, more)) = rest.split_once('.') {
                let at = format!("{full}{first}");
                if blocks.contains(&at) || subcircuits.contains(&at) {
                    path.push_str(&x(first));
                    path.push('.');
                    in_text = subcircuits.contains(&at);
                    full = format!("{at}.");
                    rest = more;
                    if in_text {
                        break;
                    }
                } else {
                    break;
                }
            }
            let local = if in_text {
                rest.to_owned()
            } else {
                let read = match &e.kind {
                    ElementKind::Cccs { ctrl, .. } | ElementKind::Ccvs { ctrl, .. } => {
                        c.element(ctrl)
                    }
                    _ => None,
                };
                match read.map(|r| &r.kind) {
                    None | Some(ElementKind::VoltageSource { .. }) => card_name(rest, &e.kind),
                    Some(_) => format!("b{rest}"),
                }
            };
            // `r.x1.r1` is read back as `x1.r1`.
            let local = match local.split_once('.') {
                Some((l, r)) if l.len() == 1 && r.starts_with('x') => r.to_owned(),
                _ => local,
            };
            (format!("{path}{local}"), e)
        })
        .collect()
}

/// What a behavioural source reads, senses seen through.
enum Reads {
    Volts(NodeId),
    Amps(String),
}

/// Checks that the deck is the same circuit as `doc`; returns it.
fn same_circuit(doc: &Document, text: &str) -> Netlist {
    let want = crate::convert::to_circuit(doc).unwrap();
    let got = netlist::parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let names = expected_names(&doc.schematic, &want);
    // The sources that bring a current or an inside node out.
    let mut senses: BTreeMap<NodeId, Reads> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut pairs = Vec::new();
    for e in got.circuit.elements() {
        if let Some(w) = names.get(&e.name) {
            seen.insert(e.name.clone());
            pairs.push((e, *w));
            continue;
        }
        let local = e.name.rsplit('.').next().unwrap();
        match &e.kind {
            ElementKind::Behavioural { inputs, .. }
                if e.name.contains("b_i_") && inputs.len() == 1 =>
            {
                let Quantity::Current(c) = &inputs[0] else {
                    panic!("{local}: {text}");
                };
                senses.insert(e.nodes.0, Reads::Amps(c.clone()));
            }
            ElementKind::Vcvs { gain, ctrl } if e.name.contains("e_") && *gain == 1.0 => {
                assert_eq!(ctrl.1, NodeId::GROUND, "{}\n{text}", e.name);
                senses.insert(e.nodes.0, Reads::Volts(ctrl.0));
            }
            _ => panic!("unexpected element {}\n{text}", e.name),
        }
    }
    let missing: Vec<&String> = names.keys().filter(|n| !seen.contains(*n)).collect();
    assert!(missing.is_empty(), "missing {missing:?}\n{text}");

    // Nodes: a one-to-one map found from the elements' ends.
    let mut there: BTreeMap<NodeId, NodeId> = BTreeMap::from([(NodeId::GROUND, NodeId::GROUND)]);
    let mut back = there.clone();
    let mut same = |g: NodeId, w: NodeId, what: &str| {
        let name = |c: &Circuit, n| c.node_name(n).unwrap().to_owned();
        let (a, b) = (*there.entry(g).or_insert(w), *back.entry(w).or_insert(g));
        assert!(
            a == w && b == g,
            "{what}: node {} of the deck, {} of the circuit\n{text}",
            name(&got.circuit, g),
            name(&want, w)
        );
    };
    let deck_name: BTreeMap<&str, &str> = names
        .iter()
        .map(|(d, e)| (e.name.as_str(), d.as_str()))
        .collect();
    let amps = |g: &str, w: &str, what: &str| {
        assert_eq!(deck_name.get(w).copied(), Some(g), "{what}\n{text}");
    };
    let mut sources = Vec::new();
    for (g, w) in pairs {
        same(g.nodes.0, w.nodes.0, &g.name);
        same(g.nodes.1, w.nodes.1, &g.name);
        assert_eq!((g.ic, g.tc, g.ac.is_some()), (w.ic, w.tc, w.ac.is_some()));
        match (&g.kind, &w.kind) {
            (ElementKind::Behavioural { .. }, ElementKind::Behavioural { .. }) => {
                sources.push((g, w));
            }
            (
                ElementKind::Behavioural { inputs, .. },
                ElementKind::Cccs { ctrl, .. } | ElementKind::Ccvs { ctrl, .. },
            ) => match inputs.as_slice() {
                [Quantity::Current(c)] => amps(c, ctrl, &g.name),
                other => panic!("{}: {other:?}", g.name),
            },
            (a, b) => {
                assert_eq!(
                    std::mem::discriminant(a),
                    std::mem::discriminant(b),
                    "{}",
                    g.name
                );
                if let (Some(a), Some(b)) = (a.ctrl_nodes(), b.ctrl_nodes()) {
                    same(a.0, b.0, &g.name);
                    same(a.1, b.1, &g.name);
                }
                match (a, b) {
                    (ElementKind::Resistor { ohms: a }, ElementKind::Resistor { ohms: b })
                    | (
                        ElementKind::Capacitor { farads: a },
                        ElementKind::Capacitor { farads: b },
                    )
                    | (
                        ElementKind::Inductor { henries: a },
                        ElementKind::Inductor { henries: b },
                    ) => {
                        assert!(a == b, "{}: {a} {b}\n{text}", g.name);
                    }
                    (
                        ElementKind::VoltageSource { wave: a },
                        ElementKind::VoltageSource { wave: b },
                    )
                    | (
                        ElementKind::CurrentSource { wave: a },
                        ElementKind::CurrentSource { wave: b },
                    ) => assert_eq!(a, b, "{}\n{text}", g.name),
                    (ElementKind::Diode { model: a }, ElementKind::Diode { model: b }) => {
                        assert_eq!(a, b, "{}", g.name);
                    }
                    (
                        ElementKind::Switch { control: a, .. },
                        ElementKind::Switch { control: b, .. },
                    ) => {
                        if let (SwitchControl::Voltage(a, b), SwitchControl::Voltage(c, d)) = (a, b)
                        {
                            same(*a, *c, &g.name);
                            same(*b, *d, &g.name);
                        }
                    }
                    (
                        ElementKind::Mosfet {
                            gate: a, bulk: b, ..
                        }
                        | ElementKind::Bsim3 {
                            gate: a, bulk: b, ..
                        },
                        ElementKind::Mosfet {
                            gate: c, bulk: d, ..
                        }
                        | ElementKind::Bsim3 {
                            gate: c, bulk: d, ..
                        },
                    ) => {
                        same(*a, *c, &g.name);
                        same(*b, *d, &g.name);
                    }
                    _ => {}
                }
            }
        }
    }
    // Expressions, in the circuit's names. `?` is a node nothing is on.
    let known = |n: &NodeId| there.get(n).and_then(|w| want.node_name(*w)).unwrap_or("?");
    let amps = |c: &str| names.get(c).map_or("?", |e| e.name.as_str()).to_owned();
    for (g, w) in sources {
        let node = |n: NodeId| match senses.get(&n) {
            Some(Reads::Amps(c)) => format!("<i({})>", amps(c)),
            Some(Reads::Volts(a)) => known(a).to_owned(),
            None => known(&n).to_owned(),
        };
        let read = netlist::behavioural_text_with(&g.kind, &node, &amps).unwrap();
        let read = read.replace("v(<", "").replace(">)", "");
        let node = |n: NodeId| match back.get(&n) {
            Some(_) => want.node_name(n).unwrap().to_owned(),
            None => "?".to_owned(),
        };
        let wanted = netlist::behavioural_text_with(&w.kind, &node, &str::to_owned).unwrap();
        assert_eq!(read, wanted, "{}\n{text}", g.name);
    }
    got
}

/// Definitions of a deck: `.subckt` lines without their continuations.
fn heads(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with(".subckt")).collect()
}

#[test]
fn examples_with_sheets_keep_them() {
    for name in ["sheet_filter", "filter_bank"] {
        let mut s = example(name);
        let text = deck(&mut s);
        let n = same_circuit(&s.doc, &text);
        assert_eq!(heads(&text).len(), 1, "{text}");
        assert!(n.instances.len() >= 2, "{text}");
    }
    // One drawing, one definition; what differs is a parameter, whose
    // default is what the sheet says.
    let text = deck(&mut example("filter_bank"));
    assert!(
        text.contains(".subckt band in out params: c1=1e-8 c2=1e-8\n"),
        "{text}"
    );
    assert!(
        text.contains("\nxsh1 in low band c1=1e-7 c2=1e-7\n"),
        "{text}"
    );
    assert!(text.contains("\nxsh2 in mid band\n"), "{text}");
    assert!(text.contains("* Sheet band: SH1, SH2, SH3\n"), "{text}");
    // The flat deck has the simulator's names.
    let mut s = example("filter_bank");
    let out = call(&mut s, "document.export_spice", json!({ "flat": true }));
    let flat = out["netlist"].as_str().unwrap();
    assert_eq!(out["hierarchical"], false);
    assert!(
        flat.contains("\nrsh2.r1 ") && !flat.contains(".subckt"),
        "{flat}"
    );
}

/// A deck with sheets comes back with the same voltages: its `.subckt`s
/// as blocks, and the nets that only bring something out of them.
#[test]
fn decks_with_sheets_can_be_imported() {
    let mut designs = vec![("cells", cells())];
    designs.extend(["sheet_filter", "filter_bank"].map(|n| (n, example(n))));
    for (name, mut s) in designs {
        let before = call(&mut s, "sim.run_op", json!({}))["node_voltages"].clone();
        let text = deck(&mut s);
        call(&mut s, "document.import_spice", json!({ "netlist": text }));
        let after = call(&mut s, "sim.run_op", json!({}))["node_voltages"].clone();
        let mut met = 0;
        for (net, v) in before.as_object().unwrap() {
            if let Some(w) = after.get(net) {
                let (v, w) = (v.as_f64().unwrap(), w.as_f64().unwrap());
                assert!((v - w).abs() < 1e-9, "{name} {net}: {v} {w}\n{text}");
                met += 1;
            }
        }
        assert!(met >= 3, "{name}: {before} {after}");
    }
}

#[test]
fn a_deck_goes_to_a_file_in_either_form() {
    let path = std::env::temp_dir().join(format!("cc-sheets-{}.cir", std::process::id()));
    let at = path.to_str().unwrap();
    let mut s = example("filter_bank");
    for flat in [false, true] {
        let p = json!({ "flat": flat, "path": at });
        let out = call(&mut s, "document.export_spice", p);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(out["netlist"], json!(text));
        assert_eq!(text.contains(".subckt"), !flat);
    }
    std::fs::remove_file(&path).unwrap();
}

fn add(s: &mut Session, sheet: &str, parts: &[(&str, &str, &str)]) {
    for (kind, r, value) in parts {
        let mut p = json!({ "kind": kind, "ref": r, "sheet": sheet });
        if !value.is_empty() {
            p["value"] = json!(value);
        }
        call(s, "schematic.add_component", p);
    }
}

fn wire(s: &mut Session, sheet: &str, wires: &[(&str, &str)]) {
    for (a, b) in wires {
        let p = json!({ "a": a, "b": b, "sheet": sheet });
        call(s, "schematic.connect", p);
    }
}

fn set(s: &mut Session, r: &str, value: &str) {
    let p = json!({ "ref": r, "value": value });
    call(s, "schematic.set_value", p);
}

/// Two levels of sheets with everything that crosses an edge: pins, a bus,
/// a supply, a net from the top sheet, a net and a current from below.
fn cells() -> Session {
    let mut s = Session::new();
    call(&mut s, "document.new", json!({ "title": "cells" }));
    let sheets = [
        json!({ "name": "cell", "left": ["IN"], "right": ["OUT"] }),
        json!({ "name": "pair", "left": ["A"], "right": ["D[0..1]"] }),
    ];
    for p in sheets {
        call(&mut s, "schematic.add_sheet", p);
    }
    add(
        &mut s,
        "cell",
        &[
            ("resistor", "R1", "1k"),
            ("resistor", "R2", "10k"),
            ("resistor", "R3", "2.2k"),
            ("resistor", "R4", "1k"),
            ("voltage_source", "V2", "0"),
            ("net_label", "L1", "MID"),
            ("power_port", "P1", "VCC"),
            ("behavioural_voltage", "B1", "v(mid) + v(ref)/2"),
            ("ground", "G1", ""),
        ],
    );
    wire(
        &mut s,
        "cell",
        &[
            ("PORT1.1", "R1.1"),
            ("R1.2", "L1.1"),
            ("R2.1", "L1.1"),
            ("R2.2", "P1.1"),
            ("R3.1", "L1.1"),
            ("R3.2", "V2.1"),
            ("V2.2", "G1.1"),
            ("B1.1", "R4.1"),
            ("B1.2", "G1.1"),
            ("R4.2", "PORT2.1"),
        ],
    );
    add(
        &mut s,
        "pair",
        &[
            ("sheet", "SH1", "cell"),
            ("sheet", "SH2", "cell"),
            ("bus", "BUS1", "D[0..1]"),
            ("bus_entry", "E0", "D0"),
            ("bus_entry", "E1", "D1"),
        ],
    );
    wire(
        &mut s,
        "pair",
        &[
            ("PORT1.1", "SH1.IN"),
            ("PORT1.1", "SH2.IN"),
            ("SH1.OUT", "E0.1"),
            ("SH2.OUT", "E1.1"),
            ("BUS1.2", "PORT2.1"),
        ],
    );
    add(
        &mut s,
        "",
        &[
            ("voltage_source", "V1", "3"),
            ("voltage_source", "V3", "5"),
            ("power_port", "P1", "VCC"),
            ("net_label", "L1", "REF"),
            ("net_label", "L2", "SUM"),
            ("sheet", "SH1", "pair"),
            ("sheet", "SH2", "pair"),
            ("bus", "Q1", "Q[0..1]"),
            ("bus", "Q2", "Q[2..3]"),
            ("bus_entry", "E0", "Q0"),
            ("bus_entry", "E1", "Q1"),
            ("bus_entry", "E2", "Q2"),
            ("bus_entry", "E3", "Q3"),
            ("resistor", "R7", "10k"),
            ("resistor", "R8", "22k"),
            ("resistor", "R1", "4.7k"),
            ("resistor", "R2", "4.7k"),
            ("resistor", "R3", "1k"),
            ("resistor", "R5", "3.3k"),
            ("resistor", "R6", "3.3k"),
            (
                "behavioural_voltage",
                "B1",
                "v(sh1.sh2.mid) + 1000*i(sh2.sh1.v2)",
            ),
            ("ground", "G1", ""),
        ],
    );
    wire(
        &mut s,
        "",
        &[
            ("V1.1", "SH1.A"),
            ("V1.2", "G1.1"),
            ("V3.1", "P1.1"),
            ("V3.2", "G1.1"),
            ("R5.1", "P1.1"),
            ("R5.2", "L1.1"),
            ("R6.1", "L1.1"),
            ("R6.2", "G1.1"),
            ("SH1.D[0..1]", "Q1.1"),
            ("SH2.D[0..1]", "Q2.1"),
            ("E0.1", "SH2.A"),
            ("E0.1", "R1.1"),
            ("R1.2", "G1.1"),
            ("E3.1", "R2.1"),
            ("R2.2", "G1.1"),
            ("E1.1", "R7.1"),
            ("R7.2", "G1.1"),
            ("E2.1", "R8.1"),
            ("R8.2", "G1.1"),
            ("B1.1", "L2.1"),
            ("B1.2", "G1.1"),
            ("R3.1", "L2.1"),
            ("R3.2", "G1.1"),
        ],
    );
    set(&mut s, "SH1.SH2.R1", "1.5k");
    set(&mut s, "SH2.SH1.R1", "2k");
    set(&mut s, "SH2.SH1.R3", "820");
    s
}

/// The decks `scripts/regen-spice-goldens.sh` ran through ngspice are the
/// ones the program writes.
#[test]
fn golden_decks_are_the_exported_ones() {
    for (name, mut s) in [
        ("sheets_deck_op", cells()),
        ("sheets_deck_ac", example("filter_bank")),
    ] {
        let path = format!(
            "{}/../spice-core/tests/golden/{name}.cir",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = deck(&mut s);
        same_circuit(&s.doc, &text);
        let golden = std::fs::read_to_string(&path).unwrap_or_default();
        let golden: String = golden
            .lines()
            .filter(|l| !["* golden", ".op", ".ac"].iter().any(|k| l.starts_with(k)))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(golden == text, "{path} should be\n{text}");
    }
}

/// A sheet `one` with pins IN and OUT, `parts` between them and ground, and
/// `places` blocks of it from V1 to a load each.
fn places(parts: &[(&str, &str, &str)], wires: &[(&str, &str)], places: usize) -> Session {
    let mut s = Session::new();
    call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "one", "left": ["IN"], "right": ["OUT"] }),
    );
    add(&mut s, "one", parts);
    add(&mut s, "one", &[("ground", "G1", "")]);
    wire(&mut s, "one", wires);
    add(
        &mut s,
        "",
        &[("voltage_source", "V1", "2"), ("ground", "G1", "")],
    );
    wire(&mut s, "", &[("V1.2", "G1.1")]);
    for k in 1..=places {
        let (sh, r) = (format!("SH{k}"), format!("RL{k}"));
        add(&mut s, "", &[("sheet", &sh, "one"), ("resistor", &r, "1k")]);
        let wires = [
            ("V1.1".to_owned(), format!("{sh}.IN")),
            (format!("{sh}.OUT"), format!("{r}.1")),
            (format!("{r}.2"), "G1.1".to_owned()),
        ];
        for (a, b) in &wires {
            wire(&mut s, "", &[(a, b)]);
        }
    }
    s
}

#[test]
fn what_is_no_plain_value_makes_a_definition_of_its_own() {
    let mut s = places(
        &[("resistor", "R1", "1k"), ("voltage_source", "V2", "1")],
        &[
            ("PORT1.1", "R1.1"),
            ("R1.2", "V2.1"),
            ("V2.2", "PORT2.1"),
            ("R1.2", "G1.1"),
        ],
        4,
    );
    set(&mut s, "SH2.V2", "3");
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH3.V2", "source": { "type": "sine", "offset": 0.0, "amplitude": 1.0, "freq": 50.0, "delay": 0.0, "damping": 0.0 } }),
    );
    let text = deck(&mut s);
    same_circuit(&s.doc, &text);
    assert_eq!(
        heads(&text),
        [".subckt one in out params: v2=1e0", ".subckt one_2 in out"],
        "{text}"
    );
    assert!(text.contains("* Sheet one: SH1, SH2, SH4\n"), "{text}");
    assert!(
        text.contains("\nxsh2 sh1_in sh2_out one v2=3e0\n"),
        "{text}"
    );
    assert!(text.contains("\nxsh3 sh1_in sh3_out one_2\n"), "{text}");
}

#[test]
fn names_that_would_meet_are_kept_apart() {
    // A sheet called like a model in use, a block like a subcircuit's card,
    // parts whose names meet once SPICE's letter is there, and a parameter
    // called like a function.
    let mut s = places(
        &[
            ("led", "LED1", ""),
            ("diode", "DLED1", ""),
            ("resistor", "R", "1k"),
            ("resistor", "R_", "1k"),
        ],
        &[
            ("PORT1.1", "R.1"),
            ("R.2", "LED1.1"),
            ("LED1.2", "PORT2.1"),
            ("PORT1.1", "R_.1"),
            ("R_.2", "DLED1.1"),
            ("DLED1.2", "PORT2.1"),
        ],
        2,
    );
    set(&mut s, "SH1.R", "2k");
    let model = ".subckt one p q\nr1 p mid 1k\nr2 mid q 1k\nvm q 0 0\n.ends\n";
    call(
        &mut s,
        "schematic.define_subcircuit",
        json!({ "text": model }),
    );
    add(
        &mut s,
        "",
        &[
            ("subcircuit", "XSH1", "one"),
            ("subcircuit", "U1", "one"),
            ("behavioural_voltage", "B1", "v(u1.mid) + i(u1.vm)"),
            ("resistor", "R9", "1k"),
        ],
    );
    wire(
        &mut s,
        "",
        &[
            ("V1.1", "XSH1.p"),
            ("V1.1", "U1.p"),
            ("B1.1", "R9.1"),
            ("B1.2", "G1.1"),
            ("R9.2", "G1.1"),
        ],
    );
    let text = deck(&mut s);
    let n = netlist::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert!(text.contains("\nxsh1 sh1_in xsh1.q one\n"), "{text}");
    assert!(
        text.contains("\nxsh1_2 sh1_in sh1_out one_2 p_r=2e3\n"),
        "{text}"
    );
    assert!(
        text.contains("\ndled1 ") && text.contains("\ndled1_2 "),
        "{text}"
    );
    // Both decks give the simulator's result.
    call(&mut s, "sim.run_op", json!({}));
    let want = s.last_op.clone().unwrap().node_voltages;
    let flat = spice_io::export(&s.doc, true).unwrap().netlist;
    let flat = netlist::parse(&flat).unwrap_or_else(|e| panic!("{e}\n{flat}"));
    for c in [&n.circuit, &flat.circuit] {
        let got = cc_spice_core::run_op(c).unwrap().node_voltages;
        for net in ["sh2.out", "n1"] {
            let there = got.get(net).or_else(|| got.get(&net.replace('.', "_")));
            let (a, b) = (there.unwrap(), want[net]);
            assert!((a - b).abs() < 1e-9, "{net}: {a} {b}");
        }
    }
}

#[test]
fn many_differing_values_make_definitions_not_parameters() {
    let names: Vec<String> = (0..120).map(|k| format!("R{k}")).collect();
    let parts: Vec<(&str, &str, &str)> = names
        .iter()
        .map(|n| ("resistor", n.as_str(), "1k"))
        .collect();
    let ends: Vec<(String, String)> = names
        .iter()
        .map(|n| (format!("{n}.1"), format!("{n}.2")))
        .collect();
    let mut wires: Vec<(&str, &str)> = Vec::new();
    for (a, b) in &ends {
        wires.push(("PORT1.1", a));
        wires.push(("PORT2.1", b));
    }
    let mut s = places(&parts, &wires, 3);
    for n in &names {
        s.doc
            .schematic
            .edit_part::<(), cc_doc::DocError>(&format!("SH2.{n}"), |sch, r| {
                sch.components.get_mut(r).unwrap().value = Some("2k".into());
                Ok(())
            })
            .unwrap();
    }
    let text = deck(&mut s);
    same_circuit(&s.doc, &text);
    assert_eq!(heads(&text), [".subckt one in out", ".subckt one_2 in out"]);
    assert!(text.contains("* Sheet one: SH1, SH3\n"), "{text}");
}

#[test]
fn foundry_models_are_written_once_and_pins_have_a_limit() {
    let mut s = places(
        &[("nmos", "M1", ""), ("resistor", "R1", "1k")],
        &[
            ("PORT1.1", "M1.G"),
            ("PORT1.1", "R1.1"),
            ("R1.2", "M1.D"),
            ("M1.S", "PORT2.1"),
        ],
        2,
    );
    call(
        &mut s,
        "schematic.define_mosfet_model",
        json!({ "text": ".model nch NMOS(LEVEL=8 VERSION=3.3 VTH0=0.5)" }),
    );
    let p = json!({ "ref": "M1", "sheet": "one", "value": "nch" });
    call(&mut s, "schematic.set_value", p);
    set(&mut s, "SH2.R1", "2k");
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH2.M1", "params": { "w": 5e-6 } }),
    );
    let text = deck(&mut s);
    same_circuit(&s.doc, &text);
    assert_eq!(text.matches(".model").count(), 1, "{text}");
    assert_eq!(text.matches("bsim_1").count(), 3, "{text}");
    let mut t = Session::new();
    call(&mut t, "document.import_spice", json!({ "netlist": text }));
    call(&mut s, "sim.run_op", json!({}));
    call(&mut t, "sim.run_op", json!({}));
    let v = |s: &Session, n: &str| s.last_op.as_ref().unwrap().node_voltages[n];
    assert!((v(&s, "sh2.out") - v(&t, "sh2_out")).abs() < 1e-12);

    // More lines than a subcircuit may have ports: written expanded.
    let port = |k: u32| json!(format!("B{k}[0..99]"));
    call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "wide", "left": [port(1), port(2), port(3)], "right": [] }),
    );
    add(&mut s, "", &[("sheet", "SH9", "wide")]);
    let out = call(&mut s, "document.export_spice", json!({}));
    assert_eq!(out["hierarchical"], false);
    let text = out["netlist"].as_str().unwrap();
    assert!(
        text.contains("* Sheets are written expanded: sheet wide has more than 256 pins"),
        "{text}"
    );
    netlist::parse(text).unwrap();
}

/// Numbers that look random and are the same every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }

    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}

fn pin(p: &str) -> PinRef {
    PinRef::parse(p).unwrap()
}

/// Fills a sheet with parts on a few nets: each net has two resistors to
/// ground, so that every pin has company.
fn draw(d: &mut Dice, sch: &mut Schematic, sheets: &[String], top: bool) {
    let nets = 2 + d.roll(4);
    let mut members: Vec<Vec<String>> = vec![Vec::new(); nets];
    sch.add_component(ComponentKind::Ground, Some("G"), None, None)
        .unwrap();
    let mut ground = Vec::new();
    for (k, m) in members.iter_mut().enumerate() {
        for half in ["A", "B"] {
            let r = format!("R{k}{half}");
            let v = d.pick(&["1k", "2.2k", "47k"]).to_string();
            sch.add_component(ComponentKind::Resistor, Some(&r), Some(v), None)
                .unwrap();
            m.push(format!("{r}.1"));
            ground.push(format!("{r}.2"));
        }
    }
    // Blocks first: expressions read what is behind them.
    let blocks: Vec<&str> = ["SH1", "SH2", "SH3"]
        .into_iter()
        .filter(|_| !sheets.is_empty() && d.roll(4) > 0)
        .collect();
    for r in &blocks {
        let v = d.pick(sheets).clone();
        sch.add_component(ComponentKind::Sheet, Some(r), Some(v), None)
            .unwrap();
    }
    // Names of this sheet, of the ones around and of those behind the
    // blocks. V9 is on the top sheet alone.
    let mut volts: Vec<String> = [
        "a", "b", "vcc", "vref", "in", "d1", "k1.coil", "x1.m", "u1.m",
    ]
    .map(str::to_owned)
    .to_vec();
    let mut amps: Vec<String> = ["v1", "v9", "x1.vm"].map(str::to_owned).to_vec();
    for r in &blocks {
        let r = r.to_ascii_lowercase();
        volts.extend(["a", "in", "vref", "k1.coil", "x1.m", "sh1.b"].map(|n| format!("{r}.{n}")));
        amps.extend(["v1", "x1.vm"].map(|n| format!("{r}.{n}")));
    }
    let value = |d: &mut Dice, kind: ComponentKind| -> Option<String> {
        Some(match kind {
            ComponentKind::Capacitor => d.pick(&["1n", "10n"]).to_string(),
            ComponentKind::Inductor => d.pick(&["1u", "5m"]).to_string(),
            ComponentKind::VoltageSource => d.pick(&["1", "2.5"]).to_string(),
            ComponentKind::Relay => "5V".to_owned(),
            ComponentKind::Subcircuit => "pad".to_owned(),
            ComponentKind::BehaviouralVoltage => {
                let (a, b) = (d.pick(&volts), d.pick(&volts));
                format!("v({a}) + 2*v({b}) + i({})", d.pick(&amps))
            }
            _ => return None,
        })
    };
    let parts = [
        (ComponentKind::VoltageSource, "V1"),
        (ComponentKind::Subcircuit, "X1"),
        (ComponentKind::VoltageSource, "V9"),
        (ComponentKind::Inductor, "L1"),
        (ComponentKind::Capacitor, "C1"),
        (ComponentKind::Led, "LED1"),
        (ComponentKind::SwitchSpdt, "S1"),
        (ComponentKind::Relay, "K1"),
        (ComponentKind::Subcircuit, "U1"),
        (ComponentKind::BehaviouralVoltage, "B1"),
        (ComponentKind::BehaviouralVoltage, "B2"),
        (ComponentKind::Nmos, "M1"),
    ];
    for (k, (kind, r)) in parts.into_iter().enumerate() {
        let there = match k {
            0 | 1 => true,
            2 => top,
            _ => d.roll(5) < 2,
        };
        if there {
            let v = value(d, kind);
            sch.add_component(kind, Some(r), v, None).unwrap();
        }
    }
    // Ports, supplies and labels; names meet now and then.
    let mut symbols = vec![
        (ComponentKind::PowerPort, "VCC"),
        (ComponentKind::PowerPort, "+5V"),
        (ComponentKind::NetLabel, "A"),
        (ComponentKind::NetLabel, "B"),
        (ComponentKind::NetLabel, "VREF"),
        (ComponentKind::NetLabel, "VCC"),
        (ComponentKind::BusEntry, "D1"),
    ];
    if !top {
        symbols.extend([
            (ComponentKind::SheetPort, "IN"),
            (ComponentKind::SheetPort, "OUT"),
            (ComponentKind::SheetPort, "VCC"),
            (ComponentKind::SheetPort, "D[0..2]"),
        ]);
    }
    for (kind, name) in symbols {
        if d.roll(3) > 0 {
            sch.add_component(kind, None, Some(name.to_owned()), None)
                .unwrap();
        }
    }
    if d.roll(2) == 0 {
        sch.add_component(
            ComponentKind::Bus,
            Some("BUS1"),
            Some("D[0..2]".into()),
            None,
        )
        .unwrap();
    }
    let ports: Vec<(String, Vec<String>)> = sch
        .components
        .values()
        .filter(|c| c.kind != ComponentKind::Ground && !c.reference.starts_with('R'))
        .map(|c| {
            let pins = sch.pins_of(c).into_iter().map(str::to_owned).collect();
            (c.reference.clone(), pins)
        })
        .collect();
    let mut buses = Vec::new();
    for (r, pins) in ports {
        for p in pins {
            let at = format!("{r}.{p}");
            // One end of a source or coil on a net of its own, so that no
            // two of them form a loop.
            if p == "1" && ["V", "L1", "B1", "B2"].iter().any(|k| r.starts_with(k)) {
                let mut own = vec![at];
                for half in ["A", "B"] {
                    let load = format!("R{r}{half}");
                    sch.add_component(
                        ComponentKind::Resistor,
                        Some(&load),
                        Some("1k".into()),
                        None,
                    )
                    .unwrap();
                    own.push(format!("{load}.1"));
                    ground.push(format!("{load}.2"));
                }
                members.push(own);
                continue;
            }
            if sch.bus_at(&pin(&at)).is_some() {
                buses.push(at);
            } else if d.roll(60) == 0 {
                ground.push(at);
            } else if d.roll(12) > 0 || !r.starts_with("SH") {
                let k = d.roll(nets);
                members[k].push(at);
            }
        }
    }
    for w in buses.windows(2) {
        if d.roll(3) > 0 {
            sch.connect(pin(&w[0]), pin(&w[1]), None).unwrap();
        }
    }
    ground.insert(0, "G.1".to_owned());
    members.push(ground);
    for m in members {
        for p in &m[1..] {
            let net = (d.roll(25) == 0).then(|| d.pick(&["A", "B", "WIRE"]).to_string());
            sch.connect(pin(&m[0]), pin(p), net).unwrap();
        }
    }
}

const PAD: &str = ".subckt pad p q params: r=1k\nr1 p m {r}\nvm m q dc 0\n.ends\n";

/// A design of up to three levels of sheets drawn by dice.
fn random_design(seed: u64) -> Session {
    let mut d = Dice(seed.wrapping_mul(7919).wrapping_add(17));
    let mut s = Session::new();
    call(
        &mut s,
        "schematic.define_subcircuit",
        json!({ "name": "pad", "text": PAD }),
    );
    let mut known: Vec<String> = Vec::new();
    for name in ["low", "pad", "high"].iter().take(1 + d.roll(3)) {
        s.doc
            .schematic
            .add_sheet(name, cc_doc::Sheet::default())
            .unwrap();
        let mut sch = s.doc.schematic.open_sheet(name).unwrap();
        draw(&mut d, &mut sch, &known, false);
        s.doc.schematic.close_sheet(name, sch).unwrap();
        known.push((*name).to_owned());
    }
    let mut sch = s.doc.schematic.clone();
    draw(&mut d, &mut sch, &known, true);
    sch.validate().unwrap();
    s.doc.schematic = sch;
    // Values of their own in some places.
    let flat = s.doc.schematic.flat().unwrap().into_owned();
    for (r, c) in &flat.components {
        if !r.contains('.') || d.roll(12) > 0 {
            continue;
        }
        let p = match c.kind {
            ComponentKind::Resistor => json!({ "ref": r, "value": "3.3k" }),
            ComponentKind::Capacitor => json!({ "ref": r, "value": "22n" }),
            ComponentKind::VoltageSource => json!({ "ref": r, "value": "7" }),
            ComponentKind::SwitchSpdt => json!({ "ref": r, "params": { "position": 2 } }),
            ComponentKind::Subcircuit => json!({ "ref": r, "params": { "r": 1234.5 } }),
            ComponentKind::Led => json!({ "ref": r, "params": { "is": 3e-18 } }),
            ComponentKind::BehaviouralVoltage => json!({ "ref": r, "value": "v(a)*v(vref)" }),
            _ => continue,
        };
        call(&mut s, "schematic.set_value", p);
    }
    s
}

#[test]
fn random_designs_with_sheets_are_the_same_circuit() {
    let (mut tried, mut shared, mut nested) = (0, 0, 0);
    for seed in 0..120 {
        let mut s = random_design(seed);
        s.doc.title = format!("seed {seed}");
        if !s.doc.schematic.is_hierarchical() {
            continue;
        }
        // Refused like in a simulation: a pin alone on its net.
        if crate::convert::to_circuit(&s.doc).is_err() {
            continue;
        }
        let d = spice_io::export(&s.doc, false).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert!(d.hierarchical);
        let text = d.netlist;
        same_circuit(&s.doc, &text);
        tried += 1;
        nested += usize::from(heads(&text).len() > 2);
        shared += usize::from(text.contains("* Sheet") && text.contains(", SH"));
    }
    assert!(
        tried > 100 && shared > 40 && nested > 60,
        "{tried} {shared} {nested}"
    );
}
