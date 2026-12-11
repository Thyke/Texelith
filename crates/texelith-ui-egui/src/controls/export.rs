use super::export_controls::ExportField;
use crate::export_jobs::{ExportOptions, JobStatus};
use std::{collections::VecDeque, path::PathBuf};

/// Coordinates export jobs across the two document slots.
#[derive(Default)]
pub(crate) struct ExportController {
    pub(super) busy: bool,
    pub(super) native_options: VecDeque<ExportOptions>,
}

/// Export recipe controls and job messages for one document.
#[derive(Default)]
pub(crate) struct ExportState {
    pub(crate) options: ExportOptions,
    pub(crate) feedback: String,
    pub(super) status: Option<JobStatus>,
    pub(super) reveal_field: Option<ExportField>,
    pub(crate) packing: crate::packing_editor::DraftState,
    pub(crate) naming: Option<String>,
    pub(crate) folder_base: Option<PathBuf>,
    pub(crate) detail: String,
}
