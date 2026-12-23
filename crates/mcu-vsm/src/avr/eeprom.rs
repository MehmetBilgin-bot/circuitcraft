//! The ATmega328P's 1 KiB EEPROM, from the public datasheet (DS40002061,
//! section "EEPROM Data Memory"): EEAR, EEDR and EECR with the EEMPE /
//! EEPE timed write sequence (EEPE must follow EEMPE within four cycles),
//! the atomic, erase-only and write-only programming modes with their
//! programming times (3.4 ms and 1.8 ms), the CPU halts (4 cycles after a
//! read, 2 after starting a write) and the EEPROM ready interrupt. The
//! contents survive resets; a newly loaded chip's EEPROM is erased (0xFF).

use super::{Atmega328p, bit};
use crate::{Result, VsmError};

pub const EECR: u16 = 0x3F;
pub const EEDR: u16 = 0x40;
pub const EEARL: u16 = 0x41;
pub const EEARH: u16 = 0x42;
pub const VECTOR_EE_READY: u16 = 22;
pub const EEPROM_BYTES: usize = 1024;

#[derive(Debug, Clone)]
pub(crate) struct Eeprom {
    pub mem: Vec<u8>,
    /// Programming in progress: address, data, mode and the cycle it ends.
    busy: Option<(u16, u8, u8, u64)>,
    /// EEMPE stays set until this cycle.
    mpe_until: u64,
}

impl Default for Eeprom {
    fn default() -> Self {
        Self {
            mem: vec![0xFF; EEPROM_BYTES],
            busy: None,
            mpe_until: 0,
        }
    }
}

impl Eeprom {
    /// Finishes a write at once (a reset during programming).
    pub fn settle(&mut self) {
        if let Some((a, d, mode, _)) = self.busy.take() {
            program(&mut self.mem, a, d, mode);
        }
        self.mpe_until = 0;
    }
}

fn program(mem: &mut [u8], address: u16, data: u8, mode: u8) {
    if let Some(m) = mem.get_mut(usize::from(address)) {
        *m = match mode {
            // Erase only.
            1 => 0xFF,
            // Write only: programming can only clear bits.
            2 => *m & data,
            _ => data,
        };
    }
}

impl Atmega328p {
    fn ee_address(&self) -> u16 {
        u16::from_le_bytes([self.peek(EEARL), self.peek(EEARH) & 3])
    }

    fn eecr_mirror(&mut self) {
        let keep = self.peek(EECR) & 0x38;
        let mpe = u8::from(self.cycles < self.eeprom.mpe_until) << 2;
        let pe = u8::from(self.eeprom.busy.is_some()) << 1;
        self.poke(EECR, keep | mpe | pe);
    }

    pub(crate) fn eeprom_write(&mut self, address: u16, v: u8) -> Result<()> {
        let busy = self.eeprom.busy.is_some();
        match address {
            EECR => {
                let now = self.cycles;
                let mpe_was = now < self.eeprom.mpe_until;
                let mut keep = self.peek(EECR) & 0x38;
                if !busy {
                    if (v >> 4) & 3 == 3 {
                        return Err(VsmError::Unsupported(format!(
                            "EECR.EEPM = 3 is reserved in the datasheet (at program address 0x{:04x})",
                            self.pc_bytes()
                        )));
                    }
                    keep = keep & !0x30 | v & 0x30;
                }
                keep = keep & !0x08 | v & 0x08;
                self.poke(EECR, keep);
                if bit(v, 2) {
                    self.eeprom.mpe_until = now + 4;
                }
                if bit(v, 1) && mpe_was && !busy {
                    let mode = (keep >> 4) & 3;
                    let ms = if mode == 0 { 3.4 } else { 1.8 };
                    let cycles = (ms * 1e-3 * self.clock_hz as f64).ceil() as u64;
                    let a = self.ee_address();
                    let d = self.peek(EEDR);
                    self.eeprom.busy = Some((a, d, mode, now.saturating_add(cycles)));
                    self.eeprom.mpe_until = 0;
                    self.stall += 2;
                }
                if bit(v, 0) && !busy {
                    let a = self.ee_address();
                    let d = self.eeprom.mem.get(usize::from(a)).copied().unwrap_or(0xFF);
                    self.poke(EEDR, d);
                    self.stall += 4;
                }
                self.eecr_mirror();
            }
            EEARL if !busy => self.poke(EEARL, v),
            EEARH if !busy => self.poke(EEARH, v & 3),
            EEDR => self.poke(EEDR, v),
            // EEAR cannot change while programming.
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn tick_eeprom(&mut self) {
        if let Some((a, d, mode, end)) = self.eeprom.busy
            && self.cycles >= end
        {
            program(&mut self.eeprom.mem, a, d, mode);
            self.eeprom.busy = None;
        }
        if self.eeprom.busy.is_some() || self.peek(EECR) & 0x06 != 0 {
            self.eecr_mirror();
        }
    }

    pub(crate) fn eeprom_next_event(&self) -> u64 {
        self.eeprom.busy.map_or(u64::MAX, |(_, _, _, end)| {
            end.saturating_sub(self.cycles).max(1)
        })
    }

    pub(crate) fn eeprom_pending(&self) -> Option<u16> {
        (bit(self.peek(EECR), 3) && self.eeprom.busy.is_none()).then_some(VECTOR_EE_READY)
    }

    /// The EEPROM contents.
    pub fn eeprom(&self) -> &[u8] {
        &self.eeprom.mem
    }
}
