//! `Layer` and its parts: tags, channels, placement, kinds, linked images and generators.

use super::{HeightBlend, LayerId, MaskStack, Projection, SurfaceBinding, SurfaceSource, surface};
use crate::{
    Boundary, CoreError, Extent, LayerBlend, MaterialNodeParams as P, NodeId, PaintStroke,
    SourceDescriptor,
};
use serde::{Deserialize, Serialize};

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
    /// Adjust layers (A-1): the layer's colour is the stack colour entering
    /// it, so `albedo` adjusts what is below instead of the layer's surface.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub albedo_from_below: bool,
    /// Adjust layers (A-1): the layer's height is the stack height entering
    /// it, so `height_contrast` scales what is below about mid-grey.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub height_from_below: bool,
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
            albedo_from_below: false,
            height_from_below: false,
        }
    }
}

impl LayerChannels {
    pub const CHANNELS: [crate::OutputPort; 6] = crate::layers::STACK_CHANNELS;

    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The channel shape of an Adjust layer (A-1): it never writes its own
    /// colour or metallic, and leaves at least one channel untouched.
    pub fn adjusts_only(&self) -> bool {
        let on = |port| {
            Self::CHANNELS
                .iter()
                .position(|p| *p == port)
                .is_some_and(|i| self.enabled[i])
        };
        !on(crate::OutputPort::Metallic)
            && (!on(crate::OutputPort::Albedo) || self.albedo_from_below)
            && self.enabled.iter().any(|e| !e)
    }

    /// Whether this channel reads the stack below instead of the layer's surface.
    pub fn reads_below(&self, port: crate::OutputPort) -> bool {
        match port {
            crate::OutputPort::Albedo => self.albedo_from_below,
            crate::OutputPort::Height => self.height_from_below,
            _ => false,
        }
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum PlacementMode {
    #[default]
    Tiling,
    Freeform,
    Strip(super::StripPlacement),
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
        matches!(self.mode, PlacementMode::Strip(_))
            || (!Self {
                projection: Projection::Uv,
                ..self
            }
            .is_identity()
                && !matches!(surface, SurfaceBinding::Solid(_)))
    }

    pub fn warns_about_seams(self) -> bool {
        self.mode == PlacementMode::Tiling
            && (self.scale.iter().any(|v| v.fract() != 0.0) || self.rotation % 90.0 != 0.0)
    }

    pub(crate) fn validate(self) -> Result<(), CoreError> {
        self.projection.validate()?;
        if matches!(self.mode, PlacementMode::Strip(_)) && !self.projection.is_uv() {
            return Err(CoreError::InvalidMaterial(
                "Strip placement requires UV projection",
            ));
        }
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
    pub(super) fn nodes(&self) -> impl Iterator<Item = &PrivateNode> {
        self.stage.iter().chain([
            &self.bands,
            &self.normalize,
            &self.roughness,
            &self.metallic,
        ])
    }

    pub(super) fn nodes_mut(&mut self) -> impl Iterator<Item = &mut PrivateNode> {
        self.stage.iter_mut().chain([
            &mut self.bands,
            &mut self.normalize,
            &mut self.roughness,
            &mut self.metallic,
        ])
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
    pub(super) fn private_nodes(&self) -> impl Iterator<Item = &PrivateNode> {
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
