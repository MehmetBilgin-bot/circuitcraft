---
name: circuitcraft-commands
description: How to add or change an engine command with mandatory JSON input/output schemas in CircuitCraft.
---

# Commands

1. Pick an id `area.verb_object` (`schematic.add_component`, `sim.run_tran`,
   `pcb.route_trace`). Ids are permanent public API; never rename silently.
2. Add a `CommandSpec` in `crates/engine/src/commands/<area>.rs`:
   - `input_schema`: `type: object`, every property typed, `required` listed,
     `additionalProperties: false`, numeric bounds and `maxLength` for strings.
   - `output_schema`: describe every returned field.
   - `mutates: true` if it changes the document (gets undo + atomic rollback).
3. The handler receives already-validated params; still use the typed
   helpers (`str_param`, `f64_param`) and return `EngineError`, never panic.
4. Commands never open UI and never print. File paths only through a `path`
   parameter (MCP sandboxes those).
5. Tests in `crates/engine/src/tests.rs`: happy path, every hostile parameter,
   and (for mutating commands) undo/redo plus failed-batch rollback.
6. UI buttons, CLI subcommands and MCP tools call the command — never the
   underlying function directly.
