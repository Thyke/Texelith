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
//! A layer's [`LayerId`] is the ID of its compiled layer node. Each node a layer
//! owns (a decal image, a material layer's photo and generator chain, a mask
//! item's nodes) records its own ID in the doc. IDs are allocated once, when a
//! layer or mask item is created, from one past the largest ID in the compiled
//! graph: a material layer takes `id + 1 ..= id + 6` for its photo chain, a
//! decal `id + 1` for its image, and a mask item takes the next free IDs when it
//! is added or its source changes (the mask node keeps its ID across source
//! changes). The compiler emits these IDs verbatim. Recompiling, undo/redo,
//! save/reopen and migration therefore never renumber a node, and
//! `ParameterAddress`, layer commands, stroke targets, export bindings and view
//! state address the same nodes as before the document existed.
//!
//! # Growth
//!
//! The shape leaves room for later layer features without another migration of
//! these types: groups become a `LayerKind::Group { children, .. }` variant,
//! clipping and texture-set targeting become defaulted `Layer` fields, extra
//! channels extend the channel set the compiler wires, and mask stacks gain
//! component, modifier and operation items beside [`MaskItem::Smart`].

mod compile;
mod decompile;
mod edit;
mod surface;
pub use surface::{SolidValues, SurfaceBinding, SurfaceMaps, SurfaceSource};

pub use compile::compile;
pub(crate) use compile::node_limit;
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

/// The layer stack, bottom to top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDoc {
    pub layers: Vec<Layer>,
}

impl LayerDoc {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    pub fn position(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|layer| layer.id == id)
    }

    /// Layer node IDs bottom to top, as `layer_stack` reports them.
    pub fn ids(&self) -> Vec<NodeId> {
        self.layers.iter().map(|layer| layer.id.node()).collect()
    }

    /// All linked decal and surface images. The base material's sources are
    /// nodes of the base graph.
    pub fn sources_mut(&mut self) -> impl Iterator<Item = &mut SourceDescriptor> {
        self.layers
            .iter_mut()
            .flat_map(Layer::images_mut)
            .map(|image| &mut image.source)
    }

    pub(crate) fn node_count(&self) -> usize {
        self.layers.iter().map(Layer::node_count).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: LayerId,
    /// One-based display ordinal, counted per layer kind.
    pub ordinal: u32,
    pub visible: bool,
    pub opacity: f32,
    /// Paint and decal layers. Material layers blend by height and stay `Normal`.
    #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
    pub blend: LayerBlend,
    pub extent: Extent,
    pub kind: LayerKind,
    /// Material and decal layers only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<MaskStack>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum LayerKind {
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
    pub stage: PrivateNode,
    pub bands: PrivateNode,
    pub normalize: PrivateNode,
    pub roughness: PrivateNode,
    pub metallic: PrivateNode,
}

impl PhotoGenerator {
    fn nodes(&self) -> [&PrivateNode; 5] {
        [
            &self.stage,
            &self.bands,
            &self.normalize,
            &self.roughness,
            &self.metallic,
        ]
    }

    fn nodes_mut(&mut self) -> [&mut PrivateNode; 5] {
        [
            &mut self.stage,
            &mut self.bands,
            &mut self.normalize,
            &mut self.roughness,
            &mut self.metallic,
        ]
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
}

/// The layer's mask. One smart mask item for now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskStack {
    pub items: Vec<MaskItem>,
}

impl MaskStack {
    pub(crate) fn smart(&self) -> Option<(&PrivateNode, &[PrivateNode])> {
        match self.items.as_slice() {
            [MaskItem::Smart { mask, derived }] => Some((mask, derived)),
            _ => None,
        }
    }

    fn nodes(&self) -> impl Iterator<Item = &PrivateNode> {
        self.items.iter().flat_map(|item| match item {
            MaskItem::Smart { mask, derived } => std::iter::once(mask).chain(derived),
        })
    }

    fn nodes_mut(&mut self) -> impl Iterator<Item = &mut PrivateNode> {
        self.items.iter_mut().flat_map(|item| match item {
            MaskItem::Smart { mask, derived } => std::iter::once(mask).chain(derived.iter_mut()),
        })
    }

    /// Re-derive the private settings that follow the mask's Detail control.
    pub(crate) fn sync_detail(&mut self) {
        for item in &mut self.items {
            let MaskItem::Smart { mask, derived } = item;
            if let P::SmartMask { detail, .. } = mask.params {
                for node in derived {
                    derive_detail(detail, &mut node.params);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaskItem {
    /// A procedural mask. `derived` is its private derivation chain in
    /// consumer-to-source order; the last node reads the height entering the
    /// layer (none for height and noise sources).
    Smart {
        mask: PrivateNode,
        derived: Vec<PrivateNode>,
    },
}

impl Layer {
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
                surface: source.binding(),
                ordinal,
                opacity,
                visible,
                extent,
                height_blend: height_blend.enabled,
                offset: height_blend.offset,
                softness: height_blend.softness,
                cover_from_above: height_blend.cover_from_above,
                height_scale: height_blend.scale,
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
                    ordinal,
                    opacity,
                    visible,
                    extent,
                    height_blend: enabled,
                    offset,
                    softness,
                    cover_from_above,
                    height_scale,
                    surface,
                },
            ) => {
                if let (SurfaceSource::Solid(values), SurfaceBinding::Solid(next)) =
                    (source, surface)
                {
                    *values = next;
                }
                *height_blend = HeightBlend {
                    enabled,
                    offset,
                    softness,
                    cover_from_above,
                    scale: height_scale,
                };
                self.set_common(ordinal, opacity, visible, LayerBlend::Normal, extent);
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

    pub(crate) fn supports_mask(&self) -> bool {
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
            .max()
            .expect("layer node")
    }

    /// Decal rotations are stored reduced; masks keep Detail-derived settings.
    pub(crate) fn normalize(&mut self) {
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
                        .map(|s| std::mem::size_of_val(s.stroke.points.as_slice()))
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
            + images
            + strokes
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

/// A material graph as its base material and layer document.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialDocument {
    /// The layer-free material. Its `selected_output` is the document's
    /// selection and may name a layer or layer-owned node.
    pub base: MaterialGraphDto,
    pub layers: LayerDoc,
}

impl MaterialDocument {
    pub fn compile(&self) -> Result<MaterialGraphDto, CoreError> {
        compile(&self.base, &self.layers)
    }

    /// The document of a live material graph; `None` for a legacy graph.
    pub fn from_graph(graph: &Graph) -> Option<Self> {
        let dto = graph.material.as_ref()?;
        let (base, layers) = decompile(dto).expect("live graphs are compiled documents");
        Some(Self { base, layers })
    }

    /// The layer or base node that compiles to `id`.
    pub(crate) fn owner(&self, id: NodeId) -> Option<Owner> {
        for (index, layer) in self.layers.layers.iter().enumerate() {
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
            .chain(self.layers.layers.iter().map(Layer::max_id))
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
