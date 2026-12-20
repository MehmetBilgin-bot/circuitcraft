# Unit: mcu-vsm
Have: `ClockedDevice`, `PinBus`, `SimTime` (ps), deterministic `CoSimScheduler`, logic thresholds and drive models, Intel HEX loader, ATmega328P skeleton (NOP, RJMP).
Phase 1: full AVR instruction set, SREG, stack, GPIO ports B/C/D, Timer0/1, USART0, ADC, interrupts; ELF loader; blink and UART goldens (compare with avr-gcc-built firmware run in a permissively licensed simulator only as black box, or with hand-computed cycle counts).
Phase 2: Cortex-M3/M4 core (Thumb-2), NVIC, STM32F103/F407 GPIO, TIM, USART, ADC via `MemoryMappedPeripheral`.
