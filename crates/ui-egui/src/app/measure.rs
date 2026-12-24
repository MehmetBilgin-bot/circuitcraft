//! Measurement scripts: the Measurements tab with the script, the table of
//! results against their limits, and the curve a result was read from.
//! Runs `sim.measure` on the script kept with the design
//! (`sim.set_measure_script`).

use super::stats::{Axis, Chart, short, swatch};
use super::{CircuitCraftApp, Tab, padded, section};
use crate::theme::Palette;
use cc_doc::{ComponentKind, Schematic, SourceWave};
use cc_engine::{MeasureDomain as Domain, MeasureOutcome, MeasureTrace};
use cc_i18n::Lang;
use cc_math::units::format_si;
use egui::{Color32, FontId, Rect, Stroke, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Points of a curve that are drawn; of a longer one every n-th.
const CURVE_POINTS: usize = 4000;
/// Curves kept for the plot.
const MAX_CURVES: usize = 64;

/// Ready-made measurements, by the last part of their message key.
const TEMPLATES: [&str; 12] = [
    "rise",
    "delay",
    "overshoot",
    "settling",
    "average",
    "frequency",
    "power",
    "corner",
    "margin",
    "level",
    "noise",
    "thd",
];

/// State of the Measurements tab.
#[derive(Debug, Default)]
pub(super) struct MeasureState {
    /// The script being edited.
    pub(super) text: String,
    /// The design's script when `text` was last the same.
    stored: String,
    /// The text `problem` was found in.
    checked: String,
    /// The language of `problem`.
    checked_in: Lang,
    /// What is wrong with the script, and in which line.
    problem: Option<(Option<usize>, String)>,
    /// Why the last run gave no table.
    refused: Option<String>,
    /// Index of the result whose curve is shown.
    picked: usize,
    /// Its name, to find it again after the next run.
    looked_at: String,
    /// Results read from an analysis that a later one replaced.
    older: Vec<usize>,
    curves: BTreeMap<(&'static str, String), MeasureTrace>,
}

/// The line an engine error about a script names, and its message.
fn located(message: &str) -> (Option<usize>, String) {
    let Some((_, rest)) = message.split_once("script line ") else {
        return (None, message.to_owned());
    };
    match rest.split_once(": ") {
        Some((n, what)) => (n.parse().ok(), what.to_owned()),
        None => (None, message.to_owned()),
    }
}

/// A number as SPICE reads it: `5m`, `2.5u`, `10meg`.
fn spice(v: f64) -> String {
    format_si(v).replace('µ', "u").replace('M', "meg")
}

/// A result with four digits. Decibels, degrees, percentages and plain
/// numbers take no prefix.
pub(super) fn amount(v: f64, unit: &str) -> String {
    if !matches!(unit, "" | "dB" | "°" | "°C" | "%") {
        return short(v, unit);
    }
    let size = v.abs();
    let text = if size != 0.0 && !(1e-4..1e6).contains(&size) {
        format!("{v:.3e}")
    } else {
        let whole = size.max(1e-4).log10().floor() as i32;
        let digits = usize::try_from(3 - whole).unwrap_or(0);
        let text = format!("{v:.digits$}");
        if digits > 0 {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text
        }
    };
    if unit.is_empty() || unit == "°" {
        format!("{text}{unit}")
    } else {
        format!("{text} {unit}")
    }
}

/// `1 kHz … 1.2 kHz`, `≤ 5`, or nothing.
fn limits(o: &MeasureOutcome) -> String {
    match (o.low, o.high) {
        (Some(a), Some(b)) => format!("{} … {}", amount(a, &o.unit), amount(b, &o.unit)),
        (Some(a), None) => format!("≥ {}", amount(a, &o.unit)),
        (None, Some(b)) => format!("≤ {}", amount(b, &o.unit)),
        (None, None) => String::new(),
    }
}

/// The results as a table for a spreadsheet: tabs between full-precision
/// numbers in basic units.
fn as_table(all: &[MeasureOutcome], heads: &[String]) -> String {
    let mut out = heads.join("\t");
    out.push('\n');
    let number = |v: Option<f64>| v.map(|v| v.to_string()).unwrap_or_default();
    for o in all {
        let cells = [
            o.name.clone(),
            number(o.value),
            o.unit.clone(),
            number(o.low),
            number(o.high),
            (if o.ok { "ok" } else { "-" }).to_owned(),
        ];
        out.push_str(&cells.join("\t"));
        out.push('\n');
    }
    out
}

/// What the ready-made measurements are about in this design.
#[derive(Debug, Clone, PartialEq)]
struct Subject {
    /// `v(out)`.
    out: String,
    /// `v(in)`, across the source.
    input: String,
    source: String,
    /// Fundamental of the source (Hz).
    freq: f64,
    tstop: f64,
}

impl Subject {
    fn of(sch: &Schematic, signals: &[String], tstop: f64) -> Self {
        let sources = || {
            sch.components
                .values()
                .filter(|c| c.kind == ComponentKind::VoltageSource)
        };
        // The signal source rather than a supply.
        let source = sources()
            .find(|c| {
                c.params.contains_key("ac_mag")
                    || !matches!(c.source, None | Some(SourceWave::Dc { .. }))
            })
            .or_else(|| sources().next());
        let nets = sch.nets();
        let net = |pin: &str| {
            let name = source.map(|c| c.reference.as_str())?;
            let net = nets.iter().find(|n| {
                let mut pins = n.pins.iter();
                pins.any(|p| p.component == name && p.pin == pin)
            })?;
            Some(net.name.to_ascii_lowercase())
        };
        let input = match (net("1"), net("2")) {
            (Some(a), Some(b)) if b != "0" => format!("v({a},{b})"),
            (Some(a), _) => format!("v({a})"),
            _ => "v(in)".to_owned(),
        };
        let out = signals.iter().find(|s| *s == "v(out)").or(signals.last());
        let freq = match source.and_then(|c| c.source.as_ref()) {
            Some(SourceWave::Sine { freq, .. }) => *freq,
            Some(SourceWave::Pulse { period, .. }) if *period > 0.0 => 1.0 / period,
            _ => 1000.0,
        };
        Self {
            out: out.cloned().unwrap_or_else(|| "v(out)".to_owned()),
            input,
            source: source.map_or("V1".to_owned(), |c| c.reference.clone()),
            freq,
            tstop,
        }
    }

    /// The analysis card for a template's kind.
    fn card(&self, domain: Domain) -> String {
        match domain {
            Domain::Op => ".op".to_owned(),
            Domain::Tran => format!(".tran {} {}", spice(self.tstop / 2000.0), spice(self.tstop)),
            Domain::Ac => ".ac dec 50 10 10meg".to_owned(),
            Domain::Noise => format!(".noise {} {} dec 20 10 100k", self.out, self.source),
            Domain::Four => format!(".four {} {}", spice(self.freq), self.out),
            Domain::Dc => format!(".dc {} 0 5 10m", self.source),
        }
    }
}

/// Kind of analysis and statements of a template; `#` ends every name it
/// gives, to be replaced by what makes the names free.
fn template(name: &str, s: &Subject) -> (Domain, String) {
    let (out, input) = (&s.out, &s.input);
    let part = |f: &str| out.replacen("v(", &format!("{f}("), 1);
    match name {
        "rise" => (
            Domain::Tran,
            format!(
                ".meas tran bottom# MIN {out}\n.meas tran top# MAX {out}\n\
                 .meas tran rise# TRIG {out} VAL='bottom#+0.1*(top#-bottom#)' RISE=1\n\
                 + TARG {out} VAL='bottom#+0.9*(top#-bottom#)' RISE=1"
            ),
        ),
        "delay" => (
            Domain::Tran,
            format!(
                ".meas tran in_low# MIN {input}\n.meas tran in_high# MAX {input}\n\
                 .meas tran out_low# MIN {out}\n.meas tran out_high# MAX {out}\n\
                 .meas tran delay# TRIG {input} VAL='(in_low#+in_high#)/2' CROSS=1\n\
                 + TARG {out} VAL='(out_low#+out_high#)/2' CROSS=1"
            ),
        ),
        "overshoot" => (
            Domain::Tran,
            format!(
                ".meas tran start# FIND {out} AT=0\n.meas tran final# FIND {out} AT={t}\n\
                 .meas tran peak# MAX {out}\n\
                 .meas tran overshoot# PARAM='100*(peak#-final#)/(final#-start#)' HIGH=10",
                t = spice(s.tstop)
            ),
        ),
        "settling" => (
            Domain::Tran,
            format!(
                ".meas tran last# FIND {out} AT={t}\n\
                 .meas tran settled# WHEN par('abs({out}-last#)')='0.01*abs(last#)' FALL=LAST",
                t = spice(s.tstop)
            ),
        ),
        "average" => (
            Domain::Tran,
            format!(
                ".meas tran average# AVG {out}\n.meas tran effective# RMS {out}\n\
                 .meas tran span# PP {out}"
            ),
        ),
        "frequency" => (
            Domain::Tran,
            format!(
                ".meas tran middle# AVG {out}\n\
                 .meas tran period# TRIG {out} VAL='middle#' RISE=1\n\
                 + TARG {out} VAL='middle#' RISE=2\n\
                 .meas tran frequency# PARAM='1/period#'"
            ),
        ),
        "power" => (
            Domain::Tran,
            format!(
                ".meas tran power# AVG par('-{input}*i({})')",
                s.source.to_ascii_lowercase()
            ),
        ),
        "corner" => (
            Domain::Ac,
            format!(
                ".meas ac gain# MAX {db}\n.meas ac corner# WHEN {db}='gain#-3.0103' FALL=LAST",
                db = part("vdb")
            ),
        ),
        "margin" => (
            Domain::Ac,
            format!(
                ".meas ac unity# WHEN {db}=0 FALL=1\n\
                 .meas ac margin# FIND par('180+{vp}') WHEN {db}=0 FALL=1 LOW=45",
                db = part("vdb"),
                vp = part("vp")
            ),
        ),
        "noise" => (
            Domain::Noise,
            ".meas noise out_noise# FIND onoise_total\n.meas noise at_1k# FIND onoise AT=1k"
                .to_owned(),
        ),
        "thd" => (
            Domain::Four,
            format!(".meas four distortion# FIND thd({out}) HIGH=1"),
        ),
        _ => (Domain::Op, format!(".meas op level# FIND {out}")),
    }
}

/// `text` with template `name` added: under a heading, with an analysis
/// card if there is none of its kind, and with names that are free.
fn with_template(text: &str, name: &str, title: &str, s: &Subject) -> String {
    let (domain, lines) = template(name, s);
    let words: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map(str::to_ascii_lowercase)
        .collect();
    let free = |end: &str| {
        let names = lines.split_whitespace().filter(|w| w.ends_with('#'));
        let mut names = names.map(|w| w.replace('#', end));
        names.all(|n| !words.contains(&n))
    };
    let end = (1..1000)
        .map(|k| if k == 1 { String::new() } else { k.to_string() })
        .find(|end| free(end))
        .unwrap_or_default();
    let mut out = text.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&format!("* {title}\n"));
    let card = format!(".{}", domain.word());
    let has_card = text.lines().any(|l| {
        let first = l.split_whitespace().next().unwrap_or_default();
        first.eq_ignore_ascii_case(&card)
    });
    if !has_card {
        out.push_str(&s.card(domain));
        out.push('\n');
    }
    out.push_str(&lines.replace('#', &end));
    out.push('\n');
    out
}

/// A tick, a cross or, for a value without limits, a dot: told apart by
/// their shape too.
fn verdict(ui: &mut egui::Ui, pal: &Palette, o: &MeasureOutcome) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
    let at = |x: f32, y: f32| r.min + vec2(r.width() * x, r.height() * y);
    let line = |points: &[(f32, f32)], c: Color32| {
        let points = points.iter().map(|(x, y)| at(*x, *y)).collect();
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(2.2, c)));
    };
    if !o.ok {
        line(&[(0.2, 0.2), (0.8, 0.8)], pal.error);
        line(&[(0.8, 0.2), (0.2, 0.8)], pal.error);
    } else if o.low.is_some() || o.high.is_some() {
        line(&[(0.15, 0.5), (0.4, 0.78), (0.86, 0.2)], pal.ok);
    } else {
        ui.painter().circle_filled(r.center(), 2.5, pal.text_dim);
    }
    resp
}

impl CircuitCraftApp {
    /// Names of the measurements in the design's script.
    pub(super) fn measure_names(&self) -> Vec<String> {
        cc_engine::parse_measure_script(&self.session.doc.measure_script)
            .map(|s| s.measures.into_iter().map(|m| m.name).collect())
            .unwrap_or_default()
    }

    /// Shows the design's script after it changed elsewhere (an opened
    /// file, undo), and looks for mistakes in the edited one.
    fn follow_script(&mut self) {
        let (doc, m) = (&self.session.doc, &mut self.measure);
        if doc.measure_script != m.stored {
            m.stored.clone_from(&doc.measure_script);
            m.text.clone_from(&doc.measure_script);
            m.refused = None;
        }
        let lang = self.tr.lang();
        if m.checked != m.text || m.checked_in != lang {
            m.checked.clone_from(&m.text);
            m.checked_in = lang;
            m.problem = cc_engine::parse_measure_script(&m.text)
                .err()
                .map(|e| located(&e.detail()))
                .map(|(line, what)| (line, self.tr.explain(&what)));
        }
    }

    /// Keeps the edited script with the design. A script with a mistake
    /// stays in the editor alone; then this is `false`.
    pub(super) fn keep_script(&mut self) -> bool {
        self.follow_script();
        if self.measure.problem.is_some() {
            return false;
        }
        let text = self.measure.text.clone();
        let blank = text.trim().is_empty() && self.measure.stored.is_empty();
        if text != self.measure.stored && !blank {
            if self
                .exec("sim.set_measure_script", json!({ "script": text }))
                .is_none()
            {
                return false;
            }
            self.measure
                .stored
                .clone_from(&self.session.doc.measure_script);
        }
        true
    }

    fn run_measure(&mut self) {
        if self.keep_script() {
            self.show_measure(json!({ "temp": self.temp_c }));
        }
    }

    /// Runs the design's script and opens the tab.
    pub(super) fn show_measure(&mut self, params: Value) {
        self.tab = Tab::Measure;
        self.follow_script();
        self.simulate("sim.measure", params, super::Then::Measure);
    }

    fn forget_marks(&mut self) {
        let m = &mut self.measure;
        m.curves.clear();
        m.older.clear();
        m.picked = 0;
        m.refused = None;
    }

    /// The script did not run, for the reason given.
    pub(super) fn measure_refused(&mut self, why: Option<String>) {
        self.forget_marks();
        self.measure.refused = why;
    }

    /// Prepares the curves and marks of the results that just came.
    pub(super) fn measured(&mut self) {
        self.forget_marks();
        let m = &mut self.measure;
        let all = self.session.last_measure.as_deref().unwrap_or(&[]);
        // What failed is what one wants to look at, else what one did.
        let same = all.iter().position(|o| o.name == m.looked_at);
        let bad = |k: &usize| all.get(*k).is_some_and(|o| !o.ok);
        let failed = same.filter(bad).or(all.iter().position(|o| !o.ok));
        m.picked = failed.or(same).unwrap_or(0);
        // Only the last run of a kind is still there to be drawn.
        if let Ok(script) = cc_engine::parse_measure_script(&self.session.doc.measure_script) {
            let kind = |k: usize| script.runs.get(k).map(|r| Domain::of(&r.directive));
            let replaced = |k: usize| (k + 1..script.runs.len()).any(|j| kind(j) == kind(k));
            let list = script.measures.iter().enumerate();
            m.older = list
                .filter(|(_, x)| x.run.is_some_and(replaced))
                .map(|(i, _)| i)
                .collect();
        }
        for (i, o) in all.iter().enumerate() {
            for signal in o.marks.iter().filter_map(|k| k.signal.as_ref()) {
                let key = (o.domain.word(), signal.clone());
                if m.older.contains(&i) || m.curves.contains_key(&key) {
                    continue;
                }
                if m.curves.len() < MAX_CURVES
                    && let Some(mut t) = cc_engine::measure_trace(&self.session, o.domain, signal)
                {
                    let step = t.x.len().div_ceil(CURVE_POINTS).max(1);
                    t.x = t.x.iter().step_by(step).copied().collect();
                    t.y = t.y.iter().step_by(step).copied().collect();
                    if t.x.first() > t.x.last() {
                        t.x.reverse();
                        t.y.reverse();
                    }
                    if t.log {
                        for x in &mut t.x {
                            *x = x.log10();
                        }
                    }
                    m.curves.insert(key, t);
                }
            }
        }
    }

    /// The Measurements tab.
    pub(super) fn measure(&mut self, ui: &mut egui::Ui) {
        self.follow_script();
        let pal = self.pal();
        ui.add_space(4.0);
        let (mut run, mut add, mut copy) = (false, None, false);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let ready = self.measure.problem.is_none() && !self.measure.text.trim().is_empty();
            ui.add_enabled_ui(ready, |ui| {
                run = ui.button(self.t("measure.run")).clicked();
            });
            ui.menu_button(self.t("measure.add"), |ui| {
                for name in TEMPLATES {
                    if ui.button(self.t(&format!("measure.t.{name}"))).clicked() {
                        add = Some(name);
                        ui.close();
                    }
                }
            });
            if let Some(all) = &self.session.last_measure {
                copy = ui.button(self.t("measure.copy")).clicked();
                ui.separator();
                let bad = all.iter().filter(|o| !o.ok).count();
                let tested = all.iter().any(|o| o.low.is_some() || o.high.is_some());
                let (c, text) = if bad == 0 && !tested {
                    (pal.text_dim, self.t("measure.untested"))
                } else if bad == 0 {
                    (pal.ok, self.t("measure.passed"))
                } else {
                    let (n, of) = (bad.to_string(), all.len().to_string());
                    let args = [("count", n.as_str()), ("total", of.as_str())];
                    (pal.error, self.tr.tf("measure.failed", &args))
                };
                ui.label(egui::RichText::new(text).strong().color(c));
            }
        });
        ui.add_space(2.0);
        if let Some(name) = add {
            let subject = Subject::of(self.flat(), &self.voltage_signals(), self.tstop_s);
            let title = self.t(&format!("measure.t.{name}"));
            self.measure.text = with_template(&self.measure.text, name, &title, &subject);
            self.keep_script();
        }
        if copy {
            let heads = ["name", "value", "unit", "low", "high", "ok"];
            let heads = heads.map(|h| self.t(&format!("measure.col.{h}")));
            let all = self.session.last_measure.as_deref().unwrap_or(&[]);
            ui.ctx().copy_text(as_table(all, &heads));
            let line = self.t("measure.copied");
            self.log_line(true, line);
        }
        let half = (ui.available_width() * 0.46).max(260.0);
        // The results keep room when the window shrinks.
        let most = (ui.available_width() - 380.0).max(200.0);
        let mut left = false;
        egui::Panel::left("measure_script")
            .resizable(true)
            .default_size(half)
            .max_size(most)
            .frame(egui::Frame::new().fill(pal.panel))
            .show(ui, |ui| {
                section(ui, pal, self.tr.t("measure.script"));
                left = self.script_editor(ui);
            });
        if left {
            self.keep_script();
        }
        self.measure_results(ui);
        if run {
            self.run_measure();
        }
    }

    /// The script's editor; returns whether it was just left.
    fn script_editor(&mut self, ui: &mut egui::Ui) -> bool {
        let pal = self.pal();
        let picked = self
            .session
            .last_measure
            .as_ref()
            .and_then(|all| all.get(self.measure.picked))
            .map(|o| o.line);
        let wrong = self.measure.problem.as_ref().and_then(|p| p.0);
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
            let mut job = egui::text::LayoutJob::default();
            let mut in_picked = false;
            for (k, line) in buf.as_str().split_inclusive('\n').enumerate() {
                let n = Some(k + 1);
                // `+` goes on with the statement above.
                in_picked = n == picked || (in_picked && line.trim_start().starts_with('+'));
                let background = if n == wrong {
                    pal.error.gamma_multiply(0.25)
                } else if in_picked {
                    pal.select.gamma_multiply(0.3)
                } else {
                    Color32::TRANSPARENT
                };
                // A card's word stands out, comments step back.
                let start = line.trim_start();
                let word = if start.starts_with('.') {
                    let skipped = line.len() - start.len();
                    let len = start.find(char::is_whitespace).unwrap_or(start.len());
                    skipped + len
                } else {
                    0
                };
                let rest = if start.starts_with('*') {
                    pal.text_dim
                } else {
                    pal.text
                };
                let (head, tail) = line.split_at_checked(word).unwrap_or(("", line));
                for (part, color) in [(head, pal.accent), (tail, rest)] {
                    if !part.is_empty() {
                        let format = egui::TextFormat {
                            font_id: FontId::monospace(13.0),
                            color,
                            background,
                            ..Default::default()
                        };
                        job.append(part, 0.0, format);
                    }
                }
            }
            job.wrap.max_width = f32::INFINITY;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        // Below the text, which so stays where it is while one types.
        if let Some((line, what)) = &self.measure.problem {
            egui::Panel::bottom("measure_problem")
                .resizable(false)
                .frame(egui::Frame::new().fill(pal.panel))
                .show(ui, |ui| {
                    padded(ui, |ui| {
                        let text = match line {
                            Some(n) => {
                                let args = [("line", &*n.to_string()), ("message", what.as_str())];
                                self.tr.tf("measure.problem", &args)
                            }
                            None => what.clone(),
                        };
                        ui.colored_label(pal.error, text);
                        let note = egui::RichText::new(self.tr.t("measure.not_kept")).small();
                        ui.label(note.color(pal.text_dim));
                    });
                });
        }
        let hint = self.tr.t("measure.empty");
        let scroll = egui::ScrollArea::both()
            .id_salt("measure_source")
            .auto_shrink([false, false]);
        let out = scroll.show(ui, |ui| {
            let size = vec2(0.0, ui.available_height());
            let blank = self.measure.text.is_empty();
            let r = ui.add(
                egui::TextEdit::multiline(&mut self.measure.text)
                    // Its own id: it keeps the keyboard when a message appears.
                    .id(egui::Id::unique("measure_text"))
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .min_size(size)
                    .layouter(&mut layouter),
            );
            if blank {
                let galley = ui.painter().layout(
                    hint.to_owned(),
                    FontId::proportional(13.0),
                    pal.text_dim,
                    (r.rect.width() - 16.0).max(80.0),
                );
                let at = r.rect.min + vec2(8.0, 26.0);
                ui.painter().galley(at, galley, pal.text_dim);
            }
            r.lost_focus()
        });
        out.inner
    }

    /// The table of results over the curve of the picked one.
    fn measure_results(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let tr = &self.tr;
        let m = &mut self.measure;
        let Some(all) = &self.session.last_measure else {
            ui.centered_and_justified(|ui| match &m.refused {
                Some(why) => ui.colored_label(pal.error, why),
                None => ui.label(egui::RichText::new(tr.t("measure.none")).color(pal.text_dim)),
            });
            return;
        };
        m.picked = m.picked.min(all.len().saturating_sub(1));
        section(ui, pal, tr.t("measure.results"));
        let table = (all.len() as f32 + 1.0) * 24.0 + 14.0;
        egui::ScrollArea::vertical()
            .id_salt("measure_table")
            .max_height(table.min(ui.available_height() * 0.55))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                padded(ui, |ui| {
                    egui::Grid::new("measure_grid")
                        .num_columns(4)
                        .striped(true)
                        .min_row_height(20.0)
                        .spacing(vec2(16.0, 4.0))
                        .show(ui, |ui| {
                            ui.label("");
                            for key in ["name", "value", "limits"] {
                                ui.strong(tr.t(&format!("measure.col.{key}")));
                            }
                            ui.end_row();
                            for (i, o) in all.iter().enumerate() {
                                let state = match (&o.error, o.ok, o.low.or(o.high)) {
                                    (Some(_), ..) => "measure.missing",
                                    (_, false, _) => "measure.outside",
                                    (_, _, Some(_)) => "measure.inside",
                                    _ => "measure.free",
                                };
                                verdict(ui, pal, o).on_hover_text(tr.t(state));
                                if ui.selectable_label(i == m.picked, &o.name).clicked() {
                                    m.picked = i;
                                }
                                match o.value {
                                    Some(v) => {
                                        let text = egui::RichText::new(amount(v, &o.unit)).strong();
                                        ui.label(if o.ok { text } else { text.color(pal.error) });
                                    }
                                    None => {
                                        ui.colored_label(pal.error, tr.t("measure.missing"));
                                    }
                                }
                                ui.label(limits(o));
                                ui.end_row();
                            }
                        });
                });
            });
        let Some(o) = all.get(m.picked) else { return };
        if m.looked_at != o.name {
            m.looked_at.clone_from(&o.name);
        }
        section(ui, pal, &o.name);
        let note = if o.error.is_some() {
            None
        } else if m.older.contains(&m.picked) {
            Some("measure.older")
        } else if o.marks.is_empty() {
            Some("measure.no_curve")
        } else {
            None
        };
        if let Some(why) = &o.error {
            padded(ui, |ui| ui.colored_label(pal.error, tr.explain(why)));
        } else if let Some(key) = note {
            padded(ui, |ui| {
                ui.label(egui::RichText::new(tr.t(key)).color(pal.text_dim))
            });
            return;
        }
        // The signals the statement names, once each.
        let mut curves: Vec<(&String, &MeasureTrace)> = Vec::new();
        for signal in o.marks.iter().filter_map(|k| k.signal.as_ref()) {
            let t = m.curves.get(&(o.domain.word(), signal.clone()));
            if let Some(t) = t
                && !curves.iter().any(|(s, _)| *s == signal)
            {
                curves.push((signal, t));
            }
        }
        let Some((_, first)) = curves.first().copied() else {
            return;
        };
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        // Volts and degrees do not share an axis.
        curves.retain(|(_, t)| t.unit == first.unit && t.x.len() == first.x.len());
        draw(ui, pal, rect, o, &curves);
    }
}

/// The curves with the points the measurement found.
fn draw(
    ui: &mut egui::Ui,
    pal: &Palette,
    rect: Rect,
    o: &MeasureOutcome,
    curves: &[(&String, &MeasureTrace)],
) {
    let Some((_, first)) = curves.first() else {
        return;
    };
    let place = |x: f64| if first.log { x.log10() } else { x };
    let ys = curves.iter().flat_map(|(_, t)| t.y.iter().copied());
    let marked = || {
        let known = |s: &Option<String>| curves.iter().position(|(c, _)| s.as_ref() == Some(*c));
        o.marks
            .iter()
            .filter_map(move |k| Some((k, known(&k.signal)?)))
    };
    let (Some((lo, hi)), Some(a), Some(b)) = (
        Axis::fit(ys.chain(marked().map(|(k, _)| k.y))),
        first.x.first().copied(),
        first.x.last().copied(),
    ) else {
        return;
    };
    let x = Axis {
        lo: a,
        hi: if b > a { b } else { a + 1e-15 },
        log: first.log,
        unit: &first.x_unit,
    };
    let y = Axis {
        lo,
        hi,
        log: false,
        unit: &first.unit,
    };
    let names: Vec<(String, Color32)> = curves
        .iter()
        .enumerate()
        .map(|(k, (s, _))| ((*s).clone(), pal.trace(k)))
        .collect();
    let legend = Rect::from_min_size(rect.min, vec2(rect.width(), 24.0));
    let below = Rect::from_min_max(rect.min + vec2(0.0, 24.0), rect.max);
    let chart = Chart::new(ui, below, pal, x, y);
    for ((_, t), (_, c)) in curves.iter().zip(&names) {
        chart.curve(&t.x, &t.y, Stroke::new(1.8, *c));
    }
    for (k, i) in marked() {
        chart.mark(place(k.x), k.y, pal.cursor, pal.trace(i));
    }
    let rows: Vec<_> = curves
        .iter()
        .zip(&names)
        .map(|((_, t), (n, c))| (n.clone(), *c, t.y.clone()))
        .collect();
    chart.readout(ui, pal, &first.x, &rows);
    ui.scope_builder(egui::UiBuilder::new().max_rect(legend), |ui| {
        ui.painter().rect_filled(legend, 0.0, pal.window);
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            for (name, c) in &names {
                swatch(ui, *c);
                ui.label(name);
            }
            // Two events: the result lies between them.
            let mut xs: Vec<f64> = marked().map(|(k, _)| k.x).collect();
            xs.sort_by(f64::total_cmp);
            xs.dedup();
            let mut xs = xs.into_iter().map(|x| short(x, &first.x_unit));
            if let Some(from) = xs.next() {
                let to = xs.next().map(|t| format!(" … {t}")).unwrap_or_default();
                let text = egui::RichText::new(format!("@ {from}{to}"));
                ui.label(text.color(pal.text_dim));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_engine::{Registry, Session};

    #[test]
    fn values_and_limits_read_well() {
        assert_eq!(amount(5.690_313, ""), "5.69");
        assert_eq!(amount(-38.774_8, "dB"), "-38.77 dB");
        assert_eq!(amount(0.000_231_4, "dB"), "0.0002314 dB");
        assert_eq!(amount(61.25, "°"), "61.25°");
        assert_eq!(amount(3.040_52e-4, "s"), "304.1 µs");
        assert_eq!(amount(1122.19, "Hz"), "1.122 kHz");
        assert_eq!(amount(0.0, ""), "0");
        assert_eq!(amount(1.5e9, ""), "1.500e9");
        assert_eq!(spice(2.5e-6), "2.5u");
        assert_eq!(spice(1e7), "10meg");
        assert_eq!(
            located("invalid parameters: script line 12: no such thing: x"),
            (Some(12), "no such thing: x".to_owned())
        );
        assert_eq!(located("other"), (None, "other".to_owned()));
        let o = MeasureOutcome {
            name: "corner".into(),
            line: 3,
            domain: Domain::Ac,
            value: Some(1122.5),
            unit: "Hz".into(),
            low: Some(1e3),
            high: Some(1.2e3),
            ok: true,
            error: None,
            marks: Vec::new(),
        };
        assert_eq!(limits(&o), "1 kHz … 1.2 kHz");
        let heads = ["a", "b"].map(str::to_owned);
        assert_eq!(
            as_table(&[o], &heads),
            "a\tb\ncorner\t1122.5\tHz\t1000\t1200\tok\n"
        );
    }

    /// Every template measures something in one of these examples, twice
    /// in one script too.
    #[test]
    fn every_template_measures_what_it_says() {
        let reg = Registry::builtin();
        let mut wanting: Vec<&str> = TEMPLATES.to_vec();
        for (example, out) in [("filter_spec", "v(out)"), ("ce_amplifier", "v(c)")] {
            let mut s = Session::new();
            let name = json!({ "name": example });
            reg.call(&mut s, "document.load_example", &name).unwrap();
            let sch = &s.doc.schematic;
            let subject = Subject::of(sch, &["v(in)".into(), out.into()], 5e-3);
            assert_eq!(subject.input, "v(in)", "{example}");
            wanting.retain(|t| {
                let once = with_template("", t, "Title", &subject);
                let twice = with_template(&once, t, "Title", &subject);
                let script = json!({ "script": twice });
                let out = reg.call(&mut s, "sim.measure", &script);
                let out = out.unwrap_or_else(|e| panic!("{t}: {e}\n{twice}"));
                let list = out["results"].as_array().unwrap();
                assert_eq!(list.len() % 2, 0, "{twice}");
                list.iter().any(|r| r["value"].is_null())
            });
        }
        assert!(wanting.is_empty(), "{wanting:?}");
    }
}
