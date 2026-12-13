use super::{CommandError, CommandId, CommandRequest, CoreError, DispatchState, Effect, Session};

impl Session {
    pub(super) fn dispatch_view(
        &mut self,
        request: CommandRequest,
        state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
            CommandRequest::SelectOutput { output } => {
                let document = self.document.as_mut().ok_or(CommandError::NoDocument)?;
                let changed = document.graph.selected_output() != output;
                document.graph.select_output(output)?;
                self.sync_selection();
                state.preview_changed = changed;
                changed
            }
            CommandRequest::InspectSeams { enabled } => {
                if !self
                    .document
                    .as_ref()
                    .is_some_and(|d| d.graph.is_material())
                {
                    return Err(CommandError::Disabled(CommandId::InspectSeams));
                }
                state.effects.push(Effect::InspectSeams { enabled });
                state.preview_changed = true;
                false
            }
            CommandRequest::SelectMap { map } => {
                let document = self.document.as_mut().ok_or(CommandError::NoDocument)?;
                let changed = document.graph.select_map(map)?;
                self.sync_selection();
                state.preview_changed = true;
                changed
            }
            CommandRequest::SetVisible { map, visible } => {
                let mut map_view = self.map_view(map)?;
                map_view.visible = visible;
                state.document_changed = self.set_map(map, map_view)?;
                state.preview_changed = state.document_changed;
                false
            }
            CommandRequest::SetLocked { map, locked } => {
                let mut map_view = self.map_view(map)?;
                map_view.locked = locked;
                state.document_changed = self.set_map(map, map_view)?;
                state.preview_changed = state.document_changed;
                false
            }
            CommandRequest::SetWorkspace { mode } => {
                if !matches!(
                    mode,
                    crate::WorkspaceMode::Generate
                        | crate::WorkspaceMode::Tile
                        | crate::WorkspaceMode::Mix
                ) {
                    self.require_document()?;
                }
                if self.view.workspace != mode {
                    self.commit_gesture();
                    self.commit_stroke();
                    self.view.workspace = mode;
                    state.preview_changed = true;
                }
                false
            }
            CommandRequest::SetMode { mode } => {
                self.require_document()?;
                state.preview_changed = self.view.mode != mode;
                self.view.mode = mode;
                false
            }
            CommandRequest::SetMesh { mesh } => {
                self.require_document()?;
                state.preview_changed = self.view.mesh != mesh;
                if self.model_binding().is_some() && state.preview_changed {
                    if matches!(mesh, crate::PreviewMesh::Custom(_)) {
                        return Err(CommandError::Disabled(CommandId::SetMesh));
                    }
                    self.commit_gesture();
                    self.commit_stroke();
                    self.record_model_binding(None, mesh.clone())?;
                }
                if state.preview_changed {
                    self.view.camera = crate::Camera::for_preview(&mesh);
                }
                self.view.mesh = mesh;
                false
            }
            CommandRequest::SetLight { light } => {
                self.require_document()?;
                if !light.intensity.is_finite()
                    || light.intensity < 0.0
                    || !light.direction.iter().all(|v| v.is_finite())
                    || light.direction.iter().all(|v| *v == 0.0)
                {
                    return Err(CoreError::InvalidMaterial("invalid light").into());
                }
                state.preview_changed = self.view.light != light;
                self.view.light = light;
                false
            }
            CommandRequest::SetTiles { tiles } => {
                self.require_document()?;
                let tiles = if self.material_intent() == crate::MaterialIntent::UvTexture {
                    crate::Tiles::default()
                } else {
                    tiles
                };
                if !(1..=3).contains(&tiles.count) {
                    return Err(CoreError::InvalidMaterial("invalid tile count").into());
                }
                state.preview_changed = self.view.tiles != tiles;
                self.view.tiles = tiles;
                false
            }
            CommandRequest::SetPom { pom } => {
                self.require_document()?;
                let pom = if self.material_intent() == crate::MaterialIntent::UvTexture {
                    crate::Pom::default()
                } else {
                    pom
                };
                if !pom.scale.is_finite() || pom.scale < 0.0 {
                    return Err(CoreError::InvalidMaterial("invalid POM scale").into());
                }
                state.preview_changed = self.view.pom != pom;
                self.view.pom = pom;
                false
            }
            CommandRequest::SetDisplacement { displacement } => {
                self.require_document()?;
                if !displacement.is_valid() {
                    return Err(CoreError::InvalidMaterial("invalid displacement settings").into());
                }
                state.preview_changed = self.view.displacement != displacement;
                self.view.displacement = displacement;
                false
            }
            CommandRequest::SetPreviewSetup { setup } => {
                self.require_document()?;
                if !setup.is_valid() {
                    return Err(CoreError::InvalidMaterial("invalid preview setup").into());
                }
                state.preview_changed = self.view.setup != setup;
                self.view.setup = setup;
                false
            }
            CommandRequest::SetCamera { camera } => {
                self.require_document()?;
                if !camera.yaw.is_finite()
                    || !camera.pitch.is_finite()
                    || !camera.distance.is_finite()
                    || camera.distance <= 0.0
                    || !camera.target.iter().all(|v| v.is_finite())
                {
                    return Err(CoreError::InvalidMaterial("invalid camera").into());
                }
                state.preview_changed = self.view.camera != camera;
                self.view.camera = camera;
                false
            }
            CommandRequest::CaptureA {} => {
                let capture = self.capture()?;
                self.capture_a_snapshot = self.snapshot();
                self.view.capture_a = Some(capture);
                state.preview_changed = true;
                false
            }
            CommandRequest::CaptureB {} => {
                let capture = self.capture()?;
                self.capture_b_snapshot = self.snapshot();
                self.view.capture_b = Some(capture);
                state.preview_changed = true;
                false
            }
            CommandRequest::SetSplit { fraction } => {
                self.require_document()?;
                if !fraction.is_finite() {
                    return Err(CoreError::InvalidMaterial("invalid split").into());
                }
                let fraction = fraction.clamp(0.0, 1.0);
                state.preview_changed = self.view.split_fraction != fraction;
                self.view.split_fraction = fraction;
                false
            }
            _ => unreachable!("view command routed to the wrong handler"),
        })
    }
}
