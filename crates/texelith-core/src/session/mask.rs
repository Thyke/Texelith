use super::{
    CommandError, CommandId, CommandRequest, CoreError, DispatchState, Effect, HistoryDiff,
    ImportPurpose, LayerDiff, MaskEdit, Session,
};

impl Session {
    pub(super) fn dispatch_mask(
        &mut self,
        request: CommandRequest,
        state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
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
                    state.effects.push(Effect::LoadGroupAssets { token, files });
                    false
                }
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
                library,
            } => {
                self.require_surface_edit(CommandId::EditMaskItem)?;
                self.pending_import = Some((
                    token,
                    ImportPurpose::MaskImage {
                        node,
                        replace,
                        revision: self.document_revision,
                        library,
                    },
                ));
                self.pending_project_open = None;
                state.effects.push(Effect::LoadMaterialMap {
                    token,
                    source,
                    channel: crate::OutputPort::Mask,
                    convention: None,
                });
                false
            }
            _ => unreachable!("mask command routed to the wrong handler"),
        })
    }
}
