//! Layer and mask edits: arrangement, layer diffs, authored mask items and material installs.

use super::Session;
use super::history::{Arrangement, Gesture, HistoryDiff};
use super::import::ImportPurpose;
use crate::document::LayerDiff;
use crate::{
    CommandError, CommandRequest, CoreError, EvaluationSnapshot, GestureId, Graph, LayerId,
    MaterialDocument, MaterialNodeParams, NodeId, ParameterAddress, ParameterValue,
};

impl Session {
    /// Keep the document's selection with the compiled graph's.
    pub(super) fn sync_selection(&mut self) {
        if let (Some(material), Some(document)) = (&mut self.material, &self.document) {
            material.base.selected_output = document.graph.selected_output_ref();
        }
    }

    pub(super) fn insert_above_selection(
        &mut self,
        mut layer: crate::Layer,
    ) -> Result<(), CommandError> {
        // A masked add (A-1) installs its mask with the layer, in the same step.
        let waiting = match (&self.layer_mask, &self.pending_import) {
            (Some(super::LayerMask { token: None, .. }), _) => true,
            (
                Some(super::LayerMask {
                    token: Some(token), ..
                }),
                Some((pending, _)),
            ) => token == pending,
            _ => false,
        };
        if waiting
            && matches!(layer.kind, crate::LayerKind::Material { .. })
            && let Some(super::LayerMask { mut mask, name, .. }) = self.layer_mask.take()
        {
            let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
            mask.prepare_preset_after(doc.max_id().max(layer.max_id()), layer.extent)?;
            layer.mask = Some(*mask);
            if name.is_some() {
                layer.name = name;
            }
            // The mask alone decides where a masked layer shows. A masked
            // solid colours the surface and keeps the relief below it.
            if let crate::LayerKind::Material {
                height_blend,
                source,
            } = &mut layer.kind
            {
                height_blend.enabled = false;
                if matches!(source, crate::SurfaceSource::Solid(_))
                    && layer.channels.enabled.iter().all(|e| *e)
                {
                    for port in [
                        crate::OutputPort::Height,
                        crate::OutputPort::Normal,
                        crate::OutputPort::Ao,
                    ] {
                        if let Some(i) = crate::LayerChannels::CHANNELS
                            .iter()
                            .position(|p| *p == port)
                        {
                            layer.channels.enabled[i] = false;
                        }
                    }
                }
            }
        }
        let layers = &self
            .material
            .as_ref()
            .ok_or(CommandError::NoDocument)?
            .layers;
        let (parent, index) = self
            .view
            .selected_layer
            .and_then(|id| layers.location(id).ok())
            .map_or((None, layers.layers.len()), |(parent, i)| (parent, i + 1));
        let id = layer.id.node();
        if parent.is_some() {
            let mut next = layers.clone();
            next.level_mut(parent)?.insert(index, layer);
            self.record_arrangement(next, Some(id))?;
        } else {
            self.edit_layer(LayerDiff {
                from: None,
                to: Some(index),
                layer,
                changed: None,
            })?;
            self.view.selected_layer = Some(id);
        }
        Ok(())
    }

    pub(super) fn restructure(&mut self, request: &CommandRequest) -> Result<bool, CommandError> {
        let graph = &self.require_document()?.graph;
        let material = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let layers = crate::document::restructure(material, graph, request)?;
        let selected = self
            .view
            .selected_layer
            .filter(|id| layers.layer(LayerId(id.0)).is_some());
        self.record_arrangement(layers, selected)
    }

    pub(super) fn record_arrangement(
        &mut self,
        layers: crate::LayerDoc,
        selected: Option<NodeId>,
    ) -> Result<bool, CommandError> {
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        if doc.layers == layers {
            return Ok(false);
        }
        let graph = self
            .require_document()?
            .graph
            .material
            .as_ref()
            .expect("material graph");
        let compiled = doc.compile_layers(&layers)?;
        let output = crate::document::reselect(graph, &doc.base, &doc.layers.ids(), &compiled);
        let mut export = self.export_settings.clone();
        if let Some(plan) = &mut export {
            crate::document::rebind_export(plan, &graph.outputs, &compiled)?;
        }
        // Only store the changed span. A clip toggle on a layer need not
        // retain the paint strokes or private images of unrelated siblings.
        let old = &doc.layers.layers;
        let new = layers.layers;
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suffix = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let before = Arrangement {
            layers: old[start..old.len() - suffix].to_vec(),
            output: graph.selected_output,
            selected: self.view.selected_layer,
            export: self.export_settings.clone(),
        };
        let end = new.len() - suffix;
        let after = Arrangement {
            layers: new.into_iter().skip(start).take(end - start).collect(),
            output,
            selected,
            export,
        };
        let diff = HistoryDiff::Arrangement {
            start,
            before: Box::new(before),
            after: Box::new(after),
        };
        self.change_diff(&diff, true)?;
        self.commit_diff(diff);
        Ok(true)
    }

    pub(super) fn edit_layer(&mut self, diff: LayerDiff) -> Result<bool, CommandError> {
        if self.stroke.is_some() || self.gesture.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        if diff.from == diff.to && diff.changed.is_none() {
            return Ok(false);
        }
        let diff = HistoryDiff::Layer(Box::new(diff));
        self.change_diff(&diff, true)?;
        self.commit_diff(diff);
        Ok(true)
    }

    pub(super) fn edit_mask_item(
        &mut self,
        node: NodeId,
        edit: crate::MaskItemEdit,
    ) -> Result<bool, CommandError> {
        use crate::MaskItemEdit as E;
        if self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        let material = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let index = material
            .layers
            .position(LayerId(node.0))
            .ok_or(CoreError::MissingNode(node))?;
        let layer = material.layers.at(index);
        let mut diff = LayerDiff {
            from: Some(index),
            to: Some(index),
            layer: layer.clone(),
            changed: None,
        };
        match (edit.clone(), &self.gesture) {
            (E::BeginGesture { id, gesture }, None) => {
                if !layer
                    .mask
                    .as_ref()
                    .is_some_and(|s| s.items.iter().any(|i| i.id == id))
                {
                    return Err(CoreError::InvalidMaterial("unknown mask item").into());
                }
                self.gesture = Some(Gesture {
                    id: gesture,
                    grouped: false,
                    diffs: vec![],
                    item: Some((Some(id), Box::new(diff))),
                });
                return Ok(false);
            }
            (
                E::Set {
                    id,
                    gesture: Some(token),
                    ..
                },
                Some(g),
            ) if token == g.id
                && g.item
                    .as_ref()
                    .is_some_and(|(i, d)| *i == Some(id) && d.id().node() == node) => {}
            (_, Some(_)) => return Err(CommandError::GestureAlreadyActive),
            (
                E::Set {
                    gesture: Some(token),
                    ..
                },
                None,
            ) => return Err(CommandError::StaleGesture(token)),
            _ => {}
        }
        let Some(changed) = crate::document::edit_item(material, node, edit)? else {
            return Ok(false);
        };
        diff.changed = Some(Box::new(changed));
        self.apply_mask_diff(diff)
    }

    pub(super) fn authored_mask_owner(&self, node: NodeId) -> Option<usize> {
        let material = self.material.as_ref()?;
        let graph = &self.document.as_ref()?.graph;
        material.layers.walk().position(|layer| {
            layer.mask.as_ref().is_some_and(|s| {
                (node == s.output.id
                    || s.items
                        .iter()
                        .flat_map(|i| &i.derived)
                        .any(|n| n.id == node))
                    && graph.material_node(s.output.id).is_some_and(|n| {
                        matches!(
                            n.params,
                            MaterialNodeParams::SmartMask {
                                document: Some(_),
                                ..
                            } | MaterialNodeParams::MaskStage { .. }
                        )
                    })
            })
        })
    }

    pub(super) fn edit_authored_mask_parameter(
        &mut self,
        address: ParameterAddress,
        value: ParameterValue,
        gesture: Option<GestureId>,
    ) -> Result<bool, CommandError> {
        if self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        self.ensure_unlocked(address.node)?;
        let index = match (&self.gesture, gesture) {
            (Some(g), Some(token))
                if g.id == token
                    && matches!(g.item, Some((None, _)))
                    && g.diffs[0].address.node == address.node
                    && (g.grouped || g.diffs[0].address == address) =>
            {
                g.item.as_ref().and_then(|(_, d)| d.from)
            }
            (None, None) => self.authored_mask_owner(address.node),
            (None, Some(token)) => return Err(CommandError::StaleGesture(token)),
            _ => return Err(CommandError::GestureAlreadyActive),
        }
        .ok_or(CoreError::MissingNode(address.node))?;
        if self.parameter(address)? == value {
            return Ok(false);
        }
        let layer = self.material.as_ref().expect("mask owner").layers.at(index);
        let changed =
            crate::document::edit_stack_parameter(layer, address.node, address.parameter, value)?;
        self.apply_mask_diff(LayerDiff {
            from: Some(index),
            to: Some(index),
            layer: layer.clone(),
            changed: Some(Box::new(changed)),
        })
    }

    fn apply_mask_diff(&mut self, diff: LayerDiff) -> Result<bool, CommandError> {
        self.change_layers(&diff, true)?;
        if let Some((_, pending)) = self.gesture.as_mut().and_then(|g| g.item.as_mut()) {
            pending.changed = diff.changed;
        } else {
            self.commit_diff(HistoryDiff::Layer(Box::new(diff)));
        }
        Ok(true)
    }

    /// Apply a structural edit to the document and recompile. Named export
    /// bindings and the selected output follow the stack; nothing changes on
    /// error.
    pub(super) fn change_layers(
        &mut self,
        diff: &LayerDiff,
        redo: bool,
    ) -> Result<(), CommandError> {
        let generation = self.next_generation()?;
        let material = self
            .material
            .as_mut()
            .ok_or(CoreError::InvalidMaterial("layers require a material"))?;
        let before = self
            .document
            .as_ref()
            .and_then(|d| d.graph.material.as_ref())
            .expect("material document");
        let stack = material.layers.ids();
        diff.apply(&mut material.layers, redo)?;
        let mut settings = self.export_settings.clone();
        let compiled = (|| {
            let mut dto = material.compile()?;
            dto.selected_output = if diff.in_place() {
                // A mask edit keeps the selection unless its node disappears.
                let layer = dto.node(diff.id().node()).expect("compiled layer");
                let fallback = crate::OutputRef {
                    node: layer.id,
                    port: layer.primary_output(),
                };
                Some(dto.selected_output)
                    .filter(|s| dto.node(s.node).is_some())
                    .unwrap_or(fallback)
            } else {
                crate::document::reselect(before, &material.base, &stack, &dto)
            };
            if let Some(plan) = &mut settings {
                crate::document::rebind_export(plan, &before.outputs, &dto)?;
            }
            Graph::try_from(dto)
        })();
        let graph = match compiled {
            Ok(graph) => graph,
            Err(error) => {
                diff.apply(&mut material.layers, !redo)
                    .expect("revert a validated layer edit");
                return Err(error.into());
            }
        };
        material.base.selected_output = graph.selected_output_ref();
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.export_settings = settings;
        if diff.removes(redo) {
            let id = diff.id().node();
            if self.view.selected_layer == Some(id) {
                self.view.selected_layer = None;
            }
            if matches!(self.pending_import, Some((_, ImportPurpose::Layer { replace: Some(target), .. } | ImportPurpose::Map { node: target, .. } | ImportPurpose::Update { node: target, .. })) if target == id)
            {
                self.pending_import = None;
            }
        }
        Ok(())
    }

    /// Compile and install a changed document; nothing changes on error.
    pub(super) fn install_material(
        &mut self,
        material: MaterialDocument,
    ) -> Result<(), CommandError> {
        let graph = Graph::try_from(material.compile()?)?;
        let generation = self.next_generation()?;
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.material = Some(material);
        Ok(())
    }
}
