//! Mix mode's right column: layers with mask thumbnails, then the properties
//! of the selection, or the mask view when a mask thumbnail was opened.
use super::*;

impl Controls {
    pub(in crate::workspace) fn mix_panel(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let stack = layer_stack(&snapshot.graph);
        self.sync_mask_view(&snapshot.graph);
        theme::section_label(ui, label("layers"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            self.add_layer_menu(ui);
            self.layer_selection_tools(ui, &stack);
        });
        self.layer_rows(ui, &snapshot, &stack, true);
        theme::separator(ui);
        if self.workspace.mix_mask_view.is_some() {
            self.mix_mask_panel(ui, &snapshot.graph);
        } else {
            self.mix_properties(ui, &snapshot.graph);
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

    /// Paint mode's single pointer to the place where material layers are edited.
    pub(super) fn edit_in_mix_link(&mut self, ui: &mut egui::Ui) {
        let link = ui.button(label("mix-edit-in-mix"));
        self.workspace.layout.edit_in_mix = Some(link.rect);
        if link.clicked() {
            self.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: texelith_core::WorkspaceMode::Mix,
            }));
        }
    }

    fn mix_properties(&mut self, ui: &mut egui::Ui, graph: &Graph) {
        theme::section_label(ui, label("paint-properties"));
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
            LayerRow::Material(_) => None,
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
        }
        if supports_mask {
            self.mix_mask_row(ui, graph, node);
        }
    }

    /// The base is generated; it is edited in Generate, not blended in Mix.
    fn base_properties(&mut self, ui: &mut egui::Ui) {
        ui.weak(label("mix-base-hint"));
        if ui.button(label("mix-open-generate")).clicked() {
            self.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: texelith_core::WorkspaceMode::Generate,
            }));
        }
    }

    /// One row in Properties that reaches the mask, whether or not one exists.
    fn mix_mask_row(&mut self, ui: &mut egui::Ui, graph: &Graph, node: NodeId) {
        theme::separator(ui);
        let has_mask = layer_mask(graph, node).is_some();
        ui.horizontal(|ui| {
            theme::section_label(ui, label("mask-section"));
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
                    self.action(UiAction::Request(CommandRequest::AddMask { node }));
                    if self.message.is_empty() {
                        self.open_mask_view(node);
                    }
                }
            });
        });
    }

    /// Until the mask stack (F-8c) lands, the mask view hosts the Mask section.
    fn mix_mask_panel(&mut self, ui: &mut egui::Ui, graph: &Graph) {
        let Some(node) = self.workspace.mix_mask_view else {
            return;
        };
        let back = ui.button(label("mix-mask-back"));
        self.workspace.layout.mask_back = Some(back.rect);
        if back.clicked() {
            self.workspace.mix_mask_view = None;
            return;
        }
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }
        self.mask_properties(ui, graph, node);
    }
}
