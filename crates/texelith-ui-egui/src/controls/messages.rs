use std::time::Instant;

/// Feedback for the active command and the latest transient notification.
#[derive(Default)]
pub(crate) struct Messages {
    pub(crate) command: String,
    pub(crate) toast: Option<(String, Instant)>,
}
