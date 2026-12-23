# Status

Last updated: 2026-12-23 — round 41 (D48: BSIM3v3 MOSFET model, foundry model cards stored in the document); round 40 (D47: op-amp with supply pins and datasheet types, noise analysis, Monte Carlo tolerance analysis); round 39 (D46: Arduino Uno part on the schematic, solver and processor side by side in transient and live simulation); round 38 (D45: ATmega328P timers, USART, ADC, EEPROM, watchdog and sleep modes, serial monitor, analog inputs, Open HEX); round 37 (D44: ATmega328P instruction set, GPIO and interrupts, AVR assembler, `mcu.*` commands, Microcontroller tab); round 36 (D43: copper pours, Gerber X2 and Excellon output, fabrication ZIP); round 35 (D42: copper geometry, traces and vias, hand routing, A* autorouter, full DRC with markers, board design rules); round 34 (D41: footprints, schematic → board update, part placement, ratsnest); round 33 (D40: live simulation, clickable switches and buttons); round 32 (D39: switches, relays, fuses, lamps and DC motors; switch events located in time); round 31 (D38: PDF export, printing through the system viewer, bill of materials); round 30 (D37: power ports, net labels joined by name, native file dialogs); colour rule D36 (no Claude/Anthropic brand colours, `cargo xtask colours`); round 29 (multi-select, copy/paste, wire corners; round 28: MOSFET level 3; see ROADMAP.md for rounds 32–40).

| Unit | State | Owner | Notes |
|------|-------|-------|-------|
| [workspace](units/workspace.md) | done | — | 13 crates, xtask gates, agent docs |
| i18n | done | — | `en` + `tr` catalogs, key/placeholder parity tests |
| [math](units/math.md) | slice | — | units, `Nm`, dense LU (small) + sparse Markowitz LU (large) with pivot-order reuse |
| [spice-core](units/spice-core.md) | slice | — | R/C/L/V/I/D/E/G/F/H, Newton-Raphson, `.op` `.dc` `.tran` (error-controlled step, `.ic`/`uic`) `.ac`, temperature (`.temp`, TC1/TC2, XTI/EG, `.dc temp`), diode RS/CJO/VJ/M/FC/TT and breakdown BV/IBV, Gummel-Poon BJT (NPN/PNP), level-1, level-3 and BSIM3v3 MOSFET (NMOS/PMOS), `.subckt`/`X` (flattened), `.param`/`PARAMS:`/`{expr}`, behavioural `B`/`VALUE=`/`POLY` sources and `.func`, voltage/current-controlled switches (`S`/`W`) and fuses, `.noise`, pseudo-transient operating-point fallback (D47); 89 ngspice goldens incl. device currents |
| [mcu-vsm](units/mcu-vsm.md) | slice | — | traits, scheduler, Intel HEX read/write, ATmega328P: full instruction set, cycle counts, GPIO, INT0/1 and pin change interrupts, Timer0/1/2, USART, ADC, EEPROM, watchdog, sleep modes (D45); AVR assembler/disassembler; digital pin bus |
| [pcb-geom](units/pcb-geom.md) | slice | — | symbols (incl. power port and net label), parametric footprint library, placements, exact copper geometry and connectivity, ratsnest over connected copper, legalised placement, A* router and autorouter, stackup, full DRC (shorts, clearance, edge, annular ring, width, placement) with locations, board rules and validation, ERC (`unused_label`), copper pours with thermal reliefs, Gerber X2 + Excellon fabrication output |
| [doc](units/doc.md) | slice | — | schematic model, nets (joined by power ports, net labels and wire labels by name), wire corners, group edits, copy/paste fragments, subcircuit definitions, MOSFET model cards, JSON format v1, history |
| [engine](units/engine.md) | slice | — | 81 commands (MOSFET model cards `schematic.define_mosfet_model`/`list`/`remove`, D48; `sim.run_noise` and `sim.monte_carlo`, op-amp types in `opamp.rs`, D47; Arduino Uno on the schematic: `mcu.flash`, `mcu.read_program`, `uno.rs`, D46; ATmega328P `mcu.*`, D44, with `mcu.serial_send` and peripheral state, D45; copper pours and the fabrication package `pcb.add_pour`/`remove_pour`/`export_fab`, D43; traces, vias, routing and board rules `pcb.*`, D42; footprints and board placement, D41; live simulation and `schematic.toggle`, D40; switch, relay, fuse, lamp and DC motor parts, D39; incl. subcircuit models, group edits, copy/paste, wire corners; power ports and net labels as parts; `document.export_pdf`, `design.bom`), schemas, undo/redo, batch, capture (schematic/scope/bode) |
| [mcp](units/mcp.md) | slice | — | 11 tools, sandbox; `run_script` unsupported |
| [ui](units/ui.md) | slice | — | light/dark theme, menus + shortcuts, status bar, drawing sheet, part library + placement tool, subcircuit blocks and MOSFET model cards (model window, inspector with block parameters), tree, schematic, scope, Bode, MCP status, console; EN/TR; interactive editor (selection box, group edits, copy/paste, wires with corners, power ports and net labels) + inspector; native Open / Save as dialogs on the desktop; Export PDF, Print (Ctrl+P), bill of materials window with CSV; electromechanical part category; live simulation (F6) with glowing LEDs and lamps, relays, fuses, motors and clickable switches; Noise and Monte Carlo tabs (D47) |
| [web](units/web.md) | slice | — | trunk bundle, GitHub Pages workflow, download/upload files |

## Roadmap
Professional-use priorities: [ROADMAP.md](ROADMAP.md).

## Architecture decisions
Defaults for the round-1 open questions are recorded with reasons and
reversal paths in [DECISIONS.md](DECISIONS.md) (D1–D48).

## Docs for students
[docs/tr/BASLANGIC.md](../docs/tr/BASLANGIC.md) — Turkish getting-started guide; its example scripts are regression-tested (`guide_example_scripts_run_and_match_the_guide`).
