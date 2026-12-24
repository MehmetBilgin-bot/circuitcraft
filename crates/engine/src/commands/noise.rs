//! `sim.run_noise`: the noise at an output from every part (D47).

use super::{sim, str_param};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_spice_core::{NoiseResult, NoiseSpec, run_noise};
use serde_json::{Value, json};

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "sim.run_noise",
        category: "simulation",
        summary: "Noise analysis (.noise) around the operating point: output noise density, the same referred to an input source, their RMS totals over the sweep, and each part's share, loudest first. Resistors, diodes, transistors, switches and real op-amps (opamp_real) are noisy; ideal and behavioural sources are not.",
        mutates: false,
        input_schema: json!({
            "type": "object",
            "required": ["output", "input", "fstart", "fstop"],
            "properties": {
                "output": { "type": "string", "maxLength": 200, "description": "Output net" },
                "reference": { "type": "string", "maxLength": 200, "description": "Measure the output against this net (default ground)" },
                "input": { "type": "string", "maxLength": 200, "description": "Voltage or current source the input-referred noise is given at" },
                "sweep": { "type": "string", "enum": ["dec", "oct", "lin"], "description": "Default dec" },
                "points": { "type": "integer", "minimum": 1, "maximum": 100000, "description": "Per decade/octave, or total for lin (default 20)" },
                "fstart": { "type": "number", "exclusiveMinimum": 0 },
                "fstop": { "type": "number", "exclusiveMinimum": 0 },
                "temp": sim::temp_schema()
            },
            "additionalProperties": false
        }),
        output_schema: json!({
            "type": "object",
            "properties": {
                "freq": { "type": "array", "items": { "type": "number" } },
                "onoise": { "type": "array", "items": { "type": "number" }, "description": "Output noise density, V/√Hz" },
                "inoise": { "type": "array", "items": { "type": "number" }, "description": "Input-referred density, in input_unit" },
                "input_unit": { "type": "string", "enum": ["V/√Hz", "A/√Hz"] },
                "onoise_total": { "type": "number", "description": "Output noise over the sweep, V RMS" },
                "inoise_total": { "type": "number", "description": "Input-referred noise over the sweep, V or A RMS" },
                "contributions": { "type": "array", "description": "Each part's share of the output noise, loudest first",
                    "items": { "type": "object", "properties": {
                        "ref": { "type": "string" },
                        "total": { "type": "number", "description": "V RMS" },
                        "share": { "type": "number", "description": "Fraction of the output noise power, 0..1" },
                        "density": { "type": "array", "items": { "type": "number" } } } } }
            }
        }),
        handler: run,
    }]
}

/// Names each contribution by the reference of its part (`U1`).
fn name_parts(sch: &cc_doc::Schematic, r: &mut NoiseResult) {
    let parts = &sch.components;
    for c in &mut r.contributions {
        if let Some(name) = parts.keys().find(|k| k.eq_ignore_ascii_case(&c.element)) {
            c.element.clone_from(name);
        }
    }
}

/// The net of `out` or `v(out)`.
fn node(text: &str) -> String {
    let t = text.trim().to_ascii_lowercase();
    let inner = t.strip_prefix("v(").and_then(|r| r.strip_suffix(')'));
    inner.unwrap_or(&t).trim().to_owned()
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let sch = s.doc.schematic.flat()?;
    if let Some(c) = crate::boards::parts(&sch).next() {
        return Err(EngineError::Unsupported(format!(
            "noise analysis with the microcontroller board {}",
            crate::boards::describe(c)
        )));
    }
    let spec = NoiseSpec {
        output: node(str_param(p, "output")?),
        reference: p.get("reference").and_then(Value::as_str).map(node),
        input: str_param(p, "input")?.to_owned(),
        sweep: sim::sweep_spec(p)?,
        parts: sch
            .components
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect(),
    };
    let circuit = sim::circuit_at_temp(s, p)?;
    let mut r = run_noise(&circuit, &spec)?;
    name_parts(&sch, &mut r);
    let power = r.onoise_total * r.onoise_total;
    let contributions: Vec<Value> = r
        .contributions
        .iter()
        .map(|c| {
            let share = if power > 0.0 {
                c.total * c.total / power
            } else {
                0.0
            };
            json!({ "ref": c.element, "total": c.total, "share": share, "density": c.density })
        })
        .collect();
    let out = json!({
        "freq": r.freq,
        "onoise": r.onoise,
        "inoise": r.inoise,
        "input_unit": if r.input_is_current { "A/√Hz" } else { "V/√Hz" },
        "onoise_total": r.onoise_total,
        "inoise_total": r.inoise_total,
        "contributions": contributions,
    });
    s.last_noise = Some(r);
    Ok(out)
}
