---
name: circuitcraft-mcu-vsm
description: Clock synchronisation and hybrid analog-digital bridge rules for CircuitCraft MCU co-simulation.
---

# MCU co-simulation

- Time is integer picoseconds (`SimTime`); never accumulate float seconds.
- Every digital model implements `ClockedDevice`; `step` executes ≥ 1 cycle,
  is deterministic and never blocks. Unknown opcodes/registers return
  `VsmError::Unsupported` naming the opcode and address.
- `CoSimScheduler` orders devices by (next time, registration index); ties
  are deterministic. The analog solver calls `run_until(t)` once per accepted
  step and must place breakpoints at pin-change times reported by devices
  (planned: `next_event()` hint).
- Analog → digital: classify node voltage with `bridge::Thresholds`
  (unknown between thresholds). Digital → analog: stamp the Thevenin pair
  from `bridge::DriveModel` (HighZ = no stamp). Never read pixels or meshes.
- Firmware loaders (`hex`, ELF later) treat input as hostile: checksums,
  bounds, size limits, regression tests for every rejected case.
- Phase 1: ATmega328P (16 MHz, GPIO, Timer0/1, USART, ADC). Phase 2:
  Cortex-M3/M4 (STM32F103, STM32F407) peripherals via
  `cortex_m::MemoryMappedPeripheral`. Register behaviour comes from public
  datasheets/reference manuals only.
