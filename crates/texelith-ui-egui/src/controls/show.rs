//! The per-frame UI entry point.
use super::*;

impl Controls {
    pub fn show(&mut self, root: &mut egui::Ui) {
        if self.material_mode {
            self.show_material(root);
            return;
        }
        let ctx = root.ctx().clone();
        self.global_input(&ctx);
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let focused = self.scripted || ctx.input(|i| i.focused);
        egui::Panel::right("controls")
            .default_size(300.0)
            .show(root, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.scripted {
                        ui.disable();
                    }
                    ui.heading(crate::input_locale::labels::text(
                        "legacy-material-controls",
                    ));
                    if self.diagnostic {
                        ui.colored_label(
                            egui::Color32::YELLOW,
                            "Diagnostic fixture — no image loaded",
                        );
                    } else if self.session.snapshot().is_none() {
                        ui.label(crate::input_locale::labels::text("legacy-no-image-loaded"));
                    }
                    ui.horizontal(|ui| {
                        ui.label(crate::input_locale::labels::text("legacy-image-path"));
                        let r = ui.text_edit_singleline(&mut self.path);
                        if self.focus == Some(CommandId::NewFromImage) {
                            r.request_focus();
                            self.focus = None;
                        }
                    });
                    if ui
                        .button(crate::input_locale::labels::text("legacy-new-from-image"))
                        .clicked()
                        && !self.path.is_empty()
                    {
                        self.request_image(self.path.clone().into());
                    }
                    ui.checkbox(
                        &mut self.workspace.material.linear_height,
                        crate::input_locale::labels::text(
                            "legacy-import-as-linear-height-red-channel",
                        ),
                    );
                    ui.small(crate::input_locale::labels::text(
                        "legacy-otherwise-srgb-photo-luminance-applies-to-the-next-import",
                    ));
                    ui.small(crate::input_locale::labels::text(
                        "legacy-a-successful-load-clears-history-alpha-icc-and-exif-are-ignored",
                    ));
                    let snapshot = self.session.snapshot();
                    if let Some(snapshot) = snapshot {
                        for (kind, parameter, label) in [
                            (NodeKind::Levels, ParameterId::Black, "Black"),
                            (NodeKind::Levels, ParameterId::White, "White"),
                            (NodeKind::Levels, ParameterId::Gamma, "Gamma"),
                            (
                                NodeKind::Blur,
                                ParameterId::SigmaSourcePx,
                                "Blur (source px)",
                            ),
                            (
                                NodeKind::NormalFromHeight,
                                ParameterId::Strength,
                                "Normal strength",
                            ),
                        ] {
                            if let Some(node) = snapshot
                                .graph
                                .nodes()
                                .iter()
                                .find(|n| n.params.kind() == kind)
                            {
                                let address = ParameterAddress {
                                    node: node.id,
                                    parameter,
                                };
                                let mut value = node.params.parameter(parameter).unwrap();
                                let d = parameter.descriptor();
                                let r = crate::theme::slider(
                                    ui,
                                    egui::Slider::new(&mut value, d.min..=d.max)
                                        .text(crate::input_locale::labels::legacy(label)),
                                );
                                #[cfg(test)]
                                if parameter == ParameterId::Gamma {
                                    self.slider_rect = Some(r.rect);
                                }
                                if matches!(
                                    self.focus,
                                    Some(CommandId::SetParameter | CommandId::BeginGesture)
                                ) {
                                    r.request_focus();
                                    self.focus = None;
                                }
                                if !escape
                                    && focused
                                    && !self.import_interrupted_drag
                                    && self.suppressed_slider != Some(address)
                                {
                                    if r.drag_started() {
                                        self.action(UiAction::DragBegin { address });
                                    }
                                    if r.changed() {
                                        self.action(UiAction::Change {
                                            address,
                                            value: ParameterValue::Float(value),
                                        });
                                    }
                                    if r.drag_stopped() {
                                        self.action(UiAction::DragRelease);
                                    }
                                }
                            }
                        }
                        ui.separator();
                        ui.label(crate::input_locale::labels::text("legacy-selected-output"));
                        for node in snapshot.graph.nodes().iter().filter(|n| {
                            matches!(
                                n.params.kind(),
                                NodeKind::Levels | NodeKind::Blur | NodeKind::NormalFromHeight
                            )
                        }) {
                            let label = format!("{:?} ({})", node.params.kind(), node.id.0);
                            let r = ui.selectable_label(
                                snapshot.graph.selected_output() == node.id,
                                label,
                            );
                            if self.focus == Some(CommandId::SelectOutput) {
                                r.request_focus();
                                self.focus = None;
                            }
                            if r.clicked() {
                                self.action(UiAction::Request(CommandRequest::SelectOutput {
                                    output: node.id,
                                }));
                            }
                        }
                    } else {
                        ui.add_enabled(
                            false,
                            egui::Slider::new(&mut 0.0, 0.0..=1.0).text(
                                crate::input_locale::labels::text(
                                    "legacy-parameters-require-an-image",
                                ),
                            ),
                        );
                    }
                    ui.separator();
                    let history = self.session.history();
                    ui.label(format!(
                        "Undo: {} | Redo: {} | History: {} bytes",
                        history.undo_entries, history.redo_entries, history.byte_count
                    ));
                    let entries = self.adapter.palette(&self.session);
                    ui.horizontal(|ui| {
                        for id in [CommandId::Undo, CommandId::Redo] {
                            let e = entries.iter().find(|e| e.id == id).unwrap();
                            if ui
                                .add_enabled(e.enabled, egui::Button::new(&e.label))
                                .clicked()
                            {
                                self.invoke(id, ActionOrigin::Menu);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::input_locale::labels::text("legacy-png-path"));
                        let r = ui.text_edit_singleline(&mut self.destination);
                        if self.focus == Some(CommandId::SavePng) {
                            r.request_focus();
                            self.focus = None;
                        }
                    });
                    let can_save = entries
                        .iter()
                        .any(|e| e.id == CommandId::SavePng && e.enabled);
                    if ui
                        .add_enabled(
                            can_save && !self.destination.is_empty(),
                            egui::Button::new(crate::input_locale::labels::text("legacy-save-png")),
                        )
                        .clicked()
                    {
                        let map = self
                            .session
                            .snapshot()
                            .and_then(|s| {
                                s.graph.node(s.graph.selected_output()).map(|n| {
                                    if n.params.kind() == NodeKind::NormalFromHeight {
                                        MapKind::Normal
                                    } else {
                                        MapKind::Height
                                    }
                                })
                            })
                            .unwrap();
                        self.save_png(self.destination.clone().into(), map);
                    }
                    if !self.effects.is_empty() {
                        ui.label(format!(
                            "{} effect(s) pending application I/O",
                            self.effects.len()
                        ));
                    }
                    if !self.messages.command.is_empty() {
                        ui.colored_label(egui::Color32::LIGHT_RED, &self.messages.command);
                    }
                    if ui
                        .button(crate::input_locale::labels::text("commands"))
                        .clicked()
                    {
                        self.open_palette();
                    }
                });
            });
        if self.palette.open {
            egui::Window::new(crate::input_locale::labels::text("commands"))
                .collapsible(false)
                .show(root, |ui| {
                    self.palette_search(ui);
                    for e in self.adapter.palette(&self.session) {
                        if format!("{} {}", e.id.as_str(), e.label)
                            .to_lowercase()
                            .contains(&self.palette.search.to_lowercase())
                            && ui
                                .add_enabled(
                                    e.enabled,
                                    egui::Button::new(format!("{} — {}", e.id.as_str(), e.label)),
                                )
                                .clicked()
                        {
                            self.invoke(e.id, ActionOrigin::Palette);
                            self.palette.open = false;
                        }
                    }
                });
        }
        self.input_dialogs(root);
        if ctx.input(|i| !i.pointer.any_down()) {
            self.suppressed_slider = None;
            self.import_interrupted_drag = false;
        }
    }
}
