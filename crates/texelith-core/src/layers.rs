//! Compiled-graph views of the layer stack. The stack itself is the explicit
//! document in `crate::document`; these read its compiled encoding, where layer
//! order is carried by the channel edges independently of node IDs.
use crate::{
    Graph, InputPort, MaterialGraphDto, MaterialNode, MaterialNodeParams, NodeId, OutputPort,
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
        MaterialNodeParams::PaintLayer { .. }
            | MaterialNodeParams::DecalLayer { .. }
            | MaterialNodeParams::MaterialLayer { .. }
    )
}

pub(crate) fn supports_mask(layer: &MaterialNode) -> bool {
    matches!(
        layer.params,
        MaterialNodeParams::MaterialLayer { .. } | MaterialNodeParams::DecalLayer { .. }
    )
}

/// A compiled layer's mask: its last input, on the Mask port.
pub(crate) fn mask_id(layer: &MaterialNode) -> Option<NodeId> {
    layer
        .inputs
        .last()
        .filter(|e| supports_mask(layer) && e.port == InputPort::Mask)
        .map(|e| e.source.node)
}

/// Layer node IDs bottom to top, walking down from the named stack channels.
pub(crate) fn stack(dto: &MaterialGraphDto) -> Vec<NodeId> {
    let index: std::collections::BTreeMap<_, _> =
        dto.graph.iter().map(|node| (node.id, node)).collect();
    let mut next = CHANNELS
        .iter()
        .find_map(|p| dto.outputs.get(&p.map_kind()))
        .copied();
    let mut ids = Vec::new();
    while let Some(node) = next
        .and_then(|output| index.get(&output.node).copied())
        .filter(|n| is_layer(n))
    {
        if ids.contains(&node.id) {
            break;
        }
        ids.push(node.id);
        next = node.inputs.first().map(|edge| edge.source);
    }
    ids.reverse();
    ids
}

/// The layer stack of a live graph, bottom to top. The session's document holds
/// the same order (`Session::layer_document`).
pub fn layer_stack(graph: &Graph) -> Vec<NodeId> {
    graph.material.as_ref().map_or_else(Vec::new, stack)
}
