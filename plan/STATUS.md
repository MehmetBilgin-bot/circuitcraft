# Status

Last updated: 2026-12-20 — round 2 (diode + Newton-Raphson, .ac, new commands, CI).

| Unit | State | Owner | Notes |
|------|-------|-------|-------|
| [workspace](units/workspace.md) | done | — | 12 crates, xtask gates, agent docs |
| [math](units/math.md) | slice | — | units, `Nm`, dense LU; sparse LU pending |
| [spice-core](units/spice-core.md) | slice | — | R/C/L/V/I/D, Newton-Raphson, `.op` `.dc` `.tran` `.ac`; 9 ngspice goldens |
| [mcu-vsm](units/mcu-vsm.md) | interfaces | — | traits, scheduler, Intel HEX, AVR NOP/RJMP only |
| [pcb-geom](units/pcb-geom.md) | interfaces | — | symbols, stackup, trace DRC, ERC, Gerber traces |
| [doc](units/doc.md) | slice | — | schematic model, nets, JSON format v1, history |
| [engine](units/engine.md) | slice | — | 19 commands, schemas, undo/redo, batch, capture (schematic/scope/bode) |
| [mcp](units/mcp.md) | slice | — | 11 tools, sandbox; `run_script` unsupported |
| [ui](units/ui.md) | slice | — | tree, schematic, scope, Bode, MCP status, console |
| [web](units/web.md) | compiles | — | wasm32 check passes; bundling not set up |

## Architecture decisions
Defaults for the round-1 open questions are recorded with reasons and
reversal paths in [DECISIONS.md](DECISIONS.md) (D1–D8).
