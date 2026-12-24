use super::{str_param, to_json};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::{ComponentKind, PinRef, Schematic, SourceWave};
use serde_json::{Value, json};

pub fn source_schema() -> Value {
    json!({
        "type": "object",
        "description": "Source waveform. type=dc {value}; pulse {v1,v2,delay,rise,fall,width,period}; sine {offset,amplitude,freq,delay,damping}",
        "required": ["type"],
        "properties": {
            "type": { "type": "string", "enum": ["dc", "pulse", "sine"] },
            "value": { "type": "number" },
            "v1": { "type": "number" }, "v2": { "type": "number" },
            "delay": { "type": "number", "minimum": 0 }, "rise": { "type": "number", "minimum": 0 },
            "fall": { "type": "number", "minimum": 0 }, "width": { "type": "number", "minimum": 0 },
            "period": { "type": "number", "minimum": 0 },
            "offset": { "type": "number" }, "amplitude": { "type": "number" },
            "freq": { "type": "number", "minimum": 0 }, "damping": { "type": "number" }
        },
        "additionalProperties": false
    })
}

/// Every numeric component parameter with its JSON-schema bounds:
/// (name, minimum, maximum, minimum is exclusive).
pub const PARAM_BOUNDS: [(&str, Option<f64>, Option<f64>, bool); 128] = [
    ("is", Some(0.0), None, true),
    ("n", Some(0.1), Some(100.0), false),
    ("xti", Some(-50.0), Some(50.0), false),
    ("eg", Some(0.1), Some(10.0), false),
    ("rs", Some(0.0), Some(1e9), false),
    ("cjo", Some(0.0), Some(1.0), false),
    ("vj", Some(0.01), Some(10.0), false),
    ("m", Some(0.01), Some(1e6), false),
    ("fc", Some(0.0), Some(0.95), false),
    ("tt", Some(0.0), Some(1.0), false),
    ("bv", Some(0.5), Some(1e5), false),
    ("ibv", Some(1e-18), Some(100.0), false),
    ("bf", Some(1e-3), Some(1e6), false),
    ("nf", Some(0.1), Some(1e4), false),
    ("vaf", Some(0.0), Some(1e6), false),
    ("ikf", Some(0.0), Some(1e6), false),
    ("ise", Some(0.0), Some(1.0), false),
    ("ne", Some(0.1), Some(10.0), false),
    ("br", Some(1e-6), Some(1e6), false),
    ("nr", Some(0.1), Some(10.0), false),
    ("var", Some(0.0), Some(1e6), false),
    ("ikr", Some(0.0), Some(1e6), false),
    ("isc", Some(0.0), Some(1.0), false),
    ("nc", Some(0.1), Some(10.0), false),
    ("rb", Some(0.0), Some(1e9), false),
    ("rc", Some(0.0), Some(1e9), false),
    ("re", Some(0.0), Some(1e9), false),
    ("cje", Some(0.0), Some(1.0), false),
    ("vje", Some(0.01), Some(10.0), false),
    ("mje", Some(0.01), Some(0.99), false),
    ("cjc", Some(0.0), Some(1.0), false),
    ("vjc", Some(0.01), Some(10.0), false),
    ("mjc", Some(0.01), Some(0.99), false),
    ("tf", Some(0.0), Some(1.0), false),
    ("tr", Some(0.0), Some(1.0), false),
    ("xtb", Some(-50.0), Some(50.0), false),
    ("level", Some(1.0), Some(3.0), false),
    ("vto", Some(-1e3), Some(1e3), false),
    ("kp", Some(0.0), Some(1e3), false),
    ("lambda", Some(0.0), Some(10.0), false),
    ("gamma", Some(0.0), Some(100.0), false),
    ("phi", Some(0.01), Some(10.0), false),
    ("tox", Some(0.0), Some(1e-3), false),
    ("cgso", Some(0.0), Some(1.0), false),
    ("cgdo", Some(0.0), Some(1.0), false),
    ("cgbo", Some(0.0), Some(1.0), false),
    ("rd", Some(0.0), Some(1e9), false),
    ("cbd", Some(0.0), Some(1.0), false),
    ("cbs", Some(0.0), Some(1.0), false),
    ("pb", Some(0.01), Some(10.0), false),
    ("cj", Some(0.0), Some(1.0), false),
    ("mj", Some(0.01), Some(0.99), false),
    ("u0", Some(1e-3), Some(1e6), false),
    ("ld", Some(0.0), Some(1.0), false),
    ("rsh", Some(0.0), Some(1e9), false),
    ("theta", Some(0.0), Some(100.0), false),
    ("eta", Some(0.0), Some(100.0), false),
    ("kappa", Some(0.0), Some(100.0), false),
    ("vmax", Some(0.0), Some(1e9), false),
    ("delta", Some(0.0), Some(100.0), false),
    ("nfs", Some(0.0), Some(1e15), false),
    ("xj", Some(0.0), Some(1e-3), false),
    ("nsub", Some(0.0), Some(1e22), false),
    ("w", Some(1e-9), Some(1.0), false),
    ("l", Some(1e-9), Some(1.0), false),
    ("ad", Some(0.0), Some(1.0), false),
    ("as", Some(0.0), Some(1.0), false),
    ("nrd", Some(0.0), Some(1e6), false),
    ("nrs", Some(0.0), Some(1e6), false),
    ("pd", Some(0.0), Some(1e3), false),
    ("ps", Some(0.0), Some(1e3), false),
    ("geomod", Some(0.0), Some(10.0), false),
    ("min", Some(0.0), Some(1.0), false),
    ("sa", Some(0.0), Some(1.0), false),
    ("sb", Some(0.0), Some(1.0), false),
    ("sd", Some(0.0), Some(1.0), false),
    ("sc", Some(0.0), Some(1.0), false),
    ("sca", Some(0.0), Some(1e6), false),
    ("scb", Some(0.0), Some(1e6), false),
    ("scc", Some(0.0), Some(1e6), false),
    ("delvto", Some(-10.0), Some(10.0), false),
    ("mulu0", Some(1e-3), Some(1e3), false),
    ("tc1", Some(-1.0), Some(1.0), false),
    ("tc2", Some(-1.0), Some(1.0), false),
    ("gain", None, None, false),
    ("ac_mag", None, None, false),
    ("ac_phase", None, None, false),
    ("ic", None, None, false),
    ("closed", Some(0.0), Some(1.0), false),
    ("pressed", Some(0.0), Some(1.0), false),
    ("position", Some(1.0), Some(2.0), false),
    ("ron", Some(0.0), None, true),
    ("roff", Some(0.0), None, true),
    ("vt", None, None, false),
    ("vh", Some(0.0), None, false),
    ("on", Some(0.0), Some(1.0), false),
    ("rcoil", Some(0.0), None, true),
    ("lcoil", Some(0.0), None, true),
    ("von", Some(0.0), None, true),
    ("voff", Some(0.0), None, false),
    ("r", Some(0.0), None, true),
    ("imin", Some(0.0), None, true),
    ("i2t", Some(0.0), None, true),
    ("blown", Some(0.0), Some(1.0), false),
    ("ratio", Some(1.0), None, false),
    ("tau", Some(0.0), None, true),
    ("ra", Some(0.0), None, true),
    ("la", Some(0.0), None, true),
    ("kt", Some(0.0), None, true),
    ("j", Some(0.0), None, true),
    ("b", Some(0.0), None, false),
    ("tl", None, None, false),
    ("kf", Some(0.0), Some(1.0), false),
    ("af", Some(0.1), Some(10.0), false),
    ("tol", Some(0.0), Some(99.0), false),
    ("gbw", Some(0.0), Some(1e12), true),
    ("sr", Some(0.0), Some(1e12), true),
    ("vos", Some(-1.0), Some(1.0), false),
    ("ib", Some(-1.0), Some(1.0), false),
    ("rin", Some(1.0), Some(1e15), false),
    ("rout", Some(1e-3), Some(1e6), false),
    ("voh", Some(0.0), Some(100.0), false),
    ("vol", Some(0.0), Some(100.0), false),
    ("isc", Some(1e-9), Some(1e3), false),
    ("iq", Some(0.0), Some(10.0), false),
    ("en", Some(0.0), Some(1e-3), false),
    ("enc", Some(0.0), Some(1e9), false),
    ("in", Some(0.0), Some(1e-3), false),
];

pub fn params_schema() -> Value {
    let mut props = serde_json::Map::new();
    for (name, lo, hi, exclusive) in PARAM_BOUNDS {
        let mut p = serde_json::Map::new();
        p.insert("type".into(), json!("number"));
        if let Some(lo) = lo {
            let key = if exclusive {
                "exclusiveMinimum"
            } else {
                "minimum"
            };
            p.insert(key.into(), json!(lo));
        }
        if let Some(hi) = hi {
            p.insert("maximum".into(), json!(hi));
        }
        props.insert(name.into(), Value::Object(p));
    }
    json!({
        "type": "object",
        "description": "Numeric parameters: diode/LED {is (A), n, xti (default 3), eg (eV, default 1.11), rs (Ω series resistance), cjo (F zero-bias junction capacitance), vj (V, default 1), m (grading, default 0.5), fc (default 0.5), tt (s transit time), bv (V reverse breakdown, absent = none), ibv (A at -bv, default 1 mA)}; npn/pnp transistor (Gummel-Poon, SPICE names and defaults of the part): {is, bf, nf, vaf (V), ikf (A), ise, ne, br, nr, var (V), ikr (A), isc, nc, rb, rc, re (Ω), cje, vje, mje, cjc, vjc, mjc, fc, tf, tr (s), xtb, eg, xti}, where vaf/var/ikf/ikr = 0 means infinite; nmos/pmos (bulk tied to source; nmos4/pmos4 bring it out on pin B): {level (1 or 3, default 1), vto (V), kp (A/V², 0 = u0·Cox), lambda (level 1 only), gamma, phi, tox (m, 0 = no gate-oxide capacitance at level 1, 100 nm at level 3), cgso, cgdo, cgbo (F/m), rd, rs (Ω), rsh (Ω/square, times nrd/nrs where rd/rs are 0), cbd, cbs (F), is, pb, cj (F/m²), mj, fc, u0 (cm²/V·s), ld (m); level 3 only: theta (1/V), eta, kappa (default 0.2), vmax (m/s, 0 = none), delta, nfs (cm⁻²), xj (m), nsub (cm⁻³); geometry: w, l (m), ad, as (m²), nrd, nrs (squares, default 1); with a value that names a stored model (schematic.define_mosfet_model, e.g. a foundry BSIM3v3 card) only w, l, ad, as, pd, ps (m, junction perimeters), nrd, nrs and m (transistors in parallel, default 1); with a BSIM4 model also nf (fingers, w is their total width), geomod (0-10, how fingers share diffusions), min, sa, sb, sd (m, distance of the gate to the isolation edges and between fingers), sc or sca, scb, scc (distance to the well edge), delvto (V) and mulu0 (mobility factor), and what is left out of ad ... nrs follows from the layout}; resistor {tc1 (1/°C), tc2 (1/°C²)}: R(T) = R·(1 + tc1·(T−27) + tc2·(T−27)²); op-amp {gain (V/V), default 1e5}; opamp_real (pins 1 +in, 2 -in, 3 out, V+, V-; its value may name a type whose typical datasheet figures become the defaults: LM741, LM358, TL072, NE5532, MCP6002; without one a general-purpose 1 MHz op-amp) {gain (V/V), gbw (Hz), sr (V/s: 0.5 V/µs = 5e5), vos (V input offset, default 0), ib (A into each input), rin, rout (Ω), voh, vol (V the output stays away from V+ / V-), isc (A output current limit), iq (A supply current), en (V/√Hz input noise) with 1/f corner enc (Hz), in (A/√Hz)}; resistor, capacitor and inductor {tol (% tolerance, used by sim.monte_carlo)}; diodes and transistors also take kf, af (flicker noise, SPICE KF/AF, for sim.run_noise); sources {ac_mag, ac_phase (deg)} for sim.run_ac; capacitor {ic (V)} / inductor {ic (A)}: initial condition, used by sim.run_tran with uic; switch {closed (0/1), ron, roff (Ω)}, push_button {pressed (0/1), ron, roff}, switch_spdt {position (1: COM-1, 2: COM-2), ron, roff}: hand-operated, default ron 0.01 Ω, roff 1 GΩ; vswitch (SPICE S, pins 1/2 switch, 3/4 control) {vt, vh (V; on above vt+vh, off below vt-vh), ron (default 1 Ω), roff (default 1 TΩ), on (0/1: state inside the band at the operating point)}; relay (value = nominal coil voltage, pins A1/A2 coil, COM/NO/NC) {rcoil (Ω, default V²/0.36 W), lcoil (H, default rcoil·2 ms), von (V pick-up, default 75 % of the value), voff (V drop-out, default 10 %), ron (default 0.05 Ω), roff (default 1 GΩ)}; fuse (value = rated current In) {r (Ω cold resistance, default 0.1/In), imin (A minimum fusing current, default 2·In), i2t (A²s melting integral, default In²·1 s), blown (0/1)}: dE/dt = i² − E·imin²/i2t, opens for good when E reaches i2t; lamp (value = rating, e.g. 12V 5W) {ratio (hot/cold resistance, default 10), tau (s thermal time constant, default 0.05)}; dc_motor {ra (Ω, default 2), la (H, default 1 mH), kt (N·m/A, default 0.005), j (kg·m², default 1e-6), b (N·m·s/rad viscous friction, default 4e-7), tl (N·m load torque, default 0)}, its speed is node <ref>.rpm (1 V = 1 rpm); subcircuit block: the parameters of its definition (`.subckt ... PARAMS: name=default`, see schematic.list_subcircuits), absent = the default",
        "properties": props,
        "additionalProperties": { "type": "number" },
        "maxProperties": 256
    })
}

/// `params` of `schematic.set_value`: every parameter, `null` removes it.
fn set_params_schema() -> Value {
    let props: serde_json::Map<String, Value> = PARAM_BOUNDS
        .iter()
        .map(|(name, ..)| ((*name).to_owned(), json!({ "type": ["number", "null"] })))
        .collect();
    json!({
        "type": "object",
        "properties": props,
        "additionalProperties": { "type": ["number", "null"] },
        "maxProperties": 256
    })
}

fn apply_params(sch: &mut Schematic, r: &str, p: &Value) -> Result<()> {
    if let Some(map) = p.get("params").and_then(Value::as_object) {
        for (k, v) in map {
            sch.set_param(r, k, v.as_f64())?;
        }
    }
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    let kinds: Vec<&str> = ComponentKind::ALL.iter().map(|k| k.as_str()).collect();
    vec![
        CommandSpec {
            id: "schematic.add_component",
            category: "schematic",
            summary: "Place a component (passive, source, diode/LED/zener, NPN/PNP transistor, NMOS/PMOS MOSFET, op-amp, controlled source, ground, a subcircuit block whose value names a definition from schematic.define_subcircuit, or a sheet block whose value names a sheet from schematic.add_sheet) on the schematic, optionally at a position and rotation.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["kind"],
                "properties": {
                    "kind": { "type": "string", "enum": kinds },
                    "ref": { "type": "string", "maxLength": 32, "description": "Reference designator; auto-assigned if omitted." },
                    "value": { "type": "string", "maxLength": cc_doc::schematic::MAX_EXPRESSION_LEN, "description": "Engineering value, e.g. \"4.7k\", \"100n\"; sources accept a DC value; a subcircuit block takes its definition's name; a sheet block takes its sheet's name, and a sheet_port (on a sheet; rotation 180 puts the pin on the right side of the sheet's blocks) its pin name, or a bus name such as D[0..7] for all lines of a bus on one pin; a bus takes the nets it carries (D[0..7], SCK,MOSI,MISO or A[0..3],WR; draw one with schematic.add_bus) and a bus_entry the line it joins (D3); a behavioural source takes an expression such as \"2*v(in)\"; a power_port or net_label takes its net name (letters, digits, _, + and -, at most 32 characters; GND or 0 is ground); an opamp_real takes a type name (LM741, LM358, TL072, NE5532, MCP6002; any other name keeps the LM741's figures where no parameter is given); a MOSFET takes the name of a stored model (schematic.define_mosfet_model) or none (at most 64 characters for other parts)." },
                    "source": source_schema(),
                    "params": params_schema(),
                    "x": { "type": "number", "minimum": -10000, "maximum": 10000, "description": "Grid position; automatic if omitted." },
                    "y": { "type": "number", "minimum": -10000, "maximum": 10000 },
                    "rotation": { "type": "integer", "enum": [0, 90, 180, 270], "description": "Clockwise degrees (default 0)." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": { "ref": { "type": "string" }, "pins": { "type": "array", "items": { "type": "string" } } }
            }),
            handler: add_component,
        },
        CommandSpec {
            id: "schematic.set_value",
            category: "schematic",
            summary: "Change a component's value, source waveform and/or numeric parameters (null removes a parameter; an empty value takes a MOSFET back to its own parameters). A path (\"SH1.R1\") changes the part behind block SH1 in that place alone, while every other block of the sheet keeps the sheet's values; with `sheet` the change is for all places.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": cc_doc::schematic::MAX_PATH_LEN, "description": "Part (\"R1\"), or its path through the sheet blocks (\"SH1.R1\") for this place alone." },
                    "value": { "type": "string", "maxLength": cc_doc::schematic::MAX_EXPRESSION_LEN },
                    "source": source_schema(),
                    "params": set_params_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" }, "component": { "type": "object" } } }),
            handler: set_value,
        },
        CommandSpec {
            id: "schematic.connect",
            category: "schematic",
            summary: "Connect two component pins (\"R1.2\" to \"C1.1\"), optionally labelling the resulting net and routing the wire through bend points. Two bus pins (an end of a bus, a sheet block's pin D[0..7]) with as many lines join all their lines.",
            mutates: true,
            input_schema: json!({
                "type": "object",
                "required": ["a", "b"],
                "properties": {
                    "a": { "type": "string", "maxLength": 200, "description": "Pin reference COMPONENT.PIN" },
                    "b": { "type": "string", "maxLength": 200 },
                    "net": { "type": "string", "maxLength": 32, "description": "Optional net label" },
                    "corners": corners_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "net": { "type": "string" } } }),
            handler: connect,
        },
        CommandSpec {
            id: "schematic.remove_component",
            category: "schematic",
            summary: "Remove a component and every connection to it.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["ref"],
                "properties": { "ref": { "type": "string", "maxLength": 32 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "string" } } }),
            handler: remove_component,
        },
        CommandSpec {
            id: "schematic.move_component",
            category: "schematic",
            summary: "Move a component to a grid position (x, y).",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["ref", "x", "y"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 32 },
                    "x": { "type": "number", "minimum": -10000, "maximum": 10000 },
                    "y": { "type": "number", "minimum": -10000, "maximum": 10000 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" } } }),
            handler: move_component,
        },
        CommandSpec {
            id: "schematic.rotate_component",
            category: "schematic",
            summary: "Rotate a component clockwise to 0/90/180/270 degrees; without rotation, turn it a further 90 degrees.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["ref"],
                "properties": {
                    "ref": { "type": "string", "maxLength": 32 },
                    "rotation": { "type": "integer", "enum": [0, 90, 180, 270] }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "ref": { "type": "string" }, "rotation": { "type": "integer" } } }),
            handler: rotate_component,
        },
        CommandSpec {
            id: "schematic.disconnect",
            category: "schematic",
            summary: "Remove the wire(s) between two pins (\"R1.2\" and \"C1.1\").",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["a", "b"],
                "properties": {
                    "a": { "type": "string", "maxLength": 200 },
                    "b": { "type": "string", "maxLength": 200 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "integer" } } }),
            handler: disconnect,
        },
        CommandSpec {
            id: "schematic.label_wire",
            category: "schematic",
            summary: "Name the net of the wire between two pins (\"R1.2\" and \"C1.1\"), e.g. so a behavioural source can read v(name); null gives it back an automatic name.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["a", "b", "net"],
                "properties": {
                    "a": { "type": "string", "maxLength": 200 },
                    "b": { "type": "string", "maxLength": 200 },
                    "net": { "type": ["string", "null"], "maxLength": 32 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "net": { "type": "string" } } }),
            handler: label_wire,
        },
        CommandSpec {
            id: "schematic.set_wire_corners",
            category: "schematic",
            summary: "Set the bend points of the wire between two pins (\"R1.2\" and \"C1.1\"), listed from a to b; an empty list gives it back the automatic route.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["a", "b", "corners"],
                "properties": {
                    "a": { "type": "string", "maxLength": 200 },
                    "b": { "type": "string", "maxLength": 200 },
                    "corners": corners_schema()
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "wires": { "type": "integer" } } }),
            handler: set_wire_corners,
        },
        CommandSpec {
            id: "schematic.move_components",
            category: "schematic",
            summary: "Move several components by the same grid offset (dx, dy); wires between two of them keep their shape.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["refs", "dx", "dy"],
                "properties": {
                    "refs": refs_schema(),
                    "dx": { "type": "number", "minimum": -20000, "maximum": 20000 },
                    "dy": { "type": "number", "minimum": -20000, "maximum": 20000 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "moved": { "type": "integer" } } }),
            handler: move_components,
        },
        CommandSpec {
            id: "schematic.rotate_components",
            category: "schematic",
            summary: "Turn several components together a quarter turn clockwise about the grid point nearest their middle.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["refs"],
                "properties": { "refs": refs_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "rotated": { "type": "integer" } } }),
            handler: rotate_components,
        },
        CommandSpec {
            id: "schematic.remove_components",
            category: "schematic",
            summary: "Remove several components and every wire to them.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["refs"],
                "properties": { "refs": refs_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "array", "items": { "type": "string" } } } }),
            handler: remove_components,
        },
        CommandSpec {
            id: "schematic.copy",
            category: "schematic",
            summary: "Copy components with the wires between them (and the subcircuit definitions their blocks use) into a clip for schematic.paste; the document is not changed.",
            mutates: false,
            input_schema: json!({
                "type": "object", "required": ["refs"],
                "properties": { "refs": refs_schema() },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "clip": { "type": "object" } } }),
            handler: copy,
        },
        CommandSpec {
            id: "schematic.paste",
            category: "schematic",
            summary: "Paste a clip from schematic.copy, shifted by (dx, dy) grid units (default 4, 4). Taken references get the next free designator; net labels already in use are dropped.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["clip"],
                "properties": {
                    "clip": { "type": "object", "description": "The clip returned by schematic.copy." },
                    "dx": { "type": "number", "minimum": -20000, "maximum": 20000 },
                    "dy": { "type": "number", "minimum": -20000, "maximum": 20000 }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "refs": { "type": "array", "items": { "type": "string" } },
                    "renamed": { "type": "object" }
                }
            }),
            handler: paste,
        },
        CommandSpec {
            id: "schematic.define_subcircuit",
            category: "schematic",
            summary: "Store a SPICE .subckt definition (with the .subckt/.model cards it needs, e.g. a vendor macro model) in the document, so subcircuit blocks can use it; pins = its ports.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["text"],
                "properties": {
                    "text": { "type": "string", "maxLength": cc_doc::schematic::MAX_SUBCIRCUIT_TEXT, "description": "SPICE model text: .subckt ... .ends definitions and .model cards only." },
                    "name": { "type": "string", "maxLength": 64, "description": "Which .subckt to offer when the text defines several top-level ones." }
                },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "pins": { "type": "array", "items": { "type": "string" } },
                    "replaced": { "type": "boolean" }
                }
            }),
            handler: define_subcircuit,
        },
        CommandSpec {
            id: "schematic.remove_subcircuit",
            category: "schematic",
            summary: "Delete a stored subcircuit definition that no block uses.",
            mutates: true,
            input_schema: json!({
                "type": "object", "required": ["name"],
                "properties": { "name": { "type": "string", "maxLength": 64 } },
                "additionalProperties": false
            }),
            output_schema: json!({ "type": "object", "properties": { "removed": { "type": "string" } } }),
            handler: remove_subcircuit,
        },
        CommandSpec {
            id: "schematic.list_subcircuits",
            category: "schematic",
            summary: "List the stored subcircuit definitions with their pins and the blocks that use them.",
            mutates: false,
            input_schema: json!({
                "type": "object",
                "properties": { "include_text": { "type": "boolean", "description": "Also return each model text." } },
                "additionalProperties": false
            }),
            output_schema: json!({
                "type": "object",
                "properties": { "subcircuits": { "type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "pins": { "type": "array", "items": { "type": "string" } },
                        "used_by": { "type": "array", "items": { "type": "string" } },
                        "text": { "type": "string" }
                    }
                } } }
            }),
            handler: list_subcircuits,
        },
    ]
}

fn add_component(s: &mut Session, p: &Value) -> Result<Value> {
    let kind_str = str_param(p, "kind")?;
    let kind = ComponentKind::parse(kind_str).ok_or_else(|| {
        EngineError::InvalidParams(format!("unknown component kind {kind_str:?}"))
    })?;
    let source: Option<SourceWave> = match p.get("source") {
        Some(v) => Some(
            serde_json::from_value(v.clone())
                .map_err(|e| EngineError::InvalidParams(format!("source: {e}")))?,
        ),
        None => None,
    };
    if source.is_some() && !kind.is_source() {
        return Err(EngineError::InvalidParams(format!(
            "{kind_str} does not take a source waveform"
        )));
    }
    if kind.is_source() && source.is_none() && p.get("value").is_none() {
        return Err(EngineError::InvalidParams(format!(
            "{kind_str} needs either value or source"
        )));
    }
    let value = p.get("value").and_then(Value::as_str).map(str::to_owned);
    if let Some(v) = &value {
        cc_doc::schematic::check_value_text(kind, Some(v))?;
        if kind.has_expression() {
            cc_spice_core::netlist::check_behavioural(v).map_err(|e| EngineError::Diagnosed {
                kind: crate::Diagnosis::BadValue,
                subject: v.chars().take(64).collect(),
                message: e,
            })?;
        } else if !matches!(kind, ComponentKind::Subcircuit | ComponentKind::Sheet)
            && !kind.is_net_symbol()
            && !kind.names_type()
            && !kind.is_mosfet()
        {
            crate::convert::check_value(v)?;
        }
    }
    let r =
        s.doc
            .schematic
            .add_component(kind, p.get("ref").and_then(Value::as_str), value, source)?;
    apply_params(&mut s.doc.schematic, &r, p)?;
    if let Some(pos) = position(p)? {
        s.doc.schematic.move_component(&r, pos)?;
    }
    if let Some(rot) = p.get("rotation").and_then(Value::as_u64) {
        let rot = u16::try_from(rot)
            .map_err(|_| EngineError::InvalidParams(format!("rotation {rot} out of range")))?;
        s.doc.schematic.rotate_component(&r, rot)?;
    }
    let pins: Vec<String> = s
        .doc
        .schematic
        .components
        .get(&r)
        .map(|c| s.doc.schematic.pins_of(c))
        .unwrap_or_default()
        .iter()
        .map(|pin| format!("{r}.{pin}"))
        .collect();
    Ok(json!({ "ref": r, "pins": pins }))
}

/// Optional `x`/`y` pair; both or neither.
fn position(p: &Value) -> Result<Option<(f32, f32)>> {
    match (
        p.get("x").and_then(Value::as_f64),
        p.get("y").and_then(Value::as_f64),
    ) {
        (Some(x), Some(y)) => Ok(Some((x as f32, y as f32))),
        (None, None) => Ok(None),
        _ => Err(EngineError::InvalidParams(
            "give both x and y, or neither".into(),
        )),
    }
}

fn move_component(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let pos =
        position(p)?.ok_or_else(|| EngineError::InvalidParams("x and y are required".into()))?;
    s.doc.schematic.move_component(r, pos)?;
    Ok(json!({ "ref": r, "x": pos.0, "y": pos.1 }))
}

fn rotate_component(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let current = s
        .doc
        .schematic
        .components
        .get(r)
        .map(|c| c.rotation)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
    let rotation = match p.get("rotation").and_then(Value::as_u64) {
        Some(v) => u16::try_from(v).map_err(|_| {
            EngineError::InvalidParams(format!("rotation {v} must be 0, 90, 180 or 270"))
        })?,
        None => (current + 90) % 360,
    };
    s.doc.schematic.rotate_component(r, rotation)?;
    Ok(json!({ "ref": r, "rotation": rotation }))
}

/// Bend points `[[x, y], ...]` of a wire.
fn corners_schema() -> Value {
    points_schema("Bend points [[x, y], ...] in grid units, in order from a to b.")
}

/// Points `[[x, y], ...]` on the sheet.
pub fn points_schema(description: &str) -> Value {
    json!({
        "type": "array",
        "maxItems": cc_doc::schematic::MAX_CORNERS,
        "description": description,
        "items": {
            "type": "array", "minItems": 2, "maxItems": 2,
            "items": { "type": "number", "minimum": -10000, "maximum": 10000 }
        }
    })
}

/// A list of component references.
fn refs_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": cc_doc::schematic::MAX_COMPONENTS,
        "items": { "type": "string", "maxLength": 32 }
    })
}

fn corners(p: &Value) -> Vec<(f32, f32)> {
    p.get("corners")
        .and_then(Value::as_array)
        .map(|pts| {
            pts.iter()
                .filter_map(|pt| {
                    let pt = pt.as_array()?;
                    Some((pt.first()?.as_f64()? as f32, pt.get(1)?.as_f64()? as f32))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn refs(p: &Value) -> Vec<String> {
    p.get("refs")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn offset(p: &Value, default: f64) -> (f32, f32) {
    let get = |k: &str| p.get(k).and_then(Value::as_f64).unwrap_or(default) as f32;
    (get("dx"), get("dy"))
}

fn set_wire_corners(s: &mut Session, p: &Value) -> Result<Value> {
    let (a, b) = (pin(p, "a")?, pin(p, "b")?);
    let wires = s.doc.schematic.set_wire_corners(&a, &b, corners(p))?;
    Ok(json!({ "wires": wires }))
}

fn move_components(s: &mut Session, p: &Value) -> Result<Value> {
    let refs = refs(p);
    s.doc.schematic.move_components(&refs, offset(p, 0.0))?;
    Ok(json!({ "moved": refs.len() }))
}

fn rotate_components(s: &mut Session, p: &Value) -> Result<Value> {
    let refs = refs(p);
    s.doc.schematic.rotate_components(&refs)?;
    Ok(json!({ "rotated": refs.len() }))
}

fn remove_components(s: &mut Session, p: &Value) -> Result<Value> {
    let removed: Vec<String> = s
        .doc
        .schematic
        .remove_components(&refs(p))?
        .into_iter()
        .map(|c| c.reference)
        .collect();
    Ok(json!({ "removed": removed }))
}

fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    let clip = s.doc.schematic.copy(&refs(p))?;
    Ok(json!({ "clip": to_json(&clip)? }))
}

fn paste(s: &mut Session, p: &Value) -> Result<Value> {
    let clip: cc_doc::Fragment = p
        .get("clip")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| EngineError::InvalidParams(format!("clip: {e}")))?
        .ok_or_else(|| EngineError::InvalidParams("clip is required".into()))?;
    let renamed = s.doc.schematic.paste(&clip, offset(p, 4.0))?;
    let refs: Vec<&String> = renamed.values().collect();
    Ok(json!({ "refs": refs, "renamed": renamed }))
}

fn disconnect(s: &mut Session, p: &Value) -> Result<Value> {
    let (a, b) = (pin(p, "a")?, pin(p, "b")?);
    let removed = s.doc.schematic.disconnect(&a, &b)?;
    Ok(json!({ "removed": removed }))
}

fn label_wire(s: &mut Session, p: &Value) -> Result<Value> {
    let (a, b) = (pin(p, "a")?, pin(p, "b")?);
    let net = p.get("net").and_then(Value::as_str).map(str::to_owned);
    let name = s.doc.schematic.label_wire(&a, &b, net)?;
    Ok(json!({ "net": name }))
}

pub fn pin(p: &Value, key: &str) -> Result<PinRef> {
    let s = str_param(p, key)?;
    PinRef::parse(s).ok_or_else(|| {
        EngineError::InvalidParams(format!("{key}: expected COMPONENT.PIN, got {s:?}"))
    })
}

fn connect(s: &mut Session, p: &Value) -> Result<Value> {
    let (a, b) = (pin(p, "a")?, pin(p, "b")?);
    let net = p.get("net").and_then(Value::as_str).map(str::to_owned);
    s.doc
        .schematic
        .connect_routed(a.clone(), b, net, corners(p))?;
    let name = s
        .doc
        .schematic
        .nets()
        .into_iter()
        .find(|n| n.pins.contains(&a))
        .map(|n| n.name)
        .unwrap_or_default();
    Ok(json!({ "net": name }))
}

fn remove_component(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let c = s.doc.schematic.remove_component(r)?;
    to_json(&json!({ "removed": c.reference }))
}

/// A block may switch to another stored definition with the same pins
/// (its wires stay valid); returns the stored name.
fn same_pin_definition(sch: &Schematic, r: &str, name: &str) -> Result<String> {
    let key = name.trim().to_ascii_lowercase();
    let new = sch.subcircuits.get(&key).ok_or_else(|| {
        EngineError::InvalidParams(format!(
            "no subcircuit definition {key:?} (define it first)"
        ))
    })?;
    let old = sch
        .components
        .get(r)
        .map(|c| sch.pins_of(c))
        .unwrap_or_default();
    if old != new.pins {
        return Err(EngineError::InvalidParams(format!(
            "{r} has pins {}; subcircuit {key} has pins {} (place a new block instead)",
            old.join(" "),
            new.pins.join(" ")
        )));
    }
    if let Some(p) = sch
        .components
        .get(r)
        .and_then(|c| c.params.keys().find(|p| !new.has_param(p)))
    {
        return Err(EngineError::InvalidParams(format!(
            "{r} sets parameter {p}, which subcircuit {key} does not have (remove it first)"
        )));
    }
    Ok(key)
}

/// A sheet block may open another sheet that has every pin its wires
/// use; returns the stored name.
fn sheet_with_pins(sch: &Schematic, r: &str, name: &str) -> Result<String> {
    let key = sch.sheet_name(name)?;
    let pins: Vec<&str> = sch
        .sheets
        .get(&key)
        .map(|s| s.pins().into_iter().map(|p| p.name).collect())
        .unwrap_or_default();
    let used = sch
        .connections
        .iter()
        .flat_map(|k| [&k.a, &k.b])
        .find(|p| p.component == r && !pins.contains(&p.pin.as_str()));
    match used {
        Some(p) => Err(EngineError::InvalidParams(format!(
            "{r} has a wire at pin {}, which sheet {key} does not have (its pins: {})",
            p.pin,
            pins.join(", ")
        ))),
        None => Ok(key),
    }
}

/// `.subckt` model text in, a stored definition out (see
/// `schematic.define_subcircuit`).
fn define_subcircuit(s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_param(p, "text")?;
    if text.len() > cc_doc::schematic::MAX_SUBCIRCUIT_TEXT {
        return Err(EngineError::InvalidParams(format!(
            "model text longer than {} bytes",
            cc_doc::schematic::MAX_SUBCIRCUIT_TEXT
        )));
    }
    let lib = cc_spice_core::netlist::parse_library(text)?;
    let name = match p.get("name").and_then(Value::as_str) {
        Some(n) => n.trim().to_ascii_lowercase(),
        None => match lib.roots().as_slice() {
            [one] => (*one).to_owned(),
            [] => {
                return Err(EngineError::InvalidParams(
                    "the model text has no .subckt definition".into(),
                ));
            }
            many => {
                return Err(EngineError::InvalidParams(format!(
                    "the model text defines several subcircuits ({}); give \"name\"",
                    many.join(", ")
                )));
            }
        },
    };
    let def = crate::convert::subcircuit_definition(&name, text)?;
    let out = json!({ "name": name, "pins": def.pins, "params": params_json(&def) });
    let replaced = s.doc.schematic.define_subcircuit(&name, def)?;
    let mut out = out;
    if let Some(o) = out.as_object_mut() {
        o.insert("replaced".into(), Value::Bool(replaced));
    }
    Ok(out)
}

/// `[{"name", "default"}]` of a definition's parameters.
fn params_json(def: &cc_doc::SubcircuitDef) -> Value {
    def.params
        .iter()
        .map(|p| json!({ "name": p.name, "default": p.default }))
        .collect()
}

fn remove_subcircuit(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_param(p, "name")?;
    s.doc.schematic.remove_subcircuit(name)?;
    Ok(json!({ "removed": name.trim().to_ascii_lowercase() }))
}

fn list_subcircuits(s: &mut Session, p: &Value) -> Result<Value> {
    let with_text = p
        .get("include_text")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let sch = &s.doc.schematic;
    let list: Vec<Value> = sch
        .subcircuits
        .iter()
        .map(|(name, d)| {
            let mut v = json!({
                "name": name,
                "pins": d.pins,
                "params": params_json(d),
                "used_by": sch.subcircuit_users(name)
            });
            if with_text && let Some(o) = v.as_object_mut() {
                o.insert("text".into(), Value::from(d.text.clone()));
            }
            v
        })
        .collect();
    Ok(json!({ "subcircuits": list }))
}

fn set_value(s: &mut Session, p: &Value) -> Result<Value> {
    let r = str_param(p, "ref")?;
    let sch = &mut s.doc.schematic;
    if sch.component_at(r).is_none() {
        return Err(EngineError::InvalidParams(format!("no component {r:?}")));
    }
    sch.edit_part(r, |sch, r| set_values(sch, r, p))?;
    let comp = sch.component_at(r).map(|c| to_json(&*c)).transpose()?;
    Ok(json!({ "ref": r, "component": comp }))
}

/// Gives part `r` of `sch` the value, waveform and parameters in `p`.
fn set_values(sch: &mut Schematic, r: &str, p: &Value) -> Result<()> {
    let kind = sch
        .components
        .get(r)
        .map(|c| c.kind)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
    if let Some(v) = p.get("value").and_then(Value::as_str) {
        if kind == ComponentKind::Ground {
            return Err(EngineError::InvalidParams("ground has no value".into()));
        }
        cc_doc::schematic::check_value_text(kind, Some(v))?;
        let v = if kind == ComponentKind::Subcircuit {
            Some(same_pin_definition(sch, r, v)?)
        } else if kind == ComponentKind::Sheet {
            Some(sheet_with_pins(sch, r, v)?)
        } else if kind.is_mosfet() {
            sch.mos_model_value(kind, v)?
        } else if kind.has_expression() {
            cc_spice_core::netlist::check_behavioural(v).map_err(|e| EngineError::Diagnosed {
                kind: crate::Diagnosis::BadValue,
                subject: r.to_owned(),
                message: format!("{r}: {e}"),
            })?;
            Some(v.to_owned())
        } else if kind == ComponentKind::Bus {
            // Its entries and branches follow.
            sch.rename_bus(r, v)?;
            Some(cc_doc::schematic::stored_value(kind, v.to_owned()))
        } else if kind.names_net() || kind.names_type() {
            // A name, checked by `check_value_text`.
            Some(cc_doc::schematic::stored_value(kind, v.to_owned()))
        } else {
            crate::convert::check_value(v)?;
            Some(v.to_owned())
        };
        if let Some(c) = sch.components.get_mut(r) {
            if kind == ComponentKind::Sheet && c.value != v {
                // They were for the parts of the other sheet.
                c.own.clear();
            }
            c.value = v;
        }
        if kind.is_net_symbol() {
            // A port that turned from one net into a bus, or back.
            sch.check_wires_of(r)?;
        }
    }
    if let Some(src) = p.get("source") {
        if !kind.is_source() {
            return Err(EngineError::InvalidParams(format!("{r} is not a source")));
        }
        let w: SourceWave = serde_json::from_value(src.clone())
            .map_err(|e| EngineError::InvalidParams(format!("source: {e}")))?;
        if let Some(c) = sch.components.get_mut(r) {
            c.source = Some(w);
        }
    }
    apply_params(sch, r, p)?;
    // Another model of a MOSFET may take other parameters.
    if kind.is_mosfet()
        && let Some(c) = sch.components.get(r)
    {
        let accepted = sch.param_names_of(c);
        if let Some(k) = c.params.keys().find(|k| !accepted.contains(&k.as_str())) {
            return Err(EngineError::InvalidParams(format!(
                "{r} sets parameter {k}, which {} does not take (give it as null to remove it)",
                match &c.value {
                    Some(model) => format!("model {model}"),
                    None => format!("a {} without a model", kind.as_str()),
                }
            )));
        }
    }
    Ok(())
}
