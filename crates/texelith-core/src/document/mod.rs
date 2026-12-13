//! Explicit layer document compiled into the material graph.
//!
//! The user edits a simple stack; the engine keeps that stack as an explicit
//! [`LayerDoc`] instead of recovering it from graph shapes. A [`MaterialDocument`]
//! pairs the doc with its base material: the material graph with every layer
//! and layer-owned node removed, whose named outputs are the channels entering
//! the bottom layer. [`compile`] generates the one evaluation graph that preview,
//! caches, export and history replay consume (K1), with exactly the node kinds,
//! edges and parameter values the stack has always produced, so cache keys are
//! unchanged (K8). [`decompile`] is its inverse. It opens schema-1 projects and
//! validates untrusted graph DTOs: a material graph with layers is valid exactly
//! when it is the compilation of a valid document.
//!
//! # Node IDs
//!
//! Each layer, linked image, generator and mask output has a persistent node ID.
//! Mask items also have IDs local to their stack for commands and gestures.
//! Intermediate evaluation stages receive temporary IDs. The last stage always
//! takes the mask's persistent output ID, including when the compiler fuses it.
//!
//! # Coverage and clipping
//!
//! Coverage is the per-pixel weight a layer applied. Material layers use the
//! height blend weight and decals use their sampled alpha. Paint uses the
//! maximum accumulated alpha actually applied to any channel at the pixel.
//! Two half-alpha strokes on different channels therefore cover half a pixel.
//! A group uses the maximum coverage of its children. Opacity, mask and
//! clipping each multiply the weight once. A hidden layer has zero coverage.
//! Consecutive clipped siblings share the nearest unclipped sibling below.
//!
//! Each group adds one multi-output node, with one mix pass per requested
//! channel. For example, the 10-node photo base with 10 paint layers and three
//! nested, unmasked groups compiles to 23 nodes. Clip edges add no nodes.

mod compile;
mod decompile;
mod edit;
mod smart;
pub use smart::SmartMaterial;
mod surface;
pub use surface::{
    LiquidSurface, NoiseSurface, SolidValues, SurfaceBinding, SurfaceMaps, SurfaceProvenance,
    SurfaceSource,
};

pub use compile::compile;
pub(crate) use compile::node_limit;
pub(crate) use compile::{
    compile_for_evaluation, compile_with_model, mask_document_for_mesh, model_map_key,
    restrict_projected_strokes,
};
pub use decompile::decompile;
pub(crate) use edit::*;

use crate::{
    Boundary, CoreError, Extent, Graph, LayerBlend, MaskSource, MaterialGraphDto,
    MaterialNodeParams as P, NodeId, PaintStroke, SourceDescriptor,
};
use serde::{Deserialize, Serialize};

/// The ID of a layer, equal to the ID of its compiled layer node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LayerId(pub u64);

impl LayerId {
    pub const fn node(self) -> NodeId {
        NodeId(self.0)
    }
}

/// Controls whether compilation can reposition a photo to generate a repeat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterialIntent {
    #[default]
    Tileable,
    UvTexture,
}

impl MaterialIntent {
    fn is_tileable(&self) -> bool {
        *self == Self::Tileable
    }
}

/// The authored material intent and layer stack, bottom to top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDoc {
    #[serde(default, skip_serializing_if = "MaterialIntent::is_tileable")]
    pub intent: MaterialIntent,
    pub layers: Vec<Layer>,
}

impl LayerDoc {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.walk().find(|layer| layer.id == id)
    }

    /// Visit each group before its children and siblings in bottom-to-top order.
    pub fn walk(&self) -> impl Iterator<Item = &Layer> {
        let mut levels = vec![self.layers.iter()];
        std::iter::from_fn(move || {
            loop {
                match levels.last_mut()?.next() {
                    Some(layer) => {
                        if !layer.children().is_empty() {
                            levels.push(layer.children().iter());
                        }
                        return Some(layer);
                    }
                    None => {
                        levels.pop();
                    }
                }
            }
        })
    }

    /// Edit each layer in the order returned by [`Self::walk`].
    pub fn visit_mut(&mut self, mut visit: impl FnMut(&mut Layer)) {
        fn level(layers: &mut [Layer], visit: &mut impl FnMut(&mut Layer)) {
            for layer in layers {
                visit(layer);
                if let LayerKind::Group { children } = &mut layer.kind {
                    level(children, visit);
                }
            }
        }
        level(&mut self.layers, &mut visit);
    }

    pub(crate) fn validate_stack(&self) -> Result<(), CoreError> {
        fn level(layers: &[Layer], depth: usize) -> Result<(), CoreError> {
            for (index, layer) in layers.iter().enumerate() {
                if !matches!(layer.kind, LayerKind::Material { .. })
                    && !layer.placement.is_identity()
                {
                    return Err(CoreError::InvalidMaterial(
                        "placement requires a material layer",
                    ));
                }
                if !matches!(layer.kind, LayerKind::Material { .. })
                    && !layer.channels.is_identity()
                {
                    return Err(CoreError::InvalidMaterial(
                        "channel controls require a material layer",
                    ));
                }
                if index == 0 && layer.clip_to_below {
                    return Err(CoreError::InvalidMaterial(
                        "clipped layer requires a base in its stack",
                    ));
                }
                if let LayerKind::Group { children } = &layer.kind {
                    if depth >= 3 {
                        return Err(CoreError::InvalidMaterial(
                            "groups may nest three levels deep",
                        ));
                    }
                    level(children, depth + 1)?;
                }
            }
            Ok(())
        }
        level(&self.layers, 0)
    }

    pub fn position(&self, id: LayerId) -> Option<usize> {
        self.walk().position(|layer| layer.id == id)
    }

    /// Only earlier layers outside the consumer's ancestry have a finished output.
    pub fn mask_targets(&self, consumer: LayerId) -> impl Iterator<Item = &Layer> {
        let exists = self.layer(consumer).is_some();
        self.walk()
            .take_while(move |layer| exists && layer.id != consumer)
            .filter(move |layer| !layer.contains_layer(consumer))
    }

    pub fn valid_mask_target(&self, consumer: LayerId, target: LayerId) -> bool {
        self.mask_targets(consumer).any(|layer| layer.id == target)
    }

    /// First surviving layer whose mask would lose a target during flatten.
    pub fn flatten_dependant(&self, group: LayerId) -> Option<&Layer> {
        let group = self.layer(group)?;
        self.walk()
            .filter(|l| !group.contains_layer(l.id))
            .find(|l| {
                l.mask
                    .iter()
                    .flat_map(|s| &s.items)
                    .filter_map(|i| i.kind.layer_target())
                    .any(|target| target != group.id && group.contains_layer(target))
            })
    }

    pub(crate) fn at(&self, index: usize) -> &Layer {
        self.walk().nth(index).expect("known layer position")
    }

    pub(crate) fn level_mut(
        &mut self,
        parent: Option<NodeId>,
    ) -> Result<&mut Vec<Layer>, CoreError> {
        match parent {
            None => Ok(&mut self.layers),
            Some(id) => match &mut self
                .layer_mut(LayerId(id.0))
                .ok_or(CoreError::MissingNode(id))?
                .kind
            {
                LayerKind::Group { children } => Ok(children),
                _ => Err(CoreError::InvalidMaterial("target parent must be a group")),
            },
        }
    }

    pub(crate) fn location(&self, id: NodeId) -> Result<(Option<NodeId>, usize), CoreError> {
        fn find(
            layers: &[Layer],
            parent: Option<NodeId>,
            id: NodeId,
        ) -> Option<(Option<NodeId>, usize)> {
            for (i, layer) in layers.iter().enumerate() {
                if layer.id.node() == id {
                    return Some((parent, i));
                }
                if let Some(found) = find(layer.children(), Some(layer.id.node()), id) {
                    return Some(found);
                }
            }
            None
        }
        find(&self.layers, None, id).ok_or(CoreError::MissingNode(id))
    }

    pub(crate) fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        fn find(layers: &mut [Layer], id: LayerId) -> Option<&mut Layer> {
            for layer in layers {
                if layer.id == id {
                    return Some(layer);
                }
                if let LayerKind::Group { children } = &mut layer.kind
                    && let Some(found) = find(children, id)
                {
                    return Some(found);
                }
            }
            None
        }
        find(&mut self.layers, id)
    }

    pub(crate) fn at_mut(&mut self, index: usize) -> &mut Layer {
        let id = self.at(index).id;
        self.layer_mut(id).expect("known layer position")
    }

    /// Layer IDs in document order. Each group precedes its bottom-to-top children.
    pub fn ids(&self) -> Vec<NodeId> {
        self.walk().map(|layer| layer.id.node()).collect()
    }

    /// All linked decal, surface and mask images. The base material's sources are
    /// nodes of the base graph.
    pub fn sources_mut(&mut self) -> impl Iterator<Item = &mut SourceDescriptor> {
        fn collect<'a>(layers: &'a mut [Layer], sources: &mut Vec<&'a mut SourceDescriptor>) {
            for layer in layers {
                sources.extend(
                    layer
                        .mask
                        .iter_mut()
                        .flat_map(MaskStack::images_mut)
                        .map(|image| &mut image.source),
                );
                match &mut layer.kind {
                    LayerKind::Group { children } => collect(children, sources),
                    kind => sources
                        .extend(Layer::surface_images_mut(kind).map(|image| &mut image.source)),
                }
            }
        }
        let mut sources = Vec::new();
        collect(&mut self.layers, &mut sources);
        sources.into_iter()
    }

    pub(crate) fn node_count(&self) -> usize {
        self.walk().map(Layer::node_count).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: LayerId,
    #[serde(default, skip_serializing_if = "Placement::is_identity")]
    pub placement: Placement,
    #[serde(default, skip_serializing_if = "LayerChannels::is_identity")]
    pub channels: LayerChannels,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<TagColour>,
    /// One-based display ordinal, counted per layer kind.
    pub ordinal: u32,
    /// Absent names use the localized label for the layer kind and ordinal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub visible: bool,
    pub opacity: f32,
    /// Multiply this layer's weight by the coverage of its clipping base.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip_to_below: bool,
    /// Colour blend mode. Paint and decal layers apply it to every painted
    /// channel; material and group layers apply it to albedo, and material
    /// layers keep the other channels' modes in `channels` (B-2).
    #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
    pub blend: LayerBlend,
    pub extent: Extent,
    pub kind: LayerKind,
    /// Material, decal and group layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<MaskStack>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagColour {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AlbedoAdjustment {
    pub tint: [f32; 3],
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub hue: f32,
}

impl Default for AlbedoAdjustment {
    fn default() -> Self {
        Self {
            tint: [1.; 3],
            brightness: 0.,
            contrast: 1.,
            saturation: 1.,
            hue: 0.,
        }
    }
}

/// Enable flags follow the order in [Self::CHANNELS].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayerChannels {
    pub enabled: [bool; 6],
    #[serde(skip_serializing_if = "crate::material::is_true")]
    pub opacity_enabled: bool,
    pub albedo: AlbedoAdjustment,
    pub roughness: [f32; 2],
    pub invert_roughness: bool,
    pub metallic: [f32; 2],
    pub height_contrast: f32,
    pub normal_strength: f32,
    pub ao_strength: f32,
    /// Per-channel blend modes (B-2). The colour mode is the layer's `blend`.
    #[serde(skip_serializing_if = "crate::HeightBlendMode::is_normal")]
    pub height_mode: crate::HeightBlendMode,
    /// Shared by roughness and metallic.
    #[serde(skip_serializing_if = "crate::SurfaceBlendMode::is_normal")]
    pub surface_mode: crate::SurfaceBlendMode,
    #[serde(skip_serializing_if = "crate::NormalBlendMode::is_normal")]
    pub normal_mode: crate::NormalBlendMode,
}

impl Default for LayerChannels {
    fn default() -> Self {
        Self {
            enabled: [true; 6],
            opacity_enabled: true,
            albedo: Default::default(),
            roughness: [0., 1.],
            invert_roughness: false,
            metallic: [0., 1.],
            height_contrast: 1.,
            normal_strength: 1.,
            ao_strength: 1.,
            height_mode: Default::default(),
            surface_mode: Default::default(),
            normal_mode: Default::default(),
        }
    }
}

impl LayerChannels {
    pub const CHANNELS: [crate::OutputPort; 6] = crate::layers::STACK_CHANNELS;

    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The blend operation tag for one stack channel, given the layer's colour
    /// mode. Zero is Normal; AO and diagnostics always mix normally.
    pub fn blend_tag(&self, colour: crate::LayerBlend, port: crate::OutputPort) -> u8 {
        match port {
            crate::OutputPort::Albedo => colour.tag(),
            crate::OutputPort::Height => self.height_mode.tag(),
            crate::OutputPort::Roughness | crate::OutputPort::Metallic => self.surface_mode.tag(),
            crate::OutputPort::Normal => self.normal_mode.tag(),
            _ => 0,
        }
    }

    pub fn contributes(&self, port: crate::OutputPort) -> bool {
        Self::CHANNELS
            .iter()
            .position(|p| *p == port)
            .is_none_or(|i| self.enabled[i])
            && !(port == crate::OutputPort::Normal && self.normal_strength == 0.)
            && !(port == crate::OutputPort::Ao && self.ao_strength == 0.)
    }

    pub(crate) fn validate(&self) -> Result<(), CoreError> {
        let a = self.albedo;
        let unit = 0.0..=1.0;
        let double = 0.0..=2.0;
        if a.tint.iter().all(|v| unit.contains(v))
            && (-1.0..=1.0).contains(&a.brightness)
            && double.contains(&a.contrast)
            && double.contains(&a.saturation)
            && (-180.0..=180.0).contains(&a.hue)
            && [self.roughness, self.metallic]
                .iter()
                .all(|[lo, hi]| unit.contains(lo) && unit.contains(hi) && lo <= hi)
            && double.contains(&self.height_contrast)
            && double.contains(&self.normal_strength)
            && unit.contains(&self.ao_strength)
        {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial(
                "invalid material channel adjustment",
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlacementMode {
    #[default]
    Tiling,
    Freeform,
}

/// Source UV = rotate(canvas UV * scale) + offset, with rotation in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub mode: PlacementMode,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    pub rotation: f32,
    #[serde(default, skip_serializing_if = "Projection::is_uv")]
    pub projection: Projection,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            mode: PlacementMode::Tiling,
            scale: [1.0; 2],
            offset: [0.0; 2],
            rotation: 0.0,
            projection: Projection::Uv,
        }
    }
}

impl Placement {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    pub fn resamples(self, surface: SurfaceBinding) -> bool {
        !Self {
            projection: Projection::Uv,
            ..self
        }
        .is_identity()
            && !matches!(surface, SurfaceBinding::Solid(_))
    }

    pub fn warns_about_seams(self) -> bool {
        self.mode == PlacementMode::Tiling
            && (self.scale.iter().any(|v| v.fract() != 0.0) || self.rotation % 90.0 != 0.0)
    }

    pub(crate) fn validate(self) -> Result<(), CoreError> {
        self.projection.validate()?;
        if self.scale.into_iter().all(|s| (0.1..=32.0).contains(&s))
            && self.offset.into_iter().all(f32::is_finite)
            && (-180.0..=180.0).contains(&self.rotation)
        {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial("invalid UV placement"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum LayerKind {
    /// Ordered children operate on the channels entering the group.
    Group { children: Vec<Layer> },
    /// Vector strokes replayed over the channels below (K3).
    Paint {
        boundary: Boundary,
        stroke_digest: [u8; 32],
        strokes: Vec<PaintStroke>,
    },
    Decal {
        image: ImageSource,
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        wrap: bool,
        roughness: Option<f32>,
        metallic: Option<f32>,
        height: Option<f32>,
    },
    /// A height-blended surface with layer-owned inputs.
    #[serde(deserialize_with = "surface::material_fields")]
    Material {
        source: SurfaceSource,
        height_blend: HeightBlend,
    },
}

/// A layer-owned linked image and the ID of its compiled source node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageSource {
    pub node: NodeId,
    pub source: SourceDescriptor,
}

/// A layer-owned node: its ID and exactly the parameters it compiles with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateNode {
    pub id: NodeId,
    pub params: crate::MaterialNodeParams,
}

/// The material layer's photo pipeline: seamless stage, height bands and their
/// normalization, roughness and metallic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoGenerator {
    /// The material's seamless switch. When set the photo reaches the generator
    /// through `stage`; otherwise directly, and the bypassed stage stays owned
    /// and editable.
    pub seamless: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    // UV evaluation snapshots have no seam stage. The authored document keeps it.
    pub stage: Option<PrivateNode>,
    pub bands: PrivateNode,
    pub normalize: PrivateNode,
    pub roughness: PrivateNode,
    pub metallic: PrivateNode,
}

impl PhotoGenerator {
    fn nodes(&self) -> impl Iterator<Item = &PrivateNode> {
        self.stage.iter().chain([
            &self.bands,
            &self.normalize,
            &self.roughness,
            &self.metallic,
        ])
    }

    fn nodes_mut(&mut self) -> impl Iterator<Item = &mut PrivateNode> {
        self.stage.iter_mut().chain([
            &mut self.bands,
            &mut self.normalize,
            &mut self.roughness,
            &mut self.metallic,
        ])
    }
}

/// How a material layer covers the stack below by height (K22, F-1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeightBlend {
    pub enabled: bool,
    pub offset: f32,
    pub softness: f32,
    pub cover_from_above: bool,
    pub scale: f32,
    /// How much the layer's height conforms to the stack below, `0..=1`.
    #[serde(default, skip_serializing_if = "crate::material::is_zero")]
    pub wrap: f32,
    /// How much of the stack's fine height relief stays visible, `0..=1`.
    #[serde(default, skip_serializing_if = "crate::material::is_zero")]
    pub preserve_details: f32,
    #[serde(default, skip_serializing_if = "crate::material::is_zero")]
    pub blur_underlying: f32,
    #[serde(
        default = "crate::material::default_frequency_radius",
        skip_serializing_if = "crate::material::is_default_frequency_radius"
    )]
    pub frequency_radius: f32,
    #[serde(
        default = "crate::material::default_one",
        skip_serializing_if = "crate::material::is_one"
    )]
    pub frequency_low: f32,
    #[serde(
        default = "crate::material::default_one",
        skip_serializing_if = "crate::material::is_one"
    )]
    pub frequency_high: f32,
}

/// Ordered top to bottom. The accumulator starts at zero, including when the
/// first enabled component uses Multiply, Min, or Subtract.
/// Modifiers before that component have no field to transform.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaskStack {
    pub items: Vec<MaskItem>,
    /// Stable output address and the settings retained by the legacy inspector
    /// when switching sources (including detail on a Height or Noise mask).
    pub output: PrivateNode,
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

impl<'de> Deserialize<'de> for MaskStack {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stack {
            items: Vec<MaskItem>,
            output: PrivateNode,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        enum OldItem {
            Smart {
                mask: PrivateNode,
                derived: Vec<PrivateNode>,
            },
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct OldStack {
            items: [OldItem; 1],
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Stack(Stack),
            Old(OldStack),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Stack(Stack { items, output }) => Ok(Self { items, output }),
            Wire::Old(OldStack {
                items: [OldItem::Smart { mask, derived }],
            }) => Self::from_smart(mask, derived).map_err(serde::de::Error::custom),
        }
    }
}

impl MaskStack {
    pub fn images(&self) -> impl Iterator<Item = &ImageSource> {
        self.items.iter().filter_map(|item| match &item.kind {
            MaskItemKind::Component {
                source: MaskComponent::TextureMap { image, .. },
                ..
            } => Some(image),
            _ => None,
        })
    }

    pub(crate) fn images_mut(&mut self) -> impl Iterator<Item = &mut ImageSource> {
        self.items
            .iter_mut()
            .filter_map(|item| match &mut item.kind {
                MaskItemKind::Component {
                    source: MaskComponent::TextureMap { image, .. },
                    ..
                } => Some(image),
                _ => None,
            })
    }
    pub(crate) fn evaluated(&self) -> impl Iterator<Item = &MaskItem> {
        self.items
            .iter()
            .filter(|item| item.active())
            .skip_while(|item| matches!(item.kind, MaskItemKind::Modifier(_)))
    }
    pub(crate) fn canonical_smart(&self) -> bool {
        self.items.first().is_some_and(|i| {
            Self::from_smart(self.output.clone(), i.derived.clone()).as_ref() == Ok(self)
        })
    }
    pub fn validate(&self) -> Result<(), CoreError> {
        use crate::MaskKernel;
        if !matches!(self.output.params, P::SmartMask { document: None, .. }) {
            return Err(CoreError::InvalidMaterial("invalid mask stack"));
        }
        self.output.params.validate()?;
        let mut ids = std::collections::BTreeSet::new();
        for item in &self.items {
            if !ids.insert(item.id) {
                return Err(CoreError::InvalidMaterial("duplicate mask item ID"));
            }
            let branch_valid = match item.kind {
                MaskItemKind::Component {
                    ref source,
                    op,
                    opacity,
                } => {
                    MaskKernel::Generate(source.clone()).validate()?;
                    MaskKernel::Combine { op, opacity }.validate()?;
                    match (source, item.derived.as_slice()) {
                        (MaskComponent::Curvature { .. }, [curve, normal]) => {
                            matches!(curve.params, P::Curvature { .. })
                                && matches!(normal.params, P::NormalFromHeight { .. })
                        }
                        (MaskComponent::AmbientOcclusion { .. }, [ao]) => {
                            matches!(ao.params, P::HorizonAo { .. })
                        }
                        (MaskComponent::NormalDirection { .. }, [normal]) => {
                            matches!(normal.params, P::NormalFromHeight { .. })
                        }
                        (MaskComponent::Paint { .. }, [paint]) => matches!(
                            paint.params,
                            P::PaintMask {
                                boundary: Boundary::Repeat,
                                ..
                            }
                        ),
                        (
                            MaskComponent::Curvature { .. }
                            | MaskComponent::AmbientOcclusion { .. }
                            | MaskComponent::NormalDirection { .. }
                            | MaskComponent::Paint { .. },
                            _,
                        ) => false,
                        (_, derived) => derived.is_empty(),
                    }
                }
                MaskItemKind::Modifier(ref modifier) => {
                    MaskKernel::Modify(modifier.clone()).validate()?;
                    item.derived.is_empty()
                }
            };
            if !branch_valid {
                return Err(CoreError::InvalidMaterial(
                    "invalid private smart mask branch",
                ));
            }
            for node in &item.derived {
                node.params.validate()?;
            }
        }
        Ok(())
    }

    /// Fused base noise and breakup share a single scale and seed. A missing
    /// Levels stays in the attached document so the kernel can bypass smoothstep.
    pub(crate) fn fused(&self) -> Option<(PrivateNode, &[PrivateNode])> {
        let mut active = self.evaluated().peekable();
        let first = active.next()?;
        let MaskItemKind::Component {
            source,
            op: MaskOp::Normal,
            opacity: 1.0,
        } = first.kind.clone()
        else {
            return None;
        };
        let mut mask = self.output.clone();
        let P::SmartMask {
            source: base,
            detail,
            invert,
            low,
            high,
            breakup,
            noise_scale,
            seed,
            document,
        } = &mut mask.params
        else {
            return None;
        };
        *base = match source {
            MaskComponent::Curvature {
                mode,
                detail: value,
            } => {
                *detail = value;
                if mode == CurvatureMode::Edges {
                    MaskSource::Edges
                } else {
                    MaskSource::Cavities
                }
            }
            MaskComponent::AmbientOcclusion { detail: value } => {
                *detail = value;
                MaskSource::AmbientOcclusion
            }
            MaskComponent::Height => MaskSource::Height,
            MaskComponent::Noise {
                kind: NoiseKind::Value,
                scale,
                octaves: 3,
                seed: value,
            } => {
                (*noise_scale, *seed) = (scale, value);
                MaskSource::Noise
            }
            _ => return None,
        };
        if let Some(item) = active
            .next_if(|i| matches!(i.kind, MaskItemKind::Modifier(MaskModifier::Levels { .. })))
            && let MaskItemKind::Modifier(MaskModifier::Levels { low: l, high: h }) = item.kind
        {
            (*low, *high) = (l, h);
        }
        *invert = active
            .next_if(|i| matches!(i.kind, MaskItemKind::Modifier(MaskModifier::Invert)))
            .is_some();
        *breakup = 0.0;
        if let Some(item) = active.next() {
            let MaskItemKind::Component {
                source:
                    MaskComponent::Noise {
                        kind: NoiseKind::Value,
                        scale,
                        octaves: 3,
                        seed: value,
                    },
                op: MaskOp::Subtract,
                opacity,
            } = item.kind
            else {
                return None;
            };
            if *base == MaskSource::Noise && (scale, value) != (*noise_scale, *seed) {
                return None;
            }
            (*noise_scale, *seed, *breakup) = (scale, value, opacity);
        } else if *base != MaskSource::Noise
            && let Some((scale, value)) = self
                .items
                .iter()
                .rev()
                .take_while(|i| !i.active())
                .find_map(|i| match i.kind {
                    MaskItemKind::Component {
                        source:
                            MaskComponent::Noise {
                                kind: NoiseKind::Value,
                                scale,
                                octaves: 3,
                                seed,
                            },
                        op: MaskOp::Subtract,
                        ..
                    } if i.enabled => Some((scale, seed)),
                    _ => None,
                })
        {
            (*noise_scale, *seed) = (scale, value);
        }
        if active.next().is_some() {
            return None;
        }
        *document = None;
        if Self::from_smart(mask.clone(), first.derived.clone())
            .ok()
            .as_ref()
            != Some(self)
            && let P::SmartMask { document, .. } = &mut mask.params
        {
            *document = Some(Box::new(self.clone()));
        }
        Some((mask, &first.derived))
    }
    pub(crate) fn from_smart(
        output: PrivateNode,
        derived: Vec<PrivateNode>,
    ) -> Result<Self, CoreError> {
        let P::SmartMask {
            source,
            detail,
            invert,
            low,
            high,
            breakup,
            noise_scale,
            seed,
            document: None,
        } = output.params
        else {
            return Err(CoreError::InvalidMaterial(
                "invalid private smart mask branch",
            ));
        };
        let noise = MaskComponent::Noise {
            kind: NoiseKind::Value,
            scale: noise_scale,
            octaves: 3,
            seed,
        };
        let component = match source {
            MaskSource::Edges | MaskSource::Cavities => MaskComponent::Curvature {
                mode: if source == MaskSource::Edges {
                    CurvatureMode::Edges
                } else {
                    CurvatureMode::Cavities
                },
                detail,
            },
            MaskSource::AmbientOcclusion => MaskComponent::AmbientOcclusion { detail },
            MaskSource::Height => MaskComponent::Height,
            MaskSource::Noise => noise.clone(),
        };
        let mut first = MaskItem::new(
            1,
            MaskItemKind::Component {
                source: component,
                op: MaskOp::Normal,
                opacity: 1.0,
            },
        );
        first.derived = derived;
        let mut items = vec![
            first,
            MaskItem::new(
                2,
                MaskItemKind::Modifier(MaskModifier::Levels { low, high }),
            ),
        ];
        if invert {
            items.push(MaskItem::new(
                3,
                MaskItemKind::Modifier(MaskModifier::Invert),
            ));
        }
        if breakup > 0.0 || seed != 1 || noise_scale != 8 {
            items.push(MaskItem::new(
                4,
                MaskItemKind::Component {
                    source: noise,
                    op: MaskOp::Subtract,
                    opacity: breakup,
                },
            ));
        }
        Ok(Self { items, output })
    }

    /// The stroke node of a Paint component and whether it starts white. The
    /// node is compiled only while the item is evaluated.
    pub fn paint_node(&self, item: u64) -> Option<(&PrivateNode, bool)> {
        let item = self.items.iter().find(|i| i.id == item)?;
        match (&item.kind, item.derived.as_slice()) {
            (
                MaskItemKind::Component {
                    source: MaskComponent::Paint { white },
                    ..
                },
                [paint],
            ) => Some((paint, *white)),
            _ => None,
        }
    }

    pub(crate) fn smart(&self) -> Option<(&PrivateNode, &[PrivateNode])> {
        let first = self.items.first()?;
        Some((&self.output, &first.derived))
    }

    fn nodes(&self) -> impl Iterator<Item = &PrivateNode> {
        std::iter::once(&self.output).chain(self.items.iter().flat_map(|i| &i.derived))
    }

    fn nodes_mut(&mut self) -> impl Iterator<Item = &mut PrivateNode> {
        std::iter::once(&mut self.output).chain(self.items.iter_mut().flat_map(|i| &mut i.derived))
    }

    /// Layer references cannot travel between documents.
    pub fn detach_layer_targets(&mut self) {
        self.unbind_targets(LayerId(0));
    }

    fn unbind_targets(&mut self, unbound: LayerId) {
        for item in &mut self.items {
            if let MaskItemKind::Component {
                source: MaskComponent::Layer { layer, .. },
                ..
            } = &mut item.kind
            {
                item.enabled = false;
                *layer = unbound;
            }
        }
    }

    pub(crate) fn prepare_preset(
        &mut self,
        doc: &MaterialDocument,
        extent: Extent,
    ) -> Result<(), CoreError> {
        self.validate()?;
        let mut last = doc.max_id();
        let mut allocate = || {
            last = last
                .checked_add(1)
                .ok_or(CoreError::InvalidMaterial("mask node IDs exhausted"))?;
            Ok::<_, CoreError>(NodeId(last))
        };
        for image in self.images_mut() {
            image.node = allocate()?;
        }
        if self.items.iter().any(|i| i.kind.layer_target().is_some()) {
            self.unbind_targets(LayerId(allocate()?.0));
        }
        for node in self.nodes_mut() {
            node.id = allocate()?;
            if let P::PaintMask {
                extent: paint_extent,
                ..
            } = &mut node.params
            {
                *paint_extent = extent;
            }
        }
        self.sync_detail();
        Ok(())
    }

    /// Re-derive the private settings that follow the mask's Detail control.
    pub(crate) fn sync_detail(&mut self) {
        for item in &mut self.items {
            if let MaskItemKind::Component {
                source:
                    MaskComponent::Curvature { detail, .. } | MaskComponent::AmbientOcclusion { detail },
                ..
            } = item.kind
            {
                for node in &mut item.derived {
                    derive_detail(detail, &mut node.params);
                }
            }
        }
    }
}

impl Layer {
    pub fn contains_layer(&self, id: LayerId) -> bool {
        self.id == id || self.children().iter().any(|l| l.contains_layer(id))
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind, LayerKind::Group { .. })
    }

    pub(crate) fn children(&self) -> &[Layer] {
        match &self.kind {
            LayerKind::Group { children } => children,
            _ => &[],
        }
    }

    /// The compiled layer node's parameters.
    pub fn node_params(&self) -> crate::MaterialNodeParams {
        let (ordinal, opacity, visible, blend, extent) = (
            self.ordinal,
            self.opacity,
            self.visible,
            self.blend,
            self.extent,
        );
        match &self.kind {
            LayerKind::Group { children } => P::GroupLayer {
                ordinal,
                visible,
                opacity,
                blend,
                extent,
                children: children.iter().map(|l| l.id.node()).collect(),
            },
            LayerKind::Paint {
                boundary,
                stroke_digest,
                strokes,
            } => P::PaintLayer {
                ordinal,
                opacity,
                visible,
                blend,
                boundary: *boundary,
                extent,
                stroke_digest: *stroke_digest,
                strokes: strokes.clone(),
            },
            LayerKind::Decal {
                center,
                size,
                rotation,
                wrap,
                roughness,
                metallic,
                height,
                ..
            } => P::DecalLayer {
                ordinal,
                opacity,
                visible,
                blend,
                extent,
                center: *center,
                size: *size,
                rotation: *rotation,
                wrap: *wrap,
                roughness: *roughness,
                metallic: *metallic,
                height: *height,
            },
            LayerKind::Material {
                source,
                height_blend,
            } => P::MaterialLayer {
                blend,
                full_coverage: false,
                surface: source.binding(),
                placement: self.placement,
                box_maps: None,
                channels: self.channels,
                ordinal,
                opacity,
                visible,
                extent,
                height_blend: height_blend.enabled,
                offset: height_blend.offset,
                softness: height_blend.softness,
                cover_from_above: height_blend.cover_from_above,
                height_scale: height_blend.scale,
                wrap: height_blend.wrap,
                preserve_details: height_blend.preserve_details,
                blur_underlying: height_blend.blur_underlying,
                frequency_radius: height_blend.frequency_radius,
                frequency_low: height_blend.frequency_low,
                frequency_high: height_blend.frequency_high,
            },
        }
    }

    /// Store a layer node's parameters; the variant must match the layer kind.
    pub(crate) fn set_node_params(
        &mut self,
        params: crate::MaterialNodeParams,
    ) -> Result<(), CoreError> {
        match (&mut self.kind, params) {
            (
                LayerKind::Group { .. },
                P::GroupLayer {
                    ordinal,
                    opacity,
                    visible,
                    blend,
                    extent,
                    ..
                },
            ) => {
                self.set_common(ordinal, opacity, visible, blend, extent);
            }
            (
                LayerKind::Paint {
                    boundary,
                    stroke_digest,
                    strokes,
                },
                P::PaintLayer {
                    ordinal,
                    opacity,
                    visible,
                    blend,
                    boundary: b,
                    extent,
                    stroke_digest: d,
                    strokes: s,
                },
            ) => {
                (*boundary, *stroke_digest, *strokes) = (b, d, s);
                self.set_common(ordinal, opacity, visible, blend, extent);
            }
            (
                LayerKind::Decal {
                    center,
                    size,
                    rotation,
                    wrap,
                    roughness,
                    metallic,
                    height,
                    ..
                },
                P::DecalLayer {
                    ordinal,
                    opacity,
                    visible,
                    blend,
                    extent,
                    center: c,
                    size: s,
                    rotation: r,
                    wrap: w,
                    roughness: ro,
                    metallic: m,
                    height: h,
                },
            ) => {
                (*center, *size, *rotation, *wrap) = (c, s, r, w);
                (*roughness, *metallic, *height) = (ro, m, h);
                self.set_common(ordinal, opacity, visible, blend, extent);
            }
            (
                LayerKind::Material {
                    source,
                    height_blend,
                },
                P::MaterialLayer {
                    blend,
                    ordinal,
                    opacity,
                    visible,
                    extent,
                    height_blend: enabled,
                    offset,
                    softness,
                    cover_from_above,
                    height_scale,
                    wrap,
                    preserve_details,
                    blur_underlying,
                    frequency_radius,
                    frequency_low,
                    frequency_high,
                    surface,
                    placement,
                    channels,
                    ..
                },
            ) => {
                self.placement = placement;
                self.channels = channels;
                match (source, surface) {
                    (SurfaceSource::Imported(maps), SurfaceBinding::Imported { region, .. }) => {
                        maps.region = region
                    }
                    (SurfaceSource::Solid(v), SurfaceBinding::Solid(next)) => *v = next,
                    (SurfaceSource::Noise(v), SurfaceBinding::Noise(next)) => *v = next,
                    (SurfaceSource::Liquid(v), SurfaceBinding::Liquid(next)) => *v = next,
                    _ => {}
                }
                *height_blend = HeightBlend {
                    enabled,
                    offset,
                    softness,
                    cover_from_above,
                    scale: height_scale,
                    wrap,
                    preserve_details,
                    blur_underlying,
                    frequency_radius,
                    frequency_low,
                    frequency_high,
                };
                self.set_common(ordinal, opacity, visible, blend, extent);
            }
            _ => {
                return Err(CoreError::InvalidMaterial(
                    "layer node does not match its kind",
                ));
            }
        }
        Ok(())
    }

    fn set_common(
        &mut self,
        ordinal: u32,
        opacity: f32,
        visible: bool,
        blend: LayerBlend,
        extent: Extent,
    ) {
        self.ordinal = ordinal;
        self.opacity = opacity;
        self.visible = visible;
        self.blend = blend;
        self.extent = extent;
    }

    pub fn supports_mask(&self) -> bool {
        !matches!(self.kind, LayerKind::Paint { .. })
    }

    /// The layer-owned image of a decal or material layer.
    pub(crate) fn image(&self) -> Option<&ImageSource> {
        match &self.kind {
            LayerKind::Decal { image, .. }
            | LayerKind::Material {
                source: SurfaceSource::Generated { photo: image, .. },
                ..
            } => Some(image),
            _ => None,
        }
    }

    pub(crate) fn image_mut(&mut self) -> Option<&mut ImageSource> {
        match &mut self.kind {
            LayerKind::Decal { image, .. }
            | LayerKind::Material {
                source: SurfaceSource::Generated { photo: image, .. },
                ..
            } => Some(image),
            _ => None,
        }
    }

    /// Generator and mask nodes, whose parameters compile verbatim.
    fn private_nodes(&self) -> impl Iterator<Item = &PrivateNode> {
        let generator = match &self.kind {
            LayerKind::Material {
                source: SurfaceSource::Generated { generator, .. },
                ..
            } => Some(generator.nodes()),
            _ => None,
        };
        generator
            .into_iter()
            .flatten()
            .chain(self.mask.iter().flat_map(MaskStack::nodes))
    }

    pub(crate) fn private_node_mut(&mut self, id: NodeId) -> Option<&mut PrivateNode> {
        let generator = match &mut self.kind {
            LayerKind::Material {
                source: SurfaceSource::Generated { generator, .. },
                ..
            } => Some(generator.nodes_mut()),
            _ => None,
        };
        generator
            .into_iter()
            .flatten()
            .chain(self.mask.iter_mut().flat_map(MaskStack::nodes_mut))
            .find(|node| node.id == id)
    }

    /// Every compiled node ID this layer owns besides its own.
    pub(crate) fn owned_ids(&self) -> Vec<NodeId> {
        self.images()
            .map(|image| image.node)
            .chain(self.private_nodes().map(|node| node.id))
            .collect()
    }

    /// The nodes an export may not reference: a material layer's whole private
    /// pipeline and the mask branch of any layer.
    pub(crate) fn export_private_ids(&self) -> Vec<NodeId> {
        if matches!(self.kind, LayerKind::Material { .. }) {
            self.owned_ids()
        } else {
            self.mask
                .iter()
                .flat_map(MaskStack::nodes)
                .map(|node| node.id)
                .chain(
                    self.mask
                        .iter()
                        .flat_map(MaskStack::images)
                        .map(|image| image.node),
                )
                .collect()
        }
    }

    pub(crate) fn node_count(&self) -> usize {
        1 + self.owned_ids().len()
    }

    pub(crate) fn max_id(&self) -> u64 {
        self.owned_ids()
            .into_iter()
            .map(|id| id.0)
            .chain([self.id.0])
            .chain(
                self.mask
                    .iter()
                    .flat_map(|stack| &stack.items)
                    .filter_map(|i| i.kind.layer_target().map(|id| id.0)),
            )
            .max()
            .expect("layer node")
    }

    /// Decal rotations are stored reduced; masks keep Detail-derived settings.
    pub(crate) fn normalize(&mut self) {
        if let LayerKind::Group { children } = &mut self.kind {
            children.iter_mut().for_each(Layer::normalize);
        }
        if let LayerKind::Decal { rotation, .. } = &mut self.kind {
            *rotation = crate::material::normalized_rotation(*rotation);
        }
        if let Some(mask) = &mut self.mask {
            mask.sync_detail();
        }
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        let strokes = match &self.kind {
            LayerKind::Paint { strokes, .. } => {
                std::mem::size_of_val(strokes.as_slice())
                    + strokes
                        .iter()
                        .map(|s| s.stroke.owned_bytes())
                        .sum::<usize>()
            }
            _ => 0,
        };
        let images = match &self.kind {
            LayerKind::Material {
                source: SurfaceSource::Imported(maps),
                ..
            } => std::mem::size_of_val(maps.as_ref()),
            _ => 0,
        };
        size_of::<Self>()
            + self.name.as_ref().map_or(0, String::capacity)
            + self
                .children()
                .iter()
                .map(Layer::owned_bytes)
                .sum::<usize>()
            + images
            + strokes
            + self
                .mask
                .as_ref()
                .map_or(0, |s| std::mem::size_of_val(s.items.as_slice()))
            + self.private_nodes().map(private_node_bytes).sum::<usize>()
    }
}

fn private_node_bytes(node: &PrivateNode) -> usize {
    size_of::<PrivateNode>()
        + match &node.params {
            P::NormalFromHeight { scale_weights, .. } => {
                std::mem::size_of_val(scale_weights.as_slice())
            }
            P::HeightFromAlbedo { band_weights, .. } => {
                std::mem::size_of_val(band_weights.as_slice())
            }
            P::Roughness { curve, .. } => std::mem::size_of_val(curve.as_slice()),
            P::PaintMask { strokes, .. } => {
                std::mem::size_of_val(strokes.as_slice())
                    + strokes
                        .iter()
                        .map(crate::BrushStroke::owned_bytes)
                        .sum::<usize>()
            }
            _ => 0,
        }
}

pub(crate) const fn default_detail() -> f32 {
    0.25
}

pub(crate) fn default_levels(source: MaskSource) -> [f32; 2] {
    match source {
        MaskSource::AmbientOcclusion => [0.72, 0.97],
        _ => [0.2, 0.6],
    }
}

/// The private settings a smart mask's Detail control drives.
pub(crate) fn derive_detail(detail: f32, params: &mut crate::MaterialNodeParams) {
    match params {
        P::NormalFromHeight { scale_weights, .. } => {
            // Blend adjacent Gaussian pyramid levels while scrubbing the control.
            let level = 5.0 * (1.0 - detail);
            let lower = level.floor() as usize;
            scale_weights.clear();
            scale_weights.resize(level.ceil() as usize + 1, 0.0);
            scale_weights[lower] = 1.0 - level.fract();
            if level.fract() != 0.0 {
                scale_weights[lower + 1] = level.fract();
            }
        }
        P::Curvature {
            edge_scale,
            cavity_scale,
            ..
        } => {
            // UV-space derivatives can be much larger than the mask's unit range.
            *edge_scale = 0.04 * 8.0_f32.powf(detail);
            *cavity_scale = 0.033 * 10.0_f32.powf(detail);
        }
        P::HorizonAo {
            radius_source_px, ..
        } => {
            *radius_source_px = 128.0 * 0.0625_f32.powf(detail);
        }
        _ => {}
    }
}

mod model;
pub use model::{
    MeshAssetRef, MeshBakeSettings, MeshMapImage, MeshMapKey, MeshMapOrigin, MeshMapSet,
    ModelBinding, ModelGeometry, PositionAxis, Projection,
};

/// A material graph as its base material and layer document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDocument {
    /// The layer-free material. Its `selected_output` is the document's
    /// selection and may name a layer or layer-owned node.
    pub base: MaterialGraphDto,
    pub layers: LayerDoc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelBinding>,
}

impl MaterialDocument {
    /// Whether the stored base source is only the empty-mix preview and channel fallback.
    pub fn has_mix_placeholder(&self) -> bool {
        compile::has_mix_placeholder(&self.base)
    }

    /// The bottom material, including materials inside groups, for a new-style mix.
    pub fn mix_base_layer(&self) -> Option<LayerId> {
        compile::mix_base_layer(&self.base, &self.layers)
    }

    pub fn compile(&self) -> Result<MaterialGraphDto, CoreError> {
        self.compile_layers(&self.layers)
    }

    pub(crate) fn compile_layers(&self, layers: &LayerDoc) -> Result<MaterialGraphDto, CoreError> {
        if let Some(model) = &self.model {
            model.validate()?;
            if layers.intent != MaterialIntent::UvTexture {
                return Err(CoreError::InvalidMaterial(
                    "model requires UV texture intent",
                ));
            }
        }
        compile::compile_for_evaluation(
            &self.base,
            layers,
            self.model.as_ref().map(ModelBinding::map_key),
        )
    }

    /// Active mesh mask items that will be skipped by a Material or Mix graph.
    pub fn inactive_mesh_masks(&self) -> impl Iterator<Item = (LayerId, u64)> + '_ {
        self.layers
            .walk()
            .filter(move |_| self.model.is_none())
            .flat_map(|layer| {
                layer
                    .mask
                    .iter()
                    .flat_map(MaskStack::evaluated)
                    .filter_map(move |item| match &item.kind {
                        MaskItemKind::Component { source, .. } if source.is_mesh_component() => {
                            Some((layer.id, item.id))
                        }
                        _ => None,
                    })
            })
    }

    /// The document of a live material graph; `None` for a legacy graph.
    pub fn from_graph(graph: &Graph) -> Option<Self> {
        let dto = graph.material.as_ref()?;
        let (base, layers) = decompile(dto).expect("live graphs are compiled documents");
        Some(Self {
            base,
            layers,
            model: None,
        })
    }

    /// The layer or base node that compiles to `id`.
    pub(crate) fn owner(&self, id: NodeId) -> Option<Owner> {
        for (index, layer) in self.layers.walk().enumerate() {
            if layer.id.node() == id {
                return Some(Owner::Layer(index));
            }
            if layer.owned_ids().contains(&id) {
                return Some(Owner::Private(index));
            }
        }
        self.base.node(id).map(|_| Owner::Base)
    }

    pub(crate) fn max_id(&self) -> u64 {
        self.base
            .graph
            .iter()
            .map(|node| node.id.0)
            .chain(self.layers.walk().map(Layer::max_id))
            .max()
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Base,
    Layer(usize),
    Private(usize),
}
