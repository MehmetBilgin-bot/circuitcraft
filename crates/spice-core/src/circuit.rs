use crate::error::{Result, SpiceError};
use crate::mosfet::Channel;
use crate::waveform::Waveform;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Hard limits that keep hostile input from exhausting memory.
pub const MAX_ELEMENTS: usize = 100_000;
pub const MAX_NODES: usize = 100_000;
/// Longest element or node name: a part inside nested sheets is called by
/// its whole path (`sh1.sh2.r1`).
pub const MAX_NAME_LEN: usize = 200;

/// Circuit and nominal (model-measurement) temperature when none is given,
/// in °C, as in SPICE.
pub const DEFAULT_TEMP_C: f64 = 27.0;
/// Accepted circuit / nominal temperatures (°C): from liquid-nitrogen
/// cryogenics to well beyond any silicon device rating. Outside it the
/// junction equations under- or overflow.
pub const TEMP_RANGE_C: std::ops::RangeInclusive<f64> = -200.0..=600.0;

pub(crate) const ZERO_CELSIUS_K: f64 = 273.15;
/// Boltzmann constant (J/K) and elementary charge (C), exact SI 2019 values.
pub(crate) const BOLTZMANN: f64 = 1.380_649e-23;
pub(crate) const CHARGE: f64 = 1.602_176_634e-19;

/// Whether a node or element name was made by the simulator (internal
/// diode nodes and series resistors); user names cannot contain `:`.
pub fn is_internal(name: &str) -> bool {
    name.contains(':')
}

/// Thermal voltage kT/q (V) at `temp_c` °C.
pub fn thermal_voltage(temp_c: f64) -> f64 {
    BOLTZMANN * (temp_c + ZERO_CELSIUS_K) / CHARGE
}

fn check_temperature(what: &str, temp_c: f64) -> Result<()> {
    if temp_c.is_finite() && TEMP_RANGE_C.contains(&temp_c) {
        Ok(())
    } else {
        Err(SpiceError::InvalidCircuit(format!(
            "{what} {temp_c} °C outside {}..={} °C",
            TEMP_RANGE_C.start(),
            TEMP_RANGE_C.end()
        )))
    }
}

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
    /// Bipolar junction transistor (Gummel-Poon). Terminal 1 is the
    /// collector, terminal 2 the emitter; the base node is kept here.
    Bjt {
        model: crate::bjt::BjtModel,
        base: NodeId,
    },
    /// MOSFET (level 1). Terminal 1 is the drain, terminal 2 the source;
    /// the gate and bulk nodes are kept here.
    Mosfet {
        model: crate::mosfet::MosModel,
        #[serde(default)]
        geometry: crate::mosfet::MosGeometry,
        gate: NodeId,
        bulk: NodeId,
    },
    /// BSIM3v3 MOSFET ([`crate::bsim3`]), terminals as for `Mosfet`. The
    /// card is as given; `device` is the card evaluated for this geometry
    /// and the circuit temperature ([`Circuit::at_temperature`]).
    Bsim3 {
        card: std::sync::Arc<crate::bsim3::Bsim3Card>,
        #[serde(default)]
        geometry: crate::bsim3::Bsim3Geometry,
        gate: NodeId,
        bulk: NodeId,
        #[serde(skip)]
        device: Option<std::sync::Arc<crate::bsim3::Device>>,
    },
    /// BSIM4 MOSFET ([`crate::bsim4`]), kept like `Bsim3`.
    Bsim4 {
        card: std::sync::Arc<crate::bsim4::Bsim4Card>,
        #[serde(default)]
        geometry: crate::bsim4::Bsim4Geometry,
        gate: NodeId,
        bulk: NodeId,
        #[serde(skip)]
        device: Option<std::sync::Arc<crate::bsim4::Device>>,
    },
    /// The bias-dependent drain or source resistance of a BSIM4 transistor,
    /// from its terminal to the internal node. Only in circuits
    /// [`Circuit::for_analysis`] made.
    #[serde(skip)]
    Bsim4Access {
        access: std::sync::Arc<crate::bsim4::Access>,
        gate: NodeId,
        bulk: NodeId,
    },
    /// A bulk junction of a BSIM4 transistor, anode first. Only in circuits
    /// [`Circuit::for_analysis`] made.
    #[serde(skip)]
    Bsim4Junction {
        junction: std::sync::Arc<crate::bsim4::Junction>,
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
    /// `B` source, or an `E`/`G`/`F`/`H` source with `POLY(n)`: `expr`
    /// of the circuit quantities `inputs` (its probes, in order). With
    /// `current`, the value flows from terminal 1 through the source to
    /// terminal 2; otherwise it is `v(1) - v(2)`.
    Behavioural {
        current: bool,
        expr: crate::expr::Expr,
        inputs: Vec<Quantity>,
    },
    /// `S` / `W`: a switch between terminals 1 and 2 whose resistance is
    /// `ron` or `roff`, controlled by a voltage or a branch current with
    /// hysteresis (see [`SwitchModel::energised`]). `on` is the state
    /// before any history: inside the hysteresis band at the operating
    /// point (SPICE `ON` / `OFF`, default off).
    Switch {
        model: SwitchModel,
        control: SwitchControl,
        #[serde(default)]
        on: bool,
    },
    /// A fuse between terminals 1 and 2: its cold resistance until the
    /// heat of the current through it melts it, then open for good (see
    /// [`FuseModel`]). `blown` starts it open.
    Fuse {
        model: FuseModel,
        #[serde(default)]
        blown: bool,
    },
}

/// What controls a [`ElementKind::Switch`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SwitchControl {
    /// `v(a) - v(b)` (SPICE `S`).
    Voltage(NodeId, NodeId),
    /// The branch current of the named element (SPICE `W`): a voltage
    /// source, inductor or voltage-output source.
    Current(String),
}

/// Switch model (SPICE `.model NAME SW(VT VH RON ROFF)` for voltage
/// control, `CSW(IT IH RON ROFF)` for current control). The defaults are
/// SPICE's: threshold 0, no hysteresis, 1 Ω on, 1 TΩ off.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SwitchModel {
    /// Threshold (V or A).
    pub vt: f64,
    /// Hysteresis half-width (V or A), not negative.
    pub vh: f64,
    /// Resistance when energised (Ω).
    pub ron: f64,
    /// Resistance when not energised (Ω).
    pub roff: f64,
}

impl SwitchModel {
    pub const DEFAULT: SwitchModel = SwitchModel {
        vt: 0.0,
        vh: 0.0,
        ron: 1.0,
        roff: 1e12,
    };

    /// State after the control reads `x`, given state `prev`: energised
    /// above `vt + vh`, released below `vt - vh`, unchanged in between
    /// (both bounds exclusive).
    pub fn energised(&self, prev: bool, x: f64) -> bool {
        if x > self.vt + self.vh {
            true
        } else if x < self.vt - self.vh {
            false
        } else {
            prev
        }
    }

    /// The bound the control crosses to leave state `from`.
    pub fn threshold(&self, from: bool) -> f64 {
        if from {
            self.vt - self.vh
        } else {
            self.vt + self.vh
        }
    }

    /// Conductance (S) in state `on`.
    pub fn conductance(&self, on: bool) -> f64 {
        1.0 / if on { self.ron } else { self.roff }
    }
}

impl Default for SwitchModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Fuse model: a resistance `r` heated by the current through it. The
/// heat `E` (A²s) follows `dE/dt = i² - E/τ` with `τ = i2t / imin²`, so a
/// current far above `imin` melts the fuse once `∫i²dt` reaches `i2t`
/// (its melting integral), while a current below `imin` never does (the
/// heat settles at `i²τ < i2t`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FuseModel {
    /// Cold resistance (Ω).
    pub r: f64,
    /// Minimum fusing current (A).
    pub imin: f64,
    /// Melting integral (A²s).
    pub i2t: f64,
}

/// Resistance of a blown fuse (Ω).
pub const FUSE_OPEN_OHMS: f64 = 1e9;

impl FuseModel {
    /// Cooling time constant (s).
    pub fn tau(&self) -> f64 {
        self.i2t / (self.imin * self.imin)
    }

    /// Conductance (S), intact or blown.
    pub fn conductance(&self, blown: bool) -> f64 {
        1.0 / if blown { FUSE_OPEN_OHMS } else { self.r }
    }

    /// Heat after a backward-Euler step of `h` seconds with current `i`.
    pub fn heat_after(&self, heat: f64, i: f64, h: f64) -> f64 {
        (heat + h * i * i) / (1.0 + h / self.tau())
    }
}

/// A circuit quantity a behavioural source reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Quantity {
    /// `v(a) - v(b)`.
    Voltage(NodeId, NodeId),
    /// The branch current of the named element (a voltage source,
    /// inductor or voltage-output controlled source).
    Current(String),
}

/// Junction diode parameters with the classic SPICE defaults: Shockley
/// current, series resistance, depletion and diffusion (transit-time)
/// charge, and reverse breakdown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DiodeModel {
    /// Saturation current (A) at the nominal temperature.
    pub is: f64,
    /// Emission coefficient.
    pub n: f64,
    /// Saturation-current temperature exponent (SPICE `XTI`; 3 for a pn
    /// junction, 2 for a Schottky barrier).
    #[serde(default = "default_xti")]
    pub xti: f64,
    /// Activation energy in eV (SPICE `EG`; 1.11 for silicon, 0.69 for a
    /// Schottky barrier, 0.67 for germanium).
    #[serde(default = "default_eg")]
    pub eg: f64,
    /// Ohmic series resistance (Ω, SPICE `RS`); 0 means none.
    #[serde(default)]
    pub rs: f64,
    /// Zero-bias junction capacitance (F, SPICE `CJO`).
    #[serde(default)]
    pub cjo: f64,
    /// Junction potential (V, SPICE `VJ`).
    #[serde(default = "default_vj")]
    pub vj: f64,
    /// Grading coefficient (SPICE `M`).
    #[serde(default = "default_m")]
    pub m: f64,
    /// Forward-bias depletion capacitance coefficient (SPICE `FC`).
    #[serde(default = "default_fc")]
    pub fc: f64,
    /// Transit time (s, SPICE `TT`): diffusion charge `TT · Id`.
    #[serde(default)]
    pub tt: f64,
    /// Reverse breakdown voltage (V, SPICE `BV`); `None` means none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bv: Option<f64>,
    /// Reverse current at `-BV` (A, SPICE `IBV`).
    #[serde(default = "default_ibv")]
    pub ibv: f64,
    /// Flicker (1/f) noise coefficient (SPICE `KF`); 0 means none.
    #[serde(default)]
    pub kf: f64,
    /// Exponent of the current in the flicker noise (SPICE `AF`).
    #[serde(default = "default_af")]
    pub af: f64,
    /// Forward current (A) from which the exponential goes on as its
    /// tangent; set by the solver for the junctions of a BSIM3 transistor
    /// (`IJTH`).
    #[serde(skip)]
    pub linear_above: Option<f64>,
}

/// The default `AF` of every device.
pub(crate) fn default_af() -> f64 {
    1.0
}

/// Checks a device's flicker noise parameters.
pub(crate) fn validate_flicker(kf: f64, af: f64) -> std::result::Result<(), String> {
    if !(kf.is_finite() && (0.0..=1.0).contains(&kf)) {
        return Err(format!(
            "flicker noise coefficient KF must be in 0..=1, got {kf}"
        ));
    }
    if !(af.is_finite() && (0.1..=10.0).contains(&af)) {
        return Err(format!(
            "flicker noise exponent AF must be in 0.1..=10, got {af}"
        ));
    }
    Ok(())
}

fn default_ibv() -> f64 {
    DiodeModel::DEFAULT.ibv
}

fn default_vj() -> f64 {
    DiodeModel::DEFAULT.vj
}

fn default_m() -> f64 {
    DiodeModel::DEFAULT.m
}

fn default_fc() -> f64 {
    DiodeModel::DEFAULT.fc
}

fn default_xti() -> f64 {
    DiodeModel::DEFAULT.xti
}

fn default_eg() -> f64 {
    DiodeModel::DEFAULT.eg
}

impl DiodeModel {
    /// Classic SPICE defaults: a small silicon junction.
    pub const DEFAULT: DiodeModel = DiodeModel {
        is: 1e-14,
        n: 1.0,
        xti: 3.0,
        eg: 1.11,
        rs: 0.0,
        cjo: 0.0,
        vj: 1.0,
        m: 0.5,
        fc: 0.5,
        tt: 0.0,
        bv: None,
        ibv: 1e-3,
        kf: 0.0,
        af: 1.0,
        linear_above: None,
    };

    /// Whether the junction stores charge (needs a transient companion).
    pub fn has_charge(&self) -> bool {
        self.cjo > 0.0 || self.tt > 0.0
    }

    /// Saturation current (A) at `temp_c` for parameters given at `tnom_c`
    /// (°C), with the textbook SPICE temperature law
    /// `IS(T) = IS · exp((T/Tnom − 1) · EG / (N·Vt(T))) · (T/Tnom)^(XTI/N)`
    /// (e.g. P. Antognetti, G. Massobrio, "Semiconductor Device Modeling
    /// with SPICE", ch. 1). Exactly `IS` when `temp_c == tnom_c`.
    pub fn saturation_current(&self, temp_c: f64, tnom_c: f64) -> f64 {
        let ratio = (temp_c + ZERO_CELSIUS_K) / (tnom_c + ZERO_CELSIUS_K);
        let nvt = self.n * thermal_voltage(temp_c);
        self.is * ((ratio - 1.0) * self.eg / nvt).exp() * ratio.powf(self.xti / self.n)
    }

    /// Junction potential `VJ` (V) and zero-bias capacitance `CJO` (F) at
    /// `temp_c` for parameters given at `tnom_c` (P. Antognetti,
    /// G. Massobrio, "Semiconductor Device Modeling with SPICE", ch. 1):
    /// `VJ(T) = VJ·T/Tnom − 3·Vt·ln(T/Tnom) − Eg(Tnom)·T/Tnom + Eg(T)` and
    /// `CJO(T) = CJO·(1 + M·(4e-4·(T − Tnom) − (VJ(T) − VJ)/VJ))`.
    pub fn junction_at(&self, temp_c: f64, tnom_c: f64) -> (f64, f64) {
        junction_at(self.vj, self.cjo, self.m, temp_c, tnom_c)
    }
}

/// The junction temperature law of [`DiodeModel::junction_at`] for any
/// junction (`vj`, `cj`, grading `m`), also used by transistors.
pub(crate) fn junction_at(vj: f64, cj: f64, m: f64, temp_c: f64, tnom_c: f64) -> (f64, f64) {
    let (t, t0) = (temp_c + ZERO_CELSIUS_K, tnom_c + ZERO_CELSIUS_K);
    let ratio = t / t0;
    let vj_t = vj * ratio - 3.0 * thermal_voltage(temp_c) * ratio.ln() - silicon_gap(t0) * ratio
        + silicon_gap(t);
    let cj_t = cj * (1.0 + m * (4e-4 * (t - t0) - (vj_t - vj) / vj));
    (vj_t, cj_t)
}

/// Silicon band gap (eV) at `t_k` kelvin, the empirical fit of the classic
/// SPICE junction models: `Eg(T) = 1.16 − 7.02e-4·T²/(T + 1108)`.
pub(crate) fn silicon_gap(t_k: f64) -> f64 {
    1.16 - 7.02e-4 * t_k * t_k / (t_k + 1108.0)
}

impl Default for DiodeModel {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Resistor temperature coefficients (SPICE `TC1`, `TC2`):
/// `R(T) = R · (1 + TC1·ΔT + TC2·ΔT²)` with `ΔT = T − Tnom`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TempCoeffs {
    /// Linear coefficient (1/°C).
    pub tc1: f64,
    /// Quadratic coefficient (1/°C²).
    #[serde(default)]
    pub tc2: f64,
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
        matches!(
            self,
            Self::Diode { .. }
                | Self::Bjt { .. }
                | Self::Mosfet { .. }
                | Self::Bsim3 { .. }
                | Self::Bsim4 { .. }
                | Self::Bsim4Access { .. }
                | Self::Bsim4Junction { .. }
                | Self::Behavioural { .. }
                | Self::Switch { .. }
        )
    }

    /// Channel type of a MOSFET of any model.
    pub fn mos_channel(&self) -> Option<Channel> {
        match self {
            Self::Mosfet { model, .. } => Some(model.channel),
            Self::Bsim3 { card, .. } => Some(card.channel),
            Self::Bsim4 { card, .. } => Some(card.channel),
            _ => None,
        }
    }

    /// The device, gate and bulk of a transistor whose model gives the
    /// currents and charges of its four terminals, once it is evaluated for
    /// the temperature.
    pub(crate) fn four_terminal(&self) -> Option<(&dyn crate::bsim::FourTerminal, NodeId, NodeId)> {
        match self {
            Self::Bsim3 {
                device: Some(d),
                gate,
                bulk,
                ..
            } => Some((d.as_ref(), *gate, *bulk)),
            Self::Bsim4 {
                device: Some(d),
                gate,
                bulk,
                ..
            } => Some((d.as_ref(), *gate, *bulk)),
            Self::Bsim4Access { access, gate, bulk } => Some((access.as_ref(), *gate, *bulk)),
            _ => None,
        }
    }

    /// Nodes an element uses besides its two terminals.
    pub fn extra_nodes(&self) -> Vec<NodeId> {
        match self {
            Self::Vcvs { ctrl, .. } | Self::Vccs { ctrl, .. } => vec![ctrl.0, ctrl.1],
            Self::Switch {
                control: SwitchControl::Voltage(a, b),
                ..
            } => vec![*a, *b],
            Self::Bjt { base, .. } => vec![*base],
            Self::Mosfet { gate, bulk, .. }
            | Self::Bsim3 { gate, bulk, .. }
            | Self::Bsim4 { gate, bulk, .. }
            | Self::Bsim4Access { gate, bulk, .. } => vec![*gate, *bulk],
            Self::Behavioural { inputs, .. } => inputs
                .iter()
                .flat_map(|q| match q {
                    Quantity::Voltage(a, b) => vec![*a, *b],
                    Quantity::Current(_) => Vec::new(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn has_branch(&self) -> bool {
        matches!(
            self,
            Self::VoltageSource { .. }
                | Self::Inductor { .. }
                | Self::Vcvs { .. }
                | Self::Ccvs { .. }
                | Self::Behavioural { current: false, .. }
        )
    }

    /// Controlling node pair of a voltage-controlled source.
    pub fn ctrl_nodes(&self) -> Option<(NodeId, NodeId)> {
        match self {
            Self::Vcvs { ctrl, .. } | Self::Vccs { ctrl, .. } => Some(*ctrl),
            Self::Switch {
                control: SwitchControl::Voltage(a, b),
                ..
            } => Some((*a, *b)),
            _ => None,
        }
    }

    /// Name of the controlling element of a current-controlled source.
    pub fn ctrl_element(&self) -> Option<&str> {
        match self {
            Self::Cccs { ctrl, .. } | Self::Ccvs { ctrl, .. } => Some(ctrl),
            Self::Switch {
                control: SwitchControl::Current(ctrl),
                ..
            } => Some(ctrl),
            _ => None,
        }
    }

    pub(crate) fn validate(&self) -> std::result::Result<(), String> {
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
                let within = |v: f64, lo: f64, hi: f64, what: &str| {
                    if v.is_finite() && (lo..=hi).contains(&v) {
                        Ok(())
                    } else {
                        Err(format!("{what} must be in {lo}..={hi}, got {v}"))
                    }
                };
                within(model.n, 0.1, 100.0, "emission coefficient N")?;
                within(model.xti, -50.0, 50.0, "temperature exponent XTI")?;
                within(model.eg, 0.1, 10.0, "activation energy EG (eV)")?;
                within(model.rs, 0.0, 1e9, "series resistance RS (Ω)")?;
                within(model.cjo, 0.0, 1.0, "junction capacitance CJO (F)")?;
                within(model.vj, 0.01, 10.0, "junction potential VJ (V)")?;
                within(model.m, 0.01, 0.99, "grading coefficient M")?;
                within(model.fc, 0.0, 0.95, "capacitance coefficient FC")?;
                within(model.tt, 0.0, 1.0, "transit time TT (s)")?;
                within(model.ibv, 1e-18, 100.0, "breakdown current IBV (A)")?;
                validate_flicker(model.kf, model.af)?;
                match model.bv {
                    Some(bv) => within(bv, 0.5, 1e5, "breakdown voltage BV (V)"),
                    None => Ok(()),
                }
            }
            Self::Bjt { model, .. } => model.validate(),
            Self::Switch { model, .. } => {
                positive(model.ron, "switch on resistance RON")?;
                positive(model.roff, "switch off resistance ROFF")?;
                if !model.vt.is_finite() {
                    return Err(format!("switch threshold must be finite, got {}", model.vt));
                }
                if !(model.vh.is_finite() && model.vh >= 0.0) {
                    return Err(format!(
                        "switch hysteresis must be finite and not negative, got {}",
                        model.vh
                    ));
                }
                Ok(())
            }
            Self::Fuse { model, .. } => {
                positive(model.r, "fuse resistance")?;
                positive(model.imin, "minimum fusing current")?;
                positive(model.i2t, "melting integral I²t")
            }
            Self::Mosfet {
                model, geometry, ..
            } => {
                model.validate()?;
                geometry.validate(model)
            }
            Self::Bsim3 { card, geometry, .. } => {
                crate::bsim3::Device::new(card, geometry, DEFAULT_TEMP_C, DEFAULT_TEMP_C)
                    .map(|_| ())
            }
            Self::Bsim4 { card, geometry, .. } => {
                crate::bsim4::Device::new(card, geometry, DEFAULT_TEMP_C, DEFAULT_TEMP_C)
                    .map(|_| ())
            }
            // Made from a checked transistor.
            Self::Bsim4Access { .. } | Self::Bsim4Junction { .. } => Ok(()),
            Self::Behavioural { expr, inputs, .. } => {
                if inputs.len() > crate::expr::MAX_PROBES {
                    return Err(format!(
                        "a behavioural source reads at most {} quantities",
                        crate::expr::MAX_PROBES
                    ));
                }
                match expr
                    .names()
                    .into_iter()
                    .find(|n| !matches!(n.as_str(), "time" | "temper" | "pi"))
                {
                    Some(n) => Err(format!("unknown parameter {n} in a behavioural source")),
                    None => Ok(()),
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
    /// Temperature coefficients (resistors only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tc: Option<TempCoeffs>,
    /// Noise the element adds beyond its physical noise, for macro models
    /// (see [`NoiseDensity`]); the netlist format cannot carry it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<NoiseDensity>,
}

/// A noise current between an element's terminals with the spectral
/// density `white · √(1 + corner / f)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NoiseDensity {
    /// White level (A/√Hz).
    pub white: f64,
    /// Frequency (Hz) where the 1/f part equals the white part; 0: none.
    pub corner: f64,
}

/// A flat circuit: named nodes and two-terminal elements, simulated at one
/// temperature (SPICE `.temp`, default 27 °C) with device parameters given at
/// the nominal temperature (SPICE `TNOM`, default 27 °C).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Circuit {
    node_names: Vec<String>,
    lookup: BTreeMap<String, NodeId>,
    elements: Vec<Element>,
    /// Element name → position in `elements` (elements are only appended,
    /// never removed or renamed). Rebuilt lazily when missing, e.g. after
    /// deserialisation; see [`Circuit::element_index`].
    #[serde(skip)]
    names: BTreeMap<String, usize>,
    #[serde(default = "default_temp")]
    temp_c: f64,
    #[serde(default = "default_temp")]
    tnom_c: f64,
    /// Who follows the analyses of this circuit; no part of its value.
    #[serde(skip)]
    control: crate::RunControl,
}

fn default_temp() -> f64 {
    DEFAULT_TEMP_C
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
            names: BTreeMap::new(),
            temp_c: DEFAULT_TEMP_C,
            tnom_c: DEFAULT_TEMP_C,
            control: Default::default(),
        }
    }

    /// Lets `control` follow and stop the analyses of this circuit.
    pub fn set_control(&mut self, control: crate::RunControl) {
        self.control = control;
    }

    pub fn control(&self) -> &crate::RunControl {
        &self.control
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
        if self.element_index(&name).is_some() {
            return Err(SpiceError::InvalidCircuit(format!(
                "duplicate element name {name}"
            )));
        }
        for n in [pos, neg].into_iter().chain(kind.extra_nodes()) {
            if n.0 >= self.node_names.len() {
                return Err(SpiceError::InvalidCircuit(format!(
                    "element {name} references unknown node {}",
                    n.0
                )));
            }
        }
        kind.validate()
            .map_err(|m| SpiceError::InvalidCircuit(format!("{name}: {m}")))?;
        self.push(Element {
            name,
            kind,
            nodes: (pos, neg),
            ac: None,
            ic: None,
            tc: None,
            noise: None,
        });
        Ok(())
    }

    /// Circuit temperature (°C) used by every analysis.
    pub fn temperature(&self) -> f64 {
        self.temp_c
    }

    /// Sets the circuit temperature (SPICE `.temp`), in °C.
    pub fn set_temperature(&mut self, temp_c: f64) -> Result<()> {
        check_temperature("temperature", temp_c)?;
        self.temp_c = temp_c;
        Ok(())
    }

    /// Temperature (°C) at which device parameters were measured.
    pub fn nominal_temperature(&self) -> f64 {
        self.tnom_c
    }

    /// Sets the nominal temperature (SPICE `.options tnom`), in °C.
    pub fn set_nominal_temperature(&mut self, tnom_c: f64) -> Result<()> {
        check_temperature("nominal temperature", tnom_c)?;
        self.tnom_c = tnom_c;
        Ok(())
    }

    /// Thermal voltage kT/q at the circuit temperature.
    pub fn thermal_voltage(&self) -> f64 {
        thermal_voltage(self.temp_c)
    }

    /// Sets the temperature coefficients (SPICE `TC1=`, `TC2=`) of a
    /// resistor.
    pub fn set_tc(&mut self, name: &str, tc1: f64, tc2: f64) -> Result<()> {
        if !(tc1.is_finite() && tc2.is_finite() && tc1.abs() <= 1.0 && tc2.abs() <= 1.0) {
            return Err(SpiceError::InvalidCircuit(format!(
                "{name}: temperature coefficients must be finite and at most 1 in magnitude"
            )));
        }
        let e = self
            .element_mut(name)
            .ok_or_else(|| SpiceError::InvalidCircuit(format!("no element named {name}")))?;
        if !matches!(e.kind, ElementKind::Resistor { .. }) {
            return Err(SpiceError::InvalidCircuit(format!(
                "not yet supported: temperature coefficients on {name} (resistors only)"
            )));
        }
        e.tc = Some(TempCoeffs { tc1, tc2 });
        Ok(())
    }

    /// The same circuit with its device parameters re-expressed for another
    /// nominal temperature, with identical behaviour at every temperature:
    /// `IS` and `VJ` become their values at `tnom_c` (their laws are
    /// unchanged by moving the reference point) and a resistor's quadratic
    /// `R·(1 + TC1·ΔT + TC2·ΔT²)` is expanded around `tnom_c`. `CJO`'s law
    /// is linear in `ΔT` and `ΔVJ`, so after a move it agrees to first order
    /// only. The circuit temperature is kept.
    pub fn with_nominal_temperature(&self, tnom_c: f64) -> Result<Circuit> {
        check_temperature("nominal temperature", tnom_c)?;
        let mut moved = self.clone();
        moved.tnom_c = tnom_c;
        moved.temp_c = tnom_c;
        // Values at the new nominal temperature, computed with the old one.
        let mut at_new = self.clone();
        at_new.temp_c = tnom_c;
        let at_new = at_new.at_temperature()?;
        let shift = tnom_c - self.tnom_c;
        for (e, v) in moved.elements.iter_mut().zip(at_new.elements) {
            match (&mut e.kind, v.kind) {
                (ElementKind::Resistor { ohms }, ElementKind::Resistor { ohms: r_new }) => {
                    if let Some(tc) = e.tc.as_mut() {
                        let scale = r_new / *ohms;
                        *tc = TempCoeffs {
                            tc1: (tc.tc1 + 2.0 * tc.tc2 * shift) / scale,
                            tc2: tc.tc2 / scale,
                        };
                        *ohms = r_new;
                    }
                }
                (ElementKind::Diode { model }, ElementKind::Diode { model: m_new }) => {
                    model.is = m_new.is;
                    model.vj = m_new.vj;
                    model.cjo = m_new.cjo;
                }
                (ElementKind::Bjt { model, .. }, ElementKind::Bjt { model: m_new, .. }) => {
                    *model = m_new;
                }
                (ElementKind::Mosfet { model, .. }, ElementKind::Mosfet { model: m_new, .. }) => {
                    *model = m_new;
                }
                // The card keeps the temperature its values are for.
                (ElementKind::Bsim3 { card, .. }, _) if card.given("tnom").is_none() => {
                    std::sync::Arc::make_mut(card)
                        .params
                        .insert("tnom".into(), self.tnom_c);
                }
                (ElementKind::Bsim4 { card, .. }, _) if card.given("tnom").is_none() => {
                    std::sync::Arc::make_mut(card)
                        .params
                        .insert("tnom".into(), self.tnom_c);
                }
                _ => {}
            }
        }
        moved.temp_c = self.temp_c;
        Ok(moved)
    }

    /// The circuit an analysis actually solves: temperature dependences
    /// evaluated ([`Circuit::at_temperature`]) and every diode `RS` split
    /// off as a resistor to an internal node. Internal nodes and elements
    /// carry names with a `:` (`d1:a`, `d1:rs`), which user names cannot
    /// contain ([`is_internal`]); results leave them out.
    pub fn for_analysis(&self) -> Result<Circuit> {
        let mut c = self.at_temperature()?;
        for i in 0..c.elements.len() {
            let Some(e) = c.elements.get(i) else { continue };
            if let ElementKind::Bjt { model, base } = e.kind {
                let (name, (col, emi)) = (e.name.clone(), e.nodes);
                let mut split = |outer: NodeId, ohms: f64, tag: &str| -> Result<NodeId> {
                    if ohms <= 0.0 {
                        return Ok(outer);
                    }
                    c.split_off(&name, outer, ohms, tag)
                };
                let b = split(base, model.rb, "b")?;
                let k = split(col, model.rc, "c")?;
                let em = split(emi, model.re, "e")?;
                if let Some(q) = c.elements.get_mut(i) {
                    q.nodes = (k, em);
                    if let ElementKind::Bjt { model, base } = &mut q.kind {
                        *base = b;
                        (model.rb, model.rc, model.re) = (0.0, 0.0, 0.0);
                    }
                }
                continue;
            }
            if let ElementKind::Bsim3 {
                device: Some(device),
                bulk,
                ..
            } = &e.kind
            {
                let (device, bulk) = (device.clone(), *bulk);
                c.expand_bsim3(i, &device, bulk)?;
                continue;
            }
            if let ElementKind::Bsim4 {
                device: Some(device),
                gate,
                bulk,
                ..
            } = &e.kind
            {
                let (device, gate, bulk) = (device.clone(), *gate, *bulk);
                c.expand_bsim4(i, &device, gate, bulk)?;
                continue;
            }
            if let ElementKind::Mosfet {
                model,
                geometry,
                gate,
                bulk,
            } = e.kind
            {
                c.expand_mosfet(i, &model, &geometry, gate, bulk)?;
                continue;
            }
            let ElementKind::Diode { model } = e.kind else {
                continue;
            };
            if model.rs <= 0.0 {
                continue;
            }
            let (anode, name) = (e.nodes.0, e.name.clone());
            let internal = c.split_off(&name, anode, model.rs, "a")?;
            if let Some(d) = c.elements.get_mut(i) {
                d.nodes.0 = internal;
                if let ElementKind::Diode { model } = &mut d.kind {
                    model.rs = 0.0;
                }
            }
        }
        Ok(c)
    }

    /// Appends an internal node `<device>:<tag>` and the resistor
    /// `<device>:r<tag>` from `outer` to it (outer node first, so an
    /// internal node can be traced back to its terminal).
    /// Appends a simulator-made element `device:tag`.
    fn add_internal(
        &mut self,
        device: &str,
        tag: &str,
        kind: ElementKind,
        nodes: (NodeId, NodeId),
    ) -> Result<()> {
        if self.elements.len() >= MAX_ELEMENTS {
            return Err(SpiceError::Limit(
                "internal device elements exceed the circuit size limits".into(),
            ));
        }
        self.push(Element {
            name: format!("{device}:{tag}"),
            kind,
            nodes,
            ac: None,
            ic: None,
            tc: None,
            noise: None,
        });
        Ok(())
    }

    /// Splits element `i`, a MOSFET, into what the solver stamps: `RD`/`RS`
    /// to internal drain/source nodes, the bulk-drain and bulk-source
    /// junctions as diodes (`IS`, `CBD`/`CBS` or `CJ`·area, `PB`, `MJ`,
    /// `FC`) and the overlap capacitances as capacitors. The channel and
    /// its Meyer capacitances stay in the element.
    fn expand_mosfet(
        &mut self,
        i: usize,
        model: &crate::mosfet::MosModel,
        geometry: &crate::mosfet::MosGeometry,
        gate: NodeId,
        bulk: NodeId,
    ) -> Result<()> {
        let Some(e) = self.elements.get(i) else {
            return Ok(());
        };
        let (name, (drain, source)) = (e.name.clone(), e.nodes);
        let split = |c: &mut Circuit, outer: NodeId, ohms: f64, tag: &str| -> Result<NodeId> {
            if ohms <= 0.0 {
                return Ok(outer);
            }
            c.split_off(&name, outer, ohms, tag)
        };
        let (rd, rs) = geometry.series_resistances(model);
        let d = split(self, drain, rd, "d")?;
        let s = split(self, source, rs, "s")?;
        if let Some(m) = self.elements.get_mut(i) {
            m.nodes = (d, s);
            if let ElementKind::Mosfet { model, .. } = &mut m.kind {
                (model.rd, model.rs, model.rsh) = (0.0, 0.0, 0.0);
            }
        }
        // Bulk junctions: anode on the p side (the bulk of an n-channel
        // device, the diffusion of a p-channel one).
        let n_channel = model.channel == Channel::N;
        for (tag, diffusion, zero_bias, area) in [
            ("dbd", d, model.cbd, geometry.ad),
            ("dbs", s, model.cbs, geometry.as_),
        ] {
            let cjo = if zero_bias > 0.0 {
                zero_bias
            } else {
                model.cj * area
            };
            let diode = DiodeModel {
                is: model.is,
                cjo,
                vj: model.pb,
                m: model.mj,
                fc: model.fc,
                ..DiodeModel::DEFAULT
            };
            let nodes = if n_channel {
                (bulk, diffusion)
            } else {
                (diffusion, bulk)
            };
            self.add_internal(&name, tag, ElementKind::Diode { model: diode }, nodes)?;
        }
        let leff = geometry.leff(model);
        for (tag, farads, other) in [
            ("cgso", model.cgso * geometry.w, s),
            ("cgdo", model.cgdo * geometry.w, d),
            ("cgbo", model.cgbo * leff, bulk),
        ] {
            if farads > 0.0 {
                self.add_internal(&name, tag, ElementKind::Capacitor { farads }, (gate, other))?;
            }
        }
        Ok(())
    }

    /// Splits element `i`, a BSIM3 transistor, into what the solver stamps:
    /// the diffusion resistances (`RSH`) to internal drain/source nodes and
    /// the bulk junctions as diodes, one for each depletion capacitance
    /// with a law of its own (the first carries the current). Channel,
    /// gate charges and overlaps stay in the element.
    fn expand_bsim3(
        &mut self,
        i: usize,
        device: &crate::bsim3::Device,
        bulk: NodeId,
    ) -> Result<()> {
        let Some(e) = self.elements.get(i) else {
            return Ok(());
        };
        let (name, (drain, source)) = (e.name.clone(), e.nodes);
        let split = |c: &mut Circuit, outer: NodeId, ohms: f64, tag: &str| -> Result<NodeId> {
            if ohms <= 0.0 {
                return Ok(outer);
            }
            c.split_off(&name, outer, ohms, tag)
        };
        let d = split(self, drain, device.rd, "d")?;
        let s = split(self, source, device.rs, "s")?;
        if let Some(m) = self.elements.get_mut(i) {
            m.nodes = (d, s);
        }
        for (tag, diffusion, junction) in [("dbd", d, &device.drain), ("dbs", s, &device.source)] {
            // Components with the same law are one capacitance.
            let mut parts: Vec<crate::bsim3::Depletion> = Vec::new();
            for part in junction.depletion {
                match parts
                    .iter_mut()
                    .find(|q| q.pb == part.pb && q.mj == part.mj)
                {
                    Some(q) => q.cj += part.cj,
                    None => parts.push(part),
                }
            }
            for (k, part) in parts.into_iter().enumerate() {
                if k > 0 && part.cj <= 0.0 {
                    continue;
                }
                let diode = DiodeModel {
                    is: if k == 0 { junction.is } else { 0.0 },
                    // The model's own value of kT/q.
                    n: device.nj * device.vtm / self.thermal_voltage(),
                    cjo: part.cj,
                    vj: part.pb,
                    m: part.mj,
                    // Linear in forward bias.
                    fc: 0.0,
                    linear_above: (device.ijth > 0.0).then_some(device.ijth),
                    ..DiodeModel::DEFAULT
                };
                let nodes = if device.channel == crate::mosfet::Channel::N {
                    (bulk, diffusion)
                } else {
                    (diffusion, bulk)
                };
                let tag = if k == 0 {
                    tag.to_owned()
                } else {
                    format!("{tag}{}", k + 1)
                };
                self.add_internal(&name, &tag, ElementKind::Diode { model: diode }, nodes)?;
            }
        }
        Ok(())
    }

    /// Splits element `i`, a BSIM4 transistor, into what the solver stamps:
    /// diffusion and gate resistances to internal nodes, the substrate
    /// network, and the bulk junctions. Channel, tunnelling currents and
    /// gate charges stay in the element.
    fn expand_bsim4(
        &mut self,
        i: usize,
        device: &crate::bsim4::Device,
        gate: NodeId,
        bulk: NodeId,
    ) -> Result<()> {
        let Some(e) = self.elements.get(i) else {
            return Ok(());
        };
        let (name, (drain, source)) = (e.name.clone(), e.nodes);
        let net = &device.network;
        let mut split = |outer: NodeId, ohms: f64, tag: &str| -> Result<NodeId> {
            if ohms <= 0.0 {
                return Ok(outer);
            }
            self.split_off(&name, outer, ohms, tag)
        };
        let g = split(gate, net.rg, "g")?;
        let mut d = split(drain, net.rd, "d")?;
        let mut s = split(source, net.rs, "s")?;
        // Body below the channel, and below the drain and source junctions.
        let mut body = [bulk; 3];
        if let Some([rbpb, rbpd, rbps, rbdb, rbsb]) = net.body {
            let b = self.split_off(&name, bulk, rbpb, "b")?;
            let below_d = self.split_off(&name, b, rbpd, "bd")?;
            let below_s = self.split_off(&name, b, rbps, "bs")?;
            for (tag, node, ohms) in [("rbdb", below_d, rbdb), ("rbsb", below_s, rbsb)] {
                self.add_internal(&name, tag, ElementKind::Resistor { ohms }, (node, bulk))?;
            }
            body = [b, below_d, below_s];
        }
        let [b, below_d, below_s] = body;
        if let Some((of_drain, of_source)) = &net.access {
            for (node, access, tag) in [(&mut d, of_drain, "d"), (&mut s, of_source, "s")] {
                let inner = self.internal_node(&name, tag)?;
                let kind = ElementKind::Bsim4Access {
                    access: access.clone(),
                    gate: g,
                    bulk: b,
                };
                self.add_internal(&name, &format!("r{tag}"), kind, (*node, inner))?;
                *node = inner;
            }
        }
        if let Some(m) = self.elements.get_mut(i) {
            m.nodes = (d, s);
            if let ElementKind::Bsim4 { gate, bulk, .. } = &mut m.kind {
                (*gate, *bulk) = (g, b);
            }
        }
        for (tag, diffusion, below, junction) in [
            ("dbd", d, below_d, &net.drain),
            ("dbs", s, below_s, &net.source),
        ] {
            let nodes = if device.channel == crate::mosfet::Channel::N {
                (below, diffusion)
            } else {
                (diffusion, below)
            };
            let kind = ElementKind::Bsim4Junction {
                junction: junction.clone(),
            };
            self.add_internal(&name, tag, kind, nodes)?;
        }
        Ok(())
    }

    /// A new node `<device>:<tag>`.
    fn internal_node(&mut self, device: &str, tag: &str) -> Result<NodeId> {
        if self.node_names.len() >= MAX_NODES || self.elements.len() >= MAX_ELEMENTS {
            return Err(SpiceError::Limit(
                "internal device nodes exceed the circuit size limits".into(),
            ));
        }
        let internal = NodeId(self.node_names.len());
        let node_name = format!("{device}:{tag}");
        self.node_names.push(node_name.clone());
        self.lookup.insert(node_name, internal);
        Ok(internal)
    }

    fn split_off(&mut self, device: &str, outer: NodeId, ohms: f64, tag: &str) -> Result<NodeId> {
        let internal = self.internal_node(device, tag)?;
        self.push(Element {
            name: format!("{device}:r{tag}"),
            kind: ElementKind::Resistor { ohms },
            nodes: (outer, internal),
            ac: None,
            ic: None,
            tc: None,
            noise: None,
        });
        Ok(internal)
    }

    /// The same circuit with every temperature dependence evaluated at the
    /// circuit temperature: resistances from `TC1`/`TC2`, diode saturation
    /// currents from `XTI`/`EG`. The result has its nominal temperature set
    /// to the circuit temperature, so applying it again changes nothing.
    pub fn at_temperature(&self) -> Result<Circuit> {
        let mut c = self.clone();
        let (t, t0) = (self.temp_c, self.tnom_c);
        let dt = t - t0;
        for e in &mut c.elements {
            match &mut e.kind {
                ElementKind::Resistor { ohms } => {
                    if let Some(tc) = e.tc.take() {
                        let r = *ohms * (1.0 + tc.tc1 * dt + tc.tc2 * dt * dt);
                        if !(r.is_finite() && r > 0.0) {
                            return Err(SpiceError::InvalidCircuit(format!(
                                "{}: resistance {r:e} Ω at {t} °C is not positive (check tc1/tc2)",
                                e.name
                            )));
                        }
                        *ohms = r;
                    }
                }
                ElementKind::Diode { model } => {
                    let is = model.saturation_current(t, t0);
                    if !(is.is_finite() && is > 0.0) {
                        return Err(SpiceError::InvalidCircuit(format!(
                            "{}: saturation current {is:e} A at {t} °C is out of range (check XTI/EG)",
                            e.name
                        )));
                    }
                    model.is = is;
                    if let Some(bv) = model.bv
                        && crate::mna::breakdown_knee(model, thermal_voltage(t))
                            .is_some_and(|k| k <= 0.0)
                    {
                        return Err(SpiceError::InvalidCircuit(format!(
                            "{}: breakdown voltage BV={bv} V is too low for IBV={:e} A and IS={is:e} A at {t} °C (the breakdown knee would pass 0 V)",
                            e.name, model.ibv
                        )));
                    }
                    if model.cjo > 0.0 && dt != 0.0 {
                        let (vj, cjo) = model.junction_at(t, t0);
                        if !(vj.is_finite() && vj >= 0.01 && cjo.is_finite() && cjo >= 0.0) {
                            return Err(SpiceError::InvalidCircuit(format!(
                                "{}: junction potential {vj:e} V / capacitance {cjo:e} F at {t} °C is out of range",
                                e.name
                            )));
                        }
                        model.vj = vj;
                        model.cjo = cjo;
                    }
                }
                ElementKind::Bjt { model, .. } => {
                    let hot = model.at_temperature(t, t0);
                    let bad = [hot.is, hot.bf, hot.br, hot.vje, hot.vjc]
                        .iter()
                        .any(|v| !(v.is_finite() && *v > 0.0))
                        || !(hot.cje.is_finite() && hot.cjc.is_finite());
                    if bad || hot.vje < 0.01 || hot.vjc < 0.01 {
                        return Err(SpiceError::InvalidCircuit(format!(
                            "{}: transistor parameters at {t} °C are out of range (check XTI/EG/XTB)",
                            e.name
                        )));
                    }
                    *model = hot;
                }
                ElementKind::Mosfet { model, .. } => {
                    let hot = model.at_temperature(t, t0);
                    if hot.validate().is_err() {
                        return Err(SpiceError::InvalidCircuit(format!(
                            "{}: MOSFET parameters at {t} °C are out of range (PHI, PB or KP)",
                            e.name
                        )));
                    }
                    *model = hot;
                }
                ElementKind::Bsim3 {
                    card,
                    geometry,
                    device,
                    ..
                } => {
                    // Evaluated once: later passes keep it.
                    if device.is_none() {
                        let d = crate::bsim3::Device::new(card, geometry, t, t0)
                            .map_err(|m| SpiceError::InvalidCircuit(format!("{}: {m}", e.name)))?;
                        *device = Some(std::sync::Arc::new(d));
                    }
                }
                ElementKind::Bsim4 {
                    card,
                    geometry,
                    device,
                    ..
                } if device.is_none() => {
                    let d = crate::bsim4::Device::new(card, geometry, t, t0)
                        .map_err(|m| SpiceError::InvalidCircuit(format!("{}: {m}", e.name)))?;
                    *device = Some(std::sync::Arc::new(d));
                }
                _ => {}
            }
        }
        c.tnom_c = t;
        Ok(c)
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

    /// Adds macro-model noise to an element (see [`NoiseDensity`]).
    pub fn set_noise(&mut self, name: &str, noise: NoiseDensity) -> Result<()> {
        let ok = |v: f64, max: f64| v.is_finite() && (0.0..=max).contains(&v);
        if !(ok(noise.white, 1.0) && ok(noise.corner, 1e12)) {
            return Err(SpiceError::InvalidCircuit(format!(
                "{name}: noise density must be in 0..=1 A/√Hz and its corner in 0..=1e12 Hz"
            )));
        }
        let e = self
            .element_mut(name)
            .ok_or_else(|| SpiceError::InvalidCircuit(format!("no element named {name}")))?;
        e.noise = (noise.white > 0.0).then_some(noise);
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
        // Nodes a terminal connects to (sensing inputs do not connect).
        let mut connected = vec![false; self.node_names().len()];
        for e in &self.elements {
            let mut mark = |n: NodeId| {
                if let Some(c) = connected.get_mut(n.0) {
                    *c = true;
                }
            };
            mark(e.nodes.0);
            mark(e.nodes.1);
            if matches!(
                e.kind,
                ElementKind::Bjt { .. }
                    | ElementKind::Mosfet { .. }
                    | ElementKind::Bsim3 { .. }
                    | ElementKind::Bsim4 { .. }
            ) {
                e.kind.extra_nodes().into_iter().for_each(mark);
            }
        }
        for e in &self.elements {
            if let ElementKind::Behavioural { inputs, .. } = &e.kind {
                for q in inputs {
                    let Quantity::Voltage(a, b) = q else { continue };
                    for n in [*a, *b] {
                        if n.0 != 0 && !connected.get(n.0).copied().unwrap_or(false) {
                            return Err(SpiceError::InvalidCircuit(format!(
                                "{}: v({}) reads a net that no part is connected to",
                                e.name,
                                self.node_name(n).unwrap_or("?")
                            )));
                        }
                    }
                }
                for q in inputs {
                    if let Quantity::Current(name) = q
                        && !self.element(name).is_some_and(|c| c.kind.has_branch())
                    {
                        return Err(SpiceError::InvalidCircuit(format!(
                            "{}: i({name}) needs a voltage source, inductor or voltage-output source called {name}",
                            e.name
                        )));
                    }
                }
            }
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
        let i = self.element_index(&name.trim().to_ascii_lowercase())?;
        self.elements.get(i)
    }

    pub fn element_mut(&mut self, name: &str) -> Option<&mut Element> {
        let i = self.element_index(&name.trim().to_ascii_lowercase())?;
        self.elements.get_mut(i)
    }

    /// The element at an index of [`Circuit::elements`].
    pub fn element_at_mut(&mut self, index: usize) -> Option<&mut Element> {
        self.elements.get_mut(index)
    }

    /// Position of the element called `name` (already lower case), in
    /// O(log n) when the name index is complete, otherwise by a scan.
    pub fn element_index(&self, name: &str) -> Option<usize> {
        if self.names.len() == self.elements.len() {
            self.names.get(name).copied()
        } else {
            self.elements.iter().position(|e| e.name == name)
        }
    }

    /// Appends an element and indexes its name.
    fn push(&mut self, e: Element) {
        if self.names.len() == self.elements.len() {
            self.names.insert(e.name.clone(), self.elements.len());
        }
        self.elements.push(e);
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
