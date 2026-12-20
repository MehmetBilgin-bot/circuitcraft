# Status

Last updated: 2026-12-20 — vertical slice (round 1).

| Unit | State | Owner | Notes |
|------|-------|-------|-------|
| [workspace](units/workspace.md) | done | — | 12 crates, xtask gates, agent docs |
| [math](units/math.md) | slice | — | units, `Nm`, dense LU; sparse LU pending |
| [spice-core](units/spice-core.md) | slice | — | R/C/L/V/I, `.op` `.dc` `.tran`; 4 ngspice goldens |
| [mcu-vsm](units/mcu-vsm.md) | interfaces | — | traits, scheduler, Intel HEX, AVR NOP/RJMP only |
| [pcb-geom](units/pcb-geom.md) | interfaces | — | symbols, stackup, trace DRC, ERC, Gerber traces |
| [doc](units/doc.md) | slice | — | schematic model, nets, JSON format v1, history |
| [engine](units/engine.md) | slice | — | 16 commands, schemas, undo/redo, batch, capture |
| [mcp](units/mcp.md) | slice | — | 11 tools, sandbox; `run_script` unsupported |
| [ui](units/ui.md) | slice | — | tree, schematic, scope, MCP status, console |
| [web](units/web.md) | compiles | — | wasm32 check passes; bundling not set up |

## Open architecture decisions
1. Scripting runtime for `run_script` / plugins (Rhai vs. WASM components vs. Python via external process).
2. Sparse solver: in-house KLU-style LU vs. a permissive crate (e.g. `faer`); needed before ~500 nodes.
3. Document format evolution: JSON v1 now; schema migration strategy and a diff-friendly format.
4. Web bundling: trunk vs. wasm-bindgen CLI + custom script; file access in the browser (File System Access API).
5. GPU headless capture backend placement (ui-egui offscreen wgpu vs. separate `capture-wgpu` crate).
6. MCU core implementation strategy (hand-written decoder vs. table-generated from public ISA docs).
