use super::{no_params, str_param};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::Document;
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
            summary: "Replace the document with a built-in teaching example; returns its suggested analysis.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": { "name": { "type": "string", "enum": crate::examples::NAMES } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: load_example,
        },
        CommandSpec {
            id: "document.list_examples",
            category: "document",
            summary: "List the built-in teaching examples with their suggested analysis.",
            mutates: false,
            input_schema: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output_schema: json!({ "type": "object", "properties": { "examples": { "type": "array" } } }),
            handler: list_examples,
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
            id: "document.export",
            category: "document",
            summary: "Return the document as CircuitCraft JSON text (no file access; used by the browser download).",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({
                "type": "object",
                "properties": { "json": { "type": "string" }, "bytes": { "type": "integer" } }
            }),
            handler: export,
        },
        CommandSpec {
            id: "document.import",
            category: "document",
            summary: "Replace the document with CircuitCraft JSON text (undoable; used by the browser upload).",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["json"],
                "properties": { "json": { "type": "string", "maxLength": cc_doc::MAX_DOC_BYTES } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: import,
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
fn load_example(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name")?;
    s.doc = crate::examples::build(name)?;
    let suggest =
        crate::examples::info(name).map(|i| json!({ "command": i.command, "params": i.params }));
    Ok(json!({
        "title": s.doc.title,
        "components": s.doc.schematic.components.len(),
        "suggested_analysis": suggest
    }))
}

fn list_examples(_s: &mut Session, _p: &Value) -> Result<Value> {
    let list: Vec<Value> = crate::examples::NAMES
        .iter()
        .filter_map(|n| crate::examples::info(n))
        .map(|i| {
            json!({
                "name": i.name,
                "title": i.title,
                "suggested_analysis": { "command": i.command, "params": i.params }
            })
        })
        .collect();
    Ok(json!({ "examples": list }))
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

fn export(s: &mut Session, _p: &Value) -> Result<Value> {
    let text = s.doc.to_json()?;
    Ok(json!({ "bytes": text.len(), "json": text }))
}

fn import(s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_param(p, "json")?;
    s.doc = Document::from_json(text)?;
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
