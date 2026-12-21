---
name: circuitcraft-spice-goldens
description: Adding and validating ngspice-referenced golden tests for the CircuitCraft simulator core.
---

# SPICE golden tests

Golden tests compare `spice-core` with ngspice used strictly as a black box.

1. Write `crates/spice-core/tests/golden/<name>.cir` using only the netlist
   subset `netlist::parse` accepts. Line 1 is the title. Add
   `* golden-tol: <abs volts>` and exactly one analysis (`.op` or
   `.tran tstep tstop 0 tmax`). Use explicit non-zero rise/fall times.
   Optional comment directives:
   * `* golden-options: reltol=1e-6 ...` — ngspice-only `.options` (accurate
     reference for nonlinear or error-controlled runs);
   * `* golden-ref-tmax: 0.1u` — ngspice runs with this maximum step, giving
     a dense reference to compare our (coarser) output against;
   * `* golden-currents: r1 c1 d1` with `* golden-itol: <abs amps>`;
   * `* golden-nodes: n1 n60` — only these node voltages (large netlists).
   A `.options reltol=...` card is read by both simulators.
2. Run `scripts/regen-spice-goldens.sh` (needs `ngspice` on PATH). It writes
   `<name>.ngspice.txt` with a header naming the ngspice version. Commit both.
3. `cargo test -p circuitcraft-spice-core --test golden -- --nocapture`
   prints the worst error per circuit. Tolerances must be justified: start
   tight (1e-4 for smooth sources, 1e-3 around edges) and never loosen a
   tolerance to make a regression pass — fix the solver.
4. Never read ngspice source code; reason from textbooks and the numbers.
5. A feature is "supported" only once it has a golden test.
