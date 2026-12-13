//! Schema-2 material DTOs. Only validated graphs expose these values as live state.

use crate::{
    CoreError, Extent, Graph, GraphDto, InputInterpretation, MapKind, Node, NodeId, NodeParams,
    ParameterId, SourceDescriptor,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MATERIAL_GRAPH_SCHEMA_VERSION: u32 = 2;
/// Compiled nodes, including every layer's private nodes.
pub const MAX_MATERIAL_NODES: usize = 1024;
pub const MAX_PYRAMID_BANDS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boundary {
    Clamp,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalConvention {
    OpenGl,
    DirectX,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalFilter {
    Central,
    Sobel,
    Scharr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMode {
    Replace,
    Add,
    Subtract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskSource {
    Edges,
    Cavities,
    AmbientOcclusion,
    Height,
    Noise,
}

impl MaskSource {
    pub(crate) fn input(self) -> Option<OutputPort> {
        match self {
            Self::Edges => Some(OutputPort::Edge),
            Self::Cavities => Some(OutputPort::Cavity),
            Self::AmbientOcclusion => Some(OutputPort::Ao),
            Self::Height => Some(OutputPort::Height),
            Self::Noise => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerBlend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Add,
    SoftLight,
    Subtract,
    Darken,
    Lighten,
}

impl LayerBlend {
    pub const ALL: [Self; 9] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::SoftLight,
        Self::Add,
        Self::Subtract,
        Self::Darken,
        Self::Lighten,
    ];

    pub(crate) fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Stable operation tag shared by cache keys and the GPU composite shaders
    /// (`layer_blend_ops.wgsl`). Normal is 0 and the first four tags predate B-2.
    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Multiply => 1,
            Self::Screen => 2,
            Self::Overlay => 3,
            Self::Add => 4,
            Self::SoftLight => 5,
            Self::Subtract => 6,
            Self::Darken => 7,
            Self::Lighten => 8,
        }
    }
}

/// How a material layer's height combines with the stack height below.
/// Add and Subtract use the layer height relative to its mid level (0.5)
/// times the height scale, so a flat layer changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeightBlendMode {
    #[default]
    Normal,
    Add,
    Subtract,
    Max,
    Min,
}

impl HeightBlendMode {
    pub const ALL: [Self; 5] = [
        Self::Normal,
        Self::Add,
        Self::Subtract,
        Self::Max,
        Self::Min,
    ];

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Operation tag in the shared blend tag space (see [`LayerBlend::tag`]).
    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Add => LayerBlend::Add.tag(),
            Self::Subtract => LayerBlend::Subtract.tag(),
            Self::Min => LayerBlend::Darken.tag(),
            Self::Max => LayerBlend::Lighten.tag(),
        }
    }
}

/// How a material layer's roughness and metallic combine with the stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurfaceBlendMode {
    #[default]
    Normal,
    Multiply,
    Add,
    Subtract,
    Min,
    Max,
}

impl SurfaceBlendMode {
    pub const ALL: [Self; 6] = [
        Self::Normal,
        Self::Multiply,
        Self::Add,
        Self::Subtract,
        Self::Min,
        Self::Max,
    ];

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Operation tag in the shared blend tag space (see [`LayerBlend::tag`]).
    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Multiply => LayerBlend::Multiply.tag(),
            Self::Add => LayerBlend::Add.tag(),
            Self::Subtract => LayerBlend::Subtract.tag(),
            Self::Min => LayerBlend::Darken.tag(),
            Self::Max => LayerBlend::Lighten.tag(),
        }
    }
}

/// How a material layer's normal combines with the stack normal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalBlendMode {
    /// Replace by coverage.
    #[default]
    Normal,
    /// Bend the layer's normal by the stack normal, as a detail normal.
    Combine,
}

impl NormalBlendMode {
    pub const ALL: [Self; 2] = [Self::Normal, Self::Combine];
    /// Shader tag of Combine, outside the colour tag range.
    pub const COMBINE_TAG: u8 = 9;

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Combine => Self::COMBINE_TAG,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputPort {
    LayerChannel(OutputPort),
    DecalImage,
    Color,
    Height,
    Normal,
    Mask,
    Roughness,
    Metallic,
    /// The stack's detail normal channel (F-6), read from a source port
    /// `Normal`. A layer passes it up the stack; the base's `NormalFromHeight`
    /// combines the height-derived normal with it. Distinct from `Normal`, which
    /// is the normal a node derives from, so the two meanings never mix.
    DetailNormal,
    /// The stack's AO channel (F-6), read from a source port `Ao`. A layer
    /// passes it up the stack; the base's `HorizonAo` multiplies by it.
    DetailAo,
    /// The generated field in a binary mask operation.
    MaskField,
    Clip,
    ChildCoverage(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputPort {
    Albedo,
    Height,
    Normal,
    Ao,
    Curvature,
    Edge,
    Cavity,
    Roughness,
    Metallic,
    Mask,
    /// Per-pixel layer coverage after opacity, mask and clipping. Paint uses
    /// the maximum accumulated channel alpha. Groups use maximum child coverage.
    BlendMask,
}

impl OutputPort {
    pub const fn map_kind(self) -> MapKind {
        match self {
            Self::Albedo => MapKind::Albedo,
            Self::Height => MapKind::Height,
            Self::Normal => MapKind::Normal,
            Self::Ao => MapKind::Ao,
            Self::Curvature => MapKind::Curvature,
            Self::Edge => MapKind::Edge,
            Self::Cavity => MapKind::Cavity,
            Self::Roughness => MapKind::Roughness,
            Self::Metallic => MapKind::Metallic,
            Self::Mask | Self::BlendMask => MapKind::Mask,
        }
    }

    pub const fn input_port(self) -> Option<InputPort> {
        match self {
            Self::Albedo => Some(InputPort::Color),
            Self::Height => Some(InputPort::Height),
            Self::Normal => Some(InputPort::Normal),
            Self::Mask => Some(InputPort::Mask),
            Self::Roughness => Some(InputPort::Roughness),
            Self::Metallic => Some(InputPort::Metallic),
            _ => None,
        }
    }

    /// The input on which a layer reads this stack channel from below, for the
    /// six stack channels: the four named channels read on their semantic
    /// input, the detail normal and AO channels on `DetailNormal`/`DetailAo`.
    pub const fn stack_input(self) -> Option<InputPort> {
        match self {
            Self::Normal => Some(InputPort::DetailNormal),
            Self::Ao => Some(InputPort::DetailAo),
            Self::Albedo | Self::Height | Self::Roughness | Self::Metallic => self.input_port(),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputRef {
    pub node: NodeId,
    pub port: OutputPort,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputEdge {
    pub port: InputPort,
    pub source: OutputRef,
}

/// Resolved optional mask semantics; absence is a defined constant, not a lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskInput {
    ConstantOne,
    Output(OutputRef),
}

/// Named outputs are untrusted in a DTO and validated on conversion to `Graph`.
pub type MaterialOutputs = BTreeMap<MapKind, OutputRef>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SeamlessBase {
    OffsetBlend { overlap: f32 },
    Splat { seed: u32, grid: u32, overlap: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SeamlessMethod {
    OffsetBlend { overlap: f32 },
    Splat { seed: u32, grid: u32, overlap: f32 },
    Histogram { base: SeamlessBase, strength: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamlessPlan {
    pub method: SeamlessMethod,
    pub boundary: Boundary,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaterialNodeParams {
    SolidSource {
        values: crate::SolidValues,
        extent: Extent,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        placeholder: bool,
    },
    /// A compiled scalar mask operation. The output stage also records the
    /// authored items so graph snapshots retain disabled items and their IDs.
    MaskStage {
        kernel: MaskKernel,
        extent: Extent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Box<crate::MaskStack>>,
    },
    SmartMask {
        source: MaskSource,
        #[serde(default = "crate::document::default_detail")]
        detail: f32,
        invert: bool,
        low: f32,
        high: f32,
        breakup: f32,
        noise_scale: u32,
        seed: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Box<crate::MaskStack>>,
    },
    /// Schema-1 luminance/linear-red source, never promoted to color implicitly.
    LegacySource(SourceDescriptor),
    ColorSource(SourceDescriptor),
    HeightSource(SourceDescriptor),
    /// Linear image data with a typed scalar output for a PBR surface.
    ScalarSource {
        source: SourceDescriptor,
        channel: OutputPort,
    },
    NormalSource {
        source: SourceDescriptor,
        convention: NormalConvention,
    },
    HeightFromAlbedo {
        band_weights: Vec<f32>,
        coarse_weight: f32,
        remove_coarse: bool,
        boundary: Boundary,
    },
    /// Explicit global min/max remap to [0, 1]; constant input becomes 0.5.
    /// Numeric height imports keep their original range unless this is requested.
    NormalizeHeight {},
    NormalFromHeight {
        strength: f32,
        filter: NormalFilter,
        scale_weights: Vec<f32>,
        boundary: Boundary,
        convention: NormalConvention,
    },
    HeightFromNormal {
        boundary: Boundary,
        v_cycles: u32,
        pre_smooth: u32,
        post_smooth: u32,
        coarsest_iterations: u32,
        relative_tolerance: f32,
        absolute_tolerance: f32,
    },
    HorizonAo {
        directions: u32,
        steps: u32,
        radius_source_px: f32,
        bias: f32,
        boundary: Boundary,
    },
    Curvature {
        edge_scale: f32,
        cavity_scale: f32,
        boundary: Boundary,
    },
    Roughness {
        curve: Vec<[f32; 2]>,
        base: f32,
        invert: bool,
    },
    Metallic {
        picked_color: [f32; 3],
        radius: f32,
        threshold: f32,
        feather: f32,
        mask_mode: MaskMode,
    },
    GroupLayer {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        /// Colour (albedo) blend of the group's composited result over the
        /// stack below it; the other channels mix normally.
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        extent: Extent,
        children: Vec<NodeId>,
    },
    MaterialLayer {
        /// Colour (albedo) blend mode. The other channels' modes live in
        /// `channels` (B-2).
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        /// The first material of a mix backed by a preview placeholder.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        full_coverage: bool,
        #[serde(default, skip_serializing_if = "crate::Placement::is_identity")]
        placement: crate::Placement,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        box_maps: Option<crate::MeshMapKey>,
        #[serde(default, skip_serializing_if = "crate::LayerChannels::is_identity")]
        channels: crate::LayerChannels,
        #[serde(default, skip_serializing_if = "crate::SurfaceBinding::is_generated")]
        surface: crate::SurfaceBinding,
        ordinal: u32,
        opacity: f32,
        visible: bool,
        extent: Extent,
        #[serde(default = "default_true")]
        height_blend: bool,
        #[serde(default)]
        offset: f32,
        #[serde(default = "default_softness")]
        softness: f32,
        #[serde(default)]
        cover_from_above: bool,
        #[serde(default = "default_one")]
        height_scale: f32,
        /// How much the layer's height conforms to the stack height below it,
        /// in `0..=1`. See the height blend in `material_layer/blend.wgsl`.
        #[serde(default, skip_serializing_if = "is_zero")]
        wrap: f32,
        /// How much of the stack height's fine relief stays visible through
        /// the covered area, in `0..=1`. The added high-pass is
        /// `w * (1 - wrap) * preserve_details * (base_h - lowpass(base_h))`:
        /// a fully wrapped layer already takes the underlying relief.
        #[serde(default, skip_serializing_if = "is_zero")]
        preserve_details: f32,
        #[serde(default, skip_serializing_if = "is_zero")]
        blur_underlying: f32,
        #[serde(
            default = "default_frequency_radius",
            skip_serializing_if = "is_default_frequency_radius"
        )]
        frequency_radius: f32,
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        frequency_low: f32,
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        frequency_high: f32,
    },
    DecalLayer {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        extent: Extent,
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        #[serde(default = "default_true")]
        wrap: bool,
        roughness: Option<f32>,
        metallic: Option<f32>,
        height: Option<f32>,
    },
    PaintLayer {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        boundary: Boundary,
        extent: Extent,
        stroke_digest: [u8; 32],
        strokes: Vec<crate::PaintStroke>,
    },
    PaintMask {
        #[serde(default = "paint_boundary", skip_serializing_if = "is_paint_default")]
        boundary: Boundary,
        extent: Extent,
        stroke_digest: [u8; 32],
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        strokes: Vec<crate::BrushStroke>,
    },
    Levels {
        black: f32,
        white: f32,
        gamma: f32,
        boundary: Boundary,
    },
    Blur {
        sigma_source_px: f32,
        boundary: Boundary,
    },
    Seamless {
        method: SeamlessMethod,
        boundary: Boundary,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MaskKernel {
    Generate(crate::MaskComponent),
    Mesh {
        source: crate::MaskComponent,
        maps: crate::MeshMapKey,
    },
    Combine {
        op: crate::MaskOp,
        opacity: f32,
    },
    Modify(crate::MaskModifier),
    Normalize,
}

impl MaskKernel {
    pub(crate) fn validate(&self) -> Result<(), CoreError> {
        use crate::{MaskComponent as C, MaskModifier as M};
        if let Self::Generate(source) = self
            && let Some(adjust) = source.texture_adjustments()
        {
            range(adjust.min, 0.0, 1.0)?;
            range(adjust.max, adjust.min, 1.0)?;
        }
        match *self {
            Self::Mesh { ref source, maps } => {
                if !source.is_mesh_component() {
                    return Err(invalid("a mesh mask needs a mesh component"));
                }
                maps.validate()?;
                Self::Generate(source.clone()).validate()
            }
            Self::Generate(C::MeshNormalDirection {
                direction,
                threshold,
                softness,
            }) => {
                for value in direction {
                    range(value, -1.0, 1.0)?;
                }
                if direction.iter().map(|v| v * v).sum::<f32>() < 1e-8 {
                    return Err(invalid("mesh mask direction must be nonzero"));
                }
                range(threshold, -1.0, 1.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::MeshPositionGradient {
                offset, softness, ..
            }) => {
                range(offset, 0.0, 1.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::MeshId { colour, tolerance }) => {
                for value in colour {
                    range(value, 0.0, 1.0)?;
                }
                range(tolerance, 0.0, 1.0)
            }
            Self::Generate(C::Curvature { detail, .. } | C::AmbientOcclusion { detail }) => {
                range(detail, 0.0, 1.0)
            }
            Self::Generate(C::Solid { value }) => range(value, 0.0, 1.0),
            Self::Generate(C::PositionGradient {
                angle,
                offset,
                softness,
                ..
            }) => {
                range(angle, 0.0, 360.0)?;
                range(offset, -1.0, 1.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::NormalDirection {
                angle,
                tilt,
                softness,
            }) => {
                range(angle, 0.0, 360.0)?;
                range(tilt, 0.0, 90.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::Noise { scale, octaves, .. })
                if !(1..=64).contains(&scale) || !(1..=8).contains(&octaves) =>
            {
                Err(invalid("invalid mask noise scale or octaves"))
            }
            Self::Generate(C::TextureMap {
                ref image,
                tiling,
                offset,
                ..
            }) => {
                if !(1..=16).contains(&tiling)
                    || !offset.into_iter().all(f32::is_finite)
                    || image.source.interpretation == InputInterpretation::LinearNormal
                {
                    return Err(invalid("invalid mask texture parameters"));
                }
                image.source.extent.validate()
            }
            Self::Generate(C::Pattern {
                scale,
                angle,
                width,
                softness,
                offset_x,
                offset_y,
                ..
            }) => {
                if !(1..=64).contains(&scale) {
                    return Err(invalid("invalid mask pattern scale"));
                }
                range(angle, 0.0, 360.0)?;
                range(width, 0.0, 1.0)?;
                range(softness, 0.0, 1.0)?;
                range(offset_x, -1.0, 1.0)?;
                range(offset_y, -1.0, 1.0)
            }
            Self::Generate(C::BaseMap {
                channel: crate::LayerMaskChannel::Coverage,
                ..
            }) => Err(invalid("base map requires a material channel")),
            Self::Combine { opacity, .. } => range(opacity, 0.0, 1.0),
            Self::Modify(M::Levels { low, high }) => {
                range(low, 0.0, 1.0)?;
                range(high, 0.0, 1.0)?;
                if low >= high {
                    return Err(invalid("invalid mask levels"));
                }
                Ok(())
            }
            Self::Modify(M::Clamp { min, max }) => {
                range(min, 0.0, 1.0)?;
                range(max, min, 1.0)
            }
            Self::Modify(M::Blur { radius_px }) => range(radius_px, 0.0, 2048.0),
            Self::Modify(M::GradientRemap { ref stops }) => {
                if !(1..=crate::GradientStop::MAX_COUNT).contains(&stops.len())
                    || stops
                        .windows(2)
                        .any(|pair| pair[0].position > pair[1].position)
                {
                    return Err(invalid("mask remap requires 1..=8 sorted stops"));
                }
                for stop in stops {
                    range(stop.position, 0.0, 1.0)?;
                    range(stop.value, 0.0, 1.0)?;
                }
                Ok(())
            }
            Self::Modify(M::Distort {
                strength,
                scale,
                kind,
                ..
            }) => {
                if !(1..=64).contains(&scale) || kind == crate::NoiseKind::Worley {
                    return Err(invalid("invalid mask distort noise"));
                }
                range(strength, 0.0, 0.25)
            }
            Self::Modify(M::Projection {
                scale,
                offset,
                rotation,
            }) => crate::Placement {
                scale,
                offset,
                rotation,
                ..Default::default()
            }
            .validate(),
            _ => Ok(()),
        }
    }
}

fn default_softness() -> f32 {
    0.25
}

pub(crate) fn is_true(value: &bool) -> bool {
    *value
}

pub(crate) fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

pub(crate) fn default_frequency_radius() -> f32 {
    8.0
}

pub(crate) fn is_default_frequency_radius(value: &f32) -> bool {
    *value == default_frequency_radius()
}

pub(crate) fn is_one(value: &f32) -> bool {
    *value == 1.0
}

pub(crate) fn default_one() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

pub(crate) fn normalized_rotation(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let reduced = angle % TAU;
    if reduced <= -PI {
        reduced + TAU
    } else if reduced > PI {
        reduced - TAU
    } else {
        reduced
    }
}

fn paint_boundary() -> Boundary {
    Boundary::Repeat
}
fn is_paint_default(value: &Boundary) -> bool {
    *value == Boundary::Repeat
}

fn invalid(reason: &'static str) -> CoreError {
    CoreError::InvalidMaterial(reason)
}

fn finite(value: f32) -> Result<(), CoreError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(invalid("material parameters must be finite"))
    }
}

fn range(value: f32, min: f32, max: f32) -> Result<(), CoreError> {
    finite(value)?;
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(invalid("material parameter outside its permitted range"))
    }
}

fn positive(value: f32) -> Result<(), CoreError> {
    finite(value)?;
    if value > 0.0 {
        Ok(())
    } else {
        Err(invalid("solver tolerances must be positive"))
    }
}

fn bands(values: &[f32]) -> Result<(), CoreError> {
    if !(1..=MAX_PYRAMID_BANDS).contains(&values.len()) {
        return Err(invalid("pyramid requires 1..=16 bands"));
    }
    values.iter().try_for_each(|value| finite(*value))
}

fn splat(grid: u32, overlap: f32) -> Result<(), CoreError> {
    if !(2..=8).contains(&grid) {
        return Err(invalid("splat grid must be in 2..=8"));
    }
    range(overlap, 0.1, 0.5)
}

impl SeamlessBase {
    pub fn validate(&self) -> Result<(), CoreError> {
        match *self {
            Self::OffsetBlend { overlap } => range(overlap, 0.1, 0.5),
            Self::Splat { grid, overlap, .. } => splat(grid, overlap),
        }
    }
}

impl SeamlessMethod {
    pub fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::OffsetBlend { overlap } => range(*overlap, 0.1, 0.5),
            Self::Splat { grid, overlap, .. } => splat(*grid, *overlap),
            Self::Histogram { base, strength } => {
                base.validate()?;
                range(*strength, 0.0, 1.0)
            }
        }
    }
}

impl MaterialNodeParams {
    pub fn maximum_stroke_id(&self) -> Option<u64> {
        match self {
            Self::PaintMask { strokes, .. } => strokes.iter().map(|s| s.id.0).max(),
            Self::PaintLayer { strokes, .. } => strokes.iter().map(|s| s.stroke.id.0).max(),
            _ => None,
        }
    }

    pub fn has_projected_strokes(&self, mesh_hash: [u8; 32]) -> bool {
        let uses_mesh = |s: &crate::BrushStroke| {
            s.projected
                .as_ref()
                .is_some_and(|p| p.mesh_hash == mesh_hash)
        };
        match self {
            Self::PaintMask { strokes, .. } => strokes.iter().any(uses_mesh),
            Self::PaintLayer { strokes, .. } => strokes.iter().any(|s| uses_mesh(&s.stroke)),
            _ => false,
        }
    }
    /// K25 always has Levels. A fused authored stack can omit the operation.
    pub fn bypass_mask_levels(&self) -> bool {
        matches!(self, Self::SmartMask { document: Some(stack), .. } if !stack.evaluated().any(|i|
            matches!(i.kind, crate::MaskItemKind::Modifier(crate::MaskModifier::Levels { .. }))))
    }
    pub fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::SolidSource { values, extent, .. } => {
                extent.validate()?;
                values.validate()
            }
            Self::LegacySource(source) => NodeParams::Source(source.clone()).validate(),
            Self::ScalarSource { source, channel } => {
                if !matches!(
                    channel,
                    OutputPort::Roughness | OutputPort::Metallic | OutputPort::Ao
                ) || source.interpretation != InputInterpretation::LinearHeight
                {
                    return Err(invalid("invalid scalar source interpretation or output"));
                }
                source.extent.validate()
            }
            Self::ColorSource(source)
            | Self::HeightSource(source)
            | Self::NormalSource { source, .. } => {
                source.extent.validate()?;
                let expected = match self {
                    Self::ColorSource(_) => InputInterpretation::SrgbPhoto,
                    Self::HeightSource(_) => InputInterpretation::LinearHeight,
                    _ => InputInterpretation::LinearNormal,
                };
                if source.interpretation != expected {
                    return Err(invalid(
                        "source interpretation does not match its semantic type",
                    ));
                }
                Ok(())
            }
            Self::HeightFromAlbedo {
                band_weights,
                coarse_weight,
                ..
            } => {
                bands(band_weights)?;
                finite(*coarse_weight)
            }
            Self::NormalizeHeight {} => Ok(()),
            Self::MaskStage { kernel, extent, .. } => {
                extent.validate()?;
                if matches!(kernel, MaskKernel::Generate(source) if source.is_mesh_component()) {
                    return Err(invalid("mesh component requires a bound mesh mask stage"));
                }
                kernel.validate()
            }
            Self::SmartMask {
                detail,
                low,
                high,
                breakup,
                noise_scale,
                ..
            } => {
                range(*detail, 0.0, 1.0)?;
                range(*low, 0.0, 1.0)?;
                range(*high, 0.0, 1.0)?;
                if low >= high || !(1..=64).contains(noise_scale) {
                    return Err(invalid("invalid smart mask interval or noise scale"));
                }
                range(*breakup, 0.0, 1.0)
            }
            Self::NormalFromHeight {
                strength,
                scale_weights,
                ..
            } => {
                ParameterId::Strength.validate(*strength)?;
                bands(scale_weights)
            }
            Self::HeightFromNormal {
                v_cycles,
                pre_smooth,
                post_smooth,
                coarsest_iterations,
                relative_tolerance,
                absolute_tolerance,
                ..
            } => {
                if !(1..=16).contains(v_cycles)
                    || *pre_smooth == 0
                    || *post_smooth == 0
                    || *coarsest_iterations == 0
                {
                    return Err(invalid("invalid solver iteration budget"));
                }
                positive(*relative_tolerance)?;
                positive(*absolute_tolerance)
            }
            Self::HorizonAo {
                directions,
                steps,
                radius_source_px,
                bias,
                ..
            } => {
                if !(4..=32).contains(directions) || !(4..=32).contains(steps) {
                    return Err(invalid("AO directions and steps must be in 4..=32"));
                }
                range(*radius_source_px, 1.0, 512.0)?;
                range(*bias, 0.0, f32::MAX)
            }
            Self::Curvature {
                edge_scale,
                cavity_scale,
                ..
            } => {
                range(*edge_scale, 0.0, f32::MAX)?;
                range(*cavity_scale, 0.0, f32::MAX)
            }
            Self::Roughness { curve, base, .. } => {
                if !(2..=16).contains(&curve.len()) {
                    return Err(invalid("roughness curve requires 2..=16 knots"));
                }
                for [x, y] in curve {
                    range(*x, 0.0, 1.0)?;
                    range(*y, 0.0, 1.0)?;
                }
                if curve.windows(2).any(|pair| pair[0][0] >= pair[1][0]) {
                    return Err(invalid("roughness curve abscissas must strictly increase"));
                }
                range(*base, 0.0, 1.0)
            }
            Self::Metallic {
                picked_color,
                radius,
                threshold,
                feather,
                ..
            } => {
                for value in picked_color {
                    range(*value, 0.0, 1.0)?;
                }
                range(*radius, 0.0, 3.0_f32.sqrt())?;
                range(*threshold, 0.0, 1.0)?;
                range(*feather, 0.0, f32::MAX)
            }
            Self::GroupLayer {
                ordinal,
                opacity,
                extent,
                ..
            } => {
                if *ordinal == 0 {
                    return Err(invalid("group ordinals start at one"));
                }
                extent.validate()?;
                range(*opacity, 0.0, 1.0)
            }
            Self::MaterialLayer {
                ordinal,
                opacity,
                extent,
                height_blend,
                offset,
                softness,
                height_scale,
                wrap,
                preserve_details,
                blur_underlying,
                frequency_radius,
                frequency_low,
                frequency_high,
                surface,
                placement,
                box_maps,
                channels,
                ..
            } => {
                placement.validate()?;
                if let Some(maps) = box_maps {
                    maps.validate()?;
                    if placement.projection.is_uv() {
                        return Err(invalid("Box maps require Box projection"));
                    }
                }
                channels.validate()?;
                match surface {
                    crate::SurfaceBinding::Imported {
                        region: Some([u0, v0, u1, v1]),
                        ..
                    } if ![u0, v0, u1, v1]
                        .into_iter()
                        .all(|v| (0.0..=1.0).contains(v))
                        || u0 >= u1
                        || v0 >= v1 =>
                    {
                        return Err(invalid("invalid atlas region"));
                    }
                    crate::SurfaceBinding::Solid(v) => v.validate()?,
                    crate::SurfaceBinding::Noise(v) => v.validate()?,
                    crate::SurfaceBinding::Liquid(v) => {
                        v.validate()?;
                        if *height_blend {
                            return Err(invalid("liquid uses fill coverage"));
                        }
                    }
                    _ => {}
                }
                if *ordinal == 0 {
                    return Err(invalid("material layer ordinals start at one"));
                }
                extent.validate()?;
                range(*opacity, 0.0, 1.0)?;
                range(*offset, -1.0, 1.0)?;
                range(*softness, 0.0, 1.0)?;
                range(*height_scale, 0.0, 4.0)?;
                range(*wrap, 0.0, 1.0)?;
                range(*preserve_details, 0.0, 1.0)?;
                range(*blur_underlying, 0.0, 128.0)?;
                range(*frequency_radius, 0.0, 128.0)?;
                range(*frequency_low, 0.0, 2.0)?;
                range(*frequency_high, 0.0, 2.0)
            }
            Self::DecalLayer {
                ordinal,
                opacity,
                extent,
                center,
                size,
                rotation,
                roughness,
                metallic,
                height,
                ..
            } => {
                if *ordinal == 0
                    || !center.iter().all(|v| v.is_finite())
                    || !rotation.is_finite()
                    || !size.iter().all(|v| *v > 0.0 && *v <= 8.0)
                {
                    return Err(invalid("invalid decal ordinal or transform"));
                }
                for value in [Some(*opacity), *roughness, *metallic, *height]
                    .into_iter()
                    .flatten()
                {
                    range(value, 0.0, 1.0)?;
                }
                extent.validate()
            }
            Self::PaintLayer {
                ordinal,
                opacity,
                extent,
                stroke_digest,
                strokes,
                ..
            } => {
                if *ordinal == 0 {
                    return Err(invalid("paint ordinals start at one"));
                }
                range(*opacity, 0.0, 1.0)?;
                extent.validate()?;
                let mut ids = std::collections::BTreeSet::new();
                if strokes.iter().any(|s| !ids.insert(s.stroke.id.0)) {
                    return Err(invalid("duplicate stroke ID"));
                }
                if crate::paint_stroke_digest(strokes)? != *stroke_digest {
                    return Err(invalid("paint digest does not match vector data"));
                }
                Ok(())
            }
            Self::PaintMask {
                extent,
                stroke_digest,
                strokes,
                ..
            } => {
                extent.validate()?;
                let mut ids = std::collections::BTreeSet::new();
                for stroke in strokes {
                    if !ids.insert(stroke.id.0) {
                        return Err(invalid("duplicate stroke ID"));
                    }
                }
                // Digest-only schema-2 masks remain readable with their original
                // cache identity. Vector-bearing masks must prove their identity.
                if !strokes.is_empty() && crate::stroke_digest(strokes)? != *stroke_digest {
                    return Err(invalid("stroke digest does not match vector data"));
                }
                Ok(())
            }
            Self::Levels {
                black,
                white,
                gamma,
                ..
            } => NodeParams::Levels {
                black: *black,
                white: *white,
                gamma: *gamma,
            }
            .validate(),
            Self::Blur {
                sigma_source_px, ..
            } => ParameterId::SigmaSourcePx.validate(*sigma_source_px),
            Self::Seamless { method, .. } => method.validate(),
        }
    }

    /// Convention of a normal-valued output. Consumers resolve it from the source
    /// reference and canonicalize once; no convention is inferred from a filename.
    pub const fn normal_convention(&self) -> Option<NormalConvention> {
        match self {
            Self::NormalSource { convention, .. } | Self::NormalFromHeight { convention, .. } => {
                Some(*convention)
            }
            _ => None,
        }
    }

    /// Decoded source and convention of an imported normal map.
    pub fn normal_source(&self) -> Option<(&SourceDescriptor, NormalConvention)> {
        match self {
            Self::NormalSource { source, convention } => Some((source, *convention)),
            _ => None,
        }
    }

    /// The linked image descriptor on a source node, for project relinking.
    pub fn linked_source_mut(&mut self) -> Option<&mut SourceDescriptor> {
        match self {
            Self::LegacySource(source)
            | Self::ColorSource(source)
            | Self::HeightSource(source)
            | Self::ScalarSource { source, .. }
            | Self::NormalSource { source, .. } => Some(source),
            _ => None,
        }
    }

    pub fn color_source(&self) -> Option<&SourceDescriptor> {
        match self {
            Self::ColorSource(source) => Some(source),
            _ => None,
        }
    }

    fn source_extent(&self) -> Option<Extent> {
        match self {
            Self::LegacySource(source)
            | Self::ColorSource(source)
            | Self::HeightSource(source)
            | Self::ScalarSource { source, .. }
            | Self::NormalSource { source, .. } => Some(source.extent),
            Self::PaintMask { extent, .. }
            | Self::SolidSource { extent, .. }
            | Self::MaskStage { extent, .. }
            | Self::GroupLayer { extent, .. }
            | Self::PaintLayer { extent, .. }
            | Self::MaterialLayer { extent, .. }
            | Self::DecalLayer { extent, .. } => Some(*extent),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialNode {
    pub id: NodeId,
    /// Canonical order: required semantic input first, optional mask second.
    /// No mask edge means constant one. Explicit references are never defaulted.
    pub inputs: Vec<InputEdge>,
    pub params: MaterialNodeParams,
}

impl MaterialNode {
    /// Detail outputs with an incoming channel alias that input until a
    /// visible material layer contributes its own map.
    pub fn detail_passthrough(&self, port: OutputPort) -> bool {
        crate::layers::is_layer(self)
            && crate::layers::DETAIL_CHANNELS.contains(&port)
            && self
                .inputs
                .iter()
                .any(|e| Some(e.port) == port.stack_input())
            && (!self
                .inputs
                .iter()
                .any(|e| e.port == InputPort::LayerChannel(port))
                || matches!(self.params, MaterialNodeParams::MaterialLayer { channels, .. } if !channels.contributes(port))
                || matches!(
                    self.params,
                    MaterialNodeParams::GroupLayer { visible: false, .. }
                        | MaterialNodeParams::GroupLayer { opacity: 0.0, .. }
                        | MaterialNodeParams::MaterialLayer { visible: false, .. }
                        | MaterialNodeParams::MaterialLayer {
                            opacity: 0.0,
                            full_coverage: false,
                            ..
                        }
                ))
    }

    pub fn mask_input(&self) -> Result<Option<MaskInput>, CoreError> {
        self.validate()?;
        if crate::layers::supports_mask(self) {
            return Ok(Some(
                self.inputs
                    .last()
                    .filter(|e| e.port == InputPort::Mask)
                    .map_or(MaskInput::ConstantOne, |e| MaskInput::Output(e.source)),
            ));
        }
        if !matches!(
            self.params,
            MaterialNodeParams::Roughness { .. } | MaterialNodeParams::Metallic { .. }
        ) {
            return Ok(None);
        }
        Ok(Some(
            self.inputs.get(1).map_or(MaskInput::ConstantOne, |edge| {
                MaskInput::Output(edge.source)
            }),
        ))
    }

    pub fn primary_output(&self) -> OutputPort {
        match &self.params {
            _ if crate::layers::is_layer(self) => self
                .inputs
                .first()
                .map_or(OutputPort::Albedo, |edge| edge.source.port),
            MaterialNodeParams::ColorSource(_) | MaterialNodeParams::SolidSource { .. } => {
                OutputPort::Albedo
            }
            MaterialNodeParams::ScalarSource { channel, .. } => *channel,
            MaterialNodeParams::NormalSource { .. }
            | MaterialNodeParams::NormalFromHeight { .. } => OutputPort::Normal,
            MaterialNodeParams::HorizonAo { .. } => OutputPort::Ao,
            MaterialNodeParams::Curvature { .. } => OutputPort::Curvature,
            MaterialNodeParams::Roughness { .. } => OutputPort::Roughness,
            MaterialNodeParams::Metallic { .. } => OutputPort::Metallic,
            MaterialNodeParams::PaintMask { .. }
            | MaterialNodeParams::SmartMask { .. }
            | MaterialNodeParams::MaskStage { .. } => OutputPort::Mask,
            MaterialNodeParams::Seamless { .. }
                if self
                    .inputs
                    .first()
                    .is_some_and(|input| input.port == InputPort::Color) =>
            {
                OutputPort::Albedo
            }
            _ => OutputPort::Height,
        }
    }

    pub fn has_output(&self, port: OutputPort) -> bool {
        if matches!(self.params, MaterialNodeParams::SolidSource { .. }) {
            return crate::layers::CHANNELS.contains(&port);
        }
        if crate::layers::is_layer(self) {
            if port == OutputPort::BlendMask {
                return true;
            }
            return crate::layers::STACK_CHANNELS.contains(&port)
                && self.inputs.iter().any(|edge| {
                    (Some(edge.port) == port.stack_input()
                        || (crate::layers::DETAIL_CHANNELS.contains(&port)
                            && edge.port == InputPort::LayerChannel(port)))
                        && edge.source.port == port
                });
        }
        self.primary_output() == port
            || (matches!(self.params, MaterialNodeParams::Curvature { .. })
                && matches!(port, OutputPort::Edge | OutputPort::Cavity))
    }

    /// Per-node validation also used by the cache boundary. Parent references and
    /// extents require the full graph and are checked during DTO conversion.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.params.validate()?;
        use MaterialNodeParams as P;
        let layer_inputs = match self.inputs.split_last() {
            Some((mask, rest))
                if mask.port == InputPort::Mask && mask.source.port == OutputPort::Mask =>
            {
                rest
            }
            _ => &self.inputs,
        };
        let layer_inputs = match layer_inputs.split_last() {
            Some((clip, rest))
                if clip.port == InputPort::Clip && clip.source.port == OutputPort::BlendMask =>
            {
                rest
            }
            _ => layer_inputs,
        };
        let (required, optional_mask) = match self.params {
            P::GroupLayer { ref children, .. } => {
                let mut edges = layer_inputs.iter().peekable();
                let mut incoming = Vec::new();
                for port in crate::layers::STACK_CHANNELS {
                    if edges
                        .next_if(|e| Some(e.port) == port.stack_input() && e.source.port == port)
                        .is_some()
                    {
                        incoming.push(port);
                    }
                }
                if incoming.is_empty() {
                    return Err(invalid("group requires incoming channels"));
                }
                for port in crate::layers::STACK_CHANNELS {
                    if edges
                        .next_if(|e| {
                            e.port == InputPort::LayerChannel(port) && e.source.port == port
                        })
                        .is_none()
                        && incoming.contains(&port)
                    {
                        return Err(invalid("group requires matching result channels"));
                    }
                }
                for (i, id) in children.iter().enumerate() {
                    if edges
                        .next_if(|e| {
                            e.port == InputPort::ChildCoverage(i as u32)
                                && e.source.node == *id
                                && e.source.port == OutputPort::BlendMask
                        })
                        .is_none()
                    {
                        return Err(invalid("incorrect group child coverage"));
                    }
                }
                return if edges.next().is_none() {
                    Ok(())
                } else {
                    Err(invalid("incorrect group inputs"))
                };
            }
            P::MaskStage { ref kernel, .. } => {
                use crate::{CurvatureMode, MaskComponent as C};
                let matches_input = |i: usize, port, source| {
                    self.inputs
                        .get(i)
                        .is_some_and(|e| e.port == port && e.source.port == source)
                };
                let valid = match kernel {
                    MaskKernel::Generate(source) => {
                        let input = match *source {
                            C::Height => Some((InputPort::Height, OutputPort::Height)),
                            C::NormalDirection { .. } if !self.inputs.is_empty() => {
                                Some((InputPort::Normal, OutputPort::Normal))
                            }
                            C::Curvature { mode, .. } => Some((
                                InputPort::Mask,
                                if mode == CurvatureMode::Edges {
                                    OutputPort::Edge
                                } else {
                                    OutputPort::Cavity
                                },
                            )),
                            C::AmbientOcclusion { .. } => Some((InputPort::Mask, OutputPort::Ao)),
                            C::Paint { .. } => Some((InputPort::Mask, OutputPort::Mask)),
                            C::Layer { channel, .. } | C::BaseMap { channel, .. } => {
                                Some((InputPort::Mask, channel.port()))
                            }
                            C::TextureMap { ref image, .. } => Some((
                                InputPort::DecalImage,
                                if image.source.interpretation == InputInterpretation::SrgbPhoto {
                                    OutputPort::Albedo
                                } else {
                                    OutputPort::Height
                                },
                            )),
                            _ => None,
                        };
                        match input {
                            Some((p, o)) => self.inputs.len() == 1 && matches_input(0, p, o),
                            None => self.inputs.is_empty(),
                        }
                    }
                    MaskKernel::Modify(_) | MaskKernel::Normalize => {
                        self.inputs.len() == 1
                            && matches_input(0, InputPort::Mask, OutputPort::Mask)
                    }
                    MaskKernel::Mesh { .. } => self.inputs.is_empty(),
                    MaskKernel::Combine { .. } => {
                        self.inputs.len() == 2
                            && matches_input(0, InputPort::Mask, OutputPort::Mask)
                            && matches_input(1, InputPort::MaskField, OutputPort::Mask)
                    }
                };
                return if valid {
                    Ok(())
                } else {
                    Err(invalid("incorrect mask stage inputs"))
                };
            }
            P::SmartMask { source, .. } => {
                let valid = match (source.input(), self.inputs.as_slice()) {
                    (None, []) => true,
                    (Some(port), [edge]) => {
                        edge.source.port == port
                            && edge.port == port.input_port().unwrap_or(InputPort::Mask)
                    }
                    _ => false,
                };
                return if valid {
                    Ok(())
                } else {
                    Err(invalid("incorrect smart mask input"))
                };
            }
            P::MaterialLayer { surface, .. } => {
                let (stack, material) = layer_inputs.split_at(
                    layer_inputs
                        .iter()
                        .position(|e| matches!(e.port, InputPort::LayerChannel(_)))
                        .unwrap_or(layer_inputs.len()),
                );
                let mut channels = stack.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    let present = channels.next_if(|edge| {
                        Some(edge.port) == port.stack_input() && edge.source.port == port
                    });
                    if port == OutputPort::Height && present.is_none() {
                        return Err(invalid("material layers require stack height"));
                    }
                }
                let mut private = material.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    let present = private
                        .next_if(|e| {
                            e.port == InputPort::LayerChannel(port) && e.source.port == port
                        })
                        .is_some();
                    if surface.is_generated() && present != crate::layers::CHANNELS.contains(&port)
                    {
                        return Err(invalid("incorrect generated layer channels"));
                    }
                }
                if matches!(surface, crate::SurfaceBinding::Imported { .. }) {
                    private.next_if(|e| {
                        e.port == InputPort::LayerChannel(OutputPort::BlendMask)
                            && e.source.port == OutputPort::Height
                    });
                    private.next_if(|e| {
                        e.port == InputPort::LayerChannel(OutputPort::Mask)
                            && matches!(e.source.port, OutputPort::Height | OutputPort::Albedo)
                    });
                }
                if channels.next().is_some()
                    || private.next().is_some()
                    || (matches!(
                        surface,
                        crate::SurfaceBinding::Solid(_)
                            | crate::SurfaceBinding::Noise(_)
                            | crate::SurfaceBinding::Liquid(_)
                    ) && !material.is_empty())
                {
                    return Err(invalid("incorrect material layer channels or order"));
                }
                return Ok(());
            }
            P::DecalLayer {
                roughness,
                metallic,
                height,
                ..
            } => {
                let Some((image, channels)) = layer_inputs.split_last() else {
                    return Err(invalid("decal requires an image"));
                };
                if image.port != InputPort::DecalImage
                    || image.source.port != OutputPort::Albedo
                    || channels.is_empty()
                {
                    return Err(invalid("incorrect decal image or missing channel inputs"));
                }
                let mut edges = channels.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    let present = edges
                        .next_if(|edge| {
                            edge.source.port == port && Some(edge.port) == port.stack_input()
                        })
                        .is_some();
                    let enabled = match port {
                        OutputPort::Roughness => roughness.is_some(),
                        OutputPort::Metallic => metallic.is_some(),
                        OutputPort::Height => height.is_some(),
                        _ => false,
                    };
                    if enabled && !present {
                        return Err(invalid("enabled decal channel has no input"));
                    }
                }
                if edges.next().is_some() {
                    return Err(invalid("incorrect decal channel semantics or order"));
                }
                return Ok(());
            }
            P::PaintLayer { ref strokes, .. } => {
                if self
                    .inputs
                    .last()
                    .is_some_and(|e| e.port == InputPort::Mask)
                {
                    return Err(invalid("paint layers do not support authored masks"));
                }
                let mut inputs = layer_inputs.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    if inputs
                        .next_if(|edge| {
                            edge.source.port == port && Some(edge.port) == port.stack_input()
                        })
                        .is_none()
                        && strokes.iter().any(|s| s.paint.channel(port).is_some())
                    {
                        return Err(invalid("painted channel has no input"));
                    }
                }
                if layer_inputs.is_empty() || inputs.next().is_some() {
                    return Err(invalid("incorrect paint layer input semantics or order"));
                }
                return Ok(());
            }
            P::SolidSource { .. }
            | P::LegacySource(_)
            | P::ColorSource(_)
            | P::HeightSource(_)
            | P::ScalarSource { .. }
            | P::NormalSource { .. }
            | P::PaintMask { .. } => (None, false),
            P::HeightFromAlbedo { .. } => (Some(InputPort::Color), false),
            // The final Normal and AO maps: the height they derive from, then
            // the stack detail channel they combine with, if the base has one.
            P::NormalFromHeight { .. } | P::HorizonAo { .. } => {
                let detail = match self.params {
                    P::NormalFromHeight { .. } => OutputPort::Normal,
                    _ => OutputPort::Ao,
                };
                let height = |edge: &InputEdge| {
                    edge.port == InputPort::Height && edge.source.port == OutputPort::Height
                };
                let valid = match self.inputs.as_slice() {
                    [h] => height(h),
                    [h, d] => {
                        height(h) && Some(d.port) == detail.stack_input() && d.source.port == detail
                    }
                    _ => return Err(invalid("incorrect material input arity")),
                };
                return if valid {
                    Ok(())
                } else {
                    Err(invalid("incorrect material input semantic or port order"))
                };
            }
            P::NormalizeHeight {} | P::Levels { .. } | P::Blur { .. } => {
                (Some(InputPort::Height), false)
            }
            P::HeightFromNormal { .. } | P::Curvature { .. } => (Some(InputPort::Normal), false),
            P::Roughness { .. } | P::Metallic { .. } => (Some(InputPort::Color), true),
            P::Seamless { .. } => {
                let port = self
                    .inputs
                    .first()
                    .map(|edge| edge.port)
                    .ok_or(CoreError::MissingInput(self.id))?;
                if !matches!(port, InputPort::Color | InputPort::Height) {
                    return Err(invalid("seamless requires color or height"));
                }
                (Some(port), false)
            }
        };
        let minimum = usize::from(required.is_some());
        if self.inputs.len() < minimum || self.inputs.len() > minimum + usize::from(optional_mask) {
            return Err(invalid("incorrect material input arity"));
        }
        for (index, edge) in self.inputs.iter().enumerate() {
            let expected = if index == 0 {
                required
            } else {
                Some(InputPort::Mask)
            };
            if Some(edge.port) != expected || edge.source.port.input_port() != Some(edge.port) {
                return Err(invalid("incorrect material input semantic or port order"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialGraphDto {
    pub schema_version: u32,
    pub graph: Vec<MaterialNode>,
    pub outputs: MaterialOutputs,
    pub selected_output: OutputRef,
}

impl MaterialGraphDto {
    pub(crate) fn node(&self, id: NodeId) -> Option<&MaterialNode> {
        self.index(id).ok().map(|index| &self.graph[index])
    }

    /// Live and compiled graphs are sorted by ID; an untrusted DTO may not be.
    fn index(&self, id: NodeId) -> Result<usize, CoreError> {
        self.graph
            .binary_search_by_key(&id, |node| node.id)
            .ok()
            .or_else(|| self.graph.iter().position(|node| node.id == id))
            .ok_or(CoreError::MissingNode(id))
    }

    fn check_output(&self, output: OutputRef) -> Result<(), CoreError> {
        let node = self
            .node(output.node)
            .ok_or(CoreError::MissingNode(output.node))?;
        if !node.has_output(output.port) {
            return Err(invalid("node does not provide the referenced output port"));
        }
        Ok(())
    }

    fn topological_indices(&self) -> Result<Vec<usize>, CoreError> {
        // Kahn traversal covers disconnected branches and avoids recursive stacks.
        let mut pending: Vec<_> = self.graph.iter().map(|node| node.inputs.len()).collect();
        let mut consumers = vec![Vec::new(); self.graph.len()];
        for (index, node) in self.graph.iter().enumerate() {
            for input in &node.inputs {
                consumers[self.index(input.source.node)?].push(index);
            }
        }
        let mut ready: Vec<_> = pending
            .iter()
            .enumerate()
            .filter_map(|(index, count)| (*count == 0).then_some(index))
            .collect();
        let mut ordered = Vec::with_capacity(self.graph.len());
        while let Some(index) = ready.pop() {
            ordered.push(index);
            for consumer in &consumers[index] {
                pending[*consumer] -= 1;
                if pending[*consumer] == 0 {
                    ready.push(*consumer);
                }
            }
        }
        if ordered.len() != self.graph.len() {
            let index = pending
                .iter()
                .position(|count| *count != 0)
                .expect("unvisited cycle");
            return Err(CoreError::Cycle(self.graph[index].id));
        }
        Ok(ordered)
    }

    pub(crate) fn extents(&self) -> Result<Vec<Extent>, CoreError> {
        let mut extents = vec![None; self.graph.len()];
        for index in self.topological_indices()? {
            let node = &self.graph[index];
            let mut extent = node.params.source_extent();
            // Procedural noise has no parent. Its tile size belongs to the layer.
            if matches!(
                node.params,
                MaterialNodeParams::SmartMask {
                    source: MaskSource::Noise,
                    ..
                }
            ) {
                extent = self
                    .graph
                    .iter()
                    .find(|owner| crate::layers::mask_id(owner) == Some(node.id))
                    .and_then(|owner| owner.params.source_extent());
            }
            for input in &node.inputs {
                if matches!(
                    input.port,
                    InputPort::DecalImage | InputPort::LayerChannel(_)
                ) {
                    continue;
                }
                let parent =
                    extents[self.index(input.source.node)?].expect("parent before consumer");
                if extent.is_some_and(|value| value != parent) {
                    return Err(invalid(
                        "material input extents must match; resizing is explicit",
                    ));
                }
                extent = Some(parent);
            }
            extents[index] = Some(extent.ok_or_else(|| invalid("node has no extent"))?);
        }
        Ok(extents
            .into_iter()
            .map(|extent| extent.expect("all nodes visited"))
            .collect())
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        self.checked().map(|_| ())
    }

    /// Validate and split into the base material and layer document.
    pub(crate) fn checked(&self) -> Result<(Self, crate::LayerDoc), CoreError> {
        if self.schema_version != MATERIAL_GRAPH_SCHEMA_VERSION {
            return Err(CoreError::UnknownSchema(self.schema_version));
        }
        if self.graph.is_empty() || self.graph.len() > MAX_MATERIAL_NODES {
            return Err(crate::document::node_limit());
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut brush_points = 0;
        let mut paint_points = 0;
        for node in &self.graph {
            if !ids.insert(node.id) {
                return Err(CoreError::DuplicateNode(node.id));
            }
            node.validate()?;
            if let MaterialNodeParams::PaintLayer { strokes, .. } = &node.params {
                paint_points += strokes
                    .iter()
                    .map(|s| s.stroke.point_count())
                    .sum::<usize>();
                if paint_points > crate::MAX_PAINT_LAYER_POINTS {
                    return Err(invalid("graph paint layer point limit exceeded"));
                }
            }
            if let MaterialNodeParams::PaintMask { strokes, .. } = &node.params {
                brush_points += strokes
                    .iter()
                    .map(crate::BrushStroke::point_count)
                    .sum::<usize>();
                if brush_points > crate::MAX_BRUSH_POINTS {
                    return Err(invalid("graph brush point limit exceeded"));
                }
            }
        }
        for node in &self.graph {
            for input in &node.inputs {
                self.check_output(input.source)?;
            }
        }
        if self.outputs.is_empty() {
            return Err(invalid("material graph requires named outputs"));
        }
        for (kind, output) in &self.outputs {
            self.check_output(*output)?;
            if *kind != output.port.map_kind() {
                return Err(invalid("named map does not match its output port"));
            }
        }
        self.check_output(self.selected_output)?;
        self.extents()?;
        crate::document::decompile(self)
    }
}

impl TryFrom<MaterialGraphDto> for Graph {
    type Error = CoreError;

    fn try_from(mut dto: MaterialGraphDto) -> Result<Self, Self::Error> {
        let (base, mut layers) = dto.checked()?;
        if layers.walk().any(|l| l.mask.is_some()) {
            layers.layers.iter_mut().for_each(crate::Layer::normalize);
            let maps = crate::document::model_map_key(&dto)?;
            return Ok(Self::from_material(crate::document::compile_with_model(
                &base, &layers, maps,
            )?));
        }
        for node in &mut dto.graph {
            if let MaterialNodeParams::DecalLayer { rotation, .. } = &mut node.params {
                *rotation = normalized_rotation(*rotation);
            }
        }
        dto.graph.sort_unstable_by_key(|node| node.id);
        Ok(Self::from_material(dto))
    }
}

impl Graph {
    pub fn is_material(&self) -> bool {
        self.material.is_some()
    }

    /// Immutable material nodes sorted by stable ID, empty for a legacy graph.
    pub fn material_nodes(&self) -> &[MaterialNode] {
        self.material.as_ref().map_or(&[], |dto| &dto.graph)
    }

    pub fn material_node(&self, id: NodeId) -> Option<&MaterialNode> {
        self.material.as_ref()?.node(id)
    }

    /// Resolve the evaluated mask texture referenced by an authored layer ID.
    pub fn layer_mask_output(&self, layer: NodeId) -> Option<OutputRef> {
        self.material_node(layer)?
            .inputs
            .iter()
            .find(|edge| edge.port == InputPort::Mask)
            .map(|edge| edge.source)
    }

    pub fn material_outputs(&self) -> Option<&MaterialOutputs> {
        self.material.as_ref().map(|dto| &dto.outputs)
    }

    pub fn selected_output_ref(&self) -> OutputRef {
        self.material.as_ref().map_or_else(
            || OutputRef {
                node: self.selected_output(),
                port: legacy_output(
                    self.node(self.selected_output())
                        .expect("validated selection"),
                ),
            },
            |dto| dto.selected_output,
        )
    }

    pub fn topological_material_nodes(&self) -> Vec<&MaterialNode> {
        self.material.as_ref().map_or_else(Vec::new, |dto| {
            dto.topological_indices()
                .expect("validated graph")
                .into_iter()
                .map(|index| &dto.graph[index])
                .collect()
        })
    }

    pub fn material_output_extent(&self, output: OutputRef) -> Result<Extent, CoreError> {
        let dto = self
            .material
            .as_ref()
            .ok_or_else(|| invalid("requires a material graph"))?;
        dto.check_output(output)?;
        Ok(self.material_extent(dto.index(output.node)?))
    }

    pub fn output_normal_convention(
        &self,
        output: OutputRef,
    ) -> Result<Option<NormalConvention>, CoreError> {
        if let Some(dto) = &self.material {
            dto.check_output(output)?;
            if output.port != OutputPort::Normal {
                return Ok(None);
            }
            let mut node = dto.node(output.node).expect("checked output");
            // A passthrough retains its parent's convention. A material
            // blend canonicalizes both inputs and outputs OpenGL normals.
            while crate::layers::is_layer(node) {
                if matches!(node.params, MaterialNodeParams::GroupLayer { .. })
                    && !node.detail_passthrough(output.port)
                {
                    // A child that writes detail produces OpenGL. If every
                    // child aliases the entering detail, its convention survives.
                    let result = node
                        .inputs
                        .iter()
                        .find(|e| e.port == InputPort::LayerChannel(output.port))
                        .expect("checked group result");
                    node = dto.node(result.source.node).expect("validated input");
                    continue;
                }
                if !node.detail_passthrough(output.port) {
                    return Ok(Some(NormalConvention::OpenGl));
                }
                let below = node
                    .inputs
                    .iter()
                    .find(|edge| Some(edge.port) == output.port.stack_input())
                    .expect("checked layer output");
                node = dto.node(below.source.node).expect("validated input");
            }
            return Ok(node.params.normal_convention());
        }
        let node = self
            .node(output.node)
            .ok_or(CoreError::MissingNode(output.node))?;
        if legacy_output(node) != output.port {
            return Err(invalid("invalid legacy output port"));
        }
        Ok((output.port == OutputPort::Normal).then_some(NormalConvention::OpenGl))
    }

    /// Fallible schema-1 adapter for callers that may receive either graph kind.
    pub fn legacy_dto(&self) -> Result<GraphDto, CoreError> {
        GraphDto::try_from(self.clone())
    }
}

fn legacy_output(node: &Node) -> OutputPort {
    if matches!(node.params, NodeParams::NormalFromHeight { .. }) {
        OutputPort::Normal
    } else {
        OutputPort::Height
    }
}

impl From<Graph> for MaterialGraphDto {
    fn from(mut graph: Graph) -> Self {
        if let Some(dto) = graph.material.take() {
            return dto;
        }
        let selected_output = graph.selected_output_ref();
        let mut outputs = MaterialOutputs::new();
        for node in graph.topological_nodes() {
            let port = legacy_output(node);
            outputs.insert(
                port.map_kind(),
                OutputRef {
                    node: node.id,
                    port,
                },
            );
        }
        outputs.insert(selected_output.port.map_kind(), selected_output);
        let nodes = graph
            .nodes()
            .iter()
            .map(|node| {
                let params = match &node.params {
                    NodeParams::Source(source) => MaterialNodeParams::LegacySource(source.clone()),
                    NodeParams::Levels {
                        black,
                        white,
                        gamma,
                    } => MaterialNodeParams::Levels {
                        black: *black,
                        white: *white,
                        gamma: *gamma,
                        boundary: Boundary::Clamp,
                    },
                    NodeParams::Blur { sigma_source_px } => MaterialNodeParams::Blur {
                        sigma_source_px: *sigma_source_px,
                        boundary: Boundary::Clamp,
                    },
                    NodeParams::NormalFromHeight { strength } => {
                        MaterialNodeParams::NormalFromHeight {
                            strength: *strength,
                            filter: NormalFilter::Central,
                            scale_weights: vec![1.0],
                            boundary: Boundary::Clamp,
                            convention: NormalConvention::OpenGl,
                        }
                    }
                };
                MaterialNode {
                    id: node.id,
                    inputs: node
                        .input
                        .map(|parent| InputEdge {
                            port: InputPort::Height,
                            source: OutputRef {
                                node: parent,
                                port: OutputPort::Height,
                            },
                        })
                        .into_iter()
                        .collect(),
                    params,
                }
            })
            .collect();
        Self {
            schema_version: MATERIAL_GRAPH_SCHEMA_VERSION,
            graph: nodes,
            outputs,
            selected_output,
        }
    }
}

impl TryFrom<GraphDto> for MaterialGraphDto {
    type Error = CoreError;

    fn try_from(dto: GraphDto) -> Result<Self, Self::Error> {
        let migrated = Self::from(Graph::try_from(dto)?);
        migrated.validate()?;
        Ok(migrated)
    }
}

/// Builds a new Repeat material. The RGBA8 photo and legacy scalar factories are
/// deliberately separate. Imported normals default to OpenGL and integrate via
/// their own HeightFromNormal branch; edit the DTO to specify DirectX explicitly.
/// Uses raw procedural defaults; the application import factory adds its photo preset.
pub fn material_from_source(source: SourceDescriptor) -> Result<Graph, CoreError> {
    material_from_source_with_defaults(source, false)
}

fn edge(source: OutputRef) -> InputEdge {
    InputEdge {
        port: source.port.input_port().expect("factory semantic input"),
        source,
    }
}

struct MaterialBuilder {
    first: NodeId,
    nodes: Vec<MaterialNode>,
    outputs: MaterialOutputs,
}

impl MaterialBuilder {
    fn new(first: NodeId) -> Self {
        Self {
            first,
            nodes: Vec::new(),
            outputs: MaterialOutputs::new(),
        }
    }

    fn add(
        &mut self,
        params: MaterialNodeParams,
        inputs: Vec<InputEdge>,
        ports: &[OutputPort],
    ) -> OutputRef {
        let id = NodeId(self.first.0 + self.nodes.len() as u64);
        self.nodes.push(MaterialNode { id, inputs, params });
        for &port in ports {
            self.outputs
                .insert(port.map_kind(), OutputRef { node: id, port });
        }
        OutputRef {
            node: id,
            port: ports[0],
        }
    }
}

fn photo_height(
    builder: &mut MaterialBuilder,
    source: SourceDescriptor,
    photo_defaults: bool,
    seamless: bool,
) -> (OutputRef, OutputRef) {
    let color = builder.add(
        MaterialNodeParams::ColorSource(source),
        vec![],
        &[OutputPort::Albedo],
    );
    let albedo = builder.add(
        MaterialNodeParams::Seamless {
            method: SeamlessMethod::OffsetBlend { overlap: 0.25 },
            boundary: Boundary::Repeat,
        },
        vec![edge(color)],
        &[OutputPort::Albedo],
    );
    let albedo = if seamless {
        albedo
    } else {
        builder.outputs.insert(MapKind::Albedo, color);
        color
    };
    let height = builder.add(
        MaterialNodeParams::HeightFromAlbedo {
            // Suppress pixel grain, retaining the Gaussian shape bands.
            band_weights: if photo_defaults {
                vec![0.0, 0.5, 1.0]
            } else {
                vec![1.0]
            },
            coarse_weight: 1.0,
            remove_coarse: false,
            boundary: Boundary::Repeat,
        },
        vec![edge(albedo)],
        &[OutputPort::Height],
    );
    let height = if photo_defaults {
        builder.add(
            MaterialNodeParams::NormalizeHeight {},
            vec![edge(height)],
            &[OutputPort::Height],
        )
    } else {
        height
    };
    (albedo, height)
}

fn photo_surface(builder: &mut MaterialBuilder, albedo: OutputRef, photo_defaults: bool) {
    builder.add(
        MaterialNodeParams::Roughness {
            curve: if photo_defaults {
                vec![[0.0, 0.8], [0.25, 0.6], [1.0, 0.45]]
            } else {
                vec![[0.0, 0.0], [1.0, 1.0]]
            },
            base: if photo_defaults { 0.65 } else { 0.5 },
            invert: false,
        },
        vec![edge(albedo)],
        &[OutputPort::Roughness],
    );
    builder.add(
        MaterialNodeParams::Metallic {
            picked_color: [0.5; 3],
            radius: 0.25,
            threshold: 0.5,
            feather: 0.1,
            // With the defined absent-mask value of one, subtraction is
            // exactly zero for every photo. Metal must be explicitly enabled.
            mask_mode: if photo_defaults {
                MaskMode::Subtract
            } else {
                MaskMode::Replace
            },
        },
        vec![edge(albedo)],
        &[OutputPort::Metallic],
    );
}

/// The caller reserves six consecutive IDs for the generated photo branch.
pub(crate) fn layer_photo(
    first: NodeId,
    source: SourceDescriptor,
    seamless: bool,
) -> (Vec<MaterialNode>, Vec<InputEdge>) {
    let mut builder = MaterialBuilder::new(first);
    let (albedo, _) = photo_height(&mut builder, source, true, seamless);
    photo_surface(&mut builder, albedo, true);
    let inputs = crate::layers::CHANNELS
        .into_iter()
        .map(|port| InputEdge {
            port: InputPort::LayerChannel(port),
            source: builder.outputs[&port.map_kind()],
        })
        .collect();
    (builder.nodes, inputs)
}

pub(crate) fn normal_from_height(photo: bool) -> MaterialNodeParams {
    MaterialNodeParams::NormalFromHeight {
        // Derivatives are in UV units, so photo relief needs a small scale.
        strength: if photo { 0.015 } else { 1.0 },
        filter: NormalFilter::Sobel,
        scale_weights: if photo {
            vec![0.0, 0.0, 1.0]
        } else {
            vec![1.0]
        },
        boundary: Boundary::Repeat,
        convention: NormalConvention::OpenGl,
    }
}

pub(crate) fn horizon_ao() -> MaterialNodeParams {
    MaterialNodeParams::HorizonAo {
        directions: 8,
        steps: 8,
        radius_source_px: 32.0,
        bias: 0.01,
        boundary: Boundary::Repeat,
    }
}

pub(crate) fn curvature() -> MaterialNodeParams {
    MaterialNodeParams::Curvature {
        edge_scale: 1.0,
        cavity_scale: 1.0,
        boundary: Boundary::Repeat,
    }
}

pub(crate) fn material_from_solid(
    values: crate::SolidValues,
    extent: Extent,
) -> Result<Graph, CoreError> {
    mix_material(Some(values), extent)
}

pub(crate) fn mix_material(
    base: Option<crate::SolidValues>,
    extent: Extent,
) -> Result<Graph, CoreError> {
    let mut builder = MaterialBuilder::new(NodeId(1));
    let values = base.unwrap_or(crate::SolidValues {
        albedo: [0.24; 3],
        roughness: 0.7,
        metallic: 0.0,
        height: 0.5,
    });
    builder.add(
        MaterialNodeParams::SolidSource {
            values,
            extent,
            placeholder: base.is_none(),
        },
        vec![],
        &crate::layers::CHANNELS,
    );
    let height = builder.outputs[&MapKind::Height];
    let normal = builder.add(
        normal_from_height(true),
        vec![edge(height)],
        &[OutputPort::Normal],
    );
    builder.add(horizon_ao(), vec![edge(height)], &[OutputPort::Ao]);
    builder.add(
        curvature(),
        vec![edge(normal)],
        &[OutputPort::Curvature, OutputPort::Edge, OutputPort::Cavity],
    );
    Graph::try_from(MaterialGraphDto {
        schema_version: MATERIAL_GRAPH_SCHEMA_VERSION,
        graph: builder.nodes,
        selected_output: builder.outputs[&MapKind::Albedo],
        outputs: builder.outputs,
    })
}

fn material_from_source_with_defaults(
    source: SourceDescriptor,
    photo_defaults: bool,
) -> Result<Graph, CoreError> {
    source.extent.validate()?;
    let interpretation = source.interpretation;
    let mut builder = MaterialBuilder::new(NodeId(1));
    let (height, imported_normal, albedo) = match interpretation {
        InputInterpretation::SrgbPhoto => {
            let (albedo, height) = photo_height(&mut builder, source, photo_defaults, true);
            (height, None, Some(albedo))
        }
        InputInterpretation::LinearHeight => {
            let height = builder.add(
                MaterialNodeParams::HeightSource(source),
                vec![],
                &[OutputPort::Height],
            );
            let height = builder.add(
                MaterialNodeParams::Seamless {
                    method: SeamlessMethod::OffsetBlend { overlap: 0.25 },
                    boundary: Boundary::Repeat,
                },
                vec![edge(height)],
                &[OutputPort::Height],
            );
            (height, None, None)
        }
        InputInterpretation::LinearNormal => {
            let normal = builder.add(
                MaterialNodeParams::NormalSource {
                    source,
                    convention: NormalConvention::OpenGl,
                },
                vec![],
                &[OutputPort::Normal],
            );
            let height = builder.add(
                MaterialNodeParams::HeightFromNormal {
                    boundary: Boundary::Repeat,
                    v_cycles: 8,
                    pre_smooth: 3,
                    post_smooth: 3,
                    coarsest_iterations: 32,
                    relative_tolerance: 1e-3,
                    absolute_tolerance: 1e-6,
                },
                vec![edge(normal)],
                &[OutputPort::Height],
            );
            (height, Some(normal), None)
        }
    };
    // Factory materials read no detail channel (F-6): their final Normal and
    // AO are the derived (or imported) maps exactly. A typed normal import
    // keeps its normal as the final map; its height integrates that normal, so
    // the normal is not also a detail channel. An imported PBR set with its own
    // height (F-4a) can give its normal to the final `NormalFromHeight` on
    // `InputPort::DetailNormal` and its AO to `HorizonAo` on `DetailAo`.
    let normal = if let Some(normal) = imported_normal {
        normal
    } else {
        builder.add(
            normal_from_height(photo_defaults && albedo.is_some()),
            vec![edge(height)],
            &[OutputPort::Normal],
        )
    };
    builder.add(horizon_ao(), vec![edge(height)], &[OutputPort::Ao]);
    builder.add(
        curvature(),
        vec![edge(normal)],
        &[OutputPort::Curvature, OutputPort::Edge, OutputPort::Cavity],
    );
    if let Some(albedo) = albedo {
        photo_surface(&mut builder, albedo, photo_defaults);
    }
    Graph::try_from(MaterialGraphDto {
        schema_version: MATERIAL_GRAPH_SCHEMA_VERSION,
        graph: builder.nodes,
        outputs: builder.outputs,
        selected_output: normal,
    })
}

/// Application import factory with a photo preset and editable mask. Typed height
/// and normal imports retain their original ranges and procedural defaults.
pub fn demo_material_from_source(source: SourceDescriptor) -> Result<Graph, CoreError> {
    let extent = source.extent;
    let mut dto = MaterialGraphDto::from(material_from_source_with_defaults(source, true)?);
    // Levels clamps even at (0, 1, 1). New materials must retain signed/HDR
    // height, including mean-zero normal integration, until remapping is requested.
    // Photo-derived height already has its explicit NormalizeHeight stage.
    let id = NodeId(dto.graph.len() as u64 + 1);
    dto.graph.push(MaterialNode {
        id,
        params: MaterialNodeParams::PaintMask {
            boundary: Boundary::Repeat,
            extent,
            stroke_digest: [0; 32],
            strokes: vec![],
        },
        inputs: vec![],
    });
    dto.outputs.insert(
        MapKind::Mask,
        OutputRef {
            node: id,
            port: OutputPort::Mask,
        },
    );
    Graph::try_from(dto)
}

/// Rewire optional mask links and the seamless stage atomically, retaining node edits.
pub fn configure_material(
    graph: &Graph,
    seamless: bool,
    painted_mask: bool,
) -> Result<Graph, CoreError> {
    if !graph.is_material() {
        return Err(invalid("material configuration requires a material graph"));
    }
    let document = crate::MaterialDocument::from_graph(graph).expect("material graph");
    let document = crate::document::configure(&document, seamless, painted_mask)?;
    Graph::try_from(document.compile()?)
}

/// Discover the demo's optional seam stage and painted-mask connections.
pub fn material_options(graph: &Graph) -> (bool, bool) {
    let is_seam = |id| {
        graph
            .material_node(id)
            .is_some_and(|node| matches!(node.params, MaterialNodeParams::Seamless { .. }))
    };
    let seamless = graph
        .material_outputs()
        .is_some_and(|outputs| outputs.values().any(|output| is_seam(output.node)))
        || graph
            .material_nodes()
            .iter()
            .any(|node| node.inputs.iter().any(|edge| is_seam(edge.source.node)));
    let painted_mask = graph.material_nodes().iter().any(|node| {
        matches!(
            node.params,
            MaterialNodeParams::Roughness { .. } | MaterialNodeParams::Metallic { .. }
        ) && node.inputs.iter().any(|edge| edge.port == InputPort::Mask)
    });
    (seamless, painted_mask)
}
