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
2. Run `scripts/regen-spice-goldens.sh` (needs `ngspice` on PATH). It writes
   `<name>.ngspice.txt` with a header naming the ngspice version. Commit both.
3. `cargo test -p circuitcraft-spice-core --test golden -- --nocapture`
   prints the worst error per circuit. Tolerances must be justified: start
   tight (1e-4 for smooth sources, 1e-3 around edges) and never loosen a
   tolerance to make a regression pass — fix the solver.
4. Never read ngspice source code; reason from textbooks and the numbers.
5. A feature is "supported" only once it has a golden test.
