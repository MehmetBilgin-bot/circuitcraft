//! Hierarchical sheets: creating, renaming, listing and removing sheets,
//! and moving parts into a new one.

use super::str_param;
use crate::registry::CommandSpec;
use crate::{Result, Session};
use cc_doc::{Schematic, Sheet};
use serde_json::{Value, json};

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
