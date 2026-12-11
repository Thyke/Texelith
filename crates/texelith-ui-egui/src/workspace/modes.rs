use super::labels::text;
use crate::{controls::Controls, material_ui, theme};
use texelith_core::{MaterialNodeParams, ParameterAddress, ParameterId, WorkspaceMode};

impl Controls {
    pub(crate) fn show_mode_panel(
        &mut self,
        ui: &mut egui::Ui,
        inspector: impl FnOnce(&mut Self, &mut egui::Ui),
        export: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let mode = self.session.view_state().workspace;
        self.inspectors.parameter_rects.clear();
        if mode == WorkspaceMode::Export {
            self.export_panel(ui, export);
            return;
        }
        if matches!(mode, WorkspaceMode::Generate | WorkspaceMode::Tile)
            && self.session.has_document()
            && ui
                .add_enabled(
                    self.can_send_to_mix(),
                    egui::Button::new(crate::input_locale::labels::command(
                        texelith_core::CommandId::SendToMix,
                    )),
                )
                .clicked()
        {
            self.send_to_mix();
        }
        let scroll = egui::ScrollArea::vertical()
            .id_salt(("mode-panel", mode as u8))
            .show(ui, |ui| match mode {
                WorkspaceMode::Generate => self.generate_panel(ui, inspector),
                WorkspaceMode::Tile => self.tile_panel(ui),
                WorkspaceMode::Paint => self.paint_panel(ui),
                WorkspaceMode::Mix => self.mix_panel(ui),
                WorkspaceMode::Model => {
                    if self.session.has_document() {
                        self.mix_panel(ui);
                    } else if ui.button(text("workspace-model-open")).clicked() {
                        self.browse_preview_asset(true);
                    }
                }
                WorkspaceMode::Export => unreachable!(),
            });
        match mode {
            WorkspaceMode::Paint => self.workspace.layout.layer_list_area = Some(scroll.inner_rect),
            WorkspaceMode::Mix | WorkspaceMode::Model => {
                self.workspace.layout.mix_panel = Some(scroll.inner_rect)
            }
            _ => {}
        }
    }

    fn generate_panel(
        &mut self,
        ui: &mut egui::Ui,
        inspector: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let map = self
            .session
            .snapshot()
            .map(|s| {
                material_ui::labels::text(material_ui::map_label(
                    s.graph.selected_output_ref().port.map_kind(),
                ))
            })
            .unwrap_or_default();
        let section = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            theme::panel_title(ui, format!("{} {}", map, text("properties")))
                .default_open(true)
                .show_unindented(ui, |ui| inspector(self, ui));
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
        theme::separator(ui);
        ui.horizontal(|ui| {
            ui.label(text("tiling"));
            self.tile_counts(ui);
        });
        self.seam_heatmap_toggle(ui);
    }

    fn paint_panel(&mut self, ui: &mut egui::Ui) {
        theme::section_label(ui, text("layers"));
        self.show_layers(ui);
    }

    fn export_panel(&mut self, ui: &mut egui::Ui, export: impl FnOnce(&mut Self, &mut egui::Ui)) {
        self.workspace.layout.export = Some(ui.available_rect_before_wrap());
        ui.heading(text("workspace-export"));
        export(self, ui);
    }
}
