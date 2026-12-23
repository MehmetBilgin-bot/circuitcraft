//! The microcontroller tab: an ATmega328P (the Arduino Uno's chip)
//! programmed in AVR assembly. The source is assembled and loaded with
//! `mcu.load`, run one instruction at a time or in real time with
//! `mcu.step`, and its pins are driven from outside with `mcu.set_input`.
//! Registers, flags, ports and the line about to run come from the
//! engine's answers; nothing here simulates.

use super::{CircuitCraftApp, LogLine, field};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Real-time speeds offered (1 = the chip's 16 MHz).
const SPEEDS: [f64; 4] = [0.001, 0.01, 0.1, 1.0];
/// Clock of the chip, cycles per second.
const CLOCK: f64 = 16e6;

/// An example program: code and a translated comment per line.
struct Example {
    name: &'static str,
    lines: &'static [(&'static str, &'static str)],
}

/// Example programs. The blink program is the engine's tested one.
const EXAMPLES: [Example; 3] = [
    Example {
        name: "mcu.ex.blink",
        lines: &[
            ("", "mcu.ex.blink.c0"),
            ("        sbi DDRB, DDB5", "mcu.ex.c.output"),
            ("loop:", ""),
            ("        sbi PINB, PINB5", "mcu.ex.c.toggle"),
            ("        rcall wait", "mcu.ex.blink.c1"),
            ("        rjmp loop", ""),
            ("", ""),
            ("wait:", "mcu.ex.blink.c2"),
            ("        ldi r18, 21", ""),
            ("w3:     ldi r17, 255", ""),
            ("w2:     ldi r16, 255", ""),
            ("w1:     dec r16", "mcu.ex.c.one_cycle"),
            ("        brne w1", "mcu.ex.c.two_cycles"),
            ("        dec r17", ""),
            ("        brne w2", ""),
            ("        dec r18", ""),
            ("        brne w3", ""),
            ("        ret", ""),
        ],
    },
    Example {
        name: "mcu.ex.button",
        lines: &[
            ("", "mcu.ex.button.c0"),
            ("        sbi DDRB, DDB5", "mcu.ex.c.output"),
            ("        sbi PORTD, PD2", "mcu.ex.c.pullup"),
            ("loop:", ""),
            ("        sbic PIND, PIND2", "mcu.ex.button.c1"),
            ("        rjmp off", ""),
            ("        sbi PORTB, PORTB5", "mcu.ex.c.led_on"),
            ("        rjmp loop", ""),
            ("off:", ""),
            ("        cbi PORTB, PORTB5", "mcu.ex.c.led_off"),
            ("        rjmp loop", ""),
        ],
    },
    Example {
        name: "mcu.ex.counter",
        lines: &[
            ("", "mcu.ex.counter.c0"),
            ("        jmp main", ""),
            ("        .org INT0addr", "mcu.ex.counter.c1"),
            ("        jmp pressed", ""),
            ("        .org 0x40", ""),
            ("main:", ""),
            ("        ldi r16, 0x3F", ""),
            ("        out DDRB, r16", "mcu.ex.counter.c2"),
            ("        sbi PORTD, PD2", "mcu.ex.c.pullup"),
            ("        ldi r16, 1 << ISC01", "mcu.ex.counter.c3"),
            ("        sts EICRA, r16", ""),
            ("        sbi EIMSK, INT0", ""),
            ("        ldi r16, 1 << SE", "mcu.ex.counter.c4"),
            ("        out SMCR, r16", ""),
            ("        sei", ""),
            ("idle:", ""),
            ("        sleep", ""),
            ("        rjmp idle", ""),
            ("pressed:", ""),
            ("        inc r20", "mcu.ex.counter.c5"),
            ("        out PORTB, r20", ""),
            ("        reti", ""),
        ],
    },
];

/// Arduino Uno names of the chip's pins.
fn arduino_name(pin: &str) -> String {
    let mut c = pin.chars();
    c.next();
    let (port, bit) = (c.next(), c.as_str().parse::<u8>().unwrap_or(0));
    match port {
        Some('D') => format!("D{bit}"),
        Some('B') => format!("D{}", bit + 8),
        Some('C') => format!("A{bit}"),
        _ => String::new(),
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct McuState {
    pub source: String,
    /// The last answer of an `mcu.*` command.
    state: Option<Value>,
    /// Assembly errors: (line, message).
    errors: Vec<(usize, String)>,
    /// The source as last loaded (edits after it need a new load).
    loaded: Option<String>,
    pub running: bool,
    speed: usize,
    /// Levels applied to pins from outside, by pin name.
    inputs: BTreeMap<String, &'static str>,
}

impl McuState {
    pub(super) fn new() -> Self {
        Self {
            speed: SPEEDS.len() - 1,
            ..Self::default()
        }
    }
}

/// Example `k` with its comments in the catalog's language.
fn example_source(tr: &cc_i18n::Catalog, k: usize) -> String {
    let Some(ex) = EXAMPLES.get(k) else {
        return String::new();
    };
    let mut out = String::new();
    for (code, key) in ex.lines {
        let comment = if key.is_empty() {
            String::new()
        } else {
            format!("; {}", tr.t(key))
        };
        let line = match (code.is_empty(), comment.is_empty()) {
            (true, _) => comment,
            (false, true) => (*code).to_owned(),
            (false, false) => format!("{code:<28}{comment}"),
        };
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

impl CircuitCraftApp {
    /// Assembles and loads the source; the chip starts from reset.
    fn mcu_load(&mut self) {
        self.mcu.running = false;
        let source = self.mcu.source.clone();
        let Some(out) = self.exec("mcu.load", json!({ "source": source })) else {
            return;
        };
        self.mcu.errors = field(&out, "errors")
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                let line = field(e, "line").as_u64().unwrap_or(0) as usize;
                let msg = field(e, "message").as_str().unwrap_or_default().to_owned();
                (line, msg)
            })
            .collect();
        if self.mcu.errors.is_empty() {
            let words = field(&out, "words").as_u64().unwrap_or(0).to_string();
            let text = self.tr.tf("mcu.loaded", &[("words", &words)]);
            self.log_line(true, text);
            self.mcu.loaded = Some(source);
            self.mcu.state = Some(out);
            // Levels applied before stay applied.
            for (pin, level) in self.mcu.inputs.clone() {
                let _ = self.registry.call(
                    &mut self.session,
                    "mcu.set_input",
                    &json!({ "pin": pin, "level": level }),
                );
            }
        } else {
            let text = self.tr.tf(
                "mcu.errors",
                &[("count", &self.mcu.errors.len().to_string())],
            );
            self.log_line(false, text);
            for (line, msg) in self.mcu.errors.clone() {
                self.log_line(
                    false,
                    format!(
                        "{}: {msg}",
                        self.tr.tf("mcu.line", &[("line", &line.to_string())])
                    ),
                );
            }
            self.mcu.loaded = None;
            self.mcu.state = None;
        }
    }

    fn mcu_ready(&mut self) -> bool {
        if self.mcu.loaded.as_deref() != Some(self.mcu.source.as_str()) {
            self.mcu_load();
        }
        self.mcu.loaded.is_some()
    }

    /// Takes in an `mcu.step` answer; returns whether the run may go on.
    fn mcu_absorb(&mut self, out: Value) -> bool {
        let stop = field(&out, "stop").as_str().unwrap_or("limit").to_owned();
        self.mcu.state = Some(out);
        if stop == "limit" {
            return true;
        }
        let text = match stop.as_str() {
            "fault" => {
                let f = self
                    .mcu
                    .state
                    .as_ref()
                    .and_then(|s| field(s, "fault").as_str().map(str::to_owned))
                    .unwrap_or_default();
                self.tr.tf("mcu.stop.fault", &[("message", &f)])
            }
            "sleep" => self.t("mcu.stop.sleep"),
            _ => self.t("mcu.stop.break"),
        };
        self.log_line(stop != "fault", text);
        false
    }

    fn mcu_step(&mut self) {
        if !self.mcu_ready() {
            return;
        }
        self.mcu.running = false;
        if let Some(out) = self.exec("mcu.step", json!({})) {
            self.mcu_absorb(out);
        }
    }

    fn mcu_reset(&mut self) {
        self.mcu.running = false;
        if self.mcu.loaded.is_some()
            && let Some(out) = self.exec("mcu.reset", json!({}))
        {
            self.mcu.state = Some(out);
        }
    }

    /// Runs the chip for the time since the last frame (real time × speed).
    pub(super) fn mcu_tick(&mut self, ctx: &egui::Context) {
        if !self.mcu.running {
            return;
        }
        let dt = ctx.input(|i| f64::from(i.unstable_dt)).clamp(0.0, 0.1);
        let speed = SPEEDS.get(self.mcu.speed).copied().unwrap_or(1.0);
        let cycles = (dt * CLOCK * speed).round().max(1.0) as u64;
        match self
            .registry
            .call(&mut self.session, "mcu.step", &json!({ "cycles": cycles }))
        {
            Ok(out) => {
                if !self.mcu_absorb(out) {
                    self.mcu.running = false;
                }
            }
            Err(e) => {
                self.mcu.running = false;
                self.log_error("mcu.step", &e);
            }
        }
        ctx.request_repaint();
    }

    /// Cycles a pin's outside level: none → low → high → none.
    fn mcu_toggle_input(&mut self, pin: &str) {
        let next = match self.mcu.inputs.get(pin).copied() {
            None => "low",
            Some("low") => "high",
            _ => "float",
        };
        if next == "float" {
            self.mcu.inputs.remove(pin);
        } else {
            self.mcu.inputs.insert(pin.to_owned(), next);
        }
        if self.mcu.loaded.is_some() {
            let _ = self.exec("mcu.set_input", json!({ "pin": pin, "level": next }));
            if !self.mcu.running
                && let Ok(out) = self
                    .registry
                    .call(&mut self.session, "mcu.state", &json!({}))
            {
                self.mcu.state = Some(out);
            }
        }
    }

    pub(super) fn mcu_hint(&self) -> String {
        self.t("mcu.hint")
    }

    pub(super) fn mcu(&mut self, ui: &mut egui::Ui) {
        if self.mcu.source.is_empty() && self.mcu.loaded.is_none() {
            self.mcu.source = example_source(&self.tr, 0);
        }
        self.mcu_toolbar(ui);
        let full = ui.available_rect_before_wrap();
        let split = (full.width() * 0.55).max(260.0);
        let left = Rect::from_min_size(full.min, vec2(split - 4.0, full.height()));
        let right = Rect::from_min_max(full.min + vec2(split + 4.0, 0.0), full.max);
        ui.allocate_rect(full, Sense::hover());
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left));
        self.mcu_editor(&mut lui);
        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right));
        egui::ScrollArea::vertical()
            .id_salt("mcu_state")
            .show(&mut rui, |ui| self.mcu_panel(ui));
    }

    fn mcu_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(6.0);
            if ui
                .button(self.t("mcu.load"))
                .on_hover_text(self.t("mcu.load_hint"))
                .clicked()
            {
                self.mcu_load();
            }
            if ui
                .button(self.t("mcu.step"))
                .on_hover_text(self.t("mcu.step_hint"))
                .clicked()
            {
                self.mcu_step();
            }
            let run_label = if self.mcu.running {
                self.t("mcu.pause")
            } else {
                self.t("mcu.run")
            };
            if ui
                .add(egui::Button::new(run_label).selected(self.mcu.running))
                .on_hover_text(self.t("mcu.run_hint"))
                .clicked()
            {
                if self.mcu.running {
                    self.mcu.running = false;
                } else if self.mcu_ready() {
                    let faulted = self
                        .mcu
                        .state
                        .as_ref()
                        .is_some_and(|s| field(s, "fault").is_string());
                    if !faulted {
                        self.mcu.running = true;
                    }
                }
            }
            if ui
                .button(self.t("mcu.reset"))
                .on_hover_text(self.t("mcu.reset_hint"))
                .clicked()
            {
                self.mcu_reset();
            }
            ui.separator();
            ui.label(self.t("mcu.speed"));
            let speed_name = |k: usize| {
                let s = SPEEDS.get(k).copied().unwrap_or(1.0);
                if s >= 1.0 {
                    "×1".to_owned()
                } else {
                    format!("×{s}")
                }
            };
            let mut speed = self.mcu.speed;
            egui::ComboBox::from_id_salt("mcu_speed")
                .selected_text(speed_name(speed))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for k in 0..SPEEDS.len() {
                        ui.selectable_value(&mut speed, k, speed_name(k));
                    }
                });
            self.mcu.speed = speed;
            ui.separator();
            let mut pick = None;
            ui.menu_button(self.t("mcu.examples"), |ui| {
                for (k, ex) in EXAMPLES.iter().enumerate() {
                    if ui.button(self.t(ex.name)).clicked() {
                        pick = Some(k);
                        ui.close();
                    }
                }
            });
            if let Some(k) = pick {
                self.mcu.source = example_source(&self.tr, k);
                self.mcu.inputs.clear();
                self.mcu_load();
            }
            ui.separator();
            if ui
                .button(self.t("mcu.export_hex"))
                .on_hover_text(self.t("mcu.export_hex_hint"))
                .clicked()
            {
                self.mcu_export_hex();
            }
        });
        ui.add_space(2.0);
    }

    fn mcu_editor(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let current = self
            .mcu
            .state
            .as_ref()
            .filter(|_| self.mcu.loaded.as_deref() == Some(self.mcu.source.as_str()))
            .and_then(|s| field(s, "line").as_u64())
            .map(|l| l as usize);
        let errors: Vec<usize> = self.mcu.errors.iter().map(|(l, _)| *l).collect();
        let (text, dim, cur_bg, err_bg) = (
            pal.text,
            pal.text_dim,
            pal.select.gamma_multiply(0.35),
            pal.error.gamma_multiply(0.25),
        );
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
            let mut job = egui::text::LayoutJob::default();
            let font = FontId::monospace(13.0);
            for (k, line) in buf.as_str().split_inclusive('\n').enumerate() {
                let n = k + 1;
                let bg = if Some(n) == current {
                    cur_bg
                } else if errors.contains(&n) {
                    err_bg
                } else {
                    Color32::TRANSPARENT
                };
                let (code, comment) = match line.find(';') {
                    Some(i) => (line.get(..i).unwrap_or(""), line.get(i..).unwrap_or("")),
                    None => (line, ""),
                };
                for (part, colour) in [(code, text), (comment, dim)] {
                    if !part.is_empty() {
                        job.append(
                            part,
                            0.0,
                            egui::TextFormat {
                                font_id: font.clone(),
                                color: colour,
                                background: bg,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            // Long lines scroll sideways instead of wrapping.
            job.wrap.max_width = f32::INFINITY;
            let _ = wrap;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        egui::ScrollArea::both()
            .id_salt("mcu_source")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let rows = (ui.available_height() / 16.0).max(10.0) as usize;
                ui.add(
                    egui::TextEdit::multiline(&mut self.mcu.source)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(rows)
                        .layouter(&mut layouter),
                );
            });
        if self.mcu.loaded.is_some() && self.mcu.loaded.as_deref() != Some(self.mcu.source.as_str())
        {
            self.mcu.running = false;
        }
    }

    fn mcu_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let Some(st) = self.mcu.state.clone() else {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(self.t("mcu.empty")).color(pal.text_dim));
            for (line, msg) in &self.mcu.errors {
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {msg}",
                        self.tr.tf("mcu.line", &[("line", &line.to_string())])
                    ))
                    .color(pal.error),
                );
            }
            return;
        };
        let num = |k: &str| field(&st, k).as_u64().unwrap_or(0);
        let mono = |s: String| egui::RichText::new(s).monospace();
        ui.add_space(4.0);
        // Time, cycles, next instruction.
        let t_ms = field(&st, "time_us").as_f64().unwrap_or(0.0) / 1000.0;
        ui.label(mono(self.tr.tf(
            "mcu.time",
            &[
                ("ms", &format!("{t_ms:.3}")),
                ("cycles", &num("cycles").to_string()),
                ("count", &num("instructions").to_string()),
            ],
        )));
        let next = field(&st, "next").as_str().unwrap_or_default().to_owned();
        ui.label(mono(format!(
            "PC 0x{:04x}  SP 0x{:04x}  → {next}",
            num("pc_bytes"),
            num("sp")
        )));
        if field(&st, "sleeping") == true {
            ui.label(egui::RichText::new(self.t("mcu.sleeping")).color(pal.text_dim));
        }
        if let Some(f) = field(&st, "fault").as_str() {
            ui.label(egui::RichText::new(f).color(pal.error));
        }
        // SREG flags.
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.flags")).strong());
        let sreg = num("sreg");
        ui.horizontal(|ui| {
            for (k, name) in ["I", "T", "H", "S", "V", "N", "Z", "C"].iter().enumerate() {
                let set = sreg >> (7 - k) & 1 != 0;
                let (r, resp) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::hover());
                let p = ui.painter();
                if set {
                    p.rect_filled(r, 3.0, pal.accent);
                }
                p.rect_stroke(r, 3.0, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    *name,
                    FontId::monospace(12.0),
                    if set { pal.window } else { pal.text_dim },
                );
                resp.on_hover_text(self.t(&format!("mcu.flag.{}", name.to_lowercase())));
            }
        });
        // Registers.
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.registers")).strong());
        let regs: Vec<u64> = field(&st, "registers")
            .as_array()
            .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0)).collect())
            .unwrap_or_default();
        egui::Grid::new("mcu_regs")
            .num_columns(4)
            .spacing(vec2(14.0, 2.0))
            .show(ui, |ui| {
                for row in 0..8usize {
                    for col in 0..4usize {
                        let r = col * 8 + row;
                        let v = regs.get(r).copied().unwrap_or(0);
                        ui.label(mono(format!("r{r:<2} {v:02x}")))
                            .on_hover_text(format!("r{r} = {v} = 0b{v:08b}"));
                    }
                    ui.end_row();
                }
            });
        // Ports and pins.
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.pins")).strong());
        ui.label(
            egui::RichText::new(self.t("mcu.pins_hint"))
                .small()
                .color(pal.text_dim),
        );
        let pins = field(&st, "pins").clone();
        let levels = field(&st, "levels").clone();
        let mut clicked = None;
        for (port, bits) in [("B", 6u8), ("C", 6), ("D", 8)] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                ui.label(mono(format!("PORT{port} ")));
                for b in (0..bits).rev() {
                    let name = format!("P{port}{b}");
                    let drive = field(&pins, &name).as_str().unwrap_or("input");
                    let level = field(&levels, &name).as_str().unwrap_or("float");
                    let (r, resp) = ui.allocate_exact_size(vec2(31.0, 40.0), Sense::click());
                    let p = ui.painter();
                    let dot = r.center_top() + vec2(0.0, 11.0);
                    match drive {
                        "high" => {
                            p.circle_filled(dot, 7.0, pal.led_glow);
                        }
                        "low" => {
                            p.circle_filled(dot, 7.0, pal.text_dim.gamma_multiply(0.5));
                        }
                        _ => {}
                    }
                    let ring = if self.mcu.inputs.contains_key(&name) {
                        pal.accent
                    } else {
                        pal.border
                    };
                    p.circle_stroke(dot, 7.0, Stroke::new(1.5, ring));
                    if drive == "pullup" || drive == "input" {
                        let mark = match level {
                            "high" => "1",
                            "low" => "0",
                            _ => "",
                        };
                        p.text(
                            dot,
                            Align2::CENTER_CENTER,
                            mark,
                            FontId::monospace(10.0),
                            pal.text,
                        );
                    }
                    p.text(
                        r.center_bottom() - vec2(0.0, 13.0),
                        Align2::CENTER_CENTER,
                        &name,
                        FontId::monospace(9.0),
                        pal.text,
                    );
                    p.text(
                        r.center_bottom() - vec2(0.0, 3.0),
                        Align2::CENTER_CENTER,
                        arduino_name(&name),
                        FontId::proportional(9.0),
                        pal.text_dim,
                    );
                    let what = self.t(&format!("mcu.drive.{drive}"));
                    let hover = self.tr.tf(
                        "mcu.pin_hover",
                        &[
                            ("pin", &name),
                            ("uno", &arduino_name(&name)),
                            ("drive", &what),
                        ],
                    );
                    if resp.on_hover_text(hover).clicked() {
                        clicked = Some(name);
                    }
                }
            });
        }
        if let Some(name) = clicked {
            self.mcu_toggle_input(&name);
        }
        // Recent pin changes.
        let changes: Vec<Value> = field(&st, "changes")
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !changes.is_empty() && !self.mcu.running {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(self.t("mcu.changes")).strong());
            for c in changes.iter().rev().take(8) {
                let t = field(c, "t_us").as_f64().unwrap_or(0.0);
                ui.label(mono(format!(
                    "{:>10.3} µs  {} → {}",
                    t,
                    field(c, "pin").as_str().unwrap_or_default(),
                    self.t(&format!(
                        "mcu.drive.{}",
                        field(c, "drive").as_str().unwrap_or("input")
                    ))
                )));
            }
        }
    }

    /// Saves the assembled program as Intel HEX (to flash a real board).
    fn mcu_export_hex(&mut self) {
        let source = self.mcu.source.clone();
        let Some(out) = self.exec("mcu.assemble", json!({ "source": source })) else {
            return;
        };
        if field(&out, "ok") != true {
            self.mcu_load();
            return;
        }
        let hex = field(&out, "hex").as_str().unwrap_or_default().to_owned();
        let name = crate::web_file::download_name_with(&self.file_path, "hex");
        #[cfg(target_arch = "wasm32")]
        let result = crate::web_file::download_bytes(&name, hex.as_bytes(), "text/plain");
        #[cfg(not(target_arch = "wasm32"))]
        let result = {
            use crate::native_file as nf;
            let picked = if nf::available() {
                let start = nf::start_dir(&self.file_path);
                nf::save_export(
                    &self.t("mcu.export_hex"),
                    &self.t("file.filter_hex"),
                    "hex",
                    start.as_deref(),
                    &name,
                )
                .map(|p| p.to_string_lossy().into_owned())
            } else {
                Some(name.clone())
            };
            match picked {
                Some(path) => std::fs::write(&path, &hex)
                    .map(|_| ())
                    .map_err(|e| format!("{path}: {e}")),
                None => return,
            }
        };
        let line = match result {
            Ok(()) => (true, self.tr.tf("mcu.hex_saved", &[("name", &name)])),
            Err(e) => (false, self.tr.tf("file.failed", &[("message", &e)])),
        };
        self.log.push(LogLine {
            hint: false,
            ok: line.0,
            text: line.1,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_assemble_and_name_their_keys() {
        let reg = cc_engine::Registry::builtin();
        for lang in cc_i18n::Lang::ALL {
            let tr = cc_i18n::Catalog::new(lang);
            for (k, ex) in EXAMPLES.iter().enumerate() {
                assert!(tr.has(ex.name), "{}", ex.name);
                for (_, key) in ex.lines {
                    assert!(key.is_empty() || tr.has(key), "{} {key}", lang.code());
                }
                let src = example_source(&tr, k);
                let out = reg
                    .call(
                        &mut cc_engine::Session::new(),
                        "mcu.assemble",
                        &json!({ "source": src }),
                    )
                    .unwrap();
                assert_eq!(out["ok"], true, "{src}\n{}", out["errors"]);
            }
        }
        // The first example is the engine's tested blink program.
        let tr = cc_i18n::Catalog::new(cc_i18n::Lang::ALL[0]);
        let hex = |src: String| {
            reg.call(
                &mut cc_engine::Session::new(),
                "mcu.assemble",
                &json!({ "source": src }),
            )
            .unwrap()["hex"]
                .clone()
        };
        assert_eq!(
            hex(example_source(&tr, 0)),
            hex(cc_engine::BLINK_ASM.to_owned())
        );
        assert_eq!(arduino_name("PB5"), "D13");
        assert_eq!(arduino_name("PD2"), "D2");
        assert_eq!(arduino_name("PC0"), "A0");
    }
}
