//! The layer list: rows, drag and drop, thumbnails and the panel entry point.
use super::*;

fn layer_name(ordinal: u32, key: &str) -> String {
    let mut args = FluentArgs::new();
    args.set("ordinal", ordinal);
    labels::format(key, Some(&args))
}

pub(super) enum LayerRow {
    Paint(PaintRow),
    Decal(Decal),
    Material(MaterialLayer),
    Group {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        blend: LayerBlend,
    },
}

impl LayerRow {
    pub(super) fn read(session: &texelith_core::Session, id: NodeId) -> Option<Self> {
        let doc = session.layer_document()?;
        let layer = doc.layers.layer(LayerId(id.0))?;
        match &layer.kind {
            LayerKind::Group { .. } => Some(Self::Group {
                ordinal: layer.ordinal,
                opacity: layer.opacity,
                visible: layer.visible,
                blend: layer.blend,
            }),
            LayerKind::Paint { strokes, .. } => {
                Some(Self::Paint(PaintRow::read(doc, layer, strokes)))
            }
            LayerKind::Decal { .. } => Decal::read(layer).map(Self::Decal),
            LayerKind::Material { .. } => material_layer(session, id).map(Self::Material),
        }
    }

    pub(super) fn metadata(&self) -> (&'static str, u32, f32, bool, Option<Icon>) {
        match self {
            Self::Paint(data) => (
                "paint-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                None,
            ),
            Self::Decal(data) => (
                "decal-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                Some(Icon::Image),
            ),
            Self::Material(data) => (
                match &data.source {
                    MaterialPropertiesSource::Set(maps) if maps.opacity.is_some() => {
                        "atlas-layer-name"
                    }
                    MaterialPropertiesSource::Noise(_) => "noise-layer-name",
                    MaterialPropertiesSource::Liquid(_) => "liquid-layer-name",
                    // An Adjust layer (A-1): a full-coverage solid writing some channels.
                    MaterialPropertiesSource::Solid(_)
                        if !data.height_blend && data.channels.adjusts_only() =>
                    {
                        "adjust-layer-name"
                    }
                    _ => "material-layer-name",
                },
                data.ordinal,
                data.opacity,
                data.visible,
                Some(Icon::Layers),
            ),
            Self::Group {
                ordinal,
                opacity,
                visible,
                ..
            } => (
                "group-layer-name",
                *ordinal,
                *opacity,
                *visible,
                Some(Icon::Folder),
            ),
        }
    }
}

impl Controls {
    pub(super) fn display_layer_name(&self, node: NodeId, ordinal: u32, key: &str) -> String {
        self.session
            .layer_document()
            .and_then(|doc| doc.layers.layer(LayerId(node.0)))
            .and_then(|layer| layer.name.clone())
            .or_else(|| {
                if self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix {
                    self.layer_source_name(node)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| layer_name(ordinal, key))
    }

    /// Layer rows from the top of each level down to the base.
    fn layer_rows(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &texelith_core::EvaluationSnapshot,
        mix: bool,
    ) {
        let tree = self.layer_tree();
        let root = LayerLevel::root(&tree);
        let primary = self.session.view_state().selected_layer;
        let selection = &mut self.workspace.layer_tree;
        selection.sync_selection(primary);
        if let Some(position) = primary.and_then(|node| root.find(node)) {
            selection
                .selected
                .retain(|&node| position.level.index_of(node).is_some());
        }
        self.layer_level_rows(ui, root, root, mix);
        if tree
            .iter()
            .any(|entry| entry.children.as_ref().is_some_and(|rows| !rows.is_empty()))
        {
            let (_, drop_area) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), theme::MD),
                egui::Sense::hover(),
            );
            if let Some(drag) = self.layer_drag(&drop_area)
                && let Some(source) = root.find(drag.node)
                && source.level.parent.is_some()
                && let Ok(request) = layer_move(source, root, 0)
            {
                self.layer_drop(ui, &drop_area, DropPlacement::Above, request);
            }
        }
        if self
            .session
            .layer_document()
            .is_some_and(|doc| doc.has_mix_placeholder())
        {
            return;
        }
        let map = self.map_under_mask(snapshot.graph.selected_output_ref());
        let state = self
            .session
            .view_state()
            .maps
            .get(&map)
            .copied()
            .unwrap_or_default();
        self.layer_row(ui, None, state.visible, mix, None);
        if mix
            && self
                .session
                .layer_document()
                .is_some_and(|doc| doc.base_solid().is_none())
        {
            ui.weak(label("mix-base-hint"));
        }
    }

    fn layer_level_rows(
        &mut self,
        ui: &mut egui::Ui,
        root: LayerLevel<'_>,
        level: LayerLevel<'_>,
        mix: bool,
    ) {
        for (index, entry) in level.entries.iter().enumerate().rev() {
            let node = entry.node;
            let position = LayerPosition { level, index };
            if let Some(data) = LayerRow::read(&self.session, node) {
                let mask = (mix && !self.is_mix_base(node) && !matches!(data, LayerRow::Paint(_)))
                    .then(|| has_layer_mask(&self.session, node));
                let row = self.layer_row(ui, Some((position, &data)), false, mix, mask);
                if let Some(drag) = self.layer_drag(&row)
                    && let Some(source) = root.find(drag.node)
                    && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    && let Some((placement, request)) =
                        drop_on_layer(source, position, row.rect, pointer.y)
                    && self.layer_drop(ui, &row, placement, request)
                    && placement == DropPlacement::Into
                {
                    self.workspace.layer_tree.collapsed.remove(&node);
                }
                // A library tile dropped on a row goes above that row.
                if mix
                    && row
                        .dnd_hover_payload::<crate::workspace::library::LibraryDrag>()
                        .is_some()
                {
                    ui.painter().hline(
                        row.rect.x_range(),
                        row.rect.top(),
                        egui::Stroke::new(2., theme::ACCENT),
                    );
                    if let Some(entry) =
                        row.dnd_release_payload::<crate::workspace::library::LibraryDrag>()
                    {
                        self.arm_masked_drop(ui, *entry);
                        self.add_library_entry(*entry, Some(node));
                    }
                }
            }
            if let Some(children) = position.children()
                && !self.workspace.layer_tree.collapsed.contains(&node)
            {
                self.layer_level_rows(ui, root, children, mix);
            }
        }
    }

    /// Returns true when the selected layer has editable properties.
    pub(crate) fn show_layers(&mut self, ui: &mut egui::Ui) -> bool {
        let revision = self.session.document_revision();
        let snapshot = self.session.snapshot();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            ui.add_enabled_ui(snapshot.is_some(), |ui| self.add_layer_menu(ui));
            self.layer_selection_tools(
                ui,
                snapshot
                    .as_ref()
                    .map_or(0, |snapshot| snapshot.graph.material_nodes().len()),
            );
        });
        let snapshot = if self.session.document_revision() != revision {
            self.session.snapshot()
        } else {
            snapshot
        };
        let Some(snapshot) = snapshot else {
            ui.add_enabled(false, egui::Label::new(label("base-layer")));
            blend_picker(ui, None);
            return false;
        };
        let snapshot = self.layer_rows_snapshot(ui, snapshot, false);
        theme::separator(ui);
        if self.active == crate::controls::DocumentFamily::Material
            && self.session.view_state().selected_layer.is_some()
        {
            self.inspectors.parameter_rects.clear();
            self.layer_properties_or_mask(ui, &snapshot.graph);
            self.sync_mask_paint();
            return true;
        }
        theme::section_label(ui, label("paint-properties"));
        if !self.messages.command.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.messages.command);
        }
        let Some((node, data)) = self
            .session
            .view_state()
            .selected_layer
            .and_then(|id| LayerRow::read(&self.session, id).map(|data| (id, data)))
        else {
            blend_picker(ui, None);
            self.paint_tools(ui);
            return false;
        };
        self.inspectors.parameter_rects.clear();
        if matches!(data, LayerRow::Material(_)) {
            return true;
        }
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
            LayerRow::Group { blend, .. } => Some(*blend),
            LayerRow::Material(_) => None,
        };
        if let Some(blend) = blend
            && let Some(request) = blend_picker(ui, Some((node, blend))).inner
        {
            self.action(UiAction::Request(request));
        }
        if let LayerRow::Decal(decal) = &data {
            self.layer_photo_properties(ui, node, LayerPhotoKind::Decal, &decal.image);
        }
        if matches!(data, LayerRow::Decal(_) | LayerRow::Group { .. }) {
            theme::separator(ui);
            theme::section_label(ui, label("mask-section"));
        }
        if self.active_paint_tool() == Some(PaintTool::Clone) {
            ui.weak(label("clone-source-hint"));
        }
        true
    }

    pub(super) fn layer_rows_snapshot(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: texelith_core::EvaluationSnapshot,
        mix: bool,
    ) -> texelith_core::EvaluationSnapshot {
        let revision = self.session.document_revision();
        self.layer_rows(ui, &snapshot, mix);
        if self.session.document_revision() != revision {
            self.session.snapshot().unwrap_or(snapshot)
        } else {
            snapshot
        }
    }

    fn layer_row(
        &mut self,
        ui: &mut egui::Ui,
        layer: Option<(LayerPosition<'_>, &LayerRow)>,
        base_visible: bool,
        mix: bool,
        mask: Option<bool>,
    ) -> egui::Response {
        let position = layer.map(|(position, _)| position);
        let node = position.map(|position| position.entry().node);
        let group = position.and_then(LayerPosition::children);
        let clipped = position.is_some_and(|position| position.entry().clipped);
        let (name, visible, opacity, icon) = layer.map_or_else(
            || {
                let name = if self
                    .session
                    .layer_document()
                    .and_then(|doc| doc.base_solid())
                    .is_some()
                {
                    label("mix-base-solid")
                } else {
                    let photo = self.session.layer_document().and_then(|doc| {
                        doc.base
                            .graph
                            .iter()
                            .find_map(|node| node.params.color_source())
                    });
                    photo.map_or_else(
                        || label("mix-base-name"),
                        |source| {
                            let mut args = FluentArgs::new();
                            args.set("filename", self.source_filename(source));
                            labels::format("base-photo", Some(&args))
                        },
                    )
                };
                (name, base_visible, 1., None)
            },
            |(position, data)| {
                let (key, ordinal, opacity, visible, icon) = data.metadata();
                let name = self.display_layer_name(position.entry().node, ordinal, key);
                (name, visible, opacity, icon)
            },
        );
        let source_state = node
            .filter(|_| mix)
            .and_then(|node| self.layer_source_state(node))
            .filter(|state| *state != crate::library::SourceState::Current);
        let channels = layer.and_then(|(_, data)| match data {
            LayerRow::Paint(paint) => Some(paint.painted_channels),
            _ => None,
        });
        let badge = layer.and_then(|(_, data)| blend_badge(data));
        let selected = node.map_or_else(
            || self.session.view_state().selected_layer.is_none(),
            |node| self.workspace.layer_tree.selected.contains(&node),
        );
        // While this layer's mask is open, the mask thumbnail carries the
        // highlight instead of the row, showing which of the two is edited.
        let mask_open = node.is_some() && self.workspace.mix.mask_view == node;
        let mut frame = egui::Frame::group(ui.style()).inner_margin(theme::XS);
        if selected && !mask_open {
            frame.fill = theme::HOVER;
        }
        let row = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::XS;
                let clip = position.map(|position| {
                    let hint = self.clip_disabled(position);
                    let response = ui
                        .add_enabled_ui(hint.is_none(), |ui| {
                            ui.allocate_exact_size(
                                egui::Vec2::splat(theme::MD),
                                egui::Sense::click(),
                            )
                            .1
                        })
                        .inner;
                    let indent = theme::MD * position.level.depth as f32
                        + if clipped { theme::XS } else { 0. };
                    if indent > 0. {
                        ui.add_space(indent);
                    }
                    (response, hint)
                });
                if let Some(children) = group {
                    self.group_disclosure(ui, children);
                }
                let eye = studio::small_button(ui, Icon::Eye, &label("visible"), visible);
                #[cfg(test)]
                self.workspace.layout.layer_eyes.insert(node, eye.rect);
                if eye.clicked() {
                    if let Some(node) = node {
                        self.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::LayerVisible,
                            },
                            value: ParameterValue::Bool(!visible),
                        });
                    } else if let Some(s) = self.session.snapshot() {
                        self.action(UiAction::Request(CommandRequest::SetVisible {
                            map: self.map_under_mask(s.graph.selected_output_ref()),
                            visible: !visible,
                        }));
                    }
                }
                if group.is_some() {
                    let (rect, _) = ui
                        .allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover());
                    studio::paint_icon(ui, Icon::Folder, rect.center(), theme::ICON, theme::TEXT);
                } else if mix {
                    mix_thumbnail(ui, layer.map(|(_, data)| data));
                } else if node.is_some() {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(20.), egui::Sense::hover());
                    for y in 0..4 {
                        for x in 0..4 {
                            let pos = rect.min + egui::vec2(x as f32, y as f32) * 5.;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(pos, egui::Vec2::splat(5.)),
                                0.,
                                egui::Color32::from_gray(if (x + y) % 2 == 0 { 100 } else { 170 }),
                            );
                        }
                    }
                }
                if !mix
                    && group.is_none()
                    && let Some(icon) = icon
                {
                    let (rect, _) = ui
                        .allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover());
                    studio::paint_icon(ui, icon, rect.center(), theme::ICON, theme::TEXT);
                }
                let (grip, more_left, mask_rect, name_rect) = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let grip = node.map(|_| {
                            ui.allocate_exact_size(
                                egui::Vec2::splat(theme::ICON),
                                egui::Sense::hover(),
                            )
                            .0
                        });
                        let more_left = position
                            .map(|position| self.layer_more_menu(ui, position, mask).rect.left());
                        let mask_rect =
                            mask.map(|has_mask| mix_mask_thumbnail(ui, mask_open, has_mask));
                        if !mix {
                            ui.weak(format!("{:.0}%", opacity * 100.));
                        }
                        let name_rect = ui
                            .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if clipped {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(theme::MD),
                                        egui::Sense::hover(),
                                    );
                                    paint_clip_arrow(ui, rect, theme::ACCENT);
                                    #[cfg(test)]
                                    if let Some(node) = node {
                                        self.workspace.layout.layer_clip_marks.insert(node);
                                    }
                                }
                                if let Some(state) = source_state {
                                    source_dot(ui, state);
                                }
                                let badge = badge.as_ref().map(|(short, tip)| {
                                    (blend_badge_label(ui, short), tip.clone())
                                });
                                let name = if let Some(channels) = channels.filter(|_| !mix) {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.;
                                        let name = ui.add(egui::Label::new(&name).truncate()).rect;
                                        channel_dots(ui, channels);
                                        name
                                    })
                                    .inner
                                } else {
                                    ui.add(egui::Label::new(&name).truncate()).rect
                                };
                                (name, badge)
                            })
                            .inner;
                        (grip, more_left, mask_rect, name_rect)
                    })
                    .inner;
                let (name_rect, badge) = name_rect;
                RowParts {
                    eye_right: eye.rect.right(),
                    grip,
                    more_left,
                    mask: mask_rect,
                    name: name_rect,
                    clip,
                    badge,
                }
            })
            .inner
        });
        if selected && !mask_open {
            let rect = row.response.rect.shrink(1.);
            ui.painter().vline(
                rect.left() + 1.,
                rect.y_range().shrink(2.),
                egui::Stroke::new(2., theme::ACCENT),
            );
        }
        if let Some(tag) = position.and_then(|p| p.entry().tag) {
            let rect = row.response.rect.shrink(1.);
            ui.painter().vline(
                rect.left() + 1.,
                rect.y_range().shrink(2.),
                egui::Stroke::new(3., theme::layer_tag_colour(tag)),
            );
        }
        let mut select_rect = row.response.rect;
        select_rect.min.x = row.inner.eye_right;
        if let Some(more_left) = row.inner.more_left {
            select_rect.max.x = more_left;
        }
        let mut response = ui.interact(
            select_rect,
            ui.scope_id().with(("layer-row", node)),
            egui::Sense::click(),
        );
        if let Some((rect, tip)) = &row.inner.badge {
            #[cfg(any(test, feature = "harness"))]
            if let Some(node) = node {
                self.workspace.layout.blend_badges.insert(node, *rect);
            }
            if ui.rect_contains_pointer(*rect) {
                response = response.on_hover_text(tip);
            }
        }
        if let (Some(position), Some((button, hint))) = (position, row.inner.clip) {
            self.clip_button(ui, position, button, hint, row.response.contains_pointer());
        }
        // Created after the row, so it takes the click where the two overlap.
        if let (Some(node), Some(rect), Some(has_mask)) = (node, row.inner.mask, mask) {
            let action = label(if has_mask {
                "mix-mask-edit"
            } else {
                "mix-mask-add"
            });
            let thumb = ui
                .interact(
                    rect,
                    ui.scope_id().with(("mask-thumb", node)),
                    egui::Sense::click(),
                )
                .on_hover_text(&action)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            thumb.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, mask_open, &action)
            });
            if thumb.clicked() {
                if has_mask {
                    self.open_mask_view(node);
                } else {
                    self.add_mask_and_open(node);
                }
            }
            if let Some(position) = position {
                if thumb.secondary_clicked() {
                    self.select_for_menu(position);
                }
                thumb.context_menu(|ui| self.layer_menu_items(ui, position, mask));
            }
            #[cfg(any(test, feature = "harness"))]
            self.workspace.layout.mask_thumbs.insert(node, rect);
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected && !mask_open, &name)
        });
        if response.has_focus() {
            ui.painter().rect_stroke(
                row.response.rect,
                theme::RADIUS,
                egui::Stroke::new(1., theme::TEXT),
                egui::StrokeKind::Inside,
            );
        }
        if response.double_clicked()
            && let Some(node) = node
            && response
                .interact_pointer_pos()
                .is_some_and(|pos| row.inner.name.contains(pos))
        {
            self.begin_layer_rename(node);
        } else if response.clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            if let Some(position) = position {
                self.select_layer_row(position, modifiers);
                // Clicking the layer itself leaves its mask for its properties.
                if mask_open
                    && !(modifiers.shift || modifiers.ctrl || modifiers.command)
                    && self.session.view_state().selected_layer == node
                {
                    self.workspace.mix.mask_view = None;
                    self.workspace.mix.mask_item = None;
                }
            } else {
                self.select_single_layer(None);
            }
        }
        if response.secondary_clicked() {
            if let Some(position) = position {
                self.select_for_menu(position);
            } else {
                self.select_single_layer(None);
            }
        }
        if let Some(position) = position {
            response.context_menu(|ui| self.layer_menu_items(ui, position, mask));
        } else {
            response.context_menu(|ui| self.base_row_menu(ui, visible));
        }
        if let Some(channels) = channels {
            response.on_hover_text(channel_tooltip(channels));
        } else if let Some((_, LayerRow::Material(material))) = layer {
            response.on_hover_text(label(material.source.label()));
        }
        if let (Some(node), Some(rect)) = (node, row.inner.grip) {
            let grip = ui.interact(
                rect,
                ui.scope_id().with(("layer-grip", node)),
                egui::Sense::drag(),
            );
            grip.dnd_set_drag_payload(LayerDrag {
                node,
                document_revision: self.session.document_revision(),
            });
            if row.response.contains_pointer() || grip.dragged() {
                for y in [-4., 0., 4.] {
                    let center = rect.center() + egui::vec2(0., y);
                    ui.painter().hline(
                        center.x - theme::XS..=center.x + theme::XS,
                        center.y,
                        egui::Stroke::new(theme::ICON_STROKE, theme::SECONDARY),
                    );
                }
            }
            grip.on_hover_text(label("drag-layer"));
            #[cfg(test)]
            self.workspace.layout.layer_grips.insert(node, rect);
        }
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_rows
            .insert(node, row.response.rect);
        row.response
    }

    fn group_disclosure(&mut self, ui: &mut egui::Ui, children: LayerLevel<'_>) {
        let node = children.parent.expect("group children have a parent");
        let expanded = !self.workspace.layer_tree.collapsed.contains(&node);
        let action = label(if expanded {
            "collapse-group"
        } else {
            "expand-group"
        });
        let (rect, response) =
            ui.allocate_exact_size(egui::Vec2::splat(theme::MD), egui::Sense::click());
        let response = response.on_hover_text(&action);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &action));
        let points = if expanded {
            [
                egui::vec2(-4., -2.),
                egui::vec2(4., -2.),
                egui::vec2(0., 3.),
            ]
        } else {
            [
                egui::vec2(-2., -4.),
                egui::vec2(-2., 4.),
                egui::vec2(3., 0.),
            ]
        };
        ui.painter().add(egui::Shape::convex_polygon(
            points
                .into_iter()
                .map(|offset| rect.center() + offset)
                .collect(),
            ui.style().interact(&response).fg_stroke.color,
            egui::Stroke::NONE,
        ));
        #[cfg(test)]
        self.workspace.layout.layer_disclosures.insert(node, rect);
        if response.clicked() && expanded {
            self.workspace.layer_tree.collapsed.insert(node);
            if self
                .session
                .view_state()
                .selected_layer
                .is_some_and(|id| children.find(id).is_some())
            {
                self.select_single_layer(Some(node));
            }
        } else if response.clicked() {
            self.workspace.layer_tree.collapsed.remove(&node);
        }
    }

    fn clip_button(
        &mut self,
        ui: &egui::Ui,
        position: LayerPosition<'_>,
        button: egui::Response,
        hint: Option<&'static str>,
        row_hovered: bool,
    ) {
        let entry = position.entry();
        let action = label(clip_label(entry.clipped));
        button.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::CheckBox,
                button.enabled(),
                entry.clipped,
                &action,
            )
        });
        if row_hovered || entry.clipped || button.has_focus() {
            let color = if entry.clipped {
                theme::ACCENT
            } else {
                ui.style().interact(&button).fg_stroke.color
            };
            paint_clip_arrow(ui, button.rect, color);
        }
        #[cfg(test)]
        self.workspace
            .layout
            .layer_clips
            .insert(entry.node, (button.rect, button.enabled()));
        if let Some(hint) = hint {
            button.on_disabled_hover_text(label(hint));
        } else if button.on_hover_text(action).clicked() {
            self.toggle_clip(position);
        }
    }
}

/// Rects a layer row reports for hit testing after the row is laid out.
struct RowParts {
    eye_right: f32,
    grip: Option<egui::Rect>,
    more_left: Option<f32>,
    mask: Option<egui::Rect>,
    name: egui::Rect,
    clip: Option<(egui::Response, Option<&'static str>)>,
    /// The blend badge and its tooltip, shown by the row's own response.
    badge: Option<(egui::Rect, String)>,
}
