//! Translation catalogs for CircuitCraft user interfaces.
//!
//! Catalogs are plain `key = value` text files in `locales/`, embedded at
//! build time. A [`Catalog`] is an ordinary value owned by the UI (no global
//! state). Lookups never fail: a key missing from the selected language falls
//! back to English, and a key missing everywhere is shown as the key itself.
//! Tests guarantee that every catalog has exactly the English key set with the
//! same placeholders.
//!
//! Error explanations come from the lower layers in English; [`explain`]
//! translates the finished texts.
#![forbid(unsafe_code)]

pub mod explain;

use std::collections::BTreeMap;

/// Supported user-interface languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Lang {
    #[default]
    En,
    Tr,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Tr];

    /// BCP 47 language code.
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Tr => "tr",
        }
    }

    /// Name of the language in that language (for language pickers).
    pub fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Tr => "Türkçe",
        }
    }

    /// Parses `tr`, `tr-TR`, `tr_TR.UTF-8`, `en`, … (case-insensitive).
    pub fn from_code(code: &str) -> Option<Self> {
        let primary = code
            .trim()
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        Self::ALL.into_iter().find(|l| l.code() == primary)
    }

    /// Picks a language from locale-style environment values in priority
    /// order (e.g. `CIRCUITCRAFT_LANG`, `LC_ALL`, `LANG`); English otherwise.
    pub fn detect<'a>(candidates: impl IntoIterator<Item = Option<&'a str>>) -> Self {
        candidates
            .into_iter()
            .flatten()
            .find_map(Self::from_code)
            .unwrap_or_default()
    }

    fn source(self) -> &'static str {
        match self {
            Self::En => include_str!("../locales/en.txt"),
            Self::Tr => include_str!("../locales/tr.txt"),
        }
    }

    /// The translated error explanations ([`explain`]); empty for English,
    /// the language they are written in.
    pub fn explanations(self) -> &'static str {
        match self {
            Self::En => "",
            Self::Tr => include_str!("../locales/errors.tr.txt"),
        }
    }
}

/// Parsed `key = value` entries of a catalog file. Malformed lines are
/// skipped (and reported by [`parse_report`] in tests).
pub fn parse(text: &str) -> BTreeMap<String, String> {
    parse_report(text).0
}

/// Like [`parse`], also returning human-readable problems (duplicate keys,
/// lines without `=`, empty values).
pub fn parse_report(text: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let mut map = BTreeMap::new();
    let mut problems = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            problems.push(format!("line {}: missing '='", i + 1));
            continue;
        };
        let (k, v) = (k.trim(), v.trim().replace("\\n", "\n"));
        if k.is_empty() || v.is_empty() {
            problems.push(format!("line {}: empty key or value", i + 1));
            continue;
        }
        if map.contains_key(k) {
            problems.push(format!("line {}: duplicate key {k}", i + 1));
        } else {
            map.insert(k.to_owned(), v);
        }
    }
    (map, problems)
}

/// Placeholder names (`{name}`) used in a message, sorted and de-duplicated.
pub fn placeholders(msg: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = msg;
    while let Some(start) = rest.find('{') {
        let after = rest.get(start + 1..).unwrap_or("");
        let Some(end) = after.find('}') else { break };
        let name = after.get(..end).unwrap_or("");
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.push(name.to_owned());
        }
        rest = after.get(end + 1..).unwrap_or("");
    }
    out.sort();
    out.dedup();
    out
}

/// A language's messages with English fallback.
#[derive(Debug, Clone)]
pub struct Catalog {
    lang: Lang,
    messages: BTreeMap<String, String>,
    fallback: BTreeMap<String, String>,
    explainer: explain::Explainer,
}

impl Catalog {
    pub fn new(lang: Lang) -> Self {
        Self {
            lang,
            messages: parse(lang.source()),
            fallback: parse(Lang::En.source()),
            explainer: explain::Explainer::new(lang.explanations()),
        }
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Whether `key` exists in the selected language or in English.
    pub fn has(&self, key: &str) -> bool {
        self.messages.contains_key(key) || self.fallback.contains_key(key)
    }

    /// Message for `key` (selected language → English → the key itself).
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.messages
            .get(key)
            .or_else(|| self.fallback.get(key))
            .map_or(key, String::as_str)
    }

    /// Message for `key` with `{name}` placeholders replaced from `args`.
    pub fn tf(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut s = self.t(key).to_owned();
        for (name, value) in args {
            s = s.replace(&format!("{{{name}}}"), value);
        }
        s
    }

    /// An error explanation of the lower layers in this catalog's language.
    /// Names, numbers and texts nobody has translated stay as they are.
    pub fn explain(&self, message: &str) -> String {
        self.explainer.explain(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_are_well_formed_and_complete() {
        let (en, en_problems) = parse_report(Lang::En.source());
        assert!(en_problems.is_empty(), "en: {en_problems:?}");
        for lang in Lang::ALL {
            let (map, problems) = parse_report(lang.source());
            assert!(problems.is_empty(), "{}: {problems:?}", lang.code());
            let missing: Vec<&String> = en.keys().filter(|k| !map.contains_key(*k)).collect();
            let extra: Vec<&String> = map.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{} is missing {missing:?}", lang.code());
            assert!(
                extra.is_empty(),
                "{} has unknown keys {extra:?}",
                lang.code()
            );
            for (k, v) in &map {
                assert_eq!(
                    placeholders(v),
                    placeholders(&en[k]),
                    "{}: placeholders of {k}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn lookup_and_formatting() {
        let tr = Catalog::new(Lang::Tr);
        assert_eq!(tr.t("tab.scope"), "Osiloskop");
        assert_eq!(
            tr.tf("tree.components", &[("count", "4")]),
            "Bileşenler (4)"
        );
        assert_eq!(tr.t("no.such.key"), "no.such.key");
        assert!(!tr.has("no.such.key"));
        assert_eq!(Catalog::new(Lang::En).t("tab.scope"), "Oscilloscope");
    }

    #[test]
    fn language_detection() {
        assert_eq!(Lang::from_code("tr_TR.UTF-8"), Some(Lang::Tr));
        assert_eq!(Lang::from_code("TR"), Some(Lang::Tr));
        assert_eq!(Lang::from_code("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_code("de_DE"), None);
        assert_eq!(
            Lang::detect([None, Some("de_DE"), Some("tr_TR.UTF-8")]),
            Lang::Tr
        );
        assert_eq!(Lang::detect([Some("C"), None]), Lang::En);
        assert_eq!(placeholders("a {x} b {y} {x} {bad name} {"), vec!["x", "y"]);
    }

    #[test]
    fn hostile_catalog_text_is_tolerated() {
        let (map, problems) = parse_report("a = 1\nno equals\n= v\nk =\na = 2\n");
        assert_eq!(map.get("a").map(String::as_str), Some("1"));
        assert_eq!(problems.len(), 4);
    }
}
