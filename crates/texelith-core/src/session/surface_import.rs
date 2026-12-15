//! Imported surface sets, per-map imports and flattened surfaces.

use super::Session;
use super::import::{ImportPurpose, set_purpose};
use crate::document::LayerDiff;
use crate::{
    CommandError, CommandId, CommandOutcome, CoreError, ImportToken, LayerId, LayerKind, NodeId,
    SourceDescriptor,
};

impl Session {
    pub(super) fn insert_surface(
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

    pub(super) fn imported_maps(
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

    pub(super) fn material_set_target(&self, node: NodeId) -> Result<usize, CoreError> {
        let doc = self.material.as_ref().ok_or(CoreError::MissingNode(node))?;
        if let Some(index) = doc.layers.position(LayerId(node.0))
            && matches!(
                doc.layers.at(index).placement.mode,
                crate::PlacementMode::Strip(_)
            )
        {
            return Ok(index);
        }
        self.imported_maps(node).map(|(index, _)| index)
    }

    /// Install a built-in material inside the existing trim strip.
    pub fn fill_trim_strip(
        &mut self,
        node: NodeId,
        source: crate::SurfaceSource,
    ) -> Result<CommandOutcome, CommandError> {
        self.require_surface_edit(CommandId::AddMaterialSolid)?;
        self.ensure_unlocked(node)?;
        if self.pending_import.is_some() {
            return Err(CommandError::Disabled(CommandId::AddMaterialSolid));
        }
        if !matches!(
            source,
            crate::SurfaceSource::Solid(_)
                | crate::SurfaceSource::Noise(_)
                | crate::SurfaceSource::Liquid(_)
        ) {
            return Err(CoreError::InvalidMaterial("expected built-in strip material").into());
        }
        let doc = self.material.as_ref().ok_or(CoreError::MissingNode(node))?;
        let index = doc
            .layers
            .position(LayerId(node.0))
            .ok_or(CoreError::MissingNode(node))?;
        let layer = doc.layers.at(index).clone();
        let mut next = layer.clone();
        match &mut next.kind {
            LayerKind::Material {
                source: current, ..
            } if matches!(next.placement.mode, crate::PlacementMode::Strip(_)) => {
                *current = source;
            }
            _ => return Err(CoreError::InvalidMaterial("target must be a trim strip").into()),
        }
        if next == layer {
            return Ok(self.finish_surface_import(false));
        }
        self.edit_layer(LayerDiff {
            from: Some(index),
            to: Some(index),
            layer,
            changed: Some(Box::new(next)),
        })?;
        Ok(self.finish_surface_import(true))
    }

    /// Install the complete decoded set in one history entry. Token, channels
    /// and convention must correspond to the host's load request.
    /// Complete the pending material-set load with the frontend's decoded maps.
    pub fn complete_material_set_import(
        &mut self,
        token: ImportToken,
        maps: crate::SurfaceMaps<SourceDescriptor>,
    ) -> Result<CommandOutcome, CommandError> {
        self.install_material_set_import(token, maps, false)
    }

    /// Complete the pending material-set import, optionally inserting it at full coverage.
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
            self.ensure_unlocked(node)?;
            let index = self.material_set_target(node)?;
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

    /// Complete a pending flatten bake over the same entering stack and keep its output address.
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
    /// Complete a pending material-map or mask-image load after decoding the image.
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
                library,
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
                    source: component, ..
                } = &mut kind
                else {
                    return Err(CoreError::InvalidMaterial("expected a texture mask").into());
                };
                let adjustments = component
                    .texture_adjustments()
                    .ok_or(CoreError::InvalidMaterial("expected a texture mask"))?;
                let (channel, tiling, offset) = match *component {
                    crate::MaskComponent::TextureMap {
                        channel,
                        tiling,
                        offset,
                        library: was_library,
                        ..
                    } if library == was_library => (channel, tiling, offset),
                    _ => (crate::MaskChannel::default(), 1, [0.0; 2]),
                };
                *component = crate::MaskComponent::TextureMap {
                    image: crate::ImageSource {
                        node: NodeId(0),
                        source,
                    },
                    channel,
                    tiling,
                    offset,
                    library,
                    adjustments,
                };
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
                            library,
                            adjustments: Default::default(),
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

    pub(super) fn finish_surface_import(&mut self, changed: bool) -> CommandOutcome {
        self.pending_import = None;
        if changed {
            self.document_revision = self.document_revision.saturating_add(1);
            self.request_id = self.request_id.saturating_add(1);
        }
        self.outcome(Vec::new(), changed)
    }
}
