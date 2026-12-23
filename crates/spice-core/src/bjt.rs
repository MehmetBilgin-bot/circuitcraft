//! Bipolar junction transistor: the Gummel-Poon model of SPICE2/3
//! (H. K. Gummel, H. C. Poon, Bell Syst. Tech. J. 49, 1970; L. W. Nagel,
//! SPICE2 thesis, 1975; P. Antognetti, G. Massobrio, "Semiconductor Device
//! Modeling with SPICE", ch. 2).
//!
//! Equations are written for an NPN transistor in terms of the internal
//! junction voltages `vbe` and `vbc`; a PNP is evaluated with both junction
//! voltages and all terminal currents multiplied by −1 ([`Polarity::sign`]).
//! Currents are positive *into* a terminal.

use crate::circuit::{ZERO_CELSIUS_K, junction_at, thermal_voltage};
use crate::mna::{GMIN, LINEAR_ABOVE_A, depletion_charge, exp_linear_above, limit_exponential};
use serde::{Deserialize, Serialize};

/// NPN or PNP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Polarity {
    #[default]
    Npn,
    Pnp,
}

impl Polarity {
    /// +1 for NPN, −1 for PNP.
    pub fn sign(self) -> f64 {
        match self {
            Self::Npn => 1.0,
            Self::Pnp => -1.0,
        }
    }
}

/// Gummel-Poon parameters with the SPICE defaults. `None` for an Early
/// voltage or knee current means infinite (the effect is off).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BjtModel {
    pub polarity: Polarity,
    /// Transport saturation current (A, `IS`).
    pub is: f64,
    /// Ideal maximum forward beta (`BF`).
    pub bf: f64,
    /// Forward emission coefficient (`NF`).
    pub nf: f64,
    /// Forward Early voltage (V, `VAF`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vaf: Option<f64>,
    /// Forward beta high-current knee (A, `IKF`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ikf: Option<f64>,
    /// Base-emitter leakage saturation current (A, `ISE`) and its emission
    /// coefficient (`NE`).
    pub ise: f64,
    pub ne: f64,
    /// Ideal maximum reverse beta (`BR`) and reverse emission coefficient
    /// (`NR`).
    pub br: f64,
    pub nr: f64,
    /// Reverse Early voltage (V, `VAR`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub var: Option<f64>,
    /// Reverse beta high-current knee (A, `IKR`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ikr: Option<f64>,
    /// Base-collector leakage saturation current (A, `ISC`) and its emission
    /// coefficient (`NC`).
    pub isc: f64,
    pub nc: f64,
    /// Base, collector and emitter ohmic resistances (Ω, `RB`, `RC`, `RE`).
    pub rb: f64,
    pub rc: f64,
    pub re: f64,
    /// Base-emitter depletion capacitance (`CJE` F, `VJE` V, `MJE`).
    pub cje: f64,
    pub vje: f64,
    pub mje: f64,
    /// Base-collector depletion capacitance (`CJC` F, `VJC` V, `MJC`), all
    /// at the internal base.
    pub cjc: f64,
    pub vjc: f64,
    pub mjc: f64,
    /// Forward-bias depletion capacitance coefficient (`FC`).
    pub fc: f64,
    /// Ideal forward and reverse transit times (s, `TF`, `TR`).
    pub tf: f64,
    pub tr: f64,
    /// Beta temperature exponent (`XTB`), activation energy (eV, `EG`) and
    /// `IS` temperature exponent (`XTI`).
    pub xtb: f64,
    pub eg: f64,
    pub xti: f64,
    /// Flicker noise coefficient and base-current exponent (`KF`, `AF`).
    pub kf: f64,
    pub af: f64,
}

impl BjtModel {
    pub const DEFAULT: BjtModel = BjtModel {
        polarity: Polarity::Npn,
        is: 1e-16,
        bf: 100.0,
        nf: 1.0,
        vaf: None,
        ikf: None,
        ise: 0.0,
        ne: 1.5,
        br: 1.0,
        nr: 1.0,
        var: None,
        ikr: None,
        isc: 0.0,
        nc: 2.0,
        rb: 0.0,
        rc: 0.0,
        re: 0.0,
        cje: 0.0,
        vje: 0.75,
        mje: 0.33,
        cjc: 0.0,
        vjc: 0.75,
        mjc: 0.33,
        fc: 0.5,
        tf: 0.0,
        tr: 0.0,
        xtb: 0.0,
        eg: 1.11,
        xti: 3.0,
        kf: 0.0,
        af: 1.0,
    };

    /// Whether the transistor stores charge (needs transient companions).
    pub fn has_charge(&self) -> bool {
        self.cje > 0.0 || self.cjc > 0.0 || self.tf > 0.0 || self.tr > 0.0
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let within = |v: f64, lo: f64, hi: f64, what: &str| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(format!("{what} must be in {lo}..={hi}, got {v}"))
            }
        };
        let optional = |v: Option<f64>, lo: f64, hi: f64, what: &str| match v {
            Some(v) => within(v, lo, hi, what),
            None => Ok(()),
        };
        within(self.is, 1e-30, 1.0, "saturation current IS (A)")?;
        within(self.bf, 1e-3, 1e6, "forward beta BF")?;
        within(self.nf, 0.1, 10.0, "emission coefficient NF")?;
        optional(self.vaf, 0.1, 1e6, "Early voltage VAF (V)")?;
        optional(self.ikf, 1e-15, 1e6, "knee current IKF (A)")?;
        within(self.ise, 0.0, 1.0, "leakage current ISE (A)")?;
        within(self.ne, 0.1, 10.0, "emission coefficient NE")?;
        within(self.br, 1e-6, 1e6, "reverse beta BR")?;
        within(self.nr, 0.1, 10.0, "emission coefficient NR")?;
        optional(self.var, 0.1, 1e6, "Early voltage VAR (V)")?;
        optional(self.ikr, 1e-15, 1e6, "knee current IKR (A)")?;
        within(self.isc, 0.0, 1.0, "leakage current ISC (A)")?;
        within(self.nc, 0.1, 10.0, "emission coefficient NC")?;
        for (v, what) in [(self.rb, "RB"), (self.rc, "RC"), (self.re, "RE")] {
            within(v, 0.0, 1e9, &format!("resistance {what} (Ω)"))?;
        }
        for (cj, vj, m, which) in [
            (self.cje, self.vje, self.mje, "E"),
            (self.cjc, self.vjc, self.mjc, "C"),
        ] {
            within(cj, 0.0, 1.0, &format!("capacitance CJ{which} (F)"))?;
            within(vj, 0.01, 10.0, &format!("junction potential VJ{which} (V)"))?;
            within(m, 0.01, 0.99, &format!("grading coefficient MJ{which}"))?;
        }
        within(self.fc, 0.0, 0.95, "capacitance coefficient FC")?;
        within(self.tf, 0.0, 1.0, "transit time TF (s)")?;
        within(self.tr, 0.0, 1.0, "transit time TR (s)")?;
        within(self.xtb, -50.0, 50.0, "beta temperature exponent XTB")?;
        within(self.eg, 0.1, 10.0, "activation energy EG (eV)")?;
        within(self.xti, -50.0, 50.0, "temperature exponent XTI")?;
        crate::circuit::validate_flicker(self.kf, self.af)
    }

    /// Parameters at `temp_c` for values given at `tnom_c`: `IS` with the
    /// `XTI`/`EG` law, betas scaled by `(T/Tnom)^XTB`, the leakage currents
    /// with their own emission coefficients, and the junction law for
    /// `VJE`/`CJE` and `VJC`/`CJC`.
    pub fn at_temperature(&self, temp_c: f64, tnom_c: f64) -> BjtModel {
        if temp_c == tnom_c {
            return *self;
        }
        let ratio = (temp_c + ZERO_CELSIUS_K) / (tnom_c + ZERO_CELSIUS_K);
        let vt = thermal_voltage(temp_c);
        let ln_is = (ratio - 1.0) * self.eg / vt + self.xti * ratio.ln();
        let beta = ratio.powf(self.xtb);
        let mut m = *self;
        m.is = self.is * ln_is.exp();
        m.bf = self.bf * beta;
        m.br = self.br * beta;
        m.ise = self.ise * (ln_is / self.ne).exp() / beta;
        m.isc = self.isc * (ln_is / self.nc).exp() / beta;
        (m.vje, m.cje) = junction_at(self.vje, self.cje, self.mje, temp_c, tnom_c);
        (m.vjc, m.cjc) = junction_at(self.vjc, self.cjc, self.mjc, temp_c, tnom_c);
        m
    }
}

impl Default for BjtModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Collector and base currents (NPN convention, into the terminal) and
/// their derivatives with respect to `vbe` and `vbc`, plus the pieces the
/// charges need.
#[derive(Debug, Clone, Copy, Default)]
pub struct BjtDc {
    pub ic: f64,
    pub ib: f64,
    pub gc_be: f64,
    pub gc_bc: f64,
    pub gb_be: f64,
    pub gb_bc: f64,
    /// Forward / reverse diffusion currents and their conductances.
    pub i_f: f64,
    pub g_f: f64,
    pub i_r: f64,
    pub g_r: f64,
    /// Normalised base charge and its derivatives.
    pub qb: f64,
    pub dqb_be: f64,
    pub dqb_bc: f64,
}

/// `is·(exp(v/(n·vt)) − 1)` and its derivative, linear above the usual
/// current limit.
fn junction(v: f64, is: f64, n: f64, vt: f64) -> (f64, f64) {
    if is <= 0.0 {
        return (0.0, 0.0);
    }
    let nvt = n * vt;
    let max_arg = (LINEAR_ABOVE_A / is).ln().clamp(80.0, 700.0);
    let (e, de) = exp_linear_above(v / nvt, max_arg);
    (is * (e - 1.0), is * de / nvt)
}

fn reciprocal(v: Option<f64>) -> f64 {
    v.map_or(0.0, |v| 1.0 / v)
}

/// Static Gummel-Poon currents at internal junction voltages `vbe`, `vbc`
/// (already multiplied by the polarity sign). `GMIN` sits across both
/// junctions, as for the diode.
pub fn dc(vbe: f64, vbc: f64, m: &BjtModel, vt: f64) -> BjtDc {
    let (i_f, g_f) = junction(vbe, m.is, m.nf, vt);
    let (i_r, g_r) = junction(vbc, m.is, m.nr, vt);
    let (i_le, g_le) = junction(vbe, m.ise, m.ne, vt);
    let (i_lc, g_lc) = junction(vbc, m.isc, m.nc, vt);
    // Base-width modulation (Early effect). Far past punch-through the
    // denominator is floored so iterates stay finite.
    let (inv_vaf, inv_var) = (reciprocal(m.vaf), reciprocal(m.var));
    let denom = 1.0 - vbc * inv_vaf - vbe * inv_var;
    let (q1, dq1_be, dq1_bc) = if denom > 1e-3 {
        let q1 = 1.0 / denom;
        (q1, q1 * q1 * inv_var, q1 * q1 * inv_vaf)
    } else {
        (1e3, 0.0, 0.0)
    };
    // High injection.
    let (inv_ikf, inv_ikr) = (reciprocal(m.ikf), reciprocal(m.ikr));
    let q2 = i_f * inv_ikf + i_r * inv_ikr;
    let arg = 1.0 + 4.0 * q2;
    let (root, droot) = if arg > 1e-12 {
        let r = arg.sqrt();
        (r, 2.0 / r)
    } else {
        (1e-6, 0.0)
    };
    let qb = q1 * (1.0 + root) / 2.0;
    let dqb_be = dq1_be * (1.0 + root) / 2.0 + q1 / 2.0 * droot * g_f * inv_ikf;
    let dqb_bc = dq1_bc * (1.0 + root) / 2.0 + q1 / 2.0 * droot * g_r * inv_ikr;
    // Transport current and its derivatives.
    let it = (i_f - i_r) / qb;
    let dit_be = (g_f - it * dqb_be) / qb;
    let dit_bc = (-g_r - it * dqb_bc) / qb;
    BjtDc {
        ic: it - i_r / m.br - i_lc - GMIN * vbc,
        ib: i_f / m.bf + i_le + i_r / m.br + i_lc + GMIN * (vbe + vbc),
        gc_be: dit_be,
        gc_bc: dit_bc - g_r / m.br - g_lc - GMIN,
        gb_be: g_f / m.bf + g_le + GMIN,
        gb_bc: g_r / m.br + g_lc + GMIN,
        i_f,
        g_f,
        i_r,
        g_r,
        qb,
        dqb_be,
        dqb_bc,
    }
}

/// Stored charges (NPN convention) and their partial derivatives.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BjtCharge {
    /// Base-emitter charge: depletion plus forward diffusion `TF·If/qb`.
    pub qbe: f64,
    pub cbe_be: f64,
    pub cbe_bc: f64,
    /// Base-collector charge: depletion plus reverse diffusion `TR·Ir`.
    pub qbc: f64,
    pub cbc_bc: f64,
}

pub fn charges(vbe: f64, vbc: f64, m: &BjtModel, d: &BjtDc) -> BjtCharge {
    let (qde, cde) = depletion_charge(vbe, m.cje, m.vje, m.mje, m.fc);
    let (qdc, cdc) = depletion_charge(vbc, m.cjc, m.vjc, m.mjc, m.fc);
    let (mut qbe, mut cbe_be, mut cbe_bc) = (qde, cde, 0.0);
    if m.tf > 0.0 {
        let ratio = d.i_f / d.qb;
        qbe += m.tf * ratio;
        cbe_be += m.tf * (d.g_f - ratio * d.dqb_be) / d.qb;
        cbe_bc += -m.tf * ratio * d.dqb_bc / d.qb;
    }
    BjtCharge {
        qbe,
        cbe_be,
        cbe_bc,
        qbc: qdc + m.tr * d.i_r,
        cbc_bc: cdc + m.tr * d.g_r,
    }
}

/// Critical voltage of an exponential with saturation current `is` and
/// emission coefficient `n`.
fn vcrit(is: f64, n: f64, vt: f64) -> f64 {
    let nvt = n * vt;
    nvt * (nvt / (std::f64::consts::SQRT_2 * is)).ln()
}

/// SPICE2 step limiting of both junctions. Returns the limited
/// `(vbe, vbc)` and whether either moved.
pub fn limit(new: (f64, f64), old: (f64, f64), m: &BjtModel, vt: f64) -> ((f64, f64), bool) {
    let (vbe, a) = limit_exponential(new.0, old.0, m.nf * vt, vcrit(m.is, m.nf, vt));
    let (vbc, b) = limit_exponential(new.1, old.1, m.nr * vt, vcrit(m.is, m.nr, vt));
    ((vbe, vbc), a || b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VT: f64 = 0.025_864;

    fn full() -> BjtModel {
        BjtModel {
            is: 1e-15,
            bf: 200.0,
            vaf: Some(80.0),
            ikf: Some(0.05),
            ise: 1e-14,
            ne: 1.6,
            br: 4.0,
            var: Some(20.0),
            ikr: Some(0.01),
            isc: 1e-13,
            nc: 1.8,
            cje: 20e-12,
            cjc: 8e-12,
            tf: 4e-10,
            tr: 50e-9,
            ..BjtModel::DEFAULT
        }
    }

    #[test]
    fn derivatives_match_finite_differences() {
        let m = full();
        let h = 1e-7;
        for &(vbe, vbc) in &[
            (0.65, -5.0),
            (0.75, 0.3),
            (0.2, 0.68),
            (-1.0, -1.0),
            (0.8, 0.7),
        ] {
            let d = dc(vbe, vbc, &m, VT);
            let fd = |f: &dyn Fn(f64, f64) -> f64| {
                (
                    (f(vbe + h, vbc) - f(vbe - h, vbc)) / (2.0 * h),
                    (f(vbe, vbc + h) - f(vbe, vbc - h)) / (2.0 * h),
                )
            };
            // Relative, with an absolute floor for finite-difference noise
            // (1 pS for conductances, 1 aF for capacitances).
            let close = |a: f64, b: f64| (a - b).abs() <= 1e-5 * a.abs().max(b.abs()) + 1e-12;
            let close_c = |a: f64, b: f64| (a - b).abs() <= 1e-5 * a.abs().max(b.abs()) + 1e-18;
            let (c_be, c_bc) = fd(&|x, y| dc(x, y, &m, VT).ic);
            let (b_be, b_bc) = fd(&|x, y| dc(x, y, &m, VT).ib);
            assert!(
                close(d.gc_be, c_be) && close(d.gc_bc, c_bc),
                "ic at {vbe},{vbc}: {d:?}"
            );
            assert!(
                close(d.gb_be, b_be) && close(d.gb_bc, b_bc),
                "ib at {vbe},{vbc}: {} {b_be} {} {b_bc}",
                d.gb_be,
                d.gb_bc
            );
            let q = charges(vbe, vbc, &m, &d);
            let (qe_be, qe_bc) = fd(&|x, y| charges(x, y, &m, &dc(x, y, &m, VT)).qbe);
            let (_, qc_bc) = fd(&|x, y| charges(x, y, &m, &dc(x, y, &m, VT)).qbc);
            assert!(
                close_c(q.cbe_be, qe_be) && close_c(q.cbe_bc, qe_bc),
                "qbe at {vbe},{vbc}: {q:?} {qe_be} {qe_bc}"
            );
            assert!(close_c(q.cbc_bc, qc_bc), "qbc at {vbe},{vbc}");
        }
    }

    #[test]
    fn forward_active_beta_and_hostile_voltages() {
        let m = BjtModel::DEFAULT;
        let d = dc(0.7, -5.0, &m, VT);
        assert!((d.ic / d.ib - m.bf).abs() < 1e-3 * m.bf, "{d:?}");
        // Wild iterates stay finite.
        for v in [-1e6, -50.0, 0.0, 5.0, 1e6] {
            for w in [-1e6, 0.0, 1e6] {
                let d = dc(v, w, &full(), VT);
                assert!(
                    d.ic.is_finite() && d.ib.is_finite() && d.qb > 0.0,
                    "{v},{w}"
                );
                let q = charges(v, w, &full(), &d);
                assert!(q.qbe.is_finite() && q.qbc.is_finite(), "{v},{w}");
            }
        }
        let ((vbe, _), lim) = limit((5.0, -1.0), (0.6, -1.0), &m, VT);
        assert!(lim && vbe < 1.0, "{vbe}");
    }

    #[test]
    fn nominal_temperature_changes_nothing_and_hot_raises_is() {
        let m = full();
        assert_eq!(m.at_temperature(27.0, 27.0), m);
        let hot = m.at_temperature(100.0, 27.0);
        assert!(hot.is > 100.0 * m.is && hot.vje < m.vje && hot.cje > m.cje);
        let with_xtb = BjtModel { xtb: 1.5, ..m }.at_temperature(100.0, 27.0);
        assert!(with_xtb.bf > m.bf);
    }
}
