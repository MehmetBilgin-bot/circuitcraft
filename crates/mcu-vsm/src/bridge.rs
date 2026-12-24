//! Hybrid analog/digital boundary: converts node voltages to logic levels and
//! digital drives to Thevenin equivalents the MNA solver can stamp.

use crate::{Logic, PinDrive};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    pub vil: f64,
    pub vih: f64,
}

impl Thresholds {
    /// CMOS thresholds as a fraction of supply (0.3·Vcc / 0.6·Vcc).
    pub fn cmos(vcc: f64) -> Self {
        Self {
            vil: 0.3 * vcc,
            vih: 0.6 * vcc,
        }
    }

    /// The STM32F1's standard input thresholds (datasheet DS5319, I/O port
    /// characteristics): 0.35 · Vdd and 0.65 · Vdd.
    pub fn stm32(vdd: f64) -> Self {
        Self {
            vil: 0.35 * vdd,
            vih: 0.65 * vdd,
        }
    }

    pub fn classify(&self, v: f64) -> Logic {
        if !v.is_finite() {
            Logic::Unknown
        } else if v <= self.vil {
            Logic::Low
        } else if v >= self.vih {
            Logic::High
        } else {
            Logic::Unknown
        }
    }
}

/// Thevenin model of an output pin: `(open-circuit voltage, series resistance)`.
/// `None` means high impedance (no stamp).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriveModel {
    pub vcc: f64,
    pub r_out: f64,
    pub r_pullup: f64,
}

impl DriveModel {
    pub fn thevenin(&self, d: PinDrive) -> Option<(f64, f64)> {
        match d {
            PinDrive::Low => Some((0.0, self.r_out)),
            PinDrive::High => Some((self.vcc, self.r_out)),
            PinDrive::PullUp => Some((self.vcc, self.r_pullup)),
            PinDrive::PullDown => Some((0.0, self.r_pullup)),
            PinDrive::HighZ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_levels() {
        let t = Thresholds::cmos(5.0);
        assert_eq!(t.classify(0.2), Logic::Low);
        assert_eq!(t.classify(4.9), Logic::High);
        assert_eq!(t.classify(2.0), Logic::Unknown);
        assert_eq!(t.classify(f64::NAN), Logic::Unknown);
    }
}
