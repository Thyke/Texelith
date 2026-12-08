use super::{labels, studio};
use crate::command_adapter::UiAction;
use crate::controls::Controls;
use crate::inspectors::{PaintSettings, PaintTool, rows};
use crate::material_ui;
use crate::theme;
use fluent_bundle::FluentArgs;
use labels::text as label;
use studio::Icon;
use texelith_core::{
    CloneMode, CommandRequest, Extent, Graph, LayerBlend, MapKind, MaterialNodeParams, NodeId,
    PaintStroke, ParameterAddress, ParameterId, ParameterSchema, ParameterValue, layer_stack,
};

pub(crate) struct Layer<'a> {
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub blend: LayerBlend,
    pub extent: Extent,
    pub strokes: &'a [PaintStroke],
}

pub(crate) fn layer(graph: &Graph, node: NodeId) -> Option<Layer<'_>> {
    let MaterialNodeParams::PaintLayer {
        ordinal,
        opacity,
        visible,
        blend,
        extent,
        strokes,
        ..
    } = &graph.material_node(node)?.params
    else {
        return None;
    };
    Some(Layer {
        ordinal: *ordinal,
        opacity: *opacity,
        visible: *visible,
        blend: *blend,
        extent: *extent,
        strokes,
    })
}

fn layer_name(ordinal: u32) -> String {
    let mut args = FluentArgs::new();
    args.set("ordinal", ordinal);
    labels::format("paint-layer-name", Some(&args))
}

fn blend_label(blend: LayerBlend) -> String {
    label(match blend {
        LayerBlend::Normal => "blend-normal",
        LayerBlend::Multiply => "blend-multiply",
        LayerBlend::Screen => "blend-screen",
        LayerBlend::Overlay => "blend-overlay",
        LayerBlend::Add => "blend-add",
    })
}

pub(super) fn blend_picker(
    ui: &mut egui::Ui,
    selected: Option<(NodeId, LayerBlend)>,
) -> egui::InnerResponse<Option<CommandRequest>> {
    let mut blend = selected.map(|(_, mode)| mode).unwrap_or_default();
    let ParameterSchema::LayerBlend { choices, .. } =
        &ParameterId::LayerBlend.material_descriptor().value_schema
    else {
        unreachable!("layer blend descriptor")
    };
    let response = ui
        .horizontal(|ui| {
            ui.label(label("layer-blend"));
            ui.add_enabled_ui(selected.is_some(), |ui| {
                egui::ComboBox::from_id_salt("paint-blend")
                    .selected_text(blend_label(blend))
                    .show_ui(ui, |ui| {
                        for &mode in *choices {
                            ui.selectable_value(&mut blend, mode, blend_label(mode));
                        }
                    })
                    .response
            })
            .inner
        })
        .inner;
    let request = selected
        .filter(|&(_, mode)| mode != blend)
        .map(|(node, _)| CommandRequest::SetParameter {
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

pub(super) fn diameter_px(radius: f32, extent: Extent) -> u32 {
    let max = max_diameter_px(extent);
    (radius * max as f32).round().clamp(1., max as f32) as u32
}

pub(super) fn radius_uv(diameter: u32, extent: Extent) -> f32 {
    diameter as f32 / max_diameter_px(extent) as f32
}

fn max_diameter_px(extent: Extent) -> u32 {
    2 * extent.width.max(extent.height)
}

impl Controls {
    pub(crate) fn add_paint_layer(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        if self.message.is_empty() {
            self.set_brush_enabled(true);
        }
    }

    pub(crate) fn paint_status(&self) -> Option<String> {
        let tool = self.active_paint_tool()?;
        let node = self.session.view_state().selected_layer?;
        let snapshot = self.session.snapshot()?;
        let name = layer_name(layer(&snapshot.graph, node)?.ordinal);
        let mut args = FluentArgs::new();
        args.set("layer", name);
        if tool == PaintTool::Clone {
            let status = match self.inspectors.clone.mode {
                CloneMode::Clone => "cloning-status",
                CloneMode::Heal => "healing-status",
            };
            return Some(labels::format(status, Some(&args)));
        }
        if tool == PaintTool::Eraser {
            return Some(labels::format("erasing-status", Some(&args)));
        }
        let paint = self.inspectors.paint.values();
        let channels: Vec<_> = [
            (MapKind::Albedo, paint.color.is_some()),
            (MapKind::Roughness, paint.roughness.is_some()),
            (MapKind::Metallic, paint.metallic.is_some()),
            (MapKind::Height, paint.height.is_some()),
        ]
        .into_iter()
        .filter(|(_, enabled)| *enabled)
        .map(|(map, _)| material_ui::labels::text(material_ui::map_label(map)))
        .collect();
        args.set(
            "channels",
            if channels.is_empty() {
                label("no-paint-channels")
            } else {
                channels.join(" + ")
            },
        );
        Some(labels::format("painting-status", Some(&args)))
    }

    /// Returns true when the Brush section replaces the base inspector.
    pub(crate) fn show_layers(&mut self, ui: &mut egui::Ui) -> bool {
        let snapshot = self.session.snapshot();
        let stack = snapshot
            .as_ref()
            .map(|s| layer_stack(&s.graph))
            .unwrap_or_default();
        let selected = self.session.view_state().selected_layer;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            ui.add_enabled_ui(snapshot.is_some(), |ui| {
                egui::ComboBox::from_id_salt("add-layer")
                    .width(90.)
                    .selected_text(format!("+ {}", label("add-layer")))
                    .show_ui(ui, |ui| {
                        if ui.button(label("paint-layer-type")).clicked() {
                            self.add_paint_layer();
                            ui.close();
                        }
                    });
            });
            for (icon, key) in [
                (Icon::Duplicate, "duplicate-layer"),
                (Icon::Folder, "folder-layer"),
            ] {
                ui.add_enabled_ui(false, |ui| {
                    studio::small_button(ui, icon, &label(key), false)
                })
                .inner
                .on_disabled_hover_text(label("faz2-tooltip"));
            }
            let delete = ui
                .add_enabled_ui(selected.is_some(), |ui| {
                    studio::small_button(ui, Icon::Delete, &label("delete-layer"), false)
                })
                .inner;
            if delete.clicked()
                && let Some(node) = selected
            {
                self.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
            }
            let more = ui
                .add_enabled_ui(selected.is_some() && stack.len() > 1, |ui| {
                    studio::small_button(ui, Icon::More, &label("more-layer"), false)
                })
                .inner;
            if let Some(node) = selected
                && let Some(index) = stack.iter().position(|id| *id == node)
            {
                egui::Popup::menu(&more).show(|ui| {
                    for (key, target) in [
                        (
                            "move-layer-up",
                            (index + 1 < stack.len()).then_some(index + 1),
                        ),
                        ("move-layer-down", index.checked_sub(1)),
                    ] {
                        if ui
                            .add_enabled(target.is_some(), egui::Button::new(label(key)))
                            .clicked()
                            && let Some(index) = target
                        {
                            self.action(UiAction::Request(CommandRequest::MoveLayer {
                                node,
                                index,
                            }));
                            ui.close();
                        }
                    }
                });
            }
        });
        let Some(snapshot) = snapshot else {
            ui.add_enabled(false, egui::Label::new(label("base-layer")));
            blend_picker(ui, None);
            return false;
        };
        for node in stack.into_iter().rev() {
            if let Some(data) = layer(&snapshot.graph, node) {
                self.layer_row(
                    ui,
                    Some(node),
                    &layer_name(data.ordinal),
                    data.visible,
                    data.opacity,
                );
            }
        }
        let map = snapshot.graph.selected_output_ref().port.map_kind();
        let state = self
            .session
            .view_state()
            .maps
            .get(&map)
            .copied()
            .unwrap_or_default();
        self.layer_row(ui, None, &label("base-layer"), state.visible, 1.);
        theme::separator(ui);
        theme::section_label(ui, label("paint-properties"));
        let Some((node, data)) = self
            .session
            .view_state()
            .selected_layer
            .and_then(|id| layer(&snapshot.graph, id).map(|data| (id, data)))
        else {
            blend_picker(ui, None);
            self.paint_tools(ui);
            return false;
        };
        self.inspectors.parameter_rects.clear();
        let mut opacity = data.opacity;
        let mut responses = Vec::new();
        ui.push_id(("opacity", node), |ui| {
            rows::float(
                ui,
                &label("opacity"),
                &mut opacity,
                0.0..=1.0,
                &mut responses,
            );
        });
        self.apply_parameter_responses(
            ui,
            ParameterAddress {
                node,
                parameter: ParameterId::LayerOpacity,
            },
            ParameterValue::Float(opacity),
            &responses,
        );
        if let Some(request) = blend_picker(ui, Some((node, data.blend))).inner {
            self.action(UiAction::Request(request));
        }
        ui.add_space(theme::SM);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let tool = match self.active_paint_tool() {
                Some(PaintTool::Eraser) => "tool-eraser",
                Some(PaintTool::Clone) => "tool-clone",
                _ => "tool-brush",
            };
            theme::panel_header(ui, label(tool))
                .default_open(true)
                .show_unindented(ui, |ui| self.layer_brush(ui, data.extent));
        });
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }
        true
    }

    fn layer_row(
        &mut self,
        ui: &mut egui::Ui,
        node: Option<NodeId>,
        name: &str,
        visible: bool,
        opacity: f32,
    ) {
        let selected = self.session.view_state().selected_layer == node;
        let mut frame = egui::Frame::group(ui.style()).inner_margin(theme::XS);
        if selected {
            frame.fill = theme::HOVER;
        }
        let row = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let eye = studio::small_button(ui, Icon::Eye, &label("visible"), visible);
                if eye.clicked() {
                    if let Some(node) = node {
                        self.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::LayerVisible,
                            },
                            value: ParameterValue::Bool(!visible),
                        });
                    } else if let Some(s) = self.session.snapshot() {
                        self.action(UiAction::Request(CommandRequest::SetVisible {
                            map: s.graph.selected_output_ref().port.map_kind(),
                            visible: !visible,
                        }));
                    }
                }
                if node.is_some() {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(20.), egui::Sense::hover());
                    for y in 0..4 {
                        for x in 0..4 {
                            let pos = rect.min + egui::vec2(x as f32, y as f32) * 5.;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(pos, egui::Vec2::splat(5.)),
                                0.,
                                egui::Color32::from_gray(if (x + y) % 2 == 0 { 100 } else { 170 }),
                            );
                        }
                    }
                }
                ui.label(name);
                ui.weak(format!("{:.0}%", opacity * 100.));
                eye.rect.right()
            })
            .inner
        });
        if selected {
            let rect = row.response.rect.shrink(1.);
            ui.painter().vline(
                rect.left() + 1.,
                rect.y_range().shrink(2.),
                egui::Stroke::new(2., theme::ACCENT),
            );
        }
        let mut select_rect = row.response.rect;
        select_rect.min.x = row.inner;
        let response = ui.interact(
            select_rect,
            ui.scope_id().with(("layer-row", node)),
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if response.has_focus() {
            ui.painter().rect_stroke(
                row.response.rect,
                theme::RADIUS,
                egui::Stroke::new(1., theme::TEXT),
                egui::StrokeKind::Inside,
            );
        }
        if response.clicked() && !selected {
            self.action(UiAction::Request(CommandRequest::SelectLayer { node }));
        }
    }

    fn layer_brush(&mut self, ui: &mut egui::Ui, extent: Extent) {
        let tool = self.active_paint_tool();
        if tool == Some(PaintTool::Clone) {
            let settings = &mut self.inspectors.clone;
            ui.horizontal(|ui| {
                ui.label(label("clone-mode"));
                for (mode, key) in [
                    (CloneMode::Clone, "mode-clone"),
                    (CloneMode::Heal, "mode-heal"),
                ] {
                    if theme::segment(ui, settings.mode == mode, label(key)).clicked() {
                        settings.mode = mode;
                    }
                }
            });
            if ui
                .checkbox(&mut settings.aligned, label("clone-aligned"))
                .changed()
            {
                settings.aligned_offset = None;
            }
        }
        let brush = &mut self.inspectors.brush;
        let mut size = diameter_px(brush.radius, extent);
        let max_size = max_diameter_px(extent);
        let mut responses = Vec::new();
        rows::uint_with_slider(
            ui,
            &label("brush-size-px"),
            &mut size,
            1..=max_size,
            max_size > 100,
            &mut responses,
        );
        if responses.iter().any(egui::Response::changed) {
            brush.radius = radius_uv(size, extent);
        }
        rows::float(
            ui,
            &label("brush-hardness"),
            &mut brush.hardness,
            0.0..=1.0,
            &mut responses,
        );
        rows::float(
            ui,
            &label("opacity"),
            &mut brush.opacity,
            0.0..=1.0,
            &mut responses,
        );
        if matches!(tool, Some(PaintTool::Eraser | PaintTool::Clone)) {
            return;
        }
        theme::separator(ui);
        ui.label(label("paint-channels"));
        let paint = &mut self.inspectors.paint;
        ui.horizontal(|ui| {
            ui.checkbox(&mut paint.color_on, label("paint-color"));
            ui.add_enabled_ui(paint.color_on, |ui| paint_color(ui, paint));
        });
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
            rows::channel_float(
                ui,
                &material_ui::labels::text(material_ui::map_label(map)),
                enabled,
                value,
            );
        }
    }
}

fn paint_color(ui: &mut egui::Ui, paint: &mut PaintSettings) {
    let mut srgb = paint.color.map(egui::ecolor::gamma_u8_from_linear_f32);
    if ui.color_edit_button_srgb(&mut srgb).changed() {
        paint.color = srgb.map(egui::ecolor::linear_f32_from_gamma_u8);
        paint.hex = format!("#{:02x}{:02x}{:02x}", srgb[0], srgb[1], srgb[2]);
    }
    let field = ui.add(
        egui::TextEdit::singleline(&mut paint.hex)
            .desired_width(72.)
            .char_limit(7),
    );
    if field.changed() {
        let hex = paint.hex.strip_prefix('#').unwrap_or(&paint.hex);
        if hex.len() == 6
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(rgb) = u32::from_str_radix(hex, 16)
        {
            let [_, r, g, b] = rgb.to_be_bytes();
            paint.color = [r, g, b].map(egui::ecolor::linear_f32_from_gamma_u8);
        }
    }
    if field.lost_focus() {
        let [r, g, b] = paint.color.map(egui::ecolor::gamma_u8_from_linear_f32);
        paint.hex = format!("#{r:02x}{g:02x}{b:02x}");
    }
}
