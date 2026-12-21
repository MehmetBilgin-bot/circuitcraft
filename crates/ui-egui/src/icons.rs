//! Original icons drawn from code (no bundled image assets).

use egui::{Color32, Painter, Pos2, Rect, Stroke, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Resistor,
    Capacitor,
    Inductor,
    Source,
    Ground,
    Diode,
    Led,
    OpAmp,
    Controlled,
    Bode,
    Play,
    Scope,
    Board,
    Agent,
    Undo,
    Redo,
}

/// Paints `icon` inside `rect` with colour `c`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, c: Color32) {
    let s = Stroke::new(1.6, c);
    let at = |x: f32, y: f32| -> Pos2 { rect.min + vec2(rect.width() * x, rect.height() * y) };
    let line = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            pts.iter().map(|(x, y)| at(*x, *y)).collect(),
            s,
        ))
    };
    match icon {
        Icon::Resistor => {
            line(&[
                (0.0, 0.5),
                (0.2, 0.5),
                (0.28, 0.25),
                (0.42, 0.75),
                (0.56, 0.25),
                (0.7, 0.75),
                (0.78, 0.5),
                (1.0, 0.5),
            ]);
        }
        Icon::Capacitor => {
            line(&[(0.0, 0.5), (0.42, 0.5)]);
            line(&[(0.42, 0.15), (0.42, 0.85)]);
            line(&[(0.58, 0.15), (0.58, 0.85)]);
            line(&[(0.58, 0.5), (1.0, 0.5)]);
        }
        Icon::Inductor => {
            line(&[(0.0, 0.6), (0.12, 0.6)]);
            for i in 0..4 {
                let x0 = 0.12 + i as f32 * 0.19;
                let pts: Vec<(f32, f32)> = (0..=8)
                    .map(|k| {
                        let a = std::f32::consts::PI * k as f32 / 8.0;
                        (x0 + 0.095 * (1.0 - a.cos()), 0.6 - 0.3 * a.sin())
                    })
                    .collect();
                line(&pts);
            }
            line(&[(0.88, 0.6), (1.0, 0.6)]);
        }
        Icon::Source => {
            p.circle_stroke(rect.center(), rect.width().min(rect.height()) * 0.4, s);
            line(&[(0.5, 0.25), (0.5, 0.45)]);
            line(&[(0.4, 0.35), (0.6, 0.35)]);
            line(&[(0.4, 0.65), (0.6, 0.65)]);
        }
        Icon::Ground => {
            line(&[(0.5, 0.1), (0.5, 0.5)]);
            line(&[(0.15, 0.5), (0.85, 0.5)]);
            line(&[(0.3, 0.68), (0.7, 0.68)]);
            line(&[(0.43, 0.86), (0.57, 0.86)]);
        }
        Icon::Diode => {
            line(&[(0.0, 0.5), (0.35, 0.5)]);
            p.add(egui::Shape::convex_polygon(
                vec![at(0.35, 0.2), at(0.65, 0.5), at(0.35, 0.8)],
                c,
                Stroke::NONE,
            ));
            line(&[(0.65, 0.2), (0.65, 0.8)]);
            line(&[(0.65, 0.5), (1.0, 0.5)]);
        }
        Icon::Led => {
            line(&[(0.0, 0.6), (0.3, 0.6)]);
            p.add(egui::Shape::convex_polygon(
                vec![at(0.3, 0.35), at(0.58, 0.6), at(0.3, 0.85)],
                c,
                Stroke::NONE,
            ));
            line(&[(0.58, 0.35), (0.58, 0.85)]);
            line(&[(0.58, 0.6), (1.0, 0.6)]);
            line(&[(0.55, 0.25), (0.8, 0.02)]);
            line(&[(0.68, 0.02), (0.8, 0.02), (0.8, 0.14)]);
            line(&[(0.75, 0.3), (1.0, 0.07)]);
            line(&[(0.88, 0.07), (1.0, 0.07), (1.0, 0.19)]);
        }
        Icon::OpAmp => {
            line(&[(0.2, 0.1), (0.9, 0.5), (0.2, 0.9), (0.2, 0.1)]);
            line(&[(0.0, 0.33), (0.2, 0.33)]);
            line(&[(0.0, 0.67), (0.2, 0.67)]);
            line(&[(0.27, 0.33), (0.4, 0.33)]);
            line(&[(0.27, 0.67), (0.4, 0.67)]);
            line(&[(0.335, 0.6), (0.335, 0.74)]);
        }
        Icon::Controlled => {
            line(&[
                (0.5, 0.15),
                (0.8, 0.5),
                (0.5, 0.85),
                (0.2, 0.5),
                (0.5, 0.15),
            ]);
            line(&[(0.5, 0.0), (0.5, 0.15)]);
            line(&[(0.5, 0.85), (0.5, 1.0)]);
            line(&[(0.5, 0.35), (0.5, 0.65)]);
            line(&[(0.4, 0.45), (0.5, 0.35), (0.6, 0.45)]);
        }
        Icon::Bode => {
            p.rect_stroke(rect.shrink(1.0), 2.0, s, egui::StrokeKind::Inside);
            line(&[(0.1, 0.35), (0.5, 0.35), (0.9, 0.8)]);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![at(0.25, 0.15), at(0.85, 0.5), at(0.25, 0.85)],
                c,
                Stroke::NONE,
            ));
        }
        Icon::Scope => {
            p.rect_stroke(rect.shrink(1.0), 2.0, s, egui::StrokeKind::Inside);
            line(&[
                (0.1, 0.6),
                (0.3, 0.6),
                (0.4, 0.25),
                (0.55, 0.75),
                (0.65, 0.4),
                (0.9, 0.4),
            ]);
        }
        Icon::Board => {
            p.rect_stroke(rect.shrink(1.0), 2.0, s, egui::StrokeKind::Inside);
            line(&[(0.2, 0.3), (0.5, 0.3), (0.7, 0.5), (0.7, 0.8)]);
            p.circle_filled(at(0.2, 0.3), 2.0, c);
            p.circle_filled(at(0.7, 0.8), 2.0, c);
        }
        Icon::Agent => {
            p.rect_stroke(
                Rect::from_min_max(at(0.15, 0.25), at(0.85, 0.8)),
                3.0,
                s,
                egui::StrokeKind::Inside,
            );
            p.circle_filled(at(0.37, 0.5), 1.8, c);
            p.circle_filled(at(0.63, 0.5), 1.8, c);
            line(&[(0.5, 0.25), (0.5, 0.1)]);
        }
        Icon::Undo | Icon::Redo => {
            let (a, b) = if icon == Icon::Undo {
                (0.2, 0.8)
            } else {
                (0.8, 0.2)
            };
            line(&[(b, 0.7), (b, 0.45), (a, 0.45)]);
            let d = if icon == Icon::Undo { 0.15 } else { -0.15 };
            line(&[(a + d, 0.3), (a, 0.45), (a + d, 0.6)]);
        }
    }
}

/// A small square button showing `icon`; returns the response.
pub fn button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::click());
    let visuals = ui.style().interact(&resp);
    ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    paint(
        ui.painter(),
        rect.shrink(5.0),
        icon,
        visuals.fg_stroke.color,
    );
    resp.on_hover_text(tooltip)
}
