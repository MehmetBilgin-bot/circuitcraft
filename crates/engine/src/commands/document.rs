use super::{no_params, str_param};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::{ComponentKind, Document, PinRef, SourceWave};
use serde_json::{Value, json};

pub fn specs() -> Vec<CommandSpec> {
    let path = json!({
        "type": "object", "required": ["path"],
        "properties": { "path": { "type": "string", "maxLength": 4096 } },
        "additionalProperties": false
    });
    vec![
        CommandSpec {
            id: "document.new",
            category: "document",
            summary: "Replace the document with an empty one (undoable).",
            mutates: true,
            input_schema: json!({
                "type": "object", "properties": { "title": { "type": "string", "maxLength": 128 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: new_doc,
        },
        CommandSpec {
            id: "document.load_example",
            category: "document",
            summary: "Replace the document with a built-in example (rc_lowpass).",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": { "name": { "type": "string", "enum": ["rc_lowpass"] } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: load_example,
        },
        CommandSpec {
            id: "document.save",
            category: "document",
            summary: "Save the document as JSON to a file path.",
            mutates: false,
            input_schema: path.clone(),
            output_schema: json!({ "type": "object", "properties": { "bytes": { "type": "integer" } } }),
            handler: save,
        },
        CommandSpec {
            id: "document.open",
            category: "document",
            summary: "Open a CircuitCraft JSON document from a file path (undoable).",
            mutates: true,
            input_schema: path,
            output_schema: json!({ "type": "object" }),
            handler: open,
        },
        CommandSpec {
            id: "edit.undo",
            category: "edit",
            summary: "Undo the last document change.",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({ "type": "object", "properties": { "undone": { "type": "string" } } }),
            handler: undo,
        },
        CommandSpec {
            id: "edit.redo",
            category: "edit",
            summary: "Redo the last undone change.",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({ "type": "object", "properties": { "redone": { "type": "string" } } }),
            handler: redo,
        },
    ]
}

fn new_doc(s: &mut Session, p: &Value) -> Result<Value> {
    s.doc = Document::new(p.get("title").and_then(Value::as_str).unwrap_or("untitled"));
    Ok(json!({ "title": s.doc.title }))
}

/// Builds the RC low-pass example through the same schematic API the
/// `schematic.*` commands use.
pub fn rc_lowpass_doc() -> Result<Document> {
    let mut d = Document::new("RC low-pass example");
    let sch = &mut d.schematic;
    let step = SourceWave::Pulse {
        v1: 0.0,
        v2: 5.0,
        delay: 0.0,
        rise: 1e-9,
        fall: 1e-9,
        width: 1.0,
        period: 0.0,
    };
    sch.add_component(ComponentKind::VoltageSource, Some("V1"), None, Some(step))?;
    sch.set_param("V1", "ac_mag", Some(1.0))?;
    sch.add_component(ComponentKind::Resistor, Some("R1"), Some("1k".into()), None)?;
    sch.add_component(
        ComponentKind::Capacitor,
        Some("C1"),
        Some("1u".into()),
        None,
    )?;
    sch.add_component(ComponentKind::Ground, Some("GND1"), None, None)?;
    let pr = |c: &str, p: &str| PinRef {
        component: c.into(),
        pin: p.into(),
    };
    sch.connect(pr("V1", "1"), pr("R1", "1"), Some("in".into()))?;
    sch.connect(pr("R1", "2"), pr("C1", "1"), Some("out".into()))?;
    sch.connect(pr("C1", "2"), pr("GND1", "1"), None)?;
    sch.connect(pr("V1", "2"), pr("GND1", "1"), None)?;
    for (r, pos) in [
        ("V1", (0.0, 0.0)),
        ("R1", (10.0, -6.0)),
        ("C1", (20.0, 0.0)),
        ("GND1", (10.0, 8.0)),
    ] {
        if let Some(c) = sch.components.get_mut(r) {
            c.position = pos;
        }
    }
    Ok(d)
}

fn load_example(s: &mut Session, p: &Value) -> Result<Value> {
    match str_param(p, "name")? {
        "rc_lowpass" => s.doc = rc_lowpass_doc()?,
        other => {
            return Err(EngineError::InvalidParams(format!(
                "unknown example {other:?}"
            )));
        }
    }
    Ok(json!({ "title": s.doc.title, "components": s.doc.schematic.components.len() }))
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path")?;
    let text = s.doc.to_json()?;
    std::fs::write(path, &text).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
    Ok(json!({ "path": path, "bytes": text.len() }))
}

fn open(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path")?;
    let meta = std::fs::metadata(path).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
    if meta.len() > cc_doc::MAX_DOC_BYTES as u64 {
        return Err(EngineError::Io(format!("{path}: file too large")));
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
    s.doc = Document::from_json(&text)?;
    Ok(json!({ "title": s.doc.title, "components": s.doc.schematic.components.len() }))
}

fn undo(s: &mut Session, _p: &Value) -> Result<Value> {
    let current = s.doc.clone();
    let (label, prev) = s
        .history
        .undo(current)
        .ok_or_else(|| EngineError::InvalidParams("nothing to undo".into()))?;
    s.doc = prev;
    s.revision += 1;
    s.clear_results();
    Ok(json!({ "undone": label }))
}

fn redo(s: &mut Session, _p: &Value) -> Result<Value> {
    let current = s.doc.clone();
    let (label, next) = s
        .history
        .redo(current)
        .ok_or_else(|| EngineError::InvalidParams("nothing to redo".into()))?;
    s.doc = next;
    s.revision += 1;
    s.clear_results();
    Ok(json!({ "redone": label }))
}
