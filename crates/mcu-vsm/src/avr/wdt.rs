//! The ATmega328P watchdog timer, from the public datasheet (DS40002061,
//! section "Watchdog Timer"): the 128 kHz watchdog oscillator, time-outs
//! of 2K to 1024K oscillator cycles (16 ms to 8 s), the interrupt, system
//! reset and interrupt-then-reset modes, the WDCE timed sequence for
//! turning the watchdog off or changing its time-out (safety level 1:
//! turning it on needs no sequence), WDR, and MCUSR.WDRF, which keeps the
//! watchdog on after a watchdog reset.

use super::{Atmega328p, bit, io};
use crate::{Result, VsmError};

pub const WDTCSR: u16 = 0x60;
pub const VECTOR_WDT: u16 = 6;
const OSC_HZ: u64 = 128_000;
/// MCUSR watchdog reset flag.
pub const WDRF: u8 = 3;

impl Atmega328p {
    fn wdt_enabled_reset(&self) -> bool {
        bit(self.peek(WDTCSR), 3) || bit(self.peek(io::MCUSR), WDRF)
    }

    fn wdt_running(&self) -> bool {
        self.wdt_enabled_reset() || bit(self.peek(WDTCSR), 6)
    }

    /// The time-out in CPU cycles.
    pub(crate) fn wdt_timeout(&self) -> u64 {
        let w = self.peek(WDTCSR);
        let wdp = (w & 7) | (w >> 2) & 8;
        let osc = 2048u64 << wdp.min(9);
        (osc * self.clock_hz).div_ceil(OSC_HZ).max(1)
    }

    pub(crate) fn wdt_write(&mut self, v: u8) -> Result<()> {
        let now = self.cycles;
        let old = self.peek(WDTCSR);
        let was_running = self.wdt_running();
        let wdif = bit(old, 7) && !bit(v, 7);
        let new = if now < self.wdt_change_until {
            let wdp = (v & 7) | (v >> 2) & 8;
            if wdp > 9 {
                return Err(VsmError::Unsupported(format!(
                    "WDTCSR = 0x{v:02x}: watchdog prescaler {wdp} is reserved in the datasheet (at program address 0x{:04x})",
                    self.pc_bytes()
                )));
            }
            self.wdt_change_until = 0;
            v & 0x6F
        } else if bit(v, 4) && bit(v, 3) {
            // First step of the timed sequence.
            self.wdt_change_until = now + 4;
            (old & 0x27) | (v & 0x40) | 0x18
        } else {
            // Turning the watchdog on needs no sequence; the time-out
            // keeps its value.
            (old & 0x2F) | (v & 0x48)
        };
        self.poke(WDTCSR, new & 0x7F | u8::from(wdif) << 7);
        if !was_running && self.wdt_running() {
            self.wdt_base = now;
        }
        Ok(())
    }

    /// WDR: restarts the time-out.
    pub(crate) fn wdt_reset_counter(&mut self) {
        self.wdt_base = self.cycles;
    }

    /// Handles a time-out; returns true when the watchdog resets the chip.
    pub(crate) fn tick_wdt(&mut self) -> bool {
        if self.wdt_change_until != 0 && self.cycles >= self.wdt_change_until {
            self.wdt_change_until = 0;
            let w = self.peek(WDTCSR) & !0x10;
            self.poke(WDTCSR, w);
        }
        if !self.wdt_running() {
            return false;
        }
        let timeout = self.wdt_timeout();
        while self.cycles >= self.wdt_base.saturating_add(timeout) {
            self.wdt_base = self.wdt_base.saturating_add(timeout);
            let w = self.peek(WDTCSR);
            if bit(w, 6) && !(self.wdt_enabled_reset() && bit(w, 7)) {
                self.poke(WDTCSR, w | 0x80);
            } else if self.wdt_enabled_reset() {
                return true;
            }
        }
        false
    }

    pub(crate) fn wdt_next_event(&self) -> u64 {
        let mut best = u64::MAX;
        if self.wdt_change_until != 0 {
            best = self.wdt_change_until.saturating_sub(self.cycles).max(1);
        }
        if self.wdt_running() {
            let at = self.wdt_base.saturating_add(self.wdt_timeout());
            best = best.min(at.saturating_sub(self.cycles).max(1));
        }
        best
    }

    /// The watchdog interrupt; in interrupt-and-reset mode taking it
    /// clears WDIE, so the next time-out resets.
    pub(crate) fn wdt_pending(&mut self, take: bool) -> Option<u16> {
        let w = self.peek(WDTCSR);
        if bit(w, 6) && bit(w, 7) {
            if take {
                let clear = if self.wdt_enabled_reset() { 0xC0 } else { 0x80 };
                self.poke(WDTCSR, w & !clear);
            }
            return Some(VECTOR_WDT);
        }
        None
    }
}
