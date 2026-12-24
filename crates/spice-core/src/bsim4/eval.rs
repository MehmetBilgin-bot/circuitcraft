//! BSIM4 at a bias point: channel current, substrate current, tunnelling
//! through the gate oxide, gate-induced leakage and the terminal charges,
//! written once in terms of [`Dual`] numbers so that the conductances and
//! capacitances are their exact derivatives.
//!
//! Names follow the BSIM4 manual. The model joins its regions with smooth
//! functions; see [`crate::bsim`] for the ones it shares with BSIM3v3.

use super::{Access, Device, Tunnel};
use crate::bsim::{
    EPS_SI, EXP_LIMIT, FourTerminal, MAX_EXP, MIN_EXP, Terminals, ZERO, exp_bounded, floor_factor,
    floor_half, floor_mobility, floor_value, overlap_charge, partition, poly_depletion,
    recip_factor, saturation_lambda, smooth_min,
};
use crate::dual::Dual;

/// The quantities of the drain current the charges, the gate currents and
/// the noise also need.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Channel {
    /// Current of one finger.
    pub ids: Dual,
    pub isub: Dual,
    pub vth: Dual,
    pub n: Dual,
    pub vgsteff: Dual,
    pub rds: Dual,
    pub abulk: Dual,
    /// `abulk` without the factor of the body bias (`KETA`); the flicker
    /// noise takes this one.
    pub abulk_plain: Dual,
    pub ueff: Dual,
    pub esat: Dual,
    pub vdseff: Dual,
    /// Effective oxide capacitance under the charge layer (F/m²).
    pub coxeff: Dual,
    /// Overdrive before smoothing, `Vgse − Vth`.
    vgst: Dual,
    vgs_eff: Dual,
    vbseff: Dual,
    sqrt_phis: Dual,
    abulk0: Dual,
}

/// Permittivity of the polysilicon gate (F/m).
const EPS_GATE: f64 = 11.7 * super::EPS_0;

/// `½/(cosh x − 1)`, bounded for large and small `x`.
fn short_channel(x: Dual) -> Dual {
    if x.v < EXP_LIMIT {
        let e = x.exp();
        let u = e - 1.0;
        e / (u * u + e * (2.0 * MIN_EXP))
    } else {
        Dual::constant(1.0 / (MAX_EXP - 2.0))
    }
}

/// `scale·ln(1 + exp(x/scale))`: `x` where it is positive, 0 below.
fn soft_plus(x: Dual, scale: f64) -> Dual {
    let u = x * (1.0 / scale);
    if u.v > EXP_LIMIT {
        x
    } else if u.v < -EXP_LIMIT {
        Dual::constant(scale * MIN_EXP.ln_1p())
    } else {
        (u.exp() + 1.0).ln() * scale
    }
}

impl Tunnel {
    /// `exp(−slope·(a − b·v)(1 + c·v))`, the tunnelling probability at
    /// oxide voltage `v`.
    fn probability(&self, v: Dual) -> Dual {
        exp_bounded((self.a - v * self.b) * (v * self.c + 1.0) * -self.slope)
    }
}

impl FourTerminal for Device {
    fn sign(&self) -> f64 {
        self.channel.sign()
    }

    /// Currents into and charges on the terminals of all fingers at
    /// `[vgs, vds, vbs]` (n-channel frame). With `vds < 0` drain and source
    /// swap roles.
    fn terminals(&self, v: [f64; 3]) -> Terminals {
        let (vgs, vds, vbs, reversed) = self.frame(v);
        let c = self.channel_at(vgs, vds, vbs);
        let [qg, qb, qd] = self.charges(&c, vds);
        let (ids, isub_d, isub_s, qd) = if reversed {
            (-c.ids, ZERO, c.isub, -(qg + qb + qd))
        } else {
            (c.ids, c.isub, ZERO, qd)
        };
        // From here on in the frame of the real terminals.
        let (g, d, b) = real_voltages(v);
        let (gd, bd) = (g - d, b - d);
        let [to_source, to_drain, to_bulk] = self.gate_paths(&c, v);
        let onset = self.vfb + self.phi;
        let behind_gate = |v| poly_depletion(v, onset, (self.p.ngate, EPS_GATE), self.coxe);
        let p = &self.p;
        let igidl = self.gate_induced_leakage(
            (d, behind_gate(g), bd),
            [
                p.agidl, p.bgidl, p.cgidl, p.egidl, p.rgidl, p.kgidl, p.fgidl,
            ],
        );
        let igisl = self.gate_induced_leakage(
            (-d, behind_gate(gd), b),
            [
                p.agisl, p.bgisl, p.cgisl, p.egisl, p.rgisl, p.kgisl, p.fgisl,
            ],
        );
        let gate = to_source + to_drain + to_bulk;
        let drain = ids + isub_d + igidl - to_drain;
        let bulk = -(isub_d + isub_s + igidl + igisl + to_bulk);

        let ov_s = self.overlap(g, self.cgso, p.cgsl, p.ckappas);
        let ov_d = self.overlap(gd, self.cgdo, p.cgdl, p.ckappad);
        let ov_b = (g - b) * self.cgbo;
        let m = self.fingers;
        Terminals {
            into: [gate * m, drain * m, bulk * m],
            charge: [
                (qg + ov_s + ov_d + ov_b) * m,
                (qd - ov_d) * m,
                (qb - ov_b) * m,
            ],
        }
    }
}

/// `(vgs, vds, vbs)` as inputs.
fn real_voltages([vgs, vds, vbs]: [f64; 3]) -> (Dual, Dual, Dual) {
    (
        Dual::input(vgs, 0),
        Dual::input(vds, 1),
        Dual::input(vbs, 2),
    )
}

impl Device {
    /// Tunnelling currents of one finger from the gate to the source,
    /// drain and bulk terminals at `v`, for the channel `c` there.
    pub(super) fn gate_paths(&self, c: &Channel, v: [f64; 3]) -> [Dual; 3] {
        let (g, d, _) = real_voltages(v);
        let [near, far, igb] = self.gate_currents(c);
        let (igcs, igcd) = if d.v < 0.0 { (far, near) } else { (near, far) };
        [
            igcs + self.edge_current(&self.gate_source, g),
            igcd + self.edge_current(&self.gate_drain, g - d),
            igb,
        ]
    }

    /// The voltages of the forward frame (`vds ≥ 0`), as functions of the
    /// real ones, and whether drain and source were swapped.
    pub(super) fn frame(&self, v: [f64; 3]) -> (Dual, Dual, Dual, bool) {
        let (g, d, b) = real_voltages(v);
        if d.v >= 0.0 {
            (g, d, b, false)
        } else {
            (g - d, -d, b - d, true)
        }
    }

    /// Smoothed overdrive from weak to strong inversion for `vgst` with
    /// subthreshold swing `n`, smoothing `mstar` and offset `voff`.
    fn overdrive(&self, vgst: Dual, n: Dual, mstar: f64, voff: f64) -> Dual {
        let nvt = n * self.vtm;
        let x = vgst * mstar / nvt;
        let top = if x.v > EXP_LIMIT {
            vgst * mstar
        } else {
            nvt * (exp_bounded(x) + 1.0).ln()
        };
        let y = exp_bounded((voff - vgst * (1.0 - mstar)) / nvt);
        top / (n * y * (self.coxe / self.cdep0) + mstar)
    }

    /// Threshold voltage, mobility, saturation voltage and drain current of
    /// one finger for `vds ≥ 0`.
    pub(super) fn channel_at(&self, vgs: Dual, vds: Dual, vbs: Dual) -> Channel {
        let p = &self.p;
        let (coxe, leff, vtm) = (self.coxe, self.leff, self.vtm);

        // Bulk bias, held above `vbsc`, where the body effect would turn,
        // and below the surface potential.
        let u = vbs - self.vbsc - 0.001;
        let low = (u + (u * u - 0.004 * self.vbsc).sqrt()) * 0.5 + self.vbsc;
        let top = 0.95 * self.phi;
        let u = top - low - 0.001;
        let vbseff = top - (u + (u * u + 0.004 * top).sqrt()) * 0.5;
        let sqrt_phis = (self.phi - vbseff).sqrt();
        let body = sqrt_phis - self.sqrt_phi;
        let xdep = sqrt_phis * (self.xdep0 / self.sqrt_phi);

        // Threshold voltage.
        let barrier = self.vbi - self.phi;
        let lt = |dvt2: f64| xdep.sqrt() * self.factor1 * floor_half(vbseff * dvt2);
        let theta0 = short_channel(lt(p.dvt2).recip() * (p.dvt1 * leff));
        let narrow = short_channel(lt(p.dvt2w).recip() * (p.dvt1w * self.weff * leff));
        let lateral = self.k1ox * ((1.0 + p.lpe0 / leff).sqrt() - 1.0) * self.sqrt_phi;
        let heat = (vbseff * p.kt2 + (p.kt1 + p.kt1l / leff)) * self.t_rise;
        let dibl = floor_value(vbseff * p.etab + self.eta0, 1e-4) * self.theta_dibl * vds;
        let width = (vbseff * p.k3b + p.k3) * (self.toxe * self.phi / (self.weff + p.w0));
        let mut vth = (sqrt_phis * self.k1ox - self.k1 * self.sqrt_phi) * self.lpe_vb
            + (self.vth0 + lateral)
            - vbseff * self.k2ox
            - theta0 * (p.dvt0 * barrier)
            - narrow * (p.dvt0w * barrier)
            + width
            + heat
            - dibl;

        // Subthreshold swing.
        let coupling = vbseff * p.cdscb + vds * p.cdscd + p.cdsc;
        let n = floor_half(
            (xdep.recip() * (self.nfactor * EPS_SI) + coupling * theta0 + p.cit) * (1.0 / coxe),
        );

        // Drain-induced threshold shift of long pocket-implanted channels.
        if p.dvtp0 > 0.0 {
            let e = exp_bounded(vds * -p.dvtp1);
            vth = vth + n * self.vtm_dits * (((e + 1.0) * p.dvtp0 + leff) * (1.0 / leff)).ln();
        }
        if p.dvtp4 != 0.0 && (p.dvtp2 != 0.0 || p.dvtp5 != 0.0) {
            let e = exp_bounded(vds * (2.0 * p.dvtp4));
            let shift = p.dvtp5 + p.dvtp2 / leff.powf(p.dvtp3);
            vth = vth - (e - 1.0) / (e + 1.0) * shift;
        }

        // Overdrive behind the depletion of a polysilicon gate.
        let vgs_eff = poly_depletion(vgs, self.vfb + self.phi, (p.ngate, EPS_GATE), coxe);
        let vgst = vgs_eff - vth;
        let vgsteff = self.overdrive(vgst, n, self.mstar, self.voff);

        // Effective width and series resistance.
        let weff = floor_value(self.weff - (vgsteff * p.dwg + body * p.dwb) * 2.0, 2e-8);
        let rds = if self.external_rds {
            ZERO
        } else {
            let x = (vgsteff * p.prwg + 1.0).recip() + body * p.prwb;
            (x + (x * x + 0.01).sqrt()) * (0.5 * self.rds0) + self.rds_min
        };

        // Bulk charge.
        let t1 = sqrt_phis.recip() * (0.5 * self.k1ox * self.lpe_vb)
            + (self.k2ox - p.k3b * self.toxe * self.phi / (self.weff + p.w0));
        let reach = leff / ((xdep * p.xj).sqrt() * 2.0 + leff);
        let a0 = reach * p.a0;
        let raw0 = t1 * (a0 + p.b0 / (self.weff + p.b1)) + 1.0;
        let raw = raw0 - t1 * a0 * reach * reach * p.ags * vgsteff;
        let bulk_bias = recip_factor(vbseff * p.keta);
        let abulk0 = floor_value(raw0, 0.1) * bulk_bias;
        let abulk_plain = floor_value(raw, 0.1);
        let abulk = abulk_plain * bulk_bias;

        let ueff = floor_mobility(self.mobility_loss(vgsteff, vth, vbseff)).recip() * self.u0;
        let esat = ueff.recip() * (2.0 * self.vsat);
        let esat_l = esat * leff;

        // Saturation voltage.
        let wv_rds = weff * rds * (self.vsat * coxe);
        let lambda = saturation_lambda(p.a1, p.a2, vgsteff);
        let vg2 = vgsteff + 2.0 * vtm;
        let vdsat = if rds.v == 0.0 && p.a1 == 0.0 && p.a2 == 1.0 {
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

        // Velocity overshoot raises the critical field in saturation.
        let esat_l = if p.lambda > 0.0 {
            let field = excess / (esat * self.litl) + 1.0;
            let square = field * field;
            let gain = (square - 1.0) / (square + 1.0) * p.lambda / (ueff * leff);
            esat_l * (gain + 1.0)
        } else {
            esat_l
        };

        // Early voltage at the onset of saturation.
        let va_sat = (esat_l + vdsat + wv_rds * vgsteff * 2.0 * (1.0 - abulk * vdsat * 0.5 / vg2))
            / (lambda.recip() * 2.0 - 1.0 + wv_rds * abulk);

        // The charge layer lies below the surface: a thinner layer as the
        // field grows.
        let reach_in = (4.0 * (self.vth0 - self.vfb - self.phi)).max(0.0);
        let field = (vgsteff + reach_in) * (1.0 / (2e8 * self.toxp));
        let depth = (field.powf(0.7 * self.bdos) + 1.0).recip() * (1.9e-9 * self.ados);
        let c_layer = depth.recip() * EPS_SI;
        let coxeff = c_layer * self.coxp / (c_layer + self.coxp);

        // Linear and saturated current without output conductance.
        let beta = ueff * coxeff * weff * (1.0 / leff);
        let g = beta * vgsteff * (1.0 - abulk * vdseff * 0.5 / vg2) / (vdseff / esat_l + 1.0);
        let linear = g / (g * rds + 1.0);

        // Output conductance: pocket implants, channel length modulation,
        // barrier lowering, drain-induced threshold shift and the substrate
        // current induced body effect.
        let pocket = if p.fprout > 0.0 {
            (vg2.recip() * (p.fprout * leff.sqrt()) + 1.0).recip()
        } else {
            Dual::constant(1.0)
        };
        let gate = floor_factor(vgsteff / esat_l * p.pvag);
        let clm = if p.pclm > MIN_EXP && excess.v > 1e-10 {
            let c = pocket
                * gate
                * (rds * linear + 1.0)
                * (vdsat / esat_l + 1.0)
                * leff
                * (1.0 / (p.pclm * self.litl));
            (excess * c / va_sat + 1.0).ln() / c
        } else {
            ZERO
        };
        let by_dibl = if self.theta_rout > MIN_EXP {
            let ab = abulk * vdsat;
            let va = (vg2 - vg2 * ab / (vg2 + ab))
                * (1.0 / self.theta_rout)
                * recip_factor(vbseff * p.pdiblcb)
                * gate;
            excess / va
        } else {
            ZERO
        };
        let by_dits = if p.pdits > MIN_EXP {
            let va = (exp_bounded(vds * p.pditsd) * (1.0 + self.pditsl * leff) + 1.0)
                * pocket
                * (1.0 / p.pdits);
            excess / va
        } else {
            ZERO
        };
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
        let idsa = linear * vdseff * (by_dibl + 1.0) * (by_dits + 1.0) * (clm + 1.0);
        let mut ids = idsa * (excess * inv_va_scbe + 1.0);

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

        // The source can inject carriers no faster than ballistically.
        if self.v_ballistic > 0.0 && ids.v > 0.0 && vgsteff.v > 0.0 {
            let velocity = ids / (coxeff * weff * vgsteff);
            let x = velocity * (1.0 / self.v_ballistic);
            // The sixth power, bounded like the exponentials.
            let sixth = exp_bounded(x.ln() * 6.0);
            ids = ids / (sixth + 1.0).powf(1.0 / 6.0);
        }

        Channel {
            ids,
            isub,
            vth,
            n,
            vgsteff,
            rds,
            abulk,
            abulk_plain,
            ueff,
            esat,
            vdseff,
            coxeff,
            vgst,
            vgs_eff,
            vbseff,
            sqrt_phis,
            abulk0,
        }
    }

    /// The field-dependent part of the mobility's denominator (`MOBMOD`).
    fn mobility_loss(&self, vgsteff: Dual, vth: Dual, vbseff: Dual) -> Dual {
        // Coulomb scattering, screened as the channel fills.
        let screened = if self.version >= 4.6 {
            (vth * vth + 1e-4).sqrt()
        } else {
            vth
        };
        let share = vth * self.toxe / (vgsteff + screened * 2.0);
        let coulomb = share * share * self.ud;
        let field = (vgsteff + vth * 2.0) * (1.0 / self.toxe);
        let surface = match self.mobmod {
            1 => field * (field * self.ub + self.ua) * (vbseff * self.uc + 1.0),
            2 => {
                let c0 = if self.channel == crate::mosfet::Channel::N {
                    2.0
                } else {
                    2.5
                };
                let offset = (c0 * (self.vth0 - self.vfb - self.phi)).max(0.0);
                let field = (vgsteff + offset) * (1.0 / self.toxe);
                field.powf(self.p.eu) * (vbseff * self.uc + self.ua)
            }
            _ => field * (vbseff * self.uc + self.ua + field * self.ub),
        };
        surface + coulomb
    }

    /// Charge of a gate overlap capacitance at voltage `v` across it: the
    /// constant part `c` and, except for `CAPMOD=0`, the lightly doped
    /// diffusion below it (`cl` per metre).
    fn overlap(&self, v: Dual, c: f64, cl: f64, ckappa: f64) -> Dual {
        if self.capmod == 0 {
            v * c
        } else {
            overlap_charge(v, c, cl * self.weff_cv, ckappa)
        }
    }

    /// Smooth flat-band voltage and depletion voltage across the oxide.
    fn oxide_voltages(&self, c: &Channel, vgsteff: Dual) -> (Dual, Dual) {
        let vfb = self.vfbzb;
        let v3 = vfb - c.vgs_eff + c.vbseff - 0.02;
        let vfbeff = vfb - (v3 + (v3 * v3 + vfb.abs() * 0.08).sqrt()) * 0.5;
        let arg = c.vgs_eff - vfbeff - c.vbseff - vgsteff;
        let half_k1 = 0.5 * self.k1ox;
        let depletion = if self.k1ox <= 0.0 {
            ZERO
        } else if arg.v < 0.0 {
            arg
        } else {
            ((arg + half_k1 * half_k1).sqrt() - half_k1) * self.k1ox
        };
        (vfbeff, depletion)
    }

    /// Tunnelling currents of one finger from the gate to the source and
    /// drain ends of the channel and to the bulk.
    fn gate_currents(&self, c: &Channel) -> [Dual; 3] {
        if self.igcmod == 0 && self.gate_bulk.is_none() {
            return [ZERO; 3];
        }
        let p = &self.p;
        let (vfbeff, depletion) = self.oxide_voltages(c, c.vgsteff);
        let v_accumulated = (self.vfbzb - vfbeff).max(ZERO);
        let v_depleted = depletion + c.vgsteff;

        let igb = self
            .gate_bulk
            .as_ref()
            .map_or(ZERO, |(accumulation, inversion)| {
                let vgb = c.vgs_eff - c.vbseff;
                let supply = soft_plus(self.vfbzb - vgb, p.nigbacc * self.vtm);
                let acc =
                    vgb * supply * accumulation.probability(v_accumulated) * accumulation.scale;
                let supply = soft_plus(v_depleted - p.eigbinv, p.nigbinv * self.vtm);
                let inv = vgb * supply * inversion.probability(v_depleted) * inversion.scale;
                acc + inv
            });
        if self.igcmod == 0 {
            return [ZERO, ZERO, igb];
        }

        let vth = if self.igcmod == 1 {
            Dual::constant(self.vth0)
        } else {
            c.vth
        };
        let supply = soft_plus(c.vgs_eff - vth, p.nigc * self.vtm);
        let t = &self.gate_channel;
        let igc = c.vgs_eff * supply * t.probability(v_depleted) * t.scale;
        // How the current divides between source and drain.
        let share = match self.pigcd {
            Some(v) => Dual::constant(v),
            None => {
                let vg = c.vgsteff + 1e-20;
                (1.0 - c.vdseff * 0.5 / vg) * t.slope / (vg * vg)
            }
        };
        let x = share * c.vdseff;
        let e = exp_bounded(-x);
        let below = x * x + 2e-4;
        [
            igc * (x + e - 1.0 + 1e-4) / below,
            igc * (1.0 - (x + 1.0) * e + 1e-4) / below,
            igb,
        ]
    }

    /// Tunnelling current of one finger through the oxide over a
    /// diffusion, at gate voltage `v` above it.
    fn edge_current(&self, t: &Tunnel, v: Dual) -> Dual {
        if self.igcmod == 0 || t.scale == 0.0 {
            return ZERO;
        }
        let u = v - self.vfbsd;
        let across = (u * u + 1e-4).sqrt();
        v * across * t.probability(across) * t.scale
    }

    /// Band-to-band tunnelling from a diffusion to the bulk under the gate
    /// (one finger): `v` is the diffusion's voltage over the other end,
    /// `vg` that of the gate, `vb` that of the bulk over the diffusion.
    fn gate_induced_leakage(
        &self,
        (v, vg, vb): (Dual, Dual, Dual),
        [a, b, c, e, r, k, f]: [f64; 7],
    ) -> Dual {
        let (field, factor) = if self.gidlmod == 0 {
            let field = (v - vg - e) * (1.0 / (3.0 * self.toxe));
            if c <= 0.0 || vb.v > 0.0 {
                return ZERO;
            }
            let cube = -(vb * vb * vb);
            (field, cube / (cube + c))
        } else {
            let field = (v - vg * r - e) * (1.0 / (3.0 * self.toxe));
            let u = vb - f;
            if u.v >= 0.0 {
                return ZERO;
            }
            (field, exp_bounded(u.recip() * k))
        };
        if a <= 0.0 || b <= 0.0 || field.v <= 0.0 {
            return ZERO;
        }
        let x = field.recip() * b;
        let probability = if x.v < 100.0 {
            (-x).exp()
        } else {
            Dual::constant((-100.0f64).exp())
        };
        field * probability * factor * (a * self.weff_cj)
    }

    /// Magnitude of the channel's inversion charge per finger (C), from the
    /// overdrive of the current equation.
    pub(super) fn inversion_charge(&self, c: &Channel, vds: Dual) -> f64 {
        let v = c.vgsteff.v;
        if v <= 0.0 {
            return 0.0;
        }
        let abulk = c.abulk0 * self.abulk_cv;
        let drop = (abulk * smooth_min(vds, c.vgsteff / abulk, 0.02)).v;
        let mean = v - 0.5 * drop;
        c.coxeff.v * self.weff_cv * self.leff_cv * (mean + drop * drop / (12.0 * mean))
    }

    /// Intrinsic charges `[gate, bulk, drain]` of one finger.
    fn charges(&self, c: &Channel, vds: Dual) -> [Dual; 3] {
        if self.xpart < 0.0 {
            return [ZERO; 3];
        }
        let area = self.weff_cv * self.leff_cv;
        if self.capmod == 0 {
            return self.charges_long_channel(c, vds, self.coxe * area);
        }
        let p = &self.p;
        // Overdrive with its own offset (`VOFFCV`) and, for `CVCHARGEMOD` 0,
        // swing (`NOFF`).
        let vgsteff = if self.cvchargemod == 0 {
            let nvt = c.n * (p.noff * self.vtm);
            let drive = c.vgst - self.voff_cv;
            let x = drive / nvt;
            if x.v > EXP_LIMIT {
                drive
            } else {
                nvt * (exp_bounded(x) + 1.0).ln()
            }
        } else {
            self.overdrive(c.vgst, c.n, self.mstar_cv, self.voff_cv)
        };
        let abulk = c.abulk0 * self.abulk_cv;
        let (vfbeff, depletion) = self.oxide_voltages(c, vgsteff);
        let vfb = self.vfbzb;

        if self.capmod == 1 {
            let cap = Dual::constant(self.coxe * area);
            let vdsat = vgsteff / abulk;
            let vd = smooth_min(vds, vdsat, 0.02);
            let q = (vfbeff - vfb + depletion) * cap;
            return partition(vgsteff, abulk, vd, cap, q, self.xpart);
        }

        // CAPMOD 2: the charge layer has a thickness of its own, in series
        // with the oxide.
        let series = |tcen: Dual| {
            let layer = tcen.recip() * EPS_SI;
            layer * self.coxp / (layer + self.coxp) * area
        };
        let field = (c.vgs_eff - c.vbseff - vfb) * (1e-8 / self.toxp * self.acde);
        let tcen = exp_bounded(field) * self.ldeb;
        let link = 1e-3 * self.toxp;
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
        let lift = 4.0 * (self.vth0 - self.vfb - self.phi);
        let field = (vgsteff + lift.max(0.0) + 1e-20) * (1.0 / (2e8 * self.toxp));
        let tcen = (field.powf(0.7 * self.bdos) + 1.0).recip() * (1.9e-9 * self.ados);
        let cap = series(tcen);
        // The drive stays positive by a smooth bound.
        let u = vgsteff - delta_phi - 0.001;
        let drive = (u + (u * u + vgsteff * 0.004).sqrt()) * 0.5;
        let vdsat = drive / abulk;
        let vd = smooth_min(vds, vdsat, 0.02);
        partition(drive, abulk, vd, cap, q_dep, self.xpart)
    }

    /// `CAPMOD` 0: the long-channel charges with `VFBCV` as flat band.
    fn charges_long_channel(&self, c: &Channel, vds: Dual, cox_wl: f64) -> [Dual; 3] {
        let vfb = self.p.vfbcv;
        let vth = c.sqrt_phis * self.k1ox + (vfb + self.phi);
        let vgst = c.vgs_eff - vth;
        let arg = c.vgs_eff - c.vbseff - vfb;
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
        partition(vgst, a, vd, Dual::constant(cox_wl), body, self.xpart)
    }
}

impl FourTerminal for Access {
    fn sign(&self) -> f64 {
        self.channel.sign()
    }

    fn terminals(&self, v: [f64; 3]) -> Terminals {
        Terminals {
            into: [ZERO, self.current(v), ZERO],
            charge: [ZERO; 3],
        }
    }
}

impl Channel {
    /// Depletion capacitance under the channel (F/m²).
    pub(super) fn depletion_capacitance(&self, device: &Device) -> f64 {
        device.cdep0 * device.sqrt_phi / self.sqrt_phis.v
    }
}

impl Access {
    /// Current from the terminal to the internal node at `[vg, v, vb]`:
    /// voltages of the gate, the terminal and the bulk over the internal
    /// node (n-channel frame).
    pub(crate) fn current(&self, [vg, v, vb]: [f64; 3]) -> Dual {
        let (g, d, b) = real_voltages([vg, v, vb]);
        d / self.ohms(g, b)
    }

    /// Conductance (S) at the same voltages.
    pub(crate) fn conductance(&self, [vg, v, vb]: [f64; 3]) -> f64 {
        let (g, _, b) = real_voltages([vg, v, vb]);
        1.0 / self.ohms(g, b).v
    }

    /// The resistance at gate voltage `g` and bulk voltage `b`.
    fn ohms(&self, g: Dual, b: Dual) -> Dual {
        let u = g - self.vfbsd;
        let over = (u + (u * u + 1e-4).sqrt()) * 0.5;
        let x = (over * self.prwg + 1.0).recip() - b * self.prwb;
        let r = &self.resistance;
        (x + (x * x + 0.01).sqrt()) * (0.5 * r.ldd) + (r.min + r.fixed + 1e-9)
    }
}
