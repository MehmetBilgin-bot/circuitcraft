//! `.four`: harmonics and total harmonic distortion of a periodic waveform.
//!
//! The circuit runs as a transient until its waveforms repeat; the Fourier
//! coefficients of the last period follow by integration. Between two time
//! points the waveform is taken as a parabola through both, bent as the
//! neighbouring points show, or as a straight line where they disagree (an
//! edge, a corner of a source). The integral over each piece is exact, so
//! unequal steps and edges need no resampling.
//!
//! With `T = 1/f` and the analysed period starting at `t0`,
//!
//! ```text
//! c_k = 2/T ∫ x(t) e^(−j2πkf(t−t0)) dt      x(t) = dc + Σ m_k sin(2πkf(t−t0) + φ_k)
//! ```
//!
//! so `m_k = |c_k|` and `φ_k = arg(c_k) + 90°`: phases refer to a sine that
//! starts with the period, as SPICE's `.four` table gives them. The total
//! harmonic distortion is `√(m_2² + … + m_n²) / m_1`.

use crate::analysis::{TranResult, TranSpec, run_tran_with};
use crate::circuit::{Circuit, ElementKind};
use crate::cosim::CoDevices;
use crate::error::{Result, SpiceError};
use crate::waveform::Waveform;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

/// Highest harmonic of a `.four` card.
pub const DEFAULT_HARMONICS: usize = 9;
/// Highest harmonic an analysis can ask for.
pub const MAX_HARMONICS: usize = 100;
/// Most signals of one analysis.
pub const MAX_FOURIER_SIGNALS: usize = 64;
/// Most periods simulated.
pub const MAX_PERIODS: usize = 10_000;
/// Periods after which an analysis that waits for the steady state gives up.
pub const DEFAULT_MAX_PERIODS: usize = 500;
/// Fewest output points per period.
const POINTS_PER_PERIOD: usize = 1_000;
/// Output points per period of the highest harmonic.
const POINTS_PER_HARMONIC: usize = 40;
/// Default tolerance of the transient's step control: distortion is small
/// against the signal, so it needs more care than a plot.
pub const FOURIER_RELTOL: f64 = 1e-5;
/// Largest change from one period to the next, against the peak-to-peak
/// value, of a waveform that repeats.
pub const SETTLED: f64 = 1e-5;
/// Largest distance from the final waveform (the changes still to come,
/// from how fast they shrink) of a waveform that repeats.
const REMAINING: f64 = 1e-3;
/// A change this small is the solver's own; it says nothing about how fast
/// the changes shrink.
const AT_REST: f64 = 1e-6;
/// Peak-to-peak values below this count as a constant (V or A).
const FLAT: f64 = 1e-12;

/// Which period is analysed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FourierPeriod {
    /// The first one that repeats the period before it, or number
    /// `max_periods` if none does.
    Settled { max_periods: usize },
    /// Period number `n`, counted from 1.
    Number(usize),
    /// The one that ends at this time (`.four` after `.tran tstep tstop`).
    EndingAt(f64),
}

impl Default for FourierPeriod {
    fn default() -> Self {
        Self::Settled {
            max_periods: DEFAULT_MAX_PERIODS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FourierSpec {
    /// Fundamental frequency (Hz).
    pub freq: f64,
    /// Transient signals (`v(out)`, `i(r1)`) or voltages between two nodes
    /// (`v(a,b)`).
    pub signals: Vec<String>,
    /// Highest harmonic, 2..=[`MAX_HARMONICS`].
    pub harmonics: usize,
    #[serde(default)]
    pub period: FourierPeriod,
    /// Tolerance of the step control; `None` means [`FOURIER_RELTOL`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reltol: Option<f64>,
    /// As in [`TranSpec`].
    #[serde(default)]
    pub uic: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ic: BTreeMap<String, f64>,
}

/// A sinusoidal part of a waveform.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Harmonic {
    /// 1 is the fundamental.
    pub order: usize,
    pub freq: f64,
    /// Peak value (V or A).
    pub magnitude: f64,
    /// Against a sine that starts with the period, −180..=180.
    pub phase_deg: f64,
}

/// The harmonics of one waveform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spectrum {
    /// Mean value over the period.
    pub dc: f64,
    pub harmonics: Vec<Harmonic>,
    /// Total harmonic distortion as a ratio (0.01 is 1 %); `None` without a
    /// fundamental.
    pub thd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FourierResult {
    pub freq: f64,
    /// Start and end of the analysed period (s).
    pub start: f64,
    pub end: f64,
    /// Periods simulated, the analysed one included.
    pub periods: usize,
    /// Largest change of a signal from the period before, against its
    /// peak-to-peak value; `None` when only one period was simulated.
    pub drift: Option<f64>,
    /// Whether the waveforms repeat.
    pub settled: bool,
    /// The analysed period, with every signal of [`Self::spectra`].
    pub wave: TranResult,
    pub spectra: BTreeMap<String, Spectrum>,
}

fn bad(message: String) -> SpiceError {
    SpiceError::InvalidCircuit(message)
}

/// A piece of the waveform: from `(ta, xa)` to `(tb, xb)` with the second
/// derivative `bend`.
#[derive(Debug, Clone, Copy)]
struct Piece {
    ta: f64,
    tb: f64,
    xa: f64,
    xb: f64,
    bend: f64,
}

impl Piece {
    /// `∫ x(t) dt`.
    fn area(&self) -> f64 {
        let h = self.tb - self.ta;
        0.5 * (self.xa + self.xb) * h - self.bend * h * h * h / 12.0
    }

    /// `∫ (x(t) − dc) e^(−jω(t−t0)) dt`, as real and imaginary part.
    fn integral(&self, dc: f64, t0: f64, omega: f64) -> (f64, f64) {
        let h = self.tb - self.ta;
        let mean = 0.5 * (self.xa + self.xb) - dc;
        let half = 0.5 * (self.xb - self.xa);
        let theta = 0.5 * omega * h;
        let sq = theta * theta;
        // sin θ/θ and (sin θ − θ cos θ)/θ³, by their series where they cancel.
        let (even, odd) = if theta.abs() < 0.05 {
            (
                1.0 - sq / 6.0 * (1.0 - sq / 20.0 * (1.0 - sq / 42.0)),
                (1.0 - sq / 10.0 * (1.0 - sq / 28.0 * (1.0 - sq / 54.0))) / 3.0,
            )
        } else {
            let (s, c) = theta.sin_cos();
            (s / theta, (s - theta * c) / (theta * sq))
        };
        // About the middle of the piece, with s = t − middle:
        // x = mean + half·2s/h − bend/2·(h²/4 − s²).
        let re = h * (mean * even - 0.25 * self.bend * h * h * odd);
        let im = -h * half * theta * odd;
        let (s, c) = (omega * (0.5 * (self.ta + self.tb) - t0)).sin_cos();
        (re * c + im * s, im * c - re * s)
    }
}

/// Second derivative of the samples at every inner point (unknown at the ends).
fn bends(time: &[f64], values: &[f64]) -> Vec<Option<f64>> {
    let mut out = vec![None];
    for (t, x) in time.windows(3).zip(values.windows(3)) {
        let ([t0, t1, t2], [x0, x1, x2]) = (t, x) else {
            continue;
        };
        let bend = 2.0 * ((x2 - x1) / (t2 - t1) - (x1 - x0) / (t1 - t0)) / (t2 - t0);
        out.push(bend.is_finite().then_some(bend));
    }
    out.push(None);
    out
}

/// The bend of the piece between two points with these second derivatives:
/// their mean where they agree, the smaller one where they do not, none
/// where they contradict each other.
fn bend_between(a: Option<f64>, b: Option<f64>) -> f64 {
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) | (None, Some(a)) => (a, a),
        (None, None) => return 0.0,
    };
    if a * b <= 0.0 {
        return 0.0;
    }
    let (small, large) = if a.abs() < b.abs() { (a, b) } else { (b, a) };
    if large.abs() <= 2.0 * small.abs() {
        0.5 * (a + b)
    } else {
        small
    }
}

/// The harmonics of `values` over the period of length `1/freq` that ends
/// at `end`. `time` has to cover it.
pub fn spectrum(
    time: &[f64],
    values: &[f64],
    end: f64,
    freq: f64,
    harmonics: usize,
) -> Result<Spectrum> {
    if !(freq.is_finite() && freq > 0.0 && end.is_finite()) {
        return Err(bad(format!(
            "the fundamental frequency must be positive and finite, got {freq:e} Hz"
        )));
    }
    if !(1..=MAX_HARMONICS).contains(&harmonics) {
        return Err(SpiceError::Limit(format!(
            "harmonics must be 1..={MAX_HARMONICS}, got {harmonics}"
        )));
    }
    let period = 1.0 / freq;
    let t0 = end - period;
    let slack = period * 1e-9 + end.abs() * 1e-12;
    let covered = time.first().is_some_and(|t| *t <= t0 + slack)
        && time.last().is_some_and(|t| *t >= end - slack);
    if !covered || time.len() != values.len() {
        return Err(bad(format!(
            "the waveform does not cover the period {t0:e}..{end:e} s"
        )));
    }
    let bends = bends(time, values);
    let mut pieces: Vec<Piece> = Vec::with_capacity(time.len());
    for ((t, x), k) in time.windows(2).zip(values.windows(2)).zip(bends.windows(2)) {
        let ([ta, tb], [xa, xb], [ka, kb]) = (t, x, k) else {
            continue;
        };
        if *tb <= t0 || *ta >= end || *tb <= *ta {
            continue;
        }
        let mut piece = Piece {
            ta: *ta,
            tb: *tb,
            xa: *xa,
            xb: *xb,
            bend: bend_between(*ka, *kb),
        };
        // The part inside the period.
        let at =
            |t: f64| xa + (xb - xa) * (t - ta) / (tb - ta) - 0.5 * piece.bend * (t - ta) * (tb - t);
        let (first, last) = (at(t0), at(end));
        if piece.ta < t0 {
            (piece.ta, piece.xa) = (t0, first);
        }
        if piece.tb > end {
            (piece.tb, piece.xb) = (end, last);
        }
        pieces.push(piece);
    }
    let dc = pieces.iter().map(Piece::area).sum::<f64>() / period;
    let mut out = Vec::with_capacity(harmonics);
    for order in 1..=harmonics {
        let f = order as f64 * freq;
        let (mut re, mut im) = (0.0, 0.0);
        for p in &pieces {
            // Without the mean, which would only add rounding errors.
            let (r, i) = p.integral(dc, t0, TAU * f);
            re += r;
            im += i;
        }
        let (re, im) = (2.0 * re / period, 2.0 * im / period);
        // re·cos + (−im)·sin = m·sin(… + φ)
        out.push(Harmonic {
            order,
            freq: f,
            magnitude: re.hypot(im),
            phase_deg: re.atan2(-im) * 180.0 / PI,
        });
    }
    let first = out.first().map_or(0.0, |h| h.magnitude);
    let rest = out.iter().skip(1).map(|h| h.magnitude.powi(2)).sum::<f64>();
    let thd = (first > FLAT).then(|| rest.sqrt() / first);
    if !dc.is_finite() || out.iter().any(|h| !h.magnitude.is_finite()) {
        return Err(bad("the waveform holds values that are not finite".into()));
    }
    Ok(Spectrum {
        dc,
        harmonics: out,
        thd,
    })
}

/// The frequency a circuit's waveforms repeat with: the lowest one of its
/// sine and pulse sources, when all others are multiples of it.
pub fn source_frequency(c: &Circuit) -> Option<f64> {
    let freqs: Vec<f64> = c
        .elements()
        .iter()
        .filter_map(|e| match &e.kind {
            ElementKind::VoltageSource { wave } | ElementKind::CurrentSource { wave } => {
                wave.frequency().filter(|f| f.is_finite() && *f > 0.0)
            }
            _ => None,
        })
        .collect();
    let lowest = freqs.iter().copied().fold(f64::INFINITY, f64::min);
    let common = freqs.iter().all(|f| {
        let ratio = f / lowest;
        (ratio - ratio.round()).abs() <= 1e-9 * ratio
    });
    (lowest.is_finite() && common).then_some(lowest)
}

impl Waveform {
    /// How often the waveform repeats per second, if it does.
    pub fn frequency(&self) -> Option<f64> {
        match *self {
            Self::Sine {
                freq,
                amplitude,
                damping,
                ..
            } if amplitude != 0.0 && damping == 0.0 => Some(freq),
            Self::Pulse { period, v1, v2, .. } if period > 0.0 && v1 != v2 => Some(1.0 / period),
            _ => None,
        }
    }
}

/// `v(a,b)` as its two nodes.
fn difference(signal: &str) -> Option<(&str, &str)> {
    let (a, b) = signal
        .strip_prefix("v(")?
        .strip_suffix(')')?
        .split_once(',')?;
    Some((a.trim(), b.trim()))
}

/// The samples of `signal` in a transient, also of `v(a,b)`.
fn samples(r: &TranResult, signal: &str) -> Result<Vec<f64>> {
    let get = |name: &str| {
        r.signals.get(name).ok_or_else(|| {
            let known: Vec<&str> = r.signals.keys().map(String::as_str).take(40).collect();
            bad(format!(
                "Fourier analysis: no signal {name:?}; available: {}",
                known.join(", ")
            ))
        })
    };
    let node = |n: &str| match n {
        "0" | "gnd" => Ok(vec![0.0; r.time.len()]),
        n => get(&format!("v({n})")).cloned(),
    };
    match difference(signal) {
        Some((a, b)) => Ok(node(a)?.iter().zip(node(b)?).map(|(a, b)| a - b).collect()),
        None => get(signal).cloned(),
    }
}

/// Largest change of a signal from period `old` to `new`, against its
/// peak-to-peak value. Both hold a point at each of `n` equal steps.
fn change(old: &TranResult, new: &TranResult, signals: &[String], n: usize) -> f64 {
    let bounds = |r: &TranResult| {
        (
            r.time.first().copied().unwrap_or(0.0),
            r.time.last().copied().unwrap_or(0.0),
        )
    };
    let (a, b) = (bounds(old), bounds(new));
    let mut worst = 0.0_f64;
    for s in signals {
        let ys = new.signals.get(s).map_or(&[][..], Vec::as_slice);
        let (lo, hi) = ys
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| {
                (lo.min(*y), hi.max(*y))
            });
        let mut delta = 0.0_f64;
        for k in 0..=n {
            let x = k as f64 / n as f64;
            let at = |r: &TranResult, (t0, t1): (f64, f64)| r.sample(s, t0 + (t1 - t0) * x);
            if let (Some(p), Some(q)) = (at(old, a), at(new, b)) {
                delta = delta.max((q - p).abs());
            }
        }
        worst = worst.max(delta / (hi - lo).max(FLAT));
    }
    worst
}

/// Harmonics and distortion of `spec.signals`, with devices that run along
/// (see [`crate::cosim`]).
pub fn run_fourier(
    c: &Circuit,
    spec: &FourierSpec,
    mut devices: Option<&mut dyn CoDevices>,
) -> Result<FourierResult> {
    let freq = spec.freq;
    if !(freq.is_finite() && (1e-6..=1e15).contains(&freq)) {
        return Err(bad(format!(
            "the fundamental frequency must be in 1e-6..=1e15 Hz, got {freq:e}"
        )));
    }
    if !(2..=MAX_HARMONICS).contains(&spec.harmonics) {
        return Err(SpiceError::Limit(format!(
            "harmonics must be 2..={MAX_HARMONICS}, got {}",
            spec.harmonics
        )));
    }
    if spec.signals.is_empty() || spec.signals.len() > MAX_FOURIER_SIGNALS {
        return Err(SpiceError::Limit(format!(
            "Fourier analysis takes 1..={MAX_FOURIER_SIGNALS} signals, got {}",
            spec.signals.len()
        )));
    }
    let period = 1.0 / freq;
    // Time before the first whole period, and the number of periods.
    let (lead, last, until_settled) = match spec.period {
        FourierPeriod::Settled { max_periods } => (0.0, max_periods, true),
        FourierPeriod::Number(n) => (0.0, n, false),
        FourierPeriod::EndingAt(t) => {
            let n = t * freq;
            if !(n.is_finite() && n >= 1.0 - 1e-9) {
                return Err(bad(format!(
                    "a transient of {t:e} s is shorter than one period of {freq:e} Hz"
                )));
            }
            let whole = (n + 1e-9).floor();
            let lead = (t - whole * period).max(0.0);
            let lead = if lead < period * 1e-9 { 0.0 } else { lead };
            (lead, whole.min(1e9) as usize, false)
        }
    };
    if !(1..=MAX_PERIODS).contains(&last) {
        return Err(SpiceError::Limit(format!(
            "Fourier analysis simulates 1..={MAX_PERIODS} periods, got {last}"
        )));
    }
    let points = POINTS_PER_PERIOD.max(POINTS_PER_HARMONIC * spec.harmonics);
    let mut tran = TranSpec {
        tstep: period / points as f64,
        reltol: Some(spec.reltol.unwrap_or(FOURIER_RELTOL)),
        uic: spec.uic,
        ic: spec.ic.clone(),
        ..TranSpec::default()
    };
    // How many periods it takes to settle shows only at the end, so that
    // run reports no progress.
    let mut circuit = c.clone();
    let whole = c.control().clone();
    let parts = last + usize::from(lead > 0.0);
    let part = |k: usize| match until_settled {
        true => whole.quiet(),
        false => whole.part(k, parts),
    };
    let mut checkpoint = None;
    if lead > 0.0 {
        tran.tstop = lead;
        circuit.set_control(part(0));
        let (_, at) = run_tran_with(&circuit, &tran, None, reborrow(&mut devices))?;
        checkpoint = Some(at);
    }
    let mut wave: Option<TranResult> = None;
    let mut drift: Option<f64> = None;
    let mut settled = false;
    let mut periods = 0;
    while periods < last {
        periods += 1;
        tran.tstop = lead + periods as f64 * period;
        circuit.set_control(part(parts - last + periods - 1));
        let (full, at) =
            run_tran_with(&circuit, &tran, checkpoint.as_ref(), reborrow(&mut devices))?;
        checkpoint = Some(at);
        let mut kept = TranResult {
            signals: BTreeMap::new(),
            time: Vec::new(),
        };
        for s in &spec.signals {
            kept.signals.insert(s.clone(), samples(&full, s)?);
        }
        kept.time = full.time;
        if let Some(before) = &wave {
            let now = change(before, &kept, &spec.signals, points);
            settled = now <= AT_REST || (now <= SETTLED && remaining(drift, now) <= REMAINING);
            drift = Some(now);
        }
        wave = Some(kept);
        if until_settled && settled {
            break;
        }
    }
    let wave = wave.ok_or_else(|| bad("Fourier analysis simulated no period".into()))?;
    let end = wave.time.last().copied().unwrap_or(0.0);
    let mut spectra = BTreeMap::new();
    for (name, ys) in &wave.signals {
        spectra.insert(
            name.clone(),
            spectrum(&wave.time, ys, end, freq, spec.harmonics)?,
        );
    }
    Ok(FourierResult {
        freq,
        start: end - period,
        end,
        periods,
        drift,
        settled,
        wave,
        spectra,
    })
}

/// How far a waveform still is from its final shape when it changed by
/// `before` and then by `now`, if its changes keep shrinking by the same
/// factor.
fn remaining(before: Option<f64>, now: f64) -> f64 {
    match before {
        Some(b) if b > now => now * now / (b - now),
        _ => now,
    }
}

/// The devices for one more segment.
fn reborrow<'a>(d: &'a mut Option<&mut dyn CoDevices>) -> Option<&'a mut dyn CoDevices> {
    match d {
        Some(d) => Some(&mut **d),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netlist::{self, Directive};

    fn spec(freq: f64, signal: &str) -> FourierSpec {
        FourierSpec {
            freq,
            signals: vec![signal.to_owned()],
            harmonics: 9,
            ..FourierSpec::default()
        }
    }

    fn circuit(cards: &str) -> Circuit {
        netlist::parse(&format!("t\n{cards}\n.op\n.end\n"))
            .unwrap()
            .circuit
    }

    #[test]
    fn a_square_wave_on_uneven_points_has_its_textbook_harmonics() {
        // ±1 with edges at 0, 0.5 and 1 s, corners only: m_k = 4/(πk), k odd.
        let (time, values) = (
            [0.0, 0.0, 0.17, 0.5, 0.5, 0.9, 1.0],
            [-1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0],
        );
        let s = spectrum(&time, &values, 1.0, 1.0, 49).unwrap();
        assert!(s.dc.abs() < 1e-15);
        for h in &s.harmonics {
            let k = h.order as f64;
            let exact = if h.order % 2 == 1 {
                4.0 / (PI * k)
            } else {
                0.0
            };
            assert!((h.magnitude - exact).abs() < 1e-13, "{h:?}");
            if h.order % 2 == 1 {
                assert!(h.phase_deg.abs() < 1e-10, "{h:?}");
            }
        }
    }

    #[test]
    fn a_smooth_waveform_on_uneven_points_keeps_a_low_floor() {
        // Steps between 0.5 and 1.5 ms; second harmonic at −80 dB.
        let mut time = vec![0.0];
        let mut k = 0_u32;
        while *time.last().unwrap() < 1.0 {
            k += 1;
            let step = 1e-3 * (1.0 + 0.5 * (f64::from(k) * 0.7).sin());
            time.push((time.last().unwrap() + step).min(1.0));
        }
        let wave = |t: f64| 3.0 + (TAU * t + 0.5).sin() + 1e-4 * (2.0 * TAU * t - 1.0).sin();
        let values: Vec<f64> = time.iter().map(|t| wave(*t)).collect();
        let s = spectrum(&time, &values, 1.0, 1.0, 9).unwrap();
        assert!((s.dc - 3.0).abs() < 1e-8, "{}", s.dc);
        let [h1, h2, rest @ ..] = s.harmonics.as_slice() else {
            panic!("harmonics");
        };
        assert!((h1.magnitude - 1.0).abs() < 1e-8);
        assert!((h1.phase_deg - 0.5_f64.to_degrees()).abs() < 1e-6);
        assert!((h2.magnitude - 1e-4).abs() < 1e-8);
        assert!((h2.phase_deg + 1.0_f64.to_degrees()).abs() < 1e-2);
        assert!(rest.iter().all(|h| h.magnitude < 1e-8), "{rest:?}");
        assert!((s.thd.unwrap() - 1e-4).abs() < 1e-8);
    }

    #[test]
    fn a_polynomial_source_distorts_as_the_formulas_say() {
        // x = sin: a·x² gives a/2 at 2f, b·x³ gives b/4 at 3f and 3b/4 at f.
        // (`v^3` would be |v|³ in a B source.)
        let c = circuit(
            "V1 in 0 SIN(0 1 1k)\n\
             B1 out 0 V=v(in)+0.02*v(in)*v(in)+0.01*v(in)*v(in)*v(in)\nR1 out 0 1k",
        );
        let r = run_fourier(&c, &spec(1e3, "v(out)"), None).unwrap();
        let s = &r.spectra["v(out)"];
        let m = |k: usize| s.harmonics[k - 1].magnitude;
        assert!((s.dc - 0.01).abs() < 1e-8);
        assert!((m(1) - 1.0075).abs() < 1e-7, "{}", m(1));
        assert!((m(2) - 0.01).abs() < 1e-7);
        assert!((m(3) - 0.0025).abs() < 1e-7);
        assert!((4..=9).all(|k| m(k) < 1e-7));
        let thd = 0.01_f64.hypot(0.0025) / 1.0075;
        assert!((s.thd.unwrap() - thd).abs() < 1e-7);
        assert!(r.settled && r.periods == 2);
    }

    #[test]
    fn a_linear_circuit_adds_no_distortion() {
        let c = circuit("V1 in 0 SIN(0 1 1k)\nR1 in out 1k\nC1 out 0 100n");
        let r = run_fourier(&c, &spec(1e3, "v(out)"), None).unwrap();
        let s = &r.spectra["v(out)"];
        assert!(s.thd.unwrap() < 1e-7, "{:?}", s.thd);
        // |1/(1 + jωRC)| and its angle.
        let wrc = TAU * 0.1;
        assert!((s.harmonics[0].magnitude - 1.0 / 1.0_f64.hypot(wrc)).abs() < 5e-6);
        assert!((s.harmonics[0].phase_deg + wrc.atan().to_degrees()).abs() < 1e-3);
        assert!(r.settled && r.drift.unwrap() < SETTLED);
    }

    #[test]
    fn it_waits_for_the_steady_state_and_says_when_there_is_none() {
        // Time constant 10 ms = 10 periods.
        let c = circuit("V1 in 0 SIN(1 1 1k)\nR1 in out 10k\nC1 out 0 1u IC=0");
        let mut s = spec(1e3, "v(out)");
        s.uic = true;
        let r = run_fourier(&c, &s, None).unwrap();
        assert!(r.settled, "{} {:?}", r.periods, r.drift);
        assert!(r.periods > 80, "{}", r.periods);
        assert!((r.spectra["v(out)"].dc - 1.0).abs() < 1e-4);
        // Too few periods: an answer that says it has not settled.
        s.period = FourierPeriod::Settled { max_periods: 5 };
        let r = run_fourier(&c, &s, None).unwrap();
        assert!(!r.settled && r.periods == 5);
        // 1 kHz does not repeat with 1.5 kHz.
        let c = circuit("V1 in 0 SIN(0 1 1k)\nR1 in 0 10k");
        let mut s = spec(1.5e3, "v(in)");
        s.period = FourierPeriod::Settled { max_periods: 8 };
        assert!(!run_fourier(&c, &s, None).unwrap().settled);
        // One period alone has nothing to be compared with.
        s.period = FourierPeriod::Number(1);
        let r = run_fourier(&c, &s, None).unwrap();
        assert!(!r.settled && r.drift.is_none());
    }

    #[test]
    fn the_period_may_end_anywhere() {
        let c = circuit("V1 in 0 SIN(0 1 1k)\nR1 in 0 10k");
        let mut s = spec(1e3, "v(in)");
        for (end, phase) in [(5e-3, 0.0), (5.25e-3, 90.0), (1e-3, 0.0)] {
            s.period = FourierPeriod::EndingAt(end);
            let r = run_fourier(&c, &s, None).unwrap();
            assert!((r.end - end).abs() < 1e-15 && (r.start - (end - 1e-3)).abs() < 1e-15);
            let h = r.spectra["v(in)"].harmonics[0];
            assert!((h.magnitude - 1.0).abs() < 1e-8);
            assert!((h.phase_deg - phase).abs() < 1e-5, "{h:?}");
        }
        s.period = FourierPeriod::EndingAt(0.9e-3);
        assert!(run_fourier(&c, &s, None).is_err());
    }

    #[test]
    fn hostile_settings_are_refused() {
        let c = circuit("V1 in 0 SIN(0 1 1k)\nR1 in 0 10k");
        let good = spec(1e3, "v(in)");
        assert!(run_fourier(&c, &good, None).is_ok());
        for freq in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e-300, 1e300] {
            assert!(
                run_fourier(
                    &c,
                    &FourierSpec {
                        freq,
                        ..good.clone()
                    },
                    None
                )
                .is_err(),
                "{freq}"
            );
        }
        for harmonics in [0, 1, MAX_HARMONICS + 1, usize::MAX] {
            assert!(
                run_fourier(
                    &c,
                    &FourierSpec {
                        harmonics,
                        ..good.clone()
                    },
                    None
                )
                .is_err()
            );
        }
        for period in [
            FourierPeriod::Number(0),
            FourierPeriod::Number(MAX_PERIODS + 1),
            FourierPeriod::Settled { max_periods: 0 },
            FourierPeriod::EndingAt(f64::NAN),
            FourierPeriod::EndingAt(1e30),
            FourierPeriod::EndingAt(-1.0),
        ] {
            assert!(
                run_fourier(
                    &c,
                    &FourierSpec {
                        period,
                        ..good.clone()
                    },
                    None
                )
                .is_err()
            );
        }
        for signals in [
            vec![],
            vec!["v(none)".to_owned()],
            vec!["v(in,none)".to_owned()],
        ] {
            assert!(
                run_fourier(
                    &c,
                    &FourierSpec {
                        signals,
                        ..good.clone()
                    },
                    None
                )
                .is_err()
            );
        }
        // Samples that do not cover the period, or do not match.
        assert!(spectrum(&[0.0, 0.5], &[0.0, 1.0], 1.0, 1.0, 9).is_err());
        assert!(spectrum(&[0.0, 1.0], &[0.0], 1.0, 1.0, 9).is_err());
        assert!(spectrum(&[], &[], 1.0, 1.0, 9).is_err());
        assert!(spectrum(&[0.0, 1.0], &[0.0, f64::NAN], 1.0, 1.0, 9).is_err());
    }

    #[test]
    fn a_constant_has_no_distortion_figure() {
        let c = circuit("V1 in 0 2\nR1 in 0 10k");
        let r = run_fourier(&c, &spec(1e3, "v(in)"), None).unwrap();
        assert!(r.settled);
        let s = &r.spectra["v(in)"];
        assert!((s.dc - 2.0).abs() < 1e-12 && s.thd.is_none());
    }

    #[test]
    fn the_fundamental_comes_from_the_sources() {
        for (cards, expected) in [
            ("V1 a 0 SIN(0 1 1k)\nR1 a 0 1", Some(1e3)),
            (
                "V1 a 0 SIN(0 1 3k)\nV2 b 0 PULSE(0 1 0 1u 1u 1u 1m)\nR1 a b 1",
                Some(1e3),
            ),
            ("V1 a 0 SIN(0 1 1k)\nV2 b 0 SIN(0 1 1.5k)\nR1 a b 1", None),
            ("V1 a 0 5\nR1 a 0 1", None),
        ] {
            let got = source_frequency(&circuit(cards));
            match (got, expected) {
                (Some(g), Some(e)) => assert!((g / e - 1.0).abs() < 1e-9, "{cards}"),
                (g, e) => assert_eq!(g, e, "{cards}"),
            }
        }
    }

    #[test]
    fn the_four_card_reads_the_end_of_the_transient() {
        let deck = |cards: &str| {
            netlist::parse(&format!(
                "t\nV1 a 0 SIN(0 1 1k)\nR1 a b 1\nR2 b 0 1\n{cards}\n.end\n"
            ))
        };
        let n = deck(".four 1k V(a) v(a, b) I(V1) v(a)\n.tran 1u 4m uic\n.options reltol=1e-4")
            .unwrap();
        let Some(Directive::Fourier(f)) = n.analyses.first() else {
            panic!("{:?}", n.analyses);
        };
        assert_eq!(f.signals, ["v(a)", "v(a,b)", "i(v1)"]);
        assert_eq!(f.period, FourierPeriod::EndingAt(4e-3));
        assert!(f.uic && f.reltol == Some(1e-4) && f.harmonics == 9);
        let r = run_fourier(&n.circuit, f, None).unwrap();
        assert!((r.spectra["v(a,b)"].harmonics[0].magnitude - 0.5).abs() < 1e-8);
        for bad in [
            ".four 1k v(a)",
            ".tran 1u 4m\n.four",
            ".tran 1u 4m\n.four 1k",
            ".tran 1u 4m\n.four 1k v(a",
            ".tran 1u 4m\n.four 1k v()",
            ".tran 1u 4m\n.four 1k v(a,b,c)",
            ".tran 1u 4m\n.four 1k p(a)",
            ".tran 1u 4m\n.four 0 v(a)",
            ".tran 1u 4m\n.four -5 v(a)",
            ".tran 1u 4m\n.four v(a) 1k",
        ] {
            assert!(deck(bad).is_err(), "{bad}");
        }
    }
}
