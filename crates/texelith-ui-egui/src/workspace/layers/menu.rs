//! Layer menus and dialogs: context menus, delete, rename and duplicate.
use super::*;

const TAG_SWATCHES: [(TagColour, &str); 8] = [
    (TagColour::Red, "tag-red"),
    (TagColour::Orange, "tag-orange"),
    (TagColour::Yellow, "tag-yellow"),
    (TagColour::Green, "tag-green"),
    (TagColour::Teal, "tag-teal"),
    (TagColour::Blue, "tag-blue"),
    (TagColour::Purple, "tag-purple"),
    (TagColour::Pink, "tag-pink"),
];

impl Controls {
    /// Group and delete controls shared by the layer panels.
    pub(in crate::workspace) fn layer_selection_tools(
        &mut self,
        ui: &mut egui::Ui,
        node_count: usize,
    ) {
        let selected = self.session.view_state().selected_layer;
        if self.session.view_state().workspace != texelith_core::WorkspaceMode::Mix
            && ui
                .add_enabled_ui(selected.is_some() && !self.layer_edit_busy(), |ui| {
                    studio::small_button(
                        ui,
                        Icon::Duplicate,
                        &label("duplicate-layer-shortcut"),
                        false,
                    )
                })
                .inner
                .clicked()
        {
            self.duplicate_selected_layer();
        }
        let tree = self.layer_tree();
        let root = LayerLevel::root(&tree);
        let nodes = self.group_nodes(root, node_count);
        let group = ui
            .add_enabled_ui(nodes.is_ok(), |ui| {
                studio::small_button(ui, Icon::Folder, &label("group-layer-shortcut"), false)
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.group_layers = Some((group.rect, group.enabled()));
        }
        match nodes {
            Ok(nodes) if group.clicked() => self.dispatch_group(nodes),
            Err(hint) => {
                group.on_disabled_hover_text(label(hint));
            }
            _ => {}
        }
        let (selected, delete_hint) = self.layer_delete_target(root);
        let delete = ui
            .add_enabled_ui(selected.is_some() && delete_hint.is_none(), |ui| {
                studio::small_button(ui, Icon::Delete, &label("delete-layer"), false)
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.delete_layer = Some(delete.rect);
        }
        self.handle_layer_delete(delete, selected, delete_hint);
    }

    fn layer_delete_target(&self, root: LayerLevel<'_>) -> (Option<NodeId>, Option<&'static str>) {
        let selected = self.session.view_state().selected_layer;
        let selected_position = selected.and_then(|id| root.find(id));
        let delete_hint = if self.layer_edit_busy() {
            Some("layer-finish-edit")
        } else if selected_position.is_some_and(LayerPosition::removal_breaks_clip) {
            Some("layer-would-break-clip")
        } else {
            None
        };
        (
            selected.filter(|_| selected_position.is_some()),
            delete_hint,
        )
    }

    pub(crate) fn layer_menu_selection_actions(&mut self, ui: &mut egui::Ui) {
        let tree = self.layer_tree();
        let (selected, delete_hint) = self.layer_delete_target(LayerLevel::root(&tree));
        if ui
            .add_enabled(
                selected.is_some() && !self.layer_edit_busy(),
                egui::Button::new(label("duplicate-layer")).shortcut_text("Ctrl+D"),
            )
            .clicked()
        {
            self.duplicate_selected_layer();
            ui.close();
        }
        let delete = ui.add_enabled(
            selected.is_some() && delete_hint.is_none(),
            egui::Button::new(label("delete-layer")),
        );
        if delete.clicked() {
            ui.close();
        }
        self.handle_layer_delete(delete, selected, delete_hint);
    }

    fn handle_layer_delete(
        &mut self,
        delete: egui::Response,
        selected: Option<NodeId>,
        delete_hint: Option<&'static str>,
    ) {
        if let Some(hint) = delete_hint {
            delete.on_disabled_hover_text(label(hint));
        } else if delete.clicked()
            && let Some(node) = selected
        {
            self.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
        }
    }

    pub(crate) fn expand_inserted_group(&mut self) {
        if let Some(group) = self.session.view_state().selected_layer {
            self.workspace.layer_tree.collapsed.remove(&group);
            self.workspace.layer_tree.select_single(Some(group));
        }
    }

    pub(crate) fn flatten_layer_name(&self, node: NodeId) -> String {
        LayerRow::read(&self.session, node)
            .map(|row| {
                let (key, ordinal, ..) = row.metadata();
                self.display_layer_name(node, ordinal, key)
            })
            .unwrap_or_default()
    }

    pub(super) fn begin_layer_rename(&mut self, node: NodeId) {
        if !self.layer_edit_busy() {
            let name = self
                .flatten_layer_name(node)
                .replace(['\u{2068}', '\u{2069}'], "");
            self.workspace.layer_rename = Some((node, name, true));
        }
    }

    pub(crate) fn layer_rename_dialog(&mut self, ctx: &egui::Context) {
        let Some((node, mut name, focus)) = self.workspace.layer_rename.take() else {
            return;
        };
        if !self
            .session
            .layer_document()
            .is_some_and(|doc| doc.layers.layer(LayerId(node.0)).is_some())
        {
            return;
        }
        let mut submit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("rename-layer")).show(ctx, |ui| {
            ui.heading(label("rename-layer"));
            let mut field = egui::TextEdit::singleline(&mut name).show(ui);
            if focus {
                use egui::text::{CCursor, CCursorRange};
                field.state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(name.chars().count()),
                )));
                field.state.store(ui.ctx(), field.response.id);
                field.response.request_focus();
            }
            submit = field.response.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                submit |= ui.button(label("rename")).clicked();
                cancel = ui.button(label("library-bake-cancel")).clicked();
            });
        });
        if submit {
            if name.trim()
                != self
                    .flatten_layer_name(node)
                    .replace(['\u{2068}', '\u{2069}'], "")
            {
                self.action(UiAction::Request(CommandRequest::RenameLayer {
                    node,
                    name,
                }));
            }
        } else if !cancel && !modal.should_close() {
            self.workspace.layer_rename = Some((node, name, false));
        }
    }

    pub(crate) fn duplicate_selected_layer(&mut self) {
        if let Some(node) = self.session.view_state().selected_layer {
            self.duplicate_layer(node);
        }
    }

    fn duplicate_layer(&mut self, node: NodeId) {
        if !self.layer_edit_busy() {
            self.action(UiAction::Request(CommandRequest::DuplicateLayer { node }));
        }
    }

    pub(super) fn layer_more_menu(
        &mut self,
        ui: &mut egui::Ui,
        position: LayerPosition<'_>,
        mask: Option<bool>,
    ) -> egui::Response {
        let more = studio::small_button(ui, Icon::More, &label("more-layer"), false);
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_more
            .insert(position.entry().node, more.rect);
        egui::Popup::menu(&more).show(|ui| self.layer_menu_items(ui, position, mask));
        more
    }

    /// One layer's actions, shared by its ⋯ button and its right-click menu.
    /// `mask` is whether the layer has a mask when it can carry one in Mix.
    /// Disabled entries explain why on hover.
    pub(super) fn layer_menu_items(
        &mut self,
        ui: &mut egui::Ui,
        position: LayerPosition<'_>,
        mask: Option<bool>,
    ) {
        let node = position.entry().node;
        let mix = self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix;
        // The Mix base covers the whole stack: it is not grouped or clipped.
        let base = mix && self.is_mix_base(node);
        let disabled = self.layer_edit_busy().then_some("layer-finish-edit");
        if self.layer_menu_entry(ui, "rename", disabled) {
            self.begin_layer_rename(node);
            ui.close();
        }
        let duplicate = ui.add_enabled(
            disabled.is_none(),
            egui::Button::new(label("duplicate-layer")).shortcut_text("Ctrl+D"),
        );
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_menu_items
            .insert("duplicate-layer", duplicate.rect);
        if let Some(reason) = disabled {
            duplicate.on_disabled_hover_text(label(reason));
        } else if duplicate.clicked() {
            self.duplicate_layer(node);
            ui.close();
        }
        let delete_hint = disabled.or_else(|| {
            position
                .removal_breaks_clip()
                .then_some("layer-would-break-clip")
        });
        if self.layer_menu_entry(ui, "delete-layer", delete_hint) {
            self.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
            ui.close();
            return;
        }
        let visible = LayerRow::read(&self.session, node).is_some_and(|row| row.metadata().3);
        if self.layer_menu_entry(ui, if visible { "layer-hide" } else { "layer-show" }, None) {
            self.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::LayerVisible,
                },
                value: ParameterValue::Bool(!visible),
            });
            ui.close();
        }
        if let Some(has_mask) = mask {
            ui.separator();
            if has_mask {
                if self.layer_menu_entry(ui, "mix-mask-edit", None) {
                    self.open_mask_view(node);
                    ui.close();
                }
                if self.layer_menu_entry(ui, "mask-remove", disabled) {
                    self.action(UiAction::Request(CommandRequest::RemoveMask { node }));
                    ui.close();
                }
            } else if self.layer_menu_entry(ui, "layer-add-mask", disabled) {
                self.add_mask_and_open(node);
                ui.close();
            }
        }
        ui.separator();
        let node_count = self
            .session
            .snapshot()
            .map_or(0, |snapshot| snapshot.graph.material_nodes().len());
        let tree = self.layer_tree();
        let group = self.group_nodes_from(LayerLevel::root(&tree), node, node_count);
        if !base
            && self.layer_menu_entry(ui, "group-layer", group.as_ref().err().copied())
            && let Ok(nodes) = group
        {
            self.dispatch_group(nodes);
            ui.close();
            return;
        }
        if position.children().is_some() && mix {
            let reason = self.flatten_disabled(Some(node));
            let button =
                ui.add_enabled(reason.is_none(), egui::Button::new(label("flatten-group")));
            if let Some(reason) = reason {
                button.on_disabled_hover_text(reason);
            } else if button.clicked() {
                self.request_flatten(Some(node), self.flatten_layer_name(node));
                ui.close();
            }
        }
        if mix && position.children().is_some() && ui.button(label("smart-save-as")).clicked() {
            // Fluent isolates interpolated ordinals for display. Keep the
            // visible name when using it as editable text and a filename.
            let name = self
                .flatten_layer_name(node)
                .replace(['\u{2068}', '\u{2069}'], "");
            self.library.smart.naming = Some((node, self.session.document_revision(), name));
            ui.close();
        }
        ui.menu_button(label("colour-tag"), |ui| {
            ui.horizontal(|ui| {
                for (tag, name) in TAG_SWATCHES {
                    let selected = position.entry().tag == Some(tag);
                    let response = ui
                        .add(
                            egui::Button::new(if selected { "✓" } else { " " })
                                .fill(theme::layer_tag_colour(tag))
                                .min_size(egui::vec2(19., 20.)),
                        )
                        .on_hover_text(label(name));
                    #[cfg(test)]
                    self.workspace
                        .layout
                        .tag_swatches
                        .push((tag, response.rect));
                    if response.clicked() {
                        self.action(UiAction::Request(CommandRequest::SetLayerTag {
                            node,
                            tag: Some(tag),
                        }));
                        ui.close();
                    }
                }
            });
            if ui
                .selectable_label(position.entry().tag.is_none(), label("tag-none"))
                .clicked()
            {
                self.action(UiAction::Request(CommandRequest::SetLayerTag {
                    node,
                    tag: None,
                }));
                ui.close();
            }
        });
        let clipped = position.entry().clipped;
        if !base && layer_menu_button(ui, clip_label(clipped), self.clip_disabled(position)) {
            self.toggle_clip(position);
            ui.close();
        }
        if position.children().is_some()
            && layer_menu_button(ui, "ungroup-layer", self.ungroup_disabled(position))
        {
            self.ungroup(node);
            ui.close();
        }
        for (key, index) in [
            (
                "move-layer-up",
                (position.index + 1 < position.level.entries.len()).then_some(position.index + 1),
            ),
            ("move-layer-down", position.index.checked_sub(1)),
        ] {
            let request = if self.layer_edit_busy() {
                Err("layer-finish-edit")
            } else {
                index
                    .ok_or("layer-move-boundary")
                    .and_then(|index| layer_move(position, position.level, index))
            };
            if layer_menu_button(ui, key, request.as_ref().err().copied())
                && let Ok(request) = request
            {
                self.action(UiAction::Request(request));
                ui.close();
            }
        }
    }

    /// A menu entry that reports its rect to tests and explains why it is
    /// disabled on hover.
    fn layer_menu_entry(
        &mut self,
        ui: &mut egui::Ui,
        key: &'static str,
        disabled: Option<&str>,
    ) -> bool {
        let button = ui.add_enabled(disabled.is_none(), egui::Button::new(label(key)));
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_menu_items
            .insert(key, button.rect);
        if let Some(disabled) = disabled {
            button.on_disabled_hover_text(label(disabled));
            false
        } else {
            button.clicked()
        }
    }

    /// Right-click menu of the legacy base row: only its visibility applies.
    pub(super) fn base_row_menu(&mut self, ui: &mut egui::Ui, visible: bool) {
        if self.layer_menu_entry(ui, if visible { "layer-hide" } else { "layer-show" }, None)
            && let Some(snapshot) = self.session.snapshot()
        {
            self.action(UiAction::Request(CommandRequest::SetVisible {
                map: self.map_under_mask(snapshot.graph.selected_output_ref()),
                visible: !visible,
            }));
            ui.close();
        }
    }
}

fn layer_menu_button(ui: &mut egui::Ui, key: &str, disabled: Option<&str>) -> bool {
    let button = ui.add_enabled(disabled.is_none(), egui::Button::new(label(key)));
    if let Some(disabled) = disabled {
        button.on_disabled_hover_text(label(disabled));
        false
    } else {
        button.clicked()
    }
}
