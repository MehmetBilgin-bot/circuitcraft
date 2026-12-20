//! Theme tokens. All colours and spacing used by the UI come from here.

use egui::{Color32, CornerRadius, Stroke, Visuals};

pub struct Tokens {
    pub bg_canvas: Color32,
    pub bg_panel: Color32,
    pub grid: Color32,
    pub ink: Color32,
    pub wire: Color32,
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub traces: [Color32; 6],
    pub spacing: f32,
    pub radius: u8,
}

pub const DARK: Tokens = Tokens {
    bg_canvas: Color32::from_rgb(18, 22, 28),
    bg_panel: Color32::from_rgb(26, 31, 38),
    grid: Color32::from_rgb(40, 48, 58),
    ink: Color32::from_rgb(220, 226, 232),
    wire: Color32::from_rgb(90, 200, 140),
    accent: Color32::from_rgb(0, 170, 230),
    ok: Color32::from_rgb(90, 200, 120),
    warn: Color32::from_rgb(240, 180, 40),
    error: Color32::from_rgb(235, 80, 90),
    traces: [
        Color32::from_rgb(255, 196, 0),
        Color32::from_rgb(0, 190, 255),
        Color32::from_rgb(255, 90, 120),
        Color32::from_rgb(140, 230, 90),
        Color32::from_rgb(200, 140, 255),
        Color32::from_rgb(255, 140, 60),
    ],
    spacing: 6.0,
    radius: 4,
};

pub fn apply(ctx: &egui::Context, t: &Tokens) {
    let mut v = Visuals::dark();
    v.panel_fill = t.bg_panel;
    v.window_fill = t.bg_panel;
    v.extreme_bg_color = t.bg_canvas;
    v.selection.bg_fill = t.accent.gamma_multiply(0.5);
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(t.radius);
    v.widgets.inactive.corner_radius = CornerRadius::same(t.radius);
    v.widgets.hovered.corner_radius = CornerRadius::same(t.radius);
    v.widgets.active.corner_radius = CornerRadius::same(t.radius);
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| s.spacing.item_spacing = egui::vec2(t.spacing, t.spacing));
}
