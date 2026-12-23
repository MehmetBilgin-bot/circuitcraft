//! Devices that run along with a transient, such as a microcontroller:
//! they read node voltages and set the resistance of resistors.
//!
//! The analog solver leads by one step. The step is solved with the
//! devices' present outputs, then the devices run through it and see the
//! node voltages on the straight line between its ends (the step control
//! keeps that line within its tolerance). When a device changes an output
//! inside the step, the step is solved again up to that instant, the
//! change is applied there, and both go on. The devices never run twice
//! through the same time, so they need no copies or rollback.

use crate::circuit::{Circuit, ElementKind, NodeId};
use crate::error::{Result, SpiceError};
use crate::mna;

/// A new resistance (Ω) for the resistor at an element index.
pub type Resistance = (usize, f64);

/// An analog step the devices run through.
#[derive(Debug, Clone, Copy)]
pub struct CoStep<'a> {
    pub t0: f64,
    pub t1: f64,
    pub(crate) x0: &'a [f64],
    pub(crate) x1: &'a [f64],
}

impl CoStep<'_> {
    /// Voltage of a node at the start and at the end of the step.
    pub fn voltage(&self, node: NodeId) -> (f64, f64) {
        (
            mna::node_voltage(self.x0, node),
            mna::node_voltage(self.x1, node),
        )
    }
}

/// Devices simulated together with a transient.
///
/// Contract: a run is a pure function of the devices' state and the steps
/// they are given, so that the same circuit gives the same result.
pub trait CoDevices {
    /// Called before each transient segment with the circuit the solver
    /// uses, whose element indices and nodes stay valid until the next
    /// call. Returns the present value of every resistor the devices set.
    fn attach(&mut self, circuit: &Circuit) -> Result<Vec<Resistance>>;

    /// Runs the devices to `step.t1`, or until one of them changes a
    /// resistance. Only called while no change is waiting.
    fn run(&mut self, step: &CoStep<'_>) -> Result<()>;

    /// Time of the change that waits to be applied. It may lie after the
    /// end of the last step (a device finishes the instruction it began).
    fn next_change(&self) -> Option<f64>;

    /// The waiting changes; none wait afterwards.
    fn take_changes(&mut self) -> Vec<Resistance>;
}

pub(crate) fn set_resistances(c: &mut Circuit, values: &[Resistance]) -> Result<()> {
    for &(ei, r) in values {
        if !(r.is_finite() && r > 0.0) {
            return Err(SpiceError::InvalidCircuit(format!(
                "a co-simulated device set a resistance of {r} Ω"
            )));
        }
        match c.element_at_mut(ei).map(|e| &mut e.kind) {
            Some(ElementKind::Resistor { ohms }) => *ohms = r,
            _ => {
                return Err(SpiceError::InvalidCircuit(format!(
                    "a co-simulated device set element {ei}, which is not a resistor"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TranCheckpoint, TranSpec, Waveform, run_tran_with};

    const TICK: f64 = 1e-6;
    const ON: f64 = 100.0;
    const OFF: f64 = 1e9;

    /// A Schmitt inverter sampled every microsecond: drives its output
    /// low when the input passes 2/3 of 3 V, high below 1/3.
    #[derive(Clone)]
    struct Inverter {
        ticks: u64,
        high: bool,
        pending: Option<f64>,
        input: NodeId,
        up: usize,
        down: usize,
        changes: Vec<f64>,
    }

    impl Inverter {
        fn new() -> Self {
            Self {
                ticks: 0,
                high: true,
                pending: None,
                input: NodeId(0),
                up: 0,
                down: 0,
                changes: Vec::new(),
            }
        }
        fn values(&self) -> Vec<Resistance> {
            let (u, d) = if self.high { (ON, OFF) } else { (OFF, ON) };
            vec![(self.up, u), (self.down, d)]
        }
    }

    impl CoDevices for Inverter {
        fn attach(&mut self, c: &Circuit) -> Result<Vec<Resistance>> {
            self.input = c.find_node("in").unwrap();
            self.up = c.element_index("u.h").unwrap();
            self.down = c.element_index("u.l").unwrap();
            Ok(self.values())
        }
        fn run(&mut self, s: &CoStep<'_>) -> Result<()> {
            let (a, b) = s.voltage(self.input);
            while self.pending.is_none() && (self.ticks as f64) * TICK < s.t1 {
                self.ticks += 1;
                let t = self.ticks as f64 * TICK;
                let v = a + (b - a) * ((t - s.t0) / (s.t1 - s.t0)).clamp(0.0, 1.0);
                if (self.high && v >= 2.0) || (!self.high && v <= 1.0) {
                    self.high = !self.high;
                    self.pending = Some(t);
                    self.changes.push(t);
                }
            }
            Ok(())
        }
        fn next_change(&self) -> Option<f64> {
            self.pending
        }
        fn take_changes(&mut self) -> Vec<Resistance> {
            self.pending = None;
            self.values()
        }
    }

    /// The inverter's output charges its own input through 10 kΩ / 100 nF.
    fn oscillator() -> Circuit {
        let mut c = Circuit::new();
        let r = |ohms| ElementKind::Resistor { ohms };
        c.add_between(
            "v1",
            ElementKind::VoltageSource {
                wave: Waveform::dc(3.0),
            },
            "vcc",
            "0",
        )
        .unwrap();
        c.add_between("u.h", r(OFF), "vcc", "out").unwrap();
        c.add_between("u.l", r(OFF), "out", "0").unwrap();
        c.add_between("r1", r(10e3), "out", "in").unwrap();
        c.add_between("c1", ElementKind::Capacitor { farads: 100e-9 }, "in", "0")
            .unwrap();
        c.set_ic("c1", 0.0).unwrap();
        c
    }

    fn spec(tstop: f64) -> TranSpec {
        TranSpec {
            tstep: 100e-6,
            tstop,
            uic: true,
            ..TranSpec::default()
        }
    }

    #[test]
    fn a_device_reads_and_drives_the_circuit_at_exact_times() {
        let mut d = Inverter::new();
        let (r, _) = run_tran_with(&oscillator(), &spec(10e-3), None, Some(&mut d)).unwrap();
        // RC = 10.1 kΩ · 100 nF: first 0 → 2 V of 3 V (ln 3), then between
        // 1/3 and 2/3 of the supply (ln 2 each).
        let tau = 10.1e3 * 100e-9;
        assert!(d.changes.len() > 10);
        assert!((d.changes[0] - tau * 3f64.ln()).abs() < 3e-6);
        for w in d.changes.windows(2) {
            let half = w[1] - w[0];
            assert!((half - tau * 2f64.ln()).abs() < 3e-6, "{half:e}");
        }
        // The output jumps within the edge time of the change.
        let t = d.changes[0];
        let before = r.sample("v(out)", t).unwrap();
        let after = r.sample("v(out)", t + crate::EDGE_TIME).unwrap();
        assert!(before > 2.9 && after < 0.1, "{before} {after}");
    }

    #[test]
    fn segments_continue_with_the_devices_state() {
        let c = oscillator();
        let mut whole = Inverter::new();
        run_tran_with(&c, &spec(10e-3), None, Some(&mut whole)).unwrap();
        let mut parts = Inverter::new();
        let mut at: Option<TranCheckpoint> = None;
        for k in 1..=20 {
            let (_, next) = run_tran_with(
                &c,
                &spec(0.5e-3 * f64::from(k)),
                at.as_ref(),
                Some(&mut parts),
            )
            .unwrap();
            at = Some(next);
        }
        assert_eq!(whole.changes.len(), parts.changes.len());
        for (a, b) in whole.changes.iter().zip(&parts.changes) {
            assert!((a - b).abs() < 5e-6, "{a:e} {b:e}");
        }
    }

    #[test]
    fn devices_may_only_set_resistors_to_positive_values() {
        let mut c = oscillator();
        assert!(set_resistances(&mut c, &[(1, 5.0)]).is_ok());
        assert!(set_resistances(&mut c, &[(1, 0.0)]).is_err());
        assert!(set_resistances(&mut c, &[(1, f64::NAN)]).is_err());
        assert!(set_resistances(&mut c, &[(0, 5.0)]).is_err());
        assert!(set_resistances(&mut c, &[(99, 5.0)]).is_err());
    }
}
