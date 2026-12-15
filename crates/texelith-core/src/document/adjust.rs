//! Adjust layers and the Quick ground template (A-1).
//!
//! An Adjust layer is an ordinary solid material layer at full coverage (no
//! height blend) that writes only the channels it adjusts:
//!
//! * Roughness: Set (Normal mode, the solid's roughness), Multiply (Multiply
//!   mode) or Offset (Add or Subtract mode by the offset's magnitude).
//! * Height: Offset (Add or Subtract, the solid's height above mid-grey) or
//!   Scale (the stack height read from below and scaled about mid-grey by the
//!   layer's height contrast).
//! * Colour: the stack colour read from below through the layer's colour
//!   adjustment (tint, brightness, contrast, saturation, hue).
//!
//! The only new evaluation machinery is [`LayerChannels::albedo_from_below`]
//! and [`LayerChannels::height_from_below`]: the layer's colour or height is
//! the stack entering it instead of its own surface. Channels it does not
//! adjust are disabled, so they pass through bit for bit.

use super::{
    AlbedoAdjustment, HeightBlend, Layer, LayerChannels, LayerKind, MaskStack, SolidValues,
    SurfaceSource, WorldScale,
};
use crate::{CoreError, Extent, HeightBlendMode, LayerBlend, SurfaceBlendMode};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoughnessOp {
    Set,
    Multiply,
    Offset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeightOp {
    Offset,
    Scale,
}

/// What an Adjust layer changes. `None` leaves a channel untouched.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustSettings {
    pub colour: Option<AlbedoAdjustment>,
    /// Set: 0..1. Multiply: 0..1. Offset: -1..1.
    pub roughness: Option<(RoughnessOp, f32)>,
    /// Offset: -0.5..0.5. Scale: 0..2 about mid-grey.
    pub height: Option<(HeightOp, f32)>,
}

impl Default for AdjustSettings {
    fn default() -> Self {
        Self {
            colour: None,
            roughness: Some((RoughnessOp::Offset, 0.2)),
            height: None,
        }
    }
}

impl AdjustSettings {
    /// The solid values and channel settings of the layer.
    pub fn layer_values(&self) -> (SolidValues, LayerChannels) {
        let mut values = SolidValues {
            albedo: [0.5; 3],
            roughness: 0.5,
            metallic: 0.0,
            height: 0.5,
        };
        let mut channels = LayerChannels {
            enabled: [false; 6],
            ..Default::default()
        };
        let index = |port| {
            LayerChannels::CHANNELS
                .iter()
                .position(|p| *p == port)
                .expect("stack channel")
        };
        if let Some(adjustment) = self.colour {
            channels.enabled[index(crate::OutputPort::Albedo)] = true;
            channels.albedo = adjustment;
            channels.albedo_from_below = true;
        }
        if let Some((op, value)) = self.roughness {
            channels.enabled[index(crate::OutputPort::Roughness)] = true;
            let (mode, roughness) = match op {
                RoughnessOp::Set => (SurfaceBlendMode::Normal, value),
                RoughnessOp::Multiply => (SurfaceBlendMode::Multiply, value),
                RoughnessOp::Offset if value < 0.0 => (SurfaceBlendMode::Subtract, -value),
                RoughnessOp::Offset => (SurfaceBlendMode::Add, value),
            };
            channels.surface_mode = mode;
            values.roughness = roughness.clamp(0.0, 1.0);
        }
        if let Some((op, value)) = self.height {
            channels.enabled[index(crate::OutputPort::Height)] = true;
            match op {
                HeightOp::Offset => {
                    channels.height_mode = if value < 0.0 {
                        HeightBlendMode::Subtract
                    } else {
                        HeightBlendMode::Add
                    };
                    values.height = (0.5 + value.abs()).clamp(0.5, 1.0);
                }
                HeightOp::Scale => {
                    channels.height_from_below = true;
                    channels.height_contrast = value.clamp(0.0, 2.0);
                }
            }
        }
        (values, channels)
    }

    /// Read an Adjust layer's settings back; `None` for any other layer.
    pub fn of_layer(layer: &Layer) -> Option<Self> {
        let LayerKind::Material {
            source: SurfaceSource::Solid(values),
            height_blend,
        } = &layer.kind
        else {
            return None;
        };
        let c = &layer.channels;
        if height_blend.enabled || !c.adjusts_only() {
            return None;
        }
        let on = |port| c.contributes(port);
        let colour = (on(crate::OutputPort::Albedo) && c.albedo_from_below).then_some(c.albedo);
        let roughness = on(crate::OutputPort::Roughness).then(|| match c.surface_mode {
            SurfaceBlendMode::Multiply => (RoughnessOp::Multiply, values.roughness),
            SurfaceBlendMode::Add => (RoughnessOp::Offset, values.roughness),
            SurfaceBlendMode::Subtract => (RoughnessOp::Offset, -values.roughness),
            _ => (RoughnessOp::Set, values.roughness),
        });
        let height = on(crate::OutputPort::Height).then(|| {
            if c.height_from_below {
                (HeightOp::Scale, c.height_contrast)
            } else if c.height_mode == HeightBlendMode::Subtract {
                (HeightOp::Offset, -(values.height - 0.5))
            } else {
                (HeightOp::Offset, values.height - 0.5)
            }
        });
        Some(Self {
            colour,
            roughness,
            height,
        })
    }
}

/// A full-coverage height blend: the layer simply covers what is below.
pub(super) fn covering() -> HeightBlend {
    HeightBlend {
        enabled: false,
        offset: 0.0,
        softness: 0.25,
        cover_from_above: false,
        scale: 1.0,
        wrap: 0.0,
        preserve_details: 0.0,
        blur_underlying: 0.0,
        frequency_radius: crate::material::default_frequency_radius(),
        frequency_low: 1.0,
        frequency_high: 1.0,
    }
}

pub(super) fn material_layer(
    id: u64,
    ordinal: u32,
    extent: Extent,
    source: SurfaceSource,
    height_blend: HeightBlend,
) -> Layer {
    Layer {
        id: super::LayerId(id),
        placement: Default::default(),
        channels: Default::default(),
        tag: None,
        ordinal,
        name: None,
        visible: true,
        opacity: 1.0,
        clip_to_below: false,
        blend: LayerBlend::Normal,
        extent,
        kind: LayerKind::Material {
            source,
            height_blend,
        },
        mask: None,
    }
}

impl From<SolidValues> for SurfaceSource {
    fn from(values: SolidValues) -> Self {
        Self::Solid(values)
    }
}

impl From<super::NoiseSurface> for SurfaceSource {
    fn from(values: super::NoiseSurface) -> Self {
        Self::Noise(values)
    }
}

impl From<super::SurfaceMaps<super::ImageSource>> for SurfaceSource {
    fn from(maps: super::SurfaceMaps<super::ImageSource>) -> Self {
        Self::Imported(Box::new(maps))
    }
}

/// The Quick ground template: two or three materials and optional wet and
/// dirt passes, as one named group.
#[derive(Clone, Debug, PartialEq)]
pub struct QuickGround {
    /// Bottom to top. The first covers the ground; the others height-blend
    /// into it in large patches.
    pub materials: Vec<SurfaceSource>,
    pub puddles: bool,
    pub dirt: bool,
    /// The group's name.
    pub name: Option<String>,
    /// Each material layer's name, in the same order: usually its source's
    /// name. A missing or `None` entry keeps the default label.
    pub material_names: Vec<Option<String>>,
    /// The dirt and puddle layers' names, localized by the caller.
    pub dirt_name: Option<String>,
    pub puddles_name: Option<String>,
}

impl QuickGround {
    /// Softness of the height blend between ground materials: enough to
    /// follow the stones' outlines, little enough to keep clean patches.
    pub const BLEND_SOFTNESS: f32 = 0.2;

    /// The group, with placeholder IDs; inserting it allocates real ones.
    pub fn group(
        &self,
        extent: Extent,
        world: WorldScale,
        model: bool,
    ) -> Result<Layer, CoreError> {
        if !(2..=3).contains(&self.materials.len()) {
            return Err(CoreError::InvalidMaterial(
                "quick ground needs two or three materials",
            ));
        }
        let mut next_id = 0u64;
        let mut id = || {
            next_id += 1;
            next_id
        };
        let mut children = Vec::new();
        let mut ordinal = 0;
        for (index, source) in self.materials.iter().enumerate() {
            ordinal += 1;
            let mut source = source.clone();
            if let SurfaceSource::Imported(maps) = &mut source {
                for image in maps.iter_mut() {
                    image.node = crate::NodeId(id());
                }
            }
            let blend = if index == 0 {
                covering()
            } else {
                HeightBlend {
                    enabled: true,
                    softness: Self::BLEND_SOFTNESS,
                    ..covering()
                }
            };
            let mut layer = material_layer(id(), ordinal, extent, source, blend);
            layer.name = self.material_names.get(index).cloned().flatten();
            if index > 0 {
                layer.mask = Some(patches(world, index as u32, model));
            }
            children.push(layer);
        }
        let solid = |albedo, roughness| {
            SurfaceSource::Solid(SolidValues {
                albedo,
                roughness,
                metallic: 0.0,
                height: 0.5,
            })
        };
        let port = |port| {
            LayerChannels::CHANNELS
                .iter()
                .position(|p| *p == port)
                .expect("stack channel")
        };
        if self.dirt {
            ordinal += 1;
            let mut layer = material_layer(
                id(),
                ordinal,
                extent,
                solid([0.15, 0.115, 0.08], 0.88),
                covering(),
            );
            for channel in [
                crate::OutputPort::Height,
                crate::OutputPort::Normal,
                crate::OutputPort::Ao,
            ] {
                layer.channels.enabled[port(channel)] = false;
            }
            // A light dusting in the grooves: both materials stay readable.
            layer.opacity = 0.6;
            layer.name = self.dirt_name.clone();
            let preset = super::GeneratorPreset::DirtInCavities;
            let mut record = super::GeneratorRecord::new(preset);
            record.amount = 0.3;
            layer.mask = Some(preset.build(record, world, model));
            children.push(layer);
        }
        if self.puddles {
            ordinal += 1;
            // Still water: dark, smooth and flat, so it settles in the lows.
            let mut layer = material_layer(
                id(),
                ordinal,
                extent,
                solid([0.028, 0.032, 0.036], 0.04),
                covering(),
            );
            layer.channels.enabled[port(crate::OutputPort::Ao)] = false;
            layer.channels.height_mode = HeightBlendMode::Max;
            layer.name = self.puddles_name.clone();
            // Only the lowest ground holds water, with crisp shores.
            let preset = super::GeneratorPreset::WetPuddles;
            let mut record = super::GeneratorRecord::new(preset);
            record.amount = 0.28;
            record.sharpness = 0.85;
            layer.mask = Some(preset.build(record, world, model));
            children.push(layer);
        }
        let mut group = Layer {
            name: self.name.clone(),
            ..material_layer(id(), 1, extent, solid([0.5; 3], 0.5), covering())
        };
        group.kind = LayerKind::Group { children };
        // Each stack's placeholder private IDs start at the same base.
        let mut private = 1u64 << 41;
        group.visit_masks(&mut |mask| {
            for node in std::iter::once(&mut mask.output)
                .chain(mask.items.iter_mut().flat_map(|i| &mut i.derived))
            {
                private += 1;
                node.id = crate::NodeId(private);
            }
        });
        Ok(group)
    }
}

/// Large patches for a blended ground material, at a world size.
fn patches(world: WorldScale, seed: u32, model: bool) -> MaskStack {
    use super::{MaskComponent, MaskItem, MaskItemKind, MaskModifier, MaskOp, NoiseKind};
    let preset = super::GeneratorPreset::RustPatches;
    let mut stack = preset.build(super::GeneratorRecord::new(preset), world, model);
    stack.generator = None;
    stack.items = vec![
        MaskItem::new(
            1,
            MaskItemKind::Component {
                source: MaskComponent::Noise {
                    kind: NoiseKind::Perlin,
                    scale: world.periods(0.9),
                    octaves: 4,
                    seed: 300 + seed,
                },
                op: MaskOp::Normal,
                opacity: 1.0,
            },
        ),
        MaskItem::new(
            2,
            // Clear patches over about half the ground.
            MaskItemKind::Modifier(MaskModifier::Levels {
                low: 0.44,
                high: 0.56,
            }),
        ),
    ];
    stack
}

impl Layer {
    fn visit_masks(&mut self, visit: &mut impl FnMut(&mut MaskStack)) {
        if let Some(mask) = &mut self.mask {
            visit(mask);
        }
        if let LayerKind::Group { children } = &mut self.kind {
            for child in children {
                child.visit_masks(visit);
            }
        }
    }
}
