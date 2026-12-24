//! The Arduino Uno part (D46): its ATmega328P runs the part's program
//! while the circuit around it is simulated.
//!
//! Every wired pin is two resistors, one to the board's 5 V and one to
//! its ground: the output transistors, the pull-up, or both off. The CPU
//! reads the node voltages the solver finds and sets the resistances (see
//! [`cc_spice_core::cosim`]), so a pin sags under load, a pin fights
//! another driver and a pull-up divides with a sensor as on the board.
//! Outside a transient (`.op`, `.dc`, `.ac`) the chip is held in reset:
//! all pins are inputs.

use crate::commands::mcu::{Loaded, errors_text, load_program};
use crate::parts::inside;
use crate::{EngineError, Result};
use cc_doc::{Component, ComponentKind, Program, Schematic};
use cc_mcu_vsm::avr::{Atmega328p, usart::MAX_INCOMING};
use cc_mcu_vsm::bridge::Thresholds;
use cc_mcu_vsm::{Logic, PinBus, PinDrive, PinId};
use cc_spice_core::{
    Circuit, CoDevices, CoStep, ElementKind, NodeId, Resistance, SpiceError, Waveform,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Clock of the board's crystal.
pub const CLOCK_HZ: u64 = 16_000_000;
/// Nominal supply from USB (V), and the resistance of cable and fuse (Ω).
pub const SUPPLY: f64 = 5.0;
pub const SUPPLY_OHMS: f64 = 0.1;
/// The 3.3 V regulator and its output resistance (Ω).
pub const SUPPLY_3V3: f64 = 3.3;
pub const SUPPLY_3V3_OHMS: f64 = 0.5;
/// On-resistance of an output transistor (Ω): about 0.5 V are lost at
/// 20 mA, the typical curve of the ATmega328P datasheet.
pub const PIN_OHMS: f64 = 25.0;
/// Pull-up resistor (Ω); the datasheet gives 20 to 50 kΩ.
pub const PULL_UP_OHMS: f64 = 35e3;
/// A transistor that is off (Ω): 5 nA of leakage.
pub const OFF_OHMS: f64 = 1e9;
/// Longest stretch one transient may simulate with a program (s): 1.6
/// billion clock cycles.
pub const MAX_SECONDS: f64 = 100.0;
/// Most Uno boards with a program in one simulation.
pub const MAX_BOARDS: usize = 16;

/// Name on the board → chip pin.
const PINS: [(&str, PinId); 20] = [
    ("D0", PinId(16)),
    ("D1", PinId(17)),
    ("D2", PinId(18)),
    ("D3", PinId(19)),
    ("D4", PinId(20)),
    ("D5", PinId(21)),
    ("D6", PinId(22)),
    ("D7", PinId(23)),
    ("D8", PinId(0)),
    ("D9", PinId(1)),
    ("D10", PinId(2)),
    ("D11", PinId(3)),
    ("D12", PinId(4)),
    ("D13", PinId(5)),
    ("A0", PinId(8)),
    ("A1", PinId(9)),
    ("A2", PinId(10)),
    ("A3", PinId(11)),
    ("A4", PinId(12)),
    ("A5", PinId(13)),
];
/// D13, with the board's own LED.
const LED_PIN: PinId = PinId(5);

/// The Arduino Uno parts of a schematic.
pub fn parts(sch: &Schematic) -> impl Iterator<Item = &Component> {
    sch.components
        .values()
        .filter(|c| c.kind == ComponentKind::ArduinoUno)
}

/// Adds the board's elements: the supplies and the wired pins, at rest.
pub(crate) fn add(
    circuit: &mut Circuit,
    c: &Component,
    net: &dyn Fn(&str) -> Result<String>,
    optional: &dyn Fn(&str) -> Result<Option<String>>,
) -> Result<()> {
    let gnd = net("GND")?;
    let five = optional("5V")?.unwrap_or_else(|| inside(c, "5v"));
    let mut supply = |tag: &str, volts: f64, ohms: f64, out: &str| -> Result<()> {
        let source = inside(c, &format!("{tag}.src"));
        circuit.add_between(
            &source,
            ElementKind::VoltageSource {
                wave: Waveform::dc(volts),
            },
            &source,
            &gnd,
        )?;
        let name = inside(c, tag);
        circuit.add_between(&name, ElementKind::Resistor { ohms }, &source, out)?;
        Ok(())
    };
    supply("5v", SUPPLY, SUPPLY_OHMS, &five)?;
    if let Some(three) = optional("3V3")? {
        supply("3v3", SUPPLY_3V3, SUPPLY_3V3_OHMS, &three)?;
    }
    for (name, _) in PINS {
        let Some(pin) = optional(name)? else { continue };
        let low = name.to_ascii_lowercase();
        let off = ElementKind::Resistor { ohms: OFF_OHMS };
        circuit.add_between(&inside(c, &format!("{low}.h")), off.clone(), &five, &pin)?;
        circuit.add_between(&inside(c, &format!("{low}.l")), off, &pin, &gnd)?;
    }
    Ok(())
}

/// Resistances to 5 V and to ground of a pin driven with `d`.
fn resistances(d: PinDrive) -> (f64, f64) {
    match d {
        PinDrive::High => (PIN_OHMS, OFF_OHMS),
        PinDrive::Low => (OFF_OHMS, PIN_OHMS),
        PinDrive::PullUp => (PULL_UP_OHMS, OFF_OHMS),
        PinDrive::PullDown => (OFF_OHMS, PULL_UP_OHMS),
        PinDrive::HighZ => (OFF_OHMS, OFF_OHMS),
    }
}

/// A wired pin.
#[derive(Debug, Clone)]
struct Wire {
    node: NodeId,
    /// Element indices of its resistors to 5 V and to ground.
    up: usize,
    down: usize,
    /// Voltage above the board's ground at both ends of the analog step.
    v0: f64,
    v1: f64,
    /// Level the input buffer sees; between the thresholds it keeps the
    /// last one (Schmitt trigger).
    high: bool,
    /// Time in this step at which the level flips.
    flip: Option<f64>,
    /// The resistances the circuit has now.
    set: (f64, f64),
}

/// The pins as the CPU sees them: a [`PinBus`] over the solver's nodes.
#[derive(Debug, Clone)]
struct Wires {
    wires: [Option<Wire>; 24],
    drives: [PinDrive; 24],
    /// Counts what may change a level ([`PinBus::revision`]).
    revision: u64,
    /// Ends of the analog step and the CPU's present time (s).
    t0: f64,
    t1: f64,
    now: f64,
    /// Earliest `flip` to come.
    next_flip: Option<f64>,
    /// A wired pin is driven differently since the last look.
    changed: bool,
    /// Time D13 was high in total, and when it last went high.
    led_on: f64,
    led_since: Option<f64>,
}

impl Default for Wires {
    fn default() -> Self {
        Self {
            wires: Default::default(),
            drives: [PinDrive::HighZ; 24],
            revision: 0,
            t0: 0.0,
            t1: 0.0,
            now: 0.0,
            next_flip: None,
            changed: false,
            led_on: 0.0,
            led_since: None,
        }
    }
}

impl Wires {
    fn wire(&self, pin: PinId) -> Option<&Wire> {
        self.wires.get(usize::from(pin.0))?.as_ref()
    }

    /// Takes the voltages of a new analog step. The nodes' line may cross
    /// a threshold once per pin.
    fn load(&mut self, step: &CoStep<'_>, supply: (NodeId, NodeId)) {
        (self.t0, self.t1) = (step.t0, step.t1);
        let (g0, g1) = step.voltage(supply.1);
        let th = Thresholds::cmos(step.voltage(supply.0).1 - g1);
        let span = step.t1 - step.t0;
        for w in self.wires.iter_mut().flatten() {
            let (v0, v1) = step.voltage(w.node);
            (w.v0, w.v1) = (v0 - g0, v1 - g1);
            let was = w.high;
            match th.classify(w.v0) {
                Logic::High => w.high = true,
                Logic::Low => w.high = false,
                Logic::Unknown => {}
            }
            self.revision += u64::from(w.high != was);
            let level = if w.high { th.vil } else { th.vih };
            let flips = if w.high { w.v1 <= level } else { w.v1 >= level };
            w.flip = flips.then(|| {
                let f = (level - w.v0) / (w.v1 - w.v0);
                step.t0
                    + span
                        * if f.is_finite() {
                            f.clamp(0.0, 1.0)
                        } else {
                            1.0
                        }
            });
        }
        self.find_next_flip();
    }

    fn find_next_flip(&mut self) {
        self.next_flip = self
            .wires
            .iter()
            .flatten()
            .filter_map(|w| w.flip)
            .min_by(f64::total_cmp);
    }

    /// Moves the CPU's present on, flipping the levels passed.
    fn set_now(&mut self, t: f64) {
        self.now = t;
        if self.next_flip.is_some_and(|f| f <= t) {
            for w in self.wires.iter_mut().flatten() {
                if w.flip.is_some_and(|f| f <= t) {
                    w.high = !w.high;
                    self.revision += 1;
                    w.flip = None;
                }
            }
            self.find_next_flip();
        }
    }

    fn driven(&self, pin: PinId) -> PinDrive {
        self.drives
            .get(usize::from(pin.0))
            .copied()
            .unwrap_or(PinDrive::HighZ)
    }

    /// Gives every pin the resistances of its present drive.
    fn apply(&mut self) {
        for (w, d) in self.wires.iter_mut().zip(self.drives) {
            if let Some(w) = w {
                w.set = resistances(d);
            }
        }
    }

    /// The resistances of every pin as last applied.
    fn values(&self) -> impl Iterator<Item = Resistance> {
        self.wires
            .iter()
            .flatten()
            .flat_map(|w| [(w.up, w.set.0), (w.down, w.set.1)])
    }

    /// D13's time high up to `t`.
    fn led_time(&self, t: f64) -> f64 {
        self.led_on + self.led_since.map_or(0.0, |s| (t - s).max(0.0))
    }
}

impl PinBus for Wires {
    fn read(&self, pin: PinId) -> Logic {
        let high = match (self.wire(pin), self.driven(pin)) {
            (Some(w), _) => w.high,
            (None, PinDrive::High | PinDrive::PullUp) => true,
            (None, PinDrive::Low | PinDrive::PullDown) => false,
            // Nothing is connected: a floating input.
            (None, PinDrive::HighZ) => return Logic::Unknown,
        };
        if high { Logic::High } else { Logic::Low }
    }

    fn drive(&mut self, pin: PinId, drive: PinDrive) {
        if self.driven(pin) == drive {
            return;
        }
        if let Some(d) = self.drives.get_mut(usize::from(pin.0)) {
            *d = drive;
        }
        self.changed |= self.wire(pin).is_some();
        self.revision += 1;
        if pin == LED_PIN {
            if drive == PinDrive::High {
                self.led_since = Some(self.now);
            } else if let Some(s) = self.led_since.take() {
                self.led_on += (self.now - s).max(0.0);
            }
        }
    }

    fn voltage(&self, pin: PinId) -> f64 {
        match (self.wire(pin), self.driven(pin)) {
            (Some(w), _) => {
                let f = (self.now - self.t0) / (self.t1 - self.t0);
                let f = if f.is_finite() {
                    f.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                w.v0 + (w.v1 - w.v0) * f
            }
            (None, PinDrive::High | PinDrive::PullUp) => SUPPLY,
            (None, PinDrive::Low | PinDrive::PullDown) => 0.0,
            (None, PinDrive::HighZ) => SUPPLY / 2.0,
        }
    }

    fn revision(&self) -> Option<u64> {
        Some(self.revision)
    }
}

/// One board with a program.
#[derive(Debug, Clone)]
struct Board {
    reference: String,
    program: Program,
    cpu: Atmega328p,
    wires: Wires,
    /// Nodes of its 5 V and ground.
    supply: (NodeId, NodeId),
    /// Serial bytes already reported, and D13's time high and the time of
    /// that report.
    serial_seen: usize,
    led_seen: (f64, f64),
}

fn seconds(cycles: u64) -> f64 {
    cycles as f64 / CLOCK_HZ as f64
}

impl Board {
    fn time(&self) -> f64 {
        seconds(self.cpu.cycles())
    }

    /// The next time this board could change a pin, were its inputs to
    /// stay: now, or for a sleeping CPU its next peripheral event or level
    /// change.
    fn could_act(&self) -> f64 {
        if self.cpu.is_sleeping() {
            seconds(self.cpu.cycles().saturating_add(self.cpu.next_event()))
                .min(self.wires.next_flip.unwrap_or(f64::INFINITY))
        } else {
            self.time()
        }
    }

    /// Runs until `until`, at least one instruction; stops where a wired
    /// pin is driven differently. A sleeping CPU skips ahead, but never
    /// past a level change at a pin.
    fn run(&mut self, until: f64) -> std::result::Result<(), SpiceError> {
        let end = (until * CLOCK_HZ as f64).ceil() as u64;
        loop {
            let was_sleeping = self.cpu.is_sleeping();
            self.wires.set_now(self.time());
            self.cpu
                .step_lazy(&mut self.wires)
                .map_err(|e| SpiceError::Device(format!("{}: {e}", self.reference)))?;
            // A BREAK does nothing without a debugger.
            let _ = self.cpu.take_stop();
            if was_sleeping && self.cpu.is_sleeping() && !self.wires.changed {
                let to = self
                    .wires
                    .next_flip
                    .map_or(end, |f| end.min((f * CLOCK_HZ as f64).ceil() as u64));
                let n = to
                    .saturating_sub(self.cpu.cycles())
                    .min(self.cpu.next_event());
                if n > 0 {
                    self.wires.set_now(seconds(self.cpu.cycles() + n));
                    self.cpu.idle(n, &mut self.wires);
                }
            }
            if self.wires.changed || self.cpu.cycles() >= end {
                return Ok(());
            }
        }
    }
}

/// The boards of a schematic that have a program, as [`CoDevices`]. A
/// board without a program stays in reset and is not listed.
#[derive(Debug, Clone, Default)]
pub struct Boards {
    boards: Vec<Board>,
    pending: Option<f64>,
}

impl Boards {
    /// Loads every board's program, at power-on.
    pub fn new(sch: &Schematic) -> Result<Self> {
        let mut boards = Vec::new();
        for c in parts(sch) {
            let Some(program) = &c.program else { continue };
            let bad = |m: String| EngineError::InvalidParams(format!("{}: {m}", c.reference));
            let words = match load_program(program)
                .map_err(|e| bad(format!("the program cannot be loaded: {e}")))?
            {
                Loaded::Program(words, _) => words,
                Loaded::Errors(e) => {
                    return Err(bad(format!("the program has errors: {}", errors_text(&e))));
                }
            };
            boards.push(Board {
                reference: c.reference.clone(),
                program: program.clone(),
                cpu: Atmega328p::from_words(&words, CLOCK_HZ).map_err(|e| bad(e.to_string()))?,
                wires: Wires::default(),
                supply: (NodeId::GROUND, NodeId::GROUND),
                serial_seen: 0,
                led_seen: (0.0, 0.0),
            });
        }
        if boards.len() > MAX_BOARDS {
            return Err(EngineError::Unsupported(format!(
                "more than {MAX_BOARDS} Arduino boards with a program"
            )));
        }
        Ok(Self {
            boards,
            pending: None,
        })
    }

    /// These boards for the solver; `None` when there are none.
    pub fn devices(&mut self) -> Option<&mut dyn CoDevices> {
        if self.boards.is_empty() {
            None
        } else {
            Some(self)
        }
    }

    /// Whether these are the boards and programs of `sch` (else a live
    /// simulation has to start again).
    pub fn fits(&self, sch: &Schematic) -> bool {
        self.boards
            .iter()
            .map(|b| (b.reference.as_str(), &b.program))
            .eq(parts(sch).filter_map(|c| Some((c.reference.as_str(), c.program.as_ref()?))))
    }

    /// Refuses transients too long to run the programs through.
    pub fn check_length(&self, seconds: f64) -> Result<()> {
        if !self.boards.is_empty() && seconds > MAX_SECONDS {
            return Err(EngineError::Unsupported(format!(
                "a transient of {seconds} s with an Arduino program (at most {MAX_SECONDS} s)"
            )));
        }
        Ok(())
    }

    /// Sends text to a board's serial port.
    pub fn serial_send(&mut self, reference: &str, text: &str) -> Result<usize> {
        let b = self
            .boards
            .iter_mut()
            .find(|b| b.reference == reference)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "{reference:?} is not an Arduino Uno with a program in the live simulation"
                ))
            })?;
        if b.cpu.serial_waiting() + text.len() > MAX_INCOMING {
            return Err(EngineError::InvalidParams(format!(
                "at most {MAX_INCOMING} serial bytes may wait"
            )));
        }
        b.cpu
            .serial_receive(text.as_bytes())
            .map_err(|e| EngineError::InvalidParams(e.to_string()))?;
        Ok(b.cpu.serial_waiting())
    }

    /// What each board shows since the last report: its serial output, how
    /// long its LED (D13) was on (0..1) and what drives each pin.
    pub fn report(&mut self) -> Map<String, Value> {
        let mut out = Map::new();
        for b in &mut self.boards {
            let sent = b.cpu.serial_sent();
            let new: Vec<u8> = sent.iter().skip(b.serial_seen).map(|(_, x)| *x).collect();
            b.serial_seen = sent.len();
            let now = b.time();
            let on = b.wires.led_time(now);
            let (on0, t0) = std::mem::replace(&mut b.led_seen, (on, now));
            let level = if now > t0 {
                ((on - on0) / (now - t0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pins: Map<String, Value> = PINS
                .iter()
                .map(|(name, pin)| {
                    let drive = match b.cpu.drive(*pin) {
                        PinDrive::High => "high",
                        PinDrive::Low => "low",
                        PinDrive::PullUp => "pullup",
                        PinDrive::PullDown => "pulldown",
                        PinDrive::HighZ => "input",
                    };
                    ((*name).to_owned(), json!(drive))
                })
                .collect();
            out.insert(
                b.reference.clone(),
                json!({
                    "serial": String::from_utf8_lossy(&new),
                    "level": level,
                    "pins": pins,
                    "cycles": b.cpu.cycles(),
                    "sleeping": b.cpu.is_sleeping(),
                }),
            );
        }
        out
    }
}

impl CoDevices for Boards {
    fn attach(&mut self, c: &Circuit) -> std::result::Result<Vec<Resistance>, SpiceError> {
        let missing =
            |what: &str| SpiceError::InvalidCircuit(format!("Arduino element {what} is missing"));
        let mut out = Vec::new();
        for b in &mut self.boards {
            let r = b.reference.to_ascii_lowercase();
            let nodes = |name: &str| {
                c.element(name)
                    .map(|e| e.nodes)
                    .ok_or_else(|| missing(name))
            };
            b.supply = (
                nodes(&format!("{r}.5v"))?.1,
                nodes(&format!("{r}.5v.src"))?.1,
            );
            let mut wires: [Option<Wire>; 24] = Default::default();
            for (name, pin) in PINS {
                let low = name.to_ascii_lowercase();
                let (h, l) = (format!("{r}.{low}.h"), format!("{r}.{low}.l"));
                let (Some(up), Some(down)) = (c.element_index(&h), c.element_index(&l)) else {
                    continue;
                };
                let old = b.wires.wire(pin);
                let wire = Wire {
                    node: nodes(&l)?.0,
                    up,
                    down,
                    v0: old.map_or(0.0, |w| w.v0),
                    v1: old.map_or(0.0, |w| w.v1),
                    high: old.is_some_and(|w| w.high),
                    flip: None,
                    set: old.map_or((OFF_OHMS, OFF_OHMS), |w| w.set),
                };
                if let Some(slot) = wires.get_mut(usize::from(pin.0)) {
                    *slot = Some(wire);
                }
            }
            b.wires.wires = wires;
            b.wires.next_flip = None;
            b.wires.revision += 1;
            out.extend(b.wires.values());
        }
        Ok(out)
    }

    /// The board that is furthest behind runs, until it catches up with
    /// what another board could do next, so that no board misses a level
    /// another one drives.
    fn run(&mut self, step: &CoStep<'_>) -> std::result::Result<(), SpiceError> {
        for b in &mut self.boards {
            b.wires.load(step, b.supply);
        }
        loop {
            let Some((k, t)) = self
                .boards
                .iter()
                .enumerate()
                .map(|(k, b)| (k, b.time()))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, t)| *t < step.t1)
            else {
                return Ok(());
            };
            let until = self
                .boards
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != k)
                .map(|(_, b)| b.could_act())
                .fold(step.t1, f64::min)
                .max(t);
            let Some(b) = self.boards.get_mut(k) else {
                return Ok(());
            };
            b.run(until)?;
            if std::mem::take(&mut b.wires.changed) {
                self.pending = Some(b.time());
                return Ok(());
            }
        }
    }

    fn next_change(&self) -> Option<f64> {
        self.pending
    }

    fn take_changes(&mut self) -> Vec<Resistance> {
        self.pending = None;
        for b in &mut self.boards {
            b.wires.apply();
        }
        self.boards.iter().flat_map(|b| b.wires.values()).collect()
    }
}

/// What a signal of a board's insides becomes: `Some(None)` is hidden,
/// `Some(Some(name))` a pin's half that adds to `name`, with its sign.
enum Shown {
    Keep,
    Hide,
    Pin(String, f64),
}

fn shown(name: &str, refs: &[String]) -> Shown {
    let Some((kind, inner)) = name.split_once('(') else {
        return Shown::Keep;
    };
    let Some(inner) = inner.strip_suffix(')') else {
        return Shown::Keep;
    };
    let Some(part) = refs
        .iter()
        .find_map(|r| inner.strip_prefix(r.as_str())?.strip_prefix('.'))
    else {
        return Shown::Keep;
    };
    match (part.rsplit_once('.'), kind) {
        (Some((_, "src")), _) => Shown::Hide,
        (Some((_, "h")), "i") => Shown::Pin(format!("i({})", inner.trim_end_matches(".h")), 1.0),
        (Some((_, "l")), "i") => Shown::Pin(format!("i({})", inner.trim_end_matches(".l")), -1.0),
        _ => Shown::Keep,
    }
}

/// Replaces the signals of the boards' inner elements by one current per
/// pin, `i(u1.d13)`: positive out of the pin, into the circuit.
pub(crate) fn tidy(sch: &Schematic, signals: &mut BTreeMap<String, Vec<f64>>) {
    let refs = references(sch);
    if refs.is_empty() {
        return;
    }
    let mut pins: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    signals.retain(|name, values| match shown(name, &refs) {
        Shown::Keep => true,
        Shown::Hide => false,
        Shown::Pin(pin, sign) => {
            let sum = pins.entry(pin).or_insert_with(|| vec![0.0; values.len()]);
            for (s, v) in sum.iter_mut().zip(values.iter()) {
                *s += sign * v;
            }
            false
        }
    });
    signals.append(&mut pins);
}

/// [`tidy`] for results without a time axis, where the pins are at rest:
/// leaves the boards' inner signals out. With `bare`, the keys are the
/// element names of currents, without `i(...)`.
pub(crate) fn hide_inside<T>(sch: &Schematic, signals: &mut BTreeMap<String, T>, bare: bool) {
    let refs = references(sch);
    signals.retain(|name, _| {
        let kept = if bare {
            shown(&format!("i({name})"), &refs)
        } else {
            shown(name, &refs)
        };
        matches!(kept, Shown::Keep)
    });
}

/// [`hide_inside`] for node voltages by node name.
pub(crate) fn hide_nodes<T>(sch: &Schematic, nodes: &mut BTreeMap<String, T>) {
    let refs = references(sch);
    nodes.retain(|name, _| matches!(shown(&format!("v({name})"), &refs), Shown::Keep));
}

fn references(sch: &Schematic) -> Vec<String> {
    parts(sch)
        .map(|c| c.reference.to_ascii_lowercase())
        .collect()
}
