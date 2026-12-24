//! `sim.measure`: measurement scripts, SPICE `.meas` statements with the
//! analyses they need and limits to test against (D59). The language is
//! that of [`cc_spice_core::measure`].

use super::{fourier, noise, sim, str_param};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session, spice_io};
use cc_doc::{ComponentKind, MAX_MEASURE_SCRIPT};
use cc_spice_core::measure::{self, Data, Domain, Outcome, Script, Swept, Trace};
use cc_spice_core::netlist::Directive;
use cc_spice_core::{
    AcResult, DcSweepResult, FourierResult, NoiseResult, OpResult, SpiceError, TranResult,
};
use serde_json::{Value, json};

pub const ID: &str = "sim.measure";

pub fn specs() -> Vec<CommandSpec> {
    let script = json!({ "type": "string", "maxLength": MAX_MEASURE_SCRIPT,
        "description": "Lines such as \".tran 1u 2m\", \".meas tran top MAX v(out) HIGH=5.5\", \".meas tran rise TRIG v(out) VAL=0.5 RISE=1 TARG v(out) VAL=4.5 RISE=1\", \".ac dec 50 10 1meg\", \".meas ac corner WHEN vdb(out)=-3 FALL=1 LOW=900\", \".meas ratio PARAM='top/corner'\" (skill simulation)" });
    let mut run_script = script.clone();
    if let Some(o) = run_script.as_object_mut() {
        o.insert(
            "description".into(),
            json!(
                "The script; default: the document's own (sim.set_measure_script). Same language as there"
            ),
        );
    }
    vec![
        CommandSpec {
            id: ID,
            category: "simulation",
            summary: "Measurement script: runs its analysis cards (.tran, .ac, .dc, .op, .noise, .four) and evaluates its SPICE .meas statements (rise time, delay, bandwidth, average, RMS, integral, value at a time, expressions of results …), each tested against LOW= and HIGH= if given. A .meas without an analysis card of its kind looks at the last result.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "script": run_script, "temp": sim::temp_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "passed": { "type": "boolean", "description": "Everything was measured and is within its limits" },
                    "failed": { "type": "array", "items": { "type": "string" }, "description": "Names of those that were not" },
                    "results": { "type": "array", "items": { "type": "object", "properties": {
                        "name": { "type": "string" },
                        "line": { "type": "integer", "description": "Line in the script" },
                        "domain": { "type": "string", "description": "op, tran, dc, ac, noise or four" },
                        "value": { "type": ["number", "null"] },
                        "unit": { "type": "string", "description": "V, s, W …; empty when it has none or it is not known" },
                        "low": { "type": ["number", "null"] },
                        "high": { "type": ["number", "null"] },
                        "ok": { "type": "boolean" },
                        "error": { "type": ["string", "null"], "description": "Why there is no value" },
                        "marks": { "type": "array", "description": "Points of the curves it found, or that the results it is computed from did (x, y, signal)" }
                    } } }
                }
            }),
            handler: run,
        },
        CommandSpec {
            id: "sim.set_measure_script",
            category: "simulation",
            summary: "Keep a measurement script with the document, for sim.measure (undoable; an empty script removes it). It is checked, not run.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["script"],
                "properties": { "script": script },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "measures": { "type": "array", "items": { "type": "string" }, "description": "Names, in order" },
                    "analyses": { "type": "integer" }
                }
            }),
            handler: set_script,
        },
    ]
}

/// Reads a script; errors name its line.
pub fn parse(text: &str) -> Result<Script> {
    measure::parse(text).map_err(|e| {
        EngineError::InvalidParams(match e {
            SpiceError::Parse { line, message } => format!("script line {line}: {message}"),
            other => other.to_string(),
        })
    })
}

/// The script of `p`, or the document's own.
pub(super) fn script_of(s: &Session, p: &Value) -> Result<Script> {
    let text = match p.get("script").and_then(Value::as_str) {
        Some(t) => t,
        None => &s.doc.measure_script,
    };
    let script = parse(text)?;
    if script.measures.is_empty() {
        return Err(EngineError::InvalidParams(
            "there is nothing to measure: the script needs a line such as `.meas tran top MAX v(out)`".into(),
        ));
    }
    Ok(script)
}

fn set_script(s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_param(p, "script")?;
    let script = parse(text)?;
    s.doc.measure_script = if text.trim().is_empty() {
        String::new()
    } else {
        text.to_owned()
    };
    let names: Vec<&str> = script.measures.iter().map(|m| m.name.as_str()).collect();
    Ok(json!({ "measures": names, "analyses": script.runs.len() }))
}

/// Results of an analysis that a later one of its kind replaced.
#[derive(Default)]
struct Replaced {
    op: Option<OpResult>,
    tran: Option<TranResult>,
    dc: Option<DcSweepResult>,
    ac: Option<AcResult>,
    noise: Option<NoiseResult>,
    four: Option<FourierResult>,
}

impl Replaced {
    fn data(&self, domain: Domain, swept: Swept) -> Option<Data<'_>> {
        match domain {
            Domain::Op => self.op.as_ref().map(Data::Op),
            Domain::Tran => self.tran.as_ref().map(Data::Tran),
            Domain::Dc => self.dc.as_ref().map(|r| Data::Dc(r, swept)),
            Domain::Ac => self.ac.as_ref().map(Data::Ac),
            Domain::Noise => self.noise.as_ref().map(Data::Noise),
            Domain::Four => self.four.as_ref().map(Data::Four),
        }
    }
}

/// The last result of a kind.
fn last(s: &Session, domain: Domain, swept: Swept) -> Option<Data<'_>> {
    match domain {
        Domain::Op => s.last_op.as_ref().map(Data::Op),
        Domain::Tran => s.last_tran.as_ref().map(Data::Tran),
        Domain::Dc => s.last_dc.as_ref().map(|r| Data::Dc(r, swept)),
        Domain::Ac => s.last_ac.as_ref().map(Data::Ac),
        Domain::Noise => s.last_noise.as_ref().map(Data::Noise),
        Domain::Four => s.last_fourier.as_ref().map(Data::Four),
    }
}

/// The curve of `signal`, named as in a `.meas` statement (`vdb(out)`),
/// in the last result of its kind; `None` when there is none.
pub fn trace(s: &Session, domain: Domain, signal: &str) -> Option<Trace> {
    measure::trace(signal, &last(s, domain, Swept::Other)?).ok()
}

/// What a `.dc` card of this document sweeps.
fn swept(s: &Session, source: &str) -> Swept {
    if source.eq_ignore_ascii_case(crate::TEMP_SWEEP) {
        return Swept::Temperature;
    }
    let Ok(sch) = s.doc.schematic.flat() else {
        return Swept::Other;
    };
    let part = sch
        .components
        .values()
        .find(|c| c.reference.eq_ignore_ascii_case(source));
    match part.map(|c| c.kind) {
        Some(ComponentKind::VoltageSource) => Swept::Voltage,
        Some(ComponentKind::CurrentSource) => Swept::Current,
        Some(ComponentKind::Resistor) => Swept::Resistance,
        _ => Swept::Other,
    }
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let whole = s.control.clone();
    let out = run_script(s, p, &whole);
    s.control = whole;
    out
}

fn run_script(s: &mut Session, p: &Value, whole: &crate::RunControl) -> Result<Value> {
    let script = script_of(s, p)?;
    let temp = script
        .temp
        .or_else(|| p.get("temp").and_then(Value::as_f64));
    let domain = |k: usize| script.runs.get(k).map(|r| Domain::of(&r.directive));
    let specs: Vec<CommandSpec> = sim::specs()
        .into_iter()
        .chain(noise::specs())
        .chain(fourier::specs())
        .collect();
    let mut replaced: Vec<Replaced> = Vec::new();
    for (k, r) in script.runs.iter().enumerate() {
        replaced.push(Replaced::default());
        // The last run of a kind stays in the session, for the plots.
        let before = (0..k).rev().find(|j| domain(*j) == domain(k));
        if let Some(old) = before.and_then(|j| replaced.get_mut(j)) {
            match domain(k) {
                Some(Domain::Op) => old.op = s.last_op.take(),
                Some(Domain::Tran) => old.tran = s.last_tran.take(),
                Some(Domain::Dc) => old.dc = s.last_dc.take(),
                Some(Domain::Ac) => old.ac = s.last_ac.take(),
                Some(Domain::Noise) => old.noise = s.last_noise.take(),
                Some(Domain::Four) => old.four = s.last_fourier.take(),
                None => {}
            }
        }
        let named = str::to_owned;
        let call = spice_io::suggestion(&r.directive, &named, &named);
        let id = call.get("command").and_then(Value::as_str).unwrap_or("");
        let mut params = call.get("params").cloned().unwrap_or_else(|| json!({}));
        if let Some(t) = temp {
            super::step::put(&mut params, "temp", json!(t));
        }
        if id == "sim.run_tran" {
            // The curves come from the full result.
            super::step::put(&mut params, "max_points", json!(2));
        }
        let spec = specs
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| EngineError::UnknownCommand(id.to_owned()))?;
        crate::schema::validate(&spec.input_schema, &params)
            .map_err(|e| EngineError::InvalidParams(format!("script line {}: {e}", r.line)))?;
        s.control = whole.part(k, script.runs.len());
        (spec.handler)(s, &params)?;
    }
    let outcomes = {
        let s = &*s;
        measure::evaluate(&script, &|m| {
            let old = m.run.and_then(|k| replaced.get(k));
            let swept = m.run.and_then(|k| match &script.runs.get(k)?.directive {
                Directive::Dc(d) => Some(swept(s, &d.source)),
                _ => None,
            });
            let swept = swept.unwrap_or(Swept::Other);
            let data = old.and_then(|o| o.data(m.domain, swept));
            let data = data.or_else(|| last(s, m.domain, swept));
            data.ok_or_else(|| measure::missing(m.domain))
        })
    };
    let out = to_json(&outcomes)?;
    s.last_measure = Some(outcomes);
    Ok(out)
}

fn to_json(outcomes: &[Outcome]) -> Result<Value> {
    let failed: Vec<&str> = outcomes
        .iter()
        .filter(|o| !o.ok)
        .map(|o| o.name.as_str())
        .collect();
    Ok(json!({
        "passed": failed.is_empty(),
        "failed": failed,
        "results": super::to_json(&outcomes)?
    }))
}

/// Measurement `name` of the last script, an error when there is none of
/// that name.
pub(super) fn outcome<'s>(run: &'s Session, name: &str) -> Result<&'s Outcome> {
    let all = run.last_measure.as_deref().unwrap_or(&[]);
    all.iter().find(|o| o.name == name).ok_or_else(|| {
        let known: Vec<&str> = all.iter().map(|o| o.name.as_str()).collect();
        EngineError::InvalidParams(format!(
            "unknown measurement {name:?}; the script has {}",
            known.join(", ")
        ))
    })
}

/// Its value; NaN when it could not be measured.
pub(super) fn value(run: &Session, name: &str) -> Result<f64> {
    Ok(outcome(run, name)?.value.unwrap_or(f64::NAN))
}
