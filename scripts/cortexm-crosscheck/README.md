# Cross-checks of the Cortex-M3 model

Each compares our model with something written by others and used as a black
box.

| Check | Against |
|-------|---------|
| `cargo run --release --bin instructions -- 6000` | random instructions, one at a time, in [microsim-arm](https://crates.io/crates/microsim-arm) (MIT OR Apache-2.0): registers, flags, SRAM, faults |
| `cargo run --release --bin exceptions -- 8000` | random programs that pend, mask, prioritise and nest exceptions, in the same emulator: the log each handler writes, with registers and SRAM |
| `./assembler.py` | the bytes LLVM's assembler makes of `testdata/syntax.s` (`cargo test` compares them with ours) |
| `firmware/build.sh` | a program compiled by rustc for `thumbv7m-none-eabi`; `cargo test` runs it and compares the results with the same code on the host |
| `cargo run --release --bin registers` | the chip description in [stm32-metapac](https://crates.io/crates/stm32-metapac) (MIT OR Apache-2.0): addresses, places of the fields, interrupt numbers, and the pins of the timers and serial ports over all remappings |
| `hal/build.sh` | a program written with [stm32f1xx-hal](https://crates.io/crates/stm32f1xx-hal) (MIT OR Apache-2.0), which knows the chip and not our model: PWM, a timer interrupt, measuring a frequency, an encoder, the serial port, the converter with its temperature and reference channels, at 72 MHz. The runner puts known signals on the pins and compares what the program prints |

The first two take a second number, the seed. Each run takes less than a
minute; the last ones covered 40 million instructions and 920 000 exceptions.

The three differences `registers` reports are the serial ports' BRR, which it
has as one field and we as the manual's two.

Known differences: microsim-arm refuses STREXB and STREXH after an LDREX of
another size, which the manual calls UNPREDICTABLE (ours stores); it starts
with LR at 0, where the manual says 0xFFFFFFFF; and it panics on a few forms,
such as MOVT to LR, which are counted and skipped. Cycle counts are not
compared: its core is a Cortex-M4 with the flash of one particular chip.
