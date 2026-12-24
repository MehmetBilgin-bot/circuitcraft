//! Headless capture. Images are for display and preview only; every
//! verification command works on exact data, never on pixels.
//!
//! Backend order is GPU → software adapter → CPU rasteriser. The engine crate
//! must not depend on wgpu, so GPU/software-adapter backends are injected by
//! higher layers through [`CaptureBackend`]; the built-in chain therefore
//! records them as unavailable and renders with the CPU rasteriser.

use crate::{EngineError, Result};
use cc_doc::Document;
use cc_pcb_geom::symbol::SymShape;
use cc_spice_core::{AcResult, TranResult};

pub enum Scene<'a> {
    Schematic {
        doc: &'a Document,
    },
    Scope {
        result: &'a TranResult,
        signals: Vec<String>,
    },
    /// Bode magnitude plot (dB vs. log frequency) of an AC result.
    Bode {
        result: &'a AcResult,
        signals: Vec<String>,
    },
}

/// RGBA8 image.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub trait CaptureBackend {
    fn name(&self) -> &'static str;
    fn render(&self, scene: &Scene<'_>, width: u32, height: u32) -> Result<Image>;
}

pub struct RenderOutput {
    pub png: Vec<u8>,
    pub backend: &'static str,
    pub fallback_chain: Vec<String>,
}

pub const MAX_DIM: u32 = 4096;

/// Renders with the default chain (CPU rasteriser after recording the
/// unavailable GPU and software-adapter backends).
pub fn render_png(scene: &Scene<'_>, width: u32, height: u32) -> Result<RenderOutput> {
    render_png_with(&[], scene, width, height)
}

/// Tries `backends` in order, then the CPU rasteriser.
pub fn render_png_with(
    backends: &[&dyn CaptureBackend],
    scene: &Scene<'_>,
    width: u32,
    height: u32,
) -> Result<RenderOutput> {
    if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM {
        return Err(EngineError::InvalidParams(format!(
            "image size must be 1..={MAX_DIM}"
        )));
    }
    let mut chain = Vec::new();
    if backends.is_empty() {
        chain.push("gpu: unavailable (no GPU backend registered in headless engine)".to_owned());
        chain.push("software-adapter: unavailable (no backend registered)".to_owned());
    }
    for b in backends {
        match b.render(scene, width, height) {
            Ok(img) => {
                return Ok(RenderOutput {
                    png: encode_png(&img)?,
                    backend: b.name(),
                    fallback_chain: chain,
                });
            }
            Err(e) => chain.push(format!("{}: {e}", b.name())),
        }
    }
    let img = CpuRaster.render(scene, width, height)?;
    Ok(RenderOutput {
        png: encode_png(&img)?,
        backend: CpuRaster.name(),
        fallback_chain: chain,
    })
}

pub fn encode_png(img: &Image) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc
            .write_header()
            .map_err(|e| EngineError::Io(e.to_string()))?;
        w.write_image_data(&img.rgba)
            .map_err(|e| EngineError::Io(e.to_string()))?;
    }
    Ok(out)
}

/// Deterministic CPU rasteriser.
pub struct CpuRaster;

type Rgba = [u8; 4];
// The light "paper" palette of the UI (D20), so previews look like the app.
const BG: Rgba = [255, 255, 255, 255];
const GRID: Rgba = [226, 228, 232, 255];
const INK: Rgba = [36, 42, 52, 255];
const WIRE: Rgba = [14, 116, 92, 255];
const TRACE_COLORS: [Rgba; 6] = [
    [31, 104, 196, 255],
    [200, 52, 70, 255],
    [30, 136, 78, 255],
    [128, 78, 196, 255],
    [178, 38, 148, 255],
    [0, 132, 146, 255],
];

struct Canvas {
    w: i64,
    h: i64,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32, bg: Rgba) -> Self {
        let n = (w as usize) * (h as usize);
        let mut px = Vec::with_capacity(n * 4);
        for _ in 0..n {
            px.extend_from_slice(&bg);
        }
        Self {
            w: i64::from(w),
            h: i64::from(h),
            px,
        }
    }

    fn set(&mut self, x: i64, y: i64, c: Rgba) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = ((y * self.w + x) * 4) as usize;
        if let Some(p) = self.px.get_mut(i..i + 4) {
            p.copy_from_slice(&c);
        }
    }

    fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, c: Rgba) {
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            return;
        }
        let steps = (x1 - x0)
            .abs()
            .max((y1 - y0).abs())
            .ceil()
            .clamp(1.0, 20_000.0) as i64;
        for k in 0..=steps {
            let t = k as f64 / steps as f64;
            self.set(
                (x0 + (x1 - x0) * t).round() as i64,
                (y0 + (y1 - y0) * t).round() as i64,
                c,
            );
        }
    }

    /// Fills a convex polygon (pixel centres inside every edge, either
    /// winding).
    fn fill(&mut self, pts: &[(f64, f64)], c: Rgba) {
        if pts.len() < 3 || !pts.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in pts {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let clamp = |v: f64, hi: i64| (v.floor() as i64).clamp(0, hi);
        let (x0, x1) = (clamp(x0, self.w - 1), clamp(x1, self.w - 1));
        let (y0, y1) = (clamp(y0, self.h - 1), clamp(y1, self.h - 1));
        let edges: Vec<((f64, f64), (f64, f64))> = pts
            .iter()
            .zip(pts.iter().cycle().skip(1))
            .map(|(a, b)| (*a, *b))
            .collect();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let sides = edges
                    .iter()
                    .map(|((ax, ay), (bx, by))| (bx - ax) * (py - ay) - (by - ay) * (px - ax));
                let (mut pos, mut neg) = (false, false);
                for s in sides {
                    pos |= s > 0.0;
                    neg |= s < 0.0;
                }
                if !(pos && neg) {
                    self.set(x, y, c);
                }
            }
        }
    }

    fn circle(&mut self, cx: f64, cy: f64, r: f64, c: Rgba) {
        let n = (r * 8.0).clamp(12.0, 512.0) as usize;
        let pt = |k: usize| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            (cx + r * a.cos(), cy + r * a.sin())
        };
        for k in 0..n {
            let (a, b) = (pt(k), pt(k + 1));
            self.line(a.0, a.1, b.0, b.1, c);
        }
    }

    fn into_image(self) -> Image {
        Image {
            width: self.w as u32,
            height: self.h as u32,
            rgba: self.px,
        }
    }
}

impl CaptureBackend for CpuRaster {
    fn name(&self) -> &'static str {
        "cpu-raster"
    }

    fn render(&self, scene: &Scene<'_>, width: u32, height: u32) -> Result<Image> {
        let mut cv = Canvas::new(width, height, BG);
        match scene {
            Scene::Scope { result, signals } => {
                let series: Vec<Vec<f64>> = signals
                    .iter()
                    .filter_map(|s| result.signals.get(s).cloned())
                    .collect();
                draw_plot(&mut cv, &result.time, &series);
            }
            Scene::Bode { result, signals } => {
                let xs: Vec<f64> = result.freq.iter().map(|f| f.log10()).collect();
                let series: Vec<Vec<f64>> = signals
                    .iter()
                    .filter_map(|s| result.signals.get(s))
                    .map(|c| {
                        (0..xs.len())
                            .filter_map(|i| c.get(i))
                            .map(|z| z.db().max(-400.0))
                            .collect()
                    })
                    .collect();
                draw_plot(&mut cv, &xs, &series);
            }
            Scene::Schematic { doc } => draw_schematic(&mut cv, doc),
        }
        Ok(cv.into_image())
    }
}

/// Grid plus one polyline per series over `xs` (auto-scaled on both axes).
fn draw_plot(cv: &mut Canvas, xs: &[f64], series: &[Vec<f64>]) {
    let (w, h) = (cv.w as f64, cv.h as f64);
    let m = 24.0;
    for k in 0..=10 {
        let x = m + (w - 2.0 * m) * k as f64 / 10.0;
        cv.line(x, m, x, h - m, GRID);
    }
    for k in 0..=8 {
        let y = m + (h - 2.0 * m) * k as f64 / 8.0;
        cv.line(m, y, w - m, y, GRID);
    }
    let range = |vals: &mut dyn Iterator<Item = f64>| {
        vals.filter(|v| v.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            })
    };
    let (mut lo, mut hi) = range(&mut series.iter().flat_map(|s| s.iter().copied()));
    let (x0, x1) = range(&mut xs.iter().copied());
    if !(lo.is_finite() && hi.is_finite() && x0.is_finite() && x1.is_finite()) {
        return;
    }
    if hi - lo < 1e-12 {
        hi += 0.5;
        lo -= 0.5;
    }
    let pad = (hi - lo) * 0.05;
    let (lo, hi) = (lo - pad, hi + pad);
    let span = (x1 - x0).max(f64::MIN_POSITIVE);
    let map = |x: f64, v: f64| {
        (
            m + (w - 2.0 * m) * (x - x0) / span,
            h - m - (h - 2.0 * m) * (v - lo) / (hi - lo),
        )
    };
    for (si, s) in series.iter().enumerate() {
        let c = TRACE_COLORS
            .get(si % TRACE_COLORS.len())
            .copied()
            .unwrap_or(INK);
        let pts: Vec<(f64, f64)> = xs.iter().zip(s.iter()).map(|(&x, &v)| map(x, v)).collect();
        for pair in pts.windows(2) {
            if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
                cv.line(a.0, a.1, b.0, b.1, c);
            }
        }
    }
}

/// A bus: three lines side by side.
fn thick_line(cv: &mut Canvas, a: (f64, f64), b: (f64, f64), c: Rgba) {
    for d in [-1.0, 0.0, 1.0] {
        cv.line(a.0 + d, a.1, b.0 + d, b.1, c);
        cv.line(a.0, a.1 + d, b.0, b.1 + d, c);
    }
}

fn draw_schematic(cv: &mut Canvas, doc: &Document) {
    let comps: Vec<_> = doc.schematic.components.values().collect();
    if comps.is_empty() {
        return;
    }
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for c in &comps {
        let (x, y) = (f64::from(c.position.0), f64::from(c.position.1));
        minx = minx.min(x - 4.0);
        maxx = maxx.max(x + 4.0);
        miny = miny.min(y - 4.0);
        maxy = maxy.max(y + 4.0);
        for (x, y) in c.bus_points() {
            let (x, y) = (f64::from(x), f64::from(y));
            minx = minx.min(x - 4.0);
            maxx = maxx.max(x + 4.0);
            miny = miny.min(y - 4.0);
            maxy = maxy.max(y + 4.0);
        }
    }
    let scale = ((cv.w as f64 - 40.0) / (maxx - minx))
        .min((cv.h as f64 - 40.0) / (maxy - miny))
        .max(0.1);
    let to = |x: f64, y: f64| (20.0 + (x - minx) * scale, 20.0 + (y - miny) * scale);
    let pin_pos = |r: &str, pin: &str| -> Option<(f64, f64)> {
        let c = doc.schematic.components.get(r)?;
        let sym = crate::component_symbol(&doc.schematic, c)?;
        let p = sym.pins.iter().find(|p| p.name == pin)?;
        let (x, y) = c.place((p.at.x, p.at.y));
        Some(to(f64::from(x), f64::from(y)))
    };
    for conn in &doc.schematic.connections {
        if let (Some(a), Some(b)) = (
            pin_pos(&conn.a.component, &conn.a.pin),
            pin_pos(&conn.b.component, &conn.b.pin),
        ) {
            // Orthogonal (L-shaped) legs through the wire's bend points.
            let mut points = vec![a];
            points.extend(
                conn.corners
                    .iter()
                    .map(|&(x, y)| to(f64::from(x), f64::from(y))),
            );
            points.push(b);
            let bus = doc.schematic.bus_at(&conn.a).is_some();
            for leg in points.windows(2) {
                if let (Some(p), Some(q)) = (leg.first(), leg.get(1)) {
                    for (a, b) in [((p.0, p.1), (q.0, p.1)), ((q.0, p.1), (q.0, q.1))] {
                        if bus {
                            thick_line(cv, a, b, WIRE);
                        } else {
                            cv.line(a.0, a.1, b.0, b.1, WIRE);
                        }
                    }
                }
            }
        }
    }
    for c in comps {
        let Some(sym) = crate::component_symbol(&doc.schematic, c) else {
            continue;
        };
        let place = |x: f32, y: f32| {
            let (wx, wy) = c.place((x, y));
            (f64::from(wx), f64::from(wy))
        };
        for shape in &sym.shapes {
            match shape {
                SymShape::Polyline(pts) => {
                    for pair in pts.windows(2) {
                        if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
                            let (pa, pb) = (place(a.x, a.y), place(b.x, b.y));
                            let (a, b) = (to(pa.0, pa.1), to(pb.0, pb.1));
                            if c.kind == cc_doc::ComponentKind::Bus {
                                thick_line(cv, a, b, WIRE);
                            } else {
                                cv.line(a.0, a.1, b.0, b.1, INK);
                            }
                        }
                    }
                }
                SymShape::Circle { center, radius } => {
                    let (px, py) = place(center.x, center.y);
                    let (cx, cy) = to(px, py);
                    cv.circle(cx, cy, f64::from(*radius) * scale, INK);
                }
                SymShape::Fill(pts) => {
                    let pts: Vec<(f64, f64)> = pts
                        .iter()
                        .map(|q| {
                            let (px, py) = place(q.x, q.y);
                            to(px, py)
                        })
                        .collect();
                    cv.fill(&pts, INK);
                }
                // The raster capture draws no text.
                SymShape::Text { .. } => {}
            }
        }
    }
}
