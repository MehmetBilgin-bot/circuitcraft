# Attribution

## Methodology
CircuitCraft's engineering process (layered pure-Rust core, command-based
engine, replaceable egui + wgpu UI, WebAssembly build, built-in MCP server,
agent-driven development with skill files and xtask gates) follows the
methodology of the SolidCraft project. No SolidCraft code is copied.

## Reference tools (black box only)
| Tool | Licence | How it is used |
|------|---------|----------------|
| avr8js 0.21.1 | MIT | Executed as a black box by `scripts/avr8js-crosscheck` (installed from npm into a temporary folder, never vendored) to compare timer and serial timing with our ATmega328P model. No source code copied. |
| ngspice 42 | Modified BSD | Executed as a black box by `scripts/regen-spice-goldens.sh` to produce reference numbers in `crates/spice-core/tests/golden/*.ngspice.txt`. No source code read or copied. |

## Public formats and standards implemented from their specifications
* Berkeley SPICE netlist syntax (subset) — `crates/spice-core/src/netlist.rs`
* BSIM3v3 MOSFET model: the published equations (W. Liu, X. Jin,
  J. Chen and others, *BSIM3v3.3 MOSFET Model: Users' Manual*, University of
  California, Berkeley; Y. Cheng, C. Hu, *MOSFET Modeling & BSIM3 User's
  Guide*, Kluwer, 1999) — `crates/spice-core/src/bsim3/`. The code is our own; neither Berkeley's
  C code nor a simulator's was read, and results are checked against ngspice
  run as a black box. The model cards in the tests and the example are ours.
* BSIM4 MOSFET model: the published equations (T. H. Morshed, D. D. Lu and
  others, *BSIM4v4.8.0 MOSFET Model: User's Manual*, University of
  California, Berkeley, and the manuals of the earlier versions; W. Liu,
  C. Hu, *BSIM4 and MOSFET Modeling for IC Simulation*, World Scientific,
  2011) — `crates/spice-core/src/bsim4/`. As for BSIM3v3: our own code, no C
  code read, results checked against ngspice run as a black box, and our own
  model cards.
* Intel HEX (reading and writing) — `crates/mcu-vsm/src/hex.rs`
* AVR Instruction Set Manual (Microchip DS40002198) and the ATmega328P
  datasheet (Microchip DS40002061), both public: instruction encodings,
  operand ranges, cycle counts and flag formulas
  (`crates/mcu-vsm/src/avr/instr.rs`, `avr/mod.rs`), register addresses,
  names and reset values (`avr/io.rs`), port, interrupt and sleep
  behaviour, and the timer/counter, USART, ADC, EEPROM, watchdog and
  power management chapters (`avr/timer.rs`, `usart.rs`, `adc.rs`,
  `eeprom.rs`, `wdt.rs`). The assembler syntax follows the common Atmel conventions;
  the assembler itself is our own (`avr/asm.rs`).
* ARMv7-M Architecture Reference Manual (ARM DDI 0403) and Cortex-M3
  Technical Reference Manual (ARM DDI 0337), both public: instruction
  encodings and behaviour, exceptions, system registers and cycle counts
  (`crates/mcu-vsm/src/cortex_m/`). The assembler follows ARM's unified
  syntax and the documented directives of the GNU assembler; it is our own
  code, and no assembler's or emulator's source was read.
* STM32F10x Reference Manual (ST RM0008), Programming Manual (ST PM0056) and
  STM32F103x8/xB datasheet (ST DS5319), all public: memory map, register
  names, addresses and reset values, clock tree, GPIO, AFIO and EXTI,
  timers, USARTs and ADCs
  (`crates/mcu-vsm/src/stm32f1/`).
* Tools run as black boxes to check the above, none of them part of the
  program: LLVM (Apache-2.0 with LLVM exception), microsim-arm and armagnac,
  and for the peripherals stm32-metapac and stm32f1xx-hal (both MIT OR
  Apache-2.0)
  (`scripts/cortexm-crosscheck/README.md`).
* Gerber X2 / RS-274X (The Gerber Layer Format Specification, Ucamco,
  revision 2023.08, published free of charge) — `crates/pcb-geom/src/export.rs`
* Excellon drill format (the publicly documented NC drill subset: M48
  header, METRIC, tool table, G05, decimal coordinates) —
  `crates/pcb-geom/src/export.rs`
* IPC-2581 revision C (the XML schema `IPC-2581C.xsd`, namespace
  `http://webstds.ipc.org/2581`, published by the IPC for implementers; the
  order of a component's turn and mirror from section 3.3 of the standard's
  public draft) — `crates/pcb-geom/src/ipc2581.rs`. The schema itself is not
  in this repository. The consortium's public revision C test cases were
  measured to confirm that order; nothing from them is copied.
* ZIP archive (PKWARE APPNOTE.TXT, stored/deflate entries, CRC-32) —
  `crates/engine/src/zip.rs`; deflate itself comes from `miniz_oxide`.
* The stroke font for silkscreen references (`crates/pcb-geom/src/font.rs`)
  is CircuitCraft's own 4×6 grid design.
* Polygon boolean operations for copper pours use the `i_overlay` crate
  (MIT OR Apache-2.0), see the dependency list.
* JSON-RPC 2.0 and the Model Context Protocol — `crates/mcp`
* PDF (ISO 32000-1:2008, the PDF 1.7 specification Adobe publishes free of
  charge; PDF 1.4 subset with the standard Type 1 fonts, no embedded font
  files) — `crates/engine/src/pdf.rs`. The advance widths of the eight
  glyphs used to compose Ğ ğ İ Ş ş come from Adobe's published metrics for
  the standard fonts.
* CSV (RFC 4180) — `crates/engine/src/bom.rs`
* ISO 216 sheet sizes and ISO 5457 / ISO 7200 style frames and title blocks
  (dimensions only) — `crates/engine/src/layout.rs`
* Package outline names and nominal dimensions: EIA chip size codes
  (0402 … 2512), JEDEC outline names (DO-35, DO-41, TO-92, TO-220, SOT-23,
  SOT-223, SOD-123, DIP, SOIC) and the 2.54 / 1.27 mm lead pitches. The
  footprints in `crates/pcb-geom/src/footprint.rs` are computed from these
  nominal sizes with CircuitCraft's own land rules; no footprint library
  is copied. The default pinouts in `crates/engine/src/pcb.rs` are the
  common industry ones (TO-92 E-B-C, single op-amp DIP-8 2/3/6/7/4,
  dual op-amp DIP-8 1/2/3/8/4).
* Typical figures of the op-amp types in `crates/engine/src/opamp.rs`
  (gain, bandwidth, slew rate, bias current, output range, current limit,
  supply current, noise) are single numbers read from the makers' public
  datasheets: LM741, LM358, TL072 and NE5532 (Texas Instruments), MCP6002
  (Microchip). No vendor SPICE model was used or read; values a datasheet
  does not give are marked as estimates in the source.
* SplitMix64 (G. Steele, D. Lea, C. Flood, OOPSLA 2014; public-domain
  description by S. Vigna) — the Monte Carlo generator in
  `crates/engine/src/commands/monte_carlo.rs`.

## Textbook algorithms
Modified Nodal Analysis, companion models for trapezoidal / backward-Euler
integration, Gaussian elimination with partial pivoting and union-find are
standard textbook material, implemented from first principles.

## Dependencies
See `THIRD-PARTY-LICENSES.txt` (generated and checked by
`cargo xtask licences --check`).
