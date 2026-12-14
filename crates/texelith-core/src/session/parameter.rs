//! Parameter reads and writes, including the history capture of each change.

use super::Session;
use super::history::restore_address;
use crate::{
    CommandError, Graph, LayerKind, MaterialNodeParams, NodeId, ParameterAddress, ParameterValue,
};

impl Session {
    pub(super) fn parameter(
        &self,
        address: ParameterAddress,
    ) -> Result<ParameterValue, CommandError> {
        let document = self.document.as_ref().ok_or(CommandError::NoDocument)?;
        Ok(document
            .graph
            .parameter_value(address.node, address.parameter)?)
    }

    // All fallible work precedes mutation. Callers can then update history without
    // cloning growing stacks on each slider value or undo operation.
    // An enable switch and its value edit the same Option<f32>. Capture both
    // states so undoing a disable restores the exact previous channel value.
    pub(super) fn history_parameter(
        &self,
        mut address: ParameterAddress,
    ) -> Result<ParameterValue, CommandError> {
        if let Some((enabled, scalar)) = address.parameter.decal_channel_ids() {
            address.parameter = enabled;
            if self.parameter(address)? == ParameterValue::Bool(false) {
                return Ok(ParameterValue::Bool(false));
            }
            address.parameter = scalar;
        }
        self.parameter(address)
    }

    pub(super) fn restore_parameter(
        &mut self,
        address: ParameterAddress,
        value: ParameterValue,
    ) -> Result<bool, CommandError> {
        self.change_parameter(restore_address(address, &value), value)
    }

    pub(super) fn change_parameter(
        &mut self,
        address: ParameterAddress,
        value: ParameterValue,
    ) -> Result<bool, CommandError> {
        let value = match (address.parameter, value) {
            (crate::ParameterId::DecalRotation, ParameterValue::Float(angle)) => {
                ParameterValue::Float(crate::material::normalized_rotation(angle))
            }
            (_, value) => value,
        };
        let editing_channel_value = matches!(value, ParameterValue::Float(_))
            && address
                .parameter
                .decal_channel_ids()
                .is_some_and(|(_, scalar)| scalar == address.parameter);
        let before = if editing_channel_value {
            self.history_parameter(address)?
        } else {
            self.parameter(address)?
        };
        if before == value {
            return Ok(false);
        }
        let generation = self.next_generation()?;
        if self.material.is_some() {
            self.write_material_parameter(address, value)?;
        } else {
            let document = self.document.as_mut().ok_or(CommandError::NoDocument)?;
            document
                .graph
                .set_parameter(address.node, address.parameter, value)?;
        }
        self.document.as_mut().expect("edited document").generation = generation;
        Ok(true)
    }

    /// Write a validated parameter into its document slot and patch the compiled
    /// node in place. Returns the previous parameters of every changed node.
    pub(super) fn write_material_parameter(
        &mut self,
        address: ParameterAddress,
        value: ParameterValue,
    ) -> Result<Vec<(NodeId, MaterialNodeParams)>, CommandError> {
        let material = self.material.as_mut().expect("material document");
        let graph = &mut self
            .document
            .as_mut()
            .ok_or(CommandError::NoDocument)?
            .graph;
        let updates = crate::document::parameter_updates(
            material,
            graph,
            address.node,
            address.parameter,
            value,
        )?;
        let mut previous = Vec::with_capacity(updates.len());
        for (node, mut params) in updates {
            if let MaterialNodeParams::MaterialLayer {
                placement,
                box_maps,
                ..
            } = &mut params
                && !placement.projection.is_uv()
            {
                *box_maps = material.model.as_ref().map(crate::ModelBinding::map_key);
            }
            let old = graph
                .material_node(node)
                .expect("updated node")
                .params
                .clone();
            let writes_detail = |params: &MaterialNodeParams| match params {
                MaterialNodeParams::GroupLayer {
                    visible, opacity, ..
                } => *visible && *opacity > 0.0,
                MaterialNodeParams::MaterialLayer {
                    visible,
                    opacity,
                    full_coverage,
                    ..
                } => *visible && (*full_coverage || *opacity > 0.0),
                _ => false,
            };
            let imported_detail = |params: &MaterialNodeParams| match params {
                MaterialNodeParams::MaterialLayer {
                    surface: crate::SurfaceBinding::Imported { normal, ao, .. },
                    channels,
                    ..
                } => [
                    normal.is_some() && channels.contributes(crate::OutputPort::Normal),
                    ao.is_some() && channels.contributes(crate::OutputPort::Ao),
                ],
                _ => [false; 2],
            };
            let detail = imported_detail(&params);
            if imported_detail(&old) != detail
                || (writes_detail(&old) != writes_detail(&params)
                    && (detail.contains(&true)
                        || material
                            .layers
                            .layers
                            .iter()
                            .any(|l| matches!(l.kind, LayerKind::Group { .. }))))
            {
                // Crossing zero may add or remove a final normal/AO detail edge.
                let mut candidate = material.clone();
                crate::document::write(&mut candidate, node, params)?;
                *graph = Graph::try_from(candidate.compile()?)?;
                *material = candidate;
            } else {
                crate::document::write(material, node, params.clone())?;
                graph.set_material_params(node, params)?;
            }
            previous.push((node, old));
        }
        Ok(previous)
    }

    /// Undo `write_material_parameter` results, newest first.
    pub(super) fn restore_material_params(&mut self, previous: Vec<(NodeId, MaterialNodeParams)>) {
        let material = self.material.as_mut().expect("material document");
        for (node, params) in previous.into_iter().rev() {
            crate::document::write(material, node, params).expect("restored node");
        }
        // A failed multi-parameter replay can also have changed the final detail edges.
        self.document.as_mut().expect("material document").graph =
            Graph::try_from(material.compile().expect("restored document"))
                .expect("restored graph");
    }
}
