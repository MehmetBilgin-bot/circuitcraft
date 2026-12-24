//! STM32F103C8 model: the chip of the "Blue Pill" board.
//!
//! A Cortex-M3 ([`crate::cortex_m`]) with 64 KiB of flash, 20 KiB of SRAM
//! and, so far, these peripherals, from the public Reference Manual (ST
//! RM0008) and datasheet (ST DS5319):
//! * the clock tree ([`rcc`]): the 8 MHz internal oscillator the chip
//!   starts on, an 8 MHz crystal as on the board, the PLL, the bus
//!   prescalers, with start-up times, and the flash wait states each speed
//!   needs;
//! * GPIO ports A to C (all input and output modes, set/reset registers,
//!   pull-ups and pull-downs) and the debug port that holds PA13 to PA15,
//!   PB3 and PB4 after a reset;
//! * external interrupts on every pin, through AFIO and EXTI;
//! * the timers TIM1 to TIM4 ([`timer`]), the serial ports USART1 to
//!   USART3 ([`usart`]) and the converters ADC1 and ADC2 ([`adc`]);
//! * SysTick and the interrupt controller, which belong to the core.
//!
//! SPI, I2C, DMA, USB, CAN, the watchdogs, the low-power modes and writing
//! the flash are not modelled yet: a program that uses one stops with a
//! message that names it.
//!
//! As on the chip, registers of a peripheral whose clock is off read as
//! zero and ignore writes. That is a common slip, so the first one of each
//! kind is told in [`Stm32f103::notes`].
//!
//! Timing: the cycle counts are those of memory without wait states. Above
//! 24 MHz the real flash adds some, which its prefetch buffer hides only
//! partly; that is not modelled, so a program at 72 MHz runs somewhat
//! faster here than on the chip.

pub mod adc;
pub mod io;
mod periph;
pub mod rcc;
pub mod timer;
pub mod usart;

pub use periph::{AdcState, Blocked, PortState, TimerState, TimerWave};

use crate::cortex_m::instr::{self, Op, Size};
use crate::cortex_m::{Core, System, Trap};
use crate::{ClockedDevice, Logic, PinBus, PinDrive, PinId, Processor, Result, SimTime, VsmError};
use periph::{Block, Peripherals};
use std::sync::Arc;

type Access<T> = std::result::Result<T, Trap>;

/// Most notes kept.
const MAX_NOTES: usize = 32;

#[derive(Debug, Clone, Copy)]
struct Port {
    crl: u32,
    crh: u32,
    odr: u16,
}

impl Default for Port {
    fn default() -> Self {
        Self {
            crl: 0x4444_4444,
            crh: 0x4444_4444,
            odr: 0,
        }
    }
}

impl Port {
    /// The four configuration bits of a pin: CNF, MODE.
    fn config(&self, pin: u32) -> u32 {
        let r = if pin < 8 { self.crl } else { self.crh };
        r >> (4 * (pin & 7)) & 15
    }

    /// What drives a pin. `alternate`: the level a peripheral puts on it.
    fn drive(&self, pin: u32, alternate: Option<bool>) -> PinDrive {
        let c = self.config(pin);
        let high = self.odr >> pin & 1 != 0;
        match (c & 3, c >> 2) {
            (0, 2) if high => PinDrive::PullUp,
            (0, 2) => PinDrive::PullDown,
            (0, _) => PinDrive::HighZ,
            (_, 0) if high => PinDrive::High,
            (_, 0 | 1) if !high => PinDrive::Low,
            (_, 2) if alternate == Some(true) => PinDrive::High,
            (_, 2 | 3) if alternate == Some(false) => PinDrive::Low,
            // An open drain lets go of a high pin, and a peripheral that is
            // off of any.
            _ => PinDrive::HighZ,
        }
    }

    /// Analog mode cuts the digital input off.
    fn is_analog(&self, pin: u32) -> bool {
        self.config(pin) == 0
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Exti {
    imr: u32,
    emr: u32,
    rtsr: u32,
    ftsr: u32,
    pr: u32,
    /// Levels of lines 0..=15 at the last look.
    levels: u16,
}

/// Everything of the chip outside the processor core.
#[derive(Debug, Clone)]
struct Chip {
    flash: Arc<[u8]>,
    /// The instruction at each halfword of the flash.
    ops: Arc<[Option<Op>]>,
    sram: Vec<u8>,
    rcc: rcc::Rcc,
    ports: [Port; io::PORTS as usize],
    /// AFIO: EVCR, MAPR, EXTICR1..4.
    evcr: u32,
    mapr: u32,
    exticr: [u32; 4],
    exti: Exti,
    drives: [PinDrive; io::PORTS as usize * 16],
    /// The pins must be driven again (after a reset).
    redrive: bool,
    /// [`PinBus::revision`] at the last look at the EXTI lines.
    pins_seen: Option<u64>,
    periph: Peripherals,
    /// The cycle a peripheral or the clock tree next does something at.
    event_at: u64,
    /// The cycle of the last event or register access.
    now: u64,
    /// A peripheral signalled an event for WFE.
    event: bool,
    /// Interrupt request lines that are high.
    lines: u64,
    notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Stm32f103 {
    core: Core,
    chip: Chip,
}

fn little_endian(b: &[u8]) -> u32 {
    b.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b))
}

fn bytes_of(size: Size) -> usize {
    match size {
        Size::Byte => 1,
        Size::Half => 2,
        Size::Word => 4,
    }
}

impl Stm32f103 {
    /// A chip with a program: the flash from [`io::FLASH_BASE`] on.
    pub fn new(image: &[u8]) -> Result<Self> {
        if image.len() > io::FLASH_BYTES {
            return Err(VsmError::Limit(format!(
                "a program of {} bytes does not fit in the 64 KiB flash",
                image.len()
            )));
        }
        let mut flash = image.to_vec();
        flash.resize(io::FLASH_BYTES, 0xFF);
        let half = |k: usize| {
            flash
                .get(k..k + 2)
                .map_or(0xFFFF, |b| little_endian(b) as u16)
        };
        let ops = (0..io::FLASH_BYTES / 2)
            .map(|k| instr::decode(half(2 * k), half(2 * k + 2)))
            .collect();
        let mut chip = Self {
            core: Core::new(io::IRQS.len() as u8),
            chip: Chip {
                flash: flash.into(),
                ops,
                sram: vec![0; io::SRAM_BYTES],
                rcc: rcc::Rcc::new(SimTime(0), 0),
                ports: Default::default(),
                evcr: 0,
                mapr: 0,
                exticr: [0; 4],
                exti: Exti::default(),
                drives: [PinDrive::HighZ; io::PORTS as usize * 16],
                redrive: true,
                pins_seen: None,
                periph: Peripherals::new(0),
                event_at: u64::MAX,
                now: 0,
                event: false,
                lines: 0,
                notes: Vec::new(),
            },
        };
        chip.reset();
        Ok(chip)
    }

    /// The processor core: registers, flags, exceptions.
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// The clock tree.
    pub fn clocks(&self) -> &rcc::Rcc {
        &self.chip.rcc
    }

    /// What the program drives a pin with.
    pub fn drive(&self, pin: PinId) -> PinDrive {
        self.chip
            .drives
            .get(usize::from(pin.0))
            .copied()
            .unwrap_or(PinDrive::HighZ)
    }

    /// CRL, CRH and ODR of port `k` (0 = A).
    pub fn port(&self, k: u8) -> (u32, u32, u16) {
        self.chip
            .ports
            .get(usize::from(k))
            .map_or((0, 0, 0), |p| (p.crl, p.crh, p.odr))
    }

    /// Slips the program made that the real chip passes over in silence.
    pub fn notes(&self) -> &[String] {
        &self.chip.notes
    }

    /// Bytes of flash or SRAM as they are; `None` elsewhere.
    pub fn memory(&self, address: u32, count: usize) -> Option<&[u8]> {
        self.chip.memory(address, count)
    }

    /// The instruction at an address, for display.
    pub fn op(&self, address: u32) -> Option<Op> {
        self.chip.op(address).ok()
    }

    /// The first words of the vector table.
    fn boot(&mut self) {
        let word = |k: usize| self.chip.flash.get(k..k + 4).map_or(0, little_endian);
        let (sp, start) = (word(0), word(4));
        self.core.reset(sp, start);
    }

    /// A reset the program asked for: SRAM and the time stay.
    fn system_reset(&mut self) {
        let now = self.core.cycles();
        let time = self.chip.rcc.time(now);
        self.chip.restart(rcc::Rcc::new(time, now), now);
        self.chip.rcc.set_software_reset();
        self.boot();
    }

    /// Cycles until a peripheral or SysTick has something to do.
    fn quiet(&self) -> u64 {
        let now = self.core.cycles();
        self.core
            .nvic
            .next_event()
            .min(self.chip.event_at)
            .saturating_sub(now)
    }

    /// The peripherals catch up with the processor.
    fn after(&mut self, pins: &mut dyn PinBus) {
        let now = self.core.cycles();
        if now >= self.chip.event_at {
            self.chip.run_to(now, pins);
        }
    }
}

impl ClockedDevice for Stm32f103 {
    fn name(&self) -> &str {
        "stm32f103c8"
    }

    /// The processor clock (HCLK) at this moment.
    fn clock_hz(&self) -> u64 {
        self.chip.rcc.hclk()
    }

    /// Power-on: the SRAM is cleared and the time starts again.
    fn reset(&mut self) {
        self.core = Core::new(io::IRQS.len() as u8);
        self.chip.sram.fill(0);
        self.chip.notes.clear();
        self.chip.restart(rcc::Rcc::new(SimTime(0), 0), 0);
        self.chip.periph.forget_serial();
        self.boot();
    }

    fn step(&mut self, pins: &mut dyn PinBus) -> Result<u32> {
        if self.chip.redrive {
            for k in 0..io::PORTS {
                self.chip.update_port(k, pins);
            }
            self.chip.redrive = false;
        }
        if self.chip.periph.watching {
            let now = self.core.cycles();
            self.chip.look(now, pins);
        }
        if let Some(t) = self.chip.periph.trouble.take() {
            self.core.fail(t);
        }
        let cycles = self.core.step(&mut self.chip, pins)?;
        self.after(pins);
        if self.core.take_reset() {
            self.system_reset();
        }
        Ok(cycles)
    }
}

impl Processor for Stm32f103 {
    fn cycles(&self) -> u64 {
        self.core.cycles()
    }

    fn instructions(&self) -> u64 {
        self.core.instructions()
    }

    fn time(&self) -> SimTime {
        self.chip.rcc.time(self.core.cycles())
    }

    fn is_sleeping(&self) -> bool {
        self.core.is_sleeping()
    }

    fn take_break(&mut self) -> bool {
        self.core.take_stop()
    }

    fn can_wake(&self) -> bool {
        self.core.may_wake()
    }

    fn next_event(&self) -> u64 {
        match self.quiet() {
            // Events that never come stay "never".
            n if n >= u64::MAX - self.core.cycles() => u64::MAX,
            n => n,
        }
    }

    fn idle(&mut self, cycles: u64, pins: &mut dyn PinBus) -> u64 {
        if !self.core.is_sleeping() || cycles == 0 {
            return 0;
        }
        let n = cycles.min(self.quiet()).max(1);
        self.core.advance(n);
        self.after(pins);
        n
    }

    fn serial_receive(&mut self, bytes: &[u8]) -> Result<()> {
        self.receive_any(bytes)
    }

    fn serial_receive_on(&mut self, port: u8, bytes: &[u8]) -> Result<()> {
        self.receive_on(port, bytes)
    }
}

impl Chip {
    /// Peripherals back to their reset state.
    fn restart(&mut self, rcc: rcc::Rcc, now: u64) {
        self.rcc = rcc;
        self.periph.restart(now);
        self.event_at = u64::MAX;
        self.now = now;
        self.ports = Default::default();
        self.evcr = 0;
        self.mapr = 0;
        self.exticr = [0; 4];
        self.exti = Exti::default();
        self.redrive = true;
        self.pins_seen = None;
        self.event = false;
        self.lines = 0;
    }

    fn note(&mut self, text: String) {
        if self.notes.len() < MAX_NOTES && !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }

    // --- memory ------------------------------------------------------------

    /// The flash is also seen from address 0, as after a normal start.
    fn flash_offset(address: u32) -> Option<usize> {
        let off = if address < io::FLASH_BYTES as u32 {
            address
        } else {
            address.checked_sub(io::FLASH_BASE)?
        };
        (off < io::FLASH_BYTES as u32).then_some(off as usize)
    }

    fn memory(&self, address: u32, count: usize) -> Option<&[u8]> {
        if let Some(off) = Self::flash_offset(address) {
            return self.flash.get(off..off.checked_add(count)?);
        }
        let off = address.checked_sub(io::SRAM_BASE)? as usize;
        self.sram.get(off..off.checked_add(count)?)
    }

    fn sram_mut(&mut self, address: u32, count: usize) -> Option<&mut [u8]> {
        let off = address.checked_sub(io::SRAM_BASE)? as usize;
        self.sram.get_mut(off..off.checked_add(count)?)
    }

    // --- pins ----------------------------------------------------------------

    /// What the debug port does with a pin while it holds it.
    fn debug_drive(&self, pin: u16) -> Option<PinDrive> {
        let swj = self.mapr >> 24 & 7;
        // PA13 JTMS, PA14 JTCK, PA15 JTDI, PB3 JTDO, PB4 NJTRST.
        match pin {
            13 if swj < 3 => Some(PinDrive::PullUp),
            14 if swj < 3 => Some(PinDrive::PullDown),
            15 if swj < 2 => Some(PinDrive::PullUp),
            19 if swj < 2 => Some(PinDrive::HighZ),
            20 if swj == 0 => Some(PinDrive::PullUp),
            _ => None,
        }
    }

    fn update_port(&mut self, k: u8, pins: &mut dyn PinBus) {
        for pin in u16::from(k) * 16..u16::from(k) * 16 + 16 {
            if io::has_pin(PinId(pin)) {
                self.update_pin(pin, pins);
            }
        }
    }

    fn update_pin(&mut self, pin: u16, pins: &mut dyn PinBus) {
        let (Some(port), bit) = (self.ports.get(usize::from(pin / 16)), u32::from(pin % 16)) else {
            return;
        };
        // Only an alternate function output asks the peripherals.
        let c = port.config(bit);
        let given = c & 3 != 0 && c >> 2 >= 2;
        let drive = self
            .debug_drive(pin)
            .unwrap_or_else(|| port.drive(bit, if given { self.alternate(pin) } else { None }));
        if let Some(d) = self.drives.get_mut(usize::from(pin))
            && (*d != drive || self.redrive)
        {
            *d = drive;
            pins.drive(PinId(pin), drive);
        }
    }

    fn is_analog(&self, pin: u16) -> bool {
        self.ports
            .get(usize::from(pin / 16))
            .is_some_and(|p| p.is_analog(u32::from(pin % 16)))
    }

    fn pin_is_high(&self, pin: u16, pins: &dyn PinBus) -> bool {
        !self.is_analog(pin) && io::has_pin(PinId(pin)) && pins.read(PinId(pin)) == Logic::High
    }

    /// Looks at the pins the peripherals watch, when one may have changed.
    fn look(&mut self, now: u64, pins: &mut dyn PinBus) {
        if self.see(now, pins) {
            self.settle(now, pins);
        }
    }

    /// The same without passing on what it causes.
    fn see(&mut self, now: u64, pins: &dyn PinBus) -> bool {
        let revision = pins.revision();
        if revision.is_some() && revision == self.pins_seen {
            return false;
        }
        self.pins_seen = revision;
        self.sample(now, pins, false);
        self.look_at_pins(now, pins);
        true
    }

    /// Looks at the pins behind the EXTI lines. `quiet`: takes the levels
    /// without looking for edges (after a change of the settings).
    fn sample(&mut self, at: u64, pins: &dyn PinBus, quiet: bool) {
        let watched = (self.exti.rtsr | self.exti.ftsr) & 0xFFFF;
        let mut now = 0u16;
        for line in (0..16u16).filter(|l| watched >> l & 1 != 0) {
            let port = self
                .exticr
                .get(usize::from(line / 4))
                .map_or(0, |r| r >> (4 * (line % 4)) & 15) as u16;
            if self.pin_is_high(port * 16 + line, pins) {
                now |= 1 << line;
            }
        }
        let before = std::mem::replace(&mut self.exti.levels, now);
        if quiet || now == before {
            return;
        }
        let rose = u32::from(now & !before) & self.exti.rtsr;
        let fell = u32::from(before & !now) & self.exti.ftsr;
        self.trigger(rose | fell, at);
    }

    /// Edges on EXTI lines, or their software trigger.
    fn trigger(&mut self, lines: u32, now: u64) {
        self.exti.pr |= lines;
        self.exti_starts_adcs(lines, now);
        if lines & self.exti.emr != 0 {
            self.event = true;
        }
        self.update_lines();
    }

    fn update_lines(&mut self) {
        let mut out = 0u64;
        let asked = self.exti.pr & self.exti.imr;
        for line in (0..16).filter(|l| asked >> l & 1 != 0) {
            out |= 1 << io::exti_irq(line);
        }
        if self.rcc.interrupt() {
            out |= 1 << io::IRQ_RCC;
        }
        self.lines = out | self.requests();
    }

    // --- registers --------------------------------------------------------------

    /// Why nothing answers at an address of the peripheral region.
    fn nobody(address: u32) -> Trap {
        for (name, base, size) in io::OTHERS {
            if address.checked_sub(base).is_some_and(|off| off < size) {
                return Trap::Unsupported(format!("{name} ({address:#010x})"));
            }
        }
        if (io::SRAM_BASE - 0x1000..io::SRAM_BASE).contains(&address) {
            return Trap::Bus("this is just below the SRAM: the stack has grown too far".into());
        }
        Trap::Bus("the chip has nothing at this address".into())
    }

    fn register(&mut self, address: u32, now: u64, pins: &mut dyn PinBus) -> Access<u32> {
        let none = || Trap::Bus("the chip has no register at this address".into());
        let block = Block::at(address);
        if let Some(b) = block {
            if !self.is_on(b) {
                return Ok(0);
            }
            if !matches!(b, Block::Afio | Block::Gpio(_)) {
                return self
                    .read_block(b, address & 0x3FF, now, pins)
                    .ok_or_else(none);
            }
        }
        if let Some(off) = address.checked_sub(io::RCC).filter(|o| *o < 0x400) {
            let v = self.rcc.read(off, now);
            self.update_lines();
            return v.ok_or_else(none);
        }
        if let Some(off) = address.checked_sub(io::FLASH_IF).filter(|o| *o < 0x400) {
            return match off {
                0 => Ok(self.rcc.flash_acr()),
                _ => io::FLASH_REGISTERS
                    .iter()
                    .find(|r| r.1 == off)
                    .map(|r| r.2)
                    .ok_or_else(none),
            };
        }
        if let Some(off) = address.checked_sub(io::AFIO).filter(|o| *o < 0x400) {
            return match off {
                0x00 => Ok(self.evcr),
                // SWJ_CFG is write-only.
                0x04 => Ok(self.mapr & !(7 << 24)),
                0x08 | 0x0C | 0x10 | 0x14 => Ok(self
                    .exticr
                    .get((off as usize - 8) / 4)
                    .copied()
                    .unwrap_or(0)),
                0x1C => Ok(0),
                _ => Err(none()),
            };
        }
        if let Some(off) = address.checked_sub(io::EXTI).filter(|o| *o < 0x400) {
            return Ok(match off {
                0x00 => self.exti.imr,
                0x04 => self.exti.emr,
                0x08 => self.exti.rtsr,
                0x0C => self.exti.ftsr,
                // A software trigger bit reads as set until its pending bit
                // is cleared; only the pending bits are kept.
                0x10 => 0,
                0x14 => self.exti.pr,
                _ => return Err(none()),
            });
        }
        if let Some(off) = address.checked_sub(io::GPIOA) {
            let k = off / 0x400;
            if let Some(port) = self.ports.get(k as usize).copied() {
                return Ok(match off % 0x400 {
                    0x00 => port.crl,
                    0x04 => port.crh,
                    0x08 => (0..16u16)
                        .filter(|b| self.pin_is_high(k as u16 * 16 + b, pins))
                        .fold(0, |v, b| v | 1 << b),
                    0x0C => u32::from(port.odr),
                    0x10 | 0x14 | 0x18 => 0,
                    _ => return Err(none()),
                });
            }
        }
        match address {
            // Medium-density device, revision X.
            io::DBGMCU => return Ok(0x2003_6410),
            0xE004_2004 => return Ok(0),
            // Flash size in KiB and the unique ID.
            0x1FFF_F7E0 => return Ok(0xFFFF_0000 | (io::FLASH_BYTES as u32 / 1024)),
            0x1FFF_F7E8 | 0x1FFF_F7EC | 0x1FFF_F7F0 => return Ok(0),
            _ => {}
        }
        Err(Self::nobody(address))
    }

    fn set_register(
        &mut self,
        address: u32,
        v: u32,
        now: u64,
        pins: &mut dyn PinBus,
    ) -> Access<()> {
        let none = || Trap::Bus("the chip has no register at this address".into());
        if let Some(b) = Block::at(address) {
            if !self.is_on(b) {
                let what = io::register_name(address).unwrap_or_else(|| format!("{address:#010x}"));
                self.note(format!(
                    "{what} was written while the clock of {} was off, so nothing happened: set \
                     {} first",
                    b.name(),
                    b.enable_name()
                ));
                return Ok(());
            }
            if !matches!(b, Block::Afio | Block::Gpio(_)) {
                return if self.write_block(b, address & 0x3FF, v, now, pins)? {
                    Ok(())
                } else {
                    Err(none())
                };
            }
        }
        if let Some(off) = address.checked_sub(io::RCC).filter(|o| *o < 0x400) {
            self.catch_up(now);
            let resets = self.rcc.write(off, v, now)?;
            if let Some((rcc::Bus::Apb2, bits)) = resets {
                self.reset_blocks(bits, now, pins);
            }
            self.retune(resets, now, pins);
            return Ok(());
        }
        if let Some(off) = address.checked_sub(io::FLASH_IF).filter(|o| *o < 0x400) {
            return match off {
                0 => {
                    self.rcc.sync(now);
                    self.rcc.set_flash_acr(v)
                }
                4..=0x20 => Err(Trap::Unsupported(
                    "writing or erasing the flash from the program".into(),
                )),
                _ => Err(none()),
            };
        }
        if let Some(off) = address.checked_sub(io::AFIO).filter(|o| *o < 0x400) {
            match off {
                0x00 => {
                    if v & 0x80 != 0 {
                        return Err(Trap::Unsupported("the event output (AFIO_EVCR)".into()));
                    }
                    self.evcr = v & 0x7F;
                }
                0x04 => {
                    if v & 0x8000 != 0 {
                        return Err(Trap::Unsupported(
                            "PD0 and PD1 as general I/O (AFIO_MAPR_PD01_REMAP): the board's \
                             crystal is on them"
                                .into(),
                        ));
                    }
                    self.mapr = v & 0x071F_FFFF;
                    self.pins_seen = None;
                    self.update_port(0, pins);
                    self.update_port(1, pins);
                }
                0x08 | 0x0C | 0x10 | 0x14 => {
                    if let Some(r) = self.exticr.get_mut((off as usize - 8) / 4) {
                        *r = v & 0xFFFF;
                    }
                    self.sample(now, pins, true);
                }
                0x1C => {}
                _ => return Err(none()),
            }
            return Ok(());
        }
        if let Some(off) = address.checked_sub(io::EXTI).filter(|o| *o < 0x400) {
            let v = v & ((1 << io::EXTI_LINES) - 1);
            match off {
                0x00 => self.exti.imr = v,
                0x04 => self.exti.emr = v,
                0x08 | 0x0C => {
                    if off == 8 {
                        self.exti.rtsr = v;
                    } else {
                        self.exti.ftsr = v;
                    }
                    // Newly watched pins start from their present level.
                    self.sample(now, pins, true);
                }
                0x10 => self.trigger(v & !self.exti.pr, now),
                0x14 => self.exti.pr &= !v,
                _ => return Err(none()),
            }
            self.settle(now, pins);
            return Ok(());
        }
        if let Some(off) = address.checked_sub(io::GPIOA)
            && let Some(port) = self.ports.get_mut((off / 0x400) as usize)
        {
            let k = (off / 0x400) as u8;
            let odr = u32::from(port.odr);
            match off % 0x400 {
                0x00 => port.crl = v,
                0x04 => port.crh = v,
                0x08 => return Ok(()),
                0x0C => port.odr = v as u16,
                // Setting wins over resetting.
                0x10 => port.odr = (odr & !(v >> 16) | v) as u16,
                0x14 => port.odr = (odr & !v) as u16,
                0x18 => {
                    if v & 0x1_FFFF != 0 {
                        return Err(Trap::Unsupported(
                            "locking the configuration of pins (GPIOx_LCKR)".into(),
                        ));
                    }
                }
                _ => return Err(none()),
            }
            if off % 0x400 < 8 {
                // An analog pin reads differently.
                self.pins_seen = None;
                self.note_debug_pins(k, off % 0x400 == 4);
            }
            self.update_port(k, pins);
            return Ok(());
        }
        if address == 0xE004_2004 {
            // DBGMCU_CR only matters to a debugger.
            return Ok(());
        }
        Err(Self::nobody(address))
    }

    /// Tells about pins set up as outputs while the debug port holds them.
    fn note_debug_pins(&mut self, k: u8, high: bool) {
        let Some(port) = self.ports.get(usize::from(k)).copied() else {
            return;
        };
        let bits = if high { 8..16u16 } else { 0..8u16 };
        for bit in bits {
            let pin = u16::from(k) * 16 + bit;
            if port.config(u32::from(bit)) & 3 != 0 && self.debug_drive(pin).is_some() {
                let name = io::pin_name(PinId(pin));
                self.note(format!(
                    "{name} belongs to the debug port after a reset and is no output until \
                     AFIO_MAPR_SWJ_CFG frees it"
                ));
            }
        }
    }

    /// RCC_APB2RSTR: puts register blocks back to their reset values.
    fn reset_blocks(&mut self, bits: u32, now: u64, pins: &mut dyn PinBus) {
        if bits == 0 {
            return;
        }
        if bits & 1 != 0 {
            self.evcr = 0;
            self.mapr = 0;
            self.exticr = [0; 4];
            self.sample(now, pins, true);
        }
        for k in 0..io::PORTS {
            if bits >> (2 + k) & 1 != 0
                && let Some(p) = self.ports.get_mut(usize::from(k))
            {
                *p = Port::default();
            }
            self.update_port(k, pins);
        }
    }
}

impl System for Chip {
    fn irq_names(&self) -> &'static [&'static str] {
        &io::IRQS
    }

    #[inline]
    fn op(&self, address: u32) -> Access<Op> {
        if let Some(off) = Self::flash_offset(address) {
            if let Some(Some(op)) = self.ops.get(off / 2) {
                return Ok(*op);
            }
            let erased = self.memory(address, 4) == Some(&[0xFF; 4]);
            return Err(Trap::Usage(if erased {
                "the program ran into erased flash".into()
            } else {
                let w = self.memory(address, 2).map_or(0, little_endian);
                if w & 0xEC00 == 0xEC00 {
                    format!(
                        "{w:#06x} starts a coprocessor or floating-point instruction, and the \
                         Cortex-M3 has none: compile the program for the Cortex-M3"
                    )
                } else {
                    format!("{w:#06x} is no instruction of the Cortex-M3")
                }
            }));
        }
        let Some(first) = self.memory(address, 2).map(little_endian) else {
            return Err(Trap::Bus("no program memory at this address".into()));
        };
        let second = self
            .memory(address.wrapping_add(2), 2)
            .map_or(0, little_endian);
        instr::decode(first as u16, second as u16).ok_or_else(|| {
            Trap::Usage(format!(
                "{first:#06x} is no instruction of the Cortex-M3 (the program runs in SRAM)"
            ))
        })
    }

    fn read(&mut self, address: u32, size: Size, now: u64, pins: &mut dyn PinBus) -> Access<u32> {
        self.now = now;
        let n = bytes_of(size);
        if let Some(b) = self.memory(address, n) {
            return Ok(little_endian(b));
        }
        if address >> 28 == 4 || address >> 20 == 0xE00 || address >> 16 == 0x1FFF {
            if !(address as usize).is_multiple_of(n) {
                return Err(Trap::Bus(format!(
                    "a peripheral register needs an address that is a multiple of {n}"
                )));
            }
            let v = self.register(address & !3, now, pins)? >> (8 * (address & 3));
            return Ok(match size {
                Size::Byte => v & 0xFF,
                Size::Half => v & 0xFFFF,
                Size::Word => v,
            });
        }
        Err(Trap::Bus(OUTSIDE.into()))
    }

    fn write(
        &mut self,
        address: u32,
        size: Size,
        value: u32,
        now: u64,
        pins: &mut dyn PinBus,
    ) -> Access<()> {
        self.now = now;
        let n = bytes_of(size);
        if let Some(b) = self.sram_mut(address, n) {
            for (b, v) in b.iter_mut().zip(value.to_le_bytes()) {
                *b = v;
            }
            return Ok(());
        }
        if Self::flash_offset(address).is_some() {
            return Err(Trap::Bus(
                "the flash is no memory a store can write (put variables in SRAM, from \
                 0x20000000 on)"
                    .into(),
            ));
        }
        if address >> 28 != 4 && address >> 20 != 0xE00 && address >> 16 != 0x1FFF {
            return Err(Trap::Bus(OUTSIDE.into()));
        }
        if !(address as usize).is_multiple_of(n) {
            return Err(Trap::Bus(format!(
                "a peripheral register needs an address that is a multiple of {n}"
            )));
        }
        let word = address & !3;
        let v = match size {
            Size::Word => value,
            // RCC and the flash interface take parts of a word; the bridge
            // to the other peripherals repeats them over the word.
            _ if word >= io::RCC => {
                let shift = 8 * (address & 3);
                let mask = if size == Size::Byte { 0xFF } else { 0xFFFF } << shift;
                self.register(word, now, pins)? & !mask | value << shift & mask
            }
            Size::Half => (value & 0xFFFF) * 0x1_0001,
            Size::Byte => (value & 0xFF) * 0x0101_0101,
        };
        self.set_register(word, v, now, pins)
    }

    #[inline]
    fn irq_lines(&self) -> u64 {
        self.lines
    }

    #[inline]
    fn take_event(&mut self) -> bool {
        std::mem::take(&mut self.event)
    }
}

const OUTSIDE: &str = "the chip has no memory there (flash from 0x08000000 to 0x0800ffff, SRAM \
                       from 0x20000000 to 0x20004fff)";

#[cfg(test)]
mod periph_tests;
#[cfg(test)]
mod tests;
