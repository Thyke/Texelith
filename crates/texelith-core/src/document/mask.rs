//! Mask stack data types: items, components, modifiers and their small helpers.

use super::{ImageSource, LayerId, PositionAxis, PrivateNode};
use serde::{Deserialize, Serialize};

/// Ordered top to bottom. The accumulator starts at zero, including when the
/// first enabled component uses Multiply, Min, or Subtract.
/// Modifiers before that component have no field to transform.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaskStack {
    pub items: Vec<MaskItem>,
    /// Stable output address and the settings retained by the legacy inspector
    /// when switching sources (including detail on a Height or Noise mask).
    pub output: PrivateNode,
    /// World-scale record (A-1). Absent: today's UV-relative periods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<super::WorldScale>,
    /// The generator preset that made this stack and its exposed controls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<super::GeneratorRecord>,
}

/// Operation tags are shared by the cache encoder and WGSL. Add and Subtract
/// scale the field by opacity before clamping. The other operations interpolate
/// between the accumulator and the operation's full-strength result.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskOp {
    Normal = 0,
    Add = 1,
    Subtract = 2,
    Multiply = 3,
    Max = 4,
    Min = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurvatureMode {
    Edges,
    Cavities,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoiseKind {
    Value = 0,
    Perlin = 1,
    Worley = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskChannel {
    #[default]
    Luminance,
    Red,
    Green,
    Blue,
    Alpha,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerMaskChannel {
    #[default]
    Coverage,
    Height,
    AlbedoLuminance,
    Roughness,
    Metallic,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PatternKind {
    Stripes,
    Checker,
    Bricks,
    Dots,
    Hexagons,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextureMaskAdjustments {
    pub normalize: bool,
    pub invert: bool,
    pub min: f32,
    pub max: f32,
}

impl Default for TextureMaskAdjustments {
    fn default() -> Self {
        Self {
            normalize: false,
            invert: false,
            min: 0.0,
            max: 1.0,
        }
    }
}

impl TextureMaskAdjustments {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

impl LayerMaskChannel {
    pub fn port(self) -> crate::OutputPort {
        use crate::OutputPort;
        match self {
            Self::Coverage => OutputPort::BlendMask,
            Self::Height => OutputPort::Height,
            Self::AlbedoLuminance => OutputPort::Albedo,
            Self::Roughness => OutputPort::Roughness,
            Self::Metallic => OutputPort::Metallic,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaskComponent {
    MeshCurvature {
        mode: CurvatureMode,
    },
    MeshAo,
    MeshNormalDirection {
        direction: [f32; 3],
        threshold: f32,
        softness: f32,
    },
    MeshPositionGradient {
        axis: PositionAxis,
        offset: f32,
        softness: f32,
    },
    MeshId {
        colour: [f32; 3],
        tolerance: f32,
    },
    /// World-space noise on a model (A-1): 3D value noise over the baked
    /// object-space position, so it runs across UV seams and islands without
    /// a break. `scale` counts cycles across the model's bounding box.
    MeshNoise {
        scale: u32,
        octaves: u32,
        seed: u32,
    },
    Curvature {
        mode: CurvatureMode,
        detail: f32,
    },
    AmbientOcclusion {
        detail: f32,
    },
    PositionGradient {
        angle: f32,
        offset: f32,
        softness: f32,
        mirror: bool,
    },
    NormalDirection {
        angle: f32,
        tilt: f32,
        softness: f32,
    },
    Height,
    Noise {
        kind: NoiseKind,
        scale: u32,
        octaves: u32,
        seed: u32,
    },
    Pattern {
        kind: PatternKind,
        scale: u32,
        angle: f32,
        width: f32,
        softness: f32,
        offset_x: f32,
        offset_y: f32,
        seed: u32,
    },
    Solid {
        value: f32,
    },
    /// Hand-painted vector strokes (K3), replayed at the evaluation extent.
    /// The item owns one private `PaintMask` node (`derived[0]`) holding the
    /// strokes. A `white` component starts fully revealing and its strokes
    /// hide; otherwise it starts hidden and its strokes reveal. The raster is
    /// stored relative to that start: `Add` moves away from it, `Subtract`
    /// back, so the field is the raster, inverted when `white`.
    Paint {
        white: bool,
    },
    TextureMap {
        image: ImageSource,
        #[serde(default)]
        channel: MaskChannel,
        tiling: u32,
        offset: [f32; 2],
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        library: bool,
        #[serde(default, skip_serializing_if = "TextureMaskAdjustments::is_identity")]
        adjustments: TextureMaskAdjustments,
    },
    Layer {
        layer: LayerId,
        #[serde(default)]
        channel: LayerMaskChannel,
        #[serde(default, skip_serializing_if = "TextureMaskAdjustments::is_identity")]
        adjustments: TextureMaskAdjustments,
    },
    BaseMap {
        channel: LayerMaskChannel,
        #[serde(default, skip_serializing_if = "TextureMaskAdjustments::is_identity")]
        adjustments: TextureMaskAdjustments,
    },
}

impl MaskComponent {
    pub fn texture_adjustments(&self) -> Option<TextureMaskAdjustments> {
        match *self {
            Self::TextureMap { adjustments, .. }
            | Self::Layer { adjustments, .. }
            | Self::BaseMap { adjustments, .. } => Some(adjustments),
            _ => None,
        }
    }

    pub fn set_texture_adjustments(&mut self, value: TextureMaskAdjustments) {
        match self {
            Self::TextureMap { adjustments, .. }
            | Self::Layer { adjustments, .. }
            | Self::BaseMap { adjustments, .. } => *adjustments = value,
            _ => {}
        }
    }

    pub fn is_mesh_component(&self) -> bool {
        matches!(
            self,
            Self::MeshCurvature { .. }
                | Self::MeshAo
                | Self::MeshNormalDirection { .. }
                | Self::MeshPositionGradient { .. }
                | Self::MeshId { .. }
                | Self::MeshNoise { .. }
        )
    }
}

/// A position and output value on a scalar mask remap curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradientStop {
    pub position: f32,
    pub value: f32,
}

impl GradientStop {
    pub const MAX_COUNT: usize = 8;

    pub const fn new(position: f32, value: f32) -> Self {
        Self { position, value }
    }

    pub fn identity() -> Vec<Self> {
        vec![Self::new(0.0, 0.0), Self::new(1.0, 1.0)]
    }

    /// Sample sorted stops, holding the endpoints. Coincident stops jump to
    /// the last stop at that position, allowing hard steps.
    pub fn sample(stops: &[Self], value: f32) -> f32 {
        let next = stops.partition_point(|stop| stop.position <= value);
        match (next.checked_sub(1), stops.get(next)) {
            (Some(prev), Some(b)) => {
                let a = stops[prev];
                let t = (value - a.position) / (b.position - a.position);
                a.value + (b.value - a.value) * t
            }
            (None, Some(first)) => first.value,
            (Some(prev), None) => stops[prev].value,
            (None, None) => value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaskModifier {
    Projection {
        scale: [f32; 2],
        offset: [f32; 2],
        rotation: f32,
    },
    Levels {
        low: f32,
        high: f32,
    },
    Invert,
    Blur {
        radius_px: f32,
    },
    Clamp {
        min: f32,
        max: f32,
    },
    GradientRemap {
        stops: Vec<GradientStop>,
    },
    Distort {
        strength: f32,
        scale: u32,
        seed: u32,
        kind: NoiseKind,
    },
    /// Stretch the field to the full 0..1 range over the tile (A-1), so a
    /// preset reads the same on a shallow photo height as on a deep one. It
    /// compiles to the existing min/max reduction stage.
    Normalize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaskItemKind {
    Component {
        source: MaskComponent,
        op: MaskOp,
        opacity: f32,
    },
    Modifier(MaskModifier),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskItem {
    /// Stable within the owning mask, independent of compiled node IDs.
    pub id: u64,
    pub enabled: bool,
    pub kind: MaskItemKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<PrivateNode>,
}

impl MaskItem {
    pub fn new(id: u64, kind: MaskItemKind) -> Self {
        Self {
            id,
            enabled: true,
            kind,
            derived: Vec::new(),
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.enabled
            && match &self.kind {
                MaskItemKind::Component { opacity: 0.0, .. }
                | MaskItemKind::Modifier(
                    MaskModifier::Projection {
                        scale: [1.0, 1.0],
                        offset: [0.0, 0.0],
                        rotation: 0.0,
                    }
                    | MaskModifier::Distort { strength: 0.0, .. },
                ) => false,
                MaskItemKind::Modifier(MaskModifier::GradientRemap { stops }) => {
                    !(stops.first().is_some_and(|stop| stop.position == 0.0)
                        && stops.last().is_some_and(|stop| stop.position == 1.0)
                        && stops.iter().all(|stop| stop.position == stop.value))
                }
                _ => true,
            }
    }
}

impl MaskItemKind {
    pub fn layer_target(&self) -> Option<LayerId> {
        match *self {
            Self::Component {
                source: MaskComponent::Layer { layer, .. },
                ..
            } => Some(layer),
            _ => None,
        }
    }
}
