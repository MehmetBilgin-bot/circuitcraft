//! `.include` and `.lib` cards, expanded as text before a deck is parsed
//! (the classic Berkeley SPICE deck convention; the details below were
//! observed on ngspice run as a black box, see D31):
//!
//! * `.include path` (also `.inc`) inserts a whole file. `.lib path
//!   section` inserts one section of a library file: the lines between
//!   `.lib section` and `.endl`. Section names ignore case; paths keep it
//!   and may be quoted with `"` or `'`.
//! * A relative path is relative to the folder of the file whose card
//!   names it.
//! * A file inserted whole leaves out its sections, and `.end` inside an
//!   inserted file is ignored.
//!
//! This module reads no files. A [`Source`] supplied by the caller does,
//! so the caller decides which files a deck may reach (the engine allows
//! only the folder of the deck it opens).

use crate::error::{Result, SpiceError};
use crate::netlist::MAX_NETLIST_BYTES;

/// Deepest chain of inserted files.
pub const MAX_INCLUDE_DEPTH: usize = 16;
/// Most files read for one deck (a file inserted twice counts twice).
pub const MAX_INCLUDE_READS: usize = 256;

/// Reads the files that `.include` and `.lib` cards name.
pub trait Source {
    /// Reads `path`, as written on a card of the file called `from`
    /// (`None`: the deck itself). Returns the file's name, which errors
    /// show and which is passed back as `from` for the file's own cards,
    /// and its text.
    fn read(
        &mut self,
        from: Option<&str>,
        path: &str,
    ) -> std::result::Result<(String, String), String>;
}

/// A source without files: every `.include` and `.lib` is refused.
pub struct NoFiles;

impl Source for NoFiles {
    fn read(
        &mut self,
        _: Option<&str>,
        path: &str,
    ) -> std::result::Result<(String, String), String> {
        Err(format!(
            "not yet supported: .include/.lib of {path:?} in a netlist that is not opened \
             from a file (open the deck from its folder, or paste the file's text in its place)"
        ))
    }
}

/// A deck with its `.include` and `.lib` cards replaced by the text they
/// name.
#[derive(Debug, Clone, PartialEq)]
pub struct Expanded {
    pub text: String,
    /// For each line of `text`: the deck line it comes from (counted
    /// from 1) and, for an inserted line, its file (index into `files`)
    /// and its line there.
    origins: Vec<(usize, Option<(usize, usize)>)>,
    files: Vec<String>,
}

impl Expanded {
    /// Points a parse error at the deck's line, naming the inserted file
    /// and its line when the card came from one.
    pub fn locate(&self, error: SpiceError) -> SpiceError {
        let SpiceError::Parse { line, message } = error else {
            return error;
        };
        match line.checked_sub(1).and_then(|i| self.origins.get(i)) {
            Some(&(deck, None)) => SpiceError::Parse {
                line: deck,
                message,
            },
            Some(&(deck, Some((file, at)))) => SpiceError::Parse {
                line: deck,
                message: format!(
                    "{} line {at}: {message}",
                    self.files.get(file).map_or("?", String::as_str)
                ),
            },
            None => SpiceError::Parse { line, message },
        }
    }

    /// Names of the files inserted, in the order first read.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    fn push(&mut self, line: &str, deck: usize, from: Option<(usize, usize)>) -> Result<()> {
        if self.text.len() + line.len() + 1 > MAX_NETLIST_BYTES {
            return Err(SpiceError::Limit(format!(
                "netlist with its included files larger than {MAX_NETLIST_BYTES} bytes"
            )));
        }
        self.text.push_str(line);
        self.text.push('\n');
        self.origins.push((deck, from));
        Ok(())
    }
}

/// Expands the `.include` and `.lib` cards of a deck (`title`: its first
/// line is the title, which is not a card) or of a model library.
pub fn expand(text: &str, title: bool, source: &mut dyn Source) -> Result<Expanded> {
    let mut out = Expanded {
        text: String::new(),
        origins: Vec::new(),
        files: Vec::new(),
    };
    let mut lines = text.lines();
    if title && let Some(t) = lines.next() {
        out.push(t, 1, None)?;
    }
    let first = usize::from(title) + 1;
    let mut walk = Walk {
        source,
        out,
        reads: 0,
        stack: Vec::new(),
    };
    walk.insert(None, lines, first, None, 0)?;
    Ok(walk.out)
}

struct Walk<'s> {
    source: &'s mut dyn Source,
    out: Expanded,
    reads: usize,
    /// Files being inserted, with the section asked for.
    stack: Vec<(String, Option<String>)>,
}

/// The card a line starts, as far as this module cares.
enum Card {
    Include(String),
    Lib(String, String),
    Section(String),
    EndSection,
    Control,
    EndControl,
    End,
    Other,
}

impl Walk<'_> {
    /// Inserts the lines of `file`: `None` for the deck, whose line
    /// numbers start at `first`, or a file and the deck line whose card
    /// led to it. Keeps only `section` when given; returns whether that
    /// section was found.
    fn insert<'t>(
        &mut self,
        file: Option<(usize, usize)>,
        lines: impl Iterator<Item = &'t str>,
        first: usize,
        section: Option<&str>,
        depth: usize,
    ) -> Result<bool> {
        let deck_of = |n: usize| file.map_or(n, |(_, d)| d);
        let file = file.map(|(f, _)| f);
        let name = file.and_then(|f| self.out.files.get(f).cloned());
        let at = |n: usize| match &name {
            Some(f) => format!("{f} line {n}: "),
            None => String::new(),
        };
        // Errors on the deck's own lines carry its line; errors inside an
        // inserted file carry the deck line that inserted it.
        let fail = |deck: usize, n: usize, message: String| SpiceError::Parse {
            line: deck,
            message: format!("{}{message}", at(n)),
        };
        let mut open: Option<(String, usize)> = None;
        let mut found = false;
        let mut control = false;
        for (k, line) in lines.enumerate() {
            let n = first + k;
            let deck = deck_of(n);
            let card = classify(line).map_err(|m| fail(deck, n, m))?;
            let keep = match (&open, section) {
                (None, None) => true,
                (Some((s, _)), Some(want)) => s == want,
                _ => false,
            };
            if control {
                if matches!(card, Card::EndControl) {
                    control = false;
                }
                if keep {
                    self.out.push(line, deck, file.map(|f| (f, n)))?;
                }
                continue;
            }
            match card {
                Card::Section(s) => {
                    if let Some((o, _)) = &open {
                        return Err(fail(
                            deck,
                            n,
                            format!(".lib section {s} starts inside section {o} (missing .endl)"),
                        ));
                    }
                    if section == Some(s.as_str()) {
                        found = true;
                    }
                    open = Some((s, n));
                }
                Card::EndSection => {
                    if open.take().is_none() {
                        return Err(fail(deck, n, ".endl without a .lib section".into()));
                    }
                }
                _ if !keep => {}
                Card::Include(path) => self.nested(file, deck, n, &path, None, depth)?,
                Card::Lib(path, s) => self.nested(file, deck, n, &path, Some(s), depth)?,
                Card::End if file.is_some() => {}
                Card::End => {
                    self.out.push(line, deck, None)?;
                    break;
                }
                Card::Control => {
                    control = true;
                    self.out.push(line, deck, file.map(|f| (f, n)))?;
                }
                Card::EndControl | Card::Other => {
                    self.out.push(line, deck, file.map(|f| (f, n)))?;
                }
            }
        }
        if let Some((s, n)) = open {
            return Err(fail(
                deck_of(n),
                n,
                format!(".lib section {s} has no .endl"),
            ));
        }
        Ok(found)
    }

    fn nested(
        &mut self,
        file: Option<usize>,
        deck: usize,
        n: usize,
        path: &str,
        section: Option<String>,
        depth: usize,
    ) -> Result<()> {
        let from = file.and_then(|f| self.out.files.get(f).cloned());
        let at = match &from {
            Some(f) => format!("{f} line {n}: "),
            None => String::new(),
        };
        let fail = |message: String| SpiceError::Parse {
            line: deck,
            message: format!("{at}{message}"),
        };
        if depth >= MAX_INCLUDE_DEPTH {
            return Err(fail(format!(
                "files included more than {MAX_INCLUDE_DEPTH} levels deep"
            )));
        }
        if self.reads >= MAX_INCLUDE_READS {
            return Err(fail(format!(
                "more than {MAX_INCLUDE_READS} included files"
            )));
        }
        self.reads += 1;
        let (key, text) = self.source.read(from.as_deref(), path).map_err(fail)?;
        if self.stack.iter().any(|(k, s)| *k == key && *s == section) {
            return Err(fail(format!("{key} includes itself")));
        }
        let index = match self.out.files.iter().position(|f| *f == key) {
            Some(i) => i,
            None => {
                self.out.files.push(key.clone());
                self.out.files.len() - 1
            }
        };
        self.stack.push((key.clone(), section.clone()));
        let found = self.insert(
            Some((index, deck)),
            text.lines(),
            1,
            section.as_deref(),
            depth + 1,
        );
        self.stack.pop();
        let found = found?;
        if let Some(s) = section
            && !found
        {
            return Err(fail(format!("library {key} has no section {s}")));
        }
        Ok(())
    }
}

/// What card `line` starts. Errors are messages for malformed
/// `.include`/`.lib` cards.
fn classify(line: &str) -> std::result::Result<Card, String> {
    let trimmed = line.trim_start();
    let Some(head) = trimmed.split_whitespace().next() else {
        return Ok(Card::Other);
    };
    let head = head.to_ascii_lowercase();
    let rest = trimmed.get(head.len()..).unwrap_or("");
    Ok(match head.as_str() {
        ".include" | ".inc" => match words(rest)?.as_slice() {
            [path] => Card::Include(path.clone()),
            _ => return Err(format!("{head} needs one file name")),
        },
        ".lib" => match words(rest)?.as_slice() {
            [section] => Card::Section(section.to_ascii_lowercase()),
            [path, section] => Card::Lib(path.clone(), section.to_ascii_lowercase()),
            _ => {
                return Err(
                    ".lib needs a file and a section (or, in a library, a section name)".into(),
                );
            }
        },
        ".endl" => Card::EndSection,
        ".control" => Card::Control,
        ".endc" => Card::EndControl,
        ".end" => Card::End,
        _ => Card::Other,
    })
}

/// The words of a card's arguments: blank-separated, or quoted with `"`
/// or `'` (which may hold blanks); a `;` outside quotes starts a comment.
fn words(text: &str) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == ';' {
            break;
        } else if c == '"' || c == '\'' {
            chars.next();
            let mut word = String::new();
            loop {
                match chars.next() {
                    Some(q) if q == c => break,
                    Some(ch) => word.push(ch),
                    None => return Err(format!("a {c} quote is not closed")),
                }
            }
            if word.is_empty() {
                return Err("an empty file name".into());
            }
            out.push(word);
        } else {
            let mut word = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() || ch == ';' {
                    break;
                }
                word.push(ch);
                chars.next();
            }
            out.push(word);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Files in memory, named by path from the deck's folder.
    struct Mem(BTreeMap<&'static str, &'static str>);

    impl Source for Mem {
        fn read(
            &mut self,
            from: Option<&str>,
            path: &str,
        ) -> std::result::Result<(String, String), String> {
            let dir = from
                .and_then(|f| f.rsplit_once('/'))
                .map_or(String::new(), |(d, _)| format!("{d}/"));
            let key = format!("{dir}{path}");
            self.0
                .get(key.as_str())
                .map(|t| (key.clone(), (*t).to_owned()))
                .ok_or_else(|| format!("{key}: no such file"))
        }
    }

    fn files() -> Mem {
        Mem(BTreeMap::from([
            (
                "sub/inner.inc",
                "R2 b 0 {rv}\n.include deeper/d.inc\n.end\n",
            ),
            ("sub/deeper/d.inc", "R3 b 0 4k\n"),
            (
                "sub/models.lib",
                "* corners\n.lib TT\n.param rv=1k\n.endl TT\n.lib ff\n.param rv=500\n\
                 .lib 'models.lib' extra\n.endl\n.lib extra\n.param cv=1n\n.endl\n",
            ),
            ("loop.inc", ".include loop.inc\n"),
            ("open.lib", ".lib a\nR1 a 0 1\n"),
            ("bad.inc", "R1 a 0 1\nR2 a 0 -1\n"),
        ]))
    }

    fn expanded(deck: &str) -> std::result::Result<String, String> {
        expand(deck, true, &mut files())
            .map(|e| e.text)
            .map_err(|e| e.to_string())
    }

    #[test]
    fn inserts_files_and_sections_relative_to_their_folder() {
        let text = expanded(
            "t\nV1 a 0 1\n.lib \"sub/models.lib\" tt\n.INCLUDE sub/inner.inc ; models\n.op\n.end\nR9 x\n",
        )
        .unwrap();
        assert_eq!(
            text,
            "t\nV1 a 0 1\n.param rv=1k\nR2 b 0 {rv}\nR3 b 0 4k\n.op\n.end\n"
        );
        // A section reaches another section of its own file.
        let text = expanded("t\n.lib sub/models.lib FF\n").unwrap();
        assert_eq!(text, "t\n.param rv=500\n.param cv=1n\n");
        // A library inserted whole leaves its sections out.
        assert_eq!(
            expanded("t\n.inc sub/models.lib\n").unwrap(),
            "t\n* corners\n"
        );
        // .control blocks are left as they are.
        let deck = "t\n.control\n.include nothing\n.endc\n";
        assert_eq!(expanded(deck).unwrap(), deck);
    }

    #[test]
    fn refuses_what_it_cannot_insert() {
        for (deck, part) in [
            (
                "t\n.include missing.inc\n",
                "netlist line 2: missing.inc: no such file",
            ),
            (
                "t\n.include loop.inc\n",
                "loop.inc line 1: loop.inc includes itself",
            ),
            (
                "t\n.lib sub/models.lib ss\n",
                "library sub/models.lib has no section ss",
            ),
            (
                "t\n.lib open.lib a\n",
                "open.lib line 1: .lib section a has no .endl",
            ),
            ("t\n.include\n", ".include needs one file name"),
            ("t\n.include a b\n", ".include needs one file name"),
            ("t\n.include \"a\n", "quote is not closed"),
            ("t\n.lib a b c\n", ".lib needs a file and a section"),
            ("t\n.endl\n", ".endl without a .lib section"),
        ] {
            let err = expanded(deck).unwrap_err();
            assert!(err.contains(part), "{deck:?}: {err}");
        }
        let err = expand("t\n.include x\n", true, &mut NoFiles)
            .unwrap_err()
            .to_string();
        assert!(err.contains("not yet supported"), "{err}");
    }

    #[test]
    fn parse_errors_name_the_file_and_line() {
        let e = expand("t\nV1 a 0 1\n.include bad.inc\n", true, &mut files()).unwrap();
        let located = e.locate(SpiceError::Parse {
            line: 4,
            message: "negative".into(),
        });
        assert_eq!(
            located.to_string(),
            "netlist line 3: bad.inc line 2: negative"
        );
        let located = e.locate(SpiceError::Parse {
            line: 2,
            message: "x".into(),
        });
        assert_eq!(located.to_string(), "netlist line 2: x");
        assert_eq!(e.files(), ["bad.inc"]);
    }

    #[test]
    fn bounds_depth_and_size() {
        struct Deep;
        impl Source for Deep {
            fn read(
                &mut self,
                _: Option<&str>,
                path: &str,
            ) -> std::result::Result<(String, String), String> {
                let n: usize = path.parse().map_err(|_| "bad")?;
                Ok((path.to_owned(), format!(".include {}\n", n + 1)))
            }
        }
        let err = expand("t\n.include 0\n", true, &mut Deep).unwrap_err();
        assert!(err.to_string().contains("levels deep"), "{err}");
        struct Big;
        impl Source for Big {
            fn read(
                &mut self,
                _: Option<&str>,
                path: &str,
            ) -> std::result::Result<(String, String), String> {
                Ok((path.to_owned(), "R1 a 0 1\n".repeat(200_000)))
            }
        }
        let deck = format!("t\n{}", ".include big\n".repeat(10));
        let err = expand(&deck, true, &mut Big).unwrap_err();
        assert!(matches!(err, SpiceError::Limit(_)), "{err}");
    }
}
