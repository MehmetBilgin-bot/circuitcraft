//! `schematic.*_mosfet_model*` commands: SPICE `NMOS`/`PMOS` model cards
//! (foundry BSIM3v3 and BSIM4 decks, levels 1 and 3) kept in the document, for MOSFET
//! parts whose value names one.

use super::str_param;
use crate::{CommandSpec, EngineError, Result, Session};
use cc_doc::MosModelDef;
use cc_doc::schematic::MAX_SUBCIRCUIT_TEXT;
use cc_spice_core::Channel;
use cc_spice_core::netlist::{MosModelCards, mos_models};
use serde_json::{Value, json};

pub fn specs() -> Vec<CommandSpec> {
    let model = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "channel": { "type": "string", "enum": ["nmos", "pmos"] },
            "level": { "type": "integer", "description": "SPICE level: 1, 3, 49 for BSIM3v3 (also written as 8) or 54 for BSIM4 (also written as 14)." },
            "bins": { "type": "integer", "description": "Size bins of a binned model (nch.1, nch.2 ...), 0 for one card." },
            "replaced": { "type": "boolean" },
            "used_by": { "type": "array", "items": { "type": "string" } },
            "text": { "type": "string" }
        }
    });
    vec![
        CommandSpec {
            id: "schematic.define_mosfet_model",
            category: "schematic",
            summary: "Store SPICE NMOS/PMOS .model cards (BSIM3v3 LEVEL=8/49, BSIM4 LEVEL=14/54, or LEVEL 1/3; binned models too) in the document, so nmos/pmos/nmos4/pmos4 parts can use one by naming it as their value.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["text"],
                "properties": {
                    "text": { "type": "string", "maxLength": MAX_SUBCIRCUIT_TEXT, "description": "SPICE model text: .model cards with the .param and .func cards they need. Models of other types are left out." },
                    "name": { "type": "string", "maxLength": 64, "description": "Store only this model (default: every NMOS and PMOS model of the text)." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "models": { "type": "array", "items": model.clone() } } }),
            handler: define,
        },
        CommandSpec {
            id: "schematic.remove_mosfet_model",
            category: "schematic",
            summary: "Delete a stored MOSFET model that no part uses.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": { "name": { "type": "string", "maxLength": 64 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "string" } } }),
            handler: remove,
        },
        CommandSpec {
            id: "schematic.list_mosfet_models",
            category: "schematic",
            summary: "List the stored MOSFET models with their channel, SPICE level, number of size bins and the parts that use them.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "include_text": { "type": "boolean", "description": "Also return each model text." } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "models": { "type": "array", "items": model } } }),
            handler: list,
        },
    ]
}

fn entry(m: &MosModelCards) -> serde_json::Map<String, Value> {
    let channel = match m.channel {
        Channel::N => "nmos",
        Channel::P => "pmos",
    };
    [
        ("name", json!(m.name)),
        ("channel", json!(channel)),
        ("level", json!(m.level)),
        ("bins", json!(m.bins)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn define(s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_param(p, "text")?;
    if text.len() > MAX_SUBCIRCUIT_TEXT {
        return Err(EngineError::InvalidParams(format!(
            "model text longer than {MAX_SUBCIRCUIT_TEXT} bytes"
        )));
    }
    let mut models = mos_models(text)?;
    if let Some(name) = p.get("name").and_then(Value::as_str) {
        let name = name.trim().to_ascii_lowercase();
        models.retain(|m| m.name == name);
        if models.is_empty() {
            return Err(EngineError::InvalidParams(format!(
                "the text has no NMOS or PMOS .model card named {name:?}"
            )));
        }
    }
    if models.is_empty() {
        return Err(EngineError::InvalidParams(
            "the text has no NMOS or PMOS .model card".into(),
        ));
    }
    let mut out = Vec::with_capacity(models.len());
    for m in models {
        let mut e = entry(&m);
        let def = MosModelDef {
            p_channel: m.channel == Channel::P,
            level: m.level,
            text: m.text,
        };
        let replaced = s.doc.schematic.define_mos_model(&m.name, def)?;
        e.insert("replaced".into(), json!(replaced));
        out.push(Value::Object(e));
    }
    Ok(json!({ "models": out }))
}

fn remove(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name")?;
    s.doc.schematic.remove_mos_model(name)?;
    Ok(json!({ "removed": name.trim().to_ascii_lowercase() }))
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let with_text = p
        .get("include_text")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let sch = &s.doc.schematic;
    let mut out = Vec::with_capacity(sch.mos_models.len());
    for (name, def) in &sch.mos_models {
        let mut e = mos_models(&def.text)?
            .iter()
            .find(|m| m.name == *name)
            .map(entry)
            .unwrap_or_default();
        e.insert("name".into(), json!(name));
        e.insert("used_by".into(), json!(sch.mos_model_users(name)));
        if with_text {
            e.insert("text".into(), json!(def.text));
        }
        out.push(Value::Object(e));
    }
    Ok(json!({ "models": out }))
}
