//! Mix mode's right column: layers with mask thumbnails, then the properties
//! of the selection, or the mask stack when a mask thumbnail was opened.
use super::*;
use std::ops::RangeInclusive;
use texelith_core::{
    CurvatureMode, GradientStop, LayerMaskChannel, MaskChannel, MaskComponent, MaskItem,
    MaskItemEdit, MaskItemKind, MaskModifier, MaskOp, NoiseKind,
};

/// Where a mask row put its controls, for tests that click them.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct MaskRowRects {
    pub id: u64,
    pub row: egui::Rect,
    pub eye: egui::Rect,
    pub name: egui::Rect,
    pub trash: egui::Rect,
    pub grip: egui::Rect,
    pub op: Option<egui::Rect>,
    /// A Paint item's Clear button.
    pub clear: Option<egui::Rect>,
}

const OPS: [(MaskOp, &str); 6] = [
    (MaskOp::Normal, "mask-op-normal"),
    (MaskOp::Add, "mask-op-add"),
    (MaskOp::Subtract, "mask-op-subtract"),
    (MaskOp::Multiply, "mask-op-multiply"),
    (MaskOp::Max, "mask-op-max"),
    (MaskOp::Min, "mask-op-min"),
];

pub(super) const NOISES: [(NoiseKind, &str); 3] = [
    (NoiseKind::Value, "mask-noise-value"),
    (NoiseKind::Perlin, "mask-noise-perlin"),
    (NoiseKind::Worley, "mask-noise-worley"),
];

const REMAP_PRESETS: [(usize, &str); 5] = [
    (0, "mask-remap-identity"),
    (1, "mask-invert"),
    (2, "mask-remap-band"),
    (3, "mask-remap-steps"),
    (4, "mask-remap-smooth-s"),
];

const CURVATURES: [(CurvatureMode, &str); 2] = [
    (CurvatureMode::Edges, "mask-edges"),
    (CurvatureMode::Cavities, "mask-cavities"),
];

struct MaskSlider {
    key: &'static str,
    value: f32,
    range: RangeInclusive<f32>,
}

impl MaskSlider {
    fn new(key: &'static str, value: f32, range: RangeInclusive<f32>) -> Self {
        Self { key, value, range }
    }
}

/// Dragging a mask row's grip onto another row moves it there.
struct MaskDrag {
    node: NodeId,
    id: u64,
    document_revision: u64,
}

impl Controls {
    fn browse_mask_image(&mut self, node: NodeId, replace: Option<u64>) {
        #[cfg(test)]
        if let Some(path) = self.workspace.layer_photo_picker_path.take() {
            self.request_mask_image(node, replace, path);
            return;
        }
        if self.native_files.enabled
            && let Some(path) = rfd::FileDialog::new()
                .set_title(label("mask-image"))
                .add_filter("PNG / JPEG / EXR", &["png", "jpg", "jpeg", "exr"])
                .pick_file()
        {
            self.request_mask_image(node, replace, path);
        }
    }
    pub(crate) fn empty_mix(&self) -> bool {
        self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix
            && !self.session.has_document()
    }

    pub(crate) fn start_mix(&mut self, base: SolidValues, extent: u32) {
        self.action(UiAction::Request(CommandRequest::NewMix { base, extent }));
        if self.session.has_document() && self.message.is_empty() {
            self.action(UiAction::Request(CommandRequest::SetMesh {
                mesh: texelith_core::PreviewMesh::Plane,
            }));
        }
    }

    pub(crate) fn mix_start_card(&mut self, ui: &mut egui::Ui) {
        let bounds = ui.available_rect_before_wrap();
        ui.vertical_centered(|ui| {
            ui.add_space((bounds.height() * 0.4).max(theme::SM));
            ui.weak(label("mix-start-hint"));
            ui.horizontal_wrapped(|ui| {
                let extent = self.workspace.mix_extent.get_or_insert(2048);
                egui::ComboBox::from_id_salt("new-mix-extent")
                    .selected_text(format!("{}K", *extent / 1024))
                    .show_ui(ui, |ui| {
                        for size in [1024, 2048, 4096] {
                            ui.selectable_value(extent, size, format!("{}K", size / 1024));
                        }
                    })
                    .response
                    .on_hover_text(label("resolution"));
                if ui.button(label("mix-start")).clicked() {
                    self.input_action(crate::input_locale::InputAction::NewMix);
                }
                if ui.button(label("mix-from-photo")).clicked() {
                    self.browse_layer_photo(LayerPhotoKind::Material, None);
                }
            });
        });
    }

    pub(crate) fn show_mix_panel(&mut self, ui: &mut egui::Ui) {
        self.inspectors.parameter_rects.clear();
        let scroll = egui::ScrollArea::vertical()
            .id_salt("mix-panel")
            .show(ui, |ui| self.mix_panel(ui));
        self.workspace.layout.mix_panel = Some(scroll.inner_rect);
    }

    pub(crate) fn mix_tool_strip(&mut self, ui: &egui::Ui, pos: egui::Pos2) {
        let area = egui::Area::new(ui.scope_id().with("mix-tools"))
            .order(ui.layer_id().order)
            .fixed_pos(pos)
            .movable(false)
            .default_size(egui::Vec2::ZERO);
        ui.ctx().set_sublayer(ui.layer_id(), area.layer());
        let strip = area.show(ui.ctx(), |ui| {
            if ui.is_sizing_pass() {
                ui.ctx()
                    .request_discard("size Mix tools before presentation");
            }
            ui.spacing_mut().item_spacing.y = theme::SM;
            let select = studio::tool_button(
                ui,
                Icon::Select,
                &label("tool-select-shortcut"),
                self.active_paint_tool().is_none(),
            );
            self.workspace.layout.mix_tools[0] = Some(select.rect);
            if select.clicked() {
                self.input_action(crate::input_locale::InputAction::SelectMixTool);
            }
            for (index, (icon, tool, tip)) in [
                (Icon::Brush, PaintTool::Brush, "tool-brush-shortcut"),
                (Icon::Eraser, PaintTool::Eraser, "tool-eraser-shortcut"),
                (Icon::Fill, PaintTool::Fill, "tool-fill-shortcut"),
                (Icon::Clone, PaintTool::Clone, "tool-clone-shortcut"),
                (
                    Icon::Transform,
                    PaintTool::Transform,
                    "tool-transform-shortcut",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let enabled = self.paint_tool_enabled(tool);
                if index >= 3 && !enabled {
                    continue;
                }
                let tooltip = label(tip);
                let active = self.active_paint_tool() == Some(tool);
                let response = ui
                    .add_enabled_ui(enabled, |ui| {
                        studio::tool_button(ui, icon, &tooltip, active)
                    })
                    .inner;
                let hint = self.paint_tool_hint(tool).map_or_else(
                    || tooltip.clone(),
                    |hint| format!("{tooltip}\n{}", label(hint)),
                );
                let response = response.on_disabled_hover_text(hint);
                if index < 3 {
                    self.workspace.layout.mix_tools[index + 1] = Some(response.rect);
                }
                if response.clicked() {
                    if active {
                        self.set_paint_tool(None);
                    } else {
                        self.select_paint_tool_shortcut(tool);
                    }
                }
            }
        });
        self.workspace.layout.tool_rail = Some(strip.response.rect);
    }

    pub(crate) fn layer_properties_available(&self) -> bool {
        use texelith_core::WorkspaceMode;
        let mode = self.session.view_state().workspace;
        matches!(mode, WorkspaceMode::Mix | WorkspaceMode::Paint)
    }

    pub(in crate::workspace) fn mix_panel(&mut self, ui: &mut egui::Ui) {
        let revision = self.session.document_revision();
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        self.sync_mask_view(&snapshot.graph);
        ui.horizontal(|ui| {
            let actions = label("layer-actions");
            let compact = ui.available_width() < 240.;
            ui.heading(label("layers"));
            ui.menu_button(if compact { "⋯" } else { &actions }, |ui| {
                let reason = self.flatten_disabled(None);
                let button =
                    ui.add_enabled(reason.is_none(), egui::Button::new(label("flatten-all")));
                if let Some(reason) = reason {
                    button.on_disabled_hover_text(reason);
                } else if button.clicked() {
                    self.library.flatten.confirm = Some(self.session.document_revision());
                    ui.close();
                }
            })
            .response
            .on_hover_text(actions);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.inspector_toggle(ui, true);
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            self.add_layer_menu(ui);
            self.layer_selection_tools(ui, snapshot.graph.material_nodes().len());
        });
        if let Some(revision) = self.library.flatten.confirm {
            if revision != self.session.document_revision() {
                self.library.flatten.confirm = None;
            } else {
                egui::Modal::new(egui::Id::unique("flatten-all-confirm")).show(ui.ctx(), |ui| {
                    ui.heading(label("flatten-all"));
                    ui.label(label("flatten-confirm"));
                    ui.horizontal(|ui| {
                        if ui.button(label("library-bake-cancel")).clicked() {
                            self.library.flatten.confirm = None;
                        }
                        if ui.button(label("flatten-all")).clicked() {
                            self.library.flatten.confirm = None;
                            self.request_flatten(None, label("layers"));
                        }
                    });
                });
            }
        }
        let snapshot = if self.session.document_revision() != revision {
            self.session.snapshot().unwrap_or(snapshot)
        } else {
            snapshot
        };
        let snapshot = self.layer_rows_snapshot(ui, snapshot, true);
        self.smart_name_field(ui);
        self.sync_mask_view(&snapshot.graph);
        theme::separator(ui);
        self.layer_properties_or_mask(ui, &snapshot.graph);
        // A row opened or closed this frame retargets the brush right away.
        self.sync_mask_paint();
    }

    fn smart_name_field(&mut self, ui: &mut egui::Ui) {
        let Some((node, revision, mut name)) = self.library.smart.naming.take() else {
            return;
        };
        if revision != self.session.document_revision() {
            return;
        }
        let mut submit = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .hint_text(label("smart-name"))
                    .desired_width(120.),
            );
            submit = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            submit |= ui.button(label("smart-save")).clicked();
            cancel =
                ui.small_button("×").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        if submit {
            match self.save_smart(node, &name) {
                Ok(()) => return,
                Err(error) => self.library.feedback = error,
            }
        }
        if !cancel {
            self.library.smart.naming = Some((node, revision, name));
        }
    }

    /// The selected layer's open mask row, when it is a Paint component: the
    /// brush and the eraser paint it.
    pub(crate) fn mask_paint_target(&self) -> Option<(NodeId, u64)> {
        let view = self.session.view_state();
        let node = self.workspace.mix_mask_view?;
        if !self.layer_properties_available() || view.selected_layer != Some(node) {
            return None;
        }
        let item = self.workspace.mix_mask_item?;
        let document = self.session.layer_document()?;
        let stack = document.layers.layer(LayerId(node.0))?.mask.as_ref()?;
        stack.paint_node(item).map(|_| (node, item))
    }

    /// Entering a Paint row picks the brush and shows the layer's mask in the
    /// viewport; leaving it puts the tool down and restores the map.
    pub(crate) fn sync_mask_paint(&mut self) {
        let target = self.mask_paint_target();
        let previous = self.workspace.mask_paint;
        if target == previous {
            return;
        }
        self.workspace.mask_paint = target;
        let same_layer = matches!((previous, target), (Some((a, _)), Some((b, _))) if a == b);
        if !same_layer && std::mem::take(&mut self.workspace.mask_paint_view) {
            self.end_mask_view();
        }
        let Some((node, _)) = target else {
            if matches!(
                self.inspectors.paint_tool,
                Some(PaintTool::Brush | PaintTool::Eraser | PaintTool::Fill)
            ) {
                self.set_paint_tool(None);
            }
            return;
        };
        if !same_layer
            && let Some(snapshot) = self.session.snapshot()
            && let Some(output) = layer_mask(&snapshot.graph, node)
            && snapshot.graph.selected_output_ref() != output
        {
            self.select_mask_view(output);
            self.workspace.mask_paint_view = self.message.is_empty();
        }
        if !matches!(
            self.active_paint_tool(),
            Some(PaintTool::Brush | PaintTool::Eraser | PaintTool::Fill)
        ) {
            self.set_paint_tool(Some(PaintTool::Brush));
        }
    }

    /// The selected layer, in Mix, when it can carry a mask.
    pub(crate) fn paint_mask_layer(&self) -> Option<NodeId> {
        let view = self.session.view_state();
        if !self.layer_properties_available() {
            return None;
        }
        let node = view.selected_layer?;
        let layer = self
            .session
            .layer_document()?
            .layers
            .layer(LayerId(node.0))?;
        (!matches!(layer.kind, LayerKind::Paint { .. })).then_some(node)
    }

    /// N and Alt+N: add a white or black Paint component to the selected
    /// layer's mask (creating the mask), open it and pick the brush.
    pub(crate) fn add_paint_mask(&mut self, white: bool) {
        if !self.layer_properties_available() {
            return;
        }
        let Some(node) = self.paint_mask_layer() else {
            self.message = label("mask-paint-needs-layer");
            return;
        };
        let history = self.session.history();
        if history.active_gesture.is_some() || history.active_stroke.is_some() {
            return;
        }
        let items = self.mask_items(node);
        let id = items.iter().map(|item| item.id).max().map_or(1, |m| m + 1);
        let first = !items
            .iter()
            .any(|item| matches!(item.kind, MaskItemKind::Component { .. }));
        self.mask_edit(
            node,
            MaskItemEdit::Add {
                id,
                index: items.len(),
                kind: paint_component(white, first),
            },
        );
        if self.message.is_empty() {
            self.workspace.inspector_open = Some(true);
            self.open_mask_view(node);
            self.workspace.mix_mask_item = Some(id);
            self.sync_mask_paint();
        }
    }

    /// The mask view belongs to the selected layer and ends with its mask.
    fn sync_mask_view(&mut self, graph: &Graph) {
        let selected = self.session.view_state().selected_layer;
        if let Some(open) = self.workspace.mix_mask_view
            && (selected != Some(open) || layer_mask(graph, open).is_none())
        {
            self.workspace.mix_mask_view = None;
        }
        if self.workspace.mix_mask_view.is_none() {
            self.workspace.mix_mask_item = None;
        }
    }

    /// Select the layer and show its mask in the Properties area.
    pub(in crate::workspace) fn open_mask_view(&mut self, node: NodeId) {
        if self.session.view_state().selected_layer != Some(node) {
            self.action(UiAction::Request(CommandRequest::SelectLayer {
                node: Some(node),
            }));
        }
        if self.session.view_state().selected_layer == Some(node) {
            self.workspace.mix_mask_view = Some(node);
        }
    }

    /// "+ Mask": add the mask, then show it.
    pub(in crate::workspace) fn add_mask_and_open(&mut self, node: NodeId) {
        self.action(UiAction::Request(CommandRequest::AddMask { node }));
        if self.message.is_empty() {
            self.open_mask_view(node);
        }
    }

    pub(super) fn layer_properties_or_mask(&mut self, ui: &mut egui::Ui, graph: &Graph) {
        self.sync_mask_view(graph);
        if self.workspace.mix_mask_view.is_some() {
            self.mix_mask_panel(ui, graph);
            return;
        }
        ui.heading(label("paint-properties"));
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }
        let selected = self.session.view_state().selected_layer;
        let Some((node, data)) =
            selected.and_then(|id| LayerRow::read(graph, &self.session, id).map(|data| (id, data)))
        else {
            self.base_properties(ui);
            return;
        };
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
            LayerRow::Material(_) | LayerRow::Group { .. } => None,
        };
        if let Some(blend) = blend
            && let Some(request) = blend_picker(ui, Some((node, blend))).inner
        {
            self.action(UiAction::Request(request));
        }
        let supports_mask = !matches!(data, LayerRow::Paint(_));
        match data {
            LayerRow::Paint(_) => {
                if self.active_paint_tool() == Some(PaintTool::Clone) {
                    ui.weak(label("clone-source-hint"));
                }
            }
            LayerRow::Decal(decal) => {
                self.layer_photo_properties(ui, node, LayerPhotoKind::Decal, decal.image);
            }
            LayerRow::Material(material) => self.material_layer_properties(ui, node, material),
            LayerRow::Group { .. } => {}
        }
        if supports_mask {
            let mut args = fluent_bundle::FluentArgs::new();
            args.set("count", self.mask_items(node).len() as i64);
            let title = crate::workspace::labels::format("mix-mask-section-count", Some(&args));
            let section = egui::CollapsingHeader::new(title)
                .id_salt("mix-mask-section")
                .show(ui, |ui| self.mix_mask_row(ui, graph, node));
            self.workspace.layout.property_sections[2] = Some((
                section.header_response.rect,
                section.body_returned.is_some(),
            ));
        }
    }

    fn base_properties(&mut self, ui: &mut egui::Ui) {
        if let Some((node, values)) = self
            .session
            .layer_document()
            .and_then(|doc| doc.base_solid())
        {
            self.solid_properties(ui, node, values);
        }
    }

    /// One row in Properties that reaches the mask, whether or not one exists.
    fn mix_mask_row(&mut self, ui: &mut egui::Ui, graph: &Graph, node: NodeId) {
        theme::separator(ui);
        let has_mask = layer_mask(graph, node).is_some();
        ui.horizontal(|ui| {
            self.mask_preset_menu(ui, node, has_mask);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = ui.button(label(if has_mask {
                    "mix-mask-edit"
                } else {
                    "mix-mask-add"
                }));
                self.workspace.layout.mask_button = Some(button.rect);
                if !button.clicked() {
                    return;
                }
                if has_mask {
                    self.open_mask_view(node);
                } else {
                    self.add_mask_and_open(node);
                }
            });
        });
    }

    fn mask_items(&self, node: NodeId) -> Vec<MaskItem> {
        self.session
            .layer_document()
            .and_then(|document| document.layers.layer(LayerId(node.0)))
            .and_then(|layer| layer.mask.as_ref())
            .map(|mask| mask.items.clone())
            .unwrap_or_default()
    }

    fn mask_edit(&mut self, node: NodeId, edit: MaskItemEdit) {
        self.action(UiAction::Request(CommandRequest::EditMaskItem {
            node,
            edit,
        }));
    }

    /// The mask stack: one row per component or modifier, top to bottom in the
    /// order the mask is built, with one row's parameters open at a time.
    fn mix_mask_panel(&mut self, ui: &mut egui::Ui, graph: &Graph) {
        let Some(node) = self.workspace.mix_mask_view else {
            return;
        };
        self.workspace.layout.mask_drop =
            Some(ui.available_rect_before_wrap().intersect(ui.clip_rect()));
        ui.horizontal_wrapped(|ui| {
            let back = ui.button(label("mix-mask-back"));
            self.workspace.layout.mask_back = Some(back.rect);
            if back.clicked() {
                self.workspace.mix_mask_view = None;
            }
            let mut args = FluentArgs::new();
            args.set("layer", self.flatten_layer_name(node));
            let heading = labels::format("mask-of-layer", Some(&args));
            ui.add(egui::Label::new(egui::RichText::new(&heading).strong()).truncate())
                .on_hover_text(heading);
            self.mask_preset_menu(ui, node, true);
        });
        if self.workspace.mix_mask_view.is_none() {
            return;
        }
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }
        let items = self.mask_items(node);
        if self
            .workspace
            .mix_mask_item
            .is_some_and(|open| !items.iter().any(|item| item.id == open))
        {
            self.workspace.mix_mask_item = None;
        }
        let has_height = graph.material_node(node).is_some_and(|owner| {
            owner
                .inputs
                .iter()
                .any(|edge| edge.port == InputPort::Height)
        });
        let revision = self.session.document_revision();
        #[cfg(test)]
        self.workspace.layout.mask_rows.clear();
        if items.is_empty() {
            ui.weak(label("mask-empty"));
        }
        for (index, item) in items.iter().enumerate() {
            let row = self.mask_item_row(ui, graph, node, item, has_height);
            if let Some(source) = row.dnd_hover_payload::<MaskDrag>()
                && source.node == node
                && source.id != item.id
                && source.document_revision == revision
            {
                ui.painter().rect_stroke(
                    row.rect,
                    theme::RADIUS,
                    egui::Stroke::new(1., theme::ACCENT),
                    egui::StrokeKind::Inside,
                );
                if row.dnd_release_payload::<MaskDrag>().is_some() {
                    self.mask_edit(
                        node,
                        MaskItemEdit::Move {
                            id: source.id,
                            index,
                        },
                    );
                }
            }
        }
        ui.add_space(theme::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            self.mask_add_menu(ui, node, &items, has_height, true);
            self.mask_add_menu(ui, node, &items, has_height, false);
        });
        theme::separator(ui);
        let remove = ui.button(label("mask-remove"));
        #[cfg(test)]
        {
            self.workspace.layout.mask_remove = Some(remove.rect);
        }
        if remove.clicked() {
            self.action(UiAction::Request(CommandRequest::RemoveMask { node }));
        }
    }

    /// "+ Component" and "+ Modifier": the menus that append to the stack.
    fn mask_add_menu(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        items: &[MaskItem],
        has_height: bool,
        component: bool,
    ) {
        let first = !items
            .iter()
            .any(|item| matches!(item.kind, MaskItemKind::Component { .. }));
        let entries = if component {
            component_entries(first, self.session.model_binding().is_some())
        } else {
            modifier_entries()
        };
        let (menu, _) = egui::containers::menu::MenuButton::new(label(if component {
            "mask-add-component"
        } else {
            "mask-add-modifier"
        }))
        .ui(ui, |ui| {
            if component {
                for (white, key, shortcut) in [
                    (true, "mask-add-paint-white", "N"),
                    (false, "mask-add-paint-black", "Alt+N"),
                ] {
                    if ui
                        .add(egui::Button::new(label(key)).shortcut_text(shortcut))
                        .clicked()
                    {
                        self.add_paint_mask(white);
                        ui.close();
                    }
                }
                if ui.button(label("mask-image")).clicked() {
                    self.browse_mask_image(node, None);
                    ui.close();
                }
                let targets: Vec<_> = self
                    .session
                    .layer_document()
                    .into_iter()
                    .flat_map(|doc| {
                        doc.layers.mask_targets(LayerId(node.0)).map(|layer| {
                            let (key, _) = target_label(layer);
                            (
                                layer.id,
                                self.display_layer_name(layer.id.node(), layer.ordinal, key),
                            )
                        })
                    })
                    .collect();
                ui.add_enabled_ui(!targets.is_empty(), |ui| {
                    ui.menu_button(label("mask-from-layer"), |ui| {
                        for (target, name) in targets {
                            let button = ui.button(name);
                            #[cfg(test)]
                            self.workspace
                                .layout
                                .mask_targets
                                .insert(target, button.rect);
                            if button.clicked() {
                                let id = items
                                    .iter()
                                    .map(|i| i.id)
                                    .max()
                                    .unwrap_or(0)
                                    .saturating_add(1);
                                let kind = MaskItemKind::Component {
                                    source: MaskComponent::Layer {
                                        layer: target,
                                        channel: LayerMaskChannel::Coverage,
                                    },
                                    op: if first {
                                        MaskOp::Normal
                                    } else {
                                        MaskOp::Multiply
                                    },
                                    opacity: 1.0,
                                };
                                self.mask_edit(
                                    node,
                                    MaskItemEdit::Add {
                                        id,
                                        index: items.len(),
                                        kind,
                                    },
                                );
                                if self.message.is_empty() {
                                    self.workspace.mix_mask_item = Some(id);
                                }
                                ui.close();
                            }
                        }
                    })
                });
            }
            for (text, kind, needs_height) in entries {
                let response = ui
                    .add_enabled(!needs_height || has_height, egui::Button::new(text))
                    .on_disabled_hover_text(label("mask-needs-height"));
                if response.clicked() {
                    let id = items.iter().map(|item| item.id).max().map_or(1, |m| m + 1);
                    self.mask_edit(
                        node,
                        MaskItemEdit::Add {
                            id,
                            index: items.len(),
                            kind,
                        },
                    );
                    if self.message.is_empty() {
                        self.workspace.mix_mask_item = Some(id);
                    }
                    ui.close();
                }
            }
        });
        #[cfg(test)]
        {
            self.workspace.layout.mask_add[usize::from(!component)] = Some(menu.rect);
        }
        #[cfg(not(test))]
        let _ = menu;
    }

    /// One row: eye, preview, name, grip and trash; a component also shows its
    /// operation and opacity underneath. Clicking the name opens its parameters.
    fn mask_item_row(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
        node: NodeId,
        item: &MaskItem,
        has_height: bool,
    ) -> egui::Response {
        let expanded = self.workspace.mix_mask_item == Some(item.id);
        let target = item.kind.layer_target();
        let target_info = target
            .and_then(|id| self.session.layer_document()?.layers.layer(id))
            .map(|layer| {
                let (key, icon) = target_label(layer);
                (
                    self.display_layer_name(layer.id.node(), layer.ordinal, key),
                    icon,
                )
            });
        let name = match &item.kind {
            MaskItemKind::Component {
                source: MaskComponent::TextureMap { image, .. },
                ..
            } => self.source_filename(&image.source),
            _ => target_info
                .as_ref()
                .map(|(name, _)| name.clone())
                .unwrap_or_else(|| item_name(&item.kind)),
        };
        let hover_key = ui.scope_id().with(("mask-row-hover", node, item.id));
        let show_trash = expanded
            || ui
                .data(|data| data.get_temp::<bool>(hover_key))
                .unwrap_or(false);
        let mut frame = egui::Frame::group(ui.style()).inner_margin(theme::XS);
        if expanded {
            frame.fill = theme::HOVER;
        }
        let mut toggle = false;
        let mut delete = false;
        let mut clear = false;
        let mut enable = None;
        let mut change = None;
        let row = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let left = ui.max_rect().left();
            let (eye, preview, grip, trash, name_response) = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::XS;
                    let eye = studio::small_button(
                        ui,
                        Icon::Eye,
                        &label("mask-item-enable"),
                        item.enabled,
                    );
                    let preview = if target.is_some() {
                        let (rect, response) = ui.allocate_exact_size(
                            egui::Vec2::splat(MIX_THUMB),
                            egui::Sense::click(),
                        );
                        studio::paint_icon(
                            ui,
                            target_info.as_ref().map_or(Icon::Layers, |(_, icon)| *icon),
                            rect.center(),
                            theme::ICON,
                            theme::SECONDARY,
                        );
                        response
                    } else if let MaskItemKind::Component {
                        source: MaskComponent::TextureMap { image, .. },
                        ..
                    } = &item.kind
                        && let Some(thumb) =
                            self.workspace.mask_images.get(&image.source.content_hash)
                    {
                        let key = egui::Id::unique(("mask-image", image.source.content_hash));
                        let texture = ui
                            .data_mut(|d| d.get_temp::<egui::TextureHandle>(key))
                            .unwrap_or_else(|| {
                                let handle = ui.ctx().load_texture(
                                    "mask image",
                                    thumb.clone(),
                                    egui::TextureOptions::LINEAR,
                                );
                                ui.data_mut(|d| d.insert_temp(key, handle.clone()));
                                handle
                            });
                        ui.add(
                            egui::Image::new((texture.id(), egui::Vec2::splat(MIX_THUMB)))
                                .sense(egui::Sense::click()),
                        )
                    } else {
                        item_preview(ui, &item.kind, item.enabled)
                    };
                    let (grip, trash, name_response) = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (_, grip) = ui.allocate_exact_size(
                                egui::Vec2::splat(theme::ICON),
                                egui::Sense::drag(),
                            );
                            let trash = if show_trash {
                                studio::small_button(
                                    ui,
                                    Icon::Delete,
                                    &label("mask-item-delete"),
                                    false,
                                )
                            } else {
                                ui.allocate_exact_size(egui::Vec2::splat(22.), egui::Sense::hover())
                                    .1
                            };
                            let name_response = ui
                                .with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        let text =
                                            egui::RichText::new(&name).color(if item.enabled {
                                                theme::TEXT
                                            } else {
                                                theme::SECONDARY
                                            });
                                        ui.add(
                                            egui::Label::new(text)
                                                .truncate()
                                                .selectable(false)
                                                .sense(egui::Sense::click()),
                                        )
                                    },
                                )
                                .inner;
                            (grip, trash, name_response)
                        })
                        .inner;
                    (eye, preview, grip, trash, name_response)
                })
                .inner;
            if eye.clicked() {
                enable = Some(!item.enabled);
            }
            if show_trash && trash.clicked() {
                delete = true;
            }
            if name_response.clicked() || preview.clicked() {
                toggle = true;
            }
            name_response.context_menu(|ui| {
                if ui.button(label("mask-item-delete")).clicked() {
                    delete = true;
                    ui.close();
                }
            });
            let mut op_rect = None;
            let mut clear_rect = None;
            if let MaskItemKind::Component {
                op,
                opacity,
                ref source,
            } = item.kind
            {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::XS;
                    let indent = (preview.rect.left() - left).max(0.);
                    if ui.available_width() >= 272. {
                        ui.add_space(indent);
                    }
                    ui.label(label("mask-blend-label"));
                    let width = (ui.available_width() - 55.).clamp(52., theme::XL * 4.);
                    let (response, picked) =
                        choice_combo(ui, (node, item.id, "op"), op, &OPS, width);
                    op_rect = Some(response.rect);
                    if let Some(op) = picked {
                        change = Some(MaskItemKind::Component {
                            source: source.clone(),
                            op,
                            opacity,
                        });
                    }
                    ui.weak(format!("{:.0}%", opacity * 100.));
                    if matches!(source, MaskComponent::Paint { .. }) {
                        let painted = item.derived.iter().any(|node| {
                            matches!(&node.params, MaterialNodeParams::PaintMask { strokes, .. }
                                if !strokes.is_empty())
                        });
                        let response = ui
                            .add_enabled(
                                painted,
                                egui::Button::new(label("mask-paint-clear")).small(),
                            )
                            .on_hover_text(label("mask-paint-clear-tip"));
                        clear_rect = Some(response.rect);
                        clear = response.clicked();
                    }
                });
            }
            if expanded {
                theme::separator(ui);
                self.mask_item_params(ui, graph, node, item, has_height);
            }
            if let MaskItemKind::Component {
                source: MaskComponent::Layer { layer, channel },
                ..
            } = item.kind
                && (!self
                    .session
                    .layer_document()
                    .is_some_and(|d| d.layers.valid_mask_target(LayerId(node.0), layer))
                    || !graph
                        .material_node(layer.node())
                        .is_some_and(|n| n.has_output(channel.port())))
            {
                ui.colored_label(ui.visuals().warn_fg_color, label("mask-layer-unavailable"));
            }
            #[cfg(test)]
            self.workspace.layout.mask_rows.push(MaskRowRects {
                id: item.id,
                row: ui.min_rect(),
                eye: eye.rect,
                name: name_response.rect,
                trash: trash.rect,
                grip: grip.rect,
                op: op_rect,
                clear: clear_rect,
            });
            #[cfg(not(test))]
            let _ = (op_rect, clear_rect);
            grip.dnd_set_drag_payload(MaskDrag {
                node,
                id: item.id,
                document_revision: self.session.document_revision(),
            });
            if ui.rect_contains_pointer(ui.min_rect()) || grip.dragged() {
                let center = grip.rect.center();
                for y in [-4., 0., 4.] {
                    ui.painter().hline(
                        center.x - theme::XS..=center.x + theme::XS,
                        center.y + y,
                        egui::Stroke::new(theme::ICON_STROKE, theme::SECONDARY),
                    );
                }
            }
            grip.on_hover_text(label("mask-item-drag"));
        });
        ui.data_mut(|data| {
            data.insert_temp(hover_key, row.response.contains_pointer());
        });
        if let Some(enabled) = enable {
            self.mask_edit(
                node,
                MaskItemEdit::Enable {
                    id: item.id,
                    enabled,
                },
            );
        }
        if let Some(kind) = change {
            self.action(UiAction::MaskItemSet {
                node,
                id: item.id,
                kind,
            });
        }
        if clear {
            self.mask_edit(node, MaskItemEdit::ClearPaint { id: item.id });
        }
        if delete {
            self.mask_edit(node, MaskItemEdit::Remove { id: item.id });
        } else if toggle {
            self.workspace.mix_mask_item = (!expanded).then_some(item.id);
        }
        row.response
    }

    /// The parameters of the open row. Every slider drag is one gesture, so one undo step.
    fn mask_item_params(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
        node: NodeId,
        item: &MaskItem,
        has_height: bool,
    ) {
        let (id, kind) = (item.id, &item.kind);
        match *kind {
            MaskItemKind::Component {
                ref source,
                opacity,
                ..
            } => {
                match *source {
                    MaskComponent::MeshCurvature { .. }
                    | MaskComponent::MeshAo
                    | MaskComponent::MeshNormalDirection { .. }
                    | MaskComponent::MeshPositionGradient { .. }
                    | MaskComponent::MeshId { .. } => {
                        if self.session.model_binding().is_none() {
                            ui.weak(label("mask-mesh-inactive"));
                        }
                    }
                    MaskComponent::PositionGradient {
                        angle,
                        offset,
                        softness,
                        mirror,
                    } => {
                        let edit = |angle, offset, softness, mirror| {
                            edit_component(
                                kind,
                                MaskComponent::PositionGradient {
                                    angle,
                                    offset,
                                    softness,
                                    mirror,
                                },
                            )
                        };
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-angle", angle, 0.0..=360.0),
                            |v| edit(v, offset, softness, mirror),
                        );
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-gradient-offset", offset, -1.0..=1.0),
                            |v| edit(angle, v, softness, mirror),
                        );
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-softness", softness, 0.0..=1.0),
                            |v| edit(angle, offset, v, mirror),
                        );
                        let mut next = mirror;
                        if ui.checkbox(&mut next, label("mask-mirror")).changed() {
                            self.action(UiAction::MaskItemSet {
                                node,
                                id,
                                kind: edit(angle, offset, softness, next),
                            });
                        }
                    }
                    MaskComponent::NormalDirection {
                        angle,
                        tilt,
                        softness,
                    } => {
                        let edit = |angle, tilt, softness| {
                            edit_component(
                                kind,
                                MaskComponent::NormalDirection {
                                    angle,
                                    tilt,
                                    softness,
                                },
                            )
                        };
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-angle", angle, 0.0..=360.0),
                            |v| edit(v, tilt, softness),
                        );
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-tilt", tilt, 0.0..=90.0),
                            |v| edit(angle, v, softness),
                        );
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-softness", softness, 0.0..=1.0),
                            |v| edit(angle, tilt, v),
                        );
                    }
                    MaskComponent::Curvature { mode, detail } => {
                        ui.horizontal(|ui| {
                            ui.label(label("mask-curvature-mode"));
                            let (_, picked) = choice_combo(
                                ui,
                                (node, id, "mode"),
                                mode,
                                &CURVATURES,
                                theme::XL * 5.,
                            );
                            if let Some(mode) = picked {
                                self.action(UiAction::MaskItemSet {
                                    node,
                                    id,
                                    kind: edit_component(
                                        kind,
                                        MaskComponent::Curvature { mode, detail },
                                    ),
                                });
                            }
                        });
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-detail", detail, 0.0..=1.0),
                            |v| edit_component(kind, MaskComponent::Curvature { mode, detail: v }),
                        );
                    }
                    MaskComponent::AmbientOcclusion { detail } => {
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-detail", detail, 0.0..=1.0),
                            |v| edit_component(kind, MaskComponent::AmbientOcclusion { detail: v }),
                        );
                    }
                    MaskComponent::Height => {
                        ui.weak(label("mask-height-hint"));
                    }
                    MaskComponent::Noise {
                        kind: noise,
                        scale,
                        octaves,
                        seed,
                    } => {
                        ui.horizontal(|ui| {
                            ui.label(label("mask-noise-type"));
                            let (_, picked) = choice_combo(
                                ui,
                                (node, id, "noise"),
                                noise,
                                &NOISES,
                                theme::XL * 5.,
                            );
                            if let Some(noise) = picked {
                                self.action(UiAction::MaskItemSet {
                                    node,
                                    id,
                                    kind: edit_component(
                                        kind,
                                        MaskComponent::Noise {
                                            kind: noise,
                                            scale,
                                            octaves,
                                            seed,
                                        },
                                    ),
                                });
                            }
                        });
                        self.mask_item_uint(ui, node, id, "mask-noise-scale", scale, 1..=64, |v| {
                            edit_component(
                                kind,
                                MaskComponent::Noise {
                                    kind: noise,
                                    scale: v,
                                    octaves,
                                    seed,
                                },
                            )
                        });
                        self.mask_item_uint(ui, node, id, "mask-octaves", octaves, 1..=8, |v| {
                            edit_component(
                                kind,
                                MaskComponent::Noise {
                                    kind: noise,
                                    scale,
                                    octaves: v,
                                    seed,
                                },
                            )
                        });
                        if ui.small_button(label("mask-new-seed")).clicked() {
                            use std::hash::BuildHasher as _;
                            let mut next = std::hash::RandomState::new().hash_one(seed) as u32;
                            if next == seed {
                                next = seed.wrapping_add(1);
                            }
                            self.action(UiAction::MaskItemSet {
                                node,
                                id,
                                kind: edit_component(
                                    kind,
                                    MaskComponent::Noise {
                                        kind: noise,
                                        scale,
                                        octaves,
                                        seed: next,
                                    },
                                ),
                            });
                        }
                    }
                    MaskComponent::Solid { value } => {
                        self.mask_item_float(
                            ui,
                            node,
                            id,
                            MaskSlider::new("mask-value", value, 0.0..=1.0),
                            |v| edit_component(kind, MaskComponent::Solid { value: v }),
                        );
                    }
                    MaskComponent::Paint { .. } => {
                        ui.weak(label("mask-paint-hint"));
                    }
                    MaskComponent::TextureMap {
                        ref image,
                        channel,
                        tiling,
                        offset,
                    } => {
                        use MaskChannel::*;
                        let choices = [
                            (Luminance, "mask-luma"),
                            (Red, "mask-red"),
                            (Green, "mask-green"),
                            (Blue, "mask-blue"),
                            (Alpha, "mask-alpha"),
                        ];
                        if let Some(channel) = choice_combo(
                            ui,
                            (node, id, "channel"),
                            channel,
                            &choices,
                            theme::XL * 5.,
                        )
                        .1
                        {
                            self.action(UiAction::MaskItemSet {
                                node,
                                id,
                                kind: edit_component(
                                    kind,
                                    MaskComponent::TextureMap {
                                        image: image.clone(),
                                        channel,
                                        tiling,
                                        offset,
                                    },
                                ),
                            });
                        }
                        self.mask_item_uint(ui, node, id, "mask-tiles", tiling, 1..=16, |tiling| {
                            edit_component(
                                kind,
                                MaskComponent::TextureMap {
                                    image: image.clone(),
                                    channel,
                                    tiling,
                                    offset,
                                },
                            )
                        });
                        for (axis, key) in
                            ["mask-offset-u", "mask-offset-v"].into_iter().enumerate()
                        {
                            self.mask_item_float(
                                ui,
                                node,
                                id,
                                MaskSlider::new(key, offset[axis], -1.0..=1.0),
                                |v| {
                                    let mut offset = offset;
                                    offset[axis] = v;
                                    edit_component(
                                        kind,
                                        MaskComponent::TextureMap {
                                            image: image.clone(),
                                            channel,
                                            tiling,
                                            offset,
                                        },
                                    )
                                },
                            );
                        }
                        if ui.button(label("mask-replace-image")).clicked() {
                            self.browse_mask_image(node, Some(id));
                        }
                    }
                    MaskComponent::Layer { layer, channel } => {
                        use LayerMaskChannel::*;
                        let choices = [
                            (Coverage, "mask-coverage"),
                            (Height, "mask-height"),
                            (AlbedoLuminance, "mask-albedo-luma"),
                            (Roughness, "material-solid-roughness"),
                            (Metallic, "material-solid-metallic"),
                        ];
                        let source = graph.material_node(layer.node());
                        let choices: Vec<_> = choices
                            .into_iter()
                            .filter(|(c, _)| source.is_some_and(|n| n.has_output(c.port())))
                            .collect();
                        if let Some(channel) = choice_combo(
                            ui,
                            (node, id, "channel"),
                            channel,
                            &choices,
                            theme::XL * 6.,
                        )
                        .1
                        {
                            self.action(UiAction::MaskItemSet {
                                node,
                                id,
                                kind: edit_component(kind, MaskComponent::Layer { layer, channel }),
                            });
                        }
                    }
                }
                if !has_height
                    && matches!(
                        source,
                        MaskComponent::Curvature { .. }
                            | MaskComponent::AmbientOcclusion { .. }
                            | MaskComponent::Height
                    )
                {
                    ui.weak(label("mask-needs-height"));
                }
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("opacity", opacity, 0.0..=1.0),
                    |v| {
                        let MaskItemKind::Component { source, op, .. } = kind else {
                            return kind.clone();
                        };
                        MaskItemKind::Component {
                            source: source.clone(),
                            op: *op,
                            opacity: v,
                        }
                    },
                );
            }
            MaskItemKind::Modifier(MaskModifier::Levels { low, high }) => {
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-low", low, 0.0..=high.next_down()),
                    |v| MaskItemKind::Modifier(MaskModifier::Levels { low: v, high }),
                );
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-high", high, low.next_up()..=1.0),
                    |v| MaskItemKind::Modifier(MaskModifier::Levels { low, high: v }),
                );
            }
            MaskItemKind::Modifier(MaskModifier::Invert) => {
                ui.weak(label("mask-invert-hint"));
            }
            MaskItemKind::Modifier(MaskModifier::GradientRemap { ref stops }) => {
                self.gradient_remap_fields(ui, node, id, stops);
            }
            MaskItemKind::Modifier(MaskModifier::Distort {
                strength,
                scale,
                seed,
                kind,
            }) => {
                let edit = |strength, scale, seed, kind| {
                    MaskItemKind::Modifier(MaskModifier::Distort {
                        strength,
                        scale,
                        seed,
                        kind,
                    })
                };
                ui.horizontal(|ui| {
                    ui.label(label("mask-noise-type"));
                    if let Some(kind) = choice_combo(
                        ui,
                        (node, id, "distort-noise"),
                        kind,
                        &NOISES[..2],
                        theme::XL * 4.,
                    )
                    .1
                    {
                        self.action(UiAction::MaskItemSet {
                            node,
                            id,
                            kind: edit(strength, scale, seed, kind),
                        });
                    }
                });
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-distort-strength", strength, 0.0..=0.25),
                    |v| edit(v, scale, seed, kind),
                );
                self.mask_item_uint(ui, node, id, "mask-noise-scale", scale, 1..=64, |v| {
                    edit(strength, v, seed, kind)
                });
                self.mask_item_uint(ui, node, id, "mask-seed", seed, 0..=u32::MAX, |v| {
                    edit(strength, scale, v, kind)
                });
            }
            MaskItemKind::Modifier(MaskModifier::Projection {
                scale,
                offset,
                rotation,
            }) => {
                let placement = Placement {
                    scale,
                    offset,
                    rotation,
                    ..Default::default()
                };
                ui.push_id((node, id, "projection"), |ui| {
                    placement_fields(ui, placement, |ui, key, next, responses| {
                        let kind = MaskItemKind::Modifier(MaskModifier::Projection {
                            scale: next.scale,
                            offset: next.offset,
                            rotation: next.rotation,
                        });
                        self.apply_item_responses(ui, node, id, key, kind, responses);
                    });
                });
            }
            MaskItemKind::Modifier(MaskModifier::Blur { radius_px }) => {
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-radius", radius_px, 0.0..=100.0),
                    |v| MaskItemKind::Modifier(MaskModifier::Blur { radius_px: v }),
                );
            }
            MaskItemKind::Modifier(MaskModifier::Clamp { min, max }) => {
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-min", min, 0.0..=max),
                    |v| MaskItemKind::Modifier(MaskModifier::Clamp { min: v, max }),
                );
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-max", max, min..=1.0),
                    |v| MaskItemKind::Modifier(MaskModifier::Clamp { min, max: v }),
                );
            }
        }
    }

    fn gradient_remap_fields(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        id: u64,
        stops: &[GradientStop],
    ) {
        let selected_key = ui.make_persistent_id((node, id, "selected-stop"));
        let drag_key = selected_key.with("drag");
        let mut selected = ui
            .data_mut(|data| data.get_temp::<usize>(selected_key))
            .unwrap_or(0)
            .min(stops.len() - 1);
        let preset = REMAP_PRESETS
            .iter()
            .position(|(i, _)| remap_preset(*i) == stops)
            .unwrap_or(REMAP_PRESETS.len());
        let mut choices = REMAP_PRESETS.to_vec();
        if preset == REMAP_PRESETS.len() {
            choices.push((preset, "mask-remap-custom"));
        }
        let picked = ui
            .horizontal(|ui| {
                ui.label(label("mask-remap-preset"));
                choice_combo(
                    ui,
                    (node, id, "remap-preset"),
                    preset,
                    &choices,
                    theme::XL * 4.,
                )
                .1
            })
            .inner;
        if let Some(picked) = picked {
            ui.data_mut(|data| data.insert_temp(selected_key, 0usize));
            self.action(UiAction::MaskItemSet {
                node,
                id,
                kind: remap_kind(remap_preset(picked).to_vec()),
            });
            return;
        }

        const HANDLE: f32 = 6.0;
        let (rect, mut bar) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(2.0 * HANDLE + 1.0), 30.0),
            egui::Sense::click_and_drag(),
        );
        let strip = egui::Rect::from_min_max(
            rect.min + egui::vec2(HANDLE, 0.0),
            rect.max - egui::vec2(HANDLE, 12.0),
        );
        let position = |x: f32| ((x - strip.left()) / strip.width()).clamp(0.0, 1.0);
        let stop_x = |stop: GradientStop| strip.left() + stop.position * strip.width();
        let hit = |x: f32, selected: usize| {
            let distance = |stop| (stop_x(stop) - x).abs();
            (0..stops.len())
                .map(|step| (selected + step + 1) % stops.len())
                .filter(|&i| distance(stops[i]) <= HANDLE)
                .min_by(|&a, &b| distance(stops[a]).total_cmp(&distance(stops[b])))
        };
        let mut next = stops.to_vec();
        if bar.clicked()
            && let Some(pointer) = bar.interact_pointer_pos()
        {
            if let Some(index) = hit(pointer.x, selected) {
                selected = index;
            } else if next.len() < GradientStop::MAX_COUNT {
                let position = position(pointer.x);
                selected = next.partition_point(|stop| stop.position <= position);
                next.insert(
                    selected,
                    GradientStop::new(position, GradientStop::sample(stops, position)),
                );
                bar.mark_changed();
            }
        }
        if bar.drag_started() {
            let grab = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| hit(p.x, selected));
            ui.data_mut(|data| data.insert_temp(drag_key, grab));
        }
        if (bar.dragged() || bar.drag_stopped())
            && let Some(index) = ui
                .data_mut(|data| data.get_temp::<Option<usize>>(drag_key))
                .flatten()
            && let Some(pointer) = bar.interact_pointer_pos()
        {
            selected = index;
            let range = stop_range(stops, selected);
            let position = position(pointer.x).clamp(*range.start(), *range.end());
            if position != next[selected].position {
                next[selected].position = position;
                bar.mark_changed();
            }
        }
        if bar.drag_stopped() {
            ui.data_mut(|data| data.remove::<Option<usize>>(drag_key));
        }
        paint_remap(ui, strip, &next, selected);
        self.apply_item_responses(
            ui,
            node,
            id,
            "mask-remap-bar",
            remap_kind(next.clone()),
            &[bar],
        );

        let remove = ui
            .add_enabled(next.len() > 1, egui::Button::new("−"))
            .on_hover_text(label("mask-remap-remove"));
        if remove.clicked() {
            next.remove(selected);
            selected = selected.min(next.len() - 1);
            self.action(UiAction::MaskItemSet {
                node,
                id,
                kind: remap_kind(next.clone()),
            });
        }
        ui.data_mut(|data| data.insert_temp(selected_key, selected));
        let stop = next[selected];
        self.mask_item_float(
            ui,
            node,
            id,
            MaskSlider::new(
                "mask-remap-position",
                stop.position,
                stop_range(&next, selected),
            ),
            |v| {
                let mut next = next.clone();
                next[selected].position = v;
                remap_kind(next)
            },
        );
        self.mask_item_float(
            ui,
            node,
            id,
            MaskSlider::new("mask-remap-value", stop.value, 0.0..=1.0),
            |v| {
                let mut next = next.clone();
                next[selected].value = v;
                remap_kind(next)
            },
        );
    }

    fn mask_item_float(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        id: u64,
        slider: MaskSlider,
        build: impl Fn(f32) -> MaskItemKind,
    ) {
        let MaskSlider {
            key,
            mut value,
            range,
        } = slider;
        let mut responses = Vec::new();
        ui.push_id((node, id, key), |ui| {
            rows::float(ui, &label(key), &mut value, range.clone(), &mut responses);
        });
        value = value.clamp(*range.start(), *range.end());
        self.apply_item_responses(ui, node, id, key, build(value), &responses);
    }

    #[allow(clippy::too_many_arguments)]
    fn mask_item_uint(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        id: u64,
        key: &'static str,
        mut value: u32,
        range: RangeInclusive<u32>,
        build: impl Fn(u32) -> MaskItemKind,
    ) {
        let mut responses = Vec::new();
        ui.push_id((node, id, key), |ui| {
            rows::uint(ui, &label(key), &mut value, range.clone(), &mut responses);
        });
        value = value.clamp(*range.start(), *range.end());
        self.apply_item_responses(ui, node, id, key, build(value), &responses);
    }

    /// The item twin of `apply_parameter_responses`: a drag or typed edit opens one
    /// gesture on the item, every change sets it, and release commits one step.
    fn apply_item_responses(
        &mut self,
        ui: &egui::Ui,
        node: NodeId,
        id: u64,
        key: &'static str,
        kind: MaskItemKind,
        responses: &[egui::Response],
    ) {
        #[cfg(test)]
        self.workspace
            .layout
            .mask_item_fields
            .insert((id, key), responses.iter().map(|r| r.rect).collect());
        #[cfg(not(test))]
        let _ = key;
        let allowed = self.scripted
            || ui
                .ctx()
                .input(|i| i.focused && !i.key_pressed(egui::Key::Escape));
        if !allowed {
            return;
        }
        let numeric_edit = ui.ctx().egui_wants_keyboard_input()
            && responses.iter().any(|r| r.has_focus() && r.changed());
        if responses.iter().any(|r| r.drag_started()) || numeric_edit {
            self.action(UiAction::MaskItemDragBegin { node, id });
        }
        if responses.iter().any(|r| r.changed()) {
            self.action(UiAction::MaskItemSet { node, id, kind });
        }
        if self.adapter.item_gesture() == Some((node, id))
            && (responses.iter().any(|r| r.drag_stopped() || r.lost_focus())
                || ui.ctx().input(|i| i.key_pressed(egui::Key::Enter)))
        {
            self.action(UiAction::DragRelease);
        }
    }
}

fn remap_kind(stops: Vec<GradientStop>) -> MaskItemKind {
    MaskItemKind::Modifier(MaskModifier::GradientRemap { stops })
}

fn remap_preset(index: usize) -> &'static [GradientStop] {
    use GradientStop as Stop;
    const PRESETS: [&[Stop]; REMAP_PRESETS.len()] = [
        &[Stop::new(0.0, 0.0), Stop::new(1.0, 1.0)],
        &[Stop::new(0.0, 1.0), Stop::new(1.0, 0.0)],
        &[
            Stop::new(0.0, 0.0),
            Stop::new(0.5, 1.0),
            Stop::new(1.0, 0.0),
        ],
        &[
            Stop::new(0.0, 0.0),
            Stop::new(1.0 / 3.0, 0.0),
            Stop::new(1.0 / 3.0, 0.5),
            Stop::new(2.0 / 3.0, 0.5),
            Stop::new(2.0 / 3.0, 1.0),
            Stop::new(1.0, 1.0),
        ],
        &[
            Stop::new(0.0, 0.0),
            Stop::new(0.125, 0.043),
            Stop::new(0.25, 0.156),
            Stop::new(0.5, 0.5),
            Stop::new(0.75, 0.844),
            Stop::new(0.875, 0.957),
            Stop::new(1.0, 1.0),
        ],
    ];
    PRESETS[index]
}

fn stop_range(stops: &[GradientStop], index: usize) -> RangeInclusive<f32> {
    let low = index
        .checked_sub(1)
        .map_or(0.0, |previous| stops[previous].position);
    let high = stops.get(index + 1).map_or(1.0, |next| next.position);
    low..=high
}

fn paint_remap(ui: &egui::Ui, strip: egui::Rect, stops: &[GradientStop], selected: usize) {
    let x = |position| strip.left() + position * strip.width();
    let gray = |value: f32| egui::Color32::from_gray((value * 255.0).round() as u8);
    let painter = ui.painter();
    const SAMPLES: u32 = 64;
    for i in 0..SAMPLES {
        let from = i as f32 / SAMPLES as f32;
        let to = (i + 1) as f32 / SAMPLES as f32;
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x(from), strip.top()),
                egui::pos2(x(to), strip.bottom()),
            ),
            0.0,
            gray(GradientStop::sample(stops, (from + to) * 0.5)),
        );
    }
    painter.rect_stroke(
        strip,
        0.0,
        egui::Stroke::new(1.0, theme::SEPARATOR),
        egui::StrokeKind::Inside,
    );
    for (index, stop) in stops
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != selected)
        .chain(std::iter::once((selected, &stops[selected])))
    {
        let center = x(stop.position);
        let y = strip.bottom();
        let outline = if index == selected {
            theme::ACCENT
        } else {
            ui.visuals().text_color()
        };
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(center, y),
                egui::pos2(center + 5.0, y + 6.0),
                egui::pos2(center + 5.0, y + 11.0),
                egui::pos2(center - 5.0, y + 11.0),
                egui::pos2(center - 5.0, y + 6.0),
            ],
            gray(stop.value),
            egui::Stroke::new(1.0, outline),
        ));
    }
}

/// What the stack's menus offer, with whether each entry reads the layer's height.
/// The first component starts the mask; later ones multiply into it.
fn component_entries(first: bool, model: bool) -> Vec<(String, MaskItemKind, bool)> {
    let op = if first {
        MaskOp::Normal
    } else {
        MaskOp::Multiply
    };
    let component = |source| MaskItemKind::Component {
        source,
        op,
        opacity: 1.0,
    };
    let curvature = |mode| component(MaskComponent::Curvature { mode, detail: 0.5 });
    let noise = |kind| {
        component(MaskComponent::Noise {
            kind,
            scale: 8,
            octaves: 3,
            seed: 1,
        })
    };
    let mut entries = vec![
        (label("mask-edges"), curvature(CurvatureMode::Edges), true),
        (
            label("mask-cavities"),
            curvature(CurvatureMode::Cavities),
            true,
        ),
        (
            label("mask-ambient-occlusion"),
            component(MaskComponent::AmbientOcclusion { detail: 0.5 }),
            true,
        ),
        (label("mask-height"), component(MaskComponent::Height), true),
    ];
    for (kind, _) in NOISES {
        let item = noise(kind);
        entries.push((item_name(&item), item, false));
    }
    let solid = component(MaskComponent::Solid { value: 0.5 });
    entries.push((item_name(&solid), solid, false));
    for source in [
        MaskComponent::PositionGradient {
            angle: 0.0,
            offset: 0.0,
            softness: 1.0,
            mirror: false,
        },
        MaskComponent::NormalDirection {
            angle: 90.0,
            tilt: 15.0,
            softness: 0.25,
        },
    ] {
        let item = component(source);
        entries.push((item_name(&item), item, false));
    }
    if model {
        let plane_entries = std::mem::take(&mut entries);
        for source in [
            MaskComponent::MeshCurvature {
                mode: CurvatureMode::Edges,
            },
            MaskComponent::MeshAo,
            MaskComponent::MeshNormalDirection {
                direction: [0., 1., 0.],
                threshold: 0.5,
                softness: 0.1,
            },
            MaskComponent::MeshPositionGradient {
                axis: texelith_core::PositionAxis::Y,
                offset: 0.5,
                softness: 0.15,
            },
            MaskComponent::MeshId {
                colour: [121. / 255., 55. / 255., 158. / 255.],
                tolerance: 0.01,
            },
            MaskComponent::MeshCurvature {
                mode: CurvatureMode::Cavities,
            },
        ] {
            let item = component(source);
            entries.push((item_name(&item), item, false));
        }
        entries.extend(plane_entries);
    }
    entries
}

#[cfg(test)]
#[test]
fn model_mask_entries_are_first_and_only_offered_to_model_documents() {
    let model = component_entries(true, true);
    let plane = component_entries(true, false);
    let is_mesh = |entry: &(String, MaskItemKind, bool)| matches!(&entry.1, MaskItemKind::Component { source, .. } if source.is_mesh_component());
    let split = model.iter().take_while(|entry| is_mesh(entry)).count();
    assert_eq!(split, 6);
    assert_eq!(model[split..], plane);
    assert!(!plane.iter().any(is_mesh));
}

/// White starts revealed and black hidden. Later in the stack white multiplies
/// (erasing removes) and black adds (painting reveals), so neither changes the
/// mask until painted.
fn paint_component(white: bool, first: bool) -> MaskItemKind {
    MaskItemKind::Component {
        source: MaskComponent::Paint { white },
        op: match (first, white) {
            (true, _) => MaskOp::Normal,
            (false, true) => MaskOp::Multiply,
            (false, false) => MaskOp::Add,
        },
        opacity: 1.0,
    }
}

fn modifier_entries() -> Vec<(String, MaskItemKind, bool)> {
    [
        MaskModifier::Levels {
            low: 0.2,
            high: 0.8,
        },
        MaskModifier::Invert,
        MaskModifier::Blur { radius_px: 4.0 },
        MaskModifier::Clamp { min: 0.0, max: 1.0 },
        MaskModifier::Projection {
            scale: [1.; 2],
            offset: [0.; 2],
            rotation: 0.,
        },
        MaskModifier::GradientRemap {
            stops: remap_preset(0).to_vec(),
        },
        MaskModifier::Distort {
            strength: 0.03,
            scale: 8,
            seed: 1,
            kind: NoiseKind::Perlin,
        },
    ]
    .into_iter()
    .map(|modifier| {
        let kind = MaskItemKind::Modifier(modifier);
        (item_name(&kind), kind, false)
    })
    .collect()
}

fn edit_component(kind: &MaskItemKind, source: MaskComponent) -> MaskItemKind {
    match *kind {
        MaskItemKind::Component { op, opacity, .. } => MaskItemKind::Component {
            op,
            opacity,
            source,
        },
        _ => kind.clone(),
    }
}

/// A drop-down of fixed choices; returns the choice picked this frame.
fn choice_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    selected: T,
    choices: &[(T, &str)],
    width: f32,
) -> (egui::Response, Option<T>) {
    let current = choices
        .iter()
        .find(|(value, _)| *value == selected)
        .map_or_else(String::new, |(_, key)| label(key));
    let mut picked = None;
    let response = egui::ComboBox::from_id_salt(salt)
        .width(width)
        .truncate()
        .selected_text(current)
        .show_ui(ui, |ui| {
            for &(value, key) in choices {
                if ui.selectable_label(value == selected, label(key)).clicked() && value != selected
                {
                    picked = Some(value);
                }
            }
        })
        .response;
    (response, picked)
}

fn target_label(layer: &texelith_core::Layer) -> (&'static str, Icon) {
    match layer.kind {
        LayerKind::Group { .. } => ("group-layer-name", Icon::Folder),
        LayerKind::Paint { .. } => ("paint-layer-name", Icon::Brush),
        LayerKind::Decal { .. } => ("decal-layer-name", Icon::Image),
        LayerKind::Material {
            source: SurfaceSource::Noise(_),
            ..
        } => ("noise-layer-name", Icon::Layers),
        LayerKind::Material {
            source: SurfaceSource::Liquid(_),
            ..
        } => ("liquid-layer-name", Icon::Layers),
        LayerKind::Material {
            source: SurfaceSource::Imported(ref maps),
            ..
        } if maps.opacity.is_some() => ("atlas-layer-name", Icon::Layers),
        LayerKind::Material { .. } => ("material-layer-name", Icon::Layers),
    }
}

fn item_name(kind: &MaskItemKind) -> String {
    match *kind {
        MaskItemKind::Component { ref source, .. } => match *source {
            MaskComponent::MeshCurvature {
                mode: CurvatureMode::Edges,
            } => label("mask-mesh-edges"),
            MaskComponent::MeshCurvature {
                mode: CurvatureMode::Cavities,
            } => label("mask-mesh-cavities"),
            MaskComponent::MeshAo => label("mask-mesh-ao"),
            MaskComponent::MeshNormalDirection { .. } => label("mask-mesh-normal"),
            MaskComponent::MeshPositionGradient { .. } => label("mask-mesh-position"),
            MaskComponent::MeshId { .. } => label("mask-mesh-id"),
            MaskComponent::Curvature {
                mode: CurvatureMode::Edges,
                ..
            } => label("mask-edges"),
            MaskComponent::Curvature {
                mode: CurvatureMode::Cavities,
                ..
            } => label("mask-cavities"),
            MaskComponent::AmbientOcclusion { .. } => label("mask-ambient-occlusion"),
            MaskComponent::Height => label("mask-height"),
            MaskComponent::PositionGradient { .. } => label("mask-position-gradient"),
            MaskComponent::NormalDirection { .. } => label("mask-normal-direction"),
            MaskComponent::Noise { kind, .. } => {
                let mut args = FluentArgs::new();
                let key = NOISES
                    .iter()
                    .find(|(noise, _)| *noise == kind)
                    .map_or("mask-noise-value", |(_, key)| *key);
                args.set("kind", label(key));
                labels::format("mask-item-noise", Some(&args))
            }
            MaskComponent::Solid { .. } => label("mask-item-solid"),
            MaskComponent::Paint { white: true } => label("mask-paint-white"),
            MaskComponent::Paint { white: false } => label("mask-paint-black"),
            MaskComponent::TextureMap { .. } => label("mask-item-texture"),
            MaskComponent::Layer { .. } => label("mask-from-layer"),
        },
        MaskItemKind::Modifier(ref modifier) => label(match modifier {
            MaskModifier::Levels { .. } => "mask-levels",
            MaskModifier::Invert => "mask-invert",
            MaskModifier::Blur { .. } => "mask-blur",
            MaskModifier::Clamp { .. } => "mask-clamp",
            MaskModifier::Projection { .. } => "mask-projection",
            MaskModifier::GradientRemap { .. } => "mask-gradient-remap",
            MaskModifier::Distort { .. } => "mask-distort",
        }),
    }
}

/// A tiny greyscale sketch of what the item contributes, until real per-item
/// previews exist (the compiled stages have no stable IDs to render).
fn item_preview(ui: &mut egui::Ui, kind: &MaskItemKind, enabled: bool) -> egui::Response {
    const CELLS: usize = 6;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(MIX_THUMB), egui::Sense::click());
    let cell = MIX_THUMB / CELLS as f32;
    let dim = if enabled { 1. } else { 0.4 };
    for y in 0..CELLS {
        for x in 0..CELLS {
            let (u, v) = (
                (x as f32 + 0.5) / CELLS as f32,
                (y as f32 + 0.5) / CELLS as f32,
            );
            let grey = (preview_value(kind, u, v).clamp(0., 1.) * dim * 255.) as u8;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(x as f32, y as f32) * cell,
                    egui::Vec2::splat(cell),
                ),
                0.,
                egui::Color32::from_gray(grey),
            );
        }
    }
    ui.painter().rect_stroke(
        rect,
        2,
        egui::Stroke::new(1., theme::SEPARATOR),
        egui::StrokeKind::Inside,
    );
    response
}

fn preview_value(kind: &MaskItemKind, u: f32, v: f32) -> f32 {
    match *kind {
        MaskItemKind::Component { ref source, .. } => match *source {
            MaskComponent::Curvature {
                mode: CurvatureMode::Edges,
                ..
            } => {
                let line = |t: f32| ((t * 2.).fract() - 0.5).abs() < 0.12;
                if line(u) || line(v) { 0.9 } else { 0.12 }
            }
            MaskComponent::Curvature {
                mode: CurvatureMode::Cavities,
                ..
            } => {
                let d =
                    (((u * 2.).fract() - 0.5).powi(2) + ((v * 2.).fract() - 0.5).powi(2)).sqrt();
                0.1 + 0.8 * (1. - d * 2.).max(0.)
            }
            MaskComponent::AmbientOcclusion { .. } => {
                (((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 1.8).clamp(0.1, 0.9)
            }
            MaskComponent::Height => 0.15 + 0.7 * (u * 0.6 + v * 0.4),
            MaskComponent::PositionGradient {
                angle,
                offset,
                softness,
                mirror,
            } => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let axis = ((2. * u - 1.) * cos - (2. * v - 1.) * sin) / (cos.abs() + sin.abs());
                let distance = if mirror { axis.abs() } else { axis } - offset;
                if softness == 0.0 {
                    if distance >= 0.0 { 1.0 } else { 0.0 }
                } else if mirror {
                    distance / softness
                } else {
                    0.5 + distance / (2.0 * softness)
                }
            }
            MaskComponent::NormalDirection { angle, .. } => {
                let (sin, cos) = angle.to_radians().sin_cos();
                0.5 + ((u - 0.5) * cos - (v - 0.5) * sin) * 1.4
            }
            MaskComponent::Noise { kind, seed, .. } => noise_preview(kind, seed, u, v),
            MaskComponent::Solid { value } => value,
            // A diagonal stroke across the starting value.
            MaskComponent::Paint { white } => {
                if ((u - v).abs() < 0.2) != white {
                    0.9
                } else {
                    0.12
                }
            }
            MaskComponent::TextureMap { .. }
            | MaskComponent::Layer { .. }
            | MaskComponent::MeshCurvature { .. }
            | MaskComponent::MeshAo
            | MaskComponent::MeshNormalDirection { .. }
            | MaskComponent::MeshPositionGradient { .. }
            | MaskComponent::MeshId { .. } => {
                if (((u * 3.) as u32 + (v * 3.) as u32) & 1) == 0 {
                    0.35
                } else {
                    0.6
                }
            }
        },
        MaskItemKind::Modifier(ref modifier) => match *modifier {
            MaskModifier::Levels { low, high } => {
                ((u - low) / (high - low).max(1e-3)).clamp(0., 1.)
            }
            MaskModifier::Invert => 1. - u,
            MaskModifier::Blur { .. } => {
                let t = ((u - 0.2) / 0.6).clamp(0., 1.);
                t * t * (3. - 2. * t)
            }
            MaskModifier::Clamp { min, max } => u.clamp(min, max),
            MaskModifier::GradientRemap { ref stops } => GradientStop::sample(stops, u),
            MaskModifier::Distort {
                strength,
                kind,
                seed,
                ..
            } => (u + strength * (2.0 * noise_preview(kind, seed, u, v) - 1.0)).rem_euclid(1.0),
            MaskModifier::Projection {
                scale,
                offset,
                rotation,
            } => {
                let (sin, cos) = rotation.to_radians().sin_cos();
                (cos * u * scale[0] - sin * v * scale[1] + offset[0]).rem_euclid(1.0)
            }
        },
    }
}

fn hash01(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.
}

fn noise_preview(kind: NoiseKind, seed: u32, u: f32, v: f32) -> f32 {
    match kind {
        NoiseKind::Value => hash01((u * 6.) as i32, (v * 6.) as i32, seed),
        NoiseKind::Perlin => {
            let (x, y) = (u * 2., v * 2.);
            let (ix, iy) = (x.floor(), y.floor());
            let (fx, fy) = (x - ix, y - iy);
            let at = |dx: i32, dy: i32| hash01(ix as i32 + dx, iy as i32 + dy, seed);
            let top = at(0, 0) * (1. - fx) + at(1, 0) * fx;
            let bottom = at(0, 1) * (1. - fx) + at(1, 1) * fx;
            top * (1. - fy) + bottom * fy
        }
        NoiseKind::Worley => {
            let (x, y) = (u * 3., v * 3.);
            let (ix, iy) = (x.floor() as i32, y.floor() as i32);
            let mut best = f32::MAX;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (cx, cy) = (ix + dx, iy + dy);
                    let px = cx as f32 + hash01(cx, cy, seed);
                    let py = cy as f32 + hash01(cy, cx, seed ^ 0x55);
                    best = best.min(((x - px).powi(2) + (y - py).powi(2)).sqrt());
                }
            }
            1. - best.min(1.)
        }
    }
}
