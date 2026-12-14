//! Pending import purposes and the group, mask-preset and token handling shared by imports.

use super::Session;
use crate::document::LayerDiff;
use crate::{
    CommandError, CommandId, CommandOutcome, CoreError, EvaluationSnapshot, Graph, ImportToken,
    LayerId, LayerKind, MaterialDocument, NodeId, SourceDescriptor, ViewState,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ImportPurpose {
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
        library: bool,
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
pub(super) enum PhotoKind {
    Decal,
    Material,
}

pub(super) fn set_purpose<T>(maps: &crate::SurfaceMaps<T>) -> Result<ImportPurpose, CoreError> {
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
    pub(super) fn image(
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

impl Session {
    pub(super) fn require_surface_edit(&self, command: CommandId) -> Result<(), CommandError> {
        if self.enabled(command) {
            Ok(())
        } else {
            Err(CommandError::Disabled(command))
        }
    }

    pub(super) fn insert_group(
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

    pub(super) fn install_mask_preset(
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
    /// Complete a pending group or mask-preset import after decoding its assets.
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

    pub(super) fn install_import(
        &mut self,
        graph: Graph,
        workspace: crate::WorkspaceMode,
    ) -> Result<CommandOutcome, CommandError> {
        let generation = self.next_generation()?;
        self.material = MaterialDocument::from_graph(&graph);
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.view = ViewState {
            workspace,
            displacement: crate::Displacement::for_new_document(),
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

    pub(super) fn match_import(
        &self,
        token: ImportToken,
        purpose: ImportPurpose,
    ) -> Result<(), CommandError> {
        if self.pending_import == Some((token, purpose)) {
            Ok(())
        } else {
            Err(CommandError::StaleImport(token))
        }
    }
}
