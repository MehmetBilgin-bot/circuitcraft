mod buses;
mod capture;
mod design;
mod document;
mod fab;
pub(crate) mod fourier;
pub mod live;
pub mod mcu;
pub mod mcu_arm;
pub(crate) mod measure;
pub mod monte_carlo;
mod mos_models;
mod noise;
mod pcb;
pub mod routing;
mod schematic;
mod sheets;
mod sim;
mod step;

use crate::registry::CommandSpec;
use crate::{EngineError, Result};
use serde_json::{Value, json};

pub fn all() -> Vec<CommandSpec> {
    let mut v = Vec::new();
    v.extend(schematic::specs());
    v.extend(sheets::specs());
    v.extend(buses::specs());
    v.extend(mos_models::specs());
    v.extend(sim::specs());
    v.extend(live::specs());
    v.extend(mcu::specs());
    v.extend(noise::specs());
    v.extend(fourier::specs());
    v.extend(measure::specs());
    v.extend(step::specs());
    v.extend(monte_carlo::specs());
    v.extend(design::specs());
    v.extend(pcb::specs());
    v.extend(routing::specs());
    v.extend(fab::specs());
    v.extend(document::specs());
    v.extend(capture::specs());
    v
}

/// Schema of a parameter-less command.
pub fn no_params() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

pub fn str_param<'a>(p: &'a Value, key: &str) -> Result<&'a str> {
    p.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| EngineError::InvalidParams(format!("missing string {key:?}")))
}

pub fn f64_param(p: &Value, key: &str) -> Result<f64> {
    p.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| EngineError::InvalidParams(format!("missing number {key:?}")))
}

pub fn to_json<T: serde::Serialize>(v: &T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| EngineError::Io(e.to_string()))
}
