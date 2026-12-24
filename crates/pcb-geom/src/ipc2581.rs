//! IPC-2581 revision C output: the whole board in one XML file.
//!
//! One file carries what a Gerber package spreads over many and what it
//! cannot say at all: the stackup, the pads and holes as padstacks, the
//! copper with its nets, the packages, where every part goes, the netlist
//! and the bill of materials.
//!
//! Written from the IPC-2581 revision C XML schema (`IPC-2581C.xsd`,
//! namespace `http://webstds.ipc.org/2581`), which the IPC publishes for
//! implementers. The placement transform (section 3.3 of the standard:
//! turn, then mirror, then move) was checked against the consortium's
//! public revision C test cases.
//!
//! * Lengths are millimetres with six decimals at most, so every board
//!   coordinate (a whole number of nanometres) is written exactly.
//! * The geometry is the same as in the Gerber files ([`crate::export`]):
//!   both writers read the same board functions.
//! * Output is deterministic: the caller gives the date.

use crate::board::{Board, CopperPour, PlacedPad, Placement, Trace, Via};
use crate::export::{Aperture, MASK_MARGIN, check_board, pad_aperture, pads_on, reference_strokes};
use crate::footprint::{Footprint, SILK_WIDTH, Silk};
use crate::stackup::Layer;
use crate::{GeomError, Result};
use cc_math::geom::{Point, Rect};
use cc_math::units::Nm;
use std::collections::{BTreeMap, BTreeSet};

/// The schema's namespace.
pub const NAMESPACE: &str = "http://webstds.ipc.org/2581";
/// Date written when the caller gives none, as in the fabrication ZIP.
pub const NO_DATE: &str = "1980-01-01T00:00:00Z";

/// One kind of part to order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BomLine {
    /// The design's own name for the part; unique in the list.
    pub part: String,
    pub description: String,
    pub value: String,
    pub parameters: String,
    pub references: Vec<String>,
}

/// What the file says beside the board.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub title: String,
    pub revision: String,
    /// `YYYY-MM-DDThh:mm:ss`, with `Z` for UTC.
    pub date: String,
    /// Parts on the board that no line names get a line of their own.
    pub bom: Vec<BomLine>,
}

/// The file and what is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ipc2581 {
    pub xml: String,
    pub layers: Vec<String>,
    pub components: usize,
    pub packages: usize,
    pub nets: usize,
    pub holes: usize,
    pub bom_lines: usize,
}

const TOP: &str = "TOP";
const BOTTOM: &str = "BOTTOM";
const DRILL: &str = "DRILL_TOP_BOTTOM";
const FILLED: &str = "FILLED";

/// Names of the layers a side has: copper, mask, paste, silkscreen.
struct Side {
    layer: Layer,
    copper: &'static str,
    mask: &'static str,
    paste: &'static str,
    silk: &'static str,
}

const SIDES: [Side; 2] = [
    Side {
        layer: Layer::TopCopper,
        copper: TOP,
        mask: "TOP_SOLDERMASK",
        paste: "TOP_PASTE",
        silk: "TOP_SILKSCREEN",
    },
    Side {
        layer: Layer::BottomCopper,
        copper: BOTTOM,
        mask: "BOTTOM_SOLDERMASK",
        paste: "BOTTOM_PASTE",
        silk: "BOTTOM_SILKSCREEN",
    },
];

/// Exact millimetres of a length in nanometres.
fn mm(v: i64) -> String {
    let (whole, frac) = (v.unsigned_abs() / 1_000_000, v.unsigned_abs() % 1_000_000);
    let sign = if v < 0 { "-" } else { "" };
    if frac == 0 {
        return format!("{sign}{whole}");
    }
    let digits = format!("{frac:06}");
    format!("{sign}{whole}.{}", digits.trim_end_matches('0'))
}

/// Whether XML 1.0 allows the character in a document.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

type Attr<'a> = (&'a str, &'a str);

/// An indented XML document being written.
#[derive(Default)]
struct Xml {
    out: String,
    open: Vec<&'static str>,
}

impl Xml {
    fn start(&mut self, tag: &str, attrs: &[Attr]) {
        for _ in 0..self.open.len() {
            self.out.push(' ');
        }
        self.out.push('<');
        self.out.push_str(tag);
        for (name, value) in attrs {
            self.out.push(' ');
            self.out.push_str(name);
            self.out.push_str("=\"");
            for c in value.chars() {
                match c {
                    '&' => self.out.push_str("&amp;"),
                    '<' => self.out.push_str("&lt;"),
                    '>' => self.out.push_str("&gt;"),
                    '"' => self.out.push_str("&quot;"),
                    '\t' => self.out.push_str("&#9;"),
                    '\n' => self.out.push_str("&#10;"),
                    '\r' => self.out.push_str("&#13;"),
                    c if xml_char(c) => self.out.push(c),
                    _ => self.out.push('_'),
                }
            }
            self.out.push('"');
        }
    }

    /// An element without content.
    fn leaf(&mut self, tag: &str, attrs: &[Attr]) {
        self.start(tag, attrs);
        self.out.push_str("/>\n");
    }

    /// An element whose content `body` writes.
    fn node(&mut self, tag: &'static str, attrs: &[Attr], body: impl FnOnce(&mut Self)) {
        self.start(tag, attrs);
        self.out.push_str(">\n");
        self.open.push(tag);
        body(self);
        self.open.pop();
        for _ in 0..self.open.len() {
            self.out.push(' ');
        }
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push_str(">\n");
    }

    fn at(&mut self, tag: &str, p: Point) {
        self.leaf(tag, &[("x", &mm(p.x.0)), ("y", &mm(p.y.0))]);
    }

    fn line_ref(&mut self, width: i64) {
        self.leaf("LineDescRef", &[("id", &line_id(width))]);
    }

    /// A closed contour: the last step returns to the first point.
    fn contour(&mut self, tag: &'static str, pts: &[Point]) {
        self.node(tag, &[], |x| {
            if let Some(first) = pts.first() {
                x.at("PolyBegin", *first);
                for p in pts.iter().skip(1) {
                    x.at("PolyStepSegment", *p);
                }
                x.at("PolyStepSegment", *first);
            }
        });
    }

    /// Joined straight lines with round ends.
    fn polyline(&mut self, width: i64, pts: &[Point]) {
        let Some(first) = pts.first() else {
            return;
        };
        self.node("Polyline", &[], |x| {
            x.at("PolyBegin", *first);
            // A single point is a dot: a line that ends where it starts.
            let rest = if pts.len() == 1 { 0 } else { 1 };
            for p in pts.iter().skip(rest) {
                x.at("PolyStepSegment", *p);
            }
            x.line_ref(width);
        });
    }

    /// A circle drawn as two half turns, which no reader can take for an
    /// arc of length zero.
    fn ring(&mut self, width: i64, c: Point, r: i64) {
        let right = Point::new(Nm(c.x.0.saturating_add(r)), c.y);
        let left = Point::new(Nm(c.x.0.saturating_sub(r)), c.y);
        self.node("Polyline", &[], |x| {
            x.at("PolyBegin", right);
            for p in [left, right] {
                x.leaf(
                    "PolyStepCurve",
                    &[
                        ("x", &mm(p.x.0)),
                        ("y", &mm(p.y.0)),
                        ("centerX", &mm(c.x.0)),
                        ("centerY", &mm(c.y.0)),
                        ("clockwise", "false"),
                    ],
                );
            }
            x.line_ref(width);
        });
    }

    fn silk(&mut self, s: &Silk) {
        match *s {
            Silk::Line { a, b } => self.polyline(SILK_WIDTH.0, &[a, b]),
            Silk::Circle { c, r } => self.ring(SILK_WIDTH.0, c, r.0),
        }
    }
}

fn line_id(width: i64) -> String {
    format!("ROUND_{}", mm(width))
}

fn shape_id(a: Aperture) -> String {
    match a {
        Aperture::Circle(d) => format!("CIRCLE_{}", mm(d)),
        Aperture::Rect(w, h) => format!("RECT_{}X{}", mm(w), mm(h)),
        Aperture::Oval(w, h) => format!("OVAL_{}X{}", mm(w), mm(h)),
    }
}

/// `s` as the schema's `qualifiedNameType`: not empty and without a colon,
/// which would split off a prefix.
fn qualified(s: &str) -> String {
    let name: String = s
        .trim()
        .chars()
        .map(|c| match c {
            ':' => '_',
            c if c.is_control() || !xml_char(c) => '_',
            c => c,
        })
        .collect();
    if name.is_empty() {
        "_".to_owned()
    } else {
        name
    }
}

/// Unique qualified names.
#[derive(Default)]
struct Names {
    of: BTreeMap<String, String>,
    used: BTreeSet<String>,
    next: BTreeMap<String, usize>,
}

impl Names {
    /// The name for `key`, made from `wanted` the first time.
    fn name(&mut self, key: &str, wanted: &str) -> String {
        if let Some(n) = self.of.get(key) {
            return n.clone();
        }
        let base = qualified(wanted);
        let mut name = base.clone();
        while !self.used.insert(name.clone()) {
            let n = self.next.entry(base.clone()).or_insert(1);
            *n += 1;
            name = format!("{base}_{n}");
        }
        self.of.insert(key.to_owned(), name.clone());
        name
    }

    fn get(&self, key: &str) -> &str {
        self.of.get(key).map_or("_", String::as_str)
    }
}

/// A pad with its hole: what the file calls a padstack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Padstack {
    shape: Aperture,
    drill: Option<i64>,
    /// Copper layer of a surface-mount pad.
    side: Option<Layer>,
    via: bool,
}

impl Padstack {
    fn of_pad(p: &PlacedPad) -> Self {
        Self {
            shape: pad_aperture(&p.shape, 0),
            drill: p.drill.map(|d| d.0),
            side: p.layer,
            via: false,
        }
    }

    fn of_via(v: &Via) -> Self {
        Self {
            shape: Aperture::Circle(v.diameter.0),
            drill: Some(v.drill.0),
            side: None,
            via: true,
        }
    }

    fn name(&self) -> String {
        let shape = shape_id(self.shape);
        match (self.drill, self.via, self.side) {
            (Some(d), true, _) => format!("VIA_{shape}_HOLE_{}", mm(d)),
            (Some(d), false, _) => format!("THT_{shape}_HOLE_{}", mm(d)),
            (None, _, Some(Layer::BottomCopper)) => format!("SMD_BOTTOM_{shape}"),
            _ => format!("SMD_TOP_{shape}"),
        }
    }

    fn on(&self, side: &Side) -> bool {
        self.side.is_none_or(|l| l == side.layer)
    }
}

/// The shape of a mask opening over a pad.
fn opening(shape: Aperture) -> Aperture {
    let g = 2 * MASK_MARGIN.0;
    match shape {
        Aperture::Circle(d) => Aperture::Circle(d + g),
        Aperture::Rect(w, h) => Aperture::Rect(w + g, h + g),
        Aperture::Oval(w, h) => Aperture::Oval(w + g, h + g),
    }
}

/// The schema's package type for one of the library's footprint names.
fn package_type(name: &str) -> &'static str {
    let family = name.split('-').next().unwrap_or_default();
    match family {
        "CHIP" => "CHIP",
        "AXIAL" | "DO" => "AXIAL_LEADED",
        "RADIAL" | "CERAMIC" | "LED" => "RADIAL_LEADED",
        "SOD" if name == "SOD-123" => "SOD123",
        "SOT" if name == "SOT-23" => "SOT23",
        "TO" => "TO_TYPE",
        "DIP" => "PLASTIC_DIP",
        "SOIC" => "SOIC",
        "HEADER" | "TERMINAL" => "CONNECTOR_TH",
        "TACT" => "SWITCH_TH",
        "RELAY" => "RELAY_TH",
        _ => "OTHER",
    }
}

/// Where pad 1 lies among the pads, in the schema's words.
fn pin_one(f: &Footprint) -> &'static str {
    let Some(first) = f.pads.iter().find(|p| p.name == "1") else {
        return "OTHER";
    };
    let span = |v: &dyn Fn(&Point) -> i64| {
        let all = || f.pads.iter().map(|p| v(&p.at));
        let (min, max) = (all().min().unwrap_or(0), all().max().unwrap_or(0));
        // Twice the distance from the middle, so it stays whole.
        (2 * v(&first.at)).cmp(&(min + max))
    };
    use std::cmp::Ordering::{Equal, Greater, Less};
    match (span(&|p| p.x.0), span(&|p| p.y.0)) {
        (Less, Less) => "LOWER_LEFT",
        (Less, Equal) => "LEFT_CENTER",
        (Less, Greater) => "UPPER_LEFT",
        (Equal, Less) => "LOWER_CENTER",
        (Equal, Equal) => "CENTER",
        (Equal, Greater) => "UPPER_CENTER",
        (Greater, Less) => "LOWER_RIGHT",
        (Greater, Equal) => "RIGHT_CENTER",
        (Greater, Greater) => "UPPER_RIGHT",
    }
}

/// `YYYY-MM-DDThh:mm:ss`, optionally with `Z`, and a real day.
fn check_date(s: &str) -> Result<()> {
    let bad = || {
        GeomError::Invalid(format!(
            "date {s:?} must look like 2026-05-17T09:30:00Z (a real day, UTC)"
        ))
    };
    let plain = s.strip_suffix('Z').unwrap_or(s);
    let shape_ok = plain.len() == 19
        && plain.bytes().zip(*b"0000-00-00T00:00:00").all(|(c, want)| {
            if want == b'0' {
                c.is_ascii_digit()
            } else {
                c == want
            }
        });
    if !shape_ok {
        return Err(bad());
    }
    let n: Vec<u32> = plain
        .split(['-', 'T', ':'])
        .filter_map(|t| t.parse().ok())
        .collect();
    let [year, month, day, h, m, sec] = n.as_slice() else {
        return Err(bad());
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return Err(bad()),
    };
    if *year == 0 || !(1..=days).contains(day) || *h > 23 || *m > 59 || *sec > 59 {
        return Err(bad());
    }
    Ok(())
}

type ByNet<'a, T> = BTreeMap<Option<&'a str>, Vec<T>>;

/// Everything the writer needs, gathered and named before writing.
struct Writer<'a> {
    board: &'a Board,
    job: &'a Job,
    step: String,
    pads: Vec<PlacedPad>,
    refs: Names,
    nets: Names,
    parts: Names,
    /// Distinct footprints with their package names.
    packages: Vec<(String, &'a Footprint)>,
    /// Package of each placement.
    package_of: Vec<usize>,
    padstacks: BTreeSet<Padstack>,
    bom: Vec<BomLine>,
    /// Line of the list each reference is on.
    part_of: BTreeMap<String, usize>,
    /// Material specifications: (material, copper), with their names.
    specs: Names,
    dielectrics: usize,
}

impl<'a> Writer<'a> {
    fn new(board: &'a Board, job: &'a Job) -> Result<Self> {
        let pads = board.pads();
        let mut refs = Names::default();
        let mut seen = BTreeSet::new();
        for p in &board.placements {
            if !seen.insert(p.reference.as_str()) {
                return Err(GeomError::Invalid(format!(
                    "two parts on the board are called {}",
                    p.reference
                )));
            }
            refs.name(&p.reference, &p.reference);
        }
        // Only nets a pad is on: the file's netlist has no others.
        let mut nets = Names::default();
        for net in pads.iter().filter_map(|p| p.net.as_deref()) {
            nets.name(net, if net == "0" { "GND" } else { net });
        }

        let mut package_names = Names::default();
        let mut packages: Vec<(String, &Footprint)> = Vec::new();
        let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let mut package_of = Vec::with_capacity(board.placements.len());
        for p in &board.placements {
            let same = by_name.entry(p.footprint.name.as_str()).or_default();
            let known = same
                .iter()
                .copied()
                .find(|k| packages.get(*k).is_some_and(|(_, f)| **f == p.footprint));
            let k = known.unwrap_or(packages.len());
            if known.is_none() {
                let name = &p.footprint.name;
                packages.push((package_names.name(&format!("{k}"), name), &p.footprint));
                same.push(k);
            }
            package_of.push(k);
        }

        let padstacks = pads
            .iter()
            .map(Padstack::of_pad)
            .chain(board.vias.iter().map(Padstack::of_via))
            .collect();

        let mut specs = Names::default();
        let mut dielectrics = 0;
        for l in &board.stackup.layers {
            let copper = l.layer.is_some_and(Layer::is_copper);
            let kind = if copper { "CONDUCTOR" } else { "MATERIAL" };
            specs.name(
                &format!("{copper} {}", l.material),
                &format!("{kind}_{}", l.material),
            );
            dielectrics += usize::from(l.layer.is_none());
        }

        let mut parts = Names::default();
        let (bom, part_of) = bill(board, &job.bom, &mut parts);
        Ok(Self {
            board,
            job,
            step: qualified(&job.title),
            pads,
            refs,
            nets,
            parts,
            packages,
            package_of,
            padstacks,
            bom,
            part_of,
            specs,
            dielectrics,
        })
    }

    /// Every layer: name, function, side.
    fn layers(&self) -> Vec<(String, &'static str, &'static str)> {
        let mut out = Vec::new();
        let [top, bottom] = &SIDES;
        for (name, function) in [
            (top.silk, "SILKSCREEN"),
            (top.paste, "SOLDERPASTE"),
            (top.mask, "SOLDERMASK"),
            (top.copper, "CONDUCTOR"),
        ] {
            out.push((name.to_owned(), function, "TOP"));
        }
        for k in 1..=self.dielectrics {
            out.push((dielectric(k), "DIELCORE", "INTERNAL"));
        }
        for (name, function) in [
            (bottom.copper, "CONDUCTOR"),
            (bottom.mask, "SOLDERMASK"),
            (bottom.paste, "SOLDERPASTE"),
            (bottom.silk, "SILKSCREEN"),
        ] {
            out.push((name.to_owned(), function, "BOTTOM"));
        }
        out.push((DRILL.to_owned(), "DRILL", "ALL"));
        out
    }

    fn content(&self, x: &mut Xml) {
        let mut widths: BTreeSet<i64> = BTreeSet::from([SILK_WIDTH.0]);
        widths.extend(self.board.traces.iter().map(|t| t.width.0));
        let mut shapes: BTreeSet<Aperture> = BTreeSet::new();
        for s in &self.padstacks {
            shapes.insert(s.shape);
            if !s.via {
                shapes.insert(opening(s.shape));
            }
        }
        for (_, f) in &self.packages {
            shapes.extend(f.pads.iter().map(|p| pad_aperture(&p.shape, 0)));
        }
        x.node("Content", &[("roleRef", "OWNER")], |x| {
            x.leaf(
                "FunctionMode",
                &[
                    ("mode", "USERDEF"),
                    (
                        "comment",
                        "fabrication, assembly, netlist and bill of materials",
                    ),
                ],
            );
            x.leaf("StepRef", &[("name", &self.step)]);
            for (name, ..) in self.layers() {
                x.leaf("LayerRef", &[("name", &name)]);
            }
            if !self.bom.is_empty() {
                x.leaf("BomRef", &[("name", &self.bom_name())]);
            }
            x.node("DictionaryLineDesc", &[("units", "MILLIMETER")], |x| {
                for w in &widths {
                    x.node("EntryLineDesc", &[("id", &line_id(*w))], |x| {
                        x.leaf(
                            "LineDesc",
                            &[
                                ("lineEnd", "ROUND"),
                                ("lineWidth", &mm(*w)),
                                ("lineProperty", "SOLID"),
                            ],
                        );
                    });
                }
            });
            x.node("DictionaryFillDesc", &[("units", "MILLIMETER")], |x| {
                x.node("EntryFillDesc", &[("id", FILLED)], |x| {
                    x.leaf("FillDesc", &[("fillProperty", "FILL")]);
                });
            });
            x.node("DictionaryStandard", &[("units", "MILLIMETER")], |x| {
                for s in &shapes {
                    x.node("EntryStandard", &[("id", &shape_id(*s))], |x| {
                        let fill = |x: &mut Xml| x.leaf("FillDescRef", &[("id", FILLED)]);
                        match *s {
                            Aperture::Circle(d) => {
                                x.node("Circle", &[("diameter", &mm(d))], fill);
                            }
                            Aperture::Rect(w, h) => {
                                x.node("RectCenter", &[("width", &mm(w)), ("height", &mm(h))], fill)
                            }
                            Aperture::Oval(w, h) => {
                                x.node("Oval", &[("width", &mm(w)), ("height", &mm(h))], fill);
                            }
                        }
                    });
                }
            });
        });
    }

    fn header(&self, x: &mut Xml) {
        let date = self.job.date.as_str();
        x.node("LogisticHeader", &[], |x| {
            x.leaf("Role", &[("id", "OWNER"), ("roleFunction", "OWNER")]);
            x.leaf("Enterprise", &[("id", "UNKNOWN"), ("code", "NONE")]);
            x.leaf(
                "Person",
                &[
                    ("name", "UNKNOWN"),
                    ("enterpriseRef", "UNKNOWN"),
                    ("roleRef", "OWNER"),
                ],
            );
        });
        x.node(
            "HistoryRecord",
            &[
                ("number", "1"),
                ("origination", date),
                ("software", "CircuitCraft"),
                ("lastChange", date),
            ],
            |x| {
                let revision = [
                    ("fileRevisionId", self.job.revision.as_str()),
                    ("comment", ""),
                ];
                x.node("FileRevision", &revision, |x| {
                    x.node(
                        "SoftwarePackage",
                        &[
                            ("name", "CircuitCraft"),
                            ("vendor", "CircuitCraft project"),
                            ("revision", env!("CARGO_PKG_VERSION")),
                        ],
                        |x| x.leaf("Certification", &[("certificationStatus", "SELFTEST")]),
                    );
                });
            },
        );
    }

    fn bom_name(&self) -> String {
        format!("{}_BOM", self.step)
    }

    /// Placement of a reference, by board order.
    fn placed(&self) -> BTreeMap<&str, usize> {
        self.board
            .placements
            .iter()
            .enumerate()
            .map(|(k, p)| (p.reference.as_str(), k))
            .collect()
    }

    fn bill(&self, x: &mut Xml) {
        if self.bom.is_empty() {
            return;
        }
        let placed = self.placed();
        x.node("Bom", &[("name", &self.bom_name())], |x| {
            x.node(
                "BomHeader",
                &[("assembly", &self.step), ("revision", &self.job.revision)],
                |x| x.leaf("StepRef", &[("name", &self.step)]),
            );
            for (k, line) in self.bom.iter().enumerate() {
                let part = self.parts.get(&k.to_string());
                let quantity = line.references.len().to_string();
                let on_board: Vec<(&str, &Placement, usize)> = line
                    .references
                    .iter()
                    .filter_map(|r| {
                        let k = placed.get(r.as_str())?;
                        Some((
                            self.refs.get(r),
                            self.board.placements.get(*k)?,
                            *self.package_of.get(*k)?,
                        ))
                    })
                    .collect();
                let pins = on_board
                    .first()
                    .map_or(0, |(_, p, _)| p.footprint.pad_names().len())
                    .to_string();
                let mut attrs: Vec<Attr> = vec![
                    ("OEMDesignNumberRef", part),
                    ("quantity", &quantity),
                    ("pinCount", &pins),
                    ("category", "ELECTRICAL"),
                ];
                if !line.description.is_empty() {
                    attrs.push(("description", &line.description));
                }
                x.node("BomItem", &attrs, |x| {
                    for (name, p, package) in &on_board {
                        x.leaf(
                            "RefDes",
                            &[
                                ("name", name),
                                ("packageRef", self.package(*package)),
                                ("populate", "true"),
                                ("layerRef", copper_of(p)),
                            ],
                        );
                    }
                    let known = [("VALUE", &line.value), ("PARAMETERS", &line.parameters)];
                    x.node("Characteristics", &[("category", "ELECTRICAL")], |x| {
                        for (name, value) in known.iter().filter(|(_, v)| !v.is_empty()) {
                            x.leaf(
                                "Textual",
                                &[
                                    ("definitionSource", "CircuitCraft"),
                                    ("textualCharacteristicName", name),
                                    ("textualCharacteristicValue", value),
                                ],
                            );
                        }
                    });
                });
            }
        });
    }

    fn package(&self, k: usize) -> &str {
        self.packages.get(k).map_or("_", |(n, _)| n.as_str())
    }

    fn ecad(&self, x: &mut Xml) {
        x.node("Ecad", &[("name", &self.step)], |x| {
            x.node("CadHeader", &[("units", "MILLIMETER")], |x| {
                let mut done = BTreeSet::new();
                for l in &self.board.stackup.layers {
                    let copper = l.layer.is_some_and(Layer::is_copper);
                    let name = self.specs.get(&format!("{copper} {}", l.material));
                    if !done.insert(name) {
                        continue;
                    }
                    x.node("Spec", &[("name", name)], |x| {
                        x.node("General", &[("type", "MATERIAL")], |x| {
                            x.leaf("Property", &[("text", &l.material)]);
                        });
                    });
                }
            });
            x.node("CadData", &[], |x| {
                for (name, function, side) in self.layers() {
                    let attrs = [
                        ("name", name.as_str()),
                        ("layerFunction", function),
                        ("side", side),
                        ("polarity", "POSITIVE"),
                    ];
                    if function == "DRILL" {
                        x.node("Layer", &attrs, |x| {
                            x.leaf("Span", &[("fromLayer", TOP), ("toLayer", BOTTOM)]);
                        });
                    } else {
                        x.leaf("Layer", &attrs);
                    }
                }
                self.stackup(x);
                self.board_step(x);
            });
        });
    }

    fn stackup(&self, x: &mut Xml) {
        let layers = &self.board.stackup.layers;
        let total = layers
            .iter()
            .fold(0i64, |s, l| s.saturating_add(l.thickness.0.max(0)));
        let total = mm(total);
        const EXACT: [Attr; 2] = [("tolPlus", "0"), ("tolMinus", "0")];
        let [plus, minus] = EXACT;
        x.node(
            "Stackup",
            &[
                ("name", "STACKUP"),
                ("overallThickness", &total),
                plus,
                minus,
                ("whereMeasured", "METAL"),
                ("stackupStatus", "PROPOSED"),
            ],
            |x| {
                let group = [
                    ("name", "STACKUP_GROUP"),
                    ("thickness", total.as_str()),
                    plus,
                    minus,
                ];
                x.node("StackupGroup", &group, |x| {
                    let mut dielectrics = 0;
                    for (k, l) in layers.iter().enumerate() {
                        let copper = l.layer.is_some_and(Layer::is_copper);
                        let name = match l.layer {
                            None => {
                                dielectrics += 1;
                                dielectric(dielectrics)
                            }
                            Some(Layer::TopCopper) => TOP.to_owned(),
                            Some(Layer::BottomCopper) => BOTTOM.to_owned(),
                            Some(Layer::TopSilk) => "TOP_SILKSCREEN".to_owned(),
                            Some(Layer::BottomSilk) => "BOTTOM_SILKSCREEN".to_owned(),
                            Some(Layer::TopMask) => "TOP_SOLDERMASK".to_owned(),
                            Some(Layer::BottomMask) => "BOTTOM_SOLDERMASK".to_owned(),
                            // Not in the file (inner copper is refused).
                            Some(Layer::InnerCopper(_) | Layer::EdgeCuts) => continue,
                        };
                        x.node(
                            "StackupLayer",
                            &[
                                ("layerOrGroupRef", &name),
                                ("thickness", &mm(l.thickness.0.max(0))),
                                plus,
                                minus,
                                ("sequence", &(k + 1).to_string()),
                            ],
                            |x| {
                                let spec = self.specs.get(&format!("{copper} {}", l.material));
                                x.leaf("SpecRef", &[("id", spec)]);
                            },
                        );
                    }
                });
            },
        );
    }

    fn board_step(&self, x: &mut Xml) {
        x.node(
            "Step",
            &[
                ("name", &self.step),
                ("type", "BOARD"),
                ("stackupRef", "STACKUP"),
            ],
            |x| {
                for s in &self.padstacks {
                    padstack(x, s);
                }
                x.at("Datum", Point::default());
                x.node("Profile", &[], |x| {
                    x.contour("Polygon", &self.board.outline);
                });
                for (name, f) in &self.packages {
                    package(x, name, f);
                }
                for (p, k) in self.board.placements.iter().zip(&self.package_of) {
                    self.component(x, p, *k);
                }
                self.netlist(x);
                for side in &SIDES {
                    self.silkscreen(x, side);
                    self.openings(x, side);
                    self.copper(x, side);
                }
                self.drill(x);
            },
        );
    }

    fn component(&self, x: &mut Xml, p: &Placement, package: usize) {
        let part = self.part_of.get(&p.reference).copied().unwrap_or_default();
        let mount = if p.footprint.is_smd() { "SMT" } else { "THMT" };
        x.node(
            "Component",
            &[
                ("refDes", self.refs.get(&p.reference)),
                ("packageRef", self.package(package)),
                ("part", self.parts.get(&part.to_string())),
                ("layerRef", copper_of(p)),
                ("mountType", mount),
            ],
            |x| {
                // The file turns first and mirrors then; a board part is
                // mirrored first, so on the bottom the angle runs backwards.
                let turn = p.rotation / 90 % 4 * 90;
                let turn = if p.is_bottom() {
                    (360 - turn) % 360
                } else {
                    turn
                };
                let turn = turn.to_string();
                let mut attrs = Vec::new();
                if turn != "0" {
                    attrs.push(("rotation", turn.as_str()));
                }
                if p.is_bottom() {
                    attrs.push(("mirror", "true"));
                }
                if !attrs.is_empty() {
                    x.leaf("Xform", &attrs);
                }
                x.at("Location", p.at);
            },
        );
    }

    fn netlist(&self, x: &mut Xml) {
        let mut pins: BTreeMap<&str, BTreeSet<(&str, &str)>> = BTreeMap::new();
        for p in &self.pads {
            if let Some(net) = p.net.as_deref() {
                pins.entry(net)
                    .or_default()
                    .insert((p.reference.as_str(), p.name.as_str()));
            }
        }
        for (net, pins) in pins {
            let mut attrs = vec![("name", self.nets.get(net))];
            if net == "0" {
                attrs.push(("netClass", "GROUND"));
            }
            x.node("LogicalNet", &attrs, |x| {
                for (reference, pin) in pins {
                    self.pin_ref(x, reference, pin);
                }
            });
        }
    }

    fn pin_ref(&self, x: &mut Xml, reference: &str, pin: &str) {
        let part = self.refs.get(reference);
        x.leaf(
            "PinRef",
            &[("componentRef", part), ("pin", &qualified(pin))],
        );
    }

    /// The file's name of a net; none for copper of a net without pads.
    fn net(&self, net: Option<&str>) -> Option<&str> {
        self.nets.of.get(net?).map(String::as_str)
    }

    /// One `Set` per net.
    fn sets<T>(
        &self,
        x: &mut Xml,
        groups: ByNet<T>,
        extra: Attr,
        mut item: impl FnMut(&mut Xml, T),
    ) {
        for (net, items) in groups {
            let mut attrs = Vec::new();
            if let Some(n) = self.net(net) {
                attrs.push(("net", n));
            }
            attrs.push(extra);
            x.node("Set", &attrs, |x| {
                for i in items {
                    item(x, i);
                }
            });
        }
    }

    fn silkscreen(&self, x: &mut Xml, side: &Side) {
        type Drawn<'p> = (&'p Placement, Vec<Silk>, Vec<Vec<Point>>);
        let parts: Vec<Drawn> = self
            .board
            .placements
            .iter()
            .filter(|p| p.layer == side.layer)
            .map(|p| (p, p.silk(), reference_strokes(p)))
            .filter(|(_, lines, text)| !lines.is_empty() || !text.is_empty())
            .collect();
        if parts.is_empty() {
            return;
        }
        x.node("LayerFeature", &[("layerRef", side.silk)], |x| {
            for (p, lines, text) in parts {
                let part = ("componentRef", self.refs.get(&p.reference));
                if !lines.is_empty() {
                    x.node("Set", &[part, ("geometryUsage", "GRAPHIC")], |x| {
                        for s in &lines {
                            x.node("Features", &[], |x| x.silk(s));
                        }
                    });
                }
                if !text.is_empty() {
                    x.node("Set", &[part, ("geometryUsage", "TEXT")], |x| {
                        for s in text.iter().filter(|s| !s.is_empty()) {
                            x.node("Features", &[], |x| x.polyline(SILK_WIDTH.0, s));
                        }
                    });
                }
            }
        });
    }

    /// Solder mask openings and solder paste.
    fn openings(&self, x: &mut Xml, side: &Side) {
        let pads = pads_on(self.board, side.layer);
        let mut paste: ByNet<&PlacedPad> = BTreeMap::new();
        let mut mask: ByNet<&PlacedPad> = BTreeMap::new();
        for p in &pads {
            mask.entry(p.net.as_deref()).or_default().push(p);
            if p.drill.is_none() {
                paste.entry(p.net.as_deref()).or_default().push(p);
            }
        }
        for (layer, groups, grow) in [(side.paste, paste, false), (side.mask, mask, true)] {
            if groups.is_empty() {
                continue;
            }
            x.node("LayerFeature", &[("layerRef", layer)], |x| {
                self.sets(x, groups, ("padUsage", "MASK"), |x, p| {
                    let stack = Padstack::of_pad(p);
                    let shape = if grow {
                        opening(stack.shape)
                    } else {
                        stack.shape
                    };
                    x.node("Pad", &[("padstackDefRef", &stack.name())], |x| {
                        x.at("Location", p.at);
                        x.leaf("StandardPrimitiveRef", &[("id", &shape_id(shape))]);
                    });
                });
            });
        }
    }

    fn copper(&self, x: &mut Xml, side: &Side) {
        let pads = pads_on(self.board, side.layer);
        let mut pours: ByNet<&CopperPour> = BTreeMap::new();
        let mut traces: ByNet<&Trace> = BTreeMap::new();
        let mut by_pad: ByNet<&PlacedPad> = BTreeMap::new();
        let mut vias: ByNet<&Via> = BTreeMap::new();
        for q in self.board.pours.iter().filter(|q| q.layer == side.layer) {
            if q.fill.iter().any(|f| f.outline.len() >= 3) {
                pours.entry(self.known(&q.net)).or_default().push(q);
            }
        }
        for t in self.board.traces.iter().filter(|t| t.layer == side.layer) {
            if !t.points.is_empty() {
                traces.entry(self.known(&t.net)).or_default().push(t);
            }
        }
        for p in &pads {
            by_pad.entry(p.net.as_deref()).or_default().push(p);
        }
        for v in &self.board.vias {
            vias.entry(self.known(&v.net)).or_default().push(v);
        }
        if pours.is_empty() && traces.is_empty() && by_pad.is_empty() && vias.is_empty() {
            return;
        }
        x.node("LayerFeature", &[("layerRef", side.copper)], |x| {
            let plain = ("polarity", "POSITIVE");
            self.sets(x, pours, plain, |x, q| {
                for f in q.fill.iter().filter(|f| f.outline.len() >= 3) {
                    x.node("Features", &[], |x| {
                        x.node("Contour", &[], |x| {
                            x.contour("Polygon", &f.outline);
                            for h in f.holes.iter().filter(|h| h.len() >= 3) {
                                x.contour("Cutout", h);
                            }
                        });
                    });
                }
            });
            self.sets(x, traces, plain, |x, t| {
                x.node("Features", &[], |x| x.polyline(t.width.0, &t.points));
            });
            self.sets(x, by_pad, ("padUsage", "TERMINATION"), |x, p| {
                let stack = Padstack::of_pad(p);
                x.node("Pad", &[("padstackDefRef", &stack.name())], |x| {
                    x.at("Location", p.at);
                    x.leaf("StandardPrimitiveRef", &[("id", &shape_id(stack.shape))]);
                    self.pin_ref(x, &p.reference, &p.name);
                });
            });
            self.sets(x, vias, ("padUsage", "VIA"), |x, v| {
                let stack = Padstack::of_via(v);
                x.node("Pad", &[("padstackDefRef", &stack.name())], |x| {
                    x.at("Location", v.at);
                    x.leaf("StandardPrimitiveRef", &[("id", &shape_id(stack.shape))]);
                });
            });
        });
    }

    /// `net` when a pad is on it: copper of other nets has none in the file.
    fn known<'n>(&self, net: &'n str) -> Option<&'n str> {
        self.nets.of.contains_key(net).then_some(net)
    }

    fn drill(&self, x: &mut Xml) {
        let mut pads: ByNet<(Point, i64)> = BTreeMap::new();
        for p in &self.pads {
            if let Some(d) = p.drill {
                pads.entry(p.net.as_deref()).or_default().push((p.at, d.0));
            }
        }
        let mut vias: ByNet<(Point, i64)> = BTreeMap::new();
        for v in &self.board.vias {
            vias.entry(self.known(&v.net))
                .or_default()
                .push((v.at, v.drill.0));
        }
        if pads.is_empty() && vias.is_empty() {
            return;
        }
        let mut count = 0usize;
        x.node("LayerFeature", &[("layerRef", DRILL)], |x| {
            for (groups, usage, plating) in [(pads, "TERMINATION", "PLATED"), (vias, "VIA", "VIA")]
            {
                self.sets(x, groups, ("padUsage", usage), |x, (at, d)| {
                    count += 1;
                    x.leaf(
                        "Hole",
                        &[
                            ("name", &format!("H{count}")),
                            ("diameter", &mm(d)),
                            ("platingStatus", plating),
                            ("plusTol", "0"),
                            ("minusTol", "0"),
                            ("x", &mm(at.x.0)),
                            ("y", &mm(at.y.0)),
                        ],
                    );
                });
            }
        });
    }
}

fn dielectric(k: usize) -> String {
    format!("DIELECTRIC_{k}")
}

fn copper_of(p: &Placement) -> &'static str {
    if p.is_bottom() { BOTTOM } else { TOP }
}

/// The lines of the list that name parts on the board, then a line per
/// footprint and value for the parts no line names. Also the line of each
/// reference.
fn bill(
    board: &Board,
    given: &[BomLine],
    parts: &mut Names,
) -> (Vec<BomLine>, BTreeMap<String, usize>) {
    let mut open: BTreeSet<&str> = board
        .placements
        .iter()
        .map(|p| p.reference.as_str())
        .collect();
    let mut out: Vec<BomLine> = Vec::new();
    for line in given {
        let references: Vec<String> = line
            .references
            .iter()
            .filter(|r| open.remove(r.as_str()))
            .cloned()
            .collect();
        if !references.is_empty() {
            out.push(BomLine {
                references,
                ..line.clone()
            });
        }
    }
    let mut rest: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
    for p in &board.placements {
        if open.contains(p.reference.as_str()) {
            rest.entry((&p.footprint.name, &p.value))
                .or_default()
                .push(p.reference.clone());
        }
    }
    for ((footprint, value), references) in rest {
        out.push(BomLine {
            part: format!("{value} {footprint}"),
            value: value.to_owned(),
            references,
            ..BomLine::default()
        });
    }
    let mut part_of = BTreeMap::new();
    for (k, line) in out.iter().enumerate() {
        parts.name(&k.to_string(), &line.part);
        for r in &line.references {
            part_of.insert(r.clone(), k);
        }
    }
    (out, part_of)
}

fn padstack(x: &mut Xml, s: &Padstack) {
    let name = s.name();
    x.node("PadStackDef", &[("name", &name)], |x| {
        if let Some(d) = s.drill {
            x.leaf(
                "PadstackHoleDef",
                &[
                    ("name", &name),
                    ("diameter", &mm(d)),
                    ("platingStatus", if s.via { "VIA" } else { "PLATED" }),
                    ("plusTol", "0"),
                    ("minusTol", "0"),
                    ("x", "0"),
                    ("y", "0"),
                ],
            );
        }
        for side in SIDES.iter().filter(|side| s.on(side)) {
            let mut pads = vec![(side.copper, s.shape)];
            // Vias stay covered; only surface-mount pads get paste.
            if !s.via {
                pads.push((side.mask, opening(s.shape)));
            }
            if s.drill.is_none() {
                pads.push((side.paste, s.shape));
            }
            for (layer, shape) in pads {
                let attrs = [("layerRef", layer), ("padUse", "REGULAR")];
                x.node("PadstackPadDef", &attrs, |x| {
                    x.at("Location", Point::default());
                    x.leaf("StandardPrimitiveRef", &[("id", &shape_id(shape))]);
                });
            }
        }
    });
}

/// A footprint as the file's package, seen from the top, unturned.
fn package(x: &mut Xml, name: &str, f: &Footprint) {
    let kind = package_type(&f.name);
    let mut attrs = vec![("name", name), ("type", kind)];
    if f.pads.iter().any(|p| p.name == "1") {
        attrs.push(("pinOne", "1"));
    }
    attrs.push(("pinOneOrientation", pin_one(f)));
    if !f.description.is_empty() {
        attrs.push(("comment", &f.description));
    }
    x.node("Package", &attrs, |x| {
        let r = f.extent().unwrap_or(Rect {
            min: Point::default(),
            max: Point::default(),
        });
        x.node("Outline", &[], |x| {
            x.contour("Polygon", &Board::rect_outline(r.min, r.max));
            x.line_ref(SILK_WIDTH.0);
        });
        if !f.pads.is_empty() {
            x.node("LandPattern", &[], |x| {
                for p in &f.pads {
                    x.node("Pad", &[], |x| {
                        x.at("Location", p.at);
                        let shape = shape_id(pad_aperture(&p.shape, 0));
                        x.leaf("StandardPrimitiveRef", &[("id", &shape)]);
                        x.leaf("PinRef", &[("pin", &qualified(&p.name))]);
                    });
                }
            });
        }
        if !f.silk.is_empty() {
            x.node("SilkScreen", &[], |x| {
                for s in &f.silk {
                    x.node("Marking", &[], |x| x.silk(s));
                }
            });
        }
        for p in &f.pads {
            let (kind, mount) = if p.drill.is_some() {
                ("THRU", "THROUGH_HOLE_PIN")
            } else {
                ("SURFACE", "SURFACE_MOUNT_PIN")
            };
            // Legs that share a name are one pin, so the number repeats.
            let number = qualified(&p.name);
            x.node(
                "Pin",
                &[
                    ("number", &number),
                    ("type", kind),
                    ("electricalType", "ELECTRICAL"),
                    ("mountType", mount),
                ],
                |x| {
                    x.at("Location", p.at);
                    let shape = shape_id(pad_aperture(&p.shape, 0));
                    x.leaf("StandardPrimitiveRef", &[("id", &shape)]);
                },
            );
        }
    });
}

/// The board as an IPC-2581 revision C file.
pub fn write(board: &Board, job: &Job) -> Result<Ipc2581> {
    check_board(board)?;
    check_date(&job.date)?;
    let w = Writer::new(board, job)?;
    let mut x = Xml::default();
    x.out
        .push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.node(
        "IPC-2581",
        &[("revision", "C"), ("xmlns", NAMESPACE)],
        |x| {
            w.content(x);
            w.header(x);
            w.bill(x);
            w.ecad(x);
        },
    );
    Ok(Ipc2581 {
        layers: w.layers().into_iter().map(|(n, ..)| n).collect(),
        components: board.placements.len(),
        packages: w.packages.len(),
        nets: w.nets.of.len(),
        holes: w.pads.iter().filter(|p| p.drill.is_some()).count() + board.vias.len(),
        bom_lines: w.bom.len(),
        xml: x.out,
    })
}

#[cfg(test)]
#[path = "ipc2581_tests.rs"]
mod tests;
