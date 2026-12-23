//! The board editor: the outline, parts with pads and silkscreen, the
//! ratsnest, and moving, turning and flipping parts. Every change is an
//! engine command (`pcb.*`); what is drawn comes from the document's
//! exact board model.

use super::{CircuitCraftApp, Selection, field};
use crate::editor::View;
use crate::theme::PcbPalette;
use cc_math::geom::{Point, Rect as BoardRect};
use cc_pcb_geom::board::{Board, Placement};
use cc_pcb_geom::drc::placement_checks;
use cc_pcb_geom::footprint::{PadShape, Silk};
use cc_pcb_geom::ratsnest::ratsnest;
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, vec2};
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

/// Board editor state kept between frames.
#[derive(Debug, Clone, Default)]
pub(super) struct PcbState {
    pub view: Option<View>,
    pub drag: Option<PcbDrag>,
    pub cursor: Option<(f64, f64)>,
    pub grid: usize,
    /// Board size being typed or dragged, committed when done.
    pub size_edit: Option<(f64, f64)>,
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
            let board = &self.session.doc.board;
            let problems = placement_checks(board).len();
            if problems > 0 {
                ui.separator();
                ui.label(
                    egui::RichText::new(
                        self.tr
                            .tf("pcb.problems", &[("count", &problems.to_string())]),
                    )
                    .small()
                    .color(self.pal().error),
                );
            }
        });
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
        if resp.drag_started_by(egui::PointerButton::Primary)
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
        if resp.clicked() {
            self.selection = resp
                .interact_pointer_pos()
                .and_then(|at| hit(&self.session.doc.board, &view, at))
                .and_then(|r| Selection::of([r]));
        }
        if resp.hovered() && !typing {
            self.pcb_keys(ui, grid);
        }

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
    }

    /// R turns the selected part, F flips it to the other side, arrows
    /// move it by one grid step, Esc lets go.
    fn pcb_keys(&mut self, ui: &egui::Ui, grid: f64) {
        use egui::Key;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.pcb.drag = None;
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
        let length: f64 = wires.iter().map(|w| w.length()).sum::<f64>() / 1e6;
        self.tr.tf(
            "pcb.status",
            &[
                ("parts", &board.placements.len().to_string()),
                ("nets", &nets.len().to_string()),
                ("open", &wires.len().to_string()),
                ("length", &format!("{length:.0}")),
            ],
        )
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
