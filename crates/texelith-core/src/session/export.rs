use super::{
    CommandError, CommandId, CommandRequest, DispatchState, Effect, ExportCapture, HistoryDiff,
    Session, validate_export_for_graph,
};

impl Session {
    pub(super) fn dispatch_export(
        &mut self,
        request: CommandRequest,
        state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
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
                    state.document_changed = true;
                }
                false
            }
            CommandRequest::CancelExport { job_id } => {
                state.effects.push(Effect::CancelExport { job_id });
                false
            }
            CommandRequest::SaveExportPreset {
                destination,
                preset,
            } => {
                preset.bind(&self.require_document()?.graph, &[])?;
                state.effects.push(Effect::SaveExportPreset {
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
                state.effects.push(Effect::Export {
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
                state.effects.push(Effect::SavePng {
                    destination,
                    map,
                    output,
                    generation: document.generation,
                });
                false
            }
            _ => unreachable!("export command routed to the wrong handler"),
        })
    }
}
