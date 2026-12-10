//! Mix mode's left column: the material library (first, static version).
//!
//! The panel is laid out for what F-8b adds: search and filter chips already
//! decide which items to show, and `library_items` is the one place a
//! thumbnail grid replaces the empty-state card.
use super::labels::text as label;
use crate::{
    controls::{Controls, LayerPhotoKind},
    theme,
};
use texelith_core::WorkspaceMode;

const LIBRARY_MIN_WIDTH: f32 = 220.;
const LIBRARY_MAX_WIDTH: f32 = 300.;
/// Wide enough for the chevron that brings the library back.
const LIBRARY_COLLAPSED_WIDTH: f32 = theme::XL + theme::XS;

/// Which kind of library entry the chips show. Visual only until F-8b.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LibraryFilter {
    #[default]
    Materials,
    PbrSets,
    Solids,
}

impl LibraryFilter {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Materials, "library-filter-materials"),
        (Self::PbrSets, "library-filter-sets"),
        (Self::Solids, "library-filter-solids"),
    ];

    fn empty_state(self) -> &'static str {
        match self {
            Self::Materials => "library-empty-materials",
            Self::PbrSets | Self::Solids => "library-empty-other",
        }
    }
}

impl Controls {
    pub(crate) fn library_is_open(&self) -> bool {
        self.workspace.library_open.unwrap_or(true)
    }

    /// The L shortcut and palette entry; only Mix has a library.
    pub(crate) fn toggle_library(&mut self) {
        if self.session.view_state().workspace == WorkspaceMode::Mix {
            self.workspace.library_open = Some(!self.library_is_open());
        }
    }

    pub(crate) fn show_library(&mut self, root: &mut egui::Ui) {
        if !self.library_is_open() {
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
                        .show(ui, |ui| self.library_contents(ui));
                })
            });
        self.workspace.layout.library = Some(panel.response.rect);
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
        self.library_items(ui);
        self.library_actions(ui);
    }

    /// F-8b: a thumbnail grid of the saved materials, PBR sets and solids that
    /// match `library_query` and `library_filter` replaces this card.
    fn library_items(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.weak(label(self.workspace.library_filter.empty_state()));
            });
        });
    }

    /// The three ways to add a surface, the same flows as Add Layer > Material.
    fn library_actions(&mut self, ui: &mut egui::Ui) {
        let available = self.material_layer_available();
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
                    _ => self.add_material_solid(),
                }
            }
        });
    }
}
