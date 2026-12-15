//! The library's Templates section (A-1): Quick ground. Two or three
//! materials from the library are height-blended into one named group, with
//! optional puddles (the Wet preset) and dirt (the Dirt preset), inserted in
//! one undo step. Library sets are identified on the I/O worker first, so the
//! group can name its images like a smart material does.
use super::{ItemKind, SOLIDS, hex, normalized_path_key, smart};
use crate::{command_adapter::UiAction, controls::Controls, workspace::labels::text};
use std::{collections::BTreeMap, path::PathBuf};
use texelith_core::{
    AssetId, AssetRef, CommandRequest, Extent, ImageSource, Layer, MapKind, NodeId, NoiseSurface,
    NormalConvention, OutputPort, QuickGround, SurfaceMaps, SurfaceSource, WorldScale,
};

/// One material slot of the template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Solid(usize),
    Noise,
    /// A PBR set in the library, by item index.
    Item(usize),
}

pub(crate) struct State {
    pub(crate) open: bool,
    pub(crate) picks: [Option<Pick>; 3],
    pub(crate) puddles: bool,
    pub(crate) dirt: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            // Clay soil under charcoal-grey stone, until the user picks sets.
            picks: [Some(Pick::Solid(2)), Some(Pick::Noise), None],
            puddles: true,
            dirt: true,
        }
    }
}

pub(crate) enum Source {
    Ready(SurfaceSource),
    Set(Box<SurfaceMaps<PathBuf>>),
}

/// Worker input: the chosen materials and how to build the group.
pub(crate) struct Decode {
    pub(crate) sources: Vec<Source>,
    pub(crate) puddles: bool,
    pub(crate) dirt: bool,
    pub(crate) extent: Extent,
    pub(crate) world: WorldScale,
    pub(crate) model: bool,
    pub(crate) name: String,
    /// Each material layer's name, from its source (in `sources` order).
    pub(crate) material_names: Vec<String>,
    /// Localized on the UI thread; the job runs on the I/O worker.
    pub(crate) dirt_name: String,
    pub(crate) puddles_name: String,
}

impl Decode {
    /// A job with the localized group, dirt and puddle names.
    pub(crate) fn new(
        sources: Vec<Source>,
        material_names: Vec<String>,
        extent: Extent,
        world: WorldScale,
        model: bool,
    ) -> Self {
        Self {
            sources,
            puddles: true,
            dirt: true,
            extent,
            world,
            model,
            name: text("quick-ground-name"),
            material_names,
            dirt_name: text("quick-ground-dirt"),
            puddles_name: text("quick-ground-puddles"),
        }
    }
}

pub(crate) struct Decoded {
    pub(crate) group: Layer,
    pub(crate) assets: Vec<AssetRef>,
    pub(crate) files: BTreeMap<AssetId, PathBuf>,
}

impl Decode {
    /// Identify every set map exactly as the group import will decode it,
    /// then build the group over those images.
    pub(crate) fn run(self) -> Result<Decoded, String> {
        let mut assets: Vec<AssetRef> = Vec::new();
        let mut files = BTreeMap::new();
        let mut materials = Vec::new();
        for source in self.sources {
            match source {
                Source::Ready(surface) => materials.push(surface),
                Source::Set(maps) => {
                    let convention = maps
                        .normal
                        .as_ref()
                        .map_or(NormalConvention::OpenGl, |(_, c)| *c);
                    let images = maps.try_map(|port, path| {
                        use crate::material_ui::ImportKind;
                        let kind = match port {
                            OutputPort::Albedo => ImportKind::Photo,
                            OutputPort::Normal => ImportKind::Normal,
                            _ => ImportKind::Height,
                        };
                        let source =
                            crate::material_ui::decode_source(path, kind, convention, true)?
                                .descriptor;
                        if !assets.iter().any(|a| {
                            a.decoded_hash == source.content_hash
                                && a.interpretation == source.interpretation
                        }) {
                            let id = assets.len() as u64 + 1;
                            let extension = path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("png")
                                .to_ascii_lowercase();
                            assets.push(AssetRef {
                                id,
                                relative_path: format!(
                                    "assets/{}.{extension}",
                                    hex(&source.content_hash)
                                ),
                                decoded_hash: source.content_hash,
                                interpretation: source.interpretation,
                            });
                            files.insert(id, path.clone());
                        }
                        Ok::<_, String>(ImageSource {
                            node: NodeId(0),
                            source,
                        })
                    })?;
                    materials.push(images.into());
                }
            }
        }
        let group = QuickGround {
            materials,
            puddles: self.puddles,
            dirt: self.dirt,
            name: Some(self.name),
            material_names: self.material_names.into_iter().map(Some).collect(),
            dirt_name: Some(self.dirt_name),
            puddles_name: Some(self.puddles_name),
        }
        .group(self.extent, self.world, self.model)
        .map_err(|e| e.to_string())?;
        Ok(Decoded {
            group,
            assets,
            files,
        })
    }
}

impl Controls {
    fn pick_label(&self, pick: Option<Pick>) -> String {
        match pick {
            None => text("quick-ground-none"),
            Some(Pick::Solid(index)) => SOLIDS
                .get(index)
                .map_or_else(String::new, |(key, _)| text(key)),
            Some(Pick::Noise) => text("material-source-noise"),
            Some(Pick::Item(index)) => self
                .library
                .items
                .get(index)
                .map_or_else(String::new, |item| item.name.clone()),
        }
    }

    /// Library sets the template can use: not atlases, not projects.
    fn template_sets(&self) -> Vec<usize> {
        self.library
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match &item.kind {
                ItemKind::Set(set)
                    if set.selected(self.material_set_extent()).1.opacity.is_none() =>
                {
                    Some(index)
                }
                _ => None,
            })
            .collect()
    }

    /// "Templates": the Quick ground button and its dialog.
    pub(crate) fn library_templates(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(text("library-templates"))
            .id_salt("library-templates")
            .show(ui, |ui| {
                let available = self.empty_mix()
                    || self.session.availability().iter().any(|command| {
                        command.id == texelith_core::CommandId::InsertGroup && command.enabled
                    });
                let button = ui
                    .add_enabled(available, egui::Button::new(text("quick-ground")))
                    .on_hover_text(text("quick-ground-tip"));
                #[cfg(any(test, feature = "harness"))]
                {
                    self.workspace.layout.quick_ground = Some(button.rect);
                }
                if button.clicked() {
                    self.library.quick.open = !self.library.quick.open;
                }
                if self.library.quick.open {
                    self.quick_ground_form(ui);
                }
                self.trim_template(ui);
            });
    }

    fn quick_ground_form(&mut self, ui: &mut egui::Ui) {
        let sets = self.template_sets();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            for slot in 0..3 {
                let current = self.library.quick.picks[slot];
                let mut args = fluent_bundle::FluentArgs::new();
                args.set("index", slot as i64 + 1);
                let mut chosen = None;
                ui.horizontal(|ui| {
                    ui.label(crate::workspace::labels::format(
                        "quick-ground-material",
                        Some(&args),
                    ));
                    egui::ComboBox::from_id_salt(("quick-ground-pick", slot))
                        .selected_text(self.pick_label(current))
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            let mut choices: Vec<Option<Pick>> = Vec::new();
                            if slot == 2 {
                                choices.push(None);
                            }
                            choices.extend(sets.iter().map(|&i| Some(Pick::Item(i))));
                            choices.extend((0..SOLIDS.len()).map(|i| Some(Pick::Solid(i))));
                            choices.push(Some(Pick::Noise));
                            for choice in choices {
                                if ui
                                    .selectable_label(current == choice, self.pick_label(choice))
                                    .clicked()
                                {
                                    chosen = Some(choice);
                                }
                            }
                        });
                });
                if let Some(choice) = chosen {
                    self.library.quick.picks[slot] = choice;
                }
            }
            ui.checkbox(
                &mut self.library.quick.puddles,
                text("quick-ground-puddles"),
            );
            ui.checkbox(&mut self.library.quick.dirt, text("quick-ground-dirt"));
            let busy = self.library.smart.busy();
            let enough = self.library.quick.picks[..2].iter().all(Option::is_some);
            let build = ui
                .add_enabled(
                    enough && !busy,
                    egui::Button::new(text("quick-ground-build")),
                )
                .on_disabled_hover_text(text(if busy {
                    "quick-ground-busy"
                } else {
                    "quick-ground-needs-two"
                }));
            #[cfg(any(test, feature = "harness"))]
            {
                self.workspace.layout.quick_ground_build = Some(build.rect);
            }
            if build.clicked() {
                self.build_quick_ground();
            }
        });
    }

    /// Build the template from the current picks. All-procedural picks insert
    /// at once; library sets are identified on the worker first.
    pub(crate) fn build_quick_ground(&mut self) {
        if !self.session.has_document() {
            self.start_mix(None, 2048);
        }
        let Some(extent) = self.session.snapshot().and_then(|s| {
            let output = *s.graph.material_outputs()?.get(&MapKind::Height)?;
            s.graph.material_output_extent(output).ok()
        }) else {
            return;
        };
        let mut sources = Vec::new();
        // Each material layer is named after its source.
        let mut names = Vec::new();
        for pick in self.library.quick.picks.into_iter().flatten() {
            let source = match pick {
                Pick::Solid(index) => match SOLIDS.get(index) {
                    Some((_, values)) => Source::Ready((*values).into()),
                    None => continue,
                },
                Pick::Noise => Source::Ready(NoiseSurface::default().into()),
                Pick::Item(index) => {
                    let Some(item) = self.library.items.get(index) else {
                        continue;
                    };
                    let ItemKind::Set(set) = &item.kind else {
                        continue;
                    };
                    let mut maps = set.selected(self.material_set_extent()).1.clone();
                    if let Some((_, convention)) = &mut maps.normal
                        && let Some(saved) = self
                            .library
                            .settings
                            .normal_conventions
                            .get(&normalized_path_key(&item.path))
                    {
                        *convention = *saved;
                    }
                    maps.provenance = None;
                    Source::Set(Box::new(maps))
                }
            };
            sources.push(source);
            names.push(self.pick_label(Some(pick)));
        }
        let mut job = Decode::new(
            sources,
            names,
            extent,
            WorldScale::new(self.surface_tile_metres()),
            self.session.model_binding().is_some(),
        );
        job.puddles = self.library.quick.puddles;
        job.dirt = self.library.quick.dirt;
        if job.sources.iter().all(|s| matches!(s, Source::Ready(_))) {
            match job.run() {
                Ok(decoded) => self.finish_quick_ground(decoded),
                Err(error) => self.library.feedback = error,
            }
        } else if let Err(error) = self
            .library
            .smart
            .queue(smart::Job::QuickGround(Box::new(job)))
        {
            self.library.feedback = error;
        }
    }

    /// Insert the built group above the selected layer, as one undo step.
    pub(crate) fn finish_quick_ground(&mut self, decoded: Decoded) {
        let token = self.next_library_token();
        let files: BTreeMap<_, _> = decoded
            .files
            .into_iter()
            .map(|(id, path)| (id, self.locator(path)))
            .collect();
        self.action(UiAction::Request(CommandRequest::InsertGroup {
            token,
            group: Box::new(decoded.group),
            assets: decoded.assets,
            files: files.clone(),
            above: self.session.view_state().selected_layer,
        }));
        if self.batch.interactive_import != Some(token) {
            for locator in files.into_values() {
                self.take_path(locator);
            }
            if self.messages.command.is_empty() {
                self.expand_inserted_group();
            }
        }
        if self.messages.command.is_empty() {
            self.library.quick.open = false;
            self.library.feedback.clear();
        } else {
            self.library.feedback = self.messages.command.clone();
        }
    }
}

#[path = "trim.rs"]
mod trim;
pub(crate) use trim::TrimState;
