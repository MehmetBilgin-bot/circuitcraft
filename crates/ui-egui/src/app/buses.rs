//! Buses in the schematic tab: the drawing tool, wires that end on a bus,
//! reshaping one by its points, and what the inspector shows of buses,
//! their entries and the wires between them.
//!
//! The tool collects points and hands them to `schematic.add_bus`; a wire
//! from a pin to a bus becomes `schematic.connect_bus`, which places the
//! bus entry.

use super::{CircuitCraftApp, Drag, Selection, Tab, corners_json, field};
use crate::editor::{self, View};
use cc_doc::schematic::bus_lines;
use cc_doc::{Component, ComponentKind, PinRef, Schematic};
use egui::{Pos2, Stroke, vec2};
use serde_json::{Value, json};

type Point = (f32, f32);

/// Most points of a bus (`schematic.add_bus`).
const MAX_POINTS: usize = cc_doc::schematic::MAX_CORNERS + 1;
/// Pins listed per line in the inspector.
const SHOWN_PINS: usize = 6;

/// A bus being drawn by clicks.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct BusTool {
    points: Vec<Point>,
    /// The bus pin it starts on.
    start: Option<PinRef>,
}

/// Adds `p` to `points`; a point in the middle of a straight run goes.
fn push(points: &mut Vec<Point>, p: Point) {
    if points.last() == Some(&p) {
        return;
    }
    if let [.., a, b] = points.as_slice() {
        let level = a.1 == b.1 && b.1 == p.1 && (b.0 - a.0) * (p.0 - b.0) > 0.0;
        let upright = a.0 == b.0 && b.0 == p.0 && (b.1 - a.1) * (p.1 - b.1) > 0.0;
        if level || upright {
            points.pop();
        }
    }
    points.push(p);
}

impl BusTool {
    /// The points of the bus once it also goes to `to`: level and upright
    /// stretches, arriving level at a pin (`pin`), as a block's pins are at
    /// its sides.
    fn path_to(&self, to: Point, pin: bool) -> Vec<Point> {
        let mut out = self.points.clone();
        if let Some(&(x, y)) = out.last()
            && x != to.0
            && y != to.1
        {
            if !pin {
                push(&mut out, (to.0, y));
            } else if self.start.is_some() && self.points.len() == 1 {
                let mid = ((x + to.0) * 0.5).round();
                push(&mut out, (mid, y));
                push(&mut out, (mid, to.1));
            } else {
                push(&mut out, (x, to.1));
            }
        }
        push(&mut out, to);
        out
    }
}

/// The bus pin (an end of a bus, a sheet block's bus) at `at`.
fn hit_bus_pin(sch: &Schematic, view: &View, at: Pos2) -> Option<(PinRef, Point)> {
    let pin = editor::hit_pin(sch, view, at, 9.0)?;
    sch.bus_at(&pin)?;
    let p = editor::pin_world(sch, &pin)?;
    Some((pin, p))
}

fn is_bus(sch: &Schematic, r: &str) -> bool {
    sch.components
        .get(r)
        .is_some_and(|c| c.kind == ComponentKind::Bus)
}

impl CircuitCraftApp {
    /// Arms the bus tool (`B`, or Bus in the library).
    pub(super) fn start_bus(&mut self) {
        self.bus_tool = Some(BusTool::default());
        self.placing = None;
        self.selection = None;
        self.drag = Drag::None;
        self.routing = None;
        self.tab = Tab::Schematic;
    }

    pub(super) fn stop_bus(&mut self) {
        self.bus_tool = None;
        self.frozen_view = None;
    }

    /// A click of the bus tool: the next point; on the last point again or
    /// on a bus pin the bus is done.
    pub(super) fn bus_click(&mut self, view: &View, at: Pos2) {
        let Some(mut tool) = self.bus_tool.take() else {
            return;
        };
        let hit = hit_bus_pin(self.sch(), view, at);
        let (point, pin) = match hit {
            Some((pin, p)) => (p, Some(pin)),
            None => (editor::snap(view.to_world(at)), None),
        };
        if tool.points.is_empty() {
            tool.points.push(point);
            tool.start = pin;
            self.bus_tool = Some(tool);
        } else if tool.points.last() == Some(&point) {
            self.finish_bus(tool, None);
        } else {
            let points = tool.path_to(point, pin.is_some());
            if points.len() <= MAX_POINTS {
                tool.points = points;
            }
            if pin.is_some() {
                self.finish_bus(tool, pin);
            } else {
                self.bus_tool = Some(tool);
            }
        }
    }

    /// Enter ends the bus at its last point, Backspace takes that point
    /// back, Esc or a right click (`cancel`) puts the tool down.
    pub(super) fn bus_keys(&mut self, ui: &egui::Ui, typing: bool, cancel: bool) {
        let pressed = |k| ui.input(|i| i.key_pressed(k));
        if cancel || pressed(egui::Key::Escape) {
            self.stop_bus();
        } else if typing {
        } else if pressed(egui::Key::Enter) {
            if let Some(tool) = self.bus_tool.take() {
                self.finish_bus(tool, None);
            }
        } else if pressed(egui::Key::Backspace)
            && let Some(tool) = &mut self.bus_tool
        {
            tool.points.pop();
            if tool.points.is_empty() {
                tool.start = None;
            }
        }
    }

    /// Draws the bus and selects it; one of a single point keeps the tool.
    fn finish_bus(&mut self, tool: BusTool, end: Option<PinRef>) {
        if tool.points.len() < 2 {
            self.bus_tool = Some(tool);
            return;
        }
        self.frozen_view = None;
        let mut params = json!({ "points": corners_json(&tool.points) });
        if let Some(o) = params.as_object_mut() {
            for (key, pin) in [("start", &tool.start), ("end", &end)] {
                if let Some(pin) = pin {
                    o.insert(key.to_owned(), json!(pin.to_string()));
                }
            }
        }
        if let Some(out) = self.exec("schematic.add_bus", params)
            && let Some(r) = field(&out, "ref").as_str()
        {
            self.selection = Some(Selection::Component(r.to_owned()));
        }
    }

    /// The bus being drawn, up to the pointer.
    pub(super) fn paint_bus_tool(&self, p: &egui::Painter, view: &View, at: Pos2) {
        let Some(tool) = &self.bus_tool else {
            return;
        };
        let pal = self.pal();
        let (to, on_pin) = match hit_bus_pin(self.sch(), view, at) {
            Some((_, q)) => (q, true),
            None => (editor::snap(view.to_world(at)), false),
        };
        let line: Vec<Pos2> = tool
            .path_to(to, on_pin)
            .into_iter()
            .map(|(x, y)| view.to_screen(x, y))
            .collect();
        if let [only] = line.as_slice() {
            p.circle_filled(*only, 4.0, pal.select);
        }
        p.add(egui::Shape::line(
            line,
            Stroke::new(bus_px(view.scale), pal.select),
        ));
        self.paint_points(p, view, &tool.points);
    }

    /// Square handles on `points`.
    pub(super) fn paint_points(&self, p: &egui::Painter, view: &View, points: &[Point]) {
        for &(x, y) in points {
            let r = egui::Rect::from_center_size(view.to_screen(x, y), vec2(8.0, 8.0));
            p.rect_filled(r, 1.0, self.pal().select);
        }
    }

    /// Joins two pins the user drew a wire between. A wire from an ordinary
    /// pin to an end of a bus goes to one of its lines.
    pub(super) fn connect_pins(&mut self, from: PinRef, to: PinRef, corners: Vec<Point>) {
        let sch = self.sch();
        let bus = |p: &PinRef| sch.bus_at(p).is_some() && is_bus(sch, &p.component);
        let (a, b) = (sch.bus_at(&from).is_some(), sch.bus_at(&to).is_some());
        if !a && bus(&to) {
            if let Some(at) = editor::pin_world(sch, &to) {
                self.connect_to_bus(&from, &to.component, at, &corners);
            }
        } else if !b && bus(&from) {
            if let Some(at) = editor::pin_world(sch, &from) {
                let back: Vec<Point> = corners.into_iter().rev().collect();
                self.connect_to_bus(&to, &from.component, at, &back);
            }
        } else {
            self.exec(
                "schematic.connect",
                json!({
                    "a": from.to_string(),
                    "b": to.to_string(),
                    "corners": corners_json(&corners),
                }),
            );
        }
    }

    /// Wires `pin` to bus `bus` at `at` and selects the new entry, so its
    /// line can be picked in the inspector.
    pub(super) fn connect_to_bus(&mut self, pin: &PinRef, bus: &str, at: Point, bends: &[Point]) {
        let params = json!({
            "bus": bus,
            "pins": [pin.to_string()],
            "at": [at.0, at.1],
            "corners": corners_json(bends),
        });
        let entry = self.exec("schematic.connect_bus", params).and_then(|out| {
            let first = field(&out, "connected").as_array()?.first()?.clone();
            field(&first, "entry").as_str().map(str::to_owned)
        });
        if let Some(entry) = entry {
            self.selection = Some(Selection::Component(entry));
        }
    }

    /// The selected bus, if just one bus is selected.
    pub(super) fn selected_bus(&self) -> Option<&Component> {
        let Some(Selection::Component(r)) = &self.selection else {
            return None;
        };
        self.sch()
            .components
            .get(r)
            .filter(|c| c.kind == ComponentKind::Bus)
    }

    /// A double click on the selected bus: a bend under it goes, on a
    /// straight stretch a new one appears. Returns whether it hit the bus.
    pub(super) fn bus_double_click(&mut self, view: &View, at: Pos2) -> bool {
        let Some(c) = self.selected_bus() else {
            return false;
        };
        let bus = c.reference.clone();
        let mut points = c.bus_points();
        if let Some(i) = editor::hit_corner(view, &points, at, 7.0) {
            // The ends stay: they are its pins.
            if i == 0 || i + 1 >= points.len() {
                return false;
            }
            points.remove(i);
        } else {
            match editor::hit_bus(self.sch(), view, at) {
                Some((r, p)) if r == bus && points.len() < MAX_POINTS && !points.contains(&p) => {
                    let i = editor::stretch_at(&points, p) + 1;
                    points.insert(i.min(points.len()), p);
                }
                _ => return false,
            }
        }
        self.exec(
            "schematic.shape_bus",
            json!({ "bus": bus, "points": corners_json(&points) }),
        );
        true
    }

    /// What goes with the parts `refs` when they are dragged: the entries
    /// of the buses among them.
    pub(super) fn with_entries(&self, refs: &[String]) -> Vec<String> {
        let sch = self.sch();
        let mut out = refs.to_vec();
        for c in refs.iter().filter_map(|r| sch.components.get(r)) {
            if c.kind == ComponentKind::Bus {
                out.extend(sch.entries_on(c).iter().map(|e| e.reference.clone()));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Value of a new bus entry at `at` turned by `rotation`: the next line
    /// of the bus it sits on.
    pub(super) fn line_for_entry(&self, at: Point, rotation: u16) -> Option<String> {
        let mut entry = self.sch().clone();
        let r = entry
            .add_component(ComponentKind::BusEntry, None, Some("X".into()), None)
            .ok()?;
        entry.move_component(&r, at).ok()?;
        entry.rotate_component(&r, rotation).ok()?;
        let bus = entry.bus_of_entry(entry.components.get(&r)?)?;
        cc_engine::bus::next_line(self.sch(), self.sch().components.get(&bus.reference)?)
    }

    /// Inspector rows of a bus: its name.
    pub(super) fn bus_rows(&mut self, ui: &mut egui::Ui, c: &Component) {
        ui.label(self.t("bus.name"));
        let help = self.t("bus.name_help");
        let resp = ui
            .add(egui::TextEdit::singleline(&mut self.edit.value).desired_width(150.0))
            .on_hover_text(help);
        if resp.lost_focus() && Some(self.edit.value.trim()) != c.value.as_deref() {
            let v = self.edit.value.trim().to_owned();
            self.exec(
                "schematic.set_value",
                json!({ "ref": c.reference, "value": v }),
            );
            // A refused name gives way to the real one.
            self.edit.revision = u64::MAX;
        }
        ui.end_row();
        ui.label(self.t("bus.lines"));
        let n = bus_lines(c.value.as_deref().unwrap_or_default()).len();
        ui.label(n.to_string());
        ui.end_row();
        // Bus pins wired to its ends.
        let ends: Vec<String> = self
            .sch()
            .connections
            .iter()
            .filter_map(|k| {
                if k.a.component == c.reference {
                    Some(k.b.to_string())
                } else {
                    (k.b.component == c.reference).then(|| k.a.to_string())
                }
            })
            .collect();
        if !ends.is_empty() {
            ui.label(self.t("bus.ends"));
            ui.label(egui::RichText::new(ends.join(", ")).monospace());
            ui.end_row();
        }
    }

    /// Inspector row of a bus entry on a bus: one of the bus's lines.
    pub(super) fn entry_row(&mut self, ui: &mut egui::Ui, c: &Component, lines: &[String]) {
        ui.label(self.t("bus.line"));
        let current = c.value.clone().unwrap_or_default();
        let mut pick = current.clone();
        egui::ComboBox::from_id_salt("bus_line")
            .selected_text(&current)
            .show_ui(ui, |ui| {
                for l in lines {
                    ui.selectable_value(&mut pick, l.clone(), l);
                }
            });
        ui.end_row();
        if pick != current {
            self.exec(
                "schematic.set_value",
                json!({ "ref": c.reference, "value": pick }),
            );
        }
    }

    /// The lines bus entry `c` can take: those of the bus it sits on, none
    /// for one beside every bus.
    pub(super) fn entry_lines(&self, c: &Component) -> Vec<String> {
        if c.kind != ComponentKind::BusEntry {
            return Vec::new();
        }
        self.sch()
            .bus_of_entry(c)
            .map(|b| bus_lines(b.value.as_deref().unwrap_or_default()))
            .unwrap_or_default()
    }

    /// Below the rows of a bus: what each of its lines is wired to.
    pub(super) fn bus_inspector(&self, ui: &mut egui::Ui, c: &Component) {
        let pal = self.pal();
        ui.add_space(4.0);
        for line in bus_lines(c.value.as_deref().unwrap_or_default()) {
            let pins = self.pins_on(&line);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(line).monospace().color(pal.net_label));
                let text = if pins.is_empty() {
                    self.t("bus.line_free")
                } else {
                    pins
                };
                ui.label(egui::RichText::new(text).small().color(pal.text_dim));
            });
        }
        ui.label(
            egui::RichText::new(self.t("bus.edit_help"))
                .small()
                .color(pal.text_dim),
        );
    }

    /// The pins of net `line` on the shown sheet, symbols that only name it
    /// left out.
    fn pins_on(&self, line: &str) -> String {
        let sch = self.sch();
        let mut pins: Vec<String> = self
            .sheets
            .nets
            .iter()
            .filter(|n| n.net.name.eq_ignore_ascii_case(line))
            .flat_map(|n| &n.net.pins)
            .filter(|p| {
                sch.components
                    .get(&p.component)
                    .is_some_and(|c| !c.kind.is_net_symbol())
            })
            .map(ToString::to_string)
            .collect();
        if pins.len() > SHOWN_PINS {
            pins.truncate(SHOWN_PINS);
            pins.push("…".to_owned());
        }
        pins.join(", ")
    }

    /// Inspector text of a wire between bus pins: which line meets which.
    /// Returns whether it is one.
    pub(super) fn bus_wire_inspector(&self, ui: &mut egui::Ui, a: &PinRef, b: &PinRef) -> bool {
        let sch = self.sch();
        let (Some(x), Some(y)) = (sch.bus_at(a), sch.bus_at(b)) else {
            return false;
        };
        let pairs = cc_doc::schematic::line_pairs(x, y);
        ui.label(
            self.tr
                .tf("bus.wire", &[("count", &pairs.len().to_string())]),
        );
        let text: Vec<String> = pairs.iter().map(|(p, q)| format!("{p} – {q}")).collect();
        ui.label(
            egui::RichText::new(text.join("\n"))
                .monospace()
                .small()
                .color(self.pal().text_dim),
        );
        true
    }
}

/// Screen width of a bus line at `scale`.
pub(super) fn bus_px(scale: f32) -> f32 {
    (cc_engine::layout::BUS_WIDTH * scale).clamp(2.6, 9.0)
}

/// The signals of a bus's lines, switched on and off together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SignalGroup {
    pub(super) bus: String,
    pub(super) signals: Vec<String>,
}

/// The buses of the design `flat` with two lines or more among the signals
/// `names` (`v(d3)`); buses with the same signals count once.
pub(super) fn signal_groups(flat: &Schematic, names: &[String]) -> Vec<SignalGroup> {
    let mut out: Vec<SignalGroup> = Vec::new();
    for c in flat.buses() {
        let bus = c.value.clone().unwrap_or_default();
        let signals: Vec<String> = bus_lines(&bus)
            .into_iter()
            .map(|l| format!("v({})", l.to_ascii_lowercase()))
            .filter(|n| names.contains(n))
            .collect();
        if signals.len() > 1 && !out.iter().any(|g| g.signals == signals) {
            out.push(SignalGroup { bus, signals });
        }
    }
    out
}

/// `schematic.shape_bus` parameters for a finished drag of point `index` of
/// `bus` to `at`; `None` if nothing moved.
pub(super) fn drag_params(bus: &str, points: &[Point], index: usize, at: Point) -> Option<Value> {
    let mut now = points.to_vec();
    *now.get_mut(index)? = at;
    (now != points).then(|| json!({ "bus": bus, "points": corners_json(&now) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_draws_level_and_upright_stretches() {
        let mut t = BusTool {
            points: vec![(0.0, 0.0)],
            start: None,
        };
        t.points = t.path_to((5.0, 0.0), false);
        // Straight on: still one stretch.
        t.points = t.path_to((9.0, 0.0), false);
        assert_eq!(t.points, [(0.0, 0.0), (9.0, 0.0)]);
        t.points = t.path_to((12.0, 6.0), false);
        assert_eq!(t.points, [(0.0, 0.0), (12.0, 0.0), (12.0, 6.0)]);
        // Back over itself keeps the turning point.
        assert_eq!(t.path_to((12.0, 2.0), false).len(), 4);
        // Level into a pin; between two pins with a step in the middle.
        assert_eq!(
            t.path_to((20.0, 9.0), true),
            [(0.0, 0.0), (12.0, 0.0), (12.0, 9.0), (20.0, 9.0)]
        );
        let z = BusTool {
            points: vec![(0.0, 0.0)],
            start: PinRef::parse("SH1.D[0..3]"),
        };
        assert_eq!(
            z.path_to((10.0, 4.0), true),
            [(0.0, 0.0), (5.0, 0.0), (5.0, 4.0), (10.0, 4.0)]
        );
    }

    #[test]
    fn the_lines_of_a_bus_are_one_group_of_signals() {
        let mut s = cc_engine::Session::new();
        let reg = cc_engine::Registry::builtin();
        reg.call(
            &mut s,
            "document.load_example",
            &json!({ "name": "uno_bus_dac" }),
        )
        .unwrap();
        let flat = s.doc.schematic.flat().unwrap();
        let mut names: Vec<String> = (0..8).map(|k| format!("v(d{k})")).collect();
        names.push("v(out)".into());
        let groups = signal_groups(&flat, &names);
        assert_eq!(groups.len(), 1, "{groups:?}");
        assert_eq!(groups[0].bus, "D[0..7]");
        assert_eq!(groups[0].signals, names[..8]);
        assert!(signal_groups(&flat, &names[7..]).is_empty());
    }

    #[test]
    fn a_dragged_point_becomes_a_command() {
        let pts = [(0.0, 0.0), (4.0, 0.0)];
        assert_eq!(drag_params("BUS1", &pts, 1, (4.0, 0.0)), None);
        assert_eq!(drag_params("BUS1", &pts, 7, (4.0, 0.0)), None);
        assert_eq!(
            drag_params("BUS1", &pts, 1, (8.0, 0.0)),
            Some(json!({ "bus": "BUS1", "points": [[0.0, 0.0], [8.0, 0.0]] }))
        );
    }
}
