//! What the BSIM3v3 ([`crate::bsim3`]) and BSIM4 ([`crate::bsim4`]) MOSFET
//! models have in common: physical constants, the table a model card is
//! checked against, the smooth functions that join the regions of the
//! equations, and the charge partition of the channel.

use crate::dual::Dual;

/// Physical constants as the BSIM models fix them (they are part of the
/// model: parameters are extracted with these values).
pub(crate) const Q: f64 = 1.602_19e-19;
/// Boltzmann's constant over the electron charge (V/K).
pub(crate) const KB_Q: f64 = 8.617_087e-5;
/// Permittivity of silicon (F/m).
pub(crate) const EPS_SI: f64 = 1.035_94e-10;

/// The models' bound on exponents: `exp` stays between `exp(−34)` and
/// `exp(34)`.
pub(crate) const EXP_LIMIT: f64 = 34.0;
pub(crate) const MIN_EXP: f64 = 1.713_908_431e-15;
pub(crate) const MAX_EXP: f64 = 5.834_617_425e14;

/// Largest magnitude of any card parameter.
const MAX_PARAMETER: f64 = 1e45;

/// Declares the parameters that take `L`, `W` and `P` companions
/// (`LVTH0`, `WVTH0`, `PVTH0`): a structure of their values for one
/// device and the table of names and defaults.
macro_rules! sized_parameters {
    ($($field:ident = $default:expr),* $(,)?) => {
        /// Values of the size-dependent parameters for one device.
        #[derive(Debug, Clone, PartialEq)]
        pub(crate) struct Sized { $(pub $field: f64),* }

        /// Name and default of every size-dependent parameter.
        const SIZED: &[(&str, f64)] = &[$((stringify!($field), $default)),*];

        impl Sized {
            pub(crate) fn from(value: impl Fn(&str, f64) -> f64) -> Self {
                Self { $($field: value(stringify!($field), $default)),* }
            }
        }
    };
}
pub(crate) use sized_parameters;

/// The sizes a binned card is for (`LMIN` ≤ L < `LMAX`, likewise `W`).
pub(crate) const BIN: [&str; 4] = ["lmin", "lmax", "wmin", "wmax"];

pub(crate) fn find(table: &[(&str, f64)], name: &str) -> Option<f64> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// The parameters a model knows.
pub(crate) struct Table {
    /// The model's name in messages.
    pub model: &'static str,
    /// Parameters with length and width dependences.
    pub sized: &'static [(&'static str, f64)],
    /// Parameters that are the same for every size.
    pub fixed: &'static [(&'static str, f64)],
    /// Model selectors with the values supported here, the default first.
    pub selectors: &'static [(&'static str, &'static [f64])],
    /// Parameters other simulators add to the card: accepted where the
    /// value leaves the model unchanged.
    pub neutral: &'static [(&'static str, f64)],
    /// Lowest version supported and the first one beyond, and how the
    /// range reads.
    pub versions: (f64, f64, &'static str),
    /// Other spellings of a name.
    pub canonical: fn(&str) -> &str,
}

impl Table {
    /// The name under which a card keeps parameter `name = value` (`None`:
    /// nothing to keep), or why it cannot be used.
    pub fn admit(&self, name: &str, value: f64) -> Result<Option<String>, String> {
        let model = self.model;
        let lower = name.to_ascii_lowercase();
        let name = (self.canonical)(&lower);
        if !value.is_finite() || value.abs() > MAX_PARAMETER {
            return Err(format!(
                "{model} parameter {name} = {value} is out of range"
            ));
        }
        if let Some((_, allowed)) = self.selectors.iter().find(|(n, _)| *n == name) {
            if !allowed.contains(&value) {
                return Err(format!("not yet supported: {model} {name} = {value}"));
            }
        } else if let Some(neutral) = find(self.neutral, name) {
            if value != neutral {
                return Err(format!(
                    "not yet supported: {model} {name} = {value} (only {neutral})"
                ));
            }
            return Ok(None);
        } else if name == "version" {
            let (first, beyond, range) = self.versions;
            if !(first..beyond).contains(&value) {
                return Err(format!(
                    "not yet supported: {model} version {value} ({range})"
                ));
            }
        } else {
            let sized = |n: &str| find(self.sized, n).is_some();
            let companion = name.split_at_checked(1).is_some_and(|(prefix, rest)| {
                matches!(prefix, "l" | "w" | "p") && sized((self.canonical)(rest))
            });
            if !(sized(name)
                || companion
                || find(self.fixed, name).is_some()
                || BIN.contains(&name))
            {
                return Err(format!("not yet supported: {model} parameter {name}"));
            }
        }
        Ok(Some(name.to_owned()))
    }

    /// Default of selector `name`.
    pub fn first_choice(&self, name: &str) -> f64 {
        self.selectors
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, v)| v.first().copied())
            .unwrap_or(0.0)
    }

    /// An error unless `v` is in `lo..=hi`.
    pub fn check(&self, v: f64, lo: f64, hi: f64, what: &str) -> Result<(), String> {
        if v.is_finite() && (lo..=hi).contains(&v) {
            Ok(())
        } else {
            Err(format!(
                "{}: {what} must be in {lo:e}..={hi:e}, got {v:e}",
                self.model
            ))
        }
    }
}

/// Currents into the terminals of a transistor and the charges on them, in
/// the n-channel frame, with derivatives with respect to `(vgs, vds, vbs)`.
/// The source has what makes both sums zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Terminals {
    /// Currents into gate, drain and bulk (A).
    pub into: [Dual; 3],
    /// Charges on gate, drain and bulk (C).
    pub charge: [Dual; 3],
}

impl Terminals {
    pub(crate) fn is_finite(&self) -> bool {
        self.into
            .iter()
            .chain(&self.charge)
            .all(|x| x.v.is_finite() && x.d.iter().all(|d| d.is_finite()))
    }
}

/// A transistor the solver sees as four terminals whose currents and
/// charges are functions of `(vgs, vds, vbs)`.
pub(crate) trait FourTerminal {
    /// 1 for an n-channel, −1 for a p-channel device.
    fn sign(&self) -> f64;
    /// Currents and charges in the n-channel frame.
    fn terminals(&self, v: [f64; 3]) -> Terminals;
}

pub(crate) const ZERO: Dual = Dual::constant(0.0);

/// `exp(x)` with the exponent held within ±34.
pub(crate) fn exp_bounded(x: Dual) -> Dual {
    if x.v > EXP_LIMIT {
        Dual::constant(MAX_EXP)
    } else if x.v < -EXP_LIMIT {
        Dual::constant(MIN_EXP)
    } else {
        x.exp()
    }
}

/// `1 + x`, going over to `(1 + 3x)/(3 + 8x)` below `x = −0.5` (it stays
/// positive).
pub(crate) fn floor_half(x: Dual) -> Dual {
    if x.v >= -0.5 {
        x + 1.0
    } else {
        (x * 3.0 + 1.0) / (x * 8.0 + 3.0)
    }
}

/// `1 + x`, going over to `(0.8 + x)/(17 + 20x)` below `x = −0.9`.
pub(crate) fn floor_factor(x: Dual) -> Dual {
    if x.v >= -0.9 {
        x + 1.0
    } else {
        (x + 0.8) / (x * 20.0 + 17.0)
    }
}

/// `1/(1 + x)`, bounded the same way.
pub(crate) fn recip_factor(x: Dual) -> Dual {
    if x.v >= -0.9 {
        (x + 1.0).recip()
    } else {
        (x * 20.0 + 17.0) / (x + 0.8)
    }
}

/// `x` above `lo`, going over to `(2·lo − x)/(3 − 2x/lo)` below it.
pub(crate) fn floor_value(x: Dual, lo: f64) -> Dual {
    if x.v >= lo {
        x
    } else {
        (2.0 * lo - x) / (3.0 - x * (2.0 / lo))
    }
}

/// `1 + x` as the denominator of the mobility, going over to
/// `(0.6 + x)/(7 + 10x)` below `x = −0.8`.
pub(crate) fn floor_mobility(x: Dual) -> Dual {
    if x.v >= -0.8 {
        x + 1.0
    } else {
        (x + 0.6) / (x * 10.0 + 7.0)
    }
}

/// The smooth minimum of `v` (≥ 0) and `sat` (≥ 0) with smoothing `delta`,
/// `sat − ½·(u + √(u² + 4·delta·sat))` for `u = sat − v − delta`. In this
/// form it is exactly 0 at `v = 0` and loses no digits near it.
pub(crate) fn smooth_min(v: Dual, sat: Dual, delta: f64) -> Dual {
    let u = sat - v - delta;
    let root = (u * u + sat * (4.0 * delta)).sqrt();
    sat * v * 2.0 / (sat + v + delta + root)
}

/// Gate voltage behind the depletion layer of a polysilicon gate doped
/// `ngate` (cm⁻³) of permittivity `eps`, over an oxide of capacitance `cox`, from `onset` on; the
/// voltage lost in the gate stays below the band gap.
pub(crate) fn poly_depletion(vgs: Dual, onset: f64, (ngate, eps): (f64, f64), cox: f64) -> Dual {
    if ngate > 1e18 && ngate < 1e25 && vgs.v > onset {
        let a = 1e6 * 1.602_176_6e-19 * eps * ngate / (cox * cox);
        let v = ((vgs - onset) * (2.0 / a) + 1.0).sqrt() - 1.0;
        let vpoly = v * v * (0.5 * a);
        let room = 1.12 - vpoly - 0.05;
        vgs - (1.12 - (room + (room * room + 0.224).sqrt()) * 0.5)
    } else {
        vgs
    }
}

/// The saturation parameter `λ = A2 + A1·Vgsteff`, held at most 1.
pub(crate) fn saturation_lambda(a1: f64, a2: f64, vgsteff: Dual) -> Dual {
    if a1 == 0.0 {
        Dual::constant(a2)
    } else if a1 > 0.0 {
        let room = 1.0 - a2;
        let u = room - vgsteff * a1 - 1e-4;
        1.0 - (u + (u * u + 4e-4 * room).sqrt()) * 0.5
    } else {
        let u = vgsteff * a1 + a2 - 1e-4;
        (u + (u * u + 4e-4 * a2).sqrt()) * 0.5
    }
}

/// Charges `[gate, bulk, drain]` of a channel with overdrive `vgst`, bulk
/// charge factor `a` and voltage `vd` (at most `vgst/a`) along it, over
/// oxide capacitance `cap`; `q_dep` is the accumulation and depletion
/// charge. `xpart` splits the inversion charge between drain and source:
/// 40/60 below 0.5, 50/50 at it, 0/100 above.
pub(crate) fn partition(
    vgst: Dual,
    a: Dual,
    vd: Dual,
    cap: Dual,
    q_dep: Dual,
    xpart: f64,
) -> [Dual; 3] {
    let av = a * vd;
    let mean = vgst - av * 0.5 + 1e-20;
    let tilt = vd * av / (mean * 12.0);
    let q_inv = -(cap * (vgst - av * 0.5 + a * tilt));
    let q_bulk = cap * (1.0 - a) * (vd * 0.5 - tilt);
    let q_source = if xpart > 0.5 {
        -(cap * (vgst * 0.5 + av * 0.25 - av * av / (mean * 24.0)))
    } else if xpart < 0.5 {
        let poly = vgst * (av * av * (2.0 / 3.0) + vgst * (vgst - av * (4.0 / 3.0)))
            - av * av * av * (2.0 / 15.0);
        -(cap * poly / (mean * mean * 2.0))
    } else {
        q_inv * 0.5
    };
    let gate = -(q_inv + q_bulk) + q_dep;
    [gate, q_bulk - q_dep, q_inv - q_source]
}

/// Charge of a gate overlap capacitance at voltage `v` across it: the
/// constant part `c` (F) and the lightly doped diffusion below it (`cl`
/// farads with coefficient `ckappa`), which a reverse voltage depletes.
pub(crate) fn overlap_charge(v: Dual, c: f64, cl: f64, ckappa: f64) -> Dual {
    // `v` where it is negative, 0 above, smoothly.
    let u = v + 0.02;
    let low = (u - (u * u + 0.08).sqrt()) * 0.5;
    let root = (1.0 - low * (4.0 / ckappa)).sqrt();
    v * (c + cl) - (low + (root - 1.0) * (0.5 * ckappa)) * cl
}
