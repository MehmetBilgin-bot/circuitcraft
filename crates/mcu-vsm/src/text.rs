//! What the assemblers share: errors with their line, operand splitting,
//! strings and expressions.

pub(crate) type R<T> = Result<T, String>;

/// One error, on a 1-based source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsmError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for AsmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

pub(crate) fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// Splits operands at top-level commas.
pub(crate) fn split_operands(text: &str) -> Vec<&str> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0;
    let mut prev = ' ';
    for (i, c) in text.char_indices() {
        match quote {
            Some(q) if c == q && prev != '\\' => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    out.push(text.get(start..i).unwrap_or("").trim());
                    start = i + 1;
                }
                _ => {}
            },
        }
        prev = c;
    }
    out.push(text.get(start..).unwrap_or("").trim());
    out
}

pub(crate) fn unescape(s: &str) -> R<String> {
    let mut out = String::new();
    let mut c = s.chars();
    while let Some(x) = c.next() {
        if x == '\\' {
            match c.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('0') => out.push('\0'),
                Some(y @ ('\\' | '"' | '\'')) => out.push(y),
                other => return Err(format!("unknown escape \\{}", other.unwrap_or(' '))),
            }
        } else if x.is_ascii() {
            out.push(x);
        } else {
            return Err(format!("`{x}` is not an ASCII character"));
        }
    }
    Ok(out)
}

/// The names an expression may use.
pub(crate) trait Symbols {
    /// `$2A` is a hexadecimal number.
    const DOLLAR_HEX: bool = false;
    /// Names may contain and start with a dot; `.` is the present address.
    const DOT: bool = false;
    fn symbol(&self, name: &str) -> R<i64>;
    /// `name(value)`, when there is such a function.
    fn function(&self, _name: &str, _value: i64) -> Option<i64> {
        None
    }
    /// A reference that starts with a digit (`1f`), and its length.
    fn local(&self, _text: &[u8]) -> Option<(R<i64>, usize)> {
        None
    }
}

/// Deepest nesting of parentheses and signs.
const MAX_DEPTH: usize = 64;

/// The value of an expression.
pub(crate) fn eval<S: Symbols>(text: &str, names: &S) -> R<i64> {
    let mut e = Expr {
        s: text.trim().as_bytes(),
        k: 0,
        names,
        depth: 0,
    };
    let v = e.expr(0)?;
    e.ws();
    if e.k < e.s.len() {
        return Err(format!("cannot read `{}`", text.trim()));
    }
    Ok(v)
}

/// Expression reader (precedence climbing).
struct Expr<'a, S> {
    s: &'a [u8],
    k: usize,
    names: &'a S,
    /// Nesting so far; bounded, since the reader calls itself.
    depth: usize,
}

impl<S: Symbols> Expr<'_, S> {
    fn ws(&mut self) {
        while self.s.get(self.k).is_some_and(|c| c.is_ascii_whitespace()) {
            self.k += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.k).copied()
    }

    fn binary(&mut self) -> Option<(&'static str, u8)> {
        self.ws();
        let two = (self.peek()?, self.s.get(self.k + 1).copied());
        let op = match two {
            (b'<', Some(b'<')) => ("<<", 4),
            (b'>', Some(b'>')) => (">>", 4),
            (b'*', _) => ("*", 6),
            (b'/', _) => ("/", 6),
            (b'%', _) => ("%", 6),
            (b'+', _) => ("+", 5),
            (b'-', _) => ("-", 5),
            (b'&', _) => ("&", 3),
            (b'^', _) => ("^", 2),
            (b'|', _) => ("|", 1),
            _ => return None,
        };
        Some(op)
    }

    fn expr(&mut self, min: u8) -> R<i64> {
        let mut lhs = self.unary()?;
        while let Some((op, prec)) = self.binary() {
            if prec < min {
                break;
            }
            self.k += op.len();
            let rhs = self.expr(prec + 1)?;
            lhs = match op {
                "+" => lhs.wrapping_add(rhs),
                "-" => lhs.wrapping_sub(rhs),
                "*" => lhs.wrapping_mul(rhs),
                "/" | "%" => {
                    if rhs == 0 {
                        return Err("division by zero".into());
                    }
                    if op == "/" {
                        lhs.wrapping_div(rhs)
                    } else {
                        lhs.wrapping_rem(rhs)
                    }
                }
                "<<" | ">>" => {
                    let n = u32::try_from(rhs)
                        .ok()
                        .filter(|n| *n < 63)
                        .ok_or("shift out of range")?;
                    if op == "<<" { lhs << n } else { lhs >> n }
                }
                "&" => lhs & rhs,
                "^" => lhs ^ rhs,
                _ => lhs | rhs,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> R<i64> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the expression is nested too deeply".into());
        }
        let v = self.operand();
        self.depth -= 1;
        v
    }

    fn operand(&mut self) -> R<i64> {
        self.ws();
        match self.peek() {
            Some(b'-') => {
                self.k += 1;
                Ok(self.unary()?.wrapping_neg())
            }
            Some(b'~') => {
                self.k += 1;
                Ok(!self.unary()?)
            }
            Some(b'+') => {
                self.k += 1;
                self.unary()
            }
            Some(b'(') => {
                self.k += 1;
                let v = self.expr(0)?;
                self.ws();
                if self.peek() != Some(b')') {
                    return Err("missing `)`".into());
                }
                self.k += 1;
                Ok(v)
            }
            Some(b'\'') => {
                let rest = self.s.get(self.k + 1..).unwrap_or(&[]);
                let (c, n) = match rest {
                    [b'\\', e, b'\'', ..] => (
                        match e {
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            b'0' => 0,
                            other => *other,
                        },
                        4,
                    ),
                    [c, b'\'', ..] => (*c, 3),
                    _ => return Err("bad character constant".into()),
                };
                self.k += n;
                Ok(i64::from(c))
            }
            Some(b'$') if S::DOLLAR_HEX => {
                self.k += 1;
                self.number(16)
            }
            Some(c) if c.is_ascii_digit() => {
                if let Some((v, n)) = self.names.local(self.s.get(self.k..).unwrap_or(&[])) {
                    self.k += n;
                    return v;
                }
                let rest = self.s.get(self.k..).unwrap_or(&[]);
                match rest {
                    [b'0', b'x' | b'X', ..] => {
                        self.k += 2;
                        self.number(16)
                    }
                    [b'0', b'b' | b'B', d, ..] if *d == b'0' || *d == b'1' => {
                        self.k += 2;
                        self.number(2)
                    }
                    _ => self.number(10),
                }
            }
            Some(c) if c.is_ascii_alphabetic() || c == b'_' || (c == b'.' && S::DOT) => {
                let start = self.k;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || (c == b'.' && S::DOT))
                {
                    self.k += 1;
                }
                let name = std::str::from_utf8(self.s.get(start..self.k).unwrap_or(&[]))
                    .unwrap_or("")
                    .to_owned();
                self.ws();
                if self.peek() == Some(b'(') {
                    self.k += 1;
                    let v = self.expr(0)?;
                    self.ws();
                    if self.peek() != Some(b')') {
                        return Err("missing `)`".into());
                    }
                    self.k += 1;
                    return self
                        .names
                        .function(&name, v)
                        .ok_or_else(|| format!("unknown function `{name}`"));
                }
                self.names.symbol(&name)
            }
            _ => Err(format!(
                "expected a value in `{}`",
                String::from_utf8_lossy(self.s)
            )),
        }
    }

    fn number(&mut self, radix: u32) -> R<i64> {
        let start = self.k;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.k += 1;
        }
        let text = std::str::from_utf8(self.s.get(start..self.k).unwrap_or(&[])).unwrap_or("");
        i64::from_str_radix(text, radix).map_err(|_| format!("`{text}` is not a number"))
    }
}
