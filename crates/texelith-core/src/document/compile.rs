//! Document to evaluation graph. Layers are wired bottom to top over the base
//! material's stack channels, exactly as the stack has always been encoded.
use super::{Layer, LayerDoc, LayerKind, MaskItem, PhotoGenerator, PrivateNode};
use crate::layers::{CHANNELS, DETAIL_CHANNELS, detail_head};
use crate::{
    CoreError, InputEdge, InputPort, LayerBlend, MAX_MATERIAL_NODES, MapKind, MaskSource,
    MaterialGraphDto, MaterialNode, MaterialNodeParams as P, OutputPort, OutputRef,
};

pub(crate) fn node_limit() -> CoreError {
    CoreError::InvalidMaterial("material graph requires 1..=1024 nodes")
}

fn invalid_mask() -> CoreError {
    CoreError::InvalidMaterial("invalid private smart mask branch")
}

fn edge(port: InputPort, node: crate::NodeId, output: OutputPort) -> InputEdge {
    InputEdge {
        port,
        source: OutputRef { node, port: output },
    }
}

/// Compile a base material and its layer document into the evaluation graph,
/// with nodes sorted by ID. Each layer reads the channels below it and becomes
/// the named output of every stack channel; the base's derived maps (normal,
/// AO, curvature) follow the height at the top of the stack (K4). Detail
/// normal and AO channels (F-6) are wired the same way when the base reads
/// them, and its final Normal and AO then read them from the top of the stack;
/// a base without them compiles exactly as before. The node
/// limit applies to the compiled graph. The result is validated when it
/// becomes a `Graph`.
///
/// # Node IDs
///
/// IDs come from the document verbatim: a layer node takes its [`LayerId`],
/// and every layer-owned node the ID recorded beside its data. They are
/// allocated once, when a layer or mask item is created, from one past the
/// largest ID in the compiled graph (a material layer takes `id + 1 ..= id + 6`
/// for its photo chain, a decal `id + 1` for its image). Recompiling, undo,
/// save and migration therefore never renumber a node.
///
/// [`LayerId`]: crate::LayerId
pub fn compile(base: &MaterialGraphDto, doc: &LayerDoc) -> Result<MaterialGraphDto, CoreError> {
    let count = base.graph.len() + doc.node_count();
    if count == 0 || count > MAX_MATERIAL_NODES {
        return Err(node_limit());
    }
    let mut dto = MaterialGraphDto {
        schema_version: base.schema_version,
        graph: Vec::with_capacity(count),
        outputs: base.outputs.clone(),
        selected_output: base.selected_output,
    };
    dto.graph.extend_from_slice(&base.graph);
    let base_height = dto.outputs.get(&MapKind::Height).copied();
    // Detail channels the base reads; a neutral one is absent and not wired.
    let base_detail = DETAIL_CHANNELS.map(|port| detail_head(&base.graph, port));
    let mut detail = base_detail;
    for layer in &doc.layers {
        let mut inputs = Vec::with_capacity(10);
        for port in CHANNELS {
            if let Some(output) = dto.outputs.get_mut(&port.map_kind()) {
                inputs.push(InputEdge {
                    port: port.input_port().expect("layer channel"),
                    source: *output,
                });
                *output = OutputRef {
                    node: layer.id.node(),
                    port,
                };
            }
        }
        for (port, head) in DETAIL_CHANNELS.into_iter().zip(&mut detail) {
            if let Some(output) = head {
                inputs.push(InputEdge {
                    port: port.stack_input().expect("detail channel"),
                    source: *output,
                });
                *output = OutputRef {
                    node: layer.id.node(),
                    port,
                };
            }
        }
        let incoming_height = inputs
            .iter()
            .find(|edge| edge.port == InputPort::Height)
            .map(|edge| edge.source);
        match &layer.kind {
            LayerKind::Paint { .. } => {}
            LayerKind::Decal { image, .. } => {
                dto.graph.push(MaterialNode {
                    id: image.node,
                    inputs: Vec::new(),
                    params: P::ColorSource(image.source.clone()),
                });
                inputs.push(edge(InputPort::DecalImage, image.node, OutputPort::Albedo));
            }
            LayerKind::Material {
                photo, generator, ..
            } => {
                if layer.blend != LayerBlend::Normal {
                    return Err(CoreError::InvalidMaterial(
                        "material layers blend by height",
                    ));
                }
                dto.graph.push(MaterialNode {
                    id: photo.node,
                    inputs: Vec::new(),
                    params: P::ColorSource(photo.source.clone()),
                });
                inputs.extend(photo_pipeline(&mut dto.graph, photo.node, generator));
            }
        }
        if let Some(mask) = &layer.mask {
            let id = compile_mask(
                &mut dto.graph,
                layer,
                mask.items.as_slice(),
                incoming_height,
            )?;
            inputs.push(edge(InputPort::Mask, id, OutputPort::Mask));
        }
        dto.graph.push(MaterialNode {
            id: layer.id.node(),
            inputs,
            params: layer.node_params(),
        });
    }
    let top_height = dto.outputs.get(&MapKind::Height).copied();
    if let (Some(before), Some(after)) = (base_height, top_height)
        && before != after
    {
        for node in &mut dto.graph[..base.graph.len()] {
            for edge in &mut node.inputs {
                if edge.source == before {
                    edge.source = after;
                }
            }
        }
    }
    // The final Normal and AO combine with the detail channels at the top.
    for ((port, before), after) in DETAIL_CHANNELS.into_iter().zip(base_detail).zip(detail) {
        let (Some(before), Some(after)) = (before, after) else {
            continue;
        };
        for node in &mut dto.graph[..base.graph.len()] {
            for edge in &mut node.inputs {
                if Some(edge.port) == port.stack_input() && edge.source == before {
                    edge.source = after;
                }
            }
        }
    }
    dto.graph.sort_unstable_by_key(|node| node.id);
    Ok(dto)
}

fn private(node: &PrivateNode, inputs: Vec<InputEdge>) -> MaterialNode {
    MaterialNode {
        id: node.id,
        inputs,
        params: node.params.clone(),
    }
}

/// Push the generator chain and return the layer's private channel edges.
fn photo_pipeline(
    graph: &mut Vec<MaterialNode>,
    color: crate::NodeId,
    generator: &PhotoGenerator,
) -> [InputEdge; 4] {
    let albedo = if generator.seamless {
        generator.stage.id
    } else {
        color
    };
    let albedo = |port| edge(port, albedo, OutputPort::Albedo);
    graph.extend([
        private(
            &generator.stage,
            vec![edge(InputPort::Color, color, OutputPort::Albedo)],
        ),
        private(&generator.bands, vec![albedo(InputPort::Color)]),
        private(
            &generator.normalize,
            vec![edge(
                InputPort::Height,
                generator.bands.id,
                OutputPort::Height,
            )],
        ),
        private(&generator.roughness, vec![albedo(InputPort::Color)]),
        private(&generator.metallic, vec![albedo(InputPort::Color)]),
    ]);
    [
        albedo(InputPort::LayerChannel(OutputPort::Albedo)),
        edge(
            InputPort::LayerChannel(OutputPort::Height),
            generator.normalize.id,
            OutputPort::Height,
        ),
        edge(
            InputPort::LayerChannel(OutputPort::Roughness),
            generator.roughness.id,
            OutputPort::Roughness,
        ),
        edge(
            InputPort::LayerChannel(OutputPort::Metallic),
            generator.metallic.id,
            OutputPort::Metallic,
        ),
    ]
}

/// Push a smart mask's branch; its root reads the height entering the layer.
fn compile_mask(
    graph: &mut Vec<MaterialNode>,
    layer: &Layer,
    items: &[MaskItem],
    height: Option<OutputRef>,
) -> Result<crate::NodeId, CoreError> {
    if !layer.supports_mask() {
        return Err(CoreError::InvalidMaterial(
            "smart masks require a material or decal layer",
        ));
    }
    let [MaskItem::Smart { mask, derived }] = items else {
        return Err(invalid_mask());
    };
    let P::SmartMask { source, .. } = mask.params else {
        return Err(invalid_mask());
    };
    let from_height = |port| {
        height
            .map(|h| vec![InputEdge { port, source: h }])
            .ok_or(CoreError::InvalidMaterial(
                "mask source requires stack height",
            ))
    };
    let mask_inputs = match (source, derived.as_slice()) {
        (MaskSource::Edges | MaskSource::Cavities, [curvature, normal]) => {
            graph.push(private(normal, from_height(InputPort::Height)?));
            graph.push(private(
                curvature,
                vec![edge(InputPort::Normal, normal.id, OutputPort::Normal)],
            ));
            let port = source.input().expect("curvature mask output");
            vec![edge(InputPort::Mask, curvature.id, port)]
        }
        (MaskSource::AmbientOcclusion, [ao]) => {
            graph.push(private(ao, from_height(InputPort::Height)?));
            vec![edge(InputPort::Mask, ao.id, OutputPort::Ao)]
        }
        (MaskSource::Height, []) => from_height(InputPort::Height)?,
        (MaskSource::Noise, []) => Vec::new(),
        _ => return Err(invalid_mask()),
    };
    graph.push(private(mask, mask_inputs));
    Ok(mask.id)
}
