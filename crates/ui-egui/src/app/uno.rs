//! The Arduino Uno on the schematic: its program (stored with
//! `mcu.flash`, opened in the microcontroller tab with `mcu.read_program`)
//! and its serial monitor beside the running circuit.

use super::{CircuitCraftApp, Tab, field};
use egui::Stroke;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Most characters kept of each board's serial text.
const SERIAL_KEEP: usize = 16 * 1024;

/// What the boards on the schematic sent on their serial ports in the
/// last run, and the line being typed for them.
#[derive(Debug, Clone, Default)]
pub(super) struct UnoSerial {
    /// By reference (`U1`).
    texts: BTreeMap<String, String>,
    line: String,
}

impl UnoSerial {
    pub(super) fn clear(&mut self) {
        self.texts.clear();
    }

    /// Appends what board `r` sent, keeping the newest text.
    pub(super) fn push(&mut self, r: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        let kept = self.texts.entry(r.to_owned()).or_default();
        kept.push_str(text);
        if kept.len() > SERIAL_KEEP {
            let mut cut = kept.len() - SERIAL_KEEP;
            while !kept.is_char_boundary(cut) {
                cut += 1;
            }
            kept.drain(..cut);
        }
    }

    /// Takes in the `mcu` part of a `sim.run_tran` answer.
    pub(super) fn take_run(&mut self, out: &Value) {
        self.clear();
        for (r, board) in field(out, "mcu").as_object().into_iter().flatten() {
            self.push(r, field(board, "serial").as_str().unwrap_or_default());
        }
    }

    /// Takes in the indicators of a live answer.
    pub(super) fn take_live(&mut self, out: &Value) {
        for ind in field(out, "indicators").as_array().into_iter().flatten() {
            if let (Some(r), Some(text)) =
                (field(ind, "ref").as_str(), field(ind, "serial").as_str())
            {
                self.push(r, text);
            }
        }
    }

    pub(super) fn text(&self, r: &str) -> &str {
        self.texts.get(r).map_or("", String::as_str)
    }
}

impl CircuitCraftApp {
    /// The boards on the schematic, by reference.
    pub(super) fn uno_refs(&self) -> Vec<String> {
        self.session
            .doc
            .schematic
            .components
            .values()
            .filter(|c| c.kind == cc_doc::ComponentKind::ArduinoUno)
            .map(|c| c.reference.clone())
            .collect()
    }

    /// Stores the microcontroller tab's program in board `r`.
    pub(super) fn uno_flash(&mut self, r: &str) {
        let mut params = self.mcu_program();
        if let Value::Object(m) = &mut params {
            m.insert("ref".to_owned(), json!(r));
        }
        if let Some(out) = self.exec("mcu.flash", params) {
            let words = field(&out, "words").as_u64().unwrap_or(0).to_string();
            let text = self.tr.tf("uno.flashed", &[("ref", r), ("words", &words)]);
            self.log_line(true, text);
        }
    }

    /// Opens board `r`'s program in the microcontroller tab (the tab as it
    /// is when the board has none yet).
    fn uno_edit_program(&mut self, r: &str) {
        let Some(out) = self.exec("mcu.read_program", json!({ "ref": r })) else {
            return;
        };
        let text = field(&out, "text").as_str().unwrap_or_default().to_owned();
        self.stop_live();
        match field(&out, "format").as_str() {
            Some("hex") => self.mcu_hex_text(r, &text),
            Some("asm") => self.mcu_open_source(text),
            _ => self.tab = Tab::Mcu,
        }
    }

    /// The inspector's part for board `r`: program, serial monitor.
    pub(super) fn uno_inspector(&mut self, ui: &mut egui::Ui, r: &str) {
        let pal = self.pal();
        let program = self
            .session
            .doc
            .schematic
            .components
            .get(r)
            .and_then(|c| c.program.as_ref());
        let has = program.is_some();
        let state = match program {
            None => self.t("uno.program_none"),
            Some(cc_doc::Program::Asm { text }) => self.tr.tf(
                "uno.program_asm",
                &[("lines", &text.lines().count().to_string())],
            ),
            Some(cc_doc::Program::Hex { .. }) => self.t("uno.program_hex"),
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(self.t("uno.program")).strong());
        ui.label(egui::RichText::new(state).color(if has { pal.text } else { pal.error }));
        ui.horizontal_wrapped(|ui| {
            let label = if has { "uno.edit" } else { "uno.write" };
            if ui
                .button(self.t(label))
                .on_hover_text(self.t("uno.edit_hint"))
                .clicked()
            {
                self.uno_edit_program(r);
            }
            if has
                && ui
                    .button(self.t("uno.erase"))
                    .on_hover_text(self.t("uno.erase_hint"))
                    .clicked()
            {
                self.exec("mcu.flash", json!({ "ref": r, "erase": true }));
            }
        });
        if has {
            self.uno_serial_monitor(ui, r);
        }
        ui.separator();
    }

    fn uno_serial_monitor(&mut self, ui: &mut egui::Ui, r: &str) {
        let pal = self.pal();
        let live = self.live.is_some();
        ui.add_space(4.0);
        ui.label(egui::RichText::new(self.t("mcu.serial")).strong());
        egui::Frame::new()
            .fill(pal.window)
            .stroke(Stroke::new(1.0, pal.border))
            .inner_margin(4.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("uno_serial")
                    .max_height(120.0)
                    .min_scrolled_height(120.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let text = self.uno_serial.text(r);
                        let shown = if text.is_empty() {
                            egui::RichText::new(self.t("uno.serial_empty")).color(pal.text_dim)
                        } else {
                            egui::RichText::new(text).monospace().color(pal.text)
                        };
                        ui.add(egui::Label::new(shown).wrap());
                    });
            });
        let mut send = false;
        ui.add_enabled_ui(live, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 80.0).max(60.0);
                let resp = ui
                    .add(egui::TextEdit::singleline(&mut self.uno_serial.line).desired_width(w))
                    .on_hover_text(self.t("mcu.serial_hint"));
                send = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                send |= ui.button(self.t("mcu.serial_send")).clicked();
            });
        })
        .response
        .on_disabled_hover_text(self.t("uno.serial_live"));
        if send && live {
            let mut text = std::mem::take(&mut self.uno_serial.line);
            text.push('\n');
            self.exec("mcu.serial_send", json!({ "ref": r, "text": text }));
        }
    }

    /// The microcontroller tab's button that stores the program in the
    /// board on the schematic (a menu when there are several).
    pub(super) fn uno_flash_button(&mut self, ui: &mut egui::Ui) {
        let boards = self.uno_refs();
        let mut pick = None;
        match boards.as_slice() {
            [] => {
                ui.add_enabled(false, egui::Button::new(self.t("uno.flash")))
                    .on_disabled_hover_text(self.t("uno.flash_none"));
            }
            [one] => {
                let text = self.tr.tf("uno.flash_to", &[("ref", one)]);
                if ui
                    .button(text)
                    .on_hover_text(self.t("uno.flash_hint"))
                    .clicked()
                {
                    pick = Some(one.clone());
                }
            }
            many => {
                ui.menu_button(self.t("uno.flash"), |ui| {
                    for r in many {
                        if ui.button(r).clicked() {
                            pick = Some(r.clone());
                            ui.close();
                        }
                    }
                });
            }
        }
        if let Some(r) = pick {
            self.uno_flash(&r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_text_is_kept_per_board_and_bounded() {
        let mut s = UnoSerial::default();
        s.take_run(&json!({ "mcu": { "U1": { "serial": "512\r\n" }, "U2": { "serial": "" } } }));
        assert_eq!(s.text("U1"), "512\r\n");
        assert_eq!(s.text("U2"), "");
        s.take_live(&json!({ "indicators": [
            { "ref": "U1", "serial": "ok" }, { "ref": "LED1", "level": 0.5 },
        ] }));
        assert_eq!(s.text("U1"), "512\r\nok");
        s.push("U1", &"ğ".repeat(SERIAL_KEEP));
        assert!(s.text("U1").len() <= SERIAL_KEEP);
        assert!(s.text("U1").chars().all(|c| c == 'ğ'));
        // Another run starts with empty monitors.
        s.take_run(&json!({}));
        assert_eq!(s.text("U1"), "");
    }
}
