//! The timers, USARTs and ADCs in the chip: their clocks, pins, links with
//! each other, interrupt lines and registers, and the order in which their
//! events happen.

use super::adc::{self, Adc, Source};
use super::rcc::Bus;
use super::timer::{Fired, INPUTS, Info, LINES, Timer, Wave};
use super::usart::{MAX_INCOMING, Usart};
use super::{Access, Chip, Stm32f103, io};
use crate::cortex_m::Trap;
use crate::{Logic, PinBus, PinId, Result, VsmError};

/// Rounds in which timers may set each other off within one moment. More
/// would be a ring of triggers without end.
const MAX_ROUNDS: usize = 16;

/// A block of registers behind a clock enable bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Block {
    Afio,
    Gpio(u8),
    /// Numbered from 0.
    Tim(u8),
    Usart(u8),
    Adc(u8),
}

impl Block {
    /// The block of a peripheral address.
    pub fn at(address: u32) -> Option<Self> {
        Some(match address >> 10 << 10 {
            io::AFIO => Self::Afio,
            0x4000_0000 => Self::Tim(1),
            0x4000_0400 => Self::Tim(2),
            0x4000_0800 => Self::Tim(3),
            0x4000_4400 => Self::Usart(1),
            0x4000_4800 => Self::Usart(2),
            0x4001_2400 => Self::Adc(0),
            0x4001_2800 => Self::Adc(1),
            0x4001_2C00 => Self::Tim(0),
            0x4001_3800 => Self::Usart(0),
            base => {
                let k = base.checked_sub(io::GPIOA)? / 0x400;
                return (k < u32::from(io::PORTS)).then_some(Self::Gpio(k as u8));
            }
        })
    }

    /// Its bus and its bit in the enable and reset registers of RCC.
    pub fn gate(self) -> (Bus, u32) {
        match self {
            Self::Afio => (Bus::Apb2, 0),
            Self::Gpio(k) => (Bus::Apb2, 2 + u32::from(k)),
            Self::Adc(k) => (Bus::Apb2, 9 + u32::from(k)),
            Self::Tim(0) => (Bus::Apb2, 11),
            Self::Usart(0) => (Bus::Apb2, 14),
            Self::Tim(k) => (Bus::Apb1, u32::from(k) - 1),
            Self::Usart(k) => (Bus::Apb1, 16 + u32::from(k)),
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Afio => "AFIO".into(),
            Self::Gpio(k) => format!("GPIO{}", io::port_letter(k)),
            Self::Tim(k) => format!("TIM{}", k + 1),
            Self::Usart(k) => format!("USART{}", k + 1),
            Self::Adc(k) => format!("ADC{}", k + 1),
        }
    }

    /// The name of its clock enable bit.
    pub fn enable_name(self) -> String {
        let register = match self.gate().0 {
            Bus::Apb1 => "RCC_APB1ENR",
            Bus::Apb2 => "RCC_APB2ENR",
        };
        match self {
            Self::Gpio(k) => format!("{register}_IOP{}EN", io::port_letter(k)),
            _ => format!("{register}_{}EN", self.name()),
        }
    }
}

/// The timers, USARTs and ADCs.
#[derive(Debug, Clone)]
pub(super) struct Peripherals {
    timers: [Timer; 4],
    usarts: [Usart; 3],
    adcs: [Adc; 2],
    /// The cycle a peripheral's clock was turned off at, in the order
    /// timers, USARTs, ADCs; they start without a clock.
    stopped: [Option<u64>; 9],
    /// Something looks at pins: EXTI, a timer or a receiver.
    pub watching: bool,
    /// What an event went wrong with, for the next step to tell.
    pub trouble: Option<Trap>,
    /// The USART the serial monitor shows, once the program uses one.
    port: Option<u8>,
    /// What the terminal sent before that.
    early: Vec<u8>,
}

impl Peripherals {
    pub fn new(now: u64) -> Self {
        Self {
            timers: std::array::from_fn(|k| Timer::new(k as u8, 1, now)),
            usarts: std::array::from_fn(|k| Usart::new(k as u8, 1)),
            adcs: std::array::from_fn(|k| Adc::new(k as u8)),
            stopped: [Some(now); 9],
            watching: false,
            trouble: None,
            port: None,
            early: Vec::new(),
        }
    }

    /// A reset the program asked for: the terminals stay connected.
    pub fn restart(&mut self, now: u64) {
        let fresh = Self::new(now);
        let old = std::mem::replace(self, fresh);
        self.usarts = old.usarts;
        for u in &mut self.usarts {
            u.reset();
            u.set_divisor(1);
        }
        self.port = old.port;
        self.early = old.early;
    }

    /// After a power-on, or for a new program, nothing was sent yet.
    pub fn forget_serial(&mut self) {
        for u in &mut self.usarts {
            u.power_on();
        }
        self.port = None;
        self.early.clear();
    }
}

const BLOCKS: [Block; 9] = [
    Block::Tim(0),
    Block::Tim(1),
    Block::Tim(2),
    Block::Tim(3),
    Block::Usart(0),
    Block::Usart(1),
    Block::Usart(2),
    Block::Adc(0),
    Block::Adc(1),
];

/// The number of a timer's trigger output in EXTSEL and JEXTSEL.
fn trgo_trigger(timer: usize) -> (Option<u32>, Option<u32>) {
    match timer {
        0 => (None, Some(0)),
        1 => (None, Some(2)),
        2 => (Some(4), None),
        _ => (None, Some(5)),
    }
}

/// The numbers of a timer channel there.
fn channel_trigger(timer: usize, channel: usize) -> (Option<u32>, Option<u32>) {
    match (timer, channel) {
        (0, 0..=2) => (Some(channel as u32), None),
        (0, 3) => (None, Some(1)),
        (1, 0) => (None, Some(3)),
        (1, 1) => (Some(3), None),
        (2, 3) => (None, Some(4)),
        (3, 3) => (Some(5), None),
        _ => (None, None),
    }
}

impl Chip {
    pub(super) fn is_on(&self, block: Block) -> bool {
        let (bus, bit) = block.gate();
        self.rcc.is_on(bus, bit)
    }

    fn timer_on(&self, k: usize) -> bool {
        self.is_on(Block::Tim(k as u8))
    }

    fn usart_on(&self, k: usize) -> bool {
        self.is_on(Block::Usart(k as u8))
    }

    /// The period of the ADCs' clock in cycles, its frequency, and the
    /// cycles of a microsecond.
    fn adc_clock(&self) -> (u64, u64, u64) {
        let d = self.rcc.adc_divisor();
        let hclk = self.rcc.hclk();
        (d, hclk / d.max(1), hclk.div_ceil(1_000_000))
    }

    // --- events --------------------------------------------------------------

    /// Carries out everything that happens up to cycle `now`, in order.
    pub(super) fn run_to(&mut self, now: u64, pins: &mut dyn PinBus) {
        while self.event_at <= now && self.periph.trouble.is_none() {
            let at = self.event_at;
            if at >= self.rcc.event_at() {
                self.rcc.sync(at);
            }
            self.sync(at, pins);
            self.settle(at, pins);
        }
    }

    /// Brings every peripheral with a clock up to cycle `at`.
    fn sync(&mut self, at: u64, pins: &mut dyn PinBus) {
        let on: [bool; 9] = BLOCKS.map(|b| self.is_on(b));
        let (timers, rest) = on.split_at(4);
        let (usarts, adcs) = rest.split_at(3);
        for (t, _) in self.periph.timers.iter_mut().zip(timers).filter(|t| *t.1) {
            t.sync(at);
        }
        for (k, on) in usarts.iter().enumerate() {
            if *on {
                self.sync_usart(k, at);
            }
        }
        let clock = self.adc_clock().0;
        for (k, on) in adcs.iter().enumerate() {
            if *on {
                self.sync_adc(k, at, clock, pins);
            }
        }
    }

    fn sync_usart(&mut self, k: usize, at: u64) {
        let tx = io::usart_pins(k, self.mapr).map(|p| p.0);
        let wired = tx.is_some_and(|p| self.gives_way(p));
        let Some(u) = self.periph.usarts.get_mut(k) else {
            return;
        };
        if u.sync(at, wired) {
            let name = u.name();
            let why = match tx {
                Some(p) => format!(
                    "{} is no alternate function output: set its CNF bits to 2 and MODE to an \
                     output in GPIO{}_CR{}",
                    io::pin_name(p),
                    io::port_letter((p.0 / 16) as u8),
                    if p.0 % 16 < 8 { 'L' } else { 'H' }
                ),
                None => "AFIO_MAPR moves it to a pin this package does not have".into(),
            };
            self.note(format!("{name} sends, but nothing leaves the chip: {why}"));
        }
    }

    fn sync_adc(&mut self, k: usize, at: u64, clock: u64, pins: &mut dyn PinBus) {
        let ports = self.ports;
        let mut pulled = None;
        let Some(a) = self.periph.adcs.get_mut(k) else {
            return;
        };
        let before = a.last();
        let result = a.sync(at, clock, |s| match s {
            Source::Pin(p) => {
                // Analog, or a floating input.
                let config = ports
                    .get(usize::from(p / 16))
                    .map_or(0, |port| port.config(u32::from(p % 16)));
                if config != 0 && config != 4 {
                    pulled = Some(PinId(p));
                }
                pins.voltage(PinId(p))
            }
            Source::Temperature => adc::TEMPERATURE_V,
            Source::Reference => adc::REFERENCE_V,
            Source::Ground => 0.0,
        });
        let raw = before.is_none() && a.last().is_some() && !a.is_calibrated();
        let name = a.name();
        if raw {
            self.note(format!(
                "{name} was not calibrated: on the chip its results are then a few steps off \
                 (set ADC_CR2_RSTCAL and then ADC_CR2_CAL, and wait for each to clear)"
            ));
        }
        if let Some(p) = pulled {
            self.note(format!(
                "{name} measures {}, which is no analog input: its driver or its pull changes \
                 the voltage (clear its CNF and MODE bits)",
                io::pin_name(p)
            ));
        }
        if let Err(t) = result {
            self.periph.trouble = Some(t);
        }
    }

    /// Passes on what the timers did: to each other, to the ADCs and to the
    /// pins. Then works out the interrupt lines and the next event.
    pub(super) fn settle(&mut self, at: u64, pins: &mut dyn PinBus) {
        self.now = at;
        for _ in 0..MAX_ROUNDS {
            let mut drove = false;
            for k in 0..self.periph.usarts.len() {
                let u = self.periph.usarts.get_mut(k);
                if u.is_some_and(|u| std::mem::take(&mut u.changed))
                    && let Some((tx, _)) = io::usart_pins(k, self.mapr)
                {
                    self.update_pin(tx.0, pins);
                    drove = true;
                }
            }
            let mut idle = true;
            for k in 0..self.periph.timers.len() {
                let t = self.periph.timers.get_mut(k);
                let fired = t.map(Timer::take_fired).unwrap_or_default();
                if fired != Fired::default() {
                    idle = false;
                    drove |= self.pass_on(k, fired, at, pins);
                }
            }
            if drove && self.periph.watching {
                self.see(at, pins);
            } else if idle {
                break;
            }
        }
        self.update_lines();
        self.plan(at);
    }

    /// Returns whether a pin was driven.
    fn pass_on(&mut self, k: usize, f: Fired, at: u64, pins: &mut dyn PinBus) -> bool {
        if f.trgo_rise || f.trgo_fall {
            let level = self.periph.timers.get(k).is_some_and(Timer::trigger_output);
            for (j, t) in self.periph.timers.iter_mut().enumerate() {
                if j != k {
                    t.linked(k as u8, f, level, at);
                }
            }
        }
        if f.trgo_rise {
            self.start_adcs(trgo_trigger(k), at);
        }
        for ch in (0..4).filter(|ch| f.rises >> ch & 1 != 0) {
            self.start_adcs(channel_trigger(k, ch), at);
        }
        let mut drove = false;
        for line in (0..LINES).filter(|l| f.outputs >> l & 1 != 0) {
            if let Some(p) = io::timer_pin(k, line, self.mapr) {
                self.update_pin(p.0, pins);
                drove = true;
            }
        }
        drove
    }

    /// A trigger for the regular and for the injected conversions.
    fn start_adcs(&mut self, (regular, injected): (Option<u32>, Option<u32>), at: u64) {
        if regular.is_none() && injected.is_none() {
            return;
        }
        let (clock, hz, _) = self.adc_clock();
        for k in 0..2u8 {
            if self.is_on(Block::Adc(k))
                && let Some(a) = self.periph.adcs.get_mut(usize::from(k))
                && let Err(t) = a.trigger(regular, injected, at, clock, hz)
            {
                self.periph.trouble = Some(t);
            }
        }
    }

    /// Edges of EXTI lines 11 and 15 start conversions.
    pub(super) fn exti_starts_adcs(&mut self, lines: u32, at: u64) {
        let on = |line: u32, n: u32| (lines >> line & 1 != 0).then_some(n);
        self.start_adcs((on(11, 6), on(15, 6)), at);
    }

    /// Works out the cycle of the next event.
    pub(super) fn plan(&mut self, now: u64) {
        let mut at = self.rcc.event_at();
        let mut watching = (self.exti.rtsr | self.exti.ftsr) & 0xFFFF != 0;
        for (k, t) in self.periph.timers.iter().enumerate() {
            if self.timer_on(k) {
                at = at.min(t.next_event());
                watching |= t.listens();
            }
        }
        for (k, u) in self.periph.usarts.iter().enumerate() {
            if self.usart_on(k) {
                at = at.min(u.next_event(now));
                watching |= u.receives();
            }
        }
        for (k, a) in self.periph.adcs.iter().enumerate() {
            if self.is_on(Block::Adc(k as u8)) {
                at = at.min(a.next_event());
            }
        }
        // What is due happens at the next step at the latest.
        self.event_at = at.max(now.saturating_add(1));
        self.periph.watching = watching;
    }

    // --- pins ------------------------------------------------------------------

    /// Whether a pin is an output given to a peripheral.
    fn gives_way(&self, pin: PinId) -> bool {
        self.debug_drive(pin.0).is_none()
            && self
                .ports
                .get(usize::from(pin.0 / 16))
                .map(|p| p.config(u32::from(pin.0 % 16)))
                .is_some_and(|c| c & 3 != 0 && c >> 2 >= 2)
    }

    /// What the peripherals put on a pin; `None` when none drives it.
    pub(super) fn alternate(&self, pin: u16) -> Option<bool> {
        for (k, u) in self.periph.usarts.iter().enumerate() {
            if io::usart_pins(k, self.mapr).is_some_and(|p| p.0 == PinId(pin))
                && let Some(level) = u.output(self.now)
            {
                return Some(level);
            }
        }
        for (k, t) in self.periph.timers.iter().enumerate() {
            for line in 0..LINES {
                if let Some(level) = t.output(line)
                    && io::timer_pin(k, line, self.mapr) == Some(PinId(pin))
                {
                    return Some(level);
                }
            }
        }
        None
    }

    /// The levels at a timer's channel, ETR and BKIN pins.
    fn timer_levels(&self, k: usize, pins: &dyn PinBus) -> [bool; INPUTS] {
        std::array::from_fn(|i| {
            let line = if i < 4 { i } else { i + 3 };
            io::timer_pin(k, line, self.mapr).is_some_and(|p| self.pin_is_high(p.0, pins))
        })
    }

    /// The level at a USART's RX pin. A pin that floats rests high, as a
    /// line with nothing on it does through its pull-up.
    fn rx_level(&self, k: usize, pins: &dyn PinBus) -> bool {
        io::usart_pins(k, self.mapr)
            .is_none_or(|(_, rx)| pins.read(rx) != Logic::Low && !self.is_analog(rx.0))
    }

    /// Shows the pins to the timers and receivers that look at them.
    pub(super) fn look_at_pins(&mut self, now: u64, pins: &dyn PinBus) {
        for k in 0..4 {
            if self.timer_on(k) && self.periph.timers.get(k).is_some_and(Timer::listens) {
                let levels = self.timer_levels(k, pins);
                if let Some(t) = self.periph.timers.get_mut(k) {
                    t.sync(now);
                    t.look(levels, false, now);
                }
            }
        }
        for k in 0..3 {
            if self.usart_on(k) && self.periph.usarts.get(k).is_some_and(Usart::receives) {
                let level = self.rx_level(k, pins);
                if let Some(u) = self.periph.usarts.get_mut(k) {
                    u.look(level, now);
                }
            }
        }
    }

    // --- interrupts ----------------------------------------------------------------

    /// The interrupt request lines of these peripherals.
    pub(super) fn requests(&self) -> u64 {
        let mut out = 0;
        for (k, t) in self.periph.timers.iter().enumerate() {
            let on = t.interrupts();
            if k == 0 {
                for (j, on) in on.iter().enumerate() {
                    out |= u64::from(*on) << (usize::from(io::IRQ_TIM1) + j);
                }
            } else if on.contains(&true) {
                out |= 1 << (usize::from(io::IRQ_TIM2) + k - 1);
            }
        }
        for (k, u) in self.periph.usarts.iter().enumerate() {
            out |= u64::from(u.interrupt()) << (usize::from(io::IRQ_USART1) + k);
        }
        let adc = self.periph.adcs.iter().any(Adc::interrupt);
        out | u64::from(adc) << io::IRQ_ADC
    }

    // --- registers -------------------------------------------------------------------

    /// Reads a register of a timer, USART or ADC; `None` when there is none
    /// at the offset.
    pub(super) fn read_block(
        &mut self,
        block: Block,
        offset: u32,
        now: u64,
        pins: &mut dyn PinBus,
    ) -> Option<u32> {
        let p = &mut self.periph;
        let v = match block {
            Block::Tim(k) => {
                let t = p.timers.get_mut(usize::from(k))?;
                if offset > 0x4C {
                    return None;
                }
                t.sync(now);
                t.read(offset)
            }
            Block::Usart(k) => p.usarts.get_mut(usize::from(k))?.read(offset)?,
            Block::Adc(k) => p.adcs.get_mut(usize::from(k))?.read(offset)?,
            Block::Afio | Block::Gpio(_) => return None,
        };
        self.settle(now, pins);
        Some(v)
    }

    /// Writes a register of a timer, USART or ADC; false when there is none
    /// at the offset.
    pub(super) fn write_block(
        &mut self,
        block: Block,
        offset: u32,
        v: u32,
        now: u64,
        pins: &mut dyn PinBus,
    ) -> Access<bool> {
        let there = match block {
            Block::Tim(k) => {
                let k = usize::from(k);
                // A timer that begins to look at its pins finds them as
                // they are.
                let levels = self.timer_levels(k, pins);
                let Some(t) = self.periph.timers.get_mut(k) else {
                    return Ok(false);
                };
                t.sync(now);
                if !t.listens() {
                    t.look(levels, true, now);
                }
                t.write(offset, v, now)?;
                offset <= 0x4C
            }
            Block::Usart(k) => {
                let level = self.rx_level(usize::from(k), pins);
                let Some(u) = self.periph.usarts.get_mut(usize::from(k)) else {
                    return Ok(false);
                };
                u.look(level, now);
                let there = u.write(offset, v, now)?;
                let (on, sends) = (u.transmits() || u.receives(), u.transmits());
                if on && self.periph.port.is_none() {
                    self.periph.port = Some(k);
                    // It fits: the queue has the same limit.
                    u.send_to(&std::mem::take(&mut self.periph.early));
                }
                if offset == 4 && !sends {
                    self.note(format!(
                        "USART{n}_DR was written while the transmitter was off, so nothing is \
                         sent: set USART_CR1_UE and USART_CR1_TE of USART{n} first",
                        n = k + 1
                    ));
                }
                there
            }
            Block::Adc(k) => {
                let clock = self.adc_clock();
                let Some(a) = self.periph.adcs.get_mut(usize::from(k)) else {
                    return Ok(false);
                };
                let there = a.write(offset, v, now, clock)?;
                if offset == 8 && Adc::start_is_lost(v) {
                    self.note(format!(
                        "ADC{}_CR2_SWSTART and JSWSTART start nothing unless they are the chosen \
                         trigger: set EXTSEL (or JEXTSEL) to 7 and EXTTRIG (or JEXTTRIG)",
                        k + 1
                    ));
                }
                there
            }
            Block::Afio | Block::Gpio(_) => return Ok(false),
        };
        self.settle(now, pins);
        Ok(there)
    }

    /// After a write to RCC at cycle `now`: new clocks, clocks that were
    /// turned on or off, and blocks put back to their reset state.
    pub(super) fn retune(&mut self, resets: Option<(Bus, u32)>, now: u64, pins: &mut dyn PinBus) {
        let on = BLOCKS.map(|b| self.is_on(b));
        let timer_divisor = [Bus::Apb1, Bus::Apb2].map(|b| self.rcc.timer_divisor(b));
        let bus_divisor = [Bus::Apb1, Bus::Apb2].map(|b| self.rcc.bus_divisor(b));
        let p = &mut self.periph;
        for ((block, on), stopped) in BLOCKS.into_iter().zip(on).zip(&mut p.stopped) {
            let (bus, bit) = block.gate();
            let of = |d: [u64; 2]| if bus == Bus::Apb1 { d[0] } else { d[1] };
            // Cycles it stood still, when its clock comes back.
            let mut rested = None;
            if on {
                rested = stopped.take().map(|at| now.saturating_sub(at));
            } else if stopped.is_none() {
                *stopped = Some(now);
            }
            let reset = resets.is_some_and(|(b, bits)| b == bus && bits >> bit & 1 != 0);
            match block {
                Block::Tim(k) => {
                    let Some(t) = p.timers.get_mut(usize::from(k)) else {
                        continue;
                    };
                    if reset {
                        *t = Timer::new(k, of(timer_divisor), now);
                    }
                    t.set_divisor(of(timer_divisor), now);
                    if let Some(n) = rested {
                        t.shift(n, now);
                    }
                }
                Block::Usart(k) => {
                    let Some(u) = p.usarts.get_mut(usize::from(k)) else {
                        continue;
                    };
                    if reset {
                        u.reset();
                    }
                    u.set_divisor(of(bus_divisor));
                    if let Some(n) = rested {
                        u.shift(n);
                    }
                }
                Block::Adc(k) => {
                    let Some(a) = p.adcs.get_mut(usize::from(k)) else {
                        continue;
                    };
                    if reset {
                        *a = Adc::new(k);
                    }
                    if let Some(n) = rested {
                        a.shift(n);
                    }
                }
                Block::Afio | Block::Gpio(_) => {}
            }
        }
        if resets.is_some_and(|(_, bits)| bits != 0) {
            for k in 0..io::PORTS {
                self.update_port(k, pins);
            }
        }
        self.settle(now, pins);
    }

    /// Brings the timers up to date before their clocks change.
    pub(super) fn catch_up(&mut self, now: u64) {
        for k in 0..4 {
            if self.timer_on(k)
                && let Some(t) = self.periph.timers.get_mut(k)
            {
                t.sync(now);
            }
        }
    }
}

// --- what a runner sees ------------------------------------------------------

/// Why a wave of a timer does not reach a pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    /// The pin is no alternate function output.
    PinMode,
    /// TIM1 drives nothing without its main output enable.
    MainOutput,
    /// The package has no pin for it.
    NoPin,
}

/// A wave a timer makes.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerWave {
    /// `TIM3_CH1`, `TIM1_CH2N`.
    pub signal: String,
    pub pin: Option<PinId>,
    pub hz: f64,
    /// The part of the time the pin is high.
    pub duty: f64,
    pub blocked: Option<Blocked>,
}

/// A timer whose clock is on.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerState {
    pub name: String,
    pub info: Info,
    /// The clock before the prescaler.
    pub clock_hz: u64,
}

/// A USART.
#[derive(Debug, Clone, PartialEq)]
pub struct PortState {
    pub name: String,
    pub transmits: bool,
    pub receives: bool,
    /// 0 while no baud rate is set.
    pub baud: f64,
    /// TX and RX, when the package has them.
    pub pins: Option<(PinId, PinId)>,
    pub sent: usize,
    pub dropped: u64,
    pub waiting: usize,
}

/// An ADC.
#[derive(Debug, Clone, PartialEq)]
pub struct AdcState {
    pub name: String,
    pub enabled: bool,
    pub converting: bool,
    pub calibrated: bool,
    /// Channel and result of the last conversion.
    pub last: Option<(u32, u16)>,
}

fn too_many() -> VsmError {
    VsmError::Limit(format!(
        "more than {MAX_INCOMING} bytes are waiting for the serial receiver"
    ))
}

impl Stm32f103 {
    /// The timers whose clocks are on.
    pub fn timers(&self) -> Vec<TimerState> {
        let c = &self.chip;
        let now = self.core.cycles();
        let list = c.periph.timers.iter().enumerate();
        list.filter(|(k, _)| c.timer_on(*k))
            .map(|(k, t)| {
                let mut t = t.clone();
                t.sync(now);
                let bus = Block::Tim(k as u8).gate().0;
                TimerState {
                    name: t.name(),
                    info: t.info(),
                    clock_hz: c.rcc.hclk() / c.rcc.timer_divisor(bus),
                }
            })
            .collect()
    }

    /// The waves of the running timers.
    pub fn waves(&self) -> Vec<TimerWave> {
        let c = &self.chip;
        let mut out = Vec::new();
        for (k, t) in c.periph.timers.iter().enumerate() {
            if !c.timer_on(k) {
                continue;
            }
            let bus = Block::Tim(k as u8).gate().0;
            let clock = c.rcc.hclk() as f64 / c.rcc.timer_divisor(bus) as f64;
            for Wave { line, period, duty } in t.waves() {
                let pin = io::timer_pin(k, line, c.mapr);
                let (ch, n) = if line < 4 {
                    (line + 1, "")
                } else {
                    (line - 3, "N")
                };
                out.push(TimerWave {
                    signal: format!("{}_CH{ch}{n}", t.name()),
                    pin,
                    hz: clock / period.max(1) as f64,
                    duty,
                    blocked: match pin {
                        None => Some(Blocked::NoPin),
                        Some(_) if t.held_back() => Some(Blocked::MainOutput),
                        Some(p) if !c.gives_way(p) => Some(Blocked::PinMode),
                        Some(_) => None,
                    },
                });
            }
        }
        out
    }

    /// The three USARTs.
    pub fn serial_ports(&self) -> Vec<PortState> {
        let c = &self.chip;
        let list = c.periph.usarts.iter().enumerate();
        list.map(|(k, u)| {
            let bus = Block::Usart(k as u8).gate().0;
            let clock = c.rcc.hclk() as f64 / c.rcc.bus_divisor(bus) as f64;
            let on = c.usart_on(k);
            PortState {
                name: u.name(),
                transmits: on && u.transmits(),
                receives: on && u.receives(),
                baud: match u.clocks_per_bit() {
                    0 => 0.0,
                    n => clock / f64::from(n),
                },
                pins: io::usart_pins(k, c.mapr),
                sent: u.sent().len(),
                dropped: u.dropped(),
                waiting: u.waiting()
                    + if k == 0 && c.periph.port.is_none() {
                        c.periph.early.len()
                    } else {
                        0
                    },
            }
        })
        .collect()
    }

    /// The USART (from 0) a serial monitor belongs to: the first one the
    /// program turned on, USART1 before that.
    pub fn serial_port(&self) -> u8 {
        self.chip.periph.port.unwrap_or(0)
    }

    /// The bytes the program sent on USART `port` (from 0).
    pub fn serial_sent(&self, port: u8) -> &[u8] {
        let u = self.chip.periph.usarts.get(usize::from(port));
        u.map_or(&[], Usart::sent)
    }

    /// Empties the records of sent bytes, for a reader that has taken them.
    pub fn clear_serial_sent(&mut self) {
        for u in &mut self.chip.periph.usarts {
            u.clear_sent();
        }
    }

    /// Queues bytes for the receiver of USART `port` (from 0), as a serial
    /// terminal sends them.
    pub(super) fn receive_on(&mut self, port: u8, bytes: &[u8]) -> Result<()> {
        let Some(u) = self.chip.periph.usarts.get_mut(usize::from(port)) else {
            return Err(VsmError::Limit("the chip has USART1 to USART3".into()));
        };
        if !u.send_to(bytes) {
            return Err(too_many());
        }
        self.chip.plan(self.core.cycles());
        Ok(())
    }

    /// Queues bytes for the USART the program uses, or will use first.
    pub(super) fn receive_any(&mut self, bytes: &[u8]) -> Result<()> {
        if let Some(port) = self.chip.periph.port {
            return self.receive_on(port, bytes);
        }
        let early = &mut self.chip.periph.early;
        if early.len().saturating_add(bytes.len()) > MAX_INCOMING {
            return Err(too_many());
        }
        early.extend_from_slice(bytes);
        Ok(())
    }

    /// The two ADCs.
    pub fn converters(&self) -> Vec<AdcState> {
        let list = self.chip.periph.adcs.iter().enumerate();
        list.map(|(k, a)| AdcState {
            name: a.name(),
            enabled: self.chip.is_on(Block::Adc(k as u8)) && a.enabled(),
            converting: a.is_converting(),
            calibrated: a.is_calibrated(),
            last: a.last(),
        })
        .collect()
    }
}
