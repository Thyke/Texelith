use super::labels::text;
use crate::{controls::Controls, material_ui, theme};
use texelith_core::{
    MaterialNodeParams, NormalConvention, ParameterAddress, ParameterId, WorkspaceMode,
};

/// Material authoring selections for this document slot.
pub(crate) struct MaterialState {
    pub(crate) import_kind: material_ui::ImportKind,
    pub(crate) normal_convention: NormalConvention,
    pub(crate) linear_height: bool,
}

impl Default for MaterialState {
    fn default() -> Self {
        Self {
            import_kind: material_ui::ImportKind::Photo,
            normal_convention: NormalConvention::OpenGl,
            linear_height: false,
        }
    }
}

impl Controls {
    pub(crate) fn material_header(&mut self, root: &mut egui::Ui) {
        egui::Panel::top("material-steps")
            .exact_size(46.)
            .resizable(false)
            .show(root, |ui| {
                ui.horizontal_centered(|ui| {
                    let mode = self.session.view_state().workspace;
                    for (i, (step, key, tip)) in [
                        (
                            WorkspaceMode::Generate,
                            "workspace-generate",
                            "workspace-generate-tip",
                        ),
                        (WorkspaceMode::Tile, "workspace-tile", "workspace-tile-tip"),
                        (
                            WorkspaceMode::Paint,
                            "workspace-paint",
                            "workspace-paint-tip",
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let button = ui
                            .add_enabled_ui(
                                step != WorkspaceMode::Paint || self.session.has_document(),
                                |ui| theme::segment(ui, mode == step, text(key)),
                            )
                            .inner
                            .on_hover_text(text(tip));
                        self.workspace.layout.material_steps[i] = Some(button.rect);
                        if button.clicked() {
                            self.workspace.inspector_open = Some(true);
                            if mode != step {
                                self.action(crate::command_adapter::UiAction::Request(
                                    texelith_core::CommandRequest::SetWorkspace { mode: step },
                                ));
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let send = ui.add_enabled(
                            self.can_send_to_mix(),
                            egui::Button::new(crate::input_locale::labels::command(
                                texelith_core::CommandId::SendToMix,
                            )),
                        );
                        self.workspace.layout.send_to_mix = Some(send.rect);
                        if send.clicked() {
                            self.send_to_mix();
                        }
                    });
                });
            });
    }

    pub(crate) fn show_material_panel(
        &mut self,
        ui: &mut egui::Ui,
        inspector: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let mode = self.session.view_state().workspace;
        self.inspectors.parameter_rects.clear();
        let scroll = egui::ScrollArea::vertical()
            .id_salt(("material-step-panel", mode as u8))
            .show(ui, |ui| match mode {
                WorkspaceMode::Tile => self.tile_panel(ui),
                WorkspaceMode::Paint => self.paint_panel(ui),
                _ => self.generate_panel(ui, inspector),
            });
        if mode == WorkspaceMode::Paint {
            self.workspace.layout.layer_list_area = Some(scroll.inner_rect);
        }
    }

    fn generate_panel(
        &mut self,
        ui: &mut egui::Ui,
        inspector: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let kind = self
            .session
            .snapshot()
            .map(|s| s.graph.selected_output_ref().port.map_kind());
        let map = kind
            .map(|kind| material_ui::labels::text(material_ui::map_label(kind)))
            .unwrap_or_default();
        let section = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            theme::panel_title(ui, format!("{} {}", map, text("properties")))
                .default_open(true)
                .show_unindented(ui, |ui| {
                    if kind == Some(texelith_core::MapKind::Albedo) {
                        self.white_balance_controls(ui);
                    }
                    inspector(self, ui)
                });
        });
        self.workspace.layout.map_properties = Some(section.response.rect);
    }

    fn tile_panel(&mut self, ui: &mut egui::Ui) {
        let header = ui.heading(text("seamless-tiling"));
        self.workspace.layout.tile_tools = Some(header.rect);
        use crate::input_locale::labels::text as label;
        use texelith_core::MaterialIntent::{Tileable, UvTexture};
        let intent = self.session.material_intent();
        for (value, key) in [(Tileable, "intent-tileable"), (UvTexture, "intent-uv")] {
            if ui.selectable_label(intent == value, label(key)).clicked() && value != intent {
                self.action(crate::command_adapter::UiAction::Request(
                    texelith_core::CommandRequest::SetMaterialIntent { intent: value },
                ));
            }
        }
        let uv = self.session.material_intent() == UvTexture;
        if uv {
            ui.label(label("uv-pixels"));
        }
        if let Some(snapshot) = self.session.snapshot() {
            let (mut seamless, painted_mask) = material_ui::options(&snapshot.graph);
            if ui
                .add_enabled(
                    !uv,
                    egui::Checkbox::new(&mut seamless, label("seamless-switch")),
                )
                .on_disabled_hover_text(label("uv-pixels"))
                .changed()
            {
                self.action(crate::command_adapter::UiAction::Request(
                    texelith_core::CommandRequest::ConfigureMaterial {
                        seamless,
                        painted_mask,
                    },
                ));
            }
        }
        if !uv {
            self.seamless_actions(ui, true);
        }
        if let Some(snapshot) = self.session.snapshot() {
            let parameter = ParameterId::SeamlessMethod;
            for node in snapshot.graph.material_nodes() {
                if let MaterialNodeParams::Seamless { .. } = node.params
                    && let Ok(value) = node.params.parameter(parameter)
                {
                    self.procedural_parameter(
                        ui,
                        ParameterAddress {
                            node: node.id,
                            parameter,
                        },
                        value,
                        &parameter.material_descriptor().value_schema,
                        false,
                    );
                }
            }
        }
    }

    fn paint_panel(&mut self, ui: &mut egui::Ui) {
        theme::section_label(ui, text("layers"));
        self.show_layers(ui);
    }
}
