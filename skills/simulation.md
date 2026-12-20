# CircuitCraft: simulation reference

* `sim.run_op` — DC operating point. Capacitors are open, inductors shorted.
  Returns `node_voltages` (by net name) and `branch_currents` (voltage
  sources and inductors; positive = current entering the `1` pin).
* `sim.run_tran {"tstop": s, "tstep": s, "method": "trapezoidal"}` — transient
  from the operating point. `tstep` is the maximum internal step; source
  corners (pulse edges) are always hit exactly. Output is decimated to
  `max_points` (default 2000); the full-resolution result stays in the session
  for `probe_signals` and `screenshot`.
* Signals are named `v(<net>)` and `i(<ref>)`, lower case. Label nets with the
  `net` parameter of `schematic.connect` so names are meaningful.
* Source waveforms (`source` parameter): `{"type":"dc","value":5}`,
  `{"type":"pulse","v1":0,"v2":5,"delay":0,"rise":1e-9,"fall":1e-9,"width":1e-3,"period":2e-3}`,
  `{"type":"sine","offset":0,"amplitude":1,"freq":1000,"delay":0,"damping":0}`.
* Values accept engineering suffixes: `4.7k`, `100n`, `2meg`, `10u`.
* Results are deterministic: the same design and parameters always give the
  same numbers.
* Not yet supported: `.ac`, semiconductors, MCU co-simulation over MCP.
