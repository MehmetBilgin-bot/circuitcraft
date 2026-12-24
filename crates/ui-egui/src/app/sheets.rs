//! Hierarchical sheets: which sheet the schematic tab shows, the path bar
//! above it, the tree's list of sheets and the windows that make, name and
//! rename them.
//!
//! The tab shows the top sheet or a sheet opened through its block. Edits
//! go to the shown sheet (the `sheet` parameter of the schematic
//! commands), while simulation results, the board and the live run call
//! its parts by their path (`SH1.R1`).

use super::{CircuitCraftApp, Drag, EditBuffer, Selection, Tab};
use crate::icons::{self, Icon};
use cc_doc::{ComponentKind, Net, PinRef, Schematic};
use cc_engine::Session;
use egui::{Align2, Margin, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Most places of a sheet offered in the path bar.
const MAX_PLACES: usize = 200;

/// The sheet the schematic tab shows instead of the top one.
#[derive(Debug, Clone, PartialEq)]
struct OpenSheet {
    name: String,
    /// The blocks opened on the way (`SH1`, `SH2`); empty for a sheet that
    /// no block opens, which has no simulation results.
    path: Vec<String>,
    /// The sheet as a schematic of its own.
    sch: Schematic,
}

/// A net of the shown sheet.
#[derive(Debug, Clone)]
pub(super) struct ShownNet {
    pub(super) net: Net,
    /// Its name in the whole design, which the simulation uses.
    pub(super) sim: Option<String>,
}

/// The shown sheet and what is worked out of the design once per revision.
#[derive(Debug, Default)]
pub(super) struct SheetState {
    open: Option<OpenSheet>,
    revision: Option<u64>,
    /// The design with its blocks expanded, if it has any.
    flat: Option<Schematic>,
    pub(super) nets: Vec<ShownNet>,
    pub(super) form: Option<SheetForm>,
    /// Parts of the shown sheet with values of their own in this place.
    pub(super) different: BTreeSet<String>,
    pub(super) scope: Option<super::own::Scope>,
    pub(super) new_own: super::own::NewOwn,
}

#[derive(Debug, Clone, PartialEq)]
enum FormFor {
    /// An empty sheet with these ports, to place next.
    New,
    /// The selected parts on a sheet of their own.
    Selection(Vec<String>),
    Rename(String),
}

/// The window that asks for a sheet's name (and a new one's pins).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SheetForm {
    what: FormFor,
    name: String,
    left: String,
    right: String,
    error: Option<String>,
    focused: bool,
}

/// The schematic on the screen: the opened sheet or the top one.
pub(super) fn shown<'a>(state: &'a SheetState, session: &'a Session) -> &'a Schematic {
    state
        .open
        .as_ref()
        .map_or(&session.doc.schematic, |o| &o.sch)
}

/// Commands that put another design in the place of the open one.
fn swaps_design(id: &str) -> bool {
    matches!(
        id,
        "document.new"
            | "document.open"
            | "document.open_link"
            | "document.load_example"
            | "document.import"
            | "document.import_spice"
    )
}

/// The sheet the block at `path` opens.
fn sheet_at(doc: &Schematic, path: &[String]) -> Option<String> {
    let c = doc.component_at(&path.join("."))?;
    if c.kind != ComponentKind::Sheet {
        return None;
    }
    doc.sheet_name(c.value.as_deref()?).ok()
}

/// The blocks to the first place of sheet `name`; empty when it has none.
fn first_place(doc: &Schematic, name: &str) -> Vec<String> {
    doc.sheet_instances(name, 1)
        .first()
        .map(|p| p.split('.').map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Where the sheet `name` seen through `path` is after an edit: the same
/// place, another place of it, or nowhere (deleted).
fn still_open(doc: &Schematic, name: &str, path: &[String]) -> Option<(String, Vec<String>)> {
    if !path.is_empty()
        && let Some(now) = sheet_at(doc, path)
        && (now == name || !doc.sheets.contains_key(name))
    {
        return Some((now, path.to_vec()));
    }
    doc.sheets
        .contains_key(name)
        .then(|| (name.to_owned(), first_place(doc, name)))
}

/// Sheet `name` as it is at `path`: with the values its parts have there.
fn open_at(doc: &Schematic, name: &str, path: &[String]) -> Option<Schematic> {
    if path.is_empty() {
        doc.open_sheet(name).ok()
    } else {
        doc.open_place(&path.join(".")).ok()
    }
}

/// How many places sheet `name` has, counted up to `limit`.
pub(super) fn places_of(doc: &Schematic, name: &str, limit: usize) -> usize {
    doc.sheet_instances(name, limit).len()
}

/// The nets of `sch`, the sheet at `prefix` (`SH1.`), with their names in
/// `flat`. Without a prefix (a sheet in no place) they have none.
fn shown_nets(sch: &Schematic, flat: &Schematic, prefix: Option<&str>) -> Vec<ShownNet> {
    let nets = sch.nets();
    let Some(prefix) = prefix else {
        return nets
            .into_iter()
            .map(|net| ShownNet { net, sim: None })
            .collect();
    };
    let mut name_of: BTreeMap<PinRef, String> = BTreeMap::new();
    for n in flat.nets() {
        for p in n.pins {
            name_of.insert(p, n.name.clone());
        }
    }
    let aliases = flat.net_aliases();
    nets.into_iter()
        .map(|net| {
            let sim = net.pins.iter().find_map(|p| {
                let block = sch
                    .components
                    .get(&p.component)
                    .is_some_and(|c| c.kind == ComponentKind::Sheet);
                if block {
                    // A block is not in the flat design; its port is.
                    let port = format!("{prefix}{}.{}", p.component, p.pin);
                    name_of.get(aliases.get(&port.to_ascii_lowercase())?)
                } else {
                    name_of.get(&PinRef {
                        component: format!("{prefix}{}", p.component),
                        pin: p.pin.clone(),
                    })
                }
            });
            let sim = sim.cloned();
            ShownNet { net, sim }
        })
        .collect()
}

/// Pin names typed as `in, vcc gnd`.
fn pin_names(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|w| !w.is_empty())
        .collect()
}

impl CircuitCraftApp {
    /// The schematic on the screen: the opened sheet or the top one.
    pub(super) fn sch(&self) -> &Schematic {
        shown(&self.sheets, &self.session)
    }

    /// The whole design as the simulation and the board see it: every
    /// block replaced by its parts, called by their path.
    pub(super) fn flat(&self) -> &Schematic {
        self.sheets
            .flat
            .as_ref()
            .unwrap_or(&self.session.doc.schematic)
    }

    /// Runs a schematic command on the shown sheet (or, where the inspector
    /// says so, for this place of it alone), any other on the design.
    pub(super) fn exec(&mut self, id: &str, mut params: Value) -> Option<Value> {
        if let Some(here) = self.for_this_place(id, &params) {
            return self.exec_design(id, here);
        }
        if cc_engine::registry::works_on_sheet(id)
            && let Some(open) = &self.sheets.open
            && let Some(o) = params.as_object_mut()
        {
            o.insert("sheet".to_owned(), json!(open.name));
        }
        self.exec_design(id, params)
    }

    /// Path of the shown sheet before its parts' names (`SH1.`); `None` for
    /// a sheet that is in no place.
    pub(super) fn sheet_prefix(&self) -> Option<String> {
        match &self.sheets.open {
            None => Some(String::new()),
            Some(o) if o.path.is_empty() => None,
            Some(o) => Some(format!("{}.", o.path.join("."))),
        }
    }

    /// What part `r` of the shown sheet is called in the whole design.
    pub(super) fn part_path(&self, r: &str) -> Option<String> {
        self.sheet_prefix().map(|p| format!("{p}{r}"))
    }

    /// Name of the opened sheet.
    pub(super) fn open_sheet_name(&self) -> Option<&str> {
        self.sheets.open.as_ref().map(|o| o.name.as_str())
    }

    /// Brings the shown sheet up to date after command `id`: an undone or
    /// deleted sheet closes, a renamed one stays.
    pub(super) fn refresh_sheets(&mut self, id: &str) {
        if self.sheets.revision == Some(self.session.revision) {
            return;
        }
        self.sheets.revision = Some(self.session.revision);
        let old = self.sheets.open.take();
        let was = old.is_some();
        let doc = &self.session.doc.schematic;
        let next = old
            .as_ref()
            .filter(|_| !swaps_design(id))
            .and_then(|o| still_open(doc, &o.name, &o.path));
        let same = match (&old, &next) {
            (Some(o), Some((name, path))) => {
                o.path == *path && (*name == o.name || !path.is_empty())
            }
            _ => false,
        };
        self.sheets.flat = if doc.is_hierarchical() {
            doc.flat().ok().map(std::borrow::Cow::into_owned)
        } else {
            None
        };
        self.sheets.open = next.and_then(|(name, path)| {
            let sch = open_at(doc, &name, &path)?;
            Some(OpenSheet { name, path, sch })
        });
        if was && !same {
            self.sheet_changed();
        }
        self.refresh_nets();
    }

    fn refresh_nets(&mut self) {
        self.sheets.nets = shown_nets(self.sch(), self.flat(), self.sheet_prefix().as_deref());
        self.sheets.different = super::own::different(
            &self.session.doc.schematic,
            self.open_sheet_name(),
            self.sch(),
        );
    }

    /// Another sheet is on the screen: nothing of the old one stays picked.
    fn sheet_changed(&mut self) {
        self.selection = None;
        self.drag = Drag::None;
        self.routing = None;
        self.bus_tool = None;
        self.edit = EditBuffer::default();
        self.sheets.scope = None;
        self.frozen_view = None;
        self.user_view = None;
    }

    /// Shows the sheet at `path` (empty: the top sheet).
    pub(super) fn show_sheet(&mut self, path: &[String]) {
        let doc = &self.session.doc.schematic;
        let open = if path.is_empty() {
            None
        } else {
            let Some(name) = sheet_at(doc, path) else {
                return;
            };
            let Some(sch) = open_at(doc, &name, path) else {
                return;
            };
            Some(OpenSheet {
                name,
                path: path.to_vec(),
                sch,
            })
        };
        self.set_open(open);
    }

    /// Shows sheet `name` at its first place.
    fn show_sheet_named(&mut self, name: &str) {
        let doc = &self.session.doc.schematic;
        let path = first_place(doc, name);
        if !path.is_empty() {
            self.show_sheet(&path);
        } else if let Ok(sch) = doc.open_sheet(name) {
            self.set_open(Some(OpenSheet {
                name: name.to_owned(),
                path,
                sch,
            }));
        }
    }

    fn set_open(&mut self, open: Option<OpenSheet>) {
        self.tab = Tab::Schematic;
        if self.sheets.open == open {
            return;
        }
        // A held push button of the sheet left behind springs back.
        if let Some(r) = self.live.as_mut().and_then(|l| l.held.take()) {
            self.exec_part("schematic.toggle", json!({ "ref": r, "state": 0 }));
        }
        self.sheets.open = open;
        self.placing = None;
        self.sheet_changed();
        self.refresh_nets();
    }

    /// Opens the sheet of block `r` of the shown sheet.
    pub(super) fn open_block(&mut self, r: &str) {
        let Some(c) = self.sch().components.get(r) else {
            return;
        };
        if c.kind != ComponentKind::Sheet {
            return;
        }
        let name = c.value.clone().unwrap_or_default();
        match self.part_path(r) {
            Some(path) => {
                let path: Vec<String> = path.split('.').map(str::to_owned).collect();
                self.show_sheet(&path);
            }
            None => self.show_sheet_named(&name),
        }
    }

    /// Opens the selected block's sheet, if a block is selected.
    pub(super) fn open_selected_block(&mut self) {
        if let Some(Selection::Component(r)) = self.selection.clone() {
            self.open_block(&r);
        }
    }

    /// Goes to the sheet around the shown one, with its block selected.
    pub(super) fn sheet_up(&mut self) {
        let Some(mut path) = self.sheets.open.as_ref().map(|o| o.path.clone()) else {
            return;
        };
        let block = path.pop();
        self.show_sheet(&path);
        self.selection = block.map(Selection::Component);
    }

    /// Selects the part at `path` of the whole design (picked on the
    /// board): its sheet becomes the shown one.
    pub(super) fn select_path(&mut self, path: &str) {
        let (blocks, r) = path.rsplit_once('.').unwrap_or(("", path));
        if self
            .sheet_prefix()
            .as_deref()
            .map(|p| p.trim_end_matches('.'))
            != Some(blocks)
        {
            let blocks: Vec<String> = blocks
                .split('.')
                .filter(|b| !b.is_empty())
                .map(str::to_owned)
                .collect();
            let tab = self.tab;
            self.show_sheet(&blocks);
            self.tab = tab;
        }
        self.selection = Some(Selection::Component(r.to_owned()));
    }

    /// Number of the shown sheet and how many there are, in the order the
    /// PDF prints them (sheets in no place last).
    pub(super) fn sheet_page(&self) -> (usize, usize) {
        let doc = &self.session.doc.schematic;
        let mut order = doc.sheet_pages();
        for n in doc.sheets.keys() {
            if !order.iter().any(|(name, _)| name == n) {
                order.push((n.clone(), Vec::new()));
            }
        }
        let count = order.len() + 1;
        let Some(open) = &self.sheets.open else {
            return (1, count);
        };
        let place = open.path.join(".");
        let at = order
            .iter()
            .position(|(n, places)| {
                *n == open.name && (open.path.is_empty() || places.contains(&place))
            })
            .unwrap_or(0);
        (at + 2, count)
    }

    /// Path bar above the schematic: the sheets opened on the way here,
    /// and the other places of the shown one. Only designs with sheets
    /// have it.
    pub(super) fn sheet_bar(&mut self, ui: &mut egui::Ui) {
        if self.session.doc.schematic.sheets.is_empty() {
            return;
        }
        let pal = self.pal();
        let open = self.sheets.open.as_ref();
        let path: Vec<String> = open.map(|o| o.path.clone()).unwrap_or_default();
        let name = open.map(|o| o.name.clone());
        let mut go: Option<Vec<String>> = None;
        let mut up = false;
        egui::Frame::new()
            .fill(pal.panel)
            .inner_margin(Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let hint = format!("{} (PgUp)", self.t("sheets.up"));
                    ui.add_enabled_ui(name.is_some(), |ui| {
                        up = icons::button(ui, Icon::SheetUp, &hint).clicked();
                    });
                    if ui
                        .selectable_label(name.is_none(), self.t("sheets.top"))
                        .clicked()
                    {
                        go = Some(Vec::new());
                    }
                    let doc = &self.session.doc.schematic;
                    for k in 1..=path.len() {
                        let to: Vec<String> = path.iter().take(k).cloned().collect();
                        let sheet = sheet_at(doc, &to).unwrap_or_default();
                        let block = to.last().cloned().unwrap_or_default();
                        ui.label(egui::RichText::new("›").color(pal.text_dim));
                        let text = format!("{block} ({sheet})");
                        if ui.selectable_label(k == path.len(), text).clicked() {
                            go = Some(to);
                        }
                    }
                    let Some(name) = &name else {
                        ui.label(
                            egui::RichText::new(self.t("sheets.open_hint"))
                                .small()
                                .color(pal.text_dim),
                        );
                        return;
                    };
                    if path.is_empty() {
                        ui.label(egui::RichText::new("›").color(pal.text_dim));
                        ui.label(name);
                        ui.label(
                            egui::RichText::new(self.t("sheets.unplaced"))
                                .small()
                                .color(pal.text_dim),
                        );
                        return;
                    }
                    let places = doc.sheet_instances(name, MAX_PLACES);
                    if places.len() > 1 {
                        ui.separator();
                        let here = path.join(".");
                        ui.label(
                            egui::RichText::new(
                                self.tr
                                    .tf("sheets.places", &[("count", &places.len().to_string())]),
                            )
                            .color(pal.text_dim),
                        )
                        .on_hover_text(self.t("sheets.places_help"));
                        egui::ComboBox::from_id_salt("sheet_place")
                            .selected_text(&here)
                            .show_ui(ui, |ui| {
                                for p in places {
                                    if ui.selectable_label(p == here, &p).clicked() {
                                        go = Some(p.split('.').map(str::to_owned).collect());
                                    }
                                }
                            });
                        if !self.sheets.different.is_empty() {
                            ui.label(
                                egui::RichText::new(self.t("own.hint"))
                                    .small()
                                    .color(pal.accent),
                            );
                        }
                    }
                });
            });
        if up {
            self.sheet_up();
        } else if let Some(path) = go {
            self.show_sheet(&path);
        }
    }

    /// The project tree's list of sheets.
    pub(super) fn sheet_tree(&mut self, ui: &mut egui::Ui) {
        let doc = &self.session.doc.schematic;
        if doc.sheets.is_empty() {
            return;
        }
        let pal = self.pal();
        let rows: Vec<(String, usize)> = doc
            .sheets
            .keys()
            .map(|n| (n.clone(), doc.sheet_instances(n, MAX_PLACES).len()))
            .collect();
        let shown = self.open_sheet_name().map(str::to_owned);
        let mut go: Option<Option<String>> = None;
        let count = (rows.len() + 1).to_string();
        egui::CollapsingHeader::new(self.tr.tf("tree.sheets", &[("count", &count)]))
            .id_salt("tree_sheets")
            .default_open(true)
            .show(ui, |ui| {
                let row = |ui: &mut egui::Ui, icon: Icon, on: bool, text: String| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                        icons::paint(ui.painter(), r, icon, pal.text);
                        ui.selectable_label(on, text)
                    })
                    .inner
                };
                if row(ui, Icon::Sheet, shown.is_none(), self.t("sheets.top")).clicked() {
                    go = Some(None);
                }
                for (name, places) in rows {
                    let on = shown.as_deref() == Some(name.as_str());
                    let text = format!("{name}  ×{places}");
                    if row(ui, Icon::SheetBlock, on, text)
                        .on_hover_text(self.t("sheets.tree_hint"))
                        .clicked()
                    {
                        go = Some(Some(name));
                    }
                }
            });
        match go {
            Some(None) => self.show_sheet(&[]),
            Some(Some(name)) if shown.as_deref() != Some(name.as_str()) => {
                self.show_sheet_named(&name);
            }
            _ => {}
        }
    }

    /// Properties of the shown sheet, while nothing on it is selected.
    pub(super) fn sheet_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(name) = self.open_sheet_name().map(str::to_owned) else {
            return;
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(self.tr.tf("sheets.sheet", &[("name", &name)])).strong());
        self.sheet_facts(ui, &name);
        ui.label(
            egui::RichText::new(self.t("sheets.port_hint"))
                .small()
                .color(self.pal().text_dim),
        );
        let used = !self.session.doc.schematic.sheet_users(&name).is_empty();
        ui.horizontal_wrapped(|ui| {
            if ui.button(self.t("sheets.rename")).clicked() {
                self.rename_sheet_form(&name);
            }
            if ui
                .add_enabled(!used, egui::Button::new(self.t("sheets.remove")))
                .on_disabled_hover_text(self.t("sheets.remove_used"))
                .clicked()
            {
                self.exec_design("schematic.remove_sheet", json!({ "name": name }));
            }
        });
    }

    /// Pins and places of sheet `name`.
    fn sheet_facts(&self, ui: &mut egui::Ui, name: &str) {
        let doc = &self.session.doc.schematic;
        let Some(sheet) = doc.sheets.get(name) else {
            return;
        };
        let side = |right: bool| {
            let names: Vec<&str> = sheet
                .pins()
                .iter()
                .filter(|p| p.right == right)
                .map(|p| p.name)
                .collect();
            if names.is_empty() {
                "–".to_owned()
            } else {
                names.join(", ")
            }
        };
        let places = doc.sheet_instances(name, 12);
        egui::Grid::new("sheet_facts")
            .num_columns(2)
            .show(ui, |ui| {
                for (key, text) in [
                    ("sheets.left", side(false)),
                    ("sheets.right", side(true)),
                    ("sheets.placed_at", places.join(", ")),
                ] {
                    ui.label(self.t(key));
                    ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
                    ui.end_row();
                }
            });
    }

    /// The inspector's part for block `r` of sheet `name`.
    pub(super) fn block_inspector(&mut self, ui: &mut egui::Ui, r: &str, name: &str) {
        self.sheet_facts(ui, name);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(self.t("sheets.open"))
                .on_hover_text(self.t("sheets.open_hint"))
                .clicked()
            {
                self.open_block(r);
            }
            if ui.button(self.t("sheets.rename")).clicked() {
                self.rename_sheet_form(name);
            }
        });
        self.block_own(ui, r);
    }

    fn open_form(&mut self, what: FormFor, name: &str) {
        self.sheets.form = Some(SheetForm {
            what,
            name: name.to_owned(),
            left: "in".to_owned(),
            right: "out".to_owned(),
            error: None,
            focused: false,
        });
    }

    /// `sheet1`, `sheet2` …: the first name no sheet has.
    fn free_sheet_name(&self) -> String {
        let sheets = &self.session.doc.schematic.sheets;
        (1..=sheets.len() + 1)
            .map(|k| format!("sheet{k}"))
            .find(|n| !sheets.contains_key(n))
            .unwrap_or_default()
    }

    pub(super) fn new_sheet_form(&mut self) {
        let name = self.free_sheet_name();
        self.open_form(FormFor::New, &name);
    }

    /// Asks for the name of the sheet the selected parts go to.
    pub(super) fn make_sheet_form(&mut self) {
        let refs = self.selected_parts();
        if refs.is_empty() {
            return;
        }
        let name = self.free_sheet_name();
        self.open_form(FormFor::Selection(refs), &name);
    }

    fn rename_sheet_form(&mut self, name: &str) {
        self.open_form(FormFor::Rename(name.to_owned()), name);
    }

    pub(super) fn sheet_window(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.sheets.form.take() else {
            return;
        };
        let pal = self.pal();
        let (title, help, action) = match &form.what {
            FormFor::New => ("sheets.new_title", "sheets.new_help", "sheets.create"),
            FormFor::Selection(_) => ("sheets.make_title", "sheets.make_help", "sheets.create"),
            FormFor::Rename(_) => ("sheets.rename_title", "sheets.rename_help", "sheets.apply"),
        };
        let (mut open, mut done, mut cancel) = (true, false, false);
        egui::Window::new(self.t(title))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(self.t(help)).color(pal.text_dim));
                let mut edited = |ui: &mut egui::Ui, key: &str, text: &mut String, first: bool| {
                    ui.label(self.t(key));
                    let resp = ui.add(egui::TextEdit::singleline(text).desired_width(240.0));
                    ui.end_row();
                    if first && !form.focused {
                        resp.request_focus();
                        // The proposed name is selected: typing replaces it.
                        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), resp.id)
                            .unwrap_or_default();
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(text.chars().count()),
                        );
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), resp.id);
                        form.focused = true;
                    }
                    done |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                };
                egui::Grid::new("sheet_form").num_columns(2).show(ui, |ui| {
                    edited(ui, "sheets.name", &mut form.name, true);
                    if form.what == FormFor::New {
                        edited(ui, "sheets.left", &mut form.left, false);
                        edited(ui, "sheets.right", &mut form.right, false);
                    }
                });
                if let Some(e) = &form.error {
                    ui.label(egui::RichText::new(e).color(pal.error));
                }
                ui.horizontal(|ui| {
                    done |= ui.button(self.t(action)).clicked();
                    cancel = ui.button(self.t("file.cancel")).clicked();
                });
            });
        cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if cancel || !open {
            return;
        }
        if done && self.submit_sheet_form(&form) {
            return;
        }
        if done {
            form.error = self
                .log
                .iter()
                .rev()
                .find(|l| !l.ok && !l.hint)
                .map(|l| l.text.clone());
        }
        self.sheets.form = Some(form);
    }

    /// Runs the command of the sheet window; returns whether it worked.
    fn submit_sheet_form(&mut self, form: &SheetForm) -> bool {
        let name = form.name.trim();
        match &form.what {
            FormFor::New => {
                let params = json!({ "name": name, "left": pin_names(&form.left),
                                     "right": pin_names(&form.right) });
                let Some(out) = self.exec("schematic.add_sheet", params) else {
                    return false;
                };
                let name = super::field(&out, "name").as_str().unwrap_or_default();
                self.start_placing_model("sheet", name);
            }
            FormFor::Selection(refs) => {
                let params = json!({ "refs": refs, "name": name });
                let Some(out) = self.exec("schematic.make_sheet", params) else {
                    return false;
                };
                let block = super::field(&out, "ref").as_str().map(str::to_owned);
                self.selection = block.map(Selection::Component);
            }
            FormFor::Rename(old) => {
                if name.eq_ignore_ascii_case(old) {
                    return true;
                }
                let params = json!({ "name": old, "new_name": name });
                let unplaced = self
                    .sheets
                    .open
                    .as_ref()
                    .is_some_and(|o| o.path.is_empty() && o.name == *old);
                let Some(out) = self.exec("schematic.rename_sheet", params) else {
                    return false;
                };
                if unplaced && let Some(now) = super::field(&out, "name").as_str() {
                    self.show_sheet_named(now);
                }
            }
        }
        true
    }

    /// The library's stored sheets and the button for a new one.
    pub(super) fn sheet_library(&mut self, ui: &mut egui::Ui, query: &str) {
        let pal = self.pal();
        ui.label(
            egui::RichText::new(self.t("lib.cat.sheets"))
                .small()
                .strong()
                .color(pal.text_dim),
        );
        let words = format!("sheet block hierarchy {}", self.t("lib.cat.sheets")).to_lowercase();
        let names: Vec<(String, usize)> = self
            .session
            .doc
            .schematic
            .sheets
            .iter()
            .filter(|(n, _)| {
                query
                    .split_whitespace()
                    .all(|w| n.contains(w) || words.contains(w))
            })
            .map(|(n, s)| (n.clone(), s.pins().len()))
            .collect();
        let mut place = None;
        for (name, pins) in &names {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, Icon::SheetBlock, pal.text);
                let armed = self
                    .placing
                    .as_ref()
                    .is_some_and(|x| x.part == "sheet" && x.model.as_ref() == Some(name));
                let text = self.tr.tf(
                    "lib.subckt.entry",
                    &[("name", name), ("pins", &pins.to_string())],
                );
                if ui
                    .selectable_label(armed, text)
                    .on_hover_text(self.t("lib.place_hint"))
                    .clicked()
                {
                    place = Some(name.clone());
                }
            });
        }
        if ui.button(self.t("sheets.new")).clicked() {
            self.new_sheet_form();
        }
        if let Some(name) = place {
            self.start_placing_model("sheet", &name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_engine::Registry;

    fn design() -> Session {
        let mut s = Session::new();
        Registry::builtin()
            .call(
                &mut s,
                "document.load_example",
                &json!({ "name": "sheet_filter" }),
            )
            .unwrap();
        s
    }

    #[test]
    fn a_shown_sheet_follows_edits_of_the_design() {
        let mut s = design();
        let reg = Registry::builtin();
        let sh2 = vec!["SH2".to_owned()];
        let top =
            |s: &Session, name: &str, path: &[String]| still_open(&s.doc.schematic, name, path);
        assert_eq!(top(&s, "stage", &sh2), Some(("stage".into(), sh2.clone())));
        // Renamed: the same place under its new name.
        reg.call(
            &mut s,
            "schematic.rename_sheet",
            &json!({ "name": "stage", "new_name": "sk" }),
        )
        .unwrap();
        assert_eq!(top(&s, "stage", &sh2), Some(("sk".into(), sh2.clone())));
        // Its block deleted: the sheet's other place.
        let gone = |s: &mut Session, r: &str| {
            reg.call(s, "schematic.remove_component", &json!({ "ref": r }))
                .unwrap();
        };
        gone(&mut s, "SH2");
        assert_eq!(top(&s, "sk", &sh2), Some(("sk".into(), vec!["SH1".into()])));
        // No block left: still there, in no place; then deleted.
        gone(&mut s, "SH1");
        assert_eq!(top(&s, "sk", &sh2), Some(("sk".into(), vec![])));
        reg.call(&mut s, "schematic.remove_sheet", &json!({ "name": "sk" }))
            .unwrap();
        assert_eq!(top(&s, "sk", &sh2), None);
    }

    #[test]
    fn nets_of_a_sheet_get_their_names_in_the_whole_design() {
        let s = design();
        let doc = &s.doc.schematic;
        let flat = doc.flat().unwrap();
        let sheet = doc.open_sheet("stage").unwrap();
        let names = |prefix: Option<&str>| -> BTreeMap<String, Option<String>> {
            shown_nets(&sheet, &flat, prefix)
                .into_iter()
                .map(|n| (n.net.name.to_ascii_lowercase(), n.sim))
                .collect()
        };
        let (one, two) = (names(Some("SH1.")), names(Some("SH2.")));
        assert_eq!(one["in"].as_deref(), Some("in"));
        assert_eq!(one["out"].as_deref(), Some("mid"));
        assert_eq!(two["in"].as_deref(), Some("mid"));
        assert_eq!(two["out"].as_deref(), Some("out"));
        // Every net is one the simulation knows.
        let known: std::collections::BTreeSet<String> =
            flat.nets().into_iter().map(|n| n.name).collect();
        for n in one.values().chain(two.values()) {
            assert!(known.contains(n.as_deref().unwrap()), "{n:?}");
        }
        assert!(names(None).values().all(Option::is_none));
        // On the top sheet, nets that only blocks touch are found too.
        for n in shown_nets(doc, &flat, Some("")) {
            assert_eq!(n.sim.as_deref(), Some(n.net.name.as_str()));
        }
    }

    #[test]
    fn pin_lists_are_split_at_commas_and_spaces() {
        assert_eq!(pin_names(" in, vcc;gnd  x "), ["in", "vcc", "gnd", "x"]);
        assert!(pin_names(" , ").is_empty());
    }
}
