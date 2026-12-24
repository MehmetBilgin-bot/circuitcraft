//! Buses: drawing and reshaping them, joining pins to their lines, and
//! listing what they carry.

use super::schematic::{pin, points_schema};
use super::str_param;
use crate::bus::{Route, connect};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::schematic::{MAX_BUS_NAME_LEN, MAX_BUS_WIDTH, bus_lines};
use cc_doc::{PinRef, Schematic};
use serde_json::{Value, json};

/// Longest pin reference (`SH1.` and a bus name).
const MAX_PIN: usize = 200;

pub fn specs() -> Vec<CommandSpec> {
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    let bus = json!({ "type": "string", "maxLength": 32, "description": "Reference of the bus, e.g. BUS1." });
    let name = json!({ "type": "string", "maxLength": MAX_BUS_NAME_LEN, "description": "The nets of the bus: a numbered range D[0..7] (D[7:0] is read too), a list SCK,MOSI,MISO, or both A[0..3],WR; at most 128 lines." });
    let points = |what: &str| {
        let mut s = points_schema(what);
        if let Some(o) = s.as_object_mut() {
            o.insert("maxItems".into(), json!(cc_doc::schematic::MAX_CORNERS + 1));
        }
        s
    };
    vec![
        CommandSpec {
            id: "schematic.add_bus",
            category: "schematic",
            summary: "Draw a bus, several nets in one thick line, through the given points. Its lines are ordinary nets of the sheet, joined by name like net labels: connect pins to them with schematic.connect_bus. Its ends, pins 1 and 2, wire all lines at once (schematic.connect, or `start`/`end` here) to a sheet block's pin with a bus name (a sheet_port called D[0..7]) or to another bus with as many lines; lines of the same name meet, else the first meets the first. schematic.set_value renames the bus with its entries.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["points"],
                "properties": {
                    "points": points("Points [[x, y], ...] of the bus in grid units, two or more; entries sit on its level and upright stretches."),
                    "name": name,
                    "ref": { "type": "string", "maxLength": 32, "description": "Reference designator; auto-assigned if omitted." },
                    "start": { "type": "string", "maxLength": MAX_PIN, "description": "Bus pin to wire to its first end, e.g. SH1.D[0..7]; without `name` the bus is called like it." },
                    "end": { "type": "string", "maxLength": MAX_PIN, "description": "Bus pin to wire to its last end." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": {
                "ref": { "type": "string" }, "name": { "type": "string" }, "lines": strings
            } }),
            handler: add_bus,
        },
        CommandSpec {
            id: "schematic.shape_bus",
            category: "schematic",
            summary: "Redraw a bus through other points; its entries stay where they are.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["bus", "points"],
                "properties": { "bus": bus, "points": points("New points [[x, y], ...] of the bus in grid units, two or more.") },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" } } }),
            handler: shape_bus,
        },
        CommandSpec {
            id: "schematic.connect_bus",
            category: "schematic",
            summary: "Connect pins to lines of a bus, each through a bus entry placed on the bus and a wire to it.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["bus", "pins"],
                "properties": {
                    "bus": bus,
                    "pins": { "type": "array", "maxItems": 256, "items": { "type": "string", "maxLength": MAX_PIN }, "description": "Pins COMPONENT.PIN, e.g. [\"U1.D2\", \"U1.D3\"]." },
                    "lines": { "type": "array", "maxItems": 256, "items": { "type": "string", "maxLength": MAX_BUS_NAME_LEN }, "description": "The line for each pin in order; a range such as D[0..3] stands for its lines. Without it: the lines called like the pins, else the least used lines in the bus's order." },
                    "at": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number", "minimum": -10000, "maximum": 10000 }, "description": "For a single pin: the point on the bus where its wire arrives." },
                    "corners": points("For a single pin: bend points of its wire, from the pin to the bus.")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "connected": { "type": "array", "items": {
                "type": "object",
                "properties": { "pin": { "type": "string" }, "line": { "type": "string" }, "entry": { "type": "string" } }
            } } } }),
            handler: connect_bus,
        },
        CommandSpec {
            id: "schematic.list_buses",
            category: "schematic",
            summary: "List the buses of the sheet with their lines, points, wired ends and entries (each with the pins wired to it), and drawing slips such as an entry that sits on no bus.",
            mutates: false,
            input_schema: super::no_params(),
            output_schema: json!({ "type": "object", "properties": {
                "buses": { "type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "ref": { "type": "string" }, "name": { "type": "string" }, "lines": strings,
                        "points": { "type": "array" }, "wired_to": strings,
                        "entries": { "type": "array", "items": { "type": "object", "properties": {
                            "ref": { "type": "string" }, "line": { "type": "string" }, "pins": strings
                        } } }
                    }
                } },
                "findings": strings
            } }),
            handler: list_buses,
        },
    ]
}

fn strings(p: &Value, key: &str) -> Option<Vec<String>> {
    let list = p.get(key)?.as_array()?;
    Some(
        list.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

fn point(v: &Value) -> Option<(f32, f32)> {
    let v = v.as_array()?;
    Some((v.first()?.as_f64()? as f32, v.get(1)?.as_f64()? as f32))
}

fn points(p: &Value, key: &str) -> Vec<(f32, f32)> {
    p.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(point).collect())
        .unwrap_or_default()
}

fn add_bus(s: &mut Session, p: &Value) -> Result<Value> {
    let end = |key: &str| p.get(key).map(|_| pin(p, key)).transpose();
    let (start, last) = (end("start")?, end("end")?);
    let sch = &mut s.doc.schematic;
    let given = p.get("name").and_then(Value::as_str).map(str::to_owned);
    let name = match given {
        Some(n) => n,
        None => match start.as_ref().or(last.as_ref()) {
            Some(at) => sch
                .bus_at(at)
                .map(str::to_owned)
                .ok_or_else(|| EngineError::InvalidParams(format!("{at} is no bus pin")))?,
            None => sch.free_bus_name(),
        },
    };
    let r = p.get("ref").and_then(Value::as_str);
    let r = sch.add_bus(r, &name, &points(p, "points"))?;
    for (own, other) in [("1", start), ("2", last)] {
        if let Some(other) = other {
            let own = PinRef {
                component: r.clone(),
                pin: own.into(),
            };
            sch.connect(own, other, None)?;
        }
    }
    let name = sch.components.get(&r).and_then(|c| c.value.clone());
    let lines = bus_lines(name.as_deref().unwrap_or_default());
    Ok(json!({ "ref": r, "name": name, "lines": lines }))
}

fn shape_bus(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "bus")?;
    s.doc.schematic.shape_bus(r, &points(p, "points"))?;
    Ok(json!({ "ref": r }))
}

fn connect_bus(s: &mut Session, p: &Value) -> Result<Value> {
    let pins = strings(p, "pins")
        .unwrap_or_default()
        .iter()
        .map(|t| {
            PinRef::parse(t).ok_or_else(|| {
                EngineError::InvalidParams(format!("pins: expected COMPONENT.PIN, got {t:?}"))
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let route = Route {
        at: p.get("at").and_then(point),
        corners: points(p, "corners"),
    };
    let lines = strings(p, "lines");
    let taps = connect(
        &mut s.doc.schematic,
        str_param(p, "bus")?,
        &pins,
        lines.as_deref(),
        &route,
    )?;
    let connected: Vec<Value> = taps
        .iter()
        .map(|t| json!({ "pin": t.pin.to_string(), "line": t.line, "entry": t.entry }))
        .collect();
    Ok(json!({ "connected": connected }))
}

fn list_buses(s: &mut Session, _p: &Value) -> Result<Value> {
    let sch = &s.doc.schematic;
    // Pins at the other end of the wires to `component`.
    let wired_to = |component: &str| -> Vec<String> {
        sch.connections
            .iter()
            .filter_map(|k| {
                if k.a.component == component {
                    Some(k.b.to_string())
                } else if k.b.component == component {
                    Some(k.a.to_string())
                } else {
                    None
                }
            })
            .collect()
    };
    let buses: Vec<Value> = sch
        .buses()
        .map(|b| {
            let entries: Vec<Value> = sch
                .entries_on(b)
                .iter()
                .map(|e| json!({ "ref": e.reference, "line": e.value, "pins": wired_to(&e.reference) }))
                .collect();
            json!({
                "ref": b.reference,
                "name": b.value,
                "lines": bus_lines(b.value.as_deref().unwrap_or_default()),
                "points": b.bus_points(),
                "wired_to": wired_to(&b.reference),
                "entries": entries,
            })
        })
        .collect();
    let findings: Vec<String> = slips(sch, "").into_iter().map(|(_, m)| m).collect();
    Ok(json!({ "buses": buses, "findings": findings, "max_lines": MAX_BUS_WIDTH }))
}

/// The drawing slips around the buses of `sch` as (rule, message), parts
/// called with `place` before their reference.
pub fn slips(sch: &Schematic, place: &str) -> Vec<(&'static str, String)> {
    use cc_doc::BusSlip as S;
    sch.bus_slips()
        .into_iter()
        .map(|slip| match slip {
            S::Loose { entry, line } => (
                "bus_entry_off_bus",
                format!("bus entry {place}{entry} ({line}) sits on no bus"),
            ),
            S::Foreign {
                entry,
                line,
                bus,
                name,
            } => (
                "bus_entry_line",
                format!("bus entry {place}{entry}: {line} is no line of bus {place}{bus} ({name})"),
            ),
            S::Touching { a, b } => (
                "buses_touch",
                format!("buses {place}{a} and {place}{b} touch but share no line"),
            ),
        })
        .collect()
}
