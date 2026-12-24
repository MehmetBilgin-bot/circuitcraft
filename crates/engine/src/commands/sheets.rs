//! Hierarchical sheets: creating, renaming, listing and removing sheets,
//! and moving parts into a new one.

use super::str_param;
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::{Component, OwnValues, Program, Schematic, Sheet};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Most places listed per sheet.
const MAX_LISTED: usize = 256;

fn pin_names_schema(side: &str) -> Value {
    json!({
        "type": "array", "maxItems": 256,
        "items": { "type": "string", "maxLength": cc_doc::schematic::MAX_BUS_NAME_LEN },
        "description": format!("Port names for the {side} side of the sheet's blocks, top to bottom; a bus name (D[0..7]) is one pin for all its lines.")
    })
}

fn pins_schema() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

pub fn specs() -> Vec<CommandSpec> {
    let name = json!({ "type": "string", "maxLength": 64, "description": "Sheet name: letters, digits, _ - + # (stored in lower case)." });
    vec![
        CommandSpec {
            id: "schematic.add_sheet",
            category: "schematic",
            summary: "Create an empty schematic sheet with ports. A block opens it (schematic.add_component kind=sheet, value=its name), any number of times; draw on it with the `sheet` parameter of the schematic commands. Ground and power ports are the same net on every sheet, other net names are local to a sheet, and a sheet_port joins its net to the block's pin of that name.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": {
                    "name": name,
                    "left": pin_names_schema("left"),
                    "right": pin_names_schema("right")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "name": { "type": "string" }, "pins": pins_schema() } }),
            handler: add_sheet,
        },
        CommandSpec {
            id: "schematic.make_sheet",
            category: "schematic",
            summary: "Move components onto a new sheet and put a block in their place: wires that leave the group go through ports, connectivity stays exactly the same.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["refs", "name"],
                "properties": {
                    "refs": {
                        "type": "array",
                        "maxItems": cc_doc::schematic::MAX_COMPONENTS,
                        "items": { "type": "string", "maxLength": 32 }
                    },
                    "name": name
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": {
                "name": { "type": "string" }, "ref": { "type": "string" }, "pins": pins_schema(),
                "moved": { "type": "integer" }
            } }),
            handler: make_sheet,
        },
        CommandSpec {
            id: "schematic.rename_sheet",
            category: "schematic",
            summary: "Rename a sheet; its blocks follow.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name", "new_name"],
                "properties": { "name": name, "new_name": name },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "name": { "type": "string" } } }),
            handler: rename_sheet,
        },
        CommandSpec {
            id: "schematic.remove_sheet",
            category: "schematic",
            summary: "Delete a sheet that no block opens, with everything on it.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": { "name": name },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "string" } } }),
            handler: remove_sheet,
        },
        CommandSpec {
            id: "schematic.list_sheets",
            category: "schematic",
            summary: "List the sheets below the top sheet: their pins, the blocks that open them (stage/SH1 = block SH1 on sheet stage), every place in the design as a path (SH1.SH2) and what is on them.",
            mutates: false,
            input_schema: super::no_params(),
            output_schema: json!({
                "type": "object",
                "properties": { "sheets": { "type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "pins": { "type": "array", "items": { "type": "object", "properties": {
                            "name": { "type": "string" }, "side": { "type": "string", "enum": ["left", "right"] } } } },
                        "used_by": { "type": "array", "items": { "type": "string" } },
                        "places": { "type": "array", "items": { "type": "string" } },
                        "components": { "type": "integer" }
                    }
                } } }
            }),
            handler: list_sheets,
        },
        CommandSpec {
            id: "schematic.list_own_values",
            category: "schematic",
            summary: "List the parts that differ from their sheet in one place of it (set with schematic.set_value, schematic.set_footprint, schematic.toggle or mcu.flash on a path such as SH1.R1): what each block says (`own`, null = the sheet's part has it and this one has not) and what the sheet has instead.",
            mutates: false,
            input_schema: super::no_params(),
            output_schema: json!({
                "type": "object",
                "properties": { "parts": { "type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "ref": { "type": "string", "description": "Path of the part from the sheet its block is on." },
                        "on": { "type": ["string", "null"], "description": "The sheet that block is on, null = the top sheet; there the values are for every place of that sheet." },
                        "kind": { "type": "string" },
                        "own": { "type": "object" },
                        "sheet": { "type": "object" }
                    }
                } } }
            }),
            handler: list_own_values,
        },
        CommandSpec {
            id: "schematic.clear_own_values",
            category: "schematic",
            summary: "Let a part inside a sheet block follow its sheet again (ref SH1.R1), or every part behind a block (ref SH1): one field, or all of them.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": cc_doc::schematic::MAX_PATH_LEN },
                    "field": { "type": "string", "maxLength": 32, "description": "value, source, footprint, program or a parameter's name; all if omitted." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "cleared": { "type": "array", "items": { "type": "string" } } } }),
            handler: clear_own_values,
        },
    ]
}

fn pins_of(sch: &Schematic, name: &str) -> Vec<String> {
    sch.sheets
        .get(name)
        .map(|s| s.pins().iter().map(|p| p.name.to_owned()).collect())
        .unwrap_or_default()
}

fn add_sheet(s: &mut Session, p: &Value) -> Result<Value> {
    let side = |key: &str| -> Vec<&str> {
        p.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    };
    let sheet = Sheet::with_ports(&side("left"), &side("right"))?;
    let name = s.doc.schematic.add_sheet(str_param(p, "name")?, sheet)?;
    Ok(json!({ "name": name, "pins": pins_of(&s.doc.schematic, &name) }))
}

fn make_sheet(s: &mut Session, p: &Value) -> Result<Value> {
    let refs: Vec<String> = p
        .get("refs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let made = crate::sheets::make_sheet(&mut s.doc.schematic, &refs, str_param(p, "name")?)?;
    Ok(json!({
        "name": made.name,
        "ref": made.reference,
        "pins": pins_of(&s.doc.schematic, &made.name),
        "moved": made.moved,
    }))
}

fn rename_sheet(s: &mut Session, p: &Value) -> Result<Value> {
    let name = s
        .doc
        .schematic
        .rename_sheet(str_param(p, "name")?, str_param(p, "new_name")?)?;
    Ok(json!({ "name": name }))
}

fn remove_sheet(s: &mut Session, p: &Value) -> Result<Value> {
    let name = s.doc.schematic.remove_sheet(str_param(p, "name")?)?;
    Ok(json!({ "removed": name }))
}

fn list_sheets(s: &mut Session, _p: &Value) -> Result<Value> {
    Ok(json!({ "sheets": summary(&s.doc.schematic) }))
}

/// The fields of `values`, with what `c` (the part as its sheet has it)
/// says about them. A program is told by its kind and length.
fn own_json(values: &OwnValues, c: &Component) -> (Value, Value) {
    let program = |p: &Option<Program>| match p {
        Some(Program::Asm { text }) => json!({ "format": "asm", "bytes": text.len() }),
        Some(Program::Hex { text }) => json!({ "format": "hex", "bytes": text.len() }),
        None => Value::Null,
    };
    let (mut own, mut sheet) = (serde_json::Map::new(), serde_json::Map::new());
    let mut put = |k: &str, a: Value, b: Value| {
        own.insert(k.to_owned(), a);
        sheet.insert(k.to_owned(), b);
    };
    if let Some(v) = &values.value {
        put("value", json!(v), json!(c.value));
    }
    if let Some(v) = &values.source {
        put("source", json!(v), json!(c.source));
    }
    if let Some(f) = &values.footprint {
        put("footprint", json!(f.name), json!(c.footprint));
        put("pins", json!(f.pad_map), json!(c.pad_map));
    }
    if let Some(p) = &values.program {
        put("program", program(p), program(&c.program));
    }
    if !values.params.is_empty() {
        let theirs: BTreeMap<&String, Option<&f64>> =
            values.params.keys().map(|k| (k, c.params.get(k))).collect();
        put("params", json!(values.params), json!(theirs));
    }
    (Value::Object(own), Value::Object(sheet))
}

fn list_own_values(s: &mut Session, _p: &Value) -> Result<Value> {
    let parts: Vec<Value> = s
        .doc
        .schematic
        .own_values()
        .map(|o| {
            let (own, sheet) = own_json(o.values, o.sheet_part);
            json!({
                "ref": format!("{}.{}", o.block, o.part),
                "on": o.sheet,
                "kind": o.sheet_part.kind.as_str(),
                "own": own,
                "sheet": sheet,
            })
        })
        .collect();
    Ok(json!({ "parts": parts }))
}

fn clear_own_values(s: &mut Session, p: &Value) -> Result<Value> {
    let field = p.get("field").and_then(Value::as_str);
    let r = str_param(p, "ref")?;
    let cleared = s.doc.schematic.clear_own(r, field)?;
    if cleared.is_empty() {
        return Err(EngineError::InvalidParams(match field {
            Some(f) => format!("{r} has no {f} of its own"),
            None => format!("{r} has no values of its own"),
        }));
    }
    Ok(json!({ "cleared": cleared }))
}

/// The sheets of `sch` as `schematic.list_sheets` returns them.
pub fn summary(sch: &Schematic) -> Vec<Value> {
    sch.sheets
        .iter()
        .map(|(name, sheet)| {
            let pins: Vec<Value> = sheet
                .pins()
                .iter()
                .map(|p| json!({ "name": p.name, "side": if p.right { "right" } else { "left" } }))
                .collect();
            json!({
                "name": name,
                "pins": pins,
                "used_by": sch.sheet_users(name),
                "places": sch.sheet_instances(name, MAX_LISTED),
                "components": sheet.components.values().filter(|c| !c.kind.is_net_symbol()).count(),
            })
        })
        .collect()
}
