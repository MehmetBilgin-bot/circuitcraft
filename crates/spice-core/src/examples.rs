//! Canonical example circuits shared by the CLI, UI, MCP server and tests.

use crate::circuit::{Circuit, ElementKind};
use crate::waveform::Waveform;

/// Netlist text of [`rc_lowpass`], in the SPICE-compatible subset accepted by
/// [`crate::netlist::parse`].
pub const RC_LOWPASS_NETLIST: &str = "\
RC low-pass, 1 kOhm / 1 uF (tau = 1 ms), 5 V step
V1 in 0 PULSE(0 5 0 1n 1n 1 0)
R1 in out 1k
C1 out 0 1u
.tran 10u 5m
.end
";

/// 5 V step (1 ns rise) into a 1 kΩ / 1 µF low-pass filter. Nodes: `in`, `out`.
pub fn rc_lowpass() -> Circuit {
    // The values are constants that satisfy every validation rule, so the
    // fallible builder cannot fail here; any error leaves the circuit partial
    // rather than panicking.
    let mut c = Circuit::new();
    let wave = Waveform::Pulse {
        v1: 0.0,
        v2: 5.0,
        delay: 0.0,
        rise: 1e-9,
        fall: 1e-9,
        width: 1.0,
        period: 0.0,
    };
    let _ = c.add_between("V1", ElementKind::VoltageSource { wave }, "in", "0");
    let _ = c.add_between("R1", ElementKind::Resistor { ohms: 1e3 }, "in", "out");
    let _ = c.add_between("C1", ElementKind::Capacitor { farads: 1e-6 }, "out", "0");
    c
}

#[cfg(test)]
mod tests {
    #[test]
    fn example_matches_netlist() {
        let parsed = crate::netlist::parse(super::RC_LOWPASS_NETLIST).unwrap();
        assert_eq!(parsed.circuit, super::rc_lowpass());
    }
}
