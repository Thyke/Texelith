//! Project persistence and batch controls share the application's command route.
mod panel;
#[cfg(any(test, feature = "harness"))]
pub mod smoke;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod snapshots;
mod worker;
use crate::{command_adapter::UiAction, controls::Controls, input_locale::labels::text};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    mem::{Discriminant, discriminant},
    path::PathBuf,
};
use texelith_core::*;
use texelith_gpu::TypedSourceUpload;

fn new_project_path(path: PathBuf) -> PathBuf {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("texelith"))
    {
        return path;
    }
    if crate::library::is_project_file(&path) {
        return path.with_extension("");
    }
    if let Some(name) = path.file_name() {
        let mut name = name.to_os_string();
        name.push(crate::library::PROJECT_SUFFIX);
        return path.with_file_name(name);
    }
    path
}

type SourceKey = ([u8; 32], Discriminant<InputInterpretation>);
type SourcePaths = HashMap<SourceKey, PathBuf>;

fn source_key(hash: [u8; 32], interpretation: InputInterpretation) -> SourceKey {
    (hash, discriminant(&interpretation))
}

#[derive(Clone, Debug)]
pub struct AssetIssue {
    pub id: AssetId,
    pub path: PathBuf,
    pub changed: bool,
    decoded_hash: Option<[u8; 32]>,
}
#[derive(Clone, Debug)]
pub enum AssetChoice {
    Cancel,
    UseChanged,
    Relink(PathBuf),
}
#[derive(Clone, Copy, Debug)]
pub enum RestartChoice {
    KeepStopped,
    RetryIncomplete,
}

/// A restart is opt-in and derives only incomplete items from the captured recipe.
pub fn restart_batch(job: &BatchJob, choice: RestartChoice) -> Result<Option<BatchJob>, String> {
    match choice {
        RestartChoice::KeepStopped => Ok(None),
        RestartChoice::RetryIncomplete => job
            .resume_incomplete(job.id().checked_add(1).ok_or("Batch IDs exhausted")?)
            .map(Some)
            .map_err(|e| format!("{e:?}")),
    }
}

/// A document save for autosave's own thread, written through the same
/// project IO as Save As.
pub(crate) struct RecoveryJob(worker::Task);

impl RecoveryJob {
    /// Write the copy; returns the file written.
    pub(crate) fn run(self) -> Result<PathBuf, String> {
        worker::run_save(self.0).map(|saved| saved.path)
    }
}

pub(crate) struct Opened {
    token: ProjectOpenToken,
    path: PathBuf,
    document: ProjectFile,
    assets: BTreeMap<AssetId, PathBuf>,
    uploads: VecDeque<TypedSourceUpload>,
    issues: Vec<AssetIssue>,
    changed: bool,
    accepted: BTreeMap<AssetId, [u8; 32]>,
    model: Option<worker::LoadedModel>,
}
#[derive(Default)]
pub(crate) struct State {
    guarded_open: Option<Box<Opened>>,
    approved_open: Option<ProjectOpenToken>,
    pub(crate) send_copy: Option<PathBuf>,
    pub(crate) sending_copy: bool,
    pub(crate) covering_import: Option<ImportToken>,
    pub(crate) updated_import: Option<ImportToken>,
    worker: Option<worker::Worker>,
    pending: VecDeque<worker::Task>,
    inflight: usize,
    latest: Option<ProjectOpenToken>,
    opened: Option<Opened>,
    uploading: Option<(ProjectOpenToken, [u8; 32])>,
    upload_pins: Option<ProjectOpenToken>,
    pub path: Option<PathBuf>,
    /// The name given in the New Mix dialog. It titles an unsaved document
    /// and suggests its first save; a saved file's own name takes over.
    pub(crate) name: Option<String>,
    pub(crate) model: Option<std::sync::Arc<worker::LoadedModel>>,
    // Retain decoded sources for undo and redo until closing the document.
    model_sources: Vec<(
        texelith_core::ModelBinding,
        std::sync::Arc<worker::LoadedModel>,
    )>,
    source_paths: SourcePaths,
    pub feedback: String,
    pub save_picker: bool,
    pub save_path: String,
    pub batch_open: bool,
    pub batch_folder: String,
    pub batch_destination: String,
    pub batch_manifest: String,
    pub batch_continue: bool,
    pub batch_recover: Option<PathBuf>,
    pub relink_path: String,
    pub restart_offer: bool,
    pending_source: Option<(ImportToken, PathBuf)>,
    saving: bool,
    /// The next save writes a copy (Save to library) and leaves the open
    /// document's path, assets and saved state alone.
    copy: bool,
    saving_copy: bool,
    pub(crate) document_id: u64,
    saved_document_id: u64,
}
impl State {
    pub(crate) fn uses_library_path(&self, path: &std::path::Path) -> bool {
        let key = crate::library::path_key(path);
        self.path
            .iter()
            .chain(self.source_paths.values())
            .any(|source| PathBuf::from(crate::library::path_key(source)).starts_with(&key))
    }

    pub(crate) fn remember_model(&mut self, binding: texelith_core::ModelBinding) {
        if let Some(model) = &self.model {
            self.model_sources
                .retain(|(old, _)| !same_model_sources(old, &binding));
            self.model_sources.push((binding, model.clone()));
        }
    }

    pub(crate) fn restore_model(&mut self, binding: Option<&texelith_core::ModelBinding>) {
        self.model = binding.and_then(|binding| {
            self.model_sources
                .iter()
                .find(|(previous, _)| same_model_sources(previous, binding))
                .map(|(_, model)| model.clone())
        });
    }

    pub(crate) fn source_hashes(&self) -> Vec<[u8; 32]> {
        self.source_paths.keys().map(|(hash, _)| *hash).collect()
    }
}

fn same_model_sources(a: &texelith_core::ModelBinding, b: &texelith_core::ModelBinding) -> bool {
    a.mesh == b.mesh
        && a.mesh_maps.normal == b.mesh_maps.normal
        && a.mesh_maps.curvature == b.mesh_maps.curvature
        && a.mesh_maps.ao == b.mesh_maps.ao
        && a.mesh_maps.id == b.mesh_maps.id
}

impl Controls {
    pub fn resolve_batch_restart(&mut self, choice: RestartChoice) -> Result<(), String> {
        let job = self.session.batch().ok_or("No recovered batch")?;
        if let Some(job) = restart_batch(job, choice)? {
            self.session.set_batch(job).map_err(|e| format!("{e:?}"))?;
            self.action(UiAction::Request(CommandRequest::BatchStart {}));
        }
        self.projects.restart_offer = false;
        Ok(())
    }
    pub(crate) fn project_upload_pending(&self) -> bool {
        self.projects.uploading.is_some()
    }
    pub(crate) fn project_has_uploads(&self) -> bool {
        self.project_upload_pending()
            || self
                .projects
                .opened
                .as_ref()
                .is_some_and(|opened| !opened.uploads.is_empty())
    }
    pub(crate) fn remember_project_source(&mut self, token: ImportToken, path: Option<PathBuf>) {
        self.cancel_project_open();
        self.projects.pending_source = path.map(|path| (token, path));
    }
    pub(crate) fn discard_project_source(&mut self, token: ImportToken) {
        if self
            .projects
            .pending_source
            .as_ref()
            .is_some_and(|(id, _)| *id == token)
        {
            self.projects.pending_source = None;
        }
    }
    pub(crate) fn commit_project_source(
        &mut self,
        token: ImportToken,
        source: &SourceDescriptor,
        new_document: bool,
    ) {
        if new_document {
            self.projects.source_paths.clear();
        }
        if self
            .projects
            .pending_source
            .as_ref()
            .is_some_and(|(t, _)| *t == token)
        {
            let (_, path) = self.projects.pending_source.take().unwrap();
            self.record_project_source(source, path);
        }
        if new_document {
            self.new_project_document();
        }
    }

    pub(crate) fn new_project_document(&mut self) {
        self.projects.send_copy = None;
        self.projects.sending_copy = false;
        self.projects.path = None;
        self.projects.name = None;
        self.projects.model = None;
        self.projects.model_sources.clear();
        self.projects.pending_source = None;
        self.projects.document_id += 1;
    }

    pub(crate) fn record_project_source(&mut self, source: &SourceDescriptor, path: PathBuf) {
        self.projects
            .source_paths
            .insert(source_key(source.content_hash, source.interpretation), path);
    }

    pub(crate) fn project_source_path(
        &self,
        source: &SourceDescriptor,
    ) -> Option<&std::path::Path> {
        self.projects
            .source_paths
            .get(&source_key(source.content_hash, source.interpretation))
            .map(PathBuf::as_path)
    }
    pub fn project_path(&self) -> Option<&std::path::Path> {
        self.projects.path.as_deref()
    }
    pub fn project_save_picker_open(&self) -> bool {
        self.projects.save_picker
    }
    pub fn project_feedback(&self) -> &str {
        &self.projects.feedback
    }
    pub fn project_busy(&self) -> bool {
        self.projects.inflight > 0
            || !self.projects.pending.is_empty()
            || self.project_upload_pending()
            || self
                .projects
                .opened
                .as_ref()
                .is_some_and(|o| o.issues.is_empty())
    }
    pub fn project_asset_issues(&self) -> &[AssetIssue] {
        self.projects.opened.as_ref().map_or(&[], |o| &o.issues)
    }
    fn project_enqueue(&mut self, task: worker::Task) -> Result<(), String> {
        if self.projects.worker.is_none() {
            self.projects.worker = Some(worker::Worker::spawn()?);
        }
        // One running operation plus one replacement intent; never an unbounded queue.
        if !self.projects.pending.is_empty() {
            return Err(text("project-busy"));
        }
        self.projects.pending.push_back(task);
        Ok(())
    }
    pub fn open_project_path(&mut self, path: PathBuf) {
        self.next_import = self
            .next_import
            .checked_add(1)
            .expect("project tokens exhausted");
        let source = self.locator(path);
        self.action(UiAction::Request(CommandRequest::OpenProject {
            token: ProjectOpenToken(self.next_import),
            source,
        }));
    }
    pub fn cancel_project_open(&mut self) {
        self.projects.guarded_open = None;
        self.projects.approved_open = None;
        if let Some(token) = self.projects.latest.take() {
            let _ = self.session.fail_project_open(token);
        }
        self.projects.opened = None;
        self.projects
            .pending
            .retain(|t| !matches!(t, worker::Task::Open { .. }));
        self.projects.feedback.clear();
    }
    pub fn save_project_to(&mut self, path: PathBuf, save_as: bool) -> Result<(), String> {
        if self.projects.saving {
            return Err(text("project-busy"));
        }
        self.action(UiAction::FocusLost);
        let plan = self.packing_plan()?;
        self.action(UiAction::Request(CommandRequest::SetExportSettings {
            settings: plan,
        }));
        let destination = self.locator(path);
        self.action(UiAction::Request(if save_as {
            CommandRequest::SaveProjectAs { destination }
        } else {
            CommandRequest::SaveProject { destination }
        }));
        if self.projects.saving {
            Ok(())
        } else {
            Err(self.projects.feedback.clone())
        }
    }
    /// Save a copy of the document at `path` without adopting that file.
    pub(crate) fn save_project_copy_to(&mut self, path: PathBuf) -> Result<(), String> {
        if self.projects.saving {
            return Err(text("project-busy"));
        }
        self.projects.copy = true;
        let result = self.save_project_to(path, true);
        self.projects.copy = false;
        result
    }
    fn project_save_path(&self) -> PathBuf {
        self.projects.path.as_ref().map_or_else(
            || {
                let name = self
                    .projects
                    .name
                    .clone()
                    .unwrap_or_else(|| self.family_label());
                PathBuf::from(format!("{name}.texelith"))
            },
            |path| new_project_path(path.clone()),
        )
    }

    pub(crate) fn open_project_save_picker(&mut self) {
        self.projects.save_path = self.project_save_path().to_string_lossy().into_owned();
        self.projects.save_picker = true;
    }

    pub(crate) fn project_save_intent(&mut self, save_as: bool) {
        if !save_as && let Some(path) = self.projects.path.clone() {
            if let Err(e) = self.save_project_to(path, false) {
                self.projects.feedback = e;
            }
        } else if self.native_files.enabled {
            let suggested = self.project_save_path();
            let mut dialog = rfd::FileDialog::new()
                .set_title(text("save-as"))
                .add_filter(text("project-file-filter"), &["texelith"])
                .set_file_name(suggested.file_name().unwrap_or_default().to_string_lossy());
            if let Some(parent) = suggested.parent().filter(|p| !p.as_os_str().is_empty()) {
                dialog = dialog.set_directory(parent);
            }
            if let Some(path) = dialog.save_file()
                && let Err(error) = self.save_project_to(new_project_path(path), true)
            {
                self.projects.feedback = error;
            }
        } else {
            self.open_project_save_picker();
        }
    }

    pub(crate) fn route_project_effect(&mut self, effect: Effect) -> Option<Effect> {
        let retained = matches!(effect, Effect::OpenProject { .. }).then(|| effect.clone());
        let result = match effect {
            Effect::LoadModel { mesh, extent } => (|| {
                let path = self
                    .take_path(mesh.clone())
                    .ok_or_else(|| text("project-invalid-path"))?;
                self.project_enqueue(worker::Task::NewModel { mesh, extent, path })
            })(),
            Effect::OpenProject { token, source } => {
                self.projects.latest = Some(token);
                self.projects.opened = None;
                self.projects.pending_source = None;
                self.batch.interactive_import = None;
                self.projects
                    .pending
                    .retain(|t| !matches!(t, worker::Task::Open { .. }));
                self.take_path(source)
                    .ok_or_else(|| text("project-invalid-path"))
                    .and_then(|path| {
                        self.project_enqueue(worker::Task::Open {
                            token,
                            path,
                            overrides: BTreeMap::new(),
                            accepted: BTreeMap::new(),
                            source_quota: self.project_source_quota,
                        })
                    })
            }
            Effect::SaveProject { destination, .. } => (|| {
                if self.projects.saving {
                    return Err(text("project-busy"));
                }
                let path = self
                    .take_path(destination)
                    .ok_or_else(|| text("project-invalid-path"))?;
                let export = self
                    .session
                    .export_settings()
                    .cloned()
                    .ok_or_else(|| text("export-no-material"))?;
                let task = self.project_save_task(path, export, false)?;
                self.project_enqueue(task)?;
                self.projects.saving_copy = self.projects.copy;
                self.projects.saving = true;
                self.projects.saved_document_id = self.projects.document_id;
                Ok(())
            })(),
            other => return Some(other),
        };
        self.projects.feedback = result.err().unwrap_or_else(|| text("project-working"));
        retained
    }
    /// The save of the open document at `path`, ready for a worker: the
    /// authored graph and layers, assets, view and `export` settings.
    fn project_save_task(
        &self,
        path: PathBuf,
        export: ExportPlan,
        recovery: bool,
    ) -> Result<worker::Task, String> {
        let snapshot = self
            .project_snapshot()
            .ok_or_else(|| text("export-no-material"))?;
        let authored = self
            .session
            .layer_document()
            .ok_or_else(|| text("export-no-material"))?;
        let mut base = authored.base.clone();
        base.selected_output = snapshot.graph.selected_output_ref();
        let view = SavedView::from(self.session.view_state().clone());
        let document = ProjectFile {
            format: "texelith.project".into(),
            schema_version: texelith_core::PROJECT_SCHEMA_VERSION,
            kind: self.active,
            graph: base,
            layers: authored.layers.clone(),
            model: authored.model.clone(),
            assets: self.session.project_assets().to_vec(),
            export,
            view,
        };
        // Restore document-only layer metadata after graph migration.
        let metadata = self
            .session
            .layer_document()
            .into_iter()
            .flat_map(|doc| doc.layers.walk())
            .filter_map(|layer| {
                let mut metadata = worker::LayerMetadata::from_layer(layer)?;
                if let Some(provenance) = metadata.provenance.as_mut()
                    && let Some(path) = self.resolve_provenance(provenance)
                {
                    provenance.path = path.to_string_lossy().into_owned();
                }
                Some(metadata)
            })
            .collect();
        Ok(worker::Task::Save {
            recovery,
            path,
            old: self.projects.path.clone(),
            document: Box::new(document),
            metadata,
            source_paths: self.projects.source_paths.clone(),
            model_links: self
                .projects
                .model
                .as_ref()
                .map(|model| Box::new(model.links.clone())),
            revision: self.session.document_revision(),
            view_revision: self.session.view_revision(),
        })
    }

    /// A recovery copy of the open document at `path`. It dispatches no
    /// command and changes no state: the document keeps its own file, path
    /// and dirty flag. Unset export settings fall back to the current plan.
    pub(crate) fn recovery_job(&self, path: PathBuf) -> Result<RecoveryJob, String> {
        let export = match self.session.export_settings() {
            Some(settings) => settings.clone(),
            None => self.packing_plan()?,
        };
        self.project_save_task(path, export, true).map(RecoveryJob)
    }

    pub fn poll_project_io(&mut self) {
        self.effects
            .retain(|e| !matches!(e, Effect::OpenProject { .. } | Effect::SaveProject { .. }));
        if let Some(task) = self.projects.pending.pop_front() {
            let worker = self.projects.worker.as_ref().unwrap();
            match worker.send.try_send(task) {
                Ok(()) => self.projects.inflight += 1,
                Err(crossbeam_channel::TrySendError::Full(task)) => {
                    self.projects.pending.push_front(task)
                }
                Err(_) => {
                    self.projects.feedback = text("project-worker-closed");
                    self.projects.saving = false;
                }
            }
        }
        loop {
            let reply = self
                .projects
                .worker
                .as_ref()
                .and_then(|w| w.receive.try_recv().ok());
            let Some(reply) = reply else {
                break;
            };
            self.projects.inflight = self.projects.inflight.saturating_sub(1);
            match reply {
                worker::Reply::NewModel(mesh, extent, result) => {
                    self.projects.feedback = result
                        .and_then(|mut model| {
                            let relative_path = model
                                .path()
                                .file_name()
                                .and_then(std::ffi::OsStr::to_str)
                                .ok_or_else(|| text("project-invalid-path"))?
                                .to_owned();
                            self.action(UiAction::FocusLost);
                            let old = self.projects.model.as_ref();
                            let had_document = self.session.has_document();
                            let path_changed = old.is_some_and(|old| old.path() != model.path());
                            let revision = self.session.document_revision();
                            let previous_binding = self.session.model_binding().cloned();
                            if let Some(old) = old.filter(|old| old.hash == model.hash) {
                                model.imports = old.imports.clone();
                                model.links.maps.clone_from(&old.links.maps);
                            }
                            self.session
                                .complete_model_import(
                                    mesh,
                                    extent,
                                    MeshAssetRef {
                                        relative_path,
                                        content_hash: model.hash,
                                    },
                                )
                                .map_err(|error| error.to_string())?;
                            if !had_document {
                                self.new_project_document();
                                self.projects.source_paths.clear();
                                self.workspace.library_filter =
                                    crate::workspace::LibraryFilter::Smart;
                            } else if path_changed && revision == self.session.document_revision() {
                                self.session.mark_project_modified();
                            }
                            if let Some(binding) = previous_binding {
                                self.projects.remember_model(binding);
                            }
                            self.projects.model = Some(std::sync::Arc::new(*model));
                            self.workspace.mix.model.refresh_geometry();
                            self.reset_viewport_inspection();
                            self.workspace.clear_thumbnails();
                            self.workspace.inspector_open = Some(true);
                            self.preview.split_view = false;
                            self.preview.fit_pending = true;
                            self.preview.revision += 1;
                            self.sync_adapter();
                            self.render_revision += 1;
                            self.messages.toast =
                                Some((text("mix-model-loaded"), std::time::Instant::now()));
                            Ok(())
                        })
                        .err()
                        .unwrap_or_default();
                }
                worker::Reply::MeshMap(slot, result) => {
                    self.projects.feedback = result
                        .and_then(|(path, image)| self.finish_mesh_map_import(slot, path, image))
                        .err()
                        .unwrap_or_default();
                }
                worker::Reply::Opened(token, result) if self.projects.latest == Some(token) => {
                    match result {
                        Ok(opened) => self.route_opened_project(opened),
                        Err(error) => {
                            let _ = self.session.fail_project_open(token);
                            self.projects.latest = None;
                            self.projects.feedback = error;
                            self.input.feedback = None;
                        }
                    }
                }
                worker::Reply::Opened(..) => {}
                worker::Reply::Saved(result) => {
                    self.projects.saving = false;
                    let send = std::mem::take(&mut self.projects.sending_copy)
                        && self.projects.saved_document_id == self.projects.document_id;
                    let copy = std::mem::take(&mut self.projects.saving_copy);
                    match result {
                        Ok(saved) if copy => {
                            self.library_project_saved(&saved.path);
                            self.projects.feedback = saved
                                .warning
                                .unwrap_or_else(|| crate::workspace::labels::text("library-saved"));
                            if send {
                                self.send_saved_copy(saved.path);
                            }
                        }
                        Ok(saved) => {
                            if self.projects.saved_document_id != self.projects.document_id {
                                continue;
                            }
                            self.library_project_saved(&saved.path);
                            let clean = self
                                .session
                                .mark_project_saved(saved.revision, saved.view_revision);
                            self.session.set_project_assets(saved.assets);
                            self.projects.path = Some(saved.path);
                            self.projects.feedback = saved.warning.unwrap_or_else(|| {
                                text(if clean {
                                    "project-saved"
                                } else {
                                    "project-saved-edits"
                                })
                            });
                            if clean && self.input.pending.is_some() {
                                self.resolve_dirty(crate::input_locale::DirtyChoice::Discard);
                            }
                        }
                        Err(error) => self.projects.feedback = error,
                    }
                }
            }
        }
    }

    pub(crate) fn import_mesh_map(&mut self, slot: usize, path: PathBuf) {
        if !self.document_busy()
            && let Some(binding) = self.session.model_binding()
            && let Err(error) = self.project_enqueue(worker::Task::ImportMeshMap {
                slot,
                extent: binding.extent,
                path,
            })
        {
            self.projects.feedback = error;
        }
    }

    fn finish_mesh_map_import(
        &mut self,
        slot: usize,
        path: PathBuf,
        image: MeshMapImage,
    ) -> Result<(), String> {
        self.action(UiAction::FocusLost);
        let mut binding = self
            .session
            .model_binding()
            .ok_or_else(|| CommandError::NoDocument.to_string())?
            .clone();
        let relative_path = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or_else(|| text("project-invalid-path"))?
            .to_owned();
        let maps = &mut binding.mesh_maps;
        *[
            &mut maps.normal,
            &mut maps.curvature,
            &mut maps.ao,
            &mut maps.id,
        ]
        .into_iter()
        .nth(slot)
        .expect("mesh map slot") = MeshMapOrigin::Imported(MeshAssetRef {
            relative_path,
            content_hash: image.content_hash,
        });
        let revision = self.session.document_revision();
        let before = self.session.model_binding().expect("active model").clone();
        self.session
            .dispatch(CommandRequest::SetModelBinding {
                binding: Box::new(binding),
            })
            .map_err(|error| error.to_string())?;
        if revision != self.session.document_revision() {
            self.projects.remember_model(before);
        }
        let loaded = self.projects.model.as_mut().expect("active model");
        let loaded = std::sync::Arc::make_mut(loaded);
        let link_changed = loaded.links.maps[slot].as_ref() != Some(&path);
        let imports = std::sync::Arc::make_mut(&mut loaded.imports);
        let plane = [
            &mut imports.normal,
            &mut imports.curvature,
            &mut imports.ao,
            &mut imports.id,
        ];
        *plane.into_iter().nth(slot).expect("mesh map slot") = Some(image);
        loaded.links.maps[slot] = Some(path);
        if link_changed && revision == self.session.document_revision() {
            self.session.mark_project_modified();
        }
        self.workspace.mix.model.retry_bake = true;
        self.render_revision += 1;
        Ok(())
    }
    pub(crate) fn guarded_project_target(&self) -> Option<crate::controls::DocumentFamily> {
        self.projects
            .guarded_open
            .as_ref()
            .map(|opened| opened.document.kind)
    }

    fn route_opened_project(&mut self, opened: Box<Opened>) {
        let target = opened.document.kind;
        if self.active == target {
            self.action(UiAction::FocusLost);
        }
        self.projects.feedback.clear();
        if self.material_mode
            && self.family_dirty(target)
            && self.projects.approved_open != Some(opened.token)
        {
            self.input.pending = Some(crate::input_locale::CapturedIntent {
                intent: crate::input_locale::DropIntent::Project(opened.path.clone()),
                import_kind: self.workspace.material.import_kind,
                convention: self.workspace.material.normal_convention,
                linear_height: false,
            });
            self.projects.guarded_open = Some(opened);
        } else {
            self.accept_opened_project(*opened);
        }
    }

    pub(crate) fn accept_guarded_project(&mut self) -> bool {
        let Some(opened) = self.projects.guarded_open.take() else {
            return false;
        };
        self.accept_opened_project(*opened);
        true
    }

    fn accept_opened_project(&mut self, opened: Opened) {
        let target = opened.document.kind;
        if self.material_mode && self.active != target {
            self.cancel_project_open();
            self.activate_document(target);
            self.projects.latest = Some(opened.token);
            self.session
                .begin_project_open(opened.token)
                .expect("validated open token");
            let status = format!("{} · {}", self.family_label(), text("project-open-pending"));
            self.messages.toast = Some((status, std::time::Instant::now()));
        }
        self.projects.approved_open = Some(opened.token);
        if opened.issues.is_empty() && opened.uploads.is_empty() {
            self.finish_project_open(opened);
        } else {
            self.projects.opened = Some(opened);
        }
    }

    pub fn take_project_upload(&mut self) -> Option<TypedSourceUpload> {
        if self.projects.uploading.is_some() {
            return None;
        }
        let opened = self.projects.opened.as_mut()?;
        if !opened.issues.is_empty() {
            return None;
        }
        let upload = opened.uploads.pop_front()?;
        self.projects.uploading = Some((opened.token, upload.descriptor.content_hash));
        self.workspace.remember_mask_image(&upload);
        Some(upload)
    }
    pub(crate) fn start_project_upload(&mut self, gpu: &texelith_gpu::GpuWorker) {
        self.release_project_upload_pins(gpu);
        if self.projects.upload_pins.is_none()
            && let Some(opened) = &self.projects.opened
            && opened.issues.is_empty()
            && !opened.uploads.is_empty()
        {
            gpu.pin_sources(
                ImportToken(opened.token.0),
                opened
                    .uploads
                    .iter()
                    .map(|u| u.descriptor.content_hash)
                    .collect(),
            );
            self.projects.upload_pins = Some(opened.token);
        }
        let Some(upload) = self.take_project_upload() else {
            return;
        };
        match gpu.install_typed_source(upload.clone()) {
            Ok(()) => {}
            Err(error) if error.0 == "source upload Busy" => {
                self.projects.uploading = None;
                self.projects
                    .opened
                    .as_mut()
                    .unwrap()
                    .uploads
                    .push_front(upload);
            }
            Err(error) => self.fail_project_upload(error.to_string()),
        }
    }

    pub(crate) fn release_project_upload_pins(&mut self, gpu: &texelith_gpu::GpuWorker) {
        if let Some(token) = self.projects.upload_pins
            && self
                .projects
                .opened
                .as_ref()
                .is_none_or(|opened| opened.token != token)
        {
            gpu.unpin_sources(ImportToken(token.0));
            self.projects.upload_pins = None;
        }
    }
    pub fn ack_project_upload(&mut self, hash: [u8; 32]) -> bool {
        let Some((token, expected)) = self.projects.uploading else {
            return false;
        };
        if hash != expected {
            return false;
        }
        self.projects.uploading = None;
        let Some(opened) = self.projects.opened.as_ref().filter(|o| o.token == token) else {
            return true;
        };
        if !opened.uploads.is_empty() {
            return true;
        }
        let opened = self.projects.opened.take().unwrap();
        self.finish_project_open(opened);
        true
    }

    fn finish_project_open(&mut self, opened: Opened) {
        let source_paths = opened
            .document
            .assets
            .iter()
            .map(|asset| {
                (
                    source_key(asset.decoded_hash, asset.interpretation),
                    opened.assets[&asset.id].clone(),
                )
            })
            .collect::<Vec<_>>();
        // A recovery copy opens as the document it was taken from.
        let recovered = self.autosave.claim(&opened.path);
        let result = validate_project(opened.document)
            .map_err(|e| e.to_string())
            .and_then(|p| {
                self.session
                    .complete_project_open(opened.token, p)
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(_) => {
                self.reset_viewport_inspection();
                self.preview.fit_pending = false;
                self.preview.turntable = false;
                if recovered.is_none() {
                    self.remember_recent_project(&opened.path);
                }
                self.preview.mesh_hint = Default::default();
                self.projects.path = match &recovered {
                    Some(target) => target.original.clone(),
                    None => Some(opened.path),
                };
                self.projects.model = opened.model.map(std::sync::Arc::new);
                self.projects.model_sources.clear();
                self.workspace.mix.model.refresh_geometry();
                self.projects.source_paths = source_paths.into_iter().collect();
                self.projects.latest = None;
                self.projects.send_copy = None;
                self.projects.document_id += 1;
                self.input.feedback = None;
                if opened.changed {
                    // A changed linked source was explicitly accepted. Keep its new
                    // identity dirty until the user saves the updated recipe.
                    self.session.mark_project_modified();
                }
                self.workspace.clear_thumbnails();
                self.inspectors.cancel_transients();
                self.inspectors.paint_tool = None;
                if self.session.view_state().workspace != texelith_core::WorkspaceMode::Generate {
                    self.workspace.inspector_open = Some(true);
                }
                self.sync_adapter();
                self.render_revision += 1;
                self.export.packing.draft = None;
                self.export.packing.open = false;
                self.restore_project_export();
                self.projects.approved_open = None;
                self.projects.feedback = text("project-opened");
                if let Some(target) = recovered {
                    // Asset references were relative to the recovery copy;
                    // the next save rebuilds them from the absolute source
                    // paths, next to whichever file it writes.
                    self.session.set_project_assets(Vec::new());
                    self.session.mark_project_modified();
                    self.autosave_adopt(&target);
                    self.projects.name = Some(target.title);
                    self.projects.feedback = crate::autosave::recovered_text();
                }
                let status = format!("{} · {}", self.family_label(), self.projects.feedback);
                self.messages.toast = Some((status, std::time::Instant::now()));
            }
            Err(error) => self.projects.feedback = error,
        }
    }
    pub fn fail_project_upload(&mut self, error: String) {
        if let Some((token, _)) = self.projects.uploading.take()
            && self.projects.latest == Some(token)
        {
            self.cancel_project_open();
            self.projects.feedback = error;
        }
    }
    pub fn resolve_project_asset(&mut self, choice: AssetChoice) -> Result<(), String> {
        if matches!(choice, AssetChoice::Cancel) {
            self.cancel_project_open();
            return Ok(());
        }
        let opened = self
            .projects
            .opened
            .as_ref()
            .ok_or_else(|| text("project-no-relink"))?;
        let issue = opened
            .issues
            .first()
            .ok_or_else(|| text("project-no-relink"))?;
        let mut overrides = opened.assets.clone();
        let mut accepted = opened.accepted.clone();
        match choice {
            AssetChoice::UseChanged if issue.changed => {
                accepted.insert(
                    issue.id,
                    issue
                        .decoded_hash
                        .ok_or_else(|| text("project-no-relink"))?,
                );
            }
            AssetChoice::Relink(path) => {
                overrides.insert(issue.id, path);
                accepted.remove(&issue.id);
            }
            _ => return Err(text("project-no-relink")),
        };
        let task = worker::Task::Open {
            token: opened.token,
            path: opened.path.clone(),
            overrides,
            accepted,
            source_quota: self.project_source_quota,
        };
        self.projects.opened = None;
        self.project_enqueue(task)
    }
    fn restore_project_export(&mut self) {
        let Some(plan) = self.session.export_settings() else {
            return;
        };
        let graph = self.session.snapshot().unwrap().graph;
        let mut preset = ExportPreset {
            profile: plan.profile.clone(),
            size: plan.size,
            naming: plan.naming.clone(),
            padding: plan.padding,
            displacement: plan.displacement,
            outputs: vec![],
        };
        for output in &plan.outputs {
            let channels = output
                .channels
                .iter()
                .map(|channel| {
                    let source = match channel.source {
                        ChannelSource::Constant(v) => PresetChannelSource::Constant(v),
                        ChannelSource::Map(reference, component) => {
                            let map = graph
                                .material_outputs()
                                .unwrap()
                                .iter()
                                .find(|(_, r)| **r == reference)
                                .map(|(m, _)| *m)
                                .unwrap_or(reference.port.map_kind());
                            PresetChannelSource::Map {
                                map,
                                component,
                                missing: MissingMap::Error,
                            }
                        }
                    };
                    PresetChannelSpec {
                        source,
                        invert: channel.invert,
                        transfer: channel.transfer,
                    }
                })
                .collect();
            preset.outputs.push(PresetOutput {
                name: output.name.clone(),
                format: output.format,
                channels,
                quantization: output.quantization,
                import_hints: output.import_hints.clone(),
            });
        }
        self.export.options.preset = preset.profile.id.clone();
        self.export.options.size = preset.size;
        self.export.naming = None;
        self.export.packing.draft = Some(preset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_project_cancels_pending_fit_and_preserves_camera_on_entering_3d() {
        let mut c = Controls::new(true);
        c.start_mix(None, 1024);
        let camera = Camera {
            yaw: 1.2,
            pitch: 0.8,
            distance: 4.,
            target: [0.2, 0.3, 0.4],
        };
        let layers = c.session.layer_document().unwrap();
        let graph = c.session.snapshot().unwrap().graph;
        let document = ProjectFile {
            format: "texelith.project".into(),
            schema_version: PROJECT_SCHEMA_VERSION,
            kind: DocumentKind::Mix,
            graph: layers.base.clone(),
            layers: layers.layers.clone(),
            model: None,
            assets: vec![],
            export: BuiltinExportPresets
                .find("unreal-v1", 1)
                .unwrap()
                .bind(&graph, &[])
                .unwrap(),
            view: SavedView {
                mode: ViewMode::TwoD,
                camera,
                ..c.session.view_state().clone().into()
            },
        };
        let token = ProjectOpenToken(1);
        c.session.begin_project_open(token).unwrap();
        assert!(c.preview.fit_pending);
        c.preview.turntable = true;
        c.finish_project_open(Opened {
            token,
            path: PathBuf::from("saved-camera.texelith"),
            document,
            assets: Default::default(),
            uploads: Default::default(),
            issues: vec![],
            changed: false,
            accepted: Default::default(),
            model: None,
        });
        assert_eq!(c.session.view_state().camera, camera);
        assert!(!c.preview.fit_pending);
        assert!(!c.preview.turntable);
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        }));
        assert_eq!(c.session.view_state().mode, ViewMode::ThreeD);
        assert_eq!(c.session.view_state().camera, camera);
        assert!(!c.preview.fit_pending);
    }
}
