use super::{f64_param, no_params, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session, convert};
use cc_spice_core::{IntegrationMethod, TranSpec, run_op, run_tran};
use serde_json::{Value, json};

/// Points returned by default; full-resolution data stays in the session.
pub const DEFAULT_MAX_POINTS: usize = 2_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "sim.run_op",
            category: "simulation",
            summary: "DC operating point (.op): node voltages and source/inductor branch currents.",
            mutates: false,
            input_schema: no_params(),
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
            summary: "Transient analysis (.tran) from the operating point; returns time and signals v(net)/i(element).",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "required": ["tstop"],
                "properties": {
                    "tstop": { "type": "number", "exclusiveMinimum": 0, "description": "Stop time in seconds" },
                    "tstep": { "type": "number", "exclusiveMinimum": 0, "description": "Max step in seconds (default tstop/1000)" },
                    "method": { "type": "string", "enum": ["trapezoidal", "backward_euler"] },
                    "signals": { "type": "array", "items": { "type": "string", "maxLength": 80 }, "maxItems": 256,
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
                    "time": { "type": "array", "items": { "type": "number" } },
                    "signals": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "number" } } }
                }
            }),
            handler: run_tran_cmd,
        },
    ]
}

fn run_op_cmd(s: &mut Session, _p: &Value) -> Result<Value> {
    let circuit = convert::to_circuit(&s.doc)?;
    let op = run_op(&circuit)?;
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
    let max_points = p
        .get("max_points")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(DEFAULT_MAX_POINTS);
    let circuit = convert::to_circuit(&s.doc)?;
    let result = run_tran(
        &circuit,
        &TranSpec {
            tstep,
            tstop,
            method,
        },
    )?;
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
    let out = decimated(&result, wanted.as_deref(), max_points);
    s.last_tran = Some(result);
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
