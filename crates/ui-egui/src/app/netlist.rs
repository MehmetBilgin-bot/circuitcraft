//! File → SPICE netlist…: the deck other simulators read, to look at, copy
//! and save. The text comes from `document.export_spice`.

use super::{CircuitCraftApp, FileMode, field};
use egui::{Align2, Color32, pos2};
use serde_json::{Value, json};

/// The netlist window; its text follows the design.
pub(super) struct NetlistWindow {
    /// Parts of the sheets on the top level instead of one `.subckt` per
    /// sheet.
    flat: bool,
    revision: u64,
    /// The deck, or why the design has none.
    text: Result<String, String>,
}

/// Parameters of `document.export_spice`.
fn params(flat: bool, path: Option<&str>) -> Value {
    match path {
        Some(path) => json!({ "flat": flat, "path": path }),
        None => json!({ "flat": flat }),
    }
}

impl CircuitCraftApp {
    pub(super) fn open_netlist(&mut self) {
        self.netlist = Some(NetlistWindow {
            flat: false,
            revision: u64::MAX,
            text: Ok(String::new()),
        });
    }

    /// Writes the deck to a file; returns whether it was written.
    pub(super) fn netlist_to(&mut self, path: &str) -> bool {
        let flat = self.netlist.as_ref().is_some_and(|n| n.flat);
        if self
            .exec("document.export_spice", params(flat, Some(path)))
            .is_none()
        {
            return false;
        }
        let text = self.tr.tf("netlist.saved", &[("path", path)]);
        self.log_line(true, text);
        true
    }

    /// Save…: the platform's Save window, or the path prompt.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_netlist(&mut self, _text: &str) {
        use crate::native_file as nf;
        let name = nf::export_name(&self.file_path, "cir");
        if !nf::available() {
            self.export_path = name;
            self.file_dialog = Some(FileMode::SaveNetlist);
            return;
        }
        let picked = nf::save_export(
            &self.t("netlist.save"),
            &self.t("file.filter_spice"),
            "cir",
            nf::start_dir(&self.file_path).as_deref(),
            &name,
        );
        if let Some(path) = picked {
            self.netlist_to(&path.to_string_lossy());
        }
    }

    /// Save…: a download.
    #[cfg(target_arch = "wasm32")]
    fn save_netlist(&mut self, text: &str) {
        let name = crate::web_file::download_name_with(&self.file_path, "cir");
        let (ok, line) = match crate::web_file::download_text(&name, text, "text/plain") {
            Ok(()) => (true, self.tr.tf("netlist.downloaded", &[("name", &name)])),
            Err(e) => (false, self.tr.tf("file.failed", &[("message", &e)])),
        };
        self.log_line(ok, line);
    }

    pub(super) fn netlist_window(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.netlist else {
            return;
        };
        // Refresh quietly (a read-only command) when the design changed.
        if window.revision != self.session.revision {
            window.revision = self.session.revision;
            window.text = self
                .registry
                .call(
                    &mut self.session,
                    "document.export_spice",
                    &params(window.flat, None),
                )
                .map(|out| {
                    let deck = field(&out, "netlist").as_str().unwrap_or_default();
                    deck.to_owned()
                })
                .map_err(|e| e.to_string());
        }
        let Some(window) = &self.netlist else {
            return;
        };
        let mut flat = window.flat;
        let sheets = self.session.doc.schematic.is_hierarchical();
        let mut open = true;
        let (mut copy, mut save) = (false, false);
        egui::Window::new(self.t("netlist.title"))
            // Movable: the text follows edits of the drawing behind it.
            .pivot(Align2::CENTER_TOP)
            .default_pos(pos2(ctx.content_rect().center().x, 80.0))
            .collapsible(false)
            .resizable(true)
            .default_width(640.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let small = |text: String| egui::RichText::new(text).small().color(Color32::GRAY);
                ui.label(small(self.t("netlist.hint")));
                if sheets {
                    ui.horizontal(|ui| {
                        ui.label(self.t("netlist.sheets"));
                        ui.selectable_value(&mut flat, false, self.t("netlist.nested"))
                            .on_hover_text(self.t("netlist.nested_hint"));
                        ui.selectable_value(&mut flat, true, self.t("netlist.flat"))
                            .on_hover_text(self.t("netlist.flat_hint"));
                    });
                }
                ui.separator();
                match &window.text {
                    Ok(deck) => {
                        egui::ScrollArea::both().max_height(420.0).show(ui, |ui| {
                            // Read-only: the text can be selected, not changed.
                            ui.add(
                                egui::TextEdit::multiline(&mut deck.as_str())
                                    .code_editor()
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    }
                    Err(why) => {
                        ui.label(self.tr.tf("netlist.none", &[("message", why)]));
                    }
                }
                ui.separator();
                ui.add_enabled_ui(window.text.is_ok(), |ui| {
                    ui.horizontal(|ui| {
                        copy = ui.button(self.t("netlist.copy")).clicked();
                        save = ui.button(self.t("netlist.save")).clicked();
                    });
                });
            });
        let text = window.text.clone().unwrap_or_default();
        if !open {
            self.netlist = None;
        } else if let Some(n) = self.netlist.as_mut()
            && n.flat != flat
        {
            n.flat = flat;
            n.revision = u64::MAX;
        }
        if copy {
            ctx.copy_text(text);
            let line = self.t("netlist.copied");
            self.log_line(true, line);
        } else if save {
            self.save_netlist(&text);
        }
    }
}
