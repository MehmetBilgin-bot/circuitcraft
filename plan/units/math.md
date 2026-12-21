# Unit: math
Have: SI quantities, `parse_si`/`format_si`, fixed-point `Nm` (mm/mil), `SparseBuilder` with dense LU (≤ 100 unknowns) and a sparse LU (Markowitz pivot order, threshold partial pivoting; D18) above, numeric refactorisation reusing the pivot order and `LuCache` for sequences of solves (D22), 2D vectors and segment distance.
Next: static-pattern refactor with precomputed indices if needed, complex numbers for `.ac` (done), polygon boolean ops for copper pours, arcs.
