//! The microcontrollers, ATmega328P (Arduino Uno) and STM32F103C8 ("Blue
//! Pill"): assembling programs, running them headless, and a session
//! microcontroller that is stepped, reset and fed pin levels, analog
//! voltages and serial bytes (for the UI's microcontroller tab). What only
//! concerns the STM32 is in [`super::mcu_arm`].

use super::{mcu_arm, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::ComponentKind;
use cc_mcu_vsm::avr::asm::{self, AsmError, Program};
use cc_mcu_vsm::avr::timer::Wave;
use cc_mcu_vsm::avr::usart::MAX_INCOMING;
use cc_mcu_vsm::avr::{self, Atmega328p, FLASH_WORDS, io};
use cc_mcu_vsm::hex::{parse_intel_hex, write_intel_hex};
use cc_mcu_vsm::pins::{DigitalPins, Input};
use cc_mcu_vsm::stm32f1::Stm32f103;
use cc_mcu_vsm::{Logic, PinBus, PinDrive, PinId, Processor, SimTime};
use serde_json::{Map, Value, json};

/// Default clock: the Arduino Uno's 16 MHz crystal.
pub const CLOCK_HZ: u64 = 16_000_000;
/// Most cycles one run or step may take (6.25 s at 16 MHz).
pub const MAX_CYCLES: u64 = 100_000_000;
const DEFAULT_RUN_CYCLES: u64 = 1_000_000;
const MAX_CHANGES: usize = 100_000;
/// Most pin changes in one answer.
const MAX_REPORTED: usize = 1000;
const MAX_INPUTS: usize = 10_000;
/// Most serial ports a chip has.
const PORTS: usize = 3;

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

/// Timer1 in CTC mode interrupts every 0.5 s (31 250 · 256 cycles) and
/// the handler toggles the LED: a 1 Hz blink while the CPU sleeps
/// (exercise 26).
pub const TIMER_BLINK_ASM: &str = "; Arduino Uno: Timer1 blinks the LED on pin 13 (PB5) at 1 Hz
        .org 0
        rjmp main
        .org OC1Aaddr       ; Timer1 compare A interrupt
        rjmp tick
        .org 0x34
main:
        sbi DDRB, DDB5      ; PB5 is an output
        ldi r16, high(31249)
        sts OCR1AH, r16     ; high byte first (16-bit register)
        ldi r16, low(31249)
        sts OCR1AL, r16     ; 31250 counts of 16 us = 0.5 s
        ldi r16, (1<<WGM12)|(1<<CS12)
        sts TCCR1B, r16     ; CTC mode, clock / 256
        ldi r16, 1<<OCIE1A
        sts TIMSK1, r16     ; interrupt on compare match A
        ldi r16, 1<<SE
        out SMCR, r16       ; sleep (idle) between interrupts
        sei
loop:
        sleep
        rjmp loop

tick:
        sbi PINB, PINB5     ; toggle the LED
        reti
";

/// Reads the potentiometer on A0 every 100 ms, prints the value at 9600
/// baud and sets the PWM duty of D6 (OC0A) to value / 4 (exercise 26).
pub const ADC_SERIAL_ASM: &str =
    "; Arduino Uno: potentiometer on A0 -> serial port and LED brightness on D6
        .org 0
        rjmp main
        .org 0x34
main:
        ldi r16, 103
        sts UBRR0L, r16     ; 9600 baud: 16 MHz / (16 * 104)
        ldi r16, 1<<TXEN0
        sts UCSR0B, r16     ; transmitter on (8 data bits, no parity, 1 stop)
        sbi DDRD, DDD6      ; D6 (OC0A) is an output
        ldi r16, (1<<COM0A1)|(1<<WGM01)|(1<<WGM00)
        out TCCR0A, r16     ; fast PWM on OC0A
        ldi r16, (1<<CS01)|(1<<CS00)
        out TCCR0B, r16     ; clock / 64: 976.6 Hz
        ldi r16, 1<<REFS0
        sts ADMUX, r16      ; reference AVCC (5 V), channel A0
        ldi r16, (1<<ADEN)|(1<<ADPS2)|(1<<ADPS1)|(1<<ADPS0)
        sts ADCSRA, r16     ; ADC on, clock / 128
loop:
        lds r16, ADCSRA
        ori r16, 1<<ADSC
        sts ADCSRA, r16     ; start a conversion
wait:
        lds r16, ADCSRA
        sbrc r16, ADSC      ; ADSC stays 1 while converting
        rjmp wait
        lds r24, ADCL       ; read ADCL first, then ADCH
        lds r25, ADCH       ; r25:r24 = 0..1023
        movw r22, r24
        lsr r23
        ror r22
        lsr r23
        ror r22
        out OCR0A, r22      ; duty = value / 4
        rcall print
        rcall pause
        rjmp loop

print:                      ; r25:r24 in decimal, then CR LF
        ldi r20, 0
p1:     rcall div10
        subi r18, -'0'      ; remainder as a digit
        push r18
        inc r20
        mov r16, r24
        or r16, r25
        brne p1
p2:     pop r17
        rcall send
        dec r20
        brne p2
        ldi r17, 13
        rcall send
        ldi r17, 10
        rcall send
        ret

div10:                      ; r25:r24 / 10 -> r25:r24, remainder r18
        clr r18
        ldi r19, 16
d1:     lsl r24
        rol r25
        rol r18
        cpi r18, 10
        brlo d2
        subi r18, 10
        inc r24
d2:     dec r19
        brne d1
        ret

send:                       ; send r17 when the transmitter is free
        lds r16, UCSR0A
        sbrs r16, UDRE0
        rjmp send
        sts UDR0, r17
        ret

pause:                      ; 98 Timer0 overflows of 1.024 ms
        ldi r19, 98
pa1:    sbis TIFR0, TOV0
        rjmp pa1
        sbi TIFR0, TOV0     ; clear the flag by writing one
        dec r19
        brne pa1
        ret
";

/// Program of the `uno_bus_dac` example: PORTD counts up, one step every
/// 128 clock cycles (8 µs), 256 steps make a 488 Hz ramp.
pub const UNO_RAMP_ASM: &str = "; Count on PORTD (D0 to D7), one step every 8 us
        ldi r16, 0xFF
        out DDRD, r16       ; D0 .. D7 are outputs
        clr r17
loop:
        out PORTD, r17      ; all eight lines change at once
        inc r17             ; after 255 comes 0
        ldi r18, 41
wait:
        dec r18
        brne wait           ; 41 rounds: 122 cycles
        nop
        rjmp loop           ; 128 cycles in all
";

/// The `uno_panel` example's program (exercise 27): Timer1 blinks the LED
/// on D13 at 1 Hz, the button on D2 (INT0, internal pull-up) lights the
/// LED on D8 while it is held, and the voltage on A0 sets the PWM duty of
/// D6 and is printed five times a second.
pub const UNO_PANEL_ASM: &str =
    "; Arduino Uno: blink, button, analog input, PWM and serial port together
        .org 0
        rjmp main
        .org INT0addr       ; the button on D2 changed
        rjmp button
        .org OC1Aaddr       ; Timer1 compare A interrupt, every 0.5 s
        rjmp tick
        .org 0x34
main:
        sbi DDRB, DDB5      ; D13 is an output (blinking LED)
        sbi DDRB, DDB0      ; D8 is an output (button LED)
        sbi DDRD, DDD6      ; D6 is an output (PWM)
        sbi PORTD, PORTD2   ; pull-up on D2: high until the button is pressed
        ldi r16, 1<<ISC00
        sts EICRA, r16      ; INT0 on any change
        sbi EIMSK, INT0
        ldi r16, high(31249)
        sts OCR1AH, r16
        ldi r16, low(31249)
        sts OCR1AL, r16     ; 31250 counts of 16 us = 0.5 s
        ldi r16, (1<<WGM12)|(1<<CS12)
        sts TCCR1B, r16     ; CTC mode, clock / 256
        ldi r16, 1<<OCIE1A
        sts TIMSK1, r16
        ldi r16, (1<<COM0A1)|(1<<WGM01)|(1<<WGM00)
        out TCCR0A, r16     ; fast PWM on D6 (OC0A)
        ldi r16, (1<<CS01)|(1<<CS00)
        out TCCR0B, r16     ; clock / 64: 976.6 Hz
        ldi r16, 103
        sts UBRR0L, r16     ; 9600 baud
        ldi r16, 1<<TXEN0
        sts UCSR0B, r16
        ldi r16, 1<<REFS0
        sts ADMUX, r16      ; A0 against 5 V
        ldi r16, (1<<ADEN)|(1<<ADPS2)|(1<<ADPS1)|(1<<ADPS0)
        sts ADCSRA, r16
        sei
loop:
        lds r16, ADCSRA
        ori r16, 1<<ADSC
        sts ADCSRA, r16     ; measure A0
wait:
        lds r16, ADCSRA
        sbrc r16, ADSC
        rjmp wait
        lds r24, ADCL       ; read ADCL first, then ADCH
        lds r25, ADCH       ; r25:r24 = 0..1023
        movw r22, r24
        lsr r23
        ror r22
        lsr r23
        ror r22
        out OCR0A, r22      ; duty = value / 4
        rcall print
        rcall pause
        rjmp loop

tick:                       ; SBI changes no flag, so nothing to save
        sbi PINB, PINB5     ; toggle D13
        reti

button:
        sbis PIND, PIND2    ; low: pressed
        sbi PORTB, PORTB0
        sbic PIND, PIND2    ; high: released
        cbi PORTB, PORTB0
        reti

print:                      ; r25:r24 in decimal, then CR LF
        ldi r20, 0
p1:     rcall div10
        subi r18, -'0'
        push r18
        inc r20
        mov r16, r24
        or r16, r25
        brne p1
p2:     pop r17
        rcall send
        dec r20
        brne p2
        ldi r17, 13
        rcall send
        ldi r17, 10
        rcall send
        ret

div10:                      ; r25:r24 / 10 -> r25:r24, remainder r18
        clr r18
        ldi r19, 16
d1:     lsl r24
        rol r25
        rol r18
        cpi r18, 10
        brlo d2
        subi r18, 10
        inc r24
d2:     dec r19
        brne d1
        ret

send:                       ; send r17 when the transmitter is free
        lds r16, UCSR0A
        sbrs r16, UDRE0
        rjmp send
        sts UDR0, r17
        ret

pause:                      ; 195 Timer0 overflows of 1.024 ms = 0.2 s
        ldi r19, 195
pa1:    sbis TIFR0, TOV0
        rjmp pa1
        sbi TIFR0, TOV0
        dec r19
        brne pa1
        ret
";

/// The chips there are models of, by their `chip` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipKind {
    Atmega328p,
    Stm32f103c8,
}

impl ChipKind {
    pub const ALL: [ChipKind; 2] = [ChipKind::Atmega328p, ChipKind::Stm32f103c8];

    pub fn name(self) -> &'static str {
        match self {
            ChipKind::Atmega328p => "atmega328p",
            ChipKind::Stm32f103c8 => "stm32f103c8",
        }
    }

    /// The chip on a microcontroller board of the schematic.
    pub fn of_board(kind: ComponentKind) -> Option<Self> {
        match kind {
            ComponentKind::ArduinoUno => Some(ChipKind::Atmega328p),
            ComponentKind::BluePill => Some(ChipKind::Stm32f103c8),
            _ => None,
        }
    }

    /// The chip a command names; the ATmega328P when it names none.
    fn given(p: &Value) -> Result<Self> {
        let Some(name) = p.get("chip") else {
            return Ok(ChipKind::Atmega328p);
        };
        Self::ALL
            .into_iter()
            .find(|c| name.as_str() == Some(c.name()))
            .ok_or_else(|| {
                EngineError::InvalidParams("chip must be \"atmega328p\" or \"stm32f103c8\"".into())
            })
    }

    fn pin(self, name: &str) -> Option<PinId> {
        match self {
            ChipKind::Atmega328p => avr::pin_by_name(name),
            ChipKind::Stm32f103c8 => mcu_arm::pin_by_name(name),
        }
    }

    fn pin_name(self, pin: PinId) -> String {
        match self {
            ChipKind::Atmega328p => avr::pin_name(pin),
            ChipKind::Stm32f103c8 => mcu_arm::pin_name(pin),
        }
    }

    fn pins(self) -> Vec<PinId> {
        match self {
            ChipKind::Atmega328p => (0..24u16)
                .map(PinId)
                .filter(|p| avr::pin_by_name(&avr::pin_name(*p)) == Some(*p))
                .collect(),
            ChipKind::Stm32f103c8 => mcu_arm::pins(),
        }
    }
}

/// The processor of a session microcontroller.
#[derive(Debug, Clone)]
pub enum Chip {
    Avr(Box<Atmega328p>),
    Stm32(Box<Stm32f103>),
}

impl Chip {
    pub fn kind(&self) -> ChipKind {
        match self {
            Chip::Avr(_) => ChipKind::Atmega328p,
            Chip::Stm32(_) => ChipKind::Stm32f103c8,
        }
    }

    pub(crate) fn processor(&self) -> &dyn Processor {
        match self {
            Chip::Avr(c) => c.as_ref(),
            Chip::Stm32(c) => c.as_ref(),
        }
    }

    pub(crate) fn processor_mut(&mut self) -> &mut dyn Processor {
        match self {
            Chip::Avr(c) => c.as_mut(),
            Chip::Stm32(c) => c.as_mut(),
        }
    }

    pub(crate) fn drive(&self, pin: PinId) -> PinDrive {
        match self {
            Chip::Avr(c) => c.drive(pin),
            Chip::Stm32(c) => c.drive(pin),
        }
    }

    /// Sends bytes to the receiver of a serial port (from 0), or of the one
    /// in use, as a terminal does; returns how many wait there.
    pub(crate) fn receive(&mut self, port: Option<u8>, bytes: &[u8]) -> cc_mcu_vsm::Result<usize> {
        receive(self.processor_mut(), port, bytes)?;
        Ok(match self {
            Chip::Avr(c) => c.serial_waiting(),
            Chip::Stm32(c) => {
                let port = port.unwrap_or_else(|| c.serial_port());
                let ports = c.serial_ports();
                ports.get(usize::from(port)).map_or(0, |p| p.waiting)
            }
        })
    }

    /// The serial bytes sent since `seen` (of each port), which is brought
    /// up to date: the text of the port in use and, on a chip with several,
    /// what each sent by port name.
    pub(crate) fn sent_since(
        &self,
        seen: &mut [usize; PORTS],
    ) -> (String, Option<Map<String, Value>>) {
        let (used, names) = match self {
            Chip::Avr(_) => (0, Vec::new()),
            Chip::Stm32(c) => (
                usize::from(c.serial_port()),
                c.serial_ports().into_iter().map(|p| p.name).collect(),
            ),
        };
        let mut serial = String::new();
        let mut serials = Map::new();
        for (port, seen) in seen.iter_mut().enumerate().take(names.len().max(1)) {
            let (new, all): (Vec<u8>, usize) = match self {
                Chip::Avr(c) => {
                    let all = c.serial_sent();
                    (all.iter().skip(*seen).map(|(_, b)| *b).collect(), all.len())
                }
                Chip::Stm32(c) => {
                    let all = c.serial_sent(port as u8);
                    (all.iter().skip(*seen).copied().collect(), all.len())
                }
            };
            *seen = all;
            let text = String::from_utf8_lossy(&new).into_owned();
            if let Some(name) = names.get(port).filter(|_| !text.is_empty()) {
                serials.insert(name.clone(), json!(text));
            }
            if port == used {
                serial = text;
            }
        }
        (serial, (!names.is_empty()).then_some(serials))
    }

    /// Everything sent since the last call, as [`Chip::sent_since`]; the
    /// chip's record is emptied, so it cannot fill up in a long run.
    pub(crate) fn take_sent(&mut self) -> (String, Option<Map<String, Value>>) {
        let out = self.sent_since(&mut [0; PORTS]);
        match self {
            Chip::Avr(c) => c.clear_serial_sent(),
            Chip::Stm32(c) => c.clear_serial_sent(),
        }
        out
    }

    /// Slips of the program that the real chip passes over in silence.
    pub(crate) fn notes(&self) -> &[String] {
        match self {
            Chip::Avr(_) => &[],
            Chip::Stm32(c) => c.notes(),
        }
    }
}

/// A microcontroller kept in the session.
#[derive(Debug, Clone)]
pub struct McuRun {
    pub cpu: Chip,
    pub pins: DigitalPins,
    /// Program address (of a word on the ATmega328P, of a byte on the
    /// STM32) → source line, when loaded from assembly.
    pub lines: Vec<(u32, usize)>,
    /// The fault that stopped the program, until a reset.
    pub fault: Option<String>,
    /// Pin changes already reported.
    seen: usize,
    /// Serial bytes already reported, of each port.
    serial_seen: [usize; PORTS],
}

impl McuRun {
    fn new(cpu: Chip, lines: Vec<(u32, usize)>) -> Self {
        let pins = match cpu.kind() {
            ChipKind::Atmega328p => DigitalPins::new(5.0, MAX_CHANGES),
            ChipKind::Stm32f103c8 => mcu_arm::pin_bus(MAX_CHANGES),
        };
        Self {
            cpu,
            pins,
            lines,
            fault: None,
            seen: 0,
            serial_seen: [0; PORTS],
        }
    }

    /// The source line of a program address.
    pub(super) fn line(&self, address: u32) -> Option<usize> {
        self.lines
            .iter()
            .find(|(a, _)| *a == address)
            .map(|(_, l)| *l)
    }
}

/// The program of a run: the chip with it in its flash, its line map and
/// its size in bytes; or its errors.
pub(crate) enum Build {
    Chip(Chip, Vec<(u32, usize)>, usize),
    Errors(Vec<AsmError>),
}

/// A chip at power-on with a program in its flash.
pub(crate) fn build_chip(kind: ChipKind, program: &cc_doc::Program, clock: u64) -> Result<Build> {
    let invalid = |e: cc_mcu_vsm::VsmError| EngineError::InvalidParams(e.to_string());
    Ok(match kind {
        ChipKind::Atmega328p => match load_program(program)? {
            Loaded::Program(words, lines) => {
                let cpu = Atmega328p::from_words(&words, clock).map_err(invalid)?;
                let lines = lines.iter().map(|(a, l)| (u32::from(*a), *l)).collect();
                Build::Chip(Chip::Avr(Box::new(cpu)), lines, words.len() * 2)
            }
            Loaded::Errors(e) => Build::Errors(e),
        },
        ChipKind::Stm32f103c8 => match mcu_arm::load_program(program)? {
            mcu_arm::Loaded::Program(image, lines) => {
                let cpu = Stm32f103::new(&image).map_err(invalid)?;
                Build::Chip(Chip::Stm32(Box::new(cpu)), lines, image.len())
            }
            mcu_arm::Loaded::Errors(e) => Build::Errors(e),
        },
    })
}

/// Builds the chip a command describes, with its program loaded.
fn build(p: &Value) -> Result<Build> {
    let kind = ChipKind::given(p)?;
    if kind == ChipKind::Stm32f103c8 && p.get("clock_hz").is_some() {
        return Err(EngineError::InvalidParams(
            "the STM32 has no clock_hz: it starts at 8 MHz and the program sets its clock".into(),
        ));
    }
    build_chip(kind, &given_program(p)?, clock(p))
}

fn chip_schema() -> Value {
    let names: Vec<&str> = ChipKind::ALL.iter().map(|c| c.name()).collect();
    json!({ "type": "string", "enum": names })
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

fn volts_schema() -> Value {
    json!({ "type": "number", "minimum": -0.5, "maximum": 5.5 })
}

fn port_schema() -> Value {
    json!({ "type": "integer", "minimum": 1, "maximum": PORTS })
}

/// Most characters one mcu.serial_send or run input may carry.
const MAX_SERIAL_TEXT: usize = 4096;

pub fn specs() -> Vec<CommandSpec> {
    let program = json!({
        "chip": chip_schema(),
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
                "type": "object", "required": ["at_us"],
                "properties": {
                    "pin": { "type": "string", "maxLength": 8 },
                    "at_us": { "type": "number", "minimum": 0, "maximum": 1e9 },
                    "level": level_schema(),
                    "volts": volts_schema(),
                    "serial": { "type": "string", "maxLength": MAX_SERIAL_TEXT },
                    "port": port_schema()
                },
                "additionalProperties": false
            }
        }),
    );
    run_props.insert("memory".into(), memory_schema());
    run_props.insert("eeprom".into(), eeprom_schema());
    vec![
        CommandSpec {
            id: "mcu.assemble",
            category: "mcu",
            summary: "Assemble a program for `chip`: atmega328p (Arduino Uno, the default) in AVR assembly (Atmel syntax: labels, .org/.equ/.def/.db/.dw, register names like PORTB and bit names like PB5; code addresses in words), or stm32f103c8 (Blue Pill, Cortex-M3) in ARM unified syntax with GNU directives (@ comments, .word/.equ/.thumb_func/.bss, `ldr r0, =value`, register names like GPIOC_ODR; the program begins with its vector table, in byte addresses). Returns the program as Intel HEX (to flash a real board), the listing and labels, or every error with its line.",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["source"],
                "properties": { "chip": chip_schema(), "source": source_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ok": { "type": "boolean" }, "errors": { "type": "array" }, "hex": { "type": "string" }, "bytes": { "type": "integer" } } }),
            handler: assemble,
        },
        CommandSpec {
            id: "mcu.disassemble",
            category: "mcu",
            summary: "List the instructions of a program given as Intel HEX (or assembly `source`) for `chip` (atmega328p by default, or stm32f103c8), with their addresses.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "chip": chip_schema(), "source": source_schema(), "hex": hex_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "lines": { "type": "array" } } }),
            handler: disassemble,
        },
        CommandSpec {
            id: "mcu.run",
            category: "mcu",
            summary: "Run a program (assembly `source` or Intel `hex`, e.g. exported from the Arduino IDE) on its own, without a circuit, from reset: until a BREAK (BKPT) instruction (default), `max_cycles` (default 1 000 000 = 62.5 ms at 16 MHz), a sleep nothing can wake, or a fault. `chip` is atmega328p (default; timers with PWM, USART, ADC, EEPROM and watchdog are modelled) or stm32f103c8 (Cortex-M3 core with NVIC and SysTick, clock tree, GPIO ports, external interrupts, TIM1 to TIM4 with PWM, USART1 to USART3 and both ADCs; no DMA, SPI, I2C, watchdog, USB or CAN). `inputs` act at given times: a pin level (a button on PD2 at 100 µs: {\"pin\": \"PD2\", \"at_us\": 100, \"level\": \"low\"}), a voltage for the ADC ({\"pin\": \"PC0\", \"at_us\": 0, \"volts\": 2.5}) or text for the serial receiver ({\"at_us\": 0, \"serial\": \"hello\\n\"}; on the STM32 of the USART the program turns on first, or of `port` 1 to 3). Returns registers, flags, ports, pin drives, every pin change with its time, the serial output, timers and PWM waves; for the STM32 also its clocks, interrupts, SysTick, the text of every USART (`serials`), why a PWM wave does not reach its pin (`blocked`) and `notes` on common slips such as a peripheral whose clock is off.",
            mutates: false,
            input_schema: json!({ "type": "object", "properties": run_props, "additionalProperties": false }),
            output_schema: json!({ "type": "object", "properties": { "stop": { "type": "string" }, "cycles": { "type": "integer" }, "registers": { "type": "array" }, "changes": { "type": "array" } } }),
            handler: run,
        },
        CommandSpec {
            id: "mcu.load",
            category: "mcu",
            summary: "Load a program (assembly `source` or Intel `hex`) into the session's microcontroller, a `chip` atmega328p (default) or stm32f103c8, and reset it, for mcu.step. Assembly errors are listed with their lines and nothing is loaded.",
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
                    "memory": memory_schema(),
                    "eeprom": eeprom_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "stop": { "type": "string" }, "pc": { "type": "integer" } } }),
            handler: step,
        },
        CommandSpec {
            id: "mcu.set_input",
            category: "mcu",
            summary: "Apply a level (\"high\", \"low\"; \"float\" lets it float again) or a voltage (`volts`, for the ADC: a potentiometer on PC0 = A0) to a pin of the session's microcontroller from outside, as a button, a sensor or another chip would.",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["pin"],
                "properties": {
                    "pin": { "type": "string", "maxLength": 8 },
                    "level": level_schema(),
                    "volts": volts_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: set_input,
        },
        CommandSpec {
            id: "mcu.state",
            category: "mcu",
            summary: "The session microcontroller's registers, flags, stack pointer, ports, pin drives and next instruction; timers, PWM waves, serial port and ADC, on the STM32 also clocks, interrupts and SysTick. `memory` adds a range of data memory (on the STM32 of flash or SRAM, by address) and `eeprom` a range of the EEPROM.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "memory": memory_schema(), "eeprom": eeprom_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object" }),
            handler: state,
        },
        CommandSpec {
            id: "mcu.reset",
            category: "mcu",
            summary: "Reset the session's microcontroller: registers, memory and pins as at power-on, the program and the EEPROM kept.",
            mutates: false,
            input_schema: json!({ "type": "object", "additionalProperties": false }),
            output_schema: json!({ "type": "object" }),
            handler: reset,
        },
        CommandSpec {
            id: "mcu.serial_send",
            category: "mcu",
            summary: "Send text to the session microcontroller's serial receiver (USART0 of the ATmega328P, RXD = PD0; on the STM32 the USART the program turns on first, or `port` 1 to 3), as a serial terminal would: the bytes arrive one frame after another at the baud rate the program set, once its receiver is enabled. What the program sends comes back in the `serial` field of mcu.step and mcu.state. With `ref` the text goes to that board (Arduino Uno or Blue Pill) of the running live simulation instead; its output comes back in the indicators of sim.live_advance.",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["text"],
                "properties": {
                    "text": { "type": "string", "maxLength": MAX_SERIAL_TEXT },
                    "port": port_schema(),
                    "ref": { "type": "string", "maxLength": 200 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "waiting": { "type": "integer" } } }),
            handler: serial_send,
        },
        CommandSpec {
            id: "mcu.flash",
            category: "mcu",
            summary: "Store a program (assembly `source`, or Intel `hex` such as the Arduino IDE exports) in a microcontroller board on the schematic: an Arduino Uno (kind arduino_uno, AVR assembly) or a Blue Pill (kind blue_pill, an STM32F103C8 with ARM assembly in unified syntax); `erase` removes it. A path (SH1.U1) means the board in that place of its sheet alone. sim.run_tran and sim.live_start then run it with the circuit around the board. A program with errors is refused with every error and its line.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 200 },
                    "source": source_schema(),
                    "hex": hex_schema(),
                    "erase": { "type": "boolean" }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" }, "chip": chip_schema(), "bytes": { "type": "integer" }, "words": { "type": "integer" } } }),
            handler: flash,
        },
        CommandSpec {
            id: "mcu.read_program",
            category: "mcu",
            summary: "The program stored in a microcontroller board on the schematic, as given to mcu.flash: `format` asm, hex or none, `text`, and the board's `chip`.",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["ref"],
                "properties": { "ref": { "type": "string", "maxLength": 200 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "chip": chip_schema(), "format": { "type": "string" }, "text": { "type": "string" } } }),
            handler: read_program,
        },
    ]
}

fn eeprom_schema() -> Value {
    json!({
        "type": "object", "required": ["from", "count"],
        "properties": {
            "from": { "type": "integer", "minimum": 0, "maximum": 1023 },
            "count": { "type": "integer", "minimum": 1, "maximum": 1024 }
        },
        "additionalProperties": false
    })
}

fn memory_schema() -> Value {
    json!({
        "type": "object", "required": ["from", "count"],
        "properties": {
            "from": { "type": "integer", "minimum": 0, "maximum": u32::MAX },
            "count": { "type": "integer", "minimum": 1, "maximum": 2304 }
        },
        "additionalProperties": false
    })
}

pub(super) fn errors_json(errors: &[AsmError]) -> Value {
    Value::Array(
        errors
            .iter()
            .map(|e| json!({ "line": e.line, "message": e.message }))
            .collect(),
    )
}

pub(crate) fn errors_text(errors: &[AsmError]) -> String {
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

/// The program given as `source` or `hex`.
fn given_program(p: &Value) -> Result<cc_doc::Program> {
    let text = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
    match (text("source"), text("hex")) {
        (Some(text), None) => Ok(cc_doc::Program::Asm { text }),
        (None, Some(text)) => Ok(cc_doc::Program::Hex { text }),
        _ => Err(EngineError::InvalidParams(
            "give the program as `source` (assembly) or `hex` (Intel HEX), one of them".into(),
        )),
    }
}

/// Assembles or decodes a program.
fn load_program(p: &cc_doc::Program) -> Result<Loaded> {
    match p {
        cc_doc::Program::Asm { text } => Ok(match asm::assemble(text) {
            Ok(Program { words, listing, .. }) => {
                let lines = listing.iter().map(|l| (l.address, l.line)).collect();
                Loaded::Program(words, lines)
            }
            Err(e) => Loaded::Errors(e),
        }),
        cc_doc::Program::Hex { text } => {
            let image =
                parse_intel_hex(text).map_err(|e| EngineError::InvalidParams(e.to_string()))?;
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
    }
}

fn clock(p: &Value) -> u64 {
    p.get("clock_hz")
        .and_then(Value::as_u64)
        .unwrap_or(CLOCK_HZ)
}

/// Something applied from outside at a time.
#[derive(Debug, Clone, PartialEq)]
enum Event {
    Level(PinId, Logic),
    Volts(PinId, f64),
    /// Bytes for the receiver of a port (from 0), or of the one in use.
    Serial(Option<u8>, Vec<u8>),
}

/// The bytes of an [`Event::Serial`] to the chip.
fn receive<P: Processor + ?Sized>(
    cpu: &mut P,
    port: Option<u8>,
    bytes: &[u8],
) -> cc_mcu_vsm::Result<()> {
    match port {
        Some(k) => cpu.serial_receive_on(k, bytes),
        None => cpu.serial_receive(bytes),
    }
}

/// The serial port of a command, for a chip that has several.
fn serial_port(chip: ChipKind, p: &Value) -> Result<Option<u8>> {
    match (chip, p.get("port")) {
        (ChipKind::Atmega328p, Some(_)) => Err(EngineError::InvalidParams(
            "the ATmega328P has one serial port: give no `port`".into(),
        )),
        _ => Ok(mcu_arm::port(p)),
    }
}

/// A level or a voltage for a pin, from `level` or `volts`.
fn pin_input(chip: ChipKind, p: &Value) -> Result<Event> {
    let pin = pin(chip, p)?;
    match (p.get("level"), p.get("volts").and_then(Value::as_f64)) {
        (Some(_), None) => Ok(Event::Level(pin, level(p)?)),
        (None, Some(v)) if v.is_finite() && (-0.5..=5.5).contains(&v) => Ok(Event::Volts(pin, v)),
        (None, Some(_)) => Err(EngineError::InvalidParams(
            "volts must be -0.5..5.5 V".into(),
        )),
        _ => Err(EngineError::InvalidParams(
            "give either `level` or `volts`".into(),
        )),
    }
}

fn apply(run: &mut McuRun, e: &Event) -> std::result::Result<(), String> {
    match e {
        Event::Level(pin, l) => run.pins.set_input(*pin, *l),
        Event::Volts(pin, v) => run.pins.set_voltage(*pin, *v),
        Event::Serial(port, bytes) => {
            receive(run.cpu.processor_mut(), *port, bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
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

fn pin(chip: ChipKind, p: &Value) -> Result<PinId> {
    let name = p.get("pin").and_then(Value::as_str).unwrap_or_default();
    chip.pin(name).ok_or_else(|| {
        let there = match chip {
            ChipKind::Atmega328p => "PB0..PB5, PC0..PC5, PD0..PD7",
            ChipKind::Stm32f103c8 => "PA0..PA15, PB0..PB15, PC13..PC15",
        };
        EngineError::InvalidParams(format!("no general I/O pin {name:?} ({there})"))
    })
}

fn assemble(_: &mut Session, p: &Value) -> Result<Value> {
    let source = super::str_param(p, "source")?;
    if ChipKind::given(p)? == ChipKind::Stm32f103c8 {
        return Ok(mcu_arm::assemble(source));
    }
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
    if ChipKind::given(p)? == ChipKind::Stm32f103c8 {
        return mcu_arm::disassemble(&given_program(p)?);
    }
    let words = match load_program(&given_program(p)?)? {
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

pub(crate) fn drive_name(d: PinDrive) -> &'static str {
    match d {
        PinDrive::High => "high",
        PinDrive::Low => "low",
        PinDrive::PullUp => "pullup",
        PinDrive::PullDown => "pulldown",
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

/// The state of a microcontroller as JSON.
fn state_json(run: &McuRun, memory: Option<&Value>, eeprom: Option<&Value>) -> Result<Value> {
    let mut out = Map::new();
    let kind = run.cpu.kind();
    let c = run.cpu.processor();
    out.insert("chip".into(), json!(kind.name()));
    out.insert("clock_hz".into(), json!(c.clock_hz()));
    out.insert("cycles".into(), json!(c.cycles()));
    out.insert("time_us".into(), json!(c.time().0 as f64 / 1e6));
    out.insert("instructions".into(), json!(c.instructions()));
    out.insert("sleeping".into(), json!(c.is_sleeping()));
    let mut pins = Map::new();
    let mut levels = Map::new();
    let mut inputs = Map::new();
    for p in kind.pins() {
        let name = kind.pin_name(p);
        pins.insert(name.clone(), json!(drive_name(run.cpu.drive(p))));
        levels.insert(name.clone(), json!(logic_name(run.pins.read(p))));
        match run.pins.input(p) {
            Some(Input::Level(l)) => {
                inputs.insert(name, json!(logic_name(l)));
            }
            Some(Input::Volts(v)) => {
                inputs.insert(name, json!(v));
            }
            None => {}
        }
    }
    out.insert("pins".into(), Value::Object(pins));
    out.insert("levels".into(), Value::Object(levels));
    out.insert("inputs".into(), Value::Object(inputs));
    if let Some(f) = &run.fault {
        out.insert("fault".into(), json!(f));
    }
    match &run.cpu {
        Chip::Avr(c) => avr_state(run, c, &mut out, memory, eeprom)?,
        Chip::Stm32(c) => {
            if eeprom.is_some() {
                return Err(EngineError::InvalidParams(
                    "the STM32F103 has no EEPROM".into(),
                ));
            }
            mcu_arm::state(run, c, &mut out, memory)?;
        }
    }
    Ok(Value::Object(out))
}

/// What only the ATmega328P has.
fn avr_state(
    run: &McuRun,
    c: &Atmega328p,
    out: &mut Map<String, Value>,
    memory: Option<&Value>,
    eeprom: Option<&Value>,
) -> Result<()> {
    out.insert("pc".into(), json!(c.pc()));
    out.insert("pc_bytes".into(), json!(u32::from(c.pc()) * 2));
    out.insert("line".into(), json!(run.line(c.pc().into())));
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
    if c.is_sleeping() {
        let mode = match c.sleep_mode() {
            0 => "idle",
            1 => "adc_noise_reduction",
            2 => "power_down",
            3 => "power_save",
            6 => "standby",
            _ => "extended_standby",
        };
        out.insert("sleep_mode".into(), json!(mode));
    }
    let timers: Vec<Value> = c
        .timer_info()
        .iter()
        .map(|t| {
            let mode = match t.wave {
                Wave::Normal => "normal",
                Wave::Ctc => "ctc",
                Wave::Fast => "fast_pwm",
                Wave::Phase => "phase_correct_pwm",
                Wave::PhaseFreq => "phase_frequency_correct_pwm",
            };
            json!({ "name": t.name, "mode": mode, "divisor": t.divisor, "external_clock": t.external, "tcnt": t.tcnt, "top": t.top })
        })
        .collect();
    out.insert("timers".into(), Value::Array(timers));
    let pwm: Vec<Value> = c
        .pwm_outputs()
        .iter()
        .map(|w| json!({ "pin": avr::pin_name(w.pin), "hz": w.hz, "duty": w.duty }))
        .collect();
    out.insert("pwm".into(), Value::Array(pwm));
    let b = c.peek(cc_mcu_vsm::avr::usart::UCSR0B);
    out.insert(
        "usart".into(),
        json!({
            "baud": c.serial_baud(),
            "tx": b >> 3 & 1 != 0,
            "rx": b >> 4 & 1 != 0,
            "sent": c.serial_sent().len(),
            "waiting": c.serial_waiting()
        }),
    );
    out.insert("adc".into(), json!(c.adc_result()));
    out.insert("resets".into(), json!(c.resets()));
    if let Some(m) = memory {
        let from = m.get("from").and_then(Value::as_u64).unwrap_or(0);
        let count = m.get("count").and_then(Value::as_u64).unwrap_or(0);
        let bytes: Vec<u8> = (from..from.saturating_add(count).min(u64::from(io::RAMEND) + 1))
            .map(|a| c.peek(a as u16))
            .collect();
        out.insert("memory".into(), json!({ "from": from, "bytes": bytes }));
    }
    if let Some(m) = eeprom {
        let from = m.get("from").and_then(Value::as_u64).unwrap_or(0) as usize;
        let count = m.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let bytes: Vec<u8> = c.eeprom().iter().skip(from).take(count).copied().collect();
        out.insert("eeprom".into(), json!({ "from": from, "bytes": bytes }));
    }
    Ok(())
}

/// Adds the serial bytes sent since the last report, as text: `serial`, of
/// the port in use, and on a chip with several `serials`, by port name.
fn add_serial(run: &mut McuRun, out: &mut Value) {
    let Value::Object(m) = out else { return };
    let (serial, serials) = run.cpu.sent_since(&mut run.serial_seen);
    m.insert("serial".into(), json!(serial));
    if let Some(serials) = serials {
        m.insert("serials".into(), Value::Object(serials));
    }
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
/// (time, event), sorted. A sleeping chip with interrupts enabled sleeps
/// on while a peripheral is busy (it may wake it); with `wait_inputs` it
/// sleeps out the cycle budget (levels may still come from outside,
/// between calls) instead of stopping.
fn execute(
    run: &mut McuRun,
    max_cycles: u64,
    max_instructions: u64,
    until_break: bool,
    inputs: &[(SimTime, Event)],
    wait_inputs: bool,
) -> Ended {
    if run.fault.is_some() {
        return Ended::Fault;
    }
    let budget = Budget {
        max_cycles,
        max_instructions,
        until_break,
        wait_inputs,
    };
    // One copy of the loop for each chip: it runs for every instruction.
    let ended = match &mut run.cpu {
        Chip::Avr(c) => budget.spend(c.as_mut(), &mut run.pins, inputs),
        Chip::Stm32(c) => budget.spend(c.as_mut(), &mut run.pins, inputs),
    };
    ended.unwrap_or_else(|fault| {
        run.fault = Some(fault);
        Ended::Fault
    })
}

/// How long [`execute`] may go on.
struct Budget {
    max_cycles: u64,
    max_instructions: u64,
    until_break: bool,
    wait_inputs: bool,
}

impl Budget {
    fn spend<P: Processor>(
        &self,
        cpu: &mut P,
        pins: &mut DigitalPins,
        inputs: &[(SimTime, Event)],
    ) -> std::result::Result<Ended, String> {
        let end = cpu.cycles().saturating_add(self.max_cycles);
        let last = cpu.instructions().saturating_add(self.max_instructions);
        let mut inputs = inputs.iter().peekable();
        loop {
            while let Some((_, event)) = inputs.next_if(|(at, _)| *at <= cpu.time()) {
                match event {
                    Event::Level(pin, l) => pins.set_input(*pin, *l),
                    Event::Volts(pin, v) => pins.set_voltage(*pin, *v),
                    Event::Serial(port, bytes) => {
                        receive(cpu, *port, bytes).map_err(|e| e.to_string())?;
                    }
                }
            }
            if cpu.cycles() >= end || cpu.instructions() >= last {
                return Ok(Ended::Limit);
            }
            let was_sleeping = cpu.is_sleeping();
            cpu.step(pins).map_err(|e| e.to_string())?;
            pins.commit(cpu.cycles(), cpu.time());
            if cpu.take_break() && self.until_break {
                return Ok(Ended::Break);
            }
            if was_sleeping && cpu.is_sleeping() {
                // Nothing woke it: sleep on to the next input or peripheral
                // event, if any.
                let left = end.saturating_sub(cpu.cycles());
                let busy = cpu.next_event() != u64::MAX;
                let cycle_limited = self.max_instructions == u64::MAX;
                let sleep = match inputs.peek() {
                    Some((at, _)) => {
                        let wait = at.0.saturating_sub(cpu.time().0);
                        let cycles = u128::from(wait) * u128::from(cpu.clock_hz());
                        let cycles = cycles.div_ceil(u128::from(SimTime::PS_PER_S));
                        u64::try_from(cycles).unwrap_or(u64::MAX).min(left)
                    }
                    None if cpu.can_wake() && cycle_limited && (busy || self.wait_inputs) => left,
                    None => return Ok(Ended::Sleep),
                };
                cpu.idle(sleep, pins);
                pins.commit(cpu.cycles(), cpu.time());
            }
        }
    }
}

/// The pin changes since the last report, and how many more there were than
/// the report has room for.
fn changes_json(run: &mut McuRun) -> (Value, usize) {
    let kind = run.cpu.kind();
    let all = run.pins.changes();
    let new: Vec<Value> = all
        .iter()
        .skip(run.seen)
        .take(MAX_REPORTED)
        .map(|ch| {
            json!({
                "cycle": ch.cycle,
                "t_us": ch.time.0 as f64 / 1e6,
                "pin": kind.pin_name(ch.pin),
                "drive": drive_name(ch.drive),
            })
        })
        .collect();
    let left = all.len().saturating_sub(run.seen + new.len());
    run.seen = all.len();
    (Value::Array(new), left)
}

fn finish(run: &mut McuRun, ended: Ended, p: &Value) -> Result<Value> {
    let mut out = state_json(run, p.get("memory"), p.get("eeprom"))?;
    let (changes, left) = changes_json(run);
    if let Value::Object(m) = &mut out {
        m.insert("stop".into(), json!(ended.name()));
        m.insert("changes".into(), changes);
        m.insert(
            "changes_dropped".into(),
            json!(run.pins.dropped() + left as u64),
        );
    }
    add_serial(run, &mut out);
    Ok(out)
}

fn run(_: &mut Session, p: &Value) -> Result<Value> {
    let (cpu, lines) = match build(p)? {
        Build::Chip(c, l, _) => (c, l),
        Build::Errors(e) => return Err(EngineError::InvalidParams(errors_text(&e))),
    };
    let kind = cpu.kind();
    let mut inputs = Vec::new();
    let mut serial_bytes = 0;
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
        let at = SimTime((at_us * 1e6).round() as u64);
        let event = match item.get("serial").and_then(Value::as_str) {
            Some(text) => {
                if item.get("pin").is_some() || item.get("level").is_some() {
                    return Err(EngineError::InvalidParams(
                        "a serial input takes no pin or level".into(),
                    ));
                }
                serial_bytes += text.len();
                Event::Serial(serial_port(kind, item)?, text.as_bytes().to_vec())
            }
            None if item.get("port").is_some() => {
                return Err(EngineError::InvalidParams(
                    "`port` goes with a `serial` input".into(),
                ));
            }
            None => pin_input(kind, item)?,
        };
        inputs.push((at, event));
    }
    if serial_bytes > MAX_INCOMING {
        return Err(EngineError::InvalidParams(format!(
            "at most {MAX_INCOMING} bytes of serial input"
        )));
    }
    // A stable sort keeps inputs given for the same time in their order.
    inputs.sort_by_key(|(at, _)| *at);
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
    finish(&mut r, ended, p)
}

fn load(s: &mut Session, p: &Value) -> Result<Value> {
    match build(p)? {
        Build::Errors(e) => Ok(json!({ "ok": false, "errors": errors_json(&e) })),
        Build::Chip(cpu, lines, bytes) => {
            let words = (cpu.kind() == ChipKind::Atmega328p).then_some(bytes / 2);
            let run = McuRun::new(cpu, lines);
            let mut out = state_json(&run, None, None)?;
            s.mcu = Some(Box::new(run));
            if let Value::Object(m) = &mut out {
                m.insert("ok".into(), json!(true));
                m.insert("errors".into(), json!([]));
                m.insert("bytes".into(), json!(bytes));
                if let Some(w) = words {
                    m.insert("words".into(), json!(w));
                }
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
    finish(run, ended, p)
}

fn set_input(s: &mut Session, p: &Value) -> Result<Value> {
    let run = session_mcu(s)?;
    let kind = run.cpu.kind();
    let event = pin_input(kind, p)?;
    apply(run, &event).map_err(EngineError::InvalidParams)?;
    let pin = match event {
        Event::Level(pin, _) | Event::Volts(pin, _) => pin,
        Event::Serial(..) => PinId(0),
    };
    Ok(json!({
        "pin": kind.pin_name(pin),
        "level": logic_name(run.pins.read(pin)),
        "volts": run.pins.voltage(pin)
    }))
}

fn serial_send(s: &mut Session, p: &Value) -> Result<Value> {
    let text = super::str_param(p, "text")?;
    if let Some(r) = p.get("ref").and_then(Value::as_str) {
        let live = s.live.as_mut().ok_or_else(|| {
            EngineError::InvalidParams(
                "no live simulation is running: call sim.live_start first".into(),
            )
        })?;
        let port = mcu_arm::port(p);
        return Ok(json!({ "waiting": live.boards.serial_send(r, port, text)? }));
    }
    let run = session_mcu(s)?;
    let port = serial_port(run.cpu.kind(), p)?;
    let waiting = run
        .cpu
        .receive(port, text.as_bytes())
        .map_err(|e| EngineError::InvalidParams(e.to_string()))?;
    Ok(json!({ "waiting": waiting }))
}

/// The microcontroller board at a path and its chip.
fn board_at<'a>(
    s: &'a Session,
    r: &str,
) -> Result<(std::borrow::Cow<'a, cc_doc::Component>, ChipKind)> {
    s.doc
        .schematic
        .component_at(r)
        .and_then(|c| {
            let chip = ChipKind::of_board(c.kind)?;
            Some((c, chip))
        })
        .ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "no microcontroller board (arduino_uno, blue_pill) {r:?} on the schematic"
            ))
        })
}

fn flash(s: &mut Session, p: &Value) -> Result<Value> {
    let r = super::str_param(p, "ref")?;
    let (_, chip) = board_at(s, r)?;
    let given = p.get("source").is_some() || p.get("hex").is_some();
    if p.get("erase").and_then(Value::as_bool) == Some(true) {
        if given {
            return Err(EngineError::InvalidParams("erase takes no program".into()));
        }
        s.doc
            .schematic
            .edit_part(r, |sch, r| sch.set_program(r, None))?;
        return Ok(flashed(r, chip, 0));
    }
    let program = given_program(p)?;
    let bytes = match build_chip(chip, &program, CLOCK_HZ)? {
        Build::Chip(_, _, bytes) => bytes,
        Build::Errors(e) => return Err(EngineError::InvalidParams(errors_text(&e))),
    };
    s.doc
        .schematic
        .edit_part(r, |sch, r| sch.set_program(r, Some(program)))?;
    Ok(flashed(r, chip, bytes))
}

/// The answer of [`flash`]; the ATmega328P counts its program in words.
fn flashed(r: &str, chip: ChipKind, bytes: usize) -> Value {
    let mut out = Map::new();
    out.insert("ref".into(), json!(r));
    out.insert("chip".into(), json!(chip.name()));
    out.insert("bytes".into(), json!(bytes));
    if chip == ChipKind::Atmega328p {
        out.insert("words".into(), json!(bytes / 2));
    }
    Value::Object(out)
}

fn read_program(s: &mut Session, p: &Value) -> Result<Value> {
    let r = super::str_param(p, "ref")?;
    let (c, chip) = board_at(s, r)?;
    let (format, text) = match &c.program {
        Some(cc_doc::Program::Asm { text }) => ("asm", text.as_str()),
        Some(cc_doc::Program::Hex { text }) => ("hex", text.as_str()),
        None => ("none", ""),
    };
    Ok(json!({ "ref": r, "chip": chip.name(), "format": format, "text": text }))
}

fn state(s: &mut Session, p: &Value) -> Result<Value> {
    let run = session_mcu(s)?;
    let mut out = state_json(run, p.get("memory"), p.get("eeprom"))?;
    add_serial(run, &mut out);
    Ok(out)
}

fn reset(s: &mut Session, _: &Value) -> Result<Value> {
    let run = session_mcu(s)?;
    run.cpu.processor_mut().reset();
    run.fault = None;
    run.pins.reset_drives();
    run.seen = 0;
    run.serial_seen = [0; PORTS];
    state_json(run, None, None)
}
