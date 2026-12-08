//! Paint layer order is encoded by the channel edges, independently of node IDs.
use crate::{
    Boundary, ChannelSource, CoreError, ExportPlan, Graph, InputEdge, MapKind, MaterialGraphDto,
    MaterialNode, MaterialNodeParams, MaterialOutputs, NodeId, OutputPort, OutputRef,
};

pub(crate) const CHANNELS: [OutputPort; 4] = [
    OutputPort::Albedo,
    OutputPort::Height,
    OutputPort::Roughness,
    OutputPort::Metallic,
];

fn is_layer(node: &MaterialNode) -> bool {
    matches!(node.params, MaterialNodeParams::PaintLayer { .. })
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
    let invalid = CoreError::InvalidMaterial("paint layers must form a single channel stack");
    if ids.len() != dto.graph.iter().filter(|node| is_layer(node)).count() {
        return Err(invalid);
    }
    let Some(&top) = ids.last() else {
        return Ok(());
    };
    let mut previous = None;
    for id in &ids {
        let node = dto.node(*id).expect("checked node");
        for port in CHANNELS {
            let edge = node.inputs.iter().find(|e| e.source.port == port);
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
    for edge in base {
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
        dto.graph.push(layer);
    }
    let top_height = dto.outputs.get(&MapKind::Height).copied();
    replace_height(dto, base_height, top_height);
}

pub(crate) fn new_layer(graph: &Graph) -> Result<MaterialNode, CoreError> {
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
        .filter_map(|n| match n.params {
            MaterialNodeParams::PaintLayer { ordinal, .. } => Some(ordinal),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(CoreError::InvalidMaterial("paint ordinals exhausted"))?;
    Ok(MaterialNode {
        id: NodeId(id),
        inputs: Vec::new(),
        params: MaterialNodeParams::PaintLayer {
            ordinal,
            opacity: 1.0,
            visible: true,
            blend: crate::LayerBlend::Normal,
            boundary: Boundary::Repeat,
            extent: graph.material_output_extent(*output)?,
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
    after: &MaterialOutputs,
    removed: Option<NodeId>,
) -> Result<(), CoreError> {
    for output in &mut plan.outputs {
        for channel in &mut output.channels {
            let ChannelSource::Map(reference, _) = &mut channel.source else {
                continue;
            };
            let map = reference.port.map_kind();
            if before.get(&map) == Some(reference) {
                // A layer edit preserves the set of named channels.
                *reference = after[&map];
            } else if Some(reference.node) == removed {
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
    attach(&mut dto, layers);
    if selected_named {
        dto.selected_output = dto.outputs[&map];
    } else if dto.node(selected.node).is_some() {
        dto.selected_output = selected;
    }
    let mut plan = plan.cloned();
    if let Some(plan) = &mut plan {
        let removed = to.is_none().then_some(layer.id);
        rebind_export(plan, &original.outputs, &dto.outputs, removed)?;
    }
    Ok((Graph::try_from(dto)?, plan))
}
