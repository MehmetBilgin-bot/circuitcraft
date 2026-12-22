//! Electrical rule checks on an explicit netlist (exact connectivity data).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinKind {
    Passive,
    PowerOut,
    Ground,
    Input,
    Output,
    /// The pin of a power port or net label: it names the net and is no
    /// connection of its own.
    Label,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErcPin {
    pub component: String,
    pub pin: String,
    pub kind: PinKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErcNet {
    pub name: String,
    pub pins: Vec<ErcPin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErcFinding {
    pub severity: String,
    pub rule: String,
    pub message: String,
}

/// `unconnected_pins` lists `component.pin` strings that belong to no net.
pub fn run_erc(nets: &[ErcNet], unconnected_pins: &[String]) -> Vec<ErcFinding> {
    let mut out = Vec::new();
    for p in unconnected_pins {
        out.push(ErcFinding {
            severity: "error".into(),
            rule: "unconnected_pin".into(),
            message: format!("pin {p} is not connected"),
        });
    }
    for n in nets {
        let real = n.pins.iter().filter(|p| p.kind != PinKind::Label).count();
        if real == 1 {
            out.push(ErcFinding {
                severity: "warning".into(),
                rule: "single_pin_net".into(),
                message: format!("net {} connects only one pin", n.name),
            });
        } else if real == 0 {
            out.push(ErcFinding {
                severity: "warning".into(),
                rule: "unused_label".into(),
                message: format!("label {} is connected to no pin", n.name),
            });
        }
        let drivers = n
            .pins
            .iter()
            .filter(|p| matches!(p.kind, PinKind::Output | PinKind::PowerOut))
            .count();
        if drivers > 1 && n.pins.iter().all(|p| p.kind != PinKind::Passive) {
            out.push(ErcFinding {
                severity: "error".into(),
                rule: "multiple_drivers".into(),
                message: format!("net {} has {drivers} outputs driving it", n.name),
            });
        }
    }
    let has_ground = nets
        .iter()
        .any(|n| n.pins.iter().any(|p| p.kind == PinKind::Ground));
    if !nets.is_empty() && !has_ground {
        out.push(ErcFinding {
            severity: "error".into(),
            rule: "no_ground_reference".into(),
            message: "design has no ground reference; simulation needs node 0".into(),
        });
    }
    out
}
