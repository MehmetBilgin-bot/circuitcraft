use crate::icons::{self, Icon};
use crate::theme::{self, DARK};
use cc_engine::{Registry, Session};
use cc_mcp::{McpServer, ServerConfig};
use cc_pcb_geom::symbol::{self, SymShape};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Schematic,
    Scope,
    Pcb,
}

/// Result of the in-process MCP self-check performed at start-up.
struct McpStatus {
    ok: bool,
    detail: String,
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
                ok: true,
                detail: format!("MCP ready · protocol {p} · {count} tools"),
            },
            _ => Self {
                ok: false,
                detail: "MCP self-check failed".into(),
            },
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
}

impl CircuitCraftApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx, &DARK);
        let mut app = Self {
            registry: Registry::builtin(),
            session: Session::new(),
            tab: Tab::Schematic,
            tstop_ms: 5.0,
            mcp: McpStatus::probe(),
            console: String::new(),
            log: Vec::new(),
        };
        app.exec("document.load_example", json!({ "name": "rc_lowpass" }));
        app
    }

    /// Every UI action goes through the command registry.
    fn exec(&mut self, id: &str, params: Value) -> Option<Value> {
        match self.registry.call(&mut self.session, id, &params) {
            Ok(v) => {
                self.log.push(LogLine {
                    ok: true,
                    text: format!("ok   {id}"),
                });
                Some(v)
            }
            Err(e) => {
                self.log.push(LogLine {
                    ok: false,
                    text: format!("err  {id}: {e}"),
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
                text: format!("invalid JSON params: {e}"),
            }),
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui) {
        ui.heading("Project");
        ui.label(egui::RichText::new(&self.session.doc.title).strong());
        egui::CollapsingHeader::new(format!(
            "Components ({})",
            self.session.doc.schematic.components.len()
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
        egui::CollapsingHeader::new(format!("Nets ({})", nets.len()))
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
        egui::CollapsingHeader::new("Board").show(ui, |ui| {
            let layers: Vec<String> = self
                .session
                .doc
                .board
                .stackup
                .copper_layers()
                .map(|l| format!("{l:?}"))
                .collect();
            ui.label(format!("Copper: {}", layers.join(", ")));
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
                "Empty schematic",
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
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, DARK.bg_canvas);
        let plot = rect.shrink2(vec2(50.0, 24.0));
        for k in 0..=10 {
            let x = plot.left() + plot.width() * k as f32 / 10.0;
            p.line_segment(
                [pos2(x, plot.top()), pos2(x, plot.bottom())],
                Stroke::new(1.0, DARK.grid),
            );
        }
        for k in 0..=8 {
            let y = plot.top() + plot.height() * k as f32 / 8.0;
            p.line_segment(
                [pos2(plot.left(), y), pos2(plot.right(), y)],
                Stroke::new(1.0, DARK.grid),
            );
        }
        let Some(tran) = &self.session.last_tran else {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Run a transient analysis (play button) to see waveforms",
                FontId::proportional(15.0),
                DARK.ink,
            );
            return;
        };
        let series: Vec<(&String, &Vec<f64>)> = tran
            .signals
            .iter()
            .filter(|(k, _)| k.starts_with("v("))
            .collect();
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (_, v) in &series {
            for x in v.iter() {
                lo = lo.min(*x);
                hi = hi.max(*x);
            }
        }
        if !(lo.is_finite() && hi.is_finite()) {
            return;
        }
        if hi - lo < 1e-12 {
            hi += 0.5;
            lo -= 0.5;
        }
        let t_end = tran
            .time
            .last()
            .copied()
            .unwrap_or(1.0)
            .max(f64::MIN_POSITIVE);
        let map = |t: f64, v: f64| {
            pos2(
                plot.left() + plot.width() * (t / t_end) as f32,
                plot.bottom() - plot.height() * ((v - lo) / (hi - lo)) as f32,
            )
        };
        let stride = (tran.time.len() / (plot.width().max(1.0) as usize * 2)).max(1);
        for (i, (name, v)) in series.iter().enumerate() {
            let c = DARK
                .traces
                .get(i % DARK.traces.len())
                .copied()
                .unwrap_or(DARK.ink);
            let pts: Vec<Pos2> = tran
                .time
                .iter()
                .zip(v.iter())
                .step_by(stride)
                .map(|(t, y)| map(*t, *y))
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
            format!("{hi:.2} V"),
            axis.clone(),
            DARK.ink,
        );
        p.text(
            pos2(plot.left() - 4.0, plot.bottom()),
            Align2::RIGHT_BOTTOM,
            format!("{lo:.2} V"),
            axis.clone(),
            DARK.ink,
        );
        p.text(
            pos2(plot.right(), plot.bottom() + 4.0),
            Align2::RIGHT_TOP,
            format!("{:.3} ms", t_end * 1e3),
            axis,
            DARK.ink,
        );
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
            "PCB editor: not yet supported in this build (board model, DRC and Gerber core exist)",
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
                if icons::button(ui, Icon::Undo, "Undo (edit.undo)").clicked() {
                    self.exec("edit.undo", json!({}));
                }
                if icons::button(ui, Icon::Redo, "Redo (edit.redo)").clicked() {
                    self.exec("edit.redo", json!({}));
                }
                ui.separator();
                if icons::button(
                    ui,
                    Icon::Resistor,
                    "Add resistor 1k (schematic.add_component)",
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
                    "Add capacitor 100n (schematic.add_component)",
                )
                .clicked()
                {
                    self.exec(
                        "schematic.add_component",
                        json!({ "kind": "capacitor", "value": "100n" }),
                    );
                }
                if icons::button(ui, Icon::Ground, "Add ground (schematic.add_component)").clicked()
                {
                    self.exec("schematic.add_component", json!({ "kind": "ground" }));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let c = if self.mcp.ok { DARK.ok } else { DARK.error };
                    ui.label(egui::RichText::new(&self.mcp.detail).small());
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
                    ui.strong("Simulation");
                    if ui.button("Operating point").clicked()
                        && let Some(v) = self.exec("sim.run_op", json!({}))
                    {
                        self.log.push(LogLine {
                            ok: true,
                            text: v.to_string(),
                        });
                    }
                    ui.label("tstop (ms)");
                    ui.add(
                        egui::DragValue::new(&mut self.tstop_ms)
                            .range(0.001..=10_000.0)
                            .speed(0.1),
                    );
                    if icons::button(ui, Icon::Play, "Run transient (sim.run_tran)").clicked() {
                        let tstop = self.tstop_ms * 1e-3;
                        if self
                            .exec("sim.run_tran", json!({ "tstop": tstop, "max_points": 2 }))
                            .is_some()
                        {
                            self.tab = Tab::Scope;
                        }
                    }
                    ui.separator();
                    ui.label(format!("revision {}", self.session.revision));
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
                    ui.heading("AI Agent / MCP");
                });
                let color = if self.mcp.ok { DARK.ok } else { DARK.error };
                ui.colored_label(color, &self.mcp.detail);
                ui.label(egui::RichText::new(
                "External agents connect with:\ncircuitcraft-cli mcp --headless --allow-path DIR",
            ).monospace().small());
                ui.separator();
                ui.label("Command console (same commands as MCP):");
                ui.label(
                    egui::RichText::new("e.g. sim.run_tran {\"tstop\": 0.002}")
                        .small()
                        .color(Color32::GRAY),
                );
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.console)
                        .desired_width(f32::INFINITY)
                        .hint_text("command {json}"),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.run_console();
                    resp.request_focus();
                }
                ui.separator();
                ui.collapsing("Available commands", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for c in self.registry.list() {
                                ui.label(egui::RichText::new(c.id).monospace())
                                    .on_hover_text(c.summary);
                            }
                        });
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, icon, name) in [
                    (Tab::Schematic, Icon::Resistor, "Schematic"),
                    (Tab::Pcb, Icon::Board, "PCB"),
                    (Tab::Scope, Icon::Scope, "Oscilloscope"),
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
                Tab::Pcb => self.pcb(ui),
            }
        });
    }
}
