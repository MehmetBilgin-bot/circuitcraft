//! Layer 4: built-in MCP server (JSON-RPC 2.0, newline-delimited over stdio).
//!
//! The tool surface is deliberately small to keep agent context lean; every
//! modelling action is reached through `find_commands` + `call_command`/`batch`,
//! i.e. the same engine commands the UI and CLI use.
#![forbid(unsafe_code)]

mod sandbox;
mod tools;

use cc_engine::{Registry, Session};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// Protocol revisions this server speaks, newest first.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 4] =
    ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Largest accepted JSON-RPC message.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;

#[derive(Debug, Clone, Default)]
pub struct ServerConfig {
    /// Directories that file-touching commands may read or write. Empty means
    /// no file access at all.
    pub allow_paths: Vec<PathBuf>,
}

pub struct McpServer {
    registry: Registry,
    session: Session,
    sandbox: sandbox::Sandbox,
    initialized: bool,
    protocol: Option<String>,
}

impl McpServer {
    pub fn new(config: ServerConfig) -> Self {
        Self {
            registry: Registry::builtin(),
            session: Session::new(),
            sandbox: sandbox::Sandbox::new(&config.allow_paths),
            initialized: false,
            protocol: None,
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Negotiated protocol version, once `initialize` succeeded.
    pub fn protocol(&self) -> Option<&str> {
        self.protocol.as_deref()
    }

    pub fn tool_count(&self) -> usize {
        tools::definitions().len()
    }

    /// Handles one JSON-RPC message; returns the response line, or `None` for
    /// notifications.
    pub fn handle_message(&mut self, line: &str) -> Option<String> {
        if line.len() > MAX_MESSAGE_BYTES {
            return Some(
                error_response(&Value::Null, INVALID_REQUEST, "message too large").to_string(),
            );
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(
                    error_response(&Value::Null, PARSE_ERROR, &format!("parse error: {e}"))
                        .to_string(),
                );
            }
        };
        if msg.is_array() {
            return Some(
                error_response(
                    &Value::Null,
                    INVALID_REQUEST,
                    "JSON-RPC batching is not supported by MCP",
                )
                .to_string(),
            );
        }
        let id = msg.get("id").cloned();
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            // A response from the client (we send no requests) or garbage.
            return id.map(|id| error_response(&id, INVALID_REQUEST, "missing method").to_string());
        };
        if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return id.map(|id| {
                error_response(&id, INVALID_REQUEST, "jsonrpc must be \"2.0\"").to_string()
            });
        }
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            // Notification: no response, ever.
            if method == "notifications/initialized" {
                self.initialized = true;
            }
            return None;
        };
        let result = self.dispatch(method, &params);
        Some(
            match result {
                Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
                Err((code, m)) => error_response(&id, code, &m),
            }
            .to_string(),
        )
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => Ok(self.initialize(params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::definitions() })),
            "tools/call" => {
                if self.protocol.is_none() {
                    return Err((INVALID_REQUEST, "call initialize first".into()));
                }
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or((INVALID_PARAMS, "tools/call needs a tool name".to_owned()))?;
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                tools::call(
                    &self.registry,
                    &mut self.session,
                    &self.sandbox,
                    name,
                    &args,
                )
            }
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            other => Err((METHOD_NOT_FOUND, format!("method not found: {other}"))),
        }
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        let version = SUPPORTED_PROTOCOL_VERSIONS
            .iter()
            .find(|v| **v == requested)
            .or(SUPPORTED_PROTOCOL_VERSIONS.first())
            .copied()
            .unwrap_or("2025-06-18");
        self.protocol = Some(version.to_owned());
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "circuitcraft", "title": "CircuitCraft", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "CircuitCraft EDA. Write requirements and tolerances first, build with `batch`, then verify with \
                `probe_signals`, `run_drc_erc` and `screenshot`. Use `find_commands` to discover engine commands and \
                `skill_reference` for workflow guides."
        })
    }

    /// Serves newline-delimited JSON-RPC until EOF.
    pub fn serve<R: BufRead, W: Write>(
        &mut self,
        mut input: R,
        mut output: W,
    ) -> std::io::Result<()> {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = std::io::Read::take(input.by_ref(), MAX_MESSAGE_BYTES as u64 + 1)
                .read_until(b'\n', &mut buf)?;
            if n == 0 {
                return Ok(());
            }
            let oversized = buf.len() > MAX_MESSAGE_BYTES;
            if oversized {
                // Drain the rest of the oversized line.
                let mut sink = Vec::new();
                input.read_until(b'\n', &mut sink)?;
            }
            let text = String::from_utf8_lossy(&buf);
            let line = text.trim();
            if line.is_empty() {
                continue;
            }
            let reply = if oversized {
                Some(error_response(&Value::Null, INVALID_REQUEST, "message too large").to_string())
            } else {
                self.handle_message(line)
            };
            if let Some(r) = reply {
                output.write_all(r.as_bytes())?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
        }
    }
}

fn error_response(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests;
