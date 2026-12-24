//! Editing several components at once (move, rotate, delete), wire bend
//! points, and the fragments that copy and paste move between documents.

use super::{
    Component, ComponentKind, Connection, MAX_COMPONENTS, MAX_CONNECTIONS, MAX_SHEETS,
    MAX_SUBCIRCUITS, MosModelDef, PinRef, Schematic, Sheet, SubcircuitDef, check_coord,
    check_corners, check_mos_models, rotate_local,
};
use crate::{DocError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Marker of a copied fragment, also when it travels as clipboard text.
pub const CLIP_FORMAT: &str = "circuitcraft.clip";

/// Components with the wires between them and the subcircuit definitions,
/// MOSFET models and sheets they use, as [`Schematic::copy`] makes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fragment {
    /// Always [`CLIP_FORMAT`].
    pub format: String,
    pub components: Vec<Component>,
    #[serde(default)]
    pub connections: Vec<Connection>,
    #[serde(default)]
    pub subcircuits: BTreeMap<String, SubcircuitDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mos_models: BTreeMap<String, MosModelDef>,
    /// The sheets the copied sheet blocks open, with those inside them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sheets: BTreeMap<String, Sheet>,
}

fn check_delta((dx, dy): (f32, f32)) -> Result<()> {
    if dx.is_finite() && dy.is_finite() {
        Ok(())
    } else {
        Err(DocError::Invalid(format!(
            "offset ({dx}, {dy}) must be finite"
        )))
    }
}

fn shifted(points: &[(f32, f32)], (dx, dy): (f32, f32)) -> Result<Vec<(f32, f32)>> {
    points
        .iter()
        .map(|&(x, y)| {
            let p = (x + dx, y + dy);
            check_coord(p).map(|()| p)
        })
        .collect()
}

impl Schematic {
    /// The distinct references in `refs`, each of which must exist.
    fn group(&self, refs: &[String]) -> Result<BTreeSet<String>> {
        if refs.is_empty() {
            return Err(DocError::Invalid("no components given".into()));
        }
        if refs.len() > MAX_COMPONENTS {
            return Err(DocError::Limit(format!(
                "more than {MAX_COMPONENTS} components"
            )));
        }
        refs.iter()
            .map(|r| {
                if self.components.contains_key(r) {
                    Ok(r.clone())
                } else {
                    Err(DocError::NotFound(format!("component {r}")))
                }
            })
            .collect()
    }

    /// Sets the bend points of the wire(s) between `a` and `b`, listed
    /// from `a` to `b` (empty: automatic route). Returns how many wires
    /// changed; zero is an error.
    pub fn set_wire_corners(
        &mut self,
        a: &PinRef,
        b: &PinRef,
        corners: Vec<(f32, f32)>,
    ) -> Result<usize> {
        check_corners(&corners)?;
        let mut changed = 0;
        for k in &mut self.connections {
            if k.a == *a && k.b == *b {
                k.corners.clone_from(&corners);
                changed += 1;
            } else if k.a == *b && k.b == *a {
                k.corners = corners.iter().rev().copied().collect();
                changed += 1;
            }
        }
        if changed == 0 {
            return Err(DocError::NotFound(format!("connection {a} - {b}")));
        }
        Ok(changed)
    }

    /// Connects `a` to `b` through `corners` (see [`Self::connect`]).
    pub fn connect_routed(
        &mut self,
        a: PinRef,
        b: PinRef,
        net: Option<String>,
        corners: Vec<(f32, f32)>,
    ) -> Result<()> {
        check_corners(&corners)?;
        let (ka, kb) = (a.clone(), b.clone());
        self.connect(a, b, net)?;
        self.set_wire_corners(&ka, &kb, corners).map(|_| ())
    }

    /// Moves every component in `refs` by `offset` grid units. Wires
    /// between two moved components keep their shape (their corners move
    /// too); other wires keep their corners. The entries on a bus go with it.
    pub fn move_components(&mut self, refs: &[String], offset: (f32, f32)) -> Result<()> {
        check_delta(offset)?;
        let group = self.with_entries(self.group(refs)?);
        let mut moves = Vec::with_capacity(group.len());
        for r in &group {
            if let Some(c) = self.components.get(r) {
                let p = (c.position.0 + offset.0, c.position.1 + offset.1);
                check_coord(p)?;
                shifted(&c.bus_points(), offset)?;
                moves.push((r, p));
            }
        }
        let mut corners = Vec::new();
        for (i, k) in self.connections.iter().enumerate() {
            if group.contains(&k.a.component) && group.contains(&k.b.component) {
                corners.push((i, shifted(&k.corners, offset)?));
            }
        }
        for (r, p) in moves {
            if let Some(c) = self.components.get_mut(r) {
                c.position = p;
            }
        }
        for (i, pts) in corners {
            if let Some(k) = self.connections.get_mut(i) {
                k.corners = pts;
            }
        }
        Ok(())
    }

    /// Turns the components in `refs` together a quarter turn clockwise
    /// about the grid point nearest the middle of their positions; wires
    /// between them turn with them, and the entries on a bus with the bus.
    pub fn rotate_components(&mut self, refs: &[String]) -> Result<()> {
        let group = self.with_entries(self.group(refs)?);
        let positions: Vec<(f32, f32)> = group
            .iter()
            .filter_map(|r| self.components.get(r))
            .flat_map(|c| std::iter::once(c.position).chain(c.bus_points()))
            .collect();
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for &(x, y) in &positions {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        let centre = (((lo.0 + hi.0) * 0.5).round(), ((lo.1 + hi.1) * 0.5).round());
        let turn = |(x, y): (f32, f32)| -> Result<(f32, f32)> {
            let (rx, ry) = rotate_local((x - centre.0, y - centre.1), 90);
            let p = (centre.0 + rx, centre.1 + ry);
            check_coord(p).map(|()| p)
        };
        let mut moves = Vec::with_capacity(group.len());
        for r in &group {
            if let Some(c) = self.components.get(r) {
                c.bus_points()
                    .into_iter()
                    .try_for_each(|p| turn(p).map(|_| ()))?;
                moves.push((r, turn(c.position)?, (c.rotation + 90) % 360));
            }
        }
        let mut corners = Vec::new();
        for (i, k) in self.connections.iter().enumerate() {
            if group.contains(&k.a.component) && group.contains(&k.b.component) {
                let pts: Result<Vec<_>> = k.corners.iter().map(|&p| turn(p)).collect();
                corners.push((i, pts?));
            }
        }
        for (r, p, rotation) in moves {
            if let Some(c) = self.components.get_mut(r) {
                c.position = p;
                c.rotation = rotation;
            }
        }
        for (i, pts) in corners {
            if let Some(k) = self.connections.get_mut(i) {
                k.corners = pts;
            }
        }
        Ok(())
    }

    /// Removes every component in `refs` and every wire to them.
    pub fn remove_components(&mut self, refs: &[String]) -> Result<Vec<Component>> {
        let group = self.group(refs)?;
        let removed = group
            .iter()
            .filter_map(|r| self.components.remove(r))
            .collect();
        self.connections
            .retain(|k| !group.contains(&k.a.component) && !group.contains(&k.b.component));
        Ok(removed)
    }

    /// The components in `refs`, the wires between them and the
    /// definitions and models they use.
    pub fn copy(&self, refs: &[String]) -> Result<Fragment> {
        let group = self.group(refs)?;
        let components: Vec<Component> = group
            .iter()
            .filter_map(|r| self.components.get(r).cloned())
            .collect();
        let connections = self
            .connections
            .iter()
            .filter(|k| group.contains(&k.a.component) && group.contains(&k.b.component))
            .cloned()
            .collect();
        let sheets = self.sheets_within(
            components
                .iter()
                .filter(|c| c.kind == ComponentKind::Sheet)
                .filter_map(|c| c.value.as_deref()),
        );
        // What the copied parts use, and the parts on their sheets.
        let all = || {
            components
                .iter()
                .chain(sheets.values().flat_map(|s: &Sheet| s.components.values()))
        };
        // Also where only a block's own values name them.
        let own: Vec<Component> = all()
            .flat_map(|c| self.own_parts(c).map(|(_, part)| part))
            .collect();
        let subcircuits = all()
            .chain(&own)
            .filter(|c| c.kind == ComponentKind::Subcircuit)
            .filter_map(|c| {
                let name = c.value.as_ref()?;
                Some((name.clone(), self.subcircuits.get(name)?.clone()))
            })
            .collect();
        let mos_models = all()
            .chain(&own)
            .filter_map(|c| Some((c.value.clone()?, self.mos_model_of(c)?.clone())))
            .collect();
        Ok(Fragment {
            format: CLIP_FORMAT.to_owned(),
            components,
            connections,
            subcircuits,
            mos_models,
            sheets,
        })
    }

    /// Adds `fragment` shifted by `offset` grid units. A reference that is
    /// free here is kept, any other gets the next free designator of its
    /// kind. Net labels this document already uses are dropped, so a
    /// pasted copy never joins the original by name. A definition must
    /// or a sheet must match one of the same name here, or is added. Returns each pasted
    /// reference's new name.
    pub fn paste(
        &mut self,
        fragment: &Fragment,
        offset: (f32, f32),
    ) -> Result<BTreeMap<String, String>> {
        if fragment.format != CLIP_FORMAT {
            return Err(DocError::Invalid(format!(
                "clipboard format {:?} is not {CLIP_FORMAT:?}",
                fragment.format.chars().take(40).collect::<String>()
            )));
        }
        check_delta(offset)?;
        if fragment.components.is_empty() {
            return Err(DocError::Invalid("nothing to paste".into()));
        }
        if fragment.components.len() > MAX_COMPONENTS - self.components.len().min(MAX_COMPONENTS) {
            return Err(DocError::Limit(format!(
                "more than {MAX_COMPONENTS} components"
            )));
        }
        if fragment.connections.len()
            > MAX_CONNECTIONS - self.connections.len().min(MAX_CONNECTIONS)
        {
            return Err(DocError::Limit(format!(
                "more than {MAX_CONNECTIONS} connections"
            )));
        }
        // The fragment must be a valid schematic of its own.
        let mut alone = Schematic {
            components: BTreeMap::new(),
            connections: fragment.connections.clone(),
            subcircuits: fragment.subcircuits.clone(),
            mos_models: fragment.mos_models.clone(),
            sheets: fragment.sheets.clone(),
        };
        for c in &fragment.components {
            if alone
                .components
                .insert(c.reference.clone(), c.clone())
                .is_some()
            {
                return Err(DocError::Invalid(format!(
                    "component {} appears twice",
                    c.reference
                )));
            }
        }
        alone.validate()?;
        let mut new_defs = Vec::new();
        for (name, def) in &alone.subcircuits {
            match self.subcircuits.get(name) {
                Some(here) if here == def => {}
                Some(_) => {
                    return Err(DocError::Invalid(format!(
                        "subcircuit {name} differs from the one in this document"
                    )));
                }
                None => new_defs.push((name.clone(), def.clone())),
            }
        }
        if self.subcircuits.len() + new_defs.len() > MAX_SUBCIRCUITS {
            return Err(DocError::Limit(format!(
                "more than {MAX_SUBCIRCUITS} subcircuit definitions"
            )));
        }
        let mut new_models = Vec::new();
        for (name, def) in &alone.mos_models {
            match self.mos_models.get(name) {
                Some(here) if here == def => {}
                Some(_) => {
                    return Err(DocError::Invalid(format!(
                        "MOSFET model {name} differs from the one in this document"
                    )));
                }
                None => new_models.push((name.clone(), def.clone())),
            }
        }
        check_mos_models(
            self.mos_models
                .values()
                .chain(new_models.iter().map(|(_, d)| d)),
        )?;
        let mut new_sheets = Vec::new();
        for (name, sheet) in &alone.sheets {
            match self.sheets.get(name) {
                Some(here) if here == sheet => {}
                Some(_) => {
                    return Err(DocError::Invalid(format!(
                        "sheet {name} differs from the one in this document"
                    )));
                }
                None => new_sheets.push((name.clone(), sheet.clone())),
            }
        }
        if self.sheets.len() + new_sheets.len() > MAX_SHEETS {
            return Err(DocError::Limit(format!("more than {MAX_SHEETS} sheets")));
        }
        let mut taken: BTreeSet<String> = self
            .components
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        let mut renamed = BTreeMap::new();
        for c in alone.components.values() {
            let name = if taken.contains(&c.reference.to_ascii_lowercase()) {
                let prefix = c.kind.prefix();
                (1..=MAX_COMPONENTS + 1)
                    .map(|i| format!("{prefix}{i}"))
                    .find(|r| !taken.contains(&r.to_ascii_lowercase()))
                    .ok_or_else(|| DocError::Limit(format!("no free {prefix} reference")))?
            } else {
                c.reference.clone()
            };
            taken.insert(name.to_ascii_lowercase());
            renamed.insert(c.reference.clone(), name);
        }
        let used: BTreeSet<String> = self
            .nets()
            .into_iter()
            .map(|n| n.name.to_ascii_lowercase())
            .collect();
        let rename = |p: &PinRef| -> Result<PinRef> {
            let component = renamed
                .get(&p.component)
                .cloned()
                .ok_or_else(|| DocError::NotFound(format!("component {}", p.component)))?;
            Ok(PinRef {
                component,
                pin: p.pin.clone(),
            })
        };
        let mut components = Vec::with_capacity(alone.components.len());
        for c in alone.components.values() {
            let position = (c.position.0 + offset.0, c.position.1 + offset.1);
            check_coord(position)?;
            shifted(&c.bus_points(), offset)?;
            let reference = renamed
                .get(&c.reference)
                .cloned()
                .unwrap_or_else(|| c.reference.clone());
            components.push(Component {
                reference,
                position,
                ..c.clone()
            });
        }
        let mut connections = Vec::with_capacity(alone.connections.len());
        for k in &alone.connections {
            connections.push(Connection {
                a: rename(&k.a)?,
                b: rename(&k.b)?,
                net: k
                    .net
                    .clone()
                    .filter(|n| !used.contains(&n.to_ascii_lowercase())),
                corners: shifted(&k.corners, offset)?,
            });
        }
        self.subcircuits.extend(new_defs);
        self.mos_models.extend(new_models);
        self.sheets.extend(new_sheets);
        for c in components {
            self.components.insert(c.reference.clone(), c);
        }
        self.connections.extend(connections);
        Ok(renamed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(s: &str) -> PinRef {
        PinRef::parse(s).unwrap()
    }

    fn refs(r: &[&str]) -> Vec<String> {
        r.iter().map(|s| (*s).to_owned()).collect()
    }

    /// R1 at (0, 0) and C1 at (10, 0) joined by a wire with one corner,
    /// plus R2 wired to C1.
    fn sample() -> Schematic {
        let mut s = Schematic::default();
        for (kind, v, at) in [
            (ComponentKind::Resistor, "1k", (0.0, 0.0)),
            (ComponentKind::Capacitor, "1u", (10.0, 0.0)),
            (ComponentKind::Resistor, "2k", (20.0, 0.0)),
        ] {
            let r = s.add_component(kind, None, Some(v.into()), None).unwrap();
            s.move_component(&r, at).unwrap();
        }
        s.connect_routed(pr("R1.2"), pr("C1.1"), None, vec![(5.0, 4.0)])
            .unwrap();
        s.connect(pr("C1.2"), pr("R2.1"), Some("out".into()))
            .unwrap();
        s
    }

    #[test]
    fn wire_corners_are_kept_in_wire_order_and_validated() {
        let mut s = sample();
        assert_eq!(s.connections[0].corners, [(5.0, 4.0)]);
        // Given from the other end, the corners are stored reversed.
        s.set_wire_corners(&pr("C1.1"), &pr("R1.2"), vec![(8.0, 2.0), (3.0, 2.0)])
            .unwrap();
        assert_eq!(s.connections[0].corners, [(3.0, 2.0), (8.0, 2.0)]);
        assert!(
            s.set_wire_corners(&pr("R1.1"), &pr("C1.2"), vec![])
                .is_err()
        );
        assert!(
            s.set_wire_corners(&pr("R1.2"), &pr("C1.1"), vec![(f32::NAN, 0.0)])
                .is_err()
        );
        assert!(
            s.set_wire_corners(&pr("R1.2"), &pr("C1.1"), vec![(0.0, 0.0); 65])
                .is_err()
        );
        // A saved document keeps them; a hostile one is refused.
        let text = serde_json::to_string(&s).unwrap();
        let back: Schematic = serde_json::from_str(&text).unwrap();
        back.validate().unwrap();
        assert_eq!(back, s);
        let mut bad = s.clone();
        bad.connections[0].corners = vec![(1e9, 0.0)];
        assert!(bad.validate().is_err());
        // Wires without corners are saved as before.
        assert!(
            !serde_json::to_string(&s.connections[1])
                .unwrap()
                .contains("corners")
        );
    }

    #[test]
    fn moving_a_group_carries_the_wires_between_its_members() {
        let mut s = sample();
        s.move_components(&refs(&["R1", "C1"]), (2.0, -3.0))
            .unwrap();
        assert_eq!(s.components["R1"].position, (2.0, -3.0));
        assert_eq!(s.components["C1"].position, (12.0, -3.0));
        assert_eq!(s.components["R2"].position, (20.0, 0.0));
        assert_eq!(s.connections[0].corners, [(7.0, 1.0)]);
        // Nothing moves when one target is off limits or missing.
        let before = s.clone();
        assert!(s.move_components(&refs(&["R1", "R2"]), (0.0, 1e5)).is_err());
        assert!(s.move_components(&refs(&["R1", "X9"]), (1.0, 0.0)).is_err());
        assert!(s.move_components(&[], (1.0, 0.0)).is_err());
        assert!(
            s.move_components(&refs(&["R1"]), (f32::INFINITY, 0.0))
                .is_err()
        );
        assert_eq!(s, before);
    }

    #[test]
    fn rotating_a_group_turns_it_as_one_piece() {
        let mut s = sample();
        let pin = |s: &Schematic, p: &str| {
            let p = pr(p);
            let c = &s.components[&p.component];
            let local = if p.pin == "1" {
                (-3.0, 0.0)
            } else {
                (3.0, 0.0)
            };
            c.place(local)
        };
        let gap = |s: &Schematic| {
            let (a, b) = (pin(s, "R1.2"), pin(s, "C1.1"));
            (b.0 - a.0, b.1 - a.1)
        };
        assert_eq!(gap(&s), (4.0, 0.0));
        s.rotate_components(&refs(&["R1", "C1"])).unwrap();
        // About (5, 0): R1 goes to (5, -5), C1 to (5, 5), both at 90°.
        assert_eq!(s.components["R1"].position, (5.0, -5.0));
        assert_eq!(s.components["C1"].position, (5.0, 5.0));
        assert_eq!(s.components["R1"].rotation, 90);
        // The pins keep their distance, turned with the group.
        assert_eq!(gap(&s), (0.0, 4.0));
        assert_eq!(s.connections[0].corners, [(1.0, 0.0)]);
        for _ in 0..3 {
            s.rotate_components(&refs(&["R1", "C1"])).unwrap();
        }
        assert_eq!(s, sample());
    }

    #[test]
    fn removing_a_group_takes_its_wires() {
        let mut s = sample();
        let gone = s.remove_components(&refs(&["C1", "R1"])).unwrap();
        assert_eq!(gone.len(), 2);
        assert_eq!(s.components.len(), 1);
        assert!(s.connections.is_empty());
    }

    #[test]
    fn copy_and_paste_renames_and_keeps_shapes() {
        let mut s = sample();
        let clip = s.copy(&refs(&["R1", "C1", "R2"])).unwrap();
        assert_eq!(clip.components.len(), 3);
        assert_eq!(clip.connections.len(), 2);
        let renamed = s.paste(&clip, (0.0, 10.0)).unwrap();
        assert_eq!(renamed["R1"], "R3");
        assert_eq!(renamed["R2"], "R4");
        assert_eq!(renamed["C1"], "C2");
        assert_eq!(s.components["R3"].position, (0.0, 10.0));
        assert_eq!(s.components["R4"].value.as_deref(), Some("2k"));
        let copy = s.connections.iter().find(|k| k.a == pr("R3.2")).unwrap();
        assert_eq!(copy.b, pr("C2.1"));
        assert_eq!(copy.corners, [(5.0, 14.0)]);
        // The label "out" is taken, so the copy gets an automatic name
        // and stays its own net.
        let labelled = s.connections.iter().find(|k| k.a == pr("C2.2")).unwrap();
        assert_eq!(labelled.net, None);
        assert_eq!(s.nets().iter().filter(|n| n.name == "out").count(), 1);
        s.validate().unwrap();
        // Cut and paste keeps names and labels.
        let mut t = sample();
        let clip = t.copy(&refs(&["C1", "R2"])).unwrap();
        t.remove_components(&refs(&["C1", "R2"])).unwrap();
        let renamed = t.paste(&clip, (1.0, 1.0)).unwrap();
        assert_eq!(renamed["C1"], "C1");
        assert!(
            t.connections
                .iter()
                .any(|k| k.net.as_deref() == Some("out"))
        );
        // Only wires inside the selection are copied.
        assert_eq!(sample().copy(&refs(&["C1"])).unwrap().connections.len(), 0);
    }

    #[test]
    fn hostile_fragments_are_refused_without_changes() {
        let mut s = sample();
        let before = s.clone();
        let good = s.copy(&refs(&["R1", "C1"])).unwrap();
        let mut wrong = good.clone();
        wrong.format = "something else".into();
        let mut twice = good.clone();
        twice.components.push(twice.components[0].clone());
        let mut dangling = good.clone();
        dangling.connections[0].b = pr("C7.1");
        let mut far = good.clone();
        far.components[0].position = (9_999.0, 0.0);
        let mut bad_ref = good.clone();
        bad_ref.components[0].reference = "R 1".into();
        let empty = Fragment {
            components: Vec::new(),
            ..good.clone()
        };
        for f in [wrong, twice, dangling, bad_ref, empty] {
            assert!(s.paste(&f, (0.0, 0.0)).is_err());
        }
        assert!(s.paste(&far, (10.0, 0.0)).is_err());
        assert!(s.paste(&good, (f32::NAN, 0.0)).is_err());
        assert_eq!(s, before);
        // Random JSON never panics.
        for text in [
            "{}",
            "[]",
            "{\"format\":1}",
            "{\"format\":\"circuitcraft.clip\"}",
        ] {
            if let Ok(f) = serde_json::from_str::<Fragment>(text) {
                let _ = s.paste(&f, (0.0, 0.0));
            }
        }
    }

    #[test]
    fn pasted_blocks_bring_their_definition() {
        let def = SubcircuitDef {
            params: Vec::new(),
            pins: vec!["a".into(), "b".into()],
            text: ".subckt pair a b\nr1 a b 1k\n.ends".into(),
        };
        let mut s = Schematic::default();
        s.define_subcircuit("pair", def.clone()).unwrap();
        s.add_component(ComponentKind::Subcircuit, None, Some("pair".into()), None)
            .unwrap();
        let clip = s.copy(&refs(&["X1"])).unwrap();
        assert_eq!(clip.subcircuits.len(), 1);
        let mut other = Schematic::default();
        other.paste(&clip, (0.0, 0.0)).unwrap();
        assert_eq!(other.subcircuits["pair"], def);
        other.validate().unwrap();
        // Same name, other text: refused.
        let mut clash = Schematic::default();
        clash
            .define_subcircuit(
                "pair",
                SubcircuitDef {
                    text: ".subckt pair a b\nr1 a b 2k\n.ends".into(),
                    ..def
                },
            )
            .unwrap();
        assert!(clash.paste(&clip, (0.0, 0.0)).is_err());
    }

    #[test]
    fn mosfet_models_are_checked_used_and_pasted() {
        let def = |text: &str| MosModelDef {
            p_channel: false,
            level: 49,
            text: text.to_owned(),
        };
        let mut s = Schematic::default();
        let n = ComponentKind::Nmos4;
        assert!(s.add_component(n, None, Some("nch".into()), None).is_err());
        assert!(!s.define_mos_model("NCH", def("a")).unwrap());
        assert!(s.define_mos_model("nch", def("b")).unwrap());
        s.add_component(n, None, Some("NCH".into()), None).unwrap();
        assert_eq!(s.components["M1"].value.as_deref(), Some("nch"));
        assert!(
            s.add_component(ComponentKind::Pmos, None, Some("nch".into()), None)
                .is_err()
        );
        // The size belongs to the part, everything else to the model.
        s.set_param("M1", "pd", Some(2e-6)).unwrap();
        let e = s.set_param("M1", "vto", Some(1.0)).unwrap_err();
        assert!(e.to_string().contains("nmos4 of model nch"), "{e}");
        assert!(s.remove_mos_model("nch").is_err());
        let p_channel = MosModelDef {
            p_channel: true,
            ..def("b")
        };
        assert!(s.define_mos_model("nch", p_channel.clone()).is_err());
        s.validate().unwrap();
        // Fingers need a BSIM4 model.
        assert!(s.set_param("M1", "nf", Some(4.0)).is_err());
        let bsim4 = MosModelDef {
            level: 54,
            ..def("b")
        };
        let mut four = s.clone();
        four.define_mos_model("nch", bsim4).unwrap();
        four.set_param("M1", "nf", Some(4.0)).unwrap();
        four.validate().unwrap();
        let e = four.define_mos_model("nch", def("b")).unwrap_err();
        assert!(e.to_string().contains("M1 sets parameter nf"), "{e}");

        let clip = s.copy(&refs(&["M1"])).unwrap();
        let mut other = Schematic::default();
        other.paste(&clip, (0.0, 0.0)).unwrap();
        assert_eq!(other.mos_models["nch"], def("b"));
        other.validate().unwrap();
        let mut clash = Schematic::default();
        clash.define_mos_model("nch", def("c")).unwrap();
        assert!(clash.paste(&clip, (0.0, 0.0)).is_err());

        for name in ["", "a b", &"x".repeat(65)] {
            assert!(s.define_mos_model(name, def("a")).is_err(), "{name}");
        }
        let big = "*".repeat(super::super::MAX_SUBCIRCUIT_TEXT);
        assert!(s.define_mos_model("big", def(&format!("{big}*"))).is_err());
        for i in 0..7 {
            s.define_mos_model(&format!("m{i}"), def(&big)).unwrap();
        }
        assert!(s.define_mos_model("m7", def(&big)).is_err());
        s.validate().unwrap();
    }
}
