//! The op-amp with supply pins (D47): a macro model with the limits of a
//! real part, built from simulator elements. Written for CircuitCraft from
//! the textbook two-stage picture (transconductance stage with limited
//! current into a compensation capacitor, then an output stage).
//!
//! * Input: `rin` between the inputs, `ib` into each of them.
//! * Gain stage: the current `Imax · x / √(1 + x²)`, with
//!   `x = gm · (v(+) − v(−) + vos) / Imax`, charges [`STAGE_FARADS`] at the
//!   node `<ref>.a`. `gm = 2π · gbw · C` sets the gain-bandwidth,
//!   `Imax = sr · C` the slew rate and `gain / gm` the leak that sets the
//!   DC gain.
//! * Swing: the node is held between `V− + vol` and `V+ − voh`.
//! * Output: `rout` up to the current limit `isc`; the current comes out
//!   of `V+` or goes into `V−`, so the supplies see it, besides the
//!   quiescent `iq`.
//! * Noise: a voltage density `en·√(1 + enc/f)` in series with the input
//!   and a current density `in` at each input.
//!
//! Not modelled: supply and common-mode rejection, the input range, a
//! second pole, input protection diodes and temperature drift.

use crate::parts::{bad, inside, param, positive};
use crate::{EngineError, Result};
use cc_doc::Component;
use cc_spice_core::netlist::behavioural_element;
use cc_spice_core::{Circuit, ElementKind, NoiseDensity, Waveform};

/// Compensation capacitor of the gain stage (F).
pub const STAGE_FARADS: f64 = 1e-9;
/// How far the gain stage can pass a swing limit at full slew current (V).
const CLAMP_VOLTS: f64 = 0.01;
/// Class-AB current of the output stage as a fraction of `isc`.
const CROSSOVER: f64 = 1e-3;

/// Typical figures of an op-amp type at 25 °C.
pub struct Type {
    pub name: &'static str,
    /// Two amplifiers in the package (the part is the first of them).
    pub dual: bool,
    /// Values in the order of `ComponentKind::OpAmpReal.param_names()`.
    values: [f64; 14],
}

const fn typical(name: &'static str, dual: bool, values: [f64; 14]) -> Type {
    Type { name, dual, values }
}

/// The types a value may name. The numbers are the *typical* figures the
/// makers' datasheets give for ±15 V (MCP6002: 5.5 V) and are not limits:
/// real parts spread around them. `vos` is left at 0, since its sign
/// differs from part to part (give it a spread in a Monte Carlo run).
/// Datasheets do not state everything the model needs: `rout` and the 1/f
/// corners (except the NE5532's) are round estimates, and so are the
/// LM741's `en` and the LM358's `rin`; the bias-current noise of the
/// LM741 and LM358 is the shot noise of `ib`.
pub const TYPES: [Type; 5] = [
    //  gain, gbw, sr, vos, ib, rin, rout, voh, vol, isc, iq, en, enc, in
    typical(
        "LM741",
        false,
        [
            2e5, 1e6, 0.5e6, 0.0, 80e-9, 2e6, 75.0, 1.0, 1.0, 25e-3, 1.7e-3, 20e-9, 200.0, 0.16e-12,
        ],
    ),
    typical(
        "LM358",
        true,
        [
            1e5, 0.7e6, 0.3e6, 0.0, -20e-9, 2.6e6, 75.0, 1.5, 5e-3, 40e-3, 350e-6, 40e-9, 100.0,
            0.08e-12,
        ],
    ),
    typical(
        "TL072",
        true,
        [
            2e5, 3e6, 13e6, 0.0, 65e-12, 1e12, 75.0, 1.5, 1.5, 40e-3, 1.4e-3, 18e-9, 100.0,
            0.01e-12,
        ],
    ),
    typical(
        "NE5532",
        true,
        [
            1e5, 10e6, 9e6, 0.0, 200e-9, 300e3, 75.0, 2.0, 2.0, 38e-3, 4e-3, 5e-9, 47.0, 0.7e-12,
        ],
    ),
    typical(
        "MCP6002",
        true,
        [
            4e5, 1e6, 0.6e6, 0.0, 1e-12, 1e13, 75.0, 25e-3, 25e-3, 23e-3, 100e-6, 28e-9, 200.0,
            0.6e-15,
        ],
    ),
];

/// The type a part's value names, if it is a known one (any case, with or
/// without a package suffix such as `LM358N`).
pub fn type_of(value: Option<&str>) -> Option<&'static Type> {
    let v = value?.trim().to_ascii_uppercase();
    TYPES.iter().find(|t| {
        v.strip_prefix(t.name)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// Default of parameter `name`: the named type's, else that of a
/// general-purpose 1 MHz op-amp (the LM741's figures).
pub fn default_of(c: &Component, name: &str) -> Option<f64> {
    let i = c.kind.param_names().iter().position(|n| *n == name)?;
    let general = TYPES.first();
    type_of(c.value.as_deref())
        .or(general)?
        .values
        .get(i)
        .copied()
}

/// Adds the elements of op-amp `c`. `net` gives the net of a pin.
pub(crate) fn add(
    circuit: &mut Circuit,
    c: &Component,
    net: &dyn Fn(&str) -> Result<String>,
) -> Result<()> {
    let (p, n, o) = (net("1")?, net("2")?, net("3")?);
    let (vp, vn) = (net("V+")?, net("V-")?);
    let gain = positive(c, "gain")?;
    let gbw = positive(c, "gbw")?;
    let sr = positive(c, "sr")?;
    let rin = positive(c, "rin")?;
    let rout = positive(c, "rout")?;
    let isc = positive(c, "isc")?;
    let finite = |name: &str, negative: bool| {
        let v = param(c, name);
        if v.is_finite() && (negative || v >= 0.0) {
            Ok(v)
        } else {
            Err(bad(c, format!("{name} must not be negative, got {v}")))
        }
    };
    let (vos, ib) = (finite("vos", true)?, finite("ib", true)?);
    let (voh, vol, iq) = (
        finite("voh", false)?,
        finite("vol", false)?,
        finite("iq", false)?,
    );
    let (en, enc, input_noise) = (
        finite("en", false)?,
        finite("enc", false)?,
        finite("in", false)?,
    );

    let name = |what: &str| inside(c, what);
    let current = |circuit: &mut Circuit, what: &str, from: &str, to: &str, expr: &str| {
        let kind = behavioural_element(circuit, true, expr).map_err(|e| bad(c, e))?;
        circuit
            .add_between(&inside(c, what), kind, from, to)
            .map_err(EngineError::from)
    };

    // Input: a noiseless differential resistance, and bias currents that
    // return through the negative supply.
    let across = (circuit.node(&p)?, circuit.node(&n)?);
    circuit.add_between(
        &name("rin"),
        ElementKind::Vccs {
            gm: 1.0 / rin,
            ctrl: across,
        },
        &p,
        &n,
    )?;
    for (what, node) in [("ibp", &p), ("ibn", &n)] {
        circuit.add_between(
            &name(what),
            ElementKind::CurrentSource {
                wave: Waveform::dc(ib),
            },
            node,
            &vn,
        )?;
        circuit.set_noise(
            &name(what),
            NoiseDensity {
                white: input_noise,
                corner: 0.0,
            },
        )?;
    }

    // Gain stage into the node `a`.
    let gm = std::f64::consts::TAU * gbw * STAGE_FARADS;
    let imax = sr * STAGE_FARADS;
    let a = name("a");
    let x = format!("({:e}*(v({p},{n})+({vos:e})))", gm / imax);
    current(
        circuit,
        "gm",
        "0",
        &a,
        &format!("{imax:e}*{x}/sqrt(1+{x}*{x})"),
    )?;
    circuit.set_noise(
        &name("gm"),
        NoiseDensity {
            white: en * gm,
            corner: enc,
        },
    )?;
    circuit.add_between(
        &name("c"),
        ElementKind::Capacitor {
            farads: STAGE_FARADS,
        },
        &a,
        "0",
    )?;
    // The leak that makes the DC gain finite (towards mid supply) and the
    // swing limits.
    let clamp = imax / CLAMP_VOLTS;
    current(
        circuit,
        "lim",
        &a,
        "0",
        &format!(
            "{:e}*(v({a})-0.5*(v({vp})+v({vn})))+{clamp:e}*(uramp(v({a})-v({vp})+{voh:e})-uramp(v({vn})+{vol:e}-v({a})))",
            gm / gain
        ),
    )?;

    // Output stage: `rout` with a current limit, fed from the supplies.
    let y = format!("((v({a})-v({o}))*{:e})", 1.0 / rout);
    let io = format!("({y}/sqrt(1+{y}*{y}*{:e}))", 1.0 / (isc * isc));
    let bias = isc * CROSSOVER;
    let both = format!("sqrt({io}*{io}+{:e})", bias * bias);
    current(circuit, "src", &vp, &o, &format!("0.5*({both}+{io})"))?;
    current(circuit, "snk", &o, &vn, &format!("0.5*({both}-{io})"))?;
    // What the output stage does not already draw at rest.
    let rest = (iq - bias / 2.0).max(0.0);
    if rest > 0.0 {
        current(
            circuit,
            "iq",
            &vp,
            &vn,
            &format!("{rest:e}*tanh(v({vp},{vn}))"),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_doc::ComponentKind;

    #[test]
    fn types_are_found_by_name_with_suffixes_but_not_by_a_longer_number() {
        let name = |v: &str| type_of(Some(v)).map(|t| t.name);
        assert_eq!(name("lm358"), Some("LM358"));
        assert_eq!(name(" TL072CP"), Some("TL072"));
        for other in ["LM3580", "OPA1612", "", "358"] {
            assert_eq!(name(other), None, "{other}");
        }
        assert!(type_of(None).is_none());
        assert_eq!(ComponentKind::OpAmpReal.param_names().len(), 14);
    }
}
