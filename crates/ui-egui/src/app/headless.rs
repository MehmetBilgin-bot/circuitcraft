//! The whole window without a screen, for tests.

use super::CircuitCraftApp;
use cc_i18n::Lang;
use eframe::App as _;
use egui::vec2;
use std::time::{Duration, Instant};

/// The window without a screen.
pub(super) struct Headless {
    ctx: egui::Context,
    frame: eframe::Frame,
    pub(super) app: CircuitCraftApp,
    time: f64,
}

impl Headless {
    pub(super) fn new() -> Self {
        Self::speaking(Lang::En)
    }

    pub(super) fn speaking(lang: Lang) -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = CircuitCraftApp::with_language(&cc, lang);
        Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            app,
            time: 0.0,
        }
    }

    /// Draws one frame, 0.1 s after the last one; the texts on it.
    pub(super) fn frame(&mut self, events: Vec<egui::Event>) -> String {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1280.0, 800.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, frame));
        out.textures_delta.clear();
        let mut texts = String::new();
        for s in &out.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                texts.push_str(t.galley.text());
                texts.push('\n');
            }
        }
        texts
    }

    pub(super) fn done(&mut self) {
        let start = Instant::now();
        while self.app.running.is_some() {
            assert!(start.elapsed() < Duration::from_secs(60), "still running");
            self.app.look_in(Duration::from_millis(20));
        }
    }

    pub(super) fn logged(&self, text: &str) -> bool {
        self.app.log.iter().any(|l| l.text.contains(text))
    }
}
