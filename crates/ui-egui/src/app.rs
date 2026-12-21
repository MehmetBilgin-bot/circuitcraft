use crate::icons::{self, Icon};
use crate::theme::{self, DARK};
use cc_engine::{Registry, Session};
use cc_i18n::{Catalog, Lang};
use cc_mcp::{McpServer, ServerConfig};
use cc_pcb_geom::symbol::{self, SymShape};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Schematic,
    Scope,
    Bode,
    Pcb,
}

/// Result of the in-process MCP self-check performed at start-up.
struct McpStatus {
    /// `(protocol, tool count)` when the self-check passed.
    ready: Option<(String, usize)>,
}

impl McpStatus {
    fn probe() -> Self {
        let mut server = McpServer::new(ServerConfig::default());
        let init = server.handle_message(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"circuitcraft-ui","version":"0"}}}"#,
        );
        let _ = server.handle_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        let tools = server.handle_message(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let count = tools
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| {
                v.pointer("/result/tools")
                    .and_then(Value::as_array)
                    .map(Vec::len)
            })
            .unwrap_or(0);
        match (init, server.protocol()) {
            (Some(_), Some(p)) if count > 0 => Self {
                ready: Some((p.to_owned(), count)),
            },
            _ => Self { ready: None },
        }
    }
}

struct LogLine {
    ok: bool,
    text: String,
}

pub struct CircuitCraftApp {
    registry: Registry,
    session: Session,
    tab: Tab,
    tstop_ms: f64,
    mcp: McpStatus,
    console: String,
    log: Vec<LogLine>,
    tr: Catalog,
}

/// Language from `CIRCUITCRAFT_LANG`, `LC_ALL`, `LC_MESSAGES` or `LANG`, then
/// `system_locale` (the OS or browser locale, supplied by the app shell);
/// English when none is set or recognised.
pub fn detect_language(system_locale: Option<&str>) -> Lang {
    let vars: Vec<Option<String>> = ["CIRCUITCRAFT_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .map(|k| std::env::var(k).ok())
        .collect();
    Lang::detect(
        vars.iter()
            .map(Option::as_deref)
            .chain(std::iter::once(system_locale)),
    )
}

impl CircuitCraftApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::with_language(cc, detect_language(None))
    }

    pub fn with_language(cc: &eframe::CreationContext<'_>, lang: Lang) -> Self {
        theme::apply(&cc.egui_ctx, &DARK);
        let mut app = Self {
            registry: Registry::builtin(),
            session: Session::new(),
            tab: Tab::Schematic,
            tstop_ms: 5.0,
            mcp: McpStatus::probe(),
            console: String::new(),
            log: Vec::new(),
            tr: Catalog::new(lang),
        };
        app.exec("document.load_example", json!({ "name": "rc_lowpass" }));
        app
    }

    /// Translated message (owned, so it can be used while `self` is borrowed mutably).
    fn t(&self, key: &str) -> String {
        self.tr.t(key).to_owned()
    }

    fn mcp_detail(&self) -> String {
        match &self.mcp.ready {
            Some((p, n)) => self
                .tr
                .tf("mcp.ready", &[("protocol", p), ("count", &n.to_string())]),
            None => self.t("mcp.failed"),
        }
    }

    /// Every UI action goes through the command registry.
    fn exec(&mut self, id: &str, params: Value) -> Option<Value> {
        match self.registry.call(&mut self.session, id, &params) {
            Ok(v) => {
                self.log.push(LogLine {
                    ok: true,
                    text: self.tr.tf("log.ok", &[("command", id)]),
                });
                Some(v)
            }
            Err(e) => {
                self.log.push(LogLine {
                    ok: false,
                    text: self.tr.tf(
                        "log.err",
                        &[
                            ("command", id),
                            ("category", self.tr.t(&format!("error.{}", e.code()))),
                            ("message", &e.to_string()),
                        ],
                    ),
                });
                None
            }
        }
    }

    fn run_console(&mut self) {
        let line = std::mem::take(&mut self.console);
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let (id, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let params = if rest.trim().is_empty() {
            Ok(json!({}))
        } else {
            serde_json::from_str::<Value>(rest)
        };
        match params {
            Ok(p) => {
                if let Some(v) = self.exec(id, p) {
                    let mut s = v.to_string();
                    if s.len() > 400 {
                        s.truncate(s.char_indices().nth(400).map_or(s.len(), |(i, _)| i));
                        s.push('…');
                    }
                    self.log.push(LogLine { ok: true, text: s });
                }
            }
            Err(e) => self.log.push(LogLine {
                ok: false,
                text: self
                    .tr
                    .tf("console.invalid_json", &[("error", &e.to_string())]),
            }),
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui) {
        ui.heading(self.t("tree.project"));
        ui.label(egui::RichText::new(&self.session.doc.title).strong());
        egui::CollapsingHeader::new(self.tr.tf(
            "tree.components",
            &[(
                "count",
                &self.session.doc.schematic.components.len().to_string(),
            )],
        ))
        .default_open(true)
        .show(ui, |ui| {
            for c in self.session.doc.schematic.components.values() {
                let icon = match c.kind.as_str() {
                    "resistor" | "inductor" => Icon::Resistor,
                    "capacitor" => Icon::Capacitor,
                    "ground" => Icon::Ground,
                    _ => Icon::Source,
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, icon, DARK.ink);
                    ui.label(format!(
                        "{}  {}",
                        c.reference,
                        c.value.as_deref().unwrap_or("")
                    ));
                });
            }
        });
        let nets = self.session.doc.schematic.nets();
        egui::CollapsingHeader::new(
            self.tr
                .tf("tree.nets", &[("count", &nets.len().to_string())]),
        )
        .default_open(true)
        .show(ui, |ui| {
            for n in nets {
                ui.label(format!("{} — {}", n.name, n.pins.len()))
                    .on_hover_text(
                        n.pins
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
            }
        });
        let copper_key = self.t("tree.copper");
        egui::CollapsingHeader::new(self.t("tree.board")).show(ui, |ui| {
            let layers: Vec<String> = self
                .session
                .doc
                .board
                .stackup
                .copper_layers()
                .map(|l| format!("{l:?}"))
                .collect();
            ui.label(copper_key.replace("{layers}", &layers.join(", ")));
        });
    }

    fn schematic(&self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, DARK.bg_canvas);
        let step = 20.0;
        let mut x = rect.left();
        while x < rect.right() {
            let mut y = rect.top();
            while y < rect.bottom() {
                p.circle_filled(pos2(x, y), 0.8, DARK.grid);
                y += step;
            }
            x += step;
        }
        let comps: Vec<_> = self.session.doc.schematic.components.values().collect();
        if comps.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                self.tr.t("schematic.empty"),
                FontId::proportional(16.0),
                DARK.ink,
            );
            return;
        }
        let (mut min, mut max) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
        for c in &comps {
            min = min.min(pos2(c.position.0 - 5.0, c.position.1 - 5.0));
            max = max.max(pos2(c.position.0 + 5.0, c.position.1 + 5.0));
        }
        let scale = ((rect.width() - 60.0) / (max.x - min.x))
            .min((rect.height() - 60.0) / (max.y - min.y))
            .clamp(2.0, 40.0);
        let origin =
            rect.center() - vec2((min.x + max.x) * 0.5 * scale, (min.y + max.y) * 0.5 * scale);
        let to = |x: f32, y: f32| -> Pos2 { origin + vec2(x * scale, y * scale) };
        let sch = &self.session.doc.schematic;
        let pin_pos = |r: &str, pin: &str| -> Option<Pos2> {
            let c = sch.components.get(r)?;
            let s = symbol::builtin(c.kind.as_str())?;
            let pp = s.pins.iter().find(|q| q.name == pin)?;
            Some(to(c.position.0 + pp.at.x, c.position.1 + pp.at.y))
        };
        let wire = Stroke::new(2.0, DARK.wire);
        for conn in &sch.connections {
            if let (Some(a), Some(b)) = (
                pin_pos(&conn.a.component, &conn.a.pin),
                pin_pos(&conn.b.component, &conn.b.pin),
            ) {
                p.line_segment([a, pos2(b.x, a.y)], wire);
                p.line_segment([pos2(b.x, a.y), b], wire);
                p.circle_filled(a, 2.5, DARK.wire);
                p.circle_filled(b, 2.5, DARK.wire);
                if let Some(n) = &conn.net {
                    p.text(
                        pos2((a.x + b.x) * 0.5, a.y - 4.0),
                        Align2::CENTER_BOTTOM,
                        n,
                        FontId::monospace(12.0),
                        DARK.wire,
                    );
                }
            }
        }
        let ink = Stroke::new(1.8, DARK.ink);
        for c in comps {
            let Some(sym) = symbol::builtin(c.kind.as_str()) else {
                continue;
            };
            for shape in &sym.shapes {
                match shape {
                    SymShape::Polyline(pts) => {
                        let pts: Vec<Pos2> = pts
                            .iter()
                            .map(|q| to(c.position.0 + q.x, c.position.1 + q.y))
                            .collect();
                        p.add(egui::Shape::line(pts, ink));
                    }
                    SymShape::Circle { center, radius } => {
                        p.circle_stroke(
                            to(c.position.0 + center.x, c.position.1 + center.y),
                            radius * scale,
                            ink,
                        );
                    }
                }
            }
            let label = format!("{} {}", c.reference, c.value.as_deref().unwrap_or(""));
            p.text(
                to(c.position.0 + 2.0, c.position.1),
                Align2::LEFT_CENTER,
                label.trim(),
                FontId::monospace(12.0),
                DARK.ink,
            );
        }
    }

    fn scope(&self, ui: &mut egui::Ui) {
        match &self.session.last_tran {
            Some(tran) => {
                let series: Vec<(String, Vec<f64>)> = tran
                    .signals
                    .iter()
                    .filter(|(k, _)| k.starts_with("v("))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let t_end = tran.time.last().copied().unwrap_or(0.0);
                plot_xy(
                    ui,
                    "",
                    &tran.time,
                    &series,
                    "V",
                    (String::from("0"), format!("{:.3} ms", t_end * 1e3)),
                );
            }
            None => plot_xy(
                ui,
                &self.t("plot.no_results"),
                &[],
                &[],
                "",
                (String::new(), String::new()),
            ),
        }
    }

    fn bode(&self, ui: &mut egui::Ui) {
        match &self.session.last_ac {
            Some(ac) => {
                let xs: Vec<f64> = ac.freq.iter().map(|f| f.log10()).collect();
                let series: Vec<(String, Vec<f64>)> = ac
                    .signals
                    .iter()
                    .filter(|(k, _)| k.starts_with("v("))
                    .map(|(k, c)| {
                        (
                            format!("{k} dB"),
                            (0..xs.len())
                                .filter_map(|i| c.get(i))
                                .map(|z| z.db().max(-400.0))
                                .collect(),
                        )
                    })
                    .collect();
                let f = |v: Option<&f64>| v.map_or(String::new(), |f| format!("{f:.3e} Hz"));
                plot_xy(
                    ui,
                    "",
                    &xs,
                    &series,
                    "dB",
                    (f(ac.freq.first()), f(ac.freq.last())),
                );
            }
            None => plot_xy(
                ui,
                &self.t("plot.no_results"),
                &[],
                &[],
                "",
                (String::new(), String::new()),
            ),
        }
    }

    fn pcb(&self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, DARK.bg_canvas);
        icons::paint(
            &p,
            Rect::from_center_size(rect.center() - vec2(0.0, 30.0), vec2(48.0, 48.0)),
            Icon::Board,
            DARK.grid,
        );
        p.text(
            rect.center() + vec2(0.0, 20.0),
            Align2::CENTER_CENTER,
            self.tr.t("pcb.unsupported"),
            FontId::proportional(14.0),
            DARK.ink,
        );
    }
}

impl eframe::App for CircuitCraftApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("CircuitCraft")
                        .strong()
                        .color(DARK.accent),
                );
                ui.separator();
                if icons::button(
                    ui,
                    Icon::Undo,
                    &format!("{} (edit.undo)", self.t("tool.undo")),
                )
                .clicked()
                {
                    self.exec("edit.undo", json!({}));
                }
                if icons::button(
                    ui,
                    Icon::Redo,
                    &format!("{} (edit.redo)", self.t("tool.redo")),
                )
                .clicked()
                {
                    self.exec("edit.redo", json!({}));
                }
                ui.separator();
                if icons::button(
                    ui,
                    Icon::Resistor,
                    &format!("{} (schematic.add_component)", self.t("tool.add_resistor")),
                )
                .clicked()
                {
                    self.exec(
                        "schematic.add_component",
                        json!({ "kind": "resistor", "value": "1k" }),
                    );
                }
                if icons::button(
                    ui,
                    Icon::Capacitor,
                    &format!("{} (schematic.add_component)", self.t("tool.add_capacitor")),
                )
                .clicked()
                {
                    self.exec(
                        "schematic.add_component",
                        json!({ "kind": "capacitor", "value": "100n" }),
                    );
                }
                if icons::button(
                    ui,
                    Icon::Diode,
                    &format!("{} (schematic.add_component)", self.t("tool.add_diode")),
                )
                .clicked()
                {
                    self.exec("schematic.add_component", json!({ "kind": "diode" }));
                }
                if icons::button(
                    ui,
                    Icon::Ground,
                    &format!("{} (schematic.add_component)", self.t("tool.add_ground")),
                )
                .clicked()
                {
                    self.exec("schematic.add_component", json!({ "kind": "ground" }));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut lang = self.tr.lang();
                    egui::ComboBox::from_id_salt("language")
                        .selected_text(lang.native_name())
                        .show_ui(ui, |ui| {
                            for l in Lang::ALL {
                                ui.selectable_value(&mut lang, l, l.native_name());
                            }
                        })
                        .response
                        .on_hover_text(self.t("lang.label"));
                    if lang != self.tr.lang() {
                        self.tr = Catalog::new(lang);
                    }
                    ui.separator();
                    let c = if self.mcp.ready.is_some() {
                        DARK.ok
                    } else {
                        DARK.error
                    };
                    ui.label(egui::RichText::new(self.mcp_detail()).small());
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, c);
                });
            });
        });

        egui::Panel::bottom("sim")
            .resizable(true)
            .default_size(120.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(self.t("sim.title"));
                    if ui.button(self.t("sim.op")).clicked()
                        && let Some(v) = self.exec("sim.run_op", json!({}))
                    {
                        self.log.push(LogLine {
                            ok: true,
                            text: v.to_string(),
                        });
                    }
                    ui.label(self.t("sim.tstop"));
                    ui.add(
                        egui::DragValue::new(&mut self.tstop_ms)
                            .range(0.001..=10_000.0)
                            .speed(0.1),
                    );
                    if icons::button(
                        ui,
                        Icon::Play,
                        &format!("{} (sim.run_tran)", self.t("sim.run_tran")),
                    )
                    .clicked()
                    {
                        let tstop = self.tstop_ms * 1e-3;
                        if self
                            .exec("sim.run_tran", json!({ "tstop": tstop, "max_points": 2 }))
                            .is_some()
                        {
                            self.tab = Tab::Scope;
                        }
                    }
                    if icons::button(
                        ui,
                        Icon::Bode,
                        &format!("{} (sim.run_ac)", self.t("sim.run_ac")),
                    )
                    .clicked()
                        && self
                            .exec(
                                "sim.run_ac",
                                json!({ "fstart": 1.0, "fstop": 1e6, "points": 50 }),
                            )
                            .is_some()
                    {
                        self.tab = Tab::Bode;
                    }
                    ui.separator();
                    ui.label(self.tr.tf(
                        "sim.revision",
                        &[("revision", &self.session.revision.to_string())],
                    ));
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for l in self
                            .log
                            .iter()
                            .rev()
                            .take(200)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                        {
                            let c = if l.ok { DARK.ink } else { DARK.error };
                            ui.label(egui::RichText::new(&l.text).monospace().color(c));
                        }
                    });
            });

        egui::Panel::left("tree")
            .resizable(true)
            .default_size(220.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.tree(ui));
            });

        egui::Panel::right("agent")
            .resizable(true)
            .default_size(300.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Agent, DARK.accent);
                    ui.heading(self.t("agent.title"));
                });
                let color = if self.mcp.ready.is_some() {
                    DARK.ok
                } else {
                    DARK.error
                };
                ui.colored_label(color, self.mcp_detail());
                ui.label(
                    egui::RichText::new(format!(
                        "{}\ncircuitcraft-cli mcp --headless --allow-path DIR",
                        self.t("agent.connect_hint")
                    ))
                    .monospace()
                    .small(),
                );
                ui.separator();
                ui.label(self.t("agent.console"));
                ui.label(
                    egui::RichText::new(self.t("agent.console_example"))
                        .small()
                        .color(Color32::GRAY),
                );
                let hint = self.t("agent.console_hint");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.console)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.run_console();
                    resp.request_focus();
                }
                ui.separator();
                ui.collapsing(self.t("agent.commands"), |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for c in self.registry.list() {
                                ui.label(egui::RichText::new(c.id).monospace())
                                    .on_hover_text(self.tr.tf(&format!("cmd.{}", c.id), &[]));
                            }
                        });
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, icon, name) in [
                    (Tab::Schematic, Icon::Resistor, self.t("tab.schematic")),
                    (Tab::Pcb, Icon::Board, self.t("tab.pcb")),
                    (Tab::Scope, Icon::Scope, self.t("tab.scope")),
                    (Tab::Bode, Icon::Bode, self.t("tab.bode")),
                ] {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(
                        ui.painter(),
                        r,
                        icon,
                        if self.tab == tab {
                            DARK.accent
                        } else {
                            DARK.ink
                        },
                    );
                    ui.selectable_value(&mut self.tab, tab, name);
                }
            });
            ui.separator();
            match self.tab {
                Tab::Schematic => self.schematic(ui),
                Tab::Scope => self.scope(ui),
                Tab::Bode => self.bode(ui),
                Tab::Pcb => self.pcb(ui),
            }
        });
    }
}

/// Draws an auto-scaled line plot of `series` over `xs` with axis labels
/// `x_labels` (left, right) and unit `y_unit`.
fn plot_xy(
    ui: &mut egui::Ui,
    empty_msg: &str,
    xs: &[f64],
    series: &[(String, Vec<f64>)],
    y_unit: &str,
    x_labels: (String, String),
) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, DARK.bg_canvas);
    let plot = rect.shrink2(vec2(76.0, 24.0));
    let grid = Stroke::new(1.0, DARK.grid);
    for k in 0..=10 {
        let x = plot.left() + plot.width() * k as f32 / 10.0;
        p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
    }
    for k in 0..=8 {
        let y = plot.top() + plot.height() * k as f32 / 8.0;
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
    }
    let finite = |it: &mut dyn Iterator<Item = f64>| {
        it.filter(|v| v.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            })
    };
    let (mut lo, mut hi) = finite(&mut series.iter().flat_map(|(_, v)| v.iter().copied()));
    let (x0, x1) = finite(&mut xs.iter().copied());
    if !(lo.is_finite() && hi.is_finite() && x0.is_finite() && x1.is_finite()) {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            empty_msg,
            FontId::proportional(15.0),
            DARK.ink,
        );
        return;
    }
    if hi - lo < 1e-12 {
        hi += 0.5;
        lo -= 0.5;
    }
    let span = (x1 - x0).max(f64::MIN_POSITIVE);
    let map = |x: f64, v: f64| {
        pos2(
            plot.left() + plot.width() * ((x - x0) / span) as f32,
            plot.bottom() - plot.height() * ((v - lo) / (hi - lo)) as f32,
        )
    };
    let stride = (xs.len() / (plot.width().max(1.0) as usize * 2)).max(1);
    for (i, (name, v)) in series.iter().enumerate() {
        let c = DARK
            .traces
            .get(i % DARK.traces.len())
            .copied()
            .unwrap_or(DARK.ink);
        let pts: Vec<Pos2> = xs
            .iter()
            .zip(v.iter())
            .step_by(stride)
            .filter(|(_, y)| y.is_finite())
            .map(|(x, y)| map(*x, *y))
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.8, c)));
        p.text(
            pos2(plot.right() - 4.0, plot.top() + 4.0 + 16.0 * i as f32),
            Align2::RIGHT_TOP,
            name.as_str(),
            FontId::monospace(12.0),
            c,
        );
    }
    let axis = FontId::monospace(11.0);
    p.text(
        pos2(plot.left() - 4.0, plot.top()),
        Align2::RIGHT_TOP,
        format!("{hi:.2} {y_unit}"),
        axis.clone(),
        DARK.ink,
    );
    p.text(
        pos2(plot.left() - 4.0, plot.bottom()),
        Align2::RIGHT_BOTTOM,
        format!("{lo:.2} {y_unit}"),
        axis.clone(),
        DARK.ink,
    );
    p.text(
        pos2(plot.left(), plot.bottom() + 4.0),
        Align2::LEFT_TOP,
        x_labels.0,
        axis.clone(),
        DARK.ink,
    );
    p.text(
        pos2(plot.right(), plot.bottom() + 4.0),
        Align2::RIGHT_TOP,
        x_labels.1,
        axis,
        DARK.ink,
    );
}

#[cfg(test)]
mod tests {
    use cc_i18n::{Catalog, Lang};

    /// Every `t("key")` / `tf("key", …)` literal used by the UI must exist in
    /// every catalog, and every engine command must have a translated summary.
    #[test]
    fn ui_keys_and_command_summaries_are_translated() {
        let src = concat!(include_str!("app.rs"), include_str!("lib.rs"));
        let mut keys = Vec::new();
        for marker in ["t(\"", "tf(\n            \"", "tf(\""] {
            let mut rest = src;
            while let Some(i) = rest.find(marker) {
                let after = &rest[i + marker.len()..];
                if let Some(end) = after.find('"') {
                    keys.push(after[..end].to_owned());
                }
                rest = after;
            }
        }
        keys.retain(|k| k.contains('.') && !k.contains('{'));
        assert!(keys.len() > 30, "found only {} keys", keys.len());
        for lang in Lang::ALL {
            let cat = Catalog::new(lang);
            for k in &keys {
                assert!(cat.has(k), "{}: missing UI key {k}", lang.code());
            }
            for c in cc_engine::Registry::builtin().list() {
                assert!(
                    cat.has(&format!("cmd.{}", c.id)),
                    "{}: missing cmd.{}",
                    lang.code(),
                    c.id
                );
            }
        }
    }
}
