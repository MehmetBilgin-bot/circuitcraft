use cc_math::geom::Point;
use cc_math::units::Nm;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PadShape {
    Rect { w: Nm, h: Nm },
    Circle { d: Nm },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    pub name: String,
    pub at: Point,
    pub shape: PadShape,
    /// Plated through-hole drill diameter; `None` for SMD pads.
    pub drill: Option<Nm>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub name: String,
    pub pads: Vec<Pad>,
}

impl Footprint {
    /// Generic two-pad SMD chip footprint (e.g. 0805-sized) described by
    /// pad pitch and pad size — dimensions are parameters, not copied data.
    pub fn two_pad_smd(name: &str, pitch: Nm, pad_w: Nm, pad_h: Nm) -> Self {
        let half = Nm(pitch.0 / 2);
        let pad = |n: &str, x: Nm| Pad {
            name: n.into(),
            at: Point::new(x, Nm(0)),
            shape: PadShape::Rect { w: pad_w, h: pad_h },
            drill: None,
        };
        Self {
            name: name.into(),
            pads: vec![pad("1", Nm(-half.0)), pad("2", half)],
        }
    }
}
