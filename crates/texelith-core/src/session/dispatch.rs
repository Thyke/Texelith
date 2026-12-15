//! Command availability and the dispatch entry point.

use super::history::Gesture;
use super::{DispatchState, Session};
use crate::{
    CommandAvailability, CommandError, CommandId, CommandOutcome, CommandRequest, LayerKind,
    MapKind, MaterialDocument, MaterialNodeParams, NodeKind, command_descriptors,
};

impl Session {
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

    pub(super) fn enabled(&self, id: CommandId) -> bool {
        let changed = self.gesture.as_ref().is_some_and(Gesture::changed) || self.stroke.is_some();
        match id {
            CommandId::SendToMix => self.material.is_some() && matches!(self.view.workspace, crate::WorkspaceMode::Generate | crate::WorkspaceMode::Tile),
            CommandId::BatchStart => self.batch.as_ref().is_some_and(crate::BatchJob::can_start),
            CommandId::BatchCancel => self.batch.as_ref().is_some_and(crate::BatchJob::can_cancel),
            CommandId::BatchRetryFailed => self.batch.as_ref().is_some_and(crate::BatchJob::can_retry_failed) && self.last_batch_id != Some(u64::MAX),
            CommandId::NewFromImage | CommandId::NewMix | CommandId::NewModel | CommandId::OpenProject | CommandId::SetWorkspace => true,
            CommandId::SetModelBinding => self.material.is_some() && self.gesture.is_none() && self.stroke.is_none(),
            CommandId::SetBaseSolid => self.stroke.is_none() && self.material.as_ref().and_then(MaterialDocument::base_solid).is_some(),
            CommandId::CancelExport => self.export_active,
            CommandId::SetExportSettings | CommandId::SaveExportPreset | CommandId::SaveProject | CommandId::SaveProjectAs => self.document.is_some(),
            CommandId::RequestExport => self.document.is_some() && self.export_settings.is_some(),
            CommandId::SetVisible | CommandId::SetLocked | CommandId::SetMode | CommandId::SetMesh | CommandId::SetLight | CommandId::SetTiles | CommandId::SetPom | CommandId::SetDisplacement | CommandId::SetPreviewSetup | CommandId::SetCamera | CommandId::CaptureA | CommandId::CaptureB | CommandId::SetSplit => self.document.is_some(),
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
            CommandId::ReplaceMaterialMap => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| m.layers.walk().any(|l| matches!(l.kind, LayerKind::Material { source: crate::SurfaceSource::Imported(_), .. }))),
            CommandId::UpdateMaterialSet => self.gesture.is_none() && self.stroke.is_none()
                && self.material.as_ref().is_some_and(|m| m.layers.walk().any(|l|
                    matches!(l.kind, LayerKind::Material { source: crate::SurfaceSource::Imported(_), .. })
                    || matches!(l.placement.mode, crate::PlacementMode::Strip(_)))),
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
        let previous_generation = self.document.as_ref().map(|d| d.generation);
        let mut state = DispatchState::default();
        let changed = match request {
            CommandRequest::NewMix { base, extent } => return self.new_mix(base, extent),
            CommandRequest::SetBaseSolid { values, gesture } => {
                return self.set_base_solid(values, gesture);
            }
            CommandRequest::SaveProject { .. }
            | CommandRequest::SaveProjectAs { .. }
            | CommandRequest::OpenProject { .. } => self.dispatch_project(request, &mut state)?,
            CommandRequest::SendToMix { .. }
            | CommandRequest::NewModel { .. }
            | CommandRequest::SetModelBinding { .. }
            | CommandRequest::NewFromImage { .. }
            | CommandRequest::SetParameter { .. }
            | CommandRequest::BeginGesture { .. }
            | CommandRequest::CommitGesture { .. }
            | CommandRequest::CancelGesture { .. }
            | CommandRequest::Undo
            | CommandRequest::Redo
            | CommandRequest::SetMaterialIntent { .. }
            | CommandRequest::ConfigureMaterial { .. } => {
                self.dispatch_document(request, &mut state)?
            }
            CommandRequest::AddDecalLayer { .. }
            | CommandRequest::AddMaterialLayer { .. }
            | CommandRequest::InsertGroup { .. }
            | CommandRequest::AddMaterialSet { .. }
            | CommandRequest::UpdateMaterialSet { .. }
            | CommandRequest::ReplaceMaterialMap { .. }
            | CommandRequest::AddMaterialSolid { .. }
            | CommandRequest::AddMaskedLayer { .. }
            | CommandRequest::AddAdjustLayer { .. }
            | CommandRequest::AddMaterialNoise { .. }
            | CommandRequest::AddMaterialLiquid { .. }
            | CommandRequest::ReplaceDecalImage { .. }
            | CommandRequest::ReplaceMaterialPhoto { .. }
            | CommandRequest::AddPaintLayer { .. }
            | CommandRequest::SetLayerTag { .. }
            | CommandRequest::RenameLayer { .. }
            | CommandRequest::DuplicateLayer { .. }
            | CommandRequest::GroupLayers { .. }
            | CommandRequest::UngroupLayer { .. }
            | CommandRequest::SetClip { .. }
            | CommandRequest::MoveLayerTo(_)
            | CommandRequest::RemoveLayer { .. }
            | CommandRequest::MoveLayer { .. }
            | CommandRequest::SelectLayer { .. } => self.dispatch_layer(request, &mut state)?,
            CommandRequest::LoadMaskPreset { .. }
            | CommandRequest::AddMask { .. }
            | CommandRequest::RemoveMask { .. }
            | CommandRequest::SetMaskSource { .. }
            | CommandRequest::EditMaskItem { .. }
            | CommandRequest::ImportMaskImage { .. } => self.dispatch_mask(request, &mut state)?,
            CommandRequest::BeginPaintStroke { .. }
            | CommandRequest::BeginStroke { .. }
            | CommandRequest::BeginMaskStroke { .. }
            | CommandRequest::BeginProjectedStroke { .. }
            | CommandRequest::AppendStroke { .. }
            | CommandRequest::CommitStroke { .. }
            | CommandRequest::CancelStroke { .. } => self.dispatch_paint(request, &mut state)?,
            CommandRequest::SelectOutput { .. }
            | CommandRequest::InspectSeams { .. }
            | CommandRequest::SelectMap { .. }
            | CommandRequest::SetVisible { .. }
            | CommandRequest::SetLocked { .. }
            | CommandRequest::SetWorkspace { .. }
            | CommandRequest::SetMode { .. }
            | CommandRequest::SetMesh { .. }
            | CommandRequest::SetLight { .. }
            | CommandRequest::SetTiles { .. }
            | CommandRequest::SetPom { .. }
            | CommandRequest::SetDisplacement { .. }
            | CommandRequest::SetPreviewSetup { .. }
            | CommandRequest::SetCamera { .. }
            | CommandRequest::CaptureA { .. }
            | CommandRequest::CaptureB { .. }
            | CommandRequest::SetSplit { .. } => self.dispatch_view(request, &mut state)?,
            CommandRequest::SetExportSettings { .. }
            | CommandRequest::CancelExport { .. }
            | CommandRequest::SaveExportPreset { .. }
            | CommandRequest::RequestExport { .. }
            | CommandRequest::BatchStart { .. }
            | CommandRequest::BatchCancel { .. }
            | CommandRequest::BatchRetryFailed { .. }
            | CommandRequest::SavePng { .. } => self.dispatch_export(request, &mut state)?,
        };
        if self.document.as_ref().map(|d| d.generation) != previous_generation {
            state.document_changed = true;
            state.preview_changed = true;
        }
        // Visibility/lock edits already participate in the document revision.
        if self.document.is_some()
            && !state.document_changed
            && crate::SavedView::from(self.view.clone()) != persisted_view_before
        {
            self.view_revision = self.view_revision.saturating_add(1);
        }
        if state.document_changed {
            self.document_revision = self.document_revision.saturating_add(1);
        }
        if state.preview_changed {
            self.request_id = self.request_id.saturating_add(1);
        }
        Ok(self.outcome(state.effects, changed))
    }
}
