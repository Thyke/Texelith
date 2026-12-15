//! Synchronous document commands. Frontends execute effects and schedule snapshots.

use crate::document::{LayerDiff, MaskEdit};
use crate::{
    Brush, CaptureIdentity, CommandError, CommandId, CommandOutcome, CommandRequest, CoreError,
    Effect, EvaluationSnapshot, ExportCapture, ExportPlan, GestureId, Graph, ImportToken, LayerId,
    LayerKind, MapKind, MapView, MaterialDocument, Node, NodeId, NodeKind, ParameterAddress,
    ParameterDiff, ParameterValue, ViewState, validate_export_for_graph,
};
use history::{Gesture, HistoryDiff, groups_parameters, history_address};
use import::{ImportPurpose, PhotoKind, set_purpose};
use model::ModelState;
use stroke::{StrokeGesture, StrokePaint, StrokeStart};

mod dispatch;
mod document;
mod edit;
mod export;
mod history;
mod import;
mod layer;
mod mask;
mod model;
mod paint;
mod parameter;
mod photo;
mod project;
mod project_open;
mod stroke;
mod surface_import;
mod view;

/// A masked add waiting for its layer (A-1): the import token it waits for
/// (`None` for an add that installs at once), the mask and the layer name.
#[derive(Debug)]
struct LayerMask {
    token: Option<ImportToken>,
    mask: Box<crate::MaskStack>,
    name: Option<String>,
}

#[derive(Default)]
struct DispatchState {
    effects: Vec<Effect>,
    preview_changed: bool,
    document_changed: bool,
}

/// Authoritative document state, with no native I/O, pixels, or execution resources.
///
/// Frontends supply unique request/gesture tokens and dispatch serially. A failed
/// request leaves the document, pending import, gesture, and history untouched.
#[derive(Debug, Default)]
pub struct Session {
    batch: Option<crate::BatchJob>,
    last_batch_id: Option<u64>,
    document: Option<EvaluationSnapshot>,
    /// The edited layer document of a material; `document` holds its compilation.
    material: Option<MaterialDocument>,
    view: ViewState,
    export_settings: Option<ExportPlan>,
    export_active: bool,
    capture_a_snapshot: Option<EvaluationSnapshot>,
    capture_b_snapshot: Option<EvaluationSnapshot>,
    request_id: u64,
    document_revision: u64,
    saved_revision: u64,
    view_revision: u64,
    saved_view_revision: u64,
    pending_import: Option<(ImportToken, ImportPurpose)>,
    /// The mask the next added material layer takes (A-1), with the import
    /// token it waits for; `None` for an add that installs at once.
    layer_mask: Option<LayerMask>,
    pending_model: Option<(crate::OpaqueLocator, crate::Extent)>,
    pending_project_open: Option<crate::ProjectOpenToken>,
    project_assets: Vec<crate::AssetRef>,
    undo: Vec<HistoryDiff>,
    redo: Vec<HistoryDiff>,
    // Keep history discovery independent of the number of retained edits.
    undo_bytes: usize,
    redo_bytes: usize,
    gesture: Option<Gesture>,
    stroke: Option<StrokeGesture>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// Initializes from an owned, already validated graph and runtime generation.
    /// This is not a project-loading or graph-replacement command.
    pub fn from_snapshot(snapshot: EvaluationSnapshot) -> Self {
        Self {
            material: MaterialDocument::from_graph(&snapshot.graph),
            document: Some(snapshot),
            view: ViewState {
                displacement: crate::Displacement::for_new_document(),
                ..ViewState::default()
            },
            ..Self::default()
        }
    }

    /// The layer document the material graph is compiled from; `None` for a
    /// legacy graph or without a document.
    pub fn layer_document(&self) -> Option<&MaterialDocument> {
        self.material.as_ref()
    }

    /// Whether a masked add (A-1) is still waiting for its import.
    pub fn masked_add_pending(&self) -> bool {
        matches!(
            (&self.layer_mask, &self.pending_import),
            (Some(LayerMask { token: Some(token), .. }), Some((pending, _))) if token == pending
        )
    }

    pub fn batch(&self) -> Option<&crate::BatchJob> {
        self.batch.as_ref()
    }

    /// Complete worker phases without changing the visible document/history.
    pub fn batch_transition(
        &mut self,
        work: crate::BatchWorkId,
        state: crate::BatchState,
    ) -> Result<(), crate::BatchError> {
        self.batch
            .as_mut()
            .ok_or(crate::BatchError::StaleCompletion { received: work })?
            .transition(work, state)
    }

    pub fn batch_fail(
        &mut self,
        work: crate::BatchWorkId,
        error: String,
    ) -> Result<(), crate::BatchError> {
        self.batch
            .as_mut()
            .ok_or(crate::BatchError::StaleCompletion { received: work })?
            .fail(work, error)
    }

    pub fn retire_cancelled_batch(
        &mut self,
        work: crate::BatchWorkId,
    ) -> Result<(), crate::BatchError> {
        self.batch
            .as_mut()
            .ok_or(crate::BatchError::StaleCompletion { received: work })?
            .retire_cancelled(work)
    }

    /// Admit an already captured, preflighted job. IDs increase for the Session's
    /// lifetime, and submitted work must retire before its owner can be replaced.
    pub fn set_batch(&mut self, job: crate::BatchJob) -> Result<(), crate::BatchError> {
        if self
            .batch
            .as_ref()
            .is_some_and(|current| current.pending_work().is_some())
        {
            return Err(crate::BatchError::ActiveItem);
        }
        if self.last_batch_id.is_some_and(|id| job.id() <= id) {
            return Err(crate::BatchError::DuplicateJobId { id: job.id() });
        }
        self.last_batch_id = Some(job.id());
        self.batch = Some(job);
        Ok(())
    }

    pub fn export_settings(&self) -> Option<&ExportPlan> {
        self.export_settings.as_ref()
    }

    /// Report worker ownership through completion or cancellation cleanup.
    /// This runtime state does not change the document or its history.
    pub fn set_export_active(&mut self, active: bool) {
        self.export_active = active;
    }

    pub fn view_state(&self) -> &ViewState {
        &self.view
    }

    pub fn captured_a(&self) -> Option<&EvaluationSnapshot> {
        self.capture_a_snapshot.as_ref()
    }

    pub fn captured_b(&self) -> Option<&EvaluationSnapshot> {
        self.capture_b_snapshot.as_ref()
    }

    pub fn request_id(&self) -> u64 {
        self.request_id
    }

    pub fn document_revision(&self) -> u64 {
        self.document_revision
    }

    /// A frontend accepted new linked-asset identities after project validation.
    pub fn mark_project_modified(&mut self) {
        self.document_revision = self.document_revision.saturating_add(1);
    }

    /// Document edits require saving; preview-only changes persist on save but
    /// do not mark the document dirty.
    pub fn is_dirty(&self) -> bool {
        self.document_revision != self.saved_revision
    }

    /// Includes persisted preview changes without changing graph dirty semantics.
    pub fn has_unsaved_project(&self) -> bool {
        self.is_dirty() || self.view_revision != self.saved_view_revision
    }

    /// Legacy graph/export save completion. Persisted preview changes require
    /// `mark_project_saved` with the view revision captured by the save worker.
    pub fn mark_saved(&mut self, revision: u64) -> bool {
        if self.view_revision != self.saved_view_revision {
            return false;
        }
        self.mark_project_saved(revision, self.view_revision)
    }

    /// Persisted view revision, independent of graph/cache generations.
    pub fn view_revision(&self) -> u64 {
        self.view_revision
    }

    /// Complete a save of both graph/export state and persisted view state.
    pub fn mark_project_saved(&mut self, revision: u64, view_revision: u64) -> bool {
        if self.document.is_some()
            && revision == self.document_revision
            && view_revision == self.view_revision
        {
            self.saved_revision = revision;
            self.saved_view_revision = view_revision;
            true
        } else {
            false
        }
    }

    pub fn has_document(&self) -> bool {
        self.document.is_some()
    }

    pub fn snapshot(&self) -> Option<EvaluationSnapshot> {
        self.document.clone()
    }

    fn next_generation(&self) -> Result<u64, CommandError> {
        self.document
            .as_ref()
            .map_or(0, |document| document.generation)
            .checked_add(1)
            .ok_or(CommandError::GenerationOverflow)
    }

    fn require_document(&self) -> Result<&EvaluationSnapshot, CommandError> {
        self.document.as_ref().ok_or(CommandError::NoDocument)
    }

    fn map_view(&self, map: MapKind) -> Result<MapView, CommandError> {
        let graph = &self.require_document()?.graph;
        if !graph
            .material_outputs()
            .is_some_and(|outputs| outputs.contains_key(&map))
        {
            return Err(CoreError::InvalidMaterial("map is not present").into());
        }
        Ok(self.view.maps.get(&map).copied().unwrap_or_default())
    }

    fn set_map(&mut self, map: MapKind, after: MapView) -> Result<bool, CommandError> {
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        let before = self.map_view(map)?;
        if before == after {
            return Ok(false);
        }
        self.view.maps.insert(map, after);
        self.commit_diff(HistoryDiff::Map { map, before, after });
        Ok(true)
    }

    fn ensure_unlocked(&self, node: NodeId) -> Result<(), CommandError> {
        let graph = &self.require_document()?.graph;
        if graph.material_outputs().is_some_and(|outputs| {
            outputs.iter().any(|(map, output)| {
                output.node == node && self.view.maps.get(map).is_some_and(|state| state.locked)
            })
        }) {
            return Err(CoreError::InvalidMaterial("map is locked").into());
        }
        Ok(())
    }

    fn capture(&self) -> Result<CaptureIdentity, CommandError> {
        Ok(CaptureIdentity {
            generation: self.require_document()?.generation,
            document_revision: self.document_revision,
            request_id: self.request_id,
        })
    }

    fn export_output(&self, map: MapKind) -> Result<NodeId, CommandError> {
        let graph = &self
            .document
            .as_ref()
            .ok_or(CommandError::NoDocument)?
            .graph;
        if let Some(outputs) = graph.material_outputs() {
            return outputs
                .get(&map)
                .map(|output| output.node)
                .ok_or(CommandError::Disabled(CommandId::SavePng));
        }
        let matches = |node: &&Node| {
            node.params.kind() != NodeKind::Source && node.params.output_kind() == map
        };
        let mut current = graph.node(graph.selected_output());
        while let Some(node) = current {
            if matches(&node) {
                return Ok(node.id);
            }
            current = node.input.and_then(|id| graph.node(id));
        }
        graph
            .topological_nodes()
            .into_iter()
            .rev()
            .find(matches)
            .map(|node| node.id)
            .ok_or(CommandError::Disabled(CommandId::SavePng))
    }

    fn outcome(&self, effects: Vec<Effect>, changed: bool) -> CommandOutcome {
        CommandOutcome {
            effects,
            snapshot: if changed { self.snapshot() } else { None },
            history: self.history(),
            availability: self.availability(),
        }
    }
}
