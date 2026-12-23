use crate::capture::{self, Scene};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use base64::Engine as _;
use serde_json::{Value, json};

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "capture.render",
        category: "capture",
        summary: "Headless PNG render of the schematic, the oscilloscope (last transient) or a Bode plot (last AC result). Display only — never a source of truth.",
        mutates: false,
        input_schema: json!({
            "type": "object", "required": ["view"],
            "properties": {
                "view": { "type": "string", "enum": ["schematic", "scope", "bode"] },
                "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
                "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 }, "maxItems": 16 }
            },
            "additionalProperties": false
        }),
        output_schema: json!({
            "type": "object",
            "properties": {
                "mime": { "type": "string" }, "width": { "type": "integer" }, "height": { "type": "integer" },
                "backend": { "type": "string" }, "fallback_chain": { "type": "array" }, "data_base64": { "type": "string" }
            }
        }),
        handler: render,
    }]
}

fn render(s: &mut Session, p: &Value) -> Result<Value> {
    let dim = |k: &str, d: u32| {
        p.get(k)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(d)
    };
    let (w, h) = (dim("width", 800), dim("height", 500));
    let scene = match p.get("view").and_then(Value::as_str) {
        Some("scope") => {
            let tran = s.last_tran.as_ref().ok_or_else(|| {
                EngineError::InvalidParams("no transient result; run sim.run_tran first".into())
            })?;
            let wanted: Vec<String> = p
                .get("signals")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_ascii_lowercase)
                        .collect()
                })
                .unwrap_or_else(|| {
                    tran.signals
                        .keys()
                        .filter(|k| k.starts_with("v("))
                        .cloned()
                        .collect()
                });
            Scene::Scope {
                result: tran,
                signals: wanted,
            }
        }
        Some("bode") => {
            let ac = s.last_ac.as_ref().ok_or_else(|| {
                EngineError::InvalidParams("no AC result; run sim.run_ac first".into())
            })?;
            let wanted: Vec<String> = p
                .get("signals")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_ascii_lowercase)
                        .collect()
                })
                .unwrap_or_else(|| {
                    ac.signals
                        .keys()
                        .filter(|k| k.starts_with("v("))
                        .cloned()
                        .collect()
                });
            Scene::Bode {
                result: ac,
                signals: wanted,
            }
        }
        _ => Scene::Schematic { doc: &s.doc },
    };
    let out = capture::render_png(&scene, w, h)?;
    Ok(json!({
        "mime": "image/png",
        "width": w,
        "height": h,
        "backend": out.backend,
        "fallback_chain": out.fallback_chain,
        "data_base64": base64::engine::general_purpose::STANDARD.encode(&out.png),
    }))
}
