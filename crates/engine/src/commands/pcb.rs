//! Board commands: the footprint library, footprint assignment, bringing
//! the board up to date with the schematic and placing parts. Lengths in
//! parameters and answers are millimetres; board y points up.

use super::{f64_param, no_params, str_param, to_json};
use crate::pcb::{self, geom_err};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_math::geom::Point;
use cc_math::units::Nm;
use cc_pcb_geom::board::Board;
use cc_pcb_geom::drc::run_drc;
use cc_pcb_geom::footprint::{self, CATALOGUE, PATTERNS};
use cc_pcb_geom::ratsnest::ratsnest;
use cc_pcb_geom::stackup::Layer;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Largest board coordinate accepted, in millimetres (one metre).
pub const MAX_COORD_MM: f64 = 1000.0;

fn mm_schema(desc: &str) -> Value {
    json!({ "type": "number", "minimum": -MAX_COORD_MM, "maximum": MAX_COORD_MM, "description": desc })
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "pcb.footprints",
            category: "pcb",
            summary: "The footprint library: every footprint with its pads, size and description, and the parametric families; with `name`, that footprint in full (pads, silkscreen, courtyard).",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "name": { "type": "string", "maxLength": footprint::MAX_NAME } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "footprints": { "type": "array" }, "patterns": { "type": "array" }, "footprint": { "type": "object" } } }),
            handler: footprints,
        },
        CommandSpec {
            id: "schematic.set_footprint",
            category: "schematic",
            summary: "Choose a part's footprint (`default` for its kind's, empty to keep it off the board) and optionally which pad each pin lands on (`pins`: pin → pad). A path (SH1.R1) means the part in that place of its sheet alone.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["ref", "footprint"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 200 },
                    "footprint": { "type": "string", "maxLength": footprint::MAX_NAME },
                    "pins": {
                        "type": "object",
                        "maxProperties": cc_doc::schematic::MAX_PAD_MAP,
                        "additionalProperties": { "type": "string", "maxLength": 32 }
                    }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" }, "footprint": {}, "pins": { "type": "object" } } }),
            handler: set_footprint,
        },
        CommandSpec {
            id: "pcb.update_from_schematic",
            category: "pcb",
            summary: "Bring the board up to date with the schematic: add parts that have a footprint (laid out like the schematic, without overlaps), remove deleted ones, update footprints, values and pad nets. Placed parts keep their place.",
            mutates: true,
            input_schema: no_params(),
            output_schema: json!({ "type": "object", "properties": { "added": { "type": "array" }, "removed": { "type": "array" }, "changed": { "type": "array" }, "problems": { "type": "array" } } }),
            handler: update_from_schematic,
        },
        CommandSpec {
            id: "pcb.arrange",
            category: "pcb",
            summary: "Place every part again like the schematic, without overlaps; with fit_outline (default true) the board outline is fitted around them.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "properties": { "fit_outline": { "type": "boolean" } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: arrange,
        },
        CommandSpec {
            id: "pcb.place",
            category: "pcb",
            summary: "Move, turn or flip one part: x/y of its origin in mm, rotation 0/90/180/270 (counter-clockwise from the top), side top or bottom.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 200 },
                    "x": mm_schema("Origin x in mm."),
                    "y": mm_schema("Origin y in mm (up)."),
                    "rotation": { "type": "integer", "enum": [0, 90, 180, 270] },
                    "side": { "type": "string", "enum": ["top", "bottom"] }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: place,
        },
        CommandSpec {
            id: "pcb.move",
            category: "pcb",
            summary: "Move parts by dx/dy millimetres.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["refs", "dx", "dy"],
                "properties": {
                    "refs": { "type": "array", "maxItems": 4096, "minItems": 1, "items": { "type": "string", "maxLength": 200 } },
                    "dx": mm_schema("Shift right in mm."),
                    "dy": mm_schema("Shift up in mm.")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: move_parts,
        },
        CommandSpec {
            id: "pcb.set_outline",
            category: "pcb",
            summary: "Make the board a rectangle: width × height mm from its lower-left corner x/y (default 0, 0).",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["width", "height"],
                "properties": {
                    "width": { "type": "number", "minimum": 1, "maximum": MAX_COORD_MM },
                    "height": { "type": "number", "minimum": 1, "maximum": MAX_COORD_MM },
                    "x": mm_schema("Lower-left x in mm."),
                    "y": mm_schema("Lower-left y in mm.")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: set_outline,
        },
        CommandSpec {
            id: "pcb.inspect",
            category: "pcb",
            summary: "The board: outline, parts with their pads and nets (board coordinates in mm), traces, vias and copper pours, the ratsnest of connections still to make, and design-rule violations.",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "outline": { "type": "array" }, "placements": { "type": "array" },
                    "airwires": { "type": "array" }, "violations": { "type": "array" }
                }
            }),
            handler: inspect,
        },
    ]
}

fn mm(v: Nm) -> f64 {
    (v.to_mm() * 1e6).round() / 1e6
}

fn nm(p: &Value, key: &str) -> Result<Option<Nm>> {
    match p.get(key) {
        None => Ok(None),
        Some(_) => {
            let v = f64_param(p, key)?;
            Nm::from_mm(v)
                .map(Some)
                .map_err(|e| EngineError::InvalidParams(format!("{key}: {e}")))
        }
    }
}

fn footprint_summary(name: &str) -> Option<Value> {
    let fp = footprint::by_name(name).ok()?;
    let size = fp
        .courtyard
        .map(|r| json!([mm(Nm(r.max.x.0 - r.min.x.0)), mm(Nm(r.max.y.0 - r.min.y.0))]));
    Some(json!({
        "name": fp.name,
        "description": fp.description,
        "pads": fp.pad_names(),
        "smd": fp.is_smd(),
        "size_mm": size,
    }))
}

fn footprints(_s: &mut Session, p: &Value) -> Result<Value> {
    if let Some(name) = p.get("name").and_then(Value::as_str) {
        let fp = footprint::by_name(name).map_err(geom_err)?;
        return Ok(json!({ "footprint": to_json(&fp)? }));
    }
    let list: Vec<Value> = CATALOGUE
        .iter()
        .filter_map(|n| footprint_summary(n))
        .collect();
    Ok(json!({ "footprints": list, "patterns": PATTERNS }))
}

fn set_footprint(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let name = str_param(p, "footprint")?.trim();
    let pins: BTreeMap<String, String> = p
        .get("pins")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let sch = &s.doc.schematic;
    let c = sch
        .component_at(r)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
    if !pcb::can_have_footprint(c.kind) {
        return Err(EngineError::InvalidParams(format!(
            "{r} is a {} symbol, not a part on the board",
            c.kind.as_str()
        )));
    }
    let mut next = c.into_owned();
    next.pad_map = pins;
    next.footprint = if name.eq_ignore_ascii_case("default") {
        None
    } else if name.is_empty() {
        Some(String::new())
    } else {
        Some(footprint::by_name(name).map_err(geom_err)?.name)
    };
    let resolved = pcb::footprint_name(&next);
    let map = match &resolved {
        Some(n) => {
            let fp = footprint::by_name(n).map_err(geom_err)?;
            pcb::pad_map(sch, &next, &fp)?
        }
        None if !next.pad_map.is_empty() => {
            return Err(EngineError::InvalidParams(format!(
                "{r} has no footprint, so pins cannot be mapped to pads"
            )));
        }
        None => BTreeMap::new(),
    };
    // `SH1.R1` changes the part in that place alone.
    s.doc.schematic.edit_part(r, |sch, r| {
        if let Some(slot) = sch.components.get_mut(r) {
            *slot = next;
        }
        Ok::<_, EngineError>(())
    })?;
    Ok(json!({ "ref": r, "footprint": resolved, "pins": map }))
}

fn update_from_schematic(s: &mut Session, _p: &Value) -> Result<Value> {
    let report = pcb::update_board(&mut s.doc);
    let problems: Vec<Value> = report
        .problems
        .iter()
        .map(|(r, e)| json!({ "ref": r, "error": e }))
        .collect();
    Ok(json!({
        "added": report.added,
        "removed": report.removed,
        "changed": report.changed,
        "problems": problems,
        "outline_fitted": report.outline_fitted,
        "placements": s.doc.board.placements.len(),
    }))
}

fn arrange(s: &mut Session, p: &Value) -> Result<Value> {
    if s.doc.board.placements.is_empty() {
        return Err(EngineError::InvalidParams(
            "the board has no parts yet: run pcb.update_from_schematic first".into(),
        ));
    }
    let fit = p
        .get("fit_outline")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    pcb::arrange(&mut s.doc, fit);
    Ok(json!({ "placements": s.doc.board.placements.len(), "outline": outline_mm(&s.doc.board) }))
}

fn place(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let (x, y) = (nm(p, "x")?, nm(p, "y")?);
    let part = s
        .doc
        .board
        .placement_mut(r)
        .ok_or_else(|| EngineError::InvalidParams(format!("{r} is not on the board")))?;
    if let Some(x) = x {
        part.at.x = x;
    }
    if let Some(y) = y {
        part.at.y = y;
    }
    if let Some(rot) = p.get("rotation").and_then(Value::as_u64) {
        part.rotation = u16::try_from(rot % 360).unwrap_or(0);
    }
    match p.get("side").and_then(Value::as_str) {
        Some("top") => part.layer = Layer::TopCopper,
        Some("bottom") => part.layer = Layer::BottomCopper,
        _ => {}
    }
    Ok(placement_json(part))
}

fn move_parts(s: &mut Session, p: &Value) -> Result<Value> {
    let (dx, dy) = (
        nm(p, "dx")?.unwrap_or_default(),
        nm(p, "dy")?.unwrap_or_default(),
    );
    let refs: Vec<&str> = p
        .get("refs")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for r in &refs {
        let part = s
            .doc
            .board
            .placement_mut(r)
            .ok_or_else(|| EngineError::InvalidParams(format!("{r} is not on the board")))?;
        let lim = Nm::from_mm(MAX_COORD_MM).unwrap_or(Nm(i64::MAX)).0;
        let x = part.at.x.0.saturating_add(dx.0);
        let y = part.at.y.0.saturating_add(dy.0);
        if x.abs() > lim || y.abs() > lim {
            return Err(EngineError::InvalidParams(format!(
                "{r} would leave the ±{MAX_COORD_MM} mm area"
            )));
        }
        part.at = Point::new(Nm(x), Nm(y));
    }
    Ok(json!({ "moved": refs }))
}

fn set_outline(s: &mut Session, p: &Value) -> Result<Value> {
    let w = nm(p, "width")?.unwrap_or_default();
    let h = nm(p, "height")?.unwrap_or_default();
    let x = nm(p, "x")?.unwrap_or_default();
    let y = nm(p, "y")?.unwrap_or_default();
    s.doc.board.outline = Board::rect_outline(
        Point::new(x, y),
        Point::new(Nm(x.0.saturating_add(w.0)), Nm(y.0.saturating_add(h.0))),
    );
    Ok(json!({ "outline": outline_mm(&s.doc.board) }))
}

fn outline_mm(b: &Board) -> Vec<[f64; 2]> {
    b.outline.iter().map(|p| [mm(p.x), mm(p.y)]).collect()
}

fn placement_json(p: &cc_pcb_geom::board::Placement) -> Value {
    let pads: Vec<Value> = p
        .pads()
        .iter()
        .map(|d| json!({ "name": d.name, "net": d.net, "x": mm(d.at.x), "y": mm(d.at.y) }))
        .collect();
    json!({
        "ref": p.reference,
        "footprint": p.footprint.name,
        "value": p.value,
        "x": mm(p.at.x),
        "y": mm(p.at.y),
        "rotation": p.rotation,
        "side": if p.is_bottom() { "bottom" } else { "top" },
        "pads": pads,
    })
}

fn inspect(s: &mut Session, _p: &Value) -> Result<Value> {
    let b = &s.doc.board;
    let placements: Vec<Value> = b.placements.iter().map(placement_json).collect();
    let wires = ratsnest(b);
    let airwires: Vec<Value> = wires
        .iter()
        .map(|w| {
            json!({
                "net": w.net,
                "from": format!("{}.{}", w.from.0, w.from.1),
                "to": format!("{}.{}", w.to.0, w.to.1),
                "length_mm": (w.length() / 1e3).round() / 1e3,
            })
        })
        .collect();
    let total: f64 = wires.iter().map(|w| w.length()).sum::<f64>() / 1e6;
    let violations = to_json(&run_drc(b, &b.rules))?;
    let mut out = Map::new();
    out.insert("outline".into(), json!(outline_mm(b)));
    out.insert(
        "size_mm".into(),
        json!(
            b.outline_bounds()
                .map(|r| [mm(Nm(r.max.x.0 - r.min.x.0)), mm(Nm(r.max.y.0 - r.min.y.0))])
        ),
    );
    out.insert("placements".into(), Value::Array(placements));
    out.insert("airwires".into(), Value::Array(airwires));
    out.insert(
        "airwire_length_mm".into(),
        json!((total * 1e3).round() / 1e3),
    );
    out.insert("violations".into(), violations);
    let traces: Vec<Value> = b
        .traces
        .iter()
        .enumerate()
        .map(|(i, t)| {
            json!({
                "trace": i,
                "net": t.net,
                "layer": super::routing::layer_name(t.layer),
                "width_mm": mm(t.width),
                "points": t.points.iter().map(|q| [mm(q.x), mm(q.y)]).collect::<Vec<_>>(),
            })
        })
        .collect();
    let vias: Vec<Value> = b
        .vias
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!({
                "via": i, "net": v.net, "x": mm(v.at.x), "y": mm(v.at.y),
                "drill_mm": mm(v.drill), "diameter_mm": mm(v.diameter),
            })
        })
        .collect();
    out.insert("traces".into(), Value::Array(traces));
    out.insert("vias".into(), Value::Array(vias));
    let pours: Vec<Value> = b
        .pours
        .iter()
        .enumerate()
        .map(|(i, q)| {
            json!({
                "pour": i, "net": q.net, "layer": super::routing::layer_name(q.layer),
                "clearance_mm": mm(q.clearance), "pieces": q.fill.len(),
                "area_mm2": (cc_pcb_geom::pour::fill_area_mm2(&q.fill) * 100.0).round() / 100.0,
            })
        })
        .collect();
    out.insert("pours".into(), Value::Array(pours));
    Ok(Value::Object(out))
}
