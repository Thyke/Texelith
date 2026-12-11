use super::{CommandError, CommandRequest, DispatchState, Effect, Session};

impl Session {
    pub(super) fn dispatch_project(
        &mut self,
        request: CommandRequest,
        state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
            CommandRequest::SaveProject { ref destination }
            | CommandRequest::SaveProjectAs { ref destination } => {
                self.document.as_ref().ok_or(CommandError::NoDocument)?;
                state.effects.push(Effect::SaveProject {
                    destination: destination.clone(),
                    save_as: matches!(request, CommandRequest::SaveProjectAs { .. }),
                });
                false
            }
            CommandRequest::OpenProject { token, source } => {
                self.begin_project_open(token)?;
                state.effects.push(Effect::OpenProject { token, source });
                false
            }
            _ => unreachable!("project command routed to the wrong handler"),
        })
    }
}
