//! One mask stack item: its row, drag handle and edits.
use super::*;

impl Controls {
    /// One row: eye, preview, name, grip and trash; a component also shows its
    /// operation and opacity underneath. Clicking the name opens its parameters.
    pub(super) fn mask_item_row(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
        node: NodeId,
        item: &MaskItem,
        has_height: bool,
    ) -> egui::Response {
        let expanded = self.workspace.mix.mask_item == Some(item.id);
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
                        && let Some(thumb) = self
                            .workspace
                            .mix
                            .mask_images
                            .get(&image.source.content_hash)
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
                source: MaskComponent::Layer { layer, channel, .. },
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
            self.workspace.mix.mask_item = (!expanded).then_some(item.id);
        }
        row.response
    }

    pub(super) fn mask_item_float(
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
    pub(super) fn mask_item_uint(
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
    pub(super) fn apply_item_responses(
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
