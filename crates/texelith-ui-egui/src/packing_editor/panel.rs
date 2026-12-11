use super::*;

fn map_name(map: MapKind) -> String {
    crate::material_ui::labels::text(crate::material_ui::map_label(map))
}
fn source_name(source: PresetChannelSource) -> String {
    match source {
        PresetChannelSource::Map { map, .. } => map_name(map),
        PresetChannelSource::Constant(_) => text("packing-constant"),
    }
}
fn format_name(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Png8 => "PNG 8",
        ExportFormat::Png16 => "PNG 16",
        ExportFormat::Exr32 => "EXR 32 · Y",
        ExportFormat::Exr32Float => "EXR 32F",
        ExportFormat::Tga8 => "TGA 8",
        ExportFormat::Tiff8 => "TIFF 8",
        ExportFormat::Tiff16 => "TIFF 16",
        ExportFormat::Tiff32 => "TIFF 32F",
        ExportFormat::DdsBc5 => "DDS BC5",
    }
}

fn channel_layout(count: usize) -> String {
    match count {
        1 => text("packing-gray"),
        2 => "RG".into(),
        3 => "RGB".into(),
        4 => "RGBA".into(),
        _ => count.to_string(),
    }
}

fn mapped(map: MapKind, component: Component, transfer: Transfer) -> PresetChannelSpec {
    PresetChannelSpec {
        source: PresetChannelSource::Map {
            map,
            component,
            missing: MissingMap::Error,
        },
        invert: false,
        transfer,
    }
}

fn albedo_component(channel: &PresetChannelSpec) -> bool {
    matches!(
        channel.source,
        PresetChannelSource::Map {
            map: MapKind::Albedo,
            component: Component::R | Component::G | Component::B,
            ..
        }
    )
}

fn normal_convention_name(value: NormalConvention) -> &'static str {
    match value {
        NormalConvention::OpenGl => "OpenGL",
        NormalConvention::DirectX => "DirectX",
    }
}
fn constant() -> PresetChannelSpec {
    PresetChannelSpec {
        source: PresetChannelSource::Constant(1.0),
        invert: false,
        transfer: Transfer::Linear,
    }
}
impl Controls {
    pub(crate) fn show_packing_editor(&mut self, ui: &mut egui::Ui) {
        let Some(mut recipe) = self.selected_packing_recipe().cloned() else {
            return;
        };
        let available_maps = self
            .session
            .snapshot()
            .and_then(|snapshot| {
                Some(
                    snapshot
                        .graph
                        .material_outputs()?
                        .keys()
                        .copied()
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        let heading = ui.heading(text("packing-title"));
        if std::mem::take(&mut self.export.packing.open) {
            heading.scroll_to_me(Some(egui::Align::Min));
        }
        self.export.packing.layout.open = Some(heading.rect);
        self.export.packing.layout.channel_sources.clear();
        self.export.packing.layout.inverts.clear();
        ui.horizontal_wrapped(|ui| {
            ui.label(text("packing-output"));
            self.export.packing.selected_output = self
                .export
                .packing
                .selected_output
                .min(recipe.outputs.len().saturating_sub(1));
            egui::ComboBox::from_id_salt("packing-output")
                .selected_text(
                    export_output_naming(
                        &recipe.outputs[self.export.packing.selected_output].name,
                        "",
                    )
                    .0,
                )
                .show_ui(ui, |ui| {
                    for (index, output) in recipe.outputs.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.export.packing.selected_output,
                            index,
                            export_output_naming(&output.name, "").0,
                        );
                    }
                });
            if ui
                .add_enabled(
                    recipe.outputs.len() < 32,
                    egui::Button::new(text("packing-add")),
                )
                .clicked()
            {
                recipe.outputs.push(PresetOutput {
                    name: format!("packed{}", recipe.outputs.len() + 1),
                    format: ExportFormat::Png8,
                    channels: vec![constant(); 4],
                    quantization: Some(Default::default()),
                    import_hints: None,
                });
                self.export.packing.selected_output = recipe.outputs.len() - 1;
            }
            if ui
                .add_enabled(
                    recipe.outputs.len() > 1,
                    egui::Button::new(text("packing-remove")),
                )
                .clicked()
            {
                recipe.outputs.remove(self.export.packing.selected_output);
                self.export.packing.selected_output = 0;
            }
        });
        let previous_convention = recipe.profile.normal_convention;
        ui.horizontal_wrapped(|ui| {
            ui.label(text("packing-normal-convention"));
            egui::ComboBox::from_id_salt("packing-normal-convention")
                .selected_text(normal_convention_name(recipe.profile.normal_convention))
                .show_ui(ui, |ui| {
                    for convention in [NormalConvention::OpenGl, NormalConvention::DirectX] {
                        ui.selectable_value(
                            &mut recipe.profile.normal_convention,
                            convention,
                            normal_convention_name(convention),
                        );
                    }
                });
        });
        if previous_convention != recipe.profile.normal_convention {
            for output in &mut recipe.outputs {
                if output
                    .import_hints
                    .as_ref()
                    .is_some_and(|hints| hints.normal_map)
                {
                    output.import_hints = None;
                }
            }
        }
        let output = &mut recipe.outputs[self.export.packing.selected_output];
        let before = output.clone();
        let (map, template) = export_output_naming(&output.name, "");
        let (mut map, mut template) = (map.to_owned(), template.to_owned());
        ui.horizontal(|ui| {
            ui.label(text("export-name"));
            ui.text_edit_singleline(&mut map);
        });
        ui.horizontal(|ui| {
            ui.label(text("packing-file-template"));
            ui.add(
                egui::TextEdit::singleline(&mut template)
                    .hint_text(text("packing-inherit-template")),
            );
        });
        output.name = if template.is_empty() {
            map
        } else {
            format!("{map}|{template}")
        };
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("packing-format")
                .selected_text(format_name(output.format))
                .show_ui(ui, |ui| {
                    for format in [
                        ExportFormat::Png8,
                        ExportFormat::Png16,
                        ExportFormat::Tga8,
                        ExportFormat::Tiff8,
                        ExportFormat::Tiff16,
                        ExportFormat::Tiff32,
                        ExportFormat::Exr32Float,
                        ExportFormat::Exr32,
                        ExportFormat::DdsBc5,
                    ] {
                        ui.selectable_value(&mut output.format, format, format_name(format));
                    }
                });
            if output.format != before.format {
                match output.format {
                    ExportFormat::DdsBc5 => {
                        output.channels = [Component::R, Component::G]
                            .map(|component| mapped(MapKind::Normal, component, Transfer::Linear))
                            .to_vec();
                    }
                    ExportFormat::Exr32 => {
                        output.channels =
                            vec![mapped(MapKind::Height, Component::R, Transfer::Linear)];
                    }
                    _ if !output.format.allows_channels(output.channels.len()) => {
                        output.channels.resize(3, constant());
                    }
                    _ => {}
                }
                if !output.format.allows_srgb() {
                    for channel in &mut output.channels {
                        channel.transfer = Transfer::Linear;
                    }
                }
            }
            let mut count = output.channels.len();
            egui::ComboBox::from_id_salt("packing-count")
                .selected_text(channel_layout(count))
                .show_ui(ui, |ui| {
                    for n in (1..=4).filter(|&count| output.format.allows_channels(count)) {
                        ui.selectable_value(&mut count, n, channel_layout(n));
                    }
                });
            output.channels.resize(count, constant());
            let color = &mut output.channels[..count.min(3)];
            let srgb_allowed = output.format.allows_srgb() && color.iter().all(albedo_component);
            let mut transfer = if color
                .iter()
                .all(|channel| channel.transfer == Transfer::Linear)
            {
                Some(Transfer::Linear)
            } else if color
                .iter()
                .all(|channel| channel.transfer == Transfer::Srgb)
            {
                Some(Transfer::Srgb)
            } else {
                None
            };
            let previous = transfer;
            egui::ComboBox::from_id_salt("packing-color-space")
                .selected_text(match transfer {
                    Some(Transfer::Linear) => text("packing-linear"),
                    Some(Transfer::Srgb) => "sRGB".into(),
                    None => text("packing-per-channel"),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut transfer,
                        Some(Transfer::Linear),
                        text("packing-linear"),
                    );
                    ui.add_enabled_ui(srgb_allowed, |ui| {
                        ui.selectable_value(&mut transfer, Some(Transfer::Srgb), "sRGB");
                    });
                })
                .response
                .on_hover_text(text("packing-color-space"));
            if transfer != previous
                && let Some(transfer) = transfer
            {
                color
                    .iter_mut()
                    .for_each(|channel| channel.transfer = transfer);
            }
        });
        ui.separator();
        ui.small(text("packing-channel-help"));
        for (index, channel) in output.channels.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(["R", "G", "B", "A"][index]);
                    let response = egui::ComboBox::from_id_salt("source").width(115.0).selected_text(source_name(channel.source)).show_ui(ui, |ui| {
                        for &map in &available_maps {
                            if ui.selectable_label(matches!(channel.source, PresetChannelSource::Map { map: selected, .. } if selected == map), map_name(map)).clicked() {
                                channel.source = PresetChannelSource::Map { map, component: Component::R, missing: MissingMap::Error };
                            }
                        }
                        if ui.selectable_label(matches!(channel.source, PresetChannelSource::Constant(_)), text("packing-constant")).clicked() { channel.source = PresetChannelSource::Constant(1.0); }
                    }).response;
                    self.export.packing.layout.channel_sources.push(response.rect);
                    match &mut channel.source {
                        PresetChannelSource::Constant(value) => { ui.add(egui::DragValue::new(value).range(0.0..=1.0).speed(0.01)); }
                        PresetChannelSource::Map { map, component, .. } => {
                            egui::ComboBox::from_id_salt("component").width(45.0).selected_text(format!("{component:?}")).show_ui(ui, |ui| {
                                for c in [Component::R, Component::G, Component::B, Component::A] {
                                    if (matches!(map, MapKind::Albedo | MapKind::Normal) && c != Component::A) || c == Component::R {
                                        ui.selectable_value(component, c, format!("{c:?}"));
                                    }
                                }
                            });
                        }
                    }
                    let response = ui.checkbox(&mut channel.invert, text("packing-invert"));
                    self.export.packing.layout.inverts.push(response.rect);
                    let srgb_allowed = output.format.allows_srgb() && index < 3 && albedo_component(channel);
                    if !srgb_allowed {
                        channel.transfer = Transfer::Linear;
                    }
                    egui::ComboBox::from_id_salt("transfer").width(70.0).selected_text(match channel.transfer { Transfer::Linear => text("packing-linear"), Transfer::Srgb => "sRGB".into() }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut channel.transfer, Transfer::Linear, text("packing-linear"));
                        ui.add_enabled_ui(srgb_allowed, |ui| {
                            ui.selectable_value(&mut channel.transfer, Transfer::Srgb, "sRGB");
                        });
                    });
                });
            });
        }
        if output.format != before.format || output.channels != before.channels {
            output.import_hints = None;
            if !output.format.allows_integer_quantization() {
                output.quantization = None;
            }
        }
        ui.separator();
        // Inspect a built-in recipe without turning it into a custom preset until edited.
        if self
            .selected_packing_recipe()
            .is_some_and(|original| original != &recipe)
        {
            let selected = self.export.packing.selected_output;
            if let Err(error) = self.open_packing_editor() {
                self.export.packing.feedback = error;
                return;
            }
            if let Some(draft) = self.export.packing.draft.as_mut() {
                draft.outputs = recipe.outputs;
                draft.profile.normal_convention = recipe.profile.normal_convention;
            }
            self.workspace.export_maps = None;
            self.export.packing.selected_output = selected;
            self.export.packing.open = false;
        }
        let validation = self.packing_plan();
        match &validation {
            Ok(plan) => {
                if plan
                    .outputs
                    .iter()
                    .any(|o| !o.semantics().warnings.is_empty())
                {
                    ui.colored_label(ui.visuals().warn_fg_color, text("packing-mixed-transfer"));
                }
                ui.strong(text("packing-preview"));
                if let Ok(names) = names(plan, &self.export.options.material_name) {
                    for name in names {
                        ui.monospace(name);
                    }
                    ui.monospace("assignment.json");
                }
            }
            Err(error) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("{}: {error}", text("packing-invalid")),
                );
            }
        }
        ui.separator();
        let (save, reload) = ui
            .horizontal_wrapped(|ui| {
                ui.label(text("packing-preset-name"));
                let name = ui.add(
                    egui::TextEdit::singleline(&mut self.export.packing.save_name)
                        .desired_width(150.0),
                );
                if self.export.packing.focus_name {
                    name.request_focus();
                    name.scroll_to_me(None);
                    self.export.packing.focus_name = false;
                }
                let response = ui.add_enabled(
                    validation.is_ok()
                        && !self.packing_library.busy
                        && !self.packing_library.load_failed,
                    egui::Button::new(text("packing-save")),
                );
                self.export.packing.layout.save = Some(response.rect);
                let save = response.clicked();
                let reload = ui
                    .add_enabled(
                        !self.packing_library.busy,
                        egui::Button::new(text("packing-reload")),
                    )
                    .clicked();
                if self.packing_library.busy {
                    ui.spinner();
                }
                (save, reload)
            })
            .inner;
        if !self.export.packing.feedback.is_empty() {
            ui.label(&self.export.packing.feedback);
        }

        if save && let Err(error) = self.save_packing_preset(&self.export.packing.save_name.clone())
        {
            self.export.packing.feedback = error;
        }
        if reload && let Err(error) = self.reload_packing_presets() {
            self.export.packing.feedback = error;
        }
        self.show_preset_sharing(ui, validation.is_ok());
    }

    fn show_preset_sharing(&mut self, ui: &mut egui::Ui, valid: bool) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(valid, egui::Button::new(text("packing-copy-json")))
                .clicked()
            {
                match self.share_packing_preset() {
                    Ok(json) => {
                        ui.ctx().copy_text(json);
                        self.export.packing.feedback = text("packing-json-copied");
                    }
                    Err(error) => self.export.packing.feedback = error,
                }
            }
            if ui.button(text("packing-paste-json")).clicked() {
                self.export.packing.import_json = Some(String::new());
            }
        });
        let busy = self.packing_library.busy;
        let Some(json) = &mut self.export.packing.import_json else {
            return;
        };
        ui.add(
            egui::TextEdit::multiline(json)
                .desired_rows(4)
                .hint_text(text("packing-paste-json")),
        );
        let (import, cancel) = ui
            .horizontal(|ui| {
                let import = ui
                    .add_enabled(
                        !busy && !json.is_empty(),
                        egui::Button::new(text("packing-import-json")),
                    )
                    .clicked();
                (import, ui.button(text("export-cancel")).clicked())
            })
            .inner;
        if cancel {
            self.export.packing.import_json = None;
        } else if import {
            let json = self.export.packing.import_json.take().unwrap();
            if let Err(error) = self.import_shared_preset(&json) {
                self.export.packing.feedback = error;
                self.export.packing.import_json = Some(json);
            }
        }
    }
}
