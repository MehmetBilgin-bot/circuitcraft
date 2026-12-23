//! The board editor: the outline, parts with pads and silkscreen, traces
//! and vias, the ratsnest and design-rule markers; moving, turning and
//! flipping parts, drawing traces and routing connections. Every change
//! is an engine command (`pcb.*`); what is drawn and every check comes
//! from the document's exact board model.

use super::{CircuitCraftApp, Selection, field};
use crate::editor::View;
use crate::theme::PcbPalette;
use cc_math::geom::{Point, Rect as BoardRect};
use cc_math::units::Nm;
use cc_pcb_geom::board::{Board, Placement};
use cc_pcb_geom::copper::{Copper, Part, Shape, copper, gap, layer_bit};
use cc_pcb_geom::drc::{Violation, placement_checks, run_drc};
use cc_pcb_geom::footprint::{PadShape, Silk};
use cc_pcb_geom::ratsnest::{Airwire, ratsnest};
use cc_pcb_geom::stackup::Layer;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Placement grids offered, in millimetres.
pub(super) const PCB_GRIDS: [f64; 5] = [0.5, 0.635, 1.0, 1.27, 2.54];
/// Default grid: 1.27 mm (0.05 in).
pub(super) const DEFAULT_GRID: usize = 3;

/// A part being dragged: the grab point relative to its origin and where
/// its origin goes (mm).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PcbDrag {
    reference: String,
    grab: (f64, f64),
    target: (f64, f64),
    moved: bool,
}

/// Trace widths offered, in millimetres.
pub(super) const TRACE_WIDTHS: [f64; 7] = [0.25, 0.3, 0.4, 0.5, 0.8, 1.0, 1.5];

/// What a click on the board does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PcbTool {
    /// Select and move parts, select traces and vias.
    #[default]
    Select,
    /// Draw traces.
    Route,
}

/// A trace or via picked on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PcbPick {
    Trace(usize),
    Via(usize),
}

/// A trace being drawn: its net and its corners so far (mm).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct RouteDraft {
    net: String,
    points: Vec<(f64, f64)>,
}

/// Board editor state kept between frames.
#[derive(Debug, Clone, Default)]
pub(super) struct PcbState {
    pub view: Option<View>,
    pub drag: Option<PcbDrag>,
    pub cursor: Option<(f64, f64)>,
    pub grid: usize,
    /// Board size being typed or dragged, committed when done.
    pub size_edit: Option<(f64, f64)>,
    pub tool: PcbTool,
    /// Copper layer traces are drawn on: top when set, else bottom.
    pub top: bool,
    /// Width of new traces (mm); `None` for the board's.
    pub width: Option<f64>,
    pub draft: Option<RouteDraft>,
    pub pick: Option<PcbPick>,
    /// The design-rule check of the board it was run on.
    pub drc: Option<(Board, Vec<Violation>)>,
}

fn mm(v: cc_math::units::Nm) -> f32 {
    v.to_mm() as f32
}

fn screen(view: &View, p: Point) -> Pos2 {
    view.to_screen(mm(p.x), -mm(p.y))
}

fn board_at(view: &View, at: Pos2) -> (f64, f64) {
    let (x, y) = view.to_world(at);
    (f64::from(x), -f64::from(y))
}

fn screen_rect(view: &View, r: &BoardRect) -> Rect {
    Rect::from_two_pos(screen(view, r.min), screen(view, r.max))
}

/// The world rectangle (mm, y down) that shows the whole board.
fn world_of(board: &Board) -> egui::Rect {
    let mut r: Option<BoardRect> = board.outline_bounds();
    if let Some(e) = cc_pcb_geom::place::extent(&board.placements) {
        r = Some(match r {
            Some(a) => BoardRect {
                min: Point::new(a.min.x.min(e.min.x), a.min.y.min(e.min.y)),
                max: Point::new(a.max.x.max(e.max.x), a.max.y.max(e.max.y)),
            },
            None => e,
        });
    }
    match r {
        Some(r) => Rect::from_two_pos(
            Pos2::new(mm(r.min.x), -mm(r.max.y)),
            Pos2::new(mm(r.max.x), -mm(r.min.y)),
        )
        .expand(4.0),
        None => Rect::from_center_size(Pos2::ZERO, vec2(60.0, 40.0)),
    }
}

fn snap(v: f64, grid: f64) -> f64 {
    if grid > 0.0 {
        (v / grid).round() * grid
    } else {
        v
    }
}

fn nm_point((x, y): (f64, f64)) -> Option<Point> {
    Some(Point::new(Nm::from_mm(x).ok()?, Nm::from_mm(y).ok()?))
}

/// Corners from `a` to `c` along the board's usual directions: straight
/// first, then 45°.
fn elbow(a: (f64, f64), c: (f64, f64)) -> Vec<(f64, f64)> {
    let (dx, dy) = (c.0 - a.0, c.1 - a.1);
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax < 1e-9 || ay < 1e-9 || (ax - ay).abs() < 1e-9 {
        return vec![c];
    }
    let corner = if ax > ay {
        (a.0 + dx.signum() * (ax - ay), a.1)
    } else {
        (a.0, a.1 + dy.signum() * (ay - ax))
    };
    vec![corner, c]
}

/// Copper on `layers` under the board point `at` (mm), within `tol` mm:
/// pads first, then vias, then traces.
fn copper_at(board: &Board, at: (f64, f64), layers: u64, tol: f64) -> Option<Copper> {
    let p = nm_point(at)?.to_f64();
    let dot = Shape::Capsule { a: p, b: p, r: 0.0 };
    let rank = |c: &Copper| match c.part {
        Part::Pad { .. } => 0,
        Part::Via(_) => 1,
        Part::Trace { .. } => 2,
        Part::Pour { .. } => 3,
    };
    copper(board)
        .into_iter()
        .filter(|c| c.layers & layers != 0 && gap(&c.shape, &dot).0 <= tol * 1e6)
        .min_by_key(rank)
}

/// Centre of a pad copper item (mm).
fn pad_centre(board: &Board, c: &Copper) -> Option<(f64, f64)> {
    let Part::Pad { placement, pad } = c.part else {
        return None;
    };
    let pad = board
        .placements
        .get(placement)?
        .pads()
        .into_iter()
        .nth(pad)?;
    Some((pad.at.x.to_mm(), pad.at.y.to_mm()))
}

/// The airwire passing within `px` screen pixels of `at`.
fn airwire_at(wires: &[Airwire], view: &View, at: Pos2, px: f32) -> Option<Airwire> {
    wires
        .iter()
        .map(|w| {
            let (a, b) = (screen(view, w.a), screen(view, w.b));
            let ab = b - a;
            let t = ((at - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            ((a + ab * t).distance(at), w)
        })
        .filter(|(d, _)| *d <= px)
        .min_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, w)| w.clone())
}

fn layer_colour(pcb: &PcbPalette, l: Layer) -> Color32 {
    if l == Layer::BottomCopper {
        pcb.bottom
    } else {
        pcb.top
    }
}

/// A polyline `width` mm wide with round ends and corners.
fn paint_track(p: &egui::Painter, view: &View, pts: &[Pos2], width: f32, colour: Color32) {
    let w = (width * view.scale).max(1.0);
    if pts.len() >= 2 {
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(w, colour)));
    }
    for q in pts {
        p.circle_filled(*q, w / 2.0, colour);
    }
}

/// Copper pours as one span per screen row, the inactive layer's dimmer.
/// Display only: the exact pieces live in the board's pours.
fn paint_pours(p: &egui::Painter, pcb: &PcbPalette, view: &View, board: &Board, active: Layer) {
    let clip = p.clip_rect();
    let mut xs: Vec<f32> = Vec::new();
    for on_top in [false, true] {
        for pour in board.pours.iter().filter(|q| (q.layer == active) == on_top) {
            let colour =
                layer_colour(pcb, pour.layer).gamma_multiply(if on_top { 0.45 } else { 0.2 });
            let mut mesh = egui::Mesh::default();
            for piece in &pour.fill {
                let rings: Vec<Vec<Pos2>> = std::iter::once(&piece.outline)
                    .chain(&piece.holes)
                    .map(|r| r.iter().map(|q| screen(view, *q)).collect())
                    .collect();
                let ys = rings.first().into_iter().flatten().map(|q| q.y);
                let top = ys.clone().fold(f32::INFINITY, f32::min).max(clip.top());
                let bottom = ys.fold(f32::NEG_INFINITY, f32::max).min(clip.bottom());
                let mut y = top.floor() + 0.5;
                while y < bottom {
                    xs.clear();
                    for ring in &rings {
                        let next = ring.iter().cycle().skip(1);
                        for (a, b) in ring.iter().zip(next) {
                            if (a.y <= y) != (b.y <= y) {
                                xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
                            }
                        }
                    }
                    xs.sort_by(f32::total_cmp);
                    for pair in xs.chunks_exact(2) {
                        if let [l, r] = pair {
                            let (l, r) = (l.max(clip.left()), r.min(clip.right()));
                            if r > l {
                                let span = Rect::from_min_max(
                                    Pos2::new(l, y - 0.5),
                                    Pos2::new(r, y + 0.5),
                                );
                                mesh.add_colored_rect(span, colour);
                            }
                        }
                    }
                    y += 1.0;
                }
            }
            p.add(mesh);
        }
    }
}

/// Traces of the inactive layer dimmed, then the active layer's.
fn paint_traces(
    p: &egui::Painter,
    pcb: &PcbPalette,
    view: &View,
    board: &Board,
    active: Layer,
    pick: Option<PcbPick>,
) {
    for on_top in [false, true] {
        for (i, t) in board.traces.iter().enumerate() {
            if (t.layer == active) != on_top {
                continue;
            }
            let pts: Vec<Pos2> = t.points.iter().map(|q| screen(view, *q)).collect();
            let mut colour = layer_colour(pcb, t.layer);
            if !on_top {
                colour = colour.gamma_multiply(0.45);
            }
            paint_track(p, view, &pts, mm(t.width), colour);
            if pick == Some(PcbPick::Trace(i)) {
                let w = (mm(t.width) * view.scale * 0.35).max(1.5);
                p.add(egui::Shape::line(pts, Stroke::new(w, pcb.select)));
            }
        }
    }
    for (i, v) in board.vias.iter().enumerate() {
        let c = screen(view, v.at);
        let k = view.scale;
        p.circle_filled(c, mm(v.diameter) * k / 2.0, pcb.pad);
        p.circle_filled(c, mm(v.drill) * k / 2.0, pcb.hole);
        if pick == Some(PcbPick::Via(i)) {
            p.circle_stroke(
                c,
                mm(v.diameter) * k / 2.0 + 2.0,
                Stroke::new(1.5, pcb.select),
            );
        }
    }
}

/// A cross in a ring at every located violation.
fn paint_markers(p: &egui::Painter, pcb: &PcbPalette, view: &View, found: &[Violation]) {
    for v in found {
        let Some(at) = v.at else {
            continue;
        };
        let c = screen(view, at);
        let r = 6.0;
        let s = Stroke::new(2.0, pcb.problem);
        p.circle_stroke(c, r, s);
        p.line_segment([c - vec2(r, r) * 0.6, c + vec2(r, r) * 0.6], s);
        p.line_segment([c + vec2(-r, r) * 0.6, c + vec2(r, -r) * 0.6], s);
    }
}

/// Paints one part: pads, holes, silkscreen and its reference.
fn paint_part(
    p: &egui::Painter,
    pcb: &PcbPalette,
    view: &View,
    part: &Placement,
    selected: bool,
    problem: bool,
) {
    let k = view.scale;
    let bottom = part.is_bottom();
    let silk = if bottom {
        pcb.silk_bottom
    } else {
        pcb.silk_top
    };
    if let Some(c) = part.courtyard() {
        let r = screen_rect(view, &c);
        if problem {
            p.rect_filled(r, 0.0, pcb.problem.gamma_multiply(0.18));
            p.rect_stroke(r, 0.0, Stroke::new(1.5, pcb.problem), StrokeKind::Middle);
        } else if selected {
            p.rect_stroke(r, 0.0, Stroke::new(1.5, pcb.select), StrokeKind::Middle);
        }
    }
    let width = (0.15 * k).max(1.0);
    for s in part.silk() {
        match s {
            Silk::Line { a, b } => {
                p.line_segment([screen(view, a), screen(view, b)], Stroke::new(width, silk));
            }
            Silk::Circle { c, r } => {
                p.circle_stroke(screen(view, c), mm(r) * k, Stroke::new(width, silk));
            }
        }
    }
    for pad in part.pads() {
        let colour = match pad.layer {
            None => pcb.pad,
            Some(_) if bottom => pcb.bottom,
            Some(_) => pcb.top,
        };
        let c = screen(view, pad.at);
        let (w, h) = pad.shape.size();
        let size = vec2(mm(w) * k, mm(h) * k);
        match pad.shape {
            PadShape::Rect { .. } => {
                p.rect_filled(Rect::from_center_size(c, size), 0.0, colour);
            }
            PadShape::Oval { .. } => {
                let round = (size.x.min(size.y) / 2.0).clamp(0.0, 255.0) as u8;
                p.rect_filled(
                    Rect::from_center_size(c, size),
                    CornerRadius::same(round),
                    colour,
                );
            }
            PadShape::Circle { .. } => {
                p.circle_filled(c, size.x / 2.0, colour);
            }
        }
        if let Some(d) = pad.drill {
            p.circle_filled(c, mm(d) * k / 2.0, pcb.hole);
        }
        if size.x.min(size.y) >= 16.0 {
            p.text(
                c,
                Align2::CENTER_CENTER,
                &pad.name,
                FontId::monospace((size.y.min(size.x) * 0.45).clamp(8.0, 14.0)),
                if pad.drill.is_some() {
                    pcb.text
                } else {
                    pcb.hole
                },
            );
        }
    }
    // The reference sits just above the part, clear of its pads.
    if let Some(c) = part.courtyard() {
        let r = screen_rect(view, &c);
        let size = (1.1 * k).clamp(8.0, 24.0);
        p.text(
            r.center_top() - vec2(0.0, 1.0),
            Align2::CENTER_BOTTOM,
            &part.reference,
            FontId::proportional(size),
            silk,
        );
    }
}

/// The part under `at` (screen): the smallest courtyard, top side first.
fn hit(board: &Board, view: &View, at: Pos2) -> Option<String> {
    let (x, y) = board_at(view, at);
    let p = Point::new(
        cc_math::units::Nm::from_mm(x).ok()?,
        cc_math::units::Nm::from_mm(y).ok()?,
    );
    board
        .placements
        .iter()
        .filter_map(|q| {
            let c = q.courtyard()?;
            c.contains(p).then(|| {
                let area = (c.max.x.0 - c.min.x.0) as f64 * (c.max.y.0 - c.min.y.0) as f64;
                (q.is_bottom(), area, q.reference.clone())
            })
        })
        .min_by(|a, b| {
            (a.0, a.1)
                .partial_cmp(&(b.0, b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(_, _, r)| r)
}

impl CircuitCraftApp {
    fn pcb_grid(&self) -> f64 {
        PCB_GRIDS.get(self.pcb.grid).copied().unwrap_or(1.27)
    }

    fn pcb_selected(&self) -> Option<String> {
        match &self.selection {
            Some(Selection::Component(r)) if self.session.doc.board.placement(r).is_some() => {
                Some(r.clone())
            }
            _ => None,
        }
    }

    /// Whether the board lags behind the schematic (parts, footprints,
    /// values or nets).
    fn board_outdated(&self) -> bool {
        let (assigned, _) = cc_engine::pcb::assignments(&self.session.doc.schematic);
        let board = &self.session.doc.board;
        assigned.len() != board.placements.len()
            || assigned.iter().any(|a| {
                board.placement(&a.reference).is_none_or(|p| {
                    p.footprint.name != a.footprint.name || p.nets != a.nets || p.value != a.value
                })
            })
    }

    fn pcb_toolbar(&mut self, ui: &mut egui::Ui, empty: bool) {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let outdated = self.board_outdated();
            let update = egui::Button::new(self.t("pcb.update")).selected(outdated);
            if ui
                .add(update)
                .on_hover_text(self.t("pcb.update_hint"))
                .clicked()
            {
                self.pcb_update();
            }
            if ui
                .add_enabled(!empty, egui::Button::new(self.t("pcb.arrange")))
                .on_hover_text(self.t("pcb.arrange_hint"))
                .clicked()
            {
                self.exec("pcb.arrange", json!({}));
                self.pcb.view = None;
            }
            // Board size, committed when the drag or typing ends.
            if let Some(bounds) = self.session.doc.board.outline_bounds() {
                ui.separator();
                let size = (
                    (bounds.max.x.0 - bounds.min.x.0) as f64 / 1e6,
                    (bounds.max.y.0 - bounds.min.y.0) as f64 / 1e6,
                );
                let (mut w, mut h) = self.pcb.size_edit.unwrap_or(size);
                let hint = self.t("pcb.board_size_hint");
                ui.label(self.t("pcb.board_size")).on_hover_text(&hint);
                let field = |ui: &mut egui::Ui, v: &mut f64| {
                    ui.add(
                        egui::DragValue::new(v)
                            .range(1.0..=1000.0)
                            .speed(0.5)
                            .max_decimals(2)
                            .suffix(" mm"),
                    )
                    .on_hover_text(&hint)
                };
                let rw = field(ui, &mut w);
                ui.label("×");
                let rh = field(ui, &mut h);
                if (rw.changed() || rh.changed()) && (w, h) != size {
                    self.pcb.size_edit = Some((w, h));
                }
                let done = |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                if (done(&rw) || done(&rh))
                    && let Some((w, h)) = self.pcb.size_edit.take()
                {
                    self.exec(
                        "pcb.set_outline",
                        json!({
                            "width": w,
                            "height": h,
                            "x": bounds.min.x.0 as f64 / 1e6,
                            "y": bounds.min.y.0 as f64 / 1e6,
                        }),
                    );
                }
            }
            ui.separator();
            ui.label(self.t("pcb.grid"));
            let current = self.pcb_grid();
            egui::ComboBox::from_id_salt("pcb_grid")
                .selected_text(format!("{current} mm"))
                .width(84.0)
                .show_ui(ui, |ui| {
                    for (i, g) in PCB_GRIDS.iter().enumerate() {
                        ui.selectable_value(&mut self.pcb.grid, i, format!("{g} mm"));
                    }
                });
            if ui.button(self.t("pcb.fit")).clicked() {
                self.pcb.view = None;
            }
            ui.separator();
            if ui
                .add_enabled(!empty, egui::Button::new(self.t("pcb.drc")))
                .on_hover_text(self.t("pcb.drc_hint"))
                .clicked()
            {
                self.pcb_check();
            }
        });
        self.pcb_route_bar(ui, empty);
    }

    fn route_layer(&self) -> Layer {
        if self.pcb.top {
            Layer::TopCopper
        } else {
            Layer::BottomCopper
        }
    }

    fn route_width(&self) -> f64 {
        self.pcb
            .width
            .unwrap_or_else(|| self.session.doc.board.routing.width.to_mm())
    }

    /// The design-rule check of the board as it is now (run again only
    /// when the board changed).
    fn pcb_drc(&mut self) -> Vec<Violation> {
        let board = &self.session.doc.board;
        if let Some((b, found)) = &self.pcb.drc
            && b == board
        {
            return found.clone();
        }
        let found = run_drc(board, &board.rules);
        self.pcb.drc = Some((board.clone(), found.clone()));
        found
    }

    /// Tools, layer and width for traces, routing and the rule check.
    fn pcb_route_bar(&mut self, ui: &mut egui::Ui, empty: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(6.0);
            let tools = [
                (PcbTool::Select, "pcb.tool.select", "pcb.tool.select_hint"),
                (PcbTool::Route, "pcb.tool.route", "pcb.tool.route_hint"),
            ];
            for (tool, key, hint) in tools {
                let b = egui::Button::new(self.t(key)).selected(self.pcb.tool == tool);
                if ui
                    .add_enabled(!empty, b)
                    .on_hover_text(self.t(hint))
                    .clicked()
                {
                    self.set_pcb_tool(tool);
                }
            }
            ui.separator();
            ui.label(self.t("pcb.layer"));
            let mut top = self.pcb.top;
            let name = |t: bool| {
                if t {
                    "pcb.layer.top"
                } else {
                    "pcb.layer.bottom"
                }
            };
            egui::ComboBox::from_id_salt("pcb_layer")
                .selected_text(self.t(name(top)))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for t in [false, true] {
                        ui.selectable_value(&mut top, t, self.tr.t(name(t)));
                    }
                });
            if top != self.pcb.top {
                self.switch_route_layer();
            }
            ui.label(self.t("pcb.width"));
            let board_w = self.session.doc.board.routing.width.to_mm();
            let shown = format!("{} mm", self.pcb.width.unwrap_or(board_w));
            let mut width = self.pcb.width;
            egui::ComboBox::from_id_salt("pcb_width")
                .selected_text(shown)
                .width(70.0)
                .show_ui(ui, |ui| {
                    let label = self
                        .tr
                        .tf("pcb.width_board", &[("mm", &format!("{board_w}"))]);
                    ui.selectable_value(&mut width, None, label);
                    for w in TRACE_WIDTHS {
                        ui.selectable_value(&mut width, Some(w), format!("{w} mm"));
                    }
                });
            self.pcb.width = width;
            ui.separator();
            let board = &self.session.doc.board;
            let open = !ratsnest(board).is_empty();
            let copper = !board.traces.is_empty() || !board.vias.is_empty();
            if ui
                .add_enabled(!empty && open, egui::Button::new(self.t("pcb.autoroute")))
                .on_hover_text(self.t("pcb.autoroute_hint"))
                .clicked()
            {
                self.pcb_autoroute();
            }
            if ui
                .add_enabled(copper, egui::Button::new(self.t("pcb.unroute")))
                .on_hover_text(self.t("pcb.unroute_hint"))
                .clicked()
            {
                self.pcb.pick = None;
                self.exec("pcb.unroute", json!({}));
            }
            ui.separator();
            self.pour_menu(ui, empty);
        });
    }

    /// Copper pour: add one for a net on the current layer, or remove
    /// them all. Ground comes first.
    fn pour_menu(&mut self, ui: &mut egui::Ui, empty: bool) {
        let board = &self.session.doc.board;
        let mut nets: Vec<String> = board
            .placements
            .iter()
            .flat_map(|q| q.nets.values().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        nets.sort_by_key(|n| n != "0");
        let pours = board.pours.len();
        let layer = if self.pcb.top {
            "pcb.layer.top"
        } else {
            "pcb.layer.bottom"
        };
        let mut add = None;
        let mut remove = false;
        ui.add_enabled_ui(!empty && board.outline.len() >= 3, |ui| {
            ui.menu_button(self.t("pcb.pour"), |ui| {
                let head = self.tr.tf("pcb.pour_on", &[("layer", &self.t(layer))]);
                ui.label(egui::RichText::new(head).small());
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for net in &nets {
                            let label = if net == "0" {
                                self.t("pcb.pour_ground")
                            } else {
                                net.clone()
                            };
                            if ui.button(label).clicked() {
                                add = Some(net.clone());
                                ui.close();
                            }
                        }
                    });
                ui.separator();
                let b = egui::Button::new(self.t("pcb.pour_remove"));
                if ui.add_enabled(pours > 0, b).clicked() {
                    remove = true;
                    ui.close();
                }
            })
            .response
            .on_hover_text(self.t("pcb.pour_hint"));
        });
        if let Some(net) = add {
            let layer = if self.pcb.top { "top" } else { "bottom" };
            let params = json!({ "net": net, "layer": layer });
            if let Some(out) = self.exec("pcb.add_pour", params) {
                let shown = if net == "0" {
                    self.t("pcb.pour_ground")
                } else {
                    net
                };
                let text = self.tr.tf(
                    "pcb.pour_done",
                    &[
                        ("net", &shown),
                        ("area", &format!("{}", field(&out, "area_mm2"))),
                        ("pieces", &format!("{}", field(&out, "pieces"))),
                    ],
                );
                self.log_line(true, text);
            }
        }
        if remove {
            self.exec("pcb.remove_pour", json!({}));
        }
    }

    fn set_pcb_tool(&mut self, tool: PcbTool) {
        self.pcb.tool = tool;
        self.pcb.draft = None;
        self.pcb.pick = None;
        self.pcb.drag = None;
    }

    /// Changes the routing layer. A trace being drawn is laid down so far,
    /// a via joins it to the other layer, and it goes on from there.
    fn switch_route_layer(&mut self) {
        if let Some(d) = self.pcb.draft.clone()
            && d.points.len() >= 2
            && let Some(&last) = d.points.last()
        {
            if !self.finish_route(&d) {
                return;
            }
            let via = self.exec(
                "pcb.add_via",
                json!({ "x": last.0, "y": last.1, "net": d.net }),
            );
            self.pcb.draft = via.map(|_| RouteDraft {
                net: d.net,
                points: vec![last],
            });
        }
        self.pcb.top = !self.pcb.top;
    }

    /// Lays down a drawn trace; `false` if the command refused it.
    fn finish_route(&mut self, d: &RouteDraft) -> bool {
        let mut params = json!({
            "points": d.points.iter().map(|p| [p.0, p.1]).collect::<Vec<_>>(),
            "layer": if self.pcb.top { "top" } else { "bottom" },
            "net": d.net,
        });
        if let (Some(w), Some(obj)) = (self.pcb.width, params.as_object_mut()) {
            obj.insert("width".into(), json!(w));
        }
        let done = self.exec("pcb.route_trace", params).is_some();
        self.pcb.draft = None;
        done
    }

    fn pcb_autoroute(&mut self) {
        let mut params = json!({});
        if let (Some(w), Some(obj)) = (self.pcb.width, params.as_object_mut()) {
            obj.insert("width".into(), json!(w));
        }
        if let Some(out) = self.exec("pcb.autoroute", params) {
            let count = |k: &str| field(&out, k).as_array().map_or(0, Vec::len);
            let text = self.tr.tf(
                "pcb.autoroute_done",
                &[
                    ("routed", &count("routed").to_string()),
                    ("failed", &count("failed").to_string()),
                ],
            );
            self.log_line(count("failed") == 0, text);
            for f in field(&out, "failed").as_array().into_iter().flatten() {
                let s = |k: &str| field(f, k).as_str().unwrap_or_default().to_owned();
                let text = self.tr.tf(
                    "pcb.autoroute_failed",
                    &[("net", &s("net")), ("from", &s("from")), ("to", &s("to"))],
                );
                self.log_line(false, text);
            }
        }
    }

    /// Runs the design-rule check and lists what it found in the console.
    fn pcb_check(&mut self) {
        let Some(out) = self.exec("verify.drc", json!({})) else {
            return;
        };
        let found = field(&out, "violations")
            .as_array()
            .cloned()
            .unwrap_or_default();
        let unrouted = field(&out, "unrouted").as_u64().unwrap_or(0);
        let text = self.tr.tf(
            "pcb.drc_done",
            &[
                ("count", &found.len().to_string()),
                ("open", &unrouted.to_string()),
            ],
        );
        self.log_line(found.is_empty() && unrouted == 0, text);
        for v in found.iter().take(50) {
            let rule = field(v, "rule").as_str().unwrap_or_default();
            let text = format!(
                "{}: {}",
                self.tr.t(&format!("drc.rule.{rule}")),
                field(v, "message").as_str().unwrap_or_default()
            );
            self.log_line(false, text);
        }
    }

    fn pcb_update(&mut self) {
        let fresh = self.session.doc.board.placements.is_empty();
        if let Some(out) = self.exec("pcb.update_from_schematic", json!({})) {
            for p in field(&out, "problems").as_array().into_iter().flatten() {
                let text = format!(
                    "{}: {}",
                    field(p, "ref").as_str().unwrap_or_default(),
                    field(p, "error").as_str().unwrap_or_default()
                );
                self.log_line(false, text);
            }
        }
        if fresh {
            self.pcb.view = None;
        }
    }

    pub(super) fn pcb(&mut self, ui: &mut egui::Ui) {
        let empty = self.session.doc.board.placements.is_empty();
        self.pcb_toolbar(ui, empty);
        let (rect, resp) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let pcb = self.pal().pcb;
        p.rect_filled(rect, 0.0, pcb.bg);
        if empty && self.session.doc.board.outline.is_empty() {
            p.text(
                rect.center() - vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                self.t("pcb.empty"),
                FontId::proportional(16.0),
                pcb.text,
            );
            p.text(
                rect.center() + vec2(0.0, 12.0),
                Align2::CENTER_CENTER,
                self.t("pcb.empty_hint"),
                FontId::proportional(13.0),
                pcb.text.gamma_multiply(0.7),
            );
            self.pcb.cursor = None;
            return;
        }
        let mut view = self
            .pcb
            .view
            .unwrap_or_else(|| View::fit_rect(rect, world_of(&self.session.doc.board)));
        if let Some(at) = resp.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (scroll * 0.002).exp();
            if (factor - 1.0).abs() > 1e-4 {
                view = view.zoomed(at, factor);
                self.pcb.view = Some(view);
            }
        }
        if resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
        {
            view.origin += resp.drag_delta();
            self.pcb.view = Some(view);
        }
        let grid = self.pcb_grid();
        self.pcb.cursor = resp.hover_pos().map(|at| {
            let (x, y) = board_at(&view, at);
            (snap(x, grid), snap(y, grid))
        });

        // --- interaction: every change is a `pcb.*` command ---
        let typing = ui.ctx().egui_wants_keyboard_input();
        let tool = self.pcb.tool;
        let active = self.route_layer();
        if tool == PcbTool::Route {
            self.route_clicks(&resp, &view, grid);
        } else if resp.double_clicked() {
            self.route_airwire(&resp, &view, None);
        }
        if tool == PcbTool::Select
            && resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
            && let Some(r) = hit(&self.session.doc.board, &view, at)
            && let Some(part) = self.session.doc.board.placement(&r)
        {
            let (x, y) = board_at(&view, at);
            let origin = (part.at.x.to_mm(), part.at.y.to_mm());
            self.selection = Selection::of([r.clone()]);
            self.pcb.drag = Some(PcbDrag {
                reference: r,
                grab: (x - origin.0, y - origin.1),
                target: origin,
                moved: false,
            });
        }
        if let (Some(d), Some(at)) = (self.pcb.drag.as_mut(), resp.interact_pointer_pos()) {
            let (x, y) = board_at(&view, at);
            let target = (snap(x - d.grab.0, grid), snap(y - d.grab.1, grid));
            if target != d.target {
                d.target = target;
                d.moved = true;
            }
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary)
            && let Some(d) = self.pcb.drag.take()
            && d.moved
        {
            self.exec(
                "pcb.place",
                json!({ "ref": d.reference, "x": d.target.0, "y": d.target.1 }),
            );
        }
        if tool == PcbTool::Select
            && resp.clicked()
            && !resp.double_clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            let xy = board_at(&view, at);
            let tol = 3.0 / f64::from(view.scale.max(1e-3));
            self.pcb.pick = pick_at(&self.session.doc.board, xy, active, tol);
            self.selection = if self.pcb.pick.is_some() {
                None
            } else {
                hit(&self.session.doc.board, &view, at).and_then(|r| Selection::of([r]))
            };
        }
        if resp.hovered() && !typing {
            self.pcb_keys(ui, grid);
        }
        // A pick whose trace or via is gone (undo, delete) is dropped.
        let b = &self.session.doc.board;
        self.pcb.pick = self.pcb.pick.filter(|k| match *k {
            PcbPick::Trace(i) => i < b.traces.len(),
            PcbPick::Via(i) => i < b.vias.len(),
        });

        // --- painting ---
        let board = {
            let mut b = self.session.doc.board.clone();
            if let Some(d) = &self.pcb.drag
                && let Some(part) = b.placement_mut(&d.reference)
                && let (Ok(x), Ok(y)) = (
                    cc_math::units::Nm::from_mm(d.target.0),
                    cc_math::units::Nm::from_mm(d.target.1),
                )
            {
                part.at = Point::new(x, y);
            }
            b
        };
        if board.outline.len() >= 3 {
            let pts: Vec<Pos2> = board.outline.iter().map(|q| screen(&view, *q)).collect();
            p.add(egui::Shape::convex_polygon(
                pts.clone(),
                pcb.board,
                Stroke::NONE,
            ));
            let mut closed = pts;
            if let Some(first) = closed.first().copied() {
                closed.push(first);
            }
            p.add(egui::Shape::line(closed, Stroke::new(2.0, pcb.edge)));
        }
        self.paint_pcb_grid(&p, &pcb, &view, rect, grid);
        paint_pours(&p, &pcb, &view, &board, active);
        paint_traces(&p, &pcb, &view, &board, active, self.pcb.pick);
        let checks = placement_checks(&board);
        let flagged: BTreeSet<&str> = checks
            .iter()
            .flat_map(|v| v.items.iter().map(String::as_str))
            .collect();
        let selected = self.pcb_selected();
        // Bottom side first, as seen from the top.
        for bottom in [true, false] {
            for part in board.placements.iter().filter(|q| q.is_bottom() == bottom) {
                paint_part(
                    &p,
                    &pcb,
                    &view,
                    part,
                    selected.as_deref() == Some(part.reference.as_str()),
                    flagged.contains(part.reference.as_str()),
                );
            }
        }
        for w in ratsnest(&board) {
            p.line_segment(
                [screen(&view, w.a), screen(&view, w.b)],
                Stroke::new(1.0, pcb.ratsnest),
            );
        }
        if self.pcb.drag.is_none() {
            let found = self.pcb_drc();
            paint_markers(&p, &pcb, &view, &found);
            if let Some(at) = resp.hover_pos()
                && let Some(v) = found
                    .iter()
                    .find(|v| v.at.is_some_and(|q| screen(&view, q).distance(at) <= 8.0))
            {
                let text = format!(
                    "{}: {}",
                    self.tr.t(&format!("drc.rule.{}", v.rule)),
                    v.message
                );
                let _ = resp.clone().on_hover_text_at_pointer(text);
            }
        }
        self.paint_draft(&p, &pcb, &view, resp.hover_pos(), grid);
    }

    /// The trace being drawn, up to the cursor.
    fn paint_draft(
        &self,
        p: &egui::Painter,
        pcb: &PcbPalette,
        view: &View,
        hover: Option<Pos2>,
        grid: f64,
    ) {
        let Some(d) = &self.pcb.draft else {
            return;
        };
        let mut pts = d.points.clone();
        if let (Some(at), Some(&last)) = (hover, d.points.last()) {
            let target = self.route_target(d, view, at, grid);
            pts.extend(elbow(last, target));
        }
        let screen_pts: Vec<Pos2> = pts
            .iter()
            .filter_map(|q| nm_point(*q).map(|q| screen(view, q)))
            .collect();
        let colour = layer_colour(pcb, self.route_layer()).gamma_multiply(0.8);
        paint_track(p, view, &screen_pts, self.route_width() as f32, colour);
        if screen_pts.len() >= 2 {
            p.add(egui::Shape::line(screen_pts, Stroke::new(1.0, pcb.select)));
        }
    }

    /// Where a click at `at` would put the next corner: the centre of a
    /// pad of the trace's net under the cursor, else the grid point.
    fn route_target(&self, d: &RouteDraft, view: &View, at: Pos2, grid: f64) -> (f64, f64) {
        let raw = board_at(view, at);
        let board = &self.session.doc.board;
        copper_at(board, raw, layer_bit(self.route_layer()), 0.0)
            .filter(|c| c.net.as_deref() == Some(d.net.as_str()))
            .and_then(|c| pad_centre(board, &c))
            .unwrap_or((snap(raw.0, grid), snap(raw.1, grid)))
    }

    /// Clicks of the route tool: the first on copper with a net starts a
    /// trace, the next ones add corners, one on copper of the same net
    /// ends it; a double click ends it where it is.
    fn route_clicks(&mut self, resp: &egui::Response, view: &View, grid: f64) {
        if resp.double_clicked() {
            match self.pcb.draft.clone() {
                Some(d) if d.points.len() >= 2 => {
                    self.finish_route(&d);
                }
                Some(_) => {}
                None => self.route_airwire(resp, view, Some(self.route_layer())),
            }
            return;
        }
        if !resp.clicked() {
            return;
        }
        let Some(at) = resp.interact_pointer_pos() else {
            return;
        };
        let raw = board_at(view, at);
        let snapped = (snap(raw.0, grid), snap(raw.1, grid));
        let board = &self.session.doc.board;
        let under = copper_at(board, raw, layer_bit(self.route_layer()), 0.0);
        let centre = under.as_ref().and_then(|c| pad_centre(board, c));
        match (self.pcb.draft.clone(), under) {
            (None, Some(c)) => match c.net {
                Some(net) => {
                    self.pcb.draft = Some(RouteDraft {
                        net,
                        points: vec![centre.unwrap_or(snapped)],
                    });
                }
                None => self.log_line(false, self.t("pcb.route_no_net")),
            },
            (None, None) => self.log_line(false, self.t("pcb.route_start")),
            (Some(mut d), under) => {
                let Some(&last) = d.points.last() else {
                    self.pcb.draft = None;
                    return;
                };
                let net = under.as_ref().and_then(|c| c.net.clone());
                if let Some(n) = net.as_ref().filter(|n| **n != d.net) {
                    let text = self.tr.tf("pcb.route_other_net", &[("net", n)]);
                    self.log_line(false, text);
                    return;
                }
                let end = centre.unwrap_or(snapped);
                if end == last {
                    return;
                }
                d.points.extend(elbow(last, end));
                if net.is_some()
                    && !(d.points.len() == 2 && centre.is_some() && Some(&end) == d.points.first())
                {
                    self.finish_route(&d);
                } else {
                    self.pcb.draft = Some(d);
                }
            }
        }
    }

    /// A double click on an airwire routes that connection.
    fn route_airwire(&mut self, resp: &egui::Response, view: &View, layer: Option<Layer>) {
        let Some(at) = resp.interact_pointer_pos() else {
            return;
        };
        let wires = ratsnest(&self.session.doc.board);
        let Some(w) = airwire_at(&wires, view, at, 6.0) else {
            return;
        };
        let mut params = json!({
            "from": format!("{}.{}", w.from.0, w.from.1),
            "to": format!("{}.{}", w.to.0, w.to.1),
        });
        if let Some(obj) = params.as_object_mut() {
            if let Some(l) = layer {
                let name = if l == Layer::TopCopper {
                    "top"
                } else {
                    "bottom"
                };
                obj.insert("layer".into(), json!(name));
            }
            if let Some(wd) = self.pcb.width {
                obj.insert("width".into(), json!(wd));
            }
        }
        self.exec("pcb.route_connection", params);
    }

    /// Design-rule violations on the board, for the status bar.
    pub(super) fn pcb_violations(&self) -> Option<String> {
        let (_, found) = self.pcb.drc.as_ref()?;
        (!found.is_empty()).then(|| {
            self.tr
                .tf("pcb.violations", &[("count", &found.len().to_string())])
        })
    }

    /// The status-bar hint for the tool in use.
    pub(super) fn pcb_hint(&self) -> String {
        match (&self.pcb.tool, &self.pcb.draft) {
            (PcbTool::Route, Some(d)) => self.tr.tf("pcb.route_drawing", &[("net", &d.net)]),
            (PcbTool::Route, None) => self.t("pcb.route_hint"),
            (PcbTool::Select, _) => self.t("pcb.hint"),
        }
    }

    /// W switches between selecting and drawing traces, L changes the
    /// layer; while drawing, Backspace takes back a corner and Esc drops
    /// the trace. Delete removes the picked trace or via. R turns the
    /// selected part, F flips it to the other side, arrows move it by one
    /// grid step, Esc lets go.
    fn pcb_keys(&mut self, ui: &egui::Ui, grid: f64) {
        use egui::Key;
        let pressed = |k: Key| ui.input(|i| i.key_pressed(k));
        if pressed(Key::W) {
            let next = match self.pcb.tool {
                PcbTool::Select => PcbTool::Route,
                PcbTool::Route => PcbTool::Select,
            };
            self.set_pcb_tool(next);
            return;
        }
        if pressed(Key::L) {
            self.switch_route_layer();
            return;
        }
        if self.pcb.tool == PcbTool::Route {
            if pressed(Key::Escape) {
                if self.pcb.draft.take().is_none() {
                    self.set_pcb_tool(PcbTool::Select);
                }
            } else if pressed(Key::Backspace)
                && let Some(d) = &mut self.pcb.draft
            {
                d.points.pop();
                if d.points.is_empty() {
                    self.pcb.draft = None;
                }
            }
            return;
        }
        if let Some(k) = self.pcb.pick
            && (pressed(Key::Delete) || pressed(Key::Backspace))
        {
            let params = match k {
                PcbPick::Trace(i) => json!({ "traces": [i] }),
                PcbPick::Via(i) => json!({ "vias": [i] }),
            };
            self.pcb.pick = None;
            self.exec("pcb.delete", params);
            return;
        }
        if pressed(Key::Escape) {
            self.pcb.drag = None;
            self.pcb.pick = None;
            self.selection = None;
            return;
        }
        let Some(r) = self.pcb_selected() else {
            return;
        };
        let Some(part) = self.session.doc.board.placement(&r) else {
            return;
        };
        let (rotation, bottom) = (part.rotation, part.is_bottom());
        if ui.input(|i| i.key_pressed(Key::R)) {
            self.exec(
                "pcb.place",
                json!({ "ref": r, "rotation": (rotation + 90) % 360 }),
            );
        }
        if ui.input(|i| i.key_pressed(Key::F)) {
            let side = if bottom { "top" } else { "bottom" };
            self.exec("pcb.place", json!({ "ref": r, "side": side }));
        }
        let step = ui.input(|i| {
            let mut d = (0.0, 0.0);
            if i.key_pressed(Key::ArrowLeft) {
                d.0 -= grid;
            }
            if i.key_pressed(Key::ArrowRight) {
                d.0 += grid;
            }
            if i.key_pressed(Key::ArrowUp) {
                d.1 += grid;
            }
            if i.key_pressed(Key::ArrowDown) {
                d.1 -= grid;
            }
            d
        });
        if step != (0.0, 0.0) {
            self.exec(
                "pcb.move",
                json!({ "refs": [r], "dx": step.0, "dy": step.1 }),
            );
        }
    }

    /// Grid lines at the placement grid, or a multiple of it when that
    /// would be too dense.
    fn paint_pcb_grid(
        &self,
        p: &egui::Painter,
        pcb: &PcbPalette,
        view: &View,
        rect: Rect,
        grid: f64,
    ) {
        let mut step = grid as f32;
        for k in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0] {
            step = grid as f32 * k;
            if step * view.scale >= 14.0 {
                break;
            }
        }
        if step * view.scale < 14.0 {
            return;
        }
        let (x0, y0) = view.to_world(rect.left_top());
        let (x1, y1) = view.to_world(rect.right_bottom());
        let stroke = Stroke::new(1.0, pcb.grid.gamma_multiply(0.6));
        let mut x = (x0 / step).floor() * step;
        let mut n = 0;
        while x <= x1 && n < 600 {
            let sx = view.to_screen(x, 0.0).x;
            p.line_segment(
                [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
                stroke,
            );
            x += step;
            n += 1;
        }
        let mut y = (y0 / step).floor() * step;
        n = 0;
        while y <= y1 && n < 600 {
            let sy = view.to_screen(0.0, y).y;
            p.line_segment(
                [Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
                stroke,
            );
            y += step;
            n += 1;
        }
    }

    /// Parts, nets and connections still to make, for the status bar.
    pub(super) fn pcb_summary(&self) -> String {
        let board = &self.session.doc.board;
        let wires = ratsnest(board);
        let nets: BTreeSet<&String> = board
            .placements
            .iter()
            .flat_map(|p| p.nets.values())
            .collect();
        // `+ 0.0` turns the empty sum's −0 into 0.
        let length: f64 = wires.iter().map(|w| w.length()).sum::<f64>() / 1e6 + 0.0;
        let mut text = self.tr.tf(
            "pcb.status",
            &[
                ("parts", &board.placements.len().to_string()),
                ("nets", &nets.len().to_string()),
                ("open", &wires.len().to_string()),
                ("length", &format!("{length:.0}")),
            ],
        );
        if !board.traces.is_empty() || !board.vias.is_empty() {
            text.push_str(" · ");
            text.push_str(&self.tr.tf(
                "pcb.status_copper",
                &[
                    ("traces", &board.traces.len().to_string()),
                    ("vias", &board.vias.len().to_string()),
                ],
            ));
        }
        text
    }

    /// The selected part's place on the board, for the inspector.
    pub(super) fn board_place_text(&self, r: &str) -> Option<String> {
        let part = self.session.doc.board.placement(r)?;
        let side = if part.is_bottom() {
            self.t("pcb.side.bottom")
        } else {
            self.t("pcb.side.top")
        };
        Some(format!(
            "({:.2}, {:.2}) mm · {}° · {}",
            part.at.x.to_mm(),
            part.at.y.to_mm(),
            part.rotation,
            side
        ))
    }
}

/// The via or trace under `at` (mm) within `tol` mm: vias first, then
/// traces of the active layer, then of the other.
fn pick_at(board: &Board, at: (f64, f64), active: Layer, tol: f64) -> Option<PcbPick> {
    let p = nm_point(at)?.to_f64();
    let dot = Shape::Capsule { a: p, b: p, r: 0.0 };
    let near = |c: &&Copper| gap(&c.shape, &dot).0 <= tol * 1e6;
    let items = copper(board);
    let rank = |c: &Copper| match c.part {
        Part::Via(_) => 0,
        Part::Trace { .. } if c.layers & layer_bit(active) != 0 => 1,
        _ => 2,
    };
    items
        .iter()
        .filter(near)
        .filter(|c| !matches!(c.part, Part::Pad { .. } | Part::Pour { .. }))
        .min_by_key(|c| rank(c))
        .and_then(|c| match c.part {
            Part::Via(i) => Some(PcbPick::Via(i)),
            Part::Trace { trace, .. } => Some(PcbPick::Trace(trace)),
            Part::Pad { .. } | Part::Pour { .. } => None,
        })
}

/// A part's footprint choices for the inspector: `(value, label)` with
/// `default` and the empty name (off the board) first.
pub(super) fn footprint_choices(
    app: &CircuitCraftApp,
    c: &cc_doc::Component,
) -> Vec<(String, String)> {
    let sch = &app.session.doc.schematic;
    let mut out = Vec::new();
    match cc_engine::pcb::default_footprint(c) {
        Some(d) => out.push((
            "default".to_owned(),
            app.tr.tf("inspector.footprint_default", &[("name", d)]),
        )),
        None => out.push(("default".to_owned(), app.t("inspector.footprint_none"))),
    }
    if cc_engine::pcb::default_footprint(c).is_some() {
        out.push((String::new(), app.t("inspector.footprint_none")));
    }
    for name in cc_engine::pcb::compatible(sch, c) {
        out.push((name.clone(), name));
    }
    out
}

/// The JSON a footprint choice sends.
pub(super) fn footprint_params(r: &str, choice: &str) -> Value {
    json!({ "ref": r, "footprint": choice })
}
