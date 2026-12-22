//! Document → simulator circuit conversion (exact connectivity from nets).

use crate::{Diagnosis, EngineError, Result};
use cc_doc::{ComponentKind, Document, SourceWave};
use cc_math::units::parse_si;
use cc_spice_core::{BjtModel, Circuit, DiodeModel, ElementKind, Polarity, Waveform};
use std::collections::BTreeMap;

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
            _ => None,
        },
        (ComponentKind::Npn | ComponentKind::Pnp, _) => {
            // Infinite (no default value to show) stays `None`.
            bjt_param(bjt_model(kind), name).filter(|v| *v != 0.0 || !is_infinite_param(name))
        }
        (ComponentKind::OpAmp, "gain") => Some(OPAMP_GAIN),
        _ => None,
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

pub fn to_circuit(doc: &Document) -> Result<Circuit> {
    let sch = &doc.schematic;
    let mut pin_net: BTreeMap<String, String> = BTreeMap::new();
    for n in sch.nets() {
        for p in &n.pins {
            pin_net.insert(p.to_string(), n.name.to_ascii_lowercase());
        }
    }
    let diagnosed = |kind, subject: &str, message: String| EngineError::Diagnosed {
        kind,
        subject: subject.to_owned(),
        message,
    };
    if sch
        .components
        .values()
        .all(|c| c.kind == ComponentKind::Ground)
    {
        return Err(diagnosed(
            Diagnosis::EmptyCircuit,
            "",
            "the schematic has no parts to simulate".into(),
        ));
    }
    if !sch
        .components
        .values()
        .any(|c| c.kind == ComponentKind::Ground)
    {
        return Err(diagnosed(
            Diagnosis::NoGround,
            "",
            "the schematic has no ground symbol (0 V reference)".into(),
        ));
    }
    let mut c = Circuit::new();
    for comp in sch.components.values() {
        if comp.kind == ComponentKind::Ground {
            continue;
        }
        let net = |pin: &str| {
            pin_net
                .get(&format!("{}.{pin}", comp.reference))
                .cloned()
                .ok_or_else(|| {
                    let p = format!("{}.{pin}", comp.reference);
                    diagnosed(
                        Diagnosis::UnconnectedPin,
                        &p,
                        format!("pin {p} is not connected"),
                    )
                })
        };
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
            ComponentKind::OpAmp
            | ComponentKind::Npn
            | ComponentKind::Pnp
            | ComponentKind::Ground => continue,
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
    Ok(c)
}
