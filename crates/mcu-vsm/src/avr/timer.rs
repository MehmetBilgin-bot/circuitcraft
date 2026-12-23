//! Timer/Counter0, 1 and 2 of the ATmega328P, from the public datasheet
//! (DS40002061, chapters "8-bit Timer/Counter0 with PWM", "16-bit
//! Timer/Counter1 with PWM", "8-bit Timer/Counter2 with PWM and
//! Asynchronous Operation" and "Timer/Counter0 and Timer/Counter1
//! Prescalers").
//!
//! Every waveform generation mode is modelled: normal, CTC, fast PWM,
//! phase correct PWM and (Timer1) phase and frequency correct PWM, with
//! their TOP values, double-buffered compare registers, the compare output
//! modes on the OCnA/OCnB pins, the overflow, compare and input capture
//! flags, the 16-bit TEMP register of Timer1, external clocks on T0/T1,
//! the force output compare strobes and GTCCR prescaler resets.
//!
//! Timing convention: the counter changes on each timer clock, and an
//! event (a compare match, overflow, TOP or BOTTOM) happens on the timer
//! clock that moves the counter away from the matching value, as in the
//! datasheet's timing diagrams. Phase correct counters turn at TOP and at
//! BOTTOM, and the overflow flag is set when they turn at BOTTOM. Events
//! are handled at the end of the instruction during which they happen.

use super::{Atmega328p, bit, io};
use crate::{PinId, Result, VsmError};

/// One timer's counter state (registers that need no extra state live in
/// the data memory).
#[derive(Debug, Clone, Default)]
pub(crate) struct TimerState {
    /// The counter.
    pub tcnt: u16,
    /// Active compare values (A, B); the registers hold the buffers.
    pub ocr: [u16; 2],
    /// Phase correct modes: counting down.
    pub down: bool,
    /// A CPU write to TCNT blocks the compare match on the next timer
    /// clock.
    pub block: bool,
    /// Output compare levels OCnA, OCnB.
    pub oc: [bool; 2],
    /// External clock edges (T0/T1) not counted yet.
    pub edges: u64,
}

/// How a timer counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    Normal,
    Ctc,
    Fast,
    Phase,
    PhaseFreq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Top {
    Fixed(u16),
    OcrA,
    Icr,
}

/// Static description of one timer.
pub(crate) struct Desc {
    pub name: &'static str,
    pub tccra: u16,
    pub tccrb: u16,
    pub tcnt: u16,
    pub ocra: u16,
    pub ocrb: u16,
    pub icr: Option<u16>,
    pub timsk: u16,
    pub tifr: u16,
    pub wide: bool,
    /// OCnA, OCnB pins.
    pub oc: [PinId; 2],
    /// External clock pin (T0, T1).
    pub ext: Option<PinId>,
    /// Timer2 has its own prescaler with other divisions.
    pub own_prescaler: bool,
    /// PRR bit that shuts the timer down.
    pub prr: u8,
}

pub const TCCR0A: u16 = 0x44;
pub const TCCR0B: u16 = 0x45;
pub const TCNT0: u16 = 0x46;
pub const OCR0A: u16 = 0x47;
pub const OCR0B: u16 = 0x48;
pub const TIMSK0: u16 = 0x6E;
pub const TIFR0: u16 = 0x35;
pub const TCCR1A: u16 = 0x80;
pub const TCCR1B: u16 = 0x81;
pub const TCCR1C: u16 = 0x82;
pub const TCNT1L: u16 = 0x84;
pub const ICR1L: u16 = 0x86;
pub const OCR1AL: u16 = 0x88;
pub const OCR1BL: u16 = 0x8A;
pub const TIMSK1: u16 = 0x6F;
pub const TIFR1: u16 = 0x36;
pub const TCCR2A: u16 = 0xB0;
pub const TCCR2B: u16 = 0xB1;
pub const TCNT2: u16 = 0xB2;
pub const OCR2A: u16 = 0xB3;
pub const OCR2B: u16 = 0xB4;
pub const TIMSK2: u16 = 0x70;
pub const TIFR2: u16 = 0x37;
pub const ASSR: u16 = 0xB6;
pub const GTCCR: u16 = 0x43;

/// Flag bits in TIFRn / TIMSKn.
pub const TOV: u8 = 0;
pub const OCFA: u8 = 1;
pub const OCFB: u8 = 2;
pub const ICF: u8 = 5;

const T0: Desc = Desc {
    name: "Timer0",
    tccra: TCCR0A,
    tccrb: TCCR0B,
    tcnt: TCNT0,
    ocra: OCR0A,
    ocrb: OCR0B,
    icr: None,
    timsk: TIMSK0,
    tifr: TIFR0,
    wide: false,
    oc: [PinId(16 + 6), PinId(16 + 5)],
    ext: Some(PinId(16 + 4)),
    own_prescaler: false,
    prr: 5,
};
const T1: Desc = Desc {
    name: "Timer1",
    tccra: TCCR1A,
    tccrb: TCCR1B,
    tcnt: TCNT1L,
    ocra: OCR1AL,
    ocrb: OCR1BL,
    icr: Some(ICR1L),
    timsk: TIMSK1,
    tifr: TIFR1,
    wide: true,
    oc: [PinId(1), PinId(2)],
    ext: Some(PinId(16 + 5)),
    own_prescaler: false,
    prr: 3,
};
const T2: Desc = Desc {
    name: "Timer2",
    tccra: TCCR2A,
    tccrb: TCCR2B,
    tcnt: TCNT2,
    ocra: OCR2A,
    ocrb: OCR2B,
    icr: None,
    timsk: TIMSK2,
    tifr: TIFR2,
    wide: false,
    oc: [PinId(3), PinId(16 + 3)],
    ext: None,
    own_prescaler: true,
    prr: 6,
};

pub(crate) const TIMERS: [Desc; 3] = [T0, T1, T2];

/// Input capture pin ICP1 (PB0).
pub const ICP1: PinId = PinId(0);

/// Interrupt vectors (compare A, compare B, overflow) of each timer and
/// Timer1's capture vector.
pub const VECTORS: [(u16, u16, u16); 3] = [(14, 15, 16), (11, 12, 13), (7, 8, 9)];
pub const VECTOR_CAPT1: u16 = 10;

/// What a timer's waveform generation bits select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    pub wave: Wave,
    pub top: Top,
    /// WGMn2 (8-bit) / WGM13 (16-bit), which lets COMnA = 1 toggle OCnA
    /// in PWM modes.
    pub toggle_a: bool,
}

/// What one timer is doing, for display.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerInfo {
    pub name: &'static str,
    pub wave: Wave,
    /// Timer clock divisor (0 = stopped; external clocks report 0 too).
    pub divisor: u32,
    pub external: bool,
    pub tcnt: u16,
    pub top: u16,
}

/// A PWM or square wave on an output compare pin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PwmInfo {
    pub pin: PinId,
    pub hz: f64,
    /// High time fraction 0..=1.
    pub duty: f64,
}

fn divisor(own: bool, cs: u8) -> Option<u32> {
    let table: [u32; 8] = if own {
        [0, 1, 8, 32, 64, 128, 256, 1024]
    } else {
        [0, 1, 8, 64, 256, 1024, 0, 0]
    };
    table.get(usize::from(cs & 7)).copied().filter(|d| *d > 0)
}

impl Atmega328p {
    fn tget(&self, t: usize) -> &TimerState {
        let [a, b, c] = &self.timers;
        match t {
            1 => b,
            2 => c,
            _ => a,
        }
    }

    fn tmut(&mut self, t: usize) -> Option<&mut TimerState> {
        self.timers.get_mut(t)
    }

    fn desc(t: usize) -> &'static Desc {
        match t {
            1 => &T1,
            2 => &T2,
            _ => &T0,
        }
    }

    fn reg16(&self, address: u16) -> u16 {
        u16::from_le_bytes([self.peek(address), self.peek(address.wrapping_add(1))])
    }

    fn set_reg16(&mut self, address: u16, v: u16, wide: bool) {
        let [lo, hi] = v.to_le_bytes();
        self.poke(address, lo);
        if wide {
            self.poke(address.wrapping_add(1), hi);
        }
    }

    pub(crate) fn timer_mode(&self, t: usize) -> Mode {
        let d = Self::desc(t);
        let a = self.peek(d.tccra) & 3;
        let b = self.peek(d.tccrb);
        if d.wide {
            let wgm = a | ((b >> 3) & 3) << 2;
            let (wave, top) = match wgm {
                0 => (Wave::Normal, Top::Fixed(0xFFFF)),
                1 => (Wave::Phase, Top::Fixed(0x00FF)),
                2 => (Wave::Phase, Top::Fixed(0x01FF)),
                3 => (Wave::Phase, Top::Fixed(0x03FF)),
                4 => (Wave::Ctc, Top::OcrA),
                5 => (Wave::Fast, Top::Fixed(0x00FF)),
                6 => (Wave::Fast, Top::Fixed(0x01FF)),
                7 => (Wave::Fast, Top::Fixed(0x03FF)),
                8 => (Wave::PhaseFreq, Top::Icr),
                9 => (Wave::PhaseFreq, Top::OcrA),
                10 => (Wave::Phase, Top::Icr),
                11 => (Wave::Phase, Top::OcrA),
                12 => (Wave::Ctc, Top::Icr),
                14 => (Wave::Fast, Top::Icr),
                15 => (Wave::Fast, Top::OcrA),
                // 13 is reserved; writes selecting it are refused.
                _ => (Wave::Normal, Top::Fixed(0xFFFF)),
            };
            let toggle_a = match wave {
                Wave::Fast => wgm == 14 || wgm == 15,
                Wave::Phase | Wave::PhaseFreq => wgm == 9 || wgm == 11,
                _ => false,
            };
            Mode {
                wave,
                top,
                toggle_a,
            }
        } else {
            let wgm2 = bit(b, 3);
            let (wave, top) = match (a, wgm2) {
                (0, _) => (Wave::Normal, Top::Fixed(0xFF)),
                (1, false) => (Wave::Phase, Top::Fixed(0xFF)),
                (1, true) => (Wave::Phase, Top::OcrA),
                (2, false) => (Wave::Ctc, Top::OcrA),
                (3, false) => (Wave::Fast, Top::Fixed(0xFF)),
                (3, true) => (Wave::Fast, Top::OcrA),
                // Modes 4 and 6 are reserved; writes selecting them are
                // refused.
                _ => (Wave::Normal, Top::Fixed(0xFF)),
            };
            Mode {
                wave,
                top,
                toggle_a: wgm2,
            }
        }
    }

    fn timer_max(t: usize) -> u16 {
        if Self::desc(t).wide { 0xFFFF } else { 0xFF }
    }

    fn timer_top(&self, t: usize, mode: Mode) -> u16 {
        match mode.top {
            Top::Fixed(v) => v,
            Top::OcrA => self.tget(t).ocr[0],
            Top::Icr => self.reg16(ICR1L),
        }
    }

    fn buffered(wave: Wave) -> bool {
        !matches!(wave, Wave::Normal | Wave::Ctc)
    }

    /// The compare value buffers (the OCRnx registers as the CPU sees
    /// them).
    fn ocr_buffers(&self, t: usize) -> [u16; 2] {
        let d = Self::desc(t);
        let get = |a: u16| {
            if d.wide {
                self.reg16(a)
            } else {
                u16::from(self.peek(a))
            }
        };
        [get(d.ocra), get(d.ocrb)]
    }

    fn timer_clock(&self, t: usize) -> Option<u32> {
        let d = Self::desc(t);
        if bit(self.peek(io::PRR), d.prr) {
            return None;
        }
        let cs = self.peek(d.tccrb) & 7;
        if d.ext.is_some() && cs >= 6 {
            return None;
        }
        let gtccr = self.peek(GTCCR);
        let held = bit(gtccr, 7)
            && if d.own_prescaler {
                bit(gtccr, 1)
            } else {
                bit(gtccr, 0)
            };
        if held {
            return None;
        }
        divisor(d.own_prescaler, cs)
    }

    fn prescaler_base(&self, t: usize) -> u64 {
        if Self::desc(t).own_prescaler {
            self.psc_async
        } else {
            self.psc_sync
        }
    }

    /// Timer clocks of timer `t` during the CPU cycles `from..from + n`.
    fn timer_ticks(&mut self, t: usize, from: u64, n: u64) -> u64 {
        let d = Self::desc(t);
        let cs = self.peek(d.tccrb) & 7;
        if d.ext.is_some() && cs >= 6 {
            if bit(self.peek(io::PRR), d.prr) {
                return 0;
            }
            return self.tmut(t).map_or(0, |s| std::mem::take(&mut s.edges));
        }
        let Some(div) = self.timer_clock(t) else {
            return 0;
        };
        let div = u64::from(div);
        let p = from.saturating_sub(self.prescaler_base(t));
        (p + n) / div - p / div
    }

    /// Counts an external clock edge on T0/T1 (called when the pin
    /// changes; the clock select picks which edge counts).
    pub(crate) fn timer_edge(&mut self, pin: PinId, rose: bool) {
        for t in 0..2 {
            let d = Self::desc(t);
            let cs = self.peek(d.tccrb) & 7;
            if d.ext == Some(pin)
                && ((cs == 6 && !rose) || (cs == 7 && rose))
                && let Some(s) = self.tmut(t)
            {
                s.edges = s.edges.saturating_add(1);
            }
        }
    }

    /// Input capture on ICP1 (PB0).
    pub(crate) fn timer_capture(&mut self, rose: bool) {
        let b = self.peek(TCCR1B);
        let mode = self.timer_mode(1);
        if bit(b, 6) != rose || mode.top == Top::Icr {
            return;
        }
        let tcnt = self.tget(1).tcnt;
        self.set_reg16(ICR1L, tcnt, true);
        self.set_flag(TIFR1, ICF);
    }

    fn set_flag(&mut self, tifr: u16, f: u8) {
        let old = self.peek(tifr);
        if old & (1 << f) == 0 {
            self.poke(tifr, old | 1 << f);
            self.adc_trigger_flag(tifr, f);
        }
    }

    /// Advances the three timers by the CPU cycles `from..from + n`.
    pub(crate) fn tick_timers(&mut self, from: u64, n: u64) {
        for t in 0..3 {
            let ticks = self.timer_ticks(t, from, n);
            if ticks > 0 {
                self.advance_timer(t, ticks);
            }
        }
    }

    /// Timer clocks until timer `t`'s next event (the event clock
    /// included).
    fn ticks_to_event(&self, t: usize) -> u64 {
        let s = self.tget(t);
        if s.block {
            return 1;
        }
        let mode = self.timer_mode(t);
        let top = self.timer_top(t, mode);
        let max = Self::timer_max(t);
        let c = s.tcnt;
        let candidates = [s.ocr[0], s.ocr[1], top, max];
        let dist = match mode.wave {
            Wave::Normal | Wave::Ctc | Wave::Fast => candidates
                .iter()
                .filter(|v| **v >= c)
                .map(|v| v - c)
                .min()
                .unwrap_or(0),
            Wave::Phase | Wave::PhaseFreq if s.down => candidates
                .iter()
                .take(2)
                .chain(std::iter::once(&0))
                .filter(|v| **v <= c)
                .map(|v| c - v)
                .min()
                .unwrap_or(0),
            Wave::Phase | Wave::PhaseFreq => {
                if c >= top {
                    0
                } else {
                    candidates
                        .iter()
                        .take(3)
                        .filter(|v| **v >= c)
                        .map(|v| v - c)
                        .min()
                        .unwrap_or(0)
                }
            }
        };
        u64::from(dist) + 1
    }

    /// CPU cycles until a timer could next do something (`u64::MAX` when
    /// no timer runs on the CPU clock).
    pub(crate) fn timers_next_event(&self) -> u64 {
        let mut best = u64::MAX;
        for t in 0..3 {
            let Some(div) = self.timer_clock(t) else {
                continue;
            };
            let div = u64::from(div);
            let p = self.cycles.saturating_sub(self.prescaler_base(t));
            let first = div - p % div;
            let k = self.ticks_to_event(t);
            best = best.min(first.saturating_add((k - 1).saturating_mul(div)));
        }
        best
    }

    fn advance_timer(&mut self, t: usize, mut ticks: u64) {
        while ticks > 0 {
            let k = self.ticks_to_event(t);
            let plain = (k - 1).min(ticks);
            if plain > 0 {
                let down = self.tget(t).down;
                if let Some(s) = self.tmut(t) {
                    // `plain` is below the distance to the next event, so
                    // the counter stays in range.
                    let p = plain as u16;
                    s.tcnt = if down {
                        s.tcnt.wrapping_sub(p)
                    } else {
                        s.tcnt.wrapping_add(p)
                    };
                }
                ticks -= plain;
            }
            if ticks == 0 {
                break;
            }
            self.timer_event_tick(t);
            ticks -= 1;
        }
        self.mirror_tcnt(t);
    }

    fn mirror_tcnt(&mut self, t: usize) {
        let d = Self::desc(t);
        let v = self.tget(t).tcnt;
        self.set_reg16(d.tcnt, v, d.wide);
    }

    /// One timer clock at an event value.
    fn timer_event_tick(&mut self, t: usize) {
        let d = Self::desc(t);
        let mode = self.timer_mode(t);
        let top = self.timer_top(t, mode);
        let max = Self::timer_max(t);
        let s = self.tget(t).clone();
        let old = s.tcnt;
        let (new, down) = match mode.wave {
            Wave::Normal | Wave::Ctc | Wave::Fast => {
                let n = if old == top || old >= max { 0 } else { old + 1 };
                (n, false)
            }
            Wave::Phase | Wave::PhaseFreq => {
                if s.down {
                    if old == 0 {
                        (1.min(top), false)
                    } else {
                        (old - 1, true)
                    }
                } else if old >= top {
                    if top == 0 {
                        (0, false)
                    } else {
                        (old - 1, true)
                    }
                } else {
                    (old + 1, false)
                }
            }
        };
        // Compare matches.
        for ch in 0..2 {
            if s.block || s.ocr.get(ch).copied() != Some(old) {
                continue;
            }
            self.set_flag(d.tifr, if ch == 0 { OCFA } else { OCFB });
            self.compare_output(t, ch, mode, down);
        }
        let mut bottom = false;
        let mut at_top = false;
        match mode.wave {
            Wave::Normal | Wave::Ctc => {
                if old >= max {
                    self.set_flag(d.tifr, TOV);
                }
                if old == top && mode.top == Top::Icr {
                    self.set_flag(TIFR1, ICF);
                }
            }
            Wave::Fast => {
                if old == top || old >= max {
                    self.set_flag(d.tifr, TOV);
                    bottom = true;
                    at_top = true;
                    if mode.top == Top::Icr {
                        self.set_flag(TIFR1, ICF);
                    }
                }
            }
            Wave::Phase | Wave::PhaseFreq => {
                if s.down && old == 0 {
                    self.set_flag(d.tifr, TOV);
                    bottom = true;
                }
                if !s.down && old >= top {
                    at_top = true;
                    if mode.top == Top::Icr {
                        self.set_flag(TIFR1, ICF);
                    }
                }
            }
        }
        // Fast PWM: the compare output is set (or cleared) at BOTTOM.
        if mode.wave == Wave::Fast && bottom {
            for ch in 0..2 {
                let com = self.com(t, ch);
                if com >= 2 {
                    self.set_oc(t, ch, com == 2);
                }
            }
        }
        // Double-buffered compare values.
        let update = match mode.wave {
            Wave::Fast | Wave::PhaseFreq => bottom,
            Wave::Phase => at_top,
            _ => false,
        };
        let buffers = self.ocr_buffers(t);
        if let Some(st) = self.tmut(t) {
            st.tcnt = new;
            st.down = down;
            st.block = false;
            if update {
                st.ocr = buffers;
            }
        }
    }

    fn com(&self, t: usize, ch: usize) -> u8 {
        let a = self.peek(Self::desc(t).tccra);
        (a >> if ch == 0 { 6 } else { 4 }) & 3
    }

    fn set_oc(&mut self, t: usize, ch: usize, level: bool) {
        if let Some(s) = self.tmut(t)
            && let Some(o) = s.oc.get_mut(ch)
            && *o != level
        {
            *o = level;
            self.pins_dirty = true;
        }
    }

    /// The compare output action on a match; `down` is the direction the
    /// counter moves on this clock (phase correct modes).
    fn compare_output(&mut self, t: usize, ch: usize, mode: Mode, down: bool) {
        let com = self.com(t, ch);
        let old = self.tget(t).oc.get(ch).copied().unwrap_or(false);
        let level = match (mode.wave, com) {
            (_, 0) => return,
            (Wave::Normal | Wave::Ctc, 1) => !old,
            (Wave::Normal | Wave::Ctc, 2) => false,
            (Wave::Normal | Wave::Ctc, _) => true,
            (_, 1) if ch == 0 && mode.toggle_a => !old,
            (_, 1) => return,
            (Wave::Fast, 2) => false,
            (Wave::Fast, _) => true,
            (_, 2) => down,
            (_, _) => !down,
        };
        self.set_oc(t, ch, level);
    }

    /// Whether an OCnx pin is taken over by the timer, and its level.
    pub(crate) fn timer_pin(&self, pin: PinId) -> Option<bool> {
        for (t, d) in TIMERS.iter().enumerate() {
            for (ch, p) in d.oc.iter().enumerate() {
                if *p != pin {
                    continue;
                }
                let com = self.com(t, ch);
                let mode = self.timer_mode(t);
                let connected = match (mode.wave, com) {
                    (_, 0) => false,
                    (Wave::Normal | Wave::Ctc, _) => true,
                    (_, 1) => ch == 0 && mode.toggle_a,
                    _ => true,
                };
                if connected {
                    return Some(self.tget(t).oc.get(ch).copied().unwrap_or(false));
                }
            }
        }
        None
    }

    // --- register access ---------------------------------------------

    /// Which timer register an address is: (timer, register).
    pub(crate) fn timer_reg(address: u16) -> Option<(usize, TReg)> {
        TIMERS.iter().enumerate().find_map(|(t, d)| {
            let r = if address == d.tccra {
                TReg::A
            } else if address == d.tccrb {
                TReg::B
            } else if address == d.tcnt || (d.wide && address == d.tcnt + 1) {
                TReg::Tcnt
            } else if address == d.ocra || (d.wide && address == d.ocra + 1) {
                TReg::Ocr(0)
            } else if address == d.ocrb || (d.wide && address == d.ocrb + 1) {
                TReg::Ocr(1)
            } else if d.icr.is_some_and(|i| address == i || address == i + 1) {
                TReg::Icr
            } else if address == d.tifr {
                TReg::Tifr
            } else if address == d.timsk {
                TReg::Timsk
            } else if address == TCCR1C && t == 1 {
                TReg::C
            } else {
                return None;
            };
            Some((t, r))
        })
    }

    /// Reads a 16-bit timer register through TEMP: the low byte latches
    /// the high byte.
    pub(crate) fn timer_read(&mut self, address: u16) -> u8 {
        let wide_reg = (TCNT1L..=OCR1BL + 1).contains(&address);
        if !wide_reg {
            return self.peek(address);
        }
        if (address - TCNT1L).is_multiple_of(2) {
            self.temp = self.peek(address + 1);
            self.peek(address)
        } else {
            self.temp
        }
    }

    pub(crate) fn timer_write(&mut self, t: usize, r: TReg, address: u16, v: u8) -> Result<()> {
        let d = Self::desc(t);
        match r {
            TReg::A | TReg::B => {
                let mut a = self.peek(d.tccra);
                let mut b = self.peek(d.tccrb);
                if r == TReg::A {
                    a = v;
                } else {
                    // FOCnA/FOCnB are strobes; they read as zero.
                    b = v & if d.wide { 0xDF } else { 0x0F };
                }
                let wgm = if d.wide {
                    (a & 3) | ((b >> 3) & 3) << 2
                } else {
                    (a & 3) | ((b >> 3) & 1) << 2
                };
                // A reserved mode is refused once the timer has a clock
                // (programs may pass through one while setting the two
                // registers).
                if ((d.wide && wgm == 13) || (!d.wide && (wgm == 4 || wgm == 6))) && b & 7 != 0 {
                    return Err(VsmError::Unsupported(format!(
                        "{}: waveform generation mode {wgm} is reserved in the datasheet (at program address 0x{:04x})",
                        d.name,
                        self.pc_bytes()
                    )));
                }
                let was = self.timer_mode(t);
                self.poke(d.tccra, a);
                self.poke(d.tccrb, b);
                let now = self.timer_mode(t);
                if Self::buffered(was.wave) != Self::buffered(now.wave) || !Self::buffered(now.wave)
                {
                    let buffers = self.ocr_buffers(t);
                    if let Some(s) = self.tmut(t) {
                        s.ocr = buffers;
                    }
                }
                if !matches!(now.wave, Wave::Phase | Wave::PhaseFreq)
                    && let Some(s) = self.tmut(t)
                {
                    s.down = false;
                }
                if r == TReg::B && !d.wide {
                    self.force_compare(t, v >> 6, now);
                }
                self.pins_dirty = true;
            }
            TReg::C => {
                self.force_compare(t, v >> 6, self.timer_mode(t));
            }
            TReg::Tcnt => {
                let Some(full) = self.wide_write(d.wide, address, d.tcnt, v) else {
                    return Ok(());
                };
                if let Some(s) = self.tmut(t) {
                    s.tcnt = full;
                    s.block = true;
                }
                self.mirror_tcnt(t);
            }
            TReg::Ocr(ch) => {
                let base = if ch == 0 { d.ocra } else { d.ocrb };
                let Some(full) = self.wide_write(d.wide, address, base, v) else {
                    return Ok(());
                };
                self.set_reg16(base, full, d.wide);
                if !Self::buffered(self.timer_mode(t).wave)
                    && let Some(s) = self.tmut(t)
                    && let Some(o) = s.ocr.get_mut(ch)
                {
                    *o = full;
                }
            }
            TReg::Icr => {
                if let Some(full) = self.wide_write(true, address, ICR1L, v) {
                    self.set_reg16(ICR1L, full, true);
                }
            }
            TReg::Tifr => {
                // Flags are cleared by writing ones.
                let f = self.peek(address) & !v;
                self.poke(address, f);
            }
            TReg::Timsk => {
                let mask = if d.wide { 0x27 } else { 0x07 };
                self.poke(address, v & mask);
            }
        }
        Ok(())
    }

    /// A 16-bit write through TEMP: the high byte waits in TEMP and the
    /// low byte writes both. Returns the full value when the write
    /// completes.
    fn wide_write(&mut self, wide: bool, address: u16, base: u16, v: u8) -> Option<u16> {
        if !wide {
            return Some(u16::from(v));
        }
        if address == base + 1 {
            self.temp = v;
            None
        } else {
            Some(u16::from_le_bytes([v, self.temp]))
        }
    }

    /// FOCnA / FOCnB: a compare match on the output without a flag (non-PWM
    /// modes only).
    fn force_compare(&mut self, t: usize, strobes: u8, mode: Mode) {
        if Self::buffered(mode.wave) {
            return;
        }
        for ch in 0..2 {
            // Bit 1 of `strobes` is FOCnA, bit 0 FOCnB.
            if strobes & (2 >> ch) != 0 {
                self.compare_output(t, ch, mode, false);
            }
        }
    }

    /// GTCCR: prescaler resets and the synchronisation mode.
    pub(crate) fn gtccr_write(&mut self, v: u8) {
        let v = v & 0x83;
        if bit(v, 0) {
            self.psc_sync = self.cycles;
        }
        if bit(v, 1) {
            self.psc_async = self.cycles;
        }
        // Without TSM the reset bits clear at once.
        let keep = if bit(v, 7) { v } else { 0 };
        self.poke(GTCCR, keep);
    }

    /// ASSR: Timer2's asynchronous clock is not modelled (on the Uno the
    /// TOSC pins carry the 16 MHz crystal).
    pub(crate) fn assr_write(&mut self, v: u8) -> Result<()> {
        if v & 0x60 != 0 {
            return Err(VsmError::Unsupported(format!(
                "ASSR = 0x{v:02x}: Timer2's asynchronous (32 kHz crystal) clock is not modelled; on the Arduino Uno the TOSC pins carry the main crystal (at program address 0x{:04x})",
                self.pc_bytes()
            )));
        }
        Ok(())
    }

    /// What each timer is doing.
    pub fn timer_info(&self) -> Vec<TimerInfo> {
        (0..3)
            .map(|t| {
                let d = Self::desc(t);
                let mode = self.timer_mode(t);
                let cs = self.peek(d.tccrb) & 7;
                TimerInfo {
                    name: d.name,
                    wave: mode.wave,
                    divisor: self.timer_clock(t).unwrap_or(0),
                    external: d.ext.is_some() && cs >= 6,
                    tcnt: self.tget(t).tcnt,
                    top: self.timer_top(t, mode),
                }
            })
            .collect()
    }

    /// The waves on output compare pins, computed from the timer set-up.
    pub fn pwm_outputs(&self) -> Vec<PwmInfo> {
        let mut out = Vec::new();
        for (t, d) in TIMERS.iter().enumerate() {
            let Some(div) = self.timer_clock(t) else {
                continue;
            };
            let mode = self.timer_mode(t);
            let top = f64::from(self.timer_top(t, mode));
            let clk = self.clock_hz as f64 / f64::from(div);
            for (ch, pin) in d.oc.iter().enumerate() {
                if self.timer_pin(*pin).is_none() {
                    continue;
                }
                let com = self.com(t, ch);
                let ocr = f64::from(self.tget(t).ocr.get(ch).copied().unwrap_or(0));
                let max = f64::from(Self::timer_max(t));
                let (hz, duty) = match (mode.wave, com) {
                    (Wave::Normal, 1) => (clk / (2.0 * (max + 1.0)), 0.5),
                    (Wave::Ctc, 1) => (clk / (2.0 * (top + 1.0)), 0.5),
                    (Wave::Normal | Wave::Ctc, _) => continue,
                    (Wave::Fast, 1) => (clk / (2.0 * (top + 1.0)), 0.5),
                    (Wave::Fast, c) => {
                        let high = ((ocr + 1.0) / (top + 1.0)).min(1.0);
                        (clk / (top + 1.0), if c == 2 { high } else { 1.0 - high })
                    }
                    (_, 1) => (clk / (4.0 * top.max(1.0)), 0.5),
                    (_, c) => {
                        let high = (ocr / top.max(1.0)).min(1.0);
                        (
                            clk / (2.0 * top.max(1.0)),
                            if c == 2 { high } else { 1.0 - high },
                        )
                    }
                };
                if hz.is_finite() {
                    out.push(PwmInfo {
                        pin: *pin,
                        hz,
                        duty,
                    });
                }
            }
        }
        out
    }
}

/// A timer register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TReg {
    A,
    B,
    C,
    Tcnt,
    Ocr(usize),
    Icr,
    Tifr,
    Timsk,
}
