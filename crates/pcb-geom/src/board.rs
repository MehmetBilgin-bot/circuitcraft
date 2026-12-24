use crate::drc::DrcRules;
use crate::footprint::{Footprint, PadShape, Silk};
use crate::route::RouteRules;
use crate::stackup::{Layer, Stackup};
use crate::{GeomError, Result};
use cc_math::geom::{Point, Rect};
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub net: String,
    pub layer: Layer,
    pub width: Nm,
    /// Polyline vertices; consecutive pairs form straight segments.
    pub points: Vec<Point>,
}

/// A plated hole joining the copper layers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Via {
    pub net: String,
    pub at: Point,
    pub drill: Nm,
    pub diameter: Nm,
}

/// A copper area of one net (a ground plane, for example): the area it
/// may cover and the copper actually filled there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopperPour {
    pub net: String,
    pub layer: Layer,
    /// Area to fill; empty means the whole board.
    pub outline: Vec<Point>,
    /// Space kept to copper of other nets (and around this net's pads,
    /// which join the fill through four spokes).
    pub clearance: Nm,
    /// The fill, computed by [`crate::pour::fill_pours`] whenever the
    /// board changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fill: Vec<PourPiece>,
}

/// One connected piece of a pour's fill: its outer contour
/// (counter-clockwise) and its holes (clockwise).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PourPiece {
    pub outline: Vec<Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<Point>>,
}

/// A part on the board. Board coordinates are seen from the top with x to
/// the right and y up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub reference: String,
    pub footprint: Footprint,
    pub at: Point,
    /// The side the part sits on: `TopCopper` or `BottomCopper`. A part on
    /// the bottom is mirrored left to right, as seen from the top.
    pub layer: Layer,
    /// Counter-clockwise rotation in degrees as seen from the top: 0, 90,
    /// 180 or 270.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// Net of each pad, by pad name; a pad on no net is absent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub nets: BTreeMap<String, String>,
}

fn is_zero(v: &u16) -> bool {
    *v == 0
}

/// A pad where it is on the board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedPad {
    pub reference: String,
    pub name: String,
    pub net: Option<String>,
    pub at: Point,
    pub shape: PadShape,
    pub drill: Option<Nm>,
    /// Copper layer of an SMD pad; `None` for a through-hole pad (every
    /// copper layer).
    pub layer: Option<Layer>,
}

fn add(a: Nm, b: Nm) -> Nm {
    Nm(a.0.saturating_add(b.0))
}

/// Normalised rectangle through two corners.
pub fn rect_of(a: Point, b: Point) -> Rect {
    Rect {
        min: Point::new(a.x.min(b.x), a.y.min(b.y)),
        max: Point::new(a.x.max(b.x), a.y.max(b.y)),
    }
}

/// Whether the interiors of two rectangles overlap (touching is fine).
pub fn rects_overlap(a: &Rect, b: &Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

impl Placement {
    pub fn is_bottom(&self) -> bool {
        self.layer == Layer::BottomCopper
    }

    fn turns(&self) -> u16 {
        (self.rotation / 90) % 4
    }

    /// Maps a footprint point to the board: mirror (bottom side), rotate,
    /// then move. Exact on integers.
    pub fn to_board(&self, p: Point) -> Point {
        let x = if self.is_bottom() {
            Nm(p.x.0.saturating_neg())
        } else {
            p.x
        };
        let (x, y) = match self.turns() {
            1 => (Nm(p.y.0.saturating_neg()), x),
            2 => (Nm(x.0.saturating_neg()), Nm(p.y.0.saturating_neg())),
            3 => (p.y, Nm(x.0.saturating_neg())),
            _ => (x, p.y),
        };
        Point::new(add(self.at.x, x), add(self.at.y, y))
    }

    /// The pads where they are on the board, with their nets.
    pub fn pads(&self) -> Vec<PlacedPad> {
        let side = if self.is_bottom() {
            Layer::BottomCopper
        } else {
            Layer::TopCopper
        };
        self.footprint
            .pads
            .iter()
            .map(|p| PlacedPad {
                reference: self.reference.clone(),
                name: p.name.clone(),
                net: self.nets.get(&p.name).cloned(),
                at: self.to_board(p.at),
                shape: p.shape.turned(self.turns()),
                drill: p.drill,
                layer: p.drill.is_none().then_some(side),
            })
            .collect()
    }

    /// The courtyard on the board, or the pads' extent when the footprint
    /// has none.
    pub fn courtyard(&self) -> Option<Rect> {
        let r = self
            .footprint
            .courtyard
            .or_else(|| self.footprint.extent())?;
        Some(rect_of(self.to_board(r.min), self.to_board(r.max)))
    }

    /// The silkscreen drawings on the board.
    pub fn silk(&self) -> Vec<Silk> {
        self.footprint
            .silk
            .iter()
            .map(|s| match *s {
                Silk::Line { a, b } => Silk::Line {
                    a: self.to_board(a),
                    b: self.to_board(b),
                },
                Silk::Circle { c, r } => Silk::Circle {
                    c: self.to_board(c),
                    r,
                },
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub stackup: Stackup,
    /// Board edge polygon (empty: no outline yet).
    pub outline: Vec<Point>,
    pub placements: Vec<Placement>,
    pub traces: Vec<Trace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vias: Vec<Via>,
    pub pours: Vec<CopperPour>,
    /// Limits the design rule check holds the board to.
    #[serde(default)]
    pub rules: DrcRules,
    /// Settings for new traces and vias.
    #[serde(default)]
    pub routing: RouteRules,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            stackup: Stackup::two_layer_fr4(),
            outline: Vec::new(),
            placements: Vec::new(),
            traces: Vec::new(),
            vias: Vec::new(),
            pours: Vec::new(),
            rules: DrcRules::default(),
            routing: RouteRules::default(),
        }
    }
}

/// Most parts, traces, vias and pours a board may hold.
pub const MAX_ITEMS: usize = 20_000;
/// Most layers of a stackup, dielectrics included.
pub const MAX_STACK_LAYERS: usize = 128;
/// Most points of one trace, pour or the outline.
pub const MAX_POINTS: usize = 4_096;
/// Most points of all pours' fill together.
pub const MAX_FILL_POINTS: usize = 2_000_000;
/// Most pads of one footprint.
pub const MAX_PADS: usize = 1_024;
/// Largest coordinate, width or size on a board: one metre.
pub const MAX_LENGTH: Nm = Nm(1_000_000_000);
/// Largest design-rule distance: 10 mm.
pub const MAX_RULE: Nm = Nm(10_000_000);

fn check_len(what: &str, v: Nm, min: i64) -> Result<()> {
    if v.0 < min || v.0 > MAX_LENGTH.0 {
        return Err(GeomError::Invalid(format!(
            "{what} {} mm is out of range",
            v.to_mm()
        )));
    }
    Ok(())
}

fn check_point(what: &str, p: Point) -> Result<()> {
    if p.x.0.abs() > MAX_LENGTH.0 || p.y.0.abs() > MAX_LENGTH.0 {
        return Err(GeomError::Invalid(format!(
            "{what} lies outside the ±1 m area"
        )));
    }
    Ok(())
}

fn check_rule(what: &str, v: Nm, min: i64) -> Result<()> {
    if v.0 < min || v.0 > MAX_RULE.0 {
        return Err(GeomError::Invalid(format!(
            "rule {what} {} mm is out of range",
            v.to_mm()
        )));
    }
    Ok(())
}

impl Board {
    /// Checks a board read from outside: counts, coordinates and sizes in
    /// range, so every later computation stays bounded.
    pub fn validate(&self) -> Result<()> {
        let counts = [
            ("parts", self.placements.len()),
            ("traces", self.traces.len()),
            ("vias", self.vias.len()),
            ("pours", self.pours.len()),
        ];
        for (what, n) in counts {
            if n > MAX_ITEMS {
                return Err(GeomError::Invalid(format!(
                    "{n} {what} on the board (at most {MAX_ITEMS})"
                )));
            }
        }
        if self.stackup.layers.len() > MAX_STACK_LAYERS {
            return Err(GeomError::Invalid(
                "the board's stackup has too many layers".into(),
            ));
        }
        for l in &self.stackup.layers {
            check_len("a stackup layer's thickness", l.thickness, 0)?;
        }
        if self.outline.len() > MAX_POINTS {
            return Err(GeomError::Invalid(
                "the board outline has too many points".into(),
            ));
        }
        for p in &self.outline {
            check_point("an outline point", *p)?;
        }
        for pl in &self.placements {
            check_point(&pl.reference, pl.at)?;
            if pl.footprint.pads.len() > MAX_PADS || pl.footprint.silk.len() > MAX_POINTS {
                return Err(GeomError::Invalid(format!(
                    "footprint of {} is too large",
                    pl.reference
                )));
            }
            for pad in &pl.footprint.pads {
                check_point(&pl.reference, pad.at)?;
                let (w, h) = pad.shape.size();
                check_len("a pad size", w, 0)?;
                check_len("a pad size", h, 0)?;
                if let Some(d) = pad.drill {
                    check_len("a drill", d, 1)?;
                }
            }
        }
        for t in &self.traces {
            if t.points.len() > MAX_POINTS {
                return Err(GeomError::Invalid("a trace has too many points".into()));
            }
            check_len("a trace width", t.width, 1)?;
            for p in &t.points {
                check_point("a trace point", *p)?;
            }
        }
        for v in &self.vias {
            check_point("a via", v.at)?;
            check_len("a via drill", v.drill, 1)?;
            check_len("a via diameter", v.diameter, 1)?;
        }
        let mut fill_points = 0usize;
        for pour in &self.pours {
            if pour.outline.len() > MAX_POINTS {
                return Err(GeomError::Invalid("a pour has too many points".into()));
            }
            for p in &pour.outline {
                check_point("a pour point", *p)?;
            }
            check_rule("pour clearance", pour.clearance, 1)?;
            if pour.fill.len() > MAX_ITEMS {
                return Err(GeomError::Invalid("a pour has too many pieces".into()));
            }
            for piece in &pour.fill {
                for c in std::iter::once(&piece.outline).chain(&piece.holes) {
                    fill_points = fill_points.saturating_add(c.len());
                    for p in c {
                        check_point("a pour fill point", *p)?;
                    }
                }
            }
        }
        if fill_points > MAX_FILL_POINTS {
            return Err(GeomError::Invalid(
                "the pours' fill has too many points".into(),
            ));
        }
        let r = &self.rules;
        check_rule("min_clearance", r.min_clearance, 1)?;
        check_rule("min_trace_width", r.min_trace_width, 1)?;
        check_rule("edge_clearance", r.edge_clearance, 0)?;
        check_rule("min_annular_ring", r.min_annular_ring, 0)?;
        let r = &self.routing;
        check_rule("width", r.width, 1)?;
        check_rule("clearance", r.clearance, 1)?;
        check_rule("via_drill", r.via_drill, 1)?;
        check_rule("via_diameter", r.via_diameter, 1)?;
        check_rule("grid", r.grid, 10_000)?;
        Ok(())
    }

    pub fn placement(&self, reference: &str) -> Option<&Placement> {
        self.placements.iter().find(|p| p.reference == reference)
    }

    pub fn placement_mut(&mut self, reference: &str) -> Option<&mut Placement> {
        self.placements
            .iter_mut()
            .find(|p| p.reference == reference)
    }

    /// A rectangular outline through two corners.
    pub fn rect_outline(a: Point, b: Point) -> Vec<Point> {
        let r = rect_of(a, b);
        vec![
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        ]
    }

    /// Bounding box of the outline.
    pub fn outline_bounds(&self) -> Option<Rect> {
        let first = *self.outline.first()?;
        Some(
            self.outline
                .iter()
                .fold(rect_of(first, first), |r, p| Rect {
                    min: Point::new(r.min.x.min(p.x), r.min.y.min(p.y)),
                    max: Point::new(r.max.x.max(p.x), r.max.y.max(p.y)),
                }),
        )
    }

    /// Every pad on the board.
    pub fn pads(&self) -> Vec<PlacedPad> {
        self.placements.iter().flat_map(Placement::pads).collect()
    }
}

/// Exact point-in-polygon test (crossing number on integers); points on
/// an edge count as inside.
pub fn polygon_contains(poly: &[Point], p: Point) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for (i, a) in poly.iter().enumerate() {
        let Some(b) = poly.get((i + 1) % n) else {
            continue;
        };
        let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
        let (bx, by) = (i128::from(b.x.0), i128::from(b.y.0));
        let (px, py) = (i128::from(p.x.0), i128::from(p.y.0));
        let cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if cross == 0
            && px >= ax.min(bx)
            && px <= ax.max(bx)
            && py >= ay.min(by)
            && py <= ay.max(by)
        {
            return true;
        }
        if (ay > py) != (by > py) {
            // x of the edge at height py, compared without division.
            let lhs = (px - ax) * (by - ay);
            let rhs = (bx - ax) * (py - ay);
            if (by > ay && lhs < rhs) || (by < ay && lhs > rhs) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether rectangle `r` lies inside polygon `poly` (its corners inside
/// and no polygon corner strictly inside the rectangle).
pub fn polygon_contains_rect(poly: &[Point], r: &Rect) -> bool {
    let corners = [
        r.min,
        Point::new(r.max.x, r.min.y),
        r.max,
        Point::new(r.min.x, r.max.y),
    ];
    corners.iter().all(|c| polygon_contains(poly, *c))
        && !poly
            .iter()
            .any(|p| p.x > r.min.x && p.x < r.max.x && p.y > r.min.y && p.y < r.max.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footprint::by_name;

    fn mm(x: i64, y: i64) -> Point {
        Point::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
    }

    fn part(name: &str, at: Point, rotation: u16, layer: Layer) -> Placement {
        Placement {
            reference: "R1".into(),
            footprint: by_name(name).unwrap(),
            at,
            layer,
            rotation,
            value: String::new(),
            nets: BTreeMap::from([("1".into(), "a".into())]),
        }
    }

    #[test]
    fn placements_turn_and_mirror_exactly() {
        let at = mm(10, 20);
        let p = part("AXIAL-10.16", at, 0, Layer::TopCopper);
        let pads = p.pads();
        assert_eq!(pads[0].at, Point::new(Nm(4_920_000), Nm(20_000_000)));
        assert_eq!(pads[0].net.as_deref(), Some("a"));
        assert_eq!(pads[1].net, None);
        assert_eq!(pads[0].layer, None);
        let p = part("AXIAL-10.16", at, 90, Layer::TopCopper);
        assert_eq!(p.pads()[0].at, Point::new(Nm(10_000_000), Nm(14_920_000)));
        let p = part("AXIAL-10.16", at, 0, Layer::BottomCopper);
        assert_eq!(p.pads()[0].at, Point::new(Nm(15_080_000), Nm(20_000_000)));
        // SMD pads follow the side, and turn with the part.
        let p = part("SOT-23", at, 90, Layer::BottomCopper);
        let pads = p.pads();
        assert!(pads.iter().all(|x| x.layer == Some(Layer::BottomCopper)));
        assert_eq!(pads[0].shape.size(), (Nm(800_000), Nm(900_000)));
        let c = p.courtyard().unwrap();
        assert!(c.min.x < c.max.x && c.min.y < c.max.y);
        assert!(pads.iter().all(|x| c.contains(x.at)));
    }

    #[test]
    fn polygon_tests_are_exact() {
        let sq = Board::rect_outline(mm(0, 0), mm(10, 10));
        assert!(polygon_contains(&sq, mm(5, 5)));
        assert!(polygon_contains(&sq, mm(0, 5)));
        assert!(polygon_contains(&sq, mm(10, 10)));
        assert!(!polygon_contains(&sq, mm(11, 5)));
        assert!(polygon_contains_rect(&sq, &rect_of(mm(1, 1), mm(9, 9))));
        assert!(!polygon_contains_rect(&sq, &rect_of(mm(1, 1), mm(11, 9))));
        // An L-shaped board: a rectangle across the notch is outside.
        let l = vec![
            mm(0, 0),
            mm(10, 0),
            mm(10, 5),
            mm(5, 5),
            mm(5, 10),
            mm(0, 10),
        ];
        assert!(polygon_contains_rect(&l, &rect_of(mm(1, 1), mm(9, 4))));
        assert!(!polygon_contains_rect(&l, &rect_of(mm(1, 1), mm(9, 9))));
        assert!(!polygon_contains(&[], mm(0, 0)));
    }
}
