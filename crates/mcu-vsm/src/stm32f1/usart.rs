//! USART1 to USART3 of the STM32F103 in asynchronous mode, from the public
//! Reference Manual (ST RM0008, "Universal synchronous asynchronous
//! receiver transmitter").
//!
//! Frames go out and come in bit by bit: 8 or 9 bits with or without
//! parity, 0.5 to 2 stop bits, the idle frame after the transmitter is
//! turned on, breaks, overrun, framing and parity errors, the idle line,
//! and the interrupts. The receiver samples each bit once, in its middle;
//! the chip takes three samples there and finds noise with them, so the
//! noise flag never rises here.
//!
//! A terminal may be connected to the receiver: it sends its bytes one
//! after another with the settings the program made, on the same line as
//! the pin.
//!
//! Not modelled, and told when used: DMA, hardware flow control, the mute
//! mode, and the synchronous, LIN, smartcard, IrDA and half-duplex modes.

use super::Access;
use crate::cortex_m::Trap;
use std::collections::VecDeque;

/// Most bytes kept in the record of sent bytes.
pub const MAX_SENT: usize = 1 << 16;
/// Most bytes waiting to be received.
pub const MAX_INCOMING: usize = 1 << 16;

/// SR bits.
const PE: u32 = 1;
const FE: u32 = 1 << 1;
const ORE: u32 = 1 << 3;
const IDLE: u32 = 1 << 4;
const RXNE: u32 = 1 << 5;
const TC: u32 = 1 << 6;
const TXE: u32 = 1 << 7;
/// The flags a read of SR and then DR clears.
const READ_CLEARS: u32 = PE | FE | 4 | ORE | IDLE;

/// CR1 bits.
const SBK: u32 = 1;
const RWU: u32 = 1 << 1;
const RE: u32 = 1 << 2;
const TE: u32 = 1 << 3;
const PS: u32 = 1 << 9;
const PCE: u32 = 1 << 10;
const M: u32 = 1 << 12;
const UE: u32 = 1 << 13;

/// The slowest divider the manual allows for: a baud rate of the bus clock
/// divided by 16.
const MIN_BRR: u32 = 16;

#[derive(Debug, Clone, Copy)]
enum Content {
    /// The idle frame a transmitter starts with.
    Idle,
    Break,
    Data(u16),
}

/// A frame on a line.
#[derive(Debug, Clone, Copy)]
struct Frame {
    content: Content,
    /// The levels, lowest bit first, starting with the start bit; the line
    /// is high after them.
    bits: u32,
    count: u64,
    start: u64,
    /// Cycles for each bit.
    bit: u64,
    end: u64,
}

impl Frame {
    fn level(&self, now: u64) -> bool {
        let k = now.saturating_sub(self.start) / self.bit.max(1);
        k >= self.count || self.bits >> k.min(31) & 1 != 0
    }

    /// The next cycle the line changes at, or the end.
    fn next(&self, now: u64) -> u64 {
        let level = self.level(now);
        let k = now.saturating_sub(self.start) / self.bit.max(1);
        (k + 1..=self.count)
            .map(|k| self.start.saturating_add(k * self.bit))
            .find(|at| self.level(*at) != level)
            .unwrap_or(self.end)
            .min(self.end)
    }

    fn shift(&mut self, cycles: u64) {
        self.start = self.start.saturating_add(cycles);
        self.end = self.end.saturating_add(cycles);
    }
}

/// A frame coming in.
#[derive(Debug, Clone, Copy)]
struct Incoming {
    start: u64,
    bit: u64,
    /// Bits sampled: the start bit first.
    count: u64,
    bits: u32,
}

impl Incoming {
    /// The cycle of the next sample.
    fn middle(&self) -> u64 {
        self.start
            .saturating_add(self.count * self.bit + self.bit / 2)
    }
}

#[derive(Debug, Clone)]
pub struct Usart {
    /// 0 for USART1.
    id: u8,
    /// Processor cycles for each clock of its bus.
    divisor: u64,
    sr: u32,
    /// The error and idle flags the last read of SR showed.
    shown: u32,
    /// TC was set at the last read of SR.
    shown_tc: bool,
    brr: u32,
    cr1: u32,
    cr2: u32,
    cr3: u32,
    gtpr: u32,
    /// The byte waiting for the transmitter, and the one received.
    tdr: Option<u16>,
    rdr: u16,
    /// The idle frame is due.
    preamble: bool,
    sending: Option<Frame>,
    /// The level at the RX pin.
    pin: bool,
    receiving: Option<Incoming>,
    /// When a line that stays high counts as idle.
    idle_at: Option<u64>,
    terminal: VecDeque<u8>,
    typing: Option<Frame>,
    /// Whether the line was high at the last look.
    line: bool,
    sent: Vec<u8>,
    dropped: u64,
    /// The TX line changed.
    pub changed: bool,
}

impl Usart {
    pub fn new(id: u8, divisor: u64) -> Self {
        Self {
            id,
            divisor: divisor.max(1),
            sr: TXE | TC,
            shown: 0,
            shown_tc: false,
            brr: 0,
            cr1: 0,
            cr2: 0,
            cr3: 0,
            gtpr: 0,
            tdr: None,
            rdr: 0,
            preamble: false,
            sending: None,
            pin: true,
            receiving: None,
            idle_at: None,
            terminal: VecDeque::new(),
            typing: None,
            line: true,
            sent: Vec::new(),
            dropped: 0,
            changed: false,
        }
    }

    /// Back to the reset state; what was sent and what the terminal has
    /// still to send stays.
    pub fn reset(&mut self) {
        let fresh = Self::new(self.id, self.divisor);
        let old = std::mem::replace(self, fresh);
        self.pin = old.pin;
        self.terminal = old.terminal;
        self.sent = old.sent;
        self.dropped = old.dropped;
        self.changed = true;
    }

    pub fn name(&self) -> String {
        format!("USART{}", self.id + 1)
    }

    fn on(&self, bit: u32) -> bool {
        self.cr1 & UE != 0 && self.cr1 & bit != 0
    }

    pub fn transmits(&self) -> bool {
        self.on(TE)
    }

    pub fn receives(&self) -> bool {
        self.on(RE)
    }

    /// Cycles for each bit; `None` without a baud rate.
    fn bit(&self) -> Option<u64> {
        (self.brr >= MIN_BRR).then(|| u64::from(self.brr) * self.divisor)
    }

    /// Bus clocks for each bit (0: no baud rate is set).
    pub fn clocks_per_bit(&self) -> u32 {
        if self.brr >= MIN_BRR { self.brr } else { 0 }
    }

    /// Bits between start and stop, with the parity bit.
    fn width(&self) -> u32 {
        if self.cr1 & M != 0 { 9 } else { 8 }
    }

    fn parity(&self) -> bool {
        self.cr1 & PCE != 0
    }

    /// Data bits without parity.
    fn data_mask(&self) -> u16 {
        (1 << (self.width() - u32::from(self.parity()))) - 1
    }

    /// Whether a word has the parity the settings ask for.
    fn parity_right(&self, word: u16) -> bool {
        (word.count_ones() % 2 == 1) == (self.cr1 & PS != 0)
    }

    /// Cycles of the stop bits.
    fn stop(&self, bit: u64) -> u64 {
        match self.cr2 >> 12 & 3 {
            0 => bit,
            1 => bit / 2,
            2 => 2 * bit,
            _ => bit + bit / 2,
        }
    }

    fn frame(&self, content: Content, start: u64, bit: u64) -> Frame {
        let width = self.width();
        let count = u64::from(width) + 1;
        let bits = match content {
            Content::Idle => u32::MAX,
            Content::Break => 0,
            Content::Data(d) => {
                let mut word = d & self.data_mask();
                if self.parity() && !self.parity_right(word) {
                    word |= 1 << (width - 1);
                }
                u32::from(word) << 1
            }
        };
        let count = match content {
            // Low for the stop bit's time as well.
            Content::Break => count + 1,
            _ => count,
        };
        Frame {
            content,
            bits,
            count,
            start,
            bit,
            end: start
                .saturating_add(count * bit)
                .saturating_add(self.stop(bit)),
        }
    }

    // --- time ----------------------------------------------------------------

    /// Brings the port up to cycle `now`. `wired`: whether the TX pin
    /// belongs to it, so that others see what it sends. Returns true when
    /// bytes were lost because it does not.
    pub fn sync(&mut self, now: u64, wired: bool) -> bool {
        let mut lost = false;
        while let Some(f) = self.sending.filter(|f| f.end <= now) {
            self.sending = None;
            match f.content {
                Content::Data(d) => {
                    if !wired {
                        lost = true;
                    } else if self.sent.len() < MAX_SENT {
                        self.sent.push((d & self.data_mask()) as u8);
                    } else {
                        self.dropped += 1;
                    }
                    if self.tdr.is_none() {
                        self.sr |= TC;
                    }
                }
                Content::Break => self.cr1 &= !SBK,
                Content::Idle => {}
            }
            self.send_next(f.end);
        }
        self.changed |= self.sending.is_some();
        self.receive(now);
        lost
    }

    /// Starts the next frame, if there is one to send.
    fn send_next(&mut self, now: u64) {
        let Some(bit) = self.bit().filter(|_| self.transmits()) else {
            return;
        };
        if self.sending.is_some() {
            return;
        }
        let content = if std::mem::take(&mut self.preamble) {
            Content::Idle
        } else if self.cr1 & SBK != 0 {
            Content::Break
        } else if let Some(d) = self.tdr.take() {
            self.sr |= TXE;
            Content::Data(d)
        } else {
            return;
        };
        self.sending = Some(self.frame(content, now, bit));
        self.changed = true;
    }

    /// The level the port puts on its TX pin; `None` while it is off.
    pub fn output(&self, now: u64) -> Option<bool> {
        match &self.sending {
            Some(f) => Some(f.level(now)),
            None => self.transmits().then_some(true),
        }
    }

    /// The level at the RX pin changed.
    pub fn look(&mut self, level: bool, now: u64) {
        if self.pin != level {
            self.pin = level;
            self.receive(now);
        }
    }

    /// The receiver and the terminal up to cycle `now`.
    fn receive(&mut self, now: u64) {
        let Some(bit) = self.bit().filter(|_| self.receives()) else {
            self.line = self.pin;
            return;
        };
        if self.typing.is_some_and(|f| f.end <= now) {
            // The receiver may sample at this very moment.
            self.sample(now, bit);
            self.typing = None;
        }
        if self.typing.is_none()
            && let Some(byte) = self.terminal.pop_front()
        {
            self.typing = Some(self.frame(Content::Data(byte.into()), now, bit));
        }
        self.sample(now, bit);
    }

    /// The receiver looks at the line.
    fn sample(&mut self, now: u64, bit: u64) {
        let line = self.pin && self.typing.is_none_or(|f| f.level(now));
        let fell = std::mem::replace(&mut self.line, line) && !line;
        let width = u64::from(self.width());
        if let Some(mut r) = self.receiving {
            // In the middle of each bit.
            if now < r.middle() {
                return;
            }
            self.receiving = None;
            if r.count == 0 && line {
                // No start bit after all.
            } else if r.count <= width {
                r.bits |= u32::from(line) << r.count;
                r.count += 1;
                self.receiving = Some(r);
            } else {
                self.received((r.bits >> 1) as u16, line);
                self.idle_at = Some(now.saturating_add((width + 2) * r.bit));
            }
        } else if fell {
            self.idle_at = None;
            self.receiving = Some(Incoming {
                start: now,
                bit,
                count: 0,
                bits: 0,
            });
        } else if self.idle_at.is_some_and(|at| at <= now) {
            self.idle_at = None;
            self.sr |= IDLE;
        }
    }

    /// A whole frame has come in, with its stop bit.
    fn received(&mut self, word: u16, stop: bool) {
        if self.sr & RXNE != 0 {
            // The byte before was not read: the new one is lost.
            self.sr |= ORE;
            return;
        }
        self.rdr = word;
        self.sr |= RXNE;
        if !stop {
            self.sr |= FE;
        }
        if self.parity() && !self.parity_right(word) {
            self.sr |= PE;
        }
    }

    /// The cycle something happens at next.
    pub fn next_event(&self, now: u64) -> u64 {
        let mut at = u64::MAX;
        if let Some(f) = &self.sending {
            at = at.min(f.next(now));
        }
        if self.receives() && self.bit().is_some() {
            if let Some(f) = &self.typing {
                at = at.min(f.next(now));
            } else if !self.terminal.is_empty() {
                at = at.min(now + 1);
            }
            if let Some(r) = &self.receiving {
                at = at.min(r.middle());
            }
            if let Some(i) = self.idle_at {
                at = at.min(i);
            }
        }
        at
    }

    /// Moves what is under way `cycles` later: its clock was off.
    pub fn shift(&mut self, cycles: u64) {
        for f in [&mut self.sending, &mut self.typing].into_iter().flatten() {
            f.shift(cycles);
        }
        if let Some(r) = &mut self.receiving {
            r.start = r.start.saturating_add(cycles);
        }
        if let Some(i) = &mut self.idle_at {
            *i = i.saturating_add(cycles);
        }
    }

    pub fn set_divisor(&mut self, divisor: u64) {
        self.divisor = divisor.max(1);
    }

    // --- registers -------------------------------------------------------------

    pub fn read(&mut self, offset: u32) -> Option<u32> {
        Some(match offset {
            0x00 => {
                self.shown = self.sr & READ_CLEARS;
                self.shown_tc = self.sr & TC != 0;
                self.sr
            }
            0x04 => {
                self.sr &= !(RXNE | self.shown);
                self.shown = 0;
                self.rdr.into()
            }
            0x08 => self.brr,
            0x0C => self.cr1,
            0x10 => self.cr2,
            0x14 => self.cr3,
            0x18 => self.gtpr,
            _ => return None,
        })
    }

    /// Writes a register at cycle `now`; false when there is none.
    pub fn write(&mut self, offset: u32, v: u32, now: u64) -> Access<bool> {
        let name = self.name();
        let unsupported = |what: &str| Err(Trap::Unsupported(format!("{what} of {name}")));
        match offset {
            // RXNE and TC are cleared by writing zero.
            0x00 => self.sr &= v | !(RXNE | TC),
            0x04 => {
                if self.transmits() && self.bit().is_none() {
                    return Err(Trap::Setting(format!(
                        "{name} has no baud rate: {name}_BRR is {} and must be at least \
                         {MIN_BRR} (the clock of its bus divided by the baud rate)",
                        self.brr
                    )));
                }
                if std::mem::take(&mut self.shown_tc) {
                    self.sr &= !TC;
                }
                self.tdr = Some((v & 0x1FF) as u16);
                self.sr &= !TXE;
                self.send_next(now);
            }
            0x08 => {
                self.brr = v & 0xFFFF;
                self.send_next(now);
            }
            0x0C => {
                if v & RWU != 0 {
                    return unsupported("the mute mode (USART_CR1_RWU)");
                }
                let turned = (self.transmits(), self.receives());
                self.cr1 = v & 0x3FFF;
                if !turned.0 && self.transmits() {
                    self.preamble = true;
                }
                if turned.1 && !self.receives() {
                    self.receiving = None;
                    self.typing = None;
                    self.idle_at = None;
                } else if !turned.1 {
                    self.line = self.pin;
                }
                self.send_next(now);
                self.changed = true;
            }
            0x10 => {
                if v & 0x800 != 0 {
                    return unsupported("the synchronous mode (USART_CR2_CLKEN)");
                }
                if v & 0x4000 != 0 {
                    return unsupported("the LIN mode (USART_CR2_LINEN)");
                }
                self.cr2 = v & 0x7F6F;
            }
            0x14 => {
                for (bits, what) in [
                    (0xC0, "DMA requests (USART_CR3_DMAR, USART_CR3_DMAT)"),
                    (
                        0x300,
                        "hardware flow control (USART_CR3_RTSE, USART_CR3_CTSE)",
                    ),
                    (0x02, "the IrDA mode (USART_CR3_IREN)"),
                    (0x08, "the half-duplex mode (USART_CR3_HDSEL)"),
                    (0x20, "the smartcard mode (USART_CR3_SCEN)"),
                ] {
                    if v & bits != 0 {
                        return unsupported(what);
                    }
                }
                self.cr3 = v & 0x7FF;
            }
            0x18 => self.gtpr = v & 0xFFFF,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Whether the port asks for its interrupt.
    pub fn interrupt(&self) -> bool {
        // TXEIE, TCIE, RXNEIE and IDLEIE sit where their flags do.
        let mut on = self.sr & self.cr1 & (TXE | TC | RXNE | IDLE) != 0;
        on |= self.sr & ORE != 0 && self.cr1 & RXNE != 0;
        on |= self.sr & PE != 0 && self.cr1 >> 8 & 1 != 0;
        on && self.cr1 & UE != 0
    }

    // --- the terminal --------------------------------------------------------------

    /// Bytes the program sent.
    pub fn sent(&self) -> &[u8] {
        &self.sent
    }

    pub fn clear_sent(&mut self) {
        self.sent.clear();
    }

    /// Sent bytes that did not fit in the record.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Bytes the terminal has still to send.
    pub fn waiting(&self) -> usize {
        self.terminal.len() + usize::from(self.typing.is_some())
    }

    /// Queues bytes at the terminal; false when they are too many.
    pub fn send_to(&mut self, bytes: &[u8]) -> bool {
        let fits = self.terminal.len().saturating_add(bytes.len()) <= MAX_INCOMING;
        if fits {
            self.terminal.extend(bytes);
        }
        fits
    }

    /// Clears the record and the terminal (power-on).
    pub fn power_on(&mut self) {
        *self = Self::new(self.id, self.divisor);
    }
}
