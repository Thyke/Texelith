//! Property panels for the selected layer: placement, maps and channels.
use super::*;

pub(super) fn placement_fields(
    ui: &mut egui::Ui,
    placement: Placement,
    mut apply: impl FnMut(&egui::Ui, &'static str, Placement, &[egui::Response]),
) {
    let link = ui.make_persistent_id("link-uv-scale");
    let mut linked = ui
        .data(|d| d.get_temp::<bool>(link))
        .unwrap_or(placement.scale[0] == placement.scale[1]);
    if ui.checkbox(&mut linked, label("placement-link")).changed() {
        ui.data_mut(|d| d.insert_temp(link, linked));
    }
    for (i, (key, mut value, range, slider)) in [
        (
            "placement-scale-x",
            placement.scale[0],
            0.1..=32.,
            0.1..=32.,
        ),
        (
            "placement-scale-y",
            placement.scale[1],
            0.1..=32.,
            0.1..=32.,
        ),
        (
            "placement-offset-x",
            placement.offset[0],
            f32::MIN..=f32::MAX,
            -1.0..=1.0,
        ),
        (
            "placement-offset-y",
            placement.offset[1],
            f32::MIN..=f32::MAX,
            -1.0..=1.0,
        ),
        (
            "placement-rotation",
            placement.rotation,
            -180.0..=180.0,
            -180.0..=180.0,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut responses = Vec::new();
        ui.push_id(key, |ui| {
            rows::float_range(ui, &label(key), &mut value, range, slider, &mut responses)
        });
        let mut next = placement;
        match i {
            0 | 1 if linked => next.scale = [value; 2],
            0 | 1 => next.scale[i] = value,
            2 | 3 => next.offset[i - 2] = value,
            _ => next.rotation = value,
        }
        apply(ui, key, next, &responses);
    }
}

impl Controls {
    pub(super) fn layer_slider(
        &mut self,
        ui: &mut egui::Ui,
        address: ParameterAddress,
        key: &str,
        mut value: f32,
        range: std::ops::RangeInclusive<f32>,
    ) {
        let mut responses = Vec::new();
        ui.push_id((address.node, key), |ui| {
            let draw = if address.parameter == ParameterId::BlurUnderlying {
                rows::float_wide_label
            } else {
                rows::float
            };
            draw(ui, &label(key), &mut value, range.clone(), &mut responses);
        });
        value = value.clamp(*range.start(), *range.end());
        #[cfg(test)]
        if matches!(
            address.parameter,
            ParameterId::HeightOffset
                | ParameterId::HeightSoftness
                | ParameterId::HeightWrap
                | ParameterId::PreserveDetails
        ) {
            self.workspace
                .layout
                .height_slider_enabled
                .push(responses.iter().all(egui::Response::enabled));
        }
        self.apply_parameter_responses(ui, address, ParameterValue::Float(value), &responses);
    }

    pub(super) fn material_layer_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        material: MaterialLayer,
        base: bool,
    ) {
        if !base {
            self.adjust_properties(ui, node);
            self.blend_properties(ui, node, &material);
        }
        self.material_source_properties(ui, node, &material.source);
        if !matches!(material.source, MaterialPropertiesSource::Liquid(_)) {
            egui::CollapsingHeader::new(label("height-frequency"))
                .id_salt((node, "height-frequency"))
                .show(ui, |ui| {
                    for (parameter, key, value, range) in [
                        (
                            ParameterId::HeightFrequencyRadius,
                            "height-frequency-radius",
                            material.frequency_radius,
                            0.0..=128.0,
                        ),
                        (
                            ParameterId::HeightFrequencyLow,
                            "height-frequency-low",
                            material.frequency_low,
                            0.0..=2.0,
                        ),
                        (
                            ParameterId::HeightFrequencyHigh,
                            "height-frequency-high",
                            material.frequency_high,
                            0.0..=2.0,
                        ),
                    ] {
                        self.layer_slider(
                            ui,
                            ParameterAddress { node, parameter },
                            key,
                            value,
                            range,
                        );
                    }
                });
        }
        self.channel_properties(ui, node, &material, base);
        if !matches!(material.source, MaterialPropertiesSource::Solid(_))
            || matches!(material.placement.mode, PlacementMode::Strip(_))
        {
            let triplanar = self.model_preview_active() && !material.placement.projection.is_uv();
            // UV: mode, scale link, five transform fields and reset. Triplanar
            // ignores the UV transform: scale, three rotations and sharpness.
            let count = if triplanar { 5 } else { 8 };
            let section = egui::CollapsingHeader::new(format!("{} ({count})", label("placement")))
                .id_salt((node, "placement"))
                .show(ui, |ui| {
                    if triplanar {
                        self.model_triplanar_properties(ui, node, material.placement);
                    } else {
                        self.placement_properties(ui, node, material.placement);
                    }
                });
            self.workspace.layout.property_sections[1] = Some((
                section.header_response.rect,
                section.body_returned.is_some(),
            ));
        }
    }

    fn material_source_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        source: &MaterialPropertiesSource,
    ) {
        match source {
            MaterialPropertiesSource::Photo(photo) => {
                self.layer_photo_properties(ui, node, LayerPhotoKind::Material, photo)
            }
            MaterialPropertiesSource::Set(maps) => {
                let name = self.layer_source_name(node).unwrap_or_else(|| {
                    maps.albedo
                        .as_ref()
                        .map(|source| self.source_filename(source))
                        .unwrap_or_else(|| label(source.label()))
                });
                let mut args = FluentArgs::new();
                args.set("filename", name);
                let title = format!(
                    "{} · {}",
                    labels::format("material-source-file", Some(&args)),
                    label("layer-photo-replace")
                );
                let max_width =
                    (ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x)
                        .max(1.);
                let title_run = egui::WidgetText::from(&title).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Truncate),
                    max_width,
                    egui::TextStyle::Button,
                );
                let section = egui::CollapsingHeader::new(title_run)
                    .id_salt((node, "source"))
                    .show(ui, |ui| self.material_map_properties(ui, node, maps));
                self.workspace.layout.property_sections[4] = Some((
                    section.header_response.on_hover_text(title).rect,
                    section.body_returned.is_some(),
                ));
            }
            _ => {
                let section = egui::CollapsingHeader::new(label(source.label()))
                    .id_salt((node, "source"))
                    .show(ui, |ui| match source {
                        MaterialPropertiesSource::Solid(values) => {
                            self.solid_properties(ui, node, *values)
                        }
                        MaterialPropertiesSource::Noise(values) => {
                            self.noise_properties(ui, node, *values)
                        }
                        MaterialPropertiesSource::Liquid(values) => {
                            self.liquid_properties(ui, node, *values)
                        }
                        _ => {}
                    });
                self.workspace.layout.property_sections[4] = Some((
                    section.header_response.rect,
                    section.body_returned.is_some(),
                ));
            }
        }
    }

    fn channel_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        material: &MaterialLayer,
        base: bool,
    ) {
        let channels = material.channels;
        let opacity = matches!(&material.source, MaterialPropertiesSource::Set(maps) if maps.opacity.is_some());
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerChannels,
        };
        let section =
            egui::CollapsingHeader::new(format!(
                "{} ({}/{})",
                label("layer-channels"),
                channels.enabled.iter().filter(|&&enabled| enabled).count()
                    + usize::from(opacity && channels.opacity_enabled),
                channels.enabled.len() + usize::from(opacity),
            ))
            .id_salt("mix-channels")
            .open(ui.data_mut(|d| {
                d.remove_temp::<bool>(egui::Id::unique((node, "open-channel-section")))
            }));
        let section = section.show(ui, |ui| {
            for port in [
                OutputPort::Albedo,
                OutputPort::Metallic,
                OutputPort::Roughness,
                OutputPort::Height,
                OutputPort::Normal,
                OutputPort::Ao,
            ] {
                let i = LayerChannels::CHANNELS
                    .iter()
                    .position(|&channel| channel == port)
                    .unwrap();
                let name = match port {
                    OutputPort::Normal => label("channel-normal"),
                    OutputPort::Ao => label("channel-ao"),
                    _ => material_ui::labels::text(material_ui::map_label(port.map_kind())),
                };
                let id = ui.make_persistent_id((node, i, "channel-row"));
                let mut next = channels;
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    false,
                )
                .show_header(ui, |ui| {
                    let check = studio::small_button(ui, Icon::Eye, &name, next.enabled[i]);
                    #[cfg(test)]
                    {
                        self.workspace.layout.channel_enable[i] = Some(check.rect);
                    }
                    if check.clicked() {
                        next.enabled[i] = !next.enabled[i];
                        self.action(UiAction::Change {
                            address,
                            value: ParameterValue::LayerChannels(next),
                        });
                    }
                    if port == OutputPort::Height {
                        check.on_hover_text(label("channel-height-tip"));
                    }
                    let gray =
                        |value: f32| egui::Color32::from_gray((value.clamp(0.0, 1.0) * 255.) as u8);
                    let rgb =
                        |[r, g, b]: [f32; 3]| egui::Color32::from(egui::Rgba::from_rgb(r, g, b));
                    let solid = match material.source {
                        MaterialPropertiesSource::Solid(values) => values,
                        _ => SolidValues::default(),
                    };
                    let (swatch, dot) = match port {
                        OutputPort::Albedo => (rgb(solid.albedo), rgb(next.albedo.tint)),
                        OutputPort::Metallic => (gray(solid.metallic), gray(next.metallic[1])),
                        OutputPort::Roughness => (gray(solid.roughness), gray(next.roughness[1])),
                        OutputPort::Height => {
                            (gray(solid.height), gray(next.height_contrast * 0.5))
                        }
                        OutputPort::Normal => (
                            crate::workspace::neutral_preview(MapKind::Normal),
                            gray(next.normal_strength * 0.5),
                        ),
                        OutputPort::Ao => (
                            crate::workspace::neutral_preview(MapKind::Ao),
                            gray(next.ao_strength),
                        ),
                        _ => unreachable!("layer channel"),
                    };
                    channel_swatch(ui, swatch);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(8.), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4., dot);
                    // The mix base always covers, so it has no blend modes.
                    if base || port == OutputPort::Ao {
                        ui.add(egui::Label::new(name).truncate());
                        return;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let salt = (node, i, "channel-mode");
                        let width = Some(92.);
                        let (response, change) = match port {
                            OutputPort::Albedo => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    material.blend,
                                    &LayerBlend::ALL,
                                    colour_keys,
                                    width,
                                );
                                (
                                    response,
                                    picked.map(|blend| UiAction::Change {
                                        address: ParameterAddress {
                                            node,
                                            parameter: ParameterId::LayerBlend,
                                        },
                                        value: ParameterValue::LayerBlend(blend),
                                    }),
                                )
                            }
                            OutputPort::Height => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    channels.height_mode,
                                    &HeightBlendMode::ALL,
                                    height_keys,
                                    width,
                                );
                                let value = picked.map(|height_mode| LayerChannels {
                                    height_mode,
                                    ..channels
                                });
                                (response, value.map(|v| (address, v)).map(change))
                            }
                            OutputPort::Normal => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    channels.normal_mode,
                                    &NormalBlendMode::ALL,
                                    normal_keys,
                                    width,
                                );
                                let value = picked.map(|normal_mode| LayerChannels {
                                    normal_mode,
                                    ..channels
                                });
                                (response, value.map(|v| (address, v)).map(change))
                            }
                            _ => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    channels.surface_mode,
                                    &SurfaceBlendMode::ALL,
                                    surface_keys,
                                    width,
                                );
                                let response =
                                    response.on_hover_text(label("blend-surface-shared"));
                                let value = picked.map(|surface_mode| LayerChannels {
                                    surface_mode,
                                    ..channels
                                });
                                (response, value.map(|v| (address, v)).map(change))
                            }
                        };
                        let response = response.on_hover_text(label("blend-channel-mode"));
                        #[cfg(any(test, feature = "harness"))]
                        {
                            self.workspace.layout.channel_modes[i] = Some(response.rect);
                        }
                        #[cfg(any(test, feature = "harness"))]
                        {
                            self.workspace.layout.blend_mode_ids[i] = Some(response.id);
                        }
                        #[cfg(not(any(test, feature = "harness")))]
                        let _ = response;
                        if let Some(action) = change {
                            self.action(action);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(name).truncate());
                        });
                    });
                })
                .body(|ui| {
                    ui.add_enabled_ui(next.enabled[i], |ui| {
                        // Each response carries the full typed value so the standard
                        // parameter gesture commits all intermediate slider changes once.
                        let slider =
                            |ui: &mut egui::Ui,
                             key: &str,
                             value: &mut f32,
                             range: std::ops::RangeInclusive<f32>| {
                                let mut responses = Vec::new();
                                ui.push_id(key, |ui| {
                                    rows::float_range(
                                        ui,
                                        &label(key),
                                        value,
                                        range.clone(),
                                        range,
                                        &mut responses,
                                    )
                                });
                                responses
                            };
                        let mut fields = Vec::new();
                        match port {
                            OutputPort::Albedo => {
                                let a = &mut next.albedo;
                                let tint = ui
                                    .horizontal(|ui| {
                                        ui.label(label("channel-tint"));
                                        ui.push_id((node, "albedo-tint"), |ui| {
                                            crate::workspace::color_picker::swatch(ui, &mut a.tint)
                                        })
                                        .inner
                                    })
                                    .inner;
                                let tint_value = ParameterValue::LayerChannels(LayerChannels {
                                    albedo: *a,
                                    ..channels
                                });
                                self.apply_picker_response(ui, address, tint_value, tint);
                                fields.push(slider(
                                    ui,
                                    "channel-brightness",
                                    &mut a.brightness,
                                    -1.0..=1.0,
                                ));
                                fields.push(slider(
                                    ui,
                                    "channel-contrast",
                                    &mut a.contrast,
                                    0.0..=2.0,
                                ));
                                fields.push(slider(
                                    ui,
                                    "channel-saturation",
                                    &mut a.saturation,
                                    0.0..=2.0,
                                ));
                                fields.push(slider(ui, "channel-hue", &mut a.hue, -180.0..=180.0));
                            }
                            OutputPort::Height => fields.push(slider(
                                ui,
                                "channel-contrast",
                                &mut next.height_contrast,
                                0.0..=2.0,
                            )),
                            OutputPort::Roughness | OutputPort::Metallic => {
                                let [lo, hi] = if port == OutputPort::Roughness {
                                    &mut next.roughness
                                } else {
                                    &mut next.metallic
                                };
                                fields.push(slider(ui, "channel-min", lo, 0.0..=*hi));
                                fields.push(slider(ui, "channel-max", hi, *lo..=1.0));
                                if port == OutputPort::Roughness {
                                    fields.push(vec![ui.checkbox(
                                        &mut next.invert_roughness,
                                        label("channel-invert"),
                                    )]);
                                }
                            }
                            OutputPort::Normal => fields.push(slider(
                                ui,
                                "channel-strength",
                                &mut next.normal_strength,
                                0.0..=2.0,
                            )),
                            OutputPort::Ao => fields.push(slider(
                                ui,
                                "channel-strength",
                                &mut next.ao_strength,
                                0.0..=1.0,
                            )),
                            _ => unreachable!("layer channel"),
                        }
                        for responses in fields {
                            self.apply_parameter_responses(
                                ui,
                                address,
                                ParameterValue::LayerChannels(next),
                                &responses,
                            );
                        }
                    });
                    if ui.small_button(label("channel-reset")).clicked() {
                        next.enabled[i] = true;
                        match port {
                            OutputPort::Albedo => next.albedo = Default::default(),
                            OutputPort::Height => next.height_contrast = 1.,
                            OutputPort::Roughness => {
                                next.roughness = [0., 1.];
                                next.invert_roughness = false;
                            }
                            OutputPort::Metallic => next.metallic = [0., 1.],
                            OutputPort::Normal => next.normal_strength = 1.,
                            OutputPort::Ao => next.ao_strength = 1.,
                            _ => unreachable!("layer channel"),
                        }
                        self.action(UiAction::Change {
                            address,
                            value: ParameterValue::LayerChannels(next),
                        });
                    }
                });
            }
            if opacity {
                ui.horizontal(|ui| {
                    let name = label("opacity");
                    if studio::small_button(ui, Icon::Eye, &name, channels.opacity_enabled)
                        .clicked()
                    {
                        self.action(UiAction::Change {
                            address,
                            value: ParameterValue::LayerChannels(LayerChannels {
                                opacity_enabled: !channels.opacity_enabled,
                                ..channels
                            }),
                        });
                    }
                    channel_swatch(ui, egui::Color32::WHITE);
                    ui.label(name);
                });
            }
        });
        self.workspace.layout.property_sections[0] = Some((
            section.header_response.rect,
            section.body_returned.is_some(),
        ));
    }

    fn placement_properties(&mut self, ui: &mut egui::Ui, node: NodeId, placement: Placement) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        };
        if let PlacementMode::Strip(mut strip) = placement.mode {
            let mut scale = placement.scale[0];
            let mut offset = placement.offset[0];
            ui.strong(label("trim-placement"));
            ui.label(format!("{} px", strip.height));
            ui.horizontal(|ui| {
                ui.label(label("trim-repeat-scale"));
                ui.add(
                    egui::DragValue::new(&mut scale)
                        .speed(0.03)
                        .range(0.1..=32.0),
                );
                ui.label(label("placement-offset-x"));
                ui.add(egui::DragValue::new(&mut offset).speed(0.01));
            });
            for (key, edge) in [
                ("trim-upper", &mut strip.upper),
                ("trim-lower", &mut strip.lower),
            ] {
                ui.push_id(key, |ui| {
                    ui.label(label(key));
                    crate::workspace::trim::edge_fields(ui, edge, strip.height);
                });
            }
            let next = Placement {
                mode: PlacementMode::Strip(strip),
                scale: [scale, 1.0],
                offset: [offset, 0.0],
                ..placement
            };
            if next != placement {
                self.action(UiAction::Change {
                    address,
                    value: ParameterValue::Placement(next),
                });
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (mode, key) in [
                (PlacementMode::Tiling, "placement-tiling"),
                (PlacementMode::Freeform, "placement-freeform"),
            ] {
                if ui
                    .selectable_label(placement.mode == mode, label(key))
                    .clicked()
                    && placement.mode != mode
                {
                    self.action(UiAction::Change {
                        address,
                        value: ParameterValue::Placement(Placement { mode, ..placement }),
                    });
                }
            }
        });
        placement_fields(ui, placement, |ui, _, next, responses| {
            self.apply_parameter_responses(ui, address, ParameterValue::Placement(next), responses);
        });
        if placement.warns_about_seams() {
            ui.colored_label(ui.visuals().warn_fg_color, label("placement-warning"));
        }
        if ui.button(label("placement-reset")).clicked() {
            self.action(UiAction::Change {
                address,
                value: ParameterValue::Placement(Placement::default()),
            });
        }
    }

    fn material_map_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        maps: &SurfaceMaps<SourceDescriptor>,
    ) {
        if maps.provenance.is_some() {
            self.project_source_properties(ui, node);
        }
        if let Some(opacity) = &maps.opacity {
            let available = self
                .project_source_path(opacity)
                .is_some_and(|p| p.is_file());
            if ui
                .add_enabled(available, egui::Button::new(label("atlas-pick")))
                .on_disabled_hover_text(label("atlas-missing"))
                .clicked()
            {
                self.open_atlas(ui.ctx(), node, maps);
            }
        }
        for (channel, source) in maps.iter() {
            if channel == OutputPort::BlendMask {
                ui.weak(format!(
                    "{} · {}",
                    label("flatten-coverage"),
                    self.source_filename(source)
                ));
                continue;
            }
            let channel_name = if channel == OutputPort::Mask {
                crate::input_locale::labels::text("atlas-opacity")
            } else {
                material_ui::labels::text(material_ui::map_label(channel.map_kind()))
            };
            let filename = self.source_filename(source);
            let mut args = FluentArgs::new();
            args.set("channel", channel_name);
            args.set("filename", filename);
            let text = labels::format("material-map-file", Some(&args));
            ui.push_id(channel.map_kind(), |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let replace = ui.button(label("layer-photo-replace"));
                        #[cfg(test)]
                        self.workspace
                            .layout
                            .replace_material_maps
                            .insert(channel.map_kind(), replace.rect);
                        if replace.clicked() {
                            self.browse_material_map(node, channel);
                        }
                        ui.add_sized(
                            [ui.available_width(), theme::XL],
                            egui::Label::new(&text).truncate().halign(egui::Align::Min),
                        )
                        .on_hover_text(text);
                    });
                });
            });
        }
    }
}
