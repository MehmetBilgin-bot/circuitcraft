//! Measurement scripts over commands (D59).

use crate::{Registry, Session};
use cc_doc::MAX_MEASURE_SCRIPT;
use serde_json::{Value, json};

fn example(name: &str) -> (Registry, Session) {
    let reg = Registry::builtin();
    let mut s = Session::new();
    reg.call(&mut s, "document.load_example", &json!({ "name": name }))
        .unwrap();
    (reg, s)
}

fn call(reg: &Registry, s: &mut Session, id: &str, p: &Value) -> Value {
    reg.call(s, id, p)
        .unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn measure(reg: &Registry, s: &mut Session, script: &str) -> Value {
    call(reg, s, "sim.measure", &json!({ "script": script }))
}

fn refused(reg: &Registry, s: &mut Session, id: &str, p: &Value) -> String {
    reg.call(s, id, p).unwrap_err().to_string()
}

fn result<'a>(out: &'a Value, name: &str) -> &'a Value {
    let all = out["results"].as_array().unwrap();
    all.iter()
        .find(|r| r["name"] == name)
        .unwrap_or_else(|| panic!("no {name}: {out}"))
}

fn value(out: &Value, name: &str) -> f64 {
    let r = result(out, name);
    r["value"].as_f64().unwrap_or_else(|| panic!("{r}"))
}

/// `|a / b − 1| ≤ tol`.
fn near(a: f64, b: f64, tol: f64) -> bool {
    (a / b - 1.0).abs() <= tol
}

/// `name value` lines of an ngspice golden.
fn golden(text: &str) -> impl Iterator<Item = (&str, f64)> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(' '))
        .map(|(n, v)| (n, v.parse().unwrap()))
}

/// Exercise 42 of the guide: `filter_spec`.
#[test]
fn the_data_sheet_exercise_matches_the_guide_and_ngspice() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let name = json!({ "name": "filter_spec" });
    let ex = call(&reg, &mut s, "document.load_example", &name);
    assert_eq!(ex["suggested_analysis"]["command"], "sim.measure");
    let out = call(&reg, &mut s, "sim.measure", &json!({}));
    assert_eq!(out["passed"], false);
    assert_eq!(out["failed"], json!(["overshoot"]));
    let step = include_str!("../../spice-core/tests/golden/meas_filter_step_parts.ngspice.txt");
    let ac = include_str!("../../spice-core/tests/golden/meas_filter_corner_parts.ngspice.txt");
    for (n, want) in golden(step).chain(golden(ac)) {
        // The example's .ac has 50 points per decade, the golden 2000.
        // Its settling level is 1 % above the measured final value.
        let tol = if n == "corner" { 1e-3 } else { 2e-4 };
        assert!(near(value(&out, n), want, tol), "{n}: {out}");
    }
    assert_eq!(result(&out, "corner")["unit"], "Hz");
    assert_eq!(result(&out, "rise")["unit"], "s");
    assert_eq!(result(&out, "stopband")["unit"], "dB");
    // Both analyses stay for the plots.
    assert!(s.last_tran.is_some() && s.last_ac.is_some());
    assert_eq!(s.last_measure.as_ref().map(Vec::len), Some(8));

    // Question 1: C1 = 20 nF, a Butterworth filter, meets every limit.
    let set = json!({ "ref": "C1", "value": "20n" });
    call(&reg, &mut s, "schematic.set_value", &set);
    assert!(s.last_measure.is_none(), "results of the old circuit");
    let out = call(&reg, &mut s, "sim.measure", &json!({}));
    assert_eq!(out["passed"], true, "{out}");
    assert!(near(value(&out, "overshoot"), 4.33, 5e-3), "{out}");
    assert!(near(value(&out, "corner"), 1125.0, 2e-3), "{out}");

    // Question 2: the sweep of C1 with the overshoot and the corner.
    let step = json!({ "ref": "C1", "values": [15e-9, 18e-9, 20e-9, 22e-9, 27e-9],
        "analysis": "sim.measure", "signals": ["overshoot", "corner"] });
    let sweep = call(&reg, &mut s, "sim.step", &step);
    assert_eq!(sweep["units"], json!({ "overshoot": "", "corner": "Hz" }));
    let over: Vec<f64> = sweep["signals"]["overshoot"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    for (got, want) in over.iter().zip([1.18, 2.99, 4.33, 5.69, 9.00]) {
        assert!((got - want).abs() < 0.02, "{over:?}");
    }
    // Question 3: how many filters off the line pass.
    let mc = json!({ "analysis": "sim.measure", "signals": ["overshoot", "corner"], "runs": 20 });
    let mc = call(&reg, &mut s, "sim.monte_carlo", &mc);
    let (over, corner) = (&mc["measures"][0], &mc["measures"][1]);
    assert_eq!(over["count"], 20);
    // The nominal filter passes, but 3 of these 20 do not: the guide
    // finds 82.5 % in 200 runs.
    assert_eq!(
        (&over["yield"], &corner["yield"]),
        (&json!(0.85), &json!(1.0))
    );
    assert_eq!(over["sensitivity"][0]["name"], "C1");
    assert_eq!(
        (&mc["yield"], &corner["unit"]),
        (&json!(0.85), &json!("Hz"))
    );
}

#[test]
fn the_script_belongs_to_the_document() {
    let (reg, mut s) = example("rc_lowpass");
    let e = refused(&reg, &mut s, "sim.measure", &json!({}));
    assert!(e.contains("nothing to measure"), "{e}");
    let script = ".tran 10u 5m\n.meas tran tau TRIG AT=0 TARG v(out) VAL='5*(1-exp(-1))' RISE=1\n";
    let set = json!({ "script": script });
    let out = call(&reg, &mut s, "sim.set_measure_script", &set);
    assert_eq!(out, json!({ "measures": ["tau"], "analyses": 1 }));
    let out = call(&reg, &mut s, "sim.measure", &json!({}));
    assert!(near(value(&out, "tau"), 1e-3, 2e-3), "{out}");
    // It travels with the design, in files and links.
    let text = s.doc.to_json().unwrap();
    assert_eq!(
        cc_doc::Document::from_json(&text).unwrap().measure_script,
        script
    );
    let link = call(&reg, &mut s, "document.share_link", &json!({}));
    let mut other = Session::new();
    call(
        &reg,
        &mut other,
        "document.open_link",
        &json!({ "link": link["url"].as_str().or(link["link"].as_str()).unwrap() }),
    );
    assert_eq!(other.doc.measure_script, script);
    // Undone and redone; keeping a script leaves the curves alone.
    assert!(s.last_tran.is_some());
    let empty = json!({ "script": " \n" });
    call(&reg, &mut s, "sim.set_measure_script", &empty);
    assert_eq!(s.doc.measure_script, "");
    call(&reg, &mut s, "edit.undo", &json!({}));
    assert_eq!(s.doc.measure_script, script);
    // A script with an error is not kept, and the error has its line.
    let bad = json!({ "script": ".tran 1u 1m\n.meas tran x MAXX v(out)" });
    let e = refused(&reg, &mut s, "sim.set_measure_script", &bad);
    assert!(e.contains("script line 2"), "{e}");
    assert_eq!(s.doc.measure_script, script);
}

#[test]
fn a_script_may_run_a_kind_twice_or_use_what_is_there() {
    let (reg, mut s) = example("rc_lowpass");
    // Each statement reads the card above it.
    let out = measure(
        &reg,
        &mut s,
        ".tran 1u 1m\n.meas tran first MAX v(out)\n.tran 5u 5m\n.meas tran second MAX v(out)\n\
         .meas growth PARAM='second/first' LOW=1.5\n.op\n.meas op idle FIND v(out)\n",
    );
    let (one, five) = (1.0 - (-1.0_f64).exp(), 1.0 - (-5.0_f64).exp());
    assert!(near(value(&out, "first"), 5.0 * one, 1e-4), "{out}");
    assert!(near(value(&out, "second"), 5.0 * five, 1e-4), "{out}");
    assert!(near(value(&out, "growth"), five / one, 1e-4), "{out}");
    assert_eq!(out["passed"], true, "{out}");
    // The later run is the one the plots show, and the one a script
    // without analysis cards measures.
    assert_eq!(s.last_tran.as_ref().unwrap().time.last(), Some(&5e-3));
    let again = measure(&reg, &mut s, ".meas tran top MAX v(out)");
    assert_eq!(value(&again, "top"), value(&out, "second"));
    // There is no AC result yet: an error of that line, not of the rest.
    let out = measure(
        &reg,
        &mut s,
        ".meas ac gain MAX vdb(out)\n.meas tran top MAX v(out)",
    );
    assert_eq!(out["passed"], false);
    assert_eq!(out["failed"], json!(["gain"]));
    let e = result(&out, "gain")["error"].as_str().unwrap().to_owned();
    assert!(e.contains(".ac"), "{e}");
    assert!(value(&out, "top") > 4.9);
    // Changing the circuit takes its results away.
    let set = json!({ "ref": "R1", "value": "2k" });
    call(&reg, &mut s, "schematic.set_value", &set);
    let out = measure(&reg, &mut s, ".meas tran top MAX v(out)");
    assert_eq!(out["failed"], json!(["top"]));
}

#[test]
fn every_analysis_can_be_measured() {
    let (reg, mut s) = example("class_ab_stage");
    let out = measure(
        &reg,
        &mut s,
        ".four 1k v(b) v(ab)\n.meas four b FIND thd(v(b)) HIGH=30\n.meas four ab FIND thd(v(ab)) HIGH=1\n\
         .meas better PARAM='b/ab' LOW=50\n",
    );
    assert_eq!(out["passed"], true, "{out}");
    assert!(near(value(&out, "b"), 22.0, 2e-3), "{out}");
    let (reg, mut s) = example("noise_preamp");
    let out = measure(
        &reg,
        &mut s,
        ".noise v(out) V1 dec 20 1 1meg\n.meas noise total FIND onoise_total\n\
         .meas noise floor FIND inoise AT=1k\n",
    );
    assert!(value(&out, "total") > 0.0 && value(&out, "floor") > 0.0);
    let (reg, mut s) = example("diode_iv");
    let out = measure(
        &reg,
        &mut s,
        ".dc V1 0 5 0.01\n.meas dc knee FIND v(d) WHEN i(d1)=10m\n",
    );
    assert!(out["results"].is_array(), "{out}");
}

/// Monte Carlo of the distortion, through `.four` in a script.
#[test]
fn distortion_has_a_yield() {
    let (reg, mut s) = example("class_ab_stage");
    let script = ".four 1k v(b)\n.meas four b FIND thd(v(b)) HIGH=22\n";
    let p = json!({ "analysis": "sim.measure", "params": { "script": script },
        "signals": ["b"], "runs": 6, "tolerance": { "resistor": 10 } });
    let out = call(&reg, &mut s, "sim.monte_carlo", &p);
    let b = &out["measures"][0];
    assert_eq!((&b["count"], &b["what"]), (&json!(6), &json!("value")));
    assert!(b["sigma"].as_f64().unwrap() > 0.0, "{b}");
    assert!(b["yield"].is_number(), "{b}");
}

#[test]
fn sweeps_of_measurements_have_gaps_where_there_is_no_value() {
    let (reg, mut s) = example("rc_lowpass");
    let script = ".tran 10u 2m\n.meas tran t90 WHEN v(out)=4.5 RISE=1\n";
    let step = |s: &mut Session, more: Value| {
        let mut p = json!({ "ref": "R1", "values": [500, 1000], "analysis": "sim.measure",
            "params": { "script": script }, "signals": ["t90"] });
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        reg.call(s, "sim.step", &p)
    };
    // 2.3 time constants: 1.15 ms, and 2.3 ms, after the end.
    let out = step(&mut s, json!({})).unwrap();
    let t90 = &out["signals"]["t90"];
    assert!(near(t90[0].as_f64().unwrap(), 1.151e-3, 2e-3), "{t90}");
    assert!(t90[1].is_null(), "{t90}");
    let e = step(&mut s, json!({ "signals": ["nope"] })).unwrap_err();
    assert!(e.to_string().contains("t90"), "{e}");
    let hot = json!({ "ref": "temp", "values": [0, 50], "params": { "script": format!(".temp 50\n{script}") } });
    let e = step(&mut s, hot).unwrap_err().to_string();
    assert!(e.contains(".temp"), "{e}");
    // The sweep and the yield run on copies.
    assert!(s.doc.measure_script.is_empty());
}

#[test]
fn hostile_scripts_are_errors() {
    let (reg, mut s) = example("rc_lowpass");
    let long = "*".repeat(MAX_MEASURE_SCRIPT + 1);
    for script in [
        "",
        "* nothing",
        ".tran 1u 1m",
        ".meas",
        ".meas tran",
        ".meas tran x",
        ".tran 0 0\n.meas tran x MAX v(out)",
        ".tran 1u 1e99\n.meas tran x MAX v(out)",
        ".tran 1p 1\n.meas tran x MAX v(out)",
        ".dc Vnope 0 1 0.1\n.meas dc x MAX v(out)",
        ".ac dec 100000 1 1g\n.meas ac x MAX v(out)",
        ".include /etc/passwd\n.meas tran x MAX v(out)",
        "R1 a 0 1k\n.meas tran x MAX v(out)",
        ".meas tran x PARAM='((((((((((1'",
        &long,
    ] {
        let p = json!({ "script": script });
        assert!(reg.call(&mut s, "sim.measure", &p).is_err(), "{script:.60}");
    }
    for p in [
        json!({ "script": 5 }),
        json!({ "script": ".meas x PARAM=1", "temp": -300 }),
        json!({ "scripts": "" }),
    ] {
        assert!(reg.call(&mut s, "sim.measure", &p).is_err(), "{p}");
    }
    // An unknown net is an error of its line.
    let out = measure(
        &reg,
        &mut s,
        ".tran 10u 1m\n.meas tran x MAX v(nope)\n.meas tran y MAX v(out)",
    );
    assert_eq!(out["failed"], json!(["x"]));
    let e = result(&out, "x")["error"].as_str().unwrap().to_owned();
    assert!(e.contains("nope"), "{e}");
    // A document with a broken script opens; only running it fails.
    s.doc.measure_script = "???".into();
    let text = s.doc.to_json().unwrap();
    s.doc = cc_doc::Document::from_json(&text).unwrap();
    refused(&reg, &mut s, "sim.measure", &json!({}));
}

#[test]
fn a_deck_with_meas_keeps_its_script() {
    let (reg, mut s) = (Registry::builtin(), Session::new());
    let deck = "renamed\n.param top=5\nVin in.1 0 PULSE(0 {top} 0 1n 1n 1 2)\nR5 in.1 out 1k\n\
                C7 out 0 1u\n.temp 40\n.tran 10u 5m\n\
                .meas tran tau TRIG v(in.1) VAL='top/2' RISE=1 TARG v(out) VAL='top*(1-exp(-1))' RISE=1\n\
                .meas tran peak_i MIN i(Vin)\n.meas tran power MAX par('-v(in.1)*i(vin)')\n.end\n";
    let out = call(
        &reg,
        &mut s,
        "document.import_spice",
        &json!({ "netlist": deck }),
    );
    assert_eq!(
        out["suggested_analysis"],
        json!({ "command": "sim.measure", "params": {} })
    );
    assert!(
        s.doc.measure_script.starts_with(".temp"),
        "{}",
        s.doc.measure_script
    );
    let out = call(&reg, &mut s, "sim.measure", &json!({}));
    assert_eq!(out["passed"], true, "{out}\n{}", s.doc.measure_script);
    assert!(near(value(&out, "tau"), 1e-3, 2e-3), "{out}");
    assert!(near(value(&out, "peak_i"), -5e-3, 1e-2), "{out}");
    assert!(near(value(&out, "power"), 25e-3, 1e-2), "{out}");
    assert_eq!(result(&out, "power")["unit"], "W");
}

#[test]
fn a_board_with_a_program_can_be_measured() {
    let (reg, mut s) = example("uno_bus_dac");
    let out = measure(
        &reg,
        &mut s,
        ".tran 2u 5m\n.meas tran top MAX v(out)\n.meas tran steps PP v(d7) LOW=4\n",
    );
    assert_eq!(out["passed"], true, "{out}");
    assert!(value(&out, "top") > 1.0, "{out}");
}
