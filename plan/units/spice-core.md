# Unit: spice-core
Have: R, C, L, V, I, D (Shockley IS/N); DC/PULSE/SIN sources with AC excitation; `.op` (Newton-Raphson, junction limiting, gmin + source stepping), `.dc` sweep, `.tran` (trapezoidal / backward Euler, fixed step + source breakpoints, step halving on Newton failure), `.ac` (complex MNA at the operating point, dec/oct/lin); netlist subset with `.model D`; 9 goldens vs ngspice 42 (nonlinear ones generated with reltol=1e-6).
Next (in order): adaptive time step with LTE control; diode RS/CJO/TT; controlled sources (E/F/G/H); BJT/MOSFET level-1; subcircuits; `.ic`/UIC; sparse LU (D2); digital event bridge for mcu-vsm.
Rule: a feature is supported only with a golden test.
