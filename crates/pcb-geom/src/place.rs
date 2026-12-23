//! Part placement helpers: moving parts off each other onto a grid and
//! fitting a board outline around them. Everything works on exact
//! integer geometry and is deterministic.

use crate::board::{Board, Placement, rects_overlap};
use cc_math::geom::{Point, Rect};
use cc_math::units::Nm;

/// Rings searched around a part's wanted spot before giving up.
const MAX_RING: i64 = 160;

fn snap(v: Nm, grid: Nm) -> Nm {
    if grid.0 <= 0 {
        return v;
    }
    Nm(
        ((v.0 as i128 + grid.0 as i128 / 2).div_euclid(grid.0 as i128) * grid.0 as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64,
    )
}

/// Snaps a point to `grid`.
pub fn snap_point(p: Point, grid: Nm) -> Point {
    Point::new(snap(p.x, grid), snap(p.y, grid))
}

fn grown(r: Rect, by: i64) -> Rect {
    Rect {
        min: Point::new(
            Nm(r.min.x.0.saturating_sub(by)),
            Nm(r.min.y.0.saturating_sub(by)),
        ),
        max: Point::new(
            Nm(r.max.x.0.saturating_add(by)),
            Nm(r.max.y.0.saturating_add(by)),
        ),
    }
}

/// Moves placements `from..` one by one, in order, to the grid point
/// nearest their position where their courtyard (grown by half of `gap`)
/// overlaps no part placed before them on the same side. Placements
/// before `from` stay where they are. A part that finds no room within
/// [`MAX_RING`] grid steps stays put (the DRC reports it).
pub fn legalize(placements: &mut [Placement], from: usize, grid: Nm, gap: Nm) {
    let grid = Nm(grid.0.max(10_000));
    let half = gap.0.max(0) / 2;
    let mut taken: Vec<(bool, Rect)> = placements
        .iter()
        .take(from)
        .filter_map(|p| Some((p.is_bottom(), grown(p.courtyard()?, half))))
        .collect();
    for p in placements.iter_mut().skip(from) {
        let want = snap_point(p.at, grid);
        let Some(court) = p.courtyard() else {
            p.at = want;
            continue;
        };
        // Courtyard relative to the part's origin.
        let rel = Rect {
            min: Point::new(Nm(court.min.x.0 - p.at.x.0), Nm(court.min.y.0 - p.at.y.0)),
            max: Point::new(Nm(court.max.x.0 - p.at.x.0), Nm(court.max.y.0 - p.at.y.0)),
        };
        let at_point = |at: Point| {
            grown(
                Rect {
                    min: Point::new(Nm(at.x.0 + rel.min.x.0), Nm(at.y.0 + rel.min.y.0)),
                    max: Point::new(Nm(at.x.0 + rel.max.x.0), Nm(at.y.0 + rel.max.y.0)),
                },
                half,
            )
        };
        let side = p.is_bottom();
        let free = |r: &Rect| !taken.iter().any(|(s, t)| *s == side && rects_overlap(r, t));
        let mut chosen = want;
        'search: for ring in 0..=MAX_RING {
            let mut spots: Vec<(i64, i64)> = Vec::new();
            for dy in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs().max(dy.abs()) == ring {
                        spots.push((dx, dy));
                    }
                }
            }
            spots.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, -dy, dx));
            for (dx, dy) in spots {
                let at = Point::new(
                    Nm(want.x.0.saturating_add(dx * grid.0)),
                    Nm(want.y.0.saturating_add(dy * grid.0)),
                );
                if free(&at_point(at)) {
                    chosen = at;
                    break 'search;
                }
            }
        }
        p.at = chosen;
        taken.push((side, at_point(chosen)));
    }
}

/// Union of the placements' courtyards.
pub fn extent(placements: &[Placement]) -> Option<Rect> {
    placements
        .iter()
        .filter_map(Placement::courtyard)
        .reduce(|a, b| Rect {
            min: Point::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
            max: Point::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
        })
}

/// Moves every part so the courtyards start `margin` from the origin
/// (by whole grid steps) and sets a rectangular outline from the origin
/// that leaves `margin` on every side, rounded up to whole millimetres.
pub fn fit_outline(board: &mut Board, grid: Nm, margin: Nm) {
    let Some(r) = extent(&board.placements) else {
        return;
    };
    let grid = grid.0.max(10_000);
    // Smallest whole number of grid steps that brings `lo` to `margin`.
    let shift = |lo: i64| {
        let v = margin.0.saturating_sub(lo);
        -((v.saturating_neg()).div_euclid(grid)) * grid
    };
    let (sx, sy) = (shift(r.min.x.0), shift(r.min.y.0));
    for p in &mut board.placements {
        p.at = Point::new(
            Nm(p.at.x.0.saturating_add(sx)),
            Nm(p.at.y.0.saturating_add(sy)),
        );
    }
    let mm = 1_000_000;
    let up = |v: i64| (v.max(mm) + mm - 1) / mm * mm;
    let w = up(r.max.x.0.saturating_add(sx).saturating_add(margin.0));
    let h = up(r.max.y.0.saturating_add(sy).saturating_add(margin.0));
    board.outline = Board::rect_outline(Point::default(), Point::new(Nm(w), Nm(h)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::polygon_contains_rect;
    use crate::footprint::by_name;
    use crate::stackup::Layer;
    use std::collections::BTreeMap;

    fn part(r: &str, x_mm: i64) -> Placement {
        Placement {
            reference: r.into(),
            footprint: by_name("AXIAL-10.16").unwrap(),
            at: Point::new(Nm(x_mm * 1_000_000), Nm(0)),
            layer: Layer::TopCopper,
            rotation: 0,
            value: String::new(),
            nets: BTreeMap::new(),
        }
    }

    #[test]
    fn parts_move_off_each_other_and_the_board_fits_them() {
        let grid = Nm(1_270_000);
        let mut parts = vec![part("R1", 0), part("R2", 0), part("R3", 2), part("R4", 100)];
        legalize(&mut parts, 0, grid, Nm(500_000));
        for (i, a) in parts.iter().enumerate() {
            assert_eq!(a.at.x.0 % grid.0, 0);
            for b in parts.iter().skip(i + 1) {
                assert!(!rects_overlap(
                    &a.courtyard().unwrap(),
                    &b.courtyard().unwrap()
                ));
            }
        }
        // The first part keeps its spot; the far one too (on the grid).
        assert_eq!(parts[0].at, Point::default());
        assert_eq!(parts[3].at.x, Nm(100_330_000));
        let again = {
            let mut p = vec![part("R1", 0), part("R2", 0), part("R3", 2), part("R4", 100)];
            legalize(&mut p, 0, grid, Nm(500_000));
            p
        };
        assert_eq!(again, parts);
        let mut board = Board {
            placements: parts,
            ..Board::default()
        };
        fit_outline(&mut board, grid, Nm(3_000_000));
        let b = board.outline_bounds().unwrap();
        assert_eq!(b.min, Point::default());
        assert_eq!(b.max.x.0 % 1_000_000, 0);
        for p in &board.placements {
            let c = p.courtyard().unwrap();
            assert!(polygon_contains_rect(&board.outline, &c));
            assert!(c.min.x.0 >= 3_000_000 && c.min.y.0 >= 3_000_000);
            assert_eq!(p.at.x.0 % grid.0, 0);
        }
        // Fitting twice changes nothing.
        let before = board.clone();
        fit_outline(&mut board, grid, Nm(3_000_000));
        assert_eq!(board, before);
    }
}
