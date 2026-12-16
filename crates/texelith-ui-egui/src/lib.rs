//! Native eframe bootstrap and immutable shared-device display bridge.

#[cfg(test)]
#[path = "../../texelith-gpu/tests/common/gpu_availability.rs"]
mod gpu_availability;

mod app;
mod autosave;
pub mod batch_jobs;
pub mod command_adapter;
pub mod compare;
pub mod controls;
mod display;
pub mod export_jobs;
#[cfg(any(test, feature = "harness"))]
pub mod export_perf;
pub mod input_locale;
pub mod inspectors;
mod integration;
mod io_worker;
mod library;
pub mod material_ui;
#[cfg(any(test, feature = "harness"))]
pub mod measurement;
pub mod pack;
pub mod packing_editor;
#[cfg(any(test, feature = "harness"))]
pub mod perf_metrics;
#[cfg(any(test, feature = "harness"))]
mod perf_normal;
#[cfg(any(test, feature = "harness"))]
mod perf_runtime;
mod platform;
pub mod project_batch;
pub mod routing;
pub mod startup;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod test_support;
mod theme;
mod watch;
pub mod workspace;

pub use app::run;
pub use display::{DisplayBridge, DisplayLease, SharedGpu};
