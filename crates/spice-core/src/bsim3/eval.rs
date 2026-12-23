//! BSIM3v3 at a bias point: channel current, substrate current and the
//! terminal charges, written once in terms of [`Dual`] numbers so that the
//! conductances and capacitances are their exact derivatives.
//!
//! Names follow the BSIM3v3 manual (appendix B, the equation list). The
//! model joins its regions with smooth functions; where the manual bounds a
//! factor such as `1 + x` from below ("the function goes over to a
//! rational form"), [`floor_factor`] and its kin do the same.

use super::{Device, EPS_SI, EXP_LIMIT, MAX_EXP, MIN_EXP, Q};
use crate::dual::Dual;

/// Currents and charges of one BSIM3 device (all parallel transistors)
/// in the n-channel frame, with derivatives with respect to `(vgs, vds,
/// vbs)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    /// Channel current, drain to source (A).
    pub ids: Dual,
    /// Impact-ionisation current from the drain and from the source into
    /// the bulk (one of them is zero, by the direction of `vds`).
    pub idb: Dual,
    pub isb: Dual,
    /// Charges on the gate, bulk and drain terminals (C), overlaps
    /// included; the source holds what makes the sum zero.
    pub qg: Dual,
    pub qb: Dual,
    pub qd: Dual,
}

impl Point {
    pub(crate) fn is_finite(&self) -> bool {
        [self.ids, self.idb, self.isb, self.qg, self.qb, self.qd]
            .iter()
            .all(|x| x.v.is_finite() && x.d.iter().all(|d| d.is_finite()))
    }
}

/// The quantities of the drain current the noise model also needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Channel {
    pub ids: Dual,
    pub isub: Dual,
    pub vth: Dual,
    pub n: Dual,
    pub vgsteff: Dual,
    pub weff: Dual,
    pub rds: Dual,
    pub abulk: Dual,
    pub ueff: Dual,
    pub esat: Dual,
    pub vdseff: Dual,
    /// Overdrive before smoothing, `Vgs,eff − Vth`.
    vgst: Dual,
    vgs_eff: Dual,
    vbs: Dual,
    vbseff: Dual,
    phis: Dual,
    sqrt_phis: Dual,
    abulk0: Dual,
}

const ZERO: Dual = Dual::constant(0.0);

/// `exp(x)` with the exponent held within ±34.
fn exp_bounded(x: Dual) -> Dual {
    if x.v > EXP_LIMIT {
        Dual::constant(MAX_EXP)
    } else if x.v < -EXP_LIMIT {
        Dual::constant(MIN_EXP)
    } else {
        x.exp()
    }
}

/// `exp(x)·(1 + 2·exp(x))` for the short-channel sums.
fn short_channel(x: Dual) -> Dual {
    let e = exp_bounded(x);
    e * (e * 2.0 + 1.0)
}

/// `1 + x`, going over to `(1 + 3x)/(3 + 8x)` below `x = −0.5` (it stays
/// positive).
fn floor_half(x: Dual) -> Dual {
    if x.v >= -0.5 {
        x + 1.0
    } else {
        (x * 3.0 + 1.0) / (x * 8.0 + 3.0)
    }
}

/// `1 + x`, going over to `(0.8 + x)/(17 + 20x)` below `x = −0.9`.
fn floor_factor(x: Dual) -> Dual {
    if x.v >= -0.9 {
        x + 1.0
    } else {
        (x + 0.8) / (x * 20.0 + 17.0)
    }
}

/// `1/(1 + x)`, bounded the same way.
fn recip_factor(x: Dual) -> Dual {
    if x.v >= -0.9 {
        (x + 1.0).recip()
    } else {
        (x * 20.0 + 17.0) / (x + 0.8)
    }
}

/// `x` above `lo`, going over to `(2·lo − x)/(3 − 2x/lo)` below it.
fn floor_value(x: Dual, lo: f64) -> Dual {
    if x.v >= lo {
        x
    } else {
        (2.0 * lo - x) / (3.0 - x * (2.0 / lo))
    }
}

/// The smooth minimum of `v` (≥ 0) and `sat` (≥ 0) with smoothing `delta`,
/// `sat − ½·(u + √(u² + 4·delta·sat))` for `u = sat − v − delta`. In this
/// form it is exactly 0 at `v = 0` and loses no digits near it.
fn smooth_min(v: Dual, sat: Dual, delta: f64) -> Dual {
    let u = sat - v - delta;
    let root = (u * u + sat * (4.0 * delta)).sqrt();
    sat * v * 2.0 / (sat + v + delta + root)
}

impl Device {
    /// Currents and charges at `[vgs, vds, vbs]` (n-channel frame). With
    /// `vds < 0` drain and source swap roles.
    pub(crate) fn point(&self, v: [f64; 3]) -> Point {
        let (vgs, vds, vbs, reversed) = self.frame(v);
        let c = self.channel_at(vgs, vds, vbs);
        let [qg, qb, qd] = self.charges(&c, vds);
        let qs = -(qg + qb + qd);
        // The overlap charges belong to fixed terminals.
        let (gs, gd, gb) = (vgs, vgs - vds, vgs - vbs);
        let (cgs, cgd) = if reversed {
            (self.cgdo, self.cgso)
        } else {
            (self.cgso, self.cgdo)
        };
        let ov_s = self.overlap(gs, cgs, self.p.cgsl, self.p.cgdl, reversed);
        let ov_d = self.overlap(gd, cgd, self.p.cgdl, self.p.cgsl, reversed);
        let ov_b = gb * self.cgbo;
        let m = self.mult;
        let qg = (qg + ov_s + ov_d + ov_b) * m;
        let qb = (qb - ov_b) * m;
        let (qd, qs) = ((qd - ov_d) * m, (qs - ov_s) * m);
        let (ids, isub) = (c.ids * m, c.isub * m);
        if reversed {
            Point {
                ids: -ids,
                idb: ZERO,
                isb: isub,
                qg,
                qb,
                qd: qs,
            }
        } else {
            Point {
                ids,
                idb: isub,
                isb: ZERO,
                qg,
                qb,
                qd,
            }
        }
    }

    /// The voltages of the forward frame (`vds ≥ 0`), as functions of the
    /// real ones, and whether drain and source were swapped.
    pub(super) fn frame(&self, [vgs, vds, vbs]: [f64; 3]) -> (Dual, Dual, Dual, bool) {
        let (g, d, b) = (
            Dual::input(vgs, 0),
            Dual::input(vds, 1),
            Dual::input(vbs, 2),
        );
        if vds >= 0.0 {
            (g, d, b, false)
        } else {
            (g - d, -d, b - d, true)
        }
    }

    /// Threshold voltage, mobility, saturation voltage and drain current
    /// for `vds ≥ 0`.
    pub(super) fn channel_at(&self, vgs: Dual, vds: Dual, vbs: Dual) -> Channel {
        let p = &self.p;
        let (cox, leff, vtm) = (self.cox, self.leff, self.vtm);

        // Bulk bias, held above `vbsc` where the body effect would turn.
        let u = vbs - self.vbsc - 0.001;
        let vbseff = ((u + (u * u - 0.004 * self.vbsc).sqrt()) * 0.5 + self.vbsc).max(vbs);
        let (phis, sqrt_phis) = if vbseff.v > 0.0 {
            (
                (vbseff + self.phi).recip() * (self.phi * self.phi),
                (vbseff * 0.5 + self.phi).recip() * (self.phi * self.sqrt_phi),
            )
        } else {
            let phis = self.phi - vbseff;
            (phis, phis.sqrt())
        };
        let xdep = sqrt_phis * (self.xdep0 / self.sqrt_phi);

        // Threshold voltage.
        let barrier = self.vbi - self.phi;
        let lt = |dvt2: f64| xdep.sqrt() * self.factor1 * floor_half(vbseff * dvt2);
        let theta0 = short_channel(lt(p.dvt2).recip() * (-0.5 * p.dvt1 * leff));
        let narrow = short_channel(lt(p.dvt2w).recip() * (-0.5 * p.dvt1w * self.weff * leff));
        let lateral = self.k1ox * ((1.0 + p.nlx / leff).sqrt() - 1.0) * self.sqrt_phi;
        let heat = (vbseff * p.kt2 + (p.kt1 + p.kt1l / leff)) * self.t_rise;
        let dibl = floor_value(vbseff * p.etab + p.eta0, 1e-4) * self.theta0vb0 * vds;
        let width = (vbseff * p.k3b + p.k3) * (self.tox * self.phi / (self.weff + p.w0));
        let vth = sqrt_phis * self.k1ox + (self.vth0 - self.k1 * self.sqrt_phi + lateral)
            - vbseff * self.k2ox
            - theta0 * (p.dvt0 * barrier)
            - narrow * (p.dvt0w * barrier)
            + width
            + heat
            - dibl;

        // Subthreshold swing.
        let coupling = vbseff * p.cdscb + vds * p.cdscd + p.cdsc;
        let n = floor_half(
            (xdep.recip() * (p.nfactor * EPS_SI) + coupling * theta0 + p.cit) * (1.0 / cox),
        );

        // Depletion of a polysilicon gate.
        let onset = self.vfb + self.phi;
        let vgs_eff = if p.ngate > 1e18 && p.ngate < 1e25 && vgs.v > onset {
            let a = 1e6 * Q * EPS_SI * p.ngate / (cox * cox);
            let v = ((vgs - onset) * (2.0 / a) + 1.0).sqrt() - 1.0;
            let vpoly = v * v * (0.5 * a);
            let room = 1.12 - vpoly - 0.05;
            vgs - (1.12 - (room + (room * room + 0.224).sqrt()) * 0.5)
        } else {
            vgs
        };
        let vgst = vgs_eff - vth;

        // Effective overdrive: one function from weak to strong inversion.
        let nvt2 = n * (2.0 * vtm);
        let x = vgst / nvt2;
        let y = (2.0 * p.voff - vgst) / nvt2;
        let vgsteff = if x.v > EXP_LIMIT {
            vgst
        } else if y.v > EXP_LIMIT {
            ((vgst - p.voff) / (n * vtm)).exp() * (vtm * self.cdep0 / cox)
        } else {
            nvt2 * (x.exp() + 1.0).ln() / (n * y.exp() * (2.0 * cox / self.cdep0) + 1.0)
        };

        // Effective width and series resistance.
        let body = sqrt_phis - self.sqrt_phi;
        let weff = floor_value(
            self.weff - (vgsteff * p.dwg + body * p.dwb) * 2.0,
            2e-8,
        );
        let rds = floor_factor(vgsteff * p.prwg + body * p.prwb) * self.rds0;

        // Bulk charge.
        let t1 = sqrt_phis.recip() * (0.5 * self.k1ox);
        let reach = leff / ((xdep * p.xj).sqrt() * 2.0 + leff);
        let a0 = reach * p.a0;
        let raw0 = t1 * (a0 + p.b0 / (self.weff + p.b1)) + 1.0;
        let raw = raw0 - t1 * a0 * reach * reach * p.ags * vgsteff;
        let bulk_bias = recip_factor(vbseff * p.keta);
        let abulk0 = floor_value(raw0, 0.1) * bulk_bias;
        let abulk = floor_value(raw, 0.1) * bulk_bias;

        // Mobility.
        let field = (vgsteff + vth * 2.0) / self.tox;
        let t5 = match self.mobmod {
            2 => {
                let e = vgsteff / self.tox;
                e * (vbseff * self.uc + self.ua + e * self.ub)
            }
            3 => field * (field * self.ub + self.ua) * (vbseff * self.uc + 1.0),
            _ => field * (vbseff * self.uc + self.ua + field * self.ub),
        };
        let denominator = if t5.v >= -0.8 {
            t5 + 1.0
        } else {
            (t5 + 0.6) / (t5 * 10.0 + 7.0)
        };
        let ueff = denominator.recip() * self.u0;
        let esat = ueff.recip() * (2.0 * self.vsat);
        let esat_l = esat * leff;

        // Saturation voltage.
        let wv_rds = weff * rds * (self.vsat * cox);
        let lambda = if p.a1 == 0.0 {
            Dual::constant(p.a2)
        } else if p.a1 > 0.0 {
            let room = 1.0 - p.a2;
            let u = room - vgsteff * p.a1 - 1e-4;
            1.0 - (u + (u * u + 4e-4 * room).sqrt()) * 0.5
        } else {
            let u = vgsteff * p.a1 + p.a2 - 1e-4;
            (u + (u * u + 4e-4 * p.a2).sqrt()) * 0.5
        };
        let vg2 = vgsteff + 2.0 * vtm;
        let vdsat = if self.rds0 == 0.0 && p.a1 == 0.0 && p.a2 == 1.0 {
            esat_l * vg2 / (abulk * esat_l + vg2)
        } else {
            // The smaller root of a·v² − b·v + c = 0, without cancellation.
            let inv = lambda.recip();
            let a = abulk * (abulk * wv_rds + inv - 1.0) * 2.0;
            let b = vg2 * (inv * 2.0 - 1.0) + abulk * esat_l + vg2 * abulk * wv_rds * 3.0;
            let c = vg2 * (esat_l + vg2 * wv_rds * 2.0);
            let root = (b * b - a * c * 2.0).max(ZERO);
            let root = if root.v > 0.0 { root.sqrt() } else { ZERO };
            c * 2.0 / (b + root)
        };
        let vdseff = smooth_min(vds, vdsat, p.delta);
        let excess = vds - vdseff;

        // Early voltage: saturation, channel length modulation, DIBL.
        let huge = Dual::constant(MAX_EXP);
        let va_sat = (esat_l
            + vdsat
            + wv_rds * vgsteff * 2.0 * (1.0 - abulk * vdsat * 0.5 / vg2))
            / (lambda.recip() * 2.0 - 1.0 + wv_rds * abulk);
        let va_clm = if p.pclm > 0.0 && excess.v > 1e-10 {
            (abulk + vgsteff / esat_l) * leff / abulk * excess * (1.0 / (p.pclm * self.litl))
        } else {
            huge
        };
        let va_dibl = if self.theta_rout > 0.0 {
            let ab = abulk * vdsat;
            (vg2 - vg2 * ab / (vg2 + ab)) * (1.0 / self.theta_rout)
                * recip_factor(vbseff * p.pdiblcb)
        } else {
            huge
        };
        let gate = floor_factor(vgsteff / esat_l * p.pvag);
        let va = va_sat + gate * (va_clm * va_dibl / (va_clm + va_dibl));
        // Early voltage of the substrate current induced body effect.
        let inv_va_scbe = if p.pscbe2 > 0.0 {
            let e = if excess.v > p.pscbe1 * self.litl / EXP_LIMIT {
                (excess.recip() * (-p.pscbe1 * self.litl)).exp()
            } else {
                Dual::constant(MIN_EXP)
            };
            e * (p.pscbe2 / leff)
        } else {
            Dual::constant(1.0 / MAX_EXP)
        };

        // Drain current.
        let beta = ueff * weff * (cox / leff);
        let g = beta * vgsteff * (1.0 - abulk * vdseff * 0.5 / vg2) / (vdseff / esat_l + 1.0);
        let linear = g * vdseff / (g * rds + 1.0);
        let idsa = linear * (excess / va + 1.0);
        let ids = idsa * (excess * inv_va_scbe + 1.0);

        // Impact ionisation.
        let alpha = p.alpha0 + p.alpha1 * leff;
        let isub = if alpha <= 0.0 || p.beta0 <= 0.0 {
            ZERO
        } else {
            let e = if excess.v > p.beta0 / EXP_LIMIT {
                (excess.recip() * -p.beta0).exp()
            } else {
                Dual::constant(MIN_EXP)
            };
            e * excess * idsa * (alpha / leff)
        };

        Channel {
            ids,
            isub,
            vth,
            n,
            vgsteff,
            weff,
            rds,
            abulk,
            ueff,
            esat,
            vdseff,
            vgst,
            vgs_eff,
            vbs,
            vbseff,
            phis,
            sqrt_phis,
            abulk0,
        }
    }

    /// Charge of a gate overlap capacitance at voltage `v` across it:
    /// the constant part `c` and, for `CAPMOD` 1 to 3, the lightly doped
    /// diffusion below it (`cl` per metre).
    fn overlap(&self, v: Dual, c: f64, own: f64, other: f64, reversed: bool) -> Dual {
        let cl = self.weff_cv * if reversed { other } else { own };
        let ckappa = self.p.ckappa;
        match self.capmod {
            0 => v * c,
            1 if v.v < 0.0 => {
                let root = (1.0 - v * (4.0 / ckappa)).sqrt();
                v * c - (root - 1.0) * (0.5 * ckappa * cl)
            }
            1 => v * (c + cl),
            _ => {
                // `v` where it is negative, 0 above, smoothly.
                let u = v + 0.02;
                let low = (u - (u * u + 0.08).sqrt()) * 0.5;
                let root = (1.0 - low * (4.0 / ckappa)).sqrt();
                v * (c + cl) - (low + (root - 1.0) * (0.5 * ckappa)) * cl
            }
        }
    }

    /// Magnitude of the channel's inversion charge per transistor (C).
    pub(super) fn inversion_charge(&self, c: &Channel, vds: Dual) -> f64 {
        let [qg, qb, _] = self.charges(c, vds);
        (qg.v + qb.v).abs()
    }

    /// Intrinsic charges `[gate, bulk, drain]` per transistor.
    fn charges(&self, c: &Channel, vds: Dual) -> [Dual; 3] {
        if self.xpart < 0.0 {
            return [ZERO; 3];
        }
        let cox_wl = self.cox * self.weff_cv * self.leff_cv;
        if self.capmod == 0 {
            return self.charges_long_channel(c, vds, cox_wl);
        }
        let p = &self.p;
        // Bulk bias without the forward-bias limit of `vbseff`.
        let vb = if c.vbseff.v < 0.0 {
            c.vbseff
        } else {
            self.phi - c.phis
        };
        // Overdrive with its own swing (`NOFF`) and offset (`VOFFCV`).
        let nvt = c.n * (self.vtm * p.noff);
        let drive = c.vgst - p.voffcv;
        let x = drive / nvt;
        let vgsteff = if x.v > EXP_LIMIT {
            drive
        } else {
            nvt * (exp_bounded(x) + 1.0).ln()
        };
        let abulk = c.abulk0 * self.abulk_cv;
        let half_k1 = 0.5 * self.k1ox;
        // Flat-band voltage: fixed since version 3.2, before that the one
        // the threshold at this bias implies.
        let vfb = if self.version < 3.2 {
            c.vth - self.phi - c.sqrt_phis * self.k1ox
        } else {
            Dual::constant(self.vfbzb)
        };

        if self.capmod == 1 {
            let arg = c.vgs_eff - vb - vfb - vgsteff;
            let depletion = if arg.v <= 0.0 {
                arg * cox_wl
            } else {
                ((arg + half_k1 * half_k1).sqrt() - half_k1) * (cox_wl * self.k1ox)
            };
            // Off, the channel holds no charge a drain voltage could move.
            let vd = if vgsteff.v < 1e-15 {
                ZERO
            } else {
                vds.min(vgsteff / abulk)
            };
            return self.partition(vgsteff, abulk, vd, cox_wl, depletion);
        }

        // Accumulation and depletion with a smooth flat-band voltage.
        let v3 = vfb - c.vgs_eff + vb - 0.02;
        let offset = if vfb.v <= 0.0 { -vfb } else { vfb };
        let vfbeff = vfb - (v3 + (v3 * v3 + offset * 0.08).sqrt()) * 0.5;
        let arg = c.vgs_eff - vfbeff - vb - vgsteff;
        let depletion = if self.k1ox <= 0.0 {
            ZERO
        } else if arg.v < 0.0 {
            arg / self.k1ox
        } else {
            (arg + half_k1 * half_k1).sqrt() - half_k1
        } * self.k1ox;

        if self.capmod == 2 {
            let vdsat = vgsteff / abulk;
            let vd = smooth_min(vds, vdsat, 0.02);
            let q = (vfbeff - vfb + depletion) * cox_wl;
            return self.partition(vgsteff, abulk, vd, cox_wl, q);
        }

        // CAPMOD 3: the charge layer has a thickness of its own, in series
        // with the oxide.
        let series = |tcen: Dual| {
            let ccen = tcen.recip() * EPS_SI;
            ccen / (ccen + self.cox) * cox_wl
        };
        let field = (c.vgs_eff - vb - vfb) * (1e-8 / self.tox * self.acde);
        let tcen = exp_bounded(field) * self.ldeb;
        let link = 1e-3 * self.tox;
        let v3 = self.ldeb - tcen - link;
        let tcen = self.ldeb - (v3 + (v3 * v3 + 4.0 * link * self.ldeb).sqrt()) * 0.5;
        let q_dep = (vfbeff - vfb + depletion) * series(tcen);
        // Surface potential beyond 2·phi_B in strong inversion.
        let (den, t0) = if self.k1ox <= 0.0 {
            (0.25 * p.moin * self.vtm, 0.5 * self.sqrt_phi)
        } else {
            (
                p.moin * self.vtm * self.k1ox * self.k1ox,
                self.k1ox * self.sqrt_phi,
            )
        };
        let delta_phi = ((vgsteff + 2.0 * t0) * vgsteff / den + 1.0).ln() * self.vtm;
        let lift = (c.vth - vfb - self.phi) * 4.0;
        let field = if lift.v >= 0.0 {
            vgsteff + lift + 1e-20
        } else {
            vgsteff + 1e-20
        } / (2e8 * self.tox);
        let tcen = ((field.ln() * 0.7).exp() + 1.0).recip() * 1.9e-9;
        let cap = series(tcen);
        let drive = vgsteff - delta_phi;
        // Since version 3.3 the drive stays positive by a smooth bound.
        let drive = if self.version >= 3.3 {
            let u = drive - 0.001;
            (u + (u * u + vgsteff * 0.004).sqrt()) * 0.5
        } else {
            drive
        };
        let vdsat = drive / abulk;
        let vd = smooth_min(vds, vdsat, 0.02);
        self.partition_with(drive, abulk, vd, cap, q_dep)
    }

    fn partition(&self, vgst: Dual, a: Dual, vd: Dual, cox_wl: f64, q_dep: Dual) -> [Dual; 3] {
        self.partition_with(vgst, a, vd, Dual::constant(cox_wl), q_dep)
    }

    /// Inversion and bulk charge of a channel with overdrive `vgst`, bulk
    /// charge factor `a` and voltage `vd` (at most `vgst/a`) along it, over
    /// oxide capacitance `cap`; `q_dep` is the accumulation and depletion
    /// charge. `XPART` splits the inversion charge between drain and
    /// source: 40/60 below 0.5, 50/50 at it, 0/100 above.
    fn partition_with(&self, vgst: Dual, a: Dual, vd: Dual, cap: Dual, q_dep: Dual) -> [Dual; 3] {
        let av = a * vd;
        let mean = vgst - av * 0.5 + 1e-20;
        let tilt = vd * av / (mean * 12.0);
        let q_inv = -(cap * (vgst - av * 0.5 + a * tilt));
        let q_bulk = cap * (1.0 - a) * (vd * 0.5 - tilt);
        let q_source = if self.xpart > 0.5 {
            -(cap * (vgst * 0.5 + av * 0.25 - av * av / (mean * 24.0)))
        } else if self.xpart < 0.5 {
            let poly = vgst * (av * av * (2.0 / 3.0) + vgst * (vgst - av * (4.0 / 3.0)))
                - av * av * av * (2.0 / 15.0);
            -(cap * poly / (mean * mean * 2.0))
        } else {
            q_inv * 0.5
        };
        let gate = -(q_inv + q_bulk) + q_dep;
        [gate, q_bulk - q_dep, q_inv - q_source]
    }

    /// `CAPMOD` 0: the long-channel charges with `VFBCV` as flat band.
    fn charges_long_channel(&self, c: &Channel, vds: Dual, cox_wl: f64) -> [Dual; 3] {
        let vb = if c.vbseff.v < 0.0 {
            c.vbs
        } else {
            self.phi - c.phis
        };
        let vfb = self.p.vfbcv;
        let vth = c.sqrt_phis * self.k1ox + (vfb + self.phi);
        let vgst = c.vgs_eff - vth;
        let arg = c.vgs_eff - vb - vfb;
        if arg.v <= 0.0 {
            return [arg * cox_wl, -(arg * cox_wl), ZERO];
        }
        let half_k1 = 0.5 * self.k1ox;
        if vgst.v <= 0.0 {
            let q = ((arg + half_k1 * half_k1).sqrt() - half_k1) * (cox_wl * self.k1ox);
            return [q, -q, ZERO];
        }
        let a = c.abulk0 * self.abulk_cv;
        let vd = vds.min(vgst / a);
        // The body charge at the source end.
        let body = c.sqrt_phis * (self.k1ox * cox_wl);
        self.partition(vgst, a, vd, cox_wl, body)
    }
}
