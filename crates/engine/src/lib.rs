//! Layer 3: the command engine.
//!
//! Every user-visible action is a named command with a JSON input schema and a
//! JSON output schema. The toolbar, dialogs, CLI, scripts and the MCP server
//! all go through [`Registry::call`]; commands never open UI.
#![forbid(unsafe_code)]

pub mod capture;
mod commands;
mod convert;
pub mod registry;
pub mod schema;

use cc_doc::Document;
use cc_doc::history::History;
use cc_spice_core::{AcResult, DcSweepResult, OpResult, TranResult};
use serde_json::{Value, json};
use thiserror::Error;

pub mod examples;
pub use registry::{CommandSpec, Registry};

#[derive(Debug, Clone, PartialEq, Error)]
pub enum EngineError {
    #[error("unknown command {0:?}")]
    UnknownCommand(String),
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    #[error(transparent)]
    Doc(#[from] cc_doc::DocError),
    #[error(transparent)]
    Sim(#[from] cc_spice_core::SpiceError),
    #[error("not yet supported: {0}")]
    Unsupported(String),
    #[error("i/o error: {0}")]
    Io(String),
    #[error("batch step {index} ({command}) failed: {source}")]
    Batch {
        index: usize,
        command: String,
        source: Box<EngineError>,
    },
}

impl EngineError {
    /// Stable machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownCommand(_) => "unknown_command",
            Self::InvalidParams(_) => "invalid_params",
            Self::Doc(_) => "document",
            Self::Sim(_) => "simulation",
            Self::Unsupported(_) => "unsupported",
            Self::Io(_) => "io",
            Self::Batch { .. } => "batch",
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "code": self.code(), "message": self.to_string() })
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// One isolated editing/simulation session. No global state: create as many
/// as needed, one per thread if desired.
#[derive(Debug, Clone)]
pub struct Session {
    pub doc: Document,
    pub history: History<Document>,
    pub last_op: Option<OpResult>,
    pub last_tran: Option<TranResult>,
    pub last_dc: Option<DcSweepResult>,
    pub last_ac: Option<AcResult>,
    /// Incremented on every successful mutating command.
    pub revision: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// Drops cached simulation results (after any document change).
    pub fn clear_results(&mut self) {
        self.last_op = None;
        self.last_tran = None;
        self.last_dc = None;
        self.last_ac = None;
    }

    pub fn new() -> Self {
        Self {
            doc: Document::new("untitled"),
            history: History::new(256),
            last_op: None,
            last_tran: None,
            last_dc: None,
            last_ac: None,
            revision: 0,
        }
    }
}

#[cfg(test)]
mod tests;
