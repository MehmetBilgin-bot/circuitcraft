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

## Next, in priority order
1. **Solver accuracy and speed.**
   * Adaptive time step with local-truncation-error control.
   * Sparse LU (D2) for circuits with thousands of nodes.
   * `.ic` / UIC.
   * Temperature.
2. **Semiconductor models.**
   * Diode RS/CJO/TT/BV.
   * BJT (Gummel-Poon level 1).
   * MOSFET level 1/3, then BSIM-class models.
   * Each needs ngspice goldens.
3. **Hierarchy.**
   * `.subckt` / `X` cards, with subcircuits as schematic blocks.
   * Vendor model libraries: parameters stay in the user's files, since we do not redistribute vendor data.
4. **Op-amp realism.**
   * Single-pole GBW macro model, output swing limits and slew rate.
5. **Schematic productivity.**
   * Wire corners and buses.
   * Multi-select, copy and paste.
   * Net labels and power ports.
   * Native file dialogs.
   * Printing and PDF export.
6. **PCB flow** (pcb-geom):
   * Footprint assignment and netlist-driven placement.
   * Interactive routing with exact DRC.
   * Copper pours.
   * Gerber RS-274X and Excellon drill output.
   * IPC-2581 or ODB++ later.
   * All from public specifications.
7. **Mixed-signal / MCU** (mcu-vsm):
   * AVR core with GPIO/ADC/timers on the analog bridge.
   * Then Cortex-M.
8. **Engineering features.**
   * Parameter sweeps.
   * Monte Carlo and tolerance analysis.
   * Noise and distortion (.noise, .four).
   * Measurement scripting.
   * BOM export.
