use super::{no_params, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::ComponentKind;
use cc_pcb_geom::drc::run_drc;
use cc_pcb_geom::erc::{ErcFinding, ErcNet, ErcPin, PinKind, run_erc};
use serde_json::{Value, json};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "design.inspect",
            category: "design",
            summary: "Summarise the document: components of the top sheet (or of `sheet` on its own), nets, the other sheets, revision, undo history and cached results.",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({ "type": "object" }),
            handler: inspect,
        },
        CommandSpec {
            id: "design.net_topology",
            category: "design",
            summary: "List nets with their member pins (exact connectivity through every sheet; a part inside sheet block SH1 is SH1.R1), optionally for one net.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "net": { "type": "string", "maxLength": 200 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "nets": { "type": "array" }, "unconnected": { "type": "array" } } }),
            handler: net_topology,
        },
        CommandSpec {
            id: "design.bom",
            category: "design",
            summary: "Bill of materials: parts grouped by kind, value and parameters (net symbols never; sources only with include_sources), as rows and CSV; with `path` the CSV is written to that file.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "include_sources": { "type": "boolean", "description": "Also list sources and controlled sources (default false)." },
                    "lang": { "type": "string", "enum": cc_i18n::Lang::ALL.map(|l| l.code()), "description": "Language of the CSV captions and descriptions (default en)." },
                    "separator": { "type": "string", "enum": [",", ";", "\t"], "description": "CSV separator (default ,; spreadsheets set to a decimal comma expect ;)." },
                    "path": { "type": "string", "maxLength": 4096, "description": "Write the CSV (UTF-8 with a byte order mark) to this file instead of returning it." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "rows": { "type": "array" }, "lines": { "type": "integer" }, "parts": { "type": "integer" },
                    "csv": { "type": "string" }, "path": { "type": "string" }, "bytes": { "type": "integer" }
                }
            }),
            handler: bom,
        },
        CommandSpec {
            id: "verify.erc",
            category: "verification",
            summary: "Electrical rule check on the schematic netlist (unconnected pins, missing ground, ...).",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({ "type": "object", "properties": { "findings": { "type": "array" } } }),
            handler: erc,
        },
        CommandSpec {
            id: "verify.drc",
            category: "verification",
            summary: "Design rule check on the board against its rules (pcb.set_rules), each limit overridable here: copper clearance and shorts, board-edge clearance, trace width, annular rings, overlapping parts and parts off the board. Also counts the connections still unrouted.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "min_clearance_mm": { "type": "number", "exclusiveMinimum": 0 },
                    "min_trace_width_mm": { "type": "number", "exclusiveMinimum": 0 },
                    "edge_clearance_mm": { "type": "number", "minimum": 0 },
                    "min_annular_ring_mm": { "type": "number", "minimum": 0 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "passed": { "type": "boolean" }, "violations": { "type": "array" }, "unrouted": { "type": "integer" } } }),
            handler: drc,
        },
    ]
}

fn inspect(s: &mut Session, _p: &Value) -> Result<Value> {
    let comps: Vec<Value> = s
        .doc
        .schematic
        .components
        .values()
        .map(|c| {
            let mut v = json!({ "ref": c.reference, "kind": c.kind.as_str(), "value": c.value, "source": c.source });
            if !c.own.is_empty()
                && let Some(o) = v.as_object_mut()
            {
                o.insert("own".into(), json!(c.own.keys().collect::<Vec<_>>()));
            }
            v
        })
        .collect();
    let nets: Vec<Value> = s
        .doc
        .schematic
        .flat()?
        .nets()
        .iter()
        .map(|n| json!({ "name": n.name, "pins": n.pins.iter().map(ToString::to_string).collect::<Vec<_>>() }))
        .collect();
    Ok(json!({
        "title": s.doc.title,
        "revision": s.revision,
        "components": comps,
        "nets": nets,
        "sheets": super::sheets::summary(&s.doc.schematic),
        "board": { "traces": s.doc.board.traces.len(), "placements": s.doc.board.placements.len() },
        "undo": s.history.undo_labels(),
        "can_redo": s.history.can_redo(),
        "cached_results": { "op": s.last_op.is_some(), "tran": s.last_tran.is_some() },
    }))
}

fn net_topology(s: &mut Session, p: &Value) -> Result<Value> {
    let want = p.get("net").and_then(Value::as_str);
    let flat = s.doc.schematic.flat()?;
    let nets: Vec<Value> = flat
        .nets()
        .into_iter()
        .filter(|n| want.is_none_or(|w| w.eq_ignore_ascii_case(&n.name)))
        .map(|n| json!({ "name": n.name, "pins": n.pins.iter().map(ToString::to_string).collect::<Vec<_>>() }))
        .collect();
    if let (Some(w), true) = (want, nets.is_empty()) {
        return Err(EngineError::InvalidParams(format!("no net named {w:?}")));
    }
    let unconnected: Vec<String> = flat
        .unconnected_pins()
        .iter()
        .chain(&s.doc.schematic.unwired_sheet_pins())
        .map(ToString::to_string)
        .collect();
    Ok(json!({ "nets": nets, "unconnected": unconnected }))
}

fn erc(s: &mut Session, _p: &Value) -> Result<Value> {
    let flat = s.doc.schematic.flat()?;
    let sch = &*flat;
    let nets: Vec<ErcNet> = sch
        .nets()
        .into_iter()
        .map(|n| ErcNet {
            name: n.name,
            pins: n
                .pins
                .into_iter()
                .map(|p| {
                    let c = sch.components.get(&p.component);
                    let kind = match c.map(|c| c.kind) {
                        Some(ComponentKind::Ground) => PinKind::Ground,
                        Some(k) if k.names_net() => {
                            if c.and_then(|c| c.value.as_deref())
                                .is_some_and(cc_doc::schematic::is_ground_name)
                            {
                                PinKind::Ground
                            } else {
                                PinKind::Label
                            }
                        }
                        _ => PinKind::Passive,
                    };
                    ErcPin {
                        component: p.component,
                        pin: p.pin,
                        kind,
                    }
                })
                .collect(),
        })
        .collect();
    // An unused throw of a changeover switch or relay is not a mistake.
    let unconnected: Vec<String> = sch
        .unconnected_pins()
        .iter()
        .filter(|p| {
            !sch.components
                .get(&p.component)
                .is_some_and(|c| c.kind.optional_pins().contains(&p.pin.as_str()))
        })
        .map(ToString::to_string)
        .chain(
            s.doc
                .schematic
                .unwired_sheet_pins()
                .iter()
                .map(ToString::to_string),
        )
        .collect();
    let mut findings = run_erc(&nets, &unconnected);
    // Slips in drawing buses, sheet by sheet (a stored sheet once).
    let sch = &s.doc.schematic;
    let mut slips = super::buses::slips(sch, "");
    for (name, _) in sch.placed_sheets() {
        slips.extend(super::buses::slips(
            &sch.open_sheet(&name)?,
            &format!("{name}/"),
        ));
    }
    findings.extend(slips.into_iter().map(|(rule, message)| ErcFinding {
        severity: "warning".into(),
        rule: rule.into(),
        message,
    }));
    Ok(
        json!({ "passed": findings.iter().all(|f| f.severity != "error"), "findings": to_json(&findings)? }),
    )
}

fn drc(s: &mut Session, p: &Value) -> Result<Value> {
    let mut rules = s.doc.board.rules.clone();
    let mm = |k: &str| {
        p.get(k)
            .and_then(Value::as_f64)
            .map(cc_math::units::Nm::from_mm)
            .transpose()
    };
    let to_err = |e: cc_math::MathError| EngineError::InvalidParams(e.to_string());
    if let Some(v) = mm("min_clearance_mm").map_err(to_err)? {
        rules.min_clearance = v;
    }
    if let Some(v) = mm("min_trace_width_mm").map_err(to_err)? {
        rules.min_trace_width = v;
    }
    if let Some(v) = mm("edge_clearance_mm").map_err(to_err)? {
        rules.edge_clearance = v;
    }
    if let Some(v) = mm("min_annular_ring_mm").map_err(to_err)? {
        rules.min_annular_ring = v;
    }
    let max = cc_pcb_geom::board::MAX_RULE;
    for v in [
        rules.min_clearance,
        rules.min_trace_width,
        rules.edge_clearance,
        rules.min_annular_ring,
    ] {
        if v.0 < 0 || v.0 > max.0 {
            return Err(EngineError::InvalidParams(format!(
                "rule limits must lie between 0 and {} mm",
                max.to_mm()
            )));
        }
    }
    let violations = run_drc(&s.doc.board, &rules);
    let unrouted = cc_pcb_geom::ratsnest::ratsnest(&s.doc.board).len();
    Ok(json!({
        "passed": violations.is_empty(),
        "violations": to_json(&violations)?,
        "unrouted": unrouted,
    }))
}

/// `lang` parameter (default English).
pub fn lang_param(p: &Value) -> Result<cc_i18n::Lang> {
    match p.get("lang").and_then(Value::as_str) {
        None => Ok(cc_i18n::Lang::En),
        Some(code) => cc_i18n::Lang::from_code(code)
            .ok_or_else(|| EngineError::InvalidParams(format!("unknown language `{code}`"))),
    }
}

fn bom(s: &mut Session, p: &Value) -> Result<Value> {
    let include = p
        .get("include_sources")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cat = cc_i18n::Catalog::new(lang_param(p)?);
    let sep = match p.get("separator").and_then(Value::as_str) {
        None | Some(",") => ',',
        Some(";") => ';',
        Some("\t") => '\t',
        Some(other) => {
            return Err(EngineError::InvalidParams(format!(
                "separator must be `,`, `;` or a tab, not `{other}`"
            )));
        }
    };
    let lines = crate::bom::lines(&*s.doc.schematic.flat()?, include);
    let describe = |k: ComponentKind| crate::print::describe(&cat, k);
    let captions = crate::bom::Captions {
        item: cat.t("bom.item"),
        quantity: cat.t("bom.quantity"),
        references: cat.t("bom.references"),
        value: cat.t("bom.value"),
        footprint: cat.t("bom.footprint"),
        description: cat.t("bom.description"),
        parameters: cat.t("bom.parameters"),
    };
    let csv = crate::bom::csv(&lines, &captions, &describe, sep);
    let rows: Vec<Value> = lines
        .iter()
        .map(|l| {
            json!({
                "item": l.item,
                "quantity": l.quantity(),
                "references": l.references,
                "kind": l.kind.as_str(),
                "description": describe(l.kind),
                "value": l.value,
                "footprint": l.footprint,
                "parameters": l.parameters,
            })
        })
        .collect();
    let parts: usize = lines.iter().map(crate::bom::BomLine::quantity).sum();
    let mut out = serde_json::Map::new();
    out.insert("rows".into(), json!(rows));
    out.insert("lines".into(), json!(lines.len()));
    out.insert("parts".into(), json!(parts));
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        // A byte order mark tells spreadsheets the file is UTF-8.
        let text = format!("\u{FEFF}{csv}");
        std::fs::write(path, &text).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
        out.insert("path".into(), json!(path));
        out.insert("bytes".into(), json!(text.len()));
    } else {
        out.insert("csv".into(), json!(csv));
    }
    Ok(Value::Object(out))
}
