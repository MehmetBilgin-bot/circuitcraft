//! Values that one place of a sheet has of its own (`SH2.C1` differs from
//! `C1` on the sheet): whether an edit is for every place or for the shown
//! one alone, what the inspector tells about it, and a block's list.

use super::{CircuitCraftApp, sheets::places_of};
use cc_doc::{Component, ComponentKind, OwnValues, Program, Schematic};
use cc_math::units::format_si;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Commands of the inspector whose edits may be for one place alone.
const PER_PLACE: [&str; 3] = [
    "schematic.set_value",
    "schematic.set_footprint",
    "schematic.clear_own_values",
];

/// Whom the inspector's edits of a part are for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Scope {
    part: String,
    /// The shown place alone, rather than every place of the sheet.
    here: bool,
}

/// What the inspector's "give a value" row holds.
#[derive(Debug, Clone, Default)]
pub(super) struct NewOwn {
    block: String,
    part: String,
    text: String,
}

/// Whether edits of `part` are for the shown place alone: what was chosen
/// for it, else whether it differs already or the place alone was chosen for
/// another part. That choice lasts until another sheet is shown, so that
/// several parts of a block can be set in a row; the choice "everywhere"
/// is for one part, since it reaches places that are not on the screen.
fn here_for(scope: Option<&Scope>, part: &str, differs: bool) -> bool {
    match scope {
        Some(s) if s.part == part => s.here,
        Some(s) => s.here || differs,
        None => differs,
    }
}

/// Whether the places of a sheet may differ in parts of `kind`.
fn may_differ(kind: ComponentKind) -> bool {
    !kind.is_net_symbol() && kind != ComponentKind::Sheet
}

/// The parts of `shown`, sheet `sheet` as it is in one place (or the top
/// sheet, without a name), whose values are not the sheet's; and the blocks
/// that say so about parts behind them.
pub(super) fn different(
    doc: &Schematic,
    sheet: Option<&str>,
    shown: &Schematic,
) -> BTreeSet<String> {
    let stored = sheet.and_then(|n| doc.sheets.get(n)).map(|s| &s.components);
    shown
        .components
        .values()
        .filter(|c| {
            !c.own.is_empty()
                || stored
                    .and_then(|s| s.get(&c.reference))
                    .is_some_and(|s| !OwnValues::between(s, c).is_empty())
        })
        .map(|c| c.reference.clone())
        .collect()
}

/// The command parameters that clear the own values of the part at `path`:
/// those of the outermost block that has any.
fn clear_params(doc: &Schematic, path: &str) -> Option<Value> {
    let steps: Vec<&str> = path.split('.').collect();
    (1..steps.len()).find_map(|k| {
        let block = steps.get(..k)?.join(".");
        let rest = steps.get(k..)?.join(".");
        let (sheet, r) = doc.locate(&block)?;
        let own = match sheet {
            Some(s) => &doc.sheets.get(s)?.components.get(r)?.own,
            None => &doc.components.get(r)?.own,
        };
        own.contains_key(&rest)
            .then(|| json!({ "ref": format!("{r}.{rest}"), "sheet": sheet }))
    })
}

/// A value's text, shortened, or a dash.
fn text_of(v: Option<&str>) -> String {
    v.map_or_else(
        || "–".to_owned(),
        |v| cc_engine::layout::sheet_value(v).to_string(),
    )
}

impl CircuitCraftApp {
    /// Whether edits of part `r` of the shown sheet are for the shown place
    /// alone.
    fn edits_here(&self, r: &str) -> bool {
        if self.sheet_prefix().is_none_or(|p| p.is_empty()) {
            return false;
        }
        here_for(
            self.sheets.scope.as_ref(),
            r,
            self.sheets.different.contains(r),
        )
    }

    /// `params` of command `id` with the part's path in place of its
    /// reference, if the edit is for the shown place alone.
    pub(super) fn for_this_place(&self, id: &str, params: &Value) -> Option<Value> {
        let r = params.get("ref").and_then(Value::as_str)?;
        let part = r.split('.').next()?;
        let c = self.sch().components.get(part)?;
        // A block's own fields are the drawing's; those behind it are not.
        let ok = PER_PLACE.contains(&id) && (r.contains('.') || may_differ(c.kind));
        if !ok || !self.edits_here(part) {
            return None;
        }
        let mut out = params.clone();
        out.as_object_mut()?
            .insert("ref".to_owned(), json!(self.part_path(r)?));
        Some(out)
    }

    /// Part `r` as the inspector shows it: as it is in this place, or as
    /// the sheet has it while edits are for every place.
    pub(super) fn inspected(&self, r: &str) -> Option<Component> {
        let shown = self.sch().components.get(r)?;
        let stored = self
            .open_sheet_name()
            .filter(|_| !self.edits_here(r))
            .and_then(|n| self.session.doc.schematic.sheets.get(n))
            .and_then(|s| s.components.get(r));
        Some(stored.unwrap_or(shown).clone())
    }

    /// Runs a command on the part at `params.ref`, a path, in that place
    /// alone; on its sheet where that is the part's only place.
    pub(super) fn exec_part(&mut self, id: &str, mut params: Value) -> Option<Value> {
        let doc = &self.session.doc.schematic;
        let only = params
            .get("ref")
            .and_then(Value::as_str)
            .filter(|path| clear_params(doc, path).is_none())
            .and_then(|path| doc.locate(path))
            .and_then(|(sheet, r)| Some((sheet?.to_owned(), r.to_owned())))
            .filter(|(sheet, _)| doc.sheet_instances(sheet, 2).len() < 2);
        if let Some((sheet, r)) = only
            && let Some(o) = params.as_object_mut()
        {
            o.insert("sheet".to_owned(), json!(sheet));
            o.insert("ref".to_owned(), json!(r));
        }
        self.exec_design(id, params)
    }

    /// The inspector's rows about part or block `r` of an opened sheet:
    /// whom edits are for, and what differs in this place.
    pub(super) fn scope_rows(&mut self, ui: &mut egui::Ui, r: &str) {
        let Some(name) = self.open_sheet_name().map(str::to_owned) else {
            return;
        };
        let Some(place) = self.sheet_prefix().filter(|p| !p.is_empty()) else {
            return;
        };
        let place = place.trim_end_matches('.').to_owned();
        let doc = &self.session.doc.schematic;
        let Some(shown) = self.sch().components.get(r).cloned() else {
            return;
        };
        let differs = self.sheets.different.contains(r);
        let block = shown.kind == ComponentKind::Sheet;
        if shown.kind.is_net_symbol() || (!differs && places_of(doc, &name, 2) < 2) {
            return;
        }
        let pal = self.pal();
        let was = self.edits_here(r);
        let mut here = was;
        ui.horizontal_wrapped(|ui| {
            ui.label(self.t("own.scope"))
                .on_hover_text(self.t("own.scope_help"));
            ui.selectable_value(&mut here, false, self.t("own.everywhere"))
                .on_hover_text(self.t("own.scope_help"));
            ui.selectable_value(
                &mut here,
                true,
                self.tr.tf("own.here", &[("place", &place)]),
            )
            .on_hover_text(self.t("own.scope_help"));
        });
        if here != was {
            self.sheets.scope = Some(Scope {
                part: r.to_owned(),
                here,
            });
            // The fields show the other values from now on.
            self.edit.revision = u64::MAX;
        }
        // A block's list is below its pins.
        if !differs || block {
            return;
        }
        let stored = self
            .session
            .doc
            .schematic
            .sheets
            .get(&name)
            .and_then(|s| s.components.get(r));
        let rows = stored
            .map(|s| self.own_texts(&OwnValues::between(s, &shown), s, &shown))
            .unwrap_or_default();
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, pal.border))
            .inner_margin(4.0)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(self.tr.tf("own.differs", &[("place", &place)])).small(),
                );
                for row in rows {
                    ui.label(egui::RichText::new(row).small().color(pal.accent));
                }
                if ui
                    .button(self.t("own.follow"))
                    .on_hover_text(self.t("own.follow_help"))
                    .clicked()
                {
                    let path = format!("{place}.{r}");
                    let params = clear_params(&self.session.doc.schematic, &path);
                    if let Some(p) = params {
                        self.sheets.scope = None;
                        self.exec_design("schematic.clear_own_values", p);
                    }
                }
            });
        ui.add_space(4.0);
    }

    /// `Value: 100n (sheet: 10n)` for every field in `own`; `here` is the
    /// part with them, `sheet` without.
    fn own_texts(&self, own: &OwnValues, sheet: &Component, here: &Component) -> Vec<String> {
        let text = |c: &Component, field: &str| -> String {
            match field {
                "value" => text_of(c.value.as_deref()),
                "source" => match &c.source {
                    None => text_of(c.value.as_deref()),
                    Some(cc_doc::SourceWave::Dc { value }) => {
                        format!("{} {}", self.t("wave.dc"), format_si(*value))
                    }
                    Some(cc_doc::SourceWave::Pulse { .. }) => self.t("wave.pulse"),
                    Some(cc_doc::SourceWave::Sine { .. }) => self.t("wave.sine"),
                },
                "footprint" => cc_engine::pcb::footprint_name(c)
                    .unwrap_or_else(|| self.t("inspector.footprint_none")),
                "program" => match &c.program {
                    None => self.t("mcu_board.program_none"),
                    Some(Program::Hex { .. }) => self.t("mcu_board.program_hex"),
                    Some(Program::Asm { text }) => self.tr.tf(
                        "mcu_board.program_asm",
                        &[("lines", &text.lines().count().to_string())],
                    ),
                },
                name => c
                    .params
                    .get(name)
                    .copied()
                    .or_else(|| cc_engine::component_default(c, name))
                    .map_or_else(|| "–".to_owned(), format_si),
            }
        };
        own.fields()
            .map(|f| {
                let label = match f {
                    "value" => self.t("field.value"),
                    "source" => self.t("inspector.wave"),
                    "footprint" => self.t("inspector.footprint"),
                    "program" => self.t("mcu_board.program"),
                    // A subcircuit's parameters have no translated name.
                    p if self.tr.has(&format!("field.{p}")) => self.t(&format!("field.{p}")),
                    p => p.to_owned(),
                };
                self.tr.tf(
                    "own.row",
                    &[
                        ("field", &label),
                        ("here", &text(here, f)),
                        ("sheet", &text(sheet, f)),
                    ],
                )
            })
            .collect()
    }

    /// The parts behind block `r` with values of their own, and a row that
    /// gives another one a value.
    pub(super) fn block_own(&mut self, ui: &mut egui::Ui, r: &str) {
        let pal = self.pal();
        let Some(block) = self.inspected(r) else {
            return;
        };
        let doc = &self.session.doc.schematic;
        let sheet = block.value.as_deref().and_then(|v| doc.sheets.get(v));
        let Some(sheet) = sheet else {
            return;
        };
        let rows: Vec<(String, Vec<String>)> = block
            .own
            .iter()
            .filter_map(|(part, own)| {
                let (sheet, here) = doc.part_behind(&block, part)?;
                Some((part.clone(), self.own_texts(own, &sheet, &here)))
            })
            .collect();
        let choices: Vec<(String, String)> = sheet
            .components
            .values()
            .filter(|c| may_differ(c.kind) && c.value.is_some())
            .map(|c| {
                let part = doc.part_behind(&block, &c.reference);
                let now = text_of(part.as_ref().and_then(|(_, p)| p.value.as_deref()));
                (c.reference.clone(), now)
            })
            .collect();
        ui.add_space(4.0);
        ui.label(egui::RichText::new(self.t("own.block_title")).strong())
            .on_hover_text(self.t("own.block_help"));
        if rows.is_empty() {
            ui.label(
                egui::RichText::new(self.t("own.block_none"))
                    .small()
                    .color(pal.text_dim),
            );
        }
        let mut follow = None;
        for (part, texts) in &rows {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(self.t("own.follow"))
                    .clicked()
                {
                    follow = Some(part.clone());
                }
                ui.label(egui::RichText::new(part).monospace());
                ui.label(
                    egui::RichText::new(texts.join(", "))
                        .small()
                        .color(pal.accent),
                );
            });
        }
        if let Some(part) = follow {
            self.exec(
                "schematic.clear_own_values",
                json!({ "ref": format!("{r}.{part}") }),
            );
            return;
        }
        if choices.is_empty() {
            return;
        }
        let new = &mut self.sheets.new_own;
        if new.block != r || !choices.iter().any(|(p, _)| *p == new.part) {
            *new = NewOwn {
                block: r.to_owned(),
                part: choices.first().map(|(p, _)| p.clone()).unwrap_or_default(),
                text: String::new(),
            };
        }
        let mut new = std::mem::take(new);
        let mut give = false;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("own_part")
                .selected_text(&new.part)
                .width(56.0)
                .show_ui(ui, |ui| {
                    for (part, now) in &choices {
                        ui.selectable_value(&mut new.part, part.clone(), format!("{part}  {now}"));
                    }
                });
            let now = choices.iter().find(|(p, _)| *p == new.part);
            let hint = now.map(|(_, v)| v.clone()).unwrap_or_default();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut new.text)
                    .hint_text(hint)
                    .desired_width(80.0),
            );
            give = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            give |= ui
                .button(self.t("own.give"))
                .on_hover_text(self.t("own.give_help"))
                .clicked();
        });
        let value = new.text.trim().to_owned();
        if give && !value.is_empty() {
            let params = json!({ "ref": format!("{r}.{}", new.part), "value": value });
            if self.exec("schematic.set_value", params).is_some() {
                new.text.clear();
            }
        }
        self.sheets.new_own = new;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_engine::{Registry, Session};

    #[test]
    fn differing_parts_are_found_and_cleared_where_they_are_kept() {
        let mut s = Session::new();
        let reg = Registry::builtin();
        let mut call = |id: &str, p: Value| {
            reg.call(&mut s, id, &p).unwrap();
            s.doc.schematic.clone()
        };
        let doc = call("document.load_example", json!({ "name": "filter_bank" }));
        let at = |doc: &Schematic, path: &str, sheet: &str| -> Vec<String> {
            let shown = doc.open_place(path).unwrap();
            different(doc, Some(sheet), &shown).into_iter().collect()
        };
        assert_eq!(at(&doc, "SH1", "band"), ["C1", "C2"]);
        assert!(at(&doc, "SH2", "band").is_empty());
        let top: Vec<String> = different(&doc, None, &doc).into_iter().collect();
        assert_eq!(top, ["SH1", "SH3"]);
        assert_eq!(
            clear_params(&doc, "SH1.C1"),
            Some(json!({ "ref": "SH1.C1", "sheet": null }))
        );
        assert_eq!(clear_params(&doc, "SH2.C1"), None);
        assert_eq!(clear_params(&doc, "V1"), None);
        // Said by a block further in, for every place around it.
        let doc = call(
            "schematic.make_sheet",
            json!({ "refs": ["SH1", "SH2", "SH3"], "name": "bank" }),
        );
        let place = doc.sheet_instances("bank", 1).remove(0);
        let path = format!("{place}.SH1.C1");
        assert_eq!(
            clear_params(&doc, &path),
            Some(json!({ "ref": "SH1.C1", "sheet": "bank" }))
        );
        assert_eq!(at(&doc, &format!("{place}.SH1"), "band"), ["C1", "C2"]);
        assert_eq!(at(&doc, &place, "bank"), ["SH1", "SH3"]);
        call(
            "schematic.clear_own_values",
            clear_params(&doc, &path).unwrap(),
        );
    }

    #[test]
    fn the_place_alone_stays_chosen_from_part_to_part() {
        let of = |part: &str, here| Scope {
            part: part.to_owned(),
            here,
        };
        assert!(!here_for(None, "C1", false));
        assert!(here_for(None, "C1", true));
        let alone = of("C1", true);
        assert!(here_for(Some(&alone), "C1", false));
        assert!(here_for(Some(&alone), "C2", false));
        // "Everywhere" holds for the part it was chosen for, no other.
        let all = of("C1", false);
        assert!(!here_for(Some(&all), "C1", true));
        assert!(here_for(Some(&all), "C2", true));
        assert!(!here_for(Some(&all), "C2", false));
    }
}
