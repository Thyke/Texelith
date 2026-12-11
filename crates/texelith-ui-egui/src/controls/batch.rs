use crate::batch_jobs::{Status, Submission};
use texelith_core::ImportToken;

/// UI requests and status exchanged with the asynchronous batch worker.
#[derive(Default)]
pub(crate) struct BatchController {
    pub(crate) submission: Option<Submission>,
    pub(crate) status: Status,
    pub(crate) dirty: bool,
    pub(crate) cancel_requested: bool,
    pub(crate) interactive_import: Option<ImportToken>,
}
