//! Measurement scripts: SPICE `.meas` statements over the results of any
//! analysis, with the analyses themselves, parameters and limits.
//!
//! ```text
//! .param vdd=5
//! .tran 1u 2m
//! .meas tran top   MAX v(out)
//! .meas tran rise  TRIG v(out) VAL='0.1*top' RISE=1 TARG v(out) VAL='0.9*top' RISE=1 HIGH=200u
//! .ac dec 50 10 1meg
//! .meas ac gain    MAX vdb(out)
//! .meas ac corner  WHEN vdb(out)='gain-3.0103' FALL=1 LOW=900 HIGH=1.1k
//! .meas spread     PARAM='corner*rise'
//! ```
//!
//! The statements are those of the classic `.meas` card (ngspice's manual,
//! chapter "Measurements after Op, Ac and Transient Analysis"; checked
//! against ngspice run as a black box):
//!
//! * `TRIG … TARG …`: from one event to another; an event is
//!   `v(a) VAL=x` (or `v(a)=x`) with `RISE`, `FALL` or `CROSS` `=n|LAST`
//!   and `TD=`, or `AT=x`;
//! * `WHEN v(a)=x` / `WHEN v(a)=v(b)`, `FIND v(c) WHEN …`, `FIND v(c) AT=x`,
//!   `DERIV v(c) AT=x` / `WHEN …`;
//! * `AVG RMS MIN MAX PP INTEG MIN_AT MAX_AT` of a signal, `FROM=`/`TO=`;
//! * `PARAM='expression'` of the results before it.
//!
//! Beyond the card: any value may be an expression of parameters and of
//! *earlier results*, also of another analysis; a signal may be an
//! expression (`par('v(a)*i(r1)')`, `'v(a)*i(r1)'`); `LOW=` and `HIGH=`
//! make a statement a test; `op`, `noise` and `four` have measurements
//! too; and a statement belongs to the nearest analysis card of its kind
//! above it, so one script can run several.
//!
//! In `ac`, `v(out)` is the magnitude, `vdb`, `vp` (degrees, continuous
//! over the sweep), `vr` and `vi` its other parts, and likewise for
//! currents. `noise` has `onoise` and `inoise` (densities) and
//! `onoise_total`, `inoise_total`; `four` has `thd(v(out))` (%),
//! `dc(…)`, `mag(…, n)` and `phase(…, n)`.
//!
//! Between the solver's points curves are straight lines, over the
//! logarithm of the frequency in `ac` and `noise`.

use crate::analysis::{AcResult, DcSweepResult, OpResult, TranResult};
use crate::dims::{Dims, Unit};
use crate::error::{Result, SpiceError};
use crate::expr::Expr;
use crate::fourier::{FourierPeriod, FourierResult};
use crate::netlist::{self, Directive, Options};
use crate::noise::NoiseResult;
use crate::params::{Budget, Params, resolve, substitute};
use cc_math::complex::Complex;
use cc_math::units::format_si;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Longest script accepted.
pub const MAX_SCRIPT_BYTES: usize = 64 * 1024;
/// Most `.meas` statements of one script.
pub const MAX_MEASURES: usize = 256;
/// Most analysis cards of one script.
pub const MAX_RUNS: usize = 16;
/// Expression terms one evaluation of a script may compute, over all
/// points of all curves (a few seconds of work).
const MAX_WORK: usize = 200_000_000;
/// Decibels of a signal that is exactly zero.
const FLOOR_DB: f64 = -400.0;

fn perr(line: usize, message: impl Into<String>) -> SpiceError {
    SpiceError::Parse {
        line,
        message: message.into(),
    }
}

/// The kind of analysis a statement looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Domain {
    Op,
    Tran,
    Dc,
    Ac,
    Noise,
    Four,
}

impl Domain {
    pub const ALL: [Self; 6] = [
        Self::Op,
        Self::Tran,
        Self::Dc,
        Self::Ac,
        Self::Noise,
        Self::Four,
    ];

    /// Its word in a `.meas` card, and its card without the dot.
    pub fn word(self) -> &'static str {
        match self {
            Self::Op => "op",
            Self::Tran => "tran",
            Self::Dc => "dc",
            Self::Ac => "ac",
            Self::Noise => "noise",
            Self::Four => "four",
        }
    }

    pub fn of(directive: &Directive) -> Self {
        match directive {
            Directive::Op => Self::Op,
            Directive::Tran(_) => Self::Tran,
            Directive::Dc(_) => Self::Dc,
            Directive::Ac(_) => Self::Ac,
            Directive::Noise(_) => Self::Noise,
            Directive::Fourier(_) => Self::Four,
        }
    }

    /// Whether its results are curves rather than single values.
    fn has_curves(self) -> bool {
        !matches!(self, Self::Op | Self::Four)
    }

    /// The names its abscissa has in expressions.
    fn axis_names(self) -> &'static [&'static str] {
        match self {
            Self::Tran => &["time"],
            Self::Dc => &["sweep"],
            Self::Ac | Self::Noise => &["freq", "hertz"],
            Self::Op | Self::Four => &[],
        }
    }
}

/// An analysis card of a script.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub line: usize,
    pub directive: Directive,
}

/// A parsed measurement script (see the module).
#[derive(Debug, Clone)]
pub struct Script {
    /// The analyses to run, in order.
    pub runs: Vec<Run>,
    /// `.temp` or `.options temp=` (°C).
    pub temp: Option<f64>,
    pub measures: Vec<Measure>,
}

/// One `.meas` statement.
#[derive(Debug, Clone)]
pub struct Measure {
    pub line: usize,
    pub name: String,
    pub domain: Domain,
    /// Index of its analysis in [`Script::runs`]; without one it looks at
    /// a result that is there already.
    pub run: Option<usize>,
    kind: Kind,
    low: Option<Term>,
    high: Option<Term>,
}

impl Measure {
    /// Whether it needs the result of an analysis.
    pub fn needs_result(&self) -> bool {
        let reads = |t: &Term| t.reads_result;
        let limits = [&self.low, &self.high];
        limits.into_iter().flatten().any(reads)
            || match &self.kind {
                Kind::Param(t) => t.reads_result,
                _ => true,
            }
    }
}

/// `name(args)` in an expression: a circuit quantity.
#[derive(Debug, Clone, PartialEq)]
struct Read {
    func: String,
    args: Vec<String>,
    text: String,
}

/// An expression; quantity `k` is the variable [`placeholder`]`(k)`.
#[derive(Debug, Clone)]
struct Term {
    expr: Expr,
    reads: Vec<Read>,
    /// Whether it needs the result of an analysis.
    reads_result: bool,
    /// Whether it changes from point to point of that result.
    varies: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Cross,
    Rise,
    Fall,
}

#[derive(Debug, Clone)]
enum Which {
    Last,
    Number(Term),
}

/// Where a signal meets a level.
#[derive(Debug, Clone)]
struct Event {
    signal: Term,
    level: Term,
    edge: Edge,
    which: Which,
    window: Window,
}

#[derive(Debug, Clone)]
enum Place {
    At(Term),
    When(Box<Event>),
}

#[derive(Debug, Clone, Default)]
struct Window {
    from: Option<Term>,
    to: Option<Term>,
    /// `TD=`: nothing before it counts.
    delay: Option<Term>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Statistic {
    Avg,
    Rms,
    Min,
    Max,
    Pp,
    Integ,
    MinAt,
    MaxAt,
}

#[derive(Debug, Clone)]
enum Kind {
    Between(Place, Place),
    When(Box<Event>),
    Find(Term, Option<Place>),
    Deriv(Term, Place),
    Over(Statistic, Term, Window),
    Param(Term),
}

fn placeholder(k: usize) -> String {
    format!("__q{k}_")
}

/// `text` with the placeholders of `reads` replaced by what they stand for.
fn readable(text: &str, reads: &[Read]) -> String {
    let mut out = text.to_owned();
    for (k, r) in reads.iter().enumerate() {
        out = out.replace(&placeholder(k), &r.text);
    }
    out
}

/// Splits at commas outside parentheses.
fn split_args(inner: &str) -> Vec<String> {
    let mut depth = 0usize;
    let mut out = vec![String::new()];
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = out.last_mut()
            && !c.is_whitespace()
        {
            last.push(c);
        }
    }
    out
}

/// A stretch of expression text.
enum Piece<'t> {
    Text(&'t str),
    /// `name(inside)`.
    Call(&'t str, &'t str),
}

/// Splits `text` into calls of functions that `is_quantity` accepts and
/// the text between them.
fn pieces<'t>(
    text: &'t str,
    is_quantity: &dyn Fn(&str) -> bool,
) -> std::result::Result<Vec<Piece<'t>>, String> {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = Vec::new();
    let (mut start, mut i) = (0, 0);
    while let Some(&b) = bytes.get(i) {
        if !word(b) {
            i += 1;
            continue;
        }
        // A number with its suffix is one word too.
        let end = bytes
            .get(i..)
            .unwrap_or(&[])
            .iter()
            .position(|b| !word(*b))
            .map_or(bytes.len(), |n| i + n);
        let name = text.get(i..end).unwrap_or("");
        let tail = text.get(end..).unwrap_or("");
        let inside = tail.trim_start().strip_prefix('(');
        let Some(inside) = inside.filter(|_| !b.is_ascii_digit() && is_quantity(name)) else {
            i = end;
            continue;
        };
        let mut depth = 1usize;
        let close = inside.bytes().position(|b| {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        let close = close.ok_or_else(|| format!("{name}( without `)`"))?;
        out.push(Piece::Text(text.get(start..i).unwrap_or("")));
        out.push(Piece::Call(name, inside.get(..close).unwrap_or("")));
        i = text.len() - inside.len() + close + 1;
        start = i;
    }
    out.push(Piece::Text(text.get(start..).unwrap_or("")));
    Ok(out)
}

/// The parts of a name such as `vdb`: what is read, and as what.
fn is_signal_function(name: &str) -> bool {
    matches!(
        name,
        "v" | "vdb"
            | "vm"
            | "vp"
            | "vr"
            | "vi"
            | "i"
            | "idb"
            | "im"
            | "ip"
            | "ir"
            | "ii"
            | "ic"
            | "ib"
            | "ie"
            | "id"
    )
}

fn is_spectrum_function(name: &str) -> bool {
    matches!(name, "thd" | "dc" | "mag" | "phase")
}

/// `text` (an expression, a signal or a whole `.meas` card) with its nodes
/// named by `node` and its elements by `part`.
pub fn rename(text: &str, node: &dyn Fn(&str) -> String, part: &dyn Fn(&str) -> String) -> String {
    let known = |name: &str| {
        let name = name.to_ascii_lowercase();
        is_signal_function(&name) || is_spectrum_function(&name)
    };
    let Ok(found) = pieces(text, &known) else {
        return text.to_owned();
    };
    let mut out = String::with_capacity(text.len());
    for p in found {
        match p {
            Piece::Text(t) => out.push_str(t),
            Piece::Call(name, inside) => {
                let lower = name.to_ascii_lowercase();
                let args: Vec<String> = split_args(inside)
                    .iter()
                    .enumerate()
                    .map(|(k, a)| {
                        if is_spectrum_function(&lower) {
                            // `mag(v(out), 3)`: a signal, then a number.
                            if k == 0 && a.contains('(') {
                                // One level only: signals do not nest.
                                rename_signal(a, node, part)
                            } else if k == 0 {
                                node(a)
                            } else {
                                a.clone()
                            }
                        } else if lower.starts_with('v') {
                            if a == "0" { a.clone() } else { node(a) }
                        } else {
                            part(a)
                        }
                    })
                    .collect();
                out.push_str(&format!("{name}({})", args.join(",")));
            }
        }
    }
    out
}

fn rename_signal(
    signal: &str,
    node: &dyn Fn(&str) -> String,
    part: &dyn Fn(&str) -> String,
) -> String {
    let Some((name, inside)) = signal.split_once('(') else {
        return signal.to_owned();
    };
    let args = split_args(inside.strip_suffix(')').unwrap_or(inside));
    let of: Vec<String> = args
        .iter()
        .map(|a| match (name.starts_with('v'), a.as_str()) {
            (true, "0") => a.clone(),
            (true, _) => node(a),
            (false, _) => part(a),
        })
        .collect();
    format!("{name}({})", of.join(","))
}

/// A word of a statement.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Equals,
}

/// Splits the text after the name: blanks and `=` separate words outside
/// quotes, braces and parentheses.
fn lex(line: usize, text: &str) -> Result<Vec<Tok>> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut open: Vec<char> = Vec::new();
    let flush = |word: &mut String, out: &mut Vec<Tok>| {
        if !word.is_empty() {
            out.push(Tok::Word(std::mem::take(word)));
        }
    };
    for c in text.chars() {
        if open.last() == Some(&c) {
            open.pop();
            word.push(c);
            continue;
        }
        match c {
            '\'' | '"' if !matches!(open.last(), Some('\'' | '"')) => {
                open.push(c);
                word.push(c);
            }
            '{' => {
                open.push('}');
                word.push(c);
            }
            '(' => {
                open.push(')');
                word.push(c);
            }
            ')' | '}' if open.is_empty() => {
                return Err(perr(line, format!("`{c}` without its opening bracket")));
            }
            c if open.is_empty() && c.is_whitespace() => flush(&mut word, &mut out),
            '=' if open.is_empty() => {
                flush(&mut word, &mut out);
                out.push(Tok::Equals);
            }
            _ => word.push(c),
        }
    }
    if let Some(c) = open.last() {
        return Err(perr(line, format!("a `{c}` is missing")));
    }
    flush(&mut word, &mut out);
    Ok(out)
}

/// `par('x')`, `'x'`, `"x"` and `{x}` as `x`.
fn unwrapped(word: &str) -> &str {
    let mut w = word.trim();
    if let Some(inner) = w
        .strip_prefix("par")
        .and_then(|r| r.trim_start().strip_prefix('('))
        .and_then(|r| r.strip_suffix(')'))
    {
        w = inner.trim();
    }
    for (a, b) in [('\'', '\''), ('"', '"'), ('{', '}')] {
        if let Some(inner) = w.strip_prefix(a).and_then(|r| r.strip_suffix(b)) {
            return inner.trim();
        }
    }
    w
}

/// Reads one statement.
struct Reader<'s> {
    line: usize,
    toks: std::iter::Peekable<std::vec::IntoIter<Tok>>,
    domain: Domain,
    params: &'s Params<'s>,
    /// Results measured before this statement.
    earlier: &'s BTreeSet<String>,
    budget: &'s mut Budget,
}

/// The options that may follow a signal.
#[derive(Default)]
struct Settings {
    level: Option<Term>,
    at: Option<Term>,
    edge: Option<(Edge, Which)>,
    window: Window,
    low: Option<Term>,
    high: Option<Term>,
}

impl Reader<'_> {
    fn err(&self, message: impl Into<String>) -> SpiceError {
        perr(self.line, message)
    }

    fn word(&mut self, what: &str) -> Result<String> {
        match self.toks.next() {
            Some(Tok::Word(w)) => Ok(w),
            Some(Tok::Equals) => Err(self.err(format!("expected {what}, found `=`"))),
            None => Err(self.err(format!("expected {what} at the end"))),
        }
    }

    fn equals(&mut self) -> bool {
        self.toks.next_if_eq(&Tok::Equals).is_some()
    }

    fn at_word(&mut self, word: &str) -> bool {
        self.toks
            .next_if(|t| matches!(t, Tok::Word(w) if w == word))
            .is_some()
    }

    fn term(&mut self, word: &str) -> Result<Term> {
        let text = unwrapped(word);
        self.budget.spend(text)?;
        let user = |name: &str| self.params.func(name).is_some();
        let quantity =
            |name: &str| !user(name) && (matches!(name, "v" | "i") || !Expr::is_builtin(name));
        let mut reads: Vec<Read> = Vec::new();
        let mut plain = String::with_capacity(text.len());
        for p in pieces(text, &quantity).map_err(|e| self.err(e))? {
            let (name, inside) = match p {
                Piece::Text(t) => {
                    plain.push_str(t);
                    continue;
                }
                Piece::Call(name, inside) => (name, inside),
            };
            let fits = match self.domain {
                Domain::Four => is_spectrum_function(name),
                _ => is_signal_function(name),
            };
            if !fits {
                return Err(self.err(match self.domain {
                    Domain::Four if is_signal_function(name) => format!(
                        "a distortion analysis has thd({name}(…)), dc(…), mag(…, n) and phase(…, n), not {name}(…) itself"
                    ),
                    _ if is_spectrum_function(name) => {
                        format!("{name}(…) needs a distortion analysis: write `.meas four`")
                    }
                    _ => format!("not yet supported: function {name}()"),
                }));
            }
            let args = split_args(inside);
            let most = if name.starts_with('v') || matches!(name, "mag" | "phase") {
                2
            } else {
                1
            };
            if args.iter().any(String::is_empty) || args.len() > most {
                return Err(self.err(format!("{name}({inside}): expected 1..={most} names")));
            }
            let read = Read {
                func: name.to_owned(),
                text: format!("{name}({})", args.join(",")),
                args,
            };
            let k = reads.iter().position(|r| *r == read).unwrap_or_else(|| {
                reads.push(read);
                reads.len() - 1
            });
            plain.push_str(&format!(" {} ", placeholder(k)));
        }
        let expr = Expr::parse_with(&plain, &|n| self.params.func(n))
            .map_err(|e| self.err(readable(&e, &reads)))?;
        self.budget.spend_terms(expr.size())?;
        let expr = expr.bind(&|n| self.params.get(n));
        let mut reads_result = !reads.is_empty();
        let mut varies = reads_result && self.domain.has_curves();
        for name in expr.names() {
            if name.starts_with("__q") || name == "pi" || self.earlier.contains(&name) {
                continue;
            }
            let noise = matches!(
                name.as_str(),
                "onoise" | "inoise" | "onoise_total" | "inoise_total"
            );
            if self.domain.axis_names().contains(&name.as_str())
                || (self.domain == Domain::Noise && noise)
            {
                reads_result = true;
                varies |= !name.ends_with("_total");
                continue;
            }
            return Err(self.err(if noise {
                format!("{name} needs a noise analysis: write `.meas noise`")
            } else {
                format!(
                    "unknown name {name:?}: neither a parameter nor measured before this line (a net is v({name}))"
                )
            }));
        }
        Ok(Term {
            expr,
            reads,
            reads_result,
            varies,
        })
    }

    fn next_term(&mut self, what: &str) -> Result<Term> {
        let w = self.word(what)?;
        self.term(&w)
    }

    /// A value that is the same at every point.
    fn constant(&mut self, key: &str) -> Result<Term> {
        let t = self.next_term(&format!("a value after {key}="))?;
        if t.varies {
            return Err(self.err(format!(
                "{key}= needs a single value; measure the signal first and use the result"
            )));
        }
        Ok(t)
    }

    /// `key=value` pairs up to the end or the word `targ`.
    fn settings(&mut self, allowed: &[&str]) -> Result<Settings> {
        let mut s = Settings::default();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        loop {
            match self.toks.peek() {
                None => return Ok(s),
                Some(Tok::Word(w)) if w == "targ" && allowed.contains(&"targ") => return Ok(s),
                Some(Tok::Equals) => return Err(self.err("unexpected `=`")),
                Some(Tok::Word(_)) => {}
            }
            let key = self.word("a keyword")?;
            if !(allowed.contains(&key.as_str()) && key != "targ") {
                return Err(self.err(format!(
                    "{key:?} does not fit here; expected {}",
                    allowed
                        .iter()
                        .map(|k| k.to_ascii_uppercase())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            if !self.equals() {
                return Err(self.err(format!("{} needs `=value`", key.to_ascii_uppercase())));
            }
            if !seen.insert(key.clone()) {
                return Err(self.err(format!("{} is given twice", key.to_ascii_uppercase())));
            }
            match key.as_str() {
                "rise" | "fall" | "cross" => {
                    let edge = match key.as_str() {
                        "rise" => Edge::Rise,
                        "fall" => Edge::Fall,
                        _ => Edge::Cross,
                    };
                    if s.edge.is_some() {
                        return Err(self.err("RISE, FALL and CROSS exclude each other"));
                    }
                    let which = if self.at_word("last") {
                        Which::Last
                    } else {
                        Which::Number(self.constant(&key)?)
                    };
                    s.edge = Some((edge, which));
                }
                // A level may be another curve.
                "val" => s.level = Some(self.next_term("a value after VAL=")?),
                "at" => s.at = Some(self.constant(&key)?),
                "from" => s.window.from = Some(self.constant(&key)?),
                "to" => s.window.to = Some(self.constant(&key)?),
                "td" => s.window.delay = Some(self.constant(&key)?),
                "low" => s.low = Some(self.constant(&key)?),
                _ => s.high = Some(self.constant(&key)?),
            }
        }
    }

    /// `v(a)=x` or `v(a) VAL=x`, with its options and those in `more`.
    fn event(&mut self, more: &[&str]) -> Result<(Event, Settings)> {
        let signal = self.next_term("a signal")?;
        let mut allowed = vec!["rise", "fall", "cross", "td", "from", "to"];
        allowed.extend(more);
        let mut level = None;
        if self.equals() {
            level = Some(self.next_term("a value after `=`")?);
        } else {
            allowed.push("val");
        }
        let mut s = self.settings(&allowed)?;
        let Some(level) = level.or_else(|| s.level.take()) else {
            return Err(self.err("the signal needs a level: v(out)=2.5 or v(out) VAL=2.5"));
        };
        if !signal.varies && !level.varies {
            return Err(self.err("neither side of the condition is a signal"));
        }
        let (edge, which) = match s.edge.take() {
            Some(e) => e,
            None => (Edge::Cross, Which::Number(self.term("1")?)),
        };
        let window = std::mem::take(&mut s.window);
        let event = Event {
            signal,
            level,
            edge,
            which,
            window,
        };
        Ok((event, s))
    }

    /// One end of a `TRIG … TARG …`.
    fn end(&mut self, more: &[&str]) -> Result<(Place, Settings)> {
        if self.at_word("at") {
            if !self.equals() {
                return Err(self.err("AT needs `=value`"));
            }
            let at = self.constant("at")?;
            return Ok((Place::At(at), self.settings(more)?));
        }
        let (e, s) = self.event(more)?;
        Ok((Place::When(Box::new(e)), s))
    }

    fn statement(&mut self) -> Result<(Kind, Option<Term>, Option<Term>)> {
        const LIMITS: [&str; 2] = ["low", "high"];
        let head = self.word("what to measure (such as MAX, WHEN, TRIG or PARAM)")?;
        let statistic = match head.as_str() {
            "avg" | "mean" => Some(Statistic::Avg),
            "rms" => Some(Statistic::Rms),
            "min" => Some(Statistic::Min),
            "max" => Some(Statistic::Max),
            "pp" => Some(Statistic::Pp),
            "integ" | "integral" => Some(Statistic::Integ),
            "min_at" => Some(Statistic::MinAt),
            "max_at" => Some(Statistic::MaxAt),
            _ => None,
        };
        if !self.domain.has_curves() && !matches!(head.as_str(), "find" | "param") {
            return Err(self.err(format!(
                "`.meas {}` has single values, not curves: use FIND or PARAM",
                self.domain.word()
            )));
        }
        let (kind, s) = match head.as_str() {
            "trig" => {
                let (from, s) = self.end(&["targ"])?;
                if s.low.is_some() || !self.at_word("targ") {
                    return Err(self.err("TRIG needs a TARG after it"));
                }
                let (to, s) = self.end(&LIMITS)?;
                (Kind::Between(from, to), s)
            }
            "when" => {
                let (e, s) = self.event(&LIMITS)?;
                (Kind::When(Box::new(e)), s)
            }
            "find" | "deriv" | "derivative" => {
                let signal = self.next_term("a signal")?;
                let (place, s) = if self.at_word("when") {
                    let (e, s) = self.event(&LIMITS)?;
                    (Some(Place::When(Box::new(e))), s)
                } else {
                    let mut s = self.settings(&["at", "low", "high"])?;
                    (s.at.take().map(Place::At), s)
                };
                match (head.as_str(), place) {
                    ("find", None) if signal.varies => {
                        return Err(self.err("FIND needs AT=… or WHEN …"));
                    }
                    ("find", place) => (Kind::Find(signal, place), s),
                    (_, Some(place)) => (Kind::Deriv(signal, place), s),
                    (_, None) => return Err(self.err("DERIV needs AT=… or WHEN …")),
                }
            }
            "param" => {
                if !self.equals() {
                    return Err(self.err("PARAM needs `='expression'`"));
                }
                let t = self.next_term("an expression")?;
                if t.varies {
                    return Err(self.err(
                        "PARAM works on results: take the signal's value first with FIND … AT=…",
                    ));
                }
                (Kind::Param(t), self.settings(&LIMITS)?)
            }
            _ => match statistic {
                Some(what) => {
                    let signal = self.next_term("a signal")?;
                    let mut s = self.settings(&["from", "to", "td", "low", "high"])?;
                    let window = std::mem::take(&mut s.window);
                    (Kind::Over(what, signal, window), s)
                }
                None => {
                    return Err(self.err(format!(
                        "unknown measurement {head:?}: expected TRIG, WHEN, FIND, DERIV, AVG, RMS, MIN, MAX, PP, INTEG, MIN_AT, MAX_AT or PARAM after the name"
                    )));
                }
            },
        };
        Ok((kind, s.low, s.high))
    }
}

/// Reads a script: `.meas` statements, analysis cards, `.param`, `.func`,
/// `.temp`, `.ic`, `.options`, `*` and `;` comments, `+` continuations.
/// Errors are [`SpiceError::Parse`] with the line, counted from 1.
pub fn parse(text: &str) -> Result<Script> {
    if text.len() > MAX_SCRIPT_BYTES {
        return Err(SpiceError::Limit(format!(
            "measurement script longer than {MAX_SCRIPT_BYTES} bytes"
        )));
    }
    let mut cards = netlist::join_cards(text.lines().enumerate())?;
    if let Some(end) = cards
        .iter()
        .position(|(_, c)| netlist::head_word(c) == ".end")
    {
        cards.truncate(end);
    }
    let mut budget = Budget::default();
    let globals = resolve(
        &netlist::param_defs(&cards)?,
        &netlist::func_defs(&cards)?,
        BTreeMap::new(),
        None,
        &mut budget,
    )?;
    let mut lines = Vec::new();
    let mut directives = Vec::new();
    let mut statements: Vec<(usize, String)> = Vec::new();
    let mut options = Options::default();
    let mut temp = None;
    let mut node_ic = BTreeMap::new();
    for (ln, card) in &cards {
        let ln = *ln;
        let raw = card.to_ascii_lowercase();
        let head = netlist::head_word(&raw);
        if netlist::is_measure(&head) {
            if statements.len() >= MAX_MEASURES {
                return Err(perr(ln, format!("more than {MAX_MEASURES} measurements")));
            }
            let rest = raw.trim_start().get(head.len()..).unwrap_or("");
            statements.push((ln, rest.to_owned()));
            continue;
        }
        if head == ".param" || head == ".func" {
            continue;
        }
        let lower = substitute(ln, &raw, &globals, &mut budget)?;
        let tokens = netlist::tokenize(&lower);
        let directive = match head.as_str() {
            ".op" => Directive::Op,
            ".tran" => Directive::Tran(netlist::parse_tran(ln, &tokens)?),
            ".dc" => Directive::Dc(netlist::parse_dc(ln, &tokens)?),
            ".ac" => Directive::Ac(netlist::parse_ac(ln, &tokens)?),
            ".noise" => Directive::Noise(netlist::parse_noise(ln, &lower)?),
            ".four" => Directive::Fourier(netlist::parse_four(ln, &lower)?),
            ".ic" => {
                netlist::parse_ic(ln, &lower, &mut node_ic)?;
                continue;
            }
            ".options" | ".option" | ".opt" => {
                netlist::parse_options(ln, &tokens, &mut options)?;
                if options.tnom.is_some() {
                    return Err(perr(
                        ln,
                        "not yet supported: tnom in a measurement script (it belongs to the parts)",
                    ));
                }
                continue;
            }
            ".temp" => {
                let [t] = tokens.get(1..).unwrap_or(&[]) else {
                    return Err(perr(ln, ".temp takes one temperature in °C"));
                };
                let t = cc_math::units::parse_si(t).map_err(|e| perr(ln, e.to_string()))?;
                temp = Some(t);
                continue;
            }
            h if h.starts_with('.') => {
                return Err(perr(
                    ln,
                    format!("not yet supported: {h} in a measurement script"),
                ));
            }
            _ => {
                return Err(perr(
                    ln,
                    "a measurement script has lines such as `.tran 1u 1m` and `.meas tran top MAX v(out)`; the parts are those of the schematic",
                ));
            }
        };
        if directives.len() >= MAX_RUNS {
            return Err(perr(ln, format!("more than {MAX_RUNS} analyses")));
        }
        lines.push(ln);
        directives.push(directive);
    }
    let temp = temp.or(options.temp);
    if let Some(t) = temp
        && !crate::TEMP_RANGE_C.contains(&t)
    {
        return Err(SpiceError::Limit(format!(
            "temperature {t} °C outside {}..={} °C",
            crate::TEMP_RANGE_C.start(),
            crate::TEMP_RANGE_C.end()
        )));
    }
    netlist::settle_analyses(&mut directives, &options, &node_ic);
    let runs: Vec<Run> = lines
        .into_iter()
        .zip(directives)
        .map(|(line, directive)| Run { line, directive })
        .collect();
    let mut measures: Vec<Measure> = Vec::new();
    let mut earlier: BTreeSet<String> = BTreeSet::new();
    for (line, rest) in statements {
        // The nearest card above, else the first below.
        let nearest = |fits: &dyn Fn(&Run) -> bool| {
            let above = runs.iter().rposition(|r| r.line < line && fits(r));
            above.or_else(|| runs.iter().position(fits))
        };
        let mut words = rest.trim_start().splitn(2, char::is_whitespace);
        let first = words.next().unwrap_or("");
        let named = Domain::ALL.into_iter().find(|d| d.word() == first);
        let (domain, run, rest) = match named {
            Some(d) => (
                d,
                nearest(&|r| Domain::of(&r.directive) == d),
                words.next().unwrap_or("").trim_start(),
            ),
            None => {
                let run = nearest(&|_| true);
                let domain = run
                    .and_then(|k| runs.get(k))
                    .map_or(Domain::Tran, |r| Domain::of(&r.directive));
                (domain, run, rest.trim_start())
            }
        };
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (name, rest) = rest.split_at(end);
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(perr(
                line,
                "a measurement needs a name of letters, digits and _: `.meas tran top MAX v(out)`",
            ));
        }
        if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
            return Err(perr(
                line,
                format!(
                    "the name {name:?} goes on with something other than letters, digits and _"
                ),
            ));
        }
        let reserved = Domain::ALL
            .iter()
            .any(|d| d.axis_names().contains(&name) || d.word() == name)
            || name.starts_with("__")
            || matches!(
                name,
                "pi" | "onoise" | "inoise" | "onoise_total" | "inoise_total"
            );
        if reserved || name.len() > 64 {
            return Err(perr(
                line,
                format!("{name:?} cannot be a measurement's name"),
            ));
        }
        if globals.get(name).is_some() || earlier.contains(name) {
            return Err(perr(line, format!("the name {name} is taken")));
        }
        let mut reader = Reader {
            line,
            toks: lex(line, rest)?.into_iter().peekable(),
            domain,
            params: &globals,
            earlier: &earlier,
            budget: &mut budget,
        };
        let (kind, low, high) = reader.statement()?;
        earlier.insert(name.to_owned());
        measures.push(Measure {
            line,
            name: name.to_owned(),
            domain,
            run,
            kind,
            low,
            high,
        });
    }
    Ok(Script {
        runs,
        temp,
        measures,
    })
}

/// What a DC sweep changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swept {
    Voltage,
    Current,
    Resistance,
    Temperature,
    Other,
}

/// The result of an analysis.
#[derive(Debug, Clone, Copy)]
pub enum Data<'a> {
    Op(&'a OpResult),
    Tran(&'a TranResult),
    Dc(&'a DcSweepResult, Swept),
    Ac(&'a AcResult),
    Noise(&'a NoiseResult),
    Four(&'a FourierResult),
}

/// A point of a curve that a measurement found, itself or in the results
/// it is computed from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// Time, sweep value or frequency.
    pub x: f64,
    pub y: f64,
    /// The signal, when the statement names one rather than an expression.
    pub signal: Option<String>,
}

/// What came of one statement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub name: String,
    pub line: usize,
    pub domain: Domain,
    /// `None` when it could not be measured; `error` says why.
    pub value: Option<f64>,
    /// `V`, `s`, `W` …; empty when it has none or it is not known.
    pub unit: String,
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// Measured, and within its limits if it has any.
    pub ok: bool,
    pub error: Option<String>,
    pub marks: Vec<Mark>,
}

type Found<T> = std::result::Result<T, String>;

/// The points of a result, in ascending order of `u`.
struct Axis {
    /// The abscissa, or its negative when it falls ([`Axis::flipped`]).
    u: Vec<f64>,
    flipped: bool,
    /// Curves are straight over the logarithm.
    log: bool,
    unit: Unit,
}

/// `v` as text, with its unit.
fn shown(v: f64, unit: Unit) -> String {
    let unit = unit.name();
    if unit.is_empty() || unit == "°C" {
        return format!("{v} {unit}").trim_end().to_owned();
    }
    format!("{}{unit}", format_si(v))
}

/// How far between `x0` and `x1` the point `x` is.
fn fraction(x0: f64, x1: f64, x: f64, log: bool) -> f64 {
    let part = if log {
        (x / x0).ln() / (x1 / x0).ln()
    } else {
        (x - x0) / (x1 - x0)
    };
    if part.is_finite() {
        part.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// The inverse of [`fraction`].
fn between(x0: f64, x1: f64, part: f64, log: bool) -> f64 {
    if part >= 1.0 {
        x1
    } else if log {
        x0 * (x1 / x0).powf(part)
    } else {
        x0 + (x1 - x0) * part
    }
}

impl Axis {
    fn of(data: &Data<'_>) -> Self {
        let hertz = Unit::Known(Dims::HERTZ);
        let (x, log, unit): (&[f64], bool, Unit) = match data {
            Data::Tran(r) => (&r.time, false, Unit::Known(Dims::SECOND)),
            Data::Ac(r) => (&r.freq, true, hertz),
            Data::Noise(r) => (&r.freq, true, hertz),
            Data::Dc(r, swept) => (
                &r.sweep,
                false,
                match swept {
                    Swept::Voltage => Unit::Known(Dims::VOLT),
                    Swept::Current => Unit::Known(Dims::AMPERE),
                    Swept::Resistance => Unit::Known(Dims::OHM),
                    Swept::Temperature => Unit::Known(Dims::CELSIUS),
                    Swept::Other => Unit::Unknown,
                },
            ),
            Data::Op(_) | Data::Four(_) => (&[0.0], false, Unit::Unknown),
        };
        let flipped = x.first() > x.last();
        Self {
            u: x.iter().map(|x| if flipped { -x } else { *x }).collect(),
            flipped,
            log,
            unit,
        }
    }

    /// From `x` to `u` and back.
    fn turn(&self, v: f64) -> f64 {
        if self.flipped { -v } else { v }
    }

    fn bounds(&self) -> (f64, f64) {
        (
            self.u.first().copied().unwrap_or(0.0),
            self.u.last().copied().unwrap_or(0.0),
        )
    }

    /// `x` as text.
    fn show(&self, u: f64) -> String {
        shown(self.turn(u), self.unit)
    }

    /// `x` as `u` when the result covers it, forgiving the last rounding
    /// error of a time step.
    fn inside(&self, x: f64) -> Found<f64> {
        let u = self.turn(x);
        let (lo, hi) = self.bounds();
        let slack = 1e-9 * (hi - lo);
        if u >= lo - slack && u <= hi + slack {
            return Ok(u.clamp(lo, hi));
        }
        let (a, b) = if self.flipped { (hi, lo) } else { (lo, hi) };
        Err(format!(
            "{} is outside the result, which goes from {} to {}",
            shown(x, self.unit),
            self.show(a),
            self.show(b)
        ))
    }

    fn sample(&self, ys: &[f64], u: f64) -> Option<f64> {
        let k = self
            .u
            .partition_point(|v| *v < u)
            .min(self.u.len().max(1) - 1);
        let (x1, y1) = (*self.u.get(k)?, *ys.get(k)?);
        let Some(before) = k.checked_sub(1) else {
            return Some(y1);
        };
        let (x0, y0) = (*self.u.get(before)?, *ys.get(before)?);
        let part = fraction(x0, x1, u, self.log);
        // The far point does not count where it has no weight.
        Some(if part >= 1.0 {
            y1
        } else if part <= 0.0 {
            y0
        } else {
            y0 + (y1 - y0) * part
        })
    }

    /// The curve from `lo` to `hi`, its ends included.
    fn clip(&self, ys: &[f64], (lo, hi): (f64, f64)) -> (Vec<f64>, Vec<f64>) {
        let (a, b) = (
            self.u.partition_point(|v| *v <= lo),
            self.u.partition_point(|v| *v < hi),
        );
        let mut us = Vec::with_capacity(b.saturating_sub(a) + 2);
        let mut out = Vec::with_capacity(us.capacity());
        if let Some(y) = self.sample(ys, lo) {
            us.push(lo);
            out.push(y);
        }
        us.extend_from_slice(self.u.get(a..b).unwrap_or(&[]));
        out.extend_from_slice(ys.get(a..b).unwrap_or(&[]));
        if hi > lo
            && let Some(y) = self.sample(ys, hi)
        {
            us.push(hi);
            out.push(y);
        }
        (us, out)
    }

    /// Integrals of the curve and of its square over one step.
    fn areas(&self, (x0, x1): (f64, f64), (y0, y1): (f64, f64)) -> (f64, f64) {
        let dx = x1 - x0;
        if self.log && x1 > x0 * (1.0 + 1e-3) {
            // y = y0 + b ln(x/x0), by parts.
            let b = (y1 - y0) / (x1 / x0).ln();
            let area = x1 * y1 - x0 * y0 - b * dx;
            let square = x1 * y1 * y1 - x0 * y0 * y0 - 2.0 * b * area;
            (area, square)
        } else {
            (
                0.5 * (y0 + y1) * dx,
                (y0 * y0 + y0 * y1 + y1 * y1) / 3.0 * dx,
            )
        }
    }
}

/// The values of an expression, one per point.
struct Curve {
    ys: Vec<f64>,
    /// Why some of them are missing (NaN).
    gap: Option<String>,
}

impl Curve {
    /// `y` of this curve, or why there is none.
    fn value(&self, y: Option<f64>) -> Found<f64> {
        y.filter(|y| y.is_finite()).ok_or_else(|| {
            let gap = self.gap.clone();
            gap.unwrap_or_else(|| "the value is not a finite number".into())
        })
    }

    fn whole(&self, ys: &[f64]) -> Found<()> {
        if ys.iter().all(|y| y.is_finite()) {
            Ok(())
        } else {
            self.value(None).map(|_| ())
        }
    }
}

/// `result` of `v(a)` or `v(a,b)` from the columns `get` knows.
fn voltage<T>(
    args: &[String],
    get: &dyn Fn(&str) -> Option<T>,
    zero: T,
    minus: &dyn Fn(T, T) -> T,
) -> std::result::Result<T, String> {
    let of = |n: &String| match n.as_str() {
        "0" | "gnd" => Ok(None),
        _ => get(&format!("v({n})")).map(Some).ok_or(format!("v({n})")),
    };
    match args {
        [a] => Ok(of(a)?.unwrap_or(zero)),
        [a, b] => {
            let (a, b) = (of(a)?, of(b)?);
            Ok(match (a, b) {
                (Some(a), None) => a,
                (Some(a), Some(b)) => minus(a, b),
                (None, Some(b)) => minus(zero, b),
                (None, None) => zero,
            })
        }
        _ => Err("v()".into()),
    }
}

fn no_signal<'n>(missing: &str, known: impl Iterator<Item = &'n String>) -> String {
    let known: Vec<&str> = known.map(String::as_str).take(40).collect();
    format!("no signal {missing}; there are {}", known.join(", "))
}

/// The real curves of a transient or a sweep.
fn real_column(signals: &BTreeMap<String, Vec<f64>>, n: usize, read: &Read) -> Found<Vec<f64>> {
    let found = if read.func == "v" {
        voltage(
            &read.args,
            &|name| signals.get(name).cloned(),
            vec![0.0; n],
            &|a, b| a.iter().zip(b).map(|(a, b)| a - b).collect(),
        )
    } else {
        signals.get(&read.text).cloned().ok_or(read.text.clone())
    };
    found.map_err(|missing| {
        if read.func.len() > 1 && read.func.starts_with('v') || read.func == "idb" {
            format!("{missing}: magnitude, dB and phase need an AC analysis (`.meas ac`)")
        } else {
            no_signal(&missing, signals.keys())
        }
    })
}

/// The part of a complex signal that a function such as `vdb` names.
fn part_of(func: &str) -> (&str, char) {
    match func {
        "v" | "i" | "ic" | "ib" | "ie" | "id" => (func, 'm'),
        _ => (
            func.get(..1).unwrap_or("v"),
            func.chars().nth(1).unwrap_or('m'),
        ),
    }
}

fn complex_column(r: &AcResult, read: &Read) -> Found<Vec<f64>> {
    let (base, part) = part_of(&read.func);
    let get = |name: &str| {
        let s = r.signals.get(name)?;
        let zs: Vec<Complex> = (0..r.freq.len()).filter_map(|i| s.get(i)).collect();
        (zs.len() == r.freq.len()).then_some(zs)
    };
    let zs = if base == "v" {
        voltage(
            &read.args,
            &get,
            vec![Complex::new(0.0, 0.0); r.freq.len()],
            &|a: Vec<Complex>, b: Vec<Complex>| {
                a.iter()
                    .zip(b)
                    .map(|(a, b)| Complex::new(a.re - b.re, a.im - b.im))
                    .collect()
            },
        )
    } else {
        let name = format!("{base}({})", read.args.join(","));
        get(&name).ok_or(name)
    }
    .map_err(|missing| no_signal(&missing, r.signals.keys()))?;
    let mut turns = 0.0;
    let mut last: Option<f64> = None;
    Ok(zs
        .into_iter()
        .map(|z| match part {
            'd' => z.db().max(FLOOR_DB),
            'r' => z.re,
            'i' => z.im,
            'p' => {
                // Continuous: a phase that passes -180° goes on below it.
                let raw = z.arg_deg();
                if let Some(before) = last {
                    turns += ((before - raw) / 360.0).round() * 360.0;
                }
                last = Some(raw);
                raw + turns
            }
            _ => z.norm(),
        })
        .collect())
}

fn spectrum_value(r: &FourierResult, read: &Read) -> Found<f64> {
    let asked = read.args.first().map_or("", String::as_str);
    let signal = if asked.contains('(') {
        asked.to_owned()
    } else {
        format!("v({asked})")
    };
    let s = r.spectra.get(&signal).ok_or_else(|| {
        format!(
            "{}; name it in the .four card",
            no_signal(&signal, r.spectra.keys())
        )
    })?;
    let harmonic = || -> Found<&crate::fourier::Harmonic> {
        let n = read.args.get(1).map_or("1", String::as_str);
        let found = n.parse::<usize>().ok().filter(|n| *n >= 1);
        found.and_then(|n| s.harmonics.get(n - 1)).ok_or_else(|| {
            format!(
                "{}: harmonics go from 1 to {}",
                read.text,
                s.harmonics.len()
            )
        })
    };
    match read.func.as_str() {
        "thd" => s
            .thd
            .map(|t| 100.0 * t)
            .ok_or_else(|| format!("{signal} has no fundamental, so no distortion figure")),
        "dc" => Ok(s.dc),
        "mag" => harmonic().map(|h| h.magnitude),
        _ => harmonic().map(|h| h.phase_deg),
    }
}

/// The values of quantity `read`, one per point (one for `op`, `four`).
fn column(data: &Data<'_>, read: &Read) -> Found<Vec<f64>> {
    match data {
        Data::Tran(r) => real_column(&r.signals, r.time.len(), read),
        Data::Dc(r, _) => real_column(&r.signals, r.sweep.len(), read),
        Data::Ac(r) => complex_column(r, read),
        Data::Noise(_) => Err(format!(
            "{}: a noise analysis has onoise, inoise, onoise_total and inoise_total",
            read.text
        )),
        Data::Four(r) => spectrum_value(r, read).map(|v| vec![v]),
        Data::Op(r) => {
            let mut signals: BTreeMap<String, Vec<f64>> = r
                .node_voltages
                .iter()
                .map(|(n, v)| (format!("v({n})"), vec![*v]))
                .collect();
            signals.extend(r.branch_currents.iter().map(|(n, v)| {
                let name = if n.contains('(') {
                    n.clone()
                } else {
                    format!("i({n})")
                };
                (name, vec![*v])
            }));
            real_column(&signals, 1, read)
        }
    }
}

fn unit_of_signal(func: &str, args: &[String]) -> Unit {
    // Behind these nodes are a speed and a temperature.
    let other = |a: &String| a.ends_with(".rpm") || a.ends_with(".th");
    Unit::Known(match func {
        "vdb" | "idb" => Dims::DECIBEL,
        "vp" | "ip" => Dims::DEGREE,
        _ if args.iter().any(other) => return Unit::Unknown,
        f if f.starts_with('v') => Dims::VOLT,
        _ => Dims::AMPERE,
    })
}

fn unit_of_read(read: &Read) -> Unit {
    match read.func.as_str() {
        "thd" => Unit::Known(Dims::PERCENT),
        "phase" => Unit::Known(Dims::DEGREE),
        "dc" | "mag" => {
            let signal = read.args.first().map_or("", String::as_str);
            let func = signal.split_once('(').map_or("v", |(f, _)| f);
            unit_of_signal(func, &[])
        }
        f => unit_of_signal(f, &read.args),
    }
}

/// Most points a computed result takes over from those it is made of.
const MAX_ORIGINS: usize = 8;

/// A result later statements may use.
struct Earlier {
    /// `None` when it could not be measured.
    value: Option<f64>,
    unit: Unit,
    domain: Domain,
    run: Option<usize>,
    marks: Vec<Mark>,
}

/// Evaluates the statements of one script in order.
struct Evaluator {
    results: BTreeMap<String, Earlier>,
    work: usize,
}

/// Where the values of a name come from.
enum Slot {
    Same(f64),
    PerPoint(Vec<f64>),
}

impl Evaluator {
    fn spend(&mut self, n: usize) -> Found<()> {
        self.work = self
            .work
            .checked_sub(n)
            .ok_or("the script computes too much: fewer points or simpler expressions")?;
        Ok(())
    }

    fn unit(&self, term: &Term, axis: &Axis, data: Option<&Data<'_>>) -> Unit {
        term.expr.unit(&|name| {
            if let Some(k) = placeholder_index(name) {
                return term.reads.get(k).map_or(Unit::Unknown, unit_of_read);
            }
            if let Some(r) = self.results.get(name) {
                return r.unit;
            }
            match (name, data) {
                ("onoise", _) => Unit::Known(Dims::VOLT_DENSITY),
                ("onoise_total", _) => Unit::Known(Dims::VOLT),
                ("inoise" | "inoise_total", Some(Data::Noise(r))) => {
                    Unit::Known(match (name, r.input_is_current) {
                        ("inoise", true) => Dims::AMPERE_DENSITY,
                        ("inoise", false) => Dims::VOLT_DENSITY,
                        (_, true) => Dims::AMPERE,
                        (_, false) => Dims::VOLT,
                    })
                }
                _ => axis.unit,
            }
        })
    }

    /// The points behind the earlier results `term` uses, as far as they
    /// come from the analysis `m` looks at.
    fn origins(&self, m: &Measure, term: &Term) -> Vec<Mark> {
        let mut out: Vec<Mark> = Vec::new();
        for name in term.expr.names() {
            let r = self.results.get(&name);
            let r = r.filter(|r| r.domain == m.domain && r.run == m.run);
            for mark in r.into_iter().flat_map(|r| &r.marks) {
                if out.len() < MAX_ORIGINS && !out.contains(mark) {
                    out.push(mark.clone());
                }
            }
        }
        out
    }

    /// The values of `term` at every point of `data`.
    fn curve(&mut self, term: &Term, data: Option<&Data<'_>>, axis: &Axis) -> Found<Curve> {
        let n = axis.u.len();
        self.spend(n.saturating_mul(term.expr.size() + term.reads.len()))?;
        let mut slots: Vec<(String, Slot)> = Vec::new();
        for name in term.expr.names() {
            let slot = if let Some(k) = placeholder_index(&name) {
                let (Some(read), Some(data)) = (term.reads.get(k), data) else {
                    return Err("there is no result to read".into());
                };
                Slot::PerPoint(column(data, read)?)
            } else if let Some(r) = self.results.get(&name) {
                Slot::Same(
                    r.value
                        .ok_or_else(|| format!("needs {name}, which was not measured"))?,
                )
            } else {
                match (name.as_str(), data) {
                    ("pi", _) => continue,
                    ("onoise", Some(Data::Noise(r))) => Slot::PerPoint(r.onoise.clone()),
                    ("inoise", Some(Data::Noise(r))) => Slot::PerPoint(r.inoise.clone()),
                    ("onoise_total", Some(Data::Noise(r))) => Slot::Same(r.onoise_total),
                    ("inoise_total", Some(Data::Noise(r))) => Slot::Same(r.inoise_total),
                    _ => Slot::PerPoint(axis.u.iter().map(|u| axis.turn(*u)).collect()),
                }
            };
            slots.push((name, slot));
        }
        // One signal by itself is its own curve.
        if let ([_], 1, Some((_, Slot::PerPoint(ys)))) =
            (slots.as_slice(), term.expr.size(), slots.first())
        {
            return Ok(Curve {
                ys: ys.clone(),
                gap: None,
            });
        }
        let mut gap = None;
        let ys = (0..n)
            .map(|i| {
                let v = term.expr.eval(&|name| {
                    slots
                        .iter()
                        .find(|(n, _)| n == name)
                        .and_then(|(_, s)| match s {
                            Slot::Same(v) => Some(*v),
                            Slot::PerPoint(ys) => ys.get(i).copied(),
                        })
                });
                v.unwrap_or_else(|e| {
                    gap.get_or_insert_with(|| readable(&e, &term.reads));
                    f64::NAN
                })
            })
            .collect();
        Ok(Curve { ys, gap })
    }

    /// The value of a term that is the same everywhere.
    fn constant(&mut self, term: &Term, data: Option<&Data<'_>>) -> Found<f64> {
        let point = Axis {
            u: vec![0.0],
            flipped: false,
            log: false,
            unit: Unit::Unknown,
        };
        let c = self.curve(term, data, &point)?;
        c.value(c.ys.first().copied())
    }

    /// The stretch of the axis that counts.
    fn window(&mut self, w: &Window, data: &Data<'_>, axis: &Axis) -> Found<(f64, f64)> {
        let mut get =
            |t: &Option<Term>| t.as_ref().map(|t| self.constant(t, Some(data))).transpose();
        let (mut from, mut to, delay) = (get(&w.from)?, get(&w.to)?, get(&w.delay)?);
        if let (Some(a), Some(b)) = (from, to)
            && a > b
        {
            if !axis.flipped {
                return Err(format!("FROM={a:e} is after TO={b:e}"));
            }
            // A falling sweep is as well named in its own order.
            (from, to) = (Some(b), Some(a));
        }
        let from = match (from, delay) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let (a, b) = if axis.flipped { (to, from) } else { (from, to) };
        let (first, last) = axis.bounds();
        let lo = a.map_or(first, |x| axis.turn(x));
        let hi = b.map_or(last, |x| axis.turn(x));
        // What lies partly outside the result counts as far as it goes.
        if lo > last {
            axis.inside(axis.turn(lo))?;
        }
        if hi < first {
            axis.inside(axis.turn(hi))?;
        }
        Ok((lo.clamp(first, last), hi.clamp(first, last)))
    }

    /// Where `e` happens (in `u`).
    fn find(&mut self, e: &Event, data: &Data<'_>, axis: &Axis) -> Found<(f64, Mark)> {
        let window = self.window(&e.window, data, axis)?;
        let a = self.curve(&e.signal, Some(data), axis)?;
        let b = self.curve(&e.level, Some(data), axis)?;
        let gap = a.gap.clone().or_else(|| b.gap.clone());
        let ys = a.ys.iter().zip(&b.ys).map(|(a, b)| a - b).collect();
        let apart = Curve { ys, gap };
        let (us, ys) = axis.clip(&apart.ys, window);
        apart.whole(&ys)?;
        let wanted = match &e.which {
            Which::Last => None,
            Which::Number(t) => {
                let n = self.constant(t, Some(data))?;
                if !(n.fract() == 0.0 && (1.0..=1e9).contains(&n)) {
                    return Err(format!(
                        "crossing number {n} is not a whole number from 1 on"
                    ));
                }
                Some(n as usize)
            }
        };
        let mut seen = 0usize;
        let mut at = None;
        let steps = us.iter().zip(&ys);
        for ((x0, y0), (x1, y1)) in steps.clone().zip(steps.skip(1)) {
            // Reaching the level counts, leaving it does not.
            let rises = *y0 < 0.0 && *y1 >= 0.0;
            let falls = *y0 > 0.0 && *y1 <= 0.0;
            let counts = match e.edge {
                Edge::Cross => rises || falls,
                Edge::Rise => rises,
                Edge::Fall => falls,
            };
            if !counts {
                continue;
            }
            seen += 1;
            at = Some(between(*x0, *x1, y0 / (y0 - y1), axis.log));
            if Some(seen) == wanted {
                break;
            }
        }
        let how = match e.edge {
            Edge::Cross => "crosses",
            Edge::Rise => "rises through",
            Edge::Fall => "falls through",
        };
        let u = at
            .filter(|_| wanted.is_none_or(|n| n == seen))
            .ok_or_else(|| {
                let signal = readable(e.signal.expr.text(), &e.signal.reads);
                let level = readable(e.level.expr.text(), &e.level.reads);
                let (signal, level) = (squeezed(&signal), squeezed(&level));
                match wanted {
                    Some(n) if seen > 0 => format!(
                        "{signal} {how} {level} only {seen} time{}, not {n}",
                        if seen == 1 { "" } else { "s" }
                    ),
                    _ => format!("{signal} never {how} {level}"),
                }
            })?;
        let y = a.value(axis.sample(&a.ys, u))?;
        Ok((u, mark(axis, u, y, &e.signal)))
    }

    /// Where a `FIND`, `DERIV`, `TRIG` or `TARG` looks.
    fn place(&mut self, p: &Place, data: &Data<'_>, axis: &Axis) -> Found<(f64, Option<Mark>)> {
        match p {
            Place::At(t) => {
                let x = self.constant(t, Some(data))?;
                Ok((axis.inside(x)?, None))
            }
            Place::When(e) => self.find(e, data, axis).map(|(u, m)| (u, Some(m))),
        }
    }

    fn over(
        &mut self,
        what: Statistic,
        signal: &Term,
        window: &Window,
        data: &Data<'_>,
        axis: &Axis,
    ) -> Found<(f64, Unit, Vec<Mark>)> {
        let window = self.window(window, data, axis)?;
        let c = self.curve(signal, Some(data), axis)?;
        let (us, ys) = axis.clip(&c.ys, window);
        c.whole(&ys)?;
        let unit = self.unit(signal, axis, Some(data));
        let extreme = |better: &dyn Fn(f64, f64) -> bool| {
            let mut points = us.iter().copied().zip(ys.iter().copied());
            let first = points.next()?;
            Some(points.fold(first, |best, p| if better(p.1, best.1) { p } else { best }))
        };
        let (Some(lo), Some(hi)) = (extreme(&|a, b| a < b), extreme(&|a, b| a > b)) else {
            return Err("the result has no points".into());
        };
        let marks = |points: &[(f64, f64)]| -> Vec<Mark> {
            points
                .iter()
                .map(|(u, y)| mark(axis, *u, *y, signal))
                .collect()
        };
        let steps = us.iter().zip(&ys);
        let (area, square) = steps
            .clone()
            .zip(steps.skip(1))
            .map(|((x0, y0), (x1, y1))| axis.areas((*x0, *x1), (*y0, *y1)))
            .fold((0.0, 0.0), |(a, b), (c, d)| (a + c, b + d));
        let span = window.1 - window.0;
        Ok(match what {
            Statistic::Min => (lo.1, unit, marks(&[lo])),
            Statistic::Max => (hi.1, unit, marks(&[hi])),
            Statistic::Pp => (hi.1 - lo.1, unit, marks(&[lo, hi])),
            Statistic::MinAt => (axis.turn(lo.0), axis.unit, marks(&[lo])),
            Statistic::MaxAt => (axis.turn(hi.0), axis.unit, marks(&[hi])),
            Statistic::Integ => (area, unit.times(axis.unit), Vec::new()),
            Statistic::Avg if span > 0.0 => (area / span, unit, Vec::new()),
            Statistic::Rms if span > 0.0 => ((square / span).max(0.0).sqrt(), unit, Vec::new()),
            Statistic::Avg => (lo.1, unit, Vec::new()),
            Statistic::Rms => (lo.1.abs(), unit, Vec::new()),
        })
    }

    fn measure(
        &mut self,
        m: &Measure,
        data: Option<&Data<'_>>,
        axis: &Axis,
    ) -> Found<(f64, Unit, Vec<Mark>)> {
        if let Kind::Param(t) = &m.kind {
            let v = self.constant(t, data)?;
            return Ok((v, self.unit(t, axis, data), self.origins(m, t)));
        }
        let data = data.ok_or("there is no result to measure")?;
        match &m.kind {
            Kind::Param(_) => Err("there is no result to measure".into()),
            Kind::Between(from, to) => {
                let (a, first) = self.place(from, data, axis)?;
                let (b, second) = self.place(to, data, axis)?;
                let marks = first.into_iter().chain(second).collect();
                Ok((axis.turn(b) - axis.turn(a), axis.unit, marks))
            }
            Kind::When(e) => {
                let (u, m) = self.find(e, data, axis)?;
                Ok((axis.turn(u), axis.unit, vec![m]))
            }
            Kind::Find(signal, place) => {
                let u = match place {
                    Some(p) => self.place(p, data, axis)?.0,
                    None => axis.bounds().0,
                };
                let c = self.curve(signal, Some(data), axis)?;
                let y = c.value(axis.sample(&c.ys, u))?;
                let marks = if place.is_some() {
                    vec![mark(axis, u, y, signal)]
                } else {
                    Vec::new()
                };
                Ok((y, self.unit(signal, axis, Some(data)), marks))
            }
            Kind::Deriv(signal, place) => {
                let (u, _) = self.place(place, data, axis)?;
                let c = self.curve(signal, Some(data), axis)?;
                let y = c.value(axis.sample(&c.ys, u))?;
                let slope = c.value(slope(&axis.u, &c.ys, u))?;
                let unit = self.unit(signal, axis, Some(data)).per(axis.unit);
                Ok((axis.turn(slope), unit, vec![mark(axis, u, y, signal)]))
            }
            Kind::Over(what, signal, window) => self.over(*what, signal, window, data, axis),
        }
    }
}

fn placeholder_index(name: &str) -> Option<usize> {
    name.strip_prefix("__q")?.strip_suffix('_')?.parse().ok()
}

/// Expression text without the blanks around replaced names.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn mark(axis: &Axis, u: f64, y: f64, signal: &Term) -> Mark {
    let one = match signal.reads.as_slice() {
        [r] if signal.expr.size() == 1 => Some(r.text.clone()),
        [] if signal.expr.size() == 1 && signal.varies => Some(signal.expr.text().trim().into()),
        _ => None,
    };
    Mark {
        x: axis.turn(u),
        y,
        signal: one,
    }
}

/// Slope at `x` of the parabola through the three points around it.
fn slope(xs: &[f64], ys: &[f64], x: f64) -> Option<f64> {
    if xs.len() < 2 {
        return None;
    }
    if let ([x0, x1], [y0, y1]) = (xs, ys) {
        return Some((y1 - y0) / (x1 - x0));
    }
    // The middle point is the nearest one that has both neighbours.
    let k = xs.partition_point(|v| *v < x);
    let nearer_before = match (k.checked_sub(1).and_then(|j| xs.get(j)), xs.get(k)) {
        (Some(a), Some(b)) => x - a < b - x,
        (Some(_), None) => true,
        _ => false,
    };
    let middle = k
        .saturating_sub(usize::from(nearer_before))
        .clamp(1, xs.len() - 2);
    let point = |j: usize| Some((*xs.get(j)?, *ys.get(j)?));
    let ((x0, y0), (x1, y1), (x2, y2)) = (point(middle - 1)?, point(middle)?, point(middle + 1)?);
    let (a, b) = ((y1 - y0) / (x1 - x0), (y2 - y1) / (x2 - x1));
    let v = match (a.is_finite(), b.is_finite()) {
        (true, true) => a + (b - a) / (x2 - x0) * (2.0 * x - x0 - x1),
        (true, false) => a,
        _ => b,
    };
    Some(v)
}

/// Evaluates every statement in order. `data` gives the result a
/// statement looks at, or says why there is none; it is asked only for
/// statements that need one. A statement that cannot be measured has an
/// error and does not stop the others.
pub fn evaluate<'d>(
    script: &Script,
    data: &dyn Fn(&Measure) -> std::result::Result<Data<'d>, String>,
) -> Vec<Outcome> {
    evaluate_within(script, data, MAX_WORK)
}

fn evaluate_within<'d>(
    script: &Script,
    data: &dyn Fn(&Measure) -> std::result::Result<Data<'d>, String>,
    work: usize,
) -> Vec<Outcome> {
    let mut e = Evaluator {
        results: BTreeMap::new(),
        work,
    };
    let mut out = Vec::with_capacity(script.measures.len());
    for m in &script.measures {
        let mut low = None;
        let mut high = None;
        let found = (|| {
            let data = if m.needs_result() {
                Some(data(m)?)
            } else {
                None
            };
            if let (Some(Data::Four(r)), Some(run)) =
                (&data, m.run.and_then(|k| script.runs.get(k)))
                && !r.settled
                && matches!(&run.directive, Directive::Fourier(f)
                    if matches!(f.period, FourierPeriod::Settled { .. }))
            {
                return Err(format!(
                    "the waveform still changes after {} periods, so it has no steady harmonics",
                    r.periods
                ));
            }
            let axis = data.as_ref().map_or(
                Axis {
                    u: Vec::new(),
                    flipped: false,
                    log: false,
                    unit: Unit::Unknown,
                },
                Axis::of,
            );
            for (limit, slot) in [(&m.low, &mut low), (&m.high, &mut high)] {
                if let Some(t) = limit {
                    *slot = Some(e.constant(t, data.as_ref())?);
                }
            }
            e.measure(m, data.as_ref(), &axis)
        })();
        let found = found.and_then(|(v, unit, marks)| {
            if v.is_finite() {
                Ok((v, unit, marks))
            } else {
                Err("the value is not a finite number".to_owned())
            }
        });
        let (value, unit, marks, error) = match found {
            Ok((v, unit, marks)) => (Some(v), unit, marks, None),
            Err(e) => (None, Unit::Unknown, Vec::new(), Some(e)),
        };
        let earlier = Earlier {
            value,
            unit,
            domain: m.domain,
            run: m.run,
            marks: marks.clone(),
        };
        e.results.insert(m.name.clone(), earlier);
        out.push(Outcome {
            name: m.name.clone(),
            line: m.line,
            domain: m.domain,
            value,
            unit: unit.name().to_owned(),
            low,
            high,
            ok: value.is_some_and(|v| low.is_none_or(|l| v >= l) && high.is_none_or(|h| v <= h)),
            error,
            marks,
        });
    }
    out
}

/// A signal over a whole result, for drawing a [`Mark`] on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Time, sweep value or frequency.
    pub x: Vec<f64>,
    /// NaN where there is none.
    pub y: Vec<f64>,
    pub unit: String,
    pub x_unit: String,
    /// Whether the points lie evenly over the logarithm of `x`.
    pub log: bool,
}

/// The curve of `signal`, written as in a statement (`vdb(out)`).
pub fn trace(signal: &str, data: &Data<'_>) -> std::result::Result<Trace, String> {
    let domain = match data {
        Data::Tran(_) => Domain::Tran,
        Data::Dc(..) => Domain::Dc,
        Data::Ac(_) => Domain::Ac,
        Data::Noise(_) => Domain::Noise,
        Data::Op(_) | Data::Four(_) => return Err("single values are no curve".into()),
    };
    let script =
        parse(&format!(".meas {} trace MAX {signal}", domain.word())).map_err(|e| e.to_string())?;
    let Some(Kind::Over(_, term, _)) = script.measures.first().map(|m| &m.kind) else {
        return Err(format!("{signal} is no signal"));
    };
    let mut e = Evaluator {
        results: BTreeMap::new(),
        work: MAX_WORK,
    };
    let axis = Axis::of(data);
    let y = e.curve(term, Some(data), &axis)?.ys;
    Ok(Trace {
        x: axis.u.iter().map(|u| axis.turn(*u)).collect(),
        y,
        unit: e.unit(term, &axis, Some(data)).name().to_owned(),
        x_unit: axis.unit.name().to_owned(),
        log: axis.log,
    })
}

/// Runs the script's analyses on `circuit` and evaluates its statements.
/// (The engine runs them itself, with its microcontroller boards.)
pub fn run(circuit: &crate::Circuit, script: &Script) -> Result<Vec<Outcome>> {
    enum Kept {
        Op(OpResult),
        Tran(TranResult),
        Dc(DcSweepResult, Swept),
        Ac(AcResult),
        Noise(NoiseResult),
        Four(FourierResult),
    }
    let mut circuit = circuit.clone();
    if let Some(t) = script.temp {
        circuit.set_temperature(t)?;
    }
    let whole = circuit.control().clone();
    let mut kept = Vec::with_capacity(script.runs.len());
    for (k, run) in script.runs.iter().enumerate() {
        circuit.set_control(whole.part(k, script.runs.len()));
        let c = &circuit;
        kept.push(match &run.directive {
            Directive::Op => Kept::Op(crate::run_op(c)?),
            Directive::Tran(t) => Kept::Tran(crate::run_tran(c, t)?),
            Directive::Dc(d) => Kept::Dc(crate::run_dc_sweep(c, d)?, swept(c, &d.source)),
            Directive::Ac(a) => Kept::Ac(crate::run_ac(c, a)?),
            Directive::Noise(n) => Kept::Noise(crate::run_noise(c, n)?),
            Directive::Fourier(f) => Kept::Four(crate::run_fourier(c, f, None)?),
        });
    }
    Ok(evaluate(script, &|m| {
        let found = m.run.and_then(|k| kept.get(k));
        Ok(match found.ok_or_else(|| missing(m.domain))? {
            Kept::Op(r) => Data::Op(r),
            Kept::Tran(r) => Data::Tran(r),
            Kept::Dc(r, s) => Data::Dc(r, *s),
            Kept::Ac(r) => Data::Ac(r),
            Kept::Noise(r) => Data::Noise(r),
            Kept::Four(r) => Data::Four(r),
        })
    }))
}

/// Why a statement about `domain` has no result.
pub fn missing(domain: Domain) -> String {
    format!(
        "there is no result: put a .{} card in the script",
        domain.word()
    )
}

fn swept(c: &crate::Circuit, source: &str) -> Swept {
    use crate::ElementKind as K;
    if source.eq_ignore_ascii_case(crate::TEMP_SWEEP) {
        return Swept::Temperature;
    }
    let named = |e: &&crate::Element| e.name.eq_ignore_ascii_case(source);
    match c.elements().iter().find(named).map(|e| &e.kind) {
        Some(K::VoltageSource { .. }) => Swept::Voltage,
        Some(K::CurrentSource { .. }) => Swept::Current,
        Some(K::Resistor { .. }) => Swept::Resistance,
        _ => Swept::Other,
    }
}

#[cfg(test)]
mod tests;
