//! Copper pours and fabrication output: adding and removing pours, the
//! Gerber + Excellon package a board house needs, and the whole board as
//! one IPC-2581 file for fabrication and assembly.

use super::pcb::MAX_COORD_MM;
use super::routing::{layer_name, layer_param};
use super::{str_param, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_math::geom::Point;
use cc_math::units::Nm;
use cc_pcb_geom::board::{Board, CopperPour, MAX_ITEMS, MAX_POINTS, MAX_RULE};
use cc_pcb_geom::drc::run_drc;
use cc_pcb_geom::export::{self, FabLayer};
use cc_pcb_geom::ipc2581;
use cc_pcb_geom::pour::{fill_area_mm2, fill_pours};
use cc_pcb_geom::ratsnest::ratsnest;
use cc_pcb_geom::stackup::Layer;
use serde_json::{Value, json};
use std::fmt::Write as _;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "pcb.add_pour",
            category: "pcb",
            summary: "Add a copper pour (a ground plane, say) of one net on the top or bottom layer (default bottom), over the whole board or inside `points` ([x, y] mm). It keeps `clearance` mm (default the board's router clearance) from other nets and the edge rules from the board edge; the net's pads join it through four spokes. It is filled again whenever the board changes.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["net"],
                "properties": {
                    "net": { "type": "string", "maxLength": 200 },
                    "layer": { "type": "string", "enum": ["top", "bottom"] },
                    "clearance": { "type": "number", "exclusiveMinimum": 0, "maximum": MAX_RULE.to_mm() },
                    "points": {
                        "type": "array", "minItems": 3, "maxItems": MAX_POINTS,
                        "items": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number", "minimum": -MAX_COORD_MM, "maximum": MAX_COORD_MM } }
                    }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "pour": { "type": "integer" }, "pieces": { "type": "integer" }, "area_mm2": { "type": "number" } } }),
            handler: add_pour,
        },
        CommandSpec {
            id: "pcb.remove_pour",
            category: "pcb",
            summary: "Remove one copper pour by its number (as pcb.inspect lists them), or every pour when `pour` is left out.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "properties": { "pour": { "type": "integer", "minimum": 0 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "integer" } } }),
            handler: remove_pour,
        },
        CommandSpec {
            id: "pcb.export_fab",
            category: "pcb",
            summary: "Write the fabrication package: Gerber files (copper, solder mask and silkscreen of both sides, board outline), the Excellon drill file and a README, as a ZIP archive at `path` (or returned as base64 without one). Warns about unrouted connections and rule violations.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string", "maxLength": 4096 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "files": { "type": "array" }, "warnings": { "type": "array" }, "path": { "type": "string" }, "data_base64": { "type": "string" } } }),
            handler: export_fab,
        },
        CommandSpec {
            id: "pcb.export_ipc2581",
            category: "pcb",
            summary: "Write the whole board as one IPC-2581 revision C file (XML): stackup, copper with nets, solder mask, paste, silkscreen, holes, packages, part positions, netlist and bill of materials, for a board house or an assembler. It goes to `path`, or comes back as `xml` without one. `date` (UTC, 2026-05-17T09:30:00Z) and `revision` are written into the file; without a date it says 1980-01-01. Warns about unrouted connections, rule violations and a board that is behind the schematic.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "maxLength": 4096 },
                    "date": { "type": "string", "maxLength": 20 },
                    "revision": { "type": "string", "minLength": 1, "maxLength": 40 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": {
                "path": { "type": "string" }, "xml": { "type": "string" }, "bytes": { "type": "integer" },
                "layers": { "type": "array" }, "components": { "type": "integer" }, "packages": { "type": "integer" },
                "nets": { "type": "integer" }, "holes": { "type": "integer" }, "bom_lines": { "type": "integer" },
                "unrouted": { "type": "integer" }, "violations": { "type": "integer" }, "outdated": { "type": "integer" },
                "warnings": { "type": "array" }
            } }),
            handler: export_ipc2581,
        },
    ]
}

fn point(v: &Value, k: usize) -> Result<Point> {
    let bad =
        || EngineError::InvalidParams(format!("points[{k}] must be [x, y] in ±{MAX_COORD_MM} mm"));
    let xy = v.as_array().filter(|a| a.len() == 2).ok_or_else(bad)?;
    let mut c = xy.iter().map(|n| {
        n.as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD_MM)
            .and_then(|x| Nm::from_mm(x).ok())
            .ok_or_else(bad)
    });
    let x = c.next().ok_or_else(bad)??;
    let y = c.next().ok_or_else(bad)??;
    Ok(Point::new(x, y))
}

fn add_pour(s: &mut Session, p: &Value) -> Result<Value> {
    let net = str_param(p, "net")?.to_owned();
    let b = &s.doc.board;
    if !b
        .placements
        .iter()
        .any(|q| q.nets.values().any(|n| *n == net))
    {
        return Err(EngineError::InvalidParams(format!(
            "no pad on the board is on net {net:?}"
        )));
    }
    if b.pours.len() >= MAX_ITEMS {
        return Err(EngineError::InvalidParams(format!(
            "the board holds at most {MAX_ITEMS} pours"
        )));
    }
    let layer = layer_param(p)?.unwrap_or(Layer::BottomCopper);
    let outline: Vec<Point> = match p.get("points").and_then(Value::as_array) {
        Some(list) => list
            .iter()
            .enumerate()
            .map(|(k, v)| point(v, k))
            .collect::<Result<_>>()?,
        None => Vec::new(),
    };
    if outline.is_empty() && b.outline.len() < 3 {
        return Err(EngineError::InvalidParams(
            "the board has no outline yet: give the pour's `points` or set the board size".into(),
        ));
    }
    let clearance = match p.get("clearance").and_then(Value::as_f64) {
        Some(mm) => {
            Nm::from_mm(mm).map_err(|e| EngineError::InvalidParams(format!("clearance: {e}")))?
        }
        None => b.routing.clearance,
    };
    let clearance = Nm(clearance.0.max(b.rules.min_clearance.0));
    let board = &mut s.doc.board;
    board.pours.push(CopperPour {
        net: net.clone(),
        layer,
        outline,
        clearance,
        fill: Vec::new(),
    });
    fill_pours(board);
    let index = board.pours.len() - 1;
    let fill = board
        .pours
        .get(index)
        .map(|q| q.fill.as_slice())
        .unwrap_or_default();
    Ok(json!({
        "pour": index,
        "net": net,
        "layer": layer_name(layer),
        "clearance_mm": clearance.to_mm(),
        "pieces": fill.len(),
        "area_mm2": (fill_area_mm2(fill) * 100.0).round() / 100.0,
        "unrouted": ratsnest(board).len(),
    }))
}

fn remove_pour(s: &mut Session, p: &Value) -> Result<Value> {
    let board = &mut s.doc.board;
    let removed = match p.get("pour").and_then(Value::as_u64) {
        Some(i) => {
            let i = usize::try_from(i)
                .ok()
                .filter(|i| *i < board.pours.len())
                .ok_or_else(|| EngineError::InvalidParams(format!("no pour {i} on the board")))?;
            board.pours.remove(i);
            1
        }
        None => {
            if board.pours.is_empty() {
                return Err(EngineError::InvalidParams("the board has no pours".into()));
            }
            let n = board.pours.len();
            board.pours.clear();
            n
        }
    };
    fill_pours(board);
    Ok(json!({ "removed": removed, "unrouted": ratsnest(board).len() }))
}

/// The README of a fabrication package: what each file is.
fn readme(board: &Board, files: &[(String, String)]) -> String {
    let mut out = String::new();
    out.push_str("Fabrication files written by CircuitCraft.\n\n");
    if let Some(r) = board.outline_bounds() {
        let _ = writeln!(
            out,
            "Board: {:.2} x {:.2} mm, 2 copper layers, 1.6 mm FR-4.",
            (r.max.x.0 - r.min.x.0) as f64 / 1e6,
            (r.max.y.0 - r.min.y.0) as f64 / 1e6
        );
    }
    out.push_str("Gerber X2 (RS-274X), mm; drill file Excellon, mm, plated holes.\n\n");
    for (name, _) in files {
        let what = match name.as_str() {
            "copper_top.gbr" => "top copper",
            "copper_bottom.gbr" => "bottom copper",
            "soldermask_top.gbr" => "top solder mask (openings)",
            "soldermask_bottom.gbr" => "bottom solder mask (openings)",
            "silkscreen_top.gbr" => "top silkscreen",
            "silkscreen_bottom.gbr" => "bottom silkscreen",
            "outline.gbr" => "board outline (profile)",
            _ => "drill: plated through holes",
        };
        let _ = writeln!(out, "{name:24} {what}");
    }
    let holes = export::holes(board);
    let count: usize = holes.values().map(Vec::len).sum();
    let _ = writeln!(out, "\nHoles: {count} in {} sizes.", holes.len());
    out
}

/// Unrouted connections and rule violations, with a warning for each kind.
fn open_work(board: &Board) -> (usize, usize, Vec<String>) {
    let unrouted = ratsnest(board).len();
    let violations = run_drc(board, &board.rules).len();
    let mut warnings = Vec::new();
    if unrouted > 0 {
        warnings.push(format!("{unrouted} connections are not routed yet"));
    }
    if violations > 0 {
        warnings.push(format!("{violations} design rule violations (verify.drc)"));
    }
    (unrouted, violations, warnings)
}

fn export_ipc2581(s: &mut Session, p: &Value) -> Result<Value> {
    let text = |k: &str, default: &str| {
        let v = p.get(k).and_then(Value::as_str).unwrap_or(default);
        v.to_owned()
    };
    let job = ipc2581::Job {
        title: s.doc.title.clone(),
        revision: text("revision", "1"),
        date: text("date", ipc2581::NO_DATE),
        bom: crate::bom::board_lines(&*s.doc.schematic.flat()?),
    };
    let file = ipc2581::write(&s.doc.board, &job).map_err(crate::pcb::geom_err)?;
    let (unrouted, violations, mut warnings) = open_work(&s.doc.board);
    // The parts list follows the schematic, so say when the board does not.
    let report = crate::pcb::update_board(&mut s.doc.clone());
    let outdated = report.added.len() + report.removed.len() + report.changed.len();
    if outdated > 0 {
        warnings.push(format!(
            "{outdated} parts differ from the schematic (pcb.update_from_schematic)"
        ));
    }
    let mut out = serde_json::Map::new();
    out.insert("bytes".into(), json!(file.xml.len()));
    out.insert("layers".into(), json!(file.layers));
    out.insert("components".into(), json!(file.components));
    out.insert("packages".into(), json!(file.packages));
    out.insert("nets".into(), json!(file.nets));
    out.insert("holes".into(), json!(file.holes));
    out.insert("bom_lines".into(), json!(file.bom_lines));
    out.insert("unrouted".into(), json!(unrouted));
    out.insert("violations".into(), json!(violations));
    out.insert("outdated".into(), json!(outdated));
    out.insert("warnings".into(), json!(warnings));
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        std::fs::write(path, &file.xml).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
        out.insert("path".into(), json!(path));
    } else {
        out.insert("xml".into(), json!(file.xml));
    }
    Ok(Value::Object(out))
}

fn export_fab(s: &mut Session, p: &Value) -> Result<Value> {
    use base64::Engine as _;
    let board = &s.doc.board;
    let geom = |e| crate::pcb::geom_err(e);
    let mut files = export::fab_files(board).map_err(geom)?;
    files.push(("README.txt".to_owned(), readme(board, &files)));
    let (unrouted, violations, warnings) = open_work(board);
    let listed: Vec<Value> = files
        .iter()
        .map(|(n, t)| json!({ "name": n, "bytes": t.len() }))
        .collect();
    let bytes: Vec<(String, Vec<u8>)> = files
        .into_iter()
        .map(|(n, t)| (n, t.into_bytes()))
        .collect();
    let archive = crate::zip::zip(&bytes).map_err(EngineError::Unsupported)?;
    let mut out = serde_json::Map::new();
    out.insert("files".into(), Value::Array(listed));
    out.insert("warnings".into(), to_json(&warnings)?);
    out.insert("bytes".into(), json!(archive.len()));
    out.insert("unrouted".into(), json!(unrouted));
    out.insert("violations".into(), json!(violations));
    out.insert(
        "layers".into(),
        json!(
            FabLayer::ALL
                .iter()
                .map(|l| l.file_name())
                .collect::<Vec<_>>()
        ),
    );
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        std::fs::write(path, &archive).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
        out.insert("path".into(), json!(path));
    } else {
        let data = base64::engine::general_purpose::STANDARD.encode(&archive);
        out.insert("data_base64".into(), json!(data));
    }
    Ok(Value::Object(out))
}
