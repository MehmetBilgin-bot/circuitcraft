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
- Two chips share the `Processor` trait: `avr` (ATmega328P) and `stm32f1`
  (STM32F103C8) on `cortex_m::Core`. The core knows no chip: everything
  outside it is a `cortex_m::System` (loads, stores, interrupt lines).
  Register behaviour comes from public datasheets/reference manuals only.
- A new STM32 peripheral: names, addresses and reset values in
  `stm32f1/io.rs`, its clock-enable bit in the bus of `stm32f1/mod.rs`, and
  a fault that names whatever part of it is not modelled. Never read or run
  GPL emulators or assemblers (QEMU, Unicorn, Keystone, GNU as); the
  permissive black boxes are in `scripts/cortexm-crosscheck/README.md`.
