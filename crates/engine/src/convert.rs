//! Document → simulator circuit conversion (exact connectivity from nets).

use crate::{Diagnosis, EngineError, Result};
use cc_doc::{
    Component, ComponentKind, Document, Schematic, SourceWave, SubcircuitDef, SubcircuitParam,
};
use cc_math::units::parse_si;
use cc_pcb_geom::symbol::{self, Symbol};
use cc_spice_core::{
    BjtModel, Channel, Circuit, DiodeModel, ElementKind, MosGeometry, MosModel, NodeId, Polarity,
    Quantity, Waveform,
};
use std::collections::{BTreeMap, BTreeSet};

fn wave(w: &SourceWave) -> Waveform {
    match *w {
        SourceWave::Dc { value } => Waveform::Dc { value },
        SourceWave::Pulse {
            v1,
            v2,
            delay,
            rise,
            fall,
            width,
            period,
        } => Waveform::Pulse {
            v1,
            v2,
            delay,
            rise,
            fall,
            width,
            period,
        },
        SourceWave::Sine {
            offset,
            amplitude,
            freq,
            delay,
            damping,
        } => Waveform::Sine {
            offset,
            amplitude,
            freq,
            delay,
            damping,
        },
    }
}

/// Default LED model: a generic red LED, about 1.9 V at 10 mA
/// (`V = N·Vt·ln(I/IS)` with IS = 1e-18 A, N = 2). Teaching value, not a
/// specific part; students can override `is` / `n`.
pub const LED_MODEL: DiodeModel = DiodeModel {
    is: 1e-18,
    n: 2.0,
    ..DiodeModel::DEFAULT
};

/// Default model of the zener part: the plain diode with a 5.1 V
/// breakdown at 1 mA. Only `bv` differs from [`DiodeModel::DEFAULT`], so
/// an imported SPICE model (which always sets `bv`) converts back exactly.
pub const ZENER_MODEL: DiodeModel = DiodeModel {
    bv: Some(5.1),
    ..DiodeModel::DEFAULT
};

/// Default model behind a diode-like part.
pub fn diode_model(kind: ComponentKind) -> DiodeModel {
    match kind {
        ComponentKind::Led => LED_MODEL,
        ComponentKind::Zener => ZENER_MODEL,
        _ => DiodeModel::DEFAULT,
    }
}

/// Default model of the NPN part: a generic small-signal switching
/// transistor (beta 200, Early voltage 100 V, a few pF of junction
/// capacitance). Teaching values, not a specific part.
pub const NPN_MODEL: BjtModel = BjtModel {
    polarity: Polarity::Npn,
    is: 1e-14,
    bf: 200.0,
    vaf: Some(100.0),
    ikf: Some(0.1),
    ise: 1e-14,
    br: 3.0,
    rb: 10.0,
    rc: 1.0,
    re: 0.5,
    cje: 8e-12,
    cjc: 4e-12,
    tf: 0.4e-9,
    tr: 50e-9,
    ..BjtModel::DEFAULT
};

/// Default model of the PNP part: the complement of [`NPN_MODEL`] with a
/// lower beta, as is usual for PNP devices.
pub const PNP_MODEL: BjtModel = BjtModel {
    polarity: Polarity::Pnp,
    bf: 150.0,
    vaf: Some(80.0),
    cje: 10e-12,
    cjc: 5e-12,
    tf: 0.5e-9,
    tr: 60e-9,
    ..NPN_MODEL
};

/// Default model behind a transistor part.
pub fn bjt_model(kind: ComponentKind) -> BjtModel {
    if kind == ComponentKind::Pnp {
        PNP_MODEL
    } else {
        NPN_MODEL
    }
}

/// One Gummel-Poon parameter of a [`BjtModel`], by its document name.
pub(crate) enum BjtField<'a> {
    Value(&'a mut f64),
    /// Early voltage or knee current: `None` (document value `0`) is
    /// infinite, as in SPICE.
    Infinite(&'a mut Option<f64>),
}

/// The field behind document parameter `name` of a transistor part.
pub(crate) fn bjt_field<'a>(m: &'a mut BjtModel, name: &str) -> Option<BjtField<'a>> {
    use BjtField::{Infinite, Value};
    Some(match name {
        "is" => Value(&mut m.is),
        "bf" => Value(&mut m.bf),
        "nf" => Value(&mut m.nf),
        "vaf" => Infinite(&mut m.vaf),
        "ikf" => Infinite(&mut m.ikf),
        "ise" => Value(&mut m.ise),
        "ne" => Value(&mut m.ne),
        "br" => Value(&mut m.br),
        "nr" => Value(&mut m.nr),
        "var" => Infinite(&mut m.var),
        "ikr" => Infinite(&mut m.ikr),
        "isc" => Value(&mut m.isc),
        "nc" => Value(&mut m.nc),
        "rb" => Value(&mut m.rb),
        "rc" => Value(&mut m.rc),
        "re" => Value(&mut m.re),
        "cje" => Value(&mut m.cje),
        "vje" => Value(&mut m.vje),
        "mje" => Value(&mut m.mje),
        "cjc" => Value(&mut m.cjc),
        "vjc" => Value(&mut m.vjc),
        "mjc" => Value(&mut m.mjc),
        "fc" => Value(&mut m.fc),
        "tf" => Value(&mut m.tf),
        "tr" => Value(&mut m.tr),
        "xtb" => Value(&mut m.xtb),
        "eg" => Value(&mut m.eg),
        "xti" => Value(&mut m.xti),
        "kf" => Value(&mut m.kf),
        "af" => Value(&mut m.af),
        _ => return None,
    })
}

/// Document value of transistor parameter `name` in `m` (`0` for an
/// infinite Early voltage or knee current).
pub(crate) fn bjt_param(mut m: BjtModel, name: &str) -> Option<f64> {
    match bjt_field(&mut m, name)? {
        BjtField::Value(v) => Some(*v),
        BjtField::Infinite(v) => Some(v.unwrap_or(0.0)),
    }
}

/// Value a part uses for parameter `name` when the document does not set
/// it (what an inspector should show), or `None` when it has no default.
/// What parameter `name` of component `c` is when it is not set: the
/// default of its kind or, for parts rated by their value (relays, fuses),
/// the default that follows that rating.
pub fn component_default(c: &Component, name: &str) -> Option<f64> {
    crate::parts::default_of(c, name).or_else(|| default_param(c.kind, name))
}

pub fn default_param(kind: ComponentKind, name: &str) -> Option<f64> {
    let d = diode_model(kind);
    match (kind, name) {
        (ComponentKind::Diode | ComponentKind::Led | ComponentKind::Zener, _) => match name {
            "is" => Some(d.is),
            "n" => Some(d.n),
            "xti" => Some(d.xti),
            "eg" => Some(d.eg),
            "rs" => Some(d.rs),
            "cjo" => Some(d.cjo),
            "vj" => Some(d.vj),
            "m" => Some(d.m),
            "fc" => Some(d.fc),
            "tt" => Some(d.tt),
            "bv" => d.bv,
            "ibv" => Some(d.ibv),
            "kf" => Some(d.kf),
            "af" => Some(d.af),
            _ => None,
        },
        (ComponentKind::Npn | ComponentKind::Pnp, _) => {
            // Infinite (no default value to show) stays `None`.
            bjt_param(bjt_model(kind), name).filter(|v| *v != 0.0 || !is_infinite_param(name))
        }
        // Of a MOSFET with a stored model.
        (k, "pd" | "ps") if k.is_mosfet() => Some(0.0),
        (k, "m" | "nf" | "mulu0") if k.is_mosfet() => Some(1.0),
        (k, _) if k.is_mosfet() => mos_param(mos_model(kind), mos_geometry(kind), name),
        (ComponentKind::OpAmp, "gain") => Some(OPAMP_GAIN),
        _ => None,
    }
}

/// Default model of the NMOS part: a generic level-1 n-channel device of a
/// ~1 µm process (VTO 0.8 V, KP 100 µA/V², 20 nm oxide, overlap
/// capacitances). Teaching values, not a specific part.
pub const NMOS_MODEL: MosModel = MosModel {
    channel: Channel::N,
    vto: 0.8,
    kp: Some(100e-6),
    gamma: 0.4,
    phi: 0.7,
    lambda: 0.02,
    tox: Some(20e-9),
    cgso: 0.3e-9,
    cgdo: 0.3e-9,
    ..MosModel::DEFAULT
};

/// Default model of the PMOS part: the p-channel counterpart (holes are
/// slower: KP 40 µA/V²).
pub const PMOS_MODEL: MosModel = MosModel {
    channel: Channel::P,
    vto: -0.8,
    kp: Some(40e-6),
    gamma: 0.5,
    lambda: 0.04,
    ..NMOS_MODEL
};

/// Default geometry of the MOSFET parts: L = 1 µm, W = 10 µm (NMOS) or
/// 25 µm (PMOS, so a CMOS inverter switches near half the supply).
pub fn mos_geometry(kind: ComponentKind) -> MosGeometry {
    MosGeometry {
        w: if kind.is_p_channel() { 25e-6 } else { 10e-6 },
        l: 1e-6,
        ..MosGeometry::DEFAULT
    }
}

/// Default model behind a MOSFET part.
pub fn mos_model(kind: ComponentKind) -> MosModel {
    if kind.is_p_channel() {
        PMOS_MODEL
    } else {
        NMOS_MODEL
    }
}

/// The field behind document parameter `name` of a MOSFET part (model or
/// geometry). `kp` and `tox` are [`BjtField::Infinite`]-style optionals:
/// `0` leaves them unset. `level` is not a field: see [`set_mos_param`].
pub(crate) fn mos_field<'a>(
    m: &'a mut MosModel,
    g: &'a mut MosGeometry,
    name: &str,
) -> Option<BjtField<'a>> {
    use BjtField::{Infinite, Value};
    Some(match name {
        "vto" => Value(&mut m.vto),
        "kp" => Infinite(&mut m.kp),
        "lambda" => Value(&mut m.lambda),
        "gamma" => Value(&mut m.gamma),
        "phi" => Value(&mut m.phi),
        "tox" => Infinite(&mut m.tox),
        "cgso" => Value(&mut m.cgso),
        "cgdo" => Value(&mut m.cgdo),
        "cgbo" => Value(&mut m.cgbo),
        "rd" => Value(&mut m.rd),
        "rs" => Value(&mut m.rs),
        "cbd" => Value(&mut m.cbd),
        "cbs" => Value(&mut m.cbs),
        "is" => Value(&mut m.is),
        "pb" => Value(&mut m.pb),
        "cj" => Value(&mut m.cj),
        "mj" => Value(&mut m.mj),
        "fc" => Value(&mut m.fc),
        "u0" => Value(&mut m.u0),
        "ld" => Value(&mut m.ld),
        "rsh" => Value(&mut m.rsh),
        "theta" => Value(&mut m.theta),
        "eta" => Value(&mut m.eta),
        "kappa" => Value(&mut m.kappa),
        "vmax" => Value(&mut m.vmax),
        "delta" => Value(&mut m.delta),
        "nfs" => Value(&mut m.nfs),
        "xj" => Value(&mut m.xj),
        "nsub" => Value(&mut m.nsub),
        "kf" => Value(&mut m.kf),
        "af" => Value(&mut m.af),
        "w" => Value(&mut g.w),
        "l" => Value(&mut g.l),
        "ad" => Value(&mut g.ad),
        "as" => Value(&mut g.as_),
        "nrd" => Value(&mut g.nrd),
        "nrs" => Value(&mut g.nrs),
        _ => return None,
    })
}

/// Sets MOSFET document parameter `name` to `v` in `m`/`g`. A `level`
/// other than 1 or 3 is kept as 0, which the model's validation reports.
pub(crate) fn set_mos_param(m: &mut MosModel, g: &mut MosGeometry, name: &str, v: f64) {
    if name == "level" {
        m.level = match v {
            1.0 => 1,
            3.0 => 3,
            _ => 0,
        };
        return;
    }
    match mos_field(m, g, name) {
        Some(BjtField::Value(f)) => *f = v,
        Some(BjtField::Infinite(f)) => *f = (v != 0.0).then_some(v),
        None => {}
    }
}

/// Document value of MOSFET parameter `name` (`0` for an unset `kp` /
/// `tox`).
pub(crate) fn mos_param(mut m: MosModel, mut g: MosGeometry, name: &str) -> Option<f64> {
    if name == "level" {
        return Some(f64::from(m.level));
    }
    match mos_field(&mut m, &mut g, name)? {
        BjtField::Value(v) => Some(*v),
        BjtField::Infinite(v) => Some(v.unwrap_or(0.0)),
    }
}

/// Transistor parameters where `0` stands for infinite.
fn is_infinite_param(name: &str) -> bool {
    matches!(name, "vaf" | "ikf" | "var" | "ikr")
}

/// Default open-loop gain of the op-amp part (V/V).
pub const OPAMP_GAIN: f64 = 1e5;

/// Parses an engineering value, reporting a [`Diagnosis::BadValue`] whose
/// subject is the offending text.
pub fn check_value(v: &str) -> Result<f64> {
    parse_si(v).map_err(|e| EngineError::Diagnosed {
        kind: Diagnosis::BadValue,
        subject: v.chars().take(64).collect(),
        message: e.to_string(),
    })
}

/// The symbol a component is drawn with: its kind's built-in symbol, for
/// a subcircuit block a box with its definition's pins, for a power port
/// or net label one that shows its name, for a hand switch one in its
/// state.
pub fn component_symbol(sch: &Schematic, c: &Component) -> Option<Symbol> {
    let name = c.value.as_deref().unwrap_or_default();
    match c.kind {
        ComponentKind::Subcircuit => {
            let pins = sch.pins_of(c);
            (!pins.is_empty()).then(|| symbol::block(&pins))
        }
        ComponentKind::Sheet => {
            let pins = sch.sheet_pins(c);
            let side = |right| -> Vec<&str> {
                pins.iter()
                    .filter(|p| p.right == right)
                    .map(|p| p.name)
                    .collect()
            };
            Some(symbol::sheet_block(&side(false), &side(true)))
        }
        ComponentKind::SheetPort => Some(symbol::sheet_port(name)),
        ComponentKind::PowerPort => Some(symbol::power_port(name)),
        ComponentKind::NetLabel => Some(symbol::net_label(name)),
        ComponentKind::Bus => Some(crate::bus::symbol(sch, c)),
        ComponentKind::BusEntry => Some(crate::bus::entry_symbol(name, c.rotation)),
        // Hand switches are drawn in their state.
        ComponentKind::Switch => Some(symbol::switch(c.params.get("closed") == Some(&1.0))),
        ComponentKind::PushButton => {
            Some(symbol::push_button(c.params.get("pressed") == Some(&1.0)))
        }
        ComponentKind::SwitchSpdt => Some(symbol::switch_spdt(
            if c.params.get("position") == Some(&2.0) {
                2
            } else {
                1
            },
        )),
        _ => symbol::builtin(c.kind.as_str()),
    }
}

/// The document definition of subcircuit `name` from a model text: its
/// pins (the `.subckt` ports) and parameters. The text must define
/// `name` and expand on its own with the default parameters.
pub fn subcircuit_definition(name: &str, text: &str) -> Result<SubcircuitDef> {
    let lib = cc_spice_core::netlist::parse_library(text)?;
    let def = lib.subcircuits.get(name).ok_or_else(|| {
        EngineError::InvalidParams(format!("the model text does not define .subckt {name}"))
    })?;
    let mut scratch = Circuit::new();
    let nodes: Vec<String> = (0..def.ports.len()).map(|i| format!("p{i}")).collect();
    lib.instantiate(name, "x", &nodes, &[], &mut scratch)?;
    Ok(SubcircuitDef {
        pins: def.ports.clone(),
        params: def
            .params
            .iter()
            .map(|p| SubcircuitParam {
                name: p.name.clone(),
                default: p.expr.clone(),
            })
            .collect(),
        text: text.to_owned(),
    })
}

/// A subcircuit block left unexpanded by [`parts_circuit`].
pub struct Block {
    /// SPICE instance name (`x1`).
    pub name: String,
    /// The part's reference in lower case.
    pub part: String,
    pub subcircuit: String,
    /// Circuit nodes of its pins, in pin order.
    pub nodes: Vec<String>,
    /// Parameter values set on the block (the rest keep their defaults).
    pub params: Vec<(String, f64)>,
}

/// What the names in a behavioural expression stand for. Names are local
/// to the sheet the source is on; one that sheet does not have is looked
/// up on the sheets around it, up to the top sheet.
struct Names {
    /// Lower-case name (`sh1.mid`) → net.
    nets: BTreeMap<String, String>,
    parts: BTreeSet<String>,
}

impl Names {
    fn of(flat: &Schematic, pin_net: &BTreeMap<String, String>) -> Self {
        Self {
            nets: flat
                .net_aliases()
                .into_iter()
                .filter_map(|(n, pin)| Some((n, pin_net.get(&pin.to_string())?.clone())))
                .collect(),
            parts: flat
                .components
                .keys()
                .map(|k| k.to_ascii_lowercase())
                .collect(),
        }
    }

    /// `name` as written on the sheet of part `at`, then on each sheet
    /// around it.
    fn scopes<'a>(at: &str, name: &'a str) -> impl Iterator<Item = String> + use<'a> {
        let mut path = at.to_ascii_lowercase();
        let mut done = false;
        std::iter::from_fn(move || {
            if done {
                return None;
            }
            match path.rfind('.') {
                Some(i) => {
                    path.truncate(i);
                    Some(format!("{path}.{name}"))
                }
                None => {
                    done = true;
                    Some(name.to_owned())
                }
            }
        })
    }

    fn net(&self, at: &str, name: &str) -> String {
        Self::scopes(at, name)
            .find_map(|n| self.nets.get(&n).cloned())
            .unwrap_or_else(|| name.to_owned())
    }

    /// An element: a part (`v1`) or one inside a part (`k1.lcoil`).
    fn element(&self, at: &str, name: &str) -> String {
        let known = |n: &String| {
            let mut n = n.as_str();
            loop {
                if self.parts.contains(n) {
                    return true;
                }
                match n.rfind('.').and_then(|i| n.get(..i)) {
                    Some(outer) => n = outer,
                    None => return false,
                }
            }
        };
        Self::scopes(at, name)
            .find(known)
            .unwrap_or_else(|| name.to_owned())
    }
}

pub fn to_circuit(doc: &Document) -> Result<Circuit> {
    let flat = doc.schematic.flat()?;
    let wiring = FlatWiring::of(&flat)?;
    let mut models = Models::default();
    parts_circuit(&flat.components, &flat, &wiring, &mut models, None).map(|(c, _)| c)
}

/// The circuit without its subcircuit blocks, and the blocks (for a deck
/// that keeps them).
pub(crate) fn to_circuit_and_blocks(
    flat: &Schematic,
    wiring: &FlatWiring,
) -> Result<(Circuit, Vec<Block>)> {
    let blocks = instance_names(
        flat.components
            .values()
            .filter(|c| c.kind == ComponentKind::Subcircuit)
            .map(|c| c.reference.as_str()),
    );
    let mut models = Models::default();
    parts_circuit(&flat.components, flat, wiring, &mut models, Some(&blocks))
}

/// SPICE names (`xu1`) of blocks by their lower-case reference: an `x`
/// before those that do not start with one, no name twice.
pub(crate) fn instance_names<'a>(
    references: impl Iterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let (own, others): (Vec<String>, Vec<String>) = references
        .map(str::to_ascii_lowercase)
        .partition(|r| r.starts_with('x'));
    let mut taken: BTreeSet<String> = own.iter().cloned().collect();
    let mut out: BTreeMap<String, String> = own.into_iter().map(|r| (r.clone(), r)).collect();
    for r in others {
        let name = free_name(&format!("x{r}"), &taken);
        taken.insert(name.clone());
        out.insert(r, name);
    }
    out
}

/// `name`, or `name_2`, `name_3` … if it is taken.
pub(crate) fn free_name(name: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(name) {
        return name.to_owned();
    }
    let mut k = 2_usize;
    loop {
        let n = format!("{name}_{k}");
        if !taken.contains(&n) {
            return n;
        }
        k += 1;
    }
}

fn diagnosed(kind: Diagnosis, subject: &str, message: String) -> EngineError {
    EngineError::Diagnosed {
        kind,
        subject: subject.to_owned(),
        message,
    }
}

/// What the pins and expressions of parts are connected to.
pub(crate) trait Wiring {
    /// The net of a pin that must have one.
    fn net(&self, part: &Component, pin: &str) -> Result<String>;
    /// The net of a contact pin. One left unwired (or reaching only net
    /// names) leaves its contact out.
    fn contact(&self, part: &Component, pin: &str) -> Option<String>;
    /// The net `v(name)` in the expression of `part` reads.
    fn read_net(&self, part: &Component, name: &str) -> String;
    /// The element `i(name)` in the expression of `part` reads.
    fn read_element(&self, part: &Component, name: &str) -> String;
    /// The net whose voltage stands for the current of `element`, if the
    /// element itself is out of reach.
    fn carried(&self, _element: &str) -> Option<String> {
        None
    }
}

/// The nets of a flat schematic.
pub(crate) struct FlatWiring {
    pub(crate) pin_net: BTreeMap<String, String>,
    /// Pins whose net reaches no other part's pin (only power ports or
    /// labels): as good as unconnected, with the net's name.
    pub(crate) lonely: BTreeMap<String, String>,
    names: Names,
}

impl FlatWiring {
    /// Fails if `sch` has nothing to simulate or no ground.
    pub(crate) fn of(sch: &Schematic) -> Result<Self> {
        let mut pin_net: BTreeMap<String, String> = BTreeMap::new();
        let mut lonely: BTreeMap<String, String> = BTreeMap::new();
        for n in sch.nets() {
            let real: Vec<&cc_doc::PinRef> = n
                .pins
                .iter()
                .filter(|p| {
                    sch.components
                        .get(&p.component)
                        .is_some_and(|c| !c.kind.is_net_symbol())
                })
                .collect();
            if let [only] = real.as_slice()
                && n.name != "0"
            {
                lonely.insert(only.to_string(), n.name.clone());
            }
            for p in &n.pins {
                pin_net.insert(p.to_string(), n.name.to_ascii_lowercase());
            }
        }
        if sch.components.values().all(|c| c.kind.is_net_symbol()) {
            return Err(diagnosed(
                Diagnosis::EmptyCircuit,
                "",
                "the schematic has no parts to simulate".into(),
            ));
        }
        let grounds = |c: &&Component| {
            c.kind == ComponentKind::Ground
                || (c.kind.names_net()
                    && c.value
                        .as_deref()
                        .is_some_and(cc_doc::schematic::is_ground_name))
        };
        if !sch.components.values().any(|c| grounds(&c)) {
            return Err(diagnosed(
                Diagnosis::NoGround,
                "",
                "the schematic has no ground symbol (0 V reference)".into(),
            ));
        }
        let names = Names::of(sch, &pin_net);
        Ok(Self {
            pin_net,
            lonely,
            names,
        })
    }

    /// [`Wiring::read_net`] for a part called `at` in the flat schematic.
    pub(crate) fn net_read_at(&self, at: &str, name: &str) -> String {
        self.names.net(at, name)
    }

    /// [`Wiring::read_element`] for a part called `at`.
    pub(crate) fn element_read_at(&self, at: &str, name: &str) -> String {
        self.names.element(at, name)
    }
}

impl Wiring for FlatWiring {
    fn net(&self, part: &Component, pin: &str) -> Result<String> {
        let p = format!("{}.{pin}", part.reference);
        if let Some(name) = self.lonely.get(&p)
            && part.kind != ComponentKind::Subcircuit
        {
            return Err(diagnosed(
                Diagnosis::UnconnectedPin,
                &p,
                format!("pin {p} reaches no other part (only the net name {name})"),
            ));
        }
        self.pin_net.get(&p).cloned().ok_or_else(|| {
            diagnosed(
                Diagnosis::UnconnectedPin,
                &p,
                format!("pin {p} is not connected"),
            )
        })
    }

    fn contact(&self, part: &Component, pin: &str) -> Option<String> {
        let p = format!("{}.{pin}", part.reference);
        if self.lonely.contains_key(&p) {
            return None;
        }
        self.pin_net.get(&p).cloned()
    }

    fn read_net(&self, part: &Component, name: &str) -> String {
        self.net_read_at(&part.reference, name)
    }

    fn read_element(&self, part: &Component, name: &str) -> String {
        self.element_read_at(&part.reference, name)
    }
}

/// Model libraries of the document's definitions, each parsed once.
#[derive(Default)]
pub(crate) struct Models<'a> {
    subcircuits: BTreeMap<&'a str, cc_spice_core::netlist::Library>,
    mosfets: BTreeMap<&'a str, cc_spice_core::netlist::Library>,
}

/// Node `u1.mid` inside a block as a deck calls it (`xu1.mid`), and whether
/// `name` is inside one of the `blocks` ([`instance_names`]) at all.
pub(crate) fn in_block(blocks: &BTreeMap<String, String>, name: String) -> (String, bool) {
    for (i, _) in name.match_indices('.') {
        let (block, rest) = name.split_at(i);
        if let Some(x) = blocks.get(block) {
            return (format!("{x}{rest}"), true);
        }
    }
    (name, false)
}

/// Element `u1.v2` inside a block as SPICE calls it: `v.xu1.v2`.
pub(crate) fn element_in_block(blocks: &BTreeMap<String, String>, name: String) -> String {
    let (name, inside) = in_block(blocks, name);
    let letter = name.rsplit('.').next().and_then(|d| d.chars().next());
    match letter.filter(|_| inside) {
        Some(l) => format!("{l}.{name}"),
        None => name,
    }
}

/// The circuit of `components`, whose models `sch` defines. With `blocks`
/// (names from [`instance_names`]) the subcircuit blocks are returned
/// rather than expanded.
pub(crate) fn parts_circuit<'a>(
    components: &'a BTreeMap<String, Component>,
    sch: &'a Schematic,
    wiring: &dyn Wiring,
    models: &mut Models<'a>,
    named_blocks: Option<&BTreeMap<String, String>>,
) -> Result<(Circuit, Vec<Block>)> {
    let mut blocks = Vec::new();
    let mut c = Circuit::new();
    for comp in components.values() {
        if comp.kind.is_net_symbol() {
            continue;
        }
        let net = |pin: &str| wiring.net(comp, pin);
        if comp.kind == ComponentKind::Subcircuit {
            let name = comp.value.as_deref().unwrap_or_default();
            let def = sch.subcircuits.get(name).ok_or_else(|| {
                diagnosed(
                    Diagnosis::MissingValue,
                    &comp.reference,
                    format!("{}: no subcircuit definition {name:?}", comp.reference),
                )
            })?;
            // An unwired pin is a node only the subcircuit sees (as in
            // SPICE), named like the block's inside nodes: `x1.out`.
            let nodes: Vec<String> = def
                .pins
                .iter()
                .map(|p| {
                    net(p)
                        .unwrap_or_else(|_| format!("{}.{p}", comp.reference.to_ascii_lowercase()))
                })
                .collect();
            let params: Vec<(String, f64)> =
                comp.params.iter().map(|(k, v)| (k.clone(), *v)).collect();
            if let Some(names) = named_blocks {
                let r = comp.reference.to_ascii_lowercase();
                blocks.push(Block {
                    name: names.get(&r).cloned().unwrap_or_else(|| format!("x{r}")),
                    part: r,
                    subcircuit: name.to_owned(),
                    nodes,
                    params,
                });
                continue;
            }
            let lib = match models.subcircuits.entry(name) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(cc_spice_core::netlist::parse_library(&def.text)?)
                }
            };
            lib.instantiate(name, &comp.reference, &nodes, &params, &mut c)
                .map_err(|e| {
                    EngineError::InvalidParams(format!(
                        "{} (subcircuit {name}): {e}",
                        comp.reference
                    ))
                })?;
            continue;
        }
        let optional = |pin: &str| -> Result<Option<String>> { Ok(wiring.contact(comp, pin)) };
        if crate::parts::add(&mut c, comp, &net, &optional)? {
            continue;
        }
        if comp.kind == ComponentKind::OpAmp {
            // Output driven against ground by gain · (v(+) - v(-)).
            let gain = comp.params.get("gain").copied().unwrap_or(OPAMP_GAIN);
            let ctrl = (c.node(&net("1")?)?, c.node(&net("2")?)?);
            c.add_between(
                &comp.reference,
                ElementKind::Vcvs { gain, ctrl },
                &net("3")?,
                "0",
            )?;
            continue;
        }
        if comp.kind.is_mosfet() {
            let (mut model, mut geometry) = (mos_model(comp.kind), mos_geometry(comp.kind));
            if comp.value.is_none() {
                for (k, v) in &comp.params {
                    set_mos_param(&mut model, &mut geometry, k, *v);
                }
            }
            // Discrete-style part: the bulk is tied to the source; the
            // four-pin parts bring it out.
            let source = c.node(&net("S")?)?;
            let gate = c.node(&net("G")?)?;
            let bulk = if comp.kind.pins().contains(&"B") {
                c.node(&net("B")?)?
            } else {
                source
            };
            let element = if let Some(name) = comp.value.as_deref() {
                let def = sch.mos_models.get(name).ok_or_else(|| {
                    diagnosed(
                        Diagnosis::MissingValue,
                        &comp.reference,
                        format!(
                            "{}: no MOSFET model {name:?} in this document",
                            comp.reference
                        ),
                    )
                })?;
                let wrong = |message: String| {
                    diagnosed(
                        Diagnosis::BadValue,
                        &comp.reference,
                        format!("{} (model {name}): {message}", comp.reference),
                    )
                };
                if def.p_channel != comp.kind.is_p_channel() {
                    return Err(wrong("the model is of the other channel".into()));
                }
                let lib = match models.mosfets.entry(name) {
                    std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(cc_spice_core::netlist::parse_library(&def.text)?)
                    }
                };
                // The part's own default size, then what it sets.
                let mut size = comp.params.clone();
                size.entry("w".into()).or_insert(geometry.w);
                size.entry("l".into()).or_insert(geometry.l);
                let size: Vec<(String, f64)> = size.into_iter().collect();
                let element = lib
                    .mosfet(name, &size, gate, bulk)
                    .map_err(|e| wrong(e.to_string()))?;
                if element
                    .mos_channel()
                    .is_some_and(|c| (c == Channel::P) != def.p_channel)
                {
                    return Err(wrong("the stored text is of the other channel".into()));
                }
                element
            } else {
                ElementKind::Mosfet {
                    model,
                    geometry,
                    gate,
                    bulk,
                }
            };
            c.add_between(&comp.reference, element, &net("D")?, &net("S")?)?;
            continue;
        }
        if matches!(comp.kind, ComponentKind::Npn | ComponentKind::Pnp) {
            let mut model = bjt_model(comp.kind);
            for (k, v) in &comp.params {
                match bjt_field(&mut model, k) {
                    Some(BjtField::Value(f)) => *f = *v,
                    Some(BjtField::Infinite(f)) => *f = (*v != 0.0).then_some(*v),
                    // The document only stores names it accepts.
                    None => {}
                }
            }
            let base = c.node(&net("B")?)?;
            c.add_between(
                &comp.reference,
                ElementKind::Bjt { model, base },
                &net("C")?,
                &net("E")?,
            )?;
            continue;
        }
        let (pos, neg) = (net("1")?, net("2")?);
        let value = || -> Result<f64> {
            let v = comp.value.as_deref().ok_or_else(|| {
                diagnosed(
                    Diagnosis::MissingValue,
                    &comp.reference,
                    format!("{} has no value", comp.reference),
                )
            })?;
            check_value(v).map_err(|e| match e {
                EngineError::Diagnosed {
                    kind,
                    subject,
                    message,
                } => EngineError::Diagnosed {
                    kind,
                    subject,
                    message: format!("{}: {message}", comp.reference),
                },
                other => other,
            })
        };
        let source = || -> Result<Waveform> {
            match (&comp.source, &comp.value) {
                (Some(w), _) => Ok(wave(w)),
                (None, Some(_)) => Ok(Waveform::Dc { value: value()? }),
                (None, None) => Err(diagnosed(
                    Diagnosis::MissingValue,
                    &comp.reference,
                    format!("{} needs a value or source", comp.reference),
                )),
            }
        };
        let kind = match comp.kind {
            // Expanded above.
            ComponentKind::Subcircuit => continue,
            ComponentKind::Resistor => ElementKind::Resistor { ohms: value()? },
            ComponentKind::Capacitor => ElementKind::Capacitor { farads: value()? },
            ComponentKind::Inductor => ElementKind::Inductor { henries: value()? },
            ComponentKind::VoltageSource => ElementKind::VoltageSource { wave: source()? },
            ComponentKind::CurrentSource => ElementKind::CurrentSource { wave: source()? },
            ComponentKind::Diode | ComponentKind::Led | ComponentKind::Zener => {
                let d = diode_model(comp.kind);
                let param = |k: &str, default: f64| comp.params.get(k).copied().unwrap_or(default);
                ElementKind::Diode {
                    model: DiodeModel {
                        is: param("is", d.is),
                        n: param("n", d.n),
                        xti: param("xti", d.xti),
                        eg: param("eg", d.eg),
                        rs: param("rs", d.rs),
                        cjo: param("cjo", d.cjo),
                        vj: param("vj", d.vj),
                        m: param("m", d.m),
                        fc: param("fc", d.fc),
                        tt: param("tt", d.tt),
                        bv: comp.params.get("bv").copied().or(d.bv),
                        ibv: param("ibv", d.ibv),
                        kf: param("kf", d.kf),
                        af: param("af", d.af),
                        ..d
                    },
                }
            }
            ComponentKind::Vcvs | ComponentKind::Vccs => {
                let ctrl = (c.node(&net("3")?)?, c.node(&net("4")?)?);
                if comp.kind == ComponentKind::Vcvs {
                    ElementKind::Vcvs {
                        gain: value()?,
                        ctrl,
                    }
                } else {
                    ElementKind::Vccs { gm: value()?, ctrl }
                }
            }
            ComponentKind::BehaviouralVoltage | ComponentKind::BehaviouralCurrent => {
                let text = comp.value.as_deref().unwrap_or("");
                let mut kind = cc_spice_core::netlist::behavioural_element_in(
                    &mut c,
                    comp.kind == ComponentKind::BehaviouralCurrent,
                    text,
                    &|n| {
                        let n = wiring.read_net(comp, n);
                        named_blocks.map_or(n.clone(), |b| in_block(b, n).0)
                    },
                    &|e| {
                        let e = wiring.read_element(comp, e);
                        match named_blocks {
                            Some(b) if wiring.carried(&e).is_none() => element_in_block(b, e),
                            _ => e,
                        }
                    },
                )
                .map_err(|e| {
                    diagnosed(
                        Diagnosis::BadValue,
                        &comp.reference,
                        format!("{}: {e}", comp.reference),
                    )
                })?;
                if let ElementKind::Behavioural { inputs, .. } = &mut kind {
                    for q in inputs {
                        if let Quantity::Current(e) = q
                            && let Some(net) = wiring.carried(e)
                        {
                            *q = Quantity::Voltage(c.node(&net)?, NodeId::GROUND);
                        }
                    }
                }
                kind
            }
            ComponentKind::OpAmp
            | ComponentKind::Npn
            | ComponentKind::Pnp
            | ComponentKind::Nmos
            | ComponentKind::Pmos
            | ComponentKind::Nmos4
            | ComponentKind::Pmos4
            | ComponentKind::Ground
            | ComponentKind::PowerPort
            | ComponentKind::NetLabel
            | ComponentKind::Sheet
            | ComponentKind::SheetPort
            | ComponentKind::Bus
            | ComponentKind::BusEntry
            | ComponentKind::Switch
            | ComponentKind::SwitchSpdt
            | ComponentKind::PushButton
            | ComponentKind::Vswitch
            | ComponentKind::Relay
            | ComponentKind::Fuse
            | ComponentKind::Lamp
            | ComponentKind::DcMotor
            | ComponentKind::ArduinoUno
            | ComponentKind::BluePill
            | ComponentKind::OpAmpReal => continue,
        };
        c.add_between(&comp.reference, kind, &pos, &neg)?;
        if let Some(mag) = comp.params.get("ac_mag") {
            let phase = comp.params.get("ac_phase").copied().unwrap_or(0.0);
            c.set_ac(&comp.reference, *mag, phase)?;
        }
        if let Some(ic) = comp.params.get("ic") {
            c.set_ic(&comp.reference, *ic)?;
        }
        let (tc1, tc2) = (comp.params.get("tc1"), comp.params.get("tc2"));
        if tc1.is_some() || tc2.is_some() {
            let tc = |v: Option<&f64>| v.copied().unwrap_or(0.0);
            c.set_tc(&comp.reference, tc(tc1), tc(tc2))?;
        }
    }
    Ok((c, blocks))
}
