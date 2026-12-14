//! Blend modes: mode combos, badges and the blend or height blend controls.
use super::*;

/// Label, tooltip and badge keys of one blend mode.
#[derive(Clone, Copy)]
pub(super) struct ModeKeys {
    name: &'static str,
    tip: &'static str,
    short: &'static str,
}

const fn keys(name: &'static str, tip: &'static str, short: &'static str) -> ModeKeys {
    ModeKeys { name, tip, short }
}

pub(super) fn colour_keys(blend: LayerBlend) -> ModeKeys {
    match blend {
        LayerBlend::Normal => keys("blend-normal", "blend-normal-tip", ""),
        LayerBlend::Multiply => keys(
            "blend-multiply",
            "blend-multiply-tip",
            "blend-multiply-short",
        ),
        LayerBlend::Screen => keys("blend-screen", "blend-screen-tip", "blend-screen-short"),
        LayerBlend::Overlay => keys("blend-overlay", "blend-overlay-tip", "blend-overlay-short"),
        LayerBlend::SoftLight => keys(
            "blend-soft-light",
            "blend-soft-light-tip",
            "blend-soft-light-short",
        ),
        LayerBlend::Add => keys("blend-add", "blend-add-tip", "blend-add-short"),
        LayerBlend::Subtract => keys(
            "blend-subtract",
            "blend-subtract-tip",
            "blend-subtract-short",
        ),
        LayerBlend::Darken => keys("blend-darken", "blend-darken-tip", "blend-darken-short"),
        LayerBlend::Lighten => keys("blend-lighten", "blend-lighten-tip", "blend-lighten-short"),
    }
}

pub(super) fn height_keys(mode: HeightBlendMode) -> ModeKeys {
    match mode {
        HeightBlendMode::Normal => keys("blend-normal", "blend-normal-tip", ""),
        HeightBlendMode::Add => keys("blend-add", "blend-height-add-tip", "blend-add-short"),
        HeightBlendMode::Subtract => keys(
            "blend-subtract",
            "blend-height-subtract-tip",
            "blend-subtract-short",
        ),
        HeightBlendMode::Max => keys("blend-max", "blend-max-tip", "blend-max-short"),
        HeightBlendMode::Min => keys("blend-min", "blend-min-tip", "blend-min-short"),
    }
}

pub(super) fn surface_keys(mode: SurfaceBlendMode) -> ModeKeys {
    match mode {
        SurfaceBlendMode::Normal => keys("blend-normal", "blend-normal-tip", ""),
        SurfaceBlendMode::Multiply => keys(
            "blend-multiply",
            "blend-multiply-tip",
            "blend-multiply-short",
        ),
        SurfaceBlendMode::Add => keys("blend-add", "blend-add-tip", "blend-add-short"),
        SurfaceBlendMode::Subtract => keys(
            "blend-subtract",
            "blend-subtract-tip",
            "blend-subtract-short",
        ),
        SurfaceBlendMode::Min => keys("blend-min", "blend-min-tip", "blend-min-short"),
        SurfaceBlendMode::Max => keys("blend-max", "blend-max-tip", "blend-max-short"),
    }
}

pub(super) fn normal_keys(mode: NormalBlendMode) -> ModeKeys {
    match mode {
        NormalBlendMode::Normal => keys("blend-normal", "blend-normal-tip", ""),
        NormalBlendMode::Combine => {
            keys("blend-combine", "blend-combine-tip", "blend-combine-short")
        }
    }
}

pub(super) fn change((address, channels): (ParameterAddress, LayerChannels)) -> UiAction {
    UiAction::Change {
        address,
        value: ParameterValue::LayerChannels(channels),
    }
}

/// A compact dropdown of blend modes. Every choice explains itself in a tooltip.
pub(super) fn mode_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: T,
    choices: &[T],
    keys: impl Fn(T) -> ModeKeys,
    width: Option<f32>,
) -> (egui::Response, Option<T>) {
    let mut picked = current;
    // Tall enough for every mode without scrolling.
    let mut combo = egui::ComboBox::from_id_salt(id)
        .selected_text(label(keys(current).name))
        .height(400.);
    if let Some(width) = width {
        combo = combo.width(width);
    }
    let response = combo
        .show_ui(ui, |ui| {
            for &mode in choices {
                ui.selectable_value(&mut picked, mode, label(keys(mode).name))
                    .on_hover_text(label(keys(mode).tip));
            }
        })
        .response
        .on_hover_text(label(keys(current).tip));
    (response, (picked != current).then_some(picked))
}

/// The short badge and tooltip for a layer row whose blending is not Normal.
pub(super) fn blend_badge(data: &LayerRow) -> Option<(String, String)> {
    let colour = match data {
        LayerRow::Paint(paint) => paint.blend,
        LayerRow::Decal(decal) => decal.blend,
        LayerRow::Material(material) => material.blend,
        LayerRow::Group { blend, .. } => *blend,
    };
    let mut modes = Vec::new();
    if colour != LayerBlend::Normal {
        modes.push(("blend-badge-colour", colour_keys(colour)));
    }
    if let LayerRow::Material(material) = data {
        let c = material.channels;
        if !c.height_mode.is_normal() {
            modes.push(("blend-badge-height", height_keys(c.height_mode)));
        }
        if !c.surface_mode.is_normal() {
            modes.push(("blend-badge-surface", surface_keys(c.surface_mode)));
        }
        if !c.normal_mode.is_normal() {
            modes.push(("blend-badge-normal", normal_keys(c.normal_mode)));
        }
    }
    let (_, first) = modes.first()?;
    let tip = modes
        .iter()
        .map(|(channel, keys)| format!("{}: {}", label(channel), label(keys.name)))
        .collect::<Vec<_>>()
        .join(" · ");
    Some((
        label(first.short),
        format!("{}: {tip}", label("layer-blend")),
    ))
}

pub(in crate::workspace) fn blend_picker(
    ui: &mut egui::Ui,
    selected: Option<(NodeId, LayerBlend)>,
) -> egui::InnerResponse<Option<CommandRequest>> {
    let blend = selected.map(|(_, mode)| mode).unwrap_or_default();
    let ParameterSchema::LayerBlend { choices, .. } =
        &ParameterId::LayerBlend.material_descriptor().value_schema
    else {
        unreachable!("layer blend descriptor")
    };
    let (response, picked) = ui
        .horizontal(|ui| {
            ui.label(label("layer-blend"));
            ui.add_enabled_ui(selected.is_some(), |ui| {
                mode_combo(ui, "paint-blend", blend, choices, colour_keys, None)
            })
            .inner
        })
        .inner;
    let request = selected
        .zip(picked)
        .map(|((node, _), blend)| CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::LayerBlend,
            },
            value: ParameterValue::LayerBlend(blend),
            gesture: None,
        });
    egui::InnerResponse {
        inner: request,
        response,
    }
}

impl Controls {
    pub(super) fn blend_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        material: &MaterialLayer,
    ) {
        theme::separator(ui);
        ui.strong(label("blend"));
        let picker = blend_picker(ui, Some((node, material.blend)));
        #[cfg(any(test, feature = "harness"))]
        {
            self.workspace.layout.blend_mode = Some(picker.response.rect);
        }
        #[cfg(any(test, feature = "harness"))]
        {
            self.workspace.layout.blend_mode_ids[6] = Some(picker.response.id);
        }
        if let Some(request) = picker.inner {
            self.action(UiAction::Request(request));
        }
        let liquid = matches!(material.source, MaterialPropertiesSource::Liquid(_));
        if !liquid {
            self.height_blend_controls(ui, node, material);
        }
        let section = egui::CollapsingHeader::new(egui::RichText::new(label("blend-more")).small())
            .id_salt((node, "blend-more"))
            .show(ui, |ui| {
                if !liquid {
                    self.layer_slider(
                        ui,
                        ParameterAddress {
                            node,
                            parameter: ParameterId::HeightScale,
                        },
                        "material-height-scale",
                        material.height_scale,
                        0.0..=4.0,
                    );
                    if material.height_blend {
                        let address = ParameterAddress {
                            node,
                            parameter: ParameterId::PreserveDetails,
                        };
                        let mut value = material.preserve_details;
                        let response = ui
                            .horizontal(|ui| {
                                ui.label(label("mix-preserve-details"));
                                rows::numeric(
                                    ui,
                                    egui::DragValue::new(&mut value)
                                        .range(0.0..=1.0)
                                        .speed(0.01),
                                )
                            })
                            .inner;
                        self.apply_parameter_responses(
                            ui,
                            address,
                            ParameterValue::Float(value),
                            &[response],
                        );
                    }
                }
                self.blend_eye(ui, node);
            });
        self.workspace.layout.property_sections[3] = Some((
            section.header_response.rect,
            section.body_returned.is_some(),
        ));
    }

    fn height_blend_controls(&mut self, ui: &mut egui::Ui, node: NodeId, material: &MaterialLayer) {
        let height_blend = ui
            .horizontal(|ui| {
                let text = label("material-height-blend");
                let invert_text = label("material-height-invert");
                let invert_width = ui
                    .painter()
                    .layout_no_wrap(
                        invert_text.clone(),
                        egui::TextStyle::Button.resolve(ui.style()),
                        ui.visuals().text_color(),
                    )
                    .size()
                    .x
                    + 2. * ui.spacing().button_padding.x;
                let label_width =
                    (ui.available_width() - 34. - invert_width - 2. * ui.spacing().item_spacing.x)
                        .max(1.);
                ui.add_sized([label_width, 20.], egui::Label::new(&text).truncate())
                    .on_hover_text(&text);
                let blend = layer_switch(ui, &text, material.height_blend);
                let invert = ui
                    .add_enabled(
                        material.height_blend,
                        egui::Button::selectable(material.cover_from_above, invert_text),
                    )
                    .on_hover_text(label("material-height-invert-tip"));
                #[cfg(test)]
                {
                    self.workspace.layout.height_invert = Some(invert.rect);
                }
                if invert.clicked() {
                    self.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::CoverFromAbove,
                        },
                        value: ParameterValue::Bool(!material.cover_from_above),
                    });
                }
                blend
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.height_blend = Some(height_blend.rect);
        }
        if height_blend.clicked() {
            self.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::HeightBlend,
                },
                value: ParameterValue::Bool(!material.height_blend),
            });
        }
        if material.height_blend {
            for (parameter, key, value, range) in [
                (
                    ParameterId::HeightOffset,
                    "material-height-offset",
                    material.offset,
                    -1.0..=1.0,
                ),
                (
                    ParameterId::HeightSoftness,
                    "material-height-softness",
                    material.softness,
                    0.0..=1.0,
                ),
                (
                    ParameterId::HeightWrap,
                    "mix-wrap",
                    material.wrap,
                    0.0..=1.0,
                ),
            ] {
                self.layer_slider(ui, ParameterAddress { node, parameter }, key, value, range);
            }
            let preserve = material.preserve_details > 0.0;
            let response = layer_toggle_row(ui, "mix-preserve-details", preserve);
            #[cfg(test)]
            {
                self.workspace.layout.preserve_details = Some(response.rect);
            }
            if response.clicked() {
                self.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::PreserveDetails,
                    },
                    value: ParameterValue::Float(if preserve { 0.0 } else { 1.0 }),
                });
            }
            self.layer_slider(
                ui,
                ParameterAddress {
                    node,
                    parameter: ParameterId::BlurUnderlying,
                },
                "material-blur-underlying",
                material.blur_underlying,
                0.0..=128.0,
            );
        }
    }

    fn blend_eye(&mut self, ui: &mut egui::Ui, node: NodeId) {
        // The diagnostic eye: the viewport shows this layer's blend weight (white
        // where the layer covers) until it is switched off again.
        let showing = self.blend_view == Some(node);
        ui.horizontal(|ui| {
            let text = label("mix-show-blend");
            let eye = studio::small_button(ui, Icon::Eye, &text, showing)
                .on_hover_text(label("mix-show-blend-tip"));
            ui.add(egui::Label::new(&text).truncate())
                .on_hover_text(&text);
            #[cfg(test)]
            {
                self.workspace.layout.blend_eye = Some(eye.rect);
            }
            if eye.clicked() {
                self.blend_view = (!showing).then_some(node);
            }
        });
    }
}

/// A small outlined tag naming a non-Normal blend mode.
pub(super) fn blend_badge_label(ui: &mut egui::Ui, short: &str) -> egui::Rect {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1., theme::ACCENT))
        .corner_radius(3.)
        .inner_margin(egui::Margin::symmetric(3, 0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(short).small().color(theme::ACCENT))
        })
        .response
        .rect
}
