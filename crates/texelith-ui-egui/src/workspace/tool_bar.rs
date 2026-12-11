use super::{labels::text, layers, studio};
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    inspectors::{PaintTool, rows},
    material_ui, theme,
};
use texelith_core::{
    CloneMode, MapKind, NodeId, ParameterAddress, ParameterId, ParameterValue, WorkspaceMode,
};

const DECAL_SINGLE_ROW_WIDTH: f32 = 1160.;

impl Controls {
    pub(crate) fn tool_options_bar(&mut self, root: &mut egui::Ui) {
        let height = if self.active_paint_tool() == Some(PaintTool::Transform)
            && root.available_width() < DECAL_SINGLE_ROW_WIDTH
        {
            if root.available_width() < 640. {
                4. * theme::XL
            } else {
                3. * theme::XL
            }
        } else {
            theme::XL + theme::MD
        };
        let bar = egui::Panel::top("tool-options")
            .exact_size(height)
            .resizable(false)
            .show(root, |ui| {
                let width = ui.available_width();
                if self.active_paint_tool() == Some(PaintTool::Transform) {
                    self.transform_options(ui, width);
                    return;
                }
                egui::ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::XS;
                            ui.spacing_mut().slider_width =
                                (width / 16.).clamp(theme::XL, theme::XL * 4.);
                            match self.session.view_state().workspace {
                                WorkspaceMode::Paint => self.paint_options(ui, width),
                                WorkspaceMode::Mix | WorkspaceMode::Model
                                    if self.active_paint_tool().is_some() =>
                                {
                                    self.paint_options(ui, width)
                                }
                                // Mix has no map to name here: the bar stays empty
                                // until a paint or decal tool brings its options.
                                WorkspaceMode::Mix | WorkspaceMode::Model => {}
                                WorkspaceMode::Generate => {
                                    if let Some(s) = self.session.snapshot() {
                                        let map = s.graph.selected_output_ref().port.map_kind();
                                        ui.weak(material_ui::labels::text(material_ui::map_label(
                                            map,
                                        )));
                                    }
                                }
                                WorkspaceMode::Tile => {
                                    if self.session.snapshot().is_some() {
                                        ui.label(text("tiling"));
                                        self.workspace.layout.tool_tiles =
                                            Some(self.tile_counts(ui));
                                        self.workspace.layout.tool_heatmap =
                                            Some(self.seam_heatmap_toggle(ui).rect);
                                    }
                                }
                                WorkspaceMode::Export => {
                                    ui.weak(self.export_preset_label());
                                }
                            }
                        });
                    });
            });
        self.workspace.layout.tool_options = Some(bar.response.rect);
    }

    fn transform_options(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(node) = self.session.view_state().selected_layer else {
            return;
        };
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let Some(decal) = layers::decal(&snapshot.graph, node) else {
            return;
        };
        let compact = width < DECAL_SINGLE_ROW_WIDTH;
        ui.push_id(("decal-options", node), |ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            ui.horizontal_wrapped(|ui| {
                ui.strong(text("tool-transform"));
                theme::separator(ui);
                let w = f64::from(decal.extent.width);
                let h = f64::from(decal.extent.height);
                for (key, parameter, value, scale) in [
                    ("decal-x", ParameterId::DecalCenterX, decal.center[0], w),
                    ("decal-y", ParameterId::DecalCenterY, decal.center[1], h),
                    ("decal-width", ParameterId::DecalWidth, decal.size[0], w),
                    ("decal-height", ParameterId::DecalHeight, decal.size[1], h),
                    (
                        "decal-rotation",
                        ParameterId::DecalRotation,
                        decal.rotation,
                        180. / std::f64::consts::PI,
                    ),
                ] {
                    let field = ui.horizontal(|ui| {
                        ui.label(text(key));
                        self.decal_field(ui, ParameterAddress { node, parameter }, value, scale);
                    });
                    self.record_decal_option(field.response.rect);
                }
                let wrap = self.decal_toggle(
                    ui,
                    node,
                    ParameterId::DecalWrap,
                    decal.wrap,
                    text("decal-wrap"),
                );
                self.record_decal_option(wrap.rect);
                if !compact {
                    self.decal_channels(ui, node, decal.channels);
                }
            });
            if compact {
                ui.horizontal_wrapped(|ui| self.decal_channels(ui, node, decal.channels));
            }
        });
    }

    fn decal_channels(&mut self, ui: &mut egui::Ui, node: NodeId, channels: [Option<f32>; 3]) {
        let color = ui.add(
            egui::Button::new(text("decal-color-from-image"))
                .selected(true)
                .sense(egui::Sense::hover()),
        );
        self.record_decal_option(color.rect);
        for ((map, enable, scalar), value) in [
            (
                MapKind::Roughness,
                ParameterId::DecalRoughnessEnabled,
                ParameterId::DecalRoughnessValue,
            ),
            (
                MapKind::Metallic,
                ParameterId::DecalMetallicEnabled,
                ParameterId::DecalMetallicValue,
            ),
            (
                MapKind::Height,
                ParameterId::DecalHeightEnabled,
                ParameterId::DecalHeightValue,
            ),
        ]
        .into_iter()
        .zip(channels)
        {
            let chip = ui.horizontal(|ui| {
                let name = material_ui::labels::text(material_ui::map_label(map));
                let toggle = self.decal_toggle(ui, node, enable, value.is_some(), name);
                self.workspace
                    .layout
                    .channel_toggles
                    .insert(map, toggle.rect);
                if let Some(value) = value {
                    let rect = self.decal_field(
                        ui,
                        ParameterAddress {
                            node,
                            parameter: scalar,
                        },
                        value,
                        1.,
                    );
                    self.workspace.layout.channel_values.insert(map, rect);
                }
            });
            self.record_decal_option(chip.response.rect);
        }
    }

    fn decal_toggle(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        parameter: ParameterId,
        mut value: bool,
        label: String,
    ) -> egui::Response {
        let response = toggle_chip(ui, &mut value, label);
        if response.changed() {
            self.action(UiAction::DragRelease);
            self.action(UiAction::Change {
                address: ParameterAddress { node, parameter },
                value: ParameterValue::Bool(value),
            });
        }
        response
    }

    fn decal_field(
        &mut self,
        ui: &mut egui::Ui,
        address: ParameterAddress,
        value: f32,
        scale: f64,
    ) -> egui::Rect {
        let range = layers::decal_float_range(address.parameter);
        let scaled_range = f64::from(*range.start()) * scale..=f64::from(*range.end()) * scale;
        let mut displayed = f64::from(value) * scale;
        let channel = matches!(
            address.parameter,
            ParameterId::DecalRoughnessValue
                | ParameterId::DecalMetallicValue
                | ParameterId::DecalHeightValue
        );
        let rotation = address.parameter == ParameterId::DecalRotation;
        let response = ui
            .push_id(address.parameter as u8, |ui| {
                rows::numeric(
                    ui,
                    egui::DragValue::new(&mut displayed)
                        .range(scaled_range)
                        .speed(if channel { 0.01 } else { 1. })
                        .fixed_decimals(if channel { 2 } else { 1 })
                        .suffix(if rotation { "°" } else { "" }),
                )
            })
            .inner;
        let rect = response.rect;
        #[cfg(test)]
        self.workspace
            .layout
            .decal_fields
            .insert(address.parameter as u8, rect);
        if response.changed()
            && response.lost_focus()
            && self.session.history().active_gesture.is_none()
            && ui.input(|i| i.focused && !i.key_pressed(egui::Key::Escape))
        {
            self.action(UiAction::DragBegin { address });
        }
        self.apply_parameter_responses(
            ui,
            address,
            ParameterValue::Float((displayed / scale) as f32),
            &[response],
        );
        rect
    }

    #[cfg(test)]
    fn record_decal_option(&mut self, rect: egui::Rect) {
        self.workspace.layout.decal_options.push(rect);
    }

    #[cfg(not(test))]
    fn record_decal_option(&mut self, _rect: egui::Rect) {}

    fn paint_options(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(tool) = self.active_paint_tool() else {
            return;
        };
        if tool == PaintTool::Fill {
            if self.mask_paint_target().is_some() {
                ui.weak(text("model-fill-mask-hint"));
            } else {
                self.channel_chips(ui);
            }
            return;
        }
        let Some(extent) = self.brush_extent() else {
            return;
        };

        if tool == PaintTool::Brush {
            self.brush_presets(ui);
        } else if tool == PaintTool::Clone {
            ui.label(text("clone-mode"));
            let settings = &mut self.inspectors.clone;
            for (index, (mode, key)) in [
                (CloneMode::Clone, "mode-clone"),
                (CloneMode::Heal, "mode-heal"),
            ]
            .into_iter()
            .enumerate()
            {
                let response = theme::segment(ui, settings.mode == mode, text(key));
                self.workspace.layout.clone_modes[index] = Some(response.rect);
                if response.clicked() {
                    settings.mode = mode;
                }
            }
            let aligned = ui.checkbox(&mut settings.aligned, text("clone-aligned"));
            self.workspace.layout.aligned = Some(aligned.rect);
            if aligned.changed() {
                settings.aligned_offset = None;
            }
        }

        let brush = &mut self.inspectors.brush;
        let mut size = layers::diameter_px(brush.radius, extent);
        let max_size = layers::max_diameter_px(extent);
        ui.label(text("brush-size"));
        let response = theme::slider(
            ui,
            egui::Slider::new(&mut size, 1..=max_size)
                .logarithmic(max_size > 100)
                .suffix(" px"),
        );
        self.workspace.layout.brush_sliders[0] = Some(response.rect);
        if response.changed() {
            brush.radius = layers::radius_uv(size, extent);
        }
        for (index, (key, value)) in [
            ("brush-hardness", &mut brush.hardness),
            ("opacity", &mut brush.opacity),
        ]
        .into_iter()
        .enumerate()
        {
            theme::separator(ui);
            ui.label(text(key));
            let response = theme::slider(ui, egui::Slider::new(value, 0.0..=1.0).fixed_decimals(2));
            self.workspace.layout.brush_sliders[index + 1] = Some(response.rect);
        }
        if self.in_model_workspace() && !self.model_uv_visible() {
            theme::separator(ui);
            ui.checkbox(
                &mut self.workspace.model.paint_facing,
                text("model-paint-facing"),
            );
        }
        if self.mask_paint_target().is_some() {
            // A mask takes no channels: the brush reveals, the eraser hides.
            theme::separator(ui);
            let hint = ui.weak(text("mask-paint-tool-hint"));
            #[cfg(test)]
            {
                self.workspace.layout.mask_paint_hint = Some(hint.rect);
            }
            #[cfg(not(test))]
            let _ = hint;
            return;
        }
        if tool != PaintTool::Brush {
            return;
        }
        if self.session.view_state().selected_layer.is_some() {
            theme::separator(ui);
            self.channel_chips(ui);
        }
        let hint = text("brush-shortcut-hint");
        let hint_width = ui
            .painter()
            .layout_no_wrap(
                hint.clone(),
                egui::FontId::proportional(theme::SMALL),
                theme::SECONDARY,
            )
            .size()
            .x;
        ui.add_space((width - ui.min_rect().width() - hint_width - theme::LG).max(theme::SM));
        ui.label(egui::RichText::new(hint).small().color(theme::SECONDARY))
            .on_hover_text(text("brush-shortcut-help"));
    }

    fn brush_presets(&mut self, ui: &mut egui::Ui) {
        let presets = studio::small_button(ui, studio::Icon::Brush, &text("brush-presets"), false);
        #[cfg(test)]
        {
            self.workspace.layout.brush_presets = Some(presets.rect);
        }
        egui::Popup::menu(&presets).show(|ui| {
            self.brush_preset_choices(ui);
        });
    }

    fn channel_chips(&mut self, ui: &mut egui::Ui) {
        let paint = &mut self.inspectors.paint;
        let layout = &mut self.workspace.layout;
        let color = toggle_chip(ui, &mut paint.color_on, text("paint-color"));
        layout.channel_toggles.insert(MapKind::Albedo, color.rect);
        let edit = layers::paint_color(ui, paint);
        layout.channel_values.insert(MapKind::Albedo, edit.rect);
        for (map, enabled, value) in [
            (
                MapKind::Roughness,
                &mut paint.roughness_on,
                &mut paint.roughness,
            ),
            (
                MapKind::Metallic,
                &mut paint.metallic_on,
                &mut paint.metallic,
            ),
            (MapKind::Height, &mut paint.height_on, &mut paint.height),
        ] {
            let name = material_ui::labels::text(material_ui::map_label(map));
            let toggle = toggle_chip(ui, enabled, name.clone());
            layout.channel_toggles.insert(map, toggle.rect);
            if *enabled || map == MapKind::Roughness {
                let edit = ui.small_button(format!("{value:.2}")).on_hover_text(&name);
                layout.channel_values.insert(map, edit.rect);
                egui::Popup::menu(&edit)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        theme::slider(ui, egui::Slider::new(value, 0.0..=1.0).text(name));
                    });
            }
        }
    }
}

fn toggle_chip(ui: &mut egui::Ui, enabled: &mut bool, label: String) -> egui::Response {
    let label = egui::RichText::new(label).color(if *enabled {
        theme::TEXT
    } else {
        theme::SECONDARY
    });
    ui.toggle_value(enabled, label)
}
