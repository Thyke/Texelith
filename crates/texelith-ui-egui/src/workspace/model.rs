use std::{collections::VecDeque, path::PathBuf, sync::mpsc, time::Duration};

use egui::{Align2, Color32, Rect, Ui, Vec2};
use texelith_core::{
    BrushSample, CommandRequest, LayerId, LayerKind, MapKind, MeshBakeSettings, MeshData,
    MeshMapOrigin, ModelGeometry, NodeId, NormalConvention, ParameterAddress, ParameterId,
    ParameterValue, Placement, PreviewMesh, ProjectedFootprint, Projection, ProjectionCamera,
    StrokeId, ViewMode, WorkspaceMode,
};
use texelith_gpu::mesh_maps::ModelBakeStatus;
use texelith_io::mesh::{
    BakerFile, BakerMap, PreparedMeshMap, assign_baker_files, classify_baker_map,
    prepare_baker_map, scan_baker_inputs,
};

use super::labels::text;
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    inspectors::PaintTool,
    theme,
    watch::labels::{text as watch, with},
};

const MAPS: [(usize, &str); 4] = [
    (1, "model-map-curvature"),
    (2, "model-map-ao"),
    (0, "model-map-normal"),
    (3, "model-map-id"),
];

fn map_chip(
    origin: &MeshMapOrigin,
    status: Option<&ModelBakeStatus>,
) -> (&'static str, &'static str) {
    if matches!(origin, MeshMapOrigin::Imported(_)) {
        ("⬆", "model-map-imported")
    } else if matches!(status, Some(ModelBakeStatus::Ready { .. })) {
        ("✓", "model-map-baked")
    } else {
        ("·", "model-map-missing")
    }
}

pub(crate) struct State {
    pub retry_bake: bool,
    pub cancel_bake: bool,
    pub bake_status: Option<ModelBakeStatus>,
    pub preview_shape: Option<PreviewMesh>,
    wire: Option<egui::TextureHandle>,
    bake_settings: Option<MeshBakeSettings>,
    import_open: bool,
    pub paint_facing: bool,
    pub paint_viewport: Option<texelith_core::Extent>,
    paint_stroke: Option<StrokeId>,
    resize_brush: bool,
    /// The Color ID item waiting for a click on the model.
    pub(crate) id_pick: Option<IdPick>,
    /// Baker files being matched, confirmed or imported.
    pub(crate) bake_import: Option<Box<BakeImport>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            retry_bake: false,
            cancel_bake: false,
            bake_status: None,
            preview_shape: None,
            wire: None,
            bake_settings: None,
            import_open: false,
            paint_facing: true,
            paint_viewport: None,
            paint_stroke: None,
            resize_brush: false,
            id_pick: None,
            bake_import: None,
        }
    }
}

/// The mask item an ID pick sets, or adds a colour to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IdPick {
    pub(crate) node: NodeId,
    pub(crate) item: u64,
    pub(crate) add: bool,
}

/// How a file in the normal slot is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NormalSpace {
    Tangent(NormalConvention),
    World,
}

/// One row of the bake import confirm list.
#[derive(Clone, Debug)]
pub(crate) struct BakeRow {
    pub(crate) file: BakerFile,
    /// The mesh-map slot (normal, curvature, AO, ID), or skipped.
    pub(crate) slot: Option<usize>,
    pub(crate) space: NormalSpace,
}

type Prepared = Result<Vec<(usize, PreparedMeshMap)>, String>;

/// A bake import: scanning, the confirm list, then conversion and the
/// imports, one slot at a time through the project worker.
#[derive(Default)]
pub(crate) struct BakeImport {
    scan: Option<mpsc::Receiver<Vec<BakerFile>>>,
    pub(crate) rows: Vec<BakeRow>,
    prepare: Option<mpsc::Receiver<Prepared>>,
    queue: VecDeque<(usize, PathBuf)>,
    /// The slot and file name of the import in flight.
    current: Option<(usize, String)>,
    imported: usize,
    resampled: Vec<String>,
    confirmed: bool,
}

/// The rows for scanned files: each slot's best match, the rest skipped.
pub(crate) fn bake_rows(files: Vec<BakerFile>) -> Vec<BakeRow> {
    let assigned = assign_baker_files(&files);
    files
        .into_iter()
        .enumerate()
        .map(|(index, file)| {
            let space = match file.detected.map(|m| m.map) {
                Some(BakerMap::WorldNormal) => NormalSpace::World,
                _ => NormalSpace::Tangent(file.convention()),
            };
            BakeRow {
                slot: assigned.iter().position(|&a| a == Some(index)),
                space,
                file,
            }
        })
        .collect()
}

impl BakeRow {
    /// What the row's file is converted as, for its slot.
    fn kind(&self) -> Option<(BakerMap, NormalConvention)> {
        Some(match (self.slot?, self.space) {
            (0, NormalSpace::World) => (BakerMap::WorldNormal, NormalConvention::OpenGl),
            (0, NormalSpace::Tangent(convention)) => (BakerMap::Normal, convention),
            (1, _) => (BakerMap::Curvature, NormalConvention::OpenGl),
            (2, _) => (BakerMap::Ao, NormalConvention::OpenGl),
            _ => (BakerMap::Id, NormalConvention::OpenGl),
        })
    }
}

fn baker_map_key(map: BakerMap) -> &'static str {
    match map {
        BakerMap::Normal => "bake-map-normal",
        BakerMap::WorldNormal => "bake-map-world-normal",
        BakerMap::Ao => "bake-map-ao",
        BakerMap::Curvature => "bake-map-curvature",
        BakerMap::Position => "bake-map-position",
        BakerMap::Thickness => "bake-map-thickness",
        BakerMap::Id => "bake-map-id",
        BakerMap::Height => "bake-map-height",
    }
}

fn slot_key(slot: usize) -> &'static str {
    [
        "model-map-normal",
        "model-map-curvature",
        "model-map-ao",
        "model-map-id",
    ][slot]
}

fn convention_key(convention: NormalConvention) -> &'static str {
    match convention {
        NormalConvention::OpenGl => "convention-opengl",
        NormalConvention::DirectX => "convention-directx",
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Whether dropped paths look like a baker's export rather than a material
/// set: at least one map only bakers write (curvature, position, thickness,
/// ID, world normal), and not both a colour map and a roughness or metallic
/// map (a PBR set, which goes to the usual material-set import).
pub(crate) fn looks_like_bake(paths: &[PathBuf]) -> bool {
    use texelith_core::OutputPort::{Albedo, Metallic, Roughness};
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                files.extend(entries.filter_map(Result::ok).map(|e| e.path()));
            }
        } else {
            files.push(path.clone());
        }
    }
    let channel = |wanted: &[texelith_core::OutputPort]| {
        files.iter().any(|path| {
            texelith_io::material_map_name(path)
                .channel
                .is_some_and(|channel| wanted.contains(&channel))
        })
    };
    let material = channel(&[Albedo]) && channel(&[Roughness, Metallic]);
    !material
        && files.iter().any(|path| {
            matches!(
                classify_baker_map(path).map(|m| m.map),
                Some(
                    BakerMap::Curvature
                        | BakerMap::Position
                        | BakerMap::Thickness
                        | BakerMap::Id
                        | BakerMap::WorldNormal
                )
            )
        })
}

impl State {
    pub(crate) fn refresh_geometry(&mut self) {
        self.wire = None;
        self.preview_shape = None;
        self.retry_bake = true;
        self.bake_status = None;
    }
}

impl Controls {
    pub(crate) fn model_preview_active(&self) -> bool {
        self.session.view_state().workspace == WorkspaceMode::Mix
            && self.session.model_binding().is_some()
    }

    pub(crate) fn model_preview_waits_for_bake(&self) -> bool {
        let Some(binding) = self.session.model_binding() else {
            return false;
        };
        let hash = binding.mesh.content_hash;
        !matches!(
                self.workspace.mix.model.bake_status,
                Some(ModelBakeStatus::Ready { .. })
            )
            && self.session.layer_document().is_some_and(|document| {
                document.layers.walk().any(|layer| {
                    !layer.placement.projection.is_uv()
                    || matches!(&layer.kind, LayerKind::Paint { strokes, .. } if strokes.iter().any(|s| {
                        s.stroke.projected.as_ref().is_some_and(|p| p.mesh_hash == hash)
                    }))
                    || layer.mask.iter().flat_map(|mask| &mask.items).any(|item| {
                        matches!(&item.kind, texelith_core::MaskItemKind::Component { source, .. }
                                if item.enabled && source.is_mesh_component())
                    })
                    || layer.mask.iter().any(|mask| mask.items.iter().any(|item| {
                        item.enabled && mask.paint_node(item.id).is_some_and(|(paint, _)| {
                            paint.params.has_projected_strokes(hash)
                        })
                    }))
                })
            })
    }

    pub(crate) fn viewing_bound_model(&self) -> bool {
        self.model_preview_active() && self.workspace.mix.model.preview_shape.is_none()
    }

    pub(crate) fn mix_preview_mesh(&self) -> &PreviewMesh {
        self.workspace
            .mix
            .model
            .preview_shape
            .as_ref()
            .unwrap_or(&self.session.view_state().mesh)
    }

    pub(crate) fn set_mix_preview_shape(&mut self, shape: Option<PreviewMesh>) {
        if self.model_preview_active() {
            self.action(UiAction::FocusLost);
            self.set_paint_tool(None);
            self.workspace.mix.model.preview_shape = shape;
            self.preview.fit_pending = true;
            self.preview.revision += 1;
        } else if let Some(mesh) = shape {
            self.action(UiAction::Request(CommandRequest::SetMesh { mesh }));
        }
    }

    fn model_feedback(&self, ui: &mut Ui) {
        if self.project_busy() {
            ui.spinner();
            ui.label(text("processing"));
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if !self.projects.feedback.is_empty() {
            ui.label(&self.projects.feedback);
        }
    }

    pub(crate) fn model_status(&mut self, ui: &mut Ui, compact: bool) {
        let Some(binding) = self.session.model_binding() else {
            return;
        };
        let settings = binding.mesh_maps.settings;
        let maps = &binding.mesh_maps;
        let status = self.workspace.mix.model.bake_status.as_ref();
        let name = match status {
            Some(ModelBakeStatus::Baking(progress)) => format!(
                "{} {}%",
                text("model-mesh-maps"),
                (100. * progress.completed as f32 / progress.total.max(1) as f32).round() as u32,
            ),
            Some(ModelBakeStatus::Ready { .. }) => format!("{} ✓", text("model-mesh-maps")),
            _ => text("model-mesh-maps"),
        };
        let is_baking = matches!(status, Some(ModelBakeStatus::Baking(_)));
        let detail = [&maps.normal, &maps.curvature, &maps.ao, &maps.id];
        let chips = MAPS
            .map(|(slot, key)| {
                let (mark, hint) = map_chip(detail[slot], status);
                format!("{} {mark} {}", text(key), text(hint))
            })
            .join("\n");
        let error = match status {
            Some(ModelBakeStatus::Failed(error)) => Some(error.clone()),
            _ => None,
        };
        let menu = ui.menu_button(name, |ui| {
            ui.label(chips);
            if let Some(error) = error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if ui
                .add_enabled(
                    !self.document_busy(),
                    egui::Button::new(text("model-import")),
                )
                .clicked()
            {
                self.workspace.mix.model.import_open = true;
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.document_busy(),
                    egui::Button::new(watch("bake-import")),
                )
                .on_hover_text(watch("bake-import-tip"))
                .clicked()
            {
                self.workspace.mix.model.bake_import = Some(Box::default());
                ui.close();
            }
            self.model_feedback(ui);
        });
        if is_baking {
            if ui.small_button(text("model-cancel")).clicked() {
                self.workspace.mix.model.cancel_bake = true;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(35));
        } else if ui
            .add_enabled(
                !self.document_busy(),
                egui::Button::new(text("model-rebake")),
            )
            .clicked()
        {
            self.workspace.mix.model.bake_settings = Some(settings);
        }
        if let Some((node, placement)) = self.selected_model_placement() {
            if compact || is_baking {
                ui.menu_button(text("model-projection"), |ui| {
                    ui.horizontal(|ui| self.model_projection_controls(ui, node, placement));
                });
            } else {
                self.model_projection_controls(ui, node, placement);
            }
        }
        menu.response.on_hover_text(text("model-mesh-maps"));
    }

    pub(crate) fn model_dialogs(&mut self, ui: &Ui) {
        if let Some(mut settings) = self.workspace.mix.model.bake_settings {
            let mut apply = false;
            let modal = egui::Modal::new(egui::Id::unique("model-bake")).show(ui.ctx(), |ui| {
                ui.heading(text("model-bake"));
                ui.add(
                    egui::Slider::new(&mut settings.ao_samples, 1..=128)
                        .text(text("model-bake-samples")),
                );
                ui.add(
                    egui::Slider::new(&mut settings.padding, 0..=32)
                        .text(text("model-bake-padding")),
                );
                ui.horizontal(|ui| {
                    apply = ui.button(text("model-start-bake")).clicked();
                    if ui.button(text("model-cancel")).clicked() {
                        ui.close();
                    }
                });
            });
            self.workspace.mix.model.bake_settings =
                (!apply && !modal.should_close()).then_some(settings);
            if apply {
                self.action(UiAction::FocusLost);
                let mut binding = self.session.model_binding().expect("loaded model").clone();
                binding.mesh_maps.settings = settings;
                match self
                    .session
                    .dispatch(texelith_core::CommandRequest::SetModelBinding {
                        binding: Box::new(binding),
                    }) {
                    Ok(_) => {
                        self.workspace.mix.model.retry_bake = true;
                        self.render_revision += 1;
                    }
                    Err(error) => self.projects.feedback = error.to_string(),
                }
            }
        }
        if self.workspace.mix.model.import_open {
            let mut assign = None;
            let modal = egui::Modal::new(egui::Id::unique("model-import")).show(ui.ctx(), |ui| {
                ui.heading(text("model-import-heading"));
                ui.label(text("model-import-hint"));
                let enabled = self.native_files.enabled && !self.document_busy();
                for (slot, key) in MAPS {
                    if ui
                        .add_enabled(enabled, egui::Button::new(text(key)))
                        .clicked()
                    {
                        assign = Some(slot);
                    }
                }
                ui.separator();
                if ui
                    .add_enabled(
                        !self.document_busy(),
                        egui::Button::new(watch("bake-import")),
                    )
                    .on_hover_text(watch("bake-import-tip"))
                    .clicked()
                {
                    self.workspace.mix.model.bake_import = Some(Box::default());
                    ui.close();
                }
                if ui.button(text("model-done")).clicked() {
                    ui.close();
                }
                self.model_feedback(ui);
            });
            self.workspace.mix.model.import_open = !modal.should_close();
            if let Some(slot) = assign
                && let Some(path) = rfd::FileDialog::new()
                    .set_title(text("model-import-heading"))
                    .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                    .pick_file()
            {
                self.import_mesh_map(slot, path);
            }
        }
        self.poll_bake_import();
        self.bake_import_dialog(ui);
    }

    /// Match dropped or picked baker files against the model's slots. The
    /// files are read on a helper thread; the confirm list opens at once.
    pub(crate) fn start_bake_import(&mut self, paths: Vec<PathBuf>) {
        if self.session.model_binding().is_none() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("texelith-bake-import-scan".into())
            .spawn(move || {
                let _ = send.send(scan_baker_inputs(&paths));
            });
        match spawned {
            Ok(_) => {
                self.workspace.mix.model.import_open = false;
                self.workspace.mix.model.bake_import = Some(Box::new(BakeImport {
                    scan: Some(receive),
                    ..Default::default()
                }));
            }
            Err(error) => self.projects.feedback = error.to_string(),
        }
    }

    /// Route a drop to the bake import when a model is open in Mix and the
    /// files look like a baker's export, or the import dialog is open.
    pub(crate) fn offer_baked_mesh_maps(&mut self, paths: &[PathBuf]) -> bool {
        let model = &self.workspace.mix.model;
        let dialog = model.import_open || model.bake_import.is_some();
        if !self.material_mode
            || self.active != crate::controls::DocumentFamily::Mix
            || self.session.model_binding().is_none()
            || !(dialog || looks_like_bake(paths))
        {
            return false;
        }
        if self.document_busy() {
            self.input.feedback = Some("drop-busy");
        } else {
            self.start_bake_import(paths.to_vec());
        }
        true
    }

    /// Where converted maps go: the library cache, else beside the settings.
    fn mesh_map_cache(&self) -> Option<PathBuf> {
        self.library.cache_root().or_else(|| {
            self.library
                .settings_path
                .as_ref()
                .and_then(|path| path.parent())
                .map(|folder| folder.join("cache"))
        })
    }

    /// Convert the confirmed rows on a helper thread.
    pub(crate) fn confirm_bake_import(&mut self) {
        let Some(binding) = self.session.model_binding() else {
            return;
        };
        let extent = binding.extent;
        let geometry = self.projects.model.as_ref().map(|m| m.geometry.clone());
        let cache = self.mesh_map_cache();
        let Some(import) = self.workspace.mix.model.bake_import.as_mut() else {
            return;
        };
        let jobs: Vec<_> = import
            .rows
            .iter()
            .filter_map(|row| {
                let (map, convention) = row.kind()?;
                Some((row.slot?, row.file.path.clone(), map, convention))
            })
            .collect();
        import.resampled = import
            .rows
            .iter()
            .filter(|row| row.slot.is_some() && row.file.extent != Some(extent))
            .map(|row| file_name(&row.file.path))
            .collect();
        import.confirmed = true;
        let (send, receive) = mpsc::channel();
        import.prepare = Some(receive);
        let spawned = std::thread::Builder::new()
            .name("texelith-bake-import-prepare".into())
            .spawn(move || {
                let result = jobs
                    .into_iter()
                    .map(|(slot, path, map, convention)| {
                        prepare_baker_map(
                            &path,
                            map,
                            convention,
                            extent,
                            geometry.as_deref(),
                            cache.as_deref(),
                        )
                        .map(|prepared| (slot, prepared))
                        .map_err(|error| format!("{}: {error}", file_name(&path)))
                    })
                    .collect::<Result<Vec<_>, _>>();
                let _ = send.send(result);
            });
        if let Err(error) = spawned {
            self.projects.feedback = error.to_string();
            self.workspace.mix.model.bake_import = None;
        }
    }

    /// Advance a bake import: scan results, conversions, then one project
    /// worker import per slot. A failed import stops the rest and leaves its
    /// message in the model feedback.
    pub(crate) fn poll_bake_import(&mut self) {
        let Some(import) = self.workspace.mix.model.bake_import.as_mut() else {
            return;
        };
        if let Some(scan) = &import.scan
            && let Ok(files) = scan.try_recv()
        {
            import.rows = bake_rows(files);
            import.scan = None;
        }
        if let Some(prepare) = &import.prepare
            && let Ok(result) = prepare.try_recv()
        {
            import.prepare = None;
            match result {
                Ok(prepared) => {
                    import.queue = prepared.into_iter().map(|(s, p)| (s, p.path)).collect();
                }
                Err(error) => {
                    self.projects.feedback = error;
                    self.workspace.mix.model.bake_import = None;
                    return;
                }
            }
        }
        if !import.confirmed || import.prepare.is_some() || self.document_busy() {
            return;
        }
        let current = self
            .workspace
            .mix
            .model
            .bake_import
            .as_mut()
            .and_then(|import| import.current.take());
        if let Some((slot, name)) = current {
            let landed = self.session.model_binding().is_some_and(|binding| {
                matches!(binding.mesh_maps.origins()[slot],
                    MeshMapOrigin::Imported(asset) if asset.relative_path == name)
            });
            if !landed {
                // The project worker reported why in the feedback.
                self.workspace.mix.model.bake_import = None;
                return;
            }
            if let Some(import) = self.workspace.mix.model.bake_import.as_mut() {
                import.imported += 1;
            }
        }
        let import = self
            .workspace
            .mix
            .model
            .bake_import
            .as_mut()
            .expect("import");
        if let Some((slot, path)) = import.queue.pop_front() {
            let total = import.imported + import.queue.len() + 1;
            import.current = Some((slot, file_name(&path)));
            let progress = with(
                "bake-import-progress",
                &[
                    ("done", (total - import.queue.len()).into()),
                    ("total", total.into()),
                ],
            );
            self.import_mesh_map(slot, path);
            if self.project_busy() {
                self.projects.feedback = progress;
            }
            return;
        }
        let import = self.workspace.mix.model.bake_import.take().expect("import");
        let extent = self.session.model_binding().map(|b| b.extent);
        self.projects.feedback = match (import.resampled.is_empty(), extent) {
            (false, Some(extent)) => with(
                "bake-import-resampled",
                &[
                    ("count", import.imported.into()),
                    ("size", format!("{}×{}", extent.width, extent.height).into()),
                    ("name", import.resampled.join(", ").into()),
                ],
            ),
            _ => with("bake-import-done", &[("count", import.imported.into())]),
        };
    }

    /// The confirm list: file, detected map, slot, convention and resolution.
    fn bake_import_dialog(&mut self, ui: &Ui) {
        let Some(import) = self.workspace.mix.model.bake_import.as_ref() else {
            return;
        };
        if import.confirmed {
            if import.prepare.is_some() || !import.queue.is_empty() || import.current.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            }
            return;
        }
        let Some(extent) = self.session.model_binding().map(|b| b.extent) else {
            self.workspace.mix.model.bake_import = None;
            return;
        };
        let scanning = import.scan.is_some();
        let picker = !scanning && import.rows.is_empty();
        let mut rows = import.rows.clone();
        let (mut apply, mut cancel, mut pick) = (false, false, None);
        let modal = egui::Modal::new(egui::Id::unique("bake-import")).show(ui.ctx(), |ui| {
            ui.set_min_width(560.);
            ui.heading(watch("bake-import-heading"));
            ui.label(watch("bake-import-hint"));
            ui.horizontal(|ui| {
                let enabled = self.native_files.enabled;
                if ui
                    .add_enabled(enabled, egui::Button::new(watch("bake-import-pick-files")))
                    .clicked()
                {
                    pick = Some(false);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new(watch("bake-import-pick-folder")))
                    .clicked()
                {
                    pick = Some(true);
                }
            });
            if scanning {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(watch("bake-import-scanning"));
                });
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            } else if picker {
                ui.weak(watch("bake-import-empty"));
            } else {
                bake_rows_grid(ui, &mut rows, extent);
            }
            let resampled = rows
                .iter()
                .filter(|row| row.slot.is_some() && row.file.extent != Some(extent))
                .count();
            if resampled > 0 {
                ui.colored_label(
                    theme::SECONDARY,
                    with(
                        "bake-import-resample-warning",
                        &[
                            ("count", resampled.into()),
                            ("size", format!("{}×{}", extent.width, extent.height).into()),
                        ],
                    ),
                );
            }
            ui.horizontal(|ui| {
                let any = rows.iter().any(|row| row.slot.is_some());
                apply = ui
                    .add_enabled(
                        any && !self.document_busy(),
                        egui::Button::new(watch("bake-import-apply")),
                    )
                    .clicked();
                cancel = ui.button(watch("bake-import-cancel")).clicked();
            });
        });
        if let Some(import) = self.workspace.mix.model.bake_import.as_mut() {
            import.rows = rows;
        }
        if cancel || (modal.should_close() && !apply) {
            self.workspace.mix.model.bake_import = None;
        } else if apply {
            self.confirm_bake_import();
        } else if let Some(folder) = pick {
            let dialog = rfd::FileDialog::new().set_title(watch("bake-import-heading"));
            let paths = if folder {
                dialog.pick_folder().map(|path| vec![path])
            } else {
                dialog
                    .add_filter("PNG / JPEG / TGA", &["png", "jpg", "jpeg", "tga"])
                    .pick_files()
            };
            if let Some(paths) = paths {
                self.start_bake_import(paths);
            }
        }
    }

    /// Whether an ID colour can be picked: the model's ID map is imported,
    /// or the built-in bake's part colours apply.
    pub(crate) fn model_id_map_available(&self) -> bool {
        self.projects.model.is_some() && self.session.model_binding().is_some()
    }

    /// The ID map colour at `uv`: the imported map's texel, or the colour the
    /// built-in bake gives the geometry part there.
    pub(crate) fn model_id_colour_at(&self, uv: [f32; 2]) -> Option<[u8; 3]> {
        let model = self.projects.model.as_ref()?;
        let binding = self.session.model_binding()?;
        if matches!(binding.mesh_maps.id, MeshMapOrigin::Imported(_))
            && let Some(image) = &model.imports.id
        {
            let (w, h) = (image.extent.width, image.extent.height);
            let x = ((uv[0].clamp(0., 1.) * w as f32) as u32).min(w - 1);
            let y = ((uv[1].clamp(0., 1.) * h as f32) as u32).min(h - 1);
            let i = 4 * (y * w + x) as usize;
            return Some([image.rgba8[i], image.rgba8[i + 1], image.rgba8[i + 2]]);
        }
        Some(ModelGeometry::part_colour(model.geometry.part_at_uv(uv)?))
    }

    /// Finish an armed ID pick at model UV `uv`.
    pub(crate) fn model_id_pick_at(&mut self, uv: [f32; 2]) {
        match self.model_id_colour_at(uv) {
            Some(colour) => self.apply_id_pick(colour),
            None => self.messages.command = watch("color-id-no-map"),
        }
    }

    /// The armed ID pick on the 2D UV view: a click inside the UV square.
    fn model_uv_id_pick(&mut self, ui: &Ui, rect: Rect, clip: Rect) {
        if self.workspace.mix.model.id_pick.is_none() {
            return;
        }
        let (clicked, pos, escape) = ui.input(|i| {
            (
                i.pointer.primary_clicked(),
                i.pointer.interact_pos(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            self.workspace.mix.model.id_pick = None;
            return;
        }
        let Some(pos) = pos.filter(|p| rect.contains(*p) && clip.contains(*p)) else {
            return;
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if clicked {
            let uv = [
                (pos.x - rect.left()) / rect.width().max(1.),
                (pos.y - rect.top()) / rect.height().max(1.),
            ];
            self.model_id_pick_at(uv);
        }
    }

    pub(crate) fn model_uv_visible(&self) -> bool {
        self.session.view_state().mode == ViewMode::TwoD
    }

    pub(crate) fn model_paint_layer_selected(&self) -> bool {
        let Some(node) = self.session.view_state().selected_layer else {
            return false;
        };
        self.session
            .layer_document()
            .and_then(|doc| doc.layers.layer(LayerId(node.0)))
            .is_some_and(|layer| matches!(layer.kind, LayerKind::Paint { .. }))
    }

    pub(crate) fn authored_paint_id(&self, node: NodeId) -> Option<u64> {
        let layer = self
            .session
            .layer_document()?
            .layers
            .layer(LayerId(node.0))?;
        let LayerKind::Paint { strokes, .. } = &layer.kind else {
            return None;
        };
        strokes.iter().map(|s| s.stroke.id.0).max()
    }

    pub(crate) fn begin_model_paint(
        &mut self,
        tool: PaintTool,
        footprint: ProjectedFootprint,
        hide_island: bool,
    ) {
        let Some(node) = self.session.view_state().selected_layer else {
            return;
        };
        let item = self.mask_paint_target().map(|(_, id)| id);
        let erase =
            tool == PaintTool::Eraser || (tool == PaintTool::Fill && item.is_some() && hide_island);
        let values = self.inspectors.paint.values();
        if item.is_none() && !erase && values == Default::default() {
            self.messages.command = text("choose-paint-channel");
            return;
        }
        let existing = if let Some(id) = item {
            self.session
                .layer_document()
                .and_then(|doc| doc.layers.layer(LayerId(node.0)))
                .and_then(|l| l.mask.as_ref())
                .and_then(|m| m.paint_node(id))
                .and_then(|(p, _)| p.params.maximum_stroke_id())
        } else {
            self.authored_paint_id(node)
        };
        let stroke_id = self.next_stroke_id(existing);
        self.action(UiAction::Request(CommandRequest::BeginProjectedStroke {
            node,
            item,
            stroke_id,
            brush: self.inspectors.brush,
            paint: if erase || item.is_some() {
                Default::default()
            } else {
                values
            },
            erase,
            footprint: Box::new(footprint),
        }));
        if self.session.history().active_stroke == Some(stroke_id) {
            if tool == PaintTool::Fill {
                self.action(UiAction::Request(CommandRequest::CommitStroke {
                    stroke_id,
                }));
            } else {
                self.workspace.mix.model.paint_stroke = Some(stroke_id);
                self.preview.turntable = false;
            }
        }
    }

    pub(crate) fn model_paint_gestures(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        camera: Option<ProjectionCamera>,
    ) {
        if self.scripted {
            return;
        }
        if self.workspace.mix.model.id_pick.is_some() {
            // An armed Color ID pick takes the click instead of a paint tool.
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.workspace.mix.model.id_pick = None;
            } else {
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
                if response.clicked_by(egui::PointerButton::Primary)
                    && let (Some(camera), Some(pos)) = (camera, response.interact_pointer_pos())
                    && let Some(model) = &self.projects.model
                {
                    let rect = response.rect;
                    let screen = [
                        ((pos.x - rect.left()) / rect.width().max(1.)).clamp(0., 1.),
                        ((pos.y - rect.top()) / rect.height().max(1.)).clamp(0., 1.),
                    ];
                    if let Some(uv) = texelith_gpu::mesh_maps::pick_surface_uv(
                        &model.geometry.mesh,
                        camera,
                        screen,
                    ) {
                        self.model_id_pick_at(uv);
                    }
                }
            }
            return;
        }
        let tool = self.active_paint_tool();
        self.inspectors.pen.observe(ui.ctx());
        let pressure = self.inspectors.pen.pressure(&self.inspectors.brush);
        let rect = response.rect;
        let (focused, escape, pos, pressed, released, right_pressed, right_down, modifiers, delta) =
            ui.input(|i| {
                (
                    i.focused,
                    i.key_pressed(egui::Key::Escape),
                    i.pointer.interact_pos(),
                    i.pointer.primary_pressed(),
                    i.pointer.primary_released(),
                    i.pointer.button_pressed(egui::PointerButton::Secondary),
                    i.pointer.secondary_down(),
                    i.modifiers,
                    i.pointer.delta(),
                )
            });
        let active = self
            .workspace
            .mix
            .model
            .paint_stroke
            .filter(|id| self.session.history().active_stroke == Some(*id));
        self.workspace.mix.model.paint_stroke = active;
        if !focused || escape {
            if let Some(stroke_id) = active {
                self.action(UiAction::Request(CommandRequest::CancelStroke {
                    stroke_id,
                }));
            }
            self.workspace.mix.model.paint_stroke = None;
            self.workspace.mix.model.resize_brush = false;
            return;
        }
        let hover = response.hovered();
        let brush = matches!(tool, Some(PaintTool::Brush | PaintTool::Eraser));
        let long = rect.width().max(rect.height()).max(1.);
        if right_pressed {
            self.workspace.mix.model.resize_brush =
                hover && brush && active.is_none() && !modifiers.alt;
        }
        if right_down && self.workspace.mix.model.resize_brush {
            let radius = &mut self.inspectors.brush.radius;
            *radius = (*radius + delta.x / long).clamp(0.5 / long, 0.5);
        }
        if !right_down {
            self.workspace.mix.model.resize_brush = false;
        }
        let uv = pos.map(|p| {
            [
                ((p.x - rect.left()) / rect.width().max(1.)).clamp(0., 1.),
                ((p.y - rect.top()) / rect.height().max(1.)).clamp(0., 1.),
            ]
        });
        if hover
            && !modifiers.alt
            && brush
            && let Some(p) = pos
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            ui.painter().with_clip_rect(rect).circle_stroke(
                p,
                self.inspectors.brush.radius * long,
                egui::Stroke::new(1.5, theme::TEXT),
            );
        }
        if let Some(stroke_id) = active {
            if let Some(uv) = uv
                && self.inspectors.last_uv != Some(uv)
            {
                self.action(UiAction::Request(CommandRequest::AppendStroke {
                    stroke_id,
                    samples: vec![BrushSample { uv, pressure }],
                }));
                self.inspectors.last_uv = Some(uv);
            }
            if released || !self.messages.command.is_empty() {
                let message = self.messages.command.clone();
                self.action(UiAction::Request(CommandRequest::CommitStroke {
                    stroke_id,
                }));
                if !message.is_empty() {
                    self.messages.command = message;
                }
                self.workspace.mix.model.paint_stroke = None;
                self.inspectors.last_uv = None;
            }
        } else if pressed
            && hover
            && !right_down
            && !modifiers.alt
            && let (Some(tool), Some(uv), Some(camera)) = (tool, uv, camera)
        {
            response.request_focus();
            let footprint = if tool == PaintTool::Fill {
                let Some(model) = &self.projects.model else {
                    return;
                };
                let Some(island) = texelith_gpu::mesh_maps::pick_island(
                    &model.geometry.mesh,
                    &model.islands,
                    camera,
                    uv,
                ) else {
                    return;
                };
                ProjectedFootprint::Fill { island }
            } else {
                ProjectedFootprint::Stamps {
                    camera,
                    stamps: vec![BrushSample { uv, pressure }],
                    facing: self.workspace.mix.model.paint_facing,
                }
            };
            self.begin_model_paint(tool, footprint, modifiers.shift);
            if self.workspace.mix.model.paint_stroke.is_some() {
                self.inspectors.last_uv = Some(uv);
            }
        }
    }

    pub(crate) fn toggle_model_uv(&mut self) {
        self.preview.split_view = false;
        let mode = if self.model_uv_visible() {
            ViewMode::ThreeD
        } else {
            ViewMode::TwoD
        };
        self.action(UiAction::Request(CommandRequest::SetMode { mode }));
    }

    pub(crate) fn selected_model_placement(&self) -> Option<(NodeId, Placement)> {
        let node = self.session.view_state().selected_layer?;
        let document = self.session.layer_document()?;
        let layer = document.layers.layer(texelith_core::LayerId(node.0))?;
        matches!(layer.kind, LayerKind::Material { .. }).then_some((node, layer.placement))
    }

    pub(crate) fn model_projection_controls(
        &mut self,
        ui: &mut Ui,
        node: NodeId,
        placement: Placement,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        };
        ui.label(text("model-projection"));
        let is_uv = placement.projection.is_uv();
        for (uv, key) in [
            (true, "model-projection-uv"),
            (false, "model-projection-box"),
        ] {
            let mut segment = theme::segment(ui, is_uv == uv, text(key));
            if !uv {
                segment = segment.on_hover_text(text("model-projection-box-tip"));
            }
            if segment.clicked() && is_uv != uv {
                let projection = if uv {
                    Projection::Uv
                } else {
                    Projection::Box {
                        scale: 1.,
                        rotation: [0.; 3],
                        seam_softness: 0.5,
                    }
                };
                self.action(UiAction::Change {
                    address,
                    value: ParameterValue::Placement(Placement {
                        projection,
                        ..placement
                    }),
                });
            }
        }
    }

    /// Triplanar fields: scale, the three axis rotations and blend sharpness.
    /// Sharpness is shown as `1 - seam_softness`, so the stored field keeps its
    /// meaning and old projects load unchanged.
    pub(super) fn model_triplanar_properties(
        &mut self,
        ui: &mut Ui,
        node: NodeId,
        placement: Placement,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        };
        let Projection::Box {
            scale,
            rotation,
            seam_softness,
        } = placement.projection
        else {
            return;
        };
        for (i, (key, tip, mut value, range)) in [
            (
                "model-triplanar-scale",
                "model-triplanar-scale-tip",
                scale,
                0.1..=32.0,
            ),
            (
                "model-triplanar-rotation-x",
                "model-triplanar-rotation-tip",
                rotation[0],
                -180.0..=180.0,
            ),
            (
                "model-triplanar-rotation-y",
                "model-triplanar-rotation-tip",
                rotation[1],
                -180.0..=180.0,
            ),
            (
                "model-triplanar-rotation-z",
                "model-triplanar-rotation-tip",
                rotation[2],
                -180.0..=180.0,
            ),
            (
                "model-seam-softness",
                "model-seam-softness-tip",
                1.0 - seam_softness,
                0.0..=1.0,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut responses = Vec::new();
            ui.push_id((node, key), |ui| {
                crate::inspectors::rows::float_range(
                    ui,
                    &text(key),
                    &mut value,
                    range.clone(),
                    range.clone(),
                    &mut responses,
                );
            });
            if let Some(first) = responses.first() {
                first.clone().on_hover_text(text(tip));
            }
            let value = value.clamp(*range.start(), *range.end());
            let (mut scale, mut rotation, mut seam_softness) = (scale, rotation, seam_softness);
            match i {
                0 => scale = value,
                1..=3 => rotation[i - 1] = value,
                _ => seam_softness = (1.0 - value).clamp(0.0, 1.0),
            }
            let next = Placement {
                projection: Projection::Box {
                    scale,
                    rotation,
                    seam_softness,
                },
                ..placement
            };
            self.apply_parameter_responses(
                ui,
                address,
                ParameterValue::Placement(next),
                &responses,
            );
        }
    }

    pub(crate) fn paint_model_uv_wire(&mut self, ui: &Ui, rect: Rect, clip: Rect) {
        let doc = self.doc_mut();
        let Some(model) = &doc.projects.model else {
            return;
        };
        let texture = doc.workspace.mix.model.wire.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "model UV0 wire",
                model.uv_wire.clone(),
                egui::TextureOptions::LINEAR,
            )
        });
        ui.painter()
            .with_clip_rect(clip.intersect(ui.clip_rect()))
            .image(texture.id(), rect, unit_uv(), Color32::WHITE);
        // The corner inset is hidden in 2D, so this is the UV view itself.
        if self.model_uv_visible() {
            self.model_uv_id_pick(ui, rect, clip);
        }
    }

    pub(crate) fn model_uv_inset(&mut self, ui: &Ui, bounds: Rect) {
        if self.workspace.interface_hidden || self.preview.split_view || self.model_uv_visible() {
            return;
        }
        let bounds = bounds.shrink(theme::LG);
        let area = egui::Area::new(egui::Id::unique("model-uv-inset"))
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(bounds.left_bottom())
            .order(egui::Order::Foreground)
            .constrain_to(bounds);
        if bounds.height() > 230. {
            area.show(ui.ctx(), |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    let side = (bounds.width() * 0.22).clamp(64., 144.);
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
                    ui.painter().rect_filled(rect, 0., theme::BACKGROUND);
                    if let Some(cached) = self.workspace.thumbnails.get_mut(&MapKind::Albedo) {
                        let texture = cached.texture.get_or_insert_with(|| {
                            ui.ctx().load_texture(
                                "model UV0 albedo",
                                cached.image.clone(),
                                egui::TextureOptions::LINEAR,
                            )
                        });
                        ui.painter()
                            .image(texture.id(), rect, unit_uv(), Color32::WHITE);
                    }
                    self.paint_model_uv_wire(ui, rect, rect);
                    if response.on_hover_text(text("model-uv-view")).clicked() {
                        self.toggle_model_uv();
                    }
                });
            });
        }
    }
}

/// The rows of the bake import confirm list. A slot taken by one row is
/// released from the row that held it.
fn bake_rows_grid(ui: &mut Ui, rows: &mut [BakeRow], extent: texelith_core::Extent) {
    let space_label = |space: NormalSpace, file: &BakerFile| match space {
        NormalSpace::World => watch("bake-map-world-normal"),
        NormalSpace::Tangent(convention) => {
            let name = watch(convention_key(convention));
            let guessed = file.detected.is_some_and(|m| m.convention.is_none())
                && file.guessed == Some(convention);
            if guessed {
                with("bake-import-guessed", &[("name", name.into())])
            } else {
                name
            }
        }
    };
    egui::ScrollArea::vertical()
        .max_height(320.)
        .show(ui, |ui| {
            egui::Grid::new("bake-import-rows")
                .num_columns(5)
                .striped(true)
                .spacing([theme::SM, theme::XS])
                .show(ui, |ui| {
                    for key in [
                        "bake-import-file",
                        "bake-import-map",
                        "bake-import-slot",
                        "bake-import-convention",
                        "bake-import-resolution",
                    ] {
                        ui.strong(watch(key));
                    }
                    ui.end_row();
                    for index in 0..rows.len() {
                        let row = rows[index].clone();
                        ui.label(file_name(&row.file.path));
                        ui.label(row.file.detected.map_or_else(
                            || watch("bake-import-unknown"),
                            |m| watch(baker_map_key(m.map)),
                        ));
                        let mut slot = row.slot;
                        egui::ComboBox::from_id_salt(("bake-import-slot", index))
                            .width(110.)
                            .selected_text(
                                slot.map_or_else(
                                    || watch("bake-import-skip"),
                                    |s| text(slot_key(s)),
                                ),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut slot, None, watch("bake-import-skip"));
                                for choice in 0..4 {
                                    ui.selectable_value(
                                        &mut slot,
                                        Some(choice),
                                        text(slot_key(choice)),
                                    );
                                }
                            });
                        if slot != row.slot {
                            if let Some(taken) = slot {
                                for other in rows.iter_mut() {
                                    if other.slot == Some(taken) {
                                        other.slot = None;
                                    }
                                }
                            }
                            rows[index].slot = slot;
                        }
                        if slot == Some(0) {
                            let mut space = row.space;
                            egui::ComboBox::from_id_salt(("bake-import-space", index))
                                .width(150.)
                                .selected_text(space_label(space, &row.file))
                                .show_ui(ui, |ui| {
                                    for choice in [
                                        NormalSpace::Tangent(NormalConvention::OpenGl),
                                        NormalSpace::Tangent(NormalConvention::DirectX),
                                        NormalSpace::World,
                                    ] {
                                        ui.selectable_value(
                                            &mut space,
                                            choice,
                                            space_label(choice, &row.file),
                                        );
                                    }
                                });
                            rows[index].space = space;
                        } else if slot.is_none()
                            && row.file.detected.is_some_and(|m| m.map.slot().is_none())
                        {
                            ui.weak(watch("bake-import-no-slot"));
                        } else {
                            ui.label("");
                        }
                        match row.file.extent {
                            Some(size) if size != extent && slot.is_some() => {
                                ui.colored_label(
                                    theme::SECONDARY,
                                    with(
                                        "bake-import-resample",
                                        &[
                                            (
                                                "from",
                                                format!("{}×{}", size.width, size.height).into(),
                                            ),
                                            (
                                                "to",
                                                format!("{}×{}", extent.width, extent.height)
                                                    .into(),
                                            ),
                                        ],
                                    ),
                                );
                            }
                            Some(size) => {
                                ui.label(format!("{}×{}", size.width, size.height));
                            }
                            None => {
                                ui.weak("—");
                            }
                        }
                        ui.end_row();
                    }
                });
        });
}

fn unit_uv() -> Rect {
    Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.))
}

/// A bounded overlay texture keeps dense triangulations out of the per-frame egui mesh.
pub(crate) fn uv_wire(mesh: &MeshData) -> egui::ColorImage {
    const SIDE: usize = 512;
    let mut image = egui::ColorImage::filled([SIDE, SIDE], Color32::TRANSPARENT);
    for tri in mesh.indices.as_chunks::<3>().0 {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let a = mesh.vertices[a as usize].uv.map(f64::from);
            let b = mesh.vertices[b as usize].uv.map(f64::from);
            let d = [b[0] - a[0], b[1] - a[1]];
            let (mut start, mut end) = (0.0_f64, 1.0_f64);
            for axis in 0..2 {
                if d[axis] == 0. {
                    if !(0. ..=1.).contains(&a[axis]) {
                        start = 2.;
                    }
                } else {
                    let lo = -a[axis] / d[axis];
                    let hi = (1. - a[axis]) / d[axis];
                    start = start.max(lo.min(hi));
                    end = end.min(lo.max(hi));
                }
            }
            if start > end {
                continue;
            }
            let steps = ((end - start) * d[0].abs().max(d[1].abs()) * SIDE as f64)
                .ceil()
                .clamp(1., SIDE as f64) as usize;
            for i in 0..=steps {
                let t = start + (end - start) * i as f64 / steps as f64;
                let [x, y] = [a[0] + d[0] * t, a[1] + d[1] * t]
                    .map(|v| (v * (SIDE - 1) as f64).round() as usize);
                if x < SIDE && y < SIDE {
                    image.pixels[y * SIDE + x] = Color32::from_white_alpha(155);
                }
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use texelith_core::{Extent, MeshAssetRef, OpaqueLocator, SolidValues};

    fn frame(c: &mut Controls, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 600.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| c.model_status(ui, false));
                c.model_dialogs(ui);
            },
        );
        output.textures_delta.clear();
        output
    }

    fn label_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    fn click(c: &mut Controls, ctx: &egui::Context, label: &str) {
        frame(c, ctx, vec![]);
        let output = frame(c, ctx, vec![]);
        let pos = label_position(&output, label).unwrap_or_else(|| panic!("missing {label}"));
        for pressed in [true, false] {
            frame(
                c,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }

    #[test]
    fn model_preview_shape_preserves_model_and_projection_controls() {
        let ctx = egui::Context::default();
        let mut c = Controls::new_material();
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Mix,
        }));
        let mesh = OpaqueLocator("fixture.obj".into());
        let extent = Extent::new(1024, 1024).unwrap();
        c.session
            .dispatch(CommandRequest::NewModel {
                mesh: mesh.clone(),
                extent,
            })
            .unwrap();
        c.session
            .complete_model_import(
                mesh,
                extent,
                MeshAssetRef {
                    relative_path: "fixture.obj".into(),
                    content_hash: [7; 32],
                },
            )
            .unwrap();
        c.sync_adapter();
        assert_eq!(
            c.session.material_intent(),
            texelith_core::MaterialIntent::UvTexture
        );
        let binding = c.session.model_binding().unwrap().clone();
        let history = c.session.history().undo_entries;
        c.set_mix_preview_shape(Some(PreviewMesh::Plane));
        assert_eq!(*c.mix_preview_mesh(), PreviewMesh::Plane);
        assert_eq!(c.session.model_binding(), Some(&binding));
        assert_eq!(c.session.history().undo_entries, history);
        c.set_mix_preview_shape(None);
        assert!(c.viewing_bound_model());
        c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.4; 3],
                roughness: 0.5,
                metallic: 0.,
                height: 0.5,
            },
        }));
        let undo = c.session.history().undo_entries;
        click(&mut c, &ctx, &text("model-projection-box"));
        assert!(!c.selected_model_placement().unwrap().1.projection.is_uv());
        assert_eq!(c.session.history().undo_entries, undo + 1);
        c.action(UiAction::UndoShortcut);
        assert!(c.selected_model_placement().unwrap().1.projection.is_uv());
        c.toggle_model_uv();
        assert!(c.model_uv_visible());
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Export,
        }));
        assert!(c.session.model_binding().is_some());
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Generate,
        }));
        assert!(c.session.model_binding().is_none());
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Mix,
        }));
        assert!(c.session.model_binding().is_some());
    }

    #[test]
    fn model_undo_restores_the_decoded_geometry_and_replays_unbinding() {
        let root = crate::test_support::unique_temp_dir("model-history");
        let mut controls = Controls::new_material();
        let extent = Extent::new(128, 128).unwrap();
        let load = |controls: &mut Controls, name: &str, x: f32| {
            let path = root.join(name);
            std::fs::write(
                &path,
                format!("v 0 0 0\nv {x} 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n"),
            )
            .unwrap();
            let mesh = controls.locator(path);
            controls.action(UiAction::Request(CommandRequest::NewModel { mesh, extent }));
            let started = Instant::now();
            while controls.project_busy() {
                controls.poll_project_io();
                assert!(started.elapsed() < crate::test_support::POLL_TIMEOUT);
                std::thread::sleep(Duration::from_millis(2));
            }
            let binding = controls.session.model_binding().expect("linked model");
            assert_eq!(binding.mesh.relative_path, name);
            binding.mesh.content_hash
        };
        let original = load(&mut controls, "original.obj", 1.0);
        let replacement = load(&mut controls, "replacement.obj", 2.0);
        assert_ne!(original, replacement);
        controls.action(UiAction::UndoShortcut);
        assert_eq!(controls.projects.model.as_ref().unwrap().hash, original);
        controls.action(UiAction::Request(CommandRequest::Redo));
        assert_eq!(controls.projects.model.as_ref().unwrap().hash, replacement);
        controls.action(UiAction::Request(CommandRequest::SetMesh {
            mesh: texelith_core::PreviewMesh::Plane,
        }));
        assert!(controls.projects.model.is_none());
        controls.action(UiAction::UndoShortcut);
        assert_eq!(controls.projects.model.as_ref().unwrap().hash, replacement);
        controls.action(UiAction::Request(CommandRequest::Redo));
        assert!(controls.projects.model.is_none());
    }

    #[test]
    fn model_drag_commits_one_projected_stroke_and_fill_uses_the_clicked_island() {
        let root_fixture = crate::test_support::unique_temp_dir("model-paint");
        let root = root_fixture.path().to_path_buf();
        let path = root.join("quad.obj");
        std::fs::write(&path, b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n").unwrap();

        let mut c = Controls::new_material();
        let mesh = c.locator(path);
        let extent = Extent::new(800, 600).unwrap();
        c.action(UiAction::Request(CommandRequest::NewModel { mesh, extent }));
        let start = Instant::now();
        while c.projects.model.is_none() {
            c.poll_project_io();
            assert!(
                start.elapsed() < crate::test_support::POLL_TIMEOUT,
                "{}",
                c.project_feedback()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        assert!(c.paint_tool_enabled(PaintTool::Brush));
        c.select_paint_tool_shortcut(PaintTool::Brush);
        let undo = c.session.history().undo_entries;
        let ctx = egui::Context::default();
        let camera = texelith_gpu::mesh_maps::projection_camera(Default::default(), extent);
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let model_frame = |c: &mut Controls, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900., 700.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let (_, response) = ui
                        .allocate_exact_size(Vec2::new(800., 600.), egui::Sense::click_and_drag());
                    c.model_paint_gestures(ui, &response, Some(camera));
                },
            );
            output.textures_delta.clear();
        };
        let center = egui::pos2(410., 310.);
        let end = center + Vec2::new(40., 10.);
        model_frame(&mut c, vec![egui::Event::PointerMoved(center)]);
        model_frame(&mut c, vec![event(center, true)]);
        model_frame(&mut c, vec![egui::Event::PointerMoved(end)]);
        assert_eq!(c.session.history().undo_entries, undo);
        model_frame(&mut c, vec![event(end, false)]);
        assert_eq!(c.session.history().undo_entries, undo + 1);

        c.set_paint_tool(Some(PaintTool::Fill));
        model_frame(
            &mut c,
            vec![egui::Event::PointerMoved(center), event(center, true)],
        );
        model_frame(&mut c, vec![event(center, false)]);
        assert_eq!(c.session.history().undo_entries, undo + 2);
        let layer = c
            .session
            .layer_document()
            .unwrap()
            .layers
            .layers
            .last()
            .unwrap();
        let LayerKind::Paint { strokes, .. } = &layer.kind else {
            panic!("expected paint layer")
        };
        assert_eq!(strokes.len(), 2);
        let ProjectedFootprint::Stamps { stamps, .. } =
            &strokes[0].stroke.projected.as_ref().unwrap().footprint
        else {
            panic!("expected projected brush")
        };
        assert_eq!(stamps.len(), 2);
        assert_eq!(
            strokes[1].stroke.projected.as_ref().unwrap().footprint,
            ProjectedFootprint::Fill { island: 1 }
        );
        c.action(UiAction::UndoShortcut);
        assert_eq!(c.session.history().undo_entries, undo + 1);
        c.toggle_model_uv();
        c.set_paint_tool(Some(PaintTool::Brush));
        c.paint_at([0.2, 0.3], crate::inspectors::PaintPhase::Begin);
        c.paint_at([0.2, 0.3], crate::inspectors::PaintPhase::End);
        let last = c
            .session
            .layer_document()
            .unwrap()
            .layers
            .layers
            .last()
            .unwrap();
        let LayerKind::Paint { strokes, .. } = &last.kind else {
            panic!("expected paint layer");
        };
        assert!(strokes[0].stroke.projected.is_some());
        assert!(strokes[1].stroke.projected.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn model_map_chips_follow_bake_and_import_state() {
        let baked = MeshMapOrigin::Baked;
        let imported = MeshMapOrigin::Imported(MeshAssetRef {
            relative_path: "curvature.png".into(),
            content_hash: [1; 32],
        });
        let pending = ModelBakeStatus::Baking(texelith_gpu::mesh_maps::BakeProgress {
            completed: 1,
            total: 66,
            cache_hit: false,
        });
        let ready = ModelBakeStatus::Ready {
            elapsed: Duration::from_millis(410),
            cache_hit: false,
        };
        assert_eq!(map_chip(&baked, Some(&pending)).0, "·");
        assert_eq!(map_chip(&baked, Some(&ready)).0, "✓");
        assert_eq!(map_chip(&baked, Some(&ModelBakeStatus::Cancelled)).0, "·");
        assert_eq!(map_chip(&imported, Some(&pending)).0, "⬆");
        assert_eq!(map_chip(&imported, Some(&ready)).0, "⬆");
    }

    fn png(path: &std::path::Path, size: u32, rgba: impl Fn(u32, u32) -> [u8; 4]) {
        use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
        let pixels: Vec<u8> = (0..size * size)
            .flat_map(|i| rgba(i % size, i / size))
            .collect();
        let data = encode_png8(
            size,
            size,
            PngChannels::Rgba,
            PngColorIntent::Linear,
            &pixels,
        )
        .unwrap();
        std::fs::write(path, data).unwrap();
    }

    /// A quad model over the whole UV square at 64 x 64.
    fn quad_model(root: &std::path::Path) -> Controls {
        let path = root.join("quad.obj");
        std::fs::write(&path, b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n").unwrap();
        let mut c = Controls::new_material();
        c.library.default_folder = Some(root.join("library"));
        let mesh = c.locator(path);
        let extent = Extent::new(64, 64).unwrap();
        c.action(UiAction::Request(CommandRequest::NewModel { mesh, extent }));
        let start = Instant::now();
        while c.projects.model.is_none() {
            c.poll_project_io();
            assert!(start.elapsed() < crate::test_support::POLL_TIMEOUT);
            std::thread::sleep(Duration::from_millis(2));
        }
        c
    }

    fn settle_bake_import(c: &mut Controls) {
        let start = Instant::now();
        loop {
            c.poll_project_io();
            c.poll_bake_import();
            let import = c.workspace.mix.model.bake_import.as_ref();
            if import.is_none_or(|i| !i.confirmed && i.scan.is_none()) {
                return;
            }
            assert!(start.elapsed() < crate::test_support::POLL_TIMEOUT);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn baker_folder_is_matched_confirmed_and_imported_into_the_slots() {
        let fixture = crate::test_support::unique_temp_dir("bake-import");
        let root = fixture.path().to_path_buf();
        let mut c = quad_model(&root);
        let bakes = root.join("Helmet_bakes");
        std::fs::create_dir_all(&bakes).unwrap();
        // Tangent-space green-up in a DirectX-named file.
        png(&bakes.join("Helmet_normal_DX.png"), 64, |_, _| {
            [128, 255, 128, 255]
        });
        png(&bakes.join("Helmet_ambient_occlusion.png"), 32, |_, _| {
            [180, 180, 180, 255]
        });
        png(&bakes.join("Helmet_curvature.png"), 64, |_, _| {
            [200, 40, 0, 255]
        });
        png(&bakes.join("Helmet_materialID.png"), 64, |x, _| {
            if x < 32 {
                [220, 30, 30, 255]
            } else {
                [30, 30, 220, 255]
            }
        });
        png(&bakes.join("Helmet_position.png"), 64, |_, _| {
            [90, 90, 90, 255]
        });
        png(&bakes.join("Helmet_basecolor.png"), 64, |_, _| {
            [90, 60, 30, 255]
        });

        // A drop of the folder on the model opens the confirm list.
        assert!(looks_like_bake(std::slice::from_ref(&bakes)));
        assert!(c.offer_baked_mesh_maps(std::slice::from_ref(&bakes)));
        settle_bake_import(&mut c);
        let rows = c
            .workspace
            .mix
            .model
            .bake_import
            .as_ref()
            .unwrap()
            .rows
            .clone();
        let slot = |name: &str| {
            rows.iter()
                .find(|row| row.file.path.ends_with(name))
                .unwrap_or_else(|| panic!("{name}"))
        };
        assert_eq!(slot("Helmet_normal_DX.png").slot, Some(0));
        assert_eq!(
            slot("Helmet_normal_DX.png").space,
            NormalSpace::Tangent(NormalConvention::DirectX)
        );
        assert_eq!(slot("Helmet_curvature.png").slot, Some(1));
        assert_eq!(slot("Helmet_ambient_occlusion.png").slot, Some(2));
        assert_eq!(slot("Helmet_materialID.png").slot, Some(3));
        assert_eq!(slot("Helmet_position.png").slot, None);
        assert_eq!(slot("Helmet_basecolor.png").slot, None);

        // The confirm list renders every row and the resample warning.
        let ctx = egui::Context::default();
        frame(&mut c, &ctx, vec![]);
        let output = frame(&mut c, &ctx, vec![]);
        assert!(label_position(&output, "Helmet_materialID.png").is_some());
        assert!(
            label_position(
                &output,
                &with(
                    "bake-import-resample",
                    &[("from", "32×32".into()), ("to", "64×64".into())]
                )
            )
            .is_some()
        );

        c.confirm_bake_import();
        settle_bake_import(&mut c);
        assert!(c.workspace.mix.model.bake_import.is_none());
        let binding = c.session.model_binding().unwrap();
        assert!(
            binding
                .mesh_maps
                .origins()
                .iter()
                .all(|origin| matches!(origin, MeshMapOrigin::Imported(_))),
            "{}",
            c.projects.feedback
        );
        assert!(c.projects.feedback.contains("Helmet_ambient_occlusion.png"));
        let model = c.projects.model.as_ref().unwrap();
        let ao = model.imports.ao.as_ref().unwrap();
        assert_eq!(ao.extent, Extent::new(64, 64).unwrap());
        assert_eq!(&ao.rgba8[..3], &[180, 180, 180]);
        // The tangent normal now holds an object-space vector in the quad's
        // plane: DirectX green up is the bitangent's opposite.
        let normal = model.imports.normal.as_ref().unwrap();
        let center = 4 * (32 * 64 + 32);
        let vector: Vec<f32> = normal.rgba8[center..center + 3]
            .iter()
            .map(|&v| f32::from(v) / 127.5 - 1.)
            .collect();
        assert!(
            vector[2].abs() < 0.05 && vector[1].abs() > 0.95,
            "{vector:?}"
        );

        // The imported ID map is what the Color ID eyedropper reads.
        assert_eq!(c.model_id_colour_at([0.25, 0.5]), Some([220, 30, 30]));
        assert_eq!(c.model_id_colour_at([0.75, 0.5]), Some([30, 30, 220]));
    }

    #[test]
    fn color_id_pick_sets_the_item_and_add_colour_appends_a_max_item() {
        use texelith_core::{MaskComponent, MaskItemEdit, MaskItemKind, MaskOp};
        let fixture = crate::test_support::unique_temp_dir("color-id-pick");
        let mut c = quad_model(fixture.path());
        c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.8, 0.1, 0.1],
                roughness: 0.5,
                metallic: 0.,
                height: 0.5,
            },
        }));
        let node = c.session.view_state().selected_layer.unwrap();
        c.action(UiAction::Request(CommandRequest::EditMaskItem {
            node,
            edit: MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: MaskItemKind::Component {
                    source: MaskComponent::MeshId {
                        colour: [0.; 3],
                        tolerance: 0.02,
                    },
                    op: MaskOp::Normal,
                    opacity: 1.,
                },
            },
        }));
        let items = |c: &Controls| {
            c.session
                .layer_document()
                .unwrap()
                .layers
                .layer(LayerId(node.0))
                .unwrap()
                .mask
                .as_ref()
                .unwrap()
                .items
                .clone()
        };
        // Without an imported ID map the built-in part colour applies.
        let baked = ModelGeometry::part_colour(0);
        assert_eq!(c.model_id_colour_at([0.5, 0.5]), Some(baked));
        let undo = c.session.history().undo_entries;
        c.workspace.mix.model.id_pick = Some(IdPick {
            node,
            item: 1,
            add: false,
        });
        c.model_id_pick_at([0.5, 0.5]);
        assert!(
            c.workspace.mix.model.id_pick.is_none(),
            "one click per pick"
        );
        assert_eq!(c.session.history().undo_entries, undo + 1);
        let expected = baked.map(|v| f32::from(v) / 255.);
        assert!(matches!(
            &items(&c)[0].kind,
            MaskItemKind::Component {
                source: MaskComponent::MeshId { colour, tolerance },
                op: MaskOp::Normal,
                ..
            } if *colour == expected && *tolerance == 0.02
        ));

        c.workspace.mix.model.id_pick = Some(IdPick {
            node,
            item: 1,
            add: true,
        });
        c.model_id_pick_at([0.5, 0.5]);
        let stack = items(&c);
        assert_eq!(stack.len(), 2);
        assert!(matches!(
            &stack[1].kind,
            MaskItemKind::Component {
                source: MaskComponent::MeshId { colour, tolerance },
                op: MaskOp::Max,
                ..
            } if *colour == expected && *tolerance == 0.02
        ));
        // Outside every UV triangle there is no colour to take.
        assert_eq!(c.model_id_colour_at([1.5, 0.5]), None);
    }
}
