//! The ATmega328P (Arduino Uno chip): assembling programs, running them
//! headless, and a session microcontroller that is stepped, reset and fed
//! pin levels (for the UI's microcontroller tab).

use super::to_json;
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_mcu_vsm::avr::asm::{self, AsmError, Program};
use cc_mcu_vsm::avr::{self, Atmega328p, FLASH_WORDS, io};
use cc_mcu_vsm::hex::{parse_intel_hex, write_intel_hex};
use cc_mcu_vsm::pins::DigitalPins;
use cc_mcu_vsm::{ClockedDevice, Logic, PinBus, PinDrive, PinId};
use serde_json::{Map, Value, json};

/// Default clock: the Arduino Uno's 16 MHz crystal.
pub const CLOCK_HZ: u64 = 16_000_000;
/// Most cycles one run or step may take (6.25 s at 16 MHz).
pub const MAX_CYCLES: u64 = 100_000_000;
const DEFAULT_RUN_CYCLES: u64 = 1_000_000;
const MAX_CHANGES: usize = 100_000;
const MAX_INPUTS: usize = 10_000;

/// The blink program of the guide's microcontroller exercise (exercise 25;
/// the UI's first example has the same code with translated comments):
/// the LED toggles every 4 112 714 cycles, 257.04 ms at 16 MHz.
pub const BLINK_ASM: &str = "; Arduino Uno: the LED on pin 13 (PB5) blinks
        sbi DDRB, DDB5      ; PB5 is an output
loop:
        sbi PINB, PINB5     ; toggle the LED
        rcall wait          ; wait about a quarter of a second
        rjmp loop

wait:                       ; three nested loops
        ldi r18, 21
w3:     ldi r17, 255
w2:     ldi r16, 255
w1:     dec r16             ; 1 cycle
        brne w1             ; 2 cycles (1 the last time)
        dec r17
        brne w2
        dec r18
        brne w3
        ret
";

/// A microcontroller kept in the session.
#[derive(Debug, Clone)]
pub struct McuRun {
    pub cpu: Atmega328p,
    pub pins: DigitalPins,
    /// Word address → source line, when loaded from assembly.
    pub lines: Vec<(u16, usize)>,
    /// The fault that stopped the program, until a reset.
    pub fault: Option<String>,
    /// Pin changes already reported.
    seen: usize,
}

impl McuRun {
    fn new(cpu: Atmega328p, lines: Vec<(u16, usize)>) -> Self {
        Self {
            cpu,
            pins: DigitalPins::new(5.0, MAX_CHANGES),
            lines,
            fault: None,
            seen: 0,
        }
    }
}

fn source_schema() -> Value {
    json!({ "type": "string", "maxLength": asm::MAX_SOURCE })
}

fn hex_schema() -> Value {
    json!({ "type": "string", "maxLength": 1 << 21 })
}

fn level_schema() -> Value {
    json!({ "type": "string", "enum": ["high", "low", "float"] })
}

pub fn specs() -> Vec<CommandSpec> {
    let program = json!({
        "source": source_schema(),
        "hex": hex_schema(),
        "clock_hz": { "type": "integer", "minimum": 1000, "maximum": 32_000_000 }
    });
    let mut run_props = program.as_object().cloned().unwrap_or_default();
    run_props.insert(
        "max_cycles".into(),
        json!({ "type": "integer", "minimum": 1, "maximum": MAX_CYCLES }),
    );
    run_props.insert("until_break".into(), json!({ "type": "boolean" }));
    run_props.insert(
        "inputs".into(),
        json!({
            "type": "array", "maxItems": MAX_INPUTS,
            "items": {
                "type": "object", "required": ["pin", "at_us", "level"],
                "properties": {
                    "pin": { "type": "string", "maxLength": 8 },
                    "at_us": { "type": "number", "minimum": 0, "maximum": 1e9 },
                    "level": level_schema()
                },
                "additionalProperties": false
            }
        }),
    );
    run_props.insert("memory".into(), memory_schema());
    vec![
        CommandSpec {
            id: "mcu.assemble",
            category: "mcu",
            summary: "Assemble an ATmega328P (Arduino Uno) program written in AVR assembly (Atmel syntax: labels, .org/.equ/.def/.db/.dw, register names like PORTB and bit names like PB5; code addresses in words). Returns the program as Intel HEX (to flash a real board), the listing and labels, or every error with its line.",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["source"],
                "properties": { "source": source_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ok": { "type": "boolean" }, "errors": { "type": "array" }, "hex": { "type": "string" }, "words": { "type": "integer" } } }),
            handler: assemble,
        },
        CommandSpec {
            id: "mcu.disassemble",
            category: "mcu",
            summary: "List the instructions of an ATmega328P program given as Intel HEX (or assembly `source`), with word and byte addresses.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "source": source_schema(), "hex": hex_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "lines": { "type": "array" } } }),
            handler: disassemble,
        },
        CommandSpec {
            id: "mcu.run",
            category: "mcu",
            summary: "Run an ATmega328P program (assembly `source` or Intel `hex`) on its own, without a circuit, from reset: until a BREAK instruction (default), `max_cycles` (default 1 000 000 = 62.5 ms at 16 MHz), a sleep nothing can wake, or a fault. `inputs` apply pin levels at given times (a button on PD2 at 100 µs: {\"pin\": \"PD2\", \"at_us\": 100, \"level\": \"low\"}). Returns registers, flags, ports, pin drives and every pin change with its time.",
            mutates: false,
            input_schema: json!({ "type": "object", "properties": run_props, "additionalProperties": false }),
            output_schema: json!({ "type": "object", "properties": { "stop": { "type": "string" }, "cycles": { "type": "integer" }, "registers": { "type": "array" }, "changes": { "type": "array" } } }),
            handler: run,
        },
        CommandSpec {
            id: "mcu.load",
            category: "mcu",
            summary: "Load a program (assembly `source` or Intel `hex`) into the session's ATmega328P and reset it, for mcu.step. Assembly errors are listed with their lines and nothing is loaded.",
            mutates: false,
            input_schema: json!({ "type": "object", "properties": program, "additionalProperties": false }),
            output_schema: json!({ "type": "object", "properties": { "ok": { "type": "boolean" }, "errors": { "type": "array" } } }),
            handler: load,
        },
        CommandSpec {
            id: "mcu.step",
            category: "mcu",
            summary: "Run the session's microcontroller for `instructions` (default 1) or `cycles`, stopping early at a BREAK, a fault, or a sleep that nothing can end (interrupts disabled; with `instructions`, any sleep). A sleeping chip with interrupts enabled sleeps out `cycles`, since mcu.set_input may wake it later. Returns its state and the pin changes since the last step.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "instructions": { "type": "integer", "minimum": 1, "maximum": MAX_CYCLES },
                    "cycles": { "type": "integer", "minimum": 1, "maximum": MAX_CYCLES },
                    "memory": memory_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "stop": { "type": "string" }, "pc": { "type": "integer" } } }),
            handler: step,
        },
        CommandSpec {
            id: "mcu.set_input",
            category: "mcu",
            summary: "Apply a level to a pin of the session's microcontroller from outside, as a button or another chip would (\"float\" lets it float again).",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["pin", "level"],
                "properties": { "pin": { "type": "string", "maxLength": 8 }, "level": level_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: set_input,
        },
        CommandSpec {
            id: "mcu.state",
            category: "mcu",
            summary: "The session microcontroller's registers, flags, stack pointer, ports, pin drives and next instruction; `memory` adds a range of data memory.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "memory": memory_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: state,
        },
        CommandSpec {
            id: "mcu.reset",
            category: "mcu",
            summary: "Reset the session's microcontroller: registers, memory and pins as at power-on, the program kept.",
            mutates: false,
            input_schema: json!({ "type": "object", "additionalProperties": false }),
            output_schema: json!({ "type": "object" }),
            handler: reset,
        },
    ]
}

fn memory_schema() -> Value {
    json!({
        "type": "object", "required": ["from", "count"],
        "properties": {
            "from": { "type": "integer", "minimum": 0, "maximum": io::RAMEND },
            "count": { "type": "integer", "minimum": 1, "maximum": 2304 }
        },
        "additionalProperties": false
    })
}

fn errors_json(errors: &[AsmError]) -> Value {
    Value::Array(
        errors
            .iter()
            .map(|e| json!({ "line": e.line, "message": e.message }))
            .collect(),
    )
}

fn errors_text(errors: &[AsmError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

fn words_to_bytes(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The program of `source` or `hex`: words and, for assembly, its line map.
enum Loaded {
    Program(Vec<u16>, Vec<(u16, usize)>),
    Errors(Vec<AsmError>),
}

fn program(p: &Value) -> Result<Loaded> {
    let source = p.get("source").and_then(Value::as_str);
    let hex = p.get("hex").and_then(Value::as_str);
    match (source, hex) {
        (Some(s), None) => Ok(match asm::assemble(s) {
            Ok(Program { words, listing, .. }) => {
                let lines = listing.iter().map(|l| (l.address, l.line)).collect();
                Loaded::Program(words, lines)
            }
            Err(e) => Loaded::Errors(e),
        }),
        (None, Some(h)) => {
            let image =
                parse_intel_hex(h).map_err(|e| EngineError::InvalidParams(e.to_string()))?;
            if image.len() > FLASH_WORDS * 2 {
                return Err(EngineError::InvalidParams(format!(
                    "the image of {} bytes does not fit in the 32 KiB flash",
                    image.len()
                )));
            }
            let words = image
                .chunks(2)
                .map(|c| {
                    u16::from_le_bytes([
                        c.first().copied().unwrap_or(0xFF),
                        c.get(1).copied().unwrap_or(0xFF),
                    ])
                })
                .collect();
            Ok(Loaded::Program(words, Vec::new()))
        }
        _ => Err(EngineError::InvalidParams(
            "give the program as `source` (assembly) or `hex` (Intel HEX), one of them".into(),
        )),
    }
}

fn clock(p: &Value) -> u64 {
    p.get("clock_hz")
        .and_then(Value::as_u64)
        .unwrap_or(CLOCK_HZ)
}

fn level(p: &Value) -> Result<Logic> {
    match p.get("level").and_then(Value::as_str) {
        Some("high") => Ok(Logic::High),
        Some("low") => Ok(Logic::Low),
        Some("float") => Ok(Logic::Unknown),
        _ => Err(EngineError::InvalidParams(
            "level must be \"high\", \"low\" or \"float\"".into(),
        )),
    }
}

fn pin(p: &Value) -> Result<PinId> {
    let name = p.get("pin").and_then(Value::as_str).unwrap_or_default();
    avr::pin_by_name(name).ok_or_else(|| {
        EngineError::InvalidParams(format!(
            "no general I/O pin {name:?} (PB0..PB5, PC0..PC5, PD0..PD7)"
        ))
    })
}

fn assemble(_: &mut Session, p: &Value) -> Result<Value> {
    let source = super::str_param(p, "source")?;
    Ok(match asm::assemble(source) {
        Ok(prog) => {
            let listing: Vec<Value> = prog
                .listing
                .iter()
                .map(|l| {
                    let words: Vec<String> = l.words.iter().map(|w| format!("{w:04x}")).collect();
                    json!({ "line": l.line, "address": l.address, "words": words })
                })
                .collect();
            json!({
                "ok": true,
                "errors": [],
                "words": prog.words.len(),
                "bytes": prog.words.len() * 2,
                "hex": write_intel_hex(&words_to_bytes(&prog.words)),
                "labels": prog.labels,
                "listing": listing,
            })
        }
        Err(errors) => json!({ "ok": false, "errors": errors_json(&errors) }),
    })
}

fn disassemble(_: &mut Session, p: &Value) -> Result<Value> {
    let words = match program(p)? {
        Loaded::Program(w, _) => w,
        Loaded::Errors(e) => return Err(EngineError::InvalidParams(errors_text(&e))),
    };
    let used = words
        .iter()
        .rposition(|w| *w != 0xFFFF)
        .map_or(0, |k| k + 1);
    let lines: Vec<Value> = asm::disassemble(words.get(..used).unwrap_or(&[]))
        .into_iter()
        .map(|(a, text)| json!({ "address": a, "byte_address": u32::from(a) * 2, "text": text }))
        .collect();
    Ok(json!({ "lines": lines }))
}

fn drive_name(d: PinDrive) -> &'static str {
    match d {
        PinDrive::High => "high",
        PinDrive::Low => "low",
        PinDrive::PullUp => "pullup",
        PinDrive::HighZ => "input",
    }
}

fn logic_name(l: Logic) -> &'static str {
    match l {
        Logic::High => "high",
        Logic::Low => "low",
        Logic::Unknown => "float",
    }
}

fn gpio_pins() -> impl Iterator<Item = PinId> {
    (0..24u16)
        .map(PinId)
        .filter(|p| avr::pin_by_name(&avr::pin_name(*p)) == Some(*p))
}

/// The state of a microcontroller as JSON.
fn state_json(run: &McuRun, memory: Option<&Value>) -> Result<Value> {
    let c = &run.cpu;
    let mut out = Map::new();
    let us = |cycles: u64| cycles as f64 * 1e6 / c.clock_hz() as f64;
    out.insert("pc".into(), json!(c.pc()));
    out.insert("pc_bytes".into(), json!(u32::from(c.pc()) * 2));
    let line = run
        .lines
        .iter()
        .find(|(a, _)| *a == c.pc())
        .map(|(_, l)| *l);
    out.insert("line".into(), json!(line));
    let w = c.flash_word(c.pc());
    let next = c.flash_word(c.pc().wrapping_add(1));
    let text = cc_mcu_vsm::avr::instr::Instr::decode(w, next)
        .map_or_else(|| format!(".dw 0x{w:04x}"), |i| i.to_string());
    out.insert("next".into(), json!(text));
    out.insert("sp".into(), json!(c.sp()));
    let sreg = c.sreg();
    out.insert("sreg".into(), json!(sreg));
    // I T H S V N Z C, a dash for each clear flag.
    let letters: String = ['I', 'T', 'H', 'S', 'V', 'N', 'Z', 'C']
        .iter()
        .zip((0..8).rev())
        .map(|(ch, k)| if sreg >> k & 1 != 0 { *ch } else { '-' })
        .collect();
    out.insert("flags".into(), json!(letters));
    out.insert("cycles".into(), json!(c.cycles()));
    out.insert("time_us".into(), json!(us(c.cycles())));
    out.insert("instructions".into(), json!(c.instructions()));
    out.insert("sleeping".into(), json!(c.is_sleeping()));
    let regs: Vec<u8> = (0..32).map(|r| c.reg(r)).collect();
    out.insert("registers".into(), to_json(&regs)?);
    let mut ports = Map::new();
    for (name, pin, ddr, port) in [
        ("B", io::PINB, io::DDRB, io::PORTB),
        ("C", io::PINC, io::DDRC, io::PORTC),
        ("D", io::PIND, io::DDRD, io::PORTD),
    ] {
        ports.insert(
            name.into(),
            json!({ "port": c.peek(port), "ddr": c.peek(ddr), "pin": c.peek(pin) }),
        );
    }
    out.insert("ports".into(), Value::Object(ports));
    let mut pins = Map::new();
    let mut levels = Map::new();
    for p in gpio_pins() {
        pins.insert(avr::pin_name(p), json!(drive_name(c.drive(p))));
        levels.insert(avr::pin_name(p), json!(logic_name(run.pins.read(p))));
    }
    out.insert("pins".into(), Value::Object(pins));
    out.insert("levels".into(), Value::Object(levels));
    if let Some(f) = &run.fault {
        out.insert("fault".into(), json!(f));
    }
    if let Some(m) = memory {
        let from = m.get("from").and_then(Value::as_u64).unwrap_or(0);
        let count = m.get("count").and_then(Value::as_u64).unwrap_or(0);
        let bytes: Vec<u8> = (from..from.saturating_add(count).min(u64::from(io::RAMEND) + 1))
            .map(|a| c.peek(a as u16))
            .collect();
        out.insert("memory".into(), json!({ "from": from, "bytes": bytes }));
    }
    Ok(Value::Object(out))
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Break,
    Limit,
    Sleep,
    Fault,
}

impl Ended {
    fn name(self) -> &'static str {
        match self {
            Ended::Break => "break",
            Ended::Limit => "limit",
            Ended::Sleep => "sleep",
            Ended::Fault => "fault",
        }
    }
}

/// Runs until `cycles` / `instructions` are used up, a BREAK (when
/// `until_break`), a sleep nothing can wake, or a fault. `inputs` are
/// (cycle, pin, level), sorted. With `wait_inputs` a sleeping chip with
/// interrupts enabled sleeps out the cycle budget (levels may still
/// come from outside, between calls) instead of stopping.
fn execute(
    run: &mut McuRun,
    max_cycles: u64,
    max_instructions: u64,
    until_break: bool,
    inputs: &[(u64, PinId, Logic)],
    wait_inputs: bool,
) -> Ended {
    if run.fault.is_some() {
        return Ended::Fault;
    }
    let start_cycles = run.cpu.cycles();
    let start_instr = run.cpu.instructions();
    let mut next_input = inputs
        .iter()
        .position(|(at, _, _)| *at >= start_cycles)
        .unwrap_or(inputs.len());
    loop {
        let now = run.cpu.cycles();
        while let Some((at, pin, level)) = inputs.get(next_input)
            && *at <= now
        {
            run.pins.set_input(*pin, *level);
            next_input += 1;
        }
        if now - start_cycles >= max_cycles
            || run.cpu.instructions() - start_instr >= max_instructions
        {
            return Ended::Limit;
        }
        let was_sleeping = run.cpu.is_sleeping();
        if let Err(e) = run.cpu.step(&mut run.pins) {
            run.fault = Some(e.to_string());
            return Ended::Fault;
        }
        run.pins.commit(run.cpu.cycles());
        if run.cpu.take_stop().is_some() && until_break {
            return Ended::Break;
        }
        if was_sleeping && run.cpu.is_sleeping() {
            // Nothing woke it: sleep on to the next input, if any.
            let end = start_cycles.saturating_add(max_cycles);
            let wakeable = run.cpu.sreg() >> avr::I & 1 != 0;
            match inputs.get(next_input) {
                Some((at, _, _)) => {
                    let to = (*at).min(end);
                    run.cpu.idle(to.saturating_sub(run.cpu.cycles()));
                }
                None if wait_inputs && wakeable && max_instructions == u64::MAX => {
                    run.cpu.idle(end.saturating_sub(run.cpu.cycles()));
                }
                None => return Ended::Sleep,
            }
        }
    }
}

fn changes_json(run: &mut McuRun) -> Value {
    let clock = run.cpu.clock_hz() as f64;
    let all = run.pins.changes();
    let new: Vec<Value> = all
        .iter()
        .skip(run.seen)
        .take(1000)
        .map(|ch| {
            json!({
                "cycle": ch.cycle,
                "t_us": ch.cycle as f64 * 1e6 / clock,
                "pin": avr::pin_name(ch.pin),
                "drive": drive_name(ch.drive),
            })
        })
        .collect();
    run.seen = all.len();
    Value::Array(new)
}

fn finish(run: &mut McuRun, ended: Ended, memory: Option<&Value>) -> Result<Value> {
    let mut out = state_json(run, memory)?;
    let changes = changes_json(run);
    if let Value::Object(m) = &mut out {
        m.insert("stop".into(), json!(ended.name()));
        m.insert("changes".into(), changes);
        m.insert("changes_dropped".into(), json!(run.pins.dropped()));
    }
    Ok(out)
}

fn run(_: &mut Session, p: &Value) -> Result<Value> {
    let (words, lines) = match program(p)? {
        Loaded::Program(w, l) => (w, l),
        Loaded::Errors(e) => return Err(EngineError::InvalidParams(errors_text(&e))),
    };
    let hz = clock(p);
    let cpu = Atmega328p::from_words(&words, hz)
        .map_err(|e| EngineError::InvalidParams(e.to_string()))?;
    let mut inputs = Vec::new();
    for item in p
        .get("inputs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let at_us = item.get("at_us").and_then(Value::as_f64).unwrap_or(0.0);
        if !(at_us.is_finite() && (0.0..=1e9).contains(&at_us)) {
            return Err(EngineError::InvalidParams("at_us must be 0..1e9 µs".into()));
        }
        let at = (at_us * hz as f64 / 1e6).round() as u64;
        inputs.push((at, pin(item)?, level(item)?));
    }
    inputs.sort_by_key(|(at, _, _)| *at);
    let max_cycles = p
        .get("max_cycles")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_RUN_CYCLES)
        .min(MAX_CYCLES);
    let until_break = p
        .get("until_break")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut r = McuRun::new(cpu, lines);
    let ended = execute(&mut r, max_cycles, u64::MAX, until_break, &inputs, false);
    finish(&mut r, ended, p.get("memory"))
}

fn load(s: &mut Session, p: &Value) -> Result<Value> {
    match program(p)? {
        Loaded::Errors(e) => Ok(json!({ "ok": false, "errors": errors_json(&e) })),
        Loaded::Program(words, lines) => {
            let cpu = Atmega328p::from_words(&words, clock(p))
                .map_err(|e| EngineError::InvalidParams(e.to_string()))?;
            let run = McuRun::new(cpu, lines);
            let mut out = state_json(&run, None)?;
            s.mcu = Some(Box::new(run));
            if let Value::Object(m) = &mut out {
                m.insert("ok".into(), json!(true));
                m.insert("errors".into(), json!([]));
                m.insert("words".into(), json!(words.len()));
            }
            Ok(out)
        }
    }
}

fn session_mcu(s: &mut Session) -> Result<&mut McuRun> {
    s.mcu.as_deref_mut().ok_or_else(|| {
        EngineError::InvalidParams("no program is loaded: run mcu.load first".into())
    })
}

fn step(s: &mut Session, p: &Value) -> Result<Value> {
    let run = session_mcu(s)?;
    let cycles = p.get("cycles").and_then(Value::as_u64);
    let instructions = p.get("instructions").and_then(Value::as_u64);
    let (max_cycles, max_instr) = match (cycles, instructions) {
        (Some(c), _) => (c.min(MAX_CYCLES), u64::MAX),
        (None, Some(i)) => (MAX_CYCLES, i.min(MAX_CYCLES)),
        (None, None) => (MAX_CYCLES, 1),
    };
    let ended = execute(run, max_cycles, max_instr, true, &[], true);
    finish(run, ended, p.get("memory"))
}

fn set_input(s: &mut Session, p: &Value) -> Result<Value> {
    let (pin, level) = (pin(p)?, level(p)?);
    let run = session_mcu(s)?;
    run.pins.set_input(pin, level);
    Ok(json!({ "pin": avr::pin_name(pin), "level": logic_name(run.pins.read(pin)) }))
}

fn state(s: &mut Session, p: &Value) -> Result<Value> {
    let memory = p.get("memory").cloned();
    let run = session_mcu(s)?;
    state_json(run, memory.as_ref())
}

fn reset(s: &mut Session, _: &Value) -> Result<Value> {
    let run = session_mcu(s)?;
    run.cpu.reset();
    run.fault = None;
    run.pins.reset_drives();
    run.seen = 0;
    state_json(run, None)
}
