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

mod dispatch;
mod documents;
mod imports;
mod show;
mod view;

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
    /// The PBR validator overlay (Material module view toggle).
    pub(crate) validate: bool,
    pub(crate) validation: Option<crate::material_ui::Validation>,
    pub(crate) session: Session,
    pub(crate) adapter: CommandAdapter,
    pub(crate) path: String,
    pub(crate) destination: String,
    pub(crate) messages: Messages,
    pub(crate) focus: Option<CommandId>,
    pub(crate) suppressed_slider: Option<ParameterAddress>,
    pub(crate) import_interrupted_drag: bool,
    pub(crate) gpu_viewport: Option<Box<crate::compare::Viewport>>,
    /// Auto-export and the watched source photo of this document.
    pub(crate) watch: crate::watch::DocWatch,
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
            validate: false,
            validation: None,
            session: Session::new(),
            adapter: CommandAdapter::default(),
            path: String::new(),
            destination: String::new(),
            messages: Default::default(),
            focus: None,
            suppressed_slider: None,
            import_interrupted_drag: false,
            gpu_viewport: None,
            watch: Default::default(),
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
    /// The Pack & optimize workspace; independent of both documents.
    pub(crate) pack: crate::pack::PackState,
    /// Recovery copies of both documents and the recovery dialog.
    pub(crate) autosave: crate::autosave::State,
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
            pack: Default::default(),
            autosave: Default::default(),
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
}

#[cfg(test)]
mod tests;
