//! MNA system assembly. Unknown vector layout: node voltages for nodes
//! `1..N` followed by one branch current per voltage source / inductor.
//!
//! Nonlinear devices are linearised around the current Newton iterate
//! (`guess`); `.ac` uses a complex-valued system linearised at the operating
//! point.

use crate::analysis::IntegrationMethod;
use crate::circuit::{Circuit, DiodeModel, ElementKind, NodeId};
use crate::error::Result;
use cc_math::complex::Complex;
use cc_math::linalg::{Scalar, SparseBuilder};
use cc_math::sparse::LuCache;
use std::cell::RefCell;

/// Conductance added from every node to ground (as in classic SPICE) so that
/// nodes connected only through capacitors stay solvable at DC. The same
/// value is placed across every junction.
pub const GMIN: f64 = 1e-12;

/// Unknown layout of one analysis, plus the linear-solver state it carries
/// from solve to solve (one `Layout` per analysis run, never shared).
pub struct Layout {
    pub nodes: usize,
    /// Branch index (into the unknown vector) per element, if any.
    pub branch: Vec<Option<usize>>,
    /// Branch index of the controlling element of `F`/`H` sources.
    pub ctrl_branch: Vec<Option<usize>>,
    pub size: usize,
    /// Sparse pivot order reused across Newton iterations and time steps
    /// (D22). Interior mutability keeps the solver signatures unchanged; the
    /// cell lives and dies with this analysis.
    pub lu: RefCell<LuCache<f64>>,
}

impl Layout {
    pub fn new(c: &Circuit) -> Self {
        let nodes = c.node_count().saturating_sub(1);
        let mut next = nodes;
        let branch = c
            .elements()
            .iter()
            .map(|e| {
                if e.kind.has_branch() {
                    let b = next;
                    next += 1;
                    Some(b)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let ctrl_branch = c
            .elements()
            .iter()
            .map(|e| {
                let name = e.kind.ctrl_element()?.trim().to_ascii_lowercase();
                let ci = c.elements().iter().position(|x| x.name == name)?;
                branch.get(ci).copied().flatten()
            })
            .collect();
        Self {
            nodes,
            branch,
            ctrl_branch,
            size: next,
            lu: RefCell::new(LuCache::new()),
        }
    }
}

pub fn idx(n: NodeId) -> Option<usize> {
    n.0.checked_sub(1)
}

/// Per-element reactive state carried between time steps.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReactiveState {
    pub v: f64,
    pub i: f64,
}

pub enum Mode<'a> {
    /// DC operating point at source time `t`.
    Dc {
        t: f64,
        /// Source value overrides (element index, value) for `.dc` sweeps.
        overrides: &'a [(usize, f64)],
        /// Extra node-to-ground conductance (gmin stepping), normally 0.
        gshunt: f64,
        /// Multiplier on all independent sources (source stepping), normally 1.
        source_scale: f64,
        /// Nodes held at a voltage (`.ic` without `uic`): (unknown, volts).
        clamps: &'a [(usize, f64)],
    },
    /// One transient step of size `h` ending at time `t`.
    Tran {
        t: f64,
        h: f64,
        method: IntegrationMethod,
        state: &'a [ReactiveState],
    },
}

impl<'a> Mode<'a> {
    pub fn dc(t: f64, overrides: &'a [(usize, f64)], clamps: &'a [(usize, f64)]) -> Mode<'a> {
        Mode::Dc {
            t,
            overrides,
            gshunt: 0.0,
            source_scale: 1.0,
            clamps,
        }
    }
}

/// Conductance (S) that holds an `.ic` node during the operating point: a
/// 1 µΩ Norton source, stiff next to any real circuit impedance.
pub const CLAMP_G: f64 = 1e6;

pub struct System {
    pub matrix: SparseBuilder,
    pub rhs: Vec<f64>,
    /// True if any junction voltage was limited (iteration not converged).
    pub limited: bool,
}

fn stamp_g<T: Scalar>(
    m: &mut SparseBuilder<T>,
    a: Option<usize>,
    b: Option<usize>,
    g: T,
) -> Result<()> {
    if let Some(a) = a {
        m.add(a, a, g)?;
    }
    if let Some(b) = b {
        m.add(b, b, g)?;
    }
    if let (Some(a), Some(b)) = (a, b) {
        let neg = T::ZERO - g;
        m.add(a, b, neg)?;
        m.add(b, a, neg)?;
    }
    Ok(())
}

fn add_rhs<T: Scalar>(rhs: &mut [T], i: Option<usize>, v: T) {
    if let Some(slot) = i.and_then(|i| rhs.get_mut(i)) {
        slot.add_assign(v);
    }
}

fn stamp_branch<T: Scalar + From<f64>>(
    m: &mut SparseBuilder<T>,
    a: Option<usize>,
    b: Option<usize>,
    k: usize,
) -> Result<()> {
    let (one, minus) = (T::from(1.0), T::from(-1.0));
    if let Some(a) = a {
        m.add(a, k, one)?;
        m.add(k, a, one)?;
    }
    if let Some(b) = b {
        m.add(b, k, minus)?;
        m.add(k, b, minus)?;
    }
    Ok(())
}

/// Stamps the linear controlled sources (`E`, `G`, `F`, `H`) of element
/// `ei`; returns false for other kinds.
fn stamp_controlled<T: Scalar + From<f64>>(
    m: &mut SparseBuilder<T>,
    layout: &Layout,
    ei: usize,
    kind: &ElementKind,
    (a, b): (Option<usize>, Option<usize>),
) -> Result<bool> {
    let branch = layout.branch.get(ei).copied().flatten();
    let ctrl_branch = layout.ctrl_branch.get(ei).copied().flatten();
    let add = |m: &mut SparseBuilder<T>, r: Option<usize>, c: Option<usize>, v: f64| match (r, c) {
        (Some(r), Some(c)) => m.add(r, c, T::from(v)),
        _ => Ok(()),
    };
    match kind {
        ElementKind::Vcvs { gain, ctrl } => {
            let Some(k) = branch else { return Ok(true) };
            stamp_branch(m, a, b, k)?;
            add(m, Some(k), idx(ctrl.0), -gain)?;
            add(m, Some(k), idx(ctrl.1), *gain)?;
        }
        ElementKind::Vccs { gm, ctrl } => {
            let (cp, cn) = (idx(ctrl.0), idx(ctrl.1));
            add(m, a, cp, *gm)?;
            add(m, a, cn, -gm)?;
            add(m, b, cp, -gm)?;
            add(m, b, cn, *gm)?;
        }
        ElementKind::Cccs { gain, .. } => {
            add(m, a, ctrl_branch, *gain)?;
            add(m, b, ctrl_branch, -gain)?;
        }
        ElementKind::Ccvs { r, .. } => {
            let Some(k) = branch else { return Ok(true) };
            stamp_branch(m, a, b, k)?;
            add(m, Some(k), ctrl_branch, -r)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Companion-model coefficients `(geq, ieq)` for a capacitor.
pub fn cap_companion(c: f64, h: f64, method: IntegrationMethod, s: ReactiveState) -> (f64, f64) {
    match method {
        IntegrationMethod::BackwardEuler => {
            let g = c / h;
            (g, g * s.v)
        }
        IntegrationMethod::Trapezoidal => {
            let g = 2.0 * c / h;
            (g, g * s.v + s.i)
        }
    }
}

/// Critical voltage above which junction voltage steps are limited. `vt` is
/// the thermal voltage kT/q at the circuit temperature.
fn vcrit(model: &DiodeModel, vt: f64) -> f64 {
    let nvt = model.n * vt;
    nvt * (nvt / (std::f64::consts::SQRT_2 * model.is)).ln()
}

/// Limits a proposed junction voltage step to keep the exponential well
/// behaved (logarithmic damping above the critical voltage, as described in
/// L. W. Nagel's SPICE2 thesis, 1975). Returns `(voltage, limited)`.
pub fn limit_junction(vnew: f64, vold: f64, model: &DiodeModel, vt: f64) -> (f64, bool) {
    let nvt = model.n * vt;
    let vc = vcrit(model, vt);
    // In breakdown the current is the same exponential in -(vd + knee):
    // limit that reflected voltage the same way.
    if let Some(knee) = breakdown_knee(model, vt)
        && vnew < 0.0
    {
        let (u, limited) = limit_exponential(-(vnew + knee), -(vold + knee), nvt, vc);
        if limited {
            return (-(u + knee), true);
        }
    }
    limit_exponential(vnew, vold, nvt, vc)
}

/// The SPICE2 step limit for one exponential `exp(v / nvt)` with critical
/// voltage `vc`.
fn limit_exponential(vnew: f64, vold: f64, nvt: f64, vc: f64) -> (f64, bool) {
    if vnew > vc && (vnew - vold).abs() > 2.0 * nvt {
        let v = if vold > 0.0 {
            let arg = 1.0 + (vnew - vold) / nvt;
            if arg > 0.0 { vold + nvt * arg.ln() } else { vc }
        } else {
            nvt * (vnew / nvt).ln()
        };
        (v, true)
    } else {
        (vnew, false)
    }
}

/// Junction current (A) above which the diode exponential is continued
/// linearly: far beyond any real device, so only wild Newton iterates reach
/// it. Expressed as a current rather than a fixed exponent because a cold
/// junction's tiny `IS` needs a larger exponent for ordinary currents.
const LINEAR_ABOVE_A: f64 = 1e20;

/// Diode current and small-signal conductance at junction voltage `vd`.
/// The exponential is continued linearly where the current would exceed
/// [`LINEAR_ABOVE_A`] (but never before `exp(80)` nor after `exp(700)`), to
/// stay finite.
/// `model.is` must already be the saturation current at the circuit
/// temperature (see `Circuit::at_temperature`) and `vt` is kT/q there.
pub fn diode_iv(vd: f64, model: &DiodeModel, vt: f64) -> (f64, f64) {
    let nvt = model.n * vt;
    let max_arg = (LINEAR_ABOVE_A / model.is).ln().clamp(80.0, 700.0);
    let (e, de) = exp_linear_above(vd / nvt, max_arg);
    let mut id = model.is * (e - 1.0) + GMIN * vd;
    let mut gd = model.is * de / nvt + GMIN;
    // Breakdown: a mirrored exponential that reaches IBV at -BV.
    if let Some(knee) = breakdown_knee(model, vt) {
        let (e, de) = exp_linear_above(-(vd + knee) / nvt, max_arg);
        id -= model.is * e;
        gd += model.is * de / nvt;
    }
    (id, gd)
}

/// `exp(arg)` and its derivative, continued linearly above `max_arg`.
fn exp_linear_above(arg: f64, max_arg: f64) -> (f64, f64) {
    if arg > max_arg {
        let em = max_arg.exp();
        (em * (1.0 + arg - max_arg), em)
    } else {
        let e = arg.exp();
        (e, e)
    }
}

/// Reverse voltage of the breakdown exponential's knee: `BV` moved so the
/// breakdown current `IS·exp(-(vd + knee)/(N·Vt))` is exactly `IBV` at
/// `vd = -BV`, i.e. `knee = BV - N·Vt·ln(IBV/IS)`. `None` without `BV`.
pub fn breakdown_knee(model: &DiodeModel, vt: f64) -> Option<f64> {
    model
        .bv
        .map(|bv| bv - model.n * vt * (model.ibv / model.is).ln())
}

/// Junction charge (C) and incremental capacitance (F) at junction voltage
/// `vd`: depletion charge with the SPICE2 forward-bias linearisation above
/// `FC·VJ`, plus the diffusion charge `TT·Id` (L. W. Nagel, SPICE2 thesis,
/// 1975; P. Antognetti, G. Massobrio, "Semiconductor Device Modeling with
/// SPICE", ch. 1). Continuous with a continuous derivative at `FC·VJ`.
pub fn diode_charge(vd: f64, model: &DiodeModel, vt: f64) -> (f64, f64) {
    let (cjo, vj, m, fc) = (model.cjo, model.vj, model.m, model.fc);
    let (mut q, mut cap) = (0.0, 0.0);
    if cjo > 0.0 {
        let fcv = fc * vj;
        if vd < fcv {
            let arg = 1.0 - vd / vj;
            let s = arg.powf(-m);
            q = cjo * vj * (1.0 - arg * s) / (1.0 - m);
            cap = cjo * s;
        } else {
            let f1 = vj * (1.0 - (1.0 - fc).powf(1.0 - m)) / (1.0 - m);
            let f2 = (1.0 - fc).powf(1.0 + m);
            let f3 = 1.0 - fc * (1.0 + m);
            q = cjo * (f1 + (f3 * (vd - fcv) + m / (2.0 * vj) * (vd * vd - fcv * fcv)) / f2);
            cap = cjo * (f3 + m * vd / vj) / f2;
        }
    }
    if model.tt > 0.0 {
        let (id, gd) = diode_iv(vd, model, vt);
        q += model.tt * id;
        cap += model.tt * gd;
    }
    (q, cap)
}

/// Charging current and its conductance at `vd` for one integration step
/// of size `h` from the previous state `s` (junction voltage and charging
/// current): the nonlinear-capacitor form of [`cap_companion`].
pub fn charge_companion(
    model: &DiodeModel,
    vt: f64,
    vd: f64,
    h: f64,
    method: IntegrationMethod,
    s: ReactiveState,
) -> (f64, f64) {
    let (q, cap) = diode_charge(vd, model, vt);
    let (q0, _) = diode_charge(s.v, model, vt);
    match method {
        IntegrationMethod::BackwardEuler => ((q - q0) / h, cap / h),
        IntegrationMethod::Trapezoidal => (2.0 * (q - q0) / h - s.i, 2.0 * cap / h),
    }
}

pub fn node_voltage(x: &[f64], n: NodeId) -> f64 {
    idx(n).and_then(|i| x.get(i).copied()).unwrap_or(0.0)
}

/// Assembles the real system for `mode`, linearising nonlinear devices around
/// `guess`. `junction` holds the last (limited) junction voltage per element
/// and is updated in place.
pub fn assemble(
    c: &Circuit,
    layout: &Layout,
    mode: &Mode<'_>,
    guess: &[f64],
    junction: &mut [f64],
) -> Result<System> {
    let mut m = SparseBuilder::new(layout.size);
    let mut rhs = vec![0.0; layout.size];
    let vt = c.thermal_voltage();
    let (t, gshunt, scale) = match mode {
        Mode::Dc {
            t,
            gshunt,
            source_scale,
            ..
        } => (*t, *gshunt, *source_scale),
        Mode::Tran { t, .. } => (*t, 0.0, 1.0),
    };
    for n in 0..layout.nodes {
        m.add(n, n, GMIN + gshunt)?;
    }
    if let Mode::Dc { clamps, .. } = mode {
        for &(n, v) in *clamps {
            m.add(n, n, CLAMP_G)?;
            if let Some(r) = rhs.get_mut(n) {
                *r += CLAMP_G * v * scale;
            }
        }
    }
    let mut limited = false;
    for (ei, e) in c.elements().iter().enumerate() {
        let (a, b) = (idx(e.nodes.0), idx(e.nodes.1));
        let branch = layout.branch.get(ei).copied().flatten();
        match &e.kind {
            ElementKind::Resistor { ohms } => stamp_g(&mut m, a, b, 1.0 / ohms)?,
            ElementKind::Capacitor { farads } => {
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    let (g, ieq) = cap_companion(*farads, *h, *method, s);
                    stamp_g(&mut m, a, b, g)?;
                    add_rhs(&mut rhs, a, ieq);
                    add_rhs(&mut rhs, b, -ieq);
                }
            }
            ElementKind::Inductor { henries } => {
                let Some(k) = branch else { continue };
                stamp_branch(&mut m, a, b, k)?;
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    match method {
                        IntegrationMethod::BackwardEuler => {
                            let r = henries / h;
                            m.add(k, k, -r)?;
                            add_rhs(&mut rhs, Some(k), -r * s.i);
                        }
                        IntegrationMethod::Trapezoidal => {
                            let r = 2.0 * henries / h;
                            m.add(k, k, -r)?;
                            add_rhs(&mut rhs, Some(k), -r * s.i - s.v);
                        }
                    }
                }
            }
            ElementKind::VoltageSource { wave } => {
                let Some(k) = branch else { continue };
                stamp_branch(&mut m, a, b, k)?;
                let v = source_value(mode, ei, wave.value_at(t)) * scale;
                add_rhs(&mut rhs, Some(k), v);
            }
            ElementKind::CurrentSource { wave } => {
                let i = source_value(mode, ei, wave.value_at(t)) * scale;
                add_rhs(&mut rhs, a, -i);
                add_rhs(&mut rhs, b, i);
            }
            ElementKind::Diode { model } => {
                let proposed = node_voltage(guess, e.nodes.0) - node_voltage(guess, e.nodes.1);
                let old = junction.get(ei).copied().unwrap_or(0.0);
                let (vd, lim) = limit_junction(proposed, old, model, vt);
                limited |= lim;
                if let Some(slot) = junction.get_mut(ei) {
                    *slot = vd;
                }
                let (mut id, mut gd) = diode_iv(vd, model, vt);
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                    && model.has_charge()
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    let (iq, gq) = charge_companion(model, vt, vd, *h, *method, s);
                    id += iq;
                    gd += gq;
                }
                let ieq = id - gd * vd;
                stamp_g(&mut m, a, b, gd)?;
                add_rhs(&mut rhs, a, -ieq);
                add_rhs(&mut rhs, b, ieq);
            }
            kind => {
                stamp_controlled(&mut m, layout, ei, kind, (a, b))?;
            }
        }
    }
    Ok(System {
        matrix: m,
        rhs,
        limited,
    })
}

fn source_value(mode: &Mode<'_>, ei: usize, at_t: f64) -> f64 {
    match mode {
        Mode::Dc { overrides, .. } => overrides
            .iter()
            .find(|(i, _)| *i == ei)
            .map_or(at_t, |(_, v)| *v),
        Mode::Tran { .. } => at_t,
    }
}

/// Complex small-signal system at angular frequency `omega`, linearised at
/// the operating point `op` (whose junction voltages are `junction`).
pub fn assemble_ac(
    c: &Circuit,
    layout: &Layout,
    omega: f64,
    junction: &[f64],
) -> Result<(SparseBuilder<Complex>, Vec<Complex>)> {
    let mut m = SparseBuilder::<Complex>::new(layout.size);
    let mut rhs = vec![Complex::ZERO; layout.size];
    for n in 0..layout.nodes {
        m.add(n, n, Complex::from(GMIN))?;
    }
    for (ei, e) in c.elements().iter().enumerate() {
        let (a, b) = (idx(e.nodes.0), idx(e.nodes.1));
        let branch = layout.branch.get(ei).copied().flatten();
        let excitation = e.ac.map_or(Complex::ZERO, |ac| {
            Complex::from_polar_deg(ac.magnitude, ac.phase_deg)
        });
        match &e.kind {
            ElementKind::Resistor { ohms } => stamp_g(&mut m, a, b, Complex::from(1.0 / ohms))?,
            ElementKind::Capacitor { farads } => {
                stamp_g(&mut m, a, b, Complex::new(0.0, omega * farads))?
            }
            ElementKind::Inductor { henries } => {
                let Some(k) = branch else { continue };
                stamp_branch(&mut m, a, b, k)?;
                m.add(k, k, Complex::new(0.0, -omega * henries))?;
            }
            ElementKind::VoltageSource { .. } => {
                let Some(k) = branch else { continue };
                stamp_branch(&mut m, a, b, k)?;
                add_rhs(&mut rhs, Some(k), excitation);
            }
            ElementKind::CurrentSource { .. } => {
                add_rhs(&mut rhs, a, -excitation);
                add_rhs(&mut rhs, b, excitation);
            }
            ElementKind::Diode { model } => {
                let vd = junction.get(ei).copied().unwrap_or(0.0);
                let vt = c.thermal_voltage();
                let (_, gd) = diode_iv(vd, model, vt);
                let (_, cap) = diode_charge(vd, model, vt);
                stamp_g(&mut m, a, b, Complex::new(gd, omega * cap))?;
            }
            kind => {
                stamp_controlled(&mut m, layout, ei, kind, (a, b))?;
            }
        }
    }
    Ok((m, rhs))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VT: f64 = 0.025_864;

    #[test]
    fn junction_charge_is_smooth_and_its_derivative_is_the_capacitance() {
        let m = DiodeModel {
            cjo: 5e-12,
            vj: 0.75,
            m: 0.4,
            fc: 0.5,
            tt: 1e-7,
            ..DiodeModel::DEFAULT
        };
        let fcv = m.fc * m.vj;
        // Continuous charge and capacitance where the forward-bias
        // linearisation takes over.
        let (ql, cl) = diode_charge(fcv - 1e-12, &m, VT);
        let (qr, cr) = diode_charge(fcv + 1e-12, &m, VT);
        assert!(
            (ql - qr).abs() < 1e-22 && (cl - cr).abs() < 1e-20,
            "{ql} {qr} {cl} {cr}"
        );
        assert_eq!(diode_charge(0.0, &DiodeModel::DEFAULT, VT), (0.0, 0.0));
        for k in -200..=90 {
            let v = k as f64 * 0.01;
            let (q, c) = diode_charge(v, &m, VT);
            let dv = 1e-7;
            let slope =
                (diode_charge(v + dv, &m, VT).0 - diode_charge(v - dv, &m, VT).0) / (2.0 * dv);
            assert!(q.is_finite() && c > 0.0, "v={v}");
            assert!(
                (slope - c).abs() <= 1e-5 * c,
                "v={v}: dq/dv {slope:e} vs C {c:e}"
            );
        }
        // Zero bias: the depletion capacitance is CJO plus TT·gd.
        let (_, c0) = diode_charge(0.0, &m, VT);
        let (_, g0) = diode_iv(0.0, &m, VT);
        assert!((c0 - (m.cjo + m.tt * g0)).abs() < 1e-24);
    }

    #[test]
    fn breakdown_passes_ibv_at_bv_and_is_limited_like_the_forward_junction() {
        let m = DiodeModel {
            bv: Some(5.1),
            ibv: 1e-3,
            ..DiodeModel::DEFAULT
        };
        let (i, g) = diode_iv(-5.1, &m, VT);
        // IBV, plus the saturation current and GMIN at 5.1 V.
        assert!((i + 1e-3 + m.is + GMIN * 5.1).abs() < 1e-15, "{i:e}");
        assert!((g - 1e-3 / VT).abs() < 1e-3 * g, "{g}");
        // Monotonic and finite from deep breakdown to strong forward bias.
        let mut last = f64::NEG_INFINITY;
        for k in -800..=100 {
            let v = k as f64 * 0.01;
            let (i, g) = diode_iv(v, &m, VT);
            assert!(i.is_finite() && g > 0.0 && i > last, "v={v}");
            last = i;
        }
        assert!(diode_iv(-1e6, &m, VT).0.is_finite());
        // A wild reverse Newton step is pulled back to just past the knee.
        let knee = breakdown_knee(&m, VT).unwrap();
        let (v, lim) = limit_junction(-50.0, -4.0, &m, VT);
        assert!(lim && v < -knee && v > -knee - 1.0, "{v} (knee {knee})");
        // Without BV nothing changes in reverse.
        assert_eq!(
            limit_junction(-50.0, -4.0, &DiodeModel::DEFAULT, VT),
            (-50.0, false)
        );
    }

    #[test]
    fn diode_iv_is_finite_and_monotonic() {
        let m = DiodeModel::default();
        let mut last = f64::NEG_INFINITY;
        for k in -100..=400 {
            let v = k as f64 * 0.01;
            let (i, g) = diode_iv(v, &m, VT);
            assert!(i.is_finite() && g > 0.0 && i > last, "v={v}");
            last = i;
        }
        let (i, _) = diode_iv(1e6, &m, VT);
        assert!(i.is_finite());
    }

    #[test]
    fn limiting_damps_large_steps() {
        let m = DiodeModel::default();
        let (v, lim) = limit_junction(10.0, 0.0, &m, VT);
        assert!(lim && v < 1.0, "{v}");
        let (v, lim) = limit_junction(0.3, 0.29, &m, VT);
        assert!(!lim && v == 0.3);
    }
}
