//! The mask stack panel: item list, add menu and component sources.
use super::*;

impl Controls {
    pub(super) fn browse_mask_image(&mut self, node: NodeId, replace: Option<u64>) {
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

    pub(in crate::workspace::layers) fn layer_properties_or_mask(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
    ) {
        self.open_pending_masked();
        self.sync_mask_view();
        if self.workspace.mix.mask_view.is_some() {
            self.mix_mask_panel(ui, graph);
            return;
        }
        ui.heading(label("paint-properties"));
        if !self.messages.command.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.messages.command);
        }
        let selected = self.session.view_state().selected_layer;
        let Some((node, data)) =
            selected.and_then(|id| LayerRow::read(&self.session, id).map(|data| (id, data)))
        else {
            self.base_properties(ui);
            return;
        };
        let (_, _, opacity, _, _) = data.metadata();
        let base = self.is_mix_base(node);
        if base {
            ui.weak(label("mix-base-covers"));
        } else {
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
        }
        // Material layers show the picker in their Blend section.
        let blend = match &data {
            LayerRow::Paint(paint) => Some(paint.blend),
            LayerRow::Decal(decal) => Some(decal.blend),
            LayerRow::Group { blend, .. } => Some(*blend),
            LayerRow::Material(_) => None,
        };
        if let Some(blend) = blend
            && let Some(request) = blend_picker(ui, Some((node, blend))).inner
        {
            self.action(UiAction::Request(request));
        }
        let supports_mask = !base && !matches!(data, LayerRow::Paint(_));
        match data {
            LayerRow::Paint(_) => {
                if self.active_paint_tool() == Some(PaintTool::Clone) {
                    ui.weak(label("clone-source-hint"));
                }
            }
            LayerRow::Decal(decal) => {
                self.layer_photo_properties(ui, node, LayerPhotoKind::Decal, &decal.image);
            }
            LayerRow::Material(material) => {
                self.material_layer_properties(ui, node, material, base)
            }
            LayerRow::Group { .. } => {}
        }
        if supports_mask {
            let mut args = fluent_bundle::FluentArgs::new();
            args.set("count", self.mask_items(node).len() as i64);
            let title = crate::workspace::labels::format("mix-mask-section-count", Some(&args));
            let section = egui::CollapsingHeader::new(title)
                .id_salt("mix-mask-section")
                .show(ui, |ui| self.mix_mask_row(ui, node));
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
    fn mix_mask_row(&mut self, ui: &mut egui::Ui, node: NodeId) {
        theme::separator(ui);
        let has_mask = has_layer_mask(&self.session, node);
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

    pub(super) fn mask_items(&self, node: NodeId) -> Vec<MaskItem> {
        self.session
            .layer_document()
            .and_then(|document| document.layers.layer(LayerId(node.0)))
            .and_then(|layer| layer.mask.as_ref())
            .map(|mask| mask.items.clone())
            .unwrap_or_default()
    }

    pub(super) fn mask_edit(&mut self, node: NodeId, edit: MaskItemEdit) {
        self.action(UiAction::Request(CommandRequest::EditMaskItem {
            node,
            edit,
        }));
    }

    /// The mask stack: one row per component or modifier, top to bottom in the
    /// order the mask is built, with one row's parameters open at a time.
    fn mix_mask_panel(&mut self, ui: &mut egui::Ui, graph: &Graph) {
        let Some(node) = self.workspace.mix.mask_view else {
            return;
        };
        self.workspace.layout.mask_drop =
            Some(ui.available_rect_before_wrap().intersect(ui.clip_rect()));
        ui.horizontal_wrapped(|ui| {
            let back = ui.button(label("mix-mask-back"));
            self.workspace.layout.mask_back = Some(back.rect);
            if back.clicked() {
                self.workspace.mix.mask_view = None;
            }
            let mut args = FluentArgs::new();
            args.set("layer", self.flatten_layer_name(node));
            let heading = labels::format("mask-of-layer", Some(&args));
            ui.add(egui::Label::new(egui::RichText::new(&heading).strong()).truncate())
                .on_hover_text(heading);
            self.mask_preset_menu(ui, node, true);
        });
        if self.workspace.mix.mask_view.is_none() {
            return;
        }
        if !self.messages.command.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.messages.command);
        }
        self.generator_controls(ui, node);
        let items = self.mask_items(node);
        if self
            .workspace
            .mix
            .mask_item
            .is_some_and(|open| !items.iter().any(|item| item.id == open))
        {
            self.workspace.mix.mask_item = None;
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
            self.mask_generator_menu(ui, node);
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
        let menu = ui.button(label(if component {
            "mask-add-component"
        } else {
            "mask-add-modifier"
        }));
        let menu_id = menu.id.with("mask-add-menu");
        #[cfg(feature = "harness")]
        if component {
            self.workspace
                .layout
                .viewport_popups
                .insert("mask-components", menu_id);
        }
        egui::Popup::menu(&menu).id(menu_id).show(|ui| {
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
                ui.menu_button(label("mask-item-texture"), |ui| {
                    self.mask_texture_source_entries(ui, node, None);
                });
                ui.menu_button(label("mask-pattern"), |ui| {
                    for (kind, key) in PATTERNS {
                        if ui.button(label(key)).clicked() {
                            self.set_mask_component_source(node, None, pattern_default(kind));
                            ui.close();
                        }
                    }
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
                    if self.messages.command.is_empty() {
                        self.workspace.mix.mask_item = Some(id);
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

    fn set_mask_component_source(
        &mut self,
        node: NodeId,
        id: Option<u64>,
        mut source: MaskComponent,
    ) {
        let Some(doc) = self.session.layer_document() else {
            return;
        };
        let items = doc
            .layers
            .layer(LayerId(node.0))
            .and_then(|layer| layer.mask.as_ref())
            .map_or(&[][..], |mask| mask.items.as_slice());
        let (id, edit) = if let Some(id) = id {
            let Some(item) = items.iter().find(|item| item.id == id) else {
                return;
            };
            if let MaskItemKind::Component {
                source: previous, ..
            } = &item.kind
                && let Some(adjustments) = previous.texture_adjustments()
            {
                source.set_texture_adjustments(adjustments);
            }
            (
                id,
                MaskItemEdit::Set {
                    id,
                    kind: edit_component(&item.kind, source),
                    gesture: None,
                },
            )
        } else {
            let id = items
                .iter()
                .map(|item| item.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            let first = !items
                .iter()
                .any(|item| matches!(item.kind, MaskItemKind::Component { .. }));
            let kind = MaskItemKind::Component {
                source,
                op: if first {
                    MaskOp::Normal
                } else {
                    MaskOp::Multiply
                },
                opacity: 1.0,
            };
            (
                id,
                MaskItemEdit::Add {
                    id,
                    index: items.len(),
                    kind,
                },
            )
        };
        self.mask_edit(node, edit);
        if self.messages.command.is_empty() {
            self.workspace.mix.mask_item = Some(id);
        }
    }

    pub(super) fn mask_texture_source_entries(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        id: Option<u64>,
    ) {
        if ui.button(label("mask-image")).clicked() {
            ui.close();
            self.browse_mask_image(node, id);
        }
        let targets: Vec<_> = self
            .session
            .layer_document()
            .into_iter()
            .flat_map(|doc| doc.layers.mask_targets(LayerId(node.0)))
            .map(|layer| {
                let (key, _) = target_label(layer);
                (
                    layer.id,
                    self.display_layer_name(layer.id.node(), layer.ordinal, key),
                )
            })
            .collect();
        ui.add_enabled_ui(!targets.is_empty(), |ui| {
            ui.menu_button(label("mask-from-layer"), |ui| {
                for (layer, name) in targets {
                    let button = ui.button(name);
                    #[cfg(test)]
                    self.workspace
                        .layout
                        .mask_targets
                        .insert(layer, button.rect);
                    if button.clicked() {
                        self.set_mask_component_source(
                            node,
                            id,
                            MaskComponent::Layer {
                                layer,
                                channel: LayerMaskChannel::Coverage,
                                adjustments: Default::default(),
                            },
                        );
                        ui.close();
                    }
                }
            });
        });
        ui.menu_button(label("mask-source-library"), |ui| {
            self.mask_library_sources(ui, node, id);
        });
        ui.menu_button(label("mask-source-base"), |ui| {
            for (channel, key) in LAYER_CHANNELS
                .into_iter()
                .filter(|(channel, _)| *channel != LayerMaskChannel::Coverage)
            {
                if ui.button(label(key)).clicked() {
                    self.set_mask_component_source(
                        node,
                        id,
                        MaskComponent::BaseMap {
                            channel,
                            adjustments: Default::default(),
                        },
                    );
                    ui.close();
                }
            }
        });
    }

    fn mask_library_sources(&mut self, ui: &mut egui::Ui, node: NodeId, id: Option<u64>) {
        if !self.library.scanned {
            self.refresh_library();
        }
        let channels = [
            (OutputPort::Height, "mask-height"),
            (OutputPort::Albedo, "mask-albedo-luma"),
            (OutputPort::Roughness, "material-solid-roughness"),
            (OutputPort::Metallic, "material-solid-metallic"),
            (OutputPort::Ao, "channel-ao"),
        ];
        let entries: Vec<_> = self
            .library
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, asset)| {
                let target =
                    crate::library::manage::Target::file(asset.name.clone(), asset.path.clone());
                if !self.library.visible(&target) {
                    return None;
                }
                let choices: Vec<_> = channels
                    .into_iter()
                    .filter(|(port, _)| match &asset.kind {
                        crate::library::ItemKind::Project { .. } => true,
                        crate::library::ItemKind::Set(set) => set
                            .selected(self.material_set_extent())
                            .1
                            .iter()
                            .any(|(map, _)| map == *port),
                        crate::library::ItemKind::Smart { .. } => false,
                    })
                    .collect();
                (!choices.is_empty()).then(|| (index, asset.name.clone(), choices))
            })
            .collect();
        if entries.is_empty() {
            ui.weak(label("library-empty-materials"));
        }
        egui::ScrollArea::vertical()
            .max_height(240.)
            .show(ui, |ui| {
                for (index, name, choices) in entries {
                    ui.push_id(index, |ui| {
                        ui.menu_button(name, |ui| {
                            for (channel, key) in choices {
                                if ui.button(label(key)).clicked() {
                                    self.add_library_mask_texture(index, node, id, channel);
                                    ui.close();
                                }
                            }
                        })
                    });
                }
            });
    }
}
