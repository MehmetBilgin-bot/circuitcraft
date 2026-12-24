//! The BSIM4 model card: every parameter with its default, and the
//! geometry of one transistor.

use crate::bsim::{BIN, Table, find, sized_parameters};
use crate::mosfet::Channel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The version a card without `VERSION` gets.
const LATEST_VERSION: f64 = 4.8;

// A NaN default is computed from other parameters where it is used.
sized_parameters! {
    // Doping, threshold voltage and body effect.
    ndep = 1.7e17, nsub = 6e16, ngate = 0.0, nsd = 1e20, gamma1 = 0.0, gamma2 = 0.0,
    vbx = 0.0, vbm = -3.0, xt = 1.55e-7, xj = 1.5e-7, phin = 0.0, vth0 = 0.7, vfb = -1.0,
    k1 = 0.0, k2 = 0.0, k3 = 80.0, k3b = 0.0, w0 = 2.5e-6, lpe0 = 1.74e-7, lpeb = 0.0,
    dvt0 = 2.2, dvt1 = 0.53, dvt2 = -0.032, dvt0w = 0.0, dvt1w = 5.3e6, dvt2w = -0.032,
    dvtp0 = 0.0, dvtp1 = 0.0, dvtp2 = 0.0, dvtp3 = 0.0, dvtp4 = 0.0, dvtp5 = 0.0,
    // Subthreshold region.
    voff = -0.08, minv = 0.0, nfactor = 1.0, cdsc = 2.4e-4, cdscb = 0.0, cdscd = 0.0,
    cit = 0.0, eta0 = 0.08, etab = -0.07, dsub = 0.56, drout = 0.56,
    // Mobility, saturation and output resistance.
    u0 = 0.067, ua = 1e-9, ub = 1e-19, uc = -4.65e-11, ud = 0.0, ucs = 1.67, up = 0.0,
    lp = 1e-8, eu = 1.67, vsat = 8e4, a0 = 1.0, ags = 0.0, a1 = 0.0, a2 = 1.0, b0 = 0.0,
    b1 = 0.0, keta = -0.047, dwg = 0.0, dwb = 0.0, pclm = 1.3, pdiblc1 = 0.39,
    pdiblc2 = 0.0086, pdiblcb = 0.0, pscbe1 = 4.24e8, pscbe2 = 1e-5, pvag = 0.0,
    delta = 0.01, fprout = 0.0, pdits = 0.0, pditsd = 0.0, lambda = 0.0, vtl = 2e5, xn = 3.0,
    // Bias-dependent resistance.
    rdsw = 200.0, rdw = 100.0, rsw = 100.0, prwg = 1.0, prwb = 0.0, wr = 1.0,
    // Substrate current and gate-induced leakage.
    alpha0 = 0.0, alpha1 = 0.0, beta0 = 0.0, agidl = 0.0, bgidl = 2.3e9, cgidl = 0.5,
    egidl = 0.8, rgidl = 1.0, kgidl = 0.0, fgidl = 1.0, agisl = 0.0, bgisl = 2.3e9,
    cgisl = 0.5, egisl = 0.8, rgisl = 1.0, kgisl = 0.0, fgisl = 1.0,
    // Tunnelling through the gate oxide.
    aigbacc = 1.36e-2, bigbacc = 1.71e-3, cigbacc = 0.075, nigbacc = 1.0,
    aigbinv = 1.11e-2, bigbinv = 9.49e-4, cigbinv = 0.006, eigbinv = 1.1, nigbinv = 3.0,
    aigc = 1.36e-2, bigc = 1.71e-3, cigc = 0.075, aigs = 1.36e-2, bigs = 1.71e-3,
    cigs = 0.075, aigd = 1.36e-2, bigd = 1.71e-3, cigd = 0.075, nigc = 1.0, pigcd = 1.0,
    poxedge = 1.0, ntox = 1.0, vfbsdoff = 0.0,
    // Charges.
    cgsl = 0.0, cgdl = 0.0, ckappas = 0.6, ckappad = 0.6, cf = 0.0, clc = 1e-7, cle = 0.6,
    vfbcv = -1.0, noff = 1.0, voffcv = 0.0, minvcv = 0.0, acde = 1.0, moin = 15.0,
    // Temperature.
    kt1 = -0.11, kt1l = 0.0, kt2 = 0.022, ute = -1.5, ucste = -4.775e-3, ua1 = 1e-9,
    ub1 = -1e-18, uc1 = 5.6e-11, ud1 = 0.0, at = 3.3e4, prt = 0.0, tvoff = 0.0,
    tvfbsdoff = 0.0, tnfactor = 0.0, teta0 = 0.0, tvoffcv = 0.0,
    // Well proximity and mechanical stress.
    kvth0we = 0.0, k2we = 0.0, ku0we = 0.0,
    // Intrinsic gate resistance (used by the refused `RGATEMOD` 2 and 3).
    xrcrg1 = 12.0, xrcrg2 = 1.0,
}

/// Name and default of the parameters that are the same for every size.
const FIXED: &[(&str, f64)] = &[
    // Oxide.
    ("toxe", 3e-9),
    ("toxp", f64::NAN),
    ("toxm", f64::NAN),
    ("dtox", 0.0),
    ("epsrox", 3.9),
    ("toxref", 3e-9),
    ("tnom", f64::NAN),
    // Effective length and width.
    ("lint", 0.0),
    ("ll", 0.0),
    ("lln", 1.0),
    ("lw", 0.0),
    ("lwn", 1.0),
    ("lwl", 0.0),
    ("wint", 0.0),
    ("wl", 0.0),
    ("wln", 1.0),
    ("ww", 0.0),
    ("wwn", 1.0),
    ("wwl", 0.0),
    ("dlc", f64::NAN),
    ("llc", f64::NAN),
    ("lwc", f64::NAN),
    ("lwlc", f64::NAN),
    ("dwc", f64::NAN),
    ("wlc", f64::NAN),
    ("wwc", f64::NAN),
    ("wwlc", f64::NAN),
    ("dwj", f64::NAN),
    ("xl", 0.0),
    ("xw", 0.0),
    ("voffl", 0.0),
    ("voffcvl", 0.0),
    ("pditsl", 0.0),
    ("lc", 5e-9),
    ("ados", 1.0),
    ("bdos", 1.0),
    ("rdswmin", 0.0),
    ("rdwmin", 0.0),
    ("rswmin", 0.0),
    ("dlcig", f64::NAN),
    ("dlcigd", f64::NAN),
    // Overlap capacitances and charge partition.
    ("cgso", f64::NAN),
    ("cgdo", f64::NAN),
    ("cgbo", f64::NAN),
    ("xpart", 0.0),
    // Layout: diffusions, gate electrode and substrate network.
    ("rsh", 0.0),
    ("rshg", 0.1),
    ("xgw", 0.0),
    ("xgl", 0.0),
    ("ngcon", 1.0),
    ("dmcg", 0.0),
    ("dmci", f64::NAN),
    ("dmdg", 0.0),
    ("dmcgt", 0.0),
    ("rbpb", 50.0),
    ("rbpd", 50.0),
    ("rbps", 50.0),
    ("rbdb", 50.0),
    ("rbsb", 50.0),
    ("gbmin", 1e-12),
    // Junctions, source side; the drain side takes the same values unless
    // the card has its own.
    ("jss", 1e-4),
    ("jsd", 1e-4),
    ("jsws", 0.0),
    ("jswd", 0.0),
    ("jswgs", 0.0),
    ("jswgd", 0.0),
    ("njs", 1.0),
    ("njd", 1.0),
    ("xtis", 3.0),
    ("xtid", 3.0),
    ("ijthsfwd", 0.1),
    ("ijthdfwd", 0.1),
    ("ijthsrev", 0.1),
    ("ijthdrev", 0.1),
    ("bvs", 10.0),
    ("bvd", 10.0),
    ("xjbvs", 1.0),
    ("xjbvd", 1.0),
    ("jtss", 0.0),
    ("jtsd", 0.0),
    ("jtssws", 0.0),
    ("jtsswd", 0.0),
    ("jtsswgs", 0.0),
    ("jtsswgd", 0.0),
    ("jtweff", 0.0),
    ("njts", 20.0),
    ("njtsd", 20.0),
    ("njtssw", 20.0),
    ("njtsswd", 20.0),
    ("njtsswg", 20.0),
    ("njtsswgd", 20.0),
    ("xtss", 0.02),
    ("xtsd", 0.02),
    ("xtssws", 0.02),
    ("xtsswd", 0.02),
    ("xtsswgs", 0.02),
    ("xtsswgd", 0.02),
    ("vtss", 10.0),
    ("vtsd", 10.0),
    ("vtssws", 10.0),
    ("vtsswd", 10.0),
    ("vtsswgs", 10.0),
    ("vtsswgd", 10.0),
    ("tnjts", 0.0),
    ("tnjtsd", 0.0),
    ("tnjtssw", 0.0),
    ("tnjtsswd", 0.0),
    ("tnjtsswg", 0.0),
    ("tnjtsswgd", 0.0),
    ("cjs", 5e-4),
    ("cjd", 5e-4),
    ("mjs", 0.5),
    ("mjd", 0.5),
    ("pbs", 1.0),
    ("pbd", 1.0),
    ("cjsws", 5e-10),
    ("cjswd", 5e-10),
    ("mjsws", 0.33),
    ("mjswd", 0.33),
    ("pbsws", 1.0),
    ("pbswd", 1.0),
    ("cjswgs", 5e-10),
    ("cjswgd", 5e-10),
    ("mjswgs", 0.33),
    ("mjswgd", 0.33),
    ("pbswgs", 1.0),
    ("pbswgd", 1.0),
    ("tcj", 0.0),
    ("tpb", 0.0),
    ("tcjsw", 0.0),
    ("tpbsw", 0.0),
    ("tcjswg", 0.0),
    ("tpbswg", 0.0),
    // Noise.
    ("noia", f64::NAN),
    ("noib", f64::NAN),
    ("noic", 8.75e9),
    ("em", 4.1e7),
    ("ef", 1.0),
    ("af", 1.0),
    ("kf", 0.0),
    ("lintnoi", 0.0),
    ("ntnoi", 1.0),
    ("tnoia", 1.5),
    ("tnoib", 3.5),
    ("tnoic", 0.0),
    ("rnoia", 0.577),
    ("rnoib", 0.5164),
    ("rnoic", 0.395),
    // Mechanical stress of the isolation.
    ("saref", 1e-6),
    ("sbref", 1e-6),
    ("wlod", 0.0),
    ("ku0", 0.0),
    ("kvsat", 0.0),
    ("tku0", 0.0),
    ("lku0", 0.0),
    ("wku0", 0.0),
    ("pku0", 0.0),
    ("llodku0", 0.0),
    ("wlodku0", 0.0),
    ("kvth0", 0.0),
    ("lkvth0", 0.0),
    ("wkvth0", 0.0),
    ("pkvth0", 0.0),
    ("llodvth", 0.0),
    ("wlodvth", 0.0),
    ("stk2", 0.0),
    ("lodk2", 1.0),
    ("steta0", 0.0),
    ("lodeta0", 1.0),
    // Well proximity.
    ("web", 0.0),
    ("wec", 0.0),
    ("scref", 1e-6),
];

/// Parameters that stand for a pair of others (`AIGSD` for `AIGS` and
/// `AIGD`), usable with length and width dependences too.
const PAIRED: [&str; 3] = ["aigsd", "bigsd", "cigsd"];

const SELECTORS: &[(&str, &[f64])] = &[
    ("mobmod", &[0.0, 1.0, 2.0]),
    ("capmod", &[2.0, 1.0, 0.0]),
    ("diomod", &[1.0, 0.0, 2.0]),
    ("rdsmod", &[0.0, 1.0]),
    ("igcmod", &[0.0, 1.0, 2.0]),
    ("igbmod", &[0.0, 1.0]),
    ("permod", &[1.0, 0.0]),
    (
        "geomod",
        &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
    ),
    ("rgeomod", &[0.0]),
    ("rgatemod", &[0.0, 1.0]),
    ("rbodymod", &[0.0, 1.0]),
    ("trnqsmod", &[0.0]),
    ("acnqsmod", &[0.0]),
    ("fnoimod", &[1.0, 0.0]),
    ("tnoimod", &[0.0]),
    ("tempmod", &[0.0, 1.0, 2.0, 3.0]),
    ("mtrlmod", &[0.0]),
    ("mtrlcompatmod", &[0.0]),
    ("gidlmod", &[0.0, 1.0]),
    ("cvchargemod", &[0.0, 1.0]),
    ("wpemod", &[0.0, 1.0]),
    ("binunit", &[1.0, 2.0]),
    ("paramchk", &[1.0, 0.0]),
];

const NEUTRAL: &[(&str, f64)] = &[
    ("acm", 0.0),
    ("calcacm", 0.0),
    ("hdif", 0.0),
    ("ldif", 0.0),
    ("ld", 0.0),
    ("wd", 0.0),
    ("rd", 0.0),
    ("rs", 0.0),
    ("rdc", 0.0),
    ("rsc", 0.0),
    ("wmlt", 1.0),
    ("lmlt", 1.0),
];

fn canonical(name: &str) -> &str {
    match name {
        "vtho" => "vth0",
        "uo" => "u0",
        _ => name,
    }
}

pub(super) const TABLE: Table = Table {
    model: "BSIM4",
    sized: SIZED,
    fixed: FIXED,
    selectors: SELECTORS,
    neutral: NEUTRAL,
    versions: (4.0, 4.9, "4.0 to 4.8"),
    canonical,
};

/// Every parameter name with its default, for the tests.
#[cfg(test)]
pub(super) fn names() -> impl Iterator<Item = &'static str> {
    SIZED.iter().chain(FIXED).map(|(n, _)| *n)
}

/// The parameter whose value `name` takes when the card does not state it.
fn stand_in(name: &str) -> Option<&'static str> {
    Some(match name {
        "aigs" | "aigd" => "aigsd",
        "bigs" | "bigd" => "bigsd",
        "cigs" | "cigd" => "cigsd",
        "agisl" => "agidl",
        "bgisl" => "bgidl",
        "cgisl" => "cgidl",
        "egisl" => "egidl",
        "rgisl" => "rgidl",
        "kgisl" => "kgidl",
        "fgisl" => "fgidl",
        "ckappad" => "ckappas",
        "dsub" => "drout",
        "jsd" => "jss",
        "jswd" => "jsws",
        "jswgd" => "jswgs",
        "njd" => "njs",
        "xtid" => "xtis",
        "ijthdfwd" => "ijthsfwd",
        "ijthdrev" => "ijthsrev",
        "bvd" => "bvs",
        "xjbvd" => "xjbvs",
        "jtsd" => "jtss",
        "jtsswd" => "jtssws",
        "jtsswgd" => "jtsswgs",
        "njtsd" => "njts",
        "njtsswd" => "njtssw",
        "njtsswgd" => "njtsswg",
        "xtsd" => "xtss",
        "xtsswd" => "xtssws",
        "xtsswgd" => "xtsswgs",
        "vtsd" => "vtss",
        "vtsswd" => "vtssws",
        "vtsswgd" => "vtsswgs",
        "tnjtsd" => "tnjts",
        "tnjtsswd" => "tnjtssw",
        "tnjtsswgd" => "tnjtsswg",
        "cjd" => "cjs",
        "mjd" => "mjs",
        "pbd" => "pbs",
        "cjswd" | "cjswgs" => "cjsws",
        "mjswd" | "mjswgs" => "mjsws",
        "pbswd" | "pbswgs" => "pbsws",
        "cjswgd" => "cjswgs",
        "mjswgd" => "mjswgs",
        "pbswgd" => "pbswgs",
        "dlcigd" => "dlcig",
        "dlcig" => "lint",
        "dmci" => "dmcg",
        _ => return None,
    })
}

/// A BSIM4 model card: channel type and the parameters it states, by their
/// lower-case SPICE names. Everything absent has its default.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Bsim4Card {
    pub channel: Channel,
    pub params: BTreeMap<String, f64>,
}

impl Bsim4Card {
    /// Sets parameter `name` (any case), or says why it cannot be used.
    pub fn set(&mut self, name: &str, value: f64) -> Result<(), String> {
        let lower = name.to_ascii_lowercase();
        let paired = PAIRED.iter().any(|p| {
            lower
                .strip_suffix(p)
                .is_some_and(|x| matches!(x, "" | "l" | "w" | "p"))
        });
        // A paired name is checked as one of the two it stands for.
        let known = if paired {
            lower.trim_end_matches('d').to_owned()
        } else {
            lower.clone()
        };
        if let Some(name) = TABLE.admit(&known, value)? {
            self.params.insert(if paired { lower } else { name }, value);
        }
        Ok(())
    }

    /// Value of `name` on the card.
    pub fn given(&self, name: &str) -> Option<f64> {
        self.params.get(name).copied()
    }

    /// Value of `name`, or of the parameter that stands in for it.
    pub(super) fn stated(&self, name: &str) -> Option<f64> {
        let mut name = name;
        loop {
            if let Some(v) = self.given(name) {
                return Some(v);
            }
            name = stand_in(name)?;
        }
    }

    /// The `L`, `W` or `P` companion (`prefix`) of parameter `name`.
    pub(super) fn dependence(&self, prefix: char, name: &str) -> f64 {
        let mut name = name;
        loop {
            if let Some(v) = self.given(&format!("{prefix}{name}")) {
                return v;
            }
            match stand_in(name) {
                Some(other) => name = other,
                None => return 0.0,
            }
        }
    }

    pub(super) fn or(&self, name: &str, default: f64) -> f64 {
        self.stated(name).unwrap_or(default)
    }

    /// Value of a size-independent parameter with its default.
    pub(super) fn fixed(&self, name: &str) -> f64 {
        self.or(name, find(FIXED, name).unwrap_or(0.0))
    }

    pub(super) fn version(&self) -> f64 {
        self.or("version", LATEST_VERSION)
    }

    pub(super) fn selector(&self, name: &str) -> u8 {
        // Bounded by `set`.
        self.or(name, TABLE.first_choice(name)) as u8
    }

    /// Whether the card's bin (`LMIN` … `WMAX`) holds a transistor whose
    /// fingers have this drawn size.
    pub fn fits(&self, l: f64, w: f64) -> bool {
        // A hair of slack: sizes come from decimal text.
        let within = |v: f64, lo: f64, hi: f64| v >= lo * (1.0 - 1e-9) && v < hi * (1.0 - 1e-9);
        within(l, self.or("lmin", 0.0), self.or("lmax", 1.0))
            && within(w, self.or("wmin", 0.0), self.or("wmax", 1.0))
    }

    /// Whether the card states a bin of its own.
    pub fn has_bin(&self) -> bool {
        BIN.iter().any(|n| self.params.contains_key(*n))
    }
}

/// A BSIM4 transistor as laid out. Sizes are drawn sizes in metres, areas
/// in square metres; `w` is the width of all `nf` fingers together, and the
/// areas and perimeters are totals too. What is `None` follows from the
/// model's design rules (`GEOMOD`, `DMCG` …).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bsim4Geometry {
    pub w: f64,
    pub l: f64,
    /// Number of gate fingers.
    pub nf: f64,
    /// Number of transistors in parallel.
    pub m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ad: Option<f64>,
    #[serde(rename = "as", skip_serializing_if = "Option::is_none")]
    pub as_: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ps: Option<f64>,
    /// Squares of drain and source diffusion (times `RSH`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nrd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nrs: Option<f64>,
    /// Distances of the gate from the isolation on both sides and between
    /// fingers; 0 leaves out the stress effect.
    pub sa: f64,
    pub sb: f64,
    pub sd: f64,
    /// Well proximity: distance to the well edge and the integrals `SCA`,
    /// `SCB`, `SCC` (0: from `SC`).
    pub sc: f64,
    pub sca: f64,
    pub scb: f64,
    pub scc: f64,
    /// Shift of the threshold voltage (V) and factor on the mobility, for
    /// mismatch.
    pub delvto: f64,
    pub mulu0: f64,
    /// Diffusion sharing, instead of the card's `GEOMOD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geomod: Option<f64>,
    /// Whether to minimise the number of drain (0) or source (1)
    /// diffusions for an even number of fingers.
    pub min: f64,
}

/// Names of the instance parameters in SPICE decks.
pub const INSTANCE_PARAMS: [&str; 21] = [
    "l", "w", "nf", "m", "ad", "as", "pd", "ps", "nrd", "nrs", "sa", "sb", "sd", "sc", "sca",
    "scb", "scc", "delvto", "mulu0", "geomod", "min",
];

impl Bsim4Geometry {
    pub const DEFAULT: Bsim4Geometry = Bsim4Geometry {
        w: 5e-6,
        l: 5e-6,
        nf: 1.0,
        m: 1.0,
        ad: None,
        as_: None,
        pd: None,
        ps: None,
        nrd: None,
        nrs: None,
        sa: 0.0,
        sb: 0.0,
        sd: 0.0,
        sc: 0.0,
        sca: 0.0,
        scb: 0.0,
        scc: 0.0,
        delvto: 0.0,
        mulu0: 1.0,
        geomod: None,
        min: 0.0,
    };

    /// Sets instance parameter `name` (lower case); false if there is none
    /// of that name.
    pub fn set(&mut self, name: &str, value: f64) -> bool {
        let plain = match name {
            "w" => &mut self.w,
            "l" => &mut self.l,
            "nf" => &mut self.nf,
            "m" => &mut self.m,
            "sa" => &mut self.sa,
            "sb" => &mut self.sb,
            "sd" => &mut self.sd,
            "sc" => &mut self.sc,
            "sca" => &mut self.sca,
            "scb" => &mut self.scb,
            "scc" => &mut self.scc,
            "delvto" => &mut self.delvto,
            "mulu0" => &mut self.mulu0,
            "min" => &mut self.min,
            _ => {
                let slot = match name {
                    "ad" => &mut self.ad,
                    "as" => &mut self.as_,
                    "pd" => &mut self.pd,
                    "ps" => &mut self.ps,
                    "nrd" => &mut self.nrd,
                    "nrs" => &mut self.nrs,
                    "geomod" => &mut self.geomod,
                    _ => return false,
                };
                *slot = Some(value);
                return true;
            }
        };
        *plain = value;
        true
    }

    /// Value of instance parameter `name` where it differs from the
    /// default; `L` and `W` always.
    pub fn stated(&self, name: &str) -> Option<f64> {
        let d = Self::DEFAULT;
        let plain = |v: f64, default: f64| (v != default).then_some(v);
        match name {
            "w" => Some(self.w),
            "l" => Some(self.l),
            "nf" => plain(self.nf, d.nf),
            "m" => plain(self.m, d.m),
            "ad" => self.ad,
            "as" => self.as_,
            "pd" => self.pd,
            "ps" => self.ps,
            "nrd" => self.nrd,
            "nrs" => self.nrs,
            "sa" => plain(self.sa, d.sa),
            "sb" => plain(self.sb, d.sb),
            "sd" => plain(self.sd, d.sd),
            "sc" => plain(self.sc, d.sc),
            "sca" => plain(self.sca, d.sca),
            "scb" => plain(self.scb, d.scb),
            "scc" => plain(self.scc, d.scc),
            "delvto" => plain(self.delvto, d.delvto),
            "mulu0" => plain(self.mulu0, d.mulu0),
            "geomod" => self.geomod,
            "min" => plain(self.min, d.min),
            _ => None,
        }
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        for (v, lo, hi, what) in [
            (self.w, 1e-9, 1.0, "channel width W (m)"),
            (self.l, 1e-9, 1.0, "channel length L (m)"),
            (self.nf, 1.0, 1e4, "number of fingers NF"),
            (self.m, 1e-6, 1e9, "parallel count M"),
            (self.ad.unwrap_or(0.0), 0.0, 1.0, "drain area AD (m²)"),
            (self.as_.unwrap_or(0.0), 0.0, 1.0, "source area AS (m²)"),
            (self.pd.unwrap_or(0.0), 0.0, 10.0, "drain perimeter PD (m)"),
            (self.ps.unwrap_or(0.0), 0.0, 10.0, "source perimeter PS (m)"),
            (self.nrd.unwrap_or(0.0), 0.0, 1e6, "drain squares NRD"),
            (self.nrs.unwrap_or(0.0), 0.0, 1e6, "source squares NRS"),
            (self.sa, 0.0, 1.0, "isolation distance SA (m)"),
            (self.sb, 0.0, 1.0, "isolation distance SB (m)"),
            (self.sd, 0.0, 1.0, "finger distance SD (m)"),
            (self.sc, 0.0, 1.0, "well distance SC (m)"),
            (self.sca, 0.0, 1e6, "well integral SCA"),
            (self.scb, 0.0, 1e6, "well integral SCB"),
            (self.scc, 0.0, 1e6, "well integral SCC"),
            (self.delvto, -10.0, 10.0, "threshold shift DELVTO (V)"),
            (self.mulu0, 1e-3, 1e3, "mobility factor MULU0"),
            (
                self.geomod.unwrap_or(0.0),
                0.0,
                10.0,
                "diffusion sharing GEOMOD",
            ),
            (self.min, 0.0, 1.0, "MIN"),
        ] {
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                return Err(format!("{what} must be in {lo}..={hi}, got {v}"));
            }
        }
        for (v, what) in [
            (self.nf, "number of fingers NF"),
            (self.geomod.unwrap_or(0.0), "diffusion sharing GEOMOD"),
            (self.min, "MIN"),
        ] {
            if v.fract() != 0.0 {
                return Err(format!("{what} must be a whole number, got {v}"));
            }
        }
        Ok(())
    }
}

impl Default for Bsim4Geometry {
    fn default() -> Self {
        Self::DEFAULT
    }
}
