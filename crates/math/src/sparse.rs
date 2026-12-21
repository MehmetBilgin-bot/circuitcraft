//! Sparse LU factorisation for MNA systems.
//!
//! Right-looking Gaussian elimination that chooses each pivot by the
//! Markowitz criterion (smallest `(row count − 1)·(column count − 1)`, which
//! limits fill-in) among entries that pass a threshold partial-pivoting test
//! (`|a_rc| ≥ u · max_r' |a_r'c|`, which bounds element growth). Both ideas
//! are textbook material: H. M. Markowitz, "The elimination form of the
//! inverse and its application to linear programming", Management Science
//! 3(3), 1957; and I. S. Duff, A. M. Erisman, J. K. Reid, *Direct Methods for
//! Sparse Matrices*, Oxford, 1986, ch. 7 and 9.
//!
//! The elimination order is a pure function of the matrix: candidates are
//! visited in `(count, index)` order and ties are broken by magnitude and then
//! by the lower index, so identical input gives bit-identical output.

use crate::MathError;
use crate::linalg::{PIVOT_EPSILON, Scalar, SparseBuilder};
use std::collections::{BTreeMap, BTreeSet};

/// Threshold `u` of the partial-pivoting test. 0.1 keeps element growth at
/// most 10× per step, which MNA matrices (conductances next to ±1 incidence
/// entries) tolerate well.
pub const PIVOT_THRESHOLD: f64 = 0.1;

/// Number of lowest-count columns searched for a pivot before taking the best
/// one found (a cost-0 candidate ends the search at once).
const SEARCH_COLUMNS: usize = 4;

/// One elimination step: pivot `(row, col)`, the multipliers that eliminated
/// the column (`lower`) and the rest of the pivot row (`upper`).
#[derive(Debug, Clone)]
struct Step<T> {
    row: usize,
    col: usize,
    pivot: T,
    lower: Vec<(usize, T)>,
    upper: Vec<(usize, T)>,
}

/// LU factors of a square sparse matrix, reusable for several right-hand
/// sides.
#[derive(Debug, Clone)]
pub struct SparseLu<T: Scalar = f64> {
    size: usize,
    steps: Vec<Step<T>>,
}

impl<T: Scalar> SparseLu<T> {
    /// Factors the matrix accumulated in `a`.
    ///
    /// Returns [`MathError::Singular`] naming an original column (unknown)
    /// when no pivot larger than [`PIVOT_EPSILON`] is left in it.
    pub fn factor(a: &SparseBuilder<T>) -> Result<Self, MathError> {
        let n = a.size();
        let mut rows: Vec<BTreeMap<usize, T>> = vec![BTreeMap::new(); n];
        for &(r, c, v) in a.triplets() {
            let row = rows.get_mut(r).ok_or(MathError::OutOfBounds {
                row: r,
                col: c,
                size: n,
            })?;
            row.entry(c).or_insert(T::ZERO).add_assign(v);
        }
        for row in &mut rows {
            row.retain(|_, v| *v != T::ZERO);
        }
        let mut cols: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for (r, row) in rows.iter().enumerate() {
            for &c in row.keys() {
                if let Some(col) = cols.get_mut(c) {
                    col.insert(r);
                }
            }
        }
        // Active columns ordered by entry count, then index.
        let mut queue: BTreeSet<(usize, usize)> =
            cols.iter().enumerate().map(|(c, s)| (s.len(), c)).collect();

        let mut steps = Vec::with_capacity(n);
        while !queue.is_empty() {
            let (p, q) = choose_pivot(&rows, &cols, &queue)?;
            let pivot = rows
                .get(p)
                .and_then(|r| r.get(&q))
                .copied()
                .ok_or(MathError::Singular { column: q })?;
            let upper: Vec<(usize, T)> = rows
                .get(p)
                .map(|r| {
                    r.iter()
                        .filter(|(c, _)| **c != q)
                        .map(|(c, v)| (*c, *v))
                        .collect()
                })
                .unwrap_or_default();
            let targets: Vec<usize> = cols
                .get(q)
                .map(|s| s.iter().copied().filter(|r| *r != p).collect())
                .unwrap_or_default();

            // Columns touched by this step leave the queue while their
            // counts change.
            queue.remove(&(cols.get(q).map_or(0, BTreeSet::len), q));
            for &(c, _) in &upper {
                queue.remove(&(cols.get(c).map_or(0, BTreeSet::len), c));
            }

            let mut lower = Vec::with_capacity(targets.len());
            for r in targets {
                let Some(row) = rows.get_mut(r) else { continue };
                let Some(arq) = row.remove(&q) else { continue };
                let f = arq / pivot;
                if !f.finite() {
                    return Err(MathError::NonFinite("LU multiplier"));
                }
                for &(c, v) in &upper {
                    let e = row.entry(c).or_insert_with(|| {
                        if let Some(col) = cols.get_mut(c) {
                            col.insert(r);
                        }
                        T::ZERO
                    });
                    *e = *e - f * v;
                }
                lower.push((r, f));
            }
            for &(c, _) in &upper {
                if let Some(col) = cols.get_mut(c) {
                    col.remove(&p);
                    queue.insert((col.len(), c));
                }
            }
            if let Some(col) = cols.get_mut(q) {
                col.clear();
            }
            if let Some(row) = rows.get_mut(p) {
                row.clear();
            }
            steps.push(Step {
                row: p,
                col: q,
                pivot,
                lower,
                upper,
            });
        }
        if steps.len() != n {
            return Err(MathError::Singular { column: 0 });
        }
        Ok(Self { size: n, steps })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Entries in the factors (pivots included): a measure of fill-in.
    pub fn nnz(&self) -> usize {
        self.steps
            .iter()
            .map(|s| 1 + s.lower.len() + s.upper.len())
            .sum()
    }

    /// Solves `A x = b` with the stored factors.
    pub fn solve(&self, b: &[T]) -> Result<Vec<T>, MathError> {
        if b.len() != self.size {
            return Err(MathError::DimensionMismatch {
                expected: self.size,
                got: b.len(),
            });
        }
        // Forward: apply the row operations of each step in order.
        let mut y = b.to_vec();
        for s in &self.steps {
            let bp = y.get(s.row).copied().unwrap_or(T::ZERO);
            if bp == T::ZERO {
                continue;
            }
            for &(r, f) in &s.lower {
                if let Some(slot) = y.get_mut(r) {
                    *slot = *slot - f * bp;
                }
            }
        }
        // Backward: each pivot row determines its pivot column's unknown.
        let mut x = vec![T::ZERO; self.size];
        for s in self.steps.iter().rev() {
            let mut acc = y.get(s.row).copied().unwrap_or(T::ZERO);
            for &(c, v) in &s.upper {
                acc = acc - v * x.get(c).copied().unwrap_or(T::ZERO);
            }
            let v = acc / s.pivot;
            if !v.finite() {
                return Err(MathError::NonFinite("solution"));
            }
            if let Some(slot) = x.get_mut(s.col) {
                *slot = v;
            }
        }
        Ok(x)
    }
}

/// Picks the pivot `(row, col)` for the next step (see the module docs).
fn choose_pivot<T: Scalar>(
    rows: &[BTreeMap<usize, T>],
    cols: &[BTreeSet<usize>],
    queue: &BTreeSet<(usize, usize)>,
) -> Result<(usize, usize), MathError> {
    // (cost, magnitude, row, col)
    let mut best: Option<(usize, f64, usize, usize)> = None;
    for (searched, &(count, c)) in queue.iter().enumerate() {
        if searched >= SEARCH_COLUMNS && best.is_some() {
            break;
        }
        let entries = cols.get(c).into_iter().flatten().filter_map(|&r| {
            let v = rows.get(r)?.get(&c)?;
            Some((r, v.magnitude()))
        });
        let col_max = entries.clone().map(|(_, m)| m).fold(0.0_f64, f64::max);
        if col_max.is_nan() || col_max <= PIVOT_EPSILON {
            // Nothing usable left in this column: the remaining submatrix,
            // and so the matrix, is singular.
            return Err(MathError::Singular { column: c });
        }
        for (r, m) in entries {
            if m.is_nan() || m < PIVOT_THRESHOLD * col_max || m <= PIVOT_EPSILON {
                continue;
            }
            let row_count = rows.get(r).map_or(0, BTreeMap::len);
            let cost = row_count
                .saturating_sub(1)
                .saturating_mul(count.saturating_sub(1));
            let better = match best {
                None => true,
                Some((bc, bm, _, _)) => cost < bc || (cost == bc && m > bm),
            };
            if better {
                best = Some((cost, m, r, c));
            }
        }
        if best.is_some_and(|b| b.0 == 0) {
            break;
        }
    }
    best.map(|(_, _, r, c)| (r, c))
        .ok_or(MathError::Singular { column: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::complex::Complex;
    use crate::linalg::solve_dense;

    fn builder(n: usize, entries: &[(usize, usize, f64)]) -> SparseBuilder {
        let mut b = SparseBuilder::new(n);
        for &(r, c, v) in entries {
            b.add(r, c, v).unwrap();
        }
        b
    }

    /// Deterministic pseudo-random numbers (no global state, no crate).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
        }
    }

    #[test]
    fn matches_dense_on_random_sparse_systems() {
        let mut rng = Lcg(7);
        let mut compared = 0;
        for n in [1usize, 2, 5, 17, 60] {
            for _ in 0..20 {
                let mut b = SparseBuilder::new(n);
                // Diagonal plus random off-diagonal entries; some diagonal
                // entries are zero to force off-diagonal pivots.
                for i in 0..n {
                    if rng.next() > 0.3 {
                        b.add(i, i, 1.0 + rng.next() * 5.0).unwrap();
                    }
                    for _ in 0..3 {
                        let j = (rng.next() * n as f64) as usize % n;
                        b.add(i, j, rng.next() * 2.0 - 1.0).unwrap();
                    }
                }
                let rhs: Vec<f64> = (0..n).map(|_| rng.next() - 0.5).collect();
                let dense = solve_dense(b.to_dense(), rhs.clone());
                let lu = SparseLu::factor(&b).and_then(|f| f.solve(&rhs));
                match (dense, lu) {
                    (Ok(d), Ok(s)) => {
                        // Residual check is independent of pivot order.
                        let a = b.to_dense();
                        for (i, row) in a.iter().enumerate() {
                            let ax: f64 = row.iter().zip(&s).map(|(a, x)| a * x).sum();
                            assert!((ax - rhs[i]).abs() < 1e-9, "n={n} residual {ax}");
                        }
                        for (x, y) in d.iter().zip(&s) {
                            assert!((x - y).abs() <= 1e-7 * (1.0 + x.abs()), "{x} vs {y}");
                        }
                        compared += 1;
                    }
                    (Err(_), Err(_)) => {}
                    // A nearly singular random matrix may be rejected by
                    // one pivot order and not the other; that is fine as
                    // long as the accepted one is accurate (checked above
                    // when both succeed).
                    _ => {}
                }
            }
        }
        assert!(compared >= 80, "only {compared} of 100 systems compared");
    }

    #[test]
    fn mna_with_zero_diagonal_and_singular_detection() {
        // V1 = 5 V from node 0 to ground, R = 1k from node 0 to node 1,
        // R = 1k from node 1 to ground. Unknowns: v0, v1, i(V1).
        let g = 1e-3;
        let b = builder(
            3,
            &[
                (0, 0, g),
                (0, 1, -g),
                (1, 0, -g),
                (1, 1, 2.0 * g),
                (0, 2, 1.0),
                (2, 0, 1.0),
            ],
        );
        let x = SparseLu::factor(&b)
            .unwrap()
            .solve(&[0.0, 0.0, 5.0])
            .unwrap();
        assert!((x[0] - 5.0).abs() < 1e-12);
        assert!((x[1] - 2.5).abs() < 1e-12);
        assert!((x[2] + 2.5e-3).abs() < 1e-15);

        // Unknown 1 never appears: singular, and the column is named.
        let b = builder(2, &[(0, 0, 1.0), (1, 0, 1.0)]);
        assert_eq!(
            SparseLu::factor(&b).unwrap_err(),
            MathError::Singular { column: 1 }
        );
        // Two dependent rows.
        let b = builder(2, &[(0, 0, 1.0), (0, 1, 1.0), (1, 0, 2.0), (1, 1, 2.0)]);
        assert!(matches!(
            SparseLu::factor(&b),
            Err(MathError::Singular { .. })
        ));
        let lu = SparseLu::factor(&builder(1, &[(0, 0, 2.0)])).unwrap();
        assert!(lu.solve(&[1.0, 2.0]).is_err());
        // Empty system.
        let lu = SparseLu::factor(&SparseBuilder::<f64>::new(0)).unwrap();
        assert_eq!(lu.solve(&[]).unwrap(), Vec::<f64>::new());
    }

    #[test]
    fn complex_systems_and_determinism() {
        let mut b = SparseBuilder::<Complex>::new(2);
        b.add(0, 0, Complex::new(1.0, 1.0)).unwrap();
        b.add(1, 1, Complex::new(0.0, 2.0)).unwrap();
        b.add(0, 1, Complex::new(1.0, 0.0)).unwrap();
        let x = SparseLu::factor(&b)
            .unwrap()
            .solve(&[Complex::new(2.0, 0.0), Complex::new(0.0, 2.0)])
            .unwrap();
        // x1 = 1, (1+j) x0 = 2 - 1 = 1 -> x0 = (1 - j)/2
        assert!((x[1].re - 1.0).abs() < 1e-15 && x[1].im.abs() < 1e-15);
        assert!((x[0].re - 0.5).abs() < 1e-15 && (x[0].im + 0.5).abs() < 1e-15);

        let mut rng = Lcg(42);
        let mut b = SparseBuilder::new(40);
        for i in 0..40 {
            b.add(i, i, 3.0 + rng.next()).unwrap();
            b.add(i, (i * 7 + 3) % 40, rng.next()).unwrap();
        }
        let rhs: Vec<f64> = (0..40).map(|i| i as f64).collect();
        let a = SparseLu::factor(&b).unwrap().solve(&rhs).unwrap();
        let c = SparseLu::factor(&b).unwrap().solve(&rhs).unwrap();
        assert_eq!(
            a.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            c.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn grid_laplacian_has_little_fill() {
        // 30x30 resistor mesh grounded at one corner through 1 S, fed with
        // 1 A at the opposite corner: Markowitz ordering must keep the
        // factors far smaller than the dense n^2.
        let k = 30;
        let n = k * k;
        let mut b = SparseBuilder::new(n);
        let id = |x: usize, y: usize| y * k + x;
        for y in 0..k {
            for x in 0..k {
                for (dx, dy) in [(1, 0), (0, 1)] {
                    let (x2, y2) = (x + dx, y + dy);
                    if x2 < k && y2 < k {
                        let (a, c) = (id(x, y), id(x2, y2));
                        b.add(a, a, 1.0).unwrap();
                        b.add(c, c, 1.0).unwrap();
                        b.add(a, c, -1.0).unwrap();
                        b.add(c, a, -1.0).unwrap();
                    }
                }
            }
        }
        b.add(0, 0, 1.0).unwrap();
        let mut rhs = vec![0.0; n];
        rhs[n - 1] = 1.0;
        let lu = SparseLu::factor(&b).unwrap();
        assert!(lu.nnz() < n * n / 10, "fill {} of {}", lu.nnz(), n * n);
        let x = lu.solve(&rhs).unwrap();
        // All current returns through the 1 S grounding conductance.
        assert!((x[0] - 1.0).abs() < 1e-9);
        // Potential rises monotonically along the diagonal.
        assert!(x[id(29, 29)] > x[id(15, 15)] && x[id(15, 15)] > x[0]);
    }
}
