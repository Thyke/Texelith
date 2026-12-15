//! Document slots: switching families, dirty state and window close review.
use super::*;

impl Controls {
    const DOCUMENTS: [DocumentFamily; 2] = [DocumentFamily::Material, DocumentFamily::Mix];

    pub(super) fn family_for_workspace(
        mode: texelith_core::WorkspaceMode,
    ) -> Option<DocumentFamily> {
        use texelith_core::WorkspaceMode::*;
        match mode {
            Generate | Tile | Paint => Some(DocumentFamily::Material),
            Mix => Some(DocumentFamily::Mix),
            Export => None,
        }
    }
}

impl Controls {
    pub(crate) fn doc(&self) -> &DocumentState {
        &self.docs[self.active as usize]
    }

    pub(crate) fn gpu_viewport(&self) -> Option<&crate::compare::Viewport> {
        self.doc().gpu_viewport.as_deref()
    }

    pub(crate) fn doc_mut(&mut self) -> &mut DocumentState {
        &mut self.docs[self.active as usize]
    }

    pub(crate) fn activate_document(&mut self, family: DocumentFamily) {
        if !self.material_mode || self.active == family {
            return;
        }
        self.action(UiAction::FocusLost);
        // The parked document gets a recovery copy if it changed.
        self.autosave_before_switch();
        self.doc_mut().inspectors.cancel_transients();
        if let Some(viewport) = &mut self.doc_mut().gpu_viewport {
            viewport.suspended();
        }
        self.active = family;
        self.slot_revision += 1;
        self.render_revision += 1;
    }

    pub(crate) fn document_busy(&self) -> bool {
        self.project_busy()
            || self.batch.interactive_import.is_some()
            || self.library.busy()
            || self.library.flatten.busy()
            || self.library.smart.busy()
            || self.export_busy()
            || self
                .effects
                .iter()
                .any(|effect| matches!(effect, Effect::Export { .. }))
            || self.batch.status.busy
    }

    pub(crate) fn inactive_source_hashes(&self) -> Vec<[u8; 32]> {
        Self::DOCUMENTS
            .into_iter()
            .filter(|&family| family != self.active)
            .flat_map(|family| self.docs[family as usize].projects.source_hashes())
            .collect()
    }

    pub(crate) fn resume_document_switch(&mut self) {
        if !self.document_busy()
            && self.input.pending.is_none()
            && let Some(mode) = self.pending_tab.take()
        {
            self.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
        }
    }

    pub(crate) fn request_window_close(&mut self) {
        self.action(UiAction::FocusLost);
        self.closing_window = true;
        self.close_reviewed = [false; 2];
    }

    pub(crate) fn review_window_close(&mut self) {
        if self.document_busy() || self.input.pending.is_some() {
            return;
        }
        if self.document_dirty(false) && !self.close_reviewed[self.active as usize] {
            self.workspace.close_document = true;
        } else if let Some(family) = Self::DOCUMENTS.into_iter().find(|&family| {
            family != self.active
                && !self.close_reviewed[family as usize]
                && self.family_dirty(family)
        }) {
            self.workspace.close_document = false;
            self.activate_document(family);
            self.workspace.close_document = true;
        } else {
            self.close_approved = true;
            self.closing_window = false;
        }
    }

    pub(crate) fn discard_for_window_close(&mut self) {
        self.workspace.close_document = false;
        self.close_reviewed[self.active as usize] = true;
        self.review_window_close();
    }

    pub(crate) fn family_dirty(&self, family: DocumentFamily) -> bool {
        let session = &self.docs[family as usize].session;
        session.has_document() && session.has_unsaved_project()
    }

    pub(crate) fn document_dirty(&self, parked: bool) -> bool {
        if parked {
            Self::DOCUMENTS
                .into_iter()
                .any(|family| family != self.active && self.family_dirty(family))
        } else {
            self.family_dirty(self.active)
        }
    }

    pub(crate) fn family_label(&self) -> String {
        Self::document_label(self.active)
    }

    pub(crate) fn document_label(family: DocumentFamily) -> String {
        crate::workspace::labels::text(match family {
            DocumentFamily::Material => "document-material",
            DocumentFamily::Mix => "workspace-mix",
        })
    }
}
