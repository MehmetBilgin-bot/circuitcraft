//! `sim.run_fourier`: harmonics and total harmonic distortion of the
//! steady state (SPICE `.four`, D58).

use super::sim;
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_spice_core::fourier::{
    DEFAULT_HARMONICS, DEFAULT_MAX_PERIODS, FourierPeriod, FourierSpec, MAX_FOURIER_SIGNALS,
    MAX_HARMONICS, MAX_PERIODS, Spectrum,
};
use cc_spice_core::{FourierResult, run_fourier, source_frequency};
use serde_json::{Map, Value, json};

pub const ID: &str = "sim.run_fourier";

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: ID,
        category: "simulation",
        summary: "Distortion analysis (.four): runs a transient until the waveforms repeat and gives the mean value, the harmonics and the total harmonic distortion (THD) of one period per signal.",
        mutates: false,
        input_schema: json!({
            "type": "object",
            "required": ["signals"],
            "properties": {
                "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 },
                             "minItems": 1, "maxItems": MAX_FOURIER_SIGNALS,
                             "description": "v(net), v(net,net) or i(element)" },
                "freq": { "type": "number", "exclusiveMinimum": 0,
                          "description": "Fundamental frequency in Hz (default: the lowest frequency of the sine and pulse sources, when the others are multiples of it)" },
                "harmonics": { "type": "integer", "minimum": 2, "maximum": MAX_HARMONICS,
                               "description": "Highest harmonic, also in the THD (default 9, as SPICE .four)" },
                "max_periods": { "type": "integer", "minimum": 1, "maximum": MAX_PERIODS,
                                 "description": "Give up waiting for the steady state after this many periods (default 500)" },
                "periods": { "type": "integer", "minimum": 1, "maximum": MAX_PERIODS,
                             "description": "Analyse exactly this period (counted from 1) instead of waiting for the steady state" },
                "tstop": { "type": "number", "exclusiveMinimum": 0,
                           "description": "Analyse the period that ends at this time in seconds, as .four after .tran" },
                "reltol": { "type": "number", "minimum": 1e-9, "maximum": 0.1,
                            "description": "Relative tolerance of the time-step error control (default 1e-5)" },
                "temp": sim::temp_schema(),
                "uic": { "type": "boolean", "description": "As in sim.run_tran" },
                "ic": { "type": "object", "maxProperties": sim::MAX_IC_NETS,
                        "additionalProperties": { "type": "number" }, "description": "As in sim.run_tran" }
            },
            "additionalProperties": false
        }),
        output_schema: json!({
            "type": "object",
            "properties": {
                "freq": { "type": "number", "description": "Fundamental frequency, Hz" },
                "start": { "type": "number", "description": "Start of the analysed period, s" },
                "end": { "type": "number" },
                "periods": { "type": "integer", "description": "Periods simulated, the analysed one included" },
                "settled": { "type": "boolean", "description": "Whether the period repeats the one before; if not, the figures are those of a waveform still changing" },
                "drift": { "type": ["number", "null"], "description": "Largest change from the period before, against the peak-to-peak value" },
                "signals": { "type": "object", "additionalProperties": { "type": "object", "properties": {
                    "dc": { "type": "number", "description": "Mean value" },
                    "thd": { "type": ["number", "null"], "description": "Total harmonic distortion as a ratio (0.01 = 1 %); null without a fundamental" },
                    "harmonics": { "type": "array", "items": { "type": "object", "properties": {
                        "order": { "type": "integer" },
                        "freq": { "type": "number" },
                        "magnitude": { "type": "number", "description": "Peak value, V or A" },
                        "relative": { "type": ["number", "null"], "description": "Against the fundamental" },
                        "phase_deg": { "type": "number", "description": "Against a sine that starts with the period" }
                    } } }
                } } }
            }
        }),
        handler: run,
    }]
}

/// `out`, `V(Out)` or `v(a, b)` as the solver names it.
fn signal(text: &str) -> String {
    let t: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if t.contains('(') {
        t
    } else {
        format!("v({t})")
    }
}

fn spectrum_json(s: &Spectrum) -> Value {
    let first = s.harmonics.first().map_or(0.0, |h| h.magnitude);
    let harmonics: Vec<Value> = s
        .harmonics
        .iter()
        .map(|h| {
            json!({
                "order": h.order, "freq": h.freq, "magnitude": h.magnitude,
                "relative": s.thd.map(|_| h.magnitude / first), "phase_deg": h.phase_deg
            })
        })
        .collect();
    json!({ "dc": s.dc, "thd": s.thd, "harmonics": harmonics })
}

fn to_json(r: &FourierResult) -> Value {
    let signals: Map<String, Value> = r
        .spectra
        .iter()
        .map(|(k, s)| (k.clone(), spectrum_json(s)))
        .collect();
    json!({
        "freq": r.freq, "start": r.start, "end": r.end, "periods": r.periods,
        "settled": r.settled, "drift": r.drift, "signals": signals
    })
}

fn count(p: &Value, key: &str) -> Option<usize> {
    p.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let number = |key: &str| p.get(key).and_then(Value::as_f64);
    let mut signals: Vec<String> = Vec::new();
    let given = p.get("signals").and_then(Value::as_array);
    for name in given.into_iter().flatten().filter_map(Value::as_str) {
        let name = signal(name);
        if !signals.contains(&name) {
            signals.push(name);
        }
    }
    let circuit = sim::circuit_at_temp(s, p)?;
    let freq = match number("freq") {
        Some(f) => f,
        None => source_frequency(&circuit).ok_or_else(|| {
            EngineError::InvalidParams(
                "give freq: the sources have no common frequency to take as the fundamental".into(),
            )
        })?,
    };
    let sch = s.doc.schematic.flat()?;
    let mut boards = crate::boards::Boards::new(&sch)?;
    let period = match (count(p, "periods"), number("tstop")) {
        (Some(_), Some(_)) => {
            return Err(EngineError::InvalidParams(
                "periods and tstop exclude each other".into(),
            ));
        }
        (Some(n), None) => {
            boards.check_length(n as f64 / freq)?;
            FourierPeriod::Number(n)
        }
        (None, Some(t)) => {
            boards.check_length(t)?;
            FourierPeriod::EndingAt(t)
        }
        (None, None) => {
            let mut max_periods = count(p, "max_periods").unwrap_or(DEFAULT_MAX_PERIODS);
            // A board's program runs for a limited time.
            while max_periods > 2 && boards.check_length(max_periods as f64 / freq).is_err() {
                max_periods /= 2;
            }
            boards.check_length(max_periods as f64 / freq)?;
            FourierPeriod::Settled { max_periods }
        }
    };
    let spec = FourierSpec {
        freq,
        signals,
        harmonics: count(p, "harmonics").unwrap_or(DEFAULT_HARMONICS),
        period,
        reltol: number("reltol"),
        uic: p.get("uic").and_then(Value::as_bool).unwrap_or(false),
        ic: sim::ic_param(p)?,
    };
    let r = run_fourier(&circuit, &spec, boards.devices())?;
    let out = to_json(&r);
    s.last_fourier = Some(r);
    Ok(out)
}
