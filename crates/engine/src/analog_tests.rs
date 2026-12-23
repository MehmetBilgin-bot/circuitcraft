//! The op-amp with supply pins, noise and Monte Carlo over commands (D47).

use crate::{Registry, Session};
use serde_json::{Value, json};
use std::f64::consts::TAU;

/// One part: kind, reference, value, parameters.
type Part<'a> = (&'a str, &'a str, &'a str, Value);

/// A schematic from parts and nets (`"out": "U1.3 R1.1"`); the net `0` is
/// ground.
fn design(parts: &[Part<'_>], nets: &[(&str, &str)]) -> (Registry, Session) {
    let reg = Registry::builtin();
    let mut s = Session::new();
    for (kind, r, value, params) in parts {
        let p = json!({ "kind": kind, "ref": r, "value": value, "params": params });
        reg.call(&mut s, "schematic.add_component", &p)
            .unwrap_or_else(|e| panic!("{r}: {e}"));
    }
    reg.call(
        &mut s,
        "schematic.add_component",
        &json!({ "kind": "ground", "ref": "GND1" }),
    )
    .unwrap();
    for (net, pins) in nets {
        let pins: Vec<&str> = pins.split(' ').collect();
        let first = if *net == "0" { "GND1.1" } else { pins[0] };
        for pin in pins.iter().filter(|p| **p != first) {
            let mut p = json!({ "a": first, "b": pin });
            if *net != "0" {
                p["net"] = json!(net);
            }
            reg.call(&mut s, "schematic.connect", &p)
                .unwrap_or_else(|e| panic!("{net} {pin}: {e}"));
        }
    }
    (reg, s)
}

/// An amplifier: op-amp `kind` on ±12 V, `vin` through `rs` into the
/// non-inverting input, feedback `rf` over `rg`, load `rl`.
fn stage(kind: &str, params: Value, vin: &str, [rs, rf, rg, rl]: [&str; 4]) -> (Registry, Session) {
    design(
        &[
            ("voltage_source", "VP", "12", json!({})),
            ("voltage_source", "VN", "12", json!({})),
            ("voltage_source", "V1", vin, json!({ "ac_mag": 1.0 })),
            ("resistor", "RS", rs, json!({})),
            ("resistor", "RF", rf, json!({})),
            ("resistor", "RG", rg, json!({})),
            ("resistor", "RL", rl, json!({})),
            ("opamp_real", "U1", kind, params),
        ],
        &[
            ("vp", "VP.1 U1.V+"),
            ("vn", "VN.2 U1.V-"),
            ("in", "V1.1 RS.1"),
            ("plus", "RS.2 U1.1"),
            ("fb", "RF.1 RG.1 U1.2"),
            ("out", "U1.3 RF.2 RL.1"),
            ("0", "VP.2 VN.1 V1.2 RG.2 RL.2"),
        ],
    )
}

fn op(reg: &Registry, s: &mut Session) -> Value {
    reg.call(s, "sim.run_op", &json!({})).unwrap()
}

fn volt(op: &Value, net: &str) -> f64 {
    op["node_voltages"][net].as_f64().unwrap()
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

#[test]
fn gain_bandwidth_follows_the_type() {
    for (kind, gbw) in [("LM741", 1e6), ("TL072", 3e6), ("NE5532", 10e6)] {
        let (reg, mut s) = stage(kind, json!({}), "0", ["1", "10k", "1k", "10k"]);
        let out = reg
            .call(
                &mut s,
                "sim.monte_carlo",
                &json!({
                    "analysis": "sim.run_ac", "signals": ["v(out)"], "runs": 2,
                    "params": { "sweep": "dec", "points": 100, "fstart": 10, "fstop": 1e8 },
                    "vary": [{ "ref": "RL", "tol": 1 }]
                }),
            )
            .unwrap();
        let m = out["measures"].as_array().unwrap();
        let (peak, corner) = (&m[0]["nominal"], &m[1]["nominal"]);
        let want = 20.0 * 11f64.log10();
        assert!(
            (peak.as_f64().unwrap() - want).abs() < 0.01,
            "{kind} {peak}"
        );
        let corner = corner.as_f64().unwrap();
        // The 75 ohm output resistance costs 1.4 % of loop gain.
        assert!(
            (corner / (gbw / 11.0) - 1.0).abs() < 0.02,
            "{kind}: {corner}"
        );
    }
}

#[test]
fn output_swing_current_limit_and_supply_current() {
    // 12 V supplies, 1 V headroom each way; gain 11 of 2 V would be 22 V.
    for (vin, want) in [("2", 11.0), ("-2", -11.0), ("0.5", 5.5)] {
        let (reg, mut s) = stage("LM741", json!({}), vin, ["1", "100k", "10k", "100k"]);
        let v = volt(&op(&reg, &mut s), "out");
        assert!((v - want).abs() < 0.05, "{vin}: {v}");
    }
    // Shorted through 1 ohm: the 25 mA limit, delivered by VP alone.
    let (reg, mut s) = stage("LM741", json!({}), "1", ["1", "100k", "10k", "1"]);
    let o = op(&reg, &mut s);
    let i = volt(&o, "out") / 1.0;
    assert!((0.022..0.0251).contains(&i), "{i}");
    let from = |v: &str| -o["branch_currents"][v].as_f64().unwrap();
    assert!((from("vp") - i - 1.7e-3).abs() < 0.1e-3, "{}", from("vp"));
    assert!((from("vn") - 1.7e-3).abs() < 0.1e-3, "{}", from("vn"));
    // At rest both supplies carry the quiescent current of the type.
    for (kind, iq) in [("LM741", 1.7e-3), ("NE5532", 4e-3), ("LM358", 350e-6)] {
        let (reg, mut s) = stage(kind, json!({}), "0", ["1", "100k", "10k", "100k"]);
        let o = op(&reg, &mut s);
        let i = -o["branch_currents"]["vp"].as_f64().unwrap();
        assert!((i / iq - 1.0).abs() < 0.02, "{kind}: {i}");
    }
}

#[test]
fn offset_and_bias_current_appear_at_the_output() {
    let (reg, mut s) = stage(
        "LM741",
        json!({ "vos": 1e-3, "ib": 0.0 }),
        "0",
        ["1", "100k", "1k", "10k"],
    );
    let v = volt(&op(&reg, &mut s), "out");
    assert!((v - 0.101).abs() < 1e-4, "{v}");
    // Bias current into the inputs: -ib RS at the plus input times the
    // gain 101, plus ib RF at the minus input.
    let (reg, mut s) = stage("LM741", json!({}), "0", ["10k", "100k", "1k", "10k"]);
    let v = volt(&op(&reg, &mut s), "out");
    let want = -80e-9 * 10e3 * 101.0 + 80e-9 * 100e3;
    assert!((v - want).abs() < 0.01 * want.abs(), "{v} vs {want}");
}

#[test]
fn a_single_supply_lm358_reaches_ground_but_an_lm741_does_not() {
    let follower = |kind: &str| {
        let (reg, mut s) = design(
            &[
                ("voltage_source", "VP", "5", json!({})),
                ("voltage_source", "V1", "0", json!({})),
                ("resistor", "RL", "10k", json!({})),
                ("opamp_real", "U1", kind, json!({})),
            ],
            &[
                ("vp", "VP.1 U1.V+"),
                ("in", "V1.1 U1.1"),
                ("out", "U1.3 U1.2 RL.1"),
                ("0", "VP.2 V1.2 RL.2 U1.V-"),
            ],
        );
        volt(&op(&reg, &mut s), "out")
    };
    assert!(follower("LM358") < 0.01, "{}", follower("LM358"));
    assert!(
        (0.9..1.1).contains(&follower("LM741")),
        "{}",
        follower("LM741")
    );
}

/// Schmitt trigger: positive feedback of half the output, input swept up
/// and down.
#[test]
fn positive_feedback_gives_two_thresholds_and_an_oscillator() {
    let parts = |v1: &str| {
        [
            ("voltage_source", "VP", "12", json!({})),
            ("voltage_source", "VN", "12", json!({})),
            ("resistor", "R1", "10k", json!({})),
            ("resistor", "R2", "10k", json!({})),
            ("opamp_real", "U1", "TL072", json!({})),
        ]
        .into_iter()
        .chain((!v1.is_empty()).then(|| ("voltage_source", "V1", "0", json!({}))))
        .collect::<Vec<_>>()
    };
    let nets = [
        ("vp", "VP.1 U1.V+"),
        ("vn", "VN.2 U1.V-"),
        ("plus", "R1.2 R2.1 U1.1"),
    ];
    let p = parts("V1");
    let mut n = nets.to_vec();
    n.extend([
        ("in", "V1.1 U1.2"),
        ("out", "U1.3 R1.1"),
        ("0", "VP.2 VN.1 V1.2 R2.2"),
    ]);
    let (reg, mut s) = design(&p, &n);
    let v = volt(&op(&reg, &mut s), "out");
    assert!(v.is_finite());
    let mut flips = Vec::new();
    for (from, to) in [(-8.0, 8.0), (8.0, -8.0)] {
        let r = reg
            .call(
                &mut s,
                "sim.run_dc",
                &json!({ "source": "V1", "start": from, "stop": to,
                         "step": 0.05 * f64::signum(to - from) }),
            )
            .unwrap();
        let (x, y) = (floats(&r["sweep"]), floats(&r["signals"]["v(out)"]));
        let at = y.windows(2).position(|w| w[0] * w[1] < 0.0).unwrap();
        flips.push(x[at]);
    }
    // Half of the 10.5 V swing (75 ohm against 20k costs a little).
    assert!((flips[0] - 5.2).abs() < 0.15, "{flips:?}");
    assert!((flips[1] + 5.2).abs() < 0.15, "{flips:?}");

    // The same trigger with an RC on its input oscillates with the period
    // 2 RC ln 3.
    let mut p = parts("");
    p.push(("resistor", "R3", "10k", json!({})));
    p.push(("capacitor", "C1", "100n", json!({ "ic": 0.1 })));
    let mut n = nets.to_vec();
    n.extend([
        ("c", "C1.1 R3.1 U1.2"),
        ("out", "U1.3 R1.1 R3.2"),
        ("0", "VP.2 VN.1 C1.2 R2.2"),
    ]);
    let (reg, mut s) = design(&p, &n);
    let r = reg
        .call(
            &mut s,
            "sim.run_tran",
            &json!({ "tstop": 0.02, "tstep": 5e-6, "uic": true, "max_points": 100_000 }),
        )
        .unwrap();
    let (t, y) = (floats(&r["time"]), floats(&r["signals"]["v(out)"]));
    let rises: Vec<f64> = y
        .windows(2)
        .zip(&t)
        .filter(|(w, _)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(_, t)| *t)
        .collect();
    let period = rises[rises.len() - 1] - rises[rises.len() - 2];
    let want = 2.0 * 1e-3 * 3f64.ln();
    assert!((period / want - 1.0).abs() < 0.01, "{period} vs {want}");
}

#[test]
fn hostile_opamp_parameters_are_errors() {
    for (name, v) in [("gbw", 0.0), ("isc", -1.0), ("en", -1e-9), ("rout", 0.0)] {
        let reg = Registry::builtin();
        let mut s = Session::new();
        let add = json!({ "kind": "opamp_real", "ref": "U1", "params": { name: v } });
        if reg.call(&mut s, "schematic.add_component", &add).is_ok() {
            let (reg, mut s) = stage("LM741", json!({ name: v }), "0", ["1", "1k", "1k", "1k"]);
            assert!(
                reg.call(&mut s, "sim.run_op", &json!({})).is_err(),
                "{name}"
            );
        }
    }
    // Supplies that are missing, reversed or zero must not crash.
    let (reg, mut s) = stage("LM741", json!({}), "1", ["1", "1k", "1k", "1k"]);
    for v in ["0", "-12", "0.1"] {
        let set = json!({ "ref": "VP", "value": v });
        reg.call(&mut s, "schematic.set_value", &set).unwrap();
        let _ = reg.call(&mut s, "sim.run_op", &json!({}));
    }
    reg.call(
        &mut s,
        "schematic.remove_component",
        &json!({ "ref": "VP" }),
    )
    .unwrap();
    assert!(reg.call(&mut s, "sim.run_op", &json!({})).is_err());
}

#[test]
fn a_dual_type_takes_the_first_amplifier_of_its_package() {
    let fp = cc_pcb_geom::footprint::by_name("DIP-8").unwrap();
    for (kind, out, plus) in [("LM741", "6", "7"), ("LM358", "1", "8"), ("OPA1", "6", "7")] {
        let (_, s) = stage(kind, json!({}), "0", ["1", "1k", "1k", "1k"]);
        let sch = &s.doc.schematic;
        let map = crate::pcb::pad_map(sch, &sch.components["U1"], &fp).unwrap();
        let pads: Vec<&str> = ["1", "2", "3", "V+", "V-"]
            .iter()
            .map(|p| map[*p].as_str())
            .collect();
        assert_eq!(pads, ["3", "2", out, plus, "4"], "{kind}");
    }
}

const K: f64 = 1.380_649e-23;

#[test]
fn opamp_noise_adds_up_from_its_densities() {
    // Follower-like stage, gain 101, RS 1k: en, in·RS, in·Rf||Rg, thermal.
    let (reg, mut s) = stage("NE5532", json!({}), "0", ["1k", "10k", "100", "10k"]);
    let run = |s: &mut Session, f: f64| {
        let out = reg
            .call(
                s,
                "sim.run_noise",
                &json!({ "output": "v(out)", "input": "V1", "points": 1,
                         "fstart": f, "fstop": f * 10.0 }),
            )
            .unwrap();
        out["inoise"][0].as_f64().unwrap()
    };
    let four_kt = 4.0 * K * 300.15;
    let par = 10e3 * 100.0 / 10.1e3;
    for f in [10.0, 1e3] {
        // `en` between the inputs also drives a current through `rin`.
        let en = 5e-9 * f64::sqrt(1.0 + 47.0 / f) * (1.0 + (1e3 + par) / 300e3);
        let i = 0.7e-12;
        let want = (en * en + i * i * (1e6 + par * par) + four_kt * (1e3 + par)).sqrt();
        let got = run(&mut s, f);
        assert!((got / want - 1.0).abs() < 2e-4, "{f}: {got} vs {want}");
    }
    // Noise analysis refuses what it cannot answer.
    for bad in [
        json!({ "output": "nowhere", "input": "V1", "fstart": 1, "fstop": 10 }),
        json!({ "output": "out", "input": "RS", "fstart": 1, "fstop": 10 }),
        json!({ "output": "out", "input": "V1", "fstart": 10, "fstop": 1 }),
        json!({ "output": "out", "input": "V1", "fstart": 1, "fstop": 1e9, "points": 1_000_000 }),
        json!({ "output": "out", "fstart": 1, "fstop": 10 }),
    ] {
        assert!(reg.call(&mut s, "sim.run_noise", &bad).is_err(), "{bad}");
    }
}

/// Exercise 30 of the guide: `noise_preamp`.
#[test]
fn the_noise_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let ex = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "noise_preamp" }),
        )
        .unwrap();
    let run = |s: &mut Session| {
        reg.call(s, "sim.run_noise", &ex["suggested_analysis"]["params"])
            .unwrap()
    };
    let out = run(&mut s);
    let (f, n) = (floats(&out["freq"]), floats(&out["inoise"]));
    let at = f
        .iter()
        .position(|f| (*f / 1e3 - 1.0).abs() < 1e-9)
        .unwrap();
    assert!((n[at] - 6.71e-9).abs() < 0.01e-9, "{}", n[at]);
    let parts = out["contributions"].as_array().unwrap();
    assert_eq!(parts[0]["ref"], "U1");
    let share = |r: &str| {
        let part = parts.iter().find(|p| p["ref"] == r).unwrap();
        part["share"].as_f64().unwrap()
    };
    assert!((share("U1") - 0.586).abs() < 0.001 && (share("RS") - 0.377).abs() < 0.001);
    let all: f64 = parts.iter().map(|p| p["share"].as_f64().unwrap()).sum();
    assert!((all - 1.0).abs() < 1e-6, "{all}");
    assert!((out["onoise_total"].as_f64().unwrap() - 253e-6).abs() < 1e-6);
    // Another op-amp in the same socket.
    let set = json!({ "ref": "U1", "value": "LM741" });
    reg.call(&mut s, "schematic.set_value", &set).unwrap();
    let out = run(&mut s);
    let noisy = floats(&out["inoise"])[at];
    assert!((noisy - 22.3e-9).abs() < 0.1e-9, "{noisy}");
    // Behind 100 kohm the current noise decides.
    let mut with = |rs: &str, kind: &str| {
        for (r, v) in [("RS", rs), ("U1", kind)] {
            let set = json!({ "ref": r, "value": v });
            reg.call(&mut s, "schematic.set_value", &set).unwrap();
        }
        floats(&run(&mut s)["inoise"])[at]
    };
    for (rs, kind, want) in [
        ("100k", "NE5532", 81.3e-9),
        ("100k", "TL072", 44.9e-9),
        ("100", "NE5532", 5.43e-9),
    ] {
        let n = with(rs, kind);
        assert!((n / want - 1.0).abs() < 2e-3, "{rs} {kind}: {n}");
    }
}

/// Exercise 28: `opamp_slew` (the curve itself is compared with ngspice).
#[test]
fn the_slew_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let ex = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "opamp_slew" }),
        )
        .unwrap();
    let measure = |s: &mut Session| {
        let out = reg
            .call(
                s,
                "sim.monte_carlo",
                &json!({
                    "analysis": "sim.run_tran", "runs": 2, "signals": ["v(out)"],
                    "params": ex["suggested_analysis"]["params"],
                    "vary": [{ "ref": "RL", "tol": 1 }],
                    "measures": [
                        { "signal": "v(out)", "what": "max" },
                        { "signal": "v(out)", "what": "cross", "level": 0 },
                        { "signal": "v(out)", "what": "cross", "level": 10 }
                    ]
                }),
            )
            .unwrap();
        let m = |i: usize| out["measures"][i]["nominal"].as_f64().unwrap();
        (m(0), 10.0 / (m(2) - m(1)))
    };
    let (max, slope) = measure(&mut s);
    assert!((max - 10.93).abs() < 0.01, "{max}");
    assert!((slope - 0.496e6).abs() < 0.003e6, "{slope}");
    let set = json!({ "ref": "U1", "value": "TL072" });
    reg.call(&mut s, "schematic.set_value", &set).unwrap();
    let (max, slope) = measure(&mut s);
    assert!((max - 10.43).abs() < 0.02, "{max}");
    assert!(slope > 8e6, "{slope}");
}

/// Exercise 29: `tolerance_filter`, whose nominal curve is ngspice's.
#[test]
fn the_monte_carlo_exercise_matches_the_guide() {
    let reg = Registry::builtin();
    let mut s = Session::new();
    let ex = reg
        .call(
            &mut s,
            "document.load_example",
            &json!({ "name": "tolerance_filter" }),
        )
        .unwrap();
    let ac = json!({ "sweep": "dec", "points": 10, "fstart": 100, "fstop": 1e6 });
    let r = reg.call(&mut s, "sim.run_ac", &ac).unwrap();
    let db = floats(&r["signals"]["v(out)"]["mag_db"]);
    let text = include_str!("../../spice-core/tests/golden/opamp_filter_parts.ngspice.txt");
    let rows = text.lines().filter(|l| !l.starts_with('#')).skip(1);
    let mut n = 0;
    for (line, db) in rows.zip(&db) {
        let v: Vec<f64> = line
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        let want = 10.0 * (v[7] * v[7] + v[8] * v[8]).log10();
        assert!((db - want).abs() < 1e-4, "{}: {db} vs {want}", v[0]);
        n += 1;
    }
    assert_eq!(n, db.len());

    let out = reg
        .call(
            &mut s,
            "sim.monte_carlo",
            &ex["suggested_analysis"]["params"],
        )
        .unwrap();
    assert_eq!((&out["runs"], &out["failed"]), (&json!(500), &json!(0)));
    let bw = &out["measures"][0];
    let get = |k: &str| bw[k].as_f64().unwrap();
    assert!((get("nominal") - 1118.3).abs() < 0.5, "{bw}");
    // f0 = 1/(2 pi R sqrt(C1 C2)); 10 % is 3 sigma.
    assert!((get("sigma") - 32.0).abs() < 0.5, "{}", get("sigma"));
    assert!((get("yield") - 0.976).abs() < 1e-9, "{}", get("yield"));
    assert_eq!(bw["sensitivity"][0]["name"], "C2");
    let band = &out["bands"]["v(out)"];
    assert_eq!(band["samples"].as_array().unwrap().len(), 20);
    let (lo, mid, hi) = (
        floats(&band["min"]),
        floats(&band["nominal"]),
        floats(&band["max"]),
    );
    assert_eq!(lo.len(), floats(&out["x"]).len());
    for ((a, b), c) in lo.iter().zip(&mid).zip(&hi) {
        assert!(a <= b && b <= c, "{a} {b} {c}");
    }
    // 5 % capacitors halve the spread.
    for r in ["C1", "C2"] {
        let set = json!({ "ref": r, "params": { "tol": 5 } });
        reg.call(&mut s, "schematic.set_value", &set).unwrap();
    }
    let out = reg
        .call(
            &mut s,
            "sim.monte_carlo",
            &ex["suggested_analysis"]["params"],
        )
        .unwrap();
    let bw = &out["measures"][0];
    assert!((bw["sigma"].as_f64().unwrap() - 16.2).abs() < 0.1, "{bw}");
    assert_eq!(bw["yield"], 1.0);
    // The document keeps its nominal values.
    assert_eq!(
        s.doc.schematic.components["C2"].value.as_deref(),
        Some("10n")
    );
}

fn divider() -> (Registry, Session) {
    design(
        &[
            ("voltage_source", "V1", "10", json!({})),
            ("resistor", "R1", "1k", json!({ "tol": 5.0 })),
            ("resistor", "R2", "1k", json!({})),
        ],
        &[
            ("in", "V1.1 R1.1"),
            ("out", "R1.2 R2.1"),
            ("0", "V1.2 R2.2"),
        ],
    )
}

#[test]
fn monte_carlo_statistics_match_the_divider_formula() {
    let (reg, mut s) = divider();
    let mut p = json!({
        "analysis": "sim.run_op", "signals": ["v(out)", "i(V1)"], "runs": 2000,
        "tolerance": { "resistor": 5 },
        "measures": [{ "signal": "v(out)", "what": "value", "low": 4.95, "high": 5.05 }]
    });
    let out = reg.call(&mut s, "sim.monte_carlo", &p).unwrap();
    // dV = V/4 (r2 - r1), each 5 %/3 sigma: 58.9 mV (truncated at 3
    // sigma: 1.3 % less).
    let m = &out["measures"][0];
    let sigma = m["sigma"].as_f64().unwrap();
    assert!((sigma / 0.0581 - 1.0).abs() < 0.05, "{sigma}");
    assert!((m["mean"].as_f64().unwrap() - 5.0).abs() < 0.005);
    // ±0.85 sigma holds 61 %.
    assert!((m["yield"].as_f64().unwrap() - 0.61).abs() < 0.03, "{m}");
    for s in m["sensitivity"].as_array().unwrap() {
        let c = s["correlation"].as_f64().unwrap().abs();
        assert!((c - 0.707).abs() < 0.05, "{s}");
    }
    let again = reg.call(&mut s, "sim.monte_carlo", &p).unwrap();
    assert_eq!(out, again);
    p["seed"] = json!(2);
    assert_ne!(out, reg.call(&mut s, "sim.monte_carlo", &p).unwrap());
    // Uniform: V/4·5 %·sqrt(2/3), and never outside the worst case.
    p["distribution"] = json!("uniform");
    let m = reg.call(&mut s, "sim.monte_carlo", &p).unwrap()["measures"][0].clone();
    let sigma = m["sigma"].as_f64().unwrap();
    assert!((sigma / 0.102 - 1.0).abs() < 0.05, "{sigma}");
    assert!(m["min"].as_f64().unwrap() >= 4.75 && m["max"].as_f64().unwrap() <= 5.25);
}

#[test]
fn monte_carlo_varies_parameters_and_rejects_nonsense() {
    // Offset ±6 mV at gain 101.
    let (reg, mut s) = stage(
        "LM741",
        json!({ "ib": 0.0 }),
        "0",
        ["1", "100k", "1k", "10k"],
    );
    let p = json!({
        "analysis": "sim.run_op", "signals": ["v(out)"], "runs": 300, "distribution": "uniform",
        "vary": [{ "ref": "U1", "param": "vos", "abs": 6e-3 }]
    });
    let out = reg.call(&mut s, "sim.monte_carlo", &p).unwrap();
    assert_eq!(out["varied"][0]["name"], "U1.vos");
    assert_eq!(out["failed"], 0);
    let m = &out["measures"][0];
    let max = m["max"].as_f64().unwrap();
    assert!((0.55..0.607).contains(&max), "{max}");

    let (reg, mut s) = divider();
    let ok = json!({ "analysis": "sim.run_op", "signals": ["v(out)"], "runs": 3 });
    reg.call(&mut s, "sim.monte_carlo", &ok).unwrap();
    let mut bad = |key: &str, v: Value| {
        let mut p = ok.clone();
        p[key] = v.clone();
        let r = reg.call(&mut s, "sim.monte_carlo", &p);
        assert!(r.is_err(), "{key} = {v} was accepted");
    };
    bad("runs", json!(0));
    bad("runs", json!(1_000_000));
    bad("analysis", json!("mcu.flash"));
    bad("signals", json!(["v(nowhere)"]));
    bad("signals", json!([]));
    bad("params", json!({ "nonsense": 1 }));
    bad("vary", json!([{ "ref": "R9", "tol": 1 }]));
    bad("vary", json!([{ "ref": "R1", "param": "nope", "tol": 1 }]));
    bad("vary", json!([{ "ref": "R1", "tol": 1, "abs": 1 }]));
    bad("vary", json!([{ "ref": "V1", "tol": -1 }]));
    bad("measures", json!([{ "signal": "v(in)", "what": "value" }]));
    bad(
        "measures",
        json!([{ "signal": "v(out)", "what": "bandwidth" }]),
    );
    bad("tolerance", json!({ "resistor": 100 }));
    // Nothing to vary.
    let clear = json!({ "ref": "R1", "params": { "tol": null } });
    reg.call(&mut s, "schematic.set_value", &clear).unwrap();
    let e = reg.call(&mut s, "sim.monte_carlo", &ok).unwrap_err();
    assert!(e.to_string().contains("nothing varies"), "{e}");
}

#[test]
fn the_bandwidth_of_an_integrating_stage_is_its_gbw() {
    // Open loop: gain 2e5 with the pole at gbw / gain = 5 Hz.
    let (reg, mut s) = stage(
        "LM741",
        json!({ "ib": 0.0 }),
        "0",
        ["1", "1k", "1k", "100k"],
    );
    let r = reg
        .call(
            &mut s,
            "sim.run_noise",
            &json!({ "output": "out", "input": "V1", "fstart": 1, "fstop": 1e7 }),
        )
        .unwrap();
    // Output noise in a band of pi/2 · 500 kHz: en · 2 · sqrt(785 kHz).
    let total = r["onoise_total"].as_f64().unwrap();
    let want = 2.0 * 20.4e-9 * (0.25 * TAU * 0.5e6).sqrt();
    assert!((total / want - 1.0).abs() < 0.05, "{total} vs {want}");
}
