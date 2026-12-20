//! Parser for a small, documented subset of the classic Berkeley SPICE netlist
//! format (public, decades-old interchange format). Anything outside the subset
//! is rejected with a "not yet supported" error rather than guessed.
//!
//! Supported cards: title line, `*` comments, `;` trailing comments, `+`
//! continuation, `R C L V I` elements, `DC`, `PULSE(...)`, `SIN(...)` sources,
//! `.op`, `.tran tstep tstop [tstart [tmax]]`, `.dc src start stop step`,
//! `.control ... .endc` (skipped), `.end`.

use crate::analysis::{DcSweepSpec, IntegrationMethod, TranSpec};
use crate::circuit::{Circuit, ElementKind};
use crate::error::{Result, SpiceError};
use crate::waveform::Waveform;
use cc_math::units::parse_si;

pub const MAX_NETLIST_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Directive {
    Op,
    Tran(TranSpec),
    Dc(DcSweepSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Netlist {
    pub title: String,
    pub circuit: Circuit,
    pub analyses: Vec<Directive>,
}

fn perr(line: usize, message: impl Into<String>) -> SpiceError {
    SpiceError::Parse {
        line,
        message: message.into(),
    }
}

pub fn parse(text: &str) -> Result<Netlist> {
    if text.len() > MAX_NETLIST_BYTES {
        return Err(SpiceError::Limit(format!(
            "netlist larger than {MAX_NETLIST_BYTES} bytes"
        )));
    }
    let mut lines = text.lines().enumerate();
    let title = lines
        .next()
        .map(|(_, l)| l.trim().to_owned())
        .unwrap_or_default();

    // Join continuation lines, strip comments.
    let mut cards: Vec<(usize, String)> = Vec::new();
    for (i, raw) in lines {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            match cards.last_mut() {
                Some((_, prev)) => {
                    prev.push(' ');
                    prev.push_str(rest);
                }
                None => return Err(perr(i + 1, "continuation line without a preceding card")),
            }
        } else {
            cards.push((i + 1, line.to_owned()));
        }
    }

    let mut circuit = Circuit::new();
    let mut analyses = Vec::new();
    let mut in_control = false;
    for (ln, card) in cards {
        let lower = card.to_ascii_lowercase();
        if in_control {
            if lower.starts_with(".endc") {
                in_control = false;
            }
            continue;
        }
        let tokens: Vec<String> = lower
            .replace(['(', ')', ','], " ")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let Some(head) = tokens.first() else { continue };
        if head.starts_with('.') {
            match head.as_str() {
                ".end" => break,
                ".control" => in_control = true,
                ".op" => analyses.push(Directive::Op),
                ".tran" => analyses.push(Directive::Tran(parse_tran(ln, &tokens)?)),
                ".dc" => analyses.push(Directive::Dc(parse_dc(ln, &tokens)?)),
                other => return Err(perr(ln, format!("not yet supported: directive {other}"))),
            }
            continue;
        }
        let (name, pos, neg) = match (tokens.first(), tokens.get(1), tokens.get(2)) {
            (Some(n), Some(p), Some(m)) => (n.as_str(), p.as_str(), m.as_str()),
            _ => return Err(perr(ln, "element card needs a name and two nodes")),
        };
        let rest = tokens.get(3..).unwrap_or(&[]);
        let kind = match name.chars().next() {
            Some('r') => ElementKind::Resistor {
                ohms: single_value(ln, rest)?,
            },
            Some('c') => ElementKind::Capacitor {
                farads: single_value(ln, rest)?,
            },
            Some('l') => ElementKind::Inductor {
                henries: single_value(ln, rest)?,
            },
            Some('v') => ElementKind::VoltageSource {
                wave: parse_source(ln, rest)?,
            },
            Some('i') => ElementKind::CurrentSource {
                wave: parse_source(ln, rest)?,
            },
            _ => {
                return Err(perr(
                    ln,
                    format!("not yet supported: element type of {name:?}"),
                ));
            }
        };
        circuit
            .add_between(name, kind, pos, neg)
            .map_err(|e| perr(ln, e.to_string()))?;
    }
    Ok(Netlist {
        title,
        circuit,
        analyses,
    })
}

fn value(ln: usize, tok: &str) -> Result<f64> {
    parse_si(tok).map_err(|e| perr(ln, e.to_string()))
}

fn single_value(ln: usize, rest: &[String]) -> Result<f64> {
    match rest {
        [v] => value(ln, v),
        [] => Err(perr(ln, "missing value")),
        _ => Err(perr(ln, "not yet supported: element model parameters")),
    }
}

fn values(ln: usize, toks: &[String], min: usize, max: usize, what: &str) -> Result<Vec<f64>> {
    if toks.len() < min || toks.len() > max {
        return Err(perr(
            ln,
            format!(
                "{what} expects {min}..={max} parameters, got {}",
                toks.len()
            ),
        ));
    }
    toks.iter().map(|t| value(ln, t)).collect()
}

fn parse_source(ln: usize, rest: &[String]) -> Result<Waveform> {
    let mut toks = rest;
    if toks.first().is_some_and(|t| t == "dc") {
        toks = toks.get(1..).unwrap_or(&[]);
    }
    match toks.first().map(String::as_str) {
        None => Err(perr(ln, "source needs a value")),
        Some("ac") => Err(perr(ln, "not yet supported: AC source specification")),
        Some("pulse") => {
            let v = values(ln, toks.get(1..).unwrap_or(&[]), 2, 7, "PULSE")?;
            let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
            Ok(Waveform::Pulse {
                v1: g(0),
                v2: g(1),
                delay: g(2),
                rise: g(3),
                fall: g(4),
                width: g(5),
                period: g(6),
            })
        }
        Some("sin") => {
            let v = values(ln, toks.get(1..).unwrap_or(&[]), 3, 5, "SIN")?;
            let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
            Ok(Waveform::Sine {
                offset: g(0),
                amplitude: g(1),
                freq: g(2),
                delay: g(3),
                damping: g(4),
            })
        }
        Some(_) => Ok(Waveform::dc(single_value(ln, toks)?)),
    }
}

fn parse_tran(ln: usize, t: &[String]) -> Result<TranSpec> {
    let v = values(ln, t.get(1..).unwrap_or(&[]), 2, 4, ".tran")?;
    let (tstep, tstop) = (
        v.first().copied().unwrap_or(0.0),
        v.get(1).copied().unwrap_or(0.0),
    );
    if v.get(2).is_some_and(|ts| *ts != 0.0) {
        return Err(perr(ln, "not yet supported: non-zero .tran tstart"));
    }
    // An explicit tmax tighter than tstep refines the internal step.
    let tstep = v.get(3).map_or(tstep, |tmax| tstep.min(*tmax));
    Ok(TranSpec {
        tstep,
        tstop,
        method: IntegrationMethod::Trapezoidal,
    })
}

fn parse_dc(ln: usize, t: &[String]) -> Result<DcSweepSpec> {
    let source = t
        .get(1)
        .cloned()
        .ok_or_else(|| perr(ln, ".dc needs a source name"))?;
    let v = values(ln, t.get(2..).unwrap_or(&[]), 3, 3, ".dc")?;
    let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
    Ok(DcSweepSpec {
        source,
        start: g(0),
        stop: g(1),
        step: g(2),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cards() {
        let n = parse(
            "title\n* comment\nV1 a 0 DC 5 ; trailing\nR1 a b 1k\n+\nC1 b 0 10n\n.control\nrun\n.endc\n.op\n.tran 1u 1m\n.end\nR9 junk",
        )
        .unwrap();
        assert_eq!(n.title, "title");
        assert_eq!(n.circuit.elements().len(), 3);
        assert_eq!(n.analyses.len(), 2);
    }

    #[test]
    fn rejects_hostile_netlists() {
        for bad in [
            "t\nR1 a\n",
            "t\nR1 a b\n",
            "t\nR1 a b -5\n",
            "t\nR1 a b 1k\nR1 a b 2k\n",
            "t\nQ1 c b e model\n",
            "t\n.include evil.lib\n",
            "t\n+ 1k\n",
            "t\nV1 a 0 PULSE(1)\n",
            "t\nV1 a 0 AC 1\n",
            "t\nR1 a b 1k\n.tran 1u\n",
            "t\nR1 a b 1e400\n",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(parse("").is_ok());
    }
}
