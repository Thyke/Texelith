//! Layer-owned procedural mask branches. The last node in a non-noise branch
//! reads the owner's incoming height, even when named height moves up the stack.
use crate::{
    CoreError, Graph, InputEdge, InputPort, MaskSource, MaterialGraphDto, MaterialNode,
    MaterialNodeParams as P, NodeId, OutputPort, OutputRef, material,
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
            (Edit::Add, None) => MaterialNode {
                id: allocate()?,
                inputs: vec![],
                params: P::SmartMask {
                    source: if stack_height.is_some() {
                        MaskSource::Cavities
                    } else {
                        MaskSource::Noise
                    },
                    invert: false,
                    low: 0.2,
                    high: 0.6,
                    breakup: 0.0,
                    noise_scale: 8,
                    seed: 1,
                },
            },
            (Edit::Remove, Some(_)) => {
                return Ok(Some(Self {
                    layer,
                    before,
                    after: vec![],
                }));
            }
            (Edit::Source(source), Some(old)) => {
                let mut mask = old.clone();
                let P::SmartMask { source: prior, .. } = &mut mask.params else {
                    return Err(invalid());
                };
                if *prior == source {
                    return Ok(None);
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
