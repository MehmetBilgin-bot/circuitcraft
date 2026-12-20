use crate::footprint::Footprint;
use crate::stackup::{Layer, Stackup};
use cc_math::geom::Point;
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub net: String,
    pub layer: Layer,
    pub width: Nm,
    /// Polyline vertices; consecutive pairs form straight segments.
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopperPour {
    pub net: String,
    pub layer: Layer,
    pub outline: Vec<Point>,
    pub clearance: Nm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub reference: String,
    pub footprint: Footprint,
    pub at: Point,
    pub layer: Layer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub stackup: Stackup,
    pub outline: Vec<Point>,
    pub placements: Vec<Placement>,
    pub traces: Vec<Trace>,
    pub pours: Vec<CopperPour>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            stackup: Stackup::two_layer_fr4(),
            outline: Vec::new(),
            placements: Vec::new(),
            traces: Vec::new(),
            pours: Vec::new(),
        }
    }
}
