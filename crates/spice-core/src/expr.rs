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
//! Every intermediate result must be finite; a division by zero or a
//! `sqrt` of a negative number is an error, never NaN. Sizes and nesting
//! are bounded because decks are hostile input.

use cc_math::units::parse_si;
use std::collections::BTreeSet;

/// Longest expression text accepted.
pub const MAX_EXPR_LEN: usize = 4096;
/// Deepest nesting of parentheses, operators and calls.
pub const MAX_EXPR_DEPTH: usize = 64;
/// Most tokens in one expression (bounds the depth of operator chains).
pub const MAX_EXPR_TOKENS: usize = 1024;

/// A parsed expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    text: String,
    node: Node,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f64),
    Var(String),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin(Op, Box<Node>, Box<Node>),
    Cond(Box<Node>, Box<Node>, Box<Node>),
    Call(Func, Vec<Node>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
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

#[derive(Debug, Clone, Copy, PartialEq)]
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
    Pow,
    Pwr,
    Min,
    Max,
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
            _ => return None,
        })
    }

    /// Smallest and largest argument count.
    fn arity(self) -> (usize, usize) {
        match self {
            // `min`/`max` of more than two values differ between SPICE
            // programs, so only two are accepted.
            Self::Atan2 | Self::Pow | Self::Pwr | Self::Min | Self::Max => (2, 2),
            _ => (1, 1),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Sym(&'static str),
}

const SYMBOLS: [&str; 20] = [
    "**", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "^", "<", ">", "!", "?", ":",
    "(", ")", ",",
];

fn lex(text: &str) -> Result<Vec<Tok>, String> {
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
            out.push(Tok::Name(name.to_ascii_lowercase()));
            rest = tail;
        } else if let Some(sym) = SYMBOLS.iter().find(|s| rest.starts_with(**s)) {
            out.push(Tok::Sym(sym));
            rest = rest.get(sym.len()..).unwrap_or("");
        } else {
            return Err(format!("unexpected character {c:?}"));
        }
    }
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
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
            Some(Tok::Name(name)) => {
                self.pos += 1;
                if !self.eat("(") {
                    return Ok(Node::Var(name));
                }
                let Some(func) = Func::by_name(&name) else {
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
                        self.expect(",")?;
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
        let text = text.trim();
        if text.len() > MAX_EXPR_LEN {
            return Err(format!("expression longer than {MAX_EXPR_LEN} bytes"));
        }
        if text.is_empty() {
            return Err("empty expression".into());
        }
        let mut p = Parser {
            toks: lex(text).map_err(|e| format!("in {text:?}: {e}"))?,
            pos: 0,
            depth: 0,
        };
        let node = p.cond().map_err(|e| format!("in {text:?}: {e}"))?;
        if let Some(t) = p.toks.get(p.pos) {
            return Err(format!(
                "in {text:?}: unexpected {t:?} after the expression"
            ));
        }
        Ok(Self {
            text: text.to_owned(),
            node,
        })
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
                Node::Num(_) => {}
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

    /// Evaluates with parameter values from `lookup` (`pi` is π unless
    /// `lookup` knows a parameter of that name).
    pub fn eval(&self, lookup: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        eval(&self.node, lookup).map_err(|e| format!("in {:?}: {e}", self.text))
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

fn eval(n: &Node, lookup: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
    Ok(match n {
        Node::Num(v) => *v,
        Node::Var(name) => match lookup(name) {
            Some(v) => v,
            None if name == "pi" => std::f64::consts::PI,
            None => return Err(format!("unknown parameter {name}")),
        },
        Node::Neg(a) => -eval(a, lookup)?,
        Node::Not(a) => 1.0 - truth(eval(a, lookup)?),
        Node::Cond(c, a, b) => {
            if eval(c, lookup)? != 0.0 {
                eval(a, lookup)?
            } else {
                eval(b, lookup)?
            }
        }
        Node::Bin(op, a, b) => {
            let (x, y) = (eval(a, lookup)?, eval(b, lookup)?);
            let v = match op {
                Op::Add => x + y,
                Op::Sub => x - y,
                Op::Mul => x * y,
                Op::Div => {
                    if y == 0.0 {
                        return Err("division by zero".into());
                    }
                    x / y
                }
                Op::Pow => x.powf(y),
                Op::Eq => f64::from(u8::from(x == y)),
                Op::Ne => f64::from(u8::from(x != y)),
                Op::Lt => f64::from(u8::from(x < y)),
                Op::Le => f64::from(u8::from(x <= y)),
                Op::Gt => f64::from(u8::from(x > y)),
                Op::Ge => f64::from(u8::from(x >= y)),
                Op::And => truth(x) * truth(y),
                Op::Or => truth(truth(x) + truth(y)),
            };
            finite(v, "the result")?
        }
        Node::Call(f, args) => {
            let mut v = Vec::with_capacity(args.len());
            for a in args {
                v.push(eval(a, lookup)?);
            }
            let x = v.first().copied().unwrap_or(0.0);
            let y = v.get(1).copied().unwrap_or(0.0);
            let r = match f {
                Func::Abs => x.abs(),
                Func::Sqrt => {
                    if x < 0.0 {
                        return Err(format!("sqrt of a negative number ({x})"));
                    }
                    x.sqrt()
                }
                Func::Exp => x.exp(),
                Func::Ln | Func::Log10 => {
                    if x <= 0.0 {
                        return Err(format!("logarithm of a number that is not positive ({x})"));
                    }
                    if *f == Func::Ln { x.ln() } else { x.log10() }
                }
                Func::Sin => x.sin(),
                Func::Cos => x.cos(),
                Func::Tan => x.tan(),
                Func::Asin => x.asin(),
                Func::Acos => x.acos(),
                Func::Atan => x.atan(),
                Func::Atan2 => x.atan2(y),
                Func::Sinh => x.sinh(),
                Func::Cosh => x.cosh(),
                Func::Tanh => x.tanh(),
                Func::Floor => x.floor(),
                Func::Ceil => x.ceil(),
                Func::Int => x.trunc(),
                Func::Sgn => {
                    if x > 0.0 {
                        1.0
                    } else if x < 0.0 {
                        -1.0
                    } else {
                        0.0
                    }
                }
                Func::Pow => x.powf(y),
                // |x|^y, as ngspice evaluates it in parameters.
                Func::Pwr => x.abs().powf(y),
                Func::Min => x.min(y),
                Func::Max => x.max(y),
            };
            finite(r, "the result")?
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
        assert_eq!(ev("10/4"), 2.5);
        assert_eq!(ev("(1+2)*(3+4)"), 21.0);
        assert_eq!(ev("4.7k"), 4700.0);
        assert_eq!(ev("1meg/1e3"), 1000.0);
        assert_eq!(ev("10uF*2"), 10.0 * 1e-6 * 2.0);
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
