use crate::error::{Result, SpiceError};
use crate::waveform::Waveform;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Hard limits that keep hostile input from exhausting memory.
pub const MAX_ELEMENTS: usize = 100_000;
pub const MAX_NODES: usize = 100_000;
pub const MAX_NAME_LEN: usize = 64;

/// Index of a circuit node. `NodeId(0)` is always ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub usize);

impl NodeId {
    pub const GROUND: NodeId = NodeId(0);
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ElementKind {
    Resistor {
        ohms: f64,
    },
    Capacitor {
        farads: f64,
    },
    Inductor {
        henries: f64,
    },
    VoltageSource {
        wave: Waveform,
    },
    CurrentSource {
        wave: Waveform,
    },
    /// Junction diode; terminal 1 is the anode, terminal 2 the cathode.
    Diode {
        model: DiodeModel,
    },
    /// `E`: voltage-controlled voltage source,
    /// `v(1) - v(2) = gain · (v(ctrl.0) - v(ctrl.1))`.
    Vcvs {
        gain: f64,
        ctrl: (NodeId, NodeId),
    },
    /// `G`: voltage-controlled current source; `gm · (v(ctrl.0) - v(ctrl.1))`
    /// flows from terminal 1 through the source to terminal 2 (SPICE sign).
    Vccs {
        gm: f64,
        ctrl: (NodeId, NodeId),
    },
    /// `F`: current-controlled current source; `gain · i(ctrl)` flows from
    /// terminal 1 through the source to terminal 2. `ctrl` names an element
    /// with a branch current (a voltage source or inductor).
    Cccs {
        gain: f64,
        ctrl: String,
    },
    /// `H`: current-controlled voltage source, `v(1) - v(2) = r · i(ctrl)`.
    Ccvs {
        r: f64,
        ctrl: String,
    },
}

/// Shockley junction diode parameters (classic SPICE defaults). Junction
/// capacitance, series resistance and breakdown are not modelled yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DiodeModel {
    /// Saturation current (A).
    pub is: f64,
    /// Emission coefficient.
    pub n: f64,
}

impl Default for DiodeModel {
    fn default() -> Self {
        Self { is: 1e-14, n: 1.0 }
    }
}

/// Small-signal excitation of an independent source for `.ac`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AcExcitation {
    pub magnitude: f64,
    pub phase_deg: f64,
}

impl ElementKind {
    /// Whether this element introduces an MNA branch-current unknown.
    pub fn is_nonlinear(&self) -> bool {
        matches!(self, Self::Diode { .. })
    }

    pub fn has_branch(&self) -> bool {
        matches!(
            self,
            Self::VoltageSource { .. }
                | Self::Inductor { .. }
                | Self::Vcvs { .. }
                | Self::Ccvs { .. }
        )
    }

    /// Controlling node pair of a voltage-controlled source.
    pub fn ctrl_nodes(&self) -> Option<(NodeId, NodeId)> {
        match self {
            Self::Vcvs { ctrl, .. } | Self::Vccs { ctrl, .. } => Some(*ctrl),
            _ => None,
        }
    }

    /// Name of the controlling element of a current-controlled source.
    pub fn ctrl_element(&self) -> Option<&str> {
        match self {
            Self::Cccs { ctrl, .. } | Self::Ccvs { ctrl, .. } => Some(ctrl),
            _ => None,
        }
    }

    fn validate(&self) -> std::result::Result<(), String> {
        let positive = |v: f64, what: &str| {
            if v.is_finite() && v > 0.0 {
                Ok(())
            } else {
                Err(format!("{what} must be positive and finite, got {v}"))
            }
        };
        match self {
            Self::Resistor { ohms } => positive(*ohms, "resistance"),
            Self::Capacitor { farads } => positive(*farads, "capacitance"),
            Self::Inductor { henries } => positive(*henries, "inductance"),
            Self::Diode { model } => {
                positive(model.is, "saturation current IS")?;
                if model.n.is_finite() && (0.1..=100.0).contains(&model.n) {
                    Ok(())
                } else {
                    Err(format!(
                        "emission coefficient N must be in 0.1..=100, got {}",
                        model.n
                    ))
                }
            }
            Self::Vcvs { gain: k, .. }
            | Self::Vccs { gm: k, .. }
            | Self::Cccs { gain: k, .. }
            | Self::Ccvs { r: k, .. } => {
                if k.is_finite() {
                    Ok(())
                } else {
                    Err(format!("controlled-source gain must be finite, got {k}"))
                }
            }
            Self::VoltageSource { wave } | Self::CurrentSource { wave } => {
                if wave.params().iter().all(|v| v.is_finite()) {
                    if let Waveform::Pulse {
                        rise,
                        fall,
                        width,
                        period,
                        delay,
                        ..
                    } = wave
                        && [*rise, *fall, *width, *period, *delay]
                            .iter()
                            .any(|v| *v < 0.0)
                    {
                        return Err("pulse timing parameters must be non-negative".into());
                    }
                    Ok(())
                } else {
                    Err("source parameters must be finite".into())
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub name: String,
    pub kind: ElementKind,
    /// `(positive, negative)` terminals.
    pub nodes: (NodeId, NodeId),
    /// AC excitation (independent sources only).
    #[serde(default)]
    pub ac: Option<AcExcitation>,
    /// Initial condition (SPICE `IC=`): capacitor voltage (V) or inductor
    /// current (A) at t = 0. Used only by a transient with `uic`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ic: Option<f64>,
}

/// A flat circuit: named nodes and two-terminal elements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Circuit {
    node_names: Vec<String>,
    lookup: BTreeMap<String, NodeId>,
    elements: Vec<Element>,
}

impl Default for Circuit {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize(name: &str) -> std::result::Result<String, String> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() {
        return Err("name must not be empty".into());
    }
    if n.len() > MAX_NAME_LEN {
        return Err(format!("name longer than {MAX_NAME_LEN} characters"));
    }
    if !n
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '#'))
    {
        return Err(format!("name {name:?} contains unsupported characters"));
    }
    Ok(n)
}

impl Circuit {
    pub fn new() -> Self {
        let mut lookup = BTreeMap::new();
        lookup.insert("0".to_owned(), NodeId::GROUND);
        lookup.insert("gnd".to_owned(), NodeId::GROUND);
        Self {
            node_names: vec!["0".to_owned()],
            lookup,
            elements: Vec::new(),
        }
    }

    /// Returns the node with this (case-insensitive) name, creating it if needed.
    /// `0` and `gnd` are ground.
    pub fn node(&mut self, name: &str) -> Result<NodeId> {
        let n = normalize(name).map_err(SpiceError::InvalidCircuit)?;
        if let Some(id) = self.lookup.get(&n) {
            return Ok(*id);
        }
        if self.node_names.len() >= MAX_NODES {
            return Err(SpiceError::Limit(format!("more than {MAX_NODES} nodes")));
        }
        let id = NodeId(self.node_names.len());
        self.node_names.push(n.clone());
        self.lookup.insert(n, id);
        Ok(id)
    }

    pub fn find_node(&self, name: &str) -> Option<NodeId> {
        normalize(name)
            .ok()
            .and_then(|n| self.lookup.get(&n).copied())
    }

    pub fn add(&mut self, name: &str, kind: ElementKind, pos: NodeId, neg: NodeId) -> Result<()> {
        let name = normalize(name).map_err(SpiceError::InvalidCircuit)?;
        if self.elements.len() >= MAX_ELEMENTS {
            return Err(SpiceError::Limit(format!(
                "more than {MAX_ELEMENTS} elements"
            )));
        }
        if self.elements.iter().any(|e| e.name == name) {
            return Err(SpiceError::InvalidCircuit(format!(
                "duplicate element name {name}"
            )));
        }
        let ctrl = kind.ctrl_nodes().map_or(Vec::new(), |(p, n)| vec![p, n]);
        for n in [pos, neg].into_iter().chain(ctrl) {
            if n.0 >= self.node_names.len() {
                return Err(SpiceError::InvalidCircuit(format!(
                    "element {name} references unknown node {}",
                    n.0
                )));
            }
        }
        kind.validate()
            .map_err(|m| SpiceError::InvalidCircuit(format!("{name}: {m}")))?;
        self.elements.push(Element {
            name,
            kind,
            nodes: (pos, neg),
            ac: None,
            ic: None,
        });
        Ok(())
    }

    /// Sets the initial condition (`IC=`) of a capacitor (volts) or inductor
    /// (amps).
    pub fn set_ic(&mut self, name: &str, value: f64) -> Result<()> {
        if !value.is_finite() {
            return Err(SpiceError::InvalidCircuit(format!(
                "{name}: initial condition must be finite"
            )));
        }
        let e = self
            .element_mut(name)
            .ok_or_else(|| SpiceError::InvalidCircuit(format!("no element named {name}")))?;
        if !matches!(
            e.kind,
            ElementKind::Capacitor { .. } | ElementKind::Inductor { .. }
        ) {
            return Err(SpiceError::InvalidCircuit(format!(
                "{name}: only capacitors and inductors take an initial condition"
            )));
        }
        e.ic = Some(value);
        Ok(())
    }

    /// Sets the `.ac` excitation of an independent source.
    pub fn set_ac(&mut self, name: &str, magnitude: f64, phase_deg: f64) -> Result<()> {
        if !(magnitude.is_finite() && phase_deg.is_finite()) {
            return Err(SpiceError::InvalidCircuit(format!(
                "{name}: AC magnitude/phase must be finite"
            )));
        }
        let e = self
            .element_mut(name)
            .ok_or_else(|| SpiceError::InvalidCircuit(format!("no element named {name}")))?;
        if !matches!(
            e.kind,
            ElementKind::VoltageSource { .. } | ElementKind::CurrentSource { .. }
        ) {
            return Err(SpiceError::InvalidCircuit(format!(
                "{name}: only independent sources take an AC excitation"
            )));
        }
        e.ac = Some(AcExcitation {
            magnitude,
            phase_deg,
        });
        Ok(())
    }

    pub fn is_nonlinear(&self) -> bool {
        self.elements.iter().any(|e| e.kind.is_nonlinear())
    }

    /// Checks cross-element references (controlling elements of `F`/`H`
    /// sources), which may be declared after their users.
    pub fn check_references(&self) -> Result<()> {
        for e in &self.elements {
            if let Some(ctrl) = e.kind.ctrl_element() {
                let ok = self.element(ctrl).is_some_and(|c| c.kind.has_branch());
                if !ok {
                    return Err(SpiceError::InvalidCircuit(format!(
                        "{}: controlling element {ctrl:?} must be a voltage source, inductor or E/H source",
                        e.name
                    )));
                }
                if ctrl.trim().eq_ignore_ascii_case(&e.name) {
                    return Err(SpiceError::InvalidCircuit(format!(
                        "{}: a source cannot be controlled by itself",
                        e.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// Convenience: add an element by node names.
    pub fn add_between(
        &mut self,
        name: &str,
        kind: ElementKind,
        pos: &str,
        neg: &str,
    ) -> Result<()> {
        let p = self.node(pos)?;
        let n = self.node(neg)?;
        self.add(name, kind, p, n)
    }

    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    pub fn element(&self, name: &str) -> Option<&Element> {
        let n = name.trim().to_ascii_lowercase();
        self.elements.iter().find(|e| e.name == n)
    }

    pub fn element_mut(&mut self, name: &str) -> Option<&mut Element> {
        let n = name.trim().to_ascii_lowercase();
        self.elements.iter_mut().find(|e| e.name == n)
    }

    /// Number of nodes including ground.
    pub fn node_count(&self) -> usize {
        self.node_names.len()
    }

    pub fn node_name(&self, id: NodeId) -> Option<&str> {
        self.node_names.get(id.0).map(String::as_str)
    }

    pub fn node_names(&self) -> &[String] {
        &self.node_names
    }
}
