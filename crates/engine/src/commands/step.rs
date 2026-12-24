//! `sim.step`: one analysis repeated over values of a part's value, one of
//! its parameters or the temperature, giving a family of curves (D32).

use super::{fourier, measure, sim, str_param};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::{ComponentKind, SourceWave};
use cc_math::complex::Complex;
use cc_spice_core::{AcResult, DcSweepResult, TEMP_RANGE_C, TranResult};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Most values one `sim.step` runs.
pub const MAX_STEPS: usize = 32;
/// Most signals one `sim.step` returns per value.
pub const MAX_STEP_SIGNALS: usize = 8;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "sim.step",
        category: "simulation",
        summary: "Parameter sweep: run sim.run_op, sim.run_tran, sim.run_ac or sim.run_dc once per value of a part's value (R, C, L, E, G), one of its parameters, or the temperature; returns each signal once per value, named \"v(out) #1 C1=10n\" (op: the signals against the values, like a DC sweep; sim.run_fourier: the distortion of each signal in % against the values, named \"thd(v(out))\"; sim.measure: the measurements named in signals against the values).",
        mutates: false,
        input_schema: json!({
            "type": "object",
            "required": ["ref", "values", "analysis", "signals"],
            "properties": {
                "ref": { "type": "string", "maxLength": 200,
                         "description": "Part whose value steps (\"C1\"), or \"temp\" for the temperature in °C" },
                "param": { "type": "string", "maxLength": 32,
                           "description": "Step this parameter of the part instead of its value (\"bf\" of Q1, \"fc\" of block X1), or a field of a source's waveform (\"amplitude\", \"freq\", \"offset\", \"v2\", \"width\" …)" },
                "values": { "type": "array", "items": { "type": "number" }, "minItems": 1, "maxItems": MAX_STEPS },
                "analysis": { "type": "string", "enum": ["sim.run_op", "sim.run_tran", "sim.run_ac", "sim.run_dc", fourier::ID, measure::ID] },
                "params": { "type": "object", "description": "Parameters of the analysis, as for the command itself (no signals)" },
                "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 },
                             "minItems": 1, "maxItems": MAX_STEP_SIGNALS,
                             "description": "v(net), i(element) …; for sim.measure the names of its measurements" }
            },
            "additionalProperties": false
        }),
        output_schema: json!({
            "type": "object",
            "properties": {
                "steps": { "type": "array", "items": { "type": "object",
                    "properties": { "value": { "type": "number" }, "label": { "type": "string" } } } },
                "signals": { "type": "object" },
                "fundamental": { "type": "object", "description": "sim.run_fourier: peak value of the fundamental of each signal per step" },
                "settled": { "type": "boolean", "description": "sim.run_fourier: whether every step reached its steady state" },
                "units": { "type": "object", "description": "sim.measure: unit of each measurement" }
            }
        }),
        handler: step,
    }]
}

/// What one step changes.
enum Target {
    Value(String),
    Param(String, String),
    /// A field of a source's waveform.
    Wave(String, String),
    Temperature,
}

impl Target {
    fn label(&self, v: f64) -> String {
        let text = crate::spice_io::part_value(v);
        match self {
            Self::Value(r) => format!("{r}={text}"),
            Self::Param(r, p) | Self::Wave(r, p) => format!("{r}.{p}={text}"),
            Self::Temperature => format!("T={text}°C"),
        }
    }
}

fn target(doc: &cc_doc::Document, p: &Value) -> Result<Target> {
    let r = str_param(p, "ref")?;
    let param = p.get("param").and_then(Value::as_str);
    if r.eq_ignore_ascii_case("temp") {
        if param.is_some() {
            return Err(EngineError::InvalidParams(
                "the temperature has no parameters".into(),
            ));
        }
        return Ok(Target::Temperature);
    }
    let c = doc
        .schematic
        .components
        .get(r)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
    if let Some(name) = param {
        let name = name.to_ascii_lowercase();
        if c.source
            .as_ref()
            .is_some_and(|w| wave_with(w, &name, 0.0).is_some())
        {
            return Ok(Target::Wave(r.to_owned(), name));
        }
        return Ok(Target::Param(r.to_owned(), name));
    }
    match c.kind {
        ComponentKind::Resistor
        | ComponentKind::Capacitor
        | ComponentKind::Inductor
        | ComponentKind::Vcvs
        | ComponentKind::Vccs => Ok(Target::Value(r.to_owned())),
        other => Err(EngineError::Unsupported(format!(
            "stepping the value of a {} part ({r}); step one of its parameters with \"param\"",
            other.as_str()
        ))),
    }
}

/// The waveform with its field `name` set to `v`; `None` when it has no
/// such field.
fn wave_with(wave: &SourceWave, name: &str, v: f64) -> Option<SourceWave> {
    let mut fields = serde_json::to_value(wave).ok()?;
    let slot = fields.get_mut(name).filter(|f| f.is_number())?;
    *slot = json!(v);
    serde_json::from_value(fields).ok()
}

/// Signal names as the analyses give them.
fn wanted(p: &Value) -> Vec<String> {
    p.get("signals")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|n| n.trim().to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default()
}

fn step(s: &mut Session, p: &Value) -> Result<Value> {
    // A part on a sheet is stepped in one place of that sheet.
    let base = s.flat_doc()?;
    let target = target(&base, p)?;
    let values: Vec<f64> = p
        .get("values")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    if values.is_empty() || values.len() > MAX_STEPS || values.iter().any(|v| !v.is_finite()) {
        return Err(EngineError::InvalidParams(format!(
            "values must be 1..={MAX_STEPS} finite numbers"
        )));
    }
    if matches!(target, Target::Temperature) && values.iter().any(|v| !TEMP_RANGE_C.contains(v)) {
        return Err(EngineError::InvalidParams(format!(
            "temperatures must be in {}..={} °C",
            TEMP_RANGE_C.start(),
            TEMP_RANGE_C.end()
        )));
    }
    let analysis = str_param(p, "analysis")?;
    let spec = sim::specs()
        .into_iter()
        .chain(fourier::specs())
        .chain(measure::specs())
        .find(|c| c.id == analysis)
        .ok_or_else(|| EngineError::InvalidParams(format!("unknown analysis {analysis:?}")))?;
    let mut inner = match p.get("params") {
        None | Some(Value::Null) => json!({}),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => {
            return Err(EngineError::InvalidParams(
                "params must be an object".into(),
            ));
        }
    };
    let signals = wanted(p);
    let measuring = analysis == measure::ID;
    if analysis != "sim.run_op" && !measuring {
        put(&mut inner, "signals", json!(signals));
    }
    let max_points = inner
        .get("max_points")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(sim::DEFAULT_MAX_POINTS);
    if matches!(target, Target::Temperature) && inner.get("temp").is_some() {
        return Err(EngineError::InvalidParams(
            "params.temp and stepping the temperature exclude each other".into(),
        ));
    }

    if measuring
        && matches!(target, Target::Temperature)
        && measure::script_of(s, &inner)?.temp.is_some()
    {
        return Err(EngineError::InvalidParams(
            "the script's .temp card and stepping the temperature exclude each other".into(),
        ));
    }

    let mut runs: Vec<(f64, String, Session)> = Vec::new();
    for (k, &v) in values.iter().enumerate() {
        let mut trial = Session::new();
        trial.control = s.control.part(k, values.len());
        trial.doc = base.clone();
        let mut params = inner.clone();
        match &target {
            Target::Value(r) => {
                let text = crate::spice_io::part_value(v);
                if let Some(c) = trial.doc.schematic.components.get_mut(r) {
                    c.value = Some(text);
                }
            }
            Target::Param(r, name) => trial.doc.schematic.set_param(r, name, Some(v))?,
            Target::Wave(r, name) => {
                if let Some(c) = trial.doc.schematic.components.get_mut(r) {
                    c.source = c.source.as_ref().and_then(|w| wave_with(w, name, v));
                }
            }
            Target::Temperature => put(&mut params, "temp", json!(v)),
        }
        crate::schema::validate(&spec.input_schema, &params).map_err(EngineError::InvalidParams)?;
        let label = target.label(v);
        (spec.handler)(&mut trial, &params)
            .map_err(|e| match e.is_stopped() {
                true => e,
                false => EngineError::InvalidParams(format!("{label}: {e}")),
            })?;
        runs.push((v, label, trial));
    }
    let steps: Vec<Value> = runs
        .iter()
        .map(|(v, label, _)| json!({ "value": v, "label": label }))
        .collect();
    let digits = runs.len().to_string().len();
    let key = |sig: &str, k: usize, label: &str| format!("{sig} #{:0digits$} {label}", k + 1);
    let mut out = match analysis {
        "sim.run_tran" => {
            let merged = merge_tran(&runs, &signals, &key, max_points);
            let out = sim::decimated(&merged, None, max_points);
            s.last_tran = Some(merged);
            out
        }
        "sim.run_ac" => {
            let mut merged = AcResult {
                freq: Vec::new(),
                signals: BTreeMap::new(),
            };
            for (k, (_, label, run)) in runs.iter().enumerate() {
                if let Some(ac) = &run.last_ac {
                    merged.freq.clone_from(&ac.freq);
                    for sig in &signals {
                        if let Some(series) = ac.signals.get(sig) {
                            merged.signals.insert(key(sig, k, label), series.clone());
                        }
                    }
                }
            }
            let mut json_signals = serde_json::Map::new();
            for (name, series) in &merged.signals {
                let zs: Vec<Complex> = (0..merged.freq.len())
                    .filter_map(|i| series.get(i))
                    .collect();
                json_signals.insert(
                    name.clone(),
                    json!({
                        "mag_db": zs.iter().map(|z| z.db()).collect::<Vec<_>>(),
                        "phase_deg": zs.iter().map(|z| z.arg_deg()).collect::<Vec<_>>(),
                    }),
                );
            }
            let out = json!({ "freq": merged.freq, "signals": json_signals });
            s.last_ac = Some(merged);
            out
        }
        "sim.run_dc" => {
            let mut merged = DcSweepResult {
                sweep: Vec::new(),
                signals: BTreeMap::new(),
            };
            for (k, (_, label, run)) in runs.iter().enumerate() {
                if let Some(dc) = &run.last_dc {
                    merged.sweep.clone_from(&dc.sweep);
                    for sig in &signals {
                        if let Some(ys) = dc.signals.get(sig) {
                            merged.signals.insert(key(sig, k, label), ys.clone());
                        }
                    }
                }
            }
            let out = json!({ "sweep": merged.sweep, "signals": merged.signals });
            s.last_dc = Some(merged);
            out
        }
        fourier::ID => {
            let mut merged = DcSweepResult {
                sweep: values.clone(),
                signals: BTreeMap::new(),
            };
            // The signals as the analysis names them.
            let names: Vec<String> = runs
                .first()
                .and_then(|r| r.2.last_fourier.as_ref())
                .map(|f| f.spectra.keys().cloned().collect())
                .unwrap_or_default();
            let mut fundamental = serde_json::Map::new();
            for sig in names {
                let spectra = || {
                    runs.iter().map(|(.., run)| {
                        let f = run.last_fourier.as_ref();
                        f.and_then(|f| f.spectra.get(&sig))
                    })
                };
                let thd = |s: Option<&cc_spice_core::Spectrum>| {
                    s.and_then(|s| s.thd).map_or(f64::NAN, |t| 100.0 * t)
                };
                merged
                    .signals
                    .insert(format!("thd({sig})"), spectra().map(thd).collect());
                let first: Vec<Option<f64>> = spectra()
                    .map(|s| s.and_then(|s| s.harmonics.first()).map(|h| h.magnitude))
                    .collect();
                fundamental.insert(sig, json!(first));
            }
            let settled = runs
                .iter()
                .all(|r| r.2.last_fourier.as_ref().is_some_and(|f| f.settled));
            let out = json!({ "sweep": merged.sweep, "signals": merged.signals,
                              "fundamental": fundamental, "settled": settled });
            s.last_dc = Some(merged);
            out
        }
        measure::ID => {
            let mut merged = DcSweepResult {
                sweep: values.clone(),
                signals: BTreeMap::new(),
            };
            let mut units = serde_json::Map::new();
            for name in &signals {
                let ys: Result<Vec<f64>> =
                    runs.iter().map(|r| measure::value(&r.2, name)).collect();
                merged.signals.insert(name.clone(), ys?);
                let of = |r: &(f64, String, Session)| {
                    let found =
                        r.2.last_measure
                            .as_ref()?
                            .iter()
                            .find(|o| o.name == *name)?;
                    found.value.map(|_| found.unit.clone())
                };
                units.insert(name.clone(), json!(runs.iter().find_map(of)));
            }
            let out = json!({ "sweep": merged.sweep, "signals": merged.signals, "units": units });
            s.last_dc = Some(merged);
            out
        }
        _ => {
            // Operating points against the stepped value: a DC sweep of it.
            let mut merged = DcSweepResult {
                sweep: values.clone(),
                signals: BTreeMap::new(),
            };
            for sig in &signals {
                let mut ys = Vec::new();
                for (_, label, run) in &runs {
                    let y = run.last_op.as_ref().and_then(|op| op_signal(op, sig));
                    ys.push(y.ok_or_else(|| {
                        EngineError::InvalidParams(format!("{label}: unknown signal {sig:?}"))
                    })?);
                }
                merged.signals.insert(sig.clone(), ys);
            }
            let out = json!({ "sweep": merged.sweep, "signals": merged.signals });
            s.last_dc = Some(merged);
            out
        }
    };
    put(&mut out, "steps", json!(steps));
    Ok(out)
}

/// Sets `key` of a JSON object (nothing for other values).
pub(super) fn put(v: &mut Value, key: &str, x: Value) {
    if let Some(map) = v.as_object_mut() {
        map.insert(key.to_owned(), x);
    }
}

/// A signal of an operating point by its analysis name (`v(out)`,
/// `i(r1)`, `ic(q1)`).
pub(super) fn op_signal(op: &cc_spice_core::OpResult, sig: &str) -> Option<f64> {
    if let Some(node) = sig.strip_prefix("v(").and_then(|n| n.strip_suffix(')')) {
        return op.node_voltages.get(node).copied();
    }
    if let Some(v) = op.branch_currents.get(sig) {
        return Some(*v);
    }
    sig.strip_prefix("i(")
        .and_then(|n| n.strip_suffix(')'))
        .and_then(|n| op.branch_currents.get(n))
        .copied()
}

/// The transients of every step on one time grid (each run keeps its own
/// adaptive steps; the grid is as fine as the finest run, up to
/// `max_points`).
fn merge_tran(
    runs: &[(f64, String, Session)],
    signals: &[String],
    key: &dyn Fn(&str, usize, &str) -> String,
    max_points: usize,
) -> TranResult {
    let trans: Vec<&TranResult> = runs.iter().filter_map(|r| r.2.last_tran.as_ref()).collect();
    let t1 = trans
        .iter()
        .filter_map(|t| t.time.last().copied())
        .fold(0.0, f64::max);
    let n = trans
        .iter()
        .map(|t| t.time.len())
        .max()
        .unwrap_or(2)
        .clamp(2, max_points.max(2));
    let time: Vec<f64> = (0..n).map(|k| t1 * k as f64 / (n - 1) as f64).collect();
    let mut merged = TranResult {
        time,
        signals: BTreeMap::new(),
    };
    for (k, (_, label, run)) in runs.iter().enumerate() {
        let Some(tran) = &run.last_tran else { continue };
        for sig in signals {
            if tran.signals.contains_key(sig) {
                let ys: Vec<f64> = merged
                    .time
                    .iter()
                    .map(|t| tran.sample(sig, *t).unwrap_or(f64::NAN))
                    .collect();
                merged.signals.insert(key(sig, k, label), ys);
            }
        }
    }
    merged
}
