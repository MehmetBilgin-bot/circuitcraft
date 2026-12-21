use crate::editor::{self, View};
use crate::icons::{self, Icon};
use crate::theme::{self, DARK};
use cc_doc::{PinRef, SourceWave};
use cc_engine::{Registry, Session};
use cc_i18n::{Catalog, Lang};
use cc_math::units::format_si;
use cc_mcp::{McpServer, ServerConfig};
use cc_pcb_geom::symbol::{self, SymShape};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Schematic,
    Scope,
    Bode,
    Dc,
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

#[derive(Debug, Clone, PartialEq)]
enum Selection {
    Component(String),
    Wire(PinRef, PinRef),
}

#[derive(Debug, Clone, Default)]
enum Drag {
    #[default]
    None,
    /// Moving component `r`; `grab` is the pointer offset from its origin.
    Move { r: String, grab: (f32, f32) },
    /// Drawing a wire from pin `from`.
    Wire { from: PinRef },
}

/// Text being edited in the inspector, reset when the selection or the
/// document revision changes.
#[derive(Debug, Clone, Default)]
struct EditBuffer {
    for_ref: String,
    revision: u64,
    value: String,
}

/// Default waveform when the user switches a source to `kind`.
fn default_wave(kind: &str, dc: f64) -> SourceWave {
    match kind {
        "pulse" => SourceWave::Pulse {
            v1: 0.0,
            v2: dc,
            delay: 0.0,
            rise: 1e-6,
            fall: 1e-6,
            width: 5e-4,
            period: 1e-3,
        },
        "sine" => SourceWave::Sine {
            offset: 0.0,
            amplitude: dc,
            freq: 1000.0,
            delay: 0.0,
            damping: 0.0,
        },
        _ => SourceWave::Dc { value: dc },
    }
}

/// Named numeric fields of a waveform, for the inspector.
fn wave_fields(w: &mut SourceWave) -> Vec<(&'static str, &mut f64)> {
    match w {
        SourceWave::Dc { value } => vec![("value", value)],
        SourceWave::Pulse {
            v1,
            v2,
            delay,
            rise,
            fall,
            width,
            period,
        } => vec![
            ("v1", v1),
            ("v2", v2),
            ("delay", delay),
            ("rise", rise),
            ("fall", fall),
            ("width", width),
            ("period", period),
        ],
        SourceWave::Sine {
            offset,
            amplitude,
            freq,
            delay,
            damping,
        } => vec![
            ("offset", offset),
            ("amplitude", amplitude),
            ("freq", freq),
            ("delay", delay),
            ("damping", damping),
        ],
    }
}

/// One toggle per signal; hidden signals are not plotted.
fn signal_toggles(
    ui: &mut egui::Ui,
    names: &[String],
    hidden: &mut std::collections::BTreeSet<String>,
) {
    ui.horizontal_wrapped(|ui| {
        for (i, n) in names.iter().enumerate() {
            let shown = !hidden.contains(n);
            let c = DARK
                .traces
                .get(i % DARK.traces.len().max(1))
                .copied()
                .unwrap_or(DARK.ink);
            let text =
                egui::RichText::new(n)
                    .monospace()
                    .color(if shown { c } else { Color32::GRAY });
            if ui.selectable_label(shown, text).clicked() {
                if shown {
                    hidden.insert(n.clone());
                } else {
                    hidden.remove(n);
                }
            }
        }
    });
}

/// Paints the built-in symbol `kind`; `to` maps symbol-local grid units to
/// the screen and `scale` is pixels per grid unit.
fn paint_symbol(
    p: &egui::Painter,
    kind: &str,
    to: &dyn Fn(f32, f32) -> Pos2,
    scale: f32,
    stroke: Stroke,
) {
    let Some(sym) = symbol::builtin(kind) else {
        return;
    };
    for shape in &sym.shapes {
        match shape {
            SymShape::Polyline(pts) => {
                let pts: Vec<Pos2> = pts.iter().map(|q| to(q.x, q.y)).collect();
                p.add(egui::Shape::line(pts, stroke));
            }
            SymShape::Circle { center, radius } => {
                p.circle_stroke(to(center.x, center.y), radius * scale, stroke);
            }
        }
    }
    for pin in &sym.pins {
        p.circle_stroke(to(pin.at.x, pin.at.y), 2.5, Stroke::new(1.0, stroke.color));
    }
}

/// Symbol `kind` scaled to fit `rect` (library preview).
fn preview_symbol(p: &egui::Painter, rect: Rect, kind: &str) {
    let Some(sym) = symbol::builtin(kind) else {
        return;
    };
    let mut pts: Vec<(f32, f32)> = sym.pins.iter().map(|q| (q.at.x, q.at.y)).collect();
    for shape in &sym.shapes {
        match shape {
            SymShape::Polyline(v) => pts.extend(v.iter().map(|q| (q.x, q.y))),
            SymShape::Circle { center, radius } => {
                pts.push((center.x - radius, center.y - radius));
                pts.push((center.x + radius, center.y + radius));
            }
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0 > x1 {
        return;
    }
    p.rect_filled(rect, 4.0, DARK.bg_canvas);
    let scale = ((rect.width() - 16.0) / (x1 - x0).max(1.0))
        .min((rect.height() - 16.0) / (y1 - y0).max(1.0))
        .min(14.0);
    let c = rect.center();
    let (mx, my) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let to = |x: f32, y: f32| pos2(c.x + (x - mx) * scale, c.y + (y - my) * scale);
    paint_symbol(p, kind, &to, scale, Stroke::new(1.8, DARK.ink));
}

/// Where a component's label goes: right of a vertical symbol, below a
/// horizontal one.
fn label_at(view: View, (cx, cy): (f32, f32), rotation: u16, kind: cc_doc::ComponentKind) -> Pos2 {
    if kind == cc_doc::ComponentKind::OpAmp {
        // Below the triangle, clear of the inputs, the output and feedback parts above.
        let (dx, dy) = cc_doc::rotate_local((-0.5, 3.4), rotation);
        return view.to_screen(cx + dx, cy + dy);
    }
    if rotation.is_multiple_of(180) {
        view.to_screen(cx + 2.0, cy)
    } else {
        view.to_screen(cx - 1.5, cy + 2.0)
    }
}

/// Numeric field shown and typed in engineering notation (`4.7k`, `1n`).
fn si_drag(ui: &mut egui::Ui, v: &mut f64) -> egui::Response {
    let speed = (v.abs() * 0.005).max(1e-12);
    ui.add(
        egui::DragValue::new(v)
            .speed(speed)
            .custom_formatter(|n, _| format_si(n))
            .custom_parser(|t| cc_math::units::parse_si(t.trim()).ok()),
    )
}

fn cc_math_parse(v: &str) -> Option<f64> {
    cc_math::units::parse_si(v).ok()
}

struct LogLine {
    ok: bool,
    /// Beginner tip under an error (drawn in the warning colour).
    hint: bool,
    text: String,
}

pub struct CircuitCraftApp {
    registry: Registry,
    session: Session,
    tab: Tab,
    tstop_ms: f64,
    /// Transient starts from the parts' initial conditions (SPICE `uic`).
    uic: bool,
    mcp: McpStatus,
    console: String,
    log: Vec<LogLine>,
    tr: Catalog,
    selection: Option<Selection>,
    drag: Drag,
    /// View transform kept fixed while a drag is in progress.
    frozen_view: Option<View>,
    /// View chosen by zooming/panning; `None` means auto-fit.
    user_view: Option<View>,
    dc_open: bool,
    dc_form: DcForm,
    /// DC tab shows currents instead of voltages.
    dc_currents: bool,
    /// Scope tab shows currents instead of voltages.
    scope_currents: bool,
    /// Signals switched off in the plots.
    hidden: std::collections::BTreeSet<String>,
    edit: EditBuffer,
    /// Open/save window, when shown.
    file_dialog: Option<FileMode>,
    file_path: String,
    /// Browser upload waiting to be imported (web build only).
    upload: crate::web_file::Inbox,
    /// Part library search text and highlighted entry.
    lib_query: String,
    lib_selected: Option<&'static str>,
    /// Focus the library search box on the next frame (`P` key).
    lib_focus: bool,
    /// Scroll the highlighted library entry into view on the next frame.
    lib_reveal: bool,
    /// Placement tool: a library preset following the pointer.
    placing: Option<Placing>,
}

/// Active placement: preset id and the rotation the next part gets.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placing {
    part: &'static str,
    rotation: u16,
}

/// Settings of the DC sweep window.
#[derive(Debug, Clone, PartialEq)]
struct DcForm {
    source: String,
    start: f64,
    stop: f64,
    step: f64,
}

impl Default for DcForm {
    fn default() -> Self {
        Self {
            source: "V1".into(),
            start: 0.0,
            stop: 5.0,
            step: 0.1,
        }
    }
}

impl DcForm {
    /// Unit of the swept source (V or A), if it exists.
    fn source_unit(&self, doc: &cc_doc::Document) -> Option<&'static str> {
        match doc.schematic.components.get(&self.source)?.kind {
            cc_doc::ComponentKind::CurrentSource => Some("A"),
            _ => Some("V"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileMode {
    Open,
    Save,
}

const LANG_KEY: &str = "circuitcraft.lang";
/// Published browser version; shared links point here (see `pages.yml`).
const WEB_URL: &str = "https://mehmetbilgin-bot.github.io/circuitcraft/";

/// Base of shared links: the page the web build runs on, else [`WEB_URL`].
fn share_base() -> String {
    #[cfg(target_arch = "wasm32")]
    if let Some(loc) = web_sys::window().map(|w| w.location())
        && let (Ok(origin), Ok(path)) = (loc.origin(), loc.pathname())
    {
        return format!("{origin}{path}");
    }
    WEB_URL.to_owned()
}
const PATH_KEY: &str = "circuitcraft.file_path";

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

    /// Starts with `lang` unless `CIRCUITCRAFT_LANG` is set or the user
    /// picked a language in an earlier session (remembered by eframe).
    pub fn with_language(cc: &eframe::CreationContext<'_>, lang: Lang) -> Self {
        theme::apply(&cc.egui_ctx, &DARK);
        let forced = std::env::var("CIRCUITCRAFT_LANG")
            .ok()
            .and_then(|v| Lang::from_code(&v));
        let stored = |k: &str| cc.storage.and_then(|s| s.get_string(k));
        let lang = forced
            .or_else(|| stored(LANG_KEY).and_then(|v| Lang::from_code(&v)))
            .unwrap_or(lang);
        let file_path = stored(PATH_KEY).unwrap_or_else(|| "devre.json".to_owned());
        let mut app = Self {
            registry: Registry::builtin(),
            session: Session::new(),
            tab: Tab::Schematic,
            tstop_ms: 5.0,
            uic: false,
            mcp: McpStatus::probe(),
            console: String::new(),
            log: Vec::new(),
            tr: Catalog::new(lang),
            selection: None,
            drag: Drag::None,
            frozen_view: None,
            user_view: None,
            dc_open: false,
            dc_form: DcForm::default(),
            dc_currents: false,
            scope_currents: false,
            hidden: Default::default(),
            edit: EditBuffer::default(),
            file_dialog: None,
            file_path,
            upload: Default::default(),
            lib_query: String::new(),
            lib_selected: None,
            lib_focus: false,
            lib_reveal: false,
            placing: None,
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
                    hint: false,
                    ok: true,
                    text: self.tr.tf("log.ok", &[("command", id)]),
                });
                Some(v)
            }
            Err(e) => {
                self.log.push(LogLine {
                    hint: false,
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
                if let Some((kind, subject)) = e.hint() {
                    self.log.push(LogLine {
                        hint: true,
                        ok: false,
                        text: self
                            .tr
                            .tf(&format!("hint.{}", kind.id()), &[("subject", &subject)]),
                    });
                }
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
                    self.log.push(LogLine {
                        hint: false,
                        ok: true,
                        text: s,
                    });
                }
            }
            Err(e) => self.log.push(LogLine {
                hint: false,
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
            let mut pick = None;
            for c in self.session.doc.schematic.components.values() {
                let icon = match c.kind.as_str() {
                    "resistor" => Icon::Resistor,
                    "inductor" => Icon::Inductor,
                    "capacitor" => Icon::Capacitor,
                    "ground" => Icon::Ground,
                    "diode" => Icon::Diode,
                    "led" => Icon::Led,
                    "opamp" => Icon::OpAmp,
                    "vcvs" | "vccs" => Icon::Controlled,
                    _ => Icon::Source,
                };
                let selected =
                    matches!(&self.selection, Some(Selection::Component(r)) if *r == c.reference);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, icon, DARK.ink);
                    let text = format!("{}  {}", c.reference, c.value.as_deref().unwrap_or(""));
                    if ui.selectable_label(selected, text).clicked() {
                        pick = Some(c.reference.clone());
                    }
                });
            }
            if let Some(r) = pick {
                self.selection = Some(Selection::Component(r));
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

    fn schematic(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, DARK.bg_canvas);
        let mut view = self
            .user_view
            .or(self.frozen_view)
            .unwrap_or_else(|| View::fit(rect, &self.session.doc.schematic));
        // Zoom (wheel / pinch) around the pointer, pan with the right or
        // middle button. Any of these switches off auto-fit until "Fit".
        if let Some(at) = resp.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (scroll * 0.002).exp();
            if (factor - 1.0).abs() > 1e-4 {
                view = view.zoomed(at, factor);
                self.user_view = Some(view);
            }
        }
        if resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
        {
            view.origin += resp.drag_delta();
            self.user_view = Some(view);
        }
        // Grid dots on whole grid units (or every 5 when zoomed out).
        let step = if view.scale < 8.0 { 5.0 } else { 1.0 };
        let (x0, y0) = view.to_world(rect.min);
        let (x1, y1) = view.to_world(rect.max);
        let mut gx = (x0 / step).floor() * step;
        let mut dots = 0;
        while gx <= x1 && dots < 20_000 {
            let mut gy = (y0 / step).floor() * step;
            while gy <= y1 && dots < 20_000 {
                p.circle_filled(view.to_screen(gx, gy), 0.8, DARK.grid);
                gy += step;
                dots += 1;
            }
            gx += step;
        }
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());

        // --- interaction (all edits become engine commands) ---
        let typing = ui.ctx().egui_wants_keyboard_input();
        if resp.hovered() && !typing && ui.input(|i| i.key_pressed(egui::Key::P)) {
            self.lib_focus = true;
        }
        // Placement tool: click places (and stays armed), R rotates the
        // part on the cursor, right click or Esc puts it down.
        if let Some(mut placing) = self.placing {
            // Keep the view still while placing: auto-fit would otherwise
            // jump after every click and move the part under the cursor.
            if self.frozen_view.is_none() {
                self.frozen_view = Some(view);
            }
            if resp.clicked()
                && let Some(at) = resp.interact_pointer_pos()
            {
                self.place_at(placing, editor::snap(view.to_world(at)));
            }
            if resp.hovered() && !typing && ui.input(|i| i.key_pressed(egui::Key::R)) {
                placing.rotation = (placing.rotation + 90) % 360;
                self.placing = Some(placing);
            }
            if resp.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.placing = None;
                self.frozen_view = None;
            }
        }
        let placing = self.placing;
        // Hit-test where the button went down: egui reports the drag only
        // after the pointer has already moved past its threshold.
        if placing.is_none()
            && resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
        {
            let sch = &self.session.doc.schematic;
            if let Some(pin) = editor::hit_pin(sch, &view, at, 9.0) {
                self.drag = Drag::Wire { from: pin };
                self.frozen_view = Some(view);
            } else if let Some(r) = editor::hit_component(sch, &view, at) {
                if let Some(c) = sch.components.get(&r) {
                    let (wx, wy) = view.to_world(at);
                    self.drag = Drag::Move {
                        grab: (wx - c.position.0, wy - c.position.1),
                        r: r.clone(),
                    };
                    self.frozen_view = Some(view);
                }
                self.selection = Some(Selection::Component(r));
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = Drag::None;
            self.frozen_view = None;
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            let drag = std::mem::replace(&mut self.drag, Drag::None);
            self.frozen_view = None;
            match (drag, pointer) {
                (Drag::Move { r, grab }, Some(at)) => {
                    let (wx, wy) = view.to_world(at);
                    let (x, y) = editor::snap((wx - grab.0, wy - grab.1));
                    let moved = self
                        .session
                        .doc
                        .schematic
                        .components
                        .get(&r)
                        .is_some_and(|c| c.position != (x, y));
                    if moved {
                        self.exec(
                            "schematic.move_component",
                            json!({ "ref": r, "x": x, "y": y }),
                        );
                    }
                }
                (Drag::Wire { from }, Some(at)) => {
                    if let Some(to) = editor::hit_pin(&self.session.doc.schematic, &view, at, 9.0)
                        && to != from
                    {
                        self.exec(
                            "schematic.connect",
                            json!({ "a": from.to_string(), "b": to.to_string() }),
                        );
                    }
                }
                _ => {}
            }
        }
        if placing.is_none()
            && resp.clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            let sch = &self.session.doc.schematic;
            self.selection = editor::hit_component(sch, &view, at)
                .map(Selection::Component)
                .or_else(|| {
                    editor::hit_wire(sch, &view, at, 5.0).map(|(a, b)| Selection::Wire(a, b))
                });
        }
        if resp.hovered() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
            self.delete_selection();
        }
        if placing.is_none()
            && resp.hovered()
            && !typing
            && ui.input(|i| i.key_pressed(egui::Key::R))
        {
            self.rotate_selection();
        }

        // --- drawing ---
        let sch = &self.session.doc.schematic;
        if sch.components.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                self.tr.t("schematic.empty"),
                FontId::proportional(16.0),
                DARK.ink,
            );
        }
        let moving: Option<(&str, (f32, f32))> = match (&self.drag, pointer) {
            (Drag::Move { r, grab }, Some(at)) => {
                let (wx, wy) = view.to_world(at);
                Some((r.as_str(), editor::snap((wx - grab.0, wy - grab.1))))
            }
            _ => None,
        };
        let pos_of = |c: &cc_doc::Component| -> (f32, f32) {
            match moving {
                Some((r, at)) if r == c.reference => at,
                _ => c.position,
            }
        };
        let pin_at = |pin: &cc_doc::PinRef| -> Option<(f32, f32)> {
            let c = sch.components.get(&pin.component)?;
            let (wx, wy) = editor::pin_world(sch, pin)?;
            let (px, py) = pos_of(c);
            Some((wx - c.position.0 + px, wy - c.position.1 + py))
        };
        let pin_screen = |pin: &cc_doc::PinRef| -> Option<Pos2> {
            pin_at(pin).map(|(x, y)| view.to_screen(x, y))
        };
        for conn in &sch.connections {
            if let (Some(wa), Some(wb)) = (pin_at(&conn.a), pin_at(&conn.b)) {
                let (a, b) = (view.to_screen(wa.0, wa.1), view.to_screen(wb.0, wb.1));
                let selected = matches!(&self.selection,
                    Some(Selection::Wire(x, y)) if (*x == conn.a && *y == conn.b) || (*x == conn.b && *y == conn.a));
                let stroke = Stroke::new(
                    if selected { 3.5 } else { 2.0 },
                    if selected { DARK.accent } else { DARK.wire },
                );
                for (s0, s1) in editor::wire_screen(sch, &view, wa, wb) {
                    p.line_segment([s0, s1], stroke);
                }
                p.circle_filled(a, 2.5, DARK.wire);
                p.circle_filled(b, 2.5, DARK.wire);
                if let Some(n) = &conn.net {
                    // Label the longer segment of the routed wire, at its middle.
                    let [s0, s1] = editor::wire_screen(sch, &view, wa, wb);
                    let seg = if s0.0.distance(s0.1) >= s1.0.distance(s1.1) {
                        s0
                    } else {
                        s1
                    };
                    let mid = pos2((seg.0.x + seg.1.x) * 0.5, (seg.0.y + seg.1.y) * 0.5);
                    let vertical = (seg.0.x - seg.1.x).abs() < 0.5;
                    p.text(
                        if vertical {
                            mid + vec2(5.0, 0.0)
                        } else {
                            mid - vec2(0.0, 4.0)
                        },
                        if vertical {
                            Align2::LEFT_CENTER
                        } else {
                            Align2::CENTER_BOTTOM
                        },
                        n,
                        FontId::monospace(12.0),
                        DARK.wire,
                    );
                }
            }
        }
        for c in sch.components.values() {
            let Some(sym) = symbol::builtin(c.kind.as_str()) else {
                continue;
            };
            let (cx, cy) = pos_of(c);
            let rot = c.rotation;
            let selected =
                matches!(&self.selection, Some(Selection::Component(r)) if *r == c.reference);
            let ink = Stroke::new(
                if selected { 2.6 } else { 1.8 },
                if selected { DARK.accent } else { DARK.ink },
            );
            let to = |x: f32, y: f32| {
                let (rx, ry) = cc_doc::rotate_local((x, y), rot);
                view.to_screen(cx + rx, cy + ry)
            };
            // An LED that conducts in the last operating point glows,
            // brighter with more current (full at 20 mA).
            if c.kind == cc_doc::ComponentKind::Led
                && let Some(i) = self.session.last_op.as_ref().and_then(|op| {
                    op.branch_currents
                        .get(&c.reference.to_ascii_lowercase())
                        .copied()
                })
                && i > 0.5e-3
            {
                let k = (i / 20e-3).clamp(0.15, 1.0) as f32;
                let glow = Color32::from_rgba_unmultiplied(255, 60, 40, (90.0 * k) as u8);
                p.circle_filled(to(0.0, 0.0), 2.2 * view.scale, glow);
                p.circle_filled(
                    to(0.0, 0.0),
                    1.1 * view.scale,
                    Color32::from_rgba_unmultiplied(255, 90, 60, (160.0 * k) as u8),
                );
            }
            for shape in &sym.shapes {
                match shape {
                    SymShape::Polyline(pts) => {
                        let pts: Vec<Pos2> = pts.iter().map(|q| to(q.x, q.y)).collect();
                        p.add(egui::Shape::line(pts, ink));
                    }
                    SymShape::Circle { center, radius } => {
                        p.circle_stroke(to(center.x, center.y), radius * view.scale, ink);
                    }
                }
            }
            for pin in &sym.pins {
                p.circle_stroke(
                    to(pin.at.x, pin.at.y),
                    3.0,
                    Stroke::new(1.0, DARK.grid.gamma_multiply(3.0)),
                );
            }
            let label = format!("{} {}", c.reference, c.value.as_deref().unwrap_or(""));
            p.text(
                label_at(view, (cx, cy), rot, c.kind),
                Align2::LEFT_CENTER,
                label.trim(),
                FontId::monospace(12.0),
                if selected { DARK.accent } else { DARK.ink },
            );
        }
        // Operating-point voltages next to each net (cleared on any edit).
        if let Some(op) = &self.session.last_op {
            for net in sch.nets() {
                let (Some(v), Some(first)) = (op.node_voltages.get(&net.name), net.pins.first())
                else {
                    continue;
                };
                if let Some(at) = pin_screen(first) {
                    let text = format!("{} = {}", net.name, si_unit(*v, "V"));
                    let galley = p.layout_no_wrap(text, FontId::monospace(12.0), DARK.bg_canvas);
                    let r = Rect::from_min_size(at + vec2(6.0, 6.0), galley.size()).expand(3.0);
                    p.rect_filled(r, 3.0, DARK.warn);
                    p.galley(r.min + vec2(3.0, 3.0), galley, DARK.bg_canvas);
                }
            }
        }
        // Hovered pin and the wire being drawn.
        if let Some(at) = pointer {
            if let Some(pin) = editor::hit_pin(sch, &view, at, 9.0)
                && let Some(ps) = pin_screen(&pin)
            {
                p.circle_stroke(ps, 6.0, Stroke::new(2.0, DARK.accent));
                p.text(
                    ps + vec2(8.0, -8.0),
                    Align2::LEFT_BOTTOM,
                    pin.to_string(),
                    FontId::monospace(11.0),
                    DARK.accent,
                );
            }
            if let Drag::Wire { from } = &self.drag
                && let Some(a) = pin_screen(from)
            {
                for (s0, s1) in editor::wire_segments(a, at) {
                    p.line_segment([s0, s1], Stroke::new(2.0, DARK.accent));
                }
            }
        }
        let fit = Rect::from_min_size(rect.right_top() + vec2(-80.0, 8.0), vec2(72.0, 22.0));
        if ui
            .put(fit, egui::Button::new(self.t("view.fit")))
            .on_hover_text(self.t("view.fit_hint"))
            .clicked()
        {
            self.refit();
        }
        let p = ui.painter_at(rect);
        // Ghost of the part being placed, snapped like the real one.
        if let (Some(pl), Some(at)) = (placing, resp.hover_pos())
            && let Some(part) = crate::library::Part::find(pl.part)
        {
            let (gx, gy) = editor::snap(view.to_world(at));
            let to = |x: f32, y: f32| {
                let (rx, ry) = cc_doc::rotate_local((x, y), pl.rotation);
                view.to_screen(gx + rx, gy + ry)
            };
            paint_symbol(
                &p,
                part.kind,
                &to,
                view.scale,
                Stroke::new(1.5, DARK.accent.gamma_multiply(0.55)),
            );
        }
        let hint = match placing.and_then(|pl| crate::library::Part::find(pl.part)) {
            Some(part) => self.tr.tf(
                "lib.placing",
                &[("part", self.tr.t(&format!("part.{}", part.id)))],
            ),
            None => self.tr.t("schematic.hint").to_owned(),
        };
        p.text(
            rect.left_bottom() + vec2(8.0, -6.0),
            Align2::LEFT_BOTTOM,
            hint,
            FontId::proportional(12.0),
            if placing.is_some() {
                DARK.accent
            } else {
                Color32::GRAY
            },
        );
    }

    /// Path prompt for `document.open` / `document.save`.
    fn file_window(&mut self, ctx: &egui::Context) {
        let Some(mode) = self.file_dialog else {
            return;
        };
        let title = match mode {
            FileMode::Open => self.t("file.open"),
            FileMode::Save => self.t("file.save"),
        };
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new(title)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(self.t("file.path"));
                let resp =
                    ui.add(egui::TextEdit::singleline(&mut self.file_path).desired_width(360.0));
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = true;
                }
                ui.label(
                    egui::RichText::new(self.t("file.path_hint"))
                        .small()
                        .color(Color32::GRAY),
                );
                ui.horizontal(|ui| {
                    go |= ui.button(self.t("file.ok")).clicked();
                    cancel = ui.button(self.t("file.cancel")).clicked();
                });
            });
        // A shared link pasted into the Open box opens like a file.
        let link = self.file_path.trim();
        if go && mode == FileMode::Open && (link.contains("#doc=") || link.contains("#example=")) {
            let link = link.to_owned();
            if self.open_link(&link) {
                self.file_dialog = None;
                self.file_path = "devre.json".to_owned();
            }
            return;
        }
        if go {
            let path = self.file_path.trim().to_owned();
            let (id, done) = match mode {
                FileMode::Open => ("document.open", "file.opened"),
                FileMode::Save => ("document.save", "file.saved"),
            };
            if let Some(out) = self.exec(id, json!({ "path": path })) {
                if mode == FileMode::Open {
                    self.refit();
                    self.run_suggested(&out);
                }
                self.log.push(LogLine {
                    hint: false,
                    ok: true,
                    text: self.tr.tf(done, &[("path", &path)]),
                });
                if mode == FileMode::Open {
                    self.selection = None;
                }
                self.file_dialog = None;
            }
        }
        if cancel || !open {
            self.file_dialog = None;
        }
    }

    /// Opens a shared link (`#doc=…` / `#example=…`), e.g. the browser
    /// address at start-up. Returns whether a design was loaded.
    pub fn open_link(&mut self, link: &str) -> bool {
        let Some(out) = self.exec("document.open_link", json!({ "link": link })) else {
            return false;
        };
        self.selection = None;
        self.refit();
        self.run_suggested(&out);
        true
    }

    /// Copies a link that opens the current design in the browser version.
    fn copy_share_link(&mut self, ctx: &egui::Context) {
        let Some(out) = self.exec("document.share_link", json!({ "base_url": share_base() }))
        else {
            return;
        };
        let link = out.get("link").and_then(Value::as_str).unwrap_or_default();
        ctx.copy_text(link.to_owned());
        let kb = format!("{:.1}", link.len() as f64 / 1024.0);
        self.log.push(LogLine {
            hint: false,
            ok: true,
            text: self.tr.tf("file.share_copied", &[("kb", &kb)]),
        });
    }

    /// Imports a file picked in the browser, once it has been read.
    fn take_upload(&mut self) {
        let Some(up) = self.upload.take() else {
            return;
        };
        match up.text {
            Ok(text) => {
                let lower = up.name.to_ascii_lowercase();
                let spice = [".cir", ".sp", ".spi", ".spice", ".net", ".ckt"]
                    .iter()
                    .any(|e| lower.ends_with(e));
                let out = if spice {
                    self.exec("document.import_spice", json!({ "netlist": text }))
                } else {
                    self.exec("document.import", json!({ "json": text }))
                };
                if let Some(out) = out {
                    self.run_suggested(&out);
                    self.selection = None;
                    self.refit();
                    self.file_path = up.name.clone();
                    self.log.push(LogLine {
                        hint: false,
                        ok: true,
                        text: self.tr.tf("file.opened", &[("path", &up.name)]),
                    });
                }
            }
            Err(e) => self.log.push(LogLine {
                hint: false,
                ok: false,
                text: self.tr.tf("file.failed", &[("message", &e)]),
            }),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn browser_open(&mut self, ctx: &egui::Context) {
        if let Err(e) = crate::web_file::pick(&self.upload, ctx) {
            self.log.push(LogLine {
                hint: false,
                ok: false,
                text: self.tr.tf("file.failed", &[("message", &e)]),
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn browser_open(&mut self, _ctx: &egui::Context) {}

    /// Downloads the document as JSON (web build).
    fn browser_save(&mut self) {
        let Some(out) = self.exec("document.export", json!({})) else {
            return;
        };
        let name = crate::web_file::download_name(&self.file_path);
        let text = out.get("json").and_then(Value::as_str).unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        let result = crate::web_file::download(&name, text);
        #[cfg(not(target_arch = "wasm32"))]
        let result: Result<(), String> = {
            let _ = text;
            Ok(())
        };
        let line = match result {
            Ok(()) => LogLine {
                hint: false,
                ok: true,
                text: self.tr.tf("file.saved", &[("path", &name)]),
            },
            Err(e) => LogLine {
                hint: false,
                ok: false,
                text: self.tr.tf("file.failed", &[("message", &e)]),
            },
        };
        self.log.push(line);
    }

    fn rotate_selection(&mut self) {
        if let Some(Selection::Component(r)) = &self.selection {
            let r = r.clone();
            self.exec("schematic.rotate_component", json!({ "ref": r }));
        }
    }

    fn delete_selection(&mut self) {
        match self.selection.take() {
            Some(Selection::Component(r)) => {
                self.exec("schematic.remove_component", json!({ "ref": r }));
            }
            Some(Selection::Wire(a, b)) => {
                self.exec(
                    "schematic.disconnect",
                    json!({ "a": a.to_string(), "b": b.to_string() }),
                );
            }
            None => {}
        }
    }

    /// Places a new component next to the existing ones and selects it.
    /// Arms the placement tool with library preset `id`.
    fn start_placing(&mut self, id: &str) {
        let Some(part) = crate::library::Part::find(id) else {
            return;
        };
        self.placing = Some(Placing {
            part: part.id,
            rotation: 0,
        });
        self.lib_selected = Some(part.id);
        self.lib_reveal = true;
        self.selection = None;
        self.drag = Drag::None;
        self.tab = Tab::Schematic;
    }

    /// Returns the schematic view to auto-fit (Fit button, new document).
    fn refit(&mut self) {
        self.user_view = None;
        self.frozen_view = None;
    }

    /// Places the armed preset at grid position `at` (one undoable command).
    fn place_at(&mut self, placing: Placing, (x, y): (f32, f32)) {
        let Some(part) = crate::library::Part::find(placing.part) else {
            return;
        };
        let mut params = part.params();
        if let Some(o) = params.as_object_mut() {
            o.insert("x".into(), json!(x));
            o.insert("y".into(), json!(y));
            o.insert("rotation".into(), json!(placing.rotation));
        }
        if let Some(v) = self.exec("schematic.add_component", params)
            && let Some(r) = v.get("ref").and_then(Value::as_str)
        {
            self.selection = Some(Selection::Component(r.to_owned()));
        }
    }

    /// Part library: categories, search and a symbol preview.
    fn library(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(self.t("lib.title"))
            .default_open(true)
            .show(ui, |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.lib_query)
                        .hint_text(self.tr.t("lib.search"))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.lib_focus) {
                    search.request_focus();
                }
                let names: Vec<(&'static crate::library::Part, String)> = crate::library::PARTS
                    .iter()
                    .map(|p| (p, self.tr.t(&format!("part.{}", p.id)).to_owned()))
                    .filter(|(p, n)| p.matches(&self.lib_query, n))
                    .collect();
                // The highlighted entry: the user's pick while it matches the
                // search, otherwise the first match. Up/Down in the search
                // box move it, Enter picks it up for placement.
                let mut current = names
                    .iter()
                    .position(|(p, _)| self.lib_selected == Some(p.id))
                    .unwrap_or(0);
                if search.has_focus() && !names.is_empty() {
                    let (down, up) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::ArrowDown),
                            i.key_pressed(egui::Key::ArrowUp),
                        )
                    });
                    if down {
                        current = (current + 1).min(names.len() - 1);
                    }
                    if up {
                        current = current.saturating_sub(1);
                    }
                    if down || up {
                        self.lib_selected = names.get(current).map(|(p, _)| p.id);
                        self.lib_reveal = true;
                    }
                }
                let current = names.get(current).map(|(p, _)| p.id);
                if search.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && let Some(id) = current
                {
                    self.start_placing(id);
                }
                if names.is_empty() {
                    ui.label(egui::RichText::new(self.t("lib.no_match")).color(Color32::GRAY));
                }
                let mut place = None;
                let reveal = std::mem::take(&mut self.lib_reveal);
                egui::ScrollArea::vertical()
                    .id_salt("library")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for cat in crate::library::CATEGORIES {
                            let in_cat: Vec<_> =
                                names.iter().filter(|(p, _)| p.category == cat).collect();
                            if in_cat.is_empty() {
                                continue;
                            }
                            ui.label(
                                egui::RichText::new(self.tr.t(&format!("lib.cat.{cat}")))
                                    .small()
                                    .color(Color32::GRAY),
                            );
                            for (p, name) in in_cat {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(16.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    icons::paint(ui.painter(), r, p.icon, DARK.ink);
                                    let armed = self.placing.is_some_and(|x| x.part == p.id);
                                    let resp = ui.selectable_label(
                                        current == Some(p.id) || armed,
                                        name.as_str(),
                                    );
                                    if resp.clicked() {
                                        self.lib_selected = Some(p.id);
                                    }
                                    if reveal && current == Some(p.id) {
                                        resp.scroll_to_me(None);
                                    }
                                    if resp.double_clicked() {
                                        place = Some(p.id);
                                    }
                                });
                            }
                        }
                    });
                if let Some(id) = current
                    && let Some(part) = crate::library::Part::find(id)
                {
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 90.0),
                        egui::Sense::hover(),
                    );
                    preview_symbol(ui.painter(), r, part.kind);
                    if ui
                        .button(self.t("lib.place"))
                        .on_hover_text(self.t("lib.place_hint"))
                        .clicked()
                    {
                        place = Some(id);
                    }
                }
                if let Some(id) = place {
                    self.start_placing(id);
                }
            });
    }

    /// Property editor for the selected component or wire.
    fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading(self.t("inspector.title"));
        let sel = self.selection.clone();
        match sel {
            None => {
                ui.label(egui::RichText::new(self.t("inspector.none")).color(Color32::GRAY));
            }
            Some(Selection::Wire(a, b)) => {
                ui.label(self.tr.tf(
                    "inspector.wire",
                    &[("a", &a.to_string()), ("b", &b.to_string())],
                ));
                if ui.button(self.t("inspector.delete_wire")).clicked() {
                    self.delete_selection();
                }
            }
            Some(Selection::Component(r)) => {
                let Some(c) = self.session.doc.schematic.components.get(&r).cloned() else {
                    self.selection = None;
                    return;
                };
                if self.edit.for_ref != r || self.edit.revision != self.session.revision {
                    self.edit = EditBuffer {
                        for_ref: r.clone(),
                        revision: self.session.revision,
                        value: c.value.clone().unwrap_or_default(),
                    };
                }
                ui.label(
                    egui::RichText::new(format!(
                        "{}  ·  {}",
                        r,
                        self.t(&format!("kind.{}", c.kind.as_str()))
                    ))
                    .strong(),
                );
                egui::Grid::new("inspector").num_columns(2).show(ui, |ui| {
                    if c.kind.needs_value() || (c.kind.is_source() && c.source.is_none()) {
                        ui.label(self.t("field.value"));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.edit.value).desired_width(90.0),
                        );
                        if resp.lost_focus()
                            && self.edit.value != c.value.clone().unwrap_or_default()
                        {
                            let v = self.edit.value.clone();
                            self.exec("schematic.set_value", json!({ "ref": r, "value": v }));
                        }
                        ui.end_row();
                    }
                    if c.kind.is_source() {
                        let mut wave = c.source.clone();
                        let current = match &wave {
                            None | Some(SourceWave::Dc { .. }) => "dc",
                            Some(SourceWave::Pulse { .. }) => "pulse",
                            Some(SourceWave::Sine { .. }) => "sine",
                        };
                        let mut pick = current;
                        ui.label(self.t("inspector.wave"));
                        egui::ComboBox::from_id_salt("wave")
                            .selected_text(self.t(&format!("wave.{current}")))
                            .show_ui(ui, |ui| {
                                for w in ["dc", "pulse", "sine"] {
                                    ui.selectable_value(&mut pick, w, self.t(&format!("wave.{w}")));
                                }
                            });
                        ui.end_row();
                        if pick != current {
                            let dc = c.value.as_deref().and_then(cc_math_parse).unwrap_or(5.0);
                            wave = Some(default_wave(pick, dc));
                        }
                        let mut changed = pick != current;
                        if let Some(w) = wave.as_mut() {
                            for (name, v) in wave_fields(w) {
                                ui.label(self.t(&format!("field.{name}")));
                                let resp = si_drag(ui, v);
                                changed |=
                                    resp.drag_stopped() || (resp.changed() && !resp.dragged());
                                ui.end_row();
                            }
                        }
                        if changed && let Some(w) = wave {
                            match serde_json::to_value(&w) {
                                Ok(src) => {
                                    self.exec(
                                        "schematic.set_value",
                                        json!({ "ref": r, "source": src }),
                                    );
                                }
                                Err(e) => self.log.push(LogLine {
                                    hint: false,
                                    ok: false,
                                    text: e.to_string(),
                                }),
                            }
                        }
                    }
                    for name in c.kind.param_names() {
                        let current = c.params.get(*name).copied();
                        let mut v = current.unwrap_or(match *name {
                            "is" => 1e-14,
                            "n" => 1.0,
                            "gain" => cc_engine::OPAMP_GAIN,
                            _ => 0.0,
                        });
                        let label = match (c.kind, *name) {
                            // An inductor's initial condition is a current.
                            (cc_doc::ComponentKind::Inductor, "ic") => {
                                "field.ic_current".to_owned()
                            }
                            _ => format!("field.{name}"),
                        };
                        ui.label(self.t(&label));
                        let resp = si_drag(ui, &mut v);
                        if (resp.drag_stopped() || (resp.changed() && !resp.dragged()))
                            && Some(v) != current
                        {
                            self.exec(
                                "schematic.set_value",
                                json!({ "ref": r, "params": { *name: v } }),
                            );
                        }
                        ui.end_row();
                    }
                    ui.label(self.t("field.position"));
                    ui.label(format!("({}, {})", c.position.0 + 0.0, c.position.1 + 0.0));
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.button(self.t("tool.rotate")).clicked() {
                        self.rotate_selection();
                    }
                    if ui.button(self.t("inspector.delete")).clicked() {
                        self.delete_selection();
                    }
                });
            }
        }
    }

    fn scope(&mut self, ui: &mut egui::Ui) {
        match &self.session.last_tran {
            Some(tran) => {
                ui.horizontal(|ui| {
                    ui.label(self.tr.t("dc.show"));
                    ui.radio_value(&mut self.scope_currents, false, self.tr.t("dc.voltages"));
                    ui.radio_value(&mut self.scope_currents, true, self.tr.t("dc.currents"));
                });
                let prefix = if self.scope_currents { "i(" } else { "v(" };
                let names: Vec<String> = tran
                    .signals
                    .keys()
                    .filter(|k| k.starts_with(prefix))
                    .cloned()
                    .collect();
                signal_toggles(ui, &names, &mut self.hidden);
                let series: Vec<(String, Vec<f64>)> = tran
                    .signals
                    .iter()
                    .filter(|(k, _)| k.starts_with(prefix) && !self.hidden.contains(*k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let unit = if self.scope_currents { "A" } else { "V" };
                plot_xy(ui, "", &tran.time, &series, unit, &|t| si_unit(t, "s"));
            }
            None => plot_xy(ui, &self.t("plot.no_results"), &[], &[], "", &|_| {
                String::new()
            }),
        }
    }

    fn dc(&mut self, ui: &mut egui::Ui) {
        let Some(dc) = &self.session.last_dc else {
            plot_xy(ui, &self.t("plot.no_results"), &[], &[], "", &|_| {
                String::new()
            });
            return;
        };
        ui.horizontal(|ui| {
            ui.label(self.tr.t("dc.show"));
            ui.radio_value(&mut self.dc_currents, false, self.tr.t("dc.voltages"));
            ui.radio_value(&mut self.dc_currents, true, self.tr.t("dc.currents"));
        });
        let prefix = if self.dc_currents { "i(" } else { "v(" };
        let names: Vec<String> = dc
            .signals
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect();
        signal_toggles(ui, &names, &mut self.hidden);
        let series: Vec<(String, Vec<f64>)> = dc
            .signals
            .iter()
            .filter(|(k, _)| k.starts_with(prefix) && !self.hidden.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let x_unit = self
            .dc_form
            .source_unit(&self.session.doc)
            .unwrap_or_default();
        let source = self.dc_form.source.clone();
        plot_xy(
            ui,
            "",
            &dc.sweep,
            &series,
            if self.dc_currents { "A" } else { "V" },
            &|x| format!("{source} = {}", si_unit(x, x_unit)),
        );
    }

    /// Sweep settings for `sim.run_dc`.
    fn dc_window(&mut self, ctx: &egui::Context) {
        if !self.dc_open {
            return;
        }
        let sources: Vec<String> = self
            .session
            .doc
            .schematic
            .components
            .values()
            .filter(|c| c.kind.is_source())
            .map(|c| c.reference.clone())
            .collect();
        if !sources.contains(&self.dc_form.source)
            && let Some(first) = sources.first()
        {
            self.dc_form.source = first.clone();
        }
        let mut open = true;
        let mut run = false;
        egui::Window::new(self.t("dc.title"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                if sources.is_empty() {
                    ui.label(self.tr.t("dc.no_source"));
                    return;
                }
                egui::Grid::new("dc_form").num_columns(2).show(ui, |ui| {
                    ui.label(self.tr.t("dc.source"));
                    egui::ComboBox::from_id_salt("dc_source")
                        .selected_text(self.dc_form.source.clone())
                        .show_ui(ui, |ui| {
                            for s in &sources {
                                ui.selectable_value(&mut self.dc_form.source, s.clone(), s);
                            }
                        });
                    ui.end_row();
                    for (key, v) in [
                        ("dc.start", &mut self.dc_form.start),
                        ("dc.stop", &mut self.dc_form.stop),
                        ("dc.step", &mut self.dc_form.step),
                    ] {
                        ui.label(self.tr.t(key));
                        si_drag(ui, v);
                        ui.end_row();
                    }
                });
                run = ui.button(self.tr.t("dc.run")).clicked();
            });
        if run {
            let f = self.dc_form.clone();
            if self
                .exec(
                    "sim.run_dc",
                    json!({ "source": f.source, "start": f.start, "stop": f.stop, "step": f.step }),
                )
                .is_some()
            {
                self.tab = Tab::Dc;
                self.dc_open = false;
            }
        }
        if !open {
            self.dc_open = false;
        }
    }

    /// Loads a teaching example and runs its suggested analysis.
    fn open_example(&mut self, name: &str) {
        self.selection = None;
        self.refit();
        self.hidden.clear();
        let Some(out) = self.exec("document.load_example", json!({ "name": name })) else {
            return;
        };
        self.run_suggested(&out);
    }

    /// Runs an example's `suggested_analysis` (if `out` has one) and shows it.
    fn run_suggested(&mut self, out: &Value) {
        self.hidden.clear();
        let cmd = out
            .pointer("/suggested_analysis/command")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let params = out
            .pointer("/suggested_analysis/params")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let Some(cmd) = cmd else { return };
        match cmd.as_str() {
            "sim.run_tran" => {
                if let Some(t) = params.get("tstop").and_then(Value::as_f64) {
                    self.tstop_ms = t * 1e3;
                }
                self.uic = params.get("uic").and_then(Value::as_bool).unwrap_or(false);
                if self.exec(&cmd, params).is_some() {
                    self.tab = Tab::Scope;
                }
            }
            "sim.run_dc" => {
                let num = |k: &str| params.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                self.dc_form = DcForm {
                    source: params
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or("V1")
                        .to_owned(),
                    start: num("start"),
                    stop: num("stop"),
                    step: num("step"),
                };
                if self.exec(&cmd, params).is_some() {
                    // Show the device currents; the source current (SPICE
                    // sign convention, negative) starts hidden.
                    self.dc_currents = true;
                    let src = format!("i({})", self.dc_form.source.to_ascii_lowercase());
                    self.hidden.insert(src);
                    self.tab = Tab::Dc;
                }
            }
            _ => {
                if self.exec(&cmd, params).is_some() {
                    self.tab = Tab::Schematic;
                }
            }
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
                            k.clone(),
                            (0..xs.len())
                                .filter_map(|i| c.get(i))
                                .map(|z| z.db().max(-400.0))
                                .collect(),
                        )
                    })
                    .collect();
                plot_xy(ui, "", &xs, &series, "dB", &|x| {
                    si_unit(10f64.powf(x), "Hz")
                });
            }
            None => plot_xy(ui, &self.t("plot.no_results"), &[], &[], "", &|_| {
                String::new()
            }),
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
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(LANG_KEY, self.tr.lang().code().to_owned());
        storage.set_string(PATH_KEY, self.file_path.clone());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.take_upload();
        self.file_window(ui.ctx());
        self.dc_window(ui.ctx());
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
                if ui
                    .button(self.t("file.new"))
                    .on_hover_text("document.new")
                    .clicked()
                {
                    self.selection = None;
                    self.exec("document.new", json!({}));
                }
                let web = cfg!(target_arch = "wasm32");
                if ui
                    .button(self.t("file.open"))
                    .on_hover_text(if web {
                        "document.import"
                    } else {
                        "document.open"
                    })
                    .clicked()
                {
                    if web {
                        self.browser_open(ui.ctx());
                    } else {
                        self.file_dialog = Some(FileMode::Open);
                    }
                }
                if ui
                    .button(self.t("file.save"))
                    .on_hover_text(if web {
                        "document.export"
                    } else {
                        "document.save"
                    })
                    .clicked()
                {
                    if web {
                        self.browser_save();
                    } else {
                        self.file_dialog = Some(FileMode::Save);
                    }
                }
                if ui
                    .button(self.t("file.share"))
                    .on_hover_text(self.t("file.share_hint"))
                    .clicked()
                {
                    self.copy_share_link(ui.ctx());
                }
                let mut picked = None;
                ui.menu_button(self.t("examples.menu"), |ui| {
                    for name in cc_engine::examples::NAMES {
                        if ui.button(self.t(&format!("example.{name}"))).clicked() {
                            picked = Some(name);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(self.t("examples.hint"));
                if let Some(name) = picked {
                    self.open_example(name);
                }
                ui.separator();
                // Quick-place strip: the most used presets of the library.
                for id in [
                    "resistor",
                    "capacitor",
                    "inductor",
                    "diode",
                    "led",
                    "opamp",
                    "vsource_dc",
                    "ground",
                ] {
                    let Some(part) = crate::library::Part::find(id) else {
                        continue;
                    };
                    let tip = format!(
                        "{} — {}",
                        self.t(&format!("part.{id}")),
                        self.t("lib.place_hint")
                    );
                    if icons::button(ui, part.icon, &tip).clicked() {
                        self.start_placing(id);
                    }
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
                        && self.exec("sim.run_op", json!({})).is_some()
                        && let Some(op) = &self.session.last_op
                    {
                        let mut lines: Vec<String> = op
                            .node_voltages
                            .iter()
                            .map(|(n, v)| format!("v({n}) = {}", si_unit(*v, "V")))
                            .collect();
                        lines.extend(
                            op.branch_currents
                                .iter()
                                .map(|(n, i)| format!("i({n}) = {}", si_unit(*i, "A"))),
                        );
                        self.log.push(LogLine {
                            hint: false,
                            ok: true,
                            text: lines.join("   "),
                        });
                        self.tab = Tab::Schematic;
                    }
                    ui.label(self.t("sim.tstop"));
                    ui.add(
                        egui::DragValue::new(&mut self.tstop_ms)
                            .range(0.001..=10_000.0)
                            .speed(0.1),
                    );
                    let (uic_label, uic_hint) = (self.t("sim.uic"), self.t("sim.uic_hint"));
                    ui.checkbox(&mut self.uic, uic_label)
                        .on_hover_text(uic_hint);
                    if icons::button(
                        ui,
                        Icon::Play,
                        &format!("{} (sim.run_tran)", self.t("sim.run_tran")),
                    )
                    .clicked()
                    {
                        let tstop = self.tstop_ms * 1e-3;
                        let params = json!({ "tstop": tstop, "max_points": 2, "uic": self.uic });
                        if self.exec("sim.run_tran", params).is_some() {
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
                    if ui
                        .button(self.t("dc.button"))
                        .on_hover_text("sim.run_dc")
                        .clicked()
                    {
                        self.dc_open = true;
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
                            let c = match (l.ok, l.hint) {
                                (_, true) => DARK.warn,
                                (true, false) => DARK.ink,
                                (false, false) => DARK.error,
                            };
                            ui.label(egui::RichText::new(&l.text).monospace().color(c));
                        }
                    });
            });

        egui::Panel::left("tree")
            .resizable(true)
            .default_size(220.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.library(ui);
                    ui.separator();
                    self.tree(ui);
                    ui.separator();
                    self.inspector(ui);
                });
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
                    (Tab::Dc, Icon::Scope, self.t("tab.dc")),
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
                Tab::Dc => self.dc(ui),
                Tab::Pcb => self.pcb(ui),
            }
        });
    }
}

/// Draws an auto-scaled line plot of `series` over `xs` with axis labels
/// `x_labels` (left, right) and unit `y_unit`.
/// `v` in engineering notation with a space before prefix and unit:
/// `si_unit(0.00316, "V")` → `"3.16 mV"`.
fn si_unit(v: f64, unit: &str) -> String {
    let s = format_si(v);
    let split = s
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphabetic())
        .last()
        .map_or(s.len(), |(i, _)| i);
    let (num, prefix) = s.split_at(split);
    format!("{num} {prefix}{unit}")
}

/// Index of the sample in `xs` (sorted ascending) closest to `x`.
fn nearest_index(xs: &[f64], x: f64) -> Option<usize> {
    if xs.is_empty() || !x.is_finite() {
        return None;
    }
    let i = xs.partition_point(|v| *v < x);
    let candidates = [i.checked_sub(1), Some(i)];
    candidates
        .into_iter()
        .flatten()
        .filter_map(|k| xs.get(k).map(|v| (k, (v - x).abs())))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// Draws an auto-scaled line plot of `series` over `xs`. `x_fmt` formats an
/// x value for the axis ends and the hover cursor, which reads every series
/// at the nearest sample.
fn plot_xy(
    ui: &mut egui::Ui,
    empty_msg: &str,
    xs: &[f64],
    series: &[(String, Vec<f64>)],
    y_unit: &str,
    x_fmt: &dyn Fn(f64) -> String,
) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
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
    let color = |i: usize| {
        DARK.traces
            .get(i % DARK.traces.len().max(1))
            .copied()
            .unwrap_or(DARK.ink)
    };
    let stride = (xs.len() / (plot.width().max(1.0) as usize * 2)).max(1);
    for (i, (name, v)) in series.iter().enumerate() {
        let pts: Vec<Pos2> = xs
            .iter()
            .zip(v.iter())
            .step_by(stride)
            .filter(|(_, y)| y.is_finite())
            .map(|(x, y)| map(*x, *y))
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.8, color(i))));
        p.text(
            pos2(plot.right() - 4.0, plot.top() + 4.0 + 16.0 * i as f32),
            Align2::RIGHT_TOP,
            name.as_str(),
            FontId::monospace(12.0),
            color(i),
        );
    }
    let axis = FontId::monospace(11.0);
    p.text(
        pos2(plot.left() - 4.0, plot.top()),
        Align2::RIGHT_TOP,
        si_unit(hi, y_unit),
        axis.clone(),
        DARK.ink,
    );
    p.text(
        pos2(plot.left() - 4.0, plot.bottom()),
        Align2::RIGHT_BOTTOM,
        si_unit(lo, y_unit),
        axis.clone(),
        DARK.ink,
    );
    p.text(
        pos2(plot.left(), plot.bottom() + 4.0),
        Align2::LEFT_TOP,
        x_fmt(x0),
        axis.clone(),
        DARK.ink,
    );
    p.text(
        pos2(plot.right(), plot.bottom() + 4.0),
        Align2::RIGHT_TOP,
        x_fmt(x1),
        axis,
        DARK.ink,
    );
    // Hover cursor: vertical line, a dot on every trace and a value box.
    if let Some(at) = resp.hover_pos().filter(|at| plot.contains(*at)) {
        let x = x0 + span * f64::from((at.x - plot.left()) / plot.width().max(1.0));
        if let Some(i) = nearest_index(xs, x)
            && let Some(xi) = xs.get(i).copied()
        {
            let cx = map(xi, lo).x;
            p.line_segment(
                [pos2(cx, plot.top()), pos2(cx, plot.bottom())],
                Stroke::new(1.0, DARK.warn),
            );
            let mut lines = vec![(x_fmt(xi), DARK.warn)];
            for (k, (name, v)) in series.iter().enumerate() {
                if let Some(y) = v.get(i).copied().filter(|y| y.is_finite()) {
                    p.circle_filled(map(xi, y), 3.5, color(k));
                    lines.push((format!("{name} = {}", si_unit(y, y_unit)), color(k)));
                }
            }
            let font = FontId::monospace(12.0);
            let w = lines
                .iter()
                .map(|(t, _)| t.chars().count() as f32 * 7.5)
                .fold(0.0, f32::max)
                + 12.0;
            let h = lines.len() as f32 * 16.0 + 8.0;
            let left = if cx + 12.0 + w < plot.right() {
                cx + 12.0
            } else {
                cx - 12.0 - w
            };
            let r = Rect::from_min_size(pos2(left, plot.top() + 8.0), vec2(w, h));
            p.rect_filled(r, 4.0, DARK.bg_panel);
            for (k, (t, c)) in lines.into_iter().enumerate() {
                p.text(
                    r.min + vec2(6.0, 4.0 + 16.0 * k as f32),
                    Align2::LEFT_TOP,
                    t,
                    font.clone(),
                    c,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{default_wave, nearest_index, si_unit, wave_fields};

    #[test]
    fn readouts_are_formatted_and_sampled_correctly() {
        assert_eq!(si_unit(5.0, "V"), "5 V");
        assert_eq!(si_unit(0.00316, "V"), "3.16 mV");
        assert_eq!(si_unit(-1e-11, "A"), "-10 pA");
        assert_eq!(si_unit(1590.0, "Hz"), "1.59 kHz");
        assert_eq!(si_unit(0.0, "V"), "0 V");
        let xs = [0.0, 1.0, 2.0, 4.0];
        assert_eq!(nearest_index(&xs, -3.0), Some(0));
        assert_eq!(nearest_index(&xs, 1.4), Some(1));
        assert_eq!(nearest_index(&xs, 3.1), Some(3));
        assert_eq!(nearest_index(&xs, 99.0), Some(3));
        assert_eq!(nearest_index(&[], 1.0), None);
        assert_eq!(nearest_index(&xs, f64::NAN), None);
    }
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
                // `t(` must be a call of our own helper, not the tail of
                // e.g. `hover_text(`.
                let own = rest[..i]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                let after = &rest[i + marker.len()..];
                if own && let Some(end) = after.find('"') {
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
            // Keys built at run time.
            let mut dynamic: Vec<String> = Vec::new();
            for k in cc_doc::ComponentKind::ALL {
                dynamic.push(format!("kind.{}", k.as_str()));
                dynamic.extend(k.param_names().iter().map(|p| format!("field.{p}")));
            }
            dynamic.push("field.ic_current".to_owned());
            dynamic.extend(
                cc_engine::examples::NAMES
                    .iter()
                    .map(|n| format!("example.{n}")),
            );
            for w in ["dc", "pulse", "sine"] {
                dynamic.push(format!("wave.{w}"));
                let mut wave = default_wave(w, 1.0);
                dynamic.extend(
                    wave_fields(&mut wave)
                        .into_iter()
                        .map(|(f, _)| format!("field.{f}")),
                );
            }
            dynamic.extend(
                cc_engine::Diagnosis::ALL
                    .iter()
                    .map(|d| format!("hint.{}", d.id())),
            );
            dynamic.extend(
                crate::library::PARTS
                    .iter()
                    .map(|p| format!("part.{}", p.id)),
            );
            dynamic.extend(
                crate::library::CATEGORIES
                    .iter()
                    .map(|c| format!("lib.cat.{c}")),
            );
            for k in &dynamic {
                assert!(cat.has(k), "{}: missing run-time key {k}", lang.code());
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
