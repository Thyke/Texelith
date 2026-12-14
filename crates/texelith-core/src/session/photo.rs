//! Photo imports: decal and material layers and the whole-material import.

use super::Session;
use super::history::HistoryDiff;
use super::import::{ImportPurpose, PhotoKind};
use crate::{
    CommandError, CommandId, CommandOutcome, CoreError, Effect, Graph, ImportToken, Node, NodeId,
    NodeKind, NodeParams, SourceDescriptor,
};

impl Session {
    pub(super) fn request_layer_photo(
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
    /// Complete the pending decal photo load with its decoded descriptor.
    pub fn complete_decal_import(
        &mut self,
        token: ImportToken,
        descriptor: SourceDescriptor,
    ) -> Result<CommandOutcome, CommandError> {
        self.complete_layer_photo(token, descriptor, PhotoKind::Decal)
    }

    /// Add a material layer or replace its photo, according to the pending request.
    /// Complete the pending material-layer photo load with its decoded descriptor.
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
    /// Complete the pending image-document import with its decoded descriptor.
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
    /// Complete the pending photo-material import using the default normal convention.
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
    /// Complete the pending photo-material import with its normal convention.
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
}
