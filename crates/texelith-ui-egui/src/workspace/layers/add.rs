//! Adding layers: the add menus, the mix tool strip and photo browsing.
use super::*;

#[derive(Clone, Copy)]
enum MixLayerAdd {
    Material,
    Atlas,
    Smart,
    Solid,
    Liquid,
    Noise,
    Paint,
    Group,
    /// A material with a black mask and a generator inside (A-1).
    Masked,
    /// A layer that changes only chosen channels of the stack below (A-1).
    Adjust,
}

impl MixLayerAdd {
    const TOOLS: [(Self, Icon, &'static str, &'static str); 10] = [
        (
            Self::Material,
            Icon::Layers,
            "material-layer-type",
            "layer-add-material-tip",
        ),
        (
            Self::Atlas,
            Icon::Image,
            "layer-add-atlas",
            "layer-add-atlas-tip",
        ),
        (
            Self::Smart,
            Icon::Seamless,
            "layer-add-smart",
            "layer-add-smart-tip",
        ),
        (
            Self::Solid,
            Icon::Cube,
            "material-source-solid",
            "layer-add-solid-tip",
        ),
        (
            Self::Liquid,
            Icon::Fill,
            "material-source-liquid",
            "layer-add-liquid-tip",
        ),
        (
            Self::Noise,
            Icon::Heatmap,
            "material-source-noise",
            "layer-add-noise-tip",
        ),
        (
            Self::Paint,
            Icon::Brush,
            "paint-layer-type",
            "layer-add-paint-tip",
        ),
        (
            Self::Group,
            Icon::Folder,
            "layer-add-group",
            "layer-add-group-tip",
        ),
        (
            Self::Masked,
            Icon::Mask,
            "layer-add-masked",
            "layer-add-masked-tip",
        ),
        (
            Self::Adjust,
            Icon::Settings,
            "adjust-layer-type",
            "layer-add-adjust-tip",
        ),
    ];
}

impl Controls {
    pub(in crate::workspace) fn browse_layer_photo(
        &mut self,
        kind: LayerPhotoKind,
        replace: Option<NodeId>,
    ) {
        #[cfg(test)]
        if let Some(path) = self.workspace.layer_photo_picker_path.take() {
            self.request_layer_photo(kind, path, replace);
            return;
        }
        if self.native_files.enabled
            && let Some(path) = rfd::FileDialog::new()
                .set_title(label(match kind {
                    LayerPhotoKind::Decal => "decal-picker",
                    LayerPhotoKind::Material => "material-photo-picker",
                }))
                .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                .pick_file()
        {
            self.request_layer_photo(kind, path, replace);
        }
    }

    pub(crate) fn add_paint_layer(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        if self.messages.command.is_empty() {
            self.set_brush_enabled(true);
        }
    }

    pub(in crate::workspace) fn material_layer_available(&self) -> bool {
        self.session
            .availability()
            .iter()
            .any(|command| command.id == CommandId::AddMaterialLayer && command.enabled)
    }

    /// Why a material layer cannot be added right now.
    pub(in crate::workspace) fn material_layer_unavailable_hint(&self) -> String {
        let has_height = self.session.snapshot().is_some_and(|s| {
            s.graph
                .material_outputs()
                .is_some_and(|outputs| outputs.contains_key(&MapKind::Height))
        });
        label(if has_height {
            "material-layer-finish-edit"
        } else {
            "material-layer-needs-height"
        })
    }

    pub(in crate::workspace) fn add_material_solid(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        }));
    }

    /// An Adjust layer (A-1), starting as a gentle roughness offset.
    pub(in crate::workspace) fn add_adjust_layer(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddAdjustLayer {
            settings: texelith_core::AdjustSettings::default(),
        }));
    }

    /// The "+ Layer" menu shared by Paint and Mix: one list of layer kinds.
    pub(in crate::workspace) fn add_layer_menu(&mut self, ui: &mut egui::Ui) {
        let (menu, _) =
            egui::containers::menu::MenuButton::new(format!("+ {}", label("add-layer")))
                .ui(ui, |ui| self.show_add_layer_entries(ui, true));
        #[cfg(test)]
        {
            self.workspace.layout.add_layer = Some(menu.rect);
        }
        #[cfg(not(test))]
        let _ = menu;
    }

    pub(crate) fn show_add_layer_entries(&mut self, ui: &mut egui::Ui, layer_panel: bool) {
        if ui.button(label("paint-layer-type")).clicked() {
            self.add_paint_layer();
            ui.close();
        }
        if ui.button(label("decal-layer-type")).clicked() {
            ui.close();
            self.browse_layer_photo(LayerPhotoKind::Decal, None);
        }
        let in_mix = self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix;
        if !in_mix
            && ui
                .add_enabled(
                    self.material_layer_available(),
                    egui::Button::new(label("atlas-add")),
                )
                .on_disabled_hover_text(self.material_layer_unavailable_hint())
                .clicked()
        {
            ui.close();
            self.browse_atlas();
        }
        let material = ui
            .add_enabled_ui(self.material_layer_available(), |ui| {
                ui.menu_button(label("material-layer-type"), |ui| {
                    if ui.button(label("material-from-photo")).clicked() {
                        ui.close();
                        self.browse_layer_photo(LayerPhotoKind::Material, None);
                    }
                    if ui.button(label("material-from-set")).clicked() {
                        ui.close();
                        self.browse_material_set();
                    }
                    if ui.button(label("material-source-solid")).clicked() {
                        ui.close();
                        self.add_material_solid();
                    }
                    if ui.button(label("adjust-layer-type")).clicked() {
                        ui.close();
                        self.add_adjust_layer();
                    }
                })
                .response
            })
            .inner;
        if !in_mix {
            for (key, entry) in crate::workspace::library::PROCEDURAL_TILES {
                if ui
                    .add_enabled(
                        self.material_layer_available(),
                        egui::Button::new(label(key)),
                    )
                    .clicked()
                {
                    self.add_library_entry(entry, None);
                    ui.close();
                }
            }
        }
        let material = material.on_disabled_hover_text(self.material_layer_unavailable_hint());
        #[cfg(test)]
        {
            if layer_panel {
                self.workspace.layout.add_material_enabled = material.enabled();
            }
        }
        #[cfg(not(test))]
        let _ = (material, layer_panel);
    }

    pub(super) fn mix_layer_add_tools(&mut self, ui: &mut egui::Ui) {
        // Explicit rows: the enabled-state scopes around each button do not
        // wrap inside a wrapped layout. 22 px buttons, 2 px apart.
        let per_row = (((ui.available_width() + 2.) / 24.).floor() as usize).max(1);
        let count = MixLayerAdd::TOOLS.len() + 1;
        for start in (0..count).step_by(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                for index in start..(start + per_row).min(count) {
                    self.mix_layer_add_tool(ui, index);
                }
            });
        }
    }

    /// One button of the tool strip: a layer kind, or "More" at the end.
    fn mix_layer_add_tool(&mut self, ui: &mut egui::Ui, index: usize) {
        {
            if let Some(&(add, icon, name, tip)) = MixLayerAdd::TOOLS.get(index) {
                let tooltip = format!("{}\n{}", label(name), label(tip));
                let button = ui
                    .add_enabled_ui(self.mix_layer_add_enabled(add), |ui| {
                        studio::small_button(ui, icon, &tooltip, false)
                    })
                    .inner
                    .on_disabled_hover_text(&tooltip);
                #[cfg(test)]
                {
                    self.workspace.layout.mix_layer_tools[index] = Some(button.rect);
                }
                #[cfg(not(test))]
                let _ = index;
                if matches!(
                    add,
                    MixLayerAdd::Material | MixLayerAdd::Atlas | MixLayerAdd::Masked
                ) {
                    self.mix_layer_source_menu(&button, add, "layer-tools-source");
                } else if button.clicked() {
                    self.add_mix_layer(add);
                }
                return;
            }
            let button = studio::small_button(ui, Icon::More, &label("add-layer"), false);
            #[cfg(test)]
            {
                self.workspace.layout.add_layer = Some(button.rect);
                self.workspace.layout.add_material_enabled = self.material_layer_available();
            }
            egui::Popup::menu(&button).show(|ui| {
                for (add, _, name, _) in MixLayerAdd::TOOLS {
                    ui.add_enabled_ui(self.mix_layer_add_enabled(add), |ui| {
                        if matches!(
                            add,
                            MixLayerAdd::Material | MixLayerAdd::Atlas | MixLayerAdd::Masked
                        ) {
                            ui.menu_button(label(name), |ui| {
                                self.mix_layer_source_choices(ui, add)
                            });
                        } else if ui.button(label(name)).clicked() {
                            self.add_mix_layer(add);
                            ui.close();
                        }
                    });
                }
            });
        }
    }

    fn mix_layer_source_menu(&mut self, button: &egui::Response, add: MixLayerAdd, salt: &str) {
        let mut popup = egui::Popup::menu(button).id(button.id.with(salt));
        if matches!(add, MixLayerAdd::Masked) {
            // Picking a generator keeps the menu open for the source.
            popup = popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        }
        popup.show(|ui| self.mix_layer_source_choices(ui, add));
    }

    fn mix_layer_source_choices(&mut self, ui: &mut egui::Ui, add: MixLayerAdd) {
        if matches!(add, MixLayerAdd::Masked) {
            self.masked_add_choices(ui);
        } else if matches!(add, MixLayerAdd::Atlas) {
            if ui.button(label("atlas-add")).clicked() {
                ui.close();
                self.browse_atlas();
            }
            if ui.button(label("decal-layer-type")).clicked() {
                ui.close();
                self.browse_layer_photo(LayerPhotoKind::Decal, None);
            }
        } else {
            if ui.button(label("library")).clicked() {
                ui.close();
                self.open_layer_library(crate::workspace::library::LibraryFilter::Materials);
            }
            if ui.button(label("material-from-photo")).clicked() {
                ui.close();
                self.browse_layer_photo(LayerPhotoKind::Material, None);
            }
            if ui.button(label("material-from-set")).clicked() {
                ui.close();
                self.browse_material_set();
            }
        }
    }

    fn mix_layer_add_enabled(&self, add: MixLayerAdd) -> bool {
        match add {
            MixLayerAdd::Smart => true,
            MixLayerAdd::Paint => !self.layer_edit_busy(),
            _ => self.material_layer_available(),
        }
    }

    fn open_layer_library(&mut self, filter: crate::workspace::library::LibraryFilter) {
        self.workspace.library_open = Some(true);
        self.workspace.library_filter = filter;
        self.workspace.library_query.clear();
    }

    fn add_mix_layer(&mut self, add: MixLayerAdd) {
        use crate::workspace::library::{LibraryDrag, LibraryFilter};
        match add {
            MixLayerAdd::Smart => self.open_layer_library(LibraryFilter::Smart),
            MixLayerAdd::Solid => self.add_material_solid(),
            MixLayerAdd::Liquid => self.add_library_entry(LibraryDrag::Liquid, None),
            MixLayerAdd::Noise => self.add_library_entry(LibraryDrag::Noise, None),
            MixLayerAdd::Paint => self.add_paint_layer(),
            MixLayerAdd::Adjust => self.add_adjust_layer(),
            MixLayerAdd::Group => {
                let Some(snapshot) = self.session.snapshot() else {
                    return;
                };
                let Some(output) = snapshot
                    .graph
                    .material_outputs()
                    .and_then(|outputs| outputs.get(&MapKind::Height))
                else {
                    return;
                };
                let Ok(extent) = snapshot.graph.material_output_extent(*output) else {
                    return;
                };
                self.action(UiAction::Request(CommandRequest::InsertGroup {
                    token: texelith_core::ImportToken(0),
                    group: Box::new(texelith_core::Layer {
                        id: LayerId(1),
                        placement: Placement::default(),
                        channels: LayerChannels::default(),
                        tag: None,
                        ordinal: 1,
                        name: None,
                        visible: true,
                        opacity: 1.,
                        clip_to_below: false,
                        blend: LayerBlend::Normal,
                        extent,
                        kind: LayerKind::Group {
                            children: Vec::new(),
                        },
                        mask: None,
                    }),
                    assets: Vec::new(),
                    files: Default::default(),
                    above: None,
                }));
                if self.messages.command.is_empty() {
                    self.expand_inserted_group();
                }
            }
            MixLayerAdd::Material | MixLayerAdd::Atlas | MixLayerAdd::Masked => {
                unreachable!("layer source menu")
            }
        }
    }
}
