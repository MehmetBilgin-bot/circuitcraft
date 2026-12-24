use crate::editor::{self, View};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette, ThemeKind};
use cc_doc::{PinRef, SourceWave};
use cc_engine::{Registry, Session};
use cc_i18n::{Catalog, Lang};
use cc_math::units::format_si;
use cc_mcp::{McpServer, ServerConfig};
use cc_pcb_geom::symbol::{self, SymShape, Symbol};
use egui::{Align2, Color32, FontId, Margin, Pos2, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

mod buses;
#[cfg(test)]
mod explain_tests;
mod fourier;
#[cfg(test)]
mod headless;
mod ipc2581;
mod mcu;
mod mcu_boards;
mod measure;
mod netlist;
mod own;
mod pcb;
mod running;
mod sheets;
mod stats;

use running::Then;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Schematic,
    Scope,
    Bode,
    Dc,
    Noise,
    Fourier,
    Measure,
    MonteCarlo,
    Pcb,
    Mcu,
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
    /// Several components (selection box, Shift+click, Ctrl+A).
    Many(std::collections::BTreeSet<String>),
}

impl Selection {
    /// The selection made of `refs`: nothing, one part or several.
    fn of(refs: impl IntoIterator<Item = String>) -> Option<Self> {
        let set: std::collections::BTreeSet<String> = refs.into_iter().collect();
        if set.len() > 1 {
            Some(Self::Many(set))
        } else {
            set.into_iter().next().map(Self::Component)
        }
    }

    /// The selected components.
    fn parts(&self) -> Vec<String> {
        match self {
            Self::Component(r) => vec![r.clone()],
            Self::Many(set) => set.iter().cloned().collect(),
            Self::Wire(..) => Vec::new(),
        }
    }

    fn has_part(&self, r: &str) -> bool {
        match self {
            Self::Component(x) => x == r,
            Self::Many(set) => set.contains(r),
            Self::Wire(..) => false,
        }
    }
}

/// The wire between `a` and `b` (either way round).
fn find_wire<'s>(
    sch: &'s cc_doc::Schematic,
    a: &PinRef,
    b: &PinRef,
) -> Option<&'s cc_doc::Connection> {
    sch.connections
        .iter()
        .find(|k| (k.a == *a && k.b == *b) || (k.a == *b && k.b == *a))
}

fn corners_json(corners: &[(f32, f32)]) -> Value {
    Value::Array(corners.iter().map(|&(x, y)| json!([x, y])).collect())
}

/// Grid position of the top-left part of a clip from `schematic.copy`.
fn clip_origin(clip: &Value) -> Option<(f32, f32)> {
    let mut lo: Option<(f32, f32)> = None;
    for c in clip.get("components")?.as_array()? {
        let p = c.get("position")?.as_array()?;
        let (x, y) = (p.first()?.as_f64()? as f32, p.get(1)?.as_f64()? as f32);
        lo = Some(lo.map_or((x, y), |(lx, ly)| (lx.min(x), ly.min(y))));
    }
    lo
}

/// A wire being drawn by clicks: from a pin through bend points.
#[derive(Debug, Clone)]
struct Routing {
    from: PinRef,
    corners: Vec<(f32, f32)>,
}

#[derive(Debug, Clone, Default)]
enum Drag {
    #[default]
    None,
    /// Moving component `r`; `grab` is the pointer offset from its origin.
    Move { r: String, grab: (f32, f32) },
    /// Moving the selected components together; `anchor` is the world
    /// point where the drag started.
    MoveMany {
        refs: Vec<String>,
        anchor: (f32, f32),
    },
    /// Drawing a wire from pin `from`.
    Wire { from: PinRef },
    /// A selection box from screen point `from`; `add` keeps the parts
    /// already selected.
    Box { from: Pos2, add: bool },
    /// Moving bend point `index` of the wire `a`–`b` (stored that way
    /// round), whose bend points are `corners`.
    Corner {
        a: PinRef,
        b: PinRef,
        index: usize,
        corners: Vec<(f32, f32)>,
    },
    /// Moving point `index` of bus `bus`, drawn through `points`.
    BusPoint {
        bus: String,
        index: usize,
        points: Vec<(f32, f32)>,
    },
}

/// Text being edited in the inspector, reset when the selection or the
/// document revision changes.
#[derive(Debug, Clone, Default)]
struct EditBuffer {
    for_ref: String,
    revision: u64,
    value: String,
    /// Text of each subcircuit-block parameter field (empty = default).
    params: std::collections::BTreeMap<String, String>,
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

/// One toggle per signal, in the colour of its curve; hidden signals are
/// not plotted and take no colour.
fn signal_toggles(
    ui: &mut egui::Ui,
    pal: &Palette,
    names: &[String],
    buses: &[buses::SignalGroup],
    hidden: &mut std::collections::BTreeSet<String>,
) {
    ui.horizontal_wrapped(|ui| {
        // A bus shows or hides its lines together.
        for g in buses {
            let shown = g.signals.iter().any(|n| !hidden.contains(n));
            let text = egui::RichText::new(&g.bus)
                .monospace()
                .strong()
                .color(if shown { pal.text } else { pal.text_dim });
            if ui
                .selectable_label(shown, text)
                .on_hover_text(g.signals.join(", "))
                .clicked()
            {
                for n in &g.signals {
                    if shown {
                        hidden.insert(n.clone());
                    } else {
                        hidden.remove(n);
                    }
                }
            }
        }
        let mut drawn = 0;
        for n in names {
            let shown = !hidden.contains(n);
            let text = egui::RichText::new(n).monospace().color(if shown {
                pal.trace(drawn)
            } else {
                pal.text_dim
            });
            drawn += usize::from(shown);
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

/// Paints the outline of `sym` (no pins); `to` maps symbol-local grid
/// units to the screen, `scale` is pixels per grid unit and `rotation` the
/// part's, so pin names keep growing into the box. Text is written in
/// `text_colour`.
fn paint_shapes(
    p: &egui::Painter,
    sym: &Symbol,
    to: &dyn Fn(f32, f32) -> Pos2,
    scale: f32,
    stroke: Stroke,
    text_colour: Color32,
    rotation: u16,
) {
    for shape in &sym.shapes {
        match shape {
            SymShape::Polyline(pts) => {
                let pts: Vec<Pos2> = pts.iter().map(|q| to(q.x, q.y)).collect();
                p.add(egui::Shape::line(pts, stroke));
            }
            SymShape::Circle { center, radius } => {
                p.circle_stroke(to(center.x, center.y), radius * scale, stroke);
            }
            SymShape::Fill(pts) => {
                let pts: Vec<Pos2> = pts.iter().map(|q| to(q.x, q.y)).collect();
                p.add(egui::Shape::convex_polygon(pts, stroke.color, stroke));
            }
            SymShape::Text { at, text, align } => {
                use cc_engine::layout::{HAlign, VAlign};
                let anchor = match cc_engine::layout::symbol_text_anchor(*align, rotation) {
                    (HAlign::Left, _) => Align2::LEFT_CENTER,
                    (HAlign::Right, _) => Align2::RIGHT_CENTER,
                    (HAlign::Center, VAlign::Top) => Align2::CENTER_TOP,
                    (HAlign::Center, VAlign::Bottom) => Align2::CENTER_BOTTOM,
                    (HAlign::Center, VAlign::Center) => Align2::CENTER_CENTER,
                };
                p.text(
                    to(at.x, at.y),
                    anchor,
                    text,
                    FontId::monospace(label_px(scale) * 0.9),
                    text_colour,
                );
            }
        }
    }
}

/// Paints `sym` with its pins (placement ghost, library preview).
fn paint_symbol(
    p: &egui::Painter,
    sym: &Symbol,
    to: &dyn Fn(f32, f32) -> Pos2,
    scale: f32,
    stroke: Stroke,
    rotation: u16,
) {
    paint_shapes(p, sym, to, scale, stroke, stroke.color, rotation);
    for pin in &sym.pins {
        p.circle_stroke(to(pin.at.x, pin.at.y), 2.5, Stroke::new(1.0, stroke.color));
    }
}

/// `NET1`, `NET2` …: the first name no net or label of `sch` uses.
fn free_label_name(sch: &cc_doc::Schematic) -> String {
    let mut used: std::collections::BTreeSet<String> = sch
        .nets()
        .into_iter()
        .map(|n| n.name.to_ascii_lowercase())
        .collect();
    used.extend(
        sch.components
            .values()
            .filter(|c| c.kind.names_net())
            .filter_map(|c| c.value.as_deref().map(str::to_ascii_lowercase)),
    );
    (1..)
        .map(|k| format!("NET{k}"))
        .find(|n| !used.contains(&n.to_ascii_lowercase()))
        .unwrap_or_else(|| "NET".to_owned())
}

/// Symbol of a library preset scaled to fit `rect` (library preview).
fn preview_symbol(p: &egui::Painter, pal: &Palette, rect: Rect, part: &crate::library::Part) {
    let Some(sym) = part.symbol() else {
        return;
    };
    let mut pts: Vec<(f32, f32)> = sym.pins.iter().map(|q| (q.at.x, q.at.y)).collect();
    for shape in &sym.shapes {
        match shape {
            SymShape::Polyline(v) | SymShape::Fill(v) => pts.extend(v.iter().map(|q| (q.x, q.y))),
            SymShape::Circle { center, radius } => {
                pts.push((center.x - radius, center.y - radius));
                pts.push((center.x + radius, center.y + radius));
            }
            SymShape::Text { .. } => {}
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
    p.rect_filled(rect, theme::RADIUS, pal.paper);
    p.rect_stroke(
        rect,
        theme::RADIUS,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let scale = ((rect.width() - 16.0) / (x1 - x0).max(1.0))
        .min((rect.height() - 16.0) / (y1 - y0).max(1.0))
        .min(14.0);
    let c = rect.center();
    let (mx, my) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let to = |x: f32, y: f32| pos2(c.x + (x - mx) * scale, c.y + (y - my) * scale);
    paint_symbol(p, &sym, &to, scale, Stroke::new(1.6, pal.ink), 0);
}

/// Whether signal `name` belongs in the currents view (`currents`) or the
/// voltages view: branch currents `i(…)` and device terminal currents
/// (`id(m1)`, `ic(q1)`, `ib(q1)`, `ie(q1)`) against node voltages `v(…)`.
fn shows_signal(name: &str, currents: bool) -> bool {
    if currents {
        ["i(", "id(", "ic(", "ib(", "ie("]
            .iter()
            .any(|p| name.starts_with(p))
    } else {
        name.starts_with("v(")
    }
}

/// Live simulation speeds: simulated seconds per real second.
const LIVE_SPEEDS: [f64; 4] = [1.0, 0.1, 0.01, 0.001];
/// Samples of the live run kept for the scope.
const LIVE_TRACE_POINTS: usize = 4000;
/// Most a motor's drawn rotor turns in one frame (radians), so a fast
/// motor does not seem to stand still or turn backwards.
const MAX_ROTOR_STEP: f32 = 0.6;

/// What a part shows in the live run, drawn over its symbol: an
/// energised relay's coil filled, a melted fuse crossed out, a motor's
/// rotor mark turning.
fn paint_live_state(
    p: &egui::Painter,
    pal: &Palette,
    live: &LiveView,
    (r, kind): (&str, cc_doc::ComponentKind),
    to: &dyn Fn(f32, f32) -> Pos2,
    scale: f32,
    width: f32,
) {
    match kind {
        cc_doc::ComponentKind::Relay if live.flag(r, "energised") => {
            let coil = vec![to(-3.8, -1.2), to(-2.2, -1.2), to(-2.2, 1.2), to(-3.8, 1.2)];
            p.add(egui::Shape::convex_polygon(
                coil,
                pal.energised.gamma_multiply(0.35),
                Stroke::NONE,
            ));
        }
        cc_doc::ComponentKind::Fuse if live.flag(r, "blown") => {
            let cross = Stroke::new(width + 0.8, pal.error);
            p.line_segment([to(-1.0, -1.0), to(1.0, 1.0)], cross);
            p.line_segment([to(-1.0, 1.0), to(1.0, -1.0)], cross);
        }
        cc_doc::ComponentKind::DcMotor => {
            let a = live.angles.get(r).copied().unwrap_or(0.0);
            p.circle_filled(
                to(1.1 * a.cos(), 1.1 * a.sin()),
                (0.2 * scale).max(2.0),
                pal.energised,
            );
        }
        kind if kind.takes_program() => {
            // The board's own LED (PWM dims it).
            let k = live.number(r, "level").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
            if k > 0.02
                && let Some(led) = symbol::board_led(kind.as_str())
            {
                let at = to(led.x, led.y);
                let c = pal.led_glow.gamma_multiply(k.max(0.2));
                let radius = symbol::BOARD_LED_RADIUS * scale;
                p.circle_filled(at, 2.0 * radius, c.gamma_multiply(0.4));
                p.circle_filled(at, radius, c);
            }
        }
        _ => {}
    }
}

/// A live speed as a time ratio: `1:1` real time, `1:100` slowed down.
fn speed_label(speed: f64) -> String {
    format!("1:{}", (1.0 / speed).round())
}

/// The running live simulation as the UI shows it.
#[derive(Debug)]
struct LiveView {
    /// Simulated time (s).
    time: f64,
    /// What each part shows (`sim.live_advance` indicators), by reference.
    shows: std::collections::BTreeMap<String, Value>,
    /// Drawn angle of each motor's rotor (radians).
    angles: std::collections::BTreeMap<String, f32>,
    /// Push button held down by the pointer.
    held: Option<String>,
    /// The press began on a part that toggles: no drag or selection.
    grabbed: bool,
    /// Recent samples, shown in the scope.
    trace: cc_engine::TranResult,
    /// Net voltages at the current time, by lower-case net name.
    voltages: std::collections::BTreeMap<String, f64>,
    /// Wall-clock time of the last step (egui's input time, seconds).
    wall: Option<f64>,
    /// Solver steps the next segment may take, so that a frame stays short.
    budget: u32,
    /// How much of the asked time the last segments covered, 0..=1.
    pace: f64,
}

/// Weight of the newest segment in [`LiveView::pace`].
const PACE_WEIGHT: f64 = 0.1;

impl Default for LiveView {
    fn default() -> Self {
        Self {
            time: 0.0,
            shows: Default::default(),
            angles: Default::default(),
            held: None,
            grabbed: false,
            trace: cc_engine::TranResult {
                time: Vec::new(),
                signals: Default::default(),
            },
            voltages: Default::default(),
            wall: None,
            budget: running::FIRST_BUDGET,
            pace: 1.0,
        }
    }
}

impl LiveView {
    /// Takes in a `sim.live_start` / `sim.live_advance` answer covering
    /// `dt` simulated seconds.
    fn absorb(&mut self, out: &Value, dt: f64) {
        self.time = field(out, "time").as_f64().unwrap_or(self.time);
        for ind in field(out, "indicators").as_array().into_iter().flatten() {
            let Some(r) = field(ind, "ref").as_str() else {
                continue;
            };
            if let Some(rpm) = field(ind, "rpm").as_f64() {
                let turn = (rpm / 60.0 * std::f64::consts::TAU * dt) as f32;
                let angle = self.angles.entry(r.to_owned()).or_insert(0.0);
                *angle = (*angle + turn.clamp(-MAX_ROTOR_STEP, MAX_ROTOR_STEP))
                    .rem_euclid(std::f32::consts::TAU);
            }
            self.shows.insert(r.to_owned(), ind.clone());
        }
        if let Some(values) = field(out, "values").as_object() {
            self.voltages = values
                .iter()
                .filter_map(|(k, v)| {
                    let net = k.strip_prefix("v(")?.strip_suffix(')')?;
                    Some((net.to_owned(), v.as_f64()?))
                })
                .collect();
        }
        let trace = field(out, "trace");
        let times: Vec<f64> = field(trace, "time")
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        // The first sample repeats the end of the previous segment.
        let skip = usize::from(!self.trace.time.is_empty());
        let new = times.len().saturating_sub(skip);
        if new == 0 {
            return;
        }
        let before = self.trace.time.len();
        self.trace.time.extend(times.iter().skip(skip));
        if let Some(signals) = field(trace, "signals").as_object() {
            for (name, ys) in signals {
                let ys: Vec<f64> = ys
                    .as_array()
                    .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect())
                    .unwrap_or_default();
                let series = self
                    .trace
                    .signals
                    .entry(name.clone())
                    .or_insert_with(|| vec![f64::NAN; before]);
                series.extend(ys.iter().skip(skip));
                series.resize(before + new, f64::NAN);
            }
        }
        for series in self.trace.signals.values_mut() {
            series.resize(before + new, f64::NAN);
        }
        let extra = self.trace.time.len().saturating_sub(LIVE_TRACE_POINTS);
        if extra > 0 {
            self.trace.time.drain(..extra);
            for series in self.trace.signals.values_mut() {
                series.drain(..extra.min(series.len()));
            }
        }
    }

    /// What part `r` shows, as a number.
    fn number(&self, r: &str, key: &str) -> Option<f64> {
        self.shows.get(r).and_then(|v| field(v, key).as_f64())
    }

    /// What part `r` shows, as a flag.
    fn flag(&self, r: &str, key: &str) -> bool {
        self.shows.get(r).is_some_and(|v| field(v, key) == true)
    }
}

/// Model parameters the inspector always shows for parts with long
/// parameter lists (transistors); the rest sit behind a checkbox. `None`:
/// show every parameter.
fn essential_params(
    kind: cc_doc::ComponentKind,
    with_model: bool,
) -> Option<&'static [&'static str]> {
    match kind {
        cc_doc::ComponentKind::Npn | cc_doc::ComponentKind::Pnp => {
            Some(&["is", "bf", "vaf", "ikf", "br", "rb", "cje", "cjc", "tf"])
        }
        cc_doc::ComponentKind::OpAmpReal => {
            Some(&["gbw", "sr", "gain", "vos", "ib", "voh", "vol", "isc", "en"])
        }
        k if k.is_mosfet() && with_model => Some(&["w", "l", "nf", "m"]),
        k if k.is_mosfet() => Some(&["level", "vto", "kp", "lambda", "gamma", "tox", "w", "l"]),
        _ => None,
    }
}

/// The command that stores the model text `text`.
fn model_command(text: &str) -> &'static str {
    let block = text.lines().any(|l| {
        let word = l.split_whitespace().next().unwrap_or_default();
        word.eq_ignore_ascii_case(".subckt")
    });
    if block {
        "schematic.define_subcircuit"
    } else {
        "schematic.define_mosfet_model"
    }
}

/// The first model a definition command newly stored, and the library part
/// that places it.
fn new_model(v: &Value) -> Option<(&'static str, String)> {
    let new = |m: &Value| {
        let name = m.get("name").and_then(Value::as_str)?;
        let replaced = m.get("replaced").and_then(Value::as_bool).unwrap_or(false);
        (!replaced).then(|| name.to_owned())
    };
    let Some(models) = v.get("models").and_then(Value::as_array) else {
        return new(v).map(|n| ("subcircuit", n));
    };
    models.iter().find_map(|m| {
        let p_channel = m.get("channel").and_then(Value::as_str) == Some("pmos");
        Some((if p_channel { "pmos4" } else { "nmos4" }, new(m)?))
    })
}

/// Where a component's label goes: right of a vertical symbol, below a
/// horizontal one.
fn label_at(view: View, (cx, cy): (f32, f32), rotation: u16, kind: cc_doc::ComponentKind) -> Pos2 {
    let (dx, dy) = cc_engine::layout::label_offset(kind, rotation);
    view.to_screen(cx + dx, cy + dy)
}

/// Size of part and net labels: about 0.8 grid units (2 mm), kept readable.
fn label_px(scale: f32) -> f32 {
    (0.8 * scale).clamp(5.0, 18.0)
}

/// Captions and values for the title block.
struct SheetLabels {
    title: String,
    size: String,
    sheet: String,
    parts: String,
    software: String,
    doc_title: String,
    /// `1 / 3`: this sheet and how many there are.
    page: String,
    part_count: usize,
}

/// Paper, grid, drawing frame with reference zones and the title block.
fn paint_sheet(
    p: &egui::Painter,
    pal: &Palette,
    view: &View,
    sheet: &editor::Sheet,
    clip: Rect,
    labels: &SheetLabels,
) {
    let to = |q: Pos2| view.to_screen(q.x, q.y);
    let paper = Rect::from_min_max(to(sheet.rect.min), to(sheet.rect.max));
    p.rect_filled(
        paper.translate(vec2(3.0, 3.0)),
        0.0,
        Color32::from_black_alpha(if pal.dark { 90 } else { 40 }),
    );
    p.rect_filled(paper, 0.0, pal.paper);
    // Grid dots on whole grid units (every 5 when zoomed out), on the
    // visible part of the paper only.
    let visible = paper.intersect(clip);
    if visible.is_positive() {
        let step = if view.scale < 8.0 { 5.0 } else { 1.0 };
        let (x0, y0) = view.to_world(visible.min);
        let (x1, y1) = view.to_world(visible.max);
        let mut gx = (x0 / step).ceil() * step;
        let mut dots = 0;
        while gx <= x1 && dots < 20_000 {
            let mut gy = (y0 / step).ceil() * step;
            while gy <= y1 && dots < 20_000 {
                p.circle_filled(view.to_screen(gx, gy), 0.9, pal.grid);
                gy += step;
                dots += 1;
            }
            gx += step;
        }
    }
    let frame = sheet.frame();
    let thin = Stroke::new(1.0, pal.frame);
    let thick = Stroke::new((0.2 * view.scale).clamp(1.0, 2.5), pal.frame);
    p.rect_stroke(paper, 0.0, thin, egui::StrokeKind::Inside);
    p.rect_stroke(
        Rect::from_min_max(to(frame.min), to(frame.max)),
        0.0,
        thick,
        egui::StrokeKind::Middle,
    );
    // Text sized in grid units; skipped when too small to read.
    let text = |at: Pos2, align: Align2, s: &str, units: f32, c: Color32| {
        let px = units * view.scale;
        if px >= 6.0 {
            p.text(to(at), align, s, FontId::proportional(px.min(120.0)), c);
        }
    };
    // Reference zones: numbers along the top and bottom margins, letters
    // along the sides (ISO 5457 style).
    let (cols, rows) = sheet.zones();
    let (zw, zh) = (frame.width() / cols as f32, frame.height() / rows as f32);
    let m = editor::FRAME_INSET * 0.5;
    for i in 0..cols {
        let x = frame.min.x + zw * i as f32;
        if i > 0 {
            for (y0, y1) in [
                (sheet.rect.min.y, frame.min.y),
                (frame.max.y, sheet.rect.max.y),
            ] {
                p.line_segment([to(pos2(x, y0)), to(pos2(x, y1))], thin);
            }
        }
        let n = (i + 1).to_string();
        for y in [frame.min.y - m, frame.max.y + m] {
            text(
                pos2(x + zw * 0.5, y),
                Align2::CENTER_CENTER,
                &n,
                1.4,
                pal.frame,
            );
        }
    }
    for j in 0..rows {
        let y = frame.min.y + zh * j as f32;
        if j > 0 {
            for (x0, x1) in [
                (sheet.rect.min.x, frame.min.x),
                (frame.max.x, sheet.rect.max.x),
            ] {
                p.line_segment([to(pos2(x0, y)), to(pos2(x1, y))], thin);
            }
        }
        let Some(letter) = editor::zone_letter(j) else {
            continue;
        };
        let l = letter.to_string();
        for x in [frame.min.x - m, frame.max.x + m] {
            text(
                pos2(x, y + zh * 0.5),
                Align2::CENTER_CENTER,
                &l,
                1.4,
                pal.frame,
            );
        }
    }
    // Title block: document title on top, four fields below.
    let tb = sheet.title_block();
    p.rect_filled(Rect::from_min_max(to(tb.min), to(tb.max)), 0.0, pal.paper);
    p.rect_stroke(
        Rect::from_min_max(to(tb.min), to(tb.max)),
        0.0,
        thick,
        egui::StrokeKind::Middle,
    );
    let split = tb.min.y + tb.height() * 0.58;
    p.line_segment([to(pos2(tb.min.x, split)), to(pos2(tb.max.x, split))], thin);
    let pad = 0.6;
    text(
        pos2(tb.min.x + pad, tb.min.y + pad),
        Align2::LEFT_TOP,
        &labels.title,
        1.0,
        pal.value,
    );
    text(
        pos2(tb.min.x + pad, split - pad),
        Align2::LEFT_BOTTOM,
        &labels.doc_title,
        2.4,
        pal.ink,
    );
    let fields = [
        (labels.size.as_str(), sheet.size.name().to_owned()),
        (labels.sheet.as_str(), labels.page.clone()),
        (labels.parts.as_str(), labels.part_count.to_string()),
        (labels.software.as_str(), "CircuitCraft".to_owned()),
    ];
    let fw = tb.width() / fields.len() as f32;
    for (k, (caption, value)) in fields.iter().enumerate() {
        let x = tb.min.x + fw * k as f32;
        if k > 0 {
            p.line_segment([to(pos2(x, split)), to(pos2(x, tb.max.y))], thin);
        }
        text(
            pos2(x + pad, split + pad),
            Align2::LEFT_TOP,
            caption,
            1.0,
            pal.value,
        );
        text(
            pos2(x + pad, tb.max.y - pad),
            Align2::LEFT_BOTTOM,
            value,
            1.6,
            pal.ink,
        );
    }
}

/// `v[key]` without indexing (null when missing).
fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&Value::Null)
}

/// Sets `v[key]` when `v` is an object.
fn set_field(v: &mut Value, key: &str, value: Value) {
    if let Some(map) = v.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}

/// Numeric field shown and typed in engineering notation (`4.7k`, `1n`).
fn si_drag(ui: &mut egui::Ui, v: &mut f64) -> egui::Response {
    si_drag_or(ui, v, None)
}

/// The same, showing the text `unset` instead of 0.
fn si_drag_or(ui: &mut egui::Ui, v: &mut f64, unset: Option<&str>) -> egui::Response {
    let speed = (v.abs() * 0.005).max(1e-12);
    ui.add(
        egui::DragValue::new(v)
            .speed(speed)
            .custom_formatter(|n, _| match unset {
                Some(text) if n == 0.0 => text.to_owned(),
                _ => format_si(n),
            })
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
    registry: std::sync::Arc<Registry>,
    session: Session,
    /// The simulation under way beside the window.
    running: Option<running::Running>,
    tab: Tab,
    /// Transient stop time (s), entered with SI prefixes (`150n`, `5m`).
    tstop_s: f64,
    /// Circuit temperature (°C) passed to every analysis.
    temp_c: f64,
    /// Transient starts from the parts' initial conditions (SPICE `uic`).
    uic: bool,
    mcp: McpStatus,
    console: String,
    log: Vec<LogLine>,
    tr: Catalog,
    /// Selected on the shown sheet, by the names used there.
    selection: Option<Selection>,
    /// The sheet the schematic tab shows.
    sheets: sheets::SheetState,
    /// Inspector shows every transistor model parameter, not only the
    /// common ones.
    all_params: bool,
    drag: Drag,
    /// A wire being drawn by clicks.
    routing: Option<Routing>,
    /// A bus being drawn by clicks.
    bus_tool: Option<buses::BusTool>,
    /// The last clip from `schematic.copy` (also put on the system
    /// clipboard as text).
    clipboard: Option<Value>,
    /// Board editor state.
    pcb: pcb::PcbState,
    mcu: mcu::McuState,
    /// View transform kept fixed while a drag is in progress.
    frozen_view: Option<View>,
    /// View chosen by zooming/panning; `None` means auto-fit.
    user_view: Option<View>,
    dc_open: bool,
    dc_form: DcForm,
    step_open: bool,
    step_form: StepForm,
    noise_form: stats::NoiseForm,
    fourier_form: fourier::FourierForm,
    measure: measure::MeasureState,
    /// Unit of the swept measurements the DC tab shows.
    dc_unit: String,
    mc_form: stats::McForm,
    subckt_form: SubcktForm,
    /// DC tab shows currents instead of voltages.
    dc_currents: bool,
    /// Scope tab shows currents instead of voltages.
    scope_currents: bool,
    /// Signals switched off in the plots.
    hidden: std::collections::BTreeSet<String>,
    /// Inner part signals already hidden once (see `hide_part_internals`).
    seen_inner: std::collections::BTreeSet<String>,
    /// Serial text and warnings of the microcontroller boards on the
    /// schematic.
    board_reports: mcu_boards::BoardReports,
    /// The live simulation, while it runs.
    live: Option<LiveView>,
    /// Simulated seconds per real second in live simulation (1 = real
    /// time, 0.01 = a hundred times slower).
    live_speed: f64,
    edit: EditBuffer,
    /// Open/save window, when shown.
    file_dialog: Option<FileMode>,
    file_path: String,
    /// Where the open design was last opened from or saved to (Save
    /// writes there without asking); `None` for a new design, an example,
    /// a link or an upload.
    doc_path: Option<String>,
    /// Path typed into the export prompt (PDF, CSV).
    export_path: String,
    /// The prompt whose path box already got the keyboard focus.
    prompt_focused: Option<FileMode>,
    /// Bill of materials window, when open.
    bom: Option<BomWindow>,
    netlist: Option<netlist::NetlistWindow>,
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
    theme: ThemeKind,
    /// Pointer position over the schematic (grid units), for the status bar.
    cursor_world: Option<(f32, f32)>,
    /// Schematic zoom relative to 10 px per grid unit, for the status bar.
    zoom: f32,
    /// Fit the whole sheet on the next schematic frame (View menu).
    fit_sheet: bool,
    about_open: bool,
    /// Status bar hint and whether it reports an active tool.
    status_hint: (String, bool),
}

/// Active placement: preset id (or a stored subcircuit definition) and
/// the rotation the next part gets.
#[derive(Debug, Clone, PartialEq)]
struct Placing {
    part: &'static str,
    /// Stored model the part is placed with: the definition of a
    /// subcircuit block or the model of a MOSFET.
    model: Option<String>,
    rotation: u16,
}

/// The subcircuit model window: SPICE text in, a stored definition out.
#[derive(Debug, Clone, Default, PartialEq)]
struct SubcktForm {
    open: bool,
    text: String,
    /// Which `.subckt` or MOSFET model to store when the text has several
    /// (may be empty).
    name: String,
    error: Option<String>,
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
    fn is_temperature(&self) -> bool {
        self.source == cc_engine::TEMP_SWEEP
    }

    /// Unit of the swept source (V or A) or of the temperature (°C).
    fn source_unit(&self, doc: &cc_doc::Document) -> Option<&'static str> {
        if self.is_temperature() {
            return Some("°C");
        }
        // A parameter sweep's operating points plot against a part value.
        if let Some((part, field)) = wave_target(&doc.schematic, &self.source) {
            let kind = doc.schematic.component_at(part)?.kind;
            return Some(if field == "freq" {
                "Hz"
            } else {
                source_kind_unit(kind)
            });
        }
        match doc.schematic.component_at(&self.source)?.kind {
            kind if kind.is_source() => Some(source_kind_unit(kind)),
            other => Some(step_unit(other)),
        }
    }
}

/// What a parameter sweep (`sim.step`) runs once per value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepAnalysis {
    Tran,
    Ac,
    Op,
    Dc,
    /// Total harmonic distortion against the value.
    Fourier,
    /// A result of the measurement script against the value.
    Measure,
}

/// Settings of the parameter-sweep window.
#[derive(Debug, Clone)]
struct StepForm {
    /// Part reference, a field of a source's waveform (`V1.amplitude`) or
    /// [`cc_engine::TEMP_SWEEP`].
    target: String,
    values: String,
    analysis: StepAnalysis,
    signal: String,
    /// Why the last run was refused (a value that does not read).
    problem: Option<String>,
}

impl Default for StepForm {
    fn default() -> Self {
        Self {
            target: "C1".into(),
            values: "100n 1u 10u".into(),
            analysis: StepAnalysis::Tran,
            signal: "v(out)".into(),
            problem: None,
        }
    }
}

/// Every field [`stepped_fields`] can give, to tell `V1.amplitude` from a
/// part on a sheet (`SH1.V1`) in the parameter sweep's list.
const STEPPED_FIELDS: [&str; 6] = ["amplitude", "freq", "offset", "v1", "v2", "value"];

/// Fields of a source's waveform the parameter sweep offers.
fn stepped_fields(wave: &cc_doc::SourceWave) -> &'static [&'static str] {
    match wave {
        cc_doc::SourceWave::Sine { .. } => &["amplitude", "freq", "offset"],
        cc_doc::SourceWave::Pulse { .. } => &["v1", "v2"],
        cc_doc::SourceWave::Dc { .. } => &["value"],
    }
}

/// `V1.amplitude` as the source and the field of its waveform.
fn wave_target<'a>(sch: &cc_doc::Schematic, target: &'a str) -> Option<(&'a str, &'a str)> {
    let (part, field) = target.rsplit_once('.')?;
    let source = sch.component_at(part)?;
    let fields = stepped_fields(source.source.as_ref()?);
    fields.contains(&field).then_some((part, field))
}

fn source_kind_unit(kind: cc_doc::ComponentKind) -> &'static str {
    match kind {
        cc_doc::ComponentKind::CurrentSource => "A",
        _ => "V",
    }
}

/// Unit of a stepped part's value.
fn step_unit(kind: cc_doc::ComponentKind) -> &'static str {
    match kind {
        cc_doc::ComponentKind::Resistor => "Ω",
        cc_doc::ComponentKind::Capacitor => "F",
        cc_doc::ComponentKind::Inductor => "H",
        cc_doc::ComponentKind::Vccs => "S",
        _ => "",
    }
}

/// Values typed as `100n 1u, 10u`: the numbers, or the first word that
/// is not one.
fn step_values(text: &str) -> Result<Vec<f64>, String> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|w| !w.is_empty())
        .map(|w| cc_math::units::parse_si(w).map_err(|_| w.to_owned()))
        .collect()
}

/// `rc.zip` → `rc-gerber.zip`: the fabrication package's file name.
fn gerber_name(zip: String) -> String {
    match zip.strip_suffix(".zip") {
        Some(stem) if !stem.ends_with("-gerber") => format!("{stem}-gerber.zip"),
        _ => zip,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileMode {
    Open,
    Save,
    /// Path prompt for File → Export PDF… (desktop; the web downloads).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ExportPdf,
    /// Path prompt for the parts list's Save as CSV… (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    SaveCsv,
    /// Path prompt for the SPICE netlist's Save as… (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    SaveNetlist,
    /// Path prompt for File → Fabrication files (Gerber)… (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ExportFab,
    /// Path prompt for File → Board file (IPC-2581)… (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ExportIpc,
    /// Path prompt for the microcontroller's Open HEX… (desktop).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    OpenHex,
}

/// The bill of materials window: rows from `design.bom`, refreshed when
/// the design or the sources switch changes.
struct BomWindow {
    sources: bool,
    revision: u64,
    data: Value,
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
const THEME_KEY: &str = "circuitcraft.theme";
/// Getting-started guide (Turkish) in the public repository.
const GUIDE_URL: &str =
    "https://github.com/MehmetBilgin-bot/circuitcraft/blob/main/docs/tr/BASLANGIC.md";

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
        let forced = std::env::var("CIRCUITCRAFT_LANG")
            .ok()
            .and_then(|v| Lang::from_code(&v));
        let stored = |k: &str| cc.storage.and_then(|s| s.get_string(k));
        let lang = forced
            .or_else(|| stored(LANG_KEY).and_then(|v| Lang::from_code(&v)))
            .unwrap_or(lang);
        let file_path = stored(PATH_KEY).unwrap_or_else(|| "devre.json".to_owned());
        let theme = stored(THEME_KEY)
            .and_then(|v| ThemeKind::from_code(&v))
            .unwrap_or(ThemeKind::Light);
        theme::apply(&cc.egui_ctx, theme.palette());
        let mut app = Self {
            registry: std::sync::Arc::new(Registry::builtin()),
            session: Session::new(),
            running: None,
            tab: Tab::Schematic,
            tstop_s: 5e-3,
            temp_c: cc_engine::DEFAULT_TEMP_C,
            uic: false,
            mcp: McpStatus::probe(),
            console: String::new(),
            log: Vec::new(),
            tr: Catalog::new(lang),
            selection: None,
            sheets: Default::default(),
            all_params: false,
            drag: Drag::None,
            routing: None,
            bus_tool: None,
            clipboard: None,
            mcu: mcu::McuState::new(),
            pcb: pcb::PcbState {
                grid: pcb::DEFAULT_GRID,
                ..Default::default()
            },
            frozen_view: None,
            user_view: None,
            dc_open: false,
            dc_form: DcForm::default(),
            step_open: false,
            step_form: StepForm::default(),
            noise_form: stats::NoiseForm::default(),
            fourier_form: fourier::FourierForm::default(),
            measure: measure::MeasureState::default(),
            dc_unit: String::new(),
            mc_form: stats::McForm::default(),
            subckt_form: SubcktForm::default(),
            dc_currents: false,
            scope_currents: false,
            hidden: Default::default(),
            seen_inner: Default::default(),
            board_reports: Default::default(),
            live: None,
            live_speed: 1.0,
            edit: EditBuffer::default(),
            file_dialog: None,
            file_path,
            doc_path: None,
            export_path: String::new(),
            prompt_focused: None,
            bom: None,
            netlist: None,
            upload: Default::default(),
            lib_query: String::new(),
            lib_selected: None,
            lib_focus: false,
            lib_reveal: false,
            placing: None,
            theme,
            cursor_world: None,
            zoom: 1.0,
            fit_sheet: false,
            about_open: false,
            status_hint: (String::new(), false),
        };
        app.exec("document.load_example", json!({ "name": "rc_lowpass" }));
        app
    }

    /// Colours of the current theme.
    fn pal(&self) -> &'static Palette {
        self.theme.palette()
    }

    fn set_theme(&mut self, ctx: &egui::Context, theme: ThemeKind) {
        if theme != self.theme {
            self.theme = theme;
            theme::apply(ctx, theme.palette());
        }
    }

    /// Changes the language; windows that keep a translated explanation ask
    /// for it again.
    fn set_language(&mut self, lang: Lang) {
        self.tr = Catalog::new(lang);
        if let Some(w) = &mut self.bom {
            w.revision = u64::MAX;
        }
        if let Some(w) = &mut self.netlist {
            w.revision = u64::MAX;
        }
    }

    /// What went wrong with a file, in the interface's language.
    fn file_failed(&self, why: &str) -> String {
        let why = self.tr.explain(why);
        self.tr.tf("file.failed", &[("message", &why)])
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

    /// Every UI action goes through the command registry. This runs `id`
    /// on the whole design; [`Self::exec`] on the shown sheet.
    fn exec_design(&mut self, id: &str, params: Value) -> Option<Value> {
        let out = self.registry.call(&mut self.session, id, &params);
        self.refresh_sheets(id);
        match out {
            Ok(v) => {
                self.log.push(LogLine {
                    hint: false,
                    ok: true,
                    text: self.tr.tf("log.ok", &[("command", id)]),
                });
                Some(v)
            }
            Err(e) => {
                self.log_error(id, &e);
                None
            }
        }
    }

    /// Logs a failed command with its category and, if any, a hint.
    fn log_error(&mut self, id: &str, e: &cc_engine::EngineError) {
        self.log.push(LogLine {
            hint: false,
            ok: false,
            text: self.tr.tf(
                "log.err",
                &[
                    ("command", id),
                    ("category", self.tr.t(&format!("error.{}", e.code()))),
                    ("message", &self.tr.explain(&e.detail())),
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
    }

    /// Starts the live simulation from the operating point.
    fn start_live(&mut self) {
        self.end_run("run.replaced");
        let Some(out) = self.exec("sim.live_start", json!({ "temp": self.temp_c })) else {
            return;
        };
        let mut live = LiveView::default();
        live.absorb(&out, 0.0);
        self.board_reports.clear();
        self.board_reports.take_live(&out);
        self.live = Some(live);
        if matches!(self.tab, Tab::Bode | Tab::Dc | Tab::Pcb | Tab::Mcu) {
            self.tab = Tab::Schematic;
        }
    }

    /// Starts or stops the live simulation.
    fn toggle_live(&mut self) {
        if self.live.is_some() {
            self.stop_live();
        } else {
            self.start_live();
        }
    }

    /// Stops the live simulation, if one runs.
    fn stop_live(&mut self) {
        if let Some(live) = self.live.take() {
            if let Some(r) = live.held {
                self.exec_part("schematic.toggle", json!({ "ref": r, "state": 0 }));
            }
            self.exec("sim.live_stop", json!({}));
        }
    }

    /// Status line of the live simulation. A circuit too fast for the set
    /// speed runs as fast as the window can still follow.
    fn live_hint(&self) -> String {
        let pace = self.live.as_ref().map_or(1.0, |l| l.pace);
        if pace > 0.9 {
            return self.t("live.hint");
        }
        let percent = 100.0 * pace;
        let digits = if percent < 1.0 { 3 } else { 0 };
        let percent = format!("{percent:.digits$}");
        self.tr.tf("live.behind", &[("percent", &percent)])
    }

    /// One frame of live simulation: advances by the frame's duration
    /// times the speed, and keeps repainting while it runs.
    fn live_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        // Real time since the last step; a slow frame (or a pause in the
        // window system) advances at most 0.1 s.
        let real = live.wall.map_or(1.0 / 60.0, |w| (now - w).min(0.1));
        live.wall = Some(now);
        if real <= 0.0 {
            ctx.request_repaint();
            return;
        }
        let dt = (real * self.live_speed).clamp(1e-9, cc_engine::MAX_LIVE_STEP);
        let budget = live.budget;
        let params = json!({ "dt": dt, "max_points": 16, "max_steps": budget });
        let start = web_time::Instant::now();
        let out = self
            .registry
            .call(&mut self.session, "sim.live_advance", &params);
        let spent = start.elapsed().as_secs_f64();
        match out {
            Ok(out) => {
                let partial = field(&out, "partial") == true;
                if field(&out, "restarted") == true {
                    let text = self.t("live.restarted");
                    self.log.push(LogLine {
                        hint: true,
                        ok: true,
                        text,
                    });
                }
                if let Some(live) = self.live.as_mut() {
                    if field(&out, "restarted") == true {
                        live.trace = cc_engine::TranResult {
                            time: Vec::new(),
                            signals: Default::default(),
                        };
                    }
                    if field(&out, "restarted") == true {
                        self.board_reports.clear();
                    }
                    self.board_reports.take_live(&out);
                    live.budget = running::next_budget(budget, spent, partial);
                    // A fast circuit gets less far than asked.
                    let from = if field(&out, "restarted") == true {
                        0.0
                    } else {
                        live.time
                    };
                    let came = field(&out, "time").as_f64().map_or(dt, |t| t - from);
                    live.pace += PACE_WEIGHT * ((came / dt).clamp(0.0, 1.0) - live.pace);
                    live.absorb(&out, came);
                    self.session.last_tran = Some(live.trace.clone());
                }
                self.hide_part_internals();
                ctx.request_repaint();
            }
            Err(e) => {
                self.log_error("sim.live_advance", &e);
                self.live = None;
            }
        }
    }

    /// The answer of a command typed into the console, cut to a few lines.
    fn print_answer(&mut self, v: &Value) {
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
            Ok(p) if cc_engine::job::runs_aside(id) => self.simulate(id, p, Then::Console),
            Ok(p) => {
                if let Some(v) = self.exec_design(id, p) {
                    self.print_answer(&v);
                }
            }
            Err(e) => self.log.push(LogLine {
                hint: false,
                ok: false,
                text: self.tr.tf(
                    "console.invalid_json",
                    &[("error", &self.tr.explain(&e.to_string()))],
                ),
            }),
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        ui.label(egui::RichText::new(&self.session.doc.title).strong());
        self.sheet_tree(ui);
        egui::CollapsingHeader::new(self.tr.tf(
            "tree.components",
            &[("count", &self.sch().components.len().to_string())],
        ))
        .default_open(true)
        .show(ui, |ui| {
            let mut pick = None;
            let mut open = None;
            for c in self.sch().components.values() {
                let icon = match c.kind.as_str() {
                    "resistor" => Icon::Resistor,
                    "inductor" => Icon::Inductor,
                    "capacitor" => Icon::Capacitor,
                    "ground" => Icon::Ground,
                    "power_port" => Icon::Power,
                    "net_label" => Icon::NetLabel,
                    "sheet" => Icon::SheetBlock,
                    "sheet_port" => Icon::SheetPort,
                    "bus" => Icon::Bus,
                    "bus_entry" => Icon::BusEntry,
                    "diode" => Icon::Diode,
                    "led" => Icon::Led,
                    "zener" => Icon::Zener,
                    "npn" => Icon::Npn,
                    "pnp" => Icon::Pnp,
                    "nmos" | "nmos4" => Icon::Nmos,
                    "pmos" | "pmos4" => Icon::Pmos,
                    "opamp" | "opamp_real" => Icon::OpAmp,
                    "vcvs" | "vccs" | "behavioural_voltage" | "behavioural_current" => {
                        Icon::Controlled
                    }
                    "arduino_uno" | "blue_pill" => Icon::Chip,
                    "subcircuit" => Icon::Subcircuit,
                    "switch" | "switch_spdt" | "vswitch" => Icon::Switch,
                    "push_button" => Icon::PushButton,
                    "relay" => Icon::Relay,
                    "fuse" => Icon::Fuse,
                    "lamp" => Icon::Lamp,
                    "dc_motor" => Icon::Motor,
                    _ => Icon::Source,
                };
                let selected = self
                    .selection
                    .as_ref()
                    .is_some_and(|s| s.has_part(&c.reference));
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, icon, pal.text);
                    let text = format!("{}  {}", c.reference, c.value.as_deref().unwrap_or(""));
                    let resp = ui.selectable_label(selected, text);
                    if resp.clicked() {
                        pick = Some(c.reference.clone());
                    }
                    if resp.double_clicked() && c.kind == cc_doc::ComponentKind::Sheet {
                        open = Some(c.reference.clone());
                    }
                });
            }
            if let Some(r) = pick {
                self.selection = Some(Selection::Component(r));
            }
            if let Some(r) = open {
                self.open_block(&r);
            }
        });
        let nets = &self.sheets.nets;
        egui::CollapsingHeader::new(
            self.tr
                .tf("tree.nets", &[("count", &nets.len().to_string())]),
        )
        .default_open(true)
        .show(ui, |ui| {
            for n in nets {
                let name = n.sim.as_ref().unwrap_or(&n.net.name);
                ui.label(format!("{name} — {}", n.net.pins.len()))
                    .on_hover_text(
                        n.net
                            .pins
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
        let pal = self.pal();
        p.rect_filled(rect, 0.0, pal.desk);
        let sheet = editor::sheet_for(self.sch());
        if std::mem::take(&mut self.fit_sheet) {
            self.frozen_view = None;
            self.user_view = Some(View::fit_rect(rect, sheet.rect));
        }
        let mut view = self
            .user_view
            .or(self.frozen_view)
            .unwrap_or_else(|| View::fit(rect, self.sch()));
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
        self.zoom = view.scale / 10.0;
        paint_sheet(&p, pal, &view, &sheet, rect, &self.sheet_labels());
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        self.cursor_world = resp.hover_pos().map(|at| editor::snap(view.to_world(at)));

        // --- interaction (all edits become engine commands) ---
        let typing = ui.ctx().egui_wants_keyboard_input();
        if resp.hovered() && !typing && ui.input(|i| i.key_pressed(egui::Key::P)) {
            self.lib_focus = true;
        }
        if resp.hovered()
            && !typing
            && ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::B))
        {
            self.start_bus();
        }
        // Bus tool: each click is a point of the bus.
        let drawing_bus = self.bus_tool.is_some();
        if drawing_bus {
            // As with the placement tool below: auto-fit waits.
            if self.frozen_view.is_none() {
                self.frozen_view = Some(view);
            }
            if resp.clicked()
                && let Some(at) = resp.interact_pointer_pos()
            {
                self.bus_click(&view, at);
            }
            if self.bus_tool.is_some() {
                self.bus_keys(ui, typing, resp.secondary_clicked());
            }
        }
        // Placement tool: click places (and stays armed), R rotates the
        // part on the cursor, right click or Esc puts it down.
        if let Some(mut placing) = self.placing.clone() {
            // Keep the view still while placing: auto-fit would otherwise
            // jump after every click and move the part under the cursor.
            if self.frozen_view.is_none() {
                self.frozen_view = Some(view);
            }
            if resp.clicked()
                && let Some(at) = resp.interact_pointer_pos()
            {
                self.place_at(placing.clone(), editor::snap(view.to_world(at)));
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
        let placing = self.placing.clone();
        // A tool takes the clicks of this frame.
        let tool = drawing_bus || placing.is_some();
        let adding = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        // Live simulation: a press throws a switch or moves a changeover
        // switch; a push button stays pressed while the button is held.
        // Such a press neither drags nor selects.
        let mut grabbed = self.live.as_ref().is_some_and(|l| l.grabbed);
        if self.live.is_some() && !tool && self.routing.is_none() {
            let sch = self.sch();
            let hit = resp
                .hover_pos()
                .and_then(|at| editor::hit_component(sch, &view, at))
                .and_then(|r| {
                    let kind = sch.components.get(&r)?.kind;
                    cc_engine::toggle_param(kind)?;
                    Some((self.part_path(&r)?, kind))
                });
            if let Some((r, kind)) = hit {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if ui.input(|i| i.pointer.primary_pressed()) {
                    grabbed = true;
                    let button = kind == cc_doc::ComponentKind::PushButton;
                    let params = if button {
                        json!({ "ref": r, "state": 1 })
                    } else {
                        json!({ "ref": r })
                    };
                    self.exec_part("schematic.toggle", params);
                    if let Some(l) = self.live.as_mut() {
                        l.grabbed = true;
                        l.held = button.then_some(r);
                    }
                }
            }
        }
        // Hit-test where the button went down: egui reports the drag only
        // after the pointer has already moved past its threshold.
        if !tool
            && !grabbed
            && self.routing.is_none()
            && resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
        {
            self.drag = self.start_drag(&view, at, adding);
            if !matches!(self.drag, Drag::None) {
                self.frozen_view = Some(view);
            }
        }
        // A wire drawn by clicks: Backspace takes back the last corner,
        // Esc or a right click drops it.
        if self.routing.is_some() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) || resp.secondary_clicked() {
                self.routing = None;
                self.frozen_view = None;
            } else if !typing
                && ui.input(|i| i.key_pressed(egui::Key::Backspace))
                && let Some(r) = &mut self.routing
            {
                r.corners.pop();
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = Drag::None;
            self.frozen_view = None;
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            let drag = std::mem::replace(&mut self.drag, Drag::None);
            self.frozen_view = None;
            if let Some(at) = pointer {
                self.finish_drag(&view, drag, at);
            }
        }
        if !tool
            && !grabbed
            && resp.clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            self.click(&view, at, adding);
        }
        // The pointer let go: a held push button springs back.
        if ui.input(|i| i.pointer.primary_released()) {
            let held = self.live.as_mut().and_then(|l| {
                l.grabbed = false;
                l.held.take()
            });
            if let Some(r) = held {
                self.exec_part("schematic.toggle", json!({ "ref": r, "state": 0 }));
            }
        }
        // Double click on a bend point of the selected wire removes it.
        if !tool
            && resp.double_clicked()
            && let Some(at) = resp.interact_pointer_pos()
            && let Some(Selection::Wire(a, b)) = &self.selection
            && let Some(k) = find_wire(self.sch(), a, b)
            && let Some(i) = editor::hit_corner(&view, &k.corners, at, 7.0)
        {
            let (a, b) = (k.a.to_string(), k.b.to_string());
            let mut corners = k.corners.clone();
            if i < corners.len() {
                corners.remove(i);
            }
            self.exec(
                "schematic.set_wire_corners",
                json!({ "a": a, "b": b, "corners": corners_json(&corners) }),
            );
        }
        // Double click on the selected bus: a bend goes or appears.
        if !tool
            && !adding
            && resp.double_clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            self.bus_double_click(&view, at);
        }
        // Double click on a sheet block opens its sheet.
        if !tool
            && !adding
            && resp.double_clicked()
            && let Some(at) = resp.interact_pointer_pos()
            && let Some(r) = editor::hit_component(self.sch(), &view, at)
            && self
                .sch()
                .components
                .get(&r)
                .is_some_and(|c| c.kind == cc_doc::ComponentKind::Sheet)
        {
            self.open_block(&r);
            // The other sheet is drawn from the next frame on.
            ui.ctx().request_repaint();
            return;
        }
        if resp.hovered() && !typing && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
            self.delete_selection();
        }
        if !tool && resp.hovered() && !typing && ui.input(|i| i.key_pressed(egui::Key::R)) {
            self.rotate_selection();
        }

        // --- drawing ---
        let sch = self.sch();
        if sch.components.is_empty() {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                self.tr.t("schematic.empty"),
                FontId::proportional(16.0),
                pal.text_dim,
            );
        }
        // Parts being dragged, drawn where they would land.
        let moving: Option<(Vec<String>, (f32, f32))> = match (&self.drag, pointer) {
            (Drag::Move { r, grab }, Some(at)) => {
                let (wx, wy) = view.to_world(at);
                let to = editor::snap((wx - grab.0, wy - grab.1));
                sch.components.get(r).map(|c| {
                    (
                        self.with_entries(std::slice::from_ref(r)),
                        (to.0 - c.position.0, to.1 - c.position.1),
                    )
                })
            }
            (Drag::MoveMany { refs, anchor }, Some(at)) => {
                let (wx, wy) = view.to_world(at);
                Some((
                    self.with_entries(refs),
                    editor::snap((wx - anchor.0, wy - anchor.1)),
                ))
            }
            _ => None,
        };
        let is_moving = |r: &str| {
            moving
                .as_ref()
                .is_some_and(|(refs, _)| refs.iter().any(|x| x == r))
        };
        let delta = moving.as_ref().map_or((0.0, 0.0), |m| m.1);
        let pos_of = |c: &cc_doc::Component| -> (f32, f32) {
            if is_moving(&c.reference) {
                (c.position.0 + delta.0, c.position.1 + delta.1)
            } else {
                c.position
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
                // Bend points as they would be after the current drag.
                let corners: Vec<(f32, f32)> = match (&self.drag, pointer) {
                    (
                        Drag::Corner {
                            a: ka,
                            b: kb,
                            index,
                            corners,
                        },
                        Some(at),
                    ) if *ka == conn.a && *kb == conn.b => {
                        let mut c = corners.clone();
                        if let Some(slot) = c.get_mut(*index) {
                            *slot = editor::snap(view.to_world(at));
                        }
                        c
                    }
                    _ if is_moving(&conn.a.component) && is_moving(&conn.b.component) => conn
                        .corners
                        .iter()
                        .map(|&(x, y)| (x + delta.0, y + delta.1))
                        .collect(),
                    _ => conn.corners.clone(),
                };
                // A wire between bus pins carries every line: as thick as
                // a bus.
                let bus = sch.bus_at(&conn.a).is_some();
                let w = if bus {
                    buses::bus_px(view.scale)
                } else {
                    (0.11 * view.scale).clamp(1.2, 3.0)
                };
                let stroke = Stroke::new(
                    if selected { w + 1.5 } else { w },
                    if selected { pal.select } else { pal.wire },
                );
                let segs = editor::wire_screen(sch, &view, wa, wb, &corners);
                for (s0, s1) in &segs {
                    p.line_segment([*s0, *s1], stroke);
                }
                let dot = (0.18 * view.scale).clamp(2.0, 4.5).max(w * 0.5);
                p.circle_filled(a, dot, pal.wire);
                p.circle_filled(b, dot, pal.wire);
                // Handles on the bend points of the selected wire.
                if selected {
                    for &(x, y) in &corners {
                        let r = Rect::from_center_size(view.to_screen(x, y), vec2(7.0, 7.0));
                        p.rect_filled(r, 1.0, pal.select);
                    }
                }
                if let Some(n) = &conn.net
                    && let Some(seg) = segs
                        .iter()
                        .max_by(|x, y| x.0.distance(x.1).total_cmp(&y.0.distance(y.1)))
                        .copied()
                {
                    // Label the longest segment of the routed wire, at its middle.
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
                        FontId::monospace(label_px(view.scale)),
                        pal.net_label,
                    );
                }
            }
        }
        // Results call a part of a sheet by its path (`SH1.R1`); a sheet
        // in no place has none.
        let prefix = self.sheet_prefix();
        let live = self.live.as_ref().filter(|_| prefix.is_some());
        let last_op = self.session.last_op.as_ref().filter(|_| prefix.is_some());
        let prefix = prefix.unwrap_or_default();
        for c in sch.components.values() {
            let Some(sym) = cc_engine::component_symbol(sch, c) else {
                continue;
            };
            let path = format!("{prefix}{}", c.reference);
            // A relay pulled in during a live run draws its blade on NO.
            let energised = c.kind == cc_doc::ComponentKind::Relay
                && live.is_some_and(|l| l.flag(&path, "energised"));
            let sym = if energised { symbol::relay(true) } else { sym };
            let (cx, cy) = pos_of(c);
            let rot = c.rotation;
            let selected = self
                .selection
                .as_ref()
                .is_some_and(|s| s.has_part(&c.reference));
            let on_bus = matches!(
                c.kind,
                cc_doc::ComponentKind::Bus | cc_doc::ComponentKind::BusEntry
            );
            let w = if c.kind == cc_doc::ComponentKind::Bus {
                buses::bus_px(view.scale)
            } else {
                (0.1 * view.scale).clamp(1.1, 2.6)
            };
            // Net names are violet everywhere: wire labels, power ports,
            // net labels and buses, whose lines are wires.
            let text_colour = if selected {
                pal.select
            } else if c.kind.shows_only_name() {
                pal.net_label
            } else {
                pal.ink
            };
            let colour = if on_bus && !selected {
                pal.wire
            } else {
                text_colour
            };
            let ink = Stroke::new(if selected { w + 0.9 } else { w }, colour);
            let to = |x: f32, y: f32| {
                let (rx, ry) = cc_doc::rotate_local((x, y), rot);
                view.to_screen(cx + rx, cy + ry)
            };
            // An LED glows with its current (full at 20 mA) in the live
            // run or the last operating point; a lamp with its filament
            // temperature in the live run.
            let glow = match c.kind {
                cc_doc::ComponentKind::Led => match live {
                    Some(l) => l.number(&path, "level"),
                    None => last_op.and_then(|op| {
                        op.branch_currents
                            .get(&path.to_ascii_lowercase())
                            .map(|i| i / cc_engine::LED_FULL_CURRENT)
                    }),
                }
                .filter(|k| *k > 0.025)
                .map(|k| (pal.led_glow, k.clamp(0.15, 1.0) as f32, 2.2)),
                cc_doc::ComponentKind::Lamp => live
                    .and_then(|l| l.number(&path, "level"))
                    .filter(|k| *k > 0.02)
                    .map(|k| (pal.lamp_glow, k.clamp(0.0, 1.0) as f32, 2.6)),
                _ => None,
            };
            if let Some((colour, k, size)) = glow {
                let tint = |a: f32| {
                    Color32::from_rgba_unmultiplied(
                        colour.r(),
                        colour.g(),
                        colour.b(),
                        (a * k).round().clamp(0.0, 255.0) as u8,
                    )
                };
                p.circle_filled(to(0.0, 0.0), size * view.scale, tint(90.0));
                p.circle_filled(to(0.0, 0.0), 0.5 * size * view.scale, tint(170.0));
            }
            paint_shapes(&p, &sym, &to, view.scale, ink, text_colour, rot);
            if let Some(l) = live {
                paint_live_state(&p, pal, l, (&path, c.kind), &to, view.scale, w);
            }
            for pin in &sym.pins {
                p.circle_stroke(
                    to(pin.at.x, pin.at.y),
                    (0.2 * view.scale).clamp(1.5, 4.0),
                    Stroke::new(1.0, pal.pin),
                );
            }
            // Power ports, net labels and buses show only their name (part
            // of the symbol).
            if c.kind.shows_only_name() {
                continue;
            }
            // Reference above the value, like a part label on a drawing;
            // a block's sit above its top-left corner.
            let at = if c.kind.is_box() {
                let b = editor::component_bounds(sch, c);
                view.to_screen(b.min.x + 1.0, b.min.y - 1.2)
            } else {
                label_at(view, (cx, cy), rot, c.kind)
            };
            let font = FontId::monospace(label_px(view.scale));
            let gap = font.size * 0.55;
            p.text(
                at - vec2(0.0, if c.value.is_some() { gap } else { 0.0 }),
                Align2::LEFT_CENTER,
                &c.reference,
                font.clone(),
                if selected { pal.select } else { pal.ink },
            );
            if let Some(v) = c.value.as_deref() {
                // Long formulas are shortened on the sheet (the inspector
                // shows them whole).
                let shown = cc_engine::layout::sheet_value(v);
                // A value of this place's own is underlined.
                let own = self.sheets.different.contains(&c.reference);
                let colour = if own { pal.accent } else { pal.value };
                let r = p.text(
                    at + vec2(0.0, gap),
                    Align2::LEFT_CENTER,
                    shown,
                    font.clone(),
                    colour,
                );
                if own {
                    let ends = [r.left_bottom(), r.right_bottom()];
                    p.line_segment(ends, Stroke::new(1.0, colour));
                }
            }
            // A motor's speed left of its body while the live run goes on.
            if let Some(rpm) = live.and_then(|l| l.number(&path, "rpm")) {
                p.text(
                    to(-1.9, 0.0),
                    Align2::RIGHT_CENTER,
                    format!("{rpm:.0} rpm"),
                    font,
                    pal.value,
                );
            }
        }
        // Net voltages of the live run, or of the operating point (cleared
        // on any edit). The box sits at a real part's pin, so it never
        // covers the flag of a net label or power port.
        let volts = match live {
            Some(l) => Some(&l.voltages),
            None => last_op.map(|op| &op.node_voltages),
        };
        if let Some(volts) = volts {
            for sheets::ShownNet { net, sim } in &self.sheets.nets {
                let Some(name) = sim else { continue };
                let real = net.pins.iter().find(|pin| {
                    sch.components
                        .get(&pin.component)
                        .is_some_and(|c| !c.kind.is_net_symbol())
                });
                let (Some(v), Some(first)) = (
                    volts.get(&name.to_ascii_lowercase()),
                    real.or(net.pins.first()),
                ) else {
                    continue;
                };
                if let Some(at) = pin_screen(first) {
                    let text = format!("{name} = {}", si_unit(*v, "V"));
                    let galley = p.layout_no_wrap(text, FontId::monospace(12.0), pal.probe_text);
                    let r = Rect::from_min_size(at + vec2(6.0, 6.0), galley.size()).expand(3.0);
                    p.rect_filled(r, theme::RADIUS, pal.probe_fill);
                    p.rect_stroke(
                        r,
                        theme::RADIUS,
                        Stroke::new(1.0, pal.accent),
                        egui::StrokeKind::Inside,
                    );
                    p.galley(r.min + vec2(3.0, 3.0), galley, pal.probe_text);
                }
            }
        }
        // Handles on the points of the selected bus.
        if !matches!(self.drag, Drag::Move { .. } | Drag::BusPoint { .. })
            && let Some(c) = self.selected_bus()
        {
            self.paint_points(&p, &view, &c.bus_points());
        }
        // Hovered pin and the wire being drawn.
        if let Some(at) = pointer {
            self.paint_bus_tool(&p, &view, at);
            if let Drag::BusPoint { index, points, .. } = &self.drag {
                let mut points = points.clone();
                if let Some(slot) = points.get_mut(*index) {
                    *slot = editor::snap(view.to_world(at));
                }
                let line = points.iter().map(|&(x, y)| view.to_screen(x, y)).collect();
                p.add(egui::Shape::line(line, Stroke::new(2.0, pal.select)));
                self.paint_points(&p, &view, &points);
            }
            if let Some(pin) = editor::hit_pin(sch, &view, at, 9.0)
                && let Some(ps) = pin_screen(&pin)
            {
                p.circle_stroke(ps, 6.0, Stroke::new(2.0, pal.select));
                p.text(
                    ps + vec2(8.0, -8.0),
                    Align2::LEFT_BOTTOM,
                    pin.to_string(),
                    FontId::monospace(11.0),
                    pal.select,
                );
            }
            if let Drag::Wire { from } = &self.drag
                && let Some(a) = pin_screen(from)
            {
                for (s0, s1) in editor::wire_segments(a, at) {
                    p.line_segment([s0, s1], Stroke::new(2.0, pal.select));
                }
            }
            // A wire drawn by clicks: through its corners to the pointer.
            if let Some(route) = &self.routing
                && let Some(from) = pin_at(&route.from)
            {
                let to = editor::hit_pin(sch, &view, at, 9.0)
                    .and_then(|pin| pin_at(&pin))
                    .or_else(|| Some(editor::hit_bus(sch, &view, at)?.1))
                    .unwrap_or_else(|| editor::snap(view.to_world(at)));
                let width = if sch.bus_at(&route.from).is_some() {
                    buses::bus_px(view.scale)
                } else {
                    2.0
                };
                for (s0, s1) in editor::draft_screen(&view, from, &route.corners, to) {
                    p.line_segment([s0, s1], Stroke::new(width, pal.select));
                }
                for &(x, y) in &route.corners {
                    let r = Rect::from_center_size(view.to_screen(x, y), vec2(6.0, 6.0));
                    p.rect_filled(r, 1.0, pal.select);
                }
            }
            // Selection box: dragged rightwards it takes parts wholly inside
            // (solid frame), leftwards every part it touches (dashed frame).
            if let Drag::Box { from, .. } = &self.drag {
                let r = Rect::from_two_pos(*from, at);
                p.rect_filled(r, 0.0, pal.select.gamma_multiply(0.08));
                let stroke = Stroke::new(1.0, pal.select);
                if at.x < from.x {
                    let c = [
                        r.left_top(),
                        r.right_top(),
                        r.right_bottom(),
                        r.left_bottom(),
                        r.left_top(),
                    ];
                    p.extend(egui::Shape::dashed_line(&c, stroke, 5.0, 3.0));
                } else {
                    p.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
                }
            }
        }
        // Ghost of the part being placed, snapped like the real one.
        if let (Some(pl), Some(at)) = (&placing, resp.hover_pos())
            && let Some(sym) = self.placing_symbol(pl)
        {
            let (gx, gy) = editor::snap(view.to_world(at));
            let to = |x: f32, y: f32| {
                let (rx, ry) = cc_doc::rotate_local((x, y), pl.rotation);
                view.to_screen(gx + rx, gy + ry)
            };
            paint_symbol(
                &p,
                &sym,
                &to,
                view.scale,
                Stroke::new(1.5, pal.accent.gamma_multiply(0.6)),
                pl.rotation,
            );
        }
        // Status bar line (drawn next frame, so it lags by one frame).
        let placing_name = placing.as_ref().and_then(|pl| match &pl.model {
            Some(name) => Some(name.clone()),
            None => crate::library::Part::find(pl.part)
                .map(|part| self.tr.t(&format!("part.{}", part.id)).to_owned()),
        });
        self.status_hint = match placing_name {
            None if self.live.is_some() => (self.live_hint(), true),
            Some(name) => (self.tr.tf("lib.placing", &[("part", &name)]), true),
            None if self.bus_tool.is_some() => (self.tr.t("bus.hint").to_owned(), true),
            None if self.routing.is_some() => (self.tr.t("wire.routing_hint").to_owned(), true),
            None => (self.tr.t("schematic.hint").to_owned(), false),
        };
    }

    /// Translated title block captions.
    fn sheet_labels(&self) -> SheetLabels {
        SheetLabels {
            title: self.t("sheet.title"),
            size: self.t("sheet.size"),
            sheet: self.t("sheet.sheet"),
            parts: self.t("sheet.parts"),
            software: self.t("sheet.software"),
            doc_title: match self.open_sheet_name() {
                Some(name) => format!("{} · {name}", self.session.doc.title),
                None => self.session.doc.title.clone(),
            },
            page: {
                let (page, count) = self.sheet_page();
                format!("{page} / {count}")
            },
            part_count: self
                .sch()
                .components
                .values()
                .filter(|c| !c.kind.is_net_symbol())
                .count(),
        }
    }

    /// Path prompt for `document.open` / `document.save`.
    fn file_window(&mut self, ctx: &egui::Context) {
        let Some(mode) = self.file_dialog else {
            self.prompt_focused = None;
            return;
        };
        let title = match mode {
            FileMode::Open => self.t("file.open"),
            FileMode::Save => self.t("file.save_as"),
            FileMode::ExportPdf => self.t("file.export_pdf"),
            FileMode::SaveCsv => self.t("bom.save_csv"),
            FileMode::SaveNetlist => self.t("netlist.save"),
            FileMode::ExportFab => self.t("file.export_fab"),
            FileMode::ExportIpc => self.t("file.export_ipc2581"),
            FileMode::OpenHex => self.t("mcu.open_hex"),
        };
        let export = matches!(
            mode,
            FileMode::ExportPdf
                | FileMode::SaveCsv
                | FileMode::SaveNetlist
                | FileMode::ExportFab
                | FileMode::ExportIpc
                | FileMode::OpenHex
        );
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
                let buffer = if export {
                    &mut self.export_path
                } else {
                    &mut self.file_path
                };
                let resp = ui.add(egui::TextEdit::singleline(buffer).desired_width(360.0));
                // Typing goes to the path box when the window opens.
                if self.prompt_focused != Some(mode) {
                    resp.request_focus();
                    self.prompt_focused = Some(mode);
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = true;
                }
                if !export {
                    ui.label(
                        egui::RichText::new(self.t("file.path_hint"))
                            .small()
                            .color(Color32::GRAY),
                    );
                }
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
            let path = if export {
                self.export_path.trim().to_owned()
            } else {
                self.file_path.trim().to_owned()
            };
            let done = match mode {
                FileMode::Open => self.open_path(&path),
                FileMode::Save => self.save_path(&path),
                FileMode::ExportPdf => self.pdf_to(&path),
                FileMode::SaveCsv => self.csv_to(&path),
                FileMode::SaveNetlist => self.netlist_to(&path),
                FileMode::ExportFab => self.fab_to(&path),
                FileMode::ExportIpc => self.ipc2581_to(&path),
                FileMode::OpenHex => self.open_hex_path(&path),
            };
            if done {
                self.file_dialog = None;
            }
        }
        if cancel || !open {
            self.file_dialog = None;
        }
    }

    /// `document.open` of a file; returns whether it opened.
    fn open_path(&mut self, path: &str) -> bool {
        let Some(out) = self.exec("document.open", json!({ "path": path })) else {
            return false;
        };
        self.selection = None;
        self.refit();
        self.run_suggested(&out);
        self.log.push(LogLine {
            hint: false,
            ok: true,
            text: self.tr.tf("file.opened", &[("path", path)]),
        });
        self.file_path = path.to_owned();
        self.doc_path = Some(path.to_owned());
        true
    }

    /// `document.save` to a file; returns whether it was written.
    fn save_path(&mut self, path: &str) -> bool {
        self.keep_script();
        if self
            .exec("document.save", json!({ "path": path }))
            .is_none()
        {
            return false;
        }
        self.log.push(LogLine {
            hint: false,
            ok: true,
            text: self.tr.tf("file.saved", &[("path", path)]),
        });
        self.file_path = path.to_owned();
        self.doc_path = Some(path.to_owned());
        true
    }

    /// Opens a shared link (`#doc=…` / `#example=…`), e.g. the browser
    /// address at start-up. Returns whether a design was loaded.
    pub fn open_link(&mut self, link: &str) -> bool {
        let Some(out) = self.exec("document.open_link", json!({ "link": link })) else {
            return false;
        };
        self.doc_path = None;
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

    #[cfg(not(target_arch = "wasm32"))]
    fn open_hex_path(&mut self, path: &str) -> bool {
        self.mcu_hex_path(path)
    }

    #[cfg(target_arch = "wasm32")]
    fn open_hex_path(&mut self, _path: &str) -> bool {
        true
    }

    /// Imports a file picked in the browser, once it has been read.
    fn take_upload(&mut self) {
        let Some(up) = self.upload.take() else {
            return;
        };
        match up.text {
            Ok(text) => {
                let lower = up.name.to_ascii_lowercase();
                if lower.ends_with(".hex") || lower.ends_with(".ihx") {
                    self.mcu_hex_text(&up.name, &text);
                    return;
                }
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
                    self.doc_path = None;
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
                text: self.file_failed(&e),
            }),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn browser_open(&mut self, ctx: &egui::Context) {
        if let Err(e) = crate::web_file::pick(&self.upload, ctx) {
            self.log.push(LogLine {
                hint: false,
                ok: false,
                text: self.file_failed(&e),
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn browser_open(&mut self, _ctx: &egui::Context) {}

    /// Downloads the document as JSON (web build).
    fn browser_save(&mut self) {
        self.keep_script();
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
                text: self.file_failed(&e),
            },
        };
        self.log.push(line);
    }

    fn rotate_selection(&mut self) {
        match &self.selection {
            Some(Selection::Component(r)) => {
                let r = r.clone();
                self.exec("schematic.rotate_component", json!({ "ref": r }));
            }
            Some(Selection::Many(set)) => {
                let refs: Vec<&String> = set.iter().collect();
                let params = json!({ "refs": refs });
                self.exec("schematic.rotate_components", params);
            }
            _ => {}
        }
    }

    fn delete_selection(&mut self) {
        match self.selection.take() {
            Some(Selection::Component(r)) => {
                self.exec("schematic.remove_component", json!({ "ref": r }));
            }
            Some(Selection::Many(set)) => {
                let refs: Vec<String> = set.into_iter().collect();
                self.exec("schematic.remove_components", json!({ "refs": refs }));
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

    /// The selected parts, if any.
    fn selected_parts(&self) -> Vec<String> {
        self.selection
            .as_ref()
            .map(Selection::parts)
            .unwrap_or_default()
    }

    /// Copies the selected parts and the wires between them to the
    /// clipboard (`schematic.copy`). Returns whether anything was copied.
    fn copy_selection(&mut self, ctx: &egui::Context) -> bool {
        let refs = self.selected_parts();
        if refs.is_empty() {
            return false;
        }
        let Some(clip) = self
            .exec("schematic.copy", json!({ "refs": refs }))
            .and_then(|out| out.get("clip").cloned())
        else {
            return false;
        };
        ctx.copy_text(clip.to_string());
        self.clipboard = Some(clip);
        true
    }

    fn cut_selection(&mut self, ctx: &egui::Context) {
        if self.copy_selection(ctx) {
            self.delete_selection();
        }
    }

    /// Pastes `clip` with its top-left part at the pointer, or a little
    /// below and to the right of where it was copied from, and selects
    /// the new parts.
    fn paste_clip(&mut self, clip: Value) {
        let (dx, dy) = match (self.cursor_world, clip_origin(&clip)) {
            (Some(at), Some(o)) => (at.0 - o.0, at.1 - o.1),
            _ => (4.0, 4.0),
        };
        self.paste_at(clip, (dx, dy));
    }

    fn paste_at(&mut self, clip: Value, (dx, dy): (f32, f32)) {
        let params = json!({ "clip": clip, "dx": dx, "dy": dy });
        if let Some(out) = self.exec("schematic.paste", params) {
            let refs: Vec<String> = out
                .get("refs")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            self.selection = Selection::of(refs);
            self.placing = None;
            self.routing = None;
            self.bus_tool = None;
            self.tab = Tab::Schematic;
        }
    }

    /// Pastes text from the system clipboard if it is a CircuitCraft clip,
    /// otherwise the last clip copied here.
    fn paste_text(&mut self, text: &str) {
        let clip = (text.len() <= cc_doc::MAX_DOC_BYTES)
            .then(|| serde_json::from_str::<Value>(text).ok())
            .flatten()
            .filter(|v| v.get("format").and_then(Value::as_str) == Some(cc_doc::CLIP_FORMAT))
            .or_else(|| self.clipboard.clone());
        if let Some(clip) = clip {
            self.paste_clip(clip);
        }
    }

    /// Copies the selected parts and pastes the copy just below them.
    fn duplicate_selection(&mut self) {
        let refs = self.selected_parts();
        if refs.is_empty() {
            return;
        }
        let sch = self.sch();
        let height = refs
            .iter()
            .filter_map(|r| sch.components.get(r))
            .map(|c| editor::component_bounds(sch, c))
            .reduce(|a, b| a.union(b))
            .map_or(4.0, |b| b.height().ceil() + 2.0);
        if let Some(clip) = self
            .exec("schematic.copy", json!({ "refs": refs }))
            .and_then(|out| out.get("clip").cloned())
        {
            self.paste_at(clip, (0.0, height));
        }
    }

    fn select_all(&mut self) {
        let refs: Vec<String> = self.sch().components.keys().cloned().collect();
        self.selection = Selection::of(refs);
        self.tab = Tab::Schematic;
    }

    /// What a primary-button drag that starts at screen point `at` does:
    /// move a bend point of the selected wire, draw a wire from a pin, move
    /// a part (or the selected parts), add a bend point to the selected
    /// wire, or else open a selection box.
    fn start_drag(&mut self, view: &View, at: Pos2, adding: bool) -> Drag {
        let sch = self.sch();
        let selected_wire = match &self.selection {
            Some(Selection::Wire(a, b)) => find_wire(sch, a, b),
            _ => None,
        };
        if let Some(k) = selected_wire
            && let Some(index) = editor::hit_corner(view, &k.corners, at, 7.0)
        {
            return Drag::Corner {
                a: k.a.clone(),
                b: k.b.clone(),
                index,
                corners: k.corners.clone(),
            };
        }
        // A point of the selected bus, before the pin at its end.
        if let Some(c) = self.selected_bus() {
            let points = c.bus_points();
            if let Some(index) = editor::hit_corner(view, &points, at, 7.0) {
                return Drag::BusPoint {
                    bus: c.reference.clone(),
                    index,
                    points,
                };
            }
        }
        if let Some(from) = editor::hit_pin(sch, view, at, 9.0) {
            return Drag::Wire { from };
        }
        if let Some(r) = editor::hit_component(sch, view, at) {
            let world = view.to_world(at);
            if let Some(sel @ Selection::Many(_)) = &self.selection
                && sel.has_part(&r)
            {
                return Drag::MoveMany {
                    refs: sel.parts(),
                    anchor: world,
                };
            }
            let grab = sch
                .components
                .get(&r)
                .map(|c| (world.0 - c.position.0, world.1 - c.position.1));
            self.selection = Some(Selection::Component(r.clone()));
            return grab.map_or(Drag::None, |grab| Drag::Move { r, grab });
        }
        if let Some(k) = selected_wire
            && k.corners.len() < cc_doc::schematic::MAX_CORNERS
            && editor::hit_wire(sch, view, at, 5.0).is_some_and(|(x, y)| x == k.a && y == k.b)
            && let (Some(wa), Some(wb)) =
                (editor::pin_world(sch, &k.a), editor::pin_world(sch, &k.b))
        {
            let point = editor::snap(view.to_world(at));
            let mut corners = k.corners.clone();
            let index = editor::corner_slot(sch, wa, wb, &corners, point).min(corners.len());
            corners.insert(index, point);
            return Drag::Corner {
                a: k.a.clone(),
                b: k.b.clone(),
                index,
                corners,
            };
        }
        Drag::Box {
            from: at,
            add: adding,
        }
    }

    /// Turns a finished drag into an engine command (or a selection).
    fn finish_drag(&mut self, view: &View, drag: Drag, at: Pos2) {
        let sch = self.sch();
        let (wx, wy) = view.to_world(at);
        match drag {
            Drag::Move { r, grab } => {
                let (x, y) = editor::snap((wx - grab.0, wy - grab.1));
                let moved = sch.components.get(&r).is_some_and(|c| c.position != (x, y));
                if moved {
                    self.exec(
                        "schematic.move_component",
                        json!({ "ref": r, "x": x, "y": y }),
                    );
                }
            }
            Drag::MoveMany { refs, anchor } => {
                let (dx, dy) = editor::snap((wx - anchor.0, wy - anchor.1));
                if dx != 0.0 || dy != 0.0 {
                    let params = json!({ "refs": refs, "dx": dx, "dy": dy });
                    self.exec("schematic.move_components", params);
                }
            }
            Drag::Wire { from } => {
                if let Some(to) = editor::hit_pin(sch, view, at, 9.0)
                    && to != from
                {
                    self.connect_pins(from, to, Vec::new());
                } else if sch.bus_at(&from).is_none()
                    && let Some((bus, p)) = editor::hit_bus(sch, view, at)
                {
                    self.connect_to_bus(&from, &bus, p, &[]);
                }
            }
            Drag::BusPoint { bus, index, points } => {
                let to = editor::snap((wx, wy));
                if let Some(params) = buses::drag_params(&bus, &points, index, to) {
                    self.exec("schematic.shape_bus", params);
                }
            }
            Drag::Corner {
                a,
                b,
                index,
                mut corners,
            } => {
                if let Some(slot) = corners.get_mut(index) {
                    *slot = editor::snap((wx, wy));
                }
                if find_wire(sch, &a, &b).is_some_and(|k| k.corners != corners) {
                    self.exec(
                        "schematic.set_wire_corners",
                        json!({ "a": a.to_string(), "b": b.to_string(), "corners": corners_json(&corners) }),
                    );
                }
            }
            Drag::Box { from, add } => {
                let (p, q) = (view.to_world(from), (wx, wy));
                let r = Rect::from_two_pos(pos2(p.0, p.1), pos2(q.0, q.1));
                let mut refs = editor::components_in(sch, r, at.x < from.x);
                if add {
                    refs.extend(self.selected_parts());
                }
                self.selection = Selection::of(refs);
            }
            Drag::None => {}
        }
    }

    /// A primary click on the schematic at screen point `at`: a corner or
    /// the end of a wire drawn by clicks, the start of one on a pin, or a
    /// selection (`adding` toggles a part in it).
    fn click(&mut self, view: &View, at: Pos2, adding: bool) {
        let sch = self.sch();
        let pin = editor::hit_pin(sch, view, at, 9.0);
        let bus = editor::hit_bus(sch, view, at);
        let on_line = self
            .routing
            .as_ref()
            .is_some_and(|r| sch.bus_at(&r.from).is_none());
        if let Some(mut route) = self.routing.take() {
            match pin {
                Some(to) if to != route.from => {
                    self.frozen_view = None;
                    self.connect_pins(route.from, to, route.corners);
                }
                // The starting pin again: give up.
                Some(_) => self.frozen_view = None,
                // On a bus: a new entry for one of its lines.
                None if on_line && let Some((bus, p)) = bus => {
                    self.frozen_view = None;
                    self.connect_to_bus(&route.from, &bus, p, &route.corners);
                }
                None => {
                    let point = editor::snap(view.to_world(at));
                    if route.corners.last() != Some(&point)
                        && route.corners.len() < cc_doc::schematic::MAX_CORNERS
                    {
                        route.corners.push(point);
                    }
                    self.routing = Some(route);
                }
            }
            return;
        }
        if let Some(from) = pin
            && !adding
        {
            self.routing = Some(Routing {
                from,
                corners: Vec::new(),
            });
            self.frozen_view = Some(*view);
            return;
        }
        let sch = self.sch();
        let part = editor::hit_component(sch, view, at);
        if adding {
            if let Some(r) = part {
                let mut parts = self.selected_parts();
                match parts.iter().position(|p| *p == r) {
                    Some(i) => {
                        parts.remove(i);
                    }
                    None => parts.push(r),
                }
                self.selection = Selection::of(parts);
            }
            return;
        }
        self.selection = part
            .map(Selection::Component)
            .or_else(|| editor::hit_wire(sch, view, at, 5.0).map(|(a, b)| Selection::Wire(a, b)));
    }

    /// Places a new component next to the existing ones and selects it.
    /// Arms the placement tool with library preset `id`.
    fn start_placing(&mut self, id: &str) {
        let Some(part) = crate::library::Part::find(id) else {
            return;
        };
        if id == "bus" {
            self.start_bus();
            return;
        }
        self.bus_tool = None;
        self.placing = Some(Placing {
            part: part.id,
            model: None,
            rotation: 0,
        });
        self.lib_selected = Some(part.id);
        self.lib_reveal = true;
        self.selection = None;
        self.drag = Drag::None;
        self.routing = None;
        self.tab = Tab::Schematic;
    }

    /// Returns the schematic view to auto-fit (Fit button, new document).
    fn refit(&mut self) {
        self.user_view = None;
        self.frozen_view = None;
        self.pcb.view = None;
    }

    /// Arms `part` (a subcircuit block or a MOSFET) with a stored model.
    fn start_placing_model(&mut self, part: &'static str, name: &str) {
        self.bus_tool = None;
        self.placing = Some(Placing {
            part,
            model: Some(name.to_owned()),
            rotation: 0,
        });
        self.selection = None;
        self.drag = Drag::None;
        self.tab = Tab::Schematic;
    }

    /// The symbol the placement tool shows on the cursor.
    fn placing_symbol(&self, pl: &Placing) -> Option<Symbol> {
        match &pl.model {
            Some(name) if pl.part == "subcircuit" => {
                let def = self.session.doc.schematic.subcircuits.get(name)?;
                let pins: Vec<&str> = def.pins.iter().map(String::as_str).collect();
                Some(symbol::block(&pins))
            }
            Some(name) if pl.part == "sheet" => {
                let pins = self.session.doc.schematic.sheets.get(name)?.pins();
                let side = |right: bool| -> Vec<&str> {
                    pins.iter()
                        .filter(|p| p.right == right)
                        .map(|p| p.name)
                        .collect()
                };
                Some(symbol::sheet_block(&side(false), &side(true)))
            }
            _ => crate::library::Part::find(pl.part)?.symbol_at(pl.rotation),
        }
    }

    /// Places the armed preset at grid position `at` (one undoable command).
    fn place_at(&mut self, placing: Placing, (x, y): (f32, f32)) {
        let mut params = match &placing.model {
            Some(name) => json!({ "kind": placing.part, "value": name }),
            None => match crate::library::Part::find(placing.part) {
                Some(part) => part.params(),
                None => return,
            },
        };
        if let Some(o) = params.as_object_mut() {
            o.insert("x".into(), json!(x));
            o.insert("y".into(), json!(y));
            o.insert("rotation".into(), json!(placing.rotation));
            // Each new net label gets a name no net has yet (rename it in
            // the inspector to join another net).
            if o.get("kind").and_then(Value::as_str) == Some("net_label")
                || o.get("kind").and_then(Value::as_str) == Some("sheet_port")
            {
                o.insert("value".into(), json!(free_label_name(self.sch())));
            }
            // An entry put on a bus takes the bus's next line.
            if placing.part == "bus_entry"
                && let Some(line) = self.line_for_entry((x, y), placing.rotation)
            {
                o.insert("value".into(), json!(line));
            }
        }
        if let Some(v) = self.exec("schematic.add_component", params)
            && let Some(r) = v.get("ref").and_then(Value::as_str)
        {
            self.selection = Some(Selection::Component(r.to_owned()));
        }
    }

    /// Part library: categories, search and a symbol preview.
    fn library(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        {
            {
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
                    ui.label(egui::RichText::new(self.t("lib.no_match")).color(pal.text_dim));
                }
                let mut place = None;
                let mut place_model: Option<(&'static str, String)> = None;
                let mut open_model = false;
                let query = self.lib_query.to_lowercase();
                let subcircuits: Vec<(String, usize)> = self
                    .session
                    .doc
                    .schematic
                    .subcircuits
                    .iter()
                    .filter(|(n, _)| {
                        query
                            .split_whitespace()
                            .all(|w| n.contains(w) || "subckt subcircuit spice model".contains(w))
                    })
                    .map(|(n, d)| (n.clone(), d.pins.len()))
                    .collect();
                let mosfets: Vec<(String, bool)> = self
                    .session
                    .doc
                    .schematic
                    .mos_models
                    .iter()
                    .filter(|(n, _)| {
                        query.split_whitespace().all(|w| {
                            n.contains(w) || "mosfet nmos pmos spice model bsim".contains(w)
                        })
                    })
                    .map(|(n, d)| (n.clone(), d.p_channel))
                    .collect();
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
                                    .strong()
                                    .color(pal.text_dim),
                            );
                            for (p, name) in in_cat {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(16.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    icons::paint(ui.painter(), r, p.icon, pal.text);

                                    let armed = self
                                        .placing
                                        .as_ref()
                                        .is_some_and(|x| x.part == p.id && x.model.is_none());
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
                        self.sheet_library(ui, &query);
                        // The document's own subcircuit and MOSFET models,
                        // and a way to add one.
                        ui.label(
                            egui::RichText::new(self.t("lib.cat.subcircuits"))
                                .small()
                                .strong()
                                .color(pal.text_dim),
                        );
                        for (name, pins) in &subcircuits {
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                                icons::paint(ui.painter(), r, Icon::Subcircuit, pal.text);
                                let armed = self.placing.as_ref().is_some_and(|x| {
                                    x.part == "subcircuit" && x.model.as_ref() == Some(name)
                                });
                                let text = self.tr.tf(
                                    "lib.subckt.entry",
                                    &[("name", name), ("pins", &pins.to_string())],
                                );
                                if ui
                                    .selectable_label(armed, text)
                                    .on_hover_text(self.t("lib.place_hint"))
                                    .clicked()
                                {
                                    place_model = Some(("subcircuit", name.clone()));
                                }
                            });
                        }
                        for (name, p_channel) in &mosfets {
                            let (part, icon, channel) = if *p_channel {
                                ("pmos4", Icon::Pmos, "PMOS")
                            } else {
                                ("nmos4", Icon::Nmos, "NMOS")
                            };
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                                icons::paint(ui.painter(), r, icon, pal.text);
                                let armed = self.placing.as_ref().is_some_and(|x| {
                                    x.part == part && x.model.as_ref() == Some(name)
                                });
                                if ui
                                    .selectable_label(armed, format!("{name} ({channel})"))
                                    .on_hover_text(self.t("lib.place_hint"))
                                    .clicked()
                                {
                                    place_model = Some((part, name.clone()));
                                }
                            });
                        }
                        if ui.button(self.t("lib.subckt.add")).clicked() {
                            open_model = true;
                        }
                    });
                if let Some((part, name)) = place_model {
                    self.start_placing_model(part, &name);
                }
                if open_model {
                    self.open_subckt_form(None, false);
                }
                if let Some(id) = current
                    && let Some(part) = crate::library::Part::find(id)
                {
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 90.0),
                        egui::Sense::hover(),
                    );
                    preview_symbol(ui.painter(), pal, r, part);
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
            }
        }
    }

    /// Property editor for the selected component or wire.
    fn inspector(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let sel = self.selection.clone();
        match sel {
            None => {
                ui.label(egui::RichText::new(self.t("inspector.none")).color(pal.text_dim));
                self.sheet_inspector(ui);
            }
            Some(Selection::Wire(a, b)) => {
                ui.label(self.tr.tf(
                    "inspector.wire",
                    &[("a", &a.to_string()), ("b", &b.to_string())],
                ));
                // Buses wired together have their own names; any other wire
                // has its net's name, editable (behavioural sources read
                // nets by name).
                let bus = self.bus_wire_inspector(ui, &a, &b);
                let key = format!("{a} {b}");
                if self.edit.for_ref != key || self.edit.revision != self.session.revision {
                    let name = self
                        .sch()
                        .nets()
                        .into_iter()
                        .find(|n| n.pins.contains(&a))
                        .map(|n| n.name)
                        .unwrap_or_default();
                    self.edit = EditBuffer {
                        for_ref: key,
                        revision: self.session.revision,
                        value: name,
                        params: Default::default(),
                    };
                }
                let label = self.t("inspector.net_name");
                let help = self.t("inspector.net_name_help");
                if !bus {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.edit.value)
                                    .desired_width(110.0),
                            )
                            .on_hover_text(help);
                        if resp.lost_focus() {
                            let text = self.edit.value.trim().to_owned();
                            let current = self
                                .sch()
                                .nets()
                                .into_iter()
                                .find(|n| n.pins.contains(&a))
                                .map(|n| n.name)
                                .unwrap_or_default();
                            if text != current {
                                let net = if text.is_empty() {
                                    Value::Null
                                } else {
                                    json!(text)
                                };
                                self.exec(
                                    "schematic.label_wire",
                                    json!({ "a": a.to_string(), "b": b.to_string(), "net": net }),
                                );
                                self.edit.revision = u64::MAX;
                            }
                        }
                    });
                }
                // What the simulation calls it, where that is another name.
                let sim = self
                    .sheets
                    .nets
                    .iter()
                    .find(|n| n.net.pins.contains(&a))
                    .filter(|n| n.sim.as_ref() != Some(&n.net.name))
                    .and_then(|n| n.sim.clone());
                if let Some(name) = sim {
                    ui.label(
                        egui::RichText::new(self.tr.tf("sheets.sim_name", &[("name", &name)]))
                            .small()
                            .color(pal.text_dim),
                    );
                }
                let corners = find_wire(self.sch(), &a, &b).map_or(0, |k| k.corners.len());
                ui.label(
                    self.tr
                        .tf("wire.corners", &[("count", &corners.to_string())]),
                )
                .on_hover_text(self.t("wire.corners_help"));
                ui.horizontal_wrapped(|ui| {
                    if corners > 0 && ui.button(self.t("wire.clear_corners")).clicked() {
                        self.exec(
                            "schematic.set_wire_corners",
                            json!({ "a": a.to_string(), "b": b.to_string(), "corners": [] }),
                        );
                    }
                    if ui.button(self.t("inspector.delete_wire")).clicked() {
                        self.delete_selection();
                    }
                });
            }
            Some(Selection::Many(set)) => {
                ui.label(
                    egui::RichText::new(
                        self.tr
                            .tf("inspector.many", &[("count", &set.len().to_string())]),
                    )
                    .strong(),
                );
                let mut names: Vec<&str> = set.iter().map(String::as_str).take(24).collect();
                if set.len() > names.len() {
                    names.push("…");
                }
                ui.label(egui::RichText::new(names.join(", ")).color(pal.text_dim));
                ui.label(
                    egui::RichText::new(self.t("inspector.many_help"))
                        .small()
                        .color(pal.text_dim),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button(self.t("tool.rotate")).clicked() {
                        self.rotate_selection();
                    }
                    if ui.button(self.t("edit.copy")).clicked() {
                        self.copy_selection(ui.ctx());
                    }
                    if ui.button(self.t("edit.duplicate")).clicked() {
                        self.duplicate_selection();
                    }
                    if ui
                        .button(self.t("sheets.make"))
                        .on_hover_text(self.t("sheets.make_help"))
                        .clicked()
                    {
                        self.make_sheet_form();
                    }
                    if ui.button(self.t("menu.delete")).clicked() {
                        self.delete_selection();
                    }
                });
            }
            Some(Selection::Component(r)) => {
                let Some(c) = self.inspected(&r) else {
                    self.selection = None;
                    return;
                };
                if self.edit.for_ref != r || self.edit.revision != self.session.revision {
                    self.edit = EditBuffer {
                        for_ref: r.clone(),
                        revision: self.session.revision,
                        value: c.value.clone().unwrap_or_default(),
                        params: c
                            .params
                            .iter()
                            .map(|(k, v)| (k.clone(), format_si(*v)))
                            .collect(),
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
                self.scope_rows(ui, &r);
                let mut edit_model = None;
                let mut footprint_pick: Option<String> = None;
                egui::Grid::new("inspector").num_columns(2).show(ui, |ui| {
                    if c.kind == cc_doc::ComponentKind::Subcircuit {
                        let sch = self.sch();
                        let current = c.value.clone().unwrap_or_default();
                        let pins = sch.pins_of(&c).join(", ");
                        // Other stored definitions with the same pins.
                        let same: Vec<String> = sch
                            .subcircuits
                            .iter()
                            .filter(|(_, d)| d.pins.join(", ") == pins)
                            .map(|(n, _)| n.clone())
                            .collect();
                        let mut pick = current.clone();
                        ui.label(self.t("inspector.subckt_model"));
                        egui::ComboBox::from_id_salt("subckt_model")
                            .selected_text(&current)
                            .show_ui(ui, |ui| {
                                for n in &same {
                                    ui.selectable_value(&mut pick, n.clone(), n);
                                }
                            });
                        ui.end_row();
                        ui.label(self.t("inspector.subckt_pins"));
                        ui.label(egui::RichText::new(pins).monospace());
                        ui.end_row();
                        // The definition's parameters: a value set on this
                        // block, or (empty field) the model's default.
                        let defs = sch
                            .subcircuits
                            .get(&current)
                            .map(|d| d.params.clone())
                            .unwrap_or_default();
                        let mut set = None;
                        for p in &defs {
                            ui.label(egui::RichText::new(&p.name).monospace());
                            let text = self.edit.params.entry(p.name.clone()).or_default();
                            let hint = self
                                .tr
                                .tf("inspector.subckt_default", &[("value", &p.default)]);
                            let resp = ui.add(
                                egui::TextEdit::singleline(text)
                                    .hint_text(hint)
                                    .desired_width(120.0),
                            );
                            let was = c.params.get(&p.name).map(|v| format_si(*v));
                            if resp.lost_focus() && Some(text.trim()) != was.as_deref() {
                                set = Some((p.name.clone(), text.trim().to_owned()));
                            }
                            ui.end_row();
                        }
                        if let Some((name, text)) = set {
                            let value = if text.is_empty() {
                                Some(Value::Null)
                            } else {
                                cc_math_parse(&text).map(|v| json!(v))
                            };
                            match value {
                                Some(v) => {
                                    self.exec(
                                        "schematic.set_value",
                                        json!({ "ref": r, "params": { name: v } }),
                                    );
                                }
                                None => {
                                    let msg = self
                                        .tr
                                        .tf("inspector.subckt_bad_value", &[("value", &text)]);
                                    self.log.push(LogLine {
                                        hint: false,
                                        ok: false,
                                        text: msg,
                                    });
                                    self.edit.revision = u64::MAX;
                                }
                            }
                        }
                        if pick != current {
                            self.exec("schematic.set_value", json!({ "ref": r, "value": pick }));
                        }
                        edit_model = Some(current);
                    } else if c.kind == cc_doc::ComponentKind::Sheet {
                        // Which sheet the block opens.
                        let current = c.value.clone().unwrap_or_default();
                        let mut pick = current.clone();
                        ui.label(self.t("sheet.sheet"));
                        egui::ComboBox::from_id_salt("block_sheet")
                            .selected_text(&current)
                            .show_ui(ui, |ui| {
                                for n in self.session.doc.schematic.sheets.keys() {
                                    ui.selectable_value(&mut pick, n.clone(), n);
                                }
                            });
                        ui.end_row();
                        if pick != current {
                            self.exec("schematic.set_value", json!({ "ref": r, "value": pick }));
                        }
                    } else if c.kind.is_mosfet() {
                        // The part's own parameters or a stored model of
                        // its channel.
                        let sch = self.sch();
                        let models: Vec<String> = sch
                            .mos_models
                            .iter()
                            .filter(|(_, d)| d.p_channel == c.kind.is_p_channel())
                            .map(|(n, _)| n.clone())
                            .collect();
                        if c.value.is_some() || !models.is_empty() {
                            let own = self.t("inspector.own_params");
                            let mut pick = c.value.clone();
                            ui.label(self.t("inspector.subckt_model"));
                            egui::ComboBox::from_id_salt("mosfet_model")
                                .selected_text(c.value.clone().unwrap_or_else(|| own.clone()))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut pick, None, own);
                                    for n in models {
                                        ui.selectable_value(&mut pick, Some(n.clone()), n);
                                    }
                                });
                            ui.end_row();
                            if pick != c.value {
                                // Parameters the choice does not take go.
                                let model = pick.as_ref().map(|n| self.sch().mos_models.get(n));
                                let takes = model.map_or(c.kind.param_names(), |m| {
                                    m.map_or(&[], cc_doc::MosModelDef::size_params)
                                });
                                let gone: serde_json::Map<String, Value> = c
                                    .params
                                    .keys()
                                    .filter(|k| !takes.contains(&k.as_str()))
                                    .map(|k| (k.clone(), Value::Null))
                                    .collect();
                                self.exec(
                                    "schematic.set_value",
                                    json!({
                                        "ref": r,
                                        "value": pick.unwrap_or_default(),
                                        "params": gone,
                                    }),
                                );
                            }
                        }
                        edit_model = c.value.clone();
                    } else if c.kind == cc_doc::ComponentKind::Bus {
                        self.bus_rows(ui, &c);
                    } else if let lines = self.entry_lines(&c)
                        && !lines.is_empty()
                    {
                        self.entry_row(ui, &c, &lines);
                    } else if c.kind.names_net() {
                        // A power port or net label: its value is a net name.
                        // A sheet port's is the name of the block's pin.
                        let port = c.kind == cc_doc::ComponentKind::SheetPort;
                        let (label, help) = if port {
                            ("sheets.pin_name", "sheets.port_hint")
                        } else {
                            ("field.net_name", "inspector.port_name_help")
                        };
                        ui.label(self.t(label));
                        let help = self.t(help);
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.edit.value)
                                    .desired_width(120.0),
                            )
                            .on_hover_text(help);
                        if resp.lost_focus()
                            && self.edit.value != c.value.clone().unwrap_or_default()
                        {
                            let v = self.edit.value.trim().to_owned();
                            self.exec("schematic.set_value", json!({ "ref": r, "value": v }));
                        }
                        ui.end_row();
                    } else if c.kind.has_expression() {
                        // A behavioural source: its value is a formula.
                        ui.label(self.t("field.expression"));
                        let (hint, help) = (
                            self.t("inspector.expression_hint"),
                            self.t("inspector.expression_help"),
                        );
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.edit.value)
                                .desired_width(170.0)
                                .hint_text(hint),
                        );
                        let resp = resp.on_hover_text(help);
                        if resp.lost_focus()
                            && self.edit.value != c.value.clone().unwrap_or_default()
                        {
                            let v = self.edit.value.clone();
                            self.exec("schematic.set_value", json!({ "ref": r, "value": v }));
                        }
                        ui.end_row();
                    } else if c.kind.names_type() {
                        ui.label(self.t("field.type"));
                        let known = cc_engine::opamp::type_of(c.value.as_deref());
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.edit.value)
                                    .desired_width(80.0),
                            );
                            let mut pick = resp
                                .lost_focus()
                                .then(|| self.edit.value.trim().to_owned())
                                .filter(|v| Some(v.as_str()) != c.value.as_deref());
                            egui::ComboBox::from_id_salt("opamp_type")
                                .selected_text("")
                                .width(24.0)
                                .show_ui(ui, |ui| {
                                    for t in &cc_engine::opamp::TYPES {
                                        let on = known.is_some_and(|k| k.name == t.name);
                                        if ui.selectable_label(on, t.name).clicked() {
                                            pick = Some(t.name.to_owned());
                                        }
                                    }
                                });
                            if let Some(v) = pick.filter(|v| !v.is_empty()) {
                                self.exec("schematic.set_value", json!({ "ref": r, "value": v }));
                            }
                        });
                        ui.end_row();
                        if known.is_none() {
                            ui.label("");
                            ui.label(
                                egui::RichText::new(self.t("inspector.type_unknown"))
                                    .small()
                                    .color(pal.text_dim),
                            );
                            ui.end_row();
                        }
                    } else if c.kind.needs_value() || (c.kind.is_source() && c.source.is_none()) {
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
                                    text: self.tr.explain(&e.to_string()),
                                }),
                            }
                        }
                    }
                    let model = self.sch().mos_model_of(&c);
                    let accepted = model.map_or(c.kind.param_names(), |m| m.size_params());
                    // What a BSIM4 transistor works out from its layout.
                    let from_layout: &[&str] = match model {
                        Some(m) if m.level == 54 => &["ad", "as", "pd", "ps", "nrd", "nrs"],
                        _ => &[],
                    };
                    let essential = essential_params(c.kind, model.is_some());
                    let long = essential.is_some();
                    for name in accepted {
                        if !self.all_params && essential.is_some_and(|e| !e.contains(name)) {
                            continue;
                        }
                        let current = c.params.get(*name).copied();
                        // Shown default: what the simulation uses when unset.
                        let unset = (current.is_none() && from_layout.contains(name))
                            .then(|| self.t("inspector.from_layout"));
                        let mut v = current
                            .or_else(|| cc_engine::component_default(&c, name))
                            .filter(|_| unset.is_none())
                            .unwrap_or(0.0);
                        let label = match (c.kind, *name) {
                            // An inductor's initial condition is a current.
                            (cc_doc::ComponentKind::Inductor, "ic") => {
                                "field.ic_current".to_owned()
                            }
                            (cc_doc::ComponentKind::OpAmpReal, "isc") => {
                                "field.isc_opamp".to_owned()
                            }
                            // A zener always breaks down: no "0 = none".
                            (cc_doc::ComponentKind::Zener, "bv") => "field.bv_zener".to_owned(),
                            // MOSFET: source resistance, bulk junctions,
                            // transistors in parallel, fingers.
                            (k, "rs" | "is" | "fc" | "m" | "nf") if k.is_mosfet() => {
                                format!("field.{name}_mos")
                            }
                            _ => format!("field.{name}"),
                        };
                        ui.label(self.t(&label));
                        let resp = si_drag_or(ui, &mut v, unset.as_deref());
                        if (resp.drag_stopped() || (resp.changed() && !resp.dragged()))
                            && Some(v) != current
                        {
                            // No breakdown voltage is written as 0.
                            let value = if *name == "bv" && v <= 0.0 {
                                Value::Null
                            } else {
                                json!(v)
                            };
                            self.exec(
                                "schematic.set_value",
                                json!({ "ref": r, "params": { *name: value } }),
                            );
                        }
                        ui.end_row();
                    }
                    if long {
                        ui.label("");
                        let text = self.t("inspector.all_params");
                        ui.checkbox(&mut self.all_params, text);
                        ui.end_row();
                    }
                    ui.label(self.t("field.position"));
                    ui.label(format!("({}, {})", c.position.0 + 0.0, c.position.1 + 0.0));
                    ui.end_row();
                    if cc_engine::pcb::can_have_footprint(c.kind) {
                        let shown = match (&c.footprint, cc_engine::pcb::footprint_name(&c)) {
                            (_, None) => self.t("inspector.footprint_none"),
                            (None, Some(n)) => {
                                self.tr.tf("inspector.footprint_default", &[("name", &n)])
                            }
                            (Some(_), Some(n)) => n,
                        };
                        ui.label(self.t("inspector.footprint"))
                            .on_hover_text(self.t("inspector.footprint_help"));
                        egui::ComboBox::from_id_salt("footprint")
                            .selected_text(shown)
                            .width(170.0)
                            .height(320.0)
                            .show_ui(ui, |ui| {
                                for (value, label) in pcb::footprint_choices(self, &c) {
                                    let on = match c.footprint.as_deref() {
                                        None => value == "default",
                                        Some(f) => f == value,
                                    };
                                    if ui.selectable_label(on, label).clicked() && !on {
                                        footprint_pick = Some(value);
                                    }
                                }
                            });
                        ui.end_row();
                    }
                    if let Some(text) = self.part_path(&r).and_then(|p| self.board_place_text(&p)) {
                        ui.label(self.t("inspector.on_board"));
                        ui.label(text);
                        ui.end_row();
                    }
                });
                if let Some(choice) = footprint_pick {
                    self.exec(
                        "schematic.set_footprint",
                        pcb::footprint_params(&r, &choice),
                    );
                }
                if let Some(name) = edit_model
                    && ui.button(self.t("inspector.subckt_edit")).clicked()
                {
                    self.open_subckt_form(Some(&name), c.kind.is_mosfet());
                }
                if c.kind == cc_doc::ComponentKind::Sheet
                    && let Some(name) = &c.value
                {
                    self.block_inspector(ui, &r, name);
                }
                if c.kind == cc_doc::ComponentKind::Bus {
                    self.bus_inspector(ui, &c);
                }
                if c.kind == cc_doc::ComponentKind::BusEntry && self.entry_lines(&c).is_empty() {
                    ui.label(
                        egui::RichText::new(self.t("bus.entry_loose"))
                            .small()
                            .color(pal.text_dim),
                    );
                }
                if c.kind.takes_program()
                    && let Some(path) = self.part_path(&r)
                {
                    self.mcu_board_inspector(ui, &path);
                }
                ui.horizontal(|ui| {
                    if ui.button(self.t("tool.rotate")).clicked() {
                        // On the board the button turns the part there.
                        let path = self.part_path(&r).unwrap_or_default();
                        match self.session.doc.board.placement(&path) {
                            Some(part) if self.tab == Tab::Pcb => {
                                let rotation = (part.rotation + 90) % 360;
                                self.exec(
                                    "pcb.place",
                                    json!({ "ref": path, "rotation": rotation }),
                                );
                            }
                            _ => self.rotate_selection(),
                        }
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
                let currents = self.scope_currents;
                let names: Vec<String> = tran
                    .signals
                    .keys()
                    .filter(|k| shows_signal(k, currents))
                    .cloned()
                    .collect();
                let groups = buses::signal_groups(self.flat(), &names);
                signal_toggles(ui, self.theme.palette(), &names, &groups, &mut self.hidden);
                let series: Vec<(String, &Vec<f64>)> = tran
                    .signals
                    .iter()
                    .filter(|(k, _)| shows_signal(k, currents) && !self.hidden.contains(*k))
                    .map(|(k, v)| (k.clone(), v))
                    .collect();
                let unit = if self.scope_currents { "A" } else { "V" };
                plot_xy(
                    ui,
                    self.theme.palette(),
                    "",
                    &tran.time,
                    &series,
                    unit,
                    &|t| si_unit(t, "s"),
                );
            }
            None => plot_xy(
                ui,
                self.theme.palette(),
                &self.t("plot.no_results"),
                &[],
                &[] as &[(String, Vec<f64>)],
                "",
                &|_| String::new(),
            ),
        }
    }

    fn dc(&mut self, ui: &mut egui::Ui) {
        let Some(dc) = &self.session.last_dc else {
            plot_xy(
                ui,
                self.theme.palette(),
                &self.t("plot.no_results"),
                &[],
                &[] as &[(String, Vec<f64>)],
                "",
                &|_| String::new(),
            );
            return;
        };
        // A parameter sweep of the distortion or of measurements holds
        // nothing else.
        let distortion = dc.signals.keys().all(|k| k.starts_with("thd("));
        let measured = |k: &String| !shows_signal(k, true) && !shows_signal(k, false);
        let results = dc.signals.keys().all(measured);
        if !results {
            ui.horizontal(|ui| {
                ui.label(self.tr.t("dc.show"));
                ui.radio_value(&mut self.dc_currents, false, self.tr.t("dc.voltages"));
                ui.radio_value(&mut self.dc_currents, true, self.tr.t("dc.currents"));
            });
        }
        let currents = self.dc_currents;
        let shows = |k: &str| results || shows_signal(k, currents);
        let names: Vec<String> = dc.signals.keys().filter(|k| shows(k)).cloned().collect();
        let groups = buses::signal_groups(self.flat(), &names);
        signal_toggles(ui, self.theme.palette(), &names, &groups, &mut self.hidden);
        let series: Vec<(String, &Vec<f64>)> = dc
            .signals
            .iter()
            .filter(|(k, _)| shows(k) && !self.hidden.contains(*k))
            .map(|(k, v)| (k.clone(), v))
            .collect();
        let x_unit = self
            .dc_form
            .source_unit(&self.session.doc)
            .unwrap_or_default();
        let source = self.dc_form.source.clone();
        let temperature = self.dc_form.is_temperature();
        plot_xy(
            ui,
            self.theme.palette(),
            "",
            &dc.sweep,
            &series,
            match (distortion, results, self.dc_currents) {
                (true, ..) => "%",
                (_, true, _) => &self.dc_unit,
                (.., true) => "A",
                _ => "V",
            },
            &|x| {
                if temperature {
                    // Degrees read better without SI prefixes (no "m°C").
                    format!("T = {} °C", trim_decimal(x))
                } else {
                    format!("{source} = {}", si_unit(x, x_unit))
                }
            },
        );
    }

    /// Sweep settings for `sim.run_dc`.
    fn dc_window(&mut self, ctx: &egui::Context) {
        if !self.dc_open {
            return;
        }
        let sources: Vec<String> = self
            .flat()
            .components
            .values()
            .filter(|c| c.kind.is_source() || c.kind == cc_doc::ComponentKind::Resistor)
            .map(|c| c.reference.clone())
            .collect();
        if !sources.contains(&self.dc_form.source)
            && !self.dc_form.is_temperature()
            && let Some(first) = sources.first()
        {
            self.dc_form.source = first.clone();
        }
        let temp_label = self.t("dc.temperature");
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
                    let shown = if self.dc_form.is_temperature() {
                        temp_label.clone()
                    } else {
                        self.dc_form.source.clone()
                    };
                    egui::ComboBox::from_id_salt("dc_source")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for s in &sources {
                                ui.selectable_value(&mut self.dc_form.source, s.clone(), s);
                            }
                            ui.selectable_value(
                                &mut self.dc_form.source,
                                cc_engine::TEMP_SWEEP.to_owned(),
                                &temp_label,
                            );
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
            let f = &self.dc_form;
            let params = json!({ "source": f.source, "start": f.start, "stop": f.stop,
                                 "step": f.step, "temp": self.temp_c });
            self.simulate("sim.run_dc", params, Then::Dc);
        }
        if !open {
            self.dc_open = false;
        }
    }

    /// Parameter sweep (`sim.step`): one analysis per value of a part.
    fn step_window(&mut self, ctx: &egui::Context) {
        if !self.step_open {
            return;
        }
        use cc_doc::ComponentKind as K;
        let doc = self.flat();
        let parts: Vec<(String, &'static str)> = doc
            .components
            .values()
            .filter(|c| {
                matches!(
                    c.kind,
                    K::Resistor | K::Capacitor | K::Inductor | K::Vcvs | K::Vccs
                )
            })
            .map(|c| (c.reference.clone(), step_unit(c.kind)))
            .chain(doc.components.values().flat_map(|c| {
                let unit = source_kind_unit(c.kind);
                let fields = c.source.as_ref().map_or(&[][..], stepped_fields);
                fields.iter().map(move |f| {
                    let unit = if *f == "freq" { "Hz" } else { unit };
                    (format!("{}.{f}", c.reference), unit)
                })
            }))
            .collect();
        let mut signals = self.voltage_signals();
        signals.extend(
            doc.components
                .values()
                .filter(|c| !c.kind.is_net_symbol() && c.kind != K::Subcircuit)
                .map(|c| format!("i({})", c.reference.to_ascii_lowercase())),
        );
        let names = self.measure_names();
        if self.step_form.analysis == StepAnalysis::Measure {
            if names.is_empty() {
                self.step_form.analysis = StepAnalysis::Tran;
            } else {
                signals.clone_from(&names);
            }
        }
        let temperature = cc_engine::TEMP_SWEEP.to_owned();
        if !parts.iter().any(|(r, _)| *r == self.step_form.target)
            && self.step_form.target != temperature
            && let Some((first, _)) = parts.first()
        {
            self.step_form.target = first.clone();
        }
        if !signals.contains(&self.step_form.signal)
            && let Some(first) = signals.first()
        {
            self.step_form.signal = first.clone();
        }
        let temp_label = self.t("dc.temperature");
        let mut open = true;
        let mut run = false;
        let error = self.pal().error;
        egui::Window::new(self.t("step.title"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let f = &mut self.step_form;
                egui::Grid::new("step_form").num_columns(2).show(ui, |ui| {
                    ui.label(self.tr.t("step.target"));
                    // `V1.amplitude` with the field's name in the UI language.
                    let named = |r: &str| match r.rsplit_once('.') {
                        Some((part, field)) if STEPPED_FIELDS.contains(&field) => {
                            format!("{part}: {}", self.tr.t(&format!("field.{field}")))
                        }
                        _ => r.to_owned(),
                    };
                    let shown = if f.target == temperature {
                        temp_label.clone()
                    } else {
                        named(&f.target)
                    };
                    egui::ComboBox::from_id_salt("step_target")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (r, unit) in &parts {
                                // The frequency's name has its unit.
                                let text = if unit.is_empty() || *unit == "Hz" {
                                    named(r)
                                } else {
                                    format!("{} ({unit})", named(r))
                                };
                                ui.selectable_value(&mut f.target, r.clone(), text);
                            }
                            ui.selectable_value(&mut f.target, temperature.clone(), &temp_label);
                        });
                    ui.end_row();
                    ui.label(self.tr.t("step.values"));
                    ui.add(egui::TextEdit::singleline(&mut f.values).desired_width(200.0))
                        .on_hover_text(self.tr.t("step.values_hint"));
                    ui.end_row();
                    ui.label(self.tr.t("step.analysis"));
                    ui.vertical(|ui| {
                        for (a, key) in [
                            (StepAnalysis::Tran, "step.tran"),
                            (StepAnalysis::Ac, "step.ac"),
                            (StepAnalysis::Op, "step.op"),
                            (StepAnalysis::Dc, "step.dc"),
                            (StepAnalysis::Fourier, "step.fourier"),
                        ] {
                            ui.radio_value(&mut f.analysis, a, self.tr.t(key));
                        }
                        ui.add_enabled_ui(!names.is_empty(), |ui| {
                            ui.radio_value(
                                &mut f.analysis,
                                StepAnalysis::Measure,
                                self.tr.t("step.measure"),
                            )
                            .on_disabled_hover_text(self.tr.t("step.no_script"));
                        });
                    });
                    ui.end_row();
                    let scripted = f.analysis == StepAnalysis::Measure;
                    let key = if scripted {
                        "mc.measure"
                    } else {
                        "step.signal"
                    };
                    ui.label(self.tr.t(key));
                    egui::ComboBox::from_id_salt("step_signal")
                        .selected_text(f.signal.clone())
                        .show_ui(ui, |ui| {
                            for sig in &signals {
                                ui.selectable_value(&mut f.signal, sig.clone(), sig);
                            }
                        });
                    ui.end_row();
                });
                if let Some(problem) = &f.problem {
                    ui.colored_label(error, problem);
                }
                run = ui.button(self.tr.t("step.run")).clicked();
            });
        if run {
            self.run_step();
        }
        if !open {
            self.step_open = false;
        }
    }

    fn run_step(&mut self) {
        let f = self.step_form.clone();
        let values = match step_values(&f.values) {
            Ok(v) if !v.is_empty() && v.len() <= 32 => v,
            Ok(_) => {
                self.step_form.problem = Some(self.t("step.count"));
                return;
            }
            Err(word) => {
                self.step_form.problem = Some(self.tr.tf("step.bad_value", &[("text", &word)]));
                return;
            }
        };
        self.step_form.problem = None;
        let temperature = f.target == cc_engine::TEMP_SWEEP;
        let mut params = match f.analysis {
            StepAnalysis::Tran => {
                json!({ "tstop": self.tstop_s, "max_points": 4000, "uic": self.uic })
            }
            StepAnalysis::Ac => json!({ "fstart": 1.0, "fstop": 1e6, "points": 50 }),
            StepAnalysis::Op | StepAnalysis::Measure => json!({}),
            StepAnalysis::Dc => json!({ "source": self.dc_form.source, "start": self.dc_form.start,
                                        "stop": self.dc_form.stop, "step": self.dc_form.step }),
            // Without a frequency each step takes that of the sources.
            StepAnalysis::Fourier => json!({ "harmonics": 9 }),
        };
        if !temperature && let Some(map) = params.as_object_mut() {
            map.insert("temp".into(), json!(self.temp_c));
        }
        let analysis = stats::command_of(f.analysis);
        let mut call = json!({ "ref": f.target, "values": values, "analysis": analysis,
                               "params": params, "signals": [f.signal] });
        if let Some((part, wave)) = wave_target(self.flat(), &f.target)
            && let Some(map) = call.as_object_mut()
        {
            map.insert("ref".into(), json!(part));
            map.insert("param".into(), json!(wave));
        }
        self.simulate("sim.step", call, Then::Step(f));
    }

    /// Loads a teaching example and runs its suggested analysis.
    fn open_example(&mut self, name: &str) {
        self.stop_live();
        self.selection = None;
        self.refit();
        self.hidden.clear();
        self.seen_inner.clear();
        self.board_reports.clear();
        let Some(out) = self.exec("document.load_example", json!({ "name": name })) else {
            return;
        };
        self.doc_path = None;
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
        // Examples say which quantity tells their story.
        let view = out
            .pointer("/suggested_analysis/view")
            .and_then(Value::as_str)
            .map(|v| v == "currents");
        let first: Vec<String> = out
            .pointer("/suggested_analysis/signals")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        // A deck's `.temp` comes with its analysis; examples run at 27 °C.
        self.temp_c = params
            .get("temp")
            .and_then(Value::as_f64)
            .unwrap_or(cc_engine::DEFAULT_TEMP_C);
        let then = Then::Suggested {
            currents: view,
            first,
        };
        match cmd.as_str() {
            "sim.run_noise" => self.suggested_noise(params),
            "sim.run_fourier" => self.suggested_fourier(params),
            "sim.measure" => self.show_measure(params),
            "sim.monte_carlo" => self.suggested_monte_carlo(params),
            "sim.run_tran" => {
                if let Some(t) = params.get("tstop").and_then(Value::as_f64) {
                    self.tstop_s = t;
                }
                self.uic = params.get("uic").and_then(Value::as_bool).unwrap_or(false);
                self.simulate(&cmd, params, then);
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
                self.simulate(&cmd, params, then);
            }
            _ if cc_engine::job::runs_aside(&cmd) => self.simulate(&cmd, params, then),
            _ => {
                if self.exec(&cmd, params).is_some() {
                    self.tab = Tab::Schematic;
                }
            }
        }
    }

    fn bode(&mut self, ui: &mut egui::Ui) {
        match &self.session.last_ac {
            Some(ac) => {
                let xs: Vec<f64> = ac.freq.iter().map(|f| f.log10()).collect();
                let mut series: Vec<(String, Vec<f64>)> = ac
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
                // A net without any small signal (a supply rail) would only
                // squeeze the other curves; keep it if there are no others.
                let silent = |v: &[f64]| v.iter().all(|db| *db <= -399.0);
                if series.iter().any(|(_, v)| !silent(v)) {
                    series.retain(|(_, v)| !silent(v));
                }
                let names: Vec<String> = series.iter().map(|(k, _)| k.clone()).collect();
                let groups = buses::signal_groups(self.flat(), &names);
                signal_toggles(ui, self.theme.palette(), &names, &groups, &mut self.hidden);
                series.retain(|(k, _)| !self.hidden.contains(k));
                plot_xy(ui, self.theme.palette(), "", &xs, &series, "dB", &|x| {
                    si_unit(10f64.powf(x), "Hz")
                });
            }
            None => plot_xy(
                ui,
                self.theme.palette(),
                &self.t("plot.no_results"),
                &[],
                &[] as &[(String, Vec<f64>)],
                "",
                &|_| String::new(),
            ),
        }
    }
}

impl eframe::App for CircuitCraftApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(LANG_KEY, self.tr.lang().code().to_owned());
        storage.set_string(THEME_KEY, self.theme.code().to_owned());
        storage.set_string(PATH_KEY, self.file_path.clone());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.take_upload();
        self.shortcuts(ui.ctx());
        self.live_tick(ui.ctx());
        self.mcu_tick(ui.ctx());
        self.file_window(ui.ctx());
        self.bom_window(ui.ctx());
        self.netlist_window(ui.ctx());
        self.dc_window(ui.ctx());
        self.step_window(ui.ctx());
        self.noise_window(ui.ctx());
        self.fourier_window(ui.ctx());
        self.monte_carlo_window(ui.ctx());
        self.subckt_window(ui.ctx());
        self.sheet_window(ui.ctx());
        self.about_window(ui.ctx());
        self.run_tick(ui.ctx());
        let pal = self.pal();
        let bare = |fill: Color32| egui::Frame::new().fill(fill);
        egui::Panel::top("menu")
            .frame(bare(pal.header).inner_margin(Margin::symmetric(4, 1)))
            .show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("toolbar")
            .frame(bare(pal.panel).inner_margin(Margin::symmetric(6, 3)))
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status")
            .exact_size(24.0)
            .frame(bare(pal.header).inner_margin(Margin::symmetric(8, 0)))
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::bottom("output")
            .resizable(true)
            .default_size(130.0)
            .min_size(70.0)
            .frame(bare(pal.panel))
            .show(ui, |ui| self.output_panel(ui));
        egui::Panel::left("tree")
            .resizable(true)
            .default_size(250.0)
            .frame(bare(pal.panel))
            .show(ui, |ui| {
                section(ui, pal, &self.t("lib.title"));
                padded(ui, |ui| self.library(ui));
                section(ui, pal, &self.t("tree.project"));
                egui::ScrollArea::vertical()
                    .id_salt("tree_scroll")
                    .show(ui, |ui| padded(ui, |ui| self.tree(ui)));
            });
        egui::Panel::right("props")
            .resizable(true)
            .default_size(290.0)
            .frame(bare(pal.panel))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("props_scroll")
                    .show(ui, |ui| {
                        section(ui, pal, &self.t("inspector.title"));
                        padded(ui, |ui| self.inspector(ui));
                        section(ui, pal, &self.t("agent.title"));
                        padded(ui, |ui| self.agent_panel(ui));
                    });
            });
        egui::CentralPanel::default()
            .frame(bare(pal.window))
            .show(ui, |ui| {
                self.doc_tabs(ui);
                match self.tab {
                    Tab::Schematic => {
                        self.sheet_bar(ui);
                        self.schematic(ui);
                    }
                    Tab::Scope => self.scope(ui),
                    Tab::Bode => self.bode(ui),
                    Tab::Dc => self.dc(ui),
                    Tab::Noise => self.noise(ui),
                    Tab::Fourier => self.fourier(ui),
                    Tab::Measure => self.measure(ui),
                    Tab::MonteCarlo => self.monte_carlo(ui),
                    Tab::Pcb => self.pcb(ui),
                    Tab::Mcu => self.mcu(ui),
                }
            });
    }
}

/// Title strip at the top of a docked panel section.
fn section(ui: &mut egui::Ui, pal: &Palette, title: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, pal.header);
    let line = Stroke::new(1.0, pal.border);
    p.line_segment([r.left_top(), r.right_top()], line);
    p.line_segment([r.left_bottom(), r.right_bottom()], line);
    p.text(
        r.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        pal.text,
    );
}

/// Section content with the standard inner margin.
fn padded<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, add)
        .inner
}

/// Menu entry with a shortcut hint; true when clicked.
fn menu_item(ui: &mut egui::Ui, label: String, shortcut: &str) -> bool {
    ui.add(egui::Button::new(label).shortcut_text(shortcut))
        .clicked()
}

/// One document tab (schematic, PCB, plots) in the tab strip.
fn doc_tab(
    ui: &mut egui::Ui,
    pal: &Palette,
    icon: Icon,
    name: &str,
    selected: bool,
) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, pal.text);
    let size = vec2(galley.size().x + 44.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 0.0, pal.panel);
        let side = Stroke::new(1.0, pal.border);
        p.line_segment([rect.left_bottom(), rect.left_top()], side);
        p.line_segment([rect.right_top(), rect.right_bottom()], side);
        p.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(2.0, pal.accent),
        );
    } else if resp.hovered() {
        p.rect_filled(rect, 0.0, pal.header);
    }
    let ink = if selected { pal.text } else { pal.text_dim };
    icons::paint(
        p,
        Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(14.0, 14.0)),
        icon,
        ink,
    );
    p.galley(
        pos2(rect.left() + 32.0, rect.center().y - galley.size().y * 0.5),
        galley,
        ink,
    );
    resp
}

impl CircuitCraftApp {
    fn new_document(&mut self) {
        self.stop_live();
        self.selection = None;
        if self.exec("document.new", json!({})).is_some() {
            self.doc_path = None;
        }
    }

    /// Open…: the platform's Open window (the browser's file picker on
    /// the web), or the path prompt where no window can appear.
    fn open_document(&mut self, ctx: &egui::Context) {
        if cfg!(target_arch = "wasm32") {
            self.browser_open(ctx);
        } else if let Some(picked) = self.native_dialog(FileMode::Open) {
            if let Some(path) = picked {
                self.open_path(&path);
            }
        } else {
            self.file_dialog = Some(FileMode::Open);
        }
    }

    /// Save: to the file the design came from, else as Save as….
    fn save_document(&mut self) {
        match self.doc_path.clone() {
            Some(path) if !cfg!(target_arch = "wasm32") => {
                self.save_path(&path);
            }
            _ => self.save_document_as(),
        }
    }

    /// Save as…: the platform's Save window (a download on the web), or
    /// the path prompt.
    fn save_document_as(&mut self) {
        if cfg!(target_arch = "wasm32") {
            self.browser_save();
        } else if let Some(picked) = self.native_dialog(FileMode::Save) {
            if let Some(path) = picked {
                self.save_path(&path);
            }
        } else {
            self.file_dialog = Some(FileMode::Save);
        }
    }

    /// The platform file window: `None` when none can appear here,
    /// `Some(None)` when the user cancelled.
    #[cfg(not(target_arch = "wasm32"))]
    fn native_dialog(&self, mode: FileMode) -> Option<Option<String>> {
        use crate::native_file as nf;
        if !nf::available() {
            return None;
        }
        let text = [
            "file.open",
            "file.save_as",
            "file.filter_design",
            "file.filter_spice",
            "file.filter_all",
        ]
        .map(|k| self.t(k));
        let [open_title, save_title, design, spice, all] = &text;
        let names = nf::Names {
            open_title,
            save_title,
            design,
            spice,
            all,
        };
        let start = nf::start_dir(&self.file_path);
        let picked = match mode {
            FileMode::Open => nf::open(&names, start.as_deref()),
            FileMode::Save => nf::save(&names, start.as_deref(), &nf::file_name(&self.file_path)),
            // Exports open their own windows (see `export_pdf`).
            FileMode::ExportPdf
            | FileMode::SaveCsv
            | FileMode::SaveNetlist
            | FileMode::ExportFab
            | FileMode::ExportIpc
            | FileMode::OpenHex => None,
        };
        Some(picked.map(|p| p.to_string_lossy().into_owned()))
    }

    #[cfg(target_arch = "wasm32")]
    fn native_dialog(&self, _mode: FileMode) -> Option<Option<String>> {
        None
    }

    /// Parameters every printed output shares: captions in the UI
    /// language, sources listed when the parts list window asks for them.
    fn print_params(&self) -> Value {
        let sources = self.bom.as_ref().is_some_and(|b| b.sources);
        json!({ "lang": self.tr.lang().code(), "include_sources": sources })
    }

    fn log_line(&mut self, ok: bool, text: String) {
        self.log.push(LogLine {
            hint: false,
            ok,
            text,
        });
    }

    /// Export PDF…: the platform's Save window (a download on the web), or
    /// the path prompt.
    fn export_pdf(&mut self) {
        if cfg!(target_arch = "wasm32") {
            self.download_pdf();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::native_file as nf;
            let name = nf::export_name(&self.file_path, "pdf");
            if nf::available() {
                let start = nf::start_dir(&self.file_path);
                let picked = nf::save_export(
                    &self.t("file.export_pdf"),
                    &self.t("file.filter_pdf"),
                    "pdf",
                    start.as_deref(),
                    &name,
                );
                if let Some(path) = picked {
                    self.pdf_to(&path.to_string_lossy());
                }
            } else {
                self.export_path = name;
                self.file_dialog = Some(FileMode::ExportPdf);
            }
        }
    }

    /// `document.export_pdf` to a file; returns whether it was written.
    fn pdf_to(&mut self, path: &str) -> bool {
        let mut params = self.print_params();
        set_field(&mut params, "path", json!(path));
        let Some(out) = self.exec("document.export_pdf", params) else {
            return false;
        };
        let pages = field(&out, "pages").as_u64().unwrap_or(0).to_string();
        let text = self
            .tr
            .tf("file.pdf_saved", &[("path", path), ("pages", &pages)]);
        self.log_line(true, text);
        true
    }

    /// The PDF as a browser download.
    fn download_pdf(&mut self) {
        let Some(out) = self.exec("document.export_pdf", self.print_params()) else {
            return;
        };
        let pages = field(&out, "pages").as_u64().unwrap_or(0).to_string();
        let result = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD
                .decode(field(&out, "data_base64").as_str().unwrap_or_default())
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    let name = crate::web_file::download_name_with(&self.file_path, "pdf");
                    #[cfg(target_arch = "wasm32")]
                    let r = crate::web_file::download_bytes(&name, &bytes, "application/pdf");
                    #[cfg(not(target_arch = "wasm32"))]
                    let r: Result<(), String> = {
                        let _ = (name, bytes);
                        Ok(())
                    };
                    r
                })
        };
        let line = match result {
            Ok(()) => (
                true,
                self.tr.tf("file.pdf_downloaded", &[("pages", &pages)]),
            ),
            Err(e) => (false, self.file_failed(&e)),
        };
        self.log_line(line.0, line.1);
    }

    /// Fabrication files (Gerber)…: the board's Gerber and drill files in
    /// a ZIP, through the platform's Save window, the path prompt, or a
    /// download on the web.
    fn export_fab(&mut self) {
        if cfg!(target_arch = "wasm32") {
            self.download_fab();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::native_file as nf;
            let name = gerber_name(nf::export_name(&self.file_path, "zip"));
            if nf::available() {
                let start = nf::start_dir(&self.file_path);
                let picked = nf::save_export(
                    &self.t("file.export_fab"),
                    &self.t("file.filter_zip"),
                    "zip",
                    start.as_deref(),
                    &name,
                );
                if let Some(path) = picked {
                    self.fab_to(&path.to_string_lossy());
                }
            } else {
                self.export_path = name;
                self.file_dialog = Some(FileMode::ExportFab);
            }
        }
    }

    /// `pcb.export_fab` to a file; returns whether it was written.
    fn fab_to(&mut self, path: &str) -> bool {
        let Some(out) = self.exec("pcb.export_fab", json!({ "path": path })) else {
            return false;
        };
        let files = field(&out, "files").as_array().map_or(0, Vec::len);
        let text = self.tr.tf(
            "file.fab_saved",
            &[("path", path), ("files", &files.to_string())],
        );
        self.log_line(true, text);
        self.fab_warnings(&out);
        true
    }

    /// The fabrication ZIP as a browser download.
    fn download_fab(&mut self) {
        let Some(out) = self.exec("pcb.export_fab", json!({})) else {
            return;
        };
        let files = field(&out, "files").as_array().map_or(0, Vec::len);
        let result = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD
                .decode(field(&out, "data_base64").as_str().unwrap_or_default())
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    let name =
                        gerber_name(crate::web_file::download_name_with(&self.file_path, "zip"));
                    #[cfg(target_arch = "wasm32")]
                    let r = crate::web_file::download_bytes(&name, &bytes, "application/zip");
                    #[cfg(not(target_arch = "wasm32"))]
                    let r: Result<(), String> = {
                        let _ = (name, bytes);
                        Ok(())
                    };
                    r
                })
        };
        let line = match result {
            Ok(()) => (
                true,
                self.tr
                    .tf("file.fab_downloaded", &[("files", &files.to_string())]),
            ),
            Err(e) => (false, self.file_failed(&e)),
        };
        self.log_line(line.0, line.1);
        self.fab_warnings(&out);
    }

    /// Unrouted connections and rule violations at export time.
    fn fab_warnings(&mut self, out: &Value) {
        let n = |k: &str| field(out, k).as_u64().unwrap_or(0);
        if n("unrouted") > 0 {
            let text = self.tr.tf(
                "file.fab_unrouted",
                &[("count", &n("unrouted").to_string())],
            );
            self.log_line(false, text);
        }
        if n("violations") > 0 {
            let text = self.tr.tf(
                "file.fab_violations",
                &[("count", &n("violations").to_string())],
            );
            self.log_line(false, text);
        }
    }

    /// Print…: the PDF opens in the system viewer, which prints (on the
    /// web it is downloaded).
    fn print(&mut self) {
        if cfg!(target_arch = "wasm32") {
            self.download_pdf();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::native_file as nf;
            let path = nf::print_path(&self.session.doc.title);
            let shown = path.to_string_lossy().into_owned();
            let mut params = self.print_params();
            set_field(&mut params, "path", json!(shown));
            let Some(out) = self.exec("document.export_pdf", params) else {
                return;
            };
            let sheet = field(&out, "sheet").as_str().unwrap_or_default().to_owned();
            let line = match nf::open_in_viewer(&path) {
                Ok(()) => (
                    true,
                    self.tr
                        .tf("file.print_opened", &[("path", &shown), ("sheet", &sheet)]),
                ),
                Err(e) => (
                    false,
                    self.tr.tf(
                        "file.print_no_viewer",
                        &[("path", &shown), ("message", &self.tr.explain(&e))],
                    ),
                ),
            };
            self.log_line(line.0, line.1);
        }
    }

    fn open_bom(&mut self) {
        self.bom = Some(BomWindow {
            sources: false,
            revision: u64::MAX,
            data: Value::Null,
        });
    }

    /// `design.bom` parameters for the window's settings.
    fn bom_params(&self, sources: bool) -> Value {
        let sep = if self.tr.lang() == cc_i18n::Lang::Tr {
            ";"
        } else {
            ","
        };
        json!({ "lang": self.tr.lang().code(), "include_sources": sources, "separator": sep })
    }

    /// Save as CSV…: the platform's Save window (a download on the web),
    /// or the path prompt.
    fn save_bom_csv(&mut self) {
        let sources = self.bom.as_ref().is_some_and(|b| b.sources);
        if cfg!(target_arch = "wasm32") {
            let Some(out) = self.exec("design.bom", self.bom_params(sources)) else {
                return;
            };
            // A byte order mark tells spreadsheets the file is UTF-8.
            let csv = format!(
                "\u{FEFF}{}",
                field(&out, "csv").as_str().unwrap_or_default()
            );
            let name = crate::web_file::download_name_with(&self.file_path, "csv");
            #[cfg(target_arch = "wasm32")]
            let result = crate::web_file::download_text(&name, &csv, "text/csv");
            #[cfg(not(target_arch = "wasm32"))]
            let result: Result<(), String> = {
                let _ = (name, csv);
                Ok(())
            };
            let lines = field(&out, "lines").as_u64().unwrap_or(0).to_string();
            let line = match result {
                Ok(()) => (true, self.tr.tf("bom.csv_downloaded", &[("lines", &lines)])),
                Err(e) => (false, self.file_failed(&e)),
            };
            self.log_line(line.0, line.1);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::native_file as nf;
            let name = nf::export_name(&self.file_path, "csv");
            if nf::available() {
                let start = nf::start_dir(&self.file_path);
                let picked = nf::save_export(
                    &self.t("bom.save_csv"),
                    &self.t("file.filter_csv"),
                    "csv",
                    start.as_deref(),
                    &name,
                );
                if let Some(path) = picked {
                    self.csv_to(&path.to_string_lossy());
                }
            } else {
                self.export_path = name;
                self.file_dialog = Some(FileMode::SaveCsv);
            }
        }
    }

    /// `design.bom` to a CSV file; returns whether it was written.
    fn csv_to(&mut self, path: &str) -> bool {
        let sources = self.bom.as_ref().is_some_and(|b| b.sources);
        let mut params = self.bom_params(sources);
        set_field(&mut params, "path", json!(path));
        if self.exec("design.bom", params).is_none() {
            return false;
        }
        let text = self.tr.tf("bom.csv_saved", &[("path", path)]);
        self.log_line(true, text);
        true
    }

    /// The bill of materials: a table of the order lines, with CSV and PDF
    /// export.
    fn bom_window(&mut self, ctx: &egui::Context) {
        let Some(bom) = &self.bom else {
            return;
        };
        // Refresh quietly (a read-only command) when the design changed.
        if bom.revision != self.session.revision {
            let params = self.bom_params(bom.sources);
            let mut data = self
                .registry
                .call(&mut self.session, "design.bom", &params)
                .unwrap_or(Value::Null);
            for row in data
                .get_mut("rows")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if let Some(Value::String(s)) = row.get_mut("description") {
                    *s = self.tr.explain(s);
                }
            }
            if let Some(b) = self.bom.as_mut() {
                b.data = data;
                b.revision = self.session.revision;
            }
        }
        let Some(bom) = &self.bom else {
            return;
        };
        let mut sources = bom.sources;
        let data = bom.data.clone();
        let mut open = true;
        let (mut csv, mut pdf) = (false, false);
        let heads = [
            "bom.item",
            "bom.quantity",
            "bom.references",
            "bom.value",
            "bom.footprint",
            "bom.description",
            "bom.parameters",
        ]
        .map(|k| self.t(k).to_owned());
        egui::Window::new(self.t("bom.title"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 80.0))
            .collapsible(false)
            .resizable(true)
            .default_width(640.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.checkbox(&mut sources, self.t("bom.include_sources"));
                ui.label(
                    egui::RichText::new(self.t("bom.hint"))
                        .small()
                        .color(Color32::GRAY),
                );
                ui.separator();
                let rows = field(&data, "rows").as_array().cloned().unwrap_or_default();
                if rows.is_empty() {
                    ui.label(self.t("bom.empty"));
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            egui::Grid::new("bom_grid")
                                .striped(true)
                                .num_columns(heads.len())
                                .spacing(vec2(14.0, 4.0))
                                .show(ui, |ui| {
                                    for h in &heads {
                                        ui.label(egui::RichText::new(h).strong());
                                    }
                                    ui.end_row();
                                    for r in &rows {
                                        let refs: Vec<&str> = field(r, "references")
                                            .as_array()
                                            .map(|a| a.iter().filter_map(Value::as_str).collect())
                                            .unwrap_or_default();
                                        ui.label(field(r, "item").to_string());
                                        ui.label(field(r, "quantity").to_string());
                                        ui.add(egui::Label::new(refs.join(", ")).wrap());
                                        ui.label(field(r, "value").as_str().unwrap_or_default());
                                        ui.label(
                                            egui::RichText::new(
                                                field(r, "footprint").as_str().unwrap_or_default(),
                                            )
                                            .monospace(),
                                        );
                                        ui.label(
                                            field(r, "description").as_str().unwrap_or_default(),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                field(r, "parameters").as_str().unwrap_or_default(),
                                            )
                                            .small(),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    ui.separator();
                    let total = self.tr.tf(
                        "bom.total",
                        &[
                            ("lines", &field(&data, "lines").to_string()),
                            ("parts", &field(&data, "parts").to_string()),
                        ],
                    );
                    ui.label(egui::RichText::new(total).strong());
                }
                ui.horizontal(|ui| {
                    csv = ui.button(self.t("bom.save_csv")).clicked();
                    pdf = ui.button(self.t("file.export_pdf")).clicked();
                });
            });
        if let Some(b) = self.bom.as_mut()
            && b.sources != sources
        {
            b.sources = sources;
            b.revision = u64::MAX;
        }
        if !open {
            self.bom = None;
        }
        if csv {
            self.save_bom_csv();
        }
        if pdf {
            self.export_pdf();
        }
    }

    /// Operating point; the values also go to the output panel.
    fn run_op(&mut self) {
        self.simulate("sim.run_op", json!({ "temp": self.temp_c }), Then::Op);
    }

    fn show_op(&mut self) {
        if let Some(op) = &self.session.last_op {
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
            if self.temp_c != cc_engine::DEFAULT_TEMP_C {
                let at = self
                    .tr
                    .tf("sim.at_temp", &[("temp", &trim_decimal(self.temp_c))]);
                lines.insert(0, format!("({at})"));
            }
            self.log.push(LogLine {
                hint: false,
                ok: true,
                text: lines.join("   "),
            });
            self.tab = Tab::Schematic;
        }
    }

    fn run_tran(&mut self) {
        let params = json!({ "tstop": self.tstop_s, "max_points": 2, "uic": self.uic,
                             "temp": self.temp_c });
        self.simulate("sim.run_tran", params, Then::Tran);
    }

    /// Hides the inner signals of parts built from several elements (a
    /// relay's coil and contacts, a lamp's thermal network) the first time
    /// they appear. A motor's speed stays shown, except in the live run,
    /// where the sheet shows it. Their chips show them.
    fn hide_part_internals(&mut self) {
        let tran = self.session.last_tran.iter().flat_map(|r| r.signals.keys());
        let ac = self.session.last_ac.iter().flat_map(|r| r.signals.keys());
        let parts = &self.flat().components;
        let live = self.live.is_some();
        let inner: Vec<String> = tran
            .chain(ac)
            .filter(|name| {
                let Some((_, rest)) = name.split_once('(') else {
                    return false;
                };
                // `sh1.k1.lcoil`: `lcoil` of the part SH1.K1.
                let rest = rest.trim_end_matches(')');
                let Some((kind, leaf)) = parts.iter().find_map(|(r, c)| {
                    let head = rest.get(..r.len())?;
                    let leaf = rest.get(r.len()..)?.strip_prefix('.')?;
                    head.eq_ignore_ascii_case(r).then_some((c.kind, leaf))
                }) else {
                    return false;
                };
                let built = matches!(
                    kind,
                    cc_doc::ComponentKind::Relay
                        | cc_doc::ComponentKind::Lamp
                        | cc_doc::ComponentKind::DcMotor
                        | cc_doc::ComponentKind::OpAmpReal
                );
                // A board's pin currents stay; its supply rails are inner.
                let rail = matches!(leaf, "5v" | "3v3") && kind.takes_program();
                rail || (built && (leaf != "rpm" || live))
            })
            .cloned()
            .collect();
        for name in inner {
            if self.seen_inner.insert(name.clone()) {
                self.hidden.insert(name);
            }
        }
    }

    fn run_ac(&mut self) {
        let params = json!({ "fstart": 1.0, "fstop": 1e6, "points": 50, "temp": self.temp_c });
        self.simulate("sim.run_ac", params, Then::Ac);
    }

    /// Application shortcuts (not while a text field has the keyboard).
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        use egui::{Key, KeyboardShortcut, Modifiers};
        let pressed = |m: Modifiers, k: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
        };
        // Ctrl+Shift+Z before Ctrl+Z: the plain one also matches with Shift.
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            || pressed(Modifiers::COMMAND, Key::Y)
        {
            self.exec("edit.redo", json!({}));
        } else if pressed(Modifiers::COMMAND, Key::Z) {
            self.exec("edit.undo", json!({}));
        }
        if pressed(Modifiers::COMMAND, Key::N) {
            self.new_document();
        }
        if pressed(Modifiers::COMMAND, Key::O) {
            self.open_document(ctx);
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
            self.save_document_as();
        } else if pressed(Modifiers::COMMAND, Key::S) {
            self.save_document();
        }
        if pressed(Modifiers::COMMAND, Key::P) {
            self.print();
        }
        // As above: the plain F5 also matches with Shift.
        if pressed(Modifiers::SHIFT, Key::F5) {
            self.end_run("run.stopped");
        } else if pressed(Modifiers::NONE, Key::F5) {
            self.run_tran();
        }
        if pressed(Modifiers::NONE, Key::F6) {
            self.toggle_live();
        }
        if pressed(Modifiers::NONE, Key::Home) {
            self.refit();
        }
        if self.tab == Tab::Schematic {
            if pressed(Modifiers::COMMAND, Key::A) {
                self.select_all();
            }
            if pressed(Modifiers::COMMAND, Key::D) {
                self.duplicate_selection();
            }
            if pressed(Modifiers::COMMAND, Key::G) {
                self.make_sheet_form();
            }
            if pressed(Modifiers::NONE, Key::PageDown) {
                self.open_selected_block();
            }
            if pressed(Modifiers::NONE, Key::PageUp) {
                self.sheet_up();
            }
            // The platform turns Ctrl+C/X/V into clipboard events.
            let events = ctx.input(|i| {
                i.events
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            });
            for e in events {
                match e {
                    egui::Event::Copy => {
                        self.copy_selection(ctx);
                    }
                    egui::Event::Cut => self.cut_selection(ctx),
                    egui::Event::Paste(text) => self.paste_text(&text),
                    _ => {}
                }
            }
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(self.t("menu.file"), |ui| {
                if menu_item(ui, self.t("file.new"), "Ctrl+N") {
                    self.new_document();
                }
                if menu_item(ui, self.t("file.open"), "Ctrl+O") {
                    self.open_document(ui.ctx());
                }
                if menu_item(ui, self.t("file.open_path"), "") {
                    self.file_dialog = Some(FileMode::Open);
                }
                if menu_item(ui, self.t("file.save"), "Ctrl+S") {
                    self.save_document();
                }
                if menu_item(ui, self.t("file.save_as"), "Ctrl+Shift+S") {
                    self.save_document_as();
                }
                ui.separator();
                if menu_item(ui, self.t("file.export_pdf"), "") {
                    self.export_pdf();
                }
                if menu_item(ui, self.t("file.export_fab"), "") {
                    self.export_fab();
                }
                if menu_item(ui, self.t("file.export_ipc2581"), "") {
                    self.export_ipc2581();
                }
                if menu_item(ui, self.t("file.print"), "Ctrl+P") {
                    self.print();
                }
                if menu_item(ui, self.t("file.bom"), "") {
                    self.open_bom();
                }
                if menu_item(ui, self.t("file.netlist"), "") {
                    self.open_netlist();
                }
                ui.separator();
                if ui
                    .button(self.t("file.share"))
                    .on_hover_text(self.t("file.share_hint"))
                    .clicked()
                {
                    self.copy_share_link(ui.ctx());
                }
                ui.separator();
                let mut picked = None;
                ui.menu_button(self.t("examples.menu"), |ui| {
                    // One submenu per topic keeps the list on the screen.
                    for topic in cc_engine::examples::TOPICS {
                        ui.menu_button(self.t(&format!("examples.topic.{topic}")), |ui| {
                            for name in cc_engine::examples::NAMES
                                .into_iter()
                                .filter(|n| cc_engine::examples::topic(n) == topic)
                            {
                                if ui.button(self.t(&format!("example.{name}"))).clicked() {
                                    picked = Some(name);
                                }
                            }
                        });
                    }
                });
                if let Some(name) = picked {
                    self.open_example(name);
                }
            });
            ui.menu_button(self.t("menu.edit"), |ui| {
                if menu_item(ui, self.t("tool.undo"), "Ctrl+Z") {
                    self.exec("edit.undo", json!({}));
                }
                if menu_item(ui, self.t("tool.redo"), "Ctrl+Y") {
                    self.exec("edit.redo", json!({}));
                }
                ui.separator();
                let parts = !self.selected_parts().is_empty();
                let item = |ui: &mut egui::Ui, on: bool, text: String, keys: &str| {
                    ui.add_enabled(on, egui::Button::new(text).shortcut_text(keys))
                        .clicked()
                };
                if item(ui, parts, self.t("edit.cut"), "Ctrl+X") {
                    self.cut_selection(ui.ctx());
                }
                if item(ui, parts, self.t("edit.copy"), "Ctrl+C") {
                    self.copy_selection(ui.ctx());
                }
                if item(ui, self.clipboard.is_some(), self.t("edit.paste"), "Ctrl+V")
                    && let Some(clip) = self.clipboard.clone()
                {
                    self.paste_clip(clip);
                }
                if item(ui, parts, self.t("edit.duplicate"), "Ctrl+D") {
                    self.duplicate_selection();
                }
                if item(ui, parts, self.t("sheets.make"), "Ctrl+G") {
                    self.make_sheet_form();
                }
                let any = !self.sch().components.is_empty();
                if item(ui, any, self.t("edit.select_all"), "Ctrl+A") {
                    self.select_all();
                }
                ui.separator();
                let selected = self.selection.is_some();
                if ui
                    .add_enabled(
                        selected,
                        egui::Button::new(self.t("tool.rotate")).shortcut_text("R"),
                    )
                    .clicked()
                {
                    self.rotate_selection();
                }
                if ui
                    .add_enabled(
                        selected,
                        egui::Button::new(self.t("menu.delete")).shortcut_text("Del"),
                    )
                    .clicked()
                {
                    self.delete_selection();
                }
            });
            ui.menu_button(self.t("menu.view"), |ui| {
                if menu_item(ui, self.t("view.fit"), "Home") {
                    self.refit();
                }
                if ui.button(self.t("view.fit_sheet")).clicked() {
                    self.fit_sheet = true;
                    self.tab = Tab::Schematic;
                }
                ui.separator();
                let block = matches!(&self.selection, Some(Selection::Component(r))
                    if self.sch().components.get(r).is_some_and(|c| c.kind == cc_doc::ComponentKind::Sheet));
                if ui
                    .add_enabled(
                        block,
                        egui::Button::new(self.t("sheets.open")).shortcut_text("PgDn"),
                    )
                    .clicked()
                {
                    self.open_selected_block();
                }
                if ui
                    .add_enabled(
                        self.open_sheet_name().is_some(),
                        egui::Button::new(self.t("sheets.up")).shortcut_text("PgUp"),
                    )
                    .clicked()
                {
                    self.sheet_up();
                }
                ui.separator();
                let mut theme = self.theme;
                ui.menu_button(self.t("menu.theme"), |ui| {
                    for t in ThemeKind::ALL {
                        ui.radio_value(&mut theme, t, self.t(&format!("theme.{}", t.code())));
                    }
                });
                self.set_theme(ui.ctx(), theme);
                let mut lang = self.tr.lang();
                ui.menu_button(self.t("lang.label"), |ui| {
                    for l in Lang::ALL {
                        ui.radio_value(&mut lang, l, l.native_name());
                    }
                });
                if lang != self.tr.lang() {
                    self.set_language(lang);
                }
            });
            ui.menu_button(self.t("menu.place"), |ui| {
                let mut pick = None;
                for cat in crate::library::CATEGORIES {
                    ui.menu_button(self.t(&format!("lib.cat.{cat}")), |ui| {
                        for part in crate::library::PARTS.iter().filter(|p| p.category == cat) {
                            if ui.button(self.t(&format!("part.{}", part.id))).clicked() {
                                pick = Some(part.id);
                            }
                        }
                    });
                }
                ui.separator();
                if ui.button(self.t("sheets.new")).clicked() {
                    self.new_sheet_form();
                    ui.close();
                }
                if ui.button(self.t("lib.subckt.add")).clicked() {
                    self.open_subckt_form(None, false);
                    ui.close();
                }
                if let Some(id) = pick {
                    self.start_placing(id);
                }
            });
            ui.menu_button(self.t("menu.sim"), |ui| {
                if ui.button(self.t("sim.op")).clicked() {
                    self.run_op();
                }
                if menu_item(ui, self.t("sim.run_tran"), "F5") {
                    self.run_tran();
                }
                ui.add_enabled_ui(self.running.is_some(), |ui| {
                    if menu_item(ui, self.t("run.stop_menu"), "Shift+F5") {
                        self.end_run("run.stopped");
                    }
                });
                let live_label = if self.live.is_some() {
                    self.t("live.stop")
                } else {
                    self.t("live.start")
                };
                if menu_item(ui, live_label, "F6") {
                    self.toggle_live();
                }
                if ui.button(self.t("sim.run_ac")).clicked() {
                    self.run_ac();
                }
                if ui.button(self.t("dc.button")).clicked() {
                    self.dc_open = true;
                }
                if ui.button(self.t("step.button")).clicked() {
                    self.step_open = true;
                }
                if ui.button(self.t("noise.button")).clicked() {
                    self.noise_form.open = true;
                }
                if ui.button(self.t("fourier.button")).clicked() {
                    self.fourier_form.open = true;
                }
                if ui.button(self.t("measure.button")).clicked() {
                    self.tab = Tab::Measure;
                }
                if ui.button(self.t("mc.button")).clicked() {
                    self.mc_form.open = true;
                }
                ui.separator();
                let label = self.t("sim.uic");
                ui.checkbox(&mut self.uic, label)
                    .on_hover_text(self.t("sim.uic_hint"));
                ui.horizontal(|ui| {
                    ui.label(self.t("sim.temp"));
                    temp_drag(ui, &mut self.temp_c).on_hover_text(self.t("sim.temp_hint"));
                });
            });
            ui.menu_button(self.t("menu.help"), |ui| {
                if ui.button(self.t("help.guide")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(GUIDE_URL));
                }
                if ui.button(self.t("help.about")).clicked() {
                    self.about_open = true;
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tip = |app: &Self, key: &str, extra: &str| {
                if extra.is_empty() {
                    app.t(key)
                } else {
                    format!("{} ({extra})", app.t(key))
                }
            };
            if icons::button(ui, Icon::New, &tip(self, "file.new", "Ctrl+N")).clicked() {
                self.new_document();
            }
            if icons::button(ui, Icon::Open, &tip(self, "file.open", "Ctrl+O")).clicked() {
                self.open_document(ui.ctx());
            }
            if icons::button(ui, Icon::Save, &tip(self, "file.save", "Ctrl+S")).clicked() {
                self.save_document();
            }
            if icons::button(ui, Icon::Print, &tip(self, "file.print", "Ctrl+P")).clicked() {
                self.print();
            }
            if icons::button(ui, Icon::Share, &self.t("file.share_hint")).clicked() {
                self.copy_share_link(ui.ctx());
            }
            ui.separator();
            if icons::button(ui, Icon::Undo, &tip(self, "tool.undo", "Ctrl+Z")).clicked() {
                self.exec("edit.undo", json!({}));
            }
            if icons::button(ui, Icon::Redo, &tip(self, "tool.redo", "Ctrl+Y")).clicked() {
                self.exec("edit.redo", json!({}));
            }
            let selected = self.selection.is_some();
            ui.add_enabled_ui(selected, |ui| {
                if icons::button(ui, Icon::Rotate, &tip(self, "tool.rotate", "R")).clicked() {
                    self.rotate_selection();
                }
                if icons::button(ui, Icon::Delete, &tip(self, "menu.delete", "Del")).clicked() {
                    self.delete_selection();
                }
            });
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
                let hint = format!(
                    "{} — {}",
                    self.t(&format!("part.{id}")),
                    self.t("lib.place_hint")
                );
                let armed = self
                    .placing
                    .as_ref()
                    .is_some_and(|p| p.part == id && p.model.is_none());
                if icons::tool_button(ui, part.icon, &hint, armed).clicked() {
                    self.start_placing(id);
                }
            }
            ui.separator();
            if icons::button(ui, Icon::Fit, &tip(self, "view.fit", "Home")).clicked() {
                self.refit();
                self.tab = Tab::Schematic;
            }
            if icons::button(ui, Icon::Sheet, &self.t("view.fit_sheet")).clicked() {
                self.fit_sheet = true;
                self.tab = Tab::Schematic;
            }
            ui.separator();
            if icons::button(ui, Icon::OpPoint, &tip(self, "sim.op", "sim.run_op")).clicked() {
                self.run_op();
            }
            let tstop_hint = self.t("sim.tstop_hint");
            ui.label(egui::RichText::new(self.t("sim.tstop")).color(self.pal().text_dim))
                .on_hover_text(&tstop_hint);
            let speed = self.tstop_s * 0.01;
            ui.add(
                egui::DragValue::new(&mut self.tstop_s)
                    .range(1e-9..=10.0)
                    .speed(speed)
                    .custom_formatter(|v, _| si_unit(v, "s"))
                    .custom_parser(|s| cc_math::units::parse_si(&s.replace(' ', "")).ok()),
            )
            .on_hover_text(tstop_hint);
            let (uic_label, uic_hint) = (self.t("sim.uic"), self.t("sim.uic_hint"));
            ui.checkbox(&mut self.uic, uic_label)
                .on_hover_text(uic_hint);
            let temp_hint = self.t("sim.temp_hint");
            ui.add_space(8.0);
            ui.label(egui::RichText::new(self.t("sim.temp")).color(self.pal().text_dim))
                .on_hover_text(&temp_hint);
            temp_drag(ui, &mut self.temp_c).on_hover_text(temp_hint);
            if icons::button(ui, Icon::Play, &tip(self, "sim.run_tran", "F5")).clicked() {
                self.run_tran();
            }
            let running = self.live.is_some();
            let live_tip = if running {
                tip(self, "live.stop", "F6")
            } else {
                format!("{} (F6)", self.t("live.start_hint"))
            };
            if icons::tool_button(ui, Icon::Live, &live_tip, running).clicked() {
                self.toggle_live();
            }
            if let Some(t) = self.live.as_ref().map(|l| l.time) {
                let speed_hint = self.t("live.speed_hint");
                egui::ComboBox::from_id_salt("live_speed")
                    .width(64.0)
                    .selected_text(speed_label(self.live_speed))
                    .show_ui(ui, |ui| {
                        for s in LIVE_SPEEDS {
                            ui.selectable_value(&mut self.live_speed, s, speed_label(s));
                        }
                    })
                    .response
                    .on_hover_text(speed_hint);
                ui.label(
                    egui::RichText::new(format!("t = {}", si_unit(t, "s")))
                        .monospace()
                        .color(self.pal().text),
                );
            }
            if icons::button(ui, Icon::Bode, &tip(self, "sim.run_ac", "sim.run_ac")).clicked() {
                self.run_ac();
            }
            if icons::button(ui, Icon::Sweep, &tip(self, "dc.button", "sim.run_dc")).clicked() {
                self.dc_open = true;
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        ui.horizontal_centered(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let c = if self.mcp.ready.is_some() {
                    pal.ok
                } else {
                    pal.error
                };
                ui.label(egui::RichText::new(self.mcp_detail()).small());
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, c);
                ui.separator();
                let small = |s: String| egui::RichText::new(s).small();
                ui.label(small(self.tr.tf(
                    "sim.revision",
                    &[("revision", &self.session.revision.to_string())],
                )));
                if let Some(sel) = &self.selection {
                    let what = match sel {
                        Selection::Component(r) => self.part_path(r).unwrap_or_else(|| r.clone()),
                        Selection::Wire(a, b) => format!("{a} – {b}"),
                        Selection::Many(set) => self
                            .tr
                            .tf("status.parts", &[("count", &set.len().to_string())]),
                    };
                    ui.separator();
                    ui.label(small(self.tr.tf("status.selected", &[("what", &what)])));
                }
                if self.tab == Tab::Schematic {
                    ui.separator();
                    ui.label(small(self.tr.tf(
                        "status.zoom",
                        &[("percent", &format!("{:.0}", self.zoom * 100.0))],
                    )));
                    ui.separator();
                    let mm = format!("{:.2}", editor::MM_PER_UNIT);
                    let mm = if self.tr.lang() == Lang::Tr {
                        mm.replace('.', ",")
                    } else {
                        mm
                    };
                    ui.label(small(self.tr.tf("status.grid", &[("mm", &mm)])));
                    if let Some((x, y)) = self.cursor_world {
                        let sheet = editor::sheet_for(self.sch());
                        let zone = sheet.zone_of((x, y)).unwrap_or_else(|| "–".to_owned());
                        ui.separator();
                        ui.label(
                            egui::RichText::new(self.tr.tf(
                                "status.cursor",
                                &[
                                    ("x", &format!("{x:.0}")),
                                    ("y", &format!("{y:.0}")),
                                    ("zone", &zone),
                                ],
                            ))
                            .small()
                            .monospace(),
                        );
                    }
                }
                let pcb_hint = self.pcb_hint();
                let mcu_hint = self.mcu_hint();
                if self.tab == Tab::Pcb {
                    ui.separator();
                    ui.label(small(self.pcb_summary()));
                    if let Some(v) = self.pcb_violations() {
                        ui.label(small(v).color(self.pal().error));
                    }
                }
                if self.tab == Tab::Pcb
                    && let Some((x, y)) = self.pcb.cursor
                {
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("x {x:.2}  y {y:.2} mm"))
                            .small()
                            .monospace(),
                    );
                }
                // The hint takes the room left of the status fields and is
                // cut short rather than run under them.
                let (hint, active) = &self.status_hint;
                let hint = match self.tab {
                    Tab::Schematic => hint.as_str(),
                    Tab::Pcb => pcb_hint.as_str(),
                    Tab::Mcu => mcu_hint.as_str(),
                    _ => "",
                };
                let color = if *active { pal.accent } else { pal.text_dim };
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(hint).small().color(color)).truncate(),
                    )
                    .on_hover_text(hint);
                });
            });
        });
    }

    /// Command log and the console line below it.
    fn output_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        section(ui, pal, &self.t("output.title"));
        padded(ui, |ui| {
            let log_h = (ui.available_height() - 30.0).max(20.0);
            egui::ScrollArea::vertical()
                .id_salt("log")
                .max_height(log_h)
                .auto_shrink([false, true])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let start = self.log.len().saturating_sub(200);
                    for l in self.log.iter().skip(start) {
                        let c = match (l.ok, l.hint) {
                            (_, true) => pal.warn,
                            (true, false) => pal.text,
                            (false, false) => pal.error,
                        };
                        ui.label(egui::RichText::new(&l.text).monospace().color(c));
                    }
                });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("›").monospace().color(pal.accent));
                let hint = self.t("agent.console_hint");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.console)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.run_console();
                    resp.request_focus();
                }
            });
        });
    }

    /// MCP status, how to connect an agent, and the command list.
    fn agent_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Agent, pal.accent);
            let color = if self.mcp.ready.is_some() {
                pal.ok
            } else {
                pal.error
            };
            ui.colored_label(color, self.mcp_detail());
        });
        ui.label(
            egui::RichText::new(format!(
                "{}\ncircuitcraft-cli mcp --headless --allow-path DIR",
                self.t("agent.connect_hint")
            ))
            .monospace()
            .small(),
        );
        ui.label(
            egui::RichText::new(self.t("agent.console_example"))
                .small()
                .color(pal.text_dim),
        );
        ui.collapsing(self.t("agent.commands"), |ui| {
            for c in self.registry.list() {
                ui.label(egui::RichText::new(c.id).monospace())
                    .on_hover_text(self.tr.tf(&format!("cmd.{}", c.id), &[]));
            }
        });
    }

    /// Tab strip above the document area.
    fn doc_tabs(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal();
        let mut tabs = vec![
            (Tab::Schematic, Icon::Resistor, self.t("tab.schematic")),
            (Tab::Pcb, Icon::Board, self.t("tab.pcb")),
            (Tab::Scope, Icon::Scope, self.t("tab.scope")),
            (Tab::Bode, Icon::Bode, self.t("tab.bode")),
            (Tab::Dc, Icon::Sweep, self.t("tab.dc")),
            (Tab::Mcu, Icon::Chip, self.t("tab.mcu")),
        ];
        // These appear with their first result.
        if self.session.last_noise.is_some() || self.tab == Tab::Noise {
            tabs.push((Tab::Noise, Icon::Noise, self.t("tab.noise")));
        }
        if self.session.last_fourier.is_some() || self.tab == Tab::Fourier {
            tabs.push((Tab::Fourier, Icon::Harmonics, self.t("tab.fourier")));
        }
        let scripted = !self.session.doc.measure_script.is_empty();
        if scripted || self.tab == Tab::Measure {
            tabs.push((Tab::Measure, Icon::Measure, self.t("tab.measure")));
        }
        if self.session.last_monte_carlo.is_some() || self.tab == Tab::MonteCarlo {
            tabs.push((Tab::MonteCarlo, Icon::Histogram, self.t("tab.mc")));
        }
        // On a narrow window only the open tab keeps its name.
        let font = FontId::proportional(13.0);
        let full: f32 = tabs
            .iter()
            .map(|(.., name)| {
                let g = ui
                    .painter()
                    .layout_no_wrap(name.clone(), font.clone(), pal.text);
                g.size().x + 44.0
            })
            .sum();
        let narrow = full + 8.0 > ui.available_width();
        let top = ui.cursor().min;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(4.0);
            for (tab, icon, name) in tabs {
                let open = self.tab == tab;
                let shown = if narrow && !open { "" } else { name.as_str() };
                let resp = doc_tab(ui, pal, icon, shown, open);
                if resp.clicked() {
                    self.tab = tab;
                }
                if shown.is_empty() {
                    resp.on_hover_text(name);
                }
            }
        });
        let y = top.y + 28.0;
        ui.painter().line_segment(
            [
                pos2(ui.max_rect().left(), y),
                pos2(ui.max_rect().right(), y),
            ],
            Stroke::new(1.0, pal.border),
        );
    }

    /// Opens the model window, empty or with stored definition or MOSFET
    /// model `name` to edit.
    fn open_subckt_form(&mut self, name: Option<&str>, mosfet: bool) {
        let sch = &self.session.doc.schematic;
        let text = name.and_then(|n| {
            let block = sch.subcircuits.get(n).map(|d| d.text.clone());
            let model = sch.mos_models.get(n).map(|d| d.text.clone());
            if mosfet { model } else { block }
        });
        self.subckt_form = SubcktForm {
            open: true,
            text: text.unwrap_or_default(),
            name: name.unwrap_or_default().to_owned(),
            error: None,
        };
    }

    /// SPICE model text in, stored models out: a subcircuit definition, or
    /// the MOSFET models of a text without one. A new model is armed for
    /// placement.
    fn subckt_window(&mut self, ctx: &egui::Context) {
        if !self.subckt_form.open {
            return;
        }
        let mut open = true;
        let mut define = false;
        let mut cancel = false;
        let pal = self.pal();
        egui::Window::new(self.t("subckt.title"))
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .default_width(560.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(self.t("subckt.help")).color(pal.text_dim));
                egui::ScrollArea::vertical()
                    .id_salt("subckt_text")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.subckt_form.text)
                                .code_editor()
                                .desired_rows(14)
                                .desired_width(f32::INFINITY)
                                .hint_text(
                                    ".subckt name port1 port2 ...\n...\n.ends\n\n.model name NMOS LEVEL=49 ...",
                                ),
                        );
                    });
                ui.horizontal(|ui| {
                    ui.label(self.t("subckt.name"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.subckt_form.name).desired_width(160.0),
                    );
                });
                if let Some(e) = &self.subckt_form.error {
                    ui.label(egui::RichText::new(e).color(pal.warn));
                }
                ui.horizontal(|ui| {
                    define = ui.button(self.t("subckt.define")).clicked();
                    cancel = ui.button(self.t("file.cancel")).clicked();
                });
            });
        if define {
            let mut params = json!({ "text": self.subckt_form.text });
            let name = self.subckt_form.name.trim().to_owned();
            if !name.is_empty()
                && let Some(o) = params.as_object_mut()
            {
                o.insert("name".into(), json!(name));
            }
            let command = model_command(&self.subckt_form.text);
            match self.exec(command, params) {
                Some(v) => {
                    self.subckt_form = SubcktForm::default();
                    if let Some((part, name)) = new_model(&v) {
                        self.start_placing_model(part, &name);
                    }
                    return;
                }
                None => {
                    self.subckt_form.error = self
                        .log
                        .iter()
                        .rev()
                        .find(|l| !l.ok && !l.hint)
                        .map(|l| l.text.clone());
                }
            }
        }
        if cancel || !open {
            self.subckt_form = SubcktForm::default();
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        egui::Window::new(self.t("help.about"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.heading(format!("CircuitCraft {}", env!("CARGO_PKG_VERSION")));
                ui.label(self.t("about.text"));
                ui.label(
                    egui::RichText::new("MIT OR Apache-2.0")
                        .small()
                        .color(self.pal().text_dim),
                );
                ui.hyperlink("https://github.com/MehmetBilgin-bot/circuitcraft");
            });
        self.about_open = open;
    }
}

/// Temperature entry (°C), bounded to what the simulator accepts.
fn temp_drag(ui: &mut egui::Ui, v: &mut f64) -> egui::Response {
    let (lo, hi) = (
        *cc_engine::TEMP_RANGE_C.start(),
        *cc_engine::TEMP_RANGE_C.end(),
    );
    ui.add(
        egui::DragValue::new(v)
            .range(lo..=hi)
            .speed(1.0)
            .max_decimals(1),
    )
}

/// `85` for whole numbers, else one decimal (`-12.5`).
fn trim_decimal(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// `v` in engineering notation with a space before prefix and unit:
/// `si_unit(0.00316, "V")` → `"3.16 mV"`.
fn si_unit(v: f64, unit: &str) -> String {
    if unit == "%" {
        // Percentages take no prefixes: five digits, at most seven decimals.
        let whole = v.abs().max(1e-3).log10().floor() as i32;
        let decimals = usize::try_from(4 - whole).unwrap_or(0).min(7);
        let text = format!("{v:.decimals$}");
        let text = if decimals == 0 {
            text.as_str()
        } else {
            text.trim_end_matches('0').trim_end_matches('.')
        };
        return format!("{} %", if text == "-0" { "0" } else { text });
    }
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

/// Round step (1, 2, 2.5 or 5 times a power of ten) at least `raw`.
fn nice_step(raw: f64) -> f64 {
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let base = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * base)
        .find(|s| *s >= raw * (1.0 - 1e-9))
        .unwrap_or(10.0 * base)
}

/// Round values inside `[lo, hi]`, about `target` intervals apart.
fn nice_ticks(lo: f64, hi: f64, target: usize) -> Vec<f64> {
    if !(lo.is_finite() && hi.is_finite() && hi > lo) {
        return Vec::new();
    }
    let step = nice_step((hi - lo) / target.max(1) as f64);
    let first = (lo / step).ceil();
    (0..=4 * target.max(1))
        .map(|k| (first + k as f64) * step)
        .take_while(|v| *v <= hi + step * 1e-9)
        .map(|v| if v.abs() < step * 1e-9 { 0.0 } else { v })
        .collect()
}

/// Draws an auto-scaled line plot of `series` over `xs`. `x_fmt` formats an
/// x value for the axis ends and the hover cursor, which reads every series
/// at the nearest sample.
fn plot_xy(
    ui: &mut egui::Ui,
    pal: &Palette,
    empty_msg: &str,
    xs: &[f64],
    series: &[(String, impl AsRef<[f64]>)],
    y_unit: &str,
    x_fmt: &dyn Fn(f64) -> String,
) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, pal.window);
    let plot = rect.shrink2(vec2(76.0, 24.0));
    p.rect_filled(plot, 0.0, pal.plot_bg);
    // Ten time divisions with minor ticks, like an oscilloscope graticule.
    let grid = Stroke::new(1.0, pal.plot_grid);
    let axis = Stroke::new(1.0, pal.plot_axis);
    for k in 1..10 {
        let x = plot.left() + plot.width() * k as f32 / 10.0;
        p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
    }
    for k in 1..50 {
        let x = plot.left() + plot.width() * k as f32 / 50.0;
        let len = if k % 5 == 0 { 6.0 } else { 3.0 };
        p.line_segment([pos2(x, plot.bottom() - len), pos2(x, plot.bottom())], axis);
    }
    let finite = |it: &mut dyn Iterator<Item = f64>| {
        it.filter(|v| v.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            })
    };
    let (mut lo, mut hi) = finite(&mut series.iter().flat_map(|(_, v)| v.as_ref().iter().copied()));
    let (x0, x1) = finite(&mut xs.iter().copied());
    if !(lo.is_finite() && hi.is_finite() && x0.is_finite() && x1.is_finite()) {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            empty_msg,
            FontId::proportional(15.0),
            pal.text_dim,
        );
        return;
    }
    if hi - lo < 1e-12 {
        hi += 0.5;
        lo -= 0.5;
    }
    // 5 % headroom so traces do not run along the frame.
    let pad = (hi - lo) * 0.05;
    lo -= pad;
    hi += pad;
    let span = (x1 - x0).max(f64::MIN_POSITIVE);
    let map = |x: f64, v: f64| {
        pos2(
            plot.left() + plot.width() * ((x - x0) / span) as f32,
            plot.bottom() - plot.height() * ((v - lo) / (hi - lo)) as f32,
        )
    };
    let font = FontId::monospace(11.0);
    // Value axis: grid lines and labels at round values; zero is stronger.
    for v in nice_ticks(lo, hi, 8) {
        let y = map(x0, v).y;
        let zero = v == 0.0;
        p.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            if zero { axis } else { grid },
        );
        p.text(
            pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            si_unit(v, y_unit),
            font.clone(),
            pal.text,
        );
    }
    p.rect_stroke(plot, 0.0, axis, egui::StrokeKind::Outside);
    let color = |i: usize| pal.trace(i);
    let columns = plot.width().max(1.0) as usize;
    for (i, (_, v)) in series.iter().enumerate() {
        let pts: Vec<Pos2> = running::thinned(xs, v.as_ref(), columns)
            .into_iter()
            .map(|(x, y)| map(x, y))
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.8, color(i))));
    }
    // Legend box in the top right corner, over the traces.
    if !series.is_empty() {
        let w = series
            .iter()
            .map(|(n, _)| n.chars().count() as f32 * 7.3)
            .fold(0.0, f32::max)
            + 30.0;
        let r = Rect::from_min_size(
            pos2(plot.right() - w - 6.0, plot.top() + 6.0),
            vec2(w, series.len() as f32 * 16.0 + 6.0),
        );
        p.rect_filled(r, theme::RADIUS, pal.plot_bg.gamma_multiply(0.92));
        p.rect_stroke(
            r,
            theme::RADIUS,
            Stroke::new(1.0, pal.plot_grid),
            egui::StrokeKind::Inside,
        );
        for (i, (name, _)) in series.iter().enumerate() {
            let y = r.top() + 11.0 + 16.0 * i as f32;
            p.line_segment(
                [pos2(r.left() + 6.0, y), pos2(r.left() + 20.0, y)],
                Stroke::new(2.0, color(i)),
            );
            p.text(
                pos2(r.left() + 25.0, y),
                Align2::LEFT_CENTER,
                name.as_str(),
                FontId::monospace(12.0),
                pal.text,
            );
        }
    }
    p.text(
        pos2(plot.left(), plot.bottom() + 4.0),
        Align2::LEFT_TOP,
        x_fmt(x0),
        font.clone(),
        pal.text,
    );
    p.text(
        pos2(plot.right(), plot.bottom() + 4.0),
        Align2::RIGHT_TOP,
        x_fmt(x1),
        font,
        pal.text,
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
                Stroke::new(1.0, pal.cursor),
            );
            let mut lines = vec![(x_fmt(xi), pal.cursor)];
            for (k, (name, v)) in series.iter().enumerate() {
                if let Some(y) = v.as_ref().get(i).copied().filter(|y| y.is_finite()) {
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
            p.rect_filled(r, theme::RADIUS, pal.panel);
            p.rect_stroke(
                r,
                theme::RADIUS,
                Stroke::new(1.0, pal.border),
                egui::StrokeKind::Inside,
            );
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
    use super::{
        default_wave, model_command, nearest_index, new_model, nice_step, nice_ticks, shows_signal,
        si_unit, wave_fields,
    };
    use serde_json::json;

    #[test]
    fn device_currents_sit_with_the_branch_currents() {
        for name in ["i(v1)", "id(m1)", "ic(q1)", "ib(q1)", "ie(q1)"] {
            assert!(
                shows_signal(name, true) && !shows_signal(name, false),
                "{name}"
            );
        }
        assert!(shows_signal("v(out)", false) && !shows_signal("v(out)", true));
    }

    #[test]
    fn model_texts_go_to_the_command_that_stores_them() {
        assert_eq!(
            model_command("* op-amp\n .SUBCKT u1 a b\n.ends"),
            "schematic.define_subcircuit"
        );
        assert_eq!(
            model_command(".model n1 NMOS LEVEL=49\n* no .subckt here"),
            "schematic.define_mosfet_model"
        );
        let block = json!({ "name": "u1", "pins": ["a"], "replaced": false });
        assert_eq!(new_model(&block), Some(("subcircuit", "u1".into())));
        let models = json!({ "models": [
            { "name": "n1", "channel": "nmos", "replaced": true },
            { "name": "p1", "channel": "pmos", "replaced": false }
        ] });
        assert_eq!(new_model(&models), Some(("pmos4", "p1".into())));
        assert_eq!(new_model(&json!({ "models": [] })), None);
    }

    #[test]
    fn plot_ticks_are_round_values() {
        assert_eq!(
            nice_ticks(-0.25, 5.25, 8),
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]
        );
        assert_eq!(nice_ticks(-1.1, 1.1, 8), vec![-1.0, -0.5, 0.0, 0.5, 1.0]);
        let t = nice_ticks(2e-3, 9e-3, 8);
        assert!(t.len() >= 4 && t.len() <= 9, "{t:?}");
        assert!(nice_ticks(1.0, 1.0, 8).is_empty());
        assert!(nice_ticks(f64::NAN, 1.0, 8).is_empty());
        for raw in [3e-9, 0.7, 4.2, 999.0] {
            let s = nice_step(raw);
            assert!(s >= raw * 0.999_999 && s <= raw * 2.5, "{raw} -> {s}");
        }
    }

    #[test]
    fn readouts_are_formatted_and_sampled_correctly() {
        assert_eq!(si_unit(5.0, "V"), "5 V");
        assert_eq!(si_unit(0.00316, "V"), "3.16 mV");
        assert_eq!(si_unit(-1e-11, "A"), "-10 pA");
        assert_eq!(si_unit(1590.0, "Hz"), "1.59 kHz");
        assert_eq!(si_unit(0.0, "V"), "0 V");
        assert_eq!(si_unit(0.25, "%"), "0.25 %");
        assert_eq!(si_unit(100.0, "%"), "100 %");
        assert_eq!(si_unit(-1e-9, "%"), "0 %");
        assert_eq!(si_unit(21.994_149_8, "%"), "21.994 %");
        assert_eq!(si_unit(0.000_086_61, "%"), "0.0000866 %");
        assert_eq!(si_unit(200_000.0, "%"), "200000 %");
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
        let src = concat!(
            include_str!("app.rs"),
            include_str!("app/pcb.rs"),
            include_str!("app/buses.rs"),
            include_str!("app/mcu.rs"),
            include_str!("app/measure.rs"),
            include_str!("app/netlist.rs"),
            include_str!("app/own.rs"),
            include_str!("app/sheets.rs"),
            include_str!("app/stats.rs"),
            include_str!("app/mcu_boards.rs"),
            include_str!("lib.rs")
        );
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
            dynamic.push("field.isc_opamp".to_owned());
            dynamic.push("field.m_mos".to_owned());
            dynamic.push("field.nf_mos".to_owned());
            dynamic.extend(
                cc_doc::schematic::BSIM4_SIZE_PARAMS
                    .iter()
                    .map(|p| format!("field.{p}")),
            );
            for w in [
                "value",
                "final",
                "min",
                "max",
                "pp",
                "mean",
                "rms",
                "at",
                "cross",
                "bandwidth",
            ] {
                dynamic.push(format!("mc.what.{w}"));
            }
            for k in [
                "nominal",
                "mean",
                "sigma",
                "min",
                "p5",
                "p50",
                "p95",
                "max",
                "tol.resistor",
                "tol.capacitor",
                "tol.inductor",
            ] {
                dynamic.push(format!("mc.{k}"));
            }
            for f in ["i", "t", "h", "s", "v", "n", "z", "c"] {
                dynamic.push(format!("mcu.flag.{f}"));
            }
            for d in ["high", "low", "pullup", "input"] {
                dynamic.push(format!("mcu.drive.{d}"));
            }
            for m in [
                "normal",
                "ctc",
                "fast_pwm",
                "phase_correct_pwm",
                "phase_frequency_correct_pwm",
            ] {
                dynamic.push(format!("mcu.mode.{m}"));
            }
            dynamic.extend(
                cc_pcb_geom::drc::RULES
                    .iter()
                    .map(|r| format!("drc.rule.{r}")),
            );
            dynamic.extend(
                crate::theme::ThemeKind::ALL
                    .iter()
                    .map(|t| format!("theme.{}", t.code())),
            );
            dynamic.extend(
                cc_engine::examples::NAMES
                    .iter()
                    .map(|n| format!("example.{n}")),
            );
            dynamic.extend(
                cc_engine::examples::TOPICS
                    .iter()
                    .map(|t| format!("examples.topic.{t}")),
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
