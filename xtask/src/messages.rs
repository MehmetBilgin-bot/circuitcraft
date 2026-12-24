//! `cargo xtask messages`: every error explanation of the core crates has a
//! translation in `crates/i18n/locales/errors.<lang>.txt`.
//!
//! The explanations are plain string literals in the code. This gate reads
//! the sources of the core crates (without their tests), takes the literals
//! that hold prose and writes them as templates: `format!("net {n} has
//! {count} pins")` is `net {1} has {2} pins`. A template without a
//! translation fails the gate, and so does a translation whose English text
//! is no longer in the code. Literals that are no explanation (command
//! descriptions, generated files, sample programs) are left out by their
//! place in the code or by a line in `xtask/not-messages.txt`.

use cc_i18n::Lang;
use cc_i18n::explain::{Origin, Piece, pairs, pieces};
use std::collections::BTreeSet;
use std::path::Path;

/// Crates whose errors reach the user interface.
const CRATES: [&str; 6] = ["math", "spice-core", "mcu-vsm", "pcb-geom", "doc", "engine"];

/// Files whose prose is not shown as an explanation: sample circuits and
/// programs, file writers, disassemblers.
const OTHER_FILES: [&str; 5] = [
    "engine/src/examples.rs",
    "engine/src/pdf.rs",
    "mcu-vsm/src/avr/instr.rs",
    "mcu-vsm/src/cortex_m/instr.rs",
    "pcb-geom/src/font.rs",
];

const NOT_MESSAGES: &str = "xtask/not-messages.txt";

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Mark(char),
    Text(String),
}

/// The tokens of a Rust source with their line numbers, without comments,
/// character constants and lifetimes.
fn tokens(src: &str) -> Vec<(usize, Token)> {
    let mut out = Vec::new();
    let mut line = 1usize;
    let mut rest = src;
    while let Some(c) = rest.chars().next() {
        let used = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |n| n + 2)
        } else if let Some((text, len)) = raw_text(rest) {
            out.push((line, Token::Text(text)));
            len
        } else if c == '"' {
            let (text, len) = quoted(rest);
            out.push((line, Token::Text(text)));
            len
        } else if c == '\'' {
            character(rest)
        } else if c.is_alphanumeric() || c == '_' {
            let len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let word = rest.get(..len).unwrap_or("");
            out.push((line, Token::Word(word.to_owned())));
            len
        } else {
            if !c.is_whitespace() {
                out.push((line, Token::Mark(c)));
            }
            c.len_utf8()
        };
        let (done, next) = rest.split_at(used);
        line += done.matches('\n').count();
        rest = next;
    }
    out
}

/// `r"..."`, `r#"..."#` and their byte forms at the start of `s`.
fn raw_text(s: &str) -> Option<(String, usize)> {
    let from_r = s.strip_prefix('b').unwrap_or(s).strip_prefix('r')?;
    let body = from_r.trim_start_matches('#');
    let hashes = from_r.len() - body.len();
    let body = body.strip_prefix('"')?;
    let end = format!("\"{}", "#".repeat(hashes));
    let len = body.find(&end)?;
    let used = s.len() - body.len() + len + end.len();
    Some((body.get(..len)?.to_owned(), used))
}

/// The text of the literal at the start of `s`, which begins with `"`, and
/// the bytes it takes up.
fn quoted(s: &str) -> (String, usize) {
    let mut out = String::new();
    let mut chars = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return (out, i + 1),
            '\\' => match chars.next().map(|(_, c)| c) {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\n') => while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {},
                Some('u') => {
                    let mut code = String::new();
                    for (_, c) in chars.by_ref() {
                        match c {
                            '{' => {}
                            '}' => break,
                            c => code.push(c),
                        }
                    }
                    out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
                }
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    (out, s.len())
}

/// Length of the character constant or lifetime mark at the start of `s`.
fn character(s: &str) -> usize {
    let mut chars = s.char_indices().skip(1);
    match chars.next() {
        Some((_, '\\')) => {
            chars.next();
            chars
                .find(|(_, c)| *c == '\'')
                .map_or(s.len(), |(i, _)| i + 1)
        }
        Some((_, _)) => match chars.next() {
            Some((i, '\'')) => i + 1,
            _ => 1,
        },
        None => 1,
    }
}

/// Leaves out every item marked `#[cfg(test)]`.
fn without_tests(all: Vec<(usize, Token)>) -> Vec<(usize, Token)> {
    let mark = tokens("#[cfg(test)]");
    let is_mark = |at: usize| {
        all.get(at..at + mark.len())
            .is_some_and(|t| t.iter().zip(&mark).all(|(a, b)| a.1 == b.1))
    };
    let mut keep = Vec::new();
    let mut at = 0;
    while let Some(token) = all.get(at) {
        if !is_mark(at) {
            keep.push(token.clone());
            at += 1;
            continue;
        }
        at += mark.len();
        let mut depth = 0usize;
        while let Some((_, t)) = all.get(at) {
            at += 1;
            match t {
                Token::Mark('{') => depth += 1,
                Token::Mark('}') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                Token::Mark(';') if depth == 0 => break,
                _ => {}
            }
        }
    }
    keep
}

/// A string literal of the code.
#[derive(Debug, Clone, PartialEq)]
struct Literal {
    line: usize,
    /// The literal as a template of an `errors.<lang>.txt` file.
    template: String,
    /// Whether its place in the code can hold an explanation.
    candidate: bool,
}

/// The string literals of a source file outside its tests.
fn literals(src: &str) -> Vec<Literal> {
    let all = without_tests(tokens(src));
    let mut out = Vec::new();
    // The words before each open bracket, and whether a literal came since.
    let mut open: Vec<(String, bool)> = Vec::new();
    for (i, (line, token)) in all.iter().enumerate() {
        match token {
            Token::Mark('(' | '[' | '{') => {
                let mut name = String::new();
                for (_, t) in all.get(i.saturating_sub(2)..i).into_iter().flatten() {
                    match t {
                        Token::Word(w) => name.push_str(w),
                        Token::Mark(c) => name.push(*c),
                        Token::Text(_) => name.push('"'),
                    }
                }
                open.push((name, false));
            }
            Token::Mark(')' | ']' | '}') => {
                open.pop();
            }
            Token::Text(text) => {
                let first = open
                    .last_mut()
                    .is_none_or(|o| !std::mem::replace(&mut o.1, true));
                let names: Vec<&str> = open.iter().map(|o| o.0.as_str()).collect();
                let inner = names.last().copied().unwrap_or("");
                let is_format =
                    |n: &str| ["format!", "write!", "writeln!"].contains(&n) || n == "[error";
                let described = names.iter().rev().take_while(|n| !is_format(n)).any(|n| {
                    n.ends_with("json!") || n.ends_with("_schema") || n.ends_with("CommandSpec")
                });
                out.push(Literal {
                    line: *line,
                    template: template(text, first && is_format(inner)),
                    candidate: !described,
                });
            }
            _ => {}
        }
    }
    out
}

/// A string literal as a template: in a format string, the arguments become
/// numbered values (the same number for the same name).
fn template(text: &str, format: bool) -> String {
    if !format {
        return text.to_owned();
    }
    let mut names: Vec<&str> = Vec::new();
    let mut count = 0usize;
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        if let Some(after) = from.strip_prefix("{{") {
            out.push('{');
            rest = after;
        } else if let Some(after) = from.strip_prefix("}}") {
            out.push('}');
            rest = after;
        } else if let Some((inner, after)) = from.strip_prefix('{').and_then(|f| f.split_once('}'))
        {
            let name = inner.split(':').next().unwrap_or("");
            let n = match names.iter().position(|n| *n == name && !name.is_empty()) {
                Some(n) => n + 1,
                None => {
                    names.push(name);
                    count += 1;
                    count
                }
            };
            out.push_str(&format!("{{{n}}}"));
            rest = after;
        } else {
            rest = from.get(1..).unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

/// Whether a template says something: several words, one of them in lower
/// case, and not a whole program or file.
fn is_prose(template: &str) -> bool {
    if template.matches('\n').count() > 2 {
        return false;
    }
    let fixed: Vec<String> = pieces(template)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => t,
            Piece::Value { .. } => "\u{1}".to_owned(),
        })
        .collect();
    let text = fixed.concat();
    text.split_whitespace().count() > 1
        && text
            .split(|c: char| !c.is_alphabetic() && c != '\u{1}' && c != '.' && c != '_')
            .any(|w| w.len() > 1 && w.chars().all(|c| c.is_ascii_lowercase()))
}

/// Without the marks of plural endings, which the code does not show.
fn unmarked(template: &str) -> String {
    pieces(template)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => t,
            Piece::Value { n, .. } => format!("{{{n}}}"),
        })
        .collect()
}

fn escaped(s: &str) -> String {
    let s = s.replace('\n', "\\n");
    match s.strip_suffix(' ') {
        Some(t) => format!("{t}\\s"),
        None => s,
    }
}

pub fn run(root: &Path) -> crate::Result {
    let mut files = Vec::new();
    for c in CRATES {
        crate::walk(&root.join("crates").join(c).join("src"), &mut files);
    }
    files.sort();
    // Every literal of the code, and those that need a translation with the
    // place where they first stand.
    let mut all = BTreeSet::new();
    let mut wanted: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::new();
    for p in &files {
        let shown = p
            .strip_prefix(root.join("crates"))
            .unwrap_or(p)
            .display()
            .to_string()
            .replace('\\', "/");
        let is_test = shown.ends_with("tests.rs");
        if is_test || !shown.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(p).map_err(|e| format!("{shown}: {e}"))?;
        for l in literals(&text) {
            all.insert(l.template.clone());
            if l.candidate
                && !OTHER_FILES.contains(&shown.as_str())
                && is_prose(&l.template)
                && seen.insert(l.template.clone())
            {
                wanted.push((format!("{shown}:{}", l.line), l.template));
            }
        }
    }
    let mut problems = Vec::new();
    let other = std::fs::read_to_string(root.join(NOT_MESSAGES)).unwrap_or_default();
    let mut other: BTreeSet<String> = other
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with("# "))
        .map(|l| l.replace("\\n", "\n").replace("\\s", " "))
        .collect();
    for t in other.iter().filter(|t| !all.contains(*t)) {
        problems.push(format!(
            "{NOT_MESSAGES}: no longer in the code: {}",
            escaped(t)
        ));
    }
    let mut count = 0;
    for lang in Lang::ALL {
        if lang == Lang::En {
            continue;
        }
        let name = format!("errors.{}.txt", lang.code());
        let (known, bad) = pairs(lang.explanations());
        problems.extend(bad.into_iter().map(|p| format!("{name}: {p}")));
        for p in known.iter().filter(|p| p.origin != Origin::External) {
            if !all.contains(&unmarked(&p.english)) {
                problems.push(format!(
                    "{name} line {}: no longer in the code: {}",
                    p.line,
                    escaped(&p.english)
                ));
            }
        }
        let known: BTreeSet<String> = known.iter().map(|p| unmarked(&p.english)).collect();
        for (at, t) in &wanted {
            if !known.contains(t) && !other.contains(t) {
                problems.push(format!("{name}: missing ({at})\nen: {}", escaped(t)));
            }
        }
        other.retain(|t| known.contains(t));
        problems.extend(
            other
                .iter()
                .map(|t| format!("{NOT_MESSAGES}: translated in {name}: {}", escaped(t))),
        );
        count = known.len();
    }
    if problems.is_empty() {
        println!(
            "messages: {} explanations in the code, {count} templates per language",
            wanted.len()
        );
        Ok(())
    } else {
        Err(format!(
            "{} problem(s) with the translated error explanations:\n{}",
            problems.len(),
            problems.join("\n")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates(src: &str) -> Vec<String> {
        literals(src).into_iter().map(|l| l.template).collect()
    }

    #[test]
    fn literals_become_templates() {
        let src = r##"
            // "a comment"
            fn f<'a>(n: usize, c: char) -> Result<(), String> {
                if c == '"' || c == '\'' { return Err("a quote is not closed".into()); }
                Err(format!("net {n:?} has {} pins, \
                             {n:?} twice; {{x}} {:.3} mm", count("pin", n), 0.5))
            }
            const R: &str = r#"raw "text" {n}"#;
            #[cfg(test)]
            mod tests { const T: &str = "only a test"; }
        "##;
        assert_eq!(
            templates(src),
            [
                "a quote is not closed",
                "net {1} has {2} pins, {1} twice; {x} {3} mm",
                "pin",
                "raw \"text\" {n}"
            ]
        );
    }

    #[test]
    fn descriptions_are_no_explanations() {
        let src = r#"
            json!({ "d": "a schema text", "message": format!("pin {p} is free") });
            CommandSpec { summary: "does a thing" };
            bad("not a value")
        "#;
        let found: Vec<(String, bool)> = literals(src)
            .into_iter()
            .map(|l| (l.template, l.candidate))
            .collect();
        for (text, candidate) in [
            ("a schema text", false),
            ("pin {1} is free", true),
            ("does a thing", false),
            ("not a value", true),
        ] {
            assert!(found.contains(&(text.to_owned(), candidate)), "{text}");
        }
    }

    #[test]
    fn prose_is_told_from_code() {
        for t in ["value too long", "{1} has no pin", "expected `{1}`: more"] {
            assert!(is_prose(t), "{t}");
        }
        for t in [
            "sim.run_op",
            "{1} {2}",
            "R1 C2",
            "word",
            "{1}: {2}",
            "; a program\nloop:\n nop\n rjmp loop\n",
        ] {
            assert!(!is_prose(t), "{t}");
        }
    }
}
