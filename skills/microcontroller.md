# CircuitCraft: programming the Arduino Uno's chip (ATmega328P)

The `mcu.*` commands run an ATmega328P from AVR assembly or Intel HEX,
without a circuit: pins are digital (driven high/low, pull-up or input,
and levels applied from outside).

* `mcu.assemble {"source": "..."}` — returns `ok`, `errors` (each with
  `line` and `message`), `hex` (Intel HEX for a real board), `listing`
  and `labels`. Syntax is Atmel style: one instruction per line,
  `label:`, comments after `;`. **Code addresses are words**: labels,
  `.org`, `jmp`/`call`, and `PC` (this instruction; `rjmp PC` loops
  forever). For LPM double a label: `ldi ZL, lo8(table*2)`. Directives
  `.equ NAME = v`, `.def name = r16`, `.db`, `.dw`. Register and bit names
  are built in: `PORTB`, `DDRB`, `PINB` (I/O addresses), `EICRA`,
  `PCMSK0` (data addresses, use `sts`/`lds`), `PB5`, `DDB5`, `ISC01`,
  `INT0`, `PCIE0`, `SE`, `RAMEND`, vectors `INT0addr`, `PCI0addr`.
* `mcu.run {"source": "...", "max_cycles": 1000000, "inputs": [{"pin":
  "PD2", "at_us": 100, "level": "low"}]}` — runs from reset until a
  `break` instruction, the cycle budget, a sleep nothing can wake, or a
  fault (`stop`: `break`/`limit`/`sleep`/`fault`). Returns `registers`,
  `flags` (`ITHSVNZC`, `-` when clear), `sp`, `pc`, `ports`, `pins`
  (drives), `levels` and `changes` (every pin change with `cycle` and
  `t_us`). End test programs with `break` to stop them where you want.
* Session chip for step-by-step work: `mcu.load`, `mcu.step
  {"instructions": n}` or `{"cycles": n}`, `mcu.set_input {"pin": "PD2",
  "level": "low"|"high"|"float"}`, `mcu.state {"memory": {"from": 256,
  "count": 16}}`, `mcu.reset`. A sleeping chip with interrupts enabled
  sleeps out a `cycles` step so a later input can wake it.
* Pins: PB0..PB5 (Uno D8..D13, the LED is PB5), PC0..PC5 (A0..A5),
  PD0..PD7 (D0..D7). Modelled: every instruction with datasheet cycle
  counts, GPIO with pull-ups and PINx toggle, INT0/INT1, pin change
  interrupts, sleep. Timers, USART, ADC, EEPROM and the watchdog are not
  modelled yet: writing anything but their reset value is a
  "not yet supported" fault (so Arduino IDE sketches do not run yet).
* Check timing by counting: `dec` 1, taken branch 2, `rcall` 3, `ret` 4,
  `lds`/`sts`/`ld`/`st`/`push`/`pop` 2, `lpm` 3 cycles; at 16 MHz one
  cycle is 62.5 ns. Compare `changes` times with your count.
