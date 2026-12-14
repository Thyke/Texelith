//! Project assets and the begin/complete flow of opening a project.

use super::Session;
use crate::{CommandError, CommandOutcome, CoreError, EvaluationSnapshot};

impl Session {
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

    /// Complete a pending project open after the frontend validates and loads its assets.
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
}
