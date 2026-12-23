//! Copper commands: drawing traces and vias, deleting them, routing one
//! connection or the whole ratsnest, and the board's design rules.
//! Lengths are millimetres; board y points up.

use super::pcb::MAX_COORD_MM;
use super::{f64_param, no_params, str_param, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_math::geom::Point;
use cc_math::units::Nm;
use cc_pcb_geom::board::{Board, MAX_ITEMS, MAX_POINTS, MAX_RULE, PlacedPad, Trace, Via};
use cc_pcb_geom::copper::{layer_bit, nets_at};
use cc_pcb_geom::drc::{Violation, run_drc};
use cc_pcb_geom::ratsnest::ratsnest;
use cc_pcb_geom::route::{AutorouteSpec, RouteSpec, autoroute, joined_traces, route};
use cc_pcb_geom::stackup::Layer;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn rule_schema(desc: &str) -> Value {
    json!({ "type": "number", "exclusiveMinimum": 0, "maximum": MAX_RULE.to_mm(), "description": desc })
}

fn layer_schema() -> Value {
    json!({ "type": "string", "enum": ["top", "bottom"] })
}

fn layers_schema() -> Value {
    json!({ "type": "array", "minItems": 1, "maxItems": 2, "items": layer_schema() })
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "pcb.route_trace",
            category: "pcb",
            summary: "Draw a trace through `points` ([x, y] in mm) on the top or bottom copper. Its net comes from the copper at its ends unless `net` is given; width defaults to the board's trace width.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["points", "layer"],
                "properties": {
                    "points": {
                        "type": "array", "minItems": 2, "maxItems": MAX_POINTS,
                        "items": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number", "minimum": -MAX_COORD_MM, "maximum": MAX_COORD_MM } }
                    },
                    "layer": layer_schema(),
                    "width": rule_schema("Trace width in mm."),
                    "net": { "type": "string", "maxLength": 200 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "trace": { "type": "integer" }, "net": { "type": "string" }, "length_mm": { "type": "number" }, "violations": { "type": "array" } } }),
            handler: route_trace,
        },
        CommandSpec {
            id: "pcb.add_via",
            category: "pcb",
            summary: "Put a via (a plated hole joining top and bottom copper) at x/y mm. Its net comes from the copper there unless `net` is given; drill and diameter default to the board's.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number", "minimum": -MAX_COORD_MM, "maximum": MAX_COORD_MM },
                    "y": { "type": "number", "minimum": -MAX_COORD_MM, "maximum": MAX_COORD_MM },
                    "net": { "type": "string", "maxLength": 200 },
                    "drill": rule_schema("Drill diameter in mm."),
                    "diameter": rule_schema("Copper ring diameter in mm.")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "via": { "type": "integer" }, "net": { "type": "string" } } }),
            handler: add_via,
        },
        CommandSpec {
            id: "pcb.delete",
            category: "pcb",
            summary: "Delete traces and vias by their numbers (as pcb.inspect lists them).",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "traces": { "type": "array", "maxItems": MAX_ITEMS, "items": { "type": "integer", "minimum": 0 } },
                    "vias": { "type": "array", "maxItems": MAX_ITEMS, "items": { "type": "integer", "minimum": 0 } }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "traces": { "type": "integer" }, "vias": { "type": "integer" } } }),
            handler: delete,
        },
        CommandSpec {
            id: "pcb.unroute",
            category: "pcb",
            summary: "Remove the traces and vias of one net, or of every net when `net` is left out.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "properties": { "net": { "type": "string", "maxLength": 200 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "traces": { "type": "integer" }, "vias": { "type": "integer" } } }),
            handler: unroute,
        },
        CommandSpec {
            id: "pcb.route_connection",
            category: "pcb",
            summary: "Route a trace between two pads of one net (`from`/`to` like \"R1.2\"), around other nets' copper and inside the board edge. Without `layer` the bottom is tried first, then the top.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["from", "to"],
                "properties": {
                    "from": { "type": "string", "maxLength": 200 },
                    "to": { "type": "string", "maxLength": 200 },
                    "layer": layer_schema(),
                    "width": rule_schema("Trace width in mm.")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "trace": { "type": "integer" }, "layer": { "type": "string" }, "points": { "type": "array" } } }),
            handler: route_connection,
        },
        CommandSpec {
            id: "pcb.autoroute",
            category: "pcb",
            summary: "Route every connection of the ratsnest, shortest first, on the given layers (default bottom then top). Existing traces stay; connections with no free way are listed as failed.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "width": rule_schema("Trace width in mm."),
                    "clearance": rule_schema("Space kept to other nets in mm."),
                    "layers": layers_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "routed": { "type": "array" }, "failed": { "type": "array" }, "unrouted": { "type": "integer" }, "violations": { "type": "integer" } } }),
            handler: autoroute_cmd,
        },
        CommandSpec {
            id: "pcb.set_rules",
            category: "pcb",
            summary: "Set the board's design rules (minimum clearance, trace width, edge clearance, annular ring) and the defaults for new traces and vias, all in mm. Only the fields given change.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "min_clearance": rule_schema("Smallest gap between copper of different nets."),
                    "min_trace_width": rule_schema("Narrowest trace allowed."),
                    "edge_clearance": rule_schema("Smallest gap between copper and the board edge."),
                    "min_annular_ring": rule_schema("Least copper around a hole, each side."),
                    "trace_width": rule_schema("Width of new traces."),
                    "route_clearance": rule_schema("Gap the router keeps to other nets."),
                    "via_drill": rule_schema("Drill of new vias."),
                    "via_diameter": rule_schema("Copper diameter of new vias.")
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "rules": { "type": "object" }, "routing": { "type": "object" } } }),
            handler: set_rules,
        },
        CommandSpec {
            id: "pcb.rules",
            category: "pcb",
            summary: "The board's design rules and the defaults for new traces and vias (mm).",
            mutates: false,
            input_schema: no_params(),
            output_schema: json!({ "type": "object", "properties": { "rules": { "type": "object" }, "routing": { "type": "object" } } }),
            handler: rules,
        },
    ]
}

fn mm(v: Nm) -> f64 {
    (v.to_mm() * 1e6).round() / 1e6
}

fn mm_param(p: &Value, key: &str) -> Result<Option<Nm>> {
    match p.get(key) {
        None => Ok(None),
        Some(_) => {
            let v = f64_param(p, key)?;
            let n =
                Nm::from_mm(v).map_err(|e| EngineError::InvalidParams(format!("{key}: {e}")))?;
            Ok(Some(n))
        }
    }
}

fn rule_param(p: &Value, key: &str) -> Result<Option<Nm>> {
    let v = mm_param(p, key)?;
    if let Some(n) = v
        && (n.0 <= 0 || n.0 > MAX_RULE.0)
    {
        return Err(EngineError::InvalidParams(format!(
            "{key} must be above 0 and at most {} mm",
            MAX_RULE.to_mm()
        )));
    }
    Ok(v)
}

fn coord(v: &Value, what: &str) -> Result<Nm> {
    let x = v
        .as_f64()
        .ok_or_else(|| EngineError::InvalidParams(format!("{what} must be a number")))?;
    if !x.is_finite() || x.abs() > MAX_COORD_MM {
        return Err(EngineError::InvalidParams(format!(
            "{what} must lie within ±{MAX_COORD_MM} mm"
        )));
    }
    Nm::from_mm(x).map_err(|e| EngineError::InvalidParams(format!("{what}: {e}")))
}

pub fn layer_param(p: &Value) -> Result<Option<Layer>> {
    match p.get("layer").and_then(Value::as_str) {
        None => Ok(None),
        Some("top") => Ok(Some(Layer::TopCopper)),
        Some("bottom") => Ok(Some(Layer::BottomCopper)),
        Some(other) => Err(EngineError::InvalidParams(format!(
            "layer {other:?}: use top or bottom"
        ))),
    }
}

pub fn layer_name(l: Layer) -> &'static str {
    match l {
        Layer::BottomCopper => "bottom",
        Layer::InnerCopper(_) => "inner",
        _ => "top",
    }
}

fn check_room(b: &Board, traces: usize, vias: usize) -> Result<()> {
    if b.traces.len() + traces > MAX_ITEMS || b.vias.len() + vias > MAX_ITEMS {
        return Err(EngineError::InvalidParams(format!(
            "the board holds at most {MAX_ITEMS} traces and {MAX_ITEMS} vias"
        )));
    }
    Ok(())
}

/// Net names that some pad on the board carries.
fn board_nets(b: &Board) -> BTreeSet<String> {
    b.placements
        .iter()
        .flat_map(|p| p.nets.values().cloned())
        .collect()
}

fn known_net(b: &Board, net: &str) -> Result<()> {
    if board_nets(b).contains(net) {
        Ok(())
    } else {
        Err(EngineError::InvalidParams(format!(
            "no pad on the board is on net {net:?}"
        )))
    }
}

/// The net the copper at these points carries; an error when they touch
/// copper of two nets, or none.
fn net_of_ends(b: &Board, points: &[Point], layers: u64, what: &str) -> Result<String> {
    let mut nets = BTreeSet::new();
    for p in points {
        nets.extend(nets_at(b, *p, layers).0);
    }
    let mut it = nets.into_iter();
    match (it.next(), it.next()) {
        (Some(n), None) => Ok(n),
        (Some(a), Some(c)) => Err(EngineError::InvalidParams(format!(
            "{what} would join net {a:?} and net {c:?}: that is a short"
        ))),
        _ => Err(EngineError::InvalidParams(format!(
            "{what} touches no copper with a net: start or end it on a pad, or give `net`"
        ))),
    }
}

/// Violations that name `item` (a `describe` name like `trace#3`).
fn violations_of(b: &Board, item: &str) -> Result<Value> {
    let v: Vec<Violation> = run_drc(b, &b.rules)
        .into_iter()
        .filter(|v| v.items.iter().any(|i| i == item))
        .collect();
    to_json(&v)
}

fn route_trace(s: &mut Session, p: &Value) -> Result<Value> {
    let layer = layer_param(p)?
        .ok_or_else(|| EngineError::InvalidParams("missing layer (top or bottom)".into()))?;
    let raw = p
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::InvalidParams("missing points".into()))?;
    if raw.len() < 2 || raw.len() > MAX_POINTS {
        return Err(EngineError::InvalidParams(format!(
            "a trace needs 2 to {MAX_POINTS} points"
        )));
    }
    let mut points: Vec<Point> = Vec::with_capacity(raw.len());
    for (k, pt) in raw.iter().enumerate() {
        let xy = pt
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or_else(|| EngineError::InvalidParams(format!("points[{k}] must be [x, y]")))?;
        let (Some(x), Some(y)) = (xy.first(), xy.get(1)) else {
            return Err(EngineError::InvalidParams(format!(
                "points[{k}] must be [x, y]"
            )));
        };
        let q = Point::new(coord(x, "x")?, coord(y, "y")?);
        if points.last() != Some(&q) {
            points.push(q);
        }
    }
    if points.len() < 2 {
        return Err(EngineError::InvalidParams(
            "a trace needs two different points".into(),
        ));
    }
    let b = &s.doc.board;
    check_room(b, 1, 0)?;
    let width = rule_param(p, "width")?.unwrap_or(b.routing.width);
    let net = match p.get("net").and_then(Value::as_str) {
        Some(n) => {
            known_net(b, n)?;
            n.to_owned()
        }
        None => {
            let ends: Vec<Point> = [points.first(), points.last()]
                .into_iter()
                .flatten()
                .copied()
                .collect();
            net_of_ends(b, &ends, layer_bit(layer), "the trace")?
        }
    };
    let length: f64 = points
        .windows(2)
        .filter_map(|w| Some((w.get(1)?.to_f64() - w.first()?.to_f64()).length()))
        .sum();
    let trace = Trace {
        net: net.clone(),
        layer,
        width,
        points,
    };
    let b = &mut s.doc.board;
    b.traces.push(trace);
    let index = b.traces.len() - 1;
    let violations = violations_of(b, &format!("trace#{index}"))?;
    Ok(json!({
        "trace": index,
        "net": net,
        "layer": layer_name(layer),
        "width_mm": mm(width),
        "length_mm": (length / 1e3).round() / 1e3,
        "unrouted": ratsnest(b).len(),
        "violations": violations,
    }))
}

fn add_via(s: &mut Session, p: &Value) -> Result<Value> {
    let x = coord(p.get("x").unwrap_or(&Value::Null), "x")?;
    let y = coord(p.get("y").unwrap_or(&Value::Null), "y")?;
    let at = Point::new(x, y);
    let b = &s.doc.board;
    check_room(b, 0, 1)?;
    let drill = rule_param(p, "drill")?.unwrap_or(b.routing.via_drill);
    let diameter = rule_param(p, "diameter")?.unwrap_or(b.routing.via_diameter);
    if diameter.0 <= drill.0 {
        return Err(EngineError::InvalidParams(
            "a via's diameter must be larger than its drill".into(),
        ));
    }
    let net = match p.get("net").and_then(Value::as_str) {
        Some(n) => {
            known_net(b, n)?;
            n.to_owned()
        }
        None => net_of_ends(b, &[at], u64::MAX, "the via")?,
    };
    let b = &mut s.doc.board;
    b.vias.push(Via {
        net: net.clone(),
        at,
        drill,
        diameter,
    });
    let index = b.vias.len() - 1;
    let violations = violations_of(b, &format!("via#{index}"))?;
    Ok(json!({ "via": index, "net": net, "violations": violations }))
}

fn indices(p: &Value, key: &str, len: usize) -> Result<Vec<usize>> {
    let mut out: Vec<usize> = Vec::new();
    for v in p.get(key).and_then(Value::as_array).into_iter().flatten() {
        let i = v
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < len)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("{key}: no number {v} on the board"))
            })?;
        out.push(i);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    let b = &mut s.doc.board;
    let traces = indices(p, "traces", b.traces.len())?;
    let vias = indices(p, "vias", b.vias.len())?;
    if traces.is_empty() && vias.is_empty() {
        return Err(EngineError::InvalidParams(
            "give the numbers of the traces or vias to delete".into(),
        ));
    }
    for i in traces.iter().rev() {
        b.traces.remove(*i);
    }
    for i in vias.iter().rev() {
        b.vias.remove(*i);
    }
    Ok(json!({ "traces": traces.len(), "vias": vias.len(), "unrouted": ratsnest(b).len() }))
}

fn unroute(s: &mut Session, p: &Value) -> Result<Value> {
    let net = p.get("net").and_then(Value::as_str);
    let b = &mut s.doc.board;
    let keep = |n: &str| net.is_some_and(|x| x != n);
    let (t0, v0) = (b.traces.len(), b.vias.len());
    b.traces.retain(|t| keep(&t.net));
    b.vias.retain(|v| keep(&v.net));
    Ok(json!({
        "traces": t0 - b.traces.len(),
        "vias": v0 - b.vias.len(),
        "unrouted": ratsnest(b).len(),
    }))
}

/// A pad by its `R1.2` name.
fn pad_by_name(b: &Board, name: &str) -> Result<PlacedPad> {
    let (r, pad) = name
        .rsplit_once('.')
        .ok_or_else(|| EngineError::InvalidParams(format!("{name:?}: name a pad like R1.2")))?;
    let part = b
        .placement(r)
        .ok_or_else(|| EngineError::InvalidParams(format!("{r} is not on the board")))?;
    part.pads()
        .into_iter()
        .find(|p| p.name == pad)
        .ok_or_else(|| EngineError::InvalidParams(format!("{r} has no pad {pad:?}")))
}

/// Layers a connection between two pads may use, in the order to try.
fn usable_layers(a: &PlacedPad, b: &PlacedPad, asked: Option<Layer>) -> Vec<Layer> {
    let order = [Layer::BottomCopper, Layer::TopCopper];
    order
        .into_iter()
        .filter(|l| asked.is_none_or(|x| x == *l))
        .filter(|l| a.layer.is_none_or(|x| x == *l) && b.layer.is_none_or(|x| x == *l))
        .collect()
}

fn route_connection(s: &mut Session, p: &Value) -> Result<Value> {
    let (from, to) = (str_param(p, "from")?, str_param(p, "to")?);
    let b = &s.doc.board;
    check_room(b, 1, 0)?;
    let (pa, pb) = (pad_by_name(b, from)?, pad_by_name(b, to)?);
    let net = match (&pa.net, &pb.net) {
        (Some(x), Some(y)) if x == y => x.clone(),
        (Some(x), Some(y)) => {
            return Err(EngineError::InvalidParams(format!(
                "{from} is on net {x:?} and {to} on net {y:?}: joining them would be a short"
            )));
        }
        _ => {
            return Err(EngineError::InvalidParams(format!(
                "{from} and {to} must both be on a net"
            )));
        }
    };
    let layers = usable_layers(&pa, &pb, layer_param(p)?);
    if layers.is_empty() {
        return Err(EngineError::InvalidParams(format!(
            "{from} and {to} have no copper layer in common: add a via"
        )));
    }
    let width = rule_param(p, "width")?.unwrap_or(b.routing.width);
    let clearance = Nm(b.routing.clearance.0.max(b.rules.min_clearance.0));
    for layer in &layers {
        let spec = RouteSpec {
            net: net.clone(),
            from: pa.at,
            to: pb.at,
            layer: *layer,
            width,
            clearance,
            edge_clearance: b.rules.edge_clearance,
            grid: b.routing.grid,
            from_traces: joined_traces(b, &pa.reference, &pa.name, *layer),
            to_traces: joined_traces(b, &pb.reference, &pb.name, *layer),
        };
        if let Some(points) = route(b, &spec) {
            let pts: Vec<[f64; 2]> = points.iter().map(|q| [mm(q.x), mm(q.y)]).collect();
            let board = &mut s.doc.board;
            board.traces.push(Trace {
                net: net.clone(),
                layer: *layer,
                width,
                points,
            });
            return Ok(json!({
                "trace": board.traces.len() - 1,
                "net": net,
                "layer": layer_name(*layer),
                "points": pts,
                "unrouted": ratsnest(board).len(),
            }));
        }
    }
    let names: Vec<&str> = layers.iter().map(|l| layer_name(*l)).collect();
    Err(EngineError::InvalidParams(format!(
        "no free way from {from} to {to} on the {} layer: move parts apart, use a thinner trace or another layer",
        names.join(" or ")
    )))
}

fn autoroute_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let b = &s.doc.board;
    if b.placements.is_empty() {
        return Err(EngineError::InvalidParams(
            "the board has no parts yet: run pcb.update_from_schematic first".into(),
        ));
    }
    let layers: Vec<Layer> = match p.get("layers").and_then(Value::as_array) {
        None => vec![Layer::BottomCopper, Layer::TopCopper],
        Some(list) => {
            let mut out = Vec::new();
            for v in list {
                let l = layer_param(&json!({ "layer": v }))?.ok_or_else(|| {
                    EngineError::InvalidParams("layers: use top or bottom".into())
                })?;
                if !out.contains(&l) {
                    out.push(l);
                }
            }
            out
        }
    };
    let spec = AutorouteSpec {
        width: rule_param(p, "width")?.unwrap_or(b.routing.width),
        clearance: Nm(rule_param(p, "clearance")?
            .unwrap_or(b.routing.clearance)
            .0
            .max(b.rules.min_clearance.0)),
        edge_clearance: b.rules.edge_clearance,
        grid: b.routing.grid,
        layers,
    };
    let room = MAX_ITEMS.saturating_sub(b.traces.len());
    let board = &mut s.doc.board;
    let report = autoroute(board, &spec);
    if board.traces.len() > MAX_ITEMS {
        board.traces.truncate(MAX_ITEMS);
        return Err(EngineError::InvalidParams(format!(
            "the board holds at most {MAX_ITEMS} traces ({room} were free)"
        )));
    }
    let entry = |(net, a, z): &(String, String, String)| json!({ "net": net, "from": a, "to": z });
    let violations = run_drc(board, &board.rules).len();
    Ok(json!({
        "routed": report.routed.iter().map(entry).collect::<Vec<_>>(),
        "failed": report.failed.iter().map(entry).collect::<Vec<_>>(),
        "unrouted": ratsnest(board).len(),
        "violations": violations,
    }))
}

fn rules_json(b: &Board) -> Value {
    let r = &b.rules;
    let t = &b.routing;
    let mut rules = Map::new();
    rules.insert("min_clearance".into(), json!(mm(r.min_clearance)));
    rules.insert("min_trace_width".into(), json!(mm(r.min_trace_width)));
    rules.insert("edge_clearance".into(), json!(mm(r.edge_clearance)));
    rules.insert("min_annular_ring".into(), json!(mm(r.min_annular_ring)));
    let mut routing = Map::new();
    routing.insert("trace_width".into(), json!(mm(t.width)));
    routing.insert("route_clearance".into(), json!(mm(t.clearance)));
    routing.insert("via_drill".into(), json!(mm(t.via_drill)));
    routing.insert("via_diameter".into(), json!(mm(t.via_diameter)));
    routing.insert("grid".into(), json!(mm(t.grid)));
    json!({ "rules": rules, "routing": routing })
}

fn set_rules(s: &mut Session, p: &Value) -> Result<Value> {
    let mut next = s.doc.board.clone();
    let fields: [(&str, &mut Nm); 8] = [
        ("min_clearance", &mut next.rules.min_clearance),
        ("min_trace_width", &mut next.rules.min_trace_width),
        ("edge_clearance", &mut next.rules.edge_clearance),
        ("min_annular_ring", &mut next.rules.min_annular_ring),
        ("trace_width", &mut next.routing.width),
        ("route_clearance", &mut next.routing.clearance),
        ("via_drill", &mut next.routing.via_drill),
        ("via_diameter", &mut next.routing.via_diameter),
    ];
    for (key, slot) in fields {
        if let Some(v) = rule_param(p, key)? {
            *slot = v;
        }
    }
    if next.routing.via_diameter.0 <= next.routing.via_drill.0 {
        return Err(EngineError::InvalidParams(
            "via_diameter must be larger than via_drill".into(),
        ));
    }
    if next.routing.width.0 < next.rules.min_trace_width.0 {
        return Err(EngineError::InvalidParams(
            "trace_width must be at least min_trace_width".into(),
        ));
    }
    s.doc.board.rules = next.rules;
    s.doc.board.routing = next.routing;
    Ok(rules_json(&s.doc.board))
}

fn rules(s: &mut Session, _p: &Value) -> Result<Value> {
    Ok(rules_json(&s.doc.board))
}
