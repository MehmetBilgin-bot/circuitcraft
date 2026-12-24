//! `circuitcraft-cli` — every subcommand is a thin wrapper over engine commands.
#![forbid(unsafe_code)]

use base64::Engine as _;
use cc_engine::{EngineError, Registry, Session};
use cc_mcp::{McpServer, ServerConfig};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;

/// Non-panicking field access on a JSON value (`Value::Null` if absent).
fn field(v: &Value, key: &str) -> Value {
    v.get(key).cloned().unwrap_or(Value::Null)
}

#[derive(Parser)]
#[command(
    name = "circuitcraft-cli",
    version,
    about = "CircuitCraft EDA command-line interface"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Args)]
struct Source {
    /// Built-in example to load.
    #[arg(long, value_enum, conflicts_with = "doc")]
    example: Option<Example>,
    /// CircuitCraft JSON document to load.
    #[arg(long)]
    doc: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Example {
    RcLowpass,
    RcDischarge,
    VoltageDivider,
    LedResistor,
    HalfWaveRectifier,
    RlcRinging,
    DiodeIv,
    DiodeThermometer,
    DiodeRecovery,
    ZenerRegulator,
    CeAmplifier,
    ClassAbStage,
    CmosInverter,
    OpampInverting,
    OpampBandwidth,
    OpampSlew,
    NoisePreamp,
    ToleranceFilter,
    FilterSpec,
    SheetFilter,
    FilterBank,
    ParamLowpass,
    AmModulator,
    SoftLimiter,
    MosBodyEffect,
    MosShortChannel,
    MosModelCard,
    MosLeakage,
    SplitSupply,
    RelayLamp,
    LivePanel,
    UnoPanel,
    UnoBusDac,
    BluePillPanel,
}

impl Example {
    /// Engine name (`document.load_example`).
    fn name(self) -> &'static str {
        match self {
            Self::RcLowpass => "rc_lowpass",
            Self::RcDischarge => "rc_discharge",
            Self::VoltageDivider => "voltage_divider",
            Self::LedResistor => "led_resistor",
            Self::HalfWaveRectifier => "half_wave_rectifier",
            Self::RlcRinging => "rlc_ringing",
            Self::DiodeIv => "diode_iv",
            Self::DiodeThermometer => "diode_thermometer",
            Self::DiodeRecovery => "diode_recovery",
            Self::ZenerRegulator => "zener_regulator",
            Self::CeAmplifier => "ce_amplifier",
            Self::ClassAbStage => "class_ab_stage",
            Self::CmosInverter => "cmos_inverter",
            Self::OpampInverting => "opamp_inverting",
            Self::OpampBandwidth => "opamp_bandwidth",
            Self::OpampSlew => "opamp_slew",
            Self::NoisePreamp => "noise_preamp",
            Self::ToleranceFilter => "tolerance_filter",
            Self::FilterSpec => "filter_spec",
            Self::SheetFilter => "sheet_filter",
            Self::FilterBank => "filter_bank",
            Self::ParamLowpass => "param_lowpass",
            Self::AmModulator => "am_modulator",
            Self::SoftLimiter => "soft_limiter",
            Self::MosBodyEffect => "mos_body_effect",
            Self::MosShortChannel => "mos_short_channel",
            Self::MosModelCard => "mos_model_card",
            Self::MosLeakage => "mos_leakage",
            Self::SplitSupply => "split_supply",
            Self::RelayLamp => "relay_lamp",
            Self::LivePanel => "live_panel",
            Self::UnoPanel => "uno_panel",
            Self::UnoBusDac => "uno_bus_dac",
            Self::BluePillPanel => "blue_pill_panel",
        }
    }
}

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Analysis {
    Op,
    Tran,
}

#[derive(Clone, Copy, ValueEnum)]
enum View {
    Schematic,
    Scope,
}

#[derive(Subcommand)]
enum Cmd {
    /// List engine commands (optionally filtered), with schemas in --json mode.
    Commands {
        query: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Run a JSON script: an array of {"command", "params"} steps (atomic).
    Run {
        script: PathBuf,
        #[command(flatten)]
        source: Source,
        /// Save the resulting document here.
        #[arg(long)]
        save: Option<PathBuf>,
    },
    /// Simulate a design and print results as JSON.
    Simulate {
        #[command(flatten)]
        source: Source,
        #[arg(long, value_enum, default_value = "tran")]
        analysis: Analysis,
        /// Transient stop time in seconds.
        #[arg(long, default_value_t = 5e-3)]
        tstop: f64,
        /// Transient max step in seconds (default tstop/1000).
        #[arg(long)]
        tstep: Option<f64>,
        /// Start the transient from the parts' initial conditions (`ic`)
        /// instead of the operating point (SPICE `uic`).
        #[arg(long)]
        uic: bool,
        /// Circuit temperature in °C (SPICE `.temp`).
        #[arg(long, default_value_t = 27.0, allow_negative_numbers = true)]
        temp: f64,
        #[arg(long, default_value_t = 200)]
        max_points: u64,
        /// Restrict output to these signals (repeatable).
        #[arg(long = "signal")]
        signals: Vec<String>,
    },
    /// Run a measurement script (SPICE .meas statements with limits) and
    /// print the results as JSON (exit 1 when a limit is not met).
    Measure {
        #[command(flatten)]
        source: Source,
        /// File with the script; default: the script kept in the design.
        #[arg(long)]
        script: Option<PathBuf>,
        /// Circuit temperature in °C, unless the script has a `.temp`.
        #[arg(long, allow_negative_numbers = true)]
        temp: Option<f64>,
    },
    /// Run ERC and DRC and print findings as JSON (exit 1 on failure).
    Drc {
        #[command(flatten)]
        source: Source,
    },
    /// Render a headless PNG of the schematic or oscilloscope.
    Snapshot {
        #[command(flatten)]
        source: Source,
        #[arg(long, value_enum, default_value = "schematic")]
        view: View,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 800)]
        width: u32,
        #[arg(long, default_value_t = 500)]
        height: u32,
        /// Transient stop time used for the scope view.
        #[arg(long, default_value_t = 5e-3)]
        tstop: f64,
        /// Scope view: start from initial conditions (SPICE `uic`).
        #[arg(long)]
        uic: bool,
    },
    /// Serve the MCP protocol on stdin/stdout.
    Mcp {
        /// Run without UI (required for the CLI).
        #[arg(long)]
        headless: bool,
        /// Directory that file commands may access (repeatable).
        #[arg(long = "allow-path")]
        allow_paths: Vec<PathBuf>,
    },
}

#[derive(Debug)]
enum CliError {
    Engine(EngineError),
    Usage(String),
    Io(String),
    Failed(Value),
}

impl From<EngineError> for CliError {
    fn from(e: EngineError) -> Self {
        Self::Engine(e)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let v = match e {
                CliError::Engine(e) => json!({ "error": e.to_json() }),
                CliError::Usage(m) => json!({ "error": { "code": "usage", "message": m } }),
                CliError::Io(m) => json!({ "error": { "code": "io", "message": m } }),
                CliError::Failed(v) => v,
            };
            eprintln!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            ExitCode::FAILURE
        }
    }
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn load(reg: &Registry, s: &mut Session, src: &Source) -> Result<(), CliError> {
    match (&src.example, &src.doc) {
        (Some(e), _) => {
            reg.call(s, "document.load_example", &json!({ "name": e.name() }))?;
        }
        (None, Some(path)) => {
            reg.call(s, "document.open", &json!({ "path": path }))?;
        }
        (None, None) => {}
    }
    Ok(())
}

fn require_design(s: &Session) -> Result<(), CliError> {
    if s.doc.schematic.components.is_empty() {
        return Err(CliError::Usage(
            "no design loaded: pass --example rc-lowpass or --doc FILE".into(),
        ));
    }
    Ok(())
}

fn run(cli: Cli) -> Result<(), CliError> {
    let reg = Registry::builtin();
    let mut s = Session::new();
    match cli.cmd {
        Cmd::Commands { query, json } => {
            let found = reg.find(query.as_deref().unwrap_or(""));
            if json {
                print(&Value::Array(found.iter().map(|c| c.describe()).collect()));
            } else {
                for c in found {
                    println!(
                        "{:<28} {}{}",
                        c.id,
                        c.summary,
                        if c.mutates { "" } else { "  [read-only]" }
                    );
                }
            }
        }
        Cmd::Run {
            script,
            source,
            save,
        } => {
            load(&reg, &mut s, &source)?;
            let text = std::fs::read_to_string(&script)
                .map_err(|e| CliError::Io(format!("{}: {e}", script.display())))?;
            let steps: Value = serde_json::from_str(&text)
                .map_err(|e| CliError::Usage(format!("{}: invalid JSON: {e}", script.display())))?;
            let out = reg.batch(&mut s, &steps)?;
            if let Some(path) = save {
                reg.call(&mut s, "document.save", &json!({ "path": path }))?;
            }
            print(&out);
        }
        Cmd::Simulate {
            source,
            analysis,
            tstop,
            tstep,
            uic,
            temp,
            max_points,
            signals,
        } => {
            load(&reg, &mut s, &source)?;
            require_design(&s)?;
            let result = if analysis == Analysis::Op {
                reg.call(&mut s, "sim.run_op", &json!({ "temp": temp }))?
            } else {
                let mut p =
                    json!({ "tstop": tstop, "max_points": max_points, "uic": uic, "temp": temp });
                if let Some(t) = tstep
                    && let Some(m) = p.as_object_mut()
                {
                    m.insert("tstep".into(), json!(t));
                }
                if !signals.is_empty()
                    && let Some(m) = p.as_object_mut()
                {
                    m.insert("signals".into(), json!(signals));
                }
                reg.call(&mut s, "sim.run_tran", &p)?
            };
            print(&json!({
                "design": s.doc.title,
                "analysis": if analysis == Analysis::Op { "op" } else { "tran" },
                "result": result
            }));
        }
        Cmd::Measure {
            source,
            script,
            temp,
        } => {
            load(&reg, &mut s, &source)?;
            require_design(&s)?;
            let mut p = serde_json::Map::new();
            if let Some(path) = script {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| CliError::Io(format!("{}: {e}", path.display())))?;
                p.insert("script".into(), json!(text));
            }
            if let Some(t) = temp {
                p.insert("temp".into(), json!(t));
            }
            let v = reg.call(&mut s, "sim.measure", &Value::Object(p))?;
            if field(&v, "passed") != true {
                return Err(CliError::Failed(v));
            }
            print(&v);
        }
        Cmd::Drc { source } => {
            load(&reg, &mut s, &source)?;
            require_design(&s)?;
            let erc = reg.call(&mut s, "verify.erc", &json!({}))?;
            let drc = reg.call(&mut s, "verify.drc", &json!({}))?;
            let passed = field(&erc, "passed") == true && field(&drc, "passed") == true;
            let v = json!({ "passed": passed, "erc": erc, "drc": drc });
            if !passed {
                return Err(CliError::Failed(v));
            }
            print(&v);
        }
        Cmd::Snapshot {
            source,
            view,
            out,
            width,
            height,
            tstop,
            uic,
        } => {
            load(&reg, &mut s, &source)?;
            require_design(&s)?;
            let view = match view {
                View::Schematic => "schematic",
                View::Scope => {
                    reg.call(
                        &mut s,
                        "sim.run_tran",
                        &json!({ "tstop": tstop, "uic": uic }),
                    )?;
                    "scope"
                }
            };
            let r = reg.call(
                &mut s,
                "capture.render",
                &json!({ "view": view, "width": width, "height": height }),
            )?;
            let png = base64::engine::general_purpose::STANDARD
                .decode(field(&r, "data_base64").as_str().unwrap_or_default())
                .map_err(|e| CliError::Io(e.to_string()))?;
            std::fs::write(&out, &png)
                .map_err(|e| CliError::Io(format!("{}: {e}", out.display())))?;
            print(
                &json!({ "path": out, "bytes": png.len(), "backend": field(&r, "backend"), "fallback_chain": field(&r, "fallback_chain") }),
            );
        }
        Cmd::Mcp {
            headless,
            allow_paths,
        } => {
            if !headless {
                return Err(CliError::Usage(
                    "the CLI only serves MCP headless; pass --headless (the desktop app hosts its own server)".into(),
                ));
            }
            for p in &allow_paths {
                if !p.is_dir() {
                    return Err(CliError::Usage(format!(
                        "--allow-path {} is not a directory",
                        p.display()
                    )));
                }
            }
            let mut server = McpServer::new(ServerConfig { allow_paths });
            let stdin = std::io::stdin();
            server
                .serve(stdin.lock(), std::io::stdout().lock())
                .map_err(|e| CliError::Io(e.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Example;
    use clap::ValueEnum;

    #[test]
    fn every_engine_example_is_reachable_from_the_cli() {
        let cli: Vec<&str> = Example::value_variants().iter().map(|e| e.name()).collect();
        assert_eq!(cli, cc_engine::examples::NAMES);
    }
}
