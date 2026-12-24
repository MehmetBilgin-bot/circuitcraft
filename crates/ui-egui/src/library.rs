//! Part library: the catalogue behind the library panel and the placement
//! tool. Every entry is a preset for `schematic.add_component` (kind plus
//! default value, source or parameters); placing one is an ordinary engine
//! command, so undo, scripting and MCP see exactly the same action.

use crate::icons::Icon;
use serde_json::{Value, json};

/// One placeable preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    /// Stable id; UI text is `part.<id>` in the catalogs.
    pub id: &'static str,
    /// Category id; UI text is `lib.cat.<category>`.
    pub category: &'static str,
    /// `ComponentKind` name (also the symbol name).
    pub kind: &'static str,
    pub icon: Icon,
    /// Extra English search words (the translated name is searched too).
    pub keywords: &'static str,
}

/// Category order in the panel.
pub const CATEGORIES: [&str; 8] = [
    "passive",
    "sources",
    "semiconductors",
    "analog",
    "mcu",
    "electromech",
    "controlled",
    "reference",
];

/// The catalogue, in panel order.
pub const PARTS: [Part; 45] = [
    Part {
        id: "resistor",
        category: "passive",
        kind: "resistor",
        icon: Icon::Resistor,
        keywords: "r resistor ohm",
    },
    Part {
        id: "capacitor",
        category: "passive",
        kind: "capacitor",
        icon: Icon::Capacitor,
        keywords: "c capacitor farad cap",
    },
    Part {
        id: "inductor",
        category: "passive",
        kind: "inductor",
        icon: Icon::Inductor,
        keywords: "l inductor coil henry",
    },
    Part {
        id: "vsource_dc",
        category: "sources",
        kind: "voltage_source",
        icon: Icon::Source,
        keywords: "v voltage source dc battery supply",
    },
    Part {
        id: "vsource_sine",
        category: "sources",
        kind: "voltage_source",
        icon: Icon::Source,
        keywords: "v voltage source sine sin ac generator",
    },
    Part {
        id: "vsource_pulse",
        category: "sources",
        kind: "voltage_source",
        icon: Icon::Source,
        keywords: "v voltage source pulse square step clock",
    },
    Part {
        id: "vsource_ac",
        category: "sources",
        kind: "voltage_source",
        icon: Icon::Source,
        keywords: "v voltage source ac small signal bode",
    },
    Part {
        id: "isource_dc",
        category: "sources",
        kind: "current_source",
        icon: Icon::Source,
        keywords: "i current source dc",
    },
    Part {
        id: "diode",
        category: "semiconductors",
        kind: "diode",
        icon: Icon::Diode,
        keywords: "d diode rectifier 1n4148",
    },
    Part {
        id: "led",
        category: "semiconductors",
        kind: "led",
        icon: Icon::Led,
        keywords: "led light emitting diode red",
    },
    Part {
        id: "zener",
        category: "semiconductors",
        kind: "zener",
        icon: Icon::Zener,
        keywords: "d z zener diode regulator reference breakdown 5.1v",
    },
    Part {
        id: "npn",
        category: "semiconductors",
        kind: "npn",
        icon: Icon::Npn,
        keywords: "q npn bjt bipolar transistor amplifier switch",
    },
    Part {
        id: "pnp",
        category: "semiconductors",
        kind: "pnp",
        icon: Icon::Pnp,
        keywords: "q pnp bjt bipolar transistor amplifier switch",
    },
    Part {
        id: "nmos",
        category: "semiconductors",
        kind: "nmos",
        icon: Icon::Nmos,
        keywords: "m nmos mosfet fet n-channel transistor switch cmos",
    },
    Part {
        id: "pmos",
        category: "semiconductors",
        kind: "pmos",
        icon: Icon::Pmos,
        keywords: "m pmos mosfet fet p-channel transistor switch cmos",
    },
    Part {
        id: "nmos4",
        category: "semiconductors",
        kind: "nmos4",
        icon: Icon::Nmos,
        keywords: "m nmos4 mosfet fet n-channel bulk body substrate 4 terminal ic",
    },
    Part {
        id: "pmos4",
        category: "semiconductors",
        kind: "pmos4",
        icon: Icon::Pmos,
        keywords: "m pmos4 mosfet fet p-channel bulk body substrate 4 terminal ic",
    },
    Part {
        id: "opamp",
        category: "analog",
        kind: "opamp",
        icon: Icon::OpAmp,
        keywords: "u opamp op-amp operational amplifier ideal",
    },
    Part {
        id: "opamp_real",
        category: "analog",
        kind: "opamp_real",
        icon: Icon::OpAmp,
        keywords: "u opamp op-amp operational amplifier real supply slew lm741 lm358 tl072 ne5532 mcp6002",
    },
    Part {
        id: "arduino_uno",
        category: "mcu",
        kind: "arduino_uno",
        icon: Icon::Chip,
        keywords: "arduino uno atmega328p microcontroller mcu avr board processor",
    },
    Part {
        id: "blue_pill",
        category: "mcu",
        kind: "blue_pill",
        icon: Icon::Chip,
        keywords: "blue pill stm32 stm32f103 stm32f103c8 microcontroller mcu arm cortex m3 board processor",
    },
    Part {
        id: "switch",
        category: "electromech",
        kind: "switch",
        icon: Icon::Switch,
        keywords: "s switch toggle spst on off hand",
    },
    Part {
        id: "push_button",
        category: "electromech",
        kind: "push_button",
        icon: Icon::PushButton,
        keywords: "s push button pushbutton momentary key tactile",
    },
    Part {
        id: "switch_spdt",
        category: "electromech",
        kind: "switch_spdt",
        icon: Icon::Switch,
        keywords: "s spdt changeover selector toggle two way switch",
    },
    Part {
        id: "relay_5v",
        category: "electromech",
        kind: "relay",
        icon: Icon::Relay,
        keywords: "k relay coil contact 5v",
    },
    Part {
        id: "relay_12v",
        category: "electromech",
        kind: "relay",
        icon: Icon::Relay,
        keywords: "k relay coil contact 12v",
    },
    Part {
        id: "fuse",
        category: "electromech",
        kind: "fuse",
        icon: Icon::Fuse,
        keywords: "f fuse protection overcurrent",
    },
    Part {
        id: "lamp",
        category: "electromech",
        kind: "lamp",
        icon: Icon::Lamp,
        keywords: "la lamp bulb incandescent light filament",
    },
    Part {
        id: "lamp_small",
        category: "electromech",
        kind: "lamp",
        icon: Icon::Lamp,
        keywords: "la lamp bulb incandescent light filament indicator 6v",
    },
    Part {
        id: "dc_motor",
        category: "electromech",
        kind: "dc_motor",
        icon: Icon::Motor,
        keywords: "m motor dc brushed rpm speed",
    },
    Part {
        id: "vswitch",
        category: "controlled",
        kind: "vswitch",
        icon: Icon::Switch,
        keywords: "s vswitch voltage controlled switch hysteresis spice sw",
    },
    Part {
        id: "vcvs",
        category: "controlled",
        kind: "vcvs",
        icon: Icon::Controlled,
        keywords: "e vcvs voltage controlled voltage source gain",
    },
    Part {
        id: "vccs",
        category: "controlled",
        kind: "vccs",
        icon: Icon::Controlled,
        keywords: "g vccs voltage controlled current source transconductance gm",
    },
    Part {
        id: "behavioural_voltage",
        category: "controlled",
        kind: "behavioural_voltage",
        icon: Icon::Controlled,
        keywords: "b behavioural behavioral arbitrary expression formula voltage source multiplier",
    },
    Part {
        id: "behavioural_current",
        category: "controlled",
        kind: "behavioural_current",
        icon: Icon::Controlled,
        keywords: "b behavioural behavioral arbitrary expression formula current source",
    },
    Part {
        id: "ground",
        category: "reference",
        kind: "ground",
        icon: Icon::Ground,
        keywords: "gnd ground 0 earth reference",
    },
    Part {
        id: "power_vcc",
        category: "reference",
        kind: "power_port",
        icon: Icon::Power,
        keywords: "vcc power port supply rail",
    },
    Part {
        id: "power_5v",
        category: "reference",
        kind: "power_port",
        icon: Icon::Power,
        keywords: "+5v 5v power port supply rail",
    },
    Part {
        id: "power_3v3",
        category: "reference",
        kind: "power_port",
        icon: Icon::Power,
        keywords: "+3v3 3.3v 3v3 power port supply rail",
    },
    Part {
        id: "power_12v",
        category: "reference",
        kind: "power_port",
        icon: Icon::Power,
        keywords: "+12v 12v power port supply rail",
    },
    Part {
        id: "power_m12v",
        category: "reference",
        kind: "power_port",
        icon: Icon::Power,
        keywords: "-12v negative power port supply rail",
    },
    Part {
        id: "net_label",
        category: "reference",
        kind: "net_label",
        icon: Icon::NetLabel,
        keywords: "net label name tag flag port",
    },
    Part {
        id: "sheet_port",
        category: "reference",
        kind: "sheet_port",
        icon: Icon::SheetPort,
        keywords: "sheet port pin hierarchy hierarchical block",
    },
    Part {
        id: "bus",
        category: "reference",
        kind: "bus",
        icon: Icon::Bus,
        keywords: "bus data address lines group bundle",
    },
    Part {
        id: "bus_entry",
        category: "reference",
        kind: "bus_entry",
        icon: Icon::BusEntry,
        keywords: "bus entry tap line ripper",
    },
];

impl Part {
    pub fn find(id: &str) -> Option<&'static Part> {
        PARTS.iter().find(|p| p.id == id)
    }

    /// `schematic.add_component` parameters for this preset (without the
    /// position, which the placement tool adds).
    pub fn params(&self) -> Value {
        let mut p = json!({ "kind": self.kind });
        let extra = match self.id {
            "resistor" => json!({ "value": "1k" }),
            "capacitor" => json!({ "value": "100n" }),
            "inductor" => json!({ "value": "10m" }),
            "vsource_dc" => json!({ "source": { "type": "dc", "value": 5.0 } }),
            "vsource_sine" => json!({ "source": {
                "type": "sine", "offset": 0.0, "amplitude": 1.0, "freq": 1000.0, "delay": 0.0, "damping": 0.0
            } }),
            "vsource_pulse" => json!({ "source": {
                "type": "pulse", "v1": 0.0, "v2": 5.0, "delay": 0.0, "rise": 1e-6, "fall": 1e-6,
                "width": 5e-4, "period": 1e-3
            } }),
            "vsource_ac" => json!({
                "source": { "type": "dc", "value": 0.0 },
                "params": { "ac_mag": 1.0, "ac_phase": 0.0 }
            }),
            "isource_dc" => json!({ "source": { "type": "dc", "value": 1e-3 } }),
            "relay_5v" => json!({ "value": "5V" }),
            "relay_12v" => json!({ "value": "12V" }),
            "fuse" => json!({ "value": "1A" }),
            "lamp" => json!({ "value": "12V 5W" }),
            "lamp_small" => json!({ "value": "6V 0.3W" }),
            "opamp_real" => json!({ "value": "LM741" }),
            "vswitch" => json!({ "params": { "vt": 2.5, "vh": 0.5 } }),
            "vcvs" => json!({ "value": "10" }),
            "vccs" => json!({ "value": "1m" }),
            "behavioural_voltage" => json!({ "value": "1" }),
            "behavioural_current" => json!({ "value": "1m" }),
            "power_vcc" => json!({ "value": "VCC" }),
            "power_5v" => json!({ "value": "+5V" }),
            "power_3v3" => json!({ "value": "+3V3" }),
            "power_12v" => json!({ "value": "+12V" }),
            "power_m12v" => json!({ "value": "-12V" }),
            "net_label" => json!({ "value": "NET1" }),
            "sheet_port" => json!({ "value": "NET1" }),
            "bus" => json!({ "value": "D[0..7]" }),
            "bus_entry" => json!({ "value": "D0" }),
            _ => json!({}),
        };
        if let (Some(p), Some(extra)) = (p.as_object_mut(), extra.as_object()) {
            for (k, v) in extra {
                p.insert(k.clone(), v.clone());
            }
        }
        p
    }

    /// The symbol this preset is drawn with (power ports and net labels
    /// show their default name).
    pub fn symbol(&self) -> Option<cc_pcb_geom::symbol::Symbol> {
        self.symbol_at(0)
    }

    /// Its symbol for a part turned by `rotation`: only where a bus and a
    /// bus entry write their names depends on it.
    pub fn symbol_at(&self, rotation: u16) -> Option<cc_pcb_geom::symbol::Symbol> {
        let params = self.params();
        let name = params
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match self.kind {
            "power_port" => Some(cc_pcb_geom::symbol::power_port(name)),
            "net_label" => Some(cc_pcb_geom::symbol::net_label(name)),
            "sheet_port" => Some(cc_pcb_geom::symbol::sheet_port(name)),
            "bus" | "bus_entry" => {
                let kind = if self.kind == "bus" {
                    cc_doc::ComponentKind::Bus
                } else {
                    cc_doc::ComponentKind::BusEntry
                };
                let mut sch = cc_doc::Schematic::default();
                let r = sch
                    .add_component(kind, None, Some(name.to_owned()), None)
                    .ok()?;
                sch.rotate_component(&r, rotation).ok()?;
                cc_engine::component_symbol(&sch, sch.components.get(&r)?)
            }
            kind => cc_pcb_geom::symbol::builtin(kind),
        }
    }

    /// Case-insensitive match of every word of `query` against the
    /// translated `name`, the id, the kind and the keywords.
    pub fn matches(&self, query: &str, name: &str) -> bool {
        let hay = format!("{} {} {} {}", name, self.id, self.kind, self.keywords).to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|w| hay.contains(w))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_a_valid_add_component_call() {
        let reg = cc_engine::Registry::builtin();
        for part in PARTS {
            let mut s = cc_engine::Session::new();
            let mut p = part.params();
            p["x"] = json!(3);
            p["y"] = json!(-2);
            p["rotation"] = json!(90);
            let out = reg
                .call(&mut s, "schematic.add_component", &p)
                .unwrap_or_else(|e| panic!("{}: {e}", part.id));
            let r = out["ref"].as_str().unwrap();
            let c = &s.doc.schematic.components[r];
            assert_eq!(c.kind.as_str(), part.kind, "{}", part.id);
            assert!(part.symbol().is_some(), "{}", part.id);
            assert_eq!(
                part.symbol_at(90),
                cc_engine::component_symbol(&s.doc.schematic, c),
                "{}",
                part.id
            );
            assert!(CATEGORIES.contains(&part.category), "{}", part.id);
        }
        let ids: std::collections::BTreeSet<_> = PARTS.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), PARTS.len(), "duplicate ids");
        // The panel lists parts in `PARTS` order under `CATEGORIES`
        // headings, and arrow keys walk `PARTS` order, so both must agree.
        let rank: Vec<usize> = PARTS
            .iter()
            .map(|p| CATEGORIES.iter().position(|c| *c == p.category).unwrap())
            .collect();
        assert!(rank.is_sorted(), "PARTS not grouped in CATEGORIES order");
    }

    #[test]
    fn search_matches_names_keywords_and_all_words() {
        let r = Part::find("resistor").unwrap();
        assert!(r.matches("", "Direnç"));
        assert!(r.matches("dir", "Direnç"));
        assert!(r.matches("OHM", "Direnç"));
        assert!(!r.matches("diode", "Direnç"));
        let sine = Part::find("vsource_sine").unwrap();
        assert!(sine.matches("voltage sine", "Sinüs gerilim kaynağı"));
        assert!(!sine.matches("voltage pulse", "Sinüs gerilim kaynağı"));
        assert!(sine.matches("sinüs", "Sinüs gerilim kaynağı"));
    }
}
