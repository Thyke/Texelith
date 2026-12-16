//! Watch folder for open documents: auto-export after each save (and,
//! optionally, after idle edits) with the document's last export settings,
//! and a Material document's source photo that changes on disk.
//!
//! Auto-export reuses the export transaction path of a manual export. It only
//! writes into the folder of the last export the person finished by hand,
//! where the existing files may be replaced; nothing else is overwritten.
pub(crate) mod labels;
#[cfg(test)]
pub(crate) mod tests;

use crate::{
    controls::{Controls, DocumentFamily},
    export_jobs::{ExportOptions, JobStatus},
};
use labels::{text, with};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// How often a watched source file's size and time are read.
const SOURCE_POLL: Duration = Duration::from_secs(1);
/// Idle delays offered for auto-export after edits, in seconds.
pub(crate) const IDLE_CHOICES: [u32; 4] = [10, 30, 60, 300];

/// A manual export as auto-export reuses it: its confirmed folder (in
/// `options.destination`) and the document revision it captured.
#[derive(Clone, Debug)]
pub(crate) struct LastExport {
    pub options: ExportOptions,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    Save,
    Idle,
    Reload,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AutoJob {
    #[default]
    Idle,
    /// The export effect is queued; the next job status is ours.
    Requested,
    Running(u64),
}

struct SourceStamp {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    checked: Instant,
}

/// Watch state of one document slot. A new document in the slot starts over.
pub(crate) struct DocWatch {
    pub auto_export: bool,
    pub idle: bool,
    pub idle_seconds: u32,
    pub watch_source: bool,
    /// The last manual export this document finished.
    pub(crate) last: Option<LastExport>,
    /// A manual export in flight; it becomes `last` once it completes.
    pub(crate) requested: Option<LastExport>,
    pub(crate) pending: Option<Trigger>,
    pub(crate) job: AutoJob,
    job_revision: u64,
    /// When the last auto-export finished.
    pub(crate) finished: Option<Instant>,
    pub(crate) error: Option<String>,
    exported_revision: Option<u64>,
    failed_revision: Option<u64>,
    /// Document id and unsaved state seen on the previous tick.
    seen: Option<(u64, bool)>,
    /// The current revision and when it appeared, for idle exports.
    edit: Option<(u64, Instant)>,
    source: Option<SourceStamp>,
    /// A changed source waiting for the person's answer.
    pub(crate) source_changed: Option<PathBuf>,
    /// The source being reloaded through a project reopen.
    reloading: Option<PathBuf>,
}

impl Default for DocWatch {
    fn default() -> Self {
        Self {
            auto_export: false,
            idle: false,
            idle_seconds: 30,
            watch_source: false,
            last: None,
            requested: None,
            pending: None,
            job: AutoJob::Idle,
            job_revision: 0,
            finished: None,
            error: None,
            exported_revision: None,
            failed_revision: None,
            seen: None,
            edit: None,
            source: None,
            source_changed: None,
            reloading: None,
        }
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl Controls {
    /// Per-frame watch work, before the export coordinator takes effects:
    /// notice saves and idle edits, poll the source photo, continue a reload
    /// and start a due auto-export for the active document.
    pub(crate) fn tick_watch(&mut self) {
        let now = Instant::now();
        for family in [DocumentFamily::Material, DocumentFamily::Mix] {
            self.observe_document(family, now);
        }
        self.poll_watched_source(now);
        self.continue_source_reload();
        self.start_due_auto_export();
    }

    fn observe_document(&mut self, family: DocumentFamily, now: Instant) {
        let doc = &mut self.docs[family as usize];
        let id = doc.projects.document_id;
        let has = doc.session.has_document();
        let dirty = has && doc.session.has_unsaved_project();
        let revision = doc.session.document_revision();
        let saved = doc.projects.path.is_some();
        let w = &mut doc.watch;
        match w.seen {
            Some((seen, ..)) if seen != id => {
                if w.reloading.take().is_some() {
                    // Our own reopen: keep the settings, export the result.
                    if w.auto_export {
                        w.pending = Some(Trigger::Reload);
                    }
                    w.source = None;
                    w.edit = None;
                    w.exported_revision = None;
                    w.failed_revision = None;
                } else {
                    *w = DocWatch::default();
                }
            }
            // A save of this document finished (Save As included).
            Some((_, was_dirty)) if was_dirty && !dirty && has && saved && w.auto_export => {
                w.pending = Some(Trigger::Save);
            }
            _ => {}
        }
        w.seen = Some((id, dirty));
        if w.edit.is_none_or(|(seen, _)| seen != revision) {
            w.edit = Some((revision, now));
        }
        let idle_due = w.edit.is_some_and(|(_, since)| {
            now.duration_since(since) >= Duration::from_secs(u64::from(w.idle_seconds))
        });
        if w.auto_export
            && w.idle
            && has
            && idle_due
            && w.pending.is_none()
            && w.job == AutoJob::Idle
            && w.last.is_some()
            && w.exported_revision != Some(revision)
            && w.failed_revision != Some(revision)
        {
            w.pending = Some(Trigger::Idle);
        }
    }

    fn start_due_auto_export(&mut self) {
        let Some(trigger) = self.watch.pending else {
            return;
        };
        if !self.session.has_document()
            || self.document_busy()
            || self.input.pending.is_some()
            || self.watch.job != AutoJob::Idle
        {
            return;
        }
        self.watch.pending = None;
        let revision = self.session.document_revision();
        let Some(last) = self.watch.last.clone() else {
            if trigger != Trigger::Idle {
                self.auto_export_failed(text("auto-export-needs-export"), revision);
            }
            return;
        };
        match self.request_auto_export(&last) {
            Ok(()) => {
                self.watch.job = AutoJob::Requested;
                self.watch.job_revision = revision;
            }
            Err(error) => self.auto_export_failed(error, revision),
        }
    }

    /// Whether the active document has an auto-export effect waiting for the
    /// export coordinator.
    pub(crate) fn auto_export_requested(&self) -> bool {
        self.watch.job == AutoJob::Requested
    }

    /// Record a failure once: the status bar keeps the message and the toast
    /// shows it only when it changed. Idle exports do not retry the same
    /// revision.
    pub(crate) fn auto_export_failed(&mut self, error: String, revision: u64) {
        let message = with("auto-export-failed", &[("error", error.clone().into())]);
        if self.watch.error.as_ref() != Some(&error) {
            self.messages.toast = Some((message, Instant::now()));
        }
        self.watch.error = Some(error);
        self.watch.failed_revision = Some(revision);
        self.watch.job = AutoJob::Idle;
    }

    /// Claims the job status of an auto-export. Returns true when `status`
    /// belongs to one, so the manual export messages stay quiet.
    pub(crate) fn watch_export_status(&mut self, status: &JobStatus) -> bool {
        match self.watch.job {
            AutoJob::Requested => self.watch.job = AutoJob::Running(status.job_id),
            AutoJob::Running(id) if id == status.job_id => {}
            _ => {
                self.finish_manual_export(status);
                return false;
            }
        }
        if status.terminal() {
            let revision = self.watch.job_revision;
            self.watch.job = AutoJob::Idle;
            match status.stage {
                texelith_gpu::ExportStage::Completed => {
                    self.watch.finished = Some(Instant::now());
                    self.watch.error = None;
                    self.watch.exported_revision = Some(revision);
                    self.watch.failed_revision = None;
                }
                texelith_gpu::ExportStage::Failed => {
                    let error = status.error.clone().unwrap_or_default();
                    self.auto_export_failed(error, revision);
                }
                _ => {}
            }
        }
        true
    }

    /// A manual export request was accepted with these settings.
    pub(crate) fn remember_manual_export(&mut self, settings: LastExport) {
        self.watch.requested = Some(settings);
    }

    fn finish_manual_export(&mut self, status: &JobStatus) {
        if status.stage == texelith_gpu::ExportStage::Completed
            && let Some(mut settings) = self.watch.requested.take()
        {
            settings.options.destination = status.destination.clone();
            settings.options.replace_existing = false;
            self.watch.exported_revision = Some(settings.revision);
            self.watch.last = Some(settings);
        } else if status.terminal() && status.stage != texelith_gpu::ExportStage::Completed {
            self.watch.requested = None;
        }
    }

    /// The status bar line for the active document's auto-export.
    pub(crate) fn auto_export_status(&self) -> Option<String> {
        let w = &self.watch;
        if !w.auto_export {
            return None;
        }
        if w.job != AutoJob::Idle {
            return Some(text("auto-export-running"));
        }
        if let Some(error) = &w.error {
            return Some(with(
                "auto-export-failed",
                &[("error", error.clone().into())],
            ));
        }
        let elapsed = w.finished?.elapsed();
        Some(if elapsed < Duration::from_secs(60) {
            text("auto-export-done-now")
        } else {
            with(
                "auto-export-done-minutes",
                &[("minutes", (elapsed.as_secs() / 60).into())],
            )
        })
    }

    /// The Material document's source photo, while it is the active document.
    pub(crate) fn watched_source_path(&self) -> Option<PathBuf> {
        if self.active != DocumentFamily::Material {
            return None;
        }
        let snapshot = self.session.snapshot()?;
        let nodes = snapshot.graph.material_nodes();
        let source = nodes
            .iter()
            .find_map(|node| node.params.color_source().cloned())
            .or_else(|| {
                nodes
                    .iter()
                    .find_map(|node| node.params.clone().linked_source_mut().cloned())
            })?;
        self.project_source_path(&source).map(Path::to_path_buf)
    }

    fn poll_watched_source(&mut self, now: Instant) {
        let material = &self.docs[DocumentFamily::Material as usize];
        if !material.watch.watch_source || !material.session.has_document() {
            self.docs[DocumentFamily::Material as usize].watch.source = None;
            return;
        }
        if material
            .watch
            .source
            .as_ref()
            .is_some_and(|s| now.duration_since(s.checked) < SOURCE_POLL)
        {
            return;
        }
        let Some(path) = self.watched_source_path() else {
            return;
        };
        let current = stamp(&path);
        let w = &mut self.docs[DocumentFamily::Material as usize].watch;
        match &mut w.source {
            Some(source) if source.path == path => {
                source.checked = now;
                if current.is_some() && source.stamp != current {
                    source.stamp = current;
                    w.source_changed = Some(path);
                }
            }
            _ => {
                w.source = Some(SourceStamp {
                    path,
                    stamp: current,
                    checked: now,
                });
            }
        }
        let automatic = w.auto_export && w.source_changed.is_some();
        // With auto-export on, a clean saved document reloads by itself.
        if automatic
            && !self.session.has_unsaved_project()
            && self.projects.path.is_some()
            && !self.document_busy()
        {
            self.reload_watched_source();
        }
    }

    /// Reopen the saved project so its changed source is decoded again,
    /// keeping every edit made to the material. Unsaved edits go through the
    /// usual discard prompt.
    pub(crate) fn reload_watched_source(&mut self) {
        let Some(changed) = self.watch.source_changed.take() else {
            return;
        };
        let Some(project) = self.projects.path.clone() else {
            self.projects.feedback = text("watch-source-save-first");
            return;
        };
        self.watch.reloading = Some(changed);
        self.open_project_path(project);
    }

    pub(crate) fn ignore_watched_source(&mut self) {
        self.watch.source_changed = None;
    }

    /// Accept the changed file during our own reopen; other relink questions
    /// stay with the person.
    fn continue_source_reload(&mut self) {
        let Some(changed) = self.watch.reloading.clone() else {
            return;
        };
        let accept = self.project_asset_issues().first().is_some_and(|issue| {
            issue.changed
                && crate::library::path_key(&issue.path) == crate::library::path_key(&changed)
        });
        if accept {
            if let Err(error) =
                self.resolve_project_asset(crate::project_batch::AssetChoice::UseChanged)
            {
                self.projects.feedback = error;
                self.watch.reloading = None;
            } else {
                self.messages.toast = Some((
                    with(
                        "watch-source-reloaded",
                        &[("name", file_name(&changed).into())],
                    ),
                    Instant::now(),
                ));
            }
        } else if !self.project_busy() && self.project_asset_issues().is_empty() {
            // The reopen ended without a new document (cancelled or failed).
            let reopened = self
                .watch
                .seen
                .as_ref()
                .is_some_and(|(id, ..)| *id != self.projects.document_id);
            if !reopened && self.input.pending.is_none() {
                self.watch.reloading = None;
            }
        }
    }

    /// The source-change banner for the active Material document.
    pub(crate) fn watched_source_banner(&mut self, ui: &mut egui::Ui) {
        let Some(changed) = self.watch.source_changed.clone() else {
            return;
        };
        ui.colored_label(
            crate::theme::SECONDARY,
            with(
                "watch-source-changed",
                &[("name", file_name(&changed).into())],
            ),
        );
        ui.horizontal(|ui| {
            let saved = self.projects.path.is_some();
            if ui
                .add_enabled(
                    saved && !self.document_busy(),
                    egui::Button::new(text("watch-source-reload")),
                )
                .on_disabled_hover_text(text("watch-source-save-first"))
                .clicked()
            {
                self.reload_watched_source();
            }
            if ui.button(text("watch-source-ignore")).clicked() {
                self.ignore_watched_source();
            }
        });
    }

    /// Auto-export and source watch controls in the export panel.
    pub(crate) fn watch_controls(&mut self, ui: &mut egui::Ui) {
        ui.add_space(crate::theme::XS);
        ui.checkbox(&mut self.watch.auto_export, text("auto-export"))
            .on_hover_text(text("auto-export-tip"));
        if self.watch.auto_export {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.watch.idle, text("auto-export-idle"));
                let seconds = self.watch.idle_seconds;
                egui::ComboBox::from_id_salt("auto-export-idle-seconds")
                    .width(70.)
                    .selected_text(with("auto-export-seconds", &[("seconds", seconds.into())]))
                    .show_ui(ui, |ui| {
                        for choice in IDLE_CHOICES {
                            ui.selectable_value(
                                &mut self.watch.idle_seconds,
                                choice,
                                with("auto-export-seconds", &[("seconds", choice.into())]),
                            );
                        }
                    });
            });
            match &self.watch.last {
                Some(last) => {
                    ui.weak(with(
                        "auto-export-folder",
                        &[(
                            "path",
                            crate::library::normal_path(&last.options.destination)
                                .display()
                                .to_string()
                                .into(),
                        )],
                    ));
                }
                None => {
                    ui.weak(text("auto-export-needs-export"));
                }
            }
            if let Some(status) = self.auto_export_status() {
                let error = self.watch.error.is_some();
                let label = if error {
                    egui::RichText::new(status).color(ui.visuals().error_fg_color)
                } else {
                    egui::RichText::new(status)
                };
                ui.label(label);
            }
        }
        if self.active == DocumentFamily::Material {
            ui.checkbox(&mut self.watch.watch_source, text("watch-source"))
                .on_hover_text(text("watch-source-tip"));
            self.watched_source_banner(ui);
        }
    }
}
