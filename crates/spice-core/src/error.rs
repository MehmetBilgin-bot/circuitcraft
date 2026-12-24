use cc_math::MathError;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum SpiceError {
    #[error("invalid circuit: {0}")]
    InvalidCircuit(String),
    /// The MNA matrix is singular; `unknown` names the offending unknown
    /// (`v(net)` or `i(element)`).
    #[error(
        "invalid circuit: singular circuit matrix near unknown {unknown} (floating node, voltage-source loop or current-source cut-set?)"
    )]
    Singular { unknown: String },
    #[error("not yet supported: {0}")]
    Unsupported(String),
    #[error("netlist line {line}: {message}")]
    Parse { line: usize, message: String },
    #[error("no convergence: {0}")]
    NoConvergence(String),
    /// A co-simulated device stopped (a microcontroller program fault);
    /// the message names the device.
    #[error("{0}")]
    Device(String),
    /// Somebody asked the run to end ([`crate::RunControl::stop`]).
    #[error("the simulation was stopped")]
    Stopped,
    #[error("limit exceeded: {0}")]
    Limit(String),
    #[error("numerical failure: {0}")]
    Math(#[from] MathError),
}

pub type Result<T> = std::result::Result<T, SpiceError>;
