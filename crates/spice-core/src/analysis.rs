use crate::circuit::{Circuit, ElementKind};
use crate::cosim::{CoDevices, CoStep, set_resistances};
use crate::error::{Result, SpiceError};
use crate::mna::{self, Layout, Mode, ReactiveState};
use cc_math::complex::Complex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Upper bound on stored transient time points.
pub const MAX_TRAN_POINTS: usize = 2_000_000;
/// Upper bound on `.ac` frequency points.
pub const MAX_AC_POINTS: usize = 100_000;
/// Newton-Raphson iteration limit per solution point.
pub const MAX_NEWTON_ITER: usize = 150;
/// Upper bound on transient step subdivisions after Newton failures.
pub const MAX_SUBDIVISIONS: usize = 100_000;
/// Upper bound on DC sweep points.
pub const MAX_SWEEP_POINTS: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationMethod {
    #[default]
    Trapezoidal,
    BackwardEuler,
}

/// DC operating point: node voltages and branch currents. Sources and
/// inductors use the SPICE convention (current flowing into the positive
/// terminal is positive); resistors and diodes report the current flowing
/// through them from terminal 1 to terminal 2 (anode to cathode).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpResult {
    pub node_voltages: BTreeMap<String, f64>,
    pub branch_currents: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TranSpec {
    /// Output / maximum internal step (seconds).
    pub tstep: f64,
    /// Stop time (seconds).
    pub tstop: f64,
    #[serde(default)]
    pub method: IntegrationMethod,
    /// Relative tolerance of the step-size control (SPICE `reltol`);
    /// `None` means [`LTE_RELTOL`]. Smaller is more accurate and slower.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reltol: Option<f64>,
    /// SPICE `uic`: skip the operating point and start from the elements'
    /// `IC=` values (capacitor voltages / inductor currents, 0 when unset);
    /// capacitors without `IC=` take the difference of their nodes' `ic`
    /// values.
    #[serde(default)]
    pub uic: bool,
    /// SPICE `.ic`: node name → initial voltage. Without `uic` these nodes
    /// are held during the operating point and released at t = 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ic: BTreeMap<String, f64>,
    /// End the run early, before `tstop`, after this many solved steps
    /// (repeated ones count). The checkpoint tells where; at least one step
    /// is always taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranResult {
    pub time: Vec<f64>,
    /// Signal name (`v(node)` or `i(element)`) to samples aligned with `time`.
    pub signals: BTreeMap<String, Vec<f64>>,
}

impl TranResult {
    /// Linearly interpolated value of `signal` at time `t`.
    pub fn sample(&self, signal: &str, t: f64) -> Option<f64> {
        let ys = self.signals.get(signal)?;
        let pos = self.time.partition_point(|&x| x < t);
        if pos == 0 {
            return ys.first().copied();
        }
        let (t0, t1) = (*self.time.get(pos - 1)?, self.time.get(pos).copied());
        let y0 = *ys.get(pos - 1)?;
        match (t1, ys.get(pos)) {
            (Some(t1), Some(&y1)) if t1 > t0 => Some(y0 + (y1 - y0) * (t - t0) / (t1 - t0)),
            _ => Some(y0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DcSweepSpec {
    pub source: String,
    pub start: f64,
    pub stop: f64,
    pub step: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DcSweepResult {
    pub sweep: Vec<f64>,
    pub signals: BTreeMap<String, Vec<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcSweep {
    /// `points` per decade.
    Dec,
    /// `points` per octave.
    Oct,
    /// `points` in total, linearly spaced.
    Lin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcSpec {
    pub sweep: AcSweep,
    pub points: usize,
    pub fstart: f64,
    pub fstop: f64,
}

/// Complex samples, one per frequency.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ComplexSeries {
    pub re: Vec<f64>,
    pub im: Vec<f64>,
}

impl ComplexSeries {
    pub fn get(&self, i: usize) -> Option<Complex> {
        Some(Complex::new(*self.re.get(i)?, *self.im.get(i)?))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcResult {
    pub freq: Vec<f64>,
    pub signals: BTreeMap<String, ComplexSeries>,
}

/// Newton-Raphson relative tolerance and absolute voltage/current tolerances
/// (classic SPICE defaults).
const RELTOL: f64 = 1e-3;
const VNTOL: f64 = 1e-6;
const ABSTOL: f64 = 1e-12;

/// Solves one MNA system, reusing the analysis' sparse pivot order.
fn solve_system(c: &Circuit, layout: &Layout, sys: mna::System) -> Result<Vec<f64>> {
    let x = match layout.lu.try_borrow_mut() {
        Ok(mut cache) => cache.solve(&sys.matrix, &sys.rhs),
        // Not reachable (no solve nests another), but never panic on it.
        Err(_) => sys.matrix.solve(&sys.rhs),
    };
    x.map_err(|e| singular_to_error(c, layout, e))
}

pub(crate) fn singular_to_error(c: &Circuit, layout: &Layout, e: cc_math::MathError) -> SpiceError {
    match e {
        cc_math::MathError::Singular { column } => SpiceError::Singular {
            unknown: unknown_name(c, layout, column),
        },
        other => SpiceError::Math(other),
    }
}

fn converged(layout: &Layout, old: &[f64], new: &[f64]) -> bool {
    old.iter().zip(new).enumerate().all(|(i, (a, b))| {
        let abstol = if i < layout.nodes { VNTOL } else { ABSTOL };
        (a - b).abs() <= RELTOL * a.abs().max(b.abs()) + abstol
    })
}

/// Junction voltages implied by solution `x` (see [`mna::Junction`]).
fn junctions(c: &Circuit, x: &[f64]) -> Vec<mna::Junction> {
    c.elements()
        .iter()
        .map(|e| junction_voltages(e, |n| mna::node_voltage(x, n)))
        .collect()
}

/// Junction voltages of element `e` with node voltages from `volt`.
fn junction_voltages(e: &crate::Element, volt: impl Fn(crate::NodeId) -> f64) -> mna::Junction {
    match &e.kind {
        ElementKind::Diode { .. } => [volt(e.nodes.0) - volt(e.nodes.1), 0.0, 0.0],
        ElementKind::Bjt { model, base } => {
            let (p, vb) = (model.polarity.sign(), volt(*base));
            [p * (vb - volt(e.nodes.1)), p * (vb - volt(e.nodes.0)), 0.0]
        }
        ElementKind::Mosfet {
            model, gate, bulk, ..
        } => {
            let (p, vs) = (model.channel.sign(), volt(e.nodes.1));
            [
                p * (volt(*gate) - vs),
                p * (volt(e.nodes.0) - vs),
                p * (volt(*bulk) - vs),
            ]
        }
        ElementKind::Bsim4Junction { .. } => [volt(e.nodes.0) - volt(e.nodes.1), 0.0, 0.0],
        kind => kind.four_terminal().map_or([0.0; 3], |(d, gate, bulk)| {
            let (p, vs) = (d.sign(), volt(e.nodes.1));
            [
                p * (volt(gate) - vs),
                p * (volt(e.nodes.0) - vs),
                p * (volt(bulk) - vs),
            ]
        }),
    }
}

/// Reactive state of a junction device starting at junction voltages
/// `j` with no charging current. A MOSFET keeps its gate-source,
/// gate-drain and gate-bulk voltages, a BSIM transistor its charges.
fn junction_state(kind: &ElementKind, [a, b, c]: mna::Junction) -> ReactiveState {
    if let Some((d, ..)) = kind.four_terminal() {
        return mna::terminal_charge_state(d, [a, b, c], None);
    }
    if let ElementKind::Bsim4Junction { junction } = kind {
        return mna::junction_charge_state(junction, a, None);
    }
    let (v, v2, v3) = match kind {
        ElementKind::Mosfet { .. } => (a, a - b, a - c),
        _ => (a, b, c),
    };
    ReactiveState {
        v,
        v2,
        v3,
        ..ReactiveState::default()
    }
}

/// Solves one operating point / time point. Linear circuits take one solve;
/// nonlinear ones iterate Newton-Raphson from `guess`.
fn newton(c: &Circuit, layout: &Layout, mode: &Mode<'_>, guess: &[f64]) -> Result<Vec<f64>> {
    let mut x = guess.to_vec();
    x.resize(layout.size, 0.0);
    let mut junction = junctions(c, &x);
    c.control().check()?;
    if !c.is_nonlinear() {
        let sys = mna::assemble(c, layout, mode, &x, &mut junction)?;
        return solve_system(c, layout, sys);
    }
    for _ in 0..MAX_NEWTON_ITER {
        c.control().check()?;
        let sys = mna::assemble(c, layout, mode, &x, &mut junction)?;
        let unsettled = sys.limited || sys.switched;
        let next = solve_system(c, layout, sys)?;
        let done = !unsettled && converged(layout, &x, &next);
        x = next;
        if done {
            // One polishing iteration: Newton converges quadratically, so this
            // makes the result essentially exact at negligible cost.
            let sys = mna::assemble(c, layout, mode, &x, &mut junction)?;
            if sys.switched {
                // The converged point puts a switch in the other state.
                continue;
            }
            if !sys.limited {
                x = solve_system(c, layout, sys)?;
            }
            return Ok(x);
        }
    }
    Err(SpiceError::NoConvergence(format!(
        "Newton-Raphson did not converge in {MAX_NEWTON_ITER} iterations"
    )))
}

/// DC solution with the classic continuation fallbacks: plain Newton, then
/// gmin stepping, source stepping and pseudo-transient continuation.
fn dc_solve(
    c: &Circuit,
    layout: &Layout,
    overrides: &[(usize, f64)],
    clamps: &[(usize, f64)],
    guess: &[f64],
    memory: &[ReactiveState],
) -> Result<Vec<f64>> {
    let first = match newton(c, layout, &Mode::dc(0.0, overrides, clamps, memory), guess) {
        Ok(x) => return Ok(x),
        Err(SpiceError::NoConvergence(m)) => m,
        Err(e) => return Err(e),
    };
    // gmin stepping: 1e-2 S down to 0 in decades.
    let mut x = guess.to_vec();
    let mut ok = true;
    for k in 2..=13 {
        let gshunt = if k == 13 { 0.0 } else { 10f64.powi(-k) };
        match newton(
            c,
            layout,
            &Mode::Dc {
                t: 0.0,
                overrides,
                gshunt,
                towards: &[],
                source_scale: 1.0,
                clamps,
                memory,
            },
            &x,
        ) {
            Ok(next) => x = next,
            Err(SpiceError::NoConvergence(_)) => {
                ok = false;
                break;
            }
            Err(e) => return Err(e),
        }
    }
    if ok {
        return Ok(x);
    }
    // Source stepping: ramp all sources from 0 to 100 %.
    let ramp = (0..=20).try_fold(vec![0.0; layout.size], |x, k| {
        let mode = Mode::Dc {
            t: 0.0,
            overrides,
            gshunt: 0.0,
            towards: &[],
            source_scale: f64::from(k) / 20.0,
            clamps,
            memory,
        };
        newton(c, layout, &mode, &x)
    });
    match ramp {
        Err(SpiceError::NoConvergence(_)) => {}
        other => return other,
    }
    pseudo_transient(c, layout, overrides, clamps, guess, memory).map_err(|e| match e {
        SpiceError::NoConvergence(m) => SpiceError::NoConvergence(format!(
            "operating point: {first}; gmin stepping, source stepping and pseudo-transient \
             continuation also failed ({m})"
        )),
        e => e,
    })
}

/// Pseudo-transient continuation: the circuit settles as if every node had
/// a capacitor to ground, by backward Euler steps that grow as long as
/// Newton converges. It follows feedback loops with saturating stages
/// (op-amps) that the other methods jump back and forth in.
fn pseudo_transient(
    c: &Circuit,
    layout: &Layout,
    overrides: &[(usize, f64)],
    clamps: &[(usize, f64)],
    guess: &[f64],
    memory: &[ReactiveState],
) -> Result<Vec<f64>> {
    /// Steps tried at most.
    const STEPS: usize = 500;
    let mut x = guess.to_vec();
    x.resize(layout.size, 0.0);
    // The conductance (S) of the capacitors over the step.
    let mut g = 1e-2;
    let mut last = SpiceError::NoConvergence("too many steps".into());
    for _ in 0..STEPS {
        let done = g < mna::GMIN;
        let mode = Mode::Dc {
            t: 0.0,
            overrides,
            gshunt: if done { 0.0 } else { g },
            towards: &x,
            source_scale: 1.0,
            clamps,
            memory,
        };
        match newton(c, layout, &mode, &x) {
            Ok(next) if done => return Ok(next),
            Ok(next) => {
                x = next;
                g /= 3.0;
            }
            Err(e @ SpiceError::NoConvergence(_)) => {
                last = e;
                g = if done { 1e-6 } else { g * 10.0 };
                if g > 1e6 {
                    break;
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

fn unknown_name(c: &Circuit, layout: &Layout, col: usize) -> String {
    if col < layout.nodes {
        return format!("v({})", c.node_name(crate::NodeId(col + 1)).unwrap_or("?"));
    }
    c.elements()
        .iter()
        .zip(&layout.branch)
        .find(|(_, b)| **b == Some(col))
        .map_or_else(|| format!("#{col}"), |(e, _)| format!("i({})", e.name))
}

pub(crate) fn check_nonempty(c: &Circuit) -> Result<()> {
    if c.elements().is_empty() {
        return Err(SpiceError::InvalidCircuit("circuit has no elements".into()));
    }
    c.check_references()
}

/// Discrete states (switches energised, fuses blown) of DC solution `x`,
/// which started from `memory` (empty: the elements' initial states).
fn settle(c: &Circuit, layout: &Layout, x: &[f64], memory: &[ReactiveState]) -> Vec<ReactiveState> {
    c.elements()
        .iter()
        .enumerate()
        .map(|(ei, e)| {
            let prior = |initial: bool| memory.get(ei).map_or(initial, |m| m.flag);
            let flag = match &e.kind {
                ElementKind::Switch { model, control, on } => {
                    model.energised(prior(*on), mna::switch_control(layout, ei, control, x))
                }
                ElementKind::Fuse { blown, .. } => prior(*blown),
                _ => false,
            };
            ReactiveState {
                flag,
                ..ReactiveState::default()
            }
        })
        .collect()
}

/// Operating-point results of solution `x` with discrete states `discrete`
/// (from [`settle`]).
fn collect_op(c: &Circuit, layout: &Layout, x: &[f64], discrete: &[ReactiveState]) -> OpResult {
    let mut node_voltages = BTreeMap::new();
    for (i, name) in c.node_names().iter().enumerate().skip(1) {
        if !crate::circuit::is_internal(name) {
            node_voltages.insert(name.clone(), mna::node_voltage(x, crate::NodeId(i)));
        }
    }
    let mut branch_currents = BTreeMap::new();
    for (ei, (e, b)) in c.elements().iter().zip(&layout.branch).enumerate() {
        if crate::circuit::is_internal(&e.name) {
            continue;
        }
        if let Some(v) = b.and_then(|b| x.get(b)) {
            branch_currents.insert(e.name.clone(), *v);
        }
        // Static devices: current from terminal 1 to terminal 2, derived
        // from the solved node voltages (capacitors carry none at DC).
        let vd = mna::node_voltage(x, e.nodes.0) - mna::node_voltage(x, e.nodes.1);
        let i = match &e.kind {
            ElementKind::Resistor { ohms } if *ohms != 0.0 => Some(vd / ohms),
            ElementKind::Switch { model, .. } => {
                Some(vd * model.conductance(discrete.get(ei).is_some_and(|s| s.flag)))
            }
            ElementKind::Fuse { model, .. } => {
                Some(vd * model.conductance(discrete.get(ei).is_some_and(|s| s.flag)))
            }
            ElementKind::Diode { model } => Some(mna::diode_iv(vd, model, c.thermal_voltage()).0),
            ElementKind::Bjt { .. } => {
                let [ic, ib, ie] = terminal_currents(c, e, x, None);
                for (key, v) in [("ic", ic), ("ib", ib), ("ie", ie)] {
                    branch_currents.insert(format!("{key}({})", e.name), v);
                }
                None
            }
            ElementKind::Mosfet { .. } | ElementKind::Bsim3 { .. } | ElementKind::Bsim4 { .. } => {
                let id = drain_current(c, e, x, drain_junction(c, &e.name));
                branch_currents.insert(format!("id({})", e.name), id);
                None
            }
            // From terminal 1 through the source to terminal 2.
            ElementKind::Behavioural {
                current: true,
                expr,
                ..
            } => mna::behavioural(c, layout, ei, expr, 0.0, x)
                .ok()
                .map(|(i, _)| i),
            _ => None,
        };
        if let Some(i) = i {
            branch_currents.insert(e.name.clone(), i);
        }
    }
    OpResult {
        node_voltages,
        branch_currents,
    }
}

/// `.op` — DC operating point (capacitors open, inductors short).
pub fn run_op(c: &Circuit) -> Result<OpResult> {
    check_nonempty(c)?;
    let c = &c.for_analysis()?;
    let layout = Layout::new(c);
    let x = dc_solve(c, &layout, &[], &[], &[], &[])?;
    let discrete = settle(c, &layout, &x, &[]);
    Ok(collect_op(c, &layout, &x, &discrete))
}

/// Name of the `.dc` sweep variable that sweeps the circuit temperature (°C)
/// instead of a source, as in SPICE `.dc temp -40 125 5`.
pub const TEMP_SWEEP: &str = "temp";

/// `.dc` — sweep one independent source, the resistance of a resistor (as
/// ngspice's `.dc R1 1k 10k 1k`), or the circuit temperature when the
/// source is [`TEMP_SWEEP`], and record the operating point.
pub fn run_dc_sweep(c: &Circuit, spec: &DcSweepSpec) -> Result<DcSweepResult> {
    check_nonempty(c)?;
    let src = spec.source.trim().to_ascii_lowercase();
    let temp_sweep = src == TEMP_SWEEP;
    let mut resistor = false;
    let ei = if temp_sweep {
        0
    } else {
        let i = c
            .elements()
            .iter()
            .position(|e| {
                e.name == src
                    && matches!(
                        e.kind,
                        ElementKind::VoltageSource { .. }
                            | ElementKind::CurrentSource { .. }
                            | ElementKind::Resistor { .. }
                    )
            })
            .ok_or_else(|| {
                SpiceError::InvalidCircuit(format!("no independent source or resistor named {src}"))
            })?;
        resistor = matches!(
            c.elements().get(i).map(|e| &e.kind),
            Some(ElementKind::Resistor { .. })
        );
        i
    };
    if ![spec.start, spec.stop, spec.step]
        .iter()
        .all(|v| v.is_finite())
        || spec.step == 0.0
    {
        return Err(SpiceError::InvalidCircuit(
            "sweep start/stop/step must be finite and step non-zero".into(),
        ));
    }
    // A stop value that is a whole number of steps away must be reached even
    // when the division rounds just below (0.65 / 0.01 = 64.999…), as in
    // SPICE.
    let n = ((spec.stop - spec.start) / spec.step + 1e-9).floor();
    if n.is_nan() || n < 0.0 || n >= MAX_SWEEP_POINTS as f64 {
        return Err(SpiceError::Limit(format!(
            "sweep must produce 1..{MAX_SWEEP_POINTS} points"
        )));
    }
    let base = c.for_analysis()?;
    // Temperature changes values, never the structure: one layout serves all.
    let layout = Layout::new(&base);
    let mut out = DcSweepResult {
        sweep: Vec::new(),
        signals: BTreeMap::new(),
    };
    let mut guess = Vec::new();
    // Switches remember their state from point to point (hysteresis).
    let mut memory: Vec<ReactiveState> = Vec::new();
    for k in 0..=(n as usize) {
        let v = spec.start + spec.step * k as f64;
        let (x, op) = if temp_sweep {
            let mut hot = c.clone();
            hot.set_temperature(v)?;
            let hot = hot.for_analysis()?;
            let x = dc_solve(&hot, &layout, &[], &[], &guess, &memory)?;
            memory = settle(&hot, &layout, &x, &memory);
            let op = collect_op(&hot, &layout, &x, &memory);
            (x, op)
        } else if resistor {
            // A new value, never a new structure: the layout still serves.
            let mut changed = c.clone();
            if let Some(e) = changed.element_mut(&src) {
                e.kind = ElementKind::Resistor { ohms: v };
                e.kind
                    .validate()
                    .map_err(|m| SpiceError::InvalidCircuit(format!("{src} swept to {v}: {m}")))?;
            }
            let changed = changed.for_analysis()?;
            let x = dc_solve(&changed, &layout, &[], &[], &guess, &memory)?;
            memory = settle(&changed, &layout, &x, &memory);
            let op = collect_op(&changed, &layout, &x, &memory);
            (x, op)
        } else {
            let x = dc_solve(&base, &layout, &[(ei, v)], &[], &guess, &memory)?;
            memory = settle(&base, &layout, &x, &memory);
            let op = collect_op(&base, &layout, &x, &memory);
            (x, op)
        };
        guess = x;
        out.sweep.push(v);
        for (name, val) in op.node_voltages {
            out.signals
                .entry(format!("v({name})"))
                .or_default()
                .push(val);
        }
        for (name, val) in op.branch_currents {
            // Transistor terminal currents already carry their signal name.
            let key = if name.contains('(') {
                name
            } else {
                format!("i({name})")
            };
            out.signals.entry(key).or_default().push(val);
        }
        c.control().report((k + 1) as f64 / (n + 1.0));
    }
    Ok(out)
}

/// Frequencies of an `.ac` sweep (validated, bounded).
pub fn ac_frequencies(spec: &AcSpec) -> Result<Vec<f64>> {
    let AcSpec {
        sweep,
        points,
        fstart,
        fstop,
    } = *spec;
    if !(fstart.is_finite() && fstop.is_finite()) || fstart <= 0.0 || fstop < fstart {
        return Err(SpiceError::InvalidCircuit(
            "AC sweep needs 0 < fstart <= fstop (finite)".into(),
        ));
    }
    if points == 0 || points > MAX_AC_POINTS {
        return Err(SpiceError::Limit(format!(
            "AC points must be 1..={MAX_AC_POINTS}"
        )));
    }
    let f = match sweep {
        AcSweep::Lin => {
            if points == 1 {
                vec![fstart]
            } else {
                (0..points)
                    .map(|k| fstart + (fstop - fstart) * k as f64 / (points - 1) as f64)
                    .collect()
            }
        }
        AcSweep::Dec | AcSweep::Oct => {
            let base: f64 = if sweep == AcSweep::Dec { 10.0 } else { 2.0 };
            let total = ((fstop / fstart).log(base) * points as f64 + 1e-9).floor() + 1.0;
            if total > MAX_AC_POINTS as f64 {
                return Err(SpiceError::Limit(format!(
                    "AC sweep exceeds {MAX_AC_POINTS} points"
                )));
            }
            (0..total as usize)
                .map(|k| fstart * base.powf(k as f64 / points as f64))
                .collect()
        }
    };
    Ok(f)
}

/// The operating point a small-signal analysis linearises at: the solution
/// vector and the junction voltages (for switches and fuses their state,
/// 1 = on / blown), of a circuit from [`Circuit::for_analysis`].
pub(crate) fn small_signal_point(
    c: &Circuit,
    layout: &Layout,
) -> Result<(Vec<f64>, Vec<mna::Junction>)> {
    let op = dc_solve(c, layout, &[], &[], &[], &[])?;
    let mut junction = junctions(c, &op);
    // Switches and fuses are linear in the state of the operating point.
    for (slot, s) in junction.iter_mut().zip(settle(c, layout, &op, &[])) {
        if s.flag {
            slot[0] = 1.0;
        }
    }
    Ok((op, junction))
}

/// `.ac` — small-signal frequency response linearised at the operating point.
/// Sources without an AC excitation contribute nothing.
pub fn run_ac(c: &Circuit, spec: &AcSpec) -> Result<AcResult> {
    check_nonempty(c)?;
    if !c.elements().iter().any(|e| e.ac.is_some()) {
        return Err(SpiceError::InvalidCircuit(
            "no source has an AC excitation (e.g. `V1 in 0 DC 0 AC 1`)".into(),
        ));
    }
    let freqs = ac_frequencies(spec)?;
    let c = &c.for_analysis()?;
    let layout = Layout::new(c);
    let (op, junction) = small_signal_point(c, &layout)?;
    // Small-signal device currents are not reported yet: unknowns only.
    let names: Vec<(String, usize)> = signal_names(c, &layout)
        .into_iter()
        .filter_map(|(n, p)| match p {
            Probe::Unknown(i) => Some((n, i)),
            Probe::Device(_) | Probe::Terminal(..) | Probe::Drain(..) | Probe::Behavioural(_) => {
                None
            }
        })
        .collect();
    let mut series: Vec<ComplexSeries> = names.iter().map(|_| ComplexSeries::default()).collect();
    // Every frequency has the same pattern: one pivot search serves all.
    let mut lu = cc_math::sparse::LuCache::<Complex>::new();
    for (k, &f) in freqs.iter().enumerate() {
        c.control().check()?;
        let (m, rhs) = mna::assemble_ac(c, &layout, std::f64::consts::TAU * f, &junction, &op)?;
        let x = lu
            .solve(&m, &rhs)
            .map_err(|e| singular_to_error(c, &layout, e))?;
        for (s, (_, i)) in series.iter_mut().zip(&names) {
            let v = x.get(*i).copied().unwrap_or(Complex::ZERO);
            s.re.push(v.re);
            s.im.push(v.im);
        }
        c.control().report((k + 1) as f64 / freqs.len() as f64);
    }
    Ok(AcResult {
        freq: freqs,
        signals: names.into_iter().map(|(n, _)| n).zip(series).collect(),
    })
}

/// Mandatory transient time points from `t0`: the `tstep` output grid plus
/// source breakpoints, ascending. The flag marks breakpoints, where a
/// source's slope jumps and the local-truncation-error history has to
/// restart.
fn time_points(c: &Circuit, spec: &TranSpec, t0: f64) -> Result<Vec<(f64, bool)>> {
    let TranSpec {
        tstep,
        tstop,
        reltol,
        ..
    } = *spec;
    if !(tstep.is_finite() && tstop.is_finite() && tstep > 0.0 && tstop > 0.0) {
        return Err(SpiceError::InvalidCircuit(
            "tstep and tstop must be positive and finite".into(),
        ));
    }
    if !(t0.is_finite() && tstop > t0) {
        return Err(SpiceError::InvalidCircuit(format!(
            "tstop {tstop:e} s must be after the start {t0:e} s"
        )));
    }
    if let Some(r) = reltol
        && !(1e-9..=0.1).contains(&r)
    {
        return Err(SpiceError::InvalidCircuit(format!(
            "reltol {r:e} outside 1e-9..=0.1"
        )));
    }
    let n = ((tstop - t0) / tstep).ceil();
    if n.is_nan() || n >= MAX_TRAN_POINTS as f64 {
        return Err(SpiceError::Limit(format!(
            "tstop/tstep exceeds {MAX_TRAN_POINTS} points"
        )));
    }
    let n = n as usize;
    let mut pts: Vec<(f64, bool)> = (0..=n)
        .map(|k| ((t0 + k as f64 * tstep).min(tstop), k == 0))
        .collect();
    for e in c.elements() {
        if let ElementKind::VoltageSource { wave } | ElementKind::CurrentSource { wave } = &e.kind {
            pts.extend(
                wave.breakpoints(tstop, MAX_TRAN_POINTS)
                    .into_iter()
                    .filter(|t| *t > t0)
                    .map(|t| (t, true)),
            );
        }
        if pts.len() > 2 * MAX_TRAN_POINTS {
            return Err(SpiceError::Limit("too many source breakpoints".into()));
        }
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let eps = tstop * 1e-12;
    pts.dedup_by(|b, a| {
        let same = (b.0 - a.0).abs() <= eps;
        if same {
            a.1 |= b.1;
        }
        same
    });
    if pts.len() > MAX_TRAN_POINTS {
        return Err(SpiceError::Limit(format!(
            "more than {MAX_TRAN_POINTS} time points"
        )));
    }
    Ok(pts)
}

/// Relative tolerance of the local-truncation-error (LTE) step control.
pub const LTE_RELTOL: f64 = 1e-3;
/// Absolute LTE tolerance for capacitor voltages (V).
const LTE_VNTOL: f64 = 1e-6;
/// Absolute LTE tolerance for inductor currents (A).
const LTE_ABSTOL: f64 = 1e-9;
/// Two times closer than this fraction of the stop time are the same.
const TIME_EPS: f64 = 1e-12;
/// Length of the step that crosses a change made by a co-simulated device
/// (s): the rise time of a digital output, about.
pub const EDGE_TIME: f64 = 10e-9;
/// First step after t = 0 and after each source breakpoint, as a fraction of
/// the maximum step (or of the distance to the next breakpoint).
const FIRST_STEP_FRACTION: f64 = 0.01;

/// What the step control estimates for a [`Checked`] quantity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Estimate {
    /// Local truncation error of the integration rule (capacitor voltages,
    /// inductor currents: the integrated states).
    Truncation,
    /// Error of a straight line between output points, h²/8·|x″| (node
    /// voltages). This keeps waveforms, cursor readouts and measurements
    /// faithful where a nonlinear device switches between two grid points.
    Interpolation,
}

/// A quantity under step control: `x[a] − x[b]` (a missing index reads 0,
/// i.e. ground), with its absolute tolerance.
#[derive(Debug, Clone, Copy)]
struct Checked {
    a: Option<usize>,
    b: Option<usize>,
    abstol: f64,
    estimate: Estimate,
}

impl Checked {
    fn value(&self, x: &[f64]) -> f64 {
        let get = |i: Option<usize>| i.and_then(|i| x.get(i).copied()).unwrap_or(0.0);
        get(self.a) - get(self.b)
    }
}

/// Result of the error estimate for one candidate step.
#[derive(Debug, Clone, Copy)]
struct StepCheck {
    /// Worst error-to-tolerance ratio (> 1 rejects the step).
    worst: f64,
    /// Step factor that would bring every estimate exactly to its tolerance.
    ideal: f64,
}

/// Error estimates for the step from `hist`'s last point to `(t, x)`, from
/// divided differences over the most recent points: LTE ≈ h³/12·|x‴|
/// (trapezoidal) or h²/2·|x″| (backward Euler), the textbook error terms of
/// the two rules, and h²/8·|x″| for straight-line interpolation. `None`
/// while the history is too short for any estimate.
fn step_check(
    method: IntegrationMethod,
    reltol: f64,
    hist: &[(f64, Vec<f64>)],
    t: f64,
    x: &[f64],
    checked: &[Checked],
) -> Option<StepCheck> {
    let (t_prev, x_prev) = hist.last()?;
    let h = t - t_prev;
    let mut out: Option<StepCheck> = None;
    for q in checked {
        // (previous points needed, power of h in the error)
        let (need, power) = match (q.estimate, method) {
            (Estimate::Truncation, IntegrationMethod::Trapezoidal) => (3, 3.0),
            (Estimate::Truncation, IntegrationMethod::BackwardEuler) => (2, 2.0),
            (Estimate::Interpolation, _) => (2, 2.0),
        };
        let Some(tail) = hist
            .len()
            .checked_sub(need)
            .and_then(|from| hist.get(from..))
        else {
            continue;
        };
        // Points (t_k, y_k) for this quantity, oldest first (at most 4).
        let mut ts = [0.0_f64; 4];
        let mut ys = [0.0_f64; 4];
        let m = tail.len() + 1;
        for ((tk, yk), (tp, xp)) in ts.iter_mut().zip(ys.iter_mut()).zip(tail) {
            *tk = *tp;
            *yk = q.value(xp);
        }
        if let (Some(tk), Some(yk)) = (ts.get_mut(tail.len()), ys.get_mut(tail.len())) {
            *tk = t;
            *yk = q.value(x);
        }
        // In-place divided differences: after pass k, ys[j] holds
        // f[t_j .. t_{j+k}].
        for k in 1..m {
            for j in 0..m - k {
                let (Some(&a), Some(&b), Some(&t0), Some(&t1)) =
                    (ys.get(j), ys.get(j + 1), ts.get(j), ts.get(j + k))
                else {
                    return None;
                };
                let dt = t1 - t0;
                if dt <= 0.0 {
                    return None;
                }
                if let Some(slot) = ys.get_mut(j) {
                    *slot = (b - a) / dt;
                }
            }
        }
        let dd = ys.first().copied().unwrap_or(0.0).abs();
        let err = match (q.estimate, method) {
            // h³/12 · 6·f[t0..t3]
            (Estimate::Truncation, IntegrationMethod::Trapezoidal) => h * h * h * dd / 2.0,
            // h²/2 · 2·f[t0..t2]
            (Estimate::Truncation, IntegrationMethod::BackwardEuler) => h * h * dd,
            // h²/8 · 2·f[t0..t2]
            (Estimate::Interpolation, _) => h * h * dd / 4.0,
        };
        let scale = q.value(x).abs().max(q.value(x_prev).abs());
        let r = err / (reltol * scale + q.abstol);
        if !r.is_finite() {
            return None;
        }
        let ideal = if r > 0.0 {
            r.powf(-1.0 / power)
        } else {
            f64::INFINITY
        };
        out = Some(match out {
            None => StepCheck { worst: r, ideal },
            Some(o) => StepCheck {
                worst: o.worst.max(r),
                ideal: o.ideal.min(ideal),
            },
        });
    }
    out
}

/// Capacitor / inductor states after an accepted step of size `h` that
/// ended at solution `x`.
fn advance_state(
    c: &Circuit,
    layout: &Layout,
    x: &[f64],
    h: f64,
    method: IntegrationMethod,
    state: &mut [ReactiveState],
) {
    for (ei, e) in c.elements().iter().enumerate() {
        let v = mna::node_voltage(x, e.nodes.0) - mna::node_voltage(x, e.nodes.1);
        let Some(s) = state.get_mut(ei) else { continue };
        match e.kind {
            ElementKind::Capacitor { farads } => {
                let (g, ieq) = mna::cap_companion(farads, h, method, *s);
                *s = ReactiveState {
                    v,
                    i: g * v - ieq,
                    ..*s
                };
            }
            ElementKind::Inductor { .. } => {
                let i = layout
                    .branch
                    .get(ei)
                    .copied()
                    .flatten()
                    .and_then(|b| x.get(b).copied())
                    .unwrap_or(0.0);
                *s = ReactiveState { v, i, ..*s };
            }
            ElementKind::Switch {
                model, ref control, ..
            } => {
                s.flag = model.energised(s.flag, mna::switch_control(layout, ei, control, x));
            }
            // `i` keeps the current of the solved step; the fuse melts once
            // its heat reaches the melting integral.
            ElementKind::Fuse { model, .. } => {
                s.i = v * model.conductance(s.flag);
                if !s.flag {
                    s.heat = model.heat_after(s.heat, s.i, h);
                    s.flag = s.heat >= model.i2t;
                }
            }
            ElementKind::Diode { model } if model.has_charge() => {
                let vt = c.thermal_voltage();
                let (i, _) = mna::charge_companion(&model, vt, v, h, method, *s);
                *s = ReactiveState { v, i, ..*s };
            }
            ElementKind::Bjt { model, .. } if model.has_charge() => {
                let [vbe, vbc, _] = junction_voltages(e, |n| mna::node_voltage(x, n));
                let (ibe, ibc) = mna::bjt_charge_currents(
                    &model,
                    c.thermal_voltage(),
                    (vbe, vbc),
                    h,
                    method,
                    *s,
                );
                *s = ReactiveState {
                    v: vbe,
                    i: ibe,
                    v2: vbc,
                    i2: ibc,
                    ..*s
                };
            }
            ElementKind::Mosfet {
                model, geometry, ..
            } => {
                let j = junction_voltages(e, |n| mna::node_voltage(x, n));
                let [(i, _), (i2, _), (i3, _)] = mna::mos_charge_currents(
                    &model,
                    &geometry,
                    j,
                    c.thermal_voltage(),
                    h,
                    method,
                    *s,
                );
                let [vgs, vds, vbs] = j;
                *s = ReactiveState {
                    v: vgs,
                    i,
                    v2: vgs - vds,
                    i2,
                    v3: vgs - vbs,
                    i3,
                    ..*s
                };
            }
            ElementKind::Bsim4Junction { ref junction } => {
                *s = mna::junction_charge_state(junction, v, Some((h, method, *s)));
            }
            _ => {
                if let Some((device, ..)) = e.kind.four_terminal() {
                    let j = junction_voltages(e, |n| mna::node_voltage(x, n));
                    *s = mna::terminal_charge_state(device, j, Some((h, method, *s)));
                }
            }
        }
    }
}

/// Resolution, as a fraction of `tstep`, to which a transient locates the
/// instant a switch flips or a fuse melts: a step stops just before it,
/// and a step of at most three times this length crosses it.
const EVENT_RESOLUTION: f64 = 1e-4;

/// Where `level` lies between `a` and `b`, as a fraction in 0..=1.
fn crossing(a: f64, b: f64, level: f64) -> f64 {
    let d = b - a;
    let f = (level - a) / d;
    if f.is_finite() {
        f.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// The earliest discrete event in the step of length `h` from `x_prev` to
/// `x` (a switch changing state, a fuse melting), as a fraction of the
/// step estimated by linear interpolation; `None` if nothing changes.
fn event_fraction(
    c: &Circuit,
    layout: &Layout,
    (x_prev, x): (&[f64], &[f64]),
    h: f64,
    state: &[ReactiveState],
) -> Option<f64> {
    let mut first: Option<f64> = None;
    for (ei, e) in c.elements().iter().enumerate() {
        let Some(s) = state.get(ei) else { continue };
        let f = match &e.kind {
            ElementKind::Switch { model, control, .. } => {
                let now = mna::switch_control(layout, ei, control, x);
                if model.energised(s.flag, now) == s.flag {
                    continue;
                }
                let before = mna::switch_control(layout, ei, control, x_prev);
                crossing(before, now, model.threshold(s.flag))
            }
            ElementKind::Fuse { model, .. } if !s.flag => {
                let v = mna::node_voltage(x, e.nodes.0) - mna::node_voltage(x, e.nodes.1);
                let heat = model.heat_after(s.heat, v * model.conductance(false), h);
                if heat < model.i2t {
                    continue;
                }
                crossing(s.heat, heat, model.i2t)
            }
            _ => continue,
        };
        first = Some(first.map_or(f, |g: f64| g.min(f)));
    }
    first
}

/// `.ic` node voltages as `(unknown index, volts)`, checked.
fn initial_node_voltages(c: &Circuit, spec: &TranSpec) -> Result<Vec<(usize, f64)>> {
    if spec.ic.len() > crate::circuit::MAX_NODES {
        return Err(SpiceError::Limit("too many .ic entries".into()));
    }
    spec.ic
        .iter()
        .map(|(name, &v)| {
            if !v.is_finite() {
                return Err(SpiceError::InvalidCircuit(format!(
                    ".ic v({name}) must be finite"
                )));
            }
            let node = c.find_node(name).ok_or_else(|| {
                SpiceError::InvalidCircuit(format!(".ic names unknown node {name:?}"))
            })?;
            let i = mna::idx(node).ok_or_else(|| {
                SpiceError::InvalidCircuit(".ic cannot set the ground node".into())
            })?;
            Ok((i, v))
        })
        .collect()
}

/// Start of a `uic` transient: no operating point. Capacitors start at their
/// `IC=` voltage (else the difference of their nodes' `.ic` values, else
/// 0 V), inductors at their `IC=` current (else 0 A). The t = 0 solution is
/// made consistent with that state by one backward-Euler step of negligible
/// length, in which capacitors act as stiff voltage sources and inductors as
/// stiff current sources; it also yields the capacitor currents at t = 0+
/// that the trapezoidal rule needs.
fn uic_start(
    c: &Circuit,
    layout: &Layout,
    spec: &TranSpec,
    ic_nodes: &[(usize, f64)],
) -> Result<(Vec<f64>, Vec<ReactiveState>)> {
    let node_ic = |n: crate::NodeId| {
        mna::idx(n)
            .and_then(|i| ic_nodes.iter().find(|(j, _)| *j == i))
            .map_or(0.0, |(_, v)| *v)
    };
    // Terminal behind each internal device node (the split-off resistor
    // runs from it), so junctions start from the user's `.ic` values.
    let outer: BTreeMap<crate::NodeId, crate::NodeId> = c
        .elements()
        .iter()
        .filter(|e| crate::circuit::is_internal(&e.name))
        .map(|e| (e.nodes.1, e.nodes.0))
        .collect();
    let terminal_ic = |n: crate::NodeId| node_ic(outer.get(&n).copied().unwrap_or(n));
    let mut state: Vec<ReactiveState> = c
        .elements()
        .iter()
        .map(|e| {
            if e.ic.is_some_and(|v| !v.is_finite()) {
                return Err(SpiceError::InvalidCircuit(format!(
                    "{}: initial condition must be finite",
                    e.name
                )));
            }
            Ok(match e.kind {
                ElementKind::Capacitor { .. } => ReactiveState {
                    v: e.ic
                        .unwrap_or_else(|| node_ic(e.nodes.0) - node_ic(e.nodes.1)),
                    ..ReactiveState::default()
                },
                ElementKind::Inductor { .. } => ReactiveState {
                    i: e.ic.unwrap_or(0.0),
                    ..ReactiveState::default()
                },
                ElementKind::Switch { on, .. } => ReactiveState {
                    flag: on,
                    ..ReactiveState::default()
                },
                // A cold fuse.
                ElementKind::Fuse { blown, .. } => ReactiveState {
                    flag: blown,
                    ..ReactiveState::default()
                },
                // Like a capacitor without its own IC: the terminal values.
                ElementKind::Diode { .. }
                | ElementKind::Bjt { .. }
                | ElementKind::Mosfet { .. }
                | ElementKind::Bsim3 { .. }
                | ElementKind::Bsim4 { .. }
                | ElementKind::Bsim4Access { .. }
                | ElementKind::Bsim4Junction { .. } => {
                    junction_state(&e.kind, junction_voltages(e, terminal_ic))
                }
                _ => ReactiveState::default(),
            })
        })
        .collect::<Result<_>>()?;
    // `.ic` node values double as the Newton starting point, which helps
    // nonlinear circuits find the intended solution.
    let mut guess = vec![0.0; layout.size];
    for &(i, v) in ic_nodes {
        if let Some(g) = guess.get_mut(i) {
            *g = v;
        }
    }
    let h = spec.tstep * UIC_START_STEP;
    let mode = Mode::Tran {
        t: 0.0,
        h,
        method: IntegrationMethod::BackwardEuler,
        state: &state,
    };
    let x0 = newton(c, layout, &mode, &guess).map_err(|e| match e {
        SpiceError::NoConvergence(m) => {
            SpiceError::NoConvergence(format!("initial conditions (uic): {m}"))
        }
        other => other,
    })?;
    advance_state(
        c,
        layout,
        &x0,
        h,
        IntegrationMethod::BackwardEuler,
        &mut state,
    );
    Ok((x0, state))
}

/// Length of the consistency step at the start of a `uic` transient, as a
/// fraction of `tstep`: short enough that the states do not move measurably,
/// long enough that capacitor currents keep ~8 significant digits.
const UIC_START_STEP: f64 = 1e-7;

/// `.tran` — transient analysis starting from the DC operating point (or,
/// with `uic`, from the elements' initial conditions).
///
/// The internal step adapts to the local truncation error (D18): it shrinks
/// where signals bend sharply and grows back up to `tstep`. Every `tstep`
/// grid point and every source breakpoint is hit exactly, so the result
/// holds the grid plus any extra points the error control added.
pub fn run_tran(c: &Circuit, spec: &TranSpec) -> Result<TranResult> {
    run_tran_segment(c, spec, None).map(|(r, _)| r)
}

/// Where a transient stopped: the solution, the state of every capacitor,
/// inductor, junction, switch and fuse, and the step control's history.
/// [`run_tran_segment`] continues from it, also after element values have
/// changed (a switch thrown by hand), as long as the circuit has the same
/// elements and nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct TranCheckpoint {
    t: f64,
    x: Vec<f64>,
    state: Vec<ReactiveState>,
    hist: Vec<(f64, Vec<f64>)>,
    h_next: f64,
    elements: Vec<String>,
    nodes: Vec<String>,
}

impl TranCheckpoint {
    /// Simulated time of the checkpoint (seconds).
    pub fn time(&self) -> f64 {
        self.t
    }

    /// Whether [`run_tran_segment`] can continue `c` from here: the same
    /// elements and nodes (values may differ).
    pub fn fits(&self, c: &Circuit) -> bool {
        c.for_analysis().is_ok_and(|a| {
            a.node_names() == self.nodes.as_slice()
                && a.elements().len() == self.elements.len()
                && a.elements()
                    .iter()
                    .zip(&self.elements)
                    .all(|(e, n)| e.name == *n)
        })
    }

    /// Discrete state of element `name`: whether a switch is energised
    /// (control past its threshold) or a fuse has melted.
    pub fn flag(&self, name: &str) -> Option<bool> {
        let k = self.elements.iter().position(|e| e == name)?;
        self.state.get(k).map(|s| s.flag)
    }
}

/// A transient from the operating point (or `uic`) when `from` is `None`,
/// otherwise from the checkpoint's time and state to `spec.tstop` (times
/// are absolute, so sources keep their phase). Returns the samples of
/// this segment, starting with the checkpoint's own point, and the
/// checkpoint at `tstop`. A segment from a checkpoint ignores `uic` and
/// `ic`; it fails when the circuit's elements or nodes differ from the
/// checkpoint's.
pub fn run_tran_segment(
    c: &Circuit,
    spec: &TranSpec,
    from: Option<&TranCheckpoint>,
) -> Result<(TranResult, TranCheckpoint)> {
    run_tran_with(c, spec, from, None)
}

/// [`run_tran_segment`] with devices that run along with the transient
/// (see [`crate::cosim`]). Every change they make is a time point of the
/// result, followed by one [`EDGE_TIME`] later.
pub fn run_tran_with(
    c: &Circuit,
    spec: &TranSpec,
    from: Option<&TranCheckpoint>,
    mut devices: Option<&mut dyn CoDevices>,
) -> Result<(TranResult, TranCheckpoint)> {
    check_nonempty(c)?;
    let mut circuit = c.for_analysis()?;
    let layout = Layout::new(&circuit);
    if let Some(d) = devices.as_deref_mut() {
        let values = d.attach(&circuit)?;
        set_resistances(&mut circuit, &values)?;
    }
    let c = &circuit;
    let t0 = from.map_or(0.0, |f| f.t);
    let pts = time_points(c, spec, t0)?;
    let elements: Vec<String> = c.elements().iter().map(|e| e.name.clone()).collect();
    let nodes: Vec<String> = c.node_names().to_vec();
    let (x0, mut state) = if let Some(f) = from {
        if f.elements != elements
            || f.nodes != nodes
            || f.x.len() != layout.size
            || f.state.len() != elements.len()
        {
            return Err(SpiceError::InvalidCircuit(
                "the circuit's elements or nodes changed since the checkpoint".into(),
            ));
        }
        (f.x.clone(), f.state.clone())
    } else if spec.uic {
        let ic_nodes = initial_node_voltages(c, spec)?;
        uic_start(c, &layout, spec, &ic_nodes)?
    } else {
        let ic_nodes = initial_node_voltages(c, spec)?;
        // Operating point, with `.ic` nodes held at their values.
        let x0 = dc_solve(c, &layout, &[], &ic_nodes, &[], &[])?;
        let discrete = settle(c, &layout, &x0, &[]);
        let state = c
            .elements()
            .iter()
            .zip(&layout.branch)
            .zip(&discrete)
            .map(|((e, b), d)| match e.kind {
                ElementKind::Capacitor { .. } => ReactiveState {
                    v: mna::node_voltage(&x0, e.nodes.0) - mna::node_voltage(&x0, e.nodes.1),
                    ..ReactiveState::default()
                },
                ElementKind::Inductor { .. } => ReactiveState {
                    i: b.and_then(|b| x0.get(b).copied()).unwrap_or(0.0),
                    ..ReactiveState::default()
                },
                // A junction starts with the charge of its operating point.
                ElementKind::Diode { .. }
                | ElementKind::Bjt { .. }
                | ElementKind::Mosfet { .. }
                | ElementKind::Bsim3 { .. }
                | ElementKind::Bsim4 { .. }
                | ElementKind::Bsim4Access { .. }
                | ElementKind::Bsim4Junction { .. } => {
                    junction_state(&e.kind, junction_voltages(e, |n| mna::node_voltage(&x0, n)))
                }
                ElementKind::Switch { .. } => *d,
                // A fuse starts with the heat of its operating-point current
                // (it melts at once if that current is above `imin`).
                ElementKind::Fuse { model, .. } => {
                    let v = mna::node_voltage(&x0, e.nodes.0) - mna::node_voltage(&x0, e.nodes.1);
                    let i = v * model.conductance(d.flag);
                    ReactiveState {
                        i,
                        heat: if d.flag { 0.0 } else { i * i * model.tau() },
                        ..*d
                    }
                }
                _ => ReactiveState::default(),
            })
            .collect();
        (x0, state)
    };

    // Quantities under step control: capacitor and charge-storing junction
    // voltages and inductor currents (truncation error), node voltages
    // (interpolation error).
    let mut checked: Vec<Checked> = c
        .elements()
        .iter()
        .zip(&layout.branch)
        .filter_map(|(e, b)| match e.kind {
            ElementKind::Capacitor { .. } => Some(Checked {
                a: mna::idx(e.nodes.0),
                b: mna::idx(e.nodes.1),
                abstol: LTE_VNTOL,
                estimate: Estimate::Truncation,
            }),
            ElementKind::Inductor { .. } => Some(Checked {
                a: *b,
                b: None,
                abstol: LTE_ABSTOL,
                estimate: Estimate::Truncation,
            }),
            ElementKind::Diode { model } if model.has_charge() => Some(Checked {
                a: mna::idx(e.nodes.0),
                b: mna::idx(e.nodes.1),
                abstol: LTE_VNTOL,
                estimate: Estimate::Truncation,
            }),
            ElementKind::Bsim4Junction { .. } => Some(Checked {
                a: mna::idx(e.nodes.0),
                b: mna::idx(e.nodes.1),
                abstol: LTE_VNTOL,
                estimate: Estimate::Truncation,
            }),
            _ => None,
        })
        .collect();
    // A charge-storing transistor: both junction voltages.
    for e in c.elements() {
        if let ElementKind::Bjt { model, base } = &e.kind
            && model.has_charge()
        {
            for other in [e.nodes.1, e.nodes.0] {
                checked.push(Checked {
                    a: mna::idx(*base),
                    b: mna::idx(other),
                    abstol: LTE_VNTOL,
                    estimate: Estimate::Truncation,
                });
            }
        }
    }
    checked.extend((0..layout.nodes).map(|i| Checked {
        a: Some(i),
        b: None,
        abstol: LTE_VNTOL,
        estimate: Estimate::Interpolation,
    }));
    let breakpoints: Vec<f64> = pts.iter().filter(|p| p.1).map(|p| p.0).collect();
    let next_breakpoint = |t: f64| {
        let i = breakpoints.partition_point(|&b| b <= t);
        breakpoints.get(i).copied().unwrap_or(spec.tstop)
    };

    let names = signal_names(c, &layout);
    let mut signals: Vec<Vec<f64>> = names
        .iter()
        .map(|_| Vec::with_capacity(pts.len()))
        .collect();
    record(&mut signals, &names, (c, &layout), (t0, &x0), &state);

    // After a device changed the circuit: the length of the step that
    // crosses the jump, taken with backward Euler, which damps it.
    let mut edge: Option<f64> = None;
    let hmax = spec.tstep;
    let hmin = spec.tstep * 1e-9;
    let slack = spec.tstep * EVENT_RESOLUTION;
    let mut t = t0;
    let mut x_prev = x0.clone();
    let (mut hist, mut h_next) = match from {
        Some(f) if !f.hist.is_empty() => (f.hist.clone(), f.h_next.min(hmax)),
        _ => (
            vec![(t0, x0)],
            FIRST_STEP_FRACTION * hmax.min(next_breakpoint(t0) - t0),
        ),
    };
    let mut time = Vec::with_capacity(pts.len());
    time.push(t0);
    let mut retries = 0usize;
    // A step length that ends just past a switching instant.
    let mut forced: Option<f64> = None;
    let mut steps = 0usize;
    'segment: for &(target, is_breakpoint) in pts.iter().skip(1) {
        while target - t > spec.tstop * TIME_EPS {
            if spec.max_steps.is_some_and(|n| steps >= n) && t > t0 {
                break 'segment;
            }
            let mut stop = target;
            if let Some(d) = devices.as_deref_mut()
                && let Some(at) = d.next_change()
            {
                if at - t <= spec.tstop * TIME_EPS {
                    let values = d.take_changes();
                    set_resistances(&mut circuit, &values)?;
                    edge = Some(EDGE_TIME);
                    forced = None;
                    continue;
                }
                stop = stop.min(at);
            }
            let c = &circuit;
            let method = if edge.is_some() {
                IntegrationMethod::BackwardEuler
            } else {
                spec.method
            };
            let gap = stop - t;
            // Take the whole gap when it is at most ~10 % longer than the
            // proposed step, so the grid is not split into a long and a
            // short step; otherwise split it evenly.
            let h = match forced.take().or(edge) {
                Some(f) if f < gap => f,
                _ => gap / (gap / h_next - 0.1).ceil().max(1.0),
            };
            let t_new = if h >= gap { stop } else { t + h };
            let mode = Mode::Tran {
                t: t_new,
                h,
                method,
                state: &state,
            };
            steps += 1;
            let x = match newton(c, &layout, &mode, &x_prev) {
                Ok(x) => x,
                Err(SpiceError::NoConvergence(m)) => {
                    if retries >= MAX_SUBDIVISIONS || h < hmin {
                        return Err(SpiceError::NoConvergence(format!(
                            "transient at t={t:e} s: {m}"
                        )));
                    }
                    retries += 1;
                    h_next = h / 8.0;
                    edge = edge.map(|_| h / 8.0);
                    continue;
                }
                Err(e) => return Err(e),
            };
            // A switch that flips (or a fuse that melts) inside the step:
            // retry with a step that stops just before the instant, then
            // cross it with a very short one, so that the state changes
            // within `slack` of the right time. The error history then
            // restarts as at a breakpoint.
            let event = event_fraction(c, &layout, (&x_prev, &x), h, &state);
            if let Some(f) = event
                && h > 3.0 * slack
                && retries < MAX_SUBDIVISIONS
            {
                retries += 1;
                forced = Some(if f * h > 2.0 * slack {
                    f * h - slack
                } else {
                    f * h + slack
                });
                continue;
            }
            if event.is_none() && edge.is_none() {
                // Error control: reject and retry smaller, or accept and
                // pick the next step from the same estimate (safety factor
                // 0.9).
                match step_check(
                    spec.method,
                    spec.reltol.unwrap_or(LTE_RELTOL),
                    &hist,
                    t_new,
                    &x,
                    &checked,
                ) {
                    Some(e) if e.worst > 1.0 && h > hmin && retries < MAX_SUBDIVISIONS => {
                        retries += 1;
                        h_next = (h * (0.9 * e.ideal).clamp(0.125, 0.9)).max(hmin);
                        continue;
                    }
                    Some(e) => h_next = h * (0.9 * e.ideal).clamp(0.25, 2.0),
                    None => h_next = h * 2.0,
                }
            }
            h_next = h_next.min(hmax);
            // The devices follow through the solved step. When one changes
            // the circuit inside it, the step is taken again up to there;
            // the devices are already at that instant and wait.
            if let Some(d) = devices.as_deref_mut()
                && d.next_change().is_none()
            {
                d.run(&CoStep {
                    t0: t,
                    t1: t_new,
                    x0: &x_prev,
                    x1: &x,
                })?;
                if d.next_change()
                    .is_some_and(|at| t_new - at > spec.tstop * TIME_EPS)
                {
                    continue;
                }
            }

            advance_state(c, &layout, &x, h, method, &mut state);
            record(&mut signals, &names, (c, &layout), (t_new, &x), &state);
            time.push(t_new);
            if time.len() > MAX_TRAN_POINTS {
                return Err(SpiceError::Limit(format!(
                    "more than {MAX_TRAN_POINTS} time points"
                )));
            }
            if edge.take().is_some() || event.is_some() {
                hist.clear();
                h_next = (FIRST_STEP_FRACTION * hmax.min(next_breakpoint(t_new) - t_new)).max(hmin);
            }
            hist.push((t_new, x.clone()));
            if hist.len() > 4 {
                hist.remove(0);
            }
            t = t_new;
            x_prev = x;
            circuit.control().report((t - t0) / (spec.tstop - t0));
        }
        if is_breakpoint {
            // The slope of a source jumps here: old points no longer
            // describe the solution, and the next step starts small.
            hist.clear();
            hist.push((t, x_prev.clone()));
            h_next = h_next
                .min(FIRST_STEP_FRACTION * hmax.min(next_breakpoint(t) - t))
                .max(hmin);
        }
    }
    let checkpoint = TranCheckpoint {
        t,
        x: x_prev,
        state,
        hist,
        h_next,
        elements,
        nodes,
    };
    Ok((
        TranResult {
            time,
            signals: names.into_iter().map(|(n, _)| n).zip(signals).collect(),
        },
        checkpoint,
    ))
}

/// Where a recorded transient signal comes from.
#[derive(Debug, Clone, Copy)]
enum Probe {
    /// An entry of the MNA solution vector (node voltage or branch current).
    Unknown(usize),
    /// Current through a device without its own branch (element index):
    /// resistors and diodes from node voltages, capacitors from their
    /// companion state.
    Device(usize),
    /// Current into terminal `k` (0 collector, 1 base, 2 emitter) of the
    /// transistor at element index `ei`.
    Terminal(usize, usize),
    /// Drain current of the MOSFET at element index `ei`, with the index of
    /// its hidden drain-bulk junction diode.
    Drain(usize, Option<usize>),
    /// Current of the behavioural current source at element index `ei`.
    Behavioural(usize),
}

fn signal_names(c: &Circuit, layout: &Layout) -> Vec<(String, Probe)> {
    let mut v: Vec<(String, Probe)> = c
        .node_names()
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, n)| !crate::circuit::is_internal(n))
        .map(|(i, n)| (format!("v({n})"), Probe::Unknown(i - 1)))
        .collect();
    for (ei, (e, b)) in c.elements().iter().zip(&layout.branch).enumerate() {
        if crate::circuit::is_internal(&e.name) {
            continue;
        }
        match (b, &e.kind) {
            (Some(b), _) => v.push((format!("i({})", e.name), Probe::Unknown(*b))),
            (
                None,
                ElementKind::Resistor { .. }
                | ElementKind::Capacitor { .. }
                | ElementKind::Diode { .. }
                | ElementKind::Switch { .. }
                | ElementKind::Fuse { .. },
            ) => v.push((format!("i({})", e.name), Probe::Device(ei))),
            (None, ElementKind::Bjt { .. }) => {
                for (k, key) in ["ic", "ib", "ie"].iter().enumerate() {
                    v.push((format!("{key}({})", e.name), Probe::Terminal(ei, k)));
                }
            }
            (
                None,
                ElementKind::Mosfet { .. } | ElementKind::Bsim3 { .. } | ElementKind::Bsim4 { .. },
            ) => {
                let junction = drain_junction(c, &e.name);
                v.push((format!("id({})", e.name), Probe::Drain(ei, junction)));
            }
            (None, ElementKind::Behavioural { current: true, .. }) => {
                v.push((format!("i({})", e.name), Probe::Behavioural(ei)));
            }
            _ => {}
        }
    }
    v
}

/// Current from terminal 1 to terminal 2 of element `ei` at solution `x`.
fn device_current(c: &Circuit, ei: usize, x: &[f64], state: &[ReactiveState]) -> f64 {
    let Some(e) = c.elements().get(ei) else {
        return 0.0;
    };
    let vd = mna::node_voltage(x, e.nodes.0) - mna::node_voltage(x, e.nodes.1);
    match &e.kind {
        ElementKind::Resistor { ohms } if *ohms != 0.0 => vd / ohms,
        // Junction current plus the current charging its capacitance.
        ElementKind::Diode { model } => {
            let charge = if model.has_charge() {
                state.get(ei).map_or(0.0, |s| s.i)
            } else {
                0.0
            };
            mna::diode_iv(vd, model, c.thermal_voltage()).0 + charge
        }
        ElementKind::Capacitor { .. } | ElementKind::Fuse { .. } => {
            state.get(ei).map_or(0.0, |s| s.i)
        }
        ElementKind::Switch { model, .. } => {
            vd * model.conductance(state.get(ei).is_some_and(|s| s.flag))
        }
        _ => 0.0,
    }
}

/// Index of the hidden drain-bulk junction diode of MOSFET `name`.
fn drain_junction(c: &Circuit, name: &str) -> Option<usize> {
    c.element_index(&format!("{name}:dbd"))
}

/// Conduction current into the drain of MOSFET `e` at solution `x`: the
/// channel plus the drain-bulk junction diode `junction` (static part;
/// capacitive currents are not included).
fn drain_current(c: &Circuit, e: &crate::Element, x: &[f64], junction: Option<usize>) -> f64 {
    let v = junction_voltages(e, |n| mna::node_voltage(x, n));
    let (p, channel) = match &e.kind {
        ElementKind::Mosfet {
            model, geometry, ..
        } => {
            let [vgs, vds, vbs] = v;
            let d = crate::mosfet::dc(vgs, vds, vbs, model, geometry, c.thermal_voltage());
            (model.channel.sign(), d.ids)
        }
        // With the impact ionisation and tunnelling at the drain.
        kind => {
            let Some((d, ..)) = kind.four_terminal() else {
                return 0.0;
            };
            let [_, into_drain, _] = d.terminals(v).into;
            (d.sign(), into_drain.v)
        }
    };
    let channel = p * channel;
    let diode = junction
        .and_then(|j| c.elements().get(j))
        .and_then(|d| match &d.kind {
            ElementKind::Diode { model } => {
                let v = mna::node_voltage(x, d.nodes.0) - mna::node_voltage(x, d.nodes.1);
                Some(mna::diode_iv(v, model, c.thermal_voltage()).0)
            }
            ElementKind::Bsim4Junction { junction } => {
                let v = mna::node_voltage(x, d.nodes.0) - mna::node_voltage(x, d.nodes.1);
                Some(junction.current(v).0 + mna::GMIN * v)
            }
            _ => None,
        })
        .unwrap_or(0.0);
    // n-channel: the diode runs bulk → drain (out of the drain node);
    // p-channel: drain → bulk (into the drain terminal).
    channel - p * diode
}

/// Currents into the collector, base and emitter of transistor `e` at
/// solution `x`, including the charging currents of `state` (transient).
fn terminal_currents(
    c: &Circuit,
    e: &crate::Element,
    x: &[f64],
    state: Option<&ReactiveState>,
) -> [f64; 3] {
    let ElementKind::Bjt { model, .. } = &e.kind else {
        return [0.0; 3];
    };
    let [vbe, vbc, _] = junction_voltages(e, |n| mna::node_voltage(x, n));
    let d = crate::bjt::dc(vbe, vbc, model, c.thermal_voltage());
    let (mut ic, mut ib) = (d.ic, d.ib);
    if let Some(s) = state.filter(|_| model.has_charge()) {
        ib += s.i + s.i2;
        ic -= s.i2;
    }
    let p = model.polarity.sign();
    [p * ic, p * ib, -p * (ic + ib)]
}

fn record(
    signals: &mut [Vec<f64>],
    names: &[(String, Probe)],
    (c, layout): (&Circuit, &Layout),
    (t, x): (f64, &[f64]),
    state: &[ReactiveState],
) {
    for (sig, (_, probe)) in signals.iter_mut().zip(names) {
        sig.push(match *probe {
            Probe::Behavioural(ei) => match c.elements().get(ei).map(|e| &e.kind) {
                Some(ElementKind::Behavioural { expr, .. }) => {
                    mna::behavioural(c, layout, ei, expr, t, x).map_or(0.0, |(i, _)| i)
                }
                _ => 0.0,
            },
            Probe::Unknown(i) => x.get(i).copied().unwrap_or(0.0),
            Probe::Device(ei) => device_current(c, ei, x, state),
            Probe::Drain(ei, junction) => c
                .elements()
                .get(ei)
                .map_or(0.0, |e| drain_current(c, e, x, junction)),
            Probe::Terminal(ei, k) => c.elements().get(ei).map_or(0.0, |e| {
                let [ic, ib, ie] = terminal_currents(c, e, x, state.get(ei));
                match k {
                    0 => ic,
                    1 => ib,
                    _ => ie,
                }
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ElementKind as K, Waveform};

    fn divider() -> Circuit {
        let mut c = Circuit::new();
        c.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::dc(10.0),
            },
            "in",
            "0",
        )
        .unwrap();
        c.add_between("R1", K::Resistor { ohms: 1000.0 }, "in", "out")
            .unwrap();
        c.add_between("R2", K::Resistor { ohms: 3000.0 }, "out", "0")
            .unwrap();
        c
    }

    #[test]
    fn op_voltage_divider() {
        let op = run_op(&divider()).unwrap();
        assert!((op.node_voltages["out"] - 7.5).abs() < 1e-6, "{op:?}");
        assert!((op.branch_currents["v1"] + 2.5e-3).abs() < 1e-9);
        // Device currents: the same 2.5 mA flows through both resistors.
        assert!((op.branch_currents["r1"] - 2.5e-3).abs() < 1e-9, "{op:?}");
        assert!((op.branch_currents["r2"] - 2.5e-3).abs() < 1e-9);
    }

    fn diode_with(model: crate::DiodeModel, source: Waveform) -> Circuit {
        let mut c = Circuit::new();
        c.add_between("V1", K::VoltageSource { wave: source }, "in", "0")
            .unwrap();
        c.add_between("R1", K::Resistor { ohms: 100.0 }, "in", "a")
            .unwrap();
        c.add_between("D1", K::Diode { model }, "a", "0").unwrap();
        c
    }

    #[test]
    fn series_resistance_uses_a_hidden_internal_node() {
        let model = crate::DiodeModel {
            rs: 20.0,
            ..crate::DiodeModel::DEFAULT
        };
        let c = diode_with(model, Waveform::dc(5.0));
        let inner = c.for_analysis().unwrap();
        assert_eq!(inner.elements().len(), 4);
        assert!(inner.node_names().iter().any(|n| n == "d1:a"));
        // Idempotent: the split-off diode has no RS left.
        assert_eq!(inner.for_analysis().unwrap(), inner);
        let op = run_op(&c).unwrap();
        assert_eq!(
            op.node_voltages.keys().collect::<Vec<_>>(),
            ["a", "in"],
            "{op:?}"
        );
        assert!(!op.branch_currents.keys().any(|k| k.contains(':')));
        // Terminal voltage = junction voltage + RS drop.
        let id = op.branch_currents["d1"];
        let ir = (5.0 - op.node_voltages["a"]) / 100.0;
        assert!((id - ir).abs() < 1e-9 * ir, "{id:e} vs {ir:e}");
        let vt = c.thermal_voltage();
        let vj = vt * (id / model.is + 1.0).ln();
        assert!(
            (op.node_voltages["a"] - (vj + 20.0 * id)).abs() < 1e-9,
            "{op:?}"
        );
        let tran = run_tran(
            &c,
            &TranSpec {
                tstep: 1e-6,
                tstop: 1e-5,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            tran.signals.keys().all(|k| !k.contains(':')),
            "{:?}",
            tran.signals.keys()
        );
    }

    /// A common-emitter stage; `p` = +1 builds it with an NPN, -1 with the
    /// mirrored PNP (every source negated).
    fn ce_stage(p: f64) -> Circuit {
        let model = crate::BjtModel {
            polarity: if p > 0.0 {
                crate::Polarity::Npn
            } else {
                crate::Polarity::Pnp
            },
            vaf: Some(60.0),
            ikf: Some(0.05),
            ise: 1e-14,
            rb: 100.0,
            rc: 5.0,
            re: 2.0,
            ..crate::BjtModel::DEFAULT
        };
        let mut c = Circuit::new();
        c.add_between(
            "VCC",
            K::VoltageSource {
                wave: Waveform::dc(12.0 * p),
            },
            "vcc",
            "0",
        )
        .unwrap();
        c.add_between("R1", K::Resistor { ohms: 47e3 }, "vcc", "b")
            .unwrap();
        c.add_between("R2", K::Resistor { ohms: 10e3 }, "b", "0")
            .unwrap();
        c.add_between("RC", K::Resistor { ohms: 3.9e3 }, "vcc", "c")
            .unwrap();
        c.add_between("RE", K::Resistor { ohms: 1e3 }, "e", "0")
            .unwrap();
        let (col, base, emi) = (
            c.node("c").unwrap(),
            c.node("b").unwrap(),
            c.node("e").unwrap(),
        );
        c.add("Q1", K::Bjt { model, base }, col, emi).unwrap();
        c
    }

    #[test]
    fn transistor_terminals_balance_and_a_pnp_mirrors_an_npn() {
        let npn = run_op(&ce_stage(1.0)).unwrap();
        let pnp = run_op(&ce_stage(-1.0)).unwrap();
        assert_eq!(
            npn.node_voltages.keys().collect::<Vec<_>>(),
            ["b", "c", "e", "vcc"]
        );
        let (ic, ib, ie) = (
            npn.branch_currents["ic(q1)"],
            npn.branch_currents["ib(q1)"],
            npn.branch_currents["ie(q1)"],
        );
        assert!((ic + ib + ie).abs() < 1e-15, "{npn:?}");
        // Forward active: a beta below BF (Early and leakage) and ~1 mA.
        assert!(
            ic > 0.8e-3 && ic < 1.6e-3 && (50.0..100.0).contains(&(ic / ib)),
            "{npn:?}"
        );
        // All emitter current flows through RE (plus GMIN at the node).
        assert!((ie + npn.node_voltages["e"] / 1e3).abs() < 1e-11);
        for (node, v) in &npn.node_voltages {
            assert!((pnp.node_voltages[node] + v).abs() < 1e-9, "{node}");
        }
        for key in ["ic(q1)", "ib(q1)", "ie(q1)"] {
            assert!(
                (pnp.branch_currents[key] + npn.branch_currents[key]).abs() < 1e-12,
                "{key}"
            );
        }
        // The same terminal currents in a sweep and a transient.
        let dc = run_dc_sweep(
            &ce_stage(1.0),
            &DcSweepSpec {
                source: "vcc".into(),
                start: 12.0,
                stop: 12.0,
                step: 1.0,
            },
        )
        .unwrap();
        assert!((dc.signals["ic(q1)"][0] - ic).abs() < 1e-12);
        let tran = run_tran(
            &ce_stage(1.0),
            &TranSpec {
                tstep: 1e-6,
                tstop: 1e-5,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((tran.sample("ib(q1)", 5e-6).unwrap() - ib).abs() < 1e-12);
        assert!(tran.signals.keys().all(|k| !k.contains(':')));
    }

    #[test]
    fn zener_regulates_from_any_supply_and_rejects_a_knee_below_zero() {
        let zener = crate::DiodeModel {
            bv: Some(6.2),
            ibv: 2e-3,
            ..crate::DiodeModel::DEFAULT
        };
        let regulator = |supply: f64, model| {
            let mut c = Circuit::new();
            c.add_between(
                "V1",
                K::VoltageSource {
                    wave: Waveform::dc(supply),
                },
                "in",
                "0",
            )
            .unwrap();
            c.add_between("R1", K::Resistor { ohms: 1000.0 }, "in", "out")
                .unwrap();
            c.add_between("D1", K::Diode { model }, "0", "out").unwrap();
            c
        };
        // Newton reaches deep breakdown from a zero start, even at 1 kV.
        let mut last = 0.0;
        for supply in [10.0, 20.0, 100.0, 1000.0] {
            let v = run_op(&regulator(supply, zener)).unwrap().node_voltages["out"];
            assert!((6.0..7.5).contains(&v) && v > last, "{supply} V: {v}");
            last = v;
        }
        // Below the knee the zener only leaks.
        let v = run_op(&regulator(4.0, zener)).unwrap().node_voltages["out"];
        assert!((v - 4.0).abs() < 1e-6, "{v}");
        let low = crate::DiodeModel {
            bv: Some(0.5),
            ibv: 1.0,
            ..crate::DiodeModel::DEFAULT
        };
        let err = run_op(&regulator(10.0, low)).unwrap_err().to_string();
        assert!(err.contains("breakdown knee"), "{err}");
    }

    #[test]
    fn stored_charge_delays_the_turn_off_and_runs_repeat_exactly() {
        let fast = crate::DiodeModel {
            cjo: 2e-12,
            ..crate::DiodeModel::DEFAULT
        };
        let slow = crate::DiodeModel { tt: 1e-7, ..fast };
        let pulse = Waveform::Pulse {
            v1: 5.0,
            v2: -5.0,
            delay: 2e-8,
            rise: 1e-9,
            fall: 1e-9,
            width: 1e-6,
            period: 2e-6,
        };
        let spec = TranSpec {
            tstep: 1e-9,
            tstop: 1.5e-7,
            ..Default::default()
        };
        // Time the reverse current flows before the junction turns off.
        let storage = |m| {
            let r = run_tran(&diode_with(m, pulse.clone()), &spec).unwrap();
            let off = r
                .time
                .iter()
                .zip(&r.signals["v(a)"])
                .find(|(t, v)| **t > 2.1e-8 && **v < 0.0)
                .map(|(t, _)| *t)
                .unwrap();
            (off - 2.1e-8, r)
        };
        let (t_fast, _) = storage(fast);
        let (t_slow, a) = storage(slow);
        assert!(t_fast < 2e-9, "{t_fast:e}");
        // ts ≈ TT·ln(1 + IF/IR) = 100 ns·ln(1 + 43 mA/57 mA) ≈ 56 ns.
        assert!((4e-8..7e-8).contains(&t_slow), "{t_slow:e}");
        let (_, b) = storage(slow);
        assert_eq!(a.signals, b.signals, "bit-identical repeat");
    }

    #[test]
    fn dc_sweep_is_linear() {
        let r = run_dc_sweep(
            &divider(),
            &DcSweepSpec {
                source: "v1".into(),
                start: 0.0,
                stop: 4.0,
                step: 1.0,
            },
        )
        .unwrap();
        assert_eq!(r.sweep.len(), 5);
        assert!((r.signals["v(out)"][4] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn rc_charging_matches_analytic() {
        let c = crate::examples::rc_lowpass();
        for method in [
            IntegrationMethod::Trapezoidal,
            IntegrationMethod::BackwardEuler,
        ] {
            let r = run_tran(
                &c,
                &TranSpec {
                    tstep: 1e-6,
                    tstop: 5e-3,
                    method,
                    ..Default::default()
                },
            )
            .unwrap();
            let tau: f64 = 1e-3;
            for t in [0.5e-3, 1e-3, 2e-3, 4e-3] {
                let expected = 5.0 * (1.0 - (-(t - 1e-9_f64) / tau).exp());
                let got = r.sample("v(out)", t).unwrap();
                assert!(
                    (got - expected).abs() < 5e-3,
                    "{method:?} t={t}: {got} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn rl_current_rises() {
        let mut c = Circuit::new();
        c.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::Pulse {
                    v1: 0.0,
                    v2: 1.0,
                    delay: 0.0,
                    rise: 1e-9,
                    fall: 1e-9,
                    width: 1.0,
                    period: 0.0,
                },
            },
            "a",
            "0",
        )
        .unwrap();
        c.add_between("R1", K::Resistor { ohms: 10.0 }, "a", "b")
            .unwrap();
        c.add_between("L1", K::Inductor { henries: 10e-3 }, "b", "0")
            .unwrap();
        let r = run_tran(
            &c,
            &TranSpec {
                tstep: 1e-6,
                tstop: 5e-3,
                method: IntegrationMethod::Trapezoidal,
                ..Default::default()
            },
        )
        .unwrap();
        let i = r.sample("i(l1)", 1e-3).unwrap();
        let expected = 0.1 * (1.0 - (-1.0f64).exp());
        assert!((i - expected).abs() < 1e-4, "{i} vs {expected}");
    }

    #[test]
    fn deterministic_across_threads() {
        let c = crate::examples::rc_lowpass();
        let spec = TranSpec {
            tstep: 1e-5,
            tstop: 2e-3,
            method: IntegrationMethod::Trapezoidal,
            ..Default::default()
        };
        let a = run_tran(&c, &spec).unwrap();
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (c, spec) = (c.clone(), spec.clone());
                std::thread::spawn(move || run_tran(&c, &spec).unwrap())
            })
            .collect();
        for h in handles {
            let b = h.join().unwrap();
            assert_eq!(a.time, b.time);
            for (k, v) in &a.signals {
                let w = &b.signals[k];
                assert!(v.iter().zip(w).all(|(x, y)| x.to_bits() == y.to_bits()));
            }
        }
    }

    #[test]
    fn rejects_bad_specs_and_floating_nodes() {
        let c = crate::examples::rc_lowpass();
        assert!(
            run_tran(
                &c,
                &TranSpec {
                    tstep: 0.0,
                    tstop: 1.0,
                    method: IntegrationMethod::Trapezoidal,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            run_tran(
                &c,
                &TranSpec {
                    tstep: 1e-12,
                    tstop: 1.0,
                    method: IntegrationMethod::Trapezoidal,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            run_tran(
                &c,
                &TranSpec {
                    tstep: f64::NAN,
                    tstop: 1.0,
                    method: IntegrationMethod::Trapezoidal,
                    ..Default::default()
                }
            )
            .is_err()
        );
        for bad in [0.0, 1e-12, 0.5, f64::NAN, f64::INFINITY] {
            assert!(
                run_tran(
                    &c,
                    &TranSpec {
                        tstep: 1e-5,
                        tstop: 1e-3,
                        method: IntegrationMethod::Trapezoidal,
                        reltol: Some(bad),
                        ..Default::default()
                    }
                )
                .is_err(),
                "reltol {bad}"
            );
        }
        assert!(run_op(&Circuit::new()).is_err());
        let mut loop_c = Circuit::new();
        loop_c
            .add_between(
                "V1",
                K::VoltageSource {
                    wave: Waveform::dc(1.0),
                },
                "a",
                "0",
            )
            .unwrap();
        loop_c
            .add_between(
                "V2",
                K::VoltageSource {
                    wave: Waveform::dc(2.0),
                },
                "a",
                "0",
            )
            .unwrap();
        let err = run_op(&loop_c).unwrap_err();
        assert!(err.to_string().contains("singular"), "{err}");
        assert!(
            run_ac(
                &c,
                &AcSpec {
                    sweep: AcSweep::Dec,
                    points: 10,
                    fstart: 1.0,
                    fstop: 1e3
                }
            )
            .is_err()
        );
    }

    #[test]
    fn diode_hard_drive_converges() {
        let mut c = Circuit::new();
        c.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::dc(100.0),
            },
            "a",
            "0",
        )
        .unwrap();
        c.add_between("R1", K::Resistor { ohms: 1.0 }, "a", "b")
            .unwrap();
        c.add_between(
            "D1",
            K::Diode {
                model: crate::DiodeModel::default(),
            },
            "b",
            "0",
        )
        .unwrap();
        let op = run_op(&c).unwrap();
        let vd = op.node_voltages["b"];
        assert!(vd > 0.8 && vd < 1.2, "{vd}");
        // Reverse bias: the diode blocks.
        let mut r = Circuit::new();
        r.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::dc(-100.0),
            },
            "a",
            "0",
        )
        .unwrap();
        r.add_between("R1", K::Resistor { ohms: 1.0 }, "a", "b")
            .unwrap();
        r.add_between(
            "D1",
            K::Diode {
                model: crate::DiodeModel::default(),
            },
            "b",
            "0",
        )
        .unwrap();
        assert!((run_op(&r).unwrap().node_voltages["b"] + 100.0).abs() < 1e-6);
    }

    #[test]
    fn ac_rc_corner_is_minus_3db() {
        let mut c = Circuit::new();
        c.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::dc(0.0),
            },
            "in",
            "0",
        )
        .unwrap();
        c.set_ac("v1", 1.0, 0.0).unwrap();
        c.add_between("R1", K::Resistor { ohms: 1e3 }, "in", "out")
            .unwrap();
        c.add_between("C1", K::Capacitor { farads: 1e-6 }, "out", "0")
            .unwrap();
        let fc = 1.0 / (std::f64::consts::TAU * 1e-3);
        let r = run_ac(
            &c,
            &AcSpec {
                sweep: AcSweep::Lin,
                points: 1,
                fstart: fc,
                fstop: fc,
            },
        )
        .unwrap();
        let z = r.signals["v(out)"].get(0).unwrap();
        assert!((z.db() + 3.0103).abs() < 1e-3, "{}", z.db());
        assert!((z.arg_deg() + 45.0).abs() < 1e-6);
        assert_eq!(
            ac_frequencies(&AcSpec {
                sweep: AcSweep::Dec,
                points: 10,
                fstart: 1.0,
                fstop: 1e3
            })
            .unwrap()
            .len(),
            31
        );
        for bad in [
            AcSpec {
                sweep: AcSweep::Dec,
                points: 0,
                fstart: 1.0,
                fstop: 10.0,
            },
            AcSpec {
                sweep: AcSweep::Dec,
                points: 10,
                fstart: 0.0,
                fstop: 10.0,
            },
            AcSpec {
                sweep: AcSweep::Dec,
                points: 10,
                fstart: 10.0,
                fstop: 1.0,
            },
            AcSpec {
                sweep: AcSweep::Dec,
                points: 100_000,
                fstart: 1e-300,
                fstop: 1e300,
            },
        ] {
            assert!(ac_frequencies(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn controlled_source_references_are_checked() {
        for text in [
            "t\nV1 a 0 1\nF1 0 a VX 2\nR1 a 0 1k\n.op\n",
            "t\nH1 a 0 H1 2\nR1 a 0 1k\n.op\n",
            "t\nV1 a 0 1\nF1 0 b R1 2\nR1 a 0 1k\nR2 b 0 1k\n.op\n",
        ] {
            let n = crate::netlist::parse(text).unwrap();
            assert!(run_op(&n.circuit).is_err(), "{text}");
        }
        for text in ["t\nE1 a 0 b 0 inf\n", "t\nG1 a 0 b\n", "t\nF1 a 0\n"] {
            assert!(crate::netlist::parse(text).is_err(), "{text}");
        }
    }

    fn rc_discharge(ic: Option<f64>) -> Circuit {
        let mut c = Circuit::new();
        c.add_between("C1", K::Capacitor { farads: 1e-6 }, "out", "0")
            .unwrap();
        c.add_between("R1", K::Resistor { ohms: 1000.0 }, "out", "0")
            .unwrap();
        if let Some(v) = ic {
            c.set_ic("C1", v).unwrap();
        }
        c
    }

    fn tran_spec(uic: bool, ic: &[(&str, f64)]) -> TranSpec {
        TranSpec {
            tstep: 10e-6,
            tstop: 3e-3,
            uic,
            ic: ic.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect(),
            ..Default::default()
        }
    }

    /// A step from 0 to `volts` at t = 0+ through fuse F1 (0.1 Ω, imin 2 A,
    /// 1 A²s) into `load` ohms.
    fn fused(volts: f64, load: f64, blown: bool) -> Circuit {
        let mut c = Circuit::new();
        let step = Waveform::Pulse {
            v1: 0.0,
            v2: volts,
            delay: 0.0,
            rise: 1e-6,
            fall: 1e-6,
            width: 10.0,
            period: 20.0,
        };
        c.add_between("v1", K::VoltageSource { wave: step }, "a", "0")
            .unwrap();
        let model = crate::FuseModel {
            r: 0.1,
            imin: 2.0,
            i2t: 1.0,
        };
        c.add_between("f1", K::Fuse { model, blown }, "a", "b")
            .unwrap();
        c.add_between("rl", K::Resistor { ohms: load }, "b", "0")
            .unwrap();
        c
    }

    #[test]
    fn a_fuse_melts_after_its_i2t_and_stays_open() {
        let spec = TranSpec {
            tstep: 1e-4,
            tstop: 0.03,
            ..Default::default()
        };
        let r = run_tran(&fused(10.0, 1.0, false), &spec).unwrap();
        let i = &r.signals["i(f1)"];
        // 10 V / 1.1 Ω; heat dE/dt = i² - E/τ with τ = i2t/imin² = 0.25 s.
        let on: f64 = 10.0 / 1.1;
        let expected = -0.25 * (1.0 - 4.0 / (on * on)).ln();
        let melt = r
            .time
            .iter()
            .zip(i)
            .find(|(t, i)| **t > 1e-3 && i.abs() < 1e-3)
            .map(|(t, _)| *t)
            .unwrap();
        assert!(
            (melt - expected).abs() < 2e-4,
            "melted at {melt}, expected {expected}"
        );
        let before = r.sample("i(f1)", expected - 1e-3).unwrap();
        assert!((before - on).abs() < 1e-6, "{before}");
        assert!(i.last().unwrap().abs() < 1e-7);
        assert!(r.sample("v(b)", 0.029).unwrap().abs() < 1e-6);
        // Same run, same answer.
        assert_eq!(r, run_tran(&fused(10.0, 1.0, false), &spec).unwrap());
    }

    #[test]
    fn a_fuse_carries_less_than_its_minimum_fusing_current_for_ever() {
        let spec = TranSpec {
            tstep: 1e-2,
            tstop: 5.0,
            ..Default::default()
        };
        // 1.9 A < imin.
        let r = run_tran(&fused(1.9 * 5.1, 5.0, false), &spec).unwrap();
        let i = &r.signals["i(f1)"];
        assert!((i.last().unwrap() - 1.9).abs() < 1e-9);
        // An operating point never melts a fuse; a blown one is open.
        let op = run_op(&fused(0.0, 1.0, false)).unwrap();
        assert_eq!(op.branch_currents["f1"], 0.0);
        let blown = run_tran(&fused(10.0, 1.0, true), &spec).unwrap();
        assert!(blown.signals["i(f1)"].iter().all(|i| i.abs() < 1e-7));
    }

    /// `v(c)` ramps 0 → 5 V over 1 ms and back; S1 (on above 3 V, off below
    /// 2 V) shorts `o` through 1 Ω.
    fn hysteresis() -> Circuit {
        let mut c = Circuit::new();
        let ramp = Waveform::Pulse {
            v1: 0.0,
            v2: 5.0,
            delay: 0.0,
            rise: 1e-3,
            fall: 1e-3,
            width: 1e-9,
            period: 1.0,
        };
        c.add_between("vc", K::VoltageSource { wave: ramp }, "c", "0")
            .unwrap();
        c.add_between(
            "v1",
            K::VoltageSource {
                wave: Waveform::dc(1.0),
            },
            "a",
            "0",
        )
        .unwrap();
        c.add_between("r1", K::Resistor { ohms: 1e3 }, "a", "o")
            .unwrap();
        let model = crate::SwitchModel {
            vt: 2.5,
            vh: 0.5,
            ron: 1.0,
            roff: 1e6,
        };
        let control = crate::SwitchControl::Voltage(c.node("c").unwrap(), crate::NodeId::GROUND);
        c.add_between(
            "s1",
            K::Switch {
                model,
                control,
                on: false,
            },
            "o",
            "0",
        )
        .unwrap();
        c
    }

    #[test]
    fn a_switch_flips_at_its_hysteresis_bounds() {
        let spec = TranSpec {
            tstep: 1e-5,
            tstop: 2e-3,
            ..Default::default()
        };
        let r = run_tran(&hysteresis(), &spec).unwrap();
        let o = &r.signals["v(o)"];
        let flips: Vec<f64> = r
            .time
            .windows(2)
            .zip(o.windows(2))
            .filter(|(_, v)| (v[0] > 0.5) != (v[1] > 0.5))
            .map(|(t, _)| t[1])
            .collect();
        // On at 3 V (0.6 ms), off at 2 V on the way down (1.6 ms), each
        // located within EVENT_RESOLUTION · tstep (a few ns).
        assert_eq!(flips.len(), 2, "{flips:?}");
        assert!((flips[0] - 0.6e-3).abs() < 5e-9, "{flips:?}");
        assert!((flips[1] - 1.6e-3).abs() < 5e-9, "{flips:?}");
        assert!((r.sample("i(s1)", 1e-3).unwrap() - 1.0 / 1001.0).abs() < 1e-9);
        // An operating point in the band takes the initial state.
        let mut on = hysteresis();
        let control = crate::SwitchControl::Voltage(on.node("c").unwrap(), crate::NodeId::GROUND);
        if let Some(e) = on.element_mut("vc") {
            e.kind = K::VoltageSource {
                wave: Waveform::dc(2.5),
            };
        }
        if let Some(e) = on.element_mut("s1") {
            e.kind = K::Switch {
                model: crate::SwitchModel {
                    vt: 2.5,
                    vh: 0.5,
                    ron: 1.0,
                    roff: 1e6,
                },
                control,
                on: true,
            };
        }
        let op = run_op(&on).unwrap();
        assert!((op.node_voltages["o"] - 1.0 / 1001.0).abs() < 1e-12);
    }

    #[test]
    fn a_switch_remembers_its_state_along_a_dc_sweep() {
        let sweep = |start: f64, stop: f64, step: f64| {
            run_dc_sweep(
                &hysteresis(),
                &DcSweepSpec {
                    source: "vc".into(),
                    start,
                    stop,
                    step,
                },
            )
            .unwrap()
        };
        let up = sweep(0.0, 5.0, 0.25);
        let down = sweep(5.0, 0.0, -0.25);
        let at = |r: &DcSweepResult, v: f64| {
            let k = r.sweep.iter().position(|s| (s - v).abs() < 1e-9).unwrap();
            r.signals["v(o)"][k]
        };
        // 2.5 V is off on the way up, on on the way down.
        assert!(at(&up, 2.5) > 0.9);
        assert!(at(&down, 2.5) < 0.01);
        assert!(at(&up, 3.25) < 0.01 && at(&down, 1.75) > 0.9);
    }

    #[test]
    fn a_transient_continues_from_its_checkpoint() {
        // The hysteresis circuit in four segments matches one run: the
        // switch state, the source phase and the step control carry over.
        let whole = TranSpec {
            tstep: 1e-5,
            tstop: 2e-3,
            ..Default::default()
        };
        let one = run_tran(&hysteresis(), &whole).unwrap();
        let c = hysteresis();
        let mut from: Option<TranCheckpoint> = None;
        let mut pieces = Vec::new();
        for end in [0.35e-3, 0.9e-3, 1.4e-3, 2e-3] {
            let spec = TranSpec {
                tstop: end,
                ..whole.clone()
            };
            let (r, next) = run_tran_segment(&c, &spec, from.as_ref()).unwrap();
            assert!((next.time() - end).abs() < 1e-15);
            pieces.push(r);
            from = Some(next);
        }
        for t in [0.2e-3, 0.59e-3, 0.61e-3, 1.2e-3, 1.59e-3, 1.61e-3, 1.9e-3] {
            let piece = pieces
                .iter()
                .find(|p| p.time.last().is_some_and(|e| *e >= t))
                .unwrap();
            let (a, b) = (
                one.sample("v(o)", t).unwrap(),
                piece.sample("v(o)", t).unwrap(),
            );
            assert!((a - b).abs() < 1e-6, "t={t}: {a} vs {b}");
        }
        // Same segments, same numbers (determinism).
        let again = run_tran_segment(
            &c,
            &TranSpec {
                tstop: 0.35e-3,
                ..whole.clone()
            },
            None,
        )
        .unwrap();
        assert_eq!(again.0, pieces[0]);
        // A value changed by hand takes effect at once; a new element
        // cannot continue the old state.
        let mut thrown = hysteresis();
        if let Some(e) = thrown.element_mut("r1") {
            e.kind = K::Resistor { ohms: 1.0 };
        }
        let mid = run_tran_segment(
            &c,
            &TranSpec {
                tstop: 1e-3,
                ..whole.clone()
            },
            None,
        )
        .unwrap()
        .1;
        let (r, _) = run_tran_segment(
            &thrown,
            &TranSpec {
                tstop: 1.1e-3,
                ..whole.clone()
            },
            Some(&mid),
        )
        .unwrap();
        assert!((r.sample("v(o)", 1.05e-3).unwrap() - 0.5).abs() < 1e-9);
        let mut grown = hysteresis();
        grown
            .add_between("r9", K::Resistor { ohms: 1.0 }, "a", "0")
            .unwrap();
        assert!(
            run_tran_segment(
                &grown,
                &TranSpec {
                    tstop: 1.1e-3,
                    ..whole
                },
                Some(&mid)
            )
            .is_err()
        );
    }

    #[test]
    fn uic_capacitor_discharges_from_its_ic() {
        let r = run_tran(&rc_discharge(Some(5.0)), &tran_spec(true, &[])).unwrap();
        for t in [0.0, 0.5e-3, 1e-3, 2e-3] {
            let expected = 5.0 * (-t / 1e-3_f64).exp();
            let got = r.sample("v(out)", t).unwrap();
            assert!((got - expected).abs() < 5e-3, "t={t}: {got} vs {expected}");
        }
        // Without uic the operating point discharges the capacitor first.
        let r = run_tran(&rc_discharge(Some(5.0)), &tran_spec(false, &[])).unwrap();
        assert!(r.sample("v(out)", 1e-3).unwrap().abs() < 1e-9);
    }

    #[test]
    fn uic_takes_capacitor_voltage_from_node_ics() {
        // No IC= on C1: its voltage comes from the .ic node values, and an
        // element IC= overrides them.
        let spec = tran_spec(true, &[("out", 3.0)]);
        let r = run_tran(&rc_discharge(None), &spec).unwrap();
        assert!((r.sample("v(out)", 0.0).unwrap() - 3.0).abs() < 1e-6);
        let r = run_tran(&rc_discharge(Some(1.0)), &spec).unwrap();
        assert!((r.sample("v(out)", 0.0).unwrap() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn uic_inductor_current_decays_from_its_ic() {
        let mut c = Circuit::new();
        c.add_between("L1", K::Inductor { henries: 10e-3 }, "a", "0")
            .unwrap();
        c.add_between("R1", K::Resistor { ohms: 10.0 }, "a", "0")
            .unwrap();
        c.set_ic("L1", 0.1).unwrap();
        let r = run_tran(&c, &tran_spec(true, &[])).unwrap();
        for t in [0.0, 1e-3, 2e-3] {
            let expected = 0.1 * (-t / 1e-3_f64).exp();
            let got = r.sample("i(l1)", t).unwrap();
            assert!((got - expected).abs() < 1e-4, "t={t}: {got} vs {expected}");
        }
        // The inductor drives its current down through R1: v(a) = -R·i.
        assert!((r.sample("v(a)", 0.0).unwrap() + 1.0).abs() < 1e-3);
    }

    #[test]
    fn ic_without_uic_holds_nodes_for_the_operating_point() {
        let mut c = crate::examples::rc_lowpass();
        let spec = TranSpec {
            tstep: 1e-6,
            tstop: 2e-3,
            ic: [("out".to_owned(), 2.0)].into_iter().collect(),
            ..Default::default()
        };
        let r = run_tran(&c, &spec).unwrap();
        assert!((r.sample("v(out)", 0.0).unwrap() - 2.0).abs() < 1e-5);
        // Released at t = 0, out charges from 2 V towards the 5 V input.
        let t = 1e-3;
        let expected = 5.0 - 3.0 * (-(t - 1e-9) / 1e-3_f64).exp();
        let got = r.sample("v(out)", t).unwrap();
        assert!((got - expected).abs() < 5e-3, "{got} vs {expected}");
        // Element IC= is ignored without uic (as in SPICE).
        c.set_ic("C1", 4.0).unwrap();
        let again = run_tran(&c, &spec).unwrap();
        assert_eq!(again.sample("v(out)", t), r.sample("v(out)", t));
    }

    #[test]
    fn bad_initial_conditions_are_rejected() {
        let c = rc_discharge(None);
        for ic in [
            ("nowhere", 1.0),
            ("0", 1.0),
            ("out", f64::NAN),
            ("out", f64::INFINITY),
        ] {
            for uic in [false, true] {
                let e = run_tran(&c, &tran_spec(uic, &[ic])).unwrap_err();
                assert!(matches!(e, SpiceError::InvalidCircuit(_)), "{ic:?}: {e}");
            }
        }
        let mut c = rc_discharge(None);
        assert!(c.set_ic("R1", 1.0).is_err());
        assert!(c.set_ic("C1", f64::NAN).is_err());
        assert!(c.set_ic("C9", 1.0).is_err());
    }

    #[test]
    fn uic_runs_are_deterministic() {
        let spec = tran_spec(true, &[("out", 4.0)]);
        let a = run_tran(&rc_discharge(None), &spec).unwrap();
        let b = run_tran(&rc_discharge(None), &spec).unwrap();
        assert_eq!(a, b);
    }

    /// 1 mA into a diode, plus a resistor with temperature coefficients fed
    /// from 1 V.
    fn thermometer() -> Circuit {
        let mut c = Circuit::new();
        c.add_between(
            "I1",
            K::CurrentSource {
                wave: Waveform::dc(1e-3),
            },
            "0",
            "a",
        )
        .unwrap();
        c.add_between(
            "D1",
            K::Diode {
                model: crate::DiodeModel::default(),
            },
            "a",
            "0",
        )
        .unwrap();
        c.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::dc(1.0),
            },
            "b",
            "0",
        )
        .unwrap();
        c.add_between("R1", K::Resistor { ohms: 1e3 }, "b", "0")
            .unwrap();
        c.set_tc("R1", 4e-3, 1e-5).unwrap();
        c
    }

    #[test]
    fn nominal_temperature_changes_nothing() {
        let c = thermometer();
        let same = c.at_temperature().unwrap();
        assert_eq!(same.at_temperature().unwrap(), same, "idempotent");
        // At T = Tnom every parameter keeps its exact value.
        let d = same.element("D1").unwrap();
        assert!(matches!(d.kind, K::Diode { model } if model.is == 1e-14));
        let r = same.element("R1").unwrap();
        assert!(matches!(r.kind, K::Resistor { ohms } if ohms == 1e3));
        let op = run_op(&c).unwrap();
        assert!((op.branch_currents["r1"] - 1e-3).abs() < 1e-15);
    }

    #[test]
    fn resistor_follows_tc1_and_tc2() {
        let mut c = thermometer();
        c.set_temperature(100.0).unwrap();
        let dt: f64 = 73.0;
        let r = 1e3 * (1.0 + 4e-3 * dt + 1e-5 * dt * dt);
        let op = run_op(&c).unwrap();
        assert!((op.branch_currents["r1"] - 1.0 / r).abs() < 1e-15);
        // Coefficients are measured from tnom, not from 27 °C.
        c.set_nominal_temperature(100.0).unwrap();
        let op = run_op(&c).unwrap();
        assert!((op.branch_currents["r1"] - 1e-3).abs() < 1e-15);
        // A resistance driven negative is an error, not a silent result.
        c.set_tc("R1", 5e-3, 0.0).unwrap();
        c.set_temperature(-200.0).unwrap();
        c.set_nominal_temperature(27.0).unwrap();
        assert!(matches!(
            run_op(&c),
            Err(SpiceError::InvalidCircuit(m)) if m.contains("not positive")
        ));
        assert!(c.set_tc("D1", 1e-3, 0.0).is_err(), "resistors only");
        assert!(c.set_tc("R1", f64::NAN, 0.0).is_err());
        assert!(c.set_tc("R1", 2.0, 0.0).is_err());
    }

    #[test]
    fn diode_voltage_falls_about_two_millivolts_per_degree() {
        let mut c = thermometer();
        let v = |c: &Circuit| run_op(c).unwrap().node_voltages["a"];
        let v27 = v(&c);
        c.set_temperature(77.0).unwrap();
        let slope = (v(&c) - v27) / 50.0;
        assert!((-2.3e-3..-1.6e-3).contains(&slope), "{slope}");
        // The same law in closed form: V = N·Vt·ln(I/IS(T) + 1).
        let m = crate::DiodeModel::default();
        let is = m.saturation_current(77.0, 27.0);
        let expected = crate::thermal_voltage(77.0) * (1e-3 / is + 1.0).ln();
        assert!((v(&c) - expected).abs() < 1e-9, "{} vs {expected}", v(&c));
    }

    #[test]
    fn temperature_sweep_matches_single_points() {
        let c = thermometer();
        let spec = DcSweepSpec {
            source: "TEMP".into(),
            start: -40.0,
            stop: 125.0,
            step: 15.0,
        };
        let r = run_dc_sweep(&c, &spec).unwrap();
        assert_eq!(r.sweep.len(), 12);
        let va = &r.signals["v(a)"];
        assert!(va.windows(2).all(|w| w[1] < w[0]), "falls with T: {va:?}");
        for (k, t) in r.sweep.iter().enumerate() {
            let mut at = c.clone();
            at.set_temperature(*t).unwrap();
            let op = run_op(&at).unwrap();
            assert!((op.node_voltages["a"] - va[k]).abs() < 1e-9, "T={t}");
            assert!((op.branch_currents["r1"] - r.signals["i(r1)"][k]).abs() < 1e-15);
        }
        // Out of range temperatures are rejected, not extrapolated.
        let hot = DcSweepSpec {
            stop: 700.0,
            ..spec
        };
        assert!(run_dc_sweep(&c, &hot).is_err());
    }

    #[test]
    fn moving_the_nominal_temperature_keeps_behaviour() {
        let mut c = thermometer();
        c.set_nominal_temperature(25.0).unwrap();
        let moved = c.with_nominal_temperature(27.0).unwrap();
        assert_eq!(moved.nominal_temperature(), 27.0);
        for t in [-40.0, 25.0, 27.0, 85.0, 150.0] {
            let (mut a, mut b) = (c.clone(), moved.clone());
            a.set_temperature(t).unwrap();
            b.set_temperature(t).unwrap();
            let (a, b) = (run_op(&a).unwrap(), run_op(&b).unwrap());
            let dv = (a.node_voltages["a"] - b.node_voltages["a"]).abs();
            let di = (a.branch_currents["r1"] - b.branch_currents["r1"]).abs();
            assert!(dv < 1e-12 && di < 1e-15, "T={t}: {dv:e} V, {di:e} A");
        }
        assert!(c.with_nominal_temperature(f64::NAN).is_err());
    }

    #[test]
    fn temperatures_are_validated() {
        let mut c = thermometer();
        for t in [f64::NAN, f64::INFINITY, -273.15, -201.0, 601.0] {
            assert!(c.set_temperature(t).is_err(), "{t}");
            assert!(c.set_nominal_temperature(t).is_err(), "{t}");
        }
        assert_eq!(c.temperature(), 27.0);
        for t in [-200.0, -40.0, 125.0, 600.0] {
            c.set_temperature(t).unwrap();
            if let Err(e) = run_op(&c) {
                panic!("{t}: {e}");
            }
        }
    }

    /// An RC ladder of `n` sections driven by a pulse (2n + 1 unknowns).
    fn ladder(n: usize) -> Circuit {
        let mut c = Circuit::new();
        c.add_between(
            "V1",
            K::VoltageSource {
                wave: Waveform::Pulse {
                    v1: 0.0,
                    v2: 1.0,
                    delay: 0.0,
                    rise: 1e-9,
                    fall: 1e-9,
                    width: 1.0,
                    period: 0.0,
                },
            },
            "n0",
            "0",
        )
        .unwrap();
        for k in 0..n {
            let (a, b) = (format!("n{k}"), format!("n{}", k + 1));
            c.add_between(&format!("R{k}"), K::Resistor { ohms: 100.0 }, &a, &b)
                .unwrap();
            c.add_between(&format!("C{k}"), K::Capacitor { farads: 1e-9 }, &b, "0")
                .unwrap();
        }
        c
    }

    #[test]
    fn sparse_pivot_order_is_reused_across_steps() {
        let c = ladder(150);
        let layout = Layout::new(&c);
        assert!(layout.size > cc_math::linalg::DENSE_LIMIT);
        let x = dc_solve(&c, &layout, &[], &[], &[], &[]).unwrap();
        for _ in 0..3 {
            let again = dc_solve(&c, &layout, &[], &[], &x, &[]).unwrap();
            assert_eq!(again, x, "reuse must not change the answer");
        }
        let lu = layout.lu.borrow();
        assert_eq!(lu.factors, 1, "one pivot search");
        assert!(lu.refactors >= 3, "{}", lu.refactors);
        // A whole transient: same answers as without reuse would give is
        // checked by the ladder golden; here, that reuse really happens.
        let spec = TranSpec {
            tstep: 1e-7,
            tstop: 2e-5,
            ..Default::default()
        };
        let a = run_tran(&c, &spec).unwrap();
        let b = std::thread::spawn(move || run_tran(&ladder(150), &spec).unwrap())
            .join()
            .unwrap();
        assert_eq!(a, b, "deterministic with reuse");
        // The far end follows the source with the ladder's long delay.
        let end = a.signals["v(n150)"].last().copied().unwrap();
        assert!((0.0..1.0).contains(&end), "{end}");
    }

    #[test]
    fn hot_runs_are_deterministic() {
        let mut c = thermometer();
        c.set_temperature(85.0).unwrap();
        let spec = TranSpec {
            tstep: 1e-6,
            tstop: 1e-4,
            ..Default::default()
        };
        let a = run_tran(&c, &spec).unwrap();
        let b = std::thread::spawn(move || run_tran(&c, &spec).unwrap())
            .join()
            .unwrap();
        assert_eq!(a, b);
    }
}
