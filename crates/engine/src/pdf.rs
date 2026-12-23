//! Minimal PDF writer for printed schematics and parts lists.
//!
//! Implemented from the public PDF specification (ISO 32000-1:2008,
//! "Document management — Portable document format — Part 1: PDF 1.7", as
//! published free of charge by Adobe), using only PDF 1.4 features:
//! uncompressed object structure with a classic cross-reference table,
//! Flate-compressed page content streams, and the standard Type 1 fonts
//! Helvetica, Helvetica-Bold and Courier, which every viewer provides, so no
//! font file is embedded (`cargo xtask assets`).
//!
//! Text uses WinAnsiEncoding (Latin-1 letters such as ç, ö, ü) with a
//! `/Differences` array that maps three of WinAnsi's unused codes to
//! `dotlessi`, `breve` and `dotaccent`. Viewers that stand in for the
//! standard fonts often carry only the Adobe standard Latin glyph set,
//! which has ı but not Ğ ğ İ Ş ş, so those are composed from a base letter
//! and an accent (breve, dot accent, cedilla) centred with the published
//! advance widths of the few glyphs involved. Characters outside this set
//! print as `?`.
//!
//! Output is deterministic: no creation date or random file identifier is
//! written, so the same drawing gives the same bytes.

use crate::layout::{HAlign, VAlign};
use crate::{EngineError, Result};

/// Points per millimetre (1 pt = 1/72 in).
const PT_PER_MM: f32 = 72.0 / 25.4;
/// Pages per document (a parts list of thousands of lines stays far below).
pub const MAX_PAGES: usize = 500;

/// The standard fonts a page can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Font {
    Sans,
    SansBold,
    Mono,
}

impl Font {
    fn resource(self) -> &'static str {
        match self {
            Self::Sans => "/F1",
            Self::SansBold => "/F2",
            Self::Mono => "/F3",
        }
    }
}

/// RGB colour, 0–255 per channel.
pub type Rgb = [u8; 3];

/// One page; coordinates are millimetres from the top-left corner, y down.
pub struct Page {
    width_mm: f32,
    height_mm: f32,
    ops: String,
}

impl Page {
    pub fn new(width_mm: f32, height_mm: f32) -> Self {
        let mut ops = String::new();
        // Millimetres with y pointing down; round caps and joins.
        ops.push_str(&format!(
            "{k} 0 0 {nk} 0 {h} cm\n1 J 1 j\n",
            k = num(PT_PER_MM),
            nk = num(-PT_PER_MM),
            h = num(height_mm * PT_PER_MM)
        ));
        Self {
            width_mm,
            height_mm,
            ops,
        }
    }

    pub fn size_mm(&self) -> (f32, f32) {
        (self.width_mm, self.height_mm)
    }

    pub fn stroke_colour(&mut self, c: Rgb) {
        self.ops.push_str(&format!("{} RG\n", rgb(c)));
    }

    pub fn fill_colour(&mut self, c: Rgb) {
        self.ops.push_str(&format!("{} rg\n", rgb(c)));
    }

    pub fn line_width(&mut self, mm: f32) {
        self.ops.push_str(&format!("{} w\n", num(mm)));
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32)) {
        self.polyline(&[a, b]);
    }

    pub fn polyline(&mut self, pts: &[(f32, f32)]) {
        if self.path(pts) {
            self.ops.push_str("S\n");
        }
    }

    pub fn polygon(&mut self, pts: &[(f32, f32)]) {
        if self.path(pts) {
            self.ops.push_str("h f\n");
        }
    }

    fn path(&mut self, pts: &[(f32, f32)]) -> bool {
        let mut it = pts.iter();
        let Some(first) = it.next() else {
            return false;
        };
        self.ops
            .push_str(&format!("{} {} m\n", num(first.0), num(first.1)));
        for p in it {
            self.ops.push_str(&format!("{} {} l\n", num(p.0), num(p.1)));
        }
        true
    }

    pub fn rect(&mut self, min: (f32, f32), max: (f32, f32)) {
        self.ops.push_str(&format!(
            "{} {} {} {} re S\n",
            num(min.0),
            num(min.1),
            num(max.0 - min.0),
            num(max.1 - min.1)
        ));
    }

    pub fn fill_rect(&mut self, min: (f32, f32), max: (f32, f32)) {
        self.ops.push_str(&format!(
            "{} {} {} {} re f\n",
            num(min.0),
            num(min.1),
            num(max.0 - min.0),
            num(max.1 - min.1)
        ));
    }

    /// Circle outline (`fill` false) or disc.
    pub fn circle(&mut self, c: (f32, f32), r: f32, fill: bool) {
        // Four cubic Bézier quarter arcs.
        let k = 0.552_284_8 * r;
        let (x, y) = c;
        self.ops.push_str(&format!(
            "{} {} m\n{} {} {} {} {} {} c\n{} {} {} {} {} {} c\n{} {} {} {} {} {} c\n{} {} {} {} {} {} c\n{}\n",
            num(x + r), num(y),
            num(x + r), num(y + k), num(x + k), num(y + r), num(x), num(y + r),
            num(x - k), num(y + r), num(x - r), num(y + k), num(x - r), num(y),
            num(x - r), num(y - k), num(x - k), num(y - r), num(x), num(y - r),
            num(x + k), num(y - r), num(x + r), num(y - k), num(x + r), num(y),
            if fill { "f" } else { "S" }
        ));
    }

    /// Text of height `size` mm (the font's em) anchored at `at`, in the
    /// current fill colour.
    pub fn text(
        &mut self,
        at: (f32, f32),
        size: f32,
        font: Font,
        (h, v): (HAlign, VAlign),
        s: &str,
    ) {
        if s.is_empty() || !(size.is_finite() && size > 0.0) {
            return;
        }
        let w = text_width(font, size, s);
        let x = match h {
            HAlign::Left => at.0,
            HAlign::Center => at.0 - w * 0.5,
            HAlign::Right => at.0 - w,
        };
        // Capital height is about 0.72 em, descenders about 0.21 em.
        let y = match v {
            VAlign::Top => at.1 + 0.72 * size,
            VAlign::Center => at.1 + 0.36 * size,
            VAlign::Bottom => at.1 - 0.21 * size,
        };
        // The page matrix flips y; the text matrix flips it back.
        self.ops.push_str(&format!(
            "BT {} {} Tf 1 0 0 -1 {} {} Tm {}ET\n",
            font.resource(),
            num(size),
            num(x),
            num(y),
            show(font, size, s)
        ));
    }
}

const BREVE: u8 = 0x7F;
const DOT_ACCENT: u8 = 0x81;
const CEDILLA: u8 = 0xB8;

/// Letters drawn as base + accent: (base, accent, accent raised to
/// capital height).
fn composed(c: char) -> Option<(u8, u8, bool)> {
    match c {
        'Ğ' => Some((b'G', BREVE, true)),
        'ğ' => Some((b'g', BREVE, false)),
        'İ' => Some((b'I', DOT_ACCENT, true)),
        'Ş' => Some((b'S', CEDILLA, false)),
        'ş' => Some((b's', CEDILLA, false)),
        _ => None,
    }
}

/// Advance width in 1/1000 em of the glyphs [`composed`] uses (Adobe's
/// published metrics for the standard fonts; Courier is 600 throughout).
fn milli_width(font: Font, glyph: u8) -> f32 {
    match (font, glyph) {
        (Font::Mono, _) => 600.0,
        (_, b'G') => 778.0,
        (_, b'I') => 278.0,
        (_, b'S') => 667.0,
        (Font::Sans, b'g') => 556.0,
        (Font::SansBold, b'g') => 611.0,
        (Font::Sans, b's') => 500.0,
        (Font::SansBold, b's') => 556.0,
        _ => 333.0,
    }
}

/// Text-showing operators for `s` (between `Tm` and `ET`).
fn show(font: Font, size: f32, s: &str) -> String {
    let mut out = String::new();
    let mut run: Vec<u8> = Vec::new();
    for c in s.chars() {
        let Some((base, accent, raised)) = composed(c) else {
            run.push(code(c));
            continue;
        };
        // Draw the base, step back to centre the accent over it, then
        // step on to the end of the base (TJ numbers are 1/1000 em, a
        // positive number moves left).
        run.push(base);
        let (wb, wa) = (milli_width(font, base), milli_width(font, accent));
        out.push_str(&format!(
            "[({}) {}] TJ ",
            escape(&run),
            num((wb + wa) * 0.5)
        ));
        run.clear();
        if raised {
            out.push_str(&format!("{} Ts ", num(0.19 * size)));
        }
        out.push_str(&format!(
            "[({}) {}] TJ ",
            escape(&[accent]),
            num(-(wb - wa) * 0.5)
        ));
        if raised {
            out.push_str("0 Ts ");
        }
    }
    if !run.is_empty() {
        out.push_str(&format!("({}) Tj ", escape(&run)));
    }
    out
}

/// Approximate advance width of `s` in mm. Courier is exact (0.6 em);
/// for Helvetica narrow, wide and other characters are told apart, which
/// is enough to centre labels and to wrap table cells with some slack.
pub fn text_width(font: Font, size: f32, s: &str) -> f32 {
    let em: f32 = match font {
        Font::Mono => s.chars().count() as f32 * 0.6,
        Font::Sans | Font::SansBold => {
            s.chars()
                .map(|c| match c {
                    'i' | 'j' | 'l' | 'ı' | 'İ' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|'
                    | '!' => 0.28,
                    ' ' | 'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '/' | '-' => 0.34,
                    'm' | 'w' | 'M' | 'W' | '%' | '@' => 0.86,
                    c if c.is_uppercase() => 0.7,
                    _ => 0.56,
                })
                .sum::<f32>()
                * if font == Font::SansBold { 1.06 } else { 1.0 }
        }
    };
    em * size
}

/// WinAnsi code of `c` (with the `/Differences`), `?` otherwise; see
/// [`composed`] for Ğ ğ İ Ş ş.
fn code(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        'ı' => 0x8F,
        '€' => 0x80,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '−' => b'-',
        'μ' => 0xB5,
        '\u{A0}'..='\u{FF}' => u8::try_from(u32::from(c)).unwrap_or(b'?'),
        _ => b'?',
    }
}

/// `s` in the page fonts' encoding (composed letters as `?`).
pub fn encode(s: &str) -> Vec<u8> {
    s.chars().map(code).collect()
}

/// PDF literal string body (without the parentheses).
fn escape(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(char::from(b));
            }
            b' '..=b'~' => out.push(char::from(b)),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out
}

/// A number with at most three decimals ("12", "0.254", "-3.5").
fn num(v: f32) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

fn rgb(c: Rgb) -> String {
    let [r, g, b] = c.map(|v| num(f32::from(v) / 255.0));
    format!("{r} {g} {b}")
}

/// UTF-16BE text string with a byte order mark, as hex (`<FEFF…>`).
fn text_string(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in s.encode_utf16() {
        out.push_str(&format!("{unit:04X}"));
    }
    out.push('>');
    out
}

/// Writes `pages` as a PDF document titled `title`.
pub fn write(title: &str, pages: &[Page]) -> Result<Vec<u8>> {
    if pages.is_empty() || pages.len() > MAX_PAGES {
        return Err(EngineError::InvalidParams(format!(
            "a PDF needs 1 to {MAX_PAGES} pages, not {}",
            pages.len()
        )));
    }
    // Objects: 1 catalog, 2 page tree, 3 encoding, 4–6 fonts, 7 info, then
    // a page and its content stream for every page.
    let first_page = 8;
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", first_page + 2 * i))
        .collect();
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        )
        .into_bytes(),
    );
    objects.push(
        b"<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [127 /breve 129 /dotaccent 143 /dotlessi] >>"
            .to_vec(),
    );
    for name in ["Helvetica", "Helvetica-Bold", "Courier"] {
        objects.push(
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding 3 0 R >>")
                .into_bytes(),
        );
    }
    objects.push(
        format!(
            "<< /Title {} /Producer (CircuitCraft) /Creator (CircuitCraft) >>",
            text_string(title)
        )
        .into_bytes(),
    );
    for (i, page) in pages.iter().enumerate() {
        let contents = first_page + 2 * i + 1;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 4 0 R /F2 5 0 R /F3 6 0 R >> >> /Contents {contents} 0 R >>",
                num(page.width_mm * PT_PER_MM),
                num(page.height_mm * PT_PER_MM)
            )
            .into_bytes(),
        );
        let data = miniz_oxide::deflate::compress_to_vec_zlib(page.ops.as_bytes(), 6);
        let mut stream = format!(
            "<< /Length {} /Filter /FlateDecode >>\nstream\n",
            data.len()
        )
        .into_bytes();
        stream.extend_from_slice(&data);
        stream.extend_from_slice(b"\nendstream");
        objects.push(stream);
    }
    // Header with a comment of high bytes, so transfers treat it as binary.
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 7 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inflate(data: &[u8]) -> String {
        String::from_utf8(miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap()).unwrap()
    }

    #[test]
    fn numbers_and_strings_are_written_safely() {
        assert_eq!(num(12.0), "12");
        assert_eq!(num(0.254), "0.254");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(f32::NAN), "0");
        assert_eq!(num(-3.5), "-3.5");
        assert_eq!(escape(&encode("a(b)\\c")), "a\\(b\\)\\\\c");
        // ı uses a /Differences code, Latin-1 letters their own; Ğ ğ İ
        // Ş ş are composed from a letter and an accent.
        assert_eq!(
            encode("ıÇçÖöÜü"),
            vec![0x8F, 0xC7, 0xE7, 0xD6, 0xF6, 0xDC, 0xFC]
        );
        assert_eq!(
            show(Font::Sans, 4.0, "aş"),
            "[(as) 416.5] TJ [(\\270) -83.5] TJ "
        );
        assert_eq!(
            show(Font::Mono, 2.0, "Ği"),
            "[(G) 600] TJ 0.38 Ts [(\\177) 0] TJ 0 Ts (i) Tj "
        );
        assert_eq!(encode("Ω✓"), b"??".to_vec());
        assert_eq!(text_string("Aş"), "<FEFF0041015F>");
        assert!((text_width(Font::Mono, 2.0, "abcd") - 4.8).abs() < 1e-6);
        assert!(text_width(Font::Sans, 2.0, "WWW") > text_width(Font::Sans, 2.0, "iii"));
    }

    #[test]
    fn documents_have_a_valid_cross_reference_table_and_are_deterministic() {
        let mut p = Page::new(210.0, 297.0);
        p.line_width(0.25);
        p.stroke_colour([0, 0, 0]);
        p.line((10.0, 10.0), (100.0, 10.0));
        p.circle((50.0, 50.0), 5.0, true);
        p.text(
            (20.0, 20.0),
            4.0,
            Font::Sans,
            (HAlign::Left, VAlign::Center),
            "Devre (ğ)",
        );
        let a = write("Bölücü", &[p]).unwrap();
        let mut q = Page::new(210.0, 297.0);
        q.line_width(0.25);
        q.stroke_colour([0, 0, 0]);
        q.line((10.0, 10.0), (100.0, 10.0));
        q.circle((50.0, 50.0), 5.0, true);
        q.text(
            (20.0, 20.0),
            4.0,
            Font::Sans,
            (HAlign::Left, VAlign::Center),
            "Devre (ğ)",
        );
        assert_eq!(write("Bölücü", &[q]).unwrap(), a);
        assert!(a.starts_with(b"%PDF-1.4\n"));
        assert!(a.ends_with(b"%%EOF\n"));
        // Every xref entry points at its "n 0 obj" line.
        let text = String::from_utf8_lossy(&a).into_owned();
        let xref_at: usize = text
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(a[xref_at..].starts_with(b"xref\n0 10\n"));
        let table = String::from_utf8_lossy(&a[xref_at..]).into_owned();
        for (i, line) in table.lines().skip(3).take(9).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            let head = format!("{} 0 obj", i + 1);
            assert!(a[off..].starts_with(head.as_bytes()), "object {}", i + 1);
        }
        // The page content inflates back to the drawing operators.
        let find = |needle: &[u8]| a.windows(needle.len()).position(|w| w == needle).unwrap();
        let start = find(b"stream\n") + b"stream\n".len();
        let end = find(b"\nendstream");
        let ops = inflate(&a[start..end]);
        assert!(ops.contains("10 10 m\n100 10 l\nS"));
        assert!(
            ops.contains("[(Devre \\(g) 444.5] TJ [(\\177) -111.5] TJ (\\)) Tj"),
            "{ops}"
        );
        assert!(text.contains("/Title <FEFF0042"));
        assert!(write("x", &[]).is_err());
    }
}
