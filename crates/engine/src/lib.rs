//! Layer 3: the command engine.
//!
//! Every user-visible action is a named command with a JSON input schema and a
//! JSON output schema. The toolbar, dialogs, CLI, scripts and the MCP server
//! all go through [`Registry::call`]; commands never open UI.
#![forbid(unsafe_code)]

pub mod boards;
pub mod bom;
pub mod bus;
pub mod capture;
mod commands;
mod convert;
pub mod job;
pub mod layout;
pub mod opamp;
pub mod parts;
pub mod pcb;
pub mod pdf;
pub mod print;
pub mod registry;
pub mod schema;
pub mod sheets;
pub mod spice_io;
mod spice_sheets;
pub mod zip;

use cc_doc::Document;
use cc_doc::history::History;
use cc_spice_core::{AcResult, DcSweepResult, OpResult};
use serde_json::{Value, json};
use thiserror::Error;

pub mod examples;
/// Open-loop gain of an op-amp without a `gain` parameter.
pub use cc_spice_core::measure::{
    Domain as MeasureDomain, Mark, Outcome as MeasureOutcome, Trace as MeasureTrace,
};
pub use cc_spice_core::{
    DEFAULT_TEMP_C, RunControl, Spectrum, TEMP_RANGE_C, TEMP_SWEEP, TranResult,
};
pub use commands::live::{LED_FULL_CURRENT, MAX_LIVE_STEP, toggle_param};
pub use commands::mcu::{
    ADC_SERIAL_ASM, BLINK_ASM, CLOCK_HZ, Chip, ChipKind, McuRun, TIMER_BLINK_ASM, UNO_PANEL_ASM,
    UNO_RAMP_ASM,
};
pub use commands::mcu_arm::{
    STM32_ADC_ASM, STM32_BLINK_ASM, STM32_BUTTON_ASM, STM32_CLOCK_ASM, STM32_PANEL_ASM,
    STM32_SERIAL_ASM, STM32_TIMER_ASM,
};
pub use commands::measure::{parse as parse_measure_script, trace as measure_trace};
pub use convert::{
    OPAMP_GAIN, component_default, component_symbol, default_param, subcircuit_definition,
};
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
    /// A common design mistake recognised before simulation; `kind` gives
    /// clients a stable id to explain it (translated in the UI).
    #[error("invalid parameters: {message}")]
    Diagnosed {
        kind: Diagnosis,
        subject: String,
        message: String,
    },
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
            Self::InvalidParams(_) | Self::Diagnosed { .. } => "invalid_params",
            Self::Doc(_) => "document",
            Self::Sim(cc_spice_core::SpiceError::Stopped) => "stopped",
            Self::Sim(_) => "simulation",
            Self::Unsupported(_) => "unsupported",
            Self::Io(_) => "io",
            Self::Batch { .. } => "batch",
        }
    }

    /// The explanation without the category that [`Self::code`] names, for
    /// places that show both.
    pub fn detail(&self) -> String {
        match self {
            Self::InvalidParams(m)
            | Self::Unsupported(m)
            | Self::Io(m)
            | Self::Diagnosed { message: m, .. } => m.clone(),
            _ => self.to_string(),
        }
    }

    /// Whether the command ended because somebody stopped the simulation.
    pub fn is_stopped(&self) -> bool {
        match self {
            Self::Sim(cc_spice_core::SpiceError::Stopped) => true,
            Self::Batch { source, .. } => source.is_stopped(),
            _ => false,
        }
    }

    /// Beginner-friendly explanation of the error, when it is a recognised
    /// design mistake: a stable [`Diagnosis`] and the part, pin or signal it
    /// concerns.
    pub fn hint(&self) -> Option<(Diagnosis, String)> {
        match self {
            Self::Diagnosed { kind, subject, .. } => Some((*kind, subject.clone())),
            Self::Sim(cc_spice_core::SpiceError::Singular { unknown }) => {
                Some((Diagnosis::Floating, unknown.clone()))
            }
            Self::Sim(cc_spice_core::SpiceError::NoConvergence(_)) => {
                Some((Diagnosis::NoConvergence, String::new()))
            }
            Self::Batch { source, .. } => source.hint(),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        match self.hint() {
            Some((kind, subject)) => json!({
                "code": self.code(),
                "message": self.to_string(),
                "hint": { "id": kind.id(), "subject": subject }
            }),
            None => json!({ "code": self.code(), "message": self.to_string() }),
        }
    }
}

/// Recognised beginner mistakes. Ids are stable API (`hint.<id>` in the UI
/// catalogs, `hint.id` in JSON errors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Diagnosis {
    /// The schematic has no parts other than ground.
    EmptyCircuit,
    /// No ground symbol: there is no 0 V reference.
    NoGround,
    /// A pin (`subject`, e.g. `R1.2`) has no wire.
    UnconnectedPin,
    /// A part (`subject`) has no value.
    MissingValue,
    /// A part's value (`subject`) could not be read, e.g. `1kk`.
    BadValue,
    /// Singular matrix near `subject`: floating node, source loop or cut-set.
    Floating,
    /// Newton-Raphson did not converge.
    NoConvergence,
}

impl Diagnosis {
    pub const ALL: [Diagnosis; 7] = [
        Diagnosis::EmptyCircuit,
        Diagnosis::NoGround,
        Diagnosis::UnconnectedPin,
        Diagnosis::MissingValue,
        Diagnosis::BadValue,
        Diagnosis::Floating,
        Diagnosis::NoConvergence,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Diagnosis::EmptyCircuit => "empty_circuit",
            Diagnosis::NoGround => "no_ground",
            Diagnosis::UnconnectedPin => "unconnected_pin",
            Diagnosis::MissingValue => "missing_value",
            Diagnosis::BadValue => "bad_value",
            Diagnosis::Floating => "floating",
            Diagnosis::NoConvergence => "no_convergence",
        }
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
    pub last_noise: Option<cc_spice_core::NoiseResult>,
    pub last_fourier: Option<cc_spice_core::FourierResult>,
    /// What the last `sim.measure` found.
    pub last_measure: Option<Vec<MeasureOutcome>>,
    /// The last `sim.monte_carlo` result, as the command returned it.
    pub last_monte_carlo: Option<serde_json::Value>,
    /// Incremented on every successful mutating command.
    pub revision: u64,
    /// The live simulation, while one runs (`sim.live_start`). Document
    /// changes do not stop it: the next segment uses the new values.
    pub live: Option<LiveRun>,
    /// The microcontroller of the MCU tab (`mcu.load`, `mcu.step`).
    pub mcu: Option<Box<McuRun>>,
    /// Follows and stops the simulations this session runs ([`job`]).
    pub control: RunControl,
}

/// A running live simulation: where it stopped (none before the first
/// segment) and its temperature.
#[derive(Debug, Clone)]
pub struct LiveRun {
    pub checkpoint: Option<cc_spice_core::TranCheckpoint>,
    pub temp: Option<f64>,
    /// The microcontroller boards on the schematic, running their programs.
    pub boards: boards::Boards,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// The document with its schematic flattened ([`cc_doc::Schematic::flat`])
    /// and without a board: what an analysis that changes parts works on.
    pub(crate) fn flat_doc(&self) -> Result<Document> {
        Ok(Document {
            format_version: self.doc.format_version,
            title: self.doc.title.clone(),
            schematic: self.doc.schematic.flat()?.into_owned(),
            board: Default::default(),
            parameters: self.doc.parameters.clone(),
            measure_script: self.doc.measure_script.clone(),
        })
    }

    /// Drops cached simulation results (after any document change).
    pub fn clear_results(&mut self) {
        self.last_op = None;
        self.last_tran = None;
        self.last_dc = None;
        self.last_ac = None;
        self.last_noise = None;
        self.last_fourier = None;
        self.last_measure = None;
        self.last_monte_carlo = None;
    }

    pub fn new() -> Self {
        Self {
            doc: Document::new("untitled"),
            history: History::new(256),
            last_op: None,
            last_tran: None,
            last_dc: None,
            last_ac: None,
            last_noise: None,
            last_fourier: None,
            last_measure: None,
            last_monte_carlo: None,
            revision: 0,
            live: None,
            mcu: None,
            control: RunControl::default(),
        }
    }
}

#[cfg(test)]
mod analog_tests;
#[cfg(test)]
mod blue_pill_tests;
#[cfg(test)]
mod bus_tests;
#[cfg(test)]
mod fourier_tests;
#[cfg(test)]
mod ipc2581_tests;
#[cfg(test)]
mod job_tests;
#[cfg(test)]
mod mcu_arm_tests;
#[cfg(test)]
mod measure_tests;
#[cfg(test)]
mod mos_model_tests;
#[cfg(test)]
mod own_tests;
#[cfg(test)]
mod sheet_tests;
#[cfg(test)]
mod spice_sheet_tests;
#[cfg(test)]
mod tests;
