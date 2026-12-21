//! Strongly typed engineering quantities.
//!
//! Electrical quantities are `f64` newtypes (SI base units). Board lengths use
//! fixed-point nanometres ([`Nm`]) so that geometry is exact and reproducible.

use crate::MathError;
use serde::{Deserialize, Serialize};

macro_rules! si_quantity {
    ($(#[$m:meta])* $name:ident, $unit:literal) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub f64);

        impl $name {
            /// SI unit symbol of this quantity.
            pub const UNIT: &'static str = $unit;

            /// Returns the raw SI value.
            pub fn value(self) -> f64 {
                self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}{}", format_si(self.0), $unit)
            }
        }
    };
}

si_quantity!(
    /// Resistance in ohms.
    Ohms,
    "Ω"
);
si_quantity!(
    /// Capacitance in farads.
    Farads,
    "F"
);
si_quantity!(
    /// Inductance in henries.
    Henries,
    "H"
);
si_quantity!(
    /// Electric potential in volts.
    Volts,
    "V"
);
si_quantity!(
    /// Current in amperes.
    Amps,
    "A"
);
si_quantity!(
    /// Time in seconds.
    Seconds,
    "s"
);
si_quantity!(
    /// Frequency in hertz.
    Hertz,
    "Hz"
);

/// Fixed-point board length in nanometres.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Nm(pub i64);

impl Nm {
    pub const PER_MM: i64 = 1_000_000;
    pub const PER_MIL: i64 = 25_400;

    /// Converts millimetres to nanometres, rounding to the nearest nanometre.
    pub fn from_mm(mm: f64) -> Result<Self, MathError> {
        to_fixed(mm * Self::PER_MM as f64)
    }

    /// Converts mils (thousandths of an inch) to nanometres.
    pub fn from_mil(mil: f64) -> Result<Self, MathError> {
        to_fixed(mil * Self::PER_MIL as f64)
    }

    pub fn to_mm(self) -> f64 {
        self.0 as f64 / Self::PER_MM as f64
    }

    pub fn to_mil(self) -> f64 {
        self.0 as f64 / Self::PER_MIL as f64
    }
}

fn to_fixed(v: f64) -> Result<Nm, MathError> {
    if !v.is_finite() || v.abs() > 9.0e18 {
        return Err(MathError::NonFinite("length out of range"));
    }
    Ok(Nm(v.round() as i64))
}

/// Parses a SPICE-style engineering value such as `4.7k`, `10u`, `2meg`, `1e-9`
/// or `100n`. Trailing unit letters after the multiplier (e.g. `10uF`) are ignored.
pub fn parse_si(input: &str) -> Result<f64, MathError> {
    let s = input.trim();
    let err = |reason| MathError::Parse {
        input: input.to_owned(),
        reason,
    };
    if s.is_empty() {
        return Err(err("empty value"));
    }
    if s.len() > 64 {
        return Err(err("value too long"));
    }
    // Split the longest numeric prefix.
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let ok = c.is_ascii_digit()
            || c == '.'
            || c == '+'
            || c == '-'
            || ((c == 'e' || c == 'E')
                && s.get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .is_some_and(|n| n.is_ascii_digit() || n == '-' || n == '+'));
        if !ok {
            break;
        }
        end = i + c.len_utf8();
    }
    let (num, rest) = (s.get(..end).unwrap_or(""), s.get(end..).unwrap_or(""));
    let base: f64 = num.parse().map_err(|_| err("invalid number"))?;
    let lower = rest.to_ascii_lowercase();
    let mult = if lower.starts_with("meg") {
        1e6
    } else if lower.starts_with("mil") {
        25.4e-6
    } else {
        match lower.chars().next() {
            None => 1.0,
            Some('t') => 1e12,
            Some('g') => 1e9,
            Some('k') => 1e3,
            Some('m') => 1e-3,
            Some('u') | Some('µ') => 1e-6,
            Some('n') => 1e-9,
            Some('p') => 1e-12,
            Some('f') => 1e-15,
            Some(c) if c.is_alphabetic() || c == 'Ω' => 1.0,
            Some(_) => return Err(err("unknown suffix")),
        }
    };
    let v = base * mult;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(err("value is not finite"))
    }
}

/// Formats a value with an engineering SI prefix (e.g. `4.7k`).
pub fn format_si(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return format!("{v}");
    }
    const PREFIXES: [(f64, &str); 9] = [
        (1e12, "T"),
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "µ"),
        (1e-9, "n"),
        (1e-12, "p"),
    ];
    let a = v.abs();
    for (scale, p) in PREFIXES {
        if a >= scale {
            return format!("{}{}", trim_num(v / scale), p);
        }
    }
    format!("{}f", trim_num(v / 1e-15))
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_engineering_suffixes() {
        assert_eq!(parse_si("4.7k").unwrap(), 4700.0);
        assert!((parse_si("10uF").unwrap() - 10e-6).abs() < 1e-18);
        assert_eq!(parse_si("2meg").unwrap(), 2e6);
        assert_eq!(parse_si("1e-9").unwrap(), 1e-9);
        assert_eq!(parse_si("1E3").unwrap(), 1e3);
        assert_eq!(parse_si("5V").unwrap(), 5.0);
    }

    #[test]
    fn rejects_hostile_input() {
        for bad in ["", "abc", "1e999", "--", "1?", &"9".repeat(200)] {
            assert!(parse_si(bad).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn fixed_point_lengths_round_trip() {
        assert_eq!(Nm::from_mm(1.0).unwrap(), Nm(1_000_000));
        assert_eq!(Nm::from_mil(10.0).unwrap(), Nm(254_000));
        assert!((Nm(254_000).to_mil() - 10.0).abs() < 1e-12);
        assert!(Nm::from_mm(f64::NAN).is_err());
    }

    #[test]
    fn formats_prefixes() {
        assert_eq!(format_si(4700.0), "4.7k");
        assert_eq!(format_si(1e-6), "1µ");
        assert_eq!(Ohms(1000.0).to_string(), "1kΩ");
    }
}
