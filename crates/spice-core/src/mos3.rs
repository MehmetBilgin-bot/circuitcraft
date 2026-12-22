//! MOSFET level 3: the semi-empirical short-channel model of SPICE2 (A.
//! Vladimirescu, S. Liu, "The Simulation of MOS Integrated Circuits Using
//! SPICE2", UCB/ERL M80/7, 1980; P. Antognetti, G. Massobrio,
//! "Semiconductor Device Modeling with SPICE", ch. 4).
//!
//! In the n-channel frame with `vds ≥ 0` ([`crate::mosfet::dc`] swaps
//! drain and source and flips the sign for the rest):
//!
//! * threshold `vth = vbi − σ·vds + GAMMA·Fs·√(PHI − vbs) + Fn·(PHI − vbs)`
//!   with `vbi = VTO − GAMMA·√PHI`, the drain-induced barrier lowering
//!   `σ = ETA·8.15e-22 / (Cox·Leff³)`, the narrow-width factor
//!   `Fn = DELTA·π·εsi / (2·Cox·W)` and the short-channel factor
//!   `Fs = 1 − (XJ/Leff)·[((LD + wc)/XJ)·√(1 − (wp/(XJ + wp))²) − LD/XJ]`,
//!   `wp = xd·√(PHI − vbs)`, `wc/XJ = 0.0631353 + 0.8013292·(wp/XJ) −
//!   0.01110777·(wp/XJ)²`, `xd = √(2·εsi / (q·NSUB))` (`Fs = 1` without
//!   `XJ` or `NSUB`; held at 0 where the formula would turn negative);
//! * surface mobility `us = U0 / (1 + THETA·(vgs − vth))`, and with `VMAX`
//!   the saturation voltage `vdsat = vsat + vc − √(vsat² + vc²)`,
//!   `vsat = (vgs − vth)/(1 + Fb)`, `vc = VMAX·Leff/us`;
//! * current `ids = β·(vgs − vth − (1 + Fb)/2 · vde)·vde`, `vde = min(vds,
//!   vdsat)`, `β = KP·W/Leff / (1 + THETA·(vgs − vth)) / (1 + us·vde /
//!   (VMAX·Leff))` and the bulk-charge factor `Fb = GAMMA·Fs /
//!   (4·√(PHI − vbs)) + Fn`;
//! * channel-length modulation: `ids·Leff/(Leff − ΔL)`, where without
//!   `VMAX` `ΔL = xd·√(KAPPA·f)`, with `f = vds − 7/8·vdsat` above
//!   saturation and the smooth `f = vdsat/8 · (vds/vdsat)⁸` below it, and
//!   with `VMAX` (above saturation only) `ΔL = √(a² + KAPPA·xd²·(vds −
//!   vdsat)) − a`, `a = KAPPA·xd²·vc·(vc + vdsat) / (2·Leff·vdsat)`. Past
//!   `ΔL > Leff/2` the shortened length is `Leff²/(4·ΔL)`;
//! * weak inversion (`NFS`): below `von = vth + n·vt`, `n = 1 + q·NFS/Cox +
//!   (GAMMA·Fs·√(PHI − vbs) + Fn·(PHI − vbs)) / (2·(PHI − vbs))`, the
//!   current at `von` decays as `exp((vgs − von)/(n·vt))`.
//!
//! The smoothing below saturation, the forms with `VMAX`, the shortened
//! length limit and the constants were checked against ngspice, run as a
//! black box (see `tests/golden/mos3_*`). The derivatives come from
//! forward-mode automatic differentiation ([`Dual`]), so they are exact.

use crate::circuit::CHARGE;
use crate::mosfet::{EPS_SI, MosDc, MosGeometry, MosModel, body_root};
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A value with its derivatives with respect to `(vgs, vds, vbs)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dual {
    pub v: f64,
    pub d: [f64; 3],
}

fn zip3(a: [f64; 3], b: [f64; 3], f: impl Fn(f64, f64) -> f64) -> [f64; 3] {
    let [a0, a1, a2] = a;
    let [b0, b1, b2] = b;
    [f(a0, b0), f(a1, b1), f(a2, b2)]
}

fn scale3(a: [f64; 3], k: f64) -> [f64; 3] {
    let [a0, a1, a2] = a;
    [a0 * k, a1 * k, a2 * k]
}

impl Dual {
    pub(crate) const fn constant(v: f64) -> Dual {
        Dual { v, d: [0.0; 3] }
    }

    /// The input `v` that is unknown number `slot` (0, 1 or 2).
    pub(crate) fn input(v: f64, slot: usize) -> Dual {
        let mut d = [0.0; 3];
        if let Some(x) = d.get_mut(slot) {
            *x = 1.0;
        }
        Dual { v, d }
    }

    /// Applies `f` with derivative `df` at `self.v` (the chain rule).
    fn chain(self, f: f64, df: f64) -> Dual {
        Dual {
            v: f,
            d: scale3(self.d, df),
        }
    }

    pub(crate) fn sqrt(self) -> Dual {
        let s = self.v.sqrt();
        self.chain(s, 0.5 / s)
    }

    pub(crate) fn exp(self) -> Dual {
        let e = self.v.exp();
        self.chain(e, e)
    }

    pub(crate) fn powi(self, n: i32) -> Dual {
        self.chain(self.v.powi(n), f64::from(n) * self.v.powi(n - 1))
    }

    pub(crate) fn recip(self) -> Dual {
        let r = 1.0 / self.v;
        self.chain(r, -r * r)
    }

    pub(crate) fn min(self, o: Dual) -> Dual {
        if o.v < self.v { o } else { self }
    }

    pub(crate) fn max(self, o: Dual) -> Dual {
        if o.v > self.v { o } else { self }
    }
}

impl Add for Dual {
    type Output = Dual;
    fn add(self, o: Dual) -> Dual {
        Dual {
            v: self.v + o.v,
            d: zip3(self.d, o.d, |a, b| a + b),
        }
    }
}

impl Sub for Dual {
    type Output = Dual;
    fn sub(self, o: Dual) -> Dual {
        Dual {
            v: self.v - o.v,
            d: zip3(self.d, o.d, |a, b| a - b),
        }
    }
}

/// The product rule.
fn product(x: Dual, y: Dual) -> Dual {
    Dual {
        v: x.v * y.v,
        d: zip3(x.d, y.d, |a, b| a * y.v + x.v * b),
    }
}

impl Mul for Dual {
    type Output = Dual;
    fn mul(self, o: Dual) -> Dual {
        product(self, o)
    }
}

impl Div for Dual {
    type Output = Dual;
    fn div(self, o: Dual) -> Dual {
        product(self, o.recip())
    }
}

impl Neg for Dual {
    type Output = Dual;
    fn neg(self) -> Dual {
        Dual {
            v: -self.v,
            d: scale3(self.d, -1.0),
        }
    }
}

impl Add<f64> for Dual {
    type Output = Dual;
    fn add(self, k: f64) -> Dual {
        Dual {
            v: self.v + k,
            d: self.d,
        }
    }
}

impl Sub<f64> for Dual {
    type Output = Dual;
    fn sub(self, k: f64) -> Dual {
        self + -k
    }
}

impl Mul<f64> for Dual {
    type Output = Dual;
    fn mul(self, k: f64) -> Dual {
        Dual {
            v: self.v * k,
            d: scale3(self.d, k),
        }
    }
}

impl Div<f64> for Dual {
    type Output = Dual;
    fn div(self, k: f64) -> Dual {
        self * (1.0 / k)
    }
}

impl Add<Dual> for f64 {
    type Output = Dual;
    fn add(self, x: Dual) -> Dual {
        x + self
    }
}

impl Sub<Dual> for f64 {
    type Output = Dual;
    fn sub(self, x: Dual) -> Dual {
        -x + self
    }
}

impl Mul<Dual> for f64 {
    type Output = Dual;
    fn mul(self, x: Dual) -> Dual {
        x * self
    }
}

/// Short-channel geometry coefficients of the junction-depth correction
/// (the published polynomial fit for `wc/XJ`).
const WC: [f64; 3] = [0.063_135_3, 0.801_329_2, 0.011_107_77];

/// Empirical constant of the drain-induced barrier lowering (F·m).
const DIBL: f64 = 8.15e-22;

/// Depletion-width coefficient `xd = √(2·εsi/(q·NSUB))` (m/√V), 0 without
/// `NSUB` (cm⁻³).
pub fn depletion_coefficient(nsub_cm3: f64) -> f64 {
    if nsub_cm3 > 0.0 {
        (2.0 * EPS_SI / (CHARGE * nsub_cm3 * 1e6)).sqrt()
    } else {
        0.0
    }
}

/// Body-effect coefficient implied by `NSUB` (cm⁻³) and oxide capacitance
/// `cox` (F/m²): `√(2·q·εsi·NSUB)/Cox` (√V).
pub fn gamma_from_nsub(nsub_cm3: f64, cox: f64) -> f64 {
    (2.0 * CHARGE * EPS_SI * nsub_cm3 * 1e6).sqrt() / cox
}

/// The level-3 evaluation in the forward frame (`vds ≥ 0`): the channel
/// current with its derivatives, `von` and the saturation voltage (both
/// for the Meyer capacitances).
pub(crate) struct Forward {
    pub dc: MosDc,
    pub von: f64,
    pub vdsat: f64,
}

/// Level-3 channel current at `(vgs, vds ≥ 0, vbs)` for thermal voltage
/// `vt` (n-channel frame).
pub(crate) fn forward(
    vgs: f64,
    vds: f64,
    vbs: f64,
    m: &MosModel,
    g: &MosGeometry,
    vt: f64,
) -> Forward {
    let (vgs, vds, vbs) = (
        Dual::input(vgs, 0),
        Dual::input(vds, 1),
        Dual::input(vbs, 2),
    );
    let leff = g.leff(m);
    let cox = m.cox();
    let phi = m.phi;
    let (s, ds) = body_root(vbs.v, phi);
    let sq = Dual {
        v: s,
        d: scale3(vbs.d, ds),
    };
    let xd = depletion_coefficient(m.nsub);
    // Short-channel factor.
    let fs = if m.xj > 0.0 && xd > 0.0 {
        let wp = sq * xd;
        let a = wp / m.xj;
        let [k1, k2, k3] = WC;
        let wc = (a * k2 - a * a * k3 + k1) * m.xj;
        let r = wp / (wp + m.xj);
        let root = (1.0 - r * r).sqrt();
        let f = 1.0 - ((wc + m.ld) / m.xj * root - m.ld / m.xj) * (m.xj / leff);
        f.max(Dual::constant(0.0))
    } else {
        Dual::constant(1.0)
    };
    let fn_ = m.delta * std::f64::consts::PI * EPS_SI / (2.0 * cox * g.w);
    let sigma = m.eta * DIBL / (cox * leff * leff * leff);
    let vbi = m.channel.sign() * m.vto - m.gamma * phi.sqrt();
    let body = fs * sq * m.gamma + sq * sq * fn_;
    let vth = body + vbi - vds * sigma;
    let fb = fs / sq * (m.gamma / 4.0) + fn_;
    let von = if m.nfs > 0.0 {
        let xn = 1.0 + CHARGE * m.nfs * 1e4 / cox + body / (sq * sq * 2.0);
        Some((vth + xn * vt, xn))
    } else {
        None
    };
    let von_v = von.map_or(vth, |(v, _)| v);
    // Strong inversion at max(vgs, von); below von the weak-inversion
    // exponential scales it.
    let vgsx = match von {
        Some((v, _)) => vgs.max(v),
        None => vgs,
    };
    let vgst = vgsx - vth;
    if vgst.v <= 0.0 {
        return Forward {
            dc: MosDc::default(),
            von: von_v.v,
            vdsat: 0.0,
        };
    }
    let mobility = (vgst * m.theta + 1.0).recip();
    let us = mobility * (m.u0 * 1e-4);
    let vsat = vgst / (fb + 1.0);
    let vc = (m.vmax > 0.0).then(|| us.recip() * (m.vmax * leff));
    let vdsat = match vc {
        Some(vc) => vsat + vc - (vsat * vsat + vc * vc).sqrt(),
        None => vsat,
    };
    let vde = vds.min(vdsat);
    let mut beta = mobility * (m.kp() * g.w / leff);
    if m.vmax > 0.0 {
        beta = beta / (us * vde / (m.vmax * leff) + 1.0);
    }
    let mut ids = beta * (vgst - (fb + 1.0) * vde * 0.5) * vde;
    // Channel-length modulation.
    if xd > 0.0 && m.kappa > 0.0 {
        let dl = match vc {
            None => {
                let f = if vds.v < vdsat.v {
                    (vds / vdsat).powi(8) * vdsat / 8.0
                } else {
                    vds - vdsat * (7.0 / 8.0)
                };
                (f * m.kappa).sqrt() * xd
            }
            Some(vc) if vds.v > vdsat.v => {
                let a = vc * (vc + vdsat) / vdsat * (m.kappa * xd * xd / (2.0 * leff));
                let b = (vds - vdsat) * (m.kappa * xd * xd);
                // √(a² + b) − a without the cancellation.
                b / ((a * a + b).sqrt() + a)
            }
            Some(_) => Dual::constant(0.0),
        };
        if dl.v > 0.0 {
            let shortened = if dl.v <= 0.5 * leff {
                leff - dl
            } else {
                dl.recip() * (leff * leff / 4.0)
            };
            ids = ids / shortened * leff;
        }
    }
    if let Some((v, xn)) = von
        && vgs.v < v.v
    {
        ids = ids * ((vgs - v) / (xn * vt)).exp();
    }
    let [gm, gds, gmbs] = ids.d;
    Forward {
        dc: MosDc {
            ids: ids.v,
            gm,
            gds,
            gmbs,
        },
        von: von_v.v,
        vdsat: vdsat.v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mosfet::{Channel, dc};

    const VT: f64 = 0.025_852;

    fn full() -> MosModel {
        MosModel {
            level: 3,
            vto: 0.75,
            kp: Some(110e-6),
            gamma: 0.55,
            phi: 0.7,
            tox: Some(20e-9),
            nsub: 1.5e16,
            xj: 0.2e-6,
            ld: 0.1e-6,
            theta: 0.08,
            eta: 0.3,
            kappa: 0.4,
            delta: 0.6,
            nfs: 5e11,
            ..MosModel::DEFAULT
        }
    }

    fn geometry() -> MosGeometry {
        MosGeometry {
            w: 10e-6,
            l: 1.2e-6,
            ..MosGeometry::DEFAULT
        }
    }

    #[test]
    fn dual_numbers_follow_the_chain_rule() {
        let x = Dual::input(2.0, 0);
        let y = Dual::input(3.0, 1);
        let f = (x * y + x.sqrt()).exp() / (y - 1.0) * 2.0;
        let value = |a: f64, b: f64| (a * b + a.sqrt()).exp() / (b - 1.0) * 2.0;
        assert!((f.v - value(2.0, 3.0)).abs() < 1e-9 * f.v);
        let h = 1e-6;
        let dx = (value(2.0 + h, 3.0) - value(2.0 - h, 3.0)) / (2.0 * h);
        let dy = (value(2.0, 3.0 + h) - value(2.0, 3.0 - h)) / (2.0 * h);
        let [fx, fy, fz] = f.d;
        assert!((fx - dx).abs() < 1e-6 * dx.abs() && (fy - dy).abs() < 1e-6 * dy.abs());
        assert_eq!(fz, 0.0);
        assert_eq!(x.powi(3).d, [12.0, 0.0, 0.0]);
        assert_eq!(x.min(y).v, 2.0);
        assert_eq!(x.max(y).v, 3.0);
    }

    #[test]
    fn derivatives_match_finite_differences_in_every_region() {
        let g = geometry();
        for vmax in [0.0, 1.5e5] {
            let m = MosModel { vmax, ..full() };
            assert!(m.validate().is_ok() && g.validate(&m).is_ok());
            let h = 1e-7;
            for vgs in [0.2, 0.6, 0.85, 1.2, 2.0, 4.0] {
                for vds in [-3.0, -0.4, 0.05, 0.3, 1.0, 2.5, 5.0] {
                    for vbs in [-2.0, -0.5, 0.0, 0.3] {
                        let d = dc(vgs, vds, vbs, &m, &g, VT);
                        assert!(d.ids.is_finite() && d.gm.is_finite());
                        let fd = |dg: f64, dd: f64, db: f64| {
                            (dc(vgs + dg, vds + dd, vbs + db, &m, &g, VT).ids
                                - dc(vgs - dg, vds - dd, vbs - db, &m, &g, VT).ids)
                                / (2.0 * h)
                        };
                        // A kink (saturation, von) within h of the point
                        // would spoil the central difference; points here
                        // are away from them.
                        let tol = |x: f64| 1e-4 * x.abs() + 1e-12;
                        for (got, want, what) in [
                            (d.gm, fd(h, 0.0, 0.0), "gm"),
                            (d.gds, fd(0.0, h, 0.0), "gds"),
                            (d.gmbs, fd(0.0, 0.0, h), "gmbs"),
                        ] {
                            assert!(
                                (got - want).abs() <= tol(want),
                                "{what} at {vgs} {vds} {vbs} (VMAX {vmax}): {got} vs {want}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn plain_level_3_is_the_square_law_and_effects_move_it_the_right_way() {
        let g = geometry();
        let plain = MosModel {
            level: 3,
            vto: 1.0,
            kp: Some(20e-6),
            ..MosModel::DEFAULT
        };
        let beta = 20e-6 * 10.0 / 1.2;
        let sat = dc(3.0, 5.0, 0.0, &plain, &g, VT).ids;
        assert!((sat - 0.5 * beta * 4.0).abs() < 1e-15, "{sat}");
        let lin = dc(3.0, 0.5, 0.0, &plain, &g, VT).ids;
        assert!((lin - beta * (2.0 - 0.25) * 0.5).abs() < 1e-15, "{lin}");
        let with = |m: MosModel| dc(3.0, 5.0, 0.0, &m, &g, VT).ids;
        // Mobility modulation and velocity saturation lower the current,
        // channel-length modulation and barrier lowering raise it.
        assert!(
            with(MosModel {
                theta: 0.1,
                ..plain
            }) < sat
        );
        assert!(with(MosModel { vmax: 1e5, ..plain }) < sat);
        assert!(
            with(MosModel {
                nsub: 1e16,
                ..plain
            }) > sat
        );
        assert!(
            with(MosModel {
                eta: 1.0,
                tox: Some(20e-9),
                ..plain
            }) > sat
        );
        // Weak inversion conducts below threshold; without NFS it is off.
        let weak = MosModel { nfs: 1e11, ..plain };
        assert!(dc(0.9, 1.0, 0.0, &weak, &g, VT).ids > 0.0);
        assert_eq!(dc(0.9, 1.0, 0.0, &plain, &g, VT).ids, 0.0);
        // A p-channel device in its own frame is the n-channel device.
        let p = MosModel {
            channel: Channel::P,
            vto: -0.75,
            ..full()
        };
        assert_eq!(
            dc(2.0, 1.0, -1.0, &p, &g, VT),
            dc(2.0, 1.0, -1.0, &full(), &g, VT)
        );
    }

    #[test]
    fn hostile_geometry_stays_finite() {
        // A junction depth far beyond the channel length drives the
        // published short-channel factor negative: it is held at 0.
        let m = MosModel {
            xj: 1e-6,
            nsub: 1e15,
            ld: 0.1e-6,
            vmax: 1e5,
            ..full()
        };
        let g = MosGeometry {
            w: 1e-6,
            l: 0.3e-6,
            ..MosGeometry::DEFAULT
        };
        for vgs in [-5.0, 0.0, 0.8, 3.0, 50.0] {
            for vds in [-50.0, -1e-12, 0.0, 1e-12, 2.0, 50.0] {
                for vbs in [-50.0, 0.0, 5.0] {
                    let d = dc(vgs, vds, vbs, &m, &g, VT);
                    for x in [d.ids, d.gm, d.gds, d.gmbs] {
                        assert!(x.is_finite(), "{vgs} {vds} {vbs}: {d:?}");
                    }
                    assert!(
                        d.ids * vds >= 0.0,
                        "current against the drain: {vgs} {vds} {vbs}"
                    );
                }
            }
        }
    }

    #[test]
    fn nsub_gives_the_body_effect_coefficient() {
        let cox = crate::mosfet::EPS_OX / 20e-9;
        // √(2·q·εsi·NSUB)/Cox for 3e16 cm⁻³ and 20 nm oxide.
        assert!((gamma_from_nsub(3e16, cox) - 0.577_981_7).abs() < 1e-6);
        assert_eq!(depletion_coefficient(0.0), 0.0);
    }
}
