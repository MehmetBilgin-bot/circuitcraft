//! USART0 of the ATmega328P in asynchronous mode, from the public
//! datasheet (DS40002061, chapter "USART0"): the baud rate generator
//! (normal and double speed), 5 to 9 data bits, parity, one or two stop
//! bits, the transmit buffer and shift register with the frame driven bit
//! by bit on TXD (PD1), the two-byte receive FIFO with data overrun, and
//! the RX complete, data register empty and TX complete interrupts.
//!
//! Received bytes come from outside (a serial terminal): each one arrives
//! as a whole frame at the baud rate the program set, one after another;
//! bytes sent before the receiver is enabled wait for it. Synchronous
//! mode, master SPI mode and the multi-processor mode are not modelled.

use super::{Atmega328p, bit};
use crate::{PinId, Result, VsmError};
use std::collections::VecDeque;

pub const UCSR0A: u16 = 0xC0;
pub const UCSR0B: u16 = 0xC1;
pub const UCSR0C: u16 = 0xC2;
pub const UBRR0L: u16 = 0xC4;
pub const UBRR0H: u16 = 0xC5;
pub const UDR0: u16 = 0xC6;
/// RXD (PD0) and TXD (PD1).
pub const RXD: PinId = PinId(16);
pub const TXD: PinId = PinId(17);
pub const VECTOR_RX: u16 = 18;
pub const VECTOR_UDRE: u16 = 19;
pub const VECTOR_TX: u16 = 20;
/// PRR bit of the USART.
const PRUSART0: u8 = 1;
/// Most bytes kept in the record of sent bytes.
pub const MAX_SENT: usize = 1 << 16;
/// Most bytes waiting to be received.
pub const MAX_INCOMING: usize = 1 << 16;

#[derive(Debug, Clone)]
struct Frame {
    /// Line level of each bit, LSB first (start bit first).
    bits: u32,
    count: u8,
    start: u64,
    bit_cycles: u64,
    data: u16,
}

#[derive(Debug, Clone)]
pub(crate) struct Usart {
    tx_buffer: Option<u16>,
    tx_frame: Option<Frame>,
    /// TXD level while the transmitter owns the pin (idle high).
    pub tx_level: bool,
    txc: bool,
    sent: Vec<(u64, u8)>,
    sent_dropped: u64,
    incoming: VecDeque<u8>,
    /// Byte being received and the cycle its frame ends.
    rx_frame: Option<(u8, u64)>,
    fifo: VecDeque<u16>,
    overrun: bool,
}

impl Default for Usart {
    fn default() -> Self {
        Self {
            tx_buffer: None,
            tx_frame: None,
            tx_level: true,
            txc: false,
            sent: Vec::new(),
            sent_dropped: 0,
            incoming: VecDeque::new(),
            rx_frame: None,
            fifo: VecDeque::new(),
            overrun: false,
        }
    }
}

impl Usart {
    /// Moves frames in time while the USART's clock is stopped.
    pub fn freeze(&mut self, n: u64) {
        if let Some(f) = &mut self.tx_frame {
            f.start = f.start.saturating_add(n);
        }
        if let Some((_, end)) = &mut self.rx_frame {
            *end = end.saturating_add(n);
        }
    }

    /// Clears the USART for a reset; the record of sent bytes and the
    /// bytes waiting to come in stay when `keep_record` is set.
    pub fn reset(&mut self, keep_record: bool) {
        let sent = std::mem::take(&mut self.sent);
        let dropped = self.sent_dropped;
        let incoming = std::mem::take(&mut self.incoming);
        *self = Self::default();
        if keep_record {
            self.sent = sent;
            self.sent_dropped = dropped;
            self.incoming = incoming;
        }
    }
}

impl Atmega328p {
    fn data_bits(&self) -> u8 {
        let c = (self.peek(UCSR0C) >> 1) & 3;
        if bit(self.peek(UCSR0B), 2) { 9 } else { 5 + c }
    }

    /// CPU cycles per bit at the present set-up.
    pub(crate) fn usart_bit_cycles(&self) -> u64 {
        let ubrr = u64::from(self.peek(UBRR0L)) | u64::from(self.peek(UBRR0H) & 0x0F) << 8;
        let per = if bit(self.peek(UCSR0A), 1) { 8 } else { 16 };
        per * (ubrr + 1)
    }

    /// The baud rate the program set.
    pub fn serial_baud(&self) -> f64 {
        self.clock_hz as f64 / self.usart_bit_cycles() as f64
    }

    fn frame_bits(&self) -> u8 {
        let c = self.peek(UCSR0C);
        let parity = u8::from((c >> 4) & 3 >= 2);
        let stop = if bit(c, 3) { 2 } else { 1 };
        1 + self.data_bits() + parity + stop
    }

    fn make_frame(&self, data: u16, start: u64) -> Frame {
        let n = self.data_bits();
        let c = self.peek(UCSR0C);
        let data = data & ((1u16 << n) - 1);
        // Start bit 0, data LSB first, parity, stop bits 1.
        let mut bits: u32 = u32::from(data) << 1;
        let mut count = 1 + n;
        let upm = (c >> 4) & 3;
        if upm >= 2 {
            let odd = data.count_ones() % 2 == 1;
            let p = if upm == 3 { !odd } else { odd };
            bits |= u32::from(p) << count;
            count += 1;
        }
        let stop = if bit(c, 3) { 2 } else { 1 };
        for _ in 0..stop {
            bits |= 1 << count;
            count += 1;
        }
        Frame {
            bits,
            count,
            start,
            bit_cycles: self.usart_bit_cycles(),
            data,
        }
    }

    fn usart_frozen(&self) -> bool {
        bit(self.peek(super::io::PRR), PRUSART0)
    }

    /// The transmitter or the receiver may have something to do.
    pub(crate) fn tick_usart(&mut self) {
        if self.usart_frozen() {
            return;
        }
        let now = self.cycles;
        let txen = bit(self.peek(UCSR0B), 3);
        loop {
            if let Some(f) = &self.usart.tx_frame {
                let end = f
                    .start
                    .saturating_add(u64::from(f.count).saturating_mul(f.bit_cycles));
                if now >= end {
                    let byte = f.data as u8;
                    if self.usart.sent.len() < MAX_SENT {
                        self.usart.sent.push((end, byte));
                    } else {
                        self.usart.sent_dropped += 1;
                    }
                    self.usart.tx_frame = None;
                    self.set_tx_level(true);
                    match self.usart.tx_buffer.take() {
                        Some(d) if txen => {
                            self.usart.tx_frame = Some(self.make_frame(d, end));
                        }
                        other => {
                            self.usart.tx_buffer = other;
                            self.usart.txc = true;
                        }
                    }
                    continue;
                }
                let idx = (now - f.start) / f.bit_cycles.max(1);
                let level = f.bits >> idx.min(31) & 1 != 0;
                self.set_tx_level(level);
                break;
            }
            match self.usart.tx_buffer {
                Some(d) if txen => {
                    self.usart.tx_buffer = None;
                    self.usart.tx_frame = Some(self.make_frame(d, now));
                }
                _ => break,
            }
        }
        // Receiver.
        let rxen = bit(self.peek(UCSR0B), 4);
        if !rxen {
            self.usart.rx_frame = None;
        } else {
            loop {
                match self.usart.rx_frame {
                    Some((byte, end)) if now >= end => {
                        if self.usart.fifo.len() < 2 {
                            self.usart.fifo.push_back(u16::from(byte));
                        } else {
                            self.usart.overrun = true;
                        }
                        self.usart.rx_frame = None;
                        if let Some(next) = self.usart.incoming.pop_front() {
                            let len = u64::from(self.frame_bits()) * self.usart_bit_cycles();
                            self.usart.rx_frame = Some((next, end.saturating_add(len)));
                        }
                    }
                    Some(_) => break,
                    None => match self.usart.incoming.pop_front() {
                        Some(next) => {
                            let len = u64::from(self.frame_bits()) * self.usart_bit_cycles();
                            self.usart.rx_frame = Some((next, now.saturating_add(len)));
                        }
                        None => break,
                    },
                }
            }
        }
        self.usart_mirror();
    }

    fn set_tx_level(&mut self, level: bool) {
        if self.usart.tx_level != level {
            self.usart.tx_level = level;
            self.pins_dirty = true;
        }
    }

    /// CPU cycles until the USART next changes something.
    pub(crate) fn usart_next_event(&self) -> u64 {
        if self.usart_frozen() {
            return u64::MAX;
        }
        let now = self.cycles;
        let mut best = u64::MAX;
        if let Some(f) = &self.usart.tx_frame {
            let b = f.bit_cycles.max(1);
            let idx = now.saturating_sub(f.start) / b;
            best = best.min((f.start + (idx + 1) * b).saturating_sub(now).max(1));
        }
        if let Some((_, end)) = self.usart.rx_frame {
            best = best.min(end.saturating_sub(now).max(1));
        }
        best
    }

    fn usart_status(&self) -> u8 {
        let a = self.peek(UCSR0A) & 0x03;
        a | u8::from(!self.usart.fifo.is_empty()) << 7
            | u8::from(self.usart.txc) << 6
            | u8::from(self.usart.tx_buffer.is_none()) << 5
            | u8::from(self.usart.overrun) << 3
    }

    /// Keeps UCSR0A and UDR0 in data memory as a program would read them.
    fn usart_mirror(&mut self) {
        let s = self.usart_status();
        self.poke(UCSR0A, s);
        if let Some(d) = self.usart.fifo.front() {
            self.poke(UDR0, *d as u8);
        }
    }

    pub(crate) fn usart_read(&mut self, address: u16) -> u8 {
        if address != UDR0 {
            return self.peek(address);
        }
        let v = self.usart.fifo.pop_front().unwrap_or(0);
        self.usart.overrun = false;
        let b = self.peek(UCSR0B) & !0x02 | (((v >> 8) & 1) as u8) << 1;
        self.poke(UCSR0B, b);
        self.usart_mirror();
        if self.usart.fifo.is_empty() {
            // UDR0 keeps the byte just read.
            self.poke(UDR0, v as u8);
        }
        v as u8
    }

    pub(crate) fn usart_write(&mut self, address: u16, v: u8) -> Result<()> {
        match address {
            UCSR0A => {
                if bit(v, 0) {
                    return Err(VsmError::Unsupported(format!(
                        "UCSR0A.MPCM0: the multi-processor communication mode is not modelled (at program address 0x{:04x})",
                        self.pc_bytes()
                    )));
                }
                if bit(v, 6) {
                    self.usart.txc = false;
                }
                let keep = self.peek(UCSR0A) & !0x03 | v & 0x02;
                self.poke(UCSR0A, keep);
            }
            UCSR0B => {
                let old = self.peek(UCSR0B);
                let v = v & !0x02 | old & 0x02;
                if (v & 0x07) >> 2 == 1 && (self.peek(UCSR0C) >> 1) & 3 != 3 {
                    return Err(self.reserved_size());
                }
                self.poke(UCSR0B, v);
                if bit(old, 4) && !bit(v, 4) {
                    // Disabling the receiver flushes the receive buffer.
                    self.usart.fifo.clear();
                    self.usart.rx_frame = None;
                }
                self.pins_dirty = true;
            }
            UCSR0C => {
                if v >> 6 != 0 {
                    return Err(VsmError::Unsupported(format!(
                        "UCSR0C = 0x{v:02x}: synchronous USART and master SPI modes are not modelled (at program address 0x{:04x})",
                        self.pc_bytes()
                    )));
                }
                if (v >> 4) & 3 == 1 {
                    return Err(VsmError::Unsupported(format!(
                        "UCSR0C = 0x{v:02x}: parity mode 1 is reserved in the datasheet (at program address 0x{:04x})",
                        self.pc_bytes()
                    )));
                }
                if bit(self.peek(UCSR0B), 2) && (v >> 1) & 3 != 3 {
                    return Err(self.reserved_size());
                }
                self.poke(UCSR0C, v);
            }
            UBRR0H => self.poke(UBRR0H, v & 0x0F),
            UDR0 => {
                if self.usart.tx_buffer.is_none() {
                    let ninth = u16::from(self.peek(UCSR0B) & 1) << 8;
                    self.usart.tx_buffer = Some(u16::from(v) | ninth);
                    // The shift register takes the byte at once when idle.
                    self.tick_usart();
                }
            }
            _ => self.poke(address, v),
        }
        self.usart_mirror();
        Ok(())
    }

    fn reserved_size(&self) -> VsmError {
        VsmError::Unsupported(format!(
            "USART character size: UCSZ0 = 4, 5 and 6 are reserved in the datasheet (at program address 0x{:04x})",
            self.pc_bytes()
        ))
    }

    /// The next pending USART interrupt, clearing TXC when its vector is
    /// taken.
    pub(crate) fn usart_pending(&mut self, take: bool) -> Option<u16> {
        let b = self.peek(UCSR0B);
        if bit(b, 7) && !self.usart.fifo.is_empty() {
            return Some(VECTOR_RX);
        }
        if bit(b, 5) && self.usart.tx_buffer.is_none() {
            return Some(VECTOR_UDRE);
        }
        if bit(b, 6) && self.usart.txc {
            if take {
                self.usart.txc = false;
                self.usart_mirror();
            }
            return Some(VECTOR_TX);
        }
        None
    }

    /// How the USART takes over its pins: TXD driven (`Some(level)`), and
    /// whether RXD is an input.
    pub(crate) fn usart_pins(&self) -> (Option<bool>, bool) {
        let b = self.peek(UCSR0B);
        let tx = (bit(b, 3) || self.usart.tx_frame.is_some()).then_some(self.usart.tx_level);
        (tx, bit(b, 4))
    }

    /// Bytes the program sent, with the CPU cycle each frame ended.
    pub fn serial_sent(&self) -> &[(u64, u8)] {
        &self.usart.sent
    }

    /// Empties the record of sent bytes, for a reader that has taken them.
    pub fn clear_serial_sent(&mut self) {
        self.usart.sent.clear();
    }

    /// Sent bytes that did not fit in the record.
    pub fn serial_dropped(&self) -> u64 {
        self.usart.sent_dropped
    }

    /// Bytes waiting to reach the receiver.
    pub fn serial_waiting(&self) -> usize {
        self.usart.incoming.len() + usize::from(self.usart.rx_frame.is_some())
    }

    /// Queues bytes for the receiver, as a serial terminal sends them.
    pub fn serial_receive(&mut self, bytes: &[u8]) -> Result<()> {
        if self.usart.incoming.len() + bytes.len() > MAX_INCOMING {
            return Err(VsmError::Limit(format!(
                "more than {MAX_INCOMING} bytes are waiting for the serial receiver"
            )));
        }
        self.usart.incoming.extend(bytes.iter().copied());
        self.quiet_until = 0;
        Ok(())
    }
}
