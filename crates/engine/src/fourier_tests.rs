//! Distortion analysis over commands (D58).

use crate::{Registry, Session};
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

fn thd(out: &Value, signal: &str) -> f64 {
    out["signals"][signal]["thd"].as_f64().unwrap()
}

fn peak(out: &Value, signal: &str, order: usize) -> f64 {
    out["signals"][signal]["harmonics"][order - 1]["magnitude"]
        .as_f64()
        .unwrap()
}

/// `|a / b − 1| ≤ tol`.
fn near(a: f64, b: f64, tol: f64) -> bool {
    (a / b - 1.0).abs() <= tol
}

/// Exercise 41 of the guide: `class_ab_stage`.
#[test]
fn the_crossover_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let ex = call(
        &reg,
        &mut s,
        "document.load_example",
        &json!({ "name": "class_ab_stage" }),
    );
    let suggested = &ex["suggested_analysis"];
    assert_eq!(suggested["command"], "sim.run_fourier");
    let out = call(&reg, &mut s, "sim.run_fourier", &suggested["params"]);
    assert_eq!(out["settled"], true);
    assert!(near(thd(&out, "v(b)"), 0.220, 2e-3));
    assert!(near(thd(&out, "v(ab)"), 0.00313, 2e-3));
    assert!(near(peak(&out, "v(b)", 1), 1.111, 1e-3));
    assert!(near(peak(&out, "v(b)", 3), 0.2252, 1e-3));
    assert!(near(peak(&out, "v(ab)", 1), 1.922, 1e-3));
    assert!(near(peak(&out, "v(ab)", 3), 5.78e-3, 1e-3));
    // A symmetric stage makes hardly any even harmonics.
    assert!(peak(&out, "v(b)", 2) < 1e-3 * peak(&out, "v(b)", 3));

    // Question 1: distortion against the amplitude, class B and AB.
    let mut step = json!({ "ref": "V1", "param": "amplitude", "values": [0.5, 1, 2, 5, 10],
                           "analysis": "sim.run_fourier", "signals": ["v(b)"] });
    let mut sweep = |signal: &str, expected: [f64; 5]| {
        step["signals"] = json!([signal]);
        let out = call(&reg, &mut s, "sim.step", &step);
        assert_eq!(out["settled"], true);
        assert_eq!(out["steps"][0]["label"], "V1.amplitude=500m");
        let got = out["signals"][format!("thd({signal})")].as_array().unwrap();
        for (g, e) in got.iter().zip(expected) {
            assert!(near(g.as_f64().unwrap(), e, 5e-3), "{signal}: {got:?}");
        }
    };
    sweep("v(b)", [101.0, 49.1, 22.0, 8.56, 4.21]);
    // Question 2: at 10 V the bias resistors no longer feed the bases.
    sweep("v(ab)", [0.0985, 0.219, 0.313, 0.276, 9.52]);
    // The sweep worked on copies.
    let again = call(&reg, &mut s, "sim.run_fourier", &suggested["params"]);
    assert_eq!(again, out);

    // Question 3: more and less bias current.
    for (ohms, expected) in [("47k", 0.0155), ("1k", 1.11e-4)] {
        for r in ["R1", "R2"] {
            call(
                &reg,
                &mut s,
                "schematic.set_value",
                &json!({ "ref": r, "value": ohms }),
            );
        }
        let out = call(
            &reg,
            &mut s,
            "sim.run_fourier",
            &json!({ "signals": ["ab"] }),
        );
        assert!(near(thd(&out, "v(ab)"), expected, 5e-3), "{ohms}: {out}");
    }
}

#[test]
fn signals_and_frequency_have_sensible_defaults() {
    let (reg, mut s) = example("ce_amplifier");
    // The frequency comes from V1; a bare net means its voltage.
    let out = call(
        &reg,
        &mut s,
        "sim.run_fourier",
        &json!({ "signals": ["c", " V( C , E ) ", "I(RC)", "v(c)"], "harmonics": 3 }),
    );
    assert!(near(out["freq"].as_f64().unwrap(), 1e3, 1e-12));
    let names: Vec<&String> = out["signals"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["i(rc)", "v(c)", "v(c,e)"]);
    let one = &out["signals"]["v(c)"];
    assert_eq!(one["harmonics"].as_array().unwrap().len(), 3);
    assert_eq!(one["harmonics"][0]["relative"], 1.0);
    // The coupling capacitor charges for many periods; the analysis waits.
    assert_eq!(out["settled"], true);
    assert!(
        near(one["dc"].as_f64().unwrap(), 5.528, 1e-3),
        "{}",
        one["dc"]
    );
    assert!(near(peak(&out, "v(c)", 1), 0.9156, 1e-3));
    assert!(
        near(thd(&out, "v(c)"), 6.17e-4, 5e-3),
        "{}",
        thd(&out, "v(c)")
    );
    // The collector current is the resistor's voltage over 4.7 kohm.
    assert!(near(thd(&out, "i(rc)"), thd(&out, "v(c)"), 1e-4));
    assert!(s.last_fourier.is_some());
    // An edit drops the result, as every other.
    call(
        &reg,
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "RC", "value": "3.3k" }),
    );
    assert!(s.last_fourier.is_none());
}

#[test]
fn a_chosen_period_is_the_one_analysed() {
    let (reg, mut s) = example("ce_amplifier");
    let run = |s: &mut Session, extra: Value| {
        let mut p = json!({ "signals": ["v(c)"] });
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        reg.call(s, "sim.run_fourier", &p)
    };
    let third = run(&mut s, json!({ "periods": 3 })).unwrap();
    assert_eq!(third["periods"], 3);
    let same = run(&mut s, json!({ "tstop": 0.003 })).unwrap();
    assert_eq!(third["signals"], same["signals"]);
    let later = run(&mut s, json!({ "tstop": 0.00325 })).unwrap();
    let phase = |v: &Value| {
        v["signals"]["v(c)"]["harmonics"][0]["phase_deg"]
            .as_f64()
            .unwrap()
    };
    let turned = (phase(&later) - phase(&third)).rem_euclid(360.0);
    assert!((turned - 90.0).abs() < 0.05, "{turned}");
    let first = run(&mut s, json!({ "periods": 1 })).unwrap();
    assert!(first["drift"].is_null() && first["settled"] == false);
    for bad in [
        json!({ "periods": 3, "tstop": 0.003 }),
        json!({ "tstop": 0.0005 }),
        json!({ "periods": 0 }),
        json!({ "periods": 10_001 }),
        json!({ "harmonics": 1 }),
        json!({ "harmonics": 101 }),
        json!({ "freq": 0 }),
        json!({ "freq": 1e300 }),
        json!({ "signals": [] }),
        json!({ "signals": ["v(nowhere)"] }),
        json!({ "signals": ["i(r99)"] }),
        json!({ "signals": ["("] }),
        json!({ "signals": ["v(c,b,e)"] }),
        json!({ "ic": { "c": "x" } }),
        json!({ "surprise": 1 }),
    ] {
        assert!(run(&mut s, bad.clone()).is_err(), "{bad}");
    }
    let e = run(&mut s, json!({ "signals": ["v(nowhere)"] })).unwrap_err();
    assert!(e.to_string().contains("v(c)"), "{e}");
}

#[test]
fn a_circuit_without_a_period_asks_for_the_frequency() {
    let (reg, mut s) = example("voltage_divider");
    let e = reg
        .call(&mut s, "sim.run_fourier", &json!({ "signals": ["out"] }))
        .unwrap_err()
        .to_string();
    assert!(e.contains("give freq"), "{e}");
    let net = s
        .doc
        .schematic
        .nets()
        .into_iter()
        .find(|n| n.name != "0")
        .unwrap();
    let out = call(
        &reg,
        &mut s,
        "sim.run_fourier",
        &json!({ "signals": [net.name], "freq": 50 }),
    );
    let (_, only) = out["signals"].as_object().unwrap().iter().next().unwrap();
    assert!(only["thd"].is_null() && only["harmonics"][1]["relative"].is_null());
}

#[test]
fn a_deck_with_four_suggests_it() {
    let (reg, mut s) = (Registry::builtin(), Session::new());
    let deck = "clipper\nVin in 0 SIN(0 2 1k)\nR1 in x.1 1k\nD1 x.1 0 DX\nR2 x.1 0 100k\n\
                .model DX D(IS=1e-14)\n.temp 50\n.options reltol=1e-6\n.tran 1u 4m\n\
                .four 1k v(x.1) v(in,x.1) i(vin)\n.end\n";
    let out = call(
        &reg,
        &mut s,
        "document.import_spice",
        &json!({ "netlist": deck }),
    );
    let suggested = &out["suggested_analysis"];
    assert_eq!(suggested["command"], "sim.run_fourier");
    let p = &suggested["params"];
    assert_eq!(
        (&p["temp"], &p["tstop"], &p["reltol"]),
        (&json!(50.0), &json!(4e-3), &json!(1e-6))
    );
    let got = call(&reg, &mut s, "sim.run_fourier", p);
    let signals = got["signals"].as_object().unwrap();
    assert_eq!(signals.len(), 3, "{signals:?}");
    // What the deck itself gives, whatever the schematic calls the nets.
    let n = cc_spice_core::netlist::parse(deck).unwrap();
    let Some(cc_spice_core::netlist::Directive::Fourier(f)) = n.analyses.last() else {
        panic!("{:?}", n.analyses);
    };
    let direct = cc_spice_core::run_fourier(&n.circuit, f, None).unwrap();
    for (name, own) in p["signals"].as_array().unwrap().iter().zip(&f.signals) {
        let (a, b) = (
            thd(&got, name.as_str().unwrap()),
            direct.spectra[own].thd.unwrap(),
        );
        assert!(near(a, b, 1e-6), "{name}: {a} {b}");
    }
}

#[test]
fn stepping_a_waveform_takes_only_its_fields() {
    let (reg, mut s) = example("class_ab_stage");
    let step = |s: &mut Session, r: &str, param: &str, values: Value| {
        reg.call(
            s,
            "sim.step",
            &json!({ "ref": r, "param": param, "values": values,
            "analysis": "sim.run_op", "signals": ["v(in)"] }),
        )
    };
    let out = step(&mut s, "V1", "offset", json!([-1, 0, 2.5])).unwrap();
    assert_eq!(out["signals"]["v(in)"], json!([-1.0, 0.0, 2.5]));
    let out = step(&mut s, "VP", "value", json!([5])).unwrap();
    assert_eq!(out["steps"][0]["label"], "VP.value=5");
    for (r, param) in [
        ("V1", "v2"),
        ("V1", "type"),
        ("VP", "amplitude"),
        ("R1", "value"),
        ("V1", ""),
    ] {
        assert!(step(&mut s, r, param, json!([1])).is_err(), "{r}.{param}");
    }
    // The distortion follows the source's frequency.
    let out = call(
        &reg,
        &mut s,
        "sim.step",
        &json!({ "ref": "V1", "param": "freq",
        "values": [100, 10000], "analysis": "sim.run_fourier", "signals": ["v(ab)"] }),
    );
    for v in out["signals"]["thd(v(ab))"].as_array().unwrap() {
        assert!(near(v.as_f64().unwrap(), 0.3127, 5e-3), "{v}");
    }
    assert!(near(
        out["fundamental"]["v(ab)"][0].as_f64().unwrap(),
        1.922,
        1e-3
    ));
}

#[test]
fn the_pwm_of_a_board_has_the_harmonics_of_a_pulse() {
    // D6 runs at 16 MHz / 64 / 256; the voltage on A0 sets the duty.
    let (reg, mut s) = example("uno_panel");
    call(
        &reg,
        &mut s,
        "schematic.set_value",
        &json!({ "ref": "V1", "source": { "type": "dc", "value": 1.5 } }),
    );
    let out = call(
        &reg,
        &mut s,
        "sim.run_fourier",
        &json!({ "signals": ["v(pwm)"], "freq": 976.5625, "max_periods": 20 }),
    );
    assert_eq!(out["settled"], true, "{out}");
    let wave = &s.last_fourier.as_ref().unwrap().wave.signals["v(pwm)"];
    let high = wave.iter().copied().fold(0.0, f64::max);
    let duty = out["signals"]["v(pwm)"]["dc"].as_f64().unwrap() / high;
    assert!((duty - 0.3).abs() < 0.01, "{duty}");
    for k in 1..=9 {
        let angle = std::f64::consts::PI * k as f64;
        let ideal = 2.0 * high / angle * (angle * duty).sin().abs();
        let got = peak(&out, "v(pwm)", k);
        assert!((got - ideal).abs() < 2e-3 * high, "{k}: {got} {ideal}");
    }
    // A program runs for a limited time only.
    let long = json!({ "signals": ["v(pwm)"], "freq": 0.1, "periods": 50 });
    assert!(reg.call(&mut s, "sim.run_fourier", &long).is_err());
}
