//! The microcontroller tab: an ATmega328P (the Arduino Uno's chip) or an
//! STM32F103C8 (the Blue Pill's, see [`arm`]) programmed in assembly or
//! loaded from Intel HEX (shown disassembled). The source is assembled and loaded with `mcu.load`, run
//! one instruction at a time or in real time with `mcu.step`, its pins are
//! driven from outside with `mcu.set_input` (levels, and voltages for the
//! ADC), and a serial monitor talks to its USART with `mcu.serial_send`.
//! Registers, flags, ports, timers, PWM waves and the line about to run
//! come from the engine's answers; nothing here simulates.

mod arm;

use super::{CircuitCraftApp, LogLine, field};
use cc_engine::ChipKind;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Real-time speeds offered (1 = the chip's own clock).
const SPEEDS: [f64; 4] = [0.001, 0.01, 0.1, 1.0];
/// Clock of a chip that reports none, cycles per second.
const CLOCK: f64 = 16e6;

/// An example program: code and a translated comment per line.
struct Example {
    name: &'static str,
    lines: &'static [(&'static str, &'static str)],
}

/// Example programs. The blink, timer and ADC programs are the engine's
/// tested ones.
const EXAMPLES: [Example; 7] = [
    Example {
        name: "mcu.ex.blink",
        lines: &[
            ("", "mcu.ex.blink.c0"),
            ("        sbi DDRB, DDB5", "mcu.ex.c.output"),
            ("loop:", ""),
            ("        sbi PINB, PINB5", "mcu.ex.c.toggle"),
            ("        rcall wait", "mcu.ex.blink.c1"),
            ("        rjmp loop", ""),
            ("", ""),
            ("wait:", "mcu.ex.blink.c2"),
            ("        ldi r18, 21", ""),
            ("w3:     ldi r17, 255", ""),
            ("w2:     ldi r16, 255", ""),
            ("w1:     dec r16", "mcu.ex.c.one_cycle"),
            ("        brne w1", "mcu.ex.c.two_cycles"),
            ("        dec r17", ""),
            ("        brne w2", ""),
            ("        dec r18", ""),
            ("        brne w3", ""),
            ("        ret", ""),
        ],
    },
    Example {
        name: "mcu.ex.button",
        lines: &[
            ("", "mcu.ex.button.c0"),
            ("        sbi DDRB, DDB5", "mcu.ex.c.output"),
            ("        sbi PORTD, PD2", "mcu.ex.c.pullup"),
            ("loop:", ""),
            ("        sbic PIND, PIND2", "mcu.ex.button.c1"),
            ("        rjmp off", ""),
            ("        sbi PORTB, PORTB5", "mcu.ex.c.led_on"),
            ("        rjmp loop", ""),
            ("off:", ""),
            ("        cbi PORTB, PORTB5", "mcu.ex.c.led_off"),
            ("        rjmp loop", ""),
        ],
    },
    Example {
        name: "mcu.ex.counter",
        lines: &[
            ("", "mcu.ex.counter.c0"),
            ("        jmp main", ""),
            ("        .org INT0addr", "mcu.ex.counter.c1"),
            ("        jmp pressed", ""),
            ("        .org 0x40", ""),
            ("main:", ""),
            ("        ldi r16, 0x3F", ""),
            ("        out DDRB, r16", "mcu.ex.counter.c2"),
            ("        sbi PORTD, PD2", "mcu.ex.c.pullup"),
            ("        ldi r16, 1 << ISC01", "mcu.ex.counter.c3"),
            ("        sts EICRA, r16", ""),
            ("        sbi EIMSK, INT0", ""),
            ("        ldi r16, 1 << SE", "mcu.ex.counter.c4"),
            ("        out SMCR, r16", ""),
            ("        sei", ""),
            ("idle:", ""),
            ("        sleep", ""),
            ("        rjmp idle", ""),
            ("pressed:", ""),
            ("        inc r20", "mcu.ex.counter.c5"),
            ("        out PORTB, r20", ""),
            ("        reti", ""),
        ],
    },
    Example {
        name: "mcu.ex.timer",
        lines: &[
            ("", "mcu.ex.timer.c0"),
            ("        .org 0", ""),
            ("        rjmp main", ""),
            ("        .org OC1Aaddr", "mcu.ex.timer.c1"),
            ("        rjmp tick", ""),
            ("        .org 0x34", ""),
            ("main:", ""),
            ("        sbi DDRB, DDB5", "mcu.ex.c.output"),
            ("        ldi r16, high(31249)", ""),
            ("        sts OCR1AH, r16", "mcu.ex.timer.c2"),
            ("        ldi r16, low(31249)", ""),
            ("        sts OCR1AL, r16", "mcu.ex.timer.c3"),
            ("        ldi r16, (1<<WGM12)|(1<<CS12)", ""),
            ("        sts TCCR1B, r16", "mcu.ex.timer.c4"),
            ("        ldi r16, 1<<OCIE1A", ""),
            ("        sts TIMSK1, r16", "mcu.ex.timer.c5"),
            ("        ldi r16, 1<<SE", ""),
            ("        out SMCR, r16", "mcu.ex.timer.c6"),
            ("        sei", ""),
            ("loop:", ""),
            ("        sleep", ""),
            ("        rjmp loop", ""),
            ("", ""),
            ("tick:", ""),
            ("        sbi PINB, PINB5", "mcu.ex.c.toggle"),
            ("        reti", ""),
        ],
    },
    Example {
        name: "mcu.ex.fade",
        lines: &[
            ("", "mcu.ex.fade.c0"),
            ("        .org 0", ""),
            ("        rjmp main", ""),
            ("        .org 0x34", ""),
            ("main:", ""),
            ("        sbi DDRD, DDD6", "mcu.ex.fade.c1"),
            ("        ldi r16, (1<<COM0A1)|(1<<WGM01)|(1<<WGM00)", ""),
            ("        out TCCR0A, r16", "mcu.ex.fade.c2"),
            ("        ldi r16, (1<<CS01)|(1<<CS00)", ""),
            ("        out TCCR0B, r16", "mcu.ex.fade.c3"),
            ("        clr r20", "mcu.ex.fade.c4"),
            ("up:     out OCR0A, r20", ""),
            ("        rcall frame", ""),
            ("        inc r20", ""),
            ("        cpi r20, 255", ""),
            ("        brne up", ""),
            ("down:   out OCR0A, r20", ""),
            ("        rcall frame", ""),
            ("        dec r20", ""),
            ("        brne down", ""),
            ("        rjmp up", ""),
            ("", ""),
            ("frame:  ldi r19, 4", "mcu.ex.fade.c5"),
            ("f1:     sbis TIFR0, TOV0", ""),
            ("        rjmp f1", ""),
            ("        sbi TIFR0, TOV0", "mcu.ex.fade.c6"),
            ("        dec r19", ""),
            ("        brne f1", ""),
            ("        ret", ""),
        ],
    },
    Example {
        name: "mcu.ex.serial",
        lines: &[
            ("", "mcu.ex.serial.c0"),
            ("        .org 0", ""),
            ("        rjmp main", ""),
            ("        .org URXCaddr", "mcu.ex.serial.c1"),
            ("        rjmp received", ""),
            ("        .org 0x34", ""),
            ("main:", ""),
            ("        ldi r16, 103", ""),
            ("        sts UBRR0L, r16", "mcu.ex.serial.c2"),
            ("        ldi r16, (1<<RXCIE0)|(1<<RXEN0)|(1<<TXEN0)", ""),
            ("        sts UCSR0B, r16", "mcu.ex.serial.c3"),
            ("        ldi ZL, lo8(hello*2)", ""),
            ("        ldi ZH, hi8(hello*2)", ""),
            ("next:   lpm r17, Z+", ""),
            ("        tst r17", ""),
            ("        breq ready", ""),
            ("        rcall send", ""),
            ("        rjmp next", ""),
            ("ready:  ldi r16, 1<<SE", ""),
            ("        out SMCR, r16", "mcu.ex.timer.c6"),
            ("        sei", ""),
            ("loop:   sleep", ""),
            ("        rjmp loop", ""),
            ("", ""),
            ("received:", ""),
            ("        push r16", "mcu.ex.serial.c4"),
            ("        push r17", ""),
            ("        in r16, SREG", ""),
            ("        push r16", ""),
            ("        lds r17, UDR0", ""),
            ("        cpi r17, 'a'", ""),
            ("        brlo echo", ""),
            ("        cpi r17, 'z'+1", ""),
            ("        brsh echo", ""),
            ("        subi r17, 32", "mcu.ex.serial.c5"),
            ("echo:   rcall send", ""),
            ("        pop r16", ""),
            ("        out SREG, r16", ""),
            ("        pop r17", ""),
            ("        pop r16", ""),
            ("        reti", ""),
            ("", ""),
            ("send:   lds r16, UCSR0A", "mcu.ex.serial.c6"),
            ("        sbrs r16, UDRE0", ""),
            ("        rjmp send", ""),
            ("        sts UDR0, r17", ""),
            ("        ret", ""),
            ("", ""),
            ("hello:  .db \"CircuitCraft Uno >\", 13, 10, 0", ""),
        ],
    },
    Example {
        name: "mcu.ex.adc",
        lines: &[
            ("", "mcu.ex.adc.c0"),
            ("        .org 0", ""),
            ("        rjmp main", ""),
            ("        .org 0x34", ""),
            ("main:", ""),
            ("        ldi r16, 103", ""),
            ("        sts UBRR0L, r16", "mcu.ex.serial.c2"),
            ("        ldi r16, 1<<TXEN0", ""),
            ("        sts UCSR0B, r16", "mcu.ex.adc.c1"),
            ("        sbi DDRD, DDD6", "mcu.ex.fade.c1"),
            ("        ldi r16, (1<<COM0A1)|(1<<WGM01)|(1<<WGM00)", ""),
            ("        out TCCR0A, r16", "mcu.ex.fade.c2"),
            ("        ldi r16, (1<<CS01)|(1<<CS00)", ""),
            ("        out TCCR0B, r16", "mcu.ex.fade.c3"),
            ("        ldi r16, 1<<REFS0", ""),
            ("        sts ADMUX, r16", "mcu.ex.adc.c2"),
            (
                "        ldi r16, (1<<ADEN)|(1<<ADPS2)|(1<<ADPS1)|(1<<ADPS0)",
                "",
            ),
            ("        sts ADCSRA, r16", "mcu.ex.adc.c3"),
            ("loop:", ""),
            ("        lds r16, ADCSRA", ""),
            ("        ori r16, 1<<ADSC", ""),
            ("        sts ADCSRA, r16", "mcu.ex.adc.c4"),
            ("wait:", ""),
            ("        lds r16, ADCSRA", ""),
            ("        sbrc r16, ADSC", "mcu.ex.adc.c5"),
            ("        rjmp wait", ""),
            ("        lds r24, ADCL", "mcu.ex.adc.c6"),
            ("        lds r25, ADCH", "mcu.ex.adc.c7"),
            ("        movw r22, r24", ""),
            ("        lsr r23", ""),
            ("        ror r22", ""),
            ("        lsr r23", ""),
            ("        ror r22", ""),
            ("        out OCR0A, r22", "mcu.ex.adc.c8"),
            ("        rcall print", ""),
            ("        rcall pause", ""),
            ("        rjmp loop", ""),
            ("", ""),
            ("print:", "mcu.ex.adc.c9"),
            ("        ldi r20, 0", ""),
            ("p1:     rcall div10", ""),
            ("        subi r18, -'0'", "mcu.ex.adc.c10"),
            ("        push r18", ""),
            ("        inc r20", ""),
            ("        mov r16, r24", ""),
            ("        or r16, r25", ""),
            ("        brne p1", ""),
            ("p2:     pop r17", ""),
            ("        rcall send", ""),
            ("        dec r20", ""),
            ("        brne p2", ""),
            ("        ldi r17, 13", ""),
            ("        rcall send", ""),
            ("        ldi r17, 10", ""),
            ("        rcall send", ""),
            ("        ret", ""),
            ("", ""),
            ("div10:", "mcu.ex.adc.c11"),
            ("        clr r18", ""),
            ("        ldi r19, 16", ""),
            ("d1:     lsl r24", ""),
            ("        rol r25", ""),
            ("        rol r18", ""),
            ("        cpi r18, 10", ""),
            ("        brlo d2", ""),
            ("        subi r18, 10", ""),
            ("        inc r24", ""),
            ("d2:     dec r19", ""),
            ("        brne d1", ""),
            ("        ret", ""),
            ("", ""),
            ("send:", "mcu.ex.serial.c6"),
            ("        lds r16, UCSR0A", ""),
            ("        sbrs r16, UDRE0", ""),
            ("        rjmp send", ""),
            ("        sts UDR0, r17", ""),
            ("        ret", ""),
            ("", ""),
            ("pause:", "mcu.ex.adc.c12"),
            ("        ldi r19, 98", ""),
            ("pa1:    sbis TIFR0, TOV0", ""),
            ("        rjmp pa1", ""),
            ("        sbi TIFR0, TOV0", "mcu.ex.fade.c6"),
            ("        dec r19", ""),
            ("        brne pa1", ""),
            ("        ret", ""),
        ],
    },
];

/// Arduino Uno names of the chip's pins.
fn arduino_name(pin: &str) -> String {
    let mut c = pin.chars();
    c.next();
    let (port, bit) = (c.next(), c.as_str().parse::<u8>().unwrap_or(0));
    match port {
        Some('D') => format!("D{bit}"),
        Some('B') => format!("D{}", bit + 8),
        Some('C') => format!("A{bit}"),
        _ => String::new(),
    }
}

fn mono(text: String) -> egui::RichText {
    egui::RichText::new(text).monospace()
}

fn flag_key(name: &str) -> String {
    format!("mcu.flag.{}", name.to_lowercase())
}

/// What the panel applies to a pin from outside.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Applied {
    Level(&'static str),
    Volts(f64),
}

/// Most characters kept in the serial monitor.
const SERIAL_KEEP: usize = 32 * 1024;

#[derive(Debug, Clone)]
pub(super) struct McuState {
    chip: ChipKind,
    pub source: String,
    /// The program left in the editor of the chip that is not selected.
    other_source: String,
    /// The last answer of an `mcu.*` command.
    state: Option<Value>,
    /// Assembly errors: (line, message).
    errors: Vec<(usize, String)>,
    /// The source as last loaded (edits after it need a new load).
    loaded: Option<String>,
    pub running: bool,
    speed: usize,
    /// Levels and voltages applied to pins from outside, by pin name.
    inputs: BTreeMap<String, Applied>,
    /// What the program sent, by serial port ("" on a chip with one).
    serial: BTreeMap<String, String>,
    /// The port the serial monitor shows; the one in use when none.
    serial_port: Option<String>,
    /// The line to send in the serial monitor.
    serial_line: String,
    serial_newline: bool,
    /// The source shown for an opened HEX file, and that file's text.
    hex: Option<(String, String)>,
}

impl McuState {
    pub(super) fn new() -> Self {
        Self {
            chip: ChipKind::Atmega328p,
            source: String::new(),
            other_source: String::new(),
            state: None,
            errors: Vec::new(),
            loaded: None,
            running: false,
            speed: SPEEDS.len() - 1,
            inputs: BTreeMap::new(),
            serial: BTreeMap::new(),
            serial_port: None,
            serial_line: String::new(),
            serial_newline: true,
            hex: None,
        }
    }

    /// Selects a chip. Each keeps its own program; what ran is dropped.
    fn select(&mut self, chip: ChipKind) {
        if chip == self.chip {
            return;
        }
        self.chip = chip;
        std::mem::swap(&mut self.source, &mut self.other_source);
        self.state = None;
        self.errors.clear();
        self.loaded = None;
        self.running = false;
        self.inputs.clear();
        self.serial.clear();
        self.serial_port = None;
        self.hex = None;
    }

    fn take_serial(&mut self, out: &Value) {
        let texts = match field(out, "serials").as_object() {
            Some(m) => m.iter().map(|(k, v)| (k.as_str(), v)).collect(),
            None => vec![("", field(out, "serial"))],
        };
        for (port, text) in texts {
            let kept = self.serial.entry(port.to_owned()).or_default();
            kept.push_str(text.as_str().unwrap_or_default());
            if kept.len() > SERIAL_KEEP {
                let mut cut = kept.len() - SERIAL_KEEP;
                while !kept.is_char_boundary(cut) {
                    cut += 1;
                }
                kept.drain(..cut);
            }
        }
    }

    /// The state of the port the serial monitor shows, and the other ports
    /// that are on.
    fn shown_port(&self) -> (Value, Vec<String>) {
        let Some(st) = &self.state else {
            return (Value::Null, Vec::new());
        };
        let on = || field(st, "usarts").as_array().into_iter().flatten();
        let name = |u: &Value| field(u, "name").as_str().map(str::to_owned);
        let chosen = on().find(|u| self.serial_port.is_some() && name(u) == self.serial_port);
        let shown = chosen.unwrap_or(field(st, "usart")).clone();
        (shown, on().filter_map(name).collect())
    }
}

fn input_params(pin: &str, a: Applied) -> Value {
    match a {
        Applied::Level(l) => json!({ "pin": pin, "level": l }),
        Applied::Volts(v) => json!({ "pin": pin, "volts": v }),
    }
}

/// What starts a comment in the chip's assembly.
fn comment_mark(chip: ChipKind) -> char {
    match chip {
        ChipKind::Atmega328p => ';',
        ChipKind::Stm32f103c8 => '@',
    }
}

/// A listing of disassembled lines that assembles back to the program.
fn hex_listing(chip: ChipKind, header: &str, lines: &[(u64, String)]) -> String {
    let mark = comment_mark(chip);
    let mut out = format!("{mark} {header}\n");
    for (addr, text) in lines {
        out.push_str(&match chip {
            ChipKind::Atmega328p => format!("        {text:<27} {mark} 0x{addr:04x}\n"),
            ChipKind::Stm32f103c8 => format!("        {text:<35} {mark} 0x{addr:08x}\n"),
        });
    }
    out
}

fn disassembly(out: &Value) -> Vec<(u64, String)> {
    field(out, "lines")
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| {
            (
                field(l, "byte_address")
                    .as_u64()
                    .or_else(|| field(l, "address").as_u64())
                    .unwrap_or(0),
                field(l, "text").as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The names (catalog keys) of a chip's examples.
fn example_names(chip: ChipKind) -> Vec<&'static str> {
    match chip {
        ChipKind::Atmega328p => EXAMPLES.iter().map(|e| e.name).collect(),
        ChipKind::Stm32f103c8 => arm::EXAMPLES.iter().map(|e| e.0).collect(),
    }
}

/// Example `k` of a chip with its comments in the catalog's language.
fn example_source(tr: &cc_i18n::Catalog, chip: ChipKind, k: usize) -> String {
    match chip {
        ChipKind::Atmega328p => avr_example(tr, k),
        ChipKind::Stm32f103c8 => arm::example(tr, k),
    }
}

fn avr_example(tr: &cc_i18n::Catalog, k: usize) -> String {
    let Some(ex) = EXAMPLES.get(k) else {
        return String::new();
    };
    let mut out = String::new();
    for (code, key) in ex.lines {
        let comment = if key.is_empty() {
            String::new()
        } else {
            format!("; {}", tr.t(key))
        };
        let line = match (code.is_empty(), comment.is_empty()) {
            (true, _) => comment,
            (false, true) => (*code).to_owned(),
            (false, false) => format!("{code:<27} {comment}"),
        };
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

impl CircuitCraftApp {
    /// The tab's text for `key`; a chip other than the Uno's may have its
    /// own (`key.arm`).
    pub(super) fn mcu_t(&self, key: &str) -> String {
        let own = format!("{key}.arm");
        if self.mcu.chip == ChipKind::Stm32f103c8 && self.tr.has(&own) {
            self.t(&own)
        } else {
            self.t(key)
        }
    }

    /// The size of the program an `mcu.load` answer reports.
    pub(super) fn mcu_size(&self, out: &Value) -> String {
        let (key, size) = match self.mcu.chip {
            ChipKind::Atmega328p => ("mcu.size_words", field(out, "words")),
            ChipKind::Stm32f103c8 => ("mcu.size_bytes", field(out, "bytes")),
        };
        let count = size.as_u64().unwrap_or(0).to_string();
        self.tr.tf(key, &[("count", &count)])
    }

    /// Assembles and loads the source; the chip starts from reset.
    fn mcu_load(&mut self) {
        self.mcu.running = false;
        let source = self.mcu.source.clone();
        let chip = self.mcu.chip.name();
        let Some(out) = self.exec("mcu.load", json!({ "chip": chip, "source": source })) else {
            return;
        };
        self.mcu.errors = field(&out, "errors")
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                let line = field(e, "line").as_u64().unwrap_or(0) as usize;
                let msg = field(e, "message").as_str().unwrap_or_default().to_owned();
                (line, msg)
            })
            .collect();
        if self.mcu.errors.is_empty() {
            let size = self.mcu_size(&out);
            let text = self.tr.tf("mcu.loaded", &[("size", &size)]);
            self.log_line(true, text);
            self.mcu.loaded = Some(source);
            self.mcu.state = Some(out);
            self.mcu.serial.clear();
            self.mcu_reapply_inputs();
        } else {
            let text = self.tr.tf(
                "mcu.errors",
                &[("count", &self.mcu.errors.len().to_string())],
            );
            self.log_line(false, text);
            for (line, msg) in self.mcu.errors.clone() {
                self.log_line(
                    false,
                    format!(
                        "{}: {msg}",
                        self.tr.tf("mcu.line", &[("line", &line.to_string())])
                    ),
                );
            }
            self.mcu.loaded = None;
            self.mcu.state = None;
        }
    }

    /// Levels and voltages applied before stay applied.
    fn mcu_reapply_inputs(&mut self) {
        for (pin, a) in self.mcu.inputs.clone() {
            let _ = self
                .registry
                .call(&mut self.session, "mcu.set_input", &input_params(&pin, a));
        }
    }

    fn mcu_refresh(&mut self) {
        if !self.mcu.running
            && self.mcu.loaded.is_some()
            && let Ok(out) = self
                .registry
                .call(&mut self.session, "mcu.state", &json!({}))
        {
            self.mcu.take_serial(&out);
            self.mcu.state = Some(out);
        }
    }

    /// File → Open HEX… on the microcontroller tab.
    #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
    fn mcu_open_hex(&mut self, ctx: &egui::Context) {
        #[cfg(target_arch = "wasm32")]
        self.browser_open(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::native_file as nf;
            if nf::available() {
                let start = nf::start_dir(&self.file_path);
                let picked = nf::open_with(
                    &self.t("mcu.open_hex"),
                    &self.t("file.filter_hex"),
                    &["hex", "ihx"],
                    &self.t("file.filter_all"),
                    start.as_deref(),
                );
                if let Some(path) = picked {
                    self.mcu_hex_path(&path.to_string_lossy());
                }
            } else {
                self.export_path = "program.hex".to_owned();
                self.file_dialog = Some(super::FileMode::OpenHex);
            }
        }
    }

    /// Reads an Intel HEX file; returns whether it was read.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn mcu_hex_path(&mut self, path: &str) -> bool {
        let read = std::fs::metadata(path)
            .map_err(|e| format!("{path}: {e}"))
            .and_then(|m| {
                if m.len() > 4 << 20 {
                    Err(format!("{path}: larger than 4 MiB"))
                } else {
                    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
                }
            });
        match read {
            Ok(text) => {
                let name = std::path::Path::new(path)
                    .file_name()
                    .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
                self.mcu_hex_text(&name, &text);
                true
            }
            Err(e) => {
                let text = self.tr.tf("file.failed", &[("message", &e)]);
                self.log_line(false, text);
                false
            }
        }
    }

    /// Loads an Intel HEX program: the editor shows its disassembly, which
    /// assembles back to the same words, so it can be stepped by line.
    pub(super) fn mcu_hex_text(&mut self, name: &str, hex: &str) {
        self.tab = super::Tab::Mcu;
        self.mcu.running = false;
        // The addresses in the file tell which chip it is for.
        let kind = if arm::is_hex_of(hex) {
            ChipKind::Stm32f103c8
        } else {
            ChipKind::Atmega328p
        };
        self.mcu.select(kind);
        let chip = kind.name();
        let Some(out) = self.exec("mcu.disassemble", json!({ "chip": chip, "hex": hex })) else {
            return;
        };
        let lines = disassembly(&out);
        let header = self.tr.tf("mcu.hex_header", &[("name", name)]);
        let source = hex_listing(kind, &header, &lines);
        // The listing must assemble back to the same instructions.
        let same = self
            .registry
            .call(
                &mut self.session,
                "mcu.assemble",
                &json!({ "chip": chip, "source": source }),
            )
            .ok()
            .and_then(|a| field(&a, "hex").as_str().map(str::to_owned))
            .and_then(|h| {
                self.registry
                    .call(
                        &mut self.session,
                        "mcu.disassemble",
                        &json!({ "chip": chip, "hex": h }),
                    )
                    .ok()
            })
            .is_some_and(|d| disassembly(&d) == lines);
        self.mcu.source = source.clone();
        self.mcu.hex = Some((source.clone(), hex.to_owned()));
        self.mcu.inputs.clear();
        if same {
            self.mcu_load();
            if self.mcu.loaded.is_some() {
                let size = self.mcu_size(self.mcu.state.as_ref().unwrap_or(&Value::Null));
                let text = self
                    .tr
                    .tf("mcu.hex_loaded", &[("name", name), ("size", &size)]);
                self.log_line(true, text);
            }
        } else if let Some(out) = self.exec("mcu.load", json!({ "chip": chip, "hex": hex })) {
            self.mcu.errors.clear();
            self.mcu.loaded = Some(source);
            self.mcu.state = Some(out);
            self.mcu.serial.clear();
            let text = self.tr.tf("mcu.hex_mismatch", &[("name", name)]);
            self.log_line(false, text);
        }
    }

    /// Which chip the tab works with.
    pub(super) fn mcu_chip(&self) -> ChipKind {
        self.mcu.chip
    }

    /// Opens the tab with `chip`, its program as it was left.
    pub(super) fn mcu_open(&mut self, chip: ChipKind) {
        self.tab = super::Tab::Mcu;
        self.mcu.select(chip);
    }

    /// Shows a board's assembly program in this tab and loads it.
    pub(super) fn mcu_open_source(&mut self, chip: ChipKind, source: String) {
        self.mcu_open(chip);
        self.mcu.source = source;
        self.mcu.inputs.clear();
        self.mcu_load();
    }

    /// The tab's program as `mcu.flash` takes it: an unedited HEX file as
    /// it was opened, anything else as assembly.
    pub(super) fn mcu_program(&self) -> Value {
        match &self.mcu.hex {
            Some((shown, hex)) if *shown == self.mcu.source => json!({ "hex": hex }),
            _ => json!({ "source": self.mcu.source }),
        }
    }

    fn mcu_serial_send(&mut self) {
        if !self.mcu_ready() {
            return;
        }
        let mut text = std::mem::take(&mut self.mcu.serial_line);
        if self.mcu.serial_newline {
            text.push('\n');
        }
        if text.is_empty() {
            return;
        }
        let mut params = json!({ "text": text });
        // USART2 is port 2.
        let port = self.mcu.serial_port.as_deref();
        if let (Some(n), Value::Object(p)) = (
            port.and_then(|p| p.strip_prefix("USART")?.parse::<u8>().ok()),
            &mut params,
        ) {
            p.insert("port".into(), json!(n));
        }
        if let Err(e) = self
            .registry
            .call(&mut self.session, "mcu.serial_send", &params)
        {
            self.log_error("mcu.serial_send", &e);
        }
        self.mcu_refresh();
    }

    fn mcu_ready(&mut self) -> bool {
        if self.mcu.loaded.as_deref() != Some(self.mcu.source.as_str()) {
            self.mcu_load();
        }
        self.mcu.loaded.is_some()
    }

    /// Takes in an `mcu.step` answer; returns whether the run may go on.
    fn mcu_absorb(&mut self, out: Value) -> bool {
        let stop = field(&out, "stop").as_str().unwrap_or("limit").to_owned();
        self.mcu.take_serial(&out);
        self.mcu.state = Some(out);
        if stop == "limit" {
            return true;
        }
        let text = match stop.as_str() {
            "fault" => {
                let f = self
                    .mcu
                    .state
                    .as_ref()
                    .and_then(|s| field(s, "fault").as_str().map(str::to_owned))
                    .unwrap_or_default();
                self.tr.tf("mcu.stop.fault", &[("message", &f)])
            }
            "sleep" => self.t("mcu.stop.sleep"),
            _ => self.mcu_t("mcu.stop.break"),
        };
        self.log_line(stop != "fault", text);
        false
    }

    fn mcu_step(&mut self) {
        if !self.mcu_ready() {
            return;
        }
        self.mcu.running = false;
        if let Some(out) = self.exec("mcu.step", json!({})) {
            self.mcu_absorb(out);
        }
    }

    fn mcu_reset(&mut self) {
        self.mcu.running = false;
        if self.mcu.loaded.is_some()
            && let Some(out) = self.exec("mcu.reset", json!({}))
        {
            self.mcu.state = Some(out);
        }
    }

    /// Runs the chip for the time since the last frame (real time × speed).
    pub(super) fn mcu_tick(&mut self, ctx: &egui::Context) {
        if !self.mcu.running {
            return;
        }
        let dt = ctx.input(|i| f64::from(i.unstable_dt)).clamp(0.0, 0.1);
        let speed = SPEEDS.get(self.mcu.speed).copied().unwrap_or(1.0);
        // The program may change the clock (an STM32 starts at 8 MHz).
        let clock = self
            .mcu
            .state
            .as_ref()
            .and_then(|s| field(s, "clock_hz").as_f64())
            .unwrap_or(CLOCK);
        let cycles = (dt * clock * speed).round().max(1.0) as u64;
        match self
            .registry
            .call(&mut self.session, "mcu.step", &json!({ "cycles": cycles }))
        {
            Ok(out) => {
                if !self.mcu_absorb(out) {
                    self.mcu.running = false;
                }
            }
            Err(e) => {
                self.mcu.running = false;
                self.log_error("mcu.step", &e);
            }
        }
        ctx.request_repaint();
    }

    /// Cycles a pin's outside level: none → low → high → none.
    fn mcu_toggle_input(&mut self, pin: &str) {
        let next = match self.mcu.inputs.get(pin).copied() {
            Some(Applied::Level("low")) => "high",
            Some(Applied::Level(_)) => "float",
            _ => "low",
        };
        self.mcu_apply(pin, Applied::Level(next));
    }

    /// Applies a level or a voltage to a pin ("float" removes it).
    fn mcu_apply(&mut self, pin: &str, a: Applied) {
        if a == Applied::Level("float") {
            self.mcu.inputs.remove(pin);
        } else {
            self.mcu.inputs.insert(pin.to_owned(), a);
        }
        if self.mcu.loaded.is_some() {
            if let Err(e) =
                self.registry
                    .call(&mut self.session, "mcu.set_input", &input_params(pin, a))
            {
                self.log_error("mcu.set_input", &e);
            }
            self.mcu_refresh();
        }
    }

    pub(super) fn mcu_hint(&self) -> String {
        self.mcu_t("mcu.hint")
    }

    pub(super) fn mcu(&mut self, ui: &mut egui::Ui) {
        if self.mcu.source.is_empty() && self.mcu.loaded.is_none() {
            self.mcu.source = example_source(&self.tr, self.mcu.chip, 0);
        }
        self.mcu_toolbar(ui);
        let full = ui.available_rect_before_wrap();
        let split = (full.width() * 0.55).max(260.0);
        let serial_h = (full.height() * 0.3).clamp(110.0, 190.0) + 6.0;
        let left = Rect::from_min_size(
            full.min,
            vec2(split - 4.0, (full.height() - serial_h).max(80.0)),
        );
        let bottom = Rect::from_min_max(
            egui::pos2(full.min.x, left.max.y + 6.0),
            egui::pos2(full.min.x + split - 4.0, full.max.y),
        );
        let right = Rect::from_min_max(full.min + vec2(split + 4.0, 0.0), full.max);
        ui.allocate_rect(full, Sense::hover());
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left));
        self.mcu_editor(&mut lui);
        let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(bottom));
        self.mcu_serial(&mut sui);
        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right));
        egui::ScrollArea::vertical()
            .id_salt("mcu_state")
            .show(&mut rui, |ui| self.mcu_panel(ui));
    }

    fn mcu_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(6.0);
            let chip_name = |k: ChipKind| self.t(&format!("mcu.chip.{}", k.name()));
            let mut chip = self.mcu.chip;
            egui::ComboBox::from_id_salt("mcu_chip")
                .selected_text(chip_name(chip))
                .width(190.0)
                .show_ui(ui, |ui| {
                    for k in ChipKind::ALL {
                        ui.selectable_value(&mut chip, k, chip_name(k));
                    }
                })
                .response
                .on_hover_text(self.t("mcu.chip_hint"));
            if chip != self.mcu.chip {
                self.mcu.select(chip);
                if self.mcu.source.is_empty() {
                    self.mcu.source = example_source(&self.tr, chip, 0);
                }
            }
            ui.separator();
            if ui
                .button(self.t("mcu.load"))
                .on_hover_text(self.mcu_t("mcu.load_hint"))
                .clicked()
            {
                self.mcu_load();
            }
            if ui
                .button(self.t("mcu.step"))
                .on_hover_text(self.t("mcu.step_hint"))
                .clicked()
            {
                self.mcu_step();
            }
            let run_label = if self.mcu.running {
                self.t("mcu.pause")
            } else {
                self.t("mcu.run")
            };
            if ui
                .add(egui::Button::new(run_label).selected(self.mcu.running))
                .on_hover_text(self.t("mcu.run_hint"))
                .clicked()
            {
                if self.mcu.running {
                    self.mcu.running = false;
                } else if self.mcu_ready() {
                    let faulted = self
                        .mcu
                        .state
                        .as_ref()
                        .is_some_and(|s| field(s, "fault").is_string());
                    if !faulted {
                        self.mcu.running = true;
                    }
                }
            }
            if ui
                .button(self.t("mcu.reset"))
                .on_hover_text(self.mcu_t("mcu.reset_hint"))
                .clicked()
            {
                self.mcu_reset();
            }
            ui.separator();
            ui.label(self.t("mcu.speed"));
            let speed_name = |k: usize| {
                let s = SPEEDS.get(k).copied().unwrap_or(1.0);
                if s >= 1.0 {
                    "×1".to_owned()
                } else {
                    format!("×{s}")
                }
            };
            let mut speed = self.mcu.speed;
            egui::ComboBox::from_id_salt("mcu_speed")
                .selected_text(speed_name(speed))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for k in 0..SPEEDS.len() {
                        ui.selectable_value(&mut speed, k, speed_name(k));
                    }
                });
            self.mcu.speed = speed;
            ui.separator();
            let mut pick = None;
            ui.menu_button(self.t("mcu.examples"), |ui| {
                for (k, name) in example_names(self.mcu.chip).into_iter().enumerate() {
                    if ui.button(self.t(name)).clicked() {
                        pick = Some(k);
                        ui.close();
                    }
                }
            });
            if let Some(k) = pick {
                self.mcu.source = example_source(&self.tr, self.mcu.chip, k);
                self.mcu.inputs.clear();
                self.mcu_load();
            }
            ui.separator();
            if ui
                .button(self.t("mcu.open_hex"))
                .on_hover_text(self.mcu_t("mcu.open_hex_hint"))
                .clicked()
            {
                self.mcu_open_hex(ui.ctx());
            }
            if ui
                .button(self.t("mcu.export_hex"))
                .on_hover_text(self.mcu_t("mcu.export_hex_hint"))
                .clicked()
            {
                self.mcu_export_hex();
            }
            ui.separator();
            self.board_flash_button(ui);
        });
        ui.add_space(2.0);
    }

    fn mcu_editor(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let current = self
            .mcu
            .state
            .as_ref()
            .filter(|_| self.mcu.loaded.as_deref() == Some(self.mcu.source.as_str()))
            .and_then(|s| field(s, "line").as_u64())
            .map(|l| l as usize);
        let errors: Vec<usize> = self.mcu.errors.iter().map(|(l, _)| *l).collect();
        let mark = comment_mark(self.mcu.chip);
        let (text, dim, cur_bg, err_bg) = (
            pal.text,
            pal.text_dim,
            pal.select.gamma_multiply(0.35),
            pal.error.gamma_multiply(0.25),
        );
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
            let mut job = egui::text::LayoutJob::default();
            let font = FontId::monospace(13.0);
            for (k, line) in buf.as_str().split_inclusive('\n').enumerate() {
                let n = k + 1;
                let bg = if Some(n) == current {
                    cur_bg
                } else if errors.contains(&n) {
                    err_bg
                } else {
                    Color32::TRANSPARENT
                };
                let (code, comment) = match line.find(mark) {
                    Some(i) => (line.get(..i).unwrap_or(""), line.get(i..).unwrap_or("")),
                    None => (line, ""),
                };
                for (part, colour) in [(code, text), (comment, dim)] {
                    if !part.is_empty() {
                        job.append(
                            part,
                            0.0,
                            egui::TextFormat {
                                font_id: font.clone(),
                                color: colour,
                                background: bg,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            // Long lines scroll sideways instead of wrapping.
            job.wrap.max_width = f32::INFINITY;
            let _ = wrap;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        egui::ScrollArea::both()
            .id_salt("mcu_source")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let size = vec2(0.0, ui.available_height());
                ui.add(
                    egui::TextEdit::multiline(&mut self.mcu.source)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .min_size(size)
                        .layouter(&mut layouter),
                );
            });
        if self.mcu.loaded.is_some() && self.mcu.loaded.as_deref() != Some(self.mcu.source.as_str())
        {
            self.mcu.running = false;
        }
    }

    /// The serial monitor: what the program sent, and a line to send it.
    fn mcu_serial(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let (usart, ports) = self.mcu.shown_port();
        let name = field(&usart, "name").as_str().unwrap_or_default();
        let on = field(&usart, "tx") == true || field(&usart, "rx") == true;
        let mut clear = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(self.t("mcu.serial")).strong());
            if ports.len() > 1 {
                let mut port = name.to_owned();
                egui::ComboBox::from_id_salt("mcu_serial_port")
                    .selected_text(&port)
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        for p in &ports {
                            ui.selectable_value(&mut port, p.clone(), p);
                        }
                    });
                if port != name {
                    self.mcu.serial_port = Some(port);
                }
            }
            let state = if on {
                let baud = field(&usart, "baud").as_f64().unwrap_or(0.0);
                let baud = format!("{baud:.0}");
                let pin = |k: &str| field(&usart, k).as_str().unwrap_or("-").to_owned();
                let mut state = self.tr.tf("mcu.serial_state", &[("baud", &baud)]);
                if !name.is_empty() {
                    let args = [
                        ("name", name),
                        ("tx", &pin("tx_pin")),
                        ("rx", &pin("rx_pin")),
                    ];
                    state = format!("{} · {state}", self.tr.tf("mcu.serial_port", &args));
                }
                state
            } else {
                self.t("mcu.serial_off")
            };
            ui.label(egui::RichText::new(state).color(pal.text_dim));
            let waiting = field(&usart, "waiting").as_u64().unwrap_or(0);
            if waiting > 0 {
                ui.label(
                    egui::RichText::new(
                        self.tr
                            .tf("mcu.serial_waiting", &[("count", &waiting.to_string())]),
                    )
                    .color(pal.text_dim),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clear = ui.small_button(self.t("mcu.serial_clear")).clicked();
            });
        });
        if clear {
            self.mcu.serial.clear();
        }
        let shown = self.mcu.serial.get(name).map_or("", String::as_str);
        let text_h = (ui.available_height() - 36.0).max(30.0);
        egui::Frame::new()
            .fill(pal.window)
            .stroke(Stroke::new(1.0, pal.border))
            .inner_margin(4.0)
            .show(ui, |ui| {
                ui.set_min_height(text_h);
                egui::ScrollArea::vertical()
                    .id_salt("mcu_serial")
                    .max_height(text_h)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(shown).monospace().color(pal.text),
                            )
                            .wrap(),
                        );
                    });
            });
        let mut send = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 190.0).max(80.0);
            let resp = ui
                .add(egui::TextEdit::singleline(&mut self.mcu.serial_line).desired_width(w))
                .on_hover_text(self.mcu_t("mcu.serial_hint"));
            send = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let newline = self.t("mcu.serial_newline");
            ui.checkbox(&mut self.mcu.serial_newline, newline);
            send |= ui
                .button(self.t("mcu.serial_send"))
                .on_hover_text(self.mcu_t("mcu.serial_hint"))
                .clicked();
        });
        if send {
            self.mcu_serial_send();
        }
    }

    /// A wave on a pin, with the pin's or the wave's `other` name.
    fn pwm_line(&self, pin: &str, other: &str, hz: f64, duty: f64) -> String {
        self.tr.tf(
            "mcu.pwm_line",
            &[
                ("pin", pin),
                ("uno", other),
                ("hz", &format!("{hz:.1}")),
                ("duty", &format!("{:.1}", duty * 100.0)),
            ],
        )
    }

    /// Sliders for the voltages on the analog pins, given with their labels.
    fn mcu_analog(&mut self, ui: &mut egui::Ui, pins: &[(String, String)], columns: usize) {
        let pal = self.pal();
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.mcu_t("mcu.analog")).strong())
            .on_hover_text(self.t("mcu.analog_hint"));
        let supply = match self.mcu.chip {
            ChipKind::Atmega328p => 5.0,
            ChipKind::Stm32f103c8 => 3.3,
        };
        let mut change = None;
        egui::Grid::new("mcu_analog")
            .num_columns(3 * columns)
            .min_col_width(14.0)
            .spacing(vec2(8.0, 2.0))
            .show(ui, |ui| {
                if columns > 1 {
                    ui.spacing_mut().slider_width = 80.0;
                }
                for row in pins.chunks(columns.max(1)) {
                    for (pin, label) in row {
                        let applied = match self.mcu.inputs.get(pin) {
                            Some(Applied::Volts(v)) => Some(*v),
                            _ => None,
                        };
                        let mut v = applied.unwrap_or(0.0);
                        let label = egui::RichText::new(label).monospace();
                        ui.label(if applied.is_some() {
                            label
                        } else {
                            label.color(pal.text_dim)
                        });
                        let resp = ui.add(
                            egui::Slider::new(&mut v, 0.0..=supply)
                                .step_by(0.01)
                                .fixed_decimals(2)
                                .suffix(" V"),
                        );
                        if resp.changed() {
                            change = Some((pin.clone(), Applied::Volts(v)));
                        }
                        if applied.is_some() {
                            if ui
                                .small_button("×")
                                .on_hover_text(self.t("mcu.analog_remove"))
                                .clicked()
                            {
                                change = Some((pin.clone(), Applied::Level("float")));
                            }
                        } else {
                            ui.label("");
                        }
                    }
                    ui.end_row();
                }
            });
        if let Some((pin, a)) = change {
            self.mcu_apply(&pin, a);
        }
    }

    /// The timers that run, and watchdog resets.
    fn mcu_timers(&mut self, ui: &mut egui::Ui, st: &Value) {
        let mut lines = Vec::new();
        for t in field(st, "timers").as_array().into_iter().flatten() {
            let div = field(t, "divisor").as_u64().unwrap_or(0);
            let external = field(t, "external_clock") == true;
            if div == 0 && !external {
                continue;
            }
            let mode = self.t(&format!(
                "mcu.mode.{}",
                field(t, "mode").as_str().unwrap_or("normal")
            ));
            let name = field(t, "name").as_str().unwrap_or_default().to_owned();
            let tcnt = field(t, "tcnt").as_u64().unwrap_or(0).to_string();
            lines.push(if external {
                self.tr.tf(
                    "mcu.timer_ext",
                    &[("name", &name), ("mode", &mode), ("tcnt", &tcnt)],
                )
            } else {
                self.tr.tf(
                    "mcu.timer_line",
                    &[
                        ("name", &name),
                        ("mode", &mode),
                        ("div", &div.to_string()),
                        ("tcnt", &tcnt),
                    ],
                )
            });
        }
        let resets = field(st, "resets").as_u64().unwrap_or(0);
        if lines.is_empty() && resets == 0 {
            return;
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.timers")).strong());
        for l in lines {
            ui.label(egui::RichText::new(l).monospace());
        }
        if resets > 0 {
            ui.label(
                egui::RichText::new(self.tr.tf("mcu.resets", &[("count", &resets.to_string())]))
                    .color(self.pal().error),
            );
        }
    }

    fn mcu_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let Some(st) = self.mcu.state.clone() else {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(self.t("mcu.empty")).color(pal.text_dim));
            for (line, msg) in &self.mcu.errors {
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {msg}",
                        self.tr.tf("mcu.line", &[("line", &line.to_string())])
                    ))
                    .color(pal.error),
                );
            }
            return;
        };
        ui.add_space(4.0);
        self.mcu_time(ui, &st);
        match self.mcu.chip {
            ChipKind::Atmega328p => self.mcu_avr(ui, &st),
            ChipKind::Stm32f103c8 => self.mcu_arm(ui, &st),
        }
        self.mcu_changes(ui, &st);
    }

    fn mcu_time(&self, ui: &mut egui::Ui, st: &Value) {
        let num = |k: &str| field(st, k).as_u64().unwrap_or(0);
        // Time, cycles, next instruction.
        let t_ms = field(st, "time_us").as_f64().unwrap_or(0.0) / 1000.0;
        ui.label(mono(self.tr.tf(
            "mcu.time",
            &[
                ("ms", &format!("{t_ms:.3}")),
                ("cycles", &num("cycles").to_string()),
                ("count", &num("instructions").to_string()),
            ],
        )));
        let next = field(st, "next").as_str().unwrap_or_default().to_owned();
        ui.label(mono(match self.mcu.chip {
            ChipKind::Atmega328p => format!(
                "PC 0x{:04x}  SP 0x{:04x}  → {next}",
                num("pc_bytes"),
                num("sp")
            ),
            ChipKind::Stm32f103c8 => format!("PC 0x{:08x}  → {next}", num("pc")),
        }));
        let pal = self.pal();
        // An empty line while awake, so that the pins below stay in place.
        let asleep = if field(st, "sleeping") == true {
            self.mcu_t("mcu.sleeping")
        } else {
            String::new()
        };
        ui.label(egui::RichText::new(asleep).color(pal.text_dim));
        if let Some(f) = field(st, "fault").as_str() {
            ui.label(egui::RichText::new(f).color(pal.error));
        }
    }

    /// Status flags, set ones filled. `hover` is the key of a flag's text.
    fn mcu_flags(&self, ui: &mut egui::Ui, flags: &[(&str, bool)], hover: impl Fn(&str) -> String) {
        let pal = self.pal();
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.mcu_t("mcu.flags")).strong());
        ui.horizontal(|ui| {
            for (name, set) in flags {
                let set = *set;
                let (r, resp) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::hover());
                let p = ui.painter();
                if set {
                    p.rect_filled(r, 3.0, pal.accent);
                }
                p.rect_stroke(r, 3.0, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    *name,
                    FontId::monospace(12.0),
                    if set { pal.window } else { pal.text_dim },
                );
                resp.on_hover_text(self.mcu_t(&hover(name)));
            }
        });
    }

    /// One pin of the panel: how it is driven, the level it reads, its
    /// name and a second name `below`. Also returns the drive in words.
    fn mcu_pin(
        &self,
        ui: &mut egui::Ui,
        st: &Value,
        name: &str,
        below: &str,
        duty: Option<f64>,
    ) -> (egui::Response, String) {
        let pal = self.pal();
        let drive = field(field(st, "pins"), name).as_str().unwrap_or("input");
        let level = field(field(st, "levels"), name).as_str().unwrap_or("float");
        let (r, resp) = ui.allocate_exact_size(vec2(31.0, 40.0), Sense::click());
        let p = ui.painter();
        let dot = r.center_top() + vec2(0.0, 11.0);
        match (drive, duty) {
            // A PWM pin glows as bright as its duty.
            ("high" | "low", Some(duty)) => {
                p.circle_filled(dot, 7.0, pal.text_dim.gamma_multiply(0.5));
                p.circle_filled(
                    dot,
                    7.0,
                    pal.led_glow.gamma_multiply(duty.clamp(0.0, 1.0) as f32),
                );
                p.text(
                    dot,
                    Align2::CENTER_CENTER,
                    "~",
                    FontId::monospace(10.0),
                    pal.text,
                );
            }
            ("high", None) => {
                p.circle_filled(dot, 7.0, pal.led_glow);
            }
            ("low", None) => {
                p.circle_filled(dot, 7.0, pal.text_dim.gamma_multiply(0.5));
            }
            _ => {}
        }
        let ring = if self.mcu.inputs.contains_key(name) {
            pal.accent
        } else {
            pal.border
        };
        p.circle_stroke(dot, 7.0, Stroke::new(1.5, ring));
        if matches!(drive, "pullup" | "pulldown" | "input") {
            let mark = match level {
                "high" => "1",
                "low" => "0",
                _ => "",
            };
            p.text(
                dot,
                Align2::CENTER_CENTER,
                mark,
                FontId::monospace(10.0),
                pal.text,
            );
        }
        p.text(
            r.center_bottom() - vec2(0.0, 13.0),
            Align2::CENTER_CENTER,
            name,
            FontId::monospace(9.0),
            pal.text,
        );
        p.text(
            r.center_bottom() - vec2(0.0, 3.0),
            Align2::CENTER_CENTER,
            below,
            FontId::proportional(9.0),
            pal.text_dim,
        );
        let what = self.t(&format!("mcu.drive.{drive}"));
        (resp, what)
    }

    /// The ATmega328P's part of the panel.
    fn mcu_avr(&mut self, ui: &mut egui::Ui, st: &Value) {
        let pal = self.pal();
        let sreg = field(st, "sreg").as_u64().unwrap_or(0);
        let flags: Vec<(&str, bool)> = ["C", "Z", "N", "V", "S", "H", "T", "I"]
            .into_iter()
            .enumerate()
            .map(|(k, name)| (name, sreg >> k & 1 != 0))
            .rev()
            .collect();
        self.mcu_flags(ui, &flags, flag_key);
        // Registers.
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.registers")).strong());
        let regs: Vec<u64> = field(st, "registers")
            .as_array()
            .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0)).collect())
            .unwrap_or_default();
        egui::Grid::new("mcu_regs")
            .num_columns(4)
            .spacing(vec2(14.0, 2.0))
            .show(ui, |ui| {
                for row in 0..8usize {
                    for col in 0..4usize {
                        let r = col * 8 + row;
                        let v = regs.get(r).copied().unwrap_or(0);
                        ui.label(mono(format!("r{r:<2} {v:02x}")))
                            .on_hover_text(format!("r{r} = {v} = 0b{v:08b}"));
                    }
                    ui.end_row();
                }
            });
        // Ports and pins.
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.pins")).strong());
        ui.label(
            egui::RichText::new(self.t("mcu.pins_hint"))
                .small()
                .color(pal.text_dim),
        );
        let pwm: BTreeMap<String, (f64, f64)> = field(st, "pwm")
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| {
                (
                    field(w, "pin").as_str().unwrap_or_default().to_owned(),
                    (
                        field(w, "hz").as_f64().unwrap_or(0.0),
                        field(w, "duty").as_f64().unwrap_or(0.0),
                    ),
                )
            })
            .collect();
        let mut clicked = None;
        for (port, bits) in [("B", 6u8), ("C", 6), ("D", 8)] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                ui.label(mono(format!("PORT{port} ")));
                for b in (0..bits).rev() {
                    let name = format!("P{port}{b}");
                    let uno = arduino_name(&name);
                    let wave = pwm.get(&name).copied();
                    let (resp, what) = self.mcu_pin(ui, st, &name, &uno, wave.map(|w| w.1));
                    let mut hover = self.tr.tf(
                        "mcu.pin_hover",
                        &[("pin", &name), ("uno", &uno), ("drive", &what)],
                    );
                    if let Some((hz, duty)) = wave {
                        hover.push('\n');
                        hover.push_str(&self.pwm_line(&name, &uno, hz, duty));
                    }
                    if resp.on_hover_text(hover).clicked() {
                        clicked = Some(name);
                    }
                }
            });
        }
        if let Some(name) = clicked {
            self.mcu_toggle_input(&name);
        }
        if !pwm.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(self.t("mcu.pwm")).strong());
            for (pin, (hz, duty)) in &pwm {
                ui.label(mono(self.pwm_line(pin, &arduino_name(pin), *hz, *duty)));
            }
        }
        let pins: Vec<_> = (0..6)
            .map(|b| (format!("PC{b}"), format!("A{b}")))
            .collect();
        self.mcu_analog(ui, &pins, 1);
        let adc = field(st, "adc").as_u64().unwrap_or(0).to_string();
        ui.label(mono(self.tr.tf("mcu.adc_value", &[("value", &adc)])).color(pal.text_dim));
        self.mcu_timers(ui, st);
    }

    fn mcu_changes(&self, ui: &mut egui::Ui, st: &Value) {
        // Recent pin changes (the serial line's bits are in the monitor).
        let usart = field(st, "usart");
        let tx = field(usart, "tx_pin").as_str().unwrap_or("PD1");
        let tx_on = field(usart, "tx") == true;
        let changes: Vec<Value> = field(st, "changes")
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| !(tx_on && field(c, "pin") == tx))
            .cloned()
            .collect();
        if !changes.is_empty() && !self.mcu.running {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(self.t("mcu.changes")).strong());
            for c in changes.iter().rev().take(8) {
                let t = field(c, "t_us").as_f64().unwrap_or(0.0);
                ui.label(mono(format!(
                    "{:>10.3} µs  {} → {}",
                    t,
                    field(c, "pin").as_str().unwrap_or_default(),
                    self.t(&format!(
                        "mcu.drive.{}",
                        field(c, "drive").as_str().unwrap_or("input")
                    ))
                )));
            }
        }
    }

    /// Saves the assembled program as Intel HEX (to flash a real board).
    fn mcu_export_hex(&mut self) {
        let params = json!({ "chip": self.mcu.chip.name(), "source": self.mcu.source });
        let Some(out) = self.exec("mcu.assemble", params) else {
            return;
        };
        if field(&out, "ok") != true {
            self.mcu_load();
            return;
        }
        let hex = field(&out, "hex").as_str().unwrap_or_default().to_owned();
        let name = crate::web_file::download_name_with(&self.file_path, "hex");
        #[cfg(target_arch = "wasm32")]
        let result = crate::web_file::download_bytes(&name, hex.as_bytes(), "text/plain");
        #[cfg(not(target_arch = "wasm32"))]
        let result = {
            use crate::native_file as nf;
            let picked = if nf::available() {
                let start = nf::start_dir(&self.file_path);
                nf::save_export(
                    &self.t("mcu.export_hex"),
                    &self.t("file.filter_hex"),
                    "hex",
                    start.as_deref(),
                    &name,
                )
                .map(|p| p.to_string_lossy().into_owned())
            } else {
                Some(name.clone())
            };
            match picked {
                Some(path) => std::fs::write(&path, &hex)
                    .map(|_| ())
                    .map_err(|e| format!("{path}: {e}")),
                None => return,
            }
        };
        let line = match result {
            Ok(()) => (true, self.tr.tf("mcu.hex_saved", &[("name", &name)])),
            Err(e) => (false, self.tr.tf("file.failed", &[("message", &e)])),
        };
        self.log.push(LogLine {
            hint: false,
            ok: line.0,
            text: line.1,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_assemble_and_name_their_keys() {
        let reg = cc_engine::Registry::builtin();
        for lang in cc_i18n::Lang::ALL {
            let tr = cc_i18n::Catalog::new(lang);
            for (k, ex) in EXAMPLES.iter().enumerate() {
                assert!(tr.has(ex.name), "{}", ex.name);
                for (_, key) in ex.lines {
                    assert!(key.is_empty() || tr.has(key), "{} {key}", lang.code());
                }
                let src = avr_example(&tr, k);
                let out = reg
                    .call(
                        &mut cc_engine::Session::new(),
                        "mcu.assemble",
                        &json!({ "source": src }),
                    )
                    .unwrap();
                assert_eq!(out["ok"], true, "{src}\n{}", out["errors"]);
            }
        }
        // The first example is the engine's tested blink program.
        let tr = cc_i18n::Catalog::new(cc_i18n::Lang::ALL[0]);
        let hex = |src: String| {
            reg.call(
                &mut cc_engine::Session::new(),
                "mcu.assemble",
                &json!({ "source": src }),
            )
            .unwrap()["hex"]
                .clone()
        };
        assert_eq!(
            hex(avr_example(&tr, 0)),
            hex(cc_engine::BLINK_ASM.to_owned())
        );
        assert_eq!(
            hex(avr_example(&tr, 3)),
            hex(cc_engine::TIMER_BLINK_ASM.to_owned())
        );
        assert_eq!(
            hex(avr_example(&tr, 6)),
            hex(cc_engine::ADC_SERIAL_ASM.to_owned())
        );
        // A HEX file's listing assembles back to the same program, data
        // bytes (the greeting text) included.
        for k in 0..EXAMPLES.len() {
            let original = hex(avr_example(&tr, k));
            let d = reg
                .call(
                    &mut cc_engine::Session::new(),
                    "mcu.disassemble",
                    &json!({ "hex": original }),
                )
                .unwrap();
            let listing = hex_listing(ChipKind::Atmega328p, "test.hex", &disassembly(&d));
            assert_eq!(hex(listing), original, "example {k}");
        }
        assert_eq!(arduino_name("PB5"), "D13");
        assert_eq!(arduino_name("PD2"), "D2");
        assert_eq!(arduino_name("PC0"), "A0");
    }
}
