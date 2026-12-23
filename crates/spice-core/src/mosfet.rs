//! MOSFET models: level 1, the Shichman-Hodges model of SPICE2/3 (H. Shichman,
//! D. A. Hodges, IEEE J. Solid-State Circuits SC-3, 1968; J. E. Meyer, RCA
//! Review 32, 1971, for the gate capacitances; P. Antognetti, G. Massobrio,
//! "Semiconductor Device Modeling with SPICE", ch. 3; A. Vladimirescu,
//! "The SPICE Book", ch. 5), and level 3, the semi-empirical short-channel
//! model ([`crate::mos3`]).
//!
//! The channel is evaluated for an n-channel device in terms of `vgs`,
//! `vds` and `vbs`; a p-channel device negates every voltage and current
//! ([`Channel::sign`]). The device is symmetric: with `vds < 0` drain and
//! source swap roles. Bulk junctions, series resistances and overlap
//! capacitances become hidden elements (`Circuit::for_analysis`); the
//! channel current and the Meyer gate capacitances live here.

use crate::circuit::{ZERO_CELSIUS_K, junction_at, silicon_gap, thermal_voltage};
use serde::{Deserialize, Serialize};

/// n- or p-channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    N,
    P,
}

impl Channel {
    /// `+1` for n-channel, `−1` for p-channel.
    pub fn sign(self) -> f64 {
        match self {
            Self::N => 1.0,
            Self::P => -1.0,
        }
    }
}

/// Vacuum permittivity (F/m) as SPICE simulators have long used it
/// (8.854214871e-12, 3·10⁻⁶ above the SI value). Oxide capacitances and
/// the level-3 coefficients follow it, so model cards extracted with
/// those simulators reproduce exactly (checked against ngspice, run as a
/// black box).
pub const EPS0: f64 = 8.854_214_871e-12;

/// Permittivity of silicon dioxide (F/m): 3.9 · ε0.
pub const EPS_OX: f64 = 3.9 * EPS0;

/// Permittivity of silicon (F/m): 11.7 · ε0.
pub const EPS_SI: f64 = 11.7 * EPS0;

/// Oxide thickness a level-3 model assumes without `TOX` (m).
pub const LEVEL3_TOX: f64 = 1e-7;

/// MOSFET model parameters with their SPICE names and defaults. `level`
/// 1 uses the parameters up to `ld`; level 3 has no `lambda` and adds
/// `theta` … `nsub`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MosModel {
    pub channel: Channel,
    /// Model level (`LEVEL`): 1 or 3.
    pub level: u8,
    /// Zero-bias threshold voltage (V, `VTO`; negative for an enhancement
    /// p-channel device).
    pub vto: f64,
    /// Transconductance parameter (A/V², `KP`). `None`: `U0·Cox` when `TOX`
    /// is given, else 2e-5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kp: Option<f64>,
    /// Body-effect coefficient (√V, `GAMMA`) and surface potential (V,
    /// `PHI`).
    pub gamma: f64,
    pub phi: f64,
    /// Channel-length modulation (1/V, `LAMBDA`).
    pub lambda: f64,
    /// Drain and source ohmic resistances (Ω, `RD`, `RS`).
    pub rd: f64,
    pub rs: f64,
    /// Zero-bias bulk-drain / bulk-source junction capacitances (F, `CBD`,
    /// `CBS`); when 0, `CJ` times the drain / source area is used.
    pub cbd: f64,
    pub cbs: f64,
    /// Bulk junction saturation current (A, `IS`) and potential (V, `PB`).
    pub is: f64,
    pub pb: f64,
    /// Gate-source, gate-drain (per metre of width) and gate-bulk (per
    /// metre of length) overlap capacitances (F/m, `CGSO`, `CGDO`, `CGBO`).
    pub cgso: f64,
    pub cgdo: f64,
    pub cgbo: f64,
    /// Bulk junction capacitance per area (F/m², `CJ`), its grading
    /// coefficient (`MJ`) and the forward-bias coefficient (`FC`).
    pub cj: f64,
    pub mj: f64,
    pub fc: f64,
    /// Gate-oxide thickness (m, `TOX`). `None`: no gate-oxide (Meyer)
    /// capacitance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tox: Option<f64>,
    /// Surface mobility (cm²/V·s, `U0`), used for `KP` when only `TOX` is
    /// given.
    pub u0: f64,
    /// Lateral diffusion (m, `LD`): the effective length is `L − 2·LD`.
    pub ld: f64,
    /// Drain and source diffusion sheet resistance (Ω/□, `RSH`), times the
    /// instance's `NRD`/`NRS` squares where `RD`/`RS` are 0.
    pub rsh: f64,
    /// Level 3: mobility modulation (1/V, `THETA`).
    pub theta: f64,
    /// Level 3: static feedback, i.e. drain-induced barrier lowering
    /// (`ETA`).
    pub eta: f64,
    /// Level 3: saturation field factor of the channel-length modulation
    /// (`KAPPA`).
    pub kappa: f64,
    /// Level 3: carrier saturation velocity (m/s, `VMAX`); 0: none.
    pub vmax: f64,
    /// Level 3: narrow-width effect on the threshold (`DELTA`).
    pub delta: f64,
    /// Level 3: fast surface state density (cm⁻², `NFS`); 0: no weak
    /// inversion.
    pub nfs: f64,
    /// Level 3: metallurgical junction depth (m, `XJ`).
    pub xj: f64,
    /// Level 3: substrate doping (cm⁻³, `NSUB`); 0: none (no short-channel
    /// or channel-length modulation terms).
    pub nsub: f64,
    /// Flicker noise coefficient and drain-current exponent (`KF`, `AF`).
    pub kf: f64,
    pub af: f64,
}

impl MosModel {
    pub const DEFAULT: MosModel = MosModel {
        channel: Channel::N,
        vto: 0.0,
        kp: None,
        gamma: 0.0,
        phi: 0.6,
        lambda: 0.0,
        rd: 0.0,
        rs: 0.0,
        cbd: 0.0,
        cbs: 0.0,
        is: 1e-14,
        pb: 0.8,
        cgso: 0.0,
        cgdo: 0.0,
        cgbo: 0.0,
        cj: 0.0,
        mj: 0.5,
        fc: 0.5,
        tox: None,
        u0: 600.0,
        ld: 0.0,
        level: 1,
        rsh: 0.0,
        theta: 0.0,
        eta: 0.0,
        kappa: 0.2,
        vmax: 0.0,
        delta: 0.0,
        nfs: 0.0,
        xj: 0.0,
        nsub: 0.0,
        kf: 0.0,
        af: 1.0,
    };

    /// The oxide thickness in use (m): `TOX`, or for level 3 its default.
    fn tox_in_use(&self) -> Option<f64> {
        self.tox.or((self.level == 3).then_some(LEVEL3_TOX))
    }

    /// Gate-oxide capacitance per area (F/m²), 0 without `TOX` (level 1;
    /// level 3 assumes [`LEVEL3_TOX`]).
    pub fn cox(&self) -> f64 {
        self.tox_in_use().map_or(0.0, |t| EPS_OX / t)
    }

    /// Oxide capacitance per area (F/m²) of the flicker noise law: like
    /// [`MosModel::cox`], with a 100 nm oxide where no `TOX` is given.
    pub fn noise_cox(&self) -> f64 {
        EPS_OX / self.tox.unwrap_or(LEVEL3_TOX)
    }

    /// The transconductance parameter actually used (A/V²).
    pub fn kp(&self) -> f64 {
        self.kp.unwrap_or_else(|| match self.tox_in_use() {
            // U0 is in cm²/V·s.
            Some(_) => self.u0 * 1e-4 * self.cox(),
            None => 2e-5,
        })
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let within = |v: f64, lo: f64, hi: f64, what: &str| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(format!("{what} must be in {lo}..={hi}, got {v}"))
            }
        };
        if !matches!(self.level, 1 | 3) {
            return Err(format!("MOSFET level must be 1 or 3, got {}", self.level));
        }
        within(self.vto, -1e3, 1e3, "threshold voltage VTO (V)")?;
        if let Some(kp) = self.kp {
            within(kp, 1e-15, 1e3, "transconductance KP (A/V²)")?;
        }
        within(self.gamma, 0.0, 100.0, "body effect GAMMA (√V)")?;
        within(self.phi, 0.01, 10.0, "surface potential PHI (V)")?;
        within(
            self.lambda,
            0.0,
            10.0,
            "channel-length modulation LAMBDA (1/V)",
        )?;
        for (v, what) in [(self.rd, "RD"), (self.rs, "RS")] {
            within(v, 0.0, 1e9, &format!("resistance {what} (Ω)"))?;
        }
        for (v, what) in [
            (self.cbd, "CBD (F)"),
            (self.cbs, "CBS (F)"),
            (self.cgso, "CGSO (F/m)"),
            (self.cgdo, "CGDO (F/m)"),
            (self.cgbo, "CGBO (F/m)"),
            (self.cj, "CJ (F/m²)"),
        ] {
            within(v, 0.0, 1.0, &format!("capacitance {what}"))?;
        }
        within(self.is, 1e-30, 1.0, "junction saturation current IS (A)")?;
        within(self.pb, 0.01, 10.0, "junction potential PB (V)")?;
        within(self.mj, 0.01, 0.99, "grading coefficient MJ")?;
        within(self.fc, 0.0, 0.95, "capacitance coefficient FC")?;
        if let Some(tox) = self.tox {
            within(tox, 1e-10, 1e-3, "oxide thickness TOX (m)")?;
        }
        within(self.u0, 1e-3, 1e6, "mobility U0 (cm²/V·s)")?;
        within(self.ld, 0.0, 1.0, "lateral diffusion LD (m)")?;
        within(self.rsh, 0.0, 1e9, "sheet resistance RSH (Ω)")?;
        within(self.theta, 0.0, 100.0, "mobility modulation THETA (1/V)")?;
        within(self.eta, 0.0, 100.0, "static feedback ETA")?;
        within(self.kappa, 0.0, 100.0, "saturation field factor KAPPA")?;
        within(self.vmax, 0.0, 1e9, "saturation velocity VMAX (m/s)")?;
        within(self.delta, 0.0, 100.0, "width effect DELTA")?;
        within(self.nfs, 0.0, 1e15, "fast surface states NFS (cm⁻²)")?;
        within(self.xj, 0.0, 1e-3, "junction depth XJ (m)")?;
        if self.nsub != 0.0 {
            within(self.nsub, 1e10, 1e22, "substrate doping NSUB (cm⁻³)")?;
        }
        crate::circuit::validate_flicker(self.kf, self.af)?;
        within(self.kp(), 1e-15, 1e3, "transconductance KP (A/V²)")
    }

    /// Parameters at `temp_c` for values given at `tnom_c`: `KP` scales as
    /// `(T/Tnom)^−1.5` (mobility), `PHI` follows the band gap
    /// `PHI(T) = PHI·T/Tnom − 3·Vt·ln(T/Tnom) − Eg(Tnom)·T/Tnom + Eg(T)`,
    /// the threshold moves with the built-in potential
    /// `Vbi(T) = Vbi + (PHI(T) − PHI)/2 + s·(Eg(Tnom) − Eg(T))/2` in the
    /// n-channel frame (`s·VTO = Vbi + GAMMA·√PHI`, `s` = +1 for n-channel
    /// and −1 for p-channel), `IS` follows
    /// `exp(Eg(Tnom)/Vt(Tnom) − Eg(T)/Vt(T))` and the bulk junctions use the
    /// diode junction law. `U0` (used by the level-3 velocity saturation)
    /// scales like `KP`.
    pub fn at_temperature(&self, temp_c: f64, tnom_c: f64) -> MosModel {
        if temp_c == tnom_c {
            return *self;
        }
        let (t, t0) = (temp_c + ZERO_CELSIUS_K, tnom_c + ZERO_CELSIUS_K);
        let ratio = t / t0;
        let (eg, eg0) = (silicon_gap(t), silicon_gap(t0));
        let phi = self.phi * ratio - 3.0 * thermal_voltage(temp_c) * ratio.ln() - eg0 * ratio + eg;
        let p = self.channel.sign();
        let vbi = p * self.vto - self.gamma * self.phi.sqrt();
        // The band-gap term moves the built-in potential the same way in
        // both channel types (in the n-channel frame it changes sign for
        // p-channel), as ngspice, run as a black box, shows.
        let vbi_t = vbi + (phi - self.phi) / 2.0 + p * (eg0 - eg) / 2.0;
        let vto = p * (vbi_t + self.gamma * phi.max(0.0).sqrt());
        let is = self.is * (eg0 / thermal_voltage(tnom_c) - eg / thermal_voltage(temp_c)).exp();
        let junction = |cj: f64| junction_at(self.pb, cj, self.mj, temp_c, tnom_c);
        let (pb, _) = junction(0.0);
        MosModel {
            vto,
            kp: Some(self.kp() * ratio.powf(-1.5)),
            u0: self.u0 * ratio.powf(-1.5),
            phi,
            is,
            pb,
            cbd: junction(self.cbd).1,
            cbs: junction(self.cbs).1,
            cj: junction(self.cj).1,
            ..*self
        }
    }
}

impl Default for MosModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Instance geometry: channel width and drawn length (m) and the drain /
/// source diffusion areas (m², for `CJ`). SPICE defaults: 100 µm, 0 m².
/// `nrd`/`nrs`: drain and source diffusion length in squares of `RSH`
/// (default 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MosGeometry {
    pub w: f64,
    pub l: f64,
    pub ad: f64,
    #[serde(rename = "as")]
    pub as_: f64,
    pub nrd: f64,
    pub nrs: f64,
}

impl MosGeometry {
    pub const DEFAULT: MosGeometry = MosGeometry {
        w: 100e-6,
        l: 100e-6,
        ad: 0.0,
        as_: 0.0,
        nrd: 1.0,
        nrs: 1.0,
    };

    pub(crate) fn validate(&self, m: &MosModel) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !ok(self.w, 1e-9, 1.0) || !ok(self.l, 1e-9, 1.0) {
            return Err(format!(
                "channel width W and length L must be in 1e-9..=1 m, got W={} L={}",
                self.w, self.l
            ));
        }
        if !ok(self.ad, 0.0, 1.0) || !ok(self.as_, 0.0, 1.0) {
            return Err(format!(
                "diffusion areas AD/AS must be in 0..=1 m², got AD={} AS={}",
                self.ad, self.as_
            ));
        }
        if !ok(self.nrd, 0.0, 1e6) || !ok(self.nrs, 0.0, 1e6) {
            return Err(format!(
                "diffusion squares NRD/NRS must be in 0..=1e6, got NRD={} NRS={}",
                self.nrd, self.nrs
            ));
        }
        if self.leff(m) < 1e-9 {
            return Err(format!(
                "effective channel length L − 2·LD = {:e} m is not positive",
                self.leff(m)
            ));
        }
        Ok(())
    }

    /// Effective channel length `L − 2·LD` (m).
    pub fn leff(&self, m: &MosModel) -> f64 {
        self.l - 2.0 * m.ld
    }

    /// `KP·W/Leff` (A/V²).
    pub fn beta(&self, m: &MosModel) -> f64 {
        m.kp() * self.w / self.leff(m)
    }

    /// Drain and source series resistances (Ω): `RD`/`RS`, or where those
    /// are 0, `RSH` times `NRD`/`NRS`.
    pub fn series_resistances(&self, m: &MosModel) -> (f64, f64) {
        let pick = |r: f64, squares: f64| if r > 0.0 { r } else { m.rsh * squares };
        (pick(m.rd, self.nrd), pick(m.rs, self.nrs))
    }
}

impl Default for MosGeometry {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Channel current (drain to source, n-channel frame) and its derivatives
/// with respect to `vgs`, `vds` and `vbs`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MosDc {
    pub ids: f64,
    pub gm: f64,
    pub gds: f64,
    pub gmbs: f64,
}

/// `√(PHI − vbs)` and its derivative; for a forward-biased bulk
/// (`vbs > 0`) the smooth continuation `√PHI / (1 + vbs/(2·PHI))`, which
/// matches value and slope at 0 and stays positive.
pub(crate) fn body_root(vbs: f64, phi: f64) -> (f64, f64) {
    if vbs <= 0.0 {
        let s = (phi - vbs).sqrt();
        (s, -0.5 / s)
    } else {
        let d = 1.0 + vbs / (2.0 * phi);
        let s0 = phi.sqrt();
        (s0 / d, -s0 / (2.0 * phi * d * d))
    }
}

/// Threshold voltage (n-channel frame) at `vbs` and `∂vth/∂vbs`.
pub fn threshold(vbs: f64, m: &MosModel) -> (f64, f64) {
    let (s, ds) = body_root(vbs, m.phi);
    let vto = m.channel.sign() * m.vto;
    (vto + m.gamma * (s - m.phi.sqrt()), m.gamma * ds)
}

/// Forward-mode (`vds ≥ 0`) Shichman-Hodges current.
fn level1(vgs: f64, vds: f64, vbs: f64, m: &MosModel, beta: f64) -> MosDc {
    let (vth, dvth) = threshold(vbs, m);
    let vgst = vgs - vth;
    if vgst <= 0.0 {
        return MosDc::default();
    }
    let clm = 1.0 + m.lambda * vds;
    let (ids, gm, gds) = if vgst <= vds {
        // Saturation.
        let i0 = 0.5 * beta * vgst * vgst;
        (i0 * clm, beta * vgst * clm, i0 * m.lambda)
    } else {
        // Linear (triode) region.
        let i0 = beta * (vgst - 0.5 * vds) * vds;
        (
            i0 * clm,
            beta * vds * clm,
            beta * (vgst - vds) * clm + i0 * m.lambda,
        )
    };
    MosDc {
        ids,
        gm,
        gds,
        gmbs: -gm * dvth,
    }
}

/// Forward-mode (`vds ≥ 0`) evaluation of either level: the channel
/// current, and the `von` and saturation voltage the Meyer capacitances
/// use.
fn forward(
    vgs: f64,
    vds: f64,
    vbs: f64,
    m: &MosModel,
    g: &MosGeometry,
    vt: f64,
) -> crate::mos3::Forward {
    if m.level == 3 {
        return crate::mos3::forward(vgs, vds, vbs, m, g, vt);
    }
    let von = threshold(vbs, m).0;
    crate::mos3::Forward {
        dc: level1(vgs, vds, vbs, m, g.beta(m)),
        von,
        vdsat: (vgs - von).max(0.0),
    }
}

/// Channel current at `vgs`, `vds`, `vbs` (n-channel frame) for thermal
/// voltage `vt`. With `vds < 0` the device is evaluated with drain and
/// source swapped.
pub fn dc(vgs: f64, vds: f64, vbs: f64, m: &MosModel, g: &MosGeometry, vt: f64) -> MosDc {
    if vds >= 0.0 {
        return forward(vgs, vds, vbs, m, g, vt).dc;
    }
    // Reverse: f(vgd, vsd, vbd) flows from source to drain.
    let f = forward(vgs - vds, -vds, vbs - vds, m, g, vt).dc;
    MosDc {
        ids: -f.ids,
        gm: -f.gm,
        gds: f.gm + f.gds + f.gmbs,
        gmbs: -f.gmbs,
    }
}

/// Smallest saturation voltage the Meyer capacitances use (V). Near
/// threshold `vgs − vth` tends to 0, which would make the split between
/// `cgs` and `cgd` jump between its linear-region and saturation values at
/// the smallest `vds`; the floor keeps it continuous in `vds` (and agrees
/// with ngspice, run as a black box).
pub const MEYER_VDSAT_MIN: f64 = 0.025;

/// Meyer channel capacitances above threshold `[cgs, cgd]` / `Cox·W·L`·3/2
/// for saturation voltage `vdsat` and `vds ≥ 0`.
fn meyer_on(vdsat: f64, vds: f64) -> [f64; 2] {
    if vds >= vdsat {
        [1.0, 0.0]
    } else {
        let d = 2.0 * vdsat - vds;
        let (a, b) = ((vdsat - vds) / d, vdsat / d);
        [1.0 - a * a, 1.0 - b * b]
    }
}

/// Meyer gate capacitances `[cgs, cgd, cgb]` (F) at gate-source and
/// gate-drain voltages `vgs`, `vgd` and bulk-source voltage `vbs`
/// (n-channel frame), for a total oxide capacitance `cox_total`
/// (`Cox·W·Leff`). Below `von` (the threshold, for level 3 with weak
/// inversion above it) the gate couples to the bulk; over the last `PHI/2`
/// before it the channel capacitances ramp up linearly to their value
/// there, so they are continuous. The split between source and drain
/// uses the model's saturation voltage.
pub fn meyer(
    [vgs, vgd, vbs]: [f64; 3],
    m: &MosModel,
    g: &MosGeometry,
    vt: f64,
    cox_total: f64,
) -> [f64; 3] {
    if cox_total <= 0.0 {
        return [0.0; 3];
    }
    let vds = vgs - vgd;
    // The source side is the lower of the two diffusion potentials.
    let (vgx, vds_f, vbx, swapped) = if vds >= 0.0 {
        (vgs, vds, vbs, false)
    } else {
        (vgd, -vds, vbs - vds, true)
    };
    let on = forward(vgx, vds_f, vbx, m, g, vt);
    let vgst = vgx - on.von;
    let phi = m.phi;
    let two_thirds = 2.0 / 3.0 * cox_total;
    let [on_s, on_d] = meyer_on(on.vdsat.max(MEYER_VDSAT_MIN), vds_f);
    let [cs, cd, cb] = if vgst <= -phi {
        [0.0, 0.0, cox_total]
    } else if vgst <= -phi / 2.0 {
        [0.0, 0.0, -vgst * cox_total / phi]
    } else if vgst <= 0.0 {
        let ramp = two_thirds * (1.0 + 2.0 * vgst / phi);
        [ramp * on_s, ramp * on_d, -vgst * cox_total / phi]
    } else {
        [two_thirds * on_s, two_thirds * on_d, 0.0]
    };
    if swapped { [cd, cs, cb] } else { [cs, cd, cb] }
}

/// Newton step limiting for the channel voltages `(vgs, vds, vbs)`: each
/// moves at most `0.5 V + half its previous magnitude` per iteration, so a
/// large gate or drain swing is approached in a few damped steps.
pub fn limit(new: [f64; 3], old: [f64; 3]) -> ([f64; 3], bool) {
    let mut out = new;
    let mut limited = false;
    for (o, (n, p)) in out.iter_mut().zip(new.iter().zip(old.iter())) {
        let max = 0.5 + 0.5 * p.abs();
        if (n - p).abs() > max {
            *o = p + max.copysign(n - p);
            limited = true;
        }
    }
    (out, limited)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VT: f64 = 0.025_852;

    /// A geometry with `beta(m) == beta` (L = 1 µm).
    fn geo(m: &MosModel, beta: f64) -> MosGeometry {
        MosGeometry {
            w: beta * 1e-6 / m.kp(),
            l: 1e-6,
            ..MosGeometry::DEFAULT
        }
    }

    fn model() -> MosModel {
        MosModel {
            vto: 0.8,
            kp: Some(50e-6),
            gamma: 0.45,
            phi: 0.65,
            lambda: 0.03,
            tox: Some(20e-9),
            ..MosModel::DEFAULT
        }
    }

    #[test]
    fn derivatives_match_finite_differences_in_every_region() {
        let m = model();
        let g = geo(&m, 1e-3);
        let h = 1e-6;
        for vgs in [-1.0, 0.5, 0.9, 1.5, 3.0, 5.0] {
            for vds in [-4.0, -1.0, -0.05, 0.0, 0.05, 0.4, 1.0, 4.0] {
                for vbs in [-3.0, -0.5, 0.0, 0.3] {
                    let d = dc(vgs, vds, vbs, &m, &g, VT);
                    let fd = |dg: f64, dd: f64, db: f64| {
                        (dc(vgs + dg, vds + dd, vbs + db, &m, &g, VT).ids
                            - dc(vgs - dg, vds - dd, vbs - db, &m, &g, VT).ids)
                            / (2.0 * h)
                    };
                    let tol = |g: f64| 1e-5 * g.abs() + 1e-9;
                    // Region boundaries have a kink in the slope; skip
                    // points within h of one.
                    let (vth, _) = threshold(vbs.min(vbs - vds), &m);
                    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
                    if near(vgs - vth, vds.abs()) || near(vgs - threshold(vbs, &m).0, 0.0) {
                        continue;
                    }
                    assert!(d.ids.is_finite());
                    assert!(
                        (fd(h, 0.0, 0.0) - d.gm).abs() <= tol(d.gm),
                        "gm {vgs} {vds} {vbs}"
                    );
                    assert!(
                        (fd(0.0, h, 0.0) - d.gds).abs() <= tol(d.gds),
                        "gds {vgs} {vds} {vbs}: {} vs {}",
                        fd(0.0, h, 0.0),
                        d.gds
                    );
                    assert!(
                        (fd(0.0, 0.0, h) - d.gmbs).abs() <= tol(d.gmbs),
                        "gmbs {vgs} {vds} {vbs}"
                    );
                }
            }
        }
    }

    #[test]
    fn square_law_saturation_and_symmetry() {
        let m = MosModel {
            vto: 1.0,
            kp: Some(2e-5),
            ..MosModel::DEFAULT
        };
        let beta = m.kp() * 10.0;
        let g = geo(&m, beta);
        // Saturation: beta/2 · (vgs − vto)².
        let d = dc(3.0, 5.0, 0.0, &m, &g, VT);
        assert!((d.ids - 0.5 * beta * 4.0).abs() < 1e-15);
        // Off below threshold.
        assert_eq!(dc(0.9, 5.0, 0.0, &m, &g, VT).ids, 0.0);
        // Swapping drain and source reverses the current exactly.
        let (vg, vd, vs) = (3.0, 0.3, 1.0);
        let fwd = dc(vg - vd, vs - vd, 0.0 - vd, &m, &g, VT).ids;
        let rev = dc(vg - vs, vd - vs, 0.0 - vs, &m, &g, VT).ids;
        assert!((fwd + rev).abs() < 1e-18, "{fwd} {rev}");
        // A p-channel device in its own frame is the n-channel device.
        let p = MosModel {
            channel: Channel::P,
            vto: -1.0,
            ..m
        };
        assert_eq!(dc(3.0, 5.0, 0.0, &p, &g, VT), d);
    }

    #[test]
    fn meyer_capacitances_are_continuous_and_bounded() {
        let m = model();
        let cox = 1e-12;
        let g = geo(&m, 1e-3);
        let meyer = |vgs: f64, vgd: f64, vbs: f64, m: &MosModel, cox: f64| {
            meyer([vgs, vgd, vbs], m, &g, VT, cox)
        };
        let mut last = meyer(-5.0, -5.0, 0.0, &m, cox);
        assert_eq!(last, [0.0, 0.0, cox]);
        // Sweep vgs at a fixed vds: no jumps larger than the step allows.
        for k in -5000..=5000 {
            let vgs = k as f64 * 1e-3;
            let c = meyer(vgs, vgs - 1.0, 0.0, &m, cox);
            for (a, b) in c.iter().zip(&last) {
                assert!(
                    (a - b).abs() < 0.01 * cox,
                    "jump at vgs={vgs}: {c:?} {last:?}"
                );
                assert!((0.0..=cox).contains(a));
            }
            last = c;
        }
        // Saturation: 2/3 Cox to the source; vds = 0: half each.
        assert!((meyer(5.0, -1.0, 0.0, &m, cox)[0] - 2.0 / 3.0 * cox).abs() < 1e-24);
        let c = meyer(3.0, 3.0, 0.0, &m, cox);
        assert!((c[0] - c[1]).abs() < 1e-24 && (c[0] - 0.5 * cox).abs() < 1e-24);
    }

    #[test]
    fn nominal_temperature_changes_nothing_and_heat_lowers_kp_and_vto() {
        let m = model();
        assert_eq!(m.at_temperature(27.0, 27.0), m);
        let hot = m.at_temperature(100.0, 27.0);
        assert!(hot.kp() < m.kp());
        assert!(hot.vto < m.vto, "{}", hot.vto);
        assert!(hot.is > m.is && hot.validate().is_ok());
        // A p-channel threshold moves the other way (towards zero too).
        let p = MosModel {
            channel: Channel::P,
            vto: -0.8,
            ..m
        };
        assert!(p.at_temperature(100.0, 27.0).vto > p.vto);
    }

    #[test]
    fn kp_defaults_to_mobility_times_oxide_capacitance() {
        let m = MosModel {
            tox: Some(1e-7),
            ..MosModel::DEFAULT
        };
        assert!((m.kp() - 600e-4 * EPS_OX / 1e-7).abs() < 1e-12);
        assert_eq!(MosModel::DEFAULT.kp(), 2e-5);
    }

    #[test]
    fn limiting_damps_large_steps_only() {
        assert_eq!(limit([0.1, 0.2, 0.0], [0.0; 3]), ([0.1, 0.2, 0.0], false));
        let (v, lim) = limit([10.0, -10.0, 0.0], [0.0; 3]);
        assert!(lim && v == [0.5, -0.5, 0.0]);
    }
}
