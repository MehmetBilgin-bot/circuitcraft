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
