use crate::workspace::layers::Decal;
use texelith_core::{Graph, InputPort, LayerBlend, MaterialNodeParams, NodeId, PaintStroke};

pub(crate) struct CompiledPaint<'a> {
    pub(crate) opacity: f32,
    pub(crate) visible: bool,
    pub(crate) blend: LayerBlend,
    pub(crate) strokes: &'a [PaintStroke],
}

pub(crate) fn compiled_paint(graph: &Graph, node: NodeId) -> Option<CompiledPaint<'_>> {
    let node = graph.material_node(node)?;
    let MaterialNodeParams::PaintLayer {
        opacity,
        visible,
        blend,
        strokes,
        ..
    } = &node.params
    else {
        return None;
    };
    Some(CompiledPaint {
        opacity: *opacity,
        visible: *visible,
        blend: *blend,
        strokes,
    })
}

pub(crate) fn compiled_decal(graph: &Graph, node: NodeId) -> Option<Decal> {
    let node = graph.material_node(node)?;
    let MaterialNodeParams::DecalLayer {
        ordinal,
        opacity,
        visible,
        blend,
        extent,
        center,
        size,
        rotation,
        wrap,
        roughness,
        metallic,
        height,
    } = &node.params
    else {
        return None;
    };
    let edge = node
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::DecalImage)?;
    let image = graph
        .material_node(edge.source.node)?
        .params
        .color_source()?
        .clone();
    Some(Decal {
        ordinal: *ordinal,
        opacity: *opacity,
        visible: *visible,
        blend: *blend,
        extent: *extent,
        center: *center,
        size: *size,
        rotation: *rotation,
        wrap: *wrap,
        channels: [*roughness, *metallic, *height],
        image,
    })
}
