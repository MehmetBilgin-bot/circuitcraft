//! Linear-algebra helpers for nodal analysis.
//!
//! [`SparseBuilder`] accumulates MNA "stamps" as triplets. For the vertical
//! slice the system is solved with dense LU and partial pivoting; a true sparse
//! LU (KLU-style) is tracked in `plan/units/math.md`.

use crate::MathError;

/// Accumulates `(row, col, value)` contributions; duplicates are summed.
#[derive(Debug, Clone, Default)]
pub struct SparseBuilder {
    size: usize,
    triplets: Vec<(usize, usize, f64)>,
}

impl SparseBuilder {
    pub fn new(size: usize) -> Self {
        Self {
            size,
            triplets: Vec::new(),
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Adds `value` at `(row, col)`. Out-of-range indices are reported.
    pub fn add(&mut self, row: usize, col: usize, value: f64) -> Result<(), MathError> {
        if row >= self.size || col >= self.size {
            return Err(MathError::OutOfBounds {
                row,
                col,
                size: self.size,
            });
        }
        if !value.is_finite() {
            return Err(MathError::NonFinite("matrix stamp"));
        }
        if value != 0.0 {
            self.triplets.push((row, col, value));
        }
        Ok(())
    }

    pub fn nnz(&self) -> usize {
        self.triplets.len()
    }

    /// Expands into a dense row-major matrix.
    pub fn to_dense(&self) -> Vec<Vec<f64>> {
        let mut m = vec![vec![0.0; self.size]; self.size];
        for &(r, c, v) in &self.triplets {
            if let Some(cell) = m.get_mut(r).and_then(|row| row.get_mut(c)) {
                *cell += v;
            }
        }
        m
    }

    /// Solves `A x = b` for the accumulated matrix.
    pub fn solve(&self, b: &[f64]) -> Result<Vec<f64>, MathError> {
        solve_dense(self.to_dense(), b.to_vec())
    }
}

/// Smallest pivot magnitude accepted before a matrix is declared singular.
pub const PIVOT_EPSILON: f64 = 1e-18;

/// Solves `A x = b` by Gaussian elimination with partial pivoting.
/// The function is deterministic: identical input always yields identical bits.
pub fn solve_dense(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Result<Vec<f64>, MathError> {
    let n = b.len();
    if a.len() != n {
        return Err(MathError::DimensionMismatch {
            expected: n,
            got: a.len(),
        });
    }
    if let Some(row) = a.iter().find(|r| r.len() != n) {
        return Err(MathError::DimensionMismatch {
            expected: n,
            got: row.len(),
        });
    }
    for k in 0..n {
        // Partial pivot: first row with the largest magnitude in column k.
        let mut pivot = (k, 0.0_f64);
        for (i, row) in a.iter().enumerate().skip(k) {
            let v = row.get(k).copied().unwrap_or(0.0).abs();
            if v > pivot.1 {
                pivot = (i, v);
            }
        }
        if pivot.1.is_nan() || pivot.1 <= PIVOT_EPSILON {
            return Err(MathError::Singular { column: k });
        }
        if pivot.0 != k {
            a.swap(k, pivot.0);
            b.swap(k, pivot.0);
        }
        let (top, bottom) = a.split_at_mut(k + 1);
        let (b_top, b_bottom) = b.split_at_mut(k + 1);
        let (Some(prow), Some(&bk)) = (top.last(), b_top.last()) else {
            return Err(MathError::Singular { column: k });
        };
        let pv = prow.get(k).copied().unwrap_or(0.0);
        for (row, bi) in bottom.iter_mut().zip(b_bottom.iter_mut()) {
            let f = row.get(k).copied().unwrap_or(0.0) / pv;
            if f == 0.0 {
                continue;
            }
            for (x, p) in row.iter_mut().zip(prow.iter()).skip(k) {
                *x -= f * p;
            }
            *bi -= f * bk;
        }
    }
    let mut x = vec![0.0; n];
    for k in (0..n).rev() {
        let row = a.get(k).ok_or(MathError::Singular { column: k })?;
        let mut s = b.get(k).copied().unwrap_or(0.0);
        for (aj, xj) in row.iter().zip(x.iter()).skip(k + 1) {
            s -= aj * xj;
        }
        let d = row.get(k).copied().unwrap_or(0.0);
        let v = s / d;
        if !v.is_finite() {
            return Err(MathError::NonFinite("solution"));
        }
        if let Some(slot) = x.get_mut(k) {
            *slot = v;
        }
    }
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_small_system() {
        let mut s = SparseBuilder::new(2);
        s.add(0, 0, 2.0).unwrap();
        s.add(0, 1, 1.0).unwrap();
        s.add(1, 0, 1.0).unwrap();
        s.add(1, 1, 3.0).unwrap();
        let x = s.solve(&[3.0, 5.0]).unwrap();
        assert!((x[0] - 0.8).abs() < 1e-12);
        assert!((x[1] - 1.4).abs() < 1e-12);
    }

    #[test]
    fn needs_pivoting() {
        let x = solve_dense(vec![vec![0.0, 1.0], vec![1.0, 0.0]], vec![2.0, 3.0]).unwrap();
        assert_eq!(x, vec![3.0, 2.0]);
    }

    #[test]
    fn reports_singular_and_bad_input() {
        assert!(matches!(
            solve_dense(vec![vec![1.0, 1.0], vec![1.0, 1.0]], vec![1.0, 2.0]),
            Err(MathError::Singular { .. })
        ));
        assert!(solve_dense(vec![vec![1.0]], vec![1.0, 2.0]).is_err());
        let mut s = SparseBuilder::new(1);
        assert!(s.add(1, 0, 1.0).is_err());
        assert!(s.add(0, 0, f64::NAN).is_err());
    }
}
