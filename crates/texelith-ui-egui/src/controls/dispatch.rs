//! Command dispatch: UI actions become session commands and effects.
use super::*;

impl Controls {
    pub fn action(&mut self, action: UiAction) {
        if self.material_mode
            && matches!(
                action,
                UiAction::Request(CommandRequest::SetWorkspace {
                    mode: texelith_core::WorkspaceMode::Export
                })
            )
        {
            if self.session.has_document() {
                self.workspace.export_open = true;
            }
            return;
        }
        if matches!(
            action,
            UiAction::Request(CommandRequest::SetWorkspace { .. })
        ) {
            self.pending_tab = None;
        }
        if matches!(action, UiAction::Request(CommandRequest::NewMix { .. })) {
            self.activate_document(DocumentFamily::Mix);
        }
        if matches!(action, UiAction::Request(CommandRequest::NewModel { .. })) {
            self.activate_document(DocumentFamily::Mix);
        }
        if let UiAction::Request(CommandRequest::SetWorkspace { mode }) = &action
            && let Some(family) = Self::family_for_workspace(*mode)
            && self.material_mode
            && family != self.active
        {
            if self.input.pending.is_some() {
                return;
            }
            if self.document_busy() {
                self.pending_tab = Some(*mode);
                return;
            }
            self.activate_document(family);
            if self.session.view_state().workspace == *mode {
                return;
            }
        }
        if let UiAction::Request(CommandRequest::SetWorkspace { mode }) = &action
            && *mode != self.session.view_state().workspace
            && self.session.snapshot().is_some()
        {
            self.action(UiAction::FocusLost);
            self.set_paint_tool(None);
            self.inspectors.cancel_transients();
            self.workspace.inspector_open = Some(true);
        }
        if matches!(action, UiAction::Escape) {
            if self.session.history().active_gesture.is_none()
                && self.session.history().active_stroke.is_none()
                && self.inspectors.armed.is_none()
            {
                self.export.packing.open = false;
            }
            self.inspectors.cancel_transients();
        }
        let previous = self.adapter.clone();
        let active_address = previous.active_address();
        for request in self.adapter.handle(action) {
            // An armed masked add (A-1) wraps the next material layer add, so
            // the layer arrives with its mask in one undo step.
            let request = match request {
                CommandRequest::AddMaterialLayer { .. }
                | CommandRequest::AddMaterialSet { .. }
                | CommandRequest::AddMaterialSolid { .. }
                | CommandRequest::AddMaterialNoise { .. }
                | CommandRequest::AddMaterialLiquid { .. }
                | CommandRequest::AddAdjustLayer { .. }
                    if self.workspace.mix.masked_add.is_some() =>
                {
                    let mask = self.workspace.mix.masked_add.take().expect("armed mask");
                    self.workspace.mix.open_masked = true;
                    // A procedural fill is named after its generator; photos
                    // and sets keep their file names.
                    let name = matches!(
                        request,
                        CommandRequest::AddMaterialSolid { .. }
                            | CommandRequest::AddMaterialNoise { .. }
                            | CommandRequest::AddMaterialLiquid { .. }
                    )
                    .then(|| {
                        mask.generator
                            .map(|g| crate::workspace::labels::text(g.preset.key()))
                    })
                    .flatten();
                    CommandRequest::AddMaskedLayer {
                        add: Box::new(request),
                        mask,
                        name,
                    }
                }
                request => request,
            };
            let masked_add = matches!(request, CommandRequest::AddMaskedLayer { .. });
            let previous_layer = self.session.view_state().selected_layer;
            let entering_paint = matches!(
                request,
                CommandRequest::SetWorkspace {
                    mode: texelith_core::WorkspaceMode::Paint | texelith_core::WorkspaceMode::Mix
                }
            );
            if matches!(request, CommandRequest::BatchCancel {}) && self.batch.status.busy {
                self.batch.cancel_requested = true;
                continue;
            }
            let batch_command = matches!(
                request,
                CommandRequest::BatchStart {}
                    | CommandRequest::BatchCancel {}
                    | CommandRequest::BatchRetryFailed {}
            );
            let selecting_output = matches!(request, CommandRequest::SelectMap { .. })
                || matches!(request, CommandRequest::SelectOutput { output }
                    if self.mask_view.is_some_and(|(mask, _)| mask.node != output));
            let changes_mask_ownership = matches!(
                request,
                CommandRequest::RemoveMask { .. }
                    | CommandRequest::RemoveLayer { .. }
                    | CommandRequest::MoveLayer { .. }
                    | CommandRequest::MoveLayerTo(_)
                    | CommandRequest::GroupLayers { .. }
                    | CommandRequest::UngroupLayer { .. }
                    | CommandRequest::ConfigureMaterial { .. }
                    | CommandRequest::Undo
                    | CommandRequest::Redo
            );
            let new_mix = matches!(request, CommandRequest::NewMix { .. });
            let render = new_mix
                || matches!(&request, CommandRequest::LoadMaskPreset { files, .. } if files.is_empty())
                || matches!(&request, CommandRequest::InsertGroup { assets, .. } if assets.is_empty())
                || matches!(
                    request,
                    CommandRequest::BeginGesture { .. }
                        | CommandRequest::SetParameter { .. }
                        | CommandRequest::SetBaseSolid { .. }
                        | CommandRequest::CommitGesture { .. }
                        | CommandRequest::CancelGesture { .. }
                        | CommandRequest::Undo
                        | CommandRequest::Redo
                        | CommandRequest::SelectOutput { .. }
                        | CommandRequest::SelectMap { .. }
                        | CommandRequest::ConfigureMaterial { .. }
                        | CommandRequest::SetMaterialIntent { .. }
                        | CommandRequest::AddPaintLayer {}
                        | CommandRequest::AddMaterialSolid { .. }
                        | CommandRequest::AddAdjustLayer { .. }
                        | CommandRequest::AddMaskedLayer { .. }
                        | CommandRequest::AddMaterialNoise { .. }
                        | CommandRequest::AddMaterialLiquid { .. }
                        | CommandRequest::AddMask { .. }
                        | CommandRequest::RemoveMask { .. }
                        | CommandRequest::SetMaskSource { .. }
                        | CommandRequest::EditMaskItem { .. }
                        | CommandRequest::RemoveLayer { .. }
                        | CommandRequest::DuplicateLayer { .. }
                        | CommandRequest::MoveLayer { .. }
                        | CommandRequest::MoveLayerTo(_)
                        | CommandRequest::GroupLayers { .. }
                        | CommandRequest::UngroupLayer { .. }
                        | CommandRequest::SetClip { .. }
                        | CommandRequest::BeginPaintStroke { .. }
                        | CommandRequest::BeginProjectedStroke { .. }
                        | CommandRequest::BeginStroke { .. }
                        | CommandRequest::AppendStroke { .. }
                        | CommandRequest::CommitStroke { .. }
                        | CommandRequest::CancelStroke { .. }
                );
            let model_history = matches!(
                request,
                CommandRequest::Undo | CommandRequest::Redo | CommandRequest::SetMesh { .. }
            );
            let previous_model = model_history
                .then(|| self.session.model_binding().cloned())
                .flatten();
            let capture_a = matches!(request, CommandRequest::CaptureA {});
            let fit_camera = new_mix
                || matches!(&request, CommandRequest::SetMesh { mesh }
                    if *mesh != self.session.view_state().mesh);
            let set_camera = matches!(request, CommandRequest::SetCamera { .. });
            match self.session.dispatch(request) {
                Ok(outcome) if outcome.effects.as_slice() == [Effect::SendToMix] => {
                    self.save_mix_copy();
                }
                Ok(outcome) => {
                    if new_mix {
                        self.cancel_project_open();
                        self.new_project_document();
                        self.cancel_library_bakes();
                        self.path.clear();
                        self.batch.interactive_import = None;
                        self.reset_viewport_inspection();
                        self.workspace.clear_thumbnails();
                        self.workspace.inspector_open = Some(true);
                        self.workspace.export_maps = None;
                        self.export.packing.draft = None;
                        self.preview.compare_enabled = false;
                        self.inspectors.cancel_transients();
                        self.inspectors.paint_tool = None;
                        self.suppressed_slider = active_address;
                        self.import_interrupted_drag = active_address.is_some();
                        self.diagnostic = false;
                    }
                    if model_history && previous_model.as_ref() != self.session.model_binding() {
                        let binding = self.session.model_binding().cloned();
                        let mesh_changed = previous_model.as_ref().map(|model| &model.mesh)
                            != binding.as_ref().map(|model| &model.mesh);
                        if let Some(before) = previous_model {
                            self.projects.remember_model(before);
                        }
                        self.projects.restore_model(binding.as_ref());
                        if mesh_changed {
                            self.workspace.mix.model.refresh_geometry();
                            self.preview.fit_pending = true;
                        }
                        if binding.is_none() {
                            self.set_paint_tool(None);
                        }
                        self.render_revision += 1;
                    }
                    self.preview.fit_pending =
                        !set_camera && (self.preview.fit_pending || fit_camera);
                    self.batch.dirty |= batch_command;
                    if capture_a {
                        self.preview.compare_enabled = true;
                    }
                    for effect in outcome.effects {
                        match &effect {
                            Effect::LoadImage { token, source }
                            | Effect::LoadLayerPhoto { token, source }
                            | Effect::LoadDecalImage { token, source } => {
                                self.batch.interactive_import = Some(*token);
                                let path = self.paths.get(&source.0).cloned();
                                self.remember_project_source(*token, path);
                            }
                            Effect::LoadMaterialSet { token, .. }
                            | Effect::LoadGroupAssets { token, .. }
                            | Effect::LoadMaterialMap { token, .. } => {
                                self.batch.interactive_import = Some(*token);
                                self.remember_project_source(*token, None);
                            }
                            _ => {}
                        }
                        if matches!(effect, Effect::Export { .. }) {
                            self.exports
                                .native_options
                                .push_back(self.export.options.clone());
                        }
                        if let Some(effect) = self.route_project_effect(effect) {
                            self.effects.push(effect);
                        }
                    }
                    self.messages.command.clear();
                    self.sync_adapter();
                    let layer_changed = previous_layer != self.session.view_state().selected_layer;
                    if layer_changed || entering_paint {
                        if self.selected_decal() {
                            self.set_paint_tool(Some(crate::inspectors::PaintTool::Transform));
                        } else if self
                            .inspectors
                            .paint_tool
                            .is_some_and(|tool| !self.paint_tool_enabled(tool))
                        {
                            self.set_paint_tool(None);
                        }
                    }
                    if render {
                        self.render_revision = self
                            .render_revision
                            .checked_add(1)
                            .expect("render revision exhausted");
                        self.render_quality = if self.session.history().active_gesture.is_some()
                            || self.session.history().active_stroke.is_some()
                        {
                            texelith_gpu::Quality::Proxy
                        } else {
                            texelith_gpu::Quality::Full
                        };
                    }
                    if active_address.is_some() && self.adapter.active_address().is_none() {
                        // A command can end the transaction while egui still owns
                        // the pointer. Ignore that slider through its release frame.
                        self.suppressed_slider = active_address;
                    }
                    if selecting_output {
                        self.mask_view = None;
                        self.blend_view = None;
                    } else if layer_changed || changes_mask_ownership {
                        self.restore_map_if_mask_view_ended();
                    }
                    self.sync_blend_view();
                }
                Err(error) => {
                    self.messages.command = error.to_string();
                    self.adapter = previous.clone();
                    if masked_add {
                        self.workspace.mix.open_masked = false;
                    }
                }
            }
        }
    }

    pub(super) fn invoke(&mut self, id: CommandId, origin: ActionOrigin) {
        if self.material_mode {
            match id {
                CommandId::SetMaterialIntent => {
                    let intent = match self.session.material_intent() {
                        texelith_core::MaterialIntent::Tileable => {
                            texelith_core::MaterialIntent::UvTexture
                        }
                        texelith_core::MaterialIntent::UvTexture => {
                            texelith_core::MaterialIntent::Tileable
                        }
                    };
                    self.action(UiAction::Request(CommandRequest::SetMaterialIntent {
                        intent,
                    }));
                    return;
                }
                CommandId::ConfigureMaterial => {
                    if let Some(snapshot) = self.session.snapshot() {
                        let (seamless, painted_mask) = crate::material_ui::options(&snapshot.graph);
                        self.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                            seamless: !seamless,
                            painted_mask,
                        }));
                    }
                    return;
                }
                CommandId::InspectSeams => {
                    self.action(UiAction::Request(CommandRequest::InspectSeams {
                        enabled: !self.heatmap,
                    }));
                    return;
                }
                CommandId::SelectMap => {
                    if let Some(snapshot) = self.session.snapshot() {
                        let selected = snapshot.graph.selected_output_ref().port.map_kind();
                        let index = crate::material_ui::MAPS
                            .iter()
                            .position(|map| *map == selected)
                            .unwrap_or(0);
                        if let Some(map) = (1..=7)
                            .map(|offset| crate::material_ui::MAPS[(index + offset) % 7])
                            .find(|map| crate::material_ui::supported(&snapshot, *map))
                        {
                            self.action(UiAction::Request(CommandRequest::SelectMap { map }));
                        }
                    }
                    return;
                }
                _ => {}
            }
        }
        match id {
            CommandId::SaveExportPreset => {
                self.workspace.inspector_open = Some(true);
                if let Err(error) = self.open_packing_editor() {
                    self.export.packing.feedback = error;
                }
                self.export.packing.focus_name = true;
            }
            CommandId::RequestExport => {
                self.confirm_material_export();
            }
            CommandId::CancelExport => self.cancel_material_export(),
            CommandId::OpenProject => {
                self.input_action(crate::input_locale::InputAction::OpenProject)
            }
            CommandId::SaveProject => self.project_save_intent(false),
            CommandId::SaveProjectAs => self.project_save_intent(true),
            CommandId::NewMix => self.input_action(crate::input_locale::InputAction::NewMix),
            CommandId::NewModel => {
                self.action(UiAction::Request(CommandRequest::SetWorkspace {
                    mode: texelith_core::WorkspaceMode::Mix,
                }));
                if self.active == DocumentFamily::Mix {
                    self.browse_preview_asset(true);
                }
            }
            CommandId::NewFromImage if self.native_files.enabled => self.browse_image(),
            CommandId::SavePng if self.material_mode => {
                if let Some(snapshot) = self.session.snapshot()
                    && let Some(path) = self.browse_png()
                {
                    self.save_png(path, snapshot.graph.selected_output_ref().port.map_kind());
                }
            }
            CommandId::NewFromImage
            | CommandId::SetParameter
            | CommandId::BeginGesture
            | CommandId::SelectOutput
            | CommandId::SavePng => self.focus = Some(id),
            _ => self.action(UiAction::Invoke { origin, id }),
        }
    }
}
