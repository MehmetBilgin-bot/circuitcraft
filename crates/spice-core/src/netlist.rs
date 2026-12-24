//! Parser for a small, documented subset of the classic Berkeley SPICE netlist
//! format (public, decades-old interchange format). Anything outside the subset
//! is rejected with a "not yet supported" error rather than guessed.
//!
//! Supported cards: title line, `*` comments, `;` trailing comments, `+`
//! continuation, `R C L V I D` elements, linear controlled sources
//! `E n+ n- nc+ nc- gain`, `G n+ n- nc+ nc- gm`, `F n+ n- vctrl gain`,
//! `H n+ n- vctrl r`, `DC`, `PULSE(...)`, `SIN(...)` sources,
//! `.op`, `.tran tstep tstop [tstart [tmax]]`, `.dc src start stop step`,
//! `.options reltol=<value>` (transient step-control tolerance), `IC=` on
//! capacitors and inductors, `.ic v(node)=value ...` and `.tran ... uic`,
//! temperature: `.temp <°C>`, `.options temp=<°C> tnom=<°C>`, resistor
//! `TC1=`/`TC2=`, diode `XTI`/`EG` and `.dc temp start stop step`, diode
//! `RS`, `CJO`/`VJ`/`M`/`FC`, `TT` and breakdown `BV`/`IBV`,
//! `.four freq v(node) v(a,b) i(source) ...` after a `.tran`, `.meas`
//! measurements (see [`crate::measure`]),
//! `.control ... .endc` (skipped), `.end`; hierarchy: `.subckt name
//! port... / .ends [name]` definitions (with local `.model` cards, any
//! order, no parameters) and `X name node... subcircuit` instances,
//! nested up to [`MAX_SUBCKT_DEPTH`] levels and flattened into the
//! circuit with SPICE's `<instance>.<name>` naming; `.include path` and
//! `.lib path section` when the caller reads files (see
//! [`crate::include`]).

use crate::analysis::{AcSpec, AcSweep, DcSweepSpec, IntegrationMethod, TranSpec};
use crate::bjt::{BjtModel, Polarity};
use crate::bsim3::{Bsim3Card, Bsim3Geometry};
use crate::bsim4::{Bsim4Card, Bsim4Geometry, INSTANCE_PARAMS};
use crate::circuit::{
    Circuit, DEFAULT_TEMP_C, DiodeModel, ElementKind, NodeId, Quantity, TempCoeffs,
};
use crate::error::{Result, SpiceError};
use crate::expr::{Expr, Probe};
use crate::fourier::{DEFAULT_HARMONICS, FourierPeriod, FourierSpec, MAX_FOURIER_SIGNALS};
use crate::include::{self, NoFiles, Source};
use crate::mosfet::{Channel, MosGeometry, MosModel};
use crate::noise::NoiseSpec;
use crate::params::{
    self, Budget, FuncDef, ParamDef, Params, assignments, func_def, resolve, substitute,
};
use crate::waveform::Waveform;
use cc_math::units::parse_si;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const MAX_NETLIST_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Directive {
    Op,
    Tran(TranSpec),
    Dc(DcSweepSpec),
    Ac(AcSpec),
    Noise(NoiseSpec),
    /// `.four`, with the period at the end of the deck's `.tran`.
    Fourier(FourierSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Netlist {
    pub title: String,
    /// The flattened circuit: subcircuit instances are expanded, their
    /// nodes and elements named `<instance>.<name>` (`x1.mid`, `x1.r1`).
    pub circuit: Circuit,
    pub analyses: Vec<Directive>,
    /// `.subckt` definitions by (lower-case) name.
    pub subcircuits: BTreeMap<String, Subcircuit>,
    /// Top-level `X` cards, in deck order.
    pub instances: Vec<Instance>,
    /// Model names of the top-level BSIM3 and BSIM4 transistors, by element
    /// name (without the bin number of a binned model).
    pub bsim_models: BTreeMap<String, String>,
    /// The deck's top-level `.param` and `.model` cards and `.subckt`
    /// definitions as one model library (see [`parse_library`]).
    pub library: String,
    /// The deck's `.meas` cards with the `.param` and `.func` cards they
    /// need, in lower case: the end of a measurement script that starts
    /// with the deck's analyses (see [`crate::measure`]). Empty without
    /// `.meas` cards.
    pub measures: String,
}

/// A `.subckt` definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Subcircuit {
    /// Port names (lower case), in order.
    pub ports: Vec<String>,
    /// Parameters of the `.subckt` line (`PARAMS: r=1k`) with their
    /// default expressions, in order.
    pub params: Vec<ParamDef>,
    /// The definition from `.subckt` to `.ends`, one card per line
    /// (continuation lines joined, comments dropped).
    pub text: String,
    /// Body cards with their line numbers (`.model` and `.param` cards
    /// are evaluated per instance and visible only inside it).
    cards: Vec<(usize, String)>,
}

/// A top-level `X` card.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub name: String,
    /// Circuit nodes the ports connect to, in port order.
    pub nodes: Vec<String>,
    pub subcircuit: String,
    /// Parameter values given on the card (`r={2*a}` evaluated), in
    /// card order.
    pub params: Vec<(String, f64)>,
}

fn perr(line: usize, message: impl Into<String>) -> SpiceError {
    SpiceError::Parse {
        line,
        message: message.into(),
    }
}

/// Parses a deck; `.include` and `.lib` cards are refused (see
/// [`parse_with`]).
pub fn parse(text: &str) -> Result<Netlist> {
    parse_with(text, &mut NoFiles)
}

/// Parses a deck whose `.include` and `.lib` files `files` reads (see
/// [`crate::include`]).
pub fn parse_with(text: &str, files: &mut dyn Source) -> Result<Netlist> {
    if text.len() > MAX_NETLIST_BYTES {
        return Err(SpiceError::Limit(format!(
            "netlist larger than {MAX_NETLIST_BYTES} bytes"
        )));
    }
    let expanded = include::expand(text, true, files)?;
    parse_expanded(&expanded.text).map_err(|e| expanded.locate(e))
}

fn parse_expanded(text: &str) -> Result<Netlist> {
    let mut lines = text.lines().enumerate();
    let title = lines
        .next()
        .map(|(_, l)| l.trim().to_owned())
        .unwrap_or_default();
    let cards = join_cards(lines)?;
    let (top, subcircuits) = split_subcircuits(cards)?;
    let mut budget = Budget::default();

    // Top-level `.param` and `.model` cards may appear anywhere and are
    // seen by every level; a definition's own are local to it.
    let globals = resolve(
        &param_defs(&top)?,
        &func_defs(&top)?,
        BTreeMap::new(),
        None,
        &mut budget,
    )?;
    let models = deck_models(&top, &globals, &mut budget)?;
    let mut library = String::new();
    for (_, card) in &top {
        if matches!(head_word(card).as_str(), ".param" | ".model" | ".func") {
            library.push_str(card.trim());
            library.push('\n');
        }
    }
    for def in subcircuits.values() {
        library.push_str(&def.text);
        library.push('\n');
    }
    let scope = Scope::top(&models, &globals);
    let mut expansion = Expansion {
        subcircuits: &subcircuits,
        global_models: &models,
        instances: 0,
        active: Vec::new(),
        budget,
    };

    let mut circuit = Circuit::new();
    let mut analyses = Vec::new();
    let mut options = Options::default();
    let mut temp: Option<f64> = None;
    let mut node_ic: BTreeMap<String, f64> = BTreeMap::new();
    let mut instances = Vec::new();
    let mut bsim_models = BTreeMap::new();
    let measures = measure_cards(&top, &globals)?;
    for (ln, card) in top {
        let raw = card.to_ascii_lowercase();
        let head = head_word(&raw);
        if is_measure(&head) {
            continue;
        }
        if head.starts_with('x') {
            instances.push(expansion.instantiate(ln, &raw, &scope, &mut circuit)?);
            continue;
        }
        if head == ".param" || head == ".model" || head == ".func" {
            continue;
        }
        if behavioural(ln, &raw, &scope, &mut circuit, &mut expansion.budget)? {
            continue;
        }
        let lower = substitute(ln, &raw, &globals, &mut expansion.budget)?;
        let tokens = tokenize(&lower);
        let Some(head) = tokens.first() else { continue };
        if head.starts_with('.') {
            match head.as_str() {
                ".op" => analyses.push(Directive::Op),
                ".tran" => analyses.push(Directive::Tran(parse_tran(ln, &tokens)?)),
                ".dc" => analyses.push(Directive::Dc(parse_dc(ln, &tokens)?)),
                ".ac" => analyses.push(Directive::Ac(parse_ac(ln, &tokens)?)),
                ".noise" => analyses.push(Directive::Noise(parse_noise(ln, &lower)?)),
                ".four" => analyses.push(Directive::Fourier(parse_four(ln, &lower)?)),
                ".ic" => parse_ic(ln, &lower, &mut node_ic)?,
                ".options" | ".option" | ".opt" => parse_options(ln, &tokens, &mut options)?,
                ".temp" => match tokens.get(1..).unwrap_or(&[]) {
                    [t] => temp = Some(value(ln, t)?),
                    [] => return Err(perr(ln, ".temp needs a temperature in °C")),
                    _ => {
                        return Err(perr(
                            ln,
                            "not yet supported: several .temp values (use .dc temp to sweep)",
                        ));
                    }
                },
                other => return Err(perr(ln, format!("not yet supported: directive {other}"))),
            }
            continue;
        }
        parse_element(ln, &tokens, &scope, &mut circuit)?;
        if let Some(m) = tokens.get(5)
            && matches!(
                circuit.elements().last(),
                Some(e) if matches!(
                    e.kind,
                    ElementKind::Bsim3 { .. } | ElementKind::Bsim4 { .. }
                )
            )
        {
            bsim_models.insert(head.clone(), m.clone());
        }
    }
    // `.temp` wins over `.options temp=`; both apply wherever they stand.
    if let Some(t) = temp.or(options.temp) {
        circuit.set_temperature(t)?;
    }
    if let Some(t) = options.tnom {
        circuit.set_nominal_temperature(t)?;
    }
    settle_analyses(&mut analyses, &options, &node_ic);
    if analyses.iter().any(
        |a| matches!(a, Directive::Fourier(f) if matches!(f.period, FourierPeriod::Settled { .. })),
    ) {
        return Err(SpiceError::InvalidCircuit(
            ".four needs a .tran card: it analyses the last period of the transient".into(),
        ));
    }
    Ok(Netlist {
        title,
        circuit,
        analyses,
        subcircuits,
        instances,
        bsim_models,
        library,
        measures,
    })
}

/// Gives the transients the deck's `.options` and `.ic` values, which
/// apply wherever they stand, and every `.four` the period at the end of
/// the deck's transient. Without a `.tran` a `.four` keeps waiting for the
/// steady state.
pub(crate) fn settle_analyses(
    analyses: &mut [Directive],
    options: &Options,
    node_ic: &BTreeMap<String, f64>,
) {
    for a in analyses.iter_mut() {
        if let Directive::Tran(t) = a {
            if options.reltol.is_some() {
                t.reltol = options.reltol;
            }
            t.ic.clone_from(node_ic);
        }
    }
    let tran = analyses.iter().find_map(|a| match a {
        Directive::Tran(t) => Some(t.clone()),
        _ => None,
    });
    for a in analyses {
        if let (Directive::Fourier(f), Some(t)) = (a, &tran) {
            f.period = FourierPeriod::EndingAt(t.tstop);
            f.reltol = t.reltol;
            f.uic = t.uic;
            f.ic.clone_from(&t.ic);
        }
    }
}

/// Whether a card starting with `head` (lower case) is a measurement.
pub(crate) fn is_measure(head: &str) -> bool {
    matches!(head, ".meas" | ".measure")
}

/// The `.meas` cards of a deck for [`Netlist::measures`], with the values
/// of the parameters and the user functions they name.
fn measure_cards(top: &[Card], globals: &Params<'_>) -> Result<String> {
    let mut cards = String::new();
    for (_, card) in top {
        if is_measure(&head_word(card)) {
            cards.push_str(&card.to_ascii_lowercase());
            cards.push('\n');
        }
    }
    if cards.is_empty() {
        return Ok(cards);
    }
    let mut needs = String::new();
    let funcs = func_defs(top)?;
    for f in &funcs {
        needs.push_str(&format!(
            ".func {}({}) {{{}}}\n",
            f.name,
            f.args.join(","),
            f.body
        ));
    }
    let mut named = std::collections::BTreeSet::new();
    for word in cards
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .chain(needs.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')))
    {
        named.insert(word);
    }
    let mut out = String::new();
    for name in named {
        if let Some(v) = globals.get(name) {
            out.push_str(&format!(".param {name}={v:e}\n"));
        }
    }
    out.push_str(&needs);
    out.push_str(&cards);
    // A card that does not read is an error of the deck, in its line.
    let first = top
        .iter()
        .find(|(_, c)| is_measure(&head_word(c)))
        .map_or(0, |(ln, _)| *ln);
    let lines_before = out.lines().count() - cards.lines().count();
    let lines: Vec<usize> = top
        .iter()
        .filter(|(_, c)| is_measure(&head_word(c)))
        .map(|(ln, _)| *ln)
        .collect();
    crate::measure::parse(&out).map_err(|e| match e {
        SpiceError::Parse { line, message } => {
            let k = line.checked_sub(lines_before + 1);
            let line = k.and_then(|k| lines.get(k)).copied().unwrap_or(first);
            SpiceError::Parse { line, message }
        }
        other => other,
    })?;
    Ok(out)
}

/// A model library: `.subckt` definitions and `.model` cards, as in a
/// vendor model file (no title line, no other cards). Each definition
/// sees its own `.model` cards first, then the library's.
#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    pub subcircuits: BTreeMap<String, Subcircuit>,
    models: BTreeMap<String, Model>,
    params: Params<'static>,
}

/// Parses a model library (see [`Library`]); `.include` and `.lib` cards
/// are refused.
pub fn parse_library(text: &str) -> Result<Library> {
    if text.len() > MAX_NETLIST_BYTES {
        return Err(SpiceError::Limit(format!(
            "model library larger than {MAX_NETLIST_BYTES} bytes"
        )));
    }
    let expanded = include::expand(text, false, &mut NoFiles)?;
    library_cards(&expanded.text).map_err(|e| expanded.locate(e))
}

fn library_cards(text: &str) -> Result<Library> {
    let cards = join_cards(text.lines().enumerate())?;
    let (top, subcircuits) = split_subcircuits(cards)?;
    if let Some((ln, _)) = top
        .iter()
        .find(|(_, c)| !matches!(head_word(c).as_str(), ".model" | ".param" | ".func"))
    {
        return Err(perr(
            *ln,
            "a model library holds only .subckt definitions, .model, .param and .func cards",
        ));
    }
    let mut budget = Budget::default();
    let params = resolve(
        &param_defs(&top)?,
        &func_defs(&top)?,
        BTreeMap::new(),
        None,
        &mut budget,
    )?;
    let models = deck_models(&top, &params, &mut budget)?;
    Ok(Library {
        subcircuits,
        models,
        params,
    })
}

/// The part of model library `text` that subcircuit `name` can use: its
/// definition and the definitions it instantiates, the `.model` cards
/// their cards mention, and every `.param` and `.func` card. Mentions are
/// found by word, so this keeps too much rather than too little; a vendor
/// library of many parts shrinks to the one a block uses.
pub fn library_for(text: &str, name: &str) -> Result<String> {
    let cards = join_cards(text.lines().enumerate())?;
    let (top, subcircuits) = split_subcircuits(cards)?;
    let mut words: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut used: Vec<&str> = Vec::new();
    let mut queue = vec![name.to_ascii_lowercase()];
    while let Some(next) = queue.pop() {
        let Some((key, def)) = subcircuits.get_key_value(&next) else {
            continue;
        };
        if used.contains(&key.as_str()) {
            continue;
        }
        used.push(key);
        for w in tokenize(&def.text.to_ascii_lowercase()) {
            if subcircuits.contains_key(&w) && !used.contains(&w.as_str()) {
                queue.push(w.clone());
            }
            words.insert(w);
        }
    }
    let mut out = String::new();
    for (_, card) in &top {
        let lower = card.to_ascii_lowercase();
        let keep = match head_word(&lower).as_str() {
            ".param" | ".func" => true,
            ".model" => tokenize(&lower).get(1).is_some_and(|m| words.contains(m)),
            _ => false,
        };
        if keep {
            out.push_str(card.trim());
            out.push('\n');
        }
    }
    for (key, def) in &subcircuits {
        if used.contains(&key.as_str()) {
            out.push_str(&def.text);
            out.push('\n');
        }
    }
    Ok(out)
}

/// An `NMOS`/`PMOS` model of a library (see [`mos_models`]).
#[derive(Debug, Clone, PartialEq)]
pub struct MosModelCards {
    /// Lower-case name; for a binned model (`nch.1`, `nch.2` …) without
    /// the bin number.
    pub name: String,
    pub channel: Channel,
    /// SPICE `LEVEL`: 1, 3, 49 for BSIM3v3 (written as 8 or 49) or 54 for
    /// BSIM4 (written as 14 or 54).
    pub level: u8,
    /// Number of size bins, 0 for a model of one card.
    pub bins: usize,
    /// The model's cards with every `.param` and `.func` card: a model
    /// library of its own.
    pub text: String,
}

/// The top-level `NMOS` and `PMOS` models of model library `text`, by name.
pub fn mos_models(text: &str) -> Result<Vec<MosModelCards>> {
    let models = parse_library(text)?.models;
    let mut found: BTreeMap<&str, MosModelCards> = BTreeMap::new();
    for (key, model) in &models {
        let (channel, level) = match model {
            Model::Mos(m) => (m.channel, m.level),
            Model::Bsim3(card) => (card.channel, 49),
            Model::Bsim4(card) => (card.channel, 54),
            _ => continue,
        };
        // Only BSIM cards select themselves by size.
        let base = bin_of(key).filter(|_| level >= 49);
        let name = base.unwrap_or(key);
        let entry = found.entry(name).or_insert_with(|| MosModelCards {
            name: name.to_owned(),
            channel,
            level,
            bins: 0,
            text: String::new(),
        });
        if (entry.channel, entry.level) != (channel, level) || (base.is_none() && entry.bins > 0) {
            return Err(SpiceError::InvalidCircuit(format!(
                "the bins of MOSFET model {name} are not all of one channel and level"
            )));
        }
        entry.bins += usize::from(base.is_some());
    }
    let (top, _) = split_subcircuits(join_cards(text.lines().enumerate())?)?;
    let mut size = 0;
    for (_, card) in &top {
        // Every model gets the shared cards, which must not multiply a
        // hostile text without limit.
        if size > MAX_NETLIST_BYTES {
            return Err(SpiceError::Limit(format!(
                "MOSFET models of more than {MAX_NETLIST_BYTES} bytes in total"
            )));
        }
        let lower = card.to_ascii_lowercase();
        let wrapped = wrap_card(card);
        if head_word(&lower) == ".model" {
            let tokens = tokenize(&lower);
            let Some(key) = tokens.get(1) else { continue };
            let base = bin_of(key).filter(|b| found.contains_key(b));
            if let Some(m) = found.get_mut(base.unwrap_or(key.as_str())) {
                size += wrapped.len();
                m.text.push_str(&wrapped);
            }
        } else {
            size += wrapped.len() * found.len();
            for m in found.values_mut() {
                m.text.push_str(&wrapped);
            }
        }
    }
    Ok(found.into_values().collect())
}

/// `card` with `+` continuation lines, broken between words, and a final
/// line break.
fn wrap_card(card: &str) -> String {
    let mut out = String::new();
    let mut width = 0;
    for word in card.split_whitespace() {
        if width == 0 {
            width = word.len();
        } else if width + word.len() > 71 {
            out.push_str("\n+ ");
            width = word.len() + 2;
        } else {
            out.push(' ');
            width += word.len() + 1;
        }
        out.push_str(word);
    }
    out.push('\n');
    out
}

/// Lower-case first word of a card.
pub(crate) fn head_word(card: &str) -> String {
    card.split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The definitions of the `.param` cards among `cards`.
pub(crate) fn param_defs(cards: &[Card]) -> Result<Vec<ParamDef>> {
    let mut defs = Vec::new();
    for (ln, card) in cards {
        let lower = card.to_ascii_lowercase();
        if let Some(rest) = lower.trim_start().strip_prefix(".param")
            && rest.starts_with(char::is_whitespace)
        {
            defs.extend(assignments(*ln, rest)?);
        } else if head_word(&lower) == ".param" {
            return Err(perr(*ln, ".param needs `name=value`"));
        }
    }
    Ok(defs)
}

/// The `.func` definitions among `cards`, in card order.
pub(crate) fn func_defs(cards: &[Card]) -> Result<Vec<FuncDef>> {
    let mut defs = Vec::new();
    for (ln, card) in cards {
        let lower = card.to_ascii_lowercase();
        if let Some(rest) = lower.trim_start().strip_prefix(".func")
            && rest.starts_with(char::is_whitespace)
        {
            defs.push(func_def(*ln, rest)?);
        } else if head_word(&lower) == ".func" {
            return Err(perr(*ln, ".func needs `name(args) {body}`"));
        }
    }
    Ok(defs)
}

/// The `.model` cards among `cards`, with `{expr}` values evaluated.
fn deck_models(
    cards: &[Card],
    params: &Params<'_>,
    budget: &mut Budget,
) -> Result<BTreeMap<String, Model>> {
    let mut models = BTreeMap::new();
    for (ln, card) in cards {
        let lower = card.to_ascii_lowercase();
        if head_word(&lower) == ".model" {
            let text = substitute(*ln, &lower, params, budget)?;
            let (name, model) = parse_model(*ln, &text)?;
            models.insert(name, model);
        }
    }
    Ok(models)
}

/// Splits `X name node... sub [PARAMS:] a=1 b={x}` (or a `.subckt` line)
/// into the positional part and the parameter definitions.
fn split_params(ln: usize, lower: &str) -> Result<(&str, Vec<ParamDef>)> {
    let keyword = lower.match_indices("params:").find(|(i, _)| {
        lower
            .get(..*i)
            .is_some_and(|b| b.ends_with(char::is_whitespace))
    });
    if let Some((i, _)) = keyword {
        let after = lower.get(i + "params:".len()..).unwrap_or("");
        return Ok((lower.get(..i).unwrap_or(""), assignments(ln, after)?));
    }
    let Some(eq) = lower.find('=') else {
        return Ok((lower, Vec::new()));
    };
    let before = lower.get(..eq).unwrap_or("").trim_end();
    let start = before.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    Ok((
        lower.get(..start).unwrap_or(""),
        assignments(ln, lower.get(start..).unwrap_or(""))?,
    ))
}

impl Library {
    /// Definitions that no other definition of the library uses: the
    /// parts a library offers (the rest are its building blocks).
    pub fn roots(&self) -> Vec<&str> {
        // A definition that (wrongly) uses itself still counts as a root,
        // so the error comes from expanding it.
        let used: std::collections::BTreeSet<String> = self
            .subcircuits
            .iter()
            .flat_map(|(name, d)| d.cards.iter().map(move |c| (name, c)))
            .filter_map(|(name, (_, card))| {
                let lower = card.to_ascii_lowercase();
                let (positional, _) = split_params(0, &lower).ok()?;
                let t = tokenize(positional);
                let sub = t.last()?;
                (t.first()?.starts_with('x') && sub != name).then(|| sub.clone())
            })
            .collect();
        self.subcircuits
            .keys()
            .filter(|k| !used.contains(*k))
            .map(String::as_str)
            .collect()
    }

    /// Adds instance `instance` of definition `subcircuit` to `circuit`,
    /// its ports connected to `nodes` (circuit node names, in port
    /// order) and its parameters set to `params` (the rest keep their
    /// defaults). Inside nodes and elements are named `<instance>.<name>`.
    pub fn instantiate(
        &self,
        subcircuit: &str,
        instance: &str,
        nodes: &[String],
        params: &[(String, f64)],
        circuit: &mut Circuit,
    ) -> Result<()> {
        let instance = instance.trim().to_ascii_lowercase();
        let subcircuit = subcircuit.trim().to_ascii_lowercase();
        let nodes: Vec<String> = nodes
            .iter()
            .map(|n| n.trim().to_ascii_lowercase())
            .collect();
        let bad = |t: &str| t.is_empty() || t.contains(['=', '{', '}', '\'']);
        if bad(&instance) || bad(&subcircuit) || nodes.iter().any(|n| bad(n)) {
            return Err(SpiceError::InvalidCircuit(
                "subcircuit instance names and nodes must not be empty or contain `=`, braces or quotes"
                    .into(),
            ));
        }
        let params: Vec<(String, f64)> = params
            .iter()
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), *v))
            .collect();
        if let Some((k, v)) = params.iter().find(|(_, v)| !v.is_finite()) {
            return Err(SpiceError::InvalidCircuit(format!(
                "parameter {k} = {v} is not a finite number"
            )));
        }
        let mut expansion = Expansion {
            subcircuits: &self.subcircuits,
            global_models: &self.models,
            instances: 0,
            active: Vec::new(),
            budget: Budget::default(),
        };
        let scope = Scope::top(&self.models, &self.params);
        expansion
            .place(0, &instance, &nodes, &subcircuit, params, &scope, circuit)
            .map(|_| ())
    }

    /// The transistor of `NMOS`/`PMOS` model `model` with the instance
    /// parameters `params` (`w`, `l`, `ad` …, as on an `M` card). A binned
    /// model picks the bin that holds the size.
    pub fn mosfet(
        &self,
        model: &str,
        params: &[(String, f64)],
        gate: NodeId,
        bulk: NodeId,
    ) -> Result<ElementKind> {
        let params: Vec<String> = params.iter().map(|(k, v)| format!("{k}={v:e}")).collect();
        let scope = Scope::top(&self.models, &self.params);
        let model = model.trim().to_ascii_lowercase();
        mosfet(0, &scope, &model, &params, gate, bulk).map_err(|e| match e {
            // There is no deck whose line the message could name.
            SpiceError::Parse { message, .. } => SpiceError::InvalidCircuit(message),
            other => other,
        })
    }
}

/// Joins `+` continuation lines and drops comments (`*` lines, `;` tails).
pub(crate) fn join_cards<'t>(lines: impl Iterator<Item = (usize, &'t str)>) -> Result<Vec<Card>> {
    let mut cards: Vec<Card> = Vec::new();
    for (i, raw) in lines {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            match cards.last_mut() {
                Some((_, prev)) => {
                    prev.push(' ');
                    prev.push_str(rest);
                }
                None => return Err(perr(i + 1, "continuation line without a preceding card")),
            }
        } else {
            cards.push((i + 1, line.to_owned()));
        }
    }
    Ok(cards)
}

/// Lower-case card text split into tokens; parentheses and commas
/// separate tokens like blanks.
pub(crate) fn tokenize(lower: &str) -> Vec<String> {
    lower
        .replace(['(', ')', ','], " ")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Deepest `X` nesting accepted.
pub const MAX_SUBCKT_DEPTH: usize = 32;
/// Most ports of one `.subckt`.
pub const MAX_SUBCKT_PORTS: usize = 256;

/// A card (continuation lines joined) and its first line number.
pub(crate) type Card = (usize, String);

/// Separates `.subckt ... .ends` definitions from the top-level cards,
/// drops `.control ... .endc` blocks and stops at `.end`.
fn split_subcircuits(cards: Vec<Card>) -> Result<(Vec<Card>, BTreeMap<String, Subcircuit>)> {
    let mut top = Vec::new();
    let mut defs: BTreeMap<String, Subcircuit> = BTreeMap::new();
    // Line, name and contents of the definition being read.
    let mut open: Option<(usize, String, Subcircuit)> = None;
    let mut in_control = false;
    for (ln, card) in cards {
        let lower = card.to_ascii_lowercase();
        let head = lower.split_whitespace().next().unwrap_or("").to_owned();
        if in_control {
            in_control = !head.starts_with(".endc");
            continue;
        }
        let Some((start, name, def)) = open.as_mut() else {
            match head.as_str() {
                ".control" => in_control = true,
                ".end" => break,
                ".subckt" => open = Some(subckt_header(ln, &card)?),
                ".ends" => return Err(perr(ln, ".ends without a matching .subckt")),
                _ => top.push((ln, card)),
            }
            continue;
        };
        match head.as_str() {
            ".subckt" => {
                return Err(perr(
                    ln,
                    "not yet supported: a .subckt defined inside another .subckt",
                ));
            }
            ".control" | ".end" => {
                return Err(perr(
                    ln,
                    format!(".subckt {name} (line {start}) is missing its .ends"),
                ));
            }
            ".ends" => {
                if let Some(given) = lower.split_whitespace().nth(1)
                    && given != name
                {
                    return Err(perr(
                        ln,
                        format!(".ends {given} closes .subckt {name} (line {start})"),
                    ));
                }
                def.text.push_str(card.trim());
                let (start, name, def) = (*start, name.clone(), def.clone());
                open = None;
                if defs.contains_key(&name) {
                    return Err(perr(start, format!("subcircuit {name} is defined twice")));
                }
                defs.insert(name, def);
            }
            _ => {
                def.text.push_str(card.trim());
                def.text.push('\n');
                def.cards.push((ln, card));
            }
        }
    }
    if let Some((start, name, _)) = open {
        return Err(perr(start, format!(".subckt {name} is missing its .ends")));
    }
    Ok((top, defs))
}

/// `.subckt name port...`: the definition's name and an empty body.
fn subckt_header(ln: usize, card: &str) -> Result<(usize, String, Subcircuit)> {
    let lower = card.to_ascii_lowercase();
    let (positional, params) = split_params(ln, &lower)?;
    let mut t = positional.split_whitespace().skip(1);
    let Some(name) = t.next() else {
        return Err(perr(ln, ".subckt needs a name and its ports"));
    };
    if name.len() > crate::circuit::MAX_NAME_LEN
        || !name
            .chars()
            .all(|c| c.is_ascii_graphic() && !"=(){}\"'".contains(c))
    {
        return Err(perr(ln, format!("unsupported subcircuit name {name:?}")));
    }
    let mut ports: Vec<String> = Vec::new();
    for p in t {
        if p.contains(['{', '}', '\'', '(', ')']) {
            return Err(perr(ln, format!("unsupported port name {p:?}")));
        }
        if p == "0" || p == "gnd" {
            return Err(perr(ln, "ground (0) cannot be a subcircuit port"));
        }
        if ports.iter().any(|q| q == p) {
            return Err(perr(ln, format!("port {p} is listed twice")));
        }
        if ports.len() >= MAX_SUBCKT_PORTS {
            return Err(SpiceError::Limit(format!(
                "subcircuit with more than {MAX_SUBCKT_PORTS} ports"
            )));
        }
        ports.push(p.to_owned());
    }
    if let Some(dup) = params
        .iter()
        .enumerate()
        .find(|(i, p)| params.iter().take(*i).any(|q| q.name == p.name))
    {
        return Err(perr(
            ln,
            format!("parameter {} is listed twice", dup.1.name),
        ));
    }
    let text = format!("{}\n", card.trim());
    Ok((
        ln,
        name.to_owned(),
        Subcircuit {
            ports,
            params,
            text,
            cards: Vec::new(),
        },
    ))
}

/// How the cards of one level (the deck itself or one expanded `X`
/// instance) name their nodes, elements and models.
struct Scope<'a> {
    /// Instance path (`x1`, `x1.x2`); `None` at top level.
    path: Option<String>,
    /// Port name → node of the enclosing level.
    ports: BTreeMap<String, String>,
    /// The definition's own `.model` cards, searched before `global`.
    local: Option<&'a BTreeMap<String, Model>>,
    global: &'a BTreeMap<String, Model>,
    /// Parameter values visible at this level.
    params: &'a Params<'a>,
}

impl<'a> Scope<'a> {
    fn top(global: &'a BTreeMap<String, Model>, params: &'a Params<'a>) -> Self {
        Self {
            path: None,
            ports: BTreeMap::new(),
            local: None,
            global,
            params,
        }
    }

    /// Circuit node of local node `n`: a port maps to the node it is
    /// connected to, ground stays global, anything else becomes
    /// `<path>.<n>` (the naming SPICE uses for subcircuit nodes).
    fn node(&self, n: &str) -> String {
        match &self.path {
            Some(path) if n != "0" && n != "gnd" => self
                .ports
                .get(n)
                .cloned()
                .unwrap_or_else(|| format!("{path}.{n}")),
            _ => n.to_owned(),
        }
    }

    /// Circuit element name of local element `n`: `<path>.<n>`.
    fn element(&self, n: &str) -> String {
        match &self.path {
            Some(path) => format!("{path}.{n}"),
            None => n.to_owned(),
        }
    }

    fn model(&self, m: &str) -> Option<&Model> {
        self.local
            .and_then(|l| l.get(m))
            .or_else(|| self.global.get(m))
    }

    /// The BSIM card of a binned model (`nch.1`, `nch.2` … each for a
    /// range of sizes) that a transistor of model `m`, size `l` × `w` and
    /// `nf` fingers uses.
    fn binned(&self, m: &str, l: f64, w: f64, nf: f64) -> Option<&Model> {
        let prefix = format!("{m}.");
        [self.local, Some(self.global)]
            .into_iter()
            .flatten()
            .flat_map(|models| models.range(prefix.clone()..))
            .take_while(|(name, _)| name.starts_with(&prefix))
            .find(|(_, model)| match model {
                Model::Bsim3(card) => card.fits(l, w),
                Model::Bsim4(card) => card.fits(l, w / nf),
                _ => false,
            })
            .map(|(_, model)| model)
    }

    /// Whether `m` names a binned model.
    fn has_bins(&self, m: &str) -> bool {
        [self.local, Some(self.global)]
            .into_iter()
            .flatten()
            .flat_map(BTreeMap::keys)
            .any(|name| bin_of(name).is_some_and(|base| base == m))
    }
}

/// The model a bin belongs to: `nch` for `nch.12`.
fn bin_of(name: &str) -> Option<&str> {
    let (base, bin) = name.rsplit_once('.')?;
    (!base.is_empty() && !bin.is_empty() && bin.chars().all(|c| c.is_ascii_digit())).then_some(base)
}

/// Flattens `X` instances into the circuit.
struct Expansion<'a> {
    subcircuits: &'a BTreeMap<String, Subcircuit>,
    global_models: &'a BTreeMap<String, Model>,
    /// Instances expanded so far, bounded like the element count so that a
    /// small deck cannot expand without limit.
    instances: usize,
    /// Definitions being expanded, outermost first (recursion check).
    active: Vec<String>,
    budget: Budget,
}

impl Expansion<'_> {
    /// `X name node... subcircuit [PARAMS:] [p=value...]` (lower case):
    /// adds the definition's elements under the instance path and
    /// returns the instance.
    fn instantiate(
        &mut self,
        ln: usize,
        lower: &str,
        scope: &Scope<'_>,
        circuit: &mut Circuit,
    ) -> Result<Instance> {
        let (positional, assigned) = split_params(ln, lower)?;
        let tokens = tokenize(positional);
        let (Some(name), rest) = (tokens.first(), tokens.get(1..).unwrap_or(&[])) else {
            return Err(perr(ln, "empty subcircuit card"));
        };
        let Some((sub, nodes)) = rest.split_last() else {
            return Err(perr(
                ln,
                "subcircuit card needs `X name node... subcircuit`",
            ));
        };
        if tokens.iter().any(|t| t.contains(['{', '}', '\''])) {
            return Err(perr(
                ln,
                "subcircuit card: only parameter values may be expressions",
            ));
        }
        let mut values = Vec::with_capacity(assigned.len());
        for d in assigned {
            let v = params::eval(d.line, &d.expr, scope.params, &mut self.budget)?;
            values.push((d.name, v));
        }
        self.place(ln, name, nodes, sub, values, scope, circuit)
    }

    /// Expands instance `name` of `sub` with ports on the local nodes
    /// `nodes` and parameter values `values`.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        ln: usize,
        name: &str,
        nodes: &[String],
        sub: &str,
        values: Vec<(String, f64)>,
        scope: &Scope<'_>,
        circuit: &mut Circuit,
    ) -> Result<Instance> {
        let subcircuits = self.subcircuits;
        let Some(def) = subcircuits.get(sub) else {
            return Err(perr(ln, format!("unknown subcircuit {sub:?}")));
        };
        if nodes.len() != def.ports.len() {
            return Err(perr(
                ln,
                format!(
                    "{name} connects {} nodes but subcircuit {sub} has {} ports ({})",
                    nodes.len(),
                    def.ports.len(),
                    def.ports.join(" ")
                ),
            ));
        }
        if self.active.iter().any(|a| a == sub) {
            return Err(perr(ln, format!("subcircuit {sub} contains itself")));
        }
        if self.active.len() >= MAX_SUBCKT_DEPTH {
            return Err(SpiceError::Limit(format!(
                "subcircuits nested deeper than {MAX_SUBCKT_DEPTH} levels"
            )));
        }
        self.instances += 1;
        if self.instances > crate::circuit::MAX_ELEMENTS {
            return Err(SpiceError::Limit(format!(
                "more than {} subcircuit instances",
                crate::circuit::MAX_ELEMENTS
            )));
        }
        let mut fixed = BTreeMap::new();
        for (k, v) in &values {
            if !def.params.iter().any(|p| p.name == *k) {
                let have: Vec<&str> = def.params.iter().map(|p| p.name.as_str()).collect();
                return Err(perr(
                    ln,
                    if have.is_empty() {
                        format!("subcircuit {sub} has no parameters (given {k})")
                    } else {
                        format!(
                            "subcircuit {sub} has no parameter {k} (it has {})",
                            have.join(", ")
                        )
                    },
                ));
            }
            if fixed.insert(k.clone(), *v).is_some() {
                return Err(perr(ln, format!("parameter {k} is given twice")));
            }
        }
        // The instance's parameters: given values, then the definition's
        // defaults and local `.param` cards (which may use them), then
        // whatever the placing level sees.
        let mut defs = def.params.clone();
        defs.extend(param_defs(&def.cards)?);
        let local_params = resolve(
            &defs,
            &func_defs(&def.cards)?,
            fixed,
            Some(scope.params),
            &mut self.budget,
        )?;
        let local_models = deck_models(&def.cards, &local_params, &mut self.budget)?;
        let path = scope.element(name);
        let outer: Vec<String> = nodes.iter().map(|n| scope.node(n)).collect();
        let inner = Scope {
            path: Some(path.clone()),
            ports: def
                .ports
                .iter()
                .cloned()
                .zip(outer.iter().cloned())
                .collect(),
            local: Some(&local_models),
            global: self.global_models,
            params: &local_params,
        };
        self.active.push(sub.to_owned());
        let expanded = self.expand_body(def, &inner, circuit);
        self.active.pop();
        expanded?;
        Ok(Instance {
            name: path,
            nodes: outer,
            subcircuit: sub.to_owned(),
            params: values,
        })
    }

    fn expand_body(
        &mut self,
        def: &Subcircuit,
        scope: &Scope<'_>,
        circuit: &mut Circuit,
    ) -> Result<()> {
        for (ln, card) in &def.cards {
            let raw = card.to_ascii_lowercase();
            let head = head_word(&raw);
            if head == ".model" || head == ".param" || head == ".func" {
                continue;
            }
            if head.starts_with('.') {
                return Err(perr(
                    *ln,
                    format!("not yet supported: {head} inside a .subckt"),
                ));
            }
            if head.starts_with('x') {
                self.instantiate(*ln, &raw, scope, circuit)?;
            } else if !behavioural(*ln, &raw, scope, circuit, &mut self.budget)? {
                let lower = substitute(*ln, &raw, scope.params, &mut self.budget)?;
                parse_element(*ln, &tokenize(&lower), scope, circuit)?;
            }
        }
        Ok(())
    }
}
/// Adds a behavioural source to `circuit` if `lower` is one:
/// `B n+ n- V=expr` or `I=expr`, `E n+ n- VALUE=expr` (or `VOL=`),
/// `G n+ n- VALUE=expr` (or `CUR=`). The expression may read `v(a)`,
/// `v(a, b)`, `i(vname)`, `time`, `temper` and the parameters and user
/// functions of `scope`; braces and quotes in it group like parentheses.
fn behavioural(
    ln: usize,
    lower: &str,
    scope: &Scope<'_>,
    circuit: &mut Circuit,
    budget: &mut Budget,
) -> Result<bool> {
    let mut rest = lower.trim_start();
    let mut words = Vec::with_capacity(3);
    for _ in 0..3 {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (w, r) = rest.split_at(end);
        words.push(w);
        rest = r.trim_start();
    }
    let (name, pos, neg) = match words.as_slice() {
        [n, p, m] if !p.is_empty() && !m.is_empty() => (*n, *p, *m),
        [n, ..] if n.starts_with('b') => {
            return Err(perr(ln, "B source needs `B name n+ n- V=expr` or `I=expr`"));
        }
        _ => return Ok(false),
    };
    let kw_end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let (kw, after) = rest.split_at(kw_end);
    let text = after.trim_start().strip_prefix('=');
    let current = match (name.chars().next(), kw, text.is_some()) {
        (Some('b'), "v", true) | (Some('e'), "value" | "vol", true) => false,
        (Some('b'), "i", true) | (Some('g'), "value" | "cur", true) => true,
        (Some('b'), _, _) => {
            return Err(perr(ln, "B source needs `V=expr` or `I=expr`"));
        }
        _ => return Ok(false),
    };
    let text = text.unwrap_or("");
    let kind = behavioural_kind(
        current,
        text,
        &|n| scope.params.func(n),
        &|n| scope.params.get(n),
        &mut |n| circuit.node(&scope.node(n)).map_err(|e| e.to_string()),
        &|c| scope.element(own_name(c)),
        budget,
    )
    .map_err(|e| match e {
        Failure::Limit(e) => e,
        Failure::Message(m) => perr(ln, m),
    })?;
    circuit
        .add_between(
            &scope.element(own_name(name)),
            kind,
            &scope.node(pos),
            &scope.node(neg),
        )
        .map_err(|e| perr(ln, e.to_string()))?;
    Ok(true)
}

/// Why [`behavioural_kind`] failed: a budget limit, or a message.
enum Failure {
    Limit(SpiceError),
    Message(String),
}

impl From<String> for Failure {
    fn from(m: String) -> Self {
        Self::Message(m)
    }
}

/// The element of a behavioural expression `text` (what follows `V=` or
/// `I=`): braces and quotes group like parentheses, user functions
/// `funcs` are expanded, parameters `params` become numbers, `node`
/// names circuit nodes and `element` the elements `i()` reads.
#[allow(clippy::too_many_arguments)]
fn behavioural_kind(
    current: bool,
    text: &str,
    funcs: &dyn Fn(&str) -> Option<crate::expr::UserFunc>,
    params: &dyn Fn(&str) -> Option<f64>,
    node: &mut dyn FnMut(&str) -> std::result::Result<crate::NodeId, String>,
    element: &dyn Fn(&str) -> String,
    budget: &mut Budget,
) -> std::result::Result<ElementKind, Failure> {
    // `{a}` and `'a'` group like `(a)`.
    let mut grouped = String::with_capacity(text.len());
    let mut quoted = false;
    for c in text.chars() {
        grouped.push(match c {
            '{' => '(',
            '}' => ')',
            '\'' => {
                quoted = !quoted;
                if quoted { '(' } else { ')' }
            }
            c => c,
        });
    }
    if quoted {
        return Err("an expression is not closed (odd `'`)".to_owned().into());
    }
    budget.spend(&grouped).map_err(Failure::Limit)?;
    let (expr, probes) = Expr::parse_behavioural(&grouped, funcs)?;
    budget.spend_terms(expr.size()).map_err(Failure::Limit)?;
    let expr = expr.bind(&|n| match n {
        "time" | "temper" => None,
        _ => params(n),
    });
    let mut inputs = Vec::with_capacity(probes.len());
    for p in probes {
        inputs.push(match p {
            Probe::Voltage(a, b) => Quantity::Voltage(
                node(&a)?,
                match b {
                    Some(b) => node(&b)?,
                    None => crate::NodeId::GROUND,
                },
            ),
            Probe::Current(c) => Quantity::Current(element(&c)),
        });
    }
    let kind = ElementKind::Behavioural {
        current,
        expr,
        inputs,
    };
    kind.validate()?;
    Ok(kind)
}

/// A schematic behavioural source: the element for expression `text`
/// (no parameters or user functions; `v()` names nets of `circuit`,
/// `i()` its elements).
pub fn behavioural_element(
    circuit: &mut Circuit,
    current: bool,
    text: &str,
) -> std::result::Result<ElementKind, String> {
    behavioural_element_in(circuit, current, text, &str::to_owned, &str::to_owned)
}

/// [`behavioural_element`] where `net` and `element` give the full names
/// behind the (lower-case) ones in the expression, e.g. those local to a
/// sheet.
pub fn behavioural_element_in(
    circuit: &mut Circuit,
    current: bool,
    text: &str,
    net: &dyn Fn(&str) -> String,
    element: &dyn Fn(&str) -> String,
) -> std::result::Result<ElementKind, String> {
    behavioural_kind(
        current,
        &text.to_ascii_lowercase(),
        &|_| None,
        &|_| None,
        &mut |n| circuit.node(&net(n.trim())).map_err(|e| e.to_string()),
        &|c| element(c.trim()).to_ascii_lowercase(),
        &mut Budget::default(),
    )
    .map_err(|e| match e {
        Failure::Limit(e) => e.to_string(),
        Failure::Message(m) => m,
    })
}

/// Checks a schematic behavioural expression without a circuit.
pub fn check_behavioural(text: &str) -> std::result::Result<(), String> {
    behavioural_element(&mut Circuit::new(), false, text).map(|_| ())
}

/// The expression of a behavioural element as text, with `v(net)`,
/// `v(a,b)` and `i(name)` written by name (as a `B` card or a schematic
/// part holds it).
pub fn behavioural_text(circuit: &Circuit, kind: &ElementKind) -> Option<String> {
    let node = |id: crate::NodeId| circuit.node_name(id).unwrap_or("0").to_owned();
    behavioural_text_with(kind, &node, &|c| c.to_owned())
}

/// [`behavioural_text`] with each node named by `node` and each
/// controlling element by `current` (an importer's names for them).
pub fn behavioural_text_with(
    kind: &ElementKind,
    node: &dyn Fn(crate::NodeId) -> String,
    current: &dyn Fn(&str) -> String,
) -> Option<String> {
    let ElementKind::Behavioural { expr, inputs, .. } = kind else {
        return None;
    };
    let probe = |k: usize| match inputs.get(k) {
        Some(Quantity::Voltage(a, b)) if b.0 == 0 => format!("v({})", node(*a)),
        Some(Quantity::Voltage(a, b)) => format!("v({},{})", node(*a), node(*b)),
        Some(Quantity::Current(c)) => format!("i({})", current(c)),
        None => "0".to_owned(),
    };
    Some(expr.to_text(&probe))
}

/// `POLY(n)` controls and coefficients of an `E`/`G` (`n` node pairs) or
/// `F`/`H` (`n` source names) card, as a behavioural source.
fn poly(
    ln: usize,
    current: bool,
    by_current: bool,
    rest: &[String],
    scope: &Scope<'_>,
    circuit: &mut Circuit,
) -> Result<ElementKind> {
    let dims = match rest.get(1).map(|d| value(ln, d)) {
        Some(Ok(d)) if d >= 1.0 && d <= crate::expr::MAX_PROBES as f64 && d.fract() == 0.0 => {
            d as usize
        }
        _ => {
            return Err(perr(
                ln,
                format!(
                    "POLY(n) needs a whole number of controls from 1 to {}",
                    crate::expr::MAX_PROBES
                ),
            ));
        }
    };
    let width = if by_current { dims } else { 2 * dims };
    let controls = rest.get(2..2 + width).unwrap_or(&[]);
    let coefficients = rest.get(2 + width..).unwrap_or(&[]);
    if controls.len() < width || coefficients.is_empty() {
        return Err(perr(
            ln,
            if by_current {
                format!("POLY({dims}) needs {dims} source names and at least one coefficient")
            } else {
                format!("POLY({dims}) needs {dims} node pairs and at least one coefficient")
            },
        ));
    }
    if coefficients.len() > MAX_POLY_COEFFICIENTS {
        return Err(perr(
            ln,
            format!("POLY has more than {MAX_POLY_COEFFICIENTS} coefficients"),
        ));
    }
    if coefficients.iter().any(|c| c.contains('=')) {
        return Err(perr(ln, "not yet supported: POLY initial conditions (IC=)"));
    }
    let coefficients = coefficients
        .iter()
        .map(|c| value(ln, c))
        .collect::<Result<Vec<_>>>()?;
    let inputs = if by_current {
        controls
            .iter()
            .map(|c| Quantity::Current(scope.element(own_name(c))))
            .collect()
    } else {
        let mut inputs = Vec::with_capacity(dims);
        for pair in controls.chunks(2) {
            let mut ids = Vec::with_capacity(2);
            for n in pair {
                ids.push(
                    circuit
                        .node(&scope.node(n))
                        .map_err(|e| perr(ln, e.to_string()))?,
                );
            }
            if let [a, b] = ids.as_slice() {
                inputs.push(Quantity::Voltage(*a, *b));
            }
        }
        inputs
    };
    Ok(ElementKind::Behavioural {
        current,
        expr: Expr::polynomial(dims, &coefficients),
        inputs,
    })
}

/// Most coefficients of one `POLY` source.
pub const MAX_POLY_COEFFICIENTS: usize = 1024;

/// Adds the element of one card (not `X`) to `circuit`, naming its nodes
/// and itself through `scope`.
fn parse_element(
    ln: usize,
    tokens: &[String],
    scope: &Scope<'_>,
    circuit: &mut Circuit,
) -> Result<()> {
    let (name, pos, mut neg) = match (tokens.first(), tokens.get(1), tokens.get(2)) {
        (Some(n), Some(p), Some(m)) => (n.as_str(), p.as_str(), m.as_str()),
        _ => return Err(perr(ln, "element card needs a name and two nodes")),
    };
    let rest = tokens.get(3..).unwrap_or(&[]);
    let mut ac = None;
    let mut ic = None;
    let mut tc = None;
    let kind = match name.chars().next() {
        Some('r') => {
            let (ohms, coeffs) = resistor_value(ln, rest)?;
            tc = coeffs;
            ElementKind::Resistor { ohms }
        }
        Some('c') => {
            let (v, i) = value_with_ic(ln, rest)?;
            ic = i;
            ElementKind::Capacitor { farads: v }
        }
        Some('l') => {
            let (v, i) = value_with_ic(ln, rest)?;
            ic = i;
            ElementKind::Inductor { henries: v }
        }
        Some('v') | Some('i') => {
            let (wave, excitation) = parse_source(ln, rest)?;
            ac = excitation;
            if name.starts_with('v') {
                ElementKind::VoltageSource { wave }
            } else {
                ElementKind::CurrentSource { wave }
            }
        }
        Some(c @ ('e' | 'g' | 'f' | 'h')) if rest.first().is_some_and(|t| t == "poly") => poly(
            ln,
            matches!(c, 'g' | 'f'),
            matches!(c, 'f' | 'h'),
            rest,
            scope,
            circuit,
        )?,
        Some('e') | Some('g') => {
            let (cp, cn, k) = match rest {
                [cp, cn, k] => (cp, cn, value(ln, k)?),
                _ => {
                    return Err(perr(
                        ln,
                        "not yet supported: E/G form other than `n+ n- nc+ nc- gain`",
                    ));
                }
            };
            let ctrl = (
                circuit
                    .node(&scope.node(cp))
                    .map_err(|e| perr(ln, e.to_string()))?,
                circuit
                    .node(&scope.node(cn))
                    .map_err(|e| perr(ln, e.to_string()))?,
            );
            if name.starts_with('e') {
                ElementKind::Vcvs { gain: k, ctrl }
            } else {
                ElementKind::Vccs { gm: k, ctrl }
            }
        }
        Some('f') | Some('h') => {
            let (src, k) = match rest {
                [src, k] => (scope.element(own_name(src)), value(ln, k)?),
                _ => {
                    return Err(perr(
                        ln,
                        "not yet supported: F/H form other than `n+ n- vctrl gain`",
                    ));
                }
            };
            if name.starts_with('f') {
                ElementKind::Cccs { gain: k, ctrl: src }
            } else {
                ElementKind::Ccvs { r: k, ctrl: src }
            }
        }
        Some('d') => {
            let model = match rest {
                [m] => match scope.model(m) {
                    Some(Model::Diode(d)) => *d,
                    Some(_) => {
                        return Err(perr(ln, format!("model {m:?} is not a diode model")));
                    }
                    None => return Err(perr(ln, format!("unknown diode model {m:?}"))),
                },
                [] => return Err(perr(ln, "diode card needs a model name")),
                _ => {
                    return Err(perr(
                        ln,
                        "not yet supported: diode area/instance parameters",
                    ));
                }
            };
            ElementKind::Diode { model }
        }
        // `Q collector base emitter model`: the base is `neg` here.
        Some('q') => {
            let base = circuit
                .node(&scope.node(neg))
                .map_err(|e| perr(ln, e.to_string()))?;
            let (emitter, m) = match rest {
                [e, m] => (e.as_str(), m),
                [_, second, ..] if scope.model(second).is_some() => {
                    return Err(perr(
                        ln,
                        "not yet supported: transistor area/instance parameters",
                    ));
                }
                [_, _, ..] => {
                    return Err(perr(ln, "not yet supported: transistor substrate node"));
                }
                _ => return Err(perr(ln, "transistor card needs `Q c b e model`")),
            };
            let model = match scope.model(m) {
                Some(Model::Bjt(b)) => *b,
                Some(_) => {
                    return Err(perr(ln, format!("model {m:?} is not an NPN/PNP model")));
                }
                None => return Err(perr(ln, format!("unknown transistor model {m:?}"))),
            };
            neg = emitter;
            ElementKind::Bjt { model, base }
        }
        // `M drain gate source bulk model [L=..] [W=..] [AD=..] [AS=..]`:
        // the gate is `neg` here.
        Some('m') => {
            let gate = circuit
                .node(&scope.node(neg))
                .map_err(|e| perr(ln, e.to_string()))?;
            let (source, bulk, m, params) = match rest {
                [s, b, m, params @ ..] => (s.as_str(), b, m, params),
                _ => return Err(perr(ln, "MOSFET card needs `M d g s b model`")),
            };
            let bulk = circuit
                .node(&scope.node(bulk))
                .map_err(|e| perr(ln, e.to_string()))?;
            neg = source;
            mosfet(ln, scope, m, params, gate, bulk)?
        }
        // `S n+ n- nc+ nc- model [ON|OFF]`, `W n+ n- vctrl model [ON|OFF]`.
        Some(c @ ('s' | 'w')) => {
            let by_current = c == 'w';
            let usage = if by_current {
                "switch card needs `W n+ n- vctrl model [ON|OFF]`"
            } else {
                "switch card needs `S n+ n- nc+ nc- model [ON|OFF]`"
            };
            let (ctrl, tail) = rest.split_at(rest.len().min(if by_current { 1 } else { 2 }));
            let (m, on) = match tail {
                [m] => (m, false),
                [m, f] if f == "off" => (m, false),
                [m, f] if f == "on" => (m, true),
                [_, f] => {
                    return Err(perr(ln, format!("not yet supported: switch flag {f:?}")));
                }
                _ => return Err(perr(ln, usage)),
            };
            let model = match (scope.model(m), by_current) {
                (Some(Model::Switch(sw)), false) | (Some(Model::CurrentSwitch(sw)), true) => *sw,
                (Some(_), false) => {
                    return Err(perr(ln, format!("model {m:?} is not an SW model")));
                }
                (Some(_), true) => {
                    return Err(perr(ln, format!("model {m:?} is not a CSW model")));
                }
                (None, _) => return Err(perr(ln, format!("unknown switch model {m:?}"))),
            };
            let mut node = |n: &str| {
                circuit
                    .node(&scope.node(n))
                    .map_err(|e| perr(ln, e.to_string()))
            };
            let control = match ctrl {
                [src] => crate::SwitchControl::Current(scope.element(own_name(src))),
                [cp, cn] => crate::SwitchControl::Voltage(node(cp)?, node(cn)?),
                _ => return Err(perr(ln, usage)),
            };
            ElementKind::Switch { model, control, on }
        }
        _ => {
            return Err(perr(
                ln,
                format!("not yet supported: element type of {name:?}"),
            ));
        }
    };
    let full = scope.element(own_name(name));
    circuit
        .add_between(&full, kind, &scope.node(pos), &scope.node(neg))
        .map_err(|e| perr(ln, e.to_string()))?;
    if let Some((mag, phase)) = ac {
        circuit
            .set_ac(&full, mag, phase)
            .map_err(|e| perr(ln, e.to_string()))?;
    }
    if let Some(v) = ic {
        circuit
            .set_ic(&full, v)
            .map_err(|e| perr(ln, e.to_string()))?;
    }
    if let Some(c) = tc {
        circuit
            .set_tc(&full, c.tc1, c.tc2)
            .map_err(|e| perr(ln, e.to_string()))?;
    }
    Ok(())
}

/// The transistor of model `m` with the instance parameters `params`.
fn mosfet(
    ln: usize,
    scope: &Scope<'_>,
    m: &str,
    params: &[String],
    gate: NodeId,
    bulk: NodeId,
) -> Result<ElementKind> {
    let sized = match scope.model(m) {
        None if scope.has_bins(m) => {
            let given = instance_params(ln, params)?;
            let of = |name: &str, default: f64| {
                let found = given.iter().rev().find(|(k, _)| k == name);
                found.map_or(default, |(_, v)| *v)
            };
            let d = Bsim4Geometry::DEFAULT;
            scope.binned(m, of("l", d.l), of("w", d.w), of("nf", d.nf))
        }
        found => found,
    };
    Ok(match sized {
        Some(Model::Mos(model)) => ElementKind::Mosfet {
            model: *model,
            geometry: mos_geometry(ln, params)?,
            gate,
            bulk,
        },
        Some(Model::Bsim3(card)) => ElementKind::Bsim3 {
            card: Arc::clone(card),
            geometry: bsim3_geometry(ln, params)?,
            gate,
            bulk,
            device: None,
        },
        Some(Model::Bsim4(card)) => {
            let mut geometry = Bsim4Geometry::DEFAULT;
            for (key, v) in instance_params(ln, params)? {
                if !geometry.set(&key, v) {
                    return Err(unknown_instance_param(ln, &format!("{key}={v}")));
                }
            }
            ElementKind::Bsim4 {
                card: Arc::clone(card),
                geometry,
                gate,
                bulk,
                device: None,
            }
        }
        Some(_) => {
            return Err(perr(ln, format!("model {m:?} is not an NMOS/PMOS model")));
        }
        None if scope.has_bins(m) => {
            return Err(perr(
                ln,
                format!("no size range of the binned MOSFET model {m:?} holds this L and W"),
            ));
        }
        None => return Err(perr(ln, format!("unknown MOSFET model {m:?}"))),
    })
}

/// Supported `.options` keys; the last value of each wins.
#[derive(Debug, Default)]
pub(crate) struct Options {
    /// Transient step-control tolerance.
    pub(crate) reltol: Option<f64>,
    /// Circuit temperature (°C).
    pub(crate) temp: Option<f64>,
    /// Nominal temperature (°C) of the device parameters.
    pub(crate) tnom: Option<f64>,
}

/// `.options key=value ...` with the keys of [`Options`].
pub(crate) fn parse_options(ln: usize, tokens: &[String], out: &mut Options) -> Result<()> {
    // Accept `reltol=1e-4` as well as `reltol = 1e-4`.
    let joined = tokens
        .get(1..)
        .unwrap_or(&[])
        .join(" ")
        .replace(" =", "=")
        .replace("= ", "=");
    for item in joined.split_whitespace() {
        let (key, v) = item
            .split_once('=')
            .ok_or_else(|| perr(ln, format!("not yet supported: .options flag {item}")))?;
        match key {
            "reltol" => {
                let r = value(ln, v)?;
                if !(1e-9..=0.1).contains(&r) {
                    return Err(perr(ln, format!("reltol {r:e} outside 1e-9..=0.1")));
                }
                out.reltol = Some(r);
            }
            "temp" => out.temp = Some(value(ln, v)?),
            "tnom" => out.tnom = Some(value(ln, v)?),
            other => return Err(perr(ln, format!("not yet supported: .options {other}"))),
        }
    }
    Ok(())
}

/// `value [TC1=x] [TC2=y]` of a resistor card (whitespace around `=`
/// allowed).
fn resistor_value(ln: usize, rest: &[String]) -> Result<(f64, Option<TempCoeffs>)> {
    let Some((first, extra)) = rest.split_first() else {
        return Err(perr(ln, "missing value"));
    };
    let ohms = value(ln, first)?;
    let joined = extra.join(" ").replace(" =", "=").replace("= ", "=");
    let mut tc: Option<TempCoeffs> = None;
    for item in joined.split_whitespace() {
        let (key, v) = item.split_once('=').ok_or_else(|| {
            perr(
                ln,
                format!("not yet supported: resistor parameter {item:?}"),
            )
        })?;
        let v = value(ln, v)?;
        let c = tc.get_or_insert(TempCoeffs { tc1: 0.0, tc2: 0.0 });
        match key {
            "tc1" => c.tc1 = v,
            "tc2" => c.tc2 = v,
            other => {
                return Err(perr(
                    ln,
                    format!("not yet supported: resistor parameter {other}"),
                ));
            }
        }
    }
    Ok((ohms, tc))
}

fn value(ln: usize, tok: &str) -> Result<f64> {
    parse_si(tok).map_err(|e| perr(ln, e.to_string()))
}

/// `value [IC=x]` of a capacitor or inductor card.
fn value_with_ic(ln: usize, rest: &[String]) -> Result<(f64, Option<f64>)> {
    let Some((first, extra)) = rest.split_first() else {
        return Err(perr(ln, "missing value"));
    };
    let v = value(ln, first)?;
    let joined = extra.join("").replace(' ', "");
    if joined.is_empty() {
        return Ok((v, None));
    }
    match joined.strip_prefix("ic=") {
        Some(x) => Ok((v, Some(value(ln, x)?))),
        None => Err(perr(ln, "not yet supported: element model parameters")),
    }
}

/// `.ic v(node)=value ...` (whitespace around `(`, `)` and `=` allowed).
pub(crate) fn parse_ic(ln: usize, lower: &str, out: &mut BTreeMap<String, f64>) -> Result<()> {
    // Drop whitespace next to `(`, `)` and `=` so each entry is one word
    // (the space after `)` separates entries and stays).
    let mut squeezed = lower.get(3..).unwrap_or("").to_owned();
    loop {
        let next = squeezed
            .replace(" =", "=")
            .replace("= ", "=")
            .replace(" (", "(")
            .replace("( ", "(")
            .replace(" )", ")");
        if next == squeezed {
            break;
        }
        squeezed = next;
    }
    for item in squeezed.split_whitespace() {
        let parsed = item
            .strip_prefix("v(")
            .and_then(|r| r.split_once(")="))
            .filter(|(node, _)| !node.is_empty() && !node.contains(['(', ')', '=']));
        let Some((node, v)) = parsed else {
            return Err(perr(
                ln,
                format!("not yet supported: .ic entry {item:?} (use v(node)=value)"),
            ));
        };
        if node.contains(',') {
            return Err(perr(ln, "not yet supported: differential .ic"));
        }
        out.insert(node.to_owned(), value(ln, v)?);
    }
    Ok(())
}

fn values(ln: usize, toks: &[String], min: usize, max: usize, what: &str) -> Result<Vec<f64>> {
    if toks.len() < min || toks.len() > max {
        return Err(perr(
            ln,
            format!(
                "{what} expects {min}..={max} parameters, got {}",
                toks.len()
            ),
        ));
    }
    toks.iter().map(|t| value(ln, t)).collect()
}

/// Parses a source specification: any order of `[DC] value`, `AC mag [phase]`,
/// `PULSE(...)`, `SIN(...)`. Returns the time-domain waveform and the optional
/// AC excitation `(magnitude, phase_deg)`.
fn parse_source(ln: usize, toks: &[String]) -> Result<(Waveform, Option<(f64, f64)>)> {
    let is_kw = |t: &str| matches!(t, "dc" | "ac" | "pulse" | "sin");
    let mut dc: Option<f64> = None;
    let mut ac: Option<(f64, f64)> = None;
    let mut func: Option<Waveform> = None;
    let mut i = 0;
    while let Some(tok) = toks.get(i) {
        match tok.as_str() {
            "dc" => {
                let v = toks
                    .get(i + 1)
                    .ok_or_else(|| perr(ln, "DC needs a value"))?;
                dc = Some(value(ln, v)?);
                i += 2;
            }
            "ac" => {
                let mag = toks
                    .get(i + 1)
                    .ok_or_else(|| perr(ln, "AC needs a magnitude"))?;
                let mag = value(ln, mag)?;
                i += 2;
                let mut phase = 0.0;
                if let Some(p) = toks.get(i).filter(|t| !is_kw(t)) {
                    phase = value(ln, p)?;
                    i += 1;
                }
                ac = Some((mag, phase));
            }
            "pulse" | "sin" => {
                let start = i + 1;
                let mut end = start;
                while toks.get(end).is_some_and(|t| !is_kw(t)) {
                    end += 1;
                }
                let args = toks.get(start..end).unwrap_or(&[]);
                let g = |v: &[f64], k: usize| v.get(k).copied().unwrap_or(0.0);
                let w = if tok == "pulse" {
                    let v = values(ln, args, 2, 7, "PULSE")?;
                    Waveform::Pulse {
                        v1: g(&v, 0),
                        v2: g(&v, 1),
                        delay: g(&v, 2),
                        rise: g(&v, 3),
                        fall: g(&v, 4),
                        width: g(&v, 5),
                        period: g(&v, 6),
                    }
                } else {
                    let v = values(ln, args, 3, 5, "SIN")?;
                    Waveform::Sine {
                        offset: g(&v, 0),
                        amplitude: g(&v, 1),
                        freq: g(&v, 2),
                        delay: g(&v, 3),
                        damping: g(&v, 4),
                    }
                };
                if func.replace(w).is_some() {
                    return Err(perr(ln, "source has more than one transient function"));
                }
                i = end;
            }
            other if i == 0 => {
                dc = Some(value(ln, other)?);
                i += 1;
            }
            other => return Err(perr(ln, format!("unexpected source token {other:?}"))),
        }
    }
    let wave = match (func, dc) {
        (Some(_), Some(_)) => {
            return Err(perr(
                ln,
                "not yet supported: DC value combined with a transient function",
            ));
        }
        (Some(w), None) => w,
        (None, Some(v)) => Waveform::dc(v),
        (None, None) if ac.is_some() => Waveform::dc(0.0),
        (None, None) => return Err(perr(ln, "source needs a value")),
    };
    Ok((wave, ac))
}

/// `.model NAME D(IS=.. N=.. XTI=.. EG=.. RS=.. CJO=.. VJ=.. M=.. FC=..
/// TT=.. BV=.. IBV=..)` — only diode models are supported.
fn parse_model(ln: usize, lower: &str) -> Result<(String, Model)> {
    let norm = lower.replace(['(', ')', ','], " ").replace('=', " = ");
    let t: Vec<&str> = norm.split_whitespace().collect();
    let (Some(name), Some(kind)) = (t.get(1), t.get(2)) else {
        return Err(perr(ln, ".model needs a name and a type"));
    };
    let params = t.get(3..).unwrap_or(&[]);
    if params.len() % 3 != 0 {
        return Err(perr(ln, "model parameters must be NAME=VALUE pairs"));
    }
    let mut pairs = Vec::with_capacity(params.len() / 3);
    for chunk in params.chunks(3) {
        let (Some(k), Some(eq), Some(v)) = (chunk.first(), chunk.get(1), chunk.get(2)) else {
            return Err(perr(ln, "model parameters must be NAME=VALUE pairs"));
        };
        if *eq != "=" {
            return Err(perr(ln, "model parameters must be NAME=VALUE pairs"));
        }
        let v = if *k == "version" {
            version_number(ln, v)?
        } else {
            value(ln, v)?
        };
        pairs.push((*k, v));
    }
    let model = match *kind {
        "d" => Model::Diode(diode_model(ln, &pairs)?),
        "npn" | "pnp" => Model::Bjt(bjt_model(ln, kind, &pairs)?),
        "nmos" | "pmos" if pairs.contains(&("level", 8.0)) || pairs.contains(&("level", 49.0)) => {
            Model::Bsim3(Arc::new(bsim3_card(ln, kind, &pairs)?))
        }
        "nmos" | "pmos" if pairs.contains(&("level", 14.0)) || pairs.contains(&("level", 54.0)) => {
            Model::Bsim4(Arc::new(bsim4_card(ln, kind, &pairs)?))
        }
        "nmos" | "pmos" => Model::Mos(mos_model(ln, kind, &pairs)?),
        "sw" => Model::Switch(switch_model(ln, ["vt", "vh"], &pairs)?),
        "csw" => Model::CurrentSwitch(switch_model(ln, ["it", "ih"], &pairs)?),
        _ => return Err(perr(ln, format!("not yet supported: model type {kind:?}"))),
    };
    Ok(((*name).to_owned(), model))
}

/// A parsed `.model` card.
#[derive(Debug, Clone, PartialEq)]
enum Model {
    Diode(DiodeModel),
    Bjt(BjtModel),
    Mos(MosModel),
    /// `NMOS`/`PMOS` with `LEVEL=8` or `LEVEL=49`.
    Bsim3(Arc<Bsim3Card>),
    /// `NMOS`/`PMOS` with `LEVEL=14` or `LEVEL=54`.
    Bsim4(Arc<Bsim4Card>),
    /// `SW`: voltage-controlled switch.
    Switch(crate::SwitchModel),
    /// `CSW`: current-controlled switch.
    CurrentSwitch(crate::SwitchModel),
}

/// `SW(VT VH RON ROFF)` / `CSW(IT IH RON ROFF)`: `names` are the threshold
/// and hysteresis keys.
fn switch_model(
    ln: usize,
    [vt, vh]: [&str; 2],
    pairs: &[(&str, f64)],
) -> Result<crate::SwitchModel> {
    let mut m = crate::SwitchModel::DEFAULT;
    for &(k, v) in pairs {
        match k {
            k if k == vt => m.vt = v,
            k if k == vh => {
                if v < 0.0 {
                    return Err(perr(ln, "not yet supported: negative switch hysteresis"));
                }
                m.vh = v;
            }
            "ron" => m.ron = v,
            "roff" => m.roff = v,
            other => {
                return Err(perr(
                    ln,
                    format!("not yet supported: switch model parameter {other}"),
                ));
            }
        }
    }
    Ok(m)
}

/// Instance parameters of an `M` card: `L`, `W`, `AD`, `AS`, `NRD`, `NRS`
/// (`PD`/`PS` only as 0, `M` only as 1).
fn mos_geometry(ln: usize, params: &[String]) -> Result<MosGeometry> {
    let joined = params.join(" ").replace(" =", "=").replace("= ", "=");
    let mut g = MosGeometry::DEFAULT;
    for item in joined.split_whitespace() {
        let (key, v) = item.split_once('=').ok_or_else(|| {
            perr(
                ln,
                format!("not yet supported: MOSFET instance parameter {item:?}"),
            )
        })?;
        let v = value(ln, v)?;
        match key {
            "l" => g.l = v,
            "w" => g.w = v,
            "ad" => g.ad = v,
            "as" => g.as_ = v,
            "pd" | "ps" if v == 0.0 => {}
            "m" if v == 1.0 => {}
            "nrd" => g.nrd = v,
            "nrs" => g.nrs = v,
            other => {
                return Err(perr(
                    ln,
                    format!("not yet supported: MOSFET instance parameter {other}"),
                ));
            }
        }
    }
    Ok(g)
}

/// Parameters of a `.model NAME NMOS(...)` / `PMOS(...)` card, level 1 or
/// 3. A level-3 card with `NSUB` takes `GAMMA` from it when not given;
/// `VTO` and `PHI` must then be given (they are not derived). `CJSW`/`MJSW`
/// are accepted but have no effect: the sidewall needs the perimeters
/// `PD`/`PS`, which instances only take as 0. `NSS`/`TPG` only enter a
/// threshold derived from `NSUB`, so they have no effect either.
fn mos_model(ln: usize, kind: &str, pairs: &[(&str, f64)]) -> Result<MosModel> {
    let mut m = MosModel {
        channel: if kind == "pmos" {
            Channel::P
        } else {
            Channel::N
        },
        ..MosModel::DEFAULT
    };
    let level = pairs
        .iter()
        .rev()
        .find(|(k, _)| *k == "level")
        .map_or(1.0, |&(_, v)| v);
    if level == 3.0 {
        m.level = 3;
    } else if level != 1.0 {
        return Err(perr(
            ln,
            format!(
                "not yet supported: MOSFET level {level} (only levels 1 and 3, BSIM3 as level 8 or 49 and BSIM4 as level 14 or 54)"
            ),
        ));
    }
    let three = m.level == 3;
    let given = |names: &[&str]| pairs.iter().any(|(k, _)| names.contains(k));
    for &(k, v) in pairs {
        match k {
            "level" => {}
            "vto" | "vt0" => m.vto = v,
            "kp" => m.kp = Some(v),
            "gamma" => m.gamma = v,
            "phi" => m.phi = v,
            "lambda" if three => {
                return Err(perr(
                    ln,
                    "MOSFET level 3 has no LAMBDA: its channel-length modulation comes from KAPPA and NSUB",
                ));
            }
            "lambda" => m.lambda = v,
            "rd" => m.rd = v,
            "rs" => m.rs = v,
            "rsh" => m.rsh = v,
            "cbd" => m.cbd = v,
            "cbs" => m.cbs = v,
            "is" => m.is = v,
            "pb" => m.pb = v,
            "cgso" => m.cgso = v,
            "cgdo" => m.cgdo = v,
            "cgbo" => m.cgbo = v,
            "cj" => m.cj = v,
            "mj" => m.mj = v,
            "fc" => m.fc = v,
            "tox" => m.tox = Some(v),
            "u0" | "uo" => m.u0 = v,
            "ld" => m.ld = v,
            "theta" if three => m.theta = v,
            "eta" if three => m.eta = v,
            "kappa" if three => m.kappa = v,
            "vmax" if three => m.vmax = v,
            "delta" if three => m.delta = v,
            "nfs" if three => m.nfs = v,
            "xj" if three => m.xj = v,
            "nsub" if three => m.nsub = v,
            "cjsw" | "mjsw" | "nss" | "tpg" if v.is_finite() => {}
            // Defaults that change nothing are accepted.
            "js" if v == 0.0 => {}
            "kf" => m.kf = v,
            "af" => m.af = v,
            "theta" | "eta" | "kappa" | "vmax" | "delta" | "nfs" | "xj" | "nsub" => {
                return Err(perr(
                    ln,
                    format!(
                        "not yet supported: MOSFET parameter {k} at level 1 (it is a level-3 parameter)"
                    ),
                ));
            }
            other => {
                return Err(perr(
                    ln,
                    format!("not yet supported: MOSFET parameter {other}"),
                ));
            }
        }
    }
    if three && m.nsub > 0.0 {
        if !given(&["vto", "vt0"]) || !given(&["phi"]) {
            return Err(perr(
                ln,
                "not yet supported: a level-3 model with NSUB but without VTO or PHI (deriving them from NSUB, NSS and TPG); give VTO and PHI",
            ));
        }
        if !given(&["gamma"]) {
            m.gamma = crate::mos3::gamma_from_nsub(m.nsub, m.cox());
        }
    }
    Ok(m)
}

/// A `VERSION` value as a number: `3.2.4` (or `"3.2.4"`) is 3.24.
fn version_number(ln: usize, text: &str) -> Result<f64> {
    let mut parts = text.trim_matches(['"', '\'']).split('.');
    let major = parts.next().unwrap_or_default();
    let minor: String = parts.collect();
    if major.is_empty()
        || !major
            .chars()
            .chain(minor.chars())
            .all(|c| c.is_ascii_digit())
    {
        return Err(perr(ln, format!("{text:?} is not a model version")));
    }
    value(ln, &format!("{major}.{minor}0"))
}

/// A BSIM3v3 card (`LEVEL` 8 or 49).
fn bsim3_card(ln: usize, kind: &str, pairs: &[(&str, f64)]) -> Result<Bsim3Card> {
    let mut card = Bsim3Card {
        channel: if kind == "pmos" {
            Channel::P
        } else {
            Channel::N
        },
        ..Bsim3Card::default()
    };
    for (k, v) in pairs.iter().filter(|(k, _)| *k != "level") {
        card.set(k, *v).map_err(|e| perr(ln, e))?;
    }
    Ok(card)
}

/// A BSIM4 card (`LEVEL` 14 or 54).
fn bsim4_card(ln: usize, kind: &str, pairs: &[(&str, f64)]) -> Result<Bsim4Card> {
    let mut card = Bsim4Card {
        channel: if kind == "pmos" {
            Channel::P
        } else {
            Channel::N
        },
        ..Bsim4Card::default()
    };
    for (k, v) in pairs.iter().filter(|(k, _)| *k != "level") {
        card.set(k, *v).map_err(|e| perr(ln, e))?;
    }
    Ok(card)
}

fn unknown_instance_param(ln: usize, item: &str) -> SpiceError {
    perr(
        ln,
        format!("not yet supported: MOSFET instance parameter {item:?}"),
    )
}

/// The `NAME=VALUE` parameters of an `M` card.
fn instance_params(ln: usize, params: &[String]) -> Result<Vec<(String, f64)>> {
    let joined = params.join(" ").replace(" =", "=").replace("= ", "=");
    joined
        .split_whitespace()
        .map(|item| {
            let (key, v) = item
                .split_once('=')
                .ok_or_else(|| unknown_instance_param(ln, item))?;
            Ok((key.to_owned(), value(ln, v)?))
        })
        .collect()
}

/// Instance parameters of a BSIM3 `M` card: `L`, `W`, `AD`, `AS`, `PD`,
/// `PS`, `NRD`, `NRS` and `M`.
fn bsim3_geometry(ln: usize, params: &[String]) -> Result<Bsim3Geometry> {
    let mut g = Bsim3Geometry::DEFAULT;
    for (key, v) in instance_params(ln, params)? {
        let slot = match key.as_str() {
            "l" => &mut g.l,
            "w" => &mut g.w,
            "ad" => &mut g.ad,
            "as" => &mut g.as_,
            "pd" => &mut g.pd,
            "ps" => &mut g.ps,
            "nrd" => &mut g.nrd,
            "nrs" => &mut g.nrs,
            "m" => &mut g.m,
            _ => return Err(unknown_instance_param(ln, &format!("{key}={v}"))),
        };
        *slot = v;
    }
    Ok(g)
}

/// Gummel-Poon parameters of a `.model NAME NPN(...)` / `PNP(...)` card.
fn bjt_model(ln: usize, kind: &str, pairs: &[(&str, f64)]) -> Result<BjtModel> {
    let mut m = BjtModel {
        polarity: if kind == "pnp" {
            Polarity::Pnp
        } else {
            Polarity::Npn
        },
        ..BjtModel::DEFAULT
    };
    for &(k, v) in pairs {
        match k {
            "is" => m.is = v,
            "bf" => m.bf = v,
            "nf" => m.nf = v,
            // As in SPICE, 0 means "infinite" for the Early voltages and knees.
            "vaf" | "va" => m.vaf = (v != 0.0).then_some(v),
            "ikf" | "ik" => m.ikf = (v != 0.0).then_some(v),
            "ise" => m.ise = v,
            "ne" => m.ne = v,
            "br" => m.br = v,
            "nr" => m.nr = v,
            "var" | "vb" => m.var = (v != 0.0).then_some(v),
            "ikr" => m.ikr = (v != 0.0).then_some(v),
            "isc" => m.isc = v,
            "nc" => m.nc = v,
            "rb" => m.rb = v,
            "rc" => m.rc = v,
            "re" => m.re = v,
            "cje" => m.cje = v,
            "vje" | "pe" => m.vje = v,
            "mje" | "me" => m.mje = v,
            "cjc" => m.cjc = v,
            "vjc" | "pc" => m.vjc = v,
            "mjc" | "mc" => m.mjc = v,
            "fc" => m.fc = v,
            "tf" => m.tf = v,
            "tr" => m.tr = v,
            "xtb" => m.xtb = v,
            "eg" => m.eg = v,
            "xti" => m.xti = v,
            "kf" => m.kf = v,
            "af" => m.af = v,
            // Defaults that change nothing are accepted.
            "xcjc" if v == 1.0 => {}
            "cjs" | "ccs" if v == 0.0 => {}
            "irb" | "rbm" | "xtf" | "vtf" | "itf" | "ptf" | "xcjc" | "cjs" | "ccs" | "vjs"
            | "mjs" => {
                return Err(perr(
                    ln,
                    format!("not yet supported: transistor parameter {k}"),
                ));
            }
            other => {
                return Err(perr(
                    ln,
                    format!("not yet supported: transistor parameter {other}"),
                ));
            }
        }
    }
    m.validate().map_err(|e| perr(ln, e))?;
    Ok(m)
}

fn diode_model(ln: usize, pairs: &[(&str, f64)]) -> Result<DiodeModel> {
    let mut model = DiodeModel::default();
    for &(k, v) in pairs {
        match k {
            "is" => model.is = v,
            "n" => model.n = v,
            "xti" => model.xti = v,
            "eg" => model.eg = v,
            "rs" => model.rs = v,
            "cjo" | "cj0" | "cj" => model.cjo = v,
            "vj" | "pb" => model.vj = v,
            "m" | "mj" => model.m = v,
            "fc" => model.fc = v,
            "tt" => model.tt = v,
            "bv" => model.bv = Some(v),
            "ibv" => model.ibv = v,
            "kf" => model.kf = v,
            "af" => model.af = v,
            other => {
                return Err(perr(
                    ln,
                    format!("not yet supported: diode parameter {other}"),
                ));
            }
        }
    }
    Ok(model)
}

pub(crate) fn parse_ac(ln: usize, t: &[String]) -> Result<AcSpec> {
    let sweep = match t.get(1).map(String::as_str) {
        Some("dec") => AcSweep::Dec,
        Some("oct") => AcSweep::Oct,
        Some("lin") => AcSweep::Lin,
        _ => return Err(perr(ln, ".ac needs DEC, OCT or LIN")),
    };
    let v = values(ln, t.get(2..).unwrap_or(&[]), 3, 3, ".ac")?;
    let points = v.first().copied().unwrap_or(0.0);
    if !((1.0..=1e5).contains(&points) && points.fract() == 0.0) {
        return Err(perr(ln, ".ac point count must be an integer 1..=100000"));
    }
    Ok(AcSpec {
        sweep,
        points: points as usize,
        fstart: v.get(1).copied().unwrap_or(0.0),
        fstop: v.get(2).copied().unwrap_or(0.0),
    })
}

/// `.noise v(out[,ref]) source DEC|OCT|LIN points fstart fstop`. ngspice's
/// optional summary interval (a seventh number) is accepted and ignored:
/// the summary always covers every point.
pub(crate) fn parse_noise(ln: usize, card: &str) -> Result<NoiseSpec> {
    let bad = || {
        perr(
            ln,
            ".noise needs V(node) or V(node,ref), then a source and a sweep",
        )
    };
    let rest = card.trim().strip_prefix(".noise").ok_or_else(bad)?;
    let rest = rest.trim_start().strip_prefix('v').ok_or_else(bad)?;
    let rest = rest.trim_start().strip_prefix('(').ok_or_else(bad)?;
    let (nodes, tail) = rest.split_once(')').ok_or_else(bad)?;
    let mut nodes = nodes
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|n| !n.is_empty());
    let output = nodes.next().ok_or_else(bad)?.to_owned();
    let reference = nodes.next().map(str::to_owned);
    if nodes.next().is_some() {
        return Err(bad());
    }
    let tail = tokenize(tail);
    let input = tail.first().ok_or_else(bad)?.clone();
    // The sweep has the shape of an `.ac` card, after the source.
    let sweep = tail.get(..tail.len().min(5)).unwrap_or(&[]);
    if let Some(summary) = tail.get(5) {
        value(ln, summary)?;
    }
    if tail.len() > 6 {
        return Err(perr(ln, ".noise takes at most one number after the sweep"));
    }
    Ok(NoiseSpec {
        output,
        reference,
        input,
        sweep: parse_ac(ln, sweep)?,
        parts: Default::default(),
    })
}

/// `.four freq v(out) v(a,b) i(v1) ...`.
pub(crate) fn parse_four(ln: usize, card: &str) -> Result<FourierSpec> {
    let bad = || {
        perr(
            ln,
            ".four needs a frequency and signals such as V(out) or I(V1)",
        )
    };
    let rest = card.trim().strip_prefix(".four").ok_or_else(bad)?.trim();
    let (freq, mut rest) = rest.split_once(char::is_whitespace).ok_or_else(bad)?;
    let freq = value(ln, freq)?;
    if !(freq.is_finite() && freq > 0.0) {
        return Err(perr(ln, ".four needs a positive frequency"));
    }
    let mut signals = Vec::new();
    while !rest.trim().is_empty() {
        let (kind, tail) = rest.split_once('(').ok_or_else(bad)?;
        let (inside, tail) = tail.split_once(')').ok_or_else(bad)?;
        let names: Vec<&str> = inside
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|n| !n.is_empty())
            .collect();
        let signal = match (kind.trim(), names.as_slice()) {
            ("v", [a]) => format!("v({a})"),
            ("v", [a, b]) => format!("v({a},{b})"),
            ("i", [a]) => format!("i({a})"),
            _ => return Err(bad()),
        };
        if !signals.contains(&signal) {
            signals.push(signal);
        }
        if signals.len() > MAX_FOURIER_SIGNALS {
            return Err(perr(
                ln,
                format!(".four takes at most {MAX_FOURIER_SIGNALS} signals"),
            ));
        }
        rest = tail;
    }
    if signals.is_empty() {
        return Err(bad());
    }
    Ok(FourierSpec {
        freq,
        signals,
        harmonics: DEFAULT_HARMONICS,
        ..FourierSpec::default()
    })
}

pub(crate) fn parse_tran(ln: usize, t: &[String]) -> Result<TranSpec> {
    let args = t.get(1..).unwrap_or(&[]);
    let uic = args.last().is_some_and(|a| a == "uic");
    let args = if uic {
        args.get(..args.len() - 1).unwrap_or(&[])
    } else {
        args
    };
    let v = values(ln, args, 2, 4, ".tran")?;
    let (tstep, tstop) = (
        v.first().copied().unwrap_or(0.0),
        v.get(1).copied().unwrap_or(0.0),
    );
    if v.get(2).is_some_and(|ts| *ts != 0.0) {
        return Err(perr(ln, "not yet supported: non-zero .tran tstart"));
    }
    // An explicit tmax tighter than tstep refines the internal step.
    let tstep = v.get(3).map_or(tstep, |tmax| tstep.min(*tmax));
    Ok(TranSpec {
        tstep,
        tstop,
        method: IntegrationMethod::Trapezoidal,
        uic,
        ..Default::default()
    })
}

pub(crate) fn parse_dc(ln: usize, t: &[String]) -> Result<DcSweepSpec> {
    let source = t
        .get(1)
        .cloned()
        .ok_or_else(|| perr(ln, ".dc needs a source name"))?;
    let v = values(ln, t.get(2..).unwrap_or(&[]), 3, 3, ".dc")?;
    let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
    Ok(DcSweepSpec {
        source,
        start: g(0),
        stop: g(1),
        step: g(2),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cards() {
        let n = parse(
            "title\n* comment\nV1 a 0 DC 5 ; trailing\nR1 a b 1k\n+\nC1 b 0 10n\n.control\nrun\n.endc\n.op\n.tran 1u 1m\n.end\nR9 junk",
        )
        .unwrap();
        assert_eq!(n.title, "title");
        assert_eq!(n.circuit.elements().len(), 3);
        assert_eq!(n.analyses.len(), 2);
    }

    #[test]
    fn names_that_meet_under_their_letter_are_numbered() {
        let mut c = Circuit::new();
        let (a, b) = (c.node("a").unwrap(), c.node("b").unwrap());
        let ohms = |ohms| ElementKind::Resistor { ohms };
        c.add("load", ohms(1.0), a, b).unwrap();
        c.add("rload", ohms(2.0), b, NodeId::GROUND).unwrap();
        c.add("rload_2", ohms(3.0), a, NodeId::GROUND).unwrap();
        let text = write("t", &c, &[]);
        // Whoever has the name already keeps it.
        for card in [
            "\nrload b 0 2e0\n",
            "\nrload_2 a 0 3e0\n",
            "\nrload_3 a b 1e0\n",
        ] {
            assert!(text.contains(card), "{card:?} {text}");
        }
        assert_eq!(parse(&text).unwrap().circuit.elements().len(), 3);
    }

    #[test]
    fn a_current_no_voltage_source_carries_is_read_by_a_b_source() {
        let n = parse("t\nV1 a 0 1\nL1 a b 1m\nR1 b 0 1\nF1 0 c V1 2\nR2 c 0 1\n.end").unwrap();
        let mut c = n.circuit;
        let d = c.node("d").unwrap();
        let (r, ctrl) = (3.0, "l1".to_owned());
        c.add("h1", ElementKind::Ccvs { r, ctrl }, d, NodeId::GROUND)
            .unwrap();
        c.add("r3", ElementKind::Resistor { ohms: 1.0 }, d, NodeId::GROUND)
            .unwrap();
        let text = write("t", &c, &[]);
        assert!(text.contains("\nf1 0 c v1 2e0\n"), "{text}");
        assert!(text.contains("\nbh1 d 0 V="), "{text}");
        let op = |c: &Circuit| crate::run_op(c).unwrap().node_voltages["d"];
        let again = parse(&text).unwrap().circuit;
        assert!((op(&again) - 3.0).abs() < 1e-6 && (op(&c) - op(&again)).abs() < 1e-9);
    }

    #[test]
    fn junction_parameters_parse_and_round_trip() {
        let n = parse(
            "t\nV1 a 0 PULSE(1 -1 1n)\nD1 a 0 dsw\n\
             .model dsw D(IS=1e-14 RS=1.5 CJ0=5p PB=0.75 MJ=0.4 FC=0.6 TT=100n BV=5.1 IBV=5m)\n\
             .tran 1n 10n\n.end",
        )
        .unwrap();
        let ElementKind::Diode { model } = n.circuit.element("d1").unwrap().kind else {
            panic!("diode")
        };
        assert_eq!(
            (model.rs, model.cjo, model.vj, model.m, model.fc),
            (1.5, 5e-12, 0.75, 0.4, 0.6)
        );
        assert!((model.tt - 1e-7).abs() < 1e-20);
        assert_eq!((model.bv, model.ibv), (Some(5.1), 5e-3));
        let again = parse(&write("t", &n.circuit, &n.analyses)).unwrap();
        assert_eq!(again.circuit, n.circuit);
        for bad in [
            "t\nD1 a 0 dm\n.model dm D(RS=-1)\n.end",
            "t\nD1 a 0 dm\n.model dm D(M=1)\n.end",
            "t\nD1 a 0 dm\n.model dm D(FC=0.99)\n.end",
            "t\nD1 a 0 dm\n.model dm D(VJ=0)\n.end",
            "t\nD1 a 0 dm\n.model dm D(TT=-1n)\n.end",
            "t\nD1 a 0 dm\n.model dm D(CJO=nan)\n.end",
            "t\nD1 a 0 dm\n.model dm D(BV=0.1)\n.end",
            "t\nD1 a 0 dm\n.model dm D(BV=5 IBV=0)\n.end",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn mosfet_cards_parse_round_trip_and_reject_what_is_missing() {
        let n = parse(
            "t\nVD d 0 5\nVG g 0 2\nM1 d g 0 0 nm L=2u W=10u AD=20p AS=20p PD=0\n\
             M2 0 g d d pm\n\
             .model nm NMOS(LEVEL=1 VTO=0.8 KP=50u GAMMA=0.45 PHI=0.65 LAMBDA=0.03 RD=5 RS=5\n\
             + CBD=1f CBS=1f IS=1e-15 PB=0.85 CGSO=0.3n CGDO=0.3n CGBO=0.1n CJ=0.3m MJ=0.45\n\
             + FC=0.4 TOX=20n UO=550 LD=0.1u CJSW=0)\n\
             .model pm PMOS(VTO=-0.9)\n.op\n.end",
        )
        .unwrap();
        let ElementKind::Mosfet {
            model, geometry, ..
        } = n.circuit.element("m1").unwrap().kind
        else {
            panic!("m1")
        };
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs();
        assert_eq!((model.channel, model.u0), (Channel::N, 550.0));
        assert!(near(model.kp.unwrap(), 50e-6) && near(model.tox.unwrap(), 20e-9));
        assert!(near(geometry.w, 10e-6) && near(geometry.as_, 20e-12));
        let ElementKind::Mosfet {
            model: p,
            geometry: g,
            ..
        } = n.circuit.element("m2").unwrap().kind
        else {
            panic!("m2")
        };
        assert_eq!(
            (p.channel, p.vto, g),
            (Channel::P, -0.9, MosGeometry::DEFAULT)
        );
        let text = write("t", &n.circuit, &n.analyses);
        assert!(text.contains("m1 d g 0 0 mm_m1 L=2e-6 W="), "{text}");
        let again = parse(&text).unwrap();
        assert_eq!(again.circuit, n.circuit);
        for bad in [
            "t\nM1 d g s\n.end",
            "t\nM1 d g s b nomodel\n.end",
            "t\nM1 d g s b dm\n.model dm D()\n.end",
            "t\nM1 d g s b nm W\n.model nm NMOS()\n.end",
            "t\nM1 d g s b nm PD=10u\n.model nm NMOS()\n.end",
            "t\nM1 d g s b nm NRD=-1\n.model nm NMOS()\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(LEVEL=3 LAMBDA=0.02)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(THETA=0.1)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(LEVEL=3 NSUB=1e16 PHI=0.7)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(LEVEL=3 NSUB=1e16 VTO=1)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(LEVEL=3 NSUB=1)\n.end",
            "t\nM1 d g s b nm L=0\n.model nm NMOS()\n.end",
            "t\nM1 d g s b nm L=1u\n.model nm NMOS(LD=0.6u)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(LEVEL=2)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(NSUB=1e15)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(PHI=0)\n.end",
            "t\nM1 d g s b nm\n.model nm NMOS(KP=-1)\n.end",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_library_lists_its_mos_models_and_builds_their_transistors() {
        let text = "\
.param vt = 0.5
.model nch.1 nmos level=49 version=3.2.4 tox=7n vth0={vt} lmin=0.3u lmax=1u wmin=0.5u wmax=100u
.model nch.2 nmos level=49 version=3.2.4 tox=7n vth0={vt+0.1} lmin=1u lmax=10u wmin=0.5u wmax=100u
.model old pmos (level=1 vto=-1)
.model d1 d is=1f
";
        let models = mos_models(text).unwrap();
        let brief: Vec<_> = models
            .iter()
            .map(|m| (m.name.as_str(), m.channel, m.level, m.bins))
            .collect();
        assert_eq!(
            brief,
            [("nch", Channel::N, 49, 2), ("old", Channel::P, 1, 0)]
        );
        // Each text stands alone and lists the same model again.
        for m in &models {
            assert!(m.text.starts_with(".param vt = 0.5\n"), "{}", m.text);
            assert!(m.text.lines().all(|l| l.len() <= 72), "{}", m.text);
            assert_eq!(mos_models(&m.text).unwrap(), std::slice::from_ref(m));
        }
        let lib = parse_library(&models[0].text).unwrap();
        let size = |l: f64| [("w".to_owned(), 5e-6), ("l".to_owned(), l)];
        let g = NodeId::GROUND;
        let vth0 = |l: f64| match lib.mosfet("NCH", &size(l), g, g).unwrap() {
            ElementKind::Bsim3 { card, .. } => card.params["vth0"],
            other => panic!("{other:?}"),
        };
        assert_eq!((vth0(0.5e-6), vth0(2e-6)), (0.5, 0.6));
        for (model, params, message) in [
            ("nch", size(20e-6).to_vec(), "no size range"),
            ("pch", size(1e-6).to_vec(), "unknown MOSFET model"),
            ("nch", vec![("vto".to_owned(), 1.0)], "not yet supported"),
        ] {
            let e = lib.mosfet(model, &params, g, g).unwrap_err().to_string();
            assert!(e.contains(message) && !e.contains("line"), "{e}");
        }
    }

    #[test]
    fn bsim3_cards_parse_round_trip_and_reject_what_is_missing() {
        let n = parse(
            "t\nVD d 0 1\nVG g 0 1\n\
             M1 d g 0 0 nch L=0.4u W=2u AD=1p AS=1p PD=5u PS=5u NRD=0.5 M=3\n\
             M2 d g 0 0 nch L=2u W=2u\n\
             M3 d g d d pch L=0.4u W=2u\n\
             .model nch.1 NMOS(LEVEL=49 VERSION=3.2.4 VTHO=0.5 TOX=8n LMIN=0.3u LMAX=1u LVTH0=1e-3 ACM=0)\n\
             .model nch.2 NMOS LEVEL=8 VERSION=3.1 VTH0=0.6 UO=400 LMIN=1u LMAX=10u CAPMOD=2\n\
             .model pch PMOS(LEVEL=49 VTH0=-0.6)\n.op\n.end",
        )
        .unwrap();
        let card = |name: &str| match &n.circuit.element(name).unwrap().kind {
            ElementKind::Bsim3 { card, geometry, .. } => (Arc::clone(card), *geometry),
            other => panic!("{name}: {other:?}"),
        };
        let (c1, g1) = card("m1");
        assert_eq!(
            (c1.given("version"), c1.given("vth0")),
            (Some(3.24), Some(0.5))
        );
        assert!(c1.given("acm").is_none() && c1.has_bin());
        assert_eq!((g1.m, g1.nrd, g1.nrs), (3.0, 0.5, 1.0));
        assert!((g1.pd - 5e-6).abs() < 1e-18);
        let (c2, _) = card("m2");
        assert_eq!(
            (c2.given("version"), c2.given("u0")),
            (Some(3.1), Some(400.0))
        );
        assert_eq!(card("m3").0.channel, Channel::P);
        let text = write("t", &n.circuit, &n.analyses);
        assert!(text.contains("VERSION=3.24"), "{text}");
        assert_eq!(parse(&text).unwrap().circuit, n.circuit);
        let bad = |inst: &str, model: &str| {
            let deck = format!("t\nM1 d g 0 0 nm {inst}\n.model nm NMOS(LEVEL=49 {model})\n.end");
            parse(&deck)
                .err()
                .unwrap_or_else(|| panic!("{deck}"))
                .to_string()
        };
        for (inst, model, message) in [
            ("", "FOO=1", "parameter foo"),
            ("", "LFOO=1", "parameter lfoo"),
            ("", "VERSION=3.0", "version 3"),
            ("", "VERSION=4.5", "version 4.5"),
            ("", "VERSION=3.x", "not a model version"),
            ("", "VERSION=3.1 CAPMOD=3", "CAPMOD=3"),
            ("", "NQSMOD=1", "nqsmod"),
            ("", "ACM=2", "acm"),
            ("", "TOX=0", "TOX"),
            ("", "NCH=1", "NCH"),
            ("", "LINT=3u", "channel length"),
            ("", "VSAT=-1", "VSAT"),
            ("", "PB=0", "PB"),
            ("L=0", "", "channel length L"),
            ("M=0", "", "parallel count"),
            ("GEO=1", "", "geo=1"),
            ("W", "", "\"w\""),
        ] {
            let e = bad(inst, model);
            assert!(e.contains(message), "{inst} {model}: {e}");
        }
        // No card for this size.
        assert!(
            parse("t\nM1 d g 0 0 nch L=20u W=2u\n.model nch.1 NMOS(LEVEL=49 LMAX=1u)\n.end")
                .is_err()
        );
    }

    #[test]
    fn bsim4_cards_parse_round_trip_and_reject_what_is_missing() {
        let n = parse(
            "t\nVD d 0 1\nVG g 0 1\n\
             M1 d g 0 0 nch L=60n W=2u NF=2 SA=0.3u SB=0.3u SD=0.1u GEOMOD=1 M=3 NRD=0.5\n\
             M2 d g 0 0 nch L=0.3u W=2u DELVTO=0.01 MULU0=1.1\n\
             M3 d g d d pch L=60n W=2u SCA=2 SCB=0.01 SCC=0.001\n\
             .model nch.1 NMOS(LEVEL=54 VERSION=4.6.5 VTHO=0.4 TOXE=2n LMIN=50n LMAX=0.1u LVTH0=1e-3)\n\
             .model nch.2 NMOS LEVEL=14 VERSION=4.5 VTH0=0.45 LMIN=0.1u LMAX=1u CAPMOD=1\n\
             .model pch PMOS(LEVEL=54 VERSION=4.8 VTH0=-0.4 RDSMOD=1 RGATEMOD=1 RSHG=5 WPEMOD=1)\n\
             .op\n.end",
        )
        .unwrap();
        let card = |name: &str| match &n.circuit.element(name).unwrap().kind {
            ElementKind::Bsim4 { card, geometry, .. } => (Arc::clone(card), *geometry),
            other => panic!("{name}: {other:?}"),
        };
        let (c1, g1) = card("m1");
        assert_eq!(
            (c1.given("vth0"), c1.given("toxe")),
            (Some(0.4), Some(2e-9))
        );
        assert!(c1.has_bin());
        assert_eq!((g1.m, g1.nf, g1.nrd), (3.0, 2.0, Some(0.5)));
        let (c2, g2) = card("m2");
        assert_eq!(
            (c2.given("vth0"), g2.delvto, g2.mulu0),
            (Some(0.45), 0.01, 1.1)
        );
        assert_eq!(card("m3").0.channel, Channel::P);
        let text = write("t", &n.circuit, &n.analyses);
        assert_eq!(parse(&text).unwrap().circuit, n.circuit, "{text}");
        let bad = |inst: &str, model: &str| {
            let deck = format!("t\nM1 d g 0 0 nm {inst}\n.model nm NMOS(LEVEL=54 {model})\n.end");
            parse(&deck)
                .err()
                .unwrap_or_else(|| panic!("{deck}"))
                .to_string()
        };
        for (inst, model, message) in [
            ("", "FOO=1", "parameter foo"),
            ("", "LFOO=1", "parameter lfoo"),
            ("", "VERSION=3.3", "version 3.3"),
            ("", "VERSION=5", "version 5"),
            ("", "MOBMOD=4", "mobmod = 4"),
            ("", "TRNQSMOD=1", "trnqsmod"),
            ("", "TNOIMOD=1", "tnoimod"),
            ("", "MTRLMOD=1", "mtrlmod"),
            ("", "RGATEMOD=3", "rgatemod"),
            ("", "TOXE=0", "TOXE"),
            ("", "LINT=3u", "channel length"),
            ("L=0", "", "channel length L"),
            ("NF=2.5", "", "NF"),
            ("GEOMOD=11", "", "GEOMOD"),
            ("GEO=1", "", "geo"),
        ] {
            let e = bad(inst, model);
            assert!(
                e.to_lowercase().contains(&message.to_lowercase()),
                "{inst} {model}: {e}"
            );
        }
        // No card for this size.
        assert!(
            parse("t\nM1 d g 0 0 nch L=2u W=2u\n.model nch.1 NMOS(LEVEL=54 LMAX=1u)\n.end")
                .is_err()
        );
    }

    #[test]
    fn switch_cards_parse_round_trip_and_reject_what_is_missing() {
        let n = parse(
            "t\nVC c 0 1\nV1 a 0 1\nS1 a o c 0 sw ON\nR1 o 0 1k\nVS o s 0\n\
             W1 s 0 vs cs\n.model sw SW(VT=0.5 VH=0.1 RON=2 ROFF=1meg)\n\
             .model cs CSW(IT=1m IH=0.2m)\n.op\n.end",
        )
        .unwrap();
        let ElementKind::Switch { model, control, on } = &n.circuit.element("s1").unwrap().kind
        else {
            panic!("s1")
        };
        assert!(*on && matches!(control, crate::SwitchControl::Voltage(..)));
        assert_eq!(
            (model.vt, model.vh, model.ron, model.roff),
            (0.5, 0.1, 2.0, 1e6)
        );
        let ElementKind::Switch { model, control, on } = &n.circuit.element("w1").unwrap().kind
        else {
            panic!("w1")
        };
        assert_eq!(control, &crate::SwitchControl::Current("vs".into()));
        assert!(!on && model.ron == 1.0 && model.roff == 1e12 && model.vh == 0.2e-3);
        let text = write("t", &n.circuit, &n.analyses);
        assert!(text.contains("s1 a o c 0 swm_s1 ON"), "{text}");
        assert!(text.contains("w1 s 0 vs swm_w1"), "{text}");
        let again = parse(&text).unwrap();
        assert_eq!(again.circuit, n.circuit);
        for bad in [
            "t\nS1 a 0 c\n.end",
            "t\nS1 a 0 c 0 nomodel\n.end",
            "t\nS1 a 0 c 0 cs\n.model cs CSW()\n.end",
            "t\nW1 a 0 vs sw\n.model sw SW()\n.end",
            "t\nS1 a 0 c 0 sw MAYBE\n.model sw SW()\n.end",
            "t\nS1 a 0 c 0 sw\n.model sw SW(VH=-1)\n.end",
            "t\nS1 a 0 c 0 sw\n.model sw SW(RON=0)\n.end",
            "t\nS1 a 0 c 0 sw\n.model sw SW(IT=1)\n.end",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn transistor_cards_parse_round_trip_and_reject_what_is_missing() {
        let n = parse(
            "t\nV1 c 0 5\nV2 b 0 0.7\nQ1 c b 0 qn\nQ2 0 b c qp\n\
             .model qn NPN(IS=2e-14 BF=150 VAF=75 IKF=0.1 ISE=5e-14 NE=1.5 BR=5 VAR=20 IKR=0.05\n\
             + ISC=1e-13 NC=2 RB=10 RC=1 RE=0.5 CJE=20p VJE=0.7 MJE=0.35 CJC=8p VJC=0.6 MJC=0.4\n\
             + FC=0.6 TF=0.4n TR=50n XTB=1.5 EG=1.12 XTI=3.5 XCJC=1 CJS=0)\n\
             .model qp PNP(BF=80 VAF=0 IKF=0)\n.op\n.end",
        )
        .unwrap();
        let q1 = n.circuit.element("q1").unwrap();
        let ElementKind::Bjt { model, .. } = q1.kind else {
            panic!("q1")
        };
        assert_eq!(
            (model.polarity, model.vaf, model.ikr, model.cjc, model.xti),
            (Polarity::Npn, Some(75.0), Some(0.05), 8e-12, 3.5)
        );
        let ElementKind::Bjt { model: qp, .. } = n.circuit.element("q2").unwrap().kind else {
            panic!("q2")
        };
        // Zero Early voltage / knee current means infinite, as in SPICE.
        assert_eq!(
            (qp.polarity, qp.bf, qp.vaf, qp.ikf),
            (Polarity::Pnp, 80.0, None, None)
        );
        let text = write("t", &n.circuit, &n.analyses);
        assert!(text.contains("q1 c b 0 qm_q1"), "{text}");
        let again = parse(&text).unwrap();
        assert_eq!(again.circuit, n.circuit);
        for bad in [
            "t\nQ1 c b e\n.end",
            "t\nQ1 c b e nomodel\n.end",
            "t\nQ1 c b e s qn\n.model qn NPN()\n.end",
            "t\nQ1 c b e qn 2\n.model qn NPN()\n.end",
            "t\nQ1 c b e dm\n.model dm D()\n.end",
            "t\nD1 a 0 qn\n.model qn NPN()\n.end",
            "t\nQ1 c b e qn\n.model qn NPN(IRB=1m)\n.end",
            "t\nQ1 c b e qn\n.model qn NPN(BF=0)\n.end",
            "t\nQ1 c b e qn\n.model qn NPN(VAF=-5)\n.end",
            "t\nQ1 c b e qn\n.model qn NJF()\n.end",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_temperature_cards() {
        let n = parse(
            "t\nV1 a 0 1\nR1 a b 1k tc1 = 3m TC2=1u\nR2 b 0 1k\nD1 b 0 dm\n\
             .model dm D(IS=1e-15 N=1.2 XTI=2 EG=0.69)\n.options tnom=25 temp=50\n\
             .temp 85\n.dc temp -40 125 5\n.end",
        )
        .unwrap();
        let c = &n.circuit;
        assert_eq!(c.temperature(), 85.0, ".temp wins over .options temp");
        assert_eq!(c.nominal_temperature(), 25.0);
        assert_eq!(
            c.element("r1").unwrap().tc,
            Some(TempCoeffs {
                tc1: 3e-3,
                tc2: 1e-6
            })
        );
        assert_eq!(c.element("r2").unwrap().tc, None);
        let ElementKind::Diode { model } = c.element("d1").unwrap().kind else {
            panic!("diode")
        };
        assert_eq!((model.xti, model.eg), (2.0, 0.69));
        assert!(matches!(&n.analyses[..], [Directive::Dc(d)] if d.source == "temp"));
        let only_options = parse("t\nR1 a 0 1\n.options temp=-10\n.op\n.end").unwrap();
        assert_eq!(only_options.circuit.temperature(), -10.0);
        for bad in [
            "t\nR1 a 0 1 tc3=1\n.end",
            "t\nR1 a 0 1 tc1\n.end",
            "t\nR1 a 0 1 tc1=5\n.end",
            "t\nC1 a 0 1u tc1=1m\n.end",
            "t\nR1 a 0 1\n.temp\n.end",
            "t\nR1 a 0 1\n.temp 0 50\n.end",
            "t\nR1 a 0 1\n.temp 900\n.end",
            "t\nR1 a 0 1\n.options tnom=nan\n.end",
            "t\nD1 a 0 dm\n.model dm D(EG=0)\n.end",
            "t\nD1 a 0 dm\n.model dm D(XTI=1e9)\n.end",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn subcircuits_flatten_with_path_names_and_local_models() {
        let deck = "t\nV1 in 0 DC 5\nX1 in out Half\nXb out 0 half\nD9 out 0 dm\n\
             .model dm D(IS=1e-15)\n\
             .subckt HALF a b\nR1 a mid 1k\n+ \nR2 mid b 1k\nVs mid m 0\nD1 m 0 dm\n\
             F1 0 b vs 2\nX1 mid b leaf\n.model dm D(IS=1e-12)\n.ends half\n\
             .subckt leaf p q\nC1 p q 1n\nD1 p q dm\n.ends\n.op\n.end\n";
        let n = parse(deck).unwrap();
        let c = &n.circuit;
        // Ports map to the outer nodes, other nodes and every element get
        // the instance path; nested instances extend it.
        assert!(c.element("x1.r1").is_some() && c.element("xb.r2").is_some());
        assert!(c.element("x1.x1.c1").is_some() && c.element("xb.x1.d1").is_some());
        assert!(c.find_node("x1.mid").is_some() && c.find_node("xb.m").is_some());
        assert!(c.find_node("mid").is_none() && c.find_node("x1.a").is_none());
        let r2 = c.element("xb.r2").unwrap();
        assert_eq!(r2.nodes.1, crate::NodeId::GROUND, "port b of xb is ground");
        assert_eq!(
            c.element("x1.r1").unwrap().nodes.0,
            c.find_node("in").unwrap()
        );
        // The local model wins inside `half`; `leaf` and the top level see
        // the deck's model.
        let is = |name: &str| match c.element(name).unwrap().kind {
            ElementKind::Diode { model } => model.is,
            _ => f64::NAN,
        };
        assert_eq!(is("x1.d1"), 1e-12);
        assert_eq!(is("x1.x1.d1"), 1e-15);
        assert_eq!(is("d9"), 1e-15);
        // F's controlling source is the instance's own `vs`.
        match &c.element("xb.f1").unwrap().kind {
            ElementKind::Cccs { ctrl, .. } => assert_eq!(ctrl, "xb.vs"),
            other => panic!("{other:?}"),
        }
        c.check_references().unwrap();
        assert_eq!(n.instances.len(), 2);
        assert_eq!(n.instances[0].nodes, ["in", "out"]);
        assert_eq!(n.instances[1].subcircuit, "half");
        assert_eq!(n.subcircuits["half"].ports, ["a", "b"]);
        assert!(
            n.subcircuits["half"]
                .text
                .starts_with(".subckt HALF a b\nR1 a mid 1k")
        );
        assert!(n.subcircuits["leaf"].text.ends_with("D1 p q dm\n.ends"));
        // A definition may follow its use; the flat circuit runs and
        // writes back to a deck with the same solution.
        let op = crate::run_op(c).unwrap();
        let again = parse(&write(&n.title, c, &n.analyses)).unwrap();
        let op2 = crate::run_op(&again.circuit).unwrap();
        assert!(again.circuit.element("xb.x1.c1").is_some());
        for node in ["out", "x1.mid", "xb.mid"] {
            let (a, b) = (op.node_voltages.get(node), op2.node_voltages.get(node));
            assert!(a.is_some() && a == b, "{node}: {a:?} {b:?}");
        }
    }

    #[test]
    fn parameters_follow_spice_scoping() {
        let ohms = |n: &Netlist, name: &str| match n.circuit.element(name).map(|e| &e.kind) {
            Some(ElementKind::Resistor { ohms }) => *ohms,
            other => panic!("{name}: {other:?}"),
        };
        // Behaviour checked against ngspice run as a black box.
        let n = parse(
            "t\n.param g=1\n.subckt inner a\nR1 a 0 {g*1k}\n.ends\n\
             .subckt outer a g=2\nX1 a inner\n.ends\nX1 n outer\nV1 n 0 1\n",
        )
        .unwrap();
        // The inner definition sees the parameter of the instance that
        // placed it.
        assert_eq!(ohms(&n, "x1.x1.r1"), 2e3);
        let n = parse(
            "t\n.subckt rc a r=1k r2={r*2}\n.param rr={r2*2}\nR1 a 0 {rr}\nR2 a 0 {r}\n.ends\n\
             X1 n rc r=3k\nX2 n rc\nX3 n rc PARAMS: r = {2*k}\n.param k=4k\n",
        )
        .unwrap();
        assert_eq!(ohms(&n, "x1.r1"), 12e3);
        assert_eq!(ohms(&n, "x2.r1"), 4e3);
        assert_eq!(ohms(&n, "x3.r2"), 8e3);
        assert_eq!(n.instances[0].params, [("r".to_owned(), 3e3)]);
        assert!(n.instances[1].params.is_empty());
        assert_eq!(n.instances[2].params, [("r".to_owned(), 8e3)]);
        let def = &n.subcircuits["rc"];
        assert_eq!(def.ports, ["a"]);
        let header: Vec<(&str, &str)> = def
            .params
            .iter()
            .map(|p| (p.name.as_str(), p.expr.as_str()))
            .collect();
        assert_eq!(header, [("r", "1k"), ("r2", "r*2")]);
        // A subcircuit default wins over a deck parameter of the same name;
        // models and analyses take expressions too.
        let n = parse(
            "t\n.param r=7k is0=1e-14 tstop=2m\n.subckt x a r=1k\nR1 a 0 {r}\n.ends\nX1 n x\n\
             D1 n 0 dm\n.model dm D(IS={is0*2})\n.tran {tstop/100} {tstop}\nR9 n 0 {r}\n",
        )
        .unwrap();
        assert_eq!(ohms(&n, "x1.r1"), 1e3);
        assert_eq!(ohms(&n, "r9"), 7e3);
        match &n.circuit.element("d1").unwrap().kind {
            ElementKind::Diode { model } => assert_eq!(model.is, 2e-14),
            other => panic!("{other:?}"),
        }
        match n.analyses.first() {
            Some(Directive::Tran(t)) => assert_eq!((t.tstep, t.tstop), (2e-5, 2e-3)),
            other => panic!("{other:?}"),
        }
        // Libraries carry `.param` cards and take instance values.
        let lib = parse_library(
            ".param base=1k\n.subckt load a r={base}\nR1 a 0 {r}\n.ends\n\
             .subckt two a\nX1 a load r=5\n.ends\n",
        )
        .unwrap();
        assert_eq!(lib.roots(), ["two"]);
        let mut c = Circuit::new();
        lib.instantiate("load", "x1", &["n".into()], &[("R".into(), 2e3)], &mut c)
            .unwrap();
        lib.instantiate("load", "x2", &["n".into()], &[], &mut c)
            .unwrap();
        let r = |c: &Circuit, name: &str| match c.element(name).map(|e| &e.kind) {
            Some(ElementKind::Resistor { ohms }) => *ohms,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!((r(&c, "x1.r1"), r(&c, "x2.r1")), (2e3, 1e3));
        let err = lib
            .instantiate("load", "x3", &["n".into()], &[("q".into(), 1.0)], &mut c)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no parameter q"), "{err}");
        let err = lib
            .instantiate(
                "load",
                "x3",
                &["n".into()],
                &[("r".into(), f64::NAN)],
                &mut c,
            )
            .unwrap_err()
            .to_string();
        assert!(err.contains("finite"), "{err}");
    }

    #[test]
    fn model_libraries_offer_their_root_definitions() {
        let text = "* vendor-style file\n.model qn NPN(BF=200)\n\
                    .SUBCKT Amp in out vcc\nQ1 vcc in e qn\nX1 e out stage\n.ENDS\n\
                    .subckt stage a b\nR1 a b 1k\n+ \n.ends stage\n\
                    .subckt spare p\nR1 p 0 1\n.ends\n";
        let lib = parse_library(text).unwrap();
        assert_eq!(lib.roots(), ["amp", "spare"]);
        assert_eq!(lib.subcircuits["amp"].ports, ["in", "out", "vcc"]);
        let mut c = Circuit::new();
        lib.instantiate(
            "AMP",
            "U3",
            &["n1".into(), "0".into(), "vdd".into()],
            &[],
            &mut c,
        )
        .unwrap();
        assert!(c.element("u3.q1").is_some() && c.element("u3.x1.r1").is_some());
        assert_eq!(
            c.element("u3.x1.r1").unwrap().nodes.1,
            crate::NodeId::GROUND
        );
        match c.element("u3.q1").unwrap().kind {
            ElementKind::Bjt { model, .. } => assert_eq!(model.bf, 200.0),
            ref other => panic!("{other:?}"),
        }
        for (bad, why) in [
            ("R1 a b 1k\n", "only .subckt definitions"),
            (".op\n", "only .subckt definitions"),
            (".subckt s a\n", "missing its .ends"),
        ] {
            let err = parse_library(bad).unwrap_err().to_string();
            assert!(err.contains(why), "{bad:?}: {err}");
        }
        for (sub, nodes, why) in [
            ("nosuch", vec!["a".to_owned()], "unknown subcircuit"),
            (
                "spare",
                vec!["a".to_owned(), "b".to_owned()],
                "connects 2 nodes",
            ),
            ("spare", vec!["a=1".to_owned()], "must not be empty"),
            ("spare", vec![String::new()], "must not be empty"),
        ] {
            let err = lib
                .instantiate(sub, "x9", &nodes, &[], &mut c)
                .unwrap_err()
                .to_string();
            assert!(err.contains(why), "{sub} {nodes:?}: {err}");
        }
        // A deck carries its definitions and models as a library.
        let deck = parse(&format!("t\n{text}X1 a 0 b amp\n.op\n")).unwrap();
        let again = parse_library(&deck.library).unwrap();
        assert_eq!(again.roots(), lib.roots());
        for (name, def) in &lib.subcircuits {
            assert_eq!(again.subcircuits[name].ports, def.ports);
            assert_eq!(again.subcircuits[name].text, def.text);
        }
        assert!(
            lib.subcircuits["amp"]
                .text
                .starts_with(".SUBCKT Amp in out vcc\n")
        );
    }

    #[test]
    fn rejects_broken_and_runaway_subcircuits() {
        let sub = ".subckt s a b\nR1 a b 1k\n.ends\n";
        for (bad, why) in [
            (format!("t\nX1 a b nosuch\n{sub}"), "unknown subcircuit"),
            (format!("t\nX1 a s\n{sub}"), "connects 1 nodes"),
            (format!("t\nX1 a b c s\n{sub}"), "connects 3 nodes"),
            (format!("t\nX1\n{sub}"), "needs `X name"),
            (format!("t\nX1 a b s gain=2\n{sub}"), "has no parameters"),
            (
                "t\nX1 a b s r=2 q=1\n.subckt s a b r=1k\n.ends\n".into(),
                "has no parameter q (it has r)",
            ),
            (
                "t\nX1 a b s r=2 r=3\n.subckt s a b r=1k\n.ends\n".into(),
                "given twice",
            ),
            (
                "t\n.subckt s a b params: r=1k r=2k\n.ends\n".into(),
                "parameter r is listed twice",
            ),
            (
                "t\nX1 a b s\n.subckt s a b r={q}\nR1 a b {r}\n.ends\n".into(),
                "unknown parameter q",
            ),
            (
                "t\nX1 a {b} s\n.subckt s a b\n.ends\n".into(),
                "only parameter values",
            ),
            ("t\n.param\nR1 a 0 1\n".into(), "needs `name=value`"),
            ("t\n.param a\nR1 a 0 1\n".into(), "needs `={value}`"),
            ("t\nR1 a 0 {a}\n".into(), "unknown parameter a"),
            (
                "t\n.param a={b} b={a}\nR1 a 0 1\n".into(),
                "depend on each other",
            ),
            ("t\n.subckt s a a\n.ends\n".into(), "listed twice"),
            ("t\n.subckt s a 0\n.ends\n".into(), "ground"),
            ("t\n.subckt\n.ends\n".into(), "needs a name"),
            (
                "t\n.subckt s{x} a\n.ends\n".into(),
                "unsupported subcircuit name",
            ),
            ("t\n.subckt s a b\nR1 a b 1\n".into(), "missing its .ends"),
            (
                "t\n.subckt s a b\nR1 a b 1\n.end\n".into(),
                "missing its .ends",
            ),
            ("t\nR1 a 0 1\n.ends\n".into(), ".ends without"),
            ("t\n.subckt s a b\n.ends t\n".into(), "closes .subckt s"),
            (format!("t\n{sub}{sub}"), "defined twice"),
            (
                "t\n.subckt s a b\n.subckt t c\n.ends\n.ends\n".into(),
                "inside another",
            ),
            (
                "t\n.subckt s a b\n.tran 1u 1m\n.ends\nX1 a b s\n".into(),
                ".tran inside",
            ),
            (
                "t\n.subckt s a b\n.control\n.ends\n".into(),
                "missing its .ends",
            ),
            (
                "t\nX1 a b s\n.subckt s a b\nX1 a b s\n.ends\n".into(),
                "contains itself",
            ),
            (
                "t\nX1 a b s\n.subckt s a b\nX1 a b t\n.ends\n.subckt t a b\nX1 a b s\n.ends\n"
                    .into(),
                "contains itself",
            ),
            // A model local to a definition is not visible outside it.
            (
                "t\nD1 a 0 dm\n.subckt s a\n.model dm D()\n.ends\n".into(),
                "unknown diode model",
            ),
            // Two instances of one name would make the same elements.
            (
                format!("t\nX1 a b s\nX1 a 0 s\n{sub}"),
                "duplicate element name",
            ),
        ] {
            let err = parse(&bad).unwrap_err().to_string();
            assert!(err.contains(why), "{bad:?}: {err}");
        }
        // A one-kilobyte deck must not expand into millions of elements.
        let mut deck = String::from("t\nX1 a 0 s0\n");
        for level in 0..12 {
            deck.push_str(&format!(".subckt s{level} p q\n"));
            for i in 0..10 {
                deck.push_str(&format!("X{i} p q s{}\n", level + 1));
            }
            deck.push_str(".ends\n");
        }
        deck.push_str(".subckt s12 p q\nR1 p q 1k\n.ends\n");
        let start = std::time::Instant::now();
        let err = parse(&deck).unwrap_err().to_string();
        assert!(err.contains("more than"), "{err}");
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
        let mut deep = String::from("t\nX1 a 0 s0\n");
        for level in 0..40 {
            deep.push_str(&format!(
                ".subckt s{level} p q\nX1 p q s{}\n.ends\n",
                level + 1
            ));
        }
        deep.push_str(".subckt s40 p q\nR1 p q 1k\n.ends\n");
        let err = parse(&deep).unwrap_err().to_string();
        assert!(err.contains("deeper than 32"), "{err}");
    }

    #[test]
    fn behavioural_cards_parse_and_reject_what_is_wrong() {
        // Spacing around `=`, braces and quotes; inside a subcircuit,
        // probes name the instance's nodes and parameters bind there.
        let n = parse(
            "t\nv1 a 0 1\nb1 o 0 v = {2*v(a)}\nr1 o 0 1k\n\
             .subckt s p q params: k=1m\nb1 q 0 I='v(p)*k'\n.ends\n\
             x1 a y s k=2m\nr2 y 0 1k\n.end\n",
        )
        .unwrap();
        let op = crate::run_op(&n.circuit).unwrap();
        assert!((op.node_voltages["o"] - 2.0).abs() < 1e-6);
        // 2 mA from q through the source to ground.
        assert!((op.node_voltages["y"] + 2.0).abs() < 1e-6, "{op:?}");
        assert!((op.branch_currents["x1.b1"] - 2e-3).abs() < 1e-12);
        // POLY with one coefficient is a constant.
        let n = parse("t\ne1 o 0 poly(1) a 0 3\nr1 o 0 1k\nv1 a 0 1\n.end\n").unwrap();
        assert!((crate::run_op(&n.circuit).unwrap().node_voltages["o"] - 3.0).abs() < 1e-9);

        let err = |deck: &str| parse(deck).unwrap_err().to_string();
        for (card, want) in [
            ("b1 o 0 2", "V=expr` or `I=expr"),
            ("b1 o", "B name n+ n-"),
            ("b1 o 0 v=v(a", "without `)`"),
            ("b1 o 0 v=2*", "expression ends"),
            ("b1 o 0 v='v(a)", "odd `'`"),
            ("b1 o 0 v=v(a)*kk", "unknown parameter kk"),
            ("b1 o 0 v=nope(v(a))", "function nope"),
            ("e1 o 0 poly(0) a 0 1", "whole number"),
            ("e1 o 0 poly(2) a 0 1 2", "node pairs"),
            ("g1 o 0 poly(1) a 0", "at least one coefficient"),
            ("f1 o 0 poly(1) v1 1 ic=0", "initial conditions"),
            (".func sin(x) {x}", "built-in function sin"),
            (".func f(x, x) {x}", "given twice"),
            (".func f(x) {x+", "not closed"),
            (".func f(x) {x+}", "expression ends"),
            (".func f {x}", "name(args)"),
            (".func f(x) {f(x)}\nb1 o 0 v=f(1)", "function f"),
        ] {
            let e = err(&format!("t\nv1 a 0 1\n{card}\nr1 o 0 1k\n.end\n"));
            assert!(e.contains(want), "{card}: {e}");
        }
        // i() of an element without a branch current fails when simulated.
        let n = parse("t\nv1 a 0 1\nr1 a 0 1k\nb1 o 0 v=i(r1)\nr2 o 0 1k\n.end\n").unwrap();
        let e = crate::run_op(&n.circuit).unwrap_err().to_string();
        assert!(e.contains("i(r1) needs a voltage source"), "{e}");
        // Functions that double at every level, or nest without end, stop
        // with an error instead of exhausting memory or the stack.
        let mut deck = String::from("t\n.func f0(x) {x}\n");
        for k in 1..40 {
            deck.push_str(&format!(".func f{k}(x) {{f{0}(x)+f{0}(x)}}\n", k - 1));
        }
        deck.push_str("b1 o 0 v=f39(v(a))\nv1 a 0 1\nr1 o 0 1\n.end\n");
        assert!(
            err(&deck).contains("expands to more than"),
            "{}",
            err(&deck)
        );
        let mut deck = String::from("t\n.func f0(x) {x}\n");
        for k in 1..1000 {
            deck.push_str(&format!(".func f{k}(x) {{-(-f{}(x))}}\n", k - 1));
        }
        deck.push_str(".param p={f999(1)}\nr1 a 0 1\n.end\n");
        assert!(err(&deck).contains("deeper than"), "{}", err(&deck));
    }

    #[test]
    fn library_for_keeps_what_a_block_uses() {
        let lib = ".param g=2\n.model dx D\n.model dy D\n\
                   .subckt top a b\nX1 a m mid\nR1 m b {g}\n.ends\n\
                   .subckt mid a b\nD1 a b dx\n.ends\n\
                   .subckt other a\nD1 a 0 dy\n.ends\n";
        let text = library_for(lib, "TOP").unwrap();
        assert!(
            text.contains(".param g=2") && text.contains(".model dx"),
            "{text}"
        );
        assert!(
            text.contains(".subckt top") && text.contains(".subckt mid"),
            "{text}"
        );
        assert!(!text.contains("dy") && !text.contains("other"), "{text}");
        // What is kept still defines the block.
        let mut c = Circuit::new();
        parse_library(&text)
            .unwrap()
            .instantiate("top", "x", &["p".into(), "q".into()], &[], &mut c)
            .unwrap();
        assert_eq!(c.elements().len(), 2);
    }

    #[test]
    fn rejects_hostile_netlists() {
        for bad in [
            "t\nR1 a\n",
            "t\nR1 a b\n",
            "t\nR1 a b -5\n",
            "t\nR1 a b 1k\nR1 a b 2k\n",
            "t\nQ1 c b e model\n",
            "t\n.include evil.lib\n",
            "t\n+ 1k\n",
            "t\nV1 a 0 PULSE(1)\n",
            "t\nV1 a 0 PULSE(0 1) DC 1\n",
            "t\nD1 a 0 nomodel\n",
            "t\nD1 a 0 dm\n.model dm D(IS=1e-14 NBV=5)\n",
            "t\nD1 a 0 dm\n.model dm Q(IS=1e-14)\n",
            "t\nR1 a 0 1k\n.ac dec 0 1 10\n",
            "t\nR1 a 0 1k\n.ac log 10 1 10\n",
            "t\nR1 a b 1k\n.tran 1u\n",
            "t\nR1 a b 1e400\n",
            "t\nR1 a 0 1k\n.options gmin=1e-12\n",
            "t\nR1 a 0 1k\n.options reltol=0.5\n",
            "t\nR1 a 0 1k\n.options reltol\n",
            "t\nR1 a 0 1k\n.options noacct\n",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(parse("").is_ok());
        let n = parse(
            "t\nV1 a 0 DC 0 AC 1 90\nD1 a 0 dm\n.model dm D(IS=2e-14, N=1.5)\n.ac dec 10 1 1k\n",
        )
        .unwrap();
        assert_eq!(n.circuit.element("v1").unwrap().ac.unwrap().phase_deg, 90.0);
        assert!(matches!(n.analyses[0], Directive::Ac(_)));
    }

    #[test]
    fn initial_conditions_parse_and_round_trip() {
        let n = parse(
            "t\nV1 in 0 5\nR1 in out 1k\nC1 out 0 1u IC=2\nL1 out x 1m ic = 1m\nR2 x 0 10\n\
             .ic v(out)=2 V( x ) = 0.5\n.tran 10u 2m 0 10u UIC\n",
        )
        .unwrap();
        assert_eq!(n.circuit.element("c1").unwrap().ic, Some(2.0));
        assert_eq!(n.circuit.element("l1").unwrap().ic, Some(1e-3));
        let Directive::Tran(t) = &n.analyses[0] else {
            panic!("no .tran");
        };
        assert!(t.uic);
        assert_eq!(t.ic.get("out"), Some(&2.0));
        assert_eq!(t.ic.get("x"), Some(&0.5));
        let again = parse(&write("t", &n.circuit, &n.analyses)).unwrap();
        assert_eq!(again.analyses, n.analyses);
        assert_eq!(again.circuit, n.circuit);
        for bad in [
            "t\nC1 a 0 1u IC\n",
            "t\nC1 a 0 1u TC=2\n",
            "t\nR1 a 0 1k IC=1\n",
            "t\nC1 a 0 1u\n.ic v(a,b)=1\n",
            "t\nC1 a 0 1u\n.ic i(a)=1\n",
            "t\nC1 a 0 1u\n.ic v(a)\n",
            "t\nC1 a 0 1u\n.ic v(a)=x\n",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn options_reltol_reaches_every_tran_and_round_trips() {
        for text in [
            "t\nR1 a 0 1k\n.tran 1u 1m\n.options reltol=1e-5\n",
            "t\nR1 a 0 1k\n.OPTIONS RELTOL = 1e-5\n.tran 1u 1m\n",
        ] {
            let n = parse(text).unwrap();
            let Directive::Tran(t) = &n.analyses[0] else {
                panic!("{text}");
            };
            assert_eq!(t.reltol, Some(1e-5));
            let again = parse(&write("t", &n.circuit, &n.analyses)).unwrap();
            assert_eq!(again.analyses, n.analyses);
        }
        let n = parse("t\nR1 a 0 1k\n.tran 1u 1m\n").unwrap();
        assert!(!write("t", &n.circuit, &n.analyses).contains(".options"));
    }
}

/// `NPN(IS=.. BF=.. ...)` with every parameter that differs from the
/// default.
fn bjt_model_card(m: &BjtModel) -> String {
    use std::fmt::Write as _;
    let d = BjtModel::DEFAULT;
    let mut params = format!("IS={:e} BF={:e}", m.is, m.bf);
    for (key, v, default) in [
        ("NF", m.nf, d.nf),
        ("ISE", m.ise, d.ise),
        ("NE", m.ne, d.ne),
        ("BR", m.br, d.br),
        ("NR", m.nr, d.nr),
        ("ISC", m.isc, d.isc),
        ("NC", m.nc, d.nc),
        ("RB", m.rb, d.rb),
        ("RC", m.rc, d.rc),
        ("RE", m.re, d.re),
        ("CJE", m.cje, d.cje),
        ("VJE", m.vje, d.vje),
        ("MJE", m.mje, d.mje),
        ("CJC", m.cjc, d.cjc),
        ("VJC", m.vjc, d.vjc),
        ("MJC", m.mjc, d.mjc),
        ("FC", m.fc, d.fc),
        ("TF", m.tf, d.tf),
        ("TR", m.tr, d.tr),
        ("XTB", m.xtb, d.xtb),
        ("EG", m.eg, d.eg),
        ("XTI", m.xti, d.xti),
        ("KF", m.kf, d.kf),
        ("AF", m.af, d.af),
    ] {
        if v != default {
            let _ = write!(params, " {key}={v:e}");
        }
    }
    for (key, v) in [
        ("VAF", m.vaf),
        ("IKF", m.ikf),
        ("VAR", m.var),
        ("IKR", m.ikr),
    ] {
        if let Some(v) = v {
            let _ = write!(params, " {key}={v:e}");
        }
    }
    let kind = match m.polarity {
        Polarity::Npn => "NPN",
        Polarity::Pnp => "PNP",
    };
    format!("{kind}({params})")
}

/// `NMOS(...)` / `PMOS(...)` card body for `m` (non-default parameters).
fn mos_model_card(m: &MosModel) -> String {
    use std::fmt::Write as _;
    let d = MosModel::DEFAULT;
    let mut params = format!("LEVEL={}", m.level);
    let lambda = if m.level == 3 { d.lambda } else { m.lambda };
    let l3 = |v: f64, default: f64| if m.level == 3 { v } else { default };
    // A level-3 card with NSUB must state VTO, PHI and GAMMA (else they
    // would be derived from NSUB).
    if m.level == 3 && m.nsub > 0.0 {
        let _ = write!(
            params,
            " VTO={:e} PHI={:e} GAMMA={:e}",
            m.vto, m.phi, m.gamma
        );
    }
    // (Written above: compared with themselves, the loop skips them.)
    let stated = |v: f64, default: f64| {
        if m.level == 3 && m.nsub > 0.0 {
            v
        } else {
            default
        }
    };
    for (key, v, default) in [
        ("VTO", m.vto, stated(m.vto, d.vto)),
        ("GAMMA", m.gamma, stated(m.gamma, d.gamma)),
        ("PHI", m.phi, stated(m.phi, d.phi)),
        ("LAMBDA", lambda, d.lambda),
        ("RD", m.rd, d.rd),
        ("RS", m.rs, d.rs),
        ("CBD", m.cbd, d.cbd),
        ("CBS", m.cbs, d.cbs),
        ("IS", m.is, d.is),
        ("PB", m.pb, d.pb),
        ("CGSO", m.cgso, d.cgso),
        ("CGDO", m.cgdo, d.cgdo),
        ("CGBO", m.cgbo, d.cgbo),
        ("CJ", m.cj, d.cj),
        ("MJ", m.mj, d.mj),
        ("FC", m.fc, d.fc),
        ("U0", m.u0, d.u0),
        ("LD", m.ld, d.ld),
        ("RSH", m.rsh, d.rsh),
        // Level-3 parameters (a level-1 card cannot carry them).
        ("THETA", l3(m.theta, d.theta), d.theta),
        ("ETA", l3(m.eta, d.eta), d.eta),
        ("KAPPA", l3(m.kappa, d.kappa), d.kappa),
        ("VMAX", l3(m.vmax, d.vmax), d.vmax),
        ("DELTA", l3(m.delta, d.delta), d.delta),
        ("NFS", l3(m.nfs, d.nfs), d.nfs),
        ("XJ", l3(m.xj, d.xj), d.xj),
        ("NSUB", l3(m.nsub, d.nsub), d.nsub),
        ("KF", m.kf, d.kf),
        ("AF", m.af, d.af),
    ] {
        if v != default {
            let _ = write!(params, " {key}={v:e}");
        }
    }
    for (key, v) in [("KP", m.kp), ("TOX", m.tox)] {
        if let Some(v) = v {
            let _ = write!(params, " {key}={v:e}");
        }
    }
    let kind = match m.channel {
        Channel::N => "NMOS",
        Channel::P => "PMOS",
    };
    format!("{kind}({params})")
}

/// `NMOS(...)` / `PMOS(...)` card body of a BSIM card: what it states, a
/// few parameters per line.
fn bsim_model_card(level: u8, channel: Channel, params: &BTreeMap<String, f64>) -> String {
    use std::fmt::Write as _;
    let kind = match channel {
        Channel::N => "NMOS",
        Channel::P => "PMOS",
    };
    let mut text = format!("{kind}(LEVEL={level}");
    for (i, (k, v)) in params.iter().enumerate() {
        let sep = if i % 8 == 7 { "\n+ " } else { " " };
        let _ = write!(text, "{sep}{}=", k.to_ascii_uppercase());
        // `3.24` is version 3.2.4.
        let _ = if k == "version" {
            write!(text, "{v}")
        } else {
            write!(text, "{v:e}")
        };
    }
    text.push(')');
    text
}

/// SPICE type letter for element `name` of `kind`. A behavioural source
/// keeps an `E`/`G` name (written with `VALUE=`), and an `F`/`H` name when
/// it is a `POLY` of currents; any other is a `B` source.
fn type_letter(name: &str, kind: &ElementKind) -> char {
    if let ElementKind::Behavioural {
        current,
        expr,
        inputs,
    } = kind
    {
        let poly = expr.polynomial_terms().is_some();
        let by_current = !inputs.is_empty()
            && inputs
                .iter()
                .all(|q| matches!(q, crate::Quantity::Current(_)));
        let by_voltage = inputs
            .iter()
            .all(|q| matches!(q, crate::Quantity::Voltage(..)));
        return match (name.chars().next(), current) {
            (Some('e'), false) if !poly || by_voltage => 'e',
            (Some('g'), true) if !poly || by_voltage => 'g',
            (Some('f'), true) if poly && by_current => 'f',
            (Some('h'), false) if poly && by_current => 'h',
            _ => 'b',
        };
    }
    match kind {
        ElementKind::Resistor { .. } => 'r',
        ElementKind::Capacitor { .. } => 'c',
        ElementKind::Inductor { .. } => 'l',
        ElementKind::VoltageSource { .. } => 'v',
        ElementKind::CurrentSource { .. } => 'i',
        ElementKind::Diode { .. } => 'd',
        ElementKind::Bjt { .. } => 'q',
        ElementKind::Mosfet { .. }
        | ElementKind::Bsim3 { .. }
        | ElementKind::Bsim4 { .. }
        | ElementKind::Bsim4Access { .. } => 'm',
        ElementKind::Bsim4Junction { .. } => 'd',
        ElementKind::Vcvs { .. } => 'e',
        ElementKind::Vccs { .. } => 'g',
        ElementKind::Cccs { .. } => 'f',
        ElementKind::Ccvs { .. } => 'h',
        ElementKind::Behavioural { .. } => 'b',
        ElementKind::Switch {
            control: crate::SwitchControl::Voltage(..),
            ..
        } => 's',
        ElementKind::Switch { .. } => 'w',
        // SPICE has no fuse: it is written as its cold resistance.
        ElementKind::Fuse { .. } => 'r',
    }
}

/// Netlist card name of an element: its own name if it already starts with
/// the right type letter, otherwise prefixed with it (`led1` → `dled1`).
/// A device from a flattened subcircuit gets the letter and a dot
/// (`x1.r1` → `r.x1.r1`, as SPICE lists such devices), which [`parse`]
/// reads back as `x1.r1`.
pub fn card_name(name: &str, kind: &ElementKind) -> String {
    with_letter(name, type_letter(name, kind))
}

fn with_letter(name: &str, letter: char) -> String {
    if name.starts_with(letter) {
        name.to_owned()
    } else if name.starts_with('x') && name.contains('.') {
        format!("{letter}.{name}")
    } else {
        format!("{letter}{name}")
    }
}

/// The element name a card gives: `r.x1.r1` (a flattened subcircuit
/// device, see [`card_name`]) names `x1.r1`; anything else names itself.
fn own_name(card: &str) -> &str {
    match card.split_once('.') {
        Some((letter, path)) if letter.len() == 1 && path.starts_with('x') => path,
        _ => card,
    }
}

/// Writes `circuit` in the classic SPICE format accepted by [`parse`] (and by
/// other SPICE3-compatible simulators): numbers in plain exponent notation,
/// one `.model` card per diode, optional analysis cards, then `.end`.
pub fn write(title: &str, circuit: &Circuit, analyses: &[Directive]) -> String {
    write_with(title, circuit, "", analyses)
}

/// `dec 10 1e0 1e6`: the sweep of an `.ac` or `.noise` card.
fn sweep_text(a: &AcSpec) -> String {
    format!(
        "{} {} {:e} {:e}",
        match a.sweep {
            AcSweep::Dec => "dec",
            AcSweep::Oct => "oct",
            AcSweep::Lin => "lin",
        },
        a.points,
        a.fstart,
        a.fstop
    )
}

/// Whether `kind` is an `F` or `H` source that reads the current of
/// something other than a voltage source. SPICE only takes a voltage source
/// there, so such an element is written as a `B` source.
fn reads_other_current(circuit: &Circuit, kind: &ElementKind) -> bool {
    let (ElementKind::Cccs { ctrl, .. } | ElementKind::Ccvs { ctrl, .. }) = kind else {
        return false;
    };
    circuit
        .element(ctrl)
        .is_some_and(|e| !matches!(e.kind, ElementKind::VoltageSource { .. }))
}

/// Card names of a circuit's elements ([`card_name`]). Two elements whose
/// names meet once the type letter is there (`led1` and `dled1`) are kept
/// apart by a number.
fn card_names(circuit: &Circuit) -> BTreeMap<&str, String> {
    let mut out = BTreeMap::new();
    let mut taken = std::collections::BTreeSet::new();
    let mut changed = Vec::new();
    for e in circuit.elements() {
        let name = if reads_other_current(circuit, &e.kind) {
            with_letter(&e.name, 'b')
        } else {
            card_name(&e.name, &e.kind)
        };
        if name == e.name {
            taken.insert(name.clone());
            out.insert(e.name.as_str(), name);
        } else {
            changed.push((e.name.as_str(), name));
        }
    }
    for (own, name) in changed {
        let mut free = name.clone();
        let mut k = 2_usize;
        while !taken.insert(free.clone()) {
            free = format!("{name}_{k}");
            k += 1;
        }
        out.insert(own, free);
    }
    out
}

/// Writes the element cards of circuits: of a whole deck, or of the
/// `.subckt` bodies of one deck, which then share their foundry models.
#[derive(Debug, Default)]
pub struct CardWriter {
    /// Models of a foundry card go to `shared` rather than beside the
    /// transistors, so that every body can use them.
    share: bool,
    shared: String,
    bsim3_cards: Vec<(Arc<Bsim3Card>, String)>,
    bsim4_cards: Vec<(Arc<Bsim4Card>, String)>,
}

/// Cards of one circuit (see [`CardWriter::write`]), one per line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cards {
    pub elements: String,
    /// The `.model` cards of `elements`.
    pub models: String,
}

impl CardWriter {
    /// A writer for the bodies of one deck: BSIM models, which are long and
    /// used by many transistors, are collected in [`Self::shared_models`].
    pub fn for_bodies() -> Self {
        Self {
            share: true,
            ..Self::default()
        }
    }

    /// `.model` cards that every circuit written so far may use, for the
    /// top level of the deck.
    pub fn shared_models(&self) -> &str {
        &self.shared
    }

    /// The name of a foundry model by its place among all of them.
    fn shared_name(&self, element: &str) -> String {
        if self.share {
            format!(
                "bsim_{}",
                self.bsim3_cards.len() + self.bsim4_cards.len() + 1
            )
        } else {
            format!("mm_{element}")
        }
    }

    /// Cards of `circuit`, each element under its [`card_name`]. `value`
    /// may put a text such as `{c1}` in place of the value of a resistor,
    /// capacitor, inductor or DC source; it gets the card's name.
    pub fn write(
        &mut self,
        circuit: &Circuit,
        value: &mut dyn FnMut(&str, f64) -> Option<String>,
    ) -> Cards {
        use std::fmt::Write as _;
        let node = |id: crate::NodeId| circuit.node_name(id).unwrap_or("0").to_owned();
        let mut out = String::new();
        let mut models = String::new();
        let names = card_names(circuit);
        for e in circuit.elements() {
            let name = names.get(e.name.as_str()).cloned().unwrap_or_default();
            let (p, n) = (node(e.nodes.0), node(e.nodes.1));
            let mut number = |v: f64| value(&name, v).unwrap_or_else(|| format!("{v:e}"));
            let ctrl_name = |c: &str| names.get(c).cloned().unwrap_or_else(|| c.to_owned());
            let body = match &e.kind {
                ElementKind::Resistor { ohms } => match e.tc {
                    Some(tc) => format!("{} TC1={:e} TC2={:e}", number(*ohms), tc.tc1, tc.tc2),
                    None => number(*ohms),
                },
                ElementKind::Capacitor { farads } => match e.ic {
                    Some(ic) => format!("{} IC={ic:e}", number(*farads)),
                    None => number(*farads),
                },
                ElementKind::Inductor { henries } => match e.ic {
                    Some(ic) => format!("{} IC={ic:e}", number(*henries)),
                    None => number(*henries),
                },
                ElementKind::VoltageSource { wave } | ElementKind::CurrentSource { wave } => {
                    let mut b = match *wave {
                        Waveform::Dc { value } => format!("DC {}", number(value)),
                        Waveform::Pulse {
                            v1,
                            v2,
                            delay,
                            rise,
                            fall,
                            width,
                            period,
                        } => format!(
                            "PULSE({v1:e} {v2:e} {delay:e} {rise:e} {fall:e} {width:e} {period:e})"
                        ),
                        Waveform::Sine {
                            offset,
                            amplitude,
                            freq,
                            delay,
                            damping,
                        } => {
                            format!("SIN({offset:e} {amplitude:e} {freq:e} {delay:e} {damping:e})")
                        }
                    };
                    if let Some(ac) = e.ac {
                        let _ = write!(b, " AC {:e} {:e}", ac.magnitude, ac.phase_deg);
                    }
                    b
                }
                ElementKind::Diode { model } => {
                    let m = format!("dm_{}", e.name);
                    let mut params = format!("IS={:e} N={:e}", model.is, model.n);
                    if model.xti != DiodeModel::DEFAULT.xti {
                        let _ = write!(params, " XTI={:e}", model.xti);
                    }
                    let d = DiodeModel::DEFAULT;
                    for (key, v, default) in [
                        ("EG", model.eg, d.eg),
                        ("RS", model.rs, d.rs),
                        ("CJO", model.cjo, d.cjo),
                        ("VJ", model.vj, d.vj),
                        ("M", model.m, d.m),
                        ("FC", model.fc, d.fc),
                        ("TT", model.tt, d.tt),
                        ("IBV", model.ibv, d.ibv),
                        ("KF", model.kf, d.kf),
                        ("AF", model.af, d.af),
                    ] {
                        if v != default {
                            let _ = write!(params, " {key}={v:e}");
                        }
                    }
                    if let Some(bv) = model.bv {
                        let _ = write!(params, " BV={bv:e}");
                    }
                    let _ = writeln!(models, ".model {m} D({params})");
                    m
                }
                ElementKind::Bjt { model, .. } => {
                    let m = format!("qm_{}", e.name);
                    let _ = writeln!(models, ".model {m} {}", bjt_model_card(model));
                    m
                }
                ElementKind::Mosfet {
                    model, geometry, ..
                } => {
                    let m = format!("mm_{}", e.name);
                    let _ = writeln!(models, ".model {m} {}", mos_model_card(model));
                    let g = geometry;
                    let mut card = format!("{m} L={:e} W={:e}", g.l, g.w);
                    for (key, v, default) in [
                        ("AD", g.ad, 0.0),
                        ("AS", g.as_, 0.0),
                        ("NRD", g.nrd, 1.0),
                        ("NRS", g.nrs, 1.0),
                    ] {
                        if v != default {
                            let _ = write!(card, " {key}={v:e}");
                        }
                    }
                    card
                }
                ElementKind::Bsim3 { card, geometry, .. } => {
                    // Transistors of one model share its card.
                    let known = self
                        .bsim3_cards
                        .iter()
                        .find(|(c, _)| Arc::ptr_eq(c, card) || c == card);
                    let m = if let Some((_, m)) = known {
                        m.clone()
                    } else {
                        let m = self.shared_name(&e.name);
                        let text = bsim_model_card(49, card.channel, &card.params);
                        let _ = writeln!(self.models(&mut models), ".model {m} {text}");
                        self.bsim3_cards.push((Arc::clone(card), m.clone()));
                        m
                    };
                    let g = geometry;
                    let mut text = format!("{m} L={:e} W={:e}", g.l, g.w);
                    for (key, v, default) in [
                        ("AD", g.ad, 0.0),
                        ("AS", g.as_, 0.0),
                        ("PD", g.pd, 0.0),
                        ("PS", g.ps, 0.0),
                        ("NRD", g.nrd, 1.0),
                        ("NRS", g.nrs, 1.0),
                        ("M", g.m, 1.0),
                    ] {
                        if v != default {
                            let _ = write!(text, " {key}={v:e}");
                        }
                    }
                    text
                }
                ElementKind::Bsim4 { card, geometry, .. } => {
                    let known = self
                        .bsim4_cards
                        .iter()
                        .find(|(c, _)| Arc::ptr_eq(c, card) || c == card);
                    let m = if let Some((_, m)) = known {
                        m.clone()
                    } else {
                        let m = self.shared_name(&e.name);
                        let text = bsim_model_card(54, card.channel, &card.params);
                        let _ = writeln!(self.models(&mut models), ".model {m} {text}");
                        self.bsim4_cards.push((Arc::clone(card), m.clone()));
                        m
                    };
                    let mut text = m;
                    for key in INSTANCE_PARAMS {
                        if let Some(v) = geometry.stated(key) {
                            let _ = write!(text, " {}={v:e}", key.to_ascii_uppercase());
                        }
                    }
                    text
                }
                // The solver's own elements are never part of a deck.
                ElementKind::Bsim4Access { .. } | ElementKind::Bsim4Junction { .. } => continue,
                ElementKind::Vcvs { gain, ctrl } | ElementKind::Vccs { gm: gain, ctrl } => {
                    format!("{} {} {gain:e}", node(ctrl.0), node(ctrl.1))
                }
                ElementKind::Cccs { gain, ctrl } if reads_other_current(circuit, &e.kind) => {
                    format!("I={gain:e}*i({})", ctrl_name(ctrl))
                }
                ElementKind::Ccvs { r, ctrl } if reads_other_current(circuit, &e.kind) => {
                    format!("V={r:e}*i({})", ctrl_name(ctrl))
                }
                ElementKind::Cccs { gain, ctrl } | ElementKind::Ccvs { r: gain, ctrl } => {
                    format!("{} {gain:e}", ctrl_name(ctrl))
                }
                ElementKind::Behavioural { expr, inputs, .. }
                    if name.starts_with(['e', 'f', 'g', 'h'])
                        && expr.polynomial_terms().is_some() =>
                {
                    let (dims, coefficients) = expr.polynomial_terms().unwrap_or_default();
                    let mut b = format!("POLY({dims})");
                    for q in inputs {
                        let _ = match q {
                            crate::Quantity::Voltage(a, c) => {
                                write!(b, " {} {}", node(*a), node(*c))
                            }
                            crate::Quantity::Current(c) => write!(b, " {}", ctrl_name(c)),
                        };
                    }
                    for c in coefficients {
                        let _ = write!(b, " {c:e}");
                    }
                    b
                }
                ElementKind::Behavioural {
                    current,
                    expr,
                    inputs,
                } => {
                    let probe = |k: usize| match inputs.get(k) {
                        Some(crate::Quantity::Voltage(a, b)) if b.0 == 0 => {
                            format!("v({})", node(*a))
                        }
                        Some(crate::Quantity::Voltage(a, b)) => {
                            format!("v({},{})", node(*a), node(*b))
                        }
                        Some(crate::Quantity::Current(c)) => format!("i({})", ctrl_name(c)),
                        None => "0".to_owned(),
                    };
                    let key = match (name.chars().next(), current) {
                        (Some('e' | 'g'), _) => "VALUE",
                        (_, true) => "I",
                        (_, false) => "V",
                    };
                    format!("{key}={}", expr.to_text(&probe))
                }
                ElementKind::Switch { model, control, on } => {
                    let m = format!("swm_{}", e.name);
                    let (ty, t, h, ctrl) = match control {
                        crate::SwitchControl::Voltage(a, b) => {
                            ("SW", "VT", "VH", format!("{} {}", node(*a), node(*b)))
                        }
                        crate::SwitchControl::Current(c) => ("CSW", "IT", "IH", ctrl_name(c)),
                    };
                    let _ = writeln!(
                        models,
                        ".model {m} {ty}({t}={:e} {h}={:e} RON={:e} ROFF={:e})",
                        model.vt, model.vh, model.ron, model.roff
                    );
                    format!("{ctrl} {m}{}", if *on { " ON" } else { "" })
                }
                ElementKind::Fuse { model, blown } => {
                    let _ = writeln!(
                        out,
                        "* {}: fuse (imin {:e} A, I2t {:e} A2s{}), written as its cold resistance",
                        e.name,
                        model.imin,
                        model.i2t,
                        if *blown { ", blown" } else { "" }
                    );
                    if *blown {
                        format!("{:e}", crate::FUSE_OPEN_OHMS)
                    } else {
                        format!("{:e}", model.r)
                    }
                }
            };
            let terminals = match &e.kind {
                ElementKind::Bjt { base, .. } => format!("{p} {} {n}", node(*base)),
                ElementKind::Mosfet { gate, bulk, .. }
                | ElementKind::Bsim3 { gate, bulk, .. }
                | ElementKind::Bsim4 { gate, bulk, .. } => {
                    format!("{p} {} {n} {}", node(*gate), node(*bulk))
                }
                _ => format!("{p} {n}"),
            };
            if let Some(n) = e.noise {
                let _ = writeln!(
                    out,
                    "* {name}: adds {:e} A/rtHz of noise (1/f corner {:e} Hz), which a deck cannot carry",
                    n.white, n.corner
                );
            }
            let _ = writeln!(out, "{name} {terminals} {body}");
        }
        Cards {
            elements: out,
            models,
        }
    }

    /// Where a foundry model is written: with its circuit or for all.
    fn models<'a>(&'a mut self, own: &'a mut String) -> &'a mut String {
        if self.share { &mut self.shared } else { own }
    }
}

/// The cards of `analyses`, one per line, with the `.options` and `.ic`
/// cards their transients need; node names given by `node` and element
/// names by `part`.
pub fn analysis_cards(
    analyses: &[Directive],
    node: &dyn Fn(&str) -> String,
    part: &dyn Fn(&str) -> String,
) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    if let Some(r) = analyses.iter().find_map(|a| match a {
        Directive::Tran(t) => t.reltol,
        _ => None,
    }) {
        let _ = writeln!(out, ".options reltol={r:e}");
    }
    if let Some(ic) = analyses.iter().find_map(|a| match a {
        Directive::Tran(t) if !t.ic.is_empty() => Some(&t.ic),
        _ => None,
    }) {
        let items: Vec<String> = ic
            .iter()
            .map(|(n, v)| format!("v({})={v:e}", node(n)))
            .collect();
        let _ = writeln!(out, ".ic {}", items.join(" "));
    }
    for a in analyses {
        let _ = writeln!(out, "{}", analysis_card(a, node, part));
    }
    out
}

/// The card of an analysis, with node names given by `node` and element
/// names by `part`.
fn analysis_card(
    a: &Directive,
    node: &dyn Fn(&str) -> String,
    part: &dyn Fn(&str) -> String,
) -> String {
    match a {
        Directive::Op => ".op".to_owned(),
        Directive::Tran(t) => format!(
            ".tran {:e} {:e}{}",
            t.tstep,
            t.tstop,
            if t.uic {
                // tstart 0 and tmax = tstep, so `uic` lands in its slot.
                format!(" 0 {:e} uic", t.tstep)
            } else {
                String::new()
            }
        ),
        Directive::Dc(d) => format!(
            ".dc {} {:e} {:e} {:e}",
            part(&d.source),
            d.start,
            d.stop,
            d.step
        ),
        Directive::Ac(a) => format!(".ac {}", sweep_text(a)),
        Directive::Noise(n) => format!(
            ".noise v({}{}) {} {}",
            node(&n.output),
            n.reference
                .as_ref()
                .map_or_else(String::new, |r| format!(",{}", node(r))),
            part(&n.input),
            sweep_text(&n.sweep)
        ),
        Directive::Fourier(f) => {
            let signals: Vec<String> = f
                .signals
                .iter()
                .map(|s| crate::measure::rename(s, node, part))
                .collect();
            format!(".four {:e} {}", f.freq, signals.join(" "))
        }
    }
}

/// The first line of a deck.
pub fn title_line(title: &str) -> String {
    let title: String = title.chars().filter(|c| !c.is_control()).collect();
    match title.trim() {
        "" => "untitled\n".to_owned(),
        t => format!("{t}\n"),
    }
}

/// [`write`] with extra cards (e.g. `X` instances and the `.subckt`
/// definitions they use) after the elements and their models.
pub fn write_with(title: &str, circuit: &Circuit, cards: &str, analyses: &[Directive]) -> String {
    use std::fmt::Write as _;
    let mut out = title_line(title);
    let own = CardWriter::default().write(circuit, &mut |_, _| None);
    out.push_str(&own.elements);
    out.push_str(&own.models);
    let names = card_names(circuit);
    for line in cards.lines() {
        let line = line.trim_end();
        if !line.is_empty() {
            let _ = writeln!(out, "{line}");
        }
    }
    if circuit.temperature() != DEFAULT_TEMP_C {
        let _ = writeln!(out, ".temp {:e}", circuit.temperature());
    }
    if circuit.nominal_temperature() != DEFAULT_TEMP_C {
        let _ = writeln!(out, ".options tnom={:e}", circuit.nominal_temperature());
    }
    let part = |n: &str| names.get(n).cloned().unwrap_or_else(|| n.to_owned());
    out.push_str(&analysis_cards(analyses, &str::to_owned, &part));
    out.push_str(".end\n");
    out
}

#[cfg(test)]
mod writer_tests {
    use super::*;

    /// Included files of the golden decks, relative to the including file.
    struct Golden;

    impl Source for Golden {
        fn read(
            &mut self,
            from: Option<&str>,
            path: &str,
        ) -> std::result::Result<(String, String), String> {
            let dir = from.and_then(|f| f.rsplit_once('/')).map_or("", |(d, _)| d);
            let name = if dir.is_empty() {
                path.to_owned()
            } else {
                format!("{dir}/{path}")
            };
            let full = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/");
            let text =
                std::fs::read_to_string(format!("{full}{name}")).map_err(|e| e.to_string())?;
            Ok((name, text))
        }
    }

    #[test]
    fn written_netlists_parse_back_to_the_same_circuit() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "cir") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let a = parse_with(&text, &mut Golden).unwrap();
            let written = write(&a.title, &a.circuit, &a.analyses);
            let b =
                parse(&written).unwrap_or_else(|e| panic!("{}: {e}\n{written}", path.display()));
            assert_eq!(a.circuit, b.circuit, "{}\n{written}", path.display());
            assert_eq!(a.analyses, b.analyses, "{}", path.display());
            assert_eq!(a.title, b.title);
            checked += 1;
        }
        assert!(checked >= 10);
    }

    #[test]
    fn card_names_get_a_type_letter_only_when_needed() {
        let d = ElementKind::Diode {
            model: DiodeModel::default(),
        };
        assert_eq!(card_name("d1", &d), "d1");
        assert_eq!(card_name("led1", &d), "dled1");
        let e = ElementKind::Vcvs {
            gain: 1.0,
            ctrl: (crate::NodeId(0), crate::NodeId(0)),
        };
        assert_eq!(card_name("u1", &e), "eu1");
    }
}
