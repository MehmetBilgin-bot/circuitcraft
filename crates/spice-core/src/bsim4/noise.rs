//! BSIM4 noise: channel thermal noise from the inversion charge
//! (`TNOIMOD=0`) and flicker noise by the SPICE2 law (`FNOIMOD=0`) or the
//! unified number and mobility fluctuation model (`FNOIMOD=1`; K. K. Hung,
//! P. K. Ko, C. Hu, Y. C. Cheng, IEEE Trans. Electron Devices 37, 1990).
//! The gate currents add shot noise.

use super::{Bsim4Card, Device};
use crate::bsim::{KB_Q, Q};
use crate::circuit::ZERO_CELSIUS_K;
use crate::mosfet::Channel;

/// Noise parameters of a card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Parameters {
    unified: bool,
    noia: f64,
    noib: f64,
    noic: f64,
    em: f64,
    ef: f64,
    af: f64,
    kf: f64,
    lintnoi: f64,
    ntnoi: f64,
    /// Thermal energy (J).
    kt: f64,
}

impl Parameters {
    pub(super) fn new(card: &Bsim4Card, temp_c: f64) -> Parameters {
        // Oxide trap densities differ between electrons and holes.
        let [a, b] = match card.channel {
            Channel::N => [6.25e41, 3.125e26],
            Channel::P => [6.188e40, 1.5e25],
        };
        Parameters {
            unified: card.selector("fnoimod") == 1,
            noia: card.or("noia", a),
            noib: card.or("noib", b),
            noic: card.fixed("noic"),
            em: card.fixed("em"),
            ef: card.fixed("ef"),
            af: card.fixed("af"),
            kf: card.fixed("kf"),
            lintnoi: card.fixed("lintnoi"),
            ntnoi: card.fixed("ntnoi").max(0.0),
            kt: KB_Q * Q * (temp_c + ZERO_CELSIUS_K),
        }
    }
}

/// Noise current densities of a device (A²/Hz): `white + flicker / f^ef`
/// between drain and source, and white noise from the gate to source,
/// drain and bulk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Density {
    pub white: f64,
    pub flicker: f64,
    pub ef: f64,
    pub gate: [f64; 3],
}

impl Device {
    /// Noise at `[vgs, vds, vbs]`, with `kt4` = 4kT (J).
    pub(crate) fn noise(&self, v: [f64; 3], kt4: f64) -> Density {
        let (vgs, vds, vbs, _) = self.frame(v);
        let c = self.channel_at(vgs, vds, vbs);
        let n = &self.noise;
        let mu_q = c.ueff.v * self.inversion_charge(&c, vds);
        let white = kt4 * n.ntnoi * mu_q / (self.leff * self.leff + mu_q * c.rds.v);
        let ids = c.ids.v.abs().max(1e-38);
        let flicker = if n.unified {
            self.unified_flicker(&c, vds.v, ids)
        } else {
            // The SPICE2 law takes the current of the whole transistor.
            let total = ids * self.fingers;
            n.kf * total.powf(n.af) / (self.leff * self.leff * self.coxe) / self.fingers
        };
        let finite = |x: f64| if x.is_finite() { x.max(0.0) } else { 0.0 };
        let shot = |i: f64| finite(2.0 * Q * i.abs() * self.fingers);
        Density {
            white: finite(white * self.fingers),
            flicker: finite(flicker * self.fingers),
            ef: n.ef,
            gate: self.gate_paths(&c, v).map(|i| shot(i.v)),
        }
    }

    /// The unified flicker noise at 1 Hz (A²/Hz) of one finger: strong and
    /// weak inversion in series.
    fn unified_flicker(&self, c: &super::eval::Channel, vds: f64, ids: f64) -> f64 {
        let n = &self.noise;
        let leff = (self.leff - 2.0 * n.lintnoi).max(1e-9);
        let (ueff, vgsteff) = (c.ueff.v, c.vgsteff.v);
        // Shortening of the channel in saturation.
        let shortened = if n.em <= 0.0 {
            0.0
        } else {
            let field = (vds - c.vdseff.v) / self.litl + n.em;
            self.litl * (field / c.esat.v).max(1e-38).ln()
        }
        .max(0.0);
        // Carrier densities at the source and drain ends (m⁻²), and the
        // density the oxide and depletion capacitances stand for.
        let n_star = self.vtm / Q * (self.coxe + c.depletion_capacitance(self) + self.p.cit);
        let n0 = self.coxe * vgsteff / Q;
        let nl = n0 * (1.0 - c.abulk.v * c.vdseff.v / (vgsteff + 2.0 * self.vtm));
        let traps = n.noia * ((n0 + n_star) / (nl + n_star)).max(1e-38).ln()
            + n.noib * (n0 - nl)
            + 0.5 * n.noic * (n0 * n0 - nl * nl);
        let area = leff * leff;
        let channel =
            Q * Q * n.kt * ids * ueff / (1e10 * c.abulk_plain.v * self.coxe * area) * traps;
        let end = n.noia + (n.noib + n.noic * nl) * nl;
        let saturated = n.kt * ids * ids / (1e10 * area * self.weff) * shortened * end
            / ((nl + n_star) * (nl + n_star));
        let strong = channel + saturated;
        let weak = n.noia * n.kt / (1e10 * self.weff * self.leff * n_star * n_star) * ids * ids;
        if strong + weak > 0.0 {
            strong * weak / (strong + weak)
        } else {
            0.0
        }
    }
}
