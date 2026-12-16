//! Mix mode's left column: the material library (K27). Saved projects, PBR
//! sets, solids and smart materials as a thumbnail grid. A click adds the
//! item above the selected layer; dragging it onto a layer row places it
//! above that row. Projects are baked first (see `crate::library`).
use super::labels::text as label;
use crate::{
    controls::{Controls, LayerPhotoKind},
    library::{
        self, SOLIDS,
        manage::{Choice, MenuOptions, Target},
        smart,
    },
    theme,
};
use texelith_core::{NodeId, WorkspaceMode};

const LIBRARY_COLLAPSED_WIDTH: f32 = theme::XL + theme::XS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LibraryFilter {
    #[default]
    All,
    Materials,
    Smart,
    Solids,
    Procedural,
}

impl LibraryFilter {
    const ALL: [(Self, &'static str); 5] = [
        (Self::All, "library-filter-all"),
        (Self::Materials, "library-filter-materials"),
        (Self::Smart, "library-filter-smart"),
        (Self::Solids, "library-filter-solids"),
        (Self::Procedural, "library-filter-procedural"),
    ];

    fn includes(self, group: Self) -> bool {
        self == Self::All || self == group
    }

    fn empty_state(self) -> &'static str {
        match self {
            Self::Smart => "library-empty-smart",
            Self::Materials => "library-empty-materials",
            _ => "library-empty-other",
        }
    }
}

/// A library tile being dragged towards the layer stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryDrag {
    Item(usize),
    Solid(usize),
    Noise,
    Liquid,
    BuiltinSmart(usize),
}

pub(super) const PROCEDURAL_TILES: [(&str, LibraryDrag); 2] = [
    ("material-source-noise", LibraryDrag::Noise),
    ("material-source-liquid", LibraryDrag::Liquid),
];

/// One tile of the grid: what it adds and how it looks.
struct Tile {
    entry: LibraryDrag,
    target: Target,
    tip: String,
    color: Option<egui::Color32>,
    warning: Option<String>,
}

impl Controls {
    pub(crate) fn library_canvas_drop(&mut self, ui: &egui::Ui) {
        if (self.session.view_state().mode == texelith_core::ViewMode::TwoD
            || self.preview.split_view)
            && self.has_trim_strips()
        {
            return;
        }
        if let Some(entry) = ui.response().dnd_release_payload::<LibraryDrag>() {
            // On the 3D Plane, a drop over a trim strip fills that strip.
            if let Some(node) = self.trim_strip_under_pointer(ui.ctx()) {
                self.fill_trim_from_library(node, *entry);
                return;
            }
            self.arm_masked_drop(ui, *entry);
            self.add_library_entry(*entry, None);
        }
    }

    /// Alt+drop adds the material with a black mask and the last generator (A-1).
    pub(crate) fn arm_masked_drop(&mut self, ui: &egui::Ui, entry: LibraryDrag) {
        if ui.input(|i| i.modifiers.alt) && !matches!(entry, LibraryDrag::BuiltinSmart(_)) {
            self.arm_masked_add(self.workspace.mix.last_generator);
        }
    }

    pub(crate) fn library_is_open(&self) -> bool {
        self.workspace.library_open.unwrap_or(true)
    }

    /// The L shortcut and palette entry.
    pub(crate) fn toggle_library(&mut self) {
        if matches!(self.session.view_state().workspace, WorkspaceMode::Mix) {
            self.workspace.library_open = Some(!self.library_is_open());
        }
    }

    pub(crate) fn show_library(&mut self, root: &mut egui::Ui) {
        self.keep_library_current(root.ctx());
        let is_open = self.library_is_open();
        if !is_open {
            let strip = egui::Panel::left("mix-library-collapsed")
                .exact_size(LIBRARY_COLLAPSED_WIDTH)
                .resizable(false)
                .show(root, |ui| {
                    let show = ui
                        .small_button("\u{203a}")
                        .on_hover_text(label("library-show"));
                    self.workspace.layout.library_toggle = Some(show.rect);
                    if show.clicked() {
                        self.workspace.library_open = Some(true);
                    }
                });
            self.workspace.layout.library = Some(strip.response.rect);
            return;
        }
        let width = (root.ctx().content_rect().width() * 0.197).clamp(158., 430.);
        let panel = egui::Panel::left("mix-library")
            .exact_size(width)
            .resizable(false)
            .show(root, |ui| {
                super::bounded_panel_contents(ui, |ui| {
                    self.library_contents(ui);
                })
            });
        self.workspace.layout.library = Some(panel.response.rect);
    }

    /// Scan when the library is first shown and whenever the window gets
    /// focus back, so files saved elsewhere appear without a manual refresh.
    pub(super) fn keep_library_current(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let regained = focused && !self.library.focused;
        self.library.focused = focused;
        if !self.library.scanned || regained {
            self.refresh_library();
        }
        if self.poll_library() {
            ctx.request_repaint();
        }
        if self.library_scanning() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    fn library_contents(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = theme::SM;
        ui.horizontal(|ui| {
            ui.heading(label("library"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hide = ui
                    .small_button("\u{2039}")
                    .on_hover_text(label("library-hide"));
                self.workspace.layout.library_toggle = Some(hide.rect);
                if hide.clicked() {
                    self.workspace.library_open = Some(false);
                }
                self.library_menu(ui);
            });
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.workspace.library_query)
                .hint_text(label("library-search"))
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = theme::LG;
            for (filter, key) in LibraryFilter::ALL {
                if theme::accent_segment(
                    ui,
                    self.workspace.library_filter == filter,
                    label(key),
                    14,
                )
                .clicked()
                {
                    self.workspace.library_filter = filter;
                }
            }
        });
        ui.add_space(theme::SM);
        let footer = if ui.available_width() < 255. {
            136.
        } else {
            96.
        };
        egui::ScrollArea::vertical()
            .id_salt(("mix-library-swatches", self.workspace.library_filter as u8))
            .max_height((ui.available_height() - footer).max(44.))
            .show(ui, |ui| self.library_items(ui));
        if let Some(saved) = &self.library.smart.saved {
            ui.label(saved);
        }
        if !self.library.feedback.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.library.feedback);
        }
        self.library_actions(ui);
        self.library_templates(ui);
        if self
            .workspace
            .library_filter
            .includes(LibraryFilter::Materials)
        {
            let can_import = self.empty_mix() || self.material_layer_available();
            if ui
                .add_enabled(can_import, egui::Button::new(label("atlas-add")))
                .clicked()
            {
                self.browse_atlas();
            }
        }
    }

    /// "Add folder…", the subfolder toggle, refresh and the added folders.
    fn library_menu(&mut self, ui: &mut egui::Ui) {
        let menu = ui
            .small_button("\u{22ef}")
            .on_hover_text(label("library-menu"));
        self.workspace.layout.library_menu = Some(menu.rect);
        egui::Popup::menu(&menu)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                if ui.button(label("library-add-folder")).clicked() {
                    self.browse_library_folder();
                    ui.close();
                }
                let mut recursive = self.library.settings.recursive;
                if ui
                    .checkbox(&mut recursive, label("library-subfolders"))
                    .changed()
                {
                    self.set_library_recursive(recursive);
                }
                if ui.button(label("library-refresh")).clicked() {
                    self.refresh_library();
                    ui.close();
                }
                if ui
                    .checkbox(
                        &mut self.library.settings.show_hidden,
                        label("library-show-hidden"),
                    )
                    .changed()
                {
                    self.library.save_settings();
                }
                let added = self.library.settings.folders.clone();
                if !added.is_empty() {
                    theme::separator(ui);
                    ui.weak(label("library-folders"));
                }
                for folder in added {
                    ui.horizontal(|ui| {
                        if ui
                            .small_button("\u{d7}")
                            .on_hover_text(label("library-remove-folder"))
                            .clicked()
                        {
                            self.remove_library_folder(&folder);
                        }
                        let name = folder.display().to_string();
                        ui.add(egui::Label::new(&name).truncate())
                            .on_hover_text(name);
                    });
                }
            });
    }

    fn browse_library_folder(&mut self) {
        #[cfg(test)]
        if let Some(folder) = self.library.folder_picker.take() {
            self.add_library_folder(folder);
            return;
        }
        if self.native_files.enabled
            && let Some(folder) = rfd::FileDialog::new()
                .set_title(label("library-add-folder"))
                .pick_folder()
        {
            self.add_library_folder(folder);
        }
    }

    /// The tiles that match the search and the selected filter.
    fn library_tiles(&self) -> Vec<Tile> {
        let query = self.workspace.library_query.trim().to_lowercase();
        let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
        let filter = self.workspace.library_filter;
        let items = self
            .library
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let group = match item.kind {
                    library::ItemKind::Smart { .. } => LibraryFilter::Smart,
                    _ => LibraryFilter::Materials,
                };
                (filter.includes(group) && matches(&item.name)).then(|| Tile {
                    entry: LibraryDrag::Item(index),
                    target: Target::file(item.name.clone(), item.path.clone()),
                    tip: item.path.display().to_string(),
                    color: None,
                    warning: match &item.kind {
                        library::ItemKind::Smart { warning } => warning.clone(),
                        _ => None,
                    },
                })
            });
        let builtins = smart::BUILTINS
            .iter()
            .enumerate()
            .filter_map(|(index, builtin)| {
                let name = label(builtin.label);
                (filter.includes(LibraryFilter::Smart) && matches(&name)).then(|| Tile {
                    entry: LibraryDrag::BuiltinSmart(index),
                    tip: name.clone(),
                    target: Target::builtin(name, builtin.label),
                    color: None,
                    warning: smart::builtin_manifest(index).err().map(str::to_owned),
                })
            });
        let solids = SOLIDS
            .iter()
            .enumerate()
            .filter_map(|(index, (key, values))| {
                let name = label(key);
                let [r, g, b] = values.albedo.map(egui::ecolor::gamma_u8_from_linear_f32);
                (filter.includes(LibraryFilter::Solids) && matches(&name)).then(|| Tile {
                    entry: LibraryDrag::Solid(index),
                    tip: name.clone(),
                    target: Target::builtin(name, key),
                    color: Some(egui::Color32::from_rgb(r, g, b)),
                    warning: None,
                })
            });
        let procedural = PROCEDURAL_TILES.into_iter().filter_map(|(key, entry)| {
            let name = label(key);
            (filter.includes(LibraryFilter::Procedural) && matches(&name)).then(|| Tile {
                entry,
                tip: name.clone(),
                target: Target::builtin(name, key),
                color: None,
                warning: None,
            })
        });
        if filter == LibraryFilter::Smart {
            builtins
                .chain(items)
                .filter(|tile| self.library.visible(&tile.target))
                .collect()
        } else {
            items
                .chain(builtins)
                .chain(procedural)
                .chain(solids)
                .filter(|tile| self.library.visible(&tile.target))
                .collect()
        }
    }

    fn library_items(&mut self, ui: &mut egui::Ui) {
        let tiles = self.library_tiles();
        self.workspace.layout.library_items.clear();
        if tiles.is_empty() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    if self.library_scanning() {
                        ui.spinner();
                    } else {
                        ui.weak(label(self.workspace.library_filter.empty_state()));
                    }
                });
            });
            return;
        }
        let available = self.empty_mix() || self.material_layer_available();
        let hint = (!available).then(|| self.material_layer_unavailable_hint());
        let spacing = theme::SM;
        let columns = if ui.available_width() >= 235. { 3 } else { 2 };
        let edge =
            ((ui.available_width() - spacing * (columns - 1) as f32) / columns as f32).floor();
        for row in tiles.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for tile in row {
                    self.library_tile(ui, tile, edge, available, hint.as_deref());
                }
            });
            ui.add_space(theme::XS);
        }
    }

    fn library_tile(
        &mut self,
        ui: &mut egui::Ui,
        tile: &Tile,
        edge: f32,
        available: bool,
        hint: Option<&str>,
    ) {
        let available = available && tile.warning.is_none();
        let name_height = theme::BODY + theme::XS * 2.;
        let (_, rect) = ui.allocate_space(egui::vec2(edge, edge + name_height));
        let response = ui.interact(
            rect,
            ui.make_persistent_id((&tile.target.name, &tile.tip)),
            if available {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::click()
            },
        );
        self.workspace.layout.library_items.push(rect);
        if !ui.is_rect_visible(rect) && !response.context_menu_opened() {
            return;
        }
        let (downsample, normal, atlas) = match tile.entry {
            LibraryDrag::Item(index) => match &self.library.items[index].kind {
                library::ItemKind::Set(set) => {
                    let (_, maps) = set.selected(self.material_set_extent());
                    (
                        response.hovered()
                            && maps.iter().any(|(_, path)| {
                                texelith_io::material_map_name(path).resolution == Some(8192)
                            }),
                        maps.normal.as_ref().map(|(_, convention)| *convention),
                        maps.opacity.is_some(),
                    )
                }
                _ => (false, None, false),
            },
            _ => (false, None, false),
        };
        let image_rect = egui::Rect::from_min_size(rect.min, egui::Vec2::splat(edge));
        let painter = ui.painter_at(rect);
        let texture = match tile.entry {
            LibraryDrag::Item(index) => self.library_texture(ui.ctx(), index),
            LibraryDrag::BuiltinSmart(index) => self.builtin_smart_texture(ui.ctx(), index),
            LibraryDrag::Solid(_) | LibraryDrag::Noise | LibraryDrag::Liquid => None,
        };
        if let Some(texture) = texture {
            super::studio::paint_round_texture(&painter, texture, image_rect);
        } else {
            painter.circle_filled(
                image_rect.center(),
                edge / 2.,
                tile.color.unwrap_or(theme::RAISED),
            );
            if tile.color.is_none() {
                let icon = if matches!(tile.entry, LibraryDrag::Liquid) {
                    super::studio::Icon::Fill
                } else {
                    super::studio::Icon::Layers
                };
                super::studio::paint_icon(
                    ui,
                    icon,
                    image_rect.center(),
                    edge * 0.4,
                    theme::SECONDARY,
                );
            }
        }
        let builtin_marker = match tile.entry {
            LibraryDrag::BuiltinSmart(_) => Some(label("library-built-in")),
            _ if atlas => Some(label("atlas-type")),
            _ => None,
        };
        let baking = matches!(tile.entry, LibraryDrag::Item(index)
            if self.library.items.get(index).is_some_and(|item| self.library_baking(&item.path)));
        if baking {
            painter.circle_filled(
                image_rect.center(),
                edge / 2.,
                egui::Color32::from_black_alpha(120),
            );
            egui::Spinner::new().paint_at(
                ui,
                egui::Rect::from_center_size(image_rect.center(), egui::Vec2::splat(theme::XL)),
            );
        }
        let stroke = if response.has_focus() || response.hovered() && available {
            egui::Stroke::new(1., theme::ACCENT)
        } else {
            egui::Stroke::new(1., theme::SEPARATOR)
        };
        if tile.warning.is_some() {
            let center = image_rect.right_top() + egui::vec2(-11., 11.);
            painter.circle_filled(center, 9., ui.visuals().error_fg_color);
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                "!",
                egui::FontId::proportional(14.),
                egui::Color32::BLACK,
            );
        }
        painter.circle_stroke(image_rect.center(), edge / 2. - 0.5, stroke);
        let name_rect =
            egui::Rect::from_min_max(egui::pos2(rect.left(), image_rect.bottom()), rect.max);
        let mut job = egui::text::LayoutJob::simple_singleline(
            tile.target.name.clone(),
            egui::FontId::proportional(theme::SMALL),
            theme::TEXT,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(edge);
        let galley = ui.painter().layout_job(job);
        let text_pos = egui::pos2(
            name_rect.center().x - galley.size().x / 2.,
            name_rect.center().y - galley.size().y / 2.,
        );
        painter
            .with_clip_rect(name_rect)
            .galley(text_pos, galley, theme::TEXT);
        response.widget_info(|| {
            let name = match &builtin_marker {
                Some(marker) => format!("{} ({marker})", tile.target.name),
                None => tile.target.name.clone(),
            };
            egui::WidgetInfo::labeled(egui::Role::Button, available, name)
        });
        let response = match tile.warning.as_deref().or(hint) {
            Some(hint) => response.on_hover_text(hint),
            None => {
                let mut tip = format!("{}\n{}", tile.tip, label("library-add-tip"));
                if downsample {
                    tip.push('\n');
                    tip.push_str(&label("library-imported-at-4k"));
                }
                if self.library.hidden(&tile.target) {
                    tip.push('\n');
                    tip.push_str(&label("library-item-hidden"));
                }
                response.on_hover_text(tip)
            }
        };
        if available {
            response.dnd_set_drag_payload(tile.entry);
            if response.clicked() {
                self.add_library_entry(tile.entry, None);
            }
        }
        let masked = match tile.entry {
            LibraryDrag::Item(index) => !matches!(
                self.library.items.get(index).map(|item| &item.kind),
                Some(library::ItemKind::Smart { .. }) | None
            ),
            LibraryDrag::BuiltinSmart(_) => false,
            LibraryDrag::Solid(_) | LibraryDrag::Noise | LibraryDrag::Liquid => true,
        };
        match self.library_item_menu(
            &response,
            &tile.target,
            MenuOptions {
                add_key: "library-add-current",
                can_add: available,
                can_atlas: atlas,
                normal,
                masked,
            },
            None,
        ) {
            Some(Choice::Add | Choice::Atlas) => self.add_library_entry(tile.entry, None),
            Some(Choice::Masked(preset)) => {
                self.arm_masked_add(preset);
                self.add_library_entry(tile.entry, None);
            }
            None => {}
        }
    }

    pub(super) fn library_texture(
        &mut self,
        ctx: &egui::Context,
        index: usize,
    ) -> Option<egui::TextureId> {
        self.poll_set_thumbnail();
        self.request_set_thumbnail(ctx, index);
        let item = self.library.items.get_mut(index)?;
        let thumb = item.thumb.as_ref()?;
        let name = format!("library-{}", item.path.display());
        Some(
            item.texture
                .get_or_insert_with(|| {
                    ctx.load_texture(name, thumb.clone(), egui::TextureOptions::LINEAR)
                })
                .id(),
        )
    }

    /// Add a tile's material above `above`, or above the selected layer.
    pub(crate) fn add_library_entry(&mut self, entry: LibraryDrag, above: Option<NodeId>) {
        if !self.session.has_document() {
            if matches!(entry, LibraryDrag::Solid(index) if SOLIDS.get(index).is_none()) {
                return;
            }
            self.start_mix(None, 2048);
        }
        if !self.material_layer_available() {
            return;
        }
        match entry {
            LibraryDrag::Noise | LibraryDrag::Liquid => {
                if let Some(node) = above {
                    self.select_layer_if_present(node);
                }
                let command = if entry == LibraryDrag::Noise {
                    texelith_core::CommandRequest::AddMaterialNoise {
                        values: Default::default(),
                    }
                } else {
                    texelith_core::CommandRequest::AddMaterialLiquid {
                        values: Default::default(),
                    }
                };
                self.action(crate::command_adapter::UiAction::Request(command));
            }
            LibraryDrag::Item(index) => self.add_library_item(index, above),
            LibraryDrag::BuiltinSmart(index) => {
                self.library.feedback = self
                    .insert_builtin_smart(index, above)
                    .err()
                    .unwrap_or_default();
            }
            LibraryDrag::Solid(index) => {
                if let Some((_, values)) = SOLIDS.get(index) {
                    self.add_library_solid(*values, above);
                }
            }
        }
    }

    fn library_baking(&self, path: &std::path::Path) -> bool {
        self.library
            .running
            .as_ref()
            .is_some_and(|(job, p)| !p.background && library::same_path(&job.source, path))
            || self.library.queue.iter().any(|job| {
                job.purpose != library::BakePurpose::Thumbnail
                    && library::same_path(&job.source, path)
            })
    }

    /// The three ways to add a surface, the same flows as Add Layer > Material.
    fn library_actions(&mut self, ui: &mut egui::Ui) {
        let empty = self.empty_mix();
        let available = empty || self.material_layer_available();
        let hint = (!available).then(|| self.material_layer_unavailable_hint());
        ui.horizontal_wrapped(|ui| {
            for (index, key) in [
                "library-from-photo",
                "library-from-set",
                "library-from-solid",
            ]
            .into_iter()
            .enumerate()
            {
                let mut button = ui.add_enabled(available, egui::Button::new(label(key)));
                if let Some(hint) = &hint {
                    button = button.on_disabled_hover_text(hint);
                }
                self.workspace.layout.library_buttons[index] = Some(button.rect);
                if !button.clicked() {
                    continue;
                }
                match index {
                    0 => self.browse_layer_photo(LayerPhotoKind::Material, None),
                    1 => self.browse_material_set(),
                    _ if empty => self.workspace.library_filter = LibraryFilter::Solids,
                    _ => self.add_material_solid(),
                }
            }
        });
    }
}
