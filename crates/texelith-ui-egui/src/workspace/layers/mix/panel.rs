//! The mix panel: empty state, start card, tool strip and the panel layout.
use super::*;

impl Controls {
    pub(crate) fn empty_mix(&self) -> bool {
        self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix
            && !self.session.has_document()
    }

    pub(crate) fn start_mix(&mut self, base: Option<SolidValues>, extent: u32) {
        self.start_mix_at_extent(base, texelith_core::Extent::square(extent));
    }

    pub(crate) fn start_mix_at_extent(
        &mut self,
        base: Option<SolidValues>,
        extent: texelith_core::Extent,
    ) {
        self.action(UiAction::Request(CommandRequest::NewMix { base, extent }));
        if self.session.has_document() && self.messages.command.is_empty() {
            self.action(UiAction::Request(CommandRequest::SetMesh {
                mesh: texelith_core::PreviewMesh::Plane,
            }));
        }
    }

    pub(crate) fn mix_needs_material(&self) -> bool {
        self.session
            .layer_document()
            .is_some_and(|doc| doc.has_mix_placeholder() && doc.layers.is_empty())
    }

    pub(crate) fn is_mix_base(&self, node: NodeId) -> bool {
        self.session
            .layer_document()
            .and_then(|doc| doc.mix_base_layer())
            == Some(LayerId(node.0))
    }

    pub(crate) fn mix_start_card(&mut self, ui: &mut egui::Ui) {
        let bounds = ui.available_rect_before_wrap();
        ui.vertical_centered(|ui| {
            ui.add_space((bounds.height() * 0.4).max(theme::SM));
            ui.weak(label("mix-start-hint"));
            ui.horizontal_wrapped(|ui| {
                // The New Mix dialog asks for the name and resolution.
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
        self.sync_mask_view();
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
        self.mix_layer_add_tools(ui);
        self.masked_add_banner(ui);
        let snapshot = if self.session.document_revision() != revision {
            self.session.snapshot().unwrap_or(snapshot)
        } else {
            snapshot
        };
        let snapshot = self.layer_rows_snapshot(ui, snapshot, true);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            self.mix_add_mask_button(ui);
            self.layer_selection_tools(ui, snapshot.graph.material_nodes().len());
        });
        self.smart_name_field(ui);
        self.sync_mask_view();
        theme::separator(ui);
        self.layer_properties_or_mask(ui, &snapshot.graph);
        // A row opened or closed this frame retargets the brush right away.
        self.sync_mask_paint();
    }

    fn mix_add_mask_button(&mut self, ui: &mut egui::Ui) {
        let target = self.session.view_state().selected_layer.filter(|&node| {
            !self.is_mix_base(node)
                && self.session.layer_document().is_some_and(|doc| {
                    doc.layers.walk().any(|layer| {
                        layer.id.node() == node && layer.supports_mask() && layer.mask.is_none()
                    })
                })
        });
        let button = ui
            .add_enabled_ui(target.is_some() && !self.layer_edit_busy(), |ui| {
                studio::small_button(ui, Icon::Mask, &label("layer-add-mask-tip"), false)
            })
            .inner;
        if button.clicked()
            && let Some(node) = target
        {
            self.add_mask_and_open(node);
        }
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
}
