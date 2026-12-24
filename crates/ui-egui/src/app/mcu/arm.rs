//! The STM32F103C8 (the Blue Pill board's chip) on the microcontroller
//! tab: its example programs and its part of the state panel.

use super::{CircuitCraftApp, field, flag_key, mono};
use egui::{Sense, Stroke, vec2};
use serde_json::Value;
use std::collections::BTreeMap;

/// Example programs: the catalog key of the name and the engine's tested
/// source. Its comments are the catalog's `<name>.c0`, `<name>.c1`...
pub(super) const EXAMPLES: [(&str, &str); 6] = [
    ("mcu.ex.arm_blink", cc_engine::STM32_BLINK_ASM),
    ("mcu.ex.arm_clock", cc_engine::STM32_CLOCK_ASM),
    ("mcu.ex.arm_button", cc_engine::STM32_BUTTON_ASM),
    ("mcu.ex.arm_timer", cc_engine::STM32_TIMER_ASM),
    ("mcu.ex.arm_adc", cc_engine::STM32_ADC_ASM),
    ("mcu.ex.arm_serial", cc_engine::STM32_SERIAL_ASM),
];

/// Example `k` with its comments in the catalog's language.
pub(super) fn example(tr: &cc_i18n::Catalog, k: usize) -> String {
    let Some((name, source)) = EXAMPLES.get(k) else {
        return String::new();
    };
    let mut out = String::new();
    let mut comments = 0;
    for line in source.lines() {
        match line.split_once('@') {
            Some((code, _)) => {
                let key = format!("{name}.c{comments}");
                comments += 1;
                out.push_str(&format!("{code}@ {}", tr.t(&key)));
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// Whether an Intel HEX file holds a program for the STM32: one at the
/// chip's flash, 0x0800xxxx (an extended linear address record).
pub(super) fn is_hex_of(hex: &str) -> bool {
    hex.lines().any(|l| {
        l.trim()
            .get(..13)
            .is_some_and(|r| r.eq_ignore_ascii_case(":020000040800"))
    })
}

/// `8 MHz`, `72 MHz`, `62.5 kHz`.
fn frequency(hz: u64) -> String {
    let hz = hz as f64;
    if hz >= 1e6 {
        format!("{} MHz", (hz / 1e3).round() / 1e3)
    } else {
        format!("{} kHz", (hz / 1e1).round() / 1e2)
    }
}

/// The items of an array of the state.
fn list<'a>(st: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    field(st, name).as_array().into_iter().flatten()
}

/// The names in an array of the state.
fn names(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

impl CircuitCraftApp {
    /// The STM32's part of the panel.
    pub(super) fn mcu_arm(&mut self, ui: &mut egui::Ui, st: &Value) {
        let set = field(st, "flags").as_str().unwrap_or_default();
        let flags = ["N", "Z", "C", "V", "Q"].map(|f| (f, set.contains(f)));
        self.mcu_flags(ui, &flags, flag_key);
        self.mcu_arm_registers(ui, st);
        self.mcu_arm_pins(ui, st);
        self.mcu_arm_waves(ui, st);
        let pins: Vec<_> = (0..8)
            .map(|k| format!("PA{k}"))
            .chain((0..2).map(|k| format!("PB{k}")))
            .map(|pin| (pin.clone(), pin))
            .collect();
        let columns = if ui.available_width() > 430.0 { 2 } else { 1 };
        self.mcu_analog(ui, &pins, columns);
        self.mcu_arm_converters(ui, st);
        self.mcu_arm_timers(ui, st);
        self.mcu_arm_system(ui, st);
    }

    fn mcu_arm_registers(&self, ui: &mut egui::Ui, st: &Value) {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.registers")).strong());
        let regs: Vec<u64> = field(st, "registers")
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| v.as_u64().unwrap_or(0))
            .collect();
        egui::Grid::new("mcu_arm_regs")
            .num_columns(2)
            .spacing(vec2(18.0, 2.0))
            .show(ui, |ui| {
                for row in 0..8usize {
                    for r in [row, row + 8] {
                        let v = regs.get(r).copied().unwrap_or(0) as u32;
                        let name = match r {
                            13 => "sp".to_owned(),
                            14 => "lr".to_owned(),
                            15 => "pc".to_owned(),
                            _ => format!("r{r}"),
                        };
                        ui.label(mono(format!("{name:<3} {v:08x}")))
                            .on_hover_text(format!("{name} = {v} = {}", v as i32));
                    }
                    ui.end_row();
                }
            });
    }

    fn mcu_arm_pins(&mut self, ui: &mut egui::Ui, st: &Value) {
        let pal = self.pal();
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.mcu_t("mcu.pins")).strong());
        ui.label(
            egui::RichText::new(self.t("mcu.pins_hint"))
                .small()
                .color(pal.text_dim),
        );
        // The waves that reach a pin.
        let waves: BTreeMap<&str, (f64, String)> = list(st, "pwm")
            .filter(|w| field(w, "blocked").is_null())
            .filter_map(|w| {
                let duty = field(w, "duty").as_f64()?;
                Some((field(w, "pin").as_str()?, (duty, self.mcu_arm_wave(w))))
            })
            .collect();
        let mut clicked = None;
        for (port, high, low) in [
            ("A", 15u8, 8u8),
            ("A", 7, 0),
            ("B", 15, 8),
            ("B", 7, 0),
            ("C", 15, 13),
        ] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                ui.label(mono(format!("P{port} ")));
                for b in (low..=high).rev() {
                    let name = format!("P{port}{b}");
                    let wave = waves.get(name.as_str());
                    let below = if name == "PC13" { "LED" } else { "" };
                    let (resp, what) = self.mcu_pin(ui, st, &name, below, wave.map(|w| w.0));
                    let mut hover = self
                        .tr
                        .tf("mcu.pin_hover.arm", &[("pin", &name), ("drive", &what)]);
                    if let Some((_, line)) = wave {
                        hover.push('\n');
                        hover.push_str(line);
                    }
                    if resp.on_hover_text(hover).clicked() {
                        clicked = Some(name);
                    }
                }
            });
        }
        if let Some(name) = clicked {
            self.mcu_toggle_input(&name);
        }
        // The board's LED hangs from 3.3 V: it lights when PC13 is low.
        let lit = field(field(st, "pins"), "PC13") == "low";
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let fill = if lit {
                pal.led_glow
            } else {
                pal.text_dim.gamma_multiply(0.5)
            };
            ui.painter().circle_filled(r.center(), 7.0, fill);
            ui.painter()
                .circle_stroke(r.center(), 7.0, Stroke::new(1.5, pal.border));
            ui.label(self.t(if lit { "mcu.led_on" } else { "mcu.led_off" }));
        });
    }

    /// A line about a PWM wave.
    fn mcu_arm_wave(&self, w: &Value) -> String {
        let num = |k: &str| field(w, k).as_f64().unwrap_or(0.0);
        let text = |k: &str| field(w, k).as_str().unwrap_or("-");
        self.pwm_line(text("pin"), text("signal"), num("hz"), num("duty"))
    }

    /// What the converters measured last.
    fn mcu_arm_converters(&self, ui: &mut egui::Ui, st: &Value) {
        for a in list(st, "adcs") {
            let (Some(channel), Some(value)) =
                (field(a, "channel").as_u64(), field(a, "value").as_u64())
            else {
                continue;
            };
            let volts = value as f64 * 3.3 / 4096.0;
            let line = self.tr.tf(
                "mcu.adc_line",
                &[
                    ("name", field(a, "name").as_str().unwrap_or("")),
                    ("channel", &channel.to_string()),
                    ("value", &value.to_string()),
                    ("volts", &format!("{volts:.3}")),
                ],
            );
            ui.label(mono(line).color(self.pal().text_dim));
        }
    }

    /// PWM waves, with what keeps one from its pin.
    fn mcu_arm_waves(&self, ui: &mut egui::Ui, st: &Value) {
        let pal = self.pal();
        let mut waves = list(st, "pwm").peekable();
        if waves.peek().is_some() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(self.t("mcu.pwm")).strong());
        }
        for w in waves {
            ui.label(mono(self.mcu_arm_wave(w)));
            if let Some(why) = field(w, "blocked").as_str() {
                let why = self.t(&format!("mcu.pwm_blocked.{why}"));
                ui.label(egui::RichText::new(why).color(pal.text_dim));
            }
        }
    }

    /// The timers that run.
    fn mcu_arm_timers(&self, ui: &mut egui::Ui, st: &Value) {
        let mut timers = list(st, "timers")
            .filter(|t| field(t, "running") == true)
            .peekable();
        if timers.peek().is_some() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(self.t("mcu.timers")).strong());
        }
        for t in timers {
            let num = |k: &str| field(t, k).as_u64().unwrap_or(0).to_string();
            let mode = field(t, "mode").as_str().unwrap_or("up");
            ui.label(mono(self.tr.tf(
                "mcu.timer_line.arm",
                &[
                    ("name", field(t, "name").as_str().unwrap_or("")),
                    ("mode", &self.t(&format!("mcu.mode.{mode}"))),
                    ("div", &num("prescaler")),
                    ("count", &num("counter")),
                    ("top", &num("top")),
                ],
            )));
        }
    }

    /// Clocks, SysTick, interrupts and the core's notes.
    fn mcu_arm_system(&self, ui: &mut egui::Ui, st: &Value) {
        let pal = self.pal();
        let clocks = field(st, "clocks");
        let hz = |k: &str| frequency(field(clocks, k).as_u64().unwrap_or(0));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(self.t("mcu.clocks")).strong());
        ui.label(mono(self.tr.tf(
            "mcu.clock_line",
            &[
                ("source", field(clocks, "source").as_str().unwrap_or("")),
                ("hclk", &hz("hclk")),
                ("pclk1", &hz("pclk1")),
                ("pclk2", &hz("pclk2")),
            ],
        )));
        let systick = field(st, "systick");
        if field(systick, "enabled") == true {
            let num = |k: &str| field(systick, k).as_u64().unwrap_or(0).to_string();
            ui.label(mono(self.tr.tf(
                "mcu.systick_line",
                &[
                    ("value", &num("value")),
                    ("reload", &num("reload")),
                    ("div", &num("divisor")),
                ],
            )));
        }
        let interrupts = field(st, "interrupts");
        let mut lines = Vec::new();
        if let Some(n) = field(interrupts, "running").as_str() {
            lines.push(self.tr.tf("mcu.irq_running", &[("names", n)]));
        }
        for (list, key) in [
            ("pending", "mcu.irq_pending"),
            ("enabled", "mcu.irq_enabled"),
        ] {
            let list = names(field(interrupts, list));
            if !list.is_empty() {
                lines.push(self.tr.tf(key, &[("names", &list)]));
            }
        }
        if !lines.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(self.t("mcu.interrupts")).strong());
            for l in lines {
                ui.label(mono(l));
            }
        }
        let resets = field(st, "resets").as_u64().unwrap_or(0);
        if resets > 0 {
            let count = resets.to_string();
            ui.label(self.tr.tf("mcu.resets.arm", &[("count", &count)]));
        }
        for note in field(st, "notes").as_array().into_iter().flatten() {
            if let Some(note) = note.as_str() {
                ui.label(egui::RichText::new(self.tr.explain(note)).color(pal.text_dim));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{comment_mark, disassembly, hex_listing};
    use super::*;
    use cc_engine::ChipKind;
    use serde_json::json;

    const CHIP: ChipKind = ChipKind::Stm32f103c8;

    #[test]
    fn examples_translate_and_stay_the_engine_programs() {
        let reg = cc_engine::Registry::builtin();
        let call = |id: &str, mut p: Value| {
            p["chip"] = json!(CHIP.name());
            reg.call(&mut cc_engine::Session::new(), id, &p).unwrap()
        };
        for lang in cc_i18n::Lang::ALL {
            let tr = cc_i18n::Catalog::new(lang);
            for (k, (name, source)) in EXAMPLES.iter().enumerate() {
                assert!(tr.has(name), "{name}");
                let shown = example(&tr, k);
                assert!(!shown.contains("mcu.ex."), "{} {shown}", lang.code());
                if lang.code() == "en" {
                    assert_eq!(shown, *source);
                }
                let hex = call("mcu.assemble", json!({ "source": shown }))["hex"].clone();
                assert_eq!(
                    hex,
                    call("mcu.assemble", json!({ "source": source }))["hex"]
                );
                // The listing of the HEX file assembles back to it.
                let text = hex.as_str().unwrap();
                assert!(is_hex_of(text));
                let lines = disassembly(&call("mcu.disassemble", json!({ "hex": text })));
                let listing = hex_listing(CHIP, "test.hex", &lines);
                assert!(listing.starts_with(comment_mark(CHIP)));
                assert_eq!(
                    call("mcu.assemble", json!({ "source": listing }))["hex"],
                    hex
                );
            }
        }
    }

    #[test]
    fn what_the_engine_names_has_a_text() {
        for lang in cc_i18n::Lang::ALL {
            let tr = cc_i18n::Catalog::new(lang);
            for mode in ["up", "down", "center", "encoder", "external"] {
                assert!(tr.has(&format!("mcu.mode.{mode}")), "{mode}");
            }
            for why in ["pin_mode", "main_output", "no_pin"] {
                assert!(tr.has(&format!("mcu.pwm_blocked.{why}")), "{why}");
            }
        }
    }

    #[test]
    fn hex_files_name_their_chip() {
        assert!(is_hex_of(":020000040800F2\r\n:00000001FF"));
        assert!(!is_hex_of(":100000000C945C00\n:00000001FF"));
        assert!(!is_hex_of(":020000040000FA\n:é"));
    }

    #[test]
    fn frequencies_read_naturally() {
        assert_eq!(frequency(8_000_000), "8 MHz");
        assert_eq!(frequency(72_000_000), "72 MHz");
        assert_eq!(frequency(62_500), "62.5 kHz");
    }
}
