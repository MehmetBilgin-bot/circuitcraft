//! Layer 2: the document model. It knows about components, connections, nets,
//! boards and history — and nothing about commands, simulation or UI.
#![forbid(unsafe_code)]

pub mod history;
pub mod schematic;

use cc_pcb_geom::board::Board;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

pub use schematic::{
    BusSlip, CLIP_FORMAT, Component, ComponentKind, Connection, Fragment, Level, LevelPin,
    MosModelDef, Net, OwnEntry, OwnFootprint, OwnMap, OwnValues, PinRef, Program, ROTATIONS,
    Schematic, Sheet, SheetPin, SourceWave, SubcircuitDef, SubcircuitParam, rotate_local,
};

/// Current on-disk format version.
pub const FORMAT_VERSION: u32 = 1;
/// Largest document file accepted by [`Document::from_json`].
pub const MAX_DOC_BYTES: usize = 32 * 1024 * 1024;
/// Longest measurement script a document keeps.
pub const MAX_MEASURE_SCRIPT: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum DocError {
    #[error("invalid document: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported document format version {0} (expected {FORMAT_VERSION})")]
    Version(u32),
    #[error("limit exceeded: {0}")]
    Limit(String),
}

pub type Result<T> = std::result::Result<T, DocError>;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Document {
    pub format_version: u32,
    pub title: String,
    pub schematic: Schematic,
    pub board: Board,
    /// Free-form design parameters (e.g. `VCC = 5`).
    pub parameters: BTreeMap<String, String>,
    /// The measurement script (`sim.measure`): analysis cards and `.meas`
    /// statements as text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub measure_script: String,
}

impl Document {
    pub fn new(title: &str) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            title: title.to_owned(),
            ..Self::default()
        }
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| DocError::Invalid(e.to_string()))
    }

    pub fn from_json(text: &str) -> Result<Self> {
        if text.len() > MAX_DOC_BYTES {
            return Err(DocError::Limit(format!(
                "document larger than {MAX_DOC_BYTES} bytes"
            )));
        }
        let raw: serde_json::Value =
            serde_json::from_str(text).map_err(|e| DocError::Invalid(e.to_string()))?;
        let mut doc: Self =
            serde_json::from_value(migrate(raw)?).map_err(|e| DocError::Invalid(e.to_string()))?;
        doc.schematic.validate()?;
        if doc.measure_script.len() > MAX_MEASURE_SCRIPT {
            return Err(DocError::Limit(format!(
                "measurement script longer than {MAX_MEASURE_SCRIPT} bytes"
            )));
        }
        doc.board
            .validate()
            .map_err(|e| DocError::Invalid(e.to_string()))?;
        // A pour's fill is derived data: compute it again rather than trust
        // what the file says, so connectivity and DRC see exact copper.
        if !doc.board.pours.is_empty() {
            cc_pcb_geom::pour::fill_pours(&mut doc.board);
        }
        Ok(doc)
    }
}

/// Upgrades an older document to [`FORMAT_VERSION`], one version at a time.
/// Each step is a pure JSON → JSON function with its own test, so old files
/// keep loading forever. Newer (unknown) versions are rejected.
pub fn migrate(mut doc: serde_json::Value) -> Result<serde_json::Value> {
    let version = doc
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| DocError::Invalid("missing format_version".into()))?;
    if version == 0 || version > FORMAT_VERSION {
        return Err(DocError::Version(version));
    }
    // Future steps: `if version < 2 { doc = v1_to_v2(doc)?; }` …
    if let Some(obj) = doc.as_object_mut() {
        obj.insert(
            "format_version".into(),
            serde_json::Value::from(FORMAT_VERSION),
        );
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_hostile_input() {
        let mut d = Document::new("t");
        d.schematic
            .add_component(ComponentKind::Resistor, Some("R1"), Some("1k".into()), None)
            .unwrap();
        assert!(!d.to_json().unwrap().contains("measure_script"));
        d.measure_script = ".op\n.meas op x FIND v(out)\n".into();
        let back = Document::from_json(&d.to_json().unwrap()).unwrap();
        assert_eq!(d, back);
        let mut long = d.clone();
        long.measure_script = "*".repeat(MAX_MEASURE_SCRIPT + 1);
        assert!(Document::from_json(&long.to_json().unwrap()).is_err());
        assert!(Document::from_json("{").is_err());
        assert!(Document::from_json("{\"format_version\": 99}").is_err());
        assert!(Document::from_json("[]").is_err());
    }
}
