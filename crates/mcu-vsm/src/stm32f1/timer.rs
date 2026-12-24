//! TIM1 to TIM4 of the STM32F103, from the public Reference Manual (ST
//! RM0008, "Advanced-control timers" and "General-purpose timers").
//!
//! Modelled: the 16-bit counter with its prescaler, up, down and
//! center-aligned; the buffered registers and the update event; output
//! compare and PWM on four channels; input capture with filter, prescaler
//! and the crossed pairs (PWM input); one-pulse mode; the slave modes
//! (reset, gated, trigger, external clock, encoder) and the trigger output
//! that links timers and starts conversions; and TIM1's repetition counter,
//! complementary outputs with dead time, main output enable and break.
//!
//! Not modelled, and told when used: DMA requests and bursts, clearing an
//! output from ETR (OCxCE), captures of the internal trigger (CCxS = 3),
//! preloaded channel settings (CCPC) and the register lock.
//!
//! A timer is brought up to date when something happens: at its next event
//! ([`Timer::next_event`]) or when the program touches it. Times are
//! processor cycles; the timer's own clock is one of `divisor` cycles.
//! Synchronising an input or a trigger takes the chip two or three timer
//! clocks, which are left out.

use super::Access;
use crate::cortex_m::Trap;

/// Output lines of a timer: channels 1 to 4, then 1N to 3N.
pub const LINES: usize = 7;
/// Inputs: channels 1 to 4, ETR, BKIN.
pub const INPUTS: usize = 6;
const ETR: usize = 4;
const BKIN: usize = 5;

/// CR1 bits.
const CEN: u32 = 1;
const UDIS: u32 = 1 << 1;
const URS: u32 = 1 << 2;
const OPM: u32 = 1 << 3;
const DIR: u32 = 1 << 4;
const ARPE: u32 = 1 << 7;

/// SR bits; DIER has the same places for the interrupts.
const UIF: u32 = 1;
const COMIF: u32 = 1 << 5;
const TIF: u32 = 1 << 6;
const BIF: u32 = 1 << 7;
const CC_FLAGS: u32 = 0x1E;

/// BDTR bits.
const OSSI: u32 = 1 << 10;
const OSSR: u32 = 1 << 11;
const BKE: u32 = 1 << 12;
const BKP: u32 = 1 << 13;
const AOE: u32 = 1 << 14;
const MOE: u32 = 1 << 15;

fn unsupported<T>(what: String) -> Access<T> {
    Err(Trap::Unsupported(what))
}

/// An input behind its digital filter.
#[derive(Debug, Clone, Copy, Default)]
struct Input {
    /// The level at the pin, and behind the filter.
    raw: bool,
    out: bool,
    /// The cycle the filter lets the new level through (0: nothing waits).
    settles: u64,
}

/// What a timer did that concerns the rest of the chip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fired {
    /// Edges of the trigger output TRGO.
    pub trgo_rise: bool,
    pub trgo_fall: bool,
    /// Rising edges of the outputs of channels 1 to 4 (bits 0 to 3).
    pub rises: u8,
    /// Output lines that changed (bit k = line k).
    pub outputs: u8,
}

/// How a timer counts, for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    Up,
    Down,
    /// Up and down in turn (center-aligned).
    Center,
    /// By an encoder on channels 1 and 2.
    Encoder,
    /// Edges of an input or of another timer.
    External,
}

/// The state of a timer, for display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Info {
    pub enabled: bool,
    pub count: Count,
    /// Clocks for each count.
    pub prescaler: u32,
    pub counter: u16,
    pub top: u16,
}

/// A wave on an output line, for display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave {
    pub line: usize,
    /// Timer clocks for each period.
    pub period: u64,
    /// The part of the period the line is high.
    pub duty: f64,
}

#[derive(Debug, Clone)]
pub struct Timer {
    /// 0 for TIM1 to 3 for TIM4.
    id: u8,
    /// Processor cycles for each timer clock.
    divisor: u64,
    cr1: u32,
    cr2: u32,
    smcr: u32,
    dier: u32,
    sr: u32,
    ccmr: [u32; 2],
    ccer: u32,
    bdtr: u32,
    psc: u16,
    arr: u16,
    rcr: u8,
    ccr: [u16; 4],
    /// The values in use, behind the preload registers.
    psc_live: u16,
    arr_live: u16,
    ccr_live: [u16; 4],
    /// Overflows left before the next update event.
    repeat: u8,
    cnt: u16,
    down: bool,
    /// Clocks the prescaler has counted.
    presc: u16,
    /// The timer clock (cycle / divisor) counted up to.
    tick: u64,
    /// OCxREF, now and when the outputs were last worked out.
    refs: [bool; 4],
    driven: [bool; 4],
    /// The cycle the dead time of a channel ends (0: none runs).
    dead: [u64; 3],
    /// What the output lines drive.
    lines: [Option<bool>; LINES],
    /// Levels at the pins, and the inputs TI1..TI4, ETR and BKIN.
    levels: [bool; INPUTS],
    inputs: [Input; INPUTS],
    /// Edges the capture prescalers and the ETR prescaler have counted.
    edges: [u8; 5],
    /// The level of the trigger input, for the gated mode.
    trigger: bool,
    /// The trigger outputs of the other timers.
    links: [bool; 4],
    /// The level of TRGO in the modes that put a signal on it.
    trgo: bool,
    fired: Fired,
}

fn get<T: Copy + Default>(a: &[T], k: usize) -> T {
    a.get(k).copied().unwrap_or_default()
}

fn put<T>(a: &mut [T], k: usize, v: T) {
    if let Some(x) = a.get_mut(k) {
        *x = v;
    }
}

/// The timer (0 = TIM1) behind the internal trigger `itr` of timer `id`.
/// The others are timers this chip does not have.
fn master(id: u8, itr: u32) -> Option<u8> {
    match (id, itr) {
        (0, 1) => Some(1),
        (0, 2) => Some(2),
        (0, 3) => Some(3),
        (1, 0) => Some(0),
        (1, 2) => Some(2),
        (1, 3) => Some(3),
        (2, 0) => Some(0),
        (2, 1) => Some(1),
        (2, 3) => Some(3),
        (3, 0) => Some(0),
        (3, 1) => Some(1),
        (3, 2) => Some(2),
        _ => None,
    }
}

/// Timer clocks a level must last to pass a filter setting, when the
/// sampling clock is the timer clock divided by `dts`.
fn filter_clocks(setting: u32, dts: u64) -> u64 {
    match setting & 15 {
        0 => 0,
        1 => 2,
        2 => 4,
        3 => 8,
        4 => 2 * 6 * dts,
        5 => 2 * 8 * dts,
        6 => 4 * 6 * dts,
        7 => 4 * 8 * dts,
        8 => 8 * 6 * dts,
        9 => 8 * 8 * dts,
        10 => 16 * 5 * dts,
        11 => 16 * 6 * dts,
        12 => 16 * 8 * dts,
        13 => 32 * 5 * dts,
        14 => 32 * 6 * dts,
        _ => 32 * 8 * dts,
    }
}

impl Timer {
    /// TIM`id + 1` after a reset at cycle `now`.
    pub fn new(id: u8, divisor: u64, now: u64) -> Self {
        let divisor = divisor.max(1);
        Self {
            id,
            divisor,
            cr1: 0,
            cr2: 0,
            smcr: 0,
            dier: 0,
            sr: 0,
            ccmr: [0; 2],
            ccer: 0,
            bdtr: 0,
            psc: 0,
            arr: 0xFFFF,
            rcr: 0,
            ccr: [0; 4],
            psc_live: 0,
            arr_live: 0xFFFF,
            ccr_live: [0; 4],
            repeat: 0,
            cnt: 0,
            down: false,
            presc: 0,
            tick: now / divisor,
            refs: [false; 4],
            driven: [false; 4],
            dead: [0; 3],
            lines: [None; LINES],
            levels: [false; INPUTS],
            inputs: [Input::default(); INPUTS],
            edges: [0; 5],
            trigger: false,
            links: [false; 4],
            trgo: false,
            fired: Fired::default(),
        }
    }

    fn advanced(&self) -> bool {
        self.id == 0
    }

    // --- settings --------------------------------------------------------

    /// CCxS: 0 for an output, else the input it captures.
    fn selection(&self, ch: usize) -> u32 {
        get(&self.ccmr, ch / 2) >> (8 * (ch % 2)) & 3
    }

    /// OCxM, for an output.
    fn mode(&self, ch: usize) -> u32 {
        get(&self.ccmr, ch / 2) >> (8 * (ch % 2) + 4) & 7
    }

    /// OCxPE.
    fn preloads(&self, ch: usize) -> bool {
        get(&self.ccmr, ch / 2) >> (8 * (ch % 2) + 3) & 1 != 0
    }

    /// CCxE and CCxP, or CCxNE and CCxNP.
    fn enable(&self, ch: usize, complementary: bool) -> (bool, bool) {
        let at = 4 * ch + if complementary { 2 } else { 0 };
        (self.ccer >> at & 1 != 0, self.ccer >> (at + 1) & 1 != 0)
    }

    fn centered(&self) -> bool {
        self.cr1 >> 5 & 3 != 0
    }

    fn slave_mode(&self) -> u32 {
        self.smcr & 7
    }

    fn encoder(&self) -> bool {
        matches!(self.slave_mode(), 1..=3)
    }

    /// Whether edges clock the counter instead of the timer clock.
    fn external(&self) -> bool {
        self.smcr >> 14 & 1 != 0 || self.encoder() || self.slave_mode() == 7
    }

    fn trigger_source(&self) -> u32 {
        self.smcr >> 4 & 7
    }

    /// Timer clocks for each clock of the filters and the dead time.
    fn dts(&self) -> u64 {
        match self.cr1 >> 8 & 3 {
            0 => 1,
            1 => 2,
            _ => 4,
        }
    }

    /// Whether the counter follows the timer clock now.
    fn runs(&self) -> bool {
        self.cr1 & CEN != 0
            && self.arr_live != 0
            && !self.external()
            && (self.slave_mode() != 5 || self.trigger)
    }

    /// The dead time in timer clocks.
    fn dead_time(&self) -> u64 {
        let g = u64::from(self.bdtr & 0xFF);
        let n = match g >> 5 {
            0..=3 => g,
            4 | 5 => (64 + (g & 63)) * 2,
            6 => (32 + (g & 31)) * 8,
            _ => (32 + (g & 31)) * 16,
        };
        n * self.dts()
    }

    // --- time ------------------------------------------------------------

    /// Counts up to cycle `now`. The caller does not go past
    /// [`Self::next_event`] without stopping there.
    pub fn sync(&mut self, now: u64) {
        let t = now / self.divisor;
        if self.runs() {
            let n = t.saturating_sub(self.tick);
            self.tick = self.tick.max(t);
            if n > 0 {
                self.clocks(n, now);
            }
        } else {
            self.tick = t;
        }
        for k in 0..INPUTS {
            let i = get(&self.inputs, k);
            if i.settles != 0 && i.settles <= now {
                let level = i.raw;
                put(
                    &mut self.inputs,
                    k,
                    Input {
                        raw: level,
                        out: level,
                        settles: 0,
                    },
                );
                self.edge(k, level, now);
            }
        }
        let ended = |d: &u64| *d != 0 && *d <= now;
        if self.dead.iter().any(ended) {
            for d in self.dead.iter_mut().filter(|d| ended(d)) {
                *d = 0;
            }
            self.settle(now);
        }
    }

    /// The cycle something happens at next, if nothing else changes.
    pub fn next_event(&self) -> u64 {
        let mut at = u64::MAX;
        if self.runs() {
            let step = u64::from(self.psc_live) + 1;
            let first = step - u64::from(self.presc).min(step - 1);
            let clocks = first + (self.steps_to_event() - 1) * step;
            at = self
                .tick
                .saturating_add(clocks)
                .saturating_mul(self.divisor);
        }
        let waits = self
            .dead
            .iter()
            .chain(self.inputs.iter().map(|i| &i.settles));
        waits.filter(|w| **w != 0).fold(at, |a, w| a.min(*w))
    }

    /// Moves everything `cycles` later: its clock was off.
    pub fn shift(&mut self, cycles: u64, now: u64) {
        self.tick = now / self.divisor;
        for w in self
            .dead
            .iter_mut()
            .chain(self.inputs.iter_mut().map(|i| &mut i.settles))
        {
            if *w != 0 {
                *w = w.saturating_add(cycles);
            }
        }
    }

    /// Takes a new clock divisor at cycle `now`, after a [`Self::sync`].
    pub fn set_divisor(&mut self, divisor: u64, now: u64) {
        if divisor != self.divisor {
            self.divisor = divisor.max(1);
            self.tick = now / self.divisor;
        }
    }

    /// What concerns others since the last call.
    pub fn take_fired(&mut self) -> Fired {
        std::mem::take(&mut self.fired)
    }

    /// Counts until the counter reaches a compare value or wraps.
    fn steps_to_event(&self) -> u64 {
        let (c, top) = (self.cnt, self.arr_live);
        let mut best = u64::from(match (self.centered(), self.down) {
            (false, false) if c <= top => u32::from(top - c) + 1,
            (false, false) => 0x1_0000 - u32::from(c),
            (false, true) => u32::from(c) + 1,
            (true, false) if c < top => u32::from(top - c),
            (true, true) if c > 0 => u32::from(c),
            (true, _) => 1,
        });
        for (ch, target) in self.ccr_live.iter().enumerate() {
            if self.selection(ch) == 0 {
                let far = if self.down {
                    c.checked_sub(*target)
                } else {
                    target.checked_sub(c)
                };
                if let Some(d) = far.filter(|d| *d > 0) {
                    best = best.min(u64::from(d));
                }
            }
        }
        best
    }

    /// `n` clocks at the prescaler.
    fn clocks(&mut self, mut n: u64, now: u64) {
        // An event may stop the counter (one-pulse mode).
        while n > 0 && self.cr1 & CEN != 0 && self.arr_live != 0 {
            let step = u64::from(self.psc_live) + 1;
            let first = step - u64::from(self.presc).min(step - 1);
            let event = self.steps_to_event();
            let need = first + (event - 1) * step;
            if n < need {
                let counted = u64::from(self.presc) + n;
                self.presc = (counted % step) as u16;
                self.move_by((counted / step) as u16);
                return;
            }
            n -= need;
            self.presc = 0;
            self.move_by((event - 1) as u16);
            self.count(now);
        }
    }

    /// Counts that meet nothing on the way.
    fn move_by(&mut self, n: u16) {
        self.cnt = if self.down {
            self.cnt.wrapping_sub(n)
        } else {
            self.cnt.wrapping_add(n)
        };
    }

    /// One count, with all it causes.
    fn count(&mut self, now: u64) {
        let (c, top) = (self.cnt, self.arr_live);
        let wrapped = if self.centered() && !self.encoder() {
            if self.down {
                self.cnt = c.saturating_sub(1);
                self.down = self.cnt != 0;
                self.cnt == 0
            } else {
                if c < top {
                    self.cnt = c + 1;
                }
                self.down = self.cnt >= top;
                self.cnt == top
            }
        } else if self.down {
            self.cnt = if c == 0 { top } else { c - 1 };
            c == 0
        } else {
            self.cnt = if c == top { 0 } else { c.wrapping_add(1) };
            c == top
        };
        // A compare value the counter never reaches is met at the end.
        let mut met = [false; 4];
        if wrapped {
            for (m, v) in met.iter_mut().zip(self.ccr_live) {
                *m = v > top;
            }
            if self.repeat > 0 {
                self.repeat -= 1;
            } else {
                self.update(true);
            }
        }
        self.compare(met);
        self.settle(now);
    }

    /// The compare units look at a new count. `met`: channels whose match
    /// is due anyway.
    fn compare(&mut self, met: [bool; 4]) {
        for (ch, met) in met.into_iter().enumerate() {
            if self.selection(ch) != 0 || !(met || self.cnt == get(&self.ccr_live, ch)) {
                continue;
            }
            let flag = match self.cr1 >> 5 & 3 {
                1 => self.down,
                2 => !self.down,
                _ => true,
            };
            if flag {
                self.channel_event(ch);
            }
            let level = get(&self.refs, ch);
            let level = match self.mode(ch) {
                1 => true,
                2 => false,
                3 => !level,
                _ => level,
            };
            put(&mut self.refs, ch, level);
        }
    }

    /// CCxIF of a channel, and the compare pulse on TRGO.
    fn channel_event(&mut self, ch: usize) {
        self.sr |= 2 << ch;
        if ch == 0 && self.master_mode() == 3 {
            self.pulse();
        }
    }

    /// An update event. `wrapped`: from the counter, not from software or
    /// the slave controller.
    fn update(&mut self, wrapped: bool) {
        if self.cr1 & UDIS != 0 {
            return;
        }
        self.psc_live = self.psc;
        self.arr_live = self.arr;
        self.ccr_live = std::array::from_fn(|ch| {
            get(
                if self.selection(ch) == 0 {
                    &self.ccr
                } else {
                    &self.ccr_live
                },
                ch,
            )
        });
        self.repeat = self.rcr;
        if wrapped || self.cr1 & URS == 0 {
            self.sr |= UIF;
        }
        if self.cr1 & OPM != 0 {
            self.cr1 &= !CEN;
        }
        if self.bdtr & AOE != 0 && !self.broken() {
            self.bdtr |= MOE;
        }
        if self.master_mode() == 2 {
            self.pulse();
        }
    }

    /// The counter and the prescaler start again (UG, or a trigger in reset
    /// mode).
    fn restart(&mut self, now: u64) {
        self.update(false);
        self.presc = 0;
        if self.centered() {
            self.down = false;
        }
        self.cnt = if self.down { self.arr_live } else { 0 };
        if self.master_mode() == 0 {
            self.pulse();
        }
        self.compare([false; 4]);
        self.settle(now);
    }

    // --- outputs -----------------------------------------------------------

    /// OCxREF of a PWM or forced channel; `None` when it only changes at a
    /// match.
    fn reference(&self, ch: usize) -> Option<bool> {
        if self.selection(ch) != 0 {
            return None;
        }
        let v = get(&self.ccr_live, ch);
        let active = if self.down {
            self.cnt <= v
        } else {
            self.cnt < v
        };
        match self.mode(ch) {
            4 => Some(false),
            5 => Some(true),
            6 => Some(active),
            7 => Some(!active),
            _ => None,
        }
    }

    /// Works out the outputs again and notes what changed.
    fn settle(&mut self, now: u64) {
        for ch in 0..4 {
            let old = get(&self.refs, ch);
            let new = self.reference(ch).unwrap_or(old);
            put(&mut self.refs, ch, new);
        }
        self.drive(now);
        let trgo = match self.master_mode() {
            1 => self.cr1 & CEN != 0,
            m @ 4..=7 => get(&self.refs, m as usize - 4),
            _ => false,
        };
        if trgo != self.trgo {
            self.trgo = trgo;
            self.fired.trgo_rise |= trgo;
            self.fired.trgo_fall |= !trgo;
        }
    }

    /// Works out what the output lines drive.
    fn drive(&mut self, now: u64) {
        // The side of a pair that turns on waits for the dead time, counted
        // from the edge of the reference; until then both sides are off.
        let wait = self.dead_time() * self.divisor;
        for ch in 0..3 {
            let pair = self.advanced() && self.enable(ch, false).0 && self.enable(ch, true).0;
            if !pair || wait == 0 {
                put(&mut self.dead, ch, 0);
            } else if get(&self.refs, ch) != get(&self.driven, ch) {
                put(&mut self.dead, ch, now.saturating_add(wait));
            }
        }
        self.driven = self.refs;
        let lines = std::array::from_fn(|k| self.level(k));
        for (k, (old, new)) in self.lines.iter().zip(&lines).enumerate() {
            if old != new {
                self.fired.outputs |= 1 << k;
                if k < 4 && *new == Some(true) {
                    self.fired.rises |= 1 << k;
                }
            }
        }
        self.lines = lines;
    }

    /// What a line drives: `None` when the timer leaves it alone. The rules
    /// for TIM1 are the manual's table "Output control bits for
    /// complementary OCx and OCxN channels with break feature".
    fn level(&self, line: usize) -> Option<bool> {
        let complementary = line >= 4;
        let ch = if complementary { line - 4 } else { line };
        if self.selection(ch) != 0 || (complementary && !self.advanced()) {
            return None;
        }
        let on = get(&self.refs, ch);
        let (enabled, inverted) = self.enable(ch, complementary);
        if !self.advanced() {
            return enabled.then_some(on != inverted);
        }
        let other = ch < 3 && self.enable(ch, !complementary).0;
        if self.bdtr & MOE == 0 {
            // The idle levels OISx and OISxN.
            let at = 8 + 2 * ch + usize::from(complementary);
            return (self.bdtr & OSSI != 0 && (enabled || other))
                .then_some(self.cr2 >> at & 1 != 0);
        }
        match (enabled, other) {
            (false, false) => None,
            (false, true) => (self.bdtr & OSSR != 0).then_some(inverted),
            // Alone, the complementary line follows the reference as it is.
            (true, false) => Some(on != inverted),
            (true, true) => {
                let quiet = get(&self.dead, ch) != 0;
                Some(((on != complementary) && !quiet) != inverted)
            }
        }
    }

    /// What an output line drives now.
    pub fn output(&self, line: usize) -> Option<bool> {
        get(&self.lines, line)
    }

    /// Whether the break input is active.
    fn broken(&self) -> bool {
        self.bdtr & BKE != 0 && get(&self.levels, BKIN) == (self.bdtr & BKP != 0)
    }

    /// Turns the outputs off while the break input is active.
    fn check_break(&mut self, now: u64) {
        if self.broken() {
            self.sr |= BIF;
            self.bdtr &= !MOE;
        }
        self.settle(now);
    }

    // --- inputs ------------------------------------------------------------

    /// Whether anything looks at the inputs.
    pub fn listens(&self) -> bool {
        let captures = (0..4).any(|ch| self.selection(ch) != 0 && self.enable(ch, false).0);
        captures
            || self.encoder()
            || self.smcr >> 14 & 1 != 0
            || (self.slave_mode() != 0 && self.trigger_source() >= 4)
            || self.bdtr & BKE != 0
    }

    /// Takes the levels at the pins at cycle `now`. `quiet`: without
    /// looking for edges, before a setting that makes the timer listen.
    pub fn look(&mut self, levels: [bool; INPUTS], quiet: bool, now: u64) {
        self.levels = levels;
        let [a, b, c, ..] = levels;
        for (k, level) in levels.into_iter().enumerate() {
            // TI1S: channels 1 to 3 together on TI1.
            let level = if k == 0 && self.cr2 >> 7 & 1 != 0 {
                a ^ b ^ c
            } else {
                level
            };
            let i = get(&self.inputs, k);
            if quiet {
                let at_rest = Input {
                    raw: level,
                    out: level,
                    settles: 0,
                };
                put(&mut self.inputs, k, at_rest);
                continue;
            }
            if i.raw == level {
                continue;
            }
            let wait = match k {
                ETR => filter_clocks(self.smcr >> 8, self.dts()),
                BKIN => 0,
                _ if self.selection(k) != 0 => {
                    let field = get(&self.ccmr, k / 2) >> (8 * (k % 2) + 4);
                    filter_clocks(field, self.dts())
                }
                _ => 0,
            } * self.divisor;
            let next = Input {
                raw: level,
                out: if wait == 0 { level } else { i.out },
                settles: if wait == 0 || i.out == level {
                    0
                } else {
                    now.saturating_add(wait)
                },
            };
            put(&mut self.inputs, k, next);
            if wait == 0 {
                self.edge(k, level, now);
            }
        }
        if quiet {
            self.trigger = self.trigger_level();
        }
    }

    /// The level of TI1FP1, TI2FP2 or ETRF as the trigger input.
    fn trigger_level(&self) -> bool {
        match self.trigger_source() {
            5 => get(&self.inputs, 0).out != self.enable(0, false).1,
            6 => get(&self.inputs, 1).out != self.enable(1, false).1,
            7 => get(&self.inputs, ETR).out != (self.smcr >> 15 & 1 != 0),
            // TI1F_ED only gives pulses.
            4 => false,
            itr => master(self.id, itr).is_some_and(|m| get(&self.links, usize::from(m))),
        }
    }

    /// Input `k` changed behind its filter.
    fn edge(&mut self, k: usize, level: bool, now: u64) {
        match k {
            BKIN => return self.check_break(now),
            ETR => {
                let rise = level != (self.smcr >> 15 & 1 != 0);
                if !rise {
                    if self.trigger_source() == 7 {
                        self.trigger_edge(false, now);
                    }
                    return;
                }
                // The ETR prescaler lets every 1st, 2nd, 4th or 8th through.
                let n = get(&self.edges, ETR) + 1;
                let every = 1 << (self.smcr >> 12 & 3);
                put(&mut self.edges, ETR, if n >= every { 0 } else { n });
                if n >= every {
                    if self.smcr >> 14 & 1 != 0 {
                        self.clocks(1, now);
                    }
                    if self.trigger_source() == 7 {
                        self.trigger_edge(true, now);
                    }
                }
                return;
            }
            _ => {}
        }
        // Captures: directly, or crossed over to the other of the pair.
        for (ch, selection) in [(k, 1), (k ^ 1, 2)] {
            let (enabled, falling) = self.enable(ch, false);
            if enabled && self.selection(ch) == selection && level != falling {
                let n = get(&self.edges, ch) + 1;
                let every = 1 << (get(&self.ccmr, ch / 2) >> (8 * (ch % 2) + 2) & 3);
                put(&mut self.edges, ch, if n >= every { 0 } else { n });
                if n >= every {
                    self.capture(ch);
                }
            }
        }
        if self.encoder() {
            self.encoder_edge(k, now);
        } else {
            match (self.trigger_source(), k) {
                // TI1F_ED: a pulse at each edge.
                (4, 0) => {
                    self.trigger_edge(true, now);
                    self.trigger_edge(false, now);
                }
                (5, 0) | (6, 1) => {
                    let up = level != self.enable(k, false).1;
                    self.trigger_edge(up, now);
                }
                _ => {}
            }
        }
        self.settle(now);
    }

    fn capture(&mut self, ch: usize) {
        put(&mut self.ccr, ch, self.cnt);
        put(&mut self.ccr_live, ch, self.cnt);
        if self.sr >> (ch + 1) & 1 != 0 {
            self.sr |= 0x200 << ch;
        }
        self.channel_event(ch);
    }

    /// Counting on an encoder: up when channel 1 leads channel 2.
    fn encoder_edge(&mut self, k: usize, now: u64) {
        let counts = matches!((self.slave_mode(), k), (1, 1) | (2, 0) | (3, 0 | 1));
        if !counts || self.cr1 & CEN == 0 {
            return;
        }
        let at = |t: &Self, k: usize| get(&t.inputs, k).out != t.enable(k, false).1;
        let same = at(self, 0) == at(self, 1);
        self.down = if k == 0 { same } else { !same };
        self.clocks(1, now);
    }

    /// An edge of the trigger input, for the slave mode.
    fn trigger_edge(&mut self, rise: bool, now: u64) {
        let was = std::mem::replace(&mut self.trigger, rise);
        match self.slave_mode() {
            4 if rise => {
                self.sr |= TIF;
                self.restart(now);
            }
            5 if was != rise => {
                self.sr |= TIF;
                self.tick = now / self.divisor;
            }
            6 if rise => {
                self.sr |= TIF;
                if self.cr1 & CEN == 0 {
                    self.cr1 |= CEN;
                    self.tick = now / self.divisor;
                }
            }
            7 if rise => {
                self.sr |= TIF;
                self.clocks(1, now);
            }
            _ => {}
        }
        self.settle(now);
    }

    /// The trigger output of timer `from` moved.
    pub fn linked(&mut self, from: u8, fired: Fired, level: bool, now: u64) {
        put(&mut self.links, usize::from(from), level);
        let source = self.trigger_source();
        if self.slave_mode() < 4 || source > 3 || master(self.id, source) != Some(from) {
            return;
        }
        if fired.trgo_rise {
            self.trigger_edge(true, now);
        }
        if fired.trgo_fall {
            self.trigger_edge(false, now);
        }
    }

    /// The level of the trigger output (pulses leave it low).
    pub fn trigger_output(&self) -> bool {
        self.trgo
    }

    fn master_mode(&self) -> u32 {
        self.cr2 >> 4 & 7
    }

    /// A pulse on TRGO.
    fn pulse(&mut self) {
        self.fired.trgo_rise = true;
        self.fired.trgo_fall = true;
    }

    // --- registers -----------------------------------------------------------

    /// The register at an offset. The caller has synchronised the timer.
    pub fn read(&mut self, offset: u32) -> u32 {
        match offset {
            0x00 => self.cr1 & !DIR | if self.down { DIR } else { 0 },
            0x04 => self.cr2,
            0x08 => self.smcr,
            0x0C => self.dier,
            0x10 => self.sr,
            0x18 => get(&self.ccmr, 0),
            0x1C => get(&self.ccmr, 1),
            0x20 => self.ccer,
            0x24 => self.cnt.into(),
            0x28 => self.psc.into(),
            0x2C => self.arr.into(),
            0x30 => self.rcr.into(),
            0x34..=0x40 => {
                let ch = (offset as usize - 0x34) / 4;
                if self.selection(ch) != 0 {
                    self.sr &= !(2 << ch);
                }
                get(&self.ccr, ch).into()
            }
            0x44 => self.bdtr,
            _ => 0,
        }
    }

    /// Writes the register at an offset, at cycle `now`. The caller has
    /// synchronised the timer and shown it the levels at its pins.
    pub fn write(&mut self, offset: u32, v: u32, now: u64) -> Access<()> {
        let name = self.name();
        match offset {
            0x00 => {
                let started = v & !self.cr1 & CEN != 0;
                self.cr1 = v & 0x3FF;
                if !self.centered() && !self.encoder() {
                    self.down = v & DIR != 0;
                }
                if self.cr1 & ARPE == 0 {
                    self.arr_live = self.arr;
                }
                if started {
                    // The counter follows CEN one clock later.
                    self.tick = now / self.divisor + 1;
                }
            }
            0x04 => {
                if self.advanced() && v & 5 != 0 {
                    return unsupported(format!(
                        "preloaded channel settings of {name} (TIM_CR2_CCPC, TIM_CR2_CCUS)"
                    ));
                }
                self.cr2 = v & if self.advanced() { 0x7FF8 } else { 0xF8 };
            }
            0x08 => {
                self.smcr = v & 0xFFF7;
                self.trigger = self.trigger_level();
                self.tick = self.tick.max(now / self.divisor);
            }
            0x0C => {
                if v & 0x7F00 != 0 {
                    return unsupported(format!("DMA requests of {name} (TIM_DIER)"));
                }
                self.dier = v & if self.advanced() { 0xFF } else { 0x5F };
            }
            // Flags are cleared by writing zero.
            0x10 => {
                self.sr &= v;
                self.check_break(now);
            }
            0x14 => self.generate(v, now),
            0x18 | 0x1C => self.set_channels(usize::from(offset == 0x1C), v)?,
            0x20 => {
                self.ccer = v & if self.advanced() { 0x3FFF } else { 0x3333 };
                for ch in 0..4 {
                    if !self.enable(ch, false).0 {
                        put(&mut self.edges, ch, 0);
                    }
                }
                self.trigger = self.trigger_level();
            }
            0x24 => self.cnt = v as u16,
            0x28 => self.psc = v as u16,
            0x2C => {
                self.arr = v as u16;
                if self.cr1 & ARPE == 0 {
                    if self.arr_live == 0 {
                        // A timer with nothing to count to stood still.
                        self.tick = now / self.divisor;
                    }
                    self.arr_live = self.arr;
                }
            }
            0x30 if self.advanced() => self.rcr = v as u8,
            0x34..=0x40 => {
                let ch = (offset as usize - 0x34) / 4;
                // A capture register is read-only.
                if self.selection(ch) == 0 {
                    put(&mut self.ccr, ch, v as u16);
                    if !self.preloads(ch) {
                        put(&mut self.ccr_live, ch, v as u16);
                    }
                }
            }
            0x44 if self.advanced() => {
                if v & 0x300 != 0 {
                    return unsupported("locking the settings of TIM1 (TIM_BDTR_LOCK)".into());
                }
                self.bdtr = v & 0xFFFF;
                self.check_break(now);
            }
            0x48 | 0x4C if v != 0 => {
                return unsupported(format!("DMA bursts of {name} (TIM_DCR, TIM_DMAR)"));
            }
            _ => {}
        }
        self.settle(now);
        Ok(())
    }

    /// CCMR1 and CCMR2.
    fn set_channels(&mut self, k: usize, v: u32) -> Access<()> {
        let name = self.name();
        let old = get(&self.ccmr, k);
        let mut v = v & 0xFFFF;
        for (ch, at) in [(2 * k, 0), (2 * k + 1, 8)] {
            // The direction of a channel holds while it is on.
            if self.enable(ch, false).0 {
                v = v & !(3 << at) | old & 3 << at;
            }
            match v >> at & 3 {
                0 if v >> at & 0x80 != 0 => {
                    return unsupported(format!(
                        "clearing outputs of {name} from its ETR pin (OC{}CE)",
                        ch + 1
                    ));
                }
                3 => {
                    return unsupported(format!(
                        "captures of the internal trigger of {name} (CC{}S = 3)",
                        ch + 1
                    ));
                }
                _ => {}
            }
        }
        put(&mut self.ccmr, k, v);
        for ch in [2 * k, 2 * k + 1] {
            if self.selection(ch) == 0 && !self.preloads(ch) {
                put(&mut self.ccr_live, ch, get(&self.ccr, ch));
            }
        }
        Ok(())
    }

    /// EGR: events by software.
    fn generate(&mut self, v: u32, now: u64) {
        for ch in (0..4).filter(|ch| v >> (ch + 1) & 1 != 0) {
            if self.selection(ch) == 0 {
                self.channel_event(ch);
            } else {
                self.capture(ch);
            }
        }
        if v >> 6 & 1 != 0 {
            self.sr |= TIF;
        }
        if self.advanced() && v >> 7 & 1 != 0 {
            self.sr |= BIF;
            self.bdtr &= !MOE;
        }
        if v & 1 != 0 {
            self.tick = self.tick.max(now / self.divisor);
            self.restart(now);
        }
    }

    /// The interrupts asked for: break, update, trigger, capture/compare.
    pub fn interrupts(&self) -> [bool; 4] {
        let on = self.sr & self.dier;
        [
            on & BIF != 0,
            on & UIF != 0,
            on & (TIF | COMIF) != 0,
            on & CC_FLAGS != 0,
        ]
    }

    // --- display ---------------------------------------------------------------

    pub fn name(&self) -> String {
        format!("TIM{}", self.id + 1)
    }

    pub fn info(&self) -> Info {
        Info {
            enabled: self.cr1 & CEN != 0,
            count: if self.encoder() {
                Count::Encoder
            } else if self.external() {
                Count::External
            } else if self.centered() {
                Count::Center
            } else if self.down {
                Count::Down
            } else {
                Count::Up
            },
            prescaler: u32::from(self.psc_live) + 1,
            counter: self.cnt,
            top: self.arr_live,
        }
    }

    /// Whether the main output enable of TIM1 holds its outputs back.
    pub fn held_back(&self) -> bool {
        self.advanced() && self.bdtr & MOE == 0
    }

    /// The waves of the enabled outputs while the timer counts its clock,
    /// from its settings.
    pub fn waves(&self) -> Vec<Wave> {
        if self.cr1 & CEN == 0 || self.external() || self.arr_live == 0 {
            return Vec::new();
        }
        let top = f64::from(self.arr_live);
        let mut period = u64::from(self.psc_live) + 1;
        period *= if self.centered() {
            2 * u64::from(self.arr_live)
        } else {
            u64::from(self.arr_live) + 1
        };
        let mut out = Vec::new();
        for line in 0..LINES {
            let complementary = line >= 4;
            let ch = if complementary { line - 4 } else { line };
            let (enabled, inverted) = self.enable(ch, complementary);
            if !enabled || self.selection(ch) != 0 || (complementary && !self.advanced()) {
                continue;
            }
            let v = f64::from(get(&self.ccr_live, ch));
            let active = if self.centered() {
                v / top
            } else {
                (v + if self.down { 1.0 } else { 0.0 }) / (top + 1.0)
            }
            .min(1.0);
            let (period, duty) = match self.mode(ch) {
                3 => (2 * period, 0.5),
                6 => (period, active),
                7 => (period, 1.0 - active),
                _ => continue,
            };
            // Of a pair, the complementary line is the other way round.
            let turned = inverted != (complementary && self.enable(ch, false).0);
            out.push(Wave {
                line,
                period,
                duty: if turned { 1.0 - duty } else { duty },
            });
        }
        out
    }
}
