//! Schematic: components with pins, explicit pin-to-pin connections and the
//! nets derived from them (exact connectivity, never inferred from drawings).

use crate::{DocError, Result};
use serde::{Deserialize, Serialize};

mod bus;
mod edit;
mod level;
mod own;
mod sheets;
pub use bus::{
    BusSlip, MAX_BUS_NAME_LEN, MAX_BUS_WIDTH, bus_lines, bus_width, check_bus_name, is_bus_name,
    line_pairs,
};
pub use edit::{CLIP_FORMAT, Fragment};
pub use level::{Level, LevelPin};
pub use own::{OwnEntry, OwnFootprint, OwnMap, OwnValues};
pub use sheets::{MAX_PATH_LEN, MAX_SHEET_DEPTH, MAX_SHEET_INSTANCES, MAX_SHEETS, Sheet, SheetPin};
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
    /// Power port: a one-pin supply symbol whose value names its net
    /// (`VCC`, `+5V`, `-12V`). Every power port and net label with the
    /// same name is on that net, and `GND` or `0` is the ground net. It
    /// is a name only and supplies no voltage: a source must drive it.
    PowerPort,
    /// Net label: a one-pin flag whose value names the net it is wired
    /// to. Labels and power ports with the same name are connected
    /// without a wire.
    NetLabel,
    /// Single-pole single-throw switch, operated by hand: `closed` (0 or
    /// 1) sets its state; `ron` / `roff` its contact and open resistance.
    Switch,
    /// Single-pole double-throw (changeover) switch: `position` 1 joins
    /// `COM` to pin `1`, position 2 to pin `2`.
    SwitchSpdt,
    /// Momentary push button, normally open: closed while `pressed` is 1.
    PushButton,
    /// Voltage-controlled switch (SPICE `S`): pins `1`/`2` switch, `3`/`4`
    /// are the control +/-; on above `vt + vh`, off below `vt - vh`.
    Vswitch,
    /// Electromechanical relay with a changeover contact: coil `A1`/`A2`,
    /// contact `COM` joined to `NO` while energised, to `NC` otherwise.
    /// Value = nominal coil voltage.
    Relay,
    /// Fuse: value = rated current. It opens for good once the current's
    /// heat exceeds its melting integral (see the engine's fuse model).
    Fuse,
    /// Incandescent lamp: value = rating, e.g. `12V 5W`. Its filament
    /// resistance rises from cold to hot with a thermal time constant.
    Lamp,
    /// Permanent-magnet DC motor: armature resistance and inductance,
    /// back-EMF and torque constant, rotor inertia, friction and load.
    DcMotor,
    /// Arduino Uno board with an ATmega328P that runs
    /// [`Component::program`]. Pins as printed on the board; the board is
    /// powered over USB, so `5V` and `3V3` supply the circuit.
    ArduinoUno,
    /// "Blue Pill" board with an STM32F103C8 that runs
    /// [`Component::program`]. Pins of its two 20-pin headers under the
    /// chip's names (the board prints `A0` for `PA0`); powered over USB
    /// like the Uno, but its pins work at 3.3 V.
    BluePill,
    /// Operational amplifier with supply pins and the limits of a real
    /// one: gain-bandwidth, slew rate, output swing and current, offset,
    /// bias currents and noise. Pins `1` = non-inverting input, `2` =
    /// inverting input, `3` = output, `V+` / `V-` = supplies. The value
    /// may name a type the engine knows (`LM358`), which sets the defaults.
    OpAmpReal,
    /// A block that opens as its own schematic sheet: value = the name of
    /// a sheet in [`Schematic::sheets`], pins = that sheet's ports.
    Sheet,
    /// Port of a sheet: names the net it is wired to and brings it out as
    /// a pin of every block of that sheet. Turned by 180° (its tip to the
    /// left) the pin is on the block's right side, else on its left. On
    /// the top sheet it is an ordinary net label. A bus name as its value
    /// (`D[0..7]`) brings out all lines of the bus as one pin.
    SheetPort,
    /// Bus: several nets drawn as one thick line through
    /// [`Component::path`]. The value lists the nets (`D[0..7]`,
    /// `SCK,MOSI`, see [`check_bus_name`]). Its ends are pins `1` and `2`,
    /// which wire all the lines at once to another bus or a sheet block.
    Bus,
    /// Bus entry: the short slanted stroke that joins a wire (pin `1`) to
    /// one line of a bus; the value is the line's net name (`D3`).
    BusEntry,
}

impl ComponentKind {
    pub const ALL: [ComponentKind; 38] = [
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
        Self::PowerPort,
        Self::NetLabel,
        Self::Switch,
        Self::SwitchSpdt,
        Self::PushButton,
        Self::Vswitch,
        Self::Relay,
        Self::Fuse,
        Self::Lamp,
        Self::DcMotor,
        Self::ArduinoUno,
        Self::BluePill,
        Self::OpAmpReal,
        Self::Sheet,
        Self::SheetPort,
        Self::Bus,
        Self::BusEntry,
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
            Self::PowerPort => "power_port",
            Self::NetLabel => "net_label",
            Self::Switch => "switch",
            Self::SwitchSpdt => "switch_spdt",
            Self::PushButton => "push_button",
            Self::Vswitch => "vswitch",
            Self::Relay => "relay",
            Self::Fuse => "fuse",
            Self::Lamp => "lamp",
            Self::DcMotor => "dc_motor",
            Self::ArduinoUno => "arduino_uno",
            Self::BluePill => "blue_pill",
            Self::OpAmpReal => "opamp_real",
            Self::Sheet => "sheet",
            Self::SheetPort => "sheet_port",
            Self::Bus => "bus",
            Self::BusEntry => "bus_entry",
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
            Self::OpAmp | Self::OpAmpReal | Self::ArduinoUno | Self::BluePill => "U",
            Self::Vcvs => "E",
            Self::Vccs => "G",
            Self::Subcircuit => "X",
            Self::BehaviouralVoltage | Self::BehaviouralCurrent => "B",
            Self::PowerPort => "PWR",
            Self::NetLabel => "LBL",
            Self::Sheet => "SH",
            Self::SheetPort => "PORT",
            Self::Bus => "BUS",
            Self::BusEntry => "BE",
            Self::Switch | Self::SwitchSpdt | Self::PushButton | Self::Vswitch => "S",
            Self::Relay => "K",
            Self::Fuse => "F",
            Self::Lamp => "LA",
            Self::DcMotor => "M",
        }
    }

    /// Pin names. For two-terminal parts pin `1` is the positive terminal.
    /// A subcircuit or sheet block has the ports of its definition instead
    /// (none here; see [`Schematic::pins_of`]).
    pub fn pins(self) -> &'static [&'static str] {
        match self {
            Self::Subcircuit | Self::Sheet => &[],
            Self::Ground | Self::PowerPort | Self::NetLabel | Self::SheetPort | Self::BusEntry => {
                &["1"]
            }
            Self::OpAmp => &["1", "2", "3"],
            Self::OpAmpReal => &["1", "2", "3", "V+", "V-"],
            Self::Npn | Self::Pnp => &["C", "B", "E"],
            Self::Nmos | Self::Pmos => &["D", "G", "S"],
            Self::Nmos4 | Self::Pmos4 => &["D", "G", "S", "B"],
            Self::Vcvs | Self::Vccs | Self::Vswitch => &["1", "2", "3", "4"],
            Self::SwitchSpdt => &["COM", "1", "2"],
            Self::Relay => &["A1", "A2", "COM", "NO", "NC"],
            Self::ArduinoUno => &UNO_PINS,
            Self::BluePill => &BLUE_PILL_PINS,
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
                | Self::PowerPort
                | Self::NetLabel
                | Self::Sheet
                | Self::SheetPort
                | Self::Bus
                | Self::BusEntry
                | Self::Relay
                | Self::Fuse
                | Self::Lamp
        )
    }

    /// Pins that may stay unconnected: an unused throw of a changeover
    /// switch or relay contact (its contact is then left out), every
    /// pin of a microcontroller board but its ground.
    pub fn optional_pins(self) -> &'static [&'static str] {
        match self {
            Self::SwitchSpdt => &["COM", "1", "2"],
            Self::Relay => &["COM", "NO", "NC"],
            Self::ArduinoUno | Self::BluePill => {
                self.pins().split_first().map_or(&[], |(_, rest)| rest)
            }
            _ => &[],
        }
    }

    /// Parts drawn as a box with pins on its sides: blocks and boards.
    pub fn is_box(self) -> bool {
        matches!(self, Self::Subcircuit | Self::Sheet) || self.takes_program()
    }

    /// Microcontroller boards, which run a [`Component::program`].
    pub fn takes_program(self) -> bool {
        matches!(self, Self::ArduinoUno | Self::BluePill)
    }

    /// Symbols that only name nets (ground, power ports, net labels, sheet
    /// ports, buses and their entries): no circuit element, no current, not
    /// a part of the bill of materials.
    pub fn is_net_symbol(self) -> bool {
        matches!(self, Self::Ground | Self::Bus) || self.names_net()
    }

    /// Kinds whose value names a type (`LM358`) and is not a number.
    pub fn names_type(self) -> bool {
        self == Self::OpAmpReal
    }

    /// Symbols whose value is a net name (power ports, net labels, bus
    /// entries, sheet ports; the last may also have a bus name).
    pub fn names_net(self) -> bool {
        matches!(
            self,
            Self::PowerPort | Self::NetLabel | Self::SheetPort | Self::BusEntry
        )
    }

    /// Symbols drawn with their value alone, without a reference beside it.
    pub fn shows_only_name(self) -> bool {
        self == Self::Bus || self.names_net()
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
        } else if matches!(self, Self::Bus | Self::SheetPort) {
            MAX_BUS_NAME_LEN
        } else if self.names_net() {
            MAX_NET_NAME_LEN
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
                "is", "n", "xti", "eg", "rs", "cjo", "vj", "m", "fc", "tt", "bv", "ibv", "kf", "af",
            ],
            // Gummel-Poon parameters with their SPICE names. A `0` Early
            // voltage (vaf, var) or knee current (ikf, ikr) means infinite.
            Self::Npn | Self::Pnp => &[
                "is", "bf", "nf", "vaf", "ikf", "ise", "ne", "br", "nr", "var", "ikr", "isc", "nc",
                "rb", "rc", "re", "cje", "vje", "mje", "cjc", "vjc", "mjc", "fc", "tf", "tr",
                "xtb", "eg", "xti", "kf", "af",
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
                "nrs", "kf", "af",
            ],
            // Temperature coefficients (1/°C, 1/°C²) around 27 °C; `tol` is
            // the tolerance in percent (for Monte Carlo runs).
            Self::Resistor => &["tc1", "tc2", "tol"],
            Self::OpAmp => &["gain"],
            // Open-loop gain (V/V), gain-bandwidth (Hz), slew rate (V/s),
            // input offset (V), bias current (A, into the pin), input and
            // output resistance (Ω), headroom to V+ and V- (V), output
            // current limit (A), supply current (A), input noise voltage
            // (V/√Hz) with its 1/f corner (Hz) and current (A/√Hz).
            Self::OpAmpReal => &[
                "gain", "gbw", "sr", "vos", "ib", "rin", "rout", "voh", "vol", "isc", "iq", "en",
                "enc", "in",
            ],
            Self::VoltageSource | Self::CurrentSource => &["ac_mag", "ac_phase"],
            // Initial voltage (V) / current (A) for a `uic` transient;
            // tolerance in percent.
            Self::Capacitor | Self::Inductor => &["ic", "tol"],
            // State (0/1), contact and open resistance (Ω).
            Self::Switch => &["closed", "ron", "roff"],
            Self::SwitchSpdt => &["position", "ron", "roff"],
            Self::PushButton => &["pressed", "ron", "roff"],
            // SPICE `SW` model; `on` = initial state inside the band.
            Self::Vswitch => &["vt", "vh", "ron", "roff", "on"],
            // Coil resistance (Ω) and inductance (H), pick-up and drop-out
            // voltages (V), contact and open resistance (Ω).
            Self::Relay => &["rcoil", "lcoil", "von", "voff", "ron", "roff"],
            // Cold resistance (Ω), minimum fusing current (A), melting
            // integral (A²s), blown (0/1).
            Self::Fuse => &["r", "imin", "i2t", "blown"],
            // Hot/cold resistance ratio, thermal time constant (s).
            Self::Lamp => &["ratio", "tau"],
            // Armature resistance (Ω) and inductance (H), torque constant
            // (N·m/A = V·s/rad), rotor inertia (kg·m²), viscous friction
            // (N·m·s/rad), load torque (N·m).
            Self::DcMotor => &["ra", "la", "kt", "j", "b", "tl"],
            _ => &[],
        }
    }
}

/// Pins of the Arduino Uno part, `GND` first.
pub const UNO_PINS: [&str; 23] = [
    "GND", "5V", "3V3", "A0", "A1", "A2", "A3", "A4", "A5", "D0", "D1", "D2", "D3", "D4", "D5",
    "D6", "D7", "D8", "D9", "D10", "D11", "D12", "D13",
];

/// Pins of the Blue Pill part, `GND` first, then the headers' supplies and
/// I/O pins. PA13 and PA14 (the debug connector) and PB2 (the BOOT1
/// jumper) are not on the headers.
pub const BLUE_PILL_PINS: [&str; 35] = [
    "GND", "5V", "3V3", "PA0", "PA1", "PA2", "PA3", "PA4", "PA5", "PA6", "PA7", "PA8", "PA9",
    "PA10", "PA11", "PA12", "PA15", "PB0", "PB1", "PB3", "PB4", "PB5", "PB6", "PB7", "PB8", "PB9",
    "PB10", "PB11", "PB12", "PB13", "PB14", "PB15", "PC13", "PC14", "PC15",
];

/// Program of a microcontroller part, as its author gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub enum Program {
    /// Assembly source for the board's chip (AVR or ARM).
    Asm { text: String },
    /// Intel HEX, e.g. exported from the Arduino IDE or an ARM toolchain.
    Hex { text: String },
}

/// Longest program text (bytes).
pub const MAX_PROGRAM_TEXT: usize = 1 << 20;

impl Program {
    pub fn text(&self) -> &str {
        match self {
            Self::Asm { text } | Self::Hex { text } => text,
        }
    }

    fn check(&self) -> Result<()> {
        if self.text().len() > MAX_PROGRAM_TEXT {
            return Err(DocError::Limit(format!(
                "program longer than {MAX_PROGRAM_TEXT} bytes"
            )));
        }
        Ok(())
    }
}

/// Longest value of most parts (bytes).
pub const MAX_VALUE_LEN: usize = 64;
/// Longest expression of a behavioural source (bytes).
pub const MAX_EXPRESSION_LEN: usize = 1024;

/// Longest net name (bytes).
pub const MAX_NET_NAME_LEN: usize = 32;

/// A net name: 1-32 ASCII letters, digits, `_`, `+` or `-`, with at
/// least one letter or digit (`VCC`, `+5V`, `-12V`, `V_REF`).
pub fn valid_net_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NET_NAME_LEN
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
        && s.chars().any(|c| c.is_ascii_alphanumeric())
}

/// Net names that stand for the ground net: `0` and `GND` (any case).
pub fn is_ground_name(s: &str) -> bool {
    s == "0" || s.eq_ignore_ascii_case("gnd")
}

/// Checks the length and characters of a component value.
pub fn check_value_text(kind: ComponentKind, value: Option<&str>) -> Result<()> {
    let Some(v) = value else { return Ok(()) };
    if kind == ComponentKind::Bus || (kind == ComponentKind::SheetPort && is_bus_name(v)) {
        return check_bus_name(v).map(|_| ());
    }
    if kind.names_net() && !valid_net_name(v) {
        return Err(DocError::Invalid(format!(
            "net name {:?} must be 1-{MAX_NET_NAME_LEN} ASCII letters/digits/_/+/-",
            v.chars().take(40).collect::<String>()
        )));
    }
    if kind == ComponentKind::SheetPort && is_ground_name(v) {
        return Err(DocError::Invalid(
            "ground needs no port: ground symbols are the same net on every sheet".into(),
        ));
    }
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

/// A checked component value as it is stored: bus names lose their spaces
/// and get their ranges written as `D[0..7]`.
pub fn stored_value(kind: ComponentKind, value: String) -> String {
    let bus = matches!(kind, ComponentKind::Bus | ComponentKind::SheetPort) && is_bus_name(&value);
    match check_bus_name(&value) {
        Ok(name) if bus => name,
        _ => value,
    }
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
    /// Footprint on the board: `None` takes the kind's default, an empty
    /// name keeps the part off the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<String>,
    /// Symbol pin → footprint pad, where it differs from the default map.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pad_map: BTreeMap<String, String>,
    /// Program of a microcontroller part ([`ComponentKind::takes_program`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
    /// Points of a [`ComponentKind::Bus`] after its first one, which is
    /// [`Self::position`]; relative to it and turned by [`Self::rotation`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<(f32, f32)>,
    /// Values that parts behind this [`ComponentKind::Sheet`] block have
    /// in this place alone, by their path below the block (`R1`,
    /// `SH2.R1`). Every other value is the sheet's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub own: OwnMap,
}

/// Longest footprint name a component may carry.
pub const MAX_FOOTPRINT_NAME: usize = 40;
/// Most entries in a component's pin → pad map.
pub const MAX_PAD_MAP: usize = 128;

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
    /// Reads `R1.2`, `SH1.R1.2` or, with a bus pin, `SH1.D[0..7]`.
    pub fn parse(s: &str) -> Option<Self> {
        // The dots of a range belong to the pin's name.
        let head = s.split_once('[').map_or(s, |(h, _)| h);
        let (c, _) = head.rsplit_once('.')?;
        let p = s.get(c.len() + 1..)?;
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
    /// SPICE `NMOS`/`PMOS` models, by lower-case name: a MOSFET part whose
    /// value is such a name is a transistor of that model. Like
    /// `subcircuits`, the user's own text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mos_models: BTreeMap<String, MosModelDef>,
    /// The other sheets of a hierarchical schematic, by lower-case name:
    /// [`ComponentKind::Sheet`] blocks, on this top sheet or on another
    /// one, open them. `subcircuits` and `mos_models` serve every sheet.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sheets: BTreeMap<String, Sheet>,
}

/// A stored MOSFET model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MosModelDef {
    /// `PMOS` rather than `NMOS`.
    pub p_channel: bool,
    /// SPICE `LEVEL` of the cards; 0 where an older file does not say.
    /// Its transistors may set [`BSIM4_SIZE_PARAMS`] at level 54.
    #[serde(default, skip_serializing_if = "no_level")]
    pub level: u8,
    /// Its `.model` card, or the cards of its size bins, with the
    /// `.param` and `.func` cards they need (checked by the engine).
    pub text: String,
}

fn no_level(level: &u8) -> bool {
    *level == 0
}

impl MosModelDef {
    /// Parameters a part of this model may set.
    pub fn size_params(&self) -> &'static [&'static str] {
        if self.level == 54 {
            &BSIM4_SIZE_PARAMS
        } else {
            &MOS_SIZE_PARAMS
        }
    }

    /// Checks the limits and the name (`name` is the model's key).
    pub fn check(&self, name: &str) -> Result<()> {
        if !valid_mos_model_name(name) {
            return Err(DocError::Invalid(format!(
                "MOSFET model name {:?} must be 1-{MAX_VALUE_LEN} lower-case ASCII letters, digits, _ - + # .",
                name.chars().take(80).collect::<String>()
            )));
        }
        if self.text.len() > MAX_SUBCIRCUIT_TEXT {
            return Err(DocError::Limit(format!(
                "MOSFET model {name}: text longer than {MAX_SUBCIRCUIT_TEXT} bytes"
            )));
        }
        Ok(())
    }
}

/// Most stored MOSFET models in one schematic.
pub const MAX_MOS_MODELS: usize = 256;
/// Largest text of all stored MOSFET models together (bytes).
pub const MAX_MOS_MODELS_TEXT: usize = 8 * 1024 * 1024;

/// Checks the number and total size of a set of MOSFET models.
fn check_mos_models<'a>(models: impl Iterator<Item = &'a MosModelDef>) -> Result<()> {
    let (mut count, mut bytes) = (0, 0usize);
    for m in models {
        count += 1;
        bytes = bytes.saturating_add(m.text.len());
    }
    if count > MAX_MOS_MODELS || bytes > MAX_MOS_MODELS_TEXT {
        return Err(DocError::Limit(format!(
            "more than {MAX_MOS_MODELS} MOSFET models or {MAX_MOS_MODELS_TEXT} bytes of model text"
        )));
    }
    Ok(())
}

/// Parameters of a MOSFET part whose value names a stored model: the
/// size of the transistor (m, m², squares) and how many are in parallel.
pub const MOS_SIZE_PARAMS: [&str; 9] = ["w", "l", "ad", "as", "pd", "ps", "nrd", "nrs", "m"];

/// The same for a BSIM4 model (`LEVEL` 54), which also takes fingers and
/// how they share diffusions, the distances to the isolation and well
/// edges, and shifts of threshold and mobility.
pub const BSIM4_SIZE_PARAMS: [&str; 21] = [
    "w", "l", "nf", "m", "ad", "as", "pd", "ps", "nrd", "nrs", "geomod", "min", "sa", "sb", "sd",
    "sc", "sca", "scb", "scc", "delvto", "mulu0",
];

fn valid_mos_model_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_VALUE_LEN
        && s.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '+' | '#' | '.')
        })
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

fn no_such_pin(p: &PinRef, pins: &[&str]) -> DocError {
    DocError::Invalid(format!(
        "{} has no pin {:?} (pins: {})",
        p.component,
        p.pin,
        pins.join(", ")
    ))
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
            (ComponentKind::Sheet, Some(v)) => Some(self.sheet_name(&v)?),
            (k, Some(v)) if k.is_mosfet() => self.mos_model_value(k, &v)?,
            (k, v) => v.map(|v| stored_value(k, v)),
        };
        let path = match (kind, &value) {
            (ComponentKind::Bus, Some(v)) => bus::default_path(v),
            _ => Vec::new(),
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
                footprint: None,
                pad_map: BTreeMap::new(),
                program: None,
                path,
                own: OwnMap::new(),
            },
        );
        Ok(reference)
    }

    /// Sets (or with `None`, erases) the program of a microcontroller board.
    pub fn set_program(&mut self, reference: &str, program: Option<Program>) -> Result<()> {
        let c = self
            .components
            .get_mut(reference)
            .ok_or_else(|| DocError::NotFound(format!("component {reference}")))?;
        if !c.kind.takes_program() {
            return Err(DocError::Invalid(format!(
                "{reference} is a {}: only a microcontroller board (arduino_uno, blue_pill) takes a program",
                c.kind.as_str()
            )));
        }
        if let Some(p) = &program {
            p.check()?;
        }
        c.program = program;
        Ok(())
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
        // One set before the part took another model can always go.
        if value.is_none() && c.params.remove(name).is_some() {
            return Ok(());
        }
        if !accepted.iter().any(|a| a == name) {
            let what = match (c.kind, &c.value) {
                (ComponentKind::Subcircuit, Some(v)) => format!("subcircuit {v}"),
                (k, Some(v)) if k.is_mosfet() => format!("{} of model {v}", k.as_str()),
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
        if c.kind == ComponentKind::Bus {
            // Its entries go with it.
            let offset = (position.0 - c.position.0, position.1 - c.position.1);
            return self.move_components(&[reference.to_owned()], offset);
        }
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
        let turned = Component {
            rotation,
            ..c.clone()
        };
        turned.check_path()?;
        *c = turned;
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
            && (!valid_net_name(n) || is_ground_name(n))
        {
            return Err(DocError::Invalid(format!(
                "net label {n:?} must be 1-32 ASCII letters/digits/_/+/- (and not 0 or gnd)"
            )));
        }
        let wire = |k: &Connection| (k.a == *a && k.b == *b) || (k.a == *b && k.b == *a);
        if !self.connections.iter().any(wire) {
            return Err(DocError::NotFound(format!("connection {a} - {b}")));
        }
        if self.bus_at(a).is_some() {
            return Err(DocError::Invalid(format!(
                "the wire {a} - {b} is a bus, which is named by its own name"
            )));
        }
        if self
            .nets()
            .iter()
            .any(|n| n.name == "0" && n.pins.contains(a))
        {
            return Err(DocError::Invalid(
                "the ground net is always called 0".into(),
            ));
        }
        // The wires drawn together with this one lose their labels; pins
        // joined only by name keep theirs. A name another net has joins
        // the two nets, as two labels with the same name do.
        let members = self.wired_to(a);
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

    /// Pins joined to `start` by wires alone (not by names), `start` included.
    fn wired_to(&self, start: &PinRef) -> std::collections::BTreeSet<PinRef> {
        let mut next: BTreeMap<&PinRef, Vec<&PinRef>> = BTreeMap::new();
        for k in &self.connections {
            next.entry(&k.a).or_default().push(&k.b);
            next.entry(&k.b).or_default().push(&k.a);
        }
        let mut seen = std::collections::BTreeSet::from([start.clone()]);
        let mut todo = vec![start];
        while let Some(p) = todo.pop() {
            for &other in next.get(p).into_iter().flatten() {
                if seen.insert(other.clone()) {
                    todo.push(other);
                }
            }
        }
        seen
    }

    fn check_pin(&self, p: &PinRef) -> Result<()> {
        let c = self
            .components
            .get(&p.component)
            .ok_or_else(|| DocError::NotFound(format!("component {}", p.component)))?;
        let pins = self.pins_of(c);
        if !pins.contains(&p.pin.as_str()) {
            return Err(no_such_pin(p, &pins));
        }
        Ok(())
    }

    /// Pin names of a component: its kind's pins, or for a subcircuit or
    /// sheet block the ports of its definition.
    pub fn pins_of<'a>(&'a self, c: &'a Component) -> Vec<&'a str> {
        if c.kind == ComponentKind::Sheet {
            self.sheet_pins(c).into_iter().map(|p| p.name).collect()
        } else if c.kind == ComponentKind::Subcircuit {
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
                for (u, c) in self.every_component() {
                    if c.kind == ComponentKind::Subcircuit
                        && c.value.as_deref() == Some(name.as_str())
                        && let Some(p) = c.params.keys().find(|p| !def.has_param(p))
                    {
                        return Err(DocError::Invalid(format!(
                            "{} sets parameter {p}, which the new definition of {name} does not have",
                            sheets::located(u, c)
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

    /// The value of a MOSFET part of `kind` that uses stored model `name`
    /// (`None` for an empty name: the part's own parameters). The model
    /// must exist and be of the part's channel.
    pub fn mos_model_value(&self, kind: ComponentKind, name: &str) -> Result<Option<String>> {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Ok(None);
        }
        let Some(def) = self.mos_models.get(&key) else {
            return Err(DocError::NotFound(format!(
                "MOSFET model {:?} (define it first)",
                key.chars().take(64).collect::<String>()
            )));
        };
        if def.p_channel != kind.is_p_channel() {
            return Err(DocError::Invalid(format!(
                "MOSFET model {key} is {}, which a {} part cannot use",
                if def.p_channel { "PMOS" } else { "NMOS" },
                kind.as_str()
            )));
        }
        Ok(Some(key))
    }

    /// Adds or replaces MOSFET model `name` (lower case). Returns whether
    /// an older one was replaced; a model in use keeps its channel.
    pub fn define_mos_model(&mut self, name: &str, def: MosModelDef) -> Result<bool> {
        let name = name.trim().to_ascii_lowercase();
        def.check(&name)?;
        let replaced = match self.mos_models.get(&name) {
            Some(old) => {
                let users = self.mos_model_users(&name);
                if !users.is_empty() && old.p_channel != def.p_channel {
                    return Err(DocError::Invalid(format!(
                        "MOSFET model {name} is used by {}, which need the other channel",
                        users.join(", ")
                    )));
                }
                let takes = def.size_params();
                let gone = self
                    .every_component()
                    .filter(|(_, c)| {
                        c.kind.is_mosfet() && c.value.as_deref() == Some(name.as_str())
                    })
                    .find_map(|(sheet, c)| {
                        let k = c.params.keys().find(|k| !takes.contains(&k.as_str()))?;
                        Some((sheets::located(sheet, c), k))
                    });
                if let Some((user, k)) = gone {
                    return Err(DocError::Invalid(format!(
                        "{user} sets parameter {k}, which the new MOSFET model {name} does not take"
                    )));
                }
                true
            }
            None => false,
        };
        let others = self.mos_models.iter().filter(|(n, _)| **n != name);
        check_mos_models(others.map(|(_, d)| d).chain([&def]))?;
        self.mos_models.insert(name, def);
        Ok(replaced)
    }

    /// Removes an unused MOSFET model.
    pub fn remove_mos_model(&mut self, name: &str) -> Result<MosModelDef> {
        let name = name.trim().to_ascii_lowercase();
        let users = self.mos_model_users(&name);
        if !users.is_empty() {
            return Err(DocError::Invalid(format!(
                "MOSFET model {name} is still used by {}",
                users.join(", ")
            )));
        }
        self.mos_models.remove(&name).ok_or_else(|| {
            DocError::NotFound(format!(
                "MOSFET model {:?}",
                name.chars().take(64).collect::<String>()
            ))
        })
    }

    /// References of the MOSFET parts that use model `name`, on every
    /// sheet (`stage/M1` for a part of sheet `stage`, `SH1.M1` where only
    /// block `SH1` says so).
    pub fn mos_model_users(&self, name: &str) -> Vec<String> {
        let uses = |c: &Component| c.kind.is_mosfet() && c.value.as_deref() == Some(name);
        self.every_component()
            .filter(|(_, c)| uses(c))
            .map(|(sheet, c)| sheets::located(sheet, c))
            .chain(self.own_users(uses))
            .collect()
    }

    /// The stored model a MOSFET part uses, if any.
    pub fn mos_model_of(&self, c: &Component) -> Option<&MosModelDef> {
        c.value
            .as_ref()
            .filter(|_| c.kind.is_mosfet())
            .and_then(|v| self.mos_models.get(v))
    }

    /// References of the blocks that use definition `name`, on every sheet
    /// (`stage/X1` for a block on sheet `stage`, `SH1.X1` where only block
    /// `SH1` says so).
    pub fn subcircuit_users(&self, name: &str) -> Vec<String> {
        let uses =
            |c: &Component| c.kind == ComponentKind::Subcircuit && c.value.as_deref() == Some(name);
        self.every_component()
            .filter(|(_, c)| uses(c))
            .map(|(sheet, c)| sheets::located(sheet, c))
            .chain(self.own_users(uses))
            .collect()
    }

    pub fn connect(&mut self, a: PinRef, b: PinRef, net: Option<String>) -> Result<()> {
        self.check_pin(&a)?;
        self.check_pin(&b)?;
        if a == b {
            return Err(DocError::Invalid(format!("cannot connect {a} to itself")));
        }
        if let Some(n) = &net
            && !valid_net_name(n)
        {
            return Err(DocError::Invalid(format!(
                "net label {n:?} must be 1-32 ASCII letters/digits/_/+/-"
            )));
        }
        let bus = self.bus_at(&a);
        let lines = Self::check_wire_kinds((&a, bus), (&b, self.bus_at(&b)), net.as_deref())?;
        if bus.is_some() {
            self.check_bus_room(lines)?;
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
        check_mos_models(self.mos_models.values())?;
        for (name, def) in &self.mos_models {
            def.check(name)?;
        }
        self.check_level(&self.components, &self.connections)?;
        self.check_sheets()
    }

    /// Checks the parts and wires of one sheet.
    fn check_level(
        &self,
        components: &BTreeMap<String, Component>,
        connections: &[Connection],
    ) -> Result<()> {
        for (k, c) in components {
            if c.kind == ComponentKind::Sheet
                && !c
                    .value
                    .as_ref()
                    .is_some_and(|v| self.sheets.contains_key(v))
            {
                return Err(DocError::Invalid(format!(
                    "{k}: sheet block without a stored sheet"
                )));
            }
            if *k != c.reference || !valid_ident(k) {
                return Err(DocError::Invalid(format!(
                    "component key {k:?} mismatches reference"
                )));
            }
            check_coord(c.position)?;
            c.check_path()?;
            if !ROTATIONS.contains(&c.rotation) {
                return Err(DocError::Invalid(format!(
                    "{k}: rotation {} must be 0, 90, 180 or 270",
                    c.rotation
                )));
            }
            if let Some(p) = &c.program {
                if !c.kind.takes_program() {
                    return Err(DocError::Invalid(format!(
                        "{k}: only a microcontroller board (arduino_uno, blue_pill) takes a program"
                    )));
                }
                p.check()?;
            }
            self.check_values(k, c)?;
        }
        // Each part's pins, once: a block's come from its whole sheet.
        let pins: BTreeMap<&str, Vec<&str>> = components
            .iter()
            .map(|(k, c)| (k.as_str(), self.pins_of(c)))
            .collect();
        let bus = |p: &'_ PinRef| -> Option<String> {
            let c = components.get(&p.component)?;
            c.bus_at_pin(&p.pin).map(str::to_owned)
        };
        let mut lines = 0usize;
        for c in connections {
            for p in [&c.a, &c.b] {
                let known = pins
                    .get(p.component.as_str())
                    .ok_or_else(|| DocError::NotFound(format!("component {}", p.component)))?;
                if !known.contains(&p.pin.as_str()) {
                    return Err(no_such_pin(p, known));
                }
            }
            check_corners(&c.corners)?;
            let (a, b) = (bus(&c.a), bus(&c.b));
            let width = Self::check_wire_kinds(
                (&c.a, a.as_deref()),
                (&c.b, b.as_deref()),
                c.net.as_deref(),
            )?;
            if a.is_some() {
                lines = lines.saturating_add(width);
            }
        }
        if lines > MAX_CONNECTIONS {
            return Err(DocError::Limit(format!(
                "more than {MAX_CONNECTIONS} lines in bus wires"
            )));
        }
        Ok(())
    }

    /// Checks what may differ between the places of a sheet: the value,
    /// parameters and footprint of part `k`.
    fn check_values(&self, k: &str, c: &Component) -> Result<()> {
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
        check_value_text(c.kind, c.value.as_deref())
            .map_err(|e| DocError::Invalid(format!("{k}: {e}")))?;
        if c.footprint
            .as_ref()
            .is_some_and(|f| f.len() > MAX_FOOTPRINT_NAME)
            || c.pad_map.len() > MAX_PAD_MAP
            || c.pad_map.iter().any(|(a, b)| a.len() > 32 || b.len() > 32)
        {
            return Err(DocError::Invalid(format!(
                "{k}: footprint name over {MAX_FOOTPRINT_NAME} characters or pad map too large"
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
        Ok(())
    }

    /// Parameter names a component accepts: its kind's, for a subcircuit
    /// block its definition's, for a MOSFET of a stored model its size
    /// ([`MosModelDef::size_params`]).
    pub fn param_names_of<'s>(&'s self, c: &Component) -> Vec<&'s str> {
        if c.kind == ComponentKind::Subcircuit {
            c.value
                .as_ref()
                .and_then(|v| self.subcircuits.get(v))
                .map(|d| d.params.iter().map(|p| p.name.as_str()).collect())
                .unwrap_or_default()
        } else if let Some(model) = self.mos_model_of(c) {
            model.size_params().to_vec()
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

    /// Derives nets with union-find. Wires join their pins; ground
    /// symbols, and power ports or net labels named `GND` or `0`, form net
    /// `0`; power ports, net labels and wire labels with the same name
    /// (ASCII case ignored, as in SPICE) join their nets. A net is called
    /// by its power port name, else its net label name (alphabetically
    /// first of each), else its first wire label, else its sheet port
    /// name, else `N<k>` in deterministic order, skipping names in use. In
    /// a flattened schematic ([`Self::flat`]) a name given on a sheet
    /// (`SH1.MID`) counts after every name given on the sheets around it. Pins that touch no
    /// connection (and are no net symbol) are omitted, and so are bus pins:
    /// a wire between two of them joins the nets named like the lines that
    /// meet ([`line_pairs`]).
    pub fn nets(&self) -> Vec<Net> {
        let mut pins = self.all_pins();
        pins.retain(|p| self.bus_at(p).is_none());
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
        fn union(parent: &mut [usize], a: usize, b: usize) {
            let (ra, rb) = (find(parent, a), find(parent, b));
            if let Some(slot) = parent.get_mut(ra.max(rb)) {
                *slot = ra.min(rb);
            }
        }
        let mut connected = vec![false; pins.len()];
        let mark = |connected: &mut Vec<bool>, i: usize| {
            if let Some(s) = connected.get_mut(i) {
                *s = true;
            }
        };
        for c in &self.connections {
            let (Some(&a), Some(&b)) = (index.get(&c.a), index.get(&c.b)) else {
                continue;
            };
            mark(&mut connected, a);
            mark(&mut connected, b);
            union(&mut parent, a, b);
        }
        // Net symbols, and wire labels, by name: (priority, name, pin).
        // Priority = (sheet depth, kind); kind 0 = power port, 1 = net
        // label, 2 = wire label, 3 = sheet port. A port alone names its
        // net only if nothing else does, on any sheet.
        type Priority = (usize, u8);
        let depth = |n: &str| n.bytes().filter(|b| *b == b'.').count();
        let mut grounds: Vec<usize> = Vec::new();
        let mut named: Vec<(Priority, &str, usize)> = Vec::new();
        for (i, p) in pins.iter().enumerate() {
            let Some(c) = self.components.get(&p.component) else {
                continue;
            };
            let priority = match c.kind {
                ComponentKind::Ground => {
                    grounds.push(i);
                    continue;
                }
                ComponentKind::PowerPort => 0,
                ComponentKind::NetLabel | ComponentKind::BusEntry => 1,
                ComponentKind::SheetPort => 3,
                _ => continue,
            };
            mark(&mut connected, i);
            match c.value.as_deref() {
                Some(n) if is_ground_name(n) => grounds.push(i),
                Some(n) if !n.is_empty() => {
                    let level = match priority {
                        0 => 0,
                        3 => usize::MAX / 2 + depth(n),
                        _ => depth(n),
                    };
                    named.push(((level, priority), n, i));
                }
                _ => {}
            }
        }
        for c in &self.connections {
            if let (Some(n), Some(&a)) = (c.net.as_deref(), index.get(&c.a)) {
                if is_ground_name(n) {
                    grounds.push(a);
                } else {
                    named.push(((depth(n), 2), n, a));
                }
            }
        }
        // Lines of buses wired together: a node per name, after the pins.
        let mut first_of_name: BTreeMap<String, usize> = BTreeMap::new();
        for k in &self.connections {
            let (Some(a), Some(b)) = (self.bus_at(&k.a), self.bus_at(&k.b)) else {
                continue;
            };
            for (x, y) in line_pairs(a, b) {
                let [x, y] = [x, y].map(|n| {
                    *first_of_name
                        .entry(n.to_ascii_lowercase())
                        .or_insert_with(|| {
                            parent.push(parent.len());
                            parent.len() - 1
                        })
                });
                union(&mut parent, x, y);
            }
        }
        for &(_, n, i) in &named {
            match first_of_name.get(&n.to_ascii_lowercase()) {
                Some(&f) => union(&mut parent, f, i),
                None => {
                    first_of_name.insert(n.to_ascii_lowercase(), i);
                }
            }
        }
        if let Some((&first, rest)) = grounds.split_first() {
            for &g in rest {
                union(&mut parent, first, g);
            }
            for &g in &grounds {
                mark(&mut connected, g);
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..pins.len() {
            if connected.get(i).copied().unwrap_or(false) {
                let r = find(&mut parent, i);
                groups.entry(r).or_default().push(i);
            }
        }
        // Ports and labels: the alphabetically first name of the best
        // kind; wire labels: the first in connection order.
        let mut labels: BTreeMap<usize, (Priority, String)> = BTreeMap::new();
        for &(priority, n, i) in &named {
            let root = find(&mut parent, i);
            let better = labels.get(&root).is_none_or(|(p, old)| {
                priority < *p || (priority == *p && priority.1 != 2 && n < old.as_str())
            });
            if better {
                labels.insert(root, (priority, n.to_owned()));
            }
        }
        let used: std::collections::BTreeSet<String> = labels
            .values()
            .map(|(_, n)| n.to_ascii_lowercase())
            .collect();
        let ground_root = grounds.first().map(|&g| find(&mut parent, g));
        let mut auto = 0;
        groups
            .into_iter()
            .map(|(root, members)| {
                let name = if Some(root) == ground_root {
                    "0".to_owned()
                } else if let Some((_, l)) = labels.get(&root) {
                    l.clone()
                } else {
                    loop {
                        auto += 1;
                        let n = format!("N{auto}");
                        if !used.contains(&n.to_ascii_lowercase()) {
                            break n;
                        }
                    }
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

    /// Pins of non-ground components that belong to no net (bus pins aside,
    /// see [`Self::unwired_sheet_pins`]).
    pub fn unconnected_pins(&self) -> Vec<PinRef> {
        let nets = self.nets();
        self.all_pins()
            .into_iter()
            .filter(|p| self.bus_at(p).is_none() && !nets.iter().any(|n| n.pins.contains(p)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(s: &str) -> PinRef {
        PinRef::parse(s).unwrap()
    }

    fn net_of<'a>(nets: &'a [Net], pin: &str) -> &'a Net {
        nets.iter().find(|n| n.pins.contains(&pr(pin))).unwrap()
    }

    #[test]
    fn power_ports_and_net_labels_join_nets_by_name() {
        use ComponentKind as K;
        let mut s = Schematic::default();
        let add = |s: &mut Schematic, k, v: Option<&str>| {
            s.add_component(k, None, v.map(str::to_owned), None)
                .unwrap()
        };
        add(&mut s, K::VoltageSource, None); // V1
        add(&mut s, K::Resistor, Some("1k")); // R1
        add(&mut s, K::Resistor, Some("1k")); // R2
        add(&mut s, K::Ground, None); // GND1
        assert_eq!(add(&mut s, K::PowerPort, Some("+5V")), "PWR1");
        add(&mut s, K::PowerPort, Some("+5v")); // PWR2: same net, any case
        add(&mut s, K::PowerPort, Some("GND")); // PWR3: the ground net
        assert_eq!(add(&mut s, K::NetLabel, Some("MID")), "LBL1");
        add(&mut s, K::NetLabel, Some("MID")); // LBL2
        for (a, b) in [
            ("PWR1.1", "V1.1"),
            ("V1.2", "GND1.1"),
            ("PWR2.1", "R1.1"),
            ("R1.2", "LBL1.1"),
            ("LBL2.1", "R2.1"),
            ("R2.2", "PWR3.1"),
        ] {
            s.connect(pr(a), pr(b), None).unwrap();
        }
        let nets = s.nets();
        assert_eq!(nets.len(), 3, "{nets:?}");
        let supply = net_of(&nets, "V1.1");
        assert_eq!(supply.name, "+5V");
        assert!(supply.pins.contains(&pr("R1.1")));
        let mid = net_of(&nets, "R1.2");
        assert_eq!(mid.name, "MID");
        assert!(mid.pins.contains(&pr("R2.1")));
        let ground = net_of(&nets, "R2.2");
        assert_eq!(ground.name, "0");
        assert!(ground.pins.contains(&pr("V1.2")));
        assert!(s.unconnected_pins().is_empty());
        // A lone label is a net of its own; nothing else is unconnected.
        add(&mut s, K::NetLabel, Some("SPARE"));
        assert_eq!(net_of(&s.nets(), "LBL3.1").pins.len(), 1);
        s.validate().unwrap();
    }

    #[test]
    fn net_names_prefer_ports_then_labels_then_wires_and_skip_used_names() {
        use ComponentKind as K;
        let mut s = Schematic::default();
        for _ in 0..4 {
            s.add_component(K::Resistor, None, Some("1k".into()), None)
                .unwrap();
        }
        s.add_component(K::NetLabel, None, Some("ANODE".into()), None)
            .unwrap();
        s.add_component(K::PowerPort, None, Some("VCC".into()), None)
            .unwrap();
        s.connect(pr("R1.1"), pr("R2.1"), Some("w".into())).unwrap();
        s.connect(pr("R2.1"), pr("LBL1.1"), None).unwrap();
        assert_eq!(net_of(&s.nets(), "R1.1").name, "ANODE");
        s.connect(pr("R1.1"), pr("PWR1.1"), None).unwrap();
        assert_eq!(net_of(&s.nets(), "R1.1").name, "VCC");
        // An automatic name never repeats a label.
        s.connect(pr("R3.1"), pr("R4.1"), Some("N1".into()))
            .unwrap();
        s.connect(pr("R3.2"), pr("R4.2"), None).unwrap();
        let nets = s.nets();
        assert_eq!(net_of(&nets, "R3.1").name, "N1");
        assert_eq!(net_of(&nets, "R3.2").name, "N2");
    }

    #[test]
    fn net_names_are_checked_and_wire_labels_join_by_name() {
        use ComponentKind as K;
        let mut s = Schematic::default();
        for bad in ["5 V", "+", "-", "a.b", "v(x)", &"x".repeat(33)] {
            assert!(
                s.add_component(K::PowerPort, None, Some(bad.into()), None)
                    .is_err(),
                "{bad}"
            );
        }
        assert!(s.add_component(K::NetLabel, None, None, None).is_err());
        for good in ["+12V", "-12V", "+3V3", "V_REF", "vdd"] {
            s.add_component(K::PowerPort, None, Some(good.into()), None)
                .unwrap();
        }
        for _ in 0..4 {
            s.add_component(K::Resistor, None, Some("1k".into()), None)
                .unwrap();
        }
        s.connect(pr("R1.1"), pr("R2.1"), None).unwrap();
        s.connect(pr("R3.1"), pr("R4.1"), None).unwrap();
        assert!(
            s.label_wire(&pr("R1.1"), &pr("R2.1"), Some("gnd".into()))
                .is_err()
        );
        assert_eq!(
            s.label_wire(&pr("R1.1"), &pr("R2.1"), Some("+3V3".into()))
                .unwrap(),
            "+3V3"
        );
        // The same name on another wire joins the nets (and the port).
        s.label_wire(&pr("R3.1"), &pr("R4.1"), Some("X".into()))
            .unwrap();
        s.label_wire(&pr("R1.1"), &pr("R2.1"), Some("X".into()))
            .unwrap();
        let nets = s.nets();
        assert_eq!(net_of(&nets, "R1.1").name, "X");
        assert!(net_of(&nets, "R1.1").pins.contains(&pr("R4.1")));
        // Renaming one wire again leaves the other its name.
        s.label_wire(&pr("R1.1"), &pr("R2.1"), Some("Y".into()))
            .unwrap();
        let nets = s.nets();
        assert_eq!(net_of(&nets, "R1.1").name, "Y");
        assert_eq!(net_of(&nets, "R3.1").name, "X");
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
