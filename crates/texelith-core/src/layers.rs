//! Compiled-graph views of the layer stack. The stack itself is the explicit
//! document in `crate::document`; these read its compiled encoding, where layer
//! order is carried by the channel edges independently of node IDs.
use crate::{
    Graph, InputPort, MaterialGraphDto, MaterialNode, MaterialNodeParams, NodeId, OutputPort,
    OutputRef,
};

/// The named stack channels: each is a named output of the base material,
/// which every layer above takes over. Paint values, stroke digests and map
/// locks are defined over exactly these four.
pub(crate) const CHANNELS: [OutputPort; 4] = [
    OutputPort::Albedo,
    OutputPort::Height,
    OutputPort::Roughness,
    OutputPort::Metallic,
];

/// The detail channels (F-6): a detail normal and an AO, read by layers on
/// [`OutputPort::stack_input`]. They are not named outputs. The base carries
/// one when its height-derived final map reads it: the source of the base's
/// `DetailNormal` edge (on `NormalFromHeight`) or `DetailAo` edge (on
/// `HorizonAo`), which the compiler moves to the top of the stack. A base
/// without that edge has a neutral channel (normal (0, 0, 1), AO 1), which is
/// not wired at all, exactly as a channel the base does not expose; the final
/// maps, their nodes and their cache keys are then the ones they always were.
pub(crate) const DETAIL_CHANNELS: [OutputPort; 2] = [OutputPort::Normal, OutputPort::Ao];

/// Every stack channel, in the order a layer reads them.
pub(crate) const STACK_CHANNELS: [OutputPort; 6] = [
    OutputPort::Albedo,
    OutputPort::Height,
    OutputPort::Roughness,
    OutputPort::Metallic,
    OutputPort::Normal,
    OutputPort::Ao,
];

/// The source a material graph's base reads a detail channel from: its first
/// edge on the channel's stack input, if any. In a compiled graph with layers
/// this is the top layer.
pub(crate) fn detail_head(graph: &[MaterialNode], channel: OutputPort) -> Option<OutputRef> {
    let input = channel.stack_input();
    graph
        .iter()
        .filter(|node| !is_layer(node))
        .flat_map(|node| &node.inputs)
        .find(|edge| Some(edge.port) == input)
        .map(|edge| edge.source)
}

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
