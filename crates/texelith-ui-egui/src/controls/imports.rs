//! Image and material set imports, their completion and PNG saving.
use super::*;

impl Controls {
    pub(crate) fn locator(&mut self, path: std::path::PathBuf) -> OpaqueLocator {
        self.next_path = self.next_path.checked_add(1).expect("path IDs exhausted");
        let key = format!("native-{}", self.next_path);
        self.paths.insert(key.clone(), path);
        OpaqueLocator(key)
    }

    pub(crate) fn take_path(&mut self, locator: OpaqueLocator) -> Option<std::path::PathBuf> {
        self.paths.remove(&locator.0)
    }

    pub fn open_image(&mut self, path: std::path::PathBuf) {
        self.open_image_with_intent(path, self.default_image_intent());
    }

    pub(crate) fn default_image_intent(&self) -> texelith_core::MaterialIntent {
        if self.preview.imported_mesh.is_some() {
            texelith_core::MaterialIntent::UvTexture
        } else {
            self.input.preferred_intent.unwrap_or_default()
        }
    }

    pub(crate) fn open_image_with_intent(
        &mut self,
        path: std::path::PathBuf,
        intent: texelith_core::MaterialIntent,
    ) {
        self.path = path.to_string_lossy().into_owned();
        self.next_import = self
            .next_import
            .checked_add(1)
            .expect("import IDs exhausted");
        let source = self.locator(path);
        self.input.import_intent = Some((ImportToken(self.next_import), intent));
        self.action(UiAction::Request(CommandRequest::NewFromImage {
            token: ImportToken(self.next_import),
            source,
        }));
    }

    pub(crate) fn request_layer_photo(
        &mut self,
        kind: LayerPhotoKind,
        path: std::path::PathBuf,
        replace: Option<texelith_core::NodeId>,
    ) {
        if self.empty_mix() && matches!(kind, LayerPhotoKind::Material) && replace.is_none() {
            self.start_mix(None, 2048);
        }
        self.next_import = self
            .next_import
            .checked_add(1)
            .expect("import IDs exhausted");
        let token = ImportToken(self.next_import);
        let source = self.locator(path);
        let request = match (kind, replace) {
            (LayerPhotoKind::Decal, Some(node)) => CommandRequest::ReplaceDecalImage {
                node,
                token,
                source: source.clone(),
            },
            (LayerPhotoKind::Decal, None) => CommandRequest::AddDecalLayer {
                token,
                source: source.clone(),
            },
            (LayerPhotoKind::Material, Some(node)) => CommandRequest::ReplaceMaterialPhoto {
                node,
                token,
                source: source.clone(),
            },
            (LayerPhotoKind::Material, None) => CommandRequest::AddMaterialLayer {
                token,
                source: source.clone(),
            },
        };
        self.action(UiAction::Request(request));
        if self.batch.interactive_import != Some(token) {
            self.take_path(source);
        }
    }

    pub(crate) fn request_material_set(
        &mut self,
        paths: texelith_core::SurfaceMaps<std::path::PathBuf>,
    ) {
        if self.empty_mix() {
            self.start_mix(None, 2048);
        }
        let token = self.next_import_token();
        let files = paths
            .try_map(|_, path| Ok::<_, std::convert::Infallible>(self.locator(path.clone())))
            .unwrap();
        self.action(UiAction::Request(CommandRequest::AddMaterialSet {
            token,
            files: Box::new(files.clone()),
        }));
        if self.batch.interactive_import != Some(token) {
            for (_, locator) in files.iter() {
                self.take_path(locator.clone());
            }
        }
    }

    pub(crate) fn request_mask_image(
        &mut self,
        node: texelith_core::NodeId,
        replace: Option<u64>,
        path: std::path::PathBuf,
    ) {
        self.request_mask_texture(node, replace, path, false);
    }

    pub(crate) fn request_mask_texture(
        &mut self,
        node: texelith_core::NodeId,
        replace: Option<u64>,
        path: std::path::PathBuf,
        library: bool,
    ) {
        let token = self.next_import_token();
        let source = self.locator(path);
        self.action(UiAction::Request(CommandRequest::ImportMaskImage {
            node,
            replace,
            token,
            source: source.clone(),
            library,
        }));
        if self.batch.interactive_import != Some(token) {
            self.take_path(source);
        }
    }

    pub(crate) fn replace_material_map(
        &mut self,
        node: texelith_core::NodeId,
        channel: texelith_core::OutputPort,
        path: std::path::PathBuf,
    ) {
        let token = self.next_import_token();
        let source = self.locator(path);
        self.action(UiAction::Request(CommandRequest::ReplaceMaterialMap {
            node,
            channel,
            token,
            source: source.clone(),
        }));
        if self.batch.interactive_import != Some(token) {
            self.take_path(source);
        }
    }

    fn next_import_token(&mut self) -> ImportToken {
        self.next_import = self
            .next_import
            .checked_add(1)
            .expect("import IDs exhausted");
        ImportToken(self.next_import)
    }

    pub fn save_png(&mut self, path: std::path::PathBuf, map: MapKind) {
        if self.native_files.enabled
            && path.exists()
            && rfd::MessageDialog::new()
                .set_title(crate::input_locale::labels::text("native-overwrite-title"))
                .set_description(format!(
                    "{}\n\n{}",
                    crate::input_locale::labels::text("native-overwrite-png"),
                    path.display()
                ))
                .set_level(rfd::MessageLevel::Warning)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
        {
            return;
        }
        let destination = self.locator(path);
        self.action(UiAction::Request(CommandRequest::SavePng {
            destination: destination.clone(),
            map,
        }));
        // A rejected command emitted no effect, so its native locator is unused.
        if !self
            .effects
            .iter()
            .any(|e| matches!(e, Effect::SavePng { destination: d, .. } if d == &destination))
        {
            self.paths.remove(&destination.0);
        }
    }

    pub(crate) fn interpretation(&self) -> InputInterpretation {
        if self.workspace.material.linear_height {
            InputInterpretation::LinearHeight
        } else {
            InputInterpretation::SrgbPhoto
        }
    }

    pub fn complete_import(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
    ) -> Result<(), String> {
        self.complete_typed_import(token, source, self.workspace.material.normal_convention)
    }

    pub(crate) fn complete_typed_import(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
        convention: texelith_core::NormalConvention,
    ) -> Result<(), String> {
        let active_address = self.adapter.active_address();
        let preferred_mode = if self.preview.split_view {
            texelith_core::ViewMode::ThreeD
        } else {
            self.session.view_state().mode
        };
        let mesh = self.preview.imported_mesh.clone();
        let intent = self
            .input
            .import_intent
            .filter(|(id, _)| *id == token)
            .map(|(_, intent)| intent)
            .unwrap_or_default();
        if self.material_mode {
            self.session.complete_material_import_with_intent(
                token,
                source.clone(),
                convention,
                intent,
            )
        } else {
            self.session.complete_import(token, source.clone())
        }
        .map_err(|e| e.to_string())?;
        self.reset_viewport_inspection();
        self.preview.mesh_hint = Default::default();
        if self.material_mode && source.interpretation == InputInterpretation::SrgbPhoto {
            self.input.preferred_intent.get_or_insert(intent);
        }
        if self.material_mode {
            if let Some(mesh) = mesh {
                self.action(UiAction::Request(CommandRequest::SetMesh { mesh }));
            }
            self.preview.compare_enabled = false;
            self.action(UiAction::Request(CommandRequest::SetMode {
                mode: preferred_mode,
            }));
            self.action(UiAction::Request(CommandRequest::SetCamera {
                camera: crate::compare::frame_camera_with_fov(
                    &self.session.view_state().mesh,
                    self.preview.aspect,
                    self.library.settings.viewport.vertical_fov(),
                ),
            }));
            self.preview.fit_pending = true;
        }
        self.commit_project_source(token, &source, true);
        if self.batch.interactive_import == Some(token) {
            self.batch.interactive_import = None;
        }
        self.workspace.clear_thumbnails();
        self.inspectors.cancel_transients();
        self.inspectors.paint_tool = None;
        self.sync_adapter();
        // Decode can finish while a pointer still owns an old-document slider.
        // Keep that pointer from creating fresh edits in the replacement history.
        self.suppressed_slider = active_address.or(self.suppressed_slider);
        self.import_interrupted_drag |= active_address.is_some();
        self.render_revision = self
            .render_revision
            .checked_add(1)
            .expect("render revision exhausted");
        self.render_quality = texelith_gpu::Quality::Full;
        self.diagnostic = false;
        Ok(())
    }

    pub(crate) fn complete_layer_photo(
        &mut self,
        kind: LayerPhotoKind,
        token: ImportToken,
        source: SourceDescriptor,
    ) -> Result<(), String> {
        let previous_layer = self.session.view_state().selected_layer;
        let outcome = match kind {
            LayerPhotoKind::Decal => self.session.complete_decal_import(token, source.clone()),
            LayerPhotoKind::Material => self
                .session
                .complete_layer_material_import(token, source.clone()),
        }
        .map_err(|e| e.to_string())?;
        self.commit_project_source(token, &source, false);
        if self.batch.interactive_import == Some(token) {
            self.batch.interactive_import = None;
        }
        if outcome.snapshot.is_some() {
            self.sync_adapter();
            self.render_revision += 1;
            self.render_quality = texelith_gpu::Quality::Full;
            if self.session.view_state().selected_layer != previous_layer {
                self.restore_map_if_mask_view_ended();
                self.set_paint_tool(match kind {
                    LayerPhotoKind::Decal => Some(crate::inspectors::PaintTool::Transform),
                    LayerPhotoKind::Material => None,
                });
            }
        }
        Ok(())
    }

    pub(crate) fn complete_material_surface(
        &mut self,
        token: ImportToken,
        import: crate::material_ui::SurfaceImport<(std::path::PathBuf, SourceDescriptor)>,
    ) -> Result<(), String> {
        use crate::material_ui::SurfaceImport;
        let previous_layer = self.session.view_state().selected_layer;
        let outcome = match &import {
            SurfaceImport::Group(images) => self.session.complete_group_import(
                token,
                &images
                    .iter()
                    .map(|image| (image.id, image.item.1.clone()))
                    .collect(),
            ),
            SurfaceImport::Set(maps) => {
                let maps = maps
                    .try_map(|_, (_, source)| Ok::<_, std::convert::Infallible>(source.clone()))
                    .unwrap();
                if let Some(install) = self.library.flatten.import.take_if(|i| i.token == token) {
                    self.session
                        .install_flattened_surface(token, install.revision, install.group, maps)
                        .inspect(|_| install.committed())
                } else {
                    let covering = self.projects.covering_import == Some(token);
                    self.session
                        .install_material_set_import(token, maps, covering)
                }
            }
            SurfaceImport::Map {
                item: (_, source), ..
            } => self
                .session
                .complete_material_map_import(token, source.clone()),
        }
        .map_err(|e| e.to_string())?;
        for (path, source) in import.items() {
            self.record_project_source(source, path.clone());
        }
        if self.projects.updated_import.take() == Some(token) {
            self.library.feedback = crate::workspace::labels::text("send-updated");
            self.docs[self.active as usize]
                .workspace
                .status
                .clone_from(&self.library.feedback);
            self.messages.toast = Some((self.library.feedback.clone(), std::time::Instant::now()));
        }
        self.projects.covering_import = None;
        if matches!(import, SurfaceImport::Group(_)) {
            self.expand_inserted_group();
        }
        if self.batch.interactive_import == Some(token) {
            self.batch.interactive_import = None;
        }
        if outcome.snapshot.is_some() {
            self.sync_adapter();
            self.render_revision += 1;
            self.render_quality = texelith_gpu::Quality::Full;
            if self.session.view_state().selected_layer != previous_layer {
                self.restore_map_if_mask_view_ended();
                self.set_paint_tool(None);
            }
        }
        Ok(())
    }

    pub fn fail_import(&mut self, token: ImportToken) -> bool {
        self.library.flatten.import.take_if(|i| i.token == token);
        let failed = self.session.fail_import(token).is_ok();
        self.discard_project_source(token);
        if self.batch.interactive_import == Some(token) {
            self.batch.interactive_import = None;
        }
        failed
    }
}
