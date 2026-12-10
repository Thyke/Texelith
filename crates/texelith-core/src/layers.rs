//! Layer order is encoded by the channel edges, independently of node IDs.
use crate::{
    Boundary, ChannelSource, CoreError, ExportPlan, Graph, InputEdge, MapKind, MaterialGraphDto,
    MaterialNode, MaterialNodeParams, MaterialOutputs, NodeId, OutputPort, OutputRef,
    SourceDescriptor,
};

pub(crate) const CHANNELS: [OutputPort; 4] = [
    OutputPort::Albedo,
    OutputPort::Height,
    OutputPort::Roughness,
    OutputPort::Metallic,
];

pub(crate) fn is_layer(node: &MaterialNode) -> bool {
    matches!(
        node.params,
        MaterialNodeParams::PaintLayer { .. } | MaterialNodeParams::DecalLayer { .. }
    )
}

fn image_edge(layer: &MaterialNode) -> Option<InputEdge> {
    layer
        .inputs
        .last()
        .filter(|e| e.port == crate::InputPort::DecalImage)
        .cloned()
}

pub(crate) fn decal_source(graph: &Graph, layer: &MaterialNode) -> Option<MaterialNode> {
    graph.material_node(image_edge(layer)?.source.node).cloned()
}

pub(crate) fn decal_image(
    graph: &Graph,
    layer: NodeId,
) -> Result<(NodeId, &SourceDescriptor), CoreError> {
    let image = graph
        .material_node(layer)
        .filter(|node| matches!(node.params, MaterialNodeParams::DecalLayer { .. }))
        .and_then(image_edge)
        .and_then(|edge| graph.material_node(edge.source.node))
        .ok_or(CoreError::InvalidMaterial("target must be a decal layer"))?;
    let MaterialNodeParams::ColorSource(descriptor) = &image.params else {
        return Err(CoreError::InvalidMaterial(
            "decal requires its own color source",
        ));
    };
    Ok((image.id, descriptor))
}

pub(crate) fn replace_decal_source(
    graph: &Graph,
    image: NodeId,
    descriptor: SourceDescriptor,
) -> Result<Graph, CoreError> {
    let mut dto = graph.material.clone().ok_or(CoreError::InvalidMaterial(
        "decal layers require a material",
    ))?;
    let target = dto
        .graph
        .iter_mut()
        .find(|node| node.id == image)
        .ok_or(CoreError::MissingNode(image))?;
    target.params = MaterialNodeParams::ColorSource(descriptor);
    Graph::try_from(dto)
}

fn stack(dto: &MaterialGraphDto) -> Vec<NodeId> {
    let mut next = CHANNELS
        .iter()
        .find_map(|p| dto.outputs.get(&p.map_kind()))
        .copied();
    let mut ids = Vec::new();
    while let Some(node) = next
        .and_then(|output| dto.node(output.node))
        .filter(|n| is_layer(n))
    {
        ids.push(node.id);
        next = node.inputs.first().map(|edge| edge.source);
    }
    ids.reverse();
    ids
}

pub fn layer_stack(graph: &Graph) -> Vec<NodeId> {
    graph.material.as_ref().map_or_else(Vec::new, stack)
}

// The graph is already acyclic and its output references have been validated.
pub(crate) fn validate_stack(dto: &MaterialGraphDto) -> Result<(), CoreError> {
    let ids = stack(dto);
    let invalid = CoreError::InvalidMaterial("layers must form a single channel stack");
    if ids.len() != dto.graph.iter().filter(|node| is_layer(node)).count() {
        return Err(invalid);
    }
    let Some(&top) = ids.last() else {
        return Ok(());
    };
    let mut previous = None;
    for id in &ids {
        let node = dto.node(*id).expect("checked node");
        if let Some(image) = image_edge(node) {
            let source = image.source.node;
            if !dto
                .node(source)
                .is_some_and(|n| matches!(n.params, MaterialNodeParams::ColorSource(_)))
                || dto.outputs.values().any(|o| o.node == source)
                || dto
                    .graph
                    .iter()
                    .flat_map(|n| &n.inputs)
                    .filter(|e| e.source.node == source)
                    .count()
                    != 1
            {
                return Err(CoreError::InvalidMaterial(
                    "decal requires its own color source",
                ));
            }
        }
        for port in CHANNELS {
            let edge = node
                .inputs
                .iter()
                .find(|e| Some(e.port) == port.input_port());
            let out = dto.outputs.get(&port.map_kind());
            if edge.is_some() != out.is_some()
                || out.is_some_and(|o| o.node != top)
                || previous.is_some_and(|prev| edge.is_some_and(|e| e.source.node != prev))
            {
                return Err(invalid);
            }
        }
        previous = Some(*id);
    }
    Ok(())
}

fn replace_height(dto: &mut MaterialGraphDto, before: Option<OutputRef>, after: Option<OutputRef>) {
    if let (Some(before), Some(after)) = (before, after) {
        for node in dto.graph.iter_mut().filter(|n| !is_layer(n)) {
            for edge in &mut node.inputs {
                if edge.source == before {
                    edge.source = after;
                }
            }
        }
    }
}

pub(crate) fn detach(dto: &mut MaterialGraphDto) -> Vec<MaterialNode> {
    let ids = stack(dto);
    let Some(bottom) = ids.first().and_then(|id| dto.node(*id)) else {
        return Vec::new();
    };
    let base = bottom.inputs.clone();
    let old_height = dto.outputs.get(&MapKind::Height).copied();
    for edge in base
        .into_iter()
        .filter(|e| e.port != crate::InputPort::DecalImage)
    {
        dto.outputs.insert(edge.source.port.map_kind(), edge.source);
        if ids.contains(&dto.selected_output.node) && dto.selected_output.port == edge.source.port {
            dto.selected_output = edge.source;
        }
    }
    let base_height = dto.outputs.get(&MapKind::Height).copied();
    replace_height(dto, old_height, base_height);
    ids.into_iter()
        .map(|id| {
            let index = dto
                .graph
                .iter()
                .position(|n| n.id == id)
                .expect("stack node");
            dto.graph.remove(index)
        })
        .collect()
}

pub(crate) fn attach(dto: &mut MaterialGraphDto, layers: Vec<MaterialNode>) {
    let base_height = dto.outputs.get(&MapKind::Height).copied();
    for mut layer in layers {
        let image = image_edge(&layer);
        layer.inputs.clear();
        for port in CHANNELS {
            if let Some(output) = dto.outputs.get_mut(&port.map_kind()) {
                layer.inputs.push(InputEdge {
                    port: port.input_port().expect("layer channel"),
                    source: *output,
                });
                *output = OutputRef {
                    node: layer.id,
                    port,
                };
            }
        }
        layer.inputs.extend(image);
        dto.graph.push(layer);
    }
    let top_height = dto.outputs.get(&MapKind::Height).copied();
    replace_height(dto, base_height, top_height);
}

fn layer_defaults(graph: &Graph, decal: bool) -> Result<(NodeId, u32, crate::Extent), CoreError> {
    let dto = graph.material.as_ref().ok_or(CoreError::InvalidMaterial(
        "paint layers require a material",
    ))?;
    let output = CHANNELS
        .iter()
        .find_map(|p| dto.outputs.get(&p.map_kind()))
        .ok_or(CoreError::InvalidMaterial("material has no paint channels"))?;
    let id = dto
        .graph
        .iter()
        .map(|n| n.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(CoreError::InvalidMaterial("material node IDs exhausted"))?;
    let ordinal = dto
        .graph
        .iter()
        .filter_map(|n| match (&n.params, decal) {
            (MaterialNodeParams::PaintLayer { ordinal, .. }, false)
            | (MaterialNodeParams::DecalLayer { ordinal, .. }, true) => Some(*ordinal),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(CoreError::InvalidMaterial("layer ordinals exhausted"))?;
    Ok((NodeId(id), ordinal, graph.material_output_extent(*output)?))
}

pub(crate) fn new_decal(
    graph: &Graph,
    descriptor: crate::SourceDescriptor,
) -> Result<(MaterialNode, MaterialNode), CoreError> {
    let (id, ordinal, extent) = layer_defaults(graph, true)?;
    let image_id = NodeId(
        id.0.checked_add(1)
            .ok_or(CoreError::InvalidMaterial("material node IDs exhausted"))?,
    );
    descriptor.extent.validate()?;
    let aspect = (extent.width as f32 / extent.height as f32)
        * (descriptor.extent.height as f32 / descriptor.extent.width as f32);
    let width = (1.0_f32 / 3.0).min(8.0 / aspect);
    let image = MaterialNode {
        id: image_id,
        inputs: Vec::new(),
        params: MaterialNodeParams::ColorSource(descriptor),
    };
    let layer = MaterialNode {
        id,
        inputs: vec![InputEdge {
            port: crate::InputPort::DecalImage,
            source: OutputRef {
                node: image_id,
                port: OutputPort::Albedo,
            },
        }],
        params: MaterialNodeParams::DecalLayer {
            ordinal,
            extent,
            center: [0.5; 2],
            size: [width, (width * aspect).min(8.0)],
            rotation: 0.0,
            wrap: true,
            opacity: 1.0,
            visible: true,
            blend: crate::LayerBlend::Normal,
            roughness: None,
            metallic: None,
            height: None,
        },
    };
    Ok((layer, image))
}

pub(crate) fn new_layer(graph: &Graph) -> Result<MaterialNode, CoreError> {
    let (id, ordinal, extent) = layer_defaults(graph, false)?;
    Ok(MaterialNode {
        id,
        inputs: Vec::new(),
        params: MaterialNodeParams::PaintLayer {
            ordinal,
            opacity: 1.0,
            visible: true,
            blend: crate::LayerBlend::Normal,
            boundary: Boundary::Repeat,
            extent,
            stroke_digest: [0; 32],
            strokes: Vec::new(),
        },
    })
}

/// Named bindings follow the stack. Other bindings keep their exact source, so
/// removing a layer that owns one of those sources would invalidate the plan.
fn rebind_export(
    plan: &mut ExportPlan,
    before: &MaterialOutputs,
    after: &MaterialGraphDto,
) -> Result<(), CoreError> {
    for output in &mut plan.outputs {
        for channel in &mut output.channels {
            let ChannelSource::Map(reference, _) = &mut channel.source else {
                continue;
            };
            let map = reference.port.map_kind();
            if before.get(&map) == Some(reference) {
                // A layer edit preserves the set of named channels.
                *reference = after.outputs[&map];
            } else if after.node(reference.node).is_none() {
                return Err(CoreError::LayerOutputUsedByExport(*reference));
            }
        }
    }
    Ok(())
}

/// Stage the graph and its export bindings together for insert, removal or move.
pub(crate) fn edit(
    graph: &Graph,
    plan: Option<&ExportPlan>,
    layer: &MaterialNode,
    image: Option<&MaterialNode>,
    from: Option<usize>,
    to: Option<usize>,
) -> Result<(Graph, Option<ExportPlan>), CoreError> {
    let original = graph
        .material
        .as_ref()
        .ok_or(CoreError::InvalidMaterial("material required"))?;
    let mut dto = original.clone();
    let selected = dto.selected_output;
    let map = selected.port.map_kind();
    let selected_named = dto.outputs.get(&map) == Some(&selected);
    let mut layers = detach(&mut dto);
    let node = if let Some(index) = from {
        if layers.get(index).is_none_or(|n| n.id != layer.id) {
            return Err(CoreError::InvalidMaterial("incorrect layer index"));
        }
        layers.remove(index)
    } else {
        layer.clone()
    };
    if let Some(index) = to {
        if index > layers.len() {
            return Err(CoreError::InvalidMaterial("layer index out of range"));
        }
        layers.insert(index, node);
    }
    if let Some(image) = image {
        if from.is_none() {
            dto.graph.push(image.clone());
        } else if to.is_none() {
            dto.graph.retain(|n| n.id != image.id);
        }
    }
    attach(&mut dto, layers);
    if selected_named {
        dto.selected_output = dto.outputs[&map];
    } else if dto.node(selected.node).is_some() {
        dto.selected_output = selected;
    } else if dto.node(dto.selected_output.node).is_none() {
        dto.selected_output = *dto
            .outputs
            .values()
            .next()
            .expect("material has named outputs");
    }
    let mut plan = plan.cloned();
    if let Some(plan) = &mut plan {
        rebind_export(plan, &original.outputs, &dto)?;
    }
    Ok((Graph::try_from(dto)?, plan))
}
