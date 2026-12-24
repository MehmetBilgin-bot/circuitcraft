//! BSIM4: the MOSFET model of UC Berkeley for processes below about
//! 0.13 µm (C. Hu, A. M. Niknejad, X. Xi, M. V. Dunga, W. Yang, J. He,
//! T. H. Morshed, D. D. Lu et al., "BSIM4v4.8 MOSFET Model: User's Manual",
//! University of California, Berkeley, 2013, and the manuals of the earlier
//! versions; W. Liu, C. Hu, "BSIM4 and MOSFET Modeling for IC Simulation",
//! World Scientific, 2011), SPICE `LEVEL=14` and `LEVEL=54`. The equations
//! are written from those publications; constants, defaults and what
//! changed between the versions were checked against ngspice, run as a
//! black box (see `tests/golden/bsim4_*`).
//!
//! * [`Bsim4Card`] is a model card as given: a channel type and the named
//!   parameters, nothing else, so it exports exactly as it came in.
//! * [`Device`] is that card evaluated for one transistor: geometry
//!   (effective sizes, fingers, stress, well proximity) and temperature,
//!   everything that does not depend on the voltages.
//! * `eval` computes the terminal currents (channel, substrate, gate
//!   tunnelling, gate-induced leakage) and charges with exact derivatives,
//!   `junction` the bulk diodes, `noise` the noise densities.
//!
//! The solver sees a transistor as several elements (see
//! `Circuit::for_analysis`): the channel with its charges, the junctions,
//! and as far as the card asks for them the diffusion and gate resistances
//! and the substrate network.

mod card;
mod eval;
mod junction;
mod noise;
#[cfg(test)]
mod tests;

pub use card::{Bsim4Card, Bsim4Geometry, INSTANCE_PARAMS};

use crate::bsim::{EPS_SI, EXP_LIMIT, FourTerminal, KB_Q, MIN_EXP, Q};
use crate::circuit::{ZERO_CELSIUS_K, silicon_gap};
use crate::mosfet::Channel;
use card::{Sized, TABLE};
use std::f64::consts::PI;
use std::sync::Arc;

pub(crate) use junction::Junction;

/// Permittivity of vacuum as the model fixes it (F/m).
const EPS_0: f64 = 8.854_18e-12;

fn check(v: f64, lo: f64, hi: f64, what: &str) -> Result<(), String> {
    TABLE.check(v, lo, hi, what)
}

/// `½/(cosh x − 1)`, the short-channel function of the threshold voltage,
/// bounded for large and small `x`.
fn short_channel(x: f64) -> f64 {
    if x < EXP_LIMIT {
        let e = x.exp();
        e / ((e - 1.0) * (e - 1.0) + 2.0 * e * MIN_EXP)
    } else {
        1.0 / (crate::bsim::MAX_EXP - 2.0)
    }
}

/// Coefficients of one tunnelling path through the gate oxide:
/// `scale · … · exp(−slope·(a − b·V)(1 + c·V))`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tunnel {
    /// `A · area · (TOXREF/TOXE)^NTOX/TOXE²` (A/V²).
    pub scale: f64,
    /// `B · TOXE`.
    pub slope: f64,
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

/// Bias-dependent resistances outside the channel (`RDSMOD=1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AccessResistance {
    /// Fixed part: diffusion squares (Ω).
    pub fixed: f64,
    /// Lowest and bias-dependent part of the lightly doped diffusion (Ω).
    pub min: f64,
    pub ldd: f64,
}

/// Which elements a transistor consists of, for the solver. All values are
/// for all fingers and parallel transistors together.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Network {
    /// Diffusion resistances (Ω), 0 for none.
    pub rd: f64,
    pub rs: f64,
    /// Gate electrode resistance (Ω), 0 for none.
    pub rg: f64,
    /// Bias-dependent access resistances of drain and source.
    pub access: Option<(Arc<Access>, Arc<Access>)>,
    /// Substrate resistances (Ω): bulk contact to the body below the
    /// channel, that body to the drain and source junctions, and bulk
    /// contact to those junctions.
    pub body: Option<[f64; 5]>,
    pub drain: Arc<Junction>,
    pub source: Arc<Junction>,
}

/// A drain or source access resistance as an element of its own between the
/// terminal and the internal node.
#[derive(Debug, Clone, PartialEq)]
pub struct Access {
    pub(crate) channel: Channel,
    pub(crate) resistance: AccessResistance,
    prwg: f64,
    prwb: f64,
    vfbsd: f64,
}

/// A card evaluated for one transistor at one temperature. Currents and
/// charges are per finger where not stated otherwise; `fingers` is the
/// number of fingers of all parallel transistors.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub(crate) channel: Channel,
    pub(crate) p: Sized,
    pub(crate) version: f64,
    pub(crate) mobmod: u8,
    pub(crate) capmod: u8,
    pub(crate) igcmod: u8,
    pub(crate) gidlmod: u8,
    pub(crate) cvchargemod: u8,
    pub(crate) external_rds: bool,
    pub(crate) fingers: f64,
    pub(crate) vtm: f64,
    /// Thermal voltage of the drain-induced threshold shift: at nominal
    /// temperature from `TEMPMOD=2` on.
    pub(crate) vtm_dits: f64,
    /// Temperature over nominal temperature, minus 1.
    pub(crate) t_rise: f64,
    pub(crate) toxe: f64,
    pub(crate) toxp: f64,
    pub(crate) coxe: f64,
    pub(crate) coxp: f64,
    pub(crate) leff: f64,
    pub(crate) weff: f64,
    pub(crate) leff_cv: f64,
    pub(crate) weff_cv: f64,
    /// Width of the diffusions along the gate.
    pub(crate) weff_cj: f64,
    pub(crate) phi: f64,
    pub(crate) sqrt_phi: f64,
    pub(crate) vbi: f64,
    pub(crate) vfbsd: f64,
    pub(crate) xdep0: f64,
    pub(crate) cdep0: f64,
    /// `√(εsi·TOXE/εox)`: depletion width to characteristic length.
    pub(crate) factor1: f64,
    pub(crate) litl: f64,
    pub(crate) ldeb: f64,
    pub(crate) acde: f64,
    pub(crate) vbsc: f64,
    pub(crate) vfb: f64,
    pub(crate) vfbzb: f64,
    /// Threshold voltage parameter with stress, well and mismatch shifts,
    /// n-channel sign.
    pub(crate) vth0: f64,
    pub(crate) k1: f64,
    pub(crate) k1ox: f64,
    pub(crate) k2ox: f64,
    pub(crate) eta0: f64,
    pub(crate) theta_dibl: f64,
    pub(crate) theta_rout: f64,
    pub(crate) lpe_vb: f64,
    /// `m*` and the offset voltage of the overdrive, for the current and
    /// for the charges.
    pub(crate) mstar: f64,
    pub(crate) voff: f64,
    pub(crate) mstar_cv: f64,
    pub(crate) voff_cv: f64,
    pub(crate) nfactor: f64,
    /// Overdrive at the threshold without bias (`MOBMOD=3`).
    pub(crate) u0: f64,
    pub(crate) ua: f64,
    pub(crate) ub: f64,
    pub(crate) uc: f64,
    pub(crate) ud: f64,
    pub(crate) vsat: f64,
    /// Series resistance inside the channel equation (Ω per finger):
    /// lowest and bias-dependent part.
    pub(crate) rds_min: f64,
    pub(crate) rds0: f64,
    pub(crate) abulk_cv: f64,
    pub(crate) pditsl: f64,
    /// Ballistic limit of the velocity at the source end, 0 for none.
    pub(crate) v_ballistic: f64,
    pub(crate) ados: f64,
    pub(crate) bdos: f64,
    /// Overlap capacitances of one finger (F).
    pub(crate) cgso: f64,
    pub(crate) cgdo: f64,
    pub(crate) cgbo: f64,
    pub(crate) xpart: f64,
    /// Tunnelling: gate to channel, source and drain overlap, bulk in
    /// accumulation and inversion.
    pub(crate) gate_channel: Tunnel,
    pub(crate) gate_source: Tunnel,
    pub(crate) gate_drain: Tunnel,
    pub(crate) gate_bulk: Option<(Tunnel, Tunnel)>,
    /// `PIGCD` where the card states it.
    pub(crate) pigcd: Option<f64>,
    pub(crate) noise: noise::Parameters,
    pub(crate) network: Network,
}

impl Device {
    /// Evaluates `card` for a transistor of geometry `g` at `temp_c`, with
    /// `tnom_c` as nominal temperature unless the card has its own.
    pub fn new(
        card: &Bsim4Card,
        g: &Bsim4Geometry,
        temp_c: f64,
        tnom_c: f64,
    ) -> Result<Device, String> {
        g.validate()?;
        let sign = card.channel.sign();
        let n_channel = card.channel == Channel::N;
        let version = card.version();
        let has = |name: &str| card.stated(name).is_some();

        // Oxide: the electrical thickness, and the physical one for the
        // charge layer.
        let dtox = card.fixed("dtox");
        let toxe = match (card.given("toxe"), card.given("toxp")) {
            (None, Some(toxp)) => toxp + dtox,
            _ => card.fixed("toxe"),
        };
        let toxp = card.or("toxp", toxe - dtox);
        let toxm = card.or("toxm", toxe);
        for (v, what) in [(toxe, "TOXE"), (toxp, "TOXP"), (toxm, "TOXM")] {
            check(v, 1e-10, 1e-6, &format!("oxide thickness {what} (m)"))?;
        }
        let epsrox = card.fixed("epsrox");
        check(epsrox, 1.0, 100.0, "dielectric constant EPSROX")?;
        let eps_ox = epsrox * EPS_0;
        let (coxe, coxp) = (eps_ox / toxe, eps_ox / toxp);

        let tnom_c = card.or("tnom", tnom_c);
        check(tnom_c, -200.0, 500.0, "nominal temperature TNOM (°C)")?;
        let (t, t0) = (temp_c + ZERO_CELSIUS_K, tnom_c + ZERO_CELSIUS_K);
        let (vtm, vtm0) = (KB_Q * t, KB_Q * t0);
        let ratio = t / t0;
        let (t_rise, dt) = (ratio - 1.0, t - t0);

        // Effective sizes of one finger.
        let (l, w) = (g.l + card.fixed("xl"), g.w / g.nf + card.fixed("xw"));
        if !(l > 0.0 && w > 0.0) {
            return Err("XL or XW leaves no channel".into());
        }
        let shrink = |a: f64, b: f64, c: f64, na: &str, nb: &str| {
            let (x, y) = (l.powf(card.fixed(na)), w.powf(card.fixed(nb)));
            a / x + b / y + c / (x * y)
        };
        let [ll, lw, lwl] = ["ll", "lw", "lwl"].map(|n| card.fixed(n));
        let [wl, ww, wwl] = ["wl", "ww", "wwl"].map(|n| card.fixed(n));
        let [llc, lwc, lwlc] =
            [("llc", ll), ("lwc", lw), ("lwlc", lwl)].map(|(n, d)| card.or(n, d));
        let [wlc, wwc, wwlc] =
            [("wlc", wl), ("wwc", ww), ("wwlc", wwl)].map(|(n, d)| card.or(n, d));
        let (lint, wint) = (card.fixed("lint"), card.fixed("wint"));
        let dwc = card.or("dwc", wint);
        let narrower = shrink(wlc, wwc, wwlc, "wln", "wwn");
        let leff = l - 2.0 * (lint + shrink(ll, lw, lwl, "lln", "lwn"));
        let weff = w - 2.0 * (wint + shrink(wl, ww, wwl, "wln", "wwn"));
        let leff_cv = l - 2.0 * (card.or("dlc", lint) + shrink(llc, lwc, lwlc, "lln", "lwn"));
        let weff_cv = w - 2.0 * (dwc + narrower);
        let weff_cj = w - 2.0 * (card.or("dwj", dwc) + narrower);
        for (v, what) in [
            (leff, "effective channel length"),
            (weff, "effective channel width"),
            (leff_cv, "effective channel length for the capacitances"),
            (weff_cv, "effective channel width for the capacitances"),
            (weff_cj, "effective width of the junctions"),
        ] {
            if !(v.is_finite() && v >= 1e-9) {
                return Err(format!(
                    "{what} {v:e} m is not positive (check LINT/WINT/DWJ and L/W/NF)"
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
        let tempmod = card.selector("tempmod");
        let base = |name: &str, default: f64| -> f64 {
            let by_channel = |n: f64, p: f64| if n_channel { n } else { p };
            let default = match name {
                "vth0" => sign * default,
                "u0" => by_channel(default, 0.025),
                "eu" | "ucs" => by_channel(default, 1.0),
                "ua" if mobmod == 2 => 1e-15,
                "uc" if mobmod == 1 => -0.0465,
                "uc1" if mobmod == 1 => -0.056,
                "uc1" => -5.6e-11,
                "ud" if version < 4.6 => 1e14,
                "aigc" | "aigs" | "aigd" => by_channel(default, 9.80e-3),
                "bigc" | "bigs" | "bigd" => by_channel(default, 7.59e-4),
                "cigc" | "cigs" | "cigd" => by_channel(default, 0.03),
                "cf" => 2.0 * eps_ox / PI * (1.0 + 0.4e-6 / toxe).ln(),
                _ => default,
            };
            let v = card.or(name, default);
            match name {
                // Doping given per cubic metre.
                "ndep" | "nsub" if v > 1e20 => v * 1e-6,
                "ngate" | "nsd" if v > 1e23 => v * 1e-6,
                _ => v,
            }
        };
        let mut p = Sized::from(|name, default| {
            base(name, default)
                + card.dependence('l', name) * inv_l
                + card.dependence('w', name) * inv_w
                + card.dependence('p', name) * inv_p
        });

        // Threshold: surface potential, depletion and body effect.
        if !has("ndep") && has("gamma1") {
            let s = p.gamma1 * coxe;
            p.ndep = 3.012_48e22 * s * s;
        }
        check(p.ndep, 1e12, 1e21, "channel doping NDEP (cm⁻³)")?;
        check(p.nsub, 1e10, 1e22, "substrate doping NSUB (cm⁻³)")?;
        check(p.nsd, 1e10, 1e24, "diffusion doping NSD (cm⁻³)")?;
        check(p.xj, 1e-10, 1e-3, "junction depth XJ (m)")?;
        check(p.delta, 1e-6, 10.0, "smoothing DELTA (V)")?;
        check(p.w0 + weff, 1e-10, 10.0, "W0 plus the effective width (m)")?;
        check(p.b1 + weff, 1e-10, 10.0, "B1 plus the effective width (m)")?;
        check(p.a2, 0.01, 1.0, "saturation parameter A2")?;
        check(1.0 + p.lpe0 / leff, 0.0, 1e6, "1 + LPE0/Leff")?;
        check(1.0 + p.lpeb / leff, 0.0, 1e6, "1 + LPEB/Leff")?;
        check(p.noff, 0.1, 100.0, "NOFF")?;
        check(p.moin, 1e-3, 1e6, "MOIN")?;
        check(p.acde, 0.0, 1e6, "ACDE")?;
        check(p.ckappas, 1e-6, 1e6, "CKAPPAS (V)")?;
        check(p.ckappad, 1e-6, 1e6, "CKAPPAD (V)")?;
        check(p.nfactor, -10.0, 1e3, "NFACTOR")?;
        check(p.poxedge, 1e-3, 1e3, "POXEDGE")?;
        check(p.lp, 1e-12, 1.0, "LP (m)")?;
        let eg0 = silicon_gap(t0);
        let ni = 1.45e10 * (t0 / 300.15).powf(1.5) * (21.556_598_1 - eg0 / (2.0 * vtm0)).exp();
        let phi = vtm0 * (p.ndep / ni).ln() + p.phin + 0.4;
        check(phi, 0.05, 3.0, "surface potential PHI (V)")?;
        let sqrt_phi = phi.sqrt();
        let n_m3 = p.ndep * 1e6;
        let xdep0 = (2.0 * EPS_SI * phi / (Q * n_m3)).sqrt();
        let litl = (3.0 * 3.9 / epsrox * p.xj * toxe).sqrt();
        let vbi = vtm0 * (p.nsd * p.ndep / (ni * ni)).ln();
        let vfbsd = if p.ngate > 0.0 {
            vtm0 * (p.ngate / p.nsd).ln()
        } else {
            0.0
        };
        let cdep0 = (Q * EPS_SI * n_m3 / 2.0 / phi).sqrt();
        let ldeb = (EPS_SI * vtm0 / (Q * n_m3)).sqrt() / 3.0;
        let acde = p.acde * (p.ndep / 2e16).powf(-0.25);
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
                phi - 7.7348e-4 * p.ndep * p.xt * p.xt
            };
            let (vbx, vbm) = (-vbx.abs(), -p.vbm.abs());
            let gamma = |given: &str, v: f64, n: f64| {
                if has(given) {
                    v
                } else {
                    5.753e-12 * n.sqrt() / coxe
                }
            };
            let g1 = gamma("gamma1", p.gamma1, p.ndep);
            let g2 = gamma("gamma2", p.gamma2, p.nsub);
            let num = (g1 - g2) * ((phi - vbx).sqrt() - sqrt_phi);
            let den = 2.0 * ((phi * (phi - vbm)).sqrt() - phi) + vbm;
            p.k2 = num / den;
            p.k1 = g2 - 2.0 * p.k2 * (phi - vbm).sqrt();
        }
        let (vth0_plain, vfb) = if has("vth0") {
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

        // Shifts by the stress of the isolation and by the well edge.
        let stress = Stress::new(card, g, (l, w), t_rise);
        let well = if card.selector("wpemod") == 1 {
            well_integral(card, g, w)
        } else {
            0.0
        };
        // `DELVTO` moves the flat band along with the threshold.
        let delvto = sign * g.delvto;
        let (vth0, vfb) = (
            vth0_plain + delvto + sign * (stress.vth0 + p.kvth0we * well),
            vfb + delvto,
        );
        let k2 = p.k2 + stress.k2 + p.k2we * well;
        let eta0 = p.eta0 + stress.eta0 + p.teta0 * t_rise;

        let vbsc = if k2 < 0.0 {
            let s = 0.5 * p.k1 / k2;
            (0.9 * (phi - s * s)).clamp(-30.0, -3.0)
        } else {
            -30.0
        }
        .min(-p.vbm.abs());
        let (k1ox, k2ox) = (p.k1 * toxe / toxm, k2 * toxe / toxm);

        // Temperature.
        // `TEMPMOD` 0: linear in T/Tnom; 1 and 2: relative, per kelvin; 3:
        // powers of T/Tnom for the mobility.
        let relative = tempmod > 0;
        let mobility = |v: f64, slope: f64| match tempmod {
            0 => v + slope * t_rise,
            3 => v * ratio.powf(slope),
            _ => v * (1.0 + slope * dt),
        };
        let (ua, ub, uc, ud) = (
            mobility(p.ua, p.ua1),
            mobility(p.ub, p.ub1),
            mobility(p.uc, p.uc1),
            mobility(p.ud, p.ud1),
        );
        if p.u0 > 1.0 {
            // Given in cm²/V·s.
            p.u0 *= 1e-4;
        }
        let u0 = p.u0
            * ratio.powf(p.ute)
            * (1.0 - p.up * (-leff / p.lp).exp())
            * g.mulu0
            * stress.mobility
            * (1.0 + p.ku0we * well);
        let (vsat, r_heat) = if relative {
            (p.vsat * (1.0 - p.at * dt), 1.0 + p.prt * dt)
        } else {
            (p.vsat - p.at * t_rise, 1.0)
        };
        let vsat = vsat * stress.vsat;
        check(u0, 1e-9, 10.0, "mobility U0 (m²/V·s) at this temperature")?;
        check(vsat, 1e2, 1e9, "saturation velocity VSAT (m/s)")?;
        let per_width = (weff_cj * 1e6).powf(p.wr);
        let resistance = |r: f64, min: &str| {
            let (r, min) = if relative {
                (r * r_heat, card.fixed(min) * r_heat)
            } else {
                (r + p.prt * t_rise, card.fixed(min) + p.prt * t_rise)
            };
            (min.max(0.0) / per_width, r.max(0.0) / per_width)
        };
        let external_rds = card.selector("rdsmod") == 1;
        let (rds_min, rds0) = if external_rds {
            (0.0, 0.0)
        } else {
            resistance(p.rdsw, "rdswmin")
        };

        // Drain-induced barrier lowering and output resistance.
        let factor1 = (EPS_SI / eps_ox * toxe).sqrt();
        let lt0 = factor1 * xdep0.sqrt();
        let theta_dibl = short_channel(p.dsub * leff / lt0);
        let theta_rout = p.pdiblc1 * short_channel(p.drout * leff / lt0) + p.pdiblc2;

        // Zero-bias flat-band voltage of the capacitance models.
        let barrier = vbi - phi;
        let narrow = p.dvt0w * short_channel(p.dvt1w * weff * leff / lt0) * barrier;
        let short = p.dvt0 * short_channel(p.dvt1 * leff / lt0) * barrier;
        let lateral = k1ox * ((1.0 + p.lpe0 / leff).sqrt() - 1.0) * sqrt_phi
            + (p.kt1 + p.kt1l / leff) * t_rise;
        let vfbzb = vth0 - narrow - short + p.k3 * toxe * phi / (weff + p.w0) + lateral
            - phi
            - p.k1 * sqrt_phi;

        // Overdrive smoothing.
        let mstar = |minv: f64| 0.5 + minv.atan() / PI;
        let voff = p.voff * (1.0 + p.tvoff * dt) + card.fixed("voffl") / leff;
        let voff_cv = p.voffcv * (1.0 + p.tvoffcv * dt) + card.fixed("voffcvl") / leff;

        // Overlap capacitances: given, from DLC, or 0.6·XJ·Cox.
        let overlap = |name: &str, bias: &str| {
            card.given(name).unwrap_or_else(|| {
                match card.given("dlc").filter(|d| *d > 0.0) {
                    Some(d) => d * coxe - card.or(bias, 0.0),
                    None => 0.6 * base("xj", 1.5e-7) * coxe,
                }
                .max(0.0)
            })
        };
        let cgso = (overlap("cgso", "cgsl") + p.cf) * weff_cv;
        let cgdo = (overlap("cgdo", "cgdl") + p.cf) * weff_cv;
        let cgbo = card.given("cgbo").unwrap_or(2.0 * dwc * coxe) * leff_cv;
        for (v, what) in [(cgso, "CGSO"), (cgdo, "CGDO"), (cgbo, "CGBO")] {
            check(v, 0.0, 1.0, &format!("overlap capacitance {what} (F)"))?;
        }

        // Tunnelling through the oxide.
        let toxref = card.fixed("toxref");
        check(toxref, 1e-10, 1e-6, "oxide thickness TOXREF (m)")?;
        let (amplitude, slope) = if n_channel {
            (4.972_32e-7, 7.456_69e11)
        } else {
            (3.425_37e-7, 1.166_45e12)
        };
        let thin = |tox: f64| (p.ntox * (toxref / tox).ln()).exp() / (tox * tox);
        let edge = toxe * p.poxedge;
        let tunnel = |a: f64, area: f64, slope: f64, tox: f64, [x, y, z]: [f64; 3]| Tunnel {
            scale: a * area * thin(tox),
            slope: slope * tox,
            a: x,
            b: y,
            c: z,
        };
        let channel_area = weff * leff;
        let dlcig = |name: &str| weff * card.or(name, 0.0);
        let gate_channel = tunnel(
            amplitude,
            channel_area,
            slope,
            toxe,
            [p.aigc, p.bigc, p.cigc],
        );
        let gate_source = tunnel(
            amplitude,
            dlcig("dlcig"),
            slope,
            edge,
            [p.aigs, p.bigs, p.cigs],
        );
        let gate_drain = tunnel(
            amplitude,
            dlcig("dlcigd"),
            slope,
            edge,
            [p.aigd, p.bigd, p.cigd],
        );
        let gate_bulk = (card.selector("igbmod") == 1).then(|| {
            (
                tunnel(
                    4.972_32e-7,
                    channel_area,
                    7.456_69e11,
                    toxe,
                    [p.aigbacc, p.bigbacc, p.cigbacc],
                ),
                tunnel(
                    3.759_56e-7,
                    channel_area,
                    9.822_22e11,
                    toxe,
                    [p.aigbinv, p.bigbinv, p.cigbinv],
                ),
            )
        });
        check(p.nigbacc, 1e-3, 1e3, "NIGBACC")?;
        check(p.nigbinv, 1e-3, 1e3, "NIGBINV")?;
        check(p.nigc, 1e-3, 1e3, "NIGC")?;

        // Injection from the source limits the current of the shortest
        // channels.
        let v_ballistic = if has("vtl") && p.vtl > 0.0 {
            let r = leff / (p.xn.max(3.0) * leff + card.fixed("lc"));
            p.vtl * (1.0 - r) / (1.0 + r)
        } else {
            0.0
        };
        let vfbsd = vfbsd + p.vfbsdoff * (1.0 + p.tvfbsdoff * dt);

        let fingers = g.nf * g.m;
        let heat = junction::Heat {
            t,
            t0,
            vtm,
            vtm0,
            weff_cj,
        };
        let [drain, source] = Junction::pair(card, g, &heat)?;
        let rsh = card.fixed("rsh");
        check(rsh, 0.0, 1e9, "sheet resistance RSH (Ω)")?;
        let (rd, rs) = (
            rsh * g.nrd.unwrap_or(0.0) / g.m,
            rsh * g.nrs.unwrap_or(0.0) / g.m,
        );
        let access = external_rds.then(|| {
            let of = |r: f64, min: &str, fixed: f64| {
                let (min, ldd) = resistance(r, min);
                Arc::new(Access {
                    channel: card.channel,
                    resistance: AccessResistance {
                        fixed,
                        min: min / fingers,
                        ldd: ldd / fingers,
                    },
                    prwg: p.prwg,
                    prwb: p.prwb,
                    vfbsd,
                })
            };
            (of(p.rdw, "rdwmin", rd), of(p.rsw, "rswmin", rs))
        });
        let rg = if card.selector("rgatemod") == 1 {
            let ngcon = card.fixed("ngcon");
            check(ngcon, 1.0, 2.0, "gate contacts NGCON")?;
            let length = g.l - card.fixed("xgl");
            check(length, 1e-9, 1.0, "gate length less XGL (m)")?;
            let r = card.fixed("rshg") * (card.fixed("xgw") + weff_cj / 3.0 / ngcon)
                / (ngcon * length * g.nf);
            check(r, 0.0, 1e12, "gate resistance (Ω)")?;
            // The model keeps a millisiemens-scale floor under it.
            r.max(1e-3) / g.m
        } else {
            0.0
        };
        let body = if card.selector("rbodymod") == 1 {
            let gbmin = card.fixed("gbmin");
            check(gbmin, 0.0, 1e3, "GBMIN (S)")?;
            let mut r = ["rbpb", "rbpd", "rbps", "rbdb", "rbsb"].map(|n| card.fixed(n));
            for r in &mut r {
                check(*r, 0.0, 1e30, "substrate resistance RBxx (Ω)")?;
                *r = 1.0 / ((if *r < 1e-3 { 1e3 } else { 1.0 / *r } + gbmin) * g.m);
            }
            Some(r)
        } else {
            None
        };

        let device = Device {
            channel: card.channel,
            version,
            mobmod,
            capmod: card.selector("capmod"),
            igcmod: card.selector("igcmod"),
            gidlmod: card.selector("gidlmod"),
            cvchargemod: card.selector("cvchargemod"),
            external_rds,
            fingers,
            vtm,
            vtm_dits: if tempmod >= 2 { vtm0 } else { vtm },
            t_rise,
            toxe,
            toxp,
            coxe,
            coxp,
            leff,
            weff,
            leff_cv,
            weff_cv,
            weff_cj,
            phi,
            sqrt_phi,
            vbi,
            vfbsd,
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
            eta0,
            theta_dibl,
            theta_rout,
            lpe_vb: (1.0 + p.lpeb / leff).sqrt(),
            mstar: mstar(p.minv),
            voff,
            mstar_cv: mstar(p.minvcv),
            voff_cv,
            nfactor: p.nfactor + p.tnfactor * t_rise,
            u0,
            ua,
            ub,
            uc,
            ud,
            vsat,
            rds_min,
            rds0,
            abulk_cv: 1.0 + (p.clc / leff_cv).max(0.0).powf(p.cle),
            pditsl: card.fixed("pditsl"),
            v_ballistic,
            ados: card.fixed("ados"),
            bdos: card.fixed("bdos"),
            cgso,
            cgdo,
            cgbo,
            xpart: card.fixed("xpart"),
            gate_channel,
            gate_source,
            gate_drain,
            gate_bulk,
            pigcd: card.stated("pigcd").map(|_| p.pigcd),
            noise: noise::Parameters::new(card, temp_c),
            network: Network {
                rd: if external_rds { 0.0 } else { rd },
                rs: if external_rds { 0.0 } else { rs },
                rg,
                access,
                body,
                drain: Arc::new(drain),
                source: Arc::new(source),
            },
            p,
        };
        // Whatever combination slipped through must at least evaluate.
        for v in [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]] {
            if !device.terminals(v).is_finite() {
                return Err("the BSIM4 parameters do not give finite currents and charges".into());
            }
        }
        Ok(device)
    }
}

/// What the stress of the trench isolation does to a transistor at
/// distances `SA` and `SB` from it (chapter "Stress effect model").
struct Stress {
    /// Factors on mobility and saturation velocity.
    mobility: f64,
    vsat: f64,
    /// Shifts of `VTH0`, `K2` and `ETA0`.
    vth0: f64,
    k2: f64,
    eta0: f64,
}

impl Stress {
    fn new(card: &Bsim4Card, g: &Bsim4Geometry, (l, w): (f64, f64), t_rise: f64) -> Stress {
        let none = Stress {
            mobility: 1.0,
            vsat: 1.0,
            vth0: 0.0,
            k2: 0.0,
            eta0: 0.0,
        };
        // Fingers without a stated distance have a contact between them.
        let spacing = if g.sd > 0.0 {
            g.sd
        } else {
            2.0 * card.fixed("dmcg")
        };
        if !(g.sa > 0.0 && g.sb > 0.0 && (g.nf == 1.0 || spacing > 0.0)) {
            return none;
        }
        // The reciprocal distance averaged over the fingers.
        let half = 0.5 * g.l;
        let inverse = |edge: f64| {
            let mut sum = 0.0;
            let mut k = 0.0;
            // At most 10⁴ fingers (see `Bsim4Geometry::validate`).
            while k < g.nf {
                sum += 1.0 / (edge + half + k * (spacing + g.l));
                k += 1.0;
            }
            sum / g.nf
        };
        let here = inverse(g.sa) + inverse(g.sb);
        let reference = 1.0 / (card.fixed("saref") + half) + 1.0 / (card.fixed("sbref") + half);
        let scaled = |[kl, kw, kp, nl, nw]: [&str; 5]| {
            let x = l.powf(card.fixed(nl));
            let y = (w + card.fixed("wlod")).max(1e-9).powf(card.fixed(nw));
            1.0 + card.fixed(kl) / x + card.fixed(kw) / y + card.fixed(kp) / (x * y)
        };
        let k_u0 = scaled(["lku0", "wku0", "pku0", "llodku0", "wlodku0"])
            * (1.0 + card.fixed("tku0") * t_rise);
        let k_vth0 = scaled(["lkvth0", "wkvth0", "pkvth0", "llodvth", "wlodvth"]);
        let rho = |inverse: f64| card.fixed("ku0") / k_u0 * inverse;
        let kvsat = card.fixed("kvsat").clamp(-1.0, 1.0);
        let shift = here - reference;
        Stress {
            mobility: (1.0 + rho(here)) / (1.0 + rho(reference)),
            vsat: (1.0 + kvsat * rho(here)) / (1.0 + kvsat * rho(reference)),
            vth0: card.fixed("kvth0") / k_vth0 * shift,
            k2: card.fixed("stk2") / k_vth0.powf(card.fixed("lodk2")) * shift,
            eta0: card.fixed("steta0") / k_vth0.powf(card.fixed("lodeta0")) * shift,
        }
    }
}

/// The dose of dopants scattered from the edge of the well at distance
/// `SC`, `SCA + WEB·SCB + WEC·SCC` (chapter "Well proximity effect model").
fn well_integral(card: &Bsim4Card, g: &Bsim4Geometry, w: f64) -> f64 {
    let (mut a, mut b, mut c) = (g.sca, g.scb, g.scc);
    let reference = card.fixed("scref");
    if a == 0.0 && b == 0.0 && c == 0.0 && g.sc > 0.0 && reference > 0.0 {
        let (near, far) = (g.sc, g.sc + w);
        a = reference * reference / w * (1.0 / near - 1.0 / far);
        // Integral of `x/ref · exp(−k·x/ref)` over the width.
        let decay = |k: f64| {
            let at = |x: f64| (x / k + reference / (k * k)) * (-k * x / reference).exp();
            (at(near) - at(far)) / w
        };
        b = decay(10.0);
        c = decay(20.0);
    }
    a + card.fixed("web") * b + card.fixed("wec") * c
}
