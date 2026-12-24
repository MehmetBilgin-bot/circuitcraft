//! Stored MOSFET model cards (D48): commands, the example, SPICE decks.

use crate::{Diagnosis, EngineError, Registry, Session, spice_io};
use serde_json::{Value, json};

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

fn golden(name: &str) -> String {
    let path = format!(
        "{}/../spice-core/tests/golden/{name}.cir",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}

/// The drain currents of the example at the end of its sweep.
fn currents(s: &mut Session) -> (f64, f64) {
    let dc = call(
        s,
        "sim.run_dc",
        json!({ "source": "V2", "start": 0.0, "stop": 3.3, "step": 0.05 }),
    );
    let last = |k: &str| {
        let v = dc["signals"][k].as_array().unwrap().last().unwrap();
        v.as_f64().unwrap()
    };
    (last("id(m1)"), last("id(m2)"))
}

fn example() -> Session {
    let mut s = Session::new();
    let out = call(
        &mut s,
        "document.load_example",
        json!({ "name": "mos_model_card" }),
    );
    assert_eq!(out["suggested_analysis"]["view"], "currents");
    s
}

const TWO: &str = "\
.param vt0 = 0.6
.model NCH NMOS (LEVEL=49 VERSION=3.2.4 TOX=9n VTH0={vt0})
.model pch.1 PMOS LEVEL=8 VERSION=3.3 TOX=9n VTH0=-0.7 LMIN=0.3u LMAX=1.01u WMIN=1u WMAX=30u
.model pch.2 PMOS LEVEL=8 VERSION=3.3 TOX=9n VTH0=-0.8 LMIN=1.01u LMAX=5u WMIN=1u WMAX=30u
.model dx D(IS=1f)
";

#[test]
fn model_cards_are_stored_listed_and_removed() {
    let mut s = Session::new();
    let out = call(
        &mut s,
        "schematic.define_mosfet_model",
        json!({ "text": TWO }),
    );
    assert_eq!(
        out["models"],
        json!([
            { "name": "nch", "channel": "nmos", "level": 49, "bins": 0, "replaced": false },
            { "name": "pch", "channel": "pmos", "level": 49, "bins": 2, "replaced": false }
        ])
    );
    let one = call(
        &mut s,
        "schematic.define_mosfet_model",
        json!({ "text": TWO, "name": "NCH" }),
    );
    assert_eq!(one["models"].as_array().unwrap().len(), 1);
    assert_eq!(one["models"][0]["replaced"], true);

    let add = |kind: &str, value: &str| json!({ "kind": kind, "value": value });
    let e = fails(&mut s, "schematic.add_component", add("nmos", "bsim"));
    assert!(e.contains("define it first"), "{e}");
    let e = fails(&mut s, "schematic.add_component", add("nmos", "pch"));
    assert!(e.contains("PMOS"), "{e}");
    call(&mut s, "schematic.add_component", add("pmos4", "PCH"));
    let list = call(
        &mut s,
        "schematic.list_mosfet_models",
        json!({ "include_text": true }),
    );
    assert_eq!(list["models"][1]["used_by"], json!(["M1"]));
    let text = list["models"][1]["text"].as_str().unwrap();
    assert!(
        text.contains("pch.2") && !text.contains("NCH NMOS"),
        "{text}"
    );
    let e = fails(
        &mut s,
        "schematic.remove_mosfet_model",
        json!({ "name": "pch" }),
    );
    assert!(e.contains("M1"), "{e}");
    call(
        &mut s,
        "schematic.remove_mosfet_model",
        json!({ "name": "nch" }),
    );

    for (text, message) in [
        ("", "no NMOS or PMOS"),
        (".model d1 D(IS=1f)", "no NMOS or PMOS"),
        ("R1 a b 1k", "model library"),
        (".model x NMOS LEVEL=70", "not yet supported"),
        (".model x NMOS LEVEL=54 TNOIMOD=1", "not yet supported"),
        (
            ".model x NMOS LEVEL=49 VERSION=3.3 TOXX=1",
            "not yet supported",
        ),
        (".model x NMOS LEVEL=49 TOX={y}", "y"),
    ] {
        let e = fails(
            &mut s,
            "schematic.define_mosfet_model",
            json!({ "text": text }),
        );
        assert!(e.contains(message), "{text}: {e}");
    }
    // The document keeps its models.
    let saved = s.doc.to_json().unwrap();
    assert!(cc_doc::Document::from_json(&saved).unwrap() == s.doc);
}

#[test]
fn a_part_takes_its_size_and_the_model_the_rest() {
    let mut s = example();
    let set = "schematic.set_value";
    let e = fails(
        &mut s,
        set,
        json!({ "ref": "M1", "params": { "vto": 1.0 } }),
    );
    assert!(e.contains("n035"), "{e}");
    // Back to the part's own parameters and to the model again.
    call(&mut s, set, json!({ "ref": "M1", "value": "" }));
    assert_eq!(s.doc.schematic.components["M1"].value, None);
    call(
        &mut s,
        set,
        json!({ "ref": "M1", "params": { "vto": 1.0 } }),
    );
    let e = fails(&mut s, set, json!({ "ref": "M1", "value": "n035" }));
    assert!(e.contains("vto"), "{e}");
    call(
        &mut s,
        set,
        json!({ "ref": "M1", "value": "N035", "params": { "vto": null, "m": 2.0, "pd": 5e-6 } }),
    );
    let e = fails(&mut s, set, json!({ "ref": "M1", "value": "" }));
    assert!(e.contains("sets parameter m"), "{e}");
    let (i1, _) = currents(&mut s);
    let (one, _) = currents(&mut example());
    assert!((i1 / one - 2.0).abs() < 1e-6, "{i1} {one}");

    // A model that went missing (an edited file) or has no bin for the
    // size is reported on the part.
    let diagnosed = |s: &Session| match crate::convert::to_circuit(&s.doc) {
        Err(EngineError::Diagnosed {
            kind,
            subject,
            message,
        }) => (kind, subject, message),
        other => panic!("{:?}", other.map(|_| ())),
    };
    let mut lost = example();
    lost.doc.schematic.mos_models.clear();
    let (kind, subject, _) = diagnosed(&lost);
    assert!(kind == Diagnosis::MissingValue && subject == "M1");
    let mut binned = example();
    let text = TWO
        .replace("PMOS", "NMOS")
        .replace("NCH", "other")
        .replace("pch", "n035");
    call(
        &mut binned,
        "schematic.define_mosfet_model",
        json!({ "text": text, "name": "n035" }),
    );
    let (kind, subject, message) = diagnosed(&binned);
    assert!(kind == Diagnosis::BadValue && subject == "M2", "{message}");
    assert!(message.contains("no size range"), "{message}");
}

/// The numbers quoted in Exercise 31 of `docs/tr/BASLANGIC.md`.
#[test]
fn model_card_example_matches_the_guide() {
    let near = |(a, b): (f64, f64), (x, y): (f64, f64)| {
        assert!((a - x).abs() < 1e-6 && (b - y).abs() < 1e-6, "{a} {b}");
    };
    let set = |s: &mut Session, p: Value| {
        call(s, "schematic.set_value", p);
    };
    near(currents(&mut example()), (2.081e-3, 3.982e-3));
    // Question 1: the plain part knows only W/L.
    let mut s = example();
    set(&mut s, json!({ "ref": "M1", "value": "" }));
    set(&mut s, json!({ "ref": "M2", "value": "" }));
    near(currents(&mut s), (3.331e-3, 3.331e-3));
    // Question 2: a 1 µm channel.
    let mut s = example();
    let size = json!({ "l": 1e-6, "w": 1e-5 });
    set(&mut s, json!({ "ref": "M1", "params": size }));
    near(currents(&mut s), (3.083e-3, 3.982e-3));
    // Question 3: two in parallel.
    let mut s = example();
    set(&mut s, json!({ "ref": "M1", "params": { "m": 2.0 } }));
    near(currents(&mut s), (4.162e-3, 3.982e-3));
}

/// The numbers quoted in Exercise 33 of `docs/tr/BASLANGIC.md`.
#[test]
fn leakage_example_matches_the_guide() {
    // Drain currents (M1, M2) at gate voltage 0 and 1.2 V.
    let ends = |setup: Value, temp: f64| {
        let mut s = Session::new();
        let load = json!({ "name": "mos_leakage" });
        call(&mut s, "document.load_example", load);
        if setup.is_object() {
            call(&mut s, "schematic.set_value", setup);
        }
        let sweep = json!({
            "source": "V1", "start": 0.0, "stop": 1.2, "step": 0.02, "temp": temp
        });
        let dc = call(&mut s, "sim.run_dc", sweep);
        let at = |k: &str| {
            let v = dc["signals"][k].as_array().unwrap();
            let end = |x: Option<&Value>| x.unwrap().as_f64().unwrap();
            (end(v.first()), end(v.last()))
        };
        (at("id(m1)"), at("id(m2)"))
    };
    let near = |got: f64, want: f64| assert!((got / want - 1.0).abs() < 5e-3, "{got} {want}");
    let ((off1, on1), (off2, on2)) = ends(Value::Null, 27.0);
    near(off1, 1.35e-9);
    near(on1, 639e-6);
    near(off2, 0.459e-9);
    near(on2, 216e-6);
    // Question 1: the drain at 0.05 V no longer lowers the barrier.
    let low = json!({ "ref": "V2", "source": { "type": "dc", "value": 0.05 } });
    let ((off1, _), (off2, _)) = ends(low, 27.0);
    near(off1, 0.237e-9);
    near(off2, 0.240e-9);
    // Question 2: a hot chip.
    let ((off1, _), _) = ends(Value::Null, 85.0);
    near(off1, 8.69e-9);
    // Question 3: the isolation edge 0.2 µm from the gate.
    let edge = json!({ "ref": "M1", "params": { "sa": 2e-7, "sb": 2e-7 } });
    let ((off1, on1), _) = ends(edge, 27.0);
    near(off1, 0.559e-9);
    near(on1, 592e-6);
}

#[test]
fn bsim_decks_import_and_export() {
    for name in [
        "bsim3_inverter_tran",
        "bsim3_bins_dc",
        "bsim3_hot_op",
        "bsim4_inverter_tran",
        "bsim4_bins_dc",
        "bsim4_hot_op",
    ] {
        for tnom in ["", ".options tnom=50\n"] {
            // The last cards give no temperature of their own then.
            let mut text = golden(name).replace(".end\n", "");
            if !tnom.is_empty() {
                text = text.replace("TNOM=27", "");
            }
            text.push_str(tnom);
            text.push_str(".end\n");
            let deck = cc_spice_core::netlist::parse(&text).unwrap();
            let (doc, _) = spice_io::import(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!doc.schematic.mos_models.is_empty());
            let op = |c: &cc_spice_core::Circuit| {
                let mut c = c.clone();
                c.set_temperature(deck.circuit.temperature()).unwrap();
                cc_spice_core::run_op(&c).unwrap()
            };
            let want = op(&deck.circuit);
            let back = spice_io::export(&doc, false).unwrap().netlist;
            let again = cc_spice_core::netlist::parse(&back).unwrap().circuit;
            let here = crate::convert::to_circuit(&doc).unwrap();
            for c in [&here, &again] {
                let got = op(c);
                for n in doc.schematic.nets() {
                    let v = |o: &cc_spice_core::OpResult| {
                        o.node_voltages.get(&n.name.to_ascii_lowercase()).copied()
                    };
                    if let Some(w) = v(&want) {
                        let g = v(&got).unwrap();
                        assert!((g - w).abs() < 1e-9, "{name} {}: {g} vs {w}", n.name);
                    }
                }
            }
        }
    }
}
