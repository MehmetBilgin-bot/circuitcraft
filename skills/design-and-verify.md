# CircuitCraft: design and verify a circuit over MCP

Use this workflow whenever you design or modify a circuit for a user.

1. **Write requirements first.** Before touching the design, state in plain
   text what the circuit must do and the tolerance for each requirement, e.g.
   "v(out) reaches 63 % of 5 V at t = 1 ms ± 2 %". Every later check is
   compared against these numbers.
2. **Discover commands.** `find_commands {"query": "schematic"}` lists matching
   commands; `find_commands {"id": "schematic.add_component"}` returns the full
   input/output schema. Never guess parameter names.
3. **Build with `batch`.** Put every placement and connection in one `batch`
   call. A batch is atomic: if step N fails, nothing is applied and the error
   names step N. Pins are written `REF.PIN` (`R1.1`); two-terminal parts use
   pins `1` (positive) and `2`. Add a `ground` component and connect it, the
   simulator needs node 0.
4. **Check connectivity.** `net_topology` must show no `unconnected` pins and
   the nets you intended. `run_drc_erc` must report `passed: true`.
5. **Simulate and measure.** `call_command sim.run_op` or `sim.run_tran`, then
   `probe_signals {"signals": ["v(out)"], "at": [0.001]}` for exact values.
   Compare each value with the requirement and its tolerance and report the
   numbers, not impressions.
6. **Look, but do not trust pixels.** `screenshot {"view": "scope"}` or
   `{"view": "schematic"}` is for the user to see. Decisions come from
   `probe_signals`, `net_topology` and `run_drc_erc`, which use exact data.
7. **Report.** For each requirement: target, tolerance, measured value,
   pass/fail. If something is "not yet supported", say so plainly.

Use `edit.undo` / `edit.redo` through `call_command` to back out changes.
