use super::{
    CommandError, CommandId, CommandRequest, CoreError, DispatchState, Effect, HistoryDiff,
    ImportPurpose, LayerDiff, LayerId, LayerKind, PhotoKind, Session, set_purpose,
};

impl Session {
    pub(super) fn dispatch_layer(
        &mut self,
        request: CommandRequest,
        state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
            CommandRequest::AddDecalLayer { token, source } => {
                state.effects.push(self.request_layer_photo(
                    PhotoKind::Decal,
                    None,
                    token,
                    source,
                )?);
                false
            }
            CommandRequest::AddMaterialLayer { token, source } => {
                state.effects.push(self.request_layer_photo(
                    PhotoKind::Material,
                    None,
                    token,
                    source,
                )?);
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
                    state.effects.push(Effect::LoadGroupAssets {
                        token,
                        files: imports,
                    });
                    false
                }
            }
            CommandRequest::AddMaterialSet { token, files } => {
                self.require_surface_edit(CommandId::AddMaterialSet)?;
                let purpose = set_purpose(&files)?;
                self.pending_import = Some((token, purpose));
                self.pending_project_open = None;
                state.effects.push(Effect::LoadMaterialSet {
                    token,
                    files: *files,
                });
                false
            }
            CommandRequest::UpdateMaterialSet { node, token, files } => {
                self.require_surface_edit(CommandId::UpdateMaterialSet)?;
                self.ensure_unlocked(node)?;
                self.material_set_target(node)?;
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
                state.effects.push(Effect::LoadMaterialSet {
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
                state.effects.push(Effect::LoadMaterialMap {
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
            CommandRequest::AddMaskedLayer { add, mask, name } => {
                mask.validate()?;
                let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
                if mask.images().next().is_some() {
                    return Err(CoreError::InvalidMaterial(
                        "a masked layer takes a mask without images",
                    )
                    .into());
                }
                if doc.model.is_none()
                    && mask.items.iter().any(|i| {
                        matches!(&i.kind, crate::MaskItemKind::Component { source, .. }
                            if source.is_mesh_component())
                    })
                {
                    return Err(
                        CoreError::InvalidMaterial("mesh mask requires a Model document").into(),
                    );
                }
                let token = match &*add {
                    CommandRequest::AddMaterialLayer { token, .. }
                    | CommandRequest::AddMaterialSet { token, .. } => Some(*token),
                    CommandRequest::AddMaterialSolid { .. }
                    | CommandRequest::AddMaterialNoise { .. }
                    | CommandRequest::AddMaterialLiquid { .. }
                    | CommandRequest::AddAdjustLayer { .. } => None,
                    _ => {
                        return Err(CoreError::InvalidMaterial(
                            "a masked layer wraps a material layer add",
                        )
                        .into());
                    }
                };
                let name = name
                    .map(|n| n.trim().to_owned())
                    .filter(|n| !n.is_empty() && n.len() <= 180);
                let previous = self
                    .layer_mask
                    .replace(super::LayerMask { token, mask, name });
                match self.dispatch_layer(*add, state) {
                    Ok(changed) => {
                        if token.is_none() {
                            self.layer_mask = None;
                        }
                        changed
                    }
                    Err(error) => {
                        self.layer_mask = previous;
                        return Err(error);
                    }
                }
            }
            CommandRequest::AddAdjustLayer { settings } => {
                self.require_surface_edit(CommandId::AddMaterialSolid)?;
                let (values, channels) = settings.layer_values();
                values.validate()?;
                channels.validate()?;
                let doc = self.material.as_ref().ok_or(CommandError::NoDocument)?;
                let mut layer =
                    crate::document::new_surface(doc, &self.require_document()?.graph, |_| {
                        Ok(crate::SurfaceSource::Solid(values))
                    })?;
                layer.channels = channels;
                if let LayerKind::Material { height_blend, .. } = &mut layer.kind {
                    height_blend.enabled = false;
                }
                self.insert_above_selection(layer)?;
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
                state.effects.push(self.request_layer_photo(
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
                state.effects.push(self.request_layer_photo(
                    PhotoKind::Material,
                    Some(node),
                    token,
                    source,
                )?);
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
                state.document_changed = before != tag;
                if state.document_changed {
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
                state.document_changed = layer.name != after;
                if state.document_changed {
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
            _ => unreachable!("layer command routed to the wrong handler"),
        })
    }
}
