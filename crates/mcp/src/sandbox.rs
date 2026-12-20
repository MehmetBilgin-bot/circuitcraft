//! Path sandbox for file-touching commands invoked over MCP.

use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct Sandbox {
    roots: Vec<PathBuf>,
}

impl Sandbox {
    pub fn new(roots: &[PathBuf]) -> Self {
        Self {
            roots: roots
                .iter()
                .filter_map(|r| std::fs::canonicalize(r).ok())
                .collect(),
        }
    }

    /// Checks every `"path"` string anywhere inside `params`.
    pub fn check(&self, params: &Value) -> Result<(), String> {
        match params {
            Value::Object(map) => {
                for (k, v) in map {
                    if k == "path" {
                        let p = v.as_str().ok_or("path must be a string")?;
                        self.allowed(Path::new(p))?;
                    } else {
                        self.check(v)?;
                    }
                }
                Ok(())
            }
            Value::Array(items) => items.iter().try_for_each(|v| self.check(v)),
            _ => Ok(()),
        }
    }

    fn allowed(&self, p: &Path) -> Result<(), String> {
        if self.roots.is_empty() {
            return Err("file access is disabled; start the server with --allow-path DIR".into());
        }
        // Resolve the parent directory (the file itself may not exist yet).
        let file = p.file_name().ok_or("path has no file name")?;
        let parent = match p.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => Path::new("."),
        };
        let resolved = std::fs::canonicalize(parent)
            .map_err(|e| format!("{}: {e}", parent.display()))?
            .join(file);
        if self.roots.iter().any(|r| resolved.starts_with(r)) {
            Ok(())
        } else {
            Err(format!("{} is outside the allowed paths", p.display()))
        }
    }
}
