//! ATmega328P (Arduino Uno) model.
//!
//! The CPU runs the complete ATmega328P instruction set ([`instr`]) with
//! the cycle counts, status flags and data memory map of the public "AVR
//! Instruction Set Manual" (DS40002198) and ATmega328P datasheet
//! (DS40002061): 32 registers, 64 I/O and 160 extended I/O registers, 2 KiB
//! of SRAM, 32 KiB of flash, the stack in SRAM, interrupts with their
//! vector table. Modelled peripherals: GPIO ports B, C and D (PINx toggle,
//! pull-ups, MCUCR.PUD), external interrupts INT0/INT1, pin change
//! interrupts PCINT0..2, Timer/Counter0, 1 and 2 ([`timer`]), USART0
//! ([`usart`]), the ADC ([`adc`]), the EEPROM ([`eeprom`]), the watchdog
//! ([`wdt`]), the sleep modes with their clock domains and wake-up times,
//! the power reduction register, GPIOR0..2. Peripherals that are not
//! modelled yet ([`io::Kind::Idle`]: SPI, TWI, the analog comparator, the
//! clock prescaler) stay in their reset state: writing anything else to
//! them is "not yet supported", so a program never silently misbehaves.
//!
//! Each instruction runs first; the peripherals then advance by its
//! cycles, so what they do during an instruction takes effect at its end
//! (at most 4 cycles late).
//!
//! Pins are numbered by port: PB0..PB7 = 0..7, PC0..PC6 = 8..14,
//! PD0..PD7 = 16..23 ([`pin_name`]). As on the Arduino Uno, PB6/PB7 carry
//! the crystal and PC6 is RESET, so they are not driven.

pub mod adc;
pub mod asm;
pub mod eeprom;
pub mod instr;
pub mod io;
pub mod timer;
pub mod usart;
pub mod wdt;

use crate::{ClockedDevice, Logic, PinBus, PinDrive, PinId, Processor, Result, SimTime, VsmError};
use instr::{Instr, Mode, Op1, Op2, OpBit, OpI, OpMul, OpRegBit, Ptr};

pub const FLASH_BYTES: usize = 32 * 1024;
/// Flash size in 16-bit words; the program counter counts words.
pub const FLASH_WORDS: usize = FLASH_BYTES / 2;
/// Data space: registers, I/O, extended I/O and SRAM.
pub const DATA_BYTES: usize = io::RAMEND as usize + 1;

/// SREG bits.
pub const C: u8 = 0;
pub const Z: u8 = 1;
pub const N: u8 = 2;
pub const V: u8 = 3;
pub const S: u8 = 4;
pub const H: u8 = 5;
pub const T: u8 = 6;
pub const I: u8 = 7;

/// Interrupt vectors handled by the model (vector number; the handler
/// is at word address 2 × number).
pub const VECTOR_INT0: u16 = 1;
pub const VECTOR_INT1: u16 = 2;
pub const VECTOR_PCINT0: u16 = 3;

const PC_MASK: u16 = (FLASH_WORDS - 1) as u16;
const PORTS: [(u16, u16, u16); 3] = [
    (io::PINB, io::DDRB, io::PORTB),
    (io::PINC, io::DDRC, io::PORTC),
    (io::PIND, io::DDRD, io::PORTD),
];
/// Pins that are general I/O on the Arduino Uno, per port.
const GPIO_MASK: [u8; 3] = [0x3F, 0x3F, 0xFF];
const INT0_PIN: u16 = 16 + 2;
const INT1_PIN: u16 = 16 + 3;

/// Why the CPU stopped on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// A BREAK instruction ran.
    Break,
}

/// Name of a pin: `PB5`, `PC0`, `PD2`.
pub fn pin_name(pin: PinId) -> String {
    let port = ['B', 'C', 'D'].get(usize::from(pin.0 / 8)).copied();
    port.map_or_else(|| format!("pin{}", pin.0), |p| format!("P{p}{}", pin.0 % 8))
}

/// The pin named `PB5` (any case), when it is general I/O on the Uno.
pub fn pin_by_name(name: &str) -> Option<PinId> {
    let n = name.trim().to_ascii_uppercase();
    let rest = n.strip_prefix('P')?;
    let mut chars = rest.chars();
    let port = match chars.next()? {
        'B' => 0u8,
        'C' => 1,
        'D' => 2,
        _ => return None,
    };
    let bit: u8 = chars.as_str().parse().ok()?;
    let mask = GPIO_MASK.get(usize::from(port)).copied().unwrap_or(0);
    (bit < 8 && mask & (1 << bit) != 0).then_some(PinId(u16::from(port) * 8 + u16::from(bit)))
}

#[derive(Debug, Clone)]
pub struct Atmega328p {
    flash: Vec<u16>,
    data: Vec<u8>,
    pc: u16,
    clock_hz: u64,
    cycles: u64,
    sleeping: bool,
    /// One instruction runs after SEI and RETI before an interrupt.
    hold_irq: bool,
    stop: Option<Stop>,
    /// Pin levels at the last sample (bit = pin id), for edge detection.
    levels: u32,
    /// What each pin is driven with now.
    drives: [PinDrive; 24],
    /// The pins must be driven again (after a reset).
    redrive: bool,
    /// Instructions executed.
    instructions: u64,
    timers: [timer::TimerState; 3],
    /// Cycle the Timer0/1 prescaler was last reset at.
    psc_sync: u64,
    /// Cycle Timer2's prescaler was last reset at.
    psc_async: u64,
    /// Timer1's TEMP register for 16-bit access.
    temp: u8,
    /// A peripheral changed what it drives on a pin.
    pins_dirty: bool,
    usart: usart::Usart,
    adc: adc::Adc,
    eeprom: eeprom::Eeprom,
    /// Cycle the watchdog last restarted at.
    wdt_base: u64,
    /// End of the watchdog's change window (0 = closed).
    wdt_change_until: u64,
    /// Cycles the CPU halts after this instruction (EEPROM access).
    stall: u32,
    /// SMCR.SM when the CPU went to sleep.
    sleep_mode: u8,
    /// Watchdog resets so far.
    resets: u64,
    /// Cycle the peripherals have been advanced to (see
    /// [`Atmega328p::step_lazy`]; the same as `cycles` otherwise).
    synced: u64,
    /// No peripheral does anything before this cycle.
    quiet_until: u64,
    lazy: bool,
    /// An interrupt may be pending: a flag, an enable bit or a level
    /// changed since the last look found none.
    check_irq: bool,
    /// [`PinBus::revision`] at the last sample of the pin levels.
    pins_seen: Option<u64>,
}

fn bit(v: u8, b: u8) -> bool {
    v >> (b & 7) & 1 != 0
}

fn flags(c: bool, z: bool, n: bool, v: bool, s: bool, h: bool) -> u8 {
    u8::from(c)
        | u8::from(z) << Z
        | u8::from(n) << N
        | u8::from(v) << V
        | u8::from(s) << S
        | u8::from(h) << H
}

const ARITH: u8 = 0b0011_1111; // H S V N Z C
const LOGIC: u8 = 0b0001_1110; // S V N Z
const SHIFT: u8 = 0b0001_1111; // S V N Z C

/// `d + r + carry` and its flags (ADD, ADC).
pub fn add8(d: u8, r: u8, carry: bool) -> (u8, u8) {
    let res = d.wrapping_add(r).wrapping_add(u8::from(carry));
    let k = (d & r) | (r & !res) | (!res & d);
    let v = ((d & r & !res) | (!d & !r & res)) & 0x80 != 0;
    let n = res & 0x80 != 0;
    (
        res,
        flags(k & 0x80 != 0, res == 0, n, v, n ^ v, k & 0x08 != 0),
    )
}

/// `d - r - carry` and its flags (SUB, SBC, CP, CPC). With `keep_z`
/// (SBC, CPC) Z stays set only if it was set and the result is zero.
pub fn sub8(d: u8, r: u8, carry: bool, keep_z: Option<bool>) -> (u8, u8) {
    let res = d.wrapping_sub(r).wrapping_sub(u8::from(carry));
    let k = (!d & r) | (r & res) | (res & !d);
    let v = ((d & !r & !res) | (!d & r & res)) & 0x80 != 0;
    let n = res & 0x80 != 0;
    let z = res == 0 && keep_z.unwrap_or(true);
    (res, flags(k & 0x80 != 0, z, n, v, n ^ v, k & 0x08 != 0))
}

fn logic_flags(res: u8) -> u8 {
    let n = res & 0x80 != 0;
    flags(false, res == 0, n, false, n, false)
}

impl Atmega328p {
    /// Creates a device from a flat flash image (as produced by
    /// [`crate::hex::parse_intel_hex`]).
    pub fn new(image: &[u8], clock_hz: u64) -> Result<Self> {
        if image.len() > FLASH_BYTES {
            return Err(VsmError::Limit(format!(
                "image of {} bytes exceeds 32 KiB flash",
                image.len()
            )));
        }
        let words: Vec<u16> = image
            .chunks(2)
            .map(|c| {
                let lo = c.first().copied().unwrap_or(0xFF);
                let hi = c.get(1).copied().unwrap_or(0xFF);
                u16::from_le_bytes([lo, hi])
            })
            .collect();
        Self::from_words(&words, clock_hz)
    }

    /// Creates a device from program words (as the assembler gives them).
    pub fn from_words(words: &[u16], clock_hz: u64) -> Result<Self> {
        if words.len() > FLASH_WORDS {
            return Err(VsmError::Limit(format!(
                "program of {} words exceeds the {FLASH_WORDS}-word flash",
                words.len()
            )));
        }
        let mut flash = vec![0xFFFF; FLASH_WORDS];
        for (f, w) in flash.iter_mut().zip(words) {
            *f = *w;
        }
        let mut cpu = Self {
            flash,
            data: vec![0; DATA_BYTES],
            pc: 0,
            clock_hz,
            cycles: 0,
            sleeping: false,
            hold_irq: false,
            stop: None,
            levels: 0,
            drives: [PinDrive::HighZ; 24],
            redrive: false,
            instructions: 0,
            timers: Default::default(),
            psc_sync: 0,
            psc_async: 0,
            temp: 0,
            pins_dirty: false,
            usart: usart::Usart::default(),
            adc: adc::Adc::default(),
            eeprom: eeprom::Eeprom::default(),
            wdt_base: 0,
            wdt_change_until: 0,
            stall: 0,
            sleep_mode: 0,
            resets: 0,
            synced: 0,
            quiet_until: 0,
            lazy: false,
            check_irq: true,
            pins_seen: None,
        };
        cpu.reset();
        Ok(cpu)
    }

    /// Program counter (word address).
    pub fn pc(&self) -> u16 {
        self.pc
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn instructions(&self) -> u64 {
        self.instructions
    }

    /// Register r0..r31.
    pub fn reg(&self, r: u8) -> u8 {
        self.peek(u16::from(r & 31))
    }

    pub fn sreg(&self) -> u8 {
        self.peek(io::SREG)
    }

    pub fn sp(&self) -> u16 {
        u16::from_le_bytes([self.peek(io::SPL), self.peek(io::SPH)])
    }

    /// A data-space byte as stored, without side effects (PINx gives the
    /// last value a program read).
    pub fn peek(&self, address: u16) -> u8 {
        self.data.get(usize::from(address)).copied().unwrap_or(0)
    }

    /// A program word.
    pub fn flash_word(&self, word: u16) -> u16 {
        self.flash.get(usize::from(word)).copied().unwrap_or(0xFFFF)
    }

    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    /// Lets a sleeping CPU sleep on for at most `cycles` while no input
    /// changes, stopping early where a peripheral could wake it. Returns
    /// the cycles slept.
    pub fn idle(&mut self, cycles: u64, pins: &mut dyn PinBus) -> u64 {
        if !self.sleeping || cycles == 0 {
            return 0;
        }
        let n = cycles.min(self.next_event()).max(1);
        self.advance(n, pins);
        n
    }

    /// The SMCR sleep mode the CPU sleeps in (0 idle, 1 ADC noise
    /// reduction, 2 power-down, 3 power-save, 6 standby, 7 extended
    /// standby).
    pub fn sleep_mode(&self) -> u8 {
        self.sleep_mode
    }

    /// Watchdog resets since power-on.
    pub fn resets(&self) -> u64 {
        self.resets
    }

    /// Which clocks run: (I/O clock for timers and USART, ADC clock).
    fn clocks(&self) -> (bool, bool) {
        match (self.sleeping, self.sleep_mode) {
            (false, _) | (true, 0) => (true, true),
            (true, 1) => (false, true),
            _ => (false, false),
        }
    }

    /// CPU cycles until a peripheral could next do something (`u64::MAX`
    /// when no peripheral is busy).
    pub fn next_event(&self) -> u64 {
        let (io_clock, adc_clock) = self.clocks();
        let mut n = self.eeprom_next_event().min(self.wdt_next_event());
        if io_clock {
            n = n.min(self.timers_next_event()).min(self.usart_next_event());
        }
        if adc_clock {
            n = n.min(self.adc_next_event());
        }
        n
    }

    /// Advances the clock by `n` cycles, and the peripherals unless they
    /// can wait.
    fn advance(&mut self, n: u64, pins: &mut dyn PinBus) {
        self.cycles = self.cycles.saturating_add(n);
        if self.cycles < self.quiet_until {
            return;
        }
        self.sync(pins);
        self.quiet_until = if self.lazy && !self.sleeping {
            self.cycles.saturating_add(self.next_event())
        } else {
            0
        };
    }

    /// Advances the peripherals to the present cycle.
    fn sync(&mut self, pins: &mut dyn PinBus) {
        let from = self.synced;
        let n = self.cycles.saturating_sub(from);
        if n == 0 {
            return;
        }
        self.synced = self.cycles;
        self.check_irq = true;
        let (io_clock, adc_clock) = self.clocks();
        if io_clock {
            self.tick_timers(from, n);
            self.tick_usart();
        } else {
            self.psc_sync = self.psc_sync.saturating_add(n);
            self.psc_async = self.psc_async.saturating_add(n);
            self.usart.freeze(n);
        }
        if adc_clock {
            self.tick_adc(pins);
        } else {
            self.adc.freeze(n);
        }
        self.tick_eeprom();
        if self.tick_wdt() {
            self.watchdog_reset();
        }
        if self.pins_dirty || self.redrive {
            self.update_drives(pins);
        }
    }

    /// Like [`ClockedDevice::step`], but the peripherals are advanced only
    /// when one of them has something to do or the program looks at them.
    /// The program and the pins behave the same; what [`Self::timer_info`]
    /// and [`Self::peek`] show of a running counter may be old until
    /// [`Self::settle`].
    pub fn step_lazy(&mut self, pins: &mut dyn PinBus) -> Result<u32> {
        self.lazy = true;
        let r = self.step_once(pins);
        self.lazy = false;
        r
    }

    /// Brings the peripherals up to date after [`Self::step_lazy`].
    pub fn settle(&mut self, pins: &mut dyn PinBus) {
        self.sync(pins);
        self.quiet_until = 0;
    }

    /// CPU cycles from a wake-up interrupt to the CPU running: the
    /// crystal's start-up time (16K clock cycles for the Uno's fuse
    /// setting) after power-down and power-save, 6 cycles after standby.
    fn wake_delay(&self) -> u32 {
        match self.sleep_mode {
            2 | 3 => 16 * 1024,
            6 | 7 => 6,
            _ => 0,
        }
    }

    /// A watchdog system reset: I/O registers return to their reset
    /// values and the program restarts; SRAM, the registers r0..r31, the
    /// EEPROM, the clock and MCUSR (with WDRF set) stay.
    fn watchdog_reset(&mut self) {
        let mcusr = self.peek(io::MCUSR) | 1 << wdt::WDRF;
        for r in io::REGISTERS.iter() {
            self.poke(r.address, r.reset);
        }
        self.poke(io::MCUSR, mcusr);
        self.pc = 0;
        self.sleeping = false;
        self.hold_irq = false;
        self.timers = Default::default();
        self.psc_sync = self.cycles;
        self.psc_async = self.cycles;
        self.temp = 0;
        self.usart.reset(true);
        self.adc = adc::Adc::default();
        self.eeprom.settle();
        self.wdt_base = self.cycles;
        self.wdt_change_until = 0;
        self.stall = 0;
        self.redrive = true;
        self.pins_dirty = true;
        self.resets += 1;
    }

    /// What the program drives a pin with.
    pub fn drive(&self, pin: PinId) -> PinDrive {
        self.drives
            .get(usize::from(pin.0))
            .copied()
            .unwrap_or(PinDrive::HighZ)
    }

    /// Takes the reason the CPU stopped (a BREAK), if any.
    pub fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn poke(&mut self, address: u16, v: u8) {
        if let Some(x) = self.data.get_mut(usize::from(address)) {
            *x = v;
        }
    }

    fn set_reg(&mut self, r: u8, v: u8) {
        self.poke(u16::from(r & 31), v);
    }

    fn pair(&self, r: u8) -> u16 {
        u16::from_le_bytes([self.reg(r), self.reg(r.wrapping_add(1))])
    }

    fn set_pair(&mut self, r: u8, v: u16) {
        let [lo, hi] = v.to_le_bytes();
        self.set_reg(r, lo);
        self.set_reg(r.wrapping_add(1), hi);
    }

    fn flag(&self, b: u8) -> bool {
        bit(self.sreg(), b)
    }

    /// Sets the SREG bits under `mask` to those of `value`.
    fn set_flags(&mut self, mask: u8, value: u8) {
        let s = (self.sreg() & !mask) | (value & mask);
        self.poke(io::SREG, s);
    }

    fn set_sp(&mut self, sp: u16) {
        let [lo, hi] = sp.to_le_bytes();
        self.poke(io::SPL, lo);
        self.poke(io::SPH, hi);
    }

    fn fault(&self, address: u16, message: &str) -> VsmError {
        VsmError::BusFault {
            address: u32::from(address),
            message: format!("{message} (at program address 0x{:04x})", self.pc_bytes()),
        }
    }

    fn pc_bytes(&self) -> u32 {
        u32::from(self.pc) * 2
    }

    // --- data memory ---------------------------------------------------

    fn read(&mut self, address: u16, pins: &mut dyn PinBus) -> Result<u8> {
        if address < io::IO_BASE || (io::SRAM_START..=io::RAMEND).contains(&address) {
            return Ok(self.peek(address));
        }
        if address > io::RAMEND {
            return Err(self.fault(address, "read outside data memory (0x0000..0x08ff)"));
        }
        if let Some(port) = PORTS.iter().position(|(pin, _, _)| *pin == address) {
            let v = self.read_port(port, pins);
            self.poke(address, v);
            return Ok(v);
        }
        if matches!(
            address,
            timer::TCNT0 | timer::TCNT2 | timer::TCNT1L..=0x8B | eeprom::EECR
        ) {
            self.sync(pins);
        }
        Ok(match address {
            timer::TCNT1L..=0x8B => self.timer_read(address),
            usart::UDR0 => self.usart_read(address),
            adc::ADCL | adc::ADCH => self.adc_read(address),
            _ => self.peek(address),
        })
    }

    fn read_port(&self, port: usize, pins: &dyn PinBus) -> u8 {
        let disabled = (self.digital_disabled() >> (port * 8)) as u8;
        let mask = GPIO_MASK.get(port).copied().unwrap_or(0) & !disabled;
        (0..8u8)
            .filter(|b| mask & (1 << b) != 0)
            .filter(|b| pins.read(PinId(port as u16 * 8 + u16::from(*b))) == Logic::High)
            .fold(0, |v, b| v | 1 << b)
    }

    fn write(&mut self, address: u16, v: u8, pins: &mut dyn PinBus) -> Result<()> {
        if address < io::IO_BASE || (io::SRAM_START..=io::RAMEND).contains(&address) {
            self.poke(address, v);
            return Ok(());
        }
        if address > io::RAMEND {
            return Err(self.fault(address, "write outside data memory (0x0000..0x08ff)"));
        }
        self.check_irq = true;
        if !matches!(address, io::SREG | io::SPL | io::SPH) {
            self.sync(pins);
            self.quiet_until = 0;
        }
        let Some(reg) = io::register(address) else {
            return Err(VsmError::Unsupported(format!(
                "write of 0x{v:02x} to reserved I/O address 0x{address:04x} (at program address 0x{:04x})",
                self.pc_bytes()
            )));
        };
        if let Some((t, r)) = Self::timer_reg(address) {
            self.timer_write(t, r, address, v)?;
            self.update_drives(pins);
            return Ok(());
        }
        match address {
            usart::UCSR0A..=usart::UDR0 => {
                self.usart_write(address, v)?;
                self.update_drives(pins);
                return Ok(());
            }
            adc::ADCL..=adc::DIDR1 => return self.adc_write(address, v),
            eeprom::EECR..=eeprom::EEARH => return self.eeprom_write(address, v),
            wdt::WDTCSR => return self.wdt_write(v),
            timer::GTCCR => {
                self.gtccr_write(v);
                return Ok(());
            }
            timer::ASSR => return self.assr_write(v),
            _ => {}
        }
        if reg.kind == io::Kind::Idle {
            if v == reg.reset {
                return Ok(());
            }
            return Err(VsmError::Unsupported(format!(
                "{} = 0x{v:02x}: this peripheral is not modelled yet (at program address 0x{:04x})",
                reg.name,
                self.pc_bytes()
            )));
        }
        match address {
            io::PINB | io::PINC | io::PIND => {
                // Writing ones to PINx toggles PORTx.
                let port = address.wrapping_add(2);
                let p = self.peek(port) ^ v;
                self.poke(port, p);
                self.update_drives(pins);
            }
            io::DDRB | io::PORTB | io::DDRC | io::PORTC | io::DDRD | io::PORTD => {
                self.poke(address, v);
                self.update_drives(pins);
            }
            io::MCUCR => {
                if v & 0x02 != 0 {
                    return Err(VsmError::Unsupported(
                        "interrupt vectors in the boot section (MCUCR.IVSEL)".into(),
                    ));
                }
                self.poke(address, v & 0x70);
                self.update_drives(pins);
            }
            io::EIFR | io::PCIFR => {
                // Flags are cleared by writing ones.
                let f = self.peek(address) & !v;
                self.poke(address, f);
            }
            io::PCMSK0 | io::PCMSK1 | io::PCMSK2 => {
                self.poke(address, v);
                // Newly watched pins start from their present level.
                self.sample_levels(pins, true);
            }
            _ => self.poke(address, v),
        }
        Ok(())
    }

    /// SBI / CBI: only the named bit is written.
    fn write_bit(&mut self, address: u16, b: u8, set: bool, pins: &mut dyn PinBus) -> Result<()> {
        let one = 1u8 << (b & 7);
        match address {
            io::PINB
            | io::PINC
            | io::PIND
            | io::EIFR
            | io::PCIFR
            | timer::TIFR0
            | timer::TIFR1
            | timer::TIFR2 => {
                if set {
                    self.write(address, one, pins)?;
                }
                Ok(())
            }
            eeprom::EECR => {
                // Only the named bit is written: the strobes and EEMPE
                // are not written again.
                let keep = self.peek(eeprom::EECR) & 0x38;
                let v = if set { keep | one } else { keep & !one };
                self.write(address, v, pins)
            }
            _ => {
                let old = self.read(address, pins)?;
                let v = if set { old | one } else { old & !one };
                self.write(address, v, pins)
            }
        }
    }

    fn update_drives(&mut self, pins: &mut dyn PinBus) {
        let pud = bit(self.peek(io::MCUCR), 4);
        let (tx, rx_input) = self.usart_pins();
        let level = |high: bool| if high { PinDrive::High } else { PinDrive::Low };
        for (port, (_, ddr, out)) in PORTS.iter().enumerate() {
            let (ddr, out) = (self.peek(*ddr), self.peek(*out));
            let mask = GPIO_MASK.get(port).copied().unwrap_or(0);
            for b in (0..8u8).filter(|b| mask & (1 << b) != 0) {
                let id = port * 8 + usize::from(b);
                let pin = PinId(id as u16);
                let gpio = match (bit(ddr, b), bit(out, b)) {
                    (true, true) => PinDrive::High,
                    (true, false) => PinDrive::Low,
                    (false, true) if !pud => PinDrive::PullUp,
                    _ => PinDrive::HighZ,
                };
                let drive = match (pin, tx) {
                    (usart::TXD, Some(high)) => level(high),
                    (usart::RXD, _) if rx_input => {
                        if bit(out, b) && !pud {
                            PinDrive::PullUp
                        } else {
                            PinDrive::HighZ
                        }
                    }
                    _ => match self.timer_pin(pin) {
                        Some(high) if bit(ddr, b) => level(high),
                        _ => gpio,
                    },
                };
                if let Some(d) = self.drives.get_mut(id)
                    && (*d != drive || self.redrive)
                {
                    *d = drive;
                    pins.drive(pin, drive);
                }
            }
        }
        self.redrive = false;
        self.pins_dirty = false;
    }

    // --- stack -----------------------------------------------------------

    fn push(&mut self, v: u8) -> Result<()> {
        let sp = self.sp();
        if !(io::SRAM_START..=io::RAMEND).contains(&sp) {
            return Err(self.fault(sp, "stack overflow: the stack pointer left SRAM"));
        }
        self.poke(sp, v);
        self.set_sp(sp.wrapping_sub(1));
        Ok(())
    }

    fn pop(&mut self) -> Result<u8> {
        let sp = self.sp().wrapping_add(1);
        if !(io::SRAM_START..=io::RAMEND).contains(&sp) {
            return Err(self.fault(sp, "stack underflow: nothing left to pop"));
        }
        self.set_sp(sp);
        Ok(self.peek(sp))
    }

    fn push_pc(&mut self, pc: u16) -> Result<()> {
        let [lo, hi] = pc.to_le_bytes();
        self.push(lo)?;
        self.push(hi)
    }

    fn pop_pc(&mut self) -> Result<u16> {
        let hi = self.pop()?;
        let lo = self.pop()?;
        Ok(u16::from_le_bytes([lo, hi]) & PC_MASK)
    }

    // --- interrupts --------------------------------------------------------

    /// Samples INT0/INT1 and the pin-change pins and sets their flags.
    fn sample_levels(&mut self, pins: &mut dyn PinBus, quiet: bool) {
        let revision = pins.revision();
        if !quiet && revision.is_some() && revision == self.pins_seen {
            return;
        }
        self.pins_seen = revision;
        // T0 (PD4), T1 (PD5) and ICP1 (PB0) are watched too.
        let mut watch: u32 = 1 << INT0_PIN | 1 << INT1_PIN | 1 << 20 | 1 << 21 | 1;
        let masks = [
            self.peek(io::PCMSK0),
            self.peek(io::PCMSK1),
            self.peek(io::PCMSK2),
        ];
        for (port, m) in masks.iter().enumerate() {
            watch |= u32::from(*m) << (port * 8);
        }
        let mut now = self.levels;
        for p in (0..24u16).filter(|p| watch & (1 << p) != 0) {
            let high = pins.read(PinId(p)) == Logic::High;
            now = (now & !(1 << p)) | (u32::from(high) << p);
        }
        let changed = (now ^ self.levels) & watch;
        self.levels = now;
        if changed != 0 {
            self.check_irq = true;
        }
        if quiet || changed == 0 {
            return;
        }
        // An edge may clock or capture a timer: bring it up to date.
        self.sync(pins);
        self.quiet_until = 0;
        for p in [20u16, 21] {
            if changed & (1 << p) != 0 {
                self.timer_edge(PinId(p), now & (1 << p) != 0);
            }
        }
        if changed & 1 != 0 && self.clocks().0 {
            self.timer_capture(now & 1 != 0);
        }
        // Edge interrupts need the I/O clock: in the deeper sleep modes
        // only the level interrupt wakes the CPU.
        let edges = self.clocks().0;
        let eicra = self.peek(io::EICRA);
        let mut eifr = self.peek(io::EIFR);
        let eifr_was = eifr;
        for (k, pin) in [INT0_PIN, INT1_PIN].into_iter().enumerate() {
            if changed & (1 << pin) == 0 || !edges {
                continue;
            }
            let rose = now & (1 << pin) != 0;
            let fire = match (eicra >> (2 * k)) & 3 {
                1 => true,
                2 => !rose,
                3 => rose,
                _ => false,
            };
            if fire {
                eifr |= 1 << k;
            }
        }
        self.poke(io::EIFR, eifr);
        if eifr & !eifr_was & 1 != 0 {
            self.adc_trigger_flag(io::EIFR, 0);
        }
        let mut pcifr = self.peek(io::PCIFR);
        for (port, m) in masks.iter().enumerate() {
            if (changed >> (port * 8)) as u8 & m != 0 {
                pcifr |= 1 << port;
            }
        }
        self.poke(io::PCIFR, pcifr);
    }

    /// The highest-priority pending interrupt (lowest vector), clearing
    /// its flag.
    fn take_pending(&mut self) -> Option<u16> {
        let eimsk = self.peek(io::EIMSK);
        let eifr = self.peek(io::EIFR);
        let eicra = self.peek(io::EICRA);
        for (k, pin) in [INT0_PIN, INT1_PIN].into_iter().enumerate() {
            if !bit(eimsk, k as u8) {
                continue;
            }
            let level_mode = (eicra >> (2 * k)) & 3 == 0;
            if level_mode && self.levels & (1 << pin) == 0 {
                return Some(VECTOR_INT0 + k as u16);
            }
            if !level_mode && bit(eifr, k as u8) {
                self.poke(io::EIFR, eifr & !(1 << k));
                return Some(VECTOR_INT0 + k as u16);
            }
        }
        let pcicr = self.peek(io::PCICR);
        let pcifr = self.peek(io::PCIFR);
        for k in 0..3u8 {
            if bit(pcicr, k) && bit(pcifr, k) {
                self.poke(io::PCIFR, pcifr & !(1 << k));
                return Some(VECTOR_PCINT0 + u16::from(k));
            }
        }
        if let Some(v) = self.wdt_pending(true) {
            return Some(v);
        }
        // Timer2, Timer1, Timer0, in vector order.
        for t in [2usize, 1, 0] {
            let Some(d) = timer::TIMERS.get(t) else {
                continue;
            };
            let Some((va, vb, vo)) = timer::VECTORS.get(t).copied() else {
                continue;
            };
            let flags = self.peek(d.tifr);
            let pending = self.peek(d.timsk) & flags;
            let order = [
                (timer::ICF, timer::VECTOR_CAPT1),
                (timer::OCFA, va),
                (timer::OCFB, vb),
                (timer::TOV, vo),
            ];
            for (f, vector) in order {
                if (f != timer::ICF || t == 1) && bit(pending, f) {
                    self.poke(d.tifr, flags & !(1 << f));
                    return Some(vector);
                }
            }
        }
        self.usart_pending(true)
            .or_else(|| self.adc_pending(true))
            .or_else(|| self.eeprom_pending())
    }

    // --- execution -----------------------------------------------------------

    fn ptr_access(&mut self, ptr: Ptr, mode: Mode) -> u16 {
        let r = ptr.low_reg();
        let p = self.pair(r);
        match mode {
            Mode::Plain => p,
            Mode::PostInc => {
                self.set_pair(r, p.wrapping_add(1));
                p
            }
            Mode::PreDec => {
                let q = p.wrapping_sub(1);
                self.set_pair(r, q);
                q
            }
        }
    }

    /// Skips the next instruction (1 or 2 words); returns the extra cycles.
    fn skip(&mut self) -> u32 {
        let next = self.flash_word(self.pc);
        let words = if Instr::is_two_word(next) { 2 } else { 1 };
        self.pc = self.pc.wrapping_add(words) & PC_MASK;
        u32::from(words)
    }

    fn execute(&mut self, op: Instr, pins: &mut dyn PinBus) -> Result<u32> {
        let here = self.pc;
        self.pc = here.wrapping_add(op.words()) & PC_MASK;
        let cycles = match op {
            Instr::Nop => 1,
            Instr::Movw { d, r } => {
                let v = self.pair(r);
                self.set_pair(d, v);
                1
            }
            Instr::Mul2 { op, d, r } => {
                let (a, b) = (self.reg(d), self.reg(r));
                let (product, fractional) = match op {
                    OpMul::Muls => ((i16::from(a as i8) * i16::from(b as i8)) as u16, false),
                    OpMul::Mulsu => ((i16::from(a as i8) * i16::from(b)) as u16, false),
                    OpMul::Fmul => (u16::from(a) * u16::from(b), true),
                    OpMul::Fmuls => ((i16::from(a as i8) * i16::from(b as i8)) as u16, true),
                    OpMul::Fmulsu => ((i16::from(a as i8) * i16::from(b)) as u16, true),
                };
                let c = product & 0x8000 != 0;
                let res = if fractional { product << 1 } else { product };
                self.set_pair(0, res);
                self.set_flags(1 << C | 1 << Z, u8::from(c) | u8::from(res == 0) << Z);
                2
            }
            Instr::Alu { op, d, r } => self.alu(op, d, r),
            Instr::Imm { op, d, k } => {
                let a = self.reg(d);
                match op {
                    OpI::Ldi => self.set_reg(d, k),
                    OpI::Cpi => {
                        let (_, f) = sub8(a, k, false, None);
                        self.set_flags(ARITH, f);
                    }
                    OpI::Subi | OpI::Sbci => {
                        let (res, f) = if op == OpI::Subi {
                            sub8(a, k, false, None)
                        } else {
                            sub8(a, k, self.flag(C), Some(self.flag(Z)))
                        };
                        self.set_reg(d, res);
                        self.set_flags(ARITH, f);
                    }
                    OpI::Ori | OpI::Andi => {
                        let res = if op == OpI::Ori { a | k } else { a & k };
                        self.set_reg(d, res);
                        self.set_flags(LOGIC, logic_flags(res));
                    }
                }
                1
            }
            Instr::Ld { d, ptr, mode } => {
                let a = self.ptr_access(ptr, mode);
                let v = self.read(a, pins)?;
                self.set_reg(d, v);
                2
            }
            Instr::Ldd { d, ptr, q } => {
                let a = self.pair(ptr.low_reg()).wrapping_add(u16::from(q));
                let v = self.read(a, pins)?;
                self.set_reg(d, v);
                2
            }
            Instr::St { r, ptr, mode } => {
                let v = self.reg(r);
                let a = self.ptr_access(ptr, mode);
                self.write(a, v, pins)?;
                2
            }
            Instr::Std { r, ptr, q } => {
                let a = self.pair(ptr.low_reg()).wrapping_add(u16::from(q));
                self.write(a, self.reg(r), pins)?;
                2
            }
            Instr::Lds { d, k } => {
                let v = self.read(k, pins)?;
                self.set_reg(d, v);
                2
            }
            Instr::Sts { k, r } => {
                self.write(k, self.reg(r), pins)?;
                2
            }
            Instr::Lpm { d, inc } => {
                let z = self.pair(30);
                let v = self.flash_byte(z);
                self.set_reg(d, v);
                if inc {
                    self.set_pair(30, z.wrapping_add(1));
                }
                3
            }
            Instr::LpmR0 => {
                let v = self.flash_byte(self.pair(30));
                self.set_reg(0, v);
                3
            }
            Instr::Pop { d } => {
                let v = self.pop()?;
                self.set_reg(d, v);
                2
            }
            Instr::Push { r } => {
                self.push(self.reg(r))?;
                2
            }
            Instr::One { op, d } => {
                self.one(op, d);
                1
            }
            Instr::Jmp { k } => {
                self.pc = (k & u32::from(PC_MASK)) as u16;
                3
            }
            Instr::Call { k } => {
                self.push_pc(self.pc)?;
                self.pc = (k & u32::from(PC_MASK)) as u16;
                4
            }
            Instr::Rjmp { k } => {
                self.pc = self.pc.wrapping_add_signed(k) & PC_MASK;
                2
            }
            Instr::Rcall { k } => {
                self.push_pc(self.pc)?;
                self.pc = self.pc.wrapping_add_signed(k) & PC_MASK;
                3
            }
            Instr::Ijmp => {
                self.pc = self.pair(30) & PC_MASK;
                2
            }
            Instr::Icall => {
                self.push_pc(self.pc)?;
                self.pc = self.pair(30) & PC_MASK;
                3
            }
            Instr::Ret => {
                self.pc = self.pop_pc()?;
                4
            }
            Instr::Reti => {
                self.pc = self.pop_pc()?;
                self.set_flags(1 << I, 1 << I);
                self.hold_irq = true;
                self.check_irq = true;
                4
            }
            Instr::Bset { s } => {
                self.set_flags(1 << s, 1 << s);
                if s == I {
                    self.hold_irq = true;
                }
                1
            }
            Instr::Bclr { s } => {
                self.set_flags(1 << s, 0);
                1
            }
            Instr::Sleep => {
                let smcr = self.peek(io::SMCR);
                if bit(smcr, 0) {
                    let mode = (smcr >> 1) & 7;
                    if mode == 4 || mode == 5 {
                        self.pc = here;
                        return Err(VsmError::Unsupported(format!(
                            "SLEEP with SMCR.SM = {mode}, which is reserved in the datasheet (at program address 0x{:04x})",
                            self.pc_bytes()
                        )));
                    }
                    // The clocks change with the sleep mode.
                    self.sync(pins);
                    self.quiet_until = 0;
                    self.check_irq = true;
                    self.sleep_mode = mode;
                    if mode == 1 {
                        self.adc_sleep_start()?;
                    }
                    self.sleeping = true;
                }
                1
            }
            Instr::Break => {
                self.stop = Some(Stop::Break);
                1
            }
            Instr::Wdr => {
                self.wdt_reset_counter();
                1
            }
            Instr::Spm => {
                self.pc = here;
                return Err(VsmError::Unsupported(format!(
                    "SPM (writing flash) at program address 0x{:04x}",
                    self.pc_bytes()
                )));
            }
            Instr::Adiw { d, k } | Instr::Sbiw { d, k } => {
                let a = self.pair(d);
                let add = matches!(op, Instr::Adiw { .. });
                let res = if add {
                    a.wrapping_add(u16::from(k))
                } else {
                    a.wrapping_sub(u16::from(k))
                };
                let (ah, rh) = (a & 0x8000 != 0, res & 0x8000 != 0);
                let (v, c) = if add {
                    (!ah && rh, !rh && ah)
                } else {
                    (ah && !rh, rh && !ah)
                };
                self.set_pair(d, res);
                self.set_flags(SHIFT, flags(c, res == 0, rh, v, rh ^ v, false));
                2
            }
            Instr::Bit { op, a, b } => {
                let address = io::IO_BASE + u16::from(a);
                match op {
                    OpBit::Sbi | OpBit::Cbi => {
                        self.write_bit(address, b, op == OpBit::Sbi, pins)?;
                        2
                    }
                    OpBit::Sbic | OpBit::Sbis => {
                        let set = bit(self.read(address, pins)?, b);
                        if set == (op == OpBit::Sbis) {
                            1 + self.skip()
                        } else {
                            1
                        }
                    }
                }
            }
            Instr::In { d, a } => {
                let v = self.read(io::IO_BASE + u16::from(a), pins)?;
                self.set_reg(d, v);
                1
            }
            Instr::Out { a, r } => {
                self.write(io::IO_BASE + u16::from(a), self.reg(r), pins)?;
                1
            }
            Instr::Brbs { s, k } | Instr::Brbc { s, k } => {
                let want = matches!(op, Instr::Brbs { .. });
                if self.flag(s) == want {
                    self.pc = self.pc.wrapping_add_signed(i16::from(k)) & PC_MASK;
                    2
                } else {
                    1
                }
            }
            Instr::RegBit { op, r, b } => {
                let v = self.reg(r);
                match op {
                    OpRegBit::Bst => {
                        self.set_flags(1 << T, u8::from(bit(v, b)) << T);
                        1
                    }
                    OpRegBit::Bld => {
                        let t = self.flag(T);
                        let one = 1 << b;
                        self.set_reg(r, if t { v | one } else { v & !one });
                        1
                    }
                    OpRegBit::Sbrc | OpRegBit::Sbrs => {
                        if bit(v, b) == (op == OpRegBit::Sbrs) {
                            1 + self.skip()
                        } else {
                            1
                        }
                    }
                }
            }
        };
        Ok(cycles)
    }

    fn flash_byte(&self, z: u16) -> u8 {
        let [lo, hi] = self.flash_word(z >> 1).to_le_bytes();
        if z & 1 == 0 { lo } else { hi }
    }

    fn alu(&mut self, op: Op2, d: u8, r: u8) -> u32 {
        let (a, b) = (self.reg(d), self.reg(r));
        match op {
            Op2::Add | Op2::Adc => {
                let carry = op == Op2::Adc && self.flag(C);
                let (res, f) = add8(a, b, carry);
                self.set_reg(d, res);
                self.set_flags(ARITH, f);
            }
            Op2::Sub | Op2::Sbc | Op2::Cp | Op2::Cpc => {
                let with_carry = matches!(op, Op2::Sbc | Op2::Cpc);
                let (res, f) = if with_carry {
                    sub8(a, b, self.flag(C), Some(self.flag(Z)))
                } else {
                    sub8(a, b, false, None)
                };
                if matches!(op, Op2::Sub | Op2::Sbc) {
                    self.set_reg(d, res);
                }
                self.set_flags(ARITH, f);
            }
            Op2::And | Op2::Or | Op2::Eor => {
                let res = match op {
                    Op2::And => a & b,
                    Op2::Or => a | b,
                    _ => a ^ b,
                };
                self.set_reg(d, res);
                self.set_flags(LOGIC, logic_flags(res));
            }
            Op2::Mov => self.set_reg(d, b),
            Op2::Mul => {
                let res = u16::from(a) * u16::from(b);
                self.set_pair(0, res);
                self.set_flags(
                    1 << C | 1 << Z,
                    u8::from(res & 0x8000 != 0) | u8::from(res == 0) << Z,
                );
                return 2;
            }
            Op2::Cpse => {
                return if a == b { 1 + self.skip() } else { 1 };
            }
        }
        1
    }

    fn one(&mut self, op: Op1, d: u8) {
        let a = self.reg(d);
        let carry = self.flag(C);
        let (res, mask, f) = match op {
            Op1::Com => {
                let res = !a;
                let n = res & 0x80 != 0;
                (res, SHIFT, flags(true, res == 0, n, false, n, false))
            }
            Op1::Neg => {
                let res = 0u8.wrapping_sub(a);
                let n = res & 0x80 != 0;
                let v = res == 0x80;
                let h = (res | a) & 0x08 != 0;
                (res, ARITH, flags(res != 0, res == 0, n, v, n ^ v, h))
            }
            Op1::Swap => (a.rotate_left(4), 0, 0),
            Op1::Inc | Op1::Dec => {
                let (res, v) = if op == Op1::Inc {
                    let r = a.wrapping_add(1);
                    (r, r == 0x80)
                } else {
                    let r = a.wrapping_sub(1);
                    (r, r == 0x7F)
                };
                let n = res & 0x80 != 0;
                (res, LOGIC, flags(false, res == 0, n, v, n ^ v, false))
            }
            Op1::Asr | Op1::Lsr | Op1::Ror => {
                let c = a & 1 != 0;
                let top = match op {
                    Op1::Asr => a & 0x80,
                    Op1::Ror => u8::from(carry) << 7,
                    _ => 0,
                };
                let res = (a >> 1) | top;
                let n = res & 0x80 != 0;
                let v = n ^ c;
                (res, SHIFT, flags(c, res == 0, n, v, n ^ v, false))
            }
        };
        self.set_reg(d, res);
        self.set_flags(mask, f);
    }
}

impl Processor for Atmega328p {
    fn cycles(&self) -> u64 {
        self.cycles
    }

    fn instructions(&self) -> u64 {
        self.instructions
    }

    fn time(&self) -> SimTime {
        let ps = u128::from(self.cycles) * u128::from(SimTime::PS_PER_S);
        SimTime(
            ps.checked_div(u128::from(self.clock_hz))
                .and_then(|t| u64::try_from(t).ok())
                .unwrap_or(u64::MAX),
        )
    }

    fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    fn take_break(&mut self) -> bool {
        self.take_stop().is_some()
    }

    fn can_wake(&self) -> bool {
        self.flag(I)
    }

    fn next_event(&self) -> u64 {
        Self::next_event(self)
    }

    fn idle(&mut self, cycles: u64, pins: &mut dyn PinBus) -> u64 {
        Self::idle(self, cycles, pins)
    }

    fn step_lazy(&mut self, pins: &mut dyn PinBus) -> Result<u32> {
        Self::step_lazy(self, pins)
    }

    fn serial_receive(&mut self, bytes: &[u8]) -> Result<()> {
        Self::serial_receive(self, bytes)
    }
}

impl ClockedDevice for Atmega328p {
    fn name(&self) -> &str {
        "atmega328p"
    }

    fn clock_hz(&self) -> u64 {
        self.clock_hz
    }

    fn reset(&mut self) {
        self.data.iter_mut().for_each(|b| *b = 0);
        for r in io::REGISTERS.iter() {
            self.poke(r.address, r.reset);
        }
        self.pc = 0;
        self.cycles = 0;
        self.instructions = 0;
        self.sleeping = false;
        self.hold_irq = false;
        self.stop = None;
        self.levels = 0;
        self.drives = [PinDrive::HighZ; 24];
        self.redrive = true;
        self.timers = Default::default();
        self.psc_sync = 0;
        self.psc_async = 0;
        self.temp = 0;
        self.pins_dirty = true;
        self.usart.reset(false);
        self.adc = adc::Adc::default();
        self.eeprom.settle();
        self.wdt_base = 0;
        self.wdt_change_until = 0;
        self.stall = 0;
        self.sleep_mode = 0;
        self.resets = 0;
        self.synced = 0;
        self.quiet_until = 0;
        self.lazy = false;
        self.check_irq = true;
        self.pins_seen = None;
    }

    fn step(&mut self, pins: &mut dyn PinBus) -> Result<u32> {
        let r = self.step_once(pins);
        self.settle(pins);
        r
    }
}

impl Atmega328p {
    /// One instruction, interrupt entry or cycle of sleep.
    fn step_once(&mut self, pins: &mut dyn PinBus) -> Result<u32> {
        if self.redrive || self.pins_dirty {
            self.update_drives(pins);
        }
        self.sample_levels(pins, false);
        let hold = std::mem::take(&mut self.hold_irq);
        let vector = if !hold && self.check_irq && self.flag(I) {
            let v = self.take_pending();
            // Another one may wait behind the one taken.
            self.check_irq = v.is_some();
            v
        } else {
            None
        };
        if let Some(vector) = vector {
            let (wake, start_up) = if self.sleeping {
                (4, self.wake_delay())
            } else {
                (0, 0)
            };
            if start_up > 0 {
                // The oscillator starts while the clocks are still off.
                self.advance(u64::from(start_up), pins);
            }
            self.sleeping = false;
            self.push_pc(self.pc)?;
            self.set_flags(1 << I, 0);
            self.pc = vector * 2;
            let cycles = 4 + wake;
            self.advance(u64::from(cycles), pins);
            return Ok(cycles + start_up);
        }
        if self.sleeping {
            self.advance(1, pins);
            return Ok(1);
        }
        let w = self.flash_word(self.pc);
        let next = self.flash_word(self.pc.wrapping_add(1) & PC_MASK);
        let Some(op) = Instr::decode(w, next) else {
            return Err(if w == 0xFFFF {
                VsmError::Unsupported(format!(
                    "the program ran into empty flash at address 0x{:04x} (missing jump or loop at the end?)",
                    self.pc_bytes()
                ))
            } else {
                VsmError::Unsupported(format!(
                    "AVR opcode {w:#06x} at program address 0x{:04x}",
                    self.pc_bytes()
                ))
            });
        };
        let cycles = self.execute(op, pins)? + std::mem::take(&mut self.stall);
        self.instructions += 1;
        self.advance(u64::from(cycles), pins);
        Ok(cycles)
    }
}

#[cfg(test)]
mod periph_tests;
#[cfg(test)]
mod tests;
