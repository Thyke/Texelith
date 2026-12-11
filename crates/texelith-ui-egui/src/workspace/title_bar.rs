use egui::{
    Align, Align2, Atom, Button, CursorIcon, Id, Pos2, Rect, Response, RichText, Stroke, Ui, Vec2,
    ViewportCommand, pos2, vec2, viewport::ResizeDirection,
};
use std::path::Path;
use texelith_core::{CommandRequest, WorkspaceMode};

use super::{Layout, labels::text, studio};
use crate::{controls::Controls, theme};

impl Controls {
    pub(crate) fn show_title_bar(&mut self, root: &mut Ui) {
        let maximized = root.input(|input| input.viewport().maximized.unwrap_or(false));
        let bar = egui::Panel::top("studio-title-bar")
            .exact_size(theme::TITLE_BAR_HEIGHT)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::BACKGROUND))
            .show(root, |ui| {
                let bounds = ui.max_rect();
                let compact = bounds.width() < theme::CHROME_COMPACT_WIDTH * 2.;
                if compact {
                    ui.spacing_mut().item_spacing.x = theme::XS;
                    ui.spacing_mut().button_padding.x = theme::XS;
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(theme::SM);
                    let icon_export = self.title_bar_commands(ui, maximized, compact);
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(theme::SM);
                        let menu_label = text("app-menu");
                        let menu = ui
                            .add(chrome_button((
                                Atom::paint(Vec2::splat(theme::XL), |ui, args| {
                                    studio::paint_logo(ui, args.rect);
                                }),
                                chrome_icon(ChromeIcon::Chevron),
                            )))
                            .on_hover_text(format!("{menu_label}\n{}", self.title_document_name()));
                        menu.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &menu_label)
                        });
                        self.workspace.layout.logo_menu = Some(menu.rect);
                        egui::Popup::menu(&menu)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| self.studio_menu(ui));

                        theme::separator(ui);
                        self.document_and_workspace_tabs(ui, bounds, icon_export);
                    });
                });
                self.title_bar_drag(ui, bounds, maximized);
            });
        let mut bounds = bar.response.rect;
        if self.workspace.layout.document_name.is_none() {
            let caption = egui::Panel::top("studio-document-caption")
                .exact_size(20.)
                .resizable(false)
                .show(root, |ui| self.title_bar_document(ui, ui.available_width()));
            bounds = bounds.union(caption.response.rect);
        }
        self.workspace.layout.title_bar = Some(bounds);
    }

    fn document_and_workspace_tabs(&mut self, ui: &mut Ui, bounds: Rect, icon_export: bool) {
        let end = ui.max_rect().right();
        let modes = [
            (
                WorkspaceMode::Generate,
                "workspace-generate",
                "workspace-generate-tip",
            ),
            (WorkspaceMode::Tile, "workspace-tile", "workspace-tile-tip"),
            (
                WorkspaceMode::Paint,
                "workspace-paint",
                "workspace-paint-tip",
            ),
            (WorkspaceMode::Mix, "workspace-mix", "workspace-mix-tip"),
            (
                WorkspaceMode::Model,
                "workspace-model",
                "workspace-model-tip",
            ),
            (
                WorkspaceMode::Export,
                "workspace-export",
                "workspace-export-tip",
            ),
        ];
        let names = modes.map(|(_, key, _)| text(key));
        let font = theme::semibold(ui, theme::BODY);
        let text_widths = names.each_ref().map(|name| {
            ui.painter()
                .layout_no_wrap(name.clone(), font.clone(), theme::TEXT)
                .size()
                .x
        });
        let available = (end - ui.cursor().left() - theme::XS).max(0.);
        let mut pad = theme::SM;
        let mut widths = text_widths.map(|w| (w + pad * 2.).ceil().max(theme::XL * 3.));
        if icon_export && widths.iter().sum::<f32>() > available {
            pad = theme::XS;
            widths = text_widths.map(|w| (w + pad * 2.).ceil().max(theme::XL));
        }
        if widths.iter().sum::<f32>() > available {
            pad = theme::XS / 2.;
            widths = text_widths.map(|w| (w + pad * 2.).ceil().max(theme::XL));
        }
        let ideal_width = widths.iter().sum::<f32>();
        if ideal_width > available {
            widths = widths.map(|width| (width * available / ideal_width).floor());
        }
        let width: f32 = widths.iter().sum();
        let left = (bounds.center().x - width / 2.)
            .min(end - width - theme::XS)
            .max(ui.cursor().left());
        let spinner_width = if self.project_busy() {
            theme::XL + theme::SM
        } else {
            0.
        };
        let document_width = (left - ui.cursor().left() - theme::SM - spinner_width).max(0.);
        if !icon_export && document_width >= theme::XL {
            self.title_bar_document(ui, document_width);
            if self.project_busy() {
                let spinner = ui.spinner();
                let layout = &mut self.workspace.layout;
                layout.document_name = layout.document_name.map(|rect| rect.union(spinner.rect));
            }
        }
        let rect = Rect::from_min_size(pos2(left, bounds.top()), vec2(width, bounds.height()));
        ui.painter().rect(
            Rect::from_center_size(rect.center(), vec2(width, theme::CHROME_CONTROL_HEIGHT)),
            theme::RADIUS,
            theme::PANEL,
            Stroke::new(ui.visuals().window_stroke.width, theme::SEPARATOR),
            egui::StrokeKind::Inside,
        );
        let mut tabs = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        tabs.spacing_mut().item_spacing.x = 0.;
        tabs.spacing_mut().button_padding.x = pad;
        let enabled = self.session.snapshot().is_some();
        for (index, (mode, _, tooltip)) in modes.into_iter().enumerate() {
            let selected = self.session.view_state().workspace == mode;
            let label = &names[index];
            let title = if selected {
                RichText::new(label).font(font.clone()).color(theme::ACCENT)
            } else {
                RichText::new(label)
            };
            let mut button = Button::new(title)
                .selected(selected)
                .frame_when_inactive(selected)
                .truncate();
            if selected {
                button = button.fill(theme::RAISED);
            }
            let response = tabs
                .add_enabled_ui(
                    enabled
                        || matches!(
                            mode,
                            WorkspaceMode::Mix
                                | WorkspaceMode::Model
                                | WorkspaceMode::Generate
                                | WorkspaceMode::Tile
                        ),
                    |ui| ui.add_sized(vec2(widths[index], theme::CHROME_CONTROL_HEIGHT), button),
                )
                .inner
                .on_hover_text(text(tooltip));
            self.workspace.layout.workspace_tabs[Layout::tab_slot(mode)] = Some(response.rect);
            if response.clicked() {
                if selected {
                    self.workspace.inspector_open = Some(true);
                }
                self.action(crate::command_adapter::UiAction::Request(
                    CommandRequest::SetWorkspace { mode },
                ));
            }
        }
    }

    fn title_bar_commands(&mut self, ui: &mut Ui, maximized: bool, compact: bool) -> bool {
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
        // Reserve the logo, search and interface buttons, and five full-width tabs.
        // Keep the Export label as long as they fit with the document hidden.
        let gap = ui.spacing().item_spacing.x;
        let label_width = ui
            .painter()
            .layout_no_wrap(
                text("export-action"),
                theme::semibold(ui, theme::TITLE),
                theme::TEXT,
            )
            .size()
            .x
            + ui.spacing().button_padding.x * 2.;
        let logo_width = theme::XL + theme::LG + gap + ui.spacing().button_padding.x * 2.;
        let reserved = theme::SM * 2.
            + logo_width
            + theme::CHROME_CONTROL_HEIGHT * 2.
            + theme::XL * 15.
            + gap * 6.;
        let icon_export =
            compact && ui.available_width() < reserved + label_width.max(theme::XL * 2.);
        let style = if icon_export {
            theme::PrimaryButtonStyle::Icon
        } else {
            theme::PrimaryButtonStyle::Title
        };
        let export = self.primary_export_button(ui, style);
        self.workspace.layout.title_bar_export = Some(export.rect);
        let hide = glyph_button(ui, ChromeIcon::Interface, "hide-interface");
        self.workspace.layout.hide_ui = Some(hide.rect);
        if hide.clicked() {
            self.workspace.interface_hidden = true;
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
        let field = if compact {
            let title = text("command-field");
            let response = ui.add(chrome_button(search)).on_hover_text(&title);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
            response
        } else {
            ui.add(
                Button::new((
                    search,
                    RichText::new(text("command-field")).color(theme::SECONDARY),
                ))
                .shortcut_text(RichText::new(text("command-field-shortcut")).size(theme::SMALL))
                .min_size(vec2(theme::XL * 8., theme::CHROME_CONTROL_HEIGHT)),
            )
        };
        self.workspace.layout.command_field = Some(field.rect);
        if field.clicked() {
            self.open_palette();
        }
        icon_export
    }

    fn title_document_path(&self) -> Option<&Path> {
        if let Some(model) = &self.projects.model {
            return Some(model.path());
        }
        self.projects
            .path
            .as_deref()
            .or_else(|| (!self.path.is_empty()).then(|| Path::new(&self.path)))
    }

    fn title_document_name(&self) -> String {
        self.title_document_path()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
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
