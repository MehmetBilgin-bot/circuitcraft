//! Deterministic co-simulation scheduler. Devices advance in time order; ties
//! are broken by registration order, so runs are reproducible bit-for-bit.

use crate::{ClockedDevice, PinBus, Result, SimTime, VsmError};

pub struct CoSimScheduler {
    devices: Vec<(Box<dyn ClockedDevice + Send>, SimTime)>,
    now: SimTime,
}

impl Default for CoSimScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl CoSimScheduler {
    pub fn new() -> Self {
        Self {
            devices: Vec::new(),
            now: SimTime(0),
        }
    }

    pub fn add(&mut self, dev: Box<dyn ClockedDevice + Send>) {
        self.devices.push((dev, self.now));
    }

    pub fn now(&self) -> SimTime {
        self.now
    }

    /// Advances every device until it reaches `until` (or later). The analog
    /// solver is expected to call this once per accepted time step.
    pub fn run_until(&mut self, until: SimTime, pins: &mut dyn PinBus) -> Result<()> {
        loop {
            let next = self
                .devices
                .iter_mut()
                .enumerate()
                .filter(|(_, (_, t))| *t < until)
                .min_by_key(|(i, (_, t))| (*t, *i));
            let Some((_, (dev, t))) = next else { break };
            let ps = dev.cycle_ps();
            if ps == 0 {
                return Err(VsmError::Unsupported(format!(
                    "device {} has no clock",
                    dev.name()
                )));
            }
            let cycles = dev.step(pins)?;
            *t = t
                .checked_add(ps.saturating_mul(u64::from(cycles.max(1))))
                .ok_or_else(|| VsmError::Limit("simulation time overflow".into()))?;
        }
        self.now = until;
        Ok(())
    }
}
