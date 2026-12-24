//! Buses (D51): commands, sheets with bus ports, the example and its guide
//! exercise.

use crate::{Registry, Session};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

fn rules(s: &mut Session) -> Vec<String> {
    call(s, "verify.erc", json!({}))["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["rule"].as_str().unwrap().to_owned())
        .collect()
}

/// Which pins of real parts share a net.
fn partition(s: &Session) -> BTreeSet<Vec<String>> {
    let flat = s.doc.schematic.flat().unwrap();
    flat.nets()
        .into_iter()
        .map(|n| {
            n.pins
                .iter()
                .filter(|p| !flat.components[&p.component].kind.is_net_symbol())
                .map(|p| {
                    let part = p.component.rsplit('.').next().unwrap();
                    format!("{part}.{}", p.pin)
                })
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        })
        .filter(|p: &Vec<String>| p.len() > 1)
        .collect()
}

#[test]
fn a_bus_carries_four_voltages_to_four_loads() {
    let mut s = Session::new();
    for k in 0..4 {
        let y = 8 * k;
        for p in [
            json!({ "kind": "voltage_source", "ref": format!("V{k}"), "value": (k + 1).to_string(), "x": 0, "y": y }),
            json!({ "kind": "resistor", "ref": format!("R{k}"), "value": "1k", "x": 30, "y": y }),
            json!({ "kind": "ground", "x": 0, "y": y + 4 }),
            json!({ "kind": "ground", "x": 30, "y": y + 4 }),
        ] {
            call(&mut s, "schematic.add_component", p);
        }
        let g = 2 * k + 1;
        for (a, b) in [(format!("V{k}.2"), g), (format!("R{k}.2"), g + 1)] {
            call(
                &mut s,
                "schematic.connect",
                json!({ "a": a, "b": format!("GND{b}.1") }),
            );
        }
    }
    let bus = call(
        &mut s,
        "schematic.add_bus",
        json!({ "name": "S[0:3]", "points": [[15, -6], [15, 30]] }),
    );
    assert_eq!(
        bus,
        json!({ "ref": "BUS1", "name": "S[0..3]", "lines": ["S0", "S1", "S2", "S3"] })
    );
    let out = call(
        &mut s,
        "schematic.connect_bus",
        json!({ "bus": "BUS1", "pins": ["V0.1", "V1.1", "V2.1", "V3.1"] }),
    );
    assert_eq!(
        out["connected"][2],
        json!({ "pin": "V2.1", "line": "S2", "entry": "BE3" })
    );
    // The other side in reverse, named by a range.
    call(
        &mut s,
        "schematic.connect_bus",
        json!({ "bus": "BUS1", "pins": ["R0.1", "R1.1", "R2.1", "R3.1"], "lines": ["S[3..0]"] }),
    );
    // Straight wires: every entry level with its pin, beside the bus.
    let sch = &s.doc.schematic;
    let at = |r: &str| sch.components[r].position;
    assert_eq!((at("BE1"), at("BE5")), ((14.0, -3.0), (16.0, -3.0)));
    assert_eq!(sch.components["BE5"].rotation, 90);
    assert!(rules(&mut s).is_empty(), "{:?}", rules(&mut s));
    let op = call(&mut s, "sim.run_op", json!({}));
    for (k, volts) in [(0, 1.0), (1, 2.0), (2, 3.0), (3, 4.0)] {
        assert!((op["node_voltages"][format!("s{k}")].as_f64().unwrap() - volts).abs() < 1e-9);
    }
    // R0 hangs on S3 = 4 V.
    assert!((op["branch_currents"]["r0"].as_f64().unwrap() - 4e-3).abs() < 1e-9);

    let list = call(&mut s, "schematic.list_buses", json!({}));
    let b = &list["buses"][0];
    assert_eq!(b["entries"].as_array().unwrap().len(), 8);
    assert_eq!(
        b["entries"][0],
        json!({ "ref": "BE1", "line": "S0", "pins": ["V0.1"] })
    );
    assert_eq!(b["points"], json!([[15.0, -6.0], [15.0, 30.0]]));
    assert_eq!(list["findings"], json!([]));

    // Renaming takes the entries along; one undo step.
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "BUS1", "value": "LEVEL[3:0]" }),
    );
    let op = call(&mut s, "sim.run_op", json!({}));
    assert!((op["node_voltages"]["level2"].as_f64().unwrap() - 3.0).abs() < 1e-9);
    call(&mut s, "edit.undo", json!({}));
    assert_eq!(
        s.doc.schematic.components["BE1"].value.as_deref(),
        Some("S0")
    );

    // A bus moved away by its shape leaves the entries: same circuit, a
    // warning each.
    call(
        &mut s,
        "schematic.shape_bus",
        json!({ "bus": "BUS1", "points": [[20, -6], [20, 30]] }),
    );
    assert_eq!(rules(&mut s), ["bus_entry_off_bus"; 8]);
    let op = call(&mut s, "sim.run_op", json!({}));
    assert!((op["node_voltages"]["s2"].as_f64().unwrap() - 3.0).abs() < 1e-9);
}

#[test]
fn hostile_bus_parameters_are_refused() {
    let mut s = Session::new();
    for (id, p) in [
        ("schematic.add_bus", json!({ "points": [] })),
        ("schematic.add_bus", json!({ "points": [[0, 0]] })),
        ("schematic.add_bus", json!({ "points": [[0, 0], [0, 0]] })),
        ("schematic.add_bus", json!({ "points": [[0, 0], [0, 1e9]] })),
        (
            "schematic.add_bus",
            json!({ "points": [[0, 0], [0, 9]], "name": "D[0..999999999999]" }),
        ),
        (
            "schematic.add_bus",
            json!({ "points": [[0, 0], [0, 9]], "start": "SH1.D[0..7]" }),
        ),
        (
            "schematic.shape_bus",
            json!({ "bus": "BUS1", "points": [[0, 0], [1, 1]] }),
        ),
        (
            "schematic.connect_bus",
            json!({ "bus": "BUS1", "pins": ["R1.1"] }),
        ),
    ] {
        fails(&mut s, id, p);
    }
    call(
        &mut s,
        "schematic.add_component",
        json!({ "kind": "resistor", "value": "1k", "x": 0, "y": 0 }),
    );
    let bus = call(
        &mut s,
        "schematic.add_bus",
        json!({ "points": [[10, -10], [10, 10]] }),
    );
    // Without a name: one that is free.
    assert_eq!(bus["name"], "D[0..7]");
    for (p, why) in [
        (json!({ "bus": "BUS1", "pins": [] }), "at least one"),
        (json!({ "bus": "R1", "pins": ["R1.1"] }), "not a bus"),
        (json!({ "bus": "BUS1", "pins": ["R1.3"] }), "no pin"),
        (json!({ "bus": "BUS1", "pins": ["R9.1"] }), "no pin"),
        (json!({ "bus": "BUS1", "pins": ["R1"] }), "COMPONENT.PIN"),
        (json!({ "bus": "BUS1", "pins": ["BUS1.1"] }), "is a bus"),
        (
            json!({ "bus": "BUS1", "pins": ["R1.1"], "lines": ["D8"] }),
            "no line",
        ),
        (
            json!({ "bus": "BUS1", "pins": ["R1.1"], "lines": ["D[0..1]"] }),
            "one line per pin",
        ),
        (
            json!({ "bus": "BUS1", "pins": ["R1.1", "R1.2"], "at": [10, 0] }),
            "single pin",
        ),
    ] {
        let e = fails(&mut s, "schematic.connect_bus", p.clone());
        assert!(e.contains(why), "{p}: {e}");
    }
    let e = fails(
        &mut s,
        "schematic.connect",
        json!({ "a": "R1.1", "b": "BUS1.1" }),
    );
    assert!(e.contains("schematic.connect_bus"), "{e}");
    for value in ["D3", "", "D[0..7", "GND,A"] {
        fails(
            &mut s,
            "schematic.set_value",
            json!({ "ref": "BUS1", "value": value }),
        );
    }
    // Any point near the bus does; the wire keeps its corners.
    call(
        &mut s,
        "schematic.connect_bus",
        json!({ "bus": "BUS1", "pins": ["R1.1"], "lines": ["d5"], "at": [10, -6], "corners": [[0, -6]] }),
    );
    let sch = &s.doc.schematic;
    assert_eq!(sch.components["BE1"].value.as_deref(), Some("D5"));
    assert_eq!(sch.components["BE1"].position, (9.0, -6.0));
    assert_eq!(sch.connections[0].corners, [(0.0, -6.0)]);
    // A bus with no level or upright stretch takes no entries, and a full
    // one takes no more.
    call(
        &mut s,
        "schematic.shape_bus",
        json!({ "bus": "BUS1", "points": [[10, 10], [20, 20]] }),
    );
    let e = fails(
        &mut s,
        "schematic.connect_bus",
        json!({ "bus": "BUS1", "pins": ["R1.2"] }),
    );
    assert!(e.contains("no room"), "{e}");
    call(
        &mut s,
        "schematic.shape_bus",
        json!({ "bus": "BUS1", "points": [[10, 0], [10, 1]] }),
    );
    let mut placed = 0;
    while Registry::builtin()
        .call(
            &mut s,
            "schematic.connect_bus",
            &json!({ "bus": "BUS1", "pins": ["R1.2"] }),
        )
        .is_ok()
    {
        placed += 1;
        assert!(placed < 9);
    }
    assert!(placed >= 1);
}

/// The guide's exercise 34: the ramp of the `uno_bus_dac` example.
#[test]
fn the_bus_exercise_matches_the_guide() {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "uno_bus_dac" }),
    );
    assert_eq!(rules(&mut s), Vec::<String>::new());
    let out = call(
        &mut s,
        "sim.run_tran",
        json!({ "tstop": 0.005, "tstep": 2e-6, "max_points": 100_000 }),
    );
    let t = floats(&out["time"]);
    let v = floats(&out["signals"]["v(out)"]);
    let at = |x: f64| {
        let k = t.partition_point(|&a| a < x).clamp(1, t.len() - 1);
        v[k - 1] + (v[k] - v[k - 1]) * (x - t[k - 1]) / (t[k] - t[k - 1])
    };
    // The first count is on the port 3 cycles after reset; read each step
    // at its end, when OUT has settled (10k · 47 pF = 0.5 us).
    let step = |n: usize| at(3.0 / 16e6 + 8e-6 * (n as f64 + 0.9));
    for n in [0usize, 1, 2, 127, 128, 255, 256, 300, 600] {
        let ideal = 5.0 * (n % 256) as f64 / 256.0;
        assert!((step(n) - ideal).abs() < 0.012, "{n}: {} {ideal}", step(n));
    }
    let top = v.iter().copied().fold(f64::MIN, f64::max);
    assert!((top - 4.98).abs() < 0.005, "{top}");
    // Line D3 alone: 5 V · 8 / 256, on the bus and inside the sheet.
    let nets = call(&mut s, "design.net_topology", json!({ "net": "D3" }));
    assert_eq!(
        nets["nets"][0]["pins"],
        json!(["BE4.1", "SH1.BE4.1", "SH1.R4.1", "U1.D3"])
    );
}

/// v(out) of the example at the end of count `n`.
fn count(s: &mut Session, n: &[usize]) -> Vec<f64> {
    let out = call(
        s,
        "sim.run_tran",
        json!({ "tstop": 1e-4, "tstep": 1e-6, "max_points": 100_000 }),
    );
    let t = floats(&out["time"]);
    let v = floats(&out["signals"]["v(out)"]);
    n.iter()
        .map(|&n| {
            let x = 3.0 / 16e6 + 8e-6 * (n as f64 + 0.9);
            v[t.partition_point(|&a| a < x).min(t.len() - 1)]
        })
        .collect()
}

#[test]
fn the_exercise_reverses_and_redraws_the_bus() {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "uno_bus_dac" }),
    );
    let near = |got: Vec<f64>, want: &[f64]| {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 0.012, "{got:?} {want:?}");
        }
    };
    let bit = 5.0 / 256.0;
    near(
        count(&mut s, &[0, 1, 2, 3]),
        &[0.0, bit, 2.0 * bit, 3.0 * bit],
    );
    // Written the other way round, D7 meets the block's B0: bits reversed.
    let set = |s: &mut Session, name: &str| {
        call(
            s,
            "schematic.set_value",
            json!({ "ref": "BUS1", "value": name }),
        );
    };
    set(&mut s, "D[7:0]");
    near(count(&mut s, &[0, 1, 2, 3]), &[0.0, 2.5, 1.25, 3.75]);
    set(&mut s, "D[0..7]");
    // Without the bus the block's lines hang in the air.
    call(
        &mut s,
        "schematic.remove_component",
        json!({ "ref": "BUS1" }),
    );
    let e = Registry::builtin()
        .call(&mut s, "sim.run_tran", &json!({ "tstop": 1e-4 }))
        .unwrap_err()
        .to_string();
    assert!(e.contains("SH1.R1.1"), "{e}");
    // Drawn again from the block it is called like the block's pin; with
    // its old name the entries meet it.
    let out = call(
        &mut s,
        "schematic.add_bus",
        json!({ "points": [[22, -5], [16, -5], [16, 17]], "start": "SH1.B[0..7]" }),
    );
    assert_eq!(out["name"], "B[0..7]");
    assert!(!rules(&mut s).is_empty());
    set(&mut s, "D[0..7]");
    assert_eq!(rules(&mut s), Vec::<String>::new());
    near(count(&mut s, &[1, 2, 10]), &[bit, 2.0 * bit, 10.0 * bit]);
    // A wire from D7 alone finds its line by the pin's name.
    call(
        &mut s,
        "schematic.remove_component",
        json!({ "ref": "BE8" }),
    );
    let out = call(
        &mut s,
        "schematic.connect_bus",
        json!({ "bus": "BUS1", "pins": ["U1.D7"], "at": [16, -1] }),
    );
    assert_eq!(out["connected"][0]["line"], "D7");
}

/// The example with its ladder drawn on the top sheet.
fn flat_example() -> Session {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "uno_bus_dac" }),
    );
    let refs: Vec<String> = s.doc.schematic.sheets["ladder"]
        .components
        .values()
        .filter(|c| c.kind != cc_doc::ComponentKind::SheetPort)
        .map(|c| c.reference.clone())
        .collect();
    let clip = call(
        &mut s,
        "schematic.copy",
        json!({ "refs": refs, "sheet": "ladder" }),
    );
    let made = call(
        &mut s,
        "schematic.paste",
        json!({ "clip": clip["clip"], "dx": 30, "dy": -30 }),
    );
    let bus = made["renamed"]["BUS1"].as_str().unwrap().to_owned();
    call(
        &mut s,
        "schematic.remove_component",
        json!({ "ref": "SH1" }),
    );
    call(
        &mut s,
        "schematic.connect",
        json!({ "a": "BUS1.2", "b": format!("{bus}.1") }),
    );
    call(
        &mut s,
        "schematic.connect",
        json!({ "a": format!("{}.2", made["renamed"]["R8"].as_str().unwrap()), "b": "C1.1" }),
    );
    s
}

#[test]
fn a_group_goes_onto_a_sheet_with_one_port_per_bus() {
    let mut s = flat_example();
    let before = partition(&s);
    let ladder: Vec<String> = s
        .doc
        .schematic
        .components
        .values()
        .filter(|c| c.position.1 < -4.0 && c.reference != "U1" && c.position.0 > 30.0)
        .map(|c| c.reference.clone())
        .collect();
    assert!(ladder.len() > 25, "{ladder:?}");
    // With its bus the ladder leaves through the wire between the buses …
    let mut with = s.clone();
    let made = call(
        &mut with,
        "schematic.make_sheet",
        json!({ "refs": ladder, "name": "dac" }),
    );
    let pins: Vec<&str> = made["pins"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(pins.len(), 2, "{pins:?}");
    assert!(pins.iter().any(|p| p.contains("[0..7]")), "{pins:?}");
    assert_eq!(partition(&with), before);
    assert!(rules(&mut with).is_empty());
    // … and without it through the bus that is then drawn on both sides.
    let parts: Vec<&String> = ladder.iter().filter(|r| !r.starts_with("BUS")).collect();
    let made = call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": parts, "name": "dac" }),
    );
    let pins = made["pins"].as_array().unwrap();
    assert!(pins.contains(&json!("B[0..7]")), "{pins:?}");
    assert_eq!(pins.len(), 2);
    assert_eq!(partition(&s), before);
    assert!(rules(&mut s).is_empty(), "{:?}", rules(&mut s));

    // A block wired to a bus, onto a sheet of its own.
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "uno_bus_dac" }),
    );
    let before = partition(&s);
    let made = call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["SH1"], "name": "outer" }),
    );
    assert_eq!(made["pins"].as_array().unwrap().len(), 2, "{made}");
    assert_eq!(partition(&s), before);
    // Half of the lines only: the parts alone cross with single ports.
    let made = call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["C1", "GND2"], "name": "load" }),
    );
    assert_eq!(made["pins"].as_array().unwrap().len(), 1);
    assert_eq!(partition(&s), before);
}

#[test]
fn buses_print_and_capture() {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "uno_bus_dac" }),
    );
    let pdf = call(&mut s, "document.export_pdf", json!({}));
    assert!(pdf["pages"].as_u64().unwrap() >= 2, "{:?}", pdf["pages"]);
    call(&mut s, "capture.render", json!({ "view": "schematic" }));
    // The bill of materials holds no buses.
    let bom = call(&mut s, "design.bom", json!({}));
    assert!(!bom["csv"].as_str().unwrap().contains("BUS"));
    assert!(call(&mut s, "pcb.update_from_schematic", json!({})).is_object());
}

/// A sheet whose lines leave through its own bus port keeps them when
/// parts of it move one level down.
#[test]
fn a_ports_lines_follow_their_parts_onto_an_inner_sheet() {
    for bus in [true, false] {
        let mut s = Session::new();
        call(
            &mut s,
            "document.load_example",
            json!({ "name": "uno_bus_dac" }),
        );
        if !bus {
            // The port's name alone holds the lines together.
            call(
                &mut s,
                "schematic.remove_component",
                json!({ "ref": "BUS1", "sheet": "ladder" }),
            );
        }
        let before = partition(&s);
        let refs: Vec<String> = (1..=8)
            .flat_map(|k| [format!("R{k}"), format!("BE{k}")])
            .collect();
        let made = call(
            &mut s,
            "schematic.make_sheet",
            json!({ "refs": refs, "name": "legs", "sheet": "ladder" }),
        );
        assert!(
            made["pins"].as_array().unwrap().contains(&json!("B[0..7]")),
            "{made}"
        );
        assert_eq!(partition(&s), before);
    }
}

/// Any group of parts and buses may go onto a sheet of its own; what is
/// connected to what stays the same.
#[test]
fn random_groups_with_buses_keep_their_connections() {
    let mut state = 7u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut example = Session::new();
    call(
        &mut example,
        "document.load_example",
        json!({ "name": "uno_bus_dac" }),
    );
    for (s, sheet) in [
        (flat_example(), Value::Null),
        (example.clone(), Value::Null),
        (example, json!("ladder")),
    ] {
        let before = partition(&s);
        let sch = &s.doc.schematic;
        let refs: Vec<String> = match sheet.as_str() {
            Some(n) => sch.sheets[n].components.keys().cloned().collect(),
            None => sch.components.keys().cloned().collect(),
        };
        for round in 0..40u64 {
            let some: Vec<&String> = refs.iter().filter(|_| next() % 5 > round % 4).collect();
            let mut t = s.clone();
            let made = Registry::builtin().call(
                &mut t,
                "schematic.make_sheet",
                &json!({ "refs": some, "name": "part", "sheet": sheet }),
            );
            match made {
                Ok(_) => assert_eq!(partition(&t), before, "{some:?}"),
                Err(e) => assert!(e.to_string().contains("at least one part"), "{some:?}: {e}"),
            }
        }
    }
}
