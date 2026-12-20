//! ATmega328P (Arduino Uno) model — phase 1 target.
//!
//! Vertical-slice status: firmware loading, program counter, cycle accounting
//! and the `NOP` / `RJMP` instructions. Every other opcode returns a
//! "not yet supported" error naming the opcode, so firmware never silently
//! misbehaves. Full decoding is tracked in `plan/units/mcu-vsm.md`.

use crate::{ClockedDevice, PinBus, Result, VsmError};

pub const FLASH_BYTES: usize = 32 * 1024;

pub struct Atmega328p {
    flash: Vec<u16>,
    pc: u16,
    clock_hz: u64,
    cycles: u64,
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
        let mut flash = vec![0xFFFF; FLASH_BYTES / 2];
        for (w, chunk) in flash.iter_mut().zip(image.chunks(2)) {
            let lo = chunk.first().copied().unwrap_or(0xFF);
            let hi = chunk.get(1).copied().unwrap_or(0xFF);
            *w = u16::from_le_bytes([lo, hi]);
        }
        Ok(Self {
            flash,
            pc: 0,
            clock_hz,
            cycles: 0,
        })
    }

    pub fn pc(&self) -> u16 {
        self.pc
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    fn words(&self) -> u16 {
        u16::try_from(self.flash.len()).unwrap_or(u16::MAX)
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
        self.pc = 0;
        self.cycles = 0;
    }

    fn step(&mut self, _pins: &mut dyn PinBus) -> Result<u32> {
        let op = self
            .flash
            .get(usize::from(self.pc))
            .copied()
            .ok_or_else(|| VsmError::BusFault {
                address: u32::from(self.pc) * 2,
                message: "PC outside flash".into(),
            })?;
        let words = self.words();
        let cycles = if op == 0x0000 {
            self.pc = (self.pc + 1) % words;
            1
        } else if op & 0xF000 == 0xC000 {
            // RJMP k: PC <- PC + k + 1, k is a signed 12-bit word offset.
            let k = i32::from((op & 0x0FFF) as i16) - if op & 0x0800 != 0 { 0x1000 } else { 0 };
            let target = (i32::from(self.pc) + k + 1).rem_euclid(i32::from(words));
            self.pc = u16::try_from(target).unwrap_or(0);
            2
        } else {
            return Err(VsmError::Unsupported(format!(
                "AVR opcode {op:#06x} at word {:#06x}",
                self.pc
            )));
        };
        self.cycles += u64::from(cycles);
        Ok(cycles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::CoSimScheduler;
    use crate::{Logic, PinDrive, PinId, SimTime};

    struct NoPins;
    impl PinBus for NoPins {
        fn read(&self, _: PinId) -> Logic {
            Logic::Unknown
        }
        fn drive(&mut self, _: PinId, _: PinDrive) {}
        fn voltage(&self, _: PinId) -> f64 {
            0.0
        }
    }

    #[test]
    fn runs_nop_rjmp_loop_deterministically() {
        // nop; rjmp .-4 (back to nop)
        let image = [0x00, 0x00, 0xFE, 0xCF];
        let mut sched = CoSimScheduler::new();
        sched.add(Box::new(Atmega328p::new(&image, 16_000_000).unwrap()));
        sched
            .run_until(SimTime::from_seconds(1e-6).unwrap(), &mut NoPins)
            .unwrap();
        assert_eq!(sched.now(), SimTime(1_000_000));
    }

    #[test]
    fn unsupported_opcode_is_an_error() {
        let mut cpu = Atmega328p::new(&[0x0F, 0xEF], 16_000_000).unwrap(); // ldi r16, 0xFF
        let err = cpu.step(&mut NoPins).unwrap_err();
        assert!(err.to_string().starts_with("not yet supported"));
        assert!(Atmega328p::new(&vec![0; FLASH_BYTES + 1], 1).is_err());
    }
}
