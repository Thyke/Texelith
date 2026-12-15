//! Horizontal strips use pixel coordinates on the authored canvas.
use super::{
    GeneratorPreset, GeneratorRecord, Layer, LayerDoc, LayerId, LayerKind, MaskStack,
    PlacementMode, SurfaceSource, WorldScale,
};
use crate::{CoreError, Extent, NodeId, SolidValues};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrimProfile {
    #[default]
    Flat,
    Bevel,
    Chamfer,
    Groove,
}

impl TrimProfile {
    pub const fn shader_tag(self) -> u32 {
        match self {
            Self::Flat => 0,
            Self::Bevel => 1,
            Self::Chamfer => 2,
            Self::Groove => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StripEdge {
    pub profile: TrimProfile,
    /// How many pixels the profile extends inward from this edge.
    pub width: u32,
    pub depth: f32,
}

impl StripEdge {
    pub fn height_delta(self, distance: f32) -> f32 {
        if self.width == 0 {
            return 0.0;
        }
        let t = (distance / self.width as f32).clamp(0.0, 1.0);
        let shape = match self.profile {
            TrimProfile::Flat => 0.0,
            TrimProfile::Bevel => 1.0 - t * t * (3.0 - 2.0 * t),
            TrimProfile::Chamfer => 1.0 - t,
            TrimProfile::Groove => {
                let shoulder = ((t - 0.5) * 2.0).max(0.0);
                1.0 - shoulder * shoulder * (3.0 - 2.0 * shoulder)
            }
        };
        -self.depth * shape
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StripPlacement {
    pub top: u32,
    pub height: u32,
    #[serde(default)]
    pub upper: StripEdge,
    #[serde(default)]
    pub lower: StripEdge,
}

impl StripPlacement {
    pub fn validate(self, extent: Extent) -> Result<(), CoreError> {
        if self.height == 0
            || self.height > extent.height
            || self.top > extent.height - self.height
            || [self.upper, self.lower]
                .into_iter()
                .any(|edge| edge.width > self.height || !(0.0..=1.0).contains(&edge.depth))
        {
            return Err(CoreError::InvalidMaterial("invalid trim strip"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrimLayoutPreset {
    #[default]
    EightEqual,
    MixedPowers,
    Classic,
}

impl TrimLayoutPreset {
    pub const fn weights(self) -> &'static [u32] {
        match self {
            Self::EightEqual => &[1; 8],
            Self::MixedPowers => &[4, 4, 8, 8, 8, 16, 16],
            Self::Classic => &[1, 1, 2, 2, 2, 4, 4],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrimLayout {
    pub extent: Extent,
    pub strips: Vec<StripPlacement>,
}

impl TrimLayout {
    /// Divide the canvas by integral relative weights. Round each shared
    /// boundary once, so strips meet exactly even when division is uneven.
    pub fn weighted(extent: Extent, weights: &[u32]) -> Result<Self, CoreError> {
        extent.validate()?;
        let total: u64 = weights.iter().map(|&weight| u64::from(weight)).sum();
        if !(1..=32).contains(&weights.len()) || total == 0 {
            return Err(CoreError::InvalidMaterial("expected one to 32 trim strips"));
        }
        let mut sum = 0;
        let mut top = 0;
        let mut strips = Vec::with_capacity(weights.len());
        for &weight in weights {
            sum += u64::from(weight);
            let bottom = ((sum * u64::from(extent.height) + total / 2) / total) as u32;
            let strip = StripPlacement {
                top,
                height: bottom - top,
                upper: StripEdge::default(),
                lower: StripEdge::default(),
            };
            strip.validate(extent)?;
            strips.push(strip);
            top = bottom;
        }
        Ok(Self { extent, strips })
    }

    pub fn set_edge(&mut self, boundary: usize, edge: StripEdge) -> Result<(), CoreError> {
        let [upper, lower] = self
            .strips
            .get_mut(boundary..)
            .and_then(|strips| strips.first_chunk_mut::<2>())
            .ok_or(CoreError::InvalidMaterial("unknown trim boundary"))?;
        if edge.width > upper.height.min(lower.height) || !(0.0..=1.0).contains(&edge.depth) {
            return Err(CoreError::InvalidMaterial("invalid trim transition"));
        }
        upper.lower = edge;
        lower.upper = edge;
        Ok(())
    }

    pub fn group(
        &self,
        name: String,
        mut strip_name: impl FnMut(usize) -> String,
        edge_wear: Option<WorldScale>,
    ) -> Layer {
        let mut children = Vec::with_capacity(self.strips.len());
        for (index, &strip) in self.strips.iter().enumerate() {
            let ordinal = index as u32 + 1;
            let mut layer = super::adjust::material_layer(
                u64::from(ordinal) * 2,
                ordinal,
                self.extent,
                SurfaceSource::Solid(SolidValues::default()),
                super::adjust::covering(),
            );
            layer.name = Some(strip_name(index + 1));
            layer.placement.mode = PlacementMode::Strip(strip);
            layer.mask = Some(if let Some(world) = edge_wear {
                let preset = GeneratorPreset::EdgeWear;
                let mut mask = preset.build(GeneratorRecord::new(preset), world, false);
                let mut id = u64::from(ordinal) << 32;
                for node in std::iter::once(&mut mask.output)
                    .chain(mask.items.iter_mut().flat_map(|item| &mut item.derived))
                {
                    id += 1;
                    node.id = NodeId(id);
                }
                mask
            } else {
                MaskStack {
                    items: Vec::new(),
                    output: super::edit::new_mask_output(NodeId(u64::from(ordinal) * 2 + 1), true),
                    world: None,
                    generator: None,
                }
            });
            children.push(layer);
        }
        let mut group = super::adjust::material_layer(
            1,
            1,
            self.extent,
            SurfaceSource::Solid(SolidValues::default()),
            super::adjust::covering(),
        );
        group.name = Some(name);
        group.kind = LayerKind::Group { children };
        group
    }

    pub fn authored(layers: &LayerDoc) -> impl Iterator<Item = (LayerId, Extent, StripPlacement)> {
        layers.walk().filter_map(|layer| {
            if let PlacementMode::Strip(strip) = layer.placement.mode {
                Some((layer.id, layer.extent, strip))
            } else {
                None
            }
        })
    }
}
