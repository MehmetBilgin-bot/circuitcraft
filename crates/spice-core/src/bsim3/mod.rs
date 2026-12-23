//! BSIM3v3: the short-channel MOSFET model of UC Berkeley (W. Liu, X. Jin,
//! J. Chen, M.-C. Jeng, Z. Liu, Y. Cheng, K. Chen, M. Chan, K. Hui,
//! J. Huang, R. Tu, P. K. Ko, C. Hu, "BSIM3v3.3 MOSFET Model: Users'
//! Manual", University of California, Berkeley; Y. Cheng, C. Hu, "MOSFET
//! Modeling & BSIM3 User's Guide", Kluwer, 1999), SPICE `LEVEL=8` and
//! `LEVEL=49`. The equations are written from those publications; the
//! physical constants and defaults were checked against ngspice, run as a
//! black box (see `tests/golden/bsim3_*`).
//!
//! * [`Bsim3Card`] is a model card as given: a channel type and the named
//!   parameters, nothing else, so it exports exactly as it came in.
//! * [`Device`] is that card evaluated for one transistor: geometry
//!   (effective sizes, `L`/`W`/`P` length and width dependences) and
//!   temperature, everything that does not depend on the voltages.
//! * `eval` computes the channel and substrate currents and the
//!   terminal charges with exact derivatives, `noise` the noise densities.

mod eval;
mod noise;
#[cfg(test)]
mod tests;

use crate::circuit::{ZERO_CELSIUS_K, silicon_gap};
use crate::mosfet::Channel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// Physical constants as BSIM3 fixes them (they are part of the model:
/// parameters are extracted with these values).
pub(crate) const Q: f64 = 1.602_19e-19;
/// Boltzmann's constant over the electron charge (V/K).
pub(crate) const KB_Q: f64 = 8.617_087e-5;
/// Permittivities of silicon dioxide and silicon (F/m).
pub(crate) const EPS_OX: f64 = 3.453_133e-11;
pub(crate) const EPS_SI: f64 = 1.035_94e-10;

/// The model's bound on exponents: `exp` stays between `exp(−34)` and
/// `exp(34)`.
pub(crate) const EXP_LIMIT: f64 = 34.0;
pub(crate) const MIN_EXP: f64 = 1.713_908_431e-15;
pub(crate) const MAX_EXP: f64 = 5.834_617_425e14;

/// The version a card without `VERSION` gets.
const LATEST_VERSION: f64 = 3.3;

/// Largest magnitude of any card parameter.
const MAX_PARAMETER: f64 = 1e40;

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
            fn from(value: impl Fn(&str, f64) -> f64) -> Self {
                Self { $($field: value(stringify!($field), $default)),* }
            }
        }
    };
}

sized_parameters! {
    vth0 = 0.7, vfb = -1.0, k1 = 0.0, k2 = 0.0, k3 = 80.0, k3b = 0.0, w0 = 2.5e-6,
    nlx = 1.74e-7, dvt0 = 2.2, dvt1 = 0.53, dvt2 = -0.032, dvt0w = 0.0,
    dvt1w = 5.3e6, dvt2w = -0.032, nch = 1.7e17, nsub = 6e16, ngate = 0.0,
    gamma1 = 0.0, gamma2 = 0.0, vbx = 0.0, vbm = -3.0, xt = 1.55e-7, xj = 1.5e-7,
    u0 = 0.067, ua = 2.25e-9, ub = 5.87e-19, uc = -4.65e-11, vsat = 8e4, a0 = 1.0,
    ags = 0.0, a1 = 0.0, a2 = 1.0, b0 = 0.0, b1 = 0.0, keta = -0.047, rdsw = 0.0,
    prwg = 0.0, prwb = 0.0, wr = 1.0, dwg = 0.0, dwb = 0.0, voff = -0.08,
    nfactor = 1.0, cdsc = 2.4e-4, cdscb = 0.0, cdscd = 0.0, cit = 0.0, eta0 = 0.08,
    etab = -0.07, dsub = 0.56, drout = 0.56, pclm = 1.3, pdiblc1 = 0.39,
    pdiblc2 = 0.0086, pdiblcb = 0.0, pscbe1 = 4.24e8, pscbe2 = 1e-5, pvag = 0.0,
    delta = 0.01, alpha0 = 0.0, alpha1 = 0.0, beta0 = 30.0, kt1 = -0.11, kt1l = 0.0,
    kt2 = 0.022, ute = -1.5, ua1 = 4.31e-9, ub1 = -7.61e-18, uc1 = -5.6e-11,
    at = 3.3e4, prt = 0.0, cgsl = 0.0, cgdl = 0.0, ckappa = 0.6, cf = 0.0,
    clc = 1e-7, cle = 0.6, vfbcv = -1.0, noff = 1.0, voffcv = 0.0, acde = 1.0,
    moin = 15.0, elm = 5.0,
}

/// Name and default of the parameters that are the same for every size.
/// A NaN default is computed from other parameters where it is used.
const FIXED: &[(&str, f64)] = &[
    ("tox", 1.5e-8),
    ("toxm", f64::NAN),
    ("tnom", f64::NAN),
    // Effective length and width.
    ("lint", 0.0),
    ("ll", 0.0),
    ("lln", 1.0),
    ("lw", 0.0),
    ("lwn", 1.0),
    ("lwl", 0.0),
    ("wint", 0.0),
    ("wl", 0.0),
    ("wln", 1.0),
    ("ww", 0.0),
    ("wwn", 1.0),
    ("wwl", 0.0),
    ("dlc", f64::NAN),
    ("llc", f64::NAN),
    ("lwc", f64::NAN),
    ("lwlc", f64::NAN),
    ("dwc", f64::NAN),
    ("wlc", f64::NAN),
    ("wwc", f64::NAN),
    ("wwlc", f64::NAN),
    ("xl", 0.0),
    ("xw", 0.0),
    // Overlap capacitances and charge partition.
    ("cgso", f64::NAN),
    ("cgdo", f64::NAN),
    ("cgbo", f64::NAN),
    ("xpart", 0.0),
    // Diffusions and their junctions.
    ("rsh", 0.0),
    ("js", 1e-4),
    ("jsw", 0.0),
    ("nj", 1.0),
    ("xti", 3.0),
    ("ijth", 0.1),
    ("cj", 5e-4),
    ("mj", 0.5),
    ("pb", 1.0),
    ("cjsw", 5e-10),
    ("mjsw", 0.33),
    ("pbsw", 1.0),
    ("cjswg", f64::NAN),
    ("mjswg", f64::NAN),
    ("pbswg", f64::NAN),
    ("tcj", 0.0),
    ("tpb", 0.0),
    ("tcjsw", 0.0),
    ("tpbsw", 0.0),
    ("tcjswg", 0.0),
    ("tpbswg", 0.0),
    // Noise.
    ("noia", f64::NAN),
    ("noib", f64::NAN),
    ("noic", f64::NAN),
    ("em", 4.1e7),
    ("ef", 1.0),
    ("af", 1.0),
    ("kf", 0.0),
    ("lintnoi", 0.0),
];

/// Model selectors with the values this implementation supports; the first
/// is the default.
const SELECTORS: &[(&str, &[f64])] = &[
    ("mobmod", &[1.0, 2.0, 3.0]),
    ("capmod", &[3.0, 2.0, 1.0, 0.0]),
    ("noimod", &[1.0, 2.0, 3.0, 4.0]),
    ("nqsmod", &[0.0]),
    ("acnqsmod", &[0.0]),
    ("binunit", &[1.0, 2.0]),
    ("paramchk", &[0.0, 1.0]),
];

/// Parameters other simulators add to the card: accepted where the value
/// leaves the model unchanged.
const NEUTRAL: &[(&str, f64)] = &[
    ("acm", 0.0),
    ("calcacm", 0.0),
    ("hdif", 0.0),
    ("ldif", 0.0),
    ("ld", 0.0),
    ("rd", 0.0),
    ("rs", 0.0),
    ("rdc", 0.0),
    ("rsc", 0.0),
    ("wmlt", 1.0),
];

/// The sizes a binned card is for (`LMIN` ≤ L < `LMAX`, likewise `W`).
const BIN: [&str; 4] = ["lmin", "lmax", "wmin", "wmax"];

/// `name` as the card table spells it.
fn canonical(name: &str) -> &str {
    match name {
        "vtho" => "vth0",
        "uo" => "u0",
        "npeak" => "nch",
        _ => name,
    }
}

fn find(table: &[(&str, f64)], name: &str) -> Option<f64> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// A BSIM3v3 model card: channel type and the parameters it states, by
/// their lower-case SPICE names. Everything absent has its default.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Bsim3Card {
    pub channel: Channel,
    pub params: BTreeMap<String, f64>,
}

impl Bsim3Card {
    /// Sets parameter `name` (any case), or says why it cannot be used.
    pub fn set(&mut self, name: &str, value: f64) -> Result<(), String> {
        let lower = name.to_ascii_lowercase();
        let name = canonical(&lower);
        if !value.is_finite() || value.abs() > MAX_PARAMETER {
            return Err(format!("BSIM3 parameter {name} = {value} is out of range"));
        }
        if let Some((_, allowed)) = SELECTORS.iter().find(|(n, _)| *n == name) {
            if !allowed.contains(&value) {
                return Err(format!("not yet supported: BSIM3 {name} = {value}"));
            }
        } else if let Some(neutral) = find(NEUTRAL, name) {
            if value != neutral {
                return Err(format!(
                    "not yet supported: BSIM3 {name} = {value} (only {neutral})"
                ));
            }
            return Ok(());
        } else if name == "version" {
            if !(3.1..3.4).contains(&value) {
                return Err(format!(
                    "not yet supported: BSIM3 version {value} (3.1 to 3.3)"
                ));
            }
        } else {
            let sized = |n: &str| find(SIZED, n).is_some();
            let companion = name.split_at_checked(1).is_some_and(|(prefix, rest)| {
                matches!(prefix, "l" | "w" | "p") && sized(canonical(rest))
            });
            if !(sized(name) || companion || find(FIXED, name).is_some() || BIN.contains(&name)) {
                return Err(format!("not yet supported: BSIM3 parameter {name}"));
            }
        }
        self.params.insert(name.to_owned(), value);
        Ok(())
    }

    /// Value of `name` on the card.
    pub fn given(&self, name: &str) -> Option<f64> {
        self.params.get(name).copied()
    }

    fn or(&self, name: &str, default: f64) -> f64 {
        self.given(name).unwrap_or(default)
    }

    /// Value of a size-independent parameter with its default.
    fn fixed(&self, name: &str) -> f64 {
        self.or(name, find(FIXED, name).unwrap_or(0.0))
    }

    fn selector(&self, name: &str) -> u8 {
        let default = SELECTORS
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, v)| v.first().copied())
            .unwrap_or(0.0);
        // Bounded by `set`.
        self.or(name, default) as u8
    }

    /// Whether the card's bin (`LMIN` … `WMAX`) holds a transistor of this
    /// drawn size.
    pub fn fits(&self, l: f64, w: f64) -> bool {
        // A hair of slack: sizes come from decimal text.
        let within = |v: f64, lo: f64, hi: f64| v >= lo * (1.0 - 1e-9) && v < hi * (1.0 - 1e-9);
        within(l, self.or("lmin", 0.0), self.or("lmax", 1.0))
            && within(w, self.or("wmin", 0.0), self.or("wmax", 1.0))
    }

    /// Whether the card states a bin of its own.
    pub fn has_bin(&self) -> bool {
        BIN.iter().any(|n| self.params.contains_key(*n))
    }
}

/// A BSIM3 transistor: drawn channel size (m), the diffusion areas (m²)
/// and perimeters (m) of its junctions, their lengths in squares of `RSH`,
/// and how many such transistors are in parallel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bsim3Geometry {
    pub w: f64,
    pub l: f64,
    pub ad: f64,
    #[serde(rename = "as")]
    pub as_: f64,
    pub pd: f64,
    pub ps: f64,
    pub nrd: f64,
    pub nrs: f64,
    pub m: f64,
}

impl Bsim3Geometry {
    pub const DEFAULT: Bsim3Geometry = Bsim3Geometry {
        w: 5e-6,
        l: 5e-6,
        ad: 0.0,
        as_: 0.0,
        pd: 0.0,
        ps: 0.0,
        nrd: 1.0,
        nrs: 1.0,
        m: 1.0,
    };

    pub(crate) fn validate(&self) -> Result<(), String> {
        for (v, lo, hi, what) in [
            (self.w, 1e-9, 1.0, "channel width W (m)"),
            (self.l, 1e-9, 1.0, "channel length L (m)"),
            (self.ad, 0.0, 1.0, "drain area AD (m²)"),
            (self.as_, 0.0, 1.0, "source area AS (m²)"),
            (self.pd, 0.0, 10.0, "drain perimeter PD (m)"),
            (self.ps, 0.0, 10.0, "source perimeter PS (m)"),
            (self.nrd, 0.0, 1e6, "drain squares NRD"),
            (self.nrs, 0.0, 1e6, "source squares NRS"),
            (self.m, 1e-6, 1e9, "parallel count M"),
        ] {
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                return Err(format!("{what} must be in {lo}..={hi}, got {v}"));
            }
        }
        Ok(())
    }
}

impl Default for Bsim3Geometry {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// One bulk junction component: bottom, field sidewall or gate sidewall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Depletion {
    /// Zero-bias capacitance (F).
    pub cj: f64,
    pub pb: f64,
    pub mj: f64,
}

/// A bulk junction of one transistor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Junction {
    /// Saturation current (A).
    pub is: f64,
    pub depletion: [Depletion; 3],
}

/// A card evaluated for one transistor at one temperature. Currents and
/// charges are per parallel transistor; the caller multiplies by `mult`.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub(crate) channel: Channel,
    pub(crate) p: Sized,
    /// Model version, e.g. 3.24 for 3.2.4.
    pub(crate) version: f64,
    pub(crate) mobmod: u8,
    pub(crate) capmod: u8,
    pub(crate) noimod: u8,
    /// Thermal voltage and the temperature rise over nominal, relative.
    pub(crate) vtm: f64,
    pub(crate) temp_k: f64,
    pub(crate) t_rise: f64,
    pub(crate) tox: f64,
    pub(crate) cox: f64,
    pub(crate) leff: f64,
    pub(crate) weff: f64,
    pub(crate) leff_cv: f64,
    pub(crate) weff_cv: f64,
    pub(crate) phi: f64,
    pub(crate) sqrt_phi: f64,
    pub(crate) vbi: f64,
    pub(crate) xdep0: f64,
    /// Depletion capacitance at threshold (F/m²).
    pub(crate) cdep0: f64,
    /// `√(εsi·Tox/εox)`: depletion width to characteristic length.
    pub(crate) factor1: f64,
    /// Characteristic length of the saturation region (m).
    pub(crate) litl: f64,
    pub(crate) ldeb: f64,
    pub(crate) acde: f64,
    pub(crate) vbsc: f64,
    pub(crate) vfb: f64,
    pub(crate) vfbzb: f64,
    pub(crate) vth0: f64,
    pub(crate) k1: f64,
    pub(crate) k1ox: f64,
    pub(crate) k2ox: f64,
    pub(crate) theta0vb0: f64,
    pub(crate) theta_rout: f64,
    /// Mobility coefficients, saturation velocity and channel resistance
    /// at the device temperature.
    pub(crate) u0: f64,
    pub(crate) ua: f64,
    pub(crate) ub: f64,
    pub(crate) uc: f64,
    pub(crate) vsat: f64,
    pub(crate) rds0: f64,
    pub(crate) abulk_cv: f64,
    /// Overlap capacitances of the whole width / length (F).
    pub(crate) cgso: f64,
    pub(crate) cgdo: f64,
    pub(crate) cgbo: f64,
    pub(crate) xpart: f64,
    /// Drain and source diffusion resistances (Ω, all in parallel).
    pub(crate) rd: f64,
    pub(crate) rs: f64,
    pub(crate) drain: Junction,
    pub(crate) source: Junction,
    /// Emission coefficient of the junctions and the current above which
    /// they continue as a straight line (0: never).
    pub(crate) nj: f64,
    pub(crate) ijth: f64,
    pub(crate) noise: noise::Parameters,
    /// Number of parallel transistors.
    pub(crate) mult: f64,
}

/// `exp(x)·(1 + 2·exp(x))`, the short-channel sum with the exponent
/// bounded from below.
fn short_channel(x: f64) -> f64 {
    let e = if x > -EXP_LIMIT { x.exp() } else { MIN_EXP };
    e * (1.0 + 2.0 * e)
}

impl Device {
    /// Evaluates `card` for a transistor of size `g` at `temp_c`, with
    /// `tnom_c` as nominal temperature unless the card has its own.
    pub fn new(
        card: &Bsim3Card,
        g: &Bsim3Geometry,
        temp_c: f64,
        tnom_c: f64,
    ) -> Result<Device, String> {
        g.validate()?;
        let sign = card.channel.sign();
        let n_channel = card.channel == Channel::N;
        let version = card.or("version", LATEST_VERSION);
        if version < 3.2 && card.given("capmod") == Some(3.0) {
            return Err("BSIM3 CAPMOD=3 needs VERSION 3.2 or later".into());
        }
        let tox = card.fixed("tox");
        check(tox, 1e-10, 1e-6, "oxide thickness TOX (m)")?;
        let toxm = card.or("toxm", tox);
        check(toxm, 1e-10, 1e-6, "oxide thickness TOXM (m)")?;
        let cox = EPS_OX / tox;
        let tnom_c = card.or("tnom", tnom_c);
        check(tnom_c, -200.0, 500.0, "nominal temperature TNOM (°C)")?;
        let (t, t0) = (temp_c + ZERO_CELSIUS_K, tnom_c + ZERO_CELSIUS_K);
        let (vtm, vtm0) = (KB_Q * t, KB_Q * t0);
        let ratio = t / t0;
        let t_rise = ratio - 1.0;

        // Effective sizes: `INT` plus the length and width dependences.
        let (l, w) = (g.l + card.fixed("xl"), g.w + card.fixed("xw"));
        if !(l > 0.0 && w > 0.0) {
            return Err("XL or XW leaves no channel".into());
        }
        let shrink = |a: f64, b: f64, c: f64, na: &str, nb: &str| {
            let (x, y) = (l.powf(card.fixed(na)), w.powf(card.fixed(nb)));
            a / x + b / y + c / (x * y)
        };
        let [ll, lw, lwl] = ["ll", "lw", "lwl"].map(|n| card.fixed(n));
        let [wl, ww, wwl] = ["wl", "ww", "wwl"].map(|n| card.fixed(n));
        let dl = card.fixed("lint") + shrink(ll, lw, lwl, "lln", "lwn");
        let dw = card.fixed("wint") + shrink(wl, ww, wwl, "wln", "wwn");
        let dlc = card.or("dlc", card.fixed("lint"))
            + shrink(
                card.or("llc", ll),
                card.or("lwc", lw),
                card.or("lwlc", lwl),
                "lln",
                "lwn",
            );
        let dwc = card.or("dwc", card.fixed("wint"))
            + shrink(
                card.or("wlc", wl),
                card.or("wwc", ww),
                card.or("wwlc", wwl),
                "wln",
                "wwn",
            );
        let (leff, weff) = (l - 2.0 * dl, w - 2.0 * dw);
        let (leff_cv, weff_cv) = (l - 2.0 * dlc, w - 2.0 * dwc);
        for (v, what) in [
            (leff, "effective channel length"),
            (weff, "effective channel width"),
            (leff_cv, "effective channel length for the capacitances"),
            (weff_cv, "effective channel width for the capacitances"),
        ] {
            if !(v.is_finite() && v >= 1e-9) {
                return Err(format!(
                    "{what} {v:e} m is not positive (check LINT/WINT and L/W)"
                ));
            }
        }

        // Size dependence of the parameters.
        let unit = if card.selector("binunit") == 2 {
            1.0
        } else {
            1e-6
        };
        let (inv_l, inv_w) = (unit / leff, unit / weff);
        let inv_p = inv_l * inv_w;
        let mobmod = card.selector("mobmod");
        let base = |name: &str, default: f64| -> f64 {
            let default = match name {
                "vth0" => sign * default,
                "u0" if !n_channel => 0.025,
                "uc" if mobmod == 3 => -0.0465,
                "uc1" if mobmod == 3 => -0.056,
                "dsub" => card.or("drout", default),
                "cf" => 2.0 * EPS_OX / PI * (1.0 + 0.4e-6 / tox).ln(),
                _ => default,
            };
            let v = card.or(name, default);
            match name {
                // Doping given per cubic metre.
                "nch" if v > 1e20 => v * 1e-6,
                "ngate" if v > 1e23 => v * 1e-6,
                _ => v,
            }
        };
        let term = |prefix: &str, name: &str| card.or(&format!("{prefix}{name}"), 0.0);
        let mut p = Sized::from(|name, default| {
            base(name, default)
                + term("l", name) * inv_l
                + term("w", name) * inv_w
                + term("p", name) * inv_p
        });

        // Temperature.
        let (ua, ub, uc) = (
            p.ua + p.ua1 * t_rise,
            p.ub + p.ub1 * t_rise,
            p.uc + p.uc1 * t_rise,
        );
        if p.u0 > 1.0 {
            // Given in cm²/V·s.
            p.u0 *= 1e-4;
        }
        let u0 = p.u0 * ratio.powf(p.ute);
        let vsat = p.vsat - p.at * t_rise;
        let rds0 = ((p.rdsw + p.prt * t_rise) / (weff * 1e6).powf(p.wr)).max(0.0);
        check(u0, 1e-9, 10.0, "mobility U0 (m²/V·s) at this temperature")?;
        check(vsat, 1e2, 1e9, "saturation velocity VSAT (m/s)")?;

        // Threshold: surface potential, depletion and body effect.
        let has = |name: &str| card.given(name).is_some();
        if !has("nch") && has("gamma1") {
            let s = p.gamma1 * cox;
            p.nch = 3.021e22 * s * s;
        }
        check(p.nch, 1e12, 1e21, "channel doping NCH (cm⁻³)")?;
        check(p.nsub, 1e10, 1e21, "substrate doping NSUB (cm⁻³)")?;
        check(p.xj, 1e-10, 1e-3, "junction depth XJ (m)")?;
        check(p.delta, 1e-6, 10.0, "smoothing DELTA (V)")?;
        check(p.w0 + weff, 1e-10, 10.0, "W0 plus the effective width (m)")?;
        check(p.b1 + weff, 1e-10, 10.0, "B1 plus the effective width (m)")?;
        check(p.a2, 0.01, 1.0, "saturation parameter A2")?;
        check(1.0 + p.nlx / leff, 0.0, 1e6, "1 + NLX/Leff")?;
        check(p.noff, 0.1, 100.0, "NOFF")?;
        check(p.moin, 1e-3, 1e6, "MOIN")?;
        check(p.acde, 0.0, 1e6, "ACDE")?;
        check(p.ckappa, 1e-6, 1e6, "CKAPPA (V)")?;
        check(p.nfactor, -10.0, 1e3, "NFACTOR")?;
        let eg0 = silicon_gap(t0);
        let ni = 1.45e10 * (t0 / 300.15).powf(1.5) * (21.556_598_1 - eg0 / (2.0 * vtm0)).exp();
        let phi = 2.0 * vtm0 * (p.nch / ni).ln();
        check(phi, 0.05, 3.0, "surface potential PHI (V)")?;
        let sqrt_phi = phi.sqrt();
        let n_m3 = p.nch * 1e6;
        let xdep0 = (2.0 * EPS_SI * phi / (Q * n_m3)).sqrt();
        let litl = (3.0 * p.xj * tox).sqrt();
        let vbi = vtm0 * (1e20 * p.nch / (ni * ni)).ln();
        let cdep0 = (Q * EPS_SI * n_m3 / 2.0 / phi).sqrt();
        let ldeb = (EPS_SI * vtm0 / (Q * n_m3)).sqrt() / 3.0;
        let acde = p.acde * (p.nch / 2e16).powf(-0.25);
        if has("k1") || has("k2") {
            if !has("k1") {
                p.k1 += 0.53;
            }
            if !has("k2") {
                p.k2 -= 0.0186;
            }
        } else {
            // From the doping profile.
            let vbx = if has("vbx") {
                p.vbx
            } else {
                phi - 7.7348e-4 * p.nch * p.xt * p.xt
            };
            let (vbx, vbm) = (-vbx.abs(), -p.vbm.abs());
            let gamma = |given: &str, v: f64, n: f64| {
                if has(given) {
                    v
                } else {
                    5.753e-12 * n.sqrt() / cox
                }
            };
            let g1 = gamma("gamma1", p.gamma1, p.nch);
            let g2 = gamma("gamma2", p.gamma2, p.nsub);
            let num = (g1 - g2) * ((phi - vbx).sqrt() - sqrt_phi);
            let den = 2.0 * ((phi * (phi - vbm)).sqrt() - phi) + vbm;
            p.k2 = num / den;
            p.k1 = g2 - 2.0 * p.k2 * (phi - vbm).sqrt();
        }
        let vbsc = if p.k2 < 0.0 {
            let s = 0.5 * p.k1 / p.k2;
            (0.9 * (phi - s * s)).clamp(-30.0, -3.0)
        } else {
            -30.0
        }
        .min(-p.vbm.abs());
        let (k1ox, k2ox) = (p.k1 * tox / toxm, p.k2 * tox / toxm);
        let (vth0, vfb) = if has("vth0") {
            let v = sign * p.vth0;
            (
                v,
                if has("vfb") {
                    p.vfb
                } else {
                    v - phi - p.k1 * sqrt_phi
                },
            )
        } else {
            // From the flat-band voltage (default −1 V).
            (p.vfb + phi + p.k1 * sqrt_phi, p.vfb)
        };

        // Drain-induced barrier lowering and output resistance.
        let factor1 = (EPS_SI / EPS_OX * tox).sqrt();
        let lt0 = factor1 * xdep0.sqrt();
        let dibl = |d: f64| {
            let e = (-0.5 * d * leff / lt0).exp();
            e + 2.0 * e * e
        };
        let theta0vb0 = dibl(p.dsub);
        let theta_rout = p.pdiblc1 * dibl(p.drout) + p.pdiblc2;

        // Zero-bias flat-band voltage of the capacitance models.
        let barrier = vbi - phi;
        let narrow = p.dvt0w * short_channel(-0.5 * p.dvt1w * weff * leff / lt0) * barrier;
        let short = p.dvt0 * short_channel(-0.5 * p.dvt1 * leff / lt0) * barrier;
        let lateral = k1ox * ((1.0 + p.nlx / leff).sqrt() - 1.0) * sqrt_phi
            + (p.kt1 + p.kt1l / leff) * t_rise;
        let vfbzb = vth0 - narrow - short + p.k3 * tox * phi / (weff + p.w0) + lateral
            - phi
            - p.k1 * sqrt_phi;

        // Overlap capacitances: given, from DLC, or 0.6·XJ·Cox.
        let overlap = |name: &str, bias: f64| {
            card.given(name).unwrap_or_else(|| {
                match card.given("dlc").filter(|d| *d > 0.0) {
                    Some(d) => d * cox - bias,
                    None => 0.6 * base("xj", 1.5e-7) * cox,
                }
                .max(0.0)
            })
        };
        let cgso = (overlap("cgso", card.or("cgsl", 0.0)) + p.cf) * weff_cv;
        let cgdo = (overlap("cgdo", card.or("cgdl", 0.0)) + p.cf) * weff_cv;
        let cgbo = card
            .given("cgbo")
            .unwrap_or(2.0 * card.or("dwc", card.fixed("wint")) * cox)
            * leff_cv;
        for (v, what) in [(cgso, "CGSO"), (cgdo, "CGDO"), (cgbo, "CGBO")] {
            check(v, 0.0, 1.0, &format!("overlap capacitance {what} (F)"))?;
        }

        // Bulk junctions.
        let dt = t - t0;
        let nj = card.fixed("nj");
        check(nj, 0.1, 100.0, "junction emission coefficient NJ")?;
        let heat = if t == t0 {
            1.0
        } else {
            ((eg0 / vtm0 - silicon_gap(t) / vtm + card.fixed("xti") * ratio.ln()) / nj).exp()
        };
        let (js, jsw) = (card.fixed("js") * heat, card.fixed("jsw") * heat);
        let bottom = [
            card.fixed("cj") * (1.0 + card.fixed("tcj") * dt),
            card.fixed("pb") - card.fixed("tpb") * dt,
            card.fixed("mj"),
        ];
        let side = [
            card.fixed("cjsw") * (1.0 + card.fixed("tcjsw") * dt),
            card.fixed("pbsw") - card.fixed("tpbsw") * dt,
            card.fixed("mjsw"),
        ];
        let gate = [
            card.or("cjswg", card.fixed("cjsw")) * (1.0 + card.fixed("tcjswg") * dt),
            card.or("pbswg", card.fixed("pbsw")) - card.fixed("tpbswg") * dt,
            card.or("mjswg", card.fixed("mjsw")),
        ];
        for [cj, pb, mj] in [bottom, side, gate] {
            check(cj, 0.0, 1.0, "junction capacitance CJ/CJSW/CJSWG")?;
            check(pb, 0.01, 10.0, "junction potential PB/PBSW/PBSWG (V)")?;
            check(mj, 0.0, 0.99, "junction grading MJ/MJSW/MJSWG")?;
        }
        let junction = |area: f64, perimeter: f64| {
            // The perimeter along the gate has its own capacitance.
            let (side_len, gate_len) = if perimeter <= weff {
                (0.0, perimeter)
            } else {
                (perimeter - weff, weff)
            };
            let is = if area <= 0.0 && perimeter <= 0.0 {
                1e-14
            } else {
                area * js + perimeter * jsw
            };
            let part = |[cj, pb, mj]: [f64; 3], size: f64| Depletion {
                cj: cj * size * g.m,
                pb,
                mj,
            };
            Junction {
                is: is * g.m,
                depletion: [
                    part(bottom, area),
                    part(side, side_len),
                    part(gate, gate_len),
                ],
            }
        };
        let (drain, source) = (junction(g.ad, g.pd), junction(g.as_, g.ps));
        for j in [drain, source] {
            check(j.is, 0.0, 1.0, "junction saturation current (A)")?;
        }
        let rsh = card.fixed("rsh");
        check(rsh, 0.0, 1e9, "sheet resistance RSH (Ω)")?;
        let ijth = card.fixed("ijth");
        check(ijth, 0.0, 1e6, "junction limit current IJTH (A)")?;

        let device = Device {
            channel: card.channel,
            version,
            mobmod,
            capmod: if version < 3.2 && card.given("capmod").is_none() {
                2
            } else {
                card.selector("capmod")
            },
            noimod: card.selector("noimod"),
            vtm,
            temp_k: t,
            t_rise,
            tox,
            cox,
            leff,
            weff,
            leff_cv,
            weff_cv,
            phi,
            sqrt_phi,
            vbi,
            xdep0,
            cdep0,
            factor1,
            litl,
            ldeb,
            acde,
            vbsc,
            vfb,
            vfbzb,
            vth0,
            k1: p.k1,
            k1ox,
            k2ox,
            theta0vb0,
            theta_rout,
            u0,
            ua,
            ub,
            uc,
            vsat,
            rds0,
            abulk_cv: 1.0 + (p.clc / leff_cv).max(0.0).powf(p.cle),
            cgso,
            cgdo,
            cgbo,
            xpart: card.fixed("xpart"),
            rd: rsh * g.nrd / g.m,
            rs: rsh * g.nrs / g.m,
            drain,
            source,
            nj,
            ijth: ijth * g.m,
            noise: noise::Parameters::new(card),
            mult: g.m,
            p,
        };
        // Whatever combination slipped through must at least evaluate.
        for (vgs, vds) in [(0.0, 0.0), (1.0, 1.0)] {
            if !device.point([vgs, vds, 0.0]).is_finite() {
                return Err("the BSIM3 parameters do not give finite currents and charges".into());
            }
        }
        Ok(device)
    }
}

fn check(v: f64, lo: f64, hi: f64, what: &str) -> Result<(), String> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(format!(
            "BSIM3: {what} must be in {lo:e}..={hi:e}, got {v:e}"
        ))
    }
}
