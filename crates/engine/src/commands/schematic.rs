use super::{str_param, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::{ComponentKind, PinRef, SourceWave};
use serde_json::{Value, json};

pub fn source_schema() -> Value {
    json!({
        "type": "object",
        "description": "Source waveform. type=dc {value}; pulse {v1,v2,delay,rise,fall,width,period}; sine {offset,amplitude,freq,delay,damping}",
        "required": ["type"],
        "properties": {
            "type": { "type": "string", "enum": ["dc", "pulse", "sine"] },
            "value": { "type": "number" },
            "v1": { "type": "number" }, "v2": { "type": "number" },
            "delay": { "type": "number", "minimum": 0 }, "rise": { "type": "number", "minimum": 0 },
            "fall": { "type": "number", "minimum": 0 }, "width": { "type": "number", "minimum": 0 },
            "period": { "type": "number", "minimum": 0 },
            "offset": { "type": "number" }, "amplitude": { "type": "number" },
            "freq": { "type": "number", "minimum": 0 }, "damping": { "type": "number" }
        },
        "additionalProperties": false
    })
}

pub fn params_schema() -> Value {
    json!({
        "type": "object",
        "description": "Numeric parameters: diode {is (A), n}; sources {ac_mag, ac_phase (deg)} for sim.run_ac",
        "properties": {
            "is": { "type": "number", "exclusiveMinimum": 0 },
            "n": { "type": "number", "minimum": 0.1, "maximum": 100 },
            "ac_mag": { "type": "number" },
            "ac_phase": { "type": "number" }
        },
        "additionalProperties": false
    })
}

fn apply_params(s: &mut Session, r: &str, p: &Value) -> Result<()> {
    if let Some(map) = p.get("params").and_then(Value::as_object) {
        for (k, v) in map {
            s.doc.schematic.set_param(r, k, v.as_f64())?;
        }
    }
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    let kinds: Vec<&str> = ComponentKind::ALL.iter().map(|k| k.as_str()).collect();
    vec![
        CommandSpec {
            id: "schematic.add_component",
            category: "schematic",
            summary: "Place a component (resistor, capacitor, inductor, voltage/current source, ground) on the schematic.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["kind"],
                "properties": {
                    "kind": { "type": "string", "enum": kinds },
                    "ref": { "type": "string", "maxLength": 32, "description": "Reference designator; auto-assigned if omitted." },
                    "value": { "type": "string", "maxLength": 64, "description": "Engineering value, e.g. \"4.7k\", \"100n\"; sources accept a DC value." },
                    "source": source_schema(),
                    "params": params_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": { "ref": { "type": "string" }, "pins": { "type": "array", "items": { "type": "string" } } }
            }),
            handler: add_component,
        },
        CommandSpec {
            id: "schematic.set_value",
            category: "schematic",
            summary: "Change a component's value, source waveform and/or numeric parameters (null removes a parameter).",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 32 },
                    "value": { "type": "string", "maxLength": 64 },
                    "source": source_schema(),
                    "params": {
                        "type": "object",
                        "properties": {
                            "is": { "type": ["number", "null"] }, "n": { "type": ["number", "null"] },
                            "ac_mag": { "type": ["number", "null"] }, "ac_phase": { "type": ["number", "null"] }
                        },
                        "additionalProperties": false
                    }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" }, "component": { "type": "object" } } }),
            handler: set_value,
        },
        CommandSpec {
            id: "schematic.connect",
            category: "schematic",
            summary: "Connect two component pins (\"R1.2\" to \"C1.1\"), optionally labelling the resulting net.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["a", "b"],
                "properties": {
                    "a": { "type": "string", "maxLength": 64, "description": "Pin reference COMPONENT.PIN" },
                    "b": { "type": "string", "maxLength": 64 },
                    "net": { "type": "string", "maxLength": 32, "description": "Optional net label" }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "net": { "type": "string" } } }),
            handler: connect,
        },
        CommandSpec {
            id: "schematic.remove_component",
            category: "schematic",
            summary: "Remove a component and every connection to it.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["ref"],
                "properties": { "ref": { "type": "string", "maxLength": 32 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "string" } } }),
            handler: remove_component,
        },
    ]
}

fn add_component(s: &mut Session, p: &Value) -> Result<Value> {
    let kind_str = str_param(p, "kind")?;
    let kind = ComponentKind::parse(kind_str).ok_or_else(|| {
        EngineError::InvalidParams(format!("unknown component kind {kind_str:?}"))
    })?;
    let source: Option<SourceWave> = match p.get("source") {
        Some(v) => Some(
            serde_json::from_value(v.clone())
                .map_err(|e| EngineError::InvalidParams(format!("source: {e}")))?,
        ),
        None => None,
    };
    if source.is_some() && !kind.is_source() {
        return Err(EngineError::InvalidParams(format!(
            "{kind_str} does not take a source waveform"
        )));
    }
    if kind.is_source() && source.is_none() && p.get("value").is_none() {
        return Err(EngineError::InvalidParams(format!(
            "{kind_str} needs either value or source"
        )));
    }
    let value = p.get("value").and_then(Value::as_str).map(str::to_owned);
    if let Some(v) = &value {
        cc_math::units::parse_si(v).map_err(|e| EngineError::InvalidParams(e.to_string()))?;
    }
    let r =
        s.doc
            .schematic
            .add_component(kind, p.get("ref").and_then(Value::as_str), value, source)?;
    apply_params(s, &r, p)?;
    let pins: Vec<String> = kind.pins().iter().map(|pin| format!("{r}.{pin}")).collect();
    Ok(json!({ "ref": r, "pins": pins }))
}

fn pin(p: &Value, key: &str) -> Result<PinRef> {
    let s = str_param(p, key)?;
    PinRef::parse(s).ok_or_else(|| {
        EngineError::InvalidParams(format!("{key}: expected COMPONENT.PIN, got {s:?}"))
    })
}

fn connect(s: &mut Session, p: &Value) -> Result<Value> {
    let (a, b) = (pin(p, "a")?, pin(p, "b")?);
    let net = p.get("net").and_then(Value::as_str).map(str::to_owned);
    s.doc.schematic.connect(a.clone(), b, net)?;
    let name = s
        .doc
        .schematic
        .nets()
        .into_iter()
        .find(|n| n.pins.contains(&a))
        .map(|n| n.name)
        .unwrap_or_default();
    Ok(json!({ "net": name }))
}

fn remove_component(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let c = s.doc.schematic.remove_component(r)?;
    to_json(&json!({ "removed": c.reference }))
}

fn set_value(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?.to_owned();
    let kind = s
        .doc
        .schematic
        .components
        .get(&r)
        .map(|c| c.kind)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
    if let Some(v) = p.get("value").and_then(Value::as_str) {
        if kind == ComponentKind::Ground {
            return Err(EngineError::InvalidParams("ground has no value".into()));
        }
        cc_math::units::parse_si(v).map_err(|e| EngineError::InvalidParams(e.to_string()))?;
        if let Some(c) = s.doc.schematic.components.get_mut(&r) {
            c.value = Some(v.to_owned());
        }
    }
    if let Some(src) = p.get("source") {
        if !kind.is_source() {
            return Err(EngineError::InvalidParams(format!("{r} is not a source")));
        }
        let w: SourceWave = serde_json::from_value(src.clone())
            .map_err(|e| EngineError::InvalidParams(format!("source: {e}")))?;
        if let Some(c) = s.doc.schematic.components.get_mut(&r) {
            c.source = Some(w);
        }
    }
    apply_params(s, &r, p)?;
    let comp = s
        .doc
        .schematic
        .components
        .get(&r)
        .map(to_json)
        .transpose()?;
    Ok(json!({ "ref": r, "component": comp }))
}
