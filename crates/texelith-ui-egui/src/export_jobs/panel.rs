use super::*;
use crate::theme;
use crate::{export_jobs::*, input_locale::labels::text};
use texelith_core::{BuiltinExportPresets, ChannelSource, ExportPresetTable, SizePolicy};

#[derive(Clone, Copy)]
pub(super) enum ExportField {
    Folder,
    Name,
    Maps,
    Options,
}

impl Controls {
    pub(crate) fn show_export_overlay(
        &mut self,
        root: &mut egui::Ui,
        export: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        if !self.workspace.export_open || !self.session.has_document() {
            return;
        }
        let available = root.ctx().content_rect().size();
        let mut open = true;
        let response = egui::Window::new(crate::workspace::labels::text("workspace-export"))
            .id(egui::Id::unique(("document-export", self.active as u8)))
            .anchor(
                egui::Align2::RIGHT_TOP,
                egui::vec2(-theme::LG, theme::TITLE_BAR_HEIGHT + theme::SM),
            )
            .default_width((available.x - 2. * theme::LG).clamp(180., 465.))
            .max_height((available.y - 100.).max(100.))
            .collapsible(false)
            .open(&mut open)
            .vscroll(true)
            .show(root, |ui| export(self, ui));
        self.workspace.layout.export = response.map(|response| response.response.rect);
        self.workspace.export_open = open;
    }

    pub(crate) fn export_preset_label(&self) -> String {
        preset_name(&self.export.options.preset)
    }
    pub fn export_options(&self) -> &ExportOptions {
        &self.export.options
    }
    pub fn export_options_mut(&mut self) -> &mut ExportOptions {
        &mut self.export.options
    }
    pub fn export_status(&self) -> Option<&JobStatus> {
        self.export.status.as_ref()
    }
    pub fn export_busy(&self) -> bool {
        self.exports.busy
    }
    pub(crate) fn export_message(&mut self, error: String) {
        self.export.detail = format!(
            "Export: {error}\nDestination: {}\nName: {}\nPreset: {}\nSize: {:?}",
            self.export.options.destination.display(),
            self.export.options.material_name,
            self.export.options.preset,
            self.export.options.size,
        );
        let field = if texelith_io::export_transactions::validate_file_names(&[&self
            .export
            .options
            .material_name])
        .is_err()
        {
            ExportField::Name
        } else if self
            .workspace
            .export_maps
            .as_ref()
            .is_some_and(|maps| maps.is_empty())
        {
            ExportField::Maps
        } else if self.packing_plan().is_err() {
            ExportField::Options
        } else {
            ExportField::Folder
        };
        self.reveal_export_error(&error, field);
    }
    fn reveal_export_error(&mut self, error: &str, field: ExportField) {
        self.export.feedback = error.lines().next().unwrap_or(error).to_owned();
        if self.session.snapshot().is_some() {
            self.workspace.interface_hidden = false;
            self.workspace.inspector_open = Some(true);
            self.export.reveal_field = Some(field);
            if matches!(field, ExportField::Options) {
                self.export.packing.advanced = true;
            }
            if self.session.view_state().workspace != texelith_core::WorkspaceMode::Export {
                self.action(UiAction::Request(CommandRequest::SetWorkspace {
                    mode: texelith_core::WorkspaceMode::Export,
                }));
            }
        }
    }
    pub(crate) fn set_export_busy(&mut self, busy: bool) {
        self.session.set_export_active(busy);
        self.exports.busy = busy;
    }

    pub(crate) fn set_export_status(&mut self, status: Option<JobStatus>, busy: bool) {
        self.set_export_busy(busy);
        if status
            .as_ref()
            .is_some_and(|s| Some(s.job_id) == self.library.flatten.export_id)
        {
            return;
        }
        // An auto-export reports in the status bar, never through the reveal
        // and toast of a manual export.
        if let Some(current) = &status
            && self.watch_export_status(current)
        {
            self.export.status = status;
            return;
        }
        if let Some(failed) = &status
            && failed.stage == texelith_gpu::ExportStage::Failed
            && self
                .export
                .status
                .as_ref()
                .is_none_or(|old| old.job_id != failed.job_id || old.stage != failed.stage)
            && let Some(error) = &failed.error
        {
            self.reveal_export_error(error, ExportField::Folder);
            self.export.detail = format!(
                "Export job {}: {error}\nCaptured destination: {}\nOutput: {}",
                failed.job_id,
                failed.destination.display(),
                failed.output_name,
            );
        }
        if let Some(completed) = &status
            && completed.stage == texelith_gpu::ExportStage::Completed
            && self
                .export
                .status
                .as_ref()
                .is_none_or(|old| old.job_id != completed.job_id || old.stage != completed.stage)
        {
            self.messages.toast = Some((
                format!(
                    "{}: {}",
                    text("native-exported"),
                    completed.destination.display()
                ),
                std::time::Instant::now(),
            ));
        }
        self.export.status = status;
    }
    pub(crate) fn take_export_effects(&mut self) -> Vec<(Effect, ExportOptions)> {
        let mut exports = Vec::new();
        let mut retained = Vec::new();
        for effect in std::mem::take(&mut self.effects) {
            match effect {
                Effect::Export { .. } => exports.push((
                    effect,
                    self.exports
                        .native_options
                        .pop_front()
                        .unwrap_or_else(|| self.export.options.clone()),
                )),
                Effect::CancelExport { .. } => exports.push((effect, self.export.options.clone())),
                other => retained.push(other),
            }
        }
        self.effects = retained;
        exports
    }
    pub fn request_material_export(&mut self) -> Result<(), String> {
        let revision = self.session.document_revision();
        let result = self.capture_material_export();
        match &result {
            Ok(()) => self.remember_manual_export(crate::watch::LastExport {
                options: self.export.options.clone(),
                revision,
            }),
            Err(error) => self.export_message(error.clone()),
        }
        result
    }

    /// Queue an auto-export into the folder of `last`, the document's last
    /// manual export. Preset, maps, naming and size are the document's export
    /// settings, the ones a save stores, so the export writes the files a
    /// manual export would and leaves the saved document clean. Only this
    /// captured request may replace files, and only in that folder; the
    /// person's export fields stay as they are.
    pub(crate) fn request_auto_export(
        &mut self,
        last: &crate::watch::LastExport,
    ) -> Result<(), String> {
        // The export effect captures these options when it is dispatched.
        let destination = std::mem::replace(
            &mut self.export.options.destination,
            last.options.destination.clone(),
        );
        let replace = std::mem::replace(&mut self.export.options.replace_existing, true);
        let messages = (self.export.feedback.clone(), self.export.detail.clone());
        let result = self.capture_material_export();
        self.export.options.destination = destination;
        self.export.options.replace_existing = replace;
        (self.export.feedback, self.export.detail) = messages;
        result
    }
    fn capture_material_export(&mut self) -> Result<(), String> {
        if self.exports.busy
            || self
                .effects
                .iter()
                .any(|e| matches!(e, Effect::Export { .. }))
        {
            return Err(text("export-busy"));
        }
        self.action(UiAction::FocusLost);
        let plan = self.packing_plan()?;
        self.export.options.destination =
            super::native_files::absolute_destination(&self.export.options.destination)?;
        self.action(UiAction::Request(CommandRequest::SetExportSettings {
            settings: plan,
        }));
        if !self.messages.command.is_empty() {
            return Err(self.messages.command.clone());
        }
        self.action(UiAction::Request(CommandRequest::RequestExport {}));
        if !self.messages.command.is_empty() {
            return Err(self.messages.command.clone());
        }
        self.export.feedback.clear();
        self.export.detail.clear();
        Ok(())
    }
    pub fn cancel_material_export(&mut self) {
        if let Some(status) = &self.export.status {
            self.action(UiAction::Request(CommandRequest::CancelExport {
                job_id: status.job_id,
            }));
        }
    }
    pub(crate) fn export_palette_entries(&mut self, ui: &mut egui::Ui) {
        for (id, enabled) in [
            (
                CommandId::RequestExport,
                self.session.snapshot().is_some() && !self.exports.busy,
            ),
            (CommandId::CancelExport, self.exports.busy),
            (
                CommandId::SaveExportPreset,
                self.session.snapshot().is_some(),
            ),
        ] {
            let label = crate::input_locale::labels::command(id);
            if label
                .to_lowercase()
                .contains(&self.palette.search.to_lowercase())
                && ui.add_enabled(enabled, egui::Button::new(label)).clicked()
            {
                self.invoke(id, ActionOrigin::Palette);
                self.palette.open = false;
            }
        }
    }
    pub(crate) fn show_material_export(&mut self, ui: &mut egui::Ui) {
        ui.style_mut().animation_time = 0.;
        let reveal = self.export.reveal_field.take();
        egui::Panel::bottom("export-mode-action")
            .frame(egui::Frame::NONE)
            .resizable(false)
            .show(ui, |ui| {
                let advanced = ui.button(text("export-advanced"));
                self.workspace.layout.export_advanced = Some(advanced.rect);
                if advanced.clicked() {
                    self.export.packing.advanced = true;
                }
                if !self.export.feedback.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.export.feedback)
                        .on_hover_text(&self.export.detail);
                }
                let export = self.primary_export_button(ui, theme::PrimaryButtonStyle::Panel);
                self.workspace.layout.export_material = Some(export.rect);
                if self.exports.busy && ui.button(text("export-cancel")).clicked() {
                    self.cancel_material_export();
                }
                if let Some(status) = self.export.status.clone()
                    && status.stage == texelith_gpu::ExportStage::Completed
                {
                    let folder = ui.link(text("native-open-folder"));
                    self.workspace.layout.open_export_folder = Some(folder.rect);
                    if folder.clicked() {
                        self.open_export_folder(&status.destination);
                    }
                }
            });
        let scroll = egui::ScrollArea::vertical()
            .id_salt("export-mode-fields")
            .show(ui, |ui| self.show_export_fields(ui, reveal));
        self.workspace.layout.export_options_area = Some(scroll.inner_rect);
        if self.export.packing.advanced {
            self.show_packing_dialog(ui.ctx(), reveal);
        } else {
            self.export.packing.layout = Default::default();
        }
    }

    fn show_export_fields(&mut self, ui: &mut egui::Ui, reveal: Option<ExportField>) {
        use crate::workspace::labels::text as label;
        let previous_preset = self.export.options.preset.clone();
        egui::Grid::new("export-fields")
            .num_columns(2)
            .spacing([theme::SM, theme::XS])
            .show(ui, |ui| {
                ui.label(label("engine-preset"));
                egui::ComboBox::from_id_salt("export-preset")
                    .width((ui.available_width() - 8.).max(100.))
                    .selected_text(self.export_preset_label())
                    .show_ui(ui, |ui| {
                        for preset in BuiltinExportPresets.presets() {
                            ui.selectable_value(
                                &mut self.docs[self.active as usize].export.options.preset,
                                preset.profile.id.clone(),
                                preset_name(&preset.profile.id),
                            );
                        }
                        for preset in &self.packing_library.library.presets {
                            ui.selectable_value(
                                &mut self.docs[self.active as usize].export.options.preset,
                                preset.profile.id.clone(),
                                &preset.profile.id,
                            );
                        }
                    });
                ui.end_row();
                ui.label(label("output-folder"));
                ui.horizontal(|ui| {
                    let mut path = self
                        .export
                        .options
                        .destination
                        .to_string_lossy()
                        .into_owned();
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut path)
                            .id_salt("material-export-destination")
                            .desired_width((ui.available_width() - 38.).max(60.)),
                    );
                    self.workspace.layout.destination = Some(field.rect);
                    if matches!(reveal, Some(ExportField::Folder)) {
                        field.scroll_to_me(None);
                    }
                    if field.changed() {
                        self.export.options.destination = path.into();
                        self.export.folder_base = None;
                    }
                    if ui
                        .button("\u{2026}")
                        .on_hover_text(text("native-folder"))
                        .clicked()
                    {
                        self.browse_export_folder();
                    }
                });
                ui.end_row();
            });
        if previous_preset != self.export.options.preset {
            let selected = self.export.options.preset.clone();
            if let Err(error) = self.select_export_preset(&selected) {
                self.export_message(error);
            }
            self.workspace.export_maps = None;
        }
        self.show_export_name_and_maps(ui, reveal);
        self.show_export_size(ui);
        if self.has_trim_strips() {
            ui.checkbox(&mut self.workspace.mix.trim_export, label("trim-export"));
        }
        self.watch_controls(ui);
        if let Some(status) = self.export.status.clone() {
            ui.label(text(if status.cancel_requested && !status.terminal() {
                "export-cancelling"
            } else {
                stage_key(status.stage)
            }));
            if !status.terminal() {
                ui.label(format!(
                    "{}/{} {}",
                    status.completed_items, status.total_items, status.output_name
                ));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
    }

    fn show_export_name_and_maps(&mut self, ui: &mut egui::Ui, reveal: Option<ExportField>) {
        use crate::workspace::labels::text as label;
        ui.horizontal(|ui| {
            ui.label(label("file-name"));
            let old_name = self.export.options.material_name.clone();
            let name = ui.text_edit_singleline(&mut self.export.options.material_name);
            if matches!(reveal, Some(ExportField::Name)) {
                name.scroll_to_me(None);
            }
            if name.changed() {
                let base = self.export.folder_base.clone().unwrap_or_else(|| {
                    super::default_export_folder(&old_name)
                        .parent()
                        .unwrap()
                        .to_owned()
                });
                if self.export.options.destination == base.join(&old_name) {
                    self.export.options.destination = base.join(&self.export.options.material_name);
                }
            }
        });
        ui.add_space(theme::XS);
        let maps_header = ui.label(label("maps-to-export"));
        if matches!(reveal, Some(ExportField::Maps)) {
            maps_header.scroll_to_me(Some(egui::Align::Min));
        }
        let mut maps = self.selected_export_maps();
        let mut changed = false;
        let named_mask = self.session.snapshot().is_some_and(|snapshot| {
            snapshot
                .graph
                .material_outputs()
                .is_some_and(|outputs| outputs.contains_key(&MapKind::Mask))
        });
        egui::Grid::new("export-map-selection")
            .num_columns(3)
            .spacing([theme::SM, theme::XS])
            .show(ui, |ui| {
                for (i, map) in crate::material_ui::MAPS
                    .into_iter()
                    .chain(named_mask.then_some(MapKind::Mask))
                    .enumerate()
                {
                    let mut checked = maps.contains(&map);
                    let checkbox = ui.checkbox(
                        &mut checked,
                        crate::material_ui::labels::text(crate::material_ui::map_label(map)),
                    );
                    self.workspace
                        .layout
                        .export_channels
                        .insert(map, checkbox.rect);
                    if checkbox.changed() {
                        changed = true;
                        if checked {
                            maps.insert(map);
                        } else {
                            maps.remove(&map);
                        }
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        if changed {
            self.workspace.export_maps = Some(maps);
        }
        ui.add_space(theme::XS);
    }

    fn show_packing_dialog(&mut self, ctx: &egui::Context, reveal: Option<ExportField>) {
        let available = ctx.content_rect().size();
        let width = (available.x - 2. * theme::LG).clamp(180., 660.);
        let height = (available.y - 2. * theme::LG).clamp(180., 740.);
        let id = egui::Id::unique("customise-export-packing");
        let area = egui::Modal::default_area(id).default_size(egui::vec2(width, height));
        let modal = egui::Modal::new(id).area(area).show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.heading(text("export-advanced").trim_end_matches('…'));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(text("packing-done")).clicked() {
                        ui.close();
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(height - 50.)
                .show(ui, |ui| {
                    self.show_packing_options(ui);
                    if matches!(reveal, Some(ExportField::Options))
                        && let Some(rect) = self.workspace.layout.naming_template
                    {
                        ui.scroll_to_rect(rect, Some(egui::Align::Min));
                    }
                    self.show_packing_editor(ui);
                });
        });
        if modal.should_close() {
            self.export.packing.advanced = false;
        }
    }

    pub(crate) fn primary_export_button(
        &mut self,
        ui: &mut egui::Ui,
        style: theme::PrimaryButtonStyle,
    ) -> egui::Response {
        use crate::workspace::labels::text as label;
        let has_material = self.session.snapshot().is_some();
        let enabled = has_material && !self.exports.busy;
        let title = label("export-action");
        let export = theme::primary_button(
            ui,
            title,
            enabled,
            crate::workspace::studio::Icon::Export,
            style,
        );
        if export.clicked() {
            self.confirm_material_export();
        }
        export
    }

    fn selected_export_maps(&self) -> std::collections::BTreeSet<MapKind> {
        if let Some(maps) = &self.workspace.export_maps {
            return maps.clone();
        }
        self.packing_plan()
            .map(|plan| {
                plan.outputs
                    .iter()
                    .flat_map(|o| o.channels.iter())
                    .filter_map(|c| match c.source {
                        ChannelSource::Map(r, _) => Some(r.port.map_kind()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_else(|_| {
                crate::material_ui::MAPS
                    .into_iter()
                    .filter(|m| *m != MapKind::Edge)
                    .collect()
            })
    }
    fn show_export_size(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(text("export-size"));
            let uv = self.session.material_intent() == texelith_core::MaterialIntent::UvTexture;
            if uv {
                self.show_uv_export_size(ui);
            } else {
                let size_label = match self.export.options.size {
                    SizePolicy::Keep => text("export-source-size"),
                    SizePolicy::Resize { width, height } | SizePolicy::Pad { width, height } => {
                        format!("{width} × {height}")
                    }
                };
                egui::ComboBox::from_id_salt("export-size")
                    .width(100.0)
                    .selected_text(size_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.export.options.size,
                            SizePolicy::Keep,
                            text("export-source-size"),
                        );
                        let (width, height) = match self.export.options.size {
                            SizePolicy::Keep => (1024, 1024),
                            SizePolicy::Pad { width, height }
                            | SizePolicy::Resize { width, height } => (width, height),
                        };
                        for (policy, key) in [
                            (SizePolicy::Resize { width, height }, "packing-resize"),
                            (SizePolicy::Pad { width, height }, "packing-pad"),
                        ] {
                            ui.selectable_value(&mut self.export.options.size, policy, text(key));
                        }
                        for size in [512, 1024, 2048, 4096] {
                            ui.selectable_value(
                                &mut self.export.options.size,
                                SizePolicy::Resize {
                                    width: size,
                                    height: size,
                                },
                                format!("{size} × {size}"),
                            );
                        }
                    });
                if let SizePolicy::Resize { width, height } | SizePolicy::Pad { width, height } =
                    &mut self.export.options.size
                {
                    ui.add(egui::DragValue::new(width).range(1..=texelith_core::MAX_DIMENSION));
                    ui.label("×");
                    ui.add(egui::DragValue::new(height).range(1..=texelith_core::MAX_DIMENSION));
                }
            }
        });
    }

    fn show_packing_options(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("export-format")
                .width(110.0)
                .selected_text(text(match self.export.options.format {
                    FormatChoice::Preset => "export-preset-formats",
                    FormatChoice::FloatDisplacement => "export-float-displacement",
                }))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.export.options.format,
                        FormatChoice::Preset,
                        text("export-preset-formats"),
                    );
                    ui.selectable_value(
                        &mut self.export.options.format,
                        FormatChoice::FloatDisplacement,
                        text("export-float-displacement"),
                    );
                });
            ui.label(text("packing-template"));
            let mut template = self
                .export
                .naming
                .clone()
                .or_else(|| self.selected_packing_recipe().map(|p| p.naming.clone()))
                .unwrap_or_else(|| "T_{name}_{map}".into());
            let field = ui.add(egui::TextEdit::singleline(&mut template).desired_width(150.0));
            self.workspace.layout.naming_template = Some(field.rect);
            if field.changed() {
                self.export.naming = Some(template);
            }
        });
        ui.small(text("packing-tokens"));
        ui.small(text("export-no-overwrite"));
    }

    fn show_uv_export_size(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let graph = &snapshot.graph;
        let Ok(source) = graph.material_output_extent(graph.selected_output_ref()) else {
            return;
        };
        let choice = texelith_core::uv_export_size(source, self.export.options.size);
        let mut resize = matches!(choice, SizePolicy::Resize { .. });
        let changed = ui.checkbox(&mut resize, text("packing-resize")).changed();
        if resize {
            let mut longest = match choice {
                SizePolicy::Resize { width, height } => width.max(height),
                _ => source.width.max(source.height),
            };
            ui.label(text("export-longest-edge"));
            if ui
                .add(egui::DragValue::new(&mut longest).range(1..=texelith_core::MAX_DIMENSION))
                .changed()
                || changed
            {
                self.export.options.size =
                    texelith_core::uv_export_long_edge(source, longest).unwrap_or(SizePolicy::Keep);
            }
        } else {
            if changed {
                self.export.options.size = SizePolicy::Keep;
            }
            ui.label(format!("{} × {}", source.width, source.height));
        }
        if let SizePolicy::Resize { width, height } =
            texelith_core::uv_export_size(source, self.export.options.size)
        {
            ui.label(format!("{width} × {height}"));
        }
    }
}
fn preset_name(id: &str) -> String {
    if id == "custom-draft" {
        return text("packing-draft");
    }
    (match id {
        "unreal-v1" => "Unreal",
        "unity-urp-v1" => "Unity URP",
        "unity-hdrp-v1" => "Unity HDRP",
        "godot-v1" => "Godot",
        "blender-v1" => "Blender",
        "gltf2-v1" => "glTF 2.0",
        _ => id.strip_prefix("custom-").unwrap_or(id),
    })
    .to_owned()
}
fn stage_key(stage: texelith_gpu::ExportStage) -> &'static str {
    use texelith_gpu::ExportStage::*;
    match stage {
        Evaluating => "export-evaluating",
        Readback => "export-readback",
        Encoding => "export-encoding",
        ReadyToPublish | Publishing => "export-publishing",
        Completed => "export-completed",
        Cancelled => "export-cancelled",
        Failed => "export-failed",
    }
}
