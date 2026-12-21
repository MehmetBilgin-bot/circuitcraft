//! Browser entry point. Build with `cargo xtask wasm` (check) or trunk /
//! wasm-bindgen (bundling — see plan/units/web.md). Expects a
//! `<canvas id="circuitcraft">` element.
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;
    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let Some(canvas) = document
            .get_element_by_id("circuitcraft")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        else {
            return;
        };
        let _ = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    let locale = web_sys::window().and_then(|w| w.navigator().language());
                    let lang = cc_ui_egui::detect_language(locale.as_deref());
                    let mut app = cc_ui_egui::CircuitCraftApp::with_language(cc, lang);
                    // A shared link (`#doc=…` / `#example=…`) opens that design.
                    let hash = web_sys::window().and_then(|w| w.location().hash().ok());
                    if let Some(hash) = hash.filter(|h| h.len() > 1) {
                        app.open_link(&hash);
                    }
                    Ok(Box::new(app))
                }),
            )
            .await;
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    // Keep the crate type-checkable on desktop.
    let _ = std::any::type_name::<cc_ui_egui::CircuitCraftApp>();
    eprintln!("circuitcraft-web targets wasm32-unknown-unknown; run `cargo xtask wasm`.");
}
