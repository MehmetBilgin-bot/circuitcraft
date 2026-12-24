//! Hierarchical sheets (D49): commands, the example, the same results as
//! without sheets.

use crate::{Registry, Session};
use cc_doc::{ComponentKind, PinRef};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn call(s: &mut Session, id: &str, p: Value) -> Value {
    Registry::builtin()
        .call(s, id, &p)
        .unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn fails(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc.clone();
    let e = Registry::builtin().call(s, id, &p).unwrap_err().to_string();
    assert!(s.doc == before, "{id} changed the document: {e}");
    e
}

fn example(name: &str) -> Session {
    let mut s = Session::new();
    call(&mut s, "document.load_example", json!({ "name": name }));
    s
}

fn volts(s: &mut Session) -> BTreeMap<String, f64> {
    call(s, "sim.run_op", json!({}));
    let op = s.last_op.as_ref().unwrap();
    let flat = s.doc.schematic.flat().unwrap();
    // Per pin of a real part, so that net names do not matter.
    flat.nets()
        .into_iter()
        .flat_map(|n| {
            let v = op.node_voltages.get(&n.name.to_ascii_lowercase()).copied();
            n.pins.into_iter().map(move |p| (p, v.unwrap_or(0.0)))
        })
        .filter(|(p, _)| !flat.components[&p.component].kind.is_net_symbol())
        .map(|(p, v)| (p.to_string(), v))
        .collect()
}

/// A divider on sheet `half`, drawn through commands: V1 (12 V) → SH1 →
/// SH2, unloaded.
fn halves() -> Session {
    let mut s = Session::new();
    let made = call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "Half", "left": ["IN"], "right": ["OUT"] }),
    );
    assert_eq!(made, json!({ "name": "half", "pins": ["IN", "OUT"] }));
    for p in [
        json!({ "kind": "resistor", "ref": "R1", "value": "1k", "sheet": "half" }),
        json!({ "kind": "resistor", "ref": "R2", "value": "1k", "sheet": "HALF" }),
        json!({ "kind": "ground", "sheet": "half" }),
        json!({ "kind": "voltage_source", "ref": "V1", "value": "12" }),
        json!({ "kind": "ground" }),
        json!({ "kind": "sheet", "value": "Half" }),
        json!({ "kind": "sheet", "value": "half" }),
    ] {
        call(&mut s, "schematic.add_component", p);
    }
    for (a, b, sheet) in [
        ("PORT1.1", "R1.1", "half"),
        ("R1.2", "R2.1", "half"),
        ("R1.2", "PORT2.1", "half"),
        ("R2.2", "GND1.1", "half"),
        ("V1.1", "SH1.IN", ""),
        ("SH1.OUT", "SH2.IN", ""),
        ("V1.2", "GND1.1", ""),
    ] {
        call(
            &mut s,
            "schematic.connect",
            json!({ "a": a, "b": b, "sheet": sheet }),
        );
    }
    s
}

#[test]
fn sheets_drawn_through_commands_simulate_as_one_circuit() {
    let mut s = halves();
    let v = volts(&mut s);
    // 1k over (1k || 2k): 12 · 0.4; the second divider halves it.
    assert!((v["SH1.R1.2"] - 4.8).abs() < 1e-6, "{v:?}");
    assert!((v["SH2.R1.2"] - 2.4).abs() < 1e-6);
    let names = &s.last_op.as_ref().unwrap().node_voltages;
    assert!((names["sh2.out"] - 2.4).abs() < 1e-6, "{names:?}");
    // The open output is reported at the block's pin.
    let erc = call(&mut s, "verify.erc", json!({}));
    assert_eq!(erc["passed"], false);
    assert_eq!(
        erc["findings"][0]["message"],
        "pin SH2.OUT is not connected"
    );
    let listed = call(&mut s, "schematic.list_sheets", json!({}));
    assert_eq!(
        listed["sheets"][0],
        json!({
            "name": "half",
            "pins": [{ "name": "IN", "side": "left" }, { "name": "OUT", "side": "right" }],
            "used_by": ["SH1", "SH2"], "places": ["SH1", "SH2"], "components": 2
        })
    );
    // An edit on the sheet changes both places; undo takes it back.
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "R2", "value": "3k", "sheet": "half" }),
    );
    assert!(s.last_op.is_none());
    let v = volts(&mut s);
    assert!((v["SH1.R1.2"] - 12.0 * (12.0 / 7.0) / (1.0 + 12.0 / 7.0)).abs() < 1e-6);
    call(&mut s, "edit.undo", json!({}));
    assert!((volts(&mut s)["SH1.R1.2"] - 4.8).abs() < 1e-6);
    // Saved and opened, it is the same document.
    let text = s.doc.to_json().unwrap();
    assert_eq!(cc_doc::Document::from_json(&text).unwrap(), s.doc);
    // One place can be stepped alone.
    let out = call(
        &mut s,
        "sim.step",
        json!({ "ref": "SH2.R2", "values": [1e3, 1e9], "analysis": "sim.run_op",
                "signals": ["v(sh1.out)", "v(sh2.out)"] }),
    );
    assert_eq!(out["steps"].as_array().unwrap().len(), 2, "{out}");
}

#[test]
fn ports_and_blocks_follow_each_other() {
    let mut s = halves();
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "PORT2", "value": "MID", "sheet": "half" }),
    );
    assert!((volts(&mut s)["SH2.R1.2"] - 2.4).abs() < 1e-6);
    let wires = s.doc.schematic.connections.len();
    call(
        &mut s,
        "schematic.remove_component",
        json!({ "ref": "PORT1", "sheet": "half" }),
    );
    assert_eq!(s.doc.schematic.connections.len(), wires - 2);
    call(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.schematic.connections.len(), wires);
    // Turned round, the port's pin changes sides.
    call(
        &mut s,
        "schematic.rotate_component",
        json!({ "ref": "PORT1", "rotation": 180, "sheet": "half" }),
    );
    let pins = &call(&mut s, "schematic.list_sheets", json!({}))["sheets"][0]["pins"];
    assert_eq!(pins[0], json!({ "name": "IN", "side": "right" }));
    // A block may open another sheet that has the pins in use.
    call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "through", "left": ["IN", "X"], "right": ["MID"] }),
    );
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH2", "value": "through" }),
    );
    call(&mut s, "schematic.add_sheet", json!({ "name": "none" }));
    let e = fails(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH2", "value": "none" }),
    );
    assert!(e.contains("wire at pin IN"), "{e}");
    call(
        &mut s,
        "schematic.rename_sheet",
        json!({ "name": "through", "new_name": "wire" }),
    );
    assert_eq!(
        s.doc.schematic.components["SH2"].value.as_deref(),
        Some("wire")
    );
    let e = fails(&mut s, "schematic.remove_sheet", json!({ "name": "wire" }));
    assert!(e.contains("still used by SH2"), "{e}");
    call(&mut s, "schematic.remove_sheet", json!({ "name": "none" }));
}

#[test]
fn bad_sheet_requests_leave_the_document_alone() {
    let mut s = halves();
    let long = "x".repeat(65);
    for (id, p) in [
        ("schematic.add_sheet", json!({ "name": "half" })),
        ("schematic.add_sheet", json!({ "name": "a.b" })),
        ("schematic.add_sheet", json!({ "name": "" })),
        ("schematic.add_sheet", json!({ "name": long })),
        (
            "schematic.add_sheet",
            json!({ "name": "s", "left": ["A"], "right": ["a"] }),
        ),
        (
            "schematic.add_sheet",
            json!({ "name": "s", "left": ["GND"] }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "sheet", "value": "nope" }),
        ),
        ("schematic.add_component", json!({ "kind": "sheet" })),
        // A sheet inside itself.
        (
            "schematic.add_component",
            json!({ "kind": "sheet", "value": "half", "sheet": "half" }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "ground", "sheet": "nope" }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "SH1.R9", "value": "2k" }),
        ),
        ("schematic.connect", json!({ "a": "SH1.NOPE", "b": "V1.1" })),
        (
            "schematic.rename_sheet",
            json!({ "name": "nope", "new_name": "a" }),
        ),
        (
            "schematic.rename_sheet",
            json!({ "name": "half", "new_name": "a b" }),
        ),
        ("schematic.remove_sheet", json!({ "name": "nope" })),
        ("schematic.make_sheet", json!({ "refs": [], "name": "s" })),
        (
            "schematic.make_sheet",
            json!({ "refs": ["GND1"], "name": "s" }),
        ),
        (
            "schematic.make_sheet",
            json!({ "refs": ["V9"], "name": "s" }),
        ),
        (
            "schematic.make_sheet",
            json!({ "refs": ["V1"], "name": "half" }),
        ),
        (
            "sim.step",
            json!({ "ref": "SH3.R2", "values": [1e3], "analysis": "sim.run_op" }),
        ),
        ("schematic.toggle", json!({ "ref": "SH1.R1" })),
    ] {
        fails(&mut s, id, p);
    }
}

/// Every way of putting parts of an example on a sheet leaves its
/// connections, and so its voltages, as they were.
#[test]
fn making_a_sheet_changes_nothing_electrically() {
    let mut made = 0;
    let mut state = 1u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for name in crate::examples::NAMES {
        if name == "rc_discharge" {
            continue; // no operating point
        }
        let mut s = example(name);
        let want = volts(&mut s);
        let refs: Vec<String> = s.doc.schematic.components.keys().cloned().collect();
        for round in 0..6 {
            let some: Vec<&String> = refs
                .iter()
                .filter(|_| round == 0 || next() % 3 != 0)
                .collect();
            let real = |r: &&String| !s.doc.schematic.components[*r].kind.is_net_symbol();
            if !some.iter().any(real) {
                continue; // refused: nothing but net symbols
            }
            let mut t = s.clone();
            let out = Registry::builtin().call(
                &mut t,
                "schematic.make_sheet",
                &json!({ "refs": some, "name": "part" }),
            );
            let block = match out {
                Ok(o) => o["ref"].as_str().unwrap().to_owned(),
                Err(e) => {
                    // Only sources that read by name may object.
                    assert!(e.to_string().contains(" reads "), "{name} {some:?}: {e}");
                    continue;
                }
            };
            made += 1;
            t.doc.schematic.validate().unwrap();
            let got = volts(&mut t);
            assert_eq!(got.len(), want.len(), "{name} {some:?}");
            for (pin, v) in &want {
                let part = pin.split('.').next().unwrap();
                let key = if some.iter().any(|r| *r == part) {
                    format!("{block}.{pin}")
                } else {
                    pin.clone()
                };
                let g = *got
                    .get(&key)
                    .unwrap_or_else(|| panic!("{name} {some:?}: no {key}"));
                assert!(
                    (g - v).abs() < 1e-6 * v.abs().max(1.0),
                    "{name} {some:?} {key}: {g} instead of {v}"
                );
            }
        }
    }
    assert!(made > 100, "{made}");
}

#[test]
fn made_sheets_keep_net_names_and_get_ports_on_the_near_side() {
    let mut s = example("tolerance_filter");
    let out = call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["R1", "R2", "C1", "C2", "U1", "PWR3", "GND3"], "name": "filter" }),
    );
    // PWR4 stayed: the sheet got a port symbol of its own for -12 V.
    assert_eq!(
        out,
        json!({ "name": "filter", "ref": "SH1", "pins": ["in", "out"], "moved": 7 })
    );
    let sheet = &s.doc.schematic.sheets["filter"];
    assert_eq!(
        sheet
            .components
            .values()
            .filter(|c| c.kind == ComponentKind::PowerPort)
            .count(),
        2
    );
    let block = &s.doc.schematic.components["SH1"];
    let sides: Vec<bool> = s
        .doc
        .schematic
        .sheet_pins(block)
        .iter()
        .map(|p| p.right)
        .collect();
    assert_eq!(sides, [false, true]);
    let names = |s: &Session| -> Vec<String> {
        let mut n: Vec<String> = s
            .doc
            .schematic
            .flat()
            .unwrap()
            .nets()
            .into_iter()
            .map(|n| n.name)
            .collect();
        n.sort();
        n
    };
    assert_eq!(
        names(&s),
        ["+12V", "-12V", "0", "SH1.mid", "SH1.plus", "in", "out"]
    );
    // Undone in one step.
    call(&mut s, "edit.undo", json!({}));
    assert!(s.doc.schematic.sheets.is_empty());
    assert_eq!(names(&s), ["+12V", "-12V", "0", "in", "mid", "out", "plus"]);
    // A sheet can be made on a sheet.
    call(&mut s, "edit.redo", json!({}));
    let out = call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["R1", "PORT1", "R2"], "name": "input", "sheet": "filter" }),
    );
    assert_eq!(out["moved"], 2, "the port stays: {out}");
    assert!(s.doc.schematic.component_at("SH1.SH1.R1").is_some());
    let v = volts(&mut s);
    assert!(v.contains_key("SH1.SH1.R2.2") && v.contains_key("SH1.C2.1"));
}

#[test]
fn sheet_filter_example_matches_ngspice() {
    let mut s = Session::new();
    let out = call(
        &mut s,
        "document.load_example",
        json!({ "name": "sheet_filter" }),
    );
    let run = &out["suggested_analysis"];
    let res = call(
        &mut s,
        run["command"].as_str().unwrap(),
        run["params"].clone(),
    );
    let text = std::fs::read_to_string(format!(
        "{}/../spice-core/tests/golden/sheet_filter_parts.ngspice.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let header: Vec<&str> = lines.next().unwrap().split_whitespace().collect();
    let rows: Vec<Vec<f64>> = lines
        .map(|l| l.split_whitespace().map(|v| v.parse().unwrap()).collect())
        .collect();
    for sig in ["v(mid)", "v(out)"] {
        let col = header.iter().position(|h| *h == sig).unwrap();
        let db = res["signals"][sig]["mag_db"].as_array().unwrap();
        assert_eq!(db.len(), rows.len());
        for (d, r) in db.iter().zip(&rows) {
            let want = 20.0 * r[col].hypot(r[col + 1]).log10();
            assert!((d.as_f64().unwrap() - want).abs() < 1e-5, "{sig} {}", r[0]);
        }
    }
    // Clean: no ERC finding, every net wired.
    assert_eq!(call(&mut s, "verify.erc", json!({}))["findings"], json!([]));
    // Its deck simulates the same after an import.
    let deck = call(&mut s, "document.export_spice", json!({}))["netlist"].clone();
    let mut t = Session::new();
    call(&mut t, "document.import_spice", json!({ "netlist": deck }));
    let (a, b) = (volts(&mut s)["RL.1"], volts(&mut t)["RL.1"]);
    assert!((a - b).abs() < 1e-9, "{a} {b}");
}

/// Two levels of sheets against the same circuit as nested `.subckt`s
/// (whose expansion the ngspice goldens cover).
#[test]
fn nested_sheets_match_nested_subcircuits() {
    let mut s = halves();
    call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "pair", "left": ["A"], "right": ["B"] }),
    );
    for p in [
        json!({ "kind": "sheet", "value": "half", "sheet": "pair" }),
        json!({ "kind": "sheet", "value": "half", "sheet": "pair" }),
        json!({ "kind": "sheet", "value": "pair" }),
        json!({ "kind": "resistor", "ref": "RL", "value": "2k" }),
    ] {
        call(&mut s, "schematic.add_component", p);
    }
    for (a, b, sheet) in [
        ("PORT1.1", "SH1.IN", "pair"),
        ("SH1.OUT", "SH2.IN", "pair"),
        ("SH2.OUT", "PORT2.1", "pair"),
        ("SH2.OUT", "SH3.A", ""),
        ("SH3.B", "RL.1", ""),
        ("RL.2", "GND1.1", ""),
    ] {
        call(
            &mut s,
            "schematic.connect",
            json!({ "a": a, "b": b, "sheet": sheet }),
        );
    }
    let v = volts(&mut s);
    let deck = "\
nested
V1 in 0 12
X1 in a half
X2 a b half
X3 b out pair
RL out 0 2k
.subckt half in out
R1 in out 1k
R2 out 0 1k
.ends
.subckt pair a b
X1 a m half
X2 m b half
.ends
.op
.end
";
    let d = cc_spice_core::netlist::parse(deck).unwrap();
    let op = cc_spice_core::run_op(&d.circuit).unwrap();
    for (pin, node) in [
        ("SH1.R1.2", "a"),
        ("SH2.R1.2", "b"),
        ("SH3.SH1.R1.2", "x3.m"),
        ("SH3.SH2.R2.1", "out"),
    ] {
        assert!(
            (v[pin] - op.node_voltages[node]).abs() < 1e-12,
            "{pin}: {} {}",
            v[pin],
            op.node_voltages[node]
        );
    }
}

#[test]
fn behavioural_sources_read_names_of_their_sheet_first() {
    let mut s = halves();
    call(
        &mut s,
        "schematic.label_wire",
        json!({ "a": "V1.1", "b": "SH1.IN", "net": "SUPPLY" }),
    );
    call(
        &mut s,
        "schematic.label_wire",
        json!({ "a": "R1.2", "b": "R2.1", "net": "MID", "sheet": "half" }),
    );
    // MID is each place's own; SUPPLY is on the sheet around them; IN is
    // the port; V2 (0 V, in series with R3) this place's ammeter.
    let expr = "v(mid) + 100*v(supply) + 10000*v(in) + i(v2)";
    for p in [
        json!({ "kind": "behavioural_voltage", "ref": "B1", "value": expr, "sheet": "half" }),
        json!({ "kind": "resistor", "ref": "R3", "value": "1k", "sheet": "half" }),
        json!({ "kind": "voltage_source", "ref": "V2", "value": "0", "sheet": "half" }),
        json!({ "kind": "behavioural_voltage", "ref": "B2", "value": "v(sh2.mid)*2" }),
        json!({ "kind": "resistor", "ref": "R4", "value": "1k" }),
    ] {
        call(&mut s, "schematic.add_component", p);
    }
    for (a, b, sheet) in [
        ("B1.1", "R3.1", "half"),
        ("B1.2", "GND1.1", "half"),
        ("R3.2", "V2.1", "half"),
        ("V2.2", "GND1.1", "half"),
        ("B2.1", "R4.1", ""),
        ("B2.2", "GND1.1", ""),
        ("R4.2", "GND1.1", ""),
    ] {
        call(
            &mut s,
            "schematic.connect",
            json!({ "a": a, "b": b, "sheet": sheet }),
        );
    }
    let v = volts(&mut s);
    // u = rest + u / 1 kΩ.
    let want = |mid: f64, input: f64| (mid + 1200.0 + 1e4 * input) / (1.0 - 1e-3);
    for (sheet, mid, input) in [("SH1", 4.8, 12.0), ("SH2", 2.4, 4.8)] {
        let got = v[&format!("{sheet}.B1.1")];
        assert!(
            (got / want(mid, input) - 1.0).abs() < 1e-6,
            "{sheet}: {got}"
        );
    }
    assert!((v["B2.1"] - 4.8).abs() < 1e-6);
    // Moving what a source reads by name is refused, moving both works.
    let mut t = example("soft_limiter");
    let e = fails(
        &mut t,
        "schematic.make_sheet",
        json!({ "refs": ["R1", "C1", "V1"], "name": "rc" }),
    );
    assert!(!e.is_empty());
}

#[test]
fn the_board_gets_every_place_of_a_sheet() {
    let mut s = example("sheet_filter");
    let out = call(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!(out["problems"], json!([]));
    let on_board = |s: &Session| -> Vec<String> {
        s.doc
            .board
            .placements
            .iter()
            .map(|p| p.reference.clone())
            .collect()
    };
    let refs = on_board(&s);
    for r in ["RL", "SH1.R1", "SH2.R1", "SH1.U1", "SH2.U1"] {
        assert!(refs.iter().any(|x| x == r), "{r}: {refs:?}");
    }
    // Both op-amps are on the one +12V net.
    let net =
        |s: &Session, r: &str, pad: &str| s.doc.board.placement(r).unwrap().nets.get(pad).cloned();
    assert_eq!(net(&s, "SH1.U1", "8").as_deref(), Some("+12V"));
    assert_eq!(net(&s, "SH2.U1", "8"), net(&s, "SH1.U1", "8"));
    assert_eq!(net(&s, "SH1.U1", "1"), net(&s, "SH2.R1", "1"));
    // A path is one place, the sheet is all of them.
    let set = call(
        &mut s,
        "schematic.set_footprint",
        json!({ "ref": "SH2.U1", "footprint": "SOIC-8" }),
    );
    assert_eq!(set["ref"], "SH2.U1");
    let on = |s: &Session, r: &str| s.doc.board.placement(r).unwrap().footprint.name.clone();
    call(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!(
        (on(&s, "SH1.U1").as_str(), on(&s, "SH2.U1").as_str()),
        ("DIP-8", "SOIC-8")
    );
    call(
        &mut s,
        "schematic.set_footprint",
        json!({ "ref": "U1", "footprint": "SOIC-8", "sheet": "stage" }),
    );
    call(&mut s, "pcb.update_from_schematic", json!({}));
    assert_eq!(
        (on(&s, "SH1.U1").as_str(), on(&s, "SH2.U1").as_str()),
        ("SOIC-8", "SOIC-8")
    );
    let routed = call(&mut s, "pcb.autoroute", json!({}));
    assert_eq!(
        routed["failed"].as_array().map_or(0, Vec::len),
        0,
        "{routed}"
    );
    assert_eq!(call(&mut s, "verify.drc", json!({}))["passed"], true);
    // The parts list counts every place.
    let bom = call(&mut s, "design.bom", json!({}));
    assert_eq!(bom["parts"], 13 - 2, "{bom}");
    assert_eq!(
        bom["rows"][0]["references"],
        json!(["RL", "SH1.R1", "SH1.R2", "SH2.R1", "SH2.R2"])
    );
}

#[test]
fn print_capture_and_monte_carlo_see_the_sheets() {
    let mut s = example("sheet_filter");
    let pdf = crate::print::print(
        &s.doc,
        &crate::print::PrintOptions {
            lang: cc_i18n::Lang::Tr,
            parts_list: true,
            monochrome: false,
            include_sources: false,
        },
    )
    .unwrap();
    assert_eq!(pdf.pages, 3, "top sheet, stage, parts list");
    let png = |s: &mut Session, sheet: &str| {
        call(
            s,
            "capture.render",
            json!({ "view": "schematic", "sheet": sheet }),
        )["data_base64"]
            .clone()
    };
    assert_ne!(png(&mut s, ""), png(&mut s, "stage"));
    let seen = call(&mut s, "design.inspect", json!({ "sheet": "stage" }));
    assert!(
        seen["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["ref"] == "U1")
    );
    // Each place draws its own tolerances.
    let mc = call(
        &mut s,
        "sim.monte_carlo",
        json!({ "analysis": "sim.run_op", "signals": ["v(out)"], "runs": 4,
                "tolerance": { "resistor": 5 } }),
    );
    let names: Vec<&str> = mc["varied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"SH1.R1") && names.contains(&"SH2.R1"));
    let noise = call(
        &mut s,
        "sim.run_noise",
        json!({ "output": "v(out)", "input": "V1", "points": 5, "fstart": 10, "fstop": 1e4 }),
    );
    assert!(
        noise["contributions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["ref"] == "SH2.R1"),
        "{noise}"
    );
}

#[test]
fn switches_and_boards_on_a_sheet_run_live() {
    let mut s = Session::new();
    call(&mut s, "schematic.add_sheet", json!({ "name": "panel" }));
    for p in [
        json!({ "kind": "voltage_source", "ref": "V1", "value": "5", "sheet": "panel" }),
        json!({ "kind": "switch", "ref": "S1", "sheet": "panel" }),
        json!({ "kind": "resistor", "ref": "R1", "value": "220", "sheet": "panel" }),
        json!({ "kind": "led", "ref": "LED1", "sheet": "panel" }),
        json!({ "kind": "ground", "sheet": "panel" }),
        json!({ "kind": "arduino_uno", "ref": "U1", "sheet": "panel" }),
        json!({ "kind": "sheet", "value": "panel" }),
    ] {
        call(&mut s, "schematic.add_component", p);
    }
    for (a, b) in [
        ("V1.1", "S1.1"),
        ("S1.2", "R1.1"),
        ("R1.2", "LED1.1"),
        ("LED1.2", "GND1.1"),
        ("V1.2", "GND1.1"),
        ("U1.GND", "GND1.1"),
    ] {
        call(
            &mut s,
            "schematic.connect",
            json!({ "a": a, "b": b, "sheet": "panel" }),
        );
    }
    call(
        &mut s,
        "mcu.flash",
        json!({ "ref": "SH1.U1", "source": crate::BLINK_ASM }),
    );
    // In the board of this place, not in every one of the sheet.
    for (p, format) in [
        (json!({ "ref": "SH1.U1" }), "asm"),
        (json!({ "ref": "U1", "sheet": "panel" }), "none"),
    ] {
        assert_eq!(call(&mut s, "mcu.read_program", p)["format"], format);
    }
    call(&mut s, "sim.live_start", json!({}));
    let level = |out: &Value, r: &str| {
        out["indicators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["ref"] == r)
            .unwrap_or_else(|| panic!("{r}: {out}"))
            .clone()
    };
    let out = call(&mut s, "sim.live_advance", json!({ "dt": 1e-3 }));
    assert!(level(&out, "SH1.LED1")["level"].as_f64().unwrap() < 1e-3);
    level(&out, "SH1.U1");
    call(&mut s, "schematic.toggle", json!({ "ref": "SH1.S1" }));
    let out = call(&mut s, "sim.live_advance", json!({ "dt": 1e-3 }));
    assert_eq!(out["restarted"], false);
    assert!(level(&out, "SH1.LED1")["level"].as_f64().unwrap() > 0.3);
    // Thrown back it follows its sheet again.
    let own = |s: &Session| s.doc.schematic.components["SH1"].own.contains_key("S1");
    assert!(own(&s));
    call(&mut s, "schematic.toggle", json!({ "ref": "SH1.S1" }));
    assert!(!own(&s));
    call(
        &mut s,
        "schematic.toggle",
        json!({ "ref": "S1", "sheet": "panel" }),
    );
    let c = s.doc.schematic.component_at("SH1.S1").unwrap();
    assert_eq!(c.params["closed"], 1.0);
}

#[test]
fn copied_blocks_bring_their_sheet_to_another_document() {
    let mut s = example("sheet_filter");
    let clip = call(&mut s, "schematic.copy", json!({ "refs": ["SH1"] }))["clip"].clone();
    let mut t = Session::new();
    call(&mut t, "schematic.paste", json!({ "clip": clip }));
    assert_eq!(t.doc.schematic.sheet_users("stage"), ["SH1"]);
    // Parts of a sheet go to the top sheet, ports included.
    let clip = call(
        &mut s,
        "schematic.copy",
        json!({ "refs": ["R1", "PORT1"], "sheet": "stage" }),
    )["clip"]
        .clone();
    call(&mut t, "schematic.paste", json!({ "clip": clip }));
    let pin = |s: &str| PinRef::parse(s).unwrap();
    let nets = t.doc.schematic.nets();
    let net = nets.iter().find(|n| n.pins.contains(&pin("R1.1"))).unwrap();
    assert_eq!(net.name, "IN");
}

/// Guide exercise 32: the numbers it gives.
#[test]
fn the_sheet_exercise_matches_the_guide() {
    // (-3 dB frequency, dB at 1 kHz, highest dB) of a signal.
    let read = |ac: &Value, sig: &str| -> (f64, f64, f64) {
        let list = |v: &Value| -> Vec<f64> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect()
        };
        let (f, db) = (list(&ac["freq"]), list(&ac["signals"][sig]["mag_db"]));
        let k = db.iter().position(|d| *d < -3.0103).unwrap();
        let t = (db[k - 1] + 3.0103) / (db[k - 1] - db[k]);
        let at = |hz: f64| f.iter().position(|x| (x / hz - 1.0).abs() < 1e-6).unwrap();
        (
            f[k - 1] * (f[k] / f[k - 1]).powf(t),
            db[at(1e3)],
            db.iter().copied().fold(f64::MIN, f64::max),
        )
    };
    let close = |got: (f64, f64, f64), hz: f64, db: f64, peak: f64| {
        assert!((got.0 / hz - 1.0).abs() < 0.003, "{got:?}");
        assert!((got.1 - db).abs() < 0.006, "{got:?}");
        assert!((got.2 - peak).abs() < 0.05, "{got:?}");
    };
    let sweep = json!({ "fstart": 1.0, "fstop": 1e6, "points": 50 });

    // One edit on the sheet changes both stages.
    let mut s = example("sheet_filter");
    let ac = call(&mut s, "sim.run_ac", sweep.clone());
    close(read(&ac, "v(mid)"), 1123.0, -2.03, 0.0);
    close(read(&ac, "v(out)"), 923.0, -4.06, 0.1);
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "C1", "value": "47n", "sheet": "stage" }),
    );
    let ac = call(&mut s, "sim.run_ac", sweep.clone());
    close(read(&ac, "v(mid)"), 965.0, -3.64, 1.7);
    close(read(&ac, "v(out)"), 880.0, -7.28, 3.5);

    // The RC low-pass made a sheet, given an output and placed twice: the
    // two-stage filter of the copy exercise.
    let mut s = example("rc_lowpass");
    let out = call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["R1", "C1"], "name": "rc" }),
    );
    assert_eq!(out["pins"], json!(["in"]));
    for (id, p) in [
        (
            "schematic.add_component",
            json!({ "kind": "sheet_port", "ref": "PORT2", "value": "OUT", "x": 30, "y": 6, "rotation": 180, "sheet": "rc" }),
        ),
        (
            "schematic.connect",
            json!({ "a": "PORT2.1", "b": "C1.1", "sheet": "rc" }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "sheet", "ref": "SH2", "value": "rc", "x": 30, "y": 6 }),
        ),
        (
            "schematic.connect",
            json!({ "a": "SH1.OUT", "b": "SH2.in" }),
        ),
    ] {
        call(&mut s, id, p);
    }
    let ac = call(&mut s, "sim.run_ac", sweep);
    assert!((read(&ac, "v(sh1.out)").1 + 16.57).abs() < 0.01);
    close(read(&ac, "v(sh2.out)"), 59.6, -32.64, 0.0);
}
