//! Following and stopping a running analysis from outside.
//!
//! A [`RunControl`] travels with the circuit ([`crate::Circuit::set_control`]):
//! the solver reports through it how far it is and gives up with
//! [`SpiceError::Stopped`] soon after [`RunControl::stop`]. It never takes
//! part in the mathematics: an analysis that is not stopped gives the same
//! bits with and without one.

use crate::error::{Result, SpiceError};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Default)]
struct Shared {
    stop: AtomicBool,
    /// Bits of the finished fraction. Fractions are not negative, so their
    /// bits order as they do and the largest report wins.
    done: AtomicU64,
}

/// Handle on a run: clones share the stop request and the progress. The
/// default one belongs to nobody and costs nothing.
#[derive(Debug, Clone, Default)]
pub struct RunControl {
    shared: Option<Arc<Shared>>,
    /// The part of the whole run that this handle's reports cover.
    from: f64,
    span: f64,
}

/// Circuits are equal whoever watches them.
impl PartialEq for RunControl {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl RunControl {
    /// A control for a whole run.
    pub fn new() -> Self {
        Self {
            shared: Some(Arc::default()),
            from: 0.0,
            span: 1.0,
        }
    }

    /// Asks the run to end. Asking twice changes nothing.
    pub fn stop(&self) {
        if let Some(s) = &self.shared {
            s.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.shared
            .as_ref()
            .is_some_and(|s| s.stop.load(Ordering::Relaxed))
    }

    /// [`SpiceError::Stopped`] once somebody asked for it.
    pub fn check(&self) -> Result<()> {
        if self.is_stopped() {
            return Err(SpiceError::Stopped);
        }
        Ok(())
    }

    /// The finished fraction of the whole run, 0..=1. It never falls, and
    /// stays 0 while the length of the run is not known.
    pub fn progress(&self) -> f64 {
        self.shared
            .as_ref()
            .map_or(0.0, |s| f64::from_bits(s.done.load(Ordering::Relaxed)))
    }

    /// Reports the finished fraction of the part this handle covers.
    pub fn report(&self, fraction: f64) {
        if let Some(s) = &self.shared
            && self.span > 0.0
            && fraction > 0.0
        {
            let done = (self.from + self.span * fraction.min(1.0)).min(1.0);
            s.done.fetch_max(done.to_bits(), Ordering::Relaxed);
        }
    }

    /// The handle for part `k` (from 0) of `n` equally long parts.
    pub fn part(&self, k: usize, n: usize) -> Self {
        let n = n.max(1) as f64;
        Self {
            shared: self.shared.clone(),
            from: self.from + self.span * (k as f64 / n),
            span: self.span / n,
        }
    }

    /// The handle for work whose reports would mislead, such as one of
    /// several runs side by side: it only listens for the stop request.
    pub fn quiet(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            from: self.from,
            span: 0.0,
        }
    }
}

#[cfg(test)]
mod tests;
