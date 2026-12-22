//! `cargo xtask colours`: no Claude/Anthropic brand colours anywhere in the
//! program (maintainer's rule, 2026-12-22, decision D36).
//!
//! Every colour literal in `crates/` and `apps/` is checked: `rgb(..)`,
//! `Color32::from_rgb(..)` / `from_rgba_*(..)`, `[r, g, b, 255]` arrays,
//! CSS `rgb(..)` / `rgba(..)` and `#rrggbb`. A colour fails when it is
//! * in the orange / terracotta / tan hue family (8°–45°, not greyish),
//! * a warm neutral (cream, beige, warm grey: a low-chroma colour with more
//!   red than blue), or
//! * close (CIE76 ΔE < 12) to one of the brand tones below.
//!
//! Only the reference list in this file names those colours.

use std::path::Path;

/// The public Claude / Anthropic brand palette: the colours the program
/// must stay away from. The tones are checked by distance; the brand's
/// neutrals (listed in the tests) are all warm-tinted, which the
/// warm-neutral rule refuses (a pure or cool white or grey stays allowed).
const BRAND_TONES: [(&str, (u8, u8, u8)); 6] = [
    ("Claude orange", (217, 119, 87)),
    ("Claude orange", (218, 119, 86)),
    ("Crail", (193, 95, 60)),
    ("Book Cloth", (204, 120, 92)),
    ("Kraft", (212, 162, 127)),
    ("Manilla", (235, 219, 188)),
];

/// egui colour constants that are brand-like.
const NAMED: [&str; 3] = ["Color32::ORANGE", "Color32::BROWN", "Color32::KHAKI"];

/// Why `c` is not allowed, if it is not.
pub fn verdict((r, g, b): (u8, u8, u8)) -> Option<String> {
    let (rf, gf, bf) = (f64::from(r), f64::from(g), f64::from(b));
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let chroma = max - min;
    if max > 0.0 && chroma / max >= 0.25 && max >= 0.2 * 255.0 {
        let hue = if max == rf {
            60.0 * ((gf - bf) / chroma)
        } else if max == gf {
            60.0 * ((bf - rf) / chroma + 2.0)
        } else {
            60.0 * ((rf - gf) / chroma + 4.0)
        };
        let hue = hue.rem_euclid(360.0);
        if (8.0..45.0).contains(&hue) {
            return Some(format!(
                "orange / terracotta / tan hue ({hue:.0}°) — brand-like"
            ));
        }
    }
    if chroma <= 40.0 && i16::from(r) > i16::from(b) + 2 && max >= 20.0 {
        return Some("warm neutral (cream / beige / warm grey) — brand-like".into());
    }
    let lab = to_lab((r, g, b));
    BRAND_TONES.iter().find_map(|(name, c)| {
        let o = to_lab(*c);
        let d = ((lab.0 - o.0).powi(2) + (lab.1 - o.1).powi(2) + (lab.2 - o.2).powi(2)).sqrt();
        (d < 12.0).then(|| format!("too close to the brand colour {name} (ΔE {d:.1})"))
    })
}

/// sRGB (D65) to CIE L*a*b*.
fn to_lab((r, g, b): (u8, u8, u8)) -> (f64, f64, f64) {
    let lin = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    let f = |t: f64| {
        if t > 216.0 / 24_389.0 {
            t.cbrt()
        } else {
            (24_389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

/// Leading decimal integers of `s`, separated by commas/spaces.
fn ints(s: &str, n: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(n);
    let mut rest = s.trim_start();
    while out.len() < n {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        out.push(digits.parse::<u8>().ok()?);
        rest = rest.get(digits.len()..)?.trim_start();
        if out.len() < n {
            rest = rest.strip_prefix(',')?.trim_start();
        }
    }
    Some(out)
}

/// Colour literals on one line of source.
pub fn colours_in(line: &str) -> Vec<(u8, u8, u8)> {
    let mut found = Vec::new();
    // `rgb(` also covers `Color32::from_rgb(`.
    for call in [
        "from_rgba_unmultiplied(",
        "from_rgba_premultiplied(",
        "rgb(",
        "rgba(",
    ] {
        let mut from = 0;
        while let Some(i) = line.get(from..).and_then(|t| t.find(call)) {
            let start = from + i + call.len();
            if let Some(v) = line.get(start..).and_then(|t| ints(t, 3))
                && let [r, g, b] = v.as_slice()
            {
                found.push((*r, *g, *b));
            }
            from = start;
        }
    }
    // `[r, g, b, 255]` arrays (opaque RGBA constants).
    let mut from = 0;
    while let Some(i) = line.get(from..).and_then(|t| t.find('[')) {
        let start = from + i + 1;
        if let Some(v) = line.get(start..).and_then(|t| ints(t, 4))
            && let [r, g, b, 255] = v.as_slice()
        {
            found.push((*r, *g, *b));
        }
        from = start;
    }
    // `#rrggbb` (HTML/CSS/SVG and strings).
    let bytes = line.as_bytes();
    for (i, _) in line.match_indices('#') {
        let hex = line.get(i + 1..i + 7);
        let next = bytes.get(i + 7).copied();
        if let Some(h) = hex
            && h.chars().all(|c| c.is_ascii_hexdigit())
            && !next.is_some_and(|c| c.is_ascii_hexdigit())
            && let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(h.get(0..2).unwrap_or(""), 16),
                u8::from_str_radix(h.get(2..4).unwrap_or(""), 16),
                u8::from_str_radix(h.get(4..6).unwrap_or(""), 16),
            )
        {
            found.push((r, g, b));
        }
    }
    found
}

pub fn run(root: &Path) -> crate::Result {
    const EXT: [&str; 7] = ["rs", "html", "css", "js", "svg", "toml", "yml"];
    let mut files = Vec::new();
    for d in ["crates", "apps"] {
        crate::walk(&root.join(d), &mut files);
    }
    let mut bad = Vec::new();
    let mut checked = 0usize;
    for p in &files {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !EXT.contains(&ext) || p.components().any(|c| c.as_os_str() == "dist") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(p) else {
            continue;
        };
        let shown = p.strip_prefix(root).unwrap_or(p).display().to_string();
        for (n, line) in text.lines().enumerate() {
            for name in NAMED {
                if line.contains(name) {
                    bad.push(format!("{shown}:{}: {name} — brand-like", n + 1));
                }
            }
            for c in colours_in(line) {
                checked += 1;
                if let Some(why) = verdict(c) {
                    bad.push(format!(
                        "{shown}:{}: #{:02x}{:02x}{:02x} {why}",
                        n + 1,
                        c.0,
                        c.1,
                        c.2
                    ));
                }
            }
        }
    }
    if bad.is_empty() {
        println!("colours: {checked} colour literals checked, none brand-like");
        Ok(())
    } else {
        Err(format!(
            "Claude/Anthropic brand-like colours (not allowed anywhere, D36):\n  {}",
            bad.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRAND_NEUTRALS: [(&str, (u8, u8, u8)); 6] = [
        ("Oat", (227, 218, 204)),
        ("Pampas", (244, 243, 238)),
        ("Ivory", (250, 249, 245)),
        ("Cream", (240, 238, 230)),
        ("Cloudy", (177, 173, 161)),
        ("Dark olive text", (61, 57, 41)),
    ];

    #[test]
    fn brand_colours_and_their_family_are_refused() {
        for (_, c) in BRAND_TONES.iter().chain(&BRAND_NEUTRALS) {
            assert!(verdict(*c).is_some(), "{c:?}");
        }
        // The colours the round-28 palettes had.
        for c in [
            (156, 64, 0),
            (214, 110, 0),
            (252, 251, 247),
            (200, 198, 190),
            (255, 241, 196),
            (92, 62, 0),
            (200, 90, 0),
            (184, 112, 0),
            (240, 160, 80),
            (255, 176, 64),
            (255, 226, 150),
        ] {
            assert!(verdict(c).is_some(), "{c:?}");
        }
    }

    #[test]
    fn neutral_and_other_hues_pass() {
        for c in [
            (255, 255, 255),
            (0, 0, 0),
            (17, 18, 20),
            (214, 216, 220),
            (36, 42, 52),
            (186, 44, 36),
            (200, 52, 70),
            (255, 40, 40),
            (14, 116, 92),
            (118, 48, 168),
            (0, 106, 222),
            (128, 100, 0),
            (226, 196, 60),
            (31, 104, 196),
        ] {
            assert_eq!(verdict(c), None, "{c:?}");
        }
    }

    #[test]
    fn literals_are_found_in_code_and_css() {
        assert_eq!(
            colours_in("    paper: rgb(252, 251, 247),"),
            [(252, 251, 247)]
        );
        assert_eq!(
            colours_in("Color32::from_rgba_unmultiplied(255, 60, 40, (90.0 * k) as u8)"),
            [(255, 60, 40)]
        );
        assert_eq!(
            colours_in("const BG: Rgba = [252, 251, 247, 255];"),
            [(252, 251, 247)]
        );
        assert_eq!(
            colours_in("body { background: #d6d8dc; }"),
            [(214, 216, 220)]
        );
        assert!(colours_in("#[derive(Debug)] let a = [1, 2, 3];").is_empty());
        assert!(colours_in("#abcdef12 is not a colour").is_empty());
    }
}
