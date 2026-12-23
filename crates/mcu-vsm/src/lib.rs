//! Layer 1: microcontroller co-simulation ("virtual system model") interfaces.
//!
//! The crate defines the abstract contract between digital devices and the
//! analog solver:
//! * [`ClockedDevice`] — anything that advances in discrete clock cycles.
//! * [`PinBus`] — the device's view of its pins; the analog bridge implements it.
//! * [`bridge`] — logic thresholds and drive strengths for the hybrid
//!   analog/digital boundary.
//! * [`scheduler::CoSimScheduler`] — deterministic multi-device time ordering.
//!
//! Phase 1 targets AVR (ATmega328P, the Arduino Uno's chip): [`avr`] runs
//! its complete instruction set with GPIO and external/pin-change
//! interrupts, and [`avr::asm`] assembles programs for it. [`pins`] is a
//! digital pin bus for running without an analog circuit. Phase 2 (ARM
//! Cortex-M3/M4, STM32F1/F4) plugs into the same traits via
//! [`cortex_m::MemoryMappedPeripheral`].
#![forbid(unsafe_code)]

pub mod avr;
pub mod bridge;
pub mod cortex_m;
pub mod hex;
pub mod pins;
pub mod scheduler;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum VsmError {
    #[error("not yet supported: {0}")]
    Unsupported(String),
    #[error("firmware image error at line {line}: {message}")]
    Firmware { line: usize, message: String },
    #[error("bus fault at address {address:#x}: {message}")]
    BusFault { address: u32, message: String },
    #[error("limit exceeded: {0}")]
    Limit(String),
}

pub type Result<T> = std::result::Result<T, VsmError>;

/// Simulation time in picoseconds (u64 covers ~213 days).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct SimTime(pub u64);

impl SimTime {
    pub const PS_PER_S: u64 = 1_000_000_000_000;

    pub fn from_seconds(s: f64) -> Option<Self> {
        let ps = s * Self::PS_PER_S as f64;
        (ps.is_finite() && ps >= 0.0 && ps < u64::MAX as f64).then(|| Self(ps.round() as u64))
    }

    pub fn as_seconds(self) -> f64 {
        self.0 as f64 / Self::PS_PER_S as f64
    }

    pub fn checked_add(self, ps: u64) -> Option<Self> {
        self.0.checked_add(ps).map(Self)
    }
}

/// Identifier of a device pin (e.g. AVR `PB5` = port B bit 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PinId(pub u16);

/// Logic level as seen by a digital input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Logic {
    Low,
    High,
    /// Voltage between thresholds, or a floating input.
    Unknown,
}

/// What a digital output drives onto a pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PinDrive {
    Low,
    High,
    HighZ,
    PullUp,
}

/// The device's view of its pins. Implemented by the analog/digital bridge.
pub trait PinBus {
    fn read(&self, pin: PinId) -> Logic;
    fn drive(&mut self, pin: PinId, drive: PinDrive);
    /// Analog voltage at a pin (for ADC peripherals).
    fn voltage(&self, pin: PinId) -> f64;
    /// A number that differs whenever [`PinBus::read`] could give another
    /// answer than before, so that a device need not read again; `None`
    /// when the bus does not keep one.
    fn revision(&self) -> Option<u64> {
        None
    }
}

/// Anything that advances in discrete clock cycles.
///
/// Contract: `step` executes at least one cycle unless it returns an error, is
/// deterministic given the same state and pin inputs, and never blocks.
pub trait ClockedDevice {
    fn name(&self) -> &str;
    fn clock_hz(&self) -> u64;
    fn reset(&mut self);
    /// Executes one instruction (or one clock for non-CPU devices) and returns
    /// the number of cycles consumed.
    fn step(&mut self, pins: &mut dyn PinBus) -> Result<u32>;

    /// Picoseconds per clock cycle (0 if the clock is not configured).
    fn cycle_ps(&self) -> u64 {
        SimTime::PS_PER_S.checked_div(self.clock_hz()).unwrap_or(0)
    }
}
