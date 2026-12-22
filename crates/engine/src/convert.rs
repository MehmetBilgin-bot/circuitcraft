//! Document → simulator circuit conversion (exact connectivity from nets).

use crate::{Diagnosis, EngineError, Result};
use cc_doc::{ComponentKind, Document, SourceWave};
use cc_math::units::parse_si;
use cc_spice_core::{Circuit, DiodeModel, ElementKind, Waveform};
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
        (ComponentKind::OpAmp, "gain") => Some(OPAMP_GAIN),
        _ => None,
    }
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
            ComponentKind::OpAmp | ComponentKind::Ground => continue,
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
