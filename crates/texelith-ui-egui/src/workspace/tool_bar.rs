use super::{labels::text, layers, studio};
use crate::{controls::Controls, inspectors::PaintTool, material_ui, theme};
use texelith_core::{CloneMode, MapKind, WorkspaceMode};

impl Controls {
    pub(crate) fn tool_options_bar(&mut self, root: &mut egui::Ui) {
        let bar = egui::Panel::top("tool-options")
            .exact_size(theme::XL + theme::MD)
            .resizable(false)
            .show(root, |ui| {
                let width = ui.available_width();
                egui::ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::XS;
                            ui.spacing_mut().slider_width =
                                (width / 16.).clamp(theme::XL, theme::XL * 4.);
                            match self.session.view_state().workspace {
                                WorkspaceMode::Paint => self.paint_options(ui, width),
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

    fn paint_options(&mut self, ui: &mut egui::Ui, width: f32) {
        let Some(tool) = self.active_paint_tool() else {
            return;
        };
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
            let current = &mut self.inspectors.brush.hardness;
            for (key, hardness) in [
                ("brush-preset-soft", 0.2),
                ("brush-preset-medium", 0.6),
                ("brush-preset-hard", 1.0),
            ] {
                let mut checked = (*current - hardness).abs() <= 1e-6;
                if ui.checkbox(&mut checked, text(key)).clicked() {
                    *current = hardness;
                    ui.close();
                }
            }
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
