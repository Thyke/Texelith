//! The schema-2 material graph DTO and its conversions to and from `Graph`.

use super::{
    Boundary, InputEdge, InputPort, MATERIAL_GRAPH_SCHEMA_VERSION, MAX_MATERIAL_NODES, MaskSource,
    MaterialNode, MaterialNodeParams, MaterialOutputs, NormalConvention, NormalFilter, OutputPort,
    OutputRef, invalid, normalized_rotation,
};
use crate::{CoreError, Extent, Graph, GraphDto, Node, NodeId, NodeParams};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialGraphDto {
    pub schema_version: u32,
    pub graph: Vec<MaterialNode>,
    pub outputs: MaterialOutputs,
    pub selected_output: OutputRef,
}

impl MaterialGraphDto {
    pub(crate) fn node(&self, id: NodeId) -> Option<&MaterialNode> {
        self.index(id).ok().map(|index| &self.graph[index])
    }

    /// Live and compiled graphs are sorted by ID; an untrusted DTO may not be.
    pub(super) fn index(&self, id: NodeId) -> Result<usize, CoreError> {
        self.graph
            .binary_search_by_key(&id, |node| node.id)
            .ok()
            .or_else(|| self.graph.iter().position(|node| node.id == id))
            .ok_or(CoreError::MissingNode(id))
    }

    pub(super) fn check_output(&self, output: OutputRef) -> Result<(), CoreError> {
        let node = self
            .node(output.node)
            .ok_or(CoreError::MissingNode(output.node))?;
        if !node.has_output(output.port) {
            return Err(invalid("node does not provide the referenced output port"));
        }
        Ok(())
    }

    pub(super) fn topological_indices(&self) -> Result<Vec<usize>, CoreError> {
        // Kahn traversal covers disconnected branches and avoids recursive stacks.
        let mut pending: Vec<_> = self.graph.iter().map(|node| node.inputs.len()).collect();
        let mut consumers = vec![Vec::new(); self.graph.len()];
        for (index, node) in self.graph.iter().enumerate() {
            for input in &node.inputs {
                consumers[self.index(input.source.node)?].push(index);
            }
        }
        let mut ready: Vec<_> = pending
            .iter()
            .enumerate()
            .filter_map(|(index, count)| (*count == 0).then_some(index))
            .collect();
        let mut ordered = Vec::with_capacity(self.graph.len());
        while let Some(index) = ready.pop() {
            ordered.push(index);
            for consumer in &consumers[index] {
                pending[*consumer] -= 1;
                if pending[*consumer] == 0 {
                    ready.push(*consumer);
                }
            }
        }
        if ordered.len() != self.graph.len() {
            let index = pending
                .iter()
                .position(|count| *count != 0)
                .expect("unvisited cycle");
            return Err(CoreError::Cycle(self.graph[index].id));
        }
        Ok(ordered)
    }

    pub(crate) fn extents(&self) -> Result<Vec<Extent>, CoreError> {
        let mut extents = vec![None; self.graph.len()];
        for index in self.topological_indices()? {
            let node = &self.graph[index];
            let mut extent = node.params.source_extent();
            // Procedural noise has no parent. Its tile size belongs to the layer.
            if matches!(
                node.params,
                MaterialNodeParams::SmartMask {
                    source: MaskSource::Noise,
                    ..
                }
            ) {
                extent = self
                    .graph
                    .iter()
                    .find(|owner| crate::layers::mask_id(owner) == Some(node.id))
                    .and_then(|owner| owner.params.source_extent());
            }
            for input in &node.inputs {
                if matches!(
                    input.port,
                    InputPort::DecalImage | InputPort::LayerChannel(_)
                ) {
                    continue;
                }
                let parent =
                    extents[self.index(input.source.node)?].expect("parent before consumer");
                if extent.is_some_and(|value| value != parent) {
                    return Err(invalid(
                        "material input extents must match; resizing is explicit",
                    ));
                }
                extent = Some(parent);
            }
            extents[index] = Some(extent.ok_or_else(|| invalid("node has no extent"))?);
        }
        Ok(extents
            .into_iter()
            .map(|extent| extent.expect("all nodes visited"))
            .collect())
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        self.checked().map(|_| ())
    }

    /// Validate and split into the base material and layer document.
    pub(crate) fn checked(&self) -> Result<(Self, crate::LayerDoc), CoreError> {
        if self.schema_version != MATERIAL_GRAPH_SCHEMA_VERSION {
            return Err(CoreError::UnknownSchema(self.schema_version));
        }
        if self.graph.is_empty() || self.graph.len() > MAX_MATERIAL_NODES {
            return Err(crate::document::node_limit());
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut brush_points = 0;
        let mut paint_points = 0;
        for node in &self.graph {
            if !ids.insert(node.id) {
                return Err(CoreError::DuplicateNode(node.id));
            }
            node.validate()?;
            if let MaterialNodeParams::PaintLayer { strokes, .. } = &node.params {
                paint_points += strokes
                    .iter()
                    .map(|s| s.stroke.point_count())
                    .sum::<usize>();
                if paint_points > crate::MAX_PAINT_LAYER_POINTS {
                    return Err(invalid("graph paint layer point limit exceeded"));
                }
            }
            if let MaterialNodeParams::PaintMask { strokes, .. } = &node.params {
                brush_points += strokes
                    .iter()
                    .map(crate::BrushStroke::point_count)
                    .sum::<usize>();
                if brush_points > crate::MAX_BRUSH_POINTS {
                    return Err(invalid("graph brush point limit exceeded"));
                }
            }
        }
        for node in &self.graph {
            for input in &node.inputs {
                self.check_output(input.source)?;
            }
        }
        if self.outputs.is_empty() {
            return Err(invalid("material graph requires named outputs"));
        }
        for (kind, output) in &self.outputs {
            self.check_output(*output)?;
            if *kind != output.port.map_kind() {
                return Err(invalid("named map does not match its output port"));
            }
        }
        self.check_output(self.selected_output)?;
        self.extents()?;
        crate::document::decompile(self)
    }
}

impl TryFrom<MaterialGraphDto> for Graph {
    type Error = CoreError;

    fn try_from(mut dto: MaterialGraphDto) -> Result<Self, Self::Error> {
        let (base, mut layers) = dto.checked()?;
        if layers.walk().any(|l| l.mask.is_some()) {
            layers.layers.iter_mut().for_each(crate::Layer::normalize);
            let maps = crate::document::model_map_key(&dto)?;
            return Ok(Self::from_material(crate::document::compile_with_model(
                &base, &layers, maps,
            )?));
        }
        for node in &mut dto.graph {
            if let MaterialNodeParams::DecalLayer { rotation, .. } = &mut node.params {
                *rotation = normalized_rotation(*rotation);
            }
        }
        dto.graph.sort_unstable_by_key(|node| node.id);
        Ok(Self::from_material(dto))
    }
}

pub(super) fn legacy_output(node: &Node) -> OutputPort {
    if matches!(node.params, NodeParams::NormalFromHeight { .. }) {
        OutputPort::Normal
    } else {
        OutputPort::Height
    }
}

impl From<Graph> for MaterialGraphDto {
    fn from(mut graph: Graph) -> Self {
        if let Some(dto) = graph.material.take() {
            return dto;
        }
        let selected_output = graph.selected_output_ref();
        let mut outputs = MaterialOutputs::new();
        for node in graph.topological_nodes() {
            let port = legacy_output(node);
            outputs.insert(
                port.map_kind(),
                OutputRef {
                    node: node.id,
                    port,
                },
            );
        }
        outputs.insert(selected_output.port.map_kind(), selected_output);
        let nodes = graph
            .nodes()
            .iter()
            .map(|node| {
                let params = match &node.params {
                    NodeParams::Source(source) => MaterialNodeParams::LegacySource(source.clone()),
                    NodeParams::Levels {
                        black,
                        white,
                        gamma,
                    } => MaterialNodeParams::Levels {
                        black: *black,
                        white: *white,
                        gamma: *gamma,
                        boundary: Boundary::Clamp,
                    },
                    NodeParams::Blur { sigma_source_px } => MaterialNodeParams::Blur {
                        sigma_source_px: *sigma_source_px,
                        boundary: Boundary::Clamp,
                    },
                    NodeParams::NormalFromHeight { strength } => {
                        MaterialNodeParams::NormalFromHeight {
                            strength: *strength,
                            filter: NormalFilter::Central,
                            scale_weights: vec![1.0],
                            boundary: Boundary::Clamp,
                            convention: NormalConvention::OpenGl,
                        }
                    }
                };
                MaterialNode {
                    id: node.id,
                    inputs: node
                        .input
                        .map(|parent| InputEdge {
                            port: InputPort::Height,
                            source: OutputRef {
                                node: parent,
                                port: OutputPort::Height,
                            },
                        })
                        .into_iter()
                        .collect(),
                    params,
                }
            })
            .collect();
        Self {
            schema_version: MATERIAL_GRAPH_SCHEMA_VERSION,
            graph: nodes,
            outputs,
            selected_output,
        }
    }
}

impl TryFrom<GraphDto> for MaterialGraphDto {
    type Error = CoreError;

    fn try_from(dto: GraphDto) -> Result<Self, Self::Error> {
        let migrated = Self::from(Graph::try_from(dto)?);
        migrated.validate()?;
        Ok(migrated)
    }
}
