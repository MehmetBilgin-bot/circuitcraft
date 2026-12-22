# Status

Last updated: 2026-12-22 — colour rule D36 (no Claude/Anthropic brand colours, `cargo xtask colours`); round 29 (multi-select, copy/paste, wire corners; round 28: MOSFET level 3; see ROADMAP.md for rounds 30–40).

| Unit | State | Owner | Notes |
|------|-------|-------|-------|
| [workspace](units/workspace.md) | done | — | 13 crates, xtask gates, agent docs |
| i18n | done | — | `en` + `tr` catalogs, key/placeholder parity tests |
| [math](units/math.md) | slice | — | units, `Nm`, dense LU (small) + sparse Markowitz LU (large) with pivot-order reuse |
| [spice-core](units/spice-core.md) | slice | — | R/C/L/V/I/D/E/G/F/H, Newton-Raphson, `.op` `.dc` `.tran` (error-controlled step, `.ic`/`uic`) `.ac`, temperature (`.temp`, TC1/TC2, XTI/EG, `.dc temp`), diode RS/CJO/VJ/M/FC/TT and breakdown BV/IBV, Gummel-Poon BJT (NPN/PNP), level-1 and level-3 MOSFET (NMOS/PMOS), `.subckt`/`X` (flattened), `.param`/`PARAMS:`/`{expr}`, behavioural `B`/`VALUE=`/`POLY` sources and `.func`; 77 ngspice goldens incl. device currents |
| [mcu-vsm](units/mcu-vsm.md) | interfaces | — | traits, scheduler, Intel HEX, AVR NOP/RJMP only |
| [pcb-geom](units/pcb-geom.md) | interfaces | — | symbols, stackup, trace DRC, ERC, Gerber traces |
| [doc](units/doc.md) | slice | — | schematic model, nets, wire corners, group edits, copy/paste fragments, subcircuit definitions, JSON format v1, history |
| [engine](units/engine.md) | slice | — | 40 commands (incl. subcircuit models, group edits, copy/paste, wire corners), schemas, undo/redo, batch, capture (schematic/scope/bode) |
| [mcp](units/mcp.md) | slice | — | 11 tools, sandbox; `run_script` unsupported |
| [ui](units/ui.md) | slice | — | light/dark theme, menus + shortcuts, status bar, drawing sheet, part library + placement tool, subcircuit blocks (model window, inspector with block parameters), tree, schematic, scope, Bode, MCP status, console; EN/TR; interactive editor (selection box, group edits, copy/paste, wires with corners) + inspector |
| [web](units/web.md) | slice | — | trunk bundle, GitHub Pages workflow, download/upload files |

## Roadmap
Professional-use priorities: [ROADMAP.md](ROADMAP.md).

## Architecture decisions
Defaults for the round-1 open questions are recorded with reasons and
reversal paths in [DECISIONS.md](DECISIONS.md) (D1–D36).

## Docs for students
[docs/tr/BASLANGIC.md](../docs/tr/BASLANGIC.md) — Turkish getting-started guide; its example scripts are regression-tested (`guide_example_scripts_run_and_match_the_guide`).
