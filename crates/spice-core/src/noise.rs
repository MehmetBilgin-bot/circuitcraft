//! `.noise`: the noise voltage at an output from every noisy device,
//! linearised at the operating point.
//!
//! Each noise generator is a current source between two nodes with a known
//! spectral density. One solution of the *transposed* small-signal system
//! per frequency (the adjoint network: L. W. Nagel, SPICE2 thesis, 1975;
//! R. Rohrer, L. Nagel, R. Meyer, L. Weber, "Computationally efficient
//! electronic-circuit noise calculations", IEEE JSSC SC-6, 1971) gives the
//! transfer from all of them to the output at once.
//!
//! Generators, with `T` the circuit temperature (P. Antognetti,
//! G. Massobrio, "Semiconductor Device Modeling with SPICE"):
//! * resistors, closed or open switches and fuses: `4kT/R`;
//! * junctions: shot noise `2q·|Id|` and flicker noise `KF·|Id|^AF / f`;
//! * bipolar transistors: `2q·|Ic|`, `2q·|Ib|` and `KF·|Ib|^AF / f` at the
//!   base, plus the thermal noise of `RB`, `RC` and `RE`;
//! * MOSFETs: channel thermal noise `8/3·kT·gm` and flicker noise
//!   `KF·|Id|^AF / (Cox²·W·Leff·f)`, plus the thermal noise of `RD`/`RS`.
//!   Older SPICE versions divide by `Cox·Leff²` instead; this form is the
//!   one ngspice's output shows (levels 1 and 3), so a deck gives the same
//!   noise in both. Without `TOX` the oxide is taken as 100 nm thick;
//! * elements with a [`crate::NoiseDensity`] (macro models).
//!
//! Sources, behavioural sources and reactances are noiseless.

use crate::analysis::{
    AcSpec, ac_frequencies, check_nonempty, singular_to_error, small_signal_point,
};
use crate::circuit::{BOLTZMANN, CHARGE, Circuit, ElementKind, ZERO_CELSIUS_K};
use crate::error::{Result, SpiceError};
use crate::mna::{self, Junction, Layout, idx};
use cc_math::complex::Complex;
use cc_math::linalg::SparseBuilder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Devices whose noise density is kept point by point: the loudest ones.
pub const MAX_CONTRIBUTION_CURVES: usize = 12;
/// Most generator × frequency evaluations of one analysis.
const MAX_EVALUATIONS: usize = 200_000_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseSpec {
    /// Output node, against `reference` (default ground).
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Independent source the input-referred noise is given at.
    pub input: String,
    pub sweep: AcSpec,
    /// Lower-case names of parts made of several devices: what is inside
    /// one (`u1.gm`, `x1.r1`) counts as that part. The innermost name
    /// wins, so `sh1.u1.gm` belongs to `sh1.u1`. Empty: every device
    /// under its own name.
    #[serde(default)]
    pub parts: BTreeSet<String>,
}

/// Noise of one device at the output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseContribution {
    pub element: String,
    /// Over the whole sweep (V RMS).
    pub total: f64,
    /// Density (V/√Hz) per frequency, for the
    /// [`MAX_CONTRIBUTION_CURVES`] loudest devices (else empty).
    pub density: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseResult {
    pub freq: Vec<f64>,
    /// Output noise density (V/√Hz).
    pub onoise: Vec<f64>,
    /// Input-referred noise density (V/√Hz, or A/√Hz for a current source).
    pub inoise: Vec<f64>,
    /// Magnitude of the gain from the input source to the output.
    pub gain: Vec<f64>,
    /// Output and input-referred noise over the whole sweep (RMS).
    pub onoise_total: f64,
    pub inoise_total: f64,
    /// Whether the input is a current source.
    pub input_is_current: bool,
    /// Every noisy device, loudest first.
    pub contributions: Vec<NoiseContribution>,
}

/// One noise current generator between unknowns `a` and `b`:
/// `white + flicker / f^ef` (A²/Hz).
struct Generator {
    /// Position of its device in the list of devices.
    device: usize,
    a: Option<usize>,
    b: Option<usize>,
    white: f64,
    flicker: f64,
    ef: f64,
}

/// `4kT` (J) at `temp_c`.
fn four_kt(temp_c: f64) -> f64 {
    4.0 * BOLTZMANN * (temp_c + ZERO_CELSIUS_K)
}

/// The innermost of `parts` around device `name`, or the device itself.
fn part_of<'a>(name: &'a str, parts: &BTreeSet<String>) -> &'a str {
    let mut part = name;
    loop {
        if parts.contains(part) {
            return part;
        }
        match part.rfind('.').and_then(|i| part.get(..i)) {
            Some(outer) => part = outer,
            None => return name,
        }
    }
}

/// Every noise generator of `c` (from [`Circuit::for_analysis`]) at the
/// operating point, and the names of the devices they belong to.
fn generators(
    c: &Circuit,
    junction: &[Junction],
    parts: &BTreeSet<String>,
) -> (Vec<Generator>, Vec<String>) {
    let kt4 = four_kt(c.temperature());
    let vt = c.thermal_voltage();
    let mut devices: Vec<String> = Vec::new();
    let mut slots: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut out = Vec::new();
    for (ei, e) in c.elements().iter().enumerate() {
        let j = junction.get(ei).copied().unwrap_or_default();
        let (a, b) = (idx(e.nodes.0), idx(e.nodes.1));
        // (from, to, white, flicker)
        let mut found: Vec<(Option<usize>, Option<usize>, f64, f64)> = Vec::new();
        // Exponent of the frequency in the device's flicker noise.
        let mut ef = 1.0;
        match &e.kind {
            ElementKind::Resistor { ohms } => found.push((a, b, kt4 / ohms, 0.0)),
            ElementKind::Switch { model, .. } => {
                found.push((a, b, kt4 * model.conductance(j[0] != 0.0), 0.0));
            }
            ElementKind::Fuse { model, .. } => {
                found.push((a, b, kt4 * model.conductance(j[0] != 0.0), 0.0));
            }
            ElementKind::Diode { model } => {
                let id = mna::diode_iv(j[0], model, vt).0.abs();
                found.push((a, b, 2.0 * CHARGE * id, model.kf * id.powf(model.af)));
            }
            ElementKind::Bjt { model, base } => {
                let d = crate::bjt::dc(j[0], j[1], model, vt);
                let (ic, ib) = (d.ic.abs(), d.ib.abs());
                found.push((a, b, 2.0 * CHARGE * ic, 0.0));
                let flicker = model.kf * ib.powf(model.af);
                found.push((idx(*base), b, 2.0 * CHARGE * ib, flicker));
            }
            ElementKind::Mosfet {
                model, geometry, ..
            } => {
                let d = crate::mosfet::dc(j[0], j[1], j[2], model, geometry, vt);
                let cox = model.noise_cox();
                let area = geometry.w * geometry.leff(model);
                let flicker = if area > 0.0 {
                    model.kf * d.ids.abs().powf(model.af) / (cox * cox * area)
                } else {
                    0.0
                };
                found.push((a, b, kt4 * d.gm.abs() * 2.0 / 3.0, flicker));
            }
            ElementKind::Bsim3 {
                device: Some(d), ..
            } => {
                let n = d.noise(j, kt4);
                ef = n.ef;
                found.push((a, b, n.white, n.flicker));
            }
            ElementKind::Bsim4 {
                device: Some(d),
                gate,
                bulk,
                ..
            } => {
                let n = d.noise(j, kt4);
                ef = n.ef;
                found.push((a, b, n.white, n.flicker));
                for (to, shot) in [b, a, idx(*bulk)].into_iter().zip(n.gate) {
                    found.push((idx(*gate), to, shot, 0.0));
                }
            }
            ElementKind::Bsim4Access { access, .. } => {
                found.push((a, b, kt4 * access.conductance(j), 0.0));
            }
            ElementKind::Bsim4Junction { junction } => {
                found.push((a, b, 2.0 * CHARGE * junction.current(j[0]).0.abs(), 0.0));
            }
            _ => {}
        }
        if let Some(n) = e.noise {
            let white = n.white * n.white;
            found.push((a, b, white, white * n.corner));
        }
        found.retain(|(a, b, w, f)| a != b && (*w > 0.0 || *f > 0.0));
        if found.is_empty() {
            continue;
        }
        // `q1:rb` and `m1:dbd` belong to the device `q1` / `m1`.
        let own = e.name.split(':').next().unwrap_or(&e.name);
        let name = part_of(own, parts);
        let device = *slots.entry(name.to_owned()).or_insert_with(|| {
            devices.push(name.to_owned());
            devices.len() - 1
        });
        out.extend(found.into_iter().map(|(a, b, white, flicker)| Generator {
            device,
            a,
            b,
            white,
            flicker,
            ef,
        }));
    }
    (out, devices)
}

/// Integral of a spectral density over one frequency step, taking it as a
/// power law between the two points (exact for white and 1/f noise).
fn integrate(f1: f64, s1: f64, f2: f64, s2: f64) -> f64 {
    if f2 <= f1 {
        return 0.0;
    }
    if s1 <= 0.0 || s2 <= 0.0 {
        return 0.5 * (s1 + s2) * (f2 - f1);
    }
    let ratio = (f2 / f1).ln();
    let n = (s2 / s1).ln() / ratio;
    if (n + 1.0).abs() < 1e-9 {
        s1 * f1 * ratio
    } else {
        (s2 * f2 - s1 * f1) / (n + 1.0)
    }
}

/// `.noise` — output and input-referred noise from `spec.sweep.fstart` to
/// `fstop`.
pub fn run_noise(c: &Circuit, spec: &NoiseSpec) -> Result<NoiseResult> {
    check_nonempty(c)?;
    let node = |name: &str| {
        c.find_node(name)
            .ok_or_else(|| SpiceError::InvalidCircuit(format!("no node named {name:?}")))
    };
    let output = node(&spec.output)?;
    let reference = spec
        .reference
        .as_deref()
        .map_or(Ok(crate::NodeId(0)), node)?;
    if output == reference {
        return Err(SpiceError::InvalidCircuit(
            "the noise output and its reference are the same node".into(),
        ));
    }
    let freqs = ac_frequencies(&spec.sweep)?;
    let c = &c.for_analysis()?;
    let layout = Layout::new(c);
    // Where a unit excitation of the input source enters the equations.
    let input = c
        .element_index(&spec.input.trim().to_ascii_lowercase())
        .and_then(|i| Some((i, c.elements().get(i)?)));
    let (drive, input_is_current): (Vec<(usize, f64)>, bool) = match input {
        Some((i, e)) if matches!(e.kind, ElementKind::VoltageSource { .. }) => {
            let k = layout.branch.get(i).copied().flatten();
            (k.map(|k| (k, 1.0)).into_iter().collect(), false)
        }
        Some((_, e)) if matches!(e.kind, ElementKind::CurrentSource { .. }) => {
            let ends = [(idx(e.nodes.0), -1.0), (idx(e.nodes.1), 1.0)];
            let ends = ends.into_iter().filter_map(|(n, s)| Some((n?, s)));
            (ends.collect(), true)
        }
        _ => {
            return Err(SpiceError::InvalidCircuit(format!(
                "the noise input {:?} must be an independent voltage or current source",
                spec.input
            )));
        }
    };
    let (op, junction) = small_signal_point(c, &layout)?;
    let (sources, devices) = generators(c, &junction, &spec.parts);
    if sources.len().saturating_mul(freqs.len()) > MAX_EVALUATIONS {
        return Err(SpiceError::Limit(format!(
            "{} noise sources at {} frequencies; use fewer points",
            sources.len(),
            freqs.len()
        )));
    }

    let mut pick = vec![Complex::ZERO; layout.size];
    for (n, s) in [(output, 1.0), (reference, -1.0)] {
        if let Some(slot) = idx(n).and_then(|i| pick.get_mut(i)) {
            *slot = Complex::from(s);
        }
    }
    let mut lu = cc_math::sparse::LuCache::<Complex>::new();
    // Densities squared (V²/Hz) of each device at the current and the
    // previous frequency.
    let shares = |adjoint: &[Complex], f: f64| {
        let at = |n: Option<usize>| {
            n.and_then(|i| adjoint.get(i).copied())
                .unwrap_or(Complex::ZERO)
        };
        let mut s = vec![0.0; devices.len()];
        for g in &sources {
            let h = at(g.a) - at(g.b);
            if let Some(slot) = s.get_mut(g.device) {
                *slot += (h.re * h.re + h.im * h.im)
                    * (g.white + g.flicker / if g.ef == 1.0 { f } else { f.powf(g.ef) });
            }
        }
        s
    };
    let mut result = NoiseResult {
        freq: freqs.clone(),
        onoise: Vec::with_capacity(freqs.len()),
        inoise: Vec::with_capacity(freqs.len()),
        gain: Vec::with_capacity(freqs.len()),
        onoise_total: 0.0,
        inoise_total: 0.0,
        input_is_current,
        contributions: Vec::new(),
    };
    let mut totals = vec![0.0; devices.len()];
    let mut adjoints: Vec<Vec<Complex>> = Vec::new();
    let keep_adjoints = layout.size.saturating_mul(freqs.len()) <= MAX_EVALUATIONS / 10;
    let mut previous: Option<(f64, Vec<f64>, f64, f64)> = None;
    for (k, &f) in freqs.iter().enumerate() {
        c.control().check()?;
        let omega = std::f64::consts::TAU * f;
        let (m, _) = mna::assemble_ac(c, &layout, omega, &junction, &op)?;
        let mut transposed = SparseBuilder::<Complex>::new(m.size());
        for &(r, k, v) in m.triplets() {
            transposed.add(k, r, v)?;
        }
        let y = lu
            .solve(&transposed, &pick)
            .map_err(|e| singular_to_error(c, &layout, e))?;
        let mut gain = Complex::ZERO;
        for &(k, s) in &drive {
            gain = gain + y.get(k).copied().unwrap_or(Complex::ZERO) * Complex::from(s);
        }
        let gain2 = gain.re * gain.re + gain.im * gain.im;
        let s = shares(&y, f);
        let total: f64 = s.iter().sum();
        let referred = total / gain2;
        if !referred.is_finite() {
            return Err(SpiceError::InvalidCircuit(format!(
                "{} has no effect on the noise output at {f:e} Hz, so its input-referred noise is infinite",
                spec.input
            )));
        }
        if let Some((f0, s0, o0, i0)) = &previous {
            for (t, (a, b)) in totals.iter_mut().zip(s0.iter().zip(&s)) {
                *t += integrate(*f0, *a, f, *b);
            }
            result.onoise_total += integrate(*f0, *o0, f, total);
            result.inoise_total += integrate(*f0, *i0, f, referred);
        }
        previous = Some((f, s, total, referred));
        result.onoise.push(total.sqrt());
        result.inoise.push(referred.sqrt());
        result.gain.push(gain2.sqrt());
        if keep_adjoints {
            adjoints.push(y);
        }
        c.control().report((k + 1) as f64 / freqs.len() as f64);
    }
    result.onoise_total = result.onoise_total.sqrt();
    result.inoise_total = result.inoise_total.sqrt();

    // Loudest first; ties (e.g. a single frequency) keep the circuit order.
    let mut order: Vec<(usize, f64)> = totals.into_iter().map(f64::sqrt).enumerate().collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    let loudest: Vec<usize> = order
        .iter()
        .take(MAX_CONTRIBUTION_CURVES)
        .map(|(d, _)| *d)
        .collect();
    let mut curves: Vec<Vec<f64>> = vec![Vec::new(); loudest.len()];
    for (y, &f) in adjoints.iter().zip(&freqs) {
        let s = shares(y, f);
        for (curve, d) in curves.iter_mut().zip(&loudest) {
            curve.push(s.get(*d).copied().unwrap_or(0.0).sqrt());
        }
    }
    let mut curves = curves.into_iter();
    for (d, total) in order {
        result.contributions.push(NoiseContribution {
            element: devices.get(d).cloned().unwrap_or_default(),
            total,
            density: curves.next().unwrap_or_default(),
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AcSweep;
    use crate::{NoiseDensity, netlist};

    fn spec(output: &str, input: &str, points: usize, fstart: f64, fstop: f64) -> NoiseSpec {
        NoiseSpec {
            output: output.into(),
            reference: None,
            input: input.into(),
            parts: Default::default(),
            sweep: AcSpec {
                sweep: AcSweep::Dec,
                points,
                fstart,
                fstop,
            },
        }
    }

    fn circuit(cards: &str) -> Circuit {
        netlist::parse(&format!("t\n{cards}\n.end"))
            .unwrap()
            .circuit
    }

    #[test]
    fn an_rc_filter_has_kt_over_c_noise_whatever_its_resistance() {
        for r in ["1k", "100k"] {
            let c = circuit(&format!("V1 in 0 0\nR1 in out {r}\nC1 out 0 1n"));
            let n = run_noise(&c, &spec("out", "V1", 40, 1.0, 1e10)).unwrap();
            let expected = (four_kt(27.0) / 4.0 / 1e-9).sqrt();
            assert!(
                (n.onoise_total / expected - 1.0).abs() < 1e-3,
                "{r}: {:e} vs {expected:e}",
                n.onoise_total
            );
        }
    }

    #[test]
    fn densities_sum_and_the_loudest_device_comes_first() {
        let c = circuit("V1 in 0 1\nR1 in out 1k\nR2 out 0 9k\nR3 out 0 1meg");
        let n = run_noise(&c, &spec("out", "V1", 5, 10.0, 1e3)).unwrap();
        let names: Vec<&str> = n.contributions.iter().map(|c| c.element.as_str()).collect();
        assert_eq!(names, ["r1", "r2", "r3"]);
        for (k, total) in n.onoise.iter().enumerate() {
            let sum: f64 = n.contributions.iter().map(|c| c.density[k].powi(2)).sum();
            assert!((sum.sqrt() / total - 1.0).abs() < 1e-12);
            assert!((n.inoise[k] * n.gain[k] / total - 1.0).abs() < 1e-12);
        }
        // White noise over 990 Hz.
        assert!((n.onoise_total / (n.onoise[0] * 990f64.sqrt()) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_macro_model_density_has_its_corner_and_a_switch_its_state() {
        let mut c = circuit("V1 in 0 0\nR1 in out 1k\nI1 out 0 0");
        c.set_noise(
            "i1",
            NoiseDensity {
                white: 1e-9,
                corner: 100.0,
            },
        )
        .unwrap();
        let n = run_noise(&c, &spec("out", "V1", 1, 1.0, 1e4)).unwrap();
        let own = &n.contributions[0];
        assert_eq!(own.element, "i1");
        for (f, d) in n.freq.iter().zip(&own.density) {
            let expected = 1e-6 * (1.0 + 100.0 / f).sqrt();
            assert!((d / expected - 1.0).abs() < 1e-6, "{f}: {d:e}");
        }
        assert!(
            c.set_noise(
                "i1",
                NoiseDensity {
                    white: f64::NAN,
                    corner: 0.0
                }
            )
            .is_err()
        );
        // A closed switch is noisy with its on resistance.
        let c = circuit("V1 a 0 5\nR1 a b 1k\nS1 b 0 a 0 SM\n.model SM SW(VT=1 RON=1k)");
        let n = run_noise(&c, &spec("b", "V1", 1, 1.0, 10.0)).unwrap();
        let expected = (four_kt(27.0) * 500.0).sqrt();
        assert!((n.onoise[0] / expected - 1.0).abs() < 1e-6);
    }

    #[test]
    fn bad_requests_are_errors() {
        let c = circuit("V1 in 0 0\nR1 in out 1k\nR2 out 0 1k\nR9 far 0 1k\nI1 0 far 1u");
        let ok = spec("out", "V1", 5, 1.0, 1e3);
        assert!(run_noise(&c, &ok).is_ok());
        for bad in [
            NoiseSpec {
                output: "nope".into(),
                ..ok.clone()
            },
            NoiseSpec {
                reference: Some("out".into()),
                ..ok.clone()
            },
            NoiseSpec {
                input: "r1".into(),
                ..ok.clone()
            },
            // No path from the source to the output.
            NoiseSpec {
                input: "i1".into(),
                ..ok.clone()
            },
            spec("out", "V1", 0, 1.0, 1e3),
            spec("out", "V1", 5, 0.0, 1e3),
            spec("out", "V1", 5, 1.0, f64::NAN),
        ] {
            assert!(run_noise(&c, &bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn noise_cards_parse_and_hostile_ones_are_refused() {
        let deck = |card: &str| netlist::parse(&format!("t\nV1 a 0 0\nR1 a b 1k\n{card}\n.end"));
        for (card, reference) in [
            (".noise V(b) V1 DEC 10 1 1meg", None),
            (".noise v(b, a) v1 dec 10 1 1meg 1", Some("a".to_owned())),
        ] {
            let n = deck(card).unwrap();
            let Some(netlist::Directive::Noise(s)) = n.analyses.first() else {
                panic!("{card}")
            };
            assert_eq!((s.output.as_str(), s.input.as_str()), ("b", "v1"));
            assert_eq!(s.reference, reference);
            assert_eq!((s.sweep.points, s.sweep.fstop), (10, 1e6));
        }
        for card in [
            ".noise",
            ".noise v(b",
            ".noise v() v1 dec 10 1 1meg",
            ".noise v(a,b,c) v1 dec 10 1 1meg",
            ".noise i(v1) v1 dec 10 1 1meg",
            ".noise v(b)",
            ".noise v(b) v1 dec 10 1",
            ".noise v(b) v1 dec 10 1 1meg 1 2",
            ".noise v(b) v1 dec 1.5 1 1meg",
        ] {
            assert!(deck(card).is_err(), "{card}");
        }
    }
}
