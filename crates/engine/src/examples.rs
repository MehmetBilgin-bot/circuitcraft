//! Built-in example circuits for teaching.
//!
//! Each example is an ordinary document plus a suggested analysis (an engine
//! command and its parameters), so the UI, CLI and MCP agents can open it and
//! run "the interesting simulation" with one call. The circuits mirror the
//! ngspice golden netlists in `crates/spice-core/tests/golden/`, and the
//! engine tests compare their results against those golden files.

use crate::{EngineError, Result};
use cc_doc::{ComponentKind, Document, PinRef, SourceWave};
use serde_json::{Value, json};

/// Names accepted by `document.load_example`, in menu order.
pub const NAMES: [&str; 34] = [
    "rc_lowpass",
    "rc_discharge",
    "voltage_divider",
    "led_resistor",
    "half_wave_rectifier",
    "rlc_ringing",
    "diode_iv",
    "diode_thermometer",
    "diode_recovery",
    "zener_regulator",
    "ce_amplifier",
    "class_ab_stage",
    "cmos_inverter",
    "opamp_inverting",
    "opamp_bandwidth",
    "opamp_slew",
    "noise_preamp",
    "tolerance_filter",
    "filter_spec",
    "sheet_filter",
    "filter_bank",
    "param_lowpass",
    "am_modulator",
    "soft_limiter",
    "mos_body_effect",
    "mos_short_channel",
    "mos_model_card",
    "mos_leakage",
    "split_supply",
    "relay_lamp",
    "live_panel",
    "uno_panel",
    "uno_bus_dac",
    "blue_pill_panel",
];

/// The measurement script of `filter_spec`: the data sheet of the filter.
pub const FILTER_SPEC: &str = "\
* Data sheet of the filter: LOW= and HIGH= are its limits.
* Step response: the input jumps from 0 V to 1 V at 0.5 ms.
.tran 2u 5m
.meas tran final     FIND v(out) AT=4.5m  LOW=0.99 HIGH=1.01
.meas tran top       MAX v(out)
.meas tran overshoot PARAM='100*(top-final)/final'  HIGH=5
.meas tran rise      TRIG v(out) VAL='0.1*final' RISE=1
+                    TARG v(out) VAL='0.9*final' RISE=1  HIGH=400u
.meas tran settling  TRIG AT=0.5m TARG v(out) VAL='1.01*final' CROSS=LAST  HIGH=1m

* Frequency response.
.ac dec 50 10 100k
.meas ac gain        FIND vdb(out) AT=20  LOW=-0.1 HIGH=0.1
.meas ac corner      WHEN vdb(out)='gain-3.0103' FALL=1  LOW=1k HIGH=1.2k
.meas ac stopband    FIND vdb(out) AT=10k  HIGH=-35
";

/// Topics the examples are grouped by in menus, in order.
pub const TOPICS: [&str; 6] = [
    "basics",
    "diodes",
    "transistors",
    "analog",
    "electromech",
    "mcu",
];

/// The topic of example `name` (one of [`TOPICS`]).
pub fn topic(name: &str) -> &'static str {
    match name {
        "led_resistor"
        | "half_wave_rectifier"
        | "diode_iv"
        | "diode_thermometer"
        | "diode_recovery"
        | "zener_regulator" => "diodes",
        "ce_amplifier" | "class_ab_stage" | "cmos_inverter" | "mos_body_effect"
        | "mos_short_channel" | "mos_model_card" | "mos_leakage" => "transistors",
        "opamp_inverting" | "opamp_bandwidth" | "opamp_slew" | "noise_preamp"
        | "tolerance_filter" | "filter_spec" | "sheet_filter" | "filter_bank" | "am_modulator"
        | "soft_limiter" => "analog",
        "relay_lamp" | "live_panel" => "electromech",
        "uno_panel" | "uno_bus_dac" | "blue_pill_panel" => "mcu",
        _ => "basics",
    }
}

/// The single-pole op-amp macro model of the `opamp_bandwidth` example:
/// a textbook model written for CircuitCraft (MIT OR Apache-2.0), the
/// kind of text a vendor model file holds.
pub const OPAMP_MACRO_MODEL: &str = "\
* Single-pole op-amp macro model (CircuitCraft example)
* DC gain 100 dB, dominant pole 10 Hz (gain-bandwidth 1 MHz),
* input resistance 1 Mohm, output resistance 75 ohm.
.subckt opamp1 inp inn out
Rin inp inn 1meg
* Transconductance stage into R1 || C1: gain gm*R1 = 1e5, pole 1/(2 pi R1 C1)
G1 0 n1 inp inn 1m
R1 n1 0 100meg
C1 n1 0 159.155p
* Unity-gain buffer and output resistance
E1 n2 0 n1 0 1
Rout n2 out 75
.ends opamp1
";

/// The model card of the `mos_model_card` example: a BSIM3v3 NMOS of a
/// generic 3.3 V, 0.35 µm process. The numbers are round teaching values
/// chosen for CircuitCraft (MIT OR Apache-2.0), not a foundry's.
pub const NMOS_035_MODEL: &str = "\
* Generic 0.35 um NMOS, BSIM3v3 (CircuitCraft example, teaching values)
.model n035 NMOS(LEVEL=49 VERSION=3.3 TNOM=27 TOX=7.5n XJ=0.12u NCH=2e17
+ VTH0=0.5 K1=0.56 K2=-0.01 K3=20 K3B=1 W0=1u NLX=0.18u
+ DVT0=2.2 DVT1=0.5 DVT2=-0.05
+ U0=430 UA=1e-10 UB=1.8e-18 UC=3e-11 VSAT=1.1e5 A0=1.1 AGS=0.2 KETA=-0.01
+ RDSW=700 WINT=0.05u LINT=0.03u VOFF=-0.09 NFACTOR=1.2
+ ETA0=0.06 ETAB=-0.04 DSUB=0.55
+ PCLM=1.0 PDIBLC1=0.3 PDIBLC2=0.003 DROUT=0.6 PSCBE1=5e8 PSCBE2=2e-6
+ KT1=-0.11 KT2=0.02 UTE=-1.5
+ CGSO=0.2n CGDO=0.2n CGBO=1p CJ=0.9m PB=0.8 MJ=0.35 CJSW=0.3n MJSW=0.2
+ JS=1e-6 RSH=4)
";

/// The model card of the `mos_leakage` example: a BSIM4 NMOS of a generic
/// 1.2 V, 60 nm process. Round teaching values chosen for CircuitCraft
/// (MIT OR Apache-2.0), not a foundry's.
pub const NMOS_060_MODEL: &str = "\
* Generic 60 nm NMOS, BSIM4 (CircuitCraft example, teaching values)
.model n60 NMOS(LEVEL=54 VERSION=4.8 TNOM=27 TOXE=2.1n TOXP=1.8n TOXM=2.1n EPSROX=3.9
+ XJ=40n NDEP=3e18 NSD=2e20 NGATE=1.5e20 VTH0=0.36 K1=0.45 K2=0.01 K3=-0.5 LPE0=20n
+ DVT0=1.2 DVT1=0.7 DVT2=-0.03 DVTP0=10n DVTP1=0.3 VOFF=-0.12 NFACTOR=1.4 CIT=1e-4
+ CDSC=2e-4 ETA0=0.05 ETAB=-0.03 DSUB=0.5 U0=0.035 UA=1e-9 UB=2e-18 UC=-3e-11
+ VSAT=1.1e5 A0=1.2 AGS=0.4 KETA=-0.03 RDSW=150 LINT=4n WINT=4n
+ PCLM=0.5 PDIBLC1=0.1 PDIBLC2=0.004 DROUT=0.5 PDITS=0.05 PDITSD=0.5 PVAG=0.3
+ KT1=-0.15 KT2=0.03 UTE=-1.4 UA1=2e-9 UB1=-2e-18 AT=2e4
+ IGCMOD=1 IGBMOD=1 AIGC=0.0125 BIGC=1.9m CIGC=0.06 AIGSD=0.0122 BIGSD=1.8m CIGSD=0.05
+ PIGCD=1.2 AGIDL=1e-10 BGIDL=2.3e9 CGIDL=0.5 EGIDL=0.6
+ KVTH0=5n SAREF=1u SBREF=1u CGSO=0.1n CGDO=0.1n CGBO=10p CJS=1m MJS=0.4 PBS=0.9
+ CJSWS=0.1n CJSWGS=0.2n DMCG=60n DMCI=60n DMDG=60n RSH=8)
";

/// A parametrised RC low-pass block: `fc` sets the corner frequency.
pub const RC_LOWPASS_MODEL: &str = "\
* RC low-pass filter block (CircuitCraft example).
* fc sets the corner frequency 1/(2 pi R C); r is the series resistor.
.subckt rclp in out PARAMS: fc=1k r=10k
R1 in out {r}
C1 out 0 {1/(2*pi*fc*r)}
.ends rclp
";

/// An ideal analog multiplier block: a behavioural (B) source.
pub const MULTIPLIER_MODEL: &str = "\
* Analog multiplier block (CircuitCraft example).
* out = k * v(x) * v(y) against ground; k is in 1/V.
.subckt vmul x y out PARAMS: k=1
B1 out 0 V=k*v(x)*v(y)
.ends vmul
";

/// Example metadata: English title (document data) and suggested analysis.
pub struct Info {
    pub name: &'static str,
    pub title: &'static str,
    pub command: &'static str,
    pub params: Value,
    /// What the result view should open on: `"voltages"` or `"currents"`.
    pub view: &'static str,
    /// The signals it should start with; empty for all of them.
    pub signals: &'static [&'static str],
}

impl Info {
    /// The `suggested_analysis` object of `document.load_example`.
    pub fn suggestion(&self) -> Value {
        let mut out = json!({ "command": self.command, "params": self.params, "view": self.view });
        if let Some(o) = out.as_object_mut()
            && !self.signals.is_empty()
        {
            o.insert("signals".into(), json!(self.signals));
        }
        out
    }
}

pub fn info(name: &str) -> Option<Info> {
    let (title, command, params) = match name {
        "rc_lowpass" => (
            "RC low-pass example",
            "sim.run_tran",
            json!({ "tstop": 0.005 }),
        ),
        "rc_discharge" => (
            "Charged capacitor discharging (initial condition, UIC)",
            "sim.run_tran",
            json!({ "tstop": 0.005, "tstep": 2e-5, "uic": true }),
        ),
        "voltage_divider" => ("Voltage divider", "sim.run_op", json!({})),
        "led_resistor" => ("LED with series resistor", "sim.run_op", json!({})),
        "half_wave_rectifier" => (
            "Half-wave rectifier",
            "sim.run_tran",
            json!({ "tstop": 0.04, "tstep": 1e-5 }),
        ),
        "rlc_ringing" => (
            "Series RLC ringing",
            "sim.run_tran",
            json!({ "tstop": 0.001, "tstep": 5e-7 }),
        ),
        "diode_iv" => (
            "Diode I-V curve",
            "sim.run_dc",
            json!({ "source": "V1", "start": -2.0, "stop": 5.0, "step": 0.05 }),
        ),
        "diode_thermometer" => (
            "Diode thermometer (temperature sweep)",
            "sim.run_dc",
            json!({ "source": crate::TEMP_SWEEP, "start": -40.0, "stop": 125.0, "step": 5.0 }),
        ),
        "diode_recovery" => (
            "Diode reverse recovery (stored charge)",
            "sim.run_tran",
            json!({ "tstop": 1.5e-7, "tstep": 1e-9 }),
        ),
        "zener_regulator" => (
            "Zener shunt regulator (DC sweep)",
            "sim.run_dc",
            json!({ "source": "V1", "start": 0.0, "stop": 20.0, "step": 0.2 }),
        ),
        "ce_amplifier" => (
            "Common-emitter transistor amplifier (gain about -4.6)",
            "sim.run_tran",
            json!({ "tstop": 0.003, "tstep": 1e-5 }),
        ),
        "class_ab_stage" => (
            "Crossover distortion: a push-pull output stage without bias (class B) and one biased by two diodes (class AB) (distortion analysis)",
            "sim.run_fourier",
            json!({ "freq": 1000.0, "signals": ["v(b)", "v(ab)"] }),
        ),
        "cmos_inverter" => (
            "CMOS inverter transfer curve (DC sweep)",
            "sim.run_dc",
            json!({ "source": "V1", "start": 0.0, "stop": 5.0, "step": 0.05 }),
        ),
        "opamp_inverting" => (
            "Inverting op-amp amplifier (gain -4.7)",
            "sim.run_tran",
            json!({ "tstop": 0.002, "tstep": 5e-6 }),
        ),
        "opamp_bandwidth" => (
            "Op-amp bandwidth: non-inverting amplifier with a macro-model subcircuit (AC)",
            "sim.run_ac",
            json!({ "sweep": "dec", "points": 20, "fstart": 10.0, "fstop": 1e7 }),
        ),
        "opamp_slew" => (
            "Real op-amp: an LM741 follower limited by its slew rate and its supplies",
            "sim.run_tran",
            json!({ "tstop": 200e-6, "tstep": 0.2e-6 }),
        ),
        "noise_preamp" => (
            "Noise of a gain-101 preamplifier with an NE5532 (noise analysis)",
            "sim.run_noise",
            json!({ "output": "v(out)", "input": "V1", "sweep": "dec", "points": 20,
                    "fstart": 1.0, "fstop": 1e6 }),
        ),
        "filter_spec" => (
            "Measurements: a low-pass filter tested against its data sheet with a script; one requirement is not met",
            crate::commands::measure::ID,
            json!({}),
        ),
        "tolerance_filter" => (
            "Tolerances: Sallen-Key low-pass with 1 % resistors and 10 % capacitors (Monte Carlo)",
            "sim.monte_carlo",
            json!({
                "analysis": "sim.run_ac",
                "params": { "sweep": "dec", "points": 40, "fstart": 100.0, "fstop": 1e4 },
                "signals": ["v(out)"],
                "runs": 500,
                "measures": [
                    { "signal": "v(out)", "what": "bandwidth", "low": 1050.0, "high": 1200.0 },
                    { "signal": "v(out)", "what": "max" }
                ],
                "curves": 20
            }),
        ),
        "sheet_filter" => (
            "Hierarchical sheets: one low-pass stage drawn once and placed twice in series (AC)",
            "sim.run_ac",
            json!({ "sweep": "dec", "points": 20, "fstart": 10.0, "fstop": 1e5 }),
        ),
        "filter_bank" => (
            "Filter bank: one band-pass sheet in three blocks, each with its own capacitors (AC)",
            "sim.run_ac",
            json!({ "sweep": "dec", "points": 50, "fstart": 10.0, "fstop": 1e5 }),
        ),
        "param_lowpass" => (
            "Parametrised subcircuit: two RC low-pass blocks, fc = 1 kHz and 10 kHz (AC)",
            "sim.run_ac",
            json!({ "sweep": "dec", "points": 20, "fstart": 10.0, "fstop": 1e6 }),
        ),
        "am_modulator" => (
            "AM modulator: a 10 kHz carrier times (1 + 0.5 sin 500 Hz) in a multiplier block",
            "sim.run_tran",
            json!({ "tstop": 0.002, "tstep": 1e-6 }),
        ),
        "soft_limiter" => (
            "Soft limiter: a behavioural source 2*tanh(3*v(f)) after an RC filter",
            "sim.run_tran",
            json!({ "tstop": 0.003, "tstep": 2e-6 }),
        ),
        "mos_body_effect" => (
            "Body effect: NMOS source followers, bulk on the source (M1) and on ground (M2) (DC sweep)",
            "sim.run_dc",
            json!({ "source": "V1", "start": 0.0, "stop": 5.0, "step": 0.05 }),
        ),
        "mos_short_channel" => (
            "Short channel: the same NMOS at level 1 (M1) and level 3 (M2), output curves at VG = 3 V (DC sweep)",
            "sim.run_dc",
            json!({ "source": "V2", "start": 0.0, "stop": 5.0, "step": 0.05 }),
        ),
        "mos_model_card" => (
            "BSIM3v3 model card: one model, two sizes of the same W/L, output curves at VG = 3.3 V (DC sweep)",
            "sim.run_dc",
            json!({ "source": "V2", "start": 0.0, "stop": 3.3, "step": 0.05 }),
        ),
        "mos_leakage" => (
            "BSIM4 model card of a 60 nm process: transfer curves of a 60 nm and a 240 nm channel, leakage at VG = 0 (DC sweep)",
            "sim.run_dc",
            json!({ "source": "V1", "start": 0.0, "stop": 1.2, "step": 0.02 }),
        ),
        "split_supply" => (
            "Split +/-12 V supply drawn with power ports and net labels",
            "sim.run_op",
            json!({}),
        ),
        "live_panel" => (
            "Live panel: a switch for an LED, a switch for a motor, a push button for a relay and its lamp (start the live simulation and click them)",
            "sim.run_op",
            json!({}),
        ),
        "uno_panel" => (
            "Arduino Uno: blinking LED, button, and an LED dimmed by the voltage on A0 (start the live simulation)",
            "sim.run_tran",
            json!({ "tstop": 0.01, "tstep": 1e-5 }),
        ),
        "uno_bus_dac" => (
            "Buses: an Arduino Uno counts on the 8-line bus D[0..7], a resistor ladder on its own sheet turns the number into a voltage",
            "sim.run_tran",
            json!({ "tstop": 0.005, "tstep": 2e-6 }),
        ),
        "blue_pill_panel" => (
            "Blue Pill (STM32F103): blinking LED, button, and an LED dimmed by the voltage on PA0 (start the live simulation)",
            "sim.run_tran",
            json!({ "tstop": 0.02, "tstep": 1e-5 }),
        ),
        "relay_lamp" => (
            "Relay: a 5 V pulse on the coil moves the changeover contact from lamp LA2 to lamp LA1 (inrush, fuse)",
            "sim.run_tran",
            json!({ "tstop": 0.2, "tstep": 50e-6 }),
        ),
        _ => return None,
    };
    // The diode and output-curve examples are about device currents.
    let view = match name {
        "diode_iv" | "diode_recovery" | "mos_short_channel" | "mos_model_card" | "mos_leakage"
        | "relay_lamp" => "currents",
        _ => "voltages",
    };
    Some(Info {
        name: NAMES.into_iter().find(|n| *n == name)?,
        title,
        command,
        params,
        view,
        // Fifteen fast curves would hide the ramp; the outputs are the
        // point of a filter bank.
        signals: match name {
            "filter_bank" => &["v(low)", "v(mid)", "v(high)"],
            "uno_bus_dac" => &["v(d7)", "v(out)"],
            _ => &[],
        },
    })
}

/// Small helper to place parts and wires.
struct Builder {
    doc: Document,
}

impl Builder {
    fn new(title: &str) -> Self {
        Self {
            doc: Document::new(title),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        kind: ComponentKind,
        r: &str,
        value: Option<&str>,
        source: Option<SourceWave>,
        at: (f32, f32),
        rotation: u16,
    ) -> Result<&mut Self> {
        let sch = &mut self.doc.schematic;
        sch.add_component(kind, Some(r), value.map(str::to_owned), source)?;
        sch.move_component(r, at)?;
        sch.rotate_component(r, rotation)?;
        Ok(self)
    }

    /// Leads the wire from `a` to `b` through `corners`.
    fn bend(&mut self, a: &str, b: &str, corners: &[(f32, f32)]) -> Result<&mut Self> {
        let pin = |s: &str| {
            PinRef::parse(s).ok_or_else(|| EngineError::InvalidParams(format!("bad pin {s}")))
        };
        let (a, b) = (pin(a)?, pin(b)?);
        self.doc
            .schematic
            .set_wire_corners(&a, &b, corners.to_vec())?;
        Ok(self)
    }

    /// Two sources in series that make the rails `+volts` and `-volts`
    /// (power ports PWR1 and PWR2) around the ground GND1 at `at`.
    fn rails(&mut self, volts: f64, (x, y): (f32, f32)) -> Result<&mut Self> {
        let (up, down) = (format!("+{volts}V"), format!("-{volts}V"));
        let dc = Some(SourceWave::Dc { value: volts });
        self.part(K::VoltageSource, "VP", None, dc.clone(), (x, y - 4.0), 0)?
            .part(K::VoltageSource, "VN", None, dc, (x, y + 4.0), 0)?
            .part(K::PowerPort, "PWR1", Some(&up), None, (x, y - 9.0), 0)?
            .part(K::PowerPort, "PWR2", Some(&down), None, (x, y + 9.0), 0)?
            .part(K::Ground, "GND1", None, None, (x + 4.0, y + 1.0), 0)?
            .wire("VP.1", "PWR1.1", None)?
            .wire("VP.2", "GND1.1", None)?
            .wire("VN.1", "GND1.1", None)?
            .wire("VN.2", "PWR2.1", None)
    }

    fn bus(&mut self, r: &str, name: &str, points: &[(f32, f32)]) -> Result<&mut Self> {
        self.doc.schematic.add_bus(Some(r), name, points)?;
        Ok(self)
    }

    /// Joins pin `pin` to line `line` of bus `bus`.
    fn tap(&mut self, bus: &str, pin: &str, line: &str) -> Result<&mut Self> {
        let pin = PinRef::parse(pin)
            .ok_or_else(|| EngineError::InvalidParams(format!("bad pin {pin}")))?;
        let line = [line.to_owned()];
        crate::bus::connect(
            &mut self.doc.schematic,
            bus,
            &[pin],
            Some(&line),
            &Default::default(),
        )?;
        Ok(self)
    }

    /// Gives the part at `path` (`SH1.C1`) a value of its own in that place.
    fn own(&mut self, path: &str, value: &str) -> Result<&mut Self> {
        self.doc.schematic.edit_part(path, |sch, r| {
            if let Some(c) = sch.components.get_mut(r) {
                c.value = Some(value.to_owned());
            }
            Ok::<_, EngineError>(())
        })?;
        Ok(self)
    }

    fn param(&mut self, r: &str, name: &str, v: f64) -> Result<&mut Self> {
        self.doc.schematic.set_param(r, name, Some(v))?;
        Ok(self)
    }

    fn wire(&mut self, a: &str, b: &str, net: Option<&str>) -> Result<&mut Self> {
        let pin = |s: &str| {
            PinRef::parse(s).ok_or_else(|| EngineError::InvalidParams(format!("bad pin {s}")))
        };
        self.doc
            .schematic
            .connect(pin(a)?, pin(b)?, net.map(str::to_owned))?;
        Ok(self)
    }
}

use ComponentKind as K;

/// Builds example `name`.
pub fn build(name: &str) -> Result<Document> {
    let info = info(name)
        .ok_or_else(|| EngineError::InvalidParams(format!("unknown example {name:?}")))?;
    let mut b = Builder::new(info.title);
    match info.name {
        "rc_lowpass" => {
            let step = SourceWave::Pulse {
                v1: 0.0,
                v2: 5.0,
                delay: 0.0,
                rise: 1e-9,
                fall: 1e-9,
                width: 1.0,
                period: 0.0,
            };
            b.part(K::VoltageSource, "V1", None, Some(step), (0.0, 0.0), 0)?
                .param("V1", "ac_mag", 1.0)?
                .part(K::Resistor, "R1", Some("1k"), None, (10.0, -6.0), 0)?
                .part(K::Capacitor, "C1", Some("1u"), None, (20.0, 0.0), 0)?
                .part(K::Ground, "GND1", None, None, (10.0, 8.0), 0)?
                .wire("V1.1", "R1.1", Some("in"))?
                .wire("R1.2", "C1.1", Some("out"))?
                .wire("C1.2", "GND1.1", None)?
                .wire("V1.2", "GND1.1", None)?;
        }
        "rc_discharge" => {
            // C1 starts at 5 V (ic) and empties through R1: no source and no
            // operating point, so the run uses uic.
            b.part(K::Capacitor, "C1", Some("1u"), None, (0.0, 0.0), 0)?
                .param("C1", "ic", 5.0)?
                .part(K::Resistor, "R1", Some("1k"), None, (10.0, 0.0), 0)?
                .part(K::Ground, "GND1", None, None, (5.0, 8.0), 0)?
                .wire("C1.1", "R1.1", Some("out"))?
                .wire("C1.2", "GND1.1", None)?
                .wire("R1.2", "GND1.1", None)?;
        }
        "voltage_divider" => {
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 5.0 }),
                (0.0, 0.0),
                0,
            )?
            .part(K::Resistor, "R1", Some("4.7k"), None, (6.0, -6.0), 270)?
            .part(K::Resistor, "R2", Some("10k"), None, (12.0, 0.0), 0)?
            .part(K::Ground, "GND1", None, None, (6.0, 7.0), 0)?
            .wire("V1.1", "R1.1", Some("in"))?
            .wire("R1.2", "R2.1", Some("out"))?
            .wire("R2.2", "GND1.1", None)?
            .wire("V1.2", "GND1.1", None)?;
        }
        "led_resistor" => {
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 5.0 }),
                (0.0, 0.0),
                0,
            )?
            .part(K::Resistor, "R1", Some("330"), None, (6.0, -6.0), 270)?
            .part(K::Led, "LED1", None, None, (12.0, 0.0), 0)?
            .part(K::Ground, "GND1", None, None, (6.0, 7.0), 0)?
            .wire("V1.1", "R1.1", Some("in"))?
            .wire("R1.2", "LED1.1", Some("a"))?
            .wire("LED1.2", "GND1.1", None)?
            .wire("V1.2", "GND1.1", None)?;
        }
        "half_wave_rectifier" => {
            let sine = SourceWave::Sine {
                offset: 0.0,
                amplitude: 10.0,
                freq: 50.0,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(K::VoltageSource, "V1", None, Some(sine), (0.0, 0.0), 0)?
                .part(K::Diode, "D1", None, None, (6.0, -6.0), 270)?
                .param("D1", "is", 1e-14)?
                .param("D1", "n", 1.0)?
                .part(K::Capacitor, "C1", Some("100u"), None, (12.0, 0.0), 0)?
                .part(K::Resistor, "R1", Some("1k"), None, (18.0, 0.0), 0)?
                .part(K::Ground, "GND1", None, None, (9.0, 7.0), 0)?
                .wire("V1.1", "D1.1", Some("in"))?
                .wire("D1.2", "C1.1", Some("out"))?
                .wire("C1.1", "R1.1", None)?
                .wire("C1.2", "GND1.1", None)?
                .wire("R1.2", "GND1.1", None)?
                .wire("V1.2", "GND1.1", None)?;
        }
        "rlc_ringing" => {
            let step = SourceWave::Pulse {
                v1: 0.0,
                v2: 1.0,
                delay: 0.0,
                rise: 1e-6,
                fall: 1e-6,
                width: 1.0,
                period: 0.0,
            };
            b.part(K::VoltageSource, "V1", None, Some(step), (0.0, 0.0), 0)?
                .part(K::Resistor, "R1", Some("10"), None, (6.0, -6.0), 270)?
                .part(K::Inductor, "L1", Some("1m"), None, (14.0, -6.0), 270)?
                .part(K::Capacitor, "C1", Some("1u"), None, (20.0, 0.0), 0)?
                .part(K::Ground, "GND1", None, None, (10.0, 7.0), 0)?
                .wire("V1.1", "R1.1", Some("in"))?
                .wire("R1.2", "L1.1", Some("a"))?
                .wire("L1.2", "C1.1", Some("b"))?
                .wire("C1.2", "GND1.1", None)?
                .wire("V1.2", "GND1.1", None)?;
        }
        "diode_iv" => {
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 0.0 }),
                (0.0, 0.0),
                0,
            )?
            .part(K::Resistor, "R1", Some("100"), None, (6.0, -6.0), 270)?
            .part(K::Diode, "D1", None, None, (12.0, 0.0), 0)?
            .param("D1", "is", 1e-14)?
            .param("D1", "n", 1.05)?
            .part(K::Ground, "GND1", None, None, (6.0, 7.0), 0)?
            .wire("V1.1", "R1.1", Some("in"))?
            .wire("R1.2", "D1.1", Some("a"))?
            .wire("D1.2", "GND1.1", None)?
            .wire("V1.2", "GND1.1", None)?;
        }
        "diode_recovery" => {
            // A diode conducting 43 mA is driven hard into reverse at
            // 20 ns: the charge stored by TT keeps it conducting backwards
            // for ~60 ns before it snaps off (`diode_recovery.cir`).
            let pulse = SourceWave::Pulse {
                v1: 5.0,
                v2: -5.0,
                delay: 2e-8,
                rise: 1e-8,
                fall: 1e-8,
                width: 2e-7,
                period: 4e-7,
            };
            b.part(K::VoltageSource, "V1", None, Some(pulse), (0.0, 0.0), 0)?
                .part(K::Resistor, "R1", Some("100"), None, (6.0, -6.0), 270)?
                .part(K::Diode, "D1", None, None, (12.0, 0.0), 0)?
                .param("D1", "is", 1e-14)?
                .param("D1", "n", 1.0)?
                .param("D1", "rs", 1.0)?
                .param("D1", "cjo", 5e-12)?
                .param("D1", "vj", 0.75)?
                .param("D1", "m", 0.4)?
                .param("D1", "tt", 1e-7)?
                .part(K::Ground, "GND1", None, None, (6.0, 7.0), 0)?
                .wire("V1.1", "R1.1", Some("in"))?
                .wire("R1.2", "D1.1", Some("a"))?
                .wire("D1.2", "GND1.1", None)?
                .wire("V1.2", "GND1.1", None)?;
        }
        "zener_regulator" => {
            // A 5.1 V zener (part defaults) across a 1 kΩ load, fed through
            // 220 Ω: above ~6.2 V in the output stays near 5.1 V
            // (`zener_regulator.cir`). D1 is turned over: cathode up.
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 12.0 }),
                (0.0, 0.0),
                0,
            )?
            .part(K::Resistor, "R1", Some("220"), None, (6.0, -6.0), 270)?
            .part(K::Zener, "D1", None, None, (12.0, 0.0), 180)?
            .part(K::Resistor, "R2", Some("1k"), None, (18.0, 0.0), 0)?
            .part(K::Ground, "GND1", None, None, (9.0, 7.0), 0)?
            .wire("V1.1", "R1.1", Some("in"))?
            .wire("R1.2", "D1.2", Some("out"))?
            .wire("D1.2", "R2.1", None)?
            .wire("D1.1", "GND1.1", None)?
            .wire("R2.2", "GND1.1", None)?
            .wire("V1.2", "GND1.1", None)?;
        }
        "ce_amplifier" => {
            // NPN (part defaults) biased by the R1/R2 divider with RE in
            // the emitter: about 1.4 mA, v(c) near 5.5 V. The 0.2 V sine
            // reaches the base through C1 and comes out of the collector
            // about 4.6 times larger, inverted (`bjt_ce_amplifier.cir`).
            let sine = SourceWave::Sine {
                offset: 0.0,
                amplitude: 0.2,
                freq: 1e3,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(K::VoltageSource, "V1", None, Some(sine), (0.0, 3.0), 0)?
                .part(K::Capacitor, "C1", Some("10u"), None, (7.0, 0.0), 270)?
                .part(K::Resistor, "R1", Some("47k"), None, (11.0, -7.0), 0)?
                .part(K::Resistor, "R2", Some("10k"), None, (11.0, 7.0), 0)?
                .part(K::Npn, "Q1", None, None, (14.0, 0.0), 0)?
                .part(K::Resistor, "RC", Some("4.7k"), None, (15.0, -7.0), 0)?
                .part(K::Resistor, "RE", Some("1k"), None, (15.0, 7.0), 0)?
                .part(
                    K::VoltageSource,
                    "V2",
                    None,
                    Some(SourceWave::Dc { value: 12.0 }),
                    (22.0, -7.0),
                    0,
                )?
                .part(K::Ground, "GND1", None, None, (0.0, 8.0), 0)?
                .part(K::Ground, "GND2", None, None, (13.0, 12.0), 0)?
                .part(K::Ground, "GND3", None, None, (22.0, -2.0), 0)?
                .wire("V1.1", "C1.1", Some("in"))?
                .wire("C1.2", "Q1.B", Some("b"))?
                .wire("R1.2", "Q1.B", None)?
                .wire("R2.1", "Q1.B", None)?
                .wire("V2.1", "RC.1", Some("vcc"))?
                .wire("RC.1", "R1.1", None)?
                .wire("RC.2", "Q1.C", Some("c"))?
                .wire("Q1.E", "RE.1", Some("e"))?
                .wire("R2.2", "GND2.1", None)?
                .wire("RE.2", "GND2.1", None)?
                .wire("V1.2", "GND1.1", None)?
                .wire("V2.2", "GND3.1", None)?;
        }
        "class_ab_stage" => {
            // Two emitter-follower pairs on the same sine. Around 0 V the
            // class B pair (Q1, Q2) conducts nothing; D1 and D2 keep the
            // class AB pair (Q3, Q4) just switched on.
            let sine = SourceWave::Sine {
                offset: 0.0,
                amplitude: 2.0,
                freq: 1e3,
                delay: 0.0,
                damping: 0.0,
            };
            b.rails(12.0, (-14.0, 0.0))?
                .part(K::VoltageSource, "V1", None, Some(sine), (-4.0, 4.0), 0)?
                .part(K::Ground, "GND2", None, None, (-4.0, 9.0), 0)?
                .part(K::Npn, "Q1", None, None, (6.0, -6.0), 0)?
                .part(K::Pnp, "Q2", None, None, (6.0, 6.0), 0)?
                .part(K::PowerPort, "PWR3", Some("+12V"), None, (7.0, -12.0), 0)?
                .part(K::PowerPort, "PWR4", Some("-12V"), None, (7.0, 12.0), 0)?
                .part(K::Resistor, "RL1", Some("100"), None, (13.0, 4.0), 0)?
                .part(K::Ground, "GND3", None, None, (13.0, 9.0), 0)?
                .part(K::NetLabel, "LBL1", Some("in"), None, (18.0, 0.0), 180)?
                .part(K::Resistor, "R1", Some("4.7k"), None, (22.0, -10.0), 0)?
                .part(K::Diode, "D1", None, None, (22.0, -3.0), 0)?
                .part(K::Diode, "D2", None, None, (22.0, 3.0), 0)?
                .part(K::Resistor, "R2", Some("4.7k"), None, (22.0, 10.0), 0)?
                .part(K::Npn, "Q3", None, None, (30.0, -6.0), 0)?
                .part(K::Pnp, "Q4", None, None, (30.0, 6.0), 0)?
                .part(K::PowerPort, "PWR5", Some("+12V"), None, (22.0, -15.0), 0)?
                .part(K::PowerPort, "PWR6", Some("-12V"), None, (22.0, 15.0), 0)?
                .part(K::PowerPort, "PWR7", Some("+12V"), None, (31.0, -12.0), 0)?
                .part(K::PowerPort, "PWR8", Some("-12V"), None, (31.0, 12.0), 0)?
                .part(K::Resistor, "RL2", Some("100"), None, (37.0, 4.0), 0)?
                .part(K::Ground, "GND4", None, None, (37.0, 9.0), 0)?
                .wire("V1.2", "GND2.1", None)?
                .wire("V1.1", "Q1.B", Some("in"))?
                .wire("V1.1", "Q2.B", None)?
                .wire("Q1.C", "PWR3.1", None)?
                .wire("Q2.C", "PWR4.1", None)?
                .wire("Q1.E", "Q2.E", Some("b"))?
                .wire("Q2.E", "RL1.1", None)?
                .wire("RL1.2", "GND3.1", None)?
                .wire("LBL1.1", "D1.2", None)?
                .wire("D1.2", "D2.1", None)?
                .wire("PWR5.1", "R1.1", None)?
                .wire("R1.2", "D1.1", Some("up"))?
                .wire("D1.1", "Q3.B", None)?
                .wire("D2.2", "R2.1", Some("dn"))?
                .wire("D2.2", "Q4.B", None)?
                .wire("R2.2", "PWR6.1", None)?
                .wire("Q3.C", "PWR7.1", None)?
                .wire("Q4.C", "PWR8.1", None)?
                .wire("Q3.E", "Q4.E", Some("ab"))?
                .wire("Q4.E", "RL2.1", None)?
                .wire("RL2.2", "GND4.1", None)?;
        }
        "cmos_inverter" => {
            // PMOS on top (source at 5 V), NMOS below (source at ground),
            // gates joined at the input, drains at the output. The part
            // defaults (PMOS 2.5 times wider) switch near 2.5 V
            // (`cmos_inverter_parts.cir`).
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 0.0 }),
                (4.0, 2.0),
                0,
            )?
            .part(K::Pmos, "MP", None, None, (12.0, -4.0), 0)?
            .part(K::Nmos, "MN", None, None, (12.0, 4.0), 0)?
            .part(
                K::VoltageSource,
                "V2",
                None,
                Some(SourceWave::Dc { value: 5.0 }),
                (20.0, -4.0),
                0,
            )?
            .part(K::Ground, "GND1", None, None, (4.0, 7.0), 0)?
            .part(K::Ground, "GND2", None, None, (13.0, 9.0), 0)?
            .part(K::Ground, "GND3", None, None, (20.0, 1.0), 0)?
            .wire("V1.1", "MP.G", Some("in"))?
            .wire("MP.G", "MN.G", None)?
            .wire("MP.D", "MN.D", Some("out"))?
            .wire("V2.1", "MP.S", Some("vdd"))?
            .wire("MN.S", "GND2.1", None)?
            .wire("V1.2", "GND1.1", None)?
            .wire("V2.2", "GND3.1", None)?;
        }
        "diode_thermometer" => {
            // 1 mA into a diode: its forward voltage falls by about 2 mV/°C.
            // Beside it, a divider whose upper resistor has a copper-like
            // tc1, so v(b) falls as it warms.
            // I1 is turned over so its arrow (pin 1 → pin 2) points up
            // into the anode.
            b.part(
                K::CurrentSource,
                "I1",
                None,
                Some(SourceWave::Dc { value: 1e-3 }),
                (0.0, 0.0),
                180,
            )?
            .part(K::Diode, "D1", None, None, (6.0, 0.0), 0)?
            .param("D1", "is", 1e-14)?
            .param("D1", "n", 1.05)?
            .part(K::Ground, "GND1", None, None, (3.0, 7.0), 0)?
            .part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 5.0 }),
                (14.0, 0.0),
                0,
            )?
            .part(K::Resistor, "R1", Some("1k"), None, (20.0, -4.0), 0)?
            .param("R1", "tc1", 3.9e-3)?
            .part(K::Resistor, "R2", Some("1k"), None, (20.0, 4.0), 0)?
            .part(K::Ground, "GND2", None, None, (17.0, 10.0), 0)?
            .wire("I1.2", "D1.1", Some("a"))?
            .wire("I1.1", "GND1.1", None)?
            .wire("D1.2", "GND1.1", None)?
            .wire("V1.1", "R1.1", Some("in"))?
            .wire("R1.2", "R2.1", Some("b"))?
            .wire("R2.2", "GND2.1", None)?
            .wire("V1.2", "GND2.1", None)?;
        }
        "opamp_inverting" => {
            let sine = SourceWave::Sine {
                offset: 0.0,
                amplitude: 0.5,
                freq: 1e3,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(K::VoltageSource, "V1", None, Some(sine), (0.0, 0.0), 0)?
                .part(K::Resistor, "R1", Some("10k"), None, (5.0, -4.0), 270)?
                .part(K::Resistor, "R2", Some("47k"), None, (14.0, -9.0), 270)?
                .part(K::OpAmp, "U1", None, None, (14.0, -3.0), 0)?
                .param("U1", "gain", 1e5)?
                .part(K::Resistor, "RL", Some("2k"), None, (21.0, 1.0), 0)?
                .part(K::Ground, "GND1", None, None, (10.0, 7.0), 0)?
                .wire("V1.1", "R1.1", Some("in"))?
                .wire("R1.2", "U1.2", Some("inv"))?
                .wire("U1.2", "R2.1", None)?
                .wire("R2.2", "U1.3", Some("out"))?
                .wire("U1.3", "RL.1", None)?
                .wire("U1.1", "GND1.1", None)?
                .wire("RL.2", "GND1.1", None)?
                .wire("V1.2", "GND1.1", None)?;
        }
        "opamp_bandwidth" => {
            // Gain 1 + R2/R1 = 11 (20.8 dB) until the op-amp's 1 MHz
            // gain-bandwidth runs out near 1 MHz / 11 ≈ 90 kHz. The op-amp
            // is a subcircuit block expanding OPAMP_MACRO_MODEL.
            let def = crate::convert::subcircuit_definition("opamp1", OPAMP_MACRO_MODEL)?;
            b.doc.schematic.define_subcircuit("opamp1", def)?;
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 0.0 }),
                (4.0, 2.0),
                0,
            )?
            .param("V1", "ac_mag", 1.0)?
            .part(K::Subcircuit, "X1", Some("opamp1"), None, (16.0, 0.0), 0)?
            .part(K::Resistor, "R2", Some("10k"), None, (14.0, 4.0), 270)?
            .part(K::Resistor, "R1", Some("1k"), None, (11.0, 8.0), 0)?
            .part(K::Resistor, "RL", Some("10k"), None, (24.0, 2.0), 0)?
            .part(K::Ground, "GND1", None, None, (4.0, 7.0), 0)?
            .part(K::Ground, "GND2", None, None, (11.0, 13.0), 0)?
            .part(K::Ground, "GND3", None, None, (24.0, 7.0), 0)?
            .wire("V1.1", "X1.inp", Some("in"))?
            .wire("X1.inn", "R2.1", Some("fb"))?
            .wire("R2.1", "R1.1", None)?
            .wire("R2.2", "X1.out", None)?
            .wire("X1.out", "RL.1", Some("out"))?
            .wire("R1.2", "GND2.1", None)?
            .wire("RL.2", "GND3.1", None)?
            .wire("V1.2", "GND1.1", None)?;
        }
        "opamp_slew" => {
            // A +-12 V LM741 follower. The input jumps by 19 V, so the
            // output ramps at 0.5 V/us; the supplies stop it 1 V short of
            // the rails, which the 14 V input overshoots.
            let step = SourceWave::Pulse {
                v1: -5.0,
                v2: 14.0,
                delay: 10e-6,
                rise: 0.1e-6,
                fall: 0.1e-6,
                width: 90e-6,
                period: 200e-6,
            };
            b.rails(12.0, (-10.0, 0.0))?
                .part(K::VoltageSource, "V1", None, Some(step), (2.0, 5.0), 0)?
                .part(K::OpAmpReal, "U1", Some("LM741"), None, (12.0, 0.0), 0)?
                .part(K::PowerPort, "PWR3", Some("+12V"), None, (12.0, -6.0), 0)?
                .part(K::PowerPort, "PWR4", Some("-12V"), None, (12.0, 6.0), 0)?
                .part(K::Resistor, "RL", Some("10k"), None, (22.0, 5.0), 0)?
                .part(K::Ground, "GND2", None, None, (2.0, 10.0), 0)?
                .part(K::Ground, "GND3", None, None, (22.0, 10.0), 0)?
                .wire("V1.1", "U1.1", Some("in"))?
                .wire("U1.3", "U1.2", Some("out"))?
                .bend(
                    "U1.3",
                    "U1.2",
                    &[(18.0, 0.0), (18.0, -9.0), (6.0, -9.0), (6.0, -1.0)],
                )?
                .wire("U1.3", "RL.1", None)?
                .wire("U1.V+", "PWR3.1", None)?
                .wire("U1.V-", "PWR4.1", None)?
                .wire("V1.2", "GND2.1", None)?
                .wire("RL.2", "GND3.1", None)?;
        }
        "noise_preamp" => {
            // Gain 1 + R2/R1 = 101. The source resistance RS makes most of
            // the noise; the op-amp and R1 add theirs.
            let signal = Some(SourceWave::Dc { value: 0.0 });
            b.rails(15.0, (-14.0, 0.0))?
                .part(K::VoltageSource, "V1", None, signal, (-4.0, 6.0), 0)?
                .part(K::Resistor, "RS", Some("1k"), None, (2.0, 1.0), 270)?
                .part(K::OpAmpReal, "U1", Some("NE5532"), None, (14.0, 0.0), 0)?
                .part(K::PowerPort, "PWR3", Some("+15V"), None, (14.0, -6.0), 0)?
                .part(K::PowerPort, "PWR4", Some("-15V"), None, (14.0, 6.0), 0)?
                .part(K::Resistor, "R1", Some("100"), None, (4.0, -10.0), 270)?
                .part(K::Resistor, "R2", Some("10k"), None, (14.0, -10.0), 270)?
                .part(K::Resistor, "RL", Some("10k"), None, (24.0, 5.0), 0)?
                .part(K::Ground, "GND2", None, None, (-4.0, 11.0), 0)?
                .part(K::Ground, "GND3", None, None, (-1.0, -8.0), 0)?
                .part(K::Ground, "GND4", None, None, (24.0, 10.0), 0)?
                .wire("V1.1", "RS.1", Some("in"))?
                .wire("RS.2", "U1.1", None)?
                .wire("R1.1", "GND3.1", None)?
                .wire("R1.2", "R2.1", Some("fb"))?
                .wire("R1.2", "U1.2", None)?
                .wire("R2.2", "U1.3", Some("out"))?
                .wire("U1.3", "RL.1", None)?
                .wire("U1.V+", "PWR3.1", None)?
                .wire("U1.V-", "PWR4.1", None)?
                .wire("V1.2", "GND2.1", None)?
                .wire("RL.2", "GND4.1", None)?;
        }
        "tolerance_filter" | "filter_spec" => {
            // Unity-gain Sallen-Key low-pass: f0 = 1/(2 pi R sqrt(C1 C2))
            // = 1.07 kHz and Q = sqrt(C1/C2)/2 = 0.74 when every part has
            // its nominal value.
            let signal = Some(if name == "filter_spec" {
                SourceWave::Pulse {
                    v1: 0.0,
                    v2: 1.0,
                    delay: 0.5e-3,
                    rise: 1e-6,
                    fall: 1e-6,
                    width: 10e-3,
                    period: 20e-3,
                }
            } else {
                SourceWave::Dc { value: 0.0 }
            });
            b.rails(12.0, (-14.0, 0.0))?
                .part(K::VoltageSource, "V1", None, signal, (-4.0, 6.0), 0)?
                .part(K::Resistor, "R1", Some("10k"), None, (2.0, 1.0), 270)?
                .part(K::Resistor, "R2", Some("10k"), None, (11.0, 1.0), 270)?
                .part(K::Capacitor, "C1", Some("22n"), None, (10.0, -12.0), 270)?
                .part(K::Capacitor, "C2", Some("10n"), None, (16.0, 6.0), 0)?
                .part(K::OpAmpReal, "U1", Some("TL072"), None, (23.0, 0.0), 0)?
                .part(K::PowerPort, "PWR3", Some("+12V"), None, (23.0, -6.0), 0)?
                .part(K::PowerPort, "PWR4", Some("-12V"), None, (23.0, 6.0), 0)?
                .part(K::Resistor, "RL", Some("10k"), None, (32.0, 5.0), 0)?
                .part(K::Ground, "GND2", None, None, (-4.0, 11.0), 0)?
                .part(K::Ground, "GND3", None, None, (16.0, 11.0), 0)?
                .part(K::Ground, "GND4", None, None, (32.0, 10.0), 0)?
                .param("V1", "ac_mag", 1.0)?
                .param("R1", "tol", 1.0)?
                .param("R2", "tol", 1.0)?
                .param("C1", "tol", 10.0)?
                .param("C2", "tol", 10.0)?
                .wire("V1.1", "R1.1", Some("in"))?
                .wire("R1.2", "R2.1", Some("mid"))?
                .wire("R1.2", "C1.1", None)?
                .wire("R2.2", "C2.1", Some("plus"))?
                .wire("R2.2", "U1.1", None)?
                .wire("U1.3", "U1.2", Some("out"))?
                .bend(
                    "U1.3",
                    "U1.2",
                    &[(29.0, 0.0), (29.0, -9.0), (17.0, -9.0), (17.0, -1.0)],
                )?
                .wire("U1.3", "C1.2", None)?
                .bend("U1.3", "C1.2", &[(29.0, 0.0), (29.0, -12.0)])?
                .wire("U1.3", "RL.1", None)?
                .wire("U1.V+", "PWR3.1", None)?
                .wire("U1.V-", "PWR4.1", None)?
                .wire("V1.2", "GND2.1", None)?
                .wire("C2.2", "GND3.1", None)?
                .wire("RL.2", "GND4.1", None)?;
        }
        "sheet_filter" => {
            // The Sallen-Key stage of `tolerance_filter` on a sheet of its
            // own, opened by two blocks. The supplies reach the op-amps
            // through power ports, which are the same net on every sheet
            // (`sheet_filter_parts.cir`).
            let signal = Some(SourceWave::Dc { value: 0.0 });
            let stage = Some("stage");
            b.rails(12.0, (-14.0, 0.0))?
                .part(K::VoltageSource, "V1", None, signal, (-3.0, 5.0), 0)?
                .param("V1", "ac_mag", 1.0)?
                .part(K::Ground, "GND2", None, None, (-3.0, 10.0), 0)?
                .part(K::Resistor, "RL", Some("10k"), None, (38.0, 5.0), 0)?
                .part(K::Ground, "GND3", None, None, (38.0, 10.0), 0)?;
            let ports = cc_doc::Sheet::with_ports(&["IN"], &["OUT"])?;
            let name = b.doc.schematic.add_sheet("stage", ports)?;
            let mut s = Builder {
                doc: Document::new(""),
            };
            s.doc.schematic = b.doc.schematic.open_sheet(&name)?;
            s.doc.schematic.move_component("PORT1", (6.0, 13.0))?;
            s.doc.schematic.move_component("PORT2", (46.0, 12.0))?;
            s.part(K::Resistor, "R1", Some("10k"), None, (12.0, 13.0), 270)?
                .part(K::Resistor, "R2", Some("10k"), None, (21.0, 13.0), 270)?
                .part(K::Capacitor, "C1", Some("22n"), None, (20.0, 0.0), 270)?
                .part(K::Capacitor, "C2", Some("10n"), None, (26.0, 18.0), 0)?
                .part(K::OpAmpReal, "U1", Some("TL072"), None, (33.0, 12.0), 0)?
                .part(K::PowerPort, "PWR1", Some("+12V"), None, (33.0, 6.0), 0)?
                .part(K::PowerPort, "PWR2", Some("-12V"), None, (33.0, 18.0), 0)?
                .part(K::Ground, "GND1", None, None, (26.0, 23.0), 0)?
                .wire("PORT1.1", "R1.1", None)?
                .wire("R1.2", "R2.1", None)?
                .wire("R1.2", "C1.1", None)?
                .wire("R2.2", "U1.1", None)?
                .wire("R2.2", "C2.1", None)?
                .wire("C2.2", "GND1.1", None)?
                .wire("U1.V+", "PWR1.1", None)?
                .wire("U1.V-", "PWR2.1", None)?
                .wire("U1.3", "PORT2.1", None)?
                .wire("C1.2", "U1.3", None)?
                .bend("C1.2", "U1.3", &[(37.0, 0.0)])?
                .wire("U1.2", "U1.3", None)?
                .bend("U1.2", "U1.3", &[(29.0, 4.0), (37.0, 4.0)])?;
            b.doc.schematic.close_sheet(&name, s.doc.schematic)?;
            b.part(K::Sheet, "SH1", stage, None, (8.0, 2.0), 0)?
                .part(K::Sheet, "SH2", stage, None, (26.0, 2.0), 0)?
                .wire("V1.1", "SH1.IN", Some("in"))?
                .wire("V1.2", "GND2.1", None)?
                .wire("SH1.OUT", "SH2.IN", Some("mid"))?
                .wire("SH2.OUT", "RL.1", Some("out"))?
                .wire("RL.2", "GND3.1", None)?;
        }
        "filter_bank" => {
            // A multiple-feedback band-pass on a sheet: with C1 = C2 = C,
            // f0 = 1/(2 pi C sqrt((R1||R2) R3)) = 996 Hz for the sheet's
            // 10 nF, gain R3/(2 R1) = 1.06 and Q = pi f0 C R3 = 3.1. SH1
            // and SH3 have capacitors of their own, ten times larger and
            // smaller, which move f0 alone (`filter_bank_parts.cir`).
            let signal = Some(SourceWave::Dc { value: 0.0 });
            b.part(K::VoltageSource, "V1", None, signal, (-6.0, 15.0), 0)?
                .param("V1", "ac_mag", 1.0)?
                .part(K::Ground, "GND1", None, None, (-6.0, 20.0), 0)?;
            let ports = cc_doc::Sheet::with_ports(&["IN"], &["OUT"])?;
            let name = b.doc.schematic.add_sheet("band", ports)?;
            let mut s = Builder {
                doc: Document::new(""),
            };
            s.doc.schematic = b.doc.schematic.open_sheet(&name)?;
            s.doc.schematic.move_component("PORT1", (10.0, 16.0))?;
            s.doc.schematic.move_component("PORT2", (54.0, 17.0))?;
            s.part(K::Resistor, "R1", Some("47k"), None, (16.0, 16.0), 270)?
                .part(K::Resistor, "R2", Some("2.7k"), None, (22.0, 21.0), 0)?
                .part(K::Resistor, "R3", Some("100k"), None, (39.0, 9.0), 270)?
                .part(K::Capacitor, "C1", Some("10n"), None, (28.0, 16.0), 270)?
                .part(K::Capacitor, "C2", Some("10n"), None, (33.0, 2.0), 270)?
                .part(K::OpAmp, "U1", None, None, (39.0, 17.0), 0)?
                .part(K::Ground, "GND1", None, None, (22.0, 26.0), 0)?
                .part(K::Ground, "GND2", None, None, (34.0, 26.0), 0)?
                .wire("PORT1.1", "R1.1", None)?
                .wire("R1.2", "C1.1", None)?
                .wire("R1.2", "R2.1", None)?
                .wire("R2.2", "GND1.1", None)?
                .wire("C1.2", "U1.2", None)?
                .wire("U1.1", "GND2.1", None)?
                .bend("U1.1", "GND2.1", &[(34.0, 18.0)])?
                .wire("U1.3", "PORT2.1", None)?
                .wire("R1.2", "C2.1", None)?
                .bend("R1.2", "C2.1", &[(22.0, 16.0), (22.0, 2.0)])?
                .wire("C2.2", "U1.3", None)?
                .bend("C2.2", "U1.3", &[(46.0, 2.0), (46.0, 17.0)])?
                .wire("U1.2", "R3.1", None)?
                .bend("U1.2", "R3.1", &[(33.0, 16.0), (33.0, 9.0)])?
                .wire("R3.2", "U1.3", None)?
                .bend("R3.2", "U1.3", &[(46.0, 9.0), (46.0, 17.0)])?;
            b.doc.schematic.close_sheet(&name, s.doc.schematic)?;
            for (k, net) in ["low", "mid", "high"].into_iter().enumerate() {
                let y = 12.0 * k as f32;
                let (block, load) = (format!("SH{}", k + 1), format!("RL{}", k + 1));
                let ground = format!("GND{}", k + 2);
                b.part(K::Sheet, &block, Some(&name), None, (10.0, y), 0)?
                    .part(K::Resistor, &load, Some("10k"), None, (24.0, y + 3.0), 0)?
                    .part(K::Ground, &ground, None, None, (24.0, y + 7.0), 0)?
                    .wire("V1.1", &format!("{block}.IN"), (k == 0).then_some("in"))?
                    .wire(&format!("{block}.OUT"), &format!("{load}.1"), Some(net))?
                    .wire(&format!("{load}.2"), &format!("{ground}.1"), None)?;
            }
            b.wire("V1.2", "GND1.1", None)?
                .own("SH1.C1", "100n")?
                .own("SH1.C2", "100n")?
                .own("SH3.C1", "1n")?
                .own("SH3.C2", "1n")?;
        }
        "param_lowpass" => {
            // One model, two blocks: X1 keeps the default fc = 1 kHz, X2
            // sets fc = 10 kHz. RL1/RL2 are 1 MΩ probe loads, so each
            // corner sits 1 % above fc (R || RL drives C).
            let def = crate::convert::subcircuit_definition("rclp", RC_LOWPASS_MODEL)?;
            b.doc.schematic.define_subcircuit("rclp", def)?;
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(SourceWave::Dc { value: 0.0 }),
                (4.0, 4.0),
                0,
            )?
            .param("V1", "ac_mag", 1.0)?
            .part(K::Subcircuit, "X1", Some("rclp"), None, (14.0, 2.0), 0)?
            .part(K::Subcircuit, "X2", Some("rclp"), None, (14.0, 14.0), 0)?
            .param("X2", "fc", 10e3)?
            .part(K::Resistor, "RL1", Some("1meg"), None, (24.0, 4.0), 0)?
            .part(K::Resistor, "RL2", Some("1meg"), None, (24.0, 16.0), 0)?
            .part(K::Ground, "GND1", None, None, (4.0, 9.0), 0)?
            .part(K::Ground, "GND2", None, None, (24.0, 9.0), 0)?
            .part(K::Ground, "GND3", None, None, (24.0, 21.0), 0)?
            .wire("V1.1", "X1.in", Some("in"))?
            .wire("X1.in", "X2.in", None)?
            .wire("X1.out", "RL1.1", Some("out1"))?
            .wire("X2.out", "RL2.1", Some("out2"))?
            .wire("RL1.2", "GND2.1", None)?
            .wire("RL2.2", "GND3.1", None)?
            .wire("V1.2", "GND1.1", None)?;
        }
        "am_modulator" => {
            // out = carrier · modulation: the 10 kHz carrier's envelope
            // follows 1 + 0.5 sin(2π·500 t), between 0.5 V and 1.5 V. The
            // multiplier is a block whose model is a B source.
            let def = crate::convert::subcircuit_definition("vmul", MULTIPLIER_MODEL)?;
            b.doc.schematic.define_subcircuit("vmul", def)?;
            let sine = |offset: f64, amplitude: f64, freq: f64| SourceWave::Sine {
                offset,
                amplitude,
                freq,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(
                K::VoltageSource,
                "V1",
                None,
                Some(sine(0.0, 1.0, 10e3)),
                (4.0, 4.0),
                0,
            )?
            .part(
                K::VoltageSource,
                "V2",
                None,
                Some(sine(1.0, 0.5, 500.0)),
                (4.0, 16.0),
                0,
            )?
            .part(K::Subcircuit, "X1", Some("vmul"), None, (16.0, 6.0), 0)?
            .part(K::Resistor, "RL", Some("10k"), None, (26.0, 8.0), 0)?
            .part(K::Ground, "GND1", None, None, (4.0, 9.0), 0)?
            .part(K::Ground, "GND2", None, None, (4.0, 21.0), 0)?
            .part(K::Ground, "GND3", None, None, (26.0, 13.0), 0)?
            .wire("V1.1", "X1.x", Some("car"))?
            .wire("V2.1", "X1.y", Some("mod"))?
            .wire("X1.out", "RL.1", Some("out"))?
            .wire("RL.2", "GND3.1", None)?
            .wire("V1.2", "GND1.1", None)?
            .wire("V2.2", "GND2.1", None)?;
        }
        "mos_body_effect" => {
            // Two source followers from one gate: M1's bulk is its source
            // (three-pin part), M2's is ground (four-pin part), so M2's
            // threshold rises with its source voltage and s2 stays lower
            // (`mos_body_parts.cir`).
            let dc = |v: f64| Some(SourceWave::Dc { value: v });
            b.part(K::VoltageSource, "V1", None, dc(0.0), (0.0, 9.0), 0)?
                .part(K::Nmos, "M1", None, None, (8.0, 0.0), 0)?
                .part(K::Resistor, "R1", Some("10k"), None, (9.0, 7.0), 0)?
                .part(K::VoltageSource, "V2", None, dc(5.0), (19.0, 0.0), 0)?
                .part(K::Nmos4, "M2", None, None, (8.0, 17.0), 0)?
                .part(K::Resistor, "R2", Some("10k"), None, (9.0, 24.0), 0)?
                .part(K::VoltageSource, "V3", None, dc(5.0), (19.0, 17.0), 0)?
                .part(K::Ground, "GND1", None, None, (0.0, 14.0), 0)?
                .part(K::Ground, "GND2", None, None, (9.0, 12.0), 0)?
                .part(K::Ground, "GND3", None, None, (19.0, 5.0), 0)?
                .part(K::Ground, "GND4", None, None, (13.0, 20.0), 0)?
                .part(K::Ground, "GND5", None, None, (9.0, 29.0), 0)?
                .part(K::Ground, "GND6", None, None, (19.0, 22.0), 0)?
                .wire("V1.1", "M1.G", Some("g"))?
                .wire("M1.G", "M2.G", None)?
                .wire("M1.D", "V2.1", Some("dd1"))?
                .wire("M2.D", "V3.1", Some("dd2"))?
                .wire("M1.S", "R1.1", Some("s1"))?
                .wire("M2.S", "R2.1", Some("s2"))?
                .wire("M2.B", "GND4.1", None)?
                .wire("V1.2", "GND1.1", None)?
                .wire("R1.2", "GND2.1", None)?
                .wire("V2.2", "GND3.1", None)?
                .wire("R2.2", "GND5.1", None)?
                .wire("V3.2", "GND6.1", None)?;
        }
        "mos_short_channel" => {
            // One gate and one drain supply for two copies of the NMOS
            // part: M1 stays at level 1, M2 is switched to level 3 with a
            // ~1 µm process's short-channel parameters. Velocity
            // saturation (VMAX) cuts M2's current; KAPPA and ETA keep it
            // rising past saturation (`mos3_short_channel_parts.cir`).
            let dc = |v: f64| Some(SourceWave::Dc { value: v });
            b.part(K::VoltageSource, "V1", None, dc(3.0), (0.0, 10.0), 0)?
                .part(K::Nmos, "M1", None, None, (8.0, 0.0), 0)?
                .part(K::Nmos, "M2", None, None, (18.0, 0.0), 0)?
                .param("M2", "level", 3.0)?
                .param("M2", "theta", 0.06)?
                .param("M2", "eta", 0.05)?
                .param("M2", "kappa", 0.3)?
                .param("M2", "vmax", 1.5e5)?
                .param("M2", "xj", 0.2e-6)?
                .param("M2", "nsub", 1.5e16)?
                .part(K::VoltageSource, "V2", None, dc(0.0), (28.0, -1.0), 0)?
                .part(K::Ground, "GND1", None, None, (0.0, 15.0), 0)?
                .part(K::Ground, "GND2", None, None, (9.0, 6.0), 0)?
                .part(K::Ground, "GND3", None, None, (19.0, 6.0), 0)?
                .part(K::Ground, "GND4", None, None, (28.0, 4.0), 0)?
                .wire("V1.1", "M1.G", Some("g"))?
                .wire("V1.1", "M2.G", None)?
                .wire("M1.D", "M2.D", Some("d"))?
                .wire("M2.D", "V2.1", None)?
                .wire("M1.S", "GND2.1", None)?
                .wire("M2.S", "GND3.1", None)?
                .wire("V1.2", "GND1.1", None)?
                .wire("V2.2", "GND4.1", None)?;
        }
        "mos_model_card" | "mos_leakage" => {
            // Two transistors of one model card, drains and gates joined.
            // `mos_model_card`: BSIM3v3, both W/L = 10, M2 ten times as
            // long. A level-1 model gives both the same current; the card
            // lets velocity saturation and the threshold roll-off of the
            // 0.35 µm channel cut M1's (`bsim3_sizes_parts.cir`).
            // `mos_leakage`: BSIM4, W = 1 µm, L = 60 nm and 240 nm: the
            // current left at VG = 0 (`bsim4_leakage_parts.cir`).
            let bsim4 = name == "mos_leakage";
            let (cards, model, vg, vd, sizes) = if bsim4 {
                let sizes = [(60e-9, 1e-6), (240e-9, 1e-6)];
                (NMOS_060_MODEL, "n60", 0.0, 1.2, sizes)
            } else {
                let sizes = [(0.35e-6, 3.5e-6), (3.5e-6, 35e-6)];
                (NMOS_035_MODEL, "n035", 3.3, 0.0, sizes)
            };
            for m in cc_spice_core::netlist::mos_models(cards)? {
                let def = cc_doc::MosModelDef {
                    p_channel: false,
                    level: m.level,
                    text: m.text,
                };
                b.doc.schematic.define_mos_model(&m.name, def)?;
            }
            let dc = |v: f64| Some(SourceWave::Dc { value: v });
            let [(l1, w1), (l2, w2)] = sizes;
            let model = Some(model);
            b.part(K::VoltageSource, "V1", None, dc(vg), (0.0, 10.0), 0)?
                .part(K::Nmos, "M1", model, None, (8.0, 0.0), 0)?
                .param("M1", "l", l1)?
                .param("M1", "w", w1)?
                .part(K::Nmos, "M2", model, None, (18.0, 0.0), 0)?
                .param("M2", "l", l2)?
                .param("M2", "w", w2)?
                .part(K::VoltageSource, "V2", None, dc(vd), (28.0, -1.0), 0)?
                .part(K::Ground, "GND1", None, None, (0.0, 15.0), 0)?
                .part(K::Ground, "GND2", None, None, (9.0, 6.0), 0)?
                .part(K::Ground, "GND3", None, None, (19.0, 6.0), 0)?
                .part(K::Ground, "GND4", None, None, (28.0, 4.0), 0)?
                .wire("V1.1", "M1.G", Some("g"))?
                .wire("V1.1", "M2.G", None)?
                .wire("M1.D", "M2.D", Some("d"))?
                .wire("M2.D", "V2.1", None)?
                .wire("M1.S", "GND2.1", None)?
                .wire("M2.S", "GND3.1", None)?
                .wire("V1.2", "GND1.1", None)?
                .wire("V2.2", "GND4.1", None)?;
        }
        "live_panel" => {
            // Made for the live simulation (sim.live_start): every switch
            // starts open. S1 lights LED1 through R1 (about 18 mA); S2
            // runs the motor M1; holding the push button S3 pulls in the
            // 12 V relay K1, whose contact lights LA1 through the fuse
            // F1. D1 and D2 are freewheeling diodes: they carry the
            // current of the coil and of the motor's winding when their
            // switch opens, instead of a spark.
            let dc = |v: f64| Some(SourceWave::Dc { value: v });
            let port = Some("+12V");
            b.part(K::VoltageSource, "V1", None, dc(12.0), (-8.0, 2.0), 0)?
                .part(K::PowerPort, "PWR1", port, None, (-8.0, -3.0), 0)?
                .part(K::Ground, "GND1", None, None, (-8.0, 7.0), 0)?
                .part(K::PowerPort, "PWR2", port, None, (2.0, -12.0), 0)?
                .part(K::Switch, "S1", None, None, (2.0, -5.0), 0)?
                .part(K::Resistor, "R1", Some("560"), None, (2.0, 2.0), 0)?
                .part(K::Led, "LED1", None, None, (2.0, 9.0), 0)?
                .part(K::Ground, "GND2", None, None, (2.0, 16.0), 0)?
                .part(K::PowerPort, "PWR3", port, None, (10.0, -12.0), 0)?
                .part(K::Switch, "S2", None, None, (10.0, -5.0), 0)?
                .part(K::DcMotor, "M1", None, None, (10.0, 4.0), 0)?
                .part(K::Diode, "D2", None, None, (15.0, 4.0), 180)?
                .part(K::Ground, "GND3", None, None, (10.0, 12.0), 0)?
                .part(K::PowerPort, "PWR4", port, None, (22.0, -12.0), 0)?
                .part(K::Fuse, "F1", Some("1A"), None, (22.0, -4.0), 0)?
                .part(K::Relay, "K1", Some("12V"), None, (24.0, 4.0), 180)?
                .part(K::Lamp, "LA1", Some("12V 5W"), None, (21.0, 12.0), 0)?
                .part(K::Ground, "GND4", None, None, (21.0, 19.0), 0)?
                .part(K::Diode, "D1", None, None, (32.0, 4.0), 180)?
                .part(K::Ground, "GND5", None, None, (27.0, 12.0), 0)?
                .part(K::PowerPort, "PWR5", port, None, (36.0, -12.0), 0)?
                .part(K::PushButton, "S3", None, None, (36.0, -5.0), 0)?
                .wire("V1.1", "PWR1.1", None)?
                .wire("V1.2", "GND1.1", None)?
                .wire("PWR2.1", "S1.1", None)?
                .wire("S1.2", "R1.1", None)?
                .wire("R1.2", "LED1.1", Some("led"))?
                .wire("LED1.2", "GND2.1", None)?
                .wire("PWR3.1", "S2.1", None)?
                .wire("S2.2", "M1.1", Some("motor"))?
                .wire("M1.2", "GND3.1", None)?
                .wire("D2.2", "M1.1", None)?
                .wire("D2.1", "GND3.1", None)?
                .wire("PWR4.1", "F1.1", None)?
                .wire("F1.2", "K1.COM", None)?
                .wire("K1.NO", "LA1.1", Some("lamp"))?
                .wire("LA1.2", "GND4.1", None)?
                .wire("PWR5.1", "S3.1", None)?
                .wire("S3.2", "K1.A2", Some("coil"))?
                .wire("K1.A1", "GND5.1", None)?
                .wire("D1.2", "K1.A2", None)?
                .wire("D1.1", "K1.A1", None)?;
        }
        "uno_panel" => {
            // Made for the live simulation. The program blinks LED1 (D13)
            // at 1 Hz, lights LED2 (D8) while S1 pulls D2 to ground, and
            // dims LED3 (D6, PWM) with the voltage on A0, which V1 sweeps
            // over 0.1 .. 4.9 V every 4 s like a slow sensor.
            let sensor = SourceWave::Sine {
                offset: 2.5,
                amplitude: 2.4,
                freq: 0.25,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(K::ArduinoUno, "U1", None, None, (0.0, 0.0), 0)?
                .part(K::PowerPort, "PWR1", Some("+5V"), None, (-12.0, -14.0), 0)?
                .part(K::Ground, "GND1", None, None, (-12.0, -8.0), 0)?
                .part(K::VoltageSource, "V1", None, Some(sensor), (-14.0, 6.0), 0)?
                .part(K::Ground, "GND2", None, None, (-14.0, 10.0), 0)?
                .part(K::Resistor, "R1", Some("330"), None, (13.0, -13.0), 270)?
                .part(K::Led, "LED1", None, None, (20.0, -10.0), 0)?
                .part(K::Ground, "GND3", None, None, (20.0, -6.0), 0)?
                .part(K::Resistor, "R2", Some("330"), None, (13.0, -3.0), 270)?
                .part(K::Led, "LED2", None, None, (28.0, 0.0), 0)?
                .part(K::Ground, "GND4", None, None, (28.0, 4.0), 0)?
                .part(K::Resistor, "R3", Some("330"), None, (13.0, 1.0), 270)?
                .part(K::Led, "LED3", None, None, (20.0, 4.0), 0)?
                .part(K::Ground, "GND5", None, None, (20.0, 8.0), 0)?
                .part(K::PushButton, "S1", None, None, (13.0, 12.0), 0)?
                .part(K::Ground, "GND6", None, None, (13.0, 16.0), 0)?
                .wire("U1.5V", "PWR1.1", None)?
                .wire("U1.GND", "GND1.1", None)?
                .wire("U1.A0", "V1.1", Some("sensor"))?
                .wire("V1.2", "GND2.1", None)?
                .wire("U1.D13", "R1.1", Some("blink"))?
                .wire("R1.2", "LED1.1", None)?
                .wire("LED1.2", "GND3.1", None)?
                .wire("U1.D8", "R2.1", Some("lit"))?
                .wire("R2.2", "LED2.1", None)?
                .wire("LED2.2", "GND4.1", None)?
                .wire("U1.D6", "R3.1", Some("pwm"))?
                .wire("R3.2", "LED3.1", None)?
                .wire("LED3.2", "GND5.1", None)?
                .wire("U1.D2", "S1.1", Some("button"))?
                .wire("S1.2", "GND6.1", None)?;
            let program = cc_doc::Program::Asm {
                text: crate::UNO_PANEL_ASM.to_owned(),
            };
            b.doc.schematic.set_program("U1", Some(program))?;
        }
        "blue_pill_panel" => {
            // The same panel for the STM32: the program blinks the board's
            // own LED, lights LED1 (PB15) while S1 pulls PB12 to ground,
            // and dims LED2 (PB6, PWM) with the voltage on PA0, which V1
            // sweeps over 0.1 .. 3.2 V every 4 s.
            let sensor = SourceWave::Sine {
                offset: 1.65,
                amplitude: 1.55,
                freq: 0.25,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(K::BluePill, "U1", None, None, (0.0, 0.0), 0)?
                .part(K::PowerPort, "PWR1", Some("+3V3"), None, (2.0, -23.0), 0)?
                .part(K::Ground, "GND1", None, None, (0.0, 23.0), 0)?
                .part(K::VoltageSource, "V1", None, Some(sensor), (-14.0, -5.0), 0)?
                .part(K::Ground, "GND2", None, None, (-14.0, -1.0), 0)?
                .part(K::Resistor, "R2", Some("330"), None, (13.0, -10.0), 270)?
                .part(K::Led, "LED2", None, None, (20.0, -7.0), 0)?
                .part(K::Ground, "GND3", None, None, (20.0, -3.0), 0)?
                .part(K::Resistor, "R1", Some("330"), None, (13.0, 10.0), 270)?
                .part(K::Led, "LED1", None, None, (20.0, 13.0), 0)?
                .part(K::Ground, "GND4", None, None, (20.0, 17.0), 0)?
                .part(K::PushButton, "S1", None, None, (13.0, 19.0), 0)?
                .part(K::Ground, "GND5", None, None, (13.0, 23.0), 0)?
                .wire("U1.3V3", "PWR1.1", None)?
                .wire("U1.GND", "GND1.1", None)?
                .wire("U1.PA0", "V1.1", Some("sensor"))?
                .wire("V1.2", "GND2.1", None)?
                .wire("U1.PB6", "R2.1", Some("pwm"))?
                .wire("R2.2", "LED2.1", None)?
                .wire("LED2.2", "GND3.1", None)?
                .wire("U1.PB15", "R1.1", Some("lit"))?
                .wire("R1.2", "LED1.1", None)?
                .wire("LED1.2", "GND4.1", None)?
                .wire("U1.PB12", "S1.1", Some("button"))?
                .wire("S1.2", "GND5.1", None)?;
            let program = cc_doc::Program::Asm {
                text: crate::STM32_PANEL_ASM.to_owned(),
            };
            b.doc.schematic.set_program("U1", Some(program))?;
        }
        "uno_bus_dac" => {
            // An R-2R ladder as an 8-bit converter: line k of the bus adds
            // 5 V · 2^k / 256 at OUT, whose source resistance is R = 10k.
            // The ladder has a sheet of its own with one port for its bus.
            let ports = cc_doc::Sheet::with_ports(&["B[0..7]"], &["OUT"])?;
            let name = b.doc.schematic.add_sheet("ladder", ports)?;
            let mut s = Builder {
                doc: Document::new(""),
            };
            s.doc.schematic = b.doc.schematic.open_sheet(&name)?;
            s.doc.schematic.move_component("PORT1", (6.0, 5.0))?;
            s.doc.schematic.move_component("PORT2", (62.0, 15.0))?;
            s.bus("BUS1", "B[0..7]", &[(10.0, 5.0), (58.0, 5.0)])?
                .wire("PORT1.1", "BUS1.1", None)?
                .part(K::Resistor, "R19", Some("20k"), None, (12.0, 20.0), 0)?
                .part(K::Ground, "GND1", None, None, (12.0, 25.0), 0)?
                .wire("R19.2", "GND1.1", None)?;
            for k in 0..8u8 {
                // R1 … R8 = 2R from the lines, R11 … R17 = R between them.
                let x = 12.0 + 6.0 * f32::from(k);
                let leg = format!("R{}", k + 1);
                s.part(K::Resistor, &leg, Some("20k"), None, (x, 12.0), 0)?
                    .tap("BUS1", &format!("{leg}.1"), &format!("B{k}"))?;
                if k > 0 {
                    let rung = format!("R{}", k + 10);
                    s.part(K::Resistor, &rung, Some("10k"), None, (x - 3.0, 15.0), 270)?
                        .wire(&format!("R{k}.2"), &format!("{rung}.1"), None)?
                        .wire(&format!("{rung}.2"), &format!("{leg}.2"), None)?;
                }
            }
            s.wire("R19.1", "R1.2", None)?
                .wire("R8.2", "PORT2.1", None)?;
            b.doc.schematic.close_sheet(&name, s.doc.schematic)?;
            b.part(K::ArduinoUno, "U1", None, None, (0.0, 0.0), 0)?
                .part(K::Ground, "GND1", None, None, (-12.0, -8.0), 0)?
                .part(K::Sheet, "SH1", Some("ladder"), None, (28.0, -5.0), 0)?
                .part(K::Capacitor, "C1", Some("47p"), None, (38.0, 0.0), 0)?
                .part(K::Ground, "GND2", None, None, (38.0, 5.0), 0)?
                .bus("BUS1", "D[0..7]", &[(16.0, 16.0), (16.0, -5.0)])?
                .wire("BUS1.2", "SH1.B[0..7]", None)?
                .wire("U1.GND", "GND1.1", None)?
                .wire("SH1.OUT", "C1.1", Some("out"))?
                .wire("C1.2", "GND2.1", None)?;
            for k in 0..8 {
                b.tap("BUS1", &format!("U1.D{k}"), &format!("D{k}"))?;
            }
            let program = cc_doc::Program::Asm {
                text: crate::UNO_RAMP_ASM.to_owned(),
            };
            b.doc.schematic.set_program("U1", Some(program))?;
        }
        "relay_lamp" => {
            // V1 drives K1's 5 V coil for 100 ms from t = 10 ms. The coil
            // current rises with L/R = 2 ms and the contact picks up at
            // 75 % of it (2.8 ms later), moving the +12V rail, through the
            // 1 A fuse F1, from LA2 (normally closed) to LA1 (normally
            // open). A cold filament draws about ten times its rated
            // current; the fuse rides through that inrush.
            let pulse = SourceWave::Pulse {
                v1: 0.0,
                v2: 5.0,
                delay: 0.01,
                rise: 1e-4,
                fall: 1e-4,
                width: 0.1,
                period: 1.0,
            };
            let dc = |v: f64| Some(SourceWave::Dc { value: v });
            b.part(K::VoltageSource, "V2", None, dc(12.0), (-6.0, 0.0), 0)?
                .part(K::PowerPort, "PWR1", Some("+12V"), None, (-6.0, -5.0), 0)?
                .part(K::Ground, "GND1", None, None, (-6.0, 5.0), 0)?
                .part(K::PowerPort, "PWR2", Some("+12V"), None, (8.0, -12.0), 0)?
                .part(K::Fuse, "F1", Some("1A"), None, (8.0, -7.0), 0)?
                .part(K::Relay, "K1", Some("5V"), None, (10.0, 0.0), 180)?
                .part(K::Lamp, "LA1", Some("12V 5W"), None, (1.0, 9.0), 0)?
                .part(K::Lamp, "LA2", Some("12V 1W"), None, (9.0, 9.0), 0)?
                .part(K::Ground, "GND2", None, None, (1.0, 14.0), 0)?
                .part(K::Ground, "GND3", None, None, (9.0, 14.0), 0)?
                .part(K::Ground, "GND4", None, None, (13.0, 8.0), 0)?
                .part(K::VoltageSource, "V1", None, Some(pulse), (20.0, 0.0), 0)?
                .part(K::Ground, "GND5", None, None, (20.0, 5.0), 0)?
                .wire("V2.1", "PWR1.1", None)?
                .wire("V2.2", "GND1.1", None)?
                .wire("PWR2.1", "F1.1", None)?
                .wire("F1.2", "K1.COM", Some("com"))?
                .wire("K1.NO", "LA1.1", Some("no"))?
                .wire("K1.NC", "LA2.1", Some("nc"))?
                .wire("LA1.2", "GND2.1", None)?
                .wire("LA2.2", "GND3.1", None)?
                .wire("K1.A1", "GND4.1", None)?
                .wire("V1.1", "K1.A2", Some("coil"))?
                .wire("V1.2", "GND5.1", None)?;
        }
        "split_supply" => {
            // Two 12 V sources in series make the +12V and -12V rails
            // around ground. The divider R1/R2 hangs between the rails
            // (its own power ports, no wire back to the sources) and the
            // label OUT carries its middle to the load RL: Thevenin 4 V
            // behind 6.67 kOhm, so v(out) = 2.4 V.
            let dc = |v: f64| Some(SourceWave::Dc { value: v });
            b.part(K::VoltageSource, "V1", None, dc(12.0), (0.0, -6.0), 0)?
                .part(K::VoltageSource, "V2", None, dc(12.0), (0.0, 6.0), 0)?
                .part(K::PowerPort, "PWR1", Some("+12V"), None, (0.0, -11.0), 0)?
                .part(K::PowerPort, "PWR2", Some("-12V"), None, (0.0, 11.0), 0)?
                .part(K::Ground, "GND1", None, None, (4.0, 1.0), 0)?
                .part(K::PowerPort, "PWR3", Some("+12V"), None, (12.0, -9.0), 0)?
                .part(K::Resistor, "R1", Some("10k"), None, (12.0, -4.0), 0)?
                .part(K::Resistor, "R2", Some("20k"), None, (12.0, 4.0), 0)?
                .part(K::PowerPort, "PWR4", Some("-12V"), None, (12.0, 9.0), 0)?
                .part(K::NetLabel, "LBL1", Some("OUT"), None, (21.0, -1.0), 0)?
                .part(K::NetLabel, "LBL2", Some("OUT"), None, (33.0, -1.0), 180)?
                .part(K::Resistor, "RL", Some("10k"), None, (36.0, 2.0), 0)?
                .part(K::Ground, "GND2", None, None, (36.0, 7.0), 0)?
                .wire("V1.1", "PWR1.1", None)?
                .wire("V1.2", "GND1.1", None)?
                .wire("V2.1", "GND1.1", None)?
                .wire("V2.2", "PWR2.1", None)?
                .wire("PWR3.1", "R1.1", None)?
                .wire("R1.2", "R2.1", None)?
                .wire("R1.2", "LBL1.1", None)?
                .wire("R2.2", "PWR4.1", None)?
                .wire("LBL2.1", "RL.1", None)?
                .wire("RL.2", "GND2.1", None)?;
        }
        "soft_limiter" => {
            // R1/C1 low-pass the 1 kHz sine (0.847 V, -32.1°); the
            // behavioural source B1 limits it softly to ±2 V.
            let sine = SourceWave::Sine {
                offset: 0.0,
                amplitude: 1.0,
                freq: 1e3,
                delay: 0.0,
                damping: 0.0,
            };
            b.part(K::VoltageSource, "V1", None, Some(sine), (4.0, 4.0), 0)?
                .part(K::Resistor, "R1", Some("1k"), None, (10.0, 1.0), 270)?
                .part(K::Capacitor, "C1", Some("100n"), None, (16.0, 4.0), 0)?
                .part(
                    K::BehaviouralVoltage,
                    "B1",
                    Some("2*tanh(3*v(f))"),
                    None,
                    (24.0, 4.0),
                    0,
                )?
                .part(K::Resistor, "RL", Some("10k"), None, (36.0, 4.0), 0)?
                .part(K::Ground, "GND1", None, None, (4.0, 9.0), 0)?
                .part(K::Ground, "GND2", None, None, (16.0, 9.0), 0)?
                .part(K::Ground, "GND3", None, None, (24.0, 9.0), 0)?
                .part(K::Ground, "GND4", None, None, (36.0, 9.0), 0)?
                .wire("V1.1", "R1.1", Some("in"))?
                .wire("R1.2", "C1.1", Some("f"))?
                .wire("B1.1", "RL.1", Some("out"))?
                .wire("V1.2", "GND1.1", None)?
                .wire("C1.2", "GND2.1", None)?
                .wire("B1.2", "GND3.1", None)?
                .wire("RL.2", "GND4.1", None)?;
        }
        other => {
            return Err(EngineError::InvalidParams(format!(
                "unknown example {other:?}"
            )));
        }
    }
    if name == "filter_spec" {
        b.doc.measure_script = FILTER_SPEC.to_owned();
    }
    Ok(b.doc)
}
