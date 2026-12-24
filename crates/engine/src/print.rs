//! Printed output: the schematic on its drawing sheet (true scale, one
//! grid unit = 2.54 mm) and the parts list, as a PDF ([`crate::pdf`]).
//!
//! Display only like every drawing (AGENTS.md rule 6): the page shows the
//! design; the netlist and checks never read it.

use crate::bom::{self, BomLine};
use crate::layout::{self, HAlign, MM_PER_UNIT, VAlign};
use crate::pdf::{self, Font, Page, Rgb};
use crate::{EngineError, Result, component_symbol};
use cc_doc::{ComponentKind, Document, Schematic};
use cc_i18n::{Catalog, Lang};
use cc_pcb_geom::symbol::SymShape;

type Rgba = [u8; 4];
// Print colours: the light theme's ink, wires and violet net names (D36:
// no brand tones), or black for monochrome printers.
const INK: Rgba = [36, 42, 52, 255];
const WIRE: Rgba = [14, 116, 92, 255];
const NET: Rgba = [118, 48, 168, 255];
const VALUE: Rgba = [84, 92, 104, 255];
const FRAME: Rgba = [70, 74, 80, 255];
const RULE: Rgba = [204, 208, 215, 255];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn rgb([r, g, b, _]: Rgba) -> Rgb {
    [r, g, b]
}

struct Inks {
    ink: Rgb,
    wire: Rgb,
    net: Rgb,
    value: Rgb,
    frame: Rgb,
    rule: Rgb,
}

impl Inks {
    fn new(monochrome: bool) -> Self {
        if monochrome {
            let k = rgb(BLACK);
            Self {
                ink: k,
                wire: k,
                net: k,
                value: k,
                frame: k,
                rule: rgb(RULE),
            }
        } else {
            Self {
                ink: rgb(INK),
                wire: rgb(WIRE),
                net: rgb(NET),
                value: rgb(VALUE),
                frame: rgb(FRAME),
                rule: rgb(RULE),
            }
        }
    }
}

/// Most schematic sheets in one print.
const MAX_SHEET_PAGES: usize = 1000;

/// What to print.
#[derive(Debug, Clone, Copy)]
pub struct PrintOptions {
    /// Language of the captions and part descriptions.
    pub lang: Lang,
    /// Add the parts list after the schematic.
    pub parts_list: bool,
    /// Black only, for monochrome printers.
    pub monochrome: bool,
    /// List sources and controlled sources too.
    pub include_sources: bool,
}

/// A printed document.
pub struct Printed {
    pub pdf: Vec<u8>,
    pub pages: usize,
    pub sheet: layout::SheetSize,
    pub lines: usize,
}

/// Prints `doc`: its schematic, each sheet on a page of its own, then (if
/// asked) its parts list.
pub fn print(doc: &Document, opts: &PrintOptions) -> Result<Printed> {
    let cat = Catalog::new(opts.lang);
    let inks = Inks::new(opts.monochrome);
    let sheet = layout::sheet_for(&doc.schematic);
    // The top sheet, then every sheet it opens, each once, or once for
    // each kind of place where blocks have values of their own.
    let placed = doc.schematic.sheet_pages();
    if placed.len() > MAX_SHEET_PAGES {
        return Err(EngineError::Unsupported(format!(
            "printing more than {MAX_SHEET_PAGES} schematic sheets"
        )));
    }
    let count = placed.len() + 1;
    let page = |title: &str, sch: &Schematic, number| {
        let part = SheetInfo {
            title,
            number,
            count,
        };
        sheet_page(sch, &part, &cat, &inks, &layout::sheet_for(sch))
    };
    let mut pages = vec![page(&doc.title, &doc.schematic, 1)];
    for (k, (name, at)) in placed.iter().enumerate() {
        let title = format!("{} · {name} ({})", doc.title, places(at));
        let at = at.first().map_or("", String::as_str);
        pages.push(page(&title, &doc.schematic.open_place(at)?, k + 2));
    }
    let lines = bom::lines(&*doc.schematic.flat()?, opts.include_sources);
    if opts.parts_list && !lines.is_empty() {
        pages.extend(list_pages(doc, &cat, &inks, &lines, count));
    }
    let pdf = pdf::write(&doc.title, &pages)?;
    Ok(Printed {
        pdf,
        pages: pages.len(),
        sheet: sheet.size,
        lines: lines.len(),
    })
}

/// A part kind's name in the catalog's language.
pub fn describe(cat: &Catalog, kind: ComponentKind) -> String {
    cat.t(&format!("kind.{}", kind.as_str())).to_owned()
}

/// What the title block says about a sheet.
struct SheetInfo<'a> {
    title: &'a str,
    /// 1-based, of `count` schematic sheets.
    number: usize,
    count: usize,
}

/// `SH1, SH2, SH3 +4`: where a sheet is placed.
fn places(paths: &[String]) -> String {
    let shown = paths.get(..3).unwrap_or(paths).join(", ");
    match paths.len().saturating_sub(3) {
        0 => shown,
        more => format!("{shown} +{more}"),
    }
}

fn sheet_page(
    sch: &Schematic,
    info: &SheetInfo<'_>,
    cat: &Catalog,
    inks: &Inks,
    sheet: &layout::Sheet,
) -> Page {
    let (w, h) = sheet.size.mm();
    let mut p = Page::new(w, h);
    let o = sheet.rect.min;
    let mm = |(x, y): (f32, f32)| ((x - o.0) * MM_PER_UNIT, (y - o.1) * MM_PER_UNIT);
    let u = |v: f32| v * MM_PER_UNIT;
    let center = (HAlign::Center, VAlign::Center);

    // Drawing frame, reference zones in the margin (ISO 5457 style).
    let frame = sheet.frame();
    p.stroke_colour(inks.frame);
    p.fill_colour(inks.frame);
    p.line_width(0.5);
    p.rect(mm(frame.min), mm(frame.max));
    p.line_width(0.25);
    let (cols, rows) = sheet.zones();
    let (zw, zh) = (frame.width() / cols as f32, frame.height() / rows as f32);
    let m = layout::FRAME_INSET * 0.5;
    for i in 0..cols {
        let x = frame.min.0 + zw * i as f32;
        if i > 0 {
            p.line(mm((x, sheet.rect.min.1)), mm((x, frame.min.1)));
            p.line(mm((x, frame.max.1)), mm((x, sheet.rect.max.1)));
        }
        let n = (i + 1).to_string();
        for y in [frame.min.1 - m, frame.max.1 + m] {
            p.text(mm((x + zw * 0.5, y)), u(1.4), Font::Sans, center, &n);
        }
    }
    for j in 0..rows {
        let y = frame.min.1 + zh * j as f32;
        if j > 0 {
            p.line(mm((sheet.rect.min.0, y)), mm((frame.min.0, y)));
            p.line(mm((frame.max.0, y)), mm((sheet.rect.max.0, y)));
        }
        if let Some(letter) = layout::zone_letter(j) {
            for x in [frame.min.0 - m, frame.max.0 + m] {
                p.text(
                    mm((x, y + zh * 0.5)),
                    u(1.4),
                    Font::Sans,
                    center,
                    &letter.to_string(),
                );
            }
        }
    }

    // Wires, their names and junction dots.
    p.stroke_colour(inks.wire);
    p.line_width(u(0.11));
    for conn in &sch.connections {
        let (Some(a), Some(b)) = (
            layout::pin_world(sch, &conn.a),
            layout::pin_world(sch, &conn.b),
        ) else {
            continue;
        };
        let path = layout::wire_path(sch, a, b, &conn.corners);
        let pts: Vec<(f32, f32)> = path.iter().copied().map(mm).collect();
        let bus = sch.bus_at(&conn.a).is_some();
        p.line_width(u(if bus { layout::BUS_WIDTH } else { 0.11 }));
        p.polyline(&pts);
        if let Some(name) = &conn.net {
            let longest = path
                .windows(2)
                .filter_map(|s| Some((*s.first()?, *s.get(1)?)))
                .max_by(|x, y| seg_len(*x).total_cmp(&seg_len(*y)));
            if let Some((s0, s1)) = longest {
                let mid = ((s0.0 + s1.0) * 0.5, (s0.1 + s1.1) * 0.5);
                let vertical = (s0.0 - s1.0).abs() < 0.01;
                p.fill_colour(inks.net);
                if vertical {
                    p.text(
                        mm((mid.0 + 0.3, mid.1)),
                        u(layout::LABEL_SIZE),
                        Font::Mono,
                        (HAlign::Left, VAlign::Center),
                        name,
                    );
                } else {
                    p.text(
                        mm((mid.0, mid.1 - 0.25)),
                        u(layout::LABEL_SIZE),
                        Font::Mono,
                        (HAlign::Center, VAlign::Bottom),
                        name,
                    );
                }
            }
        }
    }
    p.fill_colour(inks.wire);
    for at in layout::junctions(sch) {
        p.circle(mm(at), u(0.16), true);
    }

    // Parts: symbol, then reference and value.
    p.line_width(u(0.1));
    for c in sch.components.values() {
        let Some(sym) = component_symbol(sch, c) else {
            continue;
        };
        let bus = c.kind == cc_doc::ComponentKind::Bus;
        // Net names in the net ink; buses and their entries are wires.
        let text = if c.kind.shows_only_name() {
            inks.net
        } else {
            inks.ink
        };
        let line = if bus || c.kind == cc_doc::ComponentKind::BusEntry {
            inks.wire
        } else {
            text
        };
        p.stroke_colour(line);
        p.fill_colour(text);
        let at = |x: f32, y: f32| mm(c.place((x, y)));
        for shape in &sym.shapes {
            match shape {
                SymShape::Polyline(pts) => {
                    let pts: Vec<(f32, f32)> = pts.iter().map(|q| at(q.x, q.y)).collect();
                    p.line_width(u(if bus { layout::BUS_WIDTH } else { 0.1 }));
                    p.polyline(&pts);
                }
                SymShape::Fill(pts) => {
                    let pts: Vec<(f32, f32)> = pts.iter().map(|q| at(q.x, q.y)).collect();
                    p.polygon(&pts);
                }
                SymShape::Circle { center, radius } => {
                    p.circle(at(center.x, center.y), u(*radius), false);
                }
                SymShape::Text { at: t, text, align } => {
                    p.text(
                        at(t.x, t.y),
                        u(layout::LABEL_SIZE * 0.9),
                        Font::Mono,
                        layout::symbol_text_anchor(*align, c.rotation),
                        text,
                    );
                }
            }
        }
        // Power ports, net labels and buses show only their name.
        if c.kind.shows_only_name() {
            continue;
        }
        let anchor = layout::label_anchor(sch, c);
        let gap = layout::LABEL_SIZE * 0.55;
        let left = (HAlign::Left, VAlign::Center);
        p.fill_colour(inks.ink);
        let dy = if c.value.is_some() { gap } else { 0.0 };
        p.text(
            mm((anchor.0, anchor.1 - dy)),
            u(layout::LABEL_SIZE),
            Font::Mono,
            left,
            &c.reference,
        );
        if let Some(v) = c.value.as_deref() {
            p.fill_colour(inks.value);
            p.text(
                mm((anchor.0, anchor.1 + gap)),
                u(layout::LABEL_SIZE),
                Font::Mono,
                left,
                &layout::sheet_value(v),
            );
        }
    }

    // Title block: document title on top, four fields below.
    let tb = sheet.title_block();
    p.fill_colour(rgb(WHITE));
    p.fill_rect(mm(tb.min), mm(tb.max));
    p.stroke_colour(inks.frame);
    p.line_width(0.5);
    p.rect(mm(tb.min), mm(tb.max));
    p.line_width(0.25);
    let split = tb.min.1 + tb.height() * 0.58;
    p.line(mm((tb.min.0, split)), mm((tb.max.0, split)));
    let pad = 0.6;
    p.fill_colour(inks.value);
    p.text(
        mm((tb.min.0 + pad, tb.min.1 + pad)),
        u(1.0),
        Font::Sans,
        (HAlign::Left, VAlign::Top),
        cat.t("sheet.title"),
    );
    p.fill_colour(inks.ink);
    let (title, size) = fit(
        info.title,
        Font::SansBold,
        (u(2.4), u(1.2)),
        u(tb.width() - 2.0 * pad),
    );
    p.text(
        mm((tb.min.0 + pad, split - pad)),
        size,
        Font::SansBold,
        (HAlign::Left, VAlign::Bottom),
        &title,
    );
    let parts = sch
        .components
        .values()
        .filter(|c| !c.kind.is_net_symbol())
        .count();
    let fields = [
        (cat.t("sheet.size"), sheet.size.name().to_owned()),
        (
            cat.t("sheet.sheet"),
            format!("{} / {}", info.number, info.count),
        ),
        (cat.t("sheet.parts"), parts.to_string()),
        (cat.t("sheet.software"), "CircuitCraft".to_owned()),
    ];
    let fw = tb.width() / fields.len() as f32;
    for (k, (caption, value)) in fields.iter().enumerate() {
        let x = tb.min.0 + fw * k as f32;
        if k > 0 {
            p.line(mm((x, split)), mm((x, tb.max.1)));
        }
        p.fill_colour(inks.value);
        p.text(
            mm((x + pad, split + pad)),
            u(1.0),
            Font::Sans,
            (HAlign::Left, VAlign::Top),
            caption,
        );
        p.fill_colour(inks.ink);
        p.text(
            mm((x + pad, tb.max.1 - pad)),
            u(1.6),
            Font::Sans,
            (HAlign::Left, VAlign::Bottom),
            value,
        );
    }
    p
}

/// `s` at the largest size in `(max, min)` that fits `width` mm, cut short
/// with `…` if even the smallest is too wide.
fn fit(s: &str, font: Font, (max, min): (f32, f32), width: f32) -> (String, f32) {
    let w = pdf::text_width(font, 1.0, s);
    if w <= 0.0 {
        return (s.to_owned(), max);
    }
    let size = (width / w).clamp(min, max);
    let mut head: Vec<char> = s.chars().collect();
    let mut text = s.to_owned();
    while pdf::text_width(font, size, &text) > width && head.len() > 1 {
        head.pop();
        let kept: String = head.iter().collect();
        text = format!("{}…", kept.trim_end());
    }
    (text, size)
}

fn seg_len((a, b): ((f32, f32), (f32, f32))) -> f32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs()
}

/// Greedy word wrap to `width` mm; over-long words are cut.
fn wrap(text: &str, width: f32, font: Font, size: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let candidate = if cur.is_empty() {
            word.to_owned()
        } else {
            format!("{cur} {word}")
        };
        if pdf::text_width(font, size, &candidate) <= width {
            cur = candidate;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        // A word wider than the column is cut into pieces.
        for ch in word.chars() {
            cur.push(ch);
            if pdf::text_width(font, size, &cur) > width && cur.chars().count() > 1 {
                let last = cur.pop().unwrap_or(' ');
                lines.push(std::mem::take(&mut cur));
                cur.push(last);
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

// Parts list layout (A4 portrait, millimetres).
const LIST_PAGE: (f32, f32) = (210.0, 297.0);
const MARGIN: f32 = 15.0;
const BODY: f32 = 3.2;
const SMALL: f32 = 2.6;
const LINE: f32 = 4.4;
const ROW_PAD: f32 = 1.6;
const TABLE_TOP: f32 = 34.0;
const TABLE_BOTTOM: f32 = 276.0;
/// Most text lines one cell may take (the CSV has every reference).
const MAX_CELL_LINES: usize = 40;
/// Column left edges: item, quantity, references, value, description.
const COLS: [f32; 6] = [15.0, 25.0, 37.0, 92.0, 127.0, 195.0];

struct Row {
    /// References, value and description (with the parameters below it).
    cells: [Vec<String>; 3],
    params: Vec<String>,
}

impl Row {
    fn height(&self) -> f32 {
        let main = self.cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
        // Description and its parameters share the last column.
        let desc = self.cells.get(2).map_or(0, Vec::len) + self.params.len();
        let n = main.max(desc) as f32;
        n * LINE + 2.0 * ROW_PAD
    }
}

fn col(i: usize) -> (f32, f32) {
    let x0 = COLS.get(i).copied().unwrap_or(MARGIN);
    let x1 = COLS.get(i + 1).copied().unwrap_or(LIST_PAGE.0 - MARGIN);
    (x0 + 1.0, x1 - x0 - 2.0)
}

fn capped(mut lines: Vec<String>) -> Vec<String> {
    if lines.len() > MAX_CELL_LINES {
        let rest = lines.len() - MAX_CELL_LINES + 1;
        lines.truncate(MAX_CELL_LINES - 1);
        lines.push(format!("… (+{rest})"));
    }
    lines
}

fn list_pages(
    doc: &Document,
    cat: &Catalog,
    inks: &Inks,
    lines: &[BomLine],
    sheets: usize,
) -> Vec<Page> {
    let rows: Vec<(usize, usize, Row)> = lines
        .iter()
        .map(|l| {
            let refs = l.references.join(", ");
            let row = Row {
                cells: [
                    capped(wrap(&refs, col(2).1, Font::Sans, BODY)),
                    capped({
                        let mut v = wrap(&l.value, col(3).1, Font::Sans, BODY);
                        if !l.footprint.is_empty() {
                            v.extend(wrap(&l.footprint, col(3).1, Font::Sans, BODY));
                        }
                        v
                    }),
                    capped(wrap(&describe(cat, l.kind), col(4).1, Font::Sans, BODY)),
                ],
                params: capped(wrap(&l.parameters, col(4).1, Font::Sans, SMALL)),
            };
            (l.item, l.quantity(), row)
        })
        .collect();
    // Paginate first so every footer knows the page count.
    let header_h = LINE + 2.0 * ROW_PAD;
    let mut chunks: Vec<Vec<&(usize, usize, Row)>> = vec![Vec::new()];
    let mut y = TABLE_TOP + header_h;
    for r in &rows {
        let h = r.2.height();
        if y + h > TABLE_BOTTOM && chunks.last().is_some_and(|c| !c.is_empty()) {
            chunks.push(Vec::new());
            y = TABLE_TOP + header_h;
        }
        if let Some(c) = chunks.last_mut() {
            c.push(r);
        }
        y += h;
    }
    let total_pages = chunks.len() + sheets;
    let parts: usize = lines.iter().map(BomLine::quantity).sum();
    let headers = [
        cat.t("bom.item"),
        cat.t("bom.quantity"),
        cat.t("bom.references"),
        cat.t("bom.value_footprint"),
        cat.t("bom.description"),
    ];
    let left_top = (HAlign::Left, VAlign::Top);
    let mut pages = Vec::new();
    for (k, chunk) in chunks.iter().enumerate() {
        let mut p = Page::new(LIST_PAGE.0, LIST_PAGE.1);
        p.fill_colour(inks.ink);
        p.text(
            (MARGIN, 14.0),
            6.0,
            Font::SansBold,
            left_top,
            cat.t("bom.title"),
        );
        p.fill_colour(inks.value);
        p.text((MARGIN, 22.5), 4.0, Font::Sans, left_top, &doc.title);
        p.stroke_colour(inks.frame);
        p.line_width(0.35);
        p.line((MARGIN, 30.0), (LIST_PAGE.0 - MARGIN, 30.0));
        // Column captions.
        p.fill_colour(inks.ink);
        for (i, h) in headers.iter().enumerate() {
            let (x, _) = col(i);
            p.text((x, TABLE_TOP + ROW_PAD), BODY, Font::SansBold, left_top, h);
        }
        let mut y = TABLE_TOP + header_h;
        p.line((MARGIN, y), (LIST_PAGE.0 - MARGIN, y));
        p.line_width(0.2);
        p.stroke_colour(inks.rule);
        for (item, qty, row) in chunk {
            let top = y + ROW_PAD;
            p.fill_colour(inks.ink);
            p.text(
                (col(0).0, top),
                BODY,
                Font::Sans,
                left_top,
                &item.to_string(),
            );
            p.text(
                (col(1).0, top),
                BODY,
                Font::Sans,
                left_top,
                &qty.to_string(),
            );
            for (ci, cell) in row.cells.iter().enumerate() {
                let (x, _) = col(ci + 2);
                for (li, line) in cell.iter().enumerate() {
                    p.text(
                        (x, top + LINE * li as f32),
                        BODY,
                        Font::Sans,
                        left_top,
                        line,
                    );
                }
            }
            let desc_lines = row.cells.get(2).map_or(0, Vec::len);
            p.fill_colour(inks.value);
            for (li, line) in row.params.iter().enumerate() {
                p.text(
                    (col(4).0, top + LINE * (desc_lines + li) as f32),
                    SMALL,
                    Font::Sans,
                    left_top,
                    line,
                );
            }
            y += row.height();
            p.line((MARGIN, y), (LIST_PAGE.0 - MARGIN, y));
        }
        if k + 1 == chunks.len() {
            p.fill_colour(inks.ink);
            p.text(
                (MARGIN, y + 3.0),
                BODY,
                Font::SansBold,
                left_top,
                &cat.tf(
                    "bom.total",
                    &[
                        ("lines", &lines.len().to_string()),
                        ("parts", &parts.to_string()),
                    ],
                ),
            );
        }
        // Footer.
        p.fill_colour(inks.value);
        p.text(
            (MARGIN, LIST_PAGE.1 - 12.0),
            3.0,
            Font::Sans,
            (HAlign::Left, VAlign::Bottom),
            &format!("CircuitCraft · {}", doc.title),
        );
        p.text(
            (LIST_PAGE.0 - MARGIN, LIST_PAGE.1 - 12.0),
            3.0,
            Font::Sans,
            (HAlign::Right, VAlign::Bottom),
            &cat.tf(
                "bom.page",
                &[
                    ("page", &(k + 1 + sheets).to_string()),
                    ("pages", &total_pages.to_string()),
                ],
            ),
        );
        pages.push(p);
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_words_and_cuts_only_overlong_ones() {
        let l = wrap("R1, R2, R3, R4, R5, R6", 12.0, Font::Sans, 3.2);
        assert!(l.len() > 1);
        assert_eq!(l.join(" "), "R1, R2, R3, R4, R5, R6");
        for line in &l {
            assert!(pdf::text_width(Font::Sans, 3.2, line) <= 12.0, "{line}");
        }
        let long = wrap("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 10.0, Font::Sans, 3.2);
        assert!(long.len() > 2);
        assert_eq!(long.concat(), "ABCDEFGHIJKLMNOPQRSTUVWXYZ");
        assert!(wrap("", 10.0, Font::Sans, 3.2).is_empty());
        let (t, size) = fit("Kısa", Font::SansBold, (6.0, 3.0), 100.0);
        assert_eq!((t.as_str(), size), ("Kısa", 6.0));
        let long = "Çok uzun bir devre başlığı ".repeat(6);
        let (t, size) = fit(&long, Font::SansBold, (6.0, 3.0), 100.0);
        assert_eq!(size, 3.0);
        assert!(t.ends_with('…') && pdf::text_width(Font::SansBold, 3.0, &t) <= 100.0);
        let many: Vec<String> = (0..100).map(|i| i.to_string()).collect();
        assert_eq!(capped(many).len(), MAX_CELL_LINES);
    }
}
