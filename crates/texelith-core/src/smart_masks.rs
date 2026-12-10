//! Layer-owned procedural mask branches. The last node in a non-noise branch
//! reads the owner's incoming height, even when named height moves up the stack.
use crate::{
    CoreError, Graph, InputEdge, InputPort, MaskSource, MaterialGraphDto, MaterialNode,
    MaterialNodeParams as P, NodeId, OutputPort, OutputRef, ParameterId, material,
};

pub(crate) fn supports_mask(layer: &MaterialNode) -> bool {
    matches!(layer.params, P::MaterialLayer { .. } | P::DecalLayer { .. })
}

pub(crate) fn mask_id(layer: &MaterialNode) -> Option<NodeId> {
    layer
        .inputs
        .last()
        .filter(|e| supports_mask(layer) && e.port == InputPort::Mask)
        .map(|e| e.source.node)
}

fn height(layer: &MaterialNode) -> Option<OutputRef> {
    layer
        .inputs
        .iter()
        .find(|e| e.port == InputPort::Height)
        .map(|e| e.source)
}

fn invalid() -> CoreError {
    CoreError::InvalidMaterial("invalid private smart mask branch")
}

pub(crate) const fn default_detail() -> f32 {
    0.25
}

fn default_levels(source: MaskSource) -> [f32; 2] {
    match source {
        MaskSource::AmbientOcclusion => [0.72, 0.97],
        _ => [0.2, 0.6],
    }
}

pub(crate) fn owns_detail_parameter(
    dto: &MaterialGraphDto,
    node: NodeId,
    parameter: ParameterId,
) -> bool {
    matches!(
        parameter,
        ParameterId::ScaleWeights
            | ParameterId::EdgeScale
            | ParameterId::CavityScale
            | ParameterId::RadiusSourcePx
    ) && dto
        .graph
        .iter()
        .filter(|mask| matches!(mask.params, P::SmartMask { .. }))
        .any(|mask| branch(dto, mask.id).expect("validated mask branch")[1..].contains(&node))
}

/// Restore the derived settings of a validated graph, including legacy masks.
pub(crate) fn sync_detail(dto: &mut MaterialGraphDto) {
    let masks: Vec<_> = dto
        .graph
        .iter()
        .filter(|node| matches!(node.params, P::SmartMask { .. }))
        .map(|node| node.id)
        .collect();
    for mask in masks {
        apply_detail(dto, mask);
    }
}

/// Derive the private settings on every Detail edit and history replay.
pub(crate) fn apply_detail(dto: &mut MaterialGraphDto, mask: NodeId) {
    let P::SmartMask { detail, .. } = dto.node(mask).expect("validated smart mask").params else {
        unreachable!("detail belongs to a smart mask")
    };
    let ids = branch(dto, mask).expect("validated mask branch");
    for node in dto
        .graph
        .iter_mut()
        .filter(|node| ids[1..].contains(&node.id))
    {
        match &mut node.params {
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
            _ => unreachable!("validated private derivation"),
        }
    }
}

/// In consumer-to-source order, stopping before the shared stack input.
pub(crate) fn branch(dto: &MaterialGraphDto, mask: NodeId) -> Result<Vec<NodeId>, CoreError> {
    let mask = dto.node(mask).ok_or_else(invalid)?;
    let P::SmartMask { source, .. } = mask.params else {
        return Err(invalid());
    };
    let parent = |node: &MaterialNode| {
        node.inputs
            .first()
            .and_then(|e| dto.node(e.source.node))
            .ok_or_else(invalid)
    };
    let mut ids = vec![mask.id];
    match source {
        MaskSource::Edges | MaskSource::Cavities => {
            let curves = parent(mask)?;
            let normal = parent(curves)?;
            if !matches!(curves.params, P::Curvature { .. })
                || !matches!(normal.params, P::NormalFromHeight { .. })
            {
                return Err(invalid());
            }
            ids.extend([curves.id, normal.id]);
        }
        MaskSource::AmbientOcclusion => {
            let ao = parent(mask)?;
            if !matches!(ao.params, P::HorizonAo { .. }) {
                return Err(invalid());
            }
            ids.push(ao.id);
        }
        MaskSource::Height | MaskSource::Noise => {}
    }
    Ok(ids)
}

pub(crate) fn validate(dto: &MaterialGraphDto) -> Result<(), CoreError> {
    for mask in dto
        .graph
        .iter()
        .filter(|n| matches!(n.params, P::SmartMask { .. }))
    {
        if !dto
            .graph
            .iter()
            .any(|owner| mask_id(owner) == Some(mask.id))
        {
            return Err(invalid());
        }
    }
    for layer in &dto.graph {
        let Some(id) = mask_id(layer) else { continue };
        let ids = branch(dto, id)?;
        let root = dto
            .node(*ids.last().expect("mask branch"))
            .ok_or_else(invalid)?;
        if let Some(edge) = root.inputs.first()
            && Some(edge.source) != height(layer)
        {
            return Err(invalid());
        }
        for id in ids {
            if dto.outputs.values().any(|o| o.node == id)
                || dto
                    .graph
                    .iter()
                    .flat_map(|n| &n.inputs)
                    .filter(|e| e.source.node == id)
                    .count()
                    != 1
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

pub(crate) fn rebind(dto: &mut MaterialGraphDto, layer: &MaterialNode) {
    if let Some(id) = mask_id(layer) {
        let ids = branch(dto, id).expect("validated mask branch");
        let root = dto
            .graph
            .iter_mut()
            .find(|n| Some(&n.id) == ids.last())
            .expect("branch root");
        if let Some(edge) = root.inputs.first_mut() {
            edge.source = height(layer).expect("height-based mask");
        }
    }
}

pub(crate) enum Edit {
    Add,
    Remove,
    Source(MaskSource),
}

/// Only private nodes enter history. Keeping the mask first preserves its ID
/// across source changes and identifies the edge to restore on undo.
#[derive(Clone, Debug)]
pub(crate) struct Diff {
    layer: NodeId,
    before: Vec<MaterialNode>,
    after: Vec<MaterialNode>,
}

impl Diff {
    pub(crate) fn new(graph: &Graph, layer: NodeId, edit: Edit) -> Result<Option<Self>, CoreError> {
        let dto = graph.material.as_ref().ok_or(CoreError::InvalidMaterial(
            "smart masks require a material graph",
        ))?;
        let owner = dto.node(layer).ok_or(CoreError::MissingNode(layer))?;
        if !supports_mask(owner) {
            return Err(CoreError::InvalidMaterial(
                "smart masks require a material or decal layer",
            ));
        }
        let mut before = Vec::new();
        if let Some(id) = mask_id(owner) {
            for id in branch(dto, id)? {
                before.push(dto.node(id).expect("branch node").clone());
            }
        }
        let stack_height = height(owner);
        let mut last_id = dto.graph.iter().map(|n| n.id.0).max().unwrap_or(0);
        let mut allocate = || {
            last_id = last_id
                .checked_add(1)
                .ok_or(CoreError::InvalidMaterial("material node IDs exhausted"))?;
            Ok::<_, CoreError>(NodeId(last_id))
        };
        let mask = match (edit, before.first()) {
            (Edit::Add, None) => {
                let source = if stack_height.is_some() {
                    MaskSource::Cavities
                } else {
                    MaskSource::Noise
                };
                let [low, high] = default_levels(source);
                MaterialNode {
                    id: allocate()?,
                    inputs: vec![],
                    params: P::SmartMask {
                        source,
                        detail: default_detail(),
                        invert: false,
                        low,
                        high,
                        breakup: 0.0,
                        noise_scale: 8,
                        seed: 1,
                    },
                }
            }
            (Edit::Remove, Some(_)) => {
                return Ok(Some(Self {
                    layer,
                    before,
                    after: vec![],
                }));
            }
            (Edit::Source(source), Some(old)) => {
                let mut mask = old.clone();
                let P::SmartMask {
                    source: prior,
                    low,
                    high,
                    ..
                } = &mut mask.params
                else {
                    return Err(invalid());
                };
                if *prior == source {
                    return Ok(None);
                }
                if [*low, *high] == default_levels(*prior) {
                    [*low, *high] = default_levels(source);
                }
                *prior = source;
                mask.inputs.clear();
                mask
            }
            (Edit::Add, Some(_)) => {
                return Err(CoreError::InvalidMaterial("layer already has a mask"));
            }
            (_, None) => return Err(CoreError::InvalidMaterial("layer has no mask")),
        };
        let P::SmartMask { source, .. } = mask.params else {
            return Err(invalid());
        };
        let mut after = vec![mask];
        if let Some(port) = source.input() {
            let mut input = stack_height.ok_or(CoreError::InvalidMaterial(
                "mask source requires stack height",
            ))?;
            let mut derive = |params, output| -> Result<(), CoreError> {
                let id = allocate()?;
                after.push(MaterialNode {
                    id,
                    params,
                    inputs: vec![InputEdge {
                        port: input.port.input_port().expect("height or normal"),
                        source: input,
                    }],
                });
                input = OutputRef {
                    node: id,
                    port: output,
                };
                Ok(())
            };
            match source {
                MaskSource::Edges | MaskSource::Cavities => {
                    derive(material::normal_from_height(true), OutputPort::Normal)?;
                    derive(material::curvature(), port)?;
                }
                MaskSource::AmbientOcclusion => derive(material::horizon_ao(), port)?,
                MaskSource::Height => {}
                MaskSource::Noise => unreachable!(),
            }
            after[0].inputs.push(InputEdge {
                port: port.input_port().unwrap_or(InputPort::Mask),
                source: input,
            });
        }
        Ok(Some(Self {
            layer,
            before,
            after,
        }))
    }

    pub(crate) fn apply(&self, graph: &Graph, redo: bool) -> Result<Graph, CoreError> {
        let mut dto = graph.material.clone().ok_or_else(invalid)?;
        let (remove, insert) = if redo {
            (&self.before, &self.after)
        } else {
            (&self.after, &self.before)
        };
        dto.graph.retain(|n| !remove.iter().any(|r| r.id == n.id));
        let layer = dto
            .graph
            .iter_mut()
            .find(|n| n.id == self.layer)
            .ok_or_else(invalid)?;
        layer.inputs.retain(|e| e.port != InputPort::Mask);
        if let Some(mask) = insert.first() {
            layer.inputs.push(InputEdge {
                port: InputPort::Mask,
                source: OutputRef {
                    node: mask.id,
                    port: OutputPort::Mask,
                },
            });
        }
        let fallback = OutputRef {
            node: layer.id,
            port: layer.primary_output(),
        };
        dto.graph.extend_from_slice(insert);
        if dto.node(dto.selected_output.node).is_none() {
            dto.selected_output = fallback;
        }
        Graph::try_from(dto)
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.before
            .iter()
            .chain(&self.after)
            .map(private_node_bytes)
            .sum()
    }
}

pub(crate) fn private_node_bytes(node: &MaterialNode) -> usize {
    size_of::<MaterialNode>()
        + std::mem::size_of_val(node.inputs.as_slice())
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
