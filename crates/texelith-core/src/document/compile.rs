//! Document to evaluation graph. Layers are wired bottom to top over the base
//! material's stack channels, exactly as the stack has always been encoded.
use super::{Layer, LayerDoc, LayerKind, MaskStack, PhotoGenerator, PrivateNode};
use crate::layers::{CHANNELS, DETAIL_CHANNELS};
use crate::{
    CoreError, InputEdge, InputPort, MAX_MATERIAL_NODES, MapKind, MaskSource, MaterialGraphDto,
    MaterialNode, MaterialNodeParams as P, OutputPort, OutputRef,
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
/// normal and AO start at the base detail input or the first imported map.
/// Only the named NormalFromHeight and HorizonAo outputs consume these channels.
/// A typed-normal base keeps its original NormalSource output and ignores a
/// layer's imported normal. The layer still owns and saves the linked image.
/// Neutral stacks retain their original graphs and cache keys. The node
/// limit applies to the compiled graph. The result is validated when it
/// becomes a `Graph`.
///
/// # Node IDs
///
/// A layer node takes its [`LayerId`]. Authored nodes and mask outputs retain
/// their recorded IDs. Intermediate mask stages use free IDs from the top of
/// the ID space and remain private to the evaluation graph.
///
/// [`LayerId`]: crate::LayerId
pub fn compile(base: &MaterialGraphDto, doc: &LayerDoc) -> Result<MaterialGraphDto, CoreError> {
    compile_with_model(base, doc, None)
}

pub(super) fn has_mix_placeholder(base: &MaterialGraphDto) -> bool {
    base.graph.iter().any(|node| {
        matches!(
            node.params,
            P::SolidSource {
                placeholder: true,
                ..
            }
        )
    })
}

pub(super) fn mix_base_layer(base: &MaterialGraphDto, doc: &LayerDoc) -> Option<super::LayerId> {
    has_mix_placeholder(base)
        .then(|| {
            doc.walk()
                .find(|layer| matches!(layer.kind, LayerKind::Material { .. }))
                .filter(|layer| !matches!(layer.placement.mode, super::PlacementMode::Strip(_)))
        })
        .flatten()
        .map(|layer| layer.id)
}

pub(crate) fn model_map_key(
    dto: &MaterialGraphDto,
) -> Result<Option<crate::MeshMapKey>, CoreError> {
    let mut keys = dto.graph.iter().filter_map(|node| match node.params {
        P::MaterialLayer { box_maps, .. } => box_maps,
        P::MaskStage {
            kernel: crate::MaskKernel::Mesh { maps, .. },
            ..
        } => Some(maps),
        _ => None,
    });
    let first = keys.next();
    if keys.any(|key| Some(key) != first) {
        return Err(CoreError::InvalidMaterial(
            "multiple model bindings in one material graph",
        ));
    }
    Ok(first)
}

pub(crate) fn compile_with_model(
    base: &MaterialGraphDto,
    doc: &LayerDoc,
    maps: Option<crate::MeshMapKey>,
) -> Result<MaterialGraphDto, CoreError> {
    compile_document(base, doc, maps, maps.is_some())
}

/// Evaluate only strokes that belong to the mesh currently bound to the document.
pub(crate) fn compile_for_evaluation(
    base: &MaterialGraphDto,
    doc: &LayerDoc,
    maps: Option<crate::MeshMapKey>,
) -> Result<MaterialGraphDto, CoreError> {
    compile_document(base, doc, maps, true)
}

fn compile_document(
    base: &MaterialGraphDto,
    doc: &LayerDoc,
    maps: Option<crate::MeshMapKey>,
    filter_projected: bool,
) -> Result<MaterialGraphDto, CoreError> {
    doc.validate_stack()?;
    let count = base.graph.len() + doc.node_count();
    if count == 0 || base.graph.len() > MAX_MATERIAL_NODES {
        return Err(node_limit());
    }
    let mut allocated = std::collections::BTreeSet::new();
    for id in base.graph.iter().map(|n| n.id).chain(
        doc.walk()
            .flat_map(|l| std::iter::once(l.id.node()).chain(l.owned_ids())),
    ) {
        if !allocated.insert(id) {
            return Err(CoreError::DuplicateNode(id));
        }
    }
    // Temporary kernel IDs are private to evaluation. Allocate top down to keep
    // the authored IDs and the session's next-ID sequence independent of fusion.
    let mut candidate = u64::MAX;
    let mut temporary = || {
        while allocated.contains(&crate::NodeId(candidate)) {
            candidate -= 1;
        }
        let id = crate::NodeId(candidate);
        candidate -= 1;
        id
    };
    let mut dto = MaterialGraphDto {
        schema_version: base.schema_version,
        graph: Vec::with_capacity(count.min(MAX_MATERIAL_NODES)),
        outputs: base.outputs.clone(),
        selected_output: base.selected_output,
    };
    dto.graph.extend_from_slice(&base.graph);
    let base_height = dto.outputs.get(&MapKind::Height).copied();
    // Detail channels the base reads; a neutral one is absent and not wired.
    // A typed-normal base exposes the imported normal directly. Only named
    // NormalFromHeight and HorizonAo outputs consume layer detail. In
    // particular, a smart mask's private normal is never a detail consumer.
    let finals = DETAIL_CHANNELS.map(|port| {
        let output = base.outputs.get(&port.map_kind())?;
        base.graph.iter().position(|n| {
            n.id == output.node
                && matches!(
                    (&n.params, port),
                    (P::NormalFromHeight { .. }, OutputPort::Normal)
                        | (P::HorizonAo { .. }, OutputPort::Ao)
                )
        })
    });
    let base_detail = [0, 1].map(|i| {
        finals[i].and_then(|idx| crate::layers::detail_head(&base.graph[idx], DETAIL_CHANNELS[i]))
    });
    let mut detail = DetailStack {
        heads: base_detail,
        hidden: [false; 2],
    };
    let context = CompileContext {
        doc,
        material: base,
        mix_base: mix_base_layer(base, doc),
        finals,
        maps,
        filter_projected,
    };
    compile_level(&context, &doc.layers, &mut dto, &mut detail, &mut temporary)?;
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
    for (i, ((port, idx), after)) in DETAIL_CHANNELS
        .into_iter()
        .zip(finals)
        .zip(detail.heads)
        .enumerate()
    {
        if detail.hidden[i] {
            continue;
        }
        if let (Some(idx), Some(source)) = (idx, after) {
            let inputs = &mut dto.graph[idx].inputs;
            let port = port.stack_input().unwrap();
            if let Some(edge) = inputs.iter_mut().find(|e| e.port == port) {
                edge.source = source;
            } else {
                inputs.push(InputEdge { port, source });
            }
        }
    }
    dto.graph.sort_unstable_by_key(|node| node.id);
    if doc.intent == crate::MaterialIntent::UvTexture {
        // The authored stages (including IDs, methods and mask connections) stay
        // in the project. Only the graph given to evaluators bypasses them.
        let mut bypass = std::collections::BTreeMap::new();
        for node in &dto.graph {
            if matches!(node.params, P::Seamless { .. }) {
                let input = node
                    .inputs
                    .first()
                    .ok_or(CoreError::InvalidMaterial("missing seamless input"))?;
                bypass.insert(node.id, input.source);
            }
        }
        dto.graph.retain(|n| !bypass.contains_key(&n.id));
        for output in dto
            .outputs
            .values_mut()
            .chain(std::iter::once(&mut dto.selected_output))
            .chain(
                dto.graph
                    .iter_mut()
                    .flat_map(|n| n.inputs.iter_mut().map(|e| &mut e.source)),
            )
        {
            let mut depth = 0;
            while let Some(source) = bypass.get(&output.node) {
                *output = *source;
                depth += 1;
                if depth > bypass.len() {
                    return Err(CoreError::InvalidMaterial("cyclic seamless stages"));
                }
            }
        }
    }
    Ok(dto)
}

#[derive(Clone, Copy)]
struct DetailStack {
    heads: [Option<OutputRef>; 2],
    /// A hidden group or disabled detail channel introduced a port over a neutral base.
    /// Its port can still be inspected, but final maps retain their original
    /// single-input graph and key until a visible layer writes detail.
    hidden: [bool; 2],
}

struct CompileContext<'a> {
    doc: &'a LayerDoc,
    material: &'a MaterialGraphDto,
    mix_base: Option<super::LayerId>,
    finals: [Option<usize>; 2],
    maps: Option<crate::MeshMapKey>,
    filter_projected: bool,
}

fn compile_level(
    context: &CompileContext<'_>,
    layers: &[Layer],
    dto: &mut MaterialGraphDto,
    detail: &mut DetailStack,
    temporary: &mut impl FnMut() -> crate::NodeId,
) -> Result<(), CoreError> {
    let CompileContext {
        doc,
        material,
        mix_base,
        finals,
        maps,
        filter_projected,
    } = *context;
    let mut base = None;
    for layer in layers {
        let is_mix_base = mix_base == Some(layer.id);
        let mut inputs = Vec::with_capacity(10);
        for port in CHANNELS {
            if let Some(&source) = dto.outputs.get(&port.map_kind()) {
                inputs.push(InputEdge {
                    port: port.input_port().expect("layer channel"),
                    source,
                });
            }
        }
        for (port, head) in DETAIL_CHANNELS.into_iter().zip(detail.heads.iter()) {
            if let Some(source) = *head {
                inputs.push(InputEdge {
                    port: port.stack_input().expect("detail channel"),
                    source,
                });
            }
        }
        let incoming_height = inputs
            .iter()
            .find(|edge| edge.port == InputPort::Height)
            .map(|edge| edge.source);
        let incoming_normal = detail.heads[0];
        match &layer.kind {
            LayerKind::Group { children } => {
                // The group reads the saved entering edges and the final child heads.
                let entering = *detail;
                compile_level(context, children, dto, detail, temporary)?;
                for port in CHANNELS {
                    if let Some(&source) = dto.outputs.get(&port.map_kind()) {
                        inputs.push(InputEdge {
                            port: InputPort::LayerChannel(port),
                            source,
                        });
                    }
                }
                for (i, port) in DETAIL_CHANNELS.into_iter().enumerate() {
                    if let Some(source) = detail.heads[i] {
                        if !layer.visible || layer.opacity == 0.0 {
                            detail.hidden[i] = entering.hidden[i] || entering.heads[i].is_none();
                        }
                        inputs.push(InputEdge {
                            port: InputPort::LayerChannel(port),
                            source,
                        });
                    }
                }
                for (i, child) in children.iter().enumerate() {
                    inputs.push(edge(
                        InputPort::ChildCoverage(i as u32),
                        child.id.node(),
                        OutputPort::BlendMask,
                    ));
                }
            }
            LayerKind::Paint { .. } => {}
            LayerKind::Decal { image, .. } => {
                dto.graph.push(MaterialNode {
                    id: image.node,
                    inputs: Vec::new(),
                    params: P::ColorSource(image.source.clone()),
                });
                inputs.push(edge(InputPort::DecalImage, image.node, OutputPort::Albedo));
            }
            LayerKind::Material { source, .. } => {
                match source {
                    super::SurfaceSource::Generated { photo, generator } => {
                        dto.graph.push(MaterialNode {
                            id: photo.node,
                            inputs: Vec::new(),
                            params: P::ColorSource(photo.source.clone()),
                        });
                        inputs.extend(photo_pipeline(&mut dto.graph, photo.node, generator));
                    }
                    super::SurfaceSource::Solid(_)
                    | super::SurfaceSource::Noise(_)
                    | super::SurfaceSource::Liquid(_) => {}
                    super::SurfaceSource::Imported(maps) => {
                        if maps.iter().next().is_none() {
                            return Err(CoreError::InvalidMaterial("empty imported surface"));
                        }
                        for (port, image) in maps.iter() {
                            let source = image.source.clone();
                            let params = match port {
                                OutputPort::Albedo => P::ColorSource(source),
                                OutputPort::Mask
                                    if source.interpretation
                                        == crate::InputInterpretation::SrgbPhoto =>
                                {
                                    P::ColorSource(source)
                                }
                                OutputPort::Height | OutputPort::BlendMask | OutputPort::Mask => {
                                    P::HeightSource(source)
                                }
                                OutputPort::Normal => P::NormalSource {
                                    source,
                                    convention: maps.normal.as_ref().unwrap().1,
                                },
                                channel => P::ScalarSource { source, channel },
                            };
                            let map_node = MaterialNode {
                                id: image.node,
                                inputs: Vec::new(),
                                params,
                            };
                            let source_port = map_node.primary_output();
                            dto.graph.push(map_node);
                            if let Some(i) = DETAIL_CHANNELS.iter().position(|p| *p == port) {
                                if finals[i].is_none() {
                                    continue;
                                }
                                // Keep the owned map addressable, even when the layer
                                // contributes no detail to the final normal or AO.
                                if !layer.channels.contributes(port) {
                                    detail.hidden[i] |= detail.heads[i].is_none();
                                } else if layer.visible && (is_mix_base || layer.opacity > 0.0) {
                                    detail.hidden[i] = false;
                                }
                                detail.heads[i] = Some(OutputRef {
                                    node: layer.id.node(),
                                    port,
                                });
                            }
                            inputs.push(edge(
                                InputPort::LayerChannel(port),
                                image.node,
                                source_port,
                            ));
                        }
                    }
                }
            }
        }
        for port in CHANNELS {
            if let Some(head) = dto.outputs.get_mut(&port.map_kind()) {
                *head = OutputRef {
                    node: layer.id.node(),
                    port,
                };
            }
        }
        for (port, head) in DETAIL_CHANNELS.into_iter().zip(detail.heads.iter_mut()) {
            if head.is_some() {
                *head = Some(OutputRef {
                    node: layer.id.node(),
                    port,
                });
            }
        }
        if layer.clip_to_below {
            inputs.push(edge(
                InputPort::Clip,
                base.ok_or(CoreError::InvalidMaterial("missing clipping base"))?,
                OutputPort::BlendMask,
            ));
        } else {
            base = Some(layer.id.node());
        }
        if let Some(mask) = &layer.mask {
            let id = compile_mask(
                doc,
                &mut dto.graph,
                layer,
                mask,
                MaskInputs {
                    base: material,
                    height: incoming_height,
                    normal_detail: incoming_normal,
                    maps,
                    filter_projected,
                },
                temporary,
            )?;
            inputs.push(edge(InputPort::Mask, id, OutputPort::Mask));
        }
        let mut params = layer.node_params();
        if let P::MaterialLayer {
            placement,
            box_maps,
            full_coverage,
            ..
        } = &mut params
        {
            *full_coverage = is_mix_base;
            if !placement.projection.is_uv() {
                *box_maps = maps;
            }
        }
        if filter_projected {
            restrict_projected_strokes(&mut params, maps)?;
        }
        dto.graph.push(MaterialNode {
            id: layer.id.node(),
            inputs,
            params,
        });
        if dto.graph.len() > MAX_MATERIAL_NODES {
            return Err(node_limit());
        }
    }
    Ok(())
}

fn private(node: &PrivateNode, inputs: Vec<InputEdge>) -> MaterialNode {
    MaterialNode {
        id: node.id,
        inputs,
        params: node.params.clone(),
    }
}

pub(crate) fn restrict_projected_strokes(
    params: &mut P,
    maps: Option<crate::MeshMapKey>,
) -> Result<(), CoreError> {
    let matches = |stroke: &crate::BrushStroke| {
        stroke
            .projected
            .as_ref()
            .is_none_or(|p| Some(p.mesh_hash) == maps.map(|key| key.mesh_hash))
    };
    match params {
        P::PaintLayer {
            strokes,
            stroke_digest,
            ..
        } if strokes.iter().any(|stroke| !matches(&stroke.stroke)) => {
            if crate::paint_stroke_digest(strokes)? != *stroke_digest {
                return Err(CoreError::InvalidMaterial(
                    "paint layer stroke digest mismatch",
                ));
            }
            strokes.retain(|stroke| matches(&stroke.stroke));
            *stroke_digest = crate::paint_stroke_digest(strokes)?;
        }
        P::PaintMask {
            strokes,
            stroke_digest,
            ..
        } if strokes.iter().any(|stroke| !matches(stroke)) => {
            if crate::stroke_digest(strokes)? != *stroke_digest {
                return Err(CoreError::InvalidMaterial(
                    "paint mask stroke digest mismatch",
                ));
            }
            strokes.retain(matches);
            *stroke_digest = crate::stroke_digest(strokes)?;
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn mask_document_for_mesh(
    stack: &MaskStack,
    maps: Option<crate::MeshMapKey>,
) -> Result<Box<MaskStack>, CoreError> {
    let mut compiled = Box::new(stack.clone());
    for node in compiled.items.iter_mut().flat_map(|item| &mut item.derived) {
        restrict_projected_strokes(&mut node.params, maps)?;
    }
    Ok(compiled)
}

/// Push the generator chain and return the layer's private channel edges.
fn photo_pipeline(
    graph: &mut Vec<MaterialNode>,
    color: crate::NodeId,
    generator: &PhotoGenerator,
) -> [InputEdge; 4] {
    let albedo = generator
        .stage
        .as_ref()
        .filter(|_| generator.seamless)
        .map_or(color, |s| s.id);
    let albedo = |port| edge(port, albedo, OutputPort::Albedo);
    if let Some(stage) = &generator.stage {
        graph.push(private(
            stage,
            vec![edge(InputPort::Color, color, OutputPort::Albedo)],
        ));
    }
    graph.extend([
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

struct MaskInputs<'a> {
    base: &'a MaterialGraphDto,
    height: Option<OutputRef>,
    normal_detail: Option<OutputRef>,
    maps: Option<crate::MeshMapKey>,
    filter_projected: bool,
}

/// Fuse representable stacks or emit their scalar stages. Each height-derived
/// field reads the height entering the layer. Direction reads the normal at
/// that same point in the stack.
fn compile_mask(
    doc: &LayerDoc,
    graph: &mut Vec<MaterialNode>,
    layer: &Layer,
    stack: &MaskStack,
    entering: MaskInputs<'_>,
    temporary: &mut impl FnMut() -> crate::NodeId,
) -> Result<crate::NodeId, CoreError> {
    let height = entering.height;
    if !layer.supports_mask() {
        return Err(CoreError::InvalidMaterial(
            "smart masks require a material layer, decal or group",
        ));
    }
    stack.validate()?;
    // Project saving and pinning enumerate source nodes even for dormant components.
    for image in stack.images() {
        let params = if image.source.interpretation == crate::InputInterpretation::SrgbPhoto {
            P::ColorSource(image.source.clone())
        } else {
            P::HeightSource(image.source.clone())
        };
        graph.push(MaterialNode {
            id: image.node,
            inputs: Vec::new(),
            params,
        });
    }
    let start = graph.len();
    if let Some((mask, derived)) = stack.fused() {
        let P::SmartMask { source, .. } = mask.params else {
            unreachable!()
        };
        let inputs = branch_inputs(graph, start, source, derived, height)?;
        graph.push(private(&mask, inputs));
        return Ok(mask.id);
    }
    use crate::{MaskComponent as C, MaskItemKind as I, MaskKernel as K, MaskOp};
    let mut value = None;
    for item in stack.evaluated() {
        match item.kind {
            I::Component {
                ref source,
                op,
                opacity,
            } => {
                let kernel = if source.is_mesh_component() {
                    let Some(maps) = entering.maps else {
                        continue;
                    };
                    K::Mesh {
                        source: source.clone(),
                        maps,
                    }
                } else {
                    K::Generate(source.clone())
                };
                let inputs = match *source {
                    C::Height => branch_inputs(graph, start, MaskSource::Height, &[], height)?,
                    C::NormalDirection { .. } => {
                        let [normal] = item.derived.as_slice() else {
                            return Err(invalid_mask());
                        };
                        normal_direction_input(graph, normal, &entering)
                    }
                    C::Layer {
                        layer: target,
                        channel,
                        ..
                    } => {
                        if !doc.valid_mask_target(layer.id, target)
                            || !graph
                                .iter()
                                .any(|n| n.id == target.node() && n.has_output(channel.port()))
                        {
                            continue;
                        }
                        vec![edge(InputPort::Mask, target.node(), channel.port())]
                    }
                    C::BaseMap { channel, .. } => {
                        let port = channel.port();
                        let source = match mix_base_layer(entering.base, doc) {
                            Some(base)
                                if graph
                                    .iter()
                                    .any(|n| n.id == base.node() && n.has_output(port)) =>
                            {
                                Some(OutputRef {
                                    node: base.node(),
                                    port,
                                })
                            }
                            _ => entering.base.outputs.get(&port.map_kind()).copied(),
                        };
                        let Some(source) = source else {
                            continue;
                        };
                        vec![InputEdge {
                            port: InputPort::Mask,
                            source,
                        }]
                    }
                    C::TextureMap { ref image, .. } => vec![edge(
                        InputPort::DecalImage,
                        image.node,
                        if image.source.interpretation == crate::InputInterpretation::SrgbPhoto {
                            OutputPort::Albedo
                        } else {
                            OutputPort::Height
                        },
                    )],
                    C::AmbientOcclusion { .. } => branch_inputs(
                        graph,
                        start,
                        MaskSource::AmbientOcclusion,
                        &item.derived,
                        height,
                    )?,
                    C::Curvature { mode, .. } => branch_inputs(
                        graph,
                        start,
                        if mode == crate::CurvatureMode::Edges {
                            MaskSource::Edges
                        } else {
                            MaskSource::Cavities
                        },
                        &item.derived,
                        height,
                    )?,
                    // The strokes rasterize in the existing PaintMask node.
                    C::Paint { .. } => {
                        let [paint] = item.derived.as_slice() else {
                            return Err(invalid_mask());
                        };
                        let mut node = private(paint, Vec::new());
                        if entering.filter_projected {
                            restrict_projected_strokes(&mut node.params, entering.maps)?;
                        }
                        graph.push(node);
                        vec![edge(InputPort::Mask, paint.id, OutputPort::Mask)]
                    }
                    _ => Vec::new(),
                };
                let mut field = push_stage(graph, temporary(), layer.extent, kernel, inputs);
                if let Some(adjust) = source.texture_adjustments() {
                    for adjustment in [
                        adjust.normalize.then_some(K::Normalize),
                        adjust
                            .invert
                            .then_some(K::Modify(crate::MaskModifier::Invert)),
                        (adjust.min != 0.0 || adjust.max != 1.0).then_some(K::Modify(
                            crate::MaskModifier::Clamp {
                                min: adjust.min,
                                max: adjust.max,
                            },
                        )),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        field = push_stage(
                            graph,
                            temporary(),
                            layer.extent,
                            adjustment,
                            vec![edge(InputPort::Mask, field, OutputPort::Mask)],
                        );
                    }
                }
                if op == MaskOp::Normal && opacity == 1.0 {
                    value = Some(field);
                } else {
                    let below = value.unwrap_or_else(|| zero(graph, temporary(), layer.extent));
                    value = Some(push_stage(
                        graph,
                        temporary(),
                        layer.extent,
                        K::Combine { op, opacity },
                        vec![
                            edge(InputPort::Mask, below, OutputPort::Mask),
                            edge(InputPort::MaskField, field, OutputPort::Mask),
                        ],
                    ));
                }
            }
            I::Modifier(ref modifier) => {
                let Some(below) = value else {
                    continue;
                };
                let kernel = match modifier {
                    crate::MaskModifier::Normalize => K::Normalize,
                    _ => K::Modify(modifier.clone()),
                };
                value = Some(push_stage(
                    graph,
                    temporary(),
                    layer.extent,
                    kernel,
                    vec![edge(InputPort::Mask, below, OutputPort::Mask)],
                ));
            }
        }
        if graph.len() > MAX_MATERIAL_NODES {
            return Err(node_limit());
        }
    }
    if value.is_none() {
        if matches!(layer.placement.mode, super::PlacementMode::Strip(_)) {
            push_stage(
                graph,
                temporary(),
                layer.extent,
                K::Generate(C::Solid { value: 1.0 }),
                vec![],
            );
        } else {
            zero(graph, temporary(), layer.extent);
        }
    }
    let tail = graph.last_mut().expect("nonempty mask chain");
    let P::MaskStage { document, .. } = &mut tail.params else {
        unreachable!("mask tail")
    };
    *document = Some(if entering.filter_projected {
        mask_document_for_mesh(stack, entering.maps)?
    } else {
        Box::new(stack.clone())
    });
    tail.id = stack.output.id;
    Ok(tail.id)
}

fn normal_direction_input(
    graph: &mut Vec<MaterialNode>,
    private_normal: &PrivateNode,
    entering: &MaskInputs<'_>,
) -> Vec<InputEdge> {
    let mut normal = entering.base.outputs.get(&MapKind::Normal).copied();
    if let Some(output) = normal
        && let Some(template) = entering
            .base
            .graph
            .iter()
            .find(|node| node.id == output.node)
        && matches!(template.params, P::NormalFromHeight { .. })
    {
        // The named final normal reads the top of the stack and would form a
        // cycle here. Replay that derivation with this layer's entering edges.
        let mut local = template.clone();
        local.id = private_normal.id;
        local.inputs.retain(|edge| edge.port == InputPort::Height);
        for edge in &mut local.inputs {
            if Some(edge.source) == entering.base.outputs.get(&MapKind::Height).copied()
                && let Some(height) = entering.height
            {
                edge.source = height;
            }
        }
        if let Some(source) = entering.normal_detail {
            local.inputs.push(InputEdge {
                port: OutputPort::Normal
                    .stack_input()
                    .expect("normal detail port"),
                source,
            });
        }
        graph.push(local);
        normal = Some(OutputRef {
            node: private_normal.id,
            port: OutputPort::Normal,
        });
    }
    normal
        .map(|source| {
            vec![InputEdge {
                port: InputPort::Normal,
                source,
            }]
        })
        .unwrap_or_default()
}

fn zero(graph: &mut Vec<MaterialNode>, id: crate::NodeId, extent: crate::Extent) -> crate::NodeId {
    push_stage(
        graph,
        id,
        extent,
        crate::MaskKernel::Generate(crate::MaskComponent::Solid { value: 0.0 }),
        vec![],
    )
}

fn push_stage(
    graph: &mut Vec<MaterialNode>,
    id: crate::NodeId,
    extent: crate::Extent,
    kernel: crate::MaskKernel,
    inputs: Vec<InputEdge>,
) -> crate::NodeId {
    graph.push(MaterialNode {
        id,
        inputs,
        params: P::MaskStage {
            kernel,
            extent,
            document: None,
        },
    });
    id
}

fn branch_inputs(
    graph: &mut Vec<MaterialNode>,
    start: usize,
    source: MaskSource,
    derived: &[PrivateNode],
    height: Option<OutputRef>,
) -> Result<Vec<InputEdge>, CoreError> {
    let from_height = |port| {
        height
            .map(|h| vec![InputEdge { port, source: h }])
            .ok_or(CoreError::InvalidMaterial(
                "mask source requires stack height",
            ))
    };
    let mut shared = |node: &PrivateNode, inputs| {
        if let Some(existing) = graph[start..]
            .iter()
            .find(|n| n.params == node.params && n.inputs == inputs)
        {
            return existing.id;
        }
        graph.push(private(node, inputs));
        node.id
    };
    Ok(match (source, derived) {
        (MaskSource::Edges | MaskSource::Cavities, [curvature, normal]) => {
            let normal = shared(normal, from_height(InputPort::Height)?);
            let curvature = shared(
                curvature,
                vec![edge(InputPort::Normal, normal, OutputPort::Normal)],
            );
            let port = source.input().expect("curvature mask output");
            vec![edge(InputPort::Mask, curvature, port)]
        }
        (MaskSource::AmbientOcclusion, [ao]) => {
            let ao = shared(ao, from_height(InputPort::Height)?);
            vec![edge(InputPort::Mask, ao, OutputPort::Ao)]
        }
        (MaskSource::Height, []) => from_height(InputPort::Height)?,
        (MaskSource::Noise, []) => Vec::new(),
        _ => return Err(invalid_mask()),
    })
}
