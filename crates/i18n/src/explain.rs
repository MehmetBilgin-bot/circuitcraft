//! Translation of error explanations.
//!
//! The crates below the user interface describe errors in English (scripts,
//! the CLI and MCP clients rely on that text), built from message templates
//! such as `more than {MAX} nodes`. [`Explainer`] recognises the template a
//! finished text was made from and writes it in another language, with the
//! same names and numbers. Values that are explanations themselves (`line 3:
//! unknown name ...`) are translated in turn; text nobody knows stays as it is.
//!
//! The templates live in `locales/errors.<lang>.txt` as pairs of lines:
//!
//! ```text
//! en: {1} has no pin {2} (pins: {3})
//! tr: {1} parçasının {2} pini yok (pinler: {3})
//! ```
//!
//! `{1}`, `{2}` … number the values in the order of the English text. `{1s}`
//! is an English plural ending (`s` or nothing), which other languages leave
//! out. `\n` is a line break and `\s` a space at the end of a line.
//!
//! `ext:` instead of `en:` marks a text that does not stand in our code as it
//! is: it comes from a library or the system, or the code puts it together
//! from pieces. `word:` pairs translate a value of a single word (`resistor`),
//! but only where the translation asks for it with `{1w}`: elsewhere the same
//! word may be the name somebody gave a part or a net.
//!
//! `cargo xtask messages` compares the pairs with the code.

use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Longest text that is translated; longer ones are returned unchanged.
pub const MAX_TEXT: usize = 16 * 1024;
/// Explanations inside explanations that are followed.
const MAX_DEPTH: usize = 48;
/// Ways one template may fit one text that are compared.
const MAX_FITS: usize = 12;
/// Texts looked at for one explanation, a bound for hostile input.
const MAX_WORK: usize = 4_000;

/// A part of a message template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Value { n: usize, kind: Kind },
}

/// What stands for a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `{1}`: anything.
    Any,
    /// `{1s}`: an English plural ending.
    Plural,
    /// `{1w}`: possibly one of the `word:` entries.
    Word,
}

/// Where the English text of a pair comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// `en:`, a message of our code.
    Code,
    /// `ext:`, a library, the system or several pieces.
    External,
    /// `word:`, a value of a single word.
    Word,
}

/// Splits a template into fixed text and values.
pub fn pieces(template: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        let (before, from) = rest.split_at(at);
        text.push_str(before);
        if let Some((value, after)) = value_at(from) {
            if !text.is_empty() {
                out.push(Piece::Text(std::mem::take(&mut text)));
            }
            out.push(value);
            rest = after;
        } else {
            text.push('{');
            rest = from.get(1..).unwrap_or("");
        }
    }
    text.push_str(rest);
    if !text.is_empty() {
        out.push(Piece::Text(text));
    }
    out
}

/// The value at the start of `s` (`{3}`, `{3s}`, `{3w}`) and the text after it.
fn value_at(s: &str) -> Option<(Piece, &str)> {
    let (inner, after) = s.strip_prefix('{')?.split_once('}')?;
    let (digits, kind) = if let Some(d) = inner.strip_suffix('s') {
        (d, Kind::Plural)
    } else if let Some(d) = inner.strip_suffix('w') {
        (d, Kind::Word)
    } else {
        (inner, Kind::Any)
    };
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse().ok()?;
    Some((Piece::Value { n, kind }, after))
}

/// An entry of an `errors.<lang>.txt` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    /// Line number of the English text, from 1.
    pub line: usize,
    pub english: String,
    pub translation: String,
    pub origin: Origin,
}

fn unescape(s: &str) -> String {
    s.replace("\\n", "\n").replace("\\s", " ")
}

/// Reads the pairs of an `errors.<lang>.txt` file and lists its problems
/// (a line without its counterpart, a duplicate, other values than the
/// English text has).
pub fn pairs(text: &str) -> (Vec<Pair>, Vec<String>) {
    let mut out: Vec<Pair> = Vec::new();
    let mut problems = Vec::new();
    let mut seen = BTreeMap::new();
    let mut open: Option<(usize, String, Origin)> = None;
    for (i, line) in text.lines().enumerate() {
        let at = i + 1;
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((mark, body)) = line.split_once(": ") else {
            problems.push(format!("line {at}: expected a mark such as `en: `"));
            continue;
        };
        let origin = match mark {
            "en" => Some(Origin::Code),
            "ext" => Some(Origin::External),
            "word" => Some(Origin::Word),
            _ => None,
        };
        if let Some(origin) = origin {
            if let Some((l, ..)) = open.replace((at, unescape(body), origin)) {
                problems.push(format!("line {l}: no translation"));
            }
            continue;
        }
        let Some((line, english, origin)) = open.take() else {
            problems.push(format!("line {at}: a translation without its English text"));
            continue;
        };
        let translation = unescape(body);
        if let Some(first) = seen.insert(english.clone(), line) {
            problems.push(format!("line {line}: already on line {first}"));
        }
        let values = |s: &str| {
            let mut v: Vec<usize> = pieces(s)
                .into_iter()
                .filter_map(|p| match p {
                    Piece::Value { n, kind } if kind != Kind::Plural => Some(n),
                    _ => None,
                })
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        if values(&english) != values(&translation) {
            problems.push(format!("line {line}: other values in the translation"));
        }
        if translation.trim().is_empty() || english.trim().is_empty() {
            problems.push(format!("line {line}: empty text"));
        }
        out.push(Pair {
            line,
            english,
            translation,
            origin,
        });
    }
    if let Some((l, ..)) = open {
        problems.push(format!("line {l}: no translation"));
    }
    (out, problems)
}

#[derive(Debug, Clone)]
struct Template {
    from: Vec<Piece>,
    to: Vec<Piece>,
    /// Letters of the fixed text: how much of a text the template explains.
    weight: usize,
    /// All of the fixed text.
    length: usize,
    /// Only says where or about what the explanation at its end is, as
    /// `line {1}: {2}` does.
    context: bool,
}

/// Writes English error explanations in another language.
#[derive(Debug, Clone, Default)]
pub struct Explainer {
    templates: Vec<Template>,
    /// Templates by the first byte of their fixed text; those that start
    /// with a value are under `None`.
    index: BTreeMap<Option<u8>, Vec<usize>>,
    words: BTreeMap<String, String>,
}

/// The best translation of a text found so far, and the letters explained.
type Best = Option<(String, usize)>;

/// One call of [`Explainer::explain`].
struct Search<'a> {
    text: &'a str,
    /// Results by position in the text.
    known: BTreeMap<(usize, usize), Best>,
    work: usize,
}

impl Explainer {
    /// The templates of an `errors.<lang>.txt` file (malformed lines are
    /// skipped; tests report them).
    pub fn new(source: &str) -> Self {
        let mut out = Self::default();
        for pair in pairs(source).0 {
            if pair.origin == Origin::Word {
                out.words.insert(pair.english, pair.translation);
                continue;
            }
            let from = pieces(&pair.english);
            let first = match from.first() {
                Some(Piece::Text(t)) => t.bytes().next(),
                _ => None,
            };
            let count = |wanted: fn(char) -> bool| {
                from.iter()
                    .map(|p| match p {
                        Piece::Text(t) => t.chars().filter(|c| wanted(*c)).count(),
                        Piece::Value { .. } => 0,
                    })
                    .sum()
            };
            let (weight, length) = (count(char::is_alphabetic), count(|_| true));
            let context = matches!(
                from.as_slice(),
                [.., Piece::Text(t), Piece::Value { .. }] if t.ends_with(": ") || t.ends_with("; ")
            );
            out.index
                .entry(first)
                .or_default()
                .push(out.templates.len());
            out.templates.push(Template {
                from,
                to: pieces(&pair.translation),
                weight,
                length,
                context,
            });
        }
        out
    }

    /// `text` in this explainer's language, as far as it is known.
    pub fn explain(&self, text: &str) -> String {
        if text.len() > MAX_TEXT || self.templates.is_empty() {
            return text.to_owned();
        }
        let mut search = Search {
            text,
            known: BTreeMap::new(),
            work: 0,
        };
        self.best(&mut search, 0, text.len(), 0)
            .map_or_else(|| text.to_owned(), |(s, _)| s)
    }

    fn best(&self, search: &mut Search<'_>, start: usize, end: usize, depth: usize) -> Best {
        let all = search.text;
        let text = all.get(start..end).filter(|t| !t.is_empty())?;
        if let Some(found) = search.known.get(&(start, end)) {
            return found.clone();
        }
        if depth > MAX_DEPTH || search.work >= MAX_WORK {
            return None;
        }
        search.work += 1;
        let mut best: Best = None;
        let mut best_rank = None;
        for key in [text.bytes().next(), None] {
            for i in self.index.get(&key).into_iter().flatten() {
                let Some(t) = self.templates.get(*i) else {
                    continue;
                };
                for values in fits(&t.from, text) {
                    let mut score = t.weight;
                    let mut said: Vec<Option<String>> = Vec::with_capacity(values.len());
                    for v in &values {
                        let inner = v.and_then(|(a, b)| {
                            // The text itself again would never end.
                            (b - a < end - start)
                                .then(|| self.best(search, start + a, start + b, depth + 1))
                                .flatten()
                        });
                        score += inner.as_ref().map_or(0, |(_, s)| *s);
                        said.push(match (inner, v) {
                            (Some((s, _)), _) => Some(s),
                            (None, Some((a, b))) => text.get(*a..*b).map(str::to_owned),
                            (None, None) => None,
                        });
                    }
                    if score == 0 {
                        continue;
                    }
                    // Between equals, a context stays outside, the first
                    // one outermost; then the template that says more.
                    let lead = match t.from.first() {
                        Some(Piece::Value { n, .. }) if t.context => {
                            values.get(*n).copied().flatten().map_or(0, |(_, end)| end)
                        }
                        _ => 0,
                    };
                    let rank = (score, t.context, Reverse(lead), t.weight, t.length);
                    if best_rank.is_none_or(|r| rank > r) {
                        best_rank = Some(rank);
                        best = Some((self.write(&t.to, &said), score));
                    }
                }
            }
        }
        search.known.insert((start, end), best.clone());
        best
    }

    fn write(&self, to: &[Piece], values: &[Option<String>]) -> String {
        let mut out = String::new();
        for p in to {
            match p {
                Piece::Text(t) => out.push_str(t),
                Piece::Value { n, kind } => {
                    if let Some(Some(v)) = values.get(*n) {
                        let word = self.words.get(v).filter(|_| *kind == Kind::Word);
                        out.push_str(word.unwrap_or(v));
                    }
                }
            }
        }
        out
    }
}

/// Where each value of a template lies in a text it fits.
type Fit = Vec<Option<(usize, usize)>>;

/// The ways `from` fits the whole of `text`, at most [`MAX_FITS`].
fn fits(from: &[Piece], text: &str) -> Vec<Fit> {
    // Most templates fail here.
    if let Some(Piece::Text(t)) = from.first()
        && !text.starts_with(t.as_str())
    {
        return Vec::new();
    }
    if let Some(Piece::Text(t)) = from.last()
        && !text.ends_with(t.as_str())
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut steps = 0usize;
    fit(from, text, 0, &mut Vec::new(), &mut out, &mut steps);
    out
}

fn fit(
    from: &[Piece],
    text: &str,
    at: usize,
    so_far: &mut Fit,
    out: &mut Vec<Fit>,
    steps: &mut usize,
) {
    *steps += 1;
    if out.len() >= MAX_FITS || *steps > 400 {
        return;
    }
    let rest = text.get(at..).unwrap_or("");
    let Some((first, later)) = from.split_first() else {
        if rest.is_empty() {
            out.push(so_far.clone());
        }
        return;
    };
    match first {
        Piece::Text(t) => {
            if rest.starts_with(t.as_str()) {
                fit(later, text, at + t.len(), so_far, out, steps);
            }
        }
        Piece::Value { n, kind } => {
            let old = so_far.get(*n).copied().flatten();
            let take = |end: usize, out: &mut Vec<Fit>, steps: &mut usize| {
                let here = text.get(at..end);
                // A value that comes twice is the same both times.
                let same = old.is_none_or(|(a, b)| text.get(a..b) == here);
                if !same || (*kind == Kind::Plural && !matches!(here, Some("" | "s"))) {
                    return;
                }
                let mut values = so_far.clone();
                if values.len() <= *n {
                    values.resize(*n + 1, None);
                }
                if let Some(slot) = values.get_mut(*n) {
                    *slot = Some((at, end));
                }
                fit(later, text, end, &mut values, out, steps);
            };
            match later.first() {
                None => take(text.len(), out, steps),
                Some(Piece::Value { .. }) => take(at, out, steps),
                Some(Piece::Text(next)) => {
                    let mut from_here = 0;
                    while let Some(found) =
                        rest.get(from_here..).and_then(|r| r.find(next.as_str()))
                    {
                        let end = from_here + found;
                        take(at + end, out, steps);
                        if out.len() >= MAX_FITS || *steps > 400 {
                            return;
                        }
                        let step = rest.get(end..).and_then(|r| r.chars().next());
                        from_here = end + step.map_or(1, char::len_utf8);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
