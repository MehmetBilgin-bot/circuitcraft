//! Values of their own for the parts behind a sheet block.
//!
//! A sheet is stored once, so all its places share its parts' values.
//! A block may differ: [`Component::own`] holds, by the part's path below
//! the block (`R1`, or `SH2.R1` one sheet further down), what that part is
//! in this place alone. Only what differs is kept, so everything else keeps
//! following the sheet. What a part *is* may differ (value, waveform,
//! parameters, footprint, program); how the sheet is drawn and wired may
//! not. Where blocks on several levels speak about the same part, the
//! outermost one wins, field by field.

use super::sheets::located;
use super::{Component, ComponentKind, MAX_PATH_LEN, Program, Schematic, Sheet, SourceWave};
use crate::{DocError, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Own values by the part's path below the block.
pub type OwnMap = BTreeMap<String, OwnValues>;

/// What one part is in one place of its sheet, where that differs from the
/// sheet. An inner `None` (`null` in a file) means the sheet's part has
/// the field and this one has not.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OwnValues {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "given"
    )]
    pub value: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "given"
    )]
    pub source: Option<Option<SourceWave>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Option<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<OwnFootprint>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "given"
    )]
    pub program: Option<Option<Program>>,
}

/// A footprint and its pin map, which belong together.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OwnFootprint {
    /// As [`Component::footprint`].
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pad_map: BTreeMap<String, String>,
}

/// Reads a field that is there, `null` included.
fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl OwnValues {
    /// What makes `now` of `sheet`, the part as its sheet has it.
    pub fn between(sheet: &Component, now: &Component) -> Self {
        let mut params: BTreeMap<String, Option<f64>> = sheet
            .params
            .keys()
            .filter(|k| !now.params.contains_key(*k))
            .map(|k| (k.clone(), None))
            .collect();
        params.extend(
            now.params
                .iter()
                .filter(|(k, v)| sheet.params.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), Some(*v))),
        );
        let footprint =
            (sheet.footprint != now.footprint || sheet.pad_map != now.pad_map).then(|| {
                OwnFootprint {
                    name: now.footprint.clone(),
                    pad_map: now.pad_map.clone(),
                }
            });
        Self {
            value: (sheet.value != now.value).then(|| now.value.clone()),
            source: (sheet.source != now.source).then(|| now.source.clone()),
            params,
            footprint,
            program: (sheet.program != now.program).then(|| now.program.clone()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.fields().next().is_none()
    }

    /// Names of what differs: `value`, `source`, `footprint`, `program`
    /// and the parameters.
    pub fn fields(&self) -> impl Iterator<Item = &str> {
        [
            ("value", self.value.is_some()),
            ("source", self.source.is_some()),
            ("footprint", self.footprint.is_some()),
            ("program", self.program.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .chain(self.params.keys().map(String::as_str))
    }

    /// Forgets one field (see [`Self::fields`]); returns whether it was set.
    pub fn forget(&mut self, field: &str) -> bool {
        match field {
            "value" => self.value.take().is_some(),
            "source" => self.source.take().is_some(),
            "footprint" => self.footprint.take().is_some(),
            "program" => self.program.take().is_some(),
            _ => self.params.remove(field).is_some(),
        }
    }

    /// Gives `c` these values.
    pub fn apply(&self, c: &mut Component) {
        self.apply_values(c);
        if let Some(p) = &self.program {
            c.program.clone_from(p);
        }
    }

    /// [`Self::apply`] without the program, which may be a long text.
    fn apply_values(&self, c: &mut Component) {
        if let Some(v) = &self.value {
            c.value.clone_from(v);
        }
        if let Some(s) = &self.source {
            c.source.clone_from(s);
        }
        for (k, v) in &self.params {
            match v {
                Some(v) => {
                    c.params.insert(k.clone(), *v);
                }
                None => {
                    c.params.remove(k);
                }
            }
        }
        if let Some(f) = &self.footprint {
            c.footprint.clone_from(&f.name);
            c.pad_map.clone_from(&f.pad_map);
        }
    }

    /// Lays `outer`, the values of a block further out, over these.
    fn lay_over(&mut self, outer: &Self) {
        if outer.value.is_some() {
            self.value.clone_from(&outer.value);
        }
        if outer.source.is_some() {
            self.source.clone_from(&outer.source);
        }
        for (k, v) in &outer.params {
            self.params.insert(k.clone(), *v);
        }
        if outer.footprint.is_some() {
            self.footprint.clone_from(&outer.footprint);
        }
        if outer.program.is_some() {
            self.program.clone_from(&outer.program);
        }
    }
}

/// The parts of `sheet` as a block with the own values `own` has them.
/// Values for parts further down go to the blocks on the sheet.
pub(super) fn placed<'a>(sheet: &'a Sheet, own: &OwnMap) -> Cow<'a, BTreeMap<String, Component>> {
    if own.is_empty() {
        return Cow::Borrowed(&sheet.components);
    }
    let mut out = sheet.components.clone();
    for (path, values) in own {
        match path.split_once('.') {
            None => {
                if let Some(c) = out.get_mut(path) {
                    values.apply(c);
                }
            }
            Some((block, rest)) => {
                if let Some(c) = out.get_mut(block) {
                    c.own.entry(rest.to_owned()).or_default().lay_over(values);
                }
            }
        }
    }
    Cow::Owned(out)
}

/// Whether the parts of `kind` are the same in every place: what a net is
/// called and which sheet a block opens belong to the drawing.
fn is_drawing(kind: ComponentKind) -> bool {
    kind.is_net_symbol() || kind == ComponentKind::Sheet
}

/// A part as its sheet has it, and what the blocks around it say about it,
/// the outermost first.
struct Placed<'a> {
    part: &'a Component,
    layers: Vec<&'a OwnValues>,
}

impl Placed<'_> {
    /// The part with every layer but its program, for checking.
    fn values(&self) -> Component {
        let c = self.part;
        let mut out = Component {
            reference: c.reference.clone(),
            kind: c.kind,
            value: c.value.clone(),
            source: c.source.clone(),
            position: c.position,
            params: c.params.clone(),
            rotation: c.rotation,
            footprint: c.footprint.clone(),
            pad_map: c.pad_map.clone(),
            program: None,
            path: Vec::new(),
            own: OwnMap::new(),
        };
        for l in self.layers.iter().rev() {
            l.apply_values(&mut out);
        }
        out
    }
}

/// An entry of a block's own values.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnEntry<'a> {
    /// The sheet the block is on (`None` = the top sheet).
    pub sheet: Option<&'a str>,
    pub block: &'a str,
    /// The part's path below the block.
    pub part: &'a str,
    pub values: &'a OwnValues,
    /// The part as its sheet has it.
    pub sheet_part: &'a Component,
}

impl OwnEntry<'_> {
    /// `SH1.R1`, or `stage/SH1.R1` for a block on sheet `stage`.
    pub fn located(&self) -> String {
        match self.sheet {
            Some(s) => format!("{s}/{}.{}", self.block, self.part),
            None => format!("{}.{}", self.block, self.part),
        }
    }
}

/// Where the parts of an edited sheet went: `None` = no longer there, else
/// their path from the sheet (`SH3.R1` after a move onto a new sheet).
pub(super) type Moves = BTreeMap<String, Option<String>>;

/// The parts of `old` that are gone, or another part, on `new`; `known`
/// are the sheets there were before the edit, `sheets` those after it.
pub(super) fn moved_parts(
    old: &Sheet,
    new: &Sheet,
    known: &BTreeMap<String, Sheet>,
    sheets: &BTreeMap<String, Sheet>,
) -> Moves {
    let same = |a: &Component, b: &Component| {
        a.kind == b.kind && (a.kind != ComponentKind::Sheet || a.value == b.value)
    };
    let stays = |c: &Component| new.components.get(&c.reference).is_some_and(|n| same(c, n));
    // Blocks that opened a new sheet in the edit.
    let made: Vec<(&str, &Sheet)> = new
        .components
        .values()
        .filter(|c| c.kind == ComponentKind::Sheet)
        .filter_map(|c| {
            let name = c.value.as_deref().filter(|n| !known.contains_key(*n))?;
            Some((c.reference.as_str(), sheets.get(name)?))
        })
        .collect();
    old.components
        .values()
        .filter(|c| !stays(c))
        .map(|c| {
            let r = &c.reference;
            let to = made
                .iter()
                .find(|(_, s)| s.components.get(r).is_some_and(|n| same(c, n)))
                .map(|(block, _)| format!("{block}.{r}"));
            (r.clone(), to)
        })
        .collect()
}

impl Schematic {
    /// Follows `path` down from `components`.
    fn placed_part<'a>(
        &'a self,
        components: &'a BTreeMap<String, Component>,
        path: &str,
    ) -> Option<Placed<'a>> {
        let mut components = components;
        let mut layers = Vec::new();
        let mut rest = path;
        while let Some((block, inner)) = rest.split_once('.') {
            let c = components
                .get(block)
                .filter(|c| c.kind == ComponentKind::Sheet)?;
            layers.extend(c.own.get(inner));
            components = &self.sheets.get(c.value.as_deref()?)?.components;
            rest = inner;
        }
        let part = components.get(rest)?;
        Some(Placed { part, layers })
    }

    /// The part at `path` (`R1`, or `SH1.R1` inside block `SH1`) as it is
    /// in that place.
    pub fn component_at(&self, path: &str) -> Option<Cow<'_, Component>> {
        let p = self.placed_part(&self.components, path)?;
        if p.layers.is_empty() {
            return Some(Cow::Borrowed(p.part));
        }
        let mut c = p.part.clone();
        for l in p.layers.iter().rev() {
            l.apply(&mut c);
        }
        Some(Cow::Owned(c))
    }

    /// The part at `path` behind `block`, a sheet block of this design: as
    /// it is without the block's own values, and with them.
    pub fn part_behind(&self, block: &Component, path: &str) -> Option<(Component, Component)> {
        let sheet = self.sheets.get(block.value.as_deref()?)?;
        let p = self.placed_part(&sheet.components, path)?;
        let mut without = p.part.clone();
        for l in p.layers.iter().rev() {
            l.apply(&mut without);
        }
        let mut with = without.clone();
        if let Some(own) = block.own.get(path) {
            own.apply(&mut with);
        }
        Some((without, with))
    }

    /// The sheet that the block at `path` opens, as [`Self::open_sheet`]
    /// gives it but with the values its parts have in this place.
    pub fn open_place(&self, path: &str) -> Result<Schematic> {
        let missing = || DocError::NotFound(format!("sheet block {path}"));
        let mut components = Cow::Borrowed(&self.components);
        let mut sheet = None;
        for block in path.split('.') {
            let c = components
                .get(block)
                .filter(|c| c.kind == ComponentKind::Sheet)
                .ok_or_else(missing)?;
            let s = c
                .value
                .as_deref()
                .and_then(|v| self.sheets.get(v))
                .ok_or_else(missing)?;
            let inner = placed(s, &c.own);
            components = inner;
            sheet = Some(s);
        }
        Ok(Schematic {
            components: components.into_owned(),
            connections: sheet.map(|s| s.connections.clone()).unwrap_or_default(),
            subcircuits: self.subcircuits.clone(),
            mos_models: self.mos_models.clone(),
            sheets: self.sheets.clone(),
        })
    }

    /// Runs `edit` on the sheet that holds the part at `path`, with the
    /// part's reference there. Inside a block (`SH1.R1`) the change is
    /// for this place alone: it is kept as the block's own values, and
    /// `edit` may change nothing but the part's values.
    pub fn edit_part<T, E: From<DocError>>(
        &mut self,
        path: &str,
        edit: impl FnOnce(&mut Schematic, &str) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let missing = || DocError::NotFound(format!("component {path}"));
        let kind = self.component_at(path).ok_or_else(missing)?.kind;
        let (Some((block, below)), Some((place, r))) =
            (path.split_once('.'), path.rsplit_once('.'))
        else {
            return edit(self, path);
        };
        if is_drawing(kind) {
            return Err(DocError::Invalid(format!(
                "{path} is a {}, which is the same in every place of its sheet: edit it on the sheet",
                kind.as_str()
            ))
            .into());
        }
        let mut open = self.open_place(place)?;
        let mut components = open.components.clone();
        let connections = open.connections.clone();
        let out = edit(&mut open, r)?;
        let (before, after) = (components.remove(r), open.components.remove(r));
        let (Some(mut before), Some(after)) = (before, after) else {
            return Err(missing().into());
        };
        OwnValues::between(&before, &after).apply(&mut before);
        if before != after || components != open.components || connections != open.connections {
            return Err(DocError::Invalid(format!(
                "only values can differ between the places of a sheet: edit the sheet of {path} itself"
            ))
            .into());
        }
        if let Some(c) = self.components.get_mut(block) {
            c.own.remove(below);
        }
        let own = OwnValues::between(&*self.component_at(path).ok_or_else(missing)?, &after);
        if !own.is_empty()
            && let Some(c) = self.components.get_mut(block)
        {
            c.own.insert(below.to_owned(), own);
        }
        self.check_own()?;
        Ok(out)
    }

    /// Lets the part at `path`, or every part behind the block at `path`,
    /// follow the sheet again: in `field` alone ([`OwnValues::fields`]) or
    /// altogether. Returns the paths that changed.
    pub fn clear_own(&mut self, path: &str, field: Option<&str>) -> Result<Vec<String>> {
        let kind = self
            .component_at(path)
            .ok_or_else(|| DocError::NotFound(format!("component {path}")))?
            .kind;
        let (block, below) = path.split_once('.').unwrap_or((path, ""));
        let inside = if below.is_empty() {
            String::new()
        } else {
            format!("{below}.")
        };
        let mut cleared = Vec::new();
        if let Some(c) = self.components.get_mut(block) {
            c.own.retain(|part, own| {
                let meant = if kind == ComponentKind::Sheet {
                    part.starts_with(&inside)
                } else {
                    part == below
                };
                if !meant {
                    return true;
                }
                let changed = match field {
                    Some(f) => own.forget(f),
                    None => {
                        *own = OwnValues::default();
                        true
                    }
                };
                if changed {
                    cleared.push(format!("{block}.{part}"));
                }
                !own.is_empty()
            });
        }
        self.check_own()?;
        Ok(cleared)
    }

    /// Every own value of the design's blocks, the top sheet's first.
    pub fn own_values(&self) -> impl Iterator<Item = OwnEntry<'_>> {
        self.every_component().flat_map(move |(sheet, c)| {
            c.own.iter().filter_map(move |(part, values)| {
                let inner = self.sheets.get(c.value.as_deref()?)?;
                Some(OwnEntry {
                    sheet,
                    block: &c.reference,
                    part,
                    values,
                    sheet_part: self.placed_part(&inner.components, part)?.part,
                })
            })
        })
    }

    /// What the blocks on the way to `path` say about the parts behind the
    /// last one, by the parts' path from there.
    fn own_at(&self, path: &str) -> OwnMap {
        let mut own = OwnMap::new();
        let mut components = Some(&self.components);
        for block in path.split('.') {
            let Some(c) = components.and_then(|c| c.get(block)) else {
                return OwnMap::new();
            };
            let mut here = c.own.clone();
            for (part, values) in &own {
                if let Some(rest) = part.strip_prefix(block).and_then(|r| r.strip_prefix('.')) {
                    here.entry(rest.to_owned()).or_default().lay_over(values);
                }
            }
            own = here;
            components = c
                .value
                .as_deref()
                .and_then(|v| self.sheets.get(v))
                .map(|s| &s.components);
        }
        own
    }

    /// The pages it takes to show every placed sheet: one per sheet, and
    /// where its places differ in their parts, one for each kind of place.
    /// In the order of [`Self::placed_sheets`], each page with its sheet
    /// and places.
    pub fn sheet_pages(&self) -> Vec<(String, Vec<String>)> {
        let placed = self.placed_sheets();
        if self.every_component().all(|(_, c)| c.own.is_empty()) {
            return placed;
        }
        let mut out = Vec::new();
        for (name, places) in placed {
            let mut pages: Vec<(String, Vec<String>)> = Vec::new();
            let mut seen: BTreeMap<String, usize> = BTreeMap::new();
            for place in places {
                let mut own = self.own_at(&place);
                // Parts further down are on another page.
                own.retain(|part, _| !part.contains('.'));
                let key = serde_json::to_string(&own).unwrap_or_default();
                let at = *seen.entry(key).or_insert(pages.len());
                match pages.get_mut(at) {
                    Some((_, p)) => p.push(place),
                    None => pages.push((name.clone(), vec![place])),
                }
            }
            out.extend(pages);
        }
        out
    }

    /// Parts of the given blocks with values of their own, by their path
    /// below the block, as they are there (without programs).
    pub(super) fn own_parts<'a>(
        &'a self,
        block: &'a Component,
    ) -> impl Iterator<Item = (&'a str, Component)> {
        block.own.iter().filter_map(|(part, values)| {
            let sheet = self.sheets.get(block.value.as_deref()?)?;
            let mut p = self.placed_part(&sheet.components, part)?;
            p.layers.insert(0, values);
            Some((part.as_str(), p.values()))
        })
    }

    /// Blocks' own values that make a part use `name` (a model or a
    /// definition), where `uses` says so of the part.
    pub(super) fn own_users(&self, uses: impl Fn(&Component) -> bool) -> Vec<String> {
        self.every_component()
            .filter(|(_, c)| !c.own.is_empty())
            .flat_map(|(sheet, c)| {
                let at = located(sheet, c);
                self.own_parts(c)
                    .filter(|(part, _)| c.own.get(*part).is_some_and(|o| o.value.is_some()))
                    .filter(|(_, p)| uses(p))
                    .map(|(part, _)| format!("{at}.{part}"))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Checks that every own value is for a part there is and makes a
    /// valid part of it.
    pub(super) fn check_own(&self) -> Result<()> {
        for (sheet, block) in self.every_component() {
            if block.own.is_empty() {
                continue;
            }
            let at = located(sheet, block);
            let Some(inner) = block
                .value
                .as_deref()
                .filter(|_| block.kind == ComponentKind::Sheet)
                .and_then(|v| self.sheets.get(v))
            else {
                return Err(DocError::Invalid(format!(
                    "{at}: only a sheet block has values for the parts of its sheet"
                )));
            };
            for (part, own) in &block.own {
                let found = (part.len() <= MAX_PATH_LEN)
                    .then(|| self.placed_part(&inner.components, part))
                    .flatten();
                let Some(mut p) = found else {
                    return Err(DocError::NotFound(format!(
                        "{at} has values for {:?}, which is not on its sheet",
                        part.chars().take(64).collect::<String>()
                    )));
                };
                let at = format!("{at}.{part}");
                if is_drawing(p.part.kind) {
                    return Err(DocError::Invalid(format!(
                        "{at} is a {}, which is the same in every place of its sheet",
                        p.part.kind.as_str()
                    )));
                }
                p.layers.insert(0, own);
                let c = p.values();
                self.check_values(&at, &c)?;
                if let Some(Some(program)) = &own.program {
                    if c.kind != ComponentKind::ArduinoUno {
                        return Err(DocError::Invalid(format!(
                            "{at}: only an arduino_uno takes a program"
                        )));
                    }
                    program.check()?;
                }
                if c.kind.needs_value() && c.value.as_deref().is_none_or(|v| v.trim().is_empty()) {
                    return Err(DocError::Invalid(format!("{at} needs a value")));
                }
                if self.pins_of(&c) != self.pins_of(p.part) {
                    return Err(DocError::Invalid(format!(
                        "{at} has other pins than the part on the sheet"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Where the own values of other sheets' blocks point after the parts
    /// `moves` of sheet `name` moved or went: `(sheet, block) → its new
    /// own values`, for the blocks that change. Asked before the edited
    /// sheet is put back.
    pub(super) fn follow_moves(
        &self,
        name: &str,
        moves: &Moves,
    ) -> Vec<(Option<String>, String, OwnMap)> {
        if moves.is_empty() {
            return Vec::new();
        }
        let follow = |block: &Component, part: &str| -> Option<String> {
            let mut out: Vec<&str> = Vec::new();
            let mut sheet = block.value.as_deref()?;
            for step in part.split('.') {
                let to = moves.get(step).filter(|_| sheet == name);
                match to {
                    Some(None) => return None,
                    Some(Some(path)) => out.push(path),
                    None => out.push(step),
                }
                let c = self.sheets.get(sheet)?.components.get(step)?;
                sheet = c.value.as_deref().unwrap_or_default();
            }
            Some(out.join("."))
        };
        self.every_component()
            .filter(|(_, c)| !c.own.is_empty())
            .filter_map(|(sheet, c)| {
                let own: OwnMap = c
                    .own
                    .iter()
                    .filter_map(|(part, v)| Some((follow(c, part)?, v.clone())))
                    .collect();
                (own != c.own).then(|| (sheet.map(str::to_owned), c.reference.clone(), own))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::MosModelDef;
    use super::super::sheets::tests::{put, two_dividers, wire};
    use super::*;
    use ComponentKind as K;

    fn set(top: &mut Schematic, path: &str, value: &str) -> Result<()> {
        top.edit_part(path, |s, r| {
            s.components.get_mut(r).unwrap().value = Some(value.into());
            Ok(())
        })
    }

    fn value(s: &Schematic, path: &str) -> String {
        // A flat schematic has the path as the reference.
        let c = s.components.get(path).map(Cow::Borrowed);
        let c = c.or_else(|| s.component_at(path)).unwrap();
        c.value.clone().unwrap()
    }

    /// `two_dividers` with SH3, whose sheet `outer` opens `div` as SH1.
    fn nested() -> Schematic {
        let mut top = two_dividers();
        top.add_sheet("outer", Sheet::with_ports(&["A"], &[]).unwrap())
            .unwrap();
        let mut s = top.open_sheet("outer").unwrap();
        put(&mut s, K::Sheet, "SH1", Some("div"));
        wire(&mut s, &[("PORT1.1", "SH1.IN")]);
        top.close_sheet("outer", s).unwrap();
        put(&mut top, K::Sheet, "SH3", Some("outer"));
        put(&mut top, K::Sheet, "SH4", Some("outer"));
        wire(&mut top, &[("SH3.A", "V1.1"), ("SH4.A", "V1.1")]);
        top.validate().unwrap();
        top
    }

    #[test]
    fn a_place_differs_only_where_it_says_so() {
        let mut top = two_dividers();
        set(&mut top, "SH2.R1", "2.2k").unwrap();
        assert_eq!(value(&top, "SH1.R1"), "1k");
        assert_eq!(value(&top, "SH2.R1"), "2.2k");
        assert_eq!(
            top.sheets["div"].components["R1"].value.as_deref(),
            Some("1k")
        );
        let flat = top.flat().unwrap().into_owned();
        assert_eq!(value(&flat, "SH2.R1"), "2.2k");
        assert!(flat.components.values().all(|c| c.own.is_empty()));
        // The nets are what they were.
        assert_eq!(flat.nets(), two_dividers().flat().unwrap().nets());
        // The rest follows the sheet, the own value stays.
        let mut s = top.open_sheet("div").unwrap();
        s.components.get_mut("R1").unwrap().value = Some("3k".into());
        s.set_param("R1", "tol", Some(1.0)).unwrap();
        top.close_sheet("div", s).unwrap();
        let c = top.component_at("SH2.R1").unwrap().into_owned();
        assert_eq!((c.value.as_deref(), c.params["tol"]), (Some("2.2k"), 1.0));
        // A parameter the sheet sets can be unset here.
        top.edit_part("SH2.R1", |s, r| s.set_param(r, "tol", None))
            .unwrap();
        assert!(top.component_at("SH2.R1").unwrap().params.is_empty());
        assert_eq!(top.component_at("SH1.R1").unwrap().params["tol"], 1.0);
        let text = serde_json::to_string(&top).unwrap();
        assert!(
            text.contains(r#""own":{"R1":{"value":"2.2k","params":{"tol":null}}}"#),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Schematic>(&text).unwrap(), top);
        // Back to the sheet: field by field, then altogether.
        assert_eq!(top.clear_own("SH2.R1", Some("tol")).unwrap(), ["SH2.R1"]);
        assert_eq!(top.component_at("SH2.R1").unwrap().params["tol"], 1.0);
        assert_eq!(value(&top, "SH2.R1"), "2.2k");
        assert!(top.clear_own("SH2.R1", Some("tol")).unwrap().is_empty());
        assert_eq!(top.clear_own("SH2", None).unwrap(), ["SH2.R1"]);
        assert_eq!(value(&top, "SH2.R1"), "3k");
        assert!(top.components["SH2"].own.is_empty());
        // The sheet's own value is none.
        set(&mut top, "SH2.R1", "3k").unwrap();
        assert!(top.components["SH2"].own.is_empty());
    }

    #[test]
    fn programs_and_empty_values_come_back_from_a_file() {
        for text in [
            r#"{"program":null}"#,
            r#"{"value":null,"source":null}"#,
            r#"{"footprint":{"name":null}}"#,
            r#"{"program":{"format":"asm","text":"nop"}}"#,
        ] {
            let own: OwnValues = serde_json::from_str(text).unwrap();
            assert!(!own.is_empty());
            assert_eq!(serde_json::to_string(&own).unwrap(), text);
        }
        assert!(serde_json::from_str::<OwnValues>("{}").unwrap().is_empty());
    }

    #[test]
    fn the_outermost_block_wins() {
        let mut top = nested();
        // On sheet `outer`, for both its places.
        let mut s = top.open_sheet("outer").unwrap();
        set(&mut s, "SH1.R1", "5k").unwrap();
        s.edit_part("SH1.R1", |s, r| s.set_param(r, "tol", Some(2.0)))
            .unwrap();
        top.close_sheet("outer", s).unwrap();
        // And for one of them.
        set(&mut top, "SH3.SH1.R1", "7k").unwrap();
        let flat = top.flat().unwrap();
        for (at, v) in [("SH1.R1", "1k"), ("SH3.SH1.R1", "7k"), ("SH4.SH1.R1", "5k")] {
            assert_eq!(value(&top, at), v, "{at}");
            assert_eq!(value(&flat, at), v, "{at}");
        }
        assert_eq!(flat.components["SH3.SH1.R1"].params["tol"], 2.0);
        // An opened place shows the same parts as the flat schematic.
        for at in ["SH1", "SH3.SH1", "SH4.SH1"] {
            let open = top.open_place(at).unwrap();
            for r in ["R1", "R2"] {
                assert_eq!(
                    open.components[r].value,
                    flat.components[&format!("{at}.{r}")].value
                );
            }
        }
        let open = top.open_place("SH3").unwrap();
        assert_eq!(value(&open, "SH1.R1"), "7k");
        open.validate().unwrap();
        assert!(top.open_place("SH3.R1").is_err());
        assert!(top.open_place("").is_err());
        let own: Vec<String> = top.own_values().map(|o| o.located()).collect();
        assert_eq!(own, ["SH3.SH1.R1", "outer/SH1.R1"]);
        // One page per sheet and kind of place.
        let page =
            |n: &str, at: &[&str]| (n.to_owned(), at.iter().map(|s| (*s).to_owned()).collect());
        assert_eq!(
            top.sheet_pages(),
            [
                page("div", &["SH1", "SH2"]),
                page("div", &["SH3.SH1"]),
                page("div", &["SH4.SH1"]),
                page("outer", &["SH3", "SH4"]),
            ]
        );
        assert_eq!(top.clear_own("SH3.SH1", None).unwrap(), ["SH3.SH1.R1"]);
        assert_eq!(value(&top, "SH3.SH1.R1"), "5k");
    }

    #[test]
    fn the_drawing_is_the_same_everywhere() {
        let mut top = nested();
        for path in ["SH1.PORT1", "SH1.GND1", "SH3.SH1"] {
            let e = set(&mut top, path, "x").unwrap_err();
            assert!(e.to_string().contains("same in every place"), "{e}");
        }
        let before = top.clone();
        let e = top.edit_part("SH1.R1", |s, r| s.move_component(r, (50.0, 50.0)));
        assert!(e.unwrap_err().to_string().contains("only values"));
        let e = top.edit_part("SH1.R1", |s, _| s.remove_component("R2").map(|_| ()));
        assert!(e.is_err());
        assert!(set(&mut top, "SH1.R9", "1k").is_err());
        assert!(set(&mut top, "SH9.R1", "1k").is_err());
        assert_eq!(top, before);
    }

    #[test]
    fn own_values_follow_moved_parts_and_go_with_removed_ones() {
        let mut top = nested();
        for at in ["SH1.R1", "SH1.R2", "SH3.SH1.R1", "SH4.SH1.R1"] {
            set(&mut top, at, "9k").unwrap();
        }
        let mut s = top.open_sheet("div").unwrap();
        s.remove_component("R2").unwrap();
        // R1 moves behind a new block, as schematic.make_sheet does it.
        let r1 = s.remove_component("R1").unwrap();
        let mut inner = Sheet::with_ports(&["A"], &[]).unwrap();
        inner.components.insert("R1".into(), r1);
        s.add_sheet("inner", inner).unwrap();
        put(&mut s, K::Sheet, "SH1", Some("inner"));
        top.close_sheet("div", s).unwrap();
        top.validate().unwrap();
        let own: Vec<String> = top.own_values().map(|o| o.located()).collect();
        assert_eq!(own, ["SH1.SH1.R1", "SH3.SH1.SH1.R1", "SH4.SH1.SH1.R1"]);
        // Another kind of part under the same name starts afresh.
        let mut s = top.open_sheet("inner").unwrap();
        s.remove_component("R1").unwrap();
        put(&mut s, K::Capacitor, "R1", Some("1n"));
        top.close_sheet("inner", s).unwrap();
        assert_eq!(top.own_values().count(), 0);
    }

    #[test]
    fn a_model_only_one_place_uses_is_in_use() {
        let mut top = two_dividers();
        let model = MosModelDef {
            p_channel: false,
            level: 1,
            text: ".model small nmos".into(),
        };
        top.define_mos_model("small", model.clone()).unwrap();
        let mut s = top.open_sheet("div").unwrap();
        put(&mut s, K::Nmos, "M1", None);
        s.set_param("M1", "kp", Some(1e-3)).unwrap();
        top.close_sheet("div", s).unwrap();
        // `kp` is no size of the model.
        assert!(set(&mut top, "SH2.M1", "small").is_err());
        let mut top = top;
        top.components.get_mut("SH2").unwrap().own.clear();
        top.edit_part("SH2.M1", |s, r| {
            s.set_param(r, "kp", None)?;
            s.components.get_mut(r).unwrap().value = Some("small".into());
            s.set_param(r, "w", Some(1e-5))
        })
        .unwrap();
        top.validate().unwrap();
        assert_eq!(top.mos_model_users("small"), ["SH2.M1"]);
        assert!(top.remove_mos_model("small").is_err());
        let clip = top.copy(&["SH2".into()]).unwrap();
        assert_eq!(clip.mos_models.len(), 1);
        let mut other = Schematic::default();
        other.paste(&clip, (0.0, 0.0)).unwrap();
        assert_eq!(value(&other, "SH2.M1"), "small");
        // Without a value again, although the sheet might get one.
        top.edit_part("SH2.M1", |s, r| {
            s.set_param(r, "w", None)?;
            s.components.get_mut(r).unwrap().value = None;
            Ok::<_, DocError>(())
        })
        .unwrap();
        top.remove_mos_model("small").unwrap();
    }

    #[test]
    fn hostile_own_values_are_refused() {
        let own = |v: &str| serde_json::from_str::<OwnValues>(v).unwrap();
        let long = "SH1.".repeat(100) + "R1";
        for (block, part, values) in [
            ("SH1", "R9", r#"{"value":"1k"}"#),
            ("SH1", "", r#"{"value":"1k"}"#),
            ("SH1", "R1.R1", r#"{"value":"1k"}"#),
            ("SH1", long.as_str(), r#"{"value":"1k"}"#),
            ("SH1", "PORT1", r#"{"value":"B"}"#),
            ("SH1", "GND1", r#"{"params":{}}"#),
            ("SH1", "R1", r#"{"value":null}"#),
            ("SH1", "R1", r#"{"value":" "}"#),
            ("SH1", "R1", r#"{"params":{"bf":100}}"#),
            ("SH1", "R1", r#"{"program":{"format":"asm","text":"nop"}}"#),
            ("R9", "R1", r#"{"value":"1k"}"#),
        ] {
            let mut top = two_dividers();
            let c = top.components.get_mut(block).unwrap();
            c.own.insert(part.to_owned(), own(values));
            assert!(top.validate().is_err(), "{block} {part} {values}");
            // Never a crash, whatever is asked of it.
            let _ = (
                top.flat(),
                top.open_place("SH1"),
                top.component_at("SH1.R1"),
            );
            let _ = top.copy(&["SH1".into()]);
        }
        let mut top = two_dividers();
        let c = top.components.get_mut("SH1").unwrap();
        c.own.insert(
            "R1".into(),
            OwnValues {
                value: Some(Some("x".repeat(65))),
                ..OwnValues::default()
            },
        );
        assert!(top.validate().is_err());
    }
}
