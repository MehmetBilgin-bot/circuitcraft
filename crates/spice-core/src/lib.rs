//! Layer 1: a pure-Rust Modified Nodal Analysis (MNA) circuit simulator.
//!
//! * No C dependencies, no global state: every analysis is a pure function of
//!   its inputs, so identical circuits always yield bit-identical results and
//!   independent simulations can run on separate threads.
//! * Supported in the vertical slice: `.op`, `.dc` (source sweep) and `.tran`
//!   (fixed step plus source breakpoints, trapezoidal or backward Euler) for
//!   R, C, L, independent V and I sources and junction diodes (Newton-Raphson
//!   with junction limiting, gmin and source stepping); `.ac` small-signal.
#![forbid(unsafe_code)]

pub mod analysis;
pub mod circuit;
pub mod error;
pub mod examples;
mod mna;
pub mod netlist;
pub mod waveform;

pub use analysis::{
    AcResult, AcSpec, AcSweep, ComplexSeries, DcSweepResult, DcSweepSpec, IntegrationMethod,
    OpResult, TranResult, TranSpec, run_ac, run_dc_sweep, run_op, run_tran,
};
pub use circuit::{AcExcitation, Circuit, DiodeModel, Element, ElementKind, NodeId};
pub use error::SpiceError;
pub use waveform::Waveform;
