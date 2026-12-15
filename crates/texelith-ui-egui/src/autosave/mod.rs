//! Autosave and crash recovery for the Material and Mix documents.
//!
//! Every few minutes, and when the person switches document, a dirty
//! document is written as a recovery copy into `<app data>/Texelith/recovery`
//! through the same project IO as Save As. The person's own file is never
//! written. Each document keeps its last three copies beside a small JSON
//! sidecar naming the original file and title. On the next start, copies
//! newer than their saved project are offered in a "Recover unsaved work?"
//! dialog; copies of documents that ended clean are removed.
mod labels;
#[cfg(test)]
mod tests;

use crate::controls::{Controls, DocumentFamily};
use crossbeam_channel::{Receiver, Sender, unbounded};
use fluent_bundle::FluentValue;
use labels::{text, with};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Copies kept per document.
pub(crate) const KEEP: usize = 3;
/// Interval choices in minutes; zero switches autosave off.
pub(crate) const MINUTES: [u32; 5] = [0, 1, 3, 5, 10];
const DEFAULT_MINUTES: u32 = 3;
/// Recovery copies are never `.texelith` projects: they may hold absolute
/// paths of this machine and only open through the recovery dialog.
pub(crate) const COPY_EXTENSION: &str = ".texelith-recovery";
const META_EXTENSION: &str = ".recovery.json";
const PREFS_FILE: &str = "autosave-v1.json";

/// Whether `path` is a recovery copy (by its extension).
pub(crate) fn is_recovery_file(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name.to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(COPY_EXTENSION)
    })
}

/// `<app data>/Texelith/recovery`, or `TEXELITH_RECOVERY_DIR` when set.
pub(crate) fn recovery_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TEXELITH_RECOVERY_DIR") {
        return Some(PathBuf::from(dir));
    }
    crate::library::settings_file().and_then(|file| file.parent().map(|dir| dir.join("recovery")))
}

/// The sidecar of one document's copies.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Meta {
    /// The person's saved file, or None for a document never saved.
    pub original: Option<PathBuf>,
    pub title: String,
    pub family: DocumentFamily,
}

/// A document offered for recovery: its newest copy.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub key: String,
    pub meta: Meta,
    pub copy: PathBuf,
    pub written: SystemTime,
}

/// What a recovered document becomes once its copy is open.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Claim {
    pub key: String,
    pub original: Option<PathBuf>,
    pub title: String,
}

#[derive(Clone, Debug, Default)]
struct Track {
    /// The key whose copies this session wrote or adopted.
    key: Option<String>,
    /// (document id, document revision) of the last copy written.
    revision: Option<(u64, u64)>,
    inflight: bool,
    /// A recovered document keeps the key of the copy it came from.
    adopted: Option<(u64, String)>,
}

struct Job {
    family: usize,
    key: String,
    revision: (u64, u64),
    dir: PathBuf,
    meta: Meta,
    job: crate::project_batch::RecoveryJob,
}

struct Done {
    family: usize,
    key: String,
    revision: (u64, u64),
    result: Result<PathBuf, String>,
}

/// Rectangles of the recovery dialog, for tests and snapshots.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecoveryLayout {
    pub window: Option<egui::Rect>,
    pub recover: Vec<egui::Rect>,
    pub discard: Vec<egui::Rect>,
    pub later: Option<egui::Rect>,
}

pub(crate) struct State {
    /// None switches autosave and recovery off (tests, scripted runs).
    pub(crate) dir: Option<PathBuf>,
    pub(crate) minutes: u32,
    /// Copies found on start, waiting for the person's answer.
    pub(crate) offers: Vec<Entry>,
    pub(crate) dialog: bool,
    pub(crate) layout: RecoveryLayout,
    pub(crate) error: Option<String>,
    tracks: [Track; 2],
    last: Option<Instant>,
    /// Tells untitled documents of this run apart from earlier runs.
    nonce: u128,
    worker: Option<(Sender<Job>, Receiver<Done>)>,
    queue: VecDeque<Entry>,
    claims: Vec<(PathBuf, Claim)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            dir: None,
            minutes: DEFAULT_MINUTES,
            offers: Vec::new(),
            dialog: false,
            layout: RecoveryLayout::default(),
            error: None,
            tracks: Default::default(),
            last: None,
            nonce: now_millis(),
            worker: None,
            queue: VecDeque::new(),
            claims: Vec::new(),
        }
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// 64-bit FNV-1a: a stable, short name for a project path.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn meta_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}{META_EXTENSION}"))
}

/// Copies of `key`, newest first, with the millisecond stamp in their name.
fn copies(dir: &Path, key: &str) -> Vec<(u128, PathBuf)> {
    let prefix = format!("{key}-");
    let mut found: Vec<(u128, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stamp = name
                .strip_prefix(&prefix)?
                .strip_suffix(COPY_EXTENSION)?
                .parse()
                .ok()?;
            Some((stamp, entry.path()))
        })
        .collect();
    found.sort_by_key(|(stamp, _)| std::cmp::Reverse(*stamp));
    found
}

/// Remove every copy and the sidecar of `key`.
pub(crate) fn remove_key(dir: &Path, key: &str) {
    for (_, path) in copies(dir, key) {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_file(meta_path(dir, key));
}

/// Keep the newest [`KEEP`] copies of `key`.
pub(crate) fn rotate(dir: &Path, key: &str) {
    for (_, path) in copies(dir, key).into_iter().skip(KEEP) {
        let _ = std::fs::remove_file(path);
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Documents in `dir` with a copy newer than their saved project. Copies
/// that are older than the project (it was saved afterwards) are removed.
pub(crate) fn scan(dir: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let metas: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(META_EXTENSION))
        .collect();
    for path in metas {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let key = name.trim_end_matches(META_EXTENSION).to_owned();
        let meta: Option<Meta> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let newest = copies(dir, &key).into_iter().next();
        let (Some(meta), Some((_, copy))) = (meta, newest) else {
            remove_key(dir, &key);
            continue;
        };
        let written = modified(&copy).unwrap_or(UNIX_EPOCH);
        let saved_after = meta
            .original
            .as_deref()
            .and_then(modified)
            .is_some_and(|saved| saved >= written);
        if saved_after {
            remove_key(dir, &key);
            continue;
        }
        entries.push(Entry {
            key,
            meta,
            copy,
            written,
        });
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.written));
    entries
}

fn load_minutes(dir: &Path) -> u32 {
    #[derive(serde::Deserialize)]
    struct Prefs {
        minutes: u32,
    }
    let path = dir.parent().unwrap_or(dir).join(PREFS_FILE);
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Prefs>(&bytes).ok())
        .map_or(DEFAULT_MINUTES, |prefs| prefs.minutes.min(60))
}

fn save_minutes(dir: &Path, minutes: u32) -> std::io::Result<()> {
    let parent = dir.parent().unwrap_or(dir);
    std::fs::create_dir_all(parent)?;
    std::fs::write(
        parent.join(PREFS_FILE),
        format!("{{\n  \"minutes\": {minutes}\n}}\n"),
    )
}

fn spawn() -> Option<(Sender<Job>, Receiver<Done>)> {
    let (send, jobs) = unbounded::<Job>();
    let (reply, done) = unbounded();
    std::thread::Builder::new()
        .name("texelith-autosave".into())
        .spawn(move || {
            for job in jobs {
                let result = write_copy(job.dir.as_path(), &job.key, &job.meta, job.job);
                let sent = reply.send(Done {
                    family: job.family,
                    key: job.key,
                    revision: job.revision,
                    result,
                });
                if sent.is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some((send, done))
}

/// Write one copy, then its sidecar, then drop copies past [`KEEP`].
fn write_copy(
    dir: &Path,
    key: &str,
    meta: &Meta,
    job: crate::project_batch::RecoveryJob,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = job.run()?;
    let json = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(meta_path(dir, key), json).map_err(|e| e.to_string())?;
    rotate(dir, key);
    Ok(path)
}

impl State {
    /// Take the recovery identity of `copy` when it is opened.
    pub(crate) fn claim(&mut self, copy: &Path) -> Option<Claim> {
        // The open worker resolves paths; compare them the way the library does.
        let key = crate::library::path_key(copy);
        let index = self
            .claims
            .iter()
            .position(|(path, _)| crate::library::path_key(path) == key)?;
        Some(self.claims.remove(index).1)
    }

    /// Whether a write is still running.
    pub(crate) fn busy(&self) -> bool {
        self.tracks.iter().any(|track| track.inflight)
    }
}

/// Status shown after a recovered document opens.
pub(crate) fn recovered_text() -> String {
    text("recovery-opened")
}

impl Controls {
    /// Switch autosave on with recovery copies in `dir`, and look for copies
    /// a previous run left behind.
    pub(crate) fn enable_autosave(&mut self, dir: Option<PathBuf>) {
        let Some(dir) = dir else {
            return;
        };
        self.autosave.minutes = load_minutes(&dir);
        self.autosave.offers = scan(&dir);
        self.autosave.dialog = !self.autosave.offers.is_empty();
        self.autosave.dir = Some(dir);
    }

    pub(crate) fn set_autosave_minutes(&mut self, minutes: u32) {
        self.autosave.minutes = minutes;
        self.autosave.last = None;
        if let Some(dir) = &self.autosave.dir
            && let Err(error) = save_minutes(dir, minutes)
        {
            self.autosave.error = Some(error.to_string());
        }
    }

    /// The key naming `family`'s copies: its saved path, else this run and
    /// document, or the key of the copy it was recovered from.
    fn autosave_key(&self, family: DocumentFamily) -> String {
        let doc = &self.docs[family as usize];
        let track = &self.autosave.tracks[family as usize];
        if let Some((id, key)) = &track.adopted
            && *id == doc.projects.document_id
        {
            return key.clone();
        }
        match &doc.projects.path {
            // The path as stored, case-folded: this runs every frame, so no
            // file system lookup. Two spellings of one file only split its
            // copies; the sidecar still names the original.
            Some(path) => format!("p{:016x}", fnv(&path.to_string_lossy().to_lowercase())),
            None => format!(
                "u{}-{}-{}",
                self.autosave.nonce, family as usize, doc.projects.document_id
            ),
        }
    }

    /// Write a recovery copy of the active document when it is dirty and
    /// changed since its last copy. Returns whether a write started.
    pub(crate) fn autosave_document(&mut self) -> bool {
        let Some(dir) = self.autosave.dir.clone() else {
            return false;
        };
        let family = self.active;
        let index = family as usize;
        if !self.family_dirty(family) || self.autosave.tracks[index].inflight {
            return false;
        }
        let revision = (self.projects.document_id, self.session.document_revision());
        if self.autosave.tracks[index].revision == Some(revision) {
            return false;
        }
        let key = self.autosave_key(family);
        let copy = dir.join(format!("{key}-{:013}{COPY_EXTENSION}", now_millis()));
        // Never the person's own file, whatever the paths look like.
        if self.projects.path.as_deref() == Some(copy.as_path()) {
            return false;
        }
        let job = match self.recovery_job(copy) {
            Ok(job) => job,
            Err(error) => {
                self.autosave.error = Some(error);
                return false;
            }
        };
        let title = self
            .projects
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| {
                let name = name.to_string_lossy();
                name.strip_suffix(crate::library::PROJECT_SUFFIX)
                    .unwrap_or(&name)
                    .to_owned()
            })
            .or_else(|| self.projects.name.clone())
            .unwrap_or_else(|| Self::document_label(family));
        let meta = Meta {
            original: self.projects.path.clone(),
            title,
            family,
        };
        if self.autosave.worker.is_none() {
            self.autosave.worker = spawn();
        }
        let Some((send, _)) = &self.autosave.worker else {
            return false;
        };
        let sent = send
            .send(Job {
                family: index,
                key,
                revision,
                dir,
                meta,
                job,
            })
            .is_ok();
        if sent {
            self.autosave.tracks[index].inflight = true;
        } else {
            self.autosave.worker = None;
        }
        sent
    }

    /// Before the active document is parked: copy it if it changed.
    pub(crate) fn autosave_before_switch(&mut self) {
        self.autosave_document();
    }

    /// Per frame: finished writes, the timer, removal of copies whose
    /// document is clean or replaced, and queued recoveries.
    pub(crate) fn autosave_tick(&mut self) {
        let Some(dir) = self.autosave.dir.clone() else {
            return;
        };
        self.autosave_poll();
        if self.autosave.minutes > 0 {
            let now = Instant::now();
            let last = *self.autosave.last.get_or_insert(now);
            if now.duration_since(last)
                >= Duration::from_secs(u64::from(self.autosave.minutes) * 60)
            {
                self.autosave.last = Some(now);
                self.autosave_document();
            }
        }
        for family in [DocumentFamily::Material, DocumentFamily::Mix] {
            let index = family as usize;
            if self.autosave.tracks[index].inflight {
                continue;
            }
            let Some(key) = self.autosave.tracks[index].key.clone() else {
                continue;
            };
            if !self.family_dirty(family) || key != self.autosave_key(family) {
                remove_key(&dir, &key);
                let track = &mut self.autosave.tracks[index];
                track.key = None;
                track.revision = None;
            }
        }
        if !self.autosave.queue.is_empty() && !self.document_busy() && self.input.pending.is_none()
        {
            let entry = self.autosave.queue.pop_front().unwrap();
            self.autosave.claims.push((
                entry.copy.clone(),
                Claim {
                    key: entry.key,
                    original: entry.meta.original,
                    title: entry.meta.title,
                },
            ));
            self.open_project_path(entry.copy);
        }
    }

    fn autosave_poll(&mut self) {
        let Some((_, done)) = &self.autosave.worker else {
            return;
        };
        let finished: Vec<Done> = done.try_iter().collect();
        for done in finished {
            let track = &mut self.autosave.tracks[done.family];
            track.inflight = false;
            match done.result {
                Ok(_) => {
                    track.key = Some(done.key);
                    track.revision = Some(done.revision);
                    self.autosave.error = None;
                }
                Err(error) => self.autosave.error = Some(error),
            }
        }
    }

    /// A recovered document keeps its copy's key, so its next copies rotate
    /// with the old ones and saving removes them all.
    pub(crate) fn autosave_adopt(&mut self, claim: &Claim) {
        let index = self.active as usize;
        let document = self.projects.document_id;
        let track = &mut self.autosave.tracks[index];
        track.adopted = Some((document, claim.key.clone()));
        track.key = Some(claim.key.clone());
        track.revision = None;
    }

    /// On exit: copies of clean documents go; after the close review (saved
    /// or discarded) every copy of this run goes. A crash keeps them.
    pub(crate) fn autosave_exit(&mut self) {
        let Some(dir) = self.autosave.dir.clone() else {
            return;
        };
        // Let a write in progress land first, so its copy is not left behind.
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.autosave.busy() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            self.autosave_poll();
        }
        for family in [DocumentFamily::Material, DocumentFamily::Mix] {
            if !self.close_approved && self.family_dirty(family) {
                continue;
            }
            let current = self.autosave_key(family);
            let track = &mut self.autosave.tracks[family as usize];
            if let Some(old) = track.key.take() {
                remove_key(&dir, &old);
            }
            if track.revision.take().is_some() || track.adopted.is_some() {
                remove_key(&dir, &current);
            }
        }
    }

    /// Recover one offered document: it opens as soon as nothing else runs.
    pub(crate) fn recover_entry(&mut self, index: usize) {
        if index < self.autosave.offers.len() {
            let entry = self.autosave.offers.remove(index);
            self.autosave.queue.push_back(entry);
        }
        self.autosave.dialog = !self.autosave.offers.is_empty();
    }

    /// Discard one offered document: its copies are deleted.
    pub(crate) fn discard_entry(&mut self, index: usize) {
        if index < self.autosave.offers.len() {
            let entry = self.autosave.offers.remove(index);
            if let Some(dir) = &self.autosave.dir {
                remove_key(dir, &entry.key);
            }
        }
        self.autosave.dialog = !self.autosave.offers.is_empty();
    }

    /// The "Recover unsaved work?" dialog.
    pub(crate) fn recovery_dialog(&mut self, ctx: &egui::Context) {
        self.autosave.layout = RecoveryLayout::default();
        if !self.autosave.dialog || self.autosave.offers.is_empty() {
            return;
        }
        let mut recover = None;
        let mut discard = None;
        let mut later = false;
        let now = SystemTime::now();
        let modal = egui::Modal::new(egui::Id::unique("recovery-dialog")).show(ctx, |ui| {
            ui.set_max_width(520.);
            ui.heading(text("recovery-title"));
            ui.label(text("recovery-body"));
            ui.add_space(6.);
            for (index, entry) in self.autosave.offers.iter().enumerate() {
                let minutes = now
                    .duration_since(entry.written)
                    .map_or(0, |age| age.as_secs() / 60);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&entry.meta.title).strong());
                        let kind = Self::document_label(entry.meta.family);
                        let original = entry.meta.original.as_ref().map_or_else(
                            || text("recovery-never-saved"),
                            |path| path.display().to_string(),
                        );
                        ui.weak(with(
                            "recovery-entry",
                            &[
                                ("kind", FluentValue::from(kind)),
                                ("minutes", FluentValue::from(minutes)),
                            ],
                        ));
                        ui.add(
                            egui::Label::new(egui::RichText::new(original).small().weak())
                                .truncate(),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let discard_button = ui.button(text("recovery-discard"));
                        let recover_button = ui.button(text("recovery-recover"));
                        self.autosave.layout.discard.push(discard_button.rect);
                        self.autosave.layout.recover.push(recover_button.rect);
                        if recover_button.clicked() {
                            recover = Some(index);
                        }
                        if discard_button.clicked() {
                            discard = Some(index);
                        }
                    });
                });
                ui.separator();
            }
            ui.horizontal(|ui| {
                let button = ui.button(text("recovery-later"));
                self.autosave.layout.later = Some(button.rect);
                later = button.clicked();
                ui.weak(text("recovery-later-hint"));
            });
        });
        self.autosave.layout.window = Some(modal.response.rect);
        if let Some(index) = recover {
            self.recover_entry(index);
        } else if let Some(index) = discard {
            self.discard_entry(index);
        } else if later {
            self.autosave.dialog = false;
        }
    }

    /// File menu entries: the interval and reopening the dialog.
    pub(crate) fn autosave_menu(&mut self, ui: &mut egui::Ui) {
        if self.autosave.dir.is_none() {
            return;
        }
        ui.menu_button(text("autosave-menu"), |ui| {
            let current = self.autosave.minutes;
            for minutes in MINUTES {
                let label = if minutes == 0 {
                    text("autosave-off")
                } else {
                    with("autosave-every", &[("minutes", FluentValue::from(minutes))])
                };
                if ui.selectable_label(current == minutes, label).clicked() {
                    self.set_autosave_minutes(minutes);
                    ui.close();
                }
            }
            if let Some(error) = &self.autosave.error {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
        });
        if !self.autosave.offers.is_empty() && ui.button(text("recovery-reopen")).clicked() {
            self.autosave.dialog = true;
            ui.close();
        }
    }
}
