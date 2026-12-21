# Unit: web
Have:
* `apps/circuitcraft-web` builds for wasm32 (`cargo xtask wasm`) and is bundled
  with trunk (D4): `cd apps/circuitcraft-web && trunk build --release --public-url ./`
  → `dist/` (≈8 MB wasm after `wasm-opt -Oz`). `index.html` holds the canvas
  `circuitcraft` and the `data-trunk rel="rust"` link.
* `.github/workflows/pages.yml` publishes `dist/` to GitHub Pages on pushes to
  `main` (repository setting: Pages source = GitHub Actions).
* Renderer: eframe/wgpu tries WebGPU and falls back to WebGL2; verified in
  headless Chromium with SwiftShader (no WebGPU adapter → WebGL2 path).
* Files: Save downloads `document.export` JSON; Open uses an `<input type=file>`
  and `document.import` (`crates/ui-egui/src/web_file.rs`). Verified with
  Playwright: download → New → upload restores the design.
* Language follows `navigator.language`; choice is kept in localStorage.
Next: MCP over a browser transport (not yet supported), PWA/offline cache,
a smaller wasm (feature-trim wgpu backends).
