//! The microcontroller boards on the schematic (Arduino Uno, Blue Pill):
//! their programs (stored with `mcu.flash`, opened in the microcontroller
//! tab with `mcu.read_program`), and their serial monitors and warnings
//! beside the running circuit.

use super::{CircuitCraftApp, field};
use cc_engine::ChipKind;
use egui::Stroke;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Most characters kept of each board's serial text.
const SERIAL_KEEP: usize = 16 * 1024;

/// A pin that saw a voltage it does not take.
#[derive(Debug, Clone, PartialEq)]
struct Beyond {
    pin: String,
    volts: f64,
    limit: f64,
}

/// What a board's report warns about.
#[derive(Debug, Clone, Default, PartialEq)]
struct Warnings {
    /// Slips of the program the chip passes over in silence.
    notes: Vec<String>,
    beyond: Vec<Beyond>,
}

impl Warnings {
    fn of(board: &Value) -> Self {
        let list = |name| field(board, name).as_array().into_iter().flatten();
        Self {
            notes: list("notes")
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect(),
            beyond: list("beyond")
                .filter_map(|b| {
                    Some(Beyond {
                        pin: field(b, "pin").as_str()?.to_owned(),
                        volts: field(b, "volts").as_f64()?,
                        limit: field(b, "limit").as_f64()?,
                    })
                })
                .collect(),
        }
    }
}

/// What the boards on the schematic sent on their serial ports and warned
/// about in the last run, and the line being typed for them.
#[derive(Debug, Clone, Default)]
pub(super) struct BoardReports {
    /// By reference (`U1`).
    texts: BTreeMap<String, String>,
    warnings: BTreeMap<String, Warnings>,
    line: String,
}

impl BoardReports {
    pub(super) fn clear(&mut self) {
        self.texts.clear();
        self.warnings.clear();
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
            self.warnings.insert(r.clone(), Warnings::of(board));
        }
    }

    /// Takes in the indicators of a live answer.
    pub(super) fn take_live(&mut self, out: &Value) {
        for ind in field(out, "indicators").as_array().into_iter().flatten() {
            if let (Some(r), Some(text)) =
                (field(ind, "ref").as_str(), field(ind, "serial").as_str())
            {
                self.push(r, text);
                self.warnings.insert(r.to_owned(), Warnings::of(ind));
            }
        }
    }

    pub(super) fn text(&self, r: &str) -> &str {
        self.texts.get(r).map_or("", String::as_str)
    }
}

impl CircuitCraftApp {
    /// The boards of the design that carry the microcontroller tab's chip,
    /// by reference (`SH1.U1` on a sheet).
    pub(super) fn chip_boards(&self) -> Vec<String> {
        self.flat()
            .components
            .values()
            .filter(|c| ChipKind::of_board(c.kind) == Some(self.mcu_chip()))
            .map(|c| c.reference.clone())
            .collect()
    }

    /// Stores the microcontroller tab's program in board `r`.
    pub(super) fn board_flash(&mut self, r: &str) {
        let mut params = self.mcu_program();
        if let Value::Object(m) = &mut params {
            m.insert("ref".to_owned(), json!(r));
        }
        if let Some(out) = self.exec_part("mcu.flash", params) {
            let size = self.mcu_size(&out);
            let text = self
                .tr
                .tf("mcu_board.flashed", &[("ref", r), ("size", &size)]);
            self.log_line(true, text);
        }
    }

    /// Opens board `r`'s program in the microcontroller tab (the tab as it
    /// is for the board's chip when the board has none yet).
    fn board_edit_program(&mut self, r: &str) {
        let Some(out) = self.exec_design("mcu.read_program", json!({ "ref": r })) else {
            return;
        };
        let text = field(&out, "text").as_str().unwrap_or_default().to_owned();
        let chip = if field(&out, "chip") == ChipKind::Stm32f103c8.name() {
            ChipKind::Stm32f103c8
        } else {
            ChipKind::Atmega328p
        };
        self.stop_live();
        match field(&out, "format").as_str() {
            Some("hex") => self.mcu_hex_text(r, &text),
            Some("asm") => self.mcu_open_source(chip, text),
            _ => self.mcu_open(chip),
        }
    }

    /// The inspector's part for board `r`: program, serial monitor.
    pub(super) fn mcu_board_inspector(&mut self, ui: &mut egui::Ui, r: &str) {
        let pal = self.pal();
        let program = self
            .flat()
            .components
            .get(r)
            .and_then(|c| c.program.as_ref());
        let has = program.is_some();
        let state = match program {
            None => self.t("mcu_board.program_none"),
            Some(cc_doc::Program::Asm { text }) => self.tr.tf(
                "mcu_board.program_asm",
                &[("lines", &text.lines().count().to_string())],
            ),
            Some(cc_doc::Program::Hex { .. }) => self.t("mcu_board.program_hex"),
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(self.t("mcu_board.program")).strong());
        ui.label(egui::RichText::new(state).color(if has { pal.text } else { pal.error }));
        ui.horizontal_wrapped(|ui| {
            let label = if has {
                "mcu_board.edit"
            } else {
                "mcu_board.write"
            };
            if ui
                .button(self.t(label))
                .on_hover_text(self.t("mcu_board.edit_hint"))
                .clicked()
            {
                self.board_edit_program(r);
            }
            if has
                && ui
                    .button(self.t("mcu_board.erase"))
                    .on_hover_text(self.t("mcu_board.erase_hint"))
                    .clicked()
            {
                self.exec_part("mcu.flash", json!({ "ref": r, "erase": true }));
            }
        });
        if has {
            self.board_serial_monitor(ui, r);
        }
        self.board_warnings(ui, r);
        ui.separator();
    }

    /// What the last run warned about: voltages a pin does not take and
    /// slips of the program.
    fn board_warnings(&self, ui: &mut egui::Ui, r: &str) {
        let Some(w) = self.board_reports.warnings.get(r) else {
            return;
        };
        let pal = self.pal();
        for b in &w.beyond {
            let text = self.tr.tf(
                "mcu_board.beyond",
                &[
                    ("pin", &b.pin),
                    ("volts", &format!("{:.2}", b.volts)),
                    ("limit", &format!("{:.2}", b.limit)),
                ],
            );
            ui.label(egui::RichText::new(text).color(pal.error));
        }
        for note in &w.notes {
            ui.label(egui::RichText::new(self.tr.explain(note)).color(pal.text_dim));
        }
    }

    fn board_serial_monitor(&mut self, ui: &mut egui::Ui, r: &str) {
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
                    .id_salt("board_reports")
                    .max_height(120.0)
                    .min_scrolled_height(120.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let text = self.board_reports.text(r);
                        let shown = if text.is_empty() {
                            egui::RichText::new(self.t("mcu_board.serial_empty"))
                                .color(pal.text_dim)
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
                    .add(egui::TextEdit::singleline(&mut self.board_reports.line).desired_width(w))
                    .on_hover_text(self.t("mcu.serial_hint"));
                send = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                send |= ui.button(self.t("mcu.serial_send")).clicked();
            });
        })
        .response
        .on_disabled_hover_text(self.t("mcu_board.serial_live"));
        if send && live {
            let mut text = std::mem::take(&mut self.board_reports.line);
            text.push('\n');
            self.exec("mcu.serial_send", json!({ "ref": r, "text": text }));
        }
    }

    /// The microcontroller tab's button that stores the program in the
    /// board on the schematic (a menu when there are several).
    pub(super) fn board_flash_button(&mut self, ui: &mut egui::Ui) {
        let boards = self.chip_boards();
        let mut pick = None;
        match boards.as_slice() {
            [] => {
                ui.add_enabled(false, egui::Button::new(self.t("mcu_board.flash")))
                    .on_disabled_hover_text(self.mcu_t("mcu_board.flash_none"));
            }
            [one] => {
                let text = self.tr.tf("mcu_board.flash_to", &[("ref", one)]);
                if ui
                    .button(text)
                    .on_hover_text(self.t("mcu_board.flash_hint"))
                    .clicked()
                {
                    pick = Some(one.clone());
                }
            }
            many => {
                ui.menu_button(self.t("mcu_board.flash"), |ui| {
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
            self.board_flash(&r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_text_is_kept_per_board_and_bounded() {
        let mut s = BoardReports::default();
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
        assert!(!s.warnings.contains_key("LED1"));
        // Warnings are those of the newest report.
        s.take_live(
            &json!({ "indicators": [{ "ref": "U2", "serial": "", "notes": ["slip"],
            "beyond": [{ "pin": "PA0", "volts": 5.0, "limit": 3.6 }] }] }),
        );
        let beyond = Beyond {
            pin: "PA0".to_owned(),
            volts: 5.0,
            limit: 3.6,
        };
        let expected = Warnings {
            notes: vec!["slip".to_owned()],
            beyond: vec![beyond],
        };
        assert_eq!(s.warnings.get("U2"), Some(&expected));
        // Another run starts with empty monitors.
        s.take_run(&json!({}));
        assert_eq!(s.text("U1"), "");
    }
}
