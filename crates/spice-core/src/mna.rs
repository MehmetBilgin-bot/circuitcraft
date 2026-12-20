//! MNA system assembly. Unknown vector layout: node voltages for nodes
//! `1..N` followed by one branch current per voltage source / inductor.

use crate::analysis::IntegrationMethod;
use crate::circuit::{Circuit, ElementKind, NodeId};
use crate::error::Result;
use cc_math::linalg::SparseBuilder;

/// Conductance added from every node to ground (as in classic SPICE) so that
/// nodes connected only through capacitors stay solvable at DC.
pub const GMIN: f64 = 1e-12;

pub struct Layout {
    pub nodes: usize,
    /// Branch index (into the unknown vector) per element, if any.
    pub branch: Vec<Option<usize>>,
    pub size: usize,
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
            .collect();
        Self {
            nodes,
            branch,
            size: next,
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
    /// DC operating point at source time `t`, with optional source overrides.
    Dc {
        t: f64,
        overrides: &'a [(usize, f64)],
    },
    /// One transient step of size `h` ending at time `t`.
    Tran {
        t: f64,
        h: f64,
        method: IntegrationMethod,
        state: &'a [ReactiveState],
    },
}

pub struct System {
    pub matrix: SparseBuilder,
    pub rhs: Vec<f64>,
}

fn stamp_g(m: &mut SparseBuilder, a: Option<usize>, b: Option<usize>, g: f64) -> Result<()> {
    if let Some(a) = a {
        m.add(a, a, g)?;
    }
    if let Some(b) = b {
        m.add(b, b, g)?;
    }
    if let (Some(a), Some(b)) = (a, b) {
        m.add(a, b, -g)?;
        m.add(b, a, -g)?;
    }
    Ok(())
}

fn add_rhs(rhs: &mut [f64], i: Option<usize>, v: f64) {
    if let Some(slot) = i.and_then(|i| rhs.get_mut(i)) {
        *slot += v;
    }
}

fn stamp_branch(m: &mut SparseBuilder, a: Option<usize>, b: Option<usize>, k: usize) -> Result<()> {
    if let Some(a) = a {
        m.add(a, k, 1.0)?;
        m.add(k, a, 1.0)?;
    }
    if let Some(b) = b {
        m.add(b, k, -1.0)?;
        m.add(k, b, -1.0)?;
    }
    Ok(())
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

pub fn assemble(c: &Circuit, layout: &Layout, mode: &Mode<'_>) -> Result<System> {
    let mut m = SparseBuilder::new(layout.size);
    let mut rhs = vec![0.0; layout.size];
    for n in 0..layout.nodes {
        m.add(n, n, GMIN)?;
    }
    let t = match mode {
        Mode::Dc { t, .. } | Mode::Tran { t, .. } => *t,
    };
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
                let v = source_value(mode, ei, wave.value_at(t));
                add_rhs(&mut rhs, Some(k), v);
            }
            ElementKind::CurrentSource { wave } => {
                let i = source_value(mode, ei, wave.value_at(t));
                add_rhs(&mut rhs, a, -i);
                add_rhs(&mut rhs, b, i);
            }
        }
    }
    Ok(System { matrix: m, rhs })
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

pub fn node_voltage(x: &[f64], n: NodeId) -> f64 {
    idx(n).and_then(|i| x.get(i).copied()).unwrap_or(0.0)
}
