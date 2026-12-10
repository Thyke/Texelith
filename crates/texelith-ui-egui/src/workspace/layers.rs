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
    CloneMode, CommandRequest, Extent, Graph, InputPort, LayerBlend, MapKind, MaterialNodeParams,
    NodeId, OutputPort, PaintStroke, ParameterAddress, ParameterId, ParameterSchema,
    ParameterValue, SourceDescriptor, layer_stack,
};

const PAINT_CHANNELS: [(OutputPort, &str); 4] = [
    (OutputPort::Albedo, "C"),
    (OutputPort::Roughness, "R"),
    (OutputPort::Metallic, "M"),
    (OutputPort::Height, "H"),
];

pub(crate) struct Layer<'a> {
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub blend: LayerBlend,
    pub extent: Extent,
    pub strokes: &'a [PaintStroke],
    available_channels: [bool; 4],
}

impl Layer<'_> {
    pub(super) fn painted_channels(&self) -> [bool; 4] {
        let mut painted = [false; 4];
        for stroke in self.strokes.iter().filter(|stroke| !stroke.erase) {
            if stroke.clone.is_some() {
                return self.available_channels;
            }
            let values = stroke.paint;
            let channels = [
                values.color.is_some(),
                values.roughness.is_some(),
                values.metallic.is_some(),
                values.height.is_some(),
            ];
            for (index, lit) in painted.iter_mut().enumerate() {
                *lit |= channels[index] && self.available_channels[index];
            }
            if painted == self.available_channels {
                break;
            }
        }
        painted
    }
}

pub(crate) fn layer(graph: &Graph, node: NodeId) -> Option<Layer<'_>> {
    let node = graph.material_node(node)?;
    let MaterialNodeParams::PaintLayer {
        ordinal,
        opacity,
        visible,
        blend,
        extent,
        strokes,
        ..
    } = &node.params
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
        available_channels: PAINT_CHANNELS.map(|(port, _)| node.has_output(port)),
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Decal<'a> {
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub blend: LayerBlend,
    pub extent: Extent,
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub rotation: f32,
    pub wrap: bool,
    pub channels: [Option<f32>; 3],
    pub image: &'a SourceDescriptor,
}

pub(crate) fn photo_source(params: &MaterialNodeParams) -> Option<&SourceDescriptor> {
    match params {
        MaterialNodeParams::ColorSource(source) => Some(source),
        _ => None,
    }
}

pub(crate) fn decal(graph: &Graph, node: NodeId) -> Option<Decal<'_>> {
    let node = graph.material_node(node)?;
    let MaterialNodeParams::DecalLayer {
        ordinal,
        opacity,
        visible,
        blend,
        extent,
        center,
        size,
        rotation,
        wrap,
        roughness,
        metallic,
        height,
    } = &node.params
    else {
        return None;
    };
    let edge = node
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::DecalImage)?;
    let image = photo_source(&graph.material_node(edge.source.node)?.params)?;
    Some(Decal {
        ordinal: *ordinal,
        opacity: *opacity,
        visible: *visible,
        blend: *blend,
        extent: *extent,
        center: *center,
        size: *size,
        rotation: *rotation,
        wrap: *wrap,
        channels: [*roughness, *metallic, *height],
        image,
    })
}

pub(crate) fn decal_float_range(parameter: ParameterId) -> std::ops::RangeInclusive<f32> {
    let ParameterSchema::Float {
        min,
        max,
        min_exclusive,
        ..
    } = parameter.material_descriptor().value_schema
    else {
        unreachable!("decal numeric control requires a float parameter");
    };
    let min = if min_exclusive { min.next_up() } else { min };
    min..=max
}

fn layer_name(ordinal: u32, decal: bool) -> String {
    let mut args = FluentArgs::new();
    args.set("ordinal", ordinal);
    labels::format(
        if decal {
            "decal-layer-name"
        } else {
            "paint-layer-name"
        },
        Some(&args),
    )
}

enum LayerRow<'a> {
    Paint(Layer<'a>),
    Decal(Decal<'a>),
}

impl<'a> LayerRow<'a> {
    fn read(graph: &'a Graph, id: NodeId) -> Option<Self> {
        layer(graph, id)
            .map(Self::Paint)
            .or_else(|| decal(graph, id).map(Self::Decal))
    }

    fn metadata(&self) -> (u32, f32, bool, LayerBlend) {
        match self {
            Self::Paint(data) => (data.ordinal, data.opacity, data.visible, data.blend),
            Self::Decal(data) => (data.ordinal, data.opacity, data.visible, data.blend),
        }
    }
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

pub(crate) fn diameter_px(radius: f32, extent: Extent) -> u32 {
    let max = max_diameter_px(extent);
    (radius * max as f32).round().clamp(1., max as f32) as u32
}

pub(crate) fn radius_uv(diameter: u32, extent: Extent) -> f32 {
    diameter as f32 / max_diameter_px(extent) as f32
}

pub(crate) fn max_diameter_px(extent: Extent) -> u32 {
    2 * extent.width.max(extent.height)
}

impl Controls {
    fn browse_decal_image(&mut self, replace: Option<NodeId>) {
        #[cfg(test)]
        if let Some(path) = self.workspace.decal_picker_path.take() {
            self.request_decal_image(path, replace);
            return;
        }
        if self.native_files.enabled
            && let Some(path) = rfd::FileDialog::new()
                .set_title(label("decal-picker"))
                .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                .pick_file()
        {
            self.request_decal_image(path, replace);
        }
    }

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
        let mut args = FluentArgs::new();
        if tool == PaintTool::Transform {
            if self.session.view_state().tiles.random_rotation {
                return Some(label("transform-random-rotation"));
            }
            args.set(
                "layer",
                layer_name(decal(&snapshot.graph, node)?.ordinal, true),
            );
            return Some(labels::format("transform-status", Some(&args)));
        }
        args.set(
            "layer",
            layer_name(layer(&snapshot.graph, node)?.ordinal, false),
        );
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

    /// Returns true when the selected layer has editable properties.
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
                let menu = egui::ComboBox::from_id_salt("add-layer")
                    .width(90.)
                    .selected_text(format!("+ {}", label("add-layer")))
                    .show_ui(ui, |ui| {
                        if ui.button(label("paint-layer-type")).clicked() {
                            self.add_paint_layer();
                            ui.close();
                        }
                        if ui.button(label("decal-layer-type")).clicked() {
                            ui.close();
                            self.browse_decal_image(None);
                        }
                    });
                #[cfg(test)]
                {
                    self.workspace.layout.add_layer = Some(menu.response.rect);
                }
                #[cfg(not(test))]
                let _ = menu;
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
        for (index, &node) in stack.iter().enumerate().rev() {
            if let Some(data) = LayerRow::read(&snapshot.graph, node) {
                let row = self.layer_row(ui, Some((node, &data)), false);
                if let Some(source) = row.dnd_hover_payload::<LayerDrag>()
                    && source.node != node
                    && source.document_revision == self.session.document_revision()
                {
                    ui.painter().rect_stroke(
                        row.rect,
                        theme::RADIUS,
                        egui::Stroke::new(1., theme::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                    if row.dnd_release_payload::<LayerDrag>().is_some() {
                        self.action(UiAction::Request(CommandRequest::MoveLayer {
                            node: source.node,
                            index,
                        }));
                    }
                }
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
        self.layer_row(ui, None, state.visible);
        theme::separator(ui);
        theme::section_label(ui, label("paint-properties"));
        let Some((node, data)) = self
            .session
            .view_state()
            .selected_layer
            .and_then(|id| LayerRow::read(&snapshot.graph, id).map(|data| (id, data)))
        else {
            blend_picker(ui, None);
            self.paint_tools(ui);
            return false;
        };
        self.inspectors.parameter_rects.clear();
        let (_, mut opacity, _, blend) = data.metadata();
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
        if let Some(request) = blend_picker(ui, Some((node, blend))).inner {
            self.action(UiAction::Request(request));
        }
        if let LayerRow::Decal(decal) = data {
            self.decal_image_properties(ui, node, decal.image);
        }
        if self.active_paint_tool() == Some(PaintTool::Clone) {
            ui.weak(label("clone-source-hint"));
        }
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }
        true
    }

    fn decal_image_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        image: &SourceDescriptor,
    ) {
        theme::separator(ui);
        let filename = self
            .project_source_path(image)
            .and_then(std::path::Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| label("decal-image-unknown"));
        let mut args = FluentArgs::new();
        args.set("filename", filename);
        let image_label = labels::format("decal-image", Some(&args));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let response = ui.button(label("decal-replace"));
                #[cfg(test)]
                {
                    self.workspace.layout.replace_decal = Some(response.rect);
                }
                if response.clicked() {
                    self.browse_decal_image(Some(node));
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

    fn layer_row(
        &mut self,
        ui: &mut egui::Ui,
        layer: Option<(NodeId, &LayerRow<'_>)>,
        base_visible: bool,
    ) -> egui::Response {
        let node = layer.map(|(node, _)| node);
        let is_decal = matches!(layer, Some((_, LayerRow::Decal(_))));
        let (name, visible, opacity) = layer.map_or_else(
            || (label("base-layer"), base_visible, 1.),
            |(_, data)| {
                let (ordinal, opacity, visible, _) = data.metadata();
                (layer_name(ordinal, is_decal), visible, opacity)
            },
        );
        let channels = layer.and_then(|(_, data)| match data {
            LayerRow::Paint(paint) => Some(paint.painted_channels()),
            LayerRow::Decal(_) => None,
        });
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
                if is_decal {
                    let (icon, _) = ui
                        .allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover());
                    studio::paint_icon(ui, Icon::Image, icon.center(), theme::ICON, theme::TEXT);
                }
                if let Some(channels) = channels {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.label(&name);
                        channel_dots(ui, channels);
                    });
                } else {
                    ui.label(&name);
                }
                ui.weak(format!("{:.0}%", opacity * 100.));
                let grip = node.map(|_| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover())
                            .0
                    })
                    .inner
                });
                (eye.rect.right(), grip)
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
        select_rect.min.x = row.inner.0;
        if let Some(grip) = row.inner.1 {
            select_rect.max.x = grip.left();
        }
        let response = ui.interact(
            select_rect,
            ui.scope_id().with(("layer-row", node)),
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name));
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
        if let Some(channels) = channels {
            response.on_hover_text(channel_tooltip(channels));
        }
        if let (Some(node), Some(rect)) = (node, row.inner.1) {
            let grip = ui.interact(
                rect,
                ui.scope_id().with(("layer-grip", node)),
                egui::Sense::drag(),
            );
            grip.dnd_set_drag_payload(LayerDrag {
                node,
                document_revision: self.session.document_revision(),
            });
            if row.response.contains_pointer() || grip.dragged() {
                for y in [-4., 0., 4.] {
                    let center = rect.center() + egui::vec2(0., y);
                    ui.painter().hline(
                        center.x - theme::XS..=center.x + theme::XS,
                        center.y,
                        egui::Stroke::new(theme::ICON_STROKE, theme::SECONDARY),
                    );
                }
            }
            grip.on_hover_text(label("drag-layer"));
            #[cfg(test)]
            self.workspace.layout.layer_grips.insert(node, rect);
        }
        #[cfg(test)]
        self.workspace
            .layout
            .layer_rows
            .insert(node, row.response.rect);
        row.response
    }
}

struct LayerDrag {
    node: NodeId,
    document_revision: u64,
}

fn channel_dots(ui: &mut egui::Ui, painted: [bool; 4]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::XS;
        for ((_, letter), lit) in PAINT_CHANNELS.into_iter().zip(painted) {
            let color = if lit { theme::ACCENT } else { theme::SECONDARY };
            let (dot, _) =
                ui.allocate_exact_size(egui::Vec2::splat(theme::XS), egui::Sense::hover());
            ui.painter().circle_filled(
                dot.center(),
                theme::XS / 2.,
                if lit { theme::SUCCESS } else { theme::DISABLED },
            );
            ui.label(egui::RichText::new(letter).size(theme::SMALL).color(color));
        }
    });
}

fn channel_tooltip(painted: [bool; 4]) -> String {
    let names: Vec<_> = PAINT_CHANNELS
        .into_iter()
        .zip(painted)
        .filter(|(_, lit)| *lit)
        .map(|((port, _), _)| match port {
            OutputPort::Albedo => label("paint-color"),
            _ => material_ui::labels::text(material_ui::map_label(port.map_kind())),
        })
        .collect();
    let channels = if names.is_empty() {
        label("no-paint-channels")
    } else {
        names.join(", ")
    };
    format!("{}\n{channels}", label("layer-painted-channels"))
}

pub(super) fn paint_color(ui: &mut egui::Ui, paint: &mut PaintSettings) -> egui::Response {
    let mut color = egui::Rgba::from_rgb(paint.color[0], paint.color[1], paint.color[2]).into();
    let response = ui
        .add(
            egui::Button::new(" ")
                .fill(color)
                .min_size(egui::Vec2::splat(theme::ICON)),
        )
        .on_hover_text(label("paint-color"));
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if egui::color_picker::color_picker_color32(
                ui,
                &mut color,
                egui::color_picker::Alpha::Opaque,
            ) {
                let [r, g, b, _] = color.to_array();
                paint.color = [r, g, b].map(egui::ecolor::linear_f32_from_gamma_u8);
                paint.hex = format!("#{r:02x}{g:02x}{b:02x}");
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
        });
    response
}
