//! Original icons drawn from code (no bundled image assets).

use egui::{Color32, Painter, Pos2, Rect, Stroke, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Resistor,
    Capacitor,
    Inductor,
    Source,
    Ground,
    /// A power port: a bar on a lead.
    Power,
    /// A net label: a flag.
    NetLabel,
    /// A block that opens a sheet: a double-edged box with pins.
    SheetBlock,
    /// A sheet's port: a flag pointed at both ends, on a wire.
    SheetPort,
    /// A bus: a thick line with three wires leaving it.
    Bus,
    /// A bus entry: a slanted stroke from a wire to a bus.
    BusEntry,
    /// Out of a sheet, to the one around it.
    SheetUp,
    Diode,
    Led,
    Zener,
    Npn,
    Pnp,
    Nmos,
    Pmos,
    OpAmp,
    Controlled,
    /// An open switch blade.
    Switch,
    /// A push button: a bridge on a plunger.
    PushButton,
    /// A relay: a coil box linked to a contact.
    Relay,
    /// A fuse: a box on a wire.
    Fuse,
    /// A lamp: a circle with a cross.
    Lamp,
    /// A motor: a circle marked M.
    Motor,
    /// A subcircuit block: a box with pins.
    Subcircuit,
    Bode,
    Play,
    /// Live simulation: a play mark inside a ring.
    Live,
    Scope,
    Board,
    /// A microcontroller: a chip with pins on two sides.
    Chip,
    Agent,
    Undo,
    Redo,
    New,
    Open,
    Save,
    Share,
    Print,
    Rotate,
    Delete,
    Fit,
    Sheet,
    OpPoint,
    Sweep,
    /// Lines of a spectrum, falling with the order.
    Harmonics,
    /// A dimension line between two bounds.
    Measure,
    /// A noise trace.
    Noise,
    /// A bell of bars.
    Histogram,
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
        Icon::Power => {
            line(&[(0.5, 0.35), (0.5, 0.9)]);
            line(&[(0.2, 0.35), (0.8, 0.35)]);
            line(&[(0.5, 0.1), (0.5, 0.2)]);
            line(&[(0.42, 0.15), (0.58, 0.15)]);
        }
        Icon::NetLabel => {
            line(&[
                (0.05, 0.5),
                (0.3, 0.3),
                (0.95, 0.3),
                (0.95, 0.7),
                (0.3, 0.7),
                (0.05, 0.5),
            ]);
        }
        Icon::SheetBlock => {
            for (x0, y0, x1, y1) in [(0.2, 0.12, 0.8, 0.88), (0.34, 0.27, 0.66, 0.73)] {
                line(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]);
            }
            line(&[(0.0, 0.5), (0.2, 0.5)]);
            line(&[(0.8, 0.5), (1.0, 0.5)]);
        }
        Icon::SheetPort => {
            line(&[
                (0.0, 0.5),
                (0.15, 0.28),
                (0.6, 0.28),
                (0.75, 0.5),
                (0.6, 0.72),
                (0.15, 0.72),
                (0.0, 0.5),
            ]);
            line(&[(0.75, 0.5), (1.0, 0.5)]);
        }
        Icon::Bus => {
            for x in [0.2, 0.25, 0.3] {
                line(&[(x, 0.05), (x, 0.95)]);
            }
            for y in [0.15, 0.4, 0.65] {
                line(&[(0.3, y + 0.18), (0.5, y), (1.0, y)]);
            }
        }
        Icon::BusEntry => {
            for x in [0.7, 0.75, 0.8] {
                line(&[(x, 0.05), (x, 0.95)]);
            }
            line(&[(0.0, 0.35), (0.35, 0.35), (0.7, 0.7)]);
        }
        Icon::SheetUp => {
            line(&[(0.1, 0.55), (0.1, 0.9), (0.9, 0.9), (0.9, 0.55)]);
            line(&[(0.5, 0.7), (0.5, 0.1)]);
            line(&[(0.28, 0.34), (0.5, 0.1), (0.72, 0.34)]);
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
        Icon::Zener => {
            line(&[(0.0, 0.5), (0.35, 0.5)]);
            p.add(egui::Shape::convex_polygon(
                vec![at(0.35, 0.2), at(0.65, 0.5), at(0.35, 0.8)],
                c,
                Stroke::NONE,
            ));
            line(&[(0.53, 0.1), (0.65, 0.2), (0.65, 0.8), (0.77, 0.9)]);
            line(&[(0.65, 0.5), (1.0, 0.5)]);
        }
        Icon::Npn | Icon::Pnp => {
            // Base, bar, collector and emitter leads; the emitter arrow
            // points out of the bar for NPN and into it for PNP.
            let npn = icon == Icon::Npn;
            let (upper, lower) = ([(0.35, 0.38), (0.75, 0.12)], [(0.35, 0.62), (0.75, 0.88)]);
            line(&[(0.0, 0.5), (0.35, 0.5)]);
            line(&[(0.35, 0.18), (0.35, 0.82)]);
            line(&[upper[0], upper[1], (0.75, 0.0)]);
            line(&[lower[0], lower[1], (0.75, 1.0)]);
            let [bar, end] = if npn { lower } else { upper };
            let (from, tip) = if npn {
                (
                    bar,
                    (
                        bar.0 + 0.85 * (end.0 - bar.0),
                        bar.1 + 0.85 * (end.1 - bar.1),
                    ),
                )
            } else {
                (
                    end,
                    (bar.0 + 0.2 * (end.0 - bar.0), bar.1 + 0.2 * (end.1 - bar.1)),
                )
            };
            let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
            let len = dx.hypot(dy).max(1e-3);
            let (ux, uy) = (dx / len, dy / len);
            let base = (tip.0 - 0.2 * ux, tip.1 - 0.2 * uy);
            p.add(egui::Shape::convex_polygon(
                vec![
                    at(tip.0, tip.1),
                    at(base.0 - 0.1 * uy, base.1 + 0.1 * ux),
                    at(base.0 + 0.1 * uy, base.1 - 0.1 * ux),
                ],
                c,
                Stroke::NONE,
            ));
        }
        Icon::Nmos | Icon::Pmos => {
            // Gate plate, broken channel, drain/source leads and the bulk
            // arrow (into the channel for n-channel, out for p-channel).
            let n = icon == Icon::Nmos;
            let (src, drn) = if n { (0.75, 0.25) } else { (0.25, 0.75) };
            line(&[(0.0, src), (0.3, src)]);
            line(&[(0.3, 0.2), (0.3, 0.8)]);
            for (a, b) in [(0.15, 0.35), (0.42, 0.58), (0.65, 0.85)] {
                line(&[(0.45, a), (0.45, b)]);
            }
            line(&[(0.45, drn), (0.8, drn), (0.8, if n { 0.0 } else { 1.0 })]);
            line(&[(0.45, src), (0.8, src), (0.8, if n { 1.0 } else { 0.0 })]);
            line(&[(0.45, 0.5), (0.8, 0.5), (0.8, src)]);
            let (tip, back) = if n { (0.47, 0.67) } else { (0.78, 0.58) };
            p.add(egui::Shape::convex_polygon(
                vec![at(tip, 0.5), at(back, 0.4), at(back, 0.6)],
                c,
                Stroke::NONE,
            ));
        }
        Icon::OpAmp => {
            line(&[(0.2, 0.1), (0.9, 0.5), (0.2, 0.9), (0.2, 0.1)]);
            line(&[(0.0, 0.33), (0.2, 0.33)]);
            line(&[(0.0, 0.67), (0.2, 0.67)]);
            line(&[(0.27, 0.33), (0.4, 0.33)]);
            line(&[(0.27, 0.67), (0.4, 0.67)]);
            line(&[(0.335, 0.6), (0.335, 0.74)]);
        }
        Icon::Subcircuit => {
            line(&[
                (0.22, 0.15),
                (0.78, 0.15),
                (0.78, 0.85),
                (0.22, 0.85),
                (0.22, 0.15),
            ]);
            line(&[(0.0, 0.35), (0.22, 0.35)]);
            line(&[(0.0, 0.65), (0.22, 0.65)]);
            line(&[(0.78, 0.5), (1.0, 0.5)]);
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
        Icon::Live => {
            let r = rect.width().min(rect.height()) * 0.46;
            p.circle_stroke(rect.center(), r, s);
            p.add(egui::Shape::convex_polygon(
                vec![at(0.4, 0.3), at(0.72, 0.5), at(0.4, 0.7)],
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
        Icon::Chip => {
            p.rect_stroke(
                Rect::from_min_max(at(0.3, 0.15), at(0.7, 0.85)),
                1.5,
                s,
                egui::StrokeKind::Inside,
            );
            for y in [0.3, 0.5, 0.7] {
                line(&[(0.1, y), (0.3, y)]);
                line(&[(0.7, y), (0.9, y)]);
            }
            p.circle_filled(at(0.42, 0.27), 1.2, c);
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
        Icon::New => {
            line(&[
                (0.24, 0.08),
                (0.6, 0.08),
                (0.8, 0.28),
                (0.8, 0.92),
                (0.24, 0.92),
                (0.24, 0.08),
            ]);
            line(&[(0.6, 0.08), (0.6, 0.28), (0.8, 0.28)]);
        }
        Icon::Open => {
            line(&[
                (0.08, 0.84),
                (0.08, 0.22),
                (0.38, 0.22),
                (0.46, 0.32),
                (0.84, 0.32),
                (0.84, 0.44),
            ]);
            line(&[
                (0.08, 0.84),
                (0.24, 0.46),
                (0.94, 0.46),
                (0.78, 0.84),
                (0.08, 0.84),
            ]);
        }
        Icon::Save => {
            line(&[
                (0.14, 0.12),
                (0.74, 0.12),
                (0.88, 0.26),
                (0.88, 0.88),
                (0.14, 0.88),
                (0.14, 0.12),
            ]);
            line(&[(0.3, 0.12), (0.3, 0.36), (0.64, 0.36), (0.64, 0.12)]);
            line(&[(0.3, 0.88), (0.3, 0.6), (0.72, 0.6), (0.72, 0.88)]);
        }
        Icon::Switch => {
            line(&[(0.0, 0.62), (0.28, 0.62)]);
            line(&[(0.3, 0.62), (0.72, 0.3)]);
            line(&[(0.74, 0.62), (1.0, 0.62)]);
            p.circle_stroke(at(0.3, 0.62), rect.width() * 0.05, s);
            p.circle_stroke(at(0.74, 0.62), rect.width() * 0.05, s);
        }
        Icon::PushButton => {
            line(&[(0.0, 0.72), (0.3, 0.72)]);
            line(&[(0.7, 0.72), (1.0, 0.72)]);
            line(&[(0.22, 0.52), (0.78, 0.52)]);
            line(&[(0.5, 0.52), (0.5, 0.16)]);
            line(&[(0.34, 0.16), (0.66, 0.16)]);
        }
        Icon::Relay => {
            line(&[
                (0.04, 0.28),
                (0.38, 0.28),
                (0.38, 0.72),
                (0.04, 0.72),
                (0.04, 0.28),
            ]);
            line(&[(0.62, 0.9), (0.62, 0.72), (0.92, 0.36)]);
            line(&[(0.96, 0.9), (0.96, 0.62)]);
            line(&[(0.38, 0.5), (0.48, 0.52)]);
            line(&[(0.58, 0.54), (0.68, 0.56)]);
        }
        Icon::Fuse => {
            line(&[(0.0, 0.5), (1.0, 0.5)]);
            line(&[
                (0.24, 0.32),
                (0.76, 0.32),
                (0.76, 0.68),
                (0.24, 0.68),
                (0.24, 0.32),
            ]);
        }
        Icon::Lamp => {
            let r = rect.width().min(rect.height()) * 0.32;
            p.circle_stroke(rect.center(), r, s);
            line(&[(0.0, 0.5), (0.18, 0.5)]);
            line(&[(0.82, 0.5), (1.0, 0.5)]);
            line(&[(0.27, 0.27), (0.73, 0.73)]);
            line(&[(0.27, 0.73), (0.73, 0.27)]);
        }
        Icon::Motor => {
            let r = rect.width().min(rect.height()) * 0.36;
            p.circle_stroke(rect.center(), r, s);
            line(&[
                (0.36, 0.66),
                (0.36, 0.34),
                (0.5, 0.52),
                (0.64, 0.34),
                (0.64, 0.66),
            ]);
        }
        Icon::Print => {
            // Paper in, printer body, printed sheet out.
            line(&[(0.3, 0.36), (0.3, 0.12), (0.7, 0.12), (0.7, 0.36)]);
            line(&[
                (0.3, 0.7),
                (0.12, 0.7),
                (0.12, 0.36),
                (0.88, 0.36),
                (0.88, 0.7),
                (0.7, 0.7),
            ]);
            line(&[
                (0.3, 0.56),
                (0.3, 0.9),
                (0.7, 0.9),
                (0.7, 0.56),
                (0.3, 0.56),
            ]);
            line(&[(0.38, 0.68), (0.62, 0.68)]);
            line(&[(0.38, 0.78), (0.56, 0.78)]);
        }
        Icon::Share => {
            let nodes = [(0.74, 0.22), (0.26, 0.5), (0.74, 0.78)];
            line(&[nodes[0], nodes[1], nodes[2]]);
            for (x, y) in nodes {
                p.circle_filled(at(x, y), rect.width() * 0.1, c);
            }
        }
        Icon::Rotate => {
            let center = at(0.5, 0.54);
            let r = rect.width() * 0.32;
            let pts: Vec<Pos2> = (0..=18)
                .map(|k| {
                    let a = -1.2 + 4.6 * k as f32 / 18.0;
                    center + vec2(a.cos(), a.sin()) * r
                })
                .collect();
            let end = pts.first().copied();
            p.add(egui::Shape::line(pts, s));
            if let Some(e) = end {
                let w = rect.width() * 0.16;
                p.add(egui::Shape::line(
                    vec![e + vec2(-w, -w * 0.2), e, e + vec2(w * 0.1, w)],
                    s,
                ));
            }
        }
        Icon::Delete => {
            line(&[(0.24, 0.24), (0.76, 0.76)]);
            line(&[(0.76, 0.24), (0.24, 0.76)]);
        }
        Icon::Fit => {
            for (x, y, dx, dy) in [
                (0.12, 0.12, 1.0, 1.0),
                (0.88, 0.12, -1.0, 1.0),
                (0.12, 0.88, 1.0, -1.0),
                (0.88, 0.88, -1.0, -1.0),
            ] {
                line(&[(x + 0.26 * dx, y), (x, y), (x, y + 0.26 * dy)]);
            }
            p.rect_stroke(
                Rect::from_min_max(at(0.36, 0.36), at(0.64, 0.64)),
                1.0,
                s,
                egui::StrokeKind::Middle,
            );
        }
        Icon::Sheet => {
            p.rect_stroke(
                Rect::from_min_max(at(0.06, 0.16), at(0.94, 0.84)),
                0.0,
                s,
                egui::StrokeKind::Middle,
            );
            line(&[(0.5, 0.84), (0.5, 0.66), (0.94, 0.66)]);
        }
        Icon::OpPoint => {
            p.circle_stroke(at(0.5, 0.5), rect.width() * 0.4, s);
            line(&[(0.34, 0.32), (0.5, 0.7), (0.66, 0.32)]);
        }
        Icon::Sweep => {
            line(&[(0.12, 0.08), (0.12, 0.88), (0.94, 0.88)]);
            line(&[
                (0.12, 0.84),
                (0.4, 0.8),
                (0.56, 0.68),
                (0.66, 0.44),
                (0.72, 0.2),
                (0.75, 0.08),
            ]);
        }
        Icon::Measure => {
            line(&[(0.08, 0.14), (0.08, 0.86)]);
            line(&[(0.92, 0.14), (0.92, 0.86)]);
            line(&[(0.2, 0.5), (0.8, 0.5)]);
            line(&[(0.34, 0.34), (0.18, 0.5), (0.34, 0.66)]);
            line(&[(0.66, 0.34), (0.82, 0.5), (0.66, 0.66)]);
        }
        Icon::Harmonics => {
            line(&[(0.06, 0.9), (0.94, 0.9)]);
            for (x, top) in [(0.2, 0.08), (0.4, 0.5), (0.6, 0.36), (0.8, 0.7)] {
                line(&[(x, top), (x, 0.9)]);
            }
        }
        Icon::Noise => {
            line(&[
                (0.05, 0.55),
                (0.15, 0.35),
                (0.24, 0.7),
                (0.33, 0.2),
                (0.42, 0.62),
                (0.5, 0.42),
                (0.6, 0.88),
                (0.69, 0.3),
                (0.78, 0.6),
                (0.87, 0.42),
                (0.95, 0.55),
            ]);
        }
        Icon::Histogram => {
            line(&[(0.06, 0.9), (0.94, 0.9)]);
            for (x, top) in [
                (0.18, 0.66),
                (0.34, 0.34),
                (0.5, 0.1),
                (0.66, 0.4),
                (0.82, 0.72),
            ] {
                p.rect_filled(
                    Rect::from_min_max(at(x - 0.06, top), at(x + 0.06, 0.9)),
                    0.0,
                    c,
                );
            }
        }
    }
}

/// A flat toolbar button showing `icon` (framed only when hovered or
/// pressed); returns the response.
pub fn button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> egui::Response {
    tool_button(ui, icon, tooltip, false)
}

/// Like [`button`], drawn pressed while `active` (an armed tool).
pub fn tool_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
    let visuals = ui.style().interact_selectable(&resp, active);
    if active || resp.hovered() || resp.is_pointer_button_down_on() {
        let radius = crate::theme::RADIUS;
        ui.painter().rect_filled(rect, radius, visuals.weak_bg_fill);
        ui.painter()
            .rect_stroke(rect, radius, visuals.bg_stroke, egui::StrokeKind::Inside);
    }
    paint(
        ui.painter(),
        rect.shrink(4.0),
        icon,
        ui.visuals().widgets.inactive.fg_stroke.color,
    );
    resp.on_hover_text(tooltip)
}
