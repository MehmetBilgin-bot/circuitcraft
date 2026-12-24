//! Live simulation (D40): a transient that advances in short segments
//! while the document may change between them, so a switch thrown by hand
//! acts at once, and parts report what they show (an LED's glow, a lamp's
//! filament, a motor's speed, a blown fuse, a pulled-in relay).
//!
//! Each segment continues the solver's checkpoint (`run_tran_segment`);
//! when the circuit's structure changes (a part or wire added) the run
//! starts again from the operating point at t = 0. The run lives in the
//! session, so each session has its own.

use super::f64_param;
use crate::registry::CommandSpec;
use crate::{EngineError, LiveRun, Result, Session};
use cc_doc::{Component, ComponentKind};
use cc_spice_core::{TranSpec, run_op, run_tran_with};
use serde_json::{Value, json};

/// Longest segment one `sim.live_advance` may simulate (seconds).
pub const MAX_LIVE_STEP: f64 = 1.0;
/// Internal steps per segment at most (the step control may add more).
const STEPS_PER_SEGMENT: f64 = 20.0;
/// LED current that counts as full brightness (A).
pub const LED_FULL_CURRENT: f64 = 20e-3;
/// Samples of the segment returned by default.
const DEFAULT_TRACE_POINTS: usize = 32;

pub fn specs() -> Vec<CommandSpec> {
    let indicators = json!({
        "type": "array",
        "description": "What each part shows: led {current, level 0..1 (1 = 20 mA, averaged over the segment: PWM dims it)}, lamp {current, level 0..1 = filament temperature, 1 at the rated power}, dc_motor {rpm}, fuse {blown}, arduino_uno and blue_pill {level 0..1 = share of the segment the board's LED (D13; PC13, lit when low) was on, serial (text sent since the last report, on the STM32 by the port in use) and serials (by port), pins (what drives each: high, low, pullup, pulldown, input), cycles, clock_hz, sleeping, notes (slips of the program the chip passes over in silence), beyond (pins that saw a voltage they do not take: pin, volts, limit)}, relay {energised}, switch/push_button {closed}, switch_spdt {position}, vswitch {closed}",
        "items": { "type": "object" }
    });
    vec![
        CommandSpec {
            id: "sim.live_start",
            category: "simulation",
            summary: "Starts a live simulation at t = 0 from the operating point; returns what each part shows. Advance it with sim.live_advance; switches thrown in between act at once.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "temp": { "type": "number", "minimum": cc_spice_core::TEMP_RANGE_C.start(),
                              "maximum": cc_spice_core::TEMP_RANGE_C.end(),
                              "description": "Circuit temperature in °C (default 27)" }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "time": { "type": "number" },
                    "indicators": indicators.clone(),
                    "values": { "type": "object", "additionalProperties": { "type": "number" } }
                }
            }),
            handler: live_start,
        },
        CommandSpec {
            id: "sim.live_advance",
            category: "simulation",
            summary: "Advances the live simulation by dt seconds with the document as it is now (a part or wire added restarts it at t = 0); returns the time, what each part shows, the last values and a short trace.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "required": ["dt"],
                "properties": {
                    "dt": { "type": "number", "exclusiveMinimum": 0, "maximum": MAX_LIVE_STEP,
                            "description": "Simulated time to advance, in seconds" },
                    "max_points": { "type": "integer", "minimum": 2, "maximum": 10000,
                                    "description": "Samples of this segment in trace (default 32)" },
                    "max_steps": { "type": "integer", "minimum": 1, "maximum": 1000000,
                                   "description": "End the segment early after this many solver steps, so that a fast circuit cannot hold up its caller (default: no limit); time tells how far it came" }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "time": { "type": "number" },
                    "restarted": { "type": "boolean" },
                    "partial": { "type": "boolean", "description": "max_steps ended the segment before dt" },
                    "indicators": indicators,
                    "values": { "type": "object", "additionalProperties": { "type": "number" } },
                    "trace": { "type": "object" }
                }
            }),
            handler: live_advance,
        },
        CommandSpec {
            id: "sim.live_stop",
            category: "simulation",
            summary: "Stops the live simulation; returns the time it reached.",
            mutates: false,
            input_schema: super::no_params(),
            output_schema: json!({
                "type": "object",
                "properties": { "stopped": { "type": "boolean" }, "time": { "type": "number" } }
            }),
            handler: live_stop,
        },
        CommandSpec {
            id: "schematic.toggle",
            category: "schematic",
            summary: "Throws a switch (closed 0 ↔ 1), presses or releases a push button (pressed 0 ↔ 1) or moves a changeover switch (position 1 ↔ 2); a running live simulation follows at once. A path (SH1.S1) means the switch in that place of its sheet alone.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 200 },
                    "state": { "type": "integer", "minimum": 0, "maximum": 2,
                               "description": "Set this state instead of flipping (0/1, or position 1/2)" }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": { "ref": { "type": "string" }, "param": { "type": "string" },
                                "state": { "type": "integer" } }
            }),
            handler: toggle,
        },
    ]
}

fn temp_of(p: &Value) -> Result<Option<f64>> {
    match p.get("temp") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .ok_or_else(|| EngineError::InvalidParams("temp must be a number (°C)".into())),
    }
}

fn circuit(s: &Session, temp: Option<f64>) -> Result<cc_spice_core::Circuit> {
    let mut c = crate::convert::to_circuit(&s.doc)?;
    if let Some(t) = temp {
        c.set_temperature(t)?;
    }
    Ok(c)
}

fn live_start(s: &mut Session, p: &Value) -> Result<Value> {
    let temp = temp_of(p)?;
    let sch = s.doc.schematic.flat()?;
    let c = circuit(s, temp)?;
    let mut op = run_op(&c)?;
    crate::boards::hide_inside(&sch, &mut op.branch_currents, true);
    crate::boards::hide_nodes(&sch, &mut op.node_voltages);
    let mut boards = crate::boards::Boards::new(&sch)?;
    let value = |name: &str| -> Option<f64> {
        let (kind, inner) = name.split_once('(')?;
        let inner = inner.strip_suffix(')')?;
        match kind {
            "v" => op.node_voltages.get(inner).copied(),
            _ => op.branch_currents.get(inner).copied(),
        }
    };
    let mut indicators = indicators(&sch, &value, &value, &|_| None);
    indicators.extend(board_indicators(&mut boards));
    let mut values = serde_json::Map::new();
    for (k, v) in &op.node_voltages {
        values.insert(format!("v({k})"), json!(v));
    }
    for (k, v) in &op.branch_currents {
        values.insert(format!("i({k})"), json!(v));
    }
    s.live = Some(LiveRun {
        checkpoint: None,
        temp,
        boards,
    });
    Ok(json!({ "time": 0.0, "indicators": indicators, "values": values }))
}

fn live_advance(s: &mut Session, p: &Value) -> Result<Value> {
    let dt = f64_param(p, "dt")?;
    if !(dt > 0.0 && dt <= MAX_LIVE_STEP) {
        return Err(EngineError::InvalidParams(format!(
            "dt must be in (0, {MAX_LIVE_STEP}] s, got {dt}"
        )));
    }
    let max_points = p
        .get("max_points")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(DEFAULT_TRACE_POINTS);
    let Some(run) = s.live.as_ref() else {
        return Err(EngineError::InvalidParams(
            "no live simulation is running: call sim.live_start first".into(),
        ));
    };
    let temp = run.temp;
    let sch = s.doc.schematic.flat()?;
    let c = circuit(s, temp)?;
    // A changed structure or program cannot continue the old state.
    let same_boards = run.boards.fits(&sch);
    let from = run
        .checkpoint
        .as_ref()
        .filter(|k| same_boards && k.fits(&c));
    // The boards run on a copy: a failed segment leaves the run as it was.
    let mut boards = if from.is_some() || (same_boards && run.checkpoint.is_none()) {
        run.boards.clone()
    } else {
        crate::boards::Boards::new(&sch)?
    };
    let restarted = run.checkpoint.is_some() && from.is_none();
    let t0 = from.map_or(0.0, |k| k.time());
    let spec = TranSpec {
        tstep: dt / STEPS_PER_SEGMENT,
        tstop: t0 + dt,
        max_steps: p
            .get("max_steps")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok()),
        ..TranSpec::default()
    };
    let (mut result, checkpoint) = run_tran_with(&c, &spec, from, boards.devices())?;
    crate::boards::tidy(&sch, &mut result.signals);
    let value = |name: &str| result.signals.get(name).and_then(|v| v.last().copied());
    let flag = |name: &str| checkpoint.flag(name);
    let mean = |name: &str| mean(&result.time, result.signals.get(name)?);
    let mut indicators = indicators(&sch, &value, &mean, &flag);
    indicators.extend(board_indicators(&mut boards));
    let values: serde_json::Map<String, Value> = result
        .signals
        .iter()
        .filter_map(|(k, v)| v.last().map(|x| (k.clone(), json!(x))))
        .collect();
    let trace = super::sim::decimated(&result, None, max_points);
    let time = checkpoint.time();
    s.live = Some(LiveRun {
        checkpoint: Some(checkpoint),
        temp,
        boards,
    });
    Ok(json!({
        "time": time,
        "restarted": restarted,
        "partial": time < spec.tstop * (1.0 - 1e-9),
        "indicators": indicators,
        "values": values,
        "trace": trace
    }))
}

/// Mean of a sampled signal over time. Each step counts with the value at
/// its end: the first sample is what the previous segment ended with, so a
/// switch thrown in between leaves no trace of the old state.
fn mean(time: &[f64], values: &[f64]) -> Option<f64> {
    let last = values.last().copied()?;
    let span = time.last()? - time.first()?;
    if span <= 0.0 {
        return Some(last);
    }
    let area: f64 = time
        .windows(2)
        .zip(values.iter().skip(1))
        .filter_map(|(t, v)| match (t, v) {
            ([t0, t1], v) => Some((t1 - t0) * v),
            _ => None,
        })
        .sum();
    Some(area / span)
}

/// The microcontroller boards' reports in the form of [`indicators`].
fn board_indicators(boards: &mut crate::boards::Boards) -> Vec<Value> {
    boards
        .report()
        .into_iter()
        .map(|(r, mut v)| {
            if let Value::Object(m) = &mut v {
                m.insert("ref".into(), json!(r));
            }
            v
        })
        .collect()
}

fn live_stop(s: &mut Session, _: &Value) -> Result<Value> {
    let run = s.live.take();
    let time = run
        .as_ref()
        .and_then(|r| r.checkpoint.as_ref())
        .map_or(0.0, |k| k.time());
    Ok(json!({ "stopped": run.is_some(), "time": time }))
}

/// A part's numeric parameter as the simulation uses it.
fn param(c: &Component, name: &str) -> f64 {
    c.params
        .get(name)
        .copied()
        .or_else(|| crate::convert::component_default(c, name))
        .unwrap_or(0.0)
}

/// What each part shows, from a signal lookup (`v(n)`, `i(e)`), the same
/// averaged over the segment (what the eye sees of an LED), and the
/// discrete state of an element (switch energised, fuse melted).
fn indicators(
    sch: &cc_doc::Schematic,
    value: &dyn Fn(&str) -> Option<f64>,
    mean: &dyn Fn(&str) -> Option<f64>,
    flag: &dyn Fn(&str) -> Option<bool>,
) -> Vec<Value> {
    let mut out = Vec::new();
    for (r, c) in &sch.components {
        let low = r.to_ascii_lowercase();
        let entry = match c.kind {
            ComponentKind::Led => value(&format!("i({low})")).map(|i| {
                let seen = mean(&format!("i({low})")).unwrap_or(i);
                json!({ "ref": r, "kind": "led", "current": i,
                        "level": (seen / LED_FULL_CURRENT).clamp(0.0, 1.0) })
            }),
            ComponentKind::Lamp => value(&format!("v({low}.th)")).map(|th| {
                json!({ "ref": r, "kind": "lamp", "level": th.clamp(0.0, 1.0),
                        "current": value(&format!("i({low})")) })
            }),
            ComponentKind::DcMotor => value(&format!("v({low}.rpm)"))
                .map(|rpm| json!({ "ref": r, "kind": "dc_motor", "rpm": rpm })),
            ComponentKind::Fuse => Some(json!({ "ref": r, "kind": "fuse",
                "blown": flag(&low).unwrap_or(param(c, "blown") == 1.0) })),
            ComponentKind::Relay => flag(&format!("{low}.no"))
                .map(|on| json!({ "ref": r, "kind": "relay", "energised": on })),
            ComponentKind::Vswitch => {
                flag(&low).map(|on| json!({ "ref": r, "kind": "vswitch", "closed": on }))
            }
            ComponentKind::Switch => Some(json!({ "ref": r, "kind": "switch",
                "closed": param(c, "closed") == 1.0 })),
            ComponentKind::PushButton => Some(json!({ "ref": r, "kind": "push_button",
                "closed": param(c, "pressed") == 1.0 })),
            ComponentKind::SwitchSpdt => Some(json!({ "ref": r, "kind": "switch_spdt",
                "position": param(c, "position") })),
            _ => None,
        };
        out.extend(entry);
    }
    out
}

/// The parameter a hand-operated part toggles, with its two states.
pub fn toggle_param(kind: ComponentKind) -> Option<(&'static str, [f64; 2])> {
    match kind {
        ComponentKind::Switch => Some(("closed", [0.0, 1.0])),
        ComponentKind::PushButton => Some(("pressed", [0.0, 1.0])),
        ComponentKind::SwitchSpdt => Some(("position", [1.0, 2.0])),
        _ => None,
    }
}

fn toggle(s: &mut Session, p: &Value) -> Result<Value> {
    let path = super::str_param(p, "ref")?;
    let c = s
        .doc
        .schematic
        .component_at(path)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {path:?}")))?;
    let Some((name, [a, b])) = toggle_param(c.kind) else {
        return Err(EngineError::InvalidParams(format!(
            "{path} is a {}: only switches, push buttons and changeover switches toggle",
            c.kind.as_str()
        )));
    };
    let now = param(&c, name);
    let next = match p.get("state").and_then(Value::as_f64) {
        Some(v) if v == a || v == b => v,
        Some(v) => {
            return Err(EngineError::InvalidParams(format!(
                "{path}: {name} is {a} or {b}, got {v}"
            )));
        }
        None if now == a => b,
        None => a,
    };
    let sch = &mut s.doc.schematic;
    // A switch thrown back to the state on its sheet follows the sheet.
    if path.contains('.') {
        sch.clear_own(path, Some(name))?;
    }
    if sch
        .component_at(path)
        .is_none_or(|c| param(&c, name) != next)
    {
        sch.edit_part(path, |sch, r| sch.set_param(r, name, Some(next)))?;
    }
    Ok(json!({ "ref": path, "param": name, "state": next as i64 }))
}
