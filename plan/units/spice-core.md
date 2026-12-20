# Unit: spice-core
Have: R, C, L, V, I; DC/PULSE/SIN sources; `.op`, `.dc` sweep, `.tran` (trapezoidal / backward Euler, fixed step + source breakpoints); netlist subset parser; goldens vs ngspice 42 (rc_step, rlc_ring, rc_sine, divider_op; worst error 5.8e-4 V).
Next (in order): adaptive time step with LTE control; Newton-Raphson + diode; `.ac` (complex MNA); controlled sources (E/F/G/H); BJT/MOSFET level-1; subcircuits; `.ic`/UIC; digital event bridge for mcu-vsm.
Rule: a feature is supported only with a golden test.
