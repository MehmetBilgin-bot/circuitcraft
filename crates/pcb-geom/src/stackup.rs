use cc_math::units::Nm;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    TopCopper,
    /// Inner copper layer, numbered from the top starting at 1.
    InnerCopper(u8),
    BottomCopper,
    TopSilk,
    BottomSilk,
    TopMask,
    BottomMask,
    EdgeCuts,
}

impl Layer {
    pub fn is_copper(self) -> bool {
        matches!(
            self,
            Self::TopCopper | Self::InnerCopper(_) | Self::BottomCopper
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackLayer {
    pub layer: Option<Layer>,
    pub material: String,
    pub thickness: Nm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stackup {
    pub layers: Vec<StackLayer>,
}

impl Stackup {
    /// Two-layer 1.6 mm FR-4 board with 35 µm (1 oz) copper.
    pub fn two_layer_fr4() -> Self {
        let cu = |layer| StackLayer {
            layer: Some(layer),
            material: "copper".into(),
            thickness: Nm(35_000),
        };
        Self {
            layers: vec![
                cu(Layer::TopCopper),
                StackLayer {
                    layer: None,
                    material: "FR-4".into(),
                    thickness: Nm(1_530_000),
                },
                cu(Layer::BottomCopper),
            ],
        }
    }

    pub fn total_thickness(&self) -> Nm {
        Nm(self.layers.iter().map(|l| l.thickness.0).sum())
    }

    pub fn copper_layers(&self) -> impl Iterator<Item = Layer> + '_ {
        self.layers
            .iter()
            .filter_map(|l| l.layer.filter(|l| l.is_copper()))
    }
}
