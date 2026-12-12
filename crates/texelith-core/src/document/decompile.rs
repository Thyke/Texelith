//! Evaluation graph to document. This is the only place that reads layer
//! ownership from graph shapes: it opens schema-1 projects once and validates
//! untrusted DTOs, which are accepted exactly when they compile back unchanged.
use super::{
    HeightBlend, ImageSource, Layer, LayerDoc, LayerId, LayerKind, MaskStack, PhotoGenerator,
    PrivateNode,
};
use crate::layers::{CHANNELS, DETAIL_CHANNELS, is_layer, stack};
use crate::{
    Boundary, CoreError, InputPort, LayerBlend, MapKind, MaskSource, MaterialGraphDto,
    MaterialNode, MaterialNodeParams as P, NodeId,
};
use std::collections::{BTreeMap, BTreeSet};

type Index<'a> = BTreeMap<NodeId, &'a MaterialNode>;

fn stack_error() -> CoreError {
    CoreError::InvalidMaterial("layers must form a single channel stack")
}

fn photo_error() -> CoreError {
    CoreError::InvalidMaterial("invalid material layer photo pipeline")
}

fn mask_error() -> CoreError {
    CoreError::InvalidMaterial("invalid private smart mask branch")
}

/// What a private node is, for the error a sharing violation reports.
#[derive(Clone, Copy)]
enum Private {
    Photo,
    Decal,
    Mask,
}

impl Private {
    fn error(self) -> CoreError {
        CoreError::InvalidMaterial(match self {
            Self::Photo => "material layer photo nodes must be private",
            Self::Decal => "decal requires its own color source",
            Self::Mask => "invalid private smart mask branch",
        })
    }
}

/// Split a structurally valid material graph into its base material and layer
/// document. Fails unless the layers form one channel stack, every layer-owned
/// node is private to its layer, and the document compiles back to `dto`.
pub fn decompile(dto: &MaterialGraphDto) -> Result<(MaterialGraphDto, LayerDoc), CoreError> {
    let index: Index = dto.graph.iter().map(|node| (node.id, node)).collect();
    let ids = stack(dto);
    let all_ids: Vec<_> = dto
        .graph
        .iter()
        .filter(|n| is_layer(n))
        .map(|n| n.id)
        .collect();
    let mut owned: BTreeMap<NodeId, Private> = BTreeMap::new();
    let mut claim = |id: NodeId, kind: Private| {
        if owned.insert(id, kind).is_some() {
            Err(kind.error())
        } else {
            Ok(())
        }
    };
    let mut by_id = BTreeMap::new();
    for id in &all_ids {
        let node = index[id];
        let layer = layer(&index, node)?;
        for image in layer.images() {
            let kind = if matches!(layer.kind, LayerKind::Decal { .. }) {
                Private::Decal
            } else {
                Private::Photo
            };
            claim(image.node, kind)?;
        }
        for id in layer.private_nodes().map(|n| n.id) {
            let kind = if layer
                .mask
                .iter()
                .flat_map(MaskStack::nodes)
                .any(|m| m.id == id)
            {
                Private::Mask
            } else {
                Private::Photo
            };
            claim(id, kind)?;
        }
        by_id.insert(*id, layer);
    }
    fn take_level(
        ids: &[NodeId],
        index: &Index,
        by_id: &mut BTreeMap<NodeId, Layer>,
        depth: usize,
    ) -> Result<Vec<Layer>, CoreError> {
        ids.iter()
            .map(|id| {
                let mut layer = by_id.remove(id).ok_or_else(stack_error)?;
                if let P::GroupLayer { children, .. } = &index[id].params {
                    if depth >= 3 {
                        return Err(stack_error());
                    }
                    layer.kind = LayerKind::Group {
                        children: take_level(children, index, by_id, depth + 1)?,
                    };
                }
                Ok(layer)
            })
            .collect()
    }
    let layers = take_level(&ids, &index, &mut by_id, 0)?;
    if !by_id.is_empty() {
        return Err(stack_error());
    }
    let layer_ids: BTreeSet<_> = all_ids.into_iter().collect();
    for node in &dto.graph {
        if matches!(node.params, P::MaskStage { .. }) {
            owned.entry(node.id).or_insert(Private::Mask);
        }
    }
    // Layer-owned nodes are wired by the compiler and checked by the round
    // trip below; here no other node or named output may read them.
    for node in &dto.graph {
        if owned.contains_key(&node.id) || layer_ids.contains(&node.id) {
            continue;
        }
        if matches!(node.params, P::SmartMask { .. }) {
            return Err(mask_error());
        }
        if let Some(kind) = node
            .inputs
            .iter()
            .find_map(|edge| owned.get(&edge.source.node))
        {
            return Err(kind.error());
        }
    }
    if let Some(kind) = dto
        .outputs
        .values()
        .find_map(|output| owned.get(&output.node))
    {
        return Err(kind.error());
    }
    let mut base = MaterialGraphDto {
        schema_version: dto.schema_version,
        graph: dto
            .graph
            .iter()
            .filter(|node| !layer_ids.contains(&node.id) && !owned.contains_key(&node.id))
            .cloned()
            .collect(),
        outputs: dto.outputs.clone(),
        selected_output: dto.selected_output,
    };
    base.graph.sort_unstable_by_key(|node| node.id);
    if let Some(bottom) = ids.first() {
        let top_height = base.outputs.get(&MapKind::Height).copied();
        for edge in index[bottom].inputs.iter().filter(|edge| {
            CHANNELS.contains(&edge.source.port) && Some(edge.port) == edge.source.port.input_port()
        }) {
            base.outputs
                .insert(edge.source.port.map_kind(), edge.source);
        }
        let base_height = base.outputs.get(&MapKind::Height).copied();
        if let (Some(top), Some(below)) = (top_height, base_height) {
            for edge in base.graph.iter_mut().flat_map(|node| &mut node.inputs) {
                if edge.source == top {
                    edge.source = below;
                }
            }
        }
        // The base's final maps read the detail channels from the top layer;
        // the bottom layer's detail inputs hold the sources they read below it.
        let top_layer = *ids.last().expect("nonempty stack");
        for port in DETAIL_CHANNELS {
            let input = port.stack_input();
            let below = index[bottom]
                .inputs
                .iter()
                .find(|edge| Some(edge.port) == input)
                .map(|edge| edge.source);
            let top = crate::OutputRef {
                node: top_layer,
                port,
            };
            if let Some(named) = base.outputs.get(&port.map_kind())
                && let Some(node) = base.graph.iter_mut().find(|n| n.id == named.node)
            {
                node.inputs.retain_mut(|edge| {
                    if Some(edge.port) != input || edge.source != top {
                        return true;
                    }
                    if let Some(below) = below {
                        edge.source = below;
                        true
                    } else {
                        false
                    }
                });
            }
        }
    }
    let doc = LayerDoc {
        layers,
        ..Default::default()
    };
    let compiled = super::compile_with_model(&base, &doc, super::model_map_key(dto)?)?;
    if !same_graph(&compiled, dto) {
        return Err(stack_error());
    }
    Ok((base, doc))
}

/// Equal up to node order; `compiled` is sorted by ID.
fn same_graph(compiled: &MaterialGraphDto, dto: &MaterialGraphDto) -> bool {
    if compiled.schema_version != dto.schema_version
        || compiled.outputs != dto.outputs
        || compiled.selected_output != dto.selected_output
        || compiled.graph.len() != dto.graph.len()
    {
        return false;
    }
    let mut nodes: Vec<_> = dto.graph.iter().collect();
    nodes.sort_unstable_by_key(|node| node.id);
    compiled.graph.iter().zip(nodes).all(|(a, b)| a == b)
}

fn parent<'a>(index: &Index<'a>, node: &MaterialNode) -> Option<&'a MaterialNode> {
    node.inputs
        .first()
        .and_then(|edge| index.get(&edge.source.node).copied())
}

fn private(node: &MaterialNode) -> PrivateNode {
    PrivateNode {
        id: node.id,
        params: node.params.clone(),
    }
}

fn image(node: Option<&MaterialNode>) -> Option<ImageSource> {
    match node? {
        MaterialNode {
            id,
            params: P::ColorSource(source),
            ..
        } => Some(ImageSource {
            node: *id,
            source: source.clone(),
        }),
        _ => None,
    }
}

fn layer(index: &Index, node: &MaterialNode) -> Result<Layer, CoreError> {
    let kind = match &node.params {
        P::GroupLayer { .. } => LayerKind::Group {
            children: Vec::new(),
        },
        P::PaintLayer { .. } => LayerKind::Paint {
            boundary: Boundary::Repeat,
            stroke_digest: [0; 32],
            strokes: Vec::new(),
        },
        P::DecalLayer { .. } => {
            let source = node
                .inputs
                .iter()
                .find(|edge| edge.port == InputPort::DecalImage)
                .and_then(|edge| index.get(&edge.source.node).copied());
            LayerKind::Decal {
                image: image(source).ok_or(Private::Decal.error())?,
                center: [0.0; 2],
                size: [1.0; 2],
                rotation: 0.0,
                wrap: true,
                roughness: None,
                metallic: None,
                height: None,
            }
        }
        P::MaterialLayer { surface, .. } => {
            let source = match *surface {
                crate::SurfaceBinding::Generated => {
                    let (photo, generator) = photo_pipeline(index, node)?;
                    super::SurfaceSource::Generated {
                        photo,
                        generator: Box::new(generator),
                    }
                }
                crate::SurfaceBinding::Solid(values) => super::SurfaceSource::Solid(values),
                crate::SurfaceBinding::Noise(v) => super::SurfaceSource::Noise(v),
                crate::SurfaceBinding::Liquid(v) => super::SurfaceSource::Liquid(v),
                crate::SurfaceBinding::Imported { normal, ao, region } => {
                    use crate::OutputPort as O;
                    let channel = |p| {
                        node.inputs
                            .iter()
                            .find(|e| e.port == InputPort::LayerChannel(p))
                            .map(|e| e.source.node)
                    };
                    let image = |id: NodeId, p| {
                        let source = match (&index.get(&id).ok_or_else(stack_error)?.params, p) {
                            (P::ColorSource(s), O::Albedo)
                            | (P::HeightSource(s), O::Height)
                            | (P::HeightSource(s), O::BlendMask | O::Mask)
                            | (P::ColorSource(s), O::Mask)
                            | (P::NormalSource { source: s, .. }, O::Normal) => s,
                            (P::ScalarSource { source, channel }, p) if *channel == p => source,
                            _ => return Err(stack_error()),
                        };
                        Ok(ImageSource {
                            node: id,
                            source: source.clone(),
                        })
                    };
                    let map = |p| channel(p).map(|id| image(id, p)).transpose();
                    let normal = normal
                        .map(|id| {
                            let image = image(id, O::Normal)?;
                            let convention = index[&id]
                                .params
                                .normal_convention()
                                .ok_or_else(stack_error)?;
                            Ok::<_, CoreError>((image, convention))
                        })
                        .transpose()?;
                    super::SurfaceSource::Imported(Box::new(super::SurfaceMaps {
                        albedo: map(O::Albedo)?,
                        coverage: map(O::BlendMask)?,
                        opacity: map(O::Mask)?,
                        region,
                        height: map(O::Height)?,
                        roughness: map(O::Roughness)?,
                        metallic: map(O::Metallic)?,
                        normal,
                        ao: ao.map(|id| image(id, O::Ao)).transpose()?,
                        // Not in the graph; the stored document supplies it.
                        provenance: None,
                    }))
                }
            };
            LayerKind::Material {
                source,
                height_blend: HeightBlend {
                    enabled: true,
                    offset: 0.0,
                    softness: 0.0,
                    cover_from_above: false,
                    scale: 1.0,
                    wrap: 0.0,
                    preserve_details: 0.0,
                    blur_underlying: 0.0,
                    frequency_radius: crate::material::default_frequency_radius(),
                    frequency_low: 1.0,
                    frequency_high: 1.0,
                },
            }
        }
        _ => return Err(stack_error()),
    };
    let mask = match crate::layers::mask_id(node) {
        Some(id) => Some(mask_branch(index, id)?),
        None => None,
    };
    let mut layer = Layer {
        id: LayerId(node.id.0),
        placement: Default::default(),
        channels: Default::default(),
        tag: None,
        ordinal: 0,
        name: None,
        visible: true,
        clip_to_below: node.inputs.iter().any(|edge| edge.port == InputPort::Clip),
        opacity: 1.0,
        blend: LayerBlend::Normal,
        extent: crate::Extent {
            width: 1,
            height: 1,
        },
        kind,
        mask,
    };
    layer.set_node_params(node.params.clone())?;
    Ok(layer)
}

/// The photo source and generator chain behind a material layer's channels.
fn photo_pipeline(
    index: &Index,
    layer: &MaterialNode,
) -> Result<(ImageSource, PhotoGenerator), CoreError> {
    let channel = |port| {
        layer
            .inputs
            .iter()
            .find(|e| e.port == InputPort::LayerChannel(port))
            .and_then(|e| index.get(&e.source.node).copied())
            .ok_or_else(photo_error)
    };
    use crate::OutputPort as O;
    let albedo = channel(O::Albedo)?;
    let normalize = channel(O::Height)?;
    let roughness = channel(O::Roughness)?;
    let metallic = channel(O::Metallic)?;
    let bands = parent(index, normalize).ok_or_else(photo_error)?;
    if !matches!(normalize.params, P::NormalizeHeight {})
        || !matches!(bands.params, P::HeightFromAlbedo { .. })
        || !matches!(roughness.params, P::Roughness { .. })
        || !matches!(metallic.params, P::Metallic { .. })
    {
        return Err(photo_error());
    }
    let (color, seamless) = match albedo.params {
        P::Seamless { .. } => (parent(index, albedo).ok_or_else(photo_error)?, true),
        P::ColorSource(_) => (albedo, false),
        _ => return Err(photo_error()),
    };
    let photo = image(Some(color)).ok_or_else(photo_error)?;
    // The bypassed stage stays owned: the one Seamless node fed by the photo.
    let mut stages = index.values().filter(|n| {
        matches!(n.params, P::Seamless { .. })
            && n.inputs.first().is_some_and(|e| e.source.node == color.id)
    });
    let stage = stages.next();
    if stages.next().is_some() {
        return Err(Private::Photo.error());
    }
    Ok((
        photo,
        PhotoGenerator {
            seamless,
            stage: stage.map(|n| private(n)),
            bands: private(bands),
            normalize: private(normalize),
            roughness: private(roughness),
            metallic: private(metallic),
        },
    ))
}

/// The smart mask and its derivation chain, consumer to source.
fn mask_branch(index: &Index, mask: NodeId) -> Result<MaskStack, CoreError> {
    let mask = index.get(&mask).copied().ok_or_else(mask_error)?;
    if let P::SmartMask {
        document: Some(stack),
        ..
    }
    | P::MaskStage {
        document: Some(stack),
        ..
    } = &mask.params
    {
        if stack.output.id != mask.id {
            return Err(mask_error());
        }
        stack.validate()?;
        return Ok((**stack).clone());
    }
    let P::SmartMask { source, .. } = mask.params else {
        return Err(mask_error());
    };
    let derived = match source {
        MaskSource::Edges | MaskSource::Cavities => {
            let curvature = parent(index, mask).ok_or_else(mask_error)?;
            let normal = parent(index, curvature).ok_or_else(mask_error)?;
            if !matches!(curvature.params, P::Curvature { .. })
                || !matches!(normal.params, P::NormalFromHeight { .. })
            {
                return Err(mask_error());
            }
            vec![private(curvature), private(normal)]
        }
        MaskSource::AmbientOcclusion => {
            let ao = parent(index, mask).ok_or_else(mask_error)?;
            if !matches!(ao.params, P::HorizonAo { .. }) {
                return Err(mask_error());
            }
            vec![private(ao)]
        }
        MaskSource::Height | MaskSource::Noise => Vec::new(),
    };
    MaskStack::from_smart(private(mask), derived)
}
