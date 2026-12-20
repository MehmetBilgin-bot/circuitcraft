use crate::circuit::{Circuit, ElementKind};
use crate::error::{Result, SpiceError};
use crate::mna::{self, Layout, Mode, ReactiveState};
use cc_math::linalg::solve_dense;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Upper bound on stored transient time points.
pub const MAX_TRAN_POINTS: usize = 2_000_000;
/// Upper bound on DC sweep points.
pub const MAX_SWEEP_POINTS: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationMethod {
    #[default]
    Trapezoidal,
    BackwardEuler,
}

/// DC operating point: node voltages and branch currents (SPICE sign convention:
/// current flowing into the positive terminal of a source/inductor is positive).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpResult {
    pub node_voltages: BTreeMap<String, f64>,
    pub branch_currents: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranSpec {
    /// Output / maximum internal step (seconds).
    pub tstep: f64,
    /// Stop time (seconds).
    pub tstop: f64,
    #[serde(default)]
    pub method: IntegrationMethod,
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

fn solve(c: &Circuit, layout: &Layout, mode: &Mode<'_>) -> Result<Vec<f64>> {
    let sys = mna::assemble(c, layout, mode)?;
    solve_dense(sys.matrix.to_dense(), sys.rhs).map_err(|e| match e {
        cc_math::MathError::Singular { column } => SpiceError::InvalidCircuit(format!(
            "singular circuit matrix near unknown {} (floating node, voltage-source loop or current-source cut-set?)",
            unknown_name(c, layout, column)
        )),
        other => SpiceError::Math(other),
    })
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

fn check_nonempty(c: &Circuit) -> Result<()> {
    if c.elements().is_empty() {
        return Err(SpiceError::InvalidCircuit("circuit has no elements".into()));
    }
    Ok(())
}

fn collect_op(c: &Circuit, layout: &Layout, x: &[f64]) -> OpResult {
    let mut node_voltages = BTreeMap::new();
    for (i, name) in c.node_names().iter().enumerate().skip(1) {
        node_voltages.insert(name.clone(), mna::node_voltage(x, crate::NodeId(i)));
    }
    let mut branch_currents = BTreeMap::new();
    for (e, b) in c.elements().iter().zip(&layout.branch) {
        if let Some(v) = b.and_then(|b| x.get(b)) {
            branch_currents.insert(e.name.clone(), *v);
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
    let layout = Layout::new(c);
    let x = solve(
        c,
        &layout,
        &Mode::Dc {
            t: 0.0,
            overrides: &[],
        },
    )?;
    Ok(collect_op(c, &layout, &x))
}

/// `.dc` — sweep one independent source and record the operating point.
pub fn run_dc_sweep(c: &Circuit, spec: &DcSweepSpec) -> Result<DcSweepResult> {
    check_nonempty(c)?;
    let src = spec.source.trim().to_ascii_lowercase();
    let ei = c
        .elements()
        .iter()
        .position(|e| {
            e.name == src
                && matches!(
                    e.kind,
                    ElementKind::VoltageSource { .. } | ElementKind::CurrentSource { .. }
                )
        })
        .ok_or_else(|| SpiceError::InvalidCircuit(format!("no independent source named {src}")))?;
    if ![spec.start, spec.stop, spec.step]
        .iter()
        .all(|v| v.is_finite())
        || spec.step == 0.0
    {
        return Err(SpiceError::InvalidCircuit(
            "sweep start/stop/step must be finite and step non-zero".into(),
        ));
    }
    let n = ((spec.stop - spec.start) / spec.step).floor();
    if n.is_nan() || n < 0.0 || n >= MAX_SWEEP_POINTS as f64 {
        return Err(SpiceError::Limit(format!(
            "sweep must produce 1..{MAX_SWEEP_POINTS} points"
        )));
    }
    let layout = Layout::new(c);
    let mut out = DcSweepResult {
        sweep: Vec::new(),
        signals: BTreeMap::new(),
    };
    for k in 0..=(n as usize) {
        let v = spec.start + spec.step * k as f64;
        let x = solve(
            c,
            &layout,
            &Mode::Dc {
                t: 0.0,
                overrides: &[(ei, v)],
            },
        )?;
        out.sweep.push(v);
        let op = collect_op(c, &layout, &x);
        for (name, val) in op.node_voltages {
            out.signals
                .entry(format!("v({name})"))
                .or_default()
                .push(val);
        }
        for (name, val) in op.branch_currents {
            out.signals
                .entry(format!("i({name})"))
                .or_default()
                .push(val);
        }
    }
    Ok(out)
}

/// `.ac` — small-signal frequency sweep. Not part of the vertical slice.
pub fn run_ac(_c: &Circuit) -> Result<()> {
    Err(SpiceError::Unsupported(
        ".ac small-signal analysis (tracked in plan/units/spice-core.md)".into(),
    ))
}

fn time_points(c: &Circuit, spec: &TranSpec) -> Result<Vec<f64>> {
    let TranSpec { tstep, tstop, .. } = *spec;
    if !(tstep.is_finite() && tstop.is_finite() && tstep > 0.0 && tstop > 0.0) {
        return Err(SpiceError::InvalidCircuit(
            "tstep and tstop must be positive and finite".into(),
        ));
    }
    let n = (tstop / tstep).ceil();
    if n.is_nan() || n >= MAX_TRAN_POINTS as f64 {
        return Err(SpiceError::Limit(format!(
            "tstop/tstep exceeds {MAX_TRAN_POINTS} points"
        )));
    }
    let n = n as usize;
    let mut pts: Vec<f64> = (0..=n).map(|k| (k as f64 * tstep).min(tstop)).collect();
    for e in c.elements() {
        if let ElementKind::VoltageSource { wave } | ElementKind::CurrentSource { wave } = &e.kind {
            pts.extend(wave.breakpoints(tstop, MAX_TRAN_POINTS));
        }
        if pts.len() > 2 * MAX_TRAN_POINTS {
            return Err(SpiceError::Limit("too many source breakpoints".into()));
        }
    }
    pts.sort_by(f64::total_cmp);
    let eps = tstop * 1e-12;
    pts.dedup_by(|b, a| (*b - *a).abs() <= eps);
    if pts.len() > MAX_TRAN_POINTS {
        return Err(SpiceError::Limit(format!(
            "more than {MAX_TRAN_POINTS} time points"
        )));
    }
    Ok(pts)
}

/// `.tran` — transient analysis starting from the DC operating point.
pub fn run_tran(c: &Circuit, spec: &TranSpec) -> Result<TranResult> {
    check_nonempty(c)?;
    let layout = Layout::new(c);
    let pts = time_points(c, spec)?;
    let x0 = solve(
        c,
        &layout,
        &Mode::Dc {
            t: 0.0,
            overrides: &[],
        },
    )?;

    // Reactive state from the operating point.
    let mut state: Vec<ReactiveState> = c
        .elements()
        .iter()
        .zip(&layout.branch)
        .map(|(e, b)| match e.kind {
            ElementKind::Capacitor { .. } => ReactiveState {
                v: mna::node_voltage(&x0, e.nodes.0) - mna::node_voltage(&x0, e.nodes.1),
                i: 0.0,
            },
            ElementKind::Inductor { .. } => ReactiveState {
                v: 0.0,
                i: b.and_then(|b| x0.get(b).copied()).unwrap_or(0.0),
            },
            _ => ReactiveState::default(),
        })
        .collect();

    let names = signal_names(c, &layout);
    let mut signals: Vec<Vec<f64>> = names
        .iter()
        .map(|_| Vec::with_capacity(pts.len()))
        .collect();
    record(&mut signals, &names, &x0);

    let mut prev_t = 0.0;
    let mut time = Vec::with_capacity(pts.len());
    time.push(0.0);
    for &t in pts.iter().skip(1) {
        let h = t - prev_t;
        if h.is_nan() || h <= 0.0 {
            continue;
        }
        let x = solve(
            c,
            &layout,
            &Mode::Tran {
                t,
                h,
                method: spec.method,
                state: &state,
            },
        )?;
        for (ei, e) in c.elements().iter().enumerate() {
            let v = mna::node_voltage(&x, e.nodes.0) - mna::node_voltage(&x, e.nodes.1);
            let Some(s) = state.get_mut(ei) else { continue };
            match e.kind {
                ElementKind::Capacitor { farads } => {
                    let (g, ieq) = mna::cap_companion(farads, h, spec.method, *s);
                    *s = ReactiveState { v, i: g * v - ieq };
                }
                ElementKind::Inductor { .. } => {
                    let i = layout
                        .branch
                        .get(ei)
                        .copied()
                        .flatten()
                        .and_then(|b| x.get(b).copied())
                        .unwrap_or(0.0);
                    *s = ReactiveState { v, i };
                }
                _ => {}
            }
        }
        record(&mut signals, &names, &x);
        time.push(t);
        prev_t = t;
    }
    Ok(TranResult {
        time,
        signals: names.into_iter().map(|(n, _)| n).zip(signals).collect(),
    })
}

fn signal_names(c: &Circuit, layout: &Layout) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = c
        .node_names()
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, n)| (format!("v({n})"), i - 1))
        .collect();
    for (e, b) in c.elements().iter().zip(&layout.branch) {
        if let Some(b) = b {
            v.push((format!("i({})", e.name), *b));
        }
    }
    v
}

fn record(signals: &mut [Vec<f64>], names: &[(String, usize)], x: &[f64]) {
    for (sig, (_, i)) in signals.iter_mut().zip(names) {
        sig.push(x.get(*i).copied().unwrap_or(0.0));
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
                    method: IntegrationMethod::Trapezoidal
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
                    method: IntegrationMethod::Trapezoidal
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
                    method: IntegrationMethod::Trapezoidal
                }
            )
            .is_err()
        );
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
        assert!(matches!(run_ac(&c), Err(SpiceError::Unsupported(_))));
    }
}
