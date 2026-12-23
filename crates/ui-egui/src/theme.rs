//! Theme tokens. All colours and spacing used by the UI come from here.
//!
//! Two palettes of our own design (D20):
//! * **Light** (default): cool grey window chrome around a white schematic
//!   sheet, dark ink for symbols, green wires, violet net labels and a blue
//!   highlight for the selection.
//! * **Dark**: the same roles on graphite.
//!
//! They follow general drafting and desktop-application conventions only; no
//! colour scheme, icon or layout is taken from any commercial tool. Neither
//! palette uses Claude/Anthropic brand colours: no orange, terracotta, tan or
//! warm cream tones (maintainer's rule; `cargo xtask colours` checks every
//! colour literal in the code, D36).

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Visuals};

/// Which palette the UI uses (stored with the app settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Light,
    Dark,
}

impl ThemeKind {
    pub const ALL: [Self; 2] = [Self::Light, Self::Dark];

    pub fn code(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.code() == code.trim())
    }

    pub fn palette(self) -> &'static Palette {
        match self {
            Self::Light => &LIGHT,
            Self::Dark => &DARK,
        }
    }
}

/// Colour roles. Chrome is the window around the documents, sheet is the
/// schematic drawing, plot is the oscilloscope / Bode / DC graphs.
#[derive(Debug)]
pub struct Palette {
    pub dark: bool,
    // Chrome.
    pub window: Color32,
    pub panel: Color32,
    pub header: Color32,
    pub field: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
    // Schematic sheet.
    pub desk: Color32,
    pub paper: Color32,
    pub frame: Color32,
    pub grid: Color32,
    pub ink: Color32,
    pub pin: Color32,
    pub wire: Color32,
    pub net_label: Color32,
    pub value: Color32,
    pub select: Color32,
    pub probe_fill: Color32,
    pub probe_text: Color32,
    /// Live simulation: a lit LED (red, as the LED part), a glowing lamp
    /// filament (yellow) and an energised relay coil.
    pub led_glow: Color32,
    pub lamp_glow: Color32,
    pub energised: Color32,
    // Plots.
    pub plot_bg: Color32,
    pub plot_grid: Color32,
    pub plot_axis: Color32,
    pub cursor: Color32,
    pub traces: [Color32; 6],
    /// The board editor (dark in both themes, as is usual for boards).
    pub pcb: PcbPalette,
}

/// Board editor colours: one per layer and marker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PcbPalette {
    pub bg: Color32,
    pub board: Color32,
    pub grid: Color32,
    pub edge: Color32,
    pub top: Color32,
    pub bottom: Color32,
    /// Through-hole pads (copper on every layer).
    pub pad: Color32,
    pub hole: Color32,
    pub silk_top: Color32,
    pub silk_bottom: Color32,
    pub ratsnest: Color32,
    pub courtyard: Color32,
    pub select: Color32,
    pub problem: Color32,
    pub text: Color32,
}

pub const PCB: PcbPalette = PcbPalette {
    bg: rgb(14, 16, 20),
    board: rgb(16, 38, 31),
    grid: rgb(42, 50, 60),
    edge: rgb(224, 92, 220),
    top: rgb(212, 44, 58),
    bottom: rgb(48, 104, 220),
    pad: rgb(186, 192, 204),
    hole: rgb(10, 12, 16),
    silk_top: rgb(240, 232, 76),
    silk_bottom: rgb(150, 120, 210),
    ratsnest: rgb(214, 222, 236),
    courtyard: rgb(64, 200, 220),
    select: rgb(120, 190, 255),
    problem: rgb(255, 64, 96),
    text: rgb(200, 206, 216),
};

impl Palette {
    /// Colour of plot trace `i` (cycles through [`Palette::traces`]).
    pub fn trace(&self, i: usize) -> Color32 {
        self.traces
            .get(i % self.traces.len().max(1))
            .copied()
            .unwrap_or(self.text)
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const LIGHT: Palette = Palette {
    dark: false,
    window: rgb(214, 216, 220),
    panel: rgb(240, 241, 243),
    header: rgb(226, 228, 232),
    field: rgb(255, 255, 255),
    border: rgb(190, 194, 200),
    text: rgb(30, 33, 38),
    text_dim: rgb(92, 98, 106),
    accent: rgb(33, 94, 170),
    ok: rgb(30, 122, 70),
    warn: rgb(128, 100, 0),
    error: rgb(186, 44, 36),
    desk: rgb(200, 203, 208),
    paper: rgb(255, 255, 255),
    frame: rgb(70, 74, 80),
    grid: rgb(204, 208, 215),
    ink: rgb(36, 42, 52),
    pin: rgb(120, 126, 134),
    wire: rgb(14, 116, 92),
    net_label: rgb(118, 48, 168),
    value: rgb(84, 92, 104),
    select: rgb(0, 106, 222),
    probe_fill: rgb(228, 240, 252),
    probe_text: rgb(18, 56, 112),
    led_glow: rgb(236, 36, 44),
    lamp_glow: rgb(250, 222, 40),
    energised: rgb(0, 106, 222),
    plot_bg: rgb(255, 255, 255),
    plot_grid: rgb(226, 228, 232),
    plot_axis: rgb(150, 155, 162),
    cursor: rgb(52, 58, 68),
    traces: [
        rgb(31, 104, 196),
        rgb(200, 52, 70),
        rgb(30, 136, 78),
        rgb(128, 78, 196),
        rgb(178, 38, 148),
        rgb(0, 132, 146),
    ],
    pcb: PCB,
};

pub const DARK: Palette = Palette {
    dark: true,
    window: rgb(30, 31, 34),
    panel: rgb(40, 42, 46),
    header: rgb(50, 52, 57),
    field: rgb(28, 29, 32),
    border: rgb(66, 69, 75),
    text: rgb(226, 228, 232),
    text_dim: rgb(156, 162, 170),
    accent: rgb(86, 148, 240),
    ok: rgb(90, 190, 120),
    warn: rgb(226, 196, 60),
    error: rgb(240, 100, 100),
    desk: rgb(17, 18, 20),
    paper: rgb(33, 35, 39),
    frame: rgb(150, 156, 165),
    grid: rgb(62, 65, 71),
    ink: rgb(214, 219, 226),
    pin: rgb(150, 156, 165),
    wire: rgb(72, 196, 150),
    net_label: rgb(196, 160, 255),
    value: rgb(165, 172, 182),
    select: rgb(84, 178, 255),
    probe_fill: rgb(22, 44, 72),
    probe_text: rgb(196, 226, 255),
    led_glow: rgb(255, 64, 64),
    lamp_glow: rgb(255, 232, 72),
    energised: rgb(92, 160, 255),
    plot_bg: rgb(22, 23, 26),
    plot_grid: rgb(52, 55, 60),
    plot_axis: rgb(100, 105, 112),
    cursor: rgb(222, 226, 234),
    traces: [
        rgb(90, 160, 255),
        rgb(255, 110, 130),
        rgb(110, 210, 120),
        rgb(190, 150, 255),
        rgb(255, 120, 220),
        rgb(60, 210, 220),
    ],
    pcb: PCB,
};

/// Corner radius of buttons, fields and frames (small: a desktop tool, not
/// a touch app).
pub const RADIUS: u8 = 2;

/// `a` mixed with `b`: `t = 0` gives `a`, `t = 1` gives `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()))
}

/// WCAG 2 contrast ratio of two opaque colours (1 to 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let lin = |v: u8| {
            let s = f32::from(v) / 255.0;
            if s <= 0.040_45 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Installs `p` as the egui look: flat, compact widgets with thin borders.
pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let radius = CornerRadius::same(RADIUS);
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(RADIUS + 1);
    v.menu_corner_radius = CornerRadius::same(RADIUS + 1);
    let shadow = Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 110 } else { 45 }),
    };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v.faint_bg_color = p.header;
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;
    v.selection.bg_fill = mix(p.panel, p.accent, if p.dark { 0.45 } else { 0.22 });
    v.selection.stroke = Stroke::new(1.0, p.text);
    let base = mix(p.panel, p.header, 0.6);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.bg_fill = base;
    w.inactive.weak_bg_fill = base;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.bg_fill = mix(p.panel, p.accent, 0.14);
    w.hovered.weak_bg_fill = mix(p.panel, p.accent, 0.14);
    w.hovered.bg_stroke = Stroke::new(1.0, mix(p.border, p.accent, 0.6));
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.active.bg_fill = mix(p.panel, p.accent, 0.28);
    w.active.weak_bg_fill = mix(p.panel, p.accent, 0.28);
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.open.bg_fill = mix(p.panel, p.accent, 0.18);
    w.open.weak_bg_fill = mix(p.panel, p.accent, 0.18);
    w.open.bg_stroke = Stroke::new(1.0, p.border);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    for wv in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        wv.corner_radius = radius;
        wv.expansion = 0.0;
    }
    // Our palette is the whole look: install it for both egui theme slots
    // and pin the preference, so a light/dark system setting (desktop or
    // browser) does not swap in egui's default visuals.
    ctx.set_visuals_of(egui::Theme::Dark, v.clone());
    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.set_theme(if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(7.0, 2.0);
        s.spacing.menu_margin = Margin::same(4);
        s.spacing.interact_size.y = 20.0;
        s.text_styles = [
            (
                TextStyle::Small,
                FontId::new(10.5, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Heading,
                FontId::new(14.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_are_readable() {
        for kind in ThemeKind::ALL {
            let p = kind.palette();
            let name = kind.code();
            // Body text and drawing ink: WCAG AAA (7:1) or close to it.
            assert!(contrast(p.text, p.panel) >= 7.0, "{name} text");
            assert!(contrast(p.text, p.field) >= 7.0, "{name} field text");
            assert!(contrast(p.ink, p.paper) >= 7.0, "{name} ink");
            // Secondary text, wires, net labels and values: AA (4.5:1).
            for (role, c) in [
                ("text_dim", p.text_dim),
                ("accent", p.accent),
                ("error", p.error),
            ] {
                assert!(contrast(c, p.panel) >= 4.5, "{name} {role}");
            }
            for (role, c) in [
                ("wire", p.wire),
                ("net_label", p.net_label),
                ("value", p.value),
                ("frame", p.frame),
                ("probe", p.probe_text),
            ] {
                let bg = if role == "probe" {
                    p.probe_fill
                } else {
                    p.paper
                };
                assert!(contrast(c, bg) >= 4.5, "{name} {role}");
            }
            // Large or thick marks: 3:1 (WCAG non-text contrast).
            assert!(contrast(p.select, p.paper) >= 3.0, "{name} select");
            assert!(contrast(p.cursor, p.plot_bg) >= 3.0, "{name} cursor");
            for (i, c) in p.traces.iter().enumerate() {
                assert!(contrast(*c, p.plot_bg) >= 3.0, "{name} trace {i}");
            }
            // The sheet stands out from the desk around it.
            assert!(contrast(p.paper, p.desk) >= 1.15, "{name} paper/desk");
        }
    }

    #[test]
    fn theme_codes_round_trip() {
        for kind in ThemeKind::ALL {
            assert_eq!(ThemeKind::from_code(kind.code()), Some(kind));
        }
        assert_eq!(ThemeKind::from_code("neon"), None);
    }

    #[test]
    fn mix_and_contrast_are_sane() {
        let (b, w) = (Color32::BLACK, Color32::WHITE);
        assert_eq!(mix(b, w, 0.0), b);
        assert_eq!(mix(b, w, 1.0), w);
        assert_eq!(mix(b, w, 7.0), w);
        assert!((contrast(b, w) - 21.0).abs() < 0.01);
        assert!((contrast(w, w) - 1.0).abs() < 1e-6);
    }
}
