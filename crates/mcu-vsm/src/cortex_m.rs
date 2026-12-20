//! Phase 2 architecture (ARM Cortex-M3/M4, STM32F103 / STM32F407).
//!
//! Peripherals (GPIO, timers, USART, ADC, NVIC) are modelled as memory-mapped
//! blocks advanced by the CPU clock; they reach pins through [`crate::PinBus`]
//! and raise interrupts through the return value of `tick`. No CPU core exists
//! yet; this module fixes the interface so AVR work does not paint us into a
//! corner.

use crate::{PinBus, Result};

/// Interrupt request line number (NVIC IRQn).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Irq(pub u16);

pub trait MemoryMappedPeripheral {
    fn name(&self) -> &str;
    /// Base address and size of the register block.
    fn region(&self) -> (u32, u32);
    fn read32(&mut self, offset: u32) -> Result<u32>;
    fn write32(&mut self, offset: u32, value: u32) -> Result<()>;
    /// Advances the peripheral by `cycles` bus clocks; returns pending IRQs.
    fn tick(&mut self, cycles: u32, pins: &mut dyn PinBus) -> Result<Vec<Irq>>;
}
