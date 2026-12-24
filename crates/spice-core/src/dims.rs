//! Units of measured quantities: powers of V, A, s and the measures that
//! are not physical dimensions (dB, degrees, %, °C), followed through an
//! expression so that `avg par('v(a)*i(r1)')` reads in watts.

/// V, A, s, dB, degrees, %, °C.
const BASES: usize = 7;

/// Powers of the base units, doubled so that `V/√Hz` is exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dims([i8; BASES]);

/// What is known of the unit of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    Known(Dims),
    /// A plain number: takes the unit of what it is added to.
    Number,
    /// A parameter, or units that do not fit together.
    Unknown,
}

/// The units with a name of their own.
const NAMED: [([i8; 3], &str); 21] = [
    ([2, 0, 0], "V"),
    ([0, 2, 0], "A"),
    ([0, 0, 2], "s"),
    ([0, 0, -2], "Hz"),
    ([2, 2, 0], "W"),
    ([2, -2, 0], "Ω"),
    ([-2, 2, 0], "S"),
    ([2, 2, 2], "J"),
    ([0, 2, 2], "C"),
    ([2, 0, 2], "Vs"),
    ([2, 0, -2], "V/s"),
    ([0, 2, -2], "A/s"),
    ([2, 2, -2], "W/s"),
    ([-2, 2, 2], "F"),
    ([2, -2, 2], "H"),
    ([4, 0, 0], "V²"),
    ([0, 4, 0], "A²"),
    ([0, 0, 4], "s²"),
    ([2, 0, 1], "V/√Hz"),
    ([0, 2, 1], "A/√Hz"),
    ([4, 0, 2], "V²/Hz"),
];

impl Dims {
    pub(crate) const NONE: Self = Self([0; BASES]);
    pub(crate) const VOLT: Self = Self([2, 0, 0, 0, 0, 0, 0]);
    pub(crate) const AMPERE: Self = Self([0, 2, 0, 0, 0, 0, 0]);
    pub(crate) const SECOND: Self = Self([0, 0, 2, 0, 0, 0, 0]);
    pub(crate) const HERTZ: Self = Self([0, 0, -2, 0, 0, 0, 0]);
    pub(crate) const OHM: Self = Self([2, -2, 0, 0, 0, 0, 0]);
    pub(crate) const DECIBEL: Self = Self([0, 0, 0, 2, 0, 0, 0]);
    pub(crate) const DEGREE: Self = Self([0, 0, 0, 0, 2, 0, 0]);
    pub(crate) const PERCENT: Self = Self([0, 0, 0, 0, 0, 2, 0]);
    pub(crate) const CELSIUS: Self = Self([0, 0, 0, 0, 0, 0, 2]);
    pub(crate) const VOLT_DENSITY: Self = Self([2, 0, 1, 0, 0, 0, 0]);
    pub(crate) const AMPERE_DENSITY: Self = Self([0, 2, 1, 0, 0, 0, 0]);

    /// `self + k · other` in every power; `None` when it grows absurd.
    fn plus(self, k: i8, other: Self) -> Option<Self> {
        let mut out = self;
        for (a, b) in out.0.iter_mut().zip(other.0) {
            *a = a.checked_add(b.checked_mul(k)?)?;
        }
        Some(out)
    }

    /// The unit's name; empty for a plain ratio, `None` without a name.
    fn name(self) -> Option<&'static str> {
        let [v, a, s, others @ ..] = self.0;
        if others == [0; 4] {
            if [v, a, s] == [0; 3] {
                return Some("");
            }
            return NAMED.iter().find(|(d, _)| *d == [v, a, s]).map(|(_, n)| *n);
        }
        [
            (Self::DECIBEL, "dB"),
            (Self::DEGREE, "°"),
            (Self::PERCENT, "%"),
            (Self::CELSIUS, "°C"),
        ]
        .into_iter()
        .find(|(d, _)| *d == self)
        .map(|(_, n)| n)
    }
}

fn known(d: Option<Dims>) -> Unit {
    d.map_or(Unit::Unknown, Unit::Known)
}

impl Unit {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Known(d) => d.name().unwrap_or(""),
            Self::Number | Self::Unknown => "",
        }
    }

    /// Of a sum, a comparison's sides or the branches of a conditional.
    pub(crate) fn sum(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) if a != b => Self::Unknown,
            (Self::Known(a), _) | (_, Self::Known(a)) => Self::Known(a),
            (Self::Number, Self::Number) => Self::Number,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn times(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => known(a.plus(1, b)),
            (Self::Number, x) | (x, Self::Number) => x,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn over(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => known(a.plus(-1, b)),
            (Self::Number, Self::Known(b)) => known(Dims::NONE.plus(-1, b)),
            (x, Self::Number) => x,
            _ => Self::Unknown,
        }
    }

    /// To the power of the number `n`.
    pub(crate) fn power(self, n: f64) -> Self {
        match self {
            Self::Known(d) if n.fract() == 0.0 && n.abs() <= 8.0 => {
                known(Dims::NONE.plus(n as i8, d))
            }
            Self::Known(d) if n == 0.5 => Self::Known(d).root(),
            Self::Number => Self::Number,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn root(self) -> Self {
        match self {
            Self::Known(Dims(d)) if d.iter().all(|p| p % 2 == 0) => {
                Self::Known(Dims(d.map(|p| p / 2)))
            }
            Self::Number => Self::Number,
            _ => Self::Unknown,
        }
    }

    /// Of a slope against something in the unit `x`.
    pub(crate) fn per(self, x: Self) -> Self {
        match self {
            Self::Number => Self::Unknown,
            u => u.over(x),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_follow_the_arithmetic() {
        let (v, a, s) = (
            Unit::Known(Dims::VOLT),
            Unit::Known(Dims::AMPERE),
            Unit::Known(Dims::SECOND),
        );
        assert_eq!(v.times(a).name(), "W");
        assert_eq!(v.over(a).name(), "Ω");
        assert_eq!(v.times(a).times(s).name(), "J");
        assert_eq!(Unit::Number.over(s).name(), "Hz");
        assert_eq!(v.over(v), Unit::Known(Dims::NONE));
        assert_eq!(v.sum(Unit::Number), v);
        assert_eq!(v.sum(a), Unit::Unknown);
        assert_eq!(v.sum(Unit::Unknown), v);
        assert_eq!(v.times(Unit::Unknown), Unit::Unknown);
        assert_eq!(v.power(2.0).name(), "V²");
        assert_eq!(v.power(2.0).root(), v);
        assert_eq!(v.power(1e9), Unit::Unknown);
        // Noise power over a bandwidth, then its root.
        let density = Unit::Known(Dims::VOLT_DENSITY);
        let hz = Unit::Known(Dims::HERTZ);
        assert_eq!(density.power(2.0).name(), "V²/Hz");
        assert_eq!(density.power(2.0).times(hz).root(), v);
        // Absurd powers have no unit rather than a wrapped one.
        let mut huge = v;
        for _ in 0..12 {
            huge = huge.times(huge);
        }
        assert_eq!(huge, Unit::Unknown);
    }
}
