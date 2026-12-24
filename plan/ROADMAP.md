# Roadmap: professional use

CircuitCraft started as a teaching tool. From round 10 it is also aimed at
professional (industry) use. This page ranks the work that gap needs. Each
item ships with ngspice goldens or exact-geometry tests, like everything
else here.

## Done (round 10)
* Linear controlled sources E/G/F/H in the solver (.op/.dc/.tran/.ac).
* Op-amp (finite-gain VCVS), VCVS and VCCS schematic parts.
* SPICE interchange:
  * `document.export_spice` / `document.import_spice`;
  * `.cir/.sp/.spi/.spice/.net/.ckt` paths in `document.save` / `document.open`;
  * every golden netlist re-imports and reproduces ngspice.

## Done (round 11)
* Part library panel (categories, search, symbol preview) and a placement
  tool: the part follows the pointer, a click places it, `R` rotates, `Esc`
  ends (D17). Placement takes position and rotation in one undoable
  `schematic.add_component` call.

## Done (round 12)
* Error-controlled transient step (truncation error on capacitors and
  inductors, interpolation error on node voltages) with a `reltol` option
  (D18): 7–50× smaller error on the existing goldens for 1–4 % more points.
* Sparse LU with Markowitz ordering above 100 unknowns (10 000 unknowns in
  about 0.3 s).

## Done (round 13)
* Initial conditions (D19): capacitor/inductor `IC=`, `.ic` node voltages and
  `uic`, from SPICE decks, `sim.run_tran` (`uic`, `ic`), the inspector and a
  UIC checkbox; a "charged capacitor discharging" example. Four new ngspice
  goldens.

## Done (round 14)
* Professional look (D20): light and dark palettes, menu bar with shortcuts,
  grouped toolbar, status bar with cursor/zone/zoom, output panel, and the
  schematic on an ISO-style drawing sheet with zones and a title block.

## Done (round 15)
* Temperature (D21): `.temp` / `tnom`, resistor TC1/TC2, the SPICE diode
  `IS(T)` law with XTI/EG, `.dc temp` sweeps; a `temp` parameter on every
  analysis, a toolbar field and a diode-thermometer example. Four new ngspice
  goldens.

## Done (round 16)
* Sparse pivot-order reuse (D22): Newton iterations, time steps, sweep points
  and AC frequencies refactor with the first pivot order; about 5x faster on
  a 6 000-unknown transient.

## Done (round 17)
* Diode junction model (D23): series resistance RS, depletion capacitance
  CJO/VJ/M/FC and transit time TT in `.op`/`.dc`/`.tran`/`.ac`, with the
  VJ/CJO temperature law; a reverse-recovery example; four ngspice goldens.
  The stop-time field now takes SI values (`150n`, `5m`).

## Done (round 18)
* Reverse breakdown BV/IBV (D24) with breakdown-aware Newton limiting, a
  zener part with its own symbol, a zener regulator example; five ngspice
  goldens (sweep, clipper transient, 85 °C op point, breakdown AC,
  regulator).

## Done (round 19)
* Gummel-Poon BJT, NPN and PNP (D25): Early effect, high injection,
  leakage, RB/RC/RE, junction and transit-time charges, temperature;
  `npn`/`pnp` parts with C/B/E pins, a common-emitter amplifier example;
  seven ngspice goldens (output and Gummel curves, PNP bias, CE AC gain,
  saturating switch, 85 °C bias, amplifier transient).

## Done (round 20)
* MOSFET level 1, NMOS and PMOS (D26): Shichman-Hodges with body effect,
  Meyer gate capacitances, overlap and bulk junction capacitances,
  temperature; `nmos`/`pmos` parts, a CMOS inverter example; nine ngspice
  goldens (output/transfer curves, PMOS bias, CMOS inverter DC and
  switching, CS amplifier AC, gate capacitance, 100 °C bias).

## Done (round 21)
* Subcircuits (D27): `.subckt`/`.ends` and `X` instances, flattened with
  ngspice-style names, local models, hostile-input limits; schematic
  blocks whose pins come from a user-supplied model text stored in the
  document (model window, library section, inspector model switch),
  hierarchical SPICE export/import, an op-amp bandwidth example with its
  own macro model; five ngspice goldens.

## Done (round 22)
* Netlist parameters (D28): `.param`, subcircuit `PARAMS:` and instance
  values, `{expr}`/`'expr'` in element, model and analysis cards, with
  ngspice-compatible precedence and scoping; subcircuit blocks expose
  their parameters in the inspector and commands; parametrised RC
  low-pass example; four ngspice goldens.

## Done (round 23)
* Behavioural sources (D29): `B` sources with `V=`/`I=` expressions of
  node voltages, source currents, time and temperature; `E`/`G`
  `VALUE=`; `POLY(n)` for `E`/`G`/`F`/`H`; `.func` user functions;
  exact slopes for Newton and AC; ngspice power rules; AM modulator
  example with a multiplier block; six ngspice goldens.

## Done (round 24)
* Behavioural source parts (D30): voltage and current parts whose value
  is an expression, expression field in the inspector, net names editable
  on wires (`schematic.label_wire`); decks with top-level B, POLY and F/H
  sources import; soft limiter example.

## Done (round 25)
* `.include` / `.lib` sections in decks opened from a file, limited to
  the deck's folder (D31); blocks keep only the definitions they use;
  exact SI prefixes and readable imported values; zener corner deck
  (exercise 16).

## Done (round 26)
* Parameter sweeps (D32): `sim.step` over a part's value, a parameter or
  the temperature for op/tran/AC/DC with curve families in the plots;
  resistor `.dc` sweeps; Simulation → Parameter sweep… window;
  exercise 17.

## Done (round 27)
* Four-pin MOSFET parts `nmos4`/`pmos4` with a bulk pin (D33); decks
  with a separate bulk import; body-effect example (exercise 18).

## Done (round 28)
* MOSFET level 3 (D34): short-channel, velocity saturation, channel
  length modulation, weak inversion; `RSH`/`NRD`/`NRS`; exact AD
  derivatives; p-channel threshold temperature fix; short-channel
  example (exercise 19); six new goldens.

## Done (round 30)
* Power ports (VCC, +5V, +3V3, ±12V) and net labels that join nets by
  name, ground by `GND`/`0`, wire labels that join, `unused_label` ERC
  (D37); system Open / Save as dialogs on the desktop with Save to the
  current file; split ±12 V supply example and guide exercise.

## Done (round 31)
* Printing and PDF export of the schematic sheet at true scale with the
  bill of materials, Print through the system PDF viewer, bill of
  materials window with CSV (D38); sheet geometry shared by screen and
  paper.

## Done (round 32)
* Switches, push button, changeover switch, voltage- and current-
  controlled switches (SPICE `S`/`W` with hysteresis), relay, fuse
  (I²t), incandescent lamp (thermal filament) and DC motor (speed in
  rpm), each from a rating such as `5V`, `1A` or `12V 5W` (D39); switch
  events located in time; relay and lamp example (exercise 20); six new
  goldens.

## Done (round 33)
* Live simulation (D40): resumable transient segments, `sim.live_*`
  commands and `schematic.toggle`; LEDs and lamps glow, relays pull in,
  fuses melt, motors turn on the sheet while switches and push buttons
  are clicked; speed 1:1 … 1:1000; live net voltages and scope; examples
  menu by topic; live panel example (exercise 21).

## Done (round 34)
* Footprints and placement (D41): a parametric footprint library (chips,
  axial, radial, DO, SOD, LEDs, TO-92, TO-220, SOT-23/223, DIP, SOIC,
  headers, terminals, tactile switch, relay) with default footprints and
  pinouts per part kind; schematic → board update that keeps placed
  parts; layout like the schematic without overlaps; drag, turn, flip and
  nudge parts; board size; ratsnest; overlap and off-board DRC; footprint
  column in the BOM; guide exercise 22.

## Done (round 35)
* Exact copper geometry, connectivity-aware ratsnest and a full DRC
  (shorts, clearance, board edge, annular ring, trace width) with located
  markers (D42); board design rules and trace/via defaults.
* Traces and vias: drawing by hand (45° corners, layer change with a via),
  deleting, routing one connection, and a deterministic A* autorouter with
  T-junctions; 8 new commands (62); every example board autoroutes cleanly;
  guide exercise 23.

## Done (round 36)
* Copper pours with exact fills, clearances and thermal reliefs, refilled
  after every board change (D43).
* Fabrication output: Gerber X2 copper, solder mask, silkscreen (with
  references) and outline, Excellon drill file, all in one ZIP from
  `pcb.export_fab` or File → Fabrication files (Gerber)…; 3 new commands
  (65); guide exercise 24.

## Done (round 37)
* ATmega328P core: the whole instruction set with datasheet cycle counts
  and flags, GPIO, external and pin change interrupts, sleep (D44).
* A built-in AVR assembler and disassembler, Intel HEX in and out.
* 8 `mcu.*` commands (73); a Microcontroller tab to write, step and run
  programs with the registers and Uno pins in view; guide exercise 25.

## Done (round 38)
* ATmega328P peripherals: Timer0/1/2 with PWM and input capture, USART,
  ADC, EEPROM, watchdog, every sleep mode (D45); timing cross-checked
  against avr8js run as a black box.
* `mcu.serial_send` (74 commands); analog pin voltages and serial text as
  run inputs; serial monitor, A0–A5 sliders, PWM and timer lists and
  Open HEX… in the Microcontroller tab; guide exercise 26. A HEX built
  by the Arduino IDE (avr-gcc) is not tested yet: the toolchain is GPL.

## Done (round 39)
* Arduino Uno part on the schematic (D46): the solver and the processor
  run side by side in transient and live simulation; `mcu.flash` and
  `mcu.read_program` (76 commands), `uno_panel` example (23), board LED,
  program and serial monitor in the inspector, shield footprint; guide
  exercise 27.

## Done (round 40)
* Realistic op-amp (D47): `opamp_real` with supply pins, gain-bandwidth,
  slew rate, output swing, current limit, offset, bias and noise; types
  LM741, LM358, TL072, NE5532 and MCP6002.
* Noise analysis `.noise` / `sim.run_noise` with thermal, shot and 1/f
  noise and each part's share; Noise tab.
* Monte Carlo `sim.monte_carlo` (78 commands): part tolerances, yield,
  histogram, sensitivity and curve bands; Monte Carlo tab.
* Pseudo-transient continuation as a last operating-point fallback; three
  examples (26), guide exercises 28–30, six goldens.

## Done (round 41)
* BSIM3v3 MOSFET model (D48): `LEVEL` 8/49, versions 3.1 to 3.3, CAPMOD
  0–3, MOBMOD 1–3, NOIMOD 1–4, binning, junctions, in every analysis.
* Foundry `.model` cards stored in the document and named by MOSFET parts:
  `schematic.define_mosfet_model` / `list_mosfet_models` /
  `remove_mosfet_model` (81 commands), model window, library and inspector;
  SPICE import and export.
* `mos_model_card` example (27), guide exercise 31, nine goldens.

## Done (round 42)
* Hierarchical sheets (D49): a block opens its own schematic sheet, drawn
  once and placed any number of times, up to 16 levels deep; sheet ports are
  its pins; parts and nets inside are called by path (`SH1.R1`) in every
  analysis, the live run, ERC, BOM, board and SPICE export; one PDF page per
  sheet.
* `schematic.add_sheet` / `make_sheet` / `rename_sheet` / `remove_sheet` /
  `list_sheets` (86 commands) and a `sheet` parameter on the schematic
  commands.
* UI: double click opens a block, path bar with the sheet's other places,
  sheet from the selection (Ctrl+G), sheet list in the tree, a part picked on
  the board opens its sheet. The Bode tab got signal toggles and leaves out
  nets without a small signal.
* `sheet_filter` example (28), guide exercise 32, one golden.

## Done (round 43)
* BSIM4 MOSFET model (D50): `LEVEL` 14/54, versions 4.0 to 4.8: channel,
  gate tunnelling, gate-induced leakage, stress and well edge, fingers and
  shared diffusions, asymmetric junctions with breakdown and traps, gate and
  substrate networks, CAPMOD 0–2, FNOIMOD 0/1, binning, in every analysis.
* Stored model cards, inspector, SPICE import and export take it; parts of a
  BSIM4 model accept the layout parameters (`nf`, `sa`, `sb` …).
* `mos_leakage` example (29), guide exercise 33, ten goldens.

## Done (round 44)
* Buses (D51): several nets in one thick line, named `D[0..7]`,
  `SCK,MOSI,MISO` or both; bus entries lead single wires to its lines; a
  sheet port with a bus name is one block pin for all lines; wires between
  bus pins join line by line. PDF and PNG output draw them, ERC finds
  drawing slips.
* `schematic.add_bus` / `shape_bus` / `connect_bus` / `list_buses` (90
  commands); a sheet made of parts on a bus gets a bus port.
* UI: bus tool (B), wires that end on a bus place their entry, points to
  drag, line lists and choosers in the inspector, one switch per bus in the
  plots.
* `uno_bus_dac` example (30), guide exercise 34.

## Done (round 45)
* Own values of a block (D52): a part may have another value, waveform,
  parameters, footprint or program in one place of its sheet; the drawing
  stays shared. Every analysis, the live run, BOM, board, SPICE export and the
  PDF see each place with its values.
* A path in `schematic.set_value`, `set_footprint`, `toggle` and `mcu.flash`
  means that place alone; `schematic.list_own_values` / `clear_own_values`
  (92 commands).
* UI: "everywhere / only SH2" in the inspector, own values underlined on the
  sheet, a list with the block.
* `filter_bank` example (31), guide exercise 35, one golden.

## Done (round 46)
* SPICE export keeps the sheets (D53): one `.subckt` per sheet, an `X` card
  per block, own values as `params:`; the expanded deck on request
  (`document.export_spice {"flat": true}`, also with `path`).
* UI: File → SPICE netlist… shows, copies and saves the deck in both forms.
* Decks with sheets open again; nets only an expression reads survive import.
* Guide exercise 36, two goldens.

## Done (round 47)
* The whole board as one IPC-2581 revision C file (D54):
  `pcb.export_ipc2581` (93 commands) and File → Board file (IPC-2581)…, with
  stackup, copper and nets, paste, holes, packages, part positions, netlist
  and parts list; checked against the official schema and the Gerber output.
* Guide exercise 37.

## Done (round 48)
* STM32F103C8, the "Blue Pill" board's chip (D55), part 1: the Cortex-M3
  core with its interrupts and SysTick, the clock tree to 72 MHz, GPIO and
  external interrupts, an assembler and disassembler.
* `chip` in `mcu.assemble`, `disassemble`, `run` and `load` (still 93
  commands); a chip selector on the Microcontroller tab, three examples.
* Guide exercise 38.

## Done (round 49)
* STM32F103C8, part 2 (D56): timers TIM1 to TIM4 with PWM, capture, encoder
  and dead time, USART1 to USART3 with the serial monitor, ADC1 and ADC2.
* The state of `mcu.*` has them (still 93 commands); three examples more.
* Guide exercise 39.

## Done (round 50)
* "Blue Pill" board (STM32F103C8) as a part (D57): its program runs with the
  circuit in transient and live simulation as the Arduino Uno's does; pins
  with the datasheet's resistances, warnings for voltages a pin does not take.
* The same commands take it (still 93); example `blue_pill_panel` (32).
* Guide exercise 40.

## Done (round 51)
* Distortion analysis (D58): `sim.run_fourier` (94 commands) and `.four`
  cards: harmonics and total harmonic distortion of the steady state, which
  the program waits for itself; checked against ngspice's `fourier`.
* THD against a part's value, the temperature or a source's amplitude or
  frequency in `sim.step`; Distortion tab and settings window.
* `class_ab_stage` example (33), guide exercise 41, four goldens.

## Done (round 52)
* Measurement scripts (D59): `sim.measure` and `sim.set_measure_script`
  (96 commands) run analysis cards with `.meas` statements: rise time, delay,
  overshoot, settling, corner frequency, phase margin, power, noise,
  distortion, with limits that pass or fail. Results may use earlier results.
* The same script in the parameter sweep and in Monte Carlo (yield against
  the script's limits), and `circuitcraft-cli measure` with an exit code.
* Measurements tab with templates and the measured points on the curve;
  `filter_spec` example; six goldens against ngspice (122); exercise 42.

## Done (round 53)
* The window stays usable during long simulations (D60): analyses run beside
  it with progress, remaining time and a Stop button (Shift+F5); an edit of
  the circuit ends the run of the old one.
* Live simulation of a fast circuit keeps the frame rate and tells how far it
  falls behind (`max_steps` of `sim.live_advance`).
* Plots of long runs keep every peak. Guide exercise 43.

## Done (round 54)
* Explanations of errors in the language of the interface (D61): 1199 messages
  of the core in Turkish, in the output panel, the measurement script, the
  assembler, the board check, the netlist window and the board warnings; CLI,
  scripts and MCP keep the English text.
* `cargo xtask messages` fails when a message has no translation. Guide
  exercise 44.

## Next, by round
Agreed with the maintainer on 2026-12-22 after a review: the solver is
ahead of the rest, so the next rounds go to schematic editing, parts,
live simulation, PCB and the MCU. The PCB-before-Arduino order after
round 33 is provisional. Large rounds may be split.

| Round | Work |
|------:|------|
| 29 | Multi-select, copy/paste, wire corners |
| 30 | Power symbols, net labels, native file dialogs (done) |
| 31 | Printing / PDF export and BOM (done) |
| 32 | Switch, relay, fuse, lamp and motor parts (done) |
| 33 | Live simulation: glowing LED, clickable switch (done) |
| 34 | PCB: footprint assignment and part placement (done) |
| 35 | PCB: interactive routing and exact DRC (done) |
| 36 | PCB: copper pours, Gerber RS-274X and Excellon drill output (done) |
| 37 | Arduino Uno: AVR instruction set, GPIO and interrupts, MCU tab (done) |
| 38 | Arduino Uno: timers, USART, ADC, EEPROM, watchdog, serial monitor, HEX files (done) |
| 39 | Arduino Uno part on the schematic, pins in transient and live simulation (done) |
| 40 | Realistic op-amp (GBW, swing, slew), Monte Carlo, noise (done) |
| 41 | BSIM-class MOSFET models: BSIM3v3 (done) |
| 42 | Hierarchical sheets (done) |
| 43 | BSIM4 MOSFET model (done) |
| 44 | Buses (done) |
| 45 | Own values of a sheet block (done) |
| 46 | SPICE export with nested `.subckt` (done) |
| 47 | The board as one IPC-2581 file (done) |
| 48 | STM32F103: Cortex-M3 core, clocks, GPIO, interrupts, assembler (done) |
| 49 | STM32F103: timers with PWM, USART with the serial monitor, ADC (done) |
| 50 | Blue Pill part on the schematic, in transient and live simulation (done) |
| 51 | Distortion (`.four`) (done) |
| 52 | Measurement scripting (done) |
| 53 | Simulations beside the window, progress, Stop (done) |
| 54 | Error explanations in Turkish (done) |

Later, unnumbered: the curve of a stopped run so far; simulations beside the
window in the browser (web worker); the autorouter beside the window; STM32 SPI, I2C, DMA, watchdogs, low-power modes, flash
wait states in the cycle count and fault handlers; Cortex-M4 (STM32F407).
All file formats from public specifications.
