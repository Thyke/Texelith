//! Material-graph accessors on `Graph`.

use super::{
    InputPort, MaterialNode, MaterialNodeParams, MaterialOutputs, NormalConvention, OutputPort,
    OutputRef, invalid, legacy_output,
};
use crate::{CoreError, Extent, Graph, GraphDto, NodeId};

impl Graph {
    pub fn is_material(&self) -> bool {
        self.material.is_some()
    }

    /// Immutable material nodes sorted by stable ID, empty for a legacy graph.
    pub fn material_nodes(&self) -> &[MaterialNode] {
        self.material.as_ref().map_or(&[], |dto| &dto.graph)
    }

    pub fn material_node(&self, id: NodeId) -> Option<&MaterialNode> {
        self.material.as_ref()?.node(id)
    }

    /// Resolve the evaluated mask texture referenced by an authored layer ID.
    pub fn layer_mask_output(&self, layer: NodeId) -> Option<OutputRef> {
        self.material_node(layer)?
            .inputs
            .iter()
            .find(|edge| edge.port == InputPort::Mask)
            .map(|edge| edge.source)
    }

    pub fn material_outputs(&self) -> Option<&MaterialOutputs> {
        self.material.as_ref().map(|dto| &dto.outputs)
    }

    pub fn selected_output_ref(&self) -> OutputRef {
        self.material.as_ref().map_or_else(
            || OutputRef {
                node: self.selected_output(),
                port: legacy_output(
                    self.node(self.selected_output())
                        .expect("validated selection"),
                ),
            },
            |dto| dto.selected_output,
        )
    }

    pub fn topological_material_nodes(&self) -> Vec<&MaterialNode> {
        self.material.as_ref().map_or_else(Vec::new, |dto| {
            dto.topological_indices()
                .expect("validated graph")
                .into_iter()
                .map(|index| &dto.graph[index])
                .collect()
        })
    }

    pub fn material_output_extent(&self, output: OutputRef) -> Result<Extent, CoreError> {
        let dto = self
            .material
            .as_ref()
            .ok_or_else(|| invalid("requires a material graph"))?;
        dto.check_output(output)?;
        Ok(self.material_extent(dto.index(output.node)?))
    }

    pub fn output_normal_convention(
        &self,
        output: OutputRef,
    ) -> Result<Option<NormalConvention>, CoreError> {
        if let Some(dto) = &self.material {
            dto.check_output(output)?;
            if output.port != OutputPort::Normal {
                return Ok(None);
            }
            let mut node = dto.node(output.node).expect("checked output");
            // A passthrough retains its parent's convention. A material
            // blend canonicalizes both inputs and outputs OpenGL normals.
            while crate::layers::is_layer(node) {
                if matches!(node.params, MaterialNodeParams::GroupLayer { .. })
                    && !node.detail_passthrough(output.port)
                {
                    // A child that writes detail produces OpenGL. If every
                    // child aliases the entering detail, its convention survives.
                    let result = node
                        .inputs
                        .iter()
                        .find(|e| e.port == InputPort::LayerChannel(output.port))
                        .expect("checked group result");
                    node = dto.node(result.source.node).expect("validated input");
                    continue;
                }
                if !node.detail_passthrough(output.port) {
                    return Ok(Some(NormalConvention::OpenGl));
                }
                let below = node
                    .inputs
                    .iter()
                    .find(|edge| Some(edge.port) == output.port.stack_input())
                    .expect("checked layer output");
                node = dto.node(below.source.node).expect("validated input");
            }
            return Ok(node.params.normal_convention());
        }
        let node = self
            .node(output.node)
            .ok_or(CoreError::MissingNode(output.node))?;
        if legacy_output(node) != output.port {
            return Err(invalid("invalid legacy output port"));
        }
        Ok((output.port == OutputPort::Normal).then_some(NormalConvention::OpenGl))
    }

    /// Fallible schema-1 adapter for callers that may receive either graph kind.
    pub fn legacy_dto(&self) -> Result<GraphDto, CoreError> {
        GraphDto::try_from(self.clone())
    }
}
