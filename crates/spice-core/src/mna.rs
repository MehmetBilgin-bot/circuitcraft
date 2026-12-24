//! MNA system assembly. Unknown vector layout: node voltages for nodes
//! `1..N` followed by one branch current per voltage source / inductor.
//!
//! Nonlinear devices are linearised around the current Newton iterate
//! (`guess`); `.ac` uses a complex-valued system linearised at the operating
//! point.

use crate::analysis::IntegrationMethod;
use crate::bsim::FourTerminal;
use crate::circuit::{Circuit, DiodeModel, ElementKind, NodeId, Quantity, SwitchControl};
use crate::error::{Result, SpiceError};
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
    /// Per behavioural source and input: the unknowns it sums, with
    /// coefficients (`v(a) - v(b)` is `[(a, 1), (b, -1)]`).
    pub inputs: Vec<Vec<Vec<(usize, f64)>>>,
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
                let ci = c.element_index(&name)?;
                branch.get(ci).copied().flatten()
            })
            .collect();
        let inputs = c
            .elements()
            .iter()
            .map(|e| match &e.kind {
                ElementKind::Behavioural { inputs, .. } => inputs
                    .iter()
                    .map(|q| match q {
                        Quantity::Voltage(p, n) => [(idx(*p), 1.0), (idx(*n), -1.0)]
                            .into_iter()
                            .filter_map(|(u, k)| u.map(|u| (u, k)))
                            .collect(),
                        Quantity::Current(name) => c
                            .element_index(&name.trim().to_ascii_lowercase())
                            .and_then(|ci| branch.get(ci).copied().flatten())
                            .map(|u| vec![(u, 1.0)])
                            .unwrap_or_default(),
                    })
                    .collect(),
                _ => Vec::new(),
            })
            .collect();
        Self {
            nodes,
            branch,
            ctrl_branch,
            inputs,
            size: next,
            lu: RefCell::new(LuCache::new()),
        }
    }
}

pub fn idx(n: NodeId) -> Option<usize> {
    n.0.checked_sub(1)
}

/// Value of behavioural source `ei` at the unknowns `x` (time `t`) and its
/// slope with respect to each unknown it reads (each unknown once, in
/// first-use order).
pub fn behavioural(
    c: &Circuit,
    layout: &Layout,
    ei: usize,
    expr: &crate::expr::Expr,
    t: f64,
    x: &[f64],
) -> Result<(f64, Vec<(usize, f64)>)> {
    let cols: &[Vec<(usize, f64)>] = layout.inputs.get(ei).map_or(&[], Vec::as_slice);
    let values: Vec<f64> = cols
        .iter()
        .map(|terms| {
            terms
                .iter()
                .map(|(u, k)| k * x.get(*u).copied().unwrap_or(0.0))
                .sum()
        })
        .collect();
    let temp = c.temperature();
    let lookup = |n: &str| match n {
        "time" => Some(t),
        "temper" => Some(temp),
        _ => None,
    };
    let (v, grad) = expr.eval_gradient(&lookup, &values).map_err(|e| {
        let name = c.elements().get(ei).map_or("", |e| e.name.as_str());
        SpiceError::InvalidCircuit(format!("{name}: {e}"))
    })?;
    let mut slopes: Vec<(usize, f64)> = Vec::new();
    for (terms, g) in cols.iter().zip(grad) {
        for (u, k) in terms {
            match slopes.iter_mut().find(|(w, _)| w == u) {
                Some((_, s)) => *s += g * k,
                None => slopes.push((*u, g * k)),
            }
        }
    }
    Ok((v, slopes))
}

/// Per-element reactive state carried between time steps: a voltage and
/// the current it drives (capacitors, junctions, inductors). A transistor
/// uses two pairs: base-emitter (`v`, `i`) and base-collector (`v2`, `i2`);
/// a MOSFET's Meyer capacitances use three: gate-source, gate-drain and
/// gate-bulk (`v3`, `i3`). A BSIM transistor keeps charges in `v`, `v2`
/// and `v3` (gate, bulk, drain) with their charging currents, a BSIM4
/// junction its charge in `v`.
///
/// Devices with a discrete state keep it here too: a switch whether it is
/// energised (`flag`), a fuse whether it has blown (`flag`) and its heat
/// (`heat`, A²s).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReactiveState {
    pub v: f64,
    pub i: f64,
    pub v2: f64,
    pub i2: f64,
    pub v3: f64,
    pub i3: f64,
    pub flag: bool,
    pub heat: f64,
}

/// Controlling voltages of a nonlinear device at the last iterate (after
/// limiting): `[vd, 0, 0]` for a diode, `[vbe, vbc, 0]` for a transistor,
/// `[vgs, vds, vbs]` for a MOSFET (polarity applied).
pub type Junction = [f64; 3];

pub enum Mode<'a> {
    /// DC operating point at source time `t`.
    Dc {
        t: f64,
        /// Source value overrides (element index, value) for `.dc` sweeps.
        overrides: &'a [(usize, f64)],
        /// Extra node-to-ground conductance (gmin stepping), normally 0.
        gshunt: f64,
        /// Node voltages that conductance pulls towards (pseudo-transient
        /// continuation); empty means ground.
        towards: &'a [f64],
        /// Multiplier on all independent sources (source stepping), normally 1.
        source_scale: f64,
        /// Nodes held at a voltage (`.ic` without `uic`): (unknown, volts).
        clamps: &'a [(usize, f64)],
        /// Discrete states the solution starts from (the previous point
        /// of a `.dc` sweep); empty means each element's initial state.
        memory: &'a [ReactiveState],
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
    pub fn dc(
        t: f64,
        overrides: &'a [(usize, f64)],
        clamps: &'a [(usize, f64)],
        memory: &'a [ReactiveState],
    ) -> Mode<'a> {
        Mode::Dc {
            t,
            overrides,
            gshunt: 0.0,
            towards: &[],
            source_scale: 1.0,
            clamps,
            memory,
        }
    }

    /// The discrete state element `ei` starts this solve from: the last
    /// accepted time step, the previous sweep point, or `initial`.
    pub fn prior(&self, ei: usize, initial: bool) -> bool {
        let states = match self {
            Mode::Dc { memory, .. } => memory,
            Mode::Tran { state, .. } => state,
        };
        states.get(ei).map_or(initial, |s| s.flag)
    }
}

/// The quantity controlling switch element `ei` in solution `x`.
pub fn switch_control(layout: &Layout, ei: usize, control: &SwitchControl, x: &[f64]) -> f64 {
    match control {
        SwitchControl::Voltage(a, b) => node_voltage(x, *a) - node_voltage(x, *b),
        SwitchControl::Current(_) => layout
            .ctrl_branch
            .get(ei)
            .copied()
            .flatten()
            .and_then(|k| x.get(k).copied())
            .unwrap_or(0.0),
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
    /// True if a switch changed state since the previous iterate: the
    /// guess is not a solution yet, however close the next one is.
    pub switched: bool,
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
pub fn limit_exponential(vnew: f64, vold: f64, nvt: f64, vc: f64) -> (f64, bool) {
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
pub const LINEAR_ABOVE_A: f64 = 1e20;

/// Diode current and small-signal conductance at junction voltage `vd`.
/// The exponential is continued linearly where the current would exceed
/// [`LINEAR_ABOVE_A`] (but never before `exp(80)` nor after `exp(700)`), to
/// stay finite.
/// `model.is` must already be the saturation current at the circuit
/// temperature (see `Circuit::at_temperature`) and `vt` is kT/q there.
pub fn diode_iv(vd: f64, model: &DiodeModel, vt: f64) -> (f64, f64) {
    // Only a BSIM3 junction can be without a current of its own.
    if model.is <= 0.0 {
        return (0.0, 0.0);
    }
    let nvt = model.n * vt;
    let max_arg = match model.linear_above {
        Some(knee) => (knee / model.is + 1.0).ln().clamp(0.0, 700.0),
        None => (LINEAR_ABOVE_A / model.is).ln().clamp(80.0, 700.0),
    };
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
pub fn exp_linear_above(arg: f64, max_arg: f64) -> (f64, f64) {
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
    let (mut q, mut cap) = depletion_charge(vd, model.cjo, model.vj, model.m, model.fc);
    if model.tt > 0.0 {
        let (id, gd) = diode_iv(vd, model, vt);
        q += model.tt * id;
        cap += model.tt * gd;
    }
    (q, cap)
}

/// Depletion charge (C) and capacitance (F) of a junction with zero-bias
/// capacitance `cj`, potential `vj` and grading `m` at voltage `v`, with the
/// SPICE2 linear-capacitance extension above `fc·vj`.
pub fn depletion_charge(v: f64, cj: f64, vj: f64, m: f64, fc: f64) -> (f64, f64) {
    if cj <= 0.0 {
        return (0.0, 0.0);
    }
    let fcv = fc * vj;
    if v < fcv {
        let arg = 1.0 - v / vj;
        let s = arg.powf(-m);
        (cj * vj * (1.0 - arg * s) / (1.0 - m), cj * s)
    } else {
        let f1 = vj * (1.0 - (1.0 - fc).powf(1.0 - m)) / (1.0 - m);
        let f2 = (1.0 - fc).powf(1.0 + m);
        let f3 = 1.0 - fc * (1.0 + m);
        (
            cj * (f1 + (f3 * (v - fcv) + m / (2.0 * vj) * (v * v - fcv * fcv)) / f2),
            cj * (f3 + m * v / vj) / f2,
        )
    }
}

/// Integration-rule factor `k` of a charge companion: the charging current
/// is `k·(q − q_prev) − i_prev·[trapezoidal]` and its conductance `k·C`.
pub fn charge_factor(h: f64, method: IntegrationMethod) -> f64 {
    match method {
        IntegrationMethod::BackwardEuler => 1.0 / h,
        IntegrationMethod::Trapezoidal => 2.0 / h,
    }
}

/// Charging current for charge `q` after a step from `q0` whose previous
/// charging current was `i0`.
pub fn charge_current(q: f64, q0: f64, i0: f64, h: f64, method: IntegrationMethod) -> f64 {
    let k = charge_factor(h, method);
    match method {
        IntegrationMethod::BackwardEuler => k * (q - q0),
        IntegrationMethod::Trapezoidal => k * (q - q0) - i0,
    }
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
    (
        charge_current(q, q0, s.i, h, method),
        charge_factor(h, method) * cap,
    )
}

/// A transistor linearised at one iterate (NPN convention): collector and
/// base currents and `g = [∂ic/∂vbe, ∂ic/∂vbc, ∂ib/∂vbe, ∂ib/∂vbc]`.
pub struct BjtLinear {
    pub ic: f64,
    pub ib: f64,
    pub g: [f64; 4],
}

fn bjt_linear(model: &crate::bjt::BjtModel, vt: f64, vbe: f64, vbc: f64) -> BjtLinear {
    let d = crate::bjt::dc(vbe, vbc, model, vt);
    BjtLinear {
        ic: d.ic,
        ib: d.ib,
        g: [d.gc_be, d.gc_bc, d.gb_be, d.gb_bc],
    }
}

/// Base-emitter and base-collector charging currents for one step of size
/// `h` from state `s`.
pub fn bjt_charge_currents(
    model: &crate::bjt::BjtModel,
    vt: f64,
    (vbe, vbc): (f64, f64),
    h: f64,
    method: IntegrationMethod,
    s: ReactiveState,
) -> (f64, f64) {
    let q = crate::bjt::charges(vbe, vbc, model, &crate::bjt::dc(vbe, vbc, model, vt));
    let q0 = crate::bjt::charges(s.v, s.v2, model, &crate::bjt::dc(s.v, s.v2, model, vt));
    (
        charge_current(q.qbe, q0.qbe, s.i, h, method),
        charge_current(q.qbc, q0.qbc, s.i2, h, method),
    )
}

/// Adds the charge companions of a transient step to `l`.
fn add_bjt_charge(
    l: &mut BjtLinear,
    model: &crate::bjt::BjtModel,
    vt: f64,
    (vbe, vbc): (f64, f64),
    h: f64,
    method: IntegrationMethod,
    s: ReactiveState,
) {
    let d = crate::bjt::dc(vbe, vbc, model, vt);
    let q = crate::bjt::charges(vbe, vbc, model, &d);
    let (ibe, ibc) = bjt_charge_currents(model, vt, (vbe, vbc), h, method, s);
    let k = charge_factor(h, method);
    l.ib += ibe + ibc;
    l.ic -= ibc;
    l.g[1] -= k * q.cbc_bc;
    l.g[2] += k * q.cbe_be;
    l.g[3] += k * (q.cbe_bc + q.cbc_bc);
}

/// Total gate-oxide capacitance `Cox·W·Leff` (F) of a MOSFET.
pub fn mos_cox_total(model: &crate::mosfet::MosModel, g: &crate::mosfet::MosGeometry) -> f64 {
    model.cox() * g.w * g.leff(model)
}

/// Meyer gate charging currents and their companion conductances for one
/// step of size `h` from state `s`, as `[(i, g); 3]` for the gate-source,
/// gate-drain and gate-bulk capacitances (channel frame). Each capacitance
/// is the average of its values at both ends of the step, as in the
/// classic SPICE treatment of the (not charge-based) Meyer model.
#[allow(clippy::too_many_arguments)]
pub fn mos_charge_currents(
    model: &crate::mosfet::MosModel,
    geometry: &crate::mosfet::MosGeometry,
    [vgs, vds, vbs]: Junction,
    vt: f64,
    h: f64,
    method: IntegrationMethod,
    s: ReactiveState,
) -> [(f64, f64); 3] {
    let cox = mos_cox_total(model, geometry);
    if cox <= 0.0 {
        return [(0.0, 0.0); 3];
    }
    let meyer = |v| crate::mosfet::meyer(v, model, geometry, vt, cox);
    let now = meyer([vgs, vgs - vds, vbs]);
    let before = meyer([s.v, s.v2, s.v - s.v3]);
    let v = [vgs, vgs - vds, vgs - vbs];
    let (v0, i0) = ([s.v, s.v2, s.v3], [s.i, s.i2, s.i3]);
    let k = charge_factor(h, method);
    let mut out = [(0.0, 0.0); 3];
    for (slot, ((((c1, c0), v1), v0), i0)) in out
        .iter_mut()
        .zip(now.iter().zip(&before).zip(&v).zip(&v0).zip(&i0))
    {
        let cap = 0.5 * (c1 + c0);
        *slot = (
            charge_current(cap * (v1 - v0), 0.0, *i0, h, method),
            k * cap,
        );
    }
    out
}

/// Stamps a MOSFET channel linearised as `d` (see [`crate::mosfet::MosDc`])
/// between drain, gate, source and bulk: the drain current depends on
/// `vgs`, `vds` and `vbs`; the channel polarity cancels.
fn stamp_mos_channel<T: Scalar + From<f64>>(
    m: &mut SparseBuilder<T>,
    (d, g, s, b): (Option<usize>, Option<usize>, Option<usize>, Option<usize>),
    lin: &crate::mosfet::MosDc,
) -> Result<()> {
    let (gm, gds, gmbs) = (T::from(lin.gm), T::from(lin.gds), T::from(lin.gmbs));
    let mut total = T::ZERO;
    for v in [gm, gds, gmbs] {
        total.add_assign(v);
    }
    let zero = T::ZERO;
    let cols = [(g, gm), (d, gds), (b, gmbs), (s, zero - total)];
    for (row, sign) in [(d, T::from(1.0)), (s, T::from(-1.0))] {
        let Some(r) = row else { continue };
        for (col, v) in cols {
            if let Some(k) = col {
                m.add(r, k, sign * v)?;
            }
        }
    }
    Ok(())
}

/// Stamps a four-terminal device whose currents into gate, drain and bulk
/// depend on `(vgs, vds, vbs)` with slopes `rows`; the source takes minus
/// their sum. The polarity cancels.
fn stamp_terminals<T: Scalar + From<f64>>(
    m: &mut SparseBuilder<T>,
    [g, d, b, s]: [Option<usize>; 4],
    rows: &[[T; 3]; 3],
) -> Result<()> {
    let zero = T::ZERO;
    let mut into_source = [zero; 3];
    for row in rows {
        for (sum, v) in into_source.iter_mut().zip(row) {
            *sum = *sum - *v;
        }
    }
    for (row, slopes) in [g, d, b].into_iter().zip(rows).chain([(s, &into_source)]) {
        let Some(r) = row else { continue };
        let mut to_source = zero;
        for (col, v) in [g, d, b].into_iter().zip(slopes) {
            to_source = to_source - *v;
            if let Some(k) = col {
                m.add(r, k, *v)?;
            }
        }
        if let Some(k) = s {
            m.add(r, k, to_source)?;
        }
    }
    Ok(())
}

/// Terminal charges of a [`FourTerminal`] transistor carried between time
/// steps: gate, bulk and drain, each with its charging current.
pub(crate) fn terminal_charge_state(
    device: &dyn FourTerminal,
    v: Junction,
    s: Option<(f64, IntegrationMethod, ReactiveState)>,
) -> ReactiveState {
    let [qg, qd, qb] = device.terminals(v).charge.map(|q| q.v);
    let current = |q: f64, q0: f64, i0: f64| match s {
        Some((h, method, _)) => charge_current(q, q0, i0, h, method),
        None => 0.0,
    };
    let old = s.map(|(_, _, s)| s).unwrap_or_default();
    ReactiveState {
        v: qg,
        i: current(qg, old.v, old.i),
        v2: qb,
        i2: current(qb, old.v2, old.i2),
        v3: qd,
        i3: current(qd, old.v3, old.i3),
        ..old
    }
}

/// Charge of a BSIM4 bulk junction carried between time steps.
pub(crate) fn junction_charge_state(
    junction: &crate::bsim4::Junction,
    v: f64,
    s: Option<(f64, IntegrationMethod, ReactiveState)>,
) -> ReactiveState {
    let (q, _) = junction.charge(v);
    ReactiveState {
        v: q,
        i: s.map_or(0.0, |(h, method, s)| charge_current(q, s.v, s.i, h, method)),
        ..s.map(|(_, _, s)| s).unwrap_or_default()
    }
}

/// Stamps the transistor conductances `g` (see [`BjtLinear`]) between the
/// collector, base and emitter unknowns. With `vbe = p·(vb − ve)` and
/// `vbc = p·(vb − vc)` and currents `p·i`, the polarity cancels here.
fn stamp_bjt<T: Scalar + From<f64>>(
    m: &mut SparseBuilder<T>,
    (c, b, e): (Option<usize>, Option<usize>, Option<usize>),
    g: &[T; 4],
) -> Result<()> {
    let [gc_be, gc_bc, gb_be, gb_bc] = *g;
    let zero = T::ZERO;
    let sum = |terms: &[T]| {
        let mut z = T::ZERO;
        for t in terms {
            z.add_assign(*t);
        }
        z
    };
    let rows = [
        // Collector current: gc_be·(vb − ve) + gc_bc·(vb − vc).
        (
            c,
            [
                (b, sum(&[gc_be, gc_bc])),
                (e, zero - gc_be),
                (c, zero - gc_bc),
            ],
        ),
        (
            b,
            [
                (b, sum(&[gb_be, gb_bc])),
                (e, zero - gb_be),
                (c, zero - gb_bc),
            ],
        ),
        // Emitter current: minus the sum of the other two.
        (
            e,
            [
                (b, zero - sum(&[gc_be, gc_bc, gb_be, gb_bc])),
                (e, sum(&[gc_be, gb_be])),
                (c, sum(&[gc_bc, gb_bc])),
            ],
        ),
    ];
    for (row, cols) in rows {
        let Some(r) = row else { continue };
        for (col, v) in cols {
            if let Some(k) = col {
                m.add(r, k, v)?;
            }
        }
    }
    Ok(())
}

pub fn node_voltage(x: &[f64], n: NodeId) -> f64 {
    idx(n).and_then(|i| x.get(i).copied()).unwrap_or(0.0)
}

/// Assembles the real system for `mode`, linearising nonlinear devices around
/// `guess`. `junction` holds the last (limited) junction voltages per element
/// and is updated in place.
pub fn assemble(
    c: &Circuit,
    layout: &Layout,
    mode: &Mode<'_>,
    guess: &[f64],
    junction: &mut [Junction],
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
    if let Mode::Dc {
        clamps, towards, ..
    } = mode
    {
        for (r, v) in rhs.iter_mut().zip(*towards).take(layout.nodes) {
            *r += gshunt * v;
        }
        for &(n, v) in *clamps {
            m.add(n, n, CLAMP_G)?;
            if let Some(r) = rhs.get_mut(n) {
                *r += CLAMP_G * v * scale;
            }
        }
    }
    let mut limited = false;
    let mut switched = false;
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
                let old = junction.get(ei).map_or(0.0, |j| j[0]);
                let (vd, lim) = limit_junction(proposed, old, model, vt);
                limited |= lim;
                if let Some(slot) = junction.get_mut(ei) {
                    *slot = [vd, 0.0, 0.0];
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
            ElementKind::Bsim4Junction { junction: device } => {
                let proposed = node_voltage(guess, e.nodes.0) - node_voltage(guess, e.nodes.1);
                let old = junction.get(ei).map_or(0.0, |j| j[0]);
                let (v, lim) = device.limit(proposed, old);
                limited |= lim;
                if let Some(slot) = junction.get_mut(ei) {
                    *slot = [v, 0.0, 0.0];
                }
                let (mut i, mut g) = device.current(v);
                (i, g) = (i + GMIN * v, g + GMIN);
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    let (q, c) = device.charge(v);
                    i += charge_current(q, s.v, s.i, *h, *method);
                    g += charge_factor(*h, *method) * c;
                }
                stamp_g(&mut m, a, b, g)?;
                add_rhs(&mut rhs, a, g * v - i);
                add_rhs(&mut rhs, b, i - g * v);
            }
            ElementKind::Bjt { model, base } => {
                let p = model.polarity.sign();
                let vb = node_voltage(guess, *base);
                let proposed = (
                    p * (vb - node_voltage(guess, e.nodes.1)),
                    p * (vb - node_voltage(guess, e.nodes.0)),
                );
                let old = junction.get(ei).map_or((0.0, 0.0), |j| (j[0], j[1]));
                let ((vbe, vbc), lim) = crate::bjt::limit(proposed, old, model, vt);
                limited |= lim;
                if let Some(slot) = junction.get_mut(ei) {
                    *slot = [vbe, vbc, 0.0];
                }
                let mut l = bjt_linear(model, vt, vbe, vbc);
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                    && model.has_charge()
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    add_bjt_charge(&mut l, model, vt, (vbe, vbc), *h, *method, s);
                }
                let nodes = (a, idx(*base), b);
                stamp_bjt(&mut m, nodes, &l.g)?;
                // Constant parts of the linearised terminal currents.
                let ic0 = p * (l.ic - l.g[0] * vbe - l.g[1] * vbc);
                let ib0 = p * (l.ib - l.g[2] * vbe - l.g[3] * vbc);
                add_rhs(&mut rhs, a, -ic0);
                add_rhs(&mut rhs, idx(*base), -ib0);
                add_rhs(&mut rhs, b, ic0 + ib0);
            }
            ElementKind::Mosfet {
                model,
                geometry,
                gate,
                bulk,
            } => {
                let p = model.channel.sign();
                let vs = node_voltage(guess, e.nodes.1);
                let proposed = [
                    p * (node_voltage(guess, *gate) - vs),
                    p * (node_voltage(guess, e.nodes.0) - vs),
                    p * (node_voltage(guess, *bulk) - vs),
                ];
                let old = junction.get(ei).copied().unwrap_or_default();
                let (v, lim) = crate::mosfet::limit(proposed, old);
                limited |= lim;
                if let Some(slot) = junction.get_mut(ei) {
                    *slot = v;
                }
                let [vgs, vds, vbs] = v;
                let d = crate::mosfet::dc(vgs, vds, vbs, model, geometry, vt);
                let (g, bk) = (idx(*gate), idx(*bulk));
                stamp_mos_channel(&mut m, (a, g, b, bk), &d)?;
                let i0 = p * (d.ids - d.gm * vgs - d.gds * vds - d.gmbs * vbs);
                add_rhs(&mut rhs, a, -i0);
                add_rhs(&mut rhs, b, i0);
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    let gate_caps = mos_charge_currents(model, geometry, v, vt, *h, *method, s);
                    let vgx = [vgs, vgs - vds, vgs - vbs];
                    for ((other, (i, gq)), vk) in [b, a, bk].into_iter().zip(gate_caps).zip(vgx) {
                        if gq == 0.0 && i == 0.0 {
                            continue;
                        }
                        stamp_g(&mut m, g, other, gq)?;
                        let ieq = p * (i - gq * vk);
                        add_rhs(&mut rhs, g, -ieq);
                        add_rhs(&mut rhs, other, ieq);
                    }
                }
            }
            ElementKind::Bsim3 { .. }
            | ElementKind::Bsim4 { .. }
            | ElementKind::Bsim4Access { .. } => {
                let Some((device, gate, bulk)) = e.kind.four_terminal() else {
                    continue;
                };
                let p = device.sign();
                let vs = node_voltage(guess, e.nodes.1);
                let proposed = [
                    p * (node_voltage(guess, gate) - vs),
                    p * (node_voltage(guess, e.nodes.0) - vs),
                    p * (node_voltage(guess, bulk) - vs),
                ];
                let old = junction.get(ei).copied().unwrap_or_default();
                let (v, lim) = crate::mosfet::limit(proposed, old);
                limited |= lim;
                if let Some(slot) = junction.get_mut(ei) {
                    *slot = v;
                }
                let at = device.terminals(v);
                // Currents into gate, drain and bulk.
                let mut into = at.into;
                if let Mode::Tran {
                    h, method, state, ..
                } = mode
                {
                    let s = state.get(ei).copied().unwrap_or_default();
                    let k = charge_factor(*h, *method);
                    let old = [(s.v, s.i), (s.v3, s.i3), (s.v2, s.i2)];
                    for ((i, q), (q0, i0)) in into.iter_mut().zip(at.charge).zip(old) {
                        let mut charging = q * k;
                        charging.v = charge_current(q.v, q0, i0, *h, *method);
                        *i = *i + charging;
                    }
                }
                let nodes = [idx(gate), a, idx(bulk), b];
                stamp_terminals(&mut m, nodes, &into.map(|i| i.d))?;
                let mut into_source = 0.0;
                for (n, i) in nodes.into_iter().zip(into) {
                    let slope: f64 = i.d.iter().zip(&v).map(|(d, v)| d * v).sum();
                    let i0 = p * (i.v - slope);
                    add_rhs(&mut rhs, n, -i0);
                    into_source -= i0;
                }
                add_rhs(&mut rhs, b, -into_source);
            }
            ElementKind::Switch { model, control, on } => {
                // Piecewise constant: the state the control at the guess
                // selects. A change from the previous iterate's state is
                // not converged yet.
                let x = switch_control(layout, ei, control, guess);
                let state = model.energised(mode.prior(ei, *on), x);
                if let Some(slot) = junction.get_mut(ei) {
                    let flag = if state { 1.0 } else { 0.0 };
                    if slot[2] != 0.0 && slot[0] != flag {
                        switched = true;
                    }
                    *slot = [flag, x, 1.0];
                }
                stamp_g(&mut m, a, b, model.conductance(state))?;
            }
            ElementKind::Fuse { model, blown } => {
                stamp_g(&mut m, a, b, model.conductance(mode.prior(ei, *blown)))?;
            }
            ElementKind::Behavioural { current, expr, .. } => {
                // Linearised at the guess: f(x) ≈ f0 + Σ s·(x - x0).
                let (f0, slopes) = behavioural(c, layout, ei, expr, t, guess)?;
                let offset = f0
                    - slopes
                        .iter()
                        .map(|(u, s)| s * guess.get(*u).copied().unwrap_or(0.0))
                        .sum::<f64>();
                if *current {
                    for &(u, s) in &slopes {
                        if let Some(a) = a {
                            m.add(a, u, s)?;
                        }
                        if let Some(b) = b {
                            m.add(b, u, -s)?;
                        }
                    }
                    add_rhs(&mut rhs, a, -offset);
                    add_rhs(&mut rhs, b, offset);
                } else {
                    let Some(k) = branch else { continue };
                    stamp_branch(&mut m, a, b, k)?;
                    for &(u, s) in &slopes {
                        m.add(k, u, -s)?;
                    }
                    add_rhs(&mut rhs, Some(k), offset);
                }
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
        switched,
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
    junction: &[Junction],
    op: &[f64],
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
                let vd = junction.get(ei).map_or(0.0, |j| j[0]);
                let vt = c.thermal_voltage();
                let (_, gd) = diode_iv(vd, model, vt);
                let (_, cap) = diode_charge(vd, model, vt);
                stamp_g(&mut m, a, b, Complex::new(gd, omega * cap))?;
            }
            ElementKind::Bjt { model, base } => {
                let (vbe, vbc) = junction.get(ei).map_or((0.0, 0.0), |j| (j[0], j[1]));
                let vt = c.thermal_voltage();
                let d = crate::bjt::dc(vbe, vbc, model, vt);
                let q = crate::bjt::charges(vbe, vbc, model, &d);
                let jw = |cap: f64| Complex::new(0.0, omega * cap);
                // Charging currents: qbe and qbc into the base, qbe out of
                // the emitter, qbc out of the collector.
                let g = [
                    Complex::from(d.gc_be),
                    Complex::from(d.gc_bc) - jw(q.cbc_bc),
                    Complex::from(d.gb_be) + jw(q.cbe_be),
                    Complex::from(d.gb_bc) + jw(q.cbe_bc + q.cbc_bc),
                ];
                stamp_bjt(&mut m, (a, idx(*base), b), &g)?;
            }
            ElementKind::Mosfet {
                model,
                geometry,
                gate,
                bulk,
            } => {
                let [vgs, vds, vbs] = junction.get(ei).copied().unwrap_or_default();
                let vt = c.thermal_voltage();
                let d = crate::mosfet::dc(vgs, vds, vbs, model, geometry, vt);
                let (g, bk) = (idx(*gate), idx(*bulk));
                stamp_mos_channel(&mut m, (a, g, b, bk), &d)?;
                let caps = crate::mosfet::meyer(
                    [vgs, vgs - vds, vbs],
                    model,
                    geometry,
                    vt,
                    mos_cox_total(model, geometry),
                );
                for (other, cap) in [b, a, bk].into_iter().zip(caps) {
                    if cap > 0.0 {
                        stamp_g(&mut m, g, other, Complex::new(0.0, omega * cap))?;
                    }
                }
            }
            ElementKind::Bsim3 { .. }
            | ElementKind::Bsim4 { .. }
            | ElementKind::Bsim4Access { .. } => {
                let Some((device, gate, bulk)) = e.kind.four_terminal() else {
                    continue;
                };
                let at = device.terminals(junction.get(ei).copied().unwrap_or_default());
                let row = |i: [f64; 3], q: [f64; 3]| {
                    let ([g0, g1, g2], [q0, q1, q2]) = (i, q);
                    [
                        Complex::new(g0, omega * q0),
                        Complex::new(g1, omega * q1),
                        Complex::new(g2, omega * q2),
                    ]
                };
                let ([ig, id, ib], [qg, qd, qb]) = (at.into, at.charge);
                let rows = [row(ig.d, qg.d), row(id.d, qd.d), row(ib.d, qb.d)];
                stamp_terminals(&mut m, [idx(gate), a, idx(bulk), b], &rows)?;
            }
            ElementKind::Bsim4Junction { junction: device } => {
                let v = junction.get(ei).map_or(0.0, |j| j[0]);
                let g = Complex::new(device.current(v).1 + GMIN, omega * device.charge(v).1);
                stamp_g(&mut m, a, b, g)?;
            }
            // Linear at the operating point's state (`junction[ei][0]`).
            ElementKind::Switch { model, .. } => {
                let on = junction.get(ei).is_some_and(|j| j[0] != 0.0);
                stamp_g(&mut m, a, b, Complex::from(model.conductance(on)))?;
            }
            ElementKind::Fuse { model, .. } => {
                let blown = junction.get(ei).is_some_and(|j| j[0] != 0.0);
                stamp_g(&mut m, a, b, Complex::from(model.conductance(blown)))?;
            }
            ElementKind::Behavioural { current, expr, .. } => {
                let (_, slopes) = behavioural(c, layout, ei, expr, 0.0, op)?;
                if *current {
                    for &(u, s) in &slopes {
                        if let Some(a) = a {
                            m.add(a, u, Complex::from(s))?;
                        }
                        if let Some(b) = b {
                            m.add(b, u, Complex::from(-s))?;
                        }
                    }
                } else {
                    let Some(k) = branch else { continue };
                    stamp_branch(&mut m, a, b, k)?;
                    for &(u, s) in &slopes {
                        m.add(k, u, Complex::from(-s))?;
                    }
                }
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
