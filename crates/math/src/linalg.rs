//! Linear-algebra helpers for nodal analysis.
//!
//! [`SparseBuilder`] accumulates MNA "stamps" as triplets. Small systems are
//! solved by dense Gaussian elimination with partial pivoting
//! ([`solve_dense`]), larger ones by the sparse LU in [`crate::sparse`]; the
//! choice depends only on the size, so results stay deterministic.

use crate::MathError;
use crate::complex::Complex;
use std::ops::{Div, Mul, Sub};

/// Field element usable by the LU solver (`f64` or [`Complex`]).
pub trait Scalar:
    Copy + PartialEq + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self>
{
    const ZERO: Self;
    /// Magnitude used for pivot selection.
    fn magnitude(self) -> f64;
    fn finite(self) -> bool;
    fn add_assign(&mut self, o: Self);
}

impl Scalar for f64 {
    const ZERO: Self = 0.0;
    fn magnitude(self) -> f64 {
        self.abs()
    }
    fn finite(self) -> bool {
        self.is_finite()
    }
    fn add_assign(&mut self, o: Self) {
        *self += o;
    }
}

impl Scalar for Complex {
    const ZERO: Self = Complex::ZERO;
    fn magnitude(self) -> f64 {
        // |re| + |im| is cheaper than hypot and adequate for pivoting.
        self.re.abs() + self.im.abs()
    }
    fn finite(self) -> bool {
        self.is_finite()
    }
    fn add_assign(&mut self, o: Self) {
        self.re += o.re;
        self.im += o.im;
    }
}

/// Accumulates `(row, col, value)` contributions; duplicates are summed.
#[derive(Debug, Clone, Default)]
pub struct SparseBuilder<T: Scalar = f64> {
    size: usize,
    triplets: Vec<(usize, usize, T)>,
}

impl<T: Scalar> SparseBuilder<T> {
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
    pub fn add(&mut self, row: usize, col: usize, value: T) -> Result<(), MathError> {
        if row >= self.size || col >= self.size {
            return Err(MathError::OutOfBounds {
                row,
                col,
                size: self.size,
            });
        }
        if !value.finite() {
            return Err(MathError::NonFinite("matrix stamp"));
        }
        if value != T::ZERO {
            self.triplets.push((row, col, value));
        }
        Ok(())
    }

    pub fn nnz(&self) -> usize {
        self.triplets.len()
    }

    /// The accumulated `(row, col, value)` stamps (duplicates not yet summed).
    pub fn triplets(&self) -> &[(usize, usize, T)] {
        &self.triplets
    }

    /// Expands into a dense row-major matrix.
    pub fn to_dense(&self) -> Vec<Vec<T>> {
        let mut m = vec![vec![T::ZERO; self.size]; self.size];
        for &(r, c, v) in &self.triplets {
            if let Some(cell) = m.get_mut(r).and_then(|row| row.get_mut(c)) {
                cell.add_assign(v);
            }
        }
        m
    }

    /// Solves `A x = b` for the accumulated matrix: dense elimination up to
    /// [`DENSE_LIMIT`] unknowns, sparse LU above.
    pub fn solve(&self, b: &[T]) -> Result<Vec<T>, MathError> {
        if self.size <= DENSE_LIMIT {
            solve_dense(self.to_dense(), b.to_vec())
        } else {
            crate::sparse::SparseLu::factor(self)?.solve(b)
        }
    }
}

/// Largest system solved densely. Measured on 2D resistor meshes (a
/// high-fill worst case for the sparse LU) the two break even near 250
/// unknowns; typical circuits are sparser, so the switch comes earlier.
pub const DENSE_LIMIT: usize = 100;

/// Smallest pivot magnitude accepted before a matrix is declared singular.
pub const PIVOT_EPSILON: f64 = 1e-18;

/// Solves `A x = b` by Gaussian elimination with partial pivoting.
/// The function is deterministic: identical input always yields identical bits.
pub fn solve_dense<T: Scalar>(mut a: Vec<Vec<T>>, mut b: Vec<T>) -> Result<Vec<T>, MathError> {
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
            let v = row.get(k).copied().unwrap_or(T::ZERO).magnitude();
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
        let pv = prow.get(k).copied().unwrap_or(T::ZERO);
        for (row, bi) in bottom.iter_mut().zip(b_bottom.iter_mut()) {
            let f = row.get(k).copied().unwrap_or(T::ZERO) / pv;
            if f == T::ZERO {
                continue;
            }
            for (x, p) in row.iter_mut().zip(prow.iter()).skip(k) {
                *x = *x - f * *p;
            }
            *bi = *bi - f * bk;
        }
    }
    let mut x = vec![T::ZERO; n];
    for k in (0..n).rev() {
        let row = a.get(k).ok_or(MathError::Singular { column: k })?;
        let mut s = b.get(k).copied().unwrap_or(T::ZERO);
        for (aj, xj) in row.iter().zip(x.iter()).skip(k + 1) {
            s = s - *aj * *xj;
        }
        let d = row.get(k).copied().unwrap_or(T::ZERO);
        let v = s / d;
        if !v.finite() {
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
    fn solves_complex_system() {
        // (1+j) x = 2  ->  x = 1 - j
        let x = solve_dense(
            vec![vec![Complex::new(1.0, 1.0)]],
            vec![Complex::new(2.0, 0.0)],
        )
        .unwrap();
        assert!((x[0].re - 1.0).abs() < 1e-12 && (x[0].im + 1.0).abs() < 1e-12);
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
