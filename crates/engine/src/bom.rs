//! Bill of materials: the design's parts grouped into order lines.
//!
//! Parts with the same kind, value, parameters and footprint form one
//! line. Net
//! symbols (ground, power ports, net labels) are never listed. Sources
//! and controlled sources model the bench or the circuit's behaviour
//! rather than parts on a board, so they are left out unless asked for.

use cc_doc::{Component, ComponentKind, Schematic, SourceWave};
use cc_math::units::format_si;
use std::collections::BTreeMap;

/// One order line.
#[derive(Debug, Clone, PartialEq)]
pub struct BomLine {
    /// 1-based line number.
    pub item: usize,
    /// References in natural order (`R1, R2, R10`).
    pub references: Vec<String>,
    pub kind: ComponentKind,
    /// Value as drawn (`10k`, a subcircuit's model name, a source's DC
    /// value); empty for parts described by their parameters only.
    pub value: String,
    /// Non-default parameters, `name=value` in SI notation.
    pub parameters: String,
    /// Footprint on the board; empty for a part kept off the board.
    pub footprint: String,
}

impl BomLine {
    pub fn quantity(&self) -> usize {
        self.references.len()
    }
}

/// Kinds that model a stimulus or a behaviour, not an orderable part.
pub fn is_simulation_only(kind: ComponentKind) -> bool {
    matches!(
        kind,
        ComponentKind::VoltageSource
            | ComponentKind::CurrentSource
            | ComponentKind::Vcvs
            | ComponentKind::Vccs
            | ComponentKind::BehaviouralVoltage
            | ComponentKind::BehaviouralCurrent
    )
}

/// Whether `kind` appears in the list.
pub fn listed(kind: ComponentKind, include_sources: bool) -> bool {
    !kind.is_net_symbol() && (include_sources || !is_simulation_only(kind))
}

fn value_of(c: &Component) -> String {
    if let Some(v) = &c.value {
        return v.clone();
    }
    let unit = if c.kind == ComponentKind::CurrentSource {
        "A"
    } else {
        "V"
    };
    match &c.source {
        Some(SourceWave::Dc { value }) => format!("{}{unit}", format_si(*value)),
        Some(SourceWave::Sine {
            amplitude, freq, ..
        }) => format!("{}{unit} {}Hz", format_si(*amplitude), format_si(*freq)),
        Some(SourceWave::Pulse { v1, v2, .. }) => {
            format!("{}–{}{unit}", format_si(*v1), format_si(*v2))
        }
        None => String::new(),
    }
}

fn parameters_of(c: &Component) -> String {
    c.params
        .iter()
        .map(|(k, v)| format!("{k}={}", format_si(*v)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Sort key that puts `R2` before `R10`, `R10` before `SH1.R1` and
/// `SH1.R2` before `SH1.R10`: how deep in sheets the part is, then the
/// letters and numbers of each path step in turn.
pub fn natural(reference: &str) -> (usize, Vec<(String, u64, String)>) {
    let step = |s: &str| {
        let digits_at = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
        let (prefix, rest) = s.split_at(digits_at);
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let (digits, tail) = rest.split_at(end);
        (
            prefix.to_ascii_uppercase(),
            digits.parse().unwrap_or(u64::MAX),
            tail.to_owned(),
        )
    };
    let steps: Vec<_> = reference.split('.').map(step).collect();
    (steps.len(), steps)
}

/// The design's order lines, sorted by the first reference of each line.
pub fn lines(sch: &Schematic, include_sources: bool) -> Vec<BomLine> {
    type Key = (ComponentKind, String, String, String);
    let mut groups: BTreeMap<Key, Vec<String>> = BTreeMap::new();
    for c in sch.components.values() {
        if listed(c.kind, include_sources) {
            let footprint = crate::pcb::footprint_name(c).unwrap_or_default();
            groups
                .entry((c.kind, value_of(c), parameters_of(c), footprint))
                .or_default()
                .push(c.reference.clone());
        }
    }
    let mut out: Vec<BomLine> = groups
        .into_iter()
        .map(|((kind, value, parameters, footprint), mut references)| {
            references.sort_by_key(|r| natural(r));
            BomLine {
                item: 0,
                kind,
                references,
                value,
                parameters,
                footprint,
            }
        })
        .collect();
    out.sort_by_key(|l| l.references.first().map(|r| natural(r)));
    for (i, line) in out.iter_mut().enumerate() {
        line.item = i + 1;
    }
    out
}

/// The parts list of an assembled board, for [`cc_pcb_geom::ipc2581`].
///
/// A source is on the board as the connector its wires go to, so its
/// waveform is left out and connectors of one kind are one line.
pub fn board_lines(sch: &Schematic) -> Vec<cc_pcb_geom::ipc2581::BomLine> {
    let cat = cc_i18n::Catalog::new(cc_i18n::Lang::En);
    let mut out: Vec<cc_pcb_geom::ipc2581::BomLine> = Vec::new();
    let mut connectors: BTreeMap<String, usize> = BTreeMap::new();
    for l in lines(sch, true) {
        if l.footprint.is_empty() {
            continue;
        }
        if is_simulation_only(l.kind) {
            if let Some(known) = connectors.get(&l.footprint).and_then(|k| out.get_mut(*k)) {
                known.references.extend(l.references);
                known.references.sort_by_key(|r| natural(r));
                continue;
            }
            connectors.insert(l.footprint.clone(), out.len());
            out.push(cc_pcb_geom::ipc2581::BomLine {
                part: l.footprint.clone(),
                description: "Connector for a supply or signal".to_owned(),
                references: l.references,
                ..Default::default()
            });
            continue;
        }
        let part = [l.kind.as_str(), &l.value, &l.parameters, &l.footprint]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        out.push(cc_pcb_geom::ipc2581::BomLine {
            part,
            description: crate::print::describe(&cat, l.kind),
            value: l.value,
            parameters: l.parameters,
            references: l.references,
        });
    }
    out
}

/// Column captions of the CSV file, in order.
pub struct Captions<'a> {
    pub item: &'a str,
    pub quantity: &'a str,
    pub references: &'a str,
    pub value: &'a str,
    pub footprint: &'a str,
    pub description: &'a str,
    pub parameters: &'a str,
}

/// A spreadsheet cell: quoted when needed (RFC 4180), and text that a
/// spreadsheet would run as a formula starts with an apostrophe.
fn cell(s: &str, sep: char) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains([sep, '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// The list as CSV with CRLF line ends (RFC 4180); `describe` names a kind.
pub fn csv(
    lines: &[BomLine],
    captions: &Captions<'_>,
    describe: &dyn Fn(ComponentKind) -> String,
    sep: char,
) -> String {
    let mut out = String::new();
    let mut row = |cells: &[&str]| {
        let joined: Vec<String> = cells.iter().map(|c| cell(c, sep)).collect();
        out.push_str(&joined.join(&sep.to_string()));
        out.push_str("\r\n");
    };
    row(&[
        captions.item,
        captions.quantity,
        captions.references,
        captions.value,
        captions.footprint,
        captions.description,
        captions.parameters,
    ]);
    for l in lines {
        row(&[
            &l.item.to_string(),
            &l.quantity().to_string(),
            &l.references.join(", "),
            &l.value,
            &l.footprint,
            &describe(l.kind),
            &l.parameters,
        ]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(s: &mut Schematic, kind: ComponentKind, r: &str, v: Option<&str>) {
        s.add_component(kind, Some(r), v.map(str::to_owned), None)
            .unwrap();
    }

    #[test]
    fn parts_group_by_kind_value_and_parameters_in_natural_order() {
        let mut s = Schematic::default();
        for r in ["R10", "R2", "R1"] {
            part(&mut s, ComponentKind::Resistor, r, Some("10k"));
        }
        part(&mut s, ComponentKind::Resistor, "R3", Some("4.7k"));
        part(&mut s, ComponentKind::Capacitor, "C1", Some("100n"));
        part(&mut s, ComponentKind::Diode, "D1", None);
        part(&mut s, ComponentKind::Diode, "D2", None);
        s.components
            .get_mut("D2")
            .unwrap()
            .params
            .insert("bv".into(), 5.1);
        part(&mut s, ComponentKind::Ground, "GND1", None);
        part(&mut s, ComponentKind::PowerPort, "PWR1", Some("+5V"));
        s.add_component(
            ComponentKind::VoltageSource,
            Some("V1"),
            None,
            Some(SourceWave::Dc { value: 5.0 }),
        )
        .unwrap();
        let l = lines(&s, false);
        let summary: Vec<(usize, String, usize, &str, &str)> = l
            .iter()
            .map(|l| {
                (
                    l.item,
                    l.references.join(","),
                    l.quantity(),
                    l.value.as_str(),
                    l.parameters.as_str(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (1, "C1".into(), 1, "100n", ""),
                (2, "D1".into(), 1, "", ""),
                (3, "D2".into(), 1, "", "bv=5.1"),
                (4, "R1,R2,R10".into(), 3, "10k", ""),
                (5, "R3".into(), 1, "4.7k", ""),
            ]
        );
        // Sources only when asked; net symbols never.
        let with = lines(&s, true);
        assert_eq!(with.len(), 6);
        assert_eq!(with.last().map(|l| l.value.as_str()), Some("5V"));
        assert!(with.iter().all(|l| !l.kind.is_net_symbol()));
    }

    #[test]
    fn csv_quotes_cells_and_defuses_formulas() {
        let line = BomLine {
            item: 1,
            references: vec!["R1".into(), "R2".into()],
            kind: ComponentKind::Resistor,
            value: "=HYPERLINK(\"x\")".into(),
            parameters: "tc1=1m; tc2=0".into(),
            footprint: "CHIP-0805".into(),
        };
        let caps = Captions {
            item: "#",
            quantity: "Qty",
            references: "Refs",
            value: "Value",
            footprint: "Footprint",
            description: "Description",
            parameters: "Parameters",
        };
        let text = csv(&[line], &caps, &|k| k.as_str().to_owned(), ';');
        assert_eq!(
            text,
            "#;Qty;Refs;Value;Footprint;Description;Parameters\r\n\
             1;2;R1, R2;\"'=HYPERLINK(\"\"x\"\")\";CHIP-0805;resistor;\"tc1=1m; tc2=0\"\r\n"
        );
        assert!(natural("R10") > natural("R9"));
        assert_eq!(natural("Q1A"), (1, vec![("Q".into(), 1, "A".into())]));
    }
}
