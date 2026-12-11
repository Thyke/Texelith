//! Graph-independent channel recipes, bound through the existing export commands.
mod panel;
#[cfg(any(test, feature = "harness"))]
pub mod smoke;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod snapshots;

use crate::{command_adapter::UiAction, controls::Controls, input_locale::labels::text};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};
use texelith_core::*;

pub const PRESET_LIBRARY_VERSION: u32 = 1;
pub const MAX_USER_PRESETS: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetLibrary {
    pub version: u32,
    pub presets: Vec<ExportPreset>,
}
impl Default for PresetLibrary {
    fn default() -> Self {
        Self {
            version: PRESET_LIBRARY_VERSION,
            presets: vec![],
        }
    }
}
impl PresetLibrary {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != PRESET_LIBRARY_VERSION || self.presets.len() > MAX_USER_PRESETS {
            return Err(text("packing-invalid-library"));
        }
        let mut ids = HashSet::new();
        for preset in &self.presets {
            if !preset.profile.id.starts_with("custom-") || !ids.insert(&preset.profile.id) {
                return Err(text("packing-invalid-library"));
            }
            // A graph-independent Pad recipe may target less than our usual
            // validation fixture. Validate against a source that fits that pad.
            let extent = match preset.size {
                SizePolicy::Pad { width, height } => Extent::new(width, height),
                _ => Extent::new(64, 64),
            }
            .map_err(|e| e.to_string())?;
            let graph = demo_material_from_source(SourceDescriptor {
                content_hash: [0; 32],
                extent,
                interpretation: InputInterpretation::SrgbPhoto,
            })
            .map_err(|e| e.to_string())?;
            preset.bind(&graph, &[]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct DraftState {
    pub open: bool,
    pub advanced: bool,
    pub draft: Option<ExportPreset>,
    pub selected_output: usize,
    pub save_name: String,
    pub focus_name: bool,
    pub feedback: String,
    pub import_json: Option<String>,
    pub layout: Layout,
}

#[derive(Default)]
pub(crate) struct State {
    pub library: PresetLibrary,
    pub worker: Option<crate::io_worker::PresetIo>,
    pub storage_path: Option<PathBuf>,
    pub busy: bool,
    pub load_failed: bool,
}

/// Stable rectangles for input contracts and accessibility/visual evidence.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub open: Option<egui::Rect>,
    pub save: Option<egui::Rect>,
    pub channel_sources: Vec<egui::Rect>,
    pub inverts: Vec<egui::Rect>,
}

pub fn names(plan: &ExportPlan, material_name: &str) -> Result<Vec<String>, String> {
    use texelith_io::export_transactions::{output_file_name, validate_file_names};
    // Validate the material field even if a template omits {name}.
    validate_file_names(&[material_name]).map_err(|e| e.to_string())?;
    let names = (0..plan.outputs.len())
        .map(|index| output_file_name(plan, index, material_name).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    validate_file_names(&names.iter().map(String::as_str).collect::<Vec<_>>())
        .map_err(|e| e.to_string())?;
    Ok(names)
}

impl Controls {
    pub fn custom_presets(&self) -> &[ExportPreset] {
        &self.packing_library.library.presets
    }
    pub fn packing_layout(&self) -> &Layout {
        &self.export.packing.layout
    }
    pub fn preset_feedback(&self) -> &str {
        &self.export.packing.feedback
    }
    pub fn preset_io_busy(&self) -> bool {
        self.packing_library.busy
    }
    pub fn packing_preset_mut(&mut self) -> Option<&mut ExportPreset> {
        self.export.packing.draft.as_mut()
    }

    pub fn select_export_preset(&mut self, id: &str) -> Result<(), String> {
        if BuiltinExportPresets.find(id, 1).is_none()
            && !self.custom_presets().iter().any(|p| p.profile.id == id)
        {
            return Err(text("packing-unknown-preset"));
        }
        self.export.options.preset = id.into();
        self.export.naming = None;
        if let Some(preset) = self
            .packing_library
            .library
            .presets
            .iter()
            .find(|p| p.profile.id == id)
        {
            self.export.options.size = preset.size;
            self.export.options.format = crate::export_jobs::FormatChoice::Preset;
        }
        self.export.packing.draft = None;
        Ok(())
    }
    pub(crate) fn selected_packing_recipe(&self) -> Option<&ExportPreset> {
        let id = &self.export.options.preset;
        self.export
            .packing
            .draft
            .as_ref()
            .filter(|p| &p.profile.id == id)
            .or_else(|| BuiltinExportPresets.find(id, 1))
            .or_else(|| self.custom_presets().iter().find(|p| &p.profile.id == id))
    }

    pub fn open_packing_editor(&mut self) -> Result<(), String> {
        if self.session.view_state().workspace != WorkspaceMode::Export
            && self.session.snapshot().is_some()
        {
            self.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: WorkspaceMode::Export,
            }));
        }
        if self
            .export
            .packing
            .draft
            .as_ref()
            .is_none_or(|p| p.profile.id != self.export.options.preset)
        {
            let mut preset = self
                .selected_packing_recipe()
                .ok_or_else(|| text("packing-unknown-preset"))?
                .clone();
            if !preset.profile.id.starts_with("custom-") {
                preset.profile.id = "custom-draft".into();
            }
            preset.profile.engine_safe_srgb = false;
            preset.size = self.export.options.size;
            self.export.options.preset.clone_from(&preset.profile.id);
            self.export.options.format = crate::export_jobs::FormatChoice::Preset;
            self.export.packing.draft = Some(preset);
            self.export.packing.selected_output = 0;
        }
        self.export.packing.open = true;
        self.export.packing.advanced = true;
        Ok(())
    }
    pub fn packing_plan(&self) -> Result<ExportPlan, String> {
        let mut options = self.export.options.clone();
        let snapshot = self
            .session
            .snapshot()
            .ok_or_else(|| text("export-no-material"))?;
        if self.session.material_intent() == MaterialIntent::UvTexture {
            let extent = snapshot
                .graph
                .material_output_extent(snapshot.graph.selected_output_ref())
                .map_err(|error| error.to_string())?;
            options.size = uv_export_size(extent, options.size);
        }
        let recipe = self
            .export
            .packing
            .draft
            .as_ref()
            .filter(|p| p.profile.id == self.export.options.preset)
            .or_else(|| {
                self.custom_presets()
                    .iter()
                    .find(|p| p.profile.id == self.export.options.preset)
            });
        let mut plan = if let Some(recipe) = recipe {
            let mut recipe = recipe.clone();
            recipe.size = options.size;
            let mut plan = recipe
                .bind(&snapshot.graph, &[])
                .map_err(|e| e.to_string())?;
            if self.export.options.format == crate::export_jobs::FormatChoice::FloatDisplacement {
                // Reuse the existing displacement conversion, retaining custom channels.
                let mut options = options.clone();
                options.preset = "blender-v1".into();
                let base = crate::export_jobs::build_plan(&snapshot.graph, &options)?;
                plan.outputs.retain(|o| !o.channels.iter().any(|c| matches!(c.source, ChannelSource::Map(r, _) if r.port == OutputPort::Height)));
                plan.outputs.push(
                    base.outputs
                        .into_iter()
                        .find(|o| o.format == ExportFormat::Exr32)
                        .ok_or("Missing displacement")?,
                );
                validate_export_for_graph(&plan, &snapshot.graph).map_err(|e| e.to_string())?;
            }
            plan
        } else {
            crate::export_jobs::build_plan(&snapshot.graph, &options)?
        };
        if let Some(template) = &self.export.naming {
            plan.naming.clone_from(template);
        }
        if let Some(maps) = &self.workspace.export_maps {
            // Keep packing layouts intact: excluded sources become neutral constants.
            // Drop a file only when none of its map channels remain selected.
            plan.outputs.retain(|o| o.channels.iter().any(|c| matches!(c.source, ChannelSource::Map(r, _) if maps.contains(&r.port.map_kind()))));
            for output in &mut plan.outputs {
                for channel in &mut output.channels {
                    if let ChannelSource::Map(reference, _) = channel.source
                        && !maps.contains(&reference.port.map_kind())
                    {
                        channel.source = ChannelSource::Constant(match reference.port.map_kind() {
                            MapKind::Ao | MapKind::Roughness => 1.,
                            _ => 0.,
                        });
                    }
                }
            }
            let present: std::collections::BTreeSet<_> = plan
                .outputs
                .iter()
                .flat_map(|o| o.channels.iter())
                .filter_map(|c| match c.source {
                    ChannelSource::Map(r, _) => Some(r.port.map_kind()),
                    _ => None,
                })
                .collect();
            for &map in maps.difference(&present) {
                let reference = *snapshot
                    .graph
                    .material_outputs()
                    .and_then(|m| m.get(&map))
                    .ok_or_else(|| format!("{} unavailable", crate::material_ui::map_label(map)))?;
                let components: &[Component] = if matches!(map, MapKind::Albedo | MapKind::Normal) {
                    &[Component::R, Component::G, Component::B]
                } else {
                    &[Component::R]
                };
                plan.outputs.push(ExportOutput {
                    name: crate::material_ui::map_label(map).to_owned(),
                    format: if map == MapKind::Height {
                        ExportFormat::Png16
                    } else {
                        ExportFormat::Png8
                    },
                    channels: components
                        .iter()
                        .map(|&component| ChannelSpec {
                            source: ChannelSource::Map(reference, component),
                            invert: false,
                            transfer: if map == MapKind::Albedo {
                                Transfer::Srgb
                            } else {
                                Transfer::Linear
                            },
                        })
                        .collect(),
                    normal_has_negative_z: false,
                    quantization: None,
                    import_hints: None,
                });
            }
            validate_export_for_graph(&plan, &snapshot.graph).map_err(|e| e.to_string())?;
        }
        names(&plan, &self.export.options.material_name)?;
        validate_export_for_graph(&plan, &snapshot.graph).map_err(|e| e.to_string())?;
        Ok(plan)
    }
    pub fn packing_names(&self) -> Result<Vec<String>, String> {
        names(&self.packing_plan()?, &self.export.options.material_name)
    }
    pub fn start_preset_io(&mut self, path: Option<PathBuf>) -> Result<(), String> {
        if self.packing_library.worker.is_some() {
            return Err(text("packing-busy"));
        }
        let worker = crate::io_worker::PresetIo::spawn(path.clone())?;
        self.packing_library.storage_path = path;
        self.packing_library.worker = Some(worker);
        self.packing_library.busy = true;
        Ok(())
    }
    pub fn reload_packing_presets(&mut self) -> Result<(), String> {
        if self.packing_library.busy {
            return Err(text("packing-busy"));
        }
        self.packing_library.worker = None;
        self.start_preset_io(self.packing_library.storage_path.clone())
    }
    pub fn save_packing_preset(&mut self, name: &str) -> Result<(), String> {
        if name.trim().is_empty() || name.len() > 64 {
            return Err(text("packing-invalid-name"));
        }
        let mut preset = self.resolved_packing_preset()?;
        preset.profile.id = format!("custom-{name}");
        self.enqueue_packing_preset(preset)
    }

    fn enqueue_packing_preset(&mut self, preset: ExportPreset) -> Result<(), String> {
        if self.packing_library.busy || self.packing_library.load_failed {
            return Err(text("packing-busy"));
        }
        if self.packing_library.worker.is_none() {
            self.start_preset_io(None)?;
            return Err(text("packing-busy"));
        }
        let mut library = self.packing_library.library.clone();
        library
            .presets
            .retain(|p| p.profile.id != preset.profile.id);
        library.presets.push(preset.clone());
        library.validate()?;
        self.action(UiAction::FocusLost);
        self.action(UiAction::Request(CommandRequest::SaveExportPreset {
            destination: OpaqueLocator("user-presets".into()),
            preset,
        }));
        if !self.messages.command.is_empty() {
            return Err(self.messages.command.clone());
        }
        self.poll_preset_io();
        Ok(())
    }

    fn resolved_packing_preset(&self) -> Result<ExportPreset, String> {
        let mut preset = self
            .selected_packing_recipe()
            .cloned()
            .ok_or_else(|| text("packing-open-first"))?;
        let plan = self.packing_plan()?;
        if self.workspace.export_maps.is_none()
            && self.export.options.format == crate::export_jobs::FormatChoice::Preset
        {
            preset.naming = plan.naming;
            preset.size = plan.size;
            return Ok(preset);
        }
        // Persist the resolved format override as semantic map references, never
        // the graph's NodeIds. Selecting the preset restores this exact recipe.
        preset.naming.clone_from(&plan.naming);
        preset.outputs = plan
            .outputs
            .into_iter()
            .map(|output| PresetOutput {
                name: output.name,
                format: output.format,
                quantization: output.quantization,
                import_hints: output.import_hints,
                channels: output
                    .channels
                    .into_iter()
                    .map(|channel| PresetChannelSpec {
                        source: match channel.source {
                            ChannelSource::Map(reference, component) => PresetChannelSource::Map {
                                map: reference.port.map_kind(),
                                component,
                                missing: MissingMap::Error,
                            },
                            ChannelSource::Constant(value) => PresetChannelSource::Constant(value),
                        },
                        invert: channel.invert,
                        transfer: channel.transfer,
                    })
                    .collect(),
            })
            .collect();
        preset.size = plan.size;
        Ok(preset)
    }

    fn share_packing_preset(&self) -> Result<String, String> {
        let mut preset = self.resolved_packing_preset()?;
        if !preset.profile.id.starts_with("custom-") {
            preset.profile.id = format!("custom-{}", preset.profile.id);
        }
        let name = self.export.packing.save_name.trim();
        if !name.is_empty() {
            preset.profile.id = format!("custom-{name}");
        }
        let library = PresetLibrary {
            presets: vec![preset],
            ..Default::default()
        };
        library.validate()?;
        serde_json::to_string_pretty(&library).map_err(|error| error.to_string())
    }

    fn parse_shared_preset(json: &str) -> Result<ExportPreset, String> {
        let mut library: PresetLibrary =
            serde_json::from_str(json).map_err(|error| error.to_string())?;
        if library.presets.len() != 1 {
            return Err(text("packing-share-single"));
        }
        library.validate()?;
        Ok(library.presets.remove(0))
    }

    fn import_shared_preset(&mut self, json: &str) -> Result<(), String> {
        let preset = Self::parse_shared_preset(json)?;
        if self
            .custom_presets()
            .iter()
            .any(|saved| saved.profile.id == preset.profile.id)
        {
            return Err(text("packing-share-conflict"));
        }
        self.enqueue_packing_preset(preset)
    }
    pub fn poll_preset_io(&mut self) {
        let Some(worker) = &self.packing_library.worker else {
            return;
        };
        if let Ok(result) = worker.results.try_recv() {
            self.packing_library.busy = false;
            match result {
                Ok((library, saved)) => {
                    self.packing_library.library = library;
                    self.packing_library.load_failed = false;
                    if let Some(id) = saved {
                        // Keep edits made while IO was in flight; only update the library.
                        self.docs[self.active as usize].export.packing.feedback =
                            format!("{}: {id}", text("packing-saved"));
                    } else {
                        self.docs[self.active as usize].export.packing.feedback =
                            text("packing-loaded");
                    }
                }
                Err(error) => {
                    self.packing_library.load_failed = true;
                    self.docs[self.active as usize].export.packing.feedback =
                        format!("{}: {error}", text("packing-io-error"));
                }
            }
        }
        let mut retained = Vec::new();
        for effect in std::mem::take(&mut self.effects) {
            match effect {
                Effect::SaveExportPreset {
                    destination,
                    preset,
                } if destination.0 == "user-presets" => match worker.requests.try_send(preset) {
                    Ok(()) => {
                        self.packing_library.busy = true;
                        self.docs[self.active as usize].export.packing.feedback =
                            text("packing-saving");
                    }
                    Err(e) => {
                        self.docs[self.active as usize].export.packing.feedback =
                            format!("{}: {e}", text("packing-io-error"))
                    }
                },
                other => retained.push(other),
            }
        }
        self.effects = retained;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f24_shared_preset_preserves_versioned_recipe_and_normal_convention() {
        let mut controls = Controls::new_material();
        controls.start_mix(Some(crate::library::SOLIDS[0].1), 1024);
        assert!(controls.session().has_document());
        controls.open_packing_editor().unwrap();
        let recipe = controls.packing_preset_mut().unwrap();
        recipe.profile.normal_convention = NormalConvention::OpenGl;
        recipe.outputs[0].name = "albedo|{map}_{name}_{index}".into();
        let json = controls.share_packing_preset().unwrap();
        let imported = Controls::parse_shared_preset(&json).unwrap();
        assert_eq!(imported.profile.normal_convention, NormalConvention::OpenGl);
        assert_eq!(imported.outputs[0].name, "albedo|{map}_{name}_{index}");
        let future = json.replace("\"version\": 1", "\"version\": 999");
        assert!(Controls::parse_shared_preset(&future).is_err());
    }
}
