//! Fabrication output. Gerber X2/RS-274X and Excellon are public, openly
//! specified formats; this writer is implemented from those specifications.

use crate::board::Board;
use crate::stackup::Layer;
use crate::{GeomError, Result};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Writes copper traces on `layer` as an RS-274X Gerber file (mm, 4.6 format).
/// Pads and pours are not yet emitted.
pub fn gerber_copper(board: &Board, layer: Layer) -> Result<String> {
    if !layer.is_copper() {
        return Err(GeomError::Unsupported(format!(
            "gerber export of non-copper layer {layer:?}"
        )));
    }
    let mut out = String::new();
    let w = |out: &mut String, s: &str| {
        out.push_str(s);
        out.push('\n');
    };
    w(&mut out, "G04 CircuitCraft copper layer*");
    w(&mut out, "%FSLAX46Y46*%");
    w(&mut out, "%MOMM*%");
    w(&mut out, "%LPD*%");
    // One circular aperture per distinct width, numbered deterministically.
    let mut apertures: BTreeMap<i64, usize> = BTreeMap::new();
    for t in board.traces.iter().filter(|t| t.layer == layer) {
        let next = 10 + apertures.len();
        apertures.entry(t.width.0).or_insert(next);
    }
    for (width, d) in &apertures {
        let _ = writeln!(out, "%ADD{d}C,{:.6}*%", *width as f64 / 1e6);
    }
    for t in board.traces.iter().filter(|t| t.layer == layer) {
        let Some(d) = apertures.get(&t.width.0) else {
            continue;
        };
        let _ = writeln!(out, "D{d}*");
        for (k, p) in t.points.iter().enumerate() {
            // 4.6 format in mm == integer nanometres.
            let op = if k == 0 { "D02" } else { "D01" };
            let _ = writeln!(out, "X{}Y{}{op}*", p.x.0, p.y.0);
        }
    }
    w(&mut out, "M02*");
    Ok(out)
}

/// Excellon drill export is planned; see `plan/units/pcb-geom.md`.
pub fn excellon_drills(_board: &Board) -> Result<String> {
    Err(GeomError::Unsupported("Excellon drill export".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Trace;
    use cc_math::geom::Point;
    use cc_math::units::Nm;

    #[test]
    fn writes_gerber() {
        let mut b = Board::default();
        b.traces.push(Trace {
            net: "n1".into(),
            layer: Layer::TopCopper,
            width: Nm(250_000),
            points: vec![Point::new(Nm(0), Nm(0)), Point::new(Nm(1_000_000), Nm(0))],
        });
        let g = gerber_copper(&b, Layer::TopCopper).unwrap();
        assert!(g.contains("%ADD10C,0.250000*%"));
        assert!(g.contains("X1000000Y0D01*"));
        assert!(g.trim_end().ends_with("M02*"));
        assert!(gerber_copper(&b, Layer::TopSilk).is_err());
    }
}
