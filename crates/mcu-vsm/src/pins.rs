//! A digital pin bus for running a microcontroller without an analog
//! circuit: a pin reads what is driven on it, a pull-up reads high unless
//! a level or a voltage is applied from outside, and every change of drive
//! is recorded with the cycle and time it happened at. A voltage applied
//! from outside reads as a logic level through the bus's thresholds (0.3 ·
//! Vcc and 0.6 · Vcc unless told otherwise) and reaches the ADC as it is.

use crate::bridge::Thresholds;
use crate::{Logic, PinBus, PinDrive, PinId, SimTime};
use std::collections::BTreeMap;

/// One recorded change of what a pin is driven with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinChange {
    /// CPU cycle at the end of the instruction that made the change.
    pub cycle: u64,
    /// Simulated time then.
    pub time: SimTime,
    pub pin: PinId,
    pub drive: PinDrive,
}

/// What is applied to a pin from outside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Level(Logic),
    Volts(f64),
}

#[derive(Debug, Clone)]
pub struct DigitalPins {
    drives: BTreeMap<PinId, PinDrive>,
    inputs: BTreeMap<PinId, Input>,
    pending: Vec<(PinId, PinDrive)>,
    changes: Vec<PinChange>,
    limit: usize,
    dropped: u64,
    vcc: f64,
    thresholds: Thresholds,
    /// Counts what may change a reading.
    revision: u64,
}

impl DigitalPins {
    /// A bus at supply `vcc` that records at most `limit` changes.
    pub fn new(vcc: f64, limit: usize) -> Self {
        Self {
            drives: BTreeMap::new(),
            inputs: BTreeMap::new(),
            pending: Vec::new(),
            changes: Vec::new(),
            limit,
            dropped: 0,
            vcc,
            thresholds: Thresholds::cmos(vcc),
            revision: 0,
        }
    }

    /// The same bus with other input thresholds.
    pub fn with_thresholds(mut self, thresholds: Thresholds) -> Self {
        self.thresholds = thresholds;
        self
    }

    pub fn vcc(&self) -> f64 {
        self.vcc
    }

    /// Applies a level from outside (a button, another chip); `Unknown`
    /// lets the pin float again.
    pub fn set_input(&mut self, pin: PinId, level: Logic) {
        self.revision += 1;
        if level == Logic::Unknown {
            self.inputs.remove(&pin);
        } else {
            self.inputs.insert(pin, Input::Level(level));
        }
    }

    /// Applies a voltage from outside (a potentiometer, a sensor).
    /// Values that are not finite let the pin float.
    pub fn set_voltage(&mut self, pin: PinId, volts: f64) {
        self.revision += 1;
        if volts.is_finite() {
            self.inputs.insert(pin, Input::Volts(volts));
        } else {
            self.inputs.remove(&pin);
        }
    }

    /// What is applied to a pin from outside.
    pub fn input(&self, pin: PinId) -> Option<Input> {
        self.inputs.get(&pin).copied()
    }

    fn outside_level(&self, pin: PinId) -> Option<Logic> {
        self.inputs.get(&pin).map(|i| match i {
            Input::Level(l) => *l,
            Input::Volts(v) => self.thresholds.classify(*v),
        })
    }

    /// Stamps the changes made since the last call with `cycle` and `time`.
    pub fn commit(&mut self, cycle: u64, time: SimTime) {
        for (pin, drive) in self.pending.drain(..) {
            if self.changes.len() < self.limit {
                self.changes.push(PinChange {
                    cycle,
                    time,
                    pin,
                    drive,
                });
            } else {
                self.dropped += 1;
            }
        }
    }

    /// Forgets what the device drives and the recorded changes (after a
    /// reset of the device); levels applied from outside stay.
    pub fn reset_drives(&mut self) {
        self.revision += 1;
        self.drives.clear();
        self.pending.clear();
        self.changes.clear();
        self.dropped = 0;
    }

    pub fn changes(&self) -> &[PinChange] {
        &self.changes
    }

    /// Changes that did not fit in the record.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// What the device drives a pin with now.
    pub fn driven(&self, pin: PinId) -> PinDrive {
        self.drives.get(&pin).copied().unwrap_or(PinDrive::HighZ)
    }
}

impl PinBus for DigitalPins {
    fn read(&self, pin: PinId) -> Logic {
        let outside = self.outside_level(pin);
        match self.driven(pin) {
            PinDrive::High => Logic::High,
            PinDrive::Low => Logic::Low,
            PinDrive::PullUp => outside.unwrap_or(Logic::High),
            PinDrive::PullDown => outside.unwrap_or(Logic::Low),
            PinDrive::HighZ => outside.unwrap_or(Logic::Unknown),
        }
    }

    fn drive(&mut self, pin: PinId, drive: PinDrive) {
        if self.driven(pin) != drive {
            self.revision += 1;
            self.drives.insert(pin, drive);
            self.pending.push((pin, drive));
        }
    }

    fn revision(&self) -> Option<u64> {
        Some(self.revision)
    }

    fn voltage(&self, pin: PinId) -> f64 {
        if let (PinDrive::HighZ | PinDrive::PullUp | PinDrive::PullDown, Some(Input::Volts(v))) =
            (self.driven(pin), self.inputs.get(&pin))
        {
            return *v;
        }
        match self.read(pin) {
            Logic::High => self.vcc,
            Logic::Low => 0.0,
            Logic::Unknown => self.vcc / 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_inputs_and_records() {
        let mut p = DigitalPins::new(5.0, 2);
        let a = PinId(5);
        assert_eq!(p.read(a), Logic::Unknown);
        p.drive(a, PinDrive::PullUp);
        assert_eq!(p.read(a), Logic::High);
        p.set_input(a, Logic::Low);
        assert_eq!(p.read(a), Logic::Low);
        assert_eq!(p.voltage(a), 0.0);
        p.drive(a, PinDrive::High);
        p.drive(a, PinDrive::High);
        assert_eq!(p.read(a), Logic::High);
        p.commit(10, SimTime(7));
        p.drive(a, PinDrive::Low);
        p.commit(12, SimTime(8));
        assert_eq!(p.changes().len(), 2);
        assert_eq!(p.dropped(), 1);
        assert_eq!(p.changes()[1].cycle, 10);
        assert_eq!(p.changes()[1].time, SimTime(7));
        let b = PinId(9);
        p.set_voltage(b, 2.0);
        assert_eq!(p.read(b), Logic::Unknown);
        assert_eq!(p.voltage(b), 2.0);
        p.set_voltage(b, 3.5);
        assert_eq!(p.read(b), Logic::High);
        p.set_voltage(b, 1.0);
        assert_eq!(p.read(b), Logic::Low);
        assert_eq!(p.input(b), Some(Input::Volts(1.0)));
        p.set_voltage(b, f64::NAN);
        assert_eq!(p.input(b), None);
    }
}
