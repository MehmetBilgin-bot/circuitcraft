//! Noise and Monte Carlo: their settings windows and result tabs. Both
//! run engine commands (`sim.run_noise`, `sim.monte_carlo`) and draw what
//! the session keeps of the last run.

use super::measure::amount;
use super::{
    CircuitCraftApp, StepAnalysis, Tab, cc_math_parse, field, nice_ticks, section, si_drag, si_unit,
};
use crate::theme::{self, Palette};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

/// Contributions drawn as curves of their own.
const NOISE_CURVES: usize = 5;

/// Settings of the noise window.
#[derive(Debug, Clone)]
pub(super) struct NoiseForm {
    pub(super) open: bool,
    output: String,
    input: String,
    fstart: f64,
    fstop: f64,
    points: u32,
    /// The tab shows input-referred densities.
    referred: bool,
}

impl Default for NoiseForm {
    fn default() -> Self {
        Self {
            open: false,
            output: "v(out)".into(),
            input: "V1".into(),
            fstart: 1.0,
            fstop: 1e6,
            points: 20,
            referred: false,
        }
    }
}

/// Settings of the Monte Carlo window.
#[derive(Debug, Clone)]
pub(super) struct McForm {
    pub(super) open: bool,
    analysis: StepAnalysis,
    signal: String,
    runs: u32,
    seed: u32,
    uniform: bool,
    /// Tolerance (%) of resistors, capacitors and inductors without their
    /// own.
    tolerance: [f64; 3],
    /// Largest op-amp offset (V), 0 for none.
    offset: f64,
    /// AC sweep limits (Hz).
    band: [f64; 2],
    /// A choice of [`measures_of`].
    what: String,
    /// `x` of "at", `level` of "cross".
    at: f64,
    /// Acceptance limits; empty text means none.
    low: String,
    high: String,
    problem: Option<String>,
    /// Measurement shown in the tab.
    shown: usize,
}

impl Default for McForm {
    fn default() -> Self {
        Self {
            open: false,
            analysis: StepAnalysis::Op,
            signal: "v(out)".into(),
            runs: 200,
            seed: 1,
            uniform: false,
            tolerance: [5.0, 10.0, 10.0],
            offset: 0.0,
            band: [1.0, 1e6],
            what: String::new(),
            at: 0.0,
            low: String::new(),
            high: String::new(),
            problem: None,
            shown: 0,
        }
    }
}

/// Most measurements of a script one run collects.
const MC_SIGNALS: usize = 8;

const KINDS: [&str; 3] = ["resistor", "capacitor", "inductor"];

/// Measurements an analysis offers, the usual one first.
fn measures_of(a: StepAnalysis) -> &'static [&'static str] {
    match a {
        StepAnalysis::Op | StepAnalysis::Measure => &["value"],
        StepAnalysis::Ac => &["bandwidth", "max", "min", "at", "cross"],
        // Not offered for Monte Carlo.
        StepAnalysis::Fourier => &[],
        StepAnalysis::Tran | StepAnalysis::Dc => {
            &["final", "max", "min", "pp", "mean", "rms", "at", "cross"]
        }
    }
}

pub(super) fn command_of(a: StepAnalysis) -> &'static str {
    match a {
        StepAnalysis::Tran => "sim.run_tran",
        StepAnalysis::Ac => "sim.run_ac",
        StepAnalysis::Op => "sim.run_op",
        StepAnalysis::Dc => "sim.run_dc",
        StepAnalysis::Fourier => "sim.run_fourier",
        StepAnalysis::Measure => "sim.measure",
    }
}

fn numbers(v: &Value) -> Vec<f64> {
    let list = v.as_array().into_iter().flatten();
    list.map(|y| y.as_f64().unwrap_or(f64::NAN)).collect()
}

/// One axis: its range (already in decades if `log`) and how to label it.
pub(super) struct Axis<'a> {
    pub(super) lo: f64,
    pub(super) hi: f64,
    pub(super) log: bool,
    pub(super) unit: &'a str,
}

impl Axis<'_> {
    /// Range of finite `values` with 5 % headroom.
    pub(super) fn fit(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
        let (lo, hi) = values
            .filter(|v| v.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
        if !(lo.is_finite() && hi.is_finite()) {
            return None;
        }
        let pad = if hi - lo < 1e-9 * hi.abs().max(1e-9) {
            hi.abs().max(1e-3) * 0.05
        } else {
            (hi - lo) * 0.05
        };
        Some((lo - pad, hi + pad))
    }

    fn ticks(&self, about: usize) -> Vec<f64> {
        if self.log && self.hi - self.lo >= 1.0 {
            let step = ((self.hi - self.lo) / about.max(1) as f64).ceil().max(1.0);
            let first = (self.lo - 1e-9).ceil();
            return (0..200)
                .map(|k| first + f64::from(k) * step)
                .take_while(|v| *v <= self.hi + 1e-9)
                .collect();
        }
        nice_ticks(self.lo, self.hi, about)
    }

    fn text(&self, v: f64) -> String {
        si_unit(if self.log { 10f64.powf(v) } else { v }, self.unit)
    }

    fn part(&self, v: f64) -> f32 {
        ((v - self.lo) / (self.hi - self.lo)) as f32
    }
}

/// A plot area with a grid and labelled axes.
pub(super) struct Chart<'a> {
    painter: egui::Painter,
    plot: Rect,
    x: Axis<'a>,
    y: Axis<'a>,
}

impl<'a> Chart<'a> {
    pub(super) fn new(ui: &egui::Ui, rect: Rect, pal: &Palette, x: Axis<'a>, y: Axis<'a>) -> Self {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, pal.window);
        let plot = Rect::from_min_max(rect.min + vec2(92.0, 14.0), rect.max - vec2(24.0, 24.0));
        p.rect_filled(plot, 0.0, pal.plot_bg);
        let chart = Self {
            painter: p.with_clip_rect(plot),
            plot,
            x,
            y,
        };
        let (grid, axis) = (
            Stroke::new(1.0, pal.plot_grid),
            Stroke::new(1.0, pal.plot_axis),
        );
        let faint = Stroke::new(1.0, pal.plot_grid.gamma_multiply(0.45));
        let font = FontId::monospace(11.0);
        for (a, vertical) in [(&chart.x, true), (&chart.y, false)] {
            let line = |v: f64, s: Stroke| {
                let at = chart.at(
                    if vertical { v } else { chart.x.lo },
                    if vertical { chart.y.lo } else { v },
                );
                let ends = if vertical {
                    [pos2(at.x, plot.top()), pos2(at.x, plot.bottom())]
                } else {
                    [pos2(plot.left(), at.y), pos2(plot.right(), at.y)]
                };
                chart.painter.line_segment(ends, s);
                at
            };
            let count = if vertical { 7 } else { 6 };
            let ticks = a.ticks(count);
            if a.log && a.hi - a.lo <= count as f64 {
                // 2..9 within every decade.
                let from = a.lo.floor() as i32;
                for d in from..=(a.hi.ceil() as i32) {
                    for k in 2..10 {
                        let v = f64::from(d) + f64::from(k).log10();
                        if v > a.lo && v < a.hi {
                            line(v, faint);
                        }
                    }
                }
            }
            for v in ticks {
                let at = line(v, grid);
                let (at, align) = if vertical {
                    (pos2(at.x, plot.bottom() + 5.0), Align2::CENTER_TOP)
                } else {
                    (pos2(plot.left() - 6.0, at.y), Align2::RIGHT_CENTER)
                };
                p.text(at, align, a.text(v), font.clone(), pal.text);
            }
        }
        p.rect_stroke(plot, 0.0, axis, egui::StrokeKind::Outside);
        chart
    }

    fn at(&self, x: f64, y: f64) -> Pos2 {
        pos2(
            self.plot.left() + self.plot.width() * self.x.part(x),
            self.plot.bottom() - self.plot.height() * self.y.part(y),
        )
    }

    pub(super) fn curve(&self, xs: &[f64], ys: &[f64], stroke: Stroke) {
        let points: Vec<Pos2> = xs
            .iter()
            .zip(ys)
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|(x, y)| self.at(*x, *y))
            .collect();
        self.painter.add(egui::Shape::line(points, stroke));
    }

    /// A bar from `x0` to `x1` between two values.
    pub(super) fn bar(&self, x0: f64, x1: f64, from: f64, to: f64, c: Color32) {
        if [x0, x1, from, to].iter().all(|v| v.is_finite()) {
            let r = Rect::from_two_pos(self.at(x0, from), self.at(x1, to));
            self.painter.rect_filled(r, 0.0, c);
        }
    }

    /// A found point: a line across the plot and a dot.
    pub(super) fn mark(&self, x: f64, y: f64, line: Color32, dot: Color32) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let at = self.at(x, y);
        let ends = [pos2(at.x, self.plot.top()), pos2(at.x, self.plot.bottom())];
        self.painter.extend(egui::Shape::dashed_line(
            &ends,
            Stroke::new(1.2, line),
            6.0,
            4.0,
        ));
        self.painter.circle_filled(at, 4.5, dot);
        self.painter.circle_stroke(at, 4.5, Stroke::new(1.2, line));
    }

    /// Fills between two curves.
    fn fill(&self, xs: &[f64], lo: &[f64], hi: &[f64], c: Color32) {
        let mut mesh = egui::Mesh::default();
        for ((x, a), b) in xs.iter().zip(lo).zip(hi) {
            if a.is_finite() && b.is_finite() {
                let n = mesh.vertices.len() as u32;
                mesh.colored_vertex(self.at(*x, *a), c);
                mesh.colored_vertex(self.at(*x, *b), c);
                if n >= 2 {
                    mesh.add_triangle(n - 2, n - 1, n);
                    mesh.add_triangle(n - 1, n, n + 1);
                }
            }
        }
        self.painter.add(egui::Shape::mesh(mesh));
    }

    /// Cursor line at the sample nearest the pointer with a value box.
    pub(super) fn readout(
        &self,
        ui: &egui::Ui,
        pal: &Palette,
        xs: &[f64],
        rows: &[(String, Color32, Vec<f64>)],
    ) {
        let Some(at) = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|at| self.plot.contains(*at) && ui.clip_rect().contains(*at))
        else {
            return;
        };
        if ui.ctx().layer_id_at(at) != Some(ui.layer_id()) {
            return;
        }
        let part = f64::from((at.x - self.plot.left()) / self.plot.width().max(1.0));
        let x = self.x.lo + (self.x.hi - self.x.lo) * part;
        let Some(i) = super::nearest_index(xs, x) else {
            return;
        };
        let Some(xi) = xs.get(i).copied() else { return };
        let cx = self.at(xi, self.y.lo).x;
        self.painter.line_segment(
            [pos2(cx, self.plot.top()), pos2(cx, self.plot.bottom())],
            Stroke::new(1.0, pal.cursor),
        );
        let mut lines = vec![(
            short(if self.x.log { 10f64.powf(xi) } else { xi }, self.x.unit),
            pal.cursor,
        )];
        for (name, c, ys) in rows {
            if let Some(y) = ys.get(i).copied().filter(|y| y.is_finite()) {
                self.painter.circle_filled(self.at(xi, y), 3.0, *c);
                let y = if self.y.log { 10f64.powf(y) } else { y };
                lines.push((format!("{name} = {}", short(y, self.y.unit)), *c));
            }
        }
        let widest = lines.iter().map(|(t, _)| t.chars().count()).max();
        let size = vec2(
            widest.unwrap_or(0) as f32 * 7.5 + 12.0,
            lines.len() as f32 * 16.0 + 8.0,
        );
        let left = if cx + 12.0 + size.x < self.plot.right() {
            cx + 12.0
        } else {
            cx - 12.0 - size.x
        };
        let r = Rect::from_min_size(pos2(left, self.plot.top() + 8.0), size);
        self.painter.rect_filled(r, theme::RADIUS, pal.panel);
        self.painter.rect_stroke(
            r,
            theme::RADIUS,
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        );
        for (k, (t, c)) in lines.into_iter().enumerate() {
            self.painter.text(
                r.min + vec2(6.0, 4.0 + 16.0 * k as f32),
                Align2::LEFT_TOP,
                t,
                FontId::monospace(12.0),
                c,
            );
        }
    }
}

/// `v` with four significant digits and its unit.
pub(super) fn short(v: f64, unit: &str) -> String {
    if v == 0.0 || !v.is_finite() {
        return si_unit(v, unit);
    }
    let scale = 10f64.powi(3 - v.abs().log10().floor() as i32);
    let rounded = (v * scale).round() / scale;
    si_unit(if rounded.is_finite() { rounded } else { v }, unit)
}

/// A small filled square that names a curve's colour.
pub(super) fn swatch(ui: &mut egui::Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().rect_filled(r.shrink(1.0), 1.0, c);
}

impl CircuitCraftApp {
    /// Nets a signal can be read on, as `v(net)`.
    pub(super) fn voltage_signals(&self) -> Vec<String> {
        let sch = self.flat();
        sch.nets()
            .into_iter()
            .filter(|n| {
                n.name != "0"
                    && n.pins.iter().any(|p| {
                        sch.components
                            .get(&p.component)
                            .is_some_and(|c| !c.kind.is_net_symbol())
                    })
            })
            .map(|n| format!("v({})", n.name.to_ascii_lowercase()))
            .collect()
    }

    pub(super) fn combo(ui: &mut egui::Ui, id: &str, current: &mut String, choices: &[String]) {
        egui::ComboBox::from_id_salt(id)
            .selected_text(current.clone())
            .show_ui(ui, |ui| {
                for c in choices {
                    ui.selectable_value(current, c.clone(), c);
                }
            });
    }

    pub(super) fn noise_window(&mut self, ctx: &egui::Context) {
        if !self.noise_form.open {
            return;
        }
        let nets = self.voltage_signals();
        let sources: Vec<String> = self
            .flat()
            .components
            .values()
            .filter(|c| c.kind.is_source())
            .map(|c| c.reference.clone())
            .collect();
        let f = &mut self.noise_form;
        for (current, choices) in [(&mut f.output, &nets), (&mut f.input, &sources)] {
            if !choices.contains(current)
                && let Some(first) = choices.first()
            {
                current.clone_from(first);
            }
        }
        let (mut open, mut run) = (true, false);
        egui::Window::new(self.tr.t("noise.title"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                if sources.is_empty() || nets.is_empty() {
                    ui.label(self.tr.t("dc.no_source"));
                    return;
                }
                let f = &mut self.noise_form;
                egui::Grid::new("noise_form").num_columns(2).show(ui, |ui| {
                    ui.label(self.tr.t("noise.output"));
                    Self::combo(ui, "noise_output", &mut f.output, &nets);
                    ui.end_row();
                    ui.label(self.tr.t("noise.input"));
                    Self::combo(ui, "noise_input", &mut f.input, &sources);
                    ui.end_row();
                    ui.label(self.tr.t("ac.fstart"));
                    si_drag(ui, &mut f.fstart);
                    ui.end_row();
                    ui.label(self.tr.t("ac.fstop"));
                    si_drag(ui, &mut f.fstop);
                    ui.end_row();
                    ui.label(self.tr.t("ac.points"));
                    ui.add(egui::DragValue::new(&mut f.points).range(1..=200));
                    ui.end_row();
                });
                run = ui.button(self.tr.t("noise.run")).clicked();
            });
        if run {
            self.stop_live();
            let f = self.noise_form.clone();
            let params = json!({ "output": f.output, "input": f.input, "sweep": "dec",
                "points": f.points, "fstart": f.fstart, "fstop": f.fstop, "temp": self.temp_c });
            open = !self.show_noise(params);
        }
        self.noise_form.open = open;
    }

    /// Runs `sim.run_noise` and opens its tab.
    fn show_noise(&mut self, params: Value) -> bool {
        let done = self.exec("sim.run_noise", params).is_some();
        if done {
            self.tab = Tab::Noise;
        }
        done
    }

    /// An example's suggested noise analysis.
    pub(super) fn suggested_noise(&mut self, params: Value) {
        let text = |k: &str, d: &str| field(&params, k).as_str().unwrap_or(d).to_owned();
        let num = |k: &str, d: f64| field(&params, k).as_f64().unwrap_or(d);
        let output = text("output", "v(out)");
        self.noise_form = NoiseForm {
            open: false,
            output: if output.starts_with("v(") {
                output
            } else {
                format!("v({output})")
            },
            input: text("input", "V1"),
            fstart: num("fstart", 1.0),
            fstop: num("fstop", 1e6),
            points: field(&params, "points")
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(20),
            referred: false,
        };
        self.show_noise(params);
    }

    pub(super) fn noise(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let Some(r) = &self.session.last_noise else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new(self.tr.t("noise.none")).color(pal.text_dim))
            });
            return;
        };
        let referred = self.noise_form.referred;
        let unit = if referred && r.input_is_current {
            "A/√Hz"
        } else {
            "V/√Hz"
        };
        let xs: Vec<f64> = r.freq.iter().map(|f| f.log10()).collect();
        // Input-referred: divided by the gain at each frequency.
        let shown = |d: &[f64]| -> Vec<f64> {
            d.iter()
                .zip(&r.gain)
                .map(|(d, g)| (if referred { d / g } else { *d }).log10())
                .collect()
        };
        let mut rows = vec![(
            self.tr.t("noise.total").to_owned(),
            pal.text,
            shown(&r.onoise),
        )];
        for (i, c) in r.contributions.iter().take(NOISE_CURVES).enumerate() {
            if c.total > 1e-3 * r.onoise_total {
                rows.push((c.element.clone(), pal.trace(i), shown(&c.density)));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            for (v, key) in [(false, "noise.at_output"), (true, "noise.at_input")] {
                ui.radio_value(&mut self.noise_form.referred, v, self.tr.t(key));
            }
        });
        egui::Panel::right("noise_parts")
            .resizable(false)
            .exact_size(250.0)
            .frame(egui::Frame::new().fill(pal.panel))
            .show(ui, |ui| {
                section(ui, pal, self.tr.t("noise.totals"));
                let input_unit = if r.input_is_current { "A" } else { "V" };
                super::padded(ui, |ui| {
                    let (from, to) = (r.freq.first(), r.freq.last());
                    if let (Some(a), Some(b)) = (from, to) {
                        ui.label(format!("{} … {}", si_unit(*a, "Hz"), si_unit(*b, "Hz")));
                    }
                    egui::Grid::new("noise_totals")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(self.tr.t("noise.at_output"));
                            ui.strong(format!("{} RMS", short(r.onoise_total, "V")));
                            ui.end_row();
                            ui.label(self.tr.t("noise.at_input"));
                            ui.strong(format!("{} RMS", short(r.inoise_total, input_unit)));
                            ui.end_row();
                        });
                });
                section(ui, pal, self.tr.t("noise.sources"));
                egui::ScrollArea::vertical().show(ui, |ui| {
                    super::padded(ui, |ui| {
                        egui::Grid::new("noise_shares")
                            .num_columns(4)
                            .show(ui, |ui| {
                                for (i, c) in r.contributions.iter().take(40).enumerate() {
                                    let share = (c.total / r.onoise_total).powi(2);
                                    let drawn = rows.iter().any(|(n, ..)| *n == c.element);
                                    swatch(ui, if drawn { pal.trace(i) } else { pal.border });
                                    ui.label(&c.element);
                                    ui.label(format!("{:.1} %", 100.0 * share));
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(90.0, 10.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(r, 1.0, pal.field);
                                    let w = r.width() * share.clamp(0.0, 1.0) as f32;
                                    let bar = Rect::from_min_size(r.min, vec2(w, r.height()));
                                    ui.painter().rect_filled(
                                        bar,
                                        1.0,
                                        if drawn { pal.trace(i) } else { pal.text_dim },
                                    );
                                    ui.end_row();
                                }
                            });
                    });
                });
            });
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let total = rows.first().map(|(.., y)| y.clone()).unwrap_or_default();
        let (Some((lo, hi)), Some(a), Some(b)) = (
            Axis::fit(total.iter().copied()),
            xs.first().copied(),
            xs.last().copied(),
        ) else {
            return;
        };
        // Whole decades, one of them below the total for the small parts.
        let y = Axis {
            lo: lo.floor() - 1.0,
            hi: hi.ceil(),
            log: true,
            unit,
        };
        let x = Axis {
            lo: a,
            hi: b.max(a + 1e-6),
            log: true,
            unit: "Hz",
        };
        let chart = Chart::new(ui, rect, pal, x, y);
        for (k, (_, c, ys)) in rows.iter().enumerate().rev() {
            chart.curve(&xs, ys, Stroke::new(if k == 0 { 2.4 } else { 1.5 }, *c));
        }
        chart.readout(ui, pal, &xs, &rows);
    }

    pub(super) fn monte_carlo_window(&mut self, ctx: &egui::Context) {
        if !self.mc_form.open {
            return;
        }
        use cc_doc::ComponentKind as K;
        let mut signals = self.voltage_signals();
        let parts = &self.flat().components;
        signals.extend(
            parts
                .values()
                .filter(|c| !c.kind.is_net_symbol() && c.kind != K::Subcircuit)
                .map(|c| format!("i({})", c.reference.to_ascii_lowercase())),
        );
        let amplifiers = parts.values().any(|c| c.kind == K::OpAmpReal);
        let names = self.measure_names();
        let f = &mut self.mc_form;
        if f.analysis == StepAnalysis::Measure {
            if names.is_empty() {
                f.analysis = StepAnalysis::Op;
            } else {
                signals.clone_from(&names);
            }
        }
        if !signals.contains(&f.signal)
            && let Some(first) = signals.first()
        {
            f.signal.clone_from(first);
        }
        let choices = measures_of(f.analysis);
        if !choices.contains(&f.what.as_str()) {
            f.what = choices.first().copied().unwrap_or_default().to_owned();
        }
        let error = self.theme.palette().error;
        let (mut open, mut run) = (true, false);
        egui::Window::new(self.tr.t("mc.title"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 70.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let f = &mut self.mc_form;
                let before = (f.analysis, f.what.clone());
                let tr = &self.tr;
                egui::Grid::new("mc_form").num_columns(2).show(ui, |ui| {
                    ui.label(tr.t("step.analysis"));
                    ui.vertical(|ui| {
                        for (a, key) in [
                            (StepAnalysis::Op, "mc.op"),
                            (StepAnalysis::Tran, "step.tran"),
                            (StepAnalysis::Ac, "mc.ac"),
                            (StepAnalysis::Dc, "step.dc"),
                        ] {
                            ui.radio_value(&mut f.analysis, a, tr.t(key));
                        }
                        ui.add_enabled_ui(!names.is_empty(), |ui| {
                            ui.radio_value(
                                &mut f.analysis,
                                StepAnalysis::Measure,
                                tr.t("mc.measure_script"),
                            )
                            .on_disabled_hover_text(tr.t("step.no_script"));
                        });
                    });
                    ui.end_row();
                    if f.analysis == StepAnalysis::Ac {
                        ui.label(tr.t("mc.band"));
                        ui.horizontal(|ui| {
                            let [a, b] = &mut f.band;
                            si_drag(ui, a);
                            ui.label("…");
                            si_drag(ui, b);
                        });
                        ui.end_row();
                    }
                    let scripted = f.analysis == StepAnalysis::Measure;
                    ui.label(tr.t(if scripted {
                        "mc.measure"
                    } else {
                        "step.signal"
                    }));
                    Self::combo(ui, "mc_signal", &mut f.signal, &signals);
                    ui.end_row();
                    if !scripted {
                        ui.label(tr.t("mc.measure"));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("mc_what")
                                .selected_text(tr.t(&format!("mc.what.{}", f.what)))
                                .show_ui(ui, |ui| {
                                    for w in measures_of(f.analysis) {
                                        let text = tr.t(&format!("mc.what.{w}")).to_owned();
                                        ui.selectable_value(&mut f.what, (*w).to_owned(), text);
                                    }
                                });
                            if matches!(f.what.as_str(), "at" | "cross") {
                                si_drag(ui, &mut f.at).on_hover_text(tr.t("mc.at_hint"));
                            }
                        });
                        ui.end_row();
                    }
                    ui.label(tr.t("mc.limits"));
                    ui.horizontal(|ui| {
                        for v in [&mut f.low, &mut f.high] {
                            ui.add(
                                egui::TextEdit::singleline(v)
                                    .desired_width(70.0)
                                    .hint_text("—"),
                            )
                            .on_hover_text(tr.t(if scripted {
                                "mc.script_limits_hint"
                            } else {
                                "mc.limits_hint"
                            }));
                        }
                    });
                    ui.end_row();
                    for (v, kind) in f.tolerance.iter_mut().zip(KINDS) {
                        ui.label(tr.t(&format!("mc.tol.{kind}")));
                        ui.add(
                            egui::DragValue::new(v)
                                .range(0.0..=99.0)
                                .speed(0.1)
                                .prefix("± ")
                                .suffix(" %"),
                        )
                        .on_hover_text(tr.t("mc.tol_hint"));
                        ui.end_row();
                    }
                    if amplifiers {
                        ui.label(tr.t("mc.offset"));
                        si_drag(ui, &mut f.offset);
                        ui.end_row();
                    }
                    ui.label(tr.t("mc.distribution"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut f.uniform, false, tr.t("mc.gaussian"))
                            .on_hover_text(tr.t("mc.gaussian_hint"));
                        ui.radio_value(&mut f.uniform, true, tr.t("mc.uniform"));
                    });
                    ui.end_row();
                    ui.label(tr.t("mc.runs"));
                    ui.add(egui::DragValue::new(&mut f.runs).range(2..=2000));
                    ui.end_row();
                    ui.label(tr.t("mc.seed"));
                    ui.add(egui::DragValue::new(&mut f.seed))
                        .on_hover_text(tr.t("mc.seed_hint"));
                    ui.end_row();
                });
                if before != (f.analysis, f.what.clone()) {
                    // Limits belong to the quantity they were typed for.
                    f.low.clear();
                    f.high.clear();
                }
                if let Some(problem) = &f.problem {
                    ui.colored_label(error, problem);
                }
                run = ui.button(tr.t("mc.run")).clicked();
            });
        if run {
            open = !self.run_monte_carlo();
        }
        self.mc_form.open = open;
    }

    fn run_monte_carlo(&mut self) -> bool {
        self.stop_live();
        let f = self.mc_form.clone();
        let mut measure = json!({ "signal": f.signal, "what": f.what });
        for (key, text) in [("low", &f.low), ("high", &f.high)] {
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            let Some(v) = cc_math_parse(text) else {
                self.mc_form.problem = Some(self.tr.tf("step.bad_value", &[("text", text)]));
                return false;
            };
            super::set_field(&mut measure, key, json!(v));
        }
        match f.what.as_str() {
            "at" => super::set_field(&mut measure, "x", json!(f.at)),
            "cross" => super::set_field(&mut measure, "level", json!(f.at)),
            _ => {}
        }
        let mut params = match f.analysis {
            StepAnalysis::Tran => {
                json!({ "tstop": self.tstop_s, "max_points": 1000, "uic": self.uic })
            }
            StepAnalysis::Ac => json!({ "fstart": f.band[0], "fstop": f.band[1], "points": 40 }),
            StepAnalysis::Op | StepAnalysis::Fourier | StepAnalysis::Measure => json!({}),
            StepAnalysis::Dc => json!({ "source": self.dc_form.source, "start": self.dc_form.start,
                                        "stop": self.dc_form.stop, "step": self.dc_form.step }),
        };
        if self.dc_form.source != cc_engine::TEMP_SWEEP || f.analysis != StepAnalysis::Dc {
            super::set_field(&mut params, "temp", json!(self.temp_c));
        }
        let vary: Vec<Value> = self
            .flat()
            .components
            .values()
            .filter(|c| c.kind == cc_doc::ComponentKind::OpAmpReal && f.offset != 0.0)
            .map(|c| json!({ "ref": c.reference, "param": "vos", "abs": f.offset.abs() }))
            .collect();
        let tolerance: serde_json::Map<String, Value> = KINDS
            .iter()
            .zip(f.tolerance)
            .map(|(k, v)| ((*k).to_owned(), json!(v)))
            .collect();
        let mut call = json!({
            "analysis": command_of(f.analysis), "params": params, "signals": [f.signal],
            "runs": f.runs, "seed": f.seed,
            "distribution": if f.uniform { "uniform" } else { "gaussian" },
            "tolerance": tolerance, "vary": vary, "measures": [measure], "curves": 20,
        });
        if f.analysis == StepAnalysis::Measure
            && f.low.trim().is_empty()
            && f.high.trim().is_empty()
            && let Some(map) = call.as_object_mut()
        {
            // The whole data sheet at once, with the limits of the script;
            // the chosen one comes first.
            let mut names = vec![f.signal.clone()];
            names.extend(self.measure_names().into_iter().filter(|n| *n != f.signal));
            names.truncate(MC_SIGNALS);
            map.insert("signals".into(), json!(names));
            map.remove("measures");
        }
        self.show_monte_carlo(call)
    }

    fn show_monte_carlo(&mut self, call: Value) -> bool {
        self.mc_form.shown = 0;
        let done = self.exec("sim.monte_carlo", call).is_some();
        self.mc_form.problem = if done {
            self.tab = Tab::MonteCarlo;
            None
        } else {
            let last = self.log.iter().rev().find(|l| !l.ok && !l.hint);
            last.map(|l| l.text.clone())
        };
        done
    }

    /// An example's suggested Monte Carlo run: the window opens on the
    /// same settings.
    pub(super) fn suggested_monte_carlo(&mut self, call: Value) {
        let count = |k: &str, d: u32| {
            let v = field(&call, k).as_u64();
            v.and_then(|v| u32::try_from(v).ok()).unwrap_or(d)
        };
        let analysis = [
            StepAnalysis::Op,
            StepAnalysis::Tran,
            StepAnalysis::Dc,
            StepAnalysis::Measure,
        ]
        .into_iter()
        .find(|a| field(&call, "analysis") == command_of(*a))
        .unwrap_or(StepAnalysis::Ac);
        let params = field(&call, "params");
        let num = |v: &Value, k: &str, d: f64| field(v, k).as_f64().unwrap_or(d);
        let measure = call.pointer("/measures/0").unwrap_or(&Value::Null);
        let limit = |k: &str| {
            let v = field(measure, k).as_f64();
            v.map(cc_math::units::format_si).unwrap_or_default()
        };
        let text = |v: &Value, d: &str| v.as_str().unwrap_or(d).to_owned();
        self.mc_form = McForm {
            analysis,
            signal: text(call.pointer("/signals/0").unwrap_or(&Value::Null), "v(out)"),
            runs: count("runs", 200),
            seed: count("seed", 1),
            uniform: field(&call, "distribution") == "uniform",
            tolerance: KINDS.map(|k| num(field(&call, "tolerance"), k, 0.0)),
            band: [num(params, "fstart", 1.0), num(params, "fstop", 1e6)],
            what: text(field(measure, "what"), ""),
            low: limit("low"),
            high: limit("high"),
            ..McForm::default()
        };
        self.show_monte_carlo(call);
    }

    pub(super) fn monte_carlo(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let Some(r) = &self.session.last_monte_carlo else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new(self.tr.t("mc.none")).color(pal.text_dim))
            });
            return;
        };
        let tr = &self.tr;
        let analysis = field(r, "analysis").as_str().unwrap_or_default();
        let measures = field(r, "measures").as_array();
        let measures = measures.map(Vec::as_slice).unwrap_or_default();
        let signal_of = |m: &Value| field(m, "signal").as_str().unwrap_or_default().to_owned();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(6.0);
            for (i, m) in measures.iter().enumerate() {
                let what = field(m, "what").as_str().unwrap_or_default();
                let text = if analysis == "sim.measure" {
                    signal_of(m)
                } else {
                    format!("{} · {}", signal_of(m), tr.t(&format!("mc.what.{what}")))
                };
                ui.selectable_value(&mut self.mc_form.shown, i, text);
            }
        });
        let Some(m) = measures.get(self.mc_form.shown).or(measures.first()) else {
            return;
        };
        let signal = signal_of(m);
        let value_unit = match (analysis, signal.starts_with("v(")) {
            ("sim.run_ac", _) => "dB",
            (_, true) => "V",
            _ => "A",
        };
        let x_unit = match analysis {
            "sim.run_tran" => "s",
            "sim.run_ac" => "Hz",
            _ => self.dc_form.source_unit(&self.session.doc).unwrap_or(""),
        };
        let what = field(m, "what").as_str().unwrap_or_default();
        let unit = match what {
            "bandwidth" => "Hz",
            "cross" => x_unit,
            _ => field(m, "unit").as_str().unwrap_or(value_unit),
        };
        let num = |k: &str| field(m, k).as_f64();
        egui::Panel::right("mc_numbers")
            .resizable(false)
            .exact_size(250.0)
            .frame(egui::Frame::new().fill(pal.panel))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    section(ui, pal, tr.t("mc.statistics"));
                    super::padded(ui, |ui| {
                        egui::Grid::new("mc_stats").num_columns(2).show(ui, |ui| {
                            let runs = field(r, "runs").as_u64().unwrap_or(0);
                            ui.label(tr.t("mc.runs"));
                            ui.strong(runs.to_string());
                            ui.end_row();
                            let failed = field(r, "failed").as_u64().unwrap_or(0);
                            if failed > 0 {
                                ui.label(tr.t("mc.failed"));
                                ui.colored_label(pal.error, failed.to_string());
                                ui.end_row();
                            }
                            if let Some(y) = num("yield") {
                                ui.label(tr.t("mc.yield"));
                                let c = if y > 0.99 { pal.ok } else { pal.text };
                                let text = format!("{:.1} %", 100.0 * y);
                                ui.label(egui::RichText::new(text).strong().color(c));
                                ui.end_row();
                            }
                            let all = field(r, "yield").as_f64();
                            if let Some(y) = all.filter(|_| measures.len() > 1) {
                                ui.label(tr.t("mc.yield_all"));
                                ui.strong(format!("{:.1} %", 100.0 * y));
                                ui.end_row();
                            }
                            for key in
                                ["nominal", "mean", "sigma", "min", "p5", "p50", "p95", "max"]
                            {
                                if let Some(v) = num(key) {
                                    ui.label(tr.t(&format!("mc.{key}")));
                                    ui.strong(amount(v, unit));
                                    ui.end_row();
                                }
                            }
                        });
                    });
                    section(ui, pal, tr.t("mc.sensitivity"));
                    super::padded(ui, |ui| {
                        ui.label(
                            egui::RichText::new(tr.t("mc.sensitivity_help"))
                                .small()
                                .color(pal.text_dim),
                        );
                        egui::Grid::new("mc_sens").num_columns(3).show(ui, |ui| {
                            let list = field(m, "sensitivity").as_array();
                            for s in list.into_iter().flatten() {
                                let c = field(s, "correlation").as_f64().unwrap_or(0.0);
                                ui.label(field(s, "name").as_str().unwrap_or_default());
                                ui.label(format!("{c:+.2}"));
                                let (b, _) =
                                    ui.allocate_exact_size(vec2(110.0, 10.0), egui::Sense::hover());
                                ui.painter().rect_filled(b, 1.0, pal.field);
                                // From the middle: right raises, left lowers.
                                let end =
                                    b.center().x + 0.5 * b.width() * c.clamp(-1.0, 1.0) as f32;
                                let bar = Rect::from_two_pos(
                                    pos2(b.center().x, b.top()),
                                    pos2(end, b.bottom()),
                                );
                                let ink = pal.trace(if c < 0.0 { 1 } else { 0 });
                                ui.painter().rect_filled(bar, 1.0, ink);
                                ui.end_row();
                            }
                        });
                    });
                });
            });
        let xs = numbers(field(r, "x"));
        let band = field(field(r, "bands"), &signal);
        let has_curves = xs.len() > 1 && band.is_object();
        let size = ui.available_size();
        let first = vec2(size.x, if has_curves { size.y * 0.45 } else { size.y });
        let (rect, _) = ui.allocate_exact_size(first, egui::Sense::hover());
        histogram(ui, pal, rect, m, unit);
        if !has_curves {
            return;
        }
        let log = analysis == "sim.run_ac";
        let xs: Vec<f64> = if log {
            xs.iter().map(|x| x.log10()).collect()
        } else {
            xs
        };
        let (lo, mid, hi) = (
            numbers(field(band, "min")),
            numbers(field(band, "nominal")),
            numbers(field(band, "max")),
        );
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let (Some((a, b)), Some(x0), Some(x1)) = (
            Axis::fit(lo.iter().chain(&hi).copied()),
            xs.first().copied(),
            xs.last().copied(),
        ) else {
            return;
        };
        let x = Axis {
            lo: x0,
            hi: x1.max(x0 + 1e-15),
            log,
            unit: x_unit,
        };
        let y = Axis {
            lo: a,
            hi: b,
            log: false,
            unit: value_unit,
        };
        let chart = Chart::new(ui, rect, pal, x, y);
        let ink = pal.trace(0);
        chart.fill(&xs, &lo, &hi, ink.gamma_multiply(0.22));
        for s in field(band, "samples").as_array().into_iter().flatten() {
            chart.curve(&xs, &numbers(s), Stroke::new(1.0, ink.gamma_multiply(0.45)));
        }
        chart.curve(&xs, &mid, Stroke::new(2.0, pal.text));
        let rows = [
            (tr.t("mc.max").to_owned(), ink, hi),
            (tr.t("mc.nominal").to_owned(), pal.text, mid),
            (tr.t("mc.min").to_owned(), ink, lo),
        ];
        chart.readout(ui, pal, &xs, &rows);
    }
}

/// The histogram of measurement `m`: bars, acceptance limits (bars outside
/// them in red) and the nominal value.
fn histogram(ui: &egui::Ui, pal: &Palette, rect: Rect, m: &Value, unit: &str) {
    let h = field(m, "histogram");
    let counts = numbers(field(h, "counts"));
    let num = |v: &Value, k: &str| field(v, k).as_f64();
    let (Some(lo), Some(hi)) = (num(h, "low"), num(h, "high")) else {
        return;
    };
    let limits = [num(m, "low"), num(m, "high")];
    let nominal = num(m, "nominal");
    let marks = limits.iter().flatten().chain(&nominal).copied();
    let Some((a, b)) = Axis::fit(marks.chain([lo, hi])) else {
        return;
    };
    let most = counts.iter().copied().fold(1.0, f64::max);
    let x = Axis {
        lo: a,
        hi: b,
        log: false,
        unit,
    };
    let y = Axis {
        lo: 0.0,
        hi: most * 1.12,
        log: false,
        unit: "",
    };
    let chart = Chart::new(ui, rect, pal, x, y);
    let width = (hi - lo) / counts.len().max(1) as f64;
    for (i, n) in counts.iter().enumerate() {
        let from = lo + width * i as f64;
        let middle = from + 0.5 * width;
        let bad = limits[0].is_some_and(|l| middle < l) || limits[1].is_some_and(|l| middle > l);
        let mut bar = Rect::from_two_pos(chart.at(from, 0.0), chart.at(from + width, *n));
        if bar.width() < 2.0 {
            // Every run gave the same value.
            bar = bar.expand2(vec2(2.0, 0.0));
        }
        let c = if bad { pal.trace(1) } else { pal.trace(0) };
        chart
            .painter
            .rect_filled(bar.shrink2(vec2(0.5, 0.0)), 0.0, c.gamma_multiply(0.75));
    }
    let line = |v: f64, c: Color32| {
        let x = chart.at(v, 0.0).x;
        let ends = [pos2(x, chart.plot.top()), pos2(x, chart.plot.bottom())];
        chart.painter.line_segment(ends, Stroke::new(1.6, c));
    };
    for v in limits.into_iter().flatten() {
        line(v, pal.trace(1));
    }
    if let Some(v) = nominal {
        line(v, pal.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_label_decades_and_round_values() {
        let f = Axis {
            lo: 0.0,
            hi: 6.0,
            log: true,
            unit: "Hz",
        };
        let texts: Vec<String> = f.ticks(7).iter().map(|v| f.text(*v)).collect();
        assert_eq!(texts.first().map(String::as_str), Some("1 Hz"));
        assert_eq!(texts.last().map(String::as_str), Some("1 MHz"));
        assert_eq!(texts.len(), 7);
        assert_eq!(Axis::fit([f64::NAN].into_iter()), None);
        let (lo, hi) = Axis::fit([2.0, 2.0].into_iter()).unwrap();
        assert!(lo < 2.0 && hi > 2.0);
        assert_eq!(short(253.335_635e-6, "V"), "253.3 µV");
        assert_eq!(short(0.0, "V"), "0 V");
        assert_eq!(short(-1118.339, "Hz"), "-1.118 kHz");
    }

    #[test]
    fn every_analysis_offers_a_measurement_the_engine_takes() {
        use StepAnalysis as A;
        for a in [A::Op, A::Tran, A::Ac, A::Dc] {
            assert!(!measures_of(a).is_empty());
            let reg = cc_engine::Registry::builtin();
            let mut s = cc_engine::Session::new();
            reg.call(
                &mut s,
                "document.load_example",
                &json!({ "name": "tolerance_filter" }),
            )
            .unwrap();
            let params = match a {
                A::Op | A::Fourier | A::Measure => json!({}),
                A::Tran => json!({ "tstop": 1e-4 }),
                A::Ac => json!({ "fstart": 10, "fstop": 1e5 }),
                A::Dc => json!({ "source": "V1", "start": 0, "stop": 1, "step": 0.5 }),
            };
            for what in measures_of(a) {
                let call = json!({ "analysis": command_of(a), "params": params, "runs": 2,
                    "signals": ["v(out)"],
                    "measures": [{ "signal": "v(out)", "what": what, "x": 0.5, "level": -3 }] });
                reg.call(&mut s, "sim.monte_carlo", &call)
                    .unwrap_or_else(|e| panic!("{what}: {e}"));
            }
        }
    }
}
