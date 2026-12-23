//! A digital pin bus for running a microcontroller without an analog
//! circuit: a pin reads what is driven on it, a pull-up reads high unless
//! a level is applied from outside, and every change of drive is recorded
//! with the cycle it happened at.

use crate::{Logic, PinBus, PinDrive, PinId};
use std::collections::BTreeMap;

/// One recorded change of what a pin is driven with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinChange {
    /// CPU cycle at the end of the instruction that made the change.
    pub cycle: u64,
    pub pin: PinId,
    pub drive: PinDrive,
}

#[derive(Debug, Clone)]
pub struct DigitalPins {
    drives: BTreeMap<PinId, PinDrive>,
    inputs: BTreeMap<PinId, Logic>,
    pending: Vec<(PinId, PinDrive)>,
    changes: Vec<PinChange>,
    limit: usize,
    dropped: u64,
    vcc: f64,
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
        }
    }

    /// Applies a level from outside (a button, another chip); `Unknown`
    /// lets the pin float again.
    pub fn set_input(&mut self, pin: PinId, level: Logic) {
        if level == Logic::Unknown {
            self.inputs.remove(&pin);
        } else {
            self.inputs.insert(pin, level);
        }
    }

    /// Stamps the changes made since the last call with `cycle`.
    pub fn commit(&mut self, cycle: u64) {
        for (pin, drive) in self.pending.drain(..) {
            if self.changes.len() < self.limit {
                self.changes.push(PinChange { cycle, pin, drive });
            } else {
                self.dropped += 1;
            }
        }
    }

    /// Forgets what the device drives and the recorded changes (after a
    /// reset of the device); levels applied from outside stay.
    pub fn reset_drives(&mut self) {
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
        let outside = self.inputs.get(&pin).copied();
        match self.driven(pin) {
            PinDrive::High => Logic::High,
            PinDrive::Low => Logic::Low,
            PinDrive::PullUp => outside.unwrap_or(Logic::High),
            PinDrive::HighZ => outside.unwrap_or(Logic::Unknown),
        }
    }

    fn drive(&mut self, pin: PinId, drive: PinDrive) {
        if self.driven(pin) != drive {
            self.drives.insert(pin, drive);
            self.pending.push((pin, drive));
        }
    }

    fn voltage(&self, pin: PinId) -> f64 {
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
        p.commit(10);
        p.drive(a, PinDrive::Low);
        p.commit(12);
        assert_eq!(p.changes().len(), 2);
        assert_eq!(p.dropped(), 1);
        assert_eq!(p.changes()[1].cycle, 10);
    }
}
