//! The bulk junctions of a BSIM4 transistor (chapters "Asymmetric MOS
//! junction diode models" and "Layout-dependent parasitics"): forward
//! current, breakdown, trap-assisted tunnelling and depletion charge of
//! the bottom, the isolation-side and the gate-side sidewall.

use super::card::{Bsim4Card, Bsim4Geometry};
use super::check;
use crate::circuit::silicon_gap;
use crate::mna::{depletion_charge, exp_linear_above};
use crate::mosfet::Channel;

/// Trap-assisted tunnelling of one junction component.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Traps {
    current: f64,
    nvt: f64,
    /// Voltage that limits the field dependence.
    vts: f64,
}

/// Capacitance of one junction component.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Depletion {
    cj: f64,
    pb: f64,
    mj: f64,
}

/// A bulk junction of all parallel transistors together.
#[derive(Debug, Clone, PartialEq)]
pub struct Junction {
    pub(crate) channel: Channel,
    /// Saturation current (A).
    is: f64,
    /// Emission coefficient times kT/q (V).
    nvt: f64,
    /// Voltage above which the current goes on as its tangent.
    knee: f64,
    breakdown: Option<Breakdown>,
    traps: [Traps; 3],
    depletion: [Depletion; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Breakdown {
    bv: f64,
    xjbv: f64,
    /// Voltage (negative) below which it goes on as its tangent.
    knee: f64,
}

/// Temperature and gate-edge width for the junctions of a transistor.
pub(super) struct Heat {
    pub t: f64,
    pub t0: f64,
    pub vtm: f64,
    pub vtm0: f64,
    pub weff_cj: f64,
}

/// The parameter names of one side, in the order they are read.
struct Names {
    density: [&'static str; 3],
    /// `NJ`, `XTI`, `IJTHFWD`, `IJTHREV`, `BV`, `XJBV`.
    law: [&'static str; 6],
    traps: [[&'static str; 5]; 3],
    depletion: [[&'static str; 3]; 3],
}

const SOURCE: Names = Names {
    density: ["jss", "jsws", "jswgs"],
    law: ["njs", "xtis", "ijthsfwd", "ijthsrev", "bvs", "xjbvs"],
    traps: [
        ["jtss", "njts", "xtss", "vtss", "tnjts"],
        ["jtssws", "njtssw", "xtssws", "vtssws", "tnjtssw"],
        ["jtsswgs", "njtsswg", "xtsswgs", "vtsswgs", "tnjtsswg"],
    ],
    depletion: [
        ["cjs", "pbs", "mjs"],
        ["cjsws", "pbsws", "mjsws"],
        ["cjswgs", "pbswgs", "mjswgs"],
    ],
};

const DRAIN: Names = Names {
    density: ["jsd", "jswd", "jswgd"],
    law: ["njd", "xtid", "ijthdfwd", "ijthdrev", "bvd", "xjbvd"],
    traps: [
        ["jtsd", "njtsd", "xtsd", "vtsd", "tnjtsd"],
        ["jtsswd", "njtsswd", "xtsswd", "vtsswd", "tnjtsswd"],
        ["jtsswgd", "njtsswgd", "xtsswgd", "vtsswgd", "tnjtsswgd"],
    ],
    depletion: [
        ["cjd", "pbd", "mjd"],
        ["cjswd", "pbswd", "mjswd"],
        ["cjswgd", "pbswgd", "mjswgd"],
    ],
};

/// Temperature coefficients of capacitance and potential of the three
/// components.
const DRIFT: [[&str; 2]; 3] = [["tcj", "tpb"], ["tcjsw", "tpbsw"], ["tcjswg", "tpbswg"]];

/// Areas and perimeters (without the gate edges) of the diffusions as the
/// design rules draw them: `[drain, source]` as `(area, perimeter)`.
fn drawn(card: &Bsim4Card, g: &Bsim4Geometry, w: f64) -> [(f64, f64); 2] {
    let mode = g.geomod.unwrap_or(card.or("geomod", 0.0)) as u8;
    let dmcgt = card.fixed("dmcgt");
    let dmcg = card.fixed("dmcg");
    let dmci = card.or("dmci", dmcg);
    let (gate, merged) = (dmcg - dmcgt, card.fixed("dmdg") - dmcgt);
    // One diffusion that is isolated, shared or merged, seen from one gate.
    let isolated = ((gate + dmci) * w, 2.0 * (gate + dmci) + w);
    let shared = (gate * w, 2.0 * gate);
    let merged = (merged * w, 2.0 * merged);
    // Number of diffusions at the ends and between fingers.
    let odd = g.nf % 2.0 == 1.0;
    let (ends, inside) = if odd {
        ([1.0, 1.0], [(g.nf - 1.0) / 2.0; 2])
    } else if g.min == 1.0 {
        ([2.0, 0.0], [g.nf / 2.0 - 1.0, g.nf / 2.0])
    } else {
        ([0.0, 2.0], [g.nf / 2.0, g.nf / 2.0 - 1.0])
    };
    let kinds = match mode {
        0 => [isolated, isolated],
        1 => [shared, isolated],
        2 => [isolated, shared],
        3 => [shared, shared],
        4 => [merged, isolated],
        5 => [merged, shared],
        6 => [isolated, merged],
        7 => [shared, merged],
        8 => [merged, merged],
        _ => [shared, shared],
    };
    let mut out = [(0.0, 0.0); 2];
    for (side, (slot, ((kind, end), inner))) in out
        .iter_mut()
        .zip(kinds.into_iter().zip(ends).zip(inside))
        .enumerate()
    {
        // Two fingers share an inner diffusion, so each has one side of it.
        let mut area = kind.0 * end + 2.0 * shared.0 * inner;
        let mut perimeter = kind.1 * end + 2.0 * shared.1 * inner;
        // 9 and 10: one of the two source (drain) ends is isolated.
        if (mode, side) == (9, 1) || (mode, side) == (10, 0) {
            area += isolated.0 - shared.0;
            perimeter += isolated.1 - shared.1;
        }
        *slot = (area.max(0.0), perimeter.max(0.0));
    }
    out
}

impl Junction {
    /// The drain and the source junction of a transistor.
    pub(super) fn pair(
        card: &Bsim4Card,
        g: &Bsim4Geometry,
        heat: &Heat,
    ) -> Result<[Junction; 2], String> {
        let [(ad, pd), (as_, ps)] = drawn(card, g, heat.weff_cj);
        let gate = heat.weff_cj * g.nf;
        // `PERMOD=1`: a given perimeter has the gate edge in it.
        let given = |p: f64| {
            if card.selector("permod") == 1 {
                (p - gate).max(0.0)
            } else {
                p
            }
        };
        let side = |names: &Names, area: f64, perimeter: f64| {
            Junction::new(card, names, heat, [area * g.m, perimeter * g.m, gate * g.m])
        };
        Ok([
            side(&DRAIN, g.ad.unwrap_or(ad), g.pd.map_or(pd, given))?,
            side(&SOURCE, g.as_.unwrap_or(as_), g.ps.map_or(ps, given))?,
        ])
    }

    fn new(
        card: &Bsim4Card,
        names: &Names,
        heat: &Heat,
        sizes: [f64; 3],
    ) -> Result<Junction, String> {
        let ratio = heat.t / heat.t0;
        let (rise, dt) = (ratio - 1.0, heat.t - heat.t0);
        let gap0 = silicon_gap(heat.t0) / heat.vtm0;
        let gap = silicon_gap(heat.t) / heat.vtm;
        let [nj, xti, forward, reverse, bv, xjbv] = names.law.map(|n| card.fixed(n));
        check(nj, 0.1, 100.0, "junction emission coefficient NJS/NJD")?;
        check(
            forward,
            0.0,
            1e6,
            "junction limit current IJTHSFWD/IJTHDFWD (A)",
        )?;
        check(
            reverse,
            0.0,
            1e6,
            "junction limit current IJTHSREV/IJTHDREV (A)",
        )?;
        check(xjbv, 0.0, 1e6, "breakdown coefficient XJBVS/XJBVD")?;
        let hotter = if dt == 0.0 {
            1.0
        } else {
            ((gap0 - gap + xti * ratio.ln()) / nj).exp()
        };
        let is: f64 = names
            .density
            .iter()
            .zip(sizes)
            .map(|(n, size)| card.fixed(n) * hotter * size)
            .sum();
        check(is, 0.0, 1.0, "junction saturation current (A)")?;
        let nvt = nj * heat.vtm;

        let diomod = card.selector("diomod");
        let mut breakdown = (diomod != 1).then_some(Breakdown {
            bv,
            xjbv,
            knee: f64::NEG_INFINITY,
        });
        if breakdown.is_some() {
            check(bv, 0.1, 1e6, "junction breakdown voltage BVS/BVD (V)")?;
        }
        // Where the exponentials reach the limit currents.
        let mut knee = nvt
            * (crate::mna::LINEAR_ABOVE_A / is.max(1e-300))
                .ln()
                .clamp(80.0, 700.0);
        if is > 0.0 {
            let at_zero = breakdown.map_or(0.0, |b| b.xjbv * (-b.bv / nvt).exp());
            if diomod != 0 && forward > 0.0 {
                let b = 1.0 + forward / is - at_zero;
                knee = nvt * (0.5 * (b + (b * b + 4.0 * at_zero).sqrt())).ln();
            }
            if let Some(b) = &mut breakdown {
                let limit = if diomod == 0 {
                    crate::mna::LINEAR_ABOVE_A
                } else {
                    reverse
                };
                let x = ((limit / is - 1.0) / b.xjbv.max(1e-300)).max(1e-10);
                b.knee = -b.bv - nvt * x.ln();
            }
        }

        let mut traps = [Traps {
            current: 0.0,
            nvt: 1.0,
            vts: 1.0,
        }; 3];
        for (k, ((slot, names), size)) in traps.iter_mut().zip(&names.traps).zip(sizes).enumerate()
        {
            let [j, njts, xts, vts, tnjts] = names.map(|n| card.fixed(n));
            // The gate edge leaks more the narrower the finger.
            let narrow = if k == 2 {
                1.0 + (card.fixed("jtweff").max(0.0) / heat.weff_cj).sqrt()
            } else {
                1.0
            };
            let current = j * narrow * size * (gap0 * xts * rise * heat.vtm0 / heat.vtm).exp();
            let nvt = njts * (1.0 + tnjts * rise) * heat.vtm0;
            if current != 0.0 {
                check(current, 0.0, 1.0, "junction tunnelling current JTS (A)")?;
                check(nvt, 1e-3, 1e3, "junction tunnelling coefficient NJTS")?;
                check(vts, 1e-3, 1e6, "junction tunnelling voltage VTS (V)")?;
                *slot = Traps { current, nvt, vts };
            }
        }

        let mut depletion = [Depletion {
            cj: 0.0,
            pb: 1.0,
            mj: 0.0,
        }; 3];
        for (slot, ((names, drift), size)) in depletion
            .iter_mut()
            .zip(names.depletion.iter().zip(DRIFT).zip(sizes))
        {
            let [cj, pb, mj] = names.map(|n| card.fixed(n));
            let [tcj, tpb] = drift.map(|n| card.fixed(n));
            let (cj, pb) = (cj * (1.0 + tcj * dt).max(0.0), pb - tpb * dt);
            check(cj, 0.0, 1.0, "junction capacitance CJ")?;
            check(pb, 0.01, 10.0, "junction potential PB (V)")?;
            check(mj, 0.0, 0.99, "junction grading MJ")?;
            *slot = Depletion {
                cj: cj * size,
                pb,
                mj,
            };
        }
        Ok(Junction {
            channel: card.channel,
            is,
            nvt,
            knee,
            breakdown,
            traps,
            depletion,
        })
    }

    /// Current (A) and conductance (S) at forward voltage `v`.
    pub(crate) fn current(&self, v: f64) -> (f64, f64) {
        let (mut i, mut g) = (0.0, 0.0);
        if self.is > 0.0 {
            let (e, de) = exp_linear_above(v / self.nvt, self.knee / self.nvt);
            i = self.is * (e - 1.0);
            g = self.is * de / self.nvt;
            if let Some(b) = self.breakdown {
                // `(e − 1)·f` with the breakdown factor
                // `f = 1 + XJBV·exp(−(BV + v)/nvt)`.
                let limit = -(b.bv + b.knee) / self.nvt;
                let (r, dr) = exp_linear_above(-(b.bv + v) / self.nvt, limit);
                let zero = (-b.bv / self.nvt).exp();
                i -= self.is * b.xjbv * (r - zero);
                g += self.is * b.xjbv * dr / self.nvt;
            }
        }
        for t in &self.traps {
            if t.current == 0.0 {
                continue;
            }
            let room = t.vts - v;
            let (x, dx) = if room > 1e-3 * t.vts {
                (
                    -v / t.nvt * t.vts / room,
                    -t.vts * t.vts / (t.nvt * room * room),
                )
            } else {
                (-v / t.nvt * 1e3, -1e3 / t.nvt)
            };
            let (e, de) = exp_linear_above(x, crate::bsim::EXP_LIMIT);
            i -= t.current * (e - 1.0);
            g -= t.current * de * dx;
        }
        (i, g)
    }

    /// Depletion charge (C) and capacitance (F) at forward voltage `v`.
    pub(crate) fn charge(&self, v: f64) -> (f64, f64) {
        self.depletion.iter().fold((0.0, 0.0), |(q, c), d| {
            let (dq, dc) = depletion_charge(v, d.cj, d.pb, d.mj, 0.0);
            (q + dq, c + dc)
        })
    }

    /// Limits a Newton step from `old` to `new` so that no exponential runs
    /// away.
    pub(crate) fn limit(&self, new: f64, old: f64) -> (f64, bool) {
        if self.is <= 0.0 {
            return (new, false);
        }
        let critical = self.nvt
            * (self.nvt / (std::f64::consts::SQRT_2 * self.is))
                .ln()
                .max(1.0);
        if let Some(b) = self.breakdown
            && new < 0.0
        {
            let (u, limited) =
                crate::mna::limit_exponential(-(new + b.bv), -(old + b.bv), self.nvt, critical);
            if limited {
                return (-(u + b.bv), true);
            }
        }
        crate::mna::limit_exponential(new, old, self.nvt, critical)
    }
}
