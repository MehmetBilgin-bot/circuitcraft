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
    // Decimal prefixes shift the exponent, so `100n` is exactly the
    // number 100e-9 is (not 100 times the rounded 1e-9).
    let exp10 = if lower.starts_with("meg") {
        Some(6)
    } else if lower.starts_with("mil") {
        None
    } else {
        match lower.chars().next() {
            None => Some(0),
            Some('t') => Some(12),
            Some('g') => Some(9),
            Some('k') => Some(3),
            Some('m') => Some(-3),
            Some('u') | Some('µ') => Some(-6),
            Some('n') => Some(-9),
            Some('p') => Some(-12),
            Some('f') => Some(-15),
            Some(c) if c.is_alphabetic() || c == 'Ω' => Some(0),
            Some(_) => return Err(err("unknown suffix")),
        }
    };
    let v = match exp10 {
        None => base * 25.4e-6,
        Some(0) => base,
        Some(shift) => {
            let (digits, exp) = match num.find(['e', 'E']) {
                Some(i) => (
                    num.get(..i).unwrap_or(""),
                    num.get(i + 1..).and_then(|e| e.parse::<i32>().ok()),
                ),
                None => (num, Some(0)),
            };
            exp.and_then(|e| e.checked_add(shift))
                .and_then(|e| format!("{digits}e{e}").parse::<f64>().ok())
                .unwrap_or(base * 10f64.powi(shift))
        }
    };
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
        // Prefixes are exact decimal shifts.
        assert_eq!(parse_si("100n").unwrap(), 1e-7);
        assert_eq!(parse_si("0.1u").unwrap(), 1e-7);
        assert_eq!(parse_si("3.3p").unwrap(), 3.3e-12);
        assert_eq!(parse_si("1.5e2k").unwrap(), 1.5e5);
        assert_eq!(parse_si("-.5m").unwrap(), -5e-4);
        assert_eq!(parse_si("10mil").unwrap(), 10.0 * 25.4e-6);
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
