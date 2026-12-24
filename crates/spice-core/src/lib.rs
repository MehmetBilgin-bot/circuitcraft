//! Layer 1: a pure-Rust Modified Nodal Analysis (MNA) circuit simulator.
//!
//! * No C dependencies, no global state: every analysis is a pure function of
//!   its inputs, so identical circuits always yield bit-identical results and
//!   independent simulations can run on separate threads.
//! * Supported: `.op`, `.dc` (source sweep) and `.tran` (trapezoidal or
//!   backward Euler, error-controlled time step that hits every output point
//!   and source breakpoint) for R, C, L, independent V and I sources, linear
//!   controlled sources and junction diodes (Newton-Raphson with junction
//!   limiting, gmin and source stepping); `.ac` small-signal. Linear systems
//!   above 100 unknowns use a sparse LU.
//! * Transistors: Gummel-Poon BJT, MOSFET levels 1 and 3, BSIM3v3
//!   ([`bsim3`], `LEVEL` 8/49) and BSIM4 ([`bsim4`], `LEVEL` 14/54).
//! * `.noise`: thermal, shot and flicker noise at the operating point, with
//!   each device's share.
//! * `.four`: harmonics and total harmonic distortion of the steady state
//!   ([`fourier`]).
//! * `.meas`: measurements on the curves of any analysis ([`measure`]).
//! * A run can be followed and stopped from another thread ([`control`]).
//! * Temperature: one circuit temperature (`.temp`) and nominal temperature
//!   (`tnom`); resistor `TC1`/`TC2`, diode `IS(T)` with `XTI`/`EG` and the
//!   thermal voltage follow it, and `.dc temp` sweeps it.
#![forbid(unsafe_code)]

pub mod analysis;
pub mod bjt;
mod bsim;
pub mod bsim3;
pub mod bsim4;
pub mod circuit;
pub mod control;
pub mod cosim;
mod dims;
mod dual;
pub mod error;
pub mod examples;
pub mod expr;
pub mod fourier;
pub mod include;
pub mod measure;
mod mna;
pub mod mos3;
pub mod mosfet;
pub mod netlist;
pub mod noise;
pub mod params;
pub mod waveform;

pub use analysis::{
    AcResult, AcSpec, AcSweep, ComplexSeries, DcSweepResult, DcSweepSpec, EDGE_TIME,
    IntegrationMethod, OpResult, TEMP_SWEEP, TranCheckpoint, TranResult, TranSpec, run_ac,
    run_dc_sweep, run_op, run_tran, run_tran_segment, run_tran_with,
};
pub use bjt::{BjtModel, Polarity};
pub use circuit::{
    AcExcitation, Circuit, DEFAULT_TEMP_C, DiodeModel, Element, ElementKind, FUSE_OPEN_OHMS,
    FuseModel, NodeId, NoiseDensity, Quantity, SwitchControl, SwitchModel, TEMP_RANGE_C,
    TempCoeffs, thermal_voltage,
};
pub use control::RunControl;
pub use cosim::{CoDevices, CoStep, Resistance};
pub use error::SpiceError;
pub use fourier::{
    FourierPeriod, FourierResult, FourierSpec, Harmonic, Spectrum, run_fourier, source_frequency,
};
pub use mosfet::{Channel, MosGeometry, MosModel};
pub use noise::{NoiseContribution, NoiseResult, NoiseSpec, run_noise};
pub use waveform::Waveform;
