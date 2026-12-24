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

To repeat a stage, `schematic.copy {"refs": [...]}` returns a `clip` with the
parts and the wires between them; `schematic.paste {"clip": ..., "dx": 0,
"dy": 20}` adds a copy with fresh references (it returns the new names) and
drops net labels already in use, so the copy is its own circuit. Move, turn
or delete groups with `schematic.move_components`, `schematic.rotate_components`
and `schematic.remove_components`. Wires may carry bend points:
`schematic.connect {"a": ..., "b": ..., "corners": [[x, y], ...]}` or
`schematic.set_wire_corners` (an empty list routes the wire automatically).
Corners only change the drawing, never the netlist.

Supplies and long connections can be drawn with names instead of wires.
A `power_port` (`"value": "+5V"`, `"VCC"`, `"-12V"`) or `net_label`
(`"value": "OUT"`) is a one-pin part whose value names the net its pin is
wired to; every port, label and wire label with the same name (case is
ignored, as in SPICE) is the same net, and `GND` or `0` is ground. Names use
letters, digits, `_`, `+` and `-`. A power port supplies no voltage: a source
must still drive the net. A pin that reaches only a port or label is
reported as unconnected, and `verify.erc` warns about a label wired to
nothing (`unused_label`).

Many parallel lines belong on a bus: `schematic.add_bus {"points": [[16, 16],
[16, -5]], "name": "D[0..7]"}` draws one thick line for the nets D0 to D7
(also `"SCK,MOSI"` or `"A[0..3],WR"`), then `schematic.connect_bus {"bus":
"BUS1", "pins": ["U1.D0", "U1.D1"], "lines": ["D0", "D1"]}` wires pins to
lines through bus entries; without `lines` a pin takes the line of its own
name, else a free one. Names connect, not positions: an entry `D3` is the net
D3 like a net label. A bus port on a sheet (`sheet_port` with the value
`B[0..7]`) is one block pin `SH1.B[0..7]`; pass it as `start` or `end` of
`add_bus`, or wire bus pins with `schematic.connect`. Lines of the same name
meet, otherwise the first meets the first, so check the bit order with
`design.net_topology {"net": "D3"}`. `schematic.list_buses` shows lines,
entries and pins.

Documentation output: `design.bom` lists the parts as order lines (same
kind, value and parameters on one line, references in natural order) with
a CSV copy; net symbols are never listed and sources only with
`"include_sources": true`. `document.export_pdf` prints the schematic sheet
at true scale with its title block, then the bill of materials; give
`"path"` to write the file (inside an `--allow-path` folder over MCP) or
read `data_base64`. Both take `"lang": "en"` or `"tr"` for captions.

Electromechanical parts: `switch` (pins 1, 2; `"params": {"closed": 1}`),
`push_button` (`pressed`), `switch_spdt` (pins COM, 1, 2; `position` 1 or
2), `vswitch` (pins 1, 2 switched by the voltage from 3 to 4; `vt`, `vh`,
`ron`, `roff`, `on` as a SPICE `S` card), `relay` (`"value": "5V"`, the
coil's rated voltage; pins A1, A2 coil, COM, NO, NC), `fuse`
(`"value": "1A"`; melts on I²t and stays open for the rest of the run),
`lamp` (`"value": "12V 5W"`; the cold filament draws about ten times its
rated current) and `dc_motor` (pins 1 (+), 2; speed in `v(m1.rpm)`, in
rpm). Parameters left unset follow the rating (a 5 V relay coil is
69.4 Ω); unwired changeover contacts are not ERC findings. Relays, lamps
and motors are built from R, L, C, B, E, F and S elements whose signals
carry the part's reference (`i(k1.lcoil)`, `v(la1.th)`), and export to
SPICE as those elements; a fuse exports as its cold resistance.

Live simulation: `sim.live_start` (optional `temp`) computes the
operating point; then call `sim.live_advance {"dt": 0.01}` repeatedly. Each
answer has the simulated `time`, `indicators` (LED `level`, lamp `level`,
motor `rpm`, fuse `blown`, relay `energised`, switch states), the last
`values` of every signal and a short `trace`. Between steps, throw switches
with `schematic.toggle {"ref": "S1"}` (or `"state": 1`), press and release
push buttons, or change values: the next step uses them. Adding a part or a
wire restarts the run at t = 0 (`"restarted": true`). `sim.live_stop` ends it.
A circuit much faster than `dt` can take long: `"max_steps": 5000` ends the
segment early (`"partial": true`, `time` tells how far it came).

Board: every part gets a footprint by kind (`pcb.footprints` lists the
library; `schematic.set_footprint {"ref": "Q1", "footprint": "SOT-23"}`
changes it, `"default"` resets it, `""` keeps the part off the board, and
`"pins": {"E": "1", "B": "2", "C": "3"}` changes which pad a pin lands on).
`pcb.update_from_schematic` brings the board up to date (placed parts keep
their place) and fits the outline the first time; `pcb.arrange` lays every
part out again. Move parts with `pcb.place {"ref", "x", "y", "rotation",
"side"}` (mm, y up) or `pcb.move`, size the board with `pcb.set_outline`,
then read `pcb.inspect` (pads with nets, `airwires` still to route,
`traces`, `vias`, `violations`) or `verify.drc`. Board-only commands keep
simulation results.

Copper: `pcb.autoroute {}` routes every airwire (bottom, then top; pass
`"layers": ["bottom"]` for a single-sided board) and lists `failed`
connections; `pcb.route_connection {"from": "R1.2", "to": "Q1.3"}` routes
one; `pcb.route_trace {"points": [[x, y], ...], "layer": "top"}` draws one
exactly (its net comes from the pads at its ends; a trace joining two nets
is refused). `pcb.add_via`, `pcb.delete {"traces": [i], "vias": [j]}` and
`pcb.unroute {"net"?}` edit copper. `pcb.set_rules` sets the fab's limits
(`min_clearance`, `min_trace_width`, `edge_clearance`, `min_annular_ring`)
and the defaults for new copper (`trace_width`, `route_clearance`,
`via_drill`, `via_diameter`), all in mm. A board is done when
`verify.drc` gives `"passed": true` and `"unrouted": 0`.

Pours and manufacture: `pcb.add_pour {"net": "0"}` fills the free area of
the bottom layer (`"layer": "top"`, `"clearance"` mm, `"points"` for a
region) with ground copper, keeping clear of other nets and joining the
net's pads with thermal spokes; it is refilled after every board change,
and its connections leave the ratsnest. `pcb.remove_pour {"pour"?}`
removes them. `pcb.export_fab {"path": "board.zip"}` writes the Gerber
files, the Excellon drill file and a README as one ZIP (without `path`
it returns `data_base64`); it lists `warnings` for unrouted connections
or rule violations. `pcb.export_ipc2581 {"path": "board.xml", "date":
"2026-12-24T09:30:00Z", "revision": "A"}` writes the whole board as one
IPC-2581 revision C file instead: stackup, copper with nets, paste, holes,
part positions, netlist and parts list, which an assembler needs too. Give
the `date`: without one the file says 1980. It also warns when the board is
behind the schematic (`outdated`).
