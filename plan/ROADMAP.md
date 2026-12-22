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

## Next, in priority order
1. **Semiconductor models.**
   * BSIM-class models (MOSFET level 3 done in round 28).
   * Each needs ngspice goldens.
2. **Hierarchy and op-amp realism.**
   * Blocks that open as their own schematic sheet.
   * Single-pole GBW macro model, output swing limits and slew rate.
3. **Schematic productivity.**
   * Wire corners and buses.
   * Multi-select, copy and paste.
   * Net labels and power ports.
   * Native file dialogs.
   * Printing and PDF export.
5. **PCB flow** (pcb-geom):
   * Footprint assignment and netlist-driven placement.
   * Interactive routing with exact DRC.
   * Copper pours.
   * Gerber RS-274X and Excellon drill output.
   * IPC-2581 or ODB++ later.
   * All from public specifications.
6. **Mixed-signal / MCU** (mcu-vsm):
   * AVR core with GPIO/ADC/timers on the analog bridge.
   * Then Cortex-M.
7. **Engineering features.**
   * Parameter sweeps.
   * Monte Carlo and tolerance analysis.
   * Noise and distortion (.noise, .four).
   * Measurement scripting.
   * BOM export.
