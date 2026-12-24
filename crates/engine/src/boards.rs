//! The microcontroller boards on the schematic, Arduino Uno (D46) and Blue
//! Pill (D57): the chip runs the part's program while the circuit around it
//! is simulated.
//!
//! Every wired pin is two resistors, one to the chip's supply and one to
//! the board's ground: the output transistors, the pull-up or pull-down, or
//! both off. The CPU reads the node voltages the solver finds and sets the
//! resistances (see [`cc_spice_core::cosim`]), so a pin sags under load, a
//! pin fights another driver and a pull-up divides with a sensor as on the
//! board. Outside a transient (`.op`, `.dc`, `.ac`) the chip is held in
//! reset: all pins are inputs.

use crate::commands::mcu::{Build, CLOCK_HZ, Chip, ChipKind, build_chip, drive_name, errors_text};
use crate::parts::inside;
use crate::{EngineError, Result};
use cc_doc::{Component, ComponentKind, Program, Schematic};
use cc_mcu_vsm::bridge::Thresholds;
use cc_mcu_vsm::stm32f1::io;
use cc_mcu_vsm::{Logic, PinBus, PinDrive, PinId, Processor};
use cc_spice_core::{
    Circuit, CoDevices, CoStep, ElementKind, NodeId, Resistance, SpiceError, Waveform,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Nominal supply from USB (V), and the resistance of cable and fuse (Ω).
pub const SUPPLY: f64 = 5.0;
pub const SUPPLY_OHMS: f64 = 0.1;
/// The 3.3 V regulator and its output resistance (Ω).
pub const SUPPLY_3V3: f64 = 3.3;
pub const SUPPLY_3V3_OHMS: f64 = 0.5;
/// A transistor that is off (Ω): 5 nA of leakage.
pub const OFF_OHMS: f64 = 1e9;
/// Most boards with a program in one simulation.
pub const MAX_BOARDS: usize = 16;
/// Pin numbers of a chip are below this.
const PINS: usize = 48;

/// The electrical side of a board and the names of its pins.
#[derive(Debug)]
struct Spec {
    /// The board as messages call it.
    name: &'static str,
    chip: ChipKind,
    /// The supply its pins work at: the element and node `5v` or `3v3`.
    rail: &'static str,
    /// The nominal voltage of that supply (V).
    volts: f64,
    /// On-resistance of an output transistor (Ω).
    pin_ohms: f64,
    /// Pull-up and pull-down resistors (Ω).
    pull_ohms: f64,
    thresholds: fn(f64) -> Thresholds,
    /// How far a pin may go below ground and above its supply (V).
    margin: f64,
    /// The pin of the board's own LED and what lights it.
    led: (PinId, PinDrive),
    /// Longest stretch one transient may simulate with a program (s): about
    /// 1.5 billion clock cycles at the chip's highest speed.
    max_seconds: f64,
}

/// The output transistors lose about 0.5 V at 20 mA, the typical curve of
/// the ATmega328P datasheet, which also gives 20 to 50 kΩ for the pull-up
/// and 0.5 V beyond the supplies as the absolute maximum.
static UNO: Spec = Spec {
    name: "Arduino Uno",
    chip: ChipKind::Atmega328p,
    rail: "5v",
    volts: SUPPLY,
    pin_ohms: 25.0,
    pull_ohms: 35e3,
    thresholds: Thresholds::cmos,
    margin: 0.5,
    led: (PinId(5), PinDrive::High),
    max_seconds: 100.0,
};

/// STM32F103x8 datasheet (ST DS5319), I/O port characteristics: at most
/// 0.4 V lost at 8 mA, pull-ups and pull-downs of 30 to 50 kΩ, inputs up to
/// 0.3 V beyond the supply unless they are 5 V tolerant.
static BLUE_PILL: Spec = Spec {
    name: "Blue Pill",
    chip: ChipKind::Stm32f103c8,
    rail: "3v3",
    volts: SUPPLY_3V3,
    pin_ohms: 50.0,
    pull_ohms: 40e3,
    thresholds: Thresholds::stm32,
    margin: 0.3,
    led: (PinId(45), PinDrive::Low),
    max_seconds: 20.0,
};

/// Highest voltage at a 5 V tolerant input of the STM32 (V).
const TOLERANT_MAX: f64 = 5.5;

fn spec_of(kind: ComponentKind) -> Option<&'static Spec> {
    match kind {
        ComponentKind::ArduinoUno => Some(&UNO),
        ComponentKind::BluePill => Some(&BLUE_PILL),
        _ => None,
    }
}

/// The I/O pins of a board by their names on the part, with the chip's
/// pins.
fn pins_of(kind: ComponentKind) -> impl Iterator<Item = (&'static str, PinId)> {
    kind.pins()
        .iter()
        .filter_map(move |name| Some((*name, chip_pin(kind, name)?)))
}

fn chip_pin(kind: ComponentKind, name: &str) -> Option<PinId> {
    if kind == ComponentKind::BluePill {
        return io::pin_by_name(name);
    }
    // D0 to D7 = PD0 to PD7, D8 to D13 = PB0 to PB5, A0 to A5 = PC0 to PC5;
    // the chip's pins are numbered from PB0, 8 to a port.
    let number = |head: char| name.strip_prefix(head)?.parse::<u16>().ok();
    match (number('D'), number('A')) {
        (Some(d @ 0..=7), _) => Some(PinId(16 + d)),
        (Some(d @ 8..=13), _) => Some(PinId(d - 8)),
        (_, Some(a @ 0..=5)) => Some(PinId(8 + a)),
        _ => None,
    }
}

/// Whether a pin of the STM32F103C8 takes 5 V (type FT in the pin table of
/// its datasheet).
fn takes_five_volts(kind: ComponentKind, pin: PinId) -> bool {
    kind == ComponentKind::BluePill && matches!(pin.0, 8..=15 | 18..=20 | 22..=31)
}

/// The microcontroller boards of a schematic.
pub fn parts(sch: &Schematic) -> impl Iterator<Item = &Component> {
    sch.components.values().filter(|c| c.kind.takes_program())
}

/// A board's name in messages: `U1 (Blue Pill)`.
pub(crate) fn describe(c: &Component) -> String {
    let name = spec_of(c.kind).map_or("microcontroller", |s| s.name);
    format!("{} ({name})", c.reference)
}

/// Adds the board's elements: the supplies and the wired pins, at rest.
pub(crate) fn add(
    circuit: &mut Circuit,
    c: &Component,
    net: &dyn Fn(&str) -> Result<String>,
    optional: &dyn Fn(&str) -> Result<Option<String>>,
) -> Result<()> {
    let Some(spec) = spec_of(c.kind) else {
        return Ok(());
    };
    let gnd = net("GND")?;
    let mut rail = None;
    for (tag, pin, volts, ohms) in [
        ("5v", "5V", SUPPLY, SUPPLY_OHMS),
        ("3v3", "3V3", SUPPLY_3V3, SUPPLY_3V3_OHMS),
    ] {
        // The supply of the pins is there even when nothing is wired to it.
        let out = match optional(pin)? {
            Some(out) => out,
            None if tag == spec.rail => inside(c, tag),
            None => continue,
        };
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
        circuit.add_between(&name, ElementKind::Resistor { ohms }, &source, &out)?;
        if tag == spec.rail {
            rail = Some(out);
        }
    }
    let Some(rail) = rail else { return Ok(()) };
    for (name, _) in pins_of(c.kind) {
        let Some(pin) = optional(name)? else { continue };
        let low = name.to_ascii_lowercase();
        let off = ElementKind::Resistor { ohms: OFF_OHMS };
        circuit.add_between(&inside(c, &format!("{low}.h")), off.clone(), &rail, &pin)?;
        circuit.add_between(&inside(c, &format!("{low}.l")), off, &pin, &gnd)?;
    }
    Ok(())
}

/// Resistances to the supply and to ground of a pin driven with `d`.
fn resistances(spec: &Spec, d: PinDrive) -> (f64, f64) {
    match d {
        PinDrive::High => (spec.pin_ohms, OFF_OHMS),
        PinDrive::Low => (OFF_OHMS, spec.pin_ohms),
        PinDrive::PullUp => (spec.pull_ohms, OFF_OHMS),
        PinDrive::PullDown => (OFF_OHMS, spec.pull_ohms),
        PinDrive::HighZ => (OFF_OHMS, OFF_OHMS),
    }
}

/// A voltage beyond what a pin takes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Beyond {
    volts: f64,
    limit: f64,
}

/// A wired pin.
#[derive(Debug, Clone)]
struct Wire {
    name: &'static str,
    pin: PinId,
    node: NodeId,
    /// Element indices of its resistors to the supply and to ground.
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
    five_volts: bool,
    /// The farthest the pin has been beyond its limits.
    beyond: Option<Beyond>,
}

impl Wire {
    /// Keeps the voltage at the start of a step if it is beyond what the
    /// pin takes at the supply `vcc`.
    fn check(&mut self, vcc: f64, margin: f64) {
        let top = if self.five_volts {
            TOLERANT_MAX
        } else {
            vcc + margin
        };
        let limit = if self.v0 > top {
            top
        } else if self.v0 < -margin {
            -margin
        } else {
            return;
        };
        let by = |b: &Beyond| (b.volts - b.limit).abs();
        let now = Beyond {
            volts: self.v0,
            limit,
        };
        if self.beyond.is_none_or(|b| by(&b) < by(&now)) {
            self.beyond = Some(now);
        }
    }
}

/// The pins as the CPU sees them: a [`PinBus`] over the solver's nodes.
#[derive(Debug, Clone)]
struct Wires {
    spec: &'static Spec,
    wires: Vec<Wire>,
    /// Pin number → its place in `wires`.
    places: [Option<u8>; PINS],
    drives: [PinDrive; PINS],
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
    /// Time the board's LED was lit in total, and when it last went on.
    led_on: f64,
    led_since: Option<f64>,
}

impl Wires {
    fn new(spec: &'static Spec) -> Self {
        Self {
            spec,
            wires: Vec::new(),
            places: [None; PINS],
            drives: [PinDrive::HighZ; PINS],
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

    fn wire(&self, pin: PinId) -> Option<&Wire> {
        let place = (*self.places.get(usize::from(pin.0))?)?;
        self.wires.get(usize::from(place))
    }

    /// Takes the wires of a new circuit.
    fn connect(&mut self, wires: Vec<Wire>) {
        self.places = [None; PINS];
        for (w, k) in wires.iter().zip(0u8..) {
            if let Some(place) = self.places.get_mut(usize::from(w.pin.0)) {
                *place = Some(k);
            }
        }
        self.wires = wires;
        self.next_flip = None;
        self.revision += 1;
    }

    /// Takes the voltages of a new analog step. The nodes' line may cross
    /// a threshold once per pin.
    fn load(&mut self, step: &CoStep<'_>, supply: (NodeId, NodeId)) {
        (self.t0, self.t1) = (step.t0, step.t1);
        let (g0, g1) = step.voltage(supply.1);
        let (s0, s1) = step.voltage(supply.0);
        let th = (self.spec.thresholds)(s1 - g1);
        let span = step.t1 - step.t0;
        for w in &mut self.wires {
            let (v0, v1) = step.voltage(w.node);
            (w.v0, w.v1) = (v0 - g0, v1 - g1);
            w.check(s0 - g0, self.spec.margin);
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
            .filter_map(|w| w.flip)
            .min_by(f64::total_cmp);
    }

    /// Moves the CPU's present on, flipping the levels passed.
    fn set_now(&mut self, t: f64) {
        self.now = t;
        if self.next_flip.is_some_and(|f| f <= t) {
            for w in &mut self.wires {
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
        for w in &mut self.wires {
            let d = self.drives.get(usize::from(w.pin.0)).copied();
            w.set = resistances(self.spec, d.unwrap_or(PinDrive::HighZ));
        }
    }

    /// The resistances of every pin as last applied.
    fn values(&self) -> impl Iterator<Item = Resistance> {
        self.wires
            .iter()
            .flat_map(|w| [(w.up, w.set.0), (w.down, w.set.1)])
    }

    /// The time the LED was lit up to `t`.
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
        let (led, lit) = self.spec.led;
        if pin == led {
            if drive == lit {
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
            (None, PinDrive::High | PinDrive::PullUp) => self.spec.volts,
            (None, PinDrive::Low | PinDrive::PullDown) => 0.0,
            (None, PinDrive::HighZ) => self.spec.volts / 2.0,
        }
    }

    fn revision(&self) -> Option<u64> {
        Some(self.revision)
    }
}

/// Time (s) ↔ clock cycles of a chip whose program may change its clock.
#[derive(Debug, Clone, Copy)]
struct Clock {
    hz: u64,
    /// The time and cycle the clock last changed at.
    time: f64,
    cycle: u64,
}

impl Clock {
    fn seconds(&self, cycle: u64) -> f64 {
        self.time + cycle.saturating_sub(self.cycle) as f64 / self.hz as f64
    }

    /// The first cycle that is not before `t`.
    fn cycle_at(&self, t: f64) -> u64 {
        let n = ((t - self.time) * self.hz as f64).ceil();
        self.cycle.saturating_add(n as u64)
    }

    /// Takes over a new clock frequency; returns whether there is one.
    fn follow(&mut self, cpu: &(impl Processor + ?Sized)) -> bool {
        let hz = cpu.clock_hz();
        if hz == self.hz || hz == 0 {
            return false;
        }
        *self = Self {
            hz,
            time: cpu.time().as_seconds(),
            cycle: cpu.cycles(),
        };
        true
    }
}

/// Runs a chip until `until`, at least one instruction; stops where a wired
/// pin is driven differently. A sleeping CPU skips ahead, but never past a
/// level change at a pin.
fn run_chip(
    cpu: &mut impl Processor,
    wires: &mut Wires,
    clock: &mut Clock,
    until: f64,
) -> cc_mcu_vsm::Result<()> {
    let mut end = clock.cycle_at(until);
    loop {
        let was_sleeping = cpu.is_sleeping();
        wires.set_now(clock.seconds(cpu.cycles()));
        cpu.step_lazy(wires)?;
        // A breakpoint does nothing without a debugger.
        cpu.take_break();
        if was_sleeping && cpu.is_sleeping() && !wires.changed {
            if clock.follow(cpu) {
                end = clock.cycle_at(until);
            }
            let to = wires.next_flip.map_or(end, |f| end.min(clock.cycle_at(f)));
            let n = to.saturating_sub(cpu.cycles()).min(cpu.next_event());
            if n > 0 {
                wires.set_now(clock.seconds(cpu.cycles() + n));
                cpu.idle(n, wires);
            }
        }
        if clock.follow(cpu) {
            end = clock.cycle_at(until);
        }
        if wires.changed || cpu.cycles() >= end {
            return Ok(());
        }
    }
}

/// One board with a program.
#[derive(Debug, Clone)]
struct Board {
    kind: ComponentKind,
    reference: String,
    program: Program,
    cpu: Chip,
    clock: Clock,
    wires: Wires,
    /// Nodes of the pins' supply and of the ground.
    supply: (NodeId, NodeId),
    /// The LED's time lit and the time of the last report.
    led_seen: (f64, f64),
}

impl Board {
    fn time(&self) -> f64 {
        self.clock.seconds(self.cpu.processor().cycles())
    }

    /// The next time this board could change a pin, were its inputs to
    /// stay: now, or for a sleeping CPU its next peripheral event or level
    /// change.
    fn could_act(&self) -> f64 {
        let cpu = self.cpu.processor();
        if cpu.is_sleeping() {
            self.clock
                .seconds(cpu.cycles().saturating_add(cpu.next_event()))
                .min(self.wires.next_flip.unwrap_or(f64::INFINITY))
        } else {
            self.time()
        }
    }

    fn run(&mut self, until: f64) -> std::result::Result<(), SpiceError> {
        // One copy of the loop for each chip: it runs for every instruction.
        match &mut self.cpu {
            Chip::Avr(c) => run_chip(c.as_mut(), &mut self.wires, &mut self.clock, until),
            Chip::Stm32(c) => run_chip(c.as_mut(), &mut self.wires, &mut self.clock, until),
        }
        .map_err(|e| SpiceError::Device(format!("{}: {e}", self.reference)))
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
            let (Some(program), Some(spec)) = (&c.program, spec_of(c.kind)) else {
                continue;
            };
            if boards.len() >= MAX_BOARDS {
                return Err(EngineError::Unsupported(format!(
                    "more than {MAX_BOARDS} microcontroller boards with a program"
                )));
            }
            let bad = |m: String| EngineError::InvalidParams(format!("{}: {m}", c.reference));
            let cpu = match build_chip(spec.chip, program, CLOCK_HZ)
                .map_err(|e| bad(format!("the program cannot be loaded: {e}")))?
            {
                Build::Chip(cpu, _, _) => cpu,
                Build::Errors(e) => {
                    return Err(bad(format!("the program has errors: {}", errors_text(&e))));
                }
            };
            boards.push(Board {
                kind: c.kind,
                reference: c.reference.clone(),
                program: program.clone(),
                clock: Clock {
                    hz: cpu.processor().clock_hz().max(1),
                    time: 0.0,
                    cycle: 0,
                },
                cpu,
                wires: Wires::new(spec),
                supply: (NodeId::GROUND, NodeId::GROUND),
                led_seen: (0.0, 0.0),
            });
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
            .map(|b| (b.kind, b.reference.as_str(), &b.program))
            .eq(parts(sch)
                .filter_map(|c| Some((c.kind, c.reference.as_str(), c.program.as_ref()?))))
    }

    /// Refuses transients too long to run the programs through.
    pub fn check_length(&self, seconds: f64) -> Result<()> {
        for b in &self.boards {
            let Spec {
                name, max_seconds, ..
            } = b.wires.spec;
            if seconds > *max_seconds {
                return Err(EngineError::Unsupported(format!(
                    "a transient of {seconds} s with a program on {} ({name}): at most \
                     {max_seconds} s",
                    b.reference
                )));
            }
        }
        Ok(())
    }

    /// Sends text to a board's serial port (from 0; the one in use when it
    /// names none). Returns how many bytes wait there.
    pub fn serial_send(&mut self, reference: &str, port: Option<u8>, text: &str) -> Result<usize> {
        let b = self
            .boards
            .iter_mut()
            .find(|b| b.reference == reference)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "{reference:?} is not a microcontroller board with a program in the live \
                     simulation"
                ))
            })?;
        b.cpu
            .receive(port, text.as_bytes())
            .map_err(|e| EngineError::InvalidParams(format!("{reference}: {e}")))
    }

    /// What each board shows since the last report: its serial output, how
    /// long its LED was on (0..1), what drives each pin, and slips: the
    /// program's (`notes`) and voltages a pin does not take (`beyond`).
    pub fn report(&mut self) -> Map<String, Value> {
        let mut out = Map::new();
        for b in &mut self.boards {
            let (serial, serials) = b.cpu.take_sent();
            let now = b.time();
            let on = b.wires.led_time(now);
            let (on0, t0) = std::mem::replace(&mut b.led_seen, (on, now));
            let level = if now > t0 {
                ((on - on0) / (now - t0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pins: Map<String, Value> = pins_of(b.kind)
                .map(|(name, pin)| (name.to_owned(), json!(drive_name(b.cpu.drive(pin)))))
                .collect();
            let beyond: Vec<Value> = b
                .wires
                .wires
                .iter()
                .filter_map(|w| Some((w.name, w.beyond?)))
                .map(|(pin, b)| json!({ "pin": pin, "volts": b.volts, "limit": b.limit }))
                .collect();
            let cpu = b.cpu.processor();
            let mut show = json!({
                "kind": b.kind.as_str(),
                "serial": serial,
                "level": level,
                "pins": pins,
                "cycles": cpu.cycles(),
                "clock_hz": cpu.clock_hz(),
                "sleeping": cpu.is_sleeping(),
                "notes": b.cpu.notes(),
                "beyond": beyond,
            });
            if let (Value::Object(m), Some(serials)) = (&mut show, serials) {
                m.insert("serials".into(), Value::Object(serials));
            }
            out.insert(b.reference.clone(), show);
        }
        out
    }
}

impl CoDevices for Boards {
    fn attach(&mut self, c: &Circuit) -> std::result::Result<Vec<Resistance>, SpiceError> {
        let nodes = |name: &str| {
            c.element(name).map(|e| e.nodes).ok_or_else(|| {
                SpiceError::InvalidCircuit(format!("microcontroller element {name} is missing"))
            })
        };
        let mut out = Vec::new();
        for b in &mut self.boards {
            let r = b.reference.to_ascii_lowercase();
            let rail = b.wires.spec.rail;
            b.supply = (
                nodes(&format!("{r}.{rail}"))?.1,
                nodes(&format!("{r}.{rail}.src"))?.1,
            );
            let mut wires = Vec::new();
            for (name, pin) in pins_of(b.kind) {
                let low = name.to_ascii_lowercase();
                let (h, l) = (format!("{r}.{low}.h"), format!("{r}.{low}.l"));
                let (Some(up), Some(down)) = (c.element_index(&h), c.element_index(&l)) else {
                    continue;
                };
                let old = b.wires.wire(pin);
                wires.push(Wire {
                    name,
                    pin,
                    node: nodes(&l)?.0,
                    up,
                    down,
                    v0: old.map_or(0.0, |w| w.v0),
                    v1: old.map_or(0.0, |w| w.v1),
                    high: old.is_some_and(|w| w.high),
                    flip: None,
                    set: old.map_or((OFF_OHMS, OFF_OHMS), |w| w.set),
                    five_volts: takes_five_volts(b.kind, pin),
                    beyond: old.and_then(|w| w.beyond),
                });
            }
            b.wires.connect(wires);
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
