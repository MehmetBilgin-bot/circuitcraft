//! Netlist parameters: `.param` cards, subcircuit `PARAMS:` and `{expr}`
//! (or `'expr'`) values in cards.
//!
//! Scoping follows what SPICE decks rely on (checked against ngspice as a
//! black box): a parameter may be used before the card that defines it,
//! the last definition of a name in one scope wins, a subcircuit
//! instance sees its own parameters (instance values replace the
//! definition's defaults, and defaults may use them), then its local
//! `.param` cards, then whatever the level that placed it sees, up to the
//! deck's `.param` cards.

use crate::error::{Result, SpiceError};
use crate::expr::Expr;
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Most parameters defined in one scope.
pub const MAX_PARAMS: usize = 4096;
/// Bytes of expression text a whole deck may evaluate (bounds the work of
/// a small deck that places a heavily parametrised subcircuit many times).
pub const MAX_PARAM_WORK: usize = 64 * 1024 * 1024;

fn perr(line: usize, message: impl Into<String>) -> SpiceError {
    SpiceError::Parse {
        line,
        message: message.into(),
    }
}

/// One `name=expression` definition and the line it is on.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    pub line: usize,
    pub name: String,
    /// Expression text without braces or quotes.
    pub expr: String,
}

/// Parameter values visible at one level.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Params<'p> {
    values: BTreeMap<String, f64>,
    parent: Option<&'p Params<'p>>,
}

impl Params<'_> {
    pub fn get(&self, name: &str) -> Option<f64> {
        let mut at = Some(self);
        while let Some(p) = at {
            if let Some(v) = p.values.get(name) {
                return Some(*v);
            }
            at = p.parent;
        }
        None
    }
}

/// Evaluation budget shared by one parse.
#[derive(Debug)]
pub struct Budget(usize);

impl Default for Budget {
    fn default() -> Self {
        Self(MAX_PARAM_WORK)
    }
}

impl Budget {
    fn spend(&mut self, expr: &str) -> Result<()> {
        self.0 = self.0.checked_sub(expr.len() + 1).ok_or_else(|| {
            SpiceError::Limit(format!(
                "parameter expressions need more than {MAX_PARAM_WORK} bytes of evaluation"
            ))
        })?;
        Ok(())
    }
}

/// Evaluates one expression with the values of `params`.
pub fn eval(line: usize, expr: &str, params: &Params<'_>, budget: &mut Budget) -> Result<f64> {
    budget.spend(expr)?;
    Expr::parse(expr)
        .and_then(|e| e.eval(&|n| params.get(n)))
        .map_err(|e| perr(line, e))
}

/// Splits `a=1 b = {x*2} c='y'` into definitions. A value is a braced or
/// quoted expression (which may contain blanks) or a run of non-blanks.
pub fn assignments(line: usize, text: &str) -> Result<Vec<ParamDef>> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(perr(
                line,
                format!("expected `name=value`, found {:?}", short(rest)),
            ));
        }
        let Some(tail) = tail.trim_start().strip_prefix('=') else {
            return Err(perr(line, format!("parameter {name} needs `={{value}}`")));
        };
        let tail = tail.trim_start();
        let (expr, tail) = if let Some(inner) = tail.strip_prefix('{') {
            let close = closing_brace(inner)
                .ok_or_else(|| perr(line, format!("parameter {name}: `{{` without `}}`")))?;
            (
                inner.get(..close).unwrap_or(""),
                inner.get(close + 1..).unwrap_or(""),
            )
        } else if let Some(inner) = tail.strip_prefix('\'') {
            let close = inner
                .find('\'')
                .ok_or_else(|| perr(line, format!("parameter {name}: unclosed quote")))?;
            (
                inner.get(..close).unwrap_or(""),
                inner.get(close + 1..).unwrap_or(""),
            )
        } else {
            let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
            tail.split_at(end)
        };
        if expr.trim().is_empty() {
            return Err(perr(line, format!("parameter {name} has no value")));
        }
        if out.len() >= MAX_PARAMS {
            return Err(SpiceError::Limit(format!(
                "more than {MAX_PARAMS} parameters in one place"
            )));
        }
        out.push(ParamDef {
            line,
            name: name.to_ascii_lowercase(),
            expr: expr.trim().to_owned(),
        });
        rest = tail.trim_start();
    }
    Ok(out)
}

fn short(s: &str) -> &str {
    s.get(..s.char_indices().nth(24).map_or(s.len(), |(i, _)| i))
        .unwrap_or(s)
}

/// Offset of the `}` closing a `{` just before `s` (braces may nest).
fn closing_brace(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Evaluates the definitions of one scope (any order; the last
/// definition of a name wins) on top of `fixed` values, which win over
/// definitions of the same name, and the scope `parent`.
pub fn resolve<'p>(
    defs: &[ParamDef],
    fixed: BTreeMap<String, f64>,
    parent: Option<&'p Params<'p>>,
    budget: &mut Budget,
) -> Result<Params<'p>> {
    if defs.len() > MAX_PARAMS {
        return Err(SpiceError::Limit(format!(
            "more than {MAX_PARAMS} parameters in one scope"
        )));
    }
    let mut parsed: BTreeMap<&str, (usize, Expr)> = BTreeMap::new();
    for d in defs {
        if fixed.contains_key(&d.name) {
            continue;
        }
        let e =
            Expr::parse(&d.expr).map_err(|e| perr(d.line, format!("parameter {}: {e}", d.name)))?;
        parsed.insert(d.name.as_str(), (d.line, e));
    }
    let mut scope = Params {
        values: fixed,
        parent,
    };
    // Depth-first over the dependencies, with an explicit stack so a long
    // chain `a1={a2} a2={a3} ...` cannot exhaust the call stack.
    let mut visiting: Vec<(&str, Vec<String>, usize)> = Vec::new();
    for root in parsed.keys().copied().collect::<Vec<_>>() {
        if scope.values.contains_key(root) {
            continue;
        }
        let deps = |n: &str| -> Vec<String> {
            parsed
                .get(n)
                .map(|(_, e)| e.names().into_iter().collect())
                .unwrap_or_default()
        };
        visiting.push((root, deps(root), 0));
        while let Some((name, list, next)) = visiting.last_mut() {
            if let Some(dep) = list.get(*next).cloned() {
                *next += 1;
                if !parsed.contains_key(dep.as_str()) || scope.values.contains_key(&dep) {
                    continue;
                }
                if let Some(pos) = visiting.iter().position(|(n, _, _)| *n == dep) {
                    let cycle: Vec<&str> = visiting
                        .get(pos..)
                        .unwrap_or(&[])
                        .iter()
                        .map(|(n, _, _)| *n)
                        .collect();
                    let line = parsed.get(dep.as_str()).map_or(0, |(l, _)| *l);
                    return Err(perr(
                        line,
                        format!(
                            "parameters depend on each other: {} -> {dep}",
                            cycle.join(" -> ")
                        ),
                    ));
                }
                let Some((key, _)) = parsed.get_key_value(dep.as_str()) else {
                    continue;
                };
                let key: &str = key;
                visiting.push((key, deps(key), 0));
                continue;
            }
            let name: &str = name;
            if let Some((line, e)) = parsed.get(name) {
                budget.spend(e.text())?;
                let v = e
                    .eval(&|n| scope.get(n))
                    .map_err(|err| perr(*line, format!("parameter {name}: {err}")))?;
                scope.values.insert(name.to_owned(), v);
            }
            visiting.pop();
        }
    }
    Ok(scope)
}

/// Replaces each `{expr}` and `'expr'` of a card by its value.
pub fn substitute<'c>(
    line: usize,
    card: &'c str,
    params: &Params<'_>,
    budget: &mut Budget,
) -> Result<Cow<'c, str>> {
    if !card.contains(['{', '\'', '}']) {
        return Ok(Cow::Borrowed(card));
    }
    let mut out = String::with_capacity(card.len());
    let mut rest = card;
    while let Some(start) = rest.find(['{', '\'']) {
        out.push_str(rest.get(..start).unwrap_or(""));
        let open = rest.get(start..).and_then(|s| s.chars().next());
        let after = rest.get(start + 1..).unwrap_or("");
        let close = match open {
            Some('{') => closing_brace(after),
            _ => after.find('\''),
        }
        .ok_or_else(|| {
            perr(
                line,
                "an expression is not closed (`{` without `}` or an odd `'`)",
            )
        })?;
        let expr = after.get(..close).unwrap_or("");
        let v = eval(line, expr, params, budget)?;
        out.push_str(&format!("{v:e}"));
        rest = after.get(close + 1..).unwrap_or("");
    }
    if rest.contains('}') {
        return Err(perr(line, "`}` without `{`"));
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs(text: &str) -> Vec<ParamDef> {
        assignments(1, text).unwrap()
    }

    #[test]
    fn assignments_split_braced_quoted_and_bare_values() {
        let d = defs("a=1k B = {x * 2}  c='y + 1' d=a*2");
        let got: Vec<(&str, &str)> = d
            .iter()
            .map(|d| (d.name.as_str(), d.expr.as_str()))
            .collect();
        assert_eq!(
            got,
            [("a", "1k"), ("b", "x * 2"), ("c", "y + 1"), ("d", "a*2")]
        );
        for (bad, want) in [
            ("=1", "expected"),
            ("1a=2", "expected"),
            ("a", "needs"),
            ("a={1", "without"),
            ("a='1", "unclosed"),
            ("a=", "no value"),
            ("a={ }", "no value"),
        ] {
            let e = assignments(3, bad).unwrap_err().to_string();
            assert!(e.contains(want), "{bad}: {e}");
        }
    }

    #[test]
    fn resolution_allows_forward_references_and_last_wins() {
        let mut b = Budget::default();
        let p = resolve(
            &defs("b={a*2} a=1k a=2k c={b+a}"),
            BTreeMap::new(),
            None,
            &mut b,
        )
        .unwrap();
        assert_eq!(p.get("a"), Some(2e3));
        assert_eq!(p.get("b"), Some(4e3));
        assert_eq!(p.get("c"), Some(6e3));
        // A child scope: fixed values win over defaults, defaults see them,
        // and unknown names fall through to the parent.
        let fixed = BTreeMap::from([("r".to_owned(), 3e3)]);
        let child = resolve(&defs("r=1k r2={r*2} s={c}"), fixed, Some(&p), &mut b).unwrap();
        assert_eq!(child.get("r2"), Some(6e3));
        assert_eq!(child.get("s"), Some(6e3));
        assert_eq!(child.get("a"), Some(2e3));
        assert_eq!(child.get("zz"), None);
    }

    #[test]
    fn cycles_unknown_names_and_budget_are_errors() {
        let mut b = Budget::default();
        let e = resolve(&defs("a={b} b={c} c={a}"), BTreeMap::new(), None, &mut b)
            .unwrap_err()
            .to_string();
        assert!(e.contains("depend on each other"), "{e}");
        let e = resolve(&defs("a={a+1}"), BTreeMap::new(), None, &mut b)
            .unwrap_err()
            .to_string();
        assert!(e.contains("depend on each other"), "{e}");
        let e = resolve(&defs("a={nope}"), BTreeMap::new(), None, &mut b)
            .unwrap_err()
            .to_string();
        assert!(e.contains("unknown parameter nope"), "{e}");
        // A long chain resolves without deep recursion.
        let chain: String = (0..2000)
            .map(|i| format!("p{i}={{p{}+1}} ", i + 1))
            .collect();
        let p = resolve(
            &defs(&format!("{chain} p2000=0")),
            BTreeMap::new(),
            None,
            &mut b,
        )
        .unwrap();
        assert_eq!(p.get("p0"), Some(2000.0));
        let mut tiny = Budget(10);
        assert!(matches!(
            resolve(
                &defs("a=1 b=2 c=3 d=4 e=5 f=6"),
                BTreeMap::new(),
                None,
                &mut tiny
            ),
            Err(SpiceError::Limit(_))
        ));
    }

    #[test]
    fn substitution_replaces_braces_and_quotes_exactly() {
        let mut b = Budget::default();
        let p = resolve(&defs("r=1k c=1u"), BTreeMap::new(), None, &mut b).unwrap();
        let s = substitute(1, "r1 a b {r*2} tc1='1/3'", &p, &mut b).unwrap();
        assert_eq!(s, "r1 a b 2e3 tc1=3.333333333333333e-1");
        assert_eq!(substitute(1, "c1 a 0 1u", &p, &mut b).unwrap(), "c1 a 0 1u");
        let tau: f64 = substitute(1, "{1/(2*pi*r*c)}", &p, &mut b)
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(tau, 1.0 / (2.0 * std::f64::consts::PI * 1e3 * 1e-6));
        for bad in [
            "r1 a b {r",
            "r1 a b 'r",
            "r1 a b r}",
            "r1 a b {nope}",
            "r1 a b {1/0}",
        ] {
            assert!(substitute(4, bad, &p, &mut b).is_err(), "{bad}");
        }
    }
}
