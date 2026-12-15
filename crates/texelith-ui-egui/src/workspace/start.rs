use egui::{Align, Align2, Color32, FontId, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::{labels::text, library::LibraryDrag, studio};
use crate::{
    controls::Controls,
    input_locale::{DropIntent, InputAction},
    theme,
};

impl Controls {
    pub(crate) fn show_start_screen(&mut self, ui: &mut Ui) {
        self.keep_library_current(ui.ctx());
        let bounds = ui.available_rect_before_wrap();
        ui.painter().rect_filled(bounds, 0, theme::BACKGROUND);
        let width = (bounds.width() * 0.77).max(bounds.width().min(540.));
        let gap = theme::XL;
        let columns = width >= 860.;
        let art_height = (bounds.height() * 0.28).clamp(138., 300.);
        egui::ScrollArea::vertical()
            .id_salt("start-screen")
            .show(ui, |ui| {
                ui.add_space((bounds.height() * 0.04).clamp(16., 44.));
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(192., 39.),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| {
                            let (logo, _) =
                                ui.allocate_exact_size(Vec2::splat(39.), Sense::hover());
                            studio::paint_logo(ui, logo);
                            ui.label(
                                egui::RichText::new("Texelith").font(theme::semibold(ui, 32.)),
                            );
                        },
                    );
                    ui.add_space(theme::SM);
                    ui.label(
                        egui::RichText::new(text("start-heading"))
                            .font(theme::semibold(ui, (width / 23.).clamp(26., 46.))),
                    );
                });
                ui.add_space(gap + theme::SM);
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(
                            pos2(bounds.center().x - width / 2., ui.cursor().top()),
                            vec2(width, ui.available_height()),
                        ))
                        .layout(egui::Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_width(width);
                        if columns {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for index in 0..3 {
                                    self.start_card(ui, index, (width - 2. * gap) / 3., art_height);
                                }
                            });
                        } else {
                            for index in 0..3 {
                                self.start_card(ui, index, width, art_height);
                                ui.add_space(theme::MD);
                            }
                        }
                        ui.add_space(gap + theme::SM);
                        self.start_recent(ui, width);
                    },
                );
                let bottom_gap = bounds.bottom() - ui.cursor().top() - 40.;
                ui.add_space(bottom_gap.max(theme::XL));
                if ui
                    .checkbox(
                        &mut self.library.settings.skip_start_screen,
                        text("start-skip"),
                    )
                    .changed()
                {
                    self.library.save_settings();
                }
            });
    }

    fn start_card(&mut self, ui: &mut Ui, index: usize, width: f32, art_height: f32) {
        let photo = index == 0;
        let pack = index == 2;
        let response = egui::Frame::new()
            .fill(theme::PANEL)
            .stroke(egui::Stroke::new(1., theme::SEPARATOR))
            .corner_radius(theme::RADIUS)
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    let width = width - 2.;
                    ui.set_width(width);
                    let (art, _) = ui.allocate_exact_size(vec2(width, art_height), Sense::hover());
                    let painter = ui.painter_at(art);
                    painter.rect_filled(art, 0, theme::RAISED);
                    if let Some(texture) = self.builtin_smart_texture(
                        ui.ctx(),
                        match index {
                            0 => 0,
                            1 => 3,
                            _ => 2,
                        },
                    ) {
                        if pack {
                            paint_pack_art(&painter, art, texture);
                        } else if photo {
                            let edge = art.height() * 0.74;
                            let left = art.center() - vec2(art.width() * 0.25, 0.);
                            let right = art.center() + vec2(art.width() * 0.25, 0.);
                            painter.image(
                                texture,
                                Rect::from_center_size(left, Vec2::splat(edge)),
                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                Color32::WHITE,
                            );
                            painter.text(
                                art.center(),
                                Align2::CENTER_CENTER,
                                "→",
                                FontId::proportional(30.),
                                theme::TEXT,
                            );
                            studio::paint_round_texture(
                                &painter,
                                texture,
                                Rect::from_center_size(right, Vec2::splat(edge)),
                            );
                        } else {
                            let crop = (art.height() / art.width()).min(1.) / 2.;
                            painter.image(
                                texture,
                                art,
                                Rect::from_min_max(pos2(0., 0.5 - crop), pos2(1., 0.5 + crop)),
                                Color32::WHITE,
                            );
                        }
                    }
                    let padding = theme::XL + theme::XS;
                    egui::Frame::new()
                        .inner_margin(padding)
                        .show(ui, |ui| {
                            ui.set_width(width - 2. * padding);
                            let (title, subtitle, action) = match index {
                                0 => (
                                    text("start-material"),
                                    text("start-material-description"),
                                    text("start-open-photo"),
                                ),
                                1 => (
                                    text("start-mix"),
                                    text("start-mix-description"),
                                    text("mix-start-button"),
                                ),
                                _ => {
                                    use crate::pack::labels::text;
                                    (
                                        text("start-pack"),
                                        text("start-pack-description"),
                                        text("start-pack-button"),
                                    )
                                }
                            };
                            ui.label(egui::RichText::new(title).font(theme::semibold(ui, 27.)));
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), 40.),
                                egui::Layout::top_down(Align::Min),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(subtitle).color(theme::SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                            let caption =
                                egui::RichText::new(action).color(theme::ON_ACCENT).strong();
                            let button = ui.add_sized(
                                [210., 43.],
                                egui::Button::new((
                                    egui::Atom::grow(),
                                    caption,
                                    egui::Atom::grow(),
                                ))
                                .fill(theme::ACCENT),
                            );
                            self.workspace.layout.start_cards[index] = Some(button.rect);
                            button.clicked()
                        })
                        .inner
                })
                .inner
            });
        if response.inner {
            if pack {
                self.open_pack();
            } else if photo {
                self.pack.active = false;
                self.browse_photo();
            } else {
                self.pack.active = false;
                self.input_action(InputAction::NewMix);
            }
        }
    }

    fn start_recent(&mut self, ui: &mut Ui, width: f32) {
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.label(egui::RichText::new(text("start-recent")).font(theme::semibold(ui, 23.)));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.link(text("start-open-project")).clicked() {
                    self.input_action(InputAction::OpenProject);
                }
            });
        });
        let items: Vec<_> = self
            .library
            .settings
            .recent
            .iter()
            .filter_map(|path| {
                self.library.items.iter().position(|item| {
                    item.is_project() && crate::library::same_path(&item.path, path)
                })
            })
            .take(5)
            .collect();
        let examples = [3, 2, 0, 4, 5];
        if items.is_empty() {
            ui.weak(text("start-library-examples"));
        }
        let edge = ((width - 4. * theme::LG) / 5.).max(108.);
        let count = if items.is_empty() {
            examples.len()
        } else {
            items.len()
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::LG, theme::SM);
            for (index, &example) in examples.iter().take(count).enumerate() {
                let (name, texture, project) = if let Some(&item) = items.get(index) {
                    let name = self.library.items[item].name.clone();
                    let project = self.library.items[item].path.clone();
                    (name, self.library_texture(ui.ctx(), item), Some(project))
                } else {
                    (
                        text(crate::library::smart::BUILTINS[example].label),
                        self.builtin_smart_texture(ui.ctx(), example),
                        None,
                    )
                };
                let (rect, button) =
                    ui.allocate_exact_size(vec2(edge, edge * 0.52 + 26.), Sense::click());
                self.workspace.layout.recent_items.push(rect);
                let art = Rect::from_min_size(rect.min, vec2(edge, edge * 0.52));
                let painter = ui.painter_at(rect);
                painter.rect_filled(art, theme::RADIUS, theme::RAISED);
                if let Some(texture) = texture {
                    painter.image(
                        texture,
                        art,
                        Rect::from_min_max(pos2(0., 0.24), pos2(1., 0.76)),
                        Color32::WHITE,
                    );
                }
                let color = if button.hovered() {
                    theme::ACCENT
                } else {
                    theme::TEXT
                };
                painter.text(
                    art.left_bottom() + vec2(0., 5.),
                    Align2::LEFT_TOP,
                    &name,
                    FontId::proportional(theme::BODY),
                    color,
                );
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if button.on_hover_text(&name).clicked() {
                    if let Some(path) = project {
                        self.request_intent(DropIntent::Project(path));
                    } else {
                        use crate::command_adapter::UiAction;
                        use texelith_core::{CommandRequest, WorkspaceMode};
                        self.action(UiAction::Request(CommandRequest::SetWorkspace {
                            mode: WorkspaceMode::Mix,
                        }));
                        if self.active == crate::controls::DocumentFamily::Mix
                            && !self.document_busy()
                        {
                            self.start_screen = false;
                            self.add_library_entry(LibraryDrag::BuiltinSmart(example), None);
                        }
                    }
                }
            }
        });
    }

    pub(crate) fn app_settings(&mut self, root: &mut Ui) {
        let mut scale = self.library.settings.ui_scale;
        let mut turkish = crate::material_ui::labels::is_turkish();
        let mut open = true;
        egui::Window::new(text("app-settings"))
            .id(egui::Id::unique("app-settings"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(root, |ui| {
                ui.label(text("ui-scale"));
                ui.horizontal(|ui| {
                    for (value, name, _) in crate::library::UiScale::ALL {
                        ui.selectable_value(&mut scale, value, name);
                    }
                });
                ui.label(text("ui-language"));
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut turkish, false, "English");
                    ui.selectable_value(&mut turkish, true, "Türkçe");
                });
            });
        self.settings_open = open;
        let scale_changed = scale != self.library.settings.ui_scale;
        let language_changed = turkish != crate::material_ui::labels::is_turkish();
        if scale_changed || language_changed {
            if scale_changed {
                self.library.settings.ui_scale = scale;
                root.ctx().set_zoom_factor(scale.factor());
            }
            if language_changed {
                self.library.settings.turkish = Some(turkish);
                crate::material_ui::labels::set_turkish(turkish);
            }
            self.library.save_settings();
        }
    }
}

/// Pack card art: the material split into red, green and blue channel tiles
/// that merge into one packed texture.
fn paint_pack_art(painter: &egui::Painter, art: Rect, texture: egui::TextureId) {
    let edge = (art.height() * 0.42).min(art.width() * 0.17);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    let left = art.center().x - art.width() * 0.22;
    for (i, tint) in [
        Color32::from_rgb(255, 110, 100),
        Color32::from_rgb(120, 230, 120),
        Color32::from_rgb(120, 150, 255),
    ]
    .into_iter()
    .enumerate()
    {
        let center = pos2(
            left + (i as f32 - 1.) * edge * 0.42,
            art.center().y + (i as f32 - 1.) * edge * 0.3,
        );
        let rect = Rect::from_center_size(center, Vec2::splat(edge));
        painter.rect_filled(rect.expand(2.), 4, theme::BACKGROUND);
        painter.image(texture, rect, uv, tint);
    }
    painter.text(
        art.center() + vec2(art.width() * 0.04, 0.),
        Align2::CENTER_CENTER,
        "→",
        FontId::proportional(30.),
        theme::TEXT,
    );
    let packed = Rect::from_center_size(
        art.center() + vec2(art.width() * 0.25, 0.),
        Vec2::splat(edge * 1.35),
    );
    painter.image(texture, packed, uv, Color32::WHITE);
    painter.rect_stroke(
        packed,
        0,
        egui::Stroke::new(1., theme::SEPARATOR),
        egui::StrokeKind::Outside,
    );
}
