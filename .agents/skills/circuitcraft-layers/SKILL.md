---
name: circuitcraft-layers
description: Crate boundaries, allowed dependencies and how to add a crate or dependency in CircuitCraft.
---

# Layers

Order (lower never depends on higher):
`math` → (`spice-core`, `mcu-vsm`, `pcb-geom`) → `doc` → `engine` → `mcp`
→ `ui-egui` → apps (`circuitcraft`, `circuitcraft-web`, `circuitcraft-cli`).

Forbidden:
- `doc` knowing about commands, simulation or UI.
- Anything below `ui-egui` reaching `egui`, `eframe`, `wgpu`, `winit`,
  `epaint` — even transitively.
- Platform-specific APIs in core crates (they must build for wasm32).
  File I/O lives in engine commands and is sandboxed by MCP `--allow-path`.

Adding a crate: add it to the workspace, set `[lints] workspace = true`, put
`#![forbid(unsafe_code)]` at the crate root, register it in the table in
`xtask/src/layers.rs`, and (if browser-capable) in `WASM_CRATES` in
`xtask/src/main.rs`.

Adding a dependency: prefer existing ones; must be permissively licensed;
add to `[workspace.dependencies]`; run `cargo xtask layers licences wasm`.
