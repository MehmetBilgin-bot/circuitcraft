//! Enforces the crate layering in AGENTS.md using `cargo metadata`.

use crate::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// Allowed workspace dependencies per crate (normal + build deps).
const ALLOWED: [(&str, &[&str]); 13] = [
    ("circuitcraft-math", &[]),
    ("circuitcraft-i18n", &[]),
    ("circuitcraft-spice-core", &["circuitcraft-math"]),
    ("circuitcraft-mcu-vsm", &[]),
    ("circuitcraft-pcb-geom", &["circuitcraft-math"]),
    (
        "circuitcraft-doc",
        &["circuitcraft-math", "circuitcraft-pcb-geom"],
    ),
    (
        "circuitcraft-engine",
        &[
            "circuitcraft-math",
            "circuitcraft-spice-core",
            "circuitcraft-pcb-geom",
            "circuitcraft-doc",
            "circuitcraft-mcu-vsm",
            "circuitcraft-i18n",
        ],
    ),
    ("circuitcraft-mcp", &["circuitcraft-engine"]),
    (
        "circuitcraft-ui-egui",
        &[
            "circuitcraft-engine",
            "circuitcraft-mcp",
            "circuitcraft-pcb-geom",
            "circuitcraft-doc",
            "circuitcraft-math",
            "circuitcraft-i18n",
        ],
    ),
    ("circuitcraft", &["circuitcraft-ui-egui"]),
    ("circuitcraft-web", &["circuitcraft-ui-egui"]),
    (
        "circuitcraft-cli",
        &["circuitcraft-engine", "circuitcraft-mcp"],
    ),
    ("xtask", &["circuitcraft-i18n"]),
];

/// External crates that only the UI layer and GUI apps may (transitively) use.
const UI_ONLY: [&str; 5] = ["egui", "eframe", "wgpu", "winit", "epaint"];
const UI_LAYER: [&str; 3] = ["circuitcraft-ui-egui", "circuitcraft", "circuitcraft-web"];

pub fn metadata(root: &Path) -> Result<Value> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1"])
        .current_dir(root)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

pub fn run(root: &Path) -> Result {
    let meta = metadata(root)?;
    let empty = Vec::new();
    let packages = meta
        .get("packages")
        .unwrap_or(&Value::Null)
        .as_array()
        .unwrap_or(&empty);
    let members: BTreeSet<&str> = meta
        .get("workspace_members")
        .unwrap_or(&Value::Null)
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let id_to_name: BTreeMap<&str, &str> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?)))
        .collect();
    let allowed: BTreeMap<&str, &[&str]> = ALLOWED.into_iter().collect();
    let mut problems = Vec::new();

    // Direct workspace dependencies and lint opt-in.
    for p in packages
        .iter()
        .filter(|p| p["id"].as_str().is_some_and(|id| members.contains(id)))
    {
        let name = p["name"].as_str().unwrap_or("?");
        let Some(ok) = allowed.get(name) else {
            problems.push(format!("{name}: not listed in xtask layer table"));
            continue;
        };
        for d in p["dependencies"].as_array().unwrap_or(&empty) {
            let dep = d["name"].as_str().unwrap_or("?");
            let is_dev = d["kind"].as_str() == Some("dev");
            if dep.starts_with("circuitcraft") && !is_dev && !ok.contains(&dep) {
                problems.push(format!("{name} must not depend on {dep}"));
            }
        }
        let manifest = p["manifest_path"].as_str().unwrap_or("");
        let text = std::fs::read_to_string(manifest)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if !text.contains("[lints]\nworkspace = true") {
            problems.push(format!(
                "{name}: Cargo.toml must opt into workspace lints ([lints] workspace = true)"
            ));
        }
        if name.starts_with("circuitcraft") || name == "xtask" {
            let dir = Path::new(manifest).parent().unwrap_or(root);
            let entry = ["src/lib.rs", "src/main.rs"]
                .iter()
                .map(|f| dir.join(f))
                .find(|f| f.exists());
            let forbids = entry
                .and_then(|f| std::fs::read_to_string(f).ok())
                .is_some_and(|t| t.contains("#![forbid(unsafe_code)]"));
            if !forbids {
                problems.push(format!(
                    "{name}: crate root must declare #![forbid(unsafe_code)]"
                ));
            }
        }
    }

    // Transitive closure (non-dev edges) must not reach UI crates below the UI layer.
    let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in meta
        .pointer("/resolve/nodes")
        .unwrap_or(&Value::Null)
        .as_array()
        .unwrap_or(&empty)
    {
        let id = node["id"].as_str().unwrap_or("");
        let deps = node["deps"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter(|d| {
                d["dep_kinds"]
                    .as_array()
                    .is_some_and(|k| k.iter().any(|k| k["kind"].as_str() != Some("dev")))
            })
            .filter_map(|d| d["pkg"].as_str())
            .collect();
        graph.insert(id, deps);
    }
    for id in &members {
        let name = id_to_name.get(id).copied().unwrap_or("?");
        if UI_LAYER.contains(&name) || name == "xtask" {
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut stack = vec![*id];
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            if let Some(next) = graph.get(cur) {
                stack.extend(next.iter().copied());
            }
        }
        for s in seen {
            let dep = id_to_name.get(s).copied().unwrap_or("?");
            if UI_ONLY.contains(&dep) {
                problems.push(format!("{name} transitively depends on UI crate {dep}"));
            }
        }
    }
    if problems.is_empty() {
        println!(
            "layers: {} workspace crates respect the layer table; no UI crates below ui-egui",
            members.len()
        );
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}
