# CircuitCraft: programming microcontrollers (ATmega328P, STM32F103C8)

The `mcu.*` commands run a chip from assembly or Intel HEX. `"chip"` in
`mcu.assemble`, `disassemble`, `run` and `load` selects it: `"atmega328p"`
(the Arduino Uno's, the default) or `"stm32f103c8"` (ARM Cortex-M3, the
"Blue Pill" board's; see the end). `step`, `set_input`, `state` and `reset`
work on the chip loaded last.

## ATmega328P
Alone (`mcu.run`, `mcu.load`) its pins are digital: driven high/low,
pull-up or input, with levels applied from outside. As a part on the
schematic (kind `arduino_uno`) it runs together with the circuit.

* In a circuit: `schematic.add_component {"kind": "arduino_uno"}`, wire
  pins by name (`U1.D13`, `U1.A0`, `U1.5V`, `U1.3V3`; `U1.GND` must be
  connected), then `mcu.flash {"ref": "U1", "source": "..."}` (or
  `"hex"`, or `"erase": true`). `mcu.read_program {"ref": "U1"}` returns
  it. `sim.run_tran` answers with `mcu.U1` (`serial`, `level` of the D13
  LED, `pins`, `cycles`, `sleeping`) and pin currents `i(u1.d13)`,
  positive out of the pin. `sim.live_start`/`live_advance` report the
  same as an indicator; `mcu.serial_send {"ref": "U1", "text": "..."}`
  sends to the live board. In `sim.run_op`, `run_dc` and `run_ac` the
  chip is held in reset (pins are inputs). An output pin is 25 ohm to
  5 V or GND, a pull-up 35 kohm. Example: `uno_panel`.

* `mcu.assemble {"source": "..."}` — returns `ok`, `errors` (each with
  `line` and `message`), `hex` (Intel HEX for a real board), `listing`
  and `labels`. Syntax is Atmel style: one instruction per line,
  `label:`, comments after `;`. **Code addresses are words**: labels,
  `.org`, `jmp`/`call`, and `PC` (this instruction; `rjmp PC` loops
  forever). For LPM double a label: `ldi ZL, lo8(table*2)`. Directives
  `.equ NAME = v`, `.def name = r16`, `.db`, `.dw`. Register and bit names
  are built in: `PORTB`, `DDRB`, `PINB` (I/O addresses), `EICRA`,
  `PCMSK0` (data addresses, use `sts`/`lds`), `PB5`, `DDB5`, `ISC01`,
  `INT0`, `PCIE0`, `SE`, `RAMEND`, `E2END`, every peripheral bit
  (`WGM12`, `CS10`, `OCIE1A`, `TXEN0`, `UDRE0`, `REFS0`, `ADSC`, `EEMPE`,
  `WDIE` …), 16-bit names (`TCNT1`, `OCR1A`, `ICR1`, `UBRR0`, `ADC`,
  `EEAR`) and vectors (`INT0addr`, `PCI0addr`, `OC1Aaddr`, `OVF0addr`,
  `URXCaddr`, `ADCCaddr`, `WDTaddr` …).
* `mcu.run {"source": "...", "max_cycles": 1000000, "inputs": [{"pin":
  "PD2", "at_us": 100, "level": "low"}, {"pin": "PC0", "at_us": 0,
  "volts": 2.5}, {"at_us": 500, "serial": "hi\n"}]}` — runs from reset until a
  `break` instruction, the cycle budget, a sleep nothing can wake, or a
  fault (`stop`: `break`/`limit`/`sleep`/`fault`). Returns `registers`,
  `flags` (`ITHSVNZC`, `-` when clear), `sp`, `pc`, `ports`, `pins`
  (drives), `levels` and `changes` (every pin change with `cycle` and
  `t_us`), plus `serial` (text the USART sent), `usart` (`baud`, `tx`,
  `rx`, `sent`, `waiting`), `adc` (last result), `pwm` (`pin`, `hz`,
  `duty`), `timers` (`name`, `mode`, `divisor`, `external_clock`, `tcnt`,
  `top`), `sleep_mode`, `resets` (watchdog resets) and `inputs`. Add
  `"eeprom": {"from": 0, "count": 16}` for an EEPROM window. End test
  programs with `break` to stop them where you want.
* Session chip for step-by-step work: `mcu.load`, `mcu.step
  {"instructions": n}` or `{"cycles": n}`, `mcu.set_input {"pin": "PD2",
  "level": "low"|"high"|"float"}` or `{"pin": "PC0", "volts": 3.3}`,
  `mcu.serial_send {"text": "..."}` (bytes wait until the program
  enables the receiver; they arrive back to back at the set baud rate),
  `mcu.state {"memory": {"from": 256, "count": 16}}`, `mcu.reset`. A
  sleeping chip with interrupts enabled sleeps out a `cycles` step so a
  later input can wake it; while a timer, the USART, the ADC or the
  watchdog is busy, time passes in sleep and their events wake it.
* Pins: PB0..PB5 (Uno D8..D13, the LED is PB5), PC0..PC5 (A0..A5),
  PD0..PD7 (D0..D7). Modelled: every instruction with datasheet cycle
  counts, GPIO with pull-ups and PINx toggle, INT0/INT1, pin change
  interrupts, Timer0/1/2 (normal, CTC, fast/phase-correct PWM, input
  capture, external clock), USART (asynchronous, 5–8 bits, parity, 1–2
  stop bits), ADC (AVCC and 1.1 V references, free running and
  auto-trigger), EEPROM, watchdog, every sleep mode with its wake-up
  delay. SPI, TWI (I2C), the analog comparator, CLKPR and SPM are not
  modelled: writing anything but their reset value is a "not yet
  supported" fault. A floating analog input reads VCC/2 (512).
* Check peripheral timing with the datasheet formulas: timer period
  (OCR+1)·prescaler cycles in CTC; fast PWM frequency 16 MHz / prescaler
  / 256 and duty (OCR+1)/256; baud 16 MHz / (16·(UBRR+1)); ADC result
  floor(V·1024/Vref), a conversion 13 ADC clocks (25 for the first).
* Check timing by counting: `dec` 1, taken branch 2, `rcall` 3, `ret` 4,
  `lds`/`sts`/`ld`/`st`/`push`/`pop` 2, `lpm` 3 cycles; at 16 MHz one
  cycle is 62.5 ns. Compare `changes` times with your count.

## STM32F103C8 (Cortex-M3)
* Pins PA0..PA15, PB0..PB15, PC13..PC15; the board's LED is on PC13 and
  lights when the pin is **low**. Logic is 3.3 V.
* In a circuit it is the part `blue_pill`, used as the Arduino Uno above:
  wire `U1.PA0`, `U1.PC13`, `U1.3V3`, `U1.5V` and always `U1.GND`, then
  `mcu.flash {"ref": "U1", "source": "..."}` with ARM assembly. PB2, PA13,
  PA14, RESET and VBAT are not on the part. An output pin is 50 ohm to 3.3 V
  or GND, a pull 40 kohm. The report `mcu.U1` has besides the Uno's fields
  `serials` (text by port), `clock_hz`, `notes` (slips of the program) and
  `beyond` (`pin`, `volts`, `limit`): PA0..PA7, PB0, PB1, PB5 and
  PC13..PC15 take at most 3.6 V, the others 5.5 V. RX pins read real bits
  from the circuit, so two boards can talk over a wire; `mcu.serial_send
  {"ref": "U1", "text": "...", "port": 2}` sends to a live board. A run is
  at most 20 s. Example: `blue_pill_panel`.
* `mcu.run {"chip": "stm32f103c8", "source": "...", "max_cycles": 1000000}`.
  Source is ARM unified syntax with GNU directives: comments after `@` or
  `//`, `ldr r0, =value`, `.word`, `.byte`, `.asciz`, `.space`, `.align`,
  `.equ`, `.ltorg`, `.bss`, `.thumb_func`, local labels `1:` / `1b` / `1f`.
  Labels are byte addresses. Register names of the reference manual are built
  in (`RCC_APB2ENR`, `GPIOC_CRH`, `GPIOA_BASE`, `GPIOx_ODR`, `EXTI_PR`,
  `STK_CTRL`, `NVIC_ISER0`, bits such as `RCC_APB2ENR_IOPCEN`,
  `EXTI0_IRQn`), and `_estack` is the end of the SRAM.
* A program starts with its **vector table**: `.word _estack, main`, then a
  word per exception (15 = SysTick, 16 + n = interrupt n). Put `.thumb_func`
  before each label that goes into the table.
* The chip starts at 8 MHz (HSI); the program itself sets up the crystal, the
  PLL and the wait states for 72 MHz, and turns on each peripheral's clock
  in `RCC_APB2ENR` before using it (without it writes are lost, and `notes`
  says so). `clock_hz` and `clocks` report the present speeds.
* State: `pc`, `registers` (16), `flags` (`NZCVQ`), `msp`, `psp`, `ports`
  (`crl`, `crh`, `odr`, `idr`), `clocks`, `interrupts` (`running`, `active`,
  `pending`, `enabled`), `systick`, `notes`. `memory` reads the flash
  (0x08000000) and the SRAM (0x20000000). `bkpt` stops a run.
* Modelled: every Cortex-M3 instruction, exceptions with priorities, SysTick,
  clocks, GPIO, AFIO and EXTI, TIM1 to TIM4, USART1 to USART3, ADC1 and
  ADC2. SPI, I2C, DMA, watchdogs, stop modes and flash writing stop the program with a message that names them. A fault
  stops the program instead of entering HardFault. Cycle counts are the
  manual's for memory without wait states, so at 72 MHz real code from flash
  is somewhat slower; SysTick periods are exact.
* **Timers**: up, down and center counting, PWM and compare outputs, one
  pulse, capture with filter, PWM input, encoder, timers that drive each
  other, TIM1's complementary outputs with dead time and break. `timers`
  lists those whose clock is on. `pwm` lists the waves with `signal`, `hz`
  and `duty`; `blocked` says why one does not reach its pin: `pin_mode` (set
  the pin to alternate function output, 0xB in `GPIOx_CRL`/`CRH`),
  `main_output` (TIM1 needs `TIM_BDTR_MOE`) or `no_pin`. PSC and preloaded
  registers act at the next update: write `TIM_EGR_UG` to load them at once,
  then clear `TIMx_SR`, because UG sets the flag too.
* **Serial**: `serial` is the text of the port the program turned on first
  (`usart` is its state), `serials` the new text of every port and `usarts`
  those that are on. `mcu.serial_send` and `serial` inputs of `mcu.run` go to
  that port, or to `port` 1 to 3. TX pins (PA9, PA2, PB10) must be alternate
  function outputs. BRR = bus clock / baud rate (833 for 9600 at 8 MHz).
* **ADC**: channels 0 to 7 are PA0 to PA7, 8 and 9 PB0 and PB1, 16 the
  temperature sensor (25 °C), 17 the 1.2 V reference. A pin at V volts gives
  floor(4096 V / 3.3), at most 4095. `ADON` first wakes the converter, a
  second write or `SWSTART` with `EXTTRIG` and `EXTSEL` = 7 converts. Its
  clock must not pass 14 MHz (`RCC_CFGR_ADCPRE`). `adcs` has the last result.
* Blocks have a `_BASE` and offsets that fit any of them:
  `ldr r5, =TIM3_BASE`, `str r1, [r5, #TIMx_ARR]`; likewise `USARTx_` and
  `ADCx_`. The vector of interrupt n is reached with
  `.space (14 + TIM2_IRQn) * 4` after `.word _estack, main`.
* One answer lists at most 1000 pin changes and counts the rest in
  `changes_dropped`; a PWM wave fills that fast, so step in shorter pieces.
* Tested programs: guide exercises 38 to 40 (`docs/tr/BASLANGIC.md`).
