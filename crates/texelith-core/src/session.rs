//! Synchronous document commands. Frontends execute effects and schedule snapshots.

use crate::document::{LayerDiff, MaskEdit};
use crate::stroke::StrokeBuilder;
use crate::{
    Brush, BrushSample, BrushStroke, CaptureIdentity, CommandAvailability, CommandError, CommandId,
    CommandOutcome, CommandRequest, CoreError, Effect, EvaluationSnapshot, ExportCapture,
    ExportPlan, GestureId, Graph, HistoryState, ImportToken, LayerId, LayerKind, MapKind, MapView,
    MaterialDocument, MaterialNode, MaterialNodeParams, Node, NodeId, NodeKind, NodeParams,
    PaintStroke, PaintValues, ParameterAddress, ParameterDiff, ParameterValue, SourceDescriptor,
    StrokeId, ViewState, command_descriptors, validate_export_for_graph,
};
use std::borrow::Cow;

#[derive(Clone, Debug)]
struct StrokeDiff<T> {
    node: NodeId,
    index: usize,
    stroke: T,
    before_digest: [u8; 32],
    after_digest: [u8; 32],
}

#[derive(Clone, Debug)]
enum HistoryDiff {
    /// A layer inserted, removed, moved, or changed in place (its mask).
    Layer(Box<LayerDiff>),
    Tag {
        node: LayerId,
        before: Option<crate::TagColour>,
        after: Option<crate::TagColour>,
    },
    Name {
        node: LayerId,
        before: Option<String>,
        after: Option<String>,
    },
    Arrangement {
        start: usize,
        before: Box<Arrangement>,
        after: Box<Arrangement>,
    },
    MaterialOptions {
        before: (bool, bool),
        after: (bool, bool),
    },
    Intent {
        before: crate::MaterialIntent,
        after: crate::MaterialIntent,
        previous_size: Option<crate::SizePolicy>,
        previous_tiles: crate::Tiles,
        previous_pom: crate::Pom,
    },
    ExportSettings {
        before: Option<ExportPlan>,
        after: Option<ExportPlan>,
    },
    Parameter(ParameterDiff),
    Parameters(Vec<ParameterDiff>),
    LayerImage {
        layer: NodeId,
        before: SourceDescriptor,
        after: SourceDescriptor,
    },
    Stroke(StrokeDiff<BrushStroke>),
    PaintStroke(StrokeDiff<PaintStroke>),
    Map {
        map: MapKind,
        before: MapView,
        after: MapView,
    },
}

#[derive(Clone, Debug)]
struct Arrangement {
    layers: Vec<crate::Layer>,
    output: crate::OutputRef,
    selected: Option<NodeId>,
    export: Option<ExportPlan>,
}

impl From<ParameterDiff> for HistoryDiff {
    fn from(diff: ParameterDiff) -> Self {
        Self::Parameter(diff)
    }
}

impl HistoryDiff {
    fn byte_count(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::MaterialOptions { .. } | Self::Intent { .. } | Self::Tag { .. } => 0,
                Self::Name { before, after, .. } => {
                    before.iter().chain(after).map(String::capacity).sum()
                }
                Self::Layer(diff) => diff.byte_count(),
                Self::Arrangement { before, after, .. } => {
                    2 * size_of::<Arrangement>()
                        + before
                            .layers
                            .iter()
                            .chain(&after.layers)
                            .map(crate::Layer::owned_bytes)
                            .sum::<usize>()
                        + before
                            .export
                            .iter()
                            .chain(&after.export)
                            .map(ExportPlan::owned_bytes)
                            .sum::<usize>()
                }
                Self::Parameter(diff) => diff.byte_count() - size_of::<ParameterDiff>(),
                Self::Parameters(diffs) => diffs.iter().map(ParameterDiff::byte_count).sum(),
                Self::LayerImage { .. } => 0,
                Self::Stroke(diff) => diff.stroke.owned_bytes(),
                Self::PaintStroke(diff) => diff.stroke.stroke.owned_bytes(),
                Self::Map { .. } => 0,
                Self::ExportSettings { before, after } => before
                    .iter()
                    .chain(after)
                    .map(ExportPlan::owned_bytes)
                    .sum(),
            }
    }
}

#[derive(Clone, Copy)]
enum StrokeEdit {
    Insert,
    Replace,
    Remove,
}

impl StrokeEdit {
    fn apply<T>(self, strokes: &mut Vec<T>, index: usize, value: impl FnOnce() -> T) {
        match self {
            Self::Insert => strokes.insert(index, value()),
            Self::Replace => strokes[index] = value(),
            Self::Remove => {
                strokes.remove(index);
            }
        }
    }
}

#[derive(Debug)]
struct StrokeGesture {
    node: NodeId,
    index: usize,
    before_digest: [u8; 32],
    builder: StrokeBuilder,
    paint: Option<StrokePaint>,
}

#[derive(Clone, Copy, Debug)]
struct StrokePaint {
    values: PaintValues,
    erase: bool,
    clone: Option<crate::CloneSource>,
}

enum StrokeStart {
    Uv(BrushSample),
    Projected(crate::ProjectedStroke),
}

#[derive(Debug)]
struct Gesture {
    id: GestureId,
    grouped: bool,
    diffs: Vec<ParameterDiff>,
    /// An item gesture has a local ID. A legacy slider on an authored stack
    /// captures the same layer diff, with its parameter address in `diffs`.
    item: Option<(Option<u64>, Box<LayerDiff>)>,
}

impl Gesture {
    fn changed(&self) -> bool {
        if let Some((_, diff)) = &self.item {
            return diff
                .changed
                .as_deref()
                .is_some_and(|after| after != &diff.layer);
        }
        self.diffs.iter().any(|diff| diff.before != diff.after)
    }

    fn history_diff(&self) -> HistoryDiff {
        if let Some((_, diff)) = &self.item {
            return HistoryDiff::Layer(diff.clone());
        }
        let mut diffs = self.diffs.iter().filter(|diff| diff.before != diff.after);
        let first = diffs.next().expect("changed gesture");
        if let Some(second) = diffs.next() {
            HistoryDiff::Parameters([first, second].into_iter().chain(diffs).cloned().collect())
        } else {
            HistoryDiff::Parameter(first.clone())
        }
    }
}

fn groups_parameters(node: Option<&MaterialNode>) -> bool {
    // Later layer kinds can opt in here after their parameters support grouped replay.
    node.is_some_and(|node| {
        matches!(
            node.params,
            MaterialNodeParams::DecalLayer { .. }
                | MaterialNodeParams::MaterialLayer { .. }
                | MaterialNodeParams::SmartMask { .. }
        )
    })
}

fn history_address(mut address: ParameterAddress) -> ParameterAddress {
    // A channel's enable switch and scalar both edit the same stored value.
    if let Some((enabled, _)) = address.parameter.decal_channel_ids() {
        address.parameter = enabled;
    }
    address
}

fn restore_address(mut address: ParameterAddress, value: &ParameterValue) -> ParameterAddress {
    if let Some((enabled, scalar)) = address.parameter.decal_channel_ids() {
        address.parameter = if matches!(value, ParameterValue::Bool(_)) {
            enabled
        } else {
            scalar
        };
    }
    address
}

#[derive(Clone, Debug, PartialEq)]
enum ImportPurpose {
    MaskPreset {
        node: NodeId,
        mask: Box<crate::MaskStack>,
        revision: u64,
        expected: std::collections::BTreeMap<crate::AssetId, SourceDescriptor>,
    },
    MaskImage {
        node: NodeId,
        replace: Option<u64>,
        revision: u64,
    },
    Group {
        group: Box<crate::Layer>,
        above: Option<NodeId>,
        expected: std::collections::BTreeMap<crate::AssetId, SourceDescriptor>,
    },
    Set {
        channels: u8,
        convention: Option<crate::NormalConvention>,
    },
    Map {
        node: NodeId,
        channel: crate::OutputPort,
    },
    /// A whole set replacing the maps of an imported layer.
    Update {
        node: NodeId,
        channels: u8,
        convention: Option<crate::NormalConvention>,
    },
    Document,
    Layer {
        kind: PhotoKind,
        replace: Option<NodeId>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhotoKind {
    Decal,
    Material,
}

fn set_purpose<T>(maps: &crate::SurfaceMaps<T>) -> Result<ImportPurpose, CoreError> {
    let channels = crate::layers::STACK_CHANNELS
        .iter()
        .enumerate()
        .fold(0, |bits, (i, p)| {
            bits | (u8::from(maps.iter().any(|(channel, _)| channel == *p)) << i)
        });
    if channels == 0 {
        return Err(CoreError::InvalidMaterial("empty imported surface"));
    }
    Ok(ImportPurpose::Set {
        channels: channels
            | (u8::from(maps.coverage.is_some()) << 6)
            | (u8::from(maps.opacity.is_some()) << 7),
        convention: maps.normal.as_ref().map(|(_, c)| *c),
    })
}

impl PhotoKind {
    fn image(
        self,
        material: Option<&MaterialDocument>,
        layer: NodeId,
    ) -> Result<&SourceDescriptor, CoreError> {
        let kind = material
            .and_then(|m| m.layers.layer(LayerId(layer.0)))
            .map(|l| &l.kind);
        match (self, kind) {
            (Self::Decal, Some(LayerKind::Decal { image, .. })) => Ok(&image.source),
            (
                Self::Material,
                Some(LayerKind::Material {
                    source: crate::SurfaceSource::Generated { photo, .. },
                    ..
                }),
            ) => Ok(&photo.source),
            (Self::Decal, _) => Err(CoreError::InvalidMaterial("target must be a decal layer")),
            (Self::Material, _) => Err(CoreError::InvalidMaterial(
                "target must be a material layer",
            )),
        }
    }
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
            ..Self::default()
        }
    }

    /// The layer document the material graph is compiled from; `None` for a
    /// legacy graph or without a document.
    pub fn layer_document(&self) -> Option<&MaterialDocument> {
        self.material.as_ref()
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

    pub fn history(&self) -> HistoryState {
        HistoryState {
            undo_entries: self.undo.len(),
            redo_entries: self.redo.len(),
            byte_count: self.undo_bytes
                + self.redo_bytes
                + self.gesture.as_ref().map_or(0, |gesture| {
                    gesture
                        .diffs
                        .iter()
                        .map(ParameterDiff::byte_count)
                        .sum::<usize>()
                        + gesture.item.as_ref().map_or(0, |(_, d)| d.byte_count())
                })
                + self.stroke.as_ref().map_or(0, |stroke| {
                    size_of::<StrokeGesture>() - size_of::<StrokeBuilder>()
                        + stroke.builder.byte_count()
                }),
            active_gesture: self.gesture.as_ref().map(|gesture| gesture.id),
            active_stroke: self.stroke.as_ref().map(|stroke| stroke.builder.stroke.id),
        }
    }

    /// Runtime prerequisites; payload validation and generation checks still run
    /// during dispatch. Redo considers the branch after an implicit gesture commit.
    pub fn availability(&self) -> Vec<CommandAvailability> {
        command_descriptors()
            .iter()
            .map(|descriptor| CommandAvailability {
                id: descriptor.id,
                enabled: self.enabled(descriptor.id),
            })
            .collect()
    }

    fn enabled(&self, id: CommandId) -> bool {
        let changed = self.gesture.as_ref().is_some_and(Gesture::changed) || self.stroke.is_some();
        match id {
            CommandId::SendToMix => self.material.is_some() && matches!(self.view.workspace, crate::WorkspaceMode::Generate | crate::WorkspaceMode::Tile),
            CommandId::BatchStart => self.batch.as_ref().is_some_and(crate::BatchJob::can_start),
            CommandId::BatchCancel => self.batch.as_ref().is_some_and(crate::BatchJob::can_cancel),
            CommandId::BatchRetryFailed => self.batch.as_ref().is_some_and(crate::BatchJob::can_retry_failed) && self.last_batch_id != Some(u64::MAX),
            CommandId::NewFromImage | CommandId::NewMix | CommandId::NewModel | CommandId::OpenProject | CommandId::SetWorkspace => true,
            CommandId::SetBaseSolid => self.stroke.is_none() && self.material.as_ref().and_then(MaterialDocument::base_solid).is_some(),
            CommandId::CancelExport => self.export_active,
            CommandId::SetExportSettings | CommandId::SaveExportPreset | CommandId::SaveProject | CommandId::SaveProjectAs => self.document.is_some(),
            CommandId::RequestExport => self.document.is_some() && self.export_settings.is_some(),
            CommandId::SetVisible | CommandId::SetLocked | CommandId::SetMode | CommandId::SetMesh | CommandId::SetLight | CommandId::SetTiles | CommandId::SetPom | CommandId::SetCamera | CommandId::CaptureA | CommandId::CaptureB | CommandId::SetSplit => self.document.is_some(),
            CommandId::SetParameter => self.document.is_some() && self.stroke.is_none(),
            CommandId::SelectOutput => self.document.is_some(),
            CommandId::ConfigureMaterial | CommandId::SetMaterialIntent | CommandId::InspectSeams | CommandId::SelectMap => self
                .document
                .as_ref()
                .is_some_and(|snapshot| snapshot.graph.is_material()),
            CommandId::SavePng => self.document.as_ref().is_some_and(|snapshot| {
                if snapshot.graph.is_material() { return true; }
                snapshot
                    .graph
                    .nodes()
                    .iter()
                    .any(|node| node.params.kind() != NodeKind::Source)
            }),
            CommandId::BeginGesture => self.document.is_some() && self.gesture.is_none() && self.stroke.is_none(),
            // Adding an item to a layer without a mask creates the mask.
            CommandId::EditMaskItem => self.stroke.is_none() && self.gesture.as_ref().is_none_or(|g| matches!(g.item, Some((Some(_), _)))) &&
                self.material.as_ref().is_some_and(|m| m.layers.walk().any(|l| l.supports_mask())),
            CommandId::AddMask | CommandId::RemoveMask | CommandId::SetMaskSource => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| m.layers.walk().any(|l|
                    l.supports_mask() && (l.mask.is_none() == (id == CommandId::AddMask)))),
            CommandId::CommitGesture | CommandId::CancelGesture => self.gesture.is_some(),
            CommandId::AddPaintLayer | CommandId::AddDecalLayer => self.gesture.is_none() && self.stroke.is_none()
                && self.document.as_ref().is_some_and(|d| d.graph.is_material()),
            CommandId::AddMaterialLayer | CommandId::AddMaterialSet | CommandId::AddMaterialSolid | CommandId::AddMaterialNoise | CommandId::AddMaterialLiquid | CommandId::InsertGroup => self.gesture.is_none() && self.stroke.is_none()
                && self.document.as_ref().and_then(|d| d.graph.material_outputs())
                    .is_some_and(|outputs| outputs.contains_key(&MapKind::Height)),
            CommandId::ReplaceMaterialPhoto => self.gesture.is_none() && self.stroke.is_none()
                && self.document.as_ref().is_some_and(|d| d.graph.material_nodes().iter()
                    .any(|n| matches!(n.params, MaterialNodeParams::MaterialLayer { surface: crate::SurfaceBinding::Generated, .. }))),
            CommandId::ReplaceMaterialMap | CommandId::UpdateMaterialSet => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| m.layers.walk().any(|l| matches!(l.kind, LayerKind::Material { source: crate::SurfaceSource::Imported(_), .. }))),
            CommandId::ReplaceDecalImage => self.gesture.is_none() && self.stroke.is_none()
                && self.document.as_ref().is_some_and(|d| d.graph.material_nodes().iter()
                    .any(|node| matches!(node.params, MaterialNodeParams::DecalLayer { .. }))),
            CommandId::SelectLayer => self.document.as_ref().is_some_and(|d| d.graph.is_material()),
            CommandId::UngroupLayer => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| m.layers.layers.iter().any(|l| matches!(l.kind, LayerKind::Group { .. }))),
            CommandId::RemoveLayer | CommandId::RenameLayer | CommandId::DuplicateLayer | CommandId::MoveLayer | CommandId::GroupLayers | CommandId::SetClip | CommandId::SetLayerTag => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| !m.layers.is_empty()),
            CommandId::BeginPaintStroke =>
                self.gesture.is_none() && self.stroke.is_none() && self.document.as_ref()
                    .is_some_and(|d| d.graph.material_nodes().iter().any(|n| matches!(n.params, MaterialNodeParams::PaintLayer { .. }))),
            CommandId::BeginStroke => self.gesture.is_none() && self.stroke.is_none() && self.document.as_ref().is_some_and(|snapshot| snapshot.graph.material_nodes().iter().any(|node| matches!(&node.params, MaterialNodeParams::PaintMask { stroke_digest, strokes, .. } if !strokes.is_empty() || *stroke_digest == [0; 32]))),
            CommandId::BeginMaskStroke => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| m.layers.walk().any(|l| l.mask.as_ref()
                    .is_some_and(|s| s.items.iter().any(|i| s.paint_node(i.id).is_some())))),
            CommandId::AppendStroke | CommandId::CommitStroke | CommandId::CancelStroke => self.stroke.is_some(),
            CommandId::Undo => changed || !self.undo.is_empty(),
            CommandId::Redo => !changed && !self.redo.is_empty(),
        }
    }

    pub fn dispatch(&mut self, request: CommandRequest) -> Result<CommandOutcome, CommandError> {
        let persisted_view_before = crate::SavedView::from(self.view.clone());
        let mut effects = Vec::new();
        let previous_generation = self.document.as_ref().map(|d| d.generation);
        let mut preview_changed = false;
        let mut document_changed = false;
        let changed = match request {
            CommandRequest::SaveProject { ref destination }
            | CommandRequest::SaveProjectAs { ref destination } => {
                self.document.as_ref().ok_or(CommandError::NoDocument)?;
                effects.push(Effect::SaveProject {
                    destination: destination.clone(),
                    save_as: matches!(request, CommandRequest::SaveProjectAs { .. }),
                });
                false
            }
            CommandRequest::OpenProject { token, source } => {
                self.begin_project_open(token)?;
                effects.push(Effect::OpenProject { token, source });
                false
            }
            CommandRequest::SendToMix {} => {
                if !self.enabled(CommandId::SendToMix) {
                    return Err(CommandError::Disabled(CommandId::SendToMix));
                }
                effects.push(Effect::SendToMix);
                false
            }
            CommandRequest::NewMix { base, extent } => {
                if !matches!(extent, 1024 | 2048 | 4096) {
                    return Err(CoreError::InvalidMaterial("unsupported mix resolution").into());
                }
                let graph = crate::material::material_from_solid(
                    base,
                    crate::Extent::new(extent, extent)?,
                )?;
                return self.install_import(graph, crate::WorkspaceMode::Mix);
            }
            CommandRequest::NewModel { mesh, extent } => {
                extent.validate()?;
                self.pending_import = None;
                self.pending_project_open = None;
                self.pending_model = Some((mesh.clone(), extent));
                effects.push(Effect::LoadModel { mesh, extent });
                false
            }
            CommandRequest::SetBaseSolid { values, gesture } => {
                let (node, _) = self
                    .material
                    .as_ref()
                    .and_then(MaterialDocument::base_solid)
                    .ok_or(CommandError::Disabled(CommandId::SetBaseSolid))?;
                return self.dispatch(CommandRequest::SetParameter {
                    address: ParameterAddress {
                        node,
                        parameter: crate::ParameterId::BaseSolid,
                    },
                    value: ParameterValue::Solid(values),
                    gesture,
                });
            }
            CommandRequest::NewFromImage { token, source } => {
                self.pending_model = None;
                self.pending_import = Some((token, ImportPurpose::Document));
                self.pending_project_open = None;
                effects.push(Effect::LoadImage { token, source });
                false
            }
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
            CommandRequest::AddDecalLayer { token, source } => {
                effects.push(self.request_layer_photo(PhotoKind::Decal, None, token, source)?);
                false
            }
            CommandRequest::AddMaterialLayer { token, source } => {
                effects.push(self.request_layer_photo(PhotoKind::Material, None, token, source)?);
                false
            }
            CommandRequest::InsertGroup {
                token,
                group,
                assets,
                mut files,
                above,
            } => {
                self.require_surface_edit(CommandId::InsertGroup)?;
                group.validate_group_assets(&assets)?;
                if files.len() != assets.len() {
                    return Err(CoreError::InvalidMaterial("incorrect smart material files").into());
                }
                let sources = group.smart_sources();
                let mut imports = std::collections::BTreeMap::new();
                let mut expected = std::collections::BTreeMap::new();
                for asset in assets {
                    let (descriptor, convention) = sources
                        .iter()
                        .copied()
                        .find(|(s, _)| {
                            s.content_hash == asset.decoded_hash
                                && s.interpretation == asset.interpretation
                        })
                        .ok_or(CoreError::InvalidMaterial(
                            "unexpected smart material asset",
                        ))?;
                    let source = files
                        .remove(&asset.id)
                        .ok_or(CoreError::InvalidMaterial("missing smart material file"))?;
                    expected.insert(asset.id, descriptor.clone());
                    imports.insert(
                        asset.id,
                        crate::GroupAssetFile {
                            source,
                            expected: descriptor.clone(),
                            convention,
                        },
                    );
                }
                if imports.is_empty() {
                    self.insert_group(*group, above)?;
                    self.pending_import = None;
                    self.pending_project_open = None;
                    true
                } else {
                    self.pending_import = Some((
                        token,
                        ImportPurpose::Group {
                            group,
                            above,
                            expected,
                        },
                    ));
                    self.pending_project_open = None;
                    effects.push(Effect::LoadGroupAssets {
                        token,
                        files: imports,
                    });
                    false
                }
            }
            CommandRequest::LoadMaskPreset {
                node,
                token,
                mask,
                files,
            } => {
                self.require_surface_edit(CommandId::EditMaskItem)?;
                mask.validate()?;
                if files.len() > 64
                    || mask
                        .images()
                        .any(|i| !files.values().any(|f| f.expected == i.source))
                    || files
                        .values()
                        .any(|f| !mask.images().any(|i| i.source == f.expected))
                {
                    return Err(CoreError::InvalidMaterial("incorrect mask preset assets").into());
                }
                self.pending_import = None;
                self.pending_project_open = None;
                if files.is_empty() {
                    self.install_mask_preset(node, *mask)?;
                    true
                } else {
                    let expected = files
                        .iter()
                        .map(|(id, f)| (*id, f.expected.clone()))
                        .collect();
                    self.pending_import = Some((
                        token,
                        ImportPurpose::MaskPreset {
                            node,
                            mask,
                            revision: self.document_revision,
                            expected,
                        },
                    ));
                    effects.push(Effect::LoadGroupAssets { token, files });
                    false
                }
            }
            CommandRequest::AddMaterialSet { token, files } => {
                self.require_surface_edit(CommandId::AddMaterialSet)?;
                let purpose = set_purpose(&files)?;
                self.pending_import = Some((token, purpose));
                self.pending_project_open = None;
                effects.push(Effect::LoadMaterialSet {
                    token,
                    files: *files,
                });
                false
            }
            CommandRequest::UpdateMaterialSet { node, token, files } => {
                self.require_surface_edit(CommandId::UpdateMaterialSet)?;
                self.imported_maps(node)?;
                let ImportPurpose::Set {
                    channels,
                    convention,
                } = set_purpose(&files)?
                else {
                    unreachable!("set purpose");
                };
                self.pending_import = Some((
                    token,
                    ImportPurpose::Update {
                        node,
                        channels,
                        convention,
                    },
                ));
                self.pending_project_open = None;
                effects.push(Effect::LoadMaterialSet {
                    token,
                    files: *files,
                });
                false
            }
            CommandRequest::ReplaceMaterialMap {
                node,
                channel,
                token,
                source,
            } => {
                self.require_surface_edit(CommandId::ReplaceMaterialMap)?;
                let (_, maps) = self.imported_maps(node)?;
                if !maps.iter().any(|(p, _)| p == channel) {
                    return Err(CoreError::InvalidMaterial("target map is absent").into());
                }
                let convention = maps
                    .normal
                    .as_ref()
                    .filter(|_| channel == crate::OutputPort::Normal)
                    .map(|(_, c)| *c);
                self.pending_import = Some((token, ImportPurpose::Map { node, channel }));
                self.pending_project_open = None;
                effects.push(Effect::LoadMaterialMap {
                    token,
                    source,
                    channel,
                    convention,
                });
                false
            }
            CommandRequest::AddMaterialSolid { values } => {
                self.require_surface_edit(CommandId::AddMaterialSolid)?;
                self.insert_surface(|_| Ok(crate::SurfaceSource::Solid(values)))?;
                true
            }
            CommandRequest::AddMaterialNoise { values } => {
                self.require_surface_edit(CommandId::AddMaterialNoise)?;
                self.insert_surface(|_| Ok(crate::SurfaceSource::Noise(values)))?;
                true
            }
            CommandRequest::AddMaterialLiquid { values } => {
                self.require_surface_edit(CommandId::AddMaterialLiquid)?;
                self.insert_surface(|_| Ok(crate::SurfaceSource::Liquid(values)))?;
                true
            }
            CommandRequest::ReplaceDecalImage {
                node,
                token,
                source,
            } => {
                effects.push(self.request_layer_photo(
                    PhotoKind::Decal,
                    Some(node),
                    token,
                    source,
                )?);
                false
            }
            CommandRequest::ReplaceMaterialPhoto {
                node,
                token,
                source,
            } => {
                effects.push(self.request_layer_photo(
                    PhotoKind::Material,
                    Some(node),
                    token,
                    source,
                )?);
                false
            }
            CommandRequest::AddMask { node }
            | CommandRequest::RemoveMask { node }
            | CommandRequest::SetMaskSource { node, .. } => {
                if self.stroke.is_some() || self.gesture.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                let edit = match request {
                    CommandRequest::AddMask { .. } => MaskEdit::Add,
                    CommandRequest::SetMaskSource { source, .. } => MaskEdit::Source(source),
                    _ => MaskEdit::Remove,
                };
                self.require_document()?;
                let material = self.material.as_ref().ok_or(CoreError::InvalidMaterial(
                    "smart masks require a material graph",
                ))?;
                if let Some(changed) = crate::document::edit_mask(material, node, edit)? {
                    let index = material.layers.position(changed.id).expect("edited layer");
                    let diff = HistoryDiff::Layer(Box::new(LayerDiff {
                        from: Some(index),
                        to: Some(index),
                        layer: material.layers.at(index).clone(),
                        changed: Some(Box::new(changed)),
                    }));
                    self.change_diff(&diff, true)?;
                    self.commit_diff(diff);
                    true
                } else {
                    false
                }
            }
            CommandRequest::EditMaskItem { node, edit } => self.edit_mask_item(node, edit)?,
            CommandRequest::ImportMaskImage {
                node,
                replace,
                token,
                source,
            } => {
                self.require_surface_edit(CommandId::EditMaskItem)?;
                self.pending_import = Some((
                    token,
                    ImportPurpose::MaskImage {
                        node,
                        replace,
                        revision: self.document_revision,
                    },
                ));
                self.pending_project_open = None;
                effects.push(Effect::LoadMaterialMap {
                    token,
                    source,
                    channel: crate::OutputPort::Mask,
                    convention: None,
                });
                false
            }
            CommandRequest::AddPaintLayer {} => {
                let graph = &self.require_document()?.graph;
                let material = self
                    .material
                    .as_ref()
                    .ok_or(CoreError::InvalidMaterial("layers require a material"))?;
                let layer = crate::document::new_paint(material, graph)?;
                let id = layer.id.node();
                let index = material.layers.layers.len();
                self.edit_layer(LayerDiff {
                    from: None,
                    to: Some(index),
                    layer,
                    changed: None,
                })?;
                self.view.selected_layer = Some(id);
                true
            }
            CommandRequest::SetLayerTag { node, tag } => {
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                let id = LayerId(node.0);
                let layer = self
                    .material
                    .as_mut()
                    .and_then(|m| m.layers.layer_mut(id))
                    .ok_or(CoreError::MissingNode(node))?;
                let before = std::mem::replace(&mut layer.tag, tag);
                document_changed = before != tag;
                if document_changed {
                    self.commit_diff(HistoryDiff::Tag {
                        node: id,
                        before,
                        after: tag,
                    });
                }
                false
            }
            CommandRequest::RenameLayer { node, ref name } => {
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                let id = LayerId(node.0);
                let layer = self
                    .material
                    .as_mut()
                    .and_then(|m| m.layers.layer_mut(id))
                    .ok_or(CoreError::MissingNode(node))?;
                let name = name.trim();
                let after = (!name.is_empty()).then(|| name.to_owned());
                document_changed = layer.name != after;
                if document_changed {
                    let before = std::mem::replace(&mut layer.name, after.clone());
                    self.commit_diff(HistoryDiff::Name {
                        node: id,
                        before,
                        after,
                    });
                }
                false
            }
            CommandRequest::DuplicateLayer { node } => {
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
                let (layers, selected) = crate::document::duplicate_layer(doc, node)?;
                self.record_arrangement(layers, Some(selected))?
            }
            CommandRequest::GroupLayers { .. }
            | CommandRequest::UngroupLayer { .. }
            | CommandRequest::SetClip { .. }
            | CommandRequest::MoveLayerTo(_) => self.restructure(&request)?,
            CommandRequest::RemoveLayer { .. } | CommandRequest::MoveLayer { .. }
                if self.material.as_ref().is_some_and(|m| {
                    m.layers
                        .layers
                        .iter()
                        .any(|l| matches!(l.kind, LayerKind::Group { .. }))
                }) =>
            {
                self.restructure(&request)?
            }
            CommandRequest::RemoveLayer { node } | CommandRequest::MoveLayer { node, .. } => {
                self.require_document()?;
                let layers = self.material.as_ref().map(|m| &m.layers);
                let index = layers
                    .and_then(|layers| layers.position(LayerId(node.0)))
                    .ok_or(CoreError::InvalidMaterial("target must be a layer"))?;
                let to = match request {
                    CommandRequest::MoveLayer { index, .. } => Some(index),
                    _ => None,
                };
                let layer = layers.expect("material stack").layers[index].clone();
                self.edit_layer(LayerDiff {
                    from: Some(index),
                    to,
                    layer,
                    changed: None,
                })?
            }
            CommandRequest::SelectLayer { node } => {
                self.require_document()?;
                let layers = self.material.as_ref().map(|m| &m.layers);
                if layers.is_none()
                    || node.is_some_and(|n| {
                        layers.is_some_and(|layers| layers.position(LayerId(n.0)).is_none())
                    })
                {
                    return Err(CoreError::InvalidMaterial("target must be a layer").into());
                }
                self.view.selected_layer = node;
                false
            }
            CommandRequest::BeginPaintStroke {
                node,
                stroke_id,
                brush,
                paint,
                erase,
                clone,
                sample,
            } => self.begin_stroke(
                node,
                stroke_id,
                brush,
                StrokeStart::Uv(sample),
                Some(StrokePaint {
                    values: paint,
                    erase,
                    clone,
                }),
            )?,
            CommandRequest::BeginStroke {
                node,
                stroke_id,
                brush,
                sample,
            } => self.begin_stroke(node, stroke_id, brush, StrokeStart::Uv(sample), None)?,
            CommandRequest::BeginMaskStroke {
                node,
                item,
                stroke_id,
                brush,
                erase,
                sample,
            } => self.begin_mask_stroke(
                node,
                item,
                stroke_id,
                brush,
                erase,
                StrokeStart::Uv(sample),
            )?,
            CommandRequest::BeginProjectedStroke {
                node,
                item,
                stroke_id,
                brush,
                paint,
                erase,
                footprint,
            } => {
                let binding = self.model_binding().ok_or(CoreError::InvalidMaterial(
                    "projected paint requires a model",
                ))?;
                let fill = matches!(*footprint, crate::ProjectedFootprint::Fill { .. });
                let start = StrokeStart::Projected(crate::ProjectedStroke {
                    mesh_hash: binding.mesh.content_hash,
                    footprint: *footprint,
                });
                let brush = if fill {
                    Brush {
                        opacity: 1.0,
                        ..brush
                    }
                } else {
                    brush
                };
                if let Some(item) = item {
                    self.begin_mask_stroke(node, item, stroke_id, brush, erase, start)?
                } else {
                    self.begin_stroke(
                        node,
                        stroke_id,
                        brush,
                        start,
                        Some(StrokePaint {
                            values: paint,
                            erase,
                            clone: None,
                        }),
                    )?
                }
            }
            CommandRequest::AppendStroke { stroke_id, samples } => {
                self.append_stroke(stroke_id, &samples)?
            }
            CommandRequest::CommitStroke { stroke_id } => {
                self.match_stroke(stroke_id)?;
                self.commit_stroke();
                false
            }
            CommandRequest::CancelStroke { stroke_id } => {
                let diff = self.stroke_diff(self.match_stroke(stroke_id)?);
                let changed = self.change_diff(&diff, false)?;
                self.stroke = None;
                changed
            }
            CommandRequest::Undo => {
                let (result, is_map, metadata_only) = self.replay(false)?;
                document_changed = (is_map || metadata_only) && result;
                preview_changed = is_map && result;
                result && !is_map && !metadata_only
            }
            CommandRequest::Redo => {
                let (result, is_map, metadata_only) = self.replay(true)?;
                document_changed = (is_map || metadata_only) && result;
                preview_changed = is_map && result;
                result && !is_map && !metadata_only
            }
            CommandRequest::SelectOutput { output } => {
                let document = self.document.as_mut().ok_or(CommandError::NoDocument)?;
                let changed = document.graph.selected_output() != output;
                document.graph.select_output(output)?;
                self.sync_selection();
                preview_changed = changed;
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
                effects.push(Effect::InspectSeams { enabled });
                preview_changed = true;
                false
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
            CommandRequest::SelectMap { map } => {
                let document = self.document.as_mut().ok_or(CommandError::NoDocument)?;
                let changed = document.graph.select_map(map)?;
                self.sync_selection();
                preview_changed = true;
                changed
            }
            CommandRequest::SetVisible { map, visible } => {
                let mut state = self.map_view(map)?;
                state.visible = visible;
                document_changed = self.set_map(map, state)?;
                preview_changed = document_changed;
                false
            }
            CommandRequest::SetLocked { map, locked } => {
                let mut state = self.map_view(map)?;
                state.locked = locked;
                document_changed = self.set_map(map, state)?;
                preview_changed = document_changed;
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
                    preview_changed = true;
                }
                false
            }
            CommandRequest::SetMode { mode } => {
                self.require_document()?;
                preview_changed = self.view.mode != mode;
                self.view.mode = mode;
                false
            }
            CommandRequest::SetMesh { mesh } => {
                self.require_document()?;
                if self.model_binding().is_some() && self.view.mesh != mesh {
                    if matches!(mesh, crate::PreviewMesh::Custom(_)) {
                        return Err(CommandError::Disabled(CommandId::SetMesh));
                    }
                    self.commit_gesture();
                    self.commit_stroke();
                    let mut material = self.material.clone().expect("bound material");
                    material.model = None;
                    material.layers.intent = crate::MaterialIntent::Tileable;
                    self.install_material_intent(material, None)?;
                }
                preview_changed = self.view.mesh != mesh;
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
                preview_changed = self.view.light != light;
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
                preview_changed = self.view.tiles != tiles;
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
                preview_changed = self.view.pom != pom;
                self.view.pom = pom;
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
                preview_changed = self.view.camera != camera;
                self.view.camera = camera;
                false
            }
            CommandRequest::CaptureA {} => {
                let capture = self.capture()?;
                self.capture_a_snapshot = self.snapshot();
                self.view.capture_a = Some(capture);
                preview_changed = true;
                false
            }
            CommandRequest::CaptureB {} => {
                let capture = self.capture()?;
                self.capture_b_snapshot = self.snapshot();
                self.view.capture_b = Some(capture);
                preview_changed = true;
                false
            }
            CommandRequest::SetSplit { fraction } => {
                self.require_document()?;
                if !fraction.is_finite() {
                    return Err(CoreError::InvalidMaterial("invalid split").into());
                }
                let fraction = fraction.clamp(0.0, 1.0);
                preview_changed = self.view.split_fraction != fraction;
                self.view.split_fraction = fraction;
                false
            }
            CommandRequest::SetExportSettings { mut settings } => {
                if self.material_intent() == crate::MaterialIntent::UvTexture {
                    settings.size = crate::uv_export_size(settings.source_extent, settings.size);
                }
                self.require_document()?;
                if self.gesture.is_some() || self.stroke.is_some() {
                    return Err(CommandError::GestureAlreadyActive);
                }
                validate_export_for_graph(&settings, &self.require_document()?.graph)?;
                if self.export_settings.as_ref() != Some(&settings) {
                    let before = self.export_settings.replace(settings.clone());
                    self.commit_diff(HistoryDiff::ExportSettings {
                        before,
                        after: Some(settings),
                    });
                    document_changed = true;
                }
                false
            }
            CommandRequest::CancelExport { job_id } => {
                effects.push(Effect::CancelExport { job_id });
                false
            }
            CommandRequest::SaveExportPreset {
                destination,
                preset,
            } => {
                preset.bind(&self.require_document()?.graph, &[])?;
                effects.push(Effect::SaveExportPreset {
                    destination,
                    preset,
                });
                false
            }
            CommandRequest::RequestExport {} => {
                self.require_document()?;
                let plan = self
                    .export_settings
                    .clone()
                    .ok_or(CommandError::Disabled(CommandId::RequestExport))?;
                let capture =
                    ExportCapture::new(self.require_document()?, self.document_revision, &plan)?;
                effects.push(Effect::Export {
                    plan,
                    capture: Box::new(capture),
                });
                false
            }
            CommandRequest::BatchStart {} => {
                let job = self
                    .batch
                    .as_mut()
                    .ok_or(CommandError::Disabled(CommandId::BatchStart))?;
                let index = job
                    .items()
                    .iter()
                    .find(|item| item.state == crate::BatchState::Queued)
                    .map(|item| item.index)
                    .ok_or(CommandError::Disabled(CommandId::BatchStart))?;
                let work = job.work_id(index).map_err(CommandError::Batch)?;
                job.transition(work, crate::BatchState::Loading)
                    .map_err(CommandError::Batch)?;
                false
            }
            CommandRequest::BatchCancel {} => {
                self.batch
                    .as_mut()
                    .ok_or(CommandError::Disabled(CommandId::BatchCancel))?
                    .cancel()
                    .map_err(CommandError::Batch)?;
                false
            }
            CommandRequest::BatchRetryFailed {} => {
                let job = self
                    .batch
                    .as_ref()
                    .ok_or(CommandError::Disabled(CommandId::BatchRetryFailed))?;
                let id = job
                    .id()
                    .checked_add(1)
                    .ok_or(CommandError::GenerationOverflow)?;
                let retry = job.retry_failed(id).map_err(CommandError::Batch)?;
                self.set_batch(retry).map_err(CommandError::Batch)?;
                false
            }
            CommandRequest::SavePng { destination, map } => {
                let document = self.document.as_ref().ok_or(CommandError::NoDocument)?;
                // Prefer the selected output when it matches. Otherwise take the
                // last matching compute node on its ancestry, then a stable DAG fallback.
                let output = self.export_output(map)?;
                effects.push(Effect::SavePng {
                    destination,
                    map,
                    output,
                    generation: document.generation,
                });
                false
            }
        };
        if self.document.as_ref().map(|d| d.generation) != previous_generation {
            document_changed = true;
            preview_changed = true;
        }
        // Visibility/lock edits already participate in the document revision.
        if self.document.is_some()
            && !document_changed
            && crate::SavedView::from(self.view.clone()) != persisted_view_before
        {
            self.view_revision = self.view_revision.saturating_add(1);
        }
        if document_changed {
            self.document_revision = self.document_revision.saturating_add(1);
        }
        if preview_changed {
            self.request_id = self.request_id.saturating_add(1);
        }
        Ok(self.outcome(effects, changed))
    }

    pub fn project_assets(&self) -> &[crate::AssetRef] {
        &self.project_assets
    }

    /// Records the asset references from a committed save of this document.
    pub fn set_project_assets(&mut self, assets: Vec<crate::AssetRef>) {
        self.project_assets = assets;
    }

    pub fn begin_project_open(
        &mut self,
        token: crate::ProjectOpenToken,
    ) -> Result<(), CommandError> {
        self.pending_project_open = Some(token);
        self.pending_import = None;
        self.pending_model = None;
        Ok(())
    }

    pub fn fail_project_open(
        &mut self,
        token: crate::ProjectOpenToken,
    ) -> Result<(), CommandError> {
        self.match_project_open(token)?;
        self.pending_project_open = None;
        Ok(())
    }

    fn match_project_open(&self, token: crate::ProjectOpenToken) -> Result<(), CommandError> {
        if self.pending_project_open == Some(token) {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial("stale project open token").into())
        }
    }

    pub fn complete_project_open(
        &mut self,
        token: crate::ProjectOpenToken,
        project: crate::ValidatedProject,
    ) -> Result<CommandOutcome, CommandError> {
        self.match_project_open(token)?;
        let generation = self.next_generation()?;
        self.material = Some(project.material());
        self.document = Some(EvaluationSnapshot {
            generation,
            graph: project.graph,
        });
        self.view = project.dto.view.into();
        if self.material_intent() == crate::MaterialIntent::UvTexture {
            self.view.tiles = Default::default();
            self.view.pom = Default::default();
        }
        self.export_settings = Some(project.dto.export);
        self.project_assets = project.dto.assets;
        self.capture_a_snapshot = None;
        self.capture_b_snapshot = None;
        self.document_revision = self.document_revision.saturating_add(1);
        self.saved_revision = self.document_revision;
        self.view_revision = self.view_revision.saturating_add(1);
        self.saved_view_revision = self.view_revision;
        self.request_id = self.request_id.saturating_add(1);
        self.pending_project_open = None;
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
        self.gesture = None;
        self.stroke = None;
        Ok(self.outcome(Vec::new(), true))
    }

    fn require_surface_edit(&self, command: CommandId) -> Result<(), CommandError> {
        if self.enabled(command) {
            Ok(())
        } else {
            Err(CommandError::Disabled(command))
        }
    }

    fn insert_group(
        &mut self,
        group: crate::Layer,
        above: Option<NodeId>,
    ) -> Result<(), CommandError> {
        self.require_surface_edit(CommandId::InsertGroup)?;
        let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let layer = crate::document::prepare_group(group, doc, &self.require_document()?.graph)?;
        let selected = Some(layer.id.node());
        let mut next = doc.layers.clone();
        let (parent, index) = match above {
            Some(id) => {
                let (parent, index) = next.location(id)?;
                (parent, index + 1)
            }
            None => (None, next.layers.len()),
        };
        next.level_mut(parent)?.insert(index, layer);
        self.record_arrangement(next, selected)?;
        Ok(())
    }

    fn install_mask_preset(
        &mut self,
        node: NodeId,
        mut mask: crate::MaskStack,
    ) -> Result<(), CommandError> {
        let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let index = doc
            .layers
            .position(LayerId(node.0))
            .ok_or(CoreError::MissingNode(node))?;
        let layer = doc.layers.at(index);
        if !layer.supports_mask() {
            return Err(CoreError::InvalidMaterial("layer cannot own a mask").into());
        }
        mask.prepare_preset(doc, layer.extent)?;
        let mut changed = layer.clone();
        changed.mask = Some(mask);
        self.edit_layer(LayerDiff {
            from: Some(index),
            to: Some(index),
            layer: layer.clone(),
            changed: Some(Box::new(changed)),
        })?;
        Ok(())
    }

    /// Commit only after the host retained every verified source.
    pub fn complete_group_import(
        &mut self,
        token: ImportToken,
        decoded: &std::collections::BTreeMap<crate::AssetId, SourceDescriptor>,
    ) -> Result<CommandOutcome, CommandError> {
        if let Some((
            pending,
            ImportPurpose::MaskPreset {
                node,
                mask,
                revision,
                expected,
            },
        )) = &self.pending_import
        {
            if *pending != token || self.document_revision != *revision || expected != decoded {
                return Err(CommandError::StaleImport(token));
            }
            self.install_mask_preset(*node, (**mask).clone())?;
            return Ok(self.finish_surface_import(true));
        }
        let Some((
            pending,
            ImportPurpose::Group {
                group,
                above,
                expected,
            },
        )) = &self.pending_import
        else {
            return Err(CommandError::StaleImport(token));
        };
        if *pending != token {
            return Err(CommandError::StaleImport(token));
        }
        if decoded != expected {
            return Err(CoreError::InvalidMaterial("smart material asset identity changed").into());
        }
        self.insert_group((**group).clone(), *above)?;
        Ok(self.finish_surface_import(true))
    }

    fn insert_surface(
        &mut self,
        source: impl FnOnce(u64) -> Result<crate::SurfaceSource, CoreError>,
    ) -> Result<(), CommandError> {
        let doc = self
            .material
            .as_ref()
            .ok_or(CoreError::InvalidMaterial("layers require a material"))?;
        let layer = crate::document::new_surface(doc, &self.require_document()?.graph, source)?;
        self.insert_above_selection(layer)?;
        Ok(())
    }

    fn imported_maps(
        &self,
        node: NodeId,
    ) -> Result<(usize, &crate::SurfaceMaps<crate::ImageSource>), CoreError> {
        let doc = self.material.as_ref().ok_or(CoreError::MissingNode(node))?;
        let index = doc
            .layers
            .position(LayerId(node.0))
            .ok_or(CoreError::MissingNode(node))?;
        match &doc.layers.at(index).kind {
            LayerKind::Material {
                source: crate::SurfaceSource::Imported(maps),
                ..
            } => Ok((index, maps)),
            _ => Err(CoreError::InvalidMaterial(
                "target must be an imported surface",
            )),
        }
    }

    /// Install the complete decoded set in one history entry. Token, channels
    /// and convention must correspond to the host's load request.
    pub fn complete_material_set_import(
        &mut self,
        token: ImportToken,
        maps: crate::SurfaceMaps<SourceDescriptor>,
    ) -> Result<CommandOutcome, CommandError> {
        self.install_material_set_import(token, maps, false)
    }

    /// Insert the sent surface at full coverage in the same undo entry as its maps.
    pub fn install_material_set_import(
        &mut self,
        token: ImportToken,
        maps: crate::SurfaceMaps<SourceDescriptor>,
        full_coverage: bool,
    ) -> Result<CommandOutcome, CommandError> {
        let ImportPurpose::Set {
            channels,
            convention,
        } = set_purpose(&maps)?
        else {
            unreachable!("set purpose");
        };
        if let Some((
            pending,
            ImportPurpose::Update {
                node,
                channels: expected,
                convention: expected_convention,
            },
        )) = self.pending_import
        {
            if pending != token || (expected, expected_convention) != (channels, convention) {
                return Err(CommandError::StaleImport(token));
            }
            self.require_surface_edit(CommandId::UpdateMaterialSet)?;
            let (index, _) = self.imported_maps(node)?;
            let doc = self.material.as_ref().unwrap();
            let layer = doc.layers.at(index).clone();
            let next = crate::document::replace_imported_surface(doc, index, &maps)?;
            let changed = next != layer;
            if changed {
                self.edit_layer(LayerDiff {
                    from: Some(index),
                    to: Some(index),
                    layer,
                    changed: Some(Box::new(next)),
                })?;
            }
            return Ok(self.finish_surface_import(changed));
        }
        self.match_import(token, set_purpose(&maps)?)?;
        self.require_surface_edit(CommandId::AddMaterialSet)?;
        let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let mut layer = crate::document::new_surface(doc, &self.require_document()?.graph, |id| {
            crate::document::imported_surface(id, &maps)
        })?;
        if full_coverage && let LayerKind::Material { height_blend, .. } = &mut layer.kind {
            height_blend.enabled = false;
        }
        self.insert_above_selection(layer)?;
        Ok(self.finish_surface_import(true))
    }

    /// Install a bake over the same entering stack and keep its group output address.
    pub fn install_flattened_surface(
        &mut self,
        token: ImportToken,
        revision: u64,
        group: Option<NodeId>,
        maps: crate::SurfaceMaps<SourceDescriptor>,
    ) -> Result<CommandOutcome, CommandError> {
        self.match_import(token, set_purpose(&maps)?)?;
        self.require_surface_edit(CommandId::AddMaterialSet)?;
        if self.document_revision != revision || group.is_some() != maps.coverage.is_some() {
            return Err(CommandError::StaleImport(token));
        }
        let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let mut layer = crate::document::new_surface(doc, &self.require_document()?.graph, |id| {
            crate::document::imported_surface(id, &maps)
        })?;
        let LayerKind::Material { height_blend, .. } = &mut layer.kind else {
            unreachable!()
        };
        height_blend.enabled = false;
        let mut next = doc.layers.clone();
        let selected = if let Some(node) = group {
            let target = next
                .layer(LayerId(node.0))
                .ok_or(CoreError::MissingNode(node))?;
            if !matches!(target.kind, LayerKind::Group { .. })
                || target.clip_to_below
                || next.flatten_dependant(target.id).is_some()
            {
                return Err(CoreError::InvalidMaterial("group cannot be flattened").into());
            }
            layer.id = target.id;
            layer.tag = target.tag;
            *next.layer_mut(LayerId(node.0)).unwrap() = layer;
            node
        } else {
            let selected = layer.id.node();
            next.layers = vec![layer];
            selected
        };
        self.record_arrangement(next, Some(selected))?;
        Ok(self.finish_surface_import(true))
    }

    /// Replace a single linked map, preserving its private node ID.
    pub fn complete_material_map_import(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
    ) -> Result<CommandOutcome, CommandError> {
        if let Some((
            pending,
            ImportPurpose::MaskImage {
                node,
                replace,
                revision,
            },
        )) = self.pending_import
        {
            if pending != token || revision != self.document_revision {
                return Err(CommandError::StaleImport(token));
            }
            let owner = self
                .material
                .as_ref()
                .and_then(|d| d.layers.layer(LayerId(node.0)))
                .ok_or(CoreError::MissingNode(node))?;
            let items = owner.mask.as_ref().map_or(&[][..], |s| s.items.as_slice());
            let edit = if let Some(id) = replace {
                let mut kind = items
                    .iter()
                    .find(|i| i.id == id)
                    .ok_or(CoreError::InvalidMaterial("unknown mask item"))?
                    .kind
                    .clone();
                let crate::MaskItemKind::Component {
                    source: crate::MaskComponent::TextureMap { image, .. },
                    ..
                } = &mut kind
                else {
                    return Err(CoreError::InvalidMaterial("expected an image mask").into());
                };
                image.source = source;
                crate::MaskItemEdit::Set {
                    id,
                    kind,
                    gesture: None,
                }
            } else {
                let first = !items
                    .iter()
                    .any(|i| matches!(i.kind, crate::MaskItemKind::Component { .. }));
                crate::MaskItemEdit::Add {
                    id: items
                        .iter()
                        .map(|i| i.id)
                        .max()
                        .unwrap_or(0)
                        .checked_add(1)
                        .ok_or(CoreError::InvalidMaterial("mask item IDs exhausted"))?,
                    index: items.len(),
                    kind: crate::MaskItemKind::Component {
                        source: crate::MaskComponent::TextureMap {
                            image: crate::ImageSource {
                                node: NodeId(0),
                                source,
                            },
                            channel: crate::MaskChannel::default(),
                            tiling: 1,
                            offset: [0.0; 2],
                        },
                        op: if first {
                            crate::MaskOp::Normal
                        } else {
                            crate::MaskOp::Multiply
                        },
                        opacity: 1.0,
                    },
                }
            };
            let changed = self.edit_mask_item(node, edit)?;
            return Ok(self.finish_surface_import(changed));
        }
        let Some((pending, ImportPurpose::Map { node, channel })) = self.pending_import else {
            return Err(CommandError::StaleImport(token));
        };
        if pending != token {
            return Err(CommandError::StaleImport(token));
        }
        self.require_surface_edit(CommandId::ReplaceMaterialMap)?;
        let (index, maps) = self.imported_maps(node)?;
        let target = maps
            .iter()
            .find(|(p, _)| *p == channel)
            .ok_or(CoreError::InvalidMaterial("target map is absent"))?
            .1;
        let changed = target.source != source;
        if changed {
            let layer = self.material.as_ref().unwrap().layers.at(index).clone();
            let mut next = layer.clone();
            next.images_mut()
                .find(|i| i.node == target.node)
                .unwrap()
                .source = source;
            self.edit_layer(LayerDiff {
                from: Some(index),
                to: Some(index),
                layer,
                changed: Some(Box::new(next)),
            })?;
        }
        Ok(self.finish_surface_import(changed))
    }

    fn finish_surface_import(&mut self, changed: bool) -> CommandOutcome {
        self.pending_import = None;
        if changed {
            self.document_revision = self.document_revision.saturating_add(1);
            self.request_id = self.request_id.saturating_add(1);
        }
        self.outcome(Vec::new(), changed)
    }

    fn request_layer_photo(
        &mut self,
        kind: PhotoKind,
        replace: Option<NodeId>,
        token: ImportToken,
        source: crate::OpaqueLocator,
    ) -> Result<Effect, CommandError> {
        let command = match (kind, replace) {
            (PhotoKind::Decal, None) => CommandId::AddDecalLayer,
            (PhotoKind::Material, None) => CommandId::AddMaterialLayer,
            (PhotoKind::Decal, Some(_)) => CommandId::ReplaceDecalImage,
            (PhotoKind::Material, Some(_)) => CommandId::ReplaceMaterialPhoto,
        };
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::Disabled(command));
        }
        if let Some(node) = replace {
            self.require_document()?;
            kind.image(self.material.as_ref(), node)?;
        } else if !self.enabled(command) {
            return Err(CommandError::Disabled(command));
        }
        self.pending_import = Some((token, ImportPurpose::Layer { kind, replace }));
        self.pending_project_open = None;
        Ok(match kind {
            PhotoKind::Decal => Effect::LoadDecalImage { token, source },
            PhotoKind::Material => Effect::LoadLayerPhoto { token, source },
        })
    }

    /// Complete a layer import after the host has decoded and retained its linked image.
    pub fn complete_decal_import(
        &mut self,
        token: ImportToken,
        descriptor: SourceDescriptor,
    ) -> Result<CommandOutcome, CommandError> {
        self.complete_layer_photo(token, descriptor, PhotoKind::Decal)
    }

    /// Add a material layer or replace its photo, according to the pending request.
    pub fn complete_layer_material_import(
        &mut self,
        token: ImportToken,
        descriptor: SourceDescriptor,
    ) -> Result<CommandOutcome, CommandError> {
        self.complete_layer_photo(token, descriptor, PhotoKind::Material)
    }

    fn complete_layer_photo(
        &mut self,
        token: ImportToken,
        descriptor: SourceDescriptor,
        kind: PhotoKind,
    ) -> Result<CommandOutcome, CommandError> {
        let replace = match self.pending_import {
            Some((
                pending,
                ImportPurpose::Layer {
                    kind: expected,
                    replace,
                },
            )) if pending == token && expected == kind => replace,
            _ => return Err(CommandError::StaleImport(token)),
        };
        let graph = &self.require_document()?.graph;
        let changed = if let Some(layer) = replace {
            if self.gesture.is_some() || self.stroke.is_some() {
                return Err(CommandError::GestureAlreadyActive);
            }
            let before = kind.image(self.material.as_ref(), layer)?;
            if *before == descriptor {
                false
            } else {
                let diff = HistoryDiff::LayerImage {
                    layer,
                    before: before.clone(),
                    after: descriptor,
                };
                self.change_diff(&diff, true)?;
                self.commit_diff(diff);
                true
            }
        } else {
            let material = self
                .material
                .as_ref()
                .ok_or(CoreError::InvalidMaterial("layers require a material"))?;
            let layer = match kind {
                PhotoKind::Decal => crate::document::new_decal(material, graph, descriptor)?,
                PhotoKind::Material => crate::document::new_material(material, graph, descriptor)?,
            };
            self.insert_above_selection(layer)?;
            true
        };
        self.pending_import = None;
        if changed {
            self.document_revision = self.document_revision.saturating_add(1);
            self.request_id = self.request_id.saturating_add(1);
        }
        Ok(self.outcome(Vec::new(), changed))
    }

    /// Installs the default material graph only after successful decode/validation.
    /// The caller installs matching decoded pixels before scheduling this snapshot.
    pub fn complete_import(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
    ) -> Result<CommandOutcome, CommandError> {
        self.match_import(token, ImportPurpose::Document)?;
        let nodes = [
            NodeKind::Source,
            NodeKind::Levels,
            NodeKind::Blur,
            NodeKind::NormalFromHeight,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, kind)| Node {
            id: NodeId(index as u64 + 1),
            input: (index > 0).then_some(NodeId(index as u64)),
            params: NodeParams::default_for(kind, source.clone()),
        })
        .collect();
        let graph = Graph::new(nodes, NodeId(4))?;
        self.install_import(graph, crate::WorkspaceMode::Generate)
    }

    /// Install a typed material through the same token-checked import transaction.
    pub fn complete_material_import(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
    ) -> Result<CommandOutcome, CommandError> {
        self.complete_material_import_with_convention(
            token,
            source,
            crate::NormalConvention::OpenGl,
        )
    }

    /// The captured import convention is part of the new document, not an undoable edit.
    pub fn complete_material_import_with_convention(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
        convention: crate::NormalConvention,
    ) -> Result<CommandOutcome, CommandError> {
        self.complete_material_import_with_intent(
            token,
            source,
            convention,
            crate::MaterialIntent::Tileable,
        )
    }

    pub fn material_intent(&self) -> crate::MaterialIntent {
        self.material
            .as_ref()
            .map(|doc| doc.layers.intent)
            .unwrap_or_default()
    }

    pub fn model_binding(&self) -> Option<&crate::ModelBinding> {
        self.material.as_ref()?.model.as_ref()
    }

    pub fn complete_model_import(
        &mut self,
        locator: crate::OpaqueLocator,
        extent: crate::Extent,
        mesh: crate::MeshAssetRef,
    ) -> Result<CommandOutcome, CommandError> {
        if self.pending_model.as_ref() != Some(&(locator, extent)) {
            return Err(CoreError::InvalidMaterial("stale model import").into());
        }
        if let Some(current) = self.model_binding() {
            let mut replacement = current.clone();
            if replacement.mesh.content_hash != mesh.content_hash {
                // The previous images were authored for a different UV layout.
                replacement.mesh_maps.normal = Default::default();
                replacement.mesh_maps.curvature = Default::default();
                replacement.mesh_maps.ao = Default::default();
                replacement.mesh_maps.id = Default::default();
            }
            let preview =
                crate::PreviewMesh::Custom(crate::OpaqueLocator(mesh.relative_path.clone()));
            replacement.mesh = mesh;
            self.update_model_binding(replacement)?;
            self.pending_model = None;
            self.view.mesh = preview;
            self.view.mode = crate::ViewMode::ThreeD;
            self.view.workspace = crate::WorkspaceMode::Mix;
            return Ok(self.outcome(Vec::new(), true));
        }
        let extent = if self.material.is_some() {
            let graph = &self.require_document()?.graph;
            let output = graph
                .material_outputs()
                .and_then(|outputs| outputs.values().next().copied())
                .ok_or(CommandError::NoDocument)?;
            graph.material_output_extent(output)?
        } else {
            extent
        };
        let model = crate::ModelBinding {
            mesh,
            texture_set: 0,
            extent,
            mesh_maps: Default::default(),
        };
        model.validate()?;
        let preview =
            crate::PreviewMesh::Custom(crate::OpaqueLocator(model.mesh.relative_path.clone()));
        if let Some(existing) = &self.material {
            let mut material = existing.clone();
            material.layers.intent = crate::MaterialIntent::UvTexture;
            material.model = Some(model);
            self.install_material_intent(material, None)?;
            self.pending_model = None;
            self.view.mesh = preview;
            self.view.mode = crate::ViewMode::ThreeD;
            self.view.workspace = crate::WorkspaceMode::Mix;
            self.document_revision = self.document_revision.saturating_add(1);
            self.request_id = self.request_id.saturating_add(1);
            return Ok(self.outcome(Vec::new(), true));
        }

        let base = crate::material::material_from_solid(
            crate::SolidValues {
                albedo: [0.80, 0.80, 0.78],
                roughness: 0.60,
                metallic: 0.0,
                height: 0.5,
            },
            extent,
        )?;
        let mut doc = MaterialDocument::from_graph(&base).expect("solid material document");
        doc.layers.intent = crate::MaterialIntent::UvTexture;
        doc.model = Some(model);
        let outcome =
            self.install_import(Graph::try_from(doc.compile()?)?, crate::WorkspaceMode::Mix)?;
        self.material = Some(doc);
        self.view.mesh = preview;
        self.view.mode = crate::ViewMode::ThreeD;
        Ok(outcome)
    }

    /// Change the linked mesh or mesh-map recipe while preserving authored layers.
    pub fn update_model_binding(
        &mut self,
        binding: crate::ModelBinding,
    ) -> Result<(), CommandError> {
        binding.validate()?;
        let material = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let current = material.model.as_ref().ok_or(CommandError::NoDocument)?;
        if binding.extent != current.extent {
            return Err(
                CoreError::InvalidMaterial("model replacement cannot change resolution").into(),
            );
        }
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        if &binding != current {
            let mut material = material.clone();
            material.model = Some(binding);
            self.install_material(material)?;
            self.document_revision = self.document_revision.saturating_add(1);
            self.request_id = self.request_id.saturating_add(1);
        }
        Ok(())
    }

    pub fn complete_material_import_with_intent(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
        convention: crate::NormalConvention,
        intent: crate::MaterialIntent,
    ) -> Result<CommandOutcome, CommandError> {
        self.match_import(token, ImportPurpose::Document)?;
        let mut dto = crate::MaterialGraphDto::from(crate::demo_material_from_source(source)?);
        for node in &mut dto.graph {
            if let MaterialNodeParams::NormalSource {
                convention: value, ..
            } = &mut node.params
            {
                *value = convention;
            }
        }
        let workspace = if self.view.workspace == crate::WorkspaceMode::Mix {
            crate::WorkspaceMode::Mix
        } else {
            crate::WorkspaceMode::Generate
        };
        let mut doc = MaterialDocument {
            base: dto,
            layers: Default::default(),
            model: None,
        };
        doc.layers.intent = intent;
        let outcome = self.install_import(Graph::try_from(doc.compile()?)?, workspace)?;
        self.material = Some(doc);
        Ok(outcome)
    }

    fn install_import(
        &mut self,
        graph: Graph,
        workspace: crate::WorkspaceMode,
    ) -> Result<CommandOutcome, CommandError> {
        let generation = self.next_generation()?;
        self.material = MaterialDocument::from_graph(&graph);
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.view = ViewState {
            workspace,
            ..Default::default()
        };
        self.pending_project_open = None;
        self.export_settings = None;
        self.capture_a_snapshot = None;
        self.capture_b_snapshot = None;
        self.document_revision = self.document_revision.saturating_add(1);
        self.request_id = self.request_id.saturating_add(1);
        self.pending_import = None;
        self.pending_model = None;
        self.project_assets.clear();
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
        self.gesture = None;
        self.stroke = None;
        Ok(self.outcome(Vec::new(), true))
    }

    /// Consumes only the latest decode request, preserving the current document.
    pub fn fail_import(&mut self, token: ImportToken) -> Result<CommandOutcome, CommandError> {
        if !self
            .pending_import
            .as_ref()
            .is_some_and(|(id, _)| *id == token)
        {
            return Err(CommandError::StaleImport(token));
        }
        self.pending_import = None;
        Ok(self.outcome(Vec::new(), false))
    }

    fn match_import(&self, token: ImportToken, purpose: ImportPurpose) -> Result<(), CommandError> {
        if self.pending_import == Some((token, purpose)) {
            Ok(())
        } else {
            Err(CommandError::StaleImport(token))
        }
    }

    fn match_gesture(&self, id: GestureId) -> Result<&Gesture, CommandError> {
        self.gesture
            .as_ref()
            .filter(|gesture| gesture.id == id)
            .ok_or(CommandError::StaleGesture(id))
    }

    fn parameter(&self, address: ParameterAddress) -> Result<ParameterValue, CommandError> {
        let document = self.document.as_ref().ok_or(CommandError::NoDocument)?;
        Ok(document
            .graph
            .parameter_value(address.node, address.parameter)?)
    }

    fn next_generation(&self) -> Result<u64, CommandError> {
        self.document
            .as_ref()
            .map_or(0, |document| document.generation)
            .checked_add(1)
            .ok_or(CommandError::GenerationOverflow)
    }

    // All fallible work precedes mutation. Callers can then update history without
    // cloning growing stacks on each slider value or undo operation.
    // An enable switch and its value edit the same Option<f32>. Capture both
    // states so undoing a disable restores the exact previous channel value.
    fn history_parameter(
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

    fn restore_parameter(
        &mut self,
        address: ParameterAddress,
        value: ParameterValue,
    ) -> Result<bool, CommandError> {
        self.change_parameter(restore_address(address, &value), value)
    }

    fn change_parameter(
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
    fn write_material_parameter(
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
                }
                | MaterialNodeParams::MaterialLayer {
                    visible, opacity, ..
                } => *visible && *opacity > 0.0,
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
    fn restore_material_params(&mut self, previous: Vec<(NodeId, MaterialNodeParams)>) {
        let material = self.material.as_mut().expect("material document");
        for (node, params) in previous.into_iter().rev() {
            crate::document::write(material, node, params).expect("restored node");
        }
        // A failed multi-parameter replay can also have changed the final detail edges.
        self.document.as_mut().expect("material document").graph =
            Graph::try_from(material.compile().expect("restored document"))
                .expect("restored graph");
    }

    /// Keep the document's selection with the compiled graph's.
    fn sync_selection(&mut self) {
        if let (Some(material), Some(document)) = (&mut self.material, &self.document) {
            material.base.selected_output = document.graph.selected_output_ref();
        }
    }

    fn commit_diff(&mut self, diff: impl Into<HistoryDiff>) {
        let diff = diff.into();
        if !matches!(&diff, HistoryDiff::Parameter(diff) if diff.before == diff.after) {
            self.undo_bytes += diff.byte_count();
            self.undo.push(diff);
            self.redo.clear();
            self.redo_bytes = 0;
        }
    }

    fn commit_gesture(&mut self) {
        if let Some(gesture) = self.gesture.take().filter(Gesture::changed) {
            self.commit_diff(gesture.history_diff());
        }
    }

    fn replay(&mut self, redo: bool) -> Result<(bool, bool, bool), CommandError> {
        let id = if redo {
            CommandId::Redo
        } else {
            CommandId::Undo
        };
        if !self.enabled(id) {
            return Err(CommandError::Disabled(id));
        }
        // Determine the post-commit target without consuming the gesture. A redo
        // after a nonempty gesture is disabled because commit clears its branch.
        let diff = if redo {
            self.redo.last().cloned()
        } else {
            self.gesture
                .as_ref()
                .filter(|gesture| gesture.changed())
                .map(Gesture::history_diff)
                .or_else(|| self.stroke.as_ref().map(|stroke| self.stroke_diff(stroke)))
                .or_else(|| self.undo.last().cloned())
        }
        .expect("enabled history command");
        let is_map = matches!(diff, HistoryDiff::Map { .. });
        let metadata_only = matches!(
            diff,
            HistoryDiff::ExportSettings { .. } | HistoryDiff::Tag { .. } | HistoryDiff::Name { .. }
        );
        let changed = self.change_diff(&diff, redo)?;
        self.commit_gesture();
        // The graph may already have been undone; use the captured diff instead
        // of reading its after value back from the now changed document.
        if self.stroke.take().is_some() {
            self.commit_diff(diff.clone());
        }
        let bytes = diff.byte_count();
        if redo {
            self.redo.pop();
            self.redo_bytes -= bytes;
            self.undo.push(diff);
            self.undo_bytes += bytes;
        } else {
            self.undo.pop();
            self.undo_bytes -= bytes;
            self.redo.push(diff);
            self.redo_bytes += bytes;
        }
        Ok((changed, is_map, metadata_only))
    }

    fn insert_above_selection(&mut self, layer: crate::Layer) -> Result<(), CommandError> {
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

    fn restructure(&mut self, request: &CommandRequest) -> Result<bool, CommandError> {
        let graph = &self.require_document()?.graph;
        let material = self.material.as_ref().ok_or(CommandError::NoDocument)?;
        let layers = crate::document::restructure(material, graph, request)?;
        let selected = self
            .view
            .selected_layer
            .filter(|id| layers.layer(LayerId(id.0)).is_some());
        self.record_arrangement(layers, selected)
    }

    fn record_arrangement(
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

    fn edit_layer(&mut self, diff: LayerDiff) -> Result<bool, CommandError> {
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

    fn edit_mask_item(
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

    fn authored_mask_owner(&self, node: NodeId) -> Option<usize> {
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

    fn edit_authored_mask_parameter(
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
    fn change_layers(&mut self, diff: &LayerDiff, redo: bool) -> Result<(), CommandError> {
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
    fn install_material(&mut self, material: MaterialDocument) -> Result<(), CommandError> {
        let graph = Graph::try_from(material.compile()?)?;
        let generation = self.next_generation()?;
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.material = Some(material);
        Ok(())
    }

    /// Change texture intent while keeping the selected map and export recipe
    /// attached to the corresponding outputs of the new graph.
    fn install_material_intent(
        &mut self,
        mut doc: MaterialDocument,
        restored_size: Option<crate::SizePolicy>,
    ) -> Result<(), CommandError> {
        let current = self
            .require_document()?
            .graph
            .material
            .as_ref()
            .ok_or(CommandError::NoDocument)?;
        let mut dto = doc.compile()?;
        let selected_map = current.selected_output.port.map_kind();
        if current.outputs.get(&selected_map) == Some(&current.selected_output) {
            dto.selected_output = dto.outputs[&selected_map];
            doc.base.selected_output = dto.selected_output;
        }
        let uv = doc.layers.intent == crate::MaterialIntent::UvTexture;
        let mut settings = self.export_settings.clone();
        if let Some(plan) = &mut settings {
            crate::document::rebind_export(plan, &current.outputs, &dto)?;
            if uv {
                plan.size = crate::SizePolicy::Keep;
            } else if let Some(size) = restored_size {
                plan.size = size;
            }
        }
        let graph = Graph::try_from(dto)?;
        if let Some(plan) = &settings {
            crate::validate_export_for_graph(plan, &graph)?;
        }
        let generation = self.next_generation()?;
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.material = Some(doc);
        self.export_settings = settings;
        if uv {
            self.view.tiles = Default::default();
            self.view.pom = Default::default();
        }
        Ok(())
    }

    fn match_stroke(&self, id: StrokeId) -> Result<&StrokeGesture, CommandError> {
        self.stroke
            .as_ref()
            .filter(|stroke| stroke.builder.stroke.id == id)
            .ok_or(CommandError::StaleStroke(id))
    }

    /// The layer index and parameters of a mask Paint component's stroke node.
    fn mask_paint(&self, node: NodeId) -> Option<(usize, &MaterialNodeParams)> {
        let layers = &self.material.as_ref()?.layers;
        layers.walk().enumerate().find_map(|(index, layer)| {
            let stack = layer.mask.as_ref()?;
            stack
                .items
                .iter()
                .filter_map(|item| stack.paint_node(item.id))
                .find(|(paint, _)| paint.id == node)
                .map(|(paint, _)| (index, &paint.params))
        })
    }

    /// A stroke target's parameters. A mask paint node is read from the
    /// document: it is not compiled while its item is disabled.
    fn stroke_params(&self, node: NodeId) -> Result<Cow<'_, MaterialNodeParams>, CommandError> {
        if let Some((_, params)) = self.mask_paint(node) {
            return Ok(Cow::Borrowed(params));
        }
        if let Some(layer) = self
            .material
            .as_ref()
            .and_then(|doc| doc.layers.layer(LayerId(node.0)))
            && matches!(layer.kind, LayerKind::Paint { .. })
            && self.model_binding().is_some()
        {
            return Ok(Cow::Owned(layer.node_params()));
        }
        Ok(Cow::Borrowed(
            &self
                .require_document()?
                .graph
                .material_node(node)
                .ok_or(CoreError::MissingNode(node))?
                .params,
        ))
    }

    fn stroke_diff(&self, gesture: &StrokeGesture) -> HistoryDiff {
        let node = gesture.node;
        let index = gesture.index;
        let before_digest = gesture.before_digest;
        match self
            .stroke_params(node)
            .expect("active stroke node")
            .as_ref()
        {
            MaterialNodeParams::PaintLayer {
                strokes,
                stroke_digest,
                ..
            } => HistoryDiff::PaintStroke(StrokeDiff {
                node,
                index,
                before_digest,
                after_digest: *stroke_digest,
                stroke: strokes[index].clone(),
            }),
            MaterialNodeParams::PaintMask {
                strokes,
                stroke_digest,
                ..
            } => HistoryDiff::Stroke(StrokeDiff {
                node,
                index,
                before_digest,
                after_digest: *stroke_digest,
                stroke: strokes[index].clone(),
            }),
            _ => unreachable!("validated stroke target"),
        }
    }

    fn commit_stroke(&mut self) {
        if let Some(gesture) = self.stroke.take() {
            let diff = self.stroke_diff(&gesture);
            self.commit_diff(diff);
        }
    }

    fn begin_mask_stroke(
        &mut self,
        node: NodeId,
        item: u64,
        id: StrokeId,
        brush: Brush,
        erase: bool,
        start: StrokeStart,
    ) -> Result<bool, CommandError> {
        let (paint, white) = self
            .material
            .as_ref()
            .and_then(|m| m.layers.layer(LayerId(node.0)))
            .and_then(|layer| layer.mask.as_ref())
            .and_then(|stack| stack.paint_node(item))
            .map(|(paint, white)| (paint.id, white))
            .ok_or(CoreError::InvalidMaterial("not a paint mask item"))?;
        // The raster stores distance from the component's start value.
        let mode = if erase == white {
            crate::MaskMode::Add
        } else {
            crate::MaskMode::Subtract
        };
        self.begin_stroke(paint, id, Brush { mode, ..brush }, start, None)
    }

    fn begin_stroke(
        &mut self,
        node: NodeId,
        id: StrokeId,
        brush: Brush,
        start: StrokeStart,
        paint: Option<StrokePaint>,
    ) -> Result<bool, CommandError> {
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        let graph = &self.require_document()?.graph;
        let params = self.stroke_params(node)?;
        let (index, before_digest, duplicate, limit) = match (params.as_ref(), paint) {
            (
                MaterialNodeParams::PaintLayer {
                    strokes,
                    stroke_digest,
                    ..
                },
                Some(StrokePaint {
                    values,
                    erase,
                    clone,
                }),
            ) => {
                values.validate_for_stroke(erase, clone)?;
                for port in crate::layers::CHANNELS {
                    let clone_channel = graph
                        .material_node(node)
                        .is_some_and(|target| target.has_output(port));
                    let affects_port = if erase {
                        strokes.iter().any(|s| {
                            (clone_channel && s.clone.is_some()) || s.paint.channel(port).is_some()
                        })
                    } else {
                        (clone_channel && clone.is_some()) || values.channel(port).is_some()
                    };
                    if affects_port && self.map_view(port.map_kind())?.locked {
                        return Err(CoreError::InvalidMaterial("map is locked").into());
                    }
                }
                (
                    strokes.len(),
                    *stroke_digest,
                    strokes.iter().any(|s| s.stroke.id == id),
                    crate::MAX_PAINT_LAYER_POINTS,
                )
            }
            (
                MaterialNodeParams::PaintMask {
                    strokes,
                    stroke_digest,
                    ..
                },
                None,
            ) => {
                self.ensure_unlocked(node)?;
                if strokes.is_empty() && *stroke_digest != [0; 32] {
                    return Err(CoreError::InvalidMaterial("digest-only legacy mask has no replay data; create a vector mask before painting").into());
                }
                (
                    strokes.len(),
                    *stroke_digest,
                    strokes.iter().any(|s| s.id == id),
                    crate::MAX_BRUSH_POINTS,
                )
            }
            _ => return Err(CoreError::InvalidMaterial("incorrect stroke target").into()),
        };
        if duplicate {
            return Err(CoreError::InvalidMaterial("stroke ID already exists").into());
        }
        let builder = match start {
            StrokeStart::Uv(sample) => StrokeBuilder::new(id, brush, sample, limit)?,
            StrokeStart::Projected(projected) => {
                StrokeBuilder::projected(id, brush, projected, limit)?
            }
        };
        let changed = self.change_stroke(
            node,
            index,
            &builder.preview()?,
            paint,
            StrokeEdit::Insert,
            None,
        )?;
        self.stroke = Some(StrokeGesture {
            node,
            index,
            before_digest,
            builder,
            paint,
        });
        Ok(changed)
    }

    fn append_stroke(
        &mut self,
        id: StrokeId,
        samples: &[BrushSample],
    ) -> Result<bool, CommandError> {
        let active = self.match_stroke(id)?;
        let mut builder = active.builder.clone();
        builder.append(samples)?;
        let changed = self.change_stroke(
            active.node,
            active.index,
            &builder.preview()?,
            active.paint,
            StrokeEdit::Replace,
            None,
        )?;
        self.stroke.as_mut().expect("matching stroke").builder = builder;
        Ok(changed)
    }

    fn change_diff(&mut self, diff: &HistoryDiff, redo: bool) -> Result<bool, CommandError> {
        match diff {
            HistoryDiff::Name {
                node,
                before,
                after,
            } => {
                self.material
                    .as_mut()
                    .and_then(|doc| doc.layers.layer_mut(*node))
                    .ok_or(CoreError::MissingNode(node.node()))?
                    .name = if redo { after } else { before }.clone();
                Ok(true)
            }
            HistoryDiff::Tag {
                node,
                before,
                after,
            } => {
                self.material
                    .as_mut()
                    .and_then(|doc| doc.layers.layer_mut(*node))
                    .ok_or(CoreError::MissingNode(node.node()))?
                    .tag = if redo { *after } else { *before };
                Ok(true)
            }
            HistoryDiff::Arrangement {
                start,
                before,
                after,
            } => {
                let (old, next) = if redo {
                    (before, after)
                } else {
                    (after, before)
                };
                let mut doc = self
                    .material
                    .as_ref()
                    .ok_or(CommandError::NoDocument)?
                    .clone();
                let range = *start..start + old.layers.len();
                if doc.layers.layers.get(range.clone()) != Some(&old.layers) {
                    return Err(CoreError::InvalidMaterial("incorrect layer arrangement").into());
                }
                doc.layers.layers.splice(range, next.layers.iter().cloned());
                doc.base.selected_output = next.output;
                let graph = Graph::try_from(doc.compile()?)?;
                let generation = self.next_generation()?;
                if matches!(self.pending_import, Some((_, ImportPurpose::Layer { replace: Some(target), .. } | ImportPurpose::Map { node: target, .. } | ImportPurpose::Update { node: target, .. })) if doc.layers.layer(LayerId(target.0)).is_none())
                {
                    self.pending_import = None;
                }
                self.document = Some(EvaluationSnapshot { generation, graph });
                self.material = Some(doc);
                self.export_settings = next.export.clone();
                self.view.selected_layer = next.selected;
                Ok(true)
            }
            HistoryDiff::Layer(diff) => {
                self.change_layers(diff, redo)?;
                Ok(true)
            }
            HistoryDiff::MaterialOptions { before, after } => {
                let (seamless, painted_mask) = if redo { *after } else { *before };
                let material = self.material.as_ref().ok_or(CoreError::InvalidMaterial(
                    "material configuration requires a material graph",
                ))?;
                let material = crate::document::configure(material, seamless, painted_mask)?;
                self.install_material(material)?;
                Ok(true)
            }
            HistoryDiff::Intent {
                before,
                after,
                previous_size,
                previous_tiles,
                previous_pom,
            } => {
                let intent = if redo { *after } else { *before };
                let mut doc = self.material.clone().ok_or(CommandError::NoDocument)?;
                doc.layers.intent = intent;
                self.install_material_intent(doc, if redo { None } else { *previous_size })?;
                if !redo && intent != crate::MaterialIntent::UvTexture {
                    self.view.tiles = *previous_tiles;
                    self.view.pom = *previous_pom;
                }
                Ok(true)
            }
            HistoryDiff::ExportSettings { before, after } => {
                self.export_settings = if redo { after.clone() } else { before.clone() };
                Ok(true)
            }
            HistoryDiff::Map { map, before, after } => {
                self.view
                    .maps
                    .insert(*map, if redo { *after } else { *before });
                Ok(true)
            }
            HistoryDiff::Parameter(diff) => self.restore_parameter(
                diff.address,
                if redo {
                    diff.after.clone()
                } else {
                    diff.before.clone()
                },
            ),
            HistoryDiff::Parameters(diffs) => {
                self.require_document()?;
                // Expand a smart mask's interval before contracting the other end.
                // A drag can cross both old endpoints in either replay direction.
                let mut ordered: Vec<_> = diffs.iter().collect();
                ordered.sort_by_key(|diff| {
                    let (from, to) = if redo {
                        (&diff.before, &diff.after)
                    } else {
                        (&diff.after, &diff.before)
                    };
                    let (ParameterValue::Float(from), ParameterValue::Float(to)) = (from, to)
                    else {
                        return true;
                    };
                    match diff.address.parameter {
                        crate::ParameterId::MaskLow => to >= from,
                        crate::ParameterId::MaskHigh => to <= from,
                        _ => true,
                    }
                });
                let generation = self.next_generation()?;
                if self.material.is_some() {
                    // All or nothing, without copying the document.
                    let mut previous = Vec::new();
                    for diff in ordered {
                        let value = if redo { &diff.after } else { &diff.before };
                        let address = restore_address(diff.address, value);
                        match self.write_material_parameter(address, value.clone()) {
                            Ok(changed) => previous.extend(changed),
                            Err(error) => {
                                self.restore_material_params(previous);
                                return Err(error);
                            }
                        }
                    }
                } else {
                    let mut graph = self.require_document()?.graph.clone();
                    for diff in ordered {
                        let value = if redo { &diff.after } else { &diff.before };
                        let address = restore_address(diff.address, value);
                        graph.set_parameter(address.node, address.parameter, value.clone())?;
                    }
                    self.document.as_mut().expect("document").graph = graph;
                }
                self.document.as_mut().expect("document").generation = generation;
                Ok(true)
            }
            HistoryDiff::LayerImage {
                layer,
                before,
                after,
            } => {
                let descriptor = if redo { after } else { before }.clone();
                let generation = self.next_generation()?;
                let material = self.material.as_mut().ok_or(CoreError::InvalidMaterial(
                    "layer photos require a material",
                ))?;
                let previous = crate::document::set_image(material, *layer, descriptor)?;
                match material.compile().and_then(Graph::try_from) {
                    Ok(graph) => {
                        self.document = Some(EvaluationSnapshot { generation, graph });
                        Ok(true)
                    }
                    Err(error) => {
                        crate::document::set_image(material, *layer, previous)
                            .expect("restore layer image");
                        Err(error.into())
                    }
                }
            }
            HistoryDiff::Stroke(diff) => self.change_stroke(
                diff.node,
                diff.index,
                &diff.stroke,
                None,
                if redo {
                    StrokeEdit::Insert
                } else {
                    StrokeEdit::Remove
                },
                Some(if redo {
                    diff.after_digest
                } else {
                    diff.before_digest
                }),
            ),
            HistoryDiff::PaintStroke(diff) => self.change_stroke(
                diff.node,
                diff.index,
                &diff.stroke.stroke,
                Some(StrokePaint {
                    values: diff.stroke.paint,
                    erase: diff.stroke.erase,
                    clone: diff.stroke.clone,
                }),
                if redo {
                    StrokeEdit::Insert
                } else {
                    StrokeEdit::Remove
                },
                Some(if redo {
                    diff.after_digest
                } else {
                    diff.before_digest
                }),
            ),
        }
    }

    fn change_stroke(
        &mut self,
        node: NodeId,
        index: usize,
        stroke: &BrushStroke,
        paint: Option<StrokePaint>,
        edit: StrokeEdit,
        expected_digest: Option<[u8; 32]>,
    ) -> Result<bool, CommandError> {
        let mut params = self.stroke_params(node)?.into_owned();
        let mask_owner = self.mask_paint(node).map(|(index, _)| index);
        let (digest, limit) = match (&mut params, paint) {
            (
                MaterialNodeParams::PaintLayer {
                    strokes,
                    stroke_digest,
                    ..
                },
                Some(StrokePaint {
                    values,
                    erase,
                    clone,
                }),
            ) => {
                if matches!(edit, StrokeEdit::Replace) && strokes[index].stroke == *stroke {
                    return Ok(false);
                }
                edit.apply(strokes, index, || PaintStroke {
                    stroke: stroke.clone(),
                    paint: values,
                    erase,
                    clone,
                });
                *stroke_digest = crate::paint_stroke_digest(strokes)?;
                (*stroke_digest, crate::MAX_PAINT_LAYER_POINTS)
            }
            (
                MaterialNodeParams::PaintMask {
                    strokes,
                    stroke_digest,
                    ..
                },
                None,
            ) => {
                if matches!(edit, StrokeEdit::Replace) && strokes[index] == *stroke {
                    return Ok(false);
                }
                edit.apply(strokes, index, || stroke.clone());
                *stroke_digest = crate::stroke_digest(strokes)?;
                (*stroke_digest, crate::MAX_BRUSH_POINTS)
            }
            _ => return Err(CoreError::InvalidMaterial("incorrect stroke target").into()),
        };
        if expected_digest.is_some_and(|expected| expected != digest) {
            return Err(CoreError::InvalidMaterial("stroke history digest mismatch").into());
        }
        let material = self.material.as_ref().expect("material stroke target");
        let count = |n: NodeId, p: &MaterialNodeParams| match (
            if n == node { &params } else { p },
            paint,
        ) {
            (MaterialNodeParams::PaintLayer { strokes, .. }, Some(_)) => strokes
                .iter()
                .map(|s| s.stroke.point_count())
                .sum::<usize>(),
            (MaterialNodeParams::PaintMask { strokes, .. }, None) => {
                strokes.iter().map(BrushStroke::point_count).sum::<usize>()
            }
            _ => 0,
        };
        // Brush masks share one budget, including the paint nodes of disabled
        // mask items, which the graph does not hold.
        let points = if paint.is_some() {
            material
                .layers
                .walk()
                .filter_map(|l| match &l.kind {
                    LayerKind::Paint { strokes, .. } if l.id.node() != node => Some(
                        strokes
                            .iter()
                            .map(|s| s.stroke.point_count())
                            .sum::<usize>(),
                    ),
                    LayerKind::Paint { .. } => Some(count(node, &params)),
                    _ => None,
                })
                .sum::<usize>()
        } else {
            let masks = material
                .layers
                .walk()
                .flat_map(|l| &l.mask)
                .flat_map(|s| &s.items)
                .flat_map(|i| &i.derived);
            material
                .base
                .graph
                .iter()
                .map(|n| count(n.id, &n.params))
                .chain(masks.map(|n| count(n.id, &n.params)))
                .sum::<usize>()
        };
        if points > limit {
            return Err(CoreError::InvalidMaterial(
                "graph brush point limit exceeded; finish and restart",
            )
            .into());
        }
        let authored = params.clone();
        let maps = self.model_binding().map(crate::ModelBinding::map_key);
        crate::document::restrict_projected_strokes(&mut params, maps)?;
        let generation = self.next_generation()?;
        let material = self.material.as_mut().expect("material stroke target");
        crate::document::write(material, node, authored)?;
        let document = self.document.as_mut().expect("validated stroke target");
        if let Some(index) = mask_owner {
            // The same graph a recompile gives: the paint node compiles
            // verbatim (when its item is evaluated) and the mask's output stage
            // records the whole stack.
            let stack = material
                .layers
                .at(index)
                .mask
                .as_ref()
                .expect("mask paint owner");
            if document.graph.material_node(node).is_some() {
                document.graph.set_material_params(node, params)?;
            }
            let output = stack.output.id;
            let mut tail = document
                .graph
                .material_node(output)
                .ok_or(CoreError::MissingNode(output))?
                .params
                .clone();
            match &mut tail {
                MaterialNodeParams::MaskStage {
                    document: Some(recorded),
                    ..
                }
                | MaterialNodeParams::SmartMask {
                    document: Some(recorded),
                    ..
                } => {
                    *recorded = crate::document::mask_document_for_mesh(stack, maps)?;
                    document.graph.set_material_params(output, tail)?;
                }
                _ => document.graph = Graph::try_from(material.compile()?)?,
            }
        } else {
            document.graph.set_material_params(node, params)?;
        }
        document.generation = generation;
        Ok(true)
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
