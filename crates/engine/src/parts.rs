//! Electromechanical parts (D39): hand-operated switches, the
//! voltage-controlled switch, relays, fuses, lamps and DC motors, built
//! from simulator elements. Every part is a pure function of its value and
//! parameters; the defaults are teaching values for common small parts,
//! not a particular product.

use crate::{Diagnosis, EngineError, Result};
use cc_doc::{Component, ComponentKind};
use cc_math::units::parse_si;
use cc_spice_core::{Circuit, ElementKind, FuseModel, SwitchControl, SwitchModel, Waveform};

/// Contact resistance of a closed hand switch or push button (Ω).
pub const SWITCH_RON: f64 = 0.01;
/// Resistance of an open contact (Ω): good insulation, still a path that
/// keeps every node tied to the circuit.
pub const OPEN_OHMS: f64 = 1e9;
/// Coil power of the default relay coil (W): `rcoil = V² / P`.
pub const RELAY_COIL_POWER: f64 = 0.36;
/// Default coil time constant `lcoil / rcoil` (s).
pub const RELAY_COIL_TAU: f64 = 2e-3;
/// Default pick-up and drop-out voltages as fractions of the nominal coil
/// voltage.
pub const RELAY_PICK_UP: f64 = 0.75;
pub const RELAY_DROP_OUT: f64 = 0.1;
/// Default relay contact resistance (Ω).
pub const RELAY_RON: f64 = 0.05;
/// Default fuse: cold resistance `FUSE_R_AMPS / In` (Ω), minimum fusing
/// current `FUSE_IMIN · In`, melting integral `FUSE_I2T_SECONDS · In²`.
pub const FUSE_R_AMPS: f64 = 0.1;
pub const FUSE_IMIN: f64 = 2.0;
pub const FUSE_I2T_SECONDS: f64 = 1.0;
/// Default lamp: hot/cold filament resistance ratio and thermal time
/// constant (s).
pub const LAMP_RATIO: f64 = 10.0;
pub const LAMP_TAU: f64 = 0.05;
/// Exponent of the steady filament temperature over the rated voltage,
/// `θ = (v / V)^γ`: with a hot/cold ratio of 10 the lamp then follows the
/// tungsten rule of thumb `I ∝ V^0.55` within a few percent from 10 % to
/// 100 % of its rated voltage.
pub const LAMP_GAMMA: f64 = 0.51;
/// Default DC motor: a small 6 V hobby motor (about 11 000 rpm and 0.1 A
/// without load, 3 A stalled).
pub const MOTOR_RA: f64 = 2.0;
pub const MOTOR_LA: f64 = 1e-3;
pub const MOTOR_KT: f64 = 5e-3;
pub const MOTOR_J: f64 = 1e-6;
pub const MOTOR_B: f64 = 4e-7;
/// rad/s per rpm: the motor's speed node is in rpm.
pub const RAD_PER_RPM: f64 = std::f64::consts::TAU / 60.0;

pub(crate) fn bad(c: &Component, message: String) -> EngineError {
    EngineError::Diagnosed {
        kind: Diagnosis::BadValue,
        subject: c.reference.clone(),
        message: format!("{}: {message}", c.reference),
    }
}

/// The value as one positive number (`5V`, `1A`), if it is one.
fn rated(c: &Component) -> Option<f64> {
    parse_si(c.value.as_deref().unwrap_or_default())
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// What parameter `name` of part `c` is when it is not set: some follow
/// the part's rating (a relay's coil, a fuse's current) or another
/// parameter (a relay coil's inductance follows its resistance). `None`
/// for other kinds and names, and when the rating cannot be read.
pub fn default_of(c: &Component, name: &str) -> Option<f64> {
    let set = |k: &str| c.params.get(k).copied().or_else(|| default_of(c, k));
    Some(match (c.kind, name) {
        (ComponentKind::Switch, "closed") | (ComponentKind::PushButton, "pressed") => 0.0,
        (ComponentKind::SwitchSpdt, "position") => 1.0,
        (ComponentKind::Switch | ComponentKind::PushButton | ComponentKind::SwitchSpdt, n) => {
            match n {
                "ron" => SWITCH_RON,
                "roff" => OPEN_OHMS,
                _ => return None,
            }
        }
        (ComponentKind::Vswitch, n) => match n {
            "vt" | "vh" | "on" => 0.0,
            "ron" => SwitchModel::DEFAULT.ron,
            "roff" => SwitchModel::DEFAULT.roff,
            _ => return None,
        },
        (ComponentKind::Relay, n) => match n {
            "rcoil" => rated(c)?.powi(2) / RELAY_COIL_POWER,
            "lcoil" => set("rcoil")? * RELAY_COIL_TAU,
            "von" => RELAY_PICK_UP * rated(c)?,
            "voff" => RELAY_DROP_OUT * rated(c)?,
            "ron" => RELAY_RON,
            "roff" => OPEN_OHMS,
            _ => return None,
        },
        (ComponentKind::Fuse, n) => match n {
            "r" => FUSE_R_AMPS / rated(c)?,
            "imin" => FUSE_IMIN * rated(c)?,
            "i2t" => FUSE_I2T_SECONDS * rated(c)?.powi(2),
            "blown" => 0.0,
            _ => return None,
        },
        (ComponentKind::OpAmpReal, n) => crate::opamp::default_of(c, n)?,
        (ComponentKind::Lamp, "ratio") => LAMP_RATIO,
        (ComponentKind::Lamp, "tau") => LAMP_TAU,
        (ComponentKind::DcMotor, n) => match n {
            "ra" => MOTOR_RA,
            "la" => MOTOR_LA,
            "kt" => MOTOR_KT,
            "j" => MOTOR_J,
            "b" => MOTOR_B,
            "tl" => 0.0,
            _ => return None,
        },
        _ => return None,
    })
}

/// Parameter `name`: set, or its default.
pub(crate) fn param(c: &Component, name: &str) -> f64 {
    c.params
        .get(name)
        .copied()
        .or_else(|| default_of(c, name))
        .unwrap_or(0.0)
}

pub(crate) fn positive(c: &Component, name: &str) -> Result<f64> {
    let v = param(c, name);
    if v.is_finite() && v > 0.0 {
        Ok(v)
    } else {
        Err(bad(c, format!("{name} must be positive, got {v}")))
    }
}

/// A 0/1 parameter.
fn flag(c: &Component, name: &str) -> Result<bool> {
    match param(c, name) {
        0.0 => Ok(false),
        1.0 => Ok(true),
        v => Err(bad(c, format!("{name} must be 0 or 1, got {v}"))),
    }
}

/// Checks that the value is one positive number (`5V`, `1A`).
fn rating(c: &Component, what: &str) -> Result<f64> {
    rated(c).ok_or_else(|| {
        bad(
            c,
            format!(
                "value {:?} must be a positive {what}",
                c.value.as_deref().unwrap_or_default()
            ),
        )
    })
}

/// A lamp rating: a voltage and a power in either order (`12V 5W`,
/// `6V/0.3W`).
pub fn lamp_rating(text: &str) -> Option<(f64, f64)> {
    let (mut volts, mut watts) = (None, None);
    for token in text
        .split(|c: char| c.is_whitespace() || c == '/' || c == ',')
        .filter(|t| !t.is_empty())
    {
        let slot = match token.chars().last().map(|c| c.to_ascii_lowercase()) {
            Some('v') => &mut volts,
            Some('w') => &mut watts,
            _ => return None,
        };
        let v = parse_si(token).ok().filter(|v| v.is_finite() && *v > 0.0)?;
        if slot.replace(v).is_some() {
            return None;
        }
    }
    Some((volts?, watts?))
}

/// Element names of a part's insides: `k1.coil`. References never contain
/// a dot, so these cannot clash with another part.
pub(crate) fn inside(c: &Component, what: &str) -> String {
    format!("{}.{what}", c.reference.to_ascii_lowercase())
}

/// Adds the elements of an electromechanical part. `net` gives the net of
/// a pin that must be wired, `optional` that of a contact pin that may be
/// left unwired (`None`). Returns false for other kinds.
pub(crate) fn add(
    circuit: &mut Circuit,
    c: &Component,
    net: &dyn Fn(&str) -> Result<String>,
    optional: &dyn Fn(&str) -> Result<Option<String>>,
) -> Result<bool> {
    let r = c.reference.to_ascii_lowercase();
    match c.kind {
        ComponentKind::Switch | ComponentKind::PushButton => {
            let key = if c.kind == ComponentKind::Switch {
                "closed"
            } else {
                "pressed"
            };
            let ohms = if flag(c, key)? {
                positive(c, "ron")?
            } else {
                positive(c, "roff")?
            };
            circuit.add_between(&r, ElementKind::Resistor { ohms }, &net("1")?, &net("2")?)?;
        }
        ComponentKind::SwitchSpdt => {
            let position = param(c, "position");
            if position != 1.0 && position != 2.0 {
                return Err(bad(c, format!("position must be 1 or 2, got {position}")));
            }
            let (ron, roff) = (positive(c, "ron")?, positive(c, "roff")?);
            let Some(com) = optional("COM")? else {
                return Ok(true);
            };
            for (pin, closed) in [("1", position == 1.0), ("2", position == 2.0)] {
                if let Some(throw) = optional(pin)? {
                    let ohms = if closed { ron } else { roff };
                    circuit.add_between(
                        &inside(c, pin),
                        ElementKind::Resistor { ohms },
                        &com,
                        &throw,
                    )?;
                }
            }
        }
        ComponentKind::Vswitch => {
            let model = SwitchModel {
                vt: param(c, "vt"),
                vh: param(c, "vh"),
                ron: positive(c, "ron")?,
                roff: positive(c, "roff")?,
            };
            if !(model.vh.is_finite() && model.vh >= 0.0 && model.vt.is_finite()) {
                return Err(bad(c, "vt must be finite and vh not negative".into()));
            }
            let control =
                SwitchControl::Voltage(circuit.node(&net("3")?)?, circuit.node(&net("4")?)?);
            let on = flag(c, "on")?;
            circuit.add_between(
                &r,
                ElementKind::Switch { model, control, on },
                &net("1")?,
                &net("2")?,
            )?;
        }
        ComponentKind::Relay => relay(circuit, c, net, optional)?,
        ComponentKind::Fuse => {
            rating(c, "rated current, e.g. 1A")?;
            let model = FuseModel {
                r: positive(c, "r")?,
                imin: positive(c, "imin")?,
                i2t: positive(c, "i2t")?,
            };
            let blown = flag(c, "blown")?;
            circuit.add_between(
                &r,
                ElementKind::Fuse { model, blown },
                &net("1")?,
                &net("2")?,
            )?;
        }
        ComponentKind::Lamp => lamp(circuit, c, &net("1")?, &net("2")?)?,
        ComponentKind::DcMotor => motor(circuit, c, &net("1")?, &net("2")?)?,
        ComponentKind::ArduinoUno | ComponentKind::BluePill => {
            crate::boards::add(circuit, c, net, optional)?
        }
        ComponentKind::OpAmpReal => crate::opamp::add(circuit, c, net)?,
        _ => return Ok(false),
    }
    Ok(true)
}

/// Relay: coil `rcoil` + `lcoil` from A1 to A2; a sense source turns the
/// coil current into coil volts, `|i| · rcoil`, which energises both
/// contacts above `von` and releases them below `voff` (SPICE `SW`
/// thresholds `vt = (von + voff)/2`, `vh = (von - voff)/2`). The NC
/// contact is the same switch with its resistances swapped. A coil works
/// with either polarity.
fn relay(
    circuit: &mut Circuit,
    c: &Component,
    net: &dyn Fn(&str) -> Result<String>,
    optional: &dyn Fn(&str) -> Result<Option<String>>,
) -> Result<()> {
    rating(c, "nominal coil voltage, e.g. 5V")?;
    let rcoil = positive(c, "rcoil")?;
    let lcoil = positive(c, "lcoil")?;
    let von = positive(c, "von")?;
    let voff = param(c, "voff");
    if !(voff.is_finite() && voff >= 0.0 && voff < von) {
        return Err(bad(
            c,
            format!("voff must be at least 0 and below von ({von}), got {voff}"),
        ));
    }
    let (ron, roff) = (positive(c, "ron")?, positive(c, "roff")?);
    let mid = inside(c, "coil");
    circuit.add_between(
        &inside(c, "rcoil"),
        ElementKind::Resistor { ohms: rcoil },
        &net("A1")?,
        &mid,
    )?;
    let coil = inside(c, "lcoil");
    circuit.add_between(
        &coil,
        ElementKind::Inductor { henries: lcoil },
        &mid,
        &net("A2")?,
    )?;
    let sense = inside(c, "sense");
    let kind = cc_spice_core::netlist::behavioural_element(
        circuit,
        false,
        &format!("abs(i({coil}))*{rcoil:e}"),
    )
    .map_err(|e| bad(c, e))?;
    circuit.add_between(&sense, kind, &sense, "0")?;
    let Some(com) = optional("COM")? else {
        return Ok(());
    };
    let control = SwitchControl::Voltage(circuit.node(&sense)?, cc_spice_core::NodeId::GROUND);
    let make = SwitchModel {
        vt: (von + voff) / 2.0,
        vh: (von - voff) / 2.0,
        ron,
        roff,
    };
    let contacts = [
        ("NO", make),
        (
            "NC",
            SwitchModel {
                ron: roff,
                roff: ron,
                ..make
            },
        ),
    ];
    for (pin, model) in contacts {
        if let Some(throw) = optional(pin)? {
            circuit.add_between(
                &inside(c, &pin.to_ascii_lowercase()),
                ElementKind::Switch {
                    model,
                    control: control.clone(),
                    on: false,
                },
                &com,
                &throw,
            )?;
        }
    }
    Ok(())
}

/// Lamp: a filament whose resistance runs from `rhot / ratio` (cold) to
/// `rhot = V²/P` (hot) with its temperature `θ` (0 cold, 1 at the rated
/// voltage), and a thermal node `θ` that settles at `(v/V)^γ` with time
/// constant `tau` (a 1 Ω resistor and a `tau` farad capacitor fed by
/// that current). The current flows from pin 1 to pin 2.
fn lamp(circuit: &mut Circuit, c: &Component, a: &str, b: &str) -> Result<()> {
    let text = c.value.as_deref().unwrap_or_default();
    let (volts, watts) = lamp_rating(text).ok_or_else(|| {
        bad(
            c,
            format!("value {text:?} must give a voltage and a power, e.g. 12V 5W"),
        )
    })?;
    let ratio = param(c, "ratio");
    if !(ratio.is_finite() && ratio >= 1.0) {
        return Err(bad(c, format!("ratio must be at least 1, got {ratio}")));
    }
    let tau = positive(c, "tau")?;
    let hot = volts * volts / watts;
    let cold = hot / ratio;
    let th = inside(c, "th");
    let r = c.reference.to_ascii_lowercase();
    let filament = cc_spice_core::netlist::behavioural_element(
        circuit,
        true,
        &format!("v({a},{b})/({cold:e}+{:e}*v({th}))", hot - cold),
    )
    .map_err(|e| bad(c, e))?;
    circuit.add_between(&r, filament, a, b)?;
    // (v² + ε²)^(γ/2) / V^γ, with ε = 1 µV per volt rated: smooth at 0 V.
    let eps = volts * 1e-6;
    let heat = cc_spice_core::netlist::behavioural_element(
        circuit,
        true,
        &format!(
            "pow((v({a},{b})*v({a},{b})+{:e})/{:e},{:e})",
            eps * eps,
            volts * volts,
            LAMP_GAMMA / 2.0
        ),
    )
    .map_err(|e| bad(c, e))?;
    circuit.add_between(&inside(c, "heat"), heat, "0", &th)?;
    circuit.add_between(
        &inside(c, "rth"),
        ElementKind::Resistor { ohms: 1.0 },
        &th,
        "0",
    )?;
    circuit.add_between(
        &inside(c, "cth"),
        ElementKind::Capacitor { farads: tau },
        &th,
        "0",
    )?;
    Ok(())
}

/// DC motor: `ra` and `la` in series with the back-EMF `kt·ω` from pin 1
/// to pin 2; the torque `kt·i` drives the speed node (`<ref>.rpm`, 1 V =
/// 1 rpm) against the inertia `j` (a capacitor), viscous friction `b` (a
/// resistor) and the load torque `tl` (a current source).
fn motor(circuit: &mut Circuit, c: &Component, a: &str, b: &str) -> Result<()> {
    let ra = positive(c, "ra")?;
    let la = positive(c, "la")?;
    let kt = positive(c, "kt")?;
    let j = positive(c, "j")?;
    let friction = param(c, "b");
    let load = param(c, "tl");
    if !(friction.is_finite() && friction >= 0.0) {
        return Err(bad(c, format!("b must be at least 0, got {friction}")));
    }
    if !load.is_finite() {
        return Err(bad(c, format!("tl must be finite, got {load}")));
    }
    let (m, e, rpm) = (inside(c, "m"), inside(c, "e"), inside(c, "rpm"));
    circuit.add_between(&inside(c, "ra"), ElementKind::Resistor { ohms: ra }, a, &m)?;
    let la_name = inside(c, "la");
    circuit.add_between(&la_name, ElementKind::Inductor { henries: la }, &m, &e)?;
    let speed = circuit.node(&rpm)?;
    circuit.add_between(
        &inside(c, "emf"),
        ElementKind::Vcvs {
            gain: kt * RAD_PER_RPM,
            ctrl: (speed, cc_spice_core::NodeId::GROUND),
        },
        &e,
        b,
    )?;
    circuit.add_between(
        &inside(c, "torque"),
        ElementKind::Cccs {
            gain: kt,
            ctrl: la_name,
        },
        "0",
        &rpm,
    )?;
    circuit.add_between(
        &inside(c, "inertia"),
        ElementKind::Capacitor {
            farads: j * RAD_PER_RPM,
        },
        &rpm,
        "0",
    )?;
    if friction > 0.0 {
        circuit.add_between(
            &inside(c, "friction"),
            ElementKind::Resistor {
                ohms: 1.0 / (friction * RAD_PER_RPM),
            },
            &rpm,
            "0",
        )?;
    }
    if load != 0.0 {
        circuit.add_between(
            &inside(c, "load"),
            ElementKind::CurrentSource {
                wave: Waveform::dc(load),
            },
            &rpm,
            "0",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamp_ratings_need_a_voltage_and_a_power() {
        assert_eq!(lamp_rating("12V 5W"), Some((12.0, 5.0)));
        assert_eq!(lamp_rating("300mW/6v"), Some((6.0, 0.3)));
        for bad in ["12V", "5W", "12V 5W 3W", "12 5", "", "-1V 5W", "12V 0W"] {
            assert_eq!(lamp_rating(bad), None, "{bad}");
        }
    }

    fn part(kind: ComponentKind, value: Option<&str>) -> Component {
        Component {
            reference: "X1".to_owned(),
            kind,
            value: value.map(str::to_owned),
            source: None,
            position: (0.0, 0.0),
            params: Default::default(),
            rotation: 0,
            footprint: None,
            pad_map: Default::default(),
            program: None,
            path: Vec::new(),
            own: Default::default(),
        }
    }

    #[test]
    fn every_parameter_shows_the_default_the_simulation_uses() {
        let kinds = [
            (ComponentKind::Switch, None),
            (ComponentKind::SwitchSpdt, None),
            (ComponentKind::PushButton, None),
            (ComponentKind::Vswitch, None),
            (ComponentKind::Relay, Some("5V")),
            (ComponentKind::Fuse, Some("1A")),
            (ComponentKind::Lamp, Some("12V 5W")),
            (ComponentKind::DcMotor, None),
            (ComponentKind::OpAmpReal, None),
            (ComponentKind::OpAmpReal, Some("LM358")),
        ];
        for (kind, value) in kinds {
            let c = part(kind, value);
            for name in kind.param_names() {
                assert!(
                    default_of(&c, name).is_some_and(f64::is_finite),
                    "{kind:?} {name}"
                );
            }
        }
        // A rating moves the defaults that follow it.
        let relay = part(ComponentKind::Relay, Some("12V"));
        assert_eq!(default_of(&relay, "rcoil"), Some(400.0));
        assert_eq!(default_of(&relay, "lcoil"), Some(0.8));
        assert_eq!(default_of(&relay, "von"), Some(9.0));
        let mut coil = relay.clone();
        coil.params.insert("rcoil".to_owned(), 100.0);
        assert_eq!(default_of(&coil, "lcoil"), Some(0.2));
        let fuse = part(ComponentKind::Fuse, Some("500m"));
        assert_eq!(default_of(&fuse, "r"), Some(0.2));
        assert_eq!(default_of(&fuse, "i2t"), Some(0.25));
        // An unreadable rating has no default; the netlist reports it.
        assert_eq!(default_of(&part(ComponentKind::Fuse, Some("x")), "r"), None);
        assert_eq!(
            default_of(&part(ComponentKind::Resistor, None), "ron"),
            None
        );
    }
}
