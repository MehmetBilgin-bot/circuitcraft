//! Document → simulator circuit conversion (exact connectivity from nets).

use crate::{EngineError, Result};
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

pub fn to_circuit(doc: &Document) -> Result<Circuit> {
    let sch = &doc.schematic;
    let mut pin_net: BTreeMap<String, String> = BTreeMap::new();
    for n in sch.nets() {
        for p in &n.pins {
            pin_net.insert(p.to_string(), n.name.to_ascii_lowercase());
        }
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
                    EngineError::InvalidParams(format!(
                        "pin {}.{pin} is not connected",
                        comp.reference
                    ))
                })
        };
        let (pos, neg) = (net("1")?, net("2")?);
        let value = || -> Result<f64> {
            let v = comp.value.as_deref().ok_or_else(|| {
                EngineError::InvalidParams(format!("{} has no value", comp.reference))
            })?;
            parse_si(v).map_err(|e| EngineError::InvalidParams(format!("{}: {e}", comp.reference)))
        };
        let source = || -> Result<Waveform> {
            match (&comp.source, &comp.value) {
                (Some(w), _) => Ok(wave(w)),
                (None, Some(_)) => Ok(Waveform::Dc { value: value()? }),
                (None, None) => Err(EngineError::InvalidParams(format!(
                    "{} needs a value or source",
                    comp.reference
                ))),
            }
        };
        let kind = match comp.kind {
            ComponentKind::Resistor => ElementKind::Resistor { ohms: value()? },
            ComponentKind::Capacitor => ElementKind::Capacitor { farads: value()? },
            ComponentKind::Inductor => ElementKind::Inductor { henries: value()? },
            ComponentKind::VoltageSource => ElementKind::VoltageSource { wave: source()? },
            ComponentKind::CurrentSource => ElementKind::CurrentSource { wave: source()? },
            ComponentKind::Diode => {
                let d = DiodeModel::default();
                ElementKind::Diode {
                    model: DiodeModel {
                        is: comp.params.get("is").copied().unwrap_or(d.is),
                        n: comp.params.get("n").copied().unwrap_or(d.n),
                    },
                }
            }
            ComponentKind::Ground => continue,
        };
        c.add_between(&comp.reference, kind, &pos, &neg)?;
        if let Some(mag) = comp.params.get("ac_mag") {
            let phase = comp.params.get("ac_phase").copied().unwrap_or(0.0);
            c.set_ac(&comp.reference, *mag, phase)?;
        }
    }
    Ok(c)
}
