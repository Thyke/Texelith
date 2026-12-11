use super::*;
use crate::inspectors::PaintTool;
use crate::theme;
use crate::workspace::{self, Card, labels::text as label};

impl Controls {
    fn show_tool_rail(&mut self, root: &mut egui::Ui) {
        use crate::workspace::studio::{self, Icon};
        let rail = egui::Panel::left("studio-tool-rail")
            .exact_size(80.)
            .resizable(false)
            .show(root, |ui| {
                for (icon, tool, key, shortcut) in [
                    (
                        Icon::Brush,
                        PaintTool::Brush,
                        "tool-brush",
                        "tool-brush-shortcut",
                    ),
                    (
                        Icon::Clone,
                        PaintTool::Clone,
                        "tool-clone",
                        "tool-clone-shortcut",
                    ),
                    (
                        Icon::Eraser,
                        PaintTool::Eraser,
                        "tool-eraser",
                        "tool-eraser-shortcut",
                    ),
                    (
                        Icon::Transform,
                        PaintTool::Transform,
                        "tool-transform",
                        "tool-transform-shortcut",
                    ),
                ] {
                    let active = self.active_paint_tool() == Some(tool);
                    let enabled = self.paint_tool_enabled(tool);
                    ui.add_enabled_ui(enabled, |ui| {
                        egui::Frame::new().inner_margin(theme::XS).show(ui, |ui| {
                            ui.set_min_size(egui::vec2(54., 65.));
                            ui.vertical_centered(|ui| {
                                let tooltip = label(shortcut);
                                let response = studio::tool_button(ui, icon, &tooltip, active);
                                let response = if let Some(hint) = self.paint_tool_hint(tool) {
                                    response.on_disabled_hover_text(format!(
                                        "{tooltip}\n{}",
                                        label(hint)
                                    ))
                                } else {
                                    response
                                };
                                if response.clicked() {
                                    self.set_paint_tool((!active).then_some(tool));
                                }
                                ui.small(label(key));
                            });
                        });
                    });
                    theme::separator(ui);
                }
            });
        self.workspace.layout.tool_rail = Some(rail.response.rect);
    }

    pub(super) fn workspace_panels(
        &mut self,
        root: &mut egui::Ui,
        inspector: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        // Follow selection, row and workspace changes made since the last frame.
        self.sync_mask_paint();
        let in_mix = self.active == crate::controls::DocumentFamily::Mix;
        if !in_mix {
            self.material_header(root);
        }
        if self.session.view_state().workspace == texelith_core::WorkspaceMode::Paint
            || (in_mix && self.active_paint_tool().is_some())
        {
            self.tool_options_bar(root);
        }
        self.workspace.layout.update_from_project = None;
        let bake = self.library_status();
        if self.library.running.is_some() || !self.library.queue.is_empty() {
            // Bakes advance in the integration tick; keep frames coming.
            root.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        egui::Panel::bottom("studio-status")
            .exact_size(30.)
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    let busy = self.export_busy() || self.workspace.busy || bake.is_some();
                    let failed = !self.export_feedback.is_empty();
                    let command_failed = !self.export_busy() && !self.message.is_empty();
                    let mesh_error = self
                        .preview
                        .mesh_error
                        .as_ref()
                        .filter(|_| !failed && !self.export_busy());
                    if busy {
                        ui.spinner();
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(18., 18.), egui::Sense::hover());
                        let color = if failed || mesh_error.is_some() {
                            ui.visuals().error_fg_color
                        } else {
                            theme::SUCCESS
                        };
                        ui.painter().circle_filled(rect.center(), theme::XS, color);
                    }
                    let status = if failed {
                        self.export_feedback.clone()
                    } else if self.export_busy() {
                        crate::input_locale::labels::text("export-busy")
                    } else if let Some(error) = mesh_error {
                        error.clone()
                    } else if command_failed {
                        self.message.clone()
                    } else if let Some(status) = &bake {
                        status.clone()
                    } else if let Some((status, started)) = &self.toast
                        && started.elapsed() < std::time::Duration::from_secs(8)
                    {
                        status.clone()
                    } else if let Some(status) = self.paint_status() {
                        status
                    } else if busy {
                        label("processing")
                    } else {
                        label("ready")
                    };
                    let hover = mesh_error.cloned().unwrap_or_else(|| {
                        format!("{}\n{}", self.workspace.status, self.export_detail)
                    });
                    let status = if failed || command_failed || mesh_error.is_some() {
                        egui::RichText::new(status).color(ui.visuals().error_fg_color)
                    } else {
                        egui::RichText::new(status)
                    };
                    if bake.is_some()
                        && self.library.busy()
                        && ui
                            .small_button("\u{d7}")
                            .on_hover_text(label("library-bake-cancel"))
                            .clicked()
                    {
                        self.cancel_library_bakes();
                    }
                    ui.add(egui::Label::new(status).truncate())
                        .on_hover_text(hover);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label("sRGB / Linear (Auto)")
                            .on_hover_text(&self.gpu_label);
                        theme::separator(ui);
                        ui.label("PBR (8 / 16-bit)").on_hover_text(&self.gpu_label);
                        if let Some(snapshot) = self.session.snapshot()
                            && let Ok(extent) = snapshot
                                .graph
                                .material_output_extent(snapshot.graph.selected_output_ref())
                        {
                            theme::separator(ui);
                            ui.label(format!("{} \u{d7} {}", extent.width, extent.height))
                                .on_hover_text(&self.gpu_label);
                        }
                    });
                });
            });
        if self.empty_mix() {
            self.show_library(root);
            return;
        }
        let width = root.ctx().content_rect().width();
        // egui resolves clicks against the last presented widgets before this pass.
        // Apply the toggle before reserving the panel and laying out the viewport.
        if self
            .workspace
            .inspector_toggle_id
            .and_then(|id| root.ctx().read_response(id))
            .is_some_and(|button| button.clicked())
        {
            self.workspace.inspector_open = Some(!self.workspace.inspector_is_open(width));
        }
        let inspector_open = self.workspace.inspector_is_open(width);
        let expanded_width = (width * 0.227).clamp(228., 470.);
        let panel_width = if inspector_open { expanded_width } else { 42. };
        if self.workspace.last_width != Some(width) {
            let id = root.scope_id().with("material_inspector");
            root.ctx().data_mut(|data| {
                data.insert_persisted(
                    id,
                    egui::containers::panel::PanelState {
                        outer_rect: egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(expanded_width, 1.),
                        ),
                    },
                )
            });
            self.workspace.last_width = Some(width);
        }
        let panel = egui::Panel::right(if inspector_open {
            "material_inspector"
        } else {
            "material_inspector_closed"
        })
        .default_size(panel_width)
        .min_size(if inspector_open { 240. } else { 42. })
        .max_size(panel_width)
        .resizable(inspector_open)
        .show(root, |ui| {
            workspace::bounded_panel_contents(ui, |ui| {
                ui.spacing_mut().item_spacing.y = theme::XS;
                if !in_mix || !inspector_open {
                    self.inspector_toggle(ui, inspector_open);
                }
                if inspector_open {
                    if in_mix {
                        self.show_mix_panel(ui);
                    } else {
                        theme::separator(ui);
                        self.show_material_panel(ui, inspector);
                    }
                }
            });
        });
        if inspector_open {
            self.workspace.layout.inspector = Some(panel.response.rect);
        }
        // The library is declared first so it sits outermost; the tool rail
        // then lands between it and the viewport.
        let mode = self.session.view_state().workspace;
        if matches!(mode, texelith_core::WorkspaceMode::Mix) {
            self.show_library(root);
        }
        if mode == texelith_core::WorkspaceMode::Paint {
            self.show_tool_rail(root);
        }
    }

    pub(crate) fn inspector_toggle(&mut self, ui: &mut egui::Ui, open: bool) {
        let toggle = if open {
            ui.small_button("»")
                .on_hover_text(label("show-right-panel"))
        } else {
            workspace::studio::small_button(
                ui,
                workspace::studio::Icon::Batch,
                &label("show-right-panel"),
                false,
            )
        };
        self.workspace.inspector_toggle_id = Some(toggle.id);
        self.workspace.layout.inspector_toggle = Some(toggle.rect);
    }

    /// Default export content; the application can replace this leaf via `show_workspace_with`.
    pub fn show_simple_export(&mut self, ui: &mut egui::Ui) {
        self.show_material_export(ui);
    }

    pub(crate) fn show_png_export(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(label("destination"));
            let response =
                ui.add(egui::TextEdit::singleline(&mut self.destination).desired_width(200.0));
            self.workspace.layout.png_destination = Some(response.rect);
            if ui
                .button(crate::input_locale::labels::text("native-browse"))
                .clicked()
            {
                self.browse_png();
            }
            if self.focus == Some(CommandId::SavePng) {
                response.request_focus();
                response.scroll_to_me(None);
                self.focus = None;
            }
            let selected = self
                .session
                .snapshot()
                .map(|s| s.graph.selected_output_ref().port.map_kind());
            let save = ui.add_enabled(
                selected.is_some() && !self.destination.is_empty(),
                egui::Button::new(label("save-png")),
            );
            self.workspace.layout.save_png = Some(save.rect);
            if save.clicked() {
                self.save_png(self.destination.clone().into(), selected.unwrap());
            }
            ui.small(label("png-depth"));
        });
    }

    pub(crate) fn map_choices(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: Option<&texelith_core::EvaluationSnapshot>,
        dropdown: bool,
    ) {
        for map in MAPS {
            if dropdown {
                ui.horizontal(|ui| self.map_card(ui, snapshot, map, true));
            } else {
                self.map_card(ui, snapshot, map, false);
            }
        }
    }

    fn map_card(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: Option<&texelith_core::EvaluationSnapshot>,
        map: MapKind,
        dropdown: bool,
    ) {
        let enabled = snapshot.is_some_and(|s| material_ui::supported(s, map));
        let selected =
            snapshot.is_some_and(|s| s.graph.selected_output_ref().port.map_kind() == map);
        let state = self
            .session
            .view_state()
            .maps
            .get(&map)
            .copied()
            .unwrap_or_default();
        let badge = snapshot.map_or("Procedural", |s| workspace::source_badge(s, map));
        let name = match map {
            MapKind::Roughness => label("map-rough"),
            MapKind::Metallic => label("map-metal"),
            _ => text(material_ui::map_label(map)),
        };
        let response = ui
            .add_enabled_ui(enabled, |ui| theme::segment(ui, selected, name))
            .inner;
        response.clone().on_hover_ui(|ui| {
            ui.label(text(material_ui::map_label(map)));
            if let Some(preview) = self.workspace.thumbnails.get_mut(&map) {
                let texture = preview.texture.get_or_insert_with(|| {
                    ui.ctx().load_texture(
                        format!("map-card-{map:?}"),
                        preview.image.clone(),
                        egui::TextureOptions::LINEAR,
                    )
                });
                ui.image((texture.id(), texture.size_vec2()));
            }
        });
        if response.clicked() && enabled {
            self.action(UiAction::Request(CommandRequest::SelectMap { map }));
        }
        let mut visibility = egui::Rect::NOTHING;
        let mut lock = egui::Rect::NOTHING;
        let options = |ui: &mut egui::Ui| {
            ui.add_enabled_ui(enabled, |ui| {
                let mut visible = state.visible;
                let r = ui
                    .checkbox(&mut visible, label("visible"))
                    .on_hover_text(label("visibility-help"));
                visibility = r.rect;
                if r.changed() {
                    self.action(UiAction::Request(CommandRequest::SetVisible {
                        map,
                        visible,
                    }));
                }
                let mut locked = state.locked;
                let r = ui
                    .checkbox(&mut locked, label("locked"))
                    .on_hover_text(label("lock-help"));
                lock = r.rect;
                if r.changed() {
                    self.action(UiAction::Request(CommandRequest::SetLocked { map, locked }));
                }
            });
            ui.small(label(if badge == "Manual" {
                "manual"
            } else {
                "procedural"
            }));
        };
        if dropdown {
            ui.menu_button("…", options)
                .response
                .on_hover_text(label("properties"));
            if response.clicked() {
                ui.close();
            }
        } else {
            response.context_menu(options);
        }
        self.workspace.layout.cards.insert(
            map,
            Card {
                select: response.rect,
                visibility,
                lock,
                badge,
            },
        );
    }

    pub(crate) fn map_options(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &texelith_core::EvaluationSnapshot,
    ) {
        theme::separator(ui);
        let mut tiles = self.session.view_state().tiles;
        let tileable = self.session.material_intent() == texelith_core::MaterialIntent::Tileable;
        ui.add_enabled_ui(tileable, |ui| {
            ui.horizontal(|ui| {
                ui.label(label("tiling"));
                for count in [1, 2, 3] {
                    if ui
                        .selectable_value(&mut tiles.count, count, format!("{count} x {count}"))
                        .changed()
                    {
                        self.action(UiAction::Request(CommandRequest::SetTiles { tiles }));
                    }
                }
            })
        })
        .response
        .on_disabled_hover_text(crate::input_locale::labels::text("uv-tiling"));
        let mut heatmap = self.heatmap;
        if ui.checkbox(&mut heatmap, text("Seam heatmap")).changed() {
            self.action(UiAction::Request(CommandRequest::InspectSeams {
                enabled: heatmap,
            }));
        }
        let (mut seamless, mut mask) = material_ui::options(&snapshot.graph);
        if ui
            .add_enabled(
                tileable,
                egui::Checkbox::new(&mut seamless, text("Seamless")),
            )
            .on_disabled_hover_text(crate::input_locale::labels::text("uv-pixels"))
            .changed()
            | ui.checkbox(&mut mask, text("Use painted mask")).changed()
        {
            self.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                seamless,
                painted_mask: mask,
            }));
        }
        for map in [MapKind::Mask, MapKind::Curvature, MapKind::Cavity] {
            if material_ui::supported(snapshot, map)
                && ui.small_button(text(material_ui::map_label(map))).clicked()
            {
                self.action(UiAction::Request(CommandRequest::SelectMap { map }));
            }
        }
    }
}
