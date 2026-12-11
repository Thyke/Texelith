//! Mix mode's left column: the material library (K27). Saved projects, PBR
//! sets, solids and smart materials as a thumbnail grid. A click adds the
//! item above the selected layer; dragging it onto a layer row places it
//! above that row. Projects are baked first (see `crate::library`).
use super::labels::text as label;
use crate::{
    controls::{Controls, LayerPhotoKind},
    library::{self, SOLIDS, smart},
    theme,
};
use texelith_core::{NodeId, WorkspaceMode};

const LIBRARY_MIN_WIDTH: f32 = 220.;
const LIBRARY_MAX_WIDTH: f32 = 300.;
/// Wide enough for the chevron that brings the library back.
const LIBRARY_COLLAPSED_WIDTH: f32 = theme::XL + theme::XS;
const COLUMNS: usize = 2;

/// Which kind of library entry the chips show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LibraryFilter {
    #[default]
    Materials,
    PbrSets,
    Smart,
    Solids,
}

impl LibraryFilter {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Materials, "library-filter-materials"),
        (Self::PbrSets, "library-filter-sets"),
        (Self::Solids, "library-filter-solids"),
        (Self::Smart, "library-filter-smart"),
    ];

    fn empty_state(self) -> &'static str {
        match self {
            Self::Smart => "library-empty-smart",
            Self::Materials => "library-empty-materials",
            Self::PbrSets => "library-empty-sets",
            Self::Solids => "library-empty-other",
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
    name: String,
    tip: String,
    color: Option<egui::Color32>,
    warning: Option<String>,
}

impl Controls {
    pub(crate) fn library_canvas_drop(&mut self, ui: &egui::Ui) {
        if let Some(entry) = ui.response().dnd_release_payload::<LibraryDrag>() {
            self.add_library_entry(*entry, None);
        }
    }

    pub(crate) fn library_is_open(&self) -> bool {
        self.workspace.library_open.unwrap_or(true)
    }

    /// The L shortcut and palette entry.
    pub(crate) fn toggle_library(&mut self) {
        if matches!(
            self.session.view_state().workspace,
            WorkspaceMode::Mix | WorkspaceMode::Model
        ) {
            self.workspace.library_open = Some(!self.library_is_open());
        }
    }

    pub(crate) fn show_library(&mut self, root: &mut egui::Ui) {
        self.keep_library_current(root.ctx());
        let is_model = self.in_model_workspace();
        let is_open = self.library_is_open();
        if !is_open && !is_model {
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
        let width =
            (root.ctx().content_rect().width() * 0.2).clamp(LIBRARY_MIN_WIDTH, LIBRARY_MAX_WIDTH);
        let panel = egui::Panel::left("mix-library")
            .exact_size(width)
            .resizable(false)
            .show(root, |ui| {
                super::bounded_panel_contents(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("mix-library-scroll")
                        .show(ui, |ui| {
                            if is_model {
                                self.model_card(ui);
                            }
                            if is_open {
                                self.library_contents(ui);
                            } else {
                                let show = ui.button(label("library-show"));
                                self.workspace.layout.library_toggle = Some(show.rect);
                                if show.clicked() {
                                    self.workspace.library_open = Some(true);
                                }
                            }
                        });
                })
            });
        self.workspace.layout.library = Some(panel.response.rect);
    }

    /// Scan when the library is first shown and whenever the window gets
    /// focus back, so files saved elsewhere appear without a manual refresh.
    fn keep_library_current(&mut self, ctx: &egui::Context) {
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
            theme::section_label(ui, label("library"));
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
            for (filter, key) in LibraryFilter::ALL {
                if theme::segment(ui, self.workspace.library_filter == filter, label(key)).clicked()
                {
                    self.workspace.library_filter = filter;
                }
            }
        });
        if self.in_model_workspace() {
            self.library_actions(ui);
        }
        self.library_items(ui);
        if let Some(saved) = &self.library.smart.saved {
            ui.label(saved);
        }
        if !self.library.feedback.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.library.feedback);
        }
        if !self.in_model_workspace() {
            self.library_actions(ui);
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
        match self.workspace.library_filter {
            LibraryFilter::Solids => SOLIDS
                .iter()
                .enumerate()
                .map(|(index, (key, values))| (index, label(key), values))
                .filter(|(_, name, _)| matches(name))
                .map(|(index, name, values)| {
                    let [r, g, b] = values
                        .albedo
                        .map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.) as u8);
                    Tile {
                        entry: LibraryDrag::Solid(index),
                        tip: name.clone(),
                        name,
                        color: Some(egui::Color32::from_rgb(r, g, b)),
                        warning: None,
                    }
                })
                .chain(PROCEDURAL_TILES.into_iter().filter_map(|(key, entry)| {
                    let name = label(key);
                    matches(&name).then(|| Tile {
                        entry,
                        tip: name.clone(),
                        name,
                        color: None,
                        warning: None,
                    })
                }))
                .collect(),
            filter => {
                let builtins = smart::BUILTINS
                    .iter()
                    .enumerate()
                    .filter(|_| filter == LibraryFilter::Smart)
                    .map(|(index, builtin)| (index, label(builtin.label)))
                    .filter(|(_, name)| matches(name))
                    .map(|(index, name)| Tile {
                        entry: LibraryDrag::BuiltinSmart(index),
                        tip: name.clone(),
                        name,
                        color: None,
                        warning: smart::builtin_manifest(index).err().map(str::to_owned),
                    });
                let items = self
                    .library
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| match filter {
                        LibraryFilter::Materials => item.is_project(),
                        LibraryFilter::PbrSets => matches!(item.kind, library::ItemKind::Set(_)),
                        LibraryFilter::Smart => {
                            matches!(item.kind, library::ItemKind::Smart { .. })
                        }
                        LibraryFilter::Solids => false,
                    })
                    .filter(|(_, item)| matches(&item.name))
                    .map(|(index, item)| Tile {
                        entry: LibraryDrag::Item(index),
                        name: item.name.clone(),
                        tip: item.path.display().to_string(),
                        color: None,
                        warning: match &item.kind {
                            library::ItemKind::Smart { warning } => warning.clone(),
                            _ => None,
                        },
                    });
                builtins.chain(items).collect()
            }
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
        let edge = ((ui.available_width() - spacing * (COLUMNS - 1) as f32) / COLUMNS as f32)
            .floor()
            .max(theme::XL * 2.);
        for row in tiles.chunks(COLUMNS) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for tile in row {
                    self.library_tile(ui, tile, edge, available, hint.as_deref());
                }
            });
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
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(edge, edge + name_height),
            if available {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::hover()
            },
        );
        self.workspace.layout.library_items.push(rect);
        let image_rect = egui::Rect::from_min_size(rect.min, egui::Vec2::splat(edge));
        let painter = ui.painter_at(rect);
        let texture = match tile.entry {
            LibraryDrag::Item(index) => self.library_texture(ui.ctx(), index),
            LibraryDrag::BuiltinSmart(index) => self.builtin_smart_texture(ui.ctx(), index),
            LibraryDrag::Solid(_) | LibraryDrag::Noise | LibraryDrag::Liquid => None,
        };
        if let Some(texture) = texture {
            painter.image(
                texture,
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        } else {
            painter.rect_filled(
                image_rect,
                theme::RADIUS,
                tile.color.unwrap_or(theme::RAISED),
            );
            if tile.color.is_none() {
                // Neutral placeholder until a thumbnail exists.
                let initial = tile
                    .name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string();
                painter.text(
                    image_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    initial,
                    egui::FontId::proportional(edge * 0.35),
                    theme::DISABLED,
                );
            }
        }
        let builtin_marker = match tile.entry {
            LibraryDrag::BuiltinSmart(_) => Some(label("library-built-in")),
            LibraryDrag::Item(i) if matches!(&self.library.items[i].kind, library::ItemKind::Set(m) if m.opacity.is_some()) => {
                Some(label("atlas-type"))
            }
            _ => None,
        };
        if let Some(marker) = &builtin_marker {
            let galley = painter.layout_no_wrap(
                marker.clone(),
                egui::FontId::proportional(theme::SMALL),
                theme::TEXT,
            );
            let badge = egui::Rect::from_min_size(
                image_rect.left_bottom() + egui::vec2(theme::XS, -galley.size().y - theme::SM),
                galley.size() + egui::vec2(theme::SM, theme::XS),
            );
            painter.rect_filled(badge, theme::RADIUS, egui::Color32::from_black_alpha(190));
            painter.galley(
                badge.min + egui::vec2(theme::XS, theme::XS / 2.),
                galley,
                theme::TEXT,
            );
        }
        let baking = matches!(tile.entry, LibraryDrag::Item(index)
            if self.library.items.get(index).is_some_and(|item| self.library_baking(&item.path)));
        if baking {
            painter.rect_filled(
                image_rect,
                theme::RADIUS,
                egui::Color32::from_black_alpha(120),
            );
            egui::Spinner::new().paint_at(
                ui,
                egui::Rect::from_center_size(image_rect.center(), egui::Vec2::splat(theme::XL)),
            );
        }
        let stroke = if response.hovered() && available {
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
        painter.rect_stroke(image_rect, theme::RADIUS, stroke, egui::StrokeKind::Inside);
        let name_rect =
            egui::Rect::from_min_max(egui::pos2(rect.left(), image_rect.bottom()), rect.max);
        let mut job = egui::text::LayoutJob::simple_singleline(
            tile.name.clone(),
            egui::FontId::proportional(theme::SMALL),
            theme::TEXT,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(edge);
        let galley = ui.painter().layout_job(job);
        let text_pos = egui::pos2(
            name_rect.left(),
            name_rect.center().y - galley.size().y / 2.,
        );
        painter
            .with_clip_rect(name_rect)
            .galley(text_pos, galley, theme::TEXT);
        response.widget_info(|| {
            let name = match &builtin_marker {
                Some(marker) => format!("{} ({marker})", tile.name),
                None => tile.name.clone(),
            };
            egui::WidgetInfo::labeled(egui::Role::Button, available, name)
        });
        let response = match tile.warning.as_deref().or(hint) {
            Some(hint) => response.on_hover_text(hint),
            None => response.on_hover_text(format!("{}\n{}", tile.tip, label("library-add-tip"))),
        };
        if available {
            response.dnd_set_drag_payload(tile.entry);
            if response.clicked() {
                self.add_library_entry(tile.entry, None);
            }
        }
    }

    fn library_texture(&mut self, ctx: &egui::Context, index: usize) -> Option<egui::TextureId> {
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
            if let LibraryDrag::Solid(index) = entry {
                if let Some((_, values)) = SOLIDS.get(index) {
                    self.start_mix(*values, 2048);
                }
                return;
            }
            self.start_mix(SOLIDS[0].1, 2048);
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
