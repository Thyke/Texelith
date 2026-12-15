use super::{labels::text, layers};
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    inspectors::{PaintTool, rows},
    material_ui, theme,
};
use texelith_core::{
    Brush, BrushDynamics, CloneMode, Extent, HeightPaintMode, MapKind, NodeId, ParameterAddress,
    ParameterId, ParameterValue,
};

const DECAL_SINGLE_ROW_WIDTH: f32 = 1160.;

impl Controls {
    pub(crate) fn tool_options_bar(&mut self, root: &mut egui::Ui) {
        if self.active_paint_tool() != Some(PaintTool::Transform) {
            return;
        }
        let height = if root.available_width() < 640. {
            4. * theme::XL
        } else if root.available_width() < DECAL_SINGLE_ROW_WIDTH {
            3. * theme::XL
        } else {
            theme::XL + theme::MD
        };
        let bar = egui::Panel::top("tool-options")
            .exact_size(height)
            .resizable(false)
            .show(root, |ui| self.transform_options(ui, ui.available_width()));
        self.workspace.layout.tool_options = Some(bar.response.rect);
    }

    fn transform_options(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(node) = self.session.view_state().selected_layer else {
            return;
        };
        let Some(decal) = layers::decal(&self.session, node) else {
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

    pub(crate) fn show_brush_dock(&mut self, root: &mut egui::Ui) {
        let Some(tool) = self
            .active_paint_tool()
            .filter(|tool| *tool != PaintTool::Transform)
        else {
            return;
        };
        let Some(extent) = self.brush_extent() else {
            return;
        };
        let width = (root.ctx().content_rect().width() * 0.22).clamp(170.0, 220.0);
        let panel = egui::Panel::left("brush-dock")
            .exact_size(width)
            .resizable(false)
            .show(root, |ui| {
                super::bounded_panel_contents(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = theme::XS;
                        self.brush_dock_contents(ui, tool, extent);
                    });
                });
            });
        self.workspace.layout.brush_dock = Some(panel.response.rect);
    }

    fn brush_dock_contents(&mut self, ui: &mut egui::Ui, tool: PaintTool, extent: Extent) {
        let paint_layer = self.mask_paint_target().is_none()
            && self
                .session
                .view_state()
                .selected_layer
                .is_some_and(|node| layers::paint_layer(&self.session, node).is_some());
        if tool != PaintTool::Fill {
            section(ui, "brush-presets", true, |ui| {
                self.brush_preset_choices(ui, paint_layer)
            });
            section(ui, "settings", true, |ui| {
                if tool == PaintTool::Clone {
                    self.clone_options(ui);
                }
                let doc = self.doc_mut();
                let brush = &mut doc.inspectors.brush;
                let mut size = layers::diameter_px(brush.radius, extent);
                let max_size = layers::max_diameter_px(extent);
                let response = brush_slider(
                    ui,
                    "brush-size",
                    egui::Slider::new(&mut size, 1..=max_size)
                        .logarithmic(max_size > 100)
                        .suffix(" px"),
                )
                .on_hover_text(text("brush-shortcut-help"));
                doc.workspace.layout.brush_sliders[0] = Some(response.rect);
                if response.changed() {
                    brush.radius = layers::radius_uv(size, extent);
                }
                let dynamics = &mut brush.dynamics;
                brush_value(ui, "brush-angle", &mut dynamics.angle, -360.0..=360.0, "°");
                brush_percent(
                    ui,
                    "brush-spacing",
                    &mut dynamics.spacing,
                    BrushDynamics::MIN_SPACING..=BrushDynamics::MAX_SPACING,
                );
                doc.workspace.layout.brush_sliders[2] =
                    Some(brush_percent(ui, "opacity", &mut brush.opacity, 0.0..=1.0).rect);
                brush_percent(ui, "brush-flow", &mut dynamics.flow, 0.0..=1.0);
                self.pen_pressure_toggles(ui);
                if self.model_preview_active() && !self.model_uv_visible() {
                    ui.checkbox(
                        &mut self.workspace.mix.model.paint_facing,
                        text("model-paint-facing"),
                    );
                }
            });
            section(ui, "brush-shape", true, |ui| {
                let doc = self.doc_mut();
                let brush = &mut doc.inspectors.brush;
                doc.workspace.layout.brush_sliders[1] =
                    Some(brush_percent(ui, "brush-hardness", &mut brush.hardness, 0.0..=1.0).rect);
                brush_percent(
                    ui,
                    "brush-center",
                    &mut brush.dynamics.center_curve,
                    0.0..=1.0,
                );
                brush_percent(ui, "brush-base", &mut brush.dynamics.base_curve, 0.0..=1.0);
                falloff_graph(ui, *brush);
            });
            section(ui, "brush-jitter", false, |ui| {
                let dynamics = &mut self.inspectors.brush.dynamics;
                brush_percent(ui, "brush-size", &mut dynamics.size_jitter, 0.0..=1.0);
                brush_percent(ui, "brush-angle", &mut dynamics.angle_jitter, 0.0..=1.0);
                brush_percent(ui, "brush-flow", &mut dynamics.flow_jitter, 0.0..=1.0);
            });
        }
        if !paint_layer {
            let hint = ui.weak(text(if tool == PaintTool::Fill {
                "model-fill-mask-hint"
            } else {
                "mask-paint-tool-hint"
            }));
            #[cfg(test)]
            {
                self.workspace.layout.mask_paint_hint = Some(hint.rect);
            }
            #[cfg(not(test))]
            let _ = hint;
        } else if matches!(tool, PaintTool::Brush | PaintTool::Fill) {
            section(ui, "paint-values", true, |ui| self.paint_values(ui));
        }
    }

    fn clone_options(&mut self, ui: &mut egui::Ui) {
        let doc = self.doc_mut();
        let settings = &mut doc.inspectors.clone;
        ui.horizontal(|ui| {
            for (index, (mode, key)) in [
                (CloneMode::Clone, "mode-clone"),
                (CloneMode::Heal, "mode-heal"),
            ]
            .into_iter()
            .enumerate()
            {
                let response = theme::segment(ui, settings.mode == mode, text(key));
                doc.workspace.layout.clone_modes[index] = Some(response.rect);
                if response.clicked() {
                    settings.mode = mode;
                }
            }
        });
        let aligned = ui.checkbox(&mut settings.aligned, text("clone-aligned"));
        doc.workspace.layout.aligned = Some(aligned.rect);
        if aligned.changed() {
            settings.aligned_offset = None;
        }
    }

    fn paint_values(&mut self, ui: &mut egui::Ui) {
        let doc = self.doc_mut();
        let paint = &mut doc.inspectors.paint;
        let layout = &mut doc.workspace.layout;
        ui.horizontal(|ui| {
            let toggle = ui.checkbox(&mut paint.color_on, text("paint-albedo"));
            layout.channel_toggles.insert(MapKind::Albedo, toggle.rect);
            let edit = super::color_picker::swatch(ui, &mut paint.color);
            layout.channel_values.insert(MapKind::Albedo, edit.rect);
        });
        for (map, enabled, value) in [
            (
                MapKind::Metallic,
                &mut paint.metallic_on,
                &mut paint.metallic,
            ),
            (
                MapKind::Roughness,
                &mut paint.roughness_on,
                &mut paint.roughness,
            ),
            (
                MapKind::Height,
                &mut paint.height_on,
                match paint.height_mode {
                    HeightPaintMode::Set => &mut paint.height,
                    _ => &mut paint.height_delta,
                },
            ),
        ] {
            ui.horizontal(|ui| {
                let name = material_ui::labels::text(material_ui::map_label(map));
                let toggle = ui.checkbox(enabled, name);
                layout.channel_toggles.insert(map, toggle.rect);
                ui.add_enabled_ui(*enabled, |ui| {
                    let edit = ui.add(
                        egui::DragValue::new(value)
                            .range(0.0..=1.0)
                            .speed(0.005)
                            .fixed_decimals(3),
                    );
                    layout.channel_values.insert(map, edit.rect);
                });
            });
        }
        ui.add_enabled_ui(paint.height_on, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (mode, key) in [
                    (HeightPaintMode::Raise, "height-raise"),
                    (HeightPaintMode::Lower, "height-lower"),
                    (HeightPaintMode::Set, "height-set"),
                ] {
                    if theme::segment(ui, paint.height_mode == mode, text(key)).clicked() {
                        paint.height_mode = mode;
                    }
                }
            });
        });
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

fn section(ui: &mut egui::Ui, key: &str, open: bool, content: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(text(key))
        .id_salt(key)
        .default_open(open)
        .show_unindented(ui, content);
    ui.separator();
}

fn brush_value(
    ui: &mut egui::Ui,
    key: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> egui::Response {
    brush_slider(
        ui,
        key,
        egui::Slider::new(value, range)
            .suffix(suffix)
            .max_decimals(2),
    )
}

fn brush_slider(ui: &mut egui::Ui, key: &str, slider: egui::Slider<'_>) -> egui::Response {
    let available = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    let width = available.width();
    let caption = (width * 0.40).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::XS;
        let label = text(key);
        let label = ui
            .add_sized([caption, 0.0], egui::Label::new(&label).truncate())
            .on_hover_text(label);
        ui.spacing_mut().slider_width = (width - caption - 72.0).max(22.0);
        theme::slider(ui, slider).labelled_by(label.id)
    })
    .inner
}

fn brush_percent(
    ui: &mut egui::Ui,
    key: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> egui::Response {
    let mut percent = *value * 100.0;
    let response = brush_value(
        ui,
        key,
        &mut percent,
        *range.start() * 100.0..=*range.end() * 100.0,
        "%",
    );
    if response.changed() {
        *value = percent / 100.0;
    }
    response
}

fn falloff_graph(ui: &mut egui::Ui, brush: Brush) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, theme::BACKGROUND);
    let plot = rect.shrink(5.0);
    for fraction in [0.25, 0.5, 0.75] {
        let x = egui::lerp(plot.x_range(), fraction);
        painter.vline(x, plot.y_range(), egui::Stroke::new(0.5, theme::SECONDARY));
    }
    let line = (0..=48)
        .map(|i| {
            let radius = i as f32 / 48.0;
            egui::pos2(
                egui::lerp(plot.x_range(), radius),
                plot.bottom() - plot.height() * brush.falloff(radius),
            )
        })
        .collect();
    painter.add(egui::Shape::line(line, egui::Stroke::new(1.5, theme::TEXT)));
}
