//! `cargo xtask <task>` — project automation gates.
//!
//! * `ci`               fmt, clippy -D warnings, tests, layers, licences, skills, assets, colours, wasm
//! * `layers`           crate dependency boundaries (direct and transitive)
//! * `licences [--check]` licence policy + THIRD-PARTY-LICENSES.txt (write or verify)
//! * `assets`           no bundled third-party images/fonts/icons in our crates
//! * `wasm`             cargo check of every browser-capable crate for wasm32
//! * `skills`           agent skill files are well-formed
//! * `messages`         every error explanation of the core crates is translated
//! * `colours`          no Claude/Anthropic brand colours in code, web page or plots
#![forbid(unsafe_code)]

mod colours;
mod layers;
mod licences;
mod messages;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let task = args.first().map(String::as_str).unwrap_or("help");
    let check = args.iter().any(|a| a == "--check");
    let result = match task {
        "ci" => ci(),
        "layers" => layers::run(&root()),
        "licences" | "licenses" => licences::run(&root(), check),
        "assets" => assets(&root()),
        "wasm" => wasm(),
        "skills" => skills(&root()),
        "messages" => messages::run(&root()),
        "colours" | "colors" => colours::run(&root()),
        _ => {
            eprintln!(
                "usage: cargo xtask <ci|layers|licences [--check]|assets|wasm|skills|messages|colours>"
            );
            Err(format!("unknown task {task:?}"))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask {task}: FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn cargo(args: &[&str]) -> Result {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    println!("\n==> cargo {}", args.join(" "));
    let status = Command::new(cargo)
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} exited with {status}", args.join(" ")))
    }
}

fn step(name: &str, f: impl FnOnce() -> Result, failures: &mut Vec<String>) {
    println!("\n### {name}");
    match f() {
        Ok(()) => println!("### {name}: ok"),
        Err(e) => {
            println!("### {name}: FAILED ({e})");
            failures.push(format!("{name}: {e}"));
        }
    }
}

fn ci() -> Result {
    let mut failures = Vec::new();
    let r = root();
    step("fmt", || cargo(&["fmt", "--all", "--check"]), &mut failures);
    step(
        "clippy",
        || {
            cargo(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])
        },
        &mut failures,
    );
    step("test", || cargo(&["test", "--workspace"]), &mut failures);
    step("layers", || layers::run(&r), &mut failures);
    step("licences", || licences::run(&r, true), &mut failures);
    step("skills", || skills(&r), &mut failures);
    step("messages", || messages::run(&r), &mut failures);
    step("assets", || assets(&r), &mut failures);
    step("colours", || colours::run(&r), &mut failures);
    step("wasm", wasm, &mut failures);
    println!();
    if failures.is_empty() {
        println!("xtask ci: all gates passed");
        Ok(())
    } else {
        for f in &failures {
            println!("  - {f}");
        }
        Err(format!("{} gate(s) failed", failures.len()))
    }
}

/// Crates that must build for `wasm32-unknown-unknown`.
const WASM_CRATES: [&str; 10] = [
    "circuitcraft-math",
    "circuitcraft-i18n",
    "circuitcraft-spice-core",
    "circuitcraft-mcu-vsm",
    "circuitcraft-pcb-geom",
    "circuitcraft-doc",
    "circuitcraft-engine",
    "circuitcraft-mcp",
    "circuitcraft-ui-egui",
    "circuitcraft-web",
];

fn wasm() -> Result {
    let mut args = vec!["check", "--target", "wasm32-unknown-unknown"];
    for c in WASM_CRATES {
        args.push("-p");
        args.push(c);
    }
    cargo(&args)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target" || n == ".git") {
                continue;
            }
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// Clean-room rule: icons are drawn in code; no image/font/icon files ship
/// inside our crates (docs/ screenshots are allowed).
fn assets(root: &Path) -> Result {
    const BANNED: [&str; 10] = [
        "png", "jpg", "jpeg", "gif", "bmp", "ico", "svg", "ttf", "otf", "woff",
    ];
    let mut files = Vec::new();
    for d in ["crates", "apps"] {
        walk(&root.join(d), &mut files);
    }
    let bad: Vec<String> = files
        .iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| BANNED.contains(&e.to_ascii_lowercase().as_str()))
        })
        .map(|p| p.strip_prefix(root).unwrap_or(p).display().to_string())
        .collect();
    if bad.is_empty() {
        println!(
            "assets: {} files scanned, no bundled binary assets",
            files.len()
        );
        Ok(())
    } else {
        Err(format!(
            "binary assets found (icons must be drawn in code): {bad:?}"
        ))
    }
}

fn frontmatter_field(text: &str, key: &str) -> Option<String> {
    let text = text.replace("\r\n", "\n");
    let body = text.strip_prefix("---\n")?;
    let end = body.find("\n---")?;
    body.get(..end)?
        .lines()
        .find_map(|l| {
            l.strip_prefix(&format!("{key}:"))
                .map(|v| v.trim().to_owned())
        })
        .filter(|v| !v.is_empty())
}

fn skills(root: &Path) -> Result {
    let mut problems = Vec::new();
    let dir = root.join(".agents/skills");
    let mut count = 0;
    for e in std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
    {
        let path = e.path().join("SKILL.md");
        let dir_name = e.file_name().to_string_lossy().into_owned();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                count += 1;
                match frontmatter_field(&text, "name") {
                    Some(n) if n == dir_name => {}
                    other => problems.push(format!(
                        "{}: name {other:?} must equal {dir_name:?}",
                        path.display()
                    )),
                }
                if frontmatter_field(&text, "description").is_none() {
                    problems.push(format!("{}: missing description", path.display()));
                }
            }
            Err(err) => problems.push(format!("{}: {err}", path.display())),
        }
    }
    let mcp_tools =
        std::fs::read_to_string(root.join("crates/mcp/src/tools.rs")).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(root.join("skills"))
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "md") {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !mcp_tools.contains(&format!("skills/{stem}.md")) {
                problems.push(format!(
                    "skills/{stem}.md is not served by the MCP skill_reference tool"
                ));
            }
        }
    }
    if problems.is_empty() {
        println!("skills: {count} agent skills valid; all user skills served over MCP");
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::frontmatter_field;

    #[test]
    fn frontmatter_accepts_crlf_checkouts() {
        let lf = "---\nname: a\ndescription: b\n---\nbody\n";
        let crlf = lf.replace('\n', "\r\n");
        for t in [lf.to_owned(), crlf] {
            assert_eq!(frontmatter_field(&t, "name").as_deref(), Some("a"));
            assert_eq!(frontmatter_field(&t, "description").as_deref(), Some("b"));
        }
    }
}
