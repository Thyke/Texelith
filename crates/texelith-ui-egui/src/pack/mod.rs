//! Pack & optimize: the third module. It takes texture sets that already exist
//! on disk, standardises and packs them for an engine, and shows their GPU
//! memory. Its state is its own; it never touches the Material or Mix documents.
mod center;
mod encode;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod evidence;
pub(crate) mod labels;
mod panels;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod snapshots;
#[cfg(test)]
mod tests;
mod worker;

use crate::controls::Controls;
use fluent_bundle::FluentValue;
use labels::{text, with};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use texelith_core::{
    NormalConvention,
    pack::{
        ColorSpaceIssue, EnginePreset, FileRole, ImportStep, PackFormat, PackMap, PackProfile,
        PackSet, PackedLayout, ProfileError, SetWarning, import_checklist, output_vram,
    },
};
pub(crate) use worker::{PreviewImages, SetOutcome};
use worker::{Reply, Task, Worker};

/// What the centre preview shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct View {
    /// One channel as grey, or None for RGB.
    pub channel: Option<usize>,
    /// Decoded block-compressed result instead of the packed original.
    pub compressed: bool,
    /// Amplified difference between original and compressed.
    pub difference: bool,
}

/// An export in progress.
pub(crate) struct Run {
    pub names: Vec<String>,
    pub cancel: Arc<AtomicBool>,
    pub current: usize,
    pub done: usize,
    pub total: usize,
    pub outcomes: Vec<Option<SetOutcome>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Summary {
    pub written: usize,
    pub files: usize,
    pub skipped: usize,
    pub warnings: usize,
    pub cancelled: bool,
    pub lines: Vec<String>,
}

/// Stable rectangles for tests and snapshot scripts.
#[derive(Clone, Debug, Default)]
pub struct PackLayout {
    pub set_rows: Vec<egui::Rect>,
    /// (set, file, chip) for every file chip.
    pub chips: Vec<(usize, usize, egui::Rect)>,
    pub output_tabs: Vec<egui::Rect>,
    /// Output name buttons in the profile table, and whether each truncates.
    pub output_labels: Vec<(egui::Rect, bool)>,
    pub suffix_fields: Vec<egui::Rect>,
    /// RGB, R, G, B, A.
    pub channel_buttons: [Option<egui::Rect>; 5],
    /// Original, compressed.
    pub compare: [Option<egui::Rect>; 2],
    pub difference: Option<egui::Rect>,
    pub preview: Option<egui::Rect>,
    /// Visible area of the memory panel.
    pub vram: Option<egui::Rect>,
    /// All memory rows, and the overall total row inside them.
    pub vram_rows: Option<egui::Rect>,
    pub vram_total: Option<egui::Rect>,
    pub engine: Option<egui::Rect>,
    pub export: Option<egui::Rect>,
    pub add_folder: Option<egui::Rect>,
    pub left: Option<egui::Rect>,
    pub right: Option<egui::Rect>,
    /// (output, channel slot, chip) for every invert toggle in the table.
    pub invert_chips: Vec<(usize, usize, egui::Rect)>,
    /// Padding choices, in `Padding::ALL` order.
    pub padding: Vec<egui::Rect>,
    /// The colour-space warnings and the import checklist blocks.
    pub color_space: Option<egui::Rect>,
    pub checklist: Option<egui::Rect>,
}

#[derive(Default)]
pub(crate) struct PackState {
    pub(crate) active: bool,
    pub(crate) inputs: Vec<PathBuf>,
    pub(crate) recursive: bool,
    pub(crate) sets: Vec<PackSet>,
    pub(crate) unrecognized: usize,
    pub(crate) selected_set: usize,
    pub(crate) selected_output: usize,
    pub(crate) profile: PackProfile,
    pub(crate) output_folder: Option<PathBuf>,
    pub(crate) view: View,
    worker: Option<Worker>,
    pub(crate) scanning: bool,
    preview_requested: Option<u64>,
    /// The key of the last preview that came back, successful or not.
    preview_done: Option<u64>,
    pub(crate) preview: Option<(u64, PreviewImages)>,
    pub(crate) preview_error: Option<String>,
    texture: Option<((u64, View), egui::TextureHandle)>,
    /// Height of the memory panel's rows last frame, to size it to content.
    vram_content_height: f32,
    pub(crate) run: Option<Run>,
    pub(crate) summary: Option<Summary>,
    pub(crate) feedback: String,
    role_overrides: HashMap<PathBuf, FileRole>,
    normal_overrides: HashMap<String, NormalConvention>,
    /// 8-bit PNG sources tagged as sRGB colour, found while scanning.
    pub(crate) srgb_tagged: std::collections::HashSet<PathBuf>,
    /// Scroll the profile panel to the import checklist on the next frame.
    pub(crate) scroll_to_checklist: bool,
    pub(crate) layout: PackLayout,
}

pub(crate) fn role_label(role: FileRole) -> String {
    text(match role {
        FileRole::Map(map) => return map_label(map),
        FileRole::Gloss => "pack-role-gloss",
        FileRole::Orm => "pack-role-orm",
        FileRole::Packed(PackedLayout::MASK_MAP) => "pack-role-mask-map",
        FileRole::Packed(PackedLayout::METALLIC_SMOOTHNESS) => "pack-role-metallic-smoothness",
        FileRole::Packed(PackedLayout::ALBEDO_HEIGHT) => "pack-role-albedo-height",
        FileRole::Packed(PackedLayout::NORMAL_ROUGHNESS) => "pack-role-normal-roughness",
        FileRole::Packed(_) => "pack-role-packed",
        FileRole::Coverage => "pack-role-coverage",
        FileRole::Ignored => "pack-role-ignored",
    })
}

/// Short map names for channel chips ("Rough", "AO").
pub(crate) fn map_short(map: PackMap) -> String {
    text(match map {
        PackMap::BaseColor => "pack-short-basecolor",
        PackMap::Normal => "pack-short-normal",
        PackMap::Roughness => "pack-short-roughness",
        PackMap::Metallic => "pack-short-metallic",
        PackMap::Ao => "pack-short-ao",
        PackMap::Height => "pack-short-height",
        PackMap::Opacity => "pack-short-opacity",
        PackMap::Emissive => "pack-short-emissive",
    })
}

/// An output's name in messages: its data map, else its own label.
pub(crate) fn output_subject(output: &texelith_core::pack::PackOutput) -> String {
    output
        .data_map()
        .map_or_else(|| output_label(&output.label), map_label)
}

/// One line per colour-space issue: what, and why it matters.
pub(crate) fn color_space_text(
    output: &texelith_core::pack::PackOutput,
    issue: ColorSpaceIssue,
) -> String {
    // Argument names follow the shared catalog check: map, file, set.
    let args = [("map", FluentValue::from(output_subject(output)))];
    match issue {
        ColorSpaceIssue::DataTaggedSrgb => with("pack-cs-data-srgb", &args),
    }
}

/// The import checklist of the profile as lines, with the file names of
/// `set` at `extent` when given.
pub(crate) fn checklist_lines(
    profile: &PackProfile,
    set: Option<(&PackSet, [u32; 2])>,
) -> Vec<String> {
    let engine = match profile.preset {
        EnginePreset::Unreal => "unreal",
        EnginePreset::UnityUrpHdrp | EnginePreset::UnityBuiltIn => "unity",
        EnginePreset::Godot | EnginePreset::GodotTerrain3D => "godot",
        EnginePreset::Separate | EnginePreset::Custom => "generic",
    };
    import_checklist(profile)
        .into_iter()
        .filter_map(|(index, step)| {
            let file = index.and_then(|index| {
                let output = &profile.outputs[index];
                match set {
                    Some((set, _)) if set.skips(output) => None,
                    Some((set, extent)) => Some(
                        texelith_io::pack::pack_file_name(profile, set, output, extent)
                            .unwrap_or_else(|_| output_label(&output.label)),
                    ),
                    None => Some(output_label(&output.label)),
                }
            });
            if index.is_some() && file.is_none() {
                return None;
            }
            let key = match step {
                ImportStep::SrgbOn => "srgb-on",
                ImportStep::SrgbOff => "srgb-off",
                ImportStep::NormalMap => "normal-map",
                ImportStep::NormalMapOff => "normal-map-off",
                ImportStep::AlphaIsData => "alpha-data",
                ImportStep::NormalGreen(NormalConvention::DirectX) => "green-dx",
                ImportStep::NormalGreen(NormalConvention::OpenGl) => "green-gl",
            };
            Some(with(
                &format!("pack-check-{engine}-{key}"),
                &[("file", FluentValue::from(file.unwrap_or_default()))],
            ))
        })
        .collect()
}

/// `IMPORT.txt` for one set: the engine, then one checklist line each.
pub(crate) fn import_note(profile: &PackProfile, set: &PackSet, extent: [u32; 2]) -> String {
    let mut note = with(
        "pack-check-title",
        &[("set", FluentValue::from(engine_label(profile.preset)))],
    );
    note.push('\n');
    for line in checklist_lines(profile, Some((set, extent))) {
        note.push_str("- ");
        note.push_str(&line);
        note.push('\n');
    }
    note
}

/// Export sets without the panel, for the command line. It uses the panel's
/// worker, `IMPORT.txt` notes and one publication transaction per set; each
/// set carries its own replace decision. `progress` hears (set, done, total).
pub(crate) fn export_sets_blocking(
    profile: &PackProfile,
    folder: &std::path::Path,
    sets: Vec<(PackSet, bool)>,
    mut progress: impl FnMut(usize, usize, usize),
) -> Result<Vec<SetOutcome>, String> {
    profile.validate().map_err(profile_error_text)?;
    let worker = Worker::spawn()?;
    let mut outcomes = Vec::with_capacity(sets.len());
    for (index, (set, replace)) in sets.into_iter().enumerate() {
        let note = worker::output_extent(&set, profile)
            .filter(|_| profile.import_notes)
            .map(|extent| import_note(profile, &set, extent));
        let task = Task::Export {
            notes: vec![note],
            sets: vec![set],
            profile: Box::new(profile.clone()),
            folder: folder.to_owned(),
            replace,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        if !worker.send(task) {
            return Err("Pack worker stopped".into());
        }
        let mut outcome = SetOutcome::Cancelled;
        loop {
            match worker.receive.recv().map_err(|_| "Pack worker stopped")? {
                Reply::Progress { done, total, .. } => progress(index, done, total),
                Reply::SetDone { outcome: done, .. } => outcome = done,
                Reply::Finished => break,
                Reply::Scanned { .. } | Reply::Preview { .. } => {}
            }
        }
        outcomes.push(outcome);
    }
    Ok(outcomes)
}

pub(crate) fn map_label(map: PackMap) -> String {
    text(match map {
        PackMap::BaseColor => "pack-role-basecolor",
        PackMap::Normal => "pack-role-normal",
        PackMap::Roughness => "pack-role-roughness",
        PackMap::Metallic => "pack-role-metallic",
        PackMap::Ao => "pack-role-ao",
        PackMap::Height => "pack-role-height",
        PackMap::Opacity => "pack-role-opacity",
        PackMap::Emissive => "pack-role-emissive",
    })
}

/// An output's name as shown: the engine presets' own names are translated,
/// names the person typed are shown as they are.
pub(crate) fn output_label(label: &str) -> String {
    let key = match label {
        "Base color" => "pack-role-basecolor",
        "Normal" => "pack-role-normal",
        "Height" => "pack-role-height",
        "Opacity" => "pack-role-opacity",
        "Emissive" | "Emission" => "pack-role-emissive",
        "Occlusion" => "pack-role-ao",
        "Occlusion/Roughness/Metallic" => "pack-output-orm",
        "Base map" => "pack-output-base-map",
        "Mask map" => "pack-output-mask-map",
        "Albedo" => "pack-output-albedo",
        "Metallic/Smoothness" => "pack-output-metallic-smoothness",
        "Roughness" => "pack-role-roughness",
        "Metallic" => "pack-role-metallic",
        "ORM" => "pack-output-orm-short",
        "Albedo + height" => "pack-output-albedo-height",
        "Normal + roughness" => "pack-output-normal-roughness",
        _ => return label.to_owned(),
    };
    text(key)
}

pub(crate) fn engine_label(preset: EnginePreset) -> String {
    text(match preset {
        EnginePreset::Unreal => "pack-engine-unreal",
        EnginePreset::UnityUrpHdrp => "pack-engine-unity-srp",
        EnginePreset::UnityBuiltIn => "pack-engine-unity-builtin",
        EnginePreset::Godot => "pack-engine-godot",
        EnginePreset::GodotTerrain3D => "pack-engine-terrain3d",
        EnginePreset::Separate => "pack-engine-separate",
        EnginePreset::Custom => "pack-engine-custom",
    })
}

pub(crate) fn warning_text(warning: &SetWarning) -> String {
    match warning {
        SetWarning::MissingMap(map) => with(
            "pack-warning-missing",
            &[("map", FluentValue::from(map_label(*map)))],
        ),
        SetWarning::MixedResolutions => text("pack-warning-mixed"),
        SetWarning::Gloss { converted: true } => text("pack-warning-gloss"),
        SetWarning::Gloss { converted: false } => text("pack-warning-gloss-raw"),
        SetWarning::UnknownNormalConvention => text("pack-warning-normal"),
        SetWarning::Duplicate(file) => with(
            "pack-warning-duplicate",
            &[("file", FluentValue::from(file.as_str()))],
        ),
        SetWarning::Unreadable(file) => with(
            "pack-warning-unreadable",
            &[("file", FluentValue::from(file.as_str()))],
        ),
        SetWarning::GammaEncoded { file, map } => with(
            "pack-warning-gamma",
            &[
                ("file", FluentValue::from(file.as_str())),
                ("map", FluentValue::from(map_label(*map))),
            ],
        ),
    }
}

pub(crate) fn profile_error_text(error: ProfileError) -> String {
    with(
        "pack-invalid-profile",
        &[("error", FluentValue::from(error.to_string()))],
    )
}

/// Bytes as MiB with one decimal.
pub(crate) fn mebibytes(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / 1_048_576.)
}

impl PackState {
    /// GPU memory of every output `set` writes, in profile order.
    pub(crate) fn set_vram(&self, set: &PackSet) -> Vec<(usize, u64)> {
        let Some(extent) = worker::output_extent(set, &self.profile) else {
            return vec![];
        };
        self.profile
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| !set.skips(output))
            .map(|(index, output)| (index, output_vram(output, extent)))
            .collect()
    }

    pub(crate) fn total_vram(&self) -> u64 {
        self.sets
            .iter()
            .flat_map(|set| self.set_vram(set))
            .map(|(_, bytes)| bytes)
            .sum()
    }

    pub(crate) fn selected(&self) -> Option<&PackSet> {
        self.sets.get(self.selected_set)
    }

    /// Everything shown under a set: the core warnings plus sources whose
    /// tags say they were saved as sRGB colour.
    pub(crate) fn set_warnings(&self, set: &PackSet) -> Vec<SetWarning> {
        let mut warnings = set.warnings(&self.profile);
        warnings.extend(texelith_io::pack::gamma_warnings(set, |path| {
            self.srgb_tagged.contains(path)
        }));
        warnings
    }

    /// Flip `1 - x` on one channel slot of an output. Presets keep their
    /// name: inversion is part of every layout, not a Custom-only edit.
    pub(crate) fn toggle_invert(&mut self, output: usize, slot: usize) {
        if let Some(channel) = self
            .profile
            .outputs
            .get_mut(output)
            .and_then(|output| output.channels.get_mut(slot))
        {
            channel.invert = !channel.invert;
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.scanning || self.run.is_some() || self.preview_requested.is_some()
    }

    fn preview_key(&self) -> Option<u64> {
        let set = self.selected()?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(set).ok()?.hash(&mut hasher);
        serde_json::to_string(&self.profile).ok()?.hash(&mut hasher);
        self.selected_output.hash(&mut hasher);
        Some(hasher.finish())
    }

    fn worker(&mut self) -> Option<&Worker> {
        if self.worker.is_none() {
            match Worker::spawn() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => self.feedback = error,
            }
        }
        self.worker.as_ref()
    }

    fn send(&mut self, task: Task) -> bool {
        let sent = self.worker().is_some_and(|worker| worker.send(task));
        if !sent {
            self.worker = None;
        }
        sent
    }

    pub(crate) fn rescan(&mut self) {
        if self.inputs.is_empty() {
            self.sets.clear();
            self.unrecognized = 0;
            self.preview = None;
            return;
        }
        let task = Task::Scan {
            paths: self.inputs.clone(),
            recursive: self.recursive,
        };
        self.scanning = self.send(task);
    }

    pub(crate) fn add_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut changed = false;
        for path in paths {
            if !self.inputs.contains(&path) {
                self.inputs.push(path);
                changed = true;
            }
        }
        if changed {
            self.summary = None;
            self.rescan();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.inputs.clear();
        self.role_overrides.clear();
        self.normal_overrides.clear();
        self.selected_set = 0;
        self.summary = None;
        self.rescan();
    }

    pub(crate) fn set_role(&mut self, set: usize, file: usize, role: FileRole) {
        if let Some(entry) = self
            .sets
            .get_mut(set)
            .and_then(|set| set.files.get_mut(file))
        {
            entry.role = role;
            self.role_overrides.insert(entry.path.clone(), role);
        }
    }

    pub(crate) fn set_normal_source(&mut self, set: usize, source: Option<NormalConvention>) {
        if let Some(entry) = self.sets.get_mut(set) {
            entry.normal_source = source;
            match source {
                Some(source) => self.normal_overrides.insert(entry.name.clone(), source),
                None => self.normal_overrides.remove(&entry.name),
            };
        }
    }

    /// Switch engine target. Custom keeps the current layouts to edit them;
    /// any other target replaces outputs and naming with its own.
    pub(crate) fn select_preset(&mut self, preset: EnginePreset) {
        if preset == EnginePreset::Custom {
            self.profile.preset = preset;
            return;
        }
        let fresh = PackProfile::preset(preset);
        self.profile.preset = preset;
        self.profile.outputs = fresh.outputs;
        self.profile.naming = fresh.naming;
        self.selected_output = self.selected_output.min(self.profile.outputs.len() - 1);
    }

    /// Change an output's format, adapting a normal map between RG (BC5)
    /// and RGB. Formats that do not fit the channel count are refused.
    pub(crate) fn set_format(&mut self, index: usize, format: PackFormat) -> bool {
        let Some(output) = self.profile.outputs.get_mut(index) else {
            return false;
        };
        let count = output.channels.len();
        if !format.allows_channels(count) {
            if output.normal && format.allows_channels(2) && count == 3 {
                output.channels.truncate(2);
            } else if output.normal && count == 2 && format.allows_channels(3) {
                output.channels.push(texelith_core::pack::PackChannel::map(
                    PackMap::Normal,
                    texelith_core::Component::B,
                ));
            } else {
                return false;
            }
        }
        let color = output.channels.first().is_some_and(
            |c| matches!(c.source, texelith_core::pack::PackSource::Map(map, _) if map.is_color()),
        );
        output.format = format;
        output.srgb = color && format.allows_srgb(output.channels.len());
        true
    }

    /// Whether `format` can be chosen for output `index`.
    pub(crate) fn format_fits(&self, index: usize, format: PackFormat) -> bool {
        self.profile.outputs.get(index).is_some_and(|output| {
            let count = output.channels.len();
            format.allows_channels(count)
                || (output.normal
                    && ((count == 3 && format.allows_channels(2))
                        || (count == 2 && format.allows_channels(3))))
        })
    }

    fn apply_overrides(&self, sets: &mut [PackSet]) {
        for set in sets {
            for file in &mut set.files {
                if let Some(role) = self.role_overrides.get(&file.path) {
                    file.role = *role;
                }
            }
            set.normal_source = self.normal_overrides.get(&set.name).copied();
        }
    }

    /// Drain worker replies. Returns true when something changed.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        let replies: Vec<Reply> = worker.receive.try_iter().collect();
        let changed = !replies.is_empty();
        for reply in replies {
            match reply {
                Reply::Scanned {
                    mut sets,
                    unrecognized,
                    srgb_tagged,
                } => {
                    self.apply_overrides(&mut sets);
                    self.srgb_tagged = srgb_tagged.into_iter().collect();
                    self.sets = sets;
                    self.unrecognized = unrecognized;
                    self.selected_set = self.selected_set.min(self.sets.len().saturating_sub(1));
                    self.scanning = false;
                }
                Reply::Preview { key, result } => {
                    self.preview_requested = None;
                    self.preview_done = Some(key);
                    match result {
                        Ok(images) => {
                            self.preview = Some((key, images));
                            self.preview_error = None;
                        }
                        Err(error) => {
                            self.preview = None;
                            self.preview_error = Some(error);
                        }
                    }
                }
                Reply::Progress { set, done, total } => {
                    if let Some(run) = &mut self.run {
                        (run.current, run.done, run.total) = (set, done, total);
                    }
                }
                Reply::SetDone { set, outcome } => {
                    if let Some(slot) = self.run.as_mut().and_then(|run| run.outcomes.get_mut(set))
                    {
                        *slot = Some(outcome);
                    }
                }
                Reply::Finished => {
                    if let Some(run) = self.run.take() {
                        self.summary = Some(summarize(&run));
                    }
                }
            }
        }
        changed
    }

    /// Ask for a preview of the selected set and output when it is stale.
    pub(crate) fn request_preview(&mut self) {
        if self.run.is_some() || self.scanning || self.preview_requested.is_some() {
            return;
        }
        let Some(key) = self.preview_key() else {
            self.preview = None;
            return;
        };
        // A failed preview is not retried until something changes.
        if self.preview_done == Some(key) {
            return;
        }
        self.selected_output = self
            .selected_output
            .min(self.profile.outputs.len().saturating_sub(1));
        let task = Task::Preview {
            key,
            set: Box::new(self.sets[self.selected_set].clone()),
            profile: Box::new(self.profile.clone()),
            output: self.selected_output,
        };
        if self.send(task) {
            self.preview_requested = Some(key);
        }
    }

    /// Whether the preview on screen matches the current selection and profile.
    pub(crate) fn preview_current(&self) -> bool {
        self.preview_key().is_some_and(|key| {
            self.preview
                .as_ref()
                .is_some_and(|(known, _)| *known == key)
        })
    }

    /// Start exporting every set. `replace` must come from the overwrite
    /// confirmation; without it existing set folders are skipped.
    pub(crate) fn start_export(&mut self, replace: bool) -> Result<(), String> {
        self.profile.validate().map_err(profile_error_text)?;
        let folder = self
            .output_folder
            .clone()
            .ok_or_else(|| text("pack-no-folder"))?;
        if self.sets.is_empty() || self.run.is_some() {
            return Ok(());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        // Written in the language on screen, so it is built here.
        let notes = self
            .sets
            .iter()
            .map(|set| {
                let extent = worker::output_extent(set, &self.profile)?;
                self.profile
                    .import_notes
                    .then(|| import_note(&self.profile, set, extent))
            })
            .collect();
        let task = Task::Export {
            notes,
            sets: self.sets.clone(),
            profile: Box::new(self.profile.clone()),
            folder,
            replace,
            cancel: cancel.clone(),
        };
        if self.send(task) {
            self.summary = None;
            self.run = Some(Run {
                names: self.sets.iter().map(|set| set.name.clone()).collect(),
                cancel,
                current: 0,
                done: 0,
                total: 0,
                outcomes: vec![None; self.sets.len()],
            });
        }
        Ok(())
    }

    pub(crate) fn cancel_export(&mut self) {
        if let Some(run) = &self.run {
            run.cancel.store(true, Ordering::Release);
        }
    }

    /// Sets whose output folder already exists.
    pub(crate) fn existing_destinations(&self) -> usize {
        self.output_folder.as_ref().map_or(0, |folder| {
            self.sets
                .iter()
                .filter(|set| texelith_io::pack::pack_set_destination(folder, set).exists())
                .count()
        })
    }
}

fn summarize(run: &Run) -> Summary {
    let mut summary = Summary::default();
    for (name, outcome) in run.names.iter().zip(&run.outcomes) {
        match outcome {
            Some(SetOutcome::Written { files, warnings }) => {
                summary.written += 1;
                summary.files += files.len();
                summary.warnings += warnings;
            }
            Some(SetOutcome::Exists) => {
                summary.skipped += 1;
                summary.lines.push(with(
                    "pack-skipped-exists",
                    &[("set", FluentValue::from(name.as_str()))],
                ));
            }
            Some(SetOutcome::Failed(error)) => {
                summary.skipped += 1;
                summary.lines.push(with(
                    "pack-failed",
                    &[
                        ("set", FluentValue::from(name.as_str())),
                        ("error", FluentValue::from(error.as_str())),
                    ],
                ));
            }
            Some(SetOutcome::Cancelled) | None => {
                summary.cancelled = true;
                summary.skipped += 1;
            }
        }
    }
    summary
}

impl Controls {
    /// Leave the start screen and any document for the Pack workspace.
    pub(crate) fn open_pack(&mut self) {
        self.start_screen = false;
        self.pack.active = true;
        if self.pack.output_folder.is_none() {
            self.pack.output_folder = Some(self.default_pack_output());
        }
    }

    /// The last folder chosen in Pack, else `<Documents>/Texelith/Pack`. It
    /// never derives from the sources; the folder is created on export.
    pub(crate) fn default_pack_output(&self) -> PathBuf {
        self.library
            .settings
            .pack_output
            .clone()
            .filter(|folder| folder.is_absolute())
            .unwrap_or_else(|| crate::controls::default_export_folder("Pack"))
    }

    pub fn pack_active(&self) -> bool {
        self.pack.active && !self.start_screen
    }

    pub fn pack_layout(&self) -> &PackLayout {
        &self.pack.layout
    }

    /// Add files or folders to the Pack module (also used by drops).
    pub fn pack_add_paths(&mut self, paths: Vec<PathBuf>) {
        self.pack.add_paths(paths);
    }

    /// Per-frame Pack input: drops go to the set list, Escape cancels an export.
    fn pack_input(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.pack.add_paths(dropped);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pack.cancel_export();
        }
    }

    /// Title bar, set list and profile panels of the Pack workspace.
    pub(crate) fn show_pack_workspace(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        self.pack_input(&ctx);
        if self.pack.poll() {
            ctx.request_repaint();
        }
        self.pack.request_preview();
        if self.pack.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.pack.layout = PackLayout::default();
        self.show_pack_sets(root);
        self.show_pack_profile(root);
    }

    fn pack_pick_folder(&self, title: &str) -> Option<PathBuf> {
        self.native_files
            .enabled
            .then(|| rfd::FileDialog::new().set_title(title).pick_folder())
            .flatten()
    }

    pub(crate) fn pack_add_folder(&mut self) {
        if let Some(folder) = self.pack_pick_folder(&text("pack-add-folder")) {
            self.pack.add_paths([folder]);
        }
    }

    pub(crate) fn pack_add_files(&mut self) {
        if !self.native_files.enabled {
            return;
        }
        if let Some(files) = rfd::FileDialog::new()
            .set_title(text("pack-add-files"))
            .add_filter("Textures", &texelith_io::pack::PACK_IMAGE_EXTENSIONS)
            .pick_files()
        {
            self.pack.add_paths(files);
        }
    }

    pub(crate) fn pack_choose_output(&mut self) {
        if !self.native_files.enabled {
            return;
        }
        let mut dialog = rfd::FileDialog::new().set_title(text("pack-output-folder"));
        if let Some(current) = self.pack.output_folder.as_ref().filter(|f| f.is_dir()) {
            dialog = dialog.set_directory(current);
        }
        if let Some(folder) = dialog.pick_folder() {
            self.remember_pack_output(folder);
        }
    }

    /// Use `folder` for exports and remember it for the next session.
    pub(crate) fn remember_pack_output(&mut self, folder: PathBuf) {
        self.library.settings.pack_output = Some(folder.clone());
        self.library.save_settings();
        self.pack.output_folder = Some(folder);
    }

    pub(crate) fn pack_save_profile(&mut self) {
        if !self.native_files.enabled {
            return;
        }
        let name = format!("profile.{}", texelith_core::pack::PACK_PROFILE_EXTENSION);
        if let Some(path) = rfd::FileDialog::new()
            .set_title(text("pack-profile-save"))
            .set_file_name(name)
            .add_filter("Texelith pack profile", &["json"])
            .save_file()
        {
            self.pack.feedback =
                match texelith_io::pack::save_pack_profile(&path, &self.pack.profile) {
                    Ok(()) => text("pack-profile-saved"),
                    Err(error) => error.to_string(),
                };
        }
    }

    pub(crate) fn pack_load_profile(&mut self) {
        if !self.native_files.enabled {
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title(text("pack-profile-load"))
            .add_filter("Texelith pack profile", &["json"])
            .pick_file()
        {
            match texelith_io::pack::load_pack_profile(&path) {
                Ok(profile) => {
                    self.pack.profile = profile;
                    self.pack.selected_output = 0;
                    self.pack.feedback.clear();
                }
                Err(error) => {
                    self.pack.feedback = with(
                        "pack-profile-failed",
                        &[("error", FluentValue::from(error))],
                    );
                }
            }
        }
    }

    /// Export every set, asking before any existing set folder is replaced
    /// (the same confirmation the material export uses).
    pub(crate) fn pack_export(&mut self) {
        let existing = self.pack.existing_destinations();
        let replace = existing > 0
            && self.native_files.enabled
            && rfd::MessageDialog::new()
                .set_title(crate::input_locale::labels::text("native-overwrite-title"))
                .set_description(with(
                    "pack-overwrite-message",
                    &[("count", FluentValue::from(existing))],
                ))
                .set_level(rfd::MessageLevel::Warning)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes;
        if let Err(error) = self.pack.start_export(replace) {
            self.pack.feedback = error;
        }
    }
}
