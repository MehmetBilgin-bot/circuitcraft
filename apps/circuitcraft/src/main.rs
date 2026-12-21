//! CircuitCraft desktop application (wgpu renderer: Vulkan/Wayland/X11 first,
//! Metal on macOS, DX12/Vulkan on Windows).
#![forbid(unsafe_code)]
// Release builds on Windows open no console window next to the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("CircuitCraft")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    // Windowing back-ends may panic when system libraries are missing (e.g.
    // libxkbcommon-x11); turn that into a clean error exit instead of a crash.
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(
            "CircuitCraft",
            options,
            Box::new(|cc| {
                let locale = sys_locale::get_locale();
                let lang = cc_ui_egui::detect_language(locale.as_deref());
                Ok(Box::new(cc_ui_egui::CircuitCraftApp::with_language(
                    cc, lang,
                )))
            }),
        )
    }));
    match run {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            eprintln!("circuitcraft: could not start the user interface: {e}");
            ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!(
                "circuitcraft: the windowing system failed to initialise (see message above)"
            );
            ExitCode::FAILURE
        }
    }
}
