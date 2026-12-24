use crate::{EngineError, Registry, Session};
use serde_json::{Value, json};

fn build_rc(reg: &Registry, s: &mut Session) {
    let steps = json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1",
            "source": { "type": "pulse", "v1": 0, "v2": 5, "delay": 0, "rise": 1e-9, "fall": 1e-9, "width": 1, "period": 0 } } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "value": "1k" } },
        { "command": "schematic.add_component", "params": { "kind": "capacitor", "value": "1u" } },
        { "command": "schematic.add_component", "params": { "kind": "ground" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "R1.1", "net": "in" } },
        { "command": "schematic.connect", "params": { "a": "R1.2", "b": "C1.1", "net": "out" } },
        { "command": "schematic.connect", "params": { "a": "C1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } }
    ]);
    reg.batch(s, &steps).unwrap();
}

#[test]
fn every_command_has_schemas_and_unique_id() {
    let reg = Registry::builtin();
    let mut ids: Vec<&str> = reg.list().iter().map(|c| c.id).collect();
    let n = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), n);
    for c in reg.list() {
        assert_eq!(c.input_schema["type"], "object", "{}", c.id);
        assert!(c.output_schema.is_object(), "{}", c.id);
        assert!(c.id.contains('.'), "{} must be namespaced", c.id);
    }
    for required in [
        "schematic.add_component",
        "schematic.connect",
        "sim.run_op",
        "sim.run_tran",
    ] {
        assert!(reg.get(required).is_some(), "{required}");
    }
}

#[test]
fn rc_vertical_slice_via_commands() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    let op = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap();
    assert!(op["node_voltages"]["out"].as_f64().unwrap().abs() < 1e-9);
    let tran = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 5e-3, "tstep": 1e-5, "max_points": 51 }),
        )
        .unwrap();
    assert_eq!(tran["points"], 51);
    let out = tran["signals"]["v(out)"].as_array().unwrap();
    let last = out.last().unwrap().as_f64().unwrap();
    assert!(
        (last - 5.0 * (1.0 - (-5.0f64).exp())).abs() < 1e-3,
        "{last}"
    );
    let png = reg
        .call(
            &mut s,
            "capture.render",
            &json!({ "view": "scope", "width": 64, "height": 48 }),
        )
        .unwrap();
    assert_eq!(png["backend"], "cpu-raster");
    let erc = reg.call(&mut s, "verify.erc", &Value::Null).unwrap();
    assert_eq!(erc["passed"], true, "{erc}");
}

#[test]
fn tran_reltol_trades_points_for_accuracy() {
    // A 20 us output step on a 10 us time constant: the error control adds
    // the internal steps, more of them for a tighter reltol, and the result
    // follows the analytic charging curve accordingly.
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    // 10 us time constant; the source steps 0 -> 5 V at t = 20 us (the
    // operating point at t = 0 has the capacitor empty).
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "C1", "value": "10n" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "source": { "type": "pulse", "v1": 0, "v2": 5, "delay": 2e-5,
                 "rise": 1e-7, "fall": 1e-7, "width": 1, "period": 0 } }),
    )
    .unwrap();
    let run = |s: &mut Session, extra: Value| {
        let mut p = json!({ "tstop": 2e-4, "tstep": 2e-5, "max_points": 1_000_000 });
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        let r = reg.call(s, "sim.run_tran", &p).unwrap();
        let t = floats(&r["time"]);
        let v = floats(&r["signals"]["v(out)"]);
        let worst = t
            .iter()
            .zip(&v)
            .filter(|(t, _)| **t > 2.02e-5)
            .map(|(t, v)| (v - 5.0 * (1.0 - (-(t - 2.005e-5) / 1e-5).exp())).abs())
            .fold(0.0, f64::max);
        (t.len(), worst)
    };
    let (n_default, err_default) = run(&mut s, json!({}));
    let (n_tight, err_tight) = run(&mut s, json!({ "reltol": 1e-5 }));
    assert!(
        n_default > 11 && n_tight > n_default,
        "{n_default} {n_tight}"
    );
    assert!(err_default < 2e-2, "{err_default}");
    assert!(
        err_tight < err_default / 10.0,
        "{err_tight} vs {err_default}"
    );
}

#[test]
fn tran_initial_conditions_via_commands() {
    // The RC fixture with the capacitor precharged to 4 V and the source
    // held at 0 V for the first 1 ms.
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "source": { "type": "pulse", "v1": 0, "v2": 5, "delay": 1e-3,
                 "rise": 1e-9, "fall": 1e-9, "width": 1, "period": 0 },
                 "params": { "ac_mag": null } }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "C1", "params": { "ic": 4 } }),
    )
    .unwrap();
    let v_out = |s: &mut Session, extra: Value, t: f64| {
        let mut p = json!({ "tstop": 1e-3, "tstep": 1e-5, "max_points": 1_000_000 });
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        let r = reg.call(s, "sim.run_tran", &p).unwrap();
        interp(&floats(&r["time"]), &floats(&r["signals"]["v(out)"]), t)
    };
    // Without uic the operating point empties the capacitor; ic is ignored.
    assert!(v_out(&mut s, json!({}), 0.0).abs() < 1e-9);
    // With uic it starts at 4 V and discharges through R1 into the source.
    for t in [0.0, 5e-4, 1e-3] {
        let expected = 4.0 * (-t / 1e-3_f64).exp();
        let got = v_out(&mut s, json!({ "uic": true }), t);
        assert!(
            (got - expected).abs() < 5e-3,
            "uic t={t}: {got} vs {expected}"
        );
    }
    // .ic on the net holds it during the operating point (names ignore case).
    let got = v_out(&mut s, json!({ "ic": { "OUT": 2.5 } }), 0.0);
    assert!((got - 2.5).abs() < 1e-5, "{got}");
    // The component ic wins over the net value under uic.
    let got = v_out(&mut s, json!({ "uic": true, "ic": { "out": 2.5 } }), 0.0);
    assert!((got - 4.0).abs() < 1e-5, "{got}");
    // A SPICE round trip keeps IC= and suggests uic + .ic.
    let deck = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap();
    let deck = deck["netlist"].as_str().unwrap();
    assert!(deck.to_ascii_lowercase().contains("ic=4"), "{deck}");
    let out = reg
        .call(
            &mut s,
            "document.import_spice",
            &json!({ "netlist": "rc\nV1 in 0 5\nR1 in out 1k\nC1 out 0 1u IC=3\n.ic v(out)=1\n.tran 10u 1m uic\n.end\n" }),
        )
        .unwrap();
    let params = &out["suggested_analysis"]["params"];
    assert_eq!(params["uic"], json!(true), "{out}");
    assert_eq!(params["ic"], json!({ "out": 1.0 }), "{out}");
    let doc = reg.call(&mut s, "document.export", &json!({})).unwrap();
    let doc: Value = serde_json::from_str(doc["json"].as_str().unwrap()).unwrap();
    assert_eq!(
        doc["schematic"]["components"]["C1"]["params"]["ic"],
        json!(3.0),
        "{doc}"
    );
    // Under uic, .ic node values become the ic of capacitors without IC=,
    // so the document alone reproduces the deck.
    reg.call(
        &mut s,
        "document.import_spice",
        &json!({ "netlist": "rc\nR1 a b 1k\nC1 a b 1u\nC2 b 0 1u\nC3 a 0 1u IC=7\n.ic v(a)=5 v(b)=2\n.tran 10u 1m uic\n.end\n" }),
    )
    .unwrap();
    let doc = reg.call(&mut s, "document.export", &json!({})).unwrap();
    let doc: Value = serde_json::from_str(doc["json"].as_str().unwrap()).unwrap();
    let ic = |r: &str| doc["schematic"]["components"][r]["params"]["ic"].clone();
    assert_eq!(
        (ic("C1"), ic("C2"), ic("C3")),
        (json!(3.0), json!(2.0), json!(7.0))
    );
    // Hostile input is rejected with a clear error.
    for bad in [
        json!({ "tstop": 1e-3, "uic": "yes" }),
        json!({ "tstop": 1e-3, "ic": [1, 2] }),
        json!({ "tstop": 1e-3, "ic": { "out": "high" } }),
        json!({ "tstop": 1e-3, "ic": { "out": 1, "OUT": 2 } }),
        json!({ "tstop": 1e-3, "ic": { "nowhere": 1 } }),
        json!({ "tstop": 1e-3, "ic": { "": 1 } }),
    ] {
        assert!(reg.call(&mut s, "sim.run_tran", &bad).is_err(), "{bad}");
    }
    assert!(
        reg.call(
            &mut s,
            "schematic.set_value",
            &json!({ "ref": "R1", "params": { "ic": 1 } })
        )
        .is_err()
    );
}

#[test]
fn matches_example_document() {
    let reg = Registry::builtin();
    let mut a = Session::new();
    build_rc(&reg, &mut a);
    let mut b = Session::new();
    reg.call(
        &mut b,
        "document.load_example",
        &json!({ "name": "rc_lowpass" }),
    )
    .unwrap();
    let ta = reg
        .call(&mut a, "sim.run_tran", &json!({ "tstop": 1e-3 }))
        .unwrap();
    let tb = reg
        .call(&mut b, "sim.run_tran", &json!({ "tstop": 1e-3 }))
        .unwrap();
    assert_eq!(ta, tb);
}

#[test]
fn undo_redo_and_atomic_failures() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "resistor", "value": "1k" }),
    )
    .unwrap();
    assert_eq!(s.doc.schematic.components.len(), 1);
    reg.call(&mut s, "edit.undo", &Value::Null).unwrap();
    assert!(s.doc.schematic.components.is_empty());
    reg.call(&mut s, "edit.redo", &Value::Null).unwrap();
    assert_eq!(s.doc.schematic.components.len(), 1);

    let before = s.doc.clone();
    let err = reg
        .batch(&mut s, &json!([
            { "command": "schematic.add_component", "params": { "kind": "capacitor", "value": "1u" } },
            { "command": "schematic.connect", "params": { "a": "C1.1", "b": "Q9.1" } }
        ]))
        .unwrap_err();
    assert!(matches!(err, EngineError::Batch { index: 1, .. }), "{err}");
    assert_eq!(s.doc, before);
}

#[test]
fn hostile_params_are_rejected() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    for (cmd, p) in [
        ("schematic.add_component", json!({ "kind": "transistor" })),
        ("schematic.add_component", json!({ "kind": "resistor" })),
        (
            "schematic.add_component",
            json!({ "kind": "resistor", "value": "abc" }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "resistor", "value": "1k", "extra": 1 }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "voltage_source" }),
        ),
        ("schematic.connect", json!({ "a": "nodot", "b": "x.1" })),
        ("sim.run_tran", json!({ "tstop": -1 })),
        ("sim.run_tran", json!({ "tstop": 1, "tstep": 1e-12 })),
        ("sim.run_tran", json!({ "tstop": 1e-3, "reltol": 0.5 })),
        ("sim.run_tran", json!({ "tstop": 1e-3, "reltol": "tight" })),
        ("sim.run_op", json!({})),
        ("capture.render", json!({ "view": "scope" })),
        (
            "capture.render",
            json!({ "view": "schematic", "width": 100000 }),
        ),
        ("edit.undo", json!({})),
        ("no.such_command", json!({})),
        (
            "document.open",
            json!({ "path": "/definitely/not/here.json" }),
        ),
    ] {
        assert!(reg.call(&mut s, cmd, &p).is_err(), "{cmd} {p}");
    }
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "resistor", "value": "1k" }),
    )
    .unwrap();
    let err = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap_err();
    assert_eq!(err.hint().unwrap().0, crate::Diagnosis::NoGround, "{err}");
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "ground" }),
    )
    .unwrap();
    let err = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap_err();
    assert!(err.to_string().contains("not connected"), "{err}");
}

#[test]
fn diode_dc_ac_and_set_value() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.batch(&mut s, &json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1", "value": "1",
            "params": { "ac_mag": 1 } } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R1", "value": "1k" } },
        { "command": "schematic.add_component", "params": { "kind": "diode", "ref": "D1", "params": { "is": 1e-14, "n": 1 } } },
        { "command": "schematic.add_component", "params": { "kind": "capacitor", "ref": "C1", "value": "1u" } },
        { "command": "schematic.add_component", "params": { "kind": "ground", "ref": "GND" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "R1.1", "net": "in" } },
        { "command": "schematic.connect", "params": { "a": "R1.2", "b": "D1.1", "net": "out" } },
        { "command": "schematic.connect", "params": { "a": "D1.1", "b": "C1.1" } },
        { "command": "schematic.connect", "params": { "a": "D1.2", "b": "GND.1" } },
        { "command": "schematic.connect", "params": { "a": "C1.2", "b": "GND.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND.1" } }
    ])).unwrap();
    let dc = reg
        .call(
            &mut s,
            "sim.run_dc",
            &json!({ "source": "V1", "start": 0, "stop": 5, "step": 1, "signals": ["v(out)"] }),
        )
        .unwrap();
    let vout: Vec<f64> = dc["signals"]["v(out)"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(vout.len(), 6);
    assert!(vout[5] > 0.6 && vout[5] < 0.75, "{vout:?}");
    assert!(vout.windows(2).all(|w| w[1] >= w[0]));

    let ac = reg
        .call(
            &mut s,
            "sim.run_ac",
            &json!({ "fstart": 1, "fstop": 1e6, "points": 5, "signals": ["v(out)"] }),
        )
        .unwrap();
    let mags = ac["signals"]["v(out)"]["mag_db"].as_array().unwrap();
    assert_eq!(mags.len(), ac["freq"].as_array().unwrap().len());
    assert!(mags.first().unwrap().as_f64().unwrap() > mags.last().unwrap().as_f64().unwrap());
    let png = reg
        .call(
            &mut s,
            "capture.render",
            &json!({ "view": "bode", "width": 40, "height": 30 }),
        )
        .unwrap();
    assert_eq!(png["mime"], "image/png");

    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "R1", "value": "2k" }),
    )
    .unwrap();
    assert_eq!(
        s.doc.schematic.components["R1"].value.as_deref(),
        Some("2k")
    );
    assert!(s.last_ac.is_none(), "results must be invalidated by edits");
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "params": { "ac_mag": null } }),
    )
    .unwrap();
    assert!(
        reg.call(&mut s, "sim.run_ac", &json!({ "fstart": 1, "fstop": 10 }))
            .is_err()
    );
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert!(
        reg.call(&mut s, "sim.run_ac", &json!({ "fstart": 1, "fstop": 10 }))
            .is_ok()
    );

    for (cmd, p) in [
        ("schematic.set_value", json!({ "ref": "R1", "value": "zz" })),
        (
            "schematic.set_value",
            json!({ "ref": "R1", "params": { "is": 1e-14 } }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "R1", "source": { "type": "dc", "value": 1 } }),
        ),
        ("schematic.set_value", json!({ "ref": "GND", "value": "1" })),
        (
            "schematic.set_value",
            json!({ "ref": "NOPE", "value": "1" }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "diode", "params": { "n": 0 } }),
        ),
        (
            "sim.run_dc",
            json!({ "source": "R1", "start": 0, "stop": 1, "step": 0.1 }),
        ),
        (
            "sim.run_dc",
            json!({ "source": "V1", "start": 0, "stop": 1, "step": 0 }),
        ),
        ("sim.run_ac", json!({ "fstart": 10, "fstop": 1 })),
        (
            "sim.run_ac",
            json!({ "fstart": 1, "fstop": 10, "signals": ["v(nowhere)"] }),
        ),
    ] {
        assert!(reg.call(&mut s, cmd, &p).is_err(), "{cmd} {p}");
    }
}

/// The scripts used by the student guide (docs/tr/BASLANGIC.md) must keep
/// working and keep producing the numbers quoted there.
#[test]
fn guide_example_scripts_run_and_match_the_guide() {
    let reg = Registry::builtin();

    let mut s = Session::default();
    let rect: Value = serde_json::from_str(include_str!(
        "../../../examples/scripts/half_wave_rectifier.json"
    ))
    .unwrap();
    let out = reg.batch(&mut s, &rect).unwrap();
    let tran = out["results"].as_array().unwrap().last().unwrap().clone();
    let v: Vec<f64> = tran["signals"]["v(out)"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    let peak = v.iter().copied().fold(f64::MIN, f64::max);
    let low = v.iter().skip(1).copied().fold(f64::MAX, f64::min);
    assert!((9.1..9.4).contains(&peak), "peak {peak}");
    assert!((7.9..8.1).contains(&low), "valley {low}");

    let mut s = Session::default();
    let ac: Value =
        serde_json::from_str(include_str!("../../../examples/scripts/rc_lowpass_ac.json")).unwrap();
    let out = reg.batch(&mut s, &ac).unwrap();
    let r = out["results"].as_array().unwrap().last().unwrap().clone();
    let db = r["signals"]["v(out)"]["mag_db"][1].as_f64().unwrap();
    let ph = r["signals"]["v(out)"]["phase_deg"][1].as_f64().unwrap();
    assert!((db + 1.445).abs() < 0.01, "{db}");
    assert!((ph + 32.14).abs() < 0.05, "{ph}");
}

#[test]
fn move_and_disconnect_are_undoable_and_validated() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    reg.call(
        &mut s,
        "schematic.move_component",
        &json!({ "ref": "R1", "x": 12.0, "y": -4.0 }),
    )
    .unwrap();
    assert_eq!(s.doc.schematic.components["R1"].position, (12.0, -4.0));
    reg.call(&mut s, "edit.undo", &Value::Null).unwrap();
    assert_ne!(s.doc.schematic.components["R1"].position, (12.0, -4.0));

    // Hostile coordinates are rejected by the schema or the model.
    for bad in [
        json!({ "ref": "R1", "x": 1e9, "y": 0 }),
        json!({ "ref": "R1", "x": 0 }),
        json!({ "ref": "Q7", "x": 0, "y": 0 }),
    ] {
        assert!(
            reg.call(&mut s, "schematic.move_component", &bad).is_err(),
            "{bad}"
        );
    }

    let n = s.doc.schematic.connections.len();
    let out = reg
        .call(
            &mut s,
            "schematic.disconnect",
            &json!({ "a": "C1.1", "b": "R1.2" }),
        )
        .unwrap();
    assert_eq!(out["removed"], 1);
    assert_eq!(s.doc.schematic.connections.len(), n - 1);
    assert!(
        reg.call(
            &mut s,
            "schematic.disconnect",
            &json!({ "a": "C1.1", "b": "R1.2" })
        )
        .is_err()
    );
    assert!(
        reg.call(
            &mut s,
            "schematic.connect",
            &json!({ "a": "R1.1", "b": "R1.1" })
        )
        .is_err()
    );

    let out = reg
        .call(
            &mut s,
            "schematic.add_component",
            &json!({ "kind": "resistor", "value": "2k", "x": 3.0, "y": 4.0 }),
        )
        .unwrap();
    let r = out["ref"].as_str().unwrap();
    assert_eq!(s.doc.schematic.components[r].position, (3.0, 4.0));
}

#[test]
fn group_edits_copy_paste_and_wire_corners_are_commands() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    let netlist = |s: &mut Session| {
        reg.call(s, "document.export_spice", &Value::Null).unwrap()["netlist"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let before = netlist(&mut s);
    // Bend points change the drawing, never the circuit.
    let out = reg
        .call(
            &mut s,
            "schematic.set_wire_corners",
            &json!({ "a": "C1.1", "b": "R1.2", "corners": [[4, 6], [9, 6]] }),
        )
        .unwrap();
    assert_eq!(out["wires"], 1);
    let wire = |s: &Session| {
        s.doc
            .schematic
            .connections
            .iter()
            .find(|k| k.a.to_string() == "R1.2")
            .unwrap()
            .corners
            .clone()
    };
    assert_eq!(wire(&s), [(9.0, 6.0), (4.0, 6.0)]);
    assert_eq!(netlist(&mut s), before);
    for bad in [
        json!({ "a": "C1.1", "b": "R1.2", "corners": [[4]] }),
        json!({ "a": "C1.1", "b": "R1.2", "corners": [[4, 6, 8]] }),
        json!({ "a": "C1.1", "b": "R1.2", "corners": [[1e9, 0]] }),
        json!({ "a": "C1.1", "b": "R1.2", "corners": vec![[0, 0]; 65] }),
        json!({ "a": "C1.1", "b": "V1.1", "corners": [] }),
    ] {
        assert!(
            reg.call(&mut s, "schematic.set_wire_corners", &bad)
                .is_err(),
            "{bad}"
        );
    }
    // A wire drawn with corners is one undoable step.
    reg.call(
        &mut s,
        "schematic.disconnect",
        &json!({ "a": "V1.2", "b": "GND1.1" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.connect",
        &json!({ "a": "V1.2", "b": "GND1.1", "corners": [[0, 9]] }),
    )
    .unwrap();
    assert_eq!(
        s.doc.schematic.connections.last().unwrap().corners,
        [(0.0, 9.0)]
    );
    assert_eq!(netlist(&mut s), before);

    // Move, turn and copy the RC pair as a group.
    let pair = json!(["R1", "C1"]);
    let r1 = s.doc.schematic.components["R1"].position;
    reg.call(
        &mut s,
        "schematic.move_components",
        &json!({ "refs": pair, "dx": 3, "dy": -2 }),
    )
    .unwrap();
    assert_eq!(
        s.doc.schematic.components["R1"].position,
        (r1.0 + 3.0, r1.1 - 2.0)
    );
    assert_eq!(wire(&s), [(12.0, 4.0), (7.0, 4.0)]);
    reg.call(
        &mut s,
        "schematic.rotate_components",
        &json!({ "refs": pair }),
    )
    .unwrap();
    assert_eq!(s.doc.schematic.components["C1"].rotation, 90);
    reg.call(&mut s, "edit.undo", &Value::Null).unwrap();
    assert_eq!(s.doc.schematic.components["C1"].rotation, 0);

    let clip = reg
        .call(
            &mut s,
            "schematic.copy",
            &json!({ "refs": ["V1", "R1", "C1", "GND1"] }),
        )
        .unwrap()["clip"]
        .clone();
    let revision = s.revision;
    let out = reg
        .call(
            &mut s,
            "schematic.paste",
            &json!({ "clip": clip, "dx": 0, "dy": 30 }),
        )
        .unwrap();
    assert_ne!(s.revision, revision);
    assert_eq!(out["renamed"]["R1"], "R2");
    assert_eq!(out["renamed"]["V1"], "V2");
    assert_eq!(out["refs"].as_array().unwrap().len(), 4);
    assert_eq!(s.doc.schematic.components.len(), 8);
    // The copy is a second, separate RC circuit: two "out" nets would
    // short them, so the copy's labels are dropped.
    let nets = s.doc.schematic.nets();
    assert_eq!(nets.iter().filter(|n| n.name == "out").count(), 1);
    assert!(
        nets.iter()
            .any(|n| n.pins.iter().any(|p| p.to_string() == "R2.2"))
    );
    let op = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap();
    assert!(op["branch_currents"].get("v2").is_some(), "{op}");
    assert!(op["node_voltages"].get("n2").is_some(), "{op}");
    // Hostile clips change nothing.
    for bad in [
        json!({ "clip": { "format": "other", "components": [] } }),
        json!({ "clip": { "format": "circuitcraft.clip" } }),
        json!({ "clip": { "format": "circuitcraft.clip", "components": "R1" } }),
        json!({ "clip": clip, "dx": 1e9 }),
        json!({ "clip": clip, "dx": 9990, "dy": 0 }),
    ] {
        let n = s.doc.schematic.components.len();
        assert!(reg.call(&mut s, "schematic.paste", &bad).is_err(), "{bad}");
        assert_eq!(s.doc.schematic.components.len(), n);
    }
    // Removing the copy as a group, then undoing it.
    let copy = json!(["V2", "R2", "C2", "GND2"]);
    let out = reg
        .call(
            &mut s,
            "schematic.remove_components",
            &json!({ "refs": copy }),
        )
        .unwrap();
    assert_eq!(out["removed"].as_array().unwrap().len(), 4);
    assert_eq!(s.doc.schematic.components.len(), 4);
    reg.call(&mut s, "edit.undo", &Value::Null).unwrap();
    assert_eq!(s.doc.schematic.components.len(), 8);
    for (id, bad) in [
        (
            "schematic.move_components",
            json!({ "refs": ["R1", "X9"], "dx": 1, "dy": 0 }),
        ),
        (
            "schematic.move_components",
            json!({ "refs": [], "dx": 1, "dy": 0 }),
        ),
        ("schematic.rotate_components", json!({ "refs": ["nope"] })),
        ("schematic.remove_components", json!({ "refs": [1, 2] })),
        ("schematic.copy", json!({ "refs": [] })),
    ] {
        assert!(reg.call(&mut s, id, &bad).is_err(), "{id} {bad}");
    }
}

#[test]
fn documents_with_hostile_positions_are_rejected() {
    let mut doc = cc_doc::Document::default();
    doc.schematic
        .add_component(
            cc_doc::ComponentKind::Resistor,
            None,
            Some("1k".into()),
            None,
        )
        .unwrap();
    let mut text = serde_json::to_value(&doc).unwrap();
    text["schematic"]["components"]["R1"]["position"] = json!([1e30, 0.0]);
    let parsed: cc_doc::Document = serde_json::from_value(text).unwrap();
    assert!(parsed.schematic.validate().is_err());
}

#[test]
fn rotation_moves_pins_and_round_trips() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    let pin = |s: &Session| {
        let c = &s.doc.schematic.components["R1"];
        let sym = cc_pcb_geom::symbol::builtin("resistor").unwrap();
        let p = sym.pins.iter().find(|p| p.name == "1").unwrap();
        c.place((p.at.x, p.at.y))
    };
    let before = pin(&s);
    let out = reg
        .call(
            &mut s,
            "schematic.rotate_component",
            &json!({ "ref": "R1" }),
        )
        .unwrap();
    assert_eq!(out["rotation"], 90);
    let after = pin(&s);
    assert_ne!(before, after);
    // Four quarter turns bring the pin back.
    for _ in 0..3 {
        reg.call(
            &mut s,
            "schematic.rotate_component",
            &json!({ "ref": "R1" }),
        )
        .unwrap();
    }
    assert_eq!(s.doc.schematic.components["R1"].rotation, 0);
    assert_eq!(pin(&s), before);
    for bad in [
        json!({ "ref": "R1", "rotation": 45 }),
        json!({ "ref": "R1", "rotation": 70000 }),
    ] {
        assert!(
            reg.call(&mut s, "schematic.rotate_component", &bad)
                .is_err(),
            "{bad}"
        );
    }
    // Rotation survives save/load, and a hostile value is rejected on load.
    reg.call(
        &mut s,
        "schematic.rotate_component",
        &json!({ "ref": "C1", "rotation": 270 }),
    )
    .unwrap();
    let text = s.doc.to_json().unwrap();
    let back = cc_doc::Document::from_json(&text).unwrap();
    assert_eq!(back.schematic.components["C1"].rotation, 270);
    let bad = text.replace("\"rotation\": 270", "\"rotation\": 45");
    assert_ne!(bad, text);
    assert!(cc_doc::Document::from_json(&bad).is_err());
    // Simulation results do not depend on drawing rotation.
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    assert!(op.is_object());
}

/// Reads an ngspice golden table: header names and rows of numbers.
fn golden(name: &str) -> (Vec<String>, Vec<Vec<f64>>) {
    let path = format!(
        "{}/../spice-core/tests/golden/{name}.ngspice.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let header: Vec<String> = lines
        .next()
        .unwrap()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let rows = lines
        .map(|l| l.split_whitespace().map(|v| v.parse().unwrap()).collect())
        .collect();
    (header, rows)
}

/// Compares the harmonics of `sim.run_fourier` with those of a `.four`
/// golden; the error is against the fundamental. Returns the rows checked.
fn check_harmonics(name: &str, res: &Value, tol: f64) -> usize {
    let path = format!(
        "{}/../spice-core/tests/golden/{name}.ngspice.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let rows: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split_whitespace().collect())
        .collect();
    for row in &rows {
        let signal = &res["signals"][row[0].to_ascii_lowercase()];
        assert!(signal.is_object(), "{name}: no {}", row[0]);
        let first = signal["harmonics"][0]["magnitude"].as_f64().unwrap();
        let (order, expected): (usize, f64) = (row[1].parse().unwrap(), row[3].parse().unwrap());
        let got = match order {
            0 => &signal["dc"],
            k => &signal["harmonics"][k - 1]["magnitude"],
        };
        let got = got.as_f64().unwrap();
        assert!(
            (got - expected).abs() <= tol * first,
            "{name} {} harmonic {order}: {got} vs {expected}",
            row[0]
        );
    }
    rows.len()
}

/// Compares `sim.measure` with the `.meas` values of a golden; the
/// tolerance is relative. Returns the measurements checked.
fn check_measures(name: &str, res: &Value, tol: f64) -> usize {
    let path = format!(
        "{}/../spice-core/tests/golden/{name}.ngspice.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let results = res["results"].as_array().unwrap();
    let mut checked = 0;
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let (key, want) = line.split_once(' ').unwrap();
        let want: f64 = want.parse().unwrap();
        let got = results.iter().find(|r| r["name"] == key).unwrap();
        let value = got["value"]
            .as_f64()
            .unwrap_or_else(|| panic!("{name} {got}"));
        assert!(
            (value / want - 1.0).abs() <= tol,
            "{name} {key}: {value} vs {want}"
        );
        checked += 1;
    }
    assert_eq!(checked, results.len());
    checked
}

fn interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    if xs.len() > 1 && xs[0] > xs[xs.len() - 1] {
        // A falling sweep: the same points, rising.
        let (rx, ry): (Vec<f64>, Vec<f64>) = xs.iter().zip(ys).rev().unzip();
        return interp(&rx, &ry, x);
    }
    let i = xs.partition_point(|v| *v < x).clamp(1, xs.len() - 1);
    let (x0, x1, y0, y1) = (xs[i - 1], xs[i], ys[i - 1], ys[i]);
    if x1 == x0 {
        y1
    } else {
        y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    }
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

/// Every teaching example loads, validates, runs its suggested analysis and
/// agrees with the ngspice golden output of the equivalent netlist.
#[test]
fn examples_match_ngspice_goldens() {
    let reg = Registry::builtin();
    let listed = reg
        .call(&mut Session::new(), "document.list_examples", &json!({}))
        .unwrap();
    assert_eq!(
        listed["examples"].as_array().unwrap().len(),
        crate::examples::NAMES.len()
    );

    for (example, golden_name, x_key) in [
        ("rc_lowpass", None, "time"),
        ("rc_discharge", Some("cap_discharge_uic"), "time"),
        ("voltage_divider", None, ""),
        ("led_resistor", None, ""),
        ("half_wave_rectifier", Some("rectifier"), "time"),
        ("rlc_ringing", Some("rlc_ring"), "time"),
        ("diode_iv", Some("diode_dc"), "sweep"),
        ("diode_thermometer", Some("diode_temp_sweep"), "sweep"),
        ("diode_recovery", Some("diode_recovery"), "time"),
        ("zener_regulator", Some("zener_regulator"), "sweep"),
        ("ce_amplifier", Some("bjt_ce_amplifier"), "time"),
        ("class_ab_stage", Some("four_class_ab_parts"), ""),
        ("cmos_inverter", Some("cmos_inverter_parts"), "sweep"),
        ("opamp_inverting", Some("opamp_inverting_tran"), "time"),
        ("opamp_slew", Some("opamp_slew_parts"), "time"),
        ("am_modulator", Some("behav_am_parts"), "time"),
        ("soft_limiter", Some("behav_limiter_parts"), "time"),
        ("mos_body_effect", Some("mos_body_parts"), "sweep"),
        (
            "mos_short_channel",
            Some("mos3_short_channel_parts"),
            "sweep",
        ),
        ("mos_model_card", Some("bsim3_sizes_parts"), "sweep"),
        ("mos_leakage", Some("bsim4_leakage_parts"), "sweep"),
        ("split_supply", None, ""),
        ("relay_lamp", None, "time"),
        ("live_panel", None, ""),
        ("uno_panel", None, "time"),
        ("uno_bus_dac", None, "time"),
        ("blue_pill_panel", None, "time"),
    ] {
        let mut s = Session::new();
        let out = reg
            .call(&mut s, "document.load_example", &json!({ "name": example }))
            .unwrap();
        s.doc.schematic.validate().unwrap();
        let cmd = out["suggested_analysis"]["command"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut params = out["suggested_analysis"]["params"].clone();
        if cmd == "sim.run_tran" {
            params["max_points"] = json!(1_000_000);
        }
        let res = reg
            .call(&mut s, &cmd, &params)
            .unwrap_or_else(|e| panic!("{example}: {e}"));
        if cmd == "sim.run_fourier" {
            check_harmonics(golden_name.unwrap(), &res, 1e-5);
            continue;
        }
        let Some(g) = golden_name else {
            if example == "led_resistor" {
                // Default LED model against ngspice (`led_op.cir`).
                let (header, rows) = golden("led_op");
                let col = header.iter().position(|h| h == "v(a)").unwrap();
                let v = res["node_voltages"]["a"].as_f64().unwrap();
                assert!((v - rows[0][col]).abs() < 1e-6, "{v} vs {}", rows[0][col]);
                // A red LED drops ~1.9 V; ~9.4 mA flows through R1 and LED1.
                assert!((1.8..2.0).contains(&v), "{v}");
                let i = res["branch_currents"]["led1"].as_f64().unwrap();
                assert!((i - (5.0 - v) / 330.0).abs() < 1e-9, "{i}");
            } else if example == "voltage_divider" {
                // 5 V * 10k / 14.7k.
                let v = res["node_voltages"]["out"].as_f64().unwrap();
                assert!((v - 5.0 * 10.0 / 14.7).abs() < 1e-6, "{v}");
            } else if example == "relay_lamp" {
                relay_lamp_story(&res);
            } else if example == "live_panel" {
                // Every switch open: only nanoamps leak, nothing is lit.
                let v = &res["node_voltages"];
                assert!(v["led"].as_f64().unwrap() < 1.3, "{v}");
                assert!(v["lamp"].as_f64().unwrap().abs() < 1e-6, "{v}");
                assert!(v["coil"].as_f64().unwrap().abs() < 1e-3, "{v}");
            } else if example == "uno_panel" {
                // The board answers; 2.5 V on A0 reads as mid-scale.
                let board = &res["mcu"]["U1"];
                assert_eq!(board["serial"], "512\r\n", "{board}");
                assert_eq!(board["pins"]["D2"], "pullup");
                assert_eq!(board["pins"]["D8"], "low");
            } else if example == "uno_bus_dac" {
                // PORTD at 5 ms / 8 us = 625 = 2 · 256 + 113 steps.
                assert_eq!(res["mcu"]["U1"]["pins"]["D0"], "low", "{}", res["mcu"]);
            } else if example == "blue_pill_panel" {
                // 1.65 V on PA0 is half of 3.3 V.
                let board = &res["mcu"]["U1"];
                assert_eq!(board["serial"], "2048 1650\r\n", "{board}");
                assert_eq!(board["pins"]["PB12"], "pullup");
                assert_eq!(board["pins"]["PB15"], "low");
            } else if example == "split_supply" {
                // Thevenin 4 V behind 10k || 20k, loaded by 10k: 2.4 V.
                let v = &res["node_voltages"];
                assert!((v["out"].as_f64().unwrap() - 2.4).abs() < 1e-6, "{v}");
                assert!((v["+12v"].as_f64().unwrap() - 12.0).abs() < 1e-9, "{v}");
                assert!((v["-12v"].as_f64().unwrap() + 12.0).abs() < 1e-9, "{v}");
            } else {
                // RC step: 5 V * (1 - exp(-t / 1 ms)).
                let t = floats(&res["time"]);
                let v = floats(&res["signals"]["v(out)"]);
                for tt in [5e-4, 1e-3, 2e-3, 4e-3] {
                    let want = 5.0 * (1.0 - (-tt / 1e-3_f64).exp());
                    let got = interp(&t, &v, tt);
                    assert!(
                        (got - want).abs() < 5e-3,
                        "{example} at {tt}: {got} vs {want}"
                    );
                }
            }
            continue;
        };
        let (header, rows) = golden(g);
        let xs = floats(&res[x_key]);
        let mut checked = 0;
        for (col, name) in header.iter().enumerate().skip(1) {
            let Some(ys) = res["signals"].get(name) else {
                continue;
            };
            let ys = floats(ys);
            let peak = rows
                .iter()
                .map(|r| r[col].abs())
                .fold(0.0, f64::max)
                .max(1e-9);
            // Every point of a short sweep, every 7th of a long one.
            for r in rows.iter().step_by(if rows.len() > 100 { 7 } else { 1 }) {
                let got = interp(&xs, &ys, r[0]);
                assert!(
                    (got - r[col]).abs() <= 2e-3 * peak,
                    "{example} {name} at {}: engine {got} vs ngspice {}",
                    r[0],
                    r[col]
                );
                checked += 1;
            }
        }
        assert!(checked > 20, "{example}: only {checked} points compared");
        if example == "diode_iv" {
            // The diode current is reported directly (anode to cathode) and
            // equals the current delivered by the source.
            let id = floats(&res["signals"]["i(d1)"]);
            let iv = floats(&res["signals"]["i(v1)"]);
            let ir = floats(&res["signals"]["i(r1)"]);
            for k in 0..id.len() {
                assert!(
                    (id[k] + iv[k]).abs() < 1e-9 && (id[k] - ir[k]).abs() < 1e-9,
                    "{k}"
                );
            }
            assert!(id.last().unwrap() > &0.03, "forward current at 5 V");
        }
    }
}

/// The numbers quoted in Exercise 11 of `docs/tr/BASLANGIC.md`.
#[test]
fn ce_amplifier_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "ce_amplifier" }),
        )
        .unwrap();
    assert_eq!(out["suggested_analysis"]["view"], "voltages");
    assert_eq!(s.doc.schematic.components["Q1"].kind.as_str(), "npn");
    // Bias point: v(b) 2.05 V, v(e) 1.38 V, v(c) 5.53 V, IC 1.38 mA,
    // IB 7.0 µA (beta ≈ 197).
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let v = |n: &str| op["node_voltages"][n].as_f64().unwrap();
    let i = |n: &str| op["branch_currents"][n].as_f64().unwrap();
    for (n, want) in [("b", 2.05), ("e", 1.38), ("c", 5.53)] {
        assert!((v(n) - want).abs() < 5e-3, "v({n}) = {}", v(n));
    }
    assert!((i("ic(q1)") - 1.38e-3).abs() < 5e-6, "{}", i("ic(q1)"));
    assert!((i("ib(q1)") - 7.0e-6).abs() < 0.05e-6, "{}", i("ib(q1)"));
    assert!((196.0..198.0).contains(&(i("ic(q1)") / i("ib(q1)"))));
    // Terminal currents balance: ie = -(ic + ib).
    assert!((i("ie(q1)") + i("ic(q1)") + i("ib(q1)")).abs() < 1e-12);

    // Transient: 0.4 V peak-to-peak in, 1.83 V out, gain about 4.6.
    let swing = |s: &mut Session| {
        let res = reg
            .call(s, "sim.run_tran", &json!({ "tstop": 0.003, "tstep": 1e-5 }))
            .unwrap();
        let t = floats(&res["time"]);
        let c = floats(&res["signals"]["v(c)"]);
        let after: Vec<f64> = t
            .iter()
            .zip(&c)
            .filter(|(t, _)| **t >= 1e-3)
            .map(|(_, v)| *v)
            .collect();
        let max = after.iter().copied().fold(f64::MIN, f64::max);
        let min = after.iter().copied().fold(f64::MAX, f64::min);
        (min, max)
    };
    let (min, max) = swing(&mut s);
    assert!(((max - min) - 1.83).abs() < 0.01, "{min} .. {max}");
    assert!(((max - min) / 0.4 - 4.58).abs() < 0.03);

    // Question 2: 1 V in; the upper half still follows the gain (+4.6 V)
    // but the lower half is clipped near 2.2 V (saturation).
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "source": {
            "type": "sine", "offset": 0.0, "amplitude": 1.0, "freq": 1e3,
            "delay": 0.0, "damping": 0.0
        } }),
    )
    .unwrap();
    let (min, max) = swing(&mut s);
    assert!((max - 5.53 - 4.6).abs() < 0.1, "{max}");
    assert!((min - 2.2).abs() < 0.05, "{min}");

    // Question 3: halving BF moves v(c) only from 5.53 V to 5.79 V.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "Q1", "params": { "bf": 100 } }),
    )
    .unwrap();
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let vc = op["node_voltages"]["c"].as_f64().unwrap();
    assert!((vc - 5.79).abs() < 5e-3, "{vc}");
}

/// Subcircuit models: define, place, wire, simulate and export.
#[test]
fn subcircuit_commands_define_place_wire_and_simulate() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let call = |s: &mut Session, cmd: &str, p: Value| reg.call(s, cmd, &p);
    let lib = "* two-resistor divider with a local diode clamp\n\
               .subckt half a b\nR1 a mid 1k\nR2 mid b 1k\nX1 mid b clamp\n.ends\n\
               .subckt clamp p q\nD1 p q dc\n.model dc D(IS=1e-14)\n.ends\n";
    let out = call(
        &mut s,
        "schematic.define_subcircuit",
        json!({ "text": lib }),
    )
    .unwrap();
    assert_eq!(
        out,
        json!({ "name": "half", "pins": ["a", "b"], "params": [], "replaced": false })
    );
    let placed = call(
        &mut s,
        "schematic.add_component",
        json!({ "kind": "subcircuit", "value": "HALF" }),
    )
    .unwrap();
    assert_eq!(placed["pins"], json!(["X1.a", "X1.b"]));
    for (cmd, p) in [
        (
            "schematic.add_component",
            json!({ "kind": "voltage_source", "ref": "V1", "source": { "type": "dc", "value": 5.0 } }),
        ),
        (
            "schematic.add_component",
            json!({ "kind": "ground", "ref": "GND1" }),
        ),
        (
            "schematic.connect",
            json!({ "a": "V1.1", "b": "X1.a", "net": "in" }),
        ),
        ("schematic.connect", json!({ "a": "V1.2", "b": "GND1.1" })),
        ("schematic.connect", json!({ "a": "X1.b", "b": "GND1.1" })),
    ] {
        call(&mut s, cmd, p).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    }
    let op = call(&mut s, "sim.run_op", json!({})).unwrap();
    let mid = op["node_voltages"]["x1.mid"].as_f64().unwrap();
    assert!((0.55..0.7).contains(&mid), "{mid}");
    assert!(op["branch_currents"].get("x1.r1").is_some(), "{op}");
    // The exported deck keeps the block as an `X` card with its model
    // text, and runs the same.
    let deck = call(&mut s, "document.export_spice", json!({})).unwrap();
    let text = deck["netlist"].as_str().unwrap().to_owned();
    assert!(
        text.contains("\nx1 in 0 half\n") && text.contains("\n.subckt clamp p q\n"),
        "{text}"
    );
    let flat = cc_spice_core::netlist::parse(&text).unwrap();
    let again = cc_spice_core::run_op(&flat.circuit).unwrap();
    assert!((again.node_voltages["x1.mid"] - mid).abs() < 1e-9);
    // Listing, replacing with other pins while used, removing.
    let listed = call(
        &mut s,
        "schematic.list_subcircuits",
        json!({ "include_text": true }),
    )
    .unwrap();
    assert_eq!(listed["subcircuits"][0]["used_by"], json!(["X1"]));
    assert_eq!(listed["subcircuits"][0]["text"], json!(lib));
    let other = ".subckt half a b c\nR1 a b 1\nR2 b c 1\n.ends\n";
    let err = call(
        &mut s,
        "schematic.define_subcircuit",
        json!({ "text": other }),
    )
    .unwrap_err();
    assert!(err.to_string().contains("used by X1"), "{err}");
    assert!(
        call(
            &mut s,
            "schematic.remove_subcircuit",
            json!({ "name": "half" })
        )
        .is_err()
    );
    // A block may switch to another definition with the same pins.
    call(
        &mut s,
        "schematic.define_subcircuit",
        json!({ "text": ".subckt full a b\nR1 a b 2k\n.ends\n" }),
    )
    .unwrap();
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "X1", "value": "full" }),
    )
    .unwrap();
    let op = call(&mut s, "sim.run_op", json!({})).unwrap();
    assert!((op["branch_currents"]["x1.r1"].as_f64().unwrap() - 2.5e-3).abs() < 1e-12);
    call(
        &mut s,
        "schematic.remove_subcircuit",
        json!({ "name": "half" }),
    )
    .unwrap();
    // Model texts are checked before they are stored.
    for (text, why) in [
        ("R1 a b 1k\n", "only .subckt definitions"),
        ("* nothing\n", "no .subckt"),
        (
            ".subckt a p\nR1 p 0 1\n.ends\n.subckt b p\nR1 p 0 1\n.ends\n",
            "several subcircuits",
        ),
        (
            ".subckt a p\nQ1 p p 0 nomodel\n.ends\n",
            "unknown transistor model",
        ),
        (".subckt a p.q\nR1 p.q 0 1\n.ends\n", "no dots"),
        (".subckt a p\nX1 p a\n.ends\n", "contains itself"),
    ] {
        let err = call(
            &mut s,
            "schematic.define_subcircuit",
            json!({ "text": text }),
        )
        .unwrap_err();
        assert!(err.to_string().contains(why), "{text:?}: {err}");
    }
    let err = call(
        &mut s,
        "schematic.add_component",
        json!({ "kind": "subcircuit", "value": "nosuch" }),
    )
    .unwrap_err();
    assert!(err.to_string().contains("define it first"), "{err}");
    // An unwired block pin is a node of its own, as in SPICE.
    call(
        &mut s,
        "schematic.define_subcircuit",
        json!({ "text": ".subckt tee a b c\nR1 a b 1k\nR2 b c 1k\n.ends\n" }),
    )
    .unwrap();
    call(
        &mut s,
        "schematic.add_component",
        json!({ "kind": "subcircuit", "ref": "X2", "value": "tee" }),
    )
    .unwrap();
    call(
        &mut s,
        "schematic.connect",
        json!({ "a": "V1.1", "b": "X2.a" }),
    )
    .unwrap();
    call(
        &mut s,
        "schematic.connect",
        json!({ "a": "X2.c", "b": "GND1.1" }),
    )
    .unwrap();
    let op = call(&mut s, "sim.run_op", json!({})).unwrap();
    assert!(
        (op["node_voltages"]["x2.b"].as_f64().unwrap() - 2.5).abs() < 1e-6,
        "{op}"
    );
}

/// Gain (dB), phase (°) and the -3 dB frequency of an AC result signal.
fn bode(res: &Value, signal: &str) -> (Vec<f64>, Vec<f64>, Vec<f64>, f64) {
    let f = floats(&res["freq"]);
    let db = floats(&res["signals"][signal]["mag_db"]);
    let ph = floats(&res["signals"][signal]["phase_deg"]);
    let target = db[0] - 3.0103;
    let k = (1..f.len()).find(|&k| db[k] < target).unwrap();
    // Interpolate on log f.
    let t = (db[k - 1] - target) / (db[k - 1] - db[k]);
    let f3 = (f[k - 1].ln() + t * (f[k].ln() - f[k - 1].ln())).exp();
    (f, db, ph, f3)
}

/// Guide section 8: copy the RC stage, paste it, wire the copy behind the
/// first stage (one wire with a corner) and compare the Bode plots.
#[test]
fn two_stage_rc_from_copy_and_paste_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "rc_lowpass" }),
    )
    .unwrap();
    let clip = reg
        .call(&mut s, "schematic.copy", &json!({ "refs": ["R1", "C1"] }))
        .unwrap()["clip"]
        .clone();
    let out = reg
        .call(
            &mut s,
            "schematic.paste",
            &json!({ "clip": clip, "dx": 22, "dy": 0 }),
        )
        .unwrap();
    assert_eq!(out["renamed"], json!({ "C1": "C2", "R1": "R2" }));
    let steps = json!([
        { "command": "schematic.connect", "params": { "a": "C1.1", "b": "R2.1", "corners": [[20, -9]] } },
        { "command": "schematic.connect", "params": { "a": "C2.2", "b": "GND1.1" } },
        { "command": "schematic.label_wire", "params": { "a": "R2.2", "b": "C2.1", "net": "out2" } }
    ]);
    reg.batch(&mut s, &steps).unwrap();
    let ac = reg
        .call(
            &mut s,
            "sim.run_ac",
            &json!({ "fstart": 1, "fstop": 1e6, "points": 50, "signals": ["v(out)", "v(out2)"] }),
        )
        .unwrap();
    // Two equal loaded stages: H = 1 / (1 + 3sRC + (sRC)^2).
    let (f, db, _, f3) = bode(&ac, "v(out2)");
    assert!((f3 - 59.56).abs() < 0.3, "{f3}");
    let at = |hz: f64| {
        let k = f.iter().position(|&x| (x / hz - 1.0).abs() < 1e-6).unwrap();
        db[k]
    };
    assert!((at(100.0) + 5.93).abs() < 0.01, "{}", at(100.0));
    assert!((at(1000.0) + 32.64).abs() < 0.01, "{}", at(1000.0));
    // The first stage, now loaded, falls faster than on its own (-16.1 dB).
    let (_, first, _, _) = bode(&ac, "v(out)");
    let k = f
        .iter()
        .position(|&x| (x / 1000.0 - 1.0).abs() < 1e-6)
        .unwrap();
    assert!(first[k] < -16.5, "{}", first[k]);
}

#[test]
fn opamp_bandwidth_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "opamp_bandwidth" }),
        )
        .unwrap();
    let x1 = &s.doc.schematic.components["X1"];
    assert_eq!(x1.kind.as_str(), "subcircuit");
    assert_eq!(s.doc.schematic.pins_of(x1), ["inp", "inn", "out"]);
    let cmd = out["suggested_analysis"]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let res = reg
        .call(&mut s, &cmd, &out["suggested_analysis"]["params"])
        .unwrap();
    let (f, db, ph, f3) = bode(&res, "v(out)");
    // Gain 11 (20.8 dB), -3 dB near 1 MHz / 11, -45° there, unity gain
    // near 1 MHz.
    assert!((db[0] - 20.83).abs() < 0.01, "{}", db[0]);
    assert!((f3 - 89.5e3).abs() < 0.5e3, "{f3}");
    let at = |hz: f64| f.iter().position(|x| (x / hz - 1.0).abs() < 1e-9).unwrap();
    assert!((db[at(1e6)] + 0.17).abs() < 0.05, "{}", db[at(1e6)]);
    assert!((ph[at(1e5)] + 48.2).abs() < 0.5, "{}", ph[at(1e5)]);
    // Inside the block the expanded nodes are named after it.
    assert!(res["signals"].get("v(x1.n1)").is_some());
    // Same numbers as ngspice running the deck with the same model text.
    let (header, rows) = golden("opamp_bandwidth_parts");
    let col = header.iter().position(|h| h == "v(out)").unwrap();
    assert_eq!(rows.len(), f.len());
    for (k, r) in rows.iter().enumerate() {
        let want = 20.0 * r[col].hypot(r[col + 1]).log10();
        assert!(
            (db[k] - want).abs() < 1e-6,
            "{} Hz: {} vs {want}",
            r[0],
            db[k]
        );
    }
    // Question 2: R2 = 100k gives gain 101 and about a tenth of the
    // bandwidth (gain × bandwidth stays near 1 MHz).
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "R2", "value": "100k" }),
    )
    .unwrap();
    let res = reg
        .call(&mut s, &cmd, &out["suggested_analysis"]["params"])
        .unwrap();
    let (_, db, _, f3) = bode(&res, "v(out)");
    assert!((db[0] - 40.08).abs() < 0.02, "{}", db[0]);
    assert!((f3 - 9.8e3).abs() < 0.2e3, "{f3}");
}

/// The numbers quoted in Exercise 14 of `docs/tr/BASLANGIC.md`.
#[test]
fn param_lowpass_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "param_lowpass" }),
        )
        .unwrap();
    let listed = reg
        .call(&mut s, "schematic.list_subcircuits", &json!({}))
        .unwrap();
    assert_eq!(
        listed["subcircuits"][0]["params"],
        json!([{ "name": "fc", "default": "1k" }, { "name": "r", "default": "10k" }])
    );
    assert_eq!(s.doc.schematic.components["X2"].params["fc"], 10e3);
    let cmd = out["suggested_analysis"]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let params = out["suggested_analysis"]["params"].clone();
    let res = reg.call(&mut s, &cmd, &params).unwrap();
    let (f, db1, ph1, f1) = bode(&res, "v(out1)");
    let (_, db2, ph2, f2) = bode(&res, "v(out2)");
    // 1 MΩ loads: gain 1M / 1.01M (-0.086 dB), corners 1 % above fc.
    assert!((db2[0] + 0.0864).abs() < 1e-3, "{}", db2[0]);
    assert!((f1 - 1009.6).abs() < 1.0, "{f1}");
    assert!((f2 - 10095.0).abs() < 10.0, "{f2}");
    let at = |hz: f64| f.iter().position(|x| (x / hz - 1.0).abs() < 1e-9).unwrap();
    assert!((db1[at(1e3)] + 3.05).abs() < 0.01, "{}", db1[at(1e3)]);
    assert!((ph1[at(1e3)] + 44.7).abs() < 0.05, "{}", ph1[at(1e3)]);
    assert!((db1[at(1e4)] + 20.04).abs() < 0.01, "{}", db1[at(1e4)]);
    assert!((ph1[at(1e4)] + 84.2).abs() < 0.05, "{}", ph1[at(1e4)]);
    assert!((db2[at(1e4)] + 3.05).abs() < 0.01, "{}", db2[at(1e4)]);
    assert!((ph2[at(1e4)] + 44.7).abs() < 0.05, "{}", ph2[at(1e4)]);
    assert!((db2[at(1e3)] + 0.13).abs() < 0.005, "{}", db2[at(1e3)]);
    assert!((ph2[at(1e3)] + 5.65).abs() < 0.05, "{}", ph2[at(1e3)]);
    // Same numbers as ngspice running the deck with the same model.
    let (header, rows) = golden("param_lowpass_parts");
    for sig in ["v(out1)", "v(out2)"] {
        let (_, db, _, _) = bode(&res, sig);
        let col = header.iter().position(|h| h == sig).unwrap();
        assert_eq!(rows.len(), db.len());
        for (k, r) in rows.iter().enumerate() {
            let want = 20.0 * r[col].hypot(r[col + 1]).log10();
            assert!((db[k] - want).abs() < 1e-6, "{sig} {} Hz", r[0]);
        }
    }
    // Question: X2 with fc = 100 kHz; removing the value restores the
    // default 1 kHz.
    let set = |s: &mut Session, v: Value| {
        reg.call(
            s,
            "schematic.set_value",
            &json!({ "ref": "X2", "params": { "fc": v } }),
        )
    };
    set(&mut s, json!(100e3)).unwrap();
    let res = reg.call(&mut s, &cmd, &params).unwrap();
    assert!((bode(&res, "v(out2)").3 - 100.95e3).abs() < 100.0);
    set(&mut s, Value::Null).unwrap();
    assert!(!s.doc.schematic.components["X2"].params.contains_key("fc"));
    let res = reg.call(&mut s, &cmd, &params).unwrap();
    assert!((bode(&res, "v(out2)").3 - 1009.6).abs() < 1.0);
    set(&mut s, json!(10e3)).unwrap();
    // Question 3: X1 with r = 1k keeps fc but R || RL is now 999 Ω.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "X1", "params": { "r": 1e3 } }),
    )
    .unwrap();
    let res = reg.call(&mut s, &cmd, &params).unwrap();
    assert!((bode(&res, "v(out1)").3 - 1001.0).abs() < 0.5);
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "X1", "params": { "r": null } }),
    )
    .unwrap();
    let err = reg
        .call(
            &mut s,
            "schematic.set_value",
            &json!({ "ref": "X1", "params": { "gbw": 1.0 } }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("accepted: fc, r"), "{err}");
    // The export keeps the block and its value; importing it back gives
    // the same circuit.
    let deck = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap()["netlist"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(deck.contains("\nx2 in out2 rclp fc=1e4\n"), "{deck}");
    let mut t = Session::new();
    reg.call(&mut t, "document.import_spice", &json!({ "netlist": deck }))
        .unwrap();
    assert_eq!(t.doc.schematic.components["X2"].params["fc"], 10e3);
    let again = reg.call(&mut t, &cmd, &params).unwrap();
    assert_eq!(
        bode(&again, "v(out2)").1,
        bode(&reg.call(&mut s, &cmd, &params).unwrap(), "v(out2)").1
    );
}

/// The numbers quoted in Exercise 15 of `docs/tr/BASLANGIC.md`.
#[test]
fn am_modulator_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "am_modulator" }),
        )
        .unwrap();
    let listed = reg
        .call(&mut s, "schematic.list_subcircuits", &json!({}))
        .unwrap();
    assert_eq!(listed["subcircuits"][0]["name"], "vmul");
    assert_eq!(
        listed["subcircuits"][0]["params"],
        json!([{ "name": "k", "default": "1" }])
    );
    let cmd = out["suggested_analysis"]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let params = out["suggested_analysis"]["params"].clone();
    let run = |s: &mut Session| {
        let res = reg.call(s, &cmd, &params).unwrap();
        (floats(&res["time"]), floats(&res["signals"]["v(out)"]))
    };
    // Carrier crests at 0.525 ms and 1.525 ms meet the envelope's top
    // (1 + 0.5 sin(0.525 π) = 1.498) and bottom (0.502).
    let (t, v) = run(&mut s);
    let top = interp(&t, &v, 0.525e-3);
    let bottom = interp(&t, &v, 1.525e-3);
    assert!((top - 1.4985).abs() < 2e-3, "{top}");
    assert!((bottom - 0.5015).abs() < 2e-3, "{bottom}");
    let peak = v.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    assert!((peak - 1.5).abs() < 3e-3, "{peak}");
    // Question: k = 2 doubles the output.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "X1", "params": { "k": 2.0 } }),
    )
    .unwrap();
    let (t2, v2) = run(&mut s);
    assert!((interp(&t2, &v2, 0.525e-3) - 2.0 * top).abs() < 4e-3);
    // The export keeps the B source inside the block's model text, and
    // importing it back gives the same waveform.
    let deck = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap()["netlist"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(deck.contains("B1 out 0 V=k*v(x)*v(y)"), "{deck}");
    assert!(deck.contains("\nx1 car mod out vmul k=2e0\n"), "{deck}");
    let mut back = Session::new();
    reg.call(
        &mut back,
        "document.import_spice",
        &json!({ "netlist": deck }),
    )
    .unwrap();
    let (t3, v3) = run(&mut back);
    assert_eq!((t3, v3), (t2, v2));
}

/// The numbers quoted for the soft limiter in Exercise 15 of
/// `docs/tr/BASLANGIC.md`.
#[test]
fn soft_limiter_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "soft_limiter" }),
        )
        .unwrap();
    assert_eq!(
        s.doc.schematic.components["B1"].kind.as_str(),
        "behavioural_voltage"
    );
    let cmd = out["suggested_analysis"]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let params = out["suggested_analysis"]["params"].clone();
    let peaks = |s: &mut Session| {
        let res = reg.call(s, &cmd, &params).unwrap();
        let t = floats(&res["time"]);
        let peak = |sig: &str| {
            // 0 when the net is not called `sig` (renamed).
            let v = res["signals"].get(sig).map(floats).unwrap_or_default();
            t.iter()
                .zip(&v)
                .filter(|(t, _)| **t >= 2e-3)
                .fold(0.0_f64, |m, (_, x)| m.max(x.abs()))
        };
        (peak("v(f)"), peak("v(out)"))
    };
    // |H| = 1 / sqrt(1 + (2π·1k·1k·100n)²) = 0.8467; 2·tanh(3·0.8467) = 1.975.
    let (f, o) = peaks(&mut s);
    assert!((f - 0.8467).abs() < 1e-3, "{f}");
    assert!((o - 1.975).abs() < 2e-3, "{o}");
    // Question: a gentler limiter, 1.5*tanh(v(f)), passes 1.035 V peaks.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "B1", "value": "1.5*tanh(v(f))" }),
    )
    .unwrap();
    assert!((peaks(&mut s).1 - 1.035).abs() < 2e-3);
    // A typo is caught when the value is set, a net nothing connects to
    // when the circuit is simulated.
    let err = reg
        .call(
            &mut s,
            "schematic.set_value",
            &json!({ "ref": "B1", "value": "2*tanh(3*v(f)" }),
        )
        .unwrap_err();
    assert_eq!(
        err.hint(),
        Some((crate::Diagnosis::BadValue, "B1".to_owned())),
        "{err}"
    );
    assert!(err.to_string().contains("not closed"), "{err}");
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "B1", "value": "2*v(nope)" }),
    )
    .unwrap();
    let err = reg.call(&mut s, &cmd, &params).unwrap_err().to_string();
    assert!(
        err.contains("v(nope) reads a net that no part is connected to"),
        "{err}"
    );
    // Question: rename the net f to filt; the formula follows the name.
    let label = |s: &mut Session, net: Value| {
        reg.call(
            s,
            "schematic.label_wire",
            &json!({ "a": "R1.2", "b": "C1.1", "net": net }),
        )
    };
    assert_eq!(label(&mut s, json!("filt")).unwrap()["net"], "filt");
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "B1", "value": "2*tanh(3*v(filt))" }),
    )
    .unwrap();
    assert!((peaks(&mut s).1 - o).abs() < 1e-12);
    // A name another net has joins that net, as equal labels do (D37) …
    let before = s.doc.schematic.nets().len();
    assert_eq!(label(&mut s, json!("out")).unwrap()["net"], "out");
    assert_eq!(s.doc.schematic.nets().len(), before - 1);
    // … and naming the wire again parts them.
    assert_eq!(label(&mut s, json!("filt")).unwrap()["net"], "filt");
    assert_eq!(s.doc.schematic.nets().len(), before);
    for bad in [json!("0"), json!("gnd"), json!("a b"), json!("v(x)")] {
        assert!(label(&mut s, bad.clone()).is_err(), "{bad}");
    }
    // null gives the net an automatic name again.
    assert!(
        label(&mut s, Value::Null).unwrap()["net"]
            .as_str()
            .unwrap()
            .starts_with('N')
    );
    assert_eq!(label(&mut s, json!("f")).unwrap()["net"], "f");
    // The export is a B card; importing it gives the part back.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "B1", "value": "2*tanh(3*v(f))" }),
    )
    .unwrap();
    let deck = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap()["netlist"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        deck.contains("\nb1 out 0 V=(2e0*tanh((3e0*v(f))))\n"),
        "{deck}"
    );
    let mut back = Session::new();
    reg.call(
        &mut back,
        "document.import_spice",
        &json!({ "netlist": deck }),
    )
    .unwrap();
    assert_eq!(
        back.doc.schematic.components["B1"].kind.as_str(),
        "behavioural_voltage"
    );
    assert_eq!(peaks(&mut back), peaks(&mut s));
}

#[test]
fn cmos_inverter_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "cmos_inverter" }),
        )
        .unwrap();
    assert_eq!(out["suggested_analysis"]["view"], "voltages");
    assert_eq!(s.doc.schematic.components["MN"].kind.as_str(), "nmos");
    assert_eq!(s.doc.schematic.components["MP"].kind.as_str(), "pmos");
    // Switching threshold (out = in), peak shoot-through current and the
    // levels at both ends.
    let sweep = |s: &mut Session| {
        let res = reg
            .call(
                s,
                "sim.run_dc",
                &json!({ "source": "V1", "start": 0.0, "stop": 5.0, "step": 0.01 }),
            )
            .unwrap();
        let (x, out, id) = (
            floats(&res["sweep"]),
            floats(&res["signals"]["v(out)"]),
            floats(&res["signals"]["id(mn)"]),
        );
        let k = (1..x.len()).find(|&k| out[k] < x[k]).unwrap();
        let (d0, d1) = (out[k - 1] - x[k - 1], out[k] - x[k]);
        let vm = x[k - 1] + (x[k] - x[k - 1]) * d0 / (d0 - d1);
        let peak = id.iter().copied().fold(0.0, f64::max);
        (vm, peak, out[0], *out.last().unwrap(), id[0])
    };
    let (vm, peak, high, low, idle) = sweep(&mut s);
    assert!((vm - 2.52).abs() < 0.01, "vm {vm}");
    assert!((peak - 1.56e-3).abs() < 0.01e-3, "{peak}");
    assert!(
        (high - 5.0).abs() < 1e-6 && low.abs() < 1e-6,
        "{high} {low}"
    );
    assert!(idle.abs() < 1e-9, "{idle}");
    // Question 2: a narrower PMOS (W = 10 µm) moves the threshold down.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "MP", "params": { "w": 10e-6 } }),
    )
    .unwrap();
    let (vm, ..) = sweep(&mut s);
    assert!((vm - 2.14).abs() < 0.01, "{vm}");
}

/// Every parameter a part kind accepts is in the command schemas, so MCP
/// agents and scripts can set it.
#[test]
fn every_part_parameter_is_in_the_command_schemas() {
    let reg = Registry::builtin();
    let add = &reg.get("schematic.add_component").unwrap().input_schema;
    let set = &reg.get("schematic.set_value").unwrap().input_schema;
    for kind in cc_doc::ComponentKind::ALL {
        for name in kind.param_names() {
            assert!(
                add["properties"]["params"]["properties"]
                    .get(*name)
                    .is_some(),
                "add_component lacks {name}"
            );
            assert!(
                set["properties"]["params"]["properties"]
                    .get(*name)
                    .is_some(),
                "set_value lacks {name}"
            );
        }
    }
}

/// The numbers quoted in Exercise 9 of `docs/tr/BASLANGIC.md`.
#[test]
fn diode_recovery_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "diode_recovery" }),
    )
    .unwrap();
    // (forward current, peak reverse current, storage time from the
    // source's zero crossing at 25 ns to the junction snapping off)
    let run = |s: &mut Session| {
        let r = reg
            .call(
                s,
                "sim.run_tran",
                &json!({ "tstop": 1.5e-7, "max_points": 100_000 }),
            )
            .unwrap();
        let t = floats(&r["time"]);
        let id = floats(&r["signals"]["i(d1)"]);
        let va = floats(&r["signals"]["v(a)"]);
        let off = t
            .iter()
            .zip(&va)
            .find(|(t, v)| **t > 2.5e-8 && **v < 0.0)
            .map(|(t, _)| *t)
            .unwrap();
        let reverse = id.iter().copied().fold(f64::MAX, f64::min);
        (interp(&t, &id, 1e-8), reverse, off - 2.5e-8)
    };
    let (fwd, rev, ts) = run(&mut s);
    assert!((0.041..0.043).contains(&fwd), "{fwd}");
    assert!((-0.058..-0.056).contains(&rev), "{rev}");
    assert!((5.2e-8..6e-8).contains(&ts), "{ts:e}");
    // Question 2: ten times less current, about the same storage time.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "R1", "value": "1k" }),
    )
    .unwrap();
    let (fwd_1k, _, ts_1k) = run(&mut s);
    assert!((fwd / fwd_1k - 10.0).abs() < 0.5, "{fwd_1k}");
    assert!((ts_1k / ts - 1.0).abs() < 0.1, "{ts_1k:e} vs {ts:e}");
    // Question 1: TT = 10 ns stores a tenth of the charge.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "R1", "value": "100" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "D1", "params": { "tt": 1e-8 } }),
    )
    .unwrap();
    let (_, _, ts_fast) = run(&mut s);
    assert!(ts_fast < 1e-8, "{ts_fast:e}");
}

/// The numbers quoted in Exercise 10 of `docs/tr/BASLANGIC.md`.
#[test]
fn zener_regulator_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "zener_regulator" }),
        )
        .unwrap();
    assert_eq!(out["suggested_analysis"]["view"], "voltages");
    assert_eq!(s.doc.schematic.components["D1"].kind.as_str(), "zener");
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let v = op["node_voltages"]["out"].as_f64().unwrap();
    let iz = -op["branch_currents"]["d1"].as_f64().unwrap();
    assert!((v - 5.184).abs() < 1e-3, "{v}");
    assert!((iz - 25.8e-3).abs() < 0.1e-3, "{iz}");
    // Question 1: 20 V in, about 0.32 W in the zener.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "source": { "type": "dc", "value": 20.0 } }),
    )
    .unwrap();
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let p = -op["branch_currents"]["d1"].as_f64().unwrap()
        * op["node_voltages"]["out"].as_f64().unwrap();
    assert!((0.31..0.33).contains(&p), "{p}");
    // Question 2: a 100 Ω load wants more than R1 can deliver.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "source": { "type": "dc", "value": 12.0 } }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "R2", "value": "100" }),
    )
    .unwrap();
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let v = op["node_voltages"]["out"].as_f64().unwrap();
    assert!((v - 3.75).abs() < 5e-3, "{v}");
}

#[test]
fn export_import_round_trip_without_files() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    let out = reg.call(&mut s, "document.export", &json!({})).unwrap();
    let text = out["json"].as_str().unwrap().to_owned();
    assert_eq!(out["bytes"].as_u64().unwrap() as usize, text.len());
    let before = s.doc.clone();

    reg.call(&mut s, "document.new", &json!({})).unwrap();
    let out = reg
        .call(&mut s, "document.import", &json!({ "json": text }))
        .unwrap();
    assert_eq!(out["components"], json!(before.schematic.components.len()));
    assert_eq!(s.doc, before);

    // Hostile text is rejected and leaves the document untouched.
    for bad in ["", "{", "[1,2,3]", "{\"schematic\": 5}"] {
        assert!(
            reg.call(&mut s, "document.import", &json!({ "json": bad }))
                .is_err(),
            "{bad:?} accepted"
        );
    }
    assert_eq!(s.doc, before);
    // Import is undoable.
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert_ne!(s.doc, before);
}

#[test]
fn beginner_mistakes_get_stable_hints() {
    use crate::Diagnosis as D;
    let reg = Registry::builtin();
    let hint = |steps: Value| {
        let mut s = Session::new();
        reg.batch(&mut s, &steps).unwrap();
        let err = reg.call(&mut s, "sim.run_op", &json!({})).unwrap_err();
        let json = err.to_json();
        let (kind, subject) = err.hint().unwrap_or_else(|| panic!("no hint: {err}"));
        assert_eq!(json["hint"]["id"], kind.id());
        assert_eq!(json["code"], err.code());
        (kind, subject)
    };
    let add = |kind: &str, r: &str, value: Option<&str>| {
        let mut p = json!({ "kind": kind, "ref": r });
        if let Some(v) = value {
            p["value"] = json!(v);
        }
        json!({ "command": "schematic.add_component", "params": p })
    };
    let wire =
        |a: &str, b: &str| json!({ "command": "schematic.connect", "params": { "a": a, "b": b } });

    assert_eq!(hint(json!([])).0, D::EmptyCircuit);
    assert_eq!(
        hint(json!([add("ground", "GND1", None)])).0,
        D::EmptyCircuit
    );
    assert_eq!(
        hint(json!([add("resistor", "R1", Some("1k"))])).0,
        D::NoGround
    );
    assert_eq!(
        hint(json!([
            add("resistor", "R1", Some("1k")),
            add("ground", "GND1", None),
            wire("R1.1", "GND1.1")
        ])),
        (D::UnconnectedPin, "R1.2".into())
    );
    // Bad values are caught as soon as they are typed.
    let mut s = Session::new();
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "resistor", "value": "1k" }),
    )
    .unwrap();
    for (cmd, p) in [
        (
            "schematic.add_component",
            json!({ "kind": "resistor", "value": "abc" }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "R1", "value": "abc" }),
        ),
    ] {
        let err = reg.call(&mut s, cmd, &p).unwrap_err();
        assert_eq!(err.hint(), Some((D::BadValue, "abc".into())), "{cmd}");
        assert_eq!(err.code(), "invalid_params");
    }
    // Two different voltage sources in parallel: a voltage-source loop.
    let (kind, subject) = hint(json!([
        add("voltage_source", "V1", Some("5")),
        add("voltage_source", "V2", Some("3")),
        add("ground", "GND1", None),
        wire("V1.1", "V2.1"),
        wire("V1.2", "GND1.1"),
        wire("V2.2", "GND1.1")
    ]));
    assert_eq!(kind, D::Floating, "{subject}");
    let ids: std::collections::BTreeSet<_> = D::ALL.iter().map(|d| d.id()).collect();
    assert_eq!(ids.len(), D::ALL.len());
}

#[test]
fn share_links_round_trip_and_reject_garbage() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    let before = s.doc.clone();
    let out = reg
        .call(
            &mut s,
            "document.share_link",
            &json!({ "base_url": "https://example.org/cc/#old" }),
        )
        .unwrap();
    let link = out["link"].as_str().unwrap().to_owned();
    assert!(link.starts_with("https://example.org/cc/#doc="), "{link}");
    assert!(link.len() < 4000, "RC link is {} bytes", link.len());

    reg.call(&mut s, "document.new", &json!({})).unwrap();
    reg.call(&mut s, "document.open_link", &json!({ "link": link }))
        .unwrap();
    assert_eq!(s.doc, before);
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert_ne!(s.doc, before);

    let out = reg
        .call(
            &mut s,
            "document.open_link",
            &json!({ "link": "https://x/#example=diode_iv" }),
        )
        .unwrap();
    assert!(out["suggested_analysis"].is_object(), "{out}");

    for bad in [
        "https://x/",
        "#doc=",
        "#doc=!!!",
        "#doc=AAAA",
        "#example=nope",
        "#doc=eyJ4IjoxfQ",
    ] {
        let before = s.doc.clone();
        assert!(
            reg.call(&mut s, "document.open_link", &json!({ "link": bad }))
                .is_err(),
            "{bad}"
        );
        assert_eq!(s.doc, before, "{bad} changed the document");
    }
}

#[test]
fn spice_import_reproduces_every_golden_netlist() {
    let reg = Registry::builtin();
    let dir = format!("{}/../spice-core/tests/golden", env!("CARGO_MANIFEST_DIR"));
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "cir"))
        .collect();
    names.sort();
    let mut checked = 0;
    for path in names {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut s = Session::new();
        if text.contains("\nW") {
            // A current-controlled switch has no part (yet).
            let err = reg
                .call(&mut s, "document.import_spice", &json!({ "netlist": text }))
                .unwrap_err()
                .to_string();
            assert!(err.contains("current-controlled switch"), "{stem}: {err}");
            continue;
        }
        let out = if text.contains("\n.include") || text.contains("\n.lib") {
            // Pasted text cannot reach files; opened from its folder it can.
            let err = reg
                .call(&mut s, "document.import_spice", &json!({ "netlist": text }))
                .unwrap_err()
                .to_string();
            assert!(err.contains("not opened from a file"), "{stem}: {err}");
            let path = path.to_string_lossy();
            reg.call(&mut s, "document.open", &json!({ "path": path }))
        } else {
            reg.call(&mut s, "document.import_spice", &json!({ "netlist": text }))
        };
        let out = out.unwrap_or_else(|e| panic!("{stem}: {e}"));
        if stem == "mos_transfer_dc" {
            // A bulk of its own gives the four-pin part.
            assert_eq!(s.doc.schematic.components["M1"].kind.as_str(), "nmos4");
        }
        let cmd = out["suggested_analysis"]["command"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut params = out["suggested_analysis"]["params"].clone();
        if cmd == "sim.run_ac" {
            // AC goldens compare magnitudes only through the spice-core test.
            continue;
        }
        if cmd == "sim.run_tran" {
            params["max_points"] = json!(1_000_000);
        }
        let res = reg
            .call(&mut s, &cmd, &params)
            .unwrap_or_else(|e| panic!("{stem}: {e}"));
        if cmd == "sim.run_fourier" {
            checked += check_harmonics(&stem, &res, 1e-4);
            continue;
        }
        if cmd == "sim.measure" {
            checked += check_measures(&stem, &res, 3e-4);
            continue;
        }
        let (header, rows) = golden(&stem);
        for (col, name) in header.iter().enumerate().skip(1) {
            let Some(node) = name.strip_prefix("v(").and_then(|n| n.strip_suffix(')')) else {
                continue;
            };
            let peak = rows
                .iter()
                .map(|r| r[col].abs())
                .fold(0.0, f64::max)
                .max(1e-3);
            match cmd.as_str() {
                "sim.run_op" => {
                    let got = res["node_voltages"][node].as_f64().unwrap();
                    assert!(
                        (got - rows[0][col]).abs() < 1e-6 * peak + 1e-8,
                        "{stem} {name}"
                    );
                }
                _ => {
                    let x = if cmd == "sim.run_dc" { "sweep" } else { "time" };
                    let xs = floats(&res[x]);
                    let ys = floats(&res["signals"][name]);
                    for r in rows.iter().step_by(11) {
                        let got = interp(&xs, &ys, r[0]);
                        assert!(
                            (got - r[col]).abs() <= 3e-3 * peak,
                            "{stem} {name} at {}: {got} vs {}",
                            r[0],
                            r[col]
                        );
                    }
                }
            }
            checked += 1;
        }
    }
    assert!(checked >= 15, "{checked}");
}

#[test]
fn spice_export_round_trips_through_import() {
    let reg = Registry::builtin();
    for name in crate::examples::NAMES {
        let mut s = Session::new();
        let out = reg
            .call(&mut s, "document.load_example", &json!({ "name": name }))
            .unwrap();
        if name.starts_with("uno_") || name.starts_with("blue_pill") {
            // A processor running a program has no SPICE netlist.
            let e = reg
                .call(&mut s, "document.export_spice", &json!({}))
                .unwrap_err()
                .to_string();
            assert!(e.contains("not yet supported"), "{e}");
            continue;
        }
        let first = reg
            .call(&mut s, "sim.run_op", &json!({}))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        // Flat, so that the names stay (see spice_sheet_tests for sheets).
        let deck = reg
            .call(&mut s, "document.export_spice", &json!({ "flat": true }))
            .unwrap();
        let deck = deck["netlist"].as_str().unwrap().to_owned();
        assert!(deck.trim_end().ends_with(".end"), "{deck}");
        // The deck itself parses with our SPICE reader.
        cc_spice_core::netlist::parse(&deck).unwrap_or_else(|e| panic!("{name}: {e}\n{deck}"));
        reg.call(&mut s, "document.import_spice", &json!({ "netlist": deck }))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let again = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
        // A part's inner nodes (`k1.coil`) come back as nets of their own,
        // named without the dot (`k1_coil`); a subcircuit block's stay.
        let renamed: serde_json::Map<String, Value> = first["node_voltages"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| match again["node_voltages"].get(k) {
                Some(_) => (k.clone(), v.clone()),
                None => (k.replace('.', "_"), v.clone()),
            })
            .collect();
        // Bit for bit, but for a part split into elements (a relay, a
        // lamp), whose elements come back in another order.
        let back = again["node_voltages"].as_object().unwrap();
        assert_eq!(
            renamed.keys().collect::<Vec<_>>(),
            back.keys().collect::<Vec<_>>(),
            "{name}: {deck}"
        );
        for (k, v) in &renamed {
            let (a, b) = (v.as_f64().unwrap(), back[k].as_f64().unwrap());
            let close = if [
                "relay_lamp",
                "live_panel",
                "opamp_slew",
                "noise_preamp",
                "tolerance_filter",
                "filter_spec",
                "sheet_filter",
            ]
            .contains(&name)
            {
                (a - b).abs() <= 1e-12 * a.abs() + 1e-18
            } else {
                a == b
            };
            assert!(close, "{name} {k}: {a} vs {b}");
        }
        let _ = out;
    }
    // Hostile decks are rejected without touching the document.
    let mut s = Session::new();
    build_rc(&reg, &mut s);
    let before = s.doc.clone();
    for bad in [
        "",
        "t\nX1 a b sub\n",
        "t\nR1 a\n",
        "t\nR1 a 0 -5\n",
        "t\nQ1 c b e npn\n",
    ] {
        assert!(
            reg.call(&mut s, "document.import_spice", &json!({ "netlist": bad }))
                .is_err(),
            "{bad:?}"
        );
        assert_eq!(s.doc, before);
    }
}

#[test]
fn save_and_open_pick_spice_by_extension() {
    let reg = Registry::builtin();
    let dir = std::env::temp_dir().join(format!("cc-spice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("amp.cir");
    let path = path.to_str().unwrap();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "opamp_inverting" }),
    )
    .unwrap();
    reg.call(&mut s, "document.save", &json!({ "path": path }))
        .unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("\neu1 out 0 0 inv 1e5\n"), "{text}");
    let out = reg
        .call(&mut s, "document.open", &json!({ "path": path }))
        .unwrap();
    assert_eq!(out["components"], json!(6), "{out}");
    assert_eq!(
        s.doc.schematic.components["EU1"].kind,
        cc_doc::ComponentKind::Vcvs
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn opening_a_deck_reads_includes_only_from_its_folder() {
    let reg = Registry::builtin();
    let top = std::env::temp_dir().join(format!("cc-include-{}", std::process::id()));
    let dir = top.join("project");
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::write(top.join("outside.inc"), "R9 b 0 1k\n").unwrap();
    // A vendor-style library: two parts, the deck uses one.
    std::fs::write(
        dir.join("models/parts.lib"),
        ".lib typ\n.param rt=1k\n.endl\n\
         .subckt half a b\nR1 a b {rt}\nR2 b 0 {rt}\n.ends\n\
         .subckt unused a\nD1 a 0 dunused\n.model dunused D\n.ends\n\
         .model dmain D(IS=1e-14)\n.model dother D(IS=2e-14)\n",
    )
    .unwrap();
    let deck = |dir: &std::path::Path, body: &str| {
        let path = dir.join("deck.cir");
        std::fs::write(&path, format!("include test\nV1 a 0 4\n{body}.op\n.end\n")).unwrap();
        path.to_string_lossy().into_owned()
    };
    let mut s = Session::new();
    let path = deck(
        &dir,
        ".lib models/parts.lib typ\n.include \"models/parts.lib\"\nX1 a b half\nR3 b 0 1k\n",
    );
    reg.call(&mut s, "document.open", &json!({ "path": path }))
        .unwrap();
    // The block keeps only what it uses, so the document needs no file.
    let text = &s.doc.schematic.subcircuits["half"].text;
    assert!(
        text.contains(".subckt half") && text.contains("rt=1k"),
        "{text}"
    );
    assert!(
        !text.contains("unused") && !text.contains("dother"),
        "{text}"
    );
    std::fs::remove_dir_all(dir.join("models")).unwrap();
    let res = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    // 4 V over 1k into 1k || 1k.
    let vb = res["node_voltages"]["b"].as_f64().unwrap();
    assert!((vb - 4.0 / 3.0).abs() < 1e-9, "{vb}");
    // Nothing outside the deck's folder, by `..`, absolute path or link.
    let outside = top.join("outside.inc");
    #[cfg(unix)]
    let linked = {
        std::os::unix::fs::symlink(&outside, dir.join("link.inc")).unwrap();
        Some(".include link.inc\n".to_owned())
    };
    #[cfg(not(unix))]
    let linked: Option<String> = None;
    let refused = [
        ".include ../outside.inc\n".to_owned(),
        format!(".include \"{}\"\n", outside.display()),
        ".include models\n".to_owned(),
    ]
    .into_iter()
    .chain(linked);
    for body in refused {
        std::fs::create_dir_all(dir.join("models")).unwrap();
        let path = deck(&dir, &format!("R1 a b 1k\n{body}"));
        let err = reg
            .call(&mut s, "document.open", &json!({ "path": path }))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("outside the deck's folder") || err.contains("is not a file"),
            "{body}: {err}"
        );
        assert!(err.contains("netlist line 4"), "{err}");
    }
    std::fs::remove_dir_all(&top).unwrap();
}

#[test]
fn imported_part_values_read_like_an_engineer_writes_them() {
    use crate::spice_io::part_value;
    for (v, text) in [
        (470.0, "470"),
        (4.7e3, "4.7k"),
        (1e-7, "100n"),
        (2.2e-6, "2.2u"),
        (1.5e6, "1.5meg"),
        (0.1, "100m"),
        (1e5, "100k"),
        (3.3e-13, "330f"),
        (-2.5, "-2.5"),
        (0.0, "0"),
        (1e20, "1e20"),
        (1e-18, "1e-18"),
    ] {
        assert_eq!(part_value(v), text, "{v}");
        assert_eq!(cc_math::units::parse_si(text).unwrap(), v, "{text}");
    }
    // Whatever the value, the text reads back exactly.
    let mut x = 1.234_567_890_123e-14;
    while x < 1e14 {
        assert_eq!(cc_math::units::parse_si(&part_value(x)).unwrap(), x);
        x *= 7.3;
    }
}

/// Guide exercise 18: the body effect (ngspice 42 at VG = 3 V: v(s1) =
/// 1.644780 V with the bulk on the source, v(s2) = 1.433192 V with it on
/// ground).
#[test]
fn mos_body_effect_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "mos_body_effect" }),
        )
        .unwrap();
    assert_eq!(s.doc.schematic.components["M2"].kind.as_str(), "nmos4");
    let dc = reg
        .call(&mut s, "sim.run_dc", &out["suggested_analysis"]["params"])
        .unwrap();
    let sweep = floats(&dc["sweep"]);
    let at = sweep.iter().position(|v| (v - 3.0).abs() < 1e-9).unwrap();
    let v = |n: &str| floats(&dc["signals"][n])[at];
    assert!((v("v(s1)") - 1.644780).abs() < 1e-5, "{}", v("v(s1)"));
    assert!((v("v(s2)") - 1.433192).abs() < 1e-5, "{}", v("v(s2)"));
    // The bulk pin is written as the fourth node.
    let net = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap();
    let text = net["netlist"].as_str().unwrap();
    assert!(text.contains("\nm2 dd2 g s2 0 "), "{text}");
    // Question 2: the bulk moved to the source gives M1's answer.
    reg.call(
        &mut s,
        "schematic.disconnect",
        &json!({ "a": "M2.B", "b": "GND4.1" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.connect",
        &json!({ "a": "M2.B", "b": "M2.S" }),
    )
    .unwrap();
    let dc = reg
        .call(&mut s, "sim.run_dc", &out["suggested_analysis"]["params"])
        .unwrap();
    let s2 = floats(&dc["signals"]["v(s2)"])[at];
    assert!((s2 - 1.644780).abs() < 1e-5, "{s2}");
    // An unwired bulk is a design error, not a guess.
    reg.call(
        &mut s,
        "schematic.disconnect",
        &json!({ "a": "M2.B", "b": "M2.S" }),
    )
    .unwrap();
    let err = reg
        .call(&mut s, "sim.run_op", &json!({}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("M2.B"), "{err}");
}

/// Guide exercise 19: short-channel effects (ngspice 42 at VG = 3 V, VD =
/// 5 V: id(M1) = 2.662 mA at level 1, id(M2) = 1.685 mA at level 3; with
/// M2's VMAX at 0, 3.137 mA; with M2 back at level 1, M1's current).
#[test]
fn mos_short_channel_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "mos_short_channel" }),
        )
        .unwrap();
    assert_eq!(out["suggested_analysis"]["view"], "currents");
    let params = out["suggested_analysis"]["params"].clone();
    let at_5v = |s: &mut Session| {
        let dc = reg.call(s, "sim.run_dc", &params).unwrap();
        let sweep = floats(&dc["sweep"]);
        let at = sweep.iter().position(|v| (v - 5.0).abs() < 1e-9).unwrap();
        let i = |m: &str| floats(&dc["signals"][m])[at];
        (i("id(m1)"), i("id(m2)"))
    };
    let (i1, i2) = at_5v(&mut s);
    assert!((i1 - 2.662e-3).abs() < 1e-6, "{i1}");
    assert!((i2 - 1.685272e-3).abs() < 1e-8, "{i2}");
    // The level-3 card carries no LAMBDA.
    let net = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap();
    let text = net["netlist"].as_str().unwrap();
    assert!(text.contains("NMOS(LEVEL=3 VTO=8e-1"), "{text}");
    // Question 1: no velocity saturation.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "M2", "params": { "vmax": 0.0 } }),
    )
    .unwrap();
    let (_, i2) = at_5v(&mut s);
    assert!((i2 - 3.136619e-3).abs() < 1e-8, "{i2}");
    // Question 2: back at level 1, M2 is M1 again.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "M2", "params": { "level": 1.0 } }),
    )
    .unwrap();
    let (i1, i2) = at_5v(&mut s);
    assert_eq!(i1, i2);
    // A level the model does not have is refused when simulating.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "M2", "params": { "level": 2.0 } }),
    )
    .unwrap();
    let err = reg.call(&mut s, "sim.run_dc", &params).unwrap_err();
    assert!(err.to_string().contains("level must be 1 or 3"), "{err}");
}

/// The guide's parameter-sweep exercise: the RC low-pass step response
/// for three capacitors, v(out) at 1 ms = 5 V · (1 − e^(−1 ms / RC)).
#[test]
fn parameter_steps_match_single_runs() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "rc_lowpass" }),
    )
    .unwrap();
    let out = reg
        .call(
            &mut s,
            "sim.step",
            &json!({ "ref": "C1", "values": [1e-7, 1e-6, 1e-5], "analysis": "sim.run_tran",
                     "params": { "tstop": 0.005 }, "signals": ["v(out)"] }),
        )
        .unwrap();
    let labels: Vec<&str> = out["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|st| st["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["C1=100n", "C1=1u", "C1=10u"]);
    let tran = s.last_tran.clone().unwrap();
    let names: Vec<&String> = tran.signals.keys().collect();
    assert_eq!(
        names,
        ["v(out) #1 C1=100n", "v(out) #2 C1=1u", "v(out) #3 C1=10u"]
    );
    for (name, c, expect) in [
        ("v(out) #1 C1=100n", 1e-7, 4.99977),
        ("v(out) #2 C1=1u", 1e-6, 3.16060),
        ("v(out) #3 C1=10u", 1e-5, 0.47581),
    ] {
        let v = tran.sample(name, 1e-3).unwrap();
        assert!((v - expect).abs() < 2e-3, "{name}: {v}");
        // The same as running the circuit with that value.
        let mut one = Session::new();
        one.doc = s.doc.clone();
        one.doc.schematic.components.get_mut("C1").unwrap().value =
            Some(crate::spice_io::part_value(c));
        reg.call(&mut one, "sim.run_tran", &json!({ "tstop": 0.005 }))
            .unwrap();
        let single = one.last_tran.unwrap().sample("v(out)", 1e-3).unwrap();
        assert!((v - single).abs() < 1e-3, "{name}: {v} vs {single}");
    }
    // The document is not changed.
    assert_eq!(
        s.doc.schematic.components["C1"].value.as_deref(),
        Some("1u")
    );

    // AC: the corner moves with R1; equal to single runs.
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "params": { "ac_mag": 1.0 } }),
    )
    .unwrap();
    let ac = reg
        .call(
            &mut s,
            "sim.step",
            &json!({ "ref": "R1", "values": [1e3, 1e4], "analysis": "sim.run_ac",
                     "params": { "fstart": 10, "fstop": 1e4, "points": 10 }, "signals": ["v(out)"] }),
        )
        .unwrap();
    let db = |name: &str| floats(&ac["signals"][name]["mag_db"]);
    let f = floats(&ac["freq"]);
    let at = f.iter().position(|x| (x - 159.0).abs() < 20.0).unwrap();
    assert!(db("v(out) #1 R1=1k")[at] > db("v(out) #2 R1=10k")[at] + 10.0);

    // Operating points against the value: equal to the resistor sweep.
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "voltage_divider" }),
    )
    .unwrap();
    let r = s
        .doc
        .schematic
        .components
        .values()
        .find(|c| c.kind == cc_doc::ComponentKind::Resistor)
        .unwrap()
        .reference
        .clone();
    let net = s
        .doc
        .schematic
        .nets()
        .into_iter()
        .find(|n| n.name != "0")
        .unwrap()
        .name;
    let sig = format!("v({})", net.to_ascii_lowercase());
    let op = reg
        .call(
            &mut s,
            "sim.step",
            &json!({ "ref": r, "values": [1e3, 2e3, 3e3], "analysis": "sim.run_op", "signals": [sig] }),
        )
        .unwrap();
    let dc = reg
        .call(
            &mut s,
            "sim.run_dc",
            &json!({ "source": r, "start": 1e3, "stop": 3e3, "step": 1e3 }),
        )
        .unwrap();
    let (a, b) = (floats(&op["signals"][&sig]), floats(&dc["signals"][&sig]));
    assert_eq!(a.len(), 3);
    for (x, y) in a.iter().zip(&b) {
        assert!((x - y).abs() < 1e-9, "{a:?} {b:?}");
    }

    // Temperature steps of a DC sweep: diode curves at three temperatures.
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "diode_iv" }),
    )
    .unwrap();
    let out = reg
        .call(
            &mut s,
            "sim.step",
            &json!({ "ref": "temp", "values": [-40, 27, 125], "analysis": "sim.run_dc",
                     "params": { "source": "V1", "start": 0, "stop": 1, "step": 0.1 },
                     "signals": ["i(d1)"] }),
        )
        .unwrap();
    assert!(out["signals"]["i(d1) #3 T=125°C"].is_array(), "{out}");

    // What cannot be stepped is refused with a reason.
    for (bad, part) in [
        (
            json!({ "ref": "D1", "values": [1], "analysis": "sim.run_op", "signals": ["v(a)"] }),
            "not yet supported",
        ),
        (
            json!({ "ref": "D1", "param": "nope", "values": [1], "analysis": "sim.run_op", "signals": ["v(a)"] }),
            "nope",
        ),
        (
            json!({ "ref": "temp", "values": [900], "analysis": "sim.run_op", "signals": ["v(a)"] }),
            "°C",
        ),
        (
            json!({ "ref": "temp", "values": [], "analysis": "sim.run_op", "signals": ["v(a)"] }),
            "values",
        ),
        (
            json!({ "ref": "temp", "values": [27], "analysis": "sim.run_op", "signals": ["v(zz)"] }),
            "zz",
        ),
    ] {
        let err = reg.call(&mut s, "sim.step", &bad).unwrap_err().to_string();
        assert!(err.contains(part), "{bad}: {err}");
    }
}

/// The guide's `.lib` exercise: `examples/spice/zener_corners`, typ and
/// heavy corners (ngspice 42: 5.203840 V and 3.826087 V).
#[test]
fn zener_corner_deck_matches_the_guide() {
    let reg = Registry::builtin();
    let src = format!(
        "{}/../../examples/spice/zener_corners",
        env!("CARGO_MANIFEST_DIR")
    );
    let dir = std::env::temp_dir().join(format!("cc-zener-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("models")).unwrap();
    for f in ["regulator.cir", "models/corners.lib", "models/zener.inc"] {
        std::fs::copy(format!("{src}/{f}"), dir.join(f)).unwrap();
    }
    let deck = dir.join("regulator.cir");
    let text = std::fs::read_to_string(&deck).unwrap();
    let vout = |s: &mut Session| {
        let out = reg
            .call(
                s,
                "document.open",
                &json!({ "path": deck.to_string_lossy() }),
            )
            .unwrap();
        assert_eq!(out["suggested_analysis"]["command"], "sim.run_op");
        let res = reg.call(s, "sim.run_op", &json!({})).unwrap();
        res["node_voltages"]["out"].as_f64().unwrap()
    };
    let mut s = Session::new();
    assert!((vout(&mut s) - 5.203840).abs() < 1e-5);
    assert_eq!(
        s.doc.schematic.components["RL"].value.as_deref(),
        Some("1k")
    );
    std::fs::write(&deck, text.replace(" typ\n", " heavy\n")).unwrap();
    assert!((vout(&mut s) - 3.826087).abs() < 1e-5);
    std::fs::write(&deck, text.replace(" typ\n", " worst\n")).unwrap();
    let err = reg
        .call(
            &mut s,
            "document.open",
            &json!({ "path": deck.to_string_lossy() }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("netlist line 4: library models/corners.lib has no section worst"),
        "{err}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn add_component_places_with_position_and_rotation() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "schematic.add_component",
            &json!({ "kind": "opamp", "x": 4, "y": -6, "rotation": 180 }),
        )
        .unwrap();
    let r = out["ref"].as_str().unwrap();
    let c = &s.doc.schematic.components[r];
    assert_eq!((c.position, c.rotation), ((4.0, -6.0), 180));
    // One undo step removes the whole placement.
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert!(s.doc.schematic.components.is_empty());
    for bad in [45, 360, -90] {
        assert!(
            reg.call(
                &mut s,
                "schematic.add_component",
                &json!({ "kind": "resistor", "value": "1k", "rotation": bad }),
            )
            .is_err(),
            "{bad}"
        );
    }
    assert!(s.doc.schematic.components.is_empty());
}

#[test]
fn temperature_via_commands() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.import_spice",
        &json!({ "netlist": "thermo\nI1 0 a DC 1m\nD1 a 0 dm\nV1 b 0 1\nR1 b 0 1k\n.model dm D(IS=1e-14 N=1)\n.op\n.end\n" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "R1", "params": { "tc1": 4e-3, "tc2": 1e-5 } }),
    )
    .unwrap();
    let op = |s: &mut Session, p: Value| reg.call(s, "sim.run_op", &p).unwrap();
    let nominal = op(&mut s, json!({}));
    assert_eq!(
        nominal,
        op(&mut s, json!({ "temp": 27 })),
        "27 °C is the default"
    );
    let hot = op(&mut s, json!({ "temp": 100 }));
    let (v27, v100) = (
        nominal["node_voltages"]["a"].as_f64().unwrap(),
        hot["node_voltages"]["a"].as_f64().unwrap(),
    );
    let slope = (v100 - v27) / 73.0;
    assert!((-2.3e-3..-1.6e-3).contains(&slope), "{slope}");
    let r = 1e3 * (1.0 + 4e-3 * 73.0 + 1e-5 * 73.0 * 73.0);
    let i_r1 = hot["branch_currents"]["r1"].as_f64().unwrap();
    assert!((i_r1 - 1.0 / r).abs() < 1e-15, "{i_r1}");
    // A temperature sweep gives the same numbers as single points.
    let dc = reg
        .call(
            &mut s,
            "sim.run_dc",
            &json!({ "source": "temp", "start": -40, "stop": 125, "step": 5 }),
        )
        .unwrap();
    let sweep = floats(&dc["sweep"]);
    let va = floats(&dc["signals"]["v(a)"]);
    assert_eq!(sweep.len(), 34);
    let k = sweep.iter().position(|t| *t == 100.0).unwrap();
    assert!((va[k] - v100).abs() < 1e-9);
    // Diode temperature parameters change the slope (Schottky-like).
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "D1", "params": { "xti": 2, "eg": 0.69 } }),
    )
    .unwrap();
    let schottky = op(&mut s, json!({ "temp": 100 }));
    assert!(schottky["node_voltages"]["a"].as_f64().unwrap() > v100 + 1e-3);
    // Hostile or misplaced values are rejected.
    for bad in [
        json!({ "temp": -300 }),
        json!({ "temp": 1e9 }),
        json!({ "temp": "hot" }),
    ] {
        assert!(reg.call(&mut s, "sim.run_op", &bad).is_err(), "{bad}");
    }
    for bad in [
        json!({ "ref": "V1", "params": { "tc1": 1e-3 } }),
        json!({ "ref": "R1", "params": { "tc1": 5 } }),
        json!({ "ref": "D1", "params": { "eg": 0 } }),
    ] {
        assert!(
            reg.call(&mut s, "schematic.set_value", &bad).is_err() || {
                reg.call(&mut s, "sim.run_op", &json!({})).is_err()
            },
            "{bad}"
        );
    }
}

#[test]
fn spice_import_keeps_temperature_and_rebases_tnom() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let deck = "t\nI1 0 a DC 1m\nD1 a 0 dm\nV1 b 0 1\nR1 b 0 1k tc1=3m tc2=2u\n.model dm D(IS=1e-14 N=1.2 XTI=2 EG=0.7)\n.options tnom=25\n.temp 85\n.op\n.end\n";
    let out = reg
        .call(&mut s, "document.import_spice", &json!({ "netlist": deck }))
        .unwrap();
    let suggested = &out["suggested_analysis"];
    assert_eq!(suggested["params"]["temp"], json!(85.0), "{out}");
    let got = reg
        .call(&mut s, "sim.run_op", &suggested["params"])
        .unwrap();
    let direct =
        cc_spice_core::run_op(&cc_spice_core::netlist::parse(deck).unwrap().circuit).unwrap();
    let va = got["node_voltages"]["a"].as_f64().unwrap();
    assert!((va - direct.node_voltages["a"]).abs() < 1e-12, "{va}");
    let ir = got["branch_currents"]["r1"].as_f64().unwrap();
    assert!((ir - direct.branch_currents["r1"]).abs() < 1e-15, "{ir}");
    // Exported at 27 °C, the deck carries the rebased tc and diode params.
    let net = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap();
    let text = net["netlist"].as_str().unwrap();
    assert!(
        text.contains("TC1=") && text.contains("XTI=2e0") && text.contains("EG=7e-1"),
        "{text}"
    );
}

#[test]
fn power_ports_and_net_labels_connect_by_name() {
    use crate::Diagnosis as D;
    let reg = Registry::builtin();
    let add = |kind: &str, r: &str, value: Option<&str>| {
        let mut p = json!({ "kind": kind, "ref": r });
        if let Some(v) = value {
            p["value"] = json!(v);
        }
        json!({ "command": "schematic.add_component", "params": p })
    };
    let wire =
        |a: &str, b: &str| json!({ "command": "schematic.connect", "params": { "a": a, "b": b } });
    let mut s = Session::new();
    reg.batch(
        &mut s,
        &json!([
            json!({ "command": "schematic.add_component", "params": {
                "kind": "voltage_source", "ref": "V1", "source": { "type": "dc", "value": 5.0 }
            } }),
            add("resistor", "R1", Some("1k")),
            add("resistor", "R2", Some("1k")),
            add("power_port", "PWR1", Some("+5V")),
            add("power_port", "PWR2", Some("+5v")),
            add("net_label", "LBL1", Some("MID")),
            add("net_label", "LBL2", Some("MID")),
            add("power_port", "PWR3", Some("GND")),
            wire("V1.1", "PWR1.1"),
            wire("PWR2.1", "R1.1"),
            wire("R1.2", "LBL1.1"),
            wire("LBL2.1", "R2.1"),
            wire("R2.2", "PWR3.1"),
            wire("V1.2", "PWR3.1"),
        ]),
    )
    .unwrap();
    // A GND power port is ground: no ground symbol is needed.
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let v = &op["node_voltages"];
    assert!((v["+5v"].as_f64().unwrap() - 5.0).abs() < 1e-9, "{op}");
    assert!((v["mid"].as_f64().unwrap() - 2.5).abs() < 1e-6, "{op}");
    assert!((op["branch_currents"]["v1"].as_f64().unwrap() + 2.5e-3).abs() < 1e-8);
    // Net symbols carry no current and are no circuit element.
    assert!(op["branch_currents"].get("pwr1").is_none(), "{op}");
    let deck = reg
        .call(&mut s, "document.export_spice", &json!({}))
        .unwrap();
    let deck = deck["netlist"].as_str().unwrap();
    assert!(!deck.to_ascii_lowercase().contains("pwr"), "{deck}");
    assert!(deck.contains("+5v") && deck.contains("mid"), "{deck}");
    // Nothing is unconnected; an unwired label is reported by ERC.
    let erc = |s: &mut Session| reg.call(s, "verify.erc", &json!({})).unwrap()["findings"].clone();
    assert_eq!(erc(&mut s), json!([]));
    reg.batch(&mut s, &json!([add("net_label", "LBL3", Some("SPARE"))]))
        .unwrap();
    let findings = erc(&mut s);
    assert!(
        findings
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["rule"] == "unused_label"),
        "{findings}"
    );
    // A pin that reaches only a label is as good as unconnected.
    reg.batch(
        &mut s,
        &json!([
            add("resistor", "R3", Some("1k")),
            wire("R3.1", "LBL3.1"),
            wire("R3.2", "PWR3.1"),
        ]),
    )
    .unwrap();
    let err = reg.call(&mut s, "sim.run_op", &json!({})).unwrap_err();
    assert_eq!(
        err.hint(),
        Some((D::UnconnectedPin, "R3.1".into())),
        "{err}"
    );
    assert!(err.to_string().contains("SPARE"), "{err}");
    // Renaming the label to MID connects R3 there (one command, undoable).
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "LBL3", "value": "MID" }),
    )
    .unwrap();
    reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert!(reg.call(&mut s, "sim.run_op", &json!({})).is_err());
    // Names are checked like any value.
    for bad in ["5 V", "+", "v(x)", "", "a\u{7}"] {
        assert!(
            reg.call(
                &mut s,
                "schematic.set_value",
                &json!({ "ref": "LBL3", "value": bad })
            )
            .is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn split_supply_example_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "split_supply" }),
    )
    .unwrap();
    let op = reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let v = |n: &str| op["node_voltages"][n].as_f64().unwrap();
    let i = |n: &str| op["branch_currents"][n].as_f64().unwrap();
    // Guide section 8, "Güç sembolleri ve net etiketleri": the table of
    // expected values.
    assert!((v("+12v") - 12.0).abs() < 1e-9);
    assert!((v("-12v") + 12.0).abs() < 1e-9);
    assert!((v("out") - 2.4).abs() < 1e-6, "{op}");
    assert!((i("rl") - 0.24e-3).abs() < 1e-9, "{op}");
    assert!((i("r1") - 0.96e-3).abs() < 1e-9, "{op}");
    assert!((i("r2") - 0.72e-3).abs() < 1e-9, "{op}");
    assert!((i("v1") + 0.96e-3).abs() < 1e-9, "{op}");
    assert!((i("v2") + 0.72e-3).abs() < 1e-9, "{op}");
    // Two +12V ports, two -12V ports and two OUT labels: three named nets
    // plus ground, and no wire between the rails' two places.
    let nets = s.doc.schematic.nets();
    let names: Vec<&str> = nets.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    for n in ["+12V", "-12V", "OUT", "0"] {
        assert!(names.contains(&n), "{names:?}");
    }
}

#[test]
fn bill_of_materials_groups_parts_and_writes_csv() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "split_supply" }),
    )
    .unwrap();
    let out = reg.call(&mut s, "design.bom", &json!({})).unwrap();
    assert_eq!(
        (out["lines"].as_u64(), out["parts"].as_u64()),
        (Some(2), Some(3))
    );
    assert_eq!(out["rows"][0]["references"], json!(["R1", "RL"]));
    assert_eq!(out["rows"][0]["value"], "10k");
    assert_eq!(out["rows"][0]["description"], "Resistor");
    assert_eq!(out["rows"][1]["references"], json!(["R2"]));
    assert_eq!(
        out["csv"].as_str().unwrap().lines().next(),
        Some("Item,Qty,References,Value,Footprint,Description,Parameters")
    );
    assert_eq!(out["rows"][0]["footprint"], "AXIAL-10.16");
    // Sources on request, Turkish captions, a semicolon for spreadsheets.
    let tr = reg
        .call(
            &mut s,
            "design.bom",
            &json!({ "include_sources": true, "lang": "tr", "separator": ";" }),
        )
        .unwrap();
    assert_eq!(tr["lines"], 3);
    assert_eq!(tr["rows"][2]["references"], json!(["V1", "V2"]));
    assert_eq!(tr["rows"][2]["value"], "12V");
    let csv = tr["csv"].as_str().unwrap();
    assert!(csv.starts_with("No;Adet;Referanslar;Değer;Ayak izi;Açıklama;Parametreler\r\n"));
    assert!(
        csv.contains("1;2;R1, RL;10k;AXIAL-10.16;Direnç;\r\n"),
        "{csv}"
    );
    // A different footprint makes a line of its own.
    reg.call(
        &mut s,
        "schematic.set_footprint",
        &json!({ "ref": "RL", "footprint": "CHIP-1206" }),
    )
    .unwrap();
    let split = reg.call(&mut s, "design.bom", &json!({})).unwrap();
    assert_eq!(split["lines"], 3);
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    // To a file: UTF-8 with a byte order mark.
    let path = std::env::temp_dir().join(format!("cc-bom-{}.csv", std::process::id()));
    let p = path.to_string_lossy().into_owned();
    let w = reg
        .call(&mut s, "design.bom", &json!({ "path": p, "lang": "tr" }))
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(bytes.starts_with("\u{FEFF}No,Adet".as_bytes()));
    assert_eq!(w["bytes"].as_u64(), Some(bytes.len() as u64));
    assert!(w.get("csv").is_none());
    // Hostile input.
    for bad in [
        json!({ "lang": "xx" }),
        json!({ "separator": "|" }),
        json!({ "include_sources": "yes" }),
    ] {
        assert!(reg.call(&mut s, "design.bom", &bad).is_err(), "{bad}");
    }
}

#[test]
fn every_example_prints_to_a_deterministic_pdf() {
    use base64::Engine as _;
    let reg = Registry::builtin();
    let decode = |v: &Value| {
        base64::engine::general_purpose::STANDARD
            .decode(v["data_base64"].as_str().unwrap())
            .unwrap()
    };
    for name in crate::examples::NAMES {
        let mut s = Session::new();
        reg.call(&mut s, "document.load_example", &json!({ "name": name }))
            .unwrap();
        let a = reg
            .call(&mut s, "document.export_pdf", &json!({ "lang": "tr" }))
            .unwrap();
        let pdf = decode(&a);
        assert!(
            pdf.starts_with(b"%PDF-1.4\n") && pdf.ends_with(b"%%EOF\n"),
            "{name}"
        );
        assert_eq!(a["bytes"].as_u64(), Some(pdf.len() as u64));
        assert_eq!(a["sheet"], "A4", "{name}");
        // A page for the drawing and each sheet of it (one per block where
        // the blocks differ), then the parts list when there are parts.
        let sheets = s.doc.schematic.sheet_pages().len() as u64;
        let lines = a["bom_lines"].as_u64().unwrap();
        assert_eq!(
            a["pages"].as_u64(),
            Some(1 + sheets + u64::from(lines > 0)),
            "{name}"
        );
        let b = reg
            .call(&mut s, "document.export_pdf", &json!({ "lang": "tr" }))
            .unwrap();
        assert_eq!(decode(&b), pdf, "{name}: same drawing, same bytes");
    }
    // Options: no parts list, monochrome, to a file.
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "split_supply" }),
    )
    .unwrap();
    let one = reg
        .call(
            &mut s,
            "document.export_pdf",
            &json!({ "bom": false, "monochrome": true }),
        )
        .unwrap();
    assert_eq!(one["pages"], 1);
    let path = std::env::temp_dir().join(format!("cc-print-{}.pdf", std::process::id()));
    let p = path.to_string_lossy().into_owned();
    let w = reg
        .call(&mut s, "document.export_pdf", &json!({ "path": p }))
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(w["bytes"].as_u64(), Some(bytes.len() as u64));
    assert!(w.get("data_base64").is_none());
    // An empty design still prints its sheet.
    reg.call(&mut s, "document.new", &json!({})).unwrap();
    let empty = reg.call(&mut s, "document.export_pdf", &json!({})).unwrap();
    assert_eq!(empty["pages"], 1);
    assert!(
        reg.call(&mut s, "document.export_pdf", &json!({ "lang": "de" }))
            .is_err()
    );
}

#[test]
fn long_parts_lists_continue_on_more_pages() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let steps: Vec<Value> = (1..=150)
        .map(|i| {
            json!({ "command": "schematic.add_component",
                    "params": { "kind": "resistor", "value": format!("{i}k"), "x": (i % 30) * 4, "y": (i / 30) * 6 } })
        })
        .collect();
    reg.batch(&mut s, &Value::Array(steps)).unwrap();
    let bom = reg.call(&mut s, "design.bom", &json!({})).unwrap();
    assert_eq!(bom["lines"], 150);
    let pdf = reg.call(&mut s, "document.export_pdf", &json!({})).unwrap();
    // The parts spread over a larger sheet; 150 lines need several A4 pages.
    assert_ne!(pdf["sheet"], "A4");
    assert!(pdf["pages"].as_u64().unwrap() >= 4, "{pdf:?}");
}

/// Runs `steps` on a fresh session and returns it.
fn session_with(steps: Value) -> (Registry, Session) {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.batch(&mut s, &steps).unwrap();
    (reg, s)
}

#[test]
fn hand_switches_set_their_contacts() {
    let (reg, mut s) = session_with(json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1",
            "source": { "type": "dc", "value": 10 } } },
        { "command": "schematic.add_component", "params": { "kind": "ground" } },
        { "command": "schematic.add_component", "params": { "kind": "switch", "ref": "S1",
            "params": { "closed": 1 } } },
        { "command": "schematic.add_component", "params": { "kind": "push_button", "ref": "S2" } },
        { "command": "schematic.add_component", "params": { "kind": "switch_spdt", "ref": "S3",
            "params": { "position": 2 } } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R1", "value": "1k" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R2", "value": "1k" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R3", "value": "1k" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "S1.1", "net": "supply" } },
        { "command": "schematic.connect", "params": { "a": "S1.2", "b": "R1.1", "net": "a" } },
        { "command": "schematic.connect", "params": { "a": "R1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "S2.1" } },
        { "command": "schematic.connect", "params": { "a": "S2.2", "b": "R2.1", "net": "b" } },
        { "command": "schematic.connect", "params": { "a": "R2.2", "b": "GND1.1" } },
        // S3's pin 1 stays unwired: an unused throw is allowed.
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "S3.COM" } },
        { "command": "schematic.connect", "params": { "a": "S3.2", "b": "R3.1", "net": "c" } },
        { "command": "schematic.connect", "params": { "a": "R3.2", "b": "GND1.1" } }
    ]));
    let erc = reg.call(&mut s, "verify.erc", &Value::Null).unwrap();
    assert_eq!(erc["findings"].as_array().map(Vec::len), Some(0), "{erc}");
    let op = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap();
    let v = |n: &str| op["node_voltages"][n].as_f64().unwrap();
    assert!((v("a") - 10.0 * 1000.0 / 1000.01).abs() < 1e-9, "{op}");
    assert!(v("b") < 1e-4 && (v("c") - v("a")).abs() < 1e-9, "{op}");
    // Pressing the button and moving the changeover switch.
    for (r, key, value) in [("S2", "pressed", 1.0), ("S3", "position", 1.0)] {
        reg.call(
            &mut s,
            "schematic.set_value",
            &json!({ "ref": r, "params": { key: value } }),
        )
        .unwrap();
    }
    let op = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap();
    let v = |n: &str| op["node_voltages"][n].as_f64().unwrap();
    assert!(v("b") > 9.99 && v("c") < 1e-4, "{op}");
    let bad = reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "S3", "params": { "position": 1.5 } }),
    );
    if bad.is_ok() {
        let err = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap_err();
        assert!(err.to_string().contains("position must be 1 or 2"), "{err}");
    }
}

#[test]
fn a_relay_picks_up_after_its_coil_time_and_drives_both_contacts() {
    let (reg, mut s) = session_with(json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1",
            "source": { "type": "pulse", "v1": 0, "v2": 5, "delay": 2e-4, "rise": 1e-9, "fall": 1e-9,
                        "width": 1, "period": 2 } } },
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V2",
            "source": { "type": "dc", "value": 12 } } },
        { "command": "schematic.add_component", "params": { "kind": "ground" } },
        { "command": "schematic.add_component", "params": { "kind": "relay", "ref": "K1", "value": "5V" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R1", "value": "1k" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R2", "value": "1k" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V2.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "K1.A1", "net": "coil" } },
        { "command": "schematic.connect", "params": { "a": "K1.A2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V2.1", "b": "K1.COM" } },
        { "command": "schematic.connect", "params": { "a": "K1.NO", "b": "R1.1", "net": "no" } },
        { "command": "schematic.connect", "params": { "a": "R1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "K1.NC", "b": "R2.1", "net": "nc" } },
        { "command": "schematic.connect", "params": { "a": "R2.2", "b": "GND1.1" } }
    ]));
    let tran = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 6e-3, "tstep": 1e-5, "max_points": 1_000_000 }),
        )
        .unwrap();
    let t = floats(&tran["time"]);
    let no = floats(&tran["signals"]["v(no)"]);
    let nc = floats(&tran["signals"]["v(nc)"]);
    // 69.4 Ω, 139 mH: the coil current reaches 75 % after τ·ln 4.
    let expected = 2e-4 + 2e-3 * 4f64.ln();
    let pick_up = t
        .iter()
        .zip(&no)
        .find(|(_, v)| **v > 6.0)
        .map(|(t, _)| *t)
        .unwrap();
    assert!((pick_up - expected).abs() < 1e-6, "{pick_up} vs {expected}");
    let k = t.iter().position(|x| *x >= pick_up).unwrap();
    assert!(
        nc[k - 1] > 11.9 && nc[k] < 1e-3 && no[k - 1] < 1e-3,
        "{}",
        nc[k]
    );
    // The coil current and its sense voltage are signals too.
    let coil = floats(&tran["signals"]["i(k1.lcoil)"]);
    let settled = 5.0 / (25.0 / 0.36) * (1.0 - (-(6e-3 - 2e-4) / 2e-3_f64).exp());
    assert!((coil.last().unwrap() - settled).abs() < 1e-5 * settled);
}

#[test]
fn a_fuse_blows_a_lamp_starts_cold_and_a_motor_runs_up() {
    let (reg, mut s) = session_with(json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1",
            "source": { "type": "pulse", "v1": 0, "v2": 12, "delay": 0, "rise": 1e-6, "fall": 1e-6,
                        "width": 10, "period": 20 } } },
        { "command": "schematic.add_component", "params": { "kind": "ground" } },
        { "command": "schematic.add_component", "params": { "kind": "lamp", "ref": "LA1", "value": "12V 5W" } },
        { "command": "schematic.add_component", "params": { "kind": "fuse", "ref": "F1", "value": "1A" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R1", "value": "2" } },
        { "command": "schematic.add_component", "params": { "kind": "dc_motor", "ref": "M1" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R2", "value": "1" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "LA1.1", "net": "supply" } },
        { "command": "schematic.connect", "params": { "a": "LA1.2", "b": "GND1.1" } },
        // 12 V into 2.1 Ω: 5.7 A through a 1 A fuse.
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "F1.1" } },
        { "command": "schematic.connect", "params": { "a": "F1.2", "b": "R1.1", "net": "fused" } },
        { "command": "schematic.connect", "params": { "a": "R1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "R2.1" } },
        { "command": "schematic.connect", "params": { "a": "R2.2", "b": "M1.1", "net": "motor" } },
        { "command": "schematic.connect", "params": { "a": "M1.2", "b": "GND1.1" } }
    ]));
    let tran = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 0.5, "tstep": 1e-4, "max_points": 1_000_000 }),
        )
        .unwrap();
    let t = floats(&tran["time"]);
    let at = |name: &str, x: f64| interp(&t, &floats(&tran["signals"][name]), x);
    // Lamp: about ten times its rated current cold, 5 W / 12 V hot.
    let rated = 5.0 / 12.0;
    let peak = floats(&tran["signals"]["i(la1)"])
        .into_iter()
        .fold(0.0, f64::max);
    assert!(peak > 8.0 * rated && peak < 10.0 * rated, "{peak}");
    assert!((at("i(la1)", 0.5) - rated).abs() < 2e-3 * rated);
    // Fuse: dE/dt = i² - E/τ, τ = 1 A²s / (2 A)²; melts at -τ·ln(1 - 4/i²).
    let i: f64 = 12.0 / 2.1;
    let melt = -0.25 * (1.0 - 4.0 / (i * i)).ln();
    assert!((at("i(f1)", melt - 1e-3) - i).abs() < 1e-6);
    assert!(at("i(f1)", melt + 1e-3).abs() < 1e-6);
    // Motor through 1 Ω (Ra 2 Ω, kt 5 mN·m/A, b 4e-7 N·m·s, j 1e-6 kg·m²):
    // no-load ω = V / ((Ra + R)·b/kt + kt), reached with the mechanical
    // time constant j·(Ra + R)/kt² = 0.12 s.
    let omega = 12.0 / (3.0 * 4e-7 / 5e-3 + 5e-3);
    let rpm = omega * 60.0 / std::f64::consts::TAU;
    let tau: f64 = 1e-6 * 3.0 / (5e-3 * 5e-3);
    let run_up = at("v(m1.rpm)", 0.1) / rpm;
    assert!(
        (run_up - (1.0 - (-0.1 / tau).exp())).abs() < 0.02,
        "{run_up}"
    );
    // The operating point is the steady state: a hot lamp, a spinning motor.
    let dc = json!({ "ref": "V1", "source": { "type": "dc", "value": 12 } });
    reg.call(&mut s, "schematic.set_value", &dc).unwrap();
    let op = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap();
    let lamp = op["branch_currents"]["la1"].as_f64().unwrap();
    assert!((lamp - rated).abs() < 1e-6 * rated, "{op}");
    // (Within the 1e-12 S every node has to ground: 2e-5 here.)
    let speed = op["node_voltages"]["m1.rpm"].as_f64().unwrap();
    assert!((speed - rpm).abs() < 1e-4 * rpm, "{op}");
    let current = op["branch_currents"]["m1.la"].as_f64().unwrap();
    assert!(
        (current - 4e-7 * omega / 5e-3).abs() < 1e-4 * current,
        "{op}"
    );
    let bad = json!({ "ref": "LA1", "value": "12V" });
    reg.call(&mut s, "schematic.set_value", &bad).unwrap();
    let err = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap_err();
    assert!(err.to_string().contains("voltage and a power"), "{err}");
}

/// What the `relay_lamp` example shows (and Exercise 20 of the guide
/// quotes): LA2 lit until the relay picks up 2.8 ms after the coil pulse,
/// LA1's inrush, the drop-out after the pulse, and a fuse that holds.
fn relay_lamp_story(res: &Value) {
    let t = floats(&res["time"]);
    let at = |name: &str, x: f64| interp(&t, &floats(&res["signals"][name]), x);
    let (la1, la2) = (5.0 / 12.0, 1.0 / 12.0);
    // Before the pulse the normally-closed contact feeds the hot LA2.
    assert!((at("i(la2)", 5e-3) - la2).abs() < 1e-3 * la2);
    assert!(at("i(la1)", 5e-3).abs() < 1e-6);
    // Pick-up: the coil current reaches 75 % about 2 ms * ln 4 after the
    // 0.1 ms ramp; LA1 then starts cold.
    let no = floats(&res["signals"]["v(no)"]);
    let pick = t
        .iter()
        .zip(&no)
        .find(|(_, v)| **v > 6.0)
        .map(|(t, _)| *t)
        .unwrap();
    let want = 0.01 + 0.05e-3 + 2e-3 * 4f64.ln();
    assert!(
        (pick - want).abs() < 0.05e-3,
        "pick-up at {pick}, want {want}"
    );
    let peak = floats(&res["signals"]["i(la1)"])
        .into_iter()
        .fold(0.0, f64::max);
    assert!((8.0 * la1..10.0 * la1).contains(&peak), "inrush {peak}");
    assert!(at("i(la2)", 20e-3).abs() < 1e-6);
    // Still warming at the end of the pulse: above its rated current.
    let warm = at("i(la1)", 0.109);
    assert!((1.1..1.2).contains(&(warm / la1)), "{warm}");
    // Drop-out: 10 % of the coil current, 2 ms * ln 10 after the pulse.
    let back = t
        .iter()
        .zip(&floats(&res["signals"]["v(nc)"]))
        .find(|(t, v)| **t > 0.11 && **v > 6.0)
        .map(|(t, _)| *t)
        .unwrap();
    let want = 0.11 + 0.15e-3 + 2e-3 * 10f64.ln();
    assert!(
        (back - want).abs() < 0.1e-3,
        "drop-out at {back}, want {want}"
    );
    assert!(at("i(la1)", 0.13).abs() < 1e-6);
    // The fuse held: it still carries the lamp's current.
    // (LA1 leaks 12 nA through the open contact.)
    assert!((at("i(f1)", 0.2) - at("i(la2)", 0.2)).abs() < 1e-7);
    assert!(at("i(f1)", 0.2) > 0.9 * la2);
}

/// The lamp and motor parts against their element-level decks run in
/// ngspice (`lamp_inrush_parts.cir`, `motor_runup_parts.cir`).
#[test]
fn lamp_and_motor_parts_match_ngspice() {
    let pulse = |v2: f64, edge: f64| {
        json!({ "type": "pulse", "v1": 0, "v2": v2, "delay": 1e-3, "rise": edge,
            "fall": edge, "width": 1, "period": 2 })
    };
    let cases = [
        (
            "lamp_inrush_parts",
            json!({ "kind": "lamp", "ref": "LA1", "value": "12V 5W" }),
            pulse(12.0, 50e-6),
            Some(json!({ "kind": "resistor", "ref": "R1", "value": "0.1" })),
            json!({ "tstop": 0.2, "tstep": 50e-6, "max_points": 1_000_000 }),
            vec![("v(a)", "v(a)")],
        ),
        (
            "motor_runup_parts",
            json!({ "kind": "dc_motor", "ref": "M1" }),
            pulse(12.0, 1e-3),
            None,
            json!({ "tstop": 0.6, "tstep": 0.5e-3, "max_points": 1_000_000 }),
            vec![("v(rpm)", "v(m1.rpm)"), ("v(m)", "v(m1.m)")],
        ),
    ];
    for (name, part, wave, series, tran, columns) in cases {
        let mut steps = vec![
            json!({ "command": "schematic.add_component", "params": {
                "kind": "voltage_source", "ref": "V1", "source": wave } }),
            json!({ "command": "schematic.add_component", "params": { "kind": "ground" } }),
            json!({ "command": "schematic.add_component", "params": part }),
            json!({ "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } }),
        ];
        let reference = part["ref"].as_str().unwrap().to_owned();
        if let Some(r) = series {
            steps.push(json!({ "command": "schematic.add_component", "params": r }));
            steps.push(json!({ "command": "schematic.connect",
                "params": { "a": "V1.1", "b": "R1.1", "net": "in" } }));
            steps.push(json!({ "command": "schematic.connect",
                "params": { "a": "R1.2", "b": format!("{reference}.1"), "net": "a" } }));
        } else {
            steps.push(json!({ "command": "schematic.connect",
                "params": { "a": "V1.1", "b": format!("{reference}.1"), "net": "in" } }));
        }
        steps.push(json!({ "command": "schematic.connect",
            "params": { "a": format!("{reference}.2"), "b": "GND1.1" } }));
        let (reg, mut s) = session_with(Value::Array(steps));
        let res = reg.call(&mut s, "sim.run_tran", &tran).unwrap();
        let t = floats(&res["time"]);
        let (header, rows) = golden(name);
        for (theirs, ours) in columns {
            let col = header.iter().position(|h| h == theirs).unwrap();
            let ys = floats(&res["signals"][ours]);
            let peak = rows.iter().map(|r| r[col].abs()).fold(0.0, f64::max);
            let worst = rows
                .iter()
                .map(|r| (interp(&t, &ys, r[0]) - r[col]).abs())
                .fold(0.0, f64::max);
            // The armature current steps at the supply's 1 ms edges.
            assert!(worst <= 1e-3 * peak, "{name} {ours}: {worst} of {peak}");
        }
    }
}

/// Exercise 20 of the guide: a 0.3 A fuse rides through LA1's inrush,
/// a 0.25 A fuse melts on it although the lamp's steady 0.42 A is below
/// its 0.5 A minimum fusing current.
#[test]
fn a_small_fuse_melts_on_the_lamp_inrush() {
    let reg = Registry::builtin();
    for (rating, melts) in [("0.3A", false), ("0.25A", true)] {
        let mut s = Session::new();
        let example = json!({ "name": "relay_lamp" });
        reg.call(&mut s, "document.load_example", &example).unwrap();
        let value = json!({ "ref": "F1", "value": rating });
        reg.call(&mut s, "schematic.set_value", &value).unwrap();
        let tran = json!({ "tstop": 0.2, "tstep": 50e-6 });
        let res = reg.call(&mut s, "sim.run_tran", &tran).unwrap();
        let t = floats(&res["time"]);
        let open = t
            .iter()
            .zip(&floats(&res["signals"]["i(f1)"]))
            .find(|(t, i)| **t > 0.011 && i.abs() < 1e-6)
            .map(|(t, _)| *t);
        match open {
            Some(at) => assert!(melts && (0.027..0.030).contains(&at), "{rating}: {at}"),
            None => assert!(!melts, "{rating} held"),
        }
    }
}

fn indicator<'a>(out: &'a Value, r: &str) -> &'a Value {
    out["indicators"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["ref"] == r)
        .unwrap_or_else(|| panic!("no indicator for {r}: {out}"))
}

/// An LED behind a hand switch: thrown while the live simulation runs,
/// the LED lights at once and goes dark again; undo works the same way.
#[test]
fn a_switch_thrown_during_a_live_run_lights_an_led() {
    let (reg, mut s) = session_with(json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1",
            "source": { "type": "dc", "value": 5 } } },
        { "command": "schematic.add_component", "params": { "kind": "ground" } },
        { "command": "schematic.add_component", "params": { "kind": "switch", "ref": "S1" } },
        { "command": "schematic.add_component", "params": { "kind": "resistor", "ref": "R1", "value": "330" } },
        { "command": "schematic.add_component", "params": { "kind": "led", "ref": "LED1" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "S1.1" } },
        { "command": "schematic.connect", "params": { "a": "S1.2", "b": "R1.1" } },
        { "command": "schematic.connect", "params": { "a": "R1.2", "b": "LED1.1", "net": "a" } },
        { "command": "schematic.connect", "params": { "a": "LED1.2", "b": "GND1.1" } },
    ]));
    let advance = |reg: &Registry, s: &mut Session| {
        reg.call(s, "sim.live_advance", &json!({ "dt": 1e-3 }))
            .unwrap()
    };
    assert!(
        reg.call(&mut s, "sim.live_advance", &json!({ "dt": 1e-3 }))
            .is_err()
    );
    let start = reg.call(&mut s, "sim.live_start", &json!({})).unwrap();
    assert_eq!(start["time"], 0.0);
    assert_eq!(indicator(&start, "S1")["closed"], false);
    assert!(indicator(&start, "LED1")["level"].as_f64().unwrap() < 1e-6);
    let dark = advance(&reg, &mut s);
    assert!((dark["time"].as_f64().unwrap() - 1e-3).abs() < 1e-15);
    assert!(indicator(&dark, "LED1")["level"].as_f64().unwrap() < 1e-6);

    let thrown = reg
        .call(&mut s, "schematic.toggle", &json!({ "ref": "S1" }))
        .unwrap();
    assert_eq!(thrown["state"], 1);
    let lit = advance(&reg, &mut s);
    assert_eq!(lit["restarted"], false);
    assert!((lit["time"].as_f64().unwrap() - 2e-3).abs() < 1e-15);
    // About (5 - 1.9) / 330 = 9.4 mA: half of full brightness.
    let level = indicator(&lit, "LED1")["level"].as_f64().unwrap();
    assert!((0.44..0.5).contains(&level), "{level}");
    assert_eq!(indicator(&lit, "S1")["closed"], true);

    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    let off = advance(&reg, &mut s);
    assert!(indicator(&off, "LED1")["level"].as_f64().unwrap() < 1e-6);
    // Setting a state rather than flipping it; other parts do not toggle.
    let set = json!({ "ref": "S1", "state": 1 });
    reg.call(&mut s, "schematic.toggle", &set).unwrap();
    reg.call(&mut s, "schematic.toggle", &set).unwrap();
    assert_eq!(s.doc.schematic.components["S1"].params["closed"], 1.0);
    for bad in [
        json!({ "ref": "R1" }),
        json!({ "ref": "S1", "state": 2 }),
        json!({ "ref": "X9" }),
    ] {
        assert!(reg.call(&mut s, "schematic.toggle", &bad).is_err(), "{bad}");
    }

    // A new part changes the structure: the run starts again at t = 0.
    let add = json!({ "kind": "resistor", "ref": "R2", "value": "1k" });
    reg.call(&mut s, "schematic.add_component", &add).unwrap();
    reg.call(
        &mut s,
        "schematic.connect",
        &json!({ "a": "R2.1", "b": "R1.2" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.connect",
        &json!({ "a": "R2.2", "b": "GND1.1" }),
    )
    .unwrap();
    let again = advance(&reg, &mut s);
    assert_eq!(again["restarted"], true);
    assert!((again["time"].as_f64().unwrap() - 1e-3).abs() < 1e-15);
    let stop = reg.call(&mut s, "sim.live_stop", &json!({})).unwrap();
    assert_eq!(stop["stopped"], true);
    assert!(s.live.is_none());
    assert!(
        reg.call(&mut s, "sim.live_advance", &json!({ "dt": 1e-3 }))
            .is_err()
    );
    assert!(
        reg.call(&mut s, "sim.live_advance", &json!({ "dt": 2.0 }))
            .is_err()
    );
}

/// The relay example run live in 5 ms segments tells the same story as
/// its transient: same lamp current, relay and fuse states, and the same
/// numbers again for the same segments.
#[test]
fn the_relay_example_runs_live_like_its_transient() {
    let reg = Registry::builtin();
    let live = |fuse: &str| {
        let mut s = Session::new();
        reg.call(
            &mut s,
            "document.load_example",
            &json!({ "name": "relay_lamp" }),
        )
        .unwrap();
        let value = json!({ "ref": "F1", "value": fuse });
        reg.call(&mut s, "schematic.set_value", &value).unwrap();
        let start = reg.call(&mut s, "sim.live_start", &json!({})).unwrap();
        let mut steps = vec![start];
        for _ in 0..8 {
            steps.push(
                reg.call(&mut s, "sim.live_advance", &json!({ "dt": 5e-3 }))
                    .unwrap(),
            );
        }
        (s, steps)
    };
    let (mut s, steps) = live("1A");
    // At rest LA2 glows at its rated power; LA1 is dark.
    let level = |k: usize, r: &str| indicator(&steps[k], r)["level"].as_f64().unwrap();
    assert!((level(0, "LA2") - 1.0).abs() < 2e-3, "{}", level(0, "LA2"));
    assert!(level(0, "LA1") < 1e-2);
    assert_eq!(indicator(&steps[2], "K1")["energised"], false);
    // Picked up at 12.8 ms: by 15 ms LA1 heats, LA2 cools.
    assert_eq!(indicator(&steps[3], "K1")["energised"], true);
    // (The filament warms with τ = 50 ms: T ≈ 0.4 after 27 ms.)
    assert!(level(8, "LA1") > 0.3 && level(8, "LA2") < level(0, "LA2"));
    assert_eq!(indicator(&steps[8], "F1")["blown"], false);
    let t = steps[8]["time"].as_f64().unwrap();
    assert!((t - 0.04).abs() < 1e-12, "{t}");
    let tran = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 0.04, "tstep": 50e-6 }),
        )
        .unwrap();
    let want = *floats(&tran["signals"]["i(la1)"]).last().unwrap();
    let got = steps[8]["values"]["i(la1)"].as_f64().unwrap();
    assert!((got - want).abs() < 1e-3 * want, "{got} vs {want}");
    // Deterministic, and a small fuse melts on the inrush.
    assert_eq!(live("1A").1, steps);
    let (_, small) = live("0.25A");
    assert_eq!(indicator(&small[8], "F1")["blown"], true);
    assert_eq!(indicator(&small[4], "F1")["blown"], false);
}

#[test]
fn a_motor_spins_up_live() {
    let (reg, mut s) = session_with(json!([
        { "command": "schematic.add_component", "params": { "kind": "voltage_source", "ref": "V1",
            "source": { "type": "dc", "value": 12 } } },
        { "command": "schematic.add_component", "params": { "kind": "ground" } },
        { "command": "schematic.add_component", "params": { "kind": "push_button", "ref": "S1" } },
        { "command": "schematic.add_component", "params": { "kind": "dc_motor", "ref": "M1" } },
        { "command": "schematic.connect", "params": { "a": "V1.2", "b": "GND1.1" } },
        { "command": "schematic.connect", "params": { "a": "V1.1", "b": "S1.1" } },
        { "command": "schematic.connect", "params": { "a": "S1.2", "b": "M1.1" } },
        { "command": "schematic.connect", "params": { "a": "M1.2", "b": "GND1.1" } },
    ]));
    reg.call(&mut s, "sim.live_start", &json!({})).unwrap();
    let rpm = |s: &mut Session| {
        let out = reg
            .call(s, "sim.live_advance", &json!({ "dt": 0.05 }))
            .unwrap();
        indicator(&out, "M1")["rpm"].as_f64().unwrap()
    };
    assert!(rpm(&mut s).abs() < 1.0);
    reg.call(&mut s, "schematic.toggle", &json!({ "ref": "S1" }))
        .unwrap();
    let mut speeds = Vec::new();
    for _ in 0..6 {
        speeds.push(rpm(&mut s));
    }
    // Pressed: speeds up towards ~22,000 rpm with τ ≈ 0.12 s.
    assert!(speeds.windows(2).all(|w| w[1] > w[0]), "{speeds:?}");
    assert!((15_000.0..22_500.0).contains(&speeds[5]), "{speeds:?}");
    // Released: it coasts down.
    reg.call(&mut s, "schematic.toggle", &json!({ "ref": "S1" }))
        .unwrap();
    let coast = rpm(&mut s);
    assert!(coast < speeds[5], "{coast}");
}

/// The live panel example (guide exercise 21): each switch does its job
/// while the live simulation runs, and the freewheeling diode keeps the
/// relay coil's voltage near −0.7 V when the push button lets go.
#[test]
fn the_live_panel_switches_its_loads() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "live_panel" }),
    )
    .unwrap();
    reg.call(&mut s, "sim.live_start", &json!({})).unwrap();
    let step = |s: &mut Session, dt: f64| {
        reg.call(
            s,
            "sim.live_advance",
            &json!({ "dt": dt, "max_points": 1000 }),
        )
        .unwrap()
    };
    let toggle = |s: &mut Session, r: &str| {
        reg.call(s, "schematic.toggle", &json!({ "ref": r }))
            .unwrap();
    };
    let dark = step(&mut s, 0.01);
    assert!(indicator(&dark, "LED1")["level"].as_f64().unwrap() < 1e-6);
    toggle(&mut s, "S1");
    toggle(&mut s, "S2");
    toggle(&mut s, "S3");
    let mut out = step(&mut s, 0.05);
    for _ in 0..9 {
        out = step(&mut s, 0.05);
    }
    // About (12 - 1.95) / 560 = 18 mA: nearly full brightness.
    let led = indicator(&out, "LED1")["level"].as_f64().unwrap();
    assert!((0.85..0.95).contains(&led), "{led}");
    let rpm = indicator(&out, "M1")["rpm"].as_f64().unwrap();
    assert!(rpm > 20_000.0, "{rpm}");
    assert_eq!(indicator(&out, "K1")["energised"], true);
    assert!(indicator(&out, "LA1")["level"].as_f64().unwrap() > 0.95);
    assert_eq!(indicator(&out, "F1")["blown"], false);
    // Let go of the button: the coil current flows on through D1.
    toggle(&mut s, "S3");
    let off = step(&mut s, 0.02);
    let coil = floats(&off["trace"]["signals"]["v(coil)"]);
    let lowest = coil.iter().copied().fold(f64::INFINITY, f64::min);
    assert!((-1.0..-0.4).contains(&lowest), "{lowest}");
    let later = step(&mut s, 0.2);
    assert_eq!(indicator(&later, "K1")["energised"], false);
    assert!(indicator(&later, "LA1")["level"].as_f64().unwrap() < 0.5);
    // Question 2: a 0.25 A fuse set during the run melts on the inrush.
    let small = json!({ "ref": "F1", "value": "0.25A" });
    reg.call(&mut s, "schematic.set_value", &small).unwrap();
    toggle(&mut s, "S3");
    let blown = step(&mut s, 0.1);
    assert_eq!(blown["restarted"], false);
    assert_eq!(indicator(&blown, "F1")["blown"], true);
    assert!(indicator(&blown, "LA1")["level"].as_f64().unwrap() < 0.5);
    // Question 3: without D1 the run restarts, and letting go of the
    // button sends the coil far below ground.
    reg.call(
        &mut s,
        "schematic.remove_component",
        &json!({ "ref": "D1" }),
    )
    .unwrap();
    let again = step(&mut s, 0.05);
    assert_eq!(again["restarted"], true);
    toggle(&mut s, "S3");
    let spike = step(&mut s, 0.02);
    let coil = floats(&spike["trace"]["signals"]["v(coil)"]);
    let lowest = coil.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(lowest < -100.0, "{lowest}");
}

fn board_of(reg: &Registry, s: &mut Session) -> Value {
    reg.call(s, "pcb.inspect", &json!({})).unwrap()
}

#[test]
fn every_example_goes_onto_a_board_without_overlaps() {
    let reg = Registry::builtin();
    for name in crate::examples::NAMES {
        let mut s = Session::new();
        reg.call(&mut s, "document.load_example", &json!({ "name": name }))
            .unwrap();
        let out = reg
            .call(&mut s, "pcb.update_from_schematic", &json!({}))
            .unwrap();
        assert_eq!(out["problems"], json!([]), "{name}");
        assert_eq!(out["outline_fitted"], true, "{name}");
        let board = board_of(&reg, &mut s);
        assert_eq!(
            board["violations"],
            json!([]),
            "{name}: {}",
            board["violations"]
        );
        // Every part with a footprint is there, each pad on its pin's net.
        let sch = s.doc.schematic.flat().unwrap();
        let parts: Vec<&str> = sch
            .components
            .values()
            .filter(|c| crate::pcb::footprint_name(c).is_some())
            .map(|c| c.reference.as_str())
            .collect();
        let placed: Vec<&str> = s
            .doc
            .board
            .placements
            .iter()
            .map(|p| p.reference.as_str())
            .collect();
        assert_eq!(placed, parts, "{name}");
        assert!(!placed.is_empty(), "{name}");
        let nets = sch.nets();
        for p in &s.doc.board.placements {
            let c = &sch.components[&p.reference];
            let fp = cc_pcb_geom::footprint::by_name(&p.footprint.name).unwrap();
            let map = crate::pcb::pad_map(&sch, c, &fp).unwrap();
            for (pin, pad) in &map {
                let net = nets
                    .iter()
                    .find(|n| {
                        n.pins
                            .iter()
                            .any(|x| x.component == p.reference && &x.pin == pin)
                    })
                    .map(|n| n.name.clone());
                assert_eq!(
                    p.nets.get(pad).cloned(),
                    net,
                    "{name} {} {pin}",
                    p.reference
                );
            }
        }
        // The same schematic gives the same board.
        let mut again = Session::new();
        reg.call(
            &mut again,
            "document.load_example",
            &json!({ "name": name }),
        )
        .unwrap();
        reg.call(&mut again, "pcb.update_from_schematic", &json!({}))
            .unwrap();
        assert_eq!(again.doc.board, s.doc.board, "{name}");
    }
}

#[test]
fn footprints_are_assigned_and_the_board_follows_the_schematic() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "ce_amplifier" }),
    )
    .unwrap();
    let lib = reg.call(&mut s, "pcb.footprints", &json!({})).unwrap();
    assert!(lib["footprints"].as_array().unwrap().len() >= 40);
    let to92 = reg
        .call(&mut s, "pcb.footprints", &json!({ "name": "to-92" }))
        .unwrap();
    assert_eq!(to92["footprint"]["pads"].as_array().unwrap().len(), 3);
    let q = s
        .doc
        .schematic
        .components
        .values()
        .find(|c| c.kind == cc_doc::ComponentKind::Npn)
        .unwrap()
        .reference
        .clone();
    // The default TO-92 pinout, then SOT-23 and a map of one's own.
    let out = reg
        .call(
            &mut s,
            "schematic.set_footprint",
            &json!({ "ref": q, "footprint": "default" }),
        )
        .unwrap();
    assert_eq!(out["footprint"], "TO-92");
    assert_eq!(out["pins"], json!({ "B": "2", "C": "3", "E": "1" }));
    let out = reg
        .call(
            &mut s,
            "schematic.set_footprint",
            &json!({ "ref": q, "footprint": "sot-23" }),
        )
        .unwrap();
    assert_eq!(out["footprint"], "SOT-23");
    assert_eq!(out["pins"], json!({ "B": "1", "C": "3", "E": "2" }));
    let mine = json!({ "ref": q, "footprint": "TO-92", "pins": { "E": "3", "C": "1" } });
    let out = reg.call(&mut s, "schematic.set_footprint", &mine).unwrap();
    assert_eq!(out["pins"], json!({ "B": "2", "C": "1", "E": "3" }));
    for bad in [
        json!({ "ref": q, "footprint": "QFN-32" }),
        json!({ "ref": q, "footprint": "TO-92", "pins": { "E": "2" } }),
        json!({ "ref": q, "footprint": "TO-92", "pins": { "X": "1" } }),
        json!({ "ref": q, "footprint": "TO-92", "pins": { "E": "9" } }),
        json!({ "ref": q, "footprint": "AXIAL-10.16" }),
        json!({ "ref": "GND1", "footprint": "TO-92" }),
        json!({ "ref": "Q99", "footprint": "TO-92" }),
    ] {
        let e = reg.call(&mut s, "schematic.set_footprint", &bad);
        assert!(e.is_err(), "{bad}");
    }
    let e = reg
        .call(
            &mut s,
            "schematic.set_footprint",
            &json!({ "ref": q, "footprint": "QFN-32" }),
        )
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("not yet supported: footprint"), "{e}");

    // A simulation result survives board edits, not schematic edits.
    reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let out = reg
        .call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert!(s.last_op.is_some());
    let n = s.doc.board.placements.len();
    assert_eq!(out["added"].as_array().unwrap().len(), n);
    let tr = s.doc.board.placement(&q).unwrap();
    assert_eq!(tr.footprint.name, "TO-92");
    let at = tr.at;
    reg.call(
        &mut s,
        "pcb.place",
        &json!({ "ref": q, "x": 12.7, "y": 25.4, "rotation": 90, "side": "bottom" }),
    )
    .unwrap();
    let tr = s.doc.board.placement(&q).unwrap();
    assert_eq!((tr.at.x.0, tr.at.y.0), (12_700_000, 25_400_000));
    assert_eq!((tr.rotation, tr.is_bottom()), (90, true));
    reg.call(
        &mut s,
        "pcb.move",
        &json!({ "refs": [q], "dx": -2.54, "dy": 0 }),
    )
    .unwrap();
    assert_eq!(s.doc.board.placement(&q).unwrap().at.x.0, 10_160_000);
    assert!(s.last_op.is_some());
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert_eq!(s.doc.board.placement(&q).unwrap().at, at);
    assert!(
        reg.call(&mut s, "pcb.place", &json!({ "ref": "R99", "x": 0 }))
            .is_err()
    );
    assert!(
        reg.call(
            &mut s,
            "pcb.move",
            &json!({ "refs": [q], "dx": 999, "dy": 999 })
        )
        .and_then(|_| reg.call(
            &mut s,
            "pcb.move",
            &json!({ "refs": [q], "dx": 999, "dy": 0 })
        ))
        .is_err()
    );

    // Off the board, back on with another footprint, updated in place.
    let r = s
        .doc
        .schematic
        .components
        .values()
        .find(|c| c.kind == cc_doc::ComponentKind::Resistor)
        .unwrap()
        .reference
        .clone();
    let r_at = s.doc.board.placement(&r).unwrap().at;
    reg.call(
        &mut s,
        "schematic.set_footprint",
        &json!({ "ref": r, "footprint": "" }),
    )
    .unwrap();
    assert!(s.last_op.is_none());
    let out = reg
        .call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert_eq!(out["removed"], json!([r]));
    reg.call(
        &mut s,
        "schematic.set_footprint",
        &json!({ "ref": r, "footprint": "CHIP-0805" }),
    )
    .unwrap();
    let out = reg
        .call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert_eq!(out["added"], json!([r]));
    // A new part goes right of the board, clear of everything.
    let bounds = s.doc.board.outline_bounds().unwrap();
    assert!(s.doc.board.placement(&r).unwrap().at.x > bounds.max.x);
    assert_ne!(s.doc.board.placement(&r).unwrap().at, r_at);
    reg.call(
        &mut s,
        "schematic.set_value",
        &json!({ "ref": r, "value": "3.3k" }),
    )
    .unwrap();
    let out = reg
        .call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert_eq!(out["changed"], json!([r]));
    assert_eq!(s.doc.board.placement(&r).unwrap().value, "3.3k");
    let board = board_of(&reg, &mut s);
    let outside: Vec<&Value> = board["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["rule"] == "outside_board")
        .collect();
    assert_eq!(outside.len(), 1);
    // Arranging again brings it in and fits the board.
    reg.call(&mut s, "pcb.arrange", &json!({})).unwrap();
    let board = board_of(&reg, &mut s);
    assert_eq!(board["violations"], json!([]), "{}", board["violations"]);
    assert!(board["airwires"].as_array().unwrap().len() >= 5);
    assert!(board["airwire_length_mm"].as_f64().unwrap() > 10.0);
    reg.call(
        &mut s,
        "pcb.set_outline",
        &json!({ "width": 10, "height": 10 }),
    )
    .unwrap();
    assert_eq!(board_of(&reg, &mut s)["size_mm"], json!([10.0, 10.0]));
    // The board survives a save and load.
    let text = s.doc.to_json().unwrap();
    assert_eq!(cc_doc::Document::from_json(&text).unwrap(), s.doc);
}

#[test]
fn an_empty_board_is_filled_inside_its_outline() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "led_resistor" }),
    )
    .unwrap();
    assert!(reg.call(&mut s, "pcb.arrange", &json!({})).is_err());
    reg.call(
        &mut s,
        "pcb.set_outline",
        &json!({ "width": 80, "height": 60, "x": 10, "y": 10 }),
    )
    .unwrap();
    let out = reg
        .call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert_eq!(out["outline_fitted"], false);
    let b = board_of(&reg, &mut s);
    assert_eq!(b["size_mm"], json!([80.0, 60.0]));
    assert_eq!(b["violations"], json!([]), "{}", b["violations"]);
    // The LED's pad 1 is its cathode.
    let led = b["placements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["footprint"] == "LED-5MM")
        .unwrap();
    let c = &s.doc.schematic.components[led["ref"].as_str().unwrap()];
    let nets = s.doc.schematic.nets();
    let cathode = nets
        .iter()
        .find(|n| {
            n.pins
                .iter()
                .any(|p| p.component == c.reference && p.pin == "2")
        })
        .unwrap();
    let pad1 = led["pads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "1")
        .unwrap();
    assert_eq!(pad1["net"], json!(cathode.name));
}

#[test]
fn footprint_choices_fit_the_part() {
    let mut sch = cc_doc::Schematic::default();
    use cc_doc::ComponentKind as K;
    for (kind, r) in [
        (K::Resistor, "R1"),
        (K::Npn, "Q1"),
        (K::OpAmp, "U1"),
        (K::Relay, "K1"),
    ] {
        sch.add_component(kind, Some(r), Some("1k".into()), None)
            .unwrap();
    }
    let fits = |r: &str| crate::pcb::compatible(&sch, &sch.components[r]);
    let r = fits("R1");
    assert_eq!(r.first().map(String::as_str), Some("AXIAL-10.16"));
    assert!(r.contains(&"CHIP-0805".to_owned()) && r.contains(&"HEADER-1X2".to_owned()));
    assert!(!r.contains(&"TO-92".to_owned()) && !r.contains(&"DIP-8".to_owned()));
    let q = fits("Q1");
    assert!(
        ["TO-92", "TO-220", "SOT-23", "SOT-223", "HEADER-1X3"]
            .iter()
            .all(|f| q.contains(&(*f).to_owned()))
    );
    assert!(!q.contains(&"DIP-8".to_owned()));
    let u = fits("U1");
    assert_eq!(u.first().map(String::as_str), Some("DIP-8"));
    assert!(u.contains(&"SOIC-8".to_owned()));
    assert_eq!(fits("K1"), vec!["RELAY-SPDT".to_owned()]);
}

/// The numbers quoted in Exercise 22 of `docs/tr/BASLANGIC.md`.
#[test]
fn the_board_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "ce_amplifier" }),
    )
    .unwrap();
    reg.call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    let b = board_of(&reg, &mut s);
    let refs: Vec<&str> = b["placements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["ref"].as_str().unwrap())
        .collect();
    assert_eq!(refs, ["C1", "Q1", "R1", "R2", "RC", "RE", "V1", "V2"]);
    assert_eq!(b["size_mm"], json!([60.0, 41.0]));
    assert_eq!(b["airwires"].as_array().unwrap().len(), 11);
    let nets: std::collections::BTreeSet<String> = s
        .doc
        .board
        .placements
        .iter()
        .flat_map(|p| p.nets.values().cloned())
        .collect();
    assert_eq!(nets.len(), 6);
    let len = b["airwire_length_mm"].as_f64().unwrap();
    assert!((165.0..175.0).contains(&len), "{len}");
    let foot = |r: &str| s.doc.board.placement(r).unwrap().footprint.name.clone();
    assert_eq!(foot("C1"), "RADIAL-2.5-D6.3");
    assert_eq!(foot("V1"), "TERMINAL-2");
    // Q1 to SOT-23: highlighted update, same place.
    let at = s.doc.board.placement("Q1").unwrap().at;
    reg.call(
        &mut s,
        "schematic.set_footprint",
        &json!({ "ref": "Q1", "footprint": "SOT-23" }),
    )
    .unwrap();
    let out = reg
        .call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert_eq!(out["changed"], json!(["Q1"]));
    assert_eq!(s.doc.board.placement("Q1").unwrap().at, at);
    // A 40 × 30 mm board is too small; arranging grows it again.
    reg.call(
        &mut s,
        "pcb.set_outline",
        &json!({ "width": 40, "height": 30 }),
    )
    .unwrap();
    let v = board_of(&reg, &mut s)["violations"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(v, 4);
    reg.call(&mut s, "pcb.arrange", &json!({})).unwrap();
    let b = board_of(&reg, &mut s);
    assert_eq!(b["violations"], json!([]));
    assert_eq!(b["size_mm"], json!([60.0, 41.0]));
}

#[test]
fn every_example_board_autoroutes_cleanly() {
    let reg = Registry::builtin();
    for name in crate::examples::NAMES {
        let mut s = Session::new();
        reg.call(&mut s, "document.load_example", &json!({ "name": name }))
            .unwrap();
        reg.call(&mut s, "pcb.update_from_schematic", &json!({}))
            .unwrap();
        let before = board_of(&reg, &mut s)["airwires"].as_array().unwrap().len();
        let out = reg.call(&mut s, "pcb.autoroute", &json!({})).unwrap();
        assert_eq!(out["routed"].as_array().unwrap().len(), before, "{name}");
        let drc = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
        assert_eq!(
            drc["violations"],
            json!([]),
            "{name}: {}",
            drc["violations"]
        );
        assert_eq!(out["unrouted"], 0, "{name}: {}", out["failed"]);
    }
}

#[test]
fn traces_vias_and_routing_commands() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "ce_amplifier" }),
    )
    .unwrap();
    reg.call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    let b = board_of(&reg, &mut s);
    let wires = b["airwires"].as_array().unwrap().clone();
    let pad = |r: &str, n: &str| -> [f64; 2] {
        let p = b["placements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["ref"] == r)
            .unwrap();
        let d = p["pads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == n)
            .unwrap();
        [d["x"].as_f64().unwrap(), d["y"].as_f64().unwrap()]
    };
    let board0 = s.doc.board.clone();
    let net_of = |r: &str, n: &str| board0.placement(r).unwrap().nets.get(n).cloned();
    // One connection, routed around the other parts.
    let w0 = &wires[0];
    let out = reg
        .call(
            &mut s,
            "pcb.route_connection",
            &json!({ "from": w0["from"], "to": w0["to"] }),
        )
        .unwrap();
    assert_eq!(out["layer"], "bottom");
    assert_eq!(out["net"], w0["net"]);
    assert_eq!(out["unrouted"], wires.len() - 1);
    // A straight trace between two pads of different nets is a short.
    let (r1a, r1b) = (pad("R1", "1"), pad("R1", "2"));
    assert_ne!(net_of("R1", "1"), net_of("R1", "2"));
    let e = reg
        .call(
            &mut s,
            "pcb.route_trace",
            &json!({ "points": [r1a, r1b], "layer": "top" }),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("short"), "{e}");
    let e = reg
        .call(
            &mut s,
            "pcb.route_trace",
            &json!({ "points": [[-50.0, -50.0], [-40.0, -50.0]], "layer": "top" }),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("no copper"), "{e}");
    // A stub from a pad takes the pad's net.
    let out = reg
        .call(
            &mut s,
            "pcb.route_trace",
            &json!({ "points": [r1a, [r1a[0], r1a[1] + 2.54]], "layer": "top", "width": 0.8 }),
        )
        .unwrap();
    assert_eq!(out["net"].as_str().map(str::to_owned), net_of("R1", "1"));
    assert_eq!(out["width_mm"], 0.8);
    assert_eq!(out["trace"], 1);
    // A via at the stub's end; one on no copper needs a net.
    let via = reg
        .call(
            &mut s,
            "pcb.add_via",
            &json!({ "x": r1a[0], "y": r1a[1] + 2.54 }),
        )
        .unwrap();
    assert_eq!(via["net"], out["net"]);
    assert!(
        reg.call(&mut s, "pcb.add_via", &json!({ "x": -5.0, "y": -5.0 }))
            .is_err()
    );
    assert!(
        reg.call(
            &mut s,
            "pcb.add_via",
            &json!({ "x": 1.0, "y": 1.0, "net": "no-such-net" })
        )
        .is_err()
    );
    assert!(
        reg.call(
            &mut s,
            "pcb.add_via",
            &json!({ "x": 1.0, "y": 1.0, "net": out["net"], "drill": 1.0, "diameter": 0.8 })
        )
        .is_err()
    );
    let b = board_of(&reg, &mut s);
    assert_eq!(b["traces"].as_array().unwrap().len(), 2);
    assert_eq!(b["vias"].as_array().unwrap().len(), 1);
    // Delete checks numbers; undo brings things back.
    assert!(
        reg.call(&mut s, "pcb.delete", &json!({ "traces": [7] }))
            .is_err()
    );
    assert!(reg.call(&mut s, "pcb.delete", &json!({})).is_err());
    let d = reg
        .call(
            &mut s,
            "pcb.delete",
            &json!({ "traces": [1, 1], "vias": [0] }),
        )
        .unwrap();
    assert_eq!(
        (d["traces"].clone(), d["vias"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(s.doc.board.traces.len(), 1);
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert_eq!((s.doc.board.traces.len(), s.doc.board.vias.len()), (2, 1));
    // Unroute one net, then all; autoroute everything.
    let net = w0["net"].as_str().unwrap();
    let u = reg
        .call(&mut s, "pcb.unroute", &json!({ "net": net }))
        .unwrap();
    assert_eq!(u["traces"], 1);
    let u = reg.call(&mut s, "pcb.unroute", &json!({})).unwrap();
    assert_eq!(
        (u["traces"].clone(), u["vias"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(u["unrouted"], wires.len());
    let one_side = reg
        .call(&mut s, "pcb.autoroute", &json!({ "layers": ["bottom"] }))
        .unwrap();
    // This board fits on one side.
    assert_eq!(one_side["failed"], json!([]));
    assert_eq!(one_side["unrouted"], 0);
    reg.call(&mut s, "pcb.unroute", &json!({})).unwrap();
    let all = reg.call(&mut s, "pcb.autoroute", &json!({})).unwrap();
    assert_eq!(all["unrouted"], 0);
    assert_eq!(all["violations"], 0);
    let drc = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
    assert_eq!(
        (drc["passed"].clone(), drc["unrouted"].clone()),
        (json!(true), json!(0))
    );
    // Rules: checked, kept on the board, used by the DRC.
    assert!(
        reg.call(&mut s, "pcb.set_rules", &json!({ "trace_width": 0.1 }))
            .is_err()
    );
    assert!(
        reg.call(&mut s, "pcb.set_rules", &json!({ "via_drill": 2.0 }))
            .is_err()
    );
    assert!(
        reg.call(&mut s, "pcb.set_rules", &json!({ "min_clearance": 50.0 }))
            .is_err()
    );
    let r = reg
        .call(&mut s, "pcb.set_rules", &json!({ "min_clearance": 0.5 }))
        .unwrap();
    assert_eq!(r["rules"]["min_clearance"], 0.5);
    assert_eq!(reg.call(&mut s, "pcb.rules", &json!({})).unwrap(), r);
    let strict = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
    assert!(!strict["violations"].as_array().unwrap().is_empty());
    // The board survives saving; a hostile board does not load.
    let text = s.doc.to_json().unwrap();
    let back = cc_doc::Document::from_json(&text).unwrap();
    assert_eq!(back.board, s.doc.board);
    let mut bad = s.doc.clone();
    bad.board.traces[0].width = cc_math::units::Nm(0);
    assert!(cc_doc::Document::from_json(&bad.to_json().unwrap()).is_err());
    let mut bad = s.doc.clone();
    bad.board.vias.push(cc_pcb_geom::board::Via {
        net: "x".into(),
        at: cc_math::geom::Point::new(cc_math::units::Nm(i64::MAX), cc_math::units::Nm(0)),
        drill: cc_math::units::Nm(1),
        diameter: cc_math::units::Nm(2),
    });
    assert!(cc_doc::Document::from_json(&bad.to_json().unwrap()).is_err());
}

#[test]
fn the_routing_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "ce_amplifier" }),
    )
    .unwrap();
    reg.call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    let at = |s: &Session, r: &str, n: &str| {
        let p = s
            .doc
            .board
            .placement(r)
            .unwrap()
            .pads()
            .into_iter()
            .find(|p| p.name == n)
            .unwrap()
            .at;
        [p.x.to_mm(), p.y.to_mm()]
    };
    // Step 2: C1.1 (+) to V1.1 by hand, straight then 45°.
    let (c, v) = (at(&s, "C1", "1"), at(&s, "V1", "1"));
    let corner = [v[0] + (c[1] - v[1]).abs(), c[1]];
    let out = reg
        .call(
            &mut s,
            "pcb.route_trace",
            &json!({ "points": [c, corner, v], "layer": "bottom" }),
        )
        .unwrap();
    assert_eq!(out["net"], "in");
    assert_eq!(out["unrouted"], 10);
    assert_eq!(out["violations"], json!([]));
    // Step 4: V1.2 down and across to R2.2 runs over R2.1: a short.
    let (v2, r22) = (at(&s, "V1", "2"), at(&s, "R2", "2"));
    let out = reg
        .call(
            &mut s,
            "pcb.route_trace",
            &json!({ "points": [v2, [v2[0], r22[1]], r22], "layer": "bottom", "net": "0" }),
        )
        .unwrap();
    let found = out["violations"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["rule"], "short");
    assert!(
        found[0]["items"]
            .as_array()
            .unwrap()
            .contains(&json!("R2.1"))
    );
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    // Step 6: everything by the autorouter.
    reg.call(&mut s, "pcb.unroute", &json!({})).unwrap();
    let out = reg.call(&mut s, "pcb.autoroute", &json!({})).unwrap();
    assert_eq!(out["routed"].as_array().unwrap().len(), 11);
    assert_eq!(out["failed"], json!([]));
    assert_eq!(out["violations"], 0);
    let drc = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
    assert_eq!(drc["passed"], true);
    assert_eq!(drc["unrouted"], 0);
    // Step 7: on the bottom layer only.
    reg.call(&mut s, "pcb.unroute", &json!({})).unwrap();
    let out = reg
        .call(&mut s, "pcb.autoroute", &json!({ "layers": ["bottom"] }))
        .unwrap();
    assert_eq!(out["routed"].as_array().unwrap().len(), 11);
    assert!(
        s.doc
            .board
            .traces
            .iter()
            .all(|t| t.layer == cc_pcb_geom::stackup::Layer::BottomCopper)
    );
    // Step 8: a 0.5 mm clearance rule.
    reg.call(&mut s, "pcb.set_rules", &json!({ "min_clearance": 0.5 }))
        .unwrap();
    let drc = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
    let found = drc["violations"].as_array().unwrap();
    assert_eq!(found.len(), 7, "{found:?}");
    let own = found
        .iter()
        .filter(|v| {
            let m = v["message"].as_str().unwrap();
            m.contains("0.220 mm") && m.matches("Q1.").count() == 2
        })
        .count();
    assert_eq!(own, 2);
}

#[test]
fn every_example_board_takes_a_ground_pour_and_exports() {
    let reg = Registry::builtin();
    for name in crate::examples::NAMES {
        let mut s = Session::new();
        reg.call(&mut s, "document.load_example", &json!({ "name": name }))
            .unwrap();
        reg.call(&mut s, "pcb.update_from_schematic", &json!({}))
            .unwrap();
        reg.call(&mut s, "pcb.autoroute", &json!({})).unwrap();
        let has_gnd = s
            .doc
            .board
            .placements
            .iter()
            .any(|p| p.nets.values().any(|n| n == "0"));
        if has_gnd {
            let out = reg
                .call(&mut s, "pcb.add_pour", &json!({ "net": "0" }))
                .unwrap();
            assert!(out["pieces"].as_u64().unwrap() >= 1, "{name}");
            assert_eq!(out["unrouted"], 0, "{name}");
        }
        let drc = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
        assert_eq!(
            drc["violations"],
            json!([]),
            "{name}: {}",
            drc["violations"]
        );
        assert_eq!(drc["unrouted"], 0, "{name}");
        let fab = reg.call(&mut s, "pcb.export_fab", &json!({})).unwrap();
        assert_eq!(fab["files"].as_array().unwrap().len(), 9, "{name}");
        assert_eq!(fab["warnings"], json!([]), "{name}");
        // The one-file form holds every part, hole and net of the board.
        let one = reg.call(&mut s, "pcb.export_ipc2581", &json!({})).unwrap();
        let b = &s.doc.board;
        let nets: std::collections::BTreeSet<String> =
            b.pads().into_iter().filter_map(|p| p.net).collect();
        let holes: usize = cc_pcb_geom::export::holes(b).values().map(Vec::len).sum();
        assert_eq!(one["components"], b.placements.len(), "{name}");
        assert_eq!(one["nets"], nets.len(), "{name}");
        assert_eq!(one["holes"], holes, "{name}");
        assert_eq!(one["warnings"], json!([]), "{name}");
    }
}

#[test]
fn the_pour_and_fab_exercise_matches_the_guide() {
    use base64::Engine as _;
    let reg = Registry::builtin();
    let mut s = Session::new();
    for (cmd, p) in [
        ("document.load_example", json!({ "name": "ce_amplifier" })),
        ("pcb.update_from_schematic", json!({})),
        ("pcb.autoroute", json!({})),
    ] {
        reg.call(&mut s, cmd, &p).unwrap();
    }
    // Step 1: a ground pour on the bottom layer.
    let out = reg
        .call(&mut s, "pcb.add_pour", &json!({ "net": "0" }))
        .unwrap();
    assert_eq!(out["pour"], 0);
    assert_eq!(out["layer"], "bottom");
    assert_eq!(out["pieces"], 1);
    assert_eq!(out["area_mm2"], 2195.31);
    assert_eq!(out["unrouted"], 0);
    let inspect = reg.call(&mut s, "pcb.inspect", &json!({})).unwrap();
    assert_eq!(inspect["pours"][0]["area_mm2"], 2195.31);
    // A net that has no pad is refused.
    let err = reg
        .call(&mut s, "pcb.add_pour", &json!({ "net": "nope" }))
        .unwrap_err();
    assert!(err.to_string().contains("no pad"), "{err}");
    // Step 2: moving a part fills the pour again; undo brings the old fill back.
    let fill = s.doc.board.pours[0].fill.clone();
    reg.call(
        &mut s,
        "pcb.move",
        &json!({ "refs": ["RE"], "dx": 0, "dy": 2 }),
    )
    .unwrap();
    assert_ne!(s.doc.board.pours[0].fill, fill);
    reg.call(&mut s, "edit.undo", &json!({})).unwrap();
    assert_eq!(s.doc.board.pours[0].fill, fill);
    // Step 3: the fabrication package, the same bytes every time.
    let a = reg.call(&mut s, "pcb.export_fab", &json!({})).unwrap();
    let b = reg.call(&mut s, "pcb.export_fab", &json!({})).unwrap();
    assert_eq!(a, b);
    let names: Vec<&str> = a["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "copper_top.gbr",
            "copper_bottom.gbr",
            "soldermask_top.gbr",
            "soldermask_bottom.gbr",
            "silkscreen_top.gbr",
            "silkscreen_bottom.gbr",
            "outline.gbr",
            "drill_plated.drl",
            "README.txt"
        ]
    );
    let zip = base64::engine::general_purpose::STANDARD
        .decode(a["data_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(&zip[..4], b"PK\x03\x04");
    assert_eq!(a["bytes"], zip.len());
    let holes = cc_pcb_geom::export::holes(&s.doc.board);
    assert_eq!(holes.values().map(Vec::len).sum::<usize>(), 17);
    assert_eq!(holes.len(), 3);
    // Question 3: without traces the pour still makes the 3 ground
    // connections, and the router lays the other 8 through it.
    reg.call(&mut s, "pcb.unroute", &json!({})).unwrap();
    assert_eq!(cc_pcb_geom::ratsnest::ratsnest(&s.doc.board).len(), 8);
    let out = reg.call(&mut s, "pcb.autoroute", &json!({})).unwrap();
    assert_eq!(out["routed"].as_array().unwrap().len(), 8);
    assert_eq!(out["failed"], json!([]));
    let drc = reg.call(&mut s, "verify.drc", &json!({})).unwrap();
    assert_eq!(drc["violations"], json!([]));
    assert_eq!(drc["unrouted"], 0);
    // Removing the pour brings the ground airwires back.
    let out = reg.call(&mut s, "pcb.remove_pour", &json!({})).unwrap();
    assert_eq!(out["removed"], 1);
    assert!(s.doc.board.pours.is_empty());
    assert_eq!(out["unrouted"], 3);
    // A board without an outline cannot be exported.
    let mut empty = Session::new();
    let err = reg
        .call(&mut empty, "pcb.export_fab", &json!({}))
        .unwrap_err();
    assert!(err.to_string().contains("outline"), "{err}");
}

#[test]
fn a_saved_pour_is_filled_again_on_load() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    for (cmd, p) in [
        ("document.load_example", json!({ "name": "rc_lowpass" })),
        ("pcb.update_from_schematic", json!({})),
        ("pcb.autoroute", json!({})),
        (
            "pcb.add_pour",
            json!({ "net": "0", "layer": "top", "clearance": 0.5 }),
        ),
    ] {
        reg.call(&mut s, cmd, &p).unwrap();
    }
    let fill = s.doc.board.pours[0].fill.clone();
    let mut text = s.doc.to_json().unwrap();
    // A tampered fill in the file is replaced by the computed one.
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["board"]["pours"][0]["fill"] = json!([{ "outline": [{ "x": 0, "y": 0 }, { "x": 1, "y": 0 }, { "x": 0, "y": 1 }], "holes": [] }]);
    text = v.to_string();
    let doc = cc_doc::Document::from_json(&text).unwrap();
    assert_eq!(doc.board.pours[0].fill, fill);
    assert_eq!(doc.board.pours[0].clearance.to_mm(), 0.5);
}

/// Cycles between two toggles of the blink program's LED.
const BLINK_PERIOD: u64 = 4_112_714;

#[test]
fn mcu_commands_assemble_run_and_step() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let out = reg
        .call(
            &mut s,
            "mcu.assemble",
            &json!({ "source": crate::BLINK_ASM }),
        )
        .unwrap();
    assert_eq!(out["ok"], true);
    assert_eq!(out["words"], 14);
    assert_eq!(out["labels"]["wait"], 4);
    let hex = out["hex"].as_str().unwrap().to_owned();
    assert!(hex.starts_with(":10000000"), "{hex}");
    // The same program from its Intel HEX.
    let dis = reg
        .call(&mut s, "mcu.disassemble", &json!({ "hex": hex }))
        .unwrap();
    assert_eq!(dis["lines"][0]["text"], "sbi 0x04, 5");
    assert_eq!(dis["lines"][2]["text"], "rcall PC+2");

    // Run 0.52 s: the LED toggles every 4 112 714 cycles (257 ms).
    let run = reg
        .call(
            &mut s,
            "mcu.run",
            &json!({ "hex": hex, "max_cycles": 8_300_000 }),
        )
        .unwrap();
    assert_eq!(run["stop"], "limit");
    let times: Vec<u64> = run["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["cycle"].as_u64().unwrap())
        .collect();
    assert_eq!(times, [2, 4, 4 + BLINK_PERIOD, 4 + 2 * BLINK_PERIOD]);
    assert_eq!(run["changes"][0]["pin"], "PB5");
    assert_eq!(run["changes"][1]["drive"], "high");
    let t = run["changes"][2]["t_us"].as_f64().unwrap();
    assert!((t - 257_044.875).abs() < 1e-6, "{t}");

    // Errors come with their lines.
    let bad = reg
        .call(&mut s, "mcu.assemble", &json!({ "source": "ldi r1, 5\n" }))
        .unwrap();
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["errors"][0]["line"], 1);
    assert!(
        reg.call(&mut s, "mcu.run", &json!({ "source": "ldi r1, 5\n" }))
            .is_err()
    );

    // A button on INT0 counted by an interrupt; the CPU sleeps between.
    let counter = "
        jmp main
        .org INT0addr
        jmp pressed
        .org 0x40
    main:
        sbi PORTD, PD2
        ldi r16, 1 << ISC01
        sts EICRA, r16
        sbi EIMSK, INT0
        ldi r16, 1 << SE
        out SMCR, r16
        sei
    idle:
        sleep
        rjmp idle
    pressed:
        inc r20
        out PORTB, r20
        reti
    ";
    let inputs = json!([
        { "pin": "PD2", "at_us": 10, "level": "low" },
        { "pin": "PD2", "at_us": 20, "level": "high" },
        { "pin": "PD2", "at_us": 30, "level": "low" },
        { "pin": "PD2", "at_us": 40, "level": "float" },
        { "pin": "PD2", "at_us": 50, "level": "low" }
    ]);
    let out = reg
        .call(
            &mut s,
            "mcu.run",
            &json!({ "source": counter, "inputs": inputs, "max_cycles": 100_000 }),
        )
        .unwrap();
    assert_eq!(out["stop"], "sleep");
    assert_eq!(out["registers"][20], 3);
    assert_eq!(out["sleeping"], true);
    assert_eq!(out["flags"], "I-------");

    // The session microcontroller: load, step, inputs, reset.
    let load = reg
        .call(&mut s, "mcu.load", &json!({ "source": crate::BLINK_ASM }))
        .unwrap();
    assert_eq!(load["ok"], true);
    assert_eq!(load["line"], 2);
    assert_eq!(load["next"], "sbi 0x04, 5");
    let st = reg.call(&mut s, "mcu.step", &json!({})).unwrap();
    assert_eq!(st["pc"], 1);
    assert_eq!(st["line"], 4);
    assert_eq!(st["pins"]["PB5"], "low");
    assert_eq!(st["cycles"], 2);
    let st = reg
        .call(&mut s, "mcu.step", &json!({ "cycles": 3 }))
        .unwrap();
    // The guide: three steps take 7 cycles and push the return address.
    assert_eq!(st["cycles"], 7);
    assert_eq!(st["instructions"], 3);
    assert_eq!(st["pc_bytes"], 8);
    assert_eq!(st["sp"], 0x08FD);
    assert_eq!(st["pins"]["PB5"], "high");
    assert_eq!(st["changes"].as_array().unwrap().len(), 1);
    reg.call(
        &mut s,
        "mcu.set_input",
        &json!({ "pin": "PD7", "level": "low" }),
    )
    .unwrap();
    let st = reg
        .call(
            &mut s,
            "mcu.state",
            &json!({ "memory": { "from": 0x8FE, "count": 2 } }),
        )
        .unwrap();
    assert_eq!(st["levels"]["PD7"], "low");
    assert_eq!(st["memory"]["bytes"].as_array().unwrap().len(), 2);
    let st = reg.call(&mut s, "mcu.reset", &json!({})).unwrap();
    assert_eq!(st["pc"], 0);
    assert_eq!(st["cycles"], 0);
    assert_eq!(st["pins"]["PB5"], "input");
    assert_eq!(st["levels"]["PD7"], "low");
    // A fault stops the session program until a reset.
    reg.call(
        &mut s,
        "mcu.load",
        &json!({ "source": "ldi r16, 0x50\nout SPCR, r16\n" }),
    )
    .unwrap();
    let st = reg
        .call(&mut s, "mcu.step", &json!({ "instructions": 5 }))
        .unwrap();
    assert_eq!(st["stop"], "fault");
    assert!(st["fault"].as_str().unwrap().contains("SPCR"));
    assert!(
        reg.call(&mut Session::new(), "mcu.step", &json!({}))
            .is_err()
    );
    // In the session a sleeping chip waits for levels from outside.
    reg.call(&mut s, "mcu.load", &json!({ "source": counter }))
        .unwrap();
    let st = reg
        .call(&mut s, "mcu.step", &json!({ "cycles": 16_000 }))
        .unwrap();
    assert_eq!(st["stop"], "limit");
    assert_eq!(st["sleeping"], true);
    assert_eq!(st["cycles"], 16_000);
    for level in ["low", "high", "low"] {
        reg.call(
            &mut s,
            "mcu.set_input",
            &json!({ "pin": "PD2", "level": level }),
        )
        .unwrap();
        reg.call(&mut s, "mcu.step", &json!({ "cycles": 1000 }))
            .unwrap();
    }
    let st = reg.call(&mut s, "mcu.state", &json!({})).unwrap();
    assert_eq!(st["registers"][20], 2);
    assert_eq!(st["pins"]["PB1"], "pullup");
    assert_eq!(st["cycles"], 19_000);
    let st = reg
        .call(&mut s, "mcu.step", &json!({ "instructions": 1 }))
        .unwrap();
    assert_eq!(st["stop"], "sleep");
}

/// The numbers quoted in Exercise 26 of `docs/tr/BASLANGIC.md`.
#[test]
fn mcu_peripherals_over_commands() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    // Timer1 blink: toggles every 31 250 · 256 cycles while the CPU
    // sleeps between interrupts.
    let out = reg
        .call(
            &mut s,
            "mcu.run",
            &json!({ "source": crate::TIMER_BLINK_ASM, "max_cycles": 26_000_000 }),
        )
        .unwrap();
    assert_eq!(out["stop"], "limit");
    let toggles: Vec<u64> = out["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["pin"] == "PB5")
        .map(|c| c["cycle"].as_u64().unwrap())
        .collect();
    assert_eq!(toggles.len(), 4, "{toggles:?}");
    assert!(toggles.windows(2).skip(1).all(|w| w[1] - w[0] == 8_000_000));
    assert_eq!(out["timers"][1]["mode"], "ctc");
    assert_eq!(out["timers"][1]["divisor"], 256);
    assert_eq!(out["timers"][1]["top"], 31_249);

    // Potentiometer on A0: 2.5 V, then 1.0 V after 50 ms.
    let out = reg
        .call(
            &mut s,
            "mcu.run",
            &json!({
                "source": crate::ADC_SERIAL_ASM,
                "max_cycles": 2_000_000,
                "inputs": [
                    { "pin": "PC0", "at_us": 0, "volts": 2.5 },
                    { "pin": "PC0", "at_us": 50_000, "volts": 1.0 }
                ]
            }),
        )
        .unwrap();
    assert_eq!(out["serial"], "512\r\n204\r\n");
    assert_eq!(out["adc"], 204);
    assert_eq!(out["usart"]["tx"], true);
    assert!((out["usart"]["baud"].as_f64().unwrap() - 16e6 / 1664.0).abs() < 1e-9);
    let pwm = &out["pwm"][0];
    assert_eq!(pwm["pin"], "PD6");
    assert!((pwm["hz"].as_f64().unwrap() - 976.5625).abs() < 1e-9);
    assert!((pwm["duty"].as_f64().unwrap() - 52.0 / 256.0).abs() < 1e-12);
    assert_eq!(out["inputs"]["PC0"], 1.0);

    // Serial input in the session: an echo program.
    let echo = ".org 0\n rjmp main\n.org URXCaddr\n lds r16, UDR0\n sts UDR0, r16\n reti\n.org 0x34\nmain:\n ldi r16, 103\n sts UBRR0L, r16\n ldi r16, (1<<RXCIE0)|(1<<RXEN0)|(1<<TXEN0)\n sts UCSR0B, r16\n ldi r16, 1<<SE\n out SMCR, r16\n sei\nloop: sleep\n rjmp loop\n";
    reg.call(&mut s, "mcu.load", &json!({ "source": echo }))
        .unwrap();
    reg.call(&mut s, "mcu.step", &json!({ "cycles": 100 }))
        .unwrap();
    let w = reg
        .call(&mut s, "mcu.serial_send", &json!({ "text": "ok" }))
        .unwrap();
    assert_eq!(w["waiting"], 2);
    // Two frames in, the echo out: about 4 frames of 16 640 cycles.
    let st = reg
        .call(&mut s, "mcu.step", &json!({ "cycles": 70_000 }))
        .unwrap();
    assert_eq!(st["serial"], "ok");
    let st = reg.call(&mut s, "mcu.state", &json!({})).unwrap();
    assert_eq!(st["serial"], "");
    assert_eq!(st["usart"]["waiting"], 0);
    // Analog input in the session and the EEPROM window.
    let st = reg
        .call(
            &mut s,
            "mcu.set_input",
            &json!({ "pin": "PC3", "volts": 3.3 }),
        )
        .unwrap();
    assert_eq!(st["level"], "high");
    assert!(
        reg.call(
            &mut s,
            "mcu.set_input",
            &json!({ "pin": "PC3", "volts": 3.3, "level": "low" })
        )
        .is_err()
    );
    let st = reg
        .call(
            &mut s,
            "mcu.state",
            &json!({ "eeprom": { "from": 1020, "count": 10 } }),
        )
        .unwrap();
    assert_eq!(st["eeprom"]["bytes"], json!([255, 255, 255, 255]));
}

/// An Arduino Uno `U1` with `source`, then `parts` as (kind, ref, value)
/// and `wires`; `GND1` grounds the board.
fn uno_circuit(
    reg: &Registry,
    source: &str,
    parts: &[(&str, &str, Option<&str>)],
    wires: &[(&str, &str, Option<&str>)],
) -> Session {
    let mut s = Session::new();
    let mut add = |kind: &str, r: &str, value: Option<&str>| {
        let mut p = json!({ "kind": kind, "ref": r });
        if let Some(v) = value {
            p["value"] = json!(v);
        }
        reg.call(&mut s, "schematic.add_component", &p).unwrap();
    };
    add("arduino_uno", "U1", None);
    add("ground", "GND1", None);
    for (kind, r, value) in parts {
        add(kind, r, *value);
    }
    let ground = [("U1.GND", "GND1.1", None)];
    for (a, b, net) in ground.iter().chain(wires) {
        let mut p = json!({ "a": a, "b": b });
        if let Some(n) = net {
            p["net"] = json!(n);
        }
        reg.call(&mut s, "schematic.connect", &p).unwrap();
    }
    if !source.is_empty() {
        reg.call(
            &mut s,
            "mcu.flash",
            &json!({ "ref": "U1", "source": source }),
        )
        .unwrap();
    }
    s
}

fn sample(s: &Session, signal: &str, t: f64) -> f64 {
    s.last_tran.as_ref().unwrap().sample(signal, t).unwrap()
}

#[test]
fn an_uno_blinks_an_led_in_a_transient() {
    let reg = Registry::builtin();
    let mut s = uno_circuit(
        &reg,
        crate::TIMER_BLINK_ASM,
        &[("resistor", "R1", Some("330")), ("led", "LED1", None)],
        &[
            ("U1.D13", "R1.1", Some("pin")),
            ("R1.2", "LED1.1", None),
            ("LED1.2", "GND1.1", None),
        ],
    );
    let out = reg
        .call(&mut s, "sim.run_tran", &json!({ "tstop": 1.2 }))
        .unwrap();
    // The timer interrupts every 0.5 s: off, on, off.
    assert!(sample(&s, "v(pin)", 0.45).abs() < 0.01);
    let on = sample(&s, "v(pin)", 0.75);
    let i = sample(&s, "i(u1.d13)", 0.75);
    assert!((0.007..0.012).contains(&i), "{i}");
    // The pin and the USB supply sag by their resistances.
    assert!((on - (5.0 - i * (25.0 + 0.1))).abs() < 1e-3, "{on} {i}");
    assert!((sample(&s, "i(led1)", 0.75) - i).abs() < 1e-6);
    assert!(sample(&s, "v(pin)", 1.1).abs() < 0.01);
    // The edge is where the interrupt handler's SBI ends, within 2 µs.
    let tran = s.last_tran.as_ref().unwrap();
    let edge = tran
        .time
        .iter()
        .zip(&tran.signals["v(pin)"])
        .find(|(_, v)| **v > 2.0)
        .map(|(t, _)| *t)
        .unwrap();
    assert!((edge - 0.5).abs() < 5e-6, "{edge}");
    // Only one current per wired pin is shown, nothing of the insides.
    for name in tran.signals.keys() {
        assert!(
            !name.contains(".src") && !name.contains(".h") && !name.contains(".l"),
            "{name}"
        );
    }
    assert!(!tran.signals.contains_key("i(u1.d12)"));
    let level = out["mcu"]["U1"]["level"].as_f64().unwrap();
    assert!((level - 0.5 / 1.2).abs() < 1e-3, "{level}");
    // Same circuit, same program: the same bits.
    let first = tran.clone();
    reg.call(&mut s, "sim.run_tran", &json!({ "tstop": 1.2 }))
        .unwrap();
    assert_eq!(Some(first), s.last_tran);
    // At the operating point the chip is in reset: its pins float.
    let op = reg.call(&mut s, "sim.run_op", &Value::Null).unwrap();
    assert!(op["branch_currents"]["led1"].as_f64().unwrap().abs() < 1e-6);
    assert!(op["node_voltages"].get("u1.5v.src").is_none());
}

#[test]
fn an_uno_reads_a_divider_prints_it_and_dims_by_pwm() {
    let reg = Registry::builtin();
    let mut s = uno_circuit(
        &reg,
        crate::ADC_SERIAL_ASM,
        &[
            ("resistor", "R1", Some("30k")),
            ("resistor", "R2", Some("10k")),
            ("resistor", "R3", Some("10k")),
            ("capacitor", "C1", Some("1u")),
        ],
        &[
            ("U1.5V", "R1.1", Some("vcc")),
            ("R1.2", "R2.1", Some("a0")),
            ("R2.1", "U1.A0", None),
            ("R2.2", "GND1.1", None),
            ("U1.D6", "R3.1", Some("pwm")),
            ("R3.2", "C1.1", Some("smooth")),
            ("C1.2", "GND1.1", None),
        ],
    );
    let out = reg
        .call(&mut s, "sim.run_tran", &json!({ "tstop": 0.15 }))
        .unwrap();
    // 1.25 V of 5 V: 1024 / 4 = 256, less the divider's tiny pin load.
    let text = out["mcu"]["U1"]["serial"].as_str().unwrap();
    assert!(
        text == "255\r\n255\r\n" || text == "256\r\n256\r\n",
        "{text:?}"
    );
    // OCR0A = 63 or 64 of 256: the filtered PWM is a quarter of 5 V.
    let mean = sample(&s, "v(smooth)", 0.15);
    assert!((mean - 1.25).abs() < 0.08, "{mean}");
}

#[test]
fn an_uno_button_with_a_pull_up_works_live() {
    // The LED on D13 is on while the button on D2 is held.
    let source = "
        sbi DDRB, DDB5
        sbi PORTD, PORTD2
loop:   sbis PIND, PIND2
        sbi PORTB, PORTB5
        sbic PIND, PIND2
        cbi PORTB, PORTB5
        rjmp loop";
    let reg = Registry::builtin();
    let mut s = uno_circuit(
        &reg,
        source,
        &[
            ("push_button", "S1", None),
            ("resistor", "R1", Some("330")),
            ("led", "LED1", None),
        ],
        &[
            ("U1.D2", "S1.1", Some("button")),
            ("S1.2", "GND1.1", None),
            ("U1.D13", "R1.1", None),
            ("R1.2", "LED1.1", None),
            ("LED1.2", "GND1.1", None),
        ],
    );
    reg.call(&mut s, "sim.live_start", &Value::Null).unwrap();
    let advance = |s: &mut Session| {
        let mut out = Value::Null;
        for _ in 0..2 {
            out = reg
                .call(s, "sim.live_advance", &json!({ "dt": 0.02 }))
                .unwrap();
        }
        let show = |r: &str| {
            let all = out["indicators"].as_array().unwrap();
            all.iter().find(|i| i["ref"] == r).unwrap()["level"]
                .as_f64()
                .unwrap()
        };
        let levels = (show("U1"), show("LED1"));
        (out, levels)
    };
    let (out, (board, led)) = advance(&mut s);
    assert!(board < 0.01 && led < 0.01);
    // The pull-up holds the pin high.
    assert!(out["values"]["v(button)"].as_f64().unwrap() > 4.9);
    reg.call(&mut s, "schematic.toggle", &json!({ "ref": "S1" }))
        .unwrap();
    let (out, (board, led)) = advance(&mut s);
    assert!(board > 0.99 && led > 0.3, "{board} {led}");
    assert_eq!(out["restarted"], false);
    let i = out["values"]["i(u1.d2)"].as_f64().unwrap();
    assert!((i - 5.0 / 35e3).abs() < 1e-6, "{i}");
    reg.call(&mut s, "schematic.toggle", &json!({ "ref": "S1" }))
        .unwrap();
    assert!(advance(&mut s).1.0 < 0.01);
    // A new program starts the run again.
    reg.call(
        &mut s,
        "mcu.flash",
        &json!({ "ref": "U1", "source": "loop: rjmp loop" }),
    )
    .unwrap();
    let out = reg
        .call(&mut s, "sim.live_advance", &json!({ "dt": 0.01 }))
        .unwrap();
    assert_eq!(out["restarted"], true);
    assert!((out["time"].as_f64().unwrap() - 0.01).abs() < 1e-12);
}

#[test]
fn a_live_uno_answers_serial_text() {
    // Echoes every byte plus one.
    let source = "
        ldi r16, 103
        sts UBRR0L, r16
        ldi r16, (1<<RXEN0)|(1<<TXEN0)
        sts UCSR0B, r16
loop:   lds r16, UCSR0A
        sbrs r16, RXC0
        rjmp loop
        lds r17, UDR0
        inc r17
        sts UDR0, r17
        rjmp loop";
    let reg = Registry::builtin();
    let mut s = uno_circuit(&reg, source, &[], &[]);
    let send = json!({ "ref": "U1", "text": "HAL" });
    assert!(reg.call(&mut s, "mcu.serial_send", &send).is_err());
    reg.call(&mut s, "sim.live_start", &Value::Null).unwrap();
    reg.call(&mut s, "sim.live_advance", &json!({ "dt": 1e-3 }))
        .unwrap();
    reg.call(&mut s, "mcu.serial_send", &send).unwrap();
    assert!(
        reg.call(
            &mut s,
            "mcu.serial_send",
            &json!({ "ref": "U9", "text": "x" })
        )
        .is_err()
    );
    let mut text = String::new();
    for _ in 0..5 {
        let out = reg
            .call(&mut s, "sim.live_advance", &json!({ "dt": 1e-3 }))
            .unwrap();
        text.push_str(out["indicators"][0]["serial"].as_str().unwrap());
    }
    assert_eq!(text, "IBM");
}

#[test]
fn two_unos_wake_each_other() {
    // U1 pulses D7 for 10 µs every 100 µs; U2 sleeps and counts the
    // rising edges on INT0 (D2) in r20, showing bit 0 on D13.
    let pulses = "
        sbi DDRD, DDD7
loop:   sbi PORTD, PORTD7
        ldi r16, 52
a:      dec r16
        brne a
        cbi PORTD, PORTD7
        ldi r17, 2
b:      ldi r16, 239
c:      dec r16
        brne c
        dec r17
        brne b
        rjmp loop";
    let counter = "
        .org 0
        rjmp main
        .org INT0addr
        sbi PINB, PINB5
        reti
        .org 0x34
main:   sbi DDRB, DDB5
        ldi r16, (1<<ISC01)|(1<<ISC00)
        sts EICRA, r16
        sbi EIMSK, INT0
        ldi r16, 1<<SE
        out SMCR, r16
        sei
loop:   sleep
        rjmp loop";
    let reg = Registry::builtin();
    let mut s = uno_circuit(
        &reg,
        pulses,
        &[
            ("arduino_uno", "U2", None),
            ("resistor", "R1", Some("1k")),
            ("resistor", "R2", Some("10k")),
        ],
        &[
            ("U2.GND", "GND1.1", None),
            ("U1.D7", "R1.1", Some("tx")),
            ("R1.2", "U2.D2", Some("rx")),
            ("U2.D13", "R2.1", Some("out")),
            ("R2.2", "GND1.1", None),
        ],
    );
    reg.call(
        &mut s,
        "mcu.flash",
        &json!({ "ref": "U2", "source": counter }),
    )
    .unwrap();
    reg.call(&mut s, "sim.run_tran", &json!({ "tstop": 2e-3 }))
        .unwrap();
    let tran = s.last_tran.as_ref().unwrap();
    let edges = |name: &str| -> Vec<f64> {
        let v = &tran.signals[name];
        tran.time
            .windows(2)
            .zip(v.windows(2))
            .filter(|(_, v)| (v[0] > 2.5) != (v[1] > 2.5))
            .map(|(t, _)| t[1])
            .collect()
    };
    let rises: Vec<f64> = edges("v(tx)").into_iter().step_by(2).collect();
    let toggles = edges("v(out)");
    assert!(rises.len() >= 18, "{}", rises.len());
    assert!(toggles.len() + 1 >= rises.len(), "{}", toggles.len());
    for t in &toggles {
        let r = rises.iter().rfind(|r| *r < t).unwrap();
        // Interrupt response from idle sleep: about ten cycles.
        assert!((0.3e-6..1.2e-6).contains(&(t - r)), "{r:e} {t:e}");
    }
}

#[test]
fn uno_programs_are_checked_stored_and_undone() {
    let reg = Registry::builtin();
    let mut s = uno_circuit(&reg, "", &[("resistor", "R1", Some("1k"))], &[]);
    let read = |s: &mut Session| {
        reg.call(s, "mcu.read_program", &json!({ "ref": "U1" }))
            .unwrap()
    };
    assert_eq!(read(&mut s)["format"], "none");
    // Errors name the line and store nothing.
    let e = reg
        .call(
            &mut s,
            "mcu.flash",
            &json!({ "ref": "U1", "source": "nop\nfoo r1" }),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains('2'), "{e}");
    assert_eq!(read(&mut s)["format"], "none");
    for bad in [
        json!({ "ref": "R1", "source": "nop" }),
        json!({ "ref": "U7", "source": "nop" }),
        json!({ "ref": "U1" }),
        json!({ "ref": "U1", "source": "nop", "hex": ":00000001FF" }),
        json!({ "ref": "U1", "source": "nop", "erase": true }),
        json!({ "ref": "U1", "hex": ":zz" }),
    ] {
        assert!(reg.call(&mut s, "mcu.flash", &bad).is_err(), "{bad}");
    }
    let hex = reg
        .call(&mut s, "mcu.assemble", &json!({ "source": "l: rjmp l" }))
        .unwrap()["hex"]
        .clone();
    reg.call(&mut s, "mcu.flash", &json!({ "ref": "U1", "hex": hex }))
        .unwrap();
    assert_eq!(read(&mut s)["text"], hex);
    // The program is part of the document.
    let text = s.doc.to_json().unwrap();
    assert_eq!(cc_doc::Document::from_json(&text).unwrap(), s.doc);
    let moved = text.replace("\"arduino_uno\"", "\"opamp\"");
    assert!(cc_doc::Document::from_json(&moved).is_err());
    reg.call(&mut s, "edit.undo", &Value::Null).unwrap();
    assert_eq!(read(&mut s)["format"], "none");
    reg.call(&mut s, "edit.redo", &Value::Null).unwrap();
    reg.call(&mut s, "mcu.flash", &json!({ "ref": "U1", "erase": true }))
        .unwrap();
    assert_eq!(read(&mut s)["format"], "none");
}

#[test]
fn uno_faults_and_limits_are_reported() {
    let reg = Registry::builtin();
    // Runs off the end of the program after 62.5 ns.
    let mut s = uno_circuit(&reg, "nop", &[], &[]);
    let e = reg
        .call(&mut s, "sim.run_tran", &json!({ "tstop": 1e-3 }))
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("U1: ") && e.contains("empty flash"), "{e}");
    reg.call(&mut s, "sim.live_start", &Value::Null).unwrap();
    for _ in 0..2 {
        assert!(
            reg.call(&mut s, "sim.live_advance", &json!({ "dt": 1e-3 }))
                .is_err()
        );
    }
    let e = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 1e6, "tstep": 1e3 }),
        )
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("not yet supported"), "{e}");
    let path = json!({});
    let e = reg
        .call(&mut s, "document.export_spice", &path)
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("not yet supported"), "{e}");
    // Without a ground wire the board cannot be simulated.
    let mut s = Session::new();
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "arduino_uno", "ref": "U1" }),
    )
    .unwrap();
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "ground" }),
    )
    .unwrap();
    let e = reg
        .call(&mut s, "sim.run_op", &Value::Null)
        .unwrap_err()
        .to_string();
    assert!(e.contains("U1.GND"), "{e}");
}

/// Exercise 27 of the guide: the `uno_panel` example's voltages, PWM,
/// serial text, the button and a new program.
#[test]
fn the_uno_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(
        &mut s,
        "document.load_example",
        &json!({ "name": "uno_panel" }),
    )
    .unwrap();
    let out = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 0.01, "tstep": 1e-5, "max_points": 100_000 }),
        )
        .unwrap();
    assert_eq!(out["mcu"]["U1"]["serial"], "512\r\n");
    let t = floats(&out["time"]);
    let pwm = floats(&out["signals"]["v(pwm)"]);
    let edges = |up: bool| -> Vec<f64> {
        t.windows(2)
            .zip(pwm.windows(2))
            .filter(|(t, v)| t[0] > 1e-4 && ((v[0] < 2.5) == up) && ((v[1] >= 2.5) == up))
            .map(|(t, _)| t[1])
            .collect()
    };
    let (rise, fall) = (edges(true), edges(false));
    let period = rise[2] - rise[1];
    assert!((1.0 / period - 976.56).abs() < 0.5, "{period}");
    let duty = (fall[1] - rise[1]) / period;
    assert!((duty - 129.0 / 256.0).abs() < 1e-3, "{duty}");
    let mid = |name: &str| interp(&t, &floats(&out["signals"][name]), rise[1] + 0.2e-3);
    assert!((mid("v(pwm)") - 4.78).abs() < 0.01, "{}", mid("v(pwm)"));
    assert!(
        (mid("i(led3)") - 8.7e-3).abs() < 0.1e-3,
        "{}",
        mid("i(led3)")
    );

    // Live: D13 changes every 0.5 s; the button lights LED2.
    reg.call(&mut s, "sim.live_start", &json!({})).unwrap();
    let advance = |s: &mut Session, n: usize| {
        let mut last = Value::Null;
        for _ in 0..n {
            last = reg
                .call(s, "sim.live_advance", &json!({ "dt": 0.05 }))
                .unwrap();
        }
        last
    };
    let level = |out: &Value, r: &str| indicator(out, r)["level"].as_f64().unwrap();
    let at = advance(&mut s, 5);
    assert!(level(&at, "U1") < 1e-6 && level(&at, "LED1") < 1e-3);
    assert!(level(&at, "LED2") < 1e-3);
    let press = |s: &mut Session, on: u8| {
        reg.call(s, "schematic.toggle", &json!({ "ref": "S1", "state": on }))
            .unwrap();
    };
    press(&mut s, 1);
    let at = advance(&mut s, 10);
    assert!((level(&at, "U1") - 1.0).abs() < 1e-6, "{at}");
    assert!((0.42..0.45).contains(&level(&at, "LED1")), "{at}");
    assert!((0.42..0.45).contains(&level(&at, "LED2")), "{at}");
    press(&mut s, 0);
    let at = advance(&mut s, 1);
    assert!(level(&at, "LED2") < 1e-3, "{at}");
    // At 1 s the sine on A0 peaks at 4.9 V: nearly full brightness.
    let at = advance(&mut s, 4);
    let bright = level(&at, "LED3");
    assert!((0.40..0.44).contains(&bright), "{bright}");

    // A new program: the run starts again and only D13 blinks.
    let out = reg
        .call(
            &mut s,
            "mcu.flash",
            &json!({ "ref": "U1", "source": crate::BLINK_ASM }),
        )
        .unwrap();
    assert_eq!(out["words"], 14);
    let at = advance(&mut s, 1);
    assert_eq!(at["restarted"], true);
    assert!((level(&at, "U1") - 1.0).abs() < 0.01, "{at}");
}
