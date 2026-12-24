//! Fabrication output: Gerber layer images and an Excellon drill file.
//!
//! Gerber follows "The Gerber Layer Format Specification" (Ucamco, revision
//! 2023.08, publicly available): RS-274X with X2 file attributes, mm units,
//! 4.6 coordinates (one unit = 1 nm, so board coordinates are written
//! exactly), regions (G36/G37) and polarity (LPD/LPC). The drill file uses
//! the publicly documented Excellon format with metric coordinates written
//! with a decimal point. Both writers are our own, from those documents.
//!
//! Output is deterministic: no dates, apertures numbered in order of first
//! use.

use crate::board::{Board, PlacedPad, Placement, PourPiece, polygon_contains};
use crate::font;
use crate::footprint::{PadShape, SILK_WIDTH, Silk};
use crate::stackup::Layer;
use crate::{GeomError, Result};
use cc_math::geom::Point;
use cc_math::units::Nm;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Solder mask opening beyond each pad edge.
pub const MASK_MARGIN: Nm = Nm(50_000);
/// Line width of the board outline drawing.
pub const OUTLINE_WIDTH: Nm = Nm(100_000);
/// Height of reference text on the silkscreen.
pub const TEXT_HEIGHT: Nm = Nm(1_000_000);

/// One fabrication image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FabLayer {
    CopperTop,
    CopperBottom,
    MaskTop,
    MaskBottom,
    SilkTop,
    SilkBottom,
    Outline,
}

impl FabLayer {
    pub const ALL: [Self; 7] = [
        Self::CopperTop,
        Self::CopperBottom,
        Self::MaskTop,
        Self::MaskBottom,
        Self::SilkTop,
        Self::SilkBottom,
        Self::Outline,
    ];

    /// File name in a fabrication package.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::CopperTop => "copper_top.gbr",
            Self::CopperBottom => "copper_bottom.gbr",
            Self::MaskTop => "soldermask_top.gbr",
            Self::MaskBottom => "soldermask_bottom.gbr",
            Self::SilkTop => "silkscreen_top.gbr",
            Self::SilkBottom => "silkscreen_bottom.gbr",
            Self::Outline => "outline.gbr",
        }
    }

    /// The Gerber X2 `.FileFunction` value.
    fn function(self) -> &'static str {
        match self {
            Self::CopperTop => "Copper,L1,Top",
            Self::CopperBottom => "Copper,L2,Bot",
            Self::MaskTop => "Soldermask,Top",
            Self::MaskBottom => "Soldermask,Bot",
            Self::SilkTop => "Legend,Top",
            Self::SilkBottom => "Legend,Bot",
            Self::Outline => "Profile,NP",
        }
    }

    fn side(self) -> Option<Layer> {
        match self {
            Self::CopperTop | Self::MaskTop | Self::SilkTop => Some(Layer::TopCopper),
            Self::CopperBottom | Self::MaskBottom | Self::SilkBottom => Some(Layer::BottomCopper),
            Self::Outline => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Aperture {
    Circle(i64),
    Rect(i64, i64),
    Oval(i64, i64),
}

/// A Gerber image being written: the body and the apertures it uses.
#[derive(Default)]
struct Gerber {
    body: String,
    apertures: BTreeMap<Aperture, usize>,
    order: Vec<Aperture>,
    current: Option<usize>,
    clear: bool,
}

fn mm(v: i64) -> String {
    format!("{:.6}", v as f64 / 1e6)
}

impl Gerber {
    fn line(&mut self, s: &str) {
        self.body.push_str(s);
        self.body.push('\n');
    }

    fn select(&mut self, a: Aperture) {
        let next = 10 + self.order.len();
        let d = *self.apertures.entry(a).or_insert(next);
        if d == next && self.order.len() + 10 == next {
            self.order.push(a);
        }
        if self.current != Some(d) {
            self.current = Some(d);
            let _ = writeln!(self.body, "D{d}*");
        }
    }

    fn polarity(&mut self, clear: bool) {
        if self.clear != clear {
            self.clear = clear;
            self.line(if clear { "%LPC*%" } else { "%LPD*%" });
        }
    }

    fn at(p: Point) -> String {
        format!("X{}Y{}", p.x.0, p.y.0)
    }

    fn flash(&mut self, a: Aperture, p: Point) {
        self.select(a);
        let s = format!("{}D03*", Self::at(p));
        self.line(&s);
    }

    fn stroke(&mut self, width: i64, pts: &[Point]) {
        if pts.is_empty() {
            return;
        }
        self.select(Aperture::Circle(width));
        for (k, p) in pts.iter().enumerate() {
            let op = if k == 0 { "D02" } else { "D01" };
            let s = format!("{}{op}*", Self::at(*p));
            self.line(&s);
        }
        if pts.len() == 1
            && let Some(p) = pts.first()
        {
            let s = format!("{}D03*", Self::at(*p));
            self.line(&s);
        }
    }

    fn circle(&mut self, width: i64, c: Point, r: i64) {
        self.select(Aperture::Circle(width));
        let start = Point::new(Nm(c.x.0 + r), c.y);
        let s = format!("{}D02*", Self::at(start));
        self.line(&s);
        self.line("G02*");
        let s = format!("{}I{}J0D01*", Self::at(start), -r);
        self.line(&s);
        self.line("G01*");
    }

    fn region(&mut self, contour: &[Point]) {
        let Some(first) = contour.first() else {
            return;
        };
        self.line("G36*");
        let s = format!("{}D02*", Self::at(*first));
        self.line(&s);
        for p in contour.iter().skip(1).chain(std::iter::once(first)) {
            let s = format!("{}D01*", Self::at(*p));
            self.line(&s);
        }
        self.line("G37*");
    }

    fn finish(self, function: &str, negative: bool) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "%TF.GenerationSoftware,CircuitCraft,CircuitCraft,{}*%",
            env!("CARGO_PKG_VERSION")
        );
        let _ = writeln!(out, "%TF.FileFunction,{function}*%");
        let _ = writeln!(
            out,
            "%TF.FilePolarity,{}*%",
            if negative { "Negative" } else { "Positive" }
        );
        out.push_str("%FSLAX46Y46*%\n%MOMM*%\n");
        for (k, a) in self.order.iter().enumerate() {
            let d = 10 + k;
            let def = match *a {
                Aperture::Circle(w) => format!("C,{}", mm(w)),
                Aperture::Rect(w, h) => format!("R,{}X{}", mm(w), mm(h)),
                Aperture::Oval(w, h) => format!("O,{}X{}", mm(w), mm(h)),
            };
            let _ = writeln!(out, "%ADD{d}{def}*%");
        }
        out.push_str("G75*\n%LPD*%\n");
        out.push_str(&self.body);
        out.push_str("M02*\n");
        out
    }
}

pub(crate) fn pad_aperture(shape: &PadShape, grow: i64) -> Aperture {
    match *shape {
        PadShape::Circle { d } => Aperture::Circle(d.0 + 2 * grow),
        PadShape::Rect { w, h } => Aperture::Rect(w.0 + 2 * grow, h.0 + 2 * grow),
        PadShape::Oval { w, h } if w == h => Aperture::Circle(w.0 + 2 * grow),
        PadShape::Oval { w, h } => Aperture::Oval(w.0 + 2 * grow, h.0 + 2 * grow),
    }
}

/// Pads with copper on `side`: through-hole pads and the side's SMD pads.
pub(crate) fn pads_on(board: &Board, side: Layer) -> Vec<PlacedPad> {
    board
        .pads()
        .into_iter()
        .filter(|p| p.layer.is_none_or(|l| l == side))
        .collect()
}

/// How many other pieces' outer contours hold this piece: pieces are
/// drawn shallowest first, so a hole cleared in one piece never erases a
/// piece lying inside it.
fn depth(piece: &PourPiece, all: &[&PourPiece]) -> usize {
    let Some(p) = piece.outline.first() else {
        return 0;
    };
    all.iter()
        .filter(|q| !std::ptr::eq(**q, piece) && polygon_contains(&q.outline, *p))
        .count()
}

fn copper_image(board: &Board, side: Layer) -> Gerber {
    let mut g = Gerber::default();
    let pieces: Vec<&PourPiece> = board
        .pours
        .iter()
        .filter(|p| p.layer == side)
        .flat_map(|p| p.fill.iter())
        .collect();
    let mut ordered: Vec<(usize, usize)> = pieces
        .iter()
        .enumerate()
        .map(|(k, p)| (depth(p, &pieces), k))
        .collect();
    ordered.sort_unstable();
    for (_, k) in ordered {
        let Some(piece) = pieces.get(k) else {
            continue;
        };
        g.polarity(false);
        g.region(&piece.outline);
        for h in &piece.holes {
            g.polarity(true);
            g.region(h);
        }
    }
    g.polarity(false);
    for t in board.traces.iter().filter(|t| t.layer == side) {
        g.stroke(t.width.0, &t.points);
    }
    for p in pads_on(board, side) {
        g.flash(pad_aperture(&p.shape, 0), p.at);
    }
    for v in &board.vias {
        g.flash(Aperture::Circle(v.diameter.0), v.at);
    }
    g
}

fn mask_image(board: &Board, side: Layer) -> Gerber {
    let mut g = Gerber::default();
    // Vias stay covered (tented); every pad gets an opening.
    for p in pads_on(board, side) {
        g.flash(pad_aperture(&p.shape, MASK_MARGIN.0), p.at);
    }
    g
}

/// The strokes of a part's reference on the silkscreen: above the part,
/// mirrored on the bottom so it reads right from that side.
pub(crate) fn reference_strokes(part: &Placement) -> Vec<Vec<Point>> {
    let Some(court) = part.courtyard() else {
        return Vec::new();
    };
    let height = TEXT_HEIGHT.0 as f64;
    let text_w = font::width_units(&part.reference) * height / 6.0;
    let cx = (court.min.x.0 + court.max.x.0) as f64 / 2.0;
    let x0 = cx - text_w / 2.0;
    let y0 = court.max.y.0 as f64 + 300_000.0;
    let place = |(x, y): &(f64, f64)| {
        let x = x0 + x;
        let x = if part.is_bottom() { 2.0 * cx - x } else { x };
        Point::new(Nm(x.round() as i64), Nm((y0 + y).round() as i64))
    };
    font::strokes(&part.reference, height)
        .iter()
        .map(|stroke| stroke.iter().map(place).collect())
        .collect()
}

fn silk_image(board: &Board, side: Layer) -> Gerber {
    let mut g = Gerber::default();
    let w = SILK_WIDTH.0;
    for part in board.placements.iter().filter(|p| p.layer == side) {
        for s in part.silk() {
            match s {
                Silk::Line { a, b } => g.stroke(w, &[a, b]),
                Silk::Circle { c, r } => g.circle(w, c, r.0),
            }
        }
        for pts in reference_strokes(part) {
            g.stroke(w, &pts);
        }
    }
    g
}

fn outline_image(board: &Board) -> Gerber {
    let mut g = Gerber::default();
    let mut pts = board.outline.clone();
    if let Some(first) = pts.first().copied() {
        pts.push(first);
    }
    g.stroke(OUTLINE_WIDTH.0, &pts);
    g
}

pub(crate) fn check_board(board: &Board) -> Result<()> {
    if board.outline.len() < 3 {
        return Err(GeomError::Invalid(
            "the board has no outline yet: set one with pcb.set_outline".into(),
        ));
    }
    if board
        .stackup
        .copper_layers()
        .any(|l| matches!(l, Layer::InnerCopper(_)))
    {
        return Err(GeomError::Unsupported(
            "fabrication output for boards with inner copper layers".into(),
        ));
    }
    Ok(())
}

/// The Gerber file of one layer.
pub fn gerber(board: &Board, layer: FabLayer) -> Result<String> {
    check_board(board)?;
    let g = match (layer, layer.side()) {
        (FabLayer::CopperTop | FabLayer::CopperBottom, Some(s)) => copper_image(board, s),
        (FabLayer::MaskTop | FabLayer::MaskBottom, Some(s)) => mask_image(board, s),
        (FabLayer::SilkTop | FabLayer::SilkBottom, Some(s)) => silk_image(board, s),
        _ => outline_image(board),
    };
    let negative = matches!(layer, FabLayer::MaskTop | FabLayer::MaskBottom);
    Ok(g.finish(layer.function(), negative))
}

/// Plated holes (through-hole pads and vias), by drill diameter.
pub fn holes(board: &Board) -> BTreeMap<i64, Vec<Point>> {
    let mut out: BTreeMap<i64, Vec<Point>> = BTreeMap::new();
    for p in board.pads() {
        if let Some(d) = p.drill {
            out.entry(d.0).or_default().push(p.at);
        }
    }
    for v in &board.vias {
        out.entry(v.drill.0).or_default().push(v.at);
    }
    out
}

/// The Excellon drill file for the plated holes.
pub fn excellon(board: &Board) -> Result<String> {
    check_board(board)?;
    let holes = holes(board);
    let mut out = String::new();
    out.push_str("M48\n");
    out.push_str("; CircuitCraft drill file: plated through holes\n");
    out.push_str("; millimetres, coordinates with a decimal point\n");
    out.push_str("METRIC\n");
    for (k, d) in holes.keys().enumerate() {
        let _ = writeln!(out, "T{:02}C{:.3}", k + 1, *d as f64 / 1e6);
    }
    out.push_str("%\nG90\nG05\n");
    for (k, pts) in holes.values().enumerate() {
        let _ = writeln!(out, "T{:02}", k + 1);
        for p in pts {
            let _ = writeln!(out, "X{:.3}Y{:.3}", p.x.to_mm(), p.y.to_mm());
        }
    }
    out.push_str("M30\n");
    Ok(out)
}

/// File name of the drill file in a fabrication package.
pub const DRILL_FILE: &str = "drill_plated.drl";

/// Every file of a fabrication package, `(name, contents)`, in a fixed
/// order: the seven Gerber images, then the drill file.
pub fn fab_files(board: &Board) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for l in FabLayer::ALL {
        out.push((l.file_name().to_owned(), gerber(board, l)?));
    }
    out.push((DRILL_FILE.to_owned(), excellon(board)?));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{CopperPour, Trace, Via};
    use crate::footprint::by_name;
    use crate::pour::fill_pours;
    use std::collections::BTreeMap;

    fn board() -> Board {
        let mut b = Board {
            outline: Board::rect_outline(
                Point::default(),
                Point::new(Nm(30_000_000), Nm(20_000_000)),
            ),
            ..Board::default()
        };
        b.placements.push(Placement {
            reference: "R1".into(),
            footprint: by_name("AXIAL-10.16").unwrap(),
            at: Point::new(Nm(15_000_000), Nm(10_000_000)),
            layer: Layer::TopCopper,
            rotation: 0,
            value: "1k".into(),
            nets: BTreeMap::from([
                ("1".to_owned(), "a".to_owned()),
                ("2".to_owned(), "gnd".to_owned()),
            ]),
        });
        b.placements.push(Placement {
            reference: "R2".into(),
            footprint: by_name("CHIP-0805").unwrap(),
            at: Point::new(Nm(15_000_000), Nm(4_000_000)),
            layer: Layer::BottomCopper,
            rotation: 0,
            value: "1k".into(),
            nets: BTreeMap::from([
                ("1".to_owned(), "a".to_owned()),
                ("2".to_owned(), "gnd".to_owned()),
            ]),
        });
        b.traces.push(Trace {
            net: "a".into(),
            layer: Layer::TopCopper,
            width: Nm(250_000),
            points: vec![Point::new(Nm(0), Nm(0)), Point::new(Nm(1_000_000), Nm(0))],
        });
        b.vias.push(Via {
            net: "a".into(),
            at: Point::new(Nm(5_000_000), Nm(5_000_000)),
            drill: Nm(400_000),
            diameter: Nm(800_000),
        });
        b
    }

    #[test]
    fn writes_the_copper_layers() {
        let b = board();
        let g = gerber(&b, FabLayer::CopperTop).unwrap();
        assert!(g.starts_with("%TF.GenerationSoftware,CircuitCraft"));
        assert!(g.contains("%TF.FileFunction,Copper,L1,Top*%"));
        assert!(g.contains("%FSLAX46Y46*%\n%MOMM*%"));
        assert!(g.contains("%ADD10C,0.250000*%"));
        assert!(g.contains("X1000000Y0D01*"));
        // Both axial pads and the via, but not the bottom SMD pads.
        assert_eq!(g.matches("D03*").count(), 3);
        assert!(g.trim_end().ends_with("M02*"));
        let bottom = gerber(&b, FabLayer::CopperBottom).unwrap();
        assert_eq!(bottom.matches("D03*").count(), 5);
        assert!(!bottom.contains("X1000000Y0D01*"));
        // Apertures are defined once each and used after their definition.
        for d in 10..14 {
            assert!(bottom.matches(&format!("%ADD{d}")).count() <= 1);
        }
    }

    #[test]
    fn mask_silk_outline_and_drill() {
        let b = board();
        let m = gerber(&b, FabLayer::MaskTop).unwrap();
        assert!(m.contains("%TF.FilePolarity,Negative*%"));
        // Openings 0.1 mm larger than the pads; the via stays covered.
        assert_eq!(m.matches("D03*").count(), 2);
        let s = gerber(&b, FabLayer::SilkTop).unwrap();
        assert!(s.contains("%TF.FileFunction,Legend,Top*%"));
        assert!(s.matches("D01*").count() > 8);
        let o = gerber(&b, FabLayer::Outline).unwrap();
        assert!(o.contains("Profile,NP"));
        assert_eq!(o.matches("D01*").count(), 4);
        let d = excellon(&b).unwrap();
        assert!(d.starts_with("M48\n"));
        assert!(d.contains("METRIC\nT01C0.400\nT02C0.800"));
        assert!(d.contains("X5.000Y5.000"));
        assert!(d.trim_end().ends_with("M30"));
        let files = fab_files(&b).unwrap();
        assert_eq!(files.len(), 8);
        assert!(fab_files(&Board::default()).is_err());
    }

    #[test]
    fn pours_go_out_as_regions_with_cleared_holes() {
        let mut b = board();
        b.pours.push(CopperPour {
            net: "gnd".into(),
            layer: Layer::TopCopper,
            outline: Vec::new(),
            clearance: Nm(300_000),
            fill: Vec::new(),
        });
        fill_pours(&mut b);
        assert_eq!(b.pours[0].fill.len(), 1);
        let g = gerber(&b, FabLayer::CopperTop).unwrap();
        assert_eq!(
            g.matches("G36*").count(),
            1 + b.pours[0].fill[0].holes.len()
        );
        assert!(g.contains("%LPC*%"));
        // Pads and traces are drawn dark after the holes.
        let last_clear = g.rfind("%LPC*%").unwrap();
        assert!(g[last_clear..].contains("%LPD*%"));
        assert_eq!(gerber(&b, FabLayer::CopperTop).unwrap(), g);
    }
}
