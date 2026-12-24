//! BSIM3v3 noise (`NOIMOD`): channel thermal noise from the conductances
//! or from the inversion charge, flicker noise by the SPICE2 law (`KF`,
//! `AF`, `EF`) or by the unified number and mobility fluctuation model
//! (`NOIA`, `NOIB`, `NOIC`, `EM`; K. K. Hung, P. K. Ko, C. Hu, Y. C. Cheng,
//! IEEE Trans. Electron Devices 37, 1990).

use super::{Bsim3Card, Device};
use crate::bsim::Q;
use crate::mosfet::Channel;

/// Noise parameters of a card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Parameters {
    noia: f64,
    noib: f64,
    noic: f64,
    em: f64,
    ef: f64,
    af: f64,
    kf: f64,
    lintnoi: f64,
}

impl Parameters {
    pub(super) fn new(card: &Bsim3Card) -> Parameters {
        // Oxide trap densities differ between electrons and holes.
        let [a, b, c] = match card.channel {
            Channel::N => [1e20, 5e4, -1.4e-12],
            Channel::P => [9.9e18, 2.4e3, 1.4e-12],
        };
        Parameters {
            noia: card.or("noia", a),
            noib: card.or("noib", b),
            noic: card.or("noic", c),
            em: card.fixed("em"),
            ef: card.fixed("ef"),
            af: card.fixed("af"),
            kf: card.fixed("kf"),
            lintnoi: card.fixed("lintnoi"),
        }
    }
}

/// Drain noise current density of a device: `white + flicker / f^ef`
/// (A²/Hz).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Density {
    pub white: f64,
    pub flicker: f64,
    pub ef: f64,
}

impl Device {
    /// Channel noise at `[vgs, vds, vbs]`, with `kt4` = 4kT (J).
    pub(crate) fn noise(&self, v: [f64; 3], kt4: f64) -> Density {
        let (vgs, vds, vbs, _) = self.frame(v);
        let c = self.channel_at(vgs, vds, vbs);
        let white = if matches!(self.noimod, 1 | 3) {
            // The sum of the slopes in the real frame: drain and source
            // swapped, it is the slope with respect to the other end.
            let [gm, gds, gmbs] = c.ids.d;
            let sum = if v[1] >= 0.0 { gm + gds + gmbs } else { gds };
            kt4 * 2.0 / 3.0 * sum.abs()
        } else {
            let mu_q = c.ueff.v * self.inversion_charge(&c, vds);
            kt4 * mu_q / (self.leff * self.leff + mu_q * c.rds.v)
        };
        let n = &self.noise;
        let ids = c.ids.v.abs().max(1e-38);
        let flicker = if matches!(self.noimod, 1 | 4) {
            n.kf * ids.powf(n.af) / (self.leff * self.leff * self.cox)
        } else {
            self.unified_flicker(&c, vds.v, ids)
        };
        let finite = |x: f64| if x.is_finite() { x.max(0.0) } else { 0.0 };
        Density {
            white: finite(white * self.mult),
            flicker: finite(flicker * self.mult),
            ef: n.ef,
        }
    }

    /// The unified flicker noise at 1 Hz (A²/Hz) of one transistor: strong
    /// and weak inversion in series.
    fn unified_flicker(&self, c: &super::eval::Channel, vds: f64, ids: f64) -> f64 {
        let n = &self.noise;
        let leff = (self.leff - 2.0 * n.lintnoi).max(1e-9);
        let (ueff, vgsteff) = (c.ueff.v, c.vgsteff.v);
        // The noise law comes with its own rounding of k/q.
        let kt = 8.62e-5 * self.temp_k;
        // Shortening of the channel in saturation.
        let shortened = if n.em <= 0.0 {
            0.0
        } else {
            let field = (vds - c.vdseff.v) / self.litl + n.em;
            self.litl * (field / c.esat.v).max(1e-38).ln()
        };
        // Carrier densities at the source and drain ends (m⁻²).
        const N_STAR: f64 = 2e14;
        let n0 = self.cox * vgsteff / Q;
        let nl = n0 * (1.0 - c.abulk.v * c.vdseff.v / (vgsteff + 2.0 * self.vtm));
        let traps = n.noia * ((n0 + N_STAR) / (nl + N_STAR)).max(1e-38).ln()
            + n.noib * (n0 - nl)
            + 0.5 * n.noic * (n0 * n0 - nl * nl);
        let channel = Q * Q * kt * ids * ueff / (1e8 * c.abulk.v * self.cox * leff * leff) * traps;
        let end = n.noia + (n.noib + n.noic * nl) * nl;
        let saturated = kt * ids * ids / (1e8 * leff * leff * self.weff) * shortened * end
            / ((nl + N_STAR) * (nl + N_STAR));
        let strong = channel + saturated;
        let weak = n.noia * kt / (self.weff * self.leff * 4e36) * ids * ids;
        if strong + weak > 0.0 {
            strong * weak / (strong + weak)
        } else {
            0.0
        }
    }
}
