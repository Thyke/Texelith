use crate::command_adapter::{ActionOrigin, CommandAdapter, UiAction};
use texelith_core::{
    CommandId, CommandRequest, Effect, EvaluationSnapshot, Extent, ImportToken,
    InputInterpretation, MapKind, NodeKind, OpaqueLocator, OutputRef, ParameterAddress,
    ParameterId, ParameterValue, Session, SourceDescriptor,
};

mod batch;
mod export;
mod messages;
mod palette;

use batch::BatchController;
use export::{ExportController, ExportState};
use messages::Messages;
use palette::PaletteState;

#[path = "input_locale/runtime.rs"]
mod global_input;
#[path = "inspectors/gestures.rs"]
mod inspector_gestures;
#[path = "workspace/panels.rs"]
mod material_panels;
#[path = "inspectors/panel.rs"]
mod procedural_panels;

#[path = "compare/controls.rs"]
mod viewport_controls;
pub(crate) use viewport_controls::builtin_mesh_label;

#[path = "export_jobs/panel.rs"]
mod export_controls;

#[path = "native_files.rs"]
mod native_files;
pub(crate) use native_files::{
    MaterialSet, default_export_folder, detect_map, detect_material_set, is_material_map,
    reveal_in_file_manager,
};

#[derive(Clone, Copy)]
pub(crate) enum LayerPhotoKind {
    Decal,
    Material,
}

impl LayerPhotoKind {
    pub(crate) fn from_effect(effect: &Effect) -> Option<Self> {
        match effect {
            Effect::LoadDecalImage { .. } => Some(Self::Decal),
            Effect::LoadLayerPhoto { .. } => Some(Self::Material),
            _ => None,
        }
    }
}

pub(crate) use texelith_core::DocumentKind as DocumentFamily;

impl Controls {
    const DOCUMENTS: [DocumentFamily; 2] = [DocumentFamily::Material, DocumentFamily::Mix];

    fn family_for_workspace(mode: texelith_core::WorkspaceMode) -> Option<DocumentFamily> {
        use texelith_core::WorkspaceMode::*;
        match mode {
            Generate | Tile | Paint => Some(DocumentFamily::Material),
            Mix => Some(DocumentFamily::Mix),
            Export => None,
        }
    }
}

/// Authoring, view and export state owned by one document slot.
pub struct DocumentState {
    pub(crate) projects: crate::project_batch::State,
    pub(crate) export: ExportState,
    pub(crate) render_quality: texelith_gpu::Quality,
    pub(crate) preview: crate::compare::UiState,
    pub(crate) mask_view: Option<(OutputRef, MapKind)>,
    /// The selected material layer whose blend mask replaces the preview map.
    pub(crate) blend_view: Option<texelith_core::NodeId>,
    pub(crate) inspectors: crate::inspectors::InspectorState,
    pub(crate) workspace: crate::workspace::Workspace,
    pub(crate) heatmap: bool,
    pub(crate) session: Session,
    pub(crate) adapter: CommandAdapter,
    pub(crate) path: String,
    pub(crate) destination: String,
    pub(crate) messages: Messages,
    pub(crate) focus: Option<CommandId>,
    pub(crate) suppressed_slider: Option<ParameterAddress>,
    pub(crate) import_interrupted_drag: bool,
    pub(crate) gpu_viewport: Option<Box<crate::compare::Viewport>>,
}

impl Default for DocumentState {
    fn default() -> Self {
        Self {
            projects: Default::default(),
            export: Default::default(),
            render_quality: texelith_gpu::Quality::Full,
            preview: Default::default(),
            mask_view: None,
            blend_view: None,
            inspectors: Default::default(),
            workspace: Default::default(),
            heatmap: false,
            session: Session::new(),
            adapter: CommandAdapter::default(),
            path: String::new(),
            destination: String::new(),
            messages: Default::default(),
            focus: None,
            suppressed_slider: None,
            import_interrupted_drag: false,
            gpu_viewport: None,
        }
    }
}

pub struct Controls {
    pub(crate) start_screen: bool,
    pub(crate) settings_open: bool,
    pub(crate) active: DocumentFamily,
    pub(crate) docs: [DocumentState; 2],
    pub(crate) slot_revision: u64,
    pending_tab: Option<texelith_core::WorkspaceMode>,
    pub(crate) closing_window: bool,
    pub(crate) close_approved: bool,
    close_reviewed: [bool; 2],
    pub(crate) native_files: native_files::State,
    pub(crate) project_source_quota: Option<texelith_gpu::SourceQuota>,
    pub(crate) gpu_label: String,
    pub(crate) library: crate::library::LibraryState,
    pub(crate) batch: BatchController,
    pub(crate) packing_library: crate::packing_editor::State,
    exports: ExportController,
    pub(crate) input: crate::input_locale::InputState,
    pub(crate) material_mode: bool,
    palette: PaletteState,
    pub(crate) next_import: u64,
    pub(crate) effects: Vec<Effect>,
    diagnostic: bool,
    paths: std::collections::HashMap<String, std::path::PathBuf>,
    next_path: u64,
    pub(crate) scripted: bool,
    pub(crate) render_revision: u64,
    #[cfg(test)]
    slider_rect: Option<egui::Rect>,
}

// Most UI actions work on the active document. Exposing it through the
// same accessors keeps those call sites independent of slot selection.
impl std::ops::Deref for Controls {
    type Target = DocumentState;

    fn deref(&self) -> &Self::Target {
        self.doc()
    }
}

impl std::ops::DerefMut for Controls {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.doc_mut()
    }
}

impl Controls {
    pub fn new(diagnostic: bool) -> Self {
        let mut s = Self {
            start_screen: false,
            settings_open: false,
            active: DocumentFamily::Material,
            docs: Default::default(),
            slot_revision: 0,
            pending_tab: None,
            closing_window: false,
            close_approved: false,
            close_reviewed: [false; 2],
            native_files: Default::default(),
            project_source_quota: None,
            gpu_label: String::new(),
            library: crate::library::LibraryState::new(),
            batch: Default::default(),
            packing_library: Default::default(),
            exports: Default::default(),
            input: Default::default(),
            material_mode: false,
            palette: Default::default(),
            next_import: 0,
            effects: Vec::new(),
            diagnostic,
            paths: Default::default(),
            next_path: 0,
            scripted: false,
            render_revision: 0,
            #[cfg(test)]
            slider_rect: None,
        };
        if diagnostic {
            let token = ImportToken(1);
            s.session
                .dispatch(CommandRequest::NewFromImage {
                    token,
                    source: OpaqueLocator("diagnostic fixture".into()),
                })
                .unwrap();
            s.session
                .complete_import(
                    token,
                    SourceDescriptor {
                        content_hash: [1; 32],
                        extent: Extent {
                            width: 4,
                            height: 4,
                        },
                        interpretation: InputInterpretation::LinearHeight,
                    },
                )
                .unwrap();
            s.next_import = 1;
        }
        s
    }
    pub fn new_material() -> Self {
        let mut controls = Self::new(false);
        let mix = &mut controls.docs[DocumentFamily::Mix as usize];
        mix.workspace.inspector_open = Some(true);
        mix.session
            .dispatch(CommandRequest::SetWorkspace {
                mode: texelith_core::WorkspaceMode::Mix,
            })
            .expect("the Mix workspace can open without a document");
        controls.material_mode = true;
        controls.preview.split_view = true;
        controls.action(UiAction::Request(CommandRequest::SetCamera {
            camera: crate::compare::reset_camera(&controls.session.view_state().mesh),
        }));
        controls
    }
    #[cfg(any(test, feature = "harness"))]
    pub(crate) fn close_palette(&mut self) {
        self.palette.open = false;
    }
    pub(crate) fn open_palette(&mut self) {
        self.palette.open = true;
        self.input.palette_focus = true;
    }
    pub(crate) fn use_scripted_input(&mut self) {
        self.scripted = true;
    }
    pub fn take_effects(&mut self) -> Vec<Effect> {
        self.exports.native_options.clear();
        std::mem::take(&mut self.effects)
    }
    pub(crate) fn sync_adapter(&mut self) {
        let doc = self.doc_mut();
        doc.adapter.sync(&doc.session);
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// A flat diagnostic view of a layer: its mask or its blend weight.
    pub(crate) fn mask_view_active(&self) -> bool {
        (self.mask_view.is_some() || self.blend_view.is_some())
            && self.session.view_state().selected_layer.is_some()
    }

    /// The blend diagnostic belongs to the selected material layer.
    pub(crate) fn sync_blend_view(&mut self) {
        let Some(layer) = self.blend_view else {
            return;
        };
        let valid = self.session.view_state().selected_layer == Some(layer)
            && self.layer_properties_available()
            && self.session.snapshot().is_some_and(|snapshot| {
                snapshot
                    .graph
                    .material_node(layer)
                    .is_some_and(|node| node.has_output(texelith_core::OutputPort::BlendMask))
            });
        if !valid {
            self.blend_view = None;
        }
    }

    pub(crate) fn map_under_mask(&self, output: OutputRef) -> MapKind {
        self.mask_view
            .filter(|(mask, _)| *mask == output)
            .map_or_else(|| output.port.map_kind(), |(_, map)| map)
    }

    pub(crate) fn reset_viewport_inspection(&mut self) {
        self.mask_view = None;
        self.blend_view = None;
        self.preview.inspect_map = None;
        self.preview.navigation = Default::default();
    }

    pub(crate) fn project_snapshot(&self) -> Option<EvaluationSnapshot> {
        let snapshot = self.session.snapshot()?;
        let Some((mask, map)) = self.mask_view else {
            return Some(snapshot);
        };
        if snapshot.graph.selected_output_ref() != mask {
            return Some(snapshot);
        }
        // The layer selection is transient. Save the named map beneath the mask view.
        let mut project = Session::from_snapshot(snapshot);
        project
            .dispatch(CommandRequest::SelectMap { map })
            .ok()
            .and_then(|outcome| outcome.snapshot)
            .or_else(|| project.snapshot())
    }

    pub(crate) fn select_mask_view(&mut self, output: OutputRef) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let previous = snapshot.graph.selected_output_ref();
        if previous == output {
            return;
        }
        self.action(UiAction::Request(CommandRequest::SelectOutput {
            output: output.node,
        }));
        if self.messages.command.is_empty() {
            self.mask_view = Some((output, previous.port.map_kind()));
        }
    }

    /// Leave the mask view `select_mask_view` opened and show the map that was
    /// selected before it, unless something else is selected by now.
    pub(crate) fn end_mask_view(&mut self) {
        let Some((output, map)) = self.mask_view.take() else {
            return;
        };
        if self.session.snapshot().is_some_and(|snapshot| {
            snapshot.graph.selected_output_ref() == output
                && snapshot
                    .graph
                    .material_outputs()
                    .is_some_and(|maps| maps.contains_key(&map))
        }) {
            self.action(UiAction::Request(CommandRequest::SelectMap { map }));
        }
    }

    fn restore_map_if_mask_view_ended(&mut self) {
        let Some((output, previous_map)) = self.mask_view else {
            return;
        };
        let Some(snapshot) = self.session.snapshot() else {
            self.mask_view = None;
            return;
        };
        let graph = &snapshot.graph;
        let selected_mask = self
            .session
            .view_state()
            .selected_layer
            .filter(|&layer| !self.is_mix_base(layer))
            .and_then(|layer| graph.layer_mask_output(layer));
        if selected_mask == Some(output) && graph.selected_output_ref() == output {
            return;
        }
        self.mask_view = None;
        if graph
            .material_outputs()
            .is_some_and(|maps| maps.contains_key(&previous_map))
        {
            self.action(UiAction::Request(CommandRequest::SelectMap {
                map: previous_map,
            }));
        }
    }

    pub(crate) fn doc(&self) -> &DocumentState {
        &self.docs[self.active as usize]
    }

    pub(crate) fn gpu_viewport(&self) -> Option<&crate::compare::Viewport> {
        self.doc().gpu_viewport.as_deref()
    }

    pub(crate) fn doc_mut(&mut self) -> &mut DocumentState {
        &mut self.docs[self.active as usize]
    }

    pub(crate) fn activate_document(&mut self, family: DocumentFamily) {
        if !self.material_mode || self.active == family {
            return;
        }
        self.action(UiAction::FocusLost);
        self.doc_mut().inspectors.cancel_transients();
        if let Some(viewport) = &mut self.doc_mut().gpu_viewport {
            viewport.suspended();
        }
        self.active = family;
        self.slot_revision += 1;
        self.render_revision += 1;
    }

    pub(crate) fn document_busy(&self) -> bool {
        self.project_busy()
            || self.batch.interactive_import.is_some()
            || self.library.busy()
            || self.library.flatten.busy()
            || self.library.smart.busy()
            || self.export_busy()
            || self
                .effects
                .iter()
                .any(|effect| matches!(effect, Effect::Export { .. }))
            || self.batch.status.busy
    }

    pub(crate) fn inactive_source_hashes(&self) -> Vec<[u8; 32]> {
        Self::DOCUMENTS
            .into_iter()
            .filter(|&family| family != self.active)
            .flat_map(|family| self.docs[family as usize].projects.source_hashes())
            .collect()
    }

    pub(crate) fn resume_document_switch(&mut self) {
        if !self.document_busy()
            && self.input.pending.is_none()
            && let Some(mode) = self.pending_tab.take()
        {
            self.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
        }
    }

    pub(crate) fn request_window_close(&mut self) {
        self.action(UiAction::FocusLost);
        self.closing_window = true;
        self.close_reviewed = [false; 2];
    }

    pub(crate) fn review_window_close(&mut self) {
        if self.document_busy() || self.input.pending.is_some() {
            return;
        }
        if self.document_dirty(false) && !self.close_reviewed[self.active as usize] {
            self.workspace.close_document = true;
        } else if let Some(family) = Self::DOCUMENTS.into_iter().find(|&family| {
            family != self.active
                && !self.close_reviewed[family as usize]
                && self.family_dirty(family)
        }) {
            self.workspace.close_document = false;
            self.activate_document(family);
            self.workspace.close_document = true;
        } else {
            self.close_approved = true;
            self.closing_window = false;
        }
    }

    pub(crate) fn discard_for_window_close(&mut self) {
        self.workspace.close_document = false;
        self.close_reviewed[self.active as usize] = true;
        self.review_window_close();
    }

    pub(crate) fn family_dirty(&self, family: DocumentFamily) -> bool {
        let session = &self.docs[family as usize].session;
        session.has_document() && session.has_unsaved_project()
    }

    pub(crate) fn document_dirty(&self, parked: bool) -> bool {
        if parked {
            Self::DOCUMENTS
                .into_iter()
                .any(|family| family != self.active && self.family_dirty(family))
        } else {
            self.family_dirty(self.active)
        }
    }

    pub(crate) fn family_label(&self) -> String {
        Self::document_label(self.active)
    }

    pub(crate) fn document_label(family: DocumentFamily) -> String {
        crate::workspace::labels::text(match family {
            DocumentFamily::Material => "document-material",
            DocumentFamily::Mix => "workspace-mix",
        })
    }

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
                }
            }
        }
    }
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
    fn invoke(&mut self, id: CommandId, origin: ActionOrigin) {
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
    pub fn show(&mut self, root: &mut egui::Ui) {
        if self.material_mode {
            self.show_material(root);
            return;
        }
        let ctx = root.ctx().clone();
        self.global_input(&ctx);
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let focused = self.scripted || ctx.input(|i| i.focused);
        egui::Panel::right("controls")
            .default_size(300.0)
            .show(root, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.scripted {
                        ui.disable();
                    }
                    ui.heading(crate::input_locale::labels::text(
                        "legacy-material-controls",
                    ));
                    if self.diagnostic {
                        ui.colored_label(
                            egui::Color32::YELLOW,
                            "Diagnostic fixture — no image loaded",
                        );
                    } else if self.session.snapshot().is_none() {
                        ui.label(crate::input_locale::labels::text("legacy-no-image-loaded"));
                    }
                    ui.horizontal(|ui| {
                        ui.label(crate::input_locale::labels::text("legacy-image-path"));
                        let r = ui.text_edit_singleline(&mut self.path);
                        if self.focus == Some(CommandId::NewFromImage) {
                            r.request_focus();
                            self.focus = None;
                        }
                    });
                    if ui
                        .button(crate::input_locale::labels::text("legacy-new-from-image"))
                        .clicked()
                        && !self.path.is_empty()
                    {
                        self.request_image(self.path.clone().into());
                    }
                    ui.checkbox(
                        &mut self.workspace.material.linear_height,
                        crate::input_locale::labels::text(
                            "legacy-import-as-linear-height-red-channel",
                        ),
                    );
                    ui.small(crate::input_locale::labels::text(
                        "legacy-otherwise-srgb-photo-luminance-applies-to-the-next-import",
                    ));
                    ui.small(crate::input_locale::labels::text(
                        "legacy-a-successful-load-clears-history-alpha-icc-and-exif-are-ignored",
                    ));
                    let snapshot = self.session.snapshot();
                    if let Some(snapshot) = snapshot {
                        for (kind, parameter, label) in [
                            (NodeKind::Levels, ParameterId::Black, "Black"),
                            (NodeKind::Levels, ParameterId::White, "White"),
                            (NodeKind::Levels, ParameterId::Gamma, "Gamma"),
                            (
                                NodeKind::Blur,
                                ParameterId::SigmaSourcePx,
                                "Blur (source px)",
                            ),
                            (
                                NodeKind::NormalFromHeight,
                                ParameterId::Strength,
                                "Normal strength",
                            ),
                        ] {
                            if let Some(node) = snapshot
                                .graph
                                .nodes()
                                .iter()
                                .find(|n| n.params.kind() == kind)
                            {
                                let address = ParameterAddress {
                                    node: node.id,
                                    parameter,
                                };
                                let mut value = node.params.parameter(parameter).unwrap();
                                let d = parameter.descriptor();
                                let r = crate::theme::slider(
                                    ui,
                                    egui::Slider::new(&mut value, d.min..=d.max)
                                        .text(crate::input_locale::labels::legacy(label)),
                                );
                                #[cfg(test)]
                                if parameter == ParameterId::Gamma {
                                    self.slider_rect = Some(r.rect);
                                }
                                if matches!(
                                    self.focus,
                                    Some(CommandId::SetParameter | CommandId::BeginGesture)
                                ) {
                                    r.request_focus();
                                    self.focus = None;
                                }
                                if !escape
                                    && focused
                                    && !self.import_interrupted_drag
                                    && self.suppressed_slider != Some(address)
                                {
                                    if r.drag_started() {
                                        self.action(UiAction::DragBegin { address });
                                    }
                                    if r.changed() {
                                        self.action(UiAction::Change {
                                            address,
                                            value: ParameterValue::Float(value),
                                        });
                                    }
                                    if r.drag_stopped() {
                                        self.action(UiAction::DragRelease);
                                    }
                                }
                            }
                        }
                        ui.separator();
                        ui.label(crate::input_locale::labels::text("legacy-selected-output"));
                        for node in snapshot.graph.nodes().iter().filter(|n| {
                            matches!(
                                n.params.kind(),
                                NodeKind::Levels | NodeKind::Blur | NodeKind::NormalFromHeight
                            )
                        }) {
                            let label = format!("{:?} ({})", node.params.kind(), node.id.0);
                            let r = ui.selectable_label(
                                snapshot.graph.selected_output() == node.id,
                                label,
                            );
                            if self.focus == Some(CommandId::SelectOutput) {
                                r.request_focus();
                                self.focus = None;
                            }
                            if r.clicked() {
                                self.action(UiAction::Request(CommandRequest::SelectOutput {
                                    output: node.id,
                                }));
                            }
                        }
                    } else {
                        ui.add_enabled(
                            false,
                            egui::Slider::new(&mut 0.0, 0.0..=1.0).text(
                                crate::input_locale::labels::text(
                                    "legacy-parameters-require-an-image",
                                ),
                            ),
                        );
                    }
                    ui.separator();
                    let history = self.session.history();
                    ui.label(format!(
                        "Undo: {} | Redo: {} | History: {} bytes",
                        history.undo_entries, history.redo_entries, history.byte_count
                    ));
                    let entries = self.adapter.palette(&self.session);
                    ui.horizontal(|ui| {
                        for id in [CommandId::Undo, CommandId::Redo] {
                            let e = entries.iter().find(|e| e.id == id).unwrap();
                            if ui
                                .add_enabled(e.enabled, egui::Button::new(&e.label))
                                .clicked()
                            {
                                self.invoke(id, ActionOrigin::Menu);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::input_locale::labels::text("legacy-png-path"));
                        let r = ui.text_edit_singleline(&mut self.destination);
                        if self.focus == Some(CommandId::SavePng) {
                            r.request_focus();
                            self.focus = None;
                        }
                    });
                    let can_save = entries
                        .iter()
                        .any(|e| e.id == CommandId::SavePng && e.enabled);
                    if ui
                        .add_enabled(
                            can_save && !self.destination.is_empty(),
                            egui::Button::new(crate::input_locale::labels::text("legacy-save-png")),
                        )
                        .clicked()
                    {
                        let map = self
                            .session
                            .snapshot()
                            .and_then(|s| {
                                s.graph.node(s.graph.selected_output()).map(|n| {
                                    if n.params.kind() == NodeKind::NormalFromHeight {
                                        MapKind::Normal
                                    } else {
                                        MapKind::Height
                                    }
                                })
                            })
                            .unwrap();
                        self.save_png(self.destination.clone().into(), map);
                    }
                    if !self.effects.is_empty() {
                        ui.label(format!(
                            "{} effect(s) pending application I/O",
                            self.effects.len()
                        ));
                    }
                    if !self.messages.command.is_empty() {
                        ui.colored_label(egui::Color32::LIGHT_RED, &self.messages.command);
                    }
                    if ui
                        .button(crate::input_locale::labels::text("commands"))
                        .clicked()
                    {
                        self.open_palette();
                    }
                });
            });
        if self.palette.open {
            egui::Window::new(crate::input_locale::labels::text("commands"))
                .collapsible(false)
                .show(root, |ui| {
                    self.palette_search(ui);
                    for e in self.adapter.palette(&self.session) {
                        if format!("{} {}", e.id.as_str(), e.label)
                            .to_lowercase()
                            .contains(&self.palette.search.to_lowercase())
                            && ui
                                .add_enabled(
                                    e.enabled,
                                    egui::Button::new(format!("{} — {}", e.id.as_str(), e.label)),
                                )
                                .clicked()
                        {
                            self.invoke(e.id, ActionOrigin::Palette);
                            self.palette.open = false;
                        }
                    }
                });
        }
        self.input_dialogs(root);
        if ctx.input(|i| !i.pointer.any_down()) {
            self.suppressed_slider = None;
            self.import_interrupted_drag = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_smoke_input_is_independent_of_native_focus_loss() {
        for scripted in [false, true] {
            let mut controls = Controls::new(true);
            if scripted {
                controls.use_scripted_input();
            }
            let address = ParameterAddress {
                node: texelith_core::NodeId(4),
                parameter: ParameterId::Strength,
            };
            controls.action(UiAction::DragBegin { address });
            controls.action(UiAction::Change {
                address,
                value: ParameterValue::Float(3.0),
            });
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                focused: false,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| controls.show(ui));
            output.textures_delta.clear();
            assert_eq!(
                controls.session.history().active_gesture.is_some(),
                scripted
            );
            assert_eq!(
                controls.session.history().undo_entries,
                usize::from(!scripted)
            );
        }
    }

    #[test]
    fn release_without_a_change_and_view_selection_still_request_new_renders() {
        let mut controls = Controls::new(true);
        let address = ParameterAddress {
            node: texelith_core::NodeId(4),
            parameter: ParameterId::Strength,
        };
        let generation = controls.session.snapshot().unwrap().generation;
        controls.action(UiAction::DragBegin { address });
        let dragging = controls.render_revision;
        assert_eq!(controls.render_quality, texelith_gpu::Quality::Proxy);
        controls.action(UiAction::DragRelease);
        assert!(controls.render_revision > dragging);
        assert_eq!(controls.render_quality, texelith_gpu::Quality::Full);
        assert_eq!(controls.session.snapshot().unwrap().generation, generation);
        assert_eq!(controls.session.history().undo_entries, 0);
        let released = controls.render_revision;
        controls.action(UiAction::Request(CommandRequest::SelectOutput {
            output: texelith_core::NodeId(3),
        }));
        assert!(controls.render_revision > released);
        assert_eq!(controls.session.snapshot().unwrap().generation, generation);
    }

    #[test]
    fn command_adapter_palette_begin_focuses_parameter() {
        let mut controls = Controls::new(true);
        controls.invoke(CommandId::BeginGesture, ActionOrigin::Palette);
        assert_eq!(controls.focus, Some(CommandId::BeginGesture));
        assert!(controls.session.history().active_gesture.is_none());
    }

    #[test]
    fn command_adapter_escape_during_egui_drag_restores_and_preserves_redo() {
        let mut controls = Controls::new(true);
        let address = ParameterAddress {
            node: texelith_core::NodeId(2),
            parameter: ParameterId::Gamma,
        };
        controls.action(UiAction::Change {
            address,
            value: ParameterValue::Float(2.0),
        });
        controls.action(UiAction::UndoShortcut);
        let ctx = egui::Context::default();
        let frame = |controls: &mut Controls, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| controls.show(ui));
            output.textures_delta.clear();
        };
        frame(&mut controls, vec![]);
        let rect = controls.slider_rect.unwrap();
        let start = egui::pos2(rect.left() + 30.0, rect.center().y);
        let end = egui::pos2(rect.left() + 90.0, rect.center().y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut controls,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        frame(&mut controls, vec![egui::Event::PointerMoved(end)]);
        assert!(controls.session.history().active_gesture.is_some());
        frame(
            &mut controls,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(&mut controls, vec![button(end, false)]);
        let value = controls
            .session
            .snapshot()
            .unwrap()
            .graph
            .node(address.node)
            .unwrap()
            .params
            .parameter(address.parameter)
            .unwrap();
        assert_eq!(value, 1.0);
        assert_eq!(controls.session.history().undo_entries, 0);
        assert_eq!(controls.session.history().redo_entries, 1);
        assert!(controls.session.history().active_gesture.is_none());
    }

    struct DragHarness {
        controls: Controls,
        ctx: egui::Context,
        pointer: egui::Pos2,
    }

    impl DragHarness {
        fn new() -> Self {
            let mut harness = Self {
                controls: Controls::new(true),
                ctx: egui::Context::default(),
                pointer: egui::Pos2::ZERO,
            };
            harness.frame(vec![], egui::Modifiers::NONE);
            harness
        }

        fn address(&self) -> ParameterAddress {
            ParameterAddress {
                node: texelith_core::NodeId(2),
                parameter: ParameterId::Gamma,
            }
        }

        fn value(&self) -> f32 {
            let address = self.address();
            self.controls
                .session
                .snapshot()
                .unwrap()
                .graph
                .node(address.node)
                .unwrap()
                .params
                .parameter(address.parameter)
                .unwrap()
        }

        fn frame(&mut self, mut events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, |ui| self.controls.show(ui));
            output.textures_delta.clear();
        }

        fn button(&mut self, pressed: bool) {
            self.frame(
                vec![egui::Event::PointerButton {
                    pos: self.pointer,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
                egui::Modifiers::NONE,
            );
        }

        fn begin(&mut self) {
            let rect = self.controls.slider_rect.unwrap();
            self.pointer = egui::pos2(rect.left() + 30.0, rect.center().y);
            self.frame(
                vec![egui::Event::PointerMoved(self.pointer)],
                egui::Modifiers::NONE,
            );
            self.button(true);
            self.move_by(40.0);
            assert!(self.controls.session.history().active_gesture.is_some());
        }

        fn move_by(&mut self, dx: f32) {
            self.pointer.x += dx;
            self.frame(
                vec![egui::Event::PointerMoved(self.pointer)],
                egui::Modifiers::NONE,
            );
        }

        fn key(&mut self, key: egui::Key, command: bool) {
            let modifiers = egui::Modifiers {
                ctrl: command,
                command,
                ..Default::default()
            };
            self.frame(
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                modifiers,
            );
        }

        fn assert_interruption_survives_release(&mut self, value: f32, undo: usize, redo: usize) {
            let generation = self.controls.session.snapshot().unwrap().generation;
            for step in 0..5 {
                assert_eq!(self.value(), value, "step {step}");
                let history = self.controls.session.history();
                assert_eq!(history.undo_entries, undo, "step {step}");
                assert_eq!(history.redo_entries, redo, "step {step}");
                assert!(history.active_gesture.is_none(), "step {step}");
                assert_eq!(
                    self.controls.session.snapshot().unwrap().generation,
                    generation
                );
                match step {
                    0 | 3 => self.frame(vec![], egui::Modifiers::NONE),
                    1 => self.move_by(15.0),
                    2 => self.button(false),
                    _ => {}
                }
            }
            // Suppression ends with this interaction; a fresh drag still commits once.
            self.begin();
            self.move_by(10.0);
            self.button(false);
            assert_eq!(self.controls.session.history().undo_entries, undo + 1);
            assert_eq!(self.controls.session.history().redo_entries, 0);
            assert_ne!(self.value(), value);
            assert!(self.controls.session.history().active_gesture.is_none());
        }
    }

    #[test]
    fn command_adapter_undo_mid_drag_ignores_held_pointer_until_release() {
        let mut harness = DragHarness::new();
        harness.begin();
        assert_ne!(harness.value(), 1.0);
        harness.key(egui::Key::Z, true);
        harness.assert_interruption_survives_release(1.0, 0, 1);
    }

    #[test]
    fn completed_import_mid_drag_suppresses_old_pointer_in_the_new_document() {
        let mut harness = DragHarness::new();
        harness.begin();
        harness.controls.open_image("replacement.png".into());
        let Effect::LoadImage { token, .. } = harness.controls.take_effects().remove(0) else {
            panic!("expected load")
        };
        harness
            .controls
            .complete_import(
                token,
                SourceDescriptor {
                    content_hash: [2; 32],
                    extent: Extent {
                        width: 4,
                        height: 4,
                    },
                    interpretation: InputInterpretation::LinearHeight,
                },
            )
            .unwrap();
        harness.assert_interruption_survives_release(1.0, 0, 0);
    }

    #[test]
    fn command_adapter_redo_mid_drag_ignores_held_pointer_until_release() {
        let mut harness = DragHarness::new();
        harness.begin();
        let dragged = harness.value();
        harness.key(egui::Key::Z, true);
        // Redo is available after Undo terminates the gesture, while the same
        // physical drag is still held. It must not be overwritten by that drag.
        harness.key(egui::Key::Y, true);
        harness.assert_interruption_survives_release(dragged, 1, 0);
    }

    #[test]
    fn command_adapter_redo_ends_net_zero_drag_without_reapplying_pointer_value() {
        let mut harness = DragHarness::new();
        harness.begin();
        let dragged = harness.value();
        harness.button(false);
        harness.controls.action(UiAction::Change {
            address: harness.address(),
            value: ParameterValue::Float(2.0),
        });
        harness.controls.action(UiAction::UndoShortcut);
        harness.begin();
        assert_eq!(harness.value(), dragged);
        assert_eq!(harness.controls.session.history().redo_entries, 1);
        // Core permits redo during an active net-zero gesture.
        harness.key(egui::Key::Y, true);
        harness.assert_interruption_survives_release(2.0, 2, 0);
    }

    #[test]
    fn command_adapter_escape_mid_drag_ignores_held_pointer_until_release() {
        let mut harness = DragHarness::new();
        harness.controls.action(UiAction::Change {
            address: harness.address(),
            value: ParameterValue::Float(2.0),
        });
        harness.controls.action(UiAction::UndoShortcut);
        harness.begin();
        harness.key(egui::Key::Escape, false);
        harness.assert_interruption_survives_release(1.0, 0, 1);
    }

    #[test]
    fn command_adapter_palette_cancel_mid_drag_ignores_held_pointer_until_release() {
        let mut harness = DragHarness::new();
        harness.begin();
        harness
            .controls
            .invoke(CommandId::CancelGesture, ActionOrigin::Palette);
        harness.assert_interruption_survives_release(1.0, 0, 0);
    }
}
