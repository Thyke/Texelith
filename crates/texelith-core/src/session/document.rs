use super::{
    CommandError, CommandId, CommandOutcome, CommandRequest, CoreError, DispatchState, Effect,
    EvaluationSnapshot, Gesture, GestureId, Graph, HistoryDiff, ImportPurpose, LayerDiff,
    MaterialDocument, ParameterAddress, ParameterDiff, ParameterValue, Session, groups_parameters,
    history_address,
};

impl Session {
    fn set_model_binding(&mut self, binding: crate::ModelBinding) -> Result<bool, CommandError> {
        binding.validate()?;
        self.material.as_ref().ok_or(CommandError::NoDocument)?;
        if let Some(current) = self.model_binding() {
            if binding.extent != current.extent {
                return Err(CoreError::InvalidMaterial(
                    "model replacement cannot change resolution",
                )
                .into());
            }
        } else {
            let graph = &self.require_document()?.graph;
            let output = graph
                .material_outputs()
                .and_then(|outputs| outputs.values().next().copied())
                .ok_or(CommandError::NoDocument)?;
            if binding.extent != graph.material_output_extent(output)? {
                return Err(CoreError::InvalidMaterial(
                    "model binding must keep the material resolution",
                )
                .into());
            }
        }
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        if self.model_binding() == Some(&binding) {
            return Ok(false);
        }
        let preview = if self
            .model_binding()
            .is_some_and(|current| current.mesh == binding.mesh)
        {
            self.view.mesh.clone()
        } else {
            crate::PreviewMesh::Custom(crate::OpaqueLocator(binding.mesh.relative_path.clone()))
        };
        self.record_model_binding(Some(binding), preview)?;
        Ok(true)
    }

    pub(super) fn record_model_binding(
        &mut self,
        binding: Option<crate::ModelBinding>,
        preview: crate::PreviewMesh,
    ) -> Result<(), CommandError> {
        let before = super::ModelState {
            binding: self.model_binding().cloned(),
            intent: self.material_intent(),
            preview: self.view.mesh.clone(),
            export_size: self.export_settings.as_ref().map(|plan| plan.size),
            tiles: self.view.tiles,
            pom: self.view.pom,
        };
        let mut after = before.clone();
        if before.binding.is_none() {
            after.intent = crate::MaterialIntent::UvTexture;
            after.export_size = after.export_size.map(|_| crate::SizePolicy::Keep);
            after.tiles = Default::default();
            after.pom = Default::default();
        } else if binding.is_none() {
            after.intent = crate::MaterialIntent::Tileable;
        }
        after.binding = binding;
        after.preview = preview;
        self.apply_model_state(&after)?;
        self.commit_diff(HistoryDiff::ModelBinding {
            before: Box::new(before),
            after: Box::new(after),
        });
        Ok(())
    }

    pub(super) fn apply_model_state(
        &mut self,
        state: &super::ModelState,
    ) -> Result<(), CommandError> {
        let mut doc = self.material.clone().ok_or(CommandError::NoDocument)?;
        let changes_intent =
            doc.layers.intent != state.intent || doc.model.is_some() != state.binding.is_some();
        doc.layers.intent = state.intent;
        doc.model.clone_from(&state.binding);
        if changes_intent {
            self.install_material_intent(doc, state.export_size)?;
            self.view.tiles = state.tiles;
            self.view.pom = state.pom;
        } else {
            self.install_material(doc)?;
        }
        self.view.mesh.clone_from(&state.preview);
        Ok(())
    }

    pub(super) fn new_mix(
        &mut self,
        base: Option<crate::SolidValues>,
        extent: crate::Extent,
    ) -> Result<CommandOutcome, CommandError> {
        extent.validate()?;
        let long_side = extent.width.max(extent.height);
        let short_side = extent.width.min(extent.height);
        if !matches!(long_side, 1024 | 2048 | 4096)
            || ![1, 2, 4, 8].contains(&(long_side / short_side))
            || !long_side.is_multiple_of(short_side)
        {
            return Err(CoreError::InvalidMaterial("unsupported mix resolution").into());
        }
        let graph = crate::material::mix_material(base, extent)?;
        let outcome = self.install_import(graph, crate::WorkspaceMode::Mix)?;
        if base.is_none() {
            self.view.mesh = crate::PreviewMesh::Plane;
            self.view.camera = crate::Camera::for_preview(&self.view.mesh);
            self.view.mode = crate::ViewMode::ThreeD;
        }
        Ok(outcome)
    }

    pub(super) fn set_base_solid(
        &mut self,
        values: crate::SolidValues,
        gesture: Option<GestureId>,
    ) -> Result<CommandOutcome, CommandError> {
        let (node, _) = self
            .material
            .as_ref()
            .and_then(MaterialDocument::base_solid)
            .ok_or(CommandError::Disabled(CommandId::SetBaseSolid))?;
        self.dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: crate::ParameterId::BaseSolid,
            },
            value: ParameterValue::Solid(values),
            gesture,
        })
    }

    pub(super) fn dispatch_document(
        &mut self,
        request: CommandRequest,
        state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
            CommandRequest::SendToMix {} => {
                if !self.enabled(CommandId::SendToMix) {
                    return Err(CommandError::Disabled(CommandId::SendToMix));
                }
                state.effects.push(Effect::SendToMix);
                false
            }
            CommandRequest::NewModel { mesh, extent } => {
                extent.validate()?;
                self.pending_import = None;
                self.pending_project_open = None;
                self.pending_model = Some((mesh.clone(), extent));
                state.effects.push(Effect::LoadModel { mesh, extent });
                false
            }
            CommandRequest::NewFromImage { token, source } => {
                self.pending_model = None;
                self.pending_import = Some((token, ImportPurpose::Document));
                self.pending_project_open = None;
                state.effects.push(Effect::LoadImage { token, source });
                false
            }
            CommandRequest::SetModelBinding { binding } => self.set_model_binding(*binding)?,
            CommandRequest::SetParameter {
                address,
                ref value,
                gesture,
            } if self.authored_mask_owner(address.node).is_some()
                || self
                    .gesture
                    .as_ref()
                    .is_some_and(|g| matches!(g.item, Some((None, _)))) =>
            {
                self.edit_authored_mask_parameter(address, value.clone(), gesture)?
            }
            CommandRequest::SetParameter {
                address,
                value,
                gesture,
            } => {
                if let ParameterValue::Placement(placement) = &value
                    && !placement.projection.is_uv()
                    && self.model_binding().is_none()
                {
                    return Err(CoreError::InvalidMaterial(
                        "Box projection requires a Model document",
                    )
                    .into());
                }
                if self.stroke.is_some() || self.gesture.as_ref().is_some_and(|g| g.item.is_some())
                {
                    return Err(CommandError::GestureAlreadyActive);
                }
                if let (Some(active), Some(id)) = (&self.gesture, gesture)
                    && active.id == id
                    && active.grouped
                    && active.diffs[0].address.node != address.node
                {
                    return Err(CommandError::GestureAlreadyActive);
                }
                self.ensure_unlocked(address.node)?;
                match (&self.gesture, gesture) {
                    (Some(active), Some(id)) if active.id != id => {
                        return Err(CommandError::StaleGesture(id));
                    }
                    (None, Some(id)) => return Err(CommandError::StaleGesture(id)),
                    (Some(active), Some(_))
                        if !active.grouped && active.diffs[0].address != address =>
                    {
                        return Err(CommandError::GestureAlreadyActive);
                    }
                    (Some(_), None) => return Err(CommandError::GestureAlreadyActive),
                    _ => {}
                }
                let before = self.history_parameter(address)?;
                let changed = self.change_parameter(address, value)?;
                if changed {
                    let after = self.history_parameter(address)?;
                    if let Some(active) = &mut self.gesture {
                        let address = history_address(address);
                        if let Some(diff) =
                            active.diffs.iter_mut().find(|diff| diff.address == address)
                        {
                            diff.after = after;
                        } else {
                            active.diffs.push(ParameterDiff {
                                address,
                                before,
                                after,
                            });
                        }
                    } else {
                        self.commit_diff(ParameterDiff {
                            address,
                            before,
                            after,
                        });
                    }
                }
                changed
            }
            CommandRequest::BeginGesture { gesture, address } => {
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                self.ensure_unlocked(address.node)?;
                let value = self.history_parameter(address)?;
                let grouped =
                    groups_parameters(self.require_document()?.graph.material_node(address.node));
                let item = self.authored_mask_owner(address.node).map(|index| {
                    let layer = self
                        .material
                        .as_ref()
                        .expect("mask owner")
                        .layers
                        .at(index)
                        .clone();
                    (
                        None,
                        Box::new(LayerDiff {
                            from: Some(index),
                            to: Some(index),
                            layer,
                            changed: None,
                        }),
                    )
                });
                self.gesture = Some(Gesture {
                    id: gesture,
                    grouped,
                    item,
                    diffs: vec![ParameterDiff {
                        address: history_address(address),
                        before: value.clone(),
                        after: value,
                    }],
                });
                false
            }
            CommandRequest::CommitGesture { gesture } => {
                self.match_gesture(gesture)?;
                self.commit_gesture();
                false
            }
            CommandRequest::CancelGesture { gesture } => {
                let active = self.match_gesture(gesture)?;
                let changed = if active.changed() {
                    self.change_diff(&active.history_diff(), false)?
                } else {
                    false
                };
                self.gesture = None;
                changed
            }
            CommandRequest::Undo => {
                let (result, is_map, metadata_only) = self.replay(false)?;
                state.document_changed = (is_map || metadata_only) && result;
                state.preview_changed = is_map && result;
                result && !is_map && !metadata_only
            }
            CommandRequest::Redo => {
                let (result, is_map, metadata_only) = self.replay(true)?;
                state.document_changed = (is_map || metadata_only) && result;
                state.preview_changed = is_map && result;
                result && !is_map && !metadata_only
            }
            CommandRequest::SetMaterialIntent { intent } => {
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                let before = self
                    .material
                    .as_ref()
                    .ok_or(CommandError::NoDocument)?
                    .layers
                    .intent;
                if intent != before {
                    if self
                        .material
                        .as_ref()
                        .is_some_and(|doc| doc.model.is_some())
                    {
                        return Err(CommandError::Disabled(CommandId::SetMaterialIntent));
                    }
                    let diff = HistoryDiff::Intent {
                        before,
                        after: intent,
                        previous_size: self.export_settings.as_ref().map(|s| s.size),
                        previous_tiles: self.view.tiles,
                        previous_pom: self.view.pom,
                    };
                    self.change_diff(&diff, true)?;
                    self.commit_diff(diff);
                    true
                } else {
                    false
                }
            }
            CommandRequest::ConfigureMaterial {
                seamless,
                painted_mask,
            } => {
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                let before = &self.require_document()?.graph;
                let material = self.material.as_ref().ok_or(CoreError::InvalidMaterial(
                    "material configuration requires a material graph",
                ))?;
                let material = crate::document::configure(material, seamless, painted_mask)?;
                let after = Graph::try_from(material.compile()?)?;
                if *before != after {
                    let options = crate::material_options(before);
                    let generation = self.next_generation()?;
                    self.document = Some(EvaluationSnapshot {
                        generation,
                        graph: after,
                    });
                    self.material = Some(material);
                    self.commit_diff(HistoryDiff::MaterialOptions {
                        before: options,
                        after: (seamless, painted_mask),
                    });
                    true
                } else {
                    false
                }
            }
            _ => unreachable!("document command routed to the wrong handler"),
        })
    }
}
