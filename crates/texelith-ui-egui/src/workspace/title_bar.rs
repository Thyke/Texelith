use egui::{
    Align, Align2, Atom, Button, CursorIcon, Id, Pos2, Rect, Response, RichText, Stroke, Ui, Vec2,
    ViewportCommand, pos2, vec2, viewport::ResizeDirection,
};
use std::path::Path;
use texelith_core::{CommandRequest, WorkspaceMode};

use super::{labels::text, studio};
use crate::{controls::Controls, theme};

impl Controls {
    pub(crate) fn show_title_bar(&mut self, root: &mut Ui) {
        let maximized = root.input(|input| input.viewport().maximized.unwrap_or(false));
        let start = self.start_screen;
        let bar = egui::Panel::top("studio-title-bar")
            .exact_size(if start { 36. } else { theme::TITLE_BAR_HEIGHT })
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::BACKGROUND))
            .show(root, |ui| {
                let bounds = ui.max_rect();
                let compact = bounds.width() < 1000.;
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(theme::SM);
                    self.window_commands(ui, maximized);
                    // Pack has no document: its export lives in its own panel.
                    if !start && !self.pack_active() {
                        self.title_bar_commands(ui, compact);
                    }
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(theme::SM);
                        let menu_label = text("app-menu");
                        let wordmark =
                            RichText::new(if compact && !start { "" } else { "Texelith" })
                                .font(theme::semibold(ui, 20.));
                        let menu = ui
                            .add(chrome_button((
                                Atom::paint(Vec2::splat(theme::XL), |ui, args| {
                                    studio::paint_logo(ui, args.rect);
                                }),
                                wordmark,
                                chrome_icon(ChromeIcon::Chevron),
                            )))
                            .on_hover_text(&menu_label);
                        menu.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &menu_label)
                        });
                        self.workspace.layout.logo_menu = Some(menu.rect);
                        egui::Popup::menu(&menu)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| self.studio_menu(ui));
                        if !start {
                            self.document_and_workspace_tabs(ui, bounds);
                        }
                    });
                });
                ui.painter().hline(
                    bounds.x_range(),
                    bounds.bottom(),
                    Stroke::new(1., theme::SEPARATOR),
                );
                self.title_bar_drag(ui, bounds, maximized);
            });
        self.workspace.layout.title_bar = Some(bar.response.rect);
    }

    fn document_and_workspace_tabs(&mut self, ui: &mut Ui, bounds: Rect) {
        use crate::controls::DocumentFamily;
        let end = ui.max_rect().right();
        let cursor = ui.cursor().left();
        let pack = self.pack_active();
        let width = ((end - cursor) * 0.75)
            .clamp(114., 324.)
            .min((end - cursor).max(1.));
        let left = (bounds.center().x - width / 2.)
            .min(end - width)
            .max(cursor);
        let document_width = left - cursor - theme::SM;
        if document_width >= theme::XL && !pack {
            self.title_bar_document(ui, document_width);
        }
        let rect = Rect::from_min_size(pos2(left, bounds.top()), vec2(width, bounds.height()));
        ui.painter().rect(
            Rect::from_center_size(rect.center(), vec2(width, theme::CHROME_CONTROL_HEIGHT)),
            theme::RADIUS,
            theme::PANEL,
            Stroke::new(1., theme::SEPARATOR),
            egui::StrokeKind::Inside,
        );
        let mut tabs = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        tabs.spacing_mut().item_spacing.x = 0.;
        tabs.spacing_mut().button_padding.x = theme::XS;
        for (index, (family, key)) in [
            (Some(DocumentFamily::Material), "workspace-material"),
            (Some(DocumentFamily::Mix), "workspace-mix"),
            (None, "workspace-pack"),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = match family {
                Some(family) => !pack && self.active == family,
                None => pack,
            };
            let label = match family {
                Some(_) => text(key),
                None => crate::pack::labels::text(key),
            };
            let title = RichText::new(label).color(if selected {
                theme::ON_ACCENT
            } else {
                theme::TEXT
            });
            let button = Button::selectable(selected, title)
                .frame_when_inactive(selected)
                .truncate()
                .fill(if selected {
                    theme::ACCENT
                } else {
                    theme::PANEL
                });
            let mut response =
                tabs.add_sized(vec2(width / 3., theme::CHROME_CONTROL_HEIGHT), button);
            if family.is_none() {
                response = response.on_hover_text(crate::pack::labels::text("workspace-pack-tip"));
            }
            self.workspace.layout.workspace_tabs[index] = Some(response.rect);
            if response.clicked() && !selected {
                let Some(family) = family else {
                    self.open_pack();
                    continue;
                };
                self.pack.active = false;
                if self.active == family {
                    continue;
                }
                let mode = match family {
                    DocumentFamily::Material => {
                        self.docs[family as usize].session.view_state().workspace
                    }
                    DocumentFamily::Mix => WorkspaceMode::Mix,
                };
                self.action(crate::command_adapter::UiAction::Request(
                    CommandRequest::SetWorkspace { mode },
                ));
            }
        }
    }

    fn window_commands(&mut self, ui: &mut Ui, maximized: bool) {
        let (maximize_key, maximize_icon) = if maximized {
            ("window-restore", ChromeIcon::Restore)
        } else {
            ("window-maximize", ChromeIcon::Maximize)
        };
        for (key, icon, command, index) in [
            ("window-close", ChromeIcon::Close, ViewportCommand::Close, 2),
            (
                maximize_key,
                maximize_icon,
                ViewportCommand::Maximized(!maximized),
                1,
            ),
            (
                "window-minimize",
                ChromeIcon::Minimize,
                ViewportCommand::Minimized(true),
                0,
            ),
        ] {
            let response = glyph_button(ui, icon, key);
            self.workspace.layout.window_buttons[index] = Some(response.rect);
            if response.clicked() {
                ui.ctx().send_viewport_cmd(command);
            }
        }
    }

    fn title_bar_commands(&mut self, ui: &mut Ui, compact: bool) {
        let style = if ui.available_width() < 445. {
            theme::PrimaryButtonStyle::Icon
        } else {
            theme::PrimaryButtonStyle::Title
        };
        let export = theme::primary_button(
            ui,
            text("export-action"),
            self.session.has_document(),
            studio::Icon::Export,
            style,
        );
        self.workspace.layout.title_bar_export = Some(export.rect);
        if export.clicked() {
            self.workspace.export_open = true;
        }
        let search = Atom::paint(Vec2::splat(theme::ICON), |ui, args| {
            studio::paint_icon(
                ui,
                studio::Icon::Search,
                args.rect.center(),
                theme::ICON,
                theme::SECONDARY,
            );
        });
        let title = text("command-field");
        let field = if compact {
            ui.add(chrome_button(search)).on_hover_text(&title)
        } else {
            ui.add(
                Button::new((search, RichText::new(&title).color(theme::SECONDARY)))
                    .min_size(vec2(theme::XL * 9., theme::CHROME_CONTROL_HEIGHT)),
            )
        };
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
        self.workspace.layout.command_field = Some(field.rect);
        if field.clicked() {
            self.open_palette();
        }
    }

    fn title_document_path(&self) -> Option<&Path> {
        self.projects
            .path
            .as_deref()
            .or_else(|| (!self.path.is_empty()).then(|| Path::new(&self.path)))
    }

    pub(crate) fn title_document_name(&self) -> String {
        self.title_document_path()
            .map(crate::library::project_name)
            .or_else(|| self.projects.name.clone())
            .unwrap_or_else(|| text("untitled"))
    }

    fn title_bar_document(&mut self, ui: &mut Ui, name_width: f32) {
        let path = self.title_document_path();
        let name = format!("{} · {}", self.family_label(), self.title_document_name());
        let dirty = self.session.has_unsaved_project();
        let document = ui.allocate_ui_with_layout(
            vec2(name_width, ui.available_height()),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                if dirty {
                    ui.set_max_width(
                        (name_width - ui.spacing().item_spacing.x - theme::XS).max(0.),
                    );
                }
                let response = ui.add(
                    egui::Label::new(RichText::new(name).font(theme::semibold(ui, theme::BODY)))
                        .truncate(),
                );
                let name_rect = response.rect;
                if let Some(path) = path {
                    response.on_hover_text(path.display().to_string());
                }
                if dirty {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::splat(theme::XS), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(rect.center(), theme::XS / 2., theme::SECONDARY);
                    name_rect.union(rect)
                } else {
                    name_rect
                }
            },
        );
        self.workspace.layout.document_name = Some(document.inner);
    }

    fn title_bar_drag(&mut self, ui: &Ui, bounds: Rect, maximized: bool) {
        let Some((time, pos, screen_pos)) = ui.input(|input| {
            primary_press(input).map(|pos| {
                let offset = input
                    .viewport()
                    .inner_rect
                    .map_or(Vec2::ZERO, |rect| rect.min.to_vec2());
                (input.time, pos, pos + offset)
            })
        }) else {
            return;
        };
        let layout = &self.workspace.layout;
        let occupied = [
            layout.logo_menu,
            layout.document_name,
            layout.command_field,
            layout.hide_ui,
            layout.title_bar_export,
            layout.window_buttons[0],
            layout.window_buttons[1],
            layout.window_buttons[2],
        ];
        if !bounds.contains(pos)
            || !ui.rect_contains_pointer(bounds)
            || occupied
                .into_iter()
                .chain(layout.workspace_tabs)
                .flatten()
                .any(|rect| rect.contains(pos))
            || (!maximized
                && !ui
                    .ctx()
                    .viewport_rect()
                    .shrink(theme::RESIZE_GRIP)
                    .contains(pos))
        {
            self.workspace.last_title_press = None;
            return;
        }

        // Native dragging can take ownership of the first release, so pair the
        // two presses in screen coordinates while the window is still moving.
        let previous = self.workspace.last_title_press;
        if previous.is_some_and(|(previous_time, _)| previous_time == time) {
            return;
        }
        let options = egui::InputOptions::default();
        let double_click = previous.is_some_and(|(previous_time, previous_pos)| {
            time - previous_time < options.max_double_click_delay
                && screen_pos.distance(previous_pos) < options.max_click_dist
        });
        let command = if double_click {
            self.workspace.last_title_press = None;
            ViewportCommand::Maximized(!maximized)
        } else {
            self.workspace.last_title_press = Some((time, screen_pos));
            ViewportCommand::StartDrag
        };
        ui.ctx().send_viewport_cmd(command);
    }

    pub(crate) fn show_resize_grips(ctx: &egui::Context) {
        if ctx.input(|input| {
            let viewport = input.viewport();
            viewport.maximized.unwrap_or(false) || viewport.fullscreen.unwrap_or(false)
        }) {
            return;
        }
        let window = ctx.viewport_rect();
        let inner = window.shrink(theme::RESIZE_GRIP);
        let press = ctx.input(primary_press);
        for (direction, cursor, min, max) in [
            (
                ResizeDirection::NorthWest,
                CursorIcon::ResizeNorthWest,
                window.min,
                inner.min,
            ),
            (
                ResizeDirection::North,
                CursorIcon::ResizeNorth,
                pos2(inner.left(), window.top()),
                pos2(inner.right(), inner.top()),
            ),
            (
                ResizeDirection::NorthEast,
                CursorIcon::ResizeNorthEast,
                pos2(inner.right(), window.top()),
                pos2(window.right(), inner.top()),
            ),
            (
                ResizeDirection::West,
                CursorIcon::ResizeWest,
                pos2(window.left(), inner.top()),
                pos2(inner.left(), inner.bottom()),
            ),
            (
                ResizeDirection::East,
                CursorIcon::ResizeEast,
                pos2(inner.right(), inner.top()),
                pos2(window.right(), inner.bottom()),
            ),
            (
                ResizeDirection::SouthWest,
                CursorIcon::ResizeSouthWest,
                pos2(window.left(), inner.bottom()),
                pos2(inner.left(), window.bottom()),
            ),
            (
                ResizeDirection::South,
                CursorIcon::ResizeSouth,
                pos2(inner.left(), inner.bottom()),
                pos2(inner.right(), window.bottom()),
            ),
            (
                ResizeDirection::SouthEast,
                CursorIcon::ResizeSouthEast,
                inner.max,
                window.max,
            ),
        ] {
            let rect = Rect::from_min_max(min, max);
            let hit = egui::Area::new(Id::unique(("studio-resize", direction as u8)))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min)
                .default_size(rect.size())
                .constrain(false)
                .movable(false)
                .show(ctx, |ui| {
                    let (_, response) = ui.allocate_exact_size(rect.size(), egui::Sense::drag());
                    response
                })
                .inner;
            if hit.contains_pointer() {
                ctx.set_cursor_icon(cursor);
                if press.is_some_and(|pos| rect.contains(pos)) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                }
            }
        }
    }

    pub(crate) fn show_interface_pill(&mut self, ui: &Ui) {
        let pos = ui.available_rect_before_wrap().right_top() + vec2(-theme::SM, theme::SM);
        let response = egui::Area::new(Id::unique("studio-show-interface"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .pivot(Align2::RIGHT_TOP)
            .movable(false)
            .show(ui.ctx(), |ui| {
                theme::pill_frame()
                    .show(ui, |ui| {
                        ui.add(chrome_button((
                            chrome_icon(ChromeIcon::Interface),
                            text("show-interface"),
                        )))
                    })
                    .inner
            })
            .inner;
        self.workspace.layout.hide_ui = Some(response.rect);
        if response.clicked() {
            self.workspace.interface_hidden = false;
        }
    }
}

fn primary_press(input: &egui::InputState) -> Option<Pos2> {
    input.events.iter().find_map(|event| match event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            ..
        } => Some(*pos),
        _ => None,
    })
}

fn chrome_button<'a>(content: impl egui::IntoAtoms<'a>) -> Button<'a> {
    Button::new(content)
        .frame_when_inactive(false)
        .min_size(Vec2::splat(theme::CHROME_CONTROL_HEIGHT))
}

fn glyph_button(ui: &mut Ui, icon: ChromeIcon, key: &str) -> Response {
    let label = text(key);
    let response = ui
        .add(chrome_button(chrome_icon(icon)))
        .on_hover_text(&label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    response
}

#[derive(Clone, Copy)]
enum ChromeIcon {
    Chevron,
    Interface,
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn chrome_icon(icon: ChromeIcon) -> Atom<'static> {
    Atom::paint(Vec2::splat(theme::LG), move |ui, args| {
        let center = args.rect.center();
        let stroke = Stroke::new(theme::ICON_STROKE, theme::TEXT);
        let half = theme::MD / 2.;
        let draw = |points: &[[f32; 2]]| {
            ui.painter().add(egui::Shape::line(
                points
                    .iter()
                    .map(|point| center + Vec2::from(*point))
                    .collect(),
                stroke,
            ));
        };
        match icon {
            ChromeIcon::Chevron => draw(&[
                [-theme::XS, -theme::XS / 2.],
                [0., theme::XS / 2.],
                [theme::XS, -theme::XS / 2.],
            ]),
            ChromeIcon::Interface => {
                for (x, y) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                    draw(&[
                        [x * theme::XS / 2., y * half],
                        [x * half, y * half],
                        [x * half, y * theme::XS / 2.],
                    ]);
                }
            }
            ChromeIcon::Minimize => draw(&[[-half, 0.], [half, 0.]]),
            ChromeIcon::Maximize => draw(&[
                [-half, -half],
                [half, -half],
                [half, half],
                [-half, half],
                [-half, -half],
            ]),
            ChromeIcon::Restore => {
                draw(&[
                    [-half, -theme::XS / 2.],
                    [theme::XS / 2., -theme::XS / 2.],
                    [theme::XS / 2., half],
                    [-half, half],
                    [-half, -theme::XS / 2.],
                ]);
                draw(&[
                    [-theme::XS / 2., -theme::XS / 2.],
                    [-theme::XS / 2., -half],
                    [half, -half],
                    [half, theme::XS / 2.],
                    [theme::XS / 2., theme::XS / 2.],
                ]);
            }
            ChromeIcon::Close => {
                draw(&[[-half, -half], [half, half]]);
                draw(&[[-half, half], [half, -half]]);
            }
        }
    })
}
