//! Arithmetic expressions in SPICE parameter values: `{r*2}`, `'1/(2*pi*f)'`,
//! the right-hand side of `.param` and subcircuit `PARAMS:`.
//!
//! The grammar is our own, following the conventions SPICE decks rely on
//! (checked against ngspice run as a black box):
//!
//! * numbers with engineering suffixes (`4.7k`, `1meg`, `10u`, `1e-9`);
//! * parameter names (letters, digits, `_`; case-insensitive) and `pi`;
//! * `+ - * /`, power `^` or `**` (binding tighter than `*` and than a
//!   leading minus, so `-2^2 = -4`; left-associative, `2^3^2 = 64`);
//! * comparisons `== != < <= > >=` and `&& || !` (true = 1, false = 0),
//!   the conditional `c ? a : b`;
//! * functions `abs sqrt exp ln log` (natural) `log10 sin cos tan asin
//!   acos atan atan2 sinh cosh tanh floor ceil int sgn pow pwr min max`
//!   (`pwr(x, y)` is `|x|^y`).
//!
//! In behavioural sources (`B1 out 0 V={v(in)*2}`) an expression may also
//! read circuit quantities, `v(node)`, `v(a, b)` and `i(vsource)`
//! ([`Probe`]s), and is differentiated with respect to them for Newton's
//! method ([`Expr::eval_gradient`]). `u(x)` (step) and `uramp(x)` serve
//! switching models. `.func` definitions ([`UserFunc`]) are expanded where
//! they are called.
//!
//! Every intermediate result must be finite; a division by zero or a
//! `sqrt` of a negative number is an error, never NaN. Sizes and nesting
//! are bounded because decks are hostile input.

use crate::dims::Unit;
use cc_math::units::parse_si;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Longest expression text accepted.
pub const MAX_EXPR_LEN: usize = 4096;
/// Deepest nesting of parentheses, operators and calls.
pub const MAX_EXPR_DEPTH: usize = 64;
/// Most tokens in one expression (bounds the depth of operator chains).
pub const MAX_EXPR_TOKENS: usize = 1024;
/// Most nodes of an expression after `.func` calls are expanded.
pub const MAX_EXPR_NODES: usize = 65_536;
/// Most circuit quantities one expression reads.
pub const MAX_PROBES: usize = 64;
/// Deepest expression tree, user functions expanded (a sum of
/// [`MAX_EXPR_TOKENS`] tokens stays within it).
pub const MAX_TREE_DEPTH: usize = MAX_EXPR_TOKENS;

/// A parsed expression.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Expr {
    text: String,
    node: Node,
}

/// Two expressions are equal when they print the same (the text they
/// were read from may differ in spacing, braces and parameter names).
impl PartialEq for Expr {
    fn eq(&self, other: &Self) -> bool {
        let probe = |k: usize| format!("#{k}");
        self.to_text(&probe) == other.to_text(&probe)
    }
}

/// A circuit quantity read by a behavioural expression, by name as
/// written (`v(a)`, `v(a, b)`, `i(v1)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Probe {
    /// `v(a)` (`None`) or `v(a, b)`.
    Voltage(String, Option<String>),
    /// `i(name)`: the branch current of a voltage source, inductor or
    /// voltage-output controlled source.
    Current(String),
}

/// A `.func name(args) {body}` definition.
#[derive(Debug, Clone, PartialEq)]
pub struct UserFunc {
    pub params: Vec<String>,
    body: Node,
}

impl UserFunc {
    /// Parses `body` with parameters `params`; `funcs` are the functions
    /// defined before it (a function cannot call itself).
    pub fn parse(
        params: Vec<String>,
        body: &str,
        funcs: &dyn Fn(&str) -> Option<UserFunc>,
    ) -> Result<Self, String> {
        let e = Expr::parse_with(body, funcs)?;
        Ok(Self {
            params,
            body: e.node,
        })
    }

    /// Number of terms of the body.
    pub fn size(&self) -> usize {
        self.body.size()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Node {
    Num(f64),
    Var(String),
    /// Index into the probe list of the expression.
    Probe(usize),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin(Op, Box<Node>, Box<Node>),
    Cond(Box<Node>, Box<Node>, Box<Node>),
    Call(Func, Vec<Node>),
}

impl Node {
    fn size(&self) -> usize {
        match self {
            Node::Num(_) | Node::Var(_) | Node::Probe(_) => 1,
            Node::Neg(a) | Node::Not(a) => 1 + a.size(),
            Node::Bin(_, a, b) => 1 + a.size() + b.size(),
            Node::Cond(c, a, b) => 1 + c.size() + a.size() + b.size(),
            Node::Call(_, args) => 1 + args.iter().map(Node::size).sum::<usize>(),
        }
    }

    /// Longest path from this node to a leaf.
    fn depth(&self) -> usize {
        match self {
            Node::Num(_) | Node::Var(_) | Node::Probe(_) => 1,
            Node::Neg(a) | Node::Not(a) => 1 + a.depth(),
            Node::Bin(_, a, b) => 1 + a.depth().max(b.depth()),
            Node::Cond(c, a, b) => 1 + c.depth().max(a.depth()).max(b.depth()),
            Node::Call(_, args) => 1 + args.iter().map(Node::depth).max().unwrap_or(0),
        }
    }

    /// The node read as a behavioural source reads the same text.
    fn behavioural(&self) -> Node {
        let sub = |n: &Node| Box::new(n.behavioural());
        match self {
            Node::Num(_) | Node::Var(_) | Node::Probe(_) => self.clone(),
            Node::Neg(a) => Node::Neg(sub(a)),
            Node::Not(a) => Node::Not(sub(a)),
            Node::Bin(op, a, b) => Node::Bin(*op, sub(a), sub(b)),
            Node::Cond(c, a, b) => Node::Cond(sub(c), sub(a), sub(b)),
            Node::Call(f, args) => Node::Call(
                f.behavioural(),
                args.iter().map(Node::behavioural).collect(),
            ),
        }
    }

    /// Uses of variable `name`.
    fn uses(&self, name: &str) -> usize {
        match self {
            Node::Var(v) => usize::from(v == name),
            Node::Num(_) | Node::Probe(_) => 0,
            Node::Neg(a) | Node::Not(a) => a.uses(name),
            Node::Bin(_, a, b) => a.uses(name) + b.uses(name),
            Node::Cond(c, a, b) => c.uses(name) + a.uses(name) + b.uses(name),
            Node::Call(_, args) => args.iter().map(|a| a.uses(name)).sum(),
        }
    }

    /// The node with each variable in `bind` replaced by its node.
    fn substitute(&self, bind: &[(String, Node)]) -> Node {
        let sub = |n: &Node| Box::new(n.substitute(bind));
        match self {
            Node::Var(v) => bind
                .iter()
                .find(|(k, _)| k == v)
                .map_or_else(|| self.clone(), |(_, n)| n.clone()),
            Node::Num(_) | Node::Probe(_) => self.clone(),
            Node::Neg(a) => Node::Neg(sub(a)),
            Node::Not(a) => Node::Not(sub(a)),
            Node::Bin(op, a, b) => Node::Bin(*op, sub(a), sub(b)),
            Node::Cond(c, a, b) => Node::Cond(sub(c), sub(a), sub(b)),
            Node::Call(f, args) => {
                Node::Call(*f, args.iter().map(|a| a.substitute(bind)).collect())
            }
        }
    }

    /// The node with variables known to `lookup` replaced by numbers.
    fn bind(&self, lookup: &dyn Fn(&str) -> Option<f64>) -> Node {
        let sub = |n: &Node| Box::new(n.bind(lookup));
        match self {
            Node::Var(v) => lookup(v).map_or_else(|| self.clone(), Node::Num),
            Node::Num(_) | Node::Probe(_) => self.clone(),
            Node::Neg(a) => Node::Neg(sub(a)),
            Node::Not(a) => Node::Not(sub(a)),
            Node::Bin(op, a, b) => Node::Bin(*op, sub(a), sub(b)),
            Node::Cond(c, a, b) => Node::Cond(sub(c), sub(a), sub(b)),
            Node::Call(f, args) => Node::Call(*f, args.iter().map(|a| a.bind(lookup)).collect()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Func {
    Abs,
    Sqrt,
    Exp,
    Ln,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sinh,
    Cosh,
    Tanh,
    Floor,
    Ceil,
    Int,
    Sgn,
    /// `x^y` with the sign of `x`: `pow` in parameters.
    Pow,
    /// `|x|^y`: `pwr` in parameters, `pow` in behavioural sources.
    Pwr,
    /// `sign(x)·|x|^y`: `pwr` in behavioural sources.
    Pwrs,
    Min,
    Max,
    /// Unit step: 1 for x > 0, else 0.
    U,
    /// x for x > 0, else 0.
    Uramp,
}

impl Func {
    fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "abs" => Self::Abs,
            "sqrt" => Self::Sqrt,
            "exp" => Self::Exp,
            "ln" | "log" => Self::Ln,
            "log10" => Self::Log10,
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "asin" => Self::Asin,
            "acos" => Self::Acos,
            "atan" => Self::Atan,
            "atan2" => Self::Atan2,
            "sinh" => Self::Sinh,
            "cosh" => Self::Cosh,
            "tanh" => Self::Tanh,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "int" => Self::Int,
            "sgn" | "sign" => Self::Sgn,
            "pow" => Self::Pow,
            "pwr" => Self::Pwr,
            "min" => Self::Min,
            "max" => Self::Max,
            "u" => Self::U,
            "uramp" => Self::Uramp,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Abs => "abs",
            Self::Sqrt => "sqrt",
            Self::Exp => "exp",
            Self::Ln => "ln",
            Self::Log10 => "log10",
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
            Self::Asin => "asin",
            Self::Acos => "acos",
            Self::Atan => "atan",
            Self::Atan2 => "atan2",
            Self::Sinh => "sinh",
            Self::Cosh => "cosh",
            Self::Tanh => "tanh",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Int => "int",
            Self::Sgn => "sgn",
            Self::Pow => "pow",
            Self::Pwr => "pwr",
            Self::Pwrs => "pwrs",
            Self::Min => "min",
            Self::Max => "max",
            Self::U => "u",
            Self::Uramp => "uramp",
        }
    }

    /// The function a behavioural source means by the name that means
    /// `self` in parameters (ngspice, as a black box: `pow` is `|x|^y`
    /// and `pwr` keeps the sign there).
    fn behavioural(self) -> Self {
        match self {
            Self::Pow => Self::Pwr,
            Self::Pwr => Self::Pwrs,
            f => f,
        }
    }

    /// Name in a behavioural source.
    fn behavioural_name(self) -> &'static str {
        match self {
            Self::Pow | Self::Pwr => "pow",
            Self::Pwrs => "pwr",
            f => f.name(),
        }
    }

    /// Smallest and largest argument count.
    fn arity(self) -> (usize, usize) {
        match self {
            // `min`/`max` of more than two values differ between SPICE
            // programs, so only two are accepted.
            Self::Atan2 | Self::Pow | Self::Pwr | Self::Pwrs | Self::Min | Self::Max => (2, 2),
            _ => (1, 1),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Sym(&'static str),
    Probe(usize),
}

const SYMBOLS: [&str; 20] = [
    "**", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "^", "<", ">", "!", "?", ":",
    "(", ")", ",",
];

/// Splits `text` into tokens; with `probes`, `v(...)` and `i(...)` become
/// [`Tok::Probe`]s (their arguments are node or element names, which may
/// contain characters such as `.`).
fn lex(text: &str, mut probes: Option<&mut Vec<Probe>>) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let Some(c) = rest.chars().next() else {
            return Ok(out);
        };
        if out.len() >= MAX_EXPR_TOKENS {
            return Err(format!("more than {MAX_EXPR_TOKENS} tokens"));
        }
        if c.is_ascii_digit()
            || (c == '.' && rest.chars().nth(1).is_some_and(|d| d.is_ascii_digit()))
        {
            let bytes = rest.as_bytes();
            let mut end = 0;
            while bytes
                .get(end)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
            {
                end += 1;
            }
            // An exponent only when digits follow (`1e-9`, not `1meg`).
            if matches!(bytes.get(end), Some(b'e' | b'E')) {
                let mut k = end + 1;
                if matches!(bytes.get(k), Some(b'+' | b'-')) {
                    k += 1;
                }
                if bytes.get(k).is_some_and(u8::is_ascii_digit) {
                    end = k;
                    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                        end += 1;
                    }
                }
            }
            // Multiplier and unit letters (`4.7k`, `10uF`).
            while bytes.get(end).is_some_and(u8::is_ascii_alphabetic) {
                end += 1;
            }
            let (num, tail) = rest.split_at(end);
            let v = parse_si(num).map_err(|e| format!("bad number {num:?}: {e}"))?;
            out.push(Tok::Num(v));
            rest = tail;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let end = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                .unwrap_or(rest.len());
            let (name, tail) = rest.split_at(end);
            let name = name.to_ascii_lowercase();
            if let Some(list) = probes.as_deref_mut()
                && (name == "v" || name == "i")
                && let Some(inner) = tail.trim_start().strip_prefix('(')
            {
                let close = inner
                    .find(')')
                    .ok_or_else(|| format!("{name}( without `)`"))?;
                let args: Vec<String> = inner
                    .get(..close)
                    .unwrap_or("")
                    .split(',')
                    .map(|a| a.trim().to_ascii_lowercase())
                    .collect();
                let bad = |a: &String| a.is_empty() || a.contains(char::is_whitespace);
                let probe = match (name.as_str(), args.as_slice()) {
                    ("v", [a]) if !bad(a) => Probe::Voltage(a.clone(), None),
                    ("v", [a, b]) if !bad(a) && !bad(b) => {
                        Probe::Voltage(a.clone(), Some(b.clone()))
                    }
                    ("i", [a]) if !bad(a) => Probe::Current(a.clone()),
                    _ => {
                        return Err(format!(
                            "{name}(...) takes {} name",
                            if name == "v" {
                                "one or two node"
                            } else {
                                "one element"
                            }
                        ));
                    }
                };
                let k = match list.iter().position(|p| *p == probe) {
                    Some(k) => k,
                    None => {
                        if list.len() >= MAX_PROBES {
                            return Err(format!("more than {MAX_PROBES} circuit quantities"));
                        }
                        list.push(probe);
                        list.len() - 1
                    }
                };
                out.push(Tok::Probe(k));
                rest = inner.get(close + 1..).unwrap_or("");
                continue;
            }
            out.push(Tok::Name(name));
            rest = tail;
        } else if let Some(sym) = SYMBOLS.iter().find(|s| rest.starts_with(**s)) {
            out.push(Tok::Sym(sym));
            rest = rest.get(sym.len()..).unwrap_or("");
        } else {
            return Err(format!("unexpected character {c:?}"));
        }
    }
}

struct Parser<'f> {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
    funcs: &'f dyn Fn(&str) -> Option<UserFunc>,
    /// Terms added by expanding user functions so far.
    inlined: usize,
    /// Reading a behavioural source (see [`Func::behavioural`]).
    behavioural: bool,
}

impl Parser<'_> {
    fn peek_sym(&self) -> Option<&'static str> {
        match self.toks.get(self.pos) {
            Some(Tok::Sym(s)) => Some(s),
            _ => None,
        }
    }

    fn eat(&mut self, sym: &str) -> bool {
        if self.peek_sym() == Some(sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, sym: &str) -> Result<(), String> {
        if self.eat(sym) {
            Ok(())
        } else {
            Err(format!("expected `{sym}`"))
        }
    }

    /// The `,` between call arguments (a missing `)` is the usual slip).
    fn expect_separator(&mut self) -> Result<(), String> {
        if self.eat(",") {
            Ok(())
        } else if self.pos >= self.toks.len() {
            Err("a `(` is not closed".into())
        } else {
            Err("expected `,` or `)`".into())
        }
    }

    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_EXPR_DEPTH {
            Err(format!("nested deeper than {MAX_EXPR_DEPTH} levels"))
        } else {
            Ok(())
        }
    }

    /// `or ? cond : cond` (right-associative).
    fn cond(&mut self) -> Result<Node, String> {
        self.enter()?;
        let c = self.binary(0)?;
        let node = if self.eat("?") {
            let a = self.cond()?;
            self.expect(":")?;
            let b = self.cond()?;
            Node::Cond(Box::new(c), Box::new(a), Box::new(b))
        } else {
            c
        };
        self.depth -= 1;
        Ok(node)
    }

    /// Left-associative binary operators by precedence level.
    fn binary(&mut self, level: usize) -> Result<Node, String> {
        const LEVELS: [&[(&str, Op)]; 5] = [
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[
                ("==", Op::Eq),
                ("!=", Op::Ne),
                ("<=", Op::Le),
                (">=", Op::Ge),
                ("<", Op::Lt),
                (">", Op::Gt),
            ],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div)],
        ];
        let Some(ops) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        while let Some(&(_, op)) = ops.iter().find(|(s, _)| self.peek_sym() == Some(*s)) {
            self.pos += 1;
            let right = self.binary(level + 1)?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    /// Leading `-`, `+`, `!`, applied to a power (`-2^2 = -(2^2)`).
    fn unary(&mut self) -> Result<Node, String> {
        self.enter()?;
        let node = if self.eat("-") {
            Node::Neg(Box::new(self.unary()?))
        } else if self.eat("+") {
            self.unary()?
        } else if self.eat("!") {
            Node::Not(Box::new(self.unary()?))
        } else {
            self.power()?
        };
        self.depth -= 1;
        Ok(node)
    }

    /// `primary (^ unary)*`, left-associative like SPICE decks expect.
    fn power(&mut self) -> Result<Node, String> {
        let mut left = self.primary()?;
        while self.eat("^") || self.eat("**") {
            self.enter()?;
            let right = self.unary_operand()?;
            self.depth -= 1;
            left = Node::Bin(Op::Pow, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    /// The exponent: a primary with optional signs (`2^-1`).
    fn unary_operand(&mut self) -> Result<Node, String> {
        if self.eat("-") {
            self.enter()?;
            let n = Node::Neg(Box::new(self.unary_operand()?));
            self.depth -= 1;
            Ok(n)
        } else if self.eat("+") {
            self.unary_operand()
        } else {
            self.primary()
        }
    }

    fn primary(&mut self) -> Result<Node, String> {
        match self.toks.get(self.pos).cloned() {
            Some(Tok::Num(v)) => {
                self.pos += 1;
                Ok(Node::Num(v))
            }
            Some(Tok::Probe(k)) => {
                self.pos += 1;
                Ok(Node::Probe(k))
            }
            Some(Tok::Name(name)) => {
                self.pos += 1;
                if !self.eat("(") {
                    return Ok(Node::Var(name));
                }
                let Some(func) = Func::by_name(&name)
                    .map(|f| if self.behavioural { f.behavioural() } else { f })
                else {
                    let Some(user) = (self.funcs)(&name) else {
                        return Err(format!("not yet supported: function {name}()"));
                    };
                    self.enter()?;
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.cond()?);
                            if self.eat(")") {
                                break;
                            }
                            self.expect_separator()?;
                        }
                    }
                    self.depth -= 1;
                    if args.len() != user.params.len() {
                        return Err(format!(
                            "{name}() takes {} arguments, not {}",
                            user.params.len(),
                            args.len()
                        ));
                    }
                    // Expanded size: the body, with each use of a
                    // parameter replaced by its argument.
                    let size =
                        user.params
                            .iter()
                            .zip(&args)
                            .fold(user.body.size(), |acc, (p, a)| {
                                acc.saturating_add(
                                    user.body.uses(p).saturating_mul(a.size().saturating_sub(1)),
                                )
                            });
                    self.inlined = self.inlined.saturating_add(size);
                    if size > MAX_EXPR_NODES || self.inlined > MAX_EXPR_NODES {
                        return Err(format!(
                            "{name}() expands to more than {MAX_EXPR_NODES} terms"
                        ));
                    }
                    let bind: Vec<(String, Node)> = user.params.iter().cloned().zip(args).collect();
                    let body = if self.behavioural {
                        user.body.behavioural()
                    } else {
                        user.body
                    };
                    let n = body.substitute(&bind);
                    if n.depth() > MAX_TREE_DEPTH {
                        return Err(format!(
                            "{name}() nests deeper than {MAX_TREE_DEPTH} levels"
                        ));
                    }
                    return Ok(n);
                };
                self.enter()?;
                let mut args = Vec::new();
                if !self.eat(")") {
                    loop {
                        args.push(self.cond()?);
                        if self.eat(")") {
                            break;
                        }
                        self.expect_separator()?;
                    }
                }
                self.depth -= 1;
                let (lo, hi) = func.arity();
                if args.len() < lo || args.len() > hi {
                    return Err(format!(
                        "{name}() takes {lo}..{hi} arguments, not {}",
                        args.len()
                    ));
                }
                Ok(Node::Call(func, args))
            }
            Some(Tok::Sym("(")) => {
                self.pos += 1;
                self.enter()?;
                let n = self.cond()?;
                self.expect(")")?;
                self.depth -= 1;
                Ok(n)
            }
            Some(Tok::Sym(s)) => Err(format!("unexpected `{s}`")),
            None => Err("expression ends too early".into()),
        }
    }
}

impl Expr {
    /// Parses `text` (without its braces or quotes).
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::parse_with(text, &|_| None)
    }

    /// Parses `text`, expanding calls of the user functions `funcs`.
    pub fn parse_with(
        text: &str,
        funcs: &dyn Fn(&str) -> Option<UserFunc>,
    ) -> Result<Self, String> {
        Self::parse_inner(text, funcs, None)
    }

    /// Parses a behavioural expression, which may also read circuit
    /// quantities; returns them in the order [`Expr::eval_gradient`]
    /// expects their values.
    pub fn parse_behavioural(
        text: &str,
        funcs: &dyn Fn(&str) -> Option<UserFunc>,
    ) -> Result<(Self, Vec<Probe>), String> {
        let mut probes = Vec::new();
        let e = Self::parse_inner(text, funcs, Some(&mut probes))?;
        Ok((e, probes))
    }

    fn parse_inner(
        text: &str,
        funcs: &dyn Fn(&str) -> Option<UserFunc>,
        probes: Option<&mut Vec<Probe>>,
    ) -> Result<Self, String> {
        let text = text.trim();
        if text.len() > MAX_EXPR_LEN {
            return Err(format!("expression longer than {MAX_EXPR_LEN} bytes"));
        }
        if text.is_empty() {
            return Err("empty expression".into());
        }
        let behavioural = probes.is_some();
        let mut p = Parser {
            toks: lex(text, probes).map_err(|e| format!("in {text:?}: {e}"))?,
            pos: 0,
            depth: 0,
            funcs,
            inlined: 0,
            behavioural,
        };
        let node = p.cond().map_err(|e| format!("in {text:?}: {e}"))?;
        if let Some(t) = p.toks.get(p.pos) {
            return Err(format!(
                "in {text:?}: unexpected {t:?} after the expression"
            ));
        }
        if node.size() > MAX_EXPR_NODES {
            return Err(format!("in {text:?}: more than {MAX_EXPR_NODES} terms"));
        }
        if node.depth() > MAX_TREE_DEPTH {
            return Err(format!(
                "in {text:?}: nested deeper than {MAX_TREE_DEPTH} levels"
            ));
        }
        Ok(Self {
            text: text.to_owned(),
            node,
        })
    }

    /// A polynomial `Σ c_k · Π probe_j^e_kj` in SPICE `POLY(n)` order:
    /// the constant, then the terms of degree 1, 2, ... with the
    /// exponents of earlier probes falling first (`x1², x1·x2, x2²`).
    pub fn polynomial(dims: usize, coefficients: &[f64]) -> Self {
        let mut terms: Vec<Node> = Vec::new();
        let mut exps = std::iter::once(vec![0usize; dims]).chain((1..).flat_map(|d| {
            let mut all = Vec::new();
            exponents(dims, d, &mut Vec::new(), &mut all);
            all
        }));
        for &c in coefficients {
            let Some(e) = exps.next() else { break };
            if c == 0.0 {
                continue;
            }
            let mut factors = vec![Node::Num(c)];
            for (j, &k) in e.iter().enumerate() {
                factors.extend(std::iter::repeat_n(Node::Probe(j), k));
            }
            terms.push(balanced(factors, Op::Mul));
        }
        let node = balanced(terms, Op::Add);
        let text = format!(
            "poly({dims}) {}",
            coefficients
                .iter()
                .map(|c| format!("{c:e}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        Self { text, node }
    }

    /// `(n, coefficients)` of an expression made by [`Expr::polynomial`].
    pub fn polynomial_terms(&self) -> Option<(usize, Vec<f64>)> {
        let (n, coefficients) = self.text.strip_prefix("poly(")?.split_once(')')?;
        let c: Option<Vec<f64>> = coefficients
            .split_whitespace()
            .map(|t| t.parse().ok())
            .collect();
        Some((n.parse().ok()?, c?))
    }

    /// The expression with the variables `lookup` knows (parameters)
    /// replaced by their values.
    pub fn bind(&self, lookup: &dyn Fn(&str) -> Option<f64>) -> Self {
        Self {
            text: self.text.clone(),
            node: self.node.bind(lookup),
        }
    }

    /// The expression as text, with probe `k` written as `probe(k)`.
    pub fn to_text(&self, probe: &dyn Fn(usize) -> String) -> String {
        let mut out = String::new();
        write_node(&self.node, probe, &mut out);
        out
    }

    /// Number of terms (a measure of evaluation cost).
    pub fn size(&self) -> usize {
        self.node.size()
    }

    /// Whether `name` is a built-in function.
    pub fn is_builtin(name: &str) -> bool {
        Func::by_name(name).is_some() || matches!(name, "v" | "i")
    }

    /// The expression text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The parameter names the expression reads (not `pi` unless a
    /// parameter of that name is looked up first).
    pub fn names(&self) -> BTreeSet<String> {
        fn walk(n: &Node, out: &mut BTreeSet<String>) {
            match n {
                Node::Num(_) | Node::Probe(_) => {}
                Node::Var(v) => {
                    out.insert(v.clone());
                }
                Node::Neg(a) | Node::Not(a) => walk(a, out),
                Node::Bin(_, a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                Node::Cond(c, a, b) => {
                    walk(c, out);
                    walk(a, out);
                    walk(b, out);
                }
                Node::Call(_, args) => args.iter().for_each(|a| walk(a, out)),
            }
        }
        let mut out = BTreeSet::new();
        walk(&self.node, &mut out);
        out
    }

    /// The unit of the value, given the units of the names it reads.
    pub(crate) fn unit(&self, of: &dyn Fn(&str) -> Unit) -> Unit {
        unit(&self.node, of)
    }

    /// Evaluates with parameter values from `lookup` (`pi` is π unless
    /// `lookup` knows a parameter of that name).
    pub fn eval(&self, lookup: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        eval(&self.node, lookup, &[])
            .map(|d| d.v)
            .map_err(|e| format!("in {:?}: {e}", self.text))
    }

    /// Value and gradient with respect to the probes, whose values are
    /// `probes` (in the order of [`Expr::parse_behavioural`]).
    pub fn eval_gradient(
        &self,
        lookup: &dyn Fn(&str) -> Option<f64>,
        probes: &[f64],
    ) -> Result<(f64, Vec<f64>), String> {
        let d = eval(&self.node, lookup, probes).map_err(|e| format!("in {:?}: {e}", self.text))?;
        let mut grad = d.d;
        grad.resize(probes.len(), 0.0);
        if let Some(g) = grad.iter().find(|g| !g.is_finite()) {
            return Err(format!(
                "in {:?}: the slope ({g}) is not finite at this point",
                self.text
            ));
        }
        Ok((d.v, grad))
    }
}

fn unit(n: &Node, of: &dyn Fn(&str) -> Unit) -> Unit {
    match n {
        Node::Num(_) => Unit::Number,
        Node::Var(v) if v == "pi" => Unit::Number,
        Node::Var(v) => of(v),
        Node::Probe(_) => Unit::Unknown,
        Node::Neg(a) => unit(a, of),
        Node::Not(_) => Unit::Number,
        Node::Bin(op, a, b) => {
            let (x, y) = (unit(a, of), unit(b, of));
            match op {
                Op::Add | Op::Sub => x.sum(y),
                Op::Mul => x.times(y),
                Op::Div => x.over(y),
                Op::Pow => match **b {
                    Node::Num(k) => x.power(k),
                    _ => Unit::Unknown,
                },
                _ => Unit::Number,
            }
        }
        Node::Cond(_, a, b) => unit(a, of).sum(unit(b, of)),
        Node::Call(f, args) => {
            let mut units = args.iter().map(|a| unit(a, of));
            let first = units.next().unwrap_or(Unit::Unknown);
            match f {
                Func::Abs | Func::Floor | Func::Ceil | Func::Int | Func::Uramp => first,
                Func::Min | Func::Max => units.fold(first, Unit::sum),
                Func::Sqrt => first.root(),
                Func::Pow | Func::Pwr | Func::Pwrs => match args.get(1) {
                    Some(Node::Num(k)) => first.power(*k),
                    _ => Unit::Unknown,
                },
                _ => Unit::Number,
            }
        }
    }
}

/// Exponent tuples of `dims` variables with total degree `d`, earlier
/// variables' exponents falling first.
/// `a op b op c ...` as a balanced tree (shallow for long sums), 0 if empty.
fn balanced(mut nodes: Vec<Node>, op: Op) -> Node {
    while nodes.len() > 1 {
        let mut next = Vec::with_capacity(nodes.len().div_ceil(2));
        let mut it = nodes.into_iter();
        while let Some(a) = it.next() {
            next.push(match it.next() {
                Some(b) => Node::Bin(op, Box::new(a), Box::new(b)),
                None => a,
            });
        }
        nodes = next;
    }
    nodes.pop().unwrap_or(Node::Num(0.0))
}

fn exponents(dims: usize, d: usize, prefix: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    if prefix.len() + 1 == dims {
        let mut e = prefix.clone();
        e.push(d);
        out.push(e);
        return;
    }
    if dims == 0 {
        return;
    }
    for k in (0..=d).rev() {
        prefix.push(k);
        exponents(dims, d - k, prefix, out);
        prefix.pop();
    }
}

fn write_node(n: &Node, probe: &dyn Fn(usize) -> String, out: &mut String) {
    match n {
        // A negative number prints as a negation, which reads back the same.
        Node::Num(v) if v.is_sign_negative() => out.push_str(&format!("(-{:e})", -v)),
        Node::Num(v) => out.push_str(&format!("{v:e}")),
        Node::Var(v) => out.push_str(v),
        Node::Probe(k) => out.push_str(&probe(*k)),
        Node::Neg(a) => {
            out.push_str("(-");
            write_node(a, probe, out);
            out.push(')');
        }
        Node::Not(a) => {
            out.push_str("(!");
            write_node(a, probe, out);
            out.push(')');
        }
        Node::Bin(op, a, b) => {
            let sym = match op {
                Op::Add => "+",
                Op::Sub => "-",
                Op::Mul => "*",
                Op::Div => "/",
                Op::Pow => "^",
                Op::Eq => "==",
                Op::Ne => "!=",
                Op::Lt => "<",
                Op::Le => "<=",
                Op::Gt => ">",
                Op::Ge => ">=",
                Op::And => "&&",
                Op::Or => "||",
            };
            out.push('(');
            write_node(a, probe, out);
            out.push_str(sym);
            write_node(b, probe, out);
            out.push(')');
        }
        Node::Cond(c, a, b) => {
            out.push('(');
            write_node(c, probe, out);
            out.push('?');
            write_node(a, probe, out);
            out.push(':');
            write_node(b, probe, out);
            out.push(')');
        }
        Node::Call(f, args) => {
            out.push_str(f.behavioural_name());
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_node(a, probe, out);
            }
            out.push(')');
        }
    }
}

fn finite(v: f64, what: &str) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("{what} is not a finite number"))
    }
}

fn truth(v: f64) -> f64 {
    if v != 0.0 { 1.0 } else { 0.0 }
}

/// A value and its gradient with respect to the probes (an empty
/// gradient is all zeros, so parameter expressions never allocate).
struct Dual {
    v: f64,
    d: Vec<f64>,
}

impl Dual {
    fn constant(v: f64) -> Self {
        Self { v, d: Vec::new() }
    }

    /// `f(x)` with `f'(x) = slope`.
    fn chain(self, v: f64, slope: f64) -> Self {
        let d = if slope == 0.0 {
            Vec::new()
        } else {
            self.d.into_iter().map(|g| g * slope).collect()
        };
        Self { v, d }
    }

    /// `ka · a' + kb · b'`.
    fn combine(a: Vec<f64>, ka: f64, b: Vec<f64>, kb: f64) -> Vec<f64> {
        let n = a.len().max(b.len());
        if n == 0 {
            return Vec::new();
        }
        (0..n)
            .map(|i| {
                let x = a.get(i).copied().unwrap_or(0.0);
                let y = b.get(i).copied().unwrap_or(0.0);
                // Skip a zero factor so 0 · inf does not appear.
                let l = if ka == 0.0 || x == 0.0 { 0.0 } else { ka * x };
                let r = if kb == 0.0 || y == 0.0 { 0.0 } else { kb * y };
                l + r
            })
            .collect()
    }

    fn has_slope(&self) -> bool {
        self.d.iter().any(|g| *g != 0.0)
    }
}

fn eval(n: &Node, lookup: &dyn Fn(&str) -> Option<f64>, probes: &[f64]) -> Result<Dual, String> {
    Ok(match n {
        Node::Num(v) => Dual::constant(*v),
        Node::Var(name) => Dual::constant(match lookup(name) {
            Some(v) => v,
            None if name == "pi" => std::f64::consts::PI,
            None => return Err(format!("unknown parameter {name}")),
        }),
        Node::Probe(k) => {
            let v = probes
                .get(*k)
                .copied()
                .ok_or_else(|| "a circuit quantity is not available here".to_owned())?;
            let mut d = vec![0.0; probes.len()];
            if let Some(g) = d.get_mut(*k) {
                *g = 1.0;
            }
            Dual { v, d }
        }
        Node::Neg(a) => {
            let x = eval(a, lookup, probes)?;
            let v = -x.v;
            x.chain(v, -1.0)
        }
        Node::Not(a) => Dual::constant(1.0 - truth(eval(a, lookup, probes)?.v)),
        Node::Cond(c, a, b) => {
            if eval(c, lookup, probes)?.v != 0.0 {
                eval(a, lookup, probes)?
            } else {
                eval(b, lookup, probes)?
            }
        }
        Node::Bin(op, a, b) => {
            let (x, y) = (eval(a, lookup, probes)?, eval(b, lookup, probes)?);
            let flag = |c: bool| Dual::constant(f64::from(u8::from(c)));
            let r = match op {
                Op::Add => Dual {
                    v: x.v + y.v,
                    d: Dual::combine(x.d, 1.0, y.d, 1.0),
                },
                Op::Sub => Dual {
                    v: x.v - y.v,
                    d: Dual::combine(x.d, 1.0, y.d, -1.0),
                },
                Op::Mul => Dual {
                    v: x.v * y.v,
                    d: Dual::combine(x.d, y.v, y.d, x.v),
                },
                Op::Div => {
                    if y.v == 0.0 {
                        return Err("division by zero".into());
                    }
                    let v = x.v / y.v;
                    Dual {
                        v,
                        d: Dual::combine(x.d, 1.0 / y.v, y.d, -v / y.v),
                    }
                }
                // `x^y` is `|x|^y` in ngspice parameters and sources.
                Op::Pow => abs_power(x, y)?,
                Op::Eq => flag(x.v == y.v),
                Op::Ne => flag(x.v != y.v),
                Op::Lt => flag(x.v < y.v),
                Op::Le => flag(x.v <= y.v),
                Op::Gt => flag(x.v > y.v),
                Op::Ge => flag(x.v >= y.v),
                Op::And => Dual::constant(truth(x.v) * truth(y.v)),
                Op::Or => Dual::constant(truth(truth(x.v) + truth(y.v))),
            };
            finite(r.v, "the result")?;
            r
        }
        Node::Call(f, args) => {
            let mut v = Vec::with_capacity(args.len());
            for a in args {
                v.push(eval(a, lookup, probes)?);
            }
            let mut it = v.into_iter();
            let x = it.next().unwrap_or(Dual::constant(0.0));
            let y = it.next().unwrap_or(Dual::constant(0.0));
            let r = call(*f, x, y)?;
            finite(r.v, "the result")?;
            r
        }
    })
}

/// `x^y`: `y·x^(y-1)·x' + x^y·ln(x)·y'` (the second term only where `y`
/// varies).
fn power(x: Dual, y: Dual) -> Result<Dual, String> {
    let v = x.v.powf(y.v);
    let dx = if x.has_slope() {
        y.v * x.v.powf(y.v - 1.0)
    } else {
        0.0
    };
    let dy = if y.has_slope() {
        if x.v <= 0.0 {
            return Err(format!(
                "{}^{} with a varying exponent needs a positive base",
                x.v, y.v
            ));
        }
        v * x.v.ln()
    } else {
        0.0
    };
    Ok(Dual {
        v,
        d: Dual::combine(x.d, dx, y.d, dy),
    })
}

/// `|x|^y`.
fn abs_power(x: Dual, y: Dual) -> Result<Dual, String> {
    let s = if x.v < 0.0 { -1.0 } else { 1.0 };
    let ax = Dual {
        v: x.v.abs(),
        d: x.d.into_iter().map(|g| g * s).collect(),
    };
    power(ax, y)
}

fn call(f: Func, x: Dual, y: Dual) -> Result<Dual, String> {
    let a = x.v;
    Ok(match f {
        Func::Abs => {
            let s = if a > 0.0 {
                1.0
            } else if a < 0.0 {
                -1.0
            } else {
                0.0
            };
            x.chain(a.abs(), s)
        }
        Func::Sqrt => {
            if a < 0.0 {
                return Err(format!("sqrt of a negative number ({a})"));
            }
            let r = a.sqrt();
            let slope = if x.has_slope() { 0.5 / r } else { 0.0 };
            x.chain(r, slope)
        }
        Func::Exp => {
            let r = a.exp();
            x.chain(r, r)
        }
        Func::Ln | Func::Log10 => {
            if a <= 0.0 {
                return Err(format!("logarithm of a number that is not positive ({a})"));
            }
            if f == Func::Ln {
                x.chain(a.ln(), 1.0 / a)
            } else {
                x.chain(a.log10(), 1.0 / (a * std::f64::consts::LN_10))
            }
        }
        Func::Sin => x.chain(a.sin(), a.cos()),
        Func::Cos => x.chain(a.cos(), -a.sin()),
        Func::Tan => {
            let c = a.cos();
            x.chain(a.tan(), 1.0 / (c * c))
        }
        Func::Asin => x.chain(a.asin(), 1.0 / (1.0 - a * a).sqrt()),
        Func::Acos => x.chain(a.acos(), -1.0 / (1.0 - a * a).sqrt()),
        Func::Atan => x.chain(a.atan(), 1.0 / (1.0 + a * a)),
        Func::Atan2 => {
            // atan2(y = a, x = b).
            let b = y.v;
            let r2 = a * a + b * b;
            let (ka, kb) = if r2 == 0.0 {
                (0.0, 0.0)
            } else {
                (b / r2, -a / r2)
            };
            Dual {
                v: a.atan2(b),
                d: Dual::combine(x.d, ka, y.d, kb),
            }
        }
        Func::Sinh => x.chain(a.sinh(), a.cosh()),
        Func::Cosh => x.chain(a.cosh(), a.sinh()),
        Func::Tanh => {
            let t = a.tanh();
            x.chain(t, 1.0 - t * t)
        }
        Func::Floor => Dual::constant(a.floor()),
        Func::Ceil => Dual::constant(a.ceil()),
        Func::Int => Dual::constant(a.trunc()),
        Func::Sgn => Dual::constant(if a > 0.0 {
            1.0
        } else if a < 0.0 {
            -1.0
        } else {
            0.0
        }),
        Func::U => Dual::constant(if a > 0.0 { 1.0 } else { 0.0 }),
        Func::Uramp => {
            if a > 0.0 {
                x
            } else {
                Dual::constant(0.0)
            }
        }
        Func::Pow => power(x, y)?,
        Func::Pwr => abs_power(x, y)?,
        Func::Pwrs => {
            let s = if a < 0.0 { -1.0 } else { 1.0 };
            let p = abs_power(x, y)?;
            Dual {
                v: s * p.v,
                d: p.d.into_iter().map(|g| g * s).collect(),
            }
        }
        Func::Min => {
            if a <= y.v {
                x
            } else {
                y
            }
        }
        Func::Max => {
            if a >= y.v {
                x
            } else {
                y
            }
        }
    })
}

/// Evaluates `text` with no parameters.
pub fn eval_constant(text: &str) -> Result<f64, String> {
    Expr::parse(text)?.eval(&|_| None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(text: &str) -> f64 {
        eval_constant(text).unwrap()
    }

    #[test]
    fn arithmetic_follows_spice_precedence() {
        assert_eq!(ev("1k + 2*3"), 1006.0);
        assert_eq!(ev("-2^2 + 5"), 1.0);
        assert_eq!(ev("2^3^2"), 64.0);
        assert_eq!(ev("2**3*1k"), 8000.0);
        assert_eq!(ev("2^-1"), 0.5);
        // Powers as ngspice evaluates them (black box): `^`, `**` and
        // `pwr` take |x| in parameters, `pow` keeps the sign; in
        // behavioural sources `pow` takes |x| and `pwr` keeps the sign.
        assert_eq!(ev("(-2)^3"), 8.0);
        assert_eq!(ev("(-2)**3"), 8.0);
        assert_eq!(ev("pwr(-2, 3)"), 8.0);
        assert_eq!(ev("pow(-2, 3)"), -8.0);
        assert!(eval_constant("pow(-8, 1/3)").is_err());
        let b = |t: &str| {
            Expr::parse_behavioural(t, &|_| None)
                .unwrap()
                .0
                .eval(&|_| None)
                .unwrap()
        };
        assert_eq!(b("(-2)^3"), 8.0);
        assert_eq!(b("pow(-8, 1/3)"), 2.0);
        assert_eq!(b("pwr(-8, 1/3)"), -2.0);
        assert_eq!(b("-2^2"), -4.0);
        assert_eq!(ev("10/4"), 2.5);
        assert_eq!(ev("(1+2)*(3+4)"), 21.0);
        assert_eq!(ev("4.7k"), 4700.0);
        assert_eq!(ev("1meg/1e3"), 1000.0);
        assert_eq!(ev("10uF*2"), 2e-5);
        assert_eq!(ev(".5"), 0.5);
        assert_eq!(ev("1e-3*1e3"), 1.0);
        assert_eq!(ev("2.5e+2"), 250.0);
        assert_eq!(ev("3 > 2 ? 10 : 20"), 10.0);
        assert_eq!(ev("0 ? 1 : 0 ? 2 : 3"), 3.0);
        assert_eq!(ev("1 == 1 && 2 != 2 || !0"), 1.0);
        assert_eq!(ev("1 <= 1") + ev("2 >= 3") + ev("1 < 0"), 1.0);
        assert!((ev("2*pi") - std::f64::consts::TAU).abs() < 1e-15);
    }

    #[test]
    fn functions_match_their_definitions() {
        assert_eq!(ev("int(2.7)*1k + floor(-2.5)*100 + sgn(-3)*10"), 1690.0);
        assert_eq!(ev("max(1k, 2k)") + ev("min(4, -1)"), 1999.0);
        assert!(
            eval_constant("max(1, 2, 3)")
                .unwrap_err()
                .contains("arguments")
        );
        assert!((ev("log(100)") - 100f64.ln()).abs() < 1e-15);
        assert_eq!(ev("ln(exp(2))"), 2.0);
        assert_eq!(ev("log10(1k)"), 3.0);
        assert_eq!(ev("sqrt(16) + abs(-1) + ceil(0.2)"), 6.0);
        assert!((ev("pwr(-8, 1/3)") - 2.0).abs() < 1e-15);
        assert_eq!(ev("pow(2, 10)"), 1024.0);
        assert!((ev("atan2(1, 1)") - std::f64::consts::FRAC_PI_4).abs() < 1e-15);
        assert_eq!(
            ev("tanh(0) + sinh(0) + cosh(0) + sin(0) + cos(0) + tan(0)"),
            2.0
        );
        assert_eq!(ev("asin(0) + acos(1) + atan(0)"), 0.0);
    }

    #[test]
    fn parameters_are_looked_up_and_listed() {
        let e = Expr::parse("1/(2*PI*R*c)").unwrap();
        assert_eq!(e.names().into_iter().collect::<Vec<_>>(), ["c", "pi", "r"]);
        let v = e
            .eval(&|n| match n {
                "r" => Some(1e3),
                "c" => Some(1e-6),
                _ => None,
            })
            .unwrap();
        assert!((v - 159.154_943_091_895_35).abs() < 1e-9);
        // A parameter named pi wins over the constant.
        assert_eq!(
            Expr::parse("pi").unwrap().eval(&|_| Some(3.0)).unwrap(),
            3.0
        );
        let err = e.eval(&|_| None).unwrap_err();
        assert!(err.contains("unknown parameter r"), "{err}");
    }

    #[test]
    fn behavioural_expressions_read_probes_and_give_slopes() {
        let (e, probes) =
            Expr::parse_behavioural("v(in)*v(x1.mid, out) + 2*i(v1) + v(in)^2 + time", &|_| None)
                .unwrap();
        assert_eq!(
            probes,
            [
                Probe::Voltage("in".into(), None),
                Probe::Voltage("x1.mid".into(), Some("out".into())),
                Probe::Current("v1".into()),
            ]
        );
        let lookup = |n: &str| (n == "time").then_some(0.5);
        let (v, g) = e.eval_gradient(&lookup, &[2.0, 3.0, 0.25]).unwrap();
        assert_eq!(v, 2.0 * 3.0 + 0.5 + 4.0 + 0.5);
        assert_eq!(g, [3.0 + 4.0, 2.0, 2.0]);
        // Slopes of every function match a central difference.
        for f in [
            "abs(v(a))",
            "sqrt(v(a))",
            "exp(v(a))",
            "ln(v(a))",
            "log10(v(a))",
            "sin(v(a))",
            "cos(v(a))",
            "tan(v(a))",
            "asin(v(a)/3)",
            "acos(v(a)/3)",
            "atan(v(a))",
            "atan2(v(a), 2)",
            "sinh(v(a))",
            "cosh(v(a))",
            "tanh(v(a))",
            "pow(v(a), 3)",
            "pwr(-v(a), 2.5)",
            "2^v(a)",
            "v(a)^v(a)",
            "min(v(a), 1)",
            "max(v(a), 1)",
            "uramp(v(a) - 1)",
            "u(v(a)) * v(a)",
            "v(a) > 1 ? v(a)*v(a) : 0",
            "1/v(a)",
            "-v(a)",
        ] {
            let (e, _) = Expr::parse_behavioural(f, &|_| None).unwrap();
            let at = |x: f64| e.eval_gradient(&|_| None, &[x]).unwrap();
            let (_, g) = at(1.3);
            let h = 1e-6;
            let num = (at(1.3 + h).0 - at(1.3 - h).0) / (2.0 * h);
            assert!(
                (g[0] - num).abs() < 1e-6 * num.abs().max(1.0),
                "{f}: {} vs {num}",
                g[0]
            );
        }
        // Parameters may be bound before simulation; unknown names stay.
        let (e, _) = Expr::parse_behavioural("k*v(a) + time", &|_| None).unwrap();
        let bound = e.bind(&|n| (n == "k").then_some(4.0));
        assert_eq!(bound.names().into_iter().collect::<Vec<_>>(), ["time"]);
        assert_eq!(
            bound.eval_gradient(&|_| Some(1.0), &[2.0]).unwrap(),
            (9.0, vec![4.0])
        );
        let err = Expr::parse_behavioural("sqrt(v(a))", &|_| None)
            .unwrap()
            .0
            .eval_gradient(&|_| None, &[0.0])
            .unwrap_err();
        assert!(err.contains("slope"), "{err}");
        for bad in ["v()", "v(a, b, c)", "i(a, b)", "v(a b)", "v(a"] {
            assert!(Expr::parse_behavioural(bad, &|_| None).is_err(), "{bad}");
        }
        // Outside behavioural sources `v(` is an unknown function.
        assert!(Expr::parse("v(a)").unwrap_err().contains("function v"));
        let many: String = (0..=MAX_PROBES).map(|k| format!("v(n{k})+")).collect();
        assert!(Expr::parse_behavioural(&format!("{many}0"), &|_| None).is_err());
    }

    #[test]
    fn polynomials_follow_the_spice_poly_order() {
        // Checked against ngspice: x1 = 2, x2 = 3.
        let p = |dims: usize, c: &[f64], x: &[f64]| {
            Expr::polynomial(dims, c)
                .eval_gradient(&|_| None, x)
                .unwrap()
        };
        assert_eq!(p(1, &[1.0, 2.0, 3.0, 4.0], &[2.0]).0, 49.0);
        assert_eq!(p(1, &[5.0], &[2.0]).0, 5.0);
        let unit = |k: usize| {
            let mut c = vec![0.0; 10];
            c[k] = 1.0;
            p(2, &c, &[2.0, 3.0]).0
        };
        assert_eq!(
            (0..10).map(unit).collect::<Vec<_>>(),
            [1.0, 2.0, 3.0, 4.0, 6.0, 9.0, 8.0, 12.0, 18.0, 27.0]
        );
        let (v, g) = p(2, &[0.0, 1.0, 1.0, 0.0, 1.0], &[2.0, 3.0]);
        assert_eq!((v, g), (11.0, vec![4.0, 3.0]));
        assert_eq!(p(3, &[], &[1.0, 2.0, 3.0]).0, 0.0);
    }

    #[test]
    fn user_functions_expand_where_called() {
        let sq = UserFunc::parse(vec!["x".into()], "x*x", &|_| None).unwrap();
        let hyp = UserFunc::parse(vec!["a".into(), "b".into()], "sqrt(sq(a) + sq(b))", &|n| {
            (n == "sq").then(|| sq.clone())
        })
        .unwrap();
        let funcs = |n: &str| match n {
            "sq" => Some(sq.clone()),
            "hyp" => Some(hyp.clone()),
            _ => None,
        };
        assert_eq!(
            Expr::parse_with("hyp(3, 4) + sq(2)", &funcs)
                .unwrap()
                .eval(&|_| None)
                .unwrap(),
            9.0
        );
        let (e, p) = Expr::parse_behavioural("sq(v(a))", &funcs).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(
            e.eval_gradient(&|_| None, &[3.0]).unwrap(),
            (9.0, vec![6.0])
        );
        assert!(
            Expr::parse_with("sq(1, 2)", &funcs)
                .unwrap_err()
                .contains("arguments")
        );
        // Doubling at each level would explode; the size is checked first.
        let mut table: Vec<(String, UserFunc)> = Vec::new();
        let mut err = String::new();
        for k in 0..40 {
            let body = if k == 0 {
                "x+x".to_owned()
            } else {
                format!("f{}(x)+f{}(x)", k - 1, k - 1)
            };
            let lookup = |n: &str| table.iter().find(|(m, _)| m == n).map(|(_, f)| f.clone());
            match UserFunc::parse(vec!["x".into()], &body, &lookup) {
                Ok(f) => table.push((format!("f{k}"), f)),
                Err(e) => {
                    err = e;
                    break;
                }
            }
        }
        assert!(err.contains("more than"), "{err}");
    }

    #[test]
    fn expressions_print_back_to_the_same_value() {
        for text in [
            "-2^2 + 5",
            "2^3^2",
            "1 < 2 && !(3 > 4) ? max(1, 2) : 0",
            "pwr(-8, 1/3)*1k",
            "u(1) + uramp(-2) + atan2(1, 2)",
            "(1 - 2) - 3",
        ] {
            // Printed text is read as a behavioural source reads it.
            let (e, _) = Expr::parse_behavioural(text, &|_| None).unwrap();
            let (back, _) =
                Expr::parse_behavioural(&e.to_text(&|_| String::new()), &|_| None).unwrap();
            assert_eq!(
                back.eval(&|_| None).unwrap(),
                e.eval(&|_| None).unwrap(),
                "{text}"
            );
        }
        let (e, _) = Expr::parse_behavioural("v(a)*i(v1)", &|_| None).unwrap();
        assert_eq!(e.to_text(&|k| format!("p{k}")), "(p0*p1)");
    }

    #[test]
    fn bad_and_hostile_expressions_are_errors() {
        for (text, want) in [
            ("", "empty"),
            ("1/0", "division by zero"),
            ("sqrt(-1)", "negative"),
            ("ln(0)", "not positive"),
            ("10^400", "finite"),
            ("acos(2)", "finite"),
            ("1 +", "too early"),
            ("(1", "expected `)`"),
            ("1 2", "after the expression"),
            ("foo(1)", "not yet supported: function foo"),
            ("pow(1)", "arguments"),
            ("1 $ 2", "unexpected character"),
            ("a ? 1", "expected `:`"),
        ] {
            let err = eval_constant(text).unwrap_err();
            assert!(err.contains(want), "{text}: {err}");
        }
        let deep = format!("{}1{}", "(".repeat(100), ")".repeat(100));
        assert!(eval_constant(&deep).unwrap_err().contains("deeper"));
        let minus = format!("{}1", "-".repeat(100));
        assert!(eval_constant(&minus).unwrap_err().contains("deeper"));
        let pow = format!("2{}", "^-".repeat(100));
        assert!(eval_constant(&pow).is_err());
        let long = "1+".repeat(MAX_EXPR_LEN);
        assert!(eval_constant(&long).unwrap_err().contains("longer"));
        let many = format!("1{}", "+1".repeat(MAX_EXPR_TOKENS));
        assert!(eval_constant(&many).unwrap_err().contains("tokens"));
        let flat = format!("1{}", "+1".repeat(500));
        assert_eq!(ev(&flat), 501.0);
    }
}
