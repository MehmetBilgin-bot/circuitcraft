//! Simulations under way: the window starts them beside itself
//! ([`cc_engine::job`]), shows how far they are with a button to stop them,
//! and takes in the result when it is there.

use super::{CircuitCraftApp, LogLine, StepAnalysis, StepForm, Tab, field, shows_signal};
use cc_engine::job::Job;
use cc_i18n::Catalog;
use egui::{Align2, vec2};
use serde_json::Value;
use std::time::Duration;

/// A run this short ends within the frame that started it, without any
/// sign of a run on the screen.
const AT_ONCE: Duration = Duration::from_millis(30);
/// How often the window looks in on a run.
const LOOK_IN: Duration = Duration::from_millis(50);
/// Seconds after which the progress panel shows.
const PANEL_AFTER: f64 = 0.25;
/// Fraction and seconds from which the remaining time can be told.
const FORESEEABLE: (f64, f64) = (0.02, 2.0);

/// What the window does with the result.
#[derive(Debug)]
pub(super) enum Then {
    Op,
    Tran,
    Ac,
    Dc,
    /// The analysis an example or an opened deck suggests: whether it is
    /// about currents, and the signals shown first (none: all).
    Suggested {
        currents: Option<bool>,
        first: Vec<String>,
    },
    Step(StepForm),
    Noise,
    Fourier,
    Measure,
    MonteCarlo,
    /// Typed into the console, which prints the answer.
    Console,
}

/// The simulation under way.
#[derive(Debug)]
pub(super) struct Running {
    job: Job,
    then: Then,
    /// egui's time of the first frame that saw the run.
    since: Option<f64>,
}

/// `m:ss`, or `h:mm:ss` from an hour on.
fn clock(seconds: f64) -> String {
    let s = seconds.clamp(0.0, 3.6e6) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Seconds a run still takes, once that can be told from its pace.
fn remaining(progress: f64, elapsed: f64) -> Option<f64> {
    let (fraction, seconds) = FORESEEABLE;
    (progress >= fraction && elapsed >= seconds)
        .then(|| elapsed * (1.0 - progress).max(0.0) / progress)
}

/// `sim.run_tran` in the words of the user interface.
fn name_of(tr: &Catalog, id: &str) -> String {
    let short = id.strip_prefix("sim.").unwrap_or(id);
    tr.t(&format!("run.name.{short}")).to_owned()
}

impl CircuitCraftApp {
    /// Runs a simulation command beside the window; `then` takes in the
    /// result. One runs at a time: a new one takes the place of another,
    /// and the same one again changes nothing.
    pub(super) fn simulate(&mut self, id: &str, params: Value, then: Then) {
        if let Some(r) = &mut self.running
            && r.job.id() == id
            && *r.job.params() == params
            && r.job.fits(&self.session)
        {
            return;
        }
        self.end_run("run.replaced");
        self.stop_live();
        let job = Job::start(&self.registry, &self.session, id, &params);
        self.follow(job, then);
    }

    fn follow(&mut self, job: Job, then: Then) {
        // Without threads the next frames say first that the window will
        // stand still; see `run_tick`.
        let here = job.holds_up();
        self.running = Some(Running {
            job,
            then,
            since: None,
        });
        if !here {
            self.look_in(AT_ONCE);
        }
    }

    /// Ends the simulation under way, if there is one, and says why.
    pub(super) fn end_run(&mut self, why: &str) {
        if let Some(r) = self.running.take() {
            // Dropping the job stops it.
            let name = name_of(&self.tr, r.job.id());
            let text = self.tr.tf(why, &[("name", &name)]);
            self.log.push(LogLine {
                hint: true,
                ok: true,
                text,
            });
        }
    }

    /// Takes in the result of the simulation if it is there within `wait`.
    pub(super) fn look_in(&mut self, wait: Duration) {
        let Some(r) = &mut self.running else { return };
        if !r.job.fits(&self.session) {
            self.end_run("run.outdated");
            return;
        }
        let Some(out) = r.job.finish(&mut self.session, wait) else {
            return;
        };
        let Some(r) = self.running.take() else {
            return;
        };
        match out {
            Ok(v) => {
                self.log.push(LogLine {
                    hint: false,
                    ok: true,
                    text: self.tr.tf("log.ok", &[("command", r.job.id())]),
                });
                self.finished(r.job.id(), r.then, &v);
            }
            Err(e) => {
                self.log_error(r.job.id(), &e);
                let last = self.log.iter().rev().find(|l| !l.ok && !l.hint);
                let text = last.map(|l| l.text.clone());
                match r.then {
                    Then::Measure => self.measure_refused(text),
                    Then::MonteCarlo => self.mc_form.problem = text,
                    _ => {}
                }
            }
        }
    }

    /// Shows the result of command `id`.
    fn finished(&mut self, id: &str, then: Then, out: &Value) {
        match then {
            Then::Op => self.show_op(),
            Then::Tran => {
                self.board_reports.take_run(out);
                self.hide_part_internals();
                self.tab = Tab::Scope;
            }
            Then::Ac => {
                self.hide_part_internals();
                self.tab = Tab::Bode;
            }
            Then::Dc => {
                self.tab = Tab::Dc;
                self.dc_open = false;
            }
            Then::Suggested { currents, first } => {
                self.finished_suggested(id, currents, &first, out);
            }
            Then::Step(form) => self.show_step(&form, out),
            Then::Noise => {
                self.tab = Tab::Noise;
                self.noise_form.open = false;
            }
            Then::Fourier => {
                self.fourier_form.shown = 0;
                self.tab = Tab::Fourier;
                self.fourier_form.open = false;
            }
            Then::Measure => self.measured(),
            Then::MonteCarlo => {
                self.mc_form.shown = 0;
                self.mc_form.problem = None;
                self.tab = Tab::MonteCarlo;
                self.mc_form.open = false;
            }
            Then::Console => self.print_answer(out),
        }
    }

    /// Signals but those in `first` start hidden, if it names any.
    fn show_first(&mut self, first: &[String], names: Vec<String>) {
        if !first.is_empty() {
            let others = names.into_iter().filter(|n| !first.contains(n));
            self.hidden.extend(others);
        }
    }

    fn finished_suggested(
        &mut self,
        id: &str,
        currents: Option<bool>,
        first: &[String],
        out: &Value,
    ) {
        match id {
            "sim.run_tran" => {
                self.board_reports.take_run(out);
                self.scope_currents = currents.unwrap_or(false);
                self.hide_part_internals();
                let tran = self.session.last_tran.iter();
                let names = tran.flat_map(|r| r.signals.keys()).cloned().collect();
                self.show_first(first, names);
                self.tab = Tab::Scope;
            }
            "sim.run_dc" => {
                // Without a hint show the device currents, except against
                // temperature; the source current (SPICE sign convention,
                // negative) starts hidden.
                self.dc_currents = currents.unwrap_or(!self.dc_form.is_temperature());
                let src = format!("i({})", self.dc_form.source.to_ascii_lowercase());
                self.hidden.insert(src);
                self.tab = Tab::Dc;
            }
            "sim.run_ac" => {
                self.hide_part_internals();
                let ac = self.session.last_ac.iter();
                let names = ac.flat_map(|r| r.signals.keys()).cloned().collect();
                self.show_first(first, names);
                self.tab = Tab::Bode;
            }
            _ => self.tab = Tab::Schematic,
        }
    }

    /// The plots of a parameter sweep started with the settings `f`.
    fn show_step(&mut self, f: &StepForm, out: &Value) {
        let unit = field(field(out, "units"), &f.signal);
        self.dc_unit = unit.as_str().unwrap_or_default().to_owned();
        self.hidden.clear();
        let currents = shows_signal(&f.signal, true);
        match f.analysis {
            StepAnalysis::Tran => {
                self.scope_currents = currents;
                self.tab = Tab::Scope;
            }
            StepAnalysis::Ac => self.tab = Tab::Bode,
            StepAnalysis::Op | StepAnalysis::Fourier | StepAnalysis::Measure => {
                // The x axis is the stepped value.
                self.dc_form.source.clone_from(&f.target);
                self.dc_currents = currents;
                self.tab = Tab::Dc;
            }
            StepAnalysis::Dc => {
                self.dc_currents = currents;
                self.tab = Tab::Dc;
            }
        }
        self.step_open = false;
    }

    /// One frame of the simulation under way: its result, else how far it
    /// is, over the bottom of the plots.
    pub(super) fn run_tick(&mut self, ctx: &egui::Context) {
        // egui measures a new panel in its first frame and draws it in the
        // second, which has to come before the window stands still.
        let first = |r: &Running| r.since.is_none() && r.job.holds_up();
        if !self.running.as_ref().is_some_and(first) {
            self.look_in(Duration::ZERO);
        }
        let Some(r) = &mut self.running else { return };
        ctx.request_repaint_after(LOOK_IN);
        let now = ctx.input(|i| i.time);
        let elapsed = now - *r.since.get_or_insert(now);
        // Without threads the window stands still from the next frame on.
        let here = r.job.holds_up();
        if elapsed < PANEL_AFTER && !here {
            return;
        }
        let progress = r.job.progress();
        let name = name_of(&self.tr, r.job.id());
        let left = remaining(progress, elapsed);
        let mut stop = false;
        let pal = self.pal();
        let tr = &self.tr;
        egui::Window::new("run_panel")
            .id(egui::Id::unique("run_panel"))
            .title_bar(false)
            .resizable(false)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -170.0))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr.tf("run.title", &[("name", &name)])).strong());
                    if progress > 0.0 {
                        let percent = format!("{:.0}", (100.0 * progress).floor());
                        let text = tr.tf("run.percent", &[("percent", &percent)]);
                        let right = egui::Layout::right_to_left(egui::Align::Center);
                        ui.with_layout(right, |ui| ui.label(text));
                    }
                });
                if here {
                    ui.label(tr.t("run.here"));
                    return;
                }
                if progress > 0.0 {
                    let bar = egui::ProgressBar::new(progress as f32);
                    ui.add(bar.desired_height(8.0).fill(pal.accent));
                }
                ui.horizontal(|ui| {
                    let mut text = tr.tf("run.elapsed", &[("time", &clock(elapsed))]);
                    if let Some(left) = left {
                        text.push_str(" · ");
                        text.push_str(&tr.tf("run.left", &[("time", &clock(left))]));
                    }
                    ui.label(egui::RichText::new(text).color(pal.text_dim));
                    let right = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(right, |ui| {
                        stop = ui
                            .button(tr.t("run.stop"))
                            .on_hover_text("Shift+F5")
                            .clicked();
                    });
                });
            });
        if stop {
            self.end_run("run.stopped");
        }
    }
}

/// Solver steps of the first segment of a live simulation.
pub(super) const FIRST_BUDGET: u32 = 400;
/// Seconds one frame may spend on the live simulation.
const FRAME_SHARE: f64 = 0.02;

/// The solver steps the next live segment may take: about as many as fit
/// in the frame's share, going by the last segment, which took `spent`
/// seconds and was cut short by its budget if `partial`.
pub(super) fn next_budget(budget: u32, spent: f64, partial: bool) -> u32 {
    if !partial && spent <= FRAME_SHARE {
        return budget;
    }
    let pace = (FRAME_SHARE / spent.max(1e-6)).clamp(0.1, 4.0);
    (f64::from(budget) * pace).clamp(1.0, 1e6) as u32
}

/// At most about `4 · columns` points of the curve `ys` over ascending or
/// descending `xs`: of the points that fall in the same of `columns` equal
/// parts of the x range the first, the lowest, the highest and the last,
/// which draw the same picture as all of them. Values that are not finite
/// are left out.
pub(super) fn thinned(xs: &[f64], ys: &[f64], columns: usize) -> Vec<(f64, f64)> {
    let points = xs.iter().copied().zip(ys.iter().copied());
    let points = points.filter(|(x, y)| x.is_finite() && y.is_finite());
    if xs.len() <= 4 * columns {
        return points.collect();
    }
    let (a, b) = (
        xs.first().copied().unwrap_or(0.0),
        xs.last().copied().unwrap_or(0.0),
    );
    let scale = columns as f64 / (b - a);
    // Per column: the points kept, with their place in the curve.
    type Kept = [(usize, (f64, f64)); 4];
    let mut out = Vec::with_capacity(4 * columns);
    let flush = |kept: Option<Kept>, out: &mut Vec<(f64, f64)>| {
        let Some(mut kept) = kept else { return };
        kept.sort_by_key(|k| k.0);
        let mut last = None;
        for (i, p) in kept {
            if last != Some(i) {
                out.push(p);
            }
            last = Some(i);
        }
    };
    let mut kept: Option<Kept> = None;
    let mut column = f64::NAN;
    for (i, p) in points.enumerate() {
        let c = ((p.0 - a) * scale).floor();
        match &mut kept {
            Some([_, low, high, last]) if c == column => {
                if p.1 < low.1.1 {
                    *low = (i, p);
                }
                if p.1 > high.1.1 {
                    *high = (i, p);
                }
                *last = (i, p);
            }
            _ => {
                flush(kept.take(), &mut out);
                kept = Some([(i, p); 4]);
                column = c;
            }
        }
    }
    flush(kept, &mut out);
    out
}

#[cfg(test)]
mod tests;
