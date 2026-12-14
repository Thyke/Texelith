//! Property panels for procedural, project, photo and solid sources.
use super::*;

impl Controls {
    /// The source project of a baked set: its name, and "Update" when the
    /// project changed since the bake, or a note when it cannot be found
    /// (the layer keeps working from its cached maps either way).
    pub(super) fn project_source_properties(&mut self, ui: &mut egui::Ui, node: NodeId) {
        let Some(name) = self.layer_source_name(node) else {
            return;
        };
        let state = self.layer_source_state(node);
        if self
            .layer_provenance(node)
            .is_some_and(|p| p.flattened_from.is_some())
        {
            ui.label(name);
            return;
        }
        let updating =
            self.library.running.as_ref().is_some_and(|(job, _)| {
                job.purpose == crate::library::BakePurpose::Update { node }
            }) || self
                .library
                .queue
                .iter()
                .any(|job| job.purpose == crate::library::BakePurpose::Update { node });
        let mut args = FluentArgs::new();
        args.set("name", name);
        let text = labels::format("library-source-project", Some(&args));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if updating {
                    ui.spinner();
                } else if state == Some(crate::library::SourceState::Changed) {
                    let update = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(label("library-update"))
                                    .color(theme::ON_ACCENT),
                            )
                            .fill(theme::ACCENT),
                        )
                        .on_hover_text(label("library-update-tip"));
                    self.workspace.layout.update_from_project = Some(update.rect);
                    if update.clicked() {
                        self.update_layer_from_project(node);
                    }
                }
                ui.add_sized(
                    [ui.available_width(), theme::XL],
                    egui::Label::new(&text).truncate().halign(egui::Align::Min),
                )
                .on_hover_text(&text);
            });
        });
        if state == Some(crate::library::SourceState::Missing) {
            ui.colored_label(ui.visuals().warn_fg_color, label("library-source-missing"));
        }
    }

    pub(super) fn noise_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        mut v: texelith_core::NoiseSurface,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::NoiseSurface,
        };
        let mut responses = Vec::new();
        ui.horizontal(|ui| {
            for (kind, key) in mix::NOISES {
                responses.push(ui.selectable_value(&mut v.kind, kind, label(key)));
            }
        });
        rows::uint(
            ui,
            &label("mask-noise-scale"),
            &mut v.scale,
            1..=64,
            &mut responses,
        );
        rows::uint(
            ui,
            &label("mask-octaves"),
            &mut v.octaves,
            1..=8,
            &mut responses,
        );
        ui.horizontal(|ui| {
            ui.label(label("mask-seed"));
            responses.push(rows::numeric(ui, egui::DragValue::new(&mut v.seed)));
            if ui.small_button(label("mask-new-seed")).clicked() {
                v.seed = v.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                self.action(UiAction::Change {
                    address,
                    value: ParameterValue::Noise(v),
                });
            }
        });
        for (key, value, max) in [
            ("channel-contrast", &mut v.contrast, 2.),
            ("noise-height-amount", &mut v.height_amount, 1.),
            ("noise-roughness-a", &mut v.roughness_a, 1.),
            ("noise-roughness-b", &mut v.roughness_b, 1.),
            ("noise-metallic-a", &mut v.metallic_a, 1.),
            ("noise-metallic-b", &mut v.metallic_b, 1.),
        ] {
            rows::float(ui, &label(key), value, 0.0..=max, &mut responses);
        }
        self.apply_parameter_responses(ui, address, ParameterValue::Noise(v), &responses);
        for (key, end) in [("noise-colour-a", false), ("noise-colour-b", true)] {
            let response = ui
                .horizontal(|ui| {
                    ui.label(label(key));
                    ui.push_id((node, key), |ui| {
                        crate::workspace::color_picker::swatch(
                            ui,
                            if end {
                                &mut v.colour_b
                            } else {
                                &mut v.colour_a
                            },
                        )
                    })
                    .inner
                })
                .inner;
            self.apply_picker_response(ui, address, ParameterValue::Noise(v), response);
        }
    }

    pub(super) fn liquid_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        mut v: texelith_core::LiquidSurface,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LiquidSurface,
        };
        let tint = ui
            .horizontal(|ui| {
                ui.label(label("channel-tint"));
                ui.push_id((node, "liquid-tint"), |ui| {
                    crate::workspace::color_picker::swatch(ui, &mut v.colour)
                })
                .inner
            })
            .inner;
        self.apply_picker_response(ui, address, ParameterValue::Liquid(v), tint);
        let mut responses = Vec::new();
        for (key, value, max) in [
            ("liquid-level", &mut v.level, 1.),
            ("liquid-edge-softness", &mut v.edge_softness, 0.2),
            ("liquid-depth-darkening", &mut v.depth_darkening, 1.),
            ("material-solid-roughness", &mut v.roughness, 1.),
        ] {
            rows::float(ui, &label(key), value, 0.0..=max, &mut responses);
        }
        self.apply_parameter_responses(ui, address, ParameterValue::Liquid(v), &responses);
    }

    pub(super) fn solid_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        values: SolidValues,
    ) {
        let base = self
            .session
            .layer_document()
            .and_then(|doc| doc.base_solid())
            .is_some_and(|(id, _)| id == node);
        let mut color = values.albedo;
        let address = |parameter| ParameterAddress { node, parameter };
        ui.push_id((node, "solid-color"), |ui| {
            ui.horizontal(|ui| {
                ui.label(label("paint-color"));
                crate::workspace::color_picker::swatch(ui, &mut color);
            });
        });
        if base && color != values.albedo {
            self.action(UiAction::Request(CommandRequest::SetBaseSolid {
                values: SolidValues {
                    albedo: color,
                    ..values
                },
                gesture: None,
            }));
        } else if color != values.albedo {
            self.action(UiAction::Change {
                address: address(ParameterId::SolidAlbedo),
                value: ParameterValue::Color(color),
            });
        }
        for (parameter, key, value) in [
            (
                ParameterId::SolidRoughness,
                "material-solid-roughness",
                values.roughness,
            ),
            (
                ParameterId::SolidMetallic,
                "material-solid-metallic",
                values.metallic,
            ),
            (
                ParameterId::SolidHeight,
                "material-solid-height",
                values.height,
            ),
        ] {
            if base {
                let mut next = values;
                let field = match parameter {
                    ParameterId::SolidRoughness => &mut next.roughness,
                    ParameterId::SolidMetallic => &mut next.metallic,
                    _ => &mut next.height,
                };
                let mut responses = Vec::new();
                ui.push_id(key, |ui| {
                    rows::float(ui, &label(key), field, 0.0..=1.0, &mut responses)
                });
                self.apply_parameter_responses(
                    ui,
                    address(ParameterId::BaseSolid),
                    ParameterValue::Solid(next),
                    &responses,
                );
            } else {
                self.layer_slider(ui, address(parameter), key, value, 0.0..=1.0);
            }
        }
    }

    pub(super) fn source_filename(&self, image: &SourceDescriptor) -> String {
        self.project_source_path(image)
            .and_then(std::path::Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| label("layer-photo-unknown"))
    }

    pub(super) fn layer_photo_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        kind: LayerPhotoKind,
        image: &SourceDescriptor,
    ) {
        theme::separator(ui);
        let filename = self.source_filename(image);
        let mut args = FluentArgs::new();
        args.set("filename", filename);
        let image_label = labels::format(
            match kind {
                LayerPhotoKind::Decal => "decal-image",
                LayerPhotoKind::Material => "material-source-file",
            },
            Some(&args),
        );
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let response = ui.button(label("layer-photo-replace"));
                #[cfg(test)]
                {
                    self.workspace.layout.replace_layer_photo = Some(response.rect);
                }
                if response.clicked() {
                    self.browse_layer_photo(kind, Some(node));
                }
                ui.add_sized(
                    [ui.available_width(), theme::XL],
                    egui::Label::new(&image_label)
                        .truncate()
                        .halign(egui::Align::Min),
                )
                .on_hover_text(image_label);
            });
        });
    }
}
