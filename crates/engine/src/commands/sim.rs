use super::{f64_param, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session, convert};
use cc_math::complex::Complex;
use cc_spice_core::{
    AcSpec, AcSweep, Circuit, DcSweepSpec, IntegrationMethod, TEMP_RANGE_C, TranSpec, run_ac,
    run_dc_sweep, run_op, run_tran_with,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Points returned by default; full-resolution data stays in the session.
pub const DEFAULT_MAX_POINTS: usize = 2_000;

/// Schema of the `temp` parameter shared by every analysis.
pub(super) fn temp_schema() -> Value {
    json!({ "type": "number", "minimum": TEMP_RANGE_C.start(), "maximum": TEMP_RANGE_C.end(),
            "description": "Circuit temperature in °C (default 27, as SPICE .temp). Resistor tc1/tc2, diode/LED is with xti/eg and the junction thermal voltage follow it; parameters are given at 27 °C" })
}

/// The document's circuit at the `temp` parameter (°C, default 27).
pub(super) fn circuit_at_temp(s: &Session, p: &Value) -> Result<Circuit> {
    let mut c = convert::to_circuit(&s.doc)?;
    c.set_control(s.control.clone());
    match p.get("temp") {
        None | Some(Value::Null) => {}
        Some(v) => {
            let t = v
                .as_f64()
                .ok_or_else(|| EngineError::InvalidParams("temp must be a number (°C)".into()))?;
            c.set_temperature(t)?;
        }
    }
    Ok(c)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "sim.run_op",
            category: "simulation",
            summary: "DC operating point (.op): node voltages and source/inductor branch currents.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "temp": temp_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "node_voltages": { "type": "object", "additionalProperties": { "type": "number" } },
                    "branch_currents": { "type": "object", "additionalProperties": { "type": "number" } }
                }
            }),
            handler: run_op_cmd,
        },
        CommandSpec {
            id: "sim.run_tran",
            category: "simulation",
            summary: "Transient analysis (.tran) from the operating point, or from initial conditions with uic; returns time and signals v(net)/i(element). An Arduino Uno with a program (mcu.flash) runs it from power-on; i(u1.d13) is the current out of its pin D13.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "required": ["tstop"],
                "properties": {
                    "tstop": { "type": "number", "exclusiveMinimum": 0, "description": "Stop time in seconds" },
                    "tstep": { "type": "number", "exclusiveMinimum": 0, "description": "Output step and largest internal step in seconds (default tstop/1000); the solver adds smaller steps where its error control needs them" },
                    "reltol": { "type": "number", "minimum": 1e-9, "maximum": 0.1,
                                "description": "Relative tolerance of the time-step error control (default 1e-3, as SPICE reltol); smaller is more accurate and slower" },
                    "method": { "type": "string", "enum": ["trapezoidal", "backward_euler"] },
                    "temp": temp_schema(),
                    "uic": { "type": "boolean",
                             "description": "Use initial conditions (SPICE uic): skip the operating point and start capacitors/inductors from their ic parameter (V / A), else from the ic node voltages, else 0 (default false)" },
                    "ic": { "type": "object", "maxProperties": MAX_IC_NETS,
                            "additionalProperties": { "type": "number" },
                            "description": "Initial net voltages (SPICE .ic), net name → volts. Without uic they hold the nets during the operating point and are released at t = 0" },
                    "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 }, "maxItems": 256,
                                 "description": "Subset of signals to return (default all)" },
                    "max_points": { "type": "integer", "minimum": 2, "maximum": 1000000,
                                    "description": "Decimate output to at most this many points (default 2000)" }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "points": { "type": "integer" },
                    "mcu": { "type": "object", "description": "Per Arduino Uno with a program: serial output, level (share of the time its LED was on), what drives each pin at the end, cycles" },
                    "time": { "type": "array", "items": { "type": "number" } },
                    "signals": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "number" } } }
                }
            }),
            handler: run_tran_cmd,
        },
        CommandSpec {
            id: "sim.run_dc",
            category: "simulation",
            summary: "DC sweep (.dc) of one independent source, of a resistor's resistance, or of the temperature with source \"temp\"; returns the sweep values and v(net)/i(element) per point.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "required": ["source", "start", "stop", "step"],
                "properties": {
                    "source": { "type": "string", "maxLength": 200, "description": "Reference of a voltage or current source, of a resistor (its resistance in Ω is swept, as ngspice .dc R1), or \"temp\" to sweep the circuit temperature in °C (as SPICE .dc temp)" },
                    "start": { "type": "number" },
                    "stop": { "type": "number" },
                    "step": { "type": "number" },
                    "temp": temp_schema(),
                    "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 }, "maxItems": 256 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "sweep": { "type": "array", "items": { "type": "number" } },
                    "signals": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "number" } } }
                }
            }),
            handler: run_dc_cmd,
        },
        CommandSpec {
            id: "sim.run_ac",
            category: "simulation",
            summary: "Small-signal AC analysis (.ac) around the operating point; sources need params.ac_mag. Returns dB magnitude and phase.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "required": ["fstart", "fstop"],
                "properties": {
                    "sweep": { "type": "string", "enum": ["dec", "oct", "lin"], "description": "Default dec" },
                    "points": { "type": "integer", "minimum": 1, "maximum": 100000, "description": "Per decade/octave, or total for lin (default 20)" },
                    "fstart": { "type": "number", "exclusiveMinimum": 0 },
                    "fstop": { "type": "number", "exclusiveMinimum": 0 },
                    "temp": temp_schema(),
                    "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 }, "maxItems": 256 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "freq": { "type": "array", "items": { "type": "number" } },
                    "signals": { "type": "object", "additionalProperties": { "type": "object",
                        "properties": { "mag_db": { "type": "array" }, "phase_deg": { "type": "array" } } } }
                }
            }),
            handler: run_ac_cmd,
        },
    ]
}

fn run_op_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let sch = s.doc.schematic.flat()?;
    let circuit = circuit_at_temp(s, p)?;
    let mut op = run_op(&circuit)?;
    crate::boards::hide_inside(&sch, &mut op.branch_currents, true);
    crate::boards::hide_nodes(&sch, &mut op.node_voltages);
    let out = to_json(&op)?;
    s.last_op = Some(op);
    Ok(out)
}

fn run_tran_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let tstop = f64_param(p, "tstop")?;
    let tstep = p
        .get("tstep")
        .and_then(Value::as_f64)
        .unwrap_or(tstop / 1000.0);
    let method = match p.get("method").and_then(Value::as_str) {
        Some("backward_euler") => IntegrationMethod::BackwardEuler,
        _ => IntegrationMethod::Trapezoidal,
    };
    let reltol = match p.get("reltol") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .ok_or_else(|| EngineError::InvalidParams("reltol must be a number".into()))?,
        ),
    };
    let uic = match p.get("uic") {
        None | Some(Value::Null) => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| EngineError::InvalidParams("uic must be true or false".into()))?,
    };
    let ic = ic_param(p)?;
    let max_points = p
        .get("max_points")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(DEFAULT_MAX_POINTS);
    let sch = s.doc.schematic.flat()?;
    let circuit = circuit_at_temp(s, p)?;
    let mut boards = crate::boards::Boards::new(&sch)?;
    boards.check_length(tstop)?;
    let (mut result, _) = run_tran_with(
        &circuit,
        &TranSpec {
            tstep,
            tstop,
            method,
            reltol,
            uic,
            ic,
            max_steps: None,
        },
        None,
        boards.devices(),
    )?;
    crate::boards::tidy(&sch, &mut result.signals);
    let wanted: Option<Vec<String>> = p.get("signals").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_ascii_lowercase)
            .collect()
    });
    if let Some(w) = &wanted
        && let Some(missing) = w.iter().find(|n| !result.signals.contains_key(*n))
    {
        let known: Vec<&String> = result.signals.keys().collect();
        return Err(EngineError::InvalidParams(format!(
            "unknown signal {missing:?}; available: {known:?}"
        )));
    }
    let mut out = decimated(&result, wanted.as_deref(), max_points);
    let report = boards.report();
    if let (false, Value::Object(m)) = (report.is_empty(), &mut out) {
        m.insert("mcu".into(), Value::Object(report));
    }
    s.last_tran = Some(result);
    Ok(out)
}

/// Most nets `sim.run_tran` accepts in `ic`.
pub(super) const MAX_IC_NETS: usize = 1024;

/// Parses the `ic` object (net name → volts) of `sim.run_tran`. Net names
/// are matched case-insensitively, like everywhere in the simulator.
pub(super) fn ic_param(p: &Value) -> Result<BTreeMap<String, f64>> {
    let map = match p.get("ic") {
        None | Some(Value::Null) => return Ok(BTreeMap::new()),
        Some(Value::Object(map)) => map,
        Some(_) => {
            return Err(EngineError::InvalidParams(
                "ic must be an object of net name → volts".into(),
            ));
        }
    };
    if map.len() > MAX_IC_NETS {
        return Err(EngineError::InvalidParams(format!(
            "ic sets {} nets; at most {MAX_IC_NETS} are allowed",
            map.len()
        )));
    }
    let mut out = BTreeMap::new();
    for (net, v) in map {
        if net.is_empty() || net.len() > 200 {
            return Err(EngineError::InvalidParams(format!(
                "ic: net name {net:?} must be 1–200 characters"
            )));
        }
        let volts = v
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| EngineError::InvalidParams(format!("ic.{net} must be a number")))?;
        if out.insert(net.to_ascii_lowercase(), volts).is_some() {
            return Err(EngineError::InvalidParams(format!(
                "ic names net {net:?} twice (net names ignore case)"
            )));
        }
    }
    Ok(out)
}

/// Returns all points, or — when there are more than `max_points` — values
/// linearly interpolated onto a uniform time grid (first and last time kept).
pub fn decimated(
    r: &cc_spice_core::TranResult,
    wanted: Option<&[String]>,
    max_points: usize,
) -> Value {
    let n = r.time.len();
    let max_points = max_points.max(2);
    let names: Vec<&String> = r
        .signals
        .keys()
        .filter(|k| wanted.is_none_or(|w| w.contains(*k)))
        .collect();
    let mut signals = serde_json::Map::new();
    if n <= max_points {
        for k in names {
            signals.insert(k.clone(), json!(r.signals.get(k)));
        }
        return json!({ "points": n, "total_points": n, "time": r.time, "signals": signals });
    }
    let (t0, t1) = (
        r.time.first().copied().unwrap_or(0.0),
        r.time.last().copied().unwrap_or(0.0),
    );
    let grid: Vec<f64> = (0..max_points)
        .map(|k| t0 + (t1 - t0) * k as f64 / (max_points - 1) as f64)
        .collect();
    for k in names {
        let vals: Vec<f64> = grid
            .iter()
            .map(|t| r.sample(k, *t).unwrap_or(f64::NAN))
            .collect();
        signals.insert(k.clone(), json!(vals));
    }
    json!({ "points": max_points, "total_points": n, "time": grid, "signals": signals, "resampled": true })
}

fn wanted_signals(p: &Value) -> Option<Vec<String>> {
    p.get("signals").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_ascii_lowercase)
            .collect()
    })
}

fn check_known<'a>(
    wanted: Option<&[String]>,
    mut known: impl Iterator<Item = &'a String> + Clone,
) -> Result<()> {
    if let Some(w) = wanted
        && let Some(missing) = w.iter().find(|n| !known.clone().any(|k| k == *n))
    {
        let names: Vec<&String> = known.by_ref().collect();
        return Err(EngineError::InvalidParams(format!(
            "unknown signal {missing:?}; available: {names:?}"
        )));
    }
    Ok(())
}

fn run_dc_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let spec = DcSweepSpec {
        source: p
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        start: f64_param(p, "start")?,
        stop: f64_param(p, "stop")?,
        step: f64_param(p, "step")?,
    };
    let sch = s.doc.schematic.flat()?;
    let circuit = circuit_at_temp(s, p)?;
    let mut r = run_dc_sweep(&circuit, &spec)?;
    crate::boards::hide_inside(&sch, &mut r.signals, false);
    let wanted = wanted_signals(p);
    check_known(wanted.as_deref(), r.signals.keys())?;
    let mut signals = serde_json::Map::new();
    for (k, v) in &r.signals {
        if wanted.as_ref().is_none_or(|w| w.contains(k)) {
            signals.insert(k.clone(), json!(v));
        }
    }
    let out = json!({ "source": spec.source, "sweep": r.sweep, "signals": signals });
    s.last_dc = Some(r);
    Ok(out)
}

/// The frequency sweep of an AC or noise analysis.
pub(super) fn sweep_spec(p: &Value) -> Result<AcSpec> {
    let sweep = match p.get("sweep").and_then(Value::as_str) {
        Some("lin") => AcSweep::Lin,
        Some("oct") => AcSweep::Oct,
        _ => AcSweep::Dec,
    };
    let points = p
        .get("points")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(20);
    Ok(AcSpec {
        sweep,
        points,
        fstart: f64_param(p, "fstart")?,
        fstop: f64_param(p, "fstop")?,
    })
}

fn run_ac_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let spec = sweep_spec(p)?;
    let sch = s.doc.schematic.flat()?;
    let circuit = circuit_at_temp(s, p)?;
    let mut r = run_ac(&circuit, &spec)?;
    crate::boards::hide_inside(&sch, &mut r.signals, false);
    let wanted = wanted_signals(p);
    check_known(wanted.as_deref(), r.signals.keys())?;
    let mut signals = serde_json::Map::new();
    for (k, series) in &r.signals {
        if wanted.as_ref().is_none_or(|w| w.contains(k)) {
            let zs: Vec<Complex> = (0..r.freq.len()).filter_map(|i| series.get(i)).collect();
            signals.insert(
                k.clone(),
                json!({
                    "mag_db": zs.iter().map(|z| z.db()).collect::<Vec<_>>(),
                    "phase_deg": zs.iter().map(|z| z.arg_deg()).collect::<Vec<_>>(),
                }),
            );
        }
    }
    let out = json!({ "freq": r.freq, "signals": signals });
    s.last_ac = Some(r);
    Ok(out)
}
