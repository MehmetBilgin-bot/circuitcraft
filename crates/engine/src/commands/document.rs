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
            summary: "Replace the document with a built-in teaching example; returns its suggested analysis (command, params, and view: voltages or currents).",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": { "name": { "type": "string", "enum": crate::examples::NAMES.as_slice() } },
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
            summary: "Save the document to a file path: CircuitCraft JSON, or a SPICE netlist for .cir/.sp/.spi/.spice/.net/.ckt.",
            mutates: false,
            input_schema: path.clone(),
            output_schema: json!({ "type": "object", "properties": { "bytes": { "type": "integer" } } }),
            handler: save,
        },
        CommandSpec {
            id: "document.open",
            category: "document",
            summary: "Open a CircuitCraft JSON document, or a SPICE netlist (.cir/.sp/.spi/.spice/.net/.ckt), from a file path (undoable). A netlist's .include/.lib files must be in its folder or a subfolder; what they define is copied into the document.",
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
            id: "document.share_link",
            category: "document",
            summary: "Encode the document into a link (`<base_url>#doc=<base64url JSON>`) that the browser version opens.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "base_url": { "type": "string", "maxLength": 2048 } },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": { "link": { "type": "string" }, "bytes": { "type": "integer" } }
            }),
            handler: share_link,
        },
        CommandSpec {
            id: "document.open_link",
            category: "document",
            summary: "Open a shared link: `#doc=<base64url JSON>` or `#example=<name>` (undoable).",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["link"],
                "properties": { "link": { "type": "string", "maxLength": MAX_LINK_BYTES } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: open_link,
        },
        CommandSpec {
            id: "document.export_spice",
            category: "document",
            summary: "Return the design as a classic SPICE netlist (what the simulator runs; op-amps become E sources). Every sheet is a .subckt, every block an X card, own values are parameters.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "flat": { "type": "boolean", "description": "Write the parts of every sheet on the top level under their paths, as the simulator's results name them (default false)." },
                    "path": { "type": "string", "description": "Also write the netlist to this file." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "netlist": { "type": "string" },
                    "hierarchical": { "type": "boolean", "description": "Whether sheets are .subckt definitions in it (false without sheets)." }
                }
            }),
            handler: export_spice,
        },
        CommandSpec {
            id: "document.export_pdf",
            category: "document",
            summary: "Print the schematic to PDF: the drawing sheet at true scale (A4 to A0, frame, zones, title block), then the bill of materials on A4 pages. With `path` the PDF is written to that file, otherwise returned as base64.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "maxLength": 4096 },
                    "lang": { "type": "string", "enum": cc_i18n::Lang::ALL.map(|l| l.code()), "description": "Language of the captions and the parts list (default en)." },
                    "bom": { "type": "boolean", "description": "Add the bill of materials pages (default true)." },
                    "include_sources": { "type": "boolean", "description": "List sources in the bill of materials too (default false)." },
                    "monochrome": { "type": "boolean", "description": "Black lines and text only (default false: colour)." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "pages": { "type": "integer" }, "sheet": { "type": "string" }, "bom_lines": { "type": "integer" },
                    "bytes": { "type": "integer" }, "path": { "type": "string" }, "data_base64": { "type": "string" }
                }
            }),
            handler: export_pdf,
        },
        CommandSpec {
            id: "document.import_spice",
            category: "document",
            summary: "Replace the design with a SPICE netlist (R C L V I D E G, .model D, analysis cards); parts are placed on a grid (undoable).",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["netlist"],
                "properties": { "netlist": { "type": "string", "maxLength": cc_spice_core::netlist::MAX_NETLIST_BYTES } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: import_spice,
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
    let suggest = crate::examples::info(name).map(|i| i.suggestion());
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
                "suggested_analysis": i.suggestion()
            })
        })
        .collect();
    Ok(json!({ "examples": list }))
}

/// Paths ending in a SPICE netlist extension are read/written as SPICE decks.
fn is_spice_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".cir", ".sp", ".spi", ".spice", ".net", ".ckt"]
        .iter()
        .any(|e| lower.ends_with(e))
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path")?;
    let text = if is_spice_path(path) {
        crate::spice_io::export(&s.doc, false)?.netlist
    } else {
        s.doc.to_json()?
    };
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
    if is_spice_path(path) {
        // `.include`/`.lib` files must be in the deck's folder.
        let mut files = crate::spice_io::FolderFiles::for_deck(path)?;
        let (doc, suggested) = crate::spice_io::import_with(&text, &mut files)?;
        s.doc = doc;
        return Ok(json!({
            "title": s.doc.title,
            "components": s.doc.schematic.components.len(),
            "suggested_analysis": suggested
        }));
    }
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

/// Longest accepted link: a maximal document in base64 plus some slack.
const MAX_LINK_BYTES: usize = cc_doc::MAX_DOC_BYTES / 3 * 4 + 4096;

fn share_link(s: &mut Session, p: &Value) -> Result<Value> {
    use base64::Engine as _;
    let base = p.get("base_url").and_then(Value::as_str).unwrap_or("");
    let base = base.split('#').next().unwrap_or_default();
    // Compact JSON keeps links short; `from_json` accepts either layout.
    let text = serde_json::to_string(&s.doc).map_err(|e| EngineError::Io(e.to_string()))?;
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text.as_bytes());
    let link = format!("{base}#doc={encoded}");
    Ok(json!({ "bytes": link.len(), "link": link }))
}

fn open_link(s: &mut Session, p: &Value) -> Result<Value> {
    use base64::Engine as _;
    let link = str_param(p, "link")?;
    let fragment = link.split_once('#').map_or(link, |(_, f)| f);
    for part in fragment.split('&') {
        if let Some(name) = part.strip_prefix("example=") {
            return load_example(s, &json!({ "name": name }));
        }
        if let Some(data) = part.strip_prefix("doc=") {
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(data.trim_end_matches('=').as_bytes())
                .map_err(|e| EngineError::InvalidParams(format!("link: bad base64: {e}")))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| EngineError::InvalidParams("link: document is not UTF-8".into()))?;
            s.doc = Document::from_json(&text)?;
            return Ok(json!({
                "title": s.doc.title,
                "components": s.doc.schematic.components.len()
            }));
        }
    }
    Err(EngineError::InvalidParams(
        "link has no `#doc=` or `#example=` part".into(),
    ))
}

fn export_spice(s: &mut Session, p: &Value) -> Result<Value> {
    let flat = p.get("flat").and_then(Value::as_bool).unwrap_or(false);
    let deck = crate::spice_io::export(&s.doc, flat)?;
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        std::fs::write(path, &deck.netlist).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
    }
    Ok(json!({ "netlist": deck.netlist, "hierarchical": deck.hierarchical }))
}

fn export_pdf(s: &mut Session, p: &Value) -> Result<Value> {
    use base64::Engine as _;
    let flag = |k: &str, d: bool| p.get(k).and_then(Value::as_bool).unwrap_or(d);
    let opts = crate::print::PrintOptions {
        lang: super::design::lang_param(p)?,
        parts_list: flag("bom", true),
        monochrome: flag("monochrome", false),
        include_sources: flag("include_sources", false),
    };
    let printed = crate::print::print(&s.doc, &opts)?;
    let mut out = serde_json::Map::new();
    out.insert("pages".into(), json!(printed.pages));
    out.insert("sheet".into(), json!(printed.sheet.name()));
    out.insert("bom_lines".into(), json!(printed.lines));
    out.insert("bytes".into(), json!(printed.pdf.len()));
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        std::fs::write(path, &printed.pdf).map_err(|e| EngineError::Io(format!("{path}: {e}")))?;
        out.insert("path".into(), json!(path));
    } else {
        let data = base64::engine::general_purpose::STANDARD.encode(&printed.pdf);
        out.insert("data_base64".into(), json!(data));
    }
    Ok(Value::Object(out))
}

fn import_spice(s: &mut Session, p: &Value) -> Result<Value> {
    let (doc, suggested) = crate::spice_io::import(str_param(p, "netlist")?)?;
    s.doc = doc;
    Ok(json!({
        "title": s.doc.title,
        "components": s.doc.schematic.components.len(),
        "suggested_analysis": suggested
    }))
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
