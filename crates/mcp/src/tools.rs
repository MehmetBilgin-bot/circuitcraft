//! MCP tool definitions and their mapping onto engine commands.

use crate::sandbox::Sandbox;
use crate::{INVALID_PARAMS, METHOD_NOT_FOUND};
use cc_engine::{EngineError, Registry, Session};
use serde_json::{Value, json};

/// Non-panicking field access on a JSON value (`Value::Null` if absent).
fn field(v: &Value, key: &str) -> Value {
    v.get(key).cloned().unwrap_or(Value::Null)
}

/// Workflow guides for connected agents (`skills/*.md`), embedded at build time.
pub const SKILLS: [(&str, &str); 3] = [
    (
        "design-and-verify",
        include_str!("../../../skills/design-and-verify.md"),
    ),
    ("simulation", include_str!("../../../skills/simulation.md")),
    ("commands", include_str!("../../../skills/commands.md")),
];

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

pub fn definitions() -> Vec<Value> {
    let def = |name: &str, desc: &str, schema: Value, read_only: bool| {
        json!({ "name": name, "description": desc, "inputSchema": schema,
                "annotations": { "readOnlyHint": read_only } })
    };
    vec![
        def(
            "find_commands",
            "Search engine commands by keywords; pass `id` to get one command's full I/O schema.",
            obj(
                json!({ "query": { "type": "string" }, "id": { "type": "string" } }),
                &[],
            ),
            true,
        ),
        def(
            "call_command",
            "Run one engine command with named parameters (validated against its input schema).",
            obj(
                json!({ "command": { "type": "string" }, "params": { "type": "object" } }),
                &["command"],
            ),
            false,
        ),
        def(
            "batch",
            "Run several commands atomically: all succeed or the document is left unchanged.",
            obj(
                json!({ "steps": { "type": "array", "items": { "type": "object",
                "properties": { "command": { "type": "string" }, "params": { "type": "object" } }, "required": ["command"] } } }),
                &["steps"],
            ),
            false,
        ),
        def(
            "run_script",
            "Run a design script. Not yet supported in this build.",
            obj(
                json!({ "language": { "type": "string" }, "source": { "type": "string" } }),
                &["source"],
            ),
            false,
        ),
        def(
            "inspect_design",
            "Summary of the current design: components, nets, revision, history.",
            obj(json!({}), &[]),
            true,
        ),
        def(
            "probe_signals",
            "Read simulated values from the last analysis. With `at` (seconds), samples the last transient.",
            obj(
                json!({ "signals": { "type": "array", "items": { "type": "string" } },
                        "at": { "type": "array", "items": { "type": "number" } } }),
                &[],
            ),
            true,
        ),
        def(
            "run_drc_erc",
            "Run electrical (ERC) and design (DRC) rule checks on exact connectivity and geometry.",
            obj(json!({}), &[]),
            true,
        ),
        def(
            "net_topology",
            "List nets and their pins (optionally one net) plus unconnected pins.",
            obj(json!({ "net": { "type": "string" } }), &[]),
            true,
        ),
        def(
            "screenshot",
            "Headless PNG of the schematic or oscilloscope (display only; GPU -> software adapter -> CPU fallback).",
            obj(
                json!({ "view": { "type": "string", "enum": ["schematic", "scope"] },
                        "width": { "type": "integer" }, "height": { "type": "integer" },
                        "signals": { "type": "array", "items": { "type": "string" } } }),
                &["view"],
            ),
            true,
        ),
        def(
            "pending",
            "List long-running jobs that have not finished.",
            obj(json!({}), &[]),
            true,
        ),
        def(
            "skill_reference",
            "Workflow guides for agents. Without `name`, lists available guides.",
            obj(json!({ "name": { "type": "string" } }), &[]),
            true,
        ),
    ]
}

/// Successful tool result: JSON as text plus structured content.
fn ok(v: Value) -> Value {
    json!({ "content": [{ "type": "text", "text": v.to_string() }], "structuredContent": v, "isError": false })
}

/// Tool-level failure (reported to the model, not as a protocol error).
fn tool_err(e: &EngineError) -> Value {
    let v = e.to_json();
    json!({ "content": [{ "type": "text", "text": v.to_string() }], "structuredContent": v, "isError": true })
}

fn run(reg: &Registry, s: &mut Session, sandbox: &Sandbox, cmd: &str, params: &Value) -> Value {
    if let Err(m) = sandbox.check(params) {
        return tool_err(&EngineError::InvalidParams(m));
    }
    match reg.call(s, cmd, params) {
        Ok(v) => ok(v),
        Err(e) => tool_err(&e),
    }
}

pub fn call(
    reg: &Registry,
    s: &mut Session,
    sandbox: &Sandbox,
    name: &str,
    args: &Value,
) -> Result<Value, (i64, String)> {
    if !args.is_object() {
        return Err((INVALID_PARAMS, "arguments must be an object".into()));
    }
    let str_arg = |k: &str| args.get(k).and_then(Value::as_str);
    Ok(match name {
        "find_commands" => {
            if let Some(id) = str_arg("id") {
                match reg.get(id) {
                    Some(c) => ok(c.describe()),
                    None => tool_err(&EngineError::UnknownCommand(id.to_owned())),
                }
            } else {
                let list: Vec<Value> = reg
                    .find(str_arg("query").unwrap_or(""))
                    .iter()
                    .map(|c| json!({ "id": c.id, "summary": c.summary, "mutates": c.mutates }))
                    .collect();
                ok(json!({ "commands": list }))
            }
        }
        "call_command" => {
            let Some(cmd) = str_arg("command") else {
                return Err((INVALID_PARAMS, "call_command needs `command`".into()));
            };
            run(
                reg,
                s,
                sandbox,
                cmd,
                args.get("params").unwrap_or(&Value::Null),
            )
        }
        "batch" => {
            let steps = args.get("steps").cloned().unwrap_or(Value::Null);
            if let Err(m) = sandbox.check(&steps) {
                return Ok(tool_err(&EngineError::InvalidParams(m)));
            }
            match reg.batch(s, &steps) {
                Ok(v) => ok(v),
                Err(e) => tool_err(&e),
            }
        }
        "run_script" => tool_err(&EngineError::Unsupported(
            "run_script: the embedded scripting runtime has not been chosen yet; use batch".into(),
        )),
        "inspect_design" => run(reg, s, sandbox, "design.inspect", &json!({})),
        "net_topology" => {
            let p = str_arg("net").map_or_else(|| json!({}), |n| json!({ "net": n }));
            run(reg, s, sandbox, "design.net_topology", &p)
        }
        "run_drc_erc" => {
            let erc = reg.call(s, "verify.erc", &json!({}));
            let drc = reg.call(s, "verify.drc", &json!({}));
            match (erc, drc) {
                (Ok(e), Ok(d)) => ok(json!({
                    "passed": field(&e, "passed") == true && field(&d, "passed") == true, "erc": e, "drc": d
                })),
                (Err(e), _) | (_, Err(e)) => tool_err(&e),
            }
        }
        "probe_signals" => probe(s, args),
        "screenshot" => {
            let mut p = args.clone();
            if let Some(m) = p.as_object_mut() {
                m.retain(|k, _| matches!(k.as_str(), "view" | "width" | "height" | "signals"));
            }
            match reg.call(s, "capture.render", &p) {
                Ok(v) => json!({
                    "content": [
                        { "type": "image", "mimeType": "image/png", "data": field(&v, "data_base64") },
                        { "type": "text", "text": json!({ "backend": field(&v, "backend"), "fallback_chain": field(&v, "fallback_chain"),
                            "width": field(&v, "width"), "height": field(&v, "height") }).to_string() }
                    ],
                    "isError": false
                }),
                Err(e) => tool_err(&e),
            }
        }
        "pending" => {
            ok(json!({ "jobs": [], "note": "all commands run synchronously in this build" }))
        }
        "skill_reference" => match str_arg("name") {
            None => ok(json!({ "skills": SKILLS.iter().map(|(n, _)| *n).collect::<Vec<_>>() })),
            Some(n) => match SKILLS.iter().find(|(k, _)| *k == n) {
                Some((_, text)) => {
                    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
                }
                None => tool_err(&EngineError::InvalidParams(format!("no skill named {n:?}"))),
            },
        },
        other => return Err((METHOD_NOT_FOUND, format!("unknown tool {other:?}"))),
    })
}

fn probe(s: &Session, args: &Value) -> Value {
    let wanted: Option<Vec<String>> = args.get("signals").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_ascii_lowercase)
            .collect()
    });
    let at: Option<Vec<f64>> = args
        .get("at")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect());
    if let Some(times) = at {
        let Some(tran) = &s.last_tran else {
            return tool_err(&EngineError::InvalidParams(
                "no transient result; run sim.run_tran first".into(),
            ));
        };
        if times.len() > 10_000 {
            return tool_err(&EngineError::InvalidParams(
                "at most 10000 probe times".into(),
            ));
        }
        let mut out = serde_json::Map::new();
        for name in tran
            .signals
            .keys()
            .filter(|k| wanted.as_ref().is_none_or(|w| w.contains(k)))
        {
            let vals: Vec<Option<f64>> = times.iter().map(|t| tran.sample(name, *t)).collect();
            out.insert(name.clone(), json!(vals));
        }
        return ok(json!({ "analysis": "tran", "at": times, "values": out }));
    }
    if let Some(op) = &s.last_op {
        let mut out = serde_json::Map::new();
        for (k, v) in &op.node_voltages {
            out.insert(format!("v({k})"), json!(v));
        }
        for (k, v) in &op.branch_currents {
            out.insert(format!("i({k})"), json!(v));
        }
        out.retain(|k, _| wanted.as_ref().is_none_or(|w| w.contains(k)));
        return ok(json!({ "analysis": "op", "values": out }));
    }
    if let Some(tran) = &s.last_tran {
        let mut out = serde_json::Map::new();
        for (k, v) in &tran.signals {
            if wanted.as_ref().is_none_or(|w| w.contains(k)) {
                let (min, max) = v
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                        (a.min(*x), b.max(*x))
                    });
                out.insert(
                    k.clone(),
                    json!({ "final": v.last(), "min": min, "max": max }),
                );
            }
        }
        return ok(json!({ "analysis": "tran", "summary": out }));
    }
    tool_err(&EngineError::InvalidParams(
        "no simulation results; run sim.run_op or sim.run_tran first".into(),
    ))
}
