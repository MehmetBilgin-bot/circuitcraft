//! `sim.monte_carlo`: one analysis repeated with every toleranced part
//! drawn at random, and the statistics of what comes out (D47).
//!
//! Every drawn value depends only on the seed, the run number and the
//! name of what varies, so a run gives the same circuit on any machine
//! and with any number of threads, and adding a part does not change what
//! the others draw.

use super::step::{op_signal, put};
use super::{measure as script, sim, str_param};
use crate::registry::CommandSpec;
use crate::{EngineError, Result, Session};
use cc_doc::{ComponentKind, SourceWave};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Most runs of one command.
pub const MAX_RUNS: usize = 2_000;
/// Most signals followed.
pub const MAX_SIGNALS: usize = 8;
/// Most measurements taken.
pub const MAX_MEASURES: usize = 16;
/// Most sample curves returned per signal.
pub const MAX_CURVES: usize = 50;
/// Points per returned curve (and transient points per run).
const CURVE_POINTS: usize = 1_000;
/// Worker threads at most.
const MAX_THREADS: usize = 16;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "sim.monte_carlo",
        category: "simulation",
        summary: "Monte Carlo tolerance analysis: repeat an analysis with part values drawn at random within their tolerances (each part's tol parameter in %, default tolerances per kind, and any parameter listed in vary); returns mean, sigma, min, max, percentiles, histogram and yield of each measurement, which parts it depends on, and the band of curves. The same seed gives the same runs.",
        mutates: false,
        input_schema: json!({
            "type": "object",
            "required": ["analysis", "signals"],
            "properties": {
                "analysis": { "type": "string", "enum": ["sim.run_op", "sim.run_tran", "sim.run_ac", "sim.run_dc", script::ID] },
                "params": { "type": "object", "description": "Parameters of the analysis, as for the command itself (no signals)" },
                "signals": { "type": "array", "items": { "type": "string", "maxLength": 200 },
                             "minItems": 1, "maxItems": MAX_SIGNALS,
                             "description": "v(net), i(element) …; for sim.measure the names of its measurements, whose LOW= and HIGH= are the limits of the yield" },
                "runs": { "type": "integer", "minimum": 2, "maximum": MAX_RUNS, "description": "Random circuits (default 200)" },
                "seed": { "type": "integer", "minimum": 0, "maximum": 9007199254740991u64, "description": "Default 1" },
                "distribution": { "type": "string", "enum": ["gaussian", "uniform"],
                    "description": "gaussian (default): the tolerance is 3 sigma and nothing lies outside it; uniform: anywhere in the tolerance band" },
                "tolerance": { "type": "object", "description": "Tolerance in % of parts without a tol parameter of their own (default 0)",
                    "properties": { "resistor": tol_schema(), "capacitor": tol_schema(), "inductor": tol_schema() },
                    "additionalProperties": false },
                "vary": { "type": "array", "maxItems": 256, "description": "More quantities to draw: a part's value or, with param, one of its parameters, within tol (%) or within ± abs in its own unit (U1 vos ± 5e-3)",
                    "items": { "type": "object", "required": ["ref"], "properties": {
                        "ref": { "type": "string", "maxLength": 200 },
                        "param": { "type": "string", "maxLength": 32 },
                        "tol": tol_schema(),
                        "abs": { "type": "number", "exclusiveMinimum": 0 } },
                        "additionalProperties": false } },
                "measures": { "type": "array", "maxItems": MAX_MEASURES,
                    "description": "What to collect from every run. Default: op value; tran and dc final; ac peak and bandwidth, of each signal",
                    "items": { "type": "object", "required": ["signal", "what"], "properties": {
                        "signal": { "type": "string", "maxLength": 200 },
                        "what": { "type": "string", "enum": ["value", "final", "min", "max", "pp", "mean", "rms", "at", "cross", "bandwidth"],
                            "description": "value (op); final, min, max, pp (max - min), mean, rms; at: the value at time, sweep value or frequency x; cross: the first time or sweep value where the signal crosses level; bandwidth (ac): upper -3 dB frequency. AC levels are in dB, and max is the peak gain" },
                        "x": { "type": "number" },
                        "level": { "type": "number" },
                        "low": { "type": "number", "description": "Smallest acceptable value (for the yield)" },
                        "high": { "type": "number", "description": "Largest acceptable value" } },
                        "additionalProperties": false } },
                "curves": { "type": "integer", "minimum": 0, "maximum": MAX_CURVES, "description": "Sample curves to return per signal (default 0)" }
            },
            "additionalProperties": false
        }),
        output_schema: json!({
            "type": "object",
            "properties": {
                "runs": { "type": "integer" },
                "failed": { "type": "integer", "description": "Runs whose circuit did not solve (left out)" },
                "first_failure": { "type": "string" },
                "yield": { "type": "number", "description": "Fraction of the runs within the limits of every measurement" },
                "varied": { "type": "array", "items": { "type": "object", "properties": {
                    "name": { "type": "string" }, "nominal": { "type": "number" },
                    "spread": { "type": "number", "description": "Half width of the band, in the quantity's unit" } } } },
                "measures": { "type": "array", "items": { "type": "object", "properties": {
                    "signal": { "type": "string" }, "what": { "type": "string" },
                    "unit": { "type": "string", "description": "sim.measure only" },
                    "nominal": { "type": ["number", "null"] },
                    "count": { "type": "integer", "description": "Runs that have this measurement" },
                    "mean": { "type": "number" }, "sigma": { "type": "number" },
                    "min": { "type": "number" }, "max": { "type": "number" },
                    "p5": { "type": "number" }, "p50": { "type": "number" }, "p95": { "type": "number" },
                    "yield": { "type": "number", "description": "Fraction of the runs within low..high" },
                    "histogram": { "type": "object", "properties": {
                        "low": { "type": "number" }, "high": { "type": "number" },
                        "counts": { "type": "array", "items": { "type": "integer" } } } },
                    "sensitivity": { "type": "array", "description": "Correlation (-1..1) with each varied quantity, strongest first",
                        "items": { "type": "object", "properties": {
                            "name": { "type": "string" }, "correlation": { "type": "number" } } } } } } },
                "x": { "type": "array", "items": { "type": "number" }, "description": "Time, sweep value or frequency of the curves (none for op)" },
                "bands": { "type": "object", "description": "Per signal: nominal, min and max over the runs (dB for ac), and sample curves" }
            }
        }),
        handler: run,
    }]
}

fn tol_schema() -> Value {
    json!({ "type": "number", "minimum": 0, "maximum": 99 })
}

/// One quantity that is drawn at random.
#[derive(Debug, Clone)]
struct Varied {
    part: String,
    param: Option<String>,
    nominal: f64,
    /// Half width of the band.
    spread: f64,
}

impl Varied {
    /// `R1` or `U1.vos`.
    fn name(&self) -> String {
        match &self.param {
            Some(p) => format!("{}.{p}", self.part),
            None => self.part.clone(),
        }
    }
}

/// A measurement asked for.
#[derive(Debug, Clone)]
struct Measure {
    signal: String,
    what: String,
    x: Option<f64>,
    level: Option<f64>,
    low: Option<f64>,
    high: Option<f64>,
}

impl Measure {
    fn has_limits(&self) -> bool {
        self.low.is_some() || self.high.is_some()
    }

    fn passes(&self, y: f64) -> bool {
        self.low.is_none_or(|l| y >= l) && self.high.is_none_or(|h| y <= h)
    }
}

/// 64-bit FNV-1a hash, to give every varied quantity its own stream.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// One step of the SplitMix64 generator (S. Vigna's public-domain
/// description; G. Steele, D. Lea, C. Flood, OOPSLA 2014).
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Uniform in `[0, 1)` with 53 random bits.
fn unit(state: &mut u64) -> f64 {
    (splitmix(state) >> 11) as f64 / (1u64 << 53) as f64
}

/// Position in the tolerance band, −1..1, of quantity `name` in `run`.
fn draw(seed: u64, run: usize, name: &str, gaussian: bool) -> f64 {
    let mut state = seed ^ fnv(name);
    let mixed = splitmix(&mut state);
    let mut state = mixed ^ (run as u64).wrapping_mul(0xd6e8_feb8_6659_fd93);
    if !gaussian {
        return 2.0 * unit(&mut state) - 1.0;
    }
    // Box-Muller, with draws beyond 3 sigma repeated (0.3 % of them).
    for _ in 0..64 {
        let r = (-2.0 * (1.0 - unit(&mut state)).ln()).sqrt();
        let z = r * (std::f64::consts::TAU * unit(&mut state)).cos();
        if z.abs() <= 3.0 {
            return z / 3.0;
        }
    }
    0.0
}

/// The varied quantities of the design and the command's `vary` list.
fn varied(s: &Session, p: &Value) -> Result<Vec<Varied>> {
    let sch = &s.doc.schematic;
    let mut out: BTreeMap<String, Varied> = BTreeMap::new();
    let default = |kind: &str| {
        p.get("tolerance")
            .and_then(|t| t.get(kind))
            .and_then(Value::as_f64)
    };
    for c in sch.components.values() {
        let kind = match c.kind {
            ComponentKind::Resistor => "resistor",
            ComponentKind::Capacitor => "capacitor",
            ComponentKind::Inductor => "inductor",
            _ => continue,
        };
        let tol = c.params.get("tol").copied().or_else(|| default(kind));
        if let Some(tol) = tol.filter(|t| *t > 0.0) {
            let nominal = value_of(s, &c.reference)?;
            let v = Varied {
                part: c.reference.clone(),
                param: None,
                nominal,
                spread: nominal.abs() * tol / 100.0,
            };
            out.insert(v.name(), v);
        }
    }
    let extra = p.get("vary").and_then(Value::as_array);
    for e in extra.into_iter().flatten() {
        let r = str_param(e, "ref")?;
        let param = e.get("param").and_then(Value::as_str);
        let c = sch
            .components
            .get(r)
            .ok_or_else(|| EngineError::InvalidParams(format!("vary: no component {r:?}")))?;
        let nominal = match param {
            None => value_of(s, r)?,
            Some(name) => {
                let name = name.to_ascii_lowercase();
                c.params
                    .get(&name)
                    .copied()
                    .or_else(|| crate::component_default(c, &name))
                    .ok_or_else(|| {
                        EngineError::InvalidParams(format!(
                            "vary: {r} has no value for parameter {name:?}; set it first"
                        ))
                    })?
            }
        };
        let number = |key: &str| e.get(key).and_then(Value::as_f64);
        let spread = match (number("tol"), number("abs")) {
            (Some(t), None) => nominal.abs() * t / 100.0,
            (None, Some(a)) => a,
            _ => {
                return Err(EngineError::InvalidParams(format!(
                    "vary: {r} needs either tol (%) or abs"
                )));
            }
        };
        let v = Varied {
            part: r.to_owned(),
            param: param.map(str::to_ascii_lowercase),
            nominal,
            spread,
        };
        if spread > 0.0 {
            out.insert(v.name(), v);
        } else if number("tol") == Some(0.0) {
            out.remove(&v.name());
        } else {
            return Err(EngineError::InvalidParams(format!(
                "vary: {} is 0, so a tolerance in % leaves it unchanged; use abs",
                v.name()
            )));
        }
    }
    if out.is_empty() {
        return Err(EngineError::InvalidParams(
            "nothing varies: set a part's tol parameter, or give tolerance or vary".into(),
        ));
    }
    Ok(out.into_values().collect())
}

/// The value of part `r` as a number.
fn value_of(s: &Session, r: &str) -> Result<f64> {
    let c = s
        .doc
        .schematic
        .components
        .get(r)
        .ok_or_else(|| EngineError::InvalidParams(format!("no component {r:?}")))?;
    match (c.kind, &c.source, c.value.as_deref()) {
        (
            ComponentKind::Resistor
            | ComponentKind::Capacitor
            | ComponentKind::Inductor
            | ComponentKind::Vcvs
            | ComponentKind::Vccs,
            _,
            Some(v),
        )
        | (ComponentKind::VoltageSource | ComponentKind::CurrentSource, None, Some(v)) => {
            crate::convert::check_value(v)
        }
        (_, Some(SourceWave::Dc { value }), _) => Ok(*value),
        (kind, ..) => Err(EngineError::Unsupported(format!(
            "varying the value of {r} ({}); vary one of its parameters with \"param\"",
            kind.as_str()
        ))),
    }
}

/// Puts `v` into the varied quantity of `s`.
fn apply(s: &mut Session, q: &Varied, v: f64) -> Result<()> {
    if let Some(name) = &q.param {
        return Ok(s.doc.schematic.set_param(&q.part, name, Some(v))?);
    }
    if let Some(c) = s.doc.schematic.components.get_mut(&q.part) {
        match &mut c.source {
            Some(SourceWave::Dc { value }) => *value = v,
            _ => c.value = Some(crate::spice_io::part_value(v)),
        }
    }
    Ok(())
}

fn measures(p: &Value, analysis: &str, signals: &[String]) -> Result<Vec<Measure>> {
    let given = p.get("measures").and_then(Value::as_array);
    let mut out = Vec::new();
    for m in given.into_iter().flatten() {
        let number = |key: &str| m.get(key).and_then(Value::as_f64);
        let signal = str_param(m, "signal")?.trim().to_ascii_lowercase();
        if !signals.contains(&signal) {
            return Err(EngineError::InvalidParams(format!(
                "measures: {signal:?} is not one of the signals"
            )));
        }
        let m = Measure {
            signal,
            what: str_param(m, "what")?.to_owned(),
            x: number("x"),
            level: number("level"),
            low: number("low"),
            high: number("high"),
        };
        let fits = match m.what.as_str() {
            "value" => matches!(analysis, "sim.run_op" | script::ID),
            "bandwidth" => analysis == "sim.run_ac",
            "mean" | "rms" => matches!(analysis, "sim.run_tran" | "sim.run_dc"),
            _ => !matches!(analysis, "sim.run_op" | script::ID),
        };
        if !fits {
            return Err(EngineError::InvalidParams(format!(
                "measures: {:?} does not apply to {analysis}",
                m.what
            )));
        }
        if (m.what == "at" && m.x.is_none()) || (m.what == "cross" && m.level.is_none()) {
            return Err(EngineError::InvalidParams(
                "measures: \"at\" needs x and \"cross\" needs level".into(),
            ));
        }
        out.push(m);
    }
    if out.is_empty() {
        let defaults: &[&str] = match analysis {
            "sim.run_op" | script::ID => &["value"],
            "sim.run_ac" => &["max", "bandwidth"],
            _ => &["final"],
        };
        for signal in signals {
            for what in defaults {
                out.push(Measure {
                    signal: signal.clone(),
                    what: (*what).to_owned(),
                    x: None,
                    level: None,
                    low: None,
                    high: None,
                });
            }
        }
    }
    Ok(out)
}

/// A curve: ascending x values and one y per x (dB for AC).
type Curve = (Vec<f64>, Vec<f64>);

/// The followed signals of a finished run, by position in `signals`; one
/// point each for an operating point.
fn curves_of(run: &Session, analysis: &str, signals: &[String]) -> Result<Vec<Curve>> {
    let unknown = |sig: &str| EngineError::InvalidParams(format!("unknown signal {sig:?}"));
    signals
        .iter()
        .map(|sig| match analysis {
            "sim.run_op" => {
                let y = run.last_op.as_ref().and_then(|op| op_signal(op, sig));
                Ok((vec![0.0], vec![y.ok_or_else(|| unknown(sig))?]))
            }
            // NaN when this run has no such value: it does not pass then.
            script::ID => Ok((vec![0.0], vec![script::value(run, sig)?])),
            "sim.run_tran" => {
                let r = run.last_tran.as_ref();
                let y = r.and_then(|r| Some((r.time.clone(), r.signals.get(sig)?.clone())));
                y.ok_or_else(|| unknown(sig))
            }
            "sim.run_dc" => {
                let r = run.last_dc.as_ref();
                let y = r.and_then(|r| Some((r.sweep.clone(), r.signals.get(sig)?.clone())));
                let (mut x, mut y) = y.ok_or_else(|| unknown(sig))?;
                if x.first() > x.last() {
                    x.reverse();
                    y.reverse();
                }
                Ok((x, y))
            }
            _ => {
                let r = run.last_ac.as_ref();
                let y = r.and_then(|r| {
                    let series = r.signals.get(sig)?;
                    let db = (0..r.freq.len())
                        .filter_map(|i| series.get(i))
                        .map(|z| z.db().max(-400.0));
                    Some((r.freq.clone(), db.collect()))
                });
                y.ok_or_else(|| unknown(sig))
            }
        })
        .collect()
}

/// Linear interpolation of a curve at `x` (over `ln x` if `log`); `None`
/// outside it.
fn sample((xs, ys): &Curve, x: f64, log: bool) -> Option<f64> {
    if x < *xs.first()? || x > *xs.last()? {
        return None;
    }
    let k = xs.partition_point(|v| *v < x);
    let (x1, y1) = (*xs.get(k)?, *ys.get(k)?);
    let Some(before) = k.checked_sub(1) else {
        return Some(y1);
    };
    let (x0, y0) = (*xs.get(before)?, *ys.get(before)?);
    let part = if log {
        (x / x0).ln() / (x1 / x0).ln()
    } else {
        (x - x0) / (x1 - x0)
    };
    Some(if x1 > x0 { y0 + (y1 - y0) * part } else { y1 })
}

/// Where a curve first passes `level`, from index `from` on.
fn crossing((xs, ys): &Curve, from: usize, level: f64, log: bool) -> Option<f64> {
    let points = xs.iter().zip(ys).skip(from);
    points
        .clone()
        .zip(points.skip(1))
        .find(|((_, a), (_, b))| (**a - level) * (**b - level) <= 0.0 && a != b)
        .map(|((x0, y0), (x1, y1))| {
            let part = (level - y0) / (y1 - y0);
            if log {
                x0 * (x1 / x0).powf(part)
            } else {
                x0 + (x1 - x0) * part
            }
        })
}

/// Measurement `m` of a curve; `None` when it has none (no crossing, no
/// −3 dB point in the sweep).
fn measure(curve: &Curve, m: &Measure, ac: bool) -> Option<f64> {
    let (xs, ys) = curve;
    let max = || ys.iter().copied().reduce(f64::max);
    let min = || ys.iter().copied().reduce(f64::min);
    // Trapezoidal mean of f(y) over the curve.
    let mean = |f: &dyn Fn(f64) -> f64| {
        let span = xs.last()? - xs.first()?;
        let steps = xs.iter().zip(ys).zip(xs.iter().zip(ys).skip(1));
        let area: f64 = steps
            .map(|((x0, y0), (x1, y1))| 0.5 * (f(*y0) + f(*y1)) * (x1 - x0))
            .sum();
        (span > 0.0).then_some(area / span)
    };
    let v = match m.what.as_str() {
        "value" | "final" => ys.last().copied(),
        "max" => max(),
        "min" => min(),
        "pp" => Some(max()? - min()?),
        "mean" => mean(&|y| y),
        "rms" => mean(&|y| y * y).map(f64::sqrt),
        "at" => sample(curve, m.x?, ac),
        "cross" => crossing(curve, 0, m.level?, ac),
        "bandwidth" => {
            let peak = max()?;
            let at = ys.iter().position(|y| *y == peak)?;
            crossing(curve, at, peak - 10.0 * 2f64.log10(), ac)
        }
        _ => None,
    };
    v.filter(|v| v.is_finite())
}

/// What every worker needs.
struct Job<'a> {
    base: &'a Session,
    handler: crate::registry::Handler,
    params: &'a Value,
    analysis: &'a str,
    signals: &'a [String],
    measures: &'a [Measure],
    varied: &'a [Varied],
    seed: u64,
    gaussian: bool,
    /// Common x grid of the curves; empty for an operating point.
    grid: &'a [f64],
    curves: usize,
    /// Finished runs of all workers, for the progress report.
    done: AtomicUsize,
}

/// Runs of one worker.
#[derive(Default)]
struct Part {
    /// Per finished run: the drawn values and the measurements.
    runs: Vec<(Vec<f64>, Vec<Option<f64>>)>,
    failures: usize,
    first_failure: Option<String>,
    /// Per signal: smallest and largest value at each grid point.
    bands: Vec<(Vec<f64>, Vec<f64>)>,
    /// Per signal: the first few curves on the grid.
    samples: Vec<Vec<Vec<f64>>>,
}

impl Job<'_> {
    fn ac(&self) -> bool {
        self.analysis == "sim.run_ac"
    }

    /// Solves the circuit with the varied quantities at `values`.
    fn solve(&self, values: &[f64]) -> Result<Vec<Curve>> {
        let mut trial = Session::new();
        trial.doc = self.base.doc.clone();
        // Runs side by side: only their number tells the progress.
        trial.control = self.base.control.quiet();
        for (q, v) in self.varied.iter().zip(values) {
            apply(&mut trial, q, *v)?;
        }
        (self.handler)(&mut trial, self.params)?;
        curves_of(&trial, self.analysis, self.signals)
    }

    fn measure_all(&self, curves: &[Curve]) -> Vec<Option<f64>> {
        self.measures
            .iter()
            .map(|m| {
                let i = self.signals.iter().position(|s| *s == m.signal)?;
                measure(curves.get(i)?, m, self.ac())
            })
            .collect()
    }

    fn on_grid(&self, curve: &Curve) -> Vec<f64> {
        let ac = self.ac();
        let last = curve.1.last().copied().unwrap_or(0.0);
        let at = |x: &f64| sample(curve, *x, ac).unwrap_or(last);
        self.grid.iter().map(at).collect()
    }

    fn run_range(&self, runs: std::ops::Range<usize>, all: usize) -> Part {
        let mut part = Part::default();
        part.samples.resize(self.signals.len(), Vec::new());
        for run in runs {
            let values: Vec<f64> = self
                .varied
                .iter()
                .map(|q| q.nominal + q.spread * draw(self.seed, run, &q.name(), self.gaussian))
                .collect();
            let solved = self.solve(&values);
            let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
            self.base.control.report(done as f64 / all.max(1) as f64);
            let curves = match solved {
                Ok(c) => c,
                // The whole command ends; see `run`.
                Err(e) if e.is_stopped() => break,
                Err(e) => {
                    part.failures += 1;
                    part.first_failure
                        .get_or_insert_with(|| format!("run {}: {e}", run + 1));
                    continue;
                }
            };
            part.runs.push((values, self.measure_all(&curves)));
            if self.grid.is_empty() {
                continue;
            }
            for (i, curve) in curves.iter().enumerate() {
                let y = self.on_grid(curve);
                match part.bands.get_mut(i) {
                    Some(band) => widen(band, &y, &y),
                    None => part.bands.push((y.clone(), y.clone())),
                }
                if run < self.curves
                    && let Some(kept) = part.samples.get_mut(i)
                {
                    kept.push(y);
                }
            }
        }
        part
    }

    /// Every run, on as many threads as the machine offers. The browser
    /// has none, so there a failed spawn runs its share right here.
    fn run_all(&self, runs: usize) -> Part {
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, MAX_THREADS)
            .min(runs.max(1));
        let share = runs.div_ceil(threads).max(1);
        let ranges = (0..runs)
            .step_by(share)
            .map(|from| from..(from + share).min(runs));
        let parts: Vec<Part> = if threads == 1 {
            ranges.map(|r| self.run_range(r, runs)).collect()
        } else {
            std::thread::scope(|scope| {
                let started: Vec<_> = ranges
                    .map(|r| {
                        let work = {
                            let r = r.clone();
                            move || self.run_range(r, runs)
                        };
                        let thread = std::thread::Builder::new().spawn_scoped(scope, work);
                        (r, thread.ok())
                    })
                    .collect();
                started
                    .into_iter()
                    .map(|(r, thread)| {
                        thread
                            .and_then(|t| t.join().ok())
                            .unwrap_or_else(|| self.run_range(r, runs))
                    })
                    .collect()
            })
        };
        let mut all = Part::default();
        for p in parts {
            all.runs.extend(p.runs);
            all.failures += p.failures;
            all.first_failure = all.first_failure.or(p.first_failure);
            if all.bands.is_empty() {
                all.bands = p.bands;
            } else {
                for (band, (lo, hi)) in all.bands.iter_mut().zip(&p.bands) {
                    widen(band, lo, hi);
                }
            }
            if all.samples.is_empty() {
                all.samples = p.samples;
            } else {
                for (kept, more) in all.samples.iter_mut().zip(p.samples) {
                    kept.extend(more);
                }
            }
        }
        all
    }
}

/// Extends a band by the curves `lo` and `hi`.
fn widen(band: &mut (Vec<f64>, Vec<f64>), lo: &[f64], hi: &[f64]) {
    for (b, v) in band.0.iter_mut().zip(lo) {
        *b = b.min(*v);
    }
    for (b, v) in band.1.iter_mut().zip(hi) {
        *b = b.max(*v);
    }
}

/// Percentile `q` (0..1) of ascending values, interpolated.
fn percentile(sorted: &[f64], q: f64) -> f64 {
    let at = q * sorted.len().saturating_sub(1) as f64;
    let low = at.floor();
    let a = sorted.get(low as usize).copied().unwrap_or(0.0);
    let b = sorted.get(low as usize + 1).copied().unwrap_or(a);
    a + (b - a) * (at - low)
}

/// Pearson correlation of two equally long series; 0 when one of them
/// does not vary.
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().max(1) as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    let d = (saa * sbb).sqrt();
    if d > 0.0 { sab / d } else { 0.0 }
}

/// The statistics of measurement `k`.
fn statistics(
    m: &Measure,
    k: usize,
    nominal: Option<f64>,
    runs: &[(Vec<f64>, Vec<Option<f64>>)],
    varied: &[Varied],
) -> Value {
    let with: Vec<(&[f64], f64)> = runs
        .iter()
        .filter_map(|(values, ms)| Some((values.as_slice(), ms.get(k).copied().flatten()?)))
        .collect();
    let ys: Vec<f64> = with.iter().map(|(_, y)| *y).collect();
    let mut out =
        json!({ "signal": m.signal, "what": m.what, "nominal": nominal, "count": ys.len() });
    for (key, v) in [
        ("x", m.x),
        ("level", m.level),
        ("low", m.low),
        ("high", m.high),
    ] {
        if let Some(v) = v {
            put(&mut out, key, json!(v));
        }
    }
    let mut sorted = ys.clone();
    sorted.sort_by(f64::total_cmp);
    let (Some(&lo), Some(&hi)) = (sorted.first(), sorted.last()) else {
        return out;
    };
    let n = ys.len() as f64;
    let mean = ys.iter().sum::<f64>() / n;
    let var = ys.iter().map(|y| (y - mean) * (y - mean)).sum::<f64>() / (n - 1.0).max(1.0);
    put(&mut out, "mean", json!(mean));
    put(&mut out, "sigma", json!(var.sqrt()));
    put(&mut out, "min", json!(lo));
    put(&mut out, "max", json!(hi));
    for (key, q) in [("p5", 0.05), ("p50", 0.5), ("p95", 0.95)] {
        put(&mut out, key, json!(percentile(&sorted, q)));
    }
    if m.has_limits() {
        // A run without the measurement does not pass.
        let pass = ys.iter().filter(|y| m.passes(**y)).count();
        put(
            &mut out,
            "yield",
            json!(pass as f64 / runs.len().max(1) as f64),
        );
    }
    let bins = (n.sqrt().ceil() as usize).clamp(5, 40);
    let mut counts = vec![0u32; bins];
    let width = (hi - lo) / bins as f64;
    for y in &ys {
        let i = if width > 0.0 {
            (((y - lo) / width) as usize).min(bins - 1)
        } else {
            0
        };
        if let Some(c) = counts.get_mut(i) {
            *c += 1;
        }
    }
    put(
        &mut out,
        "histogram",
        json!({ "low": lo, "high": hi, "counts": counts }),
    );
    let mut sensitivity: Vec<(String, f64)> = varied
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let xs: Vec<f64> = with
                .iter()
                .map(|(v, _)| v.get(i).copied().unwrap_or(q.nominal))
                .collect();
            (q.name(), correlation(&xs, &ys))
        })
        .collect();
    sensitivity.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    sensitivity.truncate(MAX_MEASURES);
    let list: Vec<Value> = sensitivity
        .into_iter()
        .map(|(name, c)| json!({ "name": name, "correlation": c }))
        .collect();
    put(&mut out, "sensitivity", json!(list));
    out
}

/// Common x values for the curves: the nominal run's own points for a
/// sweep, an even grid for a transient (whose steps differ from run to
/// run).
fn grid(analysis: &str, nominal: &[Curve]) -> Vec<f64> {
    let Some((xs, _)) = nominal.first() else {
        return Vec::new();
    };
    match analysis {
        "sim.run_op" | script::ID => Vec::new(),
        "sim.run_tran" => {
            let end = xs.last().copied().unwrap_or(0.0);
            let n = xs.len().clamp(2, CURVE_POINTS);
            (0..n).map(|k| end * k as f64 / (n - 1) as f64).collect()
        }
        _ => {
            let every = xs.len().div_ceil(CURVE_POINTS).max(1);
            let mut g: Vec<f64> = xs.iter().step_by(every).copied().collect();
            if let (Some(last), true) = (xs.last(), g.last() != xs.last()) {
                g.push(*last);
            }
            g
        }
    }
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let analysis = str_param(p, "analysis")?;
    let spec = sim::specs()
        .into_iter()
        .chain(script::specs())
        .find(|c| c.id == analysis)
        .ok_or_else(|| EngineError::InvalidParams(format!("unknown analysis {analysis:?}")))?;
    let mut signals: Vec<String> = Vec::new();
    for sig in p
        .get("signals")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let sig = sig.trim().to_ascii_lowercase();
        if !signals.contains(&sig) {
            signals.push(sig);
        }
    }
    let mut params = p.get("params").cloned().unwrap_or_else(|| json!({}));
    if !matches!(analysis, "sim.run_op" | script::ID) {
        put(&mut params, "signals", json!(signals));
    }
    if analysis == "sim.run_tran" {
        // The curves come from the full result; keep the reply small.
        put(&mut params, "max_points", json!(2));
    }
    crate::schema::validate(&spec.input_schema, &params).map_err(EngineError::InvalidParams)?;
    let whole = |key: &str, default: u64| p.get(key).and_then(Value::as_u64).unwrap_or(default);
    let runs = usize::try_from(whole("runs", 200))
        .unwrap_or(MAX_RUNS)
        .clamp(2, MAX_RUNS);
    // Parts on sheets vary in every place on their own.
    let mut base = Session::new();
    base.doc = s.flat_doc()?;
    base.control = s.control.clone();
    let varied = varied(&base, p)?;
    let mut measures = measures(p, analysis, &signals)?;
    let mut units: Vec<String> = Vec::new();
    if analysis == script::ID {
        // The units, and without limits of its own the script's, as they
        // are for the nominal circuit.
        let mut trial = base.clone();
        trial.control = base.control.quiet();
        (spec.handler)(&mut trial, &params)?;
        for m in &mut measures {
            let o = script::outcome(&trial, &m.signal)?;
            if p.get("measures").is_none() {
                (m.low, m.high) = (o.low, o.high);
            }
            units.push(o.unit.clone());
        }
    }

    let mut job = Job {
        base: &base,
        handler: spec.handler,
        params: &params,
        analysis,
        signals: &signals,
        measures: &measures,
        varied: &varied,
        seed: whole("seed", 1),
        gaussian: p.get("distribution").and_then(Value::as_str) != Some("uniform"),
        grid: &[],
        curves: usize::try_from(whole("curves", 0))
            .unwrap_or(0)
            .min(MAX_CURVES),
        done: AtomicUsize::new(0),
    };
    // The nominal circuit first: its errors are the design's.
    let nominal: Vec<f64> = varied.iter().map(|q| q.nominal).collect();
    let nominal_curves = job.solve(&nominal)?;
    let nominal_measures = job.measure_all(&nominal_curves);
    let grid = grid(analysis, &nominal_curves);
    job.grid = &grid;
    let all = job.run_all(runs);
    base.control.check()?;
    if all.runs.is_empty() {
        return Err(EngineError::InvalidParams(format!(
            "no run could be solved: {}",
            all.first_failure.unwrap_or_default()
        )));
    }

    let mut out = json!({
        "analysis": analysis,
        "runs": runs,
        "failed": all.failures,
        "seed": job.seed,
        "distribution": if job.gaussian { "gaussian" } else { "uniform" },
        "varied": varied.iter().map(|q| json!({
            "name": q.name(), "nominal": q.nominal, "spread": q.spread
        })).collect::<Vec<_>>(),
        "measures": measures.iter().zip(&nominal_measures).enumerate()
            .map(|(k, (m, nominal))| statistics(m, k, *nominal, &all.runs, &varied))
            .collect::<Vec<_>>(),
    });
    let list = out.get_mut("measures").and_then(Value::as_array_mut);
    for (m, unit) in list.into_iter().flatten().zip(&units) {
        put(m, "unit", json!(unit));
    }
    if measures.iter().any(Measure::has_limits) {
        let good = |(_, ys): &&(Vec<f64>, Vec<Option<f64>>)| {
            let mut all = measures.iter().zip(ys);
            all.all(|(m, y)| !m.has_limits() || y.is_some_and(|y| m.passes(y)))
        };
        let good = all.runs.iter().filter(good).count();
        put(
            &mut out,
            "yield",
            json!(good as f64 / all.runs.len().max(1) as f64),
        );
    }
    if let Some(e) = &all.first_failure {
        put(&mut out, "first_failure", json!(e));
    }
    if !grid.is_empty() {
        let mut bands = serde_json::Map::new();
        for (i, sig) in signals.iter().enumerate() {
            let nominal = nominal_curves.get(i).map(|c| job.on_grid(c));
            let (lo, hi) = all.bands.get(i).cloned().unwrap_or_default();
            bands.insert(
                sig.clone(),
                json!({ "nominal": nominal, "min": lo, "max": hi, "samples": all.samples.get(i) }),
            );
        }
        put(&mut out, "x", json!(grid));
        put(&mut out, "bands", Value::Object(bands));
    }
    s.last_monte_carlo = Some(out.clone());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_fill_the_band_with_the_right_spread_and_are_reproducible() {
        for (gaussian, sigma) in [(true, 1.0 / 3.0), (false, 1.0 / 3f64.sqrt())] {
            let xs: Vec<f64> = (0..20_000).map(|k| draw(7, k, "R1", gaussian)).collect();
            assert!(xs.iter().all(|x| x.abs() <= 1.0));
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            let rms = (xs.iter().map(|x| x * x).sum::<f64>() / xs.len() as f64).sqrt();
            assert!(mean.abs() < 0.01, "{mean}");
            // Cutting the tails at 3 sigma takes 1.3 % off the deviation.
            assert!((rms / sigma - 1.0).abs() < 0.025, "{rms} vs {sigma}");
            // Another part is an independent stream.
            let ys: Vec<f64> = (0..20_000).map(|k| draw(7, k, "R2", gaussian)).collect();
            assert!(correlation(&xs, &ys).abs() < 0.03);
        }
        assert_eq!(draw(7, 3, "R1", true), draw(7, 3, "R1", true));
        assert_ne!(draw(7, 3, "R1", true), draw(8, 3, "R1", true));
    }

    #[test]
    fn measurements_of_a_known_curve() {
        let curve: Curve = (vec![0.0, 1.0, 2.0, 4.0], vec![0.0, 2.0, 2.0, -2.0]);
        let m = |what: &str, x: Option<f64>, level: Option<f64>| Measure {
            signal: String::new(),
            what: what.into(),
            x,
            level,
            low: None,
            high: None,
        };
        let get = |what: &str, x, level| measure(&curve, &m(what, x, level), false);
        assert_eq!(get("final", None, None), Some(-2.0));
        assert_eq!(get("max", None, None), Some(2.0));
        assert_eq!(get("min", None, None), Some(-2.0));
        assert_eq!(get("pp", None, None), Some(4.0));
        assert_eq!(get("mean", None, None), Some(0.75));
        assert_eq!(get("at", Some(0.5), None), Some(1.0));
        assert_eq!(get("at", Some(9.0), None), None);
        assert_eq!(get("cross", None, Some(1.0)), Some(0.5));
        assert_eq!(get("cross", None, Some(5.0)), None);
        // A -20 dB/decade slope from 100 Hz on.
        let bode: Curve = (vec![1.0, 100.0, 1000.0], vec![0.0, 0.0, -20.0]);
        let bw = measure(&bode, &m("bandwidth", None, None), true).unwrap();
        assert!((bw / (100.0 * 2f64.sqrt()) - 1.0).abs() < 1e-9, "{bw}");
    }
}
