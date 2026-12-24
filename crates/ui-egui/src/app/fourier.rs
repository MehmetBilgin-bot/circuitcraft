//! Distortion analysis: its settings window and the Distortion tab. Runs
//! `sim.run_fourier` and draws what the session keeps of the last run.

use super::stats::{Axis, Chart, short, swatch};
use super::{CircuitCraftApp, Tab, field, padded, section, si_drag_or};
use egui::{Align2, Color32, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

/// Bars end here (dB below the fundamental): what is lower drowns in the
/// solver's own error.
const FLOOR_DB: f64 = -140.0;

/// How the bars are measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scale {
    /// Against the fundamental, in dB.
    Decibel,
    /// Peak values in volts or amperes.
    Peak,
}

/// Settings of the distortion window.
#[derive(Debug, Clone)]
pub(super) struct FourierForm {
    pub(super) open: bool,
    /// The analysed signals; an empty second one is none.
    signals: [String; 2],
    /// Fundamental (Hz); 0 takes it from the sources.
    freq: f64,
    harmonics: u32,
    max_periods: u32,
    scale: Scale,
    /// Signal whose table the tab shows.
    shown: usize,
}

impl Default for FourierForm {
    fn default() -> Self {
        Self {
            open: false,
            signals: ["v(out)".into(), String::new()],
            freq: 0.0,
            harmonics: 9,
            max_periods: 500,
            scale: Scale::Decibel,
            shown: 0,
        }
    }
}

/// `part` against `whole` in dB, not below [`FLOOR_DB`].
fn decibel(part: f64, whole: f64) -> f64 {
    let db = 20.0 * (part / whole).log10();
    if db.is_nan() {
        FLOOR_DB
    } else {
        db.max(FLOOR_DB)
    }
}

/// A ratio in percent with three significant digits.
fn percent(ratio: f64) -> String {
    let p = 100.0 * ratio;
    let digits = if p > 0.0 && p.is_finite() {
        (2 - p.log10().floor() as i32).clamp(0, 7)
    } else {
        0
    };
    format!("{p:.*} %", usize::try_from(digits).unwrap_or(0))
}

/// An angle with one decimal, never `-0.0°`.
fn degrees(v: f64) -> String {
    let tenths = (10.0 * v).round() / 10.0;
    format!("{:.1}°", if tenths == 0.0 { 0.0 } else { tenths })
}

fn unit_of(signal: &str) -> &'static str {
    if signal.starts_with("v(") { "V" } else { "A" }
}

impl CircuitCraftApp {
    pub(super) fn fourier_window(&mut self, ctx: &egui::Context) {
        if !self.fourier_form.open {
            return;
        }
        use cc_doc::ComponentKind as K;
        let mut signals = self.voltage_signals();
        signals.extend(
            self.flat()
                .components
                .values()
                .filter(|c| !c.kind.is_net_symbol() && c.kind != K::Subcircuit)
                .map(|c| format!("i({})", c.reference.to_ascii_lowercase())),
        );
        let f = &mut self.fourier_form;
        let [one, two] = &mut f.signals;
        if !signals.contains(one)
            && let Some(first) = signals.first()
        {
            one.clone_from(first);
        }
        if !signals.contains(two) || two == one {
            two.clear();
        }
        let none = self.tr.t("fourier.no_second").to_owned();
        let (mut open, mut run) = (true, false);
        egui::Window::new(self.tr.t("fourier.title"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                if signals.is_empty() {
                    ui.label(self.tr.t("dc.no_source"));
                    return;
                }
                let f = &mut self.fourier_form;
                let tr = &self.tr;
                egui::Grid::new("fourier_form")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let [one, two] = &mut f.signals;
                        ui.label(tr.t("step.signal"));
                        Self::combo(ui, "fourier_one", one, &signals);
                        ui.end_row();
                        ui.label(tr.t("fourier.second"));
                        egui::ComboBox::from_id_salt("fourier_two")
                            .selected_text(if two.is_empty() { &none } else { &*two })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(two, String::new(), &none);
                                for s in signals.iter().filter(|s| *s != one) {
                                    ui.selectable_value(two, s.clone(), s);
                                }
                            });
                        ui.end_row();
                        ui.label(tr.t("fourier.freq"));
                        si_drag_or(ui, &mut f.freq, Some(tr.t("fourier.from_source")))
                            .on_hover_text(tr.t("fourier.freq_hint"));
                        ui.end_row();
                        ui.label(tr.t("fourier.harmonics"));
                        ui.add(egui::DragValue::new(&mut f.harmonics).range(2..=100));
                        ui.end_row();
                        ui.label(tr.t("fourier.max_periods"));
                        ui.add(egui::DragValue::new(&mut f.max_periods).range(2..=10_000))
                            .on_hover_text(tr.t("fourier.max_periods_hint"));
                        ui.end_row();
                    });
                run = ui.button(tr.t("fourier.run")).clicked();
            });
        if run {
            self.stop_live();
            let f = &self.fourier_form;
            let signals: Vec<&String> = f.signals.iter().filter(|s| !s.is_empty()).collect();
            let mut params = json!({ "signals": signals, "harmonics": f.harmonics,
                "max_periods": f.max_periods, "temp": self.temp_c });
            if f.freq > 0.0
                && let Some(map) = params.as_object_mut()
            {
                map.insert("freq".into(), json!(f.freq));
            }
            open = !self.show_fourier(params);
        }
        self.fourier_form.open = open;
    }

    /// Runs `sim.run_fourier` and opens its tab.
    fn show_fourier(&mut self, params: Value) -> bool {
        let done = self.exec("sim.run_fourier", params).is_some();
        if done {
            self.fourier_form.shown = 0;
            self.tab = Tab::Fourier;
        }
        done
    }

    /// The distortion analysis an example or a deck's `.four` suggests.
    pub(super) fn suggested_fourier(&mut self, params: Value) {
        let named = field(&params, "signals");
        let mut names = named
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned);
        self.fourier_form = FourierForm {
            signals: [
                names.next().unwrap_or_default(),
                names.next().unwrap_or_default(),
            ],
            freq: field(&params, "freq").as_f64().unwrap_or(0.0),
            ..FourierForm::default()
        };
        self.show_fourier(params);
    }

    pub(super) fn fourier(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let Some(r) = &self.session.last_fourier else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new(self.tr.t("fourier.none")).color(pal.text_dim))
            });
            return;
        };
        let (tr, form) = (&self.tr, &mut self.fourier_form);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.radio_value(&mut form.scale, Scale::Decibel, tr.t("fourier.scale_db"));
            ui.radio_value(&mut form.scale, Scale::Peak, tr.t("fourier.scale_peak"));
        });
        // In the order of the window; others after them.
        let mut order: Vec<_> = r.spectra.iter().collect();
        order.sort_by_key(|(name, _)| {
            let place = form.signals.iter().position(|s| s == *name);
            place.unwrap_or(usize::MAX)
        });
        let spectra: Vec<(&String, &cc_engine::Spectrum, Color32)> = order
            .into_iter()
            .enumerate()
            .map(|(k, (name, s))| (name, s, pal.trace(k)))
            .collect();
        form.shown = form.shown.min(spectra.len().saturating_sub(1));
        egui::Panel::right("fourier_table")
            .resizable(false)
            .exact_size(330.0)
            .frame(egui::Frame::new().fill(pal.panel))
            .show(ui, |ui| {
                section(ui, pal, tr.t("fourier.thd"));
                padded(ui, |ui| {
                    egui::Grid::new("fourier_thd")
                        .num_columns(4)
                        .show(ui, |ui| {
                            for (name, s, c) in &spectra {
                                swatch(ui, *c);
                                ui.label(*name);
                                match s.thd {
                                    Some(t) => {
                                        ui.strong(percent(t));
                                        let db = 20.0 * t.log10();
                                        if db.is_finite() {
                                            ui.label(format!("{db:.1} dB"));
                                        }
                                    }
                                    None => {
                                        ui.label("–");
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    ui.label(tr.tf(
                        "fourier.period",
                        &[
                            ("freq", &short(r.freq, "Hz")),
                            ("count", &r.periods.to_string()),
                        ],
                    ));
                    if !r.settled {
                        ui.colored_label(pal.warn, tr.t("fourier.unsettled"));
                    }
                });
                section(ui, pal, tr.t("fourier.table"));
                egui::ScrollArea::vertical().show(ui, |ui| {
                    padded(ui, |ui| {
                        if spectra.len() > 1 {
                            ui.horizontal_wrapped(|ui| {
                                for (k, (name, ..)) in spectra.iter().enumerate() {
                                    ui.radio_value(&mut form.shown, k, *name);
                                }
                            });
                        }
                        let Some((name, s, _)) = spectra.get(form.shown) else {
                            return;
                        };
                        let unit = unit_of(name);
                        let first = s.harmonics.first().map_or(0.0, |h| h.magnitude);
                        egui::Grid::new("fourier_harmonics")
                            .num_columns(4)
                            .striped(true)
                            .show(ui, |ui| {
                                for key in ["freq", "peak", "share", "phase"] {
                                    ui.strong(tr.t(&format!("fourier.col_{key}")));
                                }
                                ui.end_row();
                                ui.label(tr.t("fourier.mean"));
                                ui.label(short(s.dc, unit));
                                ui.end_row();
                                for h in &s.harmonics {
                                    ui.label(short(h.freq, "Hz"));
                                    ui.label(short(h.magnitude, unit));
                                    let (share, phase) = if s.thd.is_some() {
                                        (percent(h.magnitude / first), degrees(h.phase_deg))
                                    } else {
                                        ("–".into(), "–".into())
                                    };
                                    ui.label(share);
                                    ui.label(phase);
                                    ui.end_row();
                                }
                            });
                    });
                });
            });
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let split = rect.top() + rect.height() * 0.62;
        let upper = Rect::from_min_max(rect.min, pos2(rect.right(), split));
        let lower = Rect::from_min_max(pos2(rect.left(), split), rect.max);

        // Bars, one group per harmonic. Volts and amperes do not share an
        // axis: the first signal's unit counts.
        let unit = spectra.first().map_or("V", |(n, ..)| unit_of(n));
        let drawn: Vec<_> = spectra
            .iter()
            .filter(|(n, ..)| form.scale == Scale::Decibel || unit_of(n) == unit)
            .collect();
        let last = spectra.first().map_or(1, |(_, s, _)| s.harmonics.len());
        let xs: Vec<f64> = (1..=last).map(|k| k as f64 * r.freq).collect();
        let rows: Vec<(String, Color32, Vec<f64>)> = drawn
            .iter()
            .map(|(name, s, c)| {
                let first = s.harmonics.first().map_or(0.0, |h| h.magnitude);
                let ys = s.harmonics.iter().map(|h| match form.scale {
                    Scale::Decibel => decibel(h.magnitude, first),
                    Scale::Peak => h.magnitude,
                });
                ((*name).clone(), *c, ys.collect())
            })
            .collect();
        let values = || rows.iter().flat_map(|(.., ys)| ys.iter().copied());
        let y = match form.scale {
            Scale::Decibel => {
                let low = values().fold(0.0, f64::min);
                Axis {
                    lo: ((low - 5.0) / 20.0).floor() * 20.0,
                    hi: 5.0,
                    log: false,
                    unit: "dB",
                }
            }
            Scale::Peak => Axis {
                lo: 0.0,
                hi: 1.05 * values().fold(1e-15, f64::max),
                log: false,
                unit,
            },
        };
        let x = Axis {
            lo: 0.4 * r.freq,
            hi: (last as f64 + 0.6) * r.freq,
            log: false,
            unit: "Hz",
        };
        let base = y.lo;
        let chart = Chart::new(ui, upper, pal, x, y);
        let group = 0.6 * r.freq;
        let width = group / rows.len().max(1) as f64;
        for (k, (_, c, ys)) in rows.iter().enumerate() {
            for (x, y) in xs.iter().zip(ys) {
                let left = x - 0.5 * group + k as f64 * width;
                chart.bar(left, left + 0.9 * width, base, *y, *c);
            }
        }
        chart.readout(ui, pal, &xs, &rows);

        // The analysed period itself.
        let time: Vec<f64> = r.wave.time.iter().map(|t| t - r.start).collect();
        let waves: Vec<(String, Color32, Vec<f64>)> = spectra
            .iter()
            .filter(|(n, ..)| unit_of(n) == unit)
            .filter_map(|(n, _, c)| Some(((*n).clone(), *c, r.wave.signals.get(*n)?.clone())))
            .collect();
        let Some((lo, hi)) = Axis::fit(waves.iter().flat_map(|(.., ys)| ys.iter().copied())) else {
            return;
        };
        let x = Axis {
            lo: 0.0,
            hi: 1.0 / r.freq,
            log: false,
            unit: "s",
        };
        let y = Axis {
            lo,
            hi,
            log: false,
            unit,
        };
        let chart = Chart::new(ui, lower, pal, x, y);
        for (_, c, ys) in &waves {
            chart.curve(&time, ys, Stroke::new(1.8, *c));
        }
        chart.readout(ui, pal, &time, &waves);
    }
}

#[cfg(test)]
mod tests {
    use super::super::si_unit;
    use super::*;

    #[test]
    fn shares_and_decibels_read_well() {
        assert_eq!(percent(0.2199), "22.0 %");
        assert_eq!(percent(0.00312734), "0.313 %");
        assert_eq!(percent(1.0), "100 %");
        assert_eq!(percent(0.0), "0 %");
        assert_eq!(percent(7.4e-6), "0.000740 %");
        assert_eq!(degrees(-0.01), "0.0°");
        assert_eq!(degrees(-89.94), "-89.9°");
        assert_eq!(decibel(0.1, 1.0), -20.0);
        assert_eq!(decibel(0.0, 1.0), FLOOR_DB);
        assert_eq!(decibel(0.0, 0.0), FLOOR_DB);
        assert_eq!(si_unit(-20.0, "dB"), "-20 dB");
    }
}
