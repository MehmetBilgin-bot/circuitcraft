//! Forward-mode automatic differentiation for the MOSFET models: a value
//! carried together with its slopes with respect to the three controlling
//! voltages, so that device equations written once give exact derivatives.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// A value with its derivatives with respect to `(vgs, vds, vbs)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dual {
    pub v: f64,
    pub d: [f64; 3],
}

fn zip3(a: [f64; 3], b: [f64; 3], f: impl Fn(f64, f64) -> f64) -> [f64; 3] {
    let [a0, a1, a2] = a;
    let [b0, b1, b2] = b;
    [f(a0, b0), f(a1, b1), f(a2, b2)]
}

pub(crate) fn scale3(a: [f64; 3], k: f64) -> [f64; 3] {
    let [a0, a1, a2] = a;
    [a0 * k, a1 * k, a2 * k]
}

impl Dual {
    pub(crate) const fn constant(v: f64) -> Dual {
        Dual { v, d: [0.0; 3] }
    }

    /// The input `v` that is unknown number `slot` (0, 1 or 2).
    pub(crate) fn input(v: f64, slot: usize) -> Dual {
        let mut d = [0.0; 3];
        if let Some(x) = d.get_mut(slot) {
            *x = 1.0;
        }
        Dual { v, d }
    }

    /// Applies `f` with derivative `df` at `self.v` (the chain rule).
    fn chain(self, f: f64, df: f64) -> Dual {
        Dual {
            v: f,
            d: scale3(self.d, df),
        }
    }

    pub(crate) fn sqrt(self) -> Dual {
        let s = self.v.sqrt();
        self.chain(s, 0.5 / s)
    }

    pub(crate) fn exp(self) -> Dual {
        let e = self.v.exp();
        self.chain(e, e)
    }

    pub(crate) fn ln(self) -> Dual {
        self.chain(self.v.ln(), 1.0 / self.v)
    }

    pub(crate) fn powi(self, n: i32) -> Dual {
        self.chain(self.v.powi(n), f64::from(n) * self.v.powi(n - 1))
    }

    /// `self^k` for a positive base.
    pub(crate) fn powf(self, k: f64) -> Dual {
        if self.v > 0.0 {
            let f = self.v.powf(k);
            self.chain(f, k * f / self.v)
        } else {
            Dual::constant(0.0)
        }
    }

    pub(crate) fn recip(self) -> Dual {
        let r = 1.0 / self.v;
        self.chain(r, -r * r)
    }

    pub(crate) fn min(self, o: Dual) -> Dual {
        if o.v < self.v { o } else { self }
    }

    pub(crate) fn max(self, o: Dual) -> Dual {
        if o.v > self.v { o } else { self }
    }
}

impl Add for Dual {
    type Output = Dual;
    fn add(self, o: Dual) -> Dual {
        Dual {
            v: self.v + o.v,
            d: zip3(self.d, o.d, |a, b| a + b),
        }
    }
}

impl Sub for Dual {
    type Output = Dual;
    fn sub(self, o: Dual) -> Dual {
        Dual {
            v: self.v - o.v,
            d: zip3(self.d, o.d, |a, b| a - b),
        }
    }
}

/// The product rule.
fn product(x: Dual, y: Dual) -> Dual {
    Dual {
        v: x.v * y.v,
        d: zip3(x.d, y.d, |a, b| a * y.v + x.v * b),
    }
}

impl Mul for Dual {
    type Output = Dual;
    fn mul(self, o: Dual) -> Dual {
        product(self, o)
    }
}

impl Div for Dual {
    type Output = Dual;
    fn div(self, o: Dual) -> Dual {
        product(self, o.recip())
    }
}

impl Neg for Dual {
    type Output = Dual;
    fn neg(self) -> Dual {
        Dual {
            v: -self.v,
            d: scale3(self.d, -1.0),
        }
    }
}

impl Add<f64> for Dual {
    type Output = Dual;
    fn add(self, k: f64) -> Dual {
        Dual {
            v: self.v + k,
            d: self.d,
        }
    }
}

impl Sub<f64> for Dual {
    type Output = Dual;
    fn sub(self, k: f64) -> Dual {
        self + -k
    }
}

impl Mul<f64> for Dual {
    type Output = Dual;
    fn mul(self, k: f64) -> Dual {
        Dual {
            v: self.v * k,
            d: scale3(self.d, k),
        }
    }
}

impl Div<f64> for Dual {
    type Output = Dual;
    fn div(self, k: f64) -> Dual {
        self * (1.0 / k)
    }
}

impl Add<Dual> for f64 {
    type Output = Dual;
    fn add(self, x: Dual) -> Dual {
        x + self
    }
}

impl Sub<Dual> for f64 {
    type Output = Dual;
    fn sub(self, x: Dual) -> Dual {
        -x + self
    }
}

impl Div<Dual> for f64 {
    type Output = Dual;
    fn div(self, x: Dual) -> Dual {
        let q = self / x.v;
        x.chain(q, -q / x.v)
    }
}

impl Mul<Dual> for f64 {
    type Output = Dual;
    fn mul(self, x: Dual) -> Dual {
        x * self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_numbers_follow_the_chain_rule() {
        let x = Dual::input(2.0, 0);
        let y = Dual::input(3.0, 1);
        let f = (x * y + x.sqrt()).exp() / (y - 1.0) * 2.0;
        let value = |a: f64, b: f64| (a * b + a.sqrt()).exp() / (b - 1.0) * 2.0;
        assert!((f.v - value(2.0, 3.0)).abs() < 1e-9 * f.v);
        let h = 1e-6;
        let dx = (value(2.0 + h, 3.0) - value(2.0 - h, 3.0)) / (2.0 * h);
        let dy = (value(2.0, 3.0 + h) - value(2.0, 3.0 - h)) / (2.0 * h);
        let [fx, fy, fz] = f.d;
        assert!((fx - dx).abs() < 1e-6 * dx.abs() && (fy - dy).abs() < 1e-6 * dy.abs());
        assert_eq!(fz, 0.0);
        assert_eq!(x.powi(3).d, [12.0, 0.0, 0.0]);
        assert_eq!(x.ln().d, [0.5, 0.0, 0.0]);
        assert_eq!(x.min(y).v, 2.0);
        assert_eq!(x.max(y).v, 3.0);
    }
}
