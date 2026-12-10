use super::{labels, studio};
use crate::command_adapter::UiAction;
use crate::controls::{Controls, LayerPhotoKind};
use crate::inspectors::{PaintSettings, PaintTool, rows};
use crate::material_ui;
use crate::theme;
use fluent_bundle::FluentArgs;
use labels::text as label;
use studio::Icon;
use texelith_core::{
    CloneMode, CommandId, CommandRequest, Extent, Graph, InputPort, LayerBlend, LayerId, LayerKind,
    MapKind, MaterialNodeParams, NodeId, OutputPort, OutputRef, PaintStroke, ParameterAddress,
    ParameterId, ParameterSchema, ParameterValue, SolidValues, SourceDescriptor, SurfaceMaps,
    SurfaceSource, layer_stack,
};

mod mix;
#[cfg(test)]
pub(crate) use mix::MaskRowRects;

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

pub(crate) fn layer_mask(graph: &Graph, layer: NodeId) -> Option<OutputRef> {
    graph
        .material_node(layer)?
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::Mask)
        .map(|edge| edge.source)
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

pub(crate) enum MaterialPropertiesSource {
    Photo(SourceDescriptor),
    Set(Box<SurfaceMaps<SourceDescriptor>>),
    Solid(SolidValues),
}

impl MaterialPropertiesSource {
    fn label(&self) -> &'static str {
        match self {
            Self::Photo(_) => "material-source-photo",
            Self::Set(_) => "material-source-set",
            Self::Solid(_) => "material-source-solid",
        }
    }
}

pub(crate) struct MaterialLayer {
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub height_blend: bool,
    pub offset: f32,
    pub softness: f32,
    pub height_scale: f32,
    pub cover_from_above: bool,
    pub wrap: f32,
    pub preserve_details: f32,
    pub source: MaterialPropertiesSource,
}

pub(crate) fn material_layer(
    session: &texelith_core::Session,
    node: NodeId,
) -> Option<MaterialLayer> {
    let layer = session.layer_document()?.layers.layer(LayerId(node.0))?;
    let LayerKind::Material {
        source,
        height_blend,
    } = &layer.kind
    else {
        return None;
    };
    let source = match source {
        SurfaceSource::Generated { photo, .. } => {
            MaterialPropertiesSource::Photo(photo.source.clone())
        }
        SurfaceSource::Imported(maps) => MaterialPropertiesSource::Set(Box::new(
            maps.try_map(|_, image| Ok::<_, std::convert::Infallible>(image.source.clone()))
                .unwrap(),
        )),
        SurfaceSource::Solid(values) => MaterialPropertiesSource::Solid(*values),
    };
    Some(MaterialLayer {
        ordinal: layer.ordinal,
        opacity: layer.opacity,
        visible: layer.visible,
        height_blend: height_blend.enabled,
        offset: height_blend.offset,
        softness: height_blend.softness,
        height_scale: height_blend.scale,
        cover_from_above: height_blend.cover_from_above,
        wrap: height_blend.wrap,
        preserve_details: height_blend.preserve_details,
        source,
    })
}

impl Controls {
    pub(crate) fn selected_material_layer(&self) -> bool {
        let Some(node) = self.session.view_state().selected_layer else {
            return false;
        };
        material_layer(&self.session, node).is_some()
    }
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

fn layer_name(ordinal: u32, key: &str) -> String {
    let mut args = FluentArgs::new();
    args.set("ordinal", ordinal);
    labels::format(key, Some(&args))
}

enum LayerRow<'a> {
    Paint(Layer<'a>),
    Decal(Decal<'a>),
    Material(MaterialLayer),
}

impl<'a> LayerRow<'a> {
    fn read(graph: &'a Graph, session: &texelith_core::Session, id: NodeId) -> Option<Self> {
        layer(graph, id)
            .map(Self::Paint)
            .or_else(|| decal(graph, id).map(Self::Decal))
            .or_else(|| material_layer(session, id).map(Self::Material))
    }

    fn metadata(&self) -> (&'static str, u32, f32, bool, Option<Icon>) {
        match self {
            Self::Paint(data) => (
                "paint-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                None,
            ),
            Self::Decal(data) => (
                "decal-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                Some(Icon::Image),
            ),
            Self::Material(data) => (
                "material-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                Some(Icon::Layers),
            ),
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
    pub(super) fn browse_layer_photo(&mut self, kind: LayerPhotoKind, replace: Option<NodeId>) {
        #[cfg(test)]
        if let Some(path) = self.workspace.layer_photo_picker_path.take() {
            self.request_layer_photo(kind, path, replace);
            return;
        }
        if self.native_files.enabled
            && let Some(path) = rfd::FileDialog::new()
                .set_title(label(match kind {
                    LayerPhotoKind::Decal => "decal-picker",
                    LayerPhotoKind::Material => "material-photo-picker",
                }))
                .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                .pick_file()
        {
            self.request_layer_photo(kind, path, replace);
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
                layer_name(decal(&snapshot.graph, node)?.ordinal, "decal-layer-name"),
            );
            return Some(labels::format("transform-status", Some(&args)));
        }
        args.set(
            "layer",
            layer_name(layer(&snapshot.graph, node)?.ordinal, "paint-layer-name"),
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

    pub(super) fn material_layer_available(&self) -> bool {
        self.session
            .availability()
            .iter()
            .any(|command| command.id == CommandId::AddMaterialLayer && command.enabled)
    }

    /// Why a material layer cannot be added right now.
    pub(super) fn material_layer_unavailable_hint(&self) -> String {
        let has_height = self.session.snapshot().is_some_and(|s| {
            s.graph
                .material_outputs()
                .is_some_and(|outputs| outputs.contains_key(&MapKind::Height))
        });
        label(if has_height {
            "material-layer-finish-edit"
        } else {
            "material-layer-needs-height"
        })
    }

    pub(super) fn add_material_solid(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        }));
    }

    /// The "+ Layer" menu shared by Paint and Mix: one list of layer kinds.
    pub(super) fn add_layer_menu(&mut self, ui: &mut egui::Ui) {
        let (menu, _) = egui::containers::menu::MenuButton::new(format!(
            "+ {}",
            label("add-layer")
        ))
        .ui(ui, |ui| {
            if ui.button(label("paint-layer-type")).clicked() {
                self.add_paint_layer();
                ui.close();
            }
            if ui.button(label("decal-layer-type")).clicked() {
                ui.close();
                self.browse_layer_photo(LayerPhotoKind::Decal, None);
            }
            let material = ui
                .add_enabled_ui(self.material_layer_available(), |ui| {
                    ui.menu_button(label("material-layer-type"), |ui| {
                        if ui.button(label("material-from-photo")).clicked() {
                            ui.close();
                            self.browse_layer_photo(LayerPhotoKind::Material, None);
                        }
                        if ui.button(label("material-from-set")).clicked() {
                            ui.close();
                            self.browse_material_set();
                        }
                        if ui.button(label("material-source-solid")).clicked() {
                            ui.close();
                            self.add_material_solid();
                        }
                    })
                    .response
                })
                .inner;
            let material = material.on_disabled_hover_text(self.material_layer_unavailable_hint());
            #[cfg(test)]
            {
                self.workspace.layout.add_material_enabled = material.enabled();
            }
            #[cfg(not(test))]
            let _ = material;
        });
        #[cfg(test)]
        {
            self.workspace.layout.add_layer = Some(menu.rect);
        }
        #[cfg(not(test))]
        let _ = menu;
    }

    /// Delete and the Move up/down menu, shared by Paint and Mix.
    pub(super) fn layer_selection_tools(&mut self, ui: &mut egui::Ui, stack: &[NodeId]) {
        let selected = self.session.view_state().selected_layer;
        let delete = ui
            .add_enabled_ui(selected.is_some(), |ui| {
                studio::small_button(ui, Icon::Delete, &label("delete-layer"), false)
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.delete_layer = Some(delete.rect);
        }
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
                        self.action(UiAction::Request(CommandRequest::MoveLayer { node, index }));
                        ui.close();
                    }
                }
            });
        }
    }

    /// Layer rows from the top of the stack down to the base, with drag reordering.
    /// `mix` selects the Mix row design (mask thumbnail, "base" row).
    pub(super) fn layer_rows(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &texelith_core::EvaluationSnapshot,
        stack: &[NodeId],
        mix: bool,
    ) {
        for (index, &node) in stack.iter().enumerate().rev() {
            if let Some(data) = LayerRow::read(&snapshot.graph, &self.session, node) {
                let mask = (mix && !matches!(data, LayerRow::Paint(_)))
                    .then(|| layer_mask(&snapshot.graph, node).is_some());
                let row = self.layer_row(ui, Some((node, &data)), false, mix, mask);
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
                // A library tile dropped on a row goes above that row.
                if mix
                    && row
                        .dnd_hover_payload::<super::library::LibraryDrag>()
                        .is_some()
                {
                    ui.painter().hline(
                        row.rect.x_range(),
                        row.rect.top(),
                        egui::Stroke::new(2., theme::ACCENT),
                    );
                    if let Some(entry) = row.dnd_release_payload::<super::library::LibraryDrag>() {
                        self.add_library_entry(*entry, Some(node));
                    }
                }
            }
        }
        let map = self.map_under_mask(snapshot.graph.selected_output_ref());
        let state = self
            .session
            .view_state()
            .maps
            .get(&map)
            .copied()
            .unwrap_or_default();
        self.layer_row(ui, None, state.visible, mix, None);
    }

    /// Returns true when the selected layer has editable properties.
    pub(crate) fn show_layers(&mut self, ui: &mut egui::Ui) -> bool {
        let snapshot = self.session.snapshot();
        let stack = snapshot
            .as_ref()
            .map(|s| layer_stack(&s.graph))
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            ui.add_enabled_ui(snapshot.is_some(), |ui| self.add_layer_menu(ui));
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
            self.layer_selection_tools(ui, &stack);
        });
        let Some(snapshot) = snapshot else {
            ui.add_enabled(false, egui::Label::new(label("base-layer")));
            blend_picker(ui, None);
            return false;
        };
        self.layer_rows(ui, &snapshot, &stack, false);
        theme::separator(ui);
        theme::section_label(ui, label("paint-properties"));
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }
        let Some((node, data)) = self.session.view_state().selected_layer.and_then(|id| {
            LayerRow::read(&snapshot.graph, &self.session, id).map(|data| (id, data))
        }) else {
            blend_picker(ui, None);
            self.paint_tools(ui);
            return false;
        };
        self.inspectors.parameter_rects.clear();
        if matches!(data, LayerRow::Material(_)) {
            // Blending and masks live in Mix; Paint keeps one place for each edit.
            self.edit_in_mix_link(ui);
            return true;
        }
        let (_, _, opacity, _, _) = data.metadata();
        self.layer_slider(
            ui,
            ParameterAddress {
                node,
                parameter: ParameterId::LayerOpacity,
            },
            "opacity",
            opacity,
            0.0..=1.0,
        );
        let blend = match &data {
            LayerRow::Paint(paint) => Some(paint.blend),
            LayerRow::Decal(decal) => Some(decal.blend),
            LayerRow::Material(_) => None,
        };
        if let Some(blend) = blend
            && let Some(request) = blend_picker(ui, Some((node, blend))).inner
        {
            self.action(UiAction::Request(request));
        }
        match data {
            LayerRow::Paint(_) => {}
            LayerRow::Decal(decal) => {
                self.layer_photo_properties(ui, node, LayerPhotoKind::Decal, decal.image);
                // The decal's transform and channel values stay here; its mask
                // is edited in Mix like every other mask.
                theme::separator(ui);
                theme::section_label(ui, label("mask-section"));
                self.edit_in_mix_link(ui);
            }
            // Returned above: material layers are edited in Mix.
            LayerRow::Material(_) => {}
        }
        if self.active_paint_tool() == Some(PaintTool::Clone) {
            ui.weak(label("clone-source-hint"));
        }
        true
    }

    fn layer_slider(
        &mut self,
        ui: &mut egui::Ui,
        address: ParameterAddress,
        key: &str,
        mut value: f32,
        range: std::ops::RangeInclusive<f32>,
    ) {
        let mut responses = Vec::new();
        ui.push_id((address.node, key), |ui| {
            rows::float(ui, &label(key), &mut value, range.clone(), &mut responses);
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

    fn material_layer_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        material: MaterialLayer,
    ) {
        match &material.source {
            MaterialPropertiesSource::Photo(photo) => {
                self.layer_photo_properties(ui, node, LayerPhotoKind::Material, photo)
            }
            MaterialPropertiesSource::Set(maps) => self.material_map_properties(ui, node, maps),
            MaterialPropertiesSource::Solid(values) => self.solid_properties(ui, node, *values),
        }
        theme::separator(ui);
        ui.strong(label("mix-blend-section"));
        let height_blend = ui
            .horizontal(|ui| {
                let text = label("material-height-blend");
                ui.label(&text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    layer_switch(ui, &text, material.height_blend)
                })
                .inner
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
        ui.add_enabled_ui(material.height_blend, |ui| {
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
            ] {
                self.layer_slider(ui, ParameterAddress { node, parameter }, key, value, range);
            }
        });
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
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let width = ui.available_width() / 2.;
            for (cover, key) in [
                (false, "material-fill-from-below"),
                (true, "material-cover-from-above"),
            ] {
                let selected = cover == material.cover_from_above;
                let text = egui::RichText::new(label(key)).color(if selected {
                    theme::ON_ACCENT
                } else {
                    theme::TEXT
                });
                let button = egui::Button::selectable(selected, text)
                    .frame_when_inactive(true)
                    .fill(if selected {
                        theme::ACCENT
                    } else {
                        theme::RAISED
                    });
                let response = ui.add_sized([width, theme::XL], button);
                #[cfg(test)]
                {
                    self.workspace.layout.height_directions[usize::from(cover)] =
                        Some(response.rect);
                }
                if response.clicked() && !selected {
                    self.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::CoverFromAbove,
                        },
                        value: ParameterValue::Bool(cover),
                    });
                }
            }
        });
        // Wrap and Preserve details only act in height-blend mode.
        ui.add_enabled_ui(material.height_blend, |ui| {
            for (parameter, key, value) in [
                (ParameterId::HeightWrap, "mix-wrap", material.wrap),
                (
                    ParameterId::PreserveDetails,
                    "mix-preserve-details",
                    material.preserve_details,
                ),
            ] {
                self.layer_slider(
                    ui,
                    ParameterAddress { node, parameter },
                    key,
                    value,
                    0.0..=1.0,
                );
            }
        });
        // The diagnostic eye: the viewport shows this layer's blend weight (white
        // where the layer covers) until it is switched off again.
        let showing = self.blend_view == Some(node);
        ui.horizontal(|ui| {
            let text = label("mix-show-blend");
            let eye = studio::small_button(ui, Icon::Eye, &text, showing)
                .on_hover_text(label("mix-show-blend-tip"));
            ui.label(&text);
            #[cfg(test)]
            {
                self.workspace.layout.blend_eye = Some(eye.rect);
            }
            if eye.clicked() {
                self.blend_view = (!showing).then_some(node);
            }
        });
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
        ui.weak(label("material-source-set"));
        for (channel, source) in maps.iter() {
            let channel_name =
                material_ui::labels::text(material_ui::map_label(channel.map_kind()));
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

    /// The source project of a baked set: its name, and "Update" when the
    /// project changed since the bake, or a note when it cannot be found
    /// (the layer keeps working from its cached maps either way).
    fn project_source_properties(&mut self, ui: &mut egui::Ui, node: NodeId) {
        let Some(name) = self.layer_source_name(node) else {
            return;
        };
        let state = self.layer_source_state(node);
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

    fn solid_properties(&mut self, ui: &mut egui::Ui, node: NodeId, values: SolidValues) {
        let mut color = values.albedo;
        let address = |parameter| ParameterAddress { node, parameter };
        ui.push_id((node, "solid-color"), |ui| {
            ui.horizontal(|ui| {
                ui.label(label("paint-color"));
                let hex_id = ui.scope_id().with("hex");
                let mut hex = ui
                    .data(|data| data.get_temp::<String>(hex_id))
                    .unwrap_or_else(|| color_hex(color));
                let response = color_swatch(ui, &mut color, &mut hex);
                if egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response)) {
                    ui.data_mut(|data| data.insert_temp(hex_id, hex));
                } else {
                    ui.data_mut(|data| data.remove::<String>(hex_id));
                }
            });
        });
        if color != values.albedo {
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
            self.layer_slider(ui, address(parameter), key, value, 0.0..=1.0);
        }
    }

    fn source_filename(&self, image: &SourceDescriptor) -> String {
        self.project_source_path(image)
            .and_then(std::path::Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| label("layer-photo-unknown"))
    }

    fn layer_photo_properties(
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
                LayerPhotoKind::Material => "material-photo",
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

    fn layer_row(
        &mut self,
        ui: &mut egui::Ui,
        layer: Option<(NodeId, &LayerRow<'_>)>,
        base_visible: bool,
        mix: bool,
        mask: Option<bool>,
    ) -> egui::Response {
        let node = layer.map(|(node, _)| node);
        let (name, visible, opacity, icon) = layer.map_or_else(
            || {
                // Mix names the base after the project file when there is one.
                let name = if mix {
                    self.projects
                        .path
                        .as_deref()
                        .map(crate::library::project_name)
                        .unwrap_or_else(|| label("mix-base-name"))
                } else {
                    label("base-layer")
                };
                (name, base_visible, 1., None)
            },
            |(node, data)| {
                let (key, ordinal, opacity, visible, icon) = data.metadata();
                // A layer baked from a library project carries its name.
                let name = mix
                    .then(|| self.layer_source_name(node))
                    .flatten()
                    .unwrap_or_else(|| layer_name(ordinal, key));
                (name, visible, opacity, icon)
            },
        );
        let source_state = node
            .filter(|_| mix)
            .and_then(|node| self.layer_source_state(node))
            .filter(|state| *state != crate::library::SourceState::Current);
        let channels = layer.and_then(|(_, data)| match data {
            LayerRow::Paint(paint) => Some(paint.painted_channels()),
            LayerRow::Decal(_) | LayerRow::Material(_) => None,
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
                            map: self.map_under_mask(s.graph.selected_output_ref()),
                            visible: !visible,
                        }));
                    }
                }
                if mix {
                    let mask_open = node.is_some() && self.workspace.mix_mask_view == node;
                    mix_thumbnail(ui, layer.map(|(_, data)| data));
                    let mask_rect =
                        mask.map(|has_mask| mix_mask_thumbnail(ui, mask_open, has_mask));
                    let grip = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let grip = node.map(|_| {
                                ui.allocate_exact_size(
                                    egui::Vec2::splat(theme::ICON),
                                    egui::Sense::hover(),
                                )
                                .0
                            });
                            if node.is_some() {
                                ui.weak(format!("{:.0}%", opacity * 100.));
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if let Some(state) = source_state {
                                        source_dot(ui, state);
                                    }
                                    ui.add(egui::Label::new(&name).truncate());
                                },
                            );
                            grip
                        })
                        .inner;
                    return RowParts {
                        eye_right: eye.rect.right(),
                        grip,
                        mask: mask_rect,
                    };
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
                if let Some(icon) = icon {
                    let (rect, _) = ui
                        .allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover());
                    studio::paint_icon(ui, icon, rect.center(), theme::ICON, theme::TEXT);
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
                RowParts {
                    eye_right: eye.rect.right(),
                    grip,
                    mask: None,
                }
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
        select_rect.min.x = row.inner.eye_right;
        if let Some(grip) = row.inner.grip {
            select_rect.max.x = grip.left();
        }
        let response = ui.interact(
            select_rect,
            ui.scope_id().with(("layer-row", node)),
            egui::Sense::click(),
        );
        // Created after the row, so it takes the click where the two overlap.
        if let (Some(node), Some(rect), Some(has_mask)) = (node, row.inner.mask, mask) {
            let action = label(if has_mask {
                "mix-mask-edit"
            } else {
                "mix-mask-add"
            });
            let thumb = ui
                .interact(
                    rect,
                    ui.scope_id().with(("mask-thumb", node)),
                    egui::Sense::click(),
                )
                .on_hover_text(&action)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            thumb.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &action));
            if thumb.clicked() {
                if has_mask {
                    self.open_mask_view(node);
                } else {
                    self.add_mask_and_open(node);
                }
            }
            #[cfg(test)]
            self.workspace.layout.mask_thumbs.insert(node, rect);
        }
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
        } else if let Some((_, LayerRow::Material(material))) = layer {
            response.on_hover_text(label(material.source.label()));
        }
        if let (Some(node), Some(rect)) = (node, row.inner.grip) {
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

/// The row dot of a project-linked layer: accent when its source project
/// changed (Update in Properties), red when the source is missing.
fn source_dot(ui: &mut egui::Ui, state: crate::library::SourceState) {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(theme::SM), egui::Sense::hover());
    let (color, tip) = match state {
        crate::library::SourceState::Missing => {
            (ui.visuals().error_fg_color, "library-source-missing")
        }
        _ => (theme::ACCENT, "library-source-changed"),
    };
    ui.painter()
        .circle_filled(rect.center(), theme::XS - 1., color);
    response.on_hover_text(label(tip));
}

fn layer_switch(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(34., 20.), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, active, label));
    let visuals = ui.style().interact(&response);
    let fill = if active {
        theme::ACCENT
    } else {
        visuals.bg_fill
    };
    ui.painter()
        .rect(rect, 10, fill, visuals.bg_stroke, egui::StrokeKind::Inside);
    let x = if active {
        rect.right() - 10.
    } else {
        rect.left() + 10.
    };
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7., theme::TEXT);
    response
}

struct LayerDrag {
    node: NodeId,
    document_revision: u64,
}

/// Rects a layer row reports for hit testing after the row is laid out.
struct RowParts {
    eye_right: f32,
    grip: Option<egui::Rect>,
    mask: Option<egui::Rect>,
}

const MIX_THUMB: f32 = theme::XL;

/// Placeholder thumbnail: a solid layer shows its colour, others a kind icon.
/// Real previews arrive with the library thumbnails (F-8b).
fn mix_thumbnail(ui: &mut egui::Ui, data: Option<&LayerRow<'_>>) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(MIX_THUMB), egui::Sense::hover());
    let solid = match data {
        Some(LayerRow::Material(MaterialLayer {
            source: MaterialPropertiesSource::Solid(values),
            ..
        })) => Some(values.albedo),
        _ => None,
    };
    if let Some([r, g, b]) = solid {
        let color = egui::Color32::from(egui::Rgba::from_rgb(r, g, b));
        ui.painter().rect_filled(rect, 4, color);
    } else {
        ui.painter().rect_filled(rect, 4, theme::RAISED);
        let icon = match data {
            None => Icon::Layers,
            Some(row) => row.metadata().4.unwrap_or(Icon::Brush),
        };
        studio::paint_icon(ui, icon, rect.center(), theme::ICON, theme::SECONDARY);
    }
    ui.painter().rect_stroke(
        rect,
        4,
        egui::Stroke::new(1., theme::SEPARATOR),
        egui::StrokeKind::Inside,
    );
    rect
}

/// Placeholder mask thumbnail until real previews exist: a grey ramp for a
/// layer with a mask (outlined while the mask view is open), and an empty
/// outlined slot, where "+ Mask" lives, for a layer without one.
fn mix_mask_thumbnail(ui: &mut egui::Ui, open: bool, has_mask: bool) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(MIX_THUMB), egui::Sense::hover());
    if !has_mask {
        ui.painter().rect_filled(rect, 2, theme::PANEL);
        ui.painter().rect_stroke(
            rect,
            2,
            egui::Stroke::new(1., theme::DISABLED),
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        let arm = theme::XS;
        let stroke = egui::Stroke::new(theme::ICON_STROKE, theme::SECONDARY);
        ui.painter()
            .hline(center.x - arm..=center.x + arm, center.y, stroke);
        ui.painter()
            .vline(center.x, center.y - arm..=center.y + arm, stroke);
        return rect;
    }
    let cell = MIX_THUMB / 4.;
    for y in 0..4 {
        for x in 0..4 {
            let min = rect.min + egui::vec2(x as f32, y as f32) * cell;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(min, egui::Vec2::splat(cell)),
                0.,
                egui::Color32::from_gray(30 + 32 * (x + y) as u8),
            );
        }
    }
    let stroke = if open {
        egui::Stroke::new(1.5, theme::ACCENT)
    } else {
        egui::Stroke::new(1., theme::SEPARATOR)
    };
    ui.painter()
        .rect_stroke(rect, 2, stroke, egui::StrokeKind::Inside);
    rect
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
    color_swatch(ui, &mut paint.color, &mut paint.hex)
}

fn color_hex(rgb: [f32; 3]) -> String {
    let [r, g, b] = rgb.map(egui::ecolor::gamma_u8_from_linear_f32);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn color_swatch(ui: &mut egui::Ui, rgb: &mut [f32; 3], hex: &mut String) -> egui::Response {
    let mut color = egui::Rgba::from_rgb(rgb[0], rgb[1], rgb[2]).into();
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
                *rgb = [r, g, b].map(egui::ecolor::linear_f32_from_gamma_u8);
                *hex = format!("#{r:02x}{g:02x}{b:02x}");
            }
            let field = ui.add(
                egui::TextEdit::singleline(hex)
                    .desired_width(72.)
                    .char_limit(7),
            );
            if field.changed() {
                let hex = hex.strip_prefix('#').unwrap_or(hex);
                if hex.len() == 6
                    && hex.bytes().all(|b| b.is_ascii_hexdigit())
                    && let Ok(parsed) = u32::from_str_radix(hex, 16)
                {
                    let [_, r, g, b] = parsed.to_be_bytes();
                    *rgb = [r, g, b].map(egui::ecolor::linear_f32_from_gamma_u8);
                }
            }
            if field.lost_focus() {
                *hex = color_hex(*rgb);
            }
        });
    response
}
