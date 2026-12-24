//! Simulations beside the caller (`job`), stopping and progress.

use crate::job::{Job, runs_aside};
use crate::{EngineError, Registry, Result, RunControl, Session};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn example(name: &str) -> (Arc<Registry>, Session) {
    let reg = Arc::new(Registry::builtin());
    let mut s = Session::new();
    let load = json!({ "name": name });
    reg.call(&mut s, "document.load_example", &load).unwrap();
    (reg, s)
}

fn wait(job: &mut Job, s: &mut Session) -> Result<Value> {
    let start = Instant::now();
    loop {
        if let Some(out) = job.finish(s, Duration::from_millis(20)) {
            return out;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "still running");
    }
}

/// Minutes of work.
fn long() -> Value {
    json!({ "tstop": 10.0, "tstep": 2e-5, "max_points": 2 })
}

#[test]
fn a_job_gives_what_the_command_gives() {
    let script = ".tran 10u 2m\n.meas tran top MAX v(out)\n.meas ac low MIN vdb(out)\n";
    let calls = [
        ("sim.run_op", json!({})),
        ("sim.run_tran", json!({ "tstop": 1e-3, "max_points": 50 })),
        ("sim.run_ac", json!({ "fstart": 1.0, "fstop": 1e5 })),
        (
            "sim.run_dc",
            json!({ "source": "V1", "start": 0, "stop": 5, "step": 1 }),
        ),
        (
            "sim.step",
            json!({ "ref": "R1", "values": [1e3, 2e3], "analysis": "sim.run_op", "signals": ["v(out)"] }),
        ),
        (
            "sim.monte_carlo",
            json!({ "analysis": "sim.run_op", "signals": ["v(out)"], "runs": 9, "tolerance": { "resistor": 5 } }),
        ),
        // Reads the AC result from before.
        ("sim.measure", json!({ "script": script })),
    ];
    for here in [false, true] {
        let (reg, mut plain) = example("rc_lowpass");
        let mut aside = plain.clone();
        for (id, params) in &calls {
            assert!(runs_aside(id));
            let want = reg.call(&mut plain, id, params).unwrap();
            let mut job = Job::start_in(&reg, &aside, id, params, here);
            assert_eq!((job.id(), job.holds_up()), (*id, here));
            assert_eq!(wait(&mut job, &mut aside).unwrap(), want, "{id}");
            assert!(job.finish(&mut aside, Duration::ZERO).is_none());
        }
        assert_eq!(plain.last_op, aside.last_op);
        assert_eq!(plain.last_tran, aside.last_tran);
        assert_eq!(plain.last_dc, aside.last_dc);
        assert_eq!(plain.last_ac, aside.last_ac);
        assert_eq!(plain.last_measure, aside.last_measure);
        assert_eq!(plain.last_monte_carlo, aside.last_monte_carlo);
    }
}

#[test]
fn errors_come_back_and_leave_the_results_alone() {
    let (reg, mut s) = example("rc_lowpass");
    reg.call(&mut s, "sim.run_op", &json!({})).unwrap();
    let bad = json!({ "source": "V9", "start": 0, "stop": 5, "step": 1 });
    let mut job = Job::start(&reg, &s, "sim.run_dc", &bad);
    let e = wait(&mut job, &mut s).unwrap_err();
    assert!(e.to_string().contains("v9"), "{e}");
    assert!(!e.is_stopped() && s.last_op.is_some() && s.last_dc.is_none());
}

#[test]
fn a_long_run_reports_its_progress_and_stops() {
    let (reg, mut s) = example("rc_lowpass");
    let mut job = Job::start(&reg, &s, "sim.run_tran", &long());
    let start = Instant::now();
    assert!(job.finish(&mut s, Duration::ZERO).is_none());
    while job.progress() == 0.0 {
        assert!(start.elapsed() < Duration::from_secs(60), "no progress");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(job.progress() < 1.0);
    job.stop();
    let asked = Instant::now();
    let e = wait(&mut job, &mut s).unwrap_err();
    assert!(asked.elapsed() < Duration::from_secs(5));
    assert!(e.is_stopped());
    assert_eq!(e.to_json()["code"], "stopped");
    assert!(s.last_tran.is_none());
}

#[test]
fn a_changed_circuit_outdates_the_run_a_changed_board_does_not() {
    let (reg, mut s) = example("rc_lowpass");
    let op = json!({});
    let mut job = Job::start(&reg, &s, "sim.run_op", &op);
    reg.call(&mut s, "pcb.update_from_schematic", &json!({}))
        .unwrap();
    assert!(job.fits(&s));
    wait(&mut job, &mut s).unwrap();
    assert!(s.last_op.take().is_some());

    let mut job = Job::start(&reg, &s, "sim.run_op", &op);
    let edit = json!({ "ref": "R1", "value": "2k" });
    reg.call(&mut s, "schematic.set_value", &edit).unwrap();
    assert!(!job.fits(&s));
    assert!(wait(&mut job, &mut s).unwrap_err().is_stopped());
    assert!(s.last_op.is_none());
}

#[test]
fn every_run_stops_and_says_so_plainly() {
    let (reg, mut s) = example("rc_lowpass");
    s.control = RunControl::new();
    s.control.stop();
    let calls = [
        ("sim.run_op", json!({})),
        ("sim.run_tran", json!({ "tstop": 1e-3 })),
        (
            "sim.step",
            json!({ "ref": "R1", "values": [1e3], "analysis": "sim.run_op", "signals": ["v(out)"] }),
        ),
        (
            "sim.monte_carlo",
            json!({ "analysis": "sim.run_op", "signals": ["v(out)"], "tolerance": { "resistor": 5 } }),
        ),
        (
            "sim.measure",
            json!({ "script": ".op\n.meas op a FIND v(out)\n" }),
        ),
    ];
    for (id, params) in calls {
        let e = reg.call(&mut s, id, &params).unwrap_err();
        assert!(e.is_stopped(), "{id}: {e}");
    }
    let batch = json!([{ "command": "sim.run_op" }]);
    let e = reg.batch(&mut s, &batch).unwrap_err();
    assert!(e.is_stopped() && matches!(e, EngineError::Batch { .. }));
}

#[test]
fn a_monte_carlo_run_stops_on_the_way() {
    let (reg, mut s) = example("rc_lowpass");
    let params = json!({ "analysis": "sim.run_tran", "params": { "tstop": 0.02, "tstep": 2e-6 },
        "signals": ["v(out)"], "runs": 2000, "tolerance": { "resistor": 5 } });
    let mut job = Job::start(&reg, &s, "sim.monte_carlo", &params);
    let start = Instant::now();
    while job.progress() == 0.0 {
        assert!(start.elapsed() < Duration::from_secs(60), "no progress");
        std::thread::sleep(Duration::from_millis(1));
    }
    job.stop();
    assert!(wait(&mut job, &mut s).unwrap_err().is_stopped());
    assert!(job.progress() < 0.9 && s.last_monte_carlo.is_none());
}

#[test]
fn scripts_and_sweeps_share_out_the_progress() {
    let (reg, mut s) = example("rc_lowpass");
    for (id, params) in [
        (
            "sim.measure",
            json!({ "script": ".op\n.tran 10u 1m\n.meas tran a MAX v(out)\n" }),
        ),
        (
            "sim.step",
            json!({ "ref": "R1", "values": [1e3, 2e3], "analysis": "sim.run_tran",
                "params": { "tstop": 1e-3 }, "signals": ["v(out)"] }),
        ),
    ] {
        s.control = RunControl::new();
        reg.call(&mut s, id, &params).unwrap();
        assert!(s.control.progress() > 0.999, "{id}");
        // The session's handle covers the whole again.
        let after = RunControl::new();
        s.control = after.clone();
        s.control.report(0.5);
        assert_eq!(after.progress(), 0.5);
    }
}

#[test]
fn a_live_segment_keeps_to_its_step_budget() {
    let (reg, mut s) = example("rc_lowpass");
    reg.call(&mut s, "sim.live_start", &json!({})).unwrap();
    let mut call = |params: Value| reg.call(&mut s, "sim.live_advance", &params).unwrap();
    let out = call(json!({ "dt": 0.5, "max_steps": 30 }));
    assert_eq!(out["partial"], true);
    let t = out["time"].as_f64().unwrap();
    assert!(t > 0.0 && t < 0.5, "{t}");
    let out = call(json!({ "dt": 1e-6, "max_steps": 1000 }));
    assert_eq!(out["partial"], false);
    assert!((out["time"].as_f64().unwrap() - t - 1e-6).abs() < 1e-12);
    assert_eq!(out["restarted"], false);
}
