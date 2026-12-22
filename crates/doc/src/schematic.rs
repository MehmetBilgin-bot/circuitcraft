//! Schematic: components with pins, explicit pin-to-pin connections and the
//! nets derived from them (exact connectivity, never inferred from drawings).

use crate::{DocError, Result};
use serde::{Deserialize, Serialize};

mod edit;
pub use edit::{CLIP_FORMAT, Fragment};
use std::collections::BTreeMap;

pub const MAX_COMPONENTS: usize = 50_000;
pub const MAX_CONNECTIONS: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Resistor,
    Capacitor,
    Inductor,
    VoltageSource,
    CurrentSource,
    Ground,
    Diode,
    /// Light-emitting diode: a diode with LED default parameters.
    Led,
    /// Zener diode: a diode with reverse breakdown (`bv`, default 5.1 V).
    /// Pin `1` is the anode, as for every diode.
    Zener,
    /// NPN bipolar transistor (Gummel-Poon model). Pins are named after
    /// the terminals: `C` = collector, `B` = base, `E` = emitter.
    Npn,
    /// PNP bipolar transistor, pins as for [`ComponentKind::Npn`].
    Pnp,
    /// n-channel enhancement MOSFET (level 1), bulk tied to the source as
    /// in a discrete device. Pins: `D` = drain, `G` = gate, `S` = source.
    Nmos,
    /// p-channel enhancement MOSFET, pins as for [`ComponentKind::Nmos`].
    Pmos,
    /// n-channel MOSFET with its bulk as a fourth pin (`B`), as in an
    /// integrated circuit where the body is not tied to the source.
    Nmos4,
    /// p-channel MOSFET with a bulk pin, pins as for [`ComponentKind::Nmos4`].
    Pmos4,
    /// Operational amplifier (single-pole-free macro model: a VCVS with
    /// open-loop `gain` from the output to ground). Pins: `1` = non-inverting
    /// input, `2` = inverting input, `3` = output.
    OpAmp,
    /// Voltage-controlled voltage source (SPICE `E`), value = gain (V/V).
    /// Pins `1`/`2` = output +/-, `3`/`4` = control +/-.
    Vcvs,
    /// Voltage-controlled current source (SPICE `G`), value = gm (S).
    /// Pins as for [`ComponentKind::Vcvs`].
    Vccs,
    /// A block that expands a SPICE `.subckt` definition stored in the
    /// schematic ([`Schematic::subcircuits`]); value = the definition's
    /// name, pins = its ports (see [`Schematic::pins_of`]).
    Subcircuit,
    /// Behavioural voltage source (SPICE `B ... V=`): value = an
    /// expression of `v(net)`, `v(net1,net2)`, `i(source)`, `time` and
    /// `temper`; `v(1) - v(2)` equals it.
    BehaviouralVoltage,
    /// Behavioural current source (SPICE `B ... I=`): value as for
    /// [`ComponentKind::BehaviouralVoltage`]; the current flows from pin 1
    /// through the source to pin 2.
    BehaviouralCurrent,
}

impl ComponentKind {
    pub const ALL: [ComponentKind; 21] = [
        Self::Resistor,
        Self::Capacitor,
        Self::Inductor,
        Self::VoltageSource,
        Self::CurrentSource,
        Self::Ground,
        Self::Diode,
        Self::Led,
        Self::Zener,
        Self::Npn,
        Self::Pnp,
        Self::Nmos,
        Self::Pmos,
        Self::Nmos4,
        Self::Pmos4,
        Self::OpAmp,
        Self::Vcvs,
        Self::Vccs,
        Self::Subcircuit,
        Self::BehaviouralVoltage,
        Self::BehaviouralCurrent,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resistor => "resistor",
            Self::Capacitor => "capacitor",
            Self::Inductor => "inductor",
            Self::VoltageSource => "voltage_source",
            Self::CurrentSource => "current_source",
            Self::Ground => "ground",
            Self::Diode => "diode",
            Self::Led => "led",
            Self::Zener => "zener",
            Self::Npn => "npn",
            Self::Pnp => "pnp",
            Self::Nmos => "nmos",
            Self::Pmos => "pmos",
            Self::Nmos4 => "nmos4",
            Self::Pmos4 => "pmos4",
            Self::OpAmp => "opamp",
            Self::Vcvs => "vcvs",
            Self::Vccs => "vccs",
            Self::Subcircuit => "subcircuit",
            Self::BehaviouralVoltage => "behavioural_voltage",
            Self::BehaviouralCurrent => "behavioural_current",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Reference designator prefix.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Resistor => "R",
            Self::Capacitor => "C",
            Self::Inductor => "L",
            Self::VoltageSource => "V",
            Self::CurrentSource => "I",
            Self::Ground => "GND",
            Self::Diode => "D",
            Self::Led => "LED",
            Self::Zener => "D",
            Self::Npn | Self::Pnp => "Q",
            Self::Nmos | Self::Pmos | Self::Nmos4 | Self::Pmos4 => "M",
            Self::OpAmp => "U",
            Self::Vcvs => "E",
            Self::Vccs => "G",
            Self::Subcircuit => "X",
            Self::BehaviouralVoltage | Self::BehaviouralCurrent => "B",
        }
    }

    /// Pin names. For two-terminal parts pin `1` is the positive terminal.
    /// A subcircuit block has the ports of its definition instead (none
    /// here; see [`Schematic::pins_of`]).
    pub fn pins(self) -> &'static [&'static str] {
        match self {
            Self::Subcircuit => &[],
            Self::Ground => &["1"],
            Self::OpAmp => &["1", "2", "3"],
            Self::Npn | Self::Pnp => &["C", "B", "E"],
            Self::Nmos | Self::Pmos => &["D", "G", "S"],
            Self::Nmos4 | Self::Pmos4 => &["D", "G", "S", "B"],
            Self::Vcvs | Self::Vccs => &["1", "2", "3", "4"],
            _ => &["1", "2"],
        }
    }

    pub fn needs_value(self) -> bool {
        matches!(
            self,
            Self::Resistor
                | Self::Capacitor
                | Self::Inductor
                | Self::Vcvs
                | Self::Vccs
                | Self::Subcircuit
                | Self::BehaviouralVoltage
                | Self::BehaviouralCurrent
        )
    }

    /// MOSFET parts, with or without a bulk pin.
    pub fn is_mosfet(self) -> bool {
        matches!(self, Self::Nmos | Self::Pmos | Self::Nmos4 | Self::Pmos4)
    }

    /// p-channel MOSFET parts.
    pub fn is_p_channel(self) -> bool {
        matches!(self, Self::Pmos | Self::Pmos4)
    }

    /// Whether the value is an expression (behavioural sources).
    pub fn has_expression(self) -> bool {
        matches!(self, Self::BehaviouralVoltage | Self::BehaviouralCurrent)
    }

    /// Longest value text this kind accepts.
    pub fn max_value_len(self) -> usize {
        if self.has_expression() {
            MAX_EXPRESSION_LEN
        } else {
            MAX_VALUE_LEN
        }
    }

    pub fn is_source(self) -> bool {
        matches!(self, Self::VoltageSource | Self::CurrentSource)
    }

    /// Numeric parameters this kind accepts in [`Component::params`].
    pub fn param_names(self) -> &'static [&'static str] {
        match self {
            // Saturation current, emission coefficient, the temperature
            // exponent / activation energy of `is`, series resistance,
            // depletion capacitance (cjo, vj, m, fc), transit time and
            // reverse breakdown (bv, ibv; no bv means no breakdown).
            Self::Diode | Self::Led | Self::Zener => &[
                "is", "n", "xti", "eg", "rs", "cjo", "vj", "m", "fc", "tt", "bv", "ibv",
            ],
            // Gummel-Poon parameters with their SPICE names. A `0` Early
            // voltage (vaf, var) or knee current (ikf, ikr) means infinite.
            Self::Npn | Self::Pnp => &[
                "is", "bf", "nf", "vaf", "ikf", "ise", "ne", "br", "nr", "var", "ikr", "isc", "nc",
                "rb", "rc", "re", "cje", "vje", "mje", "cjc", "vjc", "mjc", "fc", "tf", "tr",
                "xtb", "eg", "xti",
            ],
            // The model level (1 or 3), its parameters with their SPICE
            // names (`theta` … `nsub` only act at level 3, `lambda` only at
            // level 1), then the instance geometry (m, m², squares). A `0`
            // `kp` is derived from `u0` and `tox`; a `0` `tox` means no
            // gate-oxide capacitance at level 1 and 100 nm at level 3.
            Self::Nmos | Self::Pmos | Self::Nmos4 | Self::Pmos4 => &[
                "level", "vto", "kp", "lambda", "gamma", "phi", "tox", "cgso", "cgdo", "cgbo",
                "rd", "rs", "rsh", "cbd", "cbs", "is", "pb", "cj", "mj", "fc", "u0", "ld", "theta",
                "eta", "kappa", "vmax", "delta", "nfs", "xj", "nsub", "w", "l", "ad", "as", "nrd",
                "nrs",
            ],
            // Temperature coefficients (1/°C, 1/°C²) around 27 °C.
            Self::Resistor => &["tc1", "tc2"],
            Self::OpAmp => &["gain"],
            Self::VoltageSource | Self::CurrentSource => &["ac_mag", "ac_phase"],
            // Initial voltage (V) / current (A) for a `uic` transient.
            Self::Capacitor | Self::Inductor => &["ic"],
            _ => &[],
        }
    }
}

/// Longest value of most parts (bytes).
pub const MAX_VALUE_LEN: usize = 64;
/// Longest expression of a behavioural source (bytes).
pub const MAX_EXPRESSION_LEN: usize = 1024;

/// Checks the length and characters of a component value.
pub fn check_value_text(kind: ComponentKind, value: Option<&str>) -> Result<()> {
    let Some(v) = value else { return Ok(()) };
    let max = kind.max_value_len();
    if v.len() > max {
        return Err(DocError::Invalid(format!(
            "value longer than {max} characters"
        )));
    }
    if v.chars().any(char::is_control) {
        return Err(DocError::Invalid(
            "value contains control characters".into(),
        ));
    }
    Ok(())
}

/// Source waveform as stored in the document (independent of the simulator).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceWave {
    Dc {
        value: f64,
    },
    Pulse {
        v1: f64,
        v2: f64,
        delay: f64,
        rise: f64,
        fall: f64,
        width: f64,
        period: f64,
    },
    Sine {
        offset: f64,
        amplitude: f64,
        freq: f64,
        delay: f64,
        damping: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub reference: String,
    pub kind: ComponentKind,
    /// Engineering value string such as `4.7k` (passives).
    pub value: Option<String>,
    /// Waveform (sources).
    pub source: Option<SourceWave>,
    /// Placement in schematic grid units.
    pub position: (f32, f32),
    /// Kind-specific numeric parameters (see [`ComponentKind::param_names`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f64>,
    /// Clockwise rotation in degrees: 0, 90, 180 or 270.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: u16,
}

fn is_zero(v: &u16) -> bool {
    *v == 0
}

/// Rotation angles a component may have.
pub const ROTATIONS: [u16; 4] = [0, 90, 180, 270];

/// Rotates a symbol-local point clockwise (screen coordinates, y down).
pub fn rotate_local((x, y): (f32, f32), rotation: u16) -> (f32, f32) {
    match rotation {
        90 => (-y, x),
        180 => (-x, -y),
        270 => (y, -x),
        _ => (x, y),
    }
}

impl Component {
    /// Schematic position of a symbol-local point of this component.
    pub fn place(&self, local: (f32, f32)) -> (f32, f32) {
        let (x, y) = rotate_local(local, self.rotation);
        (self.position.0 + x, self.position.1 + y)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PinRef {
    pub component: String,
    pub pin: String,
}

impl PinRef {
    pub fn parse(s: &str) -> Option<Self> {
        let (c, p) = s.rsplit_once('.')?;
        (!c.is_empty() && !p.is_empty()).then(|| Self {
            component: c.to_owned(),
            pin: p.to_owned(),
        })
    }
}

impl std::fmt::Display for PinRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.component, self.pin)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub a: PinRef,
    pub b: PinRef,
    /// Optional net label applied to the resulting net.
    pub net: Option<String>,
    /// Bend points the wire passes through, in order from `a` to `b`
    /// (grid units). Empty: the editor picks an L-shaped route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corners: Vec<(f32, f32)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Net {
    pub name: String,
    pub pins: Vec<PinRef>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Schematic {
    pub components: BTreeMap<String, Component>,
    pub connections: Vec<Connection>,
    /// SPICE subcircuit definitions used by [`ComponentKind::Subcircuit`]
    /// blocks, by lower-case name. The text is the user's own model
    /// (e.g. pasted from a vendor file) and stays in their document.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub subcircuits: BTreeMap<String, SubcircuitDef>,
}

/// A SPICE model library holding the definition a block expands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubcircuitDef {
    /// Port names of the definition, in order: the block's pins.
    pub pins: Vec<String>,
    /// Parameters of the definition (`.subckt name ports PARAMS: r=1k`),
    /// in order: a block may set them in [`Component::params`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<SubcircuitParam>,
    /// The `.subckt` definition with every `.subckt` and `.model` card it
    /// needs (checked by the engine, which simulates it).
    pub text: String,
}

/// A parameter of a subcircuit definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubcircuitParam {
    /// Lower-case name.
    pub name: String,
    /// Default as written in the model text (an expression such as `1k`
    /// or `tau/r`), for display.
    pub default: String,
}

/// Most parameters of one subcircuit definition.
pub const MAX_SUBCIRCUIT_PARAMS: usize = 256;
/// Longest default expression of a subcircuit parameter (bytes).
pub const MAX_PARAM_DEFAULT: usize = 4096;

/// Most subcircuit definitions in one schematic.
pub const MAX_SUBCIRCUITS: usize = 256;
/// Most pins of one subcircuit block.
pub const MAX_SUBCIRCUIT_PINS: usize = 256;
/// Largest model text of one definition (bytes).
pub const MAX_SUBCIRCUIT_TEXT: usize = 1024 * 1024;

/// A subcircuit name: 1-64 ASCII letters, digits, `_`, `-`, `+`, `#`
/// (stored in lower case).
fn valid_subcircuit_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '#'))
}

/// A pin name: 1-32 ASCII letters, digits, `_`, `-`, `+`, `#` (no `.`,
/// which separates component and pin in "X1.out").
fn valid_pin_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '#'))
}

impl SubcircuitDef {
    /// Checks the limits and names (`name` is the definition's key).
    pub fn check(&self, name: &str) -> Result<()> {
        if !valid_subcircuit_name(name) || name.to_ascii_lowercase() != name {
            return Err(DocError::Invalid(format!(
                "subcircuit name {name:?} must be 1-64 lower-case ASCII letters, digits, _ - + #"
            )));
        }
        if self.pins.is_empty() || self.pins.len() > MAX_SUBCIRCUIT_PINS {
            return Err(DocError::Invalid(format!(
                "subcircuit {name} must have 1 to {MAX_SUBCIRCUIT_PINS} pins"
            )));
        }
        for (i, pin) in self.pins.iter().enumerate() {
            if !valid_pin_name(pin) {
                return Err(DocError::Invalid(format!(
                    "subcircuit {name}: pin {pin:?} must be 1-32 ASCII letters, digits, _ - + # (no dots)"
                )));
            }
            if self
                .pins
                .iter()
                .take(i)
                .any(|q| q.eq_ignore_ascii_case(pin))
            {
                return Err(DocError::Invalid(format!(
                    "subcircuit {name}: pin {pin} is listed twice"
                )));
            }
        }
        if self.text.len() > MAX_SUBCIRCUIT_TEXT {
            return Err(DocError::Limit(format!(
                "subcircuit {name}: model text longer than {MAX_SUBCIRCUIT_TEXT} bytes"
            )));
        }
        if self.params.len() > MAX_SUBCIRCUIT_PARAMS {
            return Err(DocError::Limit(format!(
                "subcircuit {name}: more than {MAX_SUBCIRCUIT_PARAMS} parameters"
            )));
        }
        for (i, p) in self.params.iter().enumerate() {
            let ok = valid_ident(&p.name)
                && p.name.to_ascii_lowercase() == p.name
                && !p.name.starts_with(|c: char| c.is_ascii_digit());
            if !ok {
                return Err(DocError::Invalid(format!(
                    "subcircuit {name}: parameter name {:?} must be 1-32 lower-case ASCII letters, digits, _",
                    p.name
                )));
            }
            if p.default.len() > MAX_PARAM_DEFAULT {
                return Err(DocError::Limit(format!(
                    "subcircuit {name}: default of {} longer than {MAX_PARAM_DEFAULT} bytes",
                    p.name
                )));
            }
            if self.params.iter().take(i).any(|q| q.name == p.name) {
                return Err(DocError::Invalid(format!(
                    "subcircuit {name}: parameter {} is listed twice",
                    p.name
                )));
            }
        }
        Ok(())
    }

    /// Whether the definition has a parameter called `name`.
    pub fn has_param(&self, name: &str) -> bool {
        self.params.iter().any(|p| p.name == name)
    }
}

/// Largest absolute schematic coordinate accepted (grid units).
pub const MAX_COORD: f32 = 10_000.0;

fn check_coord((x, y): (f32, f32)) -> Result<()> {
    if x.is_finite() && y.is_finite() && x.abs() <= MAX_COORD && y.abs() <= MAX_COORD {
        Ok(())
    } else {
        Err(DocError::Invalid(format!(
            "position ({x}, {y}) must be finite and within ±{MAX_COORD}"
        )))
    }
}

/// Most bend points one wire may have.
pub const MAX_CORNERS: usize = 64;

fn check_corners(corners: &[(f32, f32)]) -> Result<()> {
    if corners.len() > MAX_CORNERS {
        return Err(DocError::Limit(format!(
            "a wire with more than {MAX_CORNERS} corners"
        )));
    }
    corners.iter().try_for_each(|&p| check_coord(p))
}

fn valid_ident(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Schematic {
    /// Adds a component, auto-assigning a reference designator if `reference`
    /// is `None`. Returns the reference used.
    pub fn add_component(
        &mut self,
        kind: ComponentKind,
        reference: Option<&str>,
        value: Option<String>,
        source: Option<SourceWave>,
    ) -> Result<String> {
        if self.components.len() >= MAX_COMPONENTS {
            return Err(DocError::Limit(format!(
                "more than {MAX_COMPONENTS} components"
            )));
        }
        let reference = match reference {
            Some(r) => {
                if !valid_ident(r) {
                    return Err(DocError::Invalid(format!(
                        "reference {r:?} must be 1-32 ASCII letters/digits/_"
                    )));
                }
                if self.components.keys().any(|k| k.eq_ignore_ascii_case(r)) {
                    return Err(DocError::Invalid(format!("reference {r} already exists")));
                }
                r.to_owned()
            }
            None => self.next_reference(kind),
        };
        if kind.needs_value() && value.as_deref().is_none_or(|v| v.trim().is_empty()) {
            return Err(DocError::Invalid(format!(
                "{} needs a value",
                kind.as_str()
            )));
        }
        check_value_text(kind, value.as_deref())?;
        let value = match (kind, value) {
            (ComponentKind::Subcircuit, Some(v)) => Some(self.definition_name(&v)?),
            (_, v) => v,
        };
        let n = self.components.len() as f32;
        let position = ((n % 8.0) * 8.0, (n / 8.0).floor() * 10.0);
        self.components.insert(
            reference.clone(),
            Component {
                reference: reference.clone(),
                kind,
                value,
                source,
                position,
                params: BTreeMap::new(),
                rotation: 0,
            },
        );
        Ok(reference)
    }

    /// Sets (or with `None`, removes) a numeric parameter of a component.
    pub fn set_param(&mut self, reference: &str, name: &str, value: Option<f64>) -> Result<()> {
        let accepted: Vec<String> = self
            .components
            .get(reference)
            .map(|c| {
                self.param_names_of(c)
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        let c = self
            .components
            .get_mut(reference)
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        if !accepted.iter().any(|a| a == name) {
            let what = match (c.kind, &c.value) {
                (ComponentKind::Subcircuit, Some(v)) => format!("subcircuit {v}"),
                _ => c.kind.as_str().to_owned(),
            };
            return Err(DocError::Invalid(if accepted.is_empty() {
                format!("{what} takes no parameters (given {name:?})")
            } else {
                format!(
                    "{what} does not take parameter {name:?} (accepted: {})",
                    accepted.join(", ")
                )
            }));
        }
        match value {
            Some(v) if v.is_finite() => {
                c.params.insert(name.to_owned(), v);
            }
            Some(v) => {
                return Err(DocError::Invalid(format!(
                    "parameter {name} must be finite, got {v}"
                )));
            }
            None => {
                c.params.remove(name);
            }
        }
        Ok(())
    }

    fn next_reference(&self, kind: ComponentKind) -> String {
        let prefix = kind.prefix();
        (1..)
            .map(|i| format!("{prefix}{i}"))
            .find(|r| !self.components.contains_key(r))
            .unwrap_or_else(|| prefix.to_owned())
    }

    pub fn remove_component(&mut self, reference: &str) -> Result<Component> {
        let c = self
            .components
            .remove(reference)
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        self.connections
            .retain(|k| k.a.component != reference && k.b.component != reference);
        Ok(c)
    }

    /// Moves a component to `position` (schematic grid units). Coordinates
    /// must be finite and within ±[`MAX_COORD`].
    pub fn move_component(&mut self, reference: &str, position: (f32, f32)) -> Result<()> {
        check_coord(position)?;
        let c = self
            .components
            .get_mut(reference)
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        c.position = position;
        Ok(())
    }

    /// Sets a component's rotation (0, 90, 180 or 270 degrees clockwise).
    pub fn rotate_component(&mut self, reference: &str, rotation: u16) -> Result<()> {
        if !ROTATIONS.contains(&rotation) {
            return Err(DocError::Invalid(format!(
                "rotation {rotation} must be 0, 90, 180 or 270"
            )));
        }
        let c = self
            .components
            .get_mut(reference)
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        c.rotation = rotation;
        Ok(())
    }

    /// Removes every connection between pins `a` and `b` (either order).
    /// Returns how many were removed; zero is an error.
    pub fn disconnect(&mut self, a: &PinRef, b: &PinRef) -> Result<usize> {
        let before = self.connections.len();
        self.connections
            .retain(|k| !((k.a == *a && k.b == *b) || (k.a == *b && k.b == *a)));
        let removed = before - self.connections.len();
        if removed == 0 {
            return Err(DocError::NotFound(format!("connection {a} - {b}")));
        }
        Ok(removed)
    }

    /// Names the net of the wire between `a` and `b` (`None` gives it back
    /// an automatic name). The net's other wires lose their labels, so the
    /// net is called exactly this. Returns the net's name.
    pub fn label_wire(&mut self, a: &PinRef, b: &PinRef, net: Option<String>) -> Result<String> {
        if let Some(n) = &net
            && (!valid_ident(n) || n == "0" || n.eq_ignore_ascii_case("gnd"))
        {
            return Err(DocError::Invalid(format!(
                "net label {n:?} must be 1-32 ASCII letters/digits/_ (and not 0 or gnd)"
            )));
        }
        let wire = |k: &Connection| (k.a == *a && k.b == *b) || (k.a == *b && k.b == *a);
        if !self.connections.iter().any(wire) {
            return Err(DocError::NotFound(format!("connection {a} - {b}")));
        }
        let nets = self.nets();
        let members: Vec<PinRef> = nets
            .iter()
            .find(|n| n.pins.contains(a))
            .map(|n| {
                if n.name == "0" {
                    Err(DocError::Invalid(
                        "the ground net is always called 0".into(),
                    ))
                } else {
                    Ok(n.pins.clone())
                }
            })
            .transpose()?
            .unwrap_or_default();
        if let Some(n) = &net
            && nets
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(n) && !o.pins.contains(a))
        {
            return Err(DocError::Invalid(format!(
                "net name {n} is already used by another net"
            )));
        }
        let mut named = false;
        for k in &mut self.connections {
            if members.contains(&k.a) {
                k.net = None;
            }
            if !named && ((k.a == *a && k.b == *b) || (k.a == *b && k.b == *a)) {
                k.net.clone_from(&net);
                named = true;
            }
        }
        Ok(self
            .nets()
            .into_iter()
            .find(|n| n.pins.contains(a))
            .map(|n| n.name)
            .unwrap_or_default())
    }

    fn check_pin(&self, p: &PinRef) -> Result<()> {
        let c = self
            .components
            .get(&p.component)
            .ok_or_else(|| DocError::NotFound(format!("component {}", p.component)))?;
        let pins = self.pins_of(c);
        if !pins.contains(&p.pin.as_str()) {
            return Err(DocError::Invalid(format!(
                "{} has no pin {:?} (pins: {})",
                p.component,
                p.pin,
                pins.join(", ")
            )));
        }
        Ok(())
    }

    /// Pin names of a component: its kind's pins, or for a subcircuit
    /// block the ports of its definition.
    pub fn pins_of<'a>(&'a self, c: &'a Component) -> Vec<&'a str> {
        if c.kind == ComponentKind::Subcircuit {
            c.value
                .as_ref()
                .and_then(|v| self.subcircuits.get(v))
                .map(|d| d.pins.iter().map(String::as_str).collect())
                .unwrap_or_default()
        } else {
            c.kind.pins().to_vec()
        }
    }

    /// The stored (lower-case) name of definition `name`, which must exist.
    fn definition_name(&self, name: &str) -> Result<String> {
        let key = name.trim().to_ascii_lowercase();
        if self.subcircuits.contains_key(&key) {
            Ok(key)
        } else {
            Err(DocError::NotFound(format!(
                "subcircuit definition {:?} (define it first)",
                name.chars().take(64).collect::<String>()
            )))
        }
    }

    /// Adds or replaces definition `name` (lower case). A definition that
    /// blocks use may only be replaced by one with the same pins.
    /// Returns whether an older definition was replaced.
    pub fn define_subcircuit(&mut self, name: &str, def: SubcircuitDef) -> Result<bool> {
        let name = name.trim().to_ascii_lowercase();
        def.check(&name)?;
        let replaced = match self.subcircuits.get(&name) {
            Some(old) => {
                let users = self.subcircuit_users(&name);
                if !users.is_empty() && old.pins != def.pins {
                    return Err(DocError::Invalid(format!(
                        "subcircuit {name} is used by {} with pins {}; the new definition has pins {}",
                        users.join(", "),
                        old.pins.join(" "),
                        def.pins.join(" ")
                    )));
                }
                for u in &users {
                    let Some(c) = self.components.get(u) else {
                        continue;
                    };
                    if let Some(p) = c.params.keys().find(|p| !def.has_param(p)) {
                        return Err(DocError::Invalid(format!(
                            "{u} sets parameter {p}, which the new definition of {name} does not have"
                        )));
                    }
                }
                true
            }
            None => {
                if self.subcircuits.len() >= MAX_SUBCIRCUITS {
                    return Err(DocError::Limit(format!(
                        "more than {MAX_SUBCIRCUITS} subcircuit definitions"
                    )));
                }
                false
            }
        };
        self.subcircuits.insert(name, def);
        Ok(replaced)
    }

    /// Removes an unused definition.
    pub fn remove_subcircuit(&mut self, name: &str) -> Result<SubcircuitDef> {
        let name = self.definition_name(name)?;
        let users = self.subcircuit_users(&name);
        if !users.is_empty() {
            return Err(DocError::Invalid(format!(
                "subcircuit {name} is still used by {}",
                users.join(", ")
            )));
        }
        self.subcircuits
            .remove(&name)
            .ok_or_else(|| DocError::NotFound(format!("subcircuit definition {name}")))
    }

    /// References of the blocks that use definition `name`.
    pub fn subcircuit_users(&self, name: &str) -> Vec<String> {
        self.components
            .values()
            .filter(|c| c.kind == ComponentKind::Subcircuit && c.value.as_deref() == Some(name))
            .map(|c| c.reference.clone())
            .collect()
    }

    pub fn connect(&mut self, a: PinRef, b: PinRef, net: Option<String>) -> Result<()> {
        self.check_pin(&a)?;
        self.check_pin(&b)?;
        if a == b {
            return Err(DocError::Invalid(format!("cannot connect {a} to itself")));
        }
        if let Some(n) = &net
            && !valid_ident(n)
        {
            return Err(DocError::Invalid(format!(
                "net label {n:?} must be 1-32 ASCII letters/digits/_"
            )));
        }
        if self.connections.len() >= MAX_CONNECTIONS {
            return Err(DocError::Limit(format!(
                "more than {MAX_CONNECTIONS} connections"
            )));
        }
        self.connections.push(Connection {
            a,
            b,
            net,
            corners: Vec::new(),
        });
        Ok(())
    }

    /// Re-checks invariants after deserialisation.
    pub fn validate(&self) -> Result<()> {
        if self.subcircuits.len() > MAX_SUBCIRCUITS {
            return Err(DocError::Limit(format!(
                "more than {MAX_SUBCIRCUITS} subcircuit definitions"
            )));
        }
        for (name, def) in &self.subcircuits {
            def.check(name)?;
        }
        for (k, c) in &self.components {
            if c.kind == ComponentKind::Subcircuit
                && !c
                    .value
                    .as_ref()
                    .is_some_and(|v| self.subcircuits.contains_key(v))
            {
                return Err(DocError::Invalid(format!(
                    "{k}: subcircuit block without a stored definition"
                )));
            }
            if *k != c.reference || !valid_ident(k) {
                return Err(DocError::Invalid(format!(
                    "component key {k:?} mismatches reference"
                )));
            }
            check_coord(c.position)?;
            check_value_text(c.kind, c.value.as_deref())
                .map_err(|e| DocError::Invalid(format!("{k}: {e}")))?;
            if !ROTATIONS.contains(&c.rotation) {
                return Err(DocError::Invalid(format!(
                    "{k}: rotation {} must be 0, 90, 180 or 270",
                    c.rotation
                )));
            }
            let accepted = self.param_names_of(c);
            for (name, v) in &c.params {
                if !accepted.contains(&name.as_str()) || !v.is_finite() {
                    return Err(DocError::Invalid(format!(
                        "{k}: invalid parameter {name}={v}"
                    )));
                }
            }
        }
        for c in &self.connections {
            self.check_pin(&c.a)?;
            self.check_pin(&c.b)?;
            check_corners(&c.corners)?;
        }
        Ok(())
    }

    /// Parameter names a component accepts: its kind's, or for a
    /// subcircuit block its definition's.
    pub fn param_names_of<'s>(&'s self, c: &Component) -> Vec<&'s str> {
        if c.kind == ComponentKind::Subcircuit {
            c.value
                .as_ref()
                .and_then(|v| self.subcircuits.get(v))
                .map(|d| d.params.iter().map(|p| p.name.as_str()).collect())
                .unwrap_or_default()
        } else {
            c.kind.param_names().to_vec()
        }
    }

    /// All pins in deterministic order.
    pub fn all_pins(&self) -> Vec<PinRef> {
        self.components
            .values()
            .flat_map(|c| {
                self.pins_of(c).into_iter().map(|p| PinRef {
                    component: c.reference.clone(),
                    pin: p.to_owned(),
                })
            })
            .collect()
    }

    /// Derives nets with union-find. Ground pins form net `0`; labelled nets
    /// take their label; others are named `N<k>` in deterministic order.
    /// Pins that touch no connection (and are not ground) are omitted.
    pub fn nets(&self) -> Vec<Net> {
        let pins = self.all_pins();
        let index: BTreeMap<&PinRef, usize> =
            pins.iter().enumerate().map(|(i, p)| (p, i)).collect();
        let mut parent: Vec<usize> = (0..pins.len()).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while let Some(&p) = parent.get(x) {
                if p == x {
                    break;
                }
                let gp = parent.get(p).copied().unwrap_or(p);
                if let Some(slot) = parent.get_mut(x) {
                    *slot = gp;
                }
                x = p;
            }
            x
        }
        let mut connected = vec![false; pins.len()];
        for c in &self.connections {
            let (Some(&a), Some(&b)) = (index.get(&c.a), index.get(&c.b)) else {
                continue;
            };
            for i in [a, b] {
                if let Some(s) = connected.get_mut(i) {
                    *s = true;
                }
            }
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if let Some(slot) = parent.get_mut(ra.max(rb)) {
                *slot = ra.min(rb);
            }
        }
        // Union all ground pins together.
        let grounds: Vec<usize> = pins
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                self.components
                    .get(&p.component)
                    .is_some_and(|c| c.kind == ComponentKind::Ground)
            })
            .map(|(i, _)| i)
            .collect();
        if let Some((&first, rest)) = grounds.split_first() {
            for &g in rest {
                let (ra, rb) = (find(&mut parent, first), find(&mut parent, g));
                if let Some(slot) = parent.get_mut(ra.max(rb)) {
                    *slot = ra.min(rb);
                }
            }
            for &g in &grounds {
                if let Some(s) = connected.get_mut(g) {
                    *s = true;
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..pins.len() {
            if connected.get(i).copied().unwrap_or(false) {
                let r = find(&mut parent, i);
                groups.entry(r).or_default().push(i);
            }
        }
        let mut labels: BTreeMap<usize, String> = BTreeMap::new();
        for c in &self.connections {
            if let (Some(n), Some(&a)) = (&c.net, index.get(&c.a)) {
                labels
                    .entry(find(&mut parent, a))
                    .or_insert_with(|| n.clone());
            }
        }
        let ground_root = grounds.first().map(|&g| find(&mut parent, g));
        let mut auto = 0;
        groups
            .into_iter()
            .map(|(root, members)| {
                let name = if Some(root) == ground_root {
                    "0".to_owned()
                } else if let Some(l) = labels.get(&root) {
                    l.clone()
                } else {
                    auto += 1;
                    format!("N{auto}")
                };
                Net {
                    name,
                    pins: members
                        .into_iter()
                        .filter_map(|i| pins.get(i).cloned())
                        .collect(),
                }
            })
            .collect()
    }

    /// Pins of non-ground components that belong to no net.
    pub fn unconnected_pins(&self) -> Vec<PinRef> {
        let nets = self.nets();
        self.all_pins()
            .into_iter()
            .filter(|p| !nets.iter().any(|n| n.pins.contains(p)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(s: &str) -> PinRef {
        PinRef::parse(s).unwrap()
    }

    #[test]
    fn subcircuit_blocks_take_their_pins_from_the_definition() {
        let mut s = Schematic::default();
        let def = |pins: &[&str]| SubcircuitDef {
            params: Vec::new(),
            pins: pins.iter().map(|p| (*p).to_owned()).collect(),
            text: ".subckt amp inp inn out\n.ends".into(),
        };
        // Blocks need a stored definition.
        assert!(
            s.add_component(ComponentKind::Subcircuit, None, Some("amp".into()), None)
                .is_err()
        );
        assert!(
            !s.define_subcircuit("Amp", def(&["inp", "inn", "out"]))
                .unwrap()
        );
        let x = s
            .add_component(ComponentKind::Subcircuit, None, Some("AMP".into()), None)
            .unwrap();
        assert_eq!(x, "X1");
        assert_eq!(s.components["X1"].value.as_deref(), Some("amp"));
        assert_eq!(s.pins_of(&s.components["X1"]), ["inp", "inn", "out"]);
        let r = s
            .add_component(ComponentKind::Resistor, None, Some("1k".into()), None)
            .unwrap();
        s.connect(pr(&format!("{r}.1")), pr("X1.out"), None)
            .unwrap();
        assert!(s.connect(pr(&format!("{r}.2")), pr("X1.3"), None).is_err());
        assert_eq!(s.all_pins().len(), 5);
        s.validate().unwrap();
        // In use: same pins may replace it, other pins may not; no removal.
        assert!(
            s.define_subcircuit("amp", def(&["inp", "inn", "out"]))
                .unwrap()
        );
        assert!(s.define_subcircuit("amp", def(&["a", "b"])).is_err());
        assert!(s.remove_subcircuit("amp").is_err());
        for (name, pins) in [
            ("bad name", vec!["a"]),
            ("", vec!["a"]),
            ("ok", vec![]),
            ("ok", vec!["a.b"]),
            ("ok", vec!["a", "A"]),
        ] {
            assert!(
                s.define_subcircuit(name, def(&pins)).is_err(),
                "{name} {pins:?}"
            );
        }
        let mut huge = def(&["a"]);
        huge.text = "*".repeat(MAX_SUBCIRCUIT_TEXT + 1);
        assert!(s.define_subcircuit("big", huge).is_err());
        // Blocks take the parameters of their definition.
        let with = |names: &[&str]| SubcircuitDef {
            params: names
                .iter()
                .map(|n| SubcircuitParam {
                    name: (*n).into(),
                    default: "1k".into(),
                })
                .collect(),
            ..def(&["inp", "inn", "out"])
        };
        s.define_subcircuit("amp", with(&["gbw", "rout"])).unwrap();
        assert_eq!(s.param_names_of(&s.components["X1"]), ["gbw", "rout"]);
        s.set_param("X1", "gbw", Some(2e6)).unwrap();
        let e = s.set_param("X1", "is", Some(1.0)).unwrap_err().to_string();
        assert!(e.contains("subcircuit amp does not take parameter"), "{e}");
        assert!(s.set_param("X1", "rout", Some(f64::NAN)).is_err());
        s.validate().unwrap();
        // A new model text must keep the parameters blocks set.
        let e = s
            .define_subcircuit("amp", with(&["rout"]))
            .unwrap_err()
            .to_string();
        assert!(e.contains("X1 sets parameter gbw"), "{e}");
        for bad in [&["Gbw"][..], &["1a"], &["a", "a"], &["a-b"]] {
            assert!(s.define_subcircuit("amp", with(bad)).is_err(), "{bad:?}");
        }
        let mut long = with(&["gbw"]);
        if let Some(p) = long.params.first_mut() {
            p.default = "1".repeat(MAX_PARAM_DEFAULT + 1);
        }
        assert!(s.define_subcircuit("amp", long).is_err());
        s.set_param("X1", "gbw", None).unwrap();
        s.define_subcircuit("amp", def(&["inp", "inn", "out"]))
            .unwrap();
        assert!(s.param_names_of(&s.components["X1"]).is_empty());
        s.remove_component("X1").unwrap();
        s.remove_subcircuit("amp").unwrap();
        assert!(s.subcircuits.is_empty());
        // A loaded document must not hold a block without its definition.
        let mut broken = Schematic::default();
        broken.define_subcircuit("amp", def(&["a"])).unwrap();
        broken
            .add_component(ComponentKind::Subcircuit, None, Some("amp".into()), None)
            .unwrap();
        broken.subcircuits.clear();
        assert!(broken.validate().is_err());
    }

    #[test]
    fn derives_nets() {
        let mut s = Schematic::default();
        s.add_component(
            ComponentKind::VoltageSource,
            None,
            None,
            Some(SourceWave::Dc { value: 5.0 }),
        )
        .unwrap();
        s.add_component(ComponentKind::Resistor, None, Some("1k".into()), None)
            .unwrap();
        s.add_component(ComponentKind::Ground, None, None, None)
            .unwrap();
        s.add_component(ComponentKind::Ground, None, None, None)
            .unwrap();
        s.connect(pr("V1.1"), pr("R1.1"), Some("vin".into()))
            .unwrap();
        s.connect(pr("R1.2"), pr("GND1.1"), None).unwrap();
        s.connect(pr("V1.2"), pr("GND2.1"), None).unwrap();
        let nets = s.nets();
        assert_eq!(nets.len(), 2);
        assert!(nets.iter().any(|n| n.name == "0" && n.pins.len() == 4));
        assert!(nets.iter().any(|n| n.name == "vin" && n.pins.len() == 2));
        assert!(s.unconnected_pins().is_empty());
    }

    #[test]
    fn rejects_bad_edits() {
        let mut s = Schematic::default();
        assert!(
            s.add_component(ComponentKind::Resistor, None, None, None)
                .is_err()
        );
        s.add_component(ComponentKind::Resistor, Some("R1"), Some("1k".into()), None)
            .unwrap();
        assert!(
            s.add_component(ComponentKind::Resistor, Some("r1"), Some("1k".into()), None)
                .is_err()
        );
        assert!(
            s.add_component(
                ComponentKind::Resistor,
                Some("bad name"),
                Some("1k".into()),
                None
            )
            .is_err()
        );
        assert!(s.connect(pr("R1.1"), pr("R1.3"), None).is_err());
        assert!(s.connect(pr("R1.1"), pr("X9.1"), None).is_err());
        assert!(PinRef::parse("nodot").is_none());
        assert!(s.remove_component("R9").is_err());
    }
}
